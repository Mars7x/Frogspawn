//! Puts what changed since Frogspawn's Flatpak was last built here into it, for
//! trying things out. Compiled files are kept between runs, in `target/quick`,
//! so only what changed is compiled again. What's released never comes from
//! this.

use crate::run;
use std::error::Error;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

const APP: &str = "io.github.Mars7x.Frogspawn";
/// Each program and library, and where it goes in the Flatpak.
const PARTS: [(&str, &str); 6] = [
    ("frogspawn", "bin/frogspawn"),
    ("frogspawn-box", "libexec/frogspawn-box"),
    ("liblwjgl.so", "lib/frogspawn/liblwjgl.so"),
    ("libfrogspawn_glfw.so", "lib/frogspawn/libglfw-frogspawn.so"),
    (
        "libfrogspawn_alsa.so",
        "lib/frogspawn/libasound-frogspawn.so",
    ),
    (
        "libfrogspawn_camera.so",
        "lib/frogspawn/libcamera-frogspawn.so",
    ),
];
const PACKAGES: [&str; 6] = [
    "frogspawn",
    "frogspawn-box",
    "frogspawn-glfw",
    "frogspawn-lwjgl",
    "frogspawn-alsa",
    "frogspawn-camera",
];

pub fn install(root: &Path) -> Result<String, Box<dyn Error>> {
    let root = &root.canonicalize()?;
    let made = root.join("target/flatpak-build");
    let files = made.join("files");
    if !files.is_dir() {
        return Err("Build the Flatpak once first, as the README says.".into());
    }
    let target = root.join("target/quick");
    build(root, &target)?;

    // Without what's only for finding faults: target/quick still has that. The
    // folder itself has to be there, for flatpak to put more in.
    let debug = files.join("lib/debug");
    gone(fs::remove_dir_all(&debug))?;
    fs::create_dir(&debug)?;
    for (from, to) in PARTS {
        let to = files.join(to);
        gone(fs::remove_file(&to))?;
        run(Command::new("strip")
            .arg("-o")
            .arg(&to)
            .arg(target.join("release").join(from)))?;
    }
    fs::copy(
        root.join("crates/frogspawn-alsa/sound.conf"),
        files.join("lib/frogspawn/sound.conf"),
    )?;
    copy(
        &root.join("data/blocks"),
        &files.join("share/frogspawn/blocks"),
    )?;
    // Its icons are in there twice: the desktop shows the ones in "export".
    for share in ["files/share/icons", "export/share/icons"] {
        copy(&root.join("data/icons"), &made.join(share))?;
    }

    let repo = root.join("target/quick-repo");
    run(Command::new("flatpak")
        .arg("build-export")
        .arg(&repo)
        .arg(&made))?;
    // From the folder it's in: as one file it would be packed and unpacked
    // again.
    run(Command::new("flatpak")
        .args(["install", "--user", "--noninteractive", "--reinstall"])
        .arg(&repo)
        .arg(APP))?;
    // It has to open too.
    run(Command::new("flatpak").args(["run", "--user", "--command=true", APP]))?;
    Ok("Installed what changed.".to_owned())
}

/// With the same compiler and libraries as the full build, but without its last
/// round of optimizing across crates.
fn build(root: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    let home = std::env::home_dir().ok_or("There's no home folder.")?;
    let cargo = home.join(".cargo");
    let mut build = Command::new("flatpak");
    build
        .args(["run", "--share=network"])
        .arg(format!("--filesystem={}", root.display()));
    for kept in ["registry", "git"] {
        let kept = cargo.join(kept);
        build.arg(format!("--filesystem={}:create", kept.display()));
    }
    build
        .arg(format!("--cwd={}", root.display()))
        .arg(format!("--env=CARGO_HOME={}", cargo.display()))
        .arg(format!("--env=CARGO_TARGET_DIR={}", target.display()))
        .arg("--env=CARGO_PROFILE_RELEASE_LTO=off")
        .arg("--env=CARGO_PROFILE_RELEASE_INCREMENTAL=true")
        .arg("--env=CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256")
        .arg("--env=PATH=/usr/lib/sdk/rust-stable/bin:/app/bin:/usr/bin")
        // Two at a time, to be kind to a laptop's memory.
        .args(["--command=cargo", "org.freedesktop.Sdk//26.08", "build"])
        .args(["--release", "--locked", "-j", "2"]);
    for package in PACKAGES {
        build.args(["-p", package]);
    }
    run(&mut build)
}

/// It's as well if there was nothing there.
fn gone(removed: std::io::Result<()>) -> std::io::Result<()> {
    match removed {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Everything in `from` into `to`, over what's there.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            gone(fs::remove_file(&to))?;
            fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}
