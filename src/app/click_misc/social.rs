// app/click_misc/social.rs - ouverture / clics / molette de SocialInteractionsScreen.
use crate::social::{self, SocialHit, SocialScreenState};
use crate::*;

impl App {
    /// Ouvre `SocialInteractionsScreen`. Vanilla le fait depuis la touche
    /// `key.socialInteractions` (P) en multijoueur, ou depuis le bouton
    /// « Player Reporting » du menu pause. Sans backend multijoueur, l'écran
    /// s'ouvre quand même (liste vide, actions grisées) pour permettre de le
    /// consulter et de vérifier le layout.
    pub(crate) fn open_social_interactions(&mut self) {
        self.social_prev = self.game_state;
        self.social_tab = social::TAB_ALL;
        self.social_scroll = 0.0;
        self.social_search.clear();
        self.social_search_focused = false;
        self.social_selected = None;
        // Aucun `ClientPacketListener` ni `PlayerInfo` : le roster distant est
        // vide. On garde la liste telle quelle pour ne rien inventer.
        self.social_players = Vec::new();
        self.game_state = GameState::SocialInteractions;
    }

    /// Ferme l'écran (`setScreen(lastScreen)` / `setScreen(null)`).
    pub(crate) fn close_social_interactions(&mut self) {
        self.social_search_focused = false;
        self.game_state = self.social_prev;
        if self.social_prev == GameState::Playing {
            self.grab_mouse();
        } else {
            self.social_prev = GameState::Paused;
        }
    }

    fn social_state(&self) -> SocialScreenState<'_> {
        SocialScreenState {
            tab: self.social_tab,
            search: &self.social_search,
            search_focused: self.social_search_focused,
            scroll: self.social_scroll,
            players: &self.social_players,
            manager: &self.social_manager,
            // Aucun backend multijoueur : les boutons d'action sont grisés.
            multiplayer: false,
            server_label: None,
            in_game: matches!(self.social_prev, GameState::Playing | GameState::Paused),
        }
    }

    fn social_visible_count(&self) -> usize {
        let filter = self.social_search.to_lowercase();
        social::visible_players(
            &self.social_players,
            self.social_tab,
            &filter,
            &self.social_manager,
        )
        .len()
    }

    /// Molette (`AbstractSelectionList.mouseScrolled`) : un cran = itemHeight/2.
    pub(crate) fn social_scroll_wheel(&mut self, wheel: f32, gh: f32) {
        let n = self.social_visible_count();
        let max = social::max_scroll(n, gh);
        self.social_scroll = (self.social_scroll
            - wheel as f64 * social::ITEM_HEIGHT as f64 / 2.0)
            .clamp(0.0, max);
    }

    /// Clics de `SocialInteractionsScreen` (onglets, recherche, lignes, boutons).
    pub(super) fn on_click_social(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        let l = social::social_interactions_layout(gw, gh, scale);
        let hit = {
            let state = self.social_state();
            social::hit_test(&l, &state, scale, (mx, my))
        };

        // « Manage with Microsoft account » (page Blocked). Le rect dépend de
        // la largeur du libellé : recalculé avec le renderer quand disponible.
        if hit.is_none() && self.social_tab == social::TAB_BLOCKED {
            if let Some(renderer) = &self.renderer {
                let label = social::blocking_hint();
                let lw = (renderer.gui.text_width(label, scale) / scale) as i32;
                let rect = social::blocking_hint_rect(gw, gh, scale, lw);
                if menu::hit(rect, mx, my) {
                    // `SocialInteractionsScreen` → `ConfirmLinkScreen` (lien de
                    // confiance `https://aka.ms/javablocking`), retour à l'écran.
                    self.open_confirm_link("https://aka.ms/javablocking", true);
                    return;
                }
            }
        }

        match hit {
            Some(SocialHit::Tab(tab)) => {
                self.social_tab = tab.min(2);
                self.social_search_focused = false;
                // `showPage` conserve `getScrollAmount()`.
            }
            Some(SocialHit::Search) => {
                self.social_search_focused = true;
            }
            Some(SocialHit::Row(idx)) => {
                self.social_search_focused = false;
                if let Some(p) = self.social_players.get(idx) {
                    self.social_selected = Some(p.name.clone());
                }
            }
            Some(SocialHit::Hide(idx)) => {
                if let Some(name) = self.social_players.get(idx).map(|p| p.name.clone()) {
                    self.social_manager.hide_player(&name);
                    self.social_selected = Some(name);
                }
            }
            Some(SocialHit::Show(idx)) => {
                if let Some(name) = self.social_players.get(idx).map(|p| p.name.clone()) {
                    self.social_manager.show_player(&name);
                    self.social_selected = Some(name);
                }
            }
            // `ChatReportScreen` / `ReportingContext` ne sont pas portés : le
            // bouton est toujours inactif (aucune action simulée).
            Some(SocialHit::Report(_)) | Some(SocialHit::BlockingHint) => {}
            Some(SocialHit::Scrollbar) => {}
            None => {
                self.social_search_focused = false;
            }
        }
    }

    /// Cible de clic qui joue `ui.button.click` (`App::ui_click_target`).
    pub(crate) fn social_click_target(&self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> bool {
        let l = social::social_interactions_layout(gw, gh, scale);
        let state = self.social_state();
        match social::hit_test(&l, &state, scale, (mx, my)) {
            Some(SocialHit::Tab(_))
            | Some(SocialHit::Hide(_))
            | Some(SocialHit::Show(_))
            | Some(SocialHit::Report(_))
            | Some(SocialHit::BlockingHint) => true,
            // L'EditBox et la sélection de ligne ne jouent pas de son bouton.
            Some(SocialHit::Search) | Some(SocialHit::Row(_)) | Some(SocialHit::Scrollbar) | None => {
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app
    }

    #[test]
    fn open_close_round_trip() {
        let mut app = test_app();
        app.game_state = GameState::Paused;
        app.open_social_interactions();
        assert_eq!(app.game_state, GameState::SocialInteractions);
        assert_eq!(app.social_prev, GameState::Paused);
        assert_eq!(app.social_tab, social::TAB_ALL);
        app.close_social_interactions();
        assert_eq!(app.game_state, GameState::Paused);
    }

    #[test]
    fn tabs_and_search_focus_click() {
        let mut app = test_app();
        app.game_state = GameState::SocialInteractions;
        app.social_prev = GameState::Paused;
        let l = social::social_interactions_layout(320.0, 240.0, 1.0);
        let center = |r: [f32; 4]| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);

        let (x, y) = center(l.tabs[1]);
        app.on_click_social(x, y, 1.0, 320.0, 240.0);
        assert_eq!(app.social_tab, social::TAB_HIDDEN);

        let (x, y) = center(l.search);
        app.on_click_social(x, y, 1.0, 320.0, 240.0);
        assert!(app.social_search_focused);

        // Clic hors champ → défocus.
        app.on_click_social(5.0, 230.0, 1.0, 320.0, 240.0);
        assert!(!app.social_search_focused);
    }

    #[test]
    fn wheel_is_clamped_by_visible_rows() {
        let mut app = test_app();
        app.social_prev = GameState::Paused;
        app.social_players = vec![
            social::SocialPlayer::new("a"),
            social::SocialPlayer::new("b"),
            social::SocialPlayer::new("c"),
            social::SocialPlayer::new("d"),
        ];
        app.social_tab = social::TAB_ALL;
        app.social_scroll_wheel(-1.0, 240.0);
        assert_eq!(app.social_scroll, 18.0);
        app.social_scroll_wheel(-100.0, 240.0);
        assert_eq!(app.social_scroll, social::max_scroll(4, 240.0));
        app.social_scroll_wheel(100.0, 240.0);
        assert_eq!(app.social_scroll, 0.0);
    }

    #[test]
    fn hide_click_updates_local_manager() {
        let mut app = test_app();
        app.social_players = vec![
            social::SocialPlayer::self_player("Player"),
            social::SocialPlayer {
                reportable: true,
                recent_messages: true,
                ..social::SocialPlayer::new("alice")
            },
        ];
        // Sans backend multijoueur, le bouton est inactif : un clic sur la
        // ligne sélectionne, mais ne masque pas.
        let l = social::social_interactions_layout(320.0, 240.0, 1.0);
        let b = social::row_buttons(&l, 1.0, 1, 0.0);
        app.on_click_social(b[0][0] + 2.0, b[0][1] + 2.0, 1.0, 320.0, 240.0);
        assert!(!app.social_manager.is_hidden("alice"));
        assert_eq!(app.social_selected.as_deref(), Some("alice"));
    }
}
