#!/usr/bin/env python3
"""mesh-sites.py — aggregate the artifacts.json of several sites into one mesh site.

Each site publishes an `artifacts.json` (name, version, repo, published, files:
name, role, bytes, sha256, cid, ipfs?, nora?). This script reads them all,
deduplicates artifacts by sha256, and writes a mesh directory:

  mesh.json     sites, files, unique artifacts (sha256 -> sites, links), counts
  index.html    static page that lists the sites and the shared artifacts
  _headers      Cache-Control: no-store

Serve or deploy the output directory as a site of its own
(`publish-cf-worker.py --site OUT --name nora-mesh`).

Usage:
  python3 mesh-sites.py --sites URL [URL ...] --out DIR [--title TITLE]
"""
import argparse
import datetime
import html
import json
import pathlib
import sys
import urllib.parse
import urllib.request


def fetch_json(url, timeout=60):
    req = urllib.request.Request(url, headers={"User-Agent": "mesh-sites/1.0"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read().decode("utf-8"))


def short(text, n=12):
    return (text or "")[:n]


def load_site(base):
    base = base.rstrip("/") + "/"
    doc = fetch_json(base + "artifacts.json")
    files = []
    for f in doc.get("files", []):
        links = {}
        if f.get("ipfs"):
            links["ipfs"] = f["ipfs"]
        if f.get("nora"):
            links["nora"] = f["nora"]
        files.append({
            "name": f.get("name", ""),
            "role": f.get("role", ""),
            "bytes": f.get("bytes", 0),
            "sha256": f.get("sha256", ""),
            "cid": f.get("cid", ""),
            "links": links,
        })
    return {
        "url": base,
        "name": doc.get("name", base),
        "version": doc.get("version", ""),
        "repo": doc.get("repo", ""),
        "published": doc.get("published", ""),
        "summary": doc.get("summary", ""),
        "files": files,
    }


def esc(v):
    return html.escape(str(v), quote=True)


def render_html(mesh):
    c = mesh["counts"]
    out = []
    out.append("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n")
    out.append('<meta name="viewport" content="width=device-width, initial-scale=1">\n')
    out.append(f"<title>{esc(mesh['title'])}</title>\n<style>\n")
    out.append(
        "body{font:15px/1.5 system-ui,sans-serif;margin:0;padding:24px;max-width:1100px;"
        "color:#1c1c1c;background:#fafafa}h1{font-size:24px}h2{font-size:19px;margin-top:32px}"
        "a{color:#0b57d0}code{font-size:13px}table{border-collapse:collapse;width:100%;margin:10px 0}"
        "th,td{border:1px solid #d0d0d0;padding:6px 8px;text-align:left;vertical-align:top}"
        "th{background:#eee}td.n{text-align:right;white-space:nowrap}.meta{color:#555}"
        "section{margin-bottom:8px}.pill{display:inline-block;padding:1px 7px;background:#e8eefc;"
        "border-radius:10px;font-size:12px;margin-right:4px}\n</style>\n</head>\n<body>\n"
    )
    out.append(f"<h1>{esc(mesh['title'])}</h1>\n")
    out.append(f"<p class=\"meta\">Generated {esc(mesh['generated'])}. "
               f"{c['sites']} sites, {c['site_files']} site files, "
               f"{c['unique_artifacts']} unique artifacts (same sha256 shown once).</p>\n")
    out.append("<p>Machine-readable: <a href=\"mesh.json\">mesh.json</a></p>\n")

    out.append("<h2>Sites</h2>\n")
    for s in mesh["sites"]:
        out.append("<section>\n")
        out.append(f"<p><strong><a href=\"{esc(s['url'])}\">{esc(s['label'])}</a></strong> "
                   f"<span class=\"meta\">v{esc(s['version'])} &middot; "
                   f"<code>{esc(s['url'])}</code></span></p>\n")
        if s.get("repo"):
            out.append(f"<p class=\"meta\">repo: <a href=\"{esc(s['repo'])}\">{esc(s['repo'])}</a></p>\n")
        out.append("<table>\n<tr><th>file</th><th>role</th><th class=\"n\">bytes</th>"
                   "<th>sha256</th><th>links</th></tr>\n")
        for f in s["files"]:
            links = []
            if f["links"].get("ipfs"):
                links.append(f"<a href=\"{esc(f['links']['ipfs'])}\">ipfs</a>")
            if f["links"].get("nora"):
                links.append(f"<a href=\"{esc(f['links']['nora'])}\">nora</a>")
            out.append(
                f"<tr><td><code>{esc(f['name'])}</code></td><td>{esc(f['role'])}</td>"
                f"<td class=\"n\">{esc(f['bytes'])}</td>"
                f"<td><code title=\"{esc(f['sha256'])}\">{esc(short(f['sha256']))}</code></td>"
                f"<td>{' '.join(links) or '&mdash;'}</td></tr>\n")
        out.append("</table>\n</section>\n")

    out.append("<h2>Unique artifacts</h2>\n")
    out.append("<table>\n<tr><th>file</th><th class=\"n\">bytes</th><th>sha256</th>"
               "<th>cid</th><th>sites</th><th>links</th></tr>\n")
    for a in mesh["artifacts"]:
        links = " ".join(f"<a href=\"{esc(u)}\">{esc(k)}</a>" for k, u in a["links"].items())
        pills = "".join(f"<span class=\"pill\">{esc(s)}</span>" for s in a["sites"])
        out.append(
            f"<tr><td><code>{esc(a['name'])}</code></td><td class=\"n\">{esc(a['bytes'])}</td>"
            f"<td><code title=\"{esc(a['sha256'])}\">{esc(short(a['sha256']))}</code></td>"
            f"<td><code title=\"{esc(a['cid'])}\">{esc(short(a['cid'], 16))}</code></td>"
            f"<td>{pills}</td><td>{links or '&mdash;'}</td></tr>\n")
    out.append("</table>\n</body>\n</html>\n")
    return "".join(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--sites", nargs="+", required=True, help="site base URLs (each serves artifacts.json)")
    ap.add_argument("--out", required=True, help="output directory for mesh.json and index.html")
    ap.add_argument("--title", default="NORA mesh")
    args = ap.parse_args()

    sites = []
    for url in args.sites:
        try:
            sites.append(load_site(url))
        except Exception as exc:
            print(f"skip {url}: {exc}", file=sys.stderr)

    if not sites:
        raise SystemExit("no sites could be read")

    # Two copies of the same site share a name; label them by URL host + path.
    name_counts = {}
    for s in sites:
        name_counts[s["name"]] = name_counts.get(s["name"], 0) + 1
    for s in sites:
        s["label"] = s["name"]
        if name_counts[s["name"]] > 1:
            parts = urllib.parse.urlsplit(s["url"])
            s["label"] = s["name"] + " @ " + parts.netloc + (parts.path.rstrip("/") or "/")

    artifacts = {}
    for s in sites:
        for f in s["files"]:
            key = f["sha256"] or f"{s['name']}:{f['name']}"
            a = artifacts.setdefault(key, {
                "name": f["name"], "bytes": f["bytes"], "sha256": f["sha256"],
                "cid": f["cid"], "sites": [], "links": {},
            })
            if s["label"] not in a["sites"]:
                a["sites"].append(s["label"])
            for k, v in f["links"].items():
                a["links"].setdefault(k, v)
    art_list = sorted(artifacts.values(), key=lambda a: (-len(a["sites"]), a["name"]))

    mesh = {
        "title": args.title,
        "generated": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "sites": sites,
        "artifacts": art_list,
        "counts": {
            "sites": len(sites),
            "site_files": sum(len(s["files"]) for s in sites),
            "unique_artifacts": len(art_list),
        },
    }

    out = pathlib.Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    (out / "mesh.json").write_text(json.dumps(mesh, indent=2) + "\n")
    (out / "index.html").write_text(render_html(mesh))
    (out / "_headers").write_text("/*\n  Cache-Control: no-store\n")

    print(json.dumps({
        "ok": True,
        "out": str(out),
        "sites": [{"label": s["label"], "url": s["url"], "files": len(s["files"])} for s in sites],
        "counts": mesh["counts"],
    }, indent=2))


if __name__ == "__main__":
    main()
