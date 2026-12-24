//! The window from the keyboard, and what a screen reader hears of it.

use super::*;
use crate::settings::Account;
use frogspawn_core::signin::Refused;
use frogspawn_core::skins::{self, Kind};
use skaera::{Entity, Role, TestAppContext, VisualTestContext, size};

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
    settings.save(&store).unwrap();
    open_in(folder, cx)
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
    let (launcher, window) =
        cx.add_window_view(|window, cx| Launcher::new(of, asks, news, window, cx));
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
        for _ in 0..100 {
            let tab = self.window.a11y_focused();
            let tab = tab.is_some_and(|node| node.role() == Role::Tab);
            if self.focused() == name && !(tab && name == "Play") {
                return self.press("enter");
            }
            self.window.update(|window, _| window.focus_next());
            self.window.run_until_parked();
        }
        panic!("nothing called {name}");
    }

    fn has<T>(&mut self, what: impl Fn(&Launcher) -> T) -> T {
        let launcher = self.launcher.clone();
        self.window.update(|_, cx| what(launcher.read(cx)))
    }

    /// A new one, made from the keyboard.
    fn make(&mut self) -> String {
        self.hear(News::Versions(Ok(vec!["26.4.1".into(), "1.20.1".into()])));
        self.press("ctrl-n");
        self.choose("Minecraft");
        self.press("enter");
        self.has(|launcher| launcher.all[0].id.clone())
    }
}

#[skaera::test]
fn one_is_made_and_gets_ready(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    assert!(matches!(tried.asked.try_recv(), Ok(Ask::Versions)));
    let id = tried.make();
    assert!(tried.has(|launcher| launcher.open.is_none()));
    let mut asked = std::iter::from_fn(|| tried.asked.try_recv().ok());
    let Some(Ask::GetReady(one, _)) = asked.find(|ask| matches!(ask, Ask::GetReady(..))) else {
        panic!("it isn’t being downloaded");
    };
    assert_eq!(
        (one.name.as_str(), one.version.as_str()),
        ("My Minecraft", "26.4.1")
    );
    assert_eq!(installation::list(&tried.store).unwrap().len(), 1);

    tried.hear(News::Ready(id.clone(), Err("No internet".into())));
    assert!(tried.has(|launcher| launcher.stopped.contains_key(&id)));
    tried.choose("Try again");
    assert!(tried.has(|launcher| launcher.getting.contains_key(&id)));
    tried.hear(News::Ready(id.clone(), Ok(())));
    assert!(tried.has(|launcher| launcher.getting.is_empty() && launcher.stopped.is_empty()));
}

#[skaera::test]
fn a_name_is_needed(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.hear(News::Versions(Ok(vec!["26.4.1".into()])));
    tried.press("ctrl-n");
    tried.choose("Minecraft");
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
    let undo = Undo::Installation(one, "/none".into());
    tried.hear(News::Changed(Ok(Done::Deleted("Deleted".into(), undo))));
    tried.choose("Undo");
    assert_eq!(tried.has(|launcher| launcher.all.len()), 1);
    let asked = tried.asked.try_recv();
    assert!(matches!(
        asked,
        Ok(Ask::Change(_, Change::Undo(Undo::Installation(..)), _))
    ));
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
    tried.press("enter");
    assert!(tried.has(|launcher| launcher.address_refused.is_some()));
    tried.press("escape");

    // The world is what was last played, so it's the one at the top.
    tried.choose("New world");
    let page = Page::World(id.clone(), "New world".into());
    assert_eq!(
        tried.has(|launcher| launcher.pages.clone()),
        [page],
        "its page"
    );
    tried.press("escape");
    assert!(tried.has(|launcher| launcher.pages.is_empty()));
    tried.choose("Play");
    let place = Place::World("New world".into());
    assert!(tried.has(|launcher| launcher.plays_at(&id, &place)));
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
    let kept = Settings::read(&tried.store);
    assert_eq!((kept.accounts, kept.me), (vec![account], 0));
    // Closing the dialog gives up on the next.
    tried.choose("Fern");
    tried.press("end up enter");
    let third = start(&mut tried, "Sign in with Microsoft");
    tried.press("escape");
    assert!(third.stop.load(Ordering::Relaxed));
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
fn someone_signs_out(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    tried.choose("Player");
    tried.press("end enter");
    assert!(Settings::read(&tried.store).accounts.is_empty());
    tried.choose("Undo");
    assert_eq!(Settings::read(&tried.store).accounts, [player()]);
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
    tried.choose("Your skin");
    assert_eq!(tried.has(|launcher| launcher.me().skin), id);
    tried.choose("Slim");
    assert!(Settings::read(&tried.store).accounts[0].slim);
    tried.choose("Remove this skin");
    assert_eq!(tried.has(|launcher| launcher.me().skin), "steve");
    assert!(skins::own(&tried.store, Kind::Skin).is_empty());
    tried.choose("Undo");
    assert_eq!(tried.has(|launcher| launcher.me().skin), id);
    assert_eq!(skins::own(&tried.store, Kind::Skin), [id]);
}

#[skaera::test]
fn a_game_that_fails_says_why(cx: &mut TestAppContext) {
    let mut tried = open(cx);
    let id = tried.make();
    tried.hear(News::Ready(id.clone(), Ok(())));
    tried.choose("Open Minecraft");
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
    tried.hear(News::Ended(Err("No internet".into())));
    assert!(tried.has(|launcher| launcher.game.is_none() && launcher.open.is_none()));
}

#[test]
fn nothing_is_drawn_by_hand() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/check-nothing-custom.sh"
    );
    let said = std::process::Command::new(script).output().unwrap();
    assert!(
        said.status.success(),
        "{}",
        String::from_utf8_lossy(&said.stdout)
    );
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
