#!/usr/bin/env python3
"""publish-cf-worker.py — deploy a static site directory to its own Cloudflare Worker.

Builds a small wrangler project (static assets only), deploys it with
`wrangler deploy`, then reads every file back over HTTPS and compares sha256.

Cloudflare credentials come from the environment (CLOUDFLARE_API_TOKEN,
CLOUDFLARE_ACCOUNT_ID) or from the sops registry
(KANT_SOPS_REGISTRY, default /mnt/data1/kant/pastebin/.sops/registry.sops.yaml,
keys ["cloudflare"]["api_token"] and ["cloudflare"]["account_id"]).
Values are only put in the child environment; they are never printed.

Usage:
  python3 publish-cf-worker.py --site DIR --name WORKER [--no-verify]
"""
import argparse
import datetime
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

REGISTRY = os.environ.get("KANT_SOPS_REGISTRY", "/mnt/data1/kant/pastebin/.sops/registry.sops.yaml")
AGE_KEY = os.environ.get("SOPS_AGE_KEY_FILE", os.path.expanduser("~/.config/sops/age/keys.txt"))
SKIP_NAMES = {"_headers", "_redirects", "_routes.json", "_worker.js", ".DS_Store"}
COMPAT_DATE = "2026-12-28"


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def sops_extract(expr):
    env = dict(os.environ, SOPS_AGE_KEY_FILE=AGE_KEY)
    proc = subprocess.run(["sops", "-d", "--extract", expr, REGISTRY],
                          capture_output=True, text=True, env=env)
    if proc.returncode != 0:
        raise SystemExit(f"sops extract {expr} failed: {(proc.stderr or proc.stdout).strip()[-300:]}")
    return proc.stdout.strip()


def cloudflare_creds():
    token = os.environ.get("CLOUDFLARE_API_TOKEN", "").strip()
    account = os.environ.get("CLOUDFLARE_ACCOUNT_ID", "").strip()
    if not token:
        token = sops_extract('["cloudflare"]["api_token"]')
    if not account:
        account = sops_extract('["cloudflare"]["account_id"]')
    if not token or not account:
        raise SystemExit("missing CLOUDFLARE_API_TOKEN or CLOUDFLARE_ACCOUNT_ID")
    return token, account


def site_files(site):
    out = []
    for p in sorted(site.rglob("*")):
        if not p.is_file():
            continue
        rel = p.relative_to(site).as_posix()
        if rel in SKIP_NAMES or ".git/" in f"/{rel}" or rel.endswith(".DS_Store"):
            continue
        out.append((rel, p))
    return out


def fetch(url, timeout=60):
    req = urllib.request.Request(url, headers={"User-Agent": "publish-cf-worker/1.0"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.status, r.read()


def verify(base, files, tries=20, wait=2.0):
    expected = {rel: sha256_file(p) for rel, p in files}
    bad = []
    for rel, sha in expected.items():
        url = base if rel in ("index.html", "") else base.rstrip("/") + "/" + rel
        ok = False
        last = ""
        for _ in range(tries):
            try:
                st, body = fetch(url)
                got = hashlib.sha256(body).hexdigest()
                last = f"HTTP {st} bytes {len(body)}"
                if st == 200 and got == sha:
                    ok = True
                    break
            except Exception as exc:
                last = str(exc)[:120]
            time.sleep(wait)
        print(("ok   " if ok else "FAIL ") + rel + ("" if ok else f" ({last})"), file=sys.stderr)
        if not ok:
            bad.append(rel)
    return len(expected) - len(bad), len(expected), bad


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--site", required=True, help="static site directory")
    ap.add_argument("--name", required=True, help="Worker name (also the *.workers.dev subdomain label)")
    ap.add_argument("--no-verify", action="store_true")
    args = ap.parse_args()

    site = pathlib.Path(args.site).resolve()
    if not (site / "index.html").is_file():
        raise SystemExit(f"{site}: index.html not found")
    name = args.name.strip().lower()
    if not name or any(c not in "abcdefghijklmnopqrstuvwxyz0123456789-" for c in name):
        raise SystemExit(f"bad Worker name: {args.name!r}")

    token, account = cloudflare_creds()
    wrangler = shutil.which("wrangler") or os.path.expanduser("~/.nix-profile/bin/wrangler")
    if not wrangler:
        raise SystemExit("wrangler not on PATH")

    files = site_files(site)
    work = pathlib.Path(tempfile.mkdtemp(prefix=f".{name}-cf-", dir=str(site.parent)))
    try:
        shutil.copytree(site, work / "site",
                        ignore=shutil.ignore_patterns(".git", "__pycache__", "*.log", "*.receipt.json"))
        (work / "wrangler.toml").write_text(
            f'name = "{name}"\n'
            f'account_id = "{account}"\n'
            f'compatibility_date = "{COMPAT_DATE}"\n'
            'workers_dev = true\n\n'
            '[assets]\n'
            'directory = "./site"\n'
        )
        env = dict(os.environ, CLOUDFLARE_API_TOKEN=token, CLOUDFLARE_ACCOUNT_ID=account)
        t0 = time.time()
        proc = subprocess.run([wrangler, "deploy"], cwd=str(work), env=env,
                              capture_output=True, text=True)
        text = proc.stdout + "\n" + proc.stderr
        for secret in (token, account):
            if secret:
                text = text.replace(secret, "<redacted>")
        if proc.returncode != 0:
            sys.stderr.write(text[-2000:] + "\n")
            raise SystemExit(f"wrangler deploy failed (exit {proc.returncode})")
        version = ""
        url = ""
        for line in text.splitlines():
            if "Current Version ID:" in line:
                version = line.split("Current Version ID:")[1].strip().split()[0]
            s = line.strip()
            if s.startswith("https://") and ".workers.dev" in s and not url:
                url = s
        if not url:
            url = f"https://{name}.workers.dev"
        url = url.rstrip("/") + "/"
        deploy_seconds = round(time.time() - t0, 1)
    finally:
        shutil.rmtree(work, ignore_errors=True)

    result = {
        "ok": True,
        "worker": name,
        "url": url,
        "version": version,
        "files": len(files),
        "deploy_seconds": deploy_seconds,
    }
    if not args.no_verify:
        good, total, bad = verify(url, files)
        result["verified_files"] = good
        result["total_files"] = total
        result["verified"] = good == total
        result["bad"] = bad
        if bad:
            result["ok"] = False
    result["generated"] = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    print(json.dumps(result, indent=2))
    raise SystemExit(0 if result["ok"] else 1)


if __name__ == "__main__":
    main()
