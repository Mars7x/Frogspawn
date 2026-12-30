//! A local player's game has no online profile to supply its skin. Give
//! its default texture a temporary resource pack for this session alone.
//! The model and identity are still the game's, including its arm width.
use super::*;
use crate::sum::{Kind, sum};
use std::io::{Cursor, Write as _};

const PREFIX: &str = "frogspawn-local-skin-";

/// The default skin slot for the UUID passed to the game. Minecraft uses
/// Java UUID.hashCode(), then floorMod, with slim textures first.
fn slot(id: &str, format: u64) -> Option<(String, bool)> {
    if id.len() != 32 {
        return None;
    }
    let bits = u128::from_str_radix(id, 16).ok()?;
    let hash = (bits ^ bits >> 32 ^ bits >> 64 ^ bits >> 96) as i32;
    if format < 12 {
        let slim = hash & 1 != 0;
        return Some((if slim { "alex".into() } else { "steve".into() }, slim));
    }
    let names = [
        "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
    ];
    let index = hash.rem_euclid(18) as usize;
    let slim = index < names.len();
    let arms = if slim { "slim" } else { "wide" };
    Some((
        format!("player/{arms}/{}", names[index % names.len()]),
        slim,
    ))
}

fn pack(format: u64, texture: &str, png: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default();
    let about = serde_json::json!({"pack":{
        "pack_format":format, "min_format":format, "max_format":format,
        "description":"Frogspawn local skin"
    }});
    zip.start_file("pack.mcmeta", plain)?;
    zip.write_all(about.to_string().as_bytes())?;
    zip.start_file(
        format!("assets/minecraft/textures/entity/{texture}.png"),
        plain,
    )?;
    zip.write_all(png)?;
    Ok(zip.finish()?.into_inner())
}

// Recognise only intact generated packs. Never remove a replacement file
// or follow a link left behind by the game.
fn ours(game: &Path, file: &str) -> Option<guard::Place> {
    let digest = file.strip_prefix(PREFIX)?.strip_suffix(".zip")?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = game.join("resourcepacks").join(file);
    let bytes = guard::read(game, &path, 1 << 20).ok()?;
    if sum(Kind::Sha256, &bytes) != digest {
        return None;
    }
    guard::there(game, &path).ok()
}

/// A generated skin isn't a mod to list, export or send for updates.
pub(crate) fn generated(game: &Path, file: &str) -> bool {
    ours(game, file).is_some()
}

fn selected(text: &str, version: &str) -> Result<Vec<String>> {
    if value(text, PACKS).is_none() {
        return Ok(if age(version) >= (1, 13, 0) {
            vec!["vanilla".to_owned()]
        } else {
            Vec::new()
        });
    }
    names(text, PACKS).ok_or_else(|| Error::Damaged(OPTIONS.into()))
}

/// Restores just our entry when the game exits, or before the next game
/// after an interrupted launch. Keep changes made in the game's menus.
pub fn clear(store: &Store, one: &Installation) -> Result<()> {
    let game = one.game_folder(store);
    if !guard::is_folder(&game, &game.join("resourcepacks")) {
        return Ok(());
    }
    let path = options(store, one);
    let Some(was) = read(store, one, &path)? else {
        return Ok(());
    };
    if !was.contains(PREFIX) {
        return Ok(());
    }
    let mut used = selected(&was, &one.version)?;
    let mut old = Vec::new();
    used.retain(|name| {
        let file = name.strip_prefix("file/").unwrap_or(name);
        if let Some(place) = ours(&game, file) {
            old.push(place);
            false
        } else {
            true
        }
    });
    if !old.is_empty() {
        put(store, one, &path, &was, &with(&was, PACKS, &listed(&used)?))?;
        for place in old {
            std::fs::remove_file(place)?;
        }
    }
    Ok(())
}

/// Keep this alive until the game stops.
pub struct Worn<'a> {
    store: &'a Store,
    one: &'a Installation,
    file: String,
}

impl Drop for Worn<'_> {
    fn drop(&mut self) {
        if let Err(error) = clear(self.store, self.one) {
            log::warn!("Couldn’t remove the local skin from options: {error}");
        }
        // The player may have disabled it during the session.
        if let Some(place) = ours(&self.one.game_folder(self.store), &self.file) {
            let _ = std::fs::remove_file(place);
        }
    }
}

/// Builds the texture at the model width Minecraft expects. Versions
/// before 1.8 don't use the full skin layout.
pub fn wear<'a>(
    store: &'a Store,
    one: &'a Installation,
    id: &str,
    draw: impl FnOnce(bool) -> Option<Vec<u8>>,
) -> Result<Option<Worn<'a>>> {
    if age(&one.version) < (1, 8, 0) {
        return Ok(None);
    }
    let Some(format) = format_of_game(store, one) else {
        return Ok(None);
    };
    let Some((texture, slim)) = slot(id, format) else {
        return Ok(None);
    };
    let Some(png) = draw(slim) else {
        return Ok(None);
    };
    let path = options(store, one);
    let was = read(store, one, &path)?.unwrap_or_default();
    let mut used = selected(&was, &one.version)?;
    let bytes = pack(format, &texture, &png)?;
    let file = format!("{PREFIX}{}.zip", sum(Kind::Sha256, &bytes));
    let game = one.game_folder(store);
    let dest = guard::to_be(&game, &game.join("resourcepacks").join(&file))?;
    if ours(&game, &file).is_none() {
        let mut tmp = tempfile::NamedTempFile::new_in(dest.as_ref().parent().unwrap())?;
        tmp.write_all(&bytes)?;
        tmp.persist_noclobber(dest).map_err(|e| e.error)?;
    }
    let worn = Worn { store, one, file };
    used.push(called(&one.version, &worn.file));
    put(store, one, &path, &was, &with(&was, PACKS, &listed(&used)?))?;
    Ok(Some(worn))
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "000000000000000000000000ffffffff";
    fn setup() -> (tempfile::TempDir, Store, Installation) {
        let (dir, store, one) = super::super::tests::with_packs("26.4.1", &[]);
        super::super::tests::zip(
            &store.version(&one.version).join("client.jar"),
            &[("version.json", r#"{"pack_version":{"resource_major":104}}"#)],
        );
        (dir, store, one)
    }

    #[test]
    fn both_generations_use_the_players_slot() {
        assert_eq!(slot(ID, 11), Some(("alex".into(), true)));
        assert_eq!(slot(ID, 104), Some(("player/wide/zuri".into(), false)));
        assert_eq!(
            slot("00000000000000000000000000000006", 12),
            Some(("player/slim/steve".into(), true))
        );
        assert_eq!(slot("bad", 104), None);
    }

    #[test]
    fn one_texture_for_one_game_and_menu_changes_survive() {
        let (_dir, store, one) = setup();
        let options = options(&store, &one);
        let game = one.game_folder(&store);
        let original = "resourcePacks:[\"vanilla\",\"file/other.zip\"]\n";
        guard::write(&game, &options, original.as_bytes()).unwrap();
        let worn = wear(&store, &one, ID, |model| {
            assert!(!model);
            Some(vec![1, 2, 3])
        })
        .unwrap()
        .unwrap();
        let file = game.join("resourcepacks").join(&worn.file);
        assert!(crate::mods::list(&store, &one).is_empty());
        let mut jar = open(&file).unwrap();
        assert_eq!(jar.len(), 2);
        assert_eq!(
            part(
                &mut jar,
                "assets/minecraft/textures/entity/player/wide/zuri.png"
            )
            .unwrap(),
            [1, 2, 3]
        );
        let text = seen(&game, OPTIONS);
        assert_eq!(
            names(&text, PACKS).unwrap().last(),
            Some(&format!("file/{}", worn.file))
        );
        guard::write(&game, &options, format!("{text}fov:0.5\n").as_bytes()).unwrap();
        drop(worn);
        assert!(!file.exists());
        assert_eq!(seen(&game, OPTIONS), format!("{original}fov:0.5\n"));
    }

    #[test]
    fn an_interrupted_game_leaves_no_active_skin_next_launch() {
        let (_dir, store, one) = setup();
        let worn = wear(&store, &one, ID, |_| Some(vec![4])).unwrap().unwrap();
        let game = one.game_folder(&store);
        let path = game.join("resourcepacks").join(&worn.file);
        std::mem::forget(worn);
        clear(&store, &one).unwrap();
        assert_eq!(names(&seen(&game, OPTIONS), PACKS).unwrap(), ["vanilla"]);
        assert!(!path.exists());
    }

    #[test]
    fn unrecognised_settings_are_left_alone() {
        let (_dir, store, one) = setup();
        let game = one.game_folder(&store);
        let original = "resourcePacks:unknown\n";
        guard::write(&game, &options(&store, &one), original.as_bytes()).unwrap();
        assert!(wear(&store, &one, ID, |_| Some(vec![1])).is_err());
        assert_eq!(seen(&game, OPTIONS), original);
        assert!(!game.join("resourcepacks").exists());
    }

    #[test]
    fn a_replacement_pack_is_never_removed_or_overwritten() {
        let (_dir, store, one) = setup();
        let worn = wear(&store, &one, ID, |_| Some(vec![1])).unwrap().unwrap();
        let game = one.game_folder(&store);
        let path = game.join("resourcepacks").join(&worn.file);
        std::fs::write(&path, b"other").unwrap();
        drop(worn);
        assert!(wear(&store, &one, ID, |_| Some(vec![1])).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"other");
    }
}
