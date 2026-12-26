//! Links the library to GLFW by name alone, so that what isn't in it is looked
//! for there. The real one is the game's own and isn't here as this is built:
//! an empty library of the same name stands in for it.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

const EMPTY: &str = "#![no_std]
#[panic_handler]
fn panics(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let folder = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let source = folder.join("empty.rs");
    fs::write(&source, EMPTY).unwrap();
    let made = Command::new(env::var_os("RUSTC").unwrap())
        .args(["--crate-name=glfw", "--crate-type=cdylib", "--edition=2024"])
        .args(["-Cpanic=abort", "-Clink-arg=-Wl,-soname,libglfw.so"])
        .arg("--target")
        .arg(env::var_os("TARGET").unwrap())
        .arg("--out-dir")
        .args([&folder, &source])
        .status();
    assert!(made.unwrap().success(), "the stand-in for GLFW");
    println!("cargo:rustc-link-arg-cdylib=-L{}", folder.display());
    println!("cargo:rustc-link-arg-cdylib=-Wl,--no-as-needed,-lglfw");
}
