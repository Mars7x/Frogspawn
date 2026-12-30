//! The command that starts the game, and what it may see of the disk.

use crate::installation::Installation;
use crate::plan::log_settings;
use crate::prepare::Ready;
use crate::store::Store;
use crate::version::{Argument, Arguments, QUICK_SERVER, QUICK_WORLD, Version, words};
use crate::{Result, java, old};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Who's playing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    pub id: String,
    pub token: String,
}

/// Whether the game takes `name` for a player.
pub fn is_player_name(name: &str) -> bool {
    // A few of the oldest have fewer than the three it takes now.
    (1..=16).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// A command to run in the game's sandbox.
#[derive(Clone, Debug)]
pub struct Command {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(&'static str, OsString)>,
    /// Where it runs and what it may change: this and `natives`, and nothing
    /// else of its installation's.
    pub folder: PathBuf,
    /// What it unpacks as it starts, and its temporary files.
    pub natives: PathBuf,
    /// What goes in a file only the player can open, in place of `args`:
    /// everyone who uses the computer can see those a program is started with,
    /// and the player's pass is one.
    pub hidden: Hidden,
    pub reads: PathBuf,
}

/// The words a game is started with that others don't see.
#[derive(Clone, Debug)]
pub struct Hidden {
    /// What the file has.
    pub words: Vec<u8>,
    /// What's put before the file's name.
    pub mark: &'static str,
}

/// Reads the words for Java 8: `frogspawn-tasks` makes this from what's beside
/// it.
const START: &[u8] = include_bytes!("../../../native/start/start.jar");

/// Puts it where the game can read it. Its name changes with what's in it.
fn start(store: &Store) -> Result<PathBuf> {
    let sum = crate::sum::sum(crate::sum::Kind::Sha1, START);
    let path = store.shared().join("start");
    let path = path.join(format!("start-{}.jar", &sum[..12]));
    if !path.exists() {
        crate::store::write(&path, START)?;
    }
    Ok(path)
}

/// Where the game goes as it opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Its own first screen.
    Title,
    /// A world, by its folder's name.
    World(String),
    /// A server, by its address.
    Server(String),
}

/// The words that open the game at `place`. Older versions join servers by
/// other words, and open no worlds.
fn goes_to(place: &Place, version: &Version) -> Vec<OsString> {
    let words: Vec<&str> = match place {
        Place::Title => Vec::new(),
        Place::World(folder) if version.opens_worlds() => vec![QUICK_WORLD, folder],
        Place::World(_) => Vec::new(),
        Place::Server(address) if version.opens_worlds() => vec![QUICK_SERVER, address],
        Place::Server(address) => match address.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => vec!["--server", host, "--port", port],
            _ => vec!["--server", address],
        },
    };
    words.into_iter().map(OsString::from).collect()
}

/// The command for `installation`. `window_library` is Frogspawn's own part
/// that stands in front of GLFW.
pub fn command(
    store: &Store,
    installation: &Installation,
    ready: &Ready,
    player: &Player,
    place: &Place,
    window_library: &Path,
) -> Result<Command> {
    let version = &ready.version;
    let folder = installation.game_folder(store);
    let natives = installation.folder(store).join("natives");
    // Java 9 and later read their words from a file by themselves.
    let old = version.java() < 9;
    let start = old.then(|| start(store)).transpose()?;
    let classpath = ready
        .plan
        .classpath
        .iter()
        .chain(&start)
        .map(|jar| jar.to_string_lossy())
        .collect::<Vec<_>>()
        .join(":");
    let assets = store.assets();
    let libraries = store.libraries();
    let named_assets = old::named_assets(store, &ready.assets, &version.asset_index.id, &folder);
    let session = format!("token:{}:{}", player.token, player.id);
    // The game's own jar is called after what `named` gives.
    let fill = |word: &str, named: &str| {
        let values = [
            ("auth_player_name", player.name.as_str()),
            ("version_name", named),
            ("game_directory", &folder.to_string_lossy()),
            ("assets_root", &assets.to_string_lossy()),
            ("game_assets", &named_assets.to_string_lossy()),
            ("assets_index_name", version.asset_index.id.as_str()),
            ("auth_uuid", player.id.as_str()),
            ("auth_access_token", player.token.as_str()),
            ("auth_session", session.as_str()),
            ("user_properties", "{}"),
            ("clientid", "0"),
            ("auth_xuid", "0"),
            (
                "user_type",
                if player.token == "0" { "legacy" } else { "msa" },
            ),
            ("version_type", version.kind.as_str()),
            ("natives_directory", &natives.to_string_lossy()),
            ("launcher_name", "Frogspawn"),
            ("launcher_version", env!("CARGO_PKG_VERSION")),
            ("classpath", classpath.as_str()),
            ("classpath_separator", ":"),
            ("library_directory", &libraries.to_string_lossy()),
        ];
        // One pass, so that a value is never read as another's place.
        let mut filled = String::new();
        let mut rest = word;
        while let Some((before, after)) = rest.split_once("${") {
            filled.push_str(before);
            let Some((name, after)) = after.split_once('}') else {
                filled.push_str("${");
                rest = after;
                continue;
            };
            if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
                filled.push_str(value);
            }
            rest = after;
        }
        filled.push_str(rest);
        OsString::from(filled)
    };

    let mut args = vec![OsString::from(format!("-Xmx{}G", installation.memory))];
    // What Java writes as it crashes has the player's pass in it, and would go
    // in the folder that people send each other files from.
    let mut crashed = OsString::from("-XX:ErrorFile=");
    crashed.push(natives.join("java-crash.log"));
    args.push(crashed);
    // Its temporary files stay in its own folder.
    let mut temporary = OsString::from("-Djava.io.tmpdir=");
    temporary.push(&natives);
    args.push(temporary);
    let mut env = vec![("SDL_VIDEO_DRIVER", OsString::from("wayland"))];
    if let Some(glfw) = &ready.glfw {
        if ready.plan.old {
            let (words, setting) = old::words(store, &version.id, window_library);
            args.extend(words);
            env.push(setting);
        } else {
            let mut name = OsString::from("-Dorg.lwjgl.glfw.libname=");
            name.push(window_library);
            args.push(name);
        }
        env.push(("LD_LIBRARY_PATH", glfw.clone().into_os_string()));
    }
    if let Some(logging) = version.logging.get("client")
        && !ready.plan.old
    {
        let path = log_settings(&logging.file, store)?;
        args.push(
            logging
                .argument
                .replace("${path}", &path.to_string_lossy())
                .into(),
        );
    }
    let of = |pick: fn(&Arguments) -> &[Argument]| {
        let mut all = words(pick(&version.arguments));
        if let Some(loader) = &ready.loader {
            all.extend(words(pick(&loader.arguments)));
        }
        all
    };
    // Loaders pass over the game's own jar by its name.
    let start = of(|all| &all.jvm).into_iter();
    args.extend(start.map(|word| fill(word, "client")));
    let main = ready.loader.as_ref().map(|loader| &loader.main_class);
    let seen = args.len();
    args.push(main.unwrap_or(&version.main_class).into());
    let rest = of(|all| &all.game).into_iter();
    args.extend(rest.map(|word| fill(word, &version.id)));
    args.extend(goes_to(place, version));
    if ready.assets.map_to_resources {
        old::name_assets(store, &ready.assets, &named_assets)?;
    }
    let hidden = match old {
        true => {
            let game = args.split_off(seen);
            args.push("frogspawn.Start".into());
            let each = game.iter().flat_map(|word| {
                let word = word.as_encoded_bytes().iter();
                word.copied().filter(|byte| *byte != 0).chain([0])
            });
            Hidden {
                words: each.collect(),
                mark: "",
            }
        }
        false => Hidden {
            words: in_a_file(&std::mem::take(&mut args)),
            mark: "@",
        },
    };
    Ok(Command {
        program: java::program(store, version.java()),
        args,
        env,
        hidden,
        natives,
        reads: store.shared(),
        folder,
    })
}

/// `args` as Java 9 and later read them from a file.
fn in_a_file(args: &[OsString]) -> Vec<u8> {
    let mut file = Vec::new();
    for arg in args {
        file.push(b'"');
        for byte in arg.as_encoded_bytes() {
            match byte {
                b'\n' => file.extend(b"\\n"),
                b'\r' => file.extend(b"\\r"),
                b'"' | b'\\' => file.extend([b'\\', *byte]),
                byte => file.push(*byte),
            }
        }
        file.extend(b"\"\n");
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::plan;
    use crate::{Arch, installation};

    #[test]
    fn args_in_a_file_are_the_same_ones() {
        let args = ["-cp", "/a b/c.jar", r#"a"b\c"#, "two\nlines", "#é"];
        let file = in_a_file(&args.map(OsString::from));
        let wanted = "\"-cp\"\n\"/a b/c.jar\"\n\"a\\\"b\\\\c\"\n\"two\\nlines\"\n\"#é\"\n";
        assert_eq!(String::from_utf8(file).unwrap(), wanted);
    }

    #[test]
    fn names_of_players() {
        assert!(is_player_name("Moss_Frog1"));
        for bad in ["a-b", "seventeen_letters", "with space", "é_é", ""] {
            assert!(!is_player_name(bad), "{bad}");
        }
    }

    #[test]
    fn fills_in_the_words() {
        let version: Version = serde_json::from_str(
            r#"{"id":"1.20.1","type":"release","mainClass":"net.minecraft.client.main.Main",
            "javaVersion":{"component":"x","majorVersion":17},
            "assetIndex":{"id":"5","sha1":"","size":1,"url":""},
            "downloads":{"client":{"sha1":"","size":1,"url":""}},
            "libraries":[{"name":"a.b:c:1","downloads":{"artifact":{"path":"a/b/c/1/c-1.jar","sha1":"","size":1,"url":""}}}],
            "arguments":{"game":["--username","${auth_player_name}",{"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"}],
                "jvm":["-Dbrand=${launcher_name}-${unknown}","-cp","${classpath}"]}}"#,
        )
        .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.20.1").unwrap();
        let ready = Ready {
            plan: plan(&version, None, &store, Arch::X86_64).unwrap(),
            loader: None,
            version,
            glfw: None,
            assets: Default::default(),
        };
        // A name that looks like a place to fill in is left as it is.
        let player = Player {
            name: "${classpath}".to_owned(),
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            token: "pass".to_owned(),
        };
        let command = command(
            &store,
            &one,
            &ready,
            &player,
            &Place::Server("moss.example:25566".into()),
            Path::new("/lib"),
        )
        .unwrap();
        assert!(command.args.is_empty());
        assert_eq!(command.hidden.mark, "@");
        let words = String::from_utf8(command.hidden.words).unwrap();
        let words = words.lines().map(|word| word.trim_matches('"'));
        let words: Vec<_> = words.collect();
        assert_eq!(words[0], "-Xmx4G");
        assert!(words[1].starts_with("-XX:ErrorFile=/"));
        assert_eq!(words[3], "-Dbrand=Frogspawn-");
        assert!(words[5].contains("c-1.jar:"));
        assert!(words[5].ends_with("versions/1.20.1/client.jar"));
        assert_eq!(
            words[6..],
            [
                "net.minecraft.client.main.Main",
                "--username",
                "${classpath}",
                "--server",
                "moss.example",
                "--port",
                "25566"
            ]
        );
        assert!(command.program.ends_with("shared/java/17/bin/java"));
    }
}
