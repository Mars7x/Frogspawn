//! Downloading files and checking each one before it's used.

use crate::store::write;
use crate::sum::{self, Sum};
use crate::{Error, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How many files download at once.
const AT_ONCE: usize = 12;
/// How many times one is tried.
const TRIES: u32 = 4;
/// The most a list or a description may be, in bytes.
const TEXT_LIMIT: u64 = 32 << 20;
/// And the most one file may be, where it isn't known how large it is.
const FILE_LIMIT: u64 = 2 << 30;

/// How a file is known to be the right one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Sha1(String),
    Sha256(String),
    Sha512(String),
    /// The SHA-1 is beside it, as Maven Central keeps them.
    Beside,
}

/// A file that's needed, and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub url: String,
    pub path: PathBuf,
    pub check: Check,
    /// In bytes, where it's said beforehand. Packs can be wrong about it, so
    /// whether it's the right file is for `check` alone to tell.
    pub size: Option<u64>,
}

impl File {
    /// Whether it's already here. What's written was checked first, so its
    /// size is enough to tell. Where that's not known, it's not empty: a
    /// computer that was cut off can leave one that is.
    pub fn is_here(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|found| match self.size {
            Some(size) => found.len() == size,
            None => found.len() > 0,
        })
    }
}

/// How far the downloads have got, shared with the window.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    /// Of what's begun.
    total: AtomicU64,
    /// What's known to come after that.
    coming: AtomicU64,
    pub stop: AtomicBool,
}

impl Progress {
    /// All there is to download, in bytes, as far as that's known.
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed) + self.coming.load(Ordering::Relaxed)
    }

    /// So many bytes will be downloaded later. Said before the first of it
    /// begins, so that the bar doesn't go back.
    pub fn expect(&self, bytes: u64) {
        self.coming.fetch_add(bytes, Ordering::Relaxed);
    }

    /// So many bytes are begun, of those that were to come if any were.
    pub(crate) fn begin(&self, bytes: u64) {
        let less = |coming: u64| coming.saturating_sub(bytes);
        self.coming
            .update(Ordering::Relaxed, Ordering::Relaxed, less);
        self.total.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn fraction(&self) -> f32 {
        let total = self.total().max(1);
        (self.done.load(Ordering::Relaxed) as f64 / total as f64).min(1.) as f32
    }

    pub fn check(&self) -> Result<()> {
        match self.stop.load(Ordering::Relaxed) {
            true => Err(Error::Stopped),
            false => Ok(()),
        }
    }
}

/// The most to download in a second, in bytes, all together. None is 0.
static LIMIT: AtomicU64 = AtomicU64::new(0);
/// When the next part may come, where there's a limit.
static NEXT: Mutex<Option<Instant>> = Mutex::new(None);

/// Downloads no faster than this, in bytes a second.
pub fn limit(speed: Option<u64>) {
    LIMIT.store(speed.unwrap_or(0), Ordering::Relaxed);
}

/// How long to wait after `read` bytes at `speed` a second.
fn wait(next: &mut Option<Instant>, now: Instant, read: usize, speed: u64) -> Duration {
    let from = next.filter(|next| *next > now).unwrap_or(now);
    let next = next.insert(from + Duration::from_secs_f64(read as f64 / speed as f64));
    next.duration_since(now)
}

/// Waits its turn, where there's a limit.
fn slow(read: usize) {
    let speed = LIMIT.load(Ordering::Relaxed);
    if speed > 0 {
        let wait = NEXT
            .lock()
            .map(|mut next| wait(&mut next, Instant::now(), read, speed));
        std::thread::sleep(wait.unwrap_or_default());
    }
}

/// How long nothing may come before it's taken as gone.
const QUIET: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });

pub struct Fetcher {
    agent: ureq::Agent,
    /// Only for tests, which have a server on this computer.
    plain: bool,
}

impl Default for Fetcher {
    fn default() -> Self {
        // One for all, so that connections that are open are used again.
        static ALL: OnceLock<ureq::Agent> = OnceLock::new();
        Fetcher {
            agent: ALL.get_or_init(|| Fetcher::new(false).agent).clone(),
            plain: false,
        }
    }
}

impl Fetcher {
    fn new(plain: bool) -> Fetcher {
        let agent = ureq::Agent::config_builder()
            .https_only(!plain)
            .user_agent(concat!("Frogspawn/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            // A connection that has gone quiet is given up, or it would be
            // waited for for ever, and Stop with it.
            .timeout_per_read(Some(QUIET))
            .max_idle_connections_per_host(AT_ONCE)
            .build()
            .into();
        Fetcher { agent, plain }
    }

    /// For tests: plain connections allowed.
    #[cfg(test)]
    pub fn plain() -> Fetcher {
        Fetcher::new(true)
    }

    fn open(&self, url: &str) -> Result<ureq::BodyReader<'static>> {
        if !self.plain && !trusted(url) {
            return Err(Error::Unknown(format!("the address {url}")));
        }
        let response = self
            .agent
            .get(url)
            .call()
            .map_err(|error| failed(url, error))?;
        Ok(response.into_body().into_reader())
    }

    /// Something short, such as a list.
    pub fn text(&self, url: &str) -> Result<Vec<u8>> {
        retry(|| {
            let mut bytes = Vec::new();
            self.open(url)?
                .take(TEXT_LIMIT)
                .read_to_end(&mut bytes)
                .map_err(|_| Error::Offline)?;
            Ok(bytes)
        })
    }

    /// Something short, asked for with `question`, which is JSON.
    pub fn ask(&self, url: &str, question: &[u8]) -> Result<Vec<u8>> {
        if !self.plain && !trusted(url) {
            return Err(Error::Unknown(format!("the address {url}")));
        }
        retry(|| {
            let request = self.agent.post(url).content_type("application/json");
            let response = request.send(question).map_err(|error| failed(url, error))?;
            let mut bytes = Vec::new();
            response
                .into_body()
                .into_reader()
                .take(TEXT_LIMIT)
                .read_to_end(&mut bytes)
                .map_err(|_| Error::Offline)?;
            Ok(bytes)
        })
    }

    /// Something short with a known SHA-1, kept at `path` once it's here.
    pub fn kept(&self, url: &str, sha1: &str, path: &Path) -> Result<Vec<u8>> {
        if let Ok(bytes) = std::fs::read(path)
            && sum::sum(sum::Kind::Sha1, &bytes) == sha1
        {
            return Ok(bytes);
        }
        let bytes = self.text(url)?;
        if sum::sum(sum::Kind::Sha1, &bytes) != sha1 {
            return Err(Error::Damaged(url.to_owned()));
        }
        write(path, &bytes)?;
        Ok(bytes)
    }

    /// Downloads those of `files` that aren't here, several at once.
    pub fn all(&self, files: &[File], progress: &Progress) -> Result<()> {
        let missing: Vec<&File> = files.iter().filter(|file| !file.is_here()).collect();
        progress.begin(missing.iter().filter_map(|file| file.size).sum());
        let queue = Mutex::new(missing.into_iter());
        let failed: Mutex<Option<Error>> = Mutex::new(None);
        let next = || queue.lock().ok().and_then(|mut queue| queue.next());
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    while let Some(file) = next() {
                        if let Err(error) = self.one(file, progress) {
                            // The rest is left: one that's missing is enough
                            // to not start.
                            while next().is_some() {}
                            if let Ok(mut failed) = failed.lock() {
                                failed.get_or_insert(error);
                            }
                        }
                    }
                });
            }
        });
        match failed.into_inner() {
            Ok(Some(error)) => Err(error),
            _ => Ok(()),
        }
    }

    /// Downloads one file, checks it and puts it in its place.
    pub fn one(&self, file: &File, progress: &Progress) -> Result<()> {
        retry(|| {
            let mut counted = 0;
            let result = self.attempt(file, progress, &mut counted);
            if result.is_err() {
                progress.done.fetch_sub(counted, Ordering::Relaxed);
            }
            result
        })
    }

    fn attempt(&self, file: &File, progress: &Progress, counted: &mut u64) -> Result<()> {
        progress.check()?;
        let check = match &file.check {
            Check::Beside => {
                let beside = self.text(&format!("{}.sha1", file.url))?;
                let beside = String::from_utf8_lossy(&beside);
                Check::Sha1(beside.split_whitespace().next().unwrap_or("").to_owned())
            }
            known => known.clone(),
        };
        let folder = file.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)?;
        let mut kept = tempfile::NamedTempFile::new_in(folder)?;
        let mut from = self.open(&file.url)?;
        let (kind, wanted) = match &check {
            Check::Sha256(wanted) => (sum::Kind::Sha256, wanted),
            Check::Sha512(wanted) => (sum::Kind::Sha512, wanted),
            Check::Sha1(wanted) => (sum::Kind::Sha1, wanted),
            Check::Beside => return Err(Error::Damaged(file.url.clone())),
        };
        let mut sum = Sum::new(kind);
        let mut buffer = vec![0; 64 << 10];
        let mut got = 0;
        loop {
            progress.check()?;
            let read = from.read(&mut buffer).map_err(|_| Error::Offline)?;
            if read == 0 {
                break;
            }
            slow(read);
            got += read as u64;
            // More than any file is.
            if got > FILE_LIMIT {
                return Err(Error::Damaged(file.url.clone()));
            }
            let part = &buffer[..read];
            sum.add(part);
            kept.write_all(part)?;
            if file.size.is_some() {
                *counted += read as u64;
                progress.done.fetch_add(read as u64, Ordering::Relaxed);
            }
        }
        if sum.written() != *wanted {
            return Err(Error::Damaged(file.url.clone()));
        }
        // The rest is told by its size. There are thousands of those, and to
        // wait for the disk each time would take minutes.
        if file.size.is_none() {
            kept.as_file().sync_all()?;
        }
        kept.persist(&file.path).map_err(|error| error.error)?;
        Ok(())
    }
}

fn failed(url: &str, error: ureq::Error) -> Error {
    match error {
        ureq::Error::StatusCode(code) => Error::Server(code),
        other => {
            log::info!("{url}: {other}");
            Error::Offline
        }
    }
}

/// Whether `url` is one of the few places game files come from.
pub(crate) fn trusted(url: &str) -> bool {
    let Some(host) = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
    else {
        return false;
    };
    let plain = host
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte));
    plain
        && (host.ends_with(".mojang.com")
            || host.ends_with(".minecraft.net")
            || ALSO.contains(&host))
}

/// Beside Mojang's: Java, libraries, the loaders, and Modrinth with the places its packs may take files from.
const ALSO: [&str; 13] = [
    "discovery.minecraftservices.com",
    "repo1.maven.org",
    "api.adoptium.net",
    "github.com",
    "meta.fabricmc.net",
    "maven.fabricmc.net",
    "meta.quiltmc.org",
    "maven.quiltmc.org",
    "maven.neoforged.net",
    "api.modrinth.com",
    "cdn.modrinth.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

/// Tries again, after a moment, what may only have been a hiccup.
fn retry<T>(mut attempt: impl FnMut() -> Result<T>) -> Result<T> {
    let mut tried = 1;
    loop {
        match attempt() {
            Err(Error::Offline | Error::Damaged(_) | Error::Server(429 | 500..))
                if tried < TRIES =>
            {
                std::thread::sleep(Duration::from_millis(300 << tried));
                tried += 1;
            }
            result => return result,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// A server that answers each path with what `answer` says.
    pub fn serve(answer: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                while lines
                    .next()
                    .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
                {}
                let (status, body) = match answer(first.split(' ').nth(1).unwrap()) {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        address
    }

    fn file(url: String, path: PathBuf, check: Check, size: Option<u64>) -> File {
        File {
            url,
            path,
            check,
            size,
        }
    }

    #[test]
    fn a_limit_is_for_all_of_them_together() {
        let (mut next, now) = (None, Instant::now());
        assert_eq!(wait(&mut next, now, 500, 1000), Duration::from_millis(500));
        assert_eq!(wait(&mut next, now, 500, 1000), Duration::from_secs(1));
        let later = now + Duration::from_secs(9);
        assert_eq!(
            wait(&mut next, later, 100, 1000),
            Duration::from_millis(100)
        );
    }

    /// One that stops halfway isn't waited for for ever.
    #[test]
    fn a_connection_gone_quiet_is_given_up() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut open = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhalf");
                open.push(stream);
            }
        });
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        let one = file(url, path.clone(), Check::Sha1(String::new()), Some(9));
        let progress = Progress::default();
        let gone = Fetcher::plain().one(&one, &progress);
        assert!(matches!(gone, Err(Error::Offline)), "{gone:?}");
        assert!(!path.exists());
        assert_eq!(progress.done.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn an_empty_file_isnt_here() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        let one = file(String::new(), path.clone(), Check::Beside, None);
        std::fs::write(&path, b"").unwrap();
        assert!(!one.is_here());
        std::fs::write(&path, b"a").unwrap();
        assert!(one.is_here());
    }

    #[test]
    fn downloads_and_checks() {
        let folder = tempfile::tempdir().unwrap();
        let sum = sum::sum(sum::Kind::Sha1, b"hello");
        let beside = sum.clone();
        let server = serve(move |path| match path {
            "/a" | "/b" => Some(b"hello".to_vec()),
            "/b.sha1" => Some(format!("{beside}  b\n").into_bytes()),
            _ => None,
        });
        let files = [
            file(
                format!("{server}/a"),
                folder.path().join("x/a"),
                Check::Sha1(sum),
                Some(5),
            ),
            file(
                format!("{server}/b"),
                folder.path().join("b"),
                Check::Beside,
                None,
            ),
        ];
        let progress = Progress::default();
        Fetcher::plain().all(&files, &progress).unwrap();
        assert!(files.iter().all(File::is_here));
        assert_eq!(progress.fraction(), 1.);
        assert_eq!(std::fs::read(folder.path().join("x/a")).unwrap(), b"hello");
    }

    #[test]
    fn what_comes_later_is_counted_from_the_start() {
        let progress = Progress::default();
        progress.expect(80);
        progress.begin(20);
        progress.done.fetch_add(20, Ordering::Relaxed);
        // It was among what was to come, and so is the rest.
        assert_eq!((progress.total(), progress.fraction()), (80, 0.25));
        progress.begin(60);
        assert_eq!((progress.total(), progress.fraction()), (80, 0.25));
        // More than was known of is added.
        progress.begin(20);
        assert_eq!(progress.total(), 100);
    }

    #[test]
    fn a_wrong_file_is_never_kept() {
        let folder = tempfile::tempdir().unwrap();
        let server = serve(|_| Some(b"something else".to_vec()));
        let wrong = file(
            format!("{server}/a"),
            folder.path().join("a"),
            Check::Sha1(sum::sum(sum::Kind::Sha1, b"hello")),
            Some(5),
        );
        let progress = Progress::default();
        let mut counted = 0;
        let result = Fetcher::plain().attempt(&wrong, &progress, &mut counted);
        assert!(matches!(result, Err(Error::Damaged(_))));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_missing_file_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let server = serve(|_| None);
        let gone = file(
            format!("{server}/a"),
            folder.path().join("a"),
            Check::Beside,
            None,
        );
        let result = Fetcher::plain().all(&[gone], &Progress::default());
        assert!(matches!(result, Err(Error::Server(404))));
    }

    #[test]
    fn only_known_places_are_trusted() {
        assert!(trusted("https://piston-meta.mojang.com/mc"));
        assert!(trusted("https://repo1.maven.org/maven2/a.jar"));
        for bad in [
            "http://piston-meta.mojang.com/mc",
            "https://mojang.com.example.org/",
            "https://evilmojang.com/",
            "https://repo1.maven.org@example.org/",
            "https://example.org?x.mojang.com/",
        ] {
            assert!(!trusted(bad), "{bad}");
        }
    }
}
