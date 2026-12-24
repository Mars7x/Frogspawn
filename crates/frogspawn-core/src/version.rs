//! Mojang's list of versions, and its description of one: the libraries, the
//! assets, the Java and the words to start it with.

use serde::Deserialize;
use std::collections::HashMap;

/// Where the list is.
pub const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub versions: Vec<Listed>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: String,
    pub release_time: String,
}

/// Whether a version is one Mojang was still working on, by its name:
/// "26w14a" or "1.21-pre1", where a finished one has only numbers. Those from
/// before 1.0, like "b1.7.3", were as finished as any were.
pub fn is_snapshot(id: &str) -> bool {
    let numbers = id.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.');
    !numbers
        && !["a", "b", "c", "rd-", "inf-"]
            .iter()
            .any(|old| id.starts_with(old))
}

impl Manifest {
    /// The versions to offer, newest first, snapshots with them: see
    /// [`is_snapshot`].
    pub fn offered(&self) -> impl Iterator<Item = &Listed> {
        self.versions.iter()
    }

    pub fn find(&self, id: &str) -> Option<&Listed> {
        self.versions.iter().find(|version| version.id == id)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub main_class: String,
    /// Not said for a few of the old ones, which are all for Java 8.
    #[serde(default)]
    pub java_version: JavaVersion,
    pub asset_index: Download,
    pub downloads: HashMap<String, Download>,
    pub libraries: Vec<Library>,
    #[serde(default)]
    pub arguments: Arguments,
    /// The game's words, before 1.13: the rest were always the same.
    minecraft_arguments: Option<String>,
    #[serde(default)]
    pub logging: HashMap<String, Logging>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    pub major_version: u32,
}

impl Default for JavaVersion {
    fn default() -> JavaVersion {
        JavaVersion { major_version: 8 }
    }
}

/// A file to download. Which of `id` and `path` it has depends on what it is.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Download {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub path: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Library {
    pub name: String,
    #[serde(default)]
    pub downloads: LibraryDownloads,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Before 1.19: what else of it each kind of computer needs.
    #[serde(default)]
    pub natives: HashMap<String, String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LibraryDownloads {
    pub artifact: Option<Download>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Logging {
    pub argument: String,
    pub file: Download,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Argument>,
    #[serde(default)]
    pub jvm: Vec<Argument>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Argument {
    Plain(String),
    Ruled { rules: Vec<Rule>, value: Words },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Words {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Debug, Deserialize)]
pub struct Rule {
    pub action: String,
    #[serde(default)]
    pub os: Os,
    #[serde(default)]
    pub features: HashMap<String, bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Os {
    pub name: Option<String>,
    pub arch: Option<String>,
}

impl Version {
    /// Reads Mojang's description of one, older ones as if they were newer.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Version> {
        let mut version: Version = serde_json::from_slice(bytes)?;
        if let Some(words) = version.minecraft_arguments.take() {
            let plain = |word: &str| Argument::Plain(word.to_owned());
            let start = [
                "-Djava.library.path=${natives_directory}",
                "-cp",
                "${classpath}",
            ];
            version.arguments.jvm = start.into_iter().map(plain).collect();
            version.arguments.game = words.split(' ').map(plain).collect();
        }
        Ok(version)
    }

    /// The Java it runs on. 16 gets no more fixes: 17 does the same.
    pub fn java(&self) -> u32 {
        match self.java_version.major_version {
            16 => 17,
            other => other,
        }
    }

    /// Whether it can be told to open a world as it starts: from 1.20 on.
    pub fn opens_worlds(&self) -> bool {
        self.arguments.game.iter().any(|argument| match argument {
            Argument::Plain(word) => word == QUICK_WORLD,
            Argument::Ruled { value, .. } => match value {
                Words::One(word) => word == QUICK_WORLD,
                Words::Many(many) => many.iter().any(|word| word == QUICK_WORLD),
            },
        })
    }
}

/// What tells the game to open a world, and to join a server.
pub const QUICK_WORLD: &str = "--quickPlaySingleplayer";
pub const QUICK_SERVER: &str = "--quickPlayMultiplayer";

/// Whether `rules` let something through on Linux, with none of the optional
/// features. The last rule that applies decides.
pub fn allowed(rules: &[Rule]) -> bool {
    let mut allowed = rules.is_empty();
    for rule in rules {
        let applies = rule.os.name.as_deref().is_none_or(|name| name == "linux")
            // Only "x86" is ever named: the 32-bit kind, which Frogspawn isn't for.
            && rule.os.arch.is_none()
            && rule.features.values().all(|wanted| !wanted);
        if applies {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

/// The words of `arguments` that apply here.
pub fn words(arguments: &[Argument]) -> Vec<&str> {
    let mut words = Vec::new();
    for argument in arguments {
        match argument {
            Argument::Plain(word) => words.push(word.as_str()),
            Argument::Ruled { rules, value } if allowed(rules) => match value {
                Words::One(word) => words.push(word),
                Words::Many(many) => words.extend(many.iter().map(String::as_str)),
            },
            Argument::Ruled { .. } => {}
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn rules_are_for_linux_without_extras() {
        assert!(allowed(&[]));
        assert!(allowed(&rules(
            r#"[{"action":"allow","os":{"name":"linux"}}]"#
        )));
        assert!(!allowed(&rules(
            r#"[{"action":"allow","os":{"name":"osx"}}]"#
        )));
        assert!(!allowed(&rules(
            r#"[{"action":"allow","os":{"arch":"x86"}}]"#
        )));
        assert!(!allowed(&rules(
            r#"[{"action":"allow","features":{"is_demo_user":true}}]"#
        )));
        assert!(!allowed(&rules(
            r#"[{"action":"allow"},{"action":"disallow","os":{"name":"linux"}}]"#
        )));
        assert!(allowed(&rules(
            r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#
        )));
    }

    #[test]
    fn tells_snapshots_by_their_names() {
        for id in ["26w50a", "1.21-pre1", "1.RV-Pre1", "3D Shareware v1.34"] {
            assert!(is_snapshot(id), "{id}");
        }
        for id in [
            "26.4.1",
            "1.19",
            "b1.7.3",
            "a1.0.4",
            "c0.30_01c",
            "rd-132211",
            "inf-20100618",
        ] {
            assert!(!is_snapshot(id), "{id}");
        }
    }

    #[test]
    fn older_words_are_read_as_newer_ones() {
        let version = Version::read(
            br#"{"id":"b1.7.3","type":"old_beta","mainClass":"a","libraries":[],
            "assetIndex":{"id":"pre-1.6","sha1":"","size":1,"url":""},
            "downloads":{},"minecraftArguments":"${auth_player_name} --gameDir ${game_directory}"}"#,
        )
        .unwrap();
        assert_eq!(version.java(), 8);
        assert_eq!(
            words(&version.arguments.game),
            ["${auth_player_name}", "--gameDir", "${game_directory}"]
        );
        assert!(words(&version.arguments.jvm).contains(&"${classpath}"));
    }
}
