#!/usr/bin/env python3
"""build-nora-site.py — populate the NORA static site with our published data.

Writes into the site dir (default ~/projects/nora-wasm-microsite):
  data/published.json  every published node: site assets, zos-cli, chroot-software,
                       packages ISOs, packages payload, with cid / ipfs / nora links
  artifacts.json       the nora-wasm files with real CIDs (site assets + index.html)
  manifest.json        slug config: relays, gateways, artifact list
  index.html           landing page: ops, GUI link, published data table

The static GUI (gui.html + nora-room.js + nora-wasm.js + nora.wasm) is not
rewritten here; it reads data/published.json at runtime.
"""
import base64
import datetime
import hashlib
import json
import os
import pathlib
import sys
from html import escape as h

HOME = pathlib.Path(os.environ.get("HOME", "/home/mdupont"))
SITE = pathlib.Path(os.environ.get("NORA_SITE_DIR", str(HOME / "projects/nora-wasm-microsite")))
ZOS_ARTIFACTS = HOME / "projects/zos-cli/cloudflare/assets/artifacts.json"
CHROOT = pathlib.Path("/mnt/data3/zos-iso/chroot-software")
PACKAGES_SITE = pathlib.Path("/mnt/data3/zos-packages-site/zos-packages-2/data")
IPFS_PUBLIC = "https://ipfs-public.jmikedupont2.workers.dev/ipfs/"
PUBLIC_RELAY = "https://ipfs-public.jmikedupont2.workers.dev/relay"
NORA_RAW = "https://solana.solfunmeme.com/nora/raw/"
PASTE_IPFS = "https://solana.solfunmeme.com/pastebin/ipfs/"
NORA_VERSION = "0.1.0"
SITE_URL = "https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/"
# Crates hosted by this static site as a Cargo sparse registry (index + .crate download).
CARGO_CRATES = [
    ("nora-wasm", "0.1.0", "crate: sha256_hex, pin_parse (same source as nora.wasm)"),
    ("dasl-nora-smoke-test-20261021", "0.1.0", "crate: add(left, right)"),
    ("test-nora-prod", "0.1.0", "crate: hello()"),
]
# Packaged crate (.crate) for crates built outside the NORA storage.
EXTRA_CRATES = {
    "nora-wasm": pathlib.Path("/home/mdupont/projects/nora-wasm-crate/target/package/nora-wasm-0.1.0.crate"),
}
CRATE_DIRS = [
    pathlib.Path("/mnt/data3/ci-root/srv/data1/nora/storage/cargo"),
    pathlib.Path("/mnt/data1/nora/storage/cargo"),
]


def sparse_rel(name):
    """Cargo sparse index path for a crate name (RFC 2789)."""
    n = name.lower()
    if len(n) == 1:
        return f"1/{n}"
    if len(n) == 2:
        return f"2/{n}"
    if len(n) == 3:
        return f"3/{n[0]}/{n}"
    return f"{n[:2]}/{n[2:4]}/{n}"
GENERATED = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def sha256_file(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def raw_cid(data):
    digest = hashlib.sha256(data).digest()
    return "b" + base64.b32encode(b"\x01\x55\x12\x20" + digest).decode().lower().rstrip("=")


def load_json(p, default=None):
    try:
        return json.load(open(p))
    except Exception:
        return default


def site_files():
    """Files of the site that get a CID: (rel, role)."""
    out = []
    for rel, role in (("nora.wasm", "wasm"), ("nora-wasm.js", "javascript"),
                      ("nora-room.js", "javascript"), ("demo.html", "demo"),
                      ("gui.html", "gui")):
        p = SITE / rel
        if p.is_file():
            out.append((rel, role))
    return out


def build():
    items = []

    # 1. site assets (static copies on this site, also on public IPFS and nora raw)
    site_meta = []
    for rel, role in site_files():
        p = SITE / rel
        data = p.read_bytes()
        cid = raw_cid(data)
        nora_key = f"nora-wasm/{NORA_VERSION}/{rel}"
        site_meta.append({"name": rel, "role": role, "bytes": len(data),
                          "sha256": hashlib.sha256(data).hexdigest(), "cid": cid,
                          "ipfs": IPFS_PUBLIC + cid,
                          "nora": NORA_RAW + nora_key,
                          "nora_local": f"http://127.0.0.1:4000/raw/{nora_key}"})
        items.append({"group": "site", "name": rel, "version": NORA_VERSION,
                      "description": f"{role} — static file of this GUI page",
                      "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(),
                      "cid": cid, "static": rel, "nora_key": nora_key})

    # 1b. cargo sparse registry on this site: index entries, .crate downloads, health
    cargo_meta = []
    for name, ver, desc in CARGO_CRATES:
        src = EXTRA_CRATES.get(name)
        if src is not None and not src.is_file():
            src = None
        if src is None:
            for base in CRATE_DIRS:
                cand = base / name / ver / f"{name}-{ver}.crate"
                if cand.is_file():
                    src = cand
                    break
        if src is None:
            print(f"warn: crate {name} {ver} not found", file=sys.stderr)
            continue
        data = src.read_bytes()
        ck = hashlib.sha256(data).hexdigest()
        rel_dl = f"cargo/api/v1/crates/{name}/{ver}/download"
        dlp = SITE / rel_dl
        dlp.parent.mkdir(parents=True, exist_ok=True)
        dlp.write_bytes(data)
        idx_rel = "cargo/index/" + sparse_rel(name)
        idxp = SITE / idx_rel
        idxp.parent.mkdir(parents=True, exist_ok=True)
        idxp.write_text(json.dumps({"cksum": ck, "deps": [], "features": {}, "links": None,
                                    "name": name, "vers": ver, "yanked": False},
                                   separators=(",", ":")) + "\n")
        cid = raw_cid(data)
        cargo_meta.append({"name": name, "version": ver, "description": desc,
                           "bytes": len(data), "sha256": ck, "download": rel_dl,
                           "index": idx_rel, "cid": cid})
        items.append({"group": "cargo", "name": f"{name}-{ver}.crate", "version": ver,
                      "description": desc, "bytes": len(data), "sha256": ck,
                      "cid": cid, "static": rel_dl})
    (SITE / "cargo" / "index").mkdir(parents=True, exist_ok=True)
    (SITE / "cargo" / "index" / "config.json").write_text(json.dumps({
        "dl": SITE_URL + "cargo/api/v1/crates",
        "api": SITE_URL + "cargo",
    }, indent=1) + "\n")
    (SITE / "health").write_text(json.dumps({
        "ok": True, "name": "nora-wasm-demo",
        "cargo_index": SITE_URL + "cargo/index/",
        "crates": [f"{c['name']}@{c['version']}" for c in cargo_meta],
    }, indent=1) + "\n")

    # 2. zos-cli artifacts
    zos = load_json(ZOS_ARTIFACTS) or {}
    for f in zos.get("files") or []:
        nora_key = None
        nora_url = f.get("nora") or ""
        if "/nora/raw/" in nora_url:
            nora_key = nora_url.split("/nora/raw/", 1)[1]
        items.append({"group": "zos-cli", "name": f.get("name", ""),
                      "version": zos.get("version", ""),
                      "description": f"{f.get('role', '')} — commit {str(zos.get('commit', ''))[:12]}",
                      "bytes": f.get("bytes"), "sha256": f.get("sha256"),
                      "cid": f.get("cid"), "nora_key": nora_key})

    # 3. chroot-software: entry CID + archive chunk list + nora raw copies
    entry = load_json(CHROOT / "ipfs-entry.json")
    cf = load_json(CHROOT / "cf-ipfs.json") or {}
    if entry:
        items.append({"group": "chroot-software", "name": "chroot-software ipfs.json",
                      "version": "0.20261227",
                      "description": "IPFS map of the chroot closure files and chunks",
                      "bytes": entry.get("bytes"), "sha256": entry.get("sha256"),
                      "cid": entry.get("cid"), "nora_key": "chroot-software/0.20261227/ipfs.json"})
    manifest = load_json(CHROOT / "MANIFEST.json") or {}
    files = manifest.get("files") or {}
    tar_name = "packages/chroot-software-0.20261227.tar.zst"
    tar = files.get(tar_name) or {}
    nora_chunks = load_json(CHROOT / "packages/chroot-software-0.20261227.tar.zst.nora-chunks.json") or {}
    nora_entry = (nora_chunks.get("entry") or {})
    if tar:
        chunk_doc = load_json(CHROOT / "ipfs.json") or {}
        chunks = (chunk_doc.get("files", {}).get(tar_name) or {}).get("chunks") or []
        item = {"group": "chroot-software", "name": "chroot-software-0.20261227.tar.zst",
                "version": "0.20261227",
                "description": f"chroot software closure archive ({len(chunks)} IPFS chunks of 15 MiB; "
                               f"nora chunk list has {len((nora_chunks.get('chunk_list') or {}).get('chunks') or [])} chunks)",
                "bytes": tar.get("bytes"), "sha256": tar.get("sha256"), "cid": None,
                "nora_key": "chroot-software/0.20261227/README.md"}
        if nora_entry.get("url"):
            item["chunk_list"] = nora_entry["url"]
        items.append(item)
    for rel, meta in files.items():
        if rel == tar_name:
            continue
        key = f"chroot-software/0.20261227/{pathlib.Path(rel).name}"
        ipfs = ((load_json(CHROOT / "ipfs.json") or {}).get("files", {}).get(rel) or {})
        items.append({"group": "chroot-software", "name": rel, "version": "0.20261227",
                      "description": "chroot software payload file",
                      "bytes": meta.get("bytes"), "sha256": meta.get("sha256"),
                      "cid": ipfs.get("cid"), "nora_key": key})

    # 4. packages ISOs (not fetched here: large chunk lists)
    versions = load_json(PACKAGES_SITE / "versions.json") or {}
    for v in versions.get("versions") or []:
        items.append({"group": "iso", "name": v.get("iso", ""), "version": f"packages-{v.get('version')}",
                      "description": f"add-on ISO, layers: {', '.join(v.get('layers') or [])}",
                      "bytes": v.get("bytes"), "sha256": v.get("sha256"),
                      "cid": v.get("ipfs_entry"), "urls": ([IPFS_PUBLIC + v["ipfs_entry"]] if v.get("ipfs_entry") else []),
                      "chunk_list": (IPFS_PUBLIC + v["ipfs_entry"]) if v.get("ipfs_entry") else None})

    # 5. packages payload (zos-plugins index) and public IPFS count
    pub_count = 0
    try:
        pub_count = len(json.load(open("/mnt/data3/kant/ipfs-public/cf/assets/manifest.json")))
    except Exception:
        pass
    pkgs = load_json(PACKAGES_SITE / "index.json") or {}
    if pkgs:
        items.append({"group": "packages", "name": "zos-plugins index",
                      "version": "0.2.0",
                      "description": f"{len(pkgs.get('vendor') or [])} vendor crates + "
                                     f"{len(pkgs.get('registry') or [])} registry plugins",
                      "bytes": None, "sha256": None, "cid": None,
                      "static": None, "nora_key": None})

    pub = {
        "generated": GENERATED,
        "site": "nora-wasm-demo",
        "nora_version": NORA_VERSION,
        "gateways": [IPFS_PUBLIC, PASTE_IPFS],
        "relays": [PUBLIC_RELAY],
        "nora_raw_base": NORA_RAW,
        "public_ipfs_count": pub_count,
        "counts": {},
        "items": items,
    }
    for it in items:
        pub["counts"][it["group"]] = pub["counts"].get(it["group"], 0) + 1

    data_dir = SITE / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    (data_dir / "published.json").write_text(json.dumps(pub, indent=1) + "\n")

    # index.html — landing page
    def static_link(rel):
        return rel[:-5] if rel.endswith(".html") else rel

    rows = []
    for it in items:
        links = []
        if it.get("static"):
            links.append(f'<a href="{h(static_link(it["static"]))}">static</a>')
        if it.get("cid"):
            links.append(f'<a href="{h(IPFS_PUBLIC + it["cid"])}">ipfs-public</a>')
            links.append(f'<a href="{h(PASTE_IPFS + it["cid"])}">pastebin ipfs</a>')
        if it.get("nora_key"):
            links.append(f'<a href="{h(NORA_RAW + it["nora_key"])}">nora</a>')
        if it.get("chunk_list"):
            links.append(f'<a href="{h(it["chunk_list"])}">chunk list</a>')
        size = it.get("bytes")
        size_s = "" if size is None else (f"{size/1048576:.1f} MB" if size >= 1048576 else f"{size} B")
        rows.append(
            f'<tr><td><strong>{h(it["name"])}</strong>'
            + (f' <span class="muted">{h(it.get("version", ""))}</span>' if it.get("version") else "")
            + (f'<br><span class="muted">{h(it.get("description", ""))}</span>' if it.get("description") else "")
            + f'</td><td><span class="chip">{h(it["group"])}</span></td>'
            + f'<td class="num">{h(size_s)}</td>'
            + f'<td class="mono">{h((it.get("sha256") or "")[:16])}{"…" if it.get("sha256") else ""}</td>'
            + f'<td>{" · ".join(links) or "—"}</td></tr>')

    art_rows = []
    for s in site_meta:
        art_rows.append(
            f'<tr><td><code>{h(s["name"])}</code></td><td>{h(s["role"])}</td>'
            f'<td class="num">{s["bytes"]}</td>'
            f'<td class="mono">{h(s["sha256"][:16])}…</td>'
            f'<td class="mono">{h(s["cid"])}</td>'
            f'<td><a href="{h(IPFS_PUBLIC + s["cid"])}">ipfs-public</a> · '
            f'<a href="{h(s["nora"])}">nora</a></td></tr>')
    art_table = "\n".join(art_rows)

    cargo_rows = []
    for c in cargo_meta:
        cargo_rows.append(
            f'<tr><td><code>{h(c["name"])}</code></td><td>{h(c["version"])}</td>'
            f'<td>{h(c["description"])}</td>'
            f'<td class="num">{c["bytes"]}</td>'
            f'<td class="mono">{h(c["sha256"][:16])}…</td>'
            f'<td class="mono">{h(c["cid"])}</td>'
            f'<td><a href="{h(c["index"])}">index</a> · <a href="{h(c["download"])}">download</a> · '
            f'<a href="{h(IPFS_PUBLIC + c["cid"])}">ipfs-public</a></td></tr>')

    about_html = f'''<!DOCTYPE html>
<html lang="en">
<head>
<script id="kant-microsite-config" type="application/json">{{"title":"nora-wasm-demo","relay":"","room":"","relays":["{PUBLIC_RELAY}"],"gateways":["{IPFS_PUBLIC}","{PASTE_IPFS}"]}}</script>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>NORA WAM — artifacts, GUI, published data</title>
    <style>
        :root {{ color-scheme: dark; }}
        body {{ font-family: system-ui, sans-serif; max-width: 960px; margin: 2rem auto; padding: 0 1rem; line-height: 1.55; background:#0c1014; color:#dbe2ea; }}
        h1 {{ border-bottom: 2px solid #00d4aa; padding-bottom: 0.5rem; }}
        h2 {{ font-size: 1.1rem; margin-top: 2rem; color:#9fb0c2; text-transform:uppercase; letter-spacing:.04em; }}
        a {{ color: #7fb6ff; }} .muted {{ color:#8b98a8; }}
        .card {{ border: 1px solid #22303f; border-radius: 6px; padding: 1rem; margin: 1rem 0; background: #101820; }}
        code {{ font-family: ui-monospace, monospace; background: #14202c; padding: 0.1rem 0.35rem; border-radius: 3px; font-size: 0.86em; }}
        .status {{ padding: 0.15rem 0.5rem; background: #12331f; color: #8df08d; border-radius: 4px; font-size: 0.8em; }}
        table {{ width: 100%; border-collapse: collapse; margin-top: .5rem; font-size: 0.9em; }}
        th, td {{ text-align: left; padding: .35rem .4rem; border-bottom: 1px solid #1b2735; vertical-align: top; }}
        th {{ color: #9fb0c2; font-weight: 500; }}
        td.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
        .chip {{ display:inline-block; padding:.05rem .45rem; border-radius:999px; font-size:.72rem; border:1px solid #2f4a63; color:#9fc6ff; }}
        .btn {{ display:inline-block; padding:.55rem 1.1rem; border-radius:6px; background:#1e6b45; color:#eaffef; border:1px solid #2f9a66; text-decoration:none; font-weight:600; }}
        .btn.alt {{ background:#14304d; border-color:#2f5f8a; color:#cfe6ff; }}
    </style>
</head>
<body>
    <h1>NORA WAM</h1>
    <p>Pure NORA hash and verification functions compiled to <code>wasm32-unknown-unknown</code>, and the static page for
    our published data on IPFS and nora raw.</p>

    <div class="card">
        <strong>Status:</strong> <span class="status">ready</span><br>
        <strong>Module:</strong> <code>nora.wasm</code> (~52 KB, zero dependencies)<br>
        <strong>Published nodes:</strong> {len(items)} ({", ".join(f"{k}: {v}" for k, v in pub["counts"].items())})<br>
        <strong>Public IPFS list:</strong> <a href="{IPFS_PUBLIC.rsplit('/ipfs/', 1)[0]}/api/list">{pub_count} CIDs</a>
    </div>

    <div class="card" id="gui">
        <h2 style="margin-top:0">NORA GUI</h2>
        <p>The static GUI lists every published artifact, fetches it from static copy, IPFS gateways or nora raw,
        and unlocks a room from a relay and a key that you pass in the URL or localStorage. You can also paste
        manual data via URL or text.</p>
        <p><a class="btn" href="./">Open the NORA GUI →</a>
        <a class="btn alt" href="demo">NORA WAM demo →</a> <a href="gui">standalone gui page</a></p>
        <p class="muted">URL parameters: <code>?relay=…</code> <code>?key=…</code> <code>?room=…</code>
        <code>?invite=…</code> <code>?cid=…</code> <code>?url=…</code> <code>?data=…</code>.
        Also stored in localStorage (<code>nora.relays</code>, <code>nora.key</code>, <code>nora.room</code>, …).</p>
    </div>

    <h2>Artifacts</h2>
    <p class="muted">The NORA WAM files of this site (<a href="artifacts.json">artifacts.json</a>).
    Dataset last written {h(GENERATED)}.</p>
    <table>
      <thead><tr><th>file</th><th>role</th><th class="num">bytes</th><th>sha256</th><th>CID</th><th>mirrors</th></tr></thead>
      <tbody>
      {art_table}
      </tbody>
    </table>

    <h2>Published data nodes</h2>
    <p class="muted">Generated {h(GENERATED)} into <a href="data/published.json">data/published.json</a>.
    Every CIDs is a raw CIDv1 block, served by the public IPFS Worker at <code>/ipfs/&lt;cid&gt;</code> and
    the pastebin IPFS gateway; files are also on nora raw. Large archives use a chunk list.</p>
    <table>
      <thead><tr><th>name</th><th>group</th><th class="num">bytes</th><th>sha256</th><th>mirrors</th></tr></thead>
      <tbody>
      {chr(10).join(rows)}
      </tbody>
    </table>

    <h2>Cargo registry on this site</h2>
    <p class="muted">This static site is also a Cargo sparse registry. Index:
    <code>sparse+{h(SITE_URL)}cargo/index/</code>; config: <a href="cargo/index/config.json">cargo/index/config.json</a>;
    health: <a href="health">health</a>.</p>
    <pre><code>[registries.nora-site]
index = "sparse+{h(SITE_URL)}cargo/index/"</code></pre>
    <p>In a project: <code>dep = {{ version = "0.1.0", registry = "nora-site" }}</code>. Then <code>cargo build</code>.
    The nora CLI can read the same site: <code>nora mirror cargo --lockfile Cargo.lock --registry {h(SITE_URL.rstrip('/'))} --json</code>.</p>
    <table>
      <thead><tr><th>crate</th><th>version</th><th>what</th><th class="num">bytes</th><th>sha256</th><th>CID</th><th>links</th></tr></thead>
      <tbody>
      {chr(10).join(cargo_rows)}
      </tbody>
    </table>

    <h2>Operations</h2>
    <ul>
        <li><code>sha256Hex(data)</code> — SHA-256 hex digest</li>
        <li><code>sha256Bytes(data)</code> — 32-byte raw digest</li>
        <li><code>verify(data, expectedHex)</code> — integrity verification</li>
        <li><code>pinParse(text)</code> — NDJSON pin-log parsing</li>
    </ul>

    <h2>Files</h2>
    <p><a href="artifacts.json">artifacts.json</a> · <a href="manifest.json">manifest.json</a> ·
    <a href="data/published.json">data/published.json</a> · <a href="./">gui (index)</a> ·
    <a href="nora-room.js">nora-room.js</a></p>
</body>
</html>
'''
    (SITE / "about.html").write_text(about_html)

    # index.html IS the NORA GUI: gui.html plus a server-rendered artifacts table
    gui_src = (SITE / "gui.html").read_text()
    marker = "<h1>NORA static GUI</h1>"
    if marker not in gui_src:
        raise SystemExit("gui.html: marker not found")
    art_section = f'''<section class="card" id="artifacts" style="margin-top:.8rem">
  <h2 style="margin-top:0">Artifacts — files of this site</h2>
  <table>
    <thead><tr><th>file</th><th>role</th><th class="num">bytes</th><th>sha256</th><th>CID</th><th>mirrors</th></tr></thead>
    <tbody>
    {art_table}
    </tbody>
  </table>
  <p class="muted" style="margin:.5rem 0 0">All published data: <a href="data/published.json">data/published.json</a> ·
  <a href="artifacts.json">artifacts.json</a> · <a href="about">about, operations and full published data index</a></p>
</section>'''
    index_html = gui_src.replace(marker, marker + "\n" + art_section, 1)
    (SITE / "index.html").write_text(index_html)

    # artifacts.json: site files with real CIDs (+ index.html)
    index_cid = raw_cid(index_html.encode())
    index_sha = hashlib.sha256(index_html.encode()).hexdigest()
    artifacts = {
        "name": "nora-wasm-demo",
        "version": NORA_VERSION,
        "repo": "https://github.com/meta-introspector/zos-cli",
        "built_with": "nix build .#nora-wasm-demo",
        "published": GENERATED,
        "site": "https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/",
        "files": site_meta + [{
            "name": "index.html", "role": "index", "bytes": len(index_html.encode()),
            "sha256": index_sha, "cid": index_cid, "ipfs": IPFS_PUBLIC + index_cid,
            "nora": NORA_RAW + f"nora-wasm/{NORA_VERSION}/index.html",
            "nora_local": f"http://127.0.0.1:4000/raw/nora-wasm/{NORA_VERSION}/index.html",
        }],
        "published_data": {
            "file": "data/published.json",
            "count": len(items),
            "counts": pub["counts"],
            "public_ipfs_count": pub_count,
        },
    }
    (SITE / "artifacts.json").write_text(json.dumps(artifacts, indent=2) + "\n")

    # manifest.json
    manifest_doc = {
        "slug": "nora-wasm-demo",
        "title": "nora-wasm-demo",
        "generated": GENERATED,
        "sourcePaste": "",
        "contentCid": "",
        "room": "",
        "roomPost": "",
        "relay": PUBLIC_RELAY,
        "relays": [PUBLIC_RELAY],
        "gateways": [IPFS_PUBLIC, PASTE_IPFS],
        "nora_raw_base": NORA_RAW,
        "published": "data/published.json",
        "gui": "gui.html",
        "about": "about.html",
        "summary": "NORA registry pure functions compiled to wasm32-unknown-unknown, a static GUI that reads published data over IPFS and nora raw and unlocks rooms over the relay, and the published data index.",
        "artifacts": [
            {"name": s["name"], "bytes": s["bytes"], "path": s["name"], "cid": s["cid"]}
            for s in site_meta
        ] + [
            {"name": "index.html", "bytes": len(index_html.encode()), "path": "index.html", "cid": index_cid},
            {"name": "data/published.json", "bytes": (data_dir / "published.json").stat().st_size,
             "path": "data/published.json"},
            {"name": "artifacts.json", "bytes": (SITE / "artifacts.json").stat().st_size, "path": "artifacts.json"},
        ],
    }
    (SITE / "manifest.json").write_text(json.dumps(manifest_doc, indent=2) + "\n")

    print(json.dumps({"site": str(SITE), "items": len(items), "counts": pub["counts"],
                      "public_ipfs_count": pub_count, "index_cid": index_cid}))
    return 0


if __name__ == "__main__":
    sys.exit(build())
