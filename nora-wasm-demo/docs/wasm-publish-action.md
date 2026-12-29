# Survey: reusable wasm-only GitHub Action for nora static sites

Date: 2026-12-29

Goal: one reusable GitHub Action that builds only wasm, publishes the wasm to
IPFS on Cloudflare, and puts up a nora static front end.

This document lists what other agents have built so far, what can be reused, and
what is still missing. No reusable action exists yet.

## 1. Work found in other repos

### freebuff2 (`~/projects/freebuff2`)

Active branch `cf-deploy-gh-api` (pushed to `origin`):

- `crates/cf-deploy` — pure Rust crate. Builds for the host and for
  `wasm32-unknown-unknown`. The native CLI `cf-deploy` uses the Cloudflare v4
  REST API instead of wrangler:
  - uploads static assets with an Assets Upload Session
    (manifest hash, base64 bucket parts, completion JWT);
  - uploads the module Worker with metadata, bindings, migrations and vars;
  - skips a migration when the current tag is the same.
- `cf-deploy` also calls the GitHub REST API: `gh-dispatch` starts a
  `workflow_dispatch` run, waits for it, polls until it ends, then verifies the
  Worker with `list-workers`.
- `cf-deploy selftest` has 27 checks and passes for host and wasm builds.
- Workflows:
  - `.github/workflows/cloudflare.yml` — builds wasm core, native server, zos
    FFI plugins, cf-deploy (native + wasm), runs tests, stages
    `cloudflare/assets/` with Python/JS helpers, deploys the `ipfs-public`
    Worker via `cf-deploy`, uploads artifacts, deploys the Pages site and
    GitHub Pages.
  - `.github/workflows/nix-publish.yml` — builds ISO, chroot, wasm, site data,
    plugins and cf-deploy with Nix; publishes static wasm, a Nora crate and the
    ISO.
  - `.github/workflows/repo-manager.yml` — builds native plugins, a Nora
    crate and a Pages site.
- Commits `9c43df7`, `9d82eb2`, `c127b5a` on this branch. The last one shrinks
  `zos-plantuml` to fit the 25 MiB Cloudflare Assets file limit.

Status against the goal: the Cloudflare REST deploy and GitHub dispatch logic
is good to reuse, but this work still builds native binaries, publishes `.so`
plugins and uses Python/JS staging scripts. It is not wasm-only and not a
reusable action.

### zos-cli worktree `nora-gui-wasm`
(`~/projects/zos-cli__worktrees/nora-gui-wasm`, branch `nora-gui-wasm`)

- `crates/nora-wasm` 0.2.0 — adds GUI string functions to wasm:
  `nora_html_escape`, `nora_format_size`, `nora_format_timestamp`,
  `nora_sanitize_href` (with Rust helpers `html_escape`, `format_size`,
  `format_timestamp`, `sanitize_href`).
- `crates/nora-wasm/flake.nix` — builds `nora.wasm` for
  `wasm32-unknown-unknown` with `cargo` and `lld`.
- Untracked `.github/workflows/nora-action.yml` — `workflow_dispatch` only:
  installs Nix, runs `nix build .#nora-wasm` in `crates/nora-wasm`, copies
  `nora.wasm` and `nora-wasm.js`, then runs the wasm under Node and prints
  `RESULT=...`.
- Untracked: `nora.wasm`, `nora-wasm.js` (Node driver), `flake-test.nix`,
  `flake.lock`, `result`. Staged additions: `crates/nora-wasm/flake.nix` and
  `flake.lock`. Modified: `README.md`, `src/main.rs` (the flake2ipfs docs and
  command).
- `zos flake2ipfs` (on `zos-cli` main, commit `c7ec9db`) builds any flake,
  makes deterministic tarballs of the package outputs and source tree, puts and
  pins them on the local chroot IPFS node, mirrors blocks into the public
  `ipfs-public` Worker assets, deploys the Worker, and writes `flake2ipfs.json`
  with git rev, lock inputs, NAR hash, CID and URL.

Status against the goal: this is the current wasm-only build plus Node wasm
runner. It is one workflow in one repo, not reusable, and it only formats text;
it does not publish to Cloudflare or IPFS.

### `~/projects/nora-action` (not a git repo)

- A Rust `cdylib` crate using `wasm-actions` (oakcask, git dep) and
  `wasm-bindgen`, plus a path dependency on
  `~/projects/zos-cli__worktrees/nora-gui-wasm/crates/nora-wasm`.
- `action.yaml` declares a `node24` action with `main: index.cjs`, one input
  `text` and a `mode` (`html-escape`, `format-size`, `format-timestamp`,
  `sanitize-href`). `index.cjs` does not exist yet.
- `src/lib.rs` uses `wasm-actions` to define the `nora` action and call
  `nora_wasm::html_escape` etc. `src/main.rs` is still `Hello, world!`.
- `build.rs` calls `wasm_actions_build::generate_recommended()`.
- Local `.cargo/config.toml` points cargo at `http://127.0.0.1:4000/cargo/index/`.

Status against the goal: an unfinished prototype of a wasm-run action for
formatting values. It has no publish steps and no git history.

### nora-wasm-demo (`~/projects/nora-fork/nora-wasm-demo`)

Our earlier work on branch `nora-wasm-demo`:

- `tools-rs/` is the Rust CLI `nora-site-tools`:
  - `build-site` writes `index.html`, `about.html`, `artifacts.json`,
    `manifest.json`, `data/published.json`, `health` and the cargo index.
  - `deploy --site DIR --name WORKER` deploys a static site to its own
    Cloudflare Worker with wrangler, then checks every file by sha256.
  - `publish-ipfs --root DIR --coll NAME [--nora-prefix P] FILE...` adds files
    as raw CIDv1 blocks to the public `ipfs-public` Worker, updates
    `manifest.json` and `public.tsv`, deploys once, verifies each CID by HEAD,
    and optionally PUTs the same bytes to nora raw.
  - `publish-nora-raw`, `publish-crate`, `publish-site`, `mesh`.
- `site/` is a static nora front end with no page JavaScript: HTML, JSON,
  `nora.wasm` (page HTML inside wasm) and a static Cargo sparse registry.
- The site is live on a Worker, a microsite, the public IPFS Worker and nora
  raw.

Limits for CI use:

- `publish-ipfs` has hard-coded host paths: `/mnt/data3/kant/ipfs-public` and
  its `cf/` Worker project. It cannot run on a GitHub runner as it is.
- `deploy` and `publish-ipfs` call `wrangler` (and `curl`).
- `nora-site-tools` is a native Rust binary, not wasm.
- There is no GitHub workflow in this branch that runs these steps.

### Other related pieces

- `~/DOCS/2026-12-28-static-nora-package-site.md` is a design for a static
  nora package site on the ZOS ISO base. It lists the existing pieces (flake2ipfs,
  nora site scripts, ipfs-public Worker, nora raw) and says it must also build
  on GitHub Actions.
- `~/tools/` has Python publish scripts (`publish-ipfs-public-files.py`,
  `build-nora-site.py`, `publish-nora-site.py`, `publish-cf-ipfs-tree.py`).
  These are host tools, not CI tools.

## 2. What the goal needs

A reusable GitHub Action (for example
`meta-introspector/nora-wasm-publish-action`, `action.yml` with a composite
run or a reusable workflow) with these inputs:

| Input | Meaning |
| --- | --- |
| `wasm-crate-dir` / `wasm-path` | crate to build for `wasm32-unknown-unknown`, or a prebuilt wasm file |
| `site-dir` | nora static front end directory (HTML, JSON, wasm, no page script) |
| `worker-name` | Cloudflare Worker for the static front end |
| `ipfs-worker-dir` / `ipfs-api` | the Worker project or API that hosts `/ipfs/<cid>` |
| `ipfs-coll` | collection name for `public.tsv` / manifest |
| `nora-raw-prefix` | optional nora raw key prefix |
| `cloudflare-api-token`, `cloudflare-account-id` | secrets or env vars |

Steps:

1. Build wasm only (Nix flake or `cargo build --release --locked --target
   wasm32-unknown-unknown`). Do not build or publish native binaries.
2. Put the wasm and data files into the nora static front end.
3. Deploy the static front end to its Cloudflare Worker and verify each file.
4. Add the wasm files as raw CIDv1 blocks to the Cloudflare `ipfs-public`
   Worker (update `manifest.json` / files, deploy once, verify each CID and
   sha256). Optionally PUT to nora raw.
5. Print a JSON receipt with CIDs, URLs and sha256 values.

## 3. Gaps and next steps

1. Make IPFS publish work without host paths. Either:
   - take `--ipfs-root` as an input and check out the `ipfs-public` Worker
     project on the runner, or
   - replace wrangler with the `cf-deploy` REST client from freebuff2 and
     point it at an assets directory.
2. Put the build + stage + deploy + publish steps in one reusable action. The
   action should not contain Python or JS app code; it can call Rust tools and
   Node only to run wasm.
3. Keep only wasm artifacts in the action outputs. Do not upload native `.so`
   plugins or ISO images from this action.
4. Test with one small wasm crate whose site is already live, for example
   `nora-wasm-demo` or the `nora-gui-wasm` crate flake, before calling it from
   other repos.
