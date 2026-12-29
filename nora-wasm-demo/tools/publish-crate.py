#!/usr/bin/env python3
"""publish-crate.py — add a `.crate` file to a static site's Cargo sparse registry.

The site is plain static files, so a package is three things:
  cargo/api/v1/crates/<name>/<version>/download   the .crate bytes
  cargo/index/<prefix>/<name>                     one JSON line per version
  cargo/index/config.json                         the dl/api base URLs

This script reads `Cargo.toml` from inside the `.crate`, writes the download
file and the index line (same version replaced), and can point the index at a
new base URL with `--base-url`. Deploy the site afterwards with
`publish-cf-worker.py`.

Usage:
  python3 publish-crate.py --site DIR --crate PATH.crate
                           [--base-url https://<worker>.workers.dev]
"""
import argparse
import hashlib
import io
import json
import pathlib
import sys
import tarfile

import toml


def index_relpath(name):
    low = name.lower()
    if len(low) == 1:
        return pathlib.Path("1") / low
    if len(low) == 2:
        return pathlib.Path("2") / low
    if len(low) == 3:
        return pathlib.Path("3") / low[0] / low
    return pathlib.Path(low[:2]) / low[2:4] / low


def crate_toml(data):
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar.getmembers():
            parts = member.name.split("/")
            if member.isfile() and len(parts) == 2 and parts[1] == "Cargo.toml":
                return toml.loads(tar.extractfile(member).read().decode("utf-8"))
    raise SystemExit("Cargo.toml not found inside the .crate")


def deps_from(doc, target=None):
    deps = []
    if target:
        table = doc.get("target", {}).get(target, {}).get("dependencies", {}) or {}
    else:
        table = doc.get("dependencies", {}) or {}
    items = []
    if isinstance(table, dict):
        items = list(table.items())
    elif isinstance(table, list):
        items = [(d.get("name", ""), d) for d in table if isinstance(d, dict)]
    for name, spec in items:
        if isinstance(spec, str):
            spec = {"version": spec}
        if not isinstance(spec, dict):
            continue
        deps.append({
            "name": name,
            "req": spec.get("version", spec.get("req", "*")),
            "features": spec.get("features", []),
            "optional": bool(spec.get("optional", False)),
            "default_features": bool(spec.get("default-features", True)),
            "target": target,
            "kind": "normal",
            "registry": None,
            "package": spec.get("package"),
        })
    return deps


def build_entry(doc, cksum):
    pkg = doc.get("package", {})
    name = pkg.get("name")
    vers = pkg.get("version")
    if not name or not vers:
        raise SystemExit("Cargo.toml has no package.name or package.version")
    deps = deps_from(doc)
    for target in doc.get("target", {}):
        deps.extend(deps_from(doc, target))
    return {
        "name": name,
        "vers": vers,
        "deps": deps,
        "cksum": cksum,
        "features": {k: list(v) if isinstance(v, list) else [] for k, v in doc.get("features", {}).items()},
        "links": pkg.get("links"),
        "yanked": False,
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--site", required=True, help="static site directory with cargo/")
    ap.add_argument("--crate", required=True, help="path to <name>-<version>.crate")
    ap.add_argument("--base-url", help="public site base URL; rewrites cargo/index/config.json dl/api")
    args = ap.parse_args()

    site = pathlib.Path(args.site).resolve()
    crate = pathlib.Path(args.crate)
    if not crate.is_file():
        raise SystemExit(f"{crate}: not a file")
    data = crate.read_bytes()
    cksum = hashlib.sha256(data).hexdigest()
    doc = crate_toml(data)
    entry = build_entry(doc, cksum)
    name, vers = entry["name"], entry["vers"]

    download_rel = pathlib.Path("cargo/api/v1/crates") / name / vers / "download"
    download = site / download_rel
    download.parent.mkdir(parents=True, exist_ok=True)
    download.write_bytes(data)

    index_rel = pathlib.Path("cargo/index") / index_relpath(name)
    index = site / index_rel
    index.parent.mkdir(parents=True, exist_ok=True)
    lines = []
    if index.is_file():
        for line in index.read_text().splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                old = json.loads(line)
            except json.JSONDecodeError:
                continue
            if old.get("vers") != vers:
                lines.append(old)
    lines.append(entry)
    lines.sort(key=lambda e: e["vers"])
    index.write_text("".join(json.dumps(e, sort_keys=True, separators=(",", ":")) + "\n" for e in lines))

    config = site / "cargo/index/config.json"
    if args.base_url:
        base = args.base_url.rstrip("/")
        config.parent.mkdir(parents=True, exist_ok=True)
        config.write_text(json.dumps({"dl": base + "/cargo/api/v1/crates", "api": base + "/cargo"}, indent=1) + "\n")
    elif not config.is_file():
        raise SystemExit("cargo/index/config.json missing: pass --base-url")

    print(json.dumps({
        "ok": True,
        "name": name,
        "vers": vers,
        "cksum": cksum,
        "bytes": len(data),
        "index": str(index_rel),
        "download": str(download_rel),
        "config": json.loads(config.read_text()),
    }, indent=2))


if __name__ == "__main__":
    main()
