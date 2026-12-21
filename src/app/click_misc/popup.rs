// app/click_misc/popup.rs - clics de l'ecran Popup.
use crate::*;

impl App {
    pub(super) fn on_click_popup(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        // Geometrie PARTAGEE avec le dessin (`alert::popup_geometry`) : le clic
        // tombe exactement sur les boutons dessines, y compris quand le message
        // est re-decoupe (bug historique : OK declenchait la branche Cancel).
        let Some(r) = self.renderer.as_ref() else {
            return;
        };
        let geom = alert::popup_geometry(
            gw,
            gh,
            scale,
            &self.popup_lines,
            &self.popup_b1,
            &self.popup_b2,
            |s| r.gui.text_width(s, scale),
        );
        match geom.button_at(mx, my) {
            // Accept : on garde Fabulous!
            Some(0) => self.game_state = self.popup_prev,
            // Cancel : on revient a Fancy (index 1)
            Some(1) => {
                self.opts.set_index(options::Opt::Graphics, 1);
                self.game_state = self.popup_prev;
            }
            _ => {}
        }
    }
}
