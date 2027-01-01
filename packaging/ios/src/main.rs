//! The iOS shell uses the same Skaera controls as desktop. Horizon takes
//! ownership of the scene once, without starting a Linux game process.
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
mod device;
mod library;
use library::{Library, files};
use skaera::widgets::{
    ActionRow, Button, ButtonRow, EntryRow, Footnote, HeaderBar, PreferencesGroup, PreferencesPage,
    Style, TextInput,
};
use skaera::{
    App, Application, Context, Entity, ObjectFit, Window, WindowOptions, div, img, prelude::*, px,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Play,
    Installations,
    Edit,
    Create,
    NewWorld,
    Screenshots,
    Photo(usize),
}

struct Launcher {
    root: PathBuf,
    library: Library,
    page: Page,
    name: Entity<TextInput>,
    distance: Entity<TextInput>,
    worlds: Vec<PathBuf>,
    shots: Vec<PathBuf>,
    error: Option<String>,
    load_failed: bool,
}

fn world_name(name: &str, game: &Path) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.starts_with('-')
        || name.ends_with('.')
        || name.len() > 80
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err("Choose a short world name without path separators.".into());
    }
    if game
        .join("saves")
        .join(name)
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Err("A world with that name already exists.".into());
    }
    Ok(name.into())
}

impl Launcher {
    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.error = None;
        let current = &self.library.installations[self.library.selected];
        let (name, distance) = if page == Page::Edit {
            (current.name.as_str(), current.distance)
        } else {
            ("", 12)
        };
        self.name
            .update(cx, |field, cx| field.set_text(name.to_owned(), cx));
        self.distance
            .update(cx, |field, cx| field.set_text(distance.to_string(), cx));
        let game = self.library.game(&self.root);
        if matches!(page, Page::Play | Page::Screenshots) {
            let worlds = page == Page::Play;
            let target = if worlds {
                &mut self.worlds
            } else {
                &mut self.shots
            };
            target.clear();
            match files(&game, worlds) {
                Ok(list) => *target = list,
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        cx.notify();
    }
    fn commit(&mut self, lib: Library, cx: &mut Context<Self>) -> Result<(), String> {
        lib.save(&self.root).map_err(|e| e.to_string())?;
        self.library = lib;
        self.navigate(Page::Play, cx);
        Ok(())
    }
    fn submit(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let name = self.name.read(cx).text().to_string();
        if self.page == Page::NewWorld {
            let name = world_name(&name, &self.library.game(&self.root))?;
            return self.play(Some(("--world", name)));
        }
        let distance = self
            .distance
            .read(cx)
            .text()
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|n| (2..=128).contains(n))
            .ok_or("Enter a render distance from 2 to 128 chunks.")?;
        let mut lib = self.library.clone();
        lib.edit(&name, distance, self.page == Page::Create)?;
        self.commit(lib, cx)
    }
    fn play(&self, world: Option<(&str, String)>) -> Result<(), String> {
        let game = self.library.game(&self.root);
        let distance = self.library.installations[self.library.selected].distance;
        #[cfg(target_os = "ios")]
        {
            device::launch(&game, distance, world)
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = (game, distance, world);
            Err("Play requires an iPhone.".into())
        }
    }
    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        page: Page,
        style: &Style,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(id)
            .flat()
            .touch(true)
            .label(label)
            .on_click(cx.listener(move |app, _, _, cx| app.navigate(page, cx)))
            .build(style)
    }
}

impl Render for Launcher {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = &cx.global::<Style>().clone();
        let width = f32::from(w.viewport_size().width);
        if self.load_failed {
            return div()
                .size_full()
                .bg(style.main)
                .text_color(style.text)
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(format!(
                    "Couldn’t read installations. Your saves are unchanged. {}",
                    self.error.as_deref().unwrap_or_default()
                ))
                .into_any_element();
        }
        let current = &self.library.installations[self.library.selected];
        let (title, back) = match self.page {
            Page::Play => ("Frogspawn", None),
            Page::Installations => ("Installations", Some(Page::Play)),
            Page::Edit => ("Edit installation", Some(Page::Installations)),
            Page::Create => ("New installation", Some(Page::Installations)),
            Page::NewWorld => ("New world", Some(Page::Play)),
            Page::Screenshots => ("Screenshots", Some(Page::Play)),
            Page::Photo(_) => ("Screenshot", Some(Page::Screenshots)),
        };
        let mut bar = HeaderBar::new("header").title(title).touch(true);
        if let Some(to) = back {
            bar = bar.start(self.button("back", "Back", to, style, cx))
        }
        if self.page == Page::Play {
            bar = bar.end(self.button("shots", "Screenshots", Page::Screenshots, style, cx))
        }
        if self.page == Page::Installations {
            bar = bar.end(self.button("create", "New", Page::Create, style, cx))
        }
        let mut page = PreferencesPage::new(title, width);
        if let Some(error) = &self.error {
            page = page.footnote(Footnote::new(error.clone()))
        }
        match self.page {
            Page::Play => {
                page = page.group(
                    PreferencesGroup::new()
                        .row(
                            ButtonRow::new("launch", current.name.clone(), "Play")
                                .touch(true)
                                .subtitle("Rust Edition · 26.4.1 · Single-player")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.error = app.play(None).err();
                                    cx.notify()
                                }))
                                .build(style),
                        )
                        .row(
                            ActionRow::new("Installations")
                                .id("installations")
                                .value(self.library.installations.len().to_string())
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.navigate(Page::Installations, cx)
                                }))
                                .build(style),
                        ),
                );
                let mut group = PreferencesGroup::new().heading("Worlds").row(
                    ActionRow::new("New world")
                        .id("new-world")
                        .on_click(cx.listener(|app, _, _, cx| app.navigate(Page::NewWorld, cx)))
                        .build(style),
                );
                for (i, path) in self.worlds.iter().enumerate() {
                    let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned)
                    else {
                        continue;
                    };
                    let mut row =
                        ButtonRow::new(format!("world-{i}"), name.clone(), "Play").touch(true);
                    row = row.on_click(cx.listener(move |app, _, _, cx| {
                        app.error = app
                            .play(Some(("--quickPlaySingleplayer", name.clone())))
                            .err();
                        cx.notify()
                    }));
                    group = group.row(row.build(style));
                }
                page = page.group(group);
            }
            Page::Installations => {
                let mut group = PreferencesGroup::new().heading("Rust Edition");
                for (i, install) in self.library.installations.iter().enumerate() {
                    group = group.row(
                        ActionRow::new(install.name.clone())
                            .id(format!("install-{i}"))
                            .ticked(i == self.library.selected)
                            .subtitle(format!("26.4.1 · {} chunks", install.distance))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let mut lib = app.library.clone();
                                lib.selected = i;
                                if let Err(e) = app.commit(lib, cx) {
                                    app.error = Some(e);
                                    cx.notify()
                                }
                            }))
                            .build(style),
                    );
                }
                page = page.group(group).group(
                    PreferencesGroup::new().row(
                        ActionRow::new("Edit selected installation")
                            .id("edit")
                            .on_click(cx.listener(|app, _, _, cx| app.navigate(Page::Edit, cx)))
                            .build(style),
                    ),
                );
            }
            Page::Create | Page::Edit | Page::NewWorld => {
                let mut group = PreferencesGroup::new()
                    .heading(if self.page == Page::NewWorld {
                        current.name.clone()
                    } else {
                        "Rust Edition · 26.4.1".into()
                    })
                    .row(
                        EntryRow::new("name", self.name.clone())
                            .title("Name")
                            .touch(true)
                            .build(style, cx),
                    );
                if self.page != Page::NewWorld {
                    group = group.row(
                        EntryRow::new("distance", self.distance.clone())
                            .title("Render distance in chunks")
                            .touch(true)
                            .build(style, cx),
                    )
                }
                let submit = match self.page {
                    Page::NewWorld => "Create and play",
                    Page::Create => "Create",
                    _ => "Save",
                };
                page = page.group(group).child(
                    Button::new("submit")
                        .primary()
                        .touch(true)
                        .label(submit)
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Err(e) = app.submit(cx) {
                                app.error = Some(e);
                                cx.notify()
                            }
                        }))
                        .build(style),
                );
            }
            Page::Screenshots => {
                let mut group = PreferencesGroup::new().heading(current.name.clone());
                if self.shots.is_empty() {
                    page = page.footnote(Footnote::new("No screenshots in this installation yet."))
                } else {
                    for (i, path) in self.shots.iter().enumerate() {
                        group = group.row(
                            ActionRow::new(
                                path.file_stem()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            )
                            .id(format!("shot-{i}"))
                            .prefix(
                                img(path.clone())
                                    .w(px(76.))
                                    .h(px(48.))
                                    .decode_size(skaera::size(px(152.), px(96.)))
                                    .rounded(px(8.))
                                    .object_fit(ObjectFit::Cover),
                            )
                            .on_click(
                                cx.listener(move |app, _, _, cx| app.navigate(Page::Photo(i), cx)),
                            )
                            .build(style),
                        );
                    }
                    page = page.group(group);
                }
            }
            Page::Photo(_) => {}
        }
        let body = if let Page::Photo(i) = self.page {
            img(self.shots[i].clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .decode_size(w.viewport_size())
                .into_any_element()
        } else {
            page.build(style).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(style.main)
            .text_color(style.text)
            .font_family(style.font.clone())
            .child(bar)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}
fn main() {
    skaera::sandbox::dispatch();
    Application::new()
        .with_assets(skaera::widgets::icons::Assets)
        .run(|cx: &mut App| {
            skaera::widgets::init(cx, skaera::widgets::Desktop::read());
            cx.open_window(WindowOptions::default(), |window, cx| {
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, w, cx| Style::follow_window(w, cx))
                        .detach();
                    #[cfg(target_os = "ios")]
                    let root = device::documents().join("Rust Edition");
                    #[cfg(not(target_os = "ios"))]
                    let root = std::env::temp_dir().join("frogspawn-ios-ui");
                    let loaded = Library::load(&root);
                    let mut app = Launcher {
                        root,
                        library: Library::default(),
                        page: Page::Play,
                        name: cx.new(|cx| TextInput::new("", "", cx)),
                        distance: cx.new(|cx| TextInput::new("", "", cx)),
                        worlds: vec![],
                        shots: vec![],
                        error: None,
                        load_failed: loaded.is_err(),
                    };
                    match loaded {
                        Ok(lib) => {
                            app.library = lib;
                            app.navigate(Page::Play, cx)
                        }
                        Err(e) => app.error = Some(e.to_string()),
                    }
                    app
                })
            })
            .expect("Open Frogspawn");
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_world_stays_in_its_installation() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("saves/Old")).unwrap();
        for name in ["", "..", "../other", "Old", "a/b", "--world"] {
            assert!(world_name(name, root.path()).is_err());
        }
        assert_eq!(world_name(" My world ", root.path()).unwrap(), "My world");
    }
}
