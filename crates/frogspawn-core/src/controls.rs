//! The keys and the mouse as they were last set in a game, for the others.
//!
//! Each version keeps them with its other settings, in `options.txt`. Since
//! 1.13 a key goes by the same name in all of them, which is how they're kept
//! here. Before, it was LWJGL 2's number for it.

use crate::installation::Installation;
use crate::store::{Store, write};
use crate::worlds::contents;
use crate::{Error, Result, looks};
use std::collections::HashMap;

/// What's carried besides the keys.
const ALSO: [&str; 2] = ["mouseSensitivity", "invertYMouse"];

/// How many lines are carried, and how long each may be: a game can write
/// anything, and these go to all the others.
const MOST: usize = 2000;
const LONGEST: usize = 200;

/// The names and the numbers of keys, but for those [`RUNS`] has.
const KEYS: [(&str, i32); 59] = [
    ("keyboard.escape", 1),
    ("keyboard.0", 11),
    ("keyboard.minus", 12),
    ("keyboard.equal", 13),
    ("keyboard.backspace", 14),
    ("keyboard.tab", 15),
    ("keyboard.left.bracket", 26),
    ("keyboard.right.bracket", 27),
    ("keyboard.enter", 28),
    ("keyboard.left.control", 29),
    ("keyboard.semicolon", 39),
    ("keyboard.apostrophe", 40),
    ("keyboard.grave.accent", 41),
    ("keyboard.left.shift", 42),
    ("keyboard.backslash", 43),
    ("keyboard.comma", 51),
    ("keyboard.period", 52),
    ("keyboard.slash", 53),
    ("keyboard.right.shift", 54),
    ("keyboard.keypad.multiply", 55),
    ("keyboard.left.alt", 56),
    ("keyboard.space", 57),
    ("keyboard.caps.lock", 58),
    ("keyboard.num.lock", 69),
    ("keyboard.scroll.lock", 70),
    ("keyboard.keypad.subtract", 74),
    ("keyboard.keypad.add", 78),
    ("keyboard.keypad.0", 82),
    ("keyboard.keypad.decimal", 83),
    ("keyboard.f11", 87),
    ("keyboard.f12", 88),
    ("keyboard.f13", 100),
    ("keyboard.f14", 101),
    ("keyboard.f15", 102),
    ("keyboard.keypad.equal", 141),
    ("keyboard.keypad.enter", 156),
    ("keyboard.right.control", 157),
    ("keyboard.keypad.divide", 181),
    ("keyboard.print.screen", 183),
    ("keyboard.right.alt", 184),
    ("keyboard.pause", 197),
    ("keyboard.home", 199),
    ("keyboard.up", 200),
    ("keyboard.page.up", 201),
    ("keyboard.left", 203),
    ("keyboard.right", 205),
    ("keyboard.end", 207),
    ("keyboard.down", 208),
    ("keyboard.page.down", 209),
    ("keyboard.insert", 210),
    ("keyboard.delete", 211),
    ("keyboard.left.win", 219),
    ("keyboard.right.win", 220),
    ("keyboard.menu", 221),
    ("keyboard.unknown", 0),
    ("mouse.left", -100),
    ("mouse.right", -99),
    ("mouse.middle", -98),
    ("mouse.4", -97),
];
/// Keys whose numbers follow each other: what's before their names, the
/// names, and the first's number.
const RUNS: [(&str, &str, i32); 8] = [
    ("keyboard.", "123456789", 2),
    ("keyboard.", "qwertyuiop", 16),
    ("keyboard.", "asdfghjkl", 30),
    ("keyboard.", "zxcvbnm", 44),
    ("keyboard.keypad.", "789", 71),
    ("keyboard.keypad.", "456", 75),
    ("keyboard.keypad.", "123", 79),
    ("mouse.", "5678", -96),
];

/// The number `version`s before 1.13 have for the key called `name`.
fn number(name: &str) -> Option<i32> {
    let name = name.strip_prefix("key.")?;
    let function = |name: &str| {
        let which: i32 = name.strip_prefix("keyboard.f")?.parse().ok()?;
        (1..=10).contains(&which).then_some(58 + which)
    };
    let run = |(before, names, first): (&str, &str, i32)| {
        let name = name.strip_prefix(before).filter(|name| name.len() == 1)?;
        Some(first + names.find(name)? as i32)
    };
    let known = KEYS.iter().find(|(key, _)| *key == name);
    known
        .map(|(_, number)| *number)
        .or_else(|| RUNS.into_iter().find_map(run))
        .or_else(|| function(name))
}

fn name(number: i32) -> Option<String> {
    if let 59..=68 = number {
        return Some(format!("key.keyboard.f{}", number - 58));
    }
    let run = |(before, names, first): (&str, &str, i32)| {
        let at = usize::try_from(number.checked_sub(first)?).ok()?;
        Some(format!("key.{before}{}", names.chars().nth(at)?))
    };
    let known = KEYS.iter().find(|(_, key)| *key == number);
    known
        .map(|(name, _)| format!("key.{name}"))
        .or_else(|| RUNS.into_iter().find_map(run))
}

/// The settings among `lines` that are about the controls, with each key as
/// `written` has it. One it has no way to write is left out.
fn controls(lines: &str, written: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let line = |line: &str| {
        let (name, value) = line.split_once(':')?;
        if name.starts_with("key_") {
            return Some(format!("{name}:{}", written(value)?));
        }
        ALSO.contains(&name).then(|| line.to_owned())
    };
    // Java ends a line at more than Rust does, and another could hide after it.
    let plain = |line: &&str| line.len() <= LONGEST && !line.contains(char::is_control);
    let lines = lines.lines().filter(plain);
    lines.filter_map(line).take(MOST).collect()
}

fn text(path: &std::path::Path) -> Result<String> {
    String::from_utf8(contents(path)?).map_err(|error| Error::Damaged(error.to_string()))
}

/// Keeps `one`'s as those to carry on with. Keys it doesn't have stay as they
/// were in others.
pub fn keep(store: &Store, one: &Installation) -> Result<()> {
    let text = text(&one.game_folder(store).join("options.txt"))?;
    let by_name = |value: &str| value.starts_with("key.").then(|| value.to_owned());
    let by_number = |value: &str| name(value.parse().ok()?);
    let lines = controls(&text, |value| by_name(value).or_else(|| by_number(value)));
    if !lines.iter().any(|line| line.starts_with("key_")) {
        return Ok(());
    }
    let mut kept = self::text(&store.controls()).unwrap_or_default();
    // The number of the version that wrote names last. Without it, a game takes
    // the file for a far older one's.
    let version = |text: &str| {
        let number = text
            .lines()
            .find_map(|line| line.strip_prefix("version:"))?;
        // Any other words would go into other installations' settings.
        Some(format!("version:{}", number.trim().parse::<u32>().ok()?))
    };
    if text.lines().any(|line| line.contains(":key.")) {
        let others = kept.lines().filter(|line| !line.starts_with("version:"));
        let lines: Vec<String> = version(&text)
            .into_iter()
            .chain(others.map(str::to_owned))
            .collect();
        kept = lines.join("\n");
    }
    let kept = merged(&kept, &lines);
    let kept: Vec<&str> = kept.lines().take(MOST).collect();
    write(&store.controls(), (kept.join("\n") + "\n").as_bytes())
}

/// Gives `one` those that were kept.
pub fn give(store: &Store, one: &Installation) -> Result<()> {
    let Ok(kept) = text(&store.controls()) else {
        return Ok(());
    };
    let path = one.game_folder(store).join("options.txt");
    let old = looks::age(&one.version) < (1, 13, 0);
    let lines = match old {
        true => controls(&kept, |value| Some(number(value)?.to_string())),
        false => controls(&kept, |value| Some(value.to_owned())),
    };
    let own = match std::fs::symlink_metadata(&path) {
        Ok(_) => text(&path)?,
        Err(_) if old => String::new(),
        Err(_) => match kept.lines().find(|line| line.starts_with("version:")) {
            Some(version) => version.to_owned(),
            // It makes its own first.
            None => return Ok(()),
        },
    };
    // One from an older version has numbers still, till the game has been
    // opened: it reads them by themselves.
    let numbers = |line: &str| {
        let value = line
            .strip_prefix("key_")
            .and_then(|line| line.split_once(':'));
        value.is_some_and(|(_, value)| value.parse::<i32>().is_ok())
    };
    if !old && own.lines().any(numbers) {
        return Ok(());
    }
    write(&path, merged(&own, &lines).as_bytes())
}

/// `own` with `lines` in the place of its own.
fn merged(own: &str, lines: &[String]) -> String {
    let name = |line: &str| line.split_once(':').map(|(name, _)| name.to_owned());
    let mut all: Vec<&str> = own.lines().collect();
    let places = all.iter().enumerate();
    let places: HashMap<String, usize> = places
        .filter_map(|(at, line)| Some((name(line)?, at)))
        .collect();
    for line in lines {
        match name(line).and_then(|name| places.get(&name)) {
            Some(at) => all[*at] = line,
            None => all.push(line),
        }
    }
    all.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation;

    #[test]
    fn keys_go_along_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let make = |name| installation::create(&store, name, "hill", "1.21").unwrap();
        let options = |one: &Installation| one.game_folder(&store).join("options.txt");
        let (first, second, new) = (make("First"), make("Second"), make("New"));
        // Nothing kept yet, and nothing to keep.
        give(&store, &first).unwrap();
        assert!(!options(&first).exists() && keep(&store, &first).is_err());

        let mine = "version:3955\nfov:0.5\nkey_key.jump:key.keyboard.j\nmouseSensitivity:0.7\n";
        write(&options(&first), mine.as_bytes()).unwrap();
        keep(&store, &first).unwrap();
        let theirs = "version:3465\nfov:0.1\nkey_key.jump:key.keyboard.space";
        write(&options(&second), theirs.as_bytes()).unwrap();
        give(&store, &second).unwrap();
        assert_eq!(
            std::fs::read_to_string(options(&second)).unwrap(),
            "version:3465\nfov:0.1\nkey_key.jump:key.keyboard.j\nmouseSensitivity:0.7\n"
        );
        give(&store, &new).unwrap();
        let given = std::fs::read_to_string(options(&new)).unwrap();
        assert!(given.starts_with("version:3955") && !given.contains("fov"));

        // Numbers for keys, from before 1.13, are read by the game itself.
        let old = "key_key.jump:57\n";
        write(&options(&second), old.as_bytes()).unwrap();
        give(&store, &second).unwrap();
        assert_eq!(std::fs::read_to_string(options(&second)).unwrap(), old);
    }

    /// Java would read what's after a lone return as a line of its own.
    #[test]
    fn nothing_hides_in_a_line() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.21").unwrap();
        let options = one.game_folder(&store).join("options.txt");
        let bad = "version:3955\rlastServer:bad\nkey_key.jump:key.keyboard.j\n\
            mouseSensitivity:0.7\rlastServer:bad\n";
        write(&options, bad.as_bytes()).unwrap();
        keep(&store, &one).unwrap();
        let kept = std::fs::read_to_string(store.controls()).unwrap();
        assert!(kept.contains("jump") && !kept.contains("lastServer"));
    }

    #[test]
    fn keys_go_to_old_versions_and_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let make = |version| installation::create(&store, version, "hill", version).unwrap();
        let options = |one: &Installation| one.game_folder(&store).join("options.txt");
        let read = |one: &Installation| std::fs::read_to_string(options(one)).unwrap();
        let (new, old, beta) = (make("1.21"), make("1.8.9"), make("b1.7.3"));
        let mine = "version:3955\nkey_key.jump:key.keyboard.j\nkey_key.use:key.mouse.right\n\
            key_key.new:key.keyboard.f20\nkey_key.debug:key.keyboard.f3\n";
        write(&options(&new), mine.as_bytes()).unwrap();
        keep(&store, &new).unwrap();
        for one in [&old, &beta] {
            give(&store, one).unwrap();
            assert_eq!(
                read(one),
                "key_key.jump:36\nkey_key.use:-99\nkey_key.debug:61\n"
            );
        }
        // Changed in the old one, which knows nothing of the new one's.
        write(
            &options(&old),
            b"fov:0\nkey_key.jump:200\nkey_key.use:-99\n",
        )
        .unwrap();
        keep(&store, &old).unwrap();
        give(&store, &new).unwrap();
        assert_eq!(read(&new), mine.replace("keyboard.j", "keyboard.up"));
    }

    #[test]
    fn every_key_has_one_number() {
        let numbers = (-100..=221).filter_map(|number| Some((number, name(number)?)));
        let numbers: Vec<_> = numbers.collect();
        assert_eq!(numbers.len(), 59 + 9 + 10 + 9 + 7 + 9 + 4 + 10);
        for (at, name) in numbers {
            assert_eq!(number(&name), Some(at), "{name}");
        }
        assert_eq!(name(i32::MIN), None);
        assert_eq!(number("key.keyboard.world.1"), None);
    }
}
