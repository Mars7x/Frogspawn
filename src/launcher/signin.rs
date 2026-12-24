//! Signing in with Microsoft: on the first page there is, along the bottom of
//! its picture, and in a dialog after that.

use super::{Launcher, Open, Versions, newest};
use crate::blocks::free;
use crate::settings::Account;
use crate::work::Ask;
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::{self, free_name};
use frogspawn_core::launch::Place;
use frogspawn_core::signin::{Code, Refused};
use skaera::widgets::motion::{self, Phase};
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{Button, ButtonSize, Dialog, NavigationPage, Spinner, Style};
use skaera::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, Role, Window, div, img, prelude::*, px,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

const GET_IT: &str = "https://www.minecraft.net/store/minecraft-java-bedrock-edition-pc";
/// From this wide, the first page's bar has its buttons beside its words.
const BESIDE: f32 = 860.;
/// How high that bar is, and how far from the window's edges.
const BAR: f32 = 116.;
const ROUND: f32 = space::L;
/// How long someone who's signed in takes to land in the picture, and from how
/// far up.
const LAND: f32 = 0.45;
const DROP: f32 = 28.;

/// The first page, from before anyone's signed in till there's something to play.
#[derive(Default)]
pub(super) struct First {
    /// Whether it's been shown.
    shown: bool,
    /// What its bar has, and since when.
    has: Option<(u8, Instant)>,
}

/// How far signing in has got.
#[derive(Default)]
pub(super) enum Signing {
    #[default]
    Not,
    /// Waiting for a code from Microsoft.
    Asking,
    Shown(Code),
    /// The code was entered: seeing who they are.
    Entering,
    Refused(Refused),
}

/// What's heard on the way.
pub enum Step {
    Code(Code),
    Entered,
    Done(Result<Account, Refused>),
}

impl Launcher {
    fn sign_in(&mut self) {
        self.stop_signing();
        let progress = Arc::new(Progress::default());
        self.signing = Signing::Asking;
        self.signs = Some(progress.clone());
        self.ask(Ask::SignIn(progress));
    }

    pub(super) fn stop_signing(&mut self) {
        if let Some(progress) = self.signs.take() {
            progress.stop.store(true, Ordering::Relaxed);
        }
        self.signing = Signing::Not;
    }

    pub(super) fn signing_says(
        &mut self,
        of: &Arc<Progress>,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One given up since says nothing.
        if !self.signs.as_ref().is_some_and(|now| Arc::ptr_eq(now, of)) {
            return;
        }
        match step {
            Step::Code(code) => self.signing = Signing::Shown(code),
            Step::Entered => self.signing = Signing::Entering,
            Step::Done(Err(why)) => {
                self.signs = None;
                self.signing = Signing::Refused(why);
            }
            Step::Done(Ok(account)) => {
                self.signs = None;
                self.signing = Signing::Not;
                let accounts = &mut self.settings.accounts;
                let there = accounts.iter().position(|one| one.member == account.member);
                self.settings.me = match there {
                    Some(at) => {
                        accounts[at].name = account.name;
                        accounts[at].capes = account.capes;
                        at
                    }
                    None => {
                        accounts.push(account);
                        accounts.len() - 1
                    }
                };
                self.dressed_anew(None, cx);
                let again = match &self.open {
                    Some(Open::Again(id, place)) => Some((id.clone(), place.clone())),
                    _ => None,
                };
                if matches!(self.open, Some(Open::Microsoft | Open::Again(..))) {
                    self.close_dialog();
                }
                // On with what they were doing.
                if let Some((id, place)) = again {
                    self.play_at(&id, place, window, cx);
                }
            }
        }
    }

    /// Where signing in has got to, with what can be done about it.
    fn signing_view(&self, style: &Style, cx: &Context<Self>) -> Div {
        let (said, buttons) = self.signing_parts(style, cx);
        let buttons = (!buttons.is_empty()).then(|| actions(buttons));
        let view = div().flex().flex_col().gap(px(space::L));
        view.children(said).children(buttons)
    }

    /// What's said there, and its buttons, the main one first.
    fn signing_parts(
        &self,
        style: &Style,
        cx: &Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let words = |words: String| {
            div()
                .font_weight(FontWeight::NORMAL)
                .child(words)
                .into_any_element()
        };
        let waiting = |what: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(space::M))
                .child(Spinner::new("signing-in", 20., style.muted).label(what))
                .child(words(what.to_owned()))
                .into_any_element()
        };
        let sign_in = |label: &'static str| {
            let button = Button::new("sign-in")
                .primary()
                .size(ButtonSize::Large)
                .label(label);
            self.button("sign-in", button, style, cx, |launcher, _, _| {
                launcher.sign_in();
            })
            .into_any_element()
        };
        match &self.signing {
            Signing::Not => (
                vec![words(
                    "You need an account that owns Minecraft: Java Edition.".to_owned(),
                )],
                vec![sign_in("Sign in with Microsoft")],
            ),
            Signing::Asking => (vec![waiting("Getting a code from Microsoft")], Vec::new()),
            Signing::Entering => (vec![waiting("Signing in")], Vec::new()),
            Signing::Shown(code) => {
                let open = Button::new("open-microsoft")
                    .primary()
                    .size(ButtonSize::Large)
                    .icon("external-link")
                    .label("Open Microsoft’s page");
                let page = code.page.clone();
                let open = self.button("open-microsoft", open, style, cx, move |_, _, cx| {
                    cx.open_url(&page);
                });
                let copy = Button::new("copy-code")
                    .size(ButtonSize::Large)
                    .label("Copy code");
                let copied = code.code.clone();
                let copy = self.button("copy-code", copy, style, cx, move |launcher, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    launcher.say("Code copied", cx);
                });
                let said = vec![
                    // nothing-custom: block, a code to read from across a room.
                    div()
                        .id("code")
                        .role(Role::Label)
                        .aria_label(code.code.clone())
                        .px(px(space::XL))
                        .py(px(space::L))
                        .rounded(px(radius::ROW))
                        .bg(style.fill)
                        .flex()
                        .justify_center()
                        .text_size(text::LARGE_TITLE.px())
                        .line_height(text::LARGE_TITLE.line_px())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(code.code.clone())
                        .into_any_element(),
                    words("Enter this code on Microsoft’s page.".to_owned()),
                ];
                (said, vec![open.into_any_element(), copy.into_any_element()])
            }
            Signing::Refused(why) => {
                let mut buttons = vec![sign_in(match why {
                    Refused::NotOwned => "Use another account",
                    _ => "Try again",
                })];
                if *why == Refused::NotOwned {
                    let get = Button::new("get-minecraft")
                        .size(ButtonSize::Large)
                        .icon("external-link")
                        .label("Get Minecraft");
                    let get = self.button("get-minecraft", get, style, cx, |_, _, cx| {
                        cx.open_url(GET_IT);
                    });
                    buttons.push(get.into_any_element());
                }
                (vec![words(why.to_string())], buttons)
            }
        }
    }

    pub(super) fn microsoft_dialog(
        &self,
        again: bool,
        phase: Phase,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = if again {
            "Sign in again"
        } else {
            "Microsoft account"
        };
        self.sign_in_dialog("microsoft-form", title, phase, cx)
            .child(self.signing_view(style, cx))
            .into_any_element()
    }

    fn sign_in_dialog(
        &self,
        id: &'static str,
        title: &'static str,
        phase: Phase,
        cx: &Context<Self>,
    ) -> Dialog {
        Dialog::new(id)
            .title(title)
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(Self::act(cx, |launcher, _, _| launcher.close_dialog()))
    }

    /// Whether the first page is the one to show: nobody's signed in, or
    /// someone just did and has nothing to play yet.
    pub(super) fn is_first(&self) -> bool {
        self.settings.accounts.is_empty()
            || (self.first.shown
                && self.all.is_empty()
                && !matches!(self.versions, Versions::Unknown(_)))
    }

    /// Goes back from the code to where signing in starts.
    pub(super) fn sign_in_back(&mut self) -> bool {
        let going = !matches!(self.signing, Signing::Not);
        let back = going && self.open.is_none() && self.settings.accounts.is_empty();
        if back {
            self.stop_signing();
        }
        back
    }

    /// Makes the first installation, of the newest version, and opens it.
    fn play_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Versions::Known(known) = &self.versions else {
            return;
        };
        let Some(version) = newest(known) else {
            return;
        };
        let name = free_name("My Minecraft", &self.all);
        match installation::create(&self.store, &name, free(&self.all), &version) {
            Ok(one) => {
                let id = one.id.clone();
                self.all.insert(0, one);
                self.play_at(&id, Place::Title, window, cx);
            }
            Err(error) => self.fail("It couldn’t be made", error, cx),
        }
    }

    /// The first page there is: a picture, and along its bottom who plays.
    /// Once they've signed in they're in the picture, with Play beside them.
    pub(super) fn welcome_page(
        &mut self,
        room: f32,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> NavigationPage {
        let beside = room >= BESIDE;
        let here = !self.settings.accounts.is_empty();
        let has = match &self.signing {
            _ if here => 5,
            Signing::Not => 0,
            Signing::Asking => 1,
            Signing::Shown(_) => 2,
            Signing::Entering => 3,
            Signing::Refused(_) => 4,
        };
        let animate = motion::animate(cx);
        let now = Instant::now();
        // The first there is stands there already.
        let was = self.first.has.filter(|(was, _)| *was == has);
        let changed = self.first.shown && animate;
        let (_, since) = was.unwrap_or((has, now));
        self.first.shown = true;
        self.first.has = Some((has, since));
        let moved = |seconds: f32| match changed {
            true => motion::progress(since, seconds),
            false => (1., false),
        };
        let (come, coming) = moved(motion::ENTER);
        let (landed, landing) = moved(LAND);
        if coming || (here && landing) {
            motion::next_frame(window);
        }

        let raised = skaera::widgets::dialog::content_palette(style);
        let bar = self.first_bar(here, beside, &raised, cx).opacity(come);
        let someone = here.then(|| self.me_drawn()).flatten().map(|picture| {
            let (wide, tall) = if beside { (116., 184.) } else { (87., 138.) };
            // Their feet are a little above where their picture ends.
            let on = BAR + ROUND - 8.;
            img(picture)
                .absolute()
                .left(px(if beside { 56. } else { 24. }))
                .when(beside, |someone| someone.bottom(px(on)))
                .when(!beside, |someone| someone.top(px(-tall + 8. - space::XL)))
                .mb(px(DROP * (1. - motion::ease_out(landed))))
                .opacity(landed)
                .w(px(wide))
                .h(px(tall))
        });
        let mut header = self.header("welcome-header", cx).palette(&raised);
        if matches!(has, 1..=4) {
            let back = Button::new("sign-in-back")
                .size(ButtonSize::Icon)
                .icon("go-previous")
                .label("Back");
            header =
                header.back(
                    self.button("sign-in-back", back, &raised, cx, |launcher, _, _| {
                        launcher.sign_in_back();
                    }),
                );
        }
        let above = if beside { BAR + 2. * ROUND } else { 200. };
        let picture = super::home::picture(free(&[]), 0.).pb(px(above));
        // nothing-custom: block, what's said over the picture, as a dialog is.
        let bar = div()
            .absolute()
            .left(px(ROUND))
            .right(px(ROUND))
            .bottom(px(ROUND))
            .rounded(px(radius::SURFACE))
            .bg(raised.surface)
            .text_color(raised.text)
            .when(beside, |bar| bar.h(px(BAR)).px(px(32.)))
            .when(!beside, |bar| bar.p(px(space::XL)))
            .child(bar);
        let (over, inside) = match beside {
            true => (someone, None),
            false => (None, someone),
        };
        let inside = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(picture)
            .children(over)
            .child(bar.children(inside))
            .child(div().absolute().top_0().left_0().right_0().child(header));
        NavigationPage::new("welcome", "Welcome")
            // It has its own, over the picture.
            .no_header()
            .background(style.main)
            .content(inside)
    }

    /// What the first page's bar has: words, and buttons after them, or under
    /// them where it's narrow.
    fn first_bar(&self, here: bool, beside: bool, style: &Style, cx: &Context<Self>) -> Div {
        let title = |words: String| {
            div()
                .id("welcome")
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(words.clone())
                .text_size(text::LARGE_TITLE.px())
                .line_height(text::LARGE_TITLE.line_px())
                .font_weight(FontWeight::SEMIBOLD)
                .child(words)
        };
        let (said, mut buttons) = match here {
            true => self.first_parts(title(self.me().name), beside, style, cx),
            false => {
                let (said, buttons) = self.signing_parts(style, cx);
                let said = match self.signing {
                    Signing::Shown(_) if beside => div()
                        .flex()
                        .items_center()
                        .gap(px(space::XL))
                        .children(said),
                    Signing::Shown(_) => div().flex().flex_col().gap(px(space::L)).children(said),
                    _ => {
                        let words = div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(space::XS));
                        let icon = img(crate::APP_ICON).size(px(64.)).flex_none();
                        let words = words.child(title("Welcome".to_owned())).children(said);
                        div()
                            .flex()
                            .items_center()
                            .gap(px(space::XL))
                            .child(icon)
                            .child(words)
                    }
                };
                (said, buttons)
            }
        };
        // The main one ends a row, and starts a column.
        if beside {
            buttons.reverse();
        }
        let row = div().flex().gap(px(space::S));
        let row = match beside {
            true => row.flex_none(),
            false => row.flex_col(),
        };
        let bar = div().size_full().flex().gap(px(space::XL));
        let bar = match beside {
            true => bar.items_center().justify_between(),
            false => bar.flex_col(),
        };
        bar.child(said.min_w_0())
            .children((!buttons.is_empty()).then(|| row.children(buttons)))
    }

    /// Who's signed in, and what they can play.
    fn first_parts(
        &self,
        name: impl IntoElement,
        beside: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> (Div, Vec<AnyElement>) {
        let version = match &self.versions {
            Versions::Known(known) => newest(known),
            _ => None,
        };
        let play = Button::new("play-first")
            .primary()
            .size(ButtonSize::Large)
            .icon("play")
            .label("Play")
            .disabled(version.is_none());
        let play = self.button("play-first", play, style, cx, |launcher, window, cx| {
            launcher.play_first(window, cx);
        });
        let others = Button::new("other-versions")
            .size(ButtonSize::Large)
            .label("Other versions");
        let others = self.button(
            "other-versions",
            others,
            style,
            cx,
            |launcher, window, cx| {
                launcher.show_dialog(Open::Add, window, cx);
            },
        );
        let version =
            version.map(|version| super::home::small(style).child(format!("Minecraft {version}")));
        let said = div()
            .flex()
            .flex_col()
            .gap(px(space::XS))
            // Room for who's standing on the bar.
            .when(beside, |said| said.pl(px(156.)))
            .child(name)
            .children(version);
        (
            said,
            vec![play.into_any_element(), others.into_any_element()],
        )
    }

    /// Microsoft wants to know again who they are, before `place` opens.
    pub(super) fn signed_out(&mut self) {
        let game = self.game.as_ref();
        if let Some((id, place)) = game.map(|game| (game.id.clone(), game.place.clone())) {
            self.stop_signing();
            self.open = Some(Open::Again(id, place));
        }
    }
}

fn actions(buttons: impl IntoIterator<Item = impl IntoElement>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap(px(space::S))
        .children(buttons)
        .into_any_element()
}
