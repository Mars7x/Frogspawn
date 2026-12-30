//! Modern Java Edition loads the previous single-player owner's player file
//! even when the profile supplied on the command line has changed. Point it
//! at the selected player before starting. Never copy or rename player data.
use super::*;
use crate::guard;
use crate::launch::Place;
use rustix::fs::{FlockOperation, fcntl_lock};

/// Revert temporary metadata for worlds the game never saved.
pub struct Owners(Vec<Change>);

struct Change {
    game: PathBuf,
    level: PathBuf,
    original: Vec<u8>,
    temporary: Vec<u8>,
}

fn lock(game: &Path, level: &Path) -> Result<Option<File>> {
    let path = level.with_file_name("session.lock");
    // An imported world may not have been opened yet.
    if matches!(std::fs::symlink_metadata(&path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(None);
    }
    let held = guard::open(game, &path)?;
    fcntl_lock(&held, FlockOperation::NonBlockingLockShared).map_err(std::io::Error::from)?;
    Ok(Some(held))
}

impl Change {
    fn restore(&self) -> Result<()> {
        let _lock = lock(&self.game, &self.level)?;
        if guard::read(&self.game, &self.level, DESCRIPTION)? == self.temporary {
            guard::write(&self.game, &self.level, &self.original)?;
        }
        Ok(())
    }
}

impl Drop for Owners {
    fn drop(&mut self) {
        for change in &self.0 {
            if let Err(error) = change.restore() {
                log::warn!("Could not restore an unused player selection: {error}");
            }
        }
    }
}

fn select(packed: &[u8], uuid: [u8; 16]) -> Result<Option<Vec<u8>>> {
    let bad = || Error::Damaged("level.dat".into());
    let mut bytes = Vec::new();
    let mut input = GzDecoder::new(packed).take(DESCRIPTION + 1);
    input.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > DESCRIPTION {
        return Err(bad());
    }
    let level = nbt::read(&bytes)?;
    let Some(owner) = level
        .get("Data")
        .and_then(|data| data.get("singleplayer_uuid"))
    else {
        return Ok(None);
    };
    let Value::Ints(words) = owner else {
        return Err(bad());
    };
    if words.len() != 4 {
        return Err(bad());
    }
    let old: Vec<_> = words.iter().flat_map(|n| n.to_be_bytes()).collect();
    if old == uuid {
        return Ok(None);
    }

    // Patch only these 16 bytes. Re-encoding arbitrary mod data could change
    // empty list types or strings. Reject ambiguous or malformed encodings.
    let key = b"\x0b\x00\x11singleplayer_uuid\x00\x00\x00\x04";
    let mut at = bytes
        .windows(key.len())
        .enumerate()
        .filter(|(_, part)| *part == key);
    let start = at.next().ok_or_else(bad)?.0 + key.len();
    if at.next().is_some() || bytes.get(start..start + 16) != Some(old.as_slice()) {
        return Err(bad());
    }
    bytes[start..start + 16].copy_from_slice(&uuid);
    let mut output = GzEncoder::new(Vec::new(), Compression::default());
    output.write_all(&bytes)?;
    Ok(Some(output.finish()?))
}

/// A quick launch can return to the title screen and open another world
/// without returning to Frogspawn. Prepare the installation for that player.
pub fn prepare(store: &Store, one: &Installation, place: &Place, id: &str) -> Result<Owners> {
    let mut changes = Owners(Vec::new());
    if matches!(place, Place::Server(_)) {
        return Ok(changes);
    }
    let id = id.replace('-', "");
    let uuid = u128::from_str_radix(&id, 16)
        .ok()
        .filter(|_| id.len() == 32)
        .ok_or_else(|| Error::Damaged("player ID".into()))?
        .to_be_bytes();
    let game = one.game_folder(store);
    for world in list(store, one) {
        let level = saves(store, one).join(&world.folder).join("level.dat");
        let prepare_one = || -> Result<Option<Change>> {
            let _lock = lock(&game, &level)?;
            let original = guard::read(&game, &level, DESCRIPTION)?;
            let Some(temporary) = select(&original, uuid)? else {
                return Ok(None);
            };
            guard::write(&game, &level, &temporary)?;
            Ok(Some(Change {
                game: game.clone(),
                level,
                original,
                temporary,
            }))
        };
        match prepare_one() {
            Ok(Some(change)) => changes.0.push(change),
            Ok(None) => {}
            Err(error) if matches!(place, Place::World(folder) if folder == &world.folder) => {
                return Err(error);
            }
            Err(error) => log::warn!("Could not select a player for {}: {error}", world.name),
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation;

    #[test]
    fn the_owner_follows_the_launch_without_replacing_the_games_save() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path());
        let one = installation::create(&store, "One", "hill", "26.4.1").unwrap();
        let folder = create(&store, &one, "Lake", Mode::Survival, 42).unwrap();
        let home = home(&store, &one, &folder).unwrap();
        let path = home.join("level.dat");
        let mut level = description(&home).unwrap();
        let mut data = level.get("Data").unwrap().clone();
        data.set("singleplayer_uuid", Value::Ints(vec![1, 2, 3, 4]));
        level.set("Data", data.clone());
        describe_as(&path, &level).unwrap();
        let original = contents(&path).unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let players = home.join("players/data");
        std::fs::create_dir_all(&players).unwrap();
        let first = players.join("00000001-0000-0002-0000-000300000004.dat");
        let second = players.join("01234567-89ab-cdef-0123-456789abcdef.dat");
        std::fs::write(&first, b"inventory A").unwrap();
        std::fs::write(&second, b"inventory B").unwrap();
        let place = Place::World(folder);
        let read = || description(&home).unwrap().get("Data").unwrap().clone();
        drop(prepare(&store, &one, &Place::Server("localhost".into()), id).unwrap());
        assert_eq!(read(), data);
        let changed = prepare(&store, &one, &place, id).unwrap();
        let mut expected = data.clone();
        expected.set(
            "singleplayer_uuid",
            Value::Ints(vec![0x01234567, -1985229329, 0x01234567, -1985229329]),
        );
        assert_eq!(read(), expected);
        drop(changed);
        assert_eq!(contents(&path).unwrap(), original);
        let changed = prepare(&store, &one, &Place::Title, id).unwrap();
        expected.set("Time", Value::Long(999));
        level.set("Data", expected.clone());
        describe_as(&path, &level).unwrap();
        drop(changed);
        assert_eq!(read(), expected);

        // Return to the first account after the other player has saved.
        let back = prepare(&store, &one, &place, "00000001-0000-0002-0000-000300000004").unwrap();
        data.set("Time", Value::Long(999));
        assert_eq!(read(), data);
        assert_eq!(std::fs::read(first).unwrap(), b"inventory A");
        assert_eq!(std::fs::read(second).unwrap(), b"inventory B");
        drop(back);
        assert_eq!(read(), expected);
    }
}
