// app/click_misc/credits.rs - clics de l'ecran Credits.
//
// `CreditsAndAttributionScreen` (trois boutons) :
//   - Credits     → ouvre `WinScreen` **dans le même écran** (drapeau
//                   `worlds.credits_scroll_view`, aucun nouvel état) ;
//   - Attribution → lien officiel `ATTRIBUTION_URL` ;
//   - Licenses    → lien officiel `LICENSES_URL` ;
//   - Done        → retour à `credits_prev`.
//
// `WinScreen` n'a aucun bouton : seule la touche Échap ferme la vue (gérée
// dans `app/events.rs`, avant le routage clavier générique).
use crate::*;

impl App {
    pub(super) fn on_click_credits(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = credits::credits_layout(gw, gh, scale);

        // Vue défilement : aucun bouton (Vanilla `WinScreen`).
        if self.worlds.credits_scroll_view {
            return;
        }

        if menu::hit(l.done, mx, my) {
            self.close_credits_screen();
            return;
        }

        if menu::hit(l.credits, mx, my) {
            // Même écran : `WinScreen` remplace les trois boutons. `credits_prev`
            // est détourné le temps de la vue pour que le rendu existant de
            // `app/gui.rs` (qui teste `credits_prev == Settings`) choisisse
            // `draw_win_screen` ; l'écran de retour est mémorisé à part et
            // restauré par `close_credits_screen`.
            self.worlds.credits_return = Some(self.credits_prev);
            self.worlds.credits_scroll_view = true;
            self.credits_scroll = 0.0;
            self.credits_prev = GameState::MainMenu;
            return;
        }

        if let Some(url) = credits_link_at(&l, mx, my) {
            crate::app::settings::open_url(url);
        }
    }

    /// Retour à l'écran à trois boutons puis à `credits_prev` (Done / Échap).
    pub(crate) fn close_credits_screen(&mut self) {
        if self.worlds.credits_scroll_view {
            if let Some(prev) = self.worlds.credits_return.take() {
                self.credits_prev = prev;
            }
            self.worlds.credits_scroll_view = false;
            self.credits_scroll = 0.0;
        }
        self.game_state = self.credits_prev;
    }

    /// Cycle de vie de la vue crédits, appelé à chaque tour de boucle
    /// (`about_to_wait`) : entrer dans `GameState::Credits` réarme la vue à
    /// trois boutons ; en sortir efface l'état de la vue défilement.
    pub(crate) fn update_credits_view_lifecycle(&mut self) {
        let in_credits = self.game_state == GameState::Credits;
        if !in_credits {
            self.worlds.credits_scroll_view = false;
            self.worlds.credits_return = None;
        } else if !self.worlds.credits_active {
            // Entrée dans l'écran : toujours la vue à trois boutons.
            self.worlds.credits_scroll_view = false;
            self.worlds.credits_return = None;
        }
        self.worlds.credits_active = in_credits;
    }
}

/// URL officielle du bouton sous le clic (`Attribution`/`Licenses`), sans
/// effet de bord — testable sans lancer de navigateur.
fn credits_link_at(l: &credits::CreditsLayout, mx: f32, my: f32) -> Option<&'static str> {
    if menu::hit(l.attribution, mx, my) {
        Some(credits::ATTRIBUTION_URL)
    } else if menu::hit(l.licenses, mx, my) {
        Some(credits::LICENSES_URL)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn center(r: [f32; 4]) -> (f32, f32) {
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    #[test]
    fn credits_button_opens_scroll_view_and_done_restores_prev() {
        let mut app = App::new();
        app.game_state = GameState::Credits;
        app.credits_prev = GameState::Settings;
        app.worlds.credits_active = true;

        let l = credits::credits_layout(320.0, 240.0, 1.0);
        let (cx, cy) = center(l.credits);
        app.on_click_credits(cx, cy, 1.0, 320.0, 240.0);

        assert!(app.worlds.credits_scroll_view, "Credits → WinScreen");
        // Le rendu existant de gui.rs choisit WinScreen si prev != Settings.
        assert_ne!(app.credits_prev, GameState::Settings);
        assert_eq!(app.game_state, GameState::Credits, "même écran");

        // WinScreen n'a pas de bouton : un clic Done ne fait rien.
        let (dx, dy) = center(l.done);
        app.on_click_credits(dx, dy, 1.0, 320.0, 240.0);
        assert_eq!(app.game_state, GameState::Credits);

        // Done/Échap dans la vue défilement : retour à `credits_prev`.
        app.close_credits_screen();
        assert!(!app.worlds.credits_scroll_view);
        assert_eq!(app.credits_prev, GameState::Settings);
        assert_eq!(app.game_state, GameState::Settings);
    }

    #[test]
    fn done_on_three_button_view_returns_to_prev() {
        let mut app = App::new();
        app.game_state = GameState::Credits;
        app.credits_prev = GameState::OptionsSub;
        app.worlds.credits_active = true;

        let l = credits::credits_layout(320.0, 240.0, 1.0);
        let (dx, dy) = center(l.done);
        app.on_click_credits(dx, dy, 1.0, 320.0, 240.0);

        assert_eq!(app.game_state, GameState::OptionsSub);
        assert!(!app.worlds.credits_scroll_view);
    }

    #[test]
    fn attribution_and_licenses_use_official_urls() {
        let l = credits::credits_layout(320.0, 240.0, 1.0);
        let (ax, ay) = center(l.attribution);
        let (lx, ly) = center(l.licenses);
        assert_eq!(
            credits_link_at(&l, ax, ay),
            Some("https://aka.ms/MinecraftJavaAttribution")
        );
        assert_eq!(
            credits_link_at(&l, lx, ly),
            Some("https://aka.ms/MinecraftJavaLicenses")
        );
        assert_eq!(credits_link_at(&l, 0.0, 0.0), None);
        assert_eq!(
            credits::ATTRIBUTION_URL,
            "https://aka.ms/MinecraftJavaAttribution"
        );
        assert_eq!(
            credits::LICENSES_URL,
            "https://aka.ms/MinecraftJavaLicenses"
        );
    }

    #[test]
    fn entering_credits_resets_scroll_view() {
        let mut app = App::new();
        app.worlds.credits_scroll_view = true;
        app.worlds.credits_return = Some(GameState::Settings);
        app.worlds.credits_active = false;
        app.game_state = GameState::Credits;

        app.update_credits_view_lifecycle();

        assert!(!app.worlds.credits_scroll_view, "entrée → trois boutons");
        assert!(app.worlds.credits_return.is_none());
        assert!(app.worlds.credits_active);

        // Sortie de l'écran : plus aucun état de vue.
        app.worlds.credits_scroll_view = true;
        app.game_state = GameState::MainMenu;
        app.update_credits_view_lifecycle();
        assert!(!app.worlds.credits_scroll_view);
        assert!(!app.worlds.credits_active);
    }
}
