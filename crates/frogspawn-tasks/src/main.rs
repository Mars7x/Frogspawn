//! What's done to Frogspawn's own files now and then, by whoever works on it.
//! None of it is in the app.
//!
//! - `cargo run -p frogspawn-tasks sources` after `Cargo.lock` changes.
//! - `cargo run -p frogspawn-tasks jar FOLDER JAR` is for the `build.sh` of the
//!   Java parts.

mod jar;
mod sources;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["sources"] => sources::sync(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")),
        ["jar", folder, jar] => jar::pack(Path::new(folder), Path::new(jar)),
        _ => Err("Give it either \"sources\" or \"jar FOLDER JAR\".".into()),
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
