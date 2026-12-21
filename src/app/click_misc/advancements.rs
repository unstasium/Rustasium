// app/click_misc/advancements.rs - clics de l'ecran Advancements.
use crate::*;

impl App {
    pub(super) fn on_click_advancements(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = advancements::advancements_layout(gw, gh, scale, &advancements::default_tabs());
        if menu::hit(l.done, mx, my) {
            self.game_state = self.adv_prev;
            if self.adv_prev == GameState::Playing {
                self.grab_mouse();
            }
        } else if let Some(k) = advancements::tab_at(&l, mx, my) {
            self.adv_tab = k;
        }
    }
}
