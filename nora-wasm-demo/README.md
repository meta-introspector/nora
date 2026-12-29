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
- `site/` — the static site files: GUI (`index.html`), `about.html`, `gui.html`,
  `demo.html`, `nora.wasm`, `nora-wasm.js`, `nora-room.js`, `artifacts.json`,
  `manifest.json`, `data/published.json`, and a Cargo sparse registry:
  - `cargo/index/config.json`
  - `cargo/index/<prefix>/<crate>` (sparse index entries)
  - `cargo/api/v1/crates/<name>/<ver>/download` (`.crate` files)
  - `health`
- `tools/` — `build-nora-site.py` (writes the site data, GUI page, cargo index),
  `publish-nora-site.py` (microsite deploy + sha256 verify),
  `publish-ipfs-public-files.py`, `publish-nora-raw-chunks.py`.
- `cargo-demo/` — a Cargo project that builds with the site as its registry.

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

    python3 tools/build-nora-site.py         # site dir defaults to ~/projects/nora-wasm-microsite
    python3 tools/publish-nora-site.py       # deploy microsite + verify sha256
    python3 tools/publish-ipfs-public-files.py --root <site> --coll nora-wasm \
        --nora-prefix nora-wasm/0.1.0 <files...>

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
