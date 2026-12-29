# nora-hello-consumer

Minimal consumer of the static Cargo registry on the `nora-pkg-demo` Cloudflare
Worker. `.cargo/config.toml` points at the site's sparse index; `Cargo.toml`
depends on `nora-hello` from that registry.

    CARGO_HOME=~/projects/nora-pkg-demo-cargo-home cargo build
    ./target/debug/nora-hello-consumer
    # hello Cloudflare from nora-hello 0.1.0
