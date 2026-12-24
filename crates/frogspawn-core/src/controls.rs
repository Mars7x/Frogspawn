//! The keys and the mouse as they were last set in a game, for the others.
//!
//! Each version keeps them with its other settings, in `options.txt`. Since
//! 1.13 a key goes by the same name in all of them.

use crate::installation::Installation;
use crate::store::{Store, write};
use crate::worlds::contents;
use crate::{Error, Result};

/// What's carried besides the keys.
const ALSO: [&str; 2] = ["mouseSensitivity", "invertYMouse"];

/// Whether a line of the game's settings is about the controls.
fn carried(name: &str, value: &str) -> bool {
    let key = name.starts_with("key_") && value.starts_with("key.");
    key || ALSO.contains(&name)
}

fn text(path: &std::path::Path) -> Result<String> {
    String::from_utf8(contents(path)?).map_err(|error| Error::Damaged(error.to_string()))
}

/// Keeps `one`'s as those to carry on with.
pub fn keep(store: &Store, one: &Installation) -> Result<()> {
    let text = text(&one.game_folder(store).join("options.txt"))?;
    let lines = text.lines().filter(|line| {
        line.split_once(':')
            // Without it, a game takes the file for a far older one's.
            .is_some_and(|(name, value)| name == "version" || carried(name, value))
    });
    let lines: Vec<&str> = lines.collect();
    match lines.iter().any(|line| line.starts_with("key_")) {
        true => write(&store.controls(), lines.join("\n").as_bytes()),
        false => Ok(()),
    }
}

/// Gives `one` those that were kept.
pub fn give(store: &Store, one: &Installation) -> Result<()> {
    let Ok(kept) = text(&store.controls()) else {
        return Ok(());
    };
    let path = one.game_folder(store).join("options.txt");
    let own = match std::fs::symlink_metadata(&path) {
        Ok(_) => text(&path)?,
        Err(_) => return write(&path, kept.as_bytes()),
    };
    // One from before keys had names has its own way of writing them.
    let old = |line: &str| {
        let value = line
            .strip_prefix("key_")
            .and_then(|line| line.split_once(':'));
        value.is_some_and(|(_, value)| value.parse::<i32>().is_ok())
    };
    if own.lines().any(old) {
        return Ok(());
    }
    write(&path, merged(&own, &kept).as_bytes())
}

fn merged(own: &str, kept: &str) -> String {
    let name = |line: &str| line.split_once(':').map(|(name, _)| name.to_owned());
    let mut lines: Vec<String> = own.lines().map(str::to_owned).collect();
    for line in kept.lines().filter(|line| !line.starts_with("version:")) {
        match lines.iter_mut().find(|own| name(own) == name(line)) {
            Some(own) => *own = line.to_owned(),
            None => lines.push(line.to_owned()),
        }
    }
    lines.join("\n") + "\n"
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

        // Numbers for keys: from before 1.13.
        let old = "key_key.jump:57\n";
        write(&options(&second), old.as_bytes()).unwrap();
        give(&store, &second).unwrap();
        assert_eq!(std::fs::read_to_string(options(&second)).unwrap(), old);
    }
}
