// app/click_misc/experiments.rs - clics de l'ecran Experiments.
use crate::*;

impl App {
    pub(super) fn on_click_experiments(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = experiments::experiments_layout(gw, gh, scale);
        if menu::hit(l.done, mx, my) || menu::hit(l.cancel, mx, my) {
            self.game_state = self.experiments_prev;
            return;
        }
        for i in 0..self.experiments_packs.len() {
            let row = l.row(scale, 2, i);
            if menu::hit(row.switch, mx, my) {
                self.experiments_packs[i].enabled = !self.experiments_packs[i].enabled;
                return;
            }
        }
    }
}
