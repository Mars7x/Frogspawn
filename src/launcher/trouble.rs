//! What won't work, said before it's played rather than after.

use super::{Launcher, Open};
use frogspawn_core::launch::Place;
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::{self, Trouble};
use skaera::widgets::motion::Phase;
use skaera::widgets::style::space;
use skaera::widgets::{ActionRow, AlertDialog, PreferencesGroup, ResponseAppearance, Style};
use skaera::{AnyElement, Context, div, prelude::*, px};
use std::rc::Rc;

impl Launcher {
    /// Its mods that won't work, by file and name, and why not.
    pub(super) fn troubles(&self, id: &str) -> Vec<(String, String, String)> {
        let (Some(one), Some(holds)) = (self.one(id), self.holds.get(id)) else {
            return Vec::new();
        };
        let troubles = mods::troubles(one, &holds.mods).into_iter();
        let said = troubles.map(|(added, trouble)| {
            let why = match (trouble, &added.from) {
                (Trouble::Clash(other), _) => format!("Clashes with {}", other.name),
                (Trouble::Unfit, Some(from)) => self.why_not(one, &from.games, &from.loaders),
                (Trouble::Unfit, None) => String::new(),
            };
            (added.file.clone(), added.name.clone(), why)
        });
        said.collect()
    }

    pub(super) fn trouble_dialog(
        &self,
        id: &str,
        place: &Place,
        troubles: &[(String, String, String)],
        phase: Phase,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let dialog = match troubles {
            [(_, name, why)] => {
                AlertDialog::new("trouble", format!("{name} won’t work")).body(why.clone())
            }
            all => {
                let rows = all.iter().map(|(file, name, why)| {
                    ActionRow::new(name.clone())
                        .id(format!("trouble-{file}"))
                        .subtitle(why.clone())
                        .build(style)
                });
                let rows = PreferencesGroup::new().rows(rows).build(style);
                AlertDialog::new("trouble", format!("{} mods won’t work", all.len()))
                    .extra_child(div().pt(px(space::S)).child(rows))
            }
        };
        let files: Vec<String> = troubles.iter().map(|(file, ..)| file.clone()).collect();
        let (id, place) = (id.to_owned(), place.clone());
        let anyway = Self::act(cx, {
            let (id, place, files) = (id.clone(), place.clone(), files.clone());
            move |launcher, window, cx| {
                launcher.close_dialog();
                // Not asked again of these till Frogspawn's next opened.
                launcher.dared.insert(id.clone(), files.clone());
                launcher.play_at(&id, place.clone(), window, cx);
            }
        });
        let turn = Self::act(cx, move |launcher, window, cx| {
            launcher.close_dialog();
            if let Some(one) = launcher.one(&id).cloned() {
                for file in &files {
                    launcher.turn(&one, Sort::Mod, file, false);
                }
                launcher.play_at(&id, place.clone(), window, cx);
            }
        });
        let shut = Rc::new(Self::act(cx, |launcher, _, _| {
            if matches!(launcher.open, Some(Open::Trouble(..))) {
                launcher.close_dialog();
            }
        }));
        let close = shut.clone();
        dialog
            .response("cancel", "Cancel", ResponseAppearance::Default)
            .response("anyway", "Play anyway", ResponseAppearance::Default)
            .response("off", "Turn off", ResponseAppearance::Suggested)
            .default_response("off")
            .close_response("cancel")
            .focus_ring(&self.ring)
            .phase(phase)
            .on_response(move |response, window, cx| match response.as_ref() {
                "anyway" => anyway(window, cx),
                "off" => turn(window, cx),
                _ => close(window, cx),
            })
            .on_close(move |window, cx| shut(window, cx))
            .into_any_element()
    }
}
