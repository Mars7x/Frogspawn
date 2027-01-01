//! Mods, resource packs, shaders and mod packs: those an installation has,
//! and the pages to find more on.

use super::home::{WIDEST, bold_title, small};
use super::{Launcher, Open, Page, Pane, column, page_room};
use crate::finds::{About, Newer, Outcome, Results, Task};
use crate::holds::{Change, Holds};
use crate::work::{Ask, Stopped, Wanted};
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::Installation;
use frogspawn_core::loader::Kind;
use frogspawn_core::modrinth::{self, Hit, PAGE, Search, Sort};
use frogspawn_core::mods::{Added, needed_by, turned};
use frogspawn_core::version::is_snapshot;
use skaera::widgets::icons::icon;
use skaera::widgets::motion::{self, OpeningRows, Places, reveal_still};
use skaera::widgets::preferences::{parted, row_grip};
use skaera::widgets::progress::FINISH;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    ActionRow, Banner, BannerKind, Button, ButtonSize, Fitting, LazyLayout, Menu, MenuButton,
    MenuItem, NavigationPage, PictureCard, PreferencesGroup, ProgressBar, SearchEntry, Spinner,
    StatusPage, Style, Switch, Toggle, ToggleGroup,
};
use skaera::{
    AnyElement, Context, Div, ElementId, FileType, FontWeight, ObjectFit, PathPromptOptions,
    Window, div, img, prelude::*, px,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long after the last letter typed it's looked for.
const TYPING: Duration = Duration::from_millis(250);
const TILE: f32 = 400.;
const GAP: f32 = 10.;
/// About how tall a row of them is, with the space under it.
const TILE_ROW: f32 = 97.;
/// How large a mod's picture is, beside its name.
const ICON: f32 = 64.;
/// About how high a row with a mod or a world is, with the line under it.
const LARGE_ROW: f32 = 61.;

/// What to look for, and what Modrinth calls it.
const ABOUT: [(&str, Option<&str>); 9] = [
    ("All", None),
    ("Faster game", Some("optimization")),
    ("Handy", Some("utility")),
    ("Better looks", Some("decoration")),
    ("New lands", Some("worldgen")),
    ("Creatures", Some("mobs")),
    ("Adventure", Some("adventure")),
    ("Magic", Some("magic")),
    ("Machines", Some("technology")),
];
const SORTS: [(&str, Sort); 3] = [
    ("Mods", Sort::Mod),
    ("Resource packs", Sort::Textures),
    ("Shaders", Sort::Shaders),
];

/// Something being downloaded, or that couldn't be.
pub(super) struct Job {
    pub number: u64,
    /// The installation it's for. A pack has none till it's known.
    pub of: Option<String>,
    /// The project it's putting in, if that's what it does.
    pub project: Option<String>,
    pub name: String,
    pub progress: Arc<Progress>,
    pub failed: Option<String>,
    /// To try again with: a change, or a pack to make one from.
    pub task: Option<Task>,
    pub wanted: Option<Wanted>,
}

/// Something that's in by now, for its bar.
pub(super) struct Arrived {
    of: String,
    project: String,
    since: Instant,
}

/// The longest its bar waits for the mods to be read again.
const PATIENCE: f32 = 4.;

/// What's looked for, and what was found.
#[derive(Default)]
pub(super) struct Finds {
    sort: Option<Sort>,
    about: Option<&'static str>,
    asked: Option<Search>,
    results: Option<Result<Results, String>>,
    more: bool,
}

/// How the keyless rows of an installation are known: by their file.
pub(super) fn key_of(added: &Added) -> String {
    match added.project() {
        Some(project) => project.to_owned(),
        None => by_file(added),
    }
}

fn by_file(added: &Added) -> String {
    format!("file:{}", added.file)
}

/// `pane` with what there is to say of the installation `of` over it, `gap`
/// apart. What's new to say opens, and what no longer is closes.
pub(super) fn told(
    of: &str,
    news: impl IntoIterator<Item = (&'static str, AnyElement)>,
    gap: f32,
    pane: Div,
) -> Div {
    let rows = OpeningRows::new(ElementId::Name(format!("news-{of}").into()));
    // The room under it opens and closes with it.
    let rows = news.into_iter().fold(rows, |rows, (kind, news)| {
        rows.row(kind, div().pb(px(gap)).child(news))
    });
    let pane = pane.debug_selector(|| "under-news".into());
    div().flex().flex_col().child(rows).child(pane)
}

impl Launcher {
    pub(super) fn holds_of(&self, id: &str) -> &Holds {
        static NONE: std::sync::LazyLock<Holds> = std::sync::LazyLock::new(Holds::default);
        self.holds.get(id).unwrap_or(&NONE)
    }

    pub(super) fn has(&self, id: &str, project: &str) -> Option<&Added> {
        let mods = &self.holds_of(id).mods;
        // Another of the same project is known by its file.
        mods.iter()
            .find(|added| key_of(added) == project)
            .or_else(|| mods.iter().find(|added| by_file(added) == project))
    }

    /// What one is known by among those `id` has.
    pub(super) fn key_among(&self, id: &str, added: &Added) -> String {
        let key = key_of(added);
        match self.has(id, &key) {
            Some(first) if first.file != added.file => by_file(added),
            _ => key,
        }
    }

    fn job(&self, of: Option<&str>, project: &str) -> Option<&Job> {
        let mut jobs = self.jobs.iter();
        jobs.find(|job| {
            (of.is_none() || job.of.as_deref() == of) && job.project.as_deref() == Some(project)
        })
    }

    /// Those whose bar has been to its end say they're added.
    pub(super) fn settle(&mut self, cx: &Context<Self>) {
        let finish = if motion::animate(cx) { FINISH } else { 0. };
        let mut arrived = std::mem::take(&mut self.arrived);
        arrived.retain(|one| {
            let waited = motion::elapsed(one.since).as_secs_f32();
            let there = self.has(&one.of, &one.project).is_some();
            waited < if there { finish } else { PATIENCE }
        });
        self.arrived = arrived;
    }

    /// Whether something about `id` is being changed.
    pub(super) fn busy(&self, id: &str) -> bool {
        let mut jobs = self.jobs.iter();
        self.copying.contains_key(id)
            || self.changes.iter().any(|(source, changes)| {
                changes.iter().any(|change| {
                    change
                        .destination
                        .as_ref()
                        .is_some_and(|to| source == id || to == id)
                })
            })
            || jobs.any(|job| job.of.as_deref() == Some(id) && job.failed.is_none())
    }

    /// Starts a change to the mods of `one`, called `name` in the downloads.
    pub(super) fn begin(
        &mut self,
        one: &Installation,
        name: String,
        task: Task,
        cx: &mut Context<Self>,
    ) {
        if self.plays(&one.id) || self.getting.contains_key(&one.id) {
            self.can_change(&one.id, cx);
            return;
        }
        let project = match &task {
            Task::Add { project, .. } => Some(project.clone()),
            _ => None,
        };
        self.jobs.retain(|job| {
            job.of.as_ref() != Some(&one.id) || job.project != project || job.failed.is_none()
        });
        self.last_job += 1;
        let progress = Arc::new(Progress::default());
        self.jobs.push(Job {
            number: self.last_job,
            of: Some(one.id.clone()),
            project,
            name,
            progress: progress.clone(),
            failed: None,
            wanted: None,
            task: Some(task.clone()),
        });
        let keep = self.settings.keep;
        self.ask(Ask::Task(self.last_job, one.clone(), task, keep, progress));
        self.watch(cx);
    }

    pub(super) fn begin_pack(
        &mut self,
        project: Option<String>,
        wanted: Wanted,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let of = match &wanted {
            Wanted::Rest(one) => Some(one.id.clone()),
            _ => None,
        };
        self.jobs.retain(|job| {
            let same = job.wanted.is_some()
                && (project.is_some() && job.project == project || of.is_some() && job.of == of);
            !same || job.failed.is_none()
        });
        self.last_job += 1;
        let progress = Arc::new(Progress::default());
        self.jobs.push(Job {
            number: self.last_job,
            of: of.clone(),
            project,
            name,
            progress: progress.clone(),
            failed: None,
            task: None,
            wanted: Some(wanted.clone()),
        });
        if let Some(of) = of {
            self.stopped.remove(&of);
            self.getting.insert(of, progress.clone());
        }
        self.ask(Ask::Pack(self.last_job, wanted, progress));
        self.watch(cx);
    }

    /// Tries what failed again.
    pub(super) fn again(&mut self, number: u64, cx: &mut Context<Self>) {
        let Some(at) = self.jobs.iter().position(|job| job.number == number) else {
            return;
        };
        // A game that was cancelled may still be on its way out.
        if let Some(id) = self.jobs[at]
            .of
            .clone()
            .filter(|id| self.plays(id) || self.getting.contains_key(id))
        {
            self.can_change(&id, cx);
            return;
        }
        let job = self.jobs.remove(at);
        let one = job.of.as_deref().and_then(|id| self.one(id)).cloned();
        match (one, job.task, job.wanted) {
            (Some(one), Some(task), _) => self.begin(&one, job.name, task, cx),
            // Begun already: the rest of it.
            (Some(one), None, _) => {
                self.begin_pack(job.project, Wanted::Rest(one), job.name, cx);
            }
            // Begun, and deleted since.
            (None, None, Some(Wanted::Rest(_))) => {}
            (None, None, Some(wanted)) => self.begin_pack(job.project, wanted, job.name, cx),
            _ => {}
        }
    }

    /// A pack's installation is there: its files come next.
    pub(super) fn made(&mut self, number: u64, one: Installation, window: &mut Window) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.number == number) {
            job.of = Some(one.id.clone());
            self.getting.insert(one.id.clone(), job.progress.clone());
            self.all.insert(0, one);
            self.show_top(window);
        }
    }

    /// An installation is as `now` has it. Only what a change is of: its name
    /// may be another by now.
    pub(super) fn stands(&mut self, now: Installation) {
        if let Some(one) = self.all.iter_mut().find(|one| one.id == now.id) {
            one.version = now.version;
            // It may have been told to stop waiting meanwhile.
            one.wants.take_if(|wanted| *wanted == one.version);
            one.loader = now.loader;
            one.pack = now.pack;
            one.shared = now.shared;
            one.coming = now.coming;
        }
    }

    pub(super) fn tasked(
        &mut self,
        number: u64,
        outcome: Result<Outcome, Stopped>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.jobs.iter().position(|job| job.number == number) else {
            return;
        };
        let pack = self.jobs[at].task.is_none();
        match outcome {
            Ok(Outcome::Done(now)) => {
                let job = self.jobs.remove(at);
                let id = now.id.clone();
                if let (Some(of), Some(project)) = (job.of.clone(), job.project.clone()) {
                    self.arrived.push(Arrived {
                        of,
                        project,
                        since: motion::now(),
                    });
                    self.watch(cx);
                }
                self.stands(now);
                if pack {
                    self.getting.remove(&id);
                    self.say(format!("{} is ready to play", job.name), cx);
                    self.tell_of(job.name, window, cx);
                }
                // It was kept as it was when the change began: a new name or
                // more memory given since is kept as well.
                self.change(&id, cx, |_| {});
                self.newer.remove(&id);
                self.look_at(&id);
                if !matches!(job.task, Some(Task::Add { .. })) {
                    self.look_for_newer(&id);
                }
                self.go_on_playing(number, window, cx);
            }
            Ok(Outcome::Clash(with)) => {
                let job = self.jobs.remove(at);
                if let (
                    Some(of),
                    Some(Task::Add {
                        project,
                        sort,
                        release_id,
                        ..
                    }),
                ) = (job.of, job.task)
                {
                    let open = Open::Clash {
                        release_id,
                        of,
                        project,
                        sort,
                        name: job.name,
                        with: Box::new(with),
                    };
                    self.show_next(open, window, cx);
                }
            }
            Err(None) => {
                self.then_play.take_if(|(job, ..)| *job == number);
                let job = self.jobs.remove(at);
                if let Some(id) = job.of.as_ref().filter(|_| !pack) {
                    self.change(id, cx, |_| {});
                }
                // A pack's installation stays, to go on with.
                if let Some(id) = job.of.filter(|_| pack) {
                    self.getting.remove(&id);
                    // With a new name given since, as below.
                    self.change(&id, cx, |_| {});
                    self.stopped.insert(id, "You stopped it".to_owned());
                }
            }
            Err(Some(why)) => {
                self.then_play.take_if(|(job, ..)| *job == number);
                let job = &mut self.jobs[at];
                job.failed = Some(why.clone());
                let name = job.name.clone();
                if let Some(id) = self.jobs[at].of.clone() {
                    self.change(&id, cx, |_| {});
                }
                let job = &self.jobs[at];
                if let Some(id) = job.of.clone().filter(|_| pack) {
                    self.getting.remove(&id);
                    self.stopped.insert(id, why.clone());
                }
                let what = match pack || job.project.is_some() {
                    true => format!("{name} couldn’t be downloaded"),
                    false => "The mods couldn’t be changed".to_owned(),
                };
                self.fail(what, why, cx);
            }
        }
    }

    /// Whether anything in `id` has something newer, asked once till it
    /// changes.
    pub(super) fn look_for_newer(&mut self, id: &str) {
        let Some(one) = self.one(id).cloned() else {
            return;
        };
        if self.holds_of(id).mods.is_empty() && one.pack.is_none() {
            return;
        }
        self.newer.entry(id.to_owned()).or_insert(None);
        self.ask(Ask::Newer(one));
    }

    pub(super) fn want_pictures(&mut self, urls: impl IntoIterator<Item = String>) {
        let mut new = Vec::new();
        for url in urls {
            // Not known yet, and asked for once.
            if !self.pictures.contains_key(&url) {
                self.pictures.insert(url.clone(), None);
                new.push(url);
            }
        }
        if !new.is_empty() {
            self.ask(Ask::Pictures(new));
        }
    }

    // ---- finding

    /// Opens the page that finds things for `id`, or packs.
    pub(super) fn browse(
        &mut self,
        id: Option<String>,
        sort: Sort,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finds = Finds {
            sort: Some(sort),
            ..Finds::default()
        };
        self.words.update(cx, |words, cx| words.clear(cx));
        self.browse_scroll.to_top();
        self.go(id.map_or(Page::Packs, Page::Browse), window, cx);
        if !window.types_on_screen() {
            window.focus(&skaera::Focusable::focus_handle(&self.words, cx));
        }
        self.seek(false, cx);
    }

    /// What's to be looked for now.
    fn sought(&self, cx: &Context<Self>) -> Option<Search> {
        let one = self.pages.iter().rev().find_map(|page| match page {
            Page::Browse(id) => Some(self.one(id)),
            Page::Packs => Some(None),
            _ => None,
        })?;
        let sort = self.finds.sort?;
        let any: Vec<&'static str> = Kind::ALL.iter().map(|kind| kind.id()).collect();
        Some(Search {
            sort,
            words: self.words.read(cx).text().trim().to_owned(),
            about: self.finds.about,
            game: one.map(|one| one.version.clone()),
            loaders: match (sort, one.and_then(|one| one.loader.as_ref())) {
                (Sort::Mod, Some(loader)) => loader.kind.runs().to_vec(),
                (Sort::Mod | Sort::Pack, _) => any,
                _ => Vec::new(),
            },
            skip: 0,
        })
    }

    /// Looks for what's typed and chosen, once `typing` stops.
    pub(super) fn seek(&mut self, typing: bool, cx: &mut Context<Self>) {
        let Some(search) = self.sought(cx) else {
            return;
        };
        if self.finds.asked.as_ref() == Some(&search) {
            return;
        }
        self.finds.asked = Some(search.clone());
        self.finds.more = false;
        if !typing {
            self.ask(Ask::Search(search));
            return;
        }
        cx.spawn(async move |launcher, cx| {
            cx.background_executor().timer(TYPING).await;
            let _ = launcher.update(cx, |launcher, _| {
                if launcher.finds.asked.as_ref() == Some(&search) {
                    launcher.ask(Ask::Search(search));
                }
            });
        })
        .detach();
    }

    pub(super) fn found(
        &mut self,
        search: &Search,
        mut results: Result<Results, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(asked) = &self.finds.asked else {
            return;
        };
        let first = Search {
            skip: 0,
            ..search.clone()
        };
        if *asked != first {
            return;
        }
        self.finds.more = false;
        if let Ok(results) = &results {
            let icons = results.found.hits.iter().chain(&results.others);
            let icons: Vec<String> = icons.filter_map(|hit| hit.icon_url.clone()).collect();
            self.want_pictures(icons);
        }
        if search.skip > 0 {
            if let Err(why) = &results {
                self.fail("No more could be found", why, cx);
            }
            if let (Some(Ok(before)), Ok(next)) = (&mut self.finds.results, &mut results) {
                before.found.hits.append(&mut next.found.hits);
            }
            return;
        }
        self.browse_scroll.to_top();
        self.finds.results = Some(results);
    }

    /// The page to find mods, or packs, on.
    pub(super) fn browse_page(
        &mut self,
        of: Option<&Installation>,
        room: f32,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let (side, width) = page_room(room, WIDEST);
        let phone = room < 550.;
        let title = of.map_or("Mod packs".to_owned(), |one| format!("Add to {}", one.name));
        let (same, one) = (self.same_near(&self.browse_scroll, style), of.cloned());
        let inside = Self::still(
            cx,
            "browse-still",
            same,
            move |launcher, style, window, cx| {
                launcher.browse_inside(one.as_ref(), width, phone, style, window, cx)
            },
        );
        NavigationPage::new("browse", title.clone())
            .header(self.back_header("browse-header", style, cx).title(
                skaera::widgets::navigation::page_title("browse-title", title, style),
            ))
            .background(style.main)
            .scroll(&self.browse_scroll.0)
            .content(column(
                "browse",
                &self.browse_scroll,
                side,
                width,
                inside,
                style,
            ))
    }

    fn browse_inside(
        &self,
        of: Option<&Installation>,
        width: f32,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = SearchEntry::new("search-modrinth", self.words.clone()).build(style, cx);
        let kinds = of.map(|one| {
            let sort = self.finds.sort;
            let at = SORTS.iter().position(|(_, one)| Some(*one) == sort);
            let toggles = SORTS.iter().fold(
                ToggleGroup::new("kinds").label("What to look for"),
                |all, (name, _)| all.toggle(Toggle::new(*name, *name)),
            );
            let toggles = toggles
                .active(at.unwrap_or(0))
                .on_activate(cx.listener(|launcher, at: &usize, _, cx| {
                    let sort = Some(SORTS[(*at).min(2)].1);
                    if launcher.finds.sort == sort {
                        return;
                    }
                    launcher.finds.sort = sort;
                    launcher.finds.about = None;
                    launcher.finds.results = None;
                    launcher.seek(false, cx);
                    cx.notify();
                }))
                .build_with(style, |at, toggle| {
                    self.ring.toggle(toggle, ("kind", at).into(), cx)
                });
            let id = one.id.clone();
            let file = self.button(
                "add-file",
                Button::new("add-file")
                    .size(ButtonSize::Medium)
                    .icon("folder")
                    .label("Add from a file"),
                style,
                cx,
                move |launcher, window, cx| launcher.pick_mod(&id, window, cx),
            );
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(space::M))
                .child(div().w(px(width.min(380.))).child(toggles))
                .child(file)
        });
        let abouts = (self.finds.sort == Some(Sort::Mod)).then(|| {
            let each = ABOUT.iter().map(|(name, about)| {
                let id = format!("about-{name}");
                self.button(
                    id.clone(),
                    Button::new(id)
                        .size(ButtonSize::Medium)
                        .label(*name)
                        .chosen(self.finds.about == *about),
                    style,
                    cx,
                    move |launcher, _, cx| {
                        launcher.finds.about = *about;
                        launcher.seek(false, cx);
                    },
                )
            });
            div().flex().flex_wrap().gap(px(space::S)).children(each)
        });
        let results = self.results(of, width, phone, style, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(space::L))
            .child(search)
            .children(kinds)
            .children(abouts)
            .child(results)
            .into_any_element()
    }

    fn results(
        &self,
        of: Option<&Installation>,
        width: f32,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let middle = |inside: AnyElement| {
            div()
                .py(px(60.))
                .flex()
                .justify_center()
                .child(inside)
                .into_any_element()
        };
        let results = match &self.finds.results {
            None => {
                let spinner = Spinner::new("seeking", 24., style.muted).label("Looking");
                return middle(spinner.into_any_element());
            }
            Some(Err(why)) => {
                let again = self.button(
                    "seek-again",
                    Button::new("seek-again").label("Try again"),
                    style,
                    cx,
                    |launcher, _, cx| {
                        (launcher.finds.asked, launcher.finds.results) = (None, None);
                        launcher.seek(false, cx);
                    },
                );
                return StatusPage::new("not-found", "Modrinth can’t be reached")
                    .icon("cloud")
                    .description(why.clone())
                    .narrow(phone)
                    .build(style)
                    .child(again)
                    .into_any_element();
            }
            Some(Ok(results)) => results,
        };
        let hits = &results.found.hits;
        if hits.is_empty() && results.others.is_empty() {
            return StatusPage::new("nothing-found", "Nothing found")
                .icon("system-search")
                .narrow(phone)
                .build(style)
                .into_any_element();
        }
        let across = ((width + GAP) / (TILE + GAP)).floor().max(1.);
        let wide = ((width - GAP * (across - 1.)) / across).floor();
        let places = Places::new("found-places", across as u32, window, cx);
        let cx = &*cx;
        // There can be thousands: only those near what's shown are made.
        let rows = self.found_rows.rows_chunked(
            "found",
            hits.len().div_ceil(across as usize),
            LazyLayout {
                gap: GAP,
                ..LazyLayout::rows(TILE_ROW)
            },
            2,
            &self.browse_scroll.0,
            |at| {
                // Each is recorded, for when others come in beside it.
                let (first, id) = (at * across as usize, of.map(|one| one.id.clone()));
                let same = (self.same(style), wide.to_bits(), first);
                let places = places.clone();
                Self::still_in(
                    cx,
                    ("found", at),
                    same,
                    style,
                    move |launcher, style, cx| {
                        let of = id.as_deref().and_then(|id| launcher.one(id));
                        let hits = match &launcher.finds.results {
                            Some(Ok(results)) => results.found.hits.iter(),
                            _ => [].iter(),
                        };
                        let tiles = hits.skip(first).take(across as usize);
                        let tiles = tiles.map(|hit| {
                            let tile = launcher.tile(of, hit, wide, style, cx);
                            places.holds(ElementId::Name(hit.id.clone().into()), tile)
                        });
                        div().flex().gap(px(GAP)).children(tiles).into_any_element()
                    },
                )
            },
        );
        let more = (hits.len() < results.found.total && hits.len() >= PAGE).then(|| {
            let button = Button::new("show-more")
                .label("Show more")
                .busy(self.finds.more);
            let button = self.button("show-more", button, style, cx, |launcher, _, _| {
                let Some(Ok(results)) = &launcher.finds.results else {
                    return;
                };
                let skip = results.found.hits.len();
                if let Some(asked) = launcher
                    .finds
                    .asked
                    .clone()
                    .filter(|_| !launcher.finds.more)
                {
                    launcher.finds.more = true;
                    launcher.ask(Ask::Search(Search { skip, ..asked }));
                }
            });
            div().flex().justify_center().pt(px(space::M)).child(button)
        });
        let others = of.filter(|_| !results.others.is_empty()).map(|one| {
            let rows = results.others.iter().map(|hit| {
                let page = Page::Project(Some(one.id.clone()), hit.id.clone());
                let open = Self::act(cx, move |launcher, window, cx| {
                    launcher.go(page.clone(), window, cx);
                });
                ActionRow::new(hit.title.clone())
                    .id(format!("other-{}", hit.id))
                    .subtitle(self.why_not(one, hit.versions.as_slice(), &hit.categories))
                    .prefix(self.badge(hit.icon_url.as_deref(), "package", 32., style))
                    .on_click(move |_, window, cx| open(window, cx))
                    .build(style)
            });
            div()
                .flex()
                .flex_col()
                .gap(px(space::M))
                .mt(px(space::L))
                .child(bold_title("wont-work", "Other versions and loaders"))
                .child(PreferencesGroup::new().rows(rows).build(style))
        });
        div()
            .flex()
            .flex_col()
            .child(div().flex().flex_col().gap(px(GAP)).children(rows))
            .children(more)
            .children(others)
            .into_any_element()
    }

    /// Why something for `versions` and `loaders` won't work in `one`.
    pub(super) fn why_not(
        &self,
        one: &Installation,
        versions: &[String],
        loaders: &[String],
    ) -> String {
        if !versions.contains(&one.version) {
            let known: &[String] = match &self.versions {
                super::Versions::Known(all) => all,
                _ => &[],
            };
            // The newest is first.
            let at = |version: &String| known.iter().position(|one| one == version);
            let here = at(&one.version);
            let done = || versions.iter().filter(|id| !is_snapshot(id));
            let newest = done().filter_map(at).min();
            return match (here, newest) {
                (Some(here), Some(newest)) if newest < here => {
                    let oldest = done().filter_map(at).filter(|at| *at < here).max();
                    let oldest = oldest.and_then(|at| known.get(at));
                    match oldest {
                        Some(oldest) => format!("Needs version {oldest} or newer"),
                        None => "Needs another version".to_owned(),
                    }
                }
                _ => format!("Not ready for {} yet", one.version),
            };
        }
        let kinds = Kind::ALL
            .into_iter()
            .filter(|kind| loaders.iter().any(|loader| loader == kind.id()));
        let kinds: Vec<&str> = kinds.map(Kind::name).collect();
        match kinds.is_empty() {
            true => "Needs another mod loader".to_owned(),
            false => format!("Needs {}", kinds.join(" or ")),
        }
    }

    /// Its picture, small, or a symbol.
    pub(super) fn badge(
        &self,
        url: Option<&str>,
        symbol: &'static str,
        size: f32,
        style: &Style,
    ) -> Div {
        let view = url.and_then(|url| self.pictures.get(url)?.as_ref());
        let round = px(size / 5.);
        let (back, front) = (style.hover, style.muted);
        // nothing-custom: block, a mod's own picture.
        let plain = move || {
            div()
                .size_full()
                .rounded(round)
                .bg(back)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(symbol, size / 2.).text_color(front))
        };
        let badge = div().size(px(size)).flex_none();
        match view {
            // The symbol stays till there's a picture to draw.
            Some(view) => badge.child(
                img(view.front.clone())
                    .size_full()
                    .rounded(round)
                    .object_fit(ObjectFit::Cover)
                    .with_loading(move || plain().into_any_element())
                    .loading_after(Duration::ZERO),
            ),
            None => badge.child(plain()),
        }
    }

    fn tile(
        &self,
        of: Option<&Installation>,
        hit: &Hit,
        width: f32,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = of.map(|one| one.id.as_str());
        let sort = self.finds.sort.unwrap_or(Sort::Mod);
        let on_card = PictureCard::inside(style);
        self.card_frame(
            &hit.id,
            hit.title.clone(),
            self.badge(hit.icon_url.as_deref(), "package", ICON, style),
            small(style)
                .h(text::SECONDARY.line_px() * 2.)
                .line_clamp(2)
                .text_ellipsis()
                .child(hit.description.clone()),
            Some(self.add_button(id, &hit.id, &hit.title, sort, None, &on_card, cx)),
            Page::Project(id.map(str::to_owned), hit.id.clone()),
            width,
            Some((ICON, ICON)),
            style,
            cx,
        )
    }

    /// What puts something in, or how that's going, or that it's there.
    #[allow(clippy::too_many_arguments)]
    fn add_button(
        &self,
        of: Option<&str>,
        project: &str,
        name: &str,
        sort: Sort,
        release: Option<(&modrinth::Release, bool)>,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = format!("add-{project}");
        let there = |shown| {
            let words = div()
                .flex()
                .items_center()
                .gap(px(space::XS))
                .text_size(text::SECONDARY.px())
                .text_color(style.muted)
                .child(icon("object-select", 14.))
                .child("Added");
            reveal_still(
                ElementId::Name(format!("added-{project}").into()),
                shown,
                words,
            )
        };
        let adding = |fraction| {
            let bar = ProgressBar::new(fraction)
                .id(ElementId::Name(id.clone().into()))
                .label(format!("Adding {name}"))
                .glide(ElementId::Name(format!("adding-{project}").into()))
                .build(style);
            // It fades in where its bar was.
            let next = div().absolute().right_0().child(there(false));
            let place = div().relative().flex().items_center();
            place
                .child(div().w(px(56.)).child(bar))
                .child(next)
                .into_any_element()
        };
        if let Some(job) = self.job(of, project) {
            let number = job.number;
            if job.failed.is_some() {
                let button = Button::new(id.clone())
                    .size(ButtonSize::Small)
                    .label("Try again");
                return self
                    .button(id, button, style, cx, move |launcher, _, cx| {
                        launcher.again(number, cx);
                    })
                    .into_any_element();
            }
            return adding(job.progress.fraction());
        }
        let arrived = |one: &Arrived| Some(one.of.as_str()) == of && one.project == project;
        if self.arrived.iter().any(arrived) {
            return adding(1.);
        }
        if of.is_some_and(|of| self.has(of, project).is_some()) {
            return there(true).into_any_element();
        }
        let release_id = release.map(|(file, _)| file.id.clone());
        let action = if release.is_some_and(|(_, mismatch)| mismatch) {
            "Install anyway"
        } else {
            "Add"
        };
        let button = Button::new(id.clone())
            .size(ButtonSize::Small)
            .label(action);
        let spoken = if action == "Add" {
            format!("Add {name}")
        } else {
            format!("Install {name} anyway")
        };
        let (of, project, name) = (of.map(str::to_owned), project.to_owned(), name.to_owned());
        self.button(id, button, style, cx, move |launcher, _, cx| {
            let Some(id) = &of else {
                let wanted = Wanted::Project(project.clone());
                launcher.begin_pack(Some(project.clone()), wanted, name.clone(), cx);
                return;
            };
            let Some(one) = launcher.one(id).cloned() else {
                return;
            };
            let task = Task::Add {
                project: project.clone(),
                sort,
                release_id: release_id.clone(),
                anyway: false,
            };
            launcher.begin(&one, name.clone(), task, cx);
        })
        .aria_label(spoken)
        .into_any_element()
    }

    fn pick_mod(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(one) = self.one(id).cloned() else {
            return;
        };
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        };
        let kinds = [
            FileType::new("Mods, resource packs and shaders", ["jar", "zip"]),
            FileType::any("All files"),
        ];
        let chosen = cx.prompt_for_paths_of(options, kinds);
        cx.spawn_in(window, async move |launcher, cx| {
            let chosen = chosen.await;
            let _ = launcher.update(cx, |launcher, cx| match chosen {
                Ok(Ok(Some(files))) if launcher.can_change(&one.id, cx) => {
                    let files: Vec<PathBuf> = files;
                    for file in files {
                        launcher.alter(&one, Change::AddFile(file));
                    }
                }
                Ok(Err(error)) => launcher.fail("Files couldn’t be shown", error, cx),
                _ => {}
            });
        })
        .detach();
    }

    // ---- those there are

    /// Whether what an installation's page shows is so long that only what's
    /// near is made.
    pub(super) fn is_long(&self, pane: Pane, id: &str) -> bool {
        let holds = self.holds_of(id);
        match pane {
            Pane::Mods => holds.mods.len() > 48,
            Pane::Holds => holds.worlds.len() + holds.servers.len() > 24,
            Pane::Looks | Pane::Settings => false,
        }
    }

    /// A group of `count` rows of the pane, called `id`: each a large row, as
    /// a mod's or a world's.
    pub(super) fn long_group(
        &self,
        (pane, of): (Pane, &str),
        id: &'static str,
        count: usize,
        style: &Style,
        row: impl Fn(usize) -> AnyElement,
    ) -> AnyElement {
        let group = PreferencesGroup::new();
        if !self.is_long(pane, of) {
            return group
                .rows((0..count).map(row))
                .build(style)
                .into_any_element();
        }
        let row = |at: usize| parted(at, row(at), style);
        let (rows, scroll) = (LazyLayout::rows(LARGE_ROW), &self.page_scroll.0);
        group
            .parted(self.page_rows.rows(id, count, rows, scroll, row))
            .build(style)
            .into_any_element()
    }

    /// An installation's mods, on its page.
    pub(super) fn mods_pane(
        &self,
        one: &Installation,
        phone: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Div {
        let holds = self.holds_of(&one.id);
        let id = one.id.clone();
        let add = self.button(
            "add-mods",
            Button::new("add-mods")
                .size(ButtonSize::Small)
                .icon("list-add")
                .label("Add mods"),
            style,
            cx,
            move |launcher, window, cx| launcher.browse(Some(id.clone()), Sort::Mod, window, cx),
        );
        let mods = holds.mods.iter().filter(|added| added.sort == Sort::Mod);
        let mods: Vec<&Added> = mods.collect();
        // Only a pack from Modrinth has a name to put them under.
        let (packed, own): (Vec<&Added>, Vec<&Added>) = mods
            .iter()
            .copied()
            .partition(|added| added.packed && one.pack.is_some());
        let group = |id: &'static str, these: &[&Added]| {
            let row = |at: usize| {
                let row = self.mod_row(one, these[at], false, style, cx);
                row.build(style).into_any_element()
            };
            self.long_group((Pane::Mods, &one.id), id, these.len(), style, row)
        };
        let named = |words: String| {
            div()
                .text_size(text::SECONDARY.px())
                .text_color(style.muted)
                .child(words)
        };
        let mut pane = div().flex().flex_col().gap(px(space::M)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(bold_title("mods", "Mods"))
                .child(add),
        );
        if mods.is_empty() {
            pane = pane.child(
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(style.muted)
                    .child("No mods yet"),
            );
        }
        if let Some(pack) = one.pack.as_ref().filter(|_| !packed.is_empty()) {
            pane = pane
                .child(named(format!("From {} {}", pack.name, pack.number)))
                .child(group("packed", &packed));
            if !own.is_empty() {
                pane = pane.child(named("Added by you".to_owned()));
            }
        }
        if !own.is_empty() {
            pane = pane.child(group("own", &own));
        }
        let waits = self.waits_news(one, phone, style, cx);
        let news = waits.map(|waits| ("waits", waits));
        let news = news
            .into_iter()
            .chain(self.mods_news(one, phone, style, cx));
        told(&one.id, news, space::M, pane)
    }

    /// The one thing there is to say about them, and what kind it is:
    /// something newer, or the way back from the last change.
    pub(super) fn mods_news(
        &self,
        one: &Installation,
        phone: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<(&'static str, AnyElement)> {
        let banner = |title: String, icon: &'static str| {
            Banner::new("mods-news", title)
                .kind(BannerKind::Info)
                .icon(icon)
                .narrow(phone)
                .inset(0.)
                .palette(style)
                .focus_ring(&self.ring)
        };
        let tasks = self.jobs.iter().find(|job| {
            job.of.as_ref() == Some(&one.id)
                && job.failed.is_none()
                && job.project.is_none()
                && job.task.is_some()
        });
        if let Some(job) = tasks {
            let bar = ProgressBar::new(job.progress.fraction())
                .id("changing")
                .label(job.name.clone())
                .glide("changing-mods")
                .build(style);
            let row = ActionRow::new(job.name.clone())
                .suffix(div().w(px(if phone { 90. } else { 200. })).child(bar))
                .build(style);
            let row = PreferencesGroup::new().row(row).build(style);
            return Some(("changing", row.into_any_element()));
        }
        let run = |name: &'static str, task: Task| {
            let one = one.clone();
            let act = Self::act(cx, move |launcher, _, cx| {
                if launcher.plays(&one.id) {
                    launcher.say(format!("Close {} first", one.name), cx);
                } else {
                    launcher.begin(&one, name.to_owned(), task.clone(), cx);
                }
            });
            move |_: &skaera::ClickEvent, window: &mut Window, cx: &mut skaera::App| act(window, cx)
        };
        let newer = self.newer.get(&one.id).and_then(Option::as_ref);
        if let (Some(number), Some(pack)) = (newer.and_then(|new| new.pack.as_ref()), &one.pack) {
            let ready = banner(format!("{} {number} is ready", pack.name), "view-refresh")
                .primary_button("Update", run("Updating the pack", Task::UpdatePack));
            return Some(("newer", ready.into_any_element()));
        }
        // One may have been taken out since.
        let mods = &self.holds_of(&one.id).mods;
        let there = |(file, _): &&(String, _)| mods.iter().any(|added| added.file == *file);
        match newer.map_or(0, |new| new.mods.ready.iter().filter(there).count()) {
            0 => {}
            count => {
                let words = match count {
                    1 => "1 update ready".to_owned(),
                    _ => format!("{count} updates ready"),
                };
                let ready = banner(words, "view-refresh")
                    .primary_button("Update", run("Updating mods", Task::Update));
                return Some(("newer", ready.into_any_element()));
            }
        }
        let before = self.holds_of(&one.id).before.as_ref()?;
        let of = one.clone();
        let keep = Self::act(cx, move |launcher, _, _| launcher.alter(&of, Change::Keep));
        let back = banner(before.why.clone(), "history")
            .button("Go back", run("Going back", Task::GoBack))
            .on_dismiss(move |_, window, cx| keep(window, cx));
        Some(("back", back.into_any_element()))
    }

    /// What there is to say of one: why it won't work, or what needs it.
    pub(super) fn mod_words(&self, one: &Installation, added: &Added) -> (Option<String>, bool) {
        let all = &self.holds_of(&one.id).mods;
        if let Some(from) = added.from.as_ref().filter(|_| added.on) {
            let clash = all
                .iter()
                .find(|other| other.on && other.file != added.file && added.clashes(other));
            if let Some(clash) = clash {
                return (Some(format!("Clashes with {}", clash.name)), true);
            }
            if !added.fits(one) {
                return (Some(self.why_not(one, &from.games, &from.loaders)), true);
            }
            let on = |project: &str| {
                let mut all = all.iter();
                all.any(|one| one.on && one.project() == Some(project))
            };
            let lacks = from.needs.iter().find(|(project, _)| !on(project));
            let lacks = lacks.map(|(project, _)| {
                let named = all.iter().find(|one| one.project() == Some(project));
                (named, named.is_none() && added.packed)
            });
            if let Some((named, false)) = lacks {
                let words = named.map_or("Needs a mod that isn’t here".to_owned(), |one| {
                    format!("Needs {}, which is off", one.name)
                });
                return (Some(words), true);
            }
        }
        let needed = needed_by(all, added);
        if !needed.is_empty() {
            return (Some(needs_words(&needed)), false);
        }
        let newer = self.newer.get(&one.id).and_then(Option::as_ref);
        if let Some(Newer { mods, .. }) = newer {
            if mods.ready.iter().any(|(file, _)| *file == added.file) {
                return (Some("Update ready".to_owned()), false);
            }
            if let Some((_, by)) = mods.held.iter().find(|(file, _)| *file == added.file) {
                let words = format!("Update waiting until {by} works with it");
                return (Some(words), false);
            }
        }
        (
            added.from.is_none().then(|| "From a file".to_owned()),
            false,
        )
    }

    /// A mod or a pack in its list. There's no room on a phone to remove it
    /// from there: that's on its own page.
    pub(super) fn mod_row(
        &self,
        one: &Installation,
        added: &Added,
        moves: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> ActionRow {
        let key = self.key_among(&one.id, added);
        let page = Page::Project(Some(one.id.clone()), key.clone());
        let open = Self::act(cx, move |launcher, window, cx| {
            launcher.go(page.clone(), window, cx);
        });
        let (words, wrong) = self.mod_words(one, added);
        let symbol = match added.sort {
            Sort::Mod => "package",
            _ => "image",
        };
        let url = added.from.as_ref().and_then(|from| from.icon.as_deref());
        // One another needs stays with it, and can only be turned on again.
        let needed = !needed_by(&self.holds_of(&one.id).mods, added).is_empty();
        // Those asked for as its game closes are made once it has.
        let free = !self.busy(&one.id);
        let ends = ((!needed || !added.on) && free).then(|| {
            let remove = (!needed).then(|| self.remove_button(one, added, style, cx));
            let id = format!("turn-{key}");
            let (of, sort, file) = (one.clone(), added.sort, added.file.clone());
            let launcher = cx.entity().downgrade();
            let switch = Switch::new(id.clone(), added.on)
                .label(added.name.clone())
                .on_toggle(move |on, _, cx| {
                    let _ = launcher.update(cx, |launcher, cx| {
                        launcher.turn(&of, sort, &file, *on);
                        cx.notify();
                    });
                })
                .build(style);
            let switch = self.ring.control(
                switch,
                skaera::ElementId::Name(id.into()),
                radius::BUTTON,
                cx,
            );
            div()
                .block_mouse_except_scroll()
                .flex()
                .items_center()
                .gap(px(space::S))
                .children(remove)
                .child(switch)
        });
        let mut row = ActionRow::new(added.name.clone()).id(format!("mod-{key}"));
        if moves {
            row = row.prefix(row_grip(style));
        }
        row = row
            .prefix(self.badge(url, symbol, 32., style))
            .on_click(move |_, window, cx| open(window, cx));
        if let Some(words) = words {
            row = row.subtitle(words);
        }
        if wrong {
            row = row.subtitle_colour(skaera::widgets::feedback::warning(style));
        }
        if let Some(ends) = ends {
            row = row.suffix(ends);
        }
        row
    }

    /// There's none on a phone.
    pub(super) fn remove_button(
        &self,
        one: &Installation,
        added: &Added,
        style: &Style,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (of, sort, file) = (one.clone(), added.sort, added.file.clone());
        let id = format!("remove-{}", self.key_among(&one.id, added));
        let fits = ElementId::Name(format!("{id}-fits").into());
        let button = self.button(
            id.clone(),
            Button::new(id)
                .flat()
                .size(ButtonSize::Icon)
                .icon("trash")
                .label(format!("Remove {}", added.name)),
            style,
            cx,
            move |launcher, _, _| launcher.alter(&of, Change::RemoveMod(sort, file.clone())),
        );
        // It shrinks away as a window gets that narrow, and its gap with it.
        let room = div().flex().flex_none();
        let room = match self.phone {
            true => room.w_0().mr(px(-space::S)),
            false => room.w(px(ButtonSize::Icon.metrics(false).0)),
        };
        room.child(Fitting::new(fits, 0.).at_end().item("remove", 0, button))
    }

    /// Shown at once, before it's done.
    pub(super) fn turn(&mut self, one: &Installation, sort: Sort, file: &str, on: bool) {
        if let Some(holds) = self.holds.get_mut(&one.id) {
            turned(&mut holds.mods, sort, file, on, &one.version);
        }
        self.choose(one, Change::Turn(sort, file.to_owned(), on));
    }

    /// A change that's shown already: what's heard of an earlier one doesn't
    /// undo it meanwhile.
    pub(super) fn choose(&mut self, one: &Installation, change: Change) {
        *self.choosing.entry(one.id.clone()).or_default() += 1;
        self.alter(one, change);
    }

    // ---- one of them

    /// All about one: `key` is its project on Modrinth, or its file.
    pub(super) fn project_page(
        &mut self,
        of: Option<&Installation>,
        key: &str,
        room: f32,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let (side, width) = page_room(room, 640.);
        if !key.starts_with("file:") && !self.abouts.contains_key(key) {
            self.abouts.insert(key.to_owned(), None);
            self.ask(Ask::About(key.to_owned()));
        }
        let same = self.same(style);
        let (one, which) = (of.cloned(), key.to_owned());
        let inside = Self::still(cx, "project-still", same, move |launcher, style, _, cx| {
            launcher.project_inside(one.as_ref(), &which, style, cx)
        });
        let name = self.project_name(of, key);
        NavigationPage::new(format!("project-{key}"), name)
            .header(self.back_header("project-header", style, cx))
            .background(style.main)
            .scroll(&self.spot_scroll.0)
            .content(column(
                "project",
                &self.spot_scroll,
                side,
                width,
                inside,
                style,
            ))
    }

    /// What Modrinth says about one, once it has.
    fn about_of(&self, key: &str) -> Option<&About> {
        self.abouts.get(key)?.as_ref()?.as_ref().ok()
    }

    /// It among what was found.
    fn hit_of(&self, key: &str) -> Option<&Hit> {
        let results = self.finds.results.as_ref()?.as_ref().ok()?;
        let mut all = results.found.hits.iter().chain(&results.others);
        all.find(|hit| hit.id == key)
    }

    fn project_name(&self, of: Option<&Installation>, key: &str) -> String {
        let there = of.and_then(|one| self.has(&one.id, key));
        there
            .map(|added| &added.name)
            .or_else(|| Some(&self.about_of(key)?.project.title))
            .or_else(|| Some(&self.hit_of(key)?.title))
            .cloned()
            .unwrap_or_default()
    }

    fn project_inside(
        &self,
        of: Option<&Installation>,
        key: &str,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let there = of.and_then(|one| self.has(&one.id, key)).cloned();
        let (about, hit) = (self.about_of(key).cloned(), self.hit_of(key).cloned());
        let name = self.project_name(of, key);
        let words = about
            .as_ref()
            .map(|about| about.project.description.clone())
            .or(hit.as_ref().map(|hit| hit.description.clone()));
        let parts = self.project_parts(of, key, there.as_ref(), about.as_ref(), style, cx);
        let failed = matches!(self.abouts.get(key), Some(Some(Err(_))));
        let action = self.project_action(of, key, &name, there.as_ref(), about.as_ref(), style, cx);
        let url = about
            .as_ref()
            .and_then(|about| about.project.icon_url.as_deref())
            .or(hit.as_ref().and_then(|hit| hit.icon_url.as_deref()));
        let head = div()
            .flex()
            .items_center()
            .gap(px(space::L))
            .child(self.badge(url, "package", 56., style))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text::LARGE_TITLE.px())
                            .line_height(text::LARGE_TITLE.line_px())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .children(words.map(|words| {
                        div()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(style.muted)
                            .child(words)
                    })),
            )
            .children(action);
        div()
            .flex()
            .flex_col()
            .gap(px(space::XL))
            .child(head)
            .children(failed.then(|| {
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(style.muted)
                    .child("Modrinth can’t be reached, so there’s no more to show.")
            }))
            .children(parts)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn project_action(
        &self,
        of: Option<&Installation>,
        key: &str,
        name: &str,
        there: Option<&Added>,
        about: Option<&About>,
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if let (Some(one), Some(added)) = (of, there) {
            let needed = !needed_by(&self.holds_of(&one.id).mods, added).is_empty();
            if needed || self.plays(&one.id) || self.busy(&one.id) {
                return None;
            }
            let (of, sort, file) = (one.clone(), added.sort, added.file.clone());
            let button = Button::new("remove-it").label("Remove");
            let button = self.button(
                "remove-it",
                button,
                style,
                cx,
                move |launcher, window, _| {
                    launcher.back(window);
                    launcher.alter(&of, Change::RemoveMod(sort, file.clone()));
                },
            );
            return Some(button.into_any_element());
        }
        let project = &about?.project;
        let sort = match project.project_type.as_str() {
            "resourcepack" => Sort::Textures,
            "shader" => Sort::Shaders,
            "modpack" => Sort::Pack,
            _ => Sort::Mod,
        };
        let selected = if let Some(one) = of {
            let file = self.selected_file(one, about?, sort);
            if file.is_none() && (!self.works(one, project, sort) || !about?.releases.is_empty()) {
                return None;
            }
            file.map(|file| (file, !file.game_versions.contains(&one.version)))
        } else {
            None
        };
        let id = of.map(|one| one.id.as_str());
        Some(self.add_button(id, key, name, sort, selected, style, cx))
    }

    fn selected_file<'a>(
        &self,
        one: &Installation,
        about: &'a About,
        sort: Sort,
    ) -> Option<&'a modrinth::Release> {
        let known = match &self.versions {
            super::Versions::Known(all) => all.as_slice(),
            _ => &[],
        };
        choose_file(&about.releases, about.chosen.get(&one.id), one, sort, known)
    }

    fn works(&self, one: &Installation, project: &modrinth::Project, sort: Sort) -> bool {
        project.game_versions.contains(&one.version) && Self::loader_fits(one, project, sort)
    }

    fn loader_fits(one: &Installation, project: &modrinth::Project, sort: Sort) -> bool {
        let runs: Vec<&str> = match &one.loader {
            Some(loader) => loader.kind.runs().to_vec(),
            None => Kind::ALL.iter().map(|kind| kind.id()).collect(),
        };
        sort != Sort::Mod
            || project
                .loaders
                .iter()
                .any(|loader| runs.contains(&loader.as_str()))
    }

    fn project_parts(
        &self,
        of: Option<&Installation>,
        key: &str,
        there: Option<&Added>,
        about: Option<&About>,
        style: &Style,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let fact =
            |title: &'static str, value: String| ActionRow::new(title).value(value).build(style);
        let mut parts = Vec::new();
        let mut group = PreferencesGroup::new();
        if key.starts_with("file:") {
            group = group.row(fact("Added from", "A file".to_owned()));
        }
        if let Some(info @ About { project, maker, .. }) = about {
            let mod_like = !matches!(project.project_type.as_str(), "resourcepack" | "shader");
            let sort = match project.project_type.as_str() {
                "modpack" => Sort::Pack,
                "shader" => Sort::Shaders,
                "resourcepack" => Sort::Textures,
                _ => Sort::Mod,
            };
            if let Some(one) = of
                && there.is_none()
            {
                let selected = self.selected_file(one, info, sort);
                if info.releases.is_empty() && sort != Sort::Pack {
                    let key = key.to_owned();
                    let retry = Button::new("retry-versions")
                        .size(ButtonSize::Small)
                        .label("Retry");
                    let button =
                        self.button("retry-versions", retry, style, cx, move |launcher, _, _| {
                            launcher.abouts.insert(key.clone(), None);
                            launcher.heard += 1;
                            launcher.ask(Ask::About(key.clone()));
                        });
                    parts.push(
                        ActionRow::new("No versions available")
                            .suffix(button)
                            .build(style)
                            .into_any_element(),
                    );
                }
                if let Some(selected) = selected {
                    let files = info.releases.iter().filter(|file| {
                        frogspawn_core::mods::for_loader(file, sort, one.loader.as_ref())
                    });
                    let choices = files.map(|file| {
                        let (key, id, release) = (key.to_owned(), one.id.clone(), file.id.clone());
                        MenuItem::radio(
                            format!("release-{}", file.id),
                            file.version_number.clone(),
                            file.id == selected.id,
                        )
                        .subtitle(file_description(file, &one.version))
                        .on_activate(Self::act(
                            cx,
                            move |launcher, _, _| {
                                if let Some(Some(Ok(info))) = launcher.abouts.get_mut(&key) {
                                    info.chosen.insert(id.clone(), release.clone());
                                    launcher.heard += 1;
                                }
                            },
                        ))
                    });
                    let button = MenuButton::new("choose-release")
                        .label(selected.version_number.clone())
                        .menu(Menu::new().items(choices))
                        .menu_label("Choose a version")
                        .focus_ring(&self.ring);
                    let row = ActionRow::new("Version")
                        .subtitle(file_description(selected, &one.version))
                        .suffix(button)
                        .build(style);
                    parts.push(
                        PreferencesGroup::new()
                            .row(row)
                            .build(style)
                            .into_any_element(),
                    );
                }
                let warning = match selected {
                    Some(file) if !file.game_versions.contains(&one.version) => Some(format!(
                        "This version may not work on Minecraft {} or may cause a crash.",
                        one.version
                    )),
                    Some(_) => None,
                    None if !info.releases.is_empty() => {
                        Some("No files available for this mod loader.".to_owned())
                    }
                    None if !self.works(one, project, sort) => {
                        Some(self.why_not(one, &project.game_versions, &project.loaders))
                    }
                    None => None,
                };
                if let Some(warning) = warning {
                    parts.push(
                        Banner::new("wont-work-here", warning)
                            .kind(BannerKind::Warning)
                            .inset(0.)
                            .palette(style)
                            .into_any_element(),
                    );
                }
            }
            if let Some(maker) = maker {
                group = group.row(fact("Made by", maker.clone()));
            }
            group = group.row(fact("Downloads", count_words(project.downloads)));
            let versions = project.game_versions.iter();
            // Snapshots have letters in their names.
            let versions: Vec<&String> = versions
                .filter(|version| {
                    version
                        .bytes()
                        .all(|byte| byte == b'.' || byte.is_ascii_digit())
                })
                .collect();
            if let (Some(first), Some(last)) = (versions.first(), versions.last()) {
                let words = match first == last {
                    true => (*first).clone(),
                    false => format!("{first} to {last}"),
                };
                group = group.row(fact("Game versions", words));
            }
            if mod_like {
                let kinds = Kind::ALL.into_iter().filter(|kind| {
                    let mut loaders = project.loaders.iter();
                    loaders.any(|loader| loader == kind.id())
                });
                let kinds: Vec<&str> = kinds.map(Kind::name).collect();
                if !kinds.is_empty() {
                    group = group.row(fact("Mod loaders", kinds.join(", ")));
                }
            }
        }
        if let (Some(one), Some(added)) = (of, there)
            && let Some(from) = &added.from
        {
            group = group.row(fact("Version", from.number.clone()));
            let all = &self.holds_of(&one.id).mods;
            let needs = all.iter().filter(|other| {
                let project = other.project();
                from.needs
                    .iter()
                    .any(|(id, _)| Some(id.as_str()) == project)
            });
            let needs: Vec<&str> = needs.map(|other| other.name.as_str()).collect();
            if !needs.is_empty() {
                group = group.row(fact("Needs", needs.join(", ")));
            }
        }
        parts.push(group.build(style).into_any_element());
        if !key.starts_with("file:") {
            let page = modrinth::page(key);
            let row = ActionRow::new("See it on Modrinth")
                .id("on-modrinth")
                .outside(true)
                .on_click(move |_, _, cx| cx.open_url(&page))
                .build(style);
            parts.push(
                PreferencesGroup::new()
                    .row(row)
                    .build(style)
                    .into_any_element(),
            );
        }
        let _ = cx;
        parts
    }

    pub(super) fn heard_about(&mut self, key: String, about: Result<About, String>) {
        if let Ok(about) = &about {
            self.want_pictures(about.project.icon_url.clone());
        }
        self.abouts.insert(key, Some(about));
    }

    /// Asks which of the two that clash to have.
    pub(super) fn use_clashing(
        &mut self,
        of: &str,
        project: String,
        sort: Sort,
        release_id: Option<String>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(one) = self.one(of).cloned() {
            let task = Task::Add {
                project,
                sort,
                release_id,
                anyway: true,
            };
            self.begin(&one, name, task, cx);
        }
    }
}

fn file_description(file: &modrinth::Release, game: &str) -> String {
    let version = file
        .game_versions
        .iter()
        .find(|s| s.as_str() == game)
        .or_else(|| file.game_versions.last())
        .map_or("unknown", String::as_str);
    format!(
        "Minecraft {version} · {} · {}",
        file.loaders.join(", "),
        file.version_type
    )
}

fn choose_file<'a>(
    files: &'a [modrinth::Release],
    chosen: Option<&String>,
    one: &Installation,
    sort: Sort,
    known: &[String],
) -> Option<&'a modrinth::Release> {
    let files: Vec<_> = files
        .iter()
        .filter(|file| frogspawn_core::mods::for_loader(file, sort, one.loader.as_ref()))
        .collect();
    if let Some(file) = files.iter().find(|file| Some(&file.id) == chosen) {
        return Some(file);
    }
    let target = if files
        .iter()
        .any(|file| file.game_versions.contains(&one.version))
    {
        one.version.clone()
    } else {
        let games: Vec<_> = files
            .iter()
            .rev()
            .flat_map(|file| file.game_versions.iter().cloned())
            .collect();
        nearest_version(&one.version, &games, known)?
    };
    files
        .into_iter()
        .filter(|file| file.game_versions.contains(&target))
        .min_by_key(|file| match file.version_type.as_str() {
            "release" => 0,
            "beta" => 1,
            _ => 2,
        })
}

/// The game manifest is newest first. Prefer nearby releases, using
/// snapshots only when there is no published stable game to try.
fn nearest_version(game: &str, supported: &[String], known: &[String]) -> Option<String> {
    if supported.iter().any(|v| v == game) {
        return None;
    }
    let here = known.iter().position(|v| v == game).unwrap_or(0);
    known
        .iter()
        .enumerate()
        .filter(|(_, v)| supported.contains(v))
        .min_by_key(|(index, v)| (is_snapshot(v), index.abs_diff(here), *index < here))
        .map(|(_, v)| v)
        .or_else(|| supported.iter().rev().find(|v| !is_snapshot(v)))
        .or_else(|| supported.last())
        .cloned()
}

/// "Iris Shaders needs this", "Iris Shaders and 2 others need this".
fn needs_words(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("{one} needs this"),
        [one, two] => format!("{one} and {two} need this"),
        [one, rest @ ..] => format!("{one} and {} others need this", rest.len()),
    }
}

/// "268.9 million", "12,400".
fn count_words(count: u64) -> String {
    match count {
        1_000_000.. => format!("{:.1} million", count as f64 / 1e6),
        1000.. => format!("{},{:03}", count / 1000, count % 1000),
        _ => count.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_version_mismatch_offers_the_nearest_release() {
        let known = ["1.22", "1.21.2", "1.21.1", "1.21", "1.20"].map(String::from);
        let choices = ["1.22", "1.21", "1.20"].map(String::from);
        assert_eq!(
            nearest_version("1.21.1", &choices, &known).as_deref(),
            Some("1.21")
        );
        assert_eq!(nearest_version("1.21", &choices, &known), None);
        assert_eq!(nearest_version("1.21", &[], &known), None);
    }

    #[test]
    fn words() {
        assert_eq!(count_words(268_886_243), "268.9 million");
        assert_eq!(count_words(12_400), "12,400");
        assert_eq!(needs_words(&["A"]), "A needs this");
        assert_eq!(needs_words(&["A", "B", "C"]), "A and 2 others need this");
    }
}
