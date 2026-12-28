//! Puts the ready-made icon and version into the exe, so no resource compiler is needed.
fn main() {
    println!("cargo:rerun-if-changed=icon.o");
    println!("cargo:rustc-link-arg-bins={}/icon.o", std::env::var("CARGO_MANIFEST_DIR").unwrap());
}
