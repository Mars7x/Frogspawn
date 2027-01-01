//! Files in a game's own folder, which any mod can put anything in: a link to
//! somewhere else, a pipe that never ends, a file as large as the disk. All
//! that's read or written there goes through here, and stays there.

use crate::{Error, Result};
use rustix::fs::{CWD, Dir, FileType, Mode, OFlags, fstat, mkdirat, openat};
use rustix::io::Errno;
use std::fs::File;
use std::io::Read;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// A place in a folder that's held open: whatever is done to the folders over
/// it since, it's still the one that was looked at.
#[derive(Debug)]
pub struct Place {
    _folder: OwnedFd,
    path: PathBuf,
}

impl AsRef<Path> for Place {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

fn no_place(path: &Path) -> Error {
    Error::Damaged(path.display().to_string())
}

/// Opens the folder `path` in `root`, through no links. Where `make`, those
/// that aren't there are made.
fn folder(root: &Path, path: &Path, make: bool) -> Result<OwnedFd> {
    let how = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let step = how | OFlags::NOFOLLOW;
    if make {
        std::fs::create_dir_all(root)?;
    }
    let mut at = openat(CWD, root, how, Mode::empty()).map_err(std::io::Error::from)?;
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(no_place(path));
        };
        let next = match openat(&at, name, step, Mode::empty()) {
            Err(Errno::NOENT) if make => {
                match mkdirat(&at, name, Mode::from_raw_mode(0o755)) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(error) => return Err(std::io::Error::from(error).into()),
                }
                openat(&at, name, step, Mode::empty())
            }
            opened => opened,
        };
        at = match next {
            Ok(next) => next,
            // A link, or no folder.
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(no_place(path)),
            Err(error) => return Err(std::io::Error::from(error).into()),
        };
    }
    Ok(at)
}

/// `path`, which is in `root`, as what's inside it.
fn within<'a>(root: &Path, path: &'a Path) -> Result<&'a Path> {
    path.strip_prefix(root).map_err(|_| no_place(path))
}

#[cfg(target_os = "linux")]
fn folder_path(folder: &OwnedFd) -> Result<PathBuf> {
    Ok(Path::new("/proc/self/fd").join(folder.as_raw_fd().to_string()))
}

// Darwin has no procfs. Resolve only after the directory walk with NOFOLLOW.
#[cfg(target_os = "ios")]
fn folder_path(folder: &OwnedFd) -> Result<PathBuf> {
    let path = rustix::fs::getpath(folder).map_err(std::io::Error::from)?;
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(path.as_bytes())))
}

fn place(root: &Path, path: &Path, make: bool) -> Result<Place> {
    let inner = within(root, path)?;
    let (Some(over), Some(name)) = (inner.parent(), inner.file_name()) else {
        return Err(no_place(path));
    };
    let folder = folder(root, over, make)?;
    let path = folder_path(&folder)?;
    Ok(Place {
        path: path.join(name),
        _folder: folder,
    })
}

/// Where `path` in `root` is. What's there itself may still be a link.
pub fn there(root: &Path, path: &Path) -> Result<Place> {
    place(root, path, false)
}

/// The same, to put something at: the folders over it are made.
pub fn to_be(root: &Path, path: &Path) -> Result<Place> {
    place(root, path, true)
}

/// Holds the folder `path` in `root` open. Its path leads to that one folder,
/// whatever is put in its place since.
pub fn hold(root: &Path, path: &Path) -> Result<Place> {
    let folder = folder(root, within(root, path)?, false)?;
    Ok(Place {
        path: folder_path(&folder)?,
        _folder: folder,
    })
}

/// Whether `path` in `root` is a folder, and no link to one.
pub fn is_folder(root: &Path, path: &Path) -> bool {
    within(root, path).is_ok_and(|inner| folder(root, inner, false).is_ok())
}

/// The files right in the folder `path` in `root`, and when each was changed.
pub fn files(root: &Path, path: &Path) -> Result<Vec<(PathBuf, SystemTime)>> {
    let top = folder(root, within(root, path)?, false)?;
    let mut files = Vec::new();
    for entry in Dir::read_from(&top).map_err(std::io::Error::from)? {
        let entry = entry.map_err(std::io::Error::from)?;
        let name = std::ffi::OsStr::from_bytes(entry.file_name().to_bytes());
        // Links are none, and it may be gone since.
        if let Ok(file) = open_in(&top, name.as_ref())
            && let Ok(about) = file.metadata()
        {
            files.push((path.join(name), about.modified()?));
        }
    }
    Ok(files)
}

/// Opens a file that is one: no link, folder or pipe.
pub fn open(root: &Path, path: &Path) -> Result<File> {
    let inner = within(root, path)?;
    let (Some(over), Some(name)) = (inner.parent(), inner.file_name()) else {
        return Err(no_place(path));
    };
    let file = open_in(&folder(root, over, false)?, name.as_ref());
    let file = file.map_err(|error| match error {
        Some(error) => std::io::Error::from(error).into(),
        None => no_place(path),
    })?;
    match is_hollow(&file) {
        true => Err(no_place(path)),
        false => Ok(file),
    }
}

fn open_in(folder: &OwnedFd, name: &Path) -> std::result::Result<File, Option<Errno>> {
    // Opening a pipe would wait for someone to write to it.
    let how = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = match openat(folder, name, how, Mode::empty()) {
        Err(Errno::LOOP) => return Err(None),
        opened => opened.map_err(Some)?,
    };
    let kind = FileType::from_raw_mode(fstat(&file).map_err(Some)?.st_mode);
    match kind {
        FileType::RegularFile => Ok(file.into()),
        _ => Err(None),
    }
}

/// A file's contents, unless it's larger than `limit`.
pub fn read(root: &Path, path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open(root, path)?.take(limit + 1).read_to_end(&mut bytes)?;
    match bytes.len() as u64 > limit {
        true => Err(no_place(path)),
        false => Ok(bytes),
    }
}

/// Writes a file whole or not at all.
pub fn write(root: &Path, path: &Path, contents: &[u8]) -> Result<()> {
    crate::store::write(to_be(root, path)?.as_ref(), contents)
}

/// Writes all there is of `from` to a file, whole or not at all. How much that
/// was.
pub fn put(root: &Path, path: &Path, from: &mut impl Read) -> Result<u64> {
    let to = to_be(root, path)?;
    let folder = to.as_ref().parent().unwrap_or(root);
    let mut kept = tempfile::NamedTempFile::new_in(folder)?;
    let size = std::io::copy(from, &mut kept)?;
    kept.persist(to.as_ref()).map_err(|error| error.error)?;
    Ok(size)
}

/// Moves what's at `from` in one folder to `to` in another, if it's there.
pub fn shift((from_root, from): (&Path, &Path), (to_root, to): (&Path, &Path)) -> Result<()> {
    let from = match there(from_root, from) {
        Err(Error::Disk(error)) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        from => from?,
    };
    if std::fs::symlink_metadata(&from).is_err() {
        return Ok(());
    }
    Ok(std::fs::rename(from, to_be(to_root, to)?)?)
}

/// Goes through every file in the folder `path` in `root` and those in it,
/// telling its place in that folder, and leaving out links and the like.
/// Folders are told too, before what's in them, without a file.
pub fn walk(
    root: &Path,
    path: &Path,
    each: &mut dyn FnMut(&Path, Option<File>) -> Result<()>,
) -> Result<()> {
    let top = folder(root, within(root, path)?, false)?;
    walk_in(&top, Path::new(""), 0, each)
}

/// How deep folders can be in each other.
const DEEPEST: usize = 64;

fn walk_in(
    folder: &OwnedFd,
    inner: &Path,
    depth: usize,
    each: &mut dyn FnMut(&Path, Option<File>) -> Result<()>,
) -> Result<()> {
    if depth > DEEPEST {
        return Err(no_place(inner));
    }
    let mut names = Vec::new();
    for entry in Dir::read_from(folder).map_err(std::io::Error::from)? {
        let entry = entry.map_err(std::io::Error::from)?;
        let name = entry.file_name().to_bytes();
        if name != b"." && name != b".." {
            names.push(std::ffi::OsStr::from_bytes(name).to_owned());
        }
    }
    names.sort();
    let how = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    for name in names {
        let path = inner.join(&name);
        match openat(folder, &name, how, Mode::empty()) {
            Ok(next) => {
                each(&path, None)?;
                walk_in(&next, &path, depth + 1, each)?;
            }
            Err(Errno::NOTDIR | Errno::LOOP) => match open_in(folder, name.as_ref()) {
                Ok(file) if is_hollow(&file) => return Err(no_place(&path)),
                Ok(file) => each(&path, Some(file))?,
                // Gone since, or nothing to keep.
                Err(None | Some(Errno::NOENT | Errno::NXIO)) => {}
                Err(Some(error)) => return Err(std::io::Error::from(error).into()),
            },
            Err(Errno::NOENT) => {}
            Err(error) => return Err(std::io::Error::from(error).into()),
        }
    }
    Ok(())
}

/// Whether a file only says it's huge: reading that would take hours. Some
/// mods keep files that are larger than what's in them, but not like this.
fn is_hollow(file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    const HUGE: u64 = 64 << 30;
    let about = file.metadata();
    about.is_ok_and(|about| about.len() > HUGE && about.len() / 64 > about.blocks() * 512)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn nothing_leaves_the_folder() {
        let temp = tempfile::tempdir().unwrap();
        let (root, other) = (temp.path().join("game"), temp.path().join("other"));
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("secret"), "s").unwrap();
        symlink(&other, root.join("config/out")).unwrap();
        symlink(other.join("secret"), root.join("link")).unwrap();
        for bad in ["config/out/secret", "config/out/new/a", "../other/secret"] {
            assert!(write(&root, &root.join(bad), b"x").is_err(), "{bad}");
            assert!(read(&root, &root.join(bad), 9).is_err(), "{bad}");
        }
        assert!(put(&root, &root.join("config/out/b"), &mut &b"x"[..]).is_err());
        let (own, out) = (root.join("a"), root.join("config/out/secret"));
        assert!(shift((&root, &out), (&root, &own)).is_err());
        std::fs::write(&own, "a").unwrap();
        assert!(shift((&root, &own), (&root, &out)).is_err());
        assert!(shift((&root, &root.join("none")), (&root, &out)).is_ok());
        std::fs::remove_file(own).unwrap();
        assert!(open(&root, &root.join("link")).is_err());
        assert!(open(&root, &root.join("config")).is_err());
        assert!(!other.join("new").exists());
        // A link itself is replaced, not what it leads to.
        write(&root, &root.join("link"), b"mine").unwrap();
        write(&root, &root.join("a/b/c"), b"deep").unwrap();
        assert_eq!(read(&root, &root.join("a/b/c"), 4).unwrap(), b"deep");
        assert!(read(&root, &root.join("a/b/c"), 3).is_err());
        assert_eq!(std::fs::read(other.join("secret")).unwrap(), b"s");
        let mut seen = Vec::new();
        walk(&root, &root, &mut |path, file| {
            seen.push((path.to_owned(), file.is_some()));
            Ok(())
        })
        .unwrap();
        let seen: Vec<_> = seen
            .iter()
            .map(|(p, f)| (p.to_str().unwrap(), *f))
            .collect();
        assert_eq!(
            seen,
            [
                ("a", false),
                ("a/b", false),
                ("a/b/c", true),
                ("config", false),
                ("link", true)
            ]
        );
    }

    #[test]
    fn a_file_with_nothing_in_it_isnt_read_for_hours() {
        let temp = tempfile::tempdir().unwrap();
        let file = File::create(temp.path().join("a")).unwrap();
        let mut read = 0;
        for (size, right) in [(1 << 30, true), (1 << 40, false)] {
            file.set_len(size).unwrap();
            let walked = walk(temp.path(), temp.path(), &mut |_, _| {
                read += 1;
                Ok(())
            });
            assert_eq!(walked.is_ok(), right);
        }
        assert_eq!(read, 1);
        assert!(open(temp.path(), &temp.path().join("a")).is_err());
    }

    #[test]
    fn a_pipe_isnt_waited_for() {
        let temp = tempfile::tempdir().unwrap();
        let pipe = temp.path().join("a.zip");
        rustix::fs::mknodat(CWD, &pipe, FileType::Fifo, Mode::from_raw_mode(0o600), 0).unwrap();
        assert!(open(temp.path(), &pipe).is_err());
        walk(temp.path(), temp.path(), &mut |_, _| {
            panic!("it’s left out")
        })
        .unwrap();
    }
}
