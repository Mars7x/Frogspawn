//! Mod loaders: which there are for a version of Minecraft, and putting one
//! on top of it.
//!
//! Fabric and Quilt are a few more libraries. NeoForge comes as an installer,
//! whose steps change a copy of the game: those are programs, so they're run
//! by whoever asks, in a sandbox, and never here.

use crate::fetch::{Check, Fetcher, File, Progress};
use crate::plan::Name;
use crate::store::{Store, inside, move_if_there, write};
use crate::sum;
use crate::version::{Arguments, Version};
use crate::{Error, Result, java};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

const FABRIC: &str = "https://meta.fabricmc.net/v2/versions";
const QUILT: &str = "https://meta.quiltmc.org/v3/versions";
const NEOFORGE: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";
/// The most a file inside an installer may be once it's unpacked.
const PART_LIMIT: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Fabric,
    NeoForge,
    Quilt,
}

impl Kind {
    /// In the order they're offered.
    pub const ALL: [Kind; 3] = [Kind::Fabric, Kind::NeoForge, Kind::Quilt];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Fabric => "Fabric",
            Kind::NeoForge => "NeoForge",
            Kind::Quilt => "Quilt",
        }
    }

    /// What Modrinth calls it.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Fabric => "fabric",
            Kind::NeoForge => "neoforge",
            Kind::Quilt => "quilt",
        }
    }

    pub fn from_id(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// The loaders whose mods it runs, by Modrinth's names, its own first.
    pub fn runs(self) -> &'static [&'static str] {
        match self {
            Kind::Fabric => &["fabric"],
            Kind::NeoForge => &["neoforge"],
            Kind::Quilt => &["quilt", "fabric"],
        }
    }
}

/// A loader an installation has.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Loader {
    pub kind: Kind,
    pub version: String,
}

/// The newest of each loader for each version of Minecraft.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered(BTreeMap<Kind, HashMap<String, String>>);

impl Offered {
    /// The one to use for `game`, if it's ready for it.
    pub fn of(&self, kind: Kind, game: &str) -> Option<Loader> {
        let version = self.0.get(&kind)?.get(game)?.clone();
        Some(Loader { kind, version })
    }

    pub fn has(&self, kind: Kind, game: &str) -> bool {
        self.0.get(&kind).is_some_and(|all| all.contains_key(game))
    }

    #[cfg(test)]
    pub fn only(kind: Kind, game: &str) -> Offered {
        let one = HashMap::from([(game.to_owned(), "1".to_owned())]);
        Offered(BTreeMap::from([(kind, one)]))
    }
}

/// What there is now, or what there was the last time there was internet.
pub fn offered(fetcher: &Fetcher, store: &Store) -> Result<Offered> {
    #[derive(Deserialize)]
    struct One {
        version: String,
        #[serde(default)]
        stable: bool,
    }
    let path = store.shared().join("loaders.json");
    // The same newest loader for every version of the game it's ready for.
    let same = |place: &str| -> Result<HashMap<String, String>> {
        let loaders: Vec<One> = read(&fetcher.text(&format!("{place}/loader"))?)?;
        let steady = loaders
            .iter()
            .find(|one| one.stable || (place == QUILT && !one.version.contains('-')))
            .or(loaders.first())
            .ok_or_else(|| Error::Unknown("no loaders".to_owned()))?;
        let games: Vec<One> = read(&fetcher.text(&format!("{place}/game"))?)?;
        let games = games.into_iter();
        Ok(games
            .map(|game| (game.version, steady.version.clone()))
            .collect())
    };
    let all = std::thread::scope(|scope| {
        let quilt = scope.spawn(|| same(QUILT));
        let neoforge = scope.spawn(|| {
            let list = fetcher.text(&format!("{NEOFORGE}/maven-metadata.xml"))?;
            Ok(neoforge(&String::from_utf8_lossy(&list)))
        });
        let fabric = same(FABRIC);
        let gone = |_| Err(Error::Stopped);
        [
            (Kind::Fabric, fabric),
            (Kind::Quilt, quilt.join().unwrap_or_else(gone)),
            (Kind::NeoForge, neoforge.join().unwrap_or_else(gone)),
        ]
    });
    let before = std::fs::read(&path).map_err(Error::from);
    let before: Option<Offered> = before.and_then(|bytes| read(&bytes)).ok();
    let mut found = before.clone().unwrap_or_default();
    let mut failed = None;
    for (kind, versions) in all {
        match versions {
            Ok(versions) => {
                found.0.insert(kind, versions);
            }
            Err(error) => {
                log::warn!("{} can’t be asked for: {error}", kind.name());
                failed = Some(error);
            }
        }
    }
    match failed {
        Some(error) if found.0.is_empty() => return Err(error),
        _ if before.as_ref() != Some(&found) => {
            let bytes =
                serde_json::to_vec(&found).map_err(|error| Error::Unknown(error.to_string()))?;
            write(&path, &bytes)?;
        }
        _ => {}
    }
    Ok(found)
}

/// The newest NeoForge for each version of Minecraft, out of Maven's list,
/// whose last is the newest. One that isn't a beta comes before one that is.
fn neoforge(list: &str) -> HashMap<String, String> {
    let mut found: HashMap<String, String> = HashMap::new();
    let versions = list
        .split("<version>")
        .skip(1)
        .filter_map(|part| part.split_once("</version>"));
    for (version, _) in versions {
        let Some(game) = neoforge_is_for(version) else {
            continue;
        };
        let beta = |version: &str| version.contains('-');
        if beta(version) && found.get(&game).is_some_and(|other| !beta(other)) {
            continue;
        }
        found.insert(game, version.to_owned());
    }
    found
}

/// The version of Minecraft a NeoForge is for: 21.1.90 is for 1.21.1, and
/// 26.4.1.5 is for 26.4.1.
fn neoforge_is_for(version: &str) -> Option<String> {
    let plain = version.split('-').next()?;
    let parts: Vec<u32> = plain
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    // Snapshots of the game say so after a plus.
    if version.contains('+') {
        return None;
    }
    let (start, big, small) = match parts[..] {
        [big, small, _] if (20..26).contains(&big) => ("1.", big, small),
        [year, drop, fix, _] if year >= 26 => match fix {
            0 => return Some(format!("{year}.{drop}")),
            _ => return Some(format!("{year}.{drop}.{fix}")),
        },
        _ => return None,
    };
    Some(match small {
        0 => format!("{start}{big}"),
        _ => format!("{start}{big}.{small}"),
    })
}

/// What a loader puts on top of the version it's for.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub main_class: String,
    #[serde(default)]
    pub arguments: Arguments,
    libraries: Vec<Extra>,
}

/// One of a loader's libraries, as Fabric says it or as an installer does.
#[derive(Clone, Debug, Deserialize)]
struct Extra {
    name: String,
    #[serde(default)]
    url: String,
    sha1: Option<String>,
    size: Option<u64>,
    downloads: Option<Downloads>,
}

#[derive(Clone, Debug, Deserialize)]
struct Downloads {
    artifact: Option<crate::version::Download>,
}

impl Extra {
    /// Its name and its file. One with no address is made by the installer.
    fn file(&self, store: &Store) -> Result<(Name, PathBuf, Option<File>)> {
        let name = Name::parse(&self.name)?;
        if let Some(artifact) = self
            .downloads
            .as_ref()
            .and_then(|all| all.artifact.as_ref())
        {
            let path = store.libraries().join(inside(&artifact.path)?);
            let file = (!artifact.url.is_empty()).then(|| File {
                url: artifact.url.clone(),
                path: path.clone(),
                check: Check::Sha1(artifact.sha1.clone()),
                size: Some(artifact.size),
            });
            return Ok((name, path, file));
        }
        let within = name.path();
        let path = store.libraries().join(inside(&within)?);
        let file = File {
            url: format!("{}/{within}", self.url.trim_end_matches('/')),
            path: path.clone(),
            check: self.sha1.clone().map_or(Check::Beside, Check::Sha1),
            size: self.size,
        };
        Ok((name, path, Some(file)))
    }
}

impl Profile {
    pub(crate) fn files(&self, store: &Store) -> Result<Vec<(Name, PathBuf, Option<File>)>> {
        self.libraries.iter().map(|one| one.file(store)).collect()
    }
}

/// Where `loader` for `game` is kept.
pub(crate) fn folder(store: &Store, loader: &Loader, game: &str) -> Result<PathBuf> {
    let name = format!("{}-{}-{game}", loader.kind.id(), loader.version);
    Ok(store.shared().join("loaders").join(inside(&name)?))
}

/// `loader`'s description, kept once it's here.
pub fn describe(
    fetcher: &Fetcher,
    store: &Store,
    loader: &Loader,
    game: &str,
    progress: &Progress,
) -> Result<Profile> {
    let folder = folder(store, loader, game)?;
    let kept = folder.join("profile.json");
    if let Ok(bytes) = std::fs::read(&kept) {
        return read(&bytes);
    }
    let bytes = match loader.kind {
        Kind::Fabric | Kind::Quilt => {
            let place = match loader.kind {
                Kind::Fabric => FABRIC,
                _ => QUILT,
            };
            fetcher.text(&format!(
                "{place}/loader/{game}/{}/profile/json",
                loader.version
            ))?
        }
        Kind::NeoForge => {
            let version = &loader.version;
            let installer = File {
                url: format!("{NEOFORGE}/{version}/neoforge-{version}-installer.jar"),
                path: folder.join("installer.jar"),
                check: Check::Beside,
                size: None,
            };
            if !installer.is_here() {
                fetcher.one(&installer, progress)?;
            }
            part(&mut open(&installer.path)?, "version.json")?
        }
    };
    let profile = read(&bytes)?;
    write(&kept, &bytes)?;
    Ok(profile)
}

/// A program an installer runs, to be run in a sandbox: it may read `reads`
/// and change `writes`, and needs no internet.
#[derive(Clone, Debug)]
pub struct Step {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub reads: PathBuf,
    pub writes: PathBuf,
}

/// Runs a [`Step`] to its end.
pub type Run<'a> = &'a (dyn Fn(&Step) -> Result<()> + Sync);

#[derive(Deserialize)]
struct Install {
    #[serde(default)]
    data: HashMap<String, Sided>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<Extra>,
}

#[derive(Deserialize)]
struct Sided {
    client: String,
}

#[derive(Deserialize)]
struct Processor {
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    outputs: HashMap<String, String>,
    #[serde(default)]
    sides: Vec<String>,
}

/// Runs what `loader`'s installer has to do, once: the game's own files and
/// the Java it needs must be here.
pub fn install(
    fetcher: &Fetcher,
    store: &Store,
    loader: &Loader,
    version: &Version,
    progress: &Progress,
    run: Run,
) -> Result<()> {
    if !matches!(loader.kind, Kind::NeoForge) {
        return Ok(());
    }
    let folder = folder(store, loader, &version.id)?;
    let done = folder.join("installed");
    if done.exists() {
        return Ok(());
    }
    let installer = folder.join("installer.jar");
    let mut jar = open(&installer)?;
    let install: Install = read(&part(&mut jar, "install_profile.json")?)?;
    let tools = install.libraries.iter().map(|one| one.file(store));
    let tools: Vec<_> = tools.collect::<Result<_>>()?;
    let tools: Vec<File> = tools.into_iter().filter_map(|(.., file)| file).collect();
    fetcher.all(&tools, progress)?;

    // Everything it makes goes in here, and on to the libraries once it's
    // all right.
    let making = store.making();
    std::fs::create_dir_all(&making)?;
    let work = tempfile::tempdir_in(&making)?;
    let root = work.path();
    let made = root.join("libraries");
    let library = |name: &str| -> Result<PathBuf> {
        let path = Name::parse(name)?.path();
        let path = inside(&path)?;
        let here = store.libraries().join(path);
        Ok(match here.exists() {
            true => here,
            false => made.join(path),
        })
    };
    let mut values: HashMap<String, String> = HashMap::new();
    for (key, sided) in &install.data {
        let value = sided.client.as_str();
        let value = if let Some(name) = bracketed(value) {
            text(&library(name)?)
        } else if let Some(plain) = quoted(value) {
            plain.to_owned()
        } else {
            let name = value.trim_start_matches('/');
            let path = root.join(inside(name)?);
            write(&path, &part(&mut jar, name)?)?;
            text(&path)
        };
        values.insert(key.clone(), value);
    }
    let client = store.version(&version.id).join("client.jar");
    for (key, value) in [
        ("SIDE", "client".to_owned()),
        ("MINECRAFT_JAR", text(&client)),
        ("MINECRAFT_VERSION", version.id.clone()),
        ("ROOT", text(root)),
        ("INSTALLER", text(&installer)),
        ("LIBRARY_DIR", text(&made)),
    ] {
        values.insert(key.to_owned(), value);
    }
    let fill = |word: &str| match bracketed(word) {
        Some(name) => library(name).map(|path| text(&path)),
        None => Ok(filled(word, &values)),
    };
    let java = java::program(store, version.java_version.major_version);
    let ours =
        |one: &&Processor| one.sides.is_empty() || one.sides.iter().any(|side| side == "client");
    for processor in install.processors.iter().filter(ours) {
        progress.check()?;
        let args = processor.args.iter().map(|word| fill(word));
        let args: Vec<String> = args.collect::<Result<_>>()?;
        let after = |option: &str| {
            let at = args.iter().position(|word| word == option)?;
            args.get(at + 1)
        };
        for path in args.iter().map(Path::new) {
            if path.starts_with(root)
                && let Some(parent) = path.parent()
            {
                std::fs::create_dir_all(parent)?;
            }
        }
        // Mojang's names for things, which the step would download: there's
        // no internet where it runs, and this way they're checked too.
        if after("--task").is_some_and(|task| task == "DOWNLOAD_MOJMAPS") {
            let from = version.downloads.get("client_mappings");
            let (Some(from), Some(to)) = (from, after("--output")) else {
                return Err(Error::Unknown("no names from Mojang".to_owned()));
            };
            let names = File {
                url: from.url.clone(),
                path: PathBuf::from(to),
                check: Check::Sha1(from.sha1.clone()),
                size: Some(from.size),
            };
            fetcher.all(&[names], progress)?;
            continue;
        }
        let jar = library(&processor.jar)?;
        let mut classpath = vec![text(&jar)];
        for name in &processor.classpath {
            classpath.push(text(&library(name)?));
        }
        let mut words: Vec<OsString> = vec![
            "-Xmx2G".into(),
            format!("-Djava.io.tmpdir={}", text(root)).into(),
            "-cp".into(),
            classpath.join(":").into(),
            main_class(&jar)?.into(),
        ];
        words.extend(args.into_iter().map(OsString::from));
        run(&Step {
            program: java.clone(),
            args: words,
            reads: store.shared(),
            writes: root.to_owned(),
        })?;
        for (path, wanted) in &processor.outputs {
            let (path, wanted) = (filled(path, &values), filled(wanted, &values));
            let wanted = quoted(&wanted).unwrap_or(&wanted);
            let bytes = std::fs::read(&path)?;
            if sum::sum(sum::Kind::Sha1, &bytes) != wanted {
                return Err(Error::Damaged(path));
            }
        }
    }
    for sided in install.data.values() {
        if let Some(name) = bracketed(&sided.client) {
            let path = Name::parse(name)?.path();
            let to = store.libraries().join(inside(&path)?);
            let from = made.join(&path);
            // What a step left could be anything: only a plain file is kept.
            let plain = std::fs::symlink_metadata(&from).is_ok_and(|found| found.is_file());
            if plain && !to.exists() {
                move_if_there(&from, &to)?;
            }
        }
    }
    write(&done, b"")
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn bracketed(word: &str) -> Option<&str> {
    word.strip_prefix('[')?.strip_suffix(']')
}

fn quoted(word: &str) -> Option<&str> {
    word.strip_prefix('\'')?.strip_suffix('\'')
}

/// `word` with each `{NAME}` that `values` has in its place.
fn filled(word: &str, values: &HashMap<String, String>) -> String {
    let mut all = String::new();
    let mut rest = word;
    while let Some((before, after)) = rest.split_once('{') {
        all.push_str(before);
        match after.split_once('}') {
            Some((name, after)) if values.contains_key(name) => {
                all.push_str(&values[name]);
                rest = after;
            }
            _ => {
                all.push('{');
                rest = after;
            }
        }
    }
    all + rest
}

/// A jar, open to read from.
pub type Jar = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

pub fn open(path: &Path) -> Result<Jar> {
    opened(std::fs::File::open(path)?)
}

/// The same, of a file somebody chose, which can be anything: `not` is what's
/// wrong if it isn't packed at all.
pub fn chosen(path: &Path, not: Error) -> Result<Jar> {
    let mut file = std::fs::File::open(path)?;
    let mut start = [0; 2];
    if file.read_exact(&mut start).is_err() || start != *b"PK" {
        return Err(not);
    }
    file.rewind()?;
    opened(file)
}

/// The same, of a file that's open.
pub fn opened(file: std::fs::File) -> Result<Jar> {
    zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|error| Error::Damaged(error.to_string()))
}

/// One file out of a jar.
pub fn part(jar: &mut Jar, name: &str) -> Result<Vec<u8>> {
    let from = jar
        .by_name(name)
        .map_err(|error| Error::Damaged(format!("{name}: {error}")))?;
    let mut bytes = Vec::new();
    from.take(PART_LIMIT).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The program a jar starts, from what it says of itself.
fn main_class(jar: &Path) -> Result<String> {
    let manifest = part(&mut open(jar)?, "META-INF/MANIFEST.MF")?;
    // A long line goes on in the next, after a space.
    let manifest = String::from_utf8_lossy(&manifest).replace("\r\n", "\n");
    let manifest = manifest.replace("\n ", "");
    manifest
        .lines()
        .find_map(|line| line.strip_prefix("Main-Class:"))
        .map(|name| name.trim().to_owned())
        .ok_or_else(|| Error::Unknown("a tool that starts nothing".to_owned()))
}

fn read<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|error| Error::Unknown(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neoforge_says_what_its_for() {
        for (version, game) in [
            ("20.4.237", Some("1.20.4")),
            ("21.0.167", Some("1.21")),
            ("21.1.90", Some("1.21.1")),
            ("26.4.0.34-beta", Some("26.4")),
            ("26.4.1.5-beta", Some("26.4.1")),
            ("26.1.0.0-alpha.1+snapshot-1", None),
            ("0.25w14craftmine.3-beta", None),
        ] {
            assert_eq!(neoforge_is_for(version).as_deref(), game, "{version}");
        }
        let list = "<version>21.1.1-beta</version><version>21.1.2</version>\
                    <version>21.1.3-beta</version><version>21.1.4</version>";
        assert_eq!(neoforge(list)["1.21.1"], "21.1.4");
    }

    #[test]
    fn fills_in_what_it_knows() {
        let values = HashMap::from([("ROOT".to_owned(), "/r{SIDE}".to_owned())]);
        assert_eq!(filled("{ROOT}/a{B}", &values), "/r{SIDE}/a{B}");
        assert_eq!(filled("{", &values), "{");
    }

    #[test]
    fn libraries_as_fabric_says_them() {
        let profile: Profile = read(
            br#"{"mainClass":"Knot","arguments":{"game":[],"jvm":["-Da= b "]},"libraries":[
            {"name":"org.ow2.asm:asm:9.10.1","url":"https://maven.fabricmc.net/","sha1":"ab","size":3},
            {"name":"org.quiltmc:quilt-loader:0.30.0","url":"https://maven.quiltmc.org/repository/release/"}]}"#,
        )
        .unwrap();
        let files = profile.files(&Store::new("/s")).unwrap();
        let first = files[0].2.as_ref().unwrap();
        assert_eq!(
            first.url,
            "https://maven.fabricmc.net/org/ow2/asm/asm/9.10.1/asm-9.10.1.jar"
        );
        assert_eq!(first.check, Check::Sha1("ab".into()));
        assert_eq!(files[1].2.as_ref().unwrap().check, Check::Beside);
    }
}
