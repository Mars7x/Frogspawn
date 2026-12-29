//! Compiles the Java parts in `native` into the jars Frogspawn has. Only needed
//! after a change there: the jars are kept, so that building Frogspawn takes no
//! Java. The same files always make the same jars.

use crate::jar;
use std::error::Error;
use std::path::Path;
use std::process::Command;

/// With the folder of a JDK 8 and `lwjgl-2.9.4-nightly-20150209.jar`, which one
/// of them is put into.
pub fn compile(root: &Path, jdk: &Path, lwjgl: &Path) -> Result<String, Box<dyn Error>> {
    let native = root.join("native");
    for (name, with) in [("lwjgl2", Some(lwjgl)), ("start", None)] {
        let from = native.join(name);
        let mut files = Vec::new();
        jar::list(&from, "", &mut files)?;
        files.retain(|file| file.ends_with(".java"));
        files.sort();
        let out = tempfile::tempdir()?;
        let mut javac = Command::new(jdk.join("bin/javac"));
        javac
            .current_dir(&from)
            .args(["-nowarn", "-XDignore.symbol.file", "-encoding", "UTF-8"])
            .arg("-g:none")
            .arg("-d")
            .arg(out.path());
        if let Some(with) = with {
            javac.arg("-cp").arg(with.canonicalize()?);
        }
        crate::run(javac.args(&files))?;
        jar::pack(out.path(), &from.join(format!("{name}.jar")))?;
    }
    Ok("The jars are made.".to_owned())
}
