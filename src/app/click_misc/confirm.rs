// app/click_misc/confirm.rs - clics de l'ecran Confirm (ConfirmScreen et
// ConfirmLinkScreen).
use crate::*;

impl App {
    /// Ouvre une `ConfirmLinkScreen` (`ConfirmLinkScreen.confirmLinkNow`).
    ///
    /// `trusted = true` : lien de confiance (menu pause, crédits, options,
    /// télémetrie, interactions sociales) → titre `chat.link.confirmTrusted`,
    /// bouton oui `chat.link.open`, bouton non `gui.cancel`, sans
    /// avertissement. `trusted = false` : clic de lien dans le chat → titre
    /// `chat.link.confirm`, bouton oui `gui.yes`, bouton non `gui.no` et
    /// avertissement `chat.link.warning`.
    ///
    /// Le retour (« Oui », « Copier », « Non », Échap) revient à l'écran
    /// courant (`confirm_prev`), comme `minecraft.setScreen(previous)` dans le
    /// callback Vanilla.
    pub(crate) fn open_confirm_link(&mut self, url: &str, trusted: bool) {
        let confirm_key = if trusted {
            "chat.link.confirmTrusted"
        } else {
            "chat.link.confirm"
        };
        let fallback = if trusted {
            "Do you want to open this link or copy it to your clipboard?"
        } else {
            "Are you sure you want to open the following website?"
        };
        let message = crate::ui::lang_or(confirm_key, fallback);
        self.confirm_title = format!("{message} {url}");
        self.confirm_lines = vec![url.to_string()];
        self.confirm_yes = if trusted {
            crate::ui::lang_or("chat.link.open", "Open in browser")
        } else {
            crate::ui::lang_or("gui.yes", "Yes")
        };
        self.confirm_no = if trusted {
            crate::ui::lang_or("gui.cancel", "Cancel")
        } else {
            crate::ui::lang_or("gui.no", "No")
        };
        self.confirm_action = ConfirmAction::OpenLink;
        self.confirm_link_url = Some(url.to_string());
        self.confirm_link_trusted = trusted;
        self.confirm_prev = Some(self.game_state);
        self.game_state = GameState::Confirm;
    }

    /// Termine la `ConfirmLinkScreen` en revenant à l'écran précédent.
    fn close_confirm_link(&mut self) -> Option<String> {
        let url = self.confirm_link_url.take();
        self.confirm_link_trusted = false;
        self.game_state = self.confirm_prev.unwrap_or(GameState::MainMenu);
        url
    }

    pub(super) fn on_click_confirm(&mut self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) {
        if self.confirm_link_url.is_some() {
            let l = confirm_link::confirm_link_layout_lines(
                gw,
                gh,
                scale,
                self.confirm_lines.len(),
            );
            match confirm_link::link_button_at(&l, mx, my) {
                Some(confirm_link::ConfirmLinkButton::Yes) => {
                    if let Some(url) = self.close_confirm_link() {
                        crate::app::settings::open_url(&url);
                    }
                }
                Some(confirm_link::ConfirmLinkButton::Copy) => {
                    if let Some(url) = self.close_confirm_link() {
                        crate::app::settings::copy_to_clipboard(&url);
                    }
                }
                Some(confirm_link::ConfirmLinkButton::No) => {
                    self.close_confirm_link();
                }
                None => {}
            }
            return;
        }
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
                ConfirmAction::None | ConfirmAction::OpenLink => {
                    self.game_state = self.confirm_prev.unwrap_or(GameState::MainMenu);
                }
            }
        } else if menu::hit(l.no, mx, my) {
            self.game_state = self.confirm_prev.unwrap_or(GameState::MainMenu);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn center(r: [f32; 4]) -> (f32, f32) {
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    #[test]
    fn lien_de_confiance_libelles_et_retour() {
        let mut app = App::new();
        app.game_state = GameState::Paused;
        app.open_confirm_link("https://aka.ms/javafeedback?ref=game", true);
        assert_eq!(app.game_state, GameState::Confirm);
        assert!(app.confirm_link_url.is_some());
        assert!(app.confirm_link_trusted);
        assert_eq!(app.confirm_action, ConfirmAction::OpenLink);
        assert!(app.confirm_title.contains("https://aka.ms/javafeedback?ref=game"));
        assert!(app.confirm_title.starts_with(&crate::ui::lang_or(
            "chat.link.confirmTrusted",
            "Do you want to open this link or copy it to your clipboard?"
        )));
        assert_eq!(app.confirm_lines, vec!["https://aka.ms/javafeedback?ref=game".to_string()]);
        assert_eq!(app.confirm_yes, crate::ui::lang_or("chat.link.open", "Open in browser"));
        assert_eq!(app.confirm_no, crate::ui::lang_or("gui.cancel", "Cancel"));
        assert_eq!(app.confirm_prev, Some(GameState::Paused));
        assert!(!app.death_confirm_open());

        // « Non » / « Annuler » → retour à l'écran précédent, sans ouvrir d'URL.
        let l = confirm_link::confirm_link_layout_lines(320.0, 240.0, 1.0, 1);
        let (nx, ny) = center(l.no);
        app.on_click_confirm(nx, ny, 1.0, 320.0, 240.0);
        assert_eq!(app.game_state, GameState::Paused);
        assert!(app.confirm_link_url.is_none());
        assert!(!app.confirm_link_trusted);
    }

    #[test]
    fn lien_chat_non_fiable_avertissement_et_non_confusion_mort() {
        let mut app = App::new();
        app.game_state = GameState::Playing;
        app.open_confirm_link("https://example.com", false);
        assert!(!app.confirm_link_trusted);
        assert_eq!(app.confirm_yes, crate::ui::lang_or("gui.yes", "Yes"));
        assert_eq!(app.confirm_no, crate::ui::lang_or("gui.no", "No"));
        assert!(app.confirm_title.starts_with(&crate::ui::lang_or(
            "chat.link.confirm",
            "Are you sure you want to open the following website?"
        )));
        // Une confirmation de lien ouverte en jeu n'est pas la confirmation de mort.
        assert!(!app.death_confirm_open());

        let l = confirm_link::confirm_link_layout_lines(320.0, 240.0, 1.0, 1);
        let (nx, ny) = center(l.no);
        app.on_click_confirm(nx, ny, 1.0, 320.0, 240.0);
        assert_eq!(app.game_state, GameState::Playing);
        assert!(app.confirm_link_url.is_none());
    }
}
