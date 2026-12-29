//! What's done to Frogspawn's own files now and then, by whoever works on it.
//! None of it is in the app.
//!
//! - `cargo run -p frogspawn-tasks sources` after `Cargo.lock` changes.
//! - `cargo run -p frogspawn-tasks java JDK LWJGL` after a change in `native`.
//! - `cargo run -p frogspawn-tasks quick` puts what changed into the Flatpak.

mod jar;
mod java;
mod quick;
mod sources;

use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let done = match words[..] {
        ["sources"] => sources::sync(&root),
        ["java", jdk, lwjgl] => java::compile(&root, Path::new(jdk), Path::new(lwjgl)),
        ["quick"] => quick::install(&root),
        _ => Err("Give it \"sources\", \"java JDK LWJGL\" or \"quick\".".into()),
    };
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs a program to its end, which has to be a good one.
fn run(program: &mut Command) -> Result<(), Box<dyn std::error::Error>> {
    let name = program.get_program().display().to_string();
    let ended = program
        .status()
        .map_err(|error| format!("{name}: {error}"))?;
    match ended.success() {
        true => Ok(()),
        false => Err(format!("{name} didn't finish: {ended}").into()),
    }
}
