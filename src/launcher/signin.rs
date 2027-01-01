//! Signing in with Microsoft: on the first page there is, and in a dialog after
//! that.

use super::{Launcher, Open};
use crate::settings::Account;
use crate::work::Ask;
use frogspawn_core::fetch::Progress;
use frogspawn_core::signin::{Code, Refused};
use skaera::widgets::motion::{self, Phase};
use skaera::widgets::style::{space, text};
use skaera::widgets::{Button, ButtonSize, Dialog, NavigationPage, Spinner, Style};
use skaera::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, Role, Window, div, img, prelude::*, px,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

const GET_IT: &str = "https://www.minecraft.net/store/minecraft-java-bedrock-edition-pc";
/// How wide the first page's buttons are, and from how narrow a window its
/// code is smaller.
const BUTTONS: f32 = 320.;
const NARROW: f32 = 640.;

/// What the first page shows, and since when, where it showed something before.
#[derive(Default)]
pub(super) struct First(Option<(u8, Option<Instant>)>);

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
                self.verified = true;
                self.signs = None;
                self.signing = Signing::Not;
                let accounts = &mut self.settings.accounts;
                let there = accounts.iter().position(|one| one.member == account.member);
                self.settings.me = match there {
                    Some(at) => {
                        accounts[at].name = account.name;
                        accounts[at].capes = account.capes;
                        accounts[at].only_theirs(&self.store);
                        at
                    }
                    None => {
                        accounts.push(account);
                        accounts.len() - 1
                    }
                };
                if let Some(id) = self.me().member {
                    self.cape_result(&id, true, window, cx);
                }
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
        let view = div()
            .debug_selector(|| "sign-in-body".into())
            .w_full()
            .flex()
            .flex_col()
            .text_center()
            .gap(px(space::L));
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
                .justify_center()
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
            .debug_selector(|| "sign-in-button".into())
            .into_any_element()
        };
        match &self.signing {
            Signing::Not if matches!(self.open, Some(Open::Again(..))) => {
                let me = self.me();
                let mut buttons = Vec::new();
                for (at, who) in self.settings.accounts.iter().enumerate() {
                    if who.member.is_none() || who.member == me.member {
                        continue;
                    }
                    let key = format!("play-as-{at}");
                    let button = Button::new(key.clone())
                        .size(ButtonSize::Large)
                        .label(format!("Play as {}", who.name));
                    let button =
                        self.button(key, button, style, cx, move |launcher, window, cx| {
                            let Some(Open::Again(id, place)) = launcher.open.clone() else {
                                return;
                            };
                            launcher.settings.me = at;
                            launcher.dressed_anew(None, cx);
                            launcher.close_dialog();
                            // The usual launch path checks this profile’s own pass.
                            launcher.play_at(&id, place, window, cx);
                        });
                    buttons.push(button.into_any_element());
                }
                let rust = matches!(&self.open, Some(Open::Again(id, _)) if self.one(id).is_some_and(|one| one.horizon));
                let reason = if rust && me.member.is_none() {
                    "Rust Edition needs a Microsoft account that owns Minecraft: Java Edition."
                        .to_owned()
                } else if me.member.is_none() {
                    format!(
                        "{} is a local profile. Sign in with the Microsoft account you use for Minecraft: Java Edition.",
                        me.name
                    )
                } else {
                    format!(
                        "Frogspawn couldn’t use the saved sign-in for {}. Connect to the internet and sign in again.",
                        me.name
                    )
                };
                let next = if rust && buttons.is_empty() {
                    "Your offline profile is still available for Java Edition."
                } else if buttons.is_empty() {
                    "After signing in and downloading the game, you can play local worlds offline."
                } else {
                    "Or choose a saved account to keep playing."
                };
                buttons.push(sign_in("Sign in with Microsoft"));
                (vec![words(reason), words(next.to_owned())], buttons)
            }
            Signing::Not if self.verified && self.settings.accounts.is_empty() => {
                let add = Button::new("welcome-offline")
                    .size(ButtonSize::Large)
                    .label("Add an offline account");
                let offline =
                    self.button("welcome-offline", add, style, cx, |launcher, window, cx| {
                        launcher.show_dialog(Open::OfflineAccount, window, cx);
                    });
                (
                    vec![words("Play offline or sign in with Microsoft.".into())],
                    vec![
                        offline.into_any_element(),
                        sign_in("Sign in with Microsoft"),
                    ],
                )
            }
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
                    div()
                        .id("code")
                        .role(Role::Label)
                        .aria_label(code.code.clone())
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
        let title = if again && self.me().member.is_none() {
            "Choose an account"
        } else if again {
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
            .close_button(true)
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(Self::act(cx, |launcher, _, _| launcher.close_dialog()))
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

    /// The first page there is, till someone's signed in.
    pub(super) fn welcome_page(
        &mut self,
        room: f32,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> NavigationPage {
        let has = match &self.signing {
            Signing::Not => 0,
            Signing::Asking => 1,
            Signing::Shown(_) => 2,
            Signing::Entering => 3,
            Signing::Refused(_) => 4,
        };
        // The first there is stands there already; the rest come in.
        let since = match self.first.0 {
            Some((was, since)) if was == has => since,
            before => before.map(|_| Instant::now()),
        };
        self.first.0 = Some((has, since));
        let (come, coming) = match since.filter(|_| motion::animate(cx)) {
            Some(since) => motion::progress(since, motion::ENTER),
            None => (1., false),
        };
        if coming {
            motion::next_frame(window);
        }

        let mut header = self.header("welcome-header", cx);
        if has != 0 {
            let back = Button::new("sign-in-back")
                .size(ButtonSize::Icon)
                .icon("go-previous")
                .label("Back");
            header = header.back(
                self.button("sign-in-back", back, style, cx, |launcher, _, _| {
                    launcher.sign_in_back();
                }),
            );
        }
        let (said, buttons) = self.signing_parts(style, cx);
        let words = match &self.signing {
            Signing::Shown(code) => {
                let size = if room < NARROW { 40. } else { 72. };
                let letters = code.code.chars().map(|letter| letter.to_string());
                div()
                    .child(
                        div()
                            .id("code")
                            .role(Role::Label)
                            .aria_label(code.code.clone())
                            .flex()
                            .justify_center()
                            .gap(px(size * 0.14))
                            .text_size(px(size))
                            .line_height(px(size * 1.17))
                            .font_weight(FontWeight::BOLD)
                            .children(letters),
                    )
                    // The other one is the code again, as a dialog has it.
                    .children(said.into_iter().skip(1))
            }
            _ => {
                let title = "Welcome to Frogspawn";
                div()
                    .child(img(crate::APP_ICON).size(px(104.)))
                    .child(
                        div()
                            .id("welcome")
                            .role(Role::Heading)
                            .aria_level(1)
                            .aria_label(title)
                            .text_size(text::LARGE_TITLE.px())
                            .line_height(text::LARGE_TITLE.line_px())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children(said)
            }
        };
        let inside = div()
            .size_full()
            .px(px(space::XL))
            // As far from the middle as the header is high.
            .pb(px(48.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(28.))
            .text_center()
            .opacity(come)
            .child(words.flex().flex_col().items_center().gap(px(space::L)))
            .children((!buttons.is_empty()).then(|| {
                div()
                    .w(px(BUTTONS))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap(px(space::S))
                    .children(buttons)
            }));
        NavigationPage::new("welcome", "Welcome")
            .header(header)
            .background(style.main)
            .content(inside)
    }

    /// Microsoft wants to know again who they are, before `place` opens.
    #[cfg(target_os = "linux")]
    pub(super) fn signed_out(&mut self) {
        let game = self.game.as_mut().and_then(|game| {
            let new = game.wont_begin();
            new.then(|| (game.id.clone(), game.place.clone()))
        });
        if let Some((id, place)) = game {
            self.stop_signing();
            self.open = Some(Open::Again(id, place));
        }
    }
}

fn actions(buttons: impl IntoIterator<Item = impl IntoElement>) -> AnyElement {
    div()
        .flex()
        .w_full()
        .flex_col()
        .items_center()
        .gap(px(space::S))
        .children(buttons)
        .into_any_element()
}
