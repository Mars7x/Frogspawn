//! What takes a while, away from the window: asking what versions there are,
//! making them ready, running a game and deleting one.

use crate::blocks::free;
use crate::finds::{self, About, Newer, Outcome, Reach, Results, Task};
use crate::holds::{self, AllHolds, Change, Done, Undo, View};
use crate::launcher::Step;
use crate::play;
use crate::screenshots::{self, Screenshot};
use crate::settings::Account;
use async_channel::{Receiver, Sender};
use frogspawn_core::fetch::{Fetcher, Progress};
use frogspawn_core::installation::{self, Installation};
use frogspawn_core::launch::Place;
use frogspawn_core::loader::{Loader, Offered};
use frogspawn_core::modrinth::{self, Search};
use frogspawn_core::mods::Added;
use frogspawn_core::packs;
use frogspawn_core::prepare::{manifest, prepare};
use frogspawn_core::signin::{self, Door, Member, Refused};
use frogspawn_core::skins::{self, Kind};
use frogspawn_core::store::Store;
use frogspawn_stage::{Desktop, Event, Stage};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// What the window asks for.
#[allow(clippy::large_enum_variant)] // One at a time, and rarely.
pub enum Ask {
    Versions,
    /// All an installation needs, downloaded.
    GetReady(Installation, Arc<Progress>),
    Play {
        installation: Installation,
        member: Member,
        place: Place,
        /// The room there is, in pixels.
        size: (i32, i32),
        progress: Arc<Progress>,
    },
    Delete(Installation),
    /// What these hold.
    Look(Vec<Installation>),
    /// A change to what one holds, keeping so many backups of a world.
    Change(Installation, Change, usize),
    /// The trash, emptied, pictures not needed any more, and the passes of
    /// all but these.
    Tidy(Vec<String>),
    SignIn(Arc<Progress>),
    /// Something to look for on Modrinth.
    Search(Search),
    /// All about one project there.
    About(String),
    /// The skins and capes there are to wear.
    Looks,
    /// One of the player's own, from a file.
    AddLook(Kind, PathBuf),
    /// Pictures from there, by address.
    Pictures(Vec<String>),
    /// The same, but large.
    Shots(Vec<String>),
    /// A change to an installation's mods, keeping so many backups of its
    /// worlds first. The number is its download's.
    Task(u64, Installation, Task, usize, Arc<Progress>),
    /// A mod pack, as a new installation.
    Pack(u64, String, Arc<Progress>),
    /// Whether there's anything newer.
    Newer(Installation),
    /// What an installation's mods can be used with.
    Reach(String, Vec<Added>),
    /// Which of an installation's mods a version and a loader leave out.
    LeftOut(Vec<Added>, String, Option<Loader>),
    Screenshots,
}

/// What it's told.
pub enum News {
    /// The versions there are, newest first.
    Versions(Result<Vec<String>, String>),
    /// An installation is ready to play, or why not.
    Ready(String, Result<(), String>),
    /// The game's display is open.
    Opened(Stage),
    /// Something from the running game.
    Game(Event),
    /// It ended, by itself or as asked: whether it went well.
    Ended(Result<bool, String>),
    Screenshots(Vec<Screenshot>),
    Holds(AllHolds),
    Changed(Result<Done, String>),
    Found(Search, Result<Results, String>),
    About(String, Result<About, String>),
    /// The player's own skins, and capes. The game's may be here now too.
    Looks(Vec<String>, Vec<String>),
    LookAdded(Kind, Result<String, String>),
    Picture(String, Option<View>),
    Shot(String, Option<PathBuf>),
    /// A change to mods is over.
    Tasked(u64, Result<Outcome, String>),
    /// A mod pack is known, and its installation made: its files are next.
    Made(u64, Installation),
    Newer(String, Result<Newer, String>),
    Reach(String, Result<(Reach, Offered), String>),
    /// For a version and a loader: what won't work, and what nobody knows of.
    LeftOut(
        String,
        Option<Loader>,
        Result<(Vec<String>, Vec<String>), String>,
    ),
    SignIn(Arc<Progress>, Step),
    /// Microsoft wants them to sign in again before they play.
    SignedOut,
    /// One couldn't be deleted, and why.
    NotDeleted(Installation, String),
}

/// Takes what's asked, each on a thread of its own.
pub fn start(store: Store) -> (Sender<Ask>, Receiver<News>) {
    let (ask, asked) = async_channel::unbounded();
    let (tell, news) = async_channel::unbounded();
    away("work", move || {
        while let Ok(ask) = asked.recv_blocking() {
            let (store, tell) = (store.clone(), tell.clone());
            away("task", move || answer(&store, ask, &tell));
        }
    });
    (ask, news)
}

fn away(name: &str, work: impl FnOnce() + Send + 'static) {
    let started = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work);
    if let Err(error) = started {
        log::error!("Couldn’t start work: {error}");
    }
}

fn answer(store: &Store, ask: Ask, tell: &Sender<News>) {
    let news = match ask {
        Ask::Versions => News::Versions(
            manifest(&Fetcher::default(), store)
                .map(|list| list.offered().map(|version| version.id.clone()).collect())
                .map_err(|error| error.to_string()),
        ),
        Ask::GetReady(one, progress) => {
            let done = prepare(
                &Fetcher::default(),
                store,
                &one.version,
                one.loader.as_ref(),
                &progress,
                &|step| play::step(step, &progress),
            );
            if let Err(error) = &done {
                log::warn!("{} isn’t ready: {error:?}", one.version);
            }
            News::Ready(one.id, done.map(|_| ()).map_err(|error| error.to_string()))
        }
        Ask::Play {
            installation,
            member,
            place,
            size,
            progress,
        } => {
            let ended = game(store, &installation, &member, &place, size, &progress, tell);
            if let Err(error) = &ended {
                log::warn!("The game didn’t start: {error}");
                if error.downcast_ref() == Some(&Refused::SignedOut) {
                    let _ = tell.try_send(News::SignedOut);
                    let _ = tell.try_send(News::Ended(Ok(true)));
                    return;
                }
            }
            News::Ended(ended.map_err(|error| error.to_string()))
        }
        Ask::Looks => {
            if let Err(error) = skins::unpack(store) {
                log::info!("The game’s skins aren’t here: {error}");
            }
            let _ = tell.try_send(own_looks(store));
            if let Err(error) = skins::capes(&Fetcher::default(), store) {
                log::info!("Some of the game’s capes aren’t here: {error}");
            }
            own_looks(store)
        }
        Ask::AddLook(kind, file) => {
            let added = std::fs::read(file)
                .map_err(frogspawn_core::Error::from)
                .and_then(|bytes| skins::add(store, kind, &bytes));
            let _ = tell.try_send(own_looks(store));
            News::LookAdded(kind, added.map_err(|error| error.to_string()))
        }
        Ask::Screenshots => News::Screenshots(screenshots::list(store)),
        Ask::Look(all) => {
            let held = |one: Installation| (one.id.clone(), holds::look(store, &one));
            News::Holds(all.into_iter().map(held).collect())
        }
        Ask::Change(one, change, keep) => {
            // Both, where a world went from one to the other.
            let mut touched = vec![one.clone()];
            match &change {
                Change::Move(_, other) => touched.push(other.clone()),
                Change::Undo(Undo::Installation(back, _)) => touched = vec![back.clone()],
                _ => {}
            }
            let done = holds::change(store, &one, change, keep);
            if let Err(error) = &done {
                log::warn!("A change to {} wasn’t made: {error:?}", one.id);
            }
            let held = |one: Installation| (one.id.clone(), holds::look(store, &one));
            let _ = tell.try_send(News::Holds(touched.into_iter().map(held).collect()));
            News::Changed(done.map_err(|error| error.to_string()))
        }
        Ask::Tidy(members) => {
            let members: Vec<&str> = members.iter().map(String::as_str).collect();
            signin::forget_others(store, &members);
            finds::tidy(store);
            if let Err(error) = store.empty_trash() {
                log::warn!("The trash wasn’t emptied: {error}");
            }
            return;
        }
        Ask::SignIn(progress) => {
            let done = sign_in(store, &progress, tell);
            if let Err(why) = &done {
                log::info!("Not signed in: {why:?}");
            }
            News::SignIn(progress, Step::Done(done))
        }
        Ask::Search(search) => {
            let found = finds::search(&search).map_err(|error| error.to_string());
            News::Found(search, found)
        }
        Ask::About(id) => {
            let about = finds::about(&id).map_err(|error| error.to_string());
            News::About(id, about)
        }
        Ask::Pictures(urls) => {
            finds::pictures(store, urls, &|url, view| {
                let _ = tell.try_send(News::Picture(url, view));
            });
            return;
        }
        Ask::Shots(urls) => {
            finds::shots(store, urls, &|url, shot| {
                let _ = tell.try_send(News::Shot(url, shot));
            });
            return;
        }
        Ask::Task(number, one, task, keep, progress) => {
            let done = finds::run(store, &one, task, keep, &progress);
            if let Err(error) = &done {
                log::warn!("{}’s mods weren’t changed: {error:?}", one.id);
            }
            let held = HashMap::from([(one.id.clone(), holds::look(store, &one))]);
            let _ = tell.try_send(News::Holds(held));
            News::Tasked(number, done.map_err(|error| error.to_string()))
        }
        Ask::Pack(number, project, progress) => {
            let made = pack(store, number, &project, &progress, tell);
            if let Err(error) = &made {
                log::warn!("A pack isn’t ready: {error:?}");
            }
            News::Tasked(
                number,
                made.map(Outcome::Done).map_err(|error| error.to_string()),
            )
        }
        Ask::Newer(one) => {
            let newer = finds::newer(store, &one).map_err(|error| error.to_string());
            // It may have found out what files put there by hand are.
            let held = HashMap::from([(one.id.clone(), holds::look(store, &one))]);
            let _ = tell.try_send(News::Holds(held));
            News::Newer(one.id, newer)
        }
        Ask::Reach(id, all) => {
            let reach = finds::reach(store, &all).map_err(|error| error.to_string());
            News::Reach(id, reach)
        }
        Ask::LeftOut(all, version, loader) => {
            let out = finds::left_out(&all, &version, loader.as_ref());
            News::LeftOut(version, loader, out.map_err(|error| error.to_string()))
        }
        Ask::Delete(one) => match installation::delete(store, &one) {
            Ok(place) => {
                let words = format!("“{}” deleted", one.name);
                News::Changed(Ok(Done::Deleted(words, Undo::Installation(one, place))))
            }
            Err(error) => News::NotDeleted(one, error.to_string()),
        },
    };
    let _ = tell.try_send(news);
}

/// Makes an installation from the mod pack `project`.
fn pack(
    store: &Store,
    number: u64,
    project: &str,
    progress: &Progress,
    tell: &Sender<News>,
) -> frogspawn_core::Result<Installation> {
    let fetcher = Fetcher::default();
    let about = modrinth::project(&fetcher, project)?;
    let release = packs::newest(&fetcher, project)?;
    let pack = packs::read(&fetcher, store, &release, progress)?;
    let all = installation::list(store)?;
    let name = installation::free_name(&about.title, &all);
    let mut one = installation::create(store, &name, free(&all), &pack.version)?;
    let _ = tell.try_send(News::Made(number, one.clone()));
    let from = packs::From {
        project: about.id,
        version: release.id,
        number: release.version_number,
        name: about.title,
    };
    let done = packs::install(&fetcher, store, &mut one, pack, from, None, progress);
    done.and_then(|()| {
        prepare(
            &fetcher,
            store,
            &one.version,
            one.loader.as_ref(),
            progress,
            &|step| play::step(step, progress),
        )
    })?;
    Ok(one)
}

fn sign_in(
    store: &Store,
    progress: &Arc<Progress>,
    tell: &Sender<News>,
) -> Result<Account, Refused> {
    let say = |step| {
        let _ = tell.try_send(News::SignIn(progress.clone(), step));
    };
    let door = Door::open();
    let code = door.ask()?;
    say(Step::Code(code.clone()));
    let member = door.wait(store, &code, progress, || say(Step::Entered))?;
    let mut account = Account {
        name: member.name,
        member: Some(member.id),
        ..Account::default()
    };
    // What they wear, if it can be had: it's no reason not to come in.
    if let Some(worn) = member.skin
        && let Ok(picture) = Fetcher::default().text(&worn.url)
        && let Ok(skin) = skins::add(store, Kind::Skin, &picture)
    {
        (account.skin, account.slim) = (skin, worn.slim);
        let _ = tell.try_send(own_looks(store));
    }
    Ok(account)
}

fn own_looks(store: &Store) -> News {
    let own = |kind| skins::own(store, kind);
    News::Looks(own(Kind::Skin), own(Kind::Cape))
}

/// Runs the game to its end, telling how it goes.
fn game(
    store: &Store,
    one: &Installation,
    member: &Member,
    place: &Place,
    size: (i32, i32),
    progress: &Arc<Progress>,
    tell: &Sender<News>,
) -> Result<bool, Box<dyn std::error::Error>> {
    // Nobody plays without an account Mojang says owns the game.
    let player = Door::open().player(store, member)?;
    // Checked again each time: quick when it's all here.
    let ready = prepare(
        &Fetcher::default(),
        store,
        &one.version,
        one.loader.as_ref(),
        progress,
        &|step| play::step(step, progress),
    )?;
    progress.check()?;
    let (send, events) = async_channel::unbounded();
    let (stage, display) = Stage::open(Desktop::read()?, size, send)?;
    let _ = tell.try_send(News::Opened(stage));
    let passing = tell.clone();
    away("game news", move || {
        while let Ok(event) = events.recv_blocking() {
            if passing.send_blocking(News::Game(event)).is_err() {
                return;
            }
        }
    });
    play::run(store, one, &ready, &player, place, display, progress)
}
