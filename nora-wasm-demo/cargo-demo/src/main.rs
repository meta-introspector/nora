//! Uses crates served as static files by the NORA site
//! (https://kant-zk-relay-wasm.jmikedupont2.workers.dev/microsite/nora-wasm-demo/).

fn main() {
    let sum = dasl_nora_smoke_test_20261021::add(2, 3);
    println!("dasl-nora-smoke-test-20261021::add(2, 3) = {sum}");
    println!("test-nora-prod::hello() = {}", test_nora_prod::hello());
    assert_eq!(sum, 5);

    // nora-wasm is the crate that also compiles to the site's nora.wasm.
    let hex = nora_wasm::sha256_hex(b"abc");
    println!("nora-wasm::sha256_hex(\"abc\") = {hex}");
    assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}
