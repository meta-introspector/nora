#!/usr/bin/env python3
"""publish-nora-site.py — publish the NORA static site (nora-wasm-demo) to the
Cloudflare microsite worker and check every file's sha256.

Steps: rsync the site dir to /var/lib/kant-microsite/<slug>, queue one job in
/mnt/data3/kant/microsite-publish-queue (drained by
kant-microsite-cf-publish.path -> microsite-cf-publish-worker.sh), wait for
done/<job>.json, then fetch every file from
https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/<slug>/ and check
its bytes.

Usage: publish-nora-site.py [--site-dir ~/projects/nora-wasm-microsite]
                            [--slug nora-wasm-demo] [--timeout 300]
"""
import argparse
import datetime
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import time
import urllib.request

CF_BASE = "https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/"
QUEUE = "/mnt/data3/kant/microsite-publish-queue"
MICRO_ROOT = "/var/lib/kant-microsite"


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest()


def sha256_file(p):
    return sha256_bytes(pathlib.Path(p).read_bytes())


def get(url, timeout=60):
    req = urllib.request.Request(url, headers={"User-Agent": "publish-nora-site/1.0"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.status, r.read()


def run(cmd):
    print("+", " ".join(cmd), flush=True)
    r = subprocess.run(cmd)
    if r.returncode != 0:
        raise SystemExit(f"command failed ({r.returncode}): {' '.join(cmd)}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--site-dir", default=os.path.expanduser("~/projects/nora-wasm-microsite"))
    ap.add_argument("--slug", default="nora-wasm-demo")
    ap.add_argument("--timeout", type=int, default=300)
    args = ap.parse_args()
    src = pathlib.Path(args.site_dir)
    if not (src / "index.html").is_file():
        raise SystemExit(f"site not built: {src}")
    dest = f"{MICRO_ROOT}/{args.slug}"
    run(["sudo", "-n", "mkdir", "-p", MICRO_ROOT])
    run(["sudo", "-n", "rsync", "-a", "--delete", "--exclude", "result", "--exclude", "*.log",
         "--exclude", "flake.nix", "--exclude", "flake.lock",
         str(src) + "/", dest + "/"])
    run(["sudo", "-n", "chown", "-R", "kant:kant", dest])
    run(["sudo", "-n", "chmod", "-R", "a+rX", dest])
    os.makedirs(QUEUE, exist_ok=True)
    job = f"{int(time.time() * 1000)}-{args.slug}"
    jobp = os.path.join(QUEUE, job + ".json")
    with open(jobp + ".tmp", "w") as fh:
        json.dump({"slug": args.slug}, fh)
    os.replace(jobp + ".tmp", jobp)
    print("queued job", job, flush=True)
    done = os.path.join(QUEUE, "done", job + ".json")
    deadline = time.time() + args.timeout
    result = None
    while time.time() < deadline:
        if os.path.isfile(done):
            result = json.load(open(done))
            break
        time.sleep(2)
    if not result:
        raise SystemExit(f"job did not finish in {args.timeout}s")
    print("job result:", json.dumps({k: result.get(k) for k in ("ok", "cf_url", "version_id", "error")}), flush=True)
    if not result.get("ok"):
        print(result.get("output", "")[-3000:], file=sys.stderr)
        raise SystemExit("microsite publish failed")

    base = CF_BASE + args.slug + "/"
    files = sorted(p for p in src.rglob("*") if p.is_file()
                   and p.name not in ("flake.nix", "flake.lock") and p.suffix != ".log")
    checks = []
    for p in files:
        rel = p.relative_to(src).as_posix()
        url = base if rel == "index.html" else base + rel
        for attempt in range(3):
            try:
                code, body = get(url)
                ok = code == 200 and sha256_bytes(body) == sha256_file(p)
                checks.append({"path": rel, "url": url, "code": code, "bytes": len(body), "ok": ok})
                break
            except Exception as e:
                if attempt == 2:
                    checks.append({"path": rel, "url": url, "error": str(e), "ok": False})
                else:
                    time.sleep(2)
    bad = [c for c in checks if not c["ok"]]
    receipt = {
        "publishedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "slug": args.slug, "site_url": base, "job": job,
        "version_id": result.get("version_id"), "files": len(files),
        "checks": checks, "all_ok": not bad,
    }
    rp = src / f"{args.slug}.receipt.json"
    rp.write_text(json.dumps(receipt, indent=1))
    print(json.dumps({"all_ok": receipt["all_ok"], "site_url": base, "files": len(files),
                      "failed": bad, "receipt": str(rp), "version_id": receipt["version_id"]}, indent=1))
    return 0 if not bad else 1


if __name__ == "__main__":
    sys.exit(main())
