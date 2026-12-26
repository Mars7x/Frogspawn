//! Packs compiled Java classes. The same files always make the same jar.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{DateTime, ZipWriter};

pub fn pack(folder: &Path, jar: &Path) -> Result<String, Box<dyn Error>> {
    let mut names = Vec::new();
    list(folder, "", &mut names)?;
    names.sort();
    let mut out = ZipWriter::new(File::create(jar)?);
    let how = SimpleFileOptions::default().last_modified_time(DateTime::default());
    for name in &names {
        out.start_file(name, how)?;
        out.write_all(&fs::read(folder.join(name))?)?;
    }
    out.finish()?;
    Ok(format!("{} files", names.len()))
}

/// Every file in a folder and those inside it, as they're named in the jar.
fn list(folder: &Path, inside: &str, names: &mut Vec<String>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(folder.join(inside))? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "a file's name isn't text")?;
        let name = if inside.is_empty() {
            name
        } else {
            format!("{inside}/{name}")
        };
        if entry.file_type()?.is_dir() {
            list(folder, &name, names)?;
        } else {
            names.push(name);
        }
    }
    Ok(())
}
