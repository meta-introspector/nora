# nora-wasm-demo: site and tools

This document explains how the nora-wasm-demo site works and how to build and
publish it. All project code is Rust and Nix. There is no Python, JavaScript,
TypeScript or Go in this directory.

## 1. What the site is

The site is one directory of static files (`site/`). It has no `<script>` tags
and no page JavaScript. It is served in five places:

- Cloudflare Worker `nora-wasm-demo`: https://nora-wasm-demo.jmikedupont2.workers.dev/
- Cloudflare microsite: https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/
- public IPFS Worker: `https://ipfs-public.jmikedupont2.workers.dev/ipfs/<cid>`
- nora raw: `https://solana.solfunmeme.com/nora/raw/nora-wasm/0.1.0/`
- archive.org item `nora-wasm-demo` (last refreshed before the Rust port)

The site is also a Cargo sparse registry. It hosts `nora-wasm` 0.1.0,
`dasl-nora-smoke-test-20261021` 0.1.0 and `test-nora-prod` 0.1.0.

## 2. Files in `site/`

| Path | Who writes it | Purpose |
| --- | --- | --- |
| `index.html` | `build-site` | main page and links |
| `about.html` | `build-site` | operations and full data index |
| `nora.wasm` | hand build (see §4) | wasm module with the page HTML |
| `gui.html` | hand edited | static page, links and registry hint |
| `demo.html` | hand edited | static page, wasm exports and known hashes |
| `artifacts.json`, `manifest.json` | `build-site` | artifact list and checksums |
| `data/published.json` | `build-site` | index of published items |
| `health` | `build-site` | health marker |
| `cargo/` | `build-site`, `publish-crate` | sparse index and `.crate` files |
| `_headers` | hand edited | `Cache-Control: no-store` |
| `nora-wasm-demo.receipt.json` | `publish-site` | publish receipt (remove before commit) |

## 3. The page inside the wasm

`nora.wasm` comes from the `nora-wasm` crate at `../nora-wasm/`. It has two
kinds of exports:

- Pure NORA functions: `sha256_hex`, `sha256_bytes`, `verify`, `nora_pin_parse`.
- Page data accessors, the same ABI as `post.wasm`:
  - `html_ptr` / `html_len` -> page HTML from `nora-wasm/page.html`
  - `meta_ptr` / `meta_len` -> module info JSON
  - `post_ptr` / `post_len` -> post text (empty for this module)

A wasm loader reads these accessors and shows the HTML in a sandboxed frame.
The page needs no script of its own. The crate embeds the page with
`include_str!("../page.html")`.

Current build: 55,404 bytes, sha256
`211d57d6cc1ea970607eedeed23fc46e580c8e0a8f1d0931d0f574a13341f7e2`,
cid `bafkreibbdvl5nta6vfyga7xn53jd7rdolagi4cupduetduhvosqtgqpx4i`.

## 4. Build

Build the tools CLI:

    cargo build --release --manifest-path tools-rs/Cargo.toml

or with Nix, from this directory:

    nix build
    ./result/bin/nora-site-tools --help

Build the wasm module (needs an explicit wasm linker on this host):

    cd ../nora-wasm
    CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER=/path/to/wasm-ld \
      cargo build --release --target wasm32-unknown-unknown --offline
    cp target/wasm32-unknown-unknown/release/nora_wasm.wasm \
      ../nora-wasm-demo/site/nora.wasm

Then regenerate the site data:

    tools-rs/target/release/nora-site-tools build-site --site-dir site

## 5. Tools: `nora-site-tools`

One Rust binary, seven subcommands, source in `tools-rs/src/`:

| Command | Source | What it does |
| --- | --- | --- |
| `build-site` | `build_site.rs` | writes `index.html`, `about.html`, `artifacts.json`, `manifest.json`, `data/published.json`, `health`, cargo index and bundles existing `.crate` files into the site |
| `deploy` | `main.rs` | deploys a static site directory to its own Cloudflare Worker with wrangler, then checks the sha256 of every file |
| `publish-crate` | `main.rs` | adds one `.crate` to the site Cargo sparse registry |
| `mesh` | `main.rs` | reads `artifacts.json` from several sites, dedupes by sha256, writes `mesh.json` and `index.html` |
| `publish-site` | `publish_site.rs` | rsyncs the site to the microsite root, queues the publish job, waits for it, verifies every file |
| `publish-ipfs` | `ipfs.rs` | adds files as raw CIDv1 blocks to the public IPFS Worker, deploys once, verifies each CID |
| `publish-nora-raw` | `raw.rs` | splits a file into nora raw chunks plus a chunk list JSON |

Run `nora-site-tools <command> --help` for flags.

## 6. Publish

Worker and microsite:

    tools-rs/target/release/nora-site-tools deploy --site site --name nora-wasm-demo
    tools-rs/target/release/nora-site-tools publish-site --site-dir site
    rm -f site/nora-wasm-demo.receipt.json

Public IPFS and nora raw:

    tools-rs/target/release/nora-site-tools publish-ipfs --root site --coll nora-wasm \
      --nora-prefix nora-wasm/0.1.0 nora.wasm gui.html demo.html index.html about.html

Cloudflare credentials come from env vars or the sops registry
(`cloudflare.api_token`, `cloudflare.account_id`). The microsite publish
queue lives at `/mnt/data3/kant/microsite-publish-queue/`.

## 7. Check results

- `deploy` and `publish-site` print a per-file sha256 match (for example 16/16
  and 17/17). A pass means the live bytes equal the local bytes.
- `publish-ipfs` sends a HEAD for each CID and reports each check.
- `build-site` prints item counts and the index CID.

## 8. Known limits

- The Cloudflare Durable Object relays return HTTP 500 `Exceeded allowed
  duration in Durable Objects free tier`, so a live room unlock is not tested.
- `nora-wasm-demo` on archive.org, the `nora-mesh` Worker and the `nora-wasm`
  `.crate` in the site registry were not refreshed after the Rust port and JS
  removal.
- The page was not viewed in a browser after the change.
- The Pages API token returns 403, so the site has no `*.pages.dev` copy.
