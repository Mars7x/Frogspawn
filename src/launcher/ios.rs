use super::*;
impl Launcher {
    pub(super) fn plays(&self, id: &str) -> bool {
        self.starting.as_deref() == Some(id)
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
            self.starting = Some(id.into());
            self.ask(Ask::Play {
                installation: one,
                place,
            });
        }
    }
    pub(super) fn launch(&mut self, one: Installation, place: Place, cx: &mut Context<Self>) {
        self.starting = None;
        let world = match place {
            Place::World(folder) => Some(folder),
            Place::Title => None,
            Place::Server(_) => return,
        };
        if let Err(e) =
            frogspawn_ios::launch(&one.game_folder(&self.store), world, self.settings.distance)
        {
            self.fail("Couldn't start Rust Edition", e, cx)
        }
    }
}
