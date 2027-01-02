//! The screenshots taken in every installation, and one of them large.

use super::home::{WIDEST, day};
use super::{Launcher, Open, column, page_room};
use crate::screenshots::Screenshot;
use frogspawn_core::guard;
use jiff::Timestamp;
use skaera::widgets::motion::{self, Phase};
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    Button, ButtonSize, Dialog, GridLayout, GridView, Item, NavigationPage, SelectionMode, Spinner,
    StatusPage, Style, Windowing,
};
use skaera::widgets::{
    ContextMenuArea, Menu, MenuButton, MenuItem, Popover, PopoverMenu, picture::Swipe,
};
use skaera::{
    AnyElement, ClipboardItem, Context, FontWeight, Image, ImageFormat, ObjectFit, Window, div,
    img, prelude::*, px,
};
use skaera::{Bounds, KeyDownEvent, Pixels, point, size};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The grid virtualizes tiles. Keep one origin per group in scroll-content
/// coordinates so a jump across many pages can still return to its tile.
pub(super) struct ShotGroup {
    offset: skaera::Point<Pixels>,
    layout: GridLayout,
    tall: f32,
    end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewerPopup {
    Info,
    Delete,
}

// Both confirmation presentations share their commands and safe default.
const CANCEL_ID: &str = "shot-cancel";
const DELETE_ID: &str = "shot-delete";
const CANCEL: &str = "Cancel";
const DELETE: &str = "Delete";
const DELETE_PROMPT: &str = "Delete screenshot?";

#[derive(Clone)]
pub(super) struct Target {
    shot: Screenshot,
    bounds: Bounds<Pixels>,
    confirm: bool,
    keyboard: bool,
    open: bool,
}

fn subtitle(shot: &Screenshot, source: Option<&str>) -> String {
    let (day, time) = stamp(shot);
    [source, Some(day.as_str()), Some(time.as_str())]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn stamp(shot: &Screenshot) -> (String, String) {
    let Ok(at) = Timestamp::try_from(shot.taken) else {
        return ("Unknown date".into(), String::new());
    };
    let mut date = day(at);
    if let Some(first) = date.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    (date, super::home::local_time(at))
}

fn layout(
    shots: &[Screenshot],
    width: f32,
    phone: bool,
) -> Vec<(std::ops::Range<usize>, usize, Option<String>)> {
    let mut rows = Vec::new();
    let mut first = 0;
    let columns = if phone {
        2
    } else {
        (((width + GAP) / (SHOT + GAP)).floor() as usize).max(2)
    };
    for group in shots.chunk_by(|a, b| stamp(a).0 == stamp(b).0) {
        let end = first + group.len();
        let mut heading = Some(stamp(&group[0]).0);
        if phone || shots.len() == 1 {
            rows.push((first..first + 1, 1, heading.take()));
            first += 1;
        }
        if first < end {
            rows.push((first..end, columns, heading));
        }
        first = end;
    }
    rows
}

/// More than any screenshot is, in bytes.
const LARGEST: u64 = 256 << 20;

#[cfg(test)]
pub(super) const DATE_MARKER: u32 = 0x123456;

const SHOT: f32 = 300.;
const GAP: f32 = 14.;
/// The words under one.
const WORDS: f32 = 48.;

impl Launcher {
    pub(super) fn screenshots_page(
        &mut self,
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
                        .narrow(super::breakpoints::switcher_at_foot(room))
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
        let content = self.comes(
            column(
                "screenshots-page",
                &self.shots_scroll,
                side,
                width,
                inside,
                style,
            ),
            style,
        );
        page.scroll(&self.shots_scroll.0).content(
            div()
                .size_full()
                .child(content)
                .children(self.context_shot(style, cx)),
        )
    }

    fn shots_inside(
        &self,
        width: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.shot_groups.borrow_mut().clear();
        let shots: Vec<_> = self.shown_shots().cloned().collect();
        let cursor = self.shots_at.min(shots.len().saturating_sub(1));
        let mut gallery = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(space::M))
            .children(self.shot_choices(self.shots.as_deref().unwrap_or_default(), style, cx));
        if shots.is_empty() {
            return gallery
                .child(
                    StatusPage::new("no-filtered-shots", "No screenshots here")
                        .icon("camera")
                        .description("Choose All to see other installations.")
                        .build(style),
                )
                .into_any_element();
        }
        let single = shots.len() == 1;
        let (content_width, preview_height) = if single {
            let (w, h) = shots[0].dimensions.unwrap_or((16, 9));
            let ratio = w as f32 / h as f32;
            let room = (f32::from(window.page_size().height) - 206.).max(140.);
            let wide = width.min(778.).min(room * ratio).floor().max(1.);
            let tall = (wide / ratio).round().max(1.);
            if !self.phone {
                gallery = gallery.pt(px(((room - tall) * 0.5).max(0.)));
            }
            (wide, tall)
        } else {
            (width, 0.)
        };
        let rows = layout(&shots, width, self.phone);
        let captions: Rc<Vec<_>> = Rc::new(shots.iter().map(|s| self.caption(s)).collect());
        let shots = Rc::new(shots);
        for (range, cols, heading) in rows {
            if let Some(date) = heading.filter(|_| !single) {
                let title = div()
                    .id(("shot-day", range.start))
                    .role(skaera::Role::Heading)
                    .aria_level(2)
                    .aria_label(date.clone())
                    .w_full()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(date);
                // The headless renderer omits text. Give the motion test a visible marker.
                #[cfg(test)]
                let title = title.bg(skaera::rgb(DATE_MARKER));
                gallery = gallery.child(motion::turn_grid_heading(title));
            }
            let wide = ((content_width - GAP * (cols - 1) as f32) / cols as f32).floor();
            let tall = if single {
                preview_height
            } else {
                (wide * 9. / 16.).round()
            };
            let start = range.start;
            let items = shots.clone();
            let words = captions.clone();
            let owner = cx.entity().downgrade();
            let drawn = self.shot_groups.clone();
            let scroll = self.shots_scroll.0.clone();
            let layout = if single {
                GridLayout::fixed(1, wide, tall, 0.)
            } else {
                GridLayout::fixed(cols, wide, tall + WORDS, GAP)
            };
            let muted = style.muted;
            let mut grid = GridView::new(
                format!("shots-{start}"),
                Windowing::in_page(&self.shots_rows, &self.shots_scroll.0),
                range.len(),
                layout,
                move |index, _, _| {
                    let at = start + index;
                    let shot = &items[at];
                    let (name, install) = &words[at];
                    let (date, time) = stamp(shot);
                    let source = install.clone().unwrap_or_default();
                    let label = format!("{name} {source} {date} {time}");
                    let handle = owner.clone();
                    let target = shot.clone();
                    let content = ContextMenuArea::new(("capture", at))
                        .size_full()
                        .on_request(move |req, _, cx| {
                            let _ = handle.update(cx, |app, cx| {
                                let half = point(px(22.), px(22.));
                                let bounds = if app.phone {
                                    Bounds::new(req.position - half, size(px(44.), px(44.)))
                                } else {
                                    app.shot_bounds(at)
                                        .unwrap_or(Bounds::new(req.position, size(px(1.), px(1.))))
                                };
                                app.shot_menu = Some(Target {
                                    shot: target.clone(),
                                    bounds,
                                    confirm: false,
                                    keyboard: req.keyboard,
                                    open: true,
                                });
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .relative()
                                .size_full()
                                .child(
                                    img(if single {
                                        shot.path.clone()
                                    } else {
                                        shot.small.clone()
                                    })
                                    .w_full()
                                    .h(px(tall))
                                    .rounded(px(radius::ROW))
                                    .object_fit(if single {
                                        ObjectFit::Contain
                                    } else {
                                        ObjectFit::Cover
                                    }),
                                )
                                .when(!single, |tile| {
                                    tile.child(
                                        div()
                                            .px(px(4.))
                                            .pt(px(4.))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(text::SECONDARY.px())
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(name.clone()),
                                            )
                                            .child(div().text_color(muted).child(time)),
                                    )
                                    .child(
                                        div()
                                            .px(px(4.))
                                            .text_color(muted)
                                            .text_size(text::SECONDARY.px())
                                            .truncate()
                                            .child(source),
                                    )
                                }),
                        );
                    Item::new(label, content)
                },
            )
            .label("Screenshots")
            .mode(SelectionMode::None)
            .single_click_activate(true)
            .keys(false);
            if range.contains(&cursor) {
                grid = grid
                    .focus(&self.shots_focus)
                    .focus_ring(&self.ring)
                    .cursor(Some(cursor - start));
            }
            let handle = cx.entity().downgrade();
            let grid = grid
                .on_activate(move |at, window, cx| {
                    let _ = handle.update(cx, |app, cx| app.open_shot(start + at, window, cx));
                })
                .build(style, window, cx);
            gallery = gallery.child(div().relative().w(px(content_width)).child(grid).child(
                skaera::widgets::menu::measure_bounds(move |bounds| {
                    drawn.borrow_mut().insert(
                        start,
                        ShotGroup {
                            offset: bounds.origin - scroll.offset(),
                            layout,
                            tall,
                            end: range.end,
                        },
                    );
                }),
            ));
        }
        if single {
            let (name, source) = &captions[0];
            gallery = gallery.child(motion::turn_tile(
                0,
                1,
                div()
                    .debug_selector(|| "shot-caption".into())
                    .w(px(content_width.max(320.).min(width)))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_color(style.muted)
                                    .text_size(text::SECONDARY.px())
                                    .child(subtitle(&shots[0], source.as_deref())),
                            ),
                    )
                    .gap(px(space::S))
                    .child(self.copy_button(&shots[0].path, false, style, cx))
                    .child(
                        self.button(
                            Button::new("expand-shot")
                                .flat()
                                .icon("view-fullscreen")
                                .size(ButtonSize::Icon)
                                .label("Open viewer"),
                            style,
                            cx,
                            |app, w, cx| app.open_shot(0, w, cx),
                        ),
                    ),
            ));
        }
        gallery.into_any_element()
    }

    pub(super) fn shot_bounds(&self, at: usize) -> Option<Bounds<Pixels>> {
        let groups = self.shot_groups.borrow();
        let (&start, group) = groups.range(..=at).next_back()?;
        if at >= group.end {
            return None;
        }
        let (x, width) = group.layout.cell_x(at - start);
        let y = group.layout.cell_y(at - start);
        Some(Bounds::new(
            group.offset + self.shots_scroll.0.offset() + point(px(x), px(y)),
            size(px(width?), px(group.tall)),
        ))
    }

    // Vertical movement follows visual rows even where the column count
    // changes between groups. Only inspect cells on the adjacent row.
    fn adjacent_row(&self, at: usize, up: bool) -> Option<usize> {
        let groups = self.shot_groups.borrow();
        let (&start, group) = groups.range(..=at).next_back()?;
        let row = at - (at - start) % group.layout.columns;
        let target = if up {
            row.checked_sub(1)?
        } else {
            (row + group.layout.columns).min(group.end)
        };
        let (&start, group) = groups.range(..=target).next_back()?;
        let columns = group.layout.columns;
        let row = target - (target - start) % columns;
        let left = self.shot_bounds(at)?.left();
        (row..(row + columns).min(group.end))
            .filter_map(|i| Some((i, (self.shot_bounds(i)?.left() - left).abs())))
            .min_by_key(|(_, distance)| f32::from(*distance) as i32)
            .map(|(i, _)| i)
    }

    fn reveal_shot(&self, window: &Window, animate: bool) {
        let Some(bounds) = self.shot_bounds(self.shots_at) else {
            return;
        };
        let scroll = &self.shots_scroll.0;
        let base = scroll.bounds().top() + scroll.offset().y;
        let foot = if self.phone {
            skaera::widgets::navigation::floating_room(window)
        } else {
            0.
        };
        let top = f32::from(bounds.top() - base);
        let bottom = f32::from(bounds.bottom() - base) + foot;
        if animate {
            skaera::widgets::collections::reveal(scroll, top, bottom);
        } else if let Some(to) = skaera::widgets::collections::reveal_offset(scroll, top, bottom) {
            scroll.set_offset(point(scroll.offset().x, px(to)));
        }
    }

    fn open_shot(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.shot_at(at).map(|s| s.path.clone());
        if let Some(path) = path {
            self.shots_at = at;
            self.viewer_at = at;
            self.heard += 1;
            window.focus(&self.shots_focus);
            self.show_dialog(Open::Screenshot(path), window, cx);
            cx.notify();
        }
    }
    fn jump(&mut self, at: usize, window: &Window) {
        let path = self.shot_at(at).map(|s| s.path.clone());
        if let Some(path) = path {
            self.viewer_at = at;
            // Only settled pages advance the gallery, never a scrub preview.
            self.shots_at = at;
            self.reveal_shot(window, false);
            self.heard += 1;
            self.open = Some(Open::Screenshot(path));
            self.viewer.change();
        }
    }
    // Freeze the currently visible capture before asking which file to delete.
    fn confirm_visible_shot(&mut self, window: &Window) {
        if let Some(index) = self.film.preview() {
            self.film.cancel();
            self.jump(index, window);
        }
        self.shot_pages.rest();
        self.viewer.reveal();
        self.shot_popup = Some(ViewerPopup::Delete);
    }

    fn caption(&self, shot: &Screenshot) -> (String, Option<String>) {
        let name = self
            .one(&shot.of)
            .map_or_else(|| shot.of.clone(), |i| i.name.clone());
        match &shot.world {
            Some(world) => (world.clone(), Some(name)),
            None => (name, None),
        }
    }
    /// Build the visible order when the collection or installation changes.
    pub(super) fn index_shots(&mut self) {
        let shots = self.shots.as_deref().unwrap_or_default();
        let of = self.shots_of.as_ref();
        self.shot_order.clear();
        self.shot_order
            .extend((0..shots.len()).filter(|&i| of.is_none_or(|id| *id == shots[i].of)));
        if let Some(Open::Screenshot(path)) = &self.open {
            self.viewer_at = self.shot_index(path);
            self.shots_at = self.viewer_at;
        }
    }

    fn shown_shots(&self) -> impl ExactSizeIterator<Item = &Screenshot> {
        let shots = self.shots.as_deref().unwrap_or_default();
        self.shot_order.iter().map(|&i| &shots[i])
    }

    fn shot_at(&self, at: usize) -> Option<&Screenshot> {
        self.shots.as_ref()?.get(*self.shot_order.get(at)?)
    }

    fn shot_index(&self, path: &Path) -> usize {
        if self.shot_at(self.viewer_at).is_some_and(|s| s.path == path) {
            return self.viewer_at;
        }
        // The directory changed, or a previous picture is still closing.
        self.shown_shots().position(|s| s.path == path).unwrap_or(0)
    }

    /// All, or one installation's, where more than one has any.
    fn shot_choices(
        &self,
        all: &[Screenshot],
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let has = |id: &str| all.iter().any(|shot| shot.of == id);
        let of: Vec<_> = self
            .all
            .iter()
            .filter(|one| has(&one.id) || self.shots_of.as_ref() == Some(&one.id))
            .collect();
        if of.len() < 2 && self.shots_of.is_none() {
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
                Button::new(button)
                    .size(ButtonSize::Medium)
                    .label(name)
                    .chosen(chosen),
                style,
                cx,
                move |launcher, _, _| {
                    launcher.shots_of = id.clone();
                    launcher.index_shots();
                    launcher.shots_at = 0;
                    launcher.shots_scroll.to_top();
                    launcher.heard += 1;
                },
            )
        });
        Some(motion::turn_grid_heading(Self::filters(
            "shot-sources",
            "Filter by installation",
            choices,
        )))
    }

    fn copy_button(
        &self,
        path: &Path,
        icon: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> skaera::Stateful<skaera::Div> {
        let copied: PathBuf = path.to_owned();
        let copy = Button::new("copy-shot").icon("edit-copy").label("Copy");
        let copy = if icon {
            copy.flat()
                .size(ButtonSize::Icon)
                .when(self.phone, Button::mobile_header)
        } else {
            copy.size(ButtonSize::Medium)
        };
        self.button(copy, style, cx, move |_, _, cx| {
            Self::copy_shot(copied.clone(), cx)
        })
    }

    fn copy_shot(copied: PathBuf, cx: &mut Context<Self>) {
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
    }

    fn cancel_delete(&mut self) {
        self.shot_popup = None;
        if let Some(target) = &mut self.shot_menu {
            target.open = false;
        }
    }

    fn delete_capture(&mut self, shot: &Screenshot, window: &Window, cx: &mut Context<Self>) {
        self.cancel_delete();
        let Some(one) = self.one(&shot.of) else {
            self.fail("Couldn’t delete screenshot", "Installation unavailable", cx);
            return;
        };
        let Some(index) = self.shown_shots().position(|s| s == shot) else {
            self.fail("Couldn’t delete screenshot", "Screenshot changed", cx);
            return;
        };
        if let Err(e) = crate::screenshots::delete(&self.store, one, shot) {
            self.fail("Couldn’t delete screenshot", e, cx);
            return;
        }
        if let Some(all) = &mut self.shots {
            all.retain(|s| s != shot);
            self.index_shots();
        }
        let count = self.shown_shots().count();
        self.shot_groups.borrow_mut().clear();
        self.shots_at =
            (self.shots_at - usize::from(index < self.shots_at)).min(count.saturating_sub(1));
        if matches!(self.open, Some(Open::Screenshot(_))) {
            if count == 0 {
                self.close_dialog();
            } else {
                self.jump(index.min(count - 1), window);
            }
        }
        self.film.reset();
        self.heard += 1;
    }

    fn dismiss_confirmation(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.cancel_delete();
    }

    fn delete_action(shot: Screenshot) -> impl Fn(&mut Self, &mut Window, &mut Context<Self>) {
        move |app, w, cx| app.delete_capture(&shot, w, cx)
    }

    fn confirm_menu(&self, shot: Screenshot, cx: &Context<Self>) -> Menu {
        Menu::new().section(
            Some(DELETE_PROMPT),
            Menu::new()
                .item(
                    MenuItem::new(CANCEL_ID, CANCEL)
                        .default(true)
                        .on_activate(Self::act(cx, Self::dismiss_confirmation)),
                )
                .item(
                    MenuItem::new(DELETE_ID, DELETE)
                        .destructive(true)
                        .on_activate(Self::act(cx, Self::delete_action(shot))),
                ),
        )
    }

    fn confirmation(&self, shot: Screenshot, style: &Style, cx: &Context<Self>) -> Popover {
        let cancel = self.button(
            Button::new(CANCEL_ID).label(CANCEL),
            style,
            cx,
            Self::dismiss_confirmation,
        );
        let delete = self.button(
            Button::new(DELETE_ID).label(DELETE).destructive(),
            style,
            cx,
            Self::delete_action(shot),
        );
        Popover::new("confirm-shot")
            .width(238.)
            .label(DELETE_PROMPT)
            .initial_focus(&self.ring.handle(CANCEL_ID.into(), cx))
            .on_close(Self::act(cx, Self::dismiss_confirmation))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(12.))
                    .gap(px(12.))
                    .items_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(DELETE_PROMPT))
                    .child(div().flex().gap(px(8.)).child(cancel).child(delete)),
            )
    }

    fn context_shot(&self, style: &Style, cx: &Context<Self>) -> Option<AnyElement> {
        let Target {
            shot,
            bounds,
            confirm,
            keyboard,
            open,
        } = self.shot_menu.clone()?;
        if confirm && !self.phone {
            return Some(
                self.confirmation(shot, style, cx)
                    .anchor(bounds)
                    .open(open)
                    .into_any_element(),
            );
        }
        let menu = if confirm {
            self.confirm_menu(shot, cx)
        } else {
            let copy = shot.path.clone();
            let menu = Menu::new().item(
                MenuItem::new("copy-shot", "Copy screenshot")
                    .icon("edit-copy")
                    .on_activate(Self::act(cx, move |_, _, cx| {
                        Self::copy_shot(copy.clone(), cx)
                    })),
            );
            let delete = MenuItem::new("ask-shot", "Delete screenshot")
                .icon("trash")
                .destructive(true);
            if self.phone {
                menu.submenu(delete, self.confirm_menu(shot, cx))
            } else {
                menu.item(delete.on_activate(Self::act(cx, move |app, _, _| {
                    app.shot_menu = Some(Target {
                        shot: shot.clone(),
                        bounds,
                        confirm: true,
                        keyboard,
                        open: true,
                    });
                })))
            }
        };
        let popup = PopoverMenu::new("capture-menu", menu)
            .anchor(bounds)
            .keyboard(keyboard)
            .touch(self.phone)
            .open(open)
            .on_close(Self::act(cx, move |app, _, _| {
                if app.shot_menu.as_ref().is_some_and(|t| t.confirm == confirm) {
                    app.cancel_delete();
                }
            }));
        Some(popup.into_any_element())
    }

    pub(super) fn shot_keys(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tab != super::Tab::Screenshots
            || self.shot_popup.is_some()
            || self.shot_menu.as_ref().is_some_and(|m| m.open)
        {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if let Some(Open::Screenshot(path)) = &self.open {
            let at = self.shot_index(path);
            if key == "left" && Self::back_shortcut(event) {
                self.close_dialog();
                return true;
            }
            let mut modifiers = event.keystroke.modifiers;
            // Shift plus the equals key types + on many keyboards.
            if matches!(key, "=" | "+" | "tab") {
                modifiers.shift = false;
            }
            if modifiers.modified() {
                return false;
            }
            match key {
                "delete" => {
                    self.confirm_visible_shot(window);
                }
                "tab" => {
                    self.viewer.reveal();
                    return false;
                }
                "left" | "right" if !self.viewer.zoomed() => self.jump(
                    if key == "left" {
                        at.saturating_sub(1)
                    } else {
                        at + 1
                    },
                    window,
                ),
                "0" => self.viewer.fit(),
                "=" | "+" => self.viewer.zoom_in(),
                "-" => self.viewer.zoom_out(),
                _ => return false,
            }
            return true;
        }
        let menu = skaera::widgets::menu::context::is_menu_key(&event.keystroke);
        if self.open.is_some()
            || !self.shots_focus.is_focused(window)
            || (!menu && event.keystroke.modifiers.modified())
        {
            return false;
        }
        let count = self.shown_shots().count();
        if count == 0 {
            return false;
        }
        let at = self.shots_at.min(count - 1);
        match key {
            _ if menu || key == "delete" => {
                if event.is_held {
                    return true;
                }
                let Some(shot) = self.shot_at(at).cloned() else {
                    return false;
                };
                let Some(bounds) = self.shot_bounds(at) else {
                    return false;
                };
                self.shot_menu = Some(Target {
                    shot,
                    bounds,
                    confirm: !menu,
                    keyboard: true,
                    open: true,
                });
            }
            "enter" | "space" => self.open_shot(at, window, cx),
            "left" | "right" | "up" | "down" => {
                self.shots_at = match key {
                    "left" => at.saturating_sub(1),
                    "right" => (at + 1).min(count - 1),
                    _ => self.adjacent_row(at, key == "up").unwrap_or(at),
                };
                self.reveal_shot(window, cx.animations_enabled());
                self.heard += 1;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn screenshot_dialog(
        &self,
        path: &Path,
        phase: Phase,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = self.shot_index(path);
        let count = self.shot_order.len();
        let preview = self.film.preview().filter(|&i| i < count && i != at);
        let Some(shot) = self.shot_at(preview.unwrap_or(at)) else {
            return Dialog::new("missing-shot")
                .title("Screenshot unavailable")
                .close_button(true)
                .on_close(Self::act(cx, |app, _, _| app.close_dialog()))
                .into_any_element();
        };
        let style = &Style::for_scheme(style.font.clone(), false, style.accent_rgb())
            .with_high_contrast(style.high_contrast)
            .translucent_highlights();
        let (name, source) = self.caption(shot);
        let detail = subtitle(shot, source.as_deref());
        let zoomed = self.viewer.zoomed();
        let zoom = self.button(
            Button::new("zoom-shot")
                .flat()
                .size(ButtonSize::Icon)
                .icon(if zoomed {
                    "view-restore"
                } else {
                    "view-fullscreen"
                })
                .label(if zoomed { "Fit" } else { "Zoom in" })
                .when(self.phone, Button::mobile_header),
            style,
            cx,
            |app, _, _| app.viewer.toggle(),
        );
        let trash = MenuButton::new("trash-shot")
            .touch(self.phone)
            .icon("trash")
            .label("Delete screenshot")
            .focus_ring(&self.ring)
            .open(self.shot_popup == Some(ViewerPopup::Delete))
            .on_toggle(cx.listener(|app, open: &bool, window, cx| {
                if *open {
                    app.confirm_visible_shot(window);
                } else {
                    app.shot_popup = None;
                }
                cx.notify();
            }));
        let trash = if self.phone {
            trash
                .mobile_header()
                .menu(self.confirm_menu(shot.clone(), cx))
        } else {
            trash.popover(self.confirmation(shot.clone(), style, cx))
        };
        let trash = trash.build(style, window, cx);
        let title = div()
            .debug_selector(|| "shot-title".into())
            .min_w_0()
            .when(self.phone, |d| d.flex_1())
            .child(
                div()
                    .when(self.phone, |d| d.truncate())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .when(self.phone, |d| d.truncate())
                    .text_size(text::SECONDARY.px())
                    .text_color(style.muted)
                    .child(detail),
            );
        let (middle, info) = if self.phone {
            (title, None)
        } else {
            let info = MenuButton::new("info-shot")
                .touch(self.phone)
                .icon("help-about")
                .label("Screenshot information")
                .focus_ring(&self.ring)
                .open(self.shot_popup == Some(ViewerPopup::Info))
                .on_toggle(cx.listener(|app, open: &bool, _, cx| {
                    app.viewer.reveal();
                    app.shot_popup = open.then_some(ViewerPopup::Info);
                    cx.notify();
                }))
                .popover(
                    Popover::new("shot-info")
                        .width(260.)
                        .label("Screenshot information")
                        .child(title),
                )
                .build(style, window, cx);
            (div().flex_1(), Some(info))
        };
        let owner = cx.entity().downgrade();
        let origin = self.shot_bounds(at);
        let frame = self
            .viewer
            .frame(phase, origin, shot.dimensions, [0., 0.], window, cx);
        let bounds = frame.bounds;
        let small = shot.small.clone();
        let radius = frame.radius;
        let picture = img(if preview.is_some() {
            small.clone()
        } else {
            path.to_owned()
        })
        .size_full()
        .rounded(radius)
        .object_fit(ObjectFit::Cover)
        .decode_size(window.viewport_size())
        .with_loading(move || {
            img(small.clone())
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        })
        .loading_after(std::time::Duration::ZERO);
        let image = self
            .viewer
            .immersive_surface(picture, move |swipe, w, cx| {
                let _ = owner.update(cx, |app, cx| {
                    match swipe {
                        Swipe::Next => app.jump(at + 1, w),
                        Swipe::Previous => app.jump(at.saturating_sub(1), w),
                        Swipe::Dismiss => app.close_dialog(),
                    }
                    cx.notify();
                });
            })
            .debug_selector(|| "shot-image".into())
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height);
        // At fit the same pager used in Quick View owns horizontal touch
        // motion. Zoom keeps both axes for panning. The strip sits outside
        // the pager so a filmstrip drag never turns the page as well.
        let image = if zoomed || self.film.busy() || phase.leaving || count < 2 {
            self.shot_pages.rest();
            image.into_any_element()
        } else {
            self.shot_pages.ends(Some(at), Some(count - 1 - at));
            let owner = cx.entity().downgrade();
            let mut pages = skaera::widgets::Pager::new("shot-pages", &self.shot_pages)
                .page(0, div().size_full().relative().child(image))
                .on_turn(move |&by, w, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        if matches!(app.open, Some(Open::Screenshot(_))) && !app.viewer.zoomed() {
                            app.jump(at.saturating_add_signed(by as isize), w);
                            cx.notify();
                        }
                    });
                });
            for by in self.shot_pages.in_sight(1).filter(|&by| by != 0) {
                let Some(item) = at
                    .checked_add_signed(by as isize)
                    .and_then(|i| self.shot_at(i))
                else {
                    continue;
                };
                let rect = self
                    .viewer
                    .frame(phase, None, item.dimensions, [0., 0.], window, cx)
                    .bounds;
                pages = pages.page(
                    by,
                    img(item.small.clone())
                        .absolute()
                        .left(rect.left())
                        .top(rect.top())
                        .w(rect.size.width)
                        .h(rect.size.height)
                        .rounded(radius)
                        .object_fit(ObjectFit::Contain),
                );
            }
            pages.build(window).into_any_element()
        };
        let chrome = frame.controls > 0. || !self.viewer.immersive() || self.shot_popup.is_some();
        let strip = (chrome && count > 1).then(|| {
            let owner = cx.entity().downgrade();
            self.film.build(
                at,
                count,
                self.phone,
                style,
                &self.ring,
                |i| {
                    let item = self.shot_at(i).expect("filmstrip index within collection");
                    let (name, _) = self.caption(item);
                    skaera::widgets::filmstrip::Tile {
                        label: format!("{name}, screenshot {} of {count}", i + 1),
                        thumbnail: img(item.small.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element(),
                        duration: None,
                    }
                },
                move |i, w, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        app.jump(i, w);
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        });
        Dialog::new("screenshot")
            .media_viewer()
            .palette(style)
            .label("Screenshot viewer")
            .phase(phase)
            .focus_ring(&self.ring)
            .on_close(Self::act(cx, |app, _, _| app.close_dialog()))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(image)
                    .children(chrome.then(|| {
                        let bar = if self.phone {
                            div().bg(style.main)
                        } else {
                            skaera::widgets::picture::toolbar(style)
                        };
                        bar.absolute()
                            .top_0()
                            .w_full()
                            .opacity(frame.controls)
                            .h(px(60.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .flex_none()
                            .gap(px(4.))
                            .child(
                                div().flex().flex_none().w(px(48.)).child(
                                    skaera::widgets::window::close_button(
                                        "close-shot",
                                        skaera::widgets::window::Look {
                                            touch: self.phone,
                                            lit: self.shot_popup.is_some(),
                                            still: false,
                                        },
                                        style,
                                    )
                                    .aria_label("Close viewer")
                                    .on_click(cx.listener(
                                        |app, _, _, cx| {
                                            app.close_dialog();
                                            cx.notify();
                                        },
                                    )),
                                ),
                            )
                            .child(middle)
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .when(self.phone, |d| d.w(px(100.)))
                                    .justify_end()
                                    .children(info)
                                    .child(self.copy_button(&shot.path, true, style, cx))
                                    .when(!self.phone, |bar| bar.child(zoom))
                                    .child(trash),
                            )
                    }))
                    .children(strip.map(|rail| {
                        let bar = if self.phone {
                            div().bg(style.main).bottom_0()
                        } else {
                            div().bottom(px(space::L)).px(px(space::M))
                        };
                        bar.absolute().w_full().opacity(frame.controls).child(rail)
                    })),
            )
            .into_any_element()
    }
}
