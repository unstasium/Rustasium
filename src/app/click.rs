// app/click.rs - dispatcher des clics de menus par groupe d'ecrans.
use crate::*;
use crate::ui::screens::spectator::{self, MenuAction, PlayerEntry, TeamEntry};
use winit::event_loop::ActiveEventLoop;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

impl App {
    /// Gere un clic souris dans les menus
    pub fn on_menu_click(&mut self, event_loop: &ActiveEventLoop, mx: f32, my: f32) {
        let (sw, sh) = match &self.renderer {
            Some(r) => r.screen_size(),
            None => return,
        };
        let scale = menu::gui_scale(sw, sh);
        let gw = sw as f32 / scale;
        let gh = sh as f32 / scale;

        match self.game_state {
            GameState::MainMenu | GameState::Paused => {
                self.on_click_title(event_loop, mx, my, scale, gw, gh)
            }
            GameState::Settings | GameState::OptionsSub => {
                self.on_click_options(mx, my, scale, gw, gh)
            }
            GameState::SelectWorld
            | GameState::CreateWorld
            | GameState::GameRules
            | GameState::DataPacks => self.on_click_worlds(mx, my, scale, gw, gh),
            GameState::Multiplayer | GameState::EditServer | GameState::DirectJoinServer => {
                self.on_click_multiplayer(mx, my, scale, gw, gh)
            }
            GameState::Confirm
            | GameState::KeyBinds
            | GameState::Language
            | GameState::Credits
            | GameState::Telemetry
            | GameState::Experiments
            | GameState::ShareToLan
            | GameState::Statistics
            | GameState::Onboarding
            | GameState::Advancements
            | GameState::SocialInteractions
            | GameState::Popup => self.on_click_misc(mx, my, scale, gw, gh),
            _ => {}
        }
    }
}

impl App {
    /// Clic gauche dans le chat ouvert (`ChatScreen.mouseClicked`) : un lien
    /// web cliqué ouvre `ConfirmLinkScreen` (si `options.chat.linksPrompt`)
    /// ou directement le navigateur (`Screen.openLink`). Le chat est refermé
    /// comme quand `minecraft.setScreen(ConfirmLinkScreen)` remplace
    /// `ChatScreen` (`ChatScreen.onClose` remet le défilement à zéro).
    pub(crate) fn on_chat_click(&mut self, mx: f32, my: f32) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        let (sw, sh) = renderer.screen_size();
        let scale = menu::gui_scale(sw, sh);
        let gh = sh as f32 / scale;
        let opts = chatscreen::ChatOptions::from_options(&self.opts);
        let Some(url) = chatscreen::chat_link_at(
            &renderer.gui,
            scale,
            gh,
            self.chat_messages.lines(),
            self.chat_scroll,
            self.chat_open,
            &opts,
            mx,
            my,
        ) else {
            return;
        };
        self.chat_open = false;
        chatscreen::reset_chat_scroll(&mut self.chat_scroll, &mut self.chat_unread);
        if opts.link_prompt_required() {
            self.open_confirm_link(&url, false);
        } else {
            crate::app::settings::open_url(&url);
        }
    }
}

// ────────────────────────── Menu spectateur ──────────────────────────

impl App {
    /// Conditions d'ouverture du menu : en jeu, spectateur, vivant et sans chat.
    pub fn spectator_interactive(&self) -> bool {
        self.game_state == GameState::Playing
            && self.game_mode == crate::gamerules::GameMode::Spectator
            && !self.dead
            && !self.chat_open
    }

    /// Roster listé dans « Teleport to Player ».
    ///
    /// Vanilla filtre les `PlayerInfo` en mode spectateur ; ce port n'a pas de
    /// clients distants, le joueur local est donc la seule entrée disponible
    /// (sans lui, la catégorie serait vide et le menu inutilisable).
    fn spectator_roster(&self) -> Vec<PlayerEntry> {
        let pos = self
            .player
            .as_ref()
            .map(|p| [p.position.x, p.position.y, p.position.z]);
        vec![PlayerEntry::new(
            self.player_name.clone(),
            spectator::DEFAULT_SKIN,
            pos,
        )]
    }

    /// Équipes du scoreboard restreintes aux joueurs listés
    /// (`TeleportToTeamMenuCategory.createTeamEntries`).
    fn spectator_teams(&self, roster: &[PlayerEntry]) -> Vec<TeamEntry> {
        let Ok(world) = self.world.lock() else {
            return Vec::new();
        };
        let mut teams: Vec<TeamEntry> = Vec::new();
        for team in world.scoreboard.teams.values() {
            let players: Vec<PlayerEntry> = team
                .members
                .iter()
                .filter_map(|m| roster.iter().find(|p| &p.name == m).cloned())
                .collect();
            if players.is_empty() {
                continue;
            }
            let color = crate::command::components::NAMED_COLORS
                .iter()
                .find(|(name, _, _)| *name == team.color)
                .map(|(_, _, rgb)| *rgb);
            teams.push(TeamEntry {
                id: team.name.clone(),
                display_name: team.display_name.clone(),
                color,
                players,
            });
        }
        teams.sort_by(|a, b| a.id.cmp(&b.id));
        teams
    }

    /// Ouvre le menu sur la racine (`new SpectatorMenu` / `onMiddleClick`).
    pub fn spectator_open(&mut self) {
        let players = self.spectator_roster();
        let teams = self.spectator_teams(&players);
        self.spectator_menu.open(players, teams);
    }

    /// Clic sur un slot : premier clic = sélection, second = action.
    fn spectator_handle_slot(&mut self, slot: i32) {
        let action = self.spectator_menu.select_slot(slot);
        self.spectator_apply_action(action);
    }

    /// Exécute l'action du menu (`selectItem`).
    fn spectator_apply_action(&mut self, action: MenuAction) {
        if let MenuAction::Teleport(entry) = action {
            // `ServerboundTeleportToEntityPacket` : le serveur déplace le
            // spectateur sur l'entité. Sans clients distants, seule la
            // position connue du roster peut être appliquée ; viser le joueur
            // local est une identité.
            if entry.name != self.player_name {
                if let (Some(p), Some(pos)) = (&mut self.player, entry.position) {
                    let pos = cgmath::Point3::new(pos[0], pos[1], pos[2]);
                    p.position = pos;
                    p.prev_position = pos;
                    p.velocity = cgmath::Vector3::new(0.0, 0.0, 0.0);
                }
            }
        }
    }

    /// Clic molette en mode spectateur (`MouseHandler` l.111 →
    /// `SpectatorGui.onMouseMiddleClick`). Retourne `true` si l'événement est
    /// consommé ; les autres boutons ne sont jamais interceptés.
    ///
    /// `onMouseMiddleClick` : `lastSelectionTime = now` ; si le menu est déjà
    /// ouvert, `selectSlot(selectedSlot)` (aucun slot sélectionné → rien), sinon
    /// `new SpectatorMenu(this)`. Aucune position de souris n'est utilisée.
    pub fn spectator_mouse_press(&mut self, button: MouseButton) -> bool {
        if button != MouseButton::Middle || !self.spectator_interactive() {
            return false;
        }
        if !self.spectator_menu.is_open() {
            self.spectator_open();
        } else {
            let action = self.spectator_menu.activate_selected();
            self.spectator_apply_action(action);
        }
        true
    }

    /// Molette : `SpectatorGui.onMouseScrolled(-i)` (haut = précédent).
    pub fn spectator_wheel(&mut self, delta: f32) -> bool {
        if !self.spectator_interactive() || !self.spectator_menu.is_open() {
            return false;
        }
        if delta != 0.0 {
            self.spectator_menu.scroll_selection(-delta.signum() as i32);
        }
        true
    }

    /// Touches 1..9 (`Minecraft.handleKeybinds` l.1841 →
    /// `onHotbarSelected(i)`). Une touche ouvre le menu s'il est fermé, sinon
    /// elle sélectionne le slot `i`. Aucune autre touche n'est traitée : ni
    /// Échap, ni flèches, ni Entrée/Espace (absents de `SpectatorGui` /
    /// `SpectatorMenu`).
    pub fn spectator_key(&mut self, key: KeyCode, pressed: bool) -> bool {
        if !self.spectator_interactive() || !pressed {
            return false;
        }
        let Some(slot) = hotbar_slot(key) else {
            return false;
        };
        if self.spectator_menu.is_open() {
            self.spectator_handle_slot(slot);
        } else {
            self.spectator_open();
        }
        true
    }
}

/// Touche 1..9 → index de slot 0..8 (`options.keyHotbarSlots`).
fn hotbar_slot(key: KeyCode) -> Option<i32> {
    match key {
        KeyCode::Digit1 => Some(0),
        KeyCode::Digit2 => Some(1),
        KeyCode::Digit3 => Some(2),
        KeyCode::Digit4 => Some(3),
        KeyCode::Digit5 => Some(4),
        KeyCode::Digit6 => Some(5),
        KeyCode::Digit7 => Some(6),
        KeyCode::Digit8 => Some(7),
        KeyCode::Digit9 => Some(8),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamerules::GameMode;

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app.game_state = GameState::Playing;
        app.game_mode = GameMode::Spectator;
        app.player_name = "Steve".to_string();
        app
    }

    /// Hors spectateur, le menu ne capte aucun bouton ni touche. Même en
    /// spectateur, les clics gauche/droit restent au jeu.
    #[test]
    fn hors_spectateur_aucune_capture() {
        let mut app = App::new();
        app.audio = None;
        app.game_state = GameState::Playing;
        app.game_mode = GameMode::Survival;
        assert!(!app.spectator_mouse_press(MouseButton::Middle));
        assert!(!app.spectator_mouse_press(MouseButton::Right));
        assert!(!app.spectator_mouse_press(MouseButton::Left));
        assert!(!app.spectator_menu.is_open());
        assert!(!app.spectator_wheel(1.0));
        assert!(!app.spectator_key(KeyCode::Digit1, true));
        // En menu principal non plus.
        app.game_state = GameState::MainMenu;
        app.game_mode = GameMode::Spectator;
        assert!(!app.spectator_mouse_press(MouseButton::Middle));
        assert!(!app.spectator_menu.is_open());
        // En spectateur, gauche/droit ne sont jamais interceptés.
        app.game_state = GameState::Playing;
        assert!(!app.spectator_mouse_press(MouseButton::Left));
        assert!(!app.spectator_mouse_press(MouseButton::Right));
    }

    /// `MouseHandler` l.111 : clic molette ouvre ; menu ouvert → rejoue le slot
    /// sélectionné (`onMouseMiddleClick`). Les touches 1..9 sélectionnent puis,
    /// sur le même slot, exécutent.
    #[test]
    fn clic_molette_ouvre_et_teleporte() {
        let mut app = test_app();
        assert!(app.spectator_mouse_press(MouseButton::Middle));
        assert!(app.spectator_menu.is_open());
        assert_eq!(app.spectator_menu.category(), spectator::Category::Root);

        // Aucun slot sélectionné : un second clic molette ne fait que relancer
        // le minuteur (`selectSlot(-1)`).
        assert!(app.spectator_mouse_press(MouseButton::Middle));
        assert_eq!(app.spectator_menu.selected_slot(), -1);
        assert!(app.spectator_menu.is_open());
        // Clic gauche/droit non captés.
        assert!(!app.spectator_mouse_press(MouseButton::Left));
        assert!(!app.spectator_mouse_press(MouseButton::Right));

        // Slot 0 = « Teleport to Player » : 1 sélectionne, 1 exécute.
        assert!(app.spectator_key(KeyCode::Digit1, true));
        assert_eq!(app.spectator_menu.selected_slot(), 0);
        assert!(app.spectator_key(KeyCode::Digit1, true));
        assert_eq!(app.spectator_menu.category(), spectator::Category::Players);

        // Slot 0 = premier joueur : 1 sélectionne, le clic molette exécute.
        assert!(app.spectator_key(KeyCode::Digit1, true));
        assert_eq!(app.spectator_menu.selected_slot(), 0);
        assert!(app.spectator_mouse_press(MouseButton::Middle));
        assert!(!app.spectator_menu.is_open(), "le téléport ferme le menu");
    }

    /// Touches 1..9 et molette uniquement : Échap/flèches/Entrée ne sont pas
    /// des commandes de `SpectatorGui` (aucun `keyPressed`).
    #[test]
    fn touches_1_a_9_et_molette_seulement() {
        let mut app = test_app();
        app.spectator_open();
        assert!(app.spectator_menu.is_open());

        // Touches non prises en charge : non consommées, sélection inchangée.
        assert!(!app.spectator_key(KeyCode::Escape, true));
        assert!(!app.spectator_key(KeyCode::ArrowRight, true));
        assert!(!app.spectator_key(KeyCode::ArrowLeft, true));
        assert!(!app.spectator_key(KeyCode::Enter, true));
        assert!(!app.spectator_key(KeyCode::Space, true));
        assert_eq!(app.spectator_menu.selected_slot(), -1);
        assert!(app.spectator_menu.is_open(), "Échap n'est pas géré par le menu");

        // 1 sélectionne le slot 0.
        assert!(app.spectator_key(KeyCode::Digit1, true));
        assert_eq!(app.spectator_menu.selected_slot(), 0);
        // Molette bas (+1) saute les vides/désactivés jusqu'à « fermer ».
        assert!(app.spectator_wheel(-1.0));
        assert_eq!(app.spectator_menu.selected_slot(), 8);
        // 9 rejoue le slot 8 déjà sélectionné → Close.
        assert!(app.spectator_key(KeyCode::Digit9, true));
        assert!(!app.spectator_menu.is_open());
    }

    /// Une touche 1..9 ouvre le menu quand il est fermé (`onHotbarSelected`
    /// crée `new SpectatorMenu(this)` sans sélectionner de slot).
    #[test]
    fn touche_hotbar_ouvre_sans_selectionner() {
        let mut app = test_app();
        assert!(!app.spectator_menu.is_open());
        assert!(app.spectator_key(KeyCode::Digit5, true));
        assert!(app.spectator_menu.is_open());
        assert_eq!(app.spectator_menu.selected_slot(), -1);
    }
}
