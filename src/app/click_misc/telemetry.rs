// app/click_misc/telemetry.rs - clics de l'ecran Telemetry.
use crate::*;

impl App {
    pub(super) fn on_click_telemetry(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = telemetry::telemetry_layout(gw, gh, scale);
        if menu::hit(l.done, mx, my) {
            self.game_state = self.telemetry_prev;
        } else if menu::hit(l.give_feedback, mx, my) {
            crate::app::settings::open_url("https://aka.ms/javafeedback?ref=game");
        } else if menu::hit(l.open_data, mx, my) {
            crate::app::settings::open_url(".");
        } else if menu::hit(l.privacy, mx, my) {
            // Bouton privacy : bascule minimal ↔ all
            self.telemetry_level = if self.telemetry_level == 1 { 2 } else { 1 };
        }
    }
}
