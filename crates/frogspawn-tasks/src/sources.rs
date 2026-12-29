//! Brings `packaging/flatpak/cargo-sources.json` in line with `Cargo.lock`.
//!
//! The Flatpak builds offline, so it needs every package in the lock as a
//! source, as flatpak-builder-tools' generator for Cargo writes them: the
//! crate's archive with its sum from the lock, and a `.cargo-checksum.json`.
//! Skaera is its Git repository, at the tag or commit the lock has, and Cargo is
//! told to find its crates there.

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::PrettyFormatter;
use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::Path;

const SOURCES: &str = "packaging/flatpak/cargo-sources.json";
const VENDOR: &str = "cargo/vendor/";
const SKAERA: &str = "https://github.com/Mars7x/Skaera";
const CRATES: &str = "registry+https://github.com/rust-lang/crates.io-index";
const CONFIG: &str = r#"[source.vendored-sources]
directory = "cargo/vendor"

[source.crates-io]
replace-with = "vendored-sources"
"#;

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Source {
    #[serde(rename_all = "kebab-case")]
    Archive {
        archive_type: &'static str,
        url: String,
        sha256: String,
        dest: String,
    },
    #[serde(rename_all = "kebab-case")]
    Inline {
        contents: String,
        dest: String,
        dest_filename: &'static str,
    },
    Git {
        url: &'static str,
        /// None where it's a commit without one.
        #[serde(skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        commit: String,
        dest: &'static str,
    },
    Shell {
        dest: &'static str,
        commands: Vec<&'static str>,
    },
}

pub fn sync(root: &Path) -> Result<String, Box<dyn Error>> {
    let sources = from_lock(&fs::read_to_string(root.join("Cargo.lock"))?)?;
    let at = root.join(SOURCES);
    let before: Value = serde_json::from_slice(&fs::read(&at)?)?;
    let before = vendored(&before);

    let mut text = Vec::new();
    let four = PrettyFormatter::with_indent(b"    ");
    sources.serialize(&mut serde_json::Serializer::with_formatter(&mut text, four))?;
    text.push(b'\n');
    let after = vendored(&serde_json::from_slice(&text)?);
    fs::write(at, text)?;
    let said = |some: Vec<&String>| match some[..] {
        [] => "nothing".to_owned(),
        _ => some.into_iter().cloned().collect::<Vec<_>>().join(", "),
    };
    Ok(format!(
        "added: {}\nremoved: {}",
        said(after.difference(&before).collect()),
        said(before.difference(&after).collect())
    ))
}

/// The packages that a list of sources has.
fn vendored(sources: &Value) -> BTreeSet<String> {
    let each = sources.as_array().into_iter().flatten();
    each.filter_map(|one| one["dest"].as_str()?.strip_prefix(VENDOR))
        .map(str::to_owned)
        .collect()
}

struct Package {
    name: String,
    version: String,
    source: String,
    checksum: Option<String>,
}

/// The packages in a lock that come from elsewhere. Cargo always writes each
/// value on a line of its own.
fn packages(lock: &str) -> Result<Vec<Package>, Box<dyn Error>> {
    let mut found = Vec::new();
    for package in lock.split("[[package]]\n").skip(1) {
        let value = |name: &str| {
            package.lines().find_map(|line| {
                let value = line.strip_prefix(name)?.strip_prefix(" = \"")?;
                Some(value.strip_suffix('"')?.to_owned())
            })
        };
        let Some(source) = value("source") else {
            continue;
        };
        found.push(Package {
            name: value("name").ok_or("a package without a name")?,
            version: value("version").ok_or("a package without a version")?,
            source,
            checksum: value("checksum"),
        });
    }
    Ok(found)
}

fn from_lock(lock: &str) -> Result<Vec<Source>, Box<dyn Error>> {
    let (crates, git): (Vec<_>, Vec<_>) = packages(lock)?
        .into_iter()
        .partition(|one| one.source == CRATES);
    let git: BTreeSet<String> = git.into_iter().map(|one| one.source).collect();
    let [toolkit] = &Vec::from_iter(git)[..] else {
        return Err(
            "Cargo.lock should have one release of Skaera, and nothing else from Git.".into(),
        );
    };
    let (kind, name, commit) = toolkit
        .strip_prefix(&format!("git+{SKAERA}?"))
        .and_then(|rest| {
            let (at, commit) = rest.split_once('#')?;
            let (kind, name) = at.split_once('=')?;
            ["tag", "rev"]
                .contains(&kind)
                .then_some((kind, name, commit))
        })
        .ok_or_else(|| format!("{toolkit} isn't a tag or a commit of {SKAERA}."))?;

    let mut vendored = Vec::new();
    for one in crates {
        let sum = one
            .checksum
            .ok_or_else(|| format!("{} has no checksum.", one.name))?;
        vendored.push((format!("{}-{}", one.name, one.version), one.name, sum));
    }
    vendored.sort();
    let mut out = Vec::new();
    for (key, name, sum) in vendored {
        out.push(Source::Archive {
            archive_type: "tar-gzip",
            url: format!("https://static.crates.io/crates/{name}/{key}.crate"),
            sha256: sum.clone(),
            dest: format!("{VENDOR}{key}"),
        });
        out.push(Source::Inline {
            contents: format!(r#"{{"package": "{sum}", "files": {{}}}}"#),
            dest: format!("{VENDOR}{key}"),
            dest_filename: ".cargo-checksum.json",
        });
    }
    out.push(Source::Git {
        url: SKAERA,
        tag: (kind == "tag").then(|| name.to_owned()),
        commit: commit.to_owned(),
        dest: "cargo/skaera",
    });
    // Cargo takes a folder of crates, each with a checksum file: the ones Skaera
    // vendors join its own.
    out.push(Source::Shell {
        dest: "cargo/skaera",
        commands: vec![
            "mv vendor/* crates/",
            r#"for crate in crates/*/; do echo '{"package":null,"files":{}}' > "$crate/.cargo-checksum.json"; done"#,
        ],
    });
    out.push(Source::Inline {
        contents: format!(
            r#"{CONFIG}
[source."git+{SKAERA}?{kind}={name}"]
git = "{SKAERA}"
{kind} = "{name}"
replace-with = "skaera"

[source.skaera]
directory = "cargo/skaera/crates"
"#
        ),
        dest: "cargo".to_owned(),
        dest_filename: "config",
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Flatpak is built from what's kept, so the two have to agree.
    #[test]
    fn the_kept_sources_fit_the_lock() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let lock = fs::read_to_string(root.join("Cargo.lock")).unwrap();
        // Only while Skaera is tried from a folder does the lock have no release.
        let Ok(sources) = from_lock(&lock) else {
            return;
        };
        let kept: Value = serde_json::from_slice(&fs::read(root.join(SOURCES)).unwrap()).unwrap();
        assert!(
            serde_json::to_value(sources).unwrap() == kept,
            "run: cargo run -p frogspawn-tasks sources"
        );
    }

    #[test]
    fn only_one_release_of_skaera_is_taken() {
        let skaera = |tag: &str| {
            format!(
                "[[package]]\nname = \"skaera\"\nversion = \"1.0.0\"\nsource = \"git+{SKAERA}?tag={tag}#0a\"\n"
            )
        };
        assert!(from_lock(&skaera("a")).is_ok());
        assert!(from_lock(&(skaera("a") + &skaera("b"))).is_err());
        assert!(from_lock("").is_err());
        let other = skaera("a").replace("Mars7x", "someone");
        assert!(from_lock(&other).is_err());
        let commit = skaera("a").replace("?tag=", "?rev=");
        let sources = serde_json::to_string(&from_lock(&commit).unwrap()).unwrap();
        assert!(sources.contains(r#"rev = \"a\""#) && !sources.contains("tag"));
        assert!(from_lock(&skaera("a").replace("?tag=", "?branch=")).is_err());
    }
}
