# Moving builds from `vendor/` to nora

Date: 2026-12-29

This document records how the flakes that used a checked-in `vendor/` directory
now get their crates from the nora registry. `vendor/` is no longer tracked in
git for these projects.

## 1. Rule

1. Publish every vendored crate version to nora first.
2. Let cargo and the Nix flake fetch those crates from nora over HTTPS.
3. Do not track `vendor/` in git.

nora has two addresses:

- Local: `http://127.0.0.1:4000`
- Public: `https://solana.solfunmeme.com/nora/cargo/` (index at `.../index/`,
  downloads at `.../api/v1/crates/<crate>/<version>/download`)

nora's cargo index is a crates.io proxy cache and can be old. A lockfile version
may be missing even when an older version is present. Check the index before a
build.

## 2. Publish the crates first

For each crate version in `vendor/` that nora did not index yet:

1. Get the matching `.crate` from crates.io.
2. Compare its sha256 with the `package` hash in the vendor dir's
   `.cargo-checksum.json`. They must match.
3. Send it to nora with `PUT /cargo/api/v1/crates/new`.

The request body uses the cargo publish wire format:

```
u32le metadata_length | metadata JSON | u32le crate_length | .crate bytes
```

The metadata JSON has `name`, `vers`, `deps` (in crates.io index format),
`features`, `features2` and `links`. The reply is `{"warnings": {...}}`. A
repeated upload returns HTTP 409; skip a crate whose version is already in the
index.

For this migration 36 crate versions were missing from nora. All 36 came from
crates.io with a matching sha256. After the publish, all 163 vendor crate dirs
of zos-cli and task-enricher had a nora index entry and a downloadable `.crate`
with a matching sha256. All 194 crate dirs of zos-minimal-server-pkg were
already in nora.

Check that the public index and download work:

```
curl -sS https://solana.solfunmeme.com/nora/cargo/index/ar/ra/arrayvec
curl -sS -o /dev/null -w '%{http_code}\n' \
  https://solana.solfunmeme.com/nora/cargo/api/v1/crates/arrayvec/0.7.9/download
```

## 3. Flake change (crane)

`Cargo.lock` names `registry+https://github.com/rust-lang/crates.io-index` as
the source. crane fetches crate sources from that source's download URL. Point
that source at nora:

```nix
craneLibOrig = crane.mkLib pkgs;
craneLib = craneLibOrig.appendCrateRegistries [
  (craneLibOrig.registryFromDownloadUrl {
    indexUrl = "https://github.com/rust-lang/crates.io-index";
    dl = "https://solana.solfunmeme.com/nora/cargo/api/v1/crates/{crate}/{version}/download";
  })
];
```

The sha256 in `Cargo.lock` still checks the bytes. `craneLib.vendorCargoDeps`
then fills a vendor dir in the Nix store from nora, and the build stays
`--locked --offline`.

The flake `src` filter must exclude `.cargo` and `vendor`. A tracked
`.cargo/config.toml` in the source tree would override the crane config in
`CARGO_HOME` and break `--offline`. The filter used is based on
`cleanSourceWith` with `rel != ".cargo" && rel != "vendor" && rel != "target" &&
rel != "build" && rel != "result"`.

## 4. Local cargo change

The tracked `.cargo/config.toml` points crates.io at nora:

```toml
[source.crates-io]
replace-with = "nora"

[source.nora]
registry = "sparse+https://solana.solfunmeme.com/nora/cargo/index/"
```

`.gitignore` keeps `/vendor` (or `vendor/`) ignored. Remove `vendor/` from the
git index with `git rm -r --cached vendor` and delete the local copy.

## 5. Per-repo result

| repo / dir | vendor crates | change | test | commit | pushed |
| --- | --- | --- | --- | --- | --- |
| `~/projects/zos-cli` | 149 | flake nora registry, src filter, tracked `.cargo/config.toml`, vendor untracked + deleted | `cargo fetch --locked` with fresh `CARGO_HOME` fetched 149 crates from nora; `nix build .#zos-cli --option sandbox false` passed | `6b98e60` | `origin/main` (`meta-introspector/zos-cli`) |
| `~/projects/task-enricher` | 14 | flake moved from bare stdenv to crane input, `vendorCargoDeps`, config injected into `CARGO_HOME` in each build phase, src filter; `flake.lock` crane node; vendor untracked + deleted | `cargo fetch --locked` fetched 14 crates from nora; `nix build .#tile-webapp --no-link` passed with sandbox on | `7076796` | `origin/main` (`meta-introspector/zos-task-enricher`) |
| `~/projects/task-enricher-wt` (branch `worktree/feat-rebuild-enrich`) | 14 (same set) | copied flake, lock, `.cargo/config.toml`, `.gitignore` from `main`; vendor removed from git and disk | no Nix build run on this branch; lock and flake match the tested `main` | `9d830d7` | `origin/worktree/feat-rebuild-enrich` |
| `~/projects/zos-minimal-server-pkg` | 194 (already in nora) | flake nora registry + src filter, `.cargo/config.toml` points at nora | `cargo fetch --locked` fetched 194 crates from nora; `nix eval --raw .#packages.x86_64-linux.zos-minimal-server.drvPath` returned a drv; full Nix build not run | `550f7a9` | new public repo `meta-introspector/zos-minimal-server-pkg` |

The new `zos-minimal-server-pkg` repo is at
https://github.com/meta-introspector/zos-minimal-server-pkg . It has a local
git repo with `main`, a `.gitignore` for `/target`, `/result`, `/vendor` and
`.cargo-home-test`, and a short `README.md`.

## 6. Limits and notes

- The `zos-cli` sandbox build fails because `Cargo.toml` has a path dependency
  `terrars = { path = "/mnt/data1/time-2026/02-february/27/terrars" }`. That
  local 0.1.13 is not on crates.io or nora. This is older than this change.
  Local builds on this host use `--option sandbox false` until terrars is
  published to nora or the dependency moves.
- `task-enricher` had staged user changes
  (`crates/zos-plugin/src/goap.rs`, `crates/zos-plugin/src/lib.rs`) and an
  untracked `scripts/goap-jev-predict.py`. They were not part of the commit.
- For a new crate that a flake needs: publish it to nora first, check the index
  entry and the download sha256, then build. Do not add `vendor/` back to git.
