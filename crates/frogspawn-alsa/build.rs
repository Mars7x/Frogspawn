//! Links to ALSA by the name every system has it under, so that nothing for
//! building against it is needed.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg=-l:libasound.so.2");
}
