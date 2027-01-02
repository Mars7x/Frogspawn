//! The window from the keyboard, and what a screen reader hears of it.

use super::*;
use crate::finds::{Differs, Outcome, Results};
use crate::holds::Holds;
use crate::settings::Account;
use frogspawn_core::crash::{Cause, Crash};
use frogspawn_core::modrinth::{Found, Sort};
use frogspawn_core::mods::Added;
use frogspawn_core::packs::Coming;
use frogspawn_core::signin::{Owned, Refused};
use frogspawn_core::skins::{self, Kind};
use frogspawn_core::store::write;
use frogspawn_sound::Sense;
use frogspawn_stage::{Buffer, Event, Picture};
use skaera::{
    Entity, Modifiers, MouseButton, Role, ScrollDelta, ScrollWheelEvent, TestAppContext,
    TouchPhase, VisualTestContext, point, size,
};

struct Tried<'a> {
    launcher: Entity<Launcher>,
    asked: Receiver<Ask>,
    tell: Sender<News>,
    window: &'a mut VisualTestContext,
    store: Store,
    _folder: tempfile::TempDir,
}

/// Someone who has signed in.
fn player() -> Account {
    Account {
        member: Some("0123456789abcdef0123456789abcdef".into()),
        ..Account::default()
    }
}

/// With one account.
fn open(cx: &mut TestAppContext) -> Tried<'_> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let settings = Settings {
        accounts: vec![player()],
        ..Settings::default()
    };
    write(&store.settings(), &settings.written()).unwrap();
    let tried = open_in(folder, cx);
    // The launcher tests simulate a successful sign-in. Core tests exercise the store.
    tried
        .launcher
        .update_in(tried.window, |launcher, _, _| launcher.verified = true);
    tried
}

fn open_in(folder: tempfile::TempDir, cx: &mut TestAppContext) -> Tried<'_> {
    let store = Store::new(folder.path());
    cx.update(|cx| {
        cx.set_global(Style::for_scheme("Inter".into(), false, 0x3584e4));
        cx.set_animations_enabled(false);
    });
    let (asks, asked) = async_channel::unbounded();
    let (tell, news) = async_channel::unbounded();
    let of = store.clone();
    let (launcher, window) = cx.add_window_view(|window, cx| {
        Launcher::new(of, asks, news, Some(AllHolds::new()), window, cx)
    });
    window.simulate_resize(size(px(1100.), px(800.)));
    window.run_until_parked();
    Tried {
        launcher,
        asked,
        tell,
        window,
        store,
        _folder: folder,
    }
}

impl Tried<'_> {
    fn hear(&mut self, news: News) {
        self.tell.try_send(news).unwrap();
        self.window.run_until_parked();
    }

    /// The game that's open says `event`.
    fn says(&mut self, event: Event) {
        let game = self.has(|launcher| launcher.game.as_ref().map(game::Game::told_by));
        self.hear(News::Game(game.unwrap(), event));
    }

    /// It wants to use something.
    fn wants(&mut self, sense: Sense) {
        let game = self.has(|launcher| launcher.game.as_ref().map(game::Game::told_by));
        self.hear(News::Wants(game.unwrap(), sense));
    }

    /// It would open this.
    fn links(&mut self, link: &str) {
        let game = self.has(|launcher| launcher.game.as_ref().map(game::Game::told_by));
        self.hear(News::Link(game.unwrap(), link.to_owned()));
    }

    /// The game that's open ends.
    fn ended(&mut self, how: Result<bool, String>) {
        let game = self.has(|launcher| launcher.game.as_ref().map(game::Game::told_by));
        self.hear(News::Ended(game.unwrap(), how));
    }

    fn press(&mut self, keys: &str) {
        self.window.simulate_keystrokes(keys);
        self.window.run_until_parked();
    }

    fn focused(&mut self) -> String {
        let node = self.window.a11y_focused();
        node.and_then(|node| node.label().map(str::to_owned))
            .unwrap_or_default()
    }

    /// Presses the control called `name`, from the keyboard.
    #[track_caller]
    fn choose(&mut self, name: &str) {
        assert!(self.offers(name), "nothing called {name}");
        self.press("enter");
    }

    /// Whether there's a control called `name`, which has the focus then.
    fn offers(&mut self, name: &str) -> bool {
        (0..100).any(|_| {
            let tab = self.window.a11y_focused();
            let tab = tab.is_some_and(|node| node.role() == Role::Tab);
            if self.focused() == name && !(tab && name == "Play") {
                return true;
            }
            self.window.update(|window, _| window.focus_next());
            self.window.run_until_parked();
            false
        })
    }

    fn has<T>(&mut self, what: impl Fn(&Launcher) -> T) -> T {
        let launcher = self.launcher.clone();
        self.window.update(|_, cx| what(launcher.read(cx)))
    }

    /// Those kept by now, once what's asked for before them is done.
    fn settings(&mut self) -> Settings {
        while let Ok(ask) = self.asked.try_recv() {
            if let Ask::Keep(path, bytes) = ask {
                write(&path, &bytes).unwrap();
            }
        }
        Settings::read(&self.store)
    }

    /// A new one, made from the keyboard.
    fn make(&mut self) -> String {
        self.hear(News::Versions(Ok(vec!["26.4.1".into(), "1.20.1".into()])));
        self.press("ctrl-n");
        self.choose("Java Edition");
        self.press("enter");
        self.has(|launcher| launcher.all[0].id.clone())
    }
}

#[skaera::test]
fn horizon_is_optional_and_never_queues_java_preparation(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.press("ctrl-n");
    assert!(!tried.offers("Rust Edition"));
    tried.press("escape");
    tried.launcher.update_in(tried.window, |launcher, _, _| {
        launcher.horizon_available = true;
    });
    tried.press("ctrl-n");
    tried.choose("Rust Edition");
    tried.press("enter");
    assert_eq!(tried.has(|launcher| launcher.all.len()), 1);
    let created = tried.has(|launcher| launcher.all[0].clone());
    assert!(created.horizon);
    assert_eq!(created.name, "Rust Edition");
    assert_eq!(created.version, crate::horizon::VERSION);
    assert!(created.block.contains("copper"));
    assert!(created.loader.is_none() && created.pack.is_none());
    assert!(tried.has(|launcher| launcher.getting.is_empty()));
    while let Ok(ask) = tried.asked.try_recv() {
        assert!(!matches!(ask, Ask::GetReady(..)));
    }
    tried.choose("Launch");
    assert!(
        std::iter::from_fn(|| tried.asked.try_recv().ok())
            .any(|ask| matches!(ask, Ask::Play { installation, .. } if installation.horizon))
    );
}

#[skaera::test]
fn rust_edition_offers_an_existing_microsoft_account_for_a_local_player(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.launcher.update_in(tried.window, |launcher, _, _| {
        launcher.horizon_available = true;
        launcher.settings.accounts[0].name = "Alex".into();
        launcher.settings.accounts.push(Account::default());
        launcher.settings.me = 1;
    });
    tried.press("ctrl-n");
    tried.choose("Rust Edition");
    tried.press("enter");
    tried.choose("Launch");
    assert!(tried.has(|launcher| launcher.game.is_none()));
    tried.choose("Play as Alex");
    let member = std::iter::from_fn(|| tried.asked.try_recv().ok())
        .find_map(|ask| match ask {
            Ask::Play {
                installation,
                profile: crate::work::Profile::Microsoft(member),
                ..
            } if installation.horizon => Some(member),
            _ => None,
        })
        .expect("Rust Edition should start with the selected Microsoft account");
    assert_eq!(member.name, "Alex");
    assert_eq!(Some(member.id), player().member);
}

#[skaera::test]
fn one_is_made_and_gets_ready(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    assert!(matches!(tried.asked.try_recv(), Ok(Ask::Versions)));
    let id = tried.make();
    assert!(tried.has(|launcher| launcher.open.is_none()));
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    // Kept before anything else is asked about it.
    let Some(Ask::Keep(path, bytes)) = asked.find(|ask| matches!(ask, Ask::Keep(..))) else {
        panic!("it isn’t kept");
    };
    write(&path, &bytes).unwrap();
    let Some(Ask::GetReady(one, _)) = asked.find(|ask| matches!(ask, Ask::GetReady(..))) else {
        panic!("it isn’t being downloaded");
    };
    assert_eq!(
        (one.name.as_str(), one.version.as_str()),
        ("My Minecraft", "26.4.1")
    );
    assert_eq!(installation::list(&tried.store).unwrap().len(), 1);

    tried.hear(News::Ready(id.clone(), Err(Some("No internet".into()))));
    assert!(tried.has(|launcher| launcher.stopped.contains_key(&id)));
    tried.choose("Try again");
    assert!(tried.has(|launcher| launcher.getting.contains_key(&id)));
    tried.hear(News::Ready(id.clone(), Ok(())));
    assert!(tried.has(|launcher| launcher.getting.is_empty() && launcher.stopped.is_empty()));
}

/// With the snapshots there are hundreds of versions: only those near what's
/// seen are drawn, and the rest as they come.
#[skaera::test]
fn a_long_list_of_versions_is_drawn_in_part(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let all = (0..900).map(|at| format!("1.{at}"));
    tried.hear(News::Versions(Ok(all.collect())));
    tried.press("ctrl-n");
    tried.choose("Java Edition");
    tried.window.run_until_parked();
    assert!(tried.window.debug_bounds("version-1.0").is_some());
    assert!(tried.window.debug_bounds("version-1.899").is_none());
    let scroll = tried.has(|launcher| launcher.versions_scroll.0.clone());
    let most = scroll.max_offset().height;
    assert!(most > px(900. * 50.), "{most:?}");
    scroll.set_offset(point(px(0.), -most));
    for _ in 0..3 {
        tried.window.update(|window, _| window.refresh());
        tried.window.run_until_parked();
    }
    assert!(tried.window.debug_bounds("version-1.899").is_some());
    assert!(tried.window.debug_bounds("version-1.0").is_none());
}

#[skaera::test]
fn a_name_is_needed(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.hear(News::Versions(Ok(vec!["26.4.1".into()])));
    tried.press("ctrl-n");
    tried.choose("Java Edition");
    tried.press("backspace enter");
    assert_eq!(
        tried.has(|launcher| launcher.refused),
        Some("Give it a name")
    );
    assert!(tried.has(|launcher| launcher.all.is_empty()));
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.open.is_none()));
}

#[skaera::test]
fn what_is_deleted_can_come_back(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    tried.choose("My Minecraft");
    assert_eq!(
        tried.has(|launcher| launcher.pages.clone()),
        [Page::Installation(id)]
    );
    tried.choose("Settings");
    tried.choose("Delete this installation");
    assert!(tried.has(|launcher| launcher.all.is_empty() && launcher.pages.is_empty()));
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    let Some(Ask::Delete(one)) = asked.find(|ask| matches!(ask, Ask::Delete(_))) else {
        panic!("it isn’t deleted");
    };
    let undo = Undo::Installation(one.clone(), "/none".into());
    tried.hear(News::Changed(
        one.id.clone(),
        Ok(Done::Deleted("Deleted".into(), undo)),
    ));
    tried.choose("Undo");
    let asked = tried.asked.try_recv();
    assert!(matches!(
        asked,
        Ok(Ask::Change(_, Change::Undo(Undo::Installation(..)), _))
    ));
    // Not before it's there.
    assert!(tried.has(|launcher| launcher.all.is_empty()));
    tried.hear(News::Changed(one.id.clone(), Ok(Done::Back(one))));
    assert_eq!(tried.has(|launcher| launcher.all.len()), 1);
}

#[skaera::test]
fn each_copy_is_changed_as_it_was_to_be(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let all = [tried.make(), tried.make()];
    for id in &all {
        tried.hear(News::Ready(id.clone(), Ok(())));
    }
    let (launcher, of) = (tried.launcher.clone(), all.clone());
    tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, _| {
            let one = launcher.one(&of[0]).cloned().unwrap();
            launcher.alter(&one, Change::AddFile("/none".into()));
            launcher.copy(&of[0], Some(("Changing version".into(), Task::GoBack)));
            launcher.copy(&of[1], None);
        });
    });
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    let copy = |tried: &mut Tried, of: usize, id: &str| {
        let mut one = tried.has(|launcher| launcher.one(&all[of]).cloned().unwrap());
        one.id = id.into();
        tried.hear(News::Changed(all[of].clone(), Ok(Done::Made(one))));
        std::iter::from_fn(|| tried.asked.try_recv().ok())
            .any(|ask| matches!(ask, Ask::Task(_, one, Task::GoBack, ..) if one.id == id))
    };
    // The other's is there first, and something else goes wrong.
    assert!(!copy(&mut tried, 1, "other"));
    let failed = News::Changed(all[0].clone(), Err("No".into()));
    tried.hear(failed);
    assert!(tried.has(|launcher| !launcher.free(&all[0]) && launcher.free(&all[1])));
    assert!(copy(&mut tried, 0, "first"));
    assert!(tried.has(|launcher| launcher.free(&all[0]) && launcher.changes.is_empty()));
}

/// A game that waits for changes before it is gone as soon as it's cancelled,
/// and what the worker says of it later isn't taken for the next one's end.
#[skaera::test]
fn a_game_that_waits_is_cancelled_at_once(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let all = [tried.make(), tried.make()];
    for id in &all {
        tried.hear(News::Ready(id.clone(), Ok(())));
    }
    let (launcher, of) = (tried.launcher.clone(), all.clone());
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            let one = launcher.one(&of[0]).cloned().unwrap();
            launcher.alter(&one, Change::Played(0));
            launcher.play(&of[0], window, cx);
        });
    });
    let first = tried.has(|launcher| launcher.game.as_ref().unwrap().told_by());
    let (launcher, of) = (tried.launcher.clone(), all.clone());
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.exit(window, cx);
            assert!(launcher.game.is_none());
            launcher.play(&of[1], window, cx);
        });
    });
    tried.hear(News::Ended(first, Ok(true)));
    assert!(tried.has(|launcher| launcher.game.as_ref().is_some_and(|game| game.id == all[1])));
}

#[skaera::test]
fn it_quits_once_what_was_asked_for_is_done(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    let mut may = || {
        let may = |launcher: &mut Launcher, cx: &mut Context<Launcher>| launcher.may_close(cx);
        tried.window.update(|_, cx| launcher.update(cx, may))
    };
    assert!(may());
    tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, _| {
            let one = launcher.one(&id).cloned().unwrap();
            launcher.alter(&one, Change::BackUp("World".into()));
        });
    });
    let mut may = || {
        let may = |launcher: &mut Launcher, cx: &mut Context<Launcher>| launcher.may_close(cx);
        tried.window.update(|_, cx| launcher.update(cx, may))
    };
    assert!(!may());
    // They don't want to wait.
    assert!(may());
}

#[skaera::test]
fn worlds_and_servers_play_from_the_first_page(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    // One that can't open worlds itself is offered no new ones.
    assert!(tried.has(|launcher| launcher.can_hold_worlds().next().is_none()));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let holds = |store: &Store| {
        let mut holds = crate::holds::look(store, &one);
        holds.opens = true;
        News::Holds([(one.id.clone(), holds)].into())
    };
    tried.hear(holds(&tried.store));

    tried.choose("New world");
    tried.press("enter");
    let asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    let mut changes = asked.filter_map(|ask| match ask {
        Ask::Change(_, change, _) => Some(change),
        _ => None,
    });
    let Some(change) = changes.next() else {
        panic!("no world is made");
    };
    assert!(matches!(&change, Change::NewWorld(name, Mode::Survival) if name == "New world"));
    drop(changes);
    crate::holds::change(&tried.store, &one, change, 5).unwrap();
    tried.hear(holds(&tried.store));

    tried.choose("Add server");
    tried.window.simulate_input("not an address");
    tried.choose("Add");
    assert!(tried.has(|launcher| launcher.address_refused.is_some()));
    assert_eq!(tried.focused(), "Address");
    tried.press("escape");

    // The world is what was last played, so it's the one at the top.
    tried.choose("New world");
    let page = Page::World(id.clone(), "New world".into());
    assert_eq!(
        tried.has(|launcher| launcher.pages.clone()),
        std::slice::from_ref(&page),
        "its page"
    );
    // It grows out of its picture, which one that's gone has none of.
    let style = tried.window.update(|_, cx| cx.global::<Style>().clone());
    assert!(tried.has(|launcher| launcher.grows(None, &page, false, &style).is_some()));
    let gone = Page::World(id.clone(), "Gone".into());
    assert!(tried.has(|launcher| launcher.grows(None, &gone, false, &style).is_none()));
    assert!(tried.offers("Play"), "from its page");
    // Its installation is over it, and goes back to it.
    tried.choose("Installation");
    let of = Page::Installation(id.clone());
    assert_eq!(
        tried.has(|launcher| launcher.pages.clone()),
        [page.clone(), of]
    );
    tried.press("escape");
    assert_eq!(tried.has(|launcher| launcher.pages.clone()), [page]);
    assert_eq!(tried.focused(), "Installation", "where it was");
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.pages.is_empty()));
    assert!(tried.offers("Launch"), "its installation, from its card");
    tried.choose("Play");
    let place = Place::World("New world".into());
    assert!(tried.has(|launcher| {
        launcher
            .game
            .as_ref()
            .is_some_and(|game| game.place == place)
    }));
}

#[skaera::test]
fn new_world_waits_for_a_tap_and_keeps_play_still(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let mut holds = crate::holds::look(&tried.store, &one);
    holds.opens = true;
    tried.hear(News::Holds([(id, holds)].into()));
    let window = &mut *tried.window;
    window.simulate_typing_on_screen();
    window.simulate_keyboard(px(34.), size(px(430.), px(898.)));
    window.run_until_parked();
    let hero = window.debug_bounds("hero-last").unwrap();
    let launcher = tried.launcher.clone();
    launcher.update_in(window, |launcher, window, cx| {
        launcher.show_dialog(Open::NewWorld, window, cx);
        cx.notify();
    });
    window.run_until_parked();
    let field = launcher.read_with(window, |launcher, cx| launcher.name.focus_handle(cx));
    window.update(|window, _| assert!(!field.is_focused(window)));
    let name = window.debug_bounds("name").unwrap();
    window.simulate_click(name.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, _| assert!(field.is_focused(window)));
    for kept in [150., 350., 170., 34.] {
        window.simulate_keyboard(px(kept), size(px(430.), px(932. - kept)));
        window.run_until_parked();
        assert_eq!(window.debug_bounds("hero-last"), Some(hero));
    }
}

/// What a world has to say is beside its picture, as tall, and under it on a
/// phone. So is what's in an installation.
#[skaera::test]
fn numbers_are_beside_what_was_played_last(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    for mode in [Mode::Survival, Mode::Hardcore, Mode::Creative] {
        let new = Change::NewWorld("Pond".into(), mode);
        crate::holds::change(&tried.store, &one, new, 5).unwrap();
        let mut holds = crate::holds::look(&tried.store, &one);
        holds.opens = true;
        holds.worlds.truncate(1);
        tried.hear(News::Holds([(id.clone(), holds)].into()));
        for (wide, beside) in [(1100., true), (760., true), (640., false), (360., false)] {
            tried.window.simulate_resize(size(px(wide), px(700.)));
            tried.window.run_until_parked();
            let card = tried.window.debug_bounds("hero-spot").unwrap();
            let numbers = tried.window.debug_bounds("numbers").unwrap();
            if beside {
                assert_eq!(
                    (card.top(), card.bottom()),
                    (numbers.top(), numbers.bottom())
                );
                assert!(numbers.left() > card.right() && numbers.right() < px(wide));
            } else {
                assert!(numbers.top() > card.bottom(), "{wide}");
                assert_eq!(
                    (card.left(), card.right()),
                    (numbers.left(), numbers.right())
                );
            }
        }
    }
    let mut holds = crate::holds::look(&tried.store, &one);
    let ago = holds.worlds[0].world.played;
    tried.launcher.update(tried.window, |launcher, _| {
        launcher.all[0].played = Some(ago + 9);
    });
    holds.worlds.truncate(1);
    tried.hear(News::Holds([(id, holds)].into()));
    tried.window.simulate_resize(size(px(1100.), px(800.)));
    tried.window.run_until_parked();
    let card = tried.window.debug_bounds("hero-last").unwrap();
    let inside = tried.window.debug_bounds("numbers").unwrap();
    assert_eq!((card.top(), card.bottom()), (inside.top(), inside.bottom()));
}

#[skaera::test]
fn someone_signs_in(cx: &mut TestAppContext) {
    let mut tried = open_in(tempfile::tempdir().unwrap(), cx);
    assert!(tried.has(|launcher| launcher.settings.accounts.is_empty()));
    let start = |tried: &mut Tried, button: &str| {
        while tried.asked.try_recv().is_ok() {}
        tried.choose(button);
        match tried.asked.try_recv() {
            Ok(Ask::SignIn(progress)) => progress,
            _ => panic!("nobody was asked"),
        }
    };
    let first = start(&mut tried, "Sign in with Microsoft");
    tried.hear(News::SignIn(
        first.clone(),
        Step::Done(Err(Refused::NotOwned)),
    ));
    let second = start(&mut tried, "Use another account");
    // What comes late from the first changes nothing.
    tried.hear(News::SignIn(first, Step::Done(Ok(Account::default()))));
    assert!(tried.has(|launcher| launcher.settings.accounts.is_empty()));
    let account = Account {
        name: "Fern".into(),
        member: Some("0f".into()),
        ..Account::default()
    };
    let done = Step::Done(Ok(account.clone()));
    tried.hear(News::SignIn(second, done));
    let kept = tried.settings();
    assert_eq!((kept.accounts, kept.me), (vec![account], 0));
    // Closing the dialog gives up on the next.
    tried.make();
    tried.choose("Fern");
    tried.press("end up enter");
    let third = start(&mut tried, "Sign in with Microsoft");
    tried.press("escape");
    assert!(third.stop.load(Ordering::Relaxed));
}

#[skaera::test]
fn the_first_page_leads_to_the_main_one(cx: &mut TestAppContext) {
    let mut tried = open_in(tempfile::tempdir().unwrap(), cx);
    tried.hear(News::Versions(Ok(vec!["26w51a".into(), "26.4.1".into()])));
    tried.choose("Sign in with Microsoft");
    assert!(tried.has(|launcher| launcher.signs.is_some()));
    // Escape and Back go back to where it starts.
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.signs.is_none()));
    tried.choose("Sign in with Microsoft");
    tried.choose("Back");
    assert!(tried.has(|launcher| launcher.signs.is_none()));
    tried.choose("Sign in with Microsoft");
    let progress = tried.launcher.clone();
    let progress = tried
        .window
        .update(|_, cx| progress.read(cx).signs.clone().unwrap());
    let done = Step::Done(Ok(player()));
    tried.hear(News::SignIn(progress, done));
    tried.choose("New installation");
    assert!(tried.has(|launcher| matches!(launcher.open, Some(Open::Add))));
}

#[skaera::test]
fn nobody_plays_without_signing_in(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    while tried.asked.try_recv().is_ok() {}
    // As if someone had written an account into the settings.
    tried
        .launcher
        .update_in(tried.window, |launcher, window, cx| {
            launcher.verified = false;
            launcher.settings.accounts = vec![Account::default()];
            launcher.play(&id, window, cx);
            assert!(launcher.game.is_none());
            assert!(matches!(launcher.open, Some(Open::Again(..))));
        });
    while let Ok(asked) = tried.asked.try_recv() {
        assert!(!matches!(asked, Ask::Play { .. }));
    }
}

#[skaera::test]
fn offline_play_keeps_the_selected_name_and_world(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let place = Place::World("Oak".into());
    tried
        .launcher
        .update_in(tried.window, |launcher, window, cx| {
            launcher.settings.accounts.push(Account {
                name: "Alex".into(),
                skin: "sunny".into(),
                slim: true,
                ..Account::default()
            });
            launcher.settings.me = 1;
            launcher.play_at(&id, place.clone(), window, cx);
            assert!(launcher.game.is_some());
            assert_eq!(launcher.settings.me, 1);
            assert!(std::iter::from_fn(|| tried.asked.try_recv().ok()).any(
                |ask| matches!(ask, Ask::Play { installation, profile: crate::work::Profile::Offline { name, skin, slim: true }, place: to, .. }
                    if installation.id == id && to == place && name == "Alex" && skin == "sunny")
            ));
            cx.notify();
        });
    // A missing stored pass still offers recovery for this same world.
    tried.hear(News::SignedOut);
    tried.ended(Ok(true));
    for wide in [1100., 360.] {
        tried.window.simulate_resize(size(px(wide), px(800.)));
        tried.window.run_until_parked();
        let body = tried.window.debug_bounds("sign-in-body").unwrap();
        let button = tried.window.debug_bounds("sign-in-button").unwrap();
        let left = button.left() - body.left();
        let right = body.right() - button.right();
        assert!(left >= px(0.) && right >= px(0.) && f32::from(left - right).abs() <= 1.);
    }
    tried.choose("Play as Player");
    assert_eq!(tried.has(|launcher| launcher.settings.me), 0);
    assert!(std::iter::from_fn(|| tried.asked.try_recv().ok()).any(
        |ask| matches!(ask, Ask::Play { installation, profile: crate::work::Profile::Microsoft(member), place: to, .. }
            if installation.id == id && to == place && Some(&member.id) == player().member.as_ref())
    ));
}

#[skaera::test]
fn offline_accounts_can_be_added_selected_and_removed(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.choose("Player");
    tried.press("end up up enter");
    assert!(tried.has(|launcher| matches!(launcher.open, Some(Open::OfflineAccount))));
    for invalid in ["", "two words", "pLaYeR", "12345678901234567"] {
        tried.press("ctrl-a backspace");
        tried.window.simulate_input(invalid);
        tried.press("enter");
        assert!(
            tried.has(|launcher| launcher.refused.is_some()),
            "{invalid}"
        );
        assert_eq!(tried.focused(), "Name");
    }
    tried.press("ctrl-a backspace");
    tried.window.simulate_input("Fern_2");
    tried.press("enter");
    let saved = tried.settings();
    assert_eq!(saved.accounts.len(), 2);
    assert_eq!(saved.me, 1);
    assert_eq!(saved.accounts[0], player());
    assert_eq!(saved.accounts[1].name, "Fern_2");
    assert!(saved.accounts[1].member.is_none());

    tried.choose("Fern_2");
    tried.press("home enter");
    assert_eq!(tried.settings().me, 0);
    tried.choose("Player");
    tried.press("home down enter");
    assert_eq!(tried.settings().me, 1);
    tried.choose("Fern_2");
    tried.press("end enter");
    assert_eq!(tried.settings().accounts, [player()]);
    tried.choose("Undo");
    assert_eq!(tried.settings(), saved);

    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let mut holds = crate::holds::look(&tried.store, &one);
    holds.opens = true;
    tried.hear(News::Holds([(id, holds)].into()));
    tried.choose("New world");
    tried.press("enter");
    let change = std::iter::from_fn(|| tried.asked.try_recv().ok()).find_map(|ask| match ask {
        Ask::Change(_, change @ Change::NewWorld(..), _) => Some(change),
        _ => None,
    });
    crate::holds::change(&tried.store, &one, change.unwrap(), 5).unwrap();
    assert_eq!(tried.has(|launcher| launcher.me().name), "Fern_2");
}

#[skaera::test]
fn signing_out_still_allows_offline_worlds(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.choose("Player");
    tried.press("end enter");
    tried.choose("Add an offline account");
    tried.window.simulate_input("Birch");
    tried.press("enter");
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    assert!(tried.has(|launcher| launcher.game.is_some() && launcher.me().name == "Birch"));
}

#[skaera::test]
fn someone_signs_out(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.choose("Player");
    tried.press("end enter");
    assert!(tried.settings().accounts.is_empty());
    tried.choose("Undo");
    assert_eq!(tried.settings().accounts, [player()]);
}

#[skaera::test]
fn cape_checks_retry_and_resume_without_opening_skins(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = player().member.unwrap();
    let activate = |t: &mut Tried| {
        t.window.update(|window, _| window.activate_window());
        t.window.run_until_parked();
    };
    let advance = |t: &mut Tried, seconds| {
        t.window
            .executor()
            .advance_clock(Duration::from_secs(seconds));
        t.window.run_until_parked();
    };
    let checks = |t: &Tried| {
        std::iter::from_fn(|| t.asked.try_recv().ok())
            .filter(|ask| matches!(ask, Ask::RefreshCapes(_)))
            .count()
    };
    activate(&mut tried);
    assert_eq!(checks(&tried), 1);
    tried.hear(News::Capes(id.clone(), None));
    advance(&mut tried, 59);
    assert_eq!(checks(&tried), 0);
    advance(&mut tried, 2);
    assert_eq!(checks(&tried), 1, "retry after a failed startup check");
    tried.hear(News::Capes(id.clone(), Some(vec![])));
    tried.window.deactivate_window();
    activate(&mut tried);
    assert_eq!(checks(&tried), 0, "ignore quick focus changes");
    tried.window.deactivate_window();
    advance(&mut tried, 1801);
    assert_eq!(checks(&tried), 0, "no background polling");
    activate(&mut tried);
    assert_eq!(checks(&tried), 1, "refresh stale data on return");
    tried.hear(News::Capes(id, Some(vec![])));
    advance(&mut tried, 1801);
    assert_eq!(checks(&tried), 1, "check even on Play");
}

#[skaera::test]
fn new_capes_arrive_without_signing_in_again(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.window.update(|window, _| window.activate_window());
    tried.window.run_until_parked();
    let id = player().member.unwrap();
    let refresh = |tried: &Tried| {
        std::iter::from_fn(|| tried.asked.try_recv().ok())
            .any(|ask| matches!(ask, Ask::RefreshCapes(member) if member.id == id))
    };
    assert!(refresh(&tried));
    tried.hear(News::Capes(id.clone(), None));
    tried.press("ctrl-3");
    assert!(refresh(&tried));
    let tick = |tried: &mut Tried| {
        tried
            .window
            .executor()
            .advance_clock(Duration::from_secs(301));
        tried.window.run_until_parked();
    };
    tick(&mut tried);
    assert!(!refresh(&tried), "one request at a time");
    tried.hear(News::Capes(id.clone(), None));
    tick(&mut tried);
    assert!(refresh(&tried), "retry while Skins stays open");
    let wings = Owned {
        id: "wings".into(),
        name: "Winter Wings".into(),
        picture: "a".repeat(64),
        worn: false,
    };
    tried.hear(News::Capes(id.clone(), Some(vec![wings.clone()])));
    assert_eq!(tried.settings().accounts[0].capes, [wings.clone()]);
    tried.hear(News::Capes(id.clone(), None));
    tried.hear(News::Capes("someone-else".into(), Some(vec![])));
    assert_eq!(tried.has(|launcher| launcher.me().capes), [wings]);
    assert!(tried.has(|launcher| launcher.me().cape.is_none()));
    tried.press("ctrl-1");
    tick(&mut tried);
    assert!(!refresh(&tried), "stop checking after leaving Skins");
}

#[skaera::test]
fn a_secondary_click_and_delete_do_not_equip_the_custom_cape(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let mut cape = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(64, 32, image::Rgba([125, 64, 235, 255]))
        .write_to(&mut cape, image::ImageFormat::Png)
        .unwrap();
    let id = skins::add(&tried.store, Kind::Cape, cape.get_ref()).unwrap();
    tried.press("ctrl-3");
    tried.hear(News::Looks(Vec::new(), vec![id.clone()]));
    let target = tried
        .window
        .debug_bounds("capes-grid-custom-1")
        .unwrap()
        .center();
    tried
        .window
        .simulate_mouse_down(target, MouseButton::Right, Modifiers::default());
    tried
        .window
        .simulate_mouse_up(target, MouseButton::Right, Modifiers::default());
    tried.window.run_until_parked();
    assert!(tried.window.debug_bounds("look-menu-remove").is_some());
    assert!(tried.has(|launcher| launcher.me().cape.is_none()));
    tried.press("escape");
    let focus = tried.has(|launcher| launcher.capes_grid.focus.clone());
    tried.window.update(|window, _| window.focus(&focus));
    tried.press("home delete");
    assert_eq!(skins::own(&tried.store, Kind::Cape), [id]);
    tried.press("right delete");
    assert!(skins::own(&tried.store, Kind::Cape).is_empty());
    assert!(tried.has(|launcher| launcher.me().cape.is_none()));
}

#[skaera::test]
fn tapping_a_different_appearance_gives_one_selection_click(cx: &mut TestAppContext) {
    for (kind, height, tile) in [
        (Kind::Skin, 64, "skins-grid-custom-0"),
        (Kind::Cape, 32, "capes-grid-custom-1"),
    ] {
        let mut tried = open(cx);
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(64, height, image::Rgba([125, 64, 235, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let id = skins::add(&tried.store, kind, png.get_ref()).unwrap();
        tried.press("ctrl-3");
        tried.hear(match kind {
            Kind::Skin => News::Looks(vec![id], vec![]),
            Kind::Cape => News::Looks(vec![], vec![id]),
        });
        let target = tried.window.debug_bounds(tile).unwrap().center();
        tried.window.haptics();
        tried.window.simulate_event(skaera::TouchHoldEvent {
            position: target,
            phase: skaera::TouchHold::Touched,
        });
        assert!(tried.window.haptics().is_empty());
        tried.window.simulate_click(target, Modifiers::default());
        tried.window.run_until_parked();
        assert_eq!(tried.window.haptics(), [skaera::Haptic::Click], "{tile}");
    }
}

#[skaera::test]
fn a_skin_is_worn_and_taken_back(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let mut skin = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(64, 64, image::Rgba([90, 160, 90, 255]))
        .write_to(&mut skin, image::ImageFormat::Png)
        .unwrap();
    let id = skins::add(&tried.store, Kind::Skin, skin.get_ref()).unwrap();
    tried.press("ctrl-3");
    tried.hear(News::Looks(vec![id.clone()], Vec::new()));
    let focus = tried.has(|launcher| launcher.skins_grid.focus.clone());
    tried.window.update(|window, _| window.focus(&focus));
    tried.press("enter");
    assert_eq!(tried.has(|launcher| launcher.me().skin), id);
    tried.choose("Slim");
    assert!(tried.settings().accounts[0].slim);
    tried.window.update(|window, _| window.focus(&focus));
    tried.window.run_until_parked();
    tried.press("menu");
    assert!(
        tried.has(|launcher| launcher.look_menu.is_some()),
        "menu state, focused {:?}",
        here(&mut tried)
    );
    assert!(tried.window.debug_bounds("look-menu-remove").is_some());
    tried.press("enter");
    assert_eq!(tried.has(|launcher| launcher.me().skin), "steve");
    assert!(skins::own(&tried.store, Kind::Skin).is_empty());
    tried.choose("Undo");
    assert_eq!(tried.has(|launcher| launcher.me().skin), id);
    // Others see it again as well.
    let asked = std::iter::from_fn(|| tried.asked.try_recv().ok()).collect::<Vec<_>>();
    let mut shown = asked.iter().filter_map(|ask| match ask {
        Ask::ShowSkin(_, picture, _) => picture.file_stem()?.to_str(),
        _ => None,
    });
    assert_eq!(shown.next_back(), Some(&*id));
    for ask in asked {
        if let Ask::Keep(path, bytes) = ask {
            write(&path, &bytes).unwrap();
        }
    }
    assert_eq!(skins::own(&tried.store, Kind::Skin), [id]);
}

/// The pointer goes over the skins to choose, out of the window and back: it
/// turns the figure all along, lights nothing, and lets go once.
#[skaera::test]
fn the_figure_turns_wherever_the_pointer_goes(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.press("ctrl-3");
    let figure = tried.has(|launcher| launcher.figure.clone());
    let stage = tried.window.debug_bounds("figure").unwrap();
    let left = Some(MouseButton::Left);
    let yaw = {
        let figure = figure.clone();
        move |tried: &mut Tried| {
            tried.window.run_until_parked();
            tried.window.update(|_, cx| figure.read(cx).yaw())
        }
    };
    let still = yaw(&mut tried);
    let at = stage.center();
    let window = &mut tried.window;
    window.simulate_mouse_move(at, None, Modifiers::default());
    window.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    let mut last = still;
    for x in [stage.right() + px(60.), px(1090.), px(1400.)] {
        let to = point(x, at.y);
        tried
            .window
            .simulate_mouse_move(to, left, Modifiers::default());
        let now = yaw(&mut tried);
        assert!(now > last, "{x:?}: {now} after {last}");
        last = now;
    }
    let out = point(px(1400.), at.y);
    let window = &mut tried.window;
    window.simulate_mouse_up(out, MouseButton::Left, Modifiers::default());
    let last = yaw(&mut tried);
    tried
        .window
        .simulate_mouse_move(at, None, Modifiers::default());
    assert_eq!(yaw(&mut tried), last);

    // Let go of where the window didn't hear it.
    let window = &mut tried.window;
    window.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(stage.origin, None, Modifiers::default());
    window.simulate_mouse_move(at, left, Modifiers::default());
    assert_eq!(yaw(&mut tried), last);
}

/// Both axes belong to the preview from the first motion of a finger.
/// A touchpad scrolls the page instead.
#[skaera::test]
fn a_finger_turns_the_figure(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    // On a phone, where it's on a page that scrolls.
    tried.window.simulate_resize(size(px(450.), px(700.)));
    tried.press("ctrl-3");
    let figure = tried.has(|launcher| launcher.figure.clone());
    let stage = tried.window.debug_bounds("figure").unwrap();
    let go = |tried: &mut Tried, touch_phase, x: f32, y: f32| {
        tried.window.simulate_event(ScrollWheelEvent {
            position: stage.center(),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            touch_phase,
            ..Default::default()
        });
        tried.window.run_until_parked();
        let (yaw, pitch) = tried
            .window
            .update(|_, cx| (figure.read(cx).yaw(), figure.read(cx).pitch()));
        (
            yaw,
            tried.window.debug_bounds("figure").unwrap().top(),
            pitch,
        )
    };
    let still = go(&mut tried, TouchPhase::Started, 0., 0.);
    let turned = go(&mut tried, TouchPhase::Moved, 30., 5.);
    assert!(turned.0 > still.0);
    // Once it turns it, it does so whichever way it goes.
    let on = go(&mut tried, TouchPhase::Moved, 2., -40.);
    assert!(on.0 > turned.0);
    assert_eq!(on.1, still.1, "the page went with it");
    let done = go(&mut tried, TouchPhase::Ended, 0., 0.);

    go(&mut tried, TouchPhase::Started, 0., 0.);
    let up = go(&mut tried, TouchPhase::Moved, 0., -20.);
    assert!(up.2 < done.2);
    assert_eq!((up.0, up.1), (done.0, still.1));
    let down = go(&mut tried, TouchPhase::Moved, 10., 40.);
    assert!(down.0 > up.0 && down.2 > up.2);
    assert_eq!(down.1, still.1);
    let released = go(&mut tried, TouchPhase::Ended, 0., 0.);
    let scrolled = go(&mut tried, TouchPhase::Moved, 0., -40.);
    assert!(scrolled.1 < still.1, "the touchpad didn't scroll");
    assert_eq!((scrolled.0, scrolled.2), (released.0, released.2));
}

#[skaera::test]
fn a_game_that_fails_says_why(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    tried.choose("Launch");
    assert!(tried.has(|launcher| launcher.plays(&id)));
    let launcher = tried.launcher.clone();
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| launcher.show_launcher(window, cx));
    });
    tried.window.run_until_parked();
    // Closing the window asks first, with a game open.
    let close = tried.window.debug_bounds("close-window").unwrap().center();
    tried.window.simulate_click(close, Default::default());
    tried.window.run_until_parked();
    assert_eq!(
        tried.has(|launcher| launcher.open.clone()),
        Some(Open::Leave)
    );
    tried.ended(Err("No internet".into()));
    assert!(tried.has(|launcher| launcher.game.is_none() && launcher.open.is_none()));
}

#[skaera::test]
fn a_game_opens_one_link_for_each_click(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    tried.says(game_picture());
    tried.links("https://early.ca");
    assert_eq!(tried.window.opened_url(), None);
    let click = |launcher: &Launcher| launcher.game.as_ref().unwrap().click();
    tried.has(click);
    tried.links("https://a.ca");
    tried.links("https://more.ca");
    assert_eq!(tried.window.opened_url().as_deref(), Some("https://a.ca"));
    // Not while the game holds the pointer: that's a blow, not a link.
    tried.says(Event::Pointer {
        hidden: true,
        locked: true,
    });
    tried.has(click);
    tried.links("https://b.ca");
    assert_eq!(tried.window.opened_url().as_deref(), Some("https://a.ca"));
}

#[skaera::test]
fn a_game_that_shows_nothing_is_looked_into(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    for (comes, looked) in [(false, true), (true, false)] {
        tried.choose("Launch");
        if comes {
            tried.says(game_picture());
        }
        std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
        tried.ended(Ok(true));
        let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
        assert_eq!(asked.any(|ask| matches!(ask, Ask::Crash(..))), looked);
    }
    // Not when it's known why.
    tried.choose("Launch");
    tried.hear(News::SignedOut);
    tried.ended(Ok(true));
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    assert!(!asked.any(|ask| matches!(ask, Ask::Crash(..))));
}

#[skaera::test]
fn tab_shortcuts_move_focus_to_the_selected_tab(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.make();
    for (key, label) in [
        ("ctrl-3", "Skins"),
        ("ctrl-1", "Play"),
        ("ctrl-2", "Screenshots"),
    ] {
        tried.press(key);
        assert_eq!(tried.focused(), label);
        assert_eq!(tried.window.a11y_focused().unwrap().role(), Role::Tab);
    }
}

#[skaera::test]
fn the_tabs_show_their_pages(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.press("ctrl-2");
    assert!(tried.has(|launcher| launcher.tab == Tab::Screenshots));
    let id = {
        tried.press("ctrl-1");
        tried.make()
    };
    let [first, second] = ["a", "b"].map(|name| Screenshot {
        path: format!("/none/{name}.png").into(),
        small: format!("/none/{name}.jpg").into(),
        of: id.clone(),
        taken: std::time::SystemTime::now(),
        world: None,
        inode: 0,
        dimensions: None,
    });
    tried.press("ctrl-2");
    tried.hear(News::Screenshots(vec![first, second.clone()]));
    // From the tabs, the keyboard reaches the pictures.
    let focus = tried.has(|launcher| launcher.shots_focus.clone());
    for _ in 0..10 {
        tried.window.update(|window, _| window.focus_next());
        tried.window.run_until_parked();
        if tried.window.update(|window, _| focus.is_focused(window)) {
            break;
        }
    }
    tried.press("right");
    tried.press("enter");
    assert_eq!(
        tried.has(|launcher| launcher.open.clone()),
        Some(Open::Screenshot(second.path))
    );
}

#[skaera::test]
fn a_block_is_picked_from_the_keyboard(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    let launcher = tried.launcher.clone();
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.show_dialog(Open::Edit(id), window, cx);
        });
    });
    tried.window.run_until_parked();
    let focus = tried.has(|launcher| launcher.blocks_focus.clone());
    tried.window.update(|window, _| focus.focus(window));
    tried.window.run_until_parked();
    let before = tried.has(|launcher| launcher.block);
    tried.press("right");
    assert_ne!(tried.has(|launcher| launcher.block), before);
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.open.is_none()));
}

#[skaera::test]
fn downloads_stop_and_go_on(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.choose("Downloads");
    tried.choose("Stop");
    let progress = tried.has(|launcher| launcher.getting[&id].clone());
    assert!(progress.check().is_err());
    tried.hear(News::Ready(id.clone(), Err(None)));
    assert_eq!(
        tried.has(|launcher| launcher.stopped[&id].clone()),
        "You stopped it"
    );
    tried.choose("Try again");
    assert!(tried.has(|launcher| launcher.getting.contains_key(&id)));
    tried.hear(News::Ready(id, Ok(())));
    assert!(tried.has(|launcher| launcher.stopped.is_empty() && !launcher.is_busy()));
}

#[skaera::test]
fn settings_are_kept(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.press("ctrl-,");
    assert!(tried.has(|launcher| launcher.open == Some(Open::Settings)));
    tried.choose("Play in full screen");
    assert!(tried.settings().full);
    tried.choose("Storage");
    let all = std::iter::from_fn(|| tried.asked.try_recv().ok());
    assert!(
        all.into_iter()
            .any(|ask| matches!(ask, Ask::Storage(_, false)))
    );
    let found = Storage {
        unused: 640_000_000,
        ..Storage::default()
    };
    tried.hear(News::Storage(found, 84_000_000_000));
    tried.choose("Clear");
    let all = std::iter::from_fn(|| tried.asked.try_recv().ok());
    assert!(
        all.into_iter()
            .any(|ask| matches!(ask, Ask::Storage(_, true)))
    );
}

#[skaera::test]
fn a_crash_is_explained_and_mended(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let play = |tried: &mut Tried| {
        let (launcher, id) = (tried.launcher.clone(), id.clone());
        tried.window.update(|window, cx| {
            launcher.update(cx, |launcher, cx| launcher.play(&id, window, cx));
        });
        tried.ended(Ok(false));
    };
    let asked = |tried: &Tried| -> Vec<Ask> {
        std::iter::from_fn(|| tried.asked.try_recv().ok()).collect()
    };
    play(&mut tried);
    assert!(
        asked(&tried)
            .iter()
            .any(|ask| matches!(ask, Ask::Crash(..)))
    );
    let crash = |cause| Crash {
        cause,
        report: "What it said".into(),
    };
    let cause = Cause::Mod("clouds.jar".into(), "Soft Clouds".into());
    tried.hear(News::Crash(id.clone(), crash(cause)));
    assert!(tried.has(|launcher| launcher.open == Some(Open::Crashed)));
    tried.choose("Details");
    assert!(tried.has(|launcher| launcher.open == Some(Open::Report)));
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.open == Some(Open::Crashed)));
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.open.is_none()));

    play(&mut tried);
    asked(&tried);
    tried.hear(News::Crash(id.clone(), crash(Cause::Memory)));
    tried.choose("Give it 6 GB and play");
    assert_eq!(tried.has(|launcher| launcher.all[0].memory), 6);
    assert!(tried.has(|launcher| launcher.game.is_some()));
}

/// While mods are downloaded for one, nothing else is done to its files, and
/// what's changed about it meanwhile stays.
#[skaera::test]
fn one_thing_is_done_to_an_installation_at_a_time(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    let before = tried.has(|launcher| launcher.all[0].clone());
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.begin(&before, "Updating mods".into(), Task::Update, cx);
            launcher.play(&id, window, cx);
            launcher.delete(&id, window);
            launcher.change(&id, cx, |one| one.name = "Another name".into());
        });
    });
    assert!(tried.has(|launcher| launcher.game.is_none() && launcher.all.len() == 1));
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    let now = Installation {
        version: "26.4".into(),
        ..before
    };
    let number = tried.has(|launcher| launcher.last_job);
    tried.hear(News::Tasked(number, Ok(Outcome::Done(now))));
    let kept = std::iter::from_fn(|| tried.asked.try_recv().ok()).find_map(|ask| match ask {
        Ask::Keep(path, bytes) if path.ends_with("installation.json") => Some(bytes),
        _ => None,
    });
    let kept: Installation = serde_json::from_slice(&kept.unwrap()).unwrap();
    assert_eq!((&*kept.name, &*kept.version), ("Another name", "26.4"));
}

/// A dialog that shows itself never takes the place of one that's used.
#[skaera::test]
fn a_dialog_waits_for_the_one_thats_open(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| launcher.play(&id, window, cx));
    });
    tried.ended(Ok(false));
    tried.press("ctrl-,");
    let (cause, report) = (Cause::Memory, String::new());
    tried.hear(News::Crash(id, Crash { cause, report }));
    assert!(tried.has(|launcher| launcher.open == Some(Open::Settings)));
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.open == Some(Open::Crashed)));
}

#[skaera::test]
fn a_game_holds_the_pointer_to_look_around(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    tried.window.update(|window, cx| {
        window.activate_window();
        launcher.update(cx, |launcher, cx| launcher.play(&id, window, cx));
    });
    tried.window.run_until_parked();
    let looks = |locked| Event::Pointer {
        hidden: locked,
        locked,
    };
    // Not before there's anything to look at.
    tried.says(looks(true));
    assert!(!tried.window.pointer_lock().0);
    tried.says(game_picture());
    assert!(tried.window.pointer_lock().0 && tried.window.keeps_screen_on());
    tried.says(looks(false));
    assert!(!tried.window.pointer_lock().0);
    tried.says(looks(true));
    assert!(tried.window.pointer_lock().0);
    tried.ended(Ok(true));
    assert!(!tried.window.pointer_lock().0 && !tried.window.keeps_screen_on());
}

/// A picture of the game's.
fn game_picture() -> Event {
    let fd: std::os::fd::OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    let buffer = Buffer {
        fd: Arc::new(fd),
        key: 1,
        width: 8,
        height: 8,
        stride: 32,
        offset: 0,
        modifier: 0,
    };
    Event::Picture(Picture {
        number: 1,
        buffer,
        presentation: std::sync::Weak::<()>::new(),
    })
}

/// The page under a game isn't drawn again with every picture of the game's,
/// and it's there again once that's over.
#[skaera::test]
fn whats_under_a_game_isnt_drawn(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    assert!(tried.window.debug_bounds("block").is_some());
    tried.choose("Launch");
    assert!(tried.window.debug_bounds("block").is_some());
    tried.says(game_picture());
    assert!(tried.has(|launcher| launcher.game.as_ref().unwrap().covers_all()));
    assert!(tried.window.debug_bounds("block").is_none());
    tried.ended(Ok(true));
    assert!(tried.window.debug_bounds("block").is_some());
}

/// What a game that's over still had to say isn't the next one's.
#[skaera::test]
fn late_news_isnt_the_next_games(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    let before = Arc::new(Progress::default());
    tried.hear(News::Game(before.clone(), game_picture()));
    tried.hear(News::Wants(before.clone(), Sense::Camera));
    assert!(tried.has(|launcher| launcher.waiting.is_empty() && launcher.all[0].played.is_none()));
    assert!(tried.has(|launcher| launcher.open.is_none()));
    tried.says(game_picture());
    assert!(tried.has(|launcher| launcher.all[0].played.is_some()));
}

#[skaera::test]
fn cancel_leaves_the_game_open(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    tried.says(game_picture());
    let launcher = tried.launcher.clone();
    tried
        .window
        .update(|_, cx| launcher.update(cx, |launcher, cx| launcher.quit(cx)));
    assert!(tried.has(|launcher| launcher.open == Some(Open::Leave)));
    tried.choose("Cancel");
    assert!(tried.has(|launcher| launcher.open.is_none() && launcher.game.is_some()));
}

/// There's no game behind the launcher: leaving it closes it, and it stays
/// till it has.
#[skaera::test]
fn a_game_closes_as_its_left(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    tried.says(game_picture());
    let launcher = tried.launcher.clone();
    tried
        .window
        .update(|window, cx| launcher.update(cx, |launcher, cx| launcher.exit(window, cx)));
    assert!(tried.has(|launcher| {
        let game = launcher.game.as_ref().unwrap();
        launcher.is_closing() && game.is_shown()
    }));
    tried.ended(Ok(true));
    assert!(tried.has(|launcher| launcher.game.is_none() && launcher.open.is_none()));
}

/// One that's cancelled takes a moment to stop. What's pressed by then opens
/// next, with nothing asked.
#[skaera::test]
fn another_opens_once_the_cancelled_one_has_stopped(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    tried.choose("Cancel");
    tried.choose("Launch");
    assert!(tried.has(|launcher| {
        launcher.open.is_none() && !launcher.game.as_ref().unwrap().is_shown()
    }));
    tried.ended(Ok(false));
    assert!(tried.has(|launcher| {
        launcher
            .game
            .as_ref()
            .is_some_and(super::game::Game::is_shown)
    }));
}

/// The world's own time is read only once it's backed up, and until then its
/// installation is newer: the game would go back into another picture.
#[skaera::test]
fn what_was_played_stays_at_the_top_as_it_closes(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let change = Change::NewWorld("Pond".into(), Mode::Survival);
    crate::holds::change(&tried.store, &one, change, 5).unwrap();
    let mut holds = crate::holds::look(&tried.store, &one);
    holds.opens = true;
    // Last played long ago.
    holds.worlds[0].world.played = 1;
    let place = Place::World(holds.worlds[0].world.folder.clone());
    tried.hear(News::Holds([(id.clone(), holds)].into()));
    let top = |tried: &mut Tried| {
        tried.has(|launcher| {
            let top = launcher.last_played(&launcher.spots(), &launcher.all[0]);
            top.map(|(id, place)| (id.clone(), place.clone()))
        })
    };
    assert_eq!(top(&mut tried), None);
    let launcher = tried.launcher.clone();
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.play_at(&id, place.clone(), window, cx);
        });
    });
    tried.window.run_until_parked();
    // The world's picture is behind the bar meanwhile, over all there is.
    let behind = tried.window.debug_bounds("starting-picture").unwrap();
    assert_eq!(behind.size, size(px(1100.), px(800.)));
    tried.says(game_picture());
    let played = Some((id, place));
    assert_eq!(top(&mut tried), played);
    tried.ended(Ok(true));
    assert!(tried.has(|launcher| launcher.game.is_none()));
    assert_eq!(top(&mut tried), played);
}

#[skaera::test]
fn a_cancelled_game_goes_back_into_what_it_came_out_of(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    tried.choose("Launch");
    // Out of the large picture, and the page stays as it was behind it.
    assert!(tried.has(|launcher| {
        let game = launcher.game.as_ref().unwrap();
        game.is_shown() && launcher.room().is_some() && launcher.open_game().is_none()
    }));
    let origin = |launcher: &Launcher| launcher.origin(&id, &Place::Title, false).is_some();
    assert!(tried.has(origin));
    tried.window.update(|_, cx| cx.set_animations_enabled(true));
    tried.choose("Cancel");
    tried.ended(Ok(true));
    // Closed at once, and seen a while longer.
    assert!(tried.has(|launcher| launcher.game.is_none() && launcher.gone.is_some()));
    tried
        .window
        .update(|_, cx| cx.set_animations_enabled(false));
    // Another begins afresh.
    tried.choose("Launch");
    assert!(tried.has(|launcher| launcher.game.is_some() && launcher.gone.is_none()));
}

/// The bar gets to its end before the game takes over.
#[skaera::test]
fn the_bar_ends_before_the_game_shows(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    tried.window.update(|_, cx| cx.set_animations_enabled(true));
    tried.says(game_picture());
    let waits = |launcher: &Launcher| launcher.game.as_ref().unwrap().waits();
    assert!(tried.has(waits));
    tried.window.update(|window, cx| {
        cx.set_animations_enabled(false);
        window.refresh();
    });
    tried.window.run_until_parked();
    assert!(!tried.has(waits));
}

/// A small one is in before its bar has moved: that goes to its end, and stays
/// till the mods have been read again.
#[skaera::test]
fn a_mods_bar_ends_before_it_says_added(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let launcher = tried.launcher.clone();
    let task = Task::Add {
        project: "menu".into(),
        sort: frogspawn_core::modrinth::Sort::Mod,
        release_id: None,
        anyway: false,
    };
    let number = tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.begin(&one, "Mod Menu".into(), task, cx);
            launcher.last_job
        })
    });
    tried.hear(News::Tasked(number, Ok(crate::finds::Outcome::Done(one))));
    let settle = |tried: &mut Tried| {
        tried.window.update(|_, cx| {
            launcher.update(cx, |launcher, cx| {
                launcher.settle(cx);
                launcher.arrived.len()
            })
        })
    };
    assert_eq!(settle(&mut tried), 1);
    let mut holds = crate::holds::Holds::default();
    holds.mods.push(frogspawn_core::mods::Added {
        sort: frogspawn_core::modrinth::Sort::Mod,
        file: "menu.jar".into(),
        name: "Mod Menu".into(),
        on: true,
        sha1: String::new(),
        size: 1,
        from: Some(frogspawn_core::mods::From {
            project: "menu".into(),
            version: String::new(),
            number: String::new(),
            kind: String::new(),
            published: String::new(),
            games: Vec::new(),
            loaders: Vec::new(),
            needs: Vec::new(),
            clashes: Vec::new(),
            icon: None,
        }),
        helper: false,
        packed: false,
    });
    tried.hear(News::Holds([(id, holds)].into()));
    assert_eq!(settle(&mut tried), 0);
}

#[skaera::test]
fn a_copy_is_made_and_changed_instead(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    let (launcher, of) = (tried.launcher.clone(), id.clone());
    tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, _| {
            launcher.pages = vec![Page::Installation(of.clone())];
            launcher.copy(&of, Some(("Changing version".into(), Task::GoBack)));
            // Not twice, and not played halfway.
            assert!(!launcher.free(&of));
        });
    });
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    let copy = asked.find_map(|ask| match ask {
        Ask::Change(one, Change::Copy(name, block), _) => Some((one, name, block)),
        _ => None,
    });
    let (one, name, block) = copy.unwrap();
    assert_eq!(name, "My Minecraft copy");
    let made = installation::copy(&tried.store, &one, &name, block).unwrap();
    tried.hear(News::Changed(id.clone(), Ok(Done::Made(made.clone()))));
    let changed = std::iter::from_fn(|| tried.asked.try_recv().ok())
        .any(|ask| matches!(ask, Ask::Task(_, one, Task::GoBack, ..) if one.id == made.id));
    assert!(changed);
    assert_eq!(tried.has(|launcher| launcher.all.len()), 2);
    let shown = Some(Page::Installation(made.id.clone()));
    assert_eq!(tried.has(|launcher| launcher.pages.last().cloned()), shown);
    assert!(tried.has(|launcher| launcher.free(&id)));
}

#[skaera::test]
fn what_a_friend_sent_is_opened(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let sent = |here| Sent {
        file: "/tmp/farm.mrpack".into(),
        name: "Moss’s farm".into(),
        here,
    };
    let same = Some((id.clone(), Differs::default()));
    tried.hear(News::Sent(Ok(sent(same))));
    assert!(tried.has(|launcher| launcher.open.is_none() && launcher.jobs.is_empty()));

    let differs = Differs {
        adds: vec!["Soft Clouds".into()],
        ..Differs::default()
    };
    tried.hear(News::Sent(Ok(sent(Some((id.clone(), differs))))));
    tried.press("enter");
    assert!(tried.has(|launcher| launcher.open.is_none()));
    let friend = |job: &mods::Job| matches!(job.task, Some(Task::Friend(_)));
    assert!(tried.has(|launcher| launcher.jobs.iter().any(friend)));

    // One that's new, stopped partway: the rest of it, not another.
    tried.hear(News::Sent(Ok(sent(None))));
    let number = tried.has(|launcher| launcher.jobs.last().unwrap().number);
    let mut one = installation::create(&tried.store, "Moss’s farm", "lake", "26.4.1").unwrap();
    one.coming = Some(Coming::File);
    tried.hear(News::Made(number, one.clone()));
    tried.hear(News::Tasked(number, Err(None)));
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    let (launcher, of) = (tried.launcher.clone(), one.id.clone());
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| launcher.play(&of, window, cx));
    });
    let rest = std::iter::from_fn(|| tried.asked.try_recv().ok())
        .any(|ask| matches!(ask, Ask::Pack(_, Wanted::Rest(rest), _) if rest.id == one.id));
    assert!(rest && tried.has(|launcher| launcher.game.is_none()));
}

#[skaera::test]
fn a_new_server_comes_first(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    tried.choose("Add server");
    tried.window.simulate_input("pond.example.com");
    tried.press("enter");
    let one = tried.has(|launcher| launcher.all[0].clone());
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    let Some(change) = asked.find_map(|ask| match ask {
        Ask::Change(_, change @ Change::AddServer(_), _) => Some(change),
        _ => None,
    }) else {
        panic!("no server is added");
    };
    crate::holds::change(&tried.store, &one, change, 5).unwrap();
    let holds = crate::holds::look(&tried.store, &one);
    tried.hear(News::Holds([(id.clone(), holds)].into()));
    let first = tried.has(|launcher| {
        let (of, spot) = launcher.spots().remove(0);
        (spot.page(&of), spot.played(&of))
    });
    let page = Page::Server(id, "pond.example.com".into());
    assert_eq!(first, (page, "not played yet".to_owned()));
}

/// However many are found, only those near what's seen are made.
#[skaera::test]
fn many_found_mods_are_drawn_in_part(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    launcher.update_in(tried.window, |launcher, window, cx| {
        launcher.browse(Some(id), frogspawn_core::modrinth::Sort::Mod, window, cx);
        cx.notify();
    });
    let search = std::iter::from_fn(|| tried.asked.try_recv().ok()).find_map(|ask| match ask {
        Ask::Search(search) => Some(search),
        _ => None,
    });
    let hit = |at: usize| {
        let hit = format!(
            r#"{{"project_id": "{at}", "title": "Mod {at}", "description": "", "author": ""}}"#
        );
        serde_json::from_str(&hit).unwrap()
    };
    let found = Found {
        hits: (0..600).map(hit).collect(),
        total: 600,
    };
    let others = Vec::new();
    let results = Results { found, others };
    tried.hear(News::Found(search.unwrap(), Ok(results)));
    let made = |tried: &mut Tried| {
        let tree = tried.window.a11y_tree();
        let names = tree.iter().filter_map(|node| node.label());
        let mods = names.filter_map(|name| name.strip_prefix("Mod ")?.parse().ok());
        let mut mods: Vec<usize> = mods.collect();
        mods.sort_unstable();
        (mods.len(), mods[0], mods[mods.len() - 1])
    };
    let (count, first, _) = made(&mut tried);
    assert!(count < 80 && first == 0, "{count} from {first}");
    let scroll = tried.has(|launcher| launcher.browse_scroll.0.clone());
    scroll.set_offset(point(px(0.), -scroll.max_offset().height));
    for _ in 0..3 {
        tried.window.update(|window, _| window.refresh());
        tried.window.run_until_parked();
    }
    let (count, _, last) = made(&mut tried);
    assert!(count < 80 && last == 599, "{count} to {last}");
}

/// A world that was played is drawn anew: how it was is seen till that can be.
#[skaera::test]
fn a_world_looks_as_it_did_till_its_drawn_anew(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let world = Change::NewWorld("World".into(), Mode::Survival);
    crate::holds::change(&tried.store, &one, world, 5).unwrap();
    let mut holds = crate::holds::look(&tried.store, &one);
    let drawn = |name: &str| {
        let [wide, card] = ["wide", "card"].map(|size| format!("/{name}-{size}.png").into());
        Some(crate::holds::Drawn { wide, card })
    };
    let mut hear = |name: &str| {
        holds.worlds[0].drawn = drawn(name);
        tried.hear(News::Holds([(id.clone(), holds.clone())].into()));
        tried.has(|launcher| launcher.holds[&id].worlds[0].before.clone())
    };
    assert_eq!(hear("first"), None);
    assert_eq!(hear("second"), drawn("first"));
    // It may still be on its way as the world's looked at again.
    assert_eq!(hear("second"), drawn("first"));
    assert_eq!(hear("third"), drawn("second"));
}

/// However many worlds there are, only those near what's seen are made.
#[skaera::test]
fn many_worlds_are_drawn_in_part(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let world = Change::NewWorld("World".into(), Mode::Survival);
    crate::holds::change(&tried.store, &one, world, 5).unwrap();
    let mut holds = crate::holds::look(&tried.store, &one);
    let first = holds.worlds.remove(0);
    holds.worlds = (0..300)
        .map(|at| {
            let mut held = first.clone();
            held.world.folder = format!("world-{at}");
            held.world.name = format!("World {at}");
            held
        })
        .collect();
    tried.hear(News::Holds([(id.clone(), holds)].into()));
    let launcher = tried.launcher.clone();
    launcher.update_in(tried.window, |launcher, window, cx| {
        launcher.go(Page::Installation(id), window, cx);
        launcher.pane = Pane::Holds;
        cx.notify();
    });
    tried.window.run_until_parked();
    let made = |tried: &mut Tried| {
        let tree = tried.window.a11y_tree();
        let names = tree.iter().filter_map(|node| node.label());
        let worlds = names.filter_map(|name| name.strip_prefix("World ")?.parse().ok());
        let worlds: std::collections::BTreeSet<usize> = worlds.collect();
        (worlds.len(), worlds.last().copied())
    };
    let (count, last) = made(&mut tried);
    assert!(count > 4 && count < 60, "{count} to {last:?}");
    let scroll = tried.has(|launcher| launcher.page_scroll.0.clone());
    for _ in 0..3 {
        scroll.set_offset(point(px(0.), -scroll.max_offset().height));
        tried.window.update(|window, _| window.refresh());
        tried.window.run_until_parked();
    }
    let (count, last) = made(&mut tried);
    assert!(count < 60 && last == Some(299), "{count} to {last:?}");
}

/// What came in a friend's file, which is no pack of Modrinth's.
#[skaera::test]
fn mods_from_a_friend_are_listed(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = Added {
        sort: Sort::Mod,
        file: "clouds.jar".into(),
        name: "Soft Clouds".into(),
        on: true,
        sha1: String::new(),
        size: 1,
        from: None,
        helper: false,
        packed: true,
    };
    let holds = Holds {
        mods: vec![one],
        ..Holds::default()
    };
    tried.hear(News::Holds(AllHolds::from([(id.clone(), holds)])));
    let launcher = tried.launcher.clone();
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.go(Page::Installation(id), window, cx);
            cx.notify();
        });
    });
    tried.window.run_until_parked();
    tried.choose("Remove Soft Clouds");
}

#[skaera::test]
fn the_microphone_and_the_camera_are_asked_for(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    while tried.asked.try_recv().is_ok() {}
    tried
        .launcher
        .update_in(tried.window, |launcher, window, cx| {
            launcher.play(&id, window, cx);
        });
    let may = std::iter::from_fn(|| tried.asked.try_recv().ok()).find_map(|asked| match asked {
        Ask::Play { may, .. } => Some(may),
        _ => None,
    });
    let may = may.expect("it wasn’t played");
    tried.wants(Sense::Microphone);
    // Keys meant for the game don't let it.
    tried.press("enter");
    assert!(tried.has(|launcher| launcher.open.is_none() && !launcher.all[0].hears));
    tried.wants(Sense::Microphone);
    // It's asked again once they've said they'll stay.
    tried.launcher.update(tried.window, |launcher, cx| {
        assert!(!launcher.may_close(cx));
        assert!(matches!(launcher.open, Some(Open::Leave)));
        launcher.close_dialog();
        cx.notify();
    });
    tried.window.run_until_parked();
    tried.choose("Allow");
    assert!(may.have(Sense::Microphone) && !may.have(Sense::Camera));
    assert!(tried.has(|launcher| launcher.all[0].hears && !launcher.all[0].sees));
    tried.wants(Sense::Camera);
    tried.choose("Allow");
    assert!(may.have(Sense::Camera) && tried.has(|launcher| launcher.all[0].sees));
}

#[skaera::test]
fn escape_closes_a_form_with_nothing_to_type(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    for form in [Open::Version(id.clone()), Open::Loader(id)] {
        let (launcher, shown) = (tried.launcher.clone(), form.clone());
        tried.window.update(|window, cx| {
            launcher.update(cx, |launcher, cx| {
                launcher.show_dialog(shown, window, cx);
                cx.notify();
            });
        });
        tried.window.run_until_parked();
        assert_eq!(tried.has(|launcher| launcher.open.clone()), Some(form));
        tried.press("escape");
        assert_eq!(tried.has(|launcher| launcher.open.clone()), None);
    }
}

/// Five installations, one with four worlds and two accounts.
fn filled(cx: &mut TestAppContext) -> (Tried<'_>, String) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    for name in ["Pond", "Hill", "Cave", "Lake"] {
        let new = Change::NewWorld(name.into(), Mode::Survival);
        crate::holds::change(&tried.store, &one, new, 5).unwrap();
    }
    for name in ["Building", "Redstone", "Classic", "Friends"] {
        installation::create(&tried.store, name, "tnt", "1.20.1").unwrap();
    }
    tried.settings();
    let all = installation::list(&tried.store).unwrap();
    let held = all.iter().map(|one| {
        let mut holds = crate::holds::look(&tried.store, one);
        holds.opens = true;
        (one.id.clone(), holds)
    });
    let held = held.collect();
    let launcher = tried.launcher.clone();
    tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, _| {
            launcher.all = all;
            launcher.settings.accounts.push(player());
        });
    });
    tried.hear(News::Holds(held));
    (tried, id)
}

/// The control the keyboard is on: its name, and where it is across, as the
/// page may have scrolled.
fn here(tried: &mut Tried) -> Option<(String, i32, i32)> {
    let node = tried.window.a11y_focused()?;
    let at = node.bounds()?;
    let name = node.label().unwrap_or_default().to_owned();
    Some((name, at.x0 as i32, at.x1 as i32))
}

#[skaera::test]
fn the_arrows_reach_everything(cx: &mut TestAppContext) {
    let (mut tried, id) = filled(cx);
    let world = vec![Page::World(id.clone(), "Hill".into())];
    let of = vec![Page::Installation(id)];
    let views = [
        (Tab::Play, vec![], Pane::Mods),
        (Tab::Skins, vec![], Pane::Mods),
        (Tab::Play, world, Pane::Mods),
        (Tab::Play, of.clone(), Pane::Mods),
        (Tab::Play, of.clone(), Pane::Looks),
        (Tab::Play, of.clone(), Pane::Holds),
        (Tab::Play, of, Pane::Settings),
    ];
    for wide in [1100., 400.] {
        tried.window.simulate_resize(size(px(wide), px(760.)));
        for (tab, pages, pane) in &views {
            let go = |tried: &mut Tried, keys: &[&str]| {
                let launcher = tried.launcher.clone();
                tried.window.update(|window, cx| {
                    launcher.update(cx, |launcher, cx| {
                        launcher.show_tab(*tab, cx);
                        launcher.pages = pages.clone();
                        launcher.pane = *pane;
                        launcher.home_scroll.to_top();
                        launcher.page_scroll.to_top();
                        launcher.spot_scroll.to_top();
                        window.focus(&launcher.surface);
                        cx.notify();
                    });
                });
                tried.window.run_until_parked();
                for key in keys {
                    tried.press(key);
                }
                here(tried)
            };
            go(&mut tried, &[]);
            let mut every = Vec::new();
            loop {
                tried.window.update(|window, _| window.focus_next());
                tried.window.run_until_parked();
                let Some(at) = here(&mut tried) else { continue };
                if every.contains(&at) {
                    break;
                }
                every.push(at);
            }
            assert!(every.len() > 4, "{every:?}");
            // On from each by every arrow, the shortest way there first.
            let mut found = Vec::new();
            let mut ways = std::collections::VecDeque::from([Vec::new()]);
            while let Some(way) = ways.pop_front() {
                for key in ["down", "up", "left", "right"] {
                    let mut way: Vec<&str> = way.clone();
                    way.push(key);
                    let Some(at) = go(&mut tried, &way) else {
                        continue;
                    };
                    if !found.contains(&at) {
                        found.push(at);
                        ways.push_back(way);
                    }
                }
            }
            for one in every {
                assert!(
                    found.contains(&one),
                    "{one:?} in {pages:?} {pane:?} at {wide} {tab:?} {found:?}"
                );
            }
        }
    }
}

/// Back on a page, the keyboard is on what it was on, and a page opens with it
/// on what the page is for.
#[skaera::test]
fn the_keyboard_is_where_it_was(cx: &mut TestAppContext) {
    let (mut tried, _) = filled(cx);
    tried.choose("Building");
    assert_eq!(tried.focused(), "Launch");
    tried.press("escape");
    assert_eq!(tried.focused(), "Building");
    tried.press("down");
    assert_eq!(tried.focused(), "Launch", "the button on it");
    // The same for one that's pressed.
    let card = tried.window.debug_bounds("hero-spot").unwrap();
    let modifiers = Modifiers::default();
    let middle = card.origin + point(px(60.), px(60.));
    tried.window.simulate_click(middle, modifiers);
    tried.window.run_until_parked();
    assert_eq!(tried.has(|launcher| launcher.pages.len()), 1);
    let name = tried.has(|launcher| match &launcher.pages[0] {
        Page::World(_, name) => name.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(tried.focused(), "Play");
    tried.press("escape");
    assert_eq!(tried.focused(), name);
}

/// A page is as it was when it's seen again under the one that goes, and
/// closes the way it opened.
#[skaera::test]
fn a_page_is_the_same_from_wherever_its_seen(cx: &mut TestAppContext) {
    let (mut tried, id) = filled(cx);
    cx_animates(&mut tried);
    let world = Page::World(id.clone(), "Hill".into());
    let of = Page::Installation(id);
    let go = |tried: &mut Tried, page: &Page| {
        let (launcher, page) = (tried.launcher.clone(), page.clone());
        tried.window.update(|window, cx| {
            launcher.update(cx, |launcher, cx| {
                launcher.go(page, window, cx);
                cx.notify();
            });
        });
        tried.window.run_until_parked();
    };
    let row = |tried: &mut Tried| tried.window.debug_bounds("spot-installation").is_some();
    go(&mut tried, &world);
    assert!(row(&mut tried));
    go(&mut tried, &of);
    assert!(row(&mut tried), "as it's left");
    let launcher = tried.launcher.clone();
    tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.pane = Pane::Holds;
            cx.notify();
        });
    });
    tried.window.run_until_parked();
    // From there, over its installation.
    go(&mut tried, &world);
    let left = |launcher: &Launcher| launcher.left.as_ref().map(|left| (left.at, left.under));
    assert_eq!(tried.has(left), Some((2, true)));
    tried.press("escape");
    assert_eq!(tried.has(left), Some((3, false)));
    // Not back into the picture it has there: it isn't what goes.
    tried.press("escape");
    assert_eq!(tried.has(left), Some((2, false)));
    assert!(row(&mut tried));
}

fn cx_animates(tried: &mut Tried) {
    tried.window.update(|_, cx| cx.set_animations_enabled(true));
}

/// What there is to say over an installation's mods opens and closes, and
/// what's under it doesn't jump.
#[skaera::test]
fn what_is_said_of_mods_opens_and_closes(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    let before =
        r#"{"why":"Changed from 1.0 to 1.1","at":1,"version":"1.0","loader":null,"all":[]}"#;
    let hear = |tried: &mut Tried, said: bool| {
        let holds = Holds {
            before: said.then(|| serde_json::from_str(before).unwrap()),
            ..Holds::default()
        };
        tried.hear(News::Holds([(id.clone(), holds)].into()));
    };
    hear(&mut tried, false);
    let (launcher, page) = (tried.launcher.clone(), Page::Installation(id.clone()));
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.go(page, window, cx);
            launcher.pane = Pane::Mods;
            cx.notify();
        });
    });
    tried.window.run_until_parked();
    let top = |tried: &mut Tried| f32::from(tried.window.debug_bounds("under-news").unwrap().top());
    let without = top(&mut tried);
    cx_animates(&mut tried);
    motion::freeze_clock(Some(motion::now()));
    let settles = |tried: &mut Tried| {
        let mut seen = Vec::new();
        for _ in 0..90 {
            motion::advance(Duration::from_millis(16));
            tried.window.update(|window, cx| window.run_next_frame(cx));
            tried.window.run_until_parked();
            seen.push(top(tried));
        }
        seen
    };
    hear(&mut tried, true);
    assert!(top(&mut tried) < without + 10., "it opens");
    let with = *settles(&mut tried).last().unwrap();
    assert!(with > without + 30.);
    hear(&mut tried, false);
    assert!(top(&mut tried) > with - 10., "it closes");
    let seen = settles(&mut tried);
    let between = |top: &f32| (without + 2. ..with - 2.).contains(top);
    assert!(seen.iter().any(between), "{seen:?}");
    assert_eq!(seen.last(), Some(&without));
    motion::freeze_clock(None);
}

/// Packs are put in order and one shader is chosen at once, whatever is heard
/// of a choice made before.
#[skaera::test]
fn looks_are_as_they_were_chosen(cx: &mut TestAppContext) {
    use frogspawn_core::modrinth::Sort;
    use frogspawn_core::mods::Added;
    let mut tried = open(cx);
    let id = tried.make();
    let added = |sort, name: &str, on| Added {
        sort,
        file: format!("{name}.zip"),
        name: name.into(),
        on,
        sha1: String::new(),
        size: 1,
        from: None,
        helper: false,
        packed: false,
    };
    let holds = Holds {
        mods: vec![
            added(Sort::Shaders, "Dusk", true),
            added(Sort::Shaders, "Rays", false),
            added(Sort::Textures, "Bright", true),
            added(Sort::Textures, "Smooth", false),
            added(Sort::Textures, "Plain", true),
        ],
        ..Holds::default()
    };
    let heard = |tried: &mut Tried| {
        tried.hear(News::Holds([(id.clone(), holds.clone())].into()));
    };
    heard(&mut tried);
    let launcher = tried.launcher.clone();
    let page = Page::Installation(id.clone());
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.go(page, window, cx);
            launcher.pane = Pane::Looks;
            cx.notify();
        });
    });
    tried.window.run_until_parked();
    let shown = |tried: &mut Tried| {
        tried.has(|launcher| {
            let all = launcher.holds_of(&id).mods.iter();
            let all = all.map(|added| format!("{}{}", added.name, if added.on { "+" } else { "" }));
            all.collect::<Vec<_>>().join(" ")
        })
    };
    assert_eq!(shown(&mut tried), "Dusk+ Rays Bright+ Smooth Plain+");
    tried.press("tab");
    let on = |tried: &mut Tried, name: &str| {
        for _ in 0..60 {
            if here(tried).is_some_and(|(at, ..)| at == name) {
                return;
            }
            tried.window.update(|window, _| window.focus_next());
            tried.window.run_until_parked();
        }
        panic!("{name} can’t be reached");
    };
    on(&mut tried, "Bright");
    tried.press("alt-down");
    tried.press("alt-down");
    assert_eq!(shown(&mut tried), "Dusk+ Rays Smooth Plain+ Bright+");
    on(&mut tried, "Rays");
    tried.press("space");
    assert_eq!(shown(&mut tried), "Dusk Rays+ Smooth Plain+ Bright+");
    on(&mut tried, "No shader");
    tried.press("space");
    let last = "Dusk Rays Smooth Plain+ Bright+";
    assert_eq!(shown(&mut tried), last);
    // All four are still being kept: what's heard of the first is old.
    let kept = || News::Changed(id.clone(), Ok(crate::holds::Done::Chosen(id.clone())));
    for _ in 0..3 {
        tried.hear(kept());
        heard(&mut tried);
        assert_eq!(shown(&mut tried), last);
    }
    tried.hear(kept());
    heard(&mut tried);
    assert_eq!(shown(&mut tried), "Dusk+ Rays Bright+ Smooth Plain+");
}

/// While a game's in front, the keyboard gets nowhere under it, and the game
/// has it once it shows itself.
#[skaera::test]
fn the_keyboard_is_the_games(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    for _ in 0..5 {
        tried.press("tab");
        assert!(["", "Cancel"].contains(&&*tried.focused()));
    }
    tried.press("ctrl-n");
    assert!(tried.has(|launcher| launcher.open.is_none()));
    assert!(tried.offers("Cancel"));
    tried.says(game_picture());
    let launcher = tried.launcher.clone();
    assert!(tried.window.update(|window, cx| {
        let game = launcher.read(cx).game.as_ref().unwrap();
        game.has_keyboard(window)
    }));
}

/// Someone who gives a game longer is asked again.
#[skaera::test]
fn a_game_that_never_closes_can_be_stopped(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    tried.choose("Launch");
    tried.says(game_picture());
    let launcher = tried.launcher.clone();
    tried
        .window
        .update(|window, cx| launcher.update(cx, |launcher, cx| launcher.exit(window, cx)));
    for _ in 0..3 {
        tried
            .window
            .executor()
            .advance_clock(Duration::from_secs(21));
        tried.window.run_until_parked();
        assert!(tried.has(|launcher| launcher.open == Some(Open::Frozen)));
        tried.press("escape");
        assert!(tried.has(|launcher| launcher.open.is_none()));
    }
}

/// Files aren't put back in an installation while it's played.
#[skaera::test]
fn a_world_can_be_copied_or_moved_from_its_page(cx: &mut TestAppContext) {
    let (mut tried, id) = filled(cx);
    let world = tried.has(|l| l.holds_of(&id).worlds[0].world.folder.clone());
    let page = Page::World(id.clone(), world.clone());
    tried
        .launcher
        .update_in(tried.window, |launcher, window, cx| {
            launcher.go(page.clone(), window, cx);
        });
    tried.window.run_until_parked();
    tried.choose("Move to another installation");
    tried.press("escape");
    assert!(tried.has(|l| l.free(&id)));
    for (verb, action) in [("Copy", Transfer::Copy), ("Move", Transfer::Move)] {
        tried.choose(&format!("{verb} to another installation"));
        tried.choose(verb);
        let (from, change, keep) = std::iter::from_fn(|| tried.asked.try_recv().ok())
            .find_map(|ask| match ask {
                Ask::Change(from, change, keep) => Some((from, change, keep)),
                _ => None,
            })
            .unwrap();
        let Change::Transfer(kind, folder, to) = &change else {
            panic!("expected transfer")
        };
        assert_eq!(*kind, action);
        assert_eq!(folder, &world);
        let target = to.id.clone();
        assert_ne!(id, target);
        assert!(tried.has(|l| l.busy(&id) && l.busy(&target)));
        let done = crate::holds::change(&tried.store, &from, change, keep).unwrap();
        tried.hear(News::Changed(id.clone(), Ok(done)));
        assert!(tried.has(|l| l.free(&id) && l.free(&target)));
        if action == Transfer::Copy {
            assert!(tried.has(|l| l.pages.last() == Some(&page)));
        } else {
            assert!(
                tried.has(|l| matches!(l.pages.last(), Some(Page::World(of, _)) if of == &target))
            );
        }
    }
}

#[skaera::test]
fn a_world_stays_as_it_is_while_its_played(cx: &mut TestAppContext) {
    let (mut tried, id) = filled(cx);
    let launcher = tried.launcher.clone();
    let world = tried.has(|launcher| launcher.holds_of(&id).worlds[0].world.folder.clone());
    tried.window.update(|window, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.go(Page::World(id.clone(), world.clone()), window, cx);
            launcher.play(&id, window, cx);
            launcher.show_launcher(window, cx);
        });
    });
    tried.window.run_until_parked();
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    for name in ["Delete this world", "Back up now"] {
        tried.choose(name);
    }
    let changes = std::iter::from_fn(|| tried.asked.try_recv().ok());
    assert_eq!(
        changes.filter(|ask| matches!(ask, Ask::Change(..))).count(),
        0
    );
    let page = Page::World(id, world);
    assert!(tried.has(|launcher| launcher.pages.last() == Some(&page)));
}

#[test]
fn damaged_settings_are_put_aside() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    assert!(Settings::read(&store).accounts.is_empty() && !store.damaged_settings().exists());
    write(&store.settings(), b"{\"accounts\": [").unwrap();
    assert!(Settings::read(&store).accounts.is_empty());
    assert!(store.damaged_settings().exists() && !store.settings().exists());
    // One name that can't be doesn't take the others with it.
    let bad = Account {
        name: "no such name!".into(),
        ..player()
    };
    let kept = Settings {
        accounts: vec![bad, player(), Account::default()],
        me: 1,
        ..Settings::default()
    };
    write(&store.settings(), &kept.written()).unwrap();
    let loaded = Settings::read(&store);
    assert_eq!(loaded.accounts.len(), 2);
    assert_eq!(loaded.account(), Some(&player()));
}

/// Nothing said since takes Undo away, nor does another deletion.
#[skaera::test]
fn undo_stays_as_other_things_are_said(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    for world in ["Lake", "Hill"] {
        let undo = Undo::World(one.clone(), world.into(), "/none".into());
        let gone = Done::Deleted(format!("{world} removed"), undo);
        tried.hear(News::Changed(one.id.clone(), Ok(gone)));
        tried.hear(News::Changed(one.id.clone(), Err("No room".into())));
    }
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    for world in ["Lake", "Hill"] {
        tried.choose("Undo");
        let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
        let back = asked.find_map(|ask| match ask {
            Ask::Change(_, Change::Undo(Undo::World(_, back, _)), _) => Some(back),
            _ => None,
        });
        assert_eq!(back.as_deref(), Some(world));
        // What failed is said next, and then the other deletion.
        let cx = &tried.window.cx;
        cx.executor().advance_clock(Duration::from_secs(7));
        tried.window.run_until_parked();
    }
}

/// What was changed in the window while a pack came, or mods did, is kept.
#[skaera::test]
fn a_change_that_fails_keeps_what_was_chosen_meanwhile(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, cx| {
            launcher.change(&id, cx, |one| one.wants = Some("99.1".into()));
            let one = launcher.one(&id).cloned().unwrap();
            launcher.begin(&one, "Going back".into(), Task::GoBack, cx);
            launcher.change(&id, cx, |one| {
                one.name = "Mine".into();
                one.wants = None;
            });
        });
    });
    let mut was = tried.has(|launcher| launcher.all[0].clone());
    (was.name, was.wants) = ("Old".into(), Some("99.1".into()));
    std::iter::from_fn(|| tried.asked.try_recv().ok()).count();
    let number = tried.has(|launcher| launcher.last_job);
    tried.hear(News::Stands(was));
    tried.hear(News::Tasked(number, Err(Some("No internet".into()))));
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    let kept = asked.find_map(|ask| match ask {
        Ask::Keep(_, bytes) => String::from_utf8(bytes).ok(),
        _ => None,
    });
    let kept = kept.expect("it’s written down again");
    assert!(kept.contains("Mine") && !kept.contains("99.1"), "{kept}");
}

#[skaera::test]
fn whats_taken_back_waits_for_the_game(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id, Ok(())));
    let one = tried.has(|launcher| launcher.all[0].clone());
    let undo = Undo::World(one.clone(), "Lake".into(), "/none".into());
    tried.hear(News::Changed(
        one.id,
        Ok(Done::Deleted("Removed".into(), undo)),
    ));
    tried.choose("Launch");
    tried.choose("Undo");
    let undoes = |tried: &mut Tried| {
        std::iter::from_fn(|| tried.asked.try_recv().ok())
            .any(|ask| matches!(ask, Ask::Change(_, Change::Undo(_), _)))
    };
    assert!(!undoes(&mut tried));
    tried.ended(Ok(true));
    assert!(undoes(&mut tried));
}

/// Only a cape that's owned or was added from a file is worn.
#[test]
fn a_cape_has_to_be_theirs() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let [owned, added, neither] = ["a", "b", "c"].map(|one| one.repeat(64));
    let place = store.looks().join("capes").join(format!("{added}.png"));
    write(&place, b"a cape").unwrap();
    let wearing = |cape: &String| Account {
        cape: Some(cape.clone()),
        capes: vec![Owned {
            id: "one".into(),
            name: "One".into(),
            picture: owned.clone(),
            worn: true,
        }],
        ..player()
    };
    let settings = Settings {
        accounts: [&owned, &added, &neither].map(wearing).into(),
        ..Settings::default()
    };
    write(&store.settings(), &settings.written()).unwrap();
    let kept = Settings::read(&store).accounts.into_iter();
    let worn: Vec<_> = kept.map(|one| one.cape).collect();
    assert_eq!(worn, [Some(owned.clone()), Some(added), None]);
}

/// A cape others don't see after all can be chosen again.
#[skaera::test]
fn a_cape_can_be_tried_again(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let cape = |id: &str, worn| Owned {
        id: id.into(),
        name: id.into(),
        picture: format!("{id}-picture"),
        worn,
    };
    let launcher = tried.launcher.clone();
    let member = tried.window.update(|_, cx| {
        launcher.update(cx, |launcher, cx| {
            let me = launcher.settings.account_mut().unwrap();
            me.capes = vec![cape("old", true), cape("new", false)];
            me.cape = Some("new-picture".into());
            launcher.show_everyone(Kind::Cape, cx);
            launcher.me().member.unwrap()
        })
    });
    let worn = |tried: &mut Tried| {
        let me = tried.has(|launcher| launcher.me());
        me.capes
            .into_iter()
            .find(|cape| cape.worn)
            .map(|cape| cape.id)
    };
    assert_eq!(worn(&mut tried).as_deref(), Some("new"));
    tried.hear(News::Shown(
        Kind::Cape,
        member.clone(),
        Err("No internet".into()),
    ));
    assert_eq!(worn(&mut tried).as_deref(), Some("old"));

    // Neither of two is seen: it's still the one from before them.
    let choose = |tried: &mut Tried, id: Option<&str>| {
        tried.window.update(|_, cx| {
            launcher.update(cx, |launcher, cx| {
                launcher.settings.account_mut().unwrap().cape = id.map(str::to_owned);
                launcher.show_everyone(Kind::Cape, cx);
            });
        });
    };
    let told = |how: Result<(), String>| News::Shown(Kind::Cape, member.clone(), how);
    choose(&mut tried, Some("new-picture"));
    choose(&mut tried, None);
    tried.hear(told(Err("No internet".into())));
    assert_eq!(worn(&mut tried), None);
    tried.hear(told(Err("No internet".into())));
    assert_eq!(worn(&mut tried).as_deref(), Some("old"));
    // Replacing a queued choice must not advance the confirmed cape.
    choose(&mut tried, Some("new-picture"));
    choose(&mut tried, None);
    tried.hear(News::CapeSuperseded(member.clone()));
    assert_eq!(worn(&mut tried), None);
    tried.hear(told(Err("No internet".into())));
    assert_eq!(worn(&mut tried).as_deref(), Some("old"));
    // The first of them is, the second isn't.
    choose(&mut tried, Some("new-picture"));
    choose(&mut tried, None);
    tried.hear(told(Ok(())));
    tried.hear(told(Err("No internet".into())));
    assert_eq!(worn(&mut tried).as_deref(), Some("new"));
}

/// A change that didn't come through can be put away, and goes with its
/// installation.
#[skaera::test]
fn a_failed_download_can_go(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let launcher = tried.launcher.clone();
    let fail = |tried: &mut Tried| {
        let number = tried.window.update(|_, cx| {
            launcher.update(cx, |launcher, cx| {
                let one = launcher.one(&id).cloned().unwrap();
                launcher.begin(&one, "Changing version".into(), Task::GoBack, cx);
                launcher.jobs[0].number
            })
        });
        tried.hear(News::Tasked(number, Err(Some("No internet".into()))));
        assert_eq!(tried.has(|launcher| launcher.jobs.len()), 1);
    };
    fail(&mut tried);
    tried.choose("Downloads");
    tried.choose("Remove");
    assert!(tried.has(|launcher| launcher.jobs.is_empty()));
    fail(&mut tried);
    tried
        .window
        .update(|window, cx| launcher.update(cx, |launcher, _| launcher.delete(&id, window)));
    assert!(tried.has(|launcher| launcher.jobs.is_empty() && launcher.holds.is_empty()));
}

#[skaera::test]
fn a_late_result_cannot_show_another_accounts_progress(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    let one = tried.has(|launcher| launcher.all[0].clone());
    let new = Change::NewWorld("Pond".into(), Mode::Survival);
    crate::holds::change(&tried.store, &one, new, 5).unwrap();
    let mut old = crate::holds::look(&tried.store, &one);
    old.worlds[0].numbers.level = 23;
    let local = Account {
        name: "Alex".into(),
        ..Account::default()
    };
    let uuid = local.save_id();
    let loaded = |held| News::Holds([(id.clone(), held)].into());
    tried.hear(loaded(old.clone()));
    assert_eq!(tried.has(|l| l.holds[&id].worlds[0].numbers.level), 23);
    tried.launcher.update(tried.window, |launcher, cx| {
        launcher.settings.accounts.push(local);
        launcher.settings.me = 1;
        launcher.dressed_anew(None, cx);
    });
    tried.hear(loaded(old.clone()));
    assert_eq!(tried.has(|l| l.holds[&id].worlds[0].numbers.level), 0);
    assert!(
        std::iter::from_fn(|| tried.asked.try_recv().ok())
            .any(|ask| matches!(ask, Ask::Look(_, Some(player)) if player == uuid))
    );
    old.player = Some(uuid);
    old.worlds[0].numbers.level = 5;
    tried.hear(loaded(old));
    assert_eq!(tried.has(|l| l.holds[&id].worlds[0].numbers.level), 5);
}

#[skaera::test]
fn choosing_an_older_mod_installs_the_exact_file_and_keeps_the_game(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    let game = tried.has(|launcher| launcher.all[0].version.clone());
    let release = |key: &str, game: &str, loader: &str| {
        serde_json::from_value(serde_json::json!({
            "id":key, "project_id":"lamp", "version_type":"release", "version_number":key,
            "game_versions":[game], "loaders":[loader], "files":[{
                "url":"https://example.invalid/lamp.jar", "filename":"lamp.jar", "size":10,
                "hashes":{"sha1":"a", "sha512":"b"}
            }]
        }))
        .unwrap()
    };
    let info = About {
        project: serde_json::from_value(serde_json::json!({
            "id":"lamp", "slug":"lamp", "title":"Lamp", "description":"Lights",
            "project_type":"mod", "game_versions":[game], "loaders":["fabric"]
        }))
        .unwrap(),
        maker: None,
        releases: vec![
            release("current", &game, "fabric"),
            release("older", "1.19", "fabric"),
            release("unsupported", "1.19", "forge"),
        ]
        .into(),
        chosen: Default::default(),
    };
    let launcher = tried.launcher.clone();
    launcher.update_in(tried.window, |launcher, window, cx| {
        launcher.heard_about("lamp".into(), Ok(info));
        launcher.go(Page::Project(Some(id), "lamp".into()), window, cx);
        cx.notify();
    });
    tried.window.run_until_parked();
    let click = |w: &mut VisualTestContext, id: &'static str| {
        let target = w
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        w.simulate_click(target, Default::default());
        w.run_until_parked();
    };
    assert!(tried.offers("Add Lamp"));
    click(tried.window, "choose-release");
    assert!(
        tried
            .window
            .debug_bounds("choose-release-menu-release-unsupported")
            .is_none()
    );
    click(tried.window, "choose-release-menu-release-older");
    tried.choose("Install Lamp anyway");
    assert!(tried.has(|launcher| {
        launcher.jobs.iter().any(|job| matches!(
        &job.task, Some(Task::Add { release_id: Some(file), anyway: false, .. }) if file == "older"
    ))
    }));
    assert_eq!(tried.has(|launcher| launcher.all[0].version.clone()), game);
}

#[skaera::test]
fn arms_have_room_for_one_line(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.press("ctrl-3");
    for width in [1060., 600., 390.] {
        tried.window.simulate_resize(size(px(width), px(740.)));
        tried.window.run_until_parked();
        let row = tried.window.debug_bounds("arms-row").unwrap();
        let options = tried.window.debug_bounds("arm-options").unwrap();
        assert!(
            options.left() - row.left() >= px(66.),
            "{width}: {row:?} {options:?}"
        );
        assert!(options.right() <= row.right() + px(1.));
    }
}

fn gallery<'a>(
    cx: &'a mut TestAppContext,
    width: f32,
    count: usize,
) -> (Tried<'a>, Vec<Screenshot>) {
    let mut tried = open(cx);
    tried.make();
    let one = tried.has(|app| app.all[0].clone());
    installation::save(&tried.store, &one).unwrap();
    let folder = one.game_folder(&tried.store).join("screenshots");
    std::fs::create_dir_all(&folder).unwrap();
    for i in 0..count {
        image::RgbImage::new(120, 72)
            .save(folder.join(format!("{i}.png")))
            .unwrap();
    }
    let shots = crate::screenshots::list(&tried.store);
    assert_eq!(shots.len(), count);
    tried.window.simulate_resize(size(px(width), px(740.)));
    tried.press("ctrl-2");
    tried.hear(News::Screenshots(shots.clone()));
    let focus = tried.has(|app| app.shots_focus.clone());
    tried.window.update(|w, _| w.focus(&focus));
    tried.window.run_until_parked();
    (tried, shots)
}

#[skaera::test]
fn gallery_date_moves_with_the_screenshots(cx: &mut TestAppContext) {
    check_gallery_date(cx, 1050.);
}

#[skaera::test]
fn gallery_date_moves_with_the_phone_preview(cx: &mut TestAppContext) {
    check_gallery_date(cx, 390.);
}

fn check_gallery_date(cx: &mut TestAppContext, width: f32) {
    let (mut tried, _) = gallery(cx, width, 6);
    let date_left = |tried: &mut Tried| {
        tried.window.update(|window, _| {
            let marker = skaera::Hsla::from(skaera::rgb(pictures::DATE_MARKER));
            let (bounds, _) = window
                .rendered_scene()
                .fills()
                .find(|(_, fill)| fill.l == marker.l && fill.s == marker.s)
                .expect("visible gallery date");
            bounds.left().0 / window.scale_factor()
        })
    };
    let rest = date_left(&mut tried);
    tried.press("ctrl-1");
    motion::freeze_clock(Some(motion::now()));
    cx_animates(&mut tried);
    tried.press("ctrl-2");
    let mut frame = |steps| {
        for _ in 0..steps {
            motion::advance(Duration::from_millis(16));
            tried.window.update(|window, cx| window.run_next_frame(cx));
            tried.window.run_until_parked();
        }
        date_left(&mut tried)
    };
    let entering = frame(5);
    let settled = frame(40);
    motion::freeze_clock(None);
    assert!(
        entering > rest + 1.,
        "date stayed at {entering}, rest {rest}"
    );
    assert_eq!(settled, rest);
}

#[skaera::test]
fn gallery_single_matches_capture_and_aligns_actions(cx: &mut TestAppContext) {
    let (mut tried, _) = gallery(cx, 1050., 1);
    let preview = tried.has(|app| app.shot_bounds(0).unwrap());
    assert!((f32::from(preview.size.height) - f32::from(preview.size.width) * 0.6).abs() < 1.);
    let footer = tried.window.debug_bounds("shot-caption").unwrap();
    assert_eq!(footer.left(), preview.left());
    assert_eq!(footer.right(), preview.right());
    tried.press("enter");
    let image = tried.window.debug_bounds("shot-image").unwrap();
    assert!(tried.window.debug_bounds("trash-shot").is_some());
    assert!((image.center().y - px(370.)).abs() < px(1.));
    assert!(tried.window.debug_bounds("media-filmstrip").is_none());
    assert!(tried.window.debug_bounds("shot-title").is_none());
    let info = tried.window.debug_bounds("info-shot").unwrap();
    tried
        .window
        .simulate_click(info.center(), Default::default());
    tried.window.run_until_parked();
    assert!(tried.window.debug_bounds("shot-title").is_some());
    assert_eq!(tried.window.debug_bounds("shot-image"), Some(image));
    tried.press("escape");
    assert!(tried.window.debug_bounds("shot-title").is_none());
    assert_eq!(tried.window.debug_bounds("shot-image"), Some(image));
}

#[skaera::test]
fn phone_keeps_inline_capture_details(cx: &mut TestAppContext) {
    let (mut tried, _) = gallery(cx, 390., 2);
    tried.press("enter");
    assert!(tried.window.debug_bounds("shot-title").is_some());
    assert!(tried.window.debug_bounds("info-shot").is_none());
    let close = tried.window.debug_bounds("close-shot").unwrap();
    assert_eq!(close.size, size(px(48.), px(48.)));
}

#[skaera::test]
fn unchanged_gallery_refresh_preserves_page_recordings(cx: &mut TestAppContext) {
    let (mut tried, mut shots) = gallery(cx, 1050., 1);
    let before = tried.has(|app| app.heard);
    tried.hear(News::Screenshots(shots.clone()));
    assert_eq!(tried.has(|app| app.heard), before);
    shots[0].world = Some("New world".into());
    tried.hear(News::Screenshots(shots));
    assert!(tried.has(|app| app.heard) > before);
}

#[skaera::test]
fn gallery_filter_keeps_viewer_indices_relative_to_the_installation(cx: &mut TestAppContext) {
    let (mut tried, mut shots) = gallery(cx, 1050., 4);
    shots[0].of = "other".into();
    shots[2].of = "other".into();
    tried.launcher.update_in(tried.window, |app, _, _| {
        app.shots_of = Some(shots[1].of.clone());
        app.index_shots();
    });
    tried.hear(News::Screenshots(shots.clone()));
    assert_eq!(tried.has(|app| app.shot_order.clone()), vec![1, 3]);
    tried.press("enter");
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
    tried.press("right");
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[3].path.clone()))
    );
}

#[skaera::test]
fn viewer_tracks_the_same_path_after_a_gallery_refresh(cx: &mut TestAppContext) {
    let (mut tried, mut shots) = gallery(cx, 1050., 3);
    tried.press("enter");
    tried.press("right");
    assert_eq!(tried.has(|app| app.viewer_at), 1);
    shots.swap(0, 1);
    tried.hear(News::Screenshots(shots.clone()));
    assert_eq!(tried.has(|app| app.viewer_at), 0);
    tried.press("right");
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
}

#[skaera::test]
fn gallery_steps_at_fit_and_pans_when_zoomed(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 390., 6);
    let bounds = tried.has(|app| [0, 1, 2].map(|i| app.shot_bounds(i).unwrap()));
    assert!(bounds[0].size.width > bounds[1].size.width * 1.8);
    assert_eq!(bounds[1].top(), bounds[2].top());
    tried.press("enter");
    let drag = |tried: &mut Tried, x: f32, y: f32, ms| {
        motion::freeze_clock(Some(motion::now()));
        let at = tried.window.debug_bounds("shot-image").unwrap().center();
        for (touch_phase, delta) in [
            (TouchPhase::Started, (0., 0.)),
            (TouchPhase::Moved, (x, y)),
            (TouchPhase::Ended, (0., 0.)),
        ] {
            if touch_phase == TouchPhase::Ended {
                motion::advance(Duration::from_millis(ms));
            }
            tried.window.simulate_event(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(delta.0), px(delta.1))),
                touch_phase,
                ..Default::default()
            });
            tried.window.run_until_parked();
        }
        motion::freeze_clock(None);
    };
    drag(&mut tried, -100., 0., 75);
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
    assert!(tried.window.debug_bounds("media-filmstrip").is_some());
    tried.press("=");
    assert!(tried.has(|app| app.viewer.zoomed()));
    drag(&mut tried, -120., 0., 50);
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
    tried.press("0");
    // A hard swipe can cross several pages. A swipe down still dismisses.
    drag(&mut tried, -150., 0., 16);
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[5].path.clone()))
    );
    drag(&mut tried, 0., 120., 75);
    assert!(tried.has(|app| app.open.is_none()));
    let focus = tried.has(|app| app.shots_focus.clone());
    assert!(tried.window.update(|w, _| focus.is_focused(w)));
}

#[skaera::test]
fn phone_strip_drag_stays_in_the_viewer(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 390., 14);
    tried.press("enter");
    let rail = tried.window.debug_bounds("media-filmstrip").unwrap();
    let from = rail.center();
    let to = from - skaera::point(px(138.), px(0.));
    let w = &mut tried.window;
    w.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    w.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    w.run_until_parked();
    assert_eq!(
        tried.has(|a| a.open.clone()),
        Some(Open::Screenshot(shots[0].path.clone()))
    );
    tried
        .window
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    tried.window.run_until_parked();
    assert!(
        matches!(tried.has(|a|a.open.clone()),Some(Open::Screenshot(path)) if path!=shots[0].path)
    );
    assert!(tried.window.debug_bounds("trash-shot").is_some());
}
#[skaera::test]
fn film_flick_keeps_moving_and_commits_once_at_rest(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 390., 30);
    tried.press("enter");
    let from = tried
        .window
        .debug_bounds("media-filmstrip")
        .unwrap()
        .center();
    cx_animates(&mut tried);
    motion::freeze_clock(Some(motion::now()));
    let w = &mut tried.window;
    w.simulate_window_hover(true);
    w.simulate_mouse_move(from, None, Modifiers::default());
    w.run_until_parked();
    assert_eq!(w.cursor_style(), skaera::CursorStyle::Arrow);
    w.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let to = from - point(px(95.), px(64.));
    motion::advance(Duration::from_millis(40));
    w.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    w.run_until_parked();
    w.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    w.run_until_parked();
    let initial = tried.has(|app| app.film.preview()).unwrap();
    for tick in 1..=120 {
        motion::advance(Duration::from_millis(16));
        tried.window.update(|window, cx| window.run_next_frame(cx));
        tried.window.run_until_parked();
        if tick == 5 {
            assert!(tried.has(|app| app.film.preview()).unwrap() > initial);
        }
        if !tried.has(|app| app.film.busy()) {
            break;
        }
        assert_eq!(
            tried.has(|app| app.open.clone()),
            Some(Open::Screenshot(shots[0].path.clone()))
        );
    }
    assert!(!tried.has(|app| app.film.busy()));
    let final_path = tried.has(|app| app.open.clone());
    assert!(
        shots
            .iter()
            .skip(initial + 1)
            .any(|shot| final_path == Some(Open::Screenshot(shot.path.clone())))
    );
    motion::freeze_clock(None);
}

#[skaera::test]
fn desktop_strip_and_focus_view(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 1050., 3);
    tried.press("enter");
    let rail = tried.window.debug_bounds("media-filmstrip").unwrap();
    assert!(rail.size.width < px(300.));
    let pick = rail.center();
    tried.window.simulate_click(pick, Default::default());
    tried.window.run_until_parked();
    assert_eq!(
        tried.has(|a| a.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
    let before = tried.window.debug_bounds("shot-image").unwrap();
    tried
        .window
        .simulate_click(before.center(), Default::default());
    tried.window.run_until_parked();
    let pause = Duration::from_millis(75);
    tried.window.executor().advance_clock(pause);
    tried.window.run_until_parked();
    assert!(tried.window.debug_bounds("media-filmstrip").is_some());
    tried
        .window
        .executor()
        .advance_clock(skaera::widgets::picture::MEDIA_TAP_DELAY - pause);
    tried.window.run_until_parked();
    assert!(tried.window.debug_bounds("media-filmstrip").is_none());
    assert_eq!(tried.window.debug_bounds("shot-image"), Some(before));
    tried.window.simulate_mouse_move(
        before.center() + point(px(16.), px(0.)),
        None,
        Modifiers::default(),
    );
    tried.window.run_until_parked();
    assert!(tried.window.debug_bounds("media-filmstrip").is_some());
    assert_eq!(tried.window.debug_bounds("shot-image"), Some(before));
    tried.press("right");
    assert_eq!(
        tried.has(|a| a.open.clone()),
        Some(Open::Screenshot(shots[2].path.clone()))
    );
    tried.press("delete");
    assert_eq!(tried.focused(), "Cancel");
    tried.press("escape");
    assert!(shots[2].path.exists());
}

#[skaera::test]
fn gallery_keyboard_menu_targets_the_current_capture(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 1050., 2);
    tried.press("right");
    tried.press("shift-f10");
    assert!(tried.window.debug_bounds("capture-menu-ask-shot").is_some());
    tried.press("escape");
    assert!(shots.iter().all(|shot| shot.path.exists()));
    tried.press("enter");
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
}

#[skaera::test]
fn gallery_delete_requires_explicit_confirmation(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 1050., 2);
    tried.press("delete");
    assert_eq!(tried.focused(), "Cancel");
    tried.press("escape");
    assert!(shots[0].path.exists());
    tried.press("enter");
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[0].path.clone()))
    );
    tried.press("delete");
    assert_eq!(tried.focused(), "Cancel");
    tried.press("enter");
    assert!(shots[0].path.exists());
    tried.press("delete");
    tried.choose("Delete");
    assert!(!shots[0].path.exists());
    assert!(!shots[0].small.exists());
    assert_eq!(
        tried.has(|app| app.open.clone()),
        Some(Open::Screenshot(shots[1].path.clone()))
    );
    tried.press("delete");
    tried.choose("Delete");
    assert!(tried.has(|app| app.open.is_none()));
    assert!(!shots[1].path.exists());
}

#[skaera::test]
fn gallery_mobile_trash_and_thumbnail_need_confirmation(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 390., 1);
    let target = tried.has(|app| app.shot_bounds(0).unwrap().center());
    tried
        .window
        .simulate_mouse_down(target, MouseButton::Right, Modifiers::default());
    tried
        .window
        .simulate_mouse_up(target, MouseButton::Right, Modifiers::default());
    tried.window.run_until_parked();
    let click = |t: &mut Tried, id: &'static str| {
        let at = t
            .window
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        t.window.simulate_click(at, Default::default());
        t.window.run_until_parked();
    };
    click(&mut tried, "capture-menu-ask-shot");
    assert!(shots[0].path.exists());
    click(&mut tried, "capture-menu-shot-cancel");
    assert!(shots[0].path.exists());
    tried.window.simulate_click(target, Default::default());
    tried.window.run_until_parked();
    click(&mut tried, "trash-shot");
    tried.press("escape");
    assert!(shots[0].path.exists());
    assert!(tried.has(|app| matches!(app.open, Some(Open::Screenshot(_)))));
    click(&mut tried, "trash-shot");
    click(&mut tried, "trash-shot-menu-shot-delete");
    assert!(!shots[0].path.exists());
}

#[skaera::test]
fn gallery_dragging_back_does_not_open_a_tile(cx: &mut TestAppContext) {
    let (mut tried, _) = gallery(cx, 1050., 6);
    let bounds = tried.has(|app| [0, 1, 2].map(|i| app.shot_bounds(i).unwrap()));
    let at = bounds[0].center();
    assert_eq!(bounds[0].top(), bounds[2].top());
    let mouse = MouseButton::Left;
    tried
        .window
        .simulate_mouse_down(at, mouse, Modifiers::default());
    for pos in [at + point(px(42.), px(5.)), at] {
        tried
            .window
            .simulate_mouse_move(pos, Some(mouse), Modifiers::default());
    }
    tried
        .window
        .simulate_mouse_up(at, mouse, Modifiers::default());
    tried.window.run_until_parked();
    assert!(tried.has(|app| app.open.is_none()));
}

#[skaera::test]
fn settled_viewer_page_is_the_target_on_return(cx: &mut TestAppContext) {
    let (mut tried, shots) = gallery(cx, 390., 35);
    tried.press("enter");
    tried.press("-");
    assert!(!tried.has(|app| app.viewer.zoomed()));
    tried.press("= =");
    assert!(tried.has(|app| app.viewer.zoomed()));
    tried.press("0");
    for _ in 1..shots.len() {
        tried.press("right");
    }
    tried.press("escape");
    let last = shots.len() - 1;
    assert_eq!(tried.has(|app| app.shots_at), last);
    let clearance = tried
        .window
        .update(|w, _| skaera::widgets::navigation::floating_room(w));
    let space = tried
        .has(|app| app.shots_scroll.0.bounds().bottom() - app.shot_bounds(last).unwrap().bottom());
    assert!(
        f32::from(space) >= clearance - 1.,
        "{space:?} < {clearance}"
    );
    tried.press("delete");
    assert_eq!(tried.focused(), "Cancel");
    tried.press("down");
    assert_eq!(tried.focused(), "Delete");
    tried.press("enter");
    assert!(shots[0].path.exists());
    assert!(!shots[last].path.exists());
}

#[skaera::test]
fn gallery_arrows_cross_adaptive_rows_without_stealing_modified_keys(cx: &mut TestAppContext) {
    let (mut tried, _) = gallery(cx, 390., 7);
    tried.press("down");
    assert_eq!(tried.has(|a| a.shots_at), 1);
    tried.press("right down");
    assert_eq!(tried.has(|a| a.shots_at), 4);
    tried.press("up up");
    assert_eq!(tried.has(|a| a.shots_at), 0);
    tried.press("ctrl-right");
    assert_eq!(tried.has(|a| a.shots_at), 0);
}

#[skaera::test]
fn stage_retains_one_keyboard_target_on_return(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.press("ctrl-3 ctrl-1 ctrl-3");
    let name = tried.has(|app| app.me().name.clone());
    assert!(tried.offers(&format!("{name} in 3D. Left and Right turn it")));
    let figure = tried.has(|app| app.figure.clone());
    let yaw = |tried: &mut Tried| tried.window.update(|_, cx| figure.read(cx).yaw());
    let start = yaw(&mut tried);
    tried.press("left");
    assert!(yaw(&mut tried) < start);
    tried.press("right right");
    assert!(yaw(&mut tried) > start);
    tried.press("home");
    assert!((yaw(&mut tried) - start).abs() < 0.001);
}

#[skaera::test]
fn a_new_award_is_available_before_its_texture_without_overwriting_a_pending_choice(
    cx: &mut TestAppContext,
) {
    let mut tried = open(cx);
    let member = player().member.unwrap();
    let cape = |id: &str, worn| Owned {
        id: id.to_owned(),
        name: id.to_owned(),
        picture: id.repeat(64),
        worn,
    };
    let launcher = tried.launcher.clone();
    launcher.update_in(tried.window, |app, _, cx| {
        let me = app.settings.account_mut().unwrap();
        me.capes = vec![cape("a", true), cape("b", false)];
        me.cape = Some("b".repeat(64));
        app.show_everyone(Kind::Cape, cx);
    });
    tried.hear(News::Capes(
        member.clone(),
        Some(vec![cape("a", true), cape("c", false)]),
    ));
    let now = tried.has(|app| app.me());
    assert!(now.owns(&"c".repeat(64)));
    assert_eq!(now.cape, Some("b".repeat(64)));
    assert!(now.capes.iter().any(|cape| cape.id == "b" && cape.worn));
    assert!(std::iter::from_fn(|| tried.asked.try_recv().ok()).any(
        |a| matches!(a,Ask::CapePictures(id,keys) if id==member && keys.contains(&"c".repeat(64)))
    ));
    tried.hear(News::Shown(Kind::Cape, member.clone(), Ok(())));
    tried.hear(News::CapePictures(member, false));
    assert_eq!(tried.has(|app| app.me()), now);
    assert_eq!(tried.has(|app| app.cape_failures), 1);
}

#[skaera::test]
fn cape_refresh_is_scoped_to_its_account(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = player().member.unwrap();
    let launcher = tried.launcher.clone();
    launcher.update_in(tried.window, |app, _, _| {
        app.settings.accounts.push(Account {
            member: Some("f".repeat(32)),
            ..Account::default()
        });
        app.settings.me = 1;
        app.refresh_capes();
    });
    tried.hear(News::Capes(
        id.clone(),
        Some(vec![Owned {
            id: "reward".into(),
            picture: "c".repeat(64),
            name: "Award".into(),
            worn: false,
        }]),
    ));
    assert!(tried.has(|app| app.me().capes.is_empty()));
    assert_eq!(tried.has(|app| app.settings.accounts[0].capes.len()), 1);
    tried.hear(News::CapePictures(id, false));
    assert_eq!(tried.has(|app| app.cape_failures), 0);
}
