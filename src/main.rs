//! One Frogspawn launcher for Linux and iOS. Linux runs a sandboxed game
//! inside the launcher window. iOS hosts Rust Edition in the same process.
//!
//! What a version needs and how it's started is in `frogspawn-core`, and the
//! display a game draws to in `frogspawn-stage`. Here: the window
//! (`launcher`), what takes a while (`work`), running a game in its sandbox
//! (`play`) and the pictures of blocks (`blocks`).

mod blocks;
#[cfg(test)]
mod by_hand;
mod doll;
mod enlarged;
mod finds;
mod holds;
mod horizon;
mod launcher;
#[cfg(target_os = "linux")]
mod links;
mod messages;
#[cfg(target_os = "linux")]
mod play;
#[cfg(target_os = "ios")]
mod play {
    pub fn step(
        _: &frogspawn_core::loader::Step,
        _: &frogspawn_core::fetch::Progress,
    ) -> frogspawn_core::Result<()> {
        Err(frogspawn_core::Error::Unknown(
            "Java loaders are unavailable on iPhone".into(),
        ))
    }
}
mod screenshots;
mod settings;
mod work;

use frogspawn_core::store::Store;
use launcher::Launcher;
use skaera::{App, Application, AssetSource, SharedString, WindowOptions, prelude::*};
#[cfg(target_os = "linux")]
use skaera::{Bounds, WindowBackgroundAppearance, WindowBounds, WindowDecorations, px, size};
use std::borrow::Cow;
use std::path::PathBuf;

/// What the desktop knows it by: its `.desktop` file's name.
const APP_ID: &str = "io.github.Mars7x.Frogspawn";

/// Its own icon, for its About dialog.
const APP_ICON: &str = "io.github.Mars7x.Frogspawn.svg";

/// The face of a player whose skin isn't known: our own drawing.
const HEAD: &str = "head.svg";

/// Skaera's icons, the app's own and the blocks.
struct Pictures;

impl AssetSource for Pictures {
    fn load(&self, path: &str) -> skaera::Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../data/icons/hicolor/scalable/apps/io.github.Mars7x.Frogspawn.svg"
            ))));
        }
        if path == HEAD {
            return Ok(Some(Cow::Borrowed(include_bytes!("../data/head.svg"))));
        }
        if path.starts_with("blocks/") {
            return Ok(Some(Cow::Owned(blocks::load(path)?)));
        }
        if path.starts_with(enlarged::WORLDS) || path.starts_with(enlarged::DRAWN) {
            return Ok(Some(Cow::Owned(enlarged::load(path)?)));
        }
        skaera::widgets::icons::Assets.load(path)
    }

    fn list(&self, _: &str) -> skaera::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Where it keeps everything.
#[cfg(target_os = "ios")]
fn folder() -> Option<PathBuf> {
    Some(frogspawn_ios::documents().join("Frogspawn"))
}
#[cfg(target_os = "linux")]
fn folder() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let data = set("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.or_else(|| Some(PathBuf::from(set("HOME")?).join(".local/share")));
    Some(data?.join("frogspawn"))
}

fn installations(
    store: &Store,
) -> frogspawn_core::Result<Vec<frogspawn_core::installation::Installation>> {
    let all = frogspawn_core::installation::list(store)?;
    #[cfg(target_os = "ios")]
    let all = all.into_iter().filter(|one| one.horizon).collect();
    Ok(all)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    skaera::sandbox::dispatch();
    messages::start();
    // Asked for first, to be answered while the GPU starts.
    #[cfg(target_os = "linux")]
    let desktop = skaera::widgets::Desktop::request();
    let folder = folder().ok_or("There’s no home folder to keep games in")?;
    // Two would write over each other's worlds and settings.
    #[cfg(target_os = "linux")]
    let Some(only) = skaera::OnlyCopy::open_in(&folder) else {
        return Ok(());
    };
    // The copy just closed may still be writing what this one is to read.
    #[cfg(target_os = "linux")]
    let turn = skaera::SaveTurn::wait_in(&folder);
    let store = Store::new(folder);
    #[cfg(target_os = "ios")]
    horizon::prepare_library(&store, &frogspawn_ios::documents().join("Rust Edition"))?;
    let (asks, news, first) = work::start(store.clone());
    let last = asks.clone();
    let app = Application::new().with_assets(Pictures);
    #[cfg(target_os = "linux")]
    let app = app.with_only_copy(only).with_save_turn(turn);
    app.run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        let desktop = desktop.wait();
        #[cfg(target_os = "ios")]
        let desktop = skaera::widgets::Desktop::read();
        skaera::widgets::init(cx, desktop);
        cx.on_app_quit(move |cx| {
            let last = last.clone();
            cx.background_spawn(async move { work::finish(&last) })
        })
        .detach();
        #[cfg(target_os = "linux")]
        let bounds = Bounds::centered(None, size(px(1120.), px(760.)), cx);
        #[cfg(target_os = "ios")]
        let options = WindowOptions::default();
        #[cfg(target_os = "linux")]
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(360.), px(420.))),
            window_background: WindowBackgroundAppearance::Transparent,
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some(APP_ID.into()),
            ..Default::default()
        };
        let holds = first.take();
        let opened = cx.open_window(options, |window, cx| {
            cx.new(|cx| Launcher::new(store, asks, news, holds, window, cx))
        });
        if let Err(error) = opened {
            log::error!("Couldn’t open a window: {error:?}");
            cx.quit();
        }
    });
    Ok(())
}
