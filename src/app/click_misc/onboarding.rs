// app/click_misc/onboarding.rs - clics de l'ecran Onboarding.
use crate::*;

impl App {
    pub(super) fn on_click_onboarding(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = onboarding::onboarding_layout(gw, gh, scale);
        if menu::hit(l.continue_btn, mx, my) {
            self.finish_onboarding();
        } else if menu::hit(l.accessibility, mx, my) {
            self.prev_game_state = Some(GameState::Onboarding);
            self.options_sub = options::SubScreen::Accessibility;
            self.options_scroll = 0.0;
            self.game_state = GameState::OptionsSub;
        } else if menu::hit(l.language, mx, my) {
            self.select_current_language();
            self.language_prev = GameState::Onboarding;
            self.game_state = GameState::Language;
        }
    }
}
