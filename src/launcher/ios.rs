use super::*;
impl Launcher {
    pub(super) fn plays(&self, id: &str) -> bool {
        self.starting.as_ref().is_some_and(|(which, _)| which == id)
    }
    pub(super) fn play(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.play_at(id, Place::Title, window, cx);
    }
    pub(super) fn play_at(
        &mut self,
        id: &str,
        place: Place,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.starting.is_some() || !self.can_change(id, cx) {
            return;
        }
        if let Some(one) = self.one(id).filter(|one| one.horizon).cloned() {
            self.starting = Some((id.into(), place.clone()));
            self.ask(Ask::Play {
                installation: one,
                place,
            });
        }
    }
    pub(super) fn launch(&mut self, one: Installation, place: Place, cx: &mut Context<Self>) {
        let world = match place {
            Place::World(folder) => Some(folder),
            Place::Title => None,
            Place::Server(_) => {
                self.starting = None;
                return;
            }
        };
        if let Err(e) =
            frogspawn_ios::launch(&one.game_folder(&self.store), world, self.settings.distance)
        {
            self.starting = None;
            self.fail("Couldn't start Rust Edition", e, cx)
        }
    }

    pub(super) fn launch_view(
        &mut self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (id, place) = self.starting.as_ref()?;
        let Some(progress) = frogspawn_ios::progress() else {
            self.starting = None;
            self.fail(
                "Launch interrupted",
                "Return to Frogspawn and try again.",
                cx,
            );
            return None;
        };
        if progress < 1. {
            window.request_animation_frame();
        }
        let one = self.one(id)?;
        let spot = match place {
            Place::World(folder) => self.spot(&Page::World(id.clone(), folder.clone())),
            _ => None,
        };
        let step = if spot.is_some() {
            "Opening world"
        } else {
            "Starting Rust Edition"
        };
        let art = if let Some((_, spot)) = spot {
            worlds::full_picture(&spot, 0.)
        } else {
            let bounds = stands::in_middle(window.viewport_size());
            let size =
                crate::blocks::size_for(f32::from(bounds.size.width) * window.scale_factor());
            stands::lit(crate::blocks::block(&one.block), size, style)
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .size(bounds.size.width)
        };
        let behind = div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(style.inset)
            .child(art)
            .child(skaera::widgets::collections::picture_shade(0., 0.35, 0.62));
        Some(loading::view(behind, step, progress, 1., None, None, style))
    }
}
