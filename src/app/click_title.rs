// app/click_title.rs - clics des ecrans MainMenu / Paused, de l'ecran de mort
// et de « Open to LAN » (+ actions : Start LAN, confirmation de mort).
use crate::*;
use winit::event_loop::ActiveEventLoop;

impl App {
    /// Clics des ecrans MainMenu et Paused.
    pub fn on_click_title(
        &mut self,
        event_loop: &ActiveEventLoop,
        mx: f32,
        my: f32,
        scale: f32,
        gw: f32,
        gh: f32,
    ) {
        match self.game_state {
            GameState::MainMenu => {
                // Le copyright (bas-droite) est un bouton Vanilla qui ouvre les crédits.
                if let Some(r) = &self.renderer {
                    let cr = "By Unstasium";
                    let cw = r.gui.text_width(cr, scale);
                    let rect = [
                        gw * scale - cw - 2.0 * scale,
                        (gh - 10.0) * scale,
                        cw,
                        10.0 * scale,
                    ];
                    if menu::hit(rect, mx, my) {
                        self.credits_scroll = 0.0;
                        self.credits_prev = GameState::MainMenu;
                        self.game_state = GameState::Credits;
                        return;
                    }
                }
                let l = menu::MainMenuLayout::new(gw, gh, scale);
                if menu::hit(l.single, mx, my) {
                    self.world_search.clear();
                    self.world_search_focused = true;
                    self.world_saves = saves::list();
                    self.world_selected = None;
                    self.game_state = GameState::SelectWorld;
                } else if menu::hit(l.multi, mx, my) {
                    self.servers = servers::list();
                    self.server_selected = None;
                    self.game_state = GameState::Multiplayer;
                } else if menu::hit(l.options, mx, my) {
                    self.prev_game_state = Some(GameState::MainMenu);
                    self.game_state = GameState::Settings;
                } else if menu::hit(l.quit, mx, my) {
                    event_loop.exit();
                } else if menu::hit(l.lang, mx, my) {
                    // ImageButton langue (`TitleScreen.init` → LanguageSelectScreen) :
                    // « Done » et Échap reviennent à `language_prev` = TitleScreen.
                    self.select_current_language();
                    self.language_prev = GameState::MainMenu;
                    self.game_state = GameState::Language;
                } else if menu::hit(l.access, mx, my) {
                    // ImageButton accessibilité (Vanilla → AccessibilityOptionsScreen ;
                    // ce moteur ouvre l'écran d'accueil Accessibilité, qui revient au
                    // titre via `finish_onboarding`).
                    self.game_state = GameState::Onboarding;
                } else if menu::hit(l.realms, mx, my) {
                    // Realms est un service en ligne absent du moteur : message
                    // localisé plutôt qu'un bouton mort.
                    let title = crate::ui::lang_or("menu.online", "Minecraft Realms");
                    let fr = crate::minecraft_data::active_locale().starts_with("fr");
                    let message = if fr {
                        "Minecraft Realms n'est pas disponible dans cette version."
                    } else {
                        "Minecraft Realms is not available in this build."
                    };
                    self.open_message(&title, message);
                }
                // multi : géré par le bouton Multijoueur ci-dessus
            }
            GameState::Paused => {
                let l = pause::pause_layout(gw, gh, scale);
                if menu::hit(l.back, mx, my) {
                    self.game_state = GameState::Playing;
                    self.grab_mouse();
                } else if menu::hit(l.options, mx, my) {
                    self.prev_game_state = Some(GameState::Paused);
                    self.game_state = GameState::Settings;
                } else if menu::hit(l.lan, mx, my) {
                    // Vanilla : la cellule est « Open to LAN » en solo et
                    // « Player Reporting » en multijoueur (→ écran social).
                    if l.multiplayer {
                        self.open_social_interactions();
                    } else {
                        self.lan_state = sharetolan::ShareToLanState::new(0, false);
                        self.game_state = GameState::ShareToLan;
                    }
                } else if menu::hit(l.advancements, mx, my) {
                    self.adv_tab = 0;
                    self.adv_prev = GameState::Paused;
                    self.game_state = GameState::Advancements;
                } else if menu::hit(l.statistics, mx, my) {
                    self.stats_tab = 0;
                    self.stats_scroll = 0.0;
                    self.game_state = GameState::Statistics;
                } else if menu::hit(l.feedback, mx, my) {
                    self.open_confirm_link("https://aka.ms/javafeedback?ref=game", true);
                } else if menu::hit(l.report_bugs, mx, my) {
                    self.open_confirm_link("https://aka.ms/JavaBugReport", true);
                } else if menu::hit(l.quit, mx, my) {
                    self.leave_world_to_title();
                }
            }
            _ => {}
        }
    }

    // ───────────────────────────── Écran de mort ─────────────────────────────

    /// Clics de l'écran de mort (overlay `dead` en `GameState::Playing`) :
    /// « Respawn » et « Title Screen », une fois le délai de 20 **ticks** écoulé.
    pub fn on_death_click(&mut self, mx: f32, my: f32) {
        let Some((sw, sh)) = self.renderer.as_ref().map(|r| r.screen_size()) else {
            return;
        };
        let scale = menu::gui_scale(sw, sh);
        let l = death::death_layout(sw as f32 / scale, sh as f32 / scale, scale);
        match death::death_button_at(&l, death::buttons_active(self.death_ticks), mx, my) {
            Some(death::DeathAction::Respawn) => {
                // Même chemin que la touche R (`respawn_player`).
                self.respawn_player();
                self.grab_mouse();
            }
            Some(death::DeathAction::TitleScreen) => self.open_death_title_confirm(),
            None => {}
        }
    }

    /// Ouvre la `ConfirmScreen` du DeathScreen (`deathScreen.titleScreen` →
    /// `handleExitToTitleScreen`) : oui = quitter vers l'écran titre, non = respawn.
    ///
    /// Le `ConfirmScreen` **remplace** le DeathScreen (Vanilla `setScreen(confirmscreen)`) :
    /// `dead` retombe et `confirm_prev = Playing` sert de marqueur (voir
    /// [`Self::death_confirm_open`]). Le délai de 20 ticks de `ConfirmScreen.setDelay(20)`
    /// n'est pas reproduit : notre `ConfirmScreen` n'a pas de délai.
    pub fn open_death_title_confirm(&mut self) {
        self.confirm_title = death::quit_confirm_title().to_string();
        self.confirm_lines = Vec::new(); // CommonComponents.EMPTY
        self.confirm_yes = death::title_screen_text().to_string();
        self.confirm_no = death::respawn_text(false).to_string();
        self.confirm_action = ConfirmAction::None;
        self.confirm_link_url = None;
        self.confirm_link_trusted = false;
        self.confirm_prev = Some(GameState::Playing); // marqueur : confirmation de mort
        self.dead = false;
        self.death_ticks = 0;
        self.game_state = GameState::Confirm;
    }

    /// La `ConfirmScreen` courante est-elle celle du DeathScreen ? (`confirm_prev`
    /// = `Playing` est le marqueur posé par [`Self::open_death_title_confirm`].)
    pub fn death_confirm_open(&self) -> bool {
        self.game_state == GameState::Confirm
            && self.confirm_prev == Some(GameState::Playing)
            && matches!(self.confirm_action, ConfirmAction::None)
            && self.confirm_link_url.is_none()
    }

    /// Clics de la `ConfirmScreen` de mort (oui = écran titre, non = respawn).
    pub fn on_death_confirm_click(&mut self, mx: f32, my: f32) {
        let Some((sw, sh)) = self.renderer.as_ref().map(|r| r.screen_size()) else {
            return;
        };
        let scale = menu::gui_scale(sw, sh);
        let gw = sw as f32 / scale;
        let gh = sh as f32 / scale;
        let l = confirm::confirm_layout_lines(gw, gh, scale, self.confirm_lines.len());
        if menu::hit(l.yes, mx, my) {
            self.death_confirm_yes();
        } else if menu::hit(l.no, mx, my) {
            self.death_confirm_no();
        }
    }

    /// « Oui » du confirm de mort : sauvegarde puis écran titre
    /// (Vanilla `exitToTitleScreen`).
    pub fn death_confirm_yes(&mut self) {
        self.confirm_prev = None;
        self.leave_world_to_title();
    }

    /// « Non » du confirm de mort : respawn (`minecraft.player.respawn(); setScreen(null)`).
    pub fn death_confirm_no(&mut self) {
        self.confirm_prev = None;
        self.game_state = GameState::Playing;
        self.respawn_player();
        self.grab_mouse();
    }

    // ─────────────────────────── Open to LAN ─────────────────────────────────

    /// Clics de « Open to LAN » (`ShareToLanScreen`) : champ port (focus/défocus),
    /// CycleButtons, « Start LAN World » (si le port est valide) et « Cancel ».
    ///
    /// NB : le dispatch de `GameState::ShareToLan` est intercepté dans
    /// `app/events.rs` (avant `on_menu_click`) pour brancher le champ de port ;
    /// la branche homologue de `app/click_misc.rs` ne reçoit donc plus ces clics.
    pub fn on_click_sharetolan(&mut self, mx: f32, my: f32) {
        let Some((sw, sh)) = self.renderer.as_ref().map(|r| r.screen_size()) else {
            return;
        };
        let scale = menu::gui_scale(sw, sh);
        let gw = sw as f32 / scale;
        let gh = sh as f32 / scale;
        let l = sharetolan::sharetolan_layout(gw, gh, scale);

        // EditBox : clic sur le champ → focus (+ curseur) ; clic ailleurs → défocus.
        if menu::hit(l.port_box, mx, my) {
            self.lan_state.focus_port();
            return;
        }
        self.lan_state.blur_port();

        if menu::hit(l.cancel, mx, my) {
            // `lastScreen` : retour au menu pause.
            self.game_state = GameState::Paused;
        } else if menu::hit(l.start, mx, my) {
            // Bouton inactif si le port est invalide (Vanilla `button.active = false`).
            self.start_lan_world();
        } else if menu::hit(l.game_mode, mx, my) {
            // CycleButton.onPress : avance de 1 (Maj recule — non géré).
            self.lan_state.cycle_game_mode(true);
        } else if menu::hit(l.allow_commands, mx, my) {
            self.lan_state.toggle_allow_commands();
        }
    }

    /// Bouton « Start LAN World » : pousse le message de chat Vanilla
    /// `commands.publish.started` puis revient au jeu (`setScreen(null)`).
    ///
    /// **La publication réseau n'existe pas encore** : aucun serveur intégré
    /// n'est démarré (`IntegratedServer.publishServer`), on n'exécute donc que
    /// le chemin visible de Vanilla. Renvoie `false` si le port est invalide
    /// (bouton inactif).
    pub fn start_lan_world(&mut self) -> bool {
        if !self.lan_state.start_enabled() {
            return false;
        }
        let line = sharetolan::host_port_line(self.lan_state.port);
        self.chat_messages.push(chatscreen::ChatLine::plain(line));
        self.game_state = GameState::Playing;
        self.grab_mouse();
        true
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

    /// « Start LAN World » : message de chat `commands.publish.started` avec le
    /// port substitué, puis retour au jeu.
    #[test]
    fn start_lan_world_pushes_chat_and_resumes() {
        let mut app = test_app();
        app.game_state = GameState::Paused;
        app.lan_state = sharetolan::ShareToLanState::new(0, false);
        app.lan_state.set_port_text(""); // champ vide → port auto valide
        assert!(app.start_lan_world());
        assert_eq!(app.game_state, GameState::Playing);
        let last = app.chat_messages.lines().last().expect("message de chat");
        assert!(last.text.contains("port"), "{}", last.text);
        assert!(
            last.text.contains(&app.lan_state.port.to_string()),
            "{}",
            last.text
        );
    }

    /// Port invalide → bouton inactif : pas de message, pas de retour au jeu.
    #[test]
    fn start_lan_world_refuses_invalid_port() {
        let mut app = test_app();
        app.game_state = GameState::Paused;
        app.lan_state.set_port_text("42"); // < 1024 → invalide
        assert!(!app.start_lan_world());
        assert_eq!(app.game_state, GameState::Paused);
        assert!(app.chat_messages.lines().is_empty());
    }

    /// Confirmation de mort : marqueur, libellés Vanilla, oui → titre, non → respawn.
    #[test]
    fn death_confirm_flow_markers() {
        let mut app = test_app();
        app.game_state = GameState::Playing;
        app.dead = true;
        app.open_death_title_confirm();
        assert_eq!(app.game_state, GameState::Confirm);
        assert!(!app.dead);
        assert!(app.death_confirm_open());
        assert_eq!(app.confirm_prev, Some(GameState::Playing));
        assert_eq!(app.confirm_yes, death::title_screen_text());
        assert_eq!(app.confirm_no, death::respawn_text(false));
        assert!(app.confirm_lines.is_empty());

        // « Non » → respawn (retour en jeu, plus de mort en attente).
        app.death_confirm_no();
        assert_eq!(app.game_state, GameState::Playing);
        assert!(!app.death_confirm_open());
        assert!(!app.dead);

        // « Oui » → écran titre (sauvegarde sans monde ouvert = no-op).
        app.dead = true;
        app.game_state = GameState::Playing;
        app.open_death_title_confirm();
        app.death_confirm_yes();
        assert_eq!(app.game_state, GameState::MainMenu);
        assert!(!app.dead);
        assert!(!app.death_confirm_open());
        assert_eq!(app.confirm_prev, None);
    }

    /// « Oui » du confirm de mort décharge aussi le monde/les entités (plus
    /// d'entités visibles au menu titre, état propre pour un nouveau monde).
    #[test]
    fn death_confirm_yes_decharge_le_monde() {
        let mut app = test_app();
        app.game_state = GameState::Playing;
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 65.0, 0.5)));
        let mut rng = 11u32;
        app.mobs.push(Mob::new(
            crate::entity::registry::MobKind::Sheep,
            Vector3::new(1.5, 65.0, 1.5),
            &mut rng,
        ));
        app.dead = true;
        app.open_death_title_confirm();
        app.death_confirm_yes();
        assert_eq!(app.game_state, GameState::MainMenu);
        assert!(app.mobs.is_empty(), "entités du monde précédent retirées");
        assert!(app.player.is_none());
        assert!(!app.dead);
        assert!(!app.death_confirm_open());
    }

    /// Une confirmation ordinaire (suppression de monde) n'est pas prise pour
    /// la confirmation de mort.
    #[test]
    fn ordinary_confirm_is_not_death_confirm() {
        let mut app = test_app();
        app.game_state = GameState::Confirm;
        app.confirm_prev = Some(GameState::SelectWorld);
        assert!(!app.death_confirm_open());
    }
}
