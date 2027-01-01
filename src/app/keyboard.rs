// app/keyboard.rs - gestion du clavier (chat, touches globales, ecran courant).
use crate::*;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

impl App {
    /// Gere la saisie clavier et retourne true s'il faut interrompre `window_event`.
    pub fn on_keyboard(
        &mut self,
        event_loop: &ActiveEventLoop,
        key: PhysicalKey,
        pressed: bool,
        text: Option<&str>,
    ) -> bool {
        // Écran de chargement (monde ou dimension de portail) : modal,
        // `shouldCloseOnEsc() = false`, aucune touche ne doit atteindre le jeu
        // ou l'écran sous-jacent.
        if self.worlds.loading.is_some() {
            return true;
        }
        // `options.renderFpsChart` = `renderDebug && Screen.hasAltDown()`
        // (`KeyboardHandler.java:395`) : le graphe n'est visible que tant que
        // F3 et Alt sont maintenus, ce n'est pas un basculeur persistant.
        if matches!(
            key,
            PhysicalKey::Code(KeyCode::AltLeft) | PhysicalKey::Code(KeyCode::AltRight)
        ) {
            self.alt_held = pressed;
            if let Some(r) = self.renderer.as_mut() {
                r.set_debug_fps_chart(self.f3_held && self.alt_held);
            }
            return false;
        }
        // Chat ouvert : saisie de texte (prioritaire sur la liste des joueurs,
        // pour que Tab complète au lieu d'ouvrir le panneau Tab).
        if self.chat_open {
            if !pressed {
                return true;
            }
            match key {
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.close_chat();
                }
                PhysicalKey::Code(KeyCode::Enter) => {
                    self.chat_submit();
                }
                PhysicalKey::Code(KeyCode::Backspace) => {
                    self.chat_input.pop();
                }
                // Tab : complétion (préfixe commun ; candidats affichés si plusieurs).
                PhysicalKey::Code(KeyCode::Tab) => {
                    self.chat_tab_complete();
                }
                // Flèches haut/bas : historique borné (`ChatScreen.moveInHistory`).
                PhysicalKey::Code(KeyCode::ArrowUp) => {
                    self.chat_history_move(-1);
                }
                PhysicalKey::Code(KeyCode::ArrowDown) => {
                    self.chat_history_move(1);
                }
                // Défilement du chat (`ChatScreen.keyPressed`) : PageUp/PageDown
                // d'une page moins une ligne, Home = début, End = retour en bas.
                PhysicalKey::Code(
                    KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End,
                ) => {
                    let (total, page) = match &self.renderer {
                        Some(r) => {
                            let (sw, sh) = r.screen_size();
                            let scale = menu::gui_scale(sw, sh);
                            let gh = sh as f32 / scale;
                            let opts = chatscreen::ChatOptions::from_options(&self.opts);
                            chatscreen::chat_scroll_bounds(
                                &r.gui,
                                self.chat_messages.lines(),
                                gh,
                                &opts,
                            )
                        }
                        None => (0, 1),
                    };
                    let delta = chatscreen::page_scroll_delta(page);
                    match key {
                        PhysicalKey::Code(KeyCode::PageUp) => chatscreen::scroll_chat(
                            &mut self.chat_scroll,
                            &mut self.chat_unread,
                            delta,
                            total,
                            page,
                        ),
                        PhysicalKey::Code(KeyCode::PageDown) => chatscreen::scroll_chat(
                            &mut self.chat_scroll,
                            &mut self.chat_unread,
                            -delta,
                            total,
                            page,
                        ),
                        PhysicalKey::Code(KeyCode::Home) => chatscreen::scroll_to_top(
                            &mut self.chat_scroll,
                            &mut self.chat_unread,
                            total,
                            page,
                        ),
                        _ => chatscreen::reset_chat_scroll(
                            &mut self.chat_scroll,
                            &mut self.chat_unread,
                        ),
                    }
                }
                _ => {
                    if let Some(text) = text {
                        for ch in text.chars() {
                            if !ch.is_control() && self.chat_input.len() < 256 {
                                self.chat_input.push(ch);
                            }
                        }
                    }
                }
            }
            return true;
        }

        // Écran de mort (`/kill`) : Entrée/R = respawn ; Échap ouvre la
        // confirmation de sortie (`deathScreen.quit.confirm`) comme le clic sur
        // « Title Screen ». Les clics sont routés par `app/events.rs`.
        if self.dead && self.game_state == GameState::Playing {
            if !pressed {
                return true;
            }
            match key {
                PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::KeyR) => {
                    self.respawn_player();
                    self.grab_mouse();
                }
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.open_death_title_confirm();
                }
                _ => {}
            }
            return true;
        }

        // Confirmation « Quit to title? » du DeathScreen : Entrée = oui
        // (écran titre), Échap = non (respawn), comme `ConfirmScreen.keyPressed`.
        if self.death_confirm_open() {
            if !pressed {
                return true;
            }
            match key {
                PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::Space) => {
                    self.death_confirm_yes();
                }
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.death_confirm_no();
                }
                _ => {}
            }
            return true;
        }

        // Menu spectateur : uniquement les touches 1..9
        // (`Minecraft.handleKeybinds` → `onHotbarSelected`). Aucune autre
        // touche n'est interceptée (Échap ouvre le menu pause comme Vanilla).
        if let PhysicalKey::Code(code) = key {
            if self.spectator_key(code, pressed) {
                return true;
            }
        }

        // Tab (maintenu) : liste des joueurs
        if key == PhysicalKey::Code(KeyCode::Tab) {
            self.tab_open = pressed;
            return true;
        }

        // `key.drop` (Q) : jette un item, Ctrl+Q la pile entière
        // (`Minecraft.handleKeybinds` : `player.drop(Screen.hasControlDown())`).
        if let Some(idx) = crate::data::binds::bind_index("key.drop") {
            if let Some(code) = crate::data::binds::bind_key_code(idx) {
                if key == PhysicalKey::Code(code) {
                    if !pressed {
                        self.drop_key_held = false;
                    } else if !self.drop_key_held {
                        self.drop_key_held = true;
                        let all = self.input_state.is_key_pressed(KeyCode::ControlLeft)
                            || self.input_state.is_key_pressed(KeyCode::ControlRight);
                        if self.game_state == GameState::Playing {
                            self.drop_held_item(all);
                        } else if self.container.is_some() {
                            // `AbstractContainerScreen.keyPressed` : THROW du
                            // slot survolé.
                            self.container_throw_hovered(all);
                        }
                    }
                    return true;
                }
            }
        }

        // F3 est **maintenu** pour les combos Vanilla (F3+F4). Le relâchement
        // ferme `GameModeSwitcherScreen` et applique le mode survolé
        // (`checkToClose` + `switchToHoveredGameMode`).
        const GM_ICONS: [crate::gamerules::GameMode; 4] = [
            crate::gamerules::GameMode::Creative,
            crate::gamerules::GameMode::Survival,
            crate::gamerules::GameMode::Adventure,
            crate::gamerules::GameMode::Spectator,
        ];
        if key == PhysicalKey::Code(KeyCode::F3) {
            self.f3_held = pressed;
            if let Some(r) = self.renderer.as_mut() {
                // Alt+F3 : graphe FPS maintenu (`hasAltDown`).
                r.set_debug_fps_chart(self.f3_held && self.alt_held);
            }
            if pressed {
                // `KeyboardHandler` : `handledDebugKey` est remis à faux à
                // chaque appui F3 ; un combo F3+X traité le passe à vrai pour
                // que le relâchement de F3 ne bascule pas le menu debug.
                self.debug_key_handled = false;
            } else if self.gm_switcher_open {
                let mode = GM_ICONS[self.gm_hovered.min(3)];
                self.gm_switcher_open = false;
                self.debug_key_handled = true;
                // `switchToHoveredGameMode` n'envoie la commande que si le mode
                // choisi diffère du mode courant.
                if mode != self.game_mode {
                    self.set_game_mode(mode);
                    self.chat_messages.push(chatscreen::ChatLine::system(format!(
                        "Game mode: {}",
                        mode.display()
                    )));
                }
            } else if self.debug_key_handled {
                // Combo F3+F4/F3+B/... : Vanilla ne bascule pas `renderDebug`.
                self.debug_key_handled = false;
            } else if self.game_state == GameState::Playing {
                // Vanilla bascule `options.renderDebug` au **relâchement** de
                // F3 (et seulement sans écran ouvert).
                self.debug_open = !self.debug_open;
            }
            return true;
        }
        if !pressed {
            return true;
        }

        // `debugFpsMeterKeyPress` : quand le pie chart F3+Maj est affiché
        // (`renderDebugCharts`), les chiffres 0..9 naviguent dans le graphe au
        // lieu de la barre d'objets.
        if self.debug_open {
            let shift = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
                || self.input_state.is_key_pressed(KeyCode::ShiftRight);
            let digit = match key {
                PhysicalKey::Code(KeyCode::Digit0) => Some(0u32),
                PhysicalKey::Code(KeyCode::Digit1) => Some(1),
                PhysicalKey::Code(KeyCode::Digit2) => Some(2),
                PhysicalKey::Code(KeyCode::Digit3) => Some(3),
                PhysicalKey::Code(KeyCode::Digit4) => Some(4),
                PhysicalKey::Code(KeyCode::Digit5) => Some(5),
                PhysicalKey::Code(KeyCode::Digit6) => Some(6),
                PhysicalKey::Code(KeyCode::Digit7) => Some(7),
                PhysicalKey::Code(KeyCode::Digit8) => Some(8),
                PhysicalKey::Code(KeyCode::Digit9) => Some(9),
                _ => None,
            };
            if shift {
                if let Some(n) = digit {
                    if let Some(results) = &self.pie_results {
                        results.debug_key_press(&mut self.pie_path, n);
                    }
                    return true;
                }
            }
        }

        // F3+H (`KeyboardHandler.handleDebugKeys` case 72) : bascule
        // `options.advancedItemTooltips`, retourne le feedback chat et écrit
        // immédiatement `options.txt` (`this.minecraft.options.save()`).
        if self.f3_held && key == PhysicalKey::Code(KeyCode::KeyH) {
            self.debug_key_handled = true;
            self.toggle_advanced_item_tooltips();
            return true;
        }

        // Aides de débogage F3+B / F3+G / F3+2 (`KeyboardHandler.handleDebugKeys`
        // cases 66/71 et `options.renderFpsChart`). L'état est porté par le
        // `Renderer` : il persiste pendant la session, comme les options Vanilla.
        if self.f3_held {
            let feedback = match key {
                PhysicalKey::Code(KeyCode::KeyB) => self
                    .renderer
                    .as_mut()
                    .map(|r| (r.toggle_debug_hitboxes(), "debug.show_hitboxes")),
                PhysicalKey::Code(KeyCode::KeyG) => self
                    .renderer
                    .as_mut()
                    .map(|r| (r.toggle_debug_chunk_borders(), "debug.chunk_boundaries")),
                _ => None,
            };
            if let Some((on, key)) = feedback {
                self.debug_key_handled = true;
                let fallback = if on { "on" } else { "off" };
                let label = crate::ui::lang_or(
                    &format!("{}.{}", key, fallback),
                    &format!("{}: {}", key, fallback),
                );
                self.chat_messages
                    .push(chatscreen::ChatLine::system(label));
                return true;
            }
        }

        // F3+F4 ouvre le sélecteur (`GameModeSwitcherScreen`) ; F4 suivant
        // passe à l'icône suivante (`keyPressed(293)`).
        if key == PhysicalKey::Code(KeyCode::F4)
            && self.f3_held
            && self.game_state == GameState::Playing
        {
            // `handleDebugKeys(293)` renvoie vrai : `handledDebugKey = true`,
            // donc relâcher F3 ne doit pas ouvrir le menu F3.
            self.debug_key_handled = true;
            if !self.gm_switcher_open {
                self.gm_switcher_open = true;
                // `getDefaultSelected` : créatif → survie, sinon créatif.
                self.gm_hovered = if self.game_mode == crate::gamerules::GameMode::Creative {
                    1
                } else {
                    0
                };
                super::gui::reset_gamemode_first_mouse();
            } else {
                // `keyPressed(293)` : `setFirstMousePos = false` puis `getNext`.
                self.gm_hovered = (self.gm_hovered + 1) % 4;
                super::gui::reset_gamemode_first_mouse();
            }
            return true;
        }
        if self.gm_switcher_open && key == PhysicalKey::Code(KeyCode::Escape) {
            // `Screen.keyPressed` → `onClose` : ferme sans appliquer.
            self.gm_switcher_open = false;
            super::gui::reset_gamemode_first_mouse();
            return true;
        }

        // Touches globales (F5 caméra)
        match key {
            PhysicalKey::Code(KeyCode::F5) => {
                self.camera_mode = (self.camera_mode + 1) % 3;
            }
            _ => {}
        }

        match self.game_state {
            GameState::MainMenu => match key {
                PhysicalKey::Code(KeyCode::ArrowUp) | PhysicalKey::Code(KeyCode::KeyW) => {
                    if self.menu_selected > 0 {
                        self.menu_selected -= 1;
                    }
                }
                PhysicalKey::Code(KeyCode::ArrowDown) | PhysicalKey::Code(KeyCode::KeyS) => {
                    if self.menu_selected < 3 {
                        self.menu_selected += 1;
                    }
                }
                PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::Space) => {
                    match self.menu_selected {
                        0 => {
                            self.world_search.clear();
                            self.world_search_focused = true;
                            self.world_saves = saves::list();
                            self.world_selected = None;
                            self.game_state = GameState::SelectWorld;
                        }
                        1 => {
                            self.servers = servers::list();
                            self.server_selected = None;
                            self.game_state = GameState::Multiplayer;
                        }
                        2 => {
                            self.prev_game_state = Some(self.game_state);
                            self.game_state = GameState::Settings;
                            self.settings_selected = 0;
                        }
                        3 => event_loop.exit(),
                        _ => {}
                    }
                }
                // `TitleScreen.shouldCloseOnEsc() == false` : Échap ne quitte pas le jeu.
                PhysicalKey::Code(KeyCode::Escape) => {}
                _ => {}
            },
            GameState::Playing => {
                // `Minecraft.handleKeybinds` : `key.socialInteractions` (P).
                // Sans serveur multijoueur, Vanilla affiche le message d'action
                // bar `multiplayer.socialInteractions.not_available` et n'ouvre
                // pas l'écran (aucune action réseau n'est simulée).
                if pressed {
                    if let (PhysicalKey::Code(code), Some(idx)) =
                        (key, crate::data::binds::bind_index("key.socialInteractions"))
                    {
                        if crate::data::binds::bind_key_code(idx) == Some(code) {
                            self.title_display.set_actionbar(vec![
                                crate::command::components::TextSegment::new(
                                    social::not_available(),
                                    None,
                                ),
                            ]);
                            return true;
                        }
                    }
                }
                // `Minecraft.handleKeybinds` : `keyAdvancements` (L par défaut,
                // rebindable) ouvre l'écran Advancements par-dessus le jeu.
                if let (PhysicalKey::Code(code), Some(idx)) =
                    (key, crate::data::binds::bind_index("key.advancements"))
                {
                    if crate::data::binds::bind_key_code(idx) == Some(code) {
                        self.adv_tab = 0;
                        self.adv_prev = GameState::Playing;
                        self.game_state = GameState::Advancements;
                        self.release_mouse();
                        return true;
                    }
                }
                match key {
                    PhysicalKey::Code(KeyCode::Escape) => {
                        self.game_state = GameState::Paused;
                        self.release_mouse();
                    }
                    PhysicalKey::Code(KeyCode::KeyE) => {
                        // Monture avec inventaire : `openInventory` de
                        // `AbstractHorse.openCustomInventoryScreen`,
                        // `ChestBoat` (27 slots) ou wagonnet-conteneur.
                        if self.open_mounted_inventory() {
                            return true;
                        }
                        // Créatif : E ouvre l'inventaire créatif (picker,
                        // `App::open_creative_inventory` du lot modes de jeu) ;
                        // survie : inventaire 2×2 (`InventoryScreen`).
                        if self.game_mode.is_creative_like() {
                            self.open_creative_inventory();
                        } else {
                            self.open_container(ContainerKind::PlayerInventory);
                        }
                    }
                    PhysicalKey::Code(KeyCode::KeyT) => {
                        self.open_chat("");
                    }
                    // Échange main/off-hand (`key.swapOffhand`). En créatif, la
                    // hotbar sélectionnée est échangée comme en survie.
                    PhysicalKey::Code(KeyCode::KeyF) => {
                        self.swap_offhand_hotbar();
                    }
                    // Vanilla : la touche `/` ouvre le chat pré-rempli de `/`.
                    PhysicalKey::Code(KeyCode::Slash) => {
                        self.open_chat("/");
                    }
                    _ => {}
                }
            }
            GameState::Paused => match key {
                // Vanilla n'expose l'écran social que par « Player Reporting »
                // (multijoueur) ; sans backend, la touche P du menu pause
                // permet de consulter l'écran (liste vide, actions grisées).
                PhysicalKey::Code(code)
                    if crate::data::binds::bind_index("key.socialInteractions")
                        .and_then(crate::data::binds::bind_key_code)
                        == Some(code) =>
                {
                    if pressed {
                        self.open_social_interactions();
                    }
                }
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.game_state = GameState::Playing;
                    self.grab_mouse();
                }
                PhysicalKey::Code(KeyCode::ArrowUp) | PhysicalKey::Code(KeyCode::KeyW) => {
                    if self.menu_selected > 0 {
                        self.menu_selected -= 1;
                    }
                }
                PhysicalKey::Code(KeyCode::ArrowDown) | PhysicalKey::Code(KeyCode::KeyS) => {
                    if self.menu_selected < 2 {
                        self.menu_selected += 1;
                    }
                }
                PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::Space) => {
                    match self.menu_selected {
                        0 => {
                            self.game_state = GameState::Playing;
                            self.grab_mouse();
                        }
                        1 => {
                            self.prev_game_state = Some(self.game_state);
                            self.game_state = GameState::Settings;
                            self.settings_selected = 0;
                        }
                        2 => {
                            self.save_world();
                            self.game_state = GameState::MainMenu;
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            GameState::Settings => match key {
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.game_state = match self.prev_game_state {
                        Some(s) => s,
                        None => GameState::Paused,
                    };
                }
                _ => {}
            },
            GameState::OptionsSub => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = GameState::Settings;
                }
            }
            GameState::SelectWorld => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = GameState::MainMenu;
                } else if let PhysicalKey::Code(KeyCode::Backspace) = key {
                    self.world_search.pop();
                } else if let Some(text) = text {
                    for ch in text.chars() {
                        if !ch.is_control() && self.world_search.len() < 64 {
                            self.world_search.push(ch);
                        }
                    }
                }
            }
            GameState::Multiplayer => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = GameState::MainMenu;
                }
            }
            GameState::CreateWorld => {
                // Comme `CreateWorldScreen.keyPressed`, la touche est traitée à
                // l'appui (le `charTyped` fournit déjà le texte) : ignorer le
                // relâchement évite un double Backspace / Entrée.
                if !pressed {
                    return true;
                }
                // Écrans de personnalisation modaux : Échap revient au parent
                // (`onClose`), la saisie texte alimente l'EditBox d'export de
                // `PresetFlatWorldScreen` quand elle a le focus.
                if self.worlds.create_flat_presets.is_some() {
                    match key {
                        PhysicalKey::Code(KeyCode::Escape) => {
                            // `PresetFlatWorldScreen.onClose` → `setScreen(parent)`
                            // → `CreateFlatWorldScreen.init()` (sélection/scroll
                            // remis à zéro).
                            self.worlds.create_flat_presets = None;
                            if let Some(parent) = self.worlds.create_flat_editor.as_mut() {
                                parent.selected_row = None;
                                parent.scroll = 0.0;
                            }
                        }
                        PhysicalKey::Code(KeyCode::Backspace) => {
                            if let Some(state) = self.worlds.create_flat_presets.as_mut() {
                                if state.focused {
                                    state.export.pop();
                                }
                            }
                        }
                        PhysicalKey::Code(KeyCode::Enter | KeyCode::Space) => {
                            if let Some(state) = self.worlds.create_flat_presets.as_mut() {
                                if state.focused {
                                    // EditBox : aucune action sur Entrée/Espace
                                    // hors saisie (l'espace est un caractère).
                                    if key == PhysicalKey::Code(KeyCode::Space) {
                                        if state.export.encode_utf16().count() < 1230 {
                                            state.export.push(' ');
                                        }
                                    }
                                } else if let Some(idx) = state.selected {
                                    // `PresetsList.keyPressed` →
                                    // `CommonInputs.selected` → `select()`.
                                    state.select_preset(idx);
                                }
                            }
                        }
                        _ => {
                            if let Some(text) = text {
                                if let Some(state) = self.worlds.create_flat_presets.as_mut() {
                                    if state.focused {
                                        for ch in text.chars() {
                                            if ch.is_control() {
                                                continue;
                                            }
                                            if state.export.encode_utf16().count() >= 1230 {
                                                break;
                                            }
                                            state.export.push(ch);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    return true;
                }
                if self.worlds.create_flat_editor.is_some() {
                    if let PhysicalKey::Code(KeyCode::Escape) = key {
                        // `CreateFlatWorldScreen.onClose` → retour à CreateWorld
                        // sans appliquer.
                        self.worlds.create_flat_editor = None;
                    }
                    return true;
                }
                if self.worlds.create_biome_editor.is_some() {
                    if let PhysicalKey::Code(KeyCode::Escape) = key {
                        // `CreateBuffetWorldScreen.onClose` → retour à CreateWorld.
                        self.worlds.create_biome_editor = None;
                    }
                    return true;
                }
                // `TabNavigationBar.keyPressed` : Ctrl+1..3 sélectionnent un
                // onglet, Ctrl+Tab / Ctrl+Shift+Tab font le tour.
                let ctrl = self.input_state.is_key_pressed(KeyCode::ControlLeft)
                    || self.input_state.is_key_pressed(KeyCode::ControlRight);
                if ctrl {
                    if let PhysicalKey::Code(code) = key {
                        match code {
                            KeyCode::Digit1 => {
                                self.create_tab = 0;
                                return true;
                            }
                            KeyCode::Digit2 => {
                                self.create_tab = 1;
                                return true;
                            }
                            KeyCode::Digit3 => {
                                self.create_tab = 2;
                                return true;
                            }
                            KeyCode::Tab => {
                                let back = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
                                    || self.input_state.is_key_pressed(KeyCode::ShiftRight);
                                self.create_tab = if back {
                                    (self.create_tab + 2) % 3
                                } else {
                                    (self.create_tab + 1) % 3
                                };
                                return true;
                            }
                            _ => {}
                        }
                    }
                }
                match key {
                    PhysicalKey::Code(KeyCode::Escape) => {
                        self.game_state = GameState::SelectWorld;
                    }
                    // `CreateWorldScreen.keyPressed` : 257/335 (Entrée) = onCreate.
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                        self.create_world_from_form();
                    }
                    PhysicalKey::Code(KeyCode::Backspace) => {
                        if self.create_focus == 1 {
                            self.create_name.pop();
                        } else if self.create_focus == 2 {
                            self.create_seed.pop();
                        }
                    }
                    _ => {
                        if let Some(text) = text {
                            for ch in text.chars() {
                                if ch.is_control() {
                                    continue;
                                }
                                // `EditBox.maxLength` par défaut = 32, pour le
                                // nom comme pour la graine (`parseSeed` accepte
                                // n'importe quelle chaîne).
                                if self.create_focus == 1
                                    && self.create_name.chars().count() < 32
                                {
                                    self.create_name.push(ch);
                                } else if self.create_focus == 2
                                    && self.create_seed.chars().count() < 32
                                {
                                    self.create_seed.push(ch);
                                }
                            }
                        }
                    }
                }
            }
            GameState::GameRules => match key {
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.rules_focus = None;
                    self.game_state = GameState::CreateWorld;
                }
                PhysicalKey::Code(KeyCode::Enter) => {
                    self.rules_focus = None;
                }
                PhysicalKey::Code(KeyCode::Backspace) => {
                    self.rules_edit.pop();
                    self.commit_rules_edit();
                }
                _ => {
                    if let Some(text) = text {
                        for ch in text.chars() {
                            if ch.is_ascii_digit() || ch == '-' {
                                self.rules_edit.push(ch);
                            }
                        }
                        self.commit_rules_edit();
                    }
                }
            },
            GameState::DataPacks => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    // `PackScreen` empile la confirmation (`ConfirmScreen`) :
                    // Échap ferme d'abord celle-ci, sinon revient à l'écran
                    // précédent (Settings pour les Resource Packs, CreateWorld
                    // pour les Data Packs).
                    if !menu::dismiss_pack_dialog() {
                        menu::close_pack_selection();
                        self.game_state = self.packs_return;
                    }
                }
            }
            GameState::Confirm => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    // `ConfirmLinkScreen` / `ConfirmScreen` : Échap = callback(false).
                    self.confirm_link_url = None;
                    self.confirm_link_trusted = false;
                    self.game_state = self.confirm_prev.unwrap_or(GameState::MainMenu);
                }
            }
            GameState::KeyBinds => {
                if let Some(idx) = self.keybinds_selected {
                    // Rebind : la prochaine touche est assignée (Échap = non lié)
                    if let PhysicalKey::Code(code) = key {
                        let name = if code == KeyCode::Escape {
                            String::new()
                        } else {
                            format!("{:?}", code)
                        };
                        keybinds::set_key(idx, &name);
                        self.keybinds_selected = None;
                    }
                } else if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = self.keybinds_prev;
                }
            }
            GameState::Language => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = self.language_prev;
                }
            }
            GameState::Credits => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = self.credits_prev;
                }
            }
            GameState::Statistics => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = GameState::Paused;
                }
            }
            GameState::SocialInteractions => {
                // `SocialInteractionsScreen.keyPressed` : la touche sociale
                // ferme l'écran quand l'EditBox n'a pas le focus ; Échap suit
                // `Screen.keyPressed` → `onClose`.
                let social_key = crate::data::binds::bind_index("key.socialInteractions")
                    .and_then(crate::data::binds::bind_key_code)
                    .is_some_and(|code| key == PhysicalKey::Code(code));
                if social_key && !self.social_search_focused {
                    if pressed {
                        self.close_social_interactions();
                    }
                } else if key == PhysicalKey::Code(KeyCode::Escape) {
                    // `Screen.keyPressed` ferme l'écran, même si l'EditBox a
                    // le focus (Vanilla ne consomme pas Échap dans l'EditBox).
                    if pressed {
                        self.close_social_interactions();
                    }
                } else if key == PhysicalKey::Code(KeyCode::Backspace) {
                    if pressed && self.social_search_focused {
                        self.social_search.pop();
                        self.social_selected = None;
                        let gh = self
                            .renderer
                            .as_ref()
                            .map(|r| {
                                let (sw, sh) = r.screen_size();
                                sh as f32 / menu::gui_scale(sw, sh)
                            })
                            .unwrap_or(240.0);
                        self.social_scroll_wheel(0.0, gh);
                    }
                } else if pressed {
                    if let Some(text) = text {
                        if self.social_search_focused {
                            let before = self.social_search.len();
                            for ch in text.chars() {
                                if !ch.is_control() && self.social_search.len() < social::SEARCH_MAX_LEN
                                {
                                    self.social_search.push(ch);
                                }
                            }
                            if self.social_search.len() != before {
                                // `checkSearchStringUpdate` → `showPage` :
                                // `setScrollAmount` borne au nouveau max.
                                self.social_selected = None;
                                let gh = self
                                    .renderer
                                    .as_ref()
                                    .map(|r| {
                                        let (sw, sh) = r.screen_size();
                                        sh as f32 / menu::gui_scale(sw, sh)
                                    })
                                    .unwrap_or(240.0);
                                self.social_scroll_wheel(0.0, gh);
                            }
                        }
                    }
                }
            }
            GameState::Popup => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.opts.set_index(options::Opt::Graphics, 1);
                    self.game_state = self.popup_prev;
                }
            }
            GameState::Advancements => {
                // `AdvancementsScreen.keyPressed` : Échap ou la touche
                // Advancements ferment l'écran (`setScreen(null)` + souris au
                // jeu) ; depuis le menu pause, on y revient.
                let key_advancements = matches!(
                    key,
                    PhysicalKey::Code(code)
                        if crate::data::binds::bind_index("key.advancements")
                            .and_then(crate::data::binds::bind_key_code)
                            == Some(code)
                );
                if key_advancements || key == PhysicalKey::Code(KeyCode::Escape) {
                    self.game_state = self.adv_prev;
                    if self.adv_prev == GameState::Playing {
                        self.grab_mouse();
                    } else {
                        self.adv_prev = GameState::Paused;
                    }
                }
            }
            GameState::Onboarding => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.finish_onboarding();
                }
            }
            GameState::Telemetry => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = self.telemetry_prev;
                }
            }
            GameState::Experiments => {
                if let PhysicalKey::Code(KeyCode::Escape) = key {
                    self.game_state = self.experiments_prev;
                }
            }
            GameState::ShareToLan => {
                // EditBox du port : chiffres uniquement, 5 max, Backspace
                // (`responder` = `tryParsePort` via `ShareToLanState`). Échap
                // ferme l'écran (l'EditBox Vanilla ne consomme pas Échap).
                match key {
                    PhysicalKey::Code(KeyCode::Escape) => {
                        self.lan_state.blur_port();
                        self.game_state = GameState::Paused;
                    }
                    PhysicalKey::Code(KeyCode::Backspace) => {
                        self.lan_state.port_backspace();
                    }
                    _ => {
                        if let Some(text) = text {
                            self.lan_state.port_push_str(text);
                        }
                    }
                }
            }
            GameState::EditServer => match key {
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.game_state = GameState::Multiplayer;
                }
                PhysicalKey::Code(KeyCode::Backspace) => {
                    if self.edit_focus == 1 {
                        self.edit_name.pop();
                    } else if self.edit_focus == 2 {
                        self.edit_ip.pop();
                    }
                }
                _ => {
                    if let Some(text) = text {
                        for ch in text.chars() {
                            if ch.is_control() {
                                continue;
                            }
                            if self.edit_focus == 1 {
                                self.edit_name.push(ch);
                            } else if self.edit_focus == 2 {
                                self.edit_ip.push(ch);
                            }
                        }
                    }
                }
            },
            GameState::DirectJoinServer => match key {
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.game_state = GameState::Multiplayer;
                }
                PhysicalKey::Code(KeyCode::Backspace) => {
                    self.direct_ip.pop();
                }
                _ => {
                    if let Some(text) = text {
                        for ch in text.chars() {
                            if !ch.is_control() {
                                self.direct_ip.push(ch);
                            }
                        }
                    }
                }
            },
            GameState::Inventory | GameState::Crafting | GameState::Furnace => {
                // Éditeur de livre (`BookEditScreen`) : saisie, navigation
                // curseur, pages, signature (Entrée valide le titre).
                if crate::ui::screens::book::editor_open() {
                    let shift = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
                        || self.input_state.is_key_pressed(KeyCode::ShiftRight);
                    let ctrl = self.input_state.is_key_pressed(KeyCode::ControlLeft)
                        || self.input_state.is_key_pressed(KeyCode::ControlRight);
                    use crate::ui::screens::book;
                    match key {
                        PhysicalKey::Code(KeyCode::Escape) => self.close_container(),
                        PhysicalKey::Code(KeyCode::Enter)
                        | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                            let action = book::enter();
                            self.handle_book_edit_action(action);
                        }
                        PhysicalKey::Code(KeyCode::Backspace) => {
                            if ctrl {
                                book::backspace_word();
                            } else {
                                book::backspace();
                            }
                        }
                        PhysicalKey::Code(KeyCode::Delete) => {
                            if ctrl {
                                book::delete_word();
                            } else {
                                book::delete();
                            }
                        }
                        PhysicalKey::Code(KeyCode::ArrowLeft) => {
                            book::move_by(-1, shift, ctrl);
                        }
                        PhysicalKey::Code(KeyCode::ArrowRight) => {
                            book::move_by(1, shift, ctrl);
                        }
                        PhysicalKey::Code(KeyCode::ArrowUp) => {
                            book::move_line(-1, shift);
                        }
                        PhysicalKey::Code(KeyCode::ArrowDown) => {
                            book::move_line(1, shift);
                        }
                        PhysicalKey::Code(KeyCode::Home) => book::key_home(ctrl, shift),
                        PhysicalKey::Code(KeyCode::End) => book::key_end(ctrl, shift),
                        PhysicalKey::Code(KeyCode::PageUp) => {
                            if book::page_back() {
                                self.play_ui_sound(crate::audio::SoundEvent::BookPageTurn);
                            }
                        }
                        PhysicalKey::Code(KeyCode::PageDown) => {
                            if book::page_forward() {
                                self.play_ui_sound(crate::audio::SoundEvent::BookPageTurn);
                            }
                        }
                        PhysicalKey::Code(KeyCode::KeyA) if ctrl => {
                            book::select_all();
                        }
                        PhysicalKey::Code(KeyCode::KeyC)
                        | PhysicalKey::Code(KeyCode::KeyX)
                        | PhysicalKey::Code(KeyCode::KeyV)
                            if ctrl =>
                        {
                            // Presse-papiers non porté (écart documenté).
                        }
                        _ => {
                            if let Some(text) = text {
                                book::text(text);
                            }
                        }
                    }
                    return true;
                }
                // Écran de lecture du bureau (`LecternScreen`/`BookViewScreen`) :
                // Échap/E ferment, PageUp/PageDown (codes GLFW 266/267 de
                // `BookViewScreen.keyPressed`) et flèches gauche/droite tournent
                // les pages via le menu (`LecternMenu` boutons 1/2).
                if crate::ui::screens::lectern::is_open() {
                    match key {
                        PhysicalKey::Code(KeyCode::Escape)
                        | PhysicalKey::Code(KeyCode::KeyE) => {
                            self.close_container();
                        }
                        PhysicalKey::Code(KeyCode::PageUp)
                        | PhysicalKey::Code(KeyCode::ArrowLeft) => {
                            if let Some(pos) = crate::ui::screens::lectern::open_pos() {
                                self.lectern_change_page(pos, -1);
                            } else if crate::ui::screens::lectern::item_turn_page(-1) {
                                self.play_ui_sound(crate::audio::SoundEvent::BookPageTurn);
                            }
                        }
                        PhysicalKey::Code(KeyCode::PageDown)
                        | PhysicalKey::Code(KeyCode::ArrowRight) => {
                            if let Some(pos) = crate::ui::screens::lectern::open_pos() {
                                self.lectern_change_page(pos, 1);
                            } else if crate::ui::screens::lectern::item_turn_page(1) {
                                self.play_ui_sound(crate::audio::SoundEvent::BookPageTurn);
                            }
                        }
                        _ => {}
                    }
                    return true;
                }
                // Inventaire créatif : E/Échap ferment (la recherche rend
                // d'abord le focus), Backspace et la saisie alimentent l'EditBox.
                if self.creative_open() {
                    match key {
                        PhysicalKey::Code(KeyCode::Escape) => {
                            if !self.on_creative_escape() {
                                self.close_container();
                            }
                        }
                        PhysicalKey::Code(KeyCode::KeyE) => {
                            // Champ de recherche focalisé : `E` est une lettre
                            // saisie (comme `F`), elle ne ferme pas l'écran.
                            let focused = self
                                .container
                                .as_ref()
                                .and_then(|c| c.creative.as_ref())
                                .is_some_and(|state| state.search_focused);
                            if focused {
                                if let Some(text) = text {
                                    self.on_creative_text(text);
                                }
                            } else {
                                self.close_container();
                            }
                        }
                        PhysicalKey::Code(KeyCode::Backspace) => {
                            self.on_creative_backspace();
                        }
                        // F : off-hand sur le slot joueur survolé
                        // (`handleHotbarKeyPressed`) ; dans la recherche, la
                        // lettre est saisie.
                        PhysicalKey::Code(KeyCode::KeyF) => {
                            let focused = self
                                .container
                                .as_ref()
                                .and_then(|c| c.creative.as_ref())
                                .is_some_and(|state| state.search_focused);
                            if focused {
                                if let Some(text) = text {
                                    self.on_creative_text(text);
                                }
                            } else {
                                self.on_container_offhand_key();
                            }
                        }
                        _ => {
                            if let Some(text) = text {
                                self.on_creative_text(text);
                            }
                        }
                    }
                    return false;
                }
                // Écran d'édition du bloc de commande (`CommandBlockEditScreen`) :
                // toutes les lettres alimentent `commandEdit` ; Échap ferme,
                // Entrée/Entrée pavé valide (`onDone`).
                if crate::ui::screens::command_block::editor_open() {
                    match key {
                        PhysicalKey::Code(KeyCode::Escape) => self.close_container(),
                        PhysicalKey::Code(KeyCode::Backspace) => {
                            self.on_container_backspace();
                        }
                        PhysicalKey::Code(KeyCode::Enter)
                        | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                            self.confirm_command_block_editor();
                        }
                        _ => {
                            if let Some(text) = text {
                                self.on_container_text(text);
                            }
                        }
                    }
                    return true;
                }
                // Écran jigsaw (`JigsawBlockEditScreen`) : champ actif alimenté
                // par la saisie, Tab/Shift+Tab change de champ, Entrée valide
                // si `doneButton.active`.
                if crate::ui::screens::jigsaw::editor_open() {
                    match key {
                        PhysicalKey::Code(KeyCode::Escape) => self.close_container(),
                        PhysicalKey::Code(KeyCode::Backspace) => {
                            self.on_container_backspace();
                        }
                        PhysicalKey::Code(KeyCode::Enter)
                        | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                            self.confirm_jigsaw_editor();
                        }
                        PhysicalKey::Code(KeyCode::Tab) => {
                            let shift = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
                                || self.input_state.is_key_pressed(KeyCode::ShiftRight);
                            self.cycle_jigsaw_field(shift);
                        }
                        _ => {
                            if let Some(text) = text {
                                self.on_container_text(text);
                            }
                        }
                    }
                    return true;
                }
                // Écran du bloc de structure : toutes les lettres (y compris
                // E/F) alimentent l'EditBox actif ; Échap ferme, Entrée valide,
                // Tab change de champ (comportement `StructureBlockEditScreen`).
                if crate::ui::screens::structure::editor_open() {
                    match key {
                        PhysicalKey::Code(KeyCode::Escape) => self.close_container(),
                        PhysicalKey::Code(KeyCode::Backspace) => {
                            self.on_container_backspace();
                        }
                        PhysicalKey::Code(KeyCode::Enter)
                        | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                            self.confirm_structure_editor();
                        }
                        PhysicalKey::Code(KeyCode::Tab) => {
                            let shift = self.input_state.is_key_pressed(KeyCode::ShiftLeft)
                                || self.input_state.is_key_pressed(KeyCode::ShiftRight);
                            self.cycle_structure_field(shift);
                        }
                        _ => {
                            if let Some(text) = text {
                                self.on_container_text(text);
                            }
                        }
                    }
                    return true;
                }
                match key {
                    // E ou Escape ferme la fenêtre de conteneur. Le livre de
                    // recettes consomme d'abord Échap (`RecipeBookComponent`) :
                    // défocalise la recherche, puis ferme le livre.
                    PhysicalKey::Code(KeyCode::KeyE) | PhysicalKey::Code(KeyCode::Escape) => {
                        if self.on_container_escape() {
                            return true;
                        }
                        self.close_container();
                    }
                    // Saisie dans la recherche du livre de recettes.
                    PhysicalKey::Code(KeyCode::Backspace) => {
                        self.on_container_backspace();
                    }
                    // F : échange le slot survolé avec l'off-hand
                    // (`ClickType.SWAP` bouton 40, `key.swapOffhand`). Dans
                    // l'éditeur de panneau / le renommage d'enclume, la lettre
                    // reste saisie dans le champ.
                    PhysicalKey::Code(KeyCode::KeyF) => {
                        let editing = self.container.as_ref().is_some_and(|c| {
                            c.sign_editor() || c.kind == crate::container::ContainerKind::Anvil
                        });
                        if editing {
                            if let Some(text) = text {
                                self.on_container_text(text);
                            }
                        } else {
                            self.on_container_offhand_key();
                        }
                    }
                    // Touches 1-9 : échange le slot survolé avec la hotbar
                    // (`ClickType.SWAP`) ; dans l'éditeur de panneau, le
                    // chiffre est saisi dans la ligne active.
                    PhysicalKey::Code(
                        KeyCode::Digit1
                        | KeyCode::Digit2
                        | KeyCode::Digit3
                        | KeyCode::Digit4
                        | KeyCode::Digit5
                        | KeyCode::Digit6
                        | KeyCode::Digit7
                        | KeyCode::Digit8
                        | KeyCode::Digit9,
                    ) => {
                        let i = match key {
                            PhysicalKey::Code(KeyCode::Digit1) => 0,
                            PhysicalKey::Code(KeyCode::Digit2) => 1,
                            PhysicalKey::Code(KeyCode::Digit3) => 2,
                            PhysicalKey::Code(KeyCode::Digit4) => 3,
                            PhysicalKey::Code(KeyCode::Digit5) => 4,
                            PhysicalKey::Code(KeyCode::Digit6) => 5,
                            PhysicalKey::Code(KeyCode::Digit7) => 6,
                            PhysicalKey::Code(KeyCode::Digit8) => 7,
                            _ => 8,
                        };
                        self.on_container_digit_key(i, text);
                    }
                    _ => {
                        if let Some(text) = text {
                            self.on_container_text(text);
                        }
                    }
                }
            }
        }
        false
    }

    /// `KeyboardHandler.handleDebugKeys` case 72 (`F3+H`) : bascule
    /// `Options.advancedItemTooltips`, applique le drapeau au rendu des
    /// tooltips, écrit `options.txt` (`this.minecraft.options.save()`) et
    /// ajoute `[Debug]: Advanced tooltips: shown|hidden` en jaune au chat.
    pub fn toggle_advanced_item_tooltips(&mut self) {
        let on = !self.opts.advanced_item_tooltips();
        self.opts.set_advanced_item_tooltips(on);
        crate::ui::tooltip::set_advanced_tooltips(on);
        self.opts.save();
        let fallback = if on { "on" } else { "off" };
        let label = crate::ui::lang_or(
            &format!("debug.advanced_tooltips.{fallback}"),
            if on {
                "Advanced tooltips: shown"
            } else {
                "Advanced tooltips: hidden"
            },
        );
        let prefix = crate::ui::lang_or("debug.prefix", "[Debug]:");
        self.chat_messages.push(chatscreen::ChatLine::colored(
            format!("{prefix} {label}"),
            Some(crate::command::components::YELLOW),
        ));
    }

    // ─────────────────────────── Console (chat) ──────────────────────────────

    /// Ouvre le chat, éventuellement pré-rempli (`/` via la touche Slash).
    pub fn open_chat(&mut self, initial: &str) {
        self.chat_open = true;
        self.chat_input.clear();
        self.chat_input.push_str(initial);
        self.chat_history_reset();
        self.chat_unread = false;
        chatscreen::reset_chat_scroll(&mut self.chat_scroll, &mut self.chat_unread);
        self.release_mouse();
    }

    /// Ferme le chat sans envoyer (`ChatScreen.onClose`).
    pub fn close_chat(&mut self) {
        self.chat_open = false;
        self.chat_input.clear();
        self.chat_history_reset();
        chatscreen::reset_chat_scroll(&mut self.chat_scroll, &mut self.chat_unread);
        self.grab_mouse();
    }

    /// Envoie la saisie (`ChatScreen.handleChatInput`) : commande si `/`,
    /// message `<pseudo> …` sinon. L'historique enregistre la ligne normalisée
    /// (espaces multiples réduits, comme `normalizeChatMessage`).
    pub fn chat_submit(&mut self) {
        let normalized = self
            .chat_input
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !normalized.is_empty() {
            self.chat_history_add(&normalized);
            if normalized.starts_with('/') {
                let messages = crate::command::run_command(self, &normalized);
                self.chat_messages.extend(messages);
            } else {
                let line = format!("<{}> {}", self.player_name, normalized);
                self.chat_messages
                    .push(crate::chatscreen::ChatLine::plain(line));
            }
        }
        self.close_chat();
    }

    /// Ajoute une ligne à l'historique (`ChatComponent.addRecentChat`) :
    /// pas de doublon consécutif, plafond 100.
    pub fn chat_history_add(&mut self, line: &str) {
        if self.chat_history.last().map(|l| l.as_str()) != Some(line) {
            self.chat_history.push(line.to_string());
            if self.chat_history.len() > 100 {
                self.chat_history.remove(0);
            }
        }
    }

    /// Remet la navigation d'historique au bout (`ChatScreen.init`).
    pub fn chat_history_reset(&mut self) {
        self.chat_history_pos = self.chat_history.len();
        self.chat_history_buffer.clear();
    }

    /// `ChatScreen.moveInHistory` : remonte/descend dans l'historique, borné,
    /// en conservant le brouillon.
    pub fn chat_history_move(&mut self, delta: i32) {
        let len = self.chat_history.len() as i32;
        let pos = self.chat_history_pos as i32;
        let next = (pos + delta).clamp(0, len);
        if next == pos {
            return;
        }
        if next == len {
            self.chat_history_pos = len as usize;
            self.chat_input = self.chat_history_buffer.clone();
        } else {
            if pos == len {
                self.chat_history_buffer = self.chat_input.clone();
            }
            self.chat_input = self.chat_history[next as usize].clone();
            self.chat_history_pos = next as usize;
        }
    }

    /// Complétion du Tab : préfixe commun des candidats ; si plusieurs
    /// candidats, ils sont listés sur une ligne de chat (simplification
    /// documentée du popup Vanilla).
    pub fn chat_tab_complete(&mut self) {
        let (start, candidates) = crate::command::suggestions_for_app(self, &self.chat_input);
        if candidates.is_empty() {
            return;
        }
        let mut start = start.min(self.chat_input.len());
        while start > 0 && !self.chat_input.is_char_boundary(start) {
            start -= 1;
        }
        let prefix = common_prefix(&candidates);
        if !prefix.is_empty() {
            self.chat_input.truncate(start);
            self.chat_input.push_str(&prefix);
        }
        if candidates.len() > 1 {
            let shown: Vec<&str> = candidates.iter().take(20).map(|s| s.as_str()).collect();
            let mut line = shown.join(", ");
            if candidates.len() > shown.len() {
                line.push_str(&format!(" ... (+{})", candidates.len() - shown.len()));
            }
            self.chat_messages
                .push(crate::chatscreen::ChatLine::colored(
                    line,
                    Some(crate::command::components::GRAY),
                ));
        }
    }
}

/// Plus long préfixe commun à une liste non vide de candidats.
fn common_prefix(items: &[String]) -> String {
    let first = &items[0];
    let mut end = first.len();
    for other in &items[1..] {
        end = end.min(other.len());
        let (a, b) = (first.as_bytes(), other.as_bytes());
        let mut i = 0;
        while i < end && a[i] == b[i] {
            i += 1;
        }
        end = i;
    }
    while end > 0 && !first.is_char_boundary(end) {
        end -= 1;
    }
    first[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app
    }

    /// `F3+H` (`KeyboardHandler` case 72) : bascule l'option, le drapeau des
    /// tooltips et le feedback chat exact (jaune).
    #[test]
    fn bascule_infobulles_avancees_et_feedback() {
        let mut app = test_app();
        assert!(!app.opts.advanced_item_tooltips());
        assert!(!crate::ui::tooltip::advanced_tooltips());

        app.toggle_advanced_item_tooltips();
        assert!(app.opts.advanced_item_tooltips());
        assert!(crate::ui::tooltip::advanced_tooltips());
        let line = app.chat_messages.lines().last().unwrap();
        assert!(
            line.text.ends_with("[Debug]: Advanced tooltips: shown"),
            "{:?}",
            line.text
        );
        assert_eq!(line.color, Some(crate::command::components::YELLOW));

        app.toggle_advanced_item_tooltips();
        assert!(!app.opts.advanced_item_tooltips());
        assert!(!crate::ui::tooltip::advanced_tooltips());
        let line = app.chat_messages.lines().last().unwrap();
        assert!(
            line.text.ends_with("[Debug]: Advanced tooltips: hidden"),
            "{:?}",
            line.text
        );
    }

    #[test]
    fn historique_haut_bas_bornes() {
        let mut app = test_app();
        app.chat_history = vec![
            "/gamemode creative".to_string(),
            "/time set day".to_string(),
        ];
        app.chat_history_reset();
        assert_eq!(app.chat_history_pos, 2);
        app.chat_input = "brouillon".to_string();

        // Haut : le plus récent d'abord, borné au plus ancien.
        app.chat_history_move(-1);
        assert_eq!(app.chat_input, "/time set day");
        app.chat_history_move(-1);
        assert_eq!(app.chat_input, "/gamemode creative");
        app.chat_history_move(-1);
        assert_eq!(app.chat_input, "/gamemode creative");

        // Bas : retour au brouillon puis borné.
        app.chat_history_move(1);
        assert_eq!(app.chat_input, "/time set day");
        app.chat_history_move(1);
        assert_eq!(app.chat_input, "brouillon");
        app.chat_history_move(1);
        assert_eq!(app.chat_input, "brouillon");
    }

    #[test]
    fn historique_ajout_sans_doublon_consecutif() {
        let mut app = test_app();
        app.chat_history_add("/give stone");
        app.chat_history_add("/give stone");
        app.chat_history_add("bonjour");
        app.chat_history_add("bonjour");
        assert_eq!(
            app.chat_history,
            vec!["/give stone".to_string(), "bonjour".to_string()]
        );
    }

    #[test]
    fn tab_completion_prefixe_commun() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let mut app = test_app();
        app.chat_input = "/gamemode cr".to_string();
        app.chat_tab_complete();
        assert_eq!(app.chat_input, "/gamemode creative");

        app.chat_input = "/time se".to_string();
        app.chat_tab_complete();
        assert_eq!(app.chat_input, "/time set");

        // Plusieurs candidats : préfixe commun + liste affichée en une ligne.
        app.chat_input = "/gamemode ".to_string();
        app.chat_tab_complete();
        assert_eq!(app.chat_input, "/gamemode ");
        assert_eq!(app.chat_messages.len(), 1);
        let line = &app.chat_messages.lines()[0];
        assert!(
            line.text.contains("survival") && line.text.contains("creative"),
            "{}",
            line.text
        );
        assert_eq!(line.color, Some(crate::command::components::GRAY));
    }

    #[test]
    fn soumission_commande_et_message() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let mut app = test_app();
        app.game_state = GameState::Playing;
        app.chat_input = "/gamemode creative".to_string();
        app.chat_submit();
        assert_eq!(app.game_mode, gamerules::GameMode::Creative);
        assert!(!app.chat_open);
        assert_eq!(app.chat_history, vec!["/gamemode creative".to_string()]);
        assert!(app
            .chat_messages
            .lines()
            .last()
            .unwrap()
            .text
            .contains("Creative Mode"));

        app.open_chat("");
        app.chat_input = "salut tout le monde".to_string();
        app.chat_submit();
        let last = app.chat_messages.lines().last().unwrap();
        assert_eq!(last.text, "<Player> salut tout le monde");
        assert_eq!(last.color, None);
        assert_eq!(app.chat_history.len(), 2);
    }

    #[test]
    fn ouverture_avec_slash_prefill() {
        let mut app = test_app();
        app.game_state = GameState::Playing;
        app.open_chat("/");
        assert!(app.chat_open);
        assert_eq!(app.chat_input, "/");
        app.close_chat();
        assert!(!app.chat_open);
        assert!(app.chat_input.is_empty());
    }

    #[test]
    fn common_prefix_vide_et_plein() {
        assert_eq!(common_prefix(&["adventure".into(), "creative".into()]), "");
        assert_eq!(
            common_prefix(&["minecraft:stone".into(), "minecraft:dirt".into()]),
            "minecraft:"
        );
        assert_eq!(common_prefix(&["stone".into()]), "stone");
    }
}
