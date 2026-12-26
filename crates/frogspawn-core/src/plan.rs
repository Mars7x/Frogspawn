//! The files a version needs on this computer.
//!
//! Mojang's list is followed but for two things. Libraries with holes that
//! let someone take over the game are swapped for fixed ones. And Mojang has
//! nothing for Linux on ARM, so LWJGL's own files for it are used.

use crate::fetch::{Check, File};
use crate::loader::Profile;
use crate::store::{Store, inside};
use crate::version::{Download, Version, allowed};
use crate::{Arch, Error, Result, old};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const MAVEN: &str = "https://repo1.maven.org/maven2";
const ASSETS: &str = "https://resources.download.minecraft.net";

/// The first LWJGL 3.3 whose window library also does Wayland. That's one
/// file, which any LWJGL 3 can use.
const WINDOW: &str = "3.3.6";
/// The LWJGL for versions from before there was one for ARM: the last that
/// has all they use.
const LWJGL: &str = "3.3.2";
/// The Netty 4.1 with its known holes closed.
const NETTY: &str = "4.1.137.Final";
/// What was once one jar of Netty's, `netty-all`, which is empty by now.
const NETTY_PARTS: [&str; 12] = [
    "netty-buffer",
    "netty-codec",
    "netty-codec-haproxy",
    "netty-codec-http",
    "netty-codec-http2",
    "netty-codec-socks",
    "netty-common",
    "netty-handler",
    "netty-handler-proxy",
    "netty-resolver",
    "netty-transport",
    "netty-transport-native-unix-common",
];
/// The Log4j without the holes that let a chat message take over the game,
/// and the nearest to what the versions before 1.18.1 came with.
const LOG4J: &str = "2.17.2";

/// What a version needs, ready to be downloaded and started.
#[derive(Clone, Debug)]
pub struct Plan {
    pub files: Vec<File>,
    /// The jars, in the order Java looks through them.
    pub classpath: Vec<PathBuf>,
    /// The jar the game's window library is in, where it's GLFW.
    pub glfw: Option<PathBuf>,
    /// Whether it's from before 1.13: see `old.rs`.
    pub old: bool,
}

/// A library's name in Maven: `group:artifact:version[:classifier][@ends]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Name {
    group: String,
    artifact: String,
    version: String,
    classifier: Option<String>,
    /// What kind of file it is, where it isn't a jar.
    ends: Option<String>,
}

impl Name {
    pub(crate) fn parse(name: &str) -> Result<Name> {
        let (name, ends) = match name.split_once('@') {
            Some((name, ends)) => (name, Some(ends.to_owned())),
            None => (name, None),
        };
        let parts: Vec<&str> = name.split(':').collect();
        let (3 | 4) = parts.len() else {
            return Err(Error::Unknown(format!("the library “{name}”")));
        };
        Ok(Name {
            group: parts[0].to_owned(),
            artifact: parts[1].to_owned(),
            version: parts[2].to_owned(),
            classifier: parts.get(3).map(|part| (*part).to_owned()),
            ends,
        })
    }

    pub(crate) fn path(&self) -> String {
        let Name {
            artifact, version, ..
        } = self;
        let group = self.group.replace('.', "/");
        let end = self
            .classifier
            .as_ref()
            .map_or(String::new(), |classifier| format!("-{classifier}"));
        let ends = self.ends.as_deref().unwrap_or("jar");
        format!("{group}/{artifact}/{version}/{artifact}-{version}{end}.{ends}")
    }

    /// Whether they're the same library, whatever its version.
    fn same(&self, other: &Name) -> bool {
        (&self.group, &self.artifact, &self.classifier)
            == (&other.group, &other.artifact, &other.classifier)
    }
}

/// Everything `version` needs but its assets and its Java, with a mod loader
/// on top of it or not.
pub fn plan(
    version: &Version,
    loader: Option<&Profile>,
    store: &Store,
    arch: Arch,
) -> Result<Plan> {
    let mut files = Vec::new();
    let mut classpath = Vec::new();
    // A loader's own libraries come first, and in place of the game's.
    let mut on_top = Vec::new();
    for (name, path, file) in loader.map_or(Ok(Vec::new()), |loader| loader.files(store))? {
        classpath.push(path);
        files.extend(file);
        on_top.push(name);
    }
    // Up to 1.16.3, Mojang's check for blocked servers is made of parts of the
    // very Netty it came with, and works with no other. That one's known holes
    // are in what the game doesn't use.
    let own_netty = version.libraries.iter().any(|library| {
        let patchy = library.name.strip_prefix("com.mojang:patchy:");
        patchy.is_some_and(|version| version.starts_with("1."))
    });
    let mut glfw = None;
    let old = version.libraries.iter().any(|one| old::is_lwjgl(&one.name));
    let mut seen = HashSet::new();
    let native = match arch {
        Arch::X86_64 => "natives-linux",
        Arch::Aarch64 => "natives-linux-arm64",
    };
    for library in &version.libraries {
        if !allowed(&library.rules) || old::is_lwjgl(&library.name) {
            continue;
        }
        let Some(artifact) = &library.downloads.artifact else {
            continue;
        };
        let name = Name::parse(&library.name)?;
        let native_part = library.natives.get("linux").map(|classifier| Name {
            classifier: Some(classifier.clone()),
            ..name.clone()
        });
        // Others' are for things Frogspawn does without, like the narrator.
        let native_part = native_part.filter(|name| name.group == "org.lwjgl");
        let native_part = native_part.map(|name| wanted_of(&name, arch));
        let instead = match own_netty && name.group == "io.netty" {
            true => vec![name.clone()],
            false => wanted_of(&name, arch),
        };
        for wanted in instead.into_iter().chain(native_part.into_iter().flatten()) {
            if on_top.iter().any(|name| name.same(&wanted)) || !seen.insert(wanted.clone()) {
                continue;
            }
            let file = if wanted == name {
                from_mojang(artifact, store.libraries().join(inside(&artifact.path)?))
            } else {
                from_maven(&wanted, store)?
            };
            if wanted.artifact == "lwjgl-glfw" && wanted.classifier.as_deref() == Some(native) {
                glfw = Some(file.path.clone());
            }
            classpath.push(file.path.clone());
            files.push(file);
        }
    }
    if old {
        let [lwjgl, util] = old::lwjgl(store);
        classpath.extend([old::joined(store), util.path.clone()]);
        // The one window library there is for all of them.
        let name = Name::parse(&format!("org.lwjgl:lwjgl-glfw:{WINDOW}:{native}"))?;
        let window = from_maven(&name, store)?;
        glfw = Some(window.path.clone());
        files.extend([lwjgl, util, window]);
    }
    let client = version
        .downloads
        .get("client")
        .ok_or_else(|| Error::Unknown("no client".to_owned()))?;
    inside(&version.id)?;
    let jar = store.version(&version.id).join("client.jar");
    files.push(from_mojang(client, jar.clone()));
    classpath.push(jar);
    if let Some(logging) = version.logging.get("client")
        && !old
    {
        files.push(from_mojang(
            &logging.file,
            log_settings(&logging.file, store)?,
        ));
    }
    Ok(Plan {
        files,
        classpath,
        glfw,
        old,
    })
}

/// Where a version's logging settings are kept.
pub fn log_settings(file: &Download, store: &Store) -> Result<PathBuf> {
    Ok(store.shared().join("logging").join(inside(&file.id)?))
}

fn from_maven(name: &Name, store: &Store) -> Result<File> {
    let path = name.path();
    Ok(File {
        url: format!("{MAVEN}/{path}"),
        path: store.libraries().join(inside(&path)?),
        check: Check::Beside,
        size: None,
    })
}

pub(crate) fn from_mojang(download: &Download, path: PathBuf) -> File {
    File {
        url: download.url.clone(),
        path,
        check: Check::Sha1(download.sha1.clone()),
        size: Some(download.size),
    }
}

/// What to use for the library `name`: itself, others in its place, or
/// nothing where it's for another kind of computer.
fn wanted_of(name: &Name, arch: Arch) -> Vec<Name> {
    let with = |version: &str, classifier: Option<&str>| Name {
        version: version.to_owned(),
        classifier: classifier.map(str::to_owned),
        ..name.clone()
    };
    if name.group == "org.lwjgl" {
        // Mojang's own builds say so after LWJGL's version; the ones for ARM
        // only LWJGL has.
        let plain = name.version.split("-mojang").next().unwrap_or_default();
        let version = match number(plain) {
            found
                if found < number(WINDOW)
                    && name.artifact == "lwjgl-glfw"
                    && name.classifier.is_some() =>
            {
                WINDOW
            }
            found if found < [3, 3, 0] => LWJGL,
            _ => plain,
        };
        return match name.classifier.as_deref() {
            None if version == plain => vec![name.clone()],
            None => vec![with(version, None)],
            Some("natives-linux") => match arch {
                Arch::X86_64 if version == plain => vec![name.clone()],
                Arch::X86_64 => vec![with(version, Some("natives-linux"))],
                Arch::Aarch64 => vec![with(version, Some("natives-linux-arm64"))],
            },
            Some(_) => Vec::new(),
        };
    }
    if let Some(classifier) = &name.classifier {
        let other = match arch {
            Arch::X86_64 => ["aarch_64", "arm64", "aarch64"].as_slice(),
            Arch::Aarch64 => ["x86_64"].as_slice(),
        };
        if other.iter().any(|other| classifier.ends_with(other)) {
            return Vec::new();
        }
    }
    if name.group == "org.apache.logging.log4j" && number(&name.version) < number(LOG4J) {
        return vec![with(LOG4J, None)];
    }
    if name.group == "io.netty" && name.version.starts_with("4.1.") {
        let fixed = number(NETTY);
        if number(&name.version) < fixed && name.artifact == "netty-all" {
            let part = |part: &str, classifier: Option<&str>| Name {
                artifact: part.to_owned(),
                ..with(NETTY, classifier)
            };
            let mut parts: Vec<Name> = NETTY_PARTS.iter().map(|it| part(it, None)).collect();
            let epoll = match arch {
                Arch::X86_64 => "linux-x86_64",
                Arch::Aarch64 => "linux-aarch_64",
            };
            parts.push(part("netty-transport-classes-epoll", None));
            parts.push(part("netty-transport-native-epoll", Some(epoll)));
            return parts;
        }
        if number(&name.version) < fixed {
            return vec![with(NETTY, name.classifier.as_deref())];
        }
    }
    vec![name.clone()]
}

/// The first three numbers of a version, to tell which is newer.
fn number(version: &str) -> [u32; 3] {
    let mut parts = version
        .split(['.', '-'])
        .map(|part| part.parse().unwrap_or(0));
    [(); 3].map(|()| parts.next().unwrap_or(0))
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct AssetIndex {
    pub(crate) objects: HashMap<String, Asset>,
    /// Whether the game looks for them by name.
    #[serde(default, rename = "virtual")]
    pub(crate) by_name: bool,
    /// Whether it does so in its own folder.
    #[serde(default)]
    pub(crate) map_to_resources: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Asset {
    hash: String,
    pub(crate) size: u64,
}

impl Asset {
    /// Where it's kept, once [`AssetIndex::files`] has looked at its sum.
    pub(crate) fn path(&self, store: &Store) -> PathBuf {
        let objects = store.assets().join("objects");
        objects.join(&self.hash[..2]).join(&self.hash)
    }
}

impl AssetIndex {
    /// Where the one the game calls `name` is.
    pub fn file(&self, store: &Store, name: &str) -> Option<PathBuf> {
        self.objects.get(name).map(|asset| asset.path(store))
    }

    pub fn read(index: &[u8]) -> Result<AssetIndex> {
        serde_json::from_slice(index).map_err(|error| Error::Unknown(error.to_string()))
    }

    /// The sounds, languages and so on that it lists.
    pub fn files(&self, store: &Store) -> Result<Vec<File>> {
        let mut seen = HashSet::new();
        let mut files = Vec::with_capacity(self.objects.len());
        for asset in self.objects.values() {
            let hash = &asset.hash;
            if hash.len() != 40 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(Error::Unknown(format!("the asset “{hash}”")));
            }
            if seen.insert(hash) {
                files.push(File {
                    url: format!("{ASSETS}/{}/{hash}", &hash[..2]),
                    path: asset.path(store),
                    check: Check::Sha1(hash.clone()),
                    size: Some(asset.size),
                });
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swapped(name: &str, arch: Arch) -> Vec<String> {
        wanted_of(&Name::parse(name).unwrap(), arch)
            .iter()
            .map(Name::path)
            .collect()
    }

    #[test]
    fn lwjgl_gets_wayland_and_arm() {
        use Arch::*;
        let glfw = "org/lwjgl/lwjgl-glfw/3.3.6/lwjgl-glfw-3.3.6";
        assert_eq!(
            swapped("org.lwjgl:lwjgl-glfw:3.3.1", X86_64),
            ["org/lwjgl/lwjgl-glfw/3.3.1/lwjgl-glfw-3.3.1.jar"]
        );
        assert_eq!(
            swapped("org.lwjgl:lwjgl-glfw:3.3.1:natives-linux", X86_64),
            [format!("{glfw}-natives-linux.jar")]
        );
        assert_eq!(
            swapped("org.lwjgl:lwjgl-glfw:3.3.1:natives-linux", Aarch64),
            [format!("{glfw}-natives-linux-arm64.jar")]
        );
        // The rest are its own: parts of different ones don't fit together.
        assert_eq!(
            swapped("org.lwjgl:lwjgl-stb:3.3.1", X86_64),
            ["org/lwjgl/lwjgl-stb/3.3.1/lwjgl-stb-3.3.1.jar"]
        );
    }

    #[test]
    fn older_ones_get_all_of_it() {
        let version: Version = serde_json::from_str(
            r#"{"id":"1.16.5","type":"release","mainClass":"a",
            "javaVersion":{"majorVersion":8},"assetIndex":{"id":"1.16","sha1":"","size":1,"url":""},
            "downloads":{"client":{"sha1":"","size":1,"url":""}},"arguments":{},"libraries":[
            {"name":"org.lwjgl:lwjgl-glfw:3.2.1","rules":[{"action":"allow","os":{"name":"osx"}}],
             "downloads":{"artifact":{"path":"a","sha1":"","size":1,"url":""}}},
            {"name":"org.lwjgl:lwjgl-glfw:3.2.2","natives":{"linux":"natives-linux"},
             "downloads":{"artifact":{"path":"a","sha1":"","size":1,"url":""}}},
            {"name":"org.lwjgl:lwjgl-stb:3.2.2","natives":{"linux":"natives-linux"},
             "downloads":{"artifact":{"path":"a","sha1":"","size":1,"url":""}}},
            {"name":"io.netty:netty-all:4.1.25.Final",
             "downloads":{"artifact":{"path":"io/netty/netty-all/4.1.25.Final","sha1":"","size":1,"url":""}}},
            {"name":"org.apache.logging.log4j:log4j-core:2.8.1",
             "downloads":{"artifact":{"path":"a","sha1":"","size":1,"url":""}}}]}"#,
        )
        .unwrap();
        let store = Store::new("/s");
        let made = plan(&version, None, &store, Arch::Aarch64).unwrap();
        let jars: Vec<_> = made
            .classpath
            .iter()
            .filter_map(|path| path.file_name())
            .collect();
        let has = |jar: &str| jars.iter().any(|name| *name == jar);
        for jar in [
            "lwjgl-glfw-3.3.2.jar",
            "lwjgl-glfw-3.3.6-natives-linux-arm64.jar",
            "lwjgl-stb-3.3.2-natives-linux-arm64.jar",
            "netty-handler-4.1.137.Final.jar",
            "netty-transport-native-epoll-4.1.137.Final-linux-aarch_64.jar",
            "log4j-core-2.17.2.jar",
        ] {
            assert!(has(jar), "{jar} in {jars:?}");
        }
        assert!(made.glfw.is_some() && jars.len() == 4 + 14 + 1 + 1);

        let mut before = version;
        before.libraries[4].name = "com.mojang:patchy:1.3.9".to_owned();
        let made = plan(&before, None, &store, Arch::Aarch64).unwrap();
        let own = store.libraries().join("io/netty/netty-all/4.1.25.Final");
        assert!(made.classpath.contains(&own));
    }

    #[test]
    fn the_oldest_get_our_window() {
        let version = Version::read(
            br#"{"id":"1.8.9","type":"release","mainClass":"a","minecraftArguments":"a",
            "assetIndex":{"id":"1.8","sha1":"","size":1,"url":""},
            "downloads":{"client":{"sha1":"","size":1,"url":""}},"libraries":[
            {"name":"org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
             "downloads":{"artifact":{"path":"theirs","sha1":"","size":1,"url":""}}},
            {"name":"org.lwjgl.lwjgl:lwjgl-platform:2.9.4-nightly-20150209","natives":{"linux":"natives-linux"}},
            {"name":"org.apache.logging.log4j:log4j-core:2.0-beta9",
             "downloads":{"artifact":{"path":"a","sha1":"","size":1,"url":""}}}],
            "logging":{"client":{"argument":"-D${path}","file":{"id":"client-1.7.xml","sha1":"","size":1,"url":""}}}}"#,
        )
        .unwrap();
        let store = Store::new("/s");
        let made = plan(&version, None, &store, Arch::Aarch64).unwrap();
        let name = |path: &PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();
        let jars: Vec<_> = made.classpath.iter().map(name).collect();
        assert_eq!(jars[0], "log4j-core-2.17.2.jar");
        assert!(jars[1].starts_with("lwjgl-") && jars[1] != jars[2]);
        assert_eq!((jars.len(), jars[3].as_str()), (4, "client.jar"));
        let files: Vec<_> = made.files.iter().map(|file| name(&file.path)).collect();
        assert!(files.contains(&"lwjgl-glfw-3.3.6-natives-linux-arm64.jar".to_owned()));
        assert!(
            !files.contains(&"theirs".to_owned()) && !files.contains(&"client-1.7.xml".to_owned())
        );
        assert!(made.old && made.glfw.is_some());
    }

    #[test]
    fn mojangs_own_lwjgl_stays() {
        let name = "org.lwjgl:lwjgl-freetype:3.4.3-mojang-2.15.0";
        let natives = format!("{name}:natives-linux");
        assert_eq!(
            swapped(name, Arch::Aarch64),
            [Name::parse(name).unwrap().path()]
        );
        assert_eq!(
            swapped(&natives, Arch::X86_64),
            [Name::parse(&natives).unwrap().path()]
        );
        assert_eq!(
            swapped(&natives, Arch::Aarch64),
            ["org/lwjgl/lwjgl-freetype/3.4.3/lwjgl-freetype-3.4.3-natives-linux-arm64.jar"]
        );
    }

    #[test]
    fn holes_are_closed() {
        assert_eq!(
            swapped("io.netty:netty-handler:4.1.82.Final", Arch::X86_64),
            ["io/netty/netty-handler/4.1.137.Final/netty-handler-4.1.137.Final.jar"]
        );
        let epoll = "io.netty:netty-transport-native-epoll:4.1.82.Final";
        assert_eq!(
            swapped(&format!("{epoll}:linux-x86_64"), Arch::Aarch64).len(),
            0
        );
        assert_eq!(
            swapped(&format!("{epoll}:linux-aarch_64"), Arch::Aarch64).len(),
            1
        );
        // Newer ones are left alone.
        for newer in ["4.1.140.Final", "4.2.19.Final"] {
            let name = format!("io.netty:netty-handler:{newer}");
            assert_eq!(
                swapped(&name, Arch::X86_64),
                [Name::parse(&name).unwrap().path()]
            );
        }
    }

    #[test]
    fn asset_names_are_checked() {
        let store = Store::new("/s");
        let good =
            br#"{"objects":{"a":{"hash":"0123456789012345678901234567890123456789","size":3},
            "same":{"hash":"0123456789012345678901234567890123456789","size":3}}}"#;
        let read = |index| AssetIndex::read(index).and_then(|index| index.files(&store));
        let files = read(good).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].path.starts_with("/s/shared/assets/objects/01"));
        assert!(read(br#"{"objects":{"a":{"hash":"../../../../etc/passwd","size":3}}}"#).is_err());
    }
}
