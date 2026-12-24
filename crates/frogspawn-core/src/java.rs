//! The Java a version runs on: Eclipse Temurin's, which has the same releases
//! for both kinds of computer and keeps getting security fixes for old ones.

use crate::fetch::{Check, Fetcher, File, Progress};
use crate::store::Store;
use crate::{Arch, Error, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

#[derive(Deserialize)]
struct Release {
    binary: Binary,
}

#[derive(Deserialize)]
struct Binary {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    link: String,
    checksum: String,
    size: u64,
}

/// The `java` program of the Java kept for `major`.
pub fn program(store: &Store, major: u32) -> PathBuf {
    store.java(major).join("bin/java")
}

/// Which archive to download for `major`, or none if it's here.
pub fn wanted(fetcher: &Fetcher, store: &Store, major: u32, arch: Arch) -> Result<Option<File>> {
    if program(store, major).exists() {
        return Ok(None);
    }
    let arch = match arch {
        Arch::X86_64 => "x64",
        Arch::Aarch64 => "aarch64",
    };
    let list = fetcher.text(&format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot\
         ?architecture={arch}&image_type=jre&os=linux&vendor=eclipse"
    ));
    let list = list.map_err(|error| match error {
        // It's been paused before, over their own safety: said, not got round.
        Error::Server(_) => Error::NoJava,
        other => other,
    })?;
    let releases: Vec<Release> =
        serde_json::from_slice(&list).map_err(|error| Error::Unknown(error.to_string()))?;
    let package = releases
        .into_iter()
        .next()
        .ok_or_else(|| Error::Unknown(format!("Java {major}")))?
        .binary
        .package;
    Ok(Some(File {
        url: package.link,
        path: store.shared().join("java").join(format!("{major}.tar.gz")),
        check: Check::Sha256(package.checksum),
        size: Some(package.size),
    }))
}

/// Downloads and unpacks what [`wanted`] found.
pub fn install(
    fetcher: &Fetcher,
    store: &Store,
    major: u32,
    archive: &File,
    progress: &Progress,
) -> Result<()> {
    progress
        .total
        .fetch_add(archive.size.unwrap_or(0), Ordering::Relaxed);
    fetcher.one(archive, progress)?;
    let result = unpack(&archive.path, &store.java(major));
    let _ = std::fs::remove_file(&archive.path);
    result
}

/// Unpacks the one folder inside `archive` as `to`, whole or not at all.
fn unpack(archive: &Path, to: &Path) -> Result<()> {
    let folder = to.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let beside = tempfile::tempdir_in(folder)?;
    let file = std::io::BufReader::new(std::fs::File::open(archive)?);
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    // Nothing is unpacked outside the folder: `unpack` leaves out paths and
    // links that would be.
    tar.unpack(beside.path())?;
    let inner = std::fs::read_dir(beside.path())?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| path.join("bin/java").exists())
        .ok_or_else(|| Error::Unknown("no Java in its archive".to_owned()))?;
    std::fs::rename(inner, to)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_the_folder_inside() {
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("java.tar.gz");
        let out = std::fs::File::create(&archive).unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            out,
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "jdk-17-jre/bin/java", &b"hi"[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();

        let store = Store::new(folder.path());
        unpack(&archive, &store.java(17)).unwrap();
        assert_eq!(std::fs::read(program(&store, 17)).unwrap(), b"hi");
    }
}
