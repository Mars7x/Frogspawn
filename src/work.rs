//! What takes a while, away from the window: asking what versions there are,
//! making them ready, running a game and deleting one.

use crate::blocks::free;
use crate::finds::{self, About, Newer, Outcome, Reach, Results, Sent, Task};
use crate::holds::{self, AllHolds, Change, Done, Undo, View};
use crate::launcher::Step;
use crate::play;
use crate::screenshots::{self, Screenshot};
use crate::settings::Account;
use async_channel::{Receiver, Sender};
use frogspawn_core::controls;
use frogspawn_core::crash::{self, Crash};
use frogspawn_core::fetch::{Fetcher, Progress};
use frogspawn_core::installation::{self, Installation};
use frogspawn_core::launch::Place;
use frogspawn_core::loader::{Loader, Offered};
use frogspawn_core::looks;
use frogspawn_core::modrinth::{self, Search};
use frogspawn_core::mods::Added;
use frogspawn_core::numbers;
use frogspawn_core::packs::{self, Coming, Source};
use frogspawn_core::prepare::{left, manifest, prepare};
use frogspawn_core::signin::{self, Door, Member, Refused};
use frogspawn_core::skins::{self, Kind};
use frogspawn_core::storage::{self, Storage};
use frogspawn_core::store::{Store, write};
use frogspawn_core::{Arch, Error, java};
use frogspawn_sound::{May, Sense};
use frogspawn_stage::{Desktop, Event, Mode, Stage};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The pack to make an installation from.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // One at a time, and rarely.
pub enum Wanted {
    /// By its project on Modrinth.
    Project(String),
    /// A friend's.
    Sent(Sent),
    /// The rest of the one this was being made from.
    Rest(Installation),
}

pub enum Profile {
    Microsoft(Member),
    Offline {
        name: String,
        skin: String,
        slim: bool,
    },
}

/// What the window asks for.
#[allow(clippy::large_enum_variant)] // One at a time, and rarely.
pub enum Ask {
    /// This, kept in that file before anything asked after it. Waiting for the
    /// disk takes seconds where it's busy, so the window never does.
    Keep(PathBuf, Vec<u8>),
    /// To be told once all that was to be kept is.
    Kept(mpsc::Sender<()>),
    Versions,
    /// All an installation needs, downloaded.
    GetReady(Installation, Arc<Progress>),
    Play {
        installation: Installation,
        /// With the keys as they were last set, in whichever it was.
        carry: bool,
        profile: Profile,
        place: Place,
        /// Initial game dimensions and refresh rate.
        mode: Mode,
        /// What it may use, now or once that changes.
        may: May,
        progress: Arc<Progress>,
    },
    Delete(Installation),
    /// What these hold.
    Look(Vec<Installation>, Option<String>),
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
    /// The skins and capes there are to wear, with these that are owned, and
    /// the game's own blocks.
    Looks(Vec<String>),
    /// One of the player's own, from a file.
    AddLook(Kind, PathBuf),
    /// Has everyone see a skin, with slim arms or not, or a cape they own.
    ShowSkin(Member, PathBuf, bool),
    ShowCape(Member, Option<String>),
    RefreshCapes(Member),
    /// Texture I/O stays off the account's upload queue.
    CapePictures(String, Vec<String>),
    /// Pictures from there, by address.
    Pictures(Vec<String>),
    /// A change to an installation's mods, keeping so many backups of its
    /// worlds first. The number is its download's.
    Task(u64, Installation, Task, usize, Arc<Progress>),
    /// A mod pack, as a new installation.
    Pack(u64, Wanted, Arc<Progress>),
    /// Whether there's anything newer.
    Newer(Installation),
    /// What an installation's mods can be used with.
    Reach(String, Vec<Added>),
    /// Which of an installation's mods a version and a loader leave out.
    LeftOut(String, Vec<Added>, String, Option<Loader>),
    Screenshots,
    /// What the version this waits for still leaves out.
    Waits(Installation),
    /// Looks into a file a friend sent.
    Sent(PathBuf),
    /// Why the game stopped, which was opened then.
    Crash(Installation, u64),
    /// How much room these and the rest take, once what no installation uses
    /// is deleted, if it's to be.
    Storage(Vec<Installation>, bool),
}

/// Why a download stopped: nothing where it was asked to.
pub type Stopped = Option<String>;

fn stopped(error: Error) -> Stopped {
    match error {
        Error::Stopped => None,
        other => Some(other.to_string()),
    }
}

/// What it's told.
pub enum News {
    /// A change to this installation is taking long, and what it is, or it's
    /// over.
    UnderWay(String, Option<&'static str>),
    /// The versions there are, newest first.
    Versions(Result<Vec<String>, String>),
    /// An installation is ready to play, or why not.
    Ready(String, Result<(), Stopped>),
    /// Export of Minecraft resources for this launch.
    Preparing(Arc<Progress>, f32),
    /// The game's display is open.
    Opened(Arc<Progress>, Stage),
    /// The game wants this, and may not have it.
    Wants(Arc<Progress>, Sense),
    /// The game would have the desktop open this link.
    Link(Arc<Progress>, String),
    /// Something from the running game.
    Game(Arc<Progress>, Event),
    /// It ended, by itself or as asked: whether it went well. Which one is
    /// told by its progress.
    Ended(Arc<Progress>, Result<bool, String>),
    Screenshots(Vec<Screenshot>),
    /// More blocks have their small pictures.
    Blocks,
    Holds(AllHolds),
    /// A change to this installation is made, or why it isn't.
    Changed(String, Result<Done, String>),
    Sent(Result<Sent, String>),
    /// What an installation still waits for, and for which version.
    Waits(String, String, Vec<String>),
    /// Why an installation's game stopped.
    Crash(String, Crash),
    /// How large everything is, and the room that's left.
    Storage(Storage, u64),
    Found(Search, Result<Results, String>),
    About(String, Result<About, String>),
    /// The player's own skins, and capes. The game's skins and the capes they
    /// own may be here now too.
    Looks(Vec<String>, Vec<String>),
    LookAdded(Kind, Result<String, String>),
    /// Whether everyone sees it now.
    /// By whom, too: their name at Mojang.
    CapeSuperseded(String),
    Shown(Kind, String, Result<(), String>),
    Capes(String, Option<Vec<signin::Owned>>),
    CapePictures(String, bool),
    Picture(String, Option<View>),
    /// What an installation is now, after a change to it that failed.
    Stands(Installation),
    /// A change to mods is over.
    Tasked(u64, Result<Outcome, Stopped>),
    /// A mod pack is known, and its installation made: its files are next.
    Made(u64, Installation),
    Newer(String, Result<Newer, String>),
    Reach(String, Result<(Reach, Offered), String>),
    /// For a version and a loader: what won't work, and what nobody knows of.
    LeftOut(
        String,
        String,
        Option<Loader>,
        Result<(Vec<String>, Vec<String>), String>,
    ),
    SignIn(Arc<Progress>, Step),
    /// Microsoft wants them to sign in again before they play.
    SignedOut,
    /// A change couldn't be kept, and why.
    NotKept(String),
    /// One couldn't be deleted, and why.
    NotDeleted(Installation, String),
}

/// Takes what's asked, each on a thread of its own.
pub fn start(store: Store) -> (Sender<Ask>, Receiver<News>, First) {
    let (ask, asked) = async_channel::unbounded();
    let (tell, news) = async_channel::unbounded();
    frogspawn_core::mods::undo_unfinished(&store);
    let first = First::read(&store, &tell);
    away("work", move || {
        // Before anything can be played.
        if let Err(error) = java::put_renewed(&store) {
            log::warn!("Java stays as it is: {error}");
        }
        let mut next = None;
        let mut tasks: Vec<JoinHandle<()>> = Vec::new();
        let mut lines = HashMap::new();
        let mut looks: HashMap<String, mpsc::Sender<Ask>> = HashMap::new();
        while let Some(ask) = next.take().or_else(|| asked.recv_blocking().ok()) {
            match ask {
                Ask::Keep(path, bytes) => {
                    next = asked.try_recv().ok();
                    // Changed again already: only the last is written.
                    if matches!(&next, Some(Ask::Keep(to, _)) if *to == path) {
                        continue;
                    }
                    if let Err(error) = write(&path, &bytes) {
                        let _ = tell.try_send(News::NotKept(error.to_string()));
                    }
                }
                // Once each line has let go of its own, all of it's done.
                Ask::Kept(done) => {
                    for line in lines.values() {
                        let line: &Sender<Ask> = line;
                        let _ = line.try_send(Ask::Kept(done.clone()));
                    }
                    for line in looks.values() {
                        let _ = line.send(Ask::Kept(done.clone()));
                    }
                    let tasks = std::mem::take(&mut tasks);
                    away("tasks", move || {
                        for task in tasks {
                            let _ = task.join();
                        }
                        drop(done);
                    });
                }
                ask @ (Ask::ShowSkin(..) | Ask::ShowCape(..) | Ask::RefreshCapes(..)) => {
                    let (Ask::ShowSkin(member, ..)
                    | Ask::ShowCape(member, _)
                    | Ask::RefreshCapes(member)) = &ask
                    else {
                        continue;
                    };
                    let id = member.id.clone();
                    let line = looks
                        .entry(id.clone())
                        .or_insert_with(|| looks_in_line(&store, &tell));
                    if let Err(mpsc::SendError(failed)) = line.send(ask) {
                        looks.remove(&id);
                        if matches!(failed, Ask::RefreshCapes(_)) {
                            let _ = tell.try_send(News::Capes(id, None));
                        }
                    }
                }
                ask @ (Ask::Change(..) | Ask::Delete(_) | Ask::Play { .. }) => {
                    let (Ask::Change(one, ..)
                    | Ask::Delete(one)
                    | Ask::Play {
                        installation: one, ..
                    }) = &ask
                    else {
                        continue;
                    };
                    let line = lines
                        .entry(one.id.clone())
                        .or_insert_with(|| in_line(&store, &tell));
                    let _ = line.try_send(ask);
                }
                ask => {
                    let changes = matches!(ask, Ask::Task(..) | Ask::Pack(..));
                    let (store, tell) = (store.clone(), tell.clone());
                    let task = away("task", move || try_answer(&store, ask, &tell));
                    tasks.retain(|task| !task.is_finished());
                    tasks.extend(task.filter(|_| changes));
                }
            }
        }
    });
    (ask, news, first)
}

/// Answers `ask`. Should that fail badly, those after it are still answered,
/// and the window doesn't wait for this one.
fn try_answer(store: &Store, ask: Ask, tell: &Sender<News>) {
    let why = || "It couldn’t be done".to_owned();
    let failed = match &ask {
        Ask::Change(one, ..) => Some(News::Changed(one.id.clone(), Err(why()))),
        Ask::Delete(one) => Some(News::NotDeleted(one.clone(), why())),
        Ask::Task(number, ..) | Ask::Pack(number, ..) => {
            Some(News::Tasked(*number, Err(Some(why()))))
        }
        Ask::GetReady(one, ..) => Some(News::Ready(one.id.clone(), Err(Some(why())))),
        Ask::Crash(one, _) => Some(News::Crash(one.id.clone(), Crash::default())),
        Ask::RefreshCapes(member) => Some(News::Capes(member.id.clone(), None)),
        Ask::CapePictures(id, _) => Some(News::CapePictures(id.clone(), false)),
        Ask::ShowSkin(member, ..) => Some(News::Shown(Kind::Skin, member.id.clone(), Err(why()))),
        Ask::ShowCape(member, ..) => Some(News::Shown(Kind::Cape, member.id.clone(), Err(why()))),
        _ => None,
    };
    if catch_unwind(AssertUnwindSafe(|| answer(store, ask, tell))).is_err()
        && let Some(failed) = failed
    {
        let _ = tell.try_send(failed);
    }
}

/// Takes what's asked about one installation. Its changes are made one after
/// another, and it's played with all that were asked for before.
fn in_line(store: &Store, tell: &Sender<News>) -> Sender<Ask> {
    let (ask, asked) = async_channel::unbounded();
    let (store, tell) = (store.clone(), tell.clone());
    away("changes", move || {
        while let Ok(ask) = asked.recv_blocking() {
            match ask {
                Ask::Kept(done) => drop(done),
                ask @ Ask::Play { .. } => {
                    let (store, tell) = (store.clone(), tell.clone());
                    away("game", move || answer(&store, ask, &tell));
                }
                ask => try_answer(&store, ask, &tell),
            }
        }
    });
    ask
}

/// What the first page shows, read while the GPU starts, so that it's all
/// there as the window opens.
pub struct First(std::sync::mpsc::Receiver<AllHolds>);

impl First {
    fn read(store: &Store, tell: &Sender<News>) -> First {
        // Handed over by hand: whoever has it knows whether it was taken.
        let (hand, holds) = std::sync::mpsc::sync_channel(0);
        let (store_of, late_to) = (store.clone(), tell.clone());
        away("first", move || {
            let began = Instant::now();
            let all = installation::list(&store_of).unwrap_or_default();
            let holds = holds::all(&store_of, all, holds::saved_player(&store_of).as_deref());
            log::debug!("What’s in them read in {:?}", began.elapsed());
            // Too late for the first page: it's told as any other.
            if let Err(late) = hand.send(holds) {
                let _ = late_to.try_send(News::Holds(late.0));
            }
        });
        let (store, tell) = (store.clone(), tell.clone());
        away("blocks", move || {
            crate::blocks::look(&store, || {
                let _ = tell.try_send(own_looks(&store));
                make_blocks_ready(&tell);
            });
            make_blocks_ready(&tell);
        });
        First(holds)
    }

    /// What's in the installations, if it's read. The window doesn't wait: it's
    /// told later if not.
    pub fn take(self) -> Option<AllHolds> {
        self.0.try_recv().ok()
    }
}

/// Skin and cape uploads share an account worker, but have independent timers.
fn looks_in_line(store: &Store, tell: &Sender<News>) -> mpsc::Sender<Ask> {
    let (ask, asked) = mpsc::channel();
    let (store, tell) = (store.clone(), tell.clone());
    away("looks", move || {
        let mut pending = PendingLooks::default();
        let send = |ask| try_answer(&store, ask, &tell);
        loop {
            let next = match pending.deadline() {
                None => asked.recv().ok(),
                Some(at) => {
                    match asked.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(ask) => Some(ask),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            pending.send_due(Some(Instant::now()), send);
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => None,
                    }
                }
            };
            match next {
                Some(Ask::Kept(done)) => {
                    pending.send_due(None, send);
                    drop(done);
                }
                Some(change @ (Ask::ShowSkin(..) | Ask::ShowCape(..))) => {
                    if let Some(member) = pending.replace(change, Instant::now()) {
                        let _ = tell.try_send(News::CapeSuperseded(member));
                    }
                }
                // Profile reads never flush a pending upload.
                Some(request) => send(request),
                None => {
                    pending.send_due(None, send);
                    break;
                }
            }
        }
    });
    ask
}

const SETTLED: Duration = Duration::from_secs(8);

#[derive(Default)]
struct PendingLooks {
    skin: Option<(Instant, Ask)>,
    cape: Option<(Instant, Ask)>,
}

impl PendingLooks {
    fn deadline(&self) -> Option<Instant> {
        self.skin.iter().chain(&self.cape).map(|(at, _)| *at).min()
    }

    fn replace(&mut self, ask: Ask, now: Instant) -> Option<String> {
        let slot = match ask {
            Ask::ShowSkin(..) => &mut self.skin,
            Ask::ShowCape(..) => &mut self.cape,
            _ => unreachable!("only appearance changes are delayed"),
        };
        match slot.replace((now + SETTLED, ask)) {
            Some((_, Ask::ShowCape(member, _))) => Some(member.id),
            _ => None,
        }
    }

    /// Flush both slots on shutdown before releasing the save barrier.
    fn send_due(&mut self, now: Option<Instant>, mut send: impl FnMut(Ask)) {
        for slot in [&mut self.skin, &mut self.cape] {
            if let Some((_, ask)) = slot.take_if(|(at, _)| now.is_none_or(|now| *at <= now)) {
                send(ask);
            }
        }
    }
}

/// Wait for local changes and the latest appearance requests before quitting.
pub fn finish(asks: &Sender<Ask>) {
    let (done, kept) = mpsc::channel();
    if asks.try_send(Ask::Kept(done)).is_ok() {
        // Nobody says anything: it's done when nobody could any more.
        let _ = kept.recv();
    }
}

/// How long a change takes before it says it's under way.
const LONG: Duration = Duration::from_millis(500);

fn away(name: &str, work: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    let started = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work);
    started
        .inspect_err(|error| log::error!("Couldn’t start work: {error}"))
        .ok()
}

/// Has every block's small picture made, for a page of them.
fn make_blocks_ready(tell: &Sender<News>) {
    let tell = tell.clone();
    away("small blocks", move || {
        crate::blocks::prepare(|| {
            let _ = tell.try_send(News::Blocks);
        });
    });
}

/// Does `work` on the installation `id`. Should it take long, `words` say what's
/// under way till it's over, however it ends.
fn telling<T>(
    tell: &Sender<News>,
    id: &str,
    words: Option<&'static str>,
    work: impl FnOnce() -> T,
) -> T {
    let Some(words) = words else {
        return work();
    };
    std::thread::scope(|threads| {
        let (going, over) = mpsc::channel::<()>();
        let watch = move || {
            if over.recv_timeout(LONG) == Err(mpsc::RecvTimeoutError::Timeout) {
                let _ = tell.try_send(News::UnderWay(id.to_owned(), Some(words)));
                let _ = over.recv();
                let _ = tell.try_send(News::UnderWay(id.to_owned(), None));
            }
        };
        let _ = std::thread::Builder::new()
            .name("telling".to_owned())
            .spawn_scoped(threads, watch);
        // Gone once the work is, even if that fails badly.
        let _going = going;
        work()
    })
}

fn answer(store: &Store, ask: Ask, tell: &Sender<News>) {
    let news = match ask {
        // In order, before this.
        Ask::Keep(..) | Ask::Kept(_) => return,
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
            News::Ready(one.id, done.map(|_| ()).map_err(stopped))
        }
        Ask::Play {
            installation,
            carry,
            profile,
            place,
            mode,
            may,
            progress,
        } => {
            // Cancelled while it waited for changes before it.
            if progress.stop.load(Ordering::Relaxed) {
                let _ = tell.try_send(News::Ended(progress, Ok(true)));
                return;
            }
            let carry = carry && !installation.horizon;
            if carry && let Err(error) = controls::give(store, &installation) {
                log::warn!("The controls weren’t carried over: {error}");
            }
            let ended = game(
                store,
                &installation,
                &profile,
                &place,
                mode,
                may,
                &progress,
                tell,
            );
            if carry && let Err(error) = controls::keep(store, &installation) {
                log::info!("The controls weren’t kept: {error}");
            }
            if let Err(error) = &ended {
                log::warn!("The game didn’t start: {error}");
                if error.downcast_ref() == Some(&Refused::SignedOut) {
                    let _ = tell.try_send(News::SignedOut);
                    let _ = tell.try_send(News::Ended(progress, Ok(true)));
                    return;
                }
            }
            News::Ended(progress, ended.map_err(|error| error.to_string()))
        }
        Ask::Looks(owned) => {
            // Their own don't wait for the game's.
            let _ = tell.try_send(own_looks(store));
            crate::blocks::look(store, || {
                let _ = tell.try_send(own_looks(store));
            });
            make_blocks_ready(tell);
            let _ = tell.try_send(own_looks(store));
            if let Err(error) = skins::unpack(store) {
                log::info!("The game’s skins aren’t here: {error}");
            }
            let _ = tell.try_send(own_looks(store));
            fetch_capes(store, owned.iter());
            own_looks(store)
        }
        Ask::AddLook(kind, file) => {
            let added = std::fs::read(file)
                .map_err(frogspawn_core::Error::from)
                .and_then(|bytes| skins::add(store, kind, &bytes));
            let _ = tell.try_send(own_looks(store));
            News::LookAdded(kind, added.map_err(|error| error.to_string()))
        }
        Ask::RefreshCapes(member) => {
            let capes = Door::open()
                .capes(store, &member)
                .inspect_err(|reason| {
                    log::info!("Cape refresh failed: {reason}");
                })
                .ok();
            News::Capes(member.id, capes)
        }
        Ask::CapePictures(id, pictures) => {
            News::CapePictures(id, fetch_capes(store, pictures.iter()))
        }
        Ask::ShowSkin(member, picture, slim) => {
            let shown = std::fs::read(picture)
                .map_err(|why| why.to_string())
                .and_then(|bytes| {
                    Door::open()
                        .wear_skin(store, &member, &bytes, slim)
                        .map_err(|why| why.to_string())
                });
            News::Shown(Kind::Skin, member.id, shown)
        }
        Ask::ShowCape(member, cape) => {
            let shown = Door::open().wear_cape(store, &member, cape.as_deref());
            News::Shown(Kind::Cape, member.id, shown.map_err(|why| why.to_string()))
        }
        Ask::Screenshots => News::Screenshots(screenshots::list(store)),
        Ask::Look(all, player) => News::Holds(holds::all(store, all, player.as_deref())),
        Ask::Change(one, change, keep) => {
            // Both, where a world went from one to the other.
            let mut touched = vec![one.clone()];
            match &change {
                Change::Transfer(_, _, other) => touched.push(other.clone()),
                Change::Undo(Undo::Installation(back, _)) => touched = vec![back.clone()],
                _ => {}
            }
            let words = change.under_way();
            let work = || holds::change(store, &one, change, keep);
            let done = telling(tell, &one.id, words, work);
            if let Err(error) = &done {
                log::warn!("A change to {} wasn’t made: {error:?}", one.id);
            }
            let held = |one: Installation| (one.id.clone(), holds::look(store, &one));
            // What's chosen is shown already: that it's kept comes first.
            let shown = matches!(done, Ok(Done::Chosen(_)));
            let done = News::Changed(one.id, done.map_err(|error| error.to_string()));
            let held = || News::Holds(touched.into_iter().map(held).collect());
            if shown {
                let _ = tell.try_send(done);
                held()
            } else {
                let _ = tell.try_send(held());
                done
            }
        }
        Ask::Tidy(members) => {
            // First: what's deleted from now on is to be there for Undo.
            if let Err(error) = store.empty_trash() {
                log::warn!("The trash wasn’t emptied: {error}");
            }
            // Whose passes they are isn't known if the settings were damaged.
            if !store.damaged_settings().exists() {
                let members: Vec<&str> = members.iter().map(String::as_str).collect();
                signin::forget_others(store, &members);
            }
            finds::tidy(store);
            store.forget_unfinished();
            if let Err(error) = java::renew(&Fetcher::default(), store, Arch::here()) {
                log::info!("Java stays as it is: {error}");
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
        Ask::Task(number, mut one, task, keep, progress) => {
            let done = finds::run(store, &one, task, keep, &progress);
            if let Err(error) = &done {
                log::warn!("{}’s mods weren’t changed: {error:?}", one.id);
                // Some of it may have been, such as its version.
                if let Ok(now) = installation::read(store, &one.id) {
                    let _ = tell.try_send(News::Stands(now.clone()));
                    one = now;
                }
            }
            let held = HashMap::from([(one.id.clone(), holds::look(store, &one))]);
            let _ = tell.try_send(News::Holds(held));
            News::Tasked(number, done.map_err(stopped))
        }
        Ask::Pack(number, wanted, progress) => {
            let mut of = None;
            let made = pack(store, number, wanted, &progress, tell, &mut of);
            if let Err(error) = &made {
                log::warn!("A pack isn’t ready: {error:?}");
                // Its files may be in place, and only the game's missing.
                if let Some(now) = of.and_then(|id| installation::read(store, &id).ok()) {
                    let _ = tell.try_send(News::Stands(now));
                }
            }
            News::Tasked(number, made.map(Outcome::Done).map_err(stopped))
        }
        Ask::Sent(file) => {
            let sent = finds::sent(store, file).map_err(|error| error.to_string());
            News::Sent(sent)
        }
        Ask::Newer(one) => {
            let newer = finds::newer(store, &one).map_err(|error| error.to_string());
            // It may have found out what files put there by hand are.
            let held = HashMap::from([(one.id.clone(), holds::look(store, &one))]);
            let _ = tell.try_send(News::Holds(held));
            News::Newer(one.id, newer)
        }
        Ask::Waits(one) => {
            let version = one.wants.clone().unwrap_or_default();
            match finds::waits(store, &one) {
                Ok(names) => News::Waits(one.id, version, names),
                Err(error) => {
                    log::info!("What {} waits for isn’t known: {error}", one.id);
                    return;
                }
            }
        }
        Ask::Reach(id, all) => {
            let reach = finds::reach(store, &all).map_err(|error| error.to_string());
            News::Reach(id, reach)
        }
        Ask::LeftOut(id, all, version, loader) => {
            let out = finds::left_out(&all, &version, loader.as_ref());
            News::LeftOut(id, version, loader, out.map_err(|error| error.to_string()))
        }
        Ask::Crash(one, began) => {
            let crash = crash::look(store, &one, began);
            News::Crash(one.id, crash)
        }
        Ask::Storage(all, clear) => {
            // One made since it was asked needs its files too.
            let every = || {
                let now = installation::list(store).unwrap_or_default();
                [all.clone(), now].concat()
            };
            if clear && let Err(error) = storage::clear(store, &every()) {
                log::warn!("What nothing uses is still there: {error}");
            }
            let free = rustix::fs::statvfs(store.installations());
            let free = free.map_or(0, |disk| disk.f_bavail * disk.f_frsize);
            News::Storage(storage::measure(store, &all), free)
        }
        // A change to it that's under way ends first.
        Ask::Delete(one) => match holds::alone(&[&one.id], || installation::delete(store, &one)) {
            Ok(place) => {
                let words = format!("“{}” deleted", one.name);
                let id = one.id.clone();
                let undo = Undo::Installation(one, place);
                News::Changed(id, Ok(Done::Deleted(words, undo)))
            }
            Err(error) => News::NotDeleted(one, error.to_string()),
        },
    };
    let _ = tell.try_send(news);
}

/// Makes an installation from a pack.
fn pack(
    store: &Store,
    number: u64,
    wanted: Wanted,
    progress: &Progress,
    tell: &Sender<News>,
    of: &mut Option<String>,
) -> frogspawn_core::Result<Installation> {
    let fetcher = Fetcher::default();
    let make = |name: &str, version: &str, coming: Coming, file: Option<_>| {
        let all = installation::list(store)?;
        let name = installation::free_name(name, &all);
        let mut one = installation::create(store, &name, free(&all), version)?;
        if let Some(file) = file {
            packs::wait_with(store, &one, file)?;
        }
        one.coming = Some(coming);
        installation::save(store, &one)?;
        Ok::<_, Error>(one)
    };
    // One that's begun goes on from there: another isn't made.
    let (project, begun) = match wanted {
        Wanted::Project(project) => (Some(project), None),
        Wanted::Sent(sent) => {
            let pack = packs::read_file(&sent.file)?;
            // It's there to go on with, wherever it came from.
            let here = packs::bring(store, &sent.file)?;
            let one = make(&sent.name, &pack.version, Coming::File, Some(here))?;
            let _ = tell.try_send(News::Made(number, one.clone()));
            (None, Some(one))
        }
        Wanted::Rest(one) => match &one.coming {
            Some(Coming::Project(project)) => (Some(project.clone()), Some(one)),
            _ => (None, Some(one)),
        },
    };
    let (mut one, pack, from) = match (project, begun) {
        (Some(project), begun) => {
            let about = modrinth::project(&fetcher, &project)?;
            let release = packs::newest(&fetcher, &project)?;
            let pack = packs::read(&fetcher, store, &release, progress)?;
            let one = match begun {
                Some(one) => one,
                None => {
                    let coming = Coming::Project(about.id.clone());
                    let one = make(&about.title, &pack.version, coming, None)?;
                    let _ = tell.try_send(News::Made(number, one.clone()));
                    one
                }
            };
            let from = packs::From {
                project: about.id,
                version: release.id,
                number: release.version_number,
                name: about.title,
            };
            (one, pack, Source::Modrinth(from))
        }
        (None, Some(one)) => {
            let pack = packs::read_file(&packs::waiting(store, &one))?;
            let from = Source::File(pack.shared.clone());
            (one, pack, from)
        }
        (None, None) => return Err(Error::NotAPack),
    };
    let id = one.id.clone();
    *of = Some(id.clone());
    // The game comes after the pack's own.
    let game = left(
        &fetcher,
        store,
        &pack.version,
        pack.loader.as_ref(),
        progress,
    )?;
    progress.expect(pack.size() + game);
    holds::alone(&[&id], || {
        // It may have been deleted meanwhile.
        progress.check()?;
        frogspawn_core::mods::undo_last(store, &mut one)?;
        packs::install(&fetcher, store, &mut one, pack, from, None, progress)
    })?;
    let step = |step: &_| play::step(step, progress);
    let loader = one.loader.clone();
    prepare(
        &fetcher,
        store,
        &one.version,
        loader.as_ref(),
        progress,
        &step,
    )?;
    let one = holds::alone(&[&id], || {
        progress.check()?;
        // Something may have been changed since: that stays.
        let mut now = installation::read(store, &id)?;
        now.coming = None;
        installation::save(store, &now)?;
        frogspawn_core::Result::Ok(now)
    })?;
    let _ = std::fs::remove_file(packs::waiting(store, &one));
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
    let worn = member.capes.iter().find(|cape| cape.worn);
    account.cape = worn.map(|cape| cape.picture.clone());
    account.capes = member.capes;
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

/// Fetches the pictures of capes that are owned, those that aren't here yet.
fn fetch_capes<'a>(store: &Store, owned: impl Iterator<Item = &'a String>) -> bool {
    let fetcher = Fetcher::default();
    let mut complete = true;
    for picture in owned {
        if let Err(error) = skins::fetch_cape(&fetcher, store, picture) {
            log::info!("A cape isn’t here: {error}");
            complete = false;
        }
    }
    complete
}

fn own_looks(store: &Store) -> News {
    let own = |kind| skins::own(store, kind);
    News::Looks(own(Kind::Skin), own(Kind::Cape))
}

/// A local player's arm width is determined by the UUID. Fit the faces
/// of both arms and their sleeves to that model without changing identity.
fn local_texture(mut skin: image::RgbaImage, slim: bool, model: bool) -> Option<Vec<u8>> {
    if slim != model {
        let (old, new) = if slim { (3, 4) } else { (4, 3) };
        let before = skin.clone();
        for (x, y) in [(40, 16), (40, 32), (32, 48), (48, 48)] {
            let faces = |w| {
                [
                    (4, 0, w, 4),
                    (4 + w, 0, w, 4),
                    (4, 4, w, 12),
                    (4 + w, 4, 4, 12),
                    (8 + w, 4, w, 12),
                ]
            };
            for ((from, _, width, _), (to, top, wide, high)) in
                faces(old).into_iter().zip(faces(new))
            {
                for j in y + top..y + top + high {
                    for i in 0..wide {
                        let source = x + from + (2 * i + 1) * width / (2 * wide);
                        skin.put_pixel(x + to + i, j, *before.get_pixel(source, j));
                    }
                }
            }
        }
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    skin.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

/// Runs the game to its end, telling how it goes.
#[allow(clippy::too_many_arguments)]
fn game(
    store: &Store,
    one: &Installation,
    profile: &Profile,
    place: &Place,
    mode: Mode,
    may: May,
    progress: &Arc<Progress>,
    tell: &Sender<News>,
) -> Result<bool, Box<dyn std::error::Error>> {
    // Nobody plays without an account Mojang says owns the game.
    let player = match profile {
        Profile::Microsoft(member) => Door::open().player(store, member)?,
        Profile::Offline { name, .. } => signin::offline_player(store, name)?,
    };
    let open_stage = || -> Result<_, Box<dyn std::error::Error>> {
        let (passing, of) = (tell.clone(), progress.clone());
        let (stage, display) = Stage::open(Desktop::read()?, mode, move |event| {
            let _ = passing.try_send(News::Game(of.clone(), event));
        })?;
        let _ = tell.try_send(News::Opened(progress.clone(), stage));
        Ok(display)
    };
    if one.horizon {
        progress.check()?;
        let args = crate::horizon::arguments(store, one, place, mode.pixels())?;
        if !matches!(profile, Profile::Microsoft(_)) {
            return Err("Rust Edition requires a Microsoft account that owns Java Edition.".into());
        }
        crate::horizon::ensure_resources(store, progress, |fraction| {
            let _ = tell.try_send(News::Preparing(progress.clone(), fraction));
        })?;
        progress.check()?;
        let _owners = frogspawn_core::worlds::owner::prepare(store, one, place, &player.id)?;
        return play::horizon(store, one, open_stage()?, args, &player, progress);
    }
    // Checked again each time: quick when it's all here.
    let ready = prepare(
        &Fetcher::default(),
        store,
        &one.version,
        one.loader.as_ref(),
        progress,
        &|step| play::step(step, progress),
    )?;
    // Clear any temporary selection left by an interrupted local game,
    // including on the next Microsoft launch.
    looks::local_skin::clear(store, one)?;
    if let Err(error) = looks::ready(store, one) {
        log::warn!("The packs weren’t readied: {error}");
    }
    progress.check()?;
    let display = open_stage()?;
    let (asking, of) = (tell.clone(), progress.clone());
    let asks = Box::new(move |sense| {
        let _ = asking.try_send(News::Wants(of.clone(), sense));
    });
    let uses = (may, asks as Box<_>);
    let (telling, of) = (tell.clone(), progress.clone());
    let opens = Box::new(move |link| {
        let _ = telling.try_send(News::Link(of.clone(), link));
    });
    let began = frogspawn_core::installation::now();
    let worn = match profile {
        Profile::Offline { skin, slim, .. } if !matches!(place, Place::Server(_)) => {
            looks::local_skin::wear(store, one, &player.id, |model| {
                let path = skins::skin(store, skin, *slim)?;
                local_texture(crate::doll::open_skin(&path)?, *slim, model)
            })
            .unwrap_or_else(|error| {
                log::warn!("Couldn’t wear the local skin: {error}");
                None
            })
        }
        _ => None,
    };
    let ended = play::run(
        store,
        one,
        &ready,
        &player,
        place,
        (display, mode.pixels()),
        uses,
        opens,
        progress,
    );
    drop(worn);
    // Its words, where the game isn't played in English.
    let words = numbers::language(store, one).and_then(|code| {
        let name = format!("minecraft/lang/{code}");
        let of = |end| ready.assets.file(store, &format!("{name}.{end}"));
        of("json").or_else(|| of("lang"))
    });
    let kept = numbers::keep_deaths(store, one, &player.name, words.as_deref(), began);
    if let Err(error) = kept {
        log::warn!("How a world ended isn’t noted down: {error}");
    }
    Ok(ended? && !crash::broke_off(store, one, began))
}

#[cfg(test)]
mod tests {
    use super::*;
    use frogspawn_core::worlds;

    #[test]
    fn appearance_changes_settle_independently_and_flush_once() {
        let player = || Member {
            id: "a".into(),
            name: "Alex".into(),
            skin: None,
            capes: vec![],
        };
        let mut pending = PendingLooks::default();
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        pending.replace(Ask::ShowSkin(player(), "old".into(), false), start);
        pending.replace(Ask::ShowCape(player(), Some("old".into())), at(2));
        pending.replace(Ask::ShowSkin(player(), "new".into(), true), at(6));
        assert_eq!(pending.deadline(), Some(at(10)));
        assert_eq!(
            pending.replace(Ask::ShowCape(player(), None), at(7)),
            Some("a".into())
        );
        pending.send_due(Some(at(13)), |_| panic!("early upload"));
        let mut sent = Vec::new();
        pending.send_due(Some(at(14)), |ask| sent.push(ask));
        assert!(
            matches!(&sent[..], [Ask::ShowSkin(_, path, true)] if path == &PathBuf::from("new"))
        );
        pending.replace(Ask::ShowSkin(player(), "last".into(), false), at(14));
        pending.send_due(None, |ask| sent.push(ask));
        assert!(
            matches!(&sent[1..], [Ask::ShowSkin(_, path, false), Ask::ShowCape(_, None)] if path == &PathBuf::from("last"))
        );
        pending.send_due(None, |_| panic!("duplicate upload"));
        assert_eq!(pending.deadline(), None);
    }

    #[test]
    fn local_texture_fits_the_sleeves_but_keeps_the_head() {
        use image::{Rgba, RgbaImage, load_from_memory};
        for (from, to) in [(3, 4), (4, 3)] {
            let mut skin = RgbaImage::new(64, 64);
            let ink = Rgba([10, 20, 30, 255]);
            skin.put_pixel(12, 8, ink);
            for (x, y) in [(40, 16), (40, 32), (32, 48), (48, 48)] {
                for i in 0..from {
                    skin.put_pixel(x + 8 + from + i, y + 15, ink);
                }
            }
            let png = local_texture(skin, from == 3, to == 3).unwrap();
            let fitted = load_from_memory(&png).unwrap().into_rgba8();
            assert_eq!(*fitted.get_pixel(12, 8), ink);
            for (x, y) in [(40, 16), (40, 32), (32, 48), (48, 48)] {
                for i in 0..to {
                    assert_eq!(*fitted.get_pixel(x + 8 + to + i, y + 15), ink);
                }
            }
        }
    }

    /// What takes long says so, and that it's over, even if it fails badly.
    #[test]
    fn what_takes_long_says_so() {
        let (tell, news) = async_channel::unbounded();
        assert_eq!(telling(&tell, "one", Some("Saving"), || 5), 5);
        assert!(news.is_empty());
        let long = || {
            telling(&tell, "one", Some("Saving"), || {
                std::thread::sleep(LONG * 2);
                panic!("badly");
            })
        };
        assert!(catch_unwind(AssertUnwindSafe(long)).is_err());
        let said = std::iter::from_fn(|| news.try_recv().ok()).map(|news| match news {
            News::UnderWay(_, words) => words,
            _ => panic!("something else"),
        });
        assert_eq!(said.collect::<Vec<_>>(), [Some("Saving"), None]);
    }

    /// Quitting right after a few changes loses none of them.
    #[test]
    fn all_that_was_asked_for_is_done_before_it_quits() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let make = |name| installation::create(&store, name, "hill", "1.20.1").unwrap();
        let all = [make("One"), make("Two")];
        let (asks, _news, _first) = start(store.clone());
        for name in ["a", "b", "c", "d"] {
            for one in &all {
                let change = Change::NewWorld(name.to_owned(), worlds::Mode::Survival);
                asks.try_send(Ask::Change(one.clone(), change, 5)).unwrap();
            }
        }
        finish(&asks);
        for one in &all {
            assert_eq!(worlds::list(&store, one).len(), 4);
        }
    }

    /// The window goes on at once, and what was last to be kept is there by the
    /// time the app goes, or anything asked after it begins.
    #[test]
    fn what_was_last_kept_is_there_at_the_end() {
        let folder = tempfile::tempdir().unwrap();
        let (asks, news, _first) = start(Store::new(folder.path()));
        let (one, other) = (folder.path().join("one"), folder.path().join("other"));
        for at in 0..100u8 {
            asks.try_send(Ask::Keep(one.clone(), vec![at])).unwrap();
        }
        asks.try_send(Ask::Keep(other.clone(), vec![7])).unwrap();
        finish(&asks);
        assert_eq!(std::fs::read(&one).unwrap(), [99]);
        assert_eq!(std::fs::read(&other).unwrap(), [7]);
        // A folder is where the file should go.
        asks.try_send(Ask::Keep(folder.path().to_owned(), vec![1]))
            .unwrap();
        finish(&asks);
        assert!(matches!(news.try_recv(), Ok(News::NotKept(_))));
    }

    /// Too late for the first page, it's told as news. Never both or neither.
    #[test]
    fn whats_there_first_is_handed_over_or_told() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.20.1").unwrap();
        let (_asks, _news, first) = start(store.clone());
        assert!(first.0.recv().unwrap().contains_key(&one.id));
        let (_asks, news, first) = start(store);
        if first.take().is_none() {
            let told = news.recv_blocking();
            assert!(matches!(told, Ok(News::Holds(holds)) if holds.contains_key(&one.id)));
        }
        assert!(news.try_recv().is_err());
    }
}
