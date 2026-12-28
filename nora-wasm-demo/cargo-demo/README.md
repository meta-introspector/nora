# nora-wasm-cargo-demo

Shows that the NORA static site
`https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/`
works as a Cargo sparse registry and as a `nora mirror` source.
The site serves `cargo/index/config.json`, the sparse index entries, the `.crate`
downloads, and `/health` as plain static files.

`.cargo/config.toml` points crates.io lookups at the site:

    [source.crates-io]
    replace-with = "nora-site"

    [source.nora-site]
    registry = "sparse+https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/cargo/index/"

Build and run with cargo:

    cargo build
    cargo run

Output:

    dasl-nora-smoke-test-20261021::add(2, 3) = 5
    test-nora-prod::hello() = hello from nora prod
    nora-wasm::sha256_hex("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad

Mirror the locked crates through the same site with the nora CLI:

    nora mirror cargo --lockfile Cargo.lock \
      --registry https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo --json

Output:

    {"total": 3, "fetched": 3, "failed": 0, "bytes": 8135}

The `nora-wasm` 0.1.0 crate is also published in the NORA registry
(`https://solana.solfunmeme.com/nora/cargo/index/no/ra/nora-wasm`) and on the
GitHub fork branch `meta-introspector/nora#nora-wasm-demo`.

Note: `nora mirror` only reads lock entries whose source starts with `registry+`.
Source replacement keeps `registry+https://github.com/rust-lang/crates.io-index` in
`Cargo.lock`, so the mirror sees the crates. A direct alternative registry
(`[registries.nora-site]`, source `sparse+https://…`) is ignored by the mirror
(current nora CLI filter).
