---
name: nora-site-mesh
description: >-
  Build, deploy and mesh static NORA sites on Cloudflare Workers with Rust and
  Nix only. Covers a site with a static Cargo sparse registry, publishing your
  own crate to that registry, deploying with nora-site-tools deploy, and
  aggregating several sites' artifacts.json with nora-site-tools mesh. Use when
  asked to put a static site or Cargo package on Cloudflare, to publish the
  nora-wasm-demo site, or to list and combine artifacts from several sites into
  one mesh page.
---

# nora-site-mesh — static sites, Cargo packages and a site mesh (Rust + Nix)

Tools live in the repo: `nora-wasm-demo/tools-rs/`
(on this host: `~/projects/nora-fork/nora-wasm-demo/tools-rs/`).
Repo: `https://github.com/meta-introspector/nora`, branch `nora-wasm-demo`.
Everything here is Rust (one CLI) and Nix (a flake). No Python, no JS.

The CLI `nora-site-tools` has these subcommands:

| subcommand | job |
| --- | --- |
| `deploy --site DIR --name WORKER [--no-verify]` | deploy a static site directory to its own Cloudflare Worker and check every file's sha256 |
| `publish-crate --site DIR --crate PATH.crate [--base-url URL]` | add a `.crate` file to a site's Cargo sparse registry (`cargo/index/...`, `cargo/api/v1/crates/...`) |
| `mesh --sites URL [URL ...] --out DIR [--title TITLE]` | read `artifacts.json` from several sites, dedupe by sha256, write `mesh.json` + `index.html` |
| `build-site [--site-dir DIR]` | write `data/published.json`, `artifacts.json`, `manifest.json`, `about.html`, `index.html`, cargo index and `health` |
| `publish-site [--site-dir DIR] [--slug SLUG] [--timeout S]` | rsync the site to `/var/lib/kant-microsite/<slug>`, queue the publish job, wait, verify every file sha256 on the microsite URL |
| `publish-ipfs --root DIR [--coll NAME] [--nora-prefix P] [--dry] [--no-deploy] [--skip-verify] FILE...` | add files as raw CIDv1 blocks to the public IPFS Worker, update `manifest.json` + `public.tsv`, deploy once, verify each CID (HEAD `x-ipfs-sha256`), optional PUT to nora raw |
| `publish-nora-raw FILE --prefix PREFIX [--chunk-mi 64] [--base URL] [--public-base URL] [--dry]` | split a large file into nora raw chunks plus a chunk list JSON, with readback verify |

Site pages carry no JavaScript. `nora.wasm` exports the page HTML directly
(`html_ptr`/`html_len`, `meta_ptr`/`meta_len`, `post_ptr`/`post_len`) for a
wasm loader, like the `post.wasm` data accessor ABI.

Live examples:

- `https://nora-wasm-demo.jmikedupont2.workers.dev/` — the NORA GUI site and Cargo registry.
- `https://nora-pkg-demo.jmikedupont2.workers.dev/` — a site with one published crate (`nora-hello` 0.1.0).
- `https://nora-mesh.jmikedupont2.workers.dev/` — the mesh page over `nora-wasm-demo`, its microsite copy, and `zos-cli`.

## Build and run (Rust and Nix)

```bash
cd nora-wasm-demo/tools-rs
cargo build --release
./target/release/nora-site-tools --help
```

With Nix, from `nora-wasm-demo/`:

```bash
nix build                          # ./result/bin/nora-site-tools
nix run .# -- deploy --site site --name nora-wasm-demo
```

The CLI shells out to `wrangler` (deploy), `sops` (credentials), `curl`
(HTTP reads) and `tar`/`gzip` are not needed: crate unpacking uses the Rust
`flate2` + `tar` crates.

## Credentials

`deploy`, `publish-site` and `publish-ipfs` shell out to `wrangler`/`sudo`/`rsync`.
`deploy` and `publish-ipfs` read `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` from the
environment. If they are not set, it reads
`["cloudflare"]["api_token"]` and `["cloudflare"]["account_id"]` from the sops
registry (`KANT_SOPS_REGISTRY`, default
`/mnt/data1/kant/pastebin/.sops/registry.sops.yaml`, age key at
`SOPS_AGE_KEY_FILE`, default `~/.config/sops/age/keys.txt`). Values stay in the
child environment and are never printed.

That token can deploy Workers. It gets HTTP 403 on the Cloudflare Pages API, so
this skill deploys Workers (`*.workers.dev`), not `*.pages.dev` projects.

## 1. Make a site directory

A site is a directory with `index.html`. Add `_headers` with
`/*` / `Cache-Control: no-store` to keep browsers from caching old pages.
For a Cargo registry, add `cargo/index/config.json` and
`cargo/api/v1/crates/.../download` (step 3 writes these).

## 2. Deploy the site to a Cloudflare Worker

```bash
nora-site-tools deploy --site ~/projects/my-site --name my-site
```

It builds a small wrangler project (static assets only) in a temporary folder
next to the site, runs `wrangler deploy`, deletes the folder, reads every file
back from `https://<name>.<subdomain>.workers.dev/` and compares sha256.
Prints a JSON receipt (`ok`, `url`, `version`, `verified_files`,
`total_files`). Exit code 1 if the deploy fails or a file differs.

Option `--no-verify` skips the read-back.

## 3. Publish your own Cargo package to the site

```bash
cd ~/projects/my-crate && cargo package --allow-dirty

nora-site-tools publish-crate \
  --site ~/projects/my-site \
  --crate target/package/my-crate-1.0.0.crate \
  --base-url https://my-site.jmikedupont2.workers.dev

nora-site-tools deploy --site ~/projects/my-site --name my-site
```

`publish-crate` reads `Cargo.toml` from inside the `.crate`, writes the
download file, appends (or replaces) the sparse index line, and with
`--base-url` points `cargo/index/config.json` `dl`/`api` at the Worker.
The index path is the normal Cargo layout: `<name>` 1 char -> `1/<name>`,
2 chars -> `2/<name>`, 3 chars -> `3/<c>/<name>`, else `<2>/<2>/<name>`.

Example crate and consumer: `nora-wasm-demo/examples/nora-hello/` and
`nora-wasm-demo/examples/nora-hello-consumer/` (points at the `nora-pkg-demo`
Worker). The demo registry site files are in `~/projects/nora-pkg-site/`.

Consume it from another Rust project:

```toml
# .cargo/config.toml
[registries.my-site]
index = "sparse+https://my-site.jmikedupont2.workers.dev/cargo/index/"
```

```toml
# Cargo.toml
[dependencies]
my-crate = { version = "1.0.0", registry = "my-site" }
```

Then `cargo build` downloads the crate from the Worker. To check a clean
download, use a fresh `CARGO_HOME`:

```bash
CARGO_HOME=$HOME/projects/my-crate-cargo-home cargo build
```

## 4. Mesh several sites and aggregate their artifacts

Each site exposes `artifacts.json`:

```json
{"name": "...", "version": "...", "repo": "...", "published": "...",
 "files": [{"name": "...", "role": "...", "bytes": 123, "sha256": "...",
            "cid": "bafk...", "ipfs": "https://...", "nora": "https://..."}]}
```

`mesh` fetches `artifacts.json` from each site URL, dedupes files by
sha256 (same file in two sites -> one artifact with both site labels), and
writes the mesh directory:

```bash
nora-site-tools mesh \
  --sites https://nora-wasm-demo.jmikedupont2.workers.dev/ \
          https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/ \
          https://zos-cli.jmikedupont2.workers.dev/ \
  --out ~/projects/nora-mesh-site \
  --title "NORA mesh"

nora-site-tools deploy --site ~/projects/nora-mesh-site --name nora-mesh
```

Output: `index.html` (sites + unique artifact table), `mesh.json`
(`sites`, `artifacts`, `counts`), `_headers` (no-store). A site without
`artifacts.json` is skipped with a message on stderr.

To add another site to the mesh: add its URL to `--sites`, rerun
`mesh`, then rerun `deploy`.

## 5. archive.org copy (optional)

```bash
zos archive upload <file> --item <item> --title .. --creator .. \
  --mediatype software --collection opensource --date YYYY-MM-DD
```

`zos archive upload` (Rust) PUTs one file with `x-archive-auto-make-bucket: 1`;
the item catalog can take minutes before files show in metadata.

## Limits

- Worker static assets: 25 MiB per file, 20,000 files per Worker.
- `deploy` copies the site tree to a temp folder next to the site and
  deletes it after deploy.
- `publish-crate` reads `[dependencies]`, `[target.*.dependencies]` and
  `[features]`; path dependencies are not rewritten.
