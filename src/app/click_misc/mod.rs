// app/click_misc/mod.rs - facade des clics des ecrans annexes (confirmation,
// touches, langue, credits, telemetrie, experiences, LAN, stats, succes,
// onboarding, popup).
mod advancements;
mod confirm;
mod credits;
mod experiments;
mod keybinds;
mod language;
mod onboarding;
mod popup;
mod social;
mod statistics;
mod telemetry;

use crate::*;

impl App {
    /// Clics des ecrans annexes (confirmation, touches, langue, credits, etc.).
    pub fn on_click_misc(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        match self.game_state {
            GameState::Confirm => self.on_click_confirm(mx, my, scale, gw, gh),
            GameState::KeyBinds => self.on_click_keybinds(mx, my, scale, gw, gh),
            GameState::Language => self.on_click_language(mx, my, scale, gw, gh),
            GameState::Credits => self.on_click_credits(mx, my, scale, gw, gh),
            GameState::Statistics => self.on_click_statistics(mx, my, scale, gw, gh),
            GameState::Popup => self.on_click_popup(mx, my, scale, gw, gh),
            GameState::Advancements => self.on_click_advancements(mx, my, scale, gw, gh),
            GameState::Onboarding => self.on_click_onboarding(mx, my, scale, gw, gh),
            GameState::Telemetry => self.on_click_telemetry(mx, my, scale, gw, gh),
            GameState::Experiments => self.on_click_experiments(mx, my, scale, gw, gh),
            GameState::SocialInteractions => self.on_click_social(mx, my, scale, gw, gh),
            _ => {}
        }
    }
}
