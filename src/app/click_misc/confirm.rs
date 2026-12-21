// app/click_misc/confirm.rs - clics de l'ecran Confirm.
use crate::*;

impl App {
    pub(super) fn on_click_confirm(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = confirm::confirm_layout_lines(gw, gh, scale, self.confirm_lines.len());
        if menu::hit(l.yes, mx, my) {
            match self.confirm_action {
                ConfirmAction::DeleteWorld(i) => {
                    if i < self.world_saves.len() {
                        saves::delete(&self.world_saves[i]);
                        self.world_saves = saves::list();
                        self.world_selected = None;
                    }
                    self.game_state = GameState::SelectWorld;
                }
                ConfirmAction::DeleteServer(i) => {
                    if i < self.servers.len() {
                        self.servers.remove(i);
                        servers::save(&self.servers);
                        self.server_selected = None;
                    }
                    self.game_state = GameState::Multiplayer;
                }
                ConfirmAction::None => {
                    self.game_state = self.confirm_prev.unwrap_or(GameState::MainMenu);
                }
            }
        } else if menu::hit(l.no, mx, my) {
            self.game_state = self.confirm_prev.unwrap_or(GameState::MainMenu);
        }
    }
}
