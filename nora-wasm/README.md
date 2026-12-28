# nora-wasm

Pure NORA functions in one crate: SHA-256, hex helpers, and pin-log parse/serialize.
Zero dependencies. Builds two ways from one source:

- `cargo build --target wasm32-unknown-unknown` -> `cdylib` (`nora.wasm`, used by the
  static GUI at https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/)
- `cargo test` / normal host build -> `rlib` (`nora_wasm::sha256_hex`, `pin_parse_all`, ...)

```rust
assert_eq!(nora_wasm::sha256_hex(b"abc"),
           "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
```
