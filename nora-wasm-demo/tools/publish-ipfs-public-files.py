#!/usr/bin/env python3
"""publish-ipfs-public-files.py — add small files to the public Cloudflare IPFS Worker
(and optionally nora raw) as raw CIDv1 blocks.

Each file becomes one raw block (<= 25 MiB): its bytes go to
/mnt/data3/kant/ipfs-public/{files,cf/assets/files}/<cid>, the manifest and
public.tsv are updated, the Worker is deployed once, and every CID is checked
with HEAD /ipfs/<cid>. With --nora-prefix PREFIX each file is also PUT to
nora raw at <PREFIX>/<rel> and read back.

Prints a JSON map rel -> {bytes, sha256, cid, ipfs_public, nora, nora_local}.
"""
import argparse
import base64
import datetime
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time
import urllib.request

ROOT = pathlib.Path("/mnt/data3/kant/ipfs-public")
CF_DIR = ROOT / "cf"
ASSETS = CF_DIR / "assets"
PUBLIC_BASE = "https://ipfs-public.jmikedupont2.workers.dev/ipfs/"
NORA_RAW = "https://solana.solfunmeme.com/nora/raw/"
REGISTRY = os.environ.get("KANT_SOPS_REGISTRY", "/mnt/data1/kant/pastebin/.sops/registry.sops.yaml")
AGE_KEY = os.environ.get("SOPS_AGE_KEY_FILE", os.path.expanduser("~/.config/sops/age/keys.txt"))
MAX_BLOCK = 25 * 1024 * 1024


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest()


def raw_cid(data):
    digest = hashlib.sha256(data).digest()
    return "b" + base64.b32encode(b"\x01\x55\x12\x20" + digest).decode().lower().rstrip("=")


def write_atomic(path, data):
    path = pathlib.Path(path)
    tmp = path.with_name(path.name + f".tmp-{os.getpid()}")
    with open(tmp, "wb") as fh:
        fh.write(data)
    os.replace(tmp, path)


def mime_for(rel):
    low = rel.lower()
    if low.endswith(".html"):
        return "text/html; charset=utf-8"
    if low.endswith(".js") or low.endswith(".mjs"):
        return "text/javascript; charset=utf-8"
    if low.endswith(".json"):
        return "application/json"
    if low.endswith(".wasm"):
        return "application/wasm"
    if low.endswith((".css", ".txt", ".md", ".py", ".sh")):
        return "text/plain; charset=utf-8"
    return "application/octet-stream"


def sops_extract(sops, key):
    proc = subprocess.run([sops, "-d", "--extract", f'["cloudflare"]["{key}"]', REGISTRY],
                          capture_output=True, text=True)
    if proc.returncode != 0:
        raise SystemExit(f"sops extract {key} failed: {(proc.stderr or proc.stdout).strip()[-300:]}")
    return proc.stdout.strip()


def deploy():
    sops = shutil.which("sops")
    if not sops:
        raise SystemExit("sops not on PATH")
    wrangler = shutil.which("wrangler") or os.path.expanduser("~/.nix-profile/bin/wrangler")
    env = os.environ.copy()
    env["CLOUDFLARE_API_TOKEN"] = sops_extract(sops, "api_token")
    env["CLOUDFLARE_ACCOUNT_ID"] = sops_extract(sops, "account_id")
    t0 = time.time()
    out = subprocess.run([wrangler, "deploy", "--config", "wrangler.toml"], cwd=str(CF_DIR),
                         env=env, capture_output=True, text=True)
    text = out.stdout + "\n" + out.stderr
    for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID"):
        if env.get(k):
            text = text.replace(env[k], "<redacted>")
    if out.returncode != 0:
        sys.stderr.write(text[-2000:] + "\n")
        raise SystemExit(f"wrangler deploy failed (exit {out.returncode})")
    version = ""
    for line in text.splitlines():
        if "Current Version ID:" in line:
            version = line.split("Current Version ID:")[1].strip().split()[0]
    print(f"[cf] deployed version {version} in {time.time() - t0:.1f}s", flush=True)
    return {"version": version, "seconds": round(time.time() - t0, 1)}


def head(url, timeout=60):
    req = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "publish-ipfs-public-files/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, {k.lower(): v for k, v in r.headers.items()}
    except urllib.error.HTTPError as e:
        return e.code, {k.lower(): v for k, v in e.headers.items()}
    except Exception as e:
        return 0, {"error": str(e)}


def verify_cid(cid, sha, nbytes, tries=20, wait=3.0):
    url = PUBLIC_BASE + cid
    for _ in range(tries):
        status, hdr = head(url)
        # Cloudflare strips Content-Length on HEAD for compressible types
        # (html/js/json); X-Ipfs-Sha256 is then the header check.
        cl = hdr.get("content-length")
        if status == 200 and hdr.get("x-ipfs-sha256") == sha and (cl is None or cl == str(nbytes)):
            return True
        time.sleep(wait)
    try:
        req = urllib.request.Request(url, headers={"User-Agent": "publish-ipfs-public-files/1.0"})
        with urllib.request.urlopen(req, timeout=120) as r:
            body = r.read()
        return len(body) == nbytes and sha256_bytes(body) == sha
    except Exception:
        return False


def nora_put(base, key, data, timeout=120):
    req = urllib.request.Request(f"{base}/raw/{key}", data=data, method="PUT",
                                 headers={"User-Agent": "publish-ipfs-public-files/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status
    except urllib.error.HTTPError as e:
        return e.code


def nora_get(base, key, timeout=120):
    req = urllib.request.Request(f"{base}/raw/{key}", headers={"User-Agent": "publish-ipfs-public-files/1.0"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=".")
    ap.add_argument("--coll", default="nora-wasm")
    ap.add_argument("--nora-prefix", default="")
    ap.add_argument("--nora-base", default="http://127.0.0.1:4000")
    ap.add_argument("--dry", action="store_true")
    ap.add_argument("--no-deploy", action="store_true")
    ap.add_argument("--skip-verify", action="store_true")
    ap.add_argument("files", nargs="+")
    args = ap.parse_args()
    root = pathlib.Path(args.root).resolve()
    files_dir = ROOT / "files"
    assets_files = ASSETS / "files"
    manifest_path = ASSETS / "manifest.json"
    tsv_path = ROOT / "public.tsv"

    rows = []
    for rel in args.files:
        p = (root / rel).resolve()
        if not p.is_file():
            raise SystemExit(f"missing file: {p}")
        data = p.read_bytes()
        if len(data) > MAX_BLOCK:
            raise SystemExit(f"file too big for one raw block: {p} ({len(data)} B)")
        sha = sha256_bytes(data)
        cid = raw_cid(data)
        rows.append({"rel": rel, "path": str(p), "data": data, "bytes": len(data), "sha256": sha, "cid": cid})
        print(f"[file] {rel} {len(data)} B {cid}", flush=True)

    out_map = {}
    if args.dry:
        for r in rows:
            out_map[r["rel"]] = {"bytes": r["bytes"], "sha256": r["sha256"], "cid": r["cid"],
                                 "ipfs_public": PUBLIC_BASE + r["cid"]}
        print(json.dumps(out_map))
        return 0

    manifest = json.load(open(manifest_path))
    tsv = tsv_path.read_text() if tsv_path.is_file() else ""
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    for r in rows:
        cid = r["cid"]
        for d in (files_dir, assets_files):
            p = d / cid
            if not p.is_file() or sha256_bytes(p.read_bytes()) != r["sha256"]:
                write_atomic(p, r["data"])
        manifest[cid] = {"bytes": r["bytes"], "sha256": r["sha256"], "type": mime_for(r["rel"])}
        if f"{cid}\t" not in tsv:
            tsv += f"{cid}\t{r['bytes']}\t{r['sha256']}\t{r['rel']}\t{args.coll}\t0\t{mime_for(r['rel'])}\t{stamp}\t{stamp}\n"
    write_atomic(manifest_path, json.dumps(manifest).encode())
    write_atomic(tsv_path, tsv.encode())

    deploy_info = {}
    if not args.no_deploy:
        deploy_info = deploy()
        if not args.skip_verify:
            bad = [r["cid"] for r in rows if not verify_cid(r["cid"], r["sha256"], r["bytes"])]
            if bad:
                raise SystemExit(f"HEAD verify failed for: {bad}")
            print(f"[ok] {len(rows)}/{len(rows)} CID(s) verified via HEAD", flush=True)

    for r in rows:
        entry = {"bytes": r["bytes"], "sha256": r["sha256"], "cid": r["cid"],
                 "ipfs_public": PUBLIC_BASE + r["cid"]}
        if args.nora_prefix:
            key = args.nora_prefix.strip("/") + "/" + r["rel"]
            code = nora_put(args.nora_base, key, r["data"])
            if code == 409:
                old = nora_get(args.nora_base, key)
                if sha256_bytes(old) == r["sha256"]:
                    code = 200  # same bytes already published
                else:
                    req = urllib.request.Request(f"{args.nora_base}/raw/{key}", method="DELETE",
                                                 headers={"User-Agent": "publish-ipfs-public-files/1.0"})
                    urllib.request.urlopen(req, timeout=60).read()
                    code = nora_put(args.nora_base, key, r["data"])
            if code not in (200, 201, 204):
                raise SystemExit(f"nora PUT {key} -> HTTP {code}")
            back = nora_get(args.nora_base, key)
            if sha256_bytes(back) != r["sha256"]:
                raise SystemExit(f"nora readback mismatch for {key}")
            entry["nora_key"] = key
            entry["nora"] = NORA_RAW + key
            entry["nora_local"] = f"{args.nora_base}/raw/{key}"
        out_map[r["rel"]] = entry
    print(json.dumps(out_map, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
