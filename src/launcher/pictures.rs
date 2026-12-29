//! The screenshots taken in every installation, and one of them large.

use super::home::{WIDEST, day};
use super::{Launcher, Open, column, page_room};
use crate::screenshots::Screenshot;
use frogspawn_core::guard;
use jiff::Timestamp;
use skaera::widgets::motion::Phase;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    Button, ButtonSize, Dialog, GridLayout, GridView, Item, NavigationPage, SelectionMode, Spinner,
    StatusPage, Style, Windowing,
};
use skaera::{
    AnyElement, ClipboardItem, Context, FontWeight, Image, ImageFormat, ObjectFit, Window, div,
    img, prelude::*, px,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// More than any screenshot is, in bytes.
const LARGEST: u64 = 256 << 20;

const SHOT: f32 = 300.;
const GAP: f32 = 14.;
/// The words under one.
const WORDS: f32 = 26.;

impl Launcher {
    pub(super) fn screenshots_page(
        &self,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let page = self.tab_page("screenshots", room, style, window, cx);
        let Some(all) = &self.shots else {
            return page.content(
                self.comes(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Spinner::new("looking", 24., style.muted).label("Finding screenshots"),
                        ),
                    style,
                ),
            );
        };
        if all.is_empty() {
            return page.content(
                self.comes(
                    StatusPage::new("no-screenshots", "No screenshots yet")
                        .icon("camera")
                        .description("Press F2 while you play.")
                        .narrow(room < 550.)
                        .build(style),
                    style,
                ),
            );
        }
        let (side, width) = page_room(room, WIDEST);
        let same = self.same_near(&self.shots_scroll, style);
        let inside = Self::still(
            cx,
            "screenshots-page-still",
            same,
            move |launcher, style, window, cx| launcher.shots_inside(width, style, window, cx),
        );
        page.scroll(&self.shots_scroll.0).content(self.comes(
            column(
                "screenshots-page",
                &self.shots_scroll,
                side,
                width,
                inside,
                style,
            ),
            style,
        ))
    }

    fn shots_inside(
        &self,
        width: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown: Rc<Vec<(Screenshot, String)>> = Rc::new(
            self.shown_shots()
                .map(|shot| (shot.clone(), self.shot_words(shot)))
                .collect(),
        );
        let across = ((width + GAP) / (SHOT + GAP)).floor().max(1.);
        let wide = ((width - GAP * (across - 1.)) / across).floor();
        let tall = (wide * 10. / 16.).round();
        let (muted, items, opened) = (style.muted, shown.clone(), shown.clone());
        let launcher = cx.entity().downgrade();
        let moved = launcher.clone();
        let grid = GridView::new(
            "screenshots",
            Windowing::in_page(&self.shots_rows, &self.shots_scroll.0),
            shown.len(),
            GridLayout::fixed(across as usize, wide, tall + WORDS, GAP),
            move |at, _, _| {
                let (shot, words) = &items[at];
                let content = div()
                    .size_full()
                    .child(
                        img(shot.small.clone())
                            .w_full()
                            .h(px(tall))
                            .rounded(px(radius::ROW))
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(
                        div()
                            .px(px(space::XS))
                            .h(px(WORDS))
                            .line_height(px(WORDS))
                            .text_size(text::SECONDARY.px())
                            .font_weight(FontWeight::NORMAL)
                            .text_color(muted)
                            .truncate()
                            .child(words.clone()),
                    );
                Item::new(words.clone(), content)
            },
        )
        .label("Screenshots")
        .mode(SelectionMode::None)
        .single_click_activate(true)
        .cursor(Some(self.shots_at.min(shown.len().saturating_sub(1))))
        .focus(&self.shots_focus)
        .focus_ring(&self.ring)
        .on_select(move |change, _, cx| {
            let Some(at) = change.cursor() else {
                return;
            };
            let _ = moved.update(cx, |launcher, cx| {
                launcher.shots_at = at;
                cx.notify();
            });
        })
        .on_activate(move |at, window, cx| {
            let Some((shot, _)) = opened.get(at) else {
                return;
            };
            let _ = launcher.update(cx, |launcher, cx| {
                launcher.show_dialog(Open::Screenshot(shot.path.clone()), window, cx);
                cx.notify();
            });
        })
        .build(style, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(space::M))
            .children(self.shot_choices(self.shots.as_deref().unwrap_or_default(), style, cx))
            .child(grid)
            .into_any_element()
    }

    /// Those shown: all, or one installation's.
    fn shown_shots(&self) -> impl Iterator<Item = &Screenshot> {
        let of = self.shots_of.as_ref();
        let all = self.shots.iter().flatten();
        all.filter(move |shot| of.is_none_or(|of| *of == shot.of))
    }

    /// "My Minecraft, yesterday".
    fn shot_words(&self, shot: &Screenshot) -> String {
        let name = self.one(&shot.of).map_or("", |one| one.name.as_str());
        match Timestamp::try_from(shot.taken) {
            Ok(taken) => format!("{name}, {}", day(taken)),
            Err(_) => name.to_owned(),
        }
    }

    /// All, or one installation's, where more than one has any.
    fn shot_choices(
        &self,
        all: &[Screenshot],
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let has = |id: &str| all.iter().any(|shot| shot.of == id);
        let of: Vec<_> = self.all.iter().filter(|one| has(&one.id)).collect();
        if of.len() < 2 {
            return None;
        }
        let each = of
            .iter()
            .map(|one| (Some(one.id.clone()), one.name.clone()));
        let every = std::iter::once((None, "All".to_owned()));
        let choices = every.chain(each).map(|(id, name)| {
            let button = format!("shots-of-{}", id.as_deref().unwrap_or_default());
            let chosen = self.shots_of == id;
            self.button(
                button.clone(),
                Button::new(button)
                    .size(ButtonSize::Medium)
                    .label(name)
                    .chosen(chosen),
                style,
                cx,
                move |launcher, _, _| launcher.shots_of = id.clone(),
            )
        });
        Some(div().flex().flex_wrap().gap(px(space::S)).children(choices))
    }

    /// One, as large as the window has room for.
    pub(super) fn screenshot_dialog(
        &self,
        path: &Path,
        phase: Phase,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shown: Vec<&Screenshot> = self.shown_shots().collect();
        let at = shown.iter().position(|shot| shot.path == path);
        let title = at.map(|at| self.shot_words(shown[at])).unwrap_or_default();
        let step = |by: isize, id: &'static str, icon: &'static str, label: &'static str| {
            let to = at.and_then(|at| at.checked_add_signed(by));
            let to = to
                .and_then(|to| shown.get(to))
                .map(|shot| shot.path.clone());
            let button = Button::new(id)
                .flat()
                .size(ButtonSize::Icon)
                .icon(icon)
                .label(label)
                .disabled(to.is_none());
            self.button(id, button, style, cx, move |launcher, _, _| {
                if let Some(to) = &to {
                    launcher.open = Some(Open::Screenshot(to.clone()));
                }
            })
        };
        let copied: PathBuf = path.to_owned();
        let copy = Button::new("copy-shot")
            .flat()
            .size(ButtonSize::Icon)
            .icon("edit-copy")
            .label("Copy");
        let copy = self.button("copy-shot", copy, style, cx, move |_, _, cx| {
            let copied = copied.clone();
            let read = cx.background_spawn(async move {
                // The game can put anything there.
                let folder = copied.parent().unwrap_or(&copied);
                guard::read(folder, &copied, LARGEST)
            });
            cx.spawn(async move |launcher, cx| {
                let read = read.await;
                launcher.update(cx, |launcher, cx| match read {
                    Ok(bytes) => {
                        let image = Image::from_bytes(ImageFormat::Png, bytes);
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        launcher.say("Copied", cx);
                    }
                    Err(error) => launcher.fail("It couldn’t be copied", error, cx),
                })
            })
            .detach();
        });
        let room = window.viewport_size();
        let wide = (f32::from(room.width) - 96.).clamp(280., 1000.);
        let tall = (wide * 9. / 16.).min(f32::from(room.height) - 190.);
        Dialog::new("screenshot")
            .title(title)
            .header_start(step(-1, "shot-before", "go-previous", "Previous"))
            .header_start(step(1, "shot-after", "go-next", "Next"))
            .header_end(copy)
            .close_button(true)
            .content_width(wide)
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(Self::act(cx, |launcher, _, _| launcher.close_dialog()))
            .child(
                img(path.to_owned())
                    .w_full()
                    .h(px(tall))
                    .rounded(px(radius::ROW))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    }
}
