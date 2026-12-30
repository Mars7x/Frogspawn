//! Which of its resource packs the game uses, in which order, and which
//! shader: as its own settings have it, so what's chosen in its menus is seen
//! here, and the other way round.
//!
//! Until 1.6 they were texture packs, in a folder of that name. Until 1.7 the
//! game used one at a time, and until 1.13 it called one by its file alone.
//! Iris runs the shaders, and keeps which in a file of its own.

pub mod local_skin;

use crate::guard;
use crate::installation::Installation;
use crate::loader::{open, opened, part};
use crate::modrinth::Sort;
use crate::mods::{Added, folder, plain as plain_name};
use crate::store::Store;
use crate::{Error, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The release a version is, or is about as old as.
pub(crate) fn age(version: &str) -> (u32, u32, u32) {
    const NEW: u32 = u32::MAX;
    // Snapshots were called after their week for a long time.
    if let Some((year, rest)) = version.split_once('w')
        && let Ok(year) = year.parse::<u32>()
    {
        let week = rest.get(..2).and_then(|week| week.parse::<u32>().ok());
        return match year * 100 + week.unwrap_or(0) {
            ..1325 => (1, 5, 2),
            1325..1342 => (1, 6, 4),
            1342..1743 => (1, 12, 2),
            1743..2045 => (1, 16, 0),
            _ => (1, 17, 0),
        };
    }
    if ["a", "b", "c", "rd-", "inf-"]
        .iter()
        .any(|old| version.starts_with(old))
    {
        return (0, 0, 0);
    }
    let plain = version.split('-').next().unwrap_or_default();
    let mut parts = plain.split('.').map(|part| part.parse().unwrap_or(NEW));
    let mut next = || parts.next();
    (
        next().unwrap_or(NEW),
        next().unwrap_or(0),
        next().unwrap_or(0),
    )
}

/// Whether they're texture packs yet to `version`, in a folder of that name.
pub fn are_textures(version: &str) -> bool {
    age(version) < (1, 6, 0)
}

/// Whether Iris was ever made for `version`.
pub fn has_shaders(version: &str) -> bool {
    age(version) >= (1, 16, 5)
}

/// Whether the game uses only one of `sort` at a time.
pub fn one_at_a_time(sort: Sort, version: &str) -> bool {
    match sort {
        Sort::Textures => age(version) < (1, 7, 0),
        Sort::Shaders => true,
        Sort::Mod | Sort::Pack => false,
    }
}

const PACKS: &str = "resourcePacks:";
const UNFIT: &str = "incompatibleResourcePacks:";
/// The one there is, when there's only one.
const PACK: &str = "skin:";
const SHADER: &str = "shaderPack=";
const SHADES: &str = "enableShaders=";

const OPTIONS: &str = "options.txt";
const IRIS: &str = "config/iris.properties";

fn options(store: &Store, one: &Installation) -> PathBuf {
    one.game_folder(store).join(OPTIONS)
}

fn iris(store: &Store, one: &Installation) -> PathBuf {
    one.game_folder(store).join(IRIS)
}

/// More than such a file ever holds.
const LIMIT: u64 = 4 << 20;

/// A file's text: none if it isn't there yet. One that can't be read is an
/// error, so it's never taken for an empty one and written over.
fn read(store: &Store, one: &Installation, path: &Path) -> Result<Option<String>> {
    read_in(&one.game_folder(store), path)
}

fn read_in(game: &Path, path: &Path) -> Result<Option<String>> {
    match guard::read(game, path, LIMIT) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes);
            let bad = |_| Error::Damaged(path.display().to_string());
            text.map(Some).map_err(bad)
        }
        Err(Error::Disk(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The same to show, where one that can't be read says nothing.
fn seen(game: &Path, path: &str) -> String {
    let text = read_in(game, &game.join(path)).inspect_err(|error| log::warn!("Not read: {error}"));
    text.ok().flatten().unwrap_or_default()
}

fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| line.strip_prefix(key))
}

/// `text` with `value` after `key`, on the line it has or a new one.
fn with(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key}{value}");
    let mut found = false;
    let mut lines: Vec<&str> = Vec::new();
    for there in text.lines() {
        match there.starts_with(key) {
            true if found => {}
            true => {
                found = true;
                lines.push(&line);
            }
            false => lines.push(there),
        }
    }
    if !found {
        lines.push(&line);
    }
    lines.join("\n") + "\n"
}

/// Writes it if it's any different.
fn put(store: &Store, one: &Installation, path: &Path, was: &str, text: &str) -> Result<()> {
    match was == text {
        true => Ok(()),
        false => guard::write(&one.game_folder(store), path, text.as_bytes()),
    }
}

fn names(text: &str, key: &str) -> Option<Vec<String>> {
    serde_json::from_str(value(text, key)?).ok()
}

fn listed(names: &[String]) -> Result<String> {
    serde_json::to_string(names).map_err(|error| Error::Unknown(error.to_string()))
}

/// What the game calls the pack in `file`.
fn called(version: &str, file: &str) -> String {
    match age(version) >= (1, 13, 0) {
        true => format!("file/{file}"),
        false => file.to_owned(),
    }
}

/// The files of `sort` that are used, the one on top first.
pub fn used(store: &Store, one: &Installation, sort: Sort) -> Vec<String> {
    used_in(&one.game_folder(store), &one.version, sort)
}

/// The same, as the settings in the folder `game` say.
pub fn used_in(game: &Path, version: &str, sort: Sort) -> Vec<String> {
    match sort {
        Sort::Textures if one_at_a_time(sort, version) => {
            let text = seen(game, OPTIONS);
            value(&text, PACK).map(str::to_owned).into_iter().collect()
        }
        Sort::Textures => {
            let text = seen(game, OPTIONS);
            let names = names(&text, PACKS).unwrap_or_default().into_iter().rev();
            // One from before 1.13 has no folder before it still.
            let file = |name: String| match name.strip_prefix("file/") {
                Some(file) => file.to_owned(),
                None => name,
            };
            names.map(file).collect()
        }
        Sort::Shaders => {
            let text = seen(game, IRIS);
            let on = value(&text, SHADES) != Some("false");
            let shader = value(&text, SHADER).filter(|name| on && !name.is_empty());
            shader.map(plain).into_iter().collect()
        }
        Sort::Mod | Sort::Pack => Vec::new(),
    }
}

/// Has the game use those of `all` that are on. Of packs the first is on top;
/// where there can be only one, it's the first.
pub fn choose(store: &Store, one: &Installation, all: &[Added]) -> Result<()> {
    let of = |sort: Sort| all.iter().filter(move |added| added.sort == sort);
    let on = |sort: Sort| of(sort).filter(|added| added.on);
    let listed: Vec<&str> = of(Sort::Textures).map(|added| &*added.file).collect();
    choose_packs(store, one, &listed, &mut on(Sort::Textures))?;
    let path = iris(store, one);
    let was = read(store, one, &path)?.unwrap_or_default();
    let text = match on(Sort::Shaders).next() {
        Some(shader) => {
            let text = with(&was, SHADER, &escaped(&shader.file));
            with(&text, SHADES, "true")
        }
        // One that isn't in the list, such as a folder, is the player's own.
        None if used(store, one, Sort::Shaders)
            .iter()
            .any(|used| of(Sort::Shaders).any(|there| there.file == *used)) =>
        {
            with(&was, SHADES, "false")
        }
        None => return Ok(()),
    };
    put(store, one, &path, &was, &text)
}

fn choose_packs(
    store: &Store,
    one: &Installation,
    all: &[&str],
    on: &mut dyn Iterator<Item = &Added>,
) -> Result<()> {
    let path = options(store, one);
    // Before its first start it has none, and fills in the rest itself.
    let was = read(store, one, &path)?.unwrap_or_default();
    if one_at_a_time(Sort::Textures, &one.version) {
        let file = on.next().map(|added| added.file.as_str());
        let place = folder(store, one, Sort::Textures);
        // One in a folder isn't in the list, and stays.
        let off = |used: &str| all.contains(&used) || is_zip(used) || !place.join(used).exists();
        return match file.or_else(|| {
            value(&was, PACK)
                .filter(|used| off(used))
                .map(|_| "Default")
        }) {
            Some(file) => put(store, one, &path, &was, &with(&was, PACK, file)),
            None => Ok(()),
        };
    }
    // The game's are from the bottom up.
    let mut ours: Vec<String> = on.map(|added| called(&one.version, &added.file)).collect();
    ours.reverse();
    let there = names(&was, PACKS);
    if there.is_none() && ours.is_empty() {
        return Ok(());
    }
    let there = there.unwrap_or_else(|| match age(&one.version) >= (1, 13, 0) {
        true => vec!["vanilla".to_owned()],
        false => Vec::new(),
    });
    let place = folder(store, one, Sort::Textures);
    let used = ours.clone();
    let mut ours = ours.into_iter();
    let mut next = Vec::new();
    for name in there {
        let file = name.strip_prefix("file/").unwrap_or(&name);
        // The game's own and mods' stay where they are, and so do packs that
        // aren't zips.
        if is_zip(file) || name.starts_with("file/") && !place.join(file).exists() {
            if used.contains(&called(&one.version, file)) {
                next.extend(ours.next());
            }
        } else {
            next.push(name);
        }
    }
    next.extend(ours);
    put(store, one, &path, &was, &with(&was, PACKS, &listed(&next)?))
}

/// Whether it's one that's shown here.
pub(crate) fn is_zip(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(".zip")
}

/// Readies them for the game to start: it drops a pack that says it's for
/// another version, unless it was told that's fine.
pub fn ready(store: &Store, one: &Installation) -> Result<()> {
    let path = options(store, one);
    let Some(was) = read(store, one, &path)? else {
        return Ok(());
    };
    let (Some(used), Some(game)) = (names(&was, PACKS), format_of_game(store, one)) else {
        return Ok(());
    };
    let place = folder(store, one, Sort::Textures);
    let mut unfit = names(&was, UNFIT).unwrap_or_default();
    for name in used {
        let file = name.strip_prefix("file/").unwrap_or(&name);
        if !is_zip(file) || plain_name(file).is_err() {
            continue;
        }
        let pack = guard::open(&one.game_folder(store), &place.join(file));
        let fits = |file: &std::fs::File| {
            let about = file.metadata();
            about.is_ok_and(|about| about.len() <= crate::mods::LARGEST)
        };
        let Some((least, most)) = pack.ok().filter(fits).and_then(formats_of_pack) else {
            continue;
        };
        unfit.retain(|there| *there != name);
        if !(least..=most).contains(&game) {
            unfit.push(name);
        }
    }
    if unfit.is_empty() && value(&was, UNFIT).is_none() {
        return Ok(());
    }
    put(
        store,
        one,
        &path,
        &was,
        &with(&was, UNFIT, &listed(&unfit)?),
    )
}

/// The number of a format: alone, or before a smaller change's.
fn number(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_array()?.first()?.as_u64())
}

/// Which kind of pack the version of `one` takes, once it's here.
fn format_of_game(store: &Store, one: &Installation) -> Option<u64> {
    let mut jar = open(&store.version(&one.version).join("client.jar")).ok()?;
    let Ok(about) = part(&mut jar, "version.json") else {
        // From before the game said so itself.
        return Some(match age(&one.version) {
            (1, 13.., _) => 4,
            (1, 11.., _) => 3,
            (1, 9.., _) => 2,
            _ => 1,
        });
    };
    let about: Value = serde_json::from_slice(&about).ok()?;
    let version = about.get("pack_version")?;
    let named = |name: &str| version.get(name).and_then(Value::as_u64);
    version
        .as_u64()
        .or_else(|| named("resource"))
        .or_else(|| named("resource_major"))
}

/// The first and the last kind a pack says it's for.
fn formats_of_pack(pack: std::fs::File) -> Option<(u64, u64)> {
    let about = part(&mut opened(pack).ok()?, "pack.mcmeta").ok()?;
    let about: Value = serde_json::from_slice(&about).ok()?;
    let about = about.get("pack")?;
    let of = |name: &str| about.get(name).and_then(number);
    if let (Some(least), Some(most)) = (of("min_format"), of("max_format")) {
        return Some((least, most));
    }
    let one = of("pack_format")?;
    let Some(several) = about.get("supported_formats") else {
        return Some((one, one));
    };
    let ends = match several {
        Value::Array(ends) => (ends.first(), ends.last()),
        Value::Object(ends) => (ends.get("min_inclusive"), ends.get("max_inclusive")),
        only => (Some(only), Some(only)),
    };
    match ends {
        (Some(least), Some(most)) => Some((least.as_u64()?, most.as_u64()?)),
        _ => Some((one, one)),
    }
}

/// A name as such a file has it, where it has to be plain letters.
fn escaped(name: &str) -> String {
    let mut out = String::new();
    for (at, one) in name.chars().enumerate() {
        match one {
            '\\' => out.push_str("\\\\"),
            ' ' if at == 0 => out.push_str("\\ "),
            ' '..='~' => out.push(one),
            _ => {
                let mut units = [0; 2];
                for unit in one.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
        }
    }
    out
}

/// And back again.
fn plain(name: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut rest = name.trim_start().chars();
    while let Some(one) = rest.next() {
        let one = match one {
            '\\' => match rest.next() {
                Some('u') => {
                    let digits: String = rest.by_ref().take(4).collect();
                    units.extend(u16::from_str_radix(&digits, 16));
                    continue;
                }
                Some(one) => one,
                None => break,
            },
            one => one,
        };
        units.extend(one.encode_utf16(&mut [0; 2]).iter());
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{installation, mods};
    use std::io::Write as _;

    pub(super) fn zip(path: &Path, inner: &[(&str, &str)]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, text) in inner {
            let plain = zip::write::SimpleFileOptions::default();
            zip.start_file(*name, plain).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    const PACK: &str = r#"{"pack":{"pack_format":15,"description":"x"}}"#;

    /// An installation with these packs, put there by hand.
    pub(super) fn with_packs(
        version: &str,
        files: &[&str],
    ) -> (tempfile::TempDir, Store, Installation) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", version).unwrap();
        for file in files {
            let from = folder.path().join(file);
            zip(&from, &[("pack.mcmeta", PACK)]);
            mods::add_file(&store, &one, &from).unwrap();
        }
        (folder, store, one)
    }

    fn there(store: &Store, one: &Installation) -> Vec<(String, bool)> {
        let all = mods::list(store, one).into_iter();
        all.map(|added| (added.name, added.on)).collect()
    }

    fn on(name: &str) -> (String, bool) {
        (name.to_owned(), true)
    }

    fn off(name: &str) -> (String, bool) {
        (name.to_owned(), false)
    }

    #[test]
    fn how_old_versions_are() {
        for old in ["a1.2.6", "b1.7.3", "1.5.2", "13w16a"] {
            assert!(are_textures(old), "{old}");
            assert!(one_at_a_time(Sort::Textures, old));
        }
        for old in ["1.6.4", "13w26a"] {
            assert!(!are_textures(old) && one_at_a_time(Sort::Textures, old));
        }
        for new in ["1.7.10", "1.13", "1.21.1-pre1", "26.4.1", "25w14craftmine"] {
            assert!(!one_at_a_time(Sort::Textures, new), "{new}");
        }
        assert_eq!(called("1.12.2", "A.zip"), "A.zip");
        assert_eq!(called("18w10a", "A.zip"), "file/A.zip");
        assert!(!has_shaders("1.16.4") && !has_shaders("1.8.9"));
        assert!(has_shaders("1.16.5") && has_shaders("26.4.1") && has_shaders("22w11a"));
    }

    #[test]
    fn packs_are_used_in_their_order() {
        let (_folder, store, one) = with_packs("1.20.1", &["A.zip", "B.zip", "C.zip"]);
        // The last one added is on top.
        assert_eq!(there(&store, &one), [on("C"), on("B"), on("A")]);
        let text = || std::fs::read_to_string(options(&store, &one)).unwrap();
        assert_eq!(
            text(),
            "resourcePacks:[\"vanilla\",\"file/A.zip\",\"file/B.zip\",\"file/C.zip\"]\n"
        );
        // One that's off keeps its place.
        mods::turn(&store, &one, Sort::Textures, "B.zip", false).unwrap();
        assert_eq!(there(&store, &one), [on("C"), off("B"), on("A")]);
        assert!(!text().contains("B.zip"));
        let order = ["A.zip", "C.zip", "B.zip"].map(str::to_owned);
        mods::reorder(&store, &one, &order).unwrap();
        mods::turn(&store, &one, Sort::Textures, "B.zip", true).unwrap();
        assert_eq!(there(&store, &one), [on("A"), on("C"), on("B")]);
        let removed = mods::remove(&store, &one, Sort::Textures, "C.zip").unwrap();
        assert_eq!(there(&store, &one), [on("A"), on("B")]);
        mods::put_back(&store, &one, &removed).unwrap();
        assert_eq!(there(&store, &one), [on("A"), on("C"), on("B")]);
    }

    /// What was changed in the game's own menu is seen, and the rest of its
    /// settings are left alone.
    #[test]
    fn the_games_own_settings_are_the_ones() {
        let (_folder, store, one) = with_packs("1.20.1", &["A.zip", "B.zip"]);
        let path = options(&store, &one);
        let own = "version:3465\nresourcePacks:[\"vanilla\",\"file/B.zip\",\"fabric\",\"file/Mine\",\"file/A.zip\"]\nfov:0.5\n";
        std::fs::create_dir_all(folder(&store, &one, Sort::Textures).join("Mine")).unwrap();
        std::fs::write(&path, own).unwrap();
        assert_eq!(there(&store, &one), [on("A"), on("B")]);
        mods::reorder(&store, &one, &["B.zip".into(), "A.zip".into()]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "version:3465\nresourcePacks:[\"vanilla\",\"file/A.zip\",\"fabric\",\"file/Mine\",\"file/B.zip\"]\nfov:0.5\n"
        );
        std::fs::write(&path, "resourcePacks:[]\n").unwrap();
        assert_eq!(there(&store, &one), [off("B"), off("A")]);
    }

    #[test]
    fn old_versions_have_one_and_their_own_folder() {
        for (version, place) in [("1.5.2", "texturepacks"), ("1.6.4", "resourcepacks")] {
            let (_folder, store, one) = with_packs(version, &["A.zip", "B.zip"]);
            assert!(one.game_folder(&store).join(place).join("A.zip").exists());
            assert_eq!(there(&store, &one), [on("B"), off("A")]);
            mods::turn(&store, &one, Sort::Textures, "A.zip", true).unwrap();
            assert_eq!(there(&store, &one), [off("B"), on("A")]);
            let text = || std::fs::read_to_string(options(&store, &one)).unwrap();
            assert_eq!(text(), "skin:A.zip\n");
            mods::turn(&store, &one, Sort::Textures, "A.zip", false).unwrap();
            assert_eq!(text(), "skin:Default\n");
        }
        let (_folder, store, one) = with_packs("1.12.2", &["A.zip"]);
        let text = std::fs::read_to_string(options(&store, &one)).unwrap();
        assert_eq!(text, "resourcePacks:[\"A.zip\"]\n");
    }

    /// The packs go along to a version that has them elsewhere, and back.
    #[test]
    fn another_version_has_them_too() {
        let (_folder, store, mut one) = with_packs("1.5.2", &["A.zip", "B.zip"]);
        // As one was turned off once.
        let place = one.game_folder(&store).join("texturepacks");
        std::fs::rename(place.join("A.zip"), place.join("A.zip.disabled")).unwrap();
        let all = mods::list(&store, &one);
        assert!(place.join("A.zip").exists());
        let next = mods::Next {
            was: all.clone(),
            version: "1.20.1".into(),
            loader: None,
            all: all.clone(),
            new: Vec::new(),
            files: Vec::new(),
        };
        let (fetcher, progress) = Default::default();
        mods::apply(&fetcher, &store, &mut one, next, Some("Changed"), &progress).unwrap();
        let there = |store: &Store, one: &Installation| {
            assert_eq!(mods::list(store, one), all);
        };
        there(&store, &one);
        assert!(!place.join("A.zip").exists());
        mods::go_back(&store, &mut one).unwrap();
        there(&store, &one);
        assert!(place.join("A.zip").exists());
    }

    #[test]
    fn one_shader_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.20.1").unwrap();
        for file in ["Été.zip", "B.zip"] {
            let from = folder.path().join(file);
            zip(&from, &[("shaders/a.fsh", "")]);
            mods::add_file(&store, &one, &from).unwrap();
        }
        assert_eq!(there(&store, &one), [on("B"), off("Été")]);
        mods::turn(&store, &one, Sort::Shaders, "Été.zip", true).unwrap();
        assert_eq!(there(&store, &one), [off("B"), on("Été")]);
        let text = || std::fs::read_to_string(iris(&store, &one)).unwrap();
        assert_eq!(
            text(),
            "shaderPack=\\u00C9t\\u00E9.zip\nenableShaders=true\n"
        );
        mods::turn(&store, &one, Sort::Shaders, "Été.zip", false).unwrap();
        assert_eq!(there(&store, &one), [off("B"), off("Été")]);
        assert!(text().ends_with("enableShaders=false\n"));
        assert_eq!(plain(&escaped(" a\\b 🐸.zip")), " a\\b 🐸.zip");
        assert_eq!(plain("Sky\\: v1\\=2.zip"), "Sky: v1=2.zip");
    }

    /// A pack or a shader in a folder isn't in the list, and is still used.
    #[test]
    fn what_isnt_listed_stays_used() {
        let (_folder, store, one) = with_packs("1.5.2", &["A.zip"]);
        let place = folder(&store, &one, Sort::Textures).join("Mine");
        std::fs::create_dir_all(place).unwrap();
        std::fs::write(options(&store, &one), "skin:Mine\n").unwrap();
        std::fs::create_dir_all(iris(&store, &one).parent().unwrap()).unwrap();
        let shader = "shaderPack=Mine\nenableShaders=true\n";
        std::fs::write(iris(&store, &one), shader).unwrap();
        choose(&store, &one, &mods::list(&store, &one)).unwrap();
        let read = |path| std::fs::read_to_string(path).unwrap();
        assert_eq!(read(options(&store, &one)), "skin:Mine\n");
        assert_eq!(read(iris(&store, &one)), shader);
    }

    /// A pack and a shader can have the same name.
    #[test]
    fn a_pack_isnt_a_shader() {
        let (folder, store, one) = with_packs("1.20.1", &["A.zip"]);
        let from = folder.path().join("other/A.zip");
        std::fs::create_dir_all(from.parent().unwrap()).unwrap();
        zip(&from, &[("shaders/a.fsh", "")]);
        mods::add_file(&store, &one, &from).unwrap();
        let sorts = || {
            let all = mods::list(&store, &one).into_iter();
            let mut all: Vec<_> = all.map(|one| (one.sort == Sort::Shaders, one.on)).collect();
            all.sort_unstable();
            all
        };
        assert_eq!(sorts(), [(false, true), (true, true)]);
        mods::turn(&store, &one, Sort::Shaders, "A.zip", false).unwrap();
        assert_eq!(sorts(), [(false, true), (true, false)]);
        let removed = mods::remove(&store, &one, Sort::Textures, "A.zip").unwrap();
        assert_eq!(sorts(), [(true, false)]);
        mods::put_back(&store, &one, &removed).unwrap();
        assert_eq!(sorts(), [(false, true), (true, false)]);
    }

    /// The game's own settings are never lost to what can't be read.
    #[test]
    fn settings_that_cant_be_read_are_left_alone() {
        let (_folder, store, one) = with_packs("1.20.1", &["A.zip"]);
        let path = options(&store, &one);
        let own = b"name:\xff\nfov:0.5\n";
        std::fs::write(&path, own).unwrap();
        assert!(mods::turn(&store, &one, Sort::Textures, "A.zip", true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), own);
    }

    /// The game would drop one that's for another version.
    #[test]
    fn a_pack_for_another_version_stays_used() {
        let (_folder, store, one) = with_packs("1.20.1", &["A.zip", "B.zip"]);
        let place = folder(&store, &one, Sort::Textures);
        let old = r#"{"pack":{"pack_format":4,"supported_formats":[4,8],"description":""}}"#;
        zip(&place.join("B.zip"), &[("pack.mcmeta", old)]);
        // The game isn't here yet.
        ready(&store, &one).unwrap();
        let text = || std::fs::read_to_string(options(&store, &one)).unwrap();
        assert!(!text().contains(UNFIT));
        let jar = store.version("1.20.1").join("client.jar");
        zip(
            &jar,
            &[(
                "version.json",
                r#"{"pack_version":{"resource":15,"data":15}}"#,
            )],
        );
        ready(&store, &one).unwrap();
        assert!(text().contains("incompatibleResourcePacks:[\"file/B.zip\"]\n"));
        // It fits the next one.
        zip(&jar, &[("version.json", r#"{"pack_version":8}"#)]);
        ready(&store, &one).unwrap();
        assert!(text().contains("incompatibleResourcePacks:[\"file/A.zip\"]\n"));
        let new = r#"{"pack":{"min_format":[69,0],"max_format":104}}"#;
        zip(&place.join("A.zip"), &[("pack.mcmeta", new)]);
        let pack = std::fs::File::open(place.join("A.zip")).unwrap();
        assert_eq!(formats_of_pack(pack), Some((69, 104)));
    }
}
