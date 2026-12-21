// app/click_misc/keybinds.rs - clics de l'ecran KeyBinds.
use crate::*;

impl App {
    pub(super) fn on_click_keybinds(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = keybinds::keybinds_layout(gw, gh, scale);
        if menu::hit(l.done, mx, my) {
            self.keybinds_selected = None;
            self.game_state = self.keybinds_prev;
            return;
        }
        if menu::hit(l.reset, mx, my) {
            keybinds::reset_keys();
            return;
        }
        let height = gh as i32;
        for row in 0..keybinds::row_count() {
            let Some(idx) = keybinds::binding_at_row(row) else {
                continue;
            };
            let top = keybinds::row_top(self.keybinds_scroll, row, height);
            let change = keybinds::change_rect(scale, gw, top);
            let reset = keybinds::reset_rect(scale, gw, top);
            if menu::hit(change, mx, my) {
                self.keybinds_selected = Some(idx);
                return;
            }
            if menu::hit(reset, mx, my) {
                keybinds::set_key(idx, keybinds::BINDINGS[idx].1);
                return;
            }
        }
    }
}
