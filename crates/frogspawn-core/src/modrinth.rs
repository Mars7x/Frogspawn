//! Modrinth: finding mods, packs, texture packs and shaders, and what each
//! of their versions is for.

use crate::fetch::Fetcher;
use crate::{Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;

const API: &str = "https://api.modrinth.com/v2";
/// How many are shown at once.
pub const PAGE: usize = 30;

/// What something on Modrinth is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Mod,
    Textures,
    Shaders,
    Pack,
}

impl Sort {
    fn id(self) -> &'static str {
        match self {
            Sort::Mod => "mod",
            Sort::Textures => "resourcepack",
            Sort::Shaders => "shader",
            Sort::Pack => "modpack",
        }
    }
}

/// Text with its line breaks and runs of spaces as single spaces.
fn one_line<'de, D: serde::Deserializer<'de>>(from: D) -> std::result::Result<String, D::Error> {
    let text = String::deserialize(from)?;
    Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// One that was found.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hit {
    #[serde(rename = "project_id")]
    pub id: String,
    pub title: String,
    #[serde(deserialize_with = "one_line")]
    pub description: String,
    pub author: String,
    #[serde(default)]
    pub downloads: u64,
    pub icon_url: Option<String>,
    pub featured_gallery: Option<String>,
    #[serde(default)]
    pub gallery: Vec<String>,
    /// The versions of the game it's for, oldest first.
    #[serde(default)]
    pub versions: Vec<String>,
    /// What it's about, and the loaders it's for.
    #[serde(default)]
    pub categories: Vec<String>,
}

/// All there is to say about one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(deserialize_with = "one_line")]
    pub description: String,
    pub project_type: String,
    #[serde(default)]
    pub downloads: u64,
    pub icon_url: Option<String>,
    #[serde(default)]
    pub gallery: Vec<Picture>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Picture {
    pub url: String,
    #[serde(default)]
    pub featured: bool,
}

/// One version of a mod, or of something else.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub version_number: String,
    /// "release", "beta" or "alpha".
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    pub files: Vec<Attached>,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Attached {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    pub size: u64,
    pub hashes: Hashes,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hashes {
    pub sha1: String,
    pub sha512: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Dependency {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub dependency_type: String,
}

impl Release {
    /// The file to use: some also carry their source, or another's.
    pub fn file(&self) -> Option<&Attached> {
        let main = self.files.iter().find(|file| file.primary);
        main.or(self.files.first())
    }
}

/// The one to use of `releases`, which come newest first: a finished one if
/// there is one.
pub fn best(releases: &[Release]) -> Option<&Release> {
    ["release", "beta"]
        .iter()
        .find_map(|kind| releases.iter().find(|one| one.version_type == *kind))
        .or(releases.first())
}

/// What to look for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Search {
    pub sort: Sort,
    pub words: String,
    /// One of Modrinth's categories.
    pub about: Option<&'static str>,
    /// Only what works with this version.
    pub game: Option<String>,
    /// Only what's for one of these loaders.
    pub loaders: Vec<&'static str>,
    /// How many to pass over.
    pub skip: usize,
}

impl Search {
    fn address(&self) -> String {
        let mut facets = vec![vec![format!("project_type:{}", self.sort.id())]];
        // Those only other mods need come along by themselves.
        if self.sort == Sort::Mod && self.words.is_empty() {
            facets.push(vec!["categories!=library".to_owned()]);
        }
        if let Some(about) = self.about {
            facets.push(vec![format!("categories:{about}")]);
        }
        if let Some(game) = &self.game {
            facets.push(vec![format!("versions:{game}")]);
        }
        if !self.loaders.is_empty() {
            let any = self.loaders.iter();
            facets.push(any.map(|loader| format!("categories:{loader}")).collect());
        }
        // Those only a server uses do nothing here.
        if self.sort == Sort::Mod {
            facets.push(vec![
                "client_side:required".to_owned(),
                "client_side:optional".to_owned(),
            ]);
        }
        let facets = serde_json::to_string(&facets).unwrap_or_default();
        let order = match self.words.is_empty() {
            true => "downloads",
            false => "relevance",
        };
        format!(
            "{API}/search?query={}&index={order}&limit={PAGE}&offset={}&facets={}",
            encoded(&self.words),
            self.skip,
            encoded(&facets),
        )
    }
}

/// What was found, and how many there are in all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Found {
    pub hits: Vec<Hit>,
    #[serde(rename = "total_hits")]
    pub total: usize,
}

pub fn search(fetcher: &Fetcher, search: &Search) -> Result<Found> {
    read(&fetcher.text(&search.address())?)
}

pub fn project(fetcher: &Fetcher, id: &str) -> Result<Project> {
    read(&fetcher.text(&format!("{API}/project/{}", encoded(id)))?)
}

/// Several at once, in no order.
pub fn projects(fetcher: &Fetcher, ids: &[String]) -> Result<Vec<Project>> {
    let mut all = Vec::new();
    for some in ids.chunks(100) {
        let some = encoded(&list(some));
        let mut found: Vec<Project> = read(&fetcher.text(&format!("{API}/projects?ids={some}"))?)?;
        all.append(&mut found);
    }
    Ok(all)
}

/// Who made it: its owner, or the first there is.
pub fn maker(fetcher: &Fetcher, id: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Member {
        user: User,
        #[serde(default)]
        role: String,
    }
    #[derive(Deserialize)]
    struct User {
        username: String,
    }
    let all: Vec<Member> = read(&fetcher.text(&format!("{API}/project/{}/members", encoded(id)))?)?;
    let owner = all.iter().position(|one| one.role == "Owner").unwrap_or(0);
    Ok(all.into_iter().nth(owner).map(|one| one.user.username))
}

/// The versions of `project` for `game` and any of `loaders`, newest first.
/// With no loaders, for any.
pub fn releases(
    fetcher: &Fetcher,
    project: &str,
    game: &str,
    loaders: &[&str],
) -> Result<Vec<Release>> {
    let mut address = format!(
        "{API}/project/{}/version?include_changelog=false&game_versions={}",
        encoded(project),
        encoded(&list(&[game])),
    );
    if !loaders.is_empty() {
        address += &format!("&loaders={}", encoded(&list(loaders)));
    }
    read(&fetcher.text(&address)?)
}

/// Every version of `project`, newest first.
pub fn all_releases(fetcher: &Fetcher, project: &str) -> Result<Vec<Release>> {
    read(&fetcher.text(&format!(
        "{API}/project/{}/version?include_changelog=false",
        encoded(project)
    ))?)
}

/// One version, by its id.
pub fn release(fetcher: &Fetcher, id: &str) -> Result<Release> {
    read(&fetcher.text(&format!("{API}/version/{}", encoded(id)))?)
}

/// What the files with these SHA-1s are, by SHA-1. Those Modrinth doesn't
/// know are left out.
pub fn known(fetcher: &Fetcher, sums: &[String]) -> Result<HashMap<String, Release>> {
    if sums.is_empty() {
        return Ok(HashMap::new());
    }
    let question = serde_json::json!({ "hashes": sums, "algorithm": "sha1" });
    read(&fetcher.ask(
        &format!("{API}/version_files"),
        question.to_string().as_bytes(),
    )?)
}

/// The newest version of each of these files for `game` and any of
/// `loaders`, by SHA-1. Those with none are left out.
pub fn newest(
    fetcher: &Fetcher,
    sums: &[String],
    game: &str,
    loaders: &[&str],
) -> Result<HashMap<String, Release>> {
    if sums.is_empty() {
        return Ok(HashMap::new());
    }
    let question = serde_json::json!({
        "hashes": sums,
        "algorithm": "sha1",
        "loaders": loaders,
        "game_versions": [game],
    });
    read(&fetcher.ask(
        &format!("{API}/version_files/update"),
        question.to_string().as_bytes(),
    )?)
}

/// The page about it, to open in a browser.
pub fn page(id: &str) -> String {
    format!("https://modrinth.com/project/{}", encoded(id))
}

fn list<T: serde::Serialize>(all: &[T]) -> String {
    serde_json::to_string(all).unwrap_or_default()
}

/// `words` as part of an address.
fn encoded(words: &str) -> String {
    let mut all = String::new();
    for byte in words.bytes() {
        match byte {
            byte if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) => {
                all.push(char::from(byte));
            }
            byte => all += &format!("%{byte:02X}"),
        }
    }
    all
}

fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|error| Error::Unknown(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let search = Search {
            sort: Sort::Mod,
            words: "a&b é".into(),
            about: Some("storage"),
            game: Some("26.4.1".into()),
            loaders: vec!["quilt", "fabric"],
            skip: 30,
        };
        let address = search.address();
        assert!(address.contains("query=a%26b%20%C3%A9&index=relevance&limit=30&offset=30"));
        let either = "%5B%22categories%3Aquilt%22%2C%22categories%3Afabric%22%5D";
        assert!(address.contains(either), "{address}");
        assert_eq!(encoded("../x"), "..%2Fx");
    }

    #[test]
    fn a_finished_one_is_best() {
        let one = |id: &str, kind: &str| Release {
            id: id.into(),
            project_id: String::new(),
            version_number: String::new(),
            version_type: kind.into(),
            date_published: String::new(),
            game_versions: Vec::new(),
            loaders: Vec::new(),
            files: Vec::new(),
            dependencies: Vec::new(),
        };
        let all = [one("a", "alpha"), one("b", "beta"), one("c", "release")];
        assert_eq!(best(&all).unwrap().id, "c");
        assert_eq!(best(&all[..2]).unwrap().id, "b");
        assert_eq!(best(&all[..1]).unwrap().id, "a");
        assert!(best(&[]).is_none());
    }
}
