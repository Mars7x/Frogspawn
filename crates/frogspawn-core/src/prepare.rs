//! Making a version ready to play: everything it needs, downloaded, checked
//! and in its place.

use crate::fetch::{Fetcher, File, Progress};
use crate::loader::{self, Loader, Profile, Run};
use crate::plan::{AssetIndex, Plan, from_mojang, plan};
use crate::store::{Store, inside};
use crate::version::{MANIFEST, Manifest, Version, is_snapshot};
use crate::{Arch, Error, Result, java, old};
use std::path::{Path, PathBuf};

/// A version that's ready.
#[derive(Clone, Debug)]
pub struct Ready {
    pub version: Version,
    pub plan: Plan,
    /// What runs its mods.
    pub loader: Option<Profile>,
    /// The folder with the game's window library, where it's GLFW.
    pub glfw: Option<PathBuf>,
    /// What it plays and says, by name.
    pub assets: AssetIndex,
}

/// Mojang's list of versions: the newest, or the last one seen when there's
/// no internet.
pub fn manifest(fetcher: &Fetcher, store: &Store) -> Result<Manifest> {
    let path = store.shared().join("versions.json");
    let bytes = match fetcher.text(MANIFEST) {
        Ok(bytes) => {
            crate::store::write(&path, &bytes)?;
            bytes
        }
        Err(error) => std::fs::read(&path).map_err(|_| error)?,
    };
    read(&bytes)
}

/// Whether [`newest_client`] needn't fetch it first.
pub fn is_newest_here(store: &Store) -> bool {
    store.shared().join("looks.jar").exists()
}

/// The newest finished version's own jar, fetched if it isn't here: for how
/// the game looks now, not to play. One that's here is used at once, and is made
/// the newest for the next time.
pub fn newest_client(store: &Store) -> Result<PathBuf> {
    let path = store.shared().join("looks.jar");
    if !path.exists() {
        return fetch_client(&Fetcher::default(), store);
    }
    let store = store.clone();
    std::thread::spawn(move || {
        if let Err(error) = fetch_client(&Fetcher::default(), &store) {
            log::info!("How the newest version looks isn’t known: {error}");
        }
    });
    Ok(path)
}

fn fetch_client(fetcher: &Fetcher, store: &Store) -> Result<PathBuf> {
    let list = manifest(fetcher, store)?;
    let newest = list.offered().find(|version| !is_snapshot(&version.id));
    let newest = newest.ok_or_else(|| Error::Unknown("no versions".to_owned()))?;
    let version = describe(fetcher, store, &newest.id)?;
    let client = version.downloads.get("client");
    let client = client.ok_or_else(|| Error::Unknown("no client".to_owned()))?;
    let path = store.shared().join("looks.jar");
    fetcher.all(&[from_mojang(client, path.clone())], &Progress::default())?;
    Ok(path)
}

/// What a version is made of, and what of that to download.
struct Parts {
    version: Version,
    profile: Option<Profile>,
    plan: Plan,
    assets: AssetIndex,
    files: Vec<File>,
    /// The Java it runs on, where that's not here.
    java: Option<File>,
}

fn asset_index(fetcher: &Fetcher, store: &Store, version: &Version) -> Result<AssetIndex> {
    let index = &version.asset_index;
    let list = store
        .assets()
        .join("indexes")
        .join(inside(&format!("{}.json", index.id))?);
    let assets = AssetIndex::read(&fetcher.kept(&index.url, &index.sha1, &list)?)?;
    Ok(assets)
}

fn parts(
    fetcher: &Fetcher,
    store: &Store,
    id: &str,
    loader: Option<&Loader>,
    progress: &Progress,
) -> Result<Parts> {
    let arch = Arch::here();
    let version = describe(fetcher, store, id)?;
    let profile = loader
        .map(|loader| loader::describe(fetcher, store, loader, id, progress))
        .transpose()?;
    let plan = plan(&version, profile.as_ref(), store, arch)?;
    let assets = asset_index(fetcher, store, &version)?;
    let mut files = assets.files(store)?;
    files.extend(plan.files.iter().cloned());

    let java = java::wanted(fetcher, store, version.java(), arch)?;
    Ok(Parts {
        version,
        profile,
        plan,
        assets,
        files,
        java,
    })
}

/// How much there is still to download to make a version ready, in bytes.
pub fn left(
    fetcher: &Fetcher,
    store: &Store,
    id: &str,
    loader: Option<&Loader>,
    progress: &Progress,
) -> Result<u64> {
    let parts = parts(fetcher, store, id, loader, progress)?;
    let files = parts.files.iter().filter(|file| !file.is_here());
    let sizes = files.chain(&parts.java).filter_map(|file| file.size);
    Ok(sizes.sum())
}

/// Makes the version called `id` ready. Quick, and without the internet, when
/// it's all here already.
pub fn prepare(
    fetcher: &Fetcher,
    store: &Store,
    id: &str,
    loader: Option<&Loader>,
    progress: &Progress,
    run: Run,
) -> Result<Ready> {
    let Parts {
        version,
        profile,
        plan,
        assets,
        files,
        java,
    } = parts(fetcher, store, id, loader, progress)?;
    let major = version.java();
    std::thread::scope(|scope| {
        let archive = java.as_ref();
        let java = archive.map(|archive| {
            scope.spawn(move || java::install(fetcher, store, major, archive, progress))
        });
        let files = fetcher.all(&files, progress);
        if files.is_err() {
            progress
                .stop
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let java = java.map_or(Ok(()), |java| java.join().unwrap_or(Err(Error::Stopped)));
        files.and(java)
    })?;

    old::prepare(store, &plan)?;
    if assets.by_name && !assets.map_to_resources {
        let to = old::named_assets(store, &assets, &version.asset_index.id, Path::new(""));
        old::name_assets(store, &assets, &to)?;
    }
    if let Some(loader) = loader {
        loader::install(fetcher, store, loader, &version, progress, run)?;
    }
    let glfw = plan
        .glfw
        .as_deref()
        .map(|jar| window_library(jar, store))
        .transpose()?;
    Ok(Ready {
        version,
        plan,
        loader: profile,
        glfw,
        assets,
    })
}

/// Whether the version called `id` can open a world as it starts. Not known,
/// so no, till it has been downloaded.
pub fn opens_worlds(store: &Store, id: &str) -> bool {
    kept(store, id).is_some_and(|one| one.opens_worlds())
}

/// The description of the version called `id`, if it's here.
pub(crate) fn kept(store: &Store, id: &str) -> Option<Version> {
    inside(id).ok()?;
    Version::read(&std::fs::read(store.version(id).join("version.json")).ok()?).ok()
}

/// The files still to download for `id`, for tests and for "how much is it".
pub fn missing(ready: &Ready) -> impl Iterator<Item = &File> {
    ready.plan.files.iter().filter(|file| !file.is_here())
}

/// Mojang's description of a version, kept once it's here.
fn describe(fetcher: &Fetcher, store: &Store, id: &str) -> Result<Version> {
    let path = store.version(
        inside(id)?
            .to_str()
            .ok_or_else(|| Error::NoVersion(id.to_owned()))?,
    );
    let path = path.join("version.json");
    let here = std::fs::read(&path);
    let list = || manifest(fetcher, store);
    let bytes = match here {
        Ok(bytes) => bytes,
        Err(_) => {
            let list = list()?;
            let listed = list
                .find(id)
                .ok_or_else(|| Error::NoVersion(id.to_owned()))?;
            fetcher.kept(&listed.url, &listed.sha1, &path)?
        }
    };
    let version = Version::read(&bytes).map_err(|error| Error::Unknown(error.to_string()))?;
    match version.id == id {
        true => Ok(version),
        false => Err(Error::Unknown(format!("{id} calls itself {}", version.id))),
    }
}

fn read<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|error| Error::Unknown(error.to_string()))
}

/// Takes `libglfw.so` out of its jar, for Frogspawn's own library, which
/// stands in front of it, to find. Returns the folder it's in.
fn window_library(jar: &Path, store: &Store) -> Result<PathBuf> {
    let name = jar
        .file_stem()
        .ok_or_else(|| Error::Unknown("the window library’s name".to_owned()))?;
    let folder = store.shared().join("glfw").join(name);
    let path = folder.join("libglfw.so");
    if !path.exists() {
        let bad = |error: zip::result::ZipError| Error::Damaged(error.to_string());
        let mut zip = zip::ZipArchive::new(std::fs::File::open(jar)?).map_err(bad)?;
        let entry = zip
            .file_names()
            .flatten()
            .find(|name| name.ends_with("/libglfw.so"))
            .map(|name| name.into_owned())
            .ok_or_else(|| Error::Unknown("no window library in its jar".to_owned()))?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(&entry).map_err(bad)?, &mut bytes)?;
        crate::store::write(&path, &bytes)?;
    }
    Ok(folder)
}
