// app/click_misc/language.rs - clics de l'ecran Language.
use crate::*;

impl App {
    /// Sélectionne la langue actuellement persistée dans l'écran Language.
    pub(crate) fn select_current_language(&mut self) {
        let code = self.opts.language().to_string();
        self.language_selected = language::available_languages()
            .iter()
            .position(|(c, _)| *c == code)
            .unwrap_or(0);
        self.language_scroll = 0.0;
    }

    pub(super) fn on_click_language(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = language::language_select_layout(gw, gh, scale);
        let langs = language::available_languages();
        if menu::hit(l.done, mx, my) {
            // Applique immédiatement + persiste dans `options.txt`.
            if let Some((code, _)) = langs.get(self.language_selected) {
                crate::minecraft_data::set_locale(code);
                self.opts.set_language(code);
            }
            self.game_state = self.language_prev;
            return;
        }
        if menu::hit(l.force_unicode, mx, my) {
            language::set_force_unicode(!language::force_unicode());
            return;
        }
        for i in 0..langs.len() {
            let r = language::language_entry_rect(gw, scale, i, self.language_scroll);
            if menu::hit(r, mx, my) {
                self.language_selected = i;
                return;
            }
        }
    }
}
