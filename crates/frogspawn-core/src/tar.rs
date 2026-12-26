//! Reads a tar archive: as much of that as Java comes in. Files, folders and
//! links inside it, and nothing that would be outside.

use crate::guard;
use crate::{Error, Result};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

/// Everything in it comes in pieces of this size.
const PIECE: usize = 512;
/// How long a name can be that's written on its own.
const LONGEST: u64 = 1 << 16;

/// Unpacks all of `from` in the folder `to`.
pub(crate) fn unpack(mut from: impl Read, to: &Path) -> Result<()> {
    // A name or a link too long for the piece it's about comes before it.
    let (mut name, mut link) = (None, None);
    let mut piece = [0; PIECE];
    loop {
        from.read_exact(&mut piece).map_err(cut)?;
        if piece.iter().all(|byte| *byte == 0) {
            return Ok(());
        }
        let about = About::read(&piece)?;
        let mut inside = (&mut from).take(about.size);
        match about.kind {
            b'L' => name = Some(path(&long(&mut inside, about.size)?)),
            b'K' => link = Some(path(&long(&mut inside, about.size)?)),
            b'x' => {
                for (word, value) in records(&long(&mut inside, about.size)?) {
                    match word {
                        b"path" => name = Some(path(value)),
                        b"linkpath" => link = Some(path(value)),
                        _ => {}
                    }
                }
            }
            // About the archive as a whole.
            b'g' => {}
            kind => {
                let name = name.take().unwrap_or(about.name);
                let link = link.take().unwrap_or(about.link);
                put(kind, &name, &link, about.runs, &mut inside, to)?;
            }
        }
        // What's left of it, and what fills its last piece up.
        let left = inside.limit() + about.size.next_multiple_of(PIECE as u64) - about.size;
        let skipped = std::io::copy(&mut (&mut from).take(left), &mut std::io::sink())?;
        if skipped < left {
            return Err(cut(std::io::ErrorKind::UnexpectedEof.into()));
        }
    }
}

fn put(
    kind: u8,
    name: &Path,
    link: &Path,
    runs: bool,
    inside: &mut std::io::Take<impl Read>,
    to: &Path,
) -> Result<()> {
    // "./" on the front, or on its own, is the folder itself.
    let name: PathBuf = name
        .components()
        .filter(|part| *part != Component::CurDir)
        .collect();
    if name.as_os_str().is_empty() {
        return Ok(());
    }
    let place = to.join(&name);
    match kind {
        b'0' | 0 => {
            let size = inside.limit();
            if guard::put(to, &place, inside)? < size {
                return Err(cut(std::io::ErrorKind::UnexpectedEof.into()));
            }
            let mode = if runs { 0o755 } else { 0o644 };
            let file = guard::open(to, &place)?;
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        b'5' => {
            // The folders over what's put there are made with it.
            guard::to_be(to, &place.join("inside"))?;
        }
        b'2' if stays(&name, link) => symlink(link, guard::to_be(to, &place)?)?,
        // Links out of it, devices, pipes: a Java has none.
        _ => return Err(Error::Damaged(name.display().to_string())),
    }
    Ok(())
}

/// Whether a link at `name` to `link` leads to something that's in the same
/// archive.
fn stays(name: &Path, link: &Path) -> bool {
    let mut depth = name.components().count() - 1;
    link.components().all(|part| match part {
        Component::Normal(_) => {
            depth += 1;
            true
        }
        Component::CurDir => true,
        Component::ParentDir if depth > 0 => {
            depth -= 1;
            true
        }
        _ => false,
    })
}

/// What a piece says of what comes after it.
struct About {
    name: PathBuf,
    link: PathBuf,
    size: u64,
    kind: u8,
    runs: bool,
}

impl About {
    fn read(piece: &[u8; PIECE]) -> Result<About> {
        // Its own sum, worked out with spaces where that's written.
        let sum: u64 = piece.iter().map(|byte| u64::from(*byte)).sum();
        let written: u64 = piece[148..156].iter().map(|byte| u64::from(*byte)).sum();
        if number(&piece[148..156]) != Some(sum - written + 8 * u64::from(b' ')) {
            return Err(Error::Damaged("an archive".to_owned()));
        }
        let size = number(&piece[124..136]);
        let mut name = path(&piece[..100]);
        // The newer kind has the front of a long name at its end. In GNU's
        // that's something else.
        if piece[257..263] == *b"ustar\0" && piece[345] != 0 {
            name = path(&piece[345..500]).join(name);
        }
        Ok(About {
            name,
            link: path(&piece[157..257]),
            size: size.ok_or_else(|| Error::Damaged(name_of(piece)))?,
            kind: piece[156],
            runs: number(&piece[100..108]).is_some_and(|mode| mode & 0o100 != 0),
        })
    }
}

fn name_of(piece: &[u8]) -> String {
    path(&piece[..100]).display().to_string()
}

/// Its numbers are written in base 8.
fn number(bytes: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.trim_matches(|letter| letter == ' ' || letter == '\0');
    u64::from_str_radix(text, 8).ok()
}

fn path(bytes: &[u8]) -> PathBuf {
    let end = bytes.iter().position(|byte| *byte == 0);
    std::ffi::OsStr::from_bytes(&bytes[..end.unwrap_or(bytes.len())]).into()
}

fn long(inside: &mut impl Read, size: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if size > LONGEST || (inside.read_to_end(&mut bytes)? as u64) < size {
        return Err(Error::Damaged("a name in an archive".to_owned()));
    }
    Ok(bytes)
}

/// The words of a piece that says more, each `12 path=a/b` and a new line:
/// how long all of that is comes first.
fn records(mut bytes: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut all = Vec::new();
    while let Some(space) = bytes.iter().position(|byte| *byte == b' ') {
        let length = std::str::from_utf8(&bytes[..space]).unwrap_or_default();
        let length: usize = length.parse().unwrap_or_default();
        if length <= space + 1 || length > bytes.len() {
            break;
        }
        let (one, rest) = bytes.split_at(length);
        let one = &one[space + 1..length - 1];
        if let Some(at) = one.iter().position(|byte| *byte == b'=') {
            all.push((&one[..at], &one[at + 1..]));
        }
        bytes = rest;
    }
    all
}

fn cut(error: std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::UnexpectedEof => Error::Damaged("an archive that ends early".into()),
        _ => error.into(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One thing in an archive, as `tar` writes it.
    pub(crate) fn one(kind: u8, name: &str, link: &str, mode: u32, inside: &[u8]) -> Vec<u8> {
        let mut piece = [0; PIECE];
        piece[..name.len()].copy_from_slice(name.as_bytes());
        piece[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
        piece[124..135].copy_from_slice(format!("{:011o}", inside.len()).as_bytes());
        piece[148..156].fill(b' ');
        piece[156] = kind;
        piece[157..157 + link.len()].copy_from_slice(link.as_bytes());
        piece[257..265].copy_from_slice(b"ustar\x0000");
        let sum: u32 = piece.iter().map(|byte| u32::from(*byte)).sum();
        piece[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        let mut all = piece.to_vec();
        all.extend(inside);
        all.resize(all.len().next_multiple_of(PIECE), 0);
        all
    }

    fn unpacked(parts: &[Vec<u8>]) -> Result<tempfile::TempDir> {
        let folder = tempfile::tempdir().unwrap();
        let mut all = parts.concat();
        all.extend([0; PIECE * 2]);
        unpack(&*all, folder.path())?;
        Ok(folder)
    }

    #[test]
    fn unpacks_files_folders_and_links() {
        let long = format!("{}/x", "a".repeat(150));
        let record = format!(" path={long}\n");
        let record = format!("{}{record}", record.len() + 3);
        let folder = unpacked(&[
            one(b'5', "./", "", 0o755, b""),
            one(b'5', "jdk/empty/", "", 0o755, b""),
            one(b'0', "jdk/bin/java", "", 0o755, &[7; 700]),
            one(b'0', "jdk/legal/a/LICENSE", "", 0o644, b"yes"),
            one(b'2', "jdk/legal/b/LICENSE", "../a/LICENSE", 0o777, b""),
            one(b'x', "more", "", 0o644, record.as_bytes()),
            one(b'0', "short", "", 0o644, b"long"),
            one(b'L', "././@LongLink", "", 0o644, b"another\0"),
            one(b'0', "short", "", 0o644, b"too"),
        ]);
        let folder = folder.unwrap();
        let read = |name: &str| std::fs::read(folder.path().join(name)).unwrap();
        assert_eq!(read("jdk/bin/java"), [7; 700]);
        assert_eq!(read("jdk/legal/b/LICENSE"), b"yes");
        assert_eq!(
            (read(&long), read("another")),
            (b"long".into(), b"too".into())
        );
        assert!(folder.path().join("jdk/empty").is_dir());
        let mode = |name| folder.path().join(name).metadata().unwrap().permissions();
        assert_eq!(mode("jdk/bin/java").mode() & 0o777, 0o755);
        assert_eq!(mode("another").mode() & 0o777, 0o644);
    }

    #[test]
    fn nothing_goes_outside() {
        for (kind, name, link) in [
            (b'0', "../a", ""),
            (b'0', "/a", ""),
            (b'0', "a/../../b", ""),
            (b'2', "a", "/etc"),
            (b'2', "a/b", "../../c"),
            (b'1', "a", "/etc/passwd"),
            (b'6', "a", ""),
        ] {
            assert!(
                unpacked(&[one(kind, name, link, 0o644, b"")]).is_err(),
                "{name}"
            );
        }
        // Nor through a link that stays.
        let through = [one(b'2', "a", "b", 0, b""), one(b'0', "a/c", "", 0, b"")];
        assert!(unpacked(&through).is_err());
    }

    #[test]
    fn a_damaged_one_is_told() {
        let whole = one(b'0', "a", "", 0o644, &[1; 600]);
        let folder = tempfile::tempdir().unwrap();
        assert!(unpack(&whole[..900], folder.path()).is_err());
        assert!(unpack(&*whole, folder.path()).is_err());
        let mut wrong = whole;
        wrong[3] = b'b';
        assert!(unpacked(&[wrong]).is_err());
    }
}
