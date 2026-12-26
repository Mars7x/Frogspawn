//! Links Frogspawn with its table of addresses packed: a quarter of a megabyte
//! less, and the same once it's loaded.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg-bins=-Wl,-z,pack-relative-relocs");
}
