//! Signing in with Microsoft: on the first page there is, and in a dialog
//! after that.

use super::{Launcher, Open};
use crate::settings::Account;
use crate::work::Ask;
use frogspawn_core::fetch::Progress;
use frogspawn_core::signin::{Code, Refused};
use skaera::widgets::motion::Phase;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{Button, ButtonSize, Dialog, NavigationPage, Spinner, Style};
use skaera::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, Role, Window, div, prelude::*, px,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;

const GET_IT: &str = "https://www.minecraft.net/store/minecraft-java-bedrock-edition-pc";
/// From this wide, the first page has its picture beside its words.
const BESIDE: f32 = 720.;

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
        };
        let parts: Vec<AnyElement> = match &self.signing {
            Signing::Not => vec![
                words("You need an account that owns Minecraft: Java Edition.".to_owned()),
                actions([sign_in("Sign in with Microsoft")]),
            ],
            Signing::Asking => vec![waiting("Getting a code from Microsoft")],
            Signing::Entering => vec![waiting("Signing in")],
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
                vec![
                    // nothing-custom: block, a code to read from across a room.
                    div()
                        .id("code")
                        .role(Role::Label)
                        .aria_label(code.code.clone())
                        .p(px(space::L))
                        .rounded(px(radius::ROW))
                        .bg(style.inset)
                        .flex()
                        .justify_center()
                        .text_size(text::LARGE_TITLE.px())
                        .line_height(text::LARGE_TITLE.line_px())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(code.code.clone())
                        .into_any_element(),
                    words("Enter this code on Microsoft’s page.".to_owned()),
                    actions([open, copy]),
                ]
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
                    buttons.push(self.button("get-minecraft", get, style, cx, |_, _, cx| {
                        cx.open_url(GET_IT);
                    }));
                }
                vec![words(why.to_string()), actions(buttons)]
            }
        };
        div().flex().flex_col().gap(px(space::L)).children(parts)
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

    /// The first page there is: who plays.
    pub(super) fn welcome_page(
        &self,
        room: f32,
        style: &Style,
        cx: &Context<Self>,
    ) -> NavigationPage {
        let beside = room >= BESIDE;
        let art = div()
            .relative()
            .overflow_hidden()
            .child(super::home::picture(crate::blocks::free(&[]), 0.));
        let words = div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(space::L))
            .px(px(if beside { 48. } else { 24. }))
            .child(
                div()
                    .id("welcome")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label("Welcome")
                    .text_size(text::LARGE_TITLE.px())
                    .line_height(text::LARGE_TITLE.line_px())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Welcome"),
            )
            .child(self.signing_view(style, cx));
        let header = self.header("welcome-header", cx);
        let inside = match beside {
            true => div()
                .size_full()
                .flex()
                .child(art.w(px(room * 0.52)).h_full())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(words.pb(px(46.))),
                ),
            false => div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(art.w_full().h(px(180.)).flex_none())
                .child(words),
        };
        NavigationPage::new("welcome", "Welcome")
            // It has its own, so the picture can reach the top.
            .no_header()
            .background(style.main)
            .content(inside)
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
