# nora-wasm-demo

Static NORA site, the `nora-wasm` crate, and a Cargo demo. The site is served at:

https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/

It is also mirrored on public IPFS (`ipfs-public` Worker) and nora raw
(`https://solana.solfunmeme.com/nora/raw/nora-wasm/0.1.0/`).

## Layout

- `../nora-wasm/` — crate `nora-wasm` 0.1.0 (pure SHA-256 and pin-log functions,
  zero deps; builds `nora.wasm` as `cdylib` and as `rlib` for Rust). Published in
  the NORA registry at
  `https://solana.solfunmeme.com/nora/cargo/index/no/ra/nora-wasm`.
- `site/` — the static site files: plain HTML pages (`index.html`, `about.html`,
  `gui.html`, `demo.html`, no JavaScript), `nora.wasm` (the wasm module that
  carries the page HTML via `html_ptr`/`html_len` and `meta_ptr`/`meta_len`),
  `artifacts.json`, `manifest.json`, `data/published.json`, and a Cargo sparse
  registry:
  - `cargo/index/config.json`
  - `cargo/index/<prefix>/<crate>` (sparse index entries)
  - `cargo/api/v1/crates/<name>/<ver>/download` (`.crate` files)
  - `health`
- `tools-rs/` — the Rust CLI `nora-site-tools` (see below).
- `cargo-demo/` — a Cargo project that builds with the site as its registry.
- `docs/site-and-tools.md` — how the site, the wasm page, the tools and the
  publish steps fit together, with the current check results and known limits.
- `docs/nora-vendor-migration.md` — how the flakes moved from `vendor/` to
  crates fetched from nora, with commits, tests and limits.
- `docs/wasm-publish-action.md` — survey of related work by other agents and
  the design of a reusable wasm-only publish action.

## Cargo registry on the site

    [registries.nora-site]
    index = "sparse+https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/cargo/index/"

or source replacement (needed for `nora mirror`, see `cargo-demo/.cargo/config.toml`).

Crates hosted: `nora-wasm` 0.1.0, `dasl-nora-smoke-test-20261021` 0.1.0,
`test-nora-prod` 0.1.0.

    nora mirror cargo --lockfile Cargo.lock \
      --registry https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo --json
    # {"total": 3, "fetched": 3, "failed": 0, "bytes": 8135}

## Rebuild and publish

    cargo build --release --manifest-path tools-rs/Cargo.toml

    tools-rs/target/release/nora-site-tools build-site --site-dir site  # write site data, index, about, cargo index
    tools-rs/target/release/nora-site-tools deploy --site site --name nora-wasm-demo
    tools-rs/target/release/nora-site-tools publish-site --site-dir site  # microsite deploy + verify sha256
    tools-rs/target/release/nora-site-tools publish-ipfs --root site --coll nora-wasm \
        --nora-prefix nora-wasm/0.1.0 <files...>
    tools-rs/target/release/nora-site-tools publish-nora-raw <file> --prefix <prefix>

## Published copies

- Cloudflare Worker (static assets from `site/`, config in `cf/wrangler.toml`):
  https://nora-wasm-demo.jmikedupont2.workers.dev/
- Cloudflare microsite:
  https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/
- archive.org item `nora-wasm-demo` (site tarball, source tarball, crate):
  https://archive.org/details/nora-wasm-demo
- Public IPFS (`ipfs-public` Worker) and nora raw
  (`https://solana.solfunmeme.com/nora/raw/nora-wasm/0.1.0/`).

Deploy the Worker:

    cd cf && wrangler deploy
  (needs `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`; the sops registry
  `cloudflare.api_token` / `cloudflare.account_id` works).

Or deploy through the Rust CLI (same wrangler project, created in a temp folder):

    cargo build --release --manifest-path tools-rs/Cargo.toml
    tools-rs/target/release/nora-site-tools deploy --site site --name nora-wasm-demo

## Skill, tools and examples (Rust + Nix)

`skill/nora-site-mesh/SKILL.md` (installed at
`~/.agents/skills/nora-site-mesh/SKILL.md`) is the guide for static sites,
Cargo packages and a site mesh on Cloudflare Workers.

`tools-rs/` is the `nora-site-tools` CLI (Rust, no Python, no JS):

- `nora-site-tools deploy --site DIR --name WORKER [--no-verify]` — deploy a
  static site directory to its own Cloudflare Worker and check every file's
  sha256.
- `nora-site-tools publish-crate --site DIR --crate PATH.crate [--base-url URL]`
  — add a `.crate` to the site's Cargo sparse registry.
- `nora-site-tools mesh --sites URL... --out DIR [--title TITLE]` — read
  `artifacts.json` from several sites, dedupe by sha256, write `mesh.json` +
  `index.html`.
- `nora-site-tools build-site [--site-dir DIR]` — write `data/published.json`,
  `artifacts.json`, `manifest.json`, `about.html`, `index.html`, the cargo
  index and `health`.
- `nora-site-tools publish-site [--site-dir DIR] [--slug SLUG] [--timeout S]`
  — rsync the site to the microsite root, queue the publish job, wait, verify
  every file sha256.
- `nora-site-tools publish-ipfs --root DIR [--coll NAME] [--nora-prefix P]`
  `[--dry] [--no-deploy] [--skip-verify] FILE...` — add files as raw CIDv1
  blocks to the public IPFS Worker, deploy once, verify each CID.
- `nora-site-tools publish-nora-raw FILE --prefix PREFIX [--chunk-mi 64]`
  `[--base URL] [--public-base URL] [--dry]` — split a file into nora raw
  chunks plus a chunk list JSON.

`flake.nix` builds the CLI with Nix: `nix build` (from this directory) gives
`./result/bin/nora-site-tools`; `nix run .# -- mesh ...` runs it directly.

- `examples/nora-hello/` — demo crate served from a static registry.
- `examples/nora-hello-consumer/` — Cargo project that builds with the
  `nora-pkg-demo` Worker registry.

Demo Workers:

- `https://nora-pkg-demo.jmikedupont2.workers.dev/` — static Cargo registry
  hosting `nora-hello` 0.1.0.
- `https://nora-mesh.jmikedupont2.workers.dev/` — mesh over `nora-wasm-demo`
  (Worker and microsite copy) and `zos-cli`.
