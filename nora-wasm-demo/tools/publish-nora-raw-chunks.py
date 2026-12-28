#!/usr/bin/env python3
"""publish-nora-raw-chunks.py — publish a large file to nora raw as chunks.

nora raw PUT /raw/<key> takes at most 100 MB by default (raw.max_file_size),
so a bigger file is split into chunks (default 64 MiB). Each chunk is PUT to
<prefix>/<name>.chunks/<index:02d> and read back for sha256; a chunk list JSON
is PUT to <prefix>/<name>.chunks.json and its URL is the entry point.

Usage: publish-nora-raw-chunks.py <file> --prefix <key-prefix> [--chunk-mi 64]
                                   [--base http://127.0.0.1:4000] [--dry]
"""
import argparse
import datetime
import hashlib
import json
import pathlib
import sys
import urllib.request


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest()


def put(base, key, data, timeout=300):
    req = urllib.request.Request(f"{base}/raw/{key}", data=data, method="PUT",
                                 headers={"User-Agent": "publish-nora-raw-chunks/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status
    except urllib.error.HTTPError as e:
        return e.code


def get(base, key, timeout=300):
    req = urllib.request.Request(f"{base}/raw/{key}", headers={"User-Agent": "publish-nora-raw-chunks/1.0"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("--prefix", required=True)
    ap.add_argument("--chunk-mi", type=float, default=64.0)
    ap.add_argument("--base", default="http://127.0.0.1:4000")
    ap.add_argument("--public-base", default="https://solana.solfunmeme.com/nora")
    ap.add_argument("--dry", action="store_true")
    args = ap.parse_args()
    path = pathlib.Path(args.file)
    data = path.read_bytes()
    whole_sha = sha256_bytes(data)
    chunk_size = int(args.chunk_mi * 1024 * 1024)
    n = (len(data) + chunk_size - 1) // chunk_size
    prefix = args.prefix.strip("/")
    chunks = []
    for i in range(n):
        part = data[i * chunk_size:(i + 1) * chunk_size]
        key = f"{prefix}/chunks/{i:02d}-{sha256_bytes(part)[:16]}.bin"
        sha = sha256_bytes(part)
        print(f"[nora] chunk {i + 1}/{n} {key} {len(part)} B", flush=True)
        if not args.dry:
            code = put(args.base, key, part)
            if code == 409:
                back = get(args.base, key)
                if sha256_bytes(back) != sha:
                    # replace differing bytes
                    req = urllib.request.Request(f"{args.base}/raw/{key}", method="DELETE")
                    urllib.request.urlopen(req, timeout=60).read()
                    code = put(args.base, key, part)
            if code not in (200, 201, 204):
                raise SystemExit(f"PUT {key} -> HTTP {code}")
            back = get(args.base, key)
            if sha256_bytes(back) != sha:
                raise SystemExit(f"readback sha mismatch for {key}")
        chunks.append({"index": i, "key": key, "url": f"{args.public_base}/raw/{key}",
                       "local_url": f"{args.base}/raw/{key}",
                       "bytes": len(part), "sha256": sha})
    doc = {
        "generated": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "file": path.name, "bytes": len(data), "sha256": whole_sha,
        "chunk_size": chunk_size, "chunks": chunks,
        "reassemble": "for c in chunks (in index order): curl -s <url> >> out; sha256sum out == sha256",
    }
    js_bytes = (json.dumps(doc, indent=1) + "\n").encode()
    entry_key = f"{prefix}/{path.name}.chunks.json"
    if not args.dry:
        code = put(args.base, entry_key, js_bytes)
        if code not in (200, 201, 204):
            raise SystemExit(f"PUT {entry_key} -> HTTP {code}")
        back = get(args.base, entry_key)
        if back != js_bytes:
            raise SystemExit("readback mismatch for chunk list")
    entry = {"key": entry_key, "url": f"{args.public_base}/raw/{entry_key}",
             "local_url": f"{args.base}/raw/{entry_key}",
             "bytes": len(js_bytes), "sha256": sha256_bytes(js_bytes)}
    out_path = pathlib.Path(str(path) + ".nora-chunks.json")
    if not args.dry:
        out_path.write_text(json.dumps({"chunk_list": doc, "entry": entry}, indent=1) + "\n")
    print(json.dumps({"file": path.name, "bytes": len(data), "sha256": whole_sha,
                      "chunks": len(chunks), "entry": entry, "dry": args.dry}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
