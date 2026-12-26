//! Why a game stopped, as far as what it left behind says.
//!
//! Minecraft writes a report as it crashes, and mod loaders say what went
//! wrong as they start. Both name mods in a few set ways; where they don't,
//! the first mod whose code was running is the likeliest.

use crate::guard;
use crate::installation::Installation;
use crate::loader::{Jar, opened, part};
use crate::looks;
use crate::modrinth::Sort;
use crate::mods::{self, Added};
use crate::store::Store;
use crate::worlds::contents;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The most of a log that's read, from its end.
const LOG: u64 = 1 << 20;
/// The most lines shown.
const LINES: usize = 400;
/// And how much of each.
const LONGEST: usize = 2000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crash {
    pub cause: Cause,
    /// What the game said of it, to read or to pass on.
    pub report: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Cause {
    /// This mod, by its file and its name.
    Mod(String, String),
    /// It needed more memory than it may have.
    Memory,
    #[default]
    Unknown,
}

/// Looks into what `one` left behind since `began`, in seconds since 1970.
pub fn look(store: &Store, one: &Installation, began: u64) -> Crash {
    let reports = one.game_folder(store).join("crash-reports");
    let text = written(&reports, began)
        .or_else(|| end_of(&one.folder(store).join("log.txt"), LOG))
        .unwrap_or_default();
    let mods = mods::list(store, one).into_iter();
    let folder = mods::folder(store, one, Sort::Mod);
    let mods = mods.filter(|added| added.on && added.sort == Sort::Mod);
    let game = one.game_folder(store);
    let known = mods.map(|added| known(&game, &folder, added)).collect();
    Crash {
        cause: cause(&text, known),
        report: shown(&text),
    }
}

/// Whether `one`, which ended by itself as if all were well, broke off: the
/// versions before 1.6 say so of a crash too. They write what went wrong where
/// they run, and stop.
pub fn broke_off(store: &Store, one: &Installation, began: u64) -> bool {
    if looks::age(&one.version) >= (1, 6, 0) {
        return false;
    }
    if written(&one.game_folder(store).join("crash-reports"), began).is_some() {
        return true;
    }
    let log = end_of(&one.folder(store).join("log.txt"), LOG).unwrap_or_default();
    let mut lines = log.lines().rev().map(str::trim);
    if !lines.any(|line| line.ends_with("Stopping!")) {
        return false;
    }
    let mut trace = lines
        .skip_while(|line| line.is_empty())
        .take_while(|line| line.starts_with("at ") || line.starts_with("... "));
    trace.any(|line| {
        let runs = |of| {
            line.strip_prefix("at ")
                .is_some_and(|line| line.starts_with(of))
        };
        line.contains(".run(") && (runs("net.minecraft.client.") || runs("com.mojang.minecraft."))
    })
}

/// The newest report written since `began`.
fn written(folder: &Path, began: u64) -> Option<String> {
    if !std::fs::symlink_metadata(folder).ok()?.is_dir() {
        return None;
    }
    let since = UNIX_EPOCH + Duration::from_secs(began);
    let all = std::fs::read_dir(folder).ok()?.flatten();
    let all = all.filter(|entry| entry.path().extension().is_some_and(|end| end == "txt"));
    let newest = all
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .filter(|(at, _): &(SystemTime, _)| *at >= since)
        .max()?;
    let bytes = contents(&newest.1).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The last of a log, without the form the game writes it in.
pub(crate) fn end_of(path: &Path, most: u64) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(most);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut plain = String::new();
    for line in text.lines() {
        let inside = line.trim_start();
        if inside.starts_with("<log4j:Event") || inside.starts_with("</log4j:Event") {
            continue;
        }
        let mut line = line.to_owned();
        for mark in [
            "<log4j:Message><![CDATA[",
            "<log4j:Throwable><![CDATA[",
            "]]></log4j:Message>",
            "]]></log4j:Throwable>",
        ] {
            line = line.replace(mark, "");
        }
        plain.push_str(line.trim_end());
        plain.push('\n');
    }
    Some(plain)
}

/// The part to show: a report from its top, where it says what happened, and
/// a log's last lines.
fn shown(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let from = match text.contains("---- Minecraft Crash Report ----") {
        true => 0,
        false => lines.len().saturating_sub(LINES),
    };
    let some = lines[from..].iter().take(LINES);
    let short = |line: &str| line.chars().take(LONGEST).collect::<String>();
    let some: Vec<String> = some.map(|line| without_pass(&short(line))).collect();
    some.join("\n")
}

/// `line` without the pass Minecraft's servers know a player by, which older
/// versions write down. A report may be sent to anyone.
fn without_pass(line: &str) -> String {
    let inside = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    let mut plain = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("eyJ") {
        let (before, after) = rest.split_at(at);
        let end = after.find(|letter| !inside(letter)).unwrap_or(after.len());
        plain.push_str(before);
        plain.push_str(if end > 40 { "(hidden)" } else { &after[..end] });
        rest = &after[end..];
    }
    plain + rest
}

/// A mod, with the ids it goes by.
struct Known {
    added: Added,
    ids: Vec<String>,
    jar: Option<Jar>,
}

fn known(game: &Path, folder: &Path, added: Added) -> Known {
    let jar = (added.size <= mods::LARGEST).then(|| guard::open(game, &folder.join(&added.file)));
    let mut jar = jar.and_then(|jar| opened(jar.ok()?).ok());
    let ids = jar.as_mut().map(ids).unwrap_or_default();
    Known { added, ids, jar }
}

/// What a mod calls itself, for each loader it's made for.
fn ids(jar: &mut Jar) -> Vec<String> {
    let mut ids = Vec::new();
    let json = |bytes: Vec<u8>| serde_json::from_slice::<serde_json::Value>(&bytes).ok();
    let fabric = part(jar, "fabric.mod.json").ok().and_then(json);
    let fabric = fabric.as_ref().and_then(|about| about.get("id")?.as_str());
    ids.extend(fabric.map(str::to_owned));
    let quilt = part(jar, "quilt.mod.json").ok().and_then(json);
    let quilt = quilt.as_ref();
    let quilt = quilt.and_then(|about| about.pointer("/quilt_loader/id")?.as_str());
    ids.extend(quilt.map(str::to_owned));
    for name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        let text = part(jar, name).unwrap_or_default();
        let text = String::from_utf8_lossy(&text).into_owned();
        // Its own come before those it needs, which are in tables of theirs.
        let own = text.split("[[dependencies").next().unwrap_or_default();
        ids.extend(own.lines().filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let value = value.split('#').next()?.trim();
            (name.trim() == "modId").then(|| value.trim_matches(['"', '\'']).to_owned())
        }));
    }
    ids.retain(|id| id.len() > 1);
    ids.dedup();
    ids
}

/// What comes just before a mod's id where something is wrong with it.
const NAMED: [&str; 6] = [
    "provided by '",
    "from mod ",
    "apply for mod ",
    "failed for mod ",
    "Mod ID: '",
    "-- MOD ",
];

fn cause(text: &str, mut mods: Vec<Known>) -> Cause {
    if text.contains("java.lang.OutOfMemoryError") {
        return Cause::Memory;
    }
    let found = |one: &Known| Cause::Mod(one.added.file.clone(), one.added.name.clone());
    for line in text.lines() {
        // NeoForge says which file it was.
        let file = ["Mod file:", "Mod File:"].iter().find_map(|mark| {
            let (_, path) = line.split_once(mark)?;
            path.trim().rsplit(['/', '\\']).next()
        });
        let file = file.and_then(|file| mods.iter().find(|one| one.added.file == file));
        if let Some(one) = file {
            return found(one);
        }
        // "Mod 'Name' (id) 1.0 requires", as Fabric says it.
        let needs = line.contains("requires").then(|| {
            let (_, rest) = line.split_once("Mod '")?;
            Some(rest.split_once("' (")?.1)
        });
        let named = NAMED
            .iter()
            .filter_map(|mark| Some(line.split_once(mark)?.1));
        for rest in named.chain(needs.flatten()) {
            let id: &str = rest
                .split(|letter: char| !letter.is_ascii_alphanumeric() && !"_-.".contains(letter))
                .next()
                .unwrap_or_default();
            if let Some(one) = mods.iter().find(|one| one.ids.iter().any(|own| own == id)) {
                return found(one);
            }
        }
    }
    let frames = text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("at "));
    let mut helper = None;
    for frame in frames.take(200) {
        let call = frame.split('(').next().unwrap_or_default();
        // "TRANSFORMER/sodium@0.9.4/net.some.Class.method"
        let (module, call) = call.rsplit_once('/').unwrap_or(("", call));
        let module = module.rsplit('/').next().unwrap_or_default();
        let module = module.split('@').next().unwrap_or_default();
        let Some((class, method)) = call.rsplit_once('.') else {
            continue;
        };
        let class = class.split("$$").next().unwrap_or(class).replace('.', "/") + ".class";
        let whose = mods.iter_mut().position(|one| {
            // What a mixin put in the game's own code has the mod's id in it.
            let mixed = |id: &String| method.split('$').any(|part| part == id);
            one.ids.iter().any(|id| id == module || mixed(id))
                || (!class.starts_with("net/minecraft/") && one.has(&class))
        });
        let Some(one) = whose.map(|at| &mods[at]) else {
            continue;
        };
        // Something many mods are made with is seldom to blame itself.
        if !one.added.helper {
            return found(one);
        }
        helper.get_or_insert_with(|| found(one));
    }
    helper.unwrap_or_default()
}

impl Known {
    fn has(&mut self, class: &str) -> bool {
        let jar = self.jar.as_mut();
        jar.is_some_and(|jar| jar.by_name(class).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation;
    use std::io::Write;

    fn jar(folder: &Path, file: &str, parts: &[(&str, &str)]) {
        std::fs::create_dir_all(folder).unwrap();
        let out = std::fs::File::create(folder.join(file)).unwrap();
        let mut zip = zip::ZipWriter::new(out);
        for (name, text) in parts {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(*name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_report_has_no_pass() {
        let pass = format!("eyJ{}.eyJ{}.x-_1", "a".repeat(40), "b".repeat(200));
        let line = format!("Session ID is token:{pass}:0f0f, in eyJar.jar");
        assert_eq!(
            shown(&line),
            "Session ID is token:(hidden):0f0f, in eyJar.jar"
        );
    }

    #[test]
    fn the_mod_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.21").unwrap();
        let mods = mods::folder(&store, &one, Sort::Mod);
        jar(
            &mods,
            "clouds-2.jar",
            &[
                (
                    "fabric.mod.json",
                    r#"{"id":"softclouds","name":"Soft Clouds"}"#,
                ),
                ("soft/clouds/Sky.class", ""),
            ],
        );
        let toml =
            "[[mods]]\nmodId = \"lamps\" # its id\n[[dependencies.lamps]]\nmodId=\"minecraft\"";
        jar(&mods, "lamps.jar", &[("META-INF/neoforge.mods.toml", toml)]);
        let clouds = Cause::Mod("clouds-2.jar".into(), "Soft Clouds".into());
        let lamps = Cause::Mod("lamps.jar".into(), "lamps".into());
        let log = one.folder(&store).join("log.txt");
        let why = |text: &str| {
            std::fs::write(&log, text).unwrap();
            look(&store, &one, 0).cause
        };
        for text in [
            "Could not execute entrypoint stage 'main' due to errors, provided by 'softclouds' at 'x'",
            "Mixin apply for mod softclouds failed",
            "\t - Mod 'Soft Clouds' (softclouds) 2 requires version 3 of fabric-api",
            "java.lang.NullPointerException: x\n\tat net.minecraft.A.b(A.java:1)\n\tat soft.clouds.Sky.draw(Sky.java:3)",
            "\tat net.minecraft.A.handler$zza000$softclouds$draw(A.java:1)",
        ] {
            assert_eq!(why(text), clouds, "{text}");
        }
        for text in [
            "Mod file: /a/b/mods/lamps.jar",
            "-- MOD lamps --",
            "\tat TRANSFORMER/lamps@1.0/a.b.C.d(C.java:1)",
        ] {
            assert_eq!(why(text), lamps, "{text}");
        }
        assert_eq!(why("java.lang.OutOfMemoryError: heap"), Cause::Memory);
        assert_eq!(why("\tat net.minecraft.A.b(A.java:1)"), Cause::Unknown);

        // A report comes before the log, and an old one doesn't.
        let report = one.game_folder(&store).join("crash-reports/crash.txt");
        std::fs::create_dir_all(report.parent().unwrap()).unwrap();
        let said = "---- Minecraft Crash Report ----\n-- MOD lamps --";
        std::fs::write(&report, said).unwrap();
        assert_eq!(look(&store, &one, 0).report, said);
        let later = installation::now() + 60;
        assert_eq!(look(&store, &one, later).cause, Cause::Unknown);
    }

    #[test]
    fn the_oldest_say_all_is_well_when_it_isnt() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "Old", "hill", "b1.7.3").unwrap();
        let broke = |log: &str| {
            std::fs::write(one.folder(&store).join("log.txt"), log).unwrap();
            broke_off(&store, &one, 0)
        };
        let main = "java.lang.X: 9\n\tat kv.c(SourceFile:251)\n\
            \tat net.minecraft.client.Minecraft.run(SourceFile:754)\n\
            \tat java.lang.Thread.run(Thread.java:750)\n";
        assert!(broke(&format!(
            "{main}Stopping!\n\nSoundSystem shutting down...\n"
        )));
        // It went on after that one.
        assert!(!broke(&format!("{main}Saving\nStopping!\n")));
        assert!(!broke(main));
        // Something else broke, not the game.
        let other = "java.io.X\n\tat bkg.run(SourceFile:113)\n\tat java.lang.Thread.run(T:1)\n";
        assert!(!broke(&format!("{other}2012 [CLIENT] [INFO] Stopping!\n")));
        assert!(!broke(""));
    }

    #[test]
    fn a_line_without_an_end_is_cut() {
        assert_eq!(shown(&"é".repeat(LONGEST + 5)).chars().count(), LONGEST);
    }

    #[test]
    fn a_log_reads_plainly() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log.txt");
        let log = "  <log4j:Event logger=\"a\">\n    <log4j:Message><![CDATA[Hello\nthere]]></log4j:Message>\n  </log4j:Event>\n";
        std::fs::write(&path, log).unwrap();
        assert_eq!(end_of(&path, LOG).unwrap(), "    Hello\nthere\n");
    }
}
