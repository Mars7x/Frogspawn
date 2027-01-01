//! The Java a version runs on: Eclipse Temurin's, which has the same releases
//! for both kinds of computer and keeps getting security fixes for old ones.

use crate::fetch::{Check, Fetcher, File, Progress};
use crate::store::{Store, is_old};
use crate::{Arch, Error, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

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
    newest(fetcher, store, major, arch).map(Some)
}

fn newest(fetcher: &Fetcher, store: &Store, major: u32, arch: Arch) -> Result<File> {
    let path = store.shared().join("java").join(format!("{major}.tar.gz"));
    package(fetcher, major, arch, "jre", path)
}

/// Prepare the compiler in a private scratch directory for source exporters.
/// Never replace the Java runtime an installation may already be using.
pub fn compiler(
    fetcher: &Fetcher,
    major: u32,
    scratch: &Path,
    progress: &Progress,
) -> Result<PathBuf> {
    let home = scratch.join("jdk");
    let archive = package(
        fetcher,
        major,
        Arch::here(),
        "jdk",
        scratch.join("jdk.tar.gz"),
    )?;
    progress.begin(archive.size.unwrap_or(0));
    fetch(fetcher, &archive, &home, progress)?;
    Ok(home)
}

fn package(fetcher: &Fetcher, major: u32, arch: Arch, image: &str, path: PathBuf) -> Result<File> {
    let arch = match arch {
        Arch::X86_64 => "x64",
        Arch::Aarch64 => "aarch64",
    };
    let list = fetcher.text(&format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot\
         ?architecture={arch}&image_type={image}&os=linux&vendor=eclipse"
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
    Ok(File {
        url: package.link,
        path,
        check: Check::Sha256(package.checksum),
        size: Some(package.size),
    })
}

/// Downloads and unpacks what [`wanted`] found.
pub fn install(
    fetcher: &Fetcher,
    store: &Store,
    major: u32,
    archive: &File,
    progress: &Progress,
) -> Result<()> {
    // Two installations made one after the other want the same one.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = loop {
        match ONE.try_lock() {
            Ok(one) => break one,
            Err(TryLockError::Poisoned(one)) => break one.into_inner(),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
        progress.check()?;
    };
    if program(store, major).exists() {
        return Ok(());
    }
    progress.begin(archive.size.unwrap_or(0));
    fetch(fetcher, archive, &store.java(major), progress)
}

/// Which archive it's from, kept in its folder.
const FROM: &str = "from.txt";
/// After the name of one that takes the place of another.
const NEW: &str = ".new";
/// How long till it's looked for again.
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn fetch(fetcher: &Fetcher, archive: &File, to: &Path, progress: &Progress) -> Result<()> {
    fetcher.one(archive, progress)?;
    let from = match &archive.check {
        Check::Sha256(sum) => sum,
        _ => "",
    };
    let result = unpack(&archive.path, to, from);
    let _ = std::fs::remove_file(&archive.path);
    result
}

/// Downloads newer releases of those that are here, which fix holes in them.
/// They're used from the next time Frogspawn opens: a game may be running on
/// those there are.
pub fn renew(fetcher: &Fetcher, store: &Store, arch: Arch) -> Result<()> {
    let folder = store.shared().join("java");
    let mut result = Ok(());
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if let Some(major) = name.to_str().and_then(|name| name.parse().ok()) {
            // The others are looked for whatever becomes of one.
            result = result.and(renew_one(fetcher, store, major, arch));
        }
    }
    result
}

fn renew_one(fetcher: &Fetcher, store: &Store, major: u32, arch: Arch) -> Result<()> {
    let folder = store.shared().join("java");
    let from = store.java(major).join(FROM);
    let looked = std::fs::metadata(&from).and_then(|from| from.modified());
    if looked.is_ok_and(|looked| looked.elapsed().is_ok_and(|ago| ago < WEEK)) {
        return Ok(());
    }
    let archive = newest(fetcher, store, major, arch)?;
    let to = folder.join(format!("{major}{NEW}"));
    let here = std::fs::read_to_string(&from).unwrap_or_default();
    if !matches!(&archive.check, Check::Sha256(sum) if *sum == here) && !to.exists() {
        let archive = File {
            path: folder.join(format!("{major}{NEW}.tar.gz")),
            ..archive
        };
        fetch(fetcher, &archive, &to, &Progress::default())?;
    }
    // It's looked for again in a week.
    Ok(std::fs::write(&from, here)?)
}

/// Puts those that [`renew`] got in the place of the older ones. For when no
/// game runs.
pub fn put_renewed(store: &Store) -> Result<()> {
    let folder = store.shared().join("java");
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        // Left by one that was stopped as it was unpacked.
        if name.as_encoded_bytes().starts_with(b".tmp") && is_old(&entry) {
            let path = entry.path();
            let _ = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir_all(&path));
            continue;
        }
        let major = name.to_str().and_then(|name| name.strip_suffix(NEW));
        let Some(major) = major.and_then(|major| major.parse().ok()) else {
            continue;
        };
        let old = tempfile::tempdir_in(&folder)?;
        match std::fs::rename(store.java(major), old.path().join("java")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => std::fs::rename(entry.path(), store.java(major))?,
        }
    }
    Ok(())
}

/// Unpacks the one folder inside `archive` as `to`, whole or not at all. `from`
/// is the archive's sum.
fn unpack(archive: &Path, to: &Path, from: &str) -> Result<()> {
    let folder = to.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let beside = tempfile::tempdir_in(folder)?;
    let file = std::io::BufReader::new(std::fs::File::open(archive)?);
    crate::tar::unpack(flate2::read::GzDecoder::new(file), beside.path())?;
    let inner = std::fs::read_dir(beside.path())?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| path.join("bin/java").exists())
        .ok_or_else(|| Error::Unknown("no Java in its archive".to_owned()))?;
    std::fs::write(inner.join(FROM), from)?;
    // All of it is on the disk before it's taken as there.
    #[cfg(target_os = "linux")]
    rustix::fs::syncfs(std::fs::File::open(&inner)?).map_err(std::io::Error::from)?;
    #[cfg(target_os = "ios")]
    std::fs::File::open(&inner)?.sync_all()?;
    std::fs::rename(inner, to)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads the Temurin JDK used for first-run preparation"]
    fn first_run_compiler() {
        let scratch = tempfile::tempdir().unwrap();
        let home = compiler(
            &Fetcher::default(),
            25,
            scratch.path(),
            &Progress::default(),
        )
        .unwrap();
        let output = std::process::Command::new(home.join("bin/javac"))
            .arg("-version")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stdout.starts_with(b"javac 25"));
    }

    #[test]
    fn unpacks_the_folder_inside() {
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("java.tar.gz");
        let mut bytes = crate::tar::tests::one(b'0', "jdk-17-jre/bin/java", "", 0o755, b"hi");
        bytes.extend([0; 1024]);
        let out = std::fs::File::create(&archive).unwrap();
        let mut packed = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
        std::io::Write::write_all(&mut packed, &bytes).unwrap();
        packed.finish().unwrap();

        let store = Store::new(folder.path());
        unpack(&archive, &store.java(17), "sum").unwrap();
        assert_eq!(std::fs::read(program(&store, 17)).unwrap(), b"hi");
        assert_eq!(std::fs::read(store.java(17).join(FROM)).unwrap(), b"sum");
    }

    #[test]
    fn a_newer_one_takes_the_olders_place() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let write = |folder: &str, what: &str| {
            let bin = store.shared().join("java").join(folder).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join("java"), what).unwrap();
        };
        write("17", "old");
        write("21", "same");
        write("17.new", "new");
        put_renewed(&store).unwrap();
        assert_eq!(std::fs::read(program(&store, 17)).unwrap(), b"new");
        assert_eq!(std::fs::read(program(&store, 21)).unwrap(), b"same");
        let left = std::fs::read_dir(store.shared().join("java")).unwrap();
        assert_eq!(left.count(), 2);
    }
}
