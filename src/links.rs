//! What a game would have the desktop open: a page on the web, or a folder of
//! its own. A game can't reach the desktop, so what it starts for that,
//! `xdg-open`, is `frogspawn-box` by another name, which sends the link here.
//! The launcher decides (`game.rs`): a game may only open something as whoever
//! plays clicks.

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::fs::File;
use std::io::Result;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The longest link there is, in bytes.
const LONGEST: usize = 4096;
/// How often it's looked whether the game is over.
const LOOK: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 200_000_000,
};

/// Listens for a game's links till it's dropped.
pub struct Links(Arc<AtomicBool>);

impl Links {
    /// Opens the socket `name` in `folder`.
    pub fn open(folder: &Path, name: &str, tell: impl Fn(String) + Send + 'static) -> Result<Self> {
        // A socket's path may only be short, so it's found by its folder.
        let folder = File::open(folder)?;
        let path = format!("/proc/self/fd/{}/{name}", folder.as_raw_fd());
        let _ = std::fs::remove_file(&path);
        let door = UnixDatagram::bind(&path)?;
        door.set_nonblocking(true)?;
        let over = Arc::new(AtomicBool::new(false));
        let is_over = over.clone();
        let listen = move || {
            let mut link = [0; LONGEST + 1];
            while !is_over.load(Ordering::Relaxed) {
                let mut waits = [PollFd::new(&door, PollFlags::IN)];
                let _ = poll(&mut waits, Some(&LOOK));
                let Ok(length) = door.recv(&mut link) else {
                    continue;
                };
                // A longer one is cut off.
                if length <= LONGEST
                    && let Ok(link) = std::str::from_utf8(&link[..length])
                {
                    tell(link.to_owned());
                }
            }
        };
        std::thread::Builder::new()
            .name("links".to_owned())
            .spawn(listen)?;
        Ok(Links(over))
    }
}

impl Drop for Links {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What a link leads to, of what may be opened.
#[derive(Debug, PartialEq, Eq)]
pub enum Leads {
    Page(String),
    /// To be shown among the files, never opened: the game wrote it.
    File(PathBuf),
}

/// Where `link` leads, from a game whose folder is `own`: to a page, or to
/// something of its own.
pub fn leads(link: &str, own: &Path) -> Option<Leads> {
    let plain = |byte: u8| byte.is_ascii_graphic() || !byte.is_ascii();
    if !link.bytes().all(plain) {
        return None;
    }
    let lower = link.to_ascii_lowercase();
    if ["https://", "http://"].iter().any(|kind| {
        lower
            .strip_prefix(kind)
            .is_some_and(|rest| !rest.is_empty())
    }) {
        return Some(Leads::Page(link.to_owned()));
    }
    let path = link.strip_prefix("file:")?;
    let path = path.strip_prefix("//").unwrap_or(path);
    // Links in it are followed first, so that none leads elsewhere.
    let path = PathBuf::from(decoded(path)?).canonicalize().ok()?;
    let about = path.metadata().ok()?;
    let fine = path.starts_with(own.canonicalize().ok()?) && (about.is_dir() || about.is_file());
    fine.then_some(Leads::File(path))
}

/// `%20` and the like as what they stand for.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut parts = text.split('%');
    bytes.extend(parts.next()?.bytes());
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        if !code.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        bytes.push(u8::from_str_radix(code, 16).ok()?);
        bytes.extend(rest.bytes());
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_pages_and_its_own_folders_are_opened() {
        let all = tempfile::tempdir().unwrap();
        let own = all.path().join("game");
        let packs = own.join("my packs");
        std::fs::create_dir_all(&packs).unwrap();
        std::fs::create_dir(all.path().join("other")).unwrap();
        std::os::unix::fs::symlink(all.path().join("other"), own.join("away")).unwrap();

        let page = "https://minecraft.net/?a=b%20c";
        assert_eq!(leads(page, &own), Some(Leads::Page(page.to_owned())));
        let own_folder = own.display();
        for link in [
            format!("file:{own_folder}/my%20packs/"),
            format!("file://{own_folder}/my%20packs"),
        ] {
            let packs = packs.canonicalize().unwrap();
            assert_eq!(leads(&link, &own), Some(Leads::File(packs)), "{link}");
        }
        for link in [
            "",
            "https://",
            "https://a b",
            "https://a\n",
            "mailto:a@b.c",
            "steam://run/1",
            "file:///etc/passwd",
            &format!("file:{own_folder}/away"),
            &format!("file:{own_folder}/../other"),
            &format!("file:{own_folder}/%2e%2e/other"),
            &format!("file:{own_folder}/my%2"),
            &format!("file:{own_folder}/none"),
        ] {
            assert_eq!(leads(link, &own), None, "{link}");
        }
    }

    #[test]
    fn a_link_comes_through() {
        let folder = tempfile::tempdir().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let links = Links::open(folder.path(), "links", move |link| {
            tell.send(link).unwrap();
        });
        let _links = links.unwrap();
        let game = UnixDatagram::unbound().unwrap();
        let to = folder.path().join("links");
        game.send_to(&[b'a'; LONGEST + 1], &to).unwrap();
        game.send_to(b"https://a.ca", &to).unwrap();
        let first = told.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first, "https://a.ca");
    }
}
