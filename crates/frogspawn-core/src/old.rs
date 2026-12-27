//! What Minecraft 1.12.2 and older needs that later versions don't.
//!
//! They draw, listen and play sound with LWJGL 2, whose window needs X11 and
//! which was never made for ARM. Its Java half is kept, since mods use it, but
//! for the few classes that make the window (`native/lwjgl2`). Its native half
//! is Frogspawn's own (`crates/frogspawn-lwjgl`).

use crate::fetch::{Check, File};
use crate::guard;
use crate::plan::{AssetIndex, Plan};
use crate::store::{Store, inside, write};
use crate::{Error, Result};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The last of LWJGL 2, which does all that those before did.
const LWJGL: [(&str, &str, u64); 2] = [
    (
        "org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209/lwjgl-2.9.4-nightly-20150209.jar",
        "697517568c68e78ae0b4544145af031c81082dfe",
        1_047_168,
    ),
    (
        "org/lwjgl/lwjgl/lwjgl_util/2.9.4-nightly-20150209/lwjgl_util-2.9.4-nightly-20150209.jar",
        "d51a7c040a721d13efdfbd34f8b257b2df882ad0",
        173_887,
    ),
];

/// Our classes, compiled: `native/lwjgl2/build.sh` makes this from what's
/// beside it.
const OURS: &[u8] = include_bytes!("../../../native/lwjgl2/lwjgl2.jar");

/// Mojang's logging settings are for the Log4j these came with, which had
/// holes. These say the same to a fixed one.
const LOGGING: &str = include_str!("../../../data/logging.xml");

/// Whether the library `name` is part of LWJGL 2.
pub(crate) fn is_lwjgl(name: &str) -> bool {
    name.starts_with("org.lwjgl.lwjgl:")
}

/// LWJGL 2's own files.
pub(crate) fn lwjgl(store: &Store) -> [File; 2] {
    LWJGL.map(|(path, sum, size)| File {
        url: format!("https://libraries.minecraft.net/{path}"),
        path: store.libraries().join(path),
        check: Check::Sha1(sum.to_owned()),
        size: Some(size),
    })
}

/// LWJGL with our window. Its name changes with our classes, so that a new
/// Frogspawn makes it again.
pub(crate) fn joined(store: &Store) -> PathBuf {
    let ours = crate::sum::sum(crate::sum::Kind::Sha1, OURS);
    let name = format!("lwjgl-{}.jar", &ours[..12]);
    store.shared().join("lwjgl2").join(name)
}

fn logging(store: &Store) -> PathBuf {
    store.shared().join("logging").join("frogspawn.xml")
}

/// Puts our classes into LWJGL and writes the logging settings, once `plan`
/// has been downloaded.
pub(crate) fn prepare(store: &Store, plan: &Plan) -> Result<()> {
    if !plan.old {
        return Ok(());
    }
    let settings = logging(store);
    if std::fs::read(&settings).ok().as_deref() != Some(LOGGING.as_bytes()) {
        write(&settings, LOGGING.as_bytes())?;
    }
    let to = joined(store);
    match to.exists() {
        true => Ok(()),
        false => write(&to, &join(&std::fs::read(&lwjgl(store)[0].path)?, OURS)?),
    }
}

/// The classes of `ours`, and those of `theirs` it has none for. Without the
/// manifest, which says that nothing may be added.
fn join(theirs: &[u8], ours: &[u8]) -> Result<Vec<u8>> {
    let bad = |error: zip::result::ZipError| Error::Damaged(error.to_string());
    let open = |jar| zip::ZipArchive::new(std::io::Cursor::new(jar)).map_err(bad);
    let (mut theirs, mut ours) = (open(theirs)?, open(ours)?);
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let how = zip::write::SimpleFileOptions::default();
    let mut bytes = Vec::new();
    for (jar, replaced) in [(&mut ours, false), (&mut theirs, true)] {
        for at in 0..jar.len() {
            let mut file = jar.by_index(at).map_err(bad)?;
            let name = file.name().map_err(bad)?.into_owned();
            // Whether it's one of ours already is up to `out`, which won't
            // have two by one name.
            if file.is_dir() || name.starts_with("META-INF/") {
                continue;
            }
            bytes.clear();
            file.read_to_end(&mut bytes)?;
            match out.start_file(name, how) {
                Ok(()) => out.write_all(&bytes)?,
                Err(_) if replaced => {}
                Err(error) => return Err(bad(error)),
            }
        }
    }
    Ok(out.finish().map_err(bad)?.into_inner())
}

/// The words Java needs for them. `window_library` is Frogspawn's part in
/// front of GLFW, with our half of LWJGL beside it.
pub(crate) fn words(
    store: &Store,
    version: &str,
    window_library: &Path,
) -> (Vec<OsString>, (&'static str, OsString)) {
    let with = |start: &str, path: &Path| {
        let mut word = OsString::from(start);
        word.push(path);
        word
    };
    let beside = window_library.parent().unwrap_or(Path::new("/"));
    let mut words = vec![
        with("-Dorg.lwjgl.librarypath=", beside),
        with("-Dlog4j.configurationFile=", &logging(store)),
        // Java's own windows, without X11.
        "-Djava.awt.headless=false".into(),
        "-Dawt.toolkit=frogspawn.Windows".into(),
        "-Djava.awt.graphicsenv=frogspawn.Screen".into(),
    ];
    let among = |kinds: &[&str]| kinds.iter().any(|kind| version.starts_with(kind));
    // The first ones never look at their size again.
    if among(&["rd-", "c0."]) {
        words.push("-Dfrogspawn.fixed=true".into());
    }
    // Till alpha they look around with a pointer that isn't seen.
    if among(&["rd-", "c0.", "in-", "inf-"]) {
        words.push("-Dfrogspawn.pointer=true".into());
    }
    (words, ("FROGSPAWN_GLFW", window_library.into()))
}

/// The folder where versions before 1.7.3 look for sounds and languages by
/// their names, and not by their sums as later ones do.
pub(crate) fn named_assets(store: &Store, index: &AssetIndex, id: &str, game: &Path) -> PathBuf {
    match index.map_to_resources {
        true => game.join("resources"),
        false => store.assets().join("virtual").join(id),
    }
}

/// Fills [`named_assets`]. A game may change what's in its own folder, so
/// there they're copies, and never put through a link it left.
pub(crate) fn name_assets(store: &Store, index: &AssetIndex, to: &Path) -> Result<()> {
    let over = to.parent().unwrap_or(to);
    for (name, asset) in &index.objects {
        let path = to.join(inside(name)?);
        let there = guard::open(over, &path).and_then(|file| Ok(file.metadata()?.len()));
        if there.is_ok_and(|size| size == asset.size) {
            continue;
        }
        let mut from = std::fs::File::open(asset.path(store))?;
        guard::put(over, &path, &mut from)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jar(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in files {
            let how = zip::write::SimpleFileOptions::default();
            out.start_file(*name, how).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn our_window_takes_the_place_of_theirs() {
        let theirs = jar(&[
            ("META-INF/MANIFEST.MF", "Sealed: true"),
            ("org/lwjgl/Sys.class", "theirs"),
            ("org/lwjgl/opengl/LinuxDisplay.class", "theirs"),
        ]);
        let ours = jar(&[("org/lwjgl/opengl/LinuxDisplay.class", "ours")]);
        let made = join(&theirs, &ours).unwrap();
        let mut made = zip::ZipArchive::new(std::io::Cursor::new(made)).unwrap();
        assert_eq!(made.len(), 2);
        for (name, whose) in [("Sys", "theirs"), ("opengl/LinuxDisplay", "ours")] {
            let mut text = String::new();
            let mut file = made.by_name(&format!("org/lwjgl/{name}.class")).unwrap();
            file.read_to_string(&mut text).unwrap();
            assert_eq!(text, whose);
        }
    }

    /// The jar that's kept is from the files that are beside it.
    #[test]
    fn has_every_class() {
        let ours = zip::ZipArchive::new(std::io::Cursor::new(OURS)).unwrap();
        for class in [
            "org/lwjgl/LinuxSysImplementation",
            "org/lwjgl/opengl/LinuxContextImplementation",
            "org/lwjgl/opengl/LinuxDisplay",
            "frogspawn/Windows",
            "frogspawn/Screen",
        ] {
            let name = format!("{class}.class");
            assert!(ours.file_names().flatten().any(|one| one == name), "{name}");
        }
    }
}
