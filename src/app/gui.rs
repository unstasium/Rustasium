// app/gui.rs - construction de l'interface 2D (menus / HUD / overlays).
use crate::*;

#[cfg(test)]
pub(crate) mod ui_sound_log {
    //! Journal des sons UI émis (tests d'interaction sans périphérique audio).
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static LOG: RefCell<Vec<audio::SoundEvent>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn push(ev: audio::SoundEvent) {
        LOG.with(|l| l.borrow_mut().push(ev));
    }

    /// Vide et renvoie les sons émis depuis le dernier appel (même thread).
    pub(crate) fn take() -> Vec<audio::SoundEvent> {
        LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }
}

impl App {
    /// Construit l'interface 2D selon l'état de jeu (remplit renderer.gui)
    pub fn build_gui(&mut self) {
        // Écran de mort : `death_ticks` est réécrit en **ticks réels** (20 Hz) à
        // chaque frame (`death::tick_clock`, `dt` réel) — `app/frame.rs` l'incrémente
        // par frame, cette réécriture rend le délai des boutons indépendant du
        // framerate (1 s = 20 ticks, comme `DeathScreen.tick()`).
        self.death_ticks = death::tick_clock(self.dead);

        // Statistiques : transitions par frame (morts, crafts prélevés) puis
        // lignes de l'écran actif — construites **avant** le verrou `renderer`
        // (elles lisent les compteurs globaux et le registre d'items).
        self.update_statistics_frame();
        let stats_rows = if self.game_state == GameState::Statistics {
            self.stats_rows()
        } else {
            Vec::new()
        };
        let in_game = self.in_game_menu();

        // Sidebar du scoreboard : photo courte (titre + ≤15 lignes) prise avant
        // le verrou `renderer` — le rendu est fait dans la branche `Playing`,
        // après le HUD et avant le chat (ordre `Gui.render`, 1.20.1).
        let sidebar = if self.game_state == GameState::Playing {
            match self.world.lock() {
                Ok(world) => menu::sidebar_hud(&world.scoreboard, &self.player_name),
                Err(_) => None,
            }
        } else {
            None
        };

        // Liste des joueurs (Tab) : photo prise hors verrou `renderer`
        // (`PlayerTabOverlay.render` + `Gui.render`). Le moteur n'a pas de
        // paquet header/footer (mono-joueur, pas de réseau) : None ; seul le
        // joueur local est listé.
        let tab_list = if matches!(
            self.game_state,
            GameState::Playing | GameState::Inventory | GameState::Crafting | GameState::Furnace
        ) {
            match self.world.lock() {
                Ok(world) => {
                    let player = menu::TabPlayerInfo {
                        name: self.player_name.clone(),
                        latency_ms: Some(0),
                        spectator: self.game_mode == crate::gamerules::GameMode::Spectator,
                        health: Some(self.player_health.health),
                    };
                    Some(menu::player_list_hud(&world.scoreboard, &[player]))
                }
                Err(_) => None,
            }
        } else {
            None
        };

        // Nametags monde (`PlayerRenderer.renderNameTag` + `LivingEntityRenderer`
        // `shouldShowName` : `nameTagVisibility` / `seeFriendlyInvisibles`).
        let world_name_tags = if self.game_state == GameState::Playing {
            self.world_name_tags()
        } else {
            Vec::new()
        };

        // Cible vivante du viseur (`crosshairPickEntity`) : calculée avant le
        // verrou `renderer`, la méthode empruntant tout `self`.
        let attack_pick_living =
            self.game_state == GameState::Playing && self.crosshair_pick_living();

        // Tick de jeu (20 Hz) pour la secousse des cœurs/faim du HUD
        // (`Gui.renderPlayerHealth` : graine `tickCount * 312871`).
        let hud_tick = crate::statistics::stats().play_ticks as i64;

        // Cœurs (`Gui.renderHearts`) : effets actifs (absorption, Health Boost,
        // Poison/Wither, Régénération) + lissage `lastHealth`/`displayHealth`.
        let hearts = {
            let effects = &self.worlds.effects;
            let health = self.player_health.health;
            let hp = health.max(0.0).ceil() as i32;
            let invulnerable = self.player_health.invulnerable;
            let (display_health, blink) = self.player.as_mut().map_or((hp, false), |p| {
                p.update_heart_display(hp, invulnerable, hud_tick)
            });
            menu::PlayerHearts {
                health,
                max_health: menu::max_health_with_effects(effects),
                display_health,
                absorption: self.player_health.absorption_amount().ceil() as i32,
                blink,
                regeneration: effects.get("minecraft:regeneration").is_some(),
                kind: menu::heart_type_for_effects(
                    effects,
                    self.player_health.breath.ticks_frozen()
                        >= crate::entity::breath::TICKS_REQUIRED_TO_FREEZE,
                ),
            }
        };

        // `Gui.renderSelectedItemName` : affiché hors spectateur, alpha
        // `timer × 256 / 10`, `y = hauteur − 59` (+14 si `!canHurtPlayer`).
        let can_hurt = matches!(
            self.game_mode,
            crate::gamerules::GameMode::Survival | crate::gamerules::GameMode::Adventure
        );
        let tool_highlight = menu::selected_item_name_visible(
            self.tool_highlight_timer,
            self.tool_highlight.is_empty(),
            self.game_mode == crate::gamerules::GameMode::Spectator,
        )
        .then(|| {
            (
                self.tool_highlight_timer,
                self.tool_highlight_name.clone(),
                self.tool_highlight_color,
            )
        });
        // `options.getBackgroundColor(0)` : `0` (aucun fond) quand l'option
        // « Text Background » vaut « Chat » (défaut) ; sinon opacité du texte.
        let tool_highlight_bg = (self.opts.index(options::Opt::BackgroundForChatOnly) == 1)
            .then(|| self.opts.get(options::Opt::TextBackgroundOpacity) as f32);

        // Recharge d'attaque (attribut `ATTACK_SPEED` + arme + effets) lue avant
        // l'emprunt mutable du renderer.
        let player_attack_speed = self.player_attack_speed();
        let reduced_info = self.show_only_reduced_info();
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let (sw, sh) = renderer.screen_size();
        let swf = sw as f32;
        let shf = sh as f32;
        let scale = menu::gui_scale(sw, sh);
        let gw = swf / scale;
        let gh = shf / scale;
        let (mx, my) = (
            self.input_state.mouse_position.0 as f32,
            self.input_state.mouse_position.1 as f32,
        );

        renderer.gui.begin();
        renderer.crosshair_visible = self.game_state == GameState::Playing;

        match self.game_state {
            GameState::MainMenu => {
                // Fond : le monde 3D panoramique s'affiche derrière (TitleScreen Vanilla).
                menu::draw_logo(&mut renderer.gui, scale);
                menu::draw_splash(&mut renderer.gui, scale, &self.splash);
                let l = menu::MainMenuLayout::new(gw, gh, scale);
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.single,
                    &crate::ui::lang_or("menu.singleplayer", "Singleplayer"),
                    menu::hit(l.single, mx, my),
                    false,
                    scale,
                );
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.multi,
                    &crate::ui::lang_or("menu.multiplayer", "Multiplayer"),
                    menu::hit(l.multi, mx, my),
                    false,
                    scale,
                );
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.realms,
                    &crate::ui::lang_or("menu.online", "Minecraft Realms"),
                    menu::hit(l.realms, mx, my),
                    // `TitleScreen.createNormalMenuOptions` : `active = flag`
                    // (multiplayer autorisé) ; Realms est donc actif.
                    false,
                    scale,
                );
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.options,
                    &crate::ui::lang_or("menu.options", "Options..."),
                    menu::hit(l.options, mx, my),
                    false,
                    scale,
                );
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.quit,
                    &crate::ui::lang_or("menu.quit", "Quit Game"),
                    menu::hit(l.quit, mx, my),
                    false,
                    scale,
                );
                menu::draw_image_button(
                    &mut renderer.gui,
                    l.lang,
                    "minecraft_textures_gui_widgets",
                    106.0,
                    menu::hit(l.lang, mx, my),
                );
                menu::draw_image_button(
                    &mut renderer.gui,
                    l.access,
                    "minecraft_textures_gui_accessibility",
                    0.0,
                    menu::hit(l.access, mx, my),
                );
                menu::draw_bottom_texts(&mut renderer.gui, scale);
            }
            GameState::Paused => {
                let l = pause::pause_layout(gw, gh, scale);
                pause::draw_pause(&mut renderer.gui, scale, &l, (mx, my));
            }
            GameState::Settings => {
                // Vanilla `Screen.renderBackground` : dégradé en jeu, dirt hors jeu.
                menu::draw_screen_background(&mut renderer.gui, scale, in_game);
                let l = menu::options_layout(gw, gh, scale);
                menu::draw_options_title(
                    &mut renderer.gui,
                    &crate::ui::lang_or("options.title", "Options"),
                    scale,
                    l.title_y,
                );
                let fov = self.opts.get(options::Opt::Fov);
                let fov_v = ((fov - 30.0) / 80.0).clamp(0.0, 1.0);
                let fov_label = menu::option_value(
                    &crate::ui::lang_or("options.fov", "FOV"),
                    &format!("{:.0}", fov),
                );
                menu::draw_slider(
                    &mut renderer.gui,
                    scale,
                    l.fov,
                    fov_v as f32,
                    &fov_label,
                    menu::hit(l.fov, mx, my),
                );
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.online,
                    &crate::ui::lang_or("options.online", "Online..."),
                    menu::hit(l.online, mx, my),
                    false,
                    scale,
                );
                let labels: Vec<String> = [
                    crate::ui::lang_or("options.skinCustomisation", "Skin Customization..."),
                    crate::ui::lang_or("options.sounds", "Music & Sounds..."),
                    crate::ui::lang_or("options.video", "Video Settings..."),
                    crate::ui::lang_or("options.controls", "Controls..."),
                    crate::ui::lang_or("options.language", "Language..."),
                    crate::ui::lang_or("options.chat.title", "Chat Settings..."),
                    crate::ui::lang_or("options.resourcepack", "Resource Packs..."),
                    crate::ui::lang_or("options.accessibility.title", "Accessibility Settings..."),
                    crate::ui::lang_or("options.telemetry", "Telemetry..."),
                    crate::ui::lang_or(
                        "options.credits_and_attribution",
                        "Credits & Attribution...",
                    ),
                ]
                .to_vec();
                for (b, lab) in l.buttons.iter().zip(labels.iter()) {
                    menu::draw_button_labeled(
                        &mut renderer.gui,
                        *b,
                        lab,
                        menu::hit(*b, mx, my),
                        false,
                        scale,
                    );
                }
                menu::draw_button_labeled(
                    &mut renderer.gui,
                    l.done,
                    &crate::ui::lang_or("gui.done", "Done"),
                    menu::hit(l.done, mx, my),
                    false,
                    scale,
                );
            }
            GameState::OptionsSub => {
                if self.options_sub.uses_list() {
                    let entries = options::build(self.options_sub, &self.opts);
                    menu::draw_options_sub(
                        &mut renderer.gui,
                        scale,
                        gw,
                        gh,
                        self.options_sub.title(),
                        self.options_sub.title_y(),
                        &entries,
                        self.options_scroll,
                        (mx, my),
                        self.options_sub.double_footer(),
                        in_game,
                    );
                } else {
                    let layout = menu::direct_layout(self.options_sub, gw, gh, scale, &self.opts);
                    menu::draw_direct(&mut renderer.gui, scale, &layout, (mx, my), in_game);
                }
            }
            GameState::SelectWorld => {
                let l = menu::select_world_layout(gw, gh, scale);
                menu::draw_select_world(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &self.world_search,
                    self.world_search_focused,
                    &self.world_entries,
                    self.world_selected,
                    0.0,
                    (mx, my),
                );
            }
            GameState::CreateWorld => {
                let l = menu::create_world_layout(gw, gh, scale);
                menu::draw_create_world(
                    &mut renderer.gui,
                    scale,
                    &l,
                    self.create_tab,
                    &self.create_name,
                    &self.create_seed,
                    self.create_gamemode,
                    self.create_difficulty,
                    self.create_allow_cheats,
                    self.create_structures,
                    self.create_bonus,
                    self.create_focus,
                    (mx, my),
                );
            }
            GameState::GameRules => {
                let l = menu::game_rules_layout(gw, gh, scale);
                let rows = menu::game_rules_rows(&self.game_rules);
                let focus = self.rules_focus.clone();
                menu::draw_game_rules(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &rows,
                    self.rules_scroll,
                    focus.as_deref(),
                    &self.rules_edit,
                    (mx, my),
                );
            }
            GameState::DataPacks => {
                menu::draw_pack_selection(&mut renderer.gui, scale, (mx, my));
            }
            GameState::Confirm => {
                let lines = self.confirm_lines.clone();
                if let Some(url) = self.confirm_link_url.clone() {
                    let _ = url;
                    let l = confirm_link::confirm_link_layout_lines(
                        gw,
                        gh,
                        scale,
                        lines.len(),
                    );
                    let copy_label = crate::ui::lang_or("chat.copy", "Copy to Clipboard");
                    let warning = crate::ui::lang_or(
                        "chat.link.warning",
                        "Never open links from people that you don't trust!",
                    );
                    confirm_link::draw_confirm_link(
                        &mut renderer.gui,
                        scale,
                        &l,
                        &self.confirm_title,
                        &lines,
                        &self.confirm_yes,
                        &copy_label,
                        &self.confirm_no,
                        !self.confirm_link_trusted,
                        &warning,
                        (mx, my),
                    );
                } else {
                    let l = confirm::confirm_layout_lines(gw, gh, scale, lines.len());
                    confirm::draw_confirm(
                        &mut renderer.gui,
                        scale,
                        &l,
                        &self.confirm_title,
                        &lines,
                        &self.confirm_yes,
                        &self.confirm_no,
                        (mx, my),
                    );
                }
            }
            GameState::KeyBinds => {
                let l = keybinds::keybinds_layout(gw, gh, scale);
                if in_game {
                    keybinds::draw_keybinds_in_game(
                        &mut renderer.gui,
                        scale,
                        &l,
                        self.keybinds_scroll,
                        self.keybinds_selected,
                        (mx, my),
                    );
                } else {
                    keybinds::draw_keybinds(
                        &mut renderer.gui,
                        scale,
                        &l,
                        self.keybinds_scroll,
                        self.keybinds_selected,
                        (mx, my),
                    );
                }
            }
            GameState::Language => {
                let l = language::language_select_layout(gw, gh, scale);
                let langs = language::available_languages();
                language::draw_language_select_with_background(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &langs,
                    self.language_selected,
                    self.language_scroll,
                    (mx, my),
                    self.world_dir.is_some(),
                );
            }
            GameState::Credits => {
                let l = credits::credits_layout(gw, gh, scale);
                let lines = self.credits_lines.clone();
                if self.credits_prev == GameState::Settings {
                    // Options → `CreditsAndAttributionScreen` (trois boutons).
                    credits::draw_credits(
                        &mut renderer.gui,
                        scale,
                        &l,
                        &lines,
                        self.credits_scroll,
                        (mx, my),
                    );
                } else {
                    // Menu titre → `WinScreen` (défilement seul, sans bouton).
                    credits::draw_win_screen(&mut renderer.gui, scale, &lines, self.credits_scroll);
                }
            }
            GameState::Statistics => {
                let l = statistics::stats_layout(gw, gh, scale);
                let tabs = statistics::tabs_enabled(
                    &statistics::snapshot(),
                    self.worlds.java_stats.as_ref(),
                );
                statistics::draw_statistics_with_background(
                    &mut renderer.gui,
                    scale,
                    &l,
                    self.stats_tab,
                    &stats_rows,
                    self.stats_scroll,
                    (mx, my),
                    self.world_dir.is_some(),
                    tabs,
                );
            }
            GameState::Popup => {
                // Géométrie partagée dessin/clic : lignes redécoupées à la largeur
                // Vanilla `i1` et rects effectifs des boutons (`popup_geometry`).
                let geom = alert::popup_geometry(
                    gw,
                    gh,
                    scale,
                    &self.popup_lines,
                    &self.popup_b1,
                    &self.popup_b2,
                    |s| renderer.gui.text_width(s, scale),
                );
                // Titre rouge pour l'avertissement graphique
                // (`options.graphics.warning.title`, ChatFormatting.RED).
                let title_color = if alert::is_graphics_warning_title(&self.popup_title) {
                    alert::POPUP_TITLE_RED
                } else {
                    menu::WHITE
                };
                alert::draw_popup_geometry(
                    &mut renderer.gui,
                    scale,
                    &geom,
                    &self.popup_title,
                    title_color,
                    &self.popup_b1,
                    &self.popup_b2,
                    (mx, my),
                );
            }
            GameState::Advancements => {
                let l =
                    advancements::advancements_layout(gw, gh, scale, &advancements::default_tabs());
                let java = if self.worlds.java_advancements.is_empty() {
                    None
                } else {
                    Some(self.worlds.java_advancements.as_slice())
                };
                advancements::draw_advancements(
                    &mut renderer.gui,
                    scale,
                    &l,
                    self.adv_tab,
                    self.adv_empty,
                    java,
                    (mx, my),
                );
            }
            GameState::SocialInteractions => {
                let l = social::social_interactions_layout(gw, gh, scale);
                let state = social::SocialScreenState {
                    tab: self.social_tab,
                    search: &self.social_search,
                    search_focused: self.social_search_focused,
                    scroll: self.social_scroll,
                    players: &self.social_players,
                    manager: &self.social_manager,
                    multiplayer: false,
                    server_label: None,
                    in_game: matches!(self.social_prev, GameState::Playing | GameState::Paused),
                };
                social::draw_social_interactions(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &state,
                    (mx, my),
                );
            }
            GameState::Onboarding => {
                onboarding::set_narrator_state(false, 0);
                let l = onboarding::onboarding_layout(gw, gh, scale);
                menu::draw_dark_overlay(&mut renderer.gui, 0.0);
                onboarding::draw_onboarding(&mut renderer.gui, scale, &l, (mx, my));
            }
            GameState::Telemetry => {
                let l = telemetry::telemetry_layout(gw, gh, scale);
                telemetry::draw_telemetry(
                    &mut renderer.gui,
                    scale,
                    &l,
                    self.telemetry_level,
                    (mx, my),
                );
            }
            GameState::Experiments => {
                let l = experiments::experiments_layout(gw, gh, scale);
                experiments::draw_experiments(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &self.experiments_packs,
                    (mx, my),
                );
            }
            GameState::ShareToLan => {
                let l = sharetolan::sharetolan_layout(gw, gh, scale);
                sharetolan::draw_sharetolan(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &self.lan_state,
                    (mx, my),
                );
            }
            GameState::Multiplayer => {
                let l = menu::multiplayer_layout(gw, gh, scale);
                menu::draw_multiplayer(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &self.server_entries,
                    self.server_selected,
                    0.0,
                    (mx, my),
                );
            }
            GameState::EditServer => {
                let l = menu::edit_server_layout(gw, gh, scale);
                menu::draw_edit_server(
                    &mut renderer.gui,
                    scale,
                    &l,
                    &self.edit_name,
                    &self.edit_ip,
                    self.edit_pack,
                    self.edit_focus,
                    (mx, my),
                );
            }
            GameState::DirectJoinServer => {
                let l = menu::direct_join_layout(gw, gh, scale);
                menu::draw_direct_join(&mut renderer.gui, scale, &l, &self.direct_ip, (mx, my));
            }
            GameState::Playing => {
                // Nametags monde (noms + `below_name`) : rendus avant le HUD,
                // comme la passe entités de `LevelRenderer.renderLevel`.
                menu::draw_world_name_tags(
                    &mut renderer.gui,
                    scale,
                    &self.mvp_matrix,
                    &world_name_tags,
                );
                let armor = self.inventory.armor_points();
                // Indicateur d'attaque (`Options.attackIndicator`) : progression
                // `getAttackStrengthScale(0.0)` et délai de l'item en main
                // (`getCurrentItemAttackStrengthDelay`).
                let attack_speed = player_attack_speed;
                let attack = menu::AttackIndicatorState {
                    mode: self.opts.index(options::Opt::AttackIndicator),
                    strength: self.player.as_ref().map_or(1.0, |p| {
                        p.get_attack_strength_scale(0.0, attack_speed)
                    }),
                    delay: crate::physics::player::PlayerPhysics::
                        current_item_attack_strength_delay(attack_speed),
                    pick_living: attack_pick_living,
                    main_hand_left: self.opts.index(options::Opt::MainHand) == 1,
                };
                menu::draw_hud(
                    &mut renderer.gui,
                    &self.inventory,
                    scale,
                    hearts,
                    &self.player_health.food,
                    armor,
                    &self.player_health.breath,
                    hud_tick,
                    self.game_mode,
                    &attack,
                );
                // Menu spectateur (`Gui.render` : `spectatorGui.renderHotbar`
                // remplace la hotbar ; le nom sélectionné est ensuite dessiné
                // à `guiHeight − 35`).
                if self.game_mode == crate::gamerules::GameMode::Spectator {
                    self.spectator_menu.update_fade();
                    if self.spectator_menu.is_open() {
                        self.spectator_menu.draw(&mut renderer.gui, scale, gw, gh);
                    }
                }
                // Titres `/title` + action bar (`Gui.render` : overlay message
                // puis titre/sous-titre, avant le sidebar). Fond noir seulement
                // si l'option « Text Background » n'est pas « Chat »
                // (`options.getBackgroundColor(0)`).
                let title_bg = (self.opts.index(options::Opt::BackgroundForChatOnly) == 1)
                    .then(|| self.opts.get(options::Opt::TextBackgroundOpacity) as f32);
                let title_partial = (self.tick_accumulator / crate::physics::TICK_SECONDS)
                    .clamp(0.0, 1.0);
                menu::draw_title_overlay(
                    &mut renderer.gui,
                    scale,
                    &self.title_display,
                    title_partial,
                    title_bg,
                );
                // Nom de l'item tenu (`Gui.renderSelectedItemName`), après le
                // HUD et avant le viseur comme dans `Gui.render`.
                if let Some((timer, name, color)) = &tool_highlight {
                    menu::draw_selected_item_name(
                        &mut renderer.gui,
                        scale,
                        *timer,
                        name,
                        *color,
                        can_hurt,
                        tool_highlight_bg,
                    );
                }
                // `Gui.renderCrosshair` : l'indicateur du viseur suit la
                // visibilité du viseur (masqué par le chat).
                if !self.chat_open {
                    menu::draw_crosshair_attack_indicator(&mut renderer.gui, scale, &attack);
                }
                if self.gm_switcher_open {
                    update_gamemode_hover(&mut self.gm_hovered, mx, my, scale, gw, gh);
                    draw_gamemode_switcher(
                        &mut renderer.gui,
                        scale,
                        self.gm_hovered,
                    );
                } else {
                    reset_gamemode_first_mouse();
                }
                // Scoreboard sidebar (`Gui.renderScoreboardSidebar`) : après le
                // HUD, avant le chat (ordre de `Gui.render`).
                if let Some(sidebar) = &sidebar {
                    menu::draw_scoreboard_sidebar(&mut renderer.gui, scale, sidebar);
                }
                // `Gui.render` sommeil : voile `0x101020` d'alpha
                // `(int)(220 × f5)` par-dessus le HUD, puis fondu de sortie
                // 100→110 ticks. Dessiné avant le chat/debug comme Vanilla.
                if let Some(color) =
                    crate::render::overlay::sleep_fade_color(self.sleep.sleep_timer)
                {
                    let (w, h) = renderer.gui.screen;
                    renderer.gui.draw_rect([0.0, 0.0, w, h], color);
                }
                // `Gui.renderSavingIndicator` : dernier élément de `Gui.render`,
                // texte « Saving world » en bas à droite pendant l'autosave
                // (option `showAutosaveIndicator`, défaut ON).
                let show_autosave = self.opts.index(options::Opt::ShowAutosave) == 1;
                let frame_time = (self.tick_accumulator / crate::physics::TICK_SECONDS)
                    .clamp(0.0, 1.0);
                crate::ui::hud::draw_saving_indicator(
                    &mut renderer.gui,
                    scale,
                    show_autosave,
                    &self.autosave_indicator,
                    frame_time,
                );
            }
            GameState::Inventory | GameState::Crafting | GameState::Furnace => {
                // Vanilla n'affiche **pas** le HUD (hotbar/cœurs/faim/XP) derrière
                // un écran de conteneur : seul le panneau et son fond sombre sont
                // dessinés (`AbstractContainerScreen`).
                // `Screen.renderTransparentBackground` : dégradé #C0101010→#D0101010.
                crate::ui::draw_ingame_gradient(&mut renderer.gui);
                if self
                    .container
                    .as_ref()
                    .is_some_and(|c| c.creative.is_some())
                {
                    // Inventaire créatif : onglets + grille + curseur + poubelle.
                    if let Some(c) = &mut self.container {
                        if let Some(lines) = menu::creative::draw_creative(
                            &mut renderer.gui,
                            scale,
                            c,
                            &self.inventory,
                            (mx, my),
                        ) {
                            menu::tooltip::draw(&mut renderer.gui, scale, (mx, my), &lines);
                        }
                    }
                } else if let Some(c) = &self.container {
                    menu::draw_container(&mut renderer.gui, scale, c, &self.inventory, (mx, my));
                }
                // Panneau d'effets (`EffectRenderingInventoryScreen`, dont
                // hérite `CreativeModeInventoryScreen`) : à droite du panneau,
                // dessiné après le contenu comme le `render()` Vanilla.
                if let Some(c) = &self.container {
                    if let Some(state) = &c.creative {
                        let l = menu::creative::creative_layout(
                            state.tab,
                            !state.search.is_empty(),
                            gw,
                            gh,
                            scale,
                        );
                        menu::draw_effects_panel(
                            &mut renderer.gui,
                            scale,
                            &self.worlds.effects,
                            l.panel[0],
                            l.panel[1],
                            menu::creative::PANEL_W,
                            (mx, my),
                        );
                    } else if c.kind == ContainerKind::PlayerInventory {
                        let layout = menu::container_layout_ex(
                            c.kind,
                            c.chest_double(),
                            swf,
                            shf,
                            scale,
                        );
                        menu::draw_effects_panel(
                            &mut renderer.gui,
                            scale,
                            &self.worlds.effects,
                            layout.panel[0],
                            layout.panel[1],
                            c.kind.gui_width(),
                            (mx, my),
                        );
                    }
                }
            }
        }

        // ===== Overlays en jeu : chat, debug (F3), liste joueurs (Tab) =====
        if matches!(
            self.game_state,
            GameState::Playing | GameState::Inventory | GameState::Crafting | GameState::Furnace
        ) || self.chat_open
        {
            renderer.crosshair_visible = self.game_state == GameState::Playing
                && !self.chat_open
                && !self.sleep.sleeping;

            // Chat (options réellement appliquées : échelle, largeur, hauteurs,
            // opacités, visibilité, couleurs) + défilement + curseur clignotant.
            let chat_opts = chatscreen::ChatOptions::from_options(&self.opts);
            static CHAT_BLINK_START: std::sync::OnceLock<std::time::Instant> =
                std::sync::OnceLock::new();
            let blink_time = CHAT_BLINK_START
                .get_or_init(std::time::Instant::now)
                .elapsed()
                .as_secs_f32();
            chatscreen::draw_chat_screen_with_options(
                &mut renderer.gui,
                scale,
                self.chat_messages.lines(),
                &self.chat_input,
                self.chat_open,
                self.chat_scroll,
                self.chat_unread,
                blink_time,
                &chat_opts,
            );

            // Debug F3 : `DebugScreenOverlay.getGameInformation` (colonne de
            // gauche, ordre/labels/formats Vanilla) + `getSystemInformation`
            // (colonne de droite, seul le bloc visé est disponible).
            if self.debug_open {
                let fps_now =
                    self.frame_count as f32 / self.last_fps_time.elapsed().as_secs_f32().max(0.001);
                let (lines, sys) = match &self.player {
                    Some(p) => {
                        let bx = p.position.x.floor() as i32;
                        let by = p.position.y.floor() as i32;
                        let bz = p.position.z.floor() as i32;
                        let dbg = renderer.debug_stats();
                        let (light, biome, target, dimension, inhabited_time) =
                            match self.world.lock() {
                                Ok(world) => {
                                    let light = world.get_light_world(bx, by, bz);
                                    let target = self.targeted_block.map(|(x, y, z)| {
                                        (
                                            x,
                                            y,
                                            z,
                                            crate::world::chunk::block_name(
                                                world.get_block_world(x, y, z),
                                            ),
                                        )
                                    });
                                    let biome =
                                        crate::world::gen::worldgen_biome_at_fiddled(
                                            world.generator.seed(),
                                            bx,
                                            by,
                                            bz,
                                        )
                                        .map(crate::world::gen::biome_key)
                                        .unwrap_or("unknown");
                                    (
                                        light,
                                        biome,
                                        target,
                                        world.dimension.key(),
                                        world.inhabited_time_at(bx, bz),
                                    )
                                }
                                Err(_) => (0, "unknown", None, "minecraft:overworld", 0),
                            };
                        let sky = crate::world::chunk::light::sky_light_of(light) as i32;
                        let block_light =
                            crate::world::chunk::light::block_light_of(light) as i32;
                        // `getRawBrightness(pos, 0)` = max(sky − 0, block).
                        let client_light = sky.max(block_light);
                        let biome = biome.to_string();
                        let moon = menu::moon_brightness(self.world_time);
                        let (effective, special) = menu::difficulty_instance(
                            self.worlds.difficulty as i32,
                            self.world_time,
                            inhabited_time,
                            moon,
                        );
                        let lines = menu::debug_game_information(&menu::DebugGameInfo {
                            reduced: reduced_info,
                            fps: fps_now as i32,
                            max_framerate: self.opts.get(options::Opt::MaxFramerate) as i32,
                            vsync: self.opts.index(options::Opt::VSync) == 1,
                            graphics: match self.opts.index(options::Opt::Graphics) {
                                0 => "fast",
                                1 => "fancy",
                                _ => "fabulous",
                            },
                            clouds: match self.opts.index(options::Opt::Clouds) {
                                0 => "off",
                                1 => "fast",
                                _ => "fancy",
                            },
                            biome_blend: self.opts.get(options::Opt::BiomeBlend) as i32,
                            drawn_chunks: dbg.drawn_chunks,
                            total_chunks: dbg.visible_chunks,
                            view_distance: self.render_distance,
                            rendered_entities: dbg.entities,
                            entity_count: self.mobs.len(),
                            culled_entities: dbg.culled_entities,
                            simulation_distance: self
                                .opts
                                .get(options::Opt::SimulationDistance)
                                as i32,
                            particles: dbg.particles,
                            dimension,
                            forced_chunks: 0,
                            x: p.position.x as f64,
                            y: p.position.y as f64,
                            z: p.position.z as f64,
                            block_x: bx,
                            block_y: by,
                            block_z: bz,
                            yaw: p.camera.yaw,
                            pitch: p.camera.pitch,
                            client_light,
                            sky_light: sky,
                            block_light,
                            biome: &biome,
                            local_difficulty: Some((effective, special, self.world_time)),
                        });
                        let display = Some((sw.max(1), sh.max(1)));
                        (
                            lines,
                            menu::debug_system_information(
                                if reduced_info { None } else { target },
                                crate::render::gpu_name(),
                                display,
                                reduced_info,
                            ),
                        )
                    }
                    None => (
                        vec!["Minecraft 1.20.1 (1.20.1/vanilla)".to_string()],
                        Vec::new(),
                    ),
                };
                menu::draw_debug(&mut renderer.gui, scale, &lines);
                menu::draw_debug_column(&mut renderer.gui, scale, &sys, true);

                // F3+2 : graphe des durées de frame (`DebugScreenOverlay.drawChart`).
                if renderer.debug_fps_chart_enabled() {
                    let max_fr = self.opts.get(options::Opt::MaxFramerate) as i32;
                    renderer.draw_debug_fps_chart(scale, max_fr);
                }

                // F3+Maj : pie chart du profileur continu (`renderFpsMeter`).
                if let Some(results) = &self.pie_results {
                    crate::render::profiler::draw_fps_pie(
                        &mut renderer.gui,
                        results,
                        &self.pie_path,
                    );
                }
            }

            // Liste des joueurs (Tab) : `Gui.render` n'affiche la liste solo
            // que si Tab est tenu ET qu'un objectif `list` (ou header/footer)
            // existe (`TabListHud::should_render`).
            if let Some(tab_list) = &tab_list {
                if tab_list.should_render(self.tab_open) {
                    menu::draw_player_list(&mut renderer.gui, scale, tab_list);
                }
            }
        }

        // Toasts (advancements/recettes/système) : toujours au-dessus de
        // l'écran courant, en haut à droite (`ToastComponent.render`).
        crate::ui::toast::draw_global(&mut renderer.gui, scale);
    }
}

// ─────────────────────────── Sons d'interface (UI) ───────────────────────────

impl App {
    /// L'écran de menu courant a-t-il été ouvert depuis le jeu ? (Options ou
    /// sous-écran ouvert depuis le menu pause : Vanilla dessine alors le
    /// dégradé `renderTransparentBackground` au lieu du dirt.)
    pub(crate) fn in_game_menu(&self) -> bool {
        matches!(
            self.prev_game_state,
            Some(GameState::Paused | GameState::Playing)
        )
    }

    /// Joue un son d'interface non spatialisé (`SimpleSoundInstance.forUI`).
    pub(crate) fn play_ui_sound(&mut self, ev: audio::SoundEvent) {
        #[cfg(test)]
        ui_sound_log::push(ev);
        if let Some(audio) = &mut self.audio {
            audio.play_ui(ev);
        }
    }

    /// Clic de widget Vanilla (`ui.button.click`, alias `UiButtonClick`).
    pub(crate) fn play_ui_click(&mut self) {
        self.play_ui_sound(audio::SoundEvent::UiButtonClick);
    }

    /// Émet le clic **si** la souris est sur un widget interactif (bouton,
    /// slider, cycle, case à cocher, onglet…) de l'écran courant. C'est le
    /// point unique branché par `app/events.rs` : aucun son sur un clic vide.
    pub(crate) fn emit_ui_click_at(
        &mut self,
        mx: f32,
        my: f32,
        scale: f32,
        gw: f32,
        gh: f32,
    ) -> bool {
        if self.ui_click_target(mx, my, scale, gw, gh) {
            self.play_ui_click();
            true
        } else {
            false
        }
    }

    /// Échap ferme-t-il l'écran courant comme le ferait un bouton Vanilla ?
    /// (`Screen.keyPressed` → `onClose` ; pas de son sur Échap en jeu, sur le
    /// titre, ni pendant la réassignation d'une touche.)
    pub(crate) fn menu_escape_plays_click(&self) -> bool {
        match self.game_state {
            GameState::MainMenu | GameState::Playing | GameState::Paused => false,
            GameState::Inventory | GameState::Crafting | GameState::Furnace => false,
            GameState::KeyBinds => self.keybinds_selected.is_none(),
            GameState::Settings
            | GameState::OptionsSub
            | GameState::SelectWorld
            | GameState::Multiplayer
            | GameState::CreateWorld
            | GameState::EditServer
            | GameState::DirectJoinServer
            | GameState::GameRules
            | GameState::DataPacks
            | GameState::Confirm
            | GameState::Language
            | GameState::Credits
            | GameState::Statistics
            | GameState::Popup
            | GameState::Advancements
            | GameState::SocialInteractions
            | GameState::Telemetry
            | GameState::Experiments
            | GameState::ShareToLan
            | GameState::Onboarding => true,
        }
    }

    /// Le clic `(mx, my)` tombe-t-il sur un widget qui joue `ui.button.click` ?
    pub(crate) fn ui_click_target(&self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> bool {
        let inside = |r: [f32; 4]| menu::hit(r, mx, my);
        match self.game_state {
            GameState::MainMenu => {
                let l = menu::MainMenuLayout::new(gw, gh, scale);
                if inside(l.single)
                    || inside(l.multi)
                    || inside(l.options)
                    || inside(l.quit)
                    || inside(l.lang)
                    || inside(l.access)
                {
                    return true;
                }
                // « Copyright Mojang AB… » est un bouton (ouvre les crédits).
                if let Some(r) = &self.renderer {
                    let cr = "By Unstasium";
                    let cw = r.gui.text_width(cr, scale);
                    let rect = [
                        gw * scale - cw - 2.0 * scale,
                        (gh - 10.0) * scale,
                        cw,
                        10.0 * scale,
                    ];
                    return inside(rect);
                }
                false
            }
            GameState::Paused => {
                let l = pause::pause_layout(gw, gh, scale);
                inside(l.back)
                    || inside(l.advancements)
                    || inside(l.statistics)
                    || inside(l.feedback)
                    || inside(l.report_bugs)
                    || inside(l.options)
                    || inside(l.lan)
                    || inside(l.quit)
            }
            GameState::Settings => {
                let l = menu::options_layout(gw, gh, scale);
                inside(l.fov)
                    || inside(l.online)
                    || inside(l.done)
                    || l.buttons.iter().any(|b| inside(*b))
            }
            GameState::OptionsSub => {
                if self.options_sub == options::SubScreen::Accessibility {
                    let guide = [
                        (gw / 2.0 - 155.0) * scale,
                        (gh - 27.0) * scale,
                        150.0 * scale,
                        20.0 * scale,
                    ];
                    if inside(guide) {
                        return true;
                    }
                }
                let done = if self.options_sub.double_footer() {
                    [
                        (gw / 2.0 + 5.0) * scale,
                        (gh - 27.0) * scale,
                        150.0 * scale,
                        20.0 * scale,
                    ]
                } else {
                    [
                        (gw / 2.0 - 100.0) * scale,
                        (gh - 27.0) * scale,
                        200.0 * scale,
                        20.0 * scale,
                    ]
                };
                if inside(done) {
                    return true;
                }
                if !self.options_sub.uses_list() {
                    let layout = menu::direct_layout(self.options_sub, gw, gh, scale, &self.opts);
                    if layout.nav.iter().any(|(r, _, _)| inside(*r)) {
                        return true;
                    }
                    return layout.widgets.iter().any(|w| {
                        inside(w.rect)
                            && options::option_enabled(w.cell.opt)
                            && !matches!(&w.cell.widget, options::Widget::Plain)
                    });
                }
                let entries = options::build(self.options_sub, &self.opts);
                let width = gw as i32;
                let height = gh as i32;
                entries.iter().enumerate().any(|(i, e)| {
                    let top = options::row_top(self.options_scroll, i, height);
                    if top + options::ITEM_HEIGHT < options::list_y0()
                        || top > options::list_y1(height)
                    {
                        return false;
                    }
                    options::widget_rects(e, width, top)
                        .iter()
                        .enumerate()
                        .any(|(ci, r)| {
                            let pr = [r[0] * scale, r[1] * scale, r[2] * scale, r[3] * scale];
                            inside(pr)
                                && options::cell_at_ref(e, ci).is_some_and(|c| {
                                    options::option_enabled(c.opt)
                                        && !matches!(&c.widget, options::Widget::Plain)
                                })
                        })
                })
            }
            GameState::SelectWorld => {
                if self.worlds.edit_world.is_some() {
                    let l = crate::ui::screens::edit_world::edit_world_layout(gw, gh, scale);
                    let reset_active = self
                        .worlds
                        .edit_world
                        .as_ref()
                        .is_some_and(|s| s.reset_icon_active);
                    return inside(l.cancel)
                        || (inside(l.save) && !self.world_search.trim().is_empty())
                        || (inside(l.reset_icon) && reset_active)
                        || inside(l.open_folder)
                        || inside(l.backup)
                        || inside(l.backup_folder);
                }
                let l = menu::select_world_layout(gw, gh, scale);
                let selected = self.world_selected.is_some();
                inside(l.create)
                    || inside(l.cancel)
                    || (selected
                        && (inside(l.select)
                            || inside(l.edit)
                            || inside(l.delete)
                            || inside(l.recreate)))
            }
            GameState::CreateWorld => {
                if let Some(state) = self.worlds.create_flat_presets.as_ref() {
                    let l =
                        crate::ui::screens::flat_world::flat_preset_layout(gw, gh, scale);
                    return inside(l.cancel)
                        || (inside(l.select) && state.select_active())
                        || inside(l.export)
                        || inside(l.list);
                }
                if let Some(state) = self.worlds.create_flat_editor.as_ref() {
                    let l = crate::ui::screens::flat_world::flat_world_layout(gw, gh, scale);
                    return (inside(l.remove) && state.can_remove_selected())
                        || inside(l.presets)
                        || inside(l.done)
                        || inside(l.cancel)
                        || inside(l.list);
                }
                if let Some(state) = self.worlds.create_biome_editor.as_ref() {
                    let l = crate::ui::screens::single_biome::single_biome_layout(
                        gw, gh, scale,
                    );
                    return (inside(l.done) && state.selected.is_some())
                        || inside(l.cancel)
                        || inside(l.list);
                }
                let l = menu::create_world_layout(gw, gh, scale);
                if l.tabs.iter().any(|r| inside(*r)) || inside(l.cancel) || inside(l.create) {
                    return true;
                }
                match self.create_tab {
                    0 => inside(l.game_mode) || inside(l.difficulty) || inside(l.allow_cheats),
                    1 => inside(l.world_type)
                        || (inside(l.customize)
                            && crate::ui::screens::create_world::has_preset_editor(
                                self.worlds.create_world_type,
                            ))
                        || inside(l.structures)
                        || inside(l.bonus),
                    _ => inside(l.game_rules) || inside(l.experiments) || inside(l.data_packs),
                }
            }
            GameState::GameRules => {
                let l = menu::game_rules_layout(gw, gh, scale);
                if inside(l.done) || inside(l.cancel) {
                    return true;
                }
                let rows = menu::game_rules_rows(&self.game_rules);
                for (i, row) in rows.iter().enumerate() {
                    let (_, top, widget) = menu::game_rules_row_pos(gw, i, self.rules_scroll);
                    let top_px = top * scale;
                    if top_px + 24.0 * scale < l.list[1] || top_px > l.list[1] + l.list[3] {
                        continue;
                    }
                    let r = [
                        widget[0] * scale,
                        widget[1] * scale,
                        widget[2] * scale,
                        widget[3] * scale,
                    ];
                    if matches!(row, menu::RuleRow::BoolRule { .. }) && inside(r) {
                        return true;
                    }
                }
                false
            }
            GameState::DataPacks => menu::pack_click_target(mx, my, scale, gw, gh),
            GameState::Multiplayer => {
                let l = menu::multiplayer_layout(gw, gh, scale);
                let selected = self.server_selected;
                inside(l.cancel)
                    || inside(l.add)
                    || inside(l.direct)
                    || inside(l.refresh)
                    || (inside(l.join) && selected.is_some())
                    || (inside(l.edit)
                        && selected.is_some_and(|s| {
                            s < crate::ui::screens::multiplayer::LAN_SELECTION_BASE
                        }))
                    || (inside(l.delete)
                        && selected.is_some_and(|s| {
                            s < crate::ui::screens::multiplayer::LAN_SELECTION_BASE
                        }))
            }
            GameState::EditServer => {
                let l = menu::edit_server_layout(gw, gh, scale);
                inside(l.pack)
                    || inside(l.cancel)
                    || (inside(l.done)
                        && !self.edit_name.trim().is_empty()
                        && !self.edit_ip.trim().is_empty())
            }
            GameState::DirectJoinServer => {
                let l = menu::direct_join_layout(gw, gh, scale);
                inside(l.cancel) || (inside(l.join) && !self.direct_ip.trim().is_empty())
            }
            GameState::Confirm => {
                if self.confirm_link_url.is_some() {
                    let l = confirm_link::confirm_link_layout_lines(
                        gw,
                        gh,
                        scale,
                        self.confirm_lines.len(),
                    );
                    inside(l.yes) || inside(l.copy) || inside(l.no)
                } else {
                    let l =
                        confirm::confirm_layout_lines(gw, gh, scale, self.confirm_lines.len());
                    inside(l.yes) || inside(l.no)
                }
            }
            GameState::KeyBinds => {
                let l = keybinds::keybinds_layout(gw, gh, scale);
                if inside(l.done) || (inside(l.reset) && keybinds::any_non_default()) {
                    return true;
                }
                let height = gh as i32;
                (0..keybinds::row_count()).any(|row| {
                    let Some(idx) = keybinds::binding_at_row(row) else {
                        return false;
                    };
                    let top = keybinds::row_top(self.keybinds_scroll, row, height);
                    inside(keybinds::change_rect(scale, gw, top))
                        || (inside(keybinds::reset_rect(scale, gw, top))
                            && !keybinds::is_default(idx))
                })
            }
            GameState::Language => {
                let l = language::language_select_layout(gw, gh, scale);
                inside(l.done) || inside(l.force_unicode)
            }
            GameState::Credits => {
                if self.worlds.credits_scroll_view {
                    return false;
                }
                let l = credits::credits_layout(gw, gh, scale);
                inside(l.done) || inside(l.credits) || inside(l.attribution) || inside(l.licenses)
            }
            GameState::Statistics => {
                let l = statistics::stats_layout(gw, gh, scale);
                let tabs = statistics::tabs_enabled(
                    &statistics::snapshot(),
                    self.worlds.java_stats.as_ref(),
                );
                inside(l.done)
                    || inside(l.general)
                    || (inside(l.items) && tabs[1])
                    || (inside(l.mobs) && tabs[2])
            }
            GameState::Popup => {
                let Some(r) = self.renderer.as_ref() else {
                    return false;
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
                geom.button_at(mx, my).is_some()
            }
            GameState::Advancements => {
                let l =
                    advancements::advancements_layout(gw, gh, scale, &advancements::default_tabs());
                inside(l.done) || advancements::tab_at(&l, mx, my).is_some()
            }
            GameState::SocialInteractions => {
                self.social_click_target(mx, my, scale, gw, gh)
            }
            GameState::Onboarding => {
                let l = onboarding::onboarding_layout(gw, gh, scale);
                (inside(l.narrator) && l.narrator_available)
                    || inside(l.accessibility)
                    || inside(l.language)
                    || inside(l.continue_btn)
            }
            GameState::Telemetry => {
                let l = telemetry::telemetry_layout(gw, gh, scale);
                inside(l.done)
                    || inside(l.give_feedback)
                    || inside(l.open_data)
                    || inside(l.privacy)
            }
            GameState::Experiments => {
                let l = experiments::experiments_layout(gw, gh, scale);
                if inside(l.done) || inside(l.cancel) {
                    return true;
                }
                (0..self.experiments_packs.len()).any(|i| inside(l.row(scale, 2, i).switch))
            }
            GameState::ShareToLan => {
                let l = sharetolan::sharetolan_layout(gw, gh, scale);
                inside(l.cancel)
                    || (inside(l.start) && self.lan_state.start_enabled())
                    || inside(l.game_mode)
                    || inside(l.allow_commands)
            }
            GameState::Playing => {
                if !self.dead {
                    return false;
                }
                let l = death::death_layout(gw, gh, scale);
                death::death_button_at(&l, death::buttons_active(self.death_ticks), mx, my)
                    .is_some()
            }
            GameState::Inventory | GameState::Crafting | GameState::Furnace => {
                self.container_click_target(mx, my, scale, gw, gh)
            }
        }
    }

    /// Le clic tombe-t-il sur un slot / bouton de la fenêtre de conteneur ?
    /// (Les champs de saisie et les barres de défilement ne jouent pas de clic.)
    fn container_click_target(&self, mx: f32, my: f32, scale: f32, gw: f32, gh: f32) -> bool {
        let Some(c) = &self.container else {
            return false;
        };
        let inside = |r: [f32; 4]| menu::hit(r, mx, my);
        let swf = gw * scale;
        let shf = gh * scale;

        // Éditeur de livre : seuls Done/Sign/Finalize/Cancel jouent
        // `ui.button.click` ; les boutons de page jouent `item.book.page_turn`
        // via l'action `PageChanged`.
        if crate::ui::screens::book::editor_open() {
            return crate::ui::screens::book::hit_ui_button(mx, my, swf, shf, scale);
        }
        // Écran de lecture : seuls Done / Take Book jouent `ui.button.click`
        // (les boutons de page du lecteur laissent le son `item.book.page_turn`
        // au `levelEvent 1043` du changement de page).
        if crate::ui::screens::lectern::is_open() {
            return crate::ui::screens::lectern::hit_action(mx, my, swf, shf, scale)
                .is_some_and(|action| action.plays_ui_click());
        }

        if let Some(state) = &c.creative {
            let l =
                menu::creative::creative_layout(state.tab, !state.search.is_empty(), gw, gh, scale);
            return menu::creative::hit_tab(&l, (mx, my)).is_some()
                || menu::creative::hit_slot(&l, (mx, my)).is_some();
        }

        let layout = menu::container_layout_ex(c.kind, c.chest_double(), swf, shf, scale);
        if let Some(ui) = menu::container_book_ui(c.kind, layout.panel[0], swf, shf, scale) {
            if inside(ui.button) {
                return true;
            }
            if ui.open
                && crate::container::recipe_book::view(c.kind, &self.inventory, &c.grid, c.dim())
                    .is_some_and(|view| {
                        !matches!(
                            menu::book_click(&view, &ui, (mx, my), false),
                            menu::BookClick::None
                        )
                    })
            {
                return true;
            }
        }
        layout
            .slots
            .iter()
            .any(|gs| inside(menu::slot_hit_rect(gs.rect)))
    }

    /// Prépare les nametags monde à dessiner (`PlayerRenderer.renderNameTag` +
    /// `LivingEntityRenderer.shouldShowName`) :
    ///   - joueur local en 3ᵉ personne (non mort) : `Player.shouldShowName()` =
    ///     vrai, `CustomNameVisible` non modélisé ; nom formaté par l'équipe,
    ///     ligne `DisplaySlot::BelowName` dessous ;
    ///   - stands d'armure portant un `CustomName` (`ArmorStandRenderer.
    ///     shouldShowName` : `isCustomNameVisible`, supposé vrai à l'import) ;
    ///   - filtrage par `Team.nameTagVisibility` et `Entity.isInvisibleTo`
    ///     (`seeFriendlyInvisibles`) via le scoreboard, culling 64 blocs.
    fn world_name_tags(&self) -> Vec<menu::WorldNameTag> {
        use crate::world::scoreboard::{is_invisible_to, name_tag_visible};
        if self.dead {
            return Vec::new();
        }
        let Some(player) = &self.player else {
            return Vec::new();
        };
        let Ok(world) = self.world.lock() else {
            return Vec::new();
        };
        let sb = &world.scoreboard;
        let viewer = &self.player_name;
        let viewer_team = sb.player_team(viewer);
        let partial =
            (self.tick_accumulator / crate::physics::TICK_SECONDS).clamp(0.0, 1.0);
        let camera_eye = player.render_eye_position(partial);
        let mut tags = Vec::new();

        if self.camera_mode != 0 {
            let entity_team = sb.player_team(viewer);
            let invisible = crate::entity::effect::is_invisible(&self.worlds.effects);
            let visible_to_viewer = !is_invisible_to(entity_team, viewer_team, invisible);
            if name_tag_visible(entity_team, viewer_team, visible_to_viewer) {
                let name = entity_team
                    .map(|team| team.formatted_member_name(viewer))
                    .unwrap_or_else(|| viewer.clone());
                let color = entity_team
                    .map(|team| menu::team_text_color(&team.color))
                    .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                let pos = player.render_position(partial);
                let anchor_y = pos.y + crate::physics::PLAYER_HEIGHT + 0.5;
                let dx = pos.x - camera_eye.x;
                let dy = anchor_y - camera_eye.y;
                let dz = pos.z - camera_eye.z;
                tags.push(menu::WorldNameTag {
                    position: [pos.x, anchor_y, pos.z],
                    name,
                    color,
                    below_name: menu::below_name_hud(
                        sb,
                        viewer,
                        Some(self.player_health.health),
                    ),
                    distance_sq: dx * dx + dy * dy + dz * dz,
                });
            }
        }

        for stand in &self.worlds.armor_stands {
            let Some(custom_name) = stand.custom_name.as_deref() else {
                continue;
            };
            if custom_name.is_empty() {
                continue;
            }
            let score_name = stand.uuid.map(crate::world::java_stats::java_uuid_string);
            let entity_team = score_name
                .as_deref()
                .and_then(|name| sb.player_team(name));
            let visible_to_viewer =
                !is_invisible_to(entity_team, viewer_team, stand.invisible);
            if !name_tag_visible(entity_team, viewer_team, visible_to_viewer) {
                continue;
            }
            let name = entity_team
                .map(|team| team.formatted_member_name(custom_name))
                .unwrap_or_else(|| custom_name.to_string());
            let color = entity_team
                .map(|team| menu::team_text_color(&team.color))
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let pos = stand.position;
            let anchor_y = pos.y + stand.dimensions().1 + 0.5;
            let dx = pos.x - camera_eye.x;
            let dy = anchor_y - camera_eye.y;
            let dz = pos.z - camera_eye.z;
            tags.push(menu::WorldNameTag {
                position: [pos.x, anchor_y, pos.z],
                name,
                color,
                below_name: None,
                distance_sq: dx * dx + dy * dy + dz * dz,
            });
        }
        // Mobs vivants nommés (`LivingEntityRenderer.shouldShowName` : un nom
        // personnalisé suffit, 64 blocs, équipe/invisibilité respectées).
        for mob in &self.mobs {
            if mob.is_dead() {
                continue;
            }
            let Some(custom_name) = mob.custom_name.as_deref() else {
                continue;
            };
            if custom_name.is_empty() {
                continue;
            }
            let score_name = mob
                .java_uuid
                .map(crate::world::java_stats::java_uuid_string);
            let entity_team = score_name
                .as_deref()
                .and_then(|name| sb.player_team(name));
            let invisible = crate::entity::effect::is_invisible(&mob.effects);
            let visible_to_viewer =
                !is_invisible_to(entity_team, viewer_team, invisible);
            if !name_tag_visible(entity_team, viewer_team, visible_to_viewer) {
                continue;
            }
            let name = entity_team
                .map(|team| team.formatted_member_name(custom_name))
                .unwrap_or_else(|| custom_name.to_string());
            let color = entity_team
                .map(|team| menu::team_text_color(&team.color))
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let pos = mob.position;
            let anchor_y = pos.y + mob.height() + 0.5;
            let dx = pos.x - camera_eye.x;
            let dy = anchor_y - camera_eye.y;
            let dz = pos.z - camera_eye.z;
            tags.push(menu::WorldNameTag {
                position: [pos.x, anchor_y, pos.z],
                name,
                color,
                below_name: None,
                distance_sq: dx * dx + dy * dy + dz * dz,
            });
        }
        // Les plus lointains d'abord (les proches dessinés au-dessus).
        tags.sort_by(|a, b| b.distance_sq.total_cmp(&a.distance_sq));
        tags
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

    fn center(r: [f32; 4]) -> (f32, f32) {
        (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    /// Un clic sur un bouton émet `ui.button.click` (sans périphérique audio) ;
    /// un clic dans le vide n'émet rien.
    #[test]
    fn ui_click_emits_only_on_widgets() {
        let _ = ui_sound_log::take();
        let mut app = test_app();
        app.game_state = GameState::MainMenu;

        let l = menu::MainMenuLayout::new(320.0, 240.0, 1.0);
        let (x, y) = center(l.options);
        assert!(app.emit_ui_click_at(x, y, 1.0, 320.0, 240.0));
        assert_eq!(
            ui_sound_log::take(),
            vec![audio::SoundEvent::UiButtonClick],
            "Options… doit jouer ui.button.click"
        );

        // Clic vide (coin haut-gauche) : aucun son.
        assert!(!app.emit_ui_click_at(1.0, 1.0, 1.0, 320.0, 240.0));
        assert!(ui_sound_log::take().is_empty());
    }

    /// « Done » des Options / du menu pause, slider et onglets sont des widgets.
    #[test]
    fn ui_click_targets_done_slider_and_tabs() {
        let mut app = test_app();

        app.game_state = GameState::Settings;
        let l = menu::options_layout(320.0, 240.0, 1.0);
        let (dx, dy) = center(l.done);
        assert!(app.ui_click_target(dx, dy, 1.0, 320.0, 240.0));

        app.game_state = GameState::Paused;
        let p = pause::pause_layout(320.0, 240.0, 1.0);
        let (bx, by) = center(p.back);
        assert!(app.ui_click_target(bx, by, 1.0, 320.0, 240.0));

        app.game_state = GameState::CreateWorld;
        let c = menu::create_world_layout(320.0, 240.0, 1.0);
        let (tx, ty) = center(c.tabs[1]);
        assert!(app.ui_click_target(tx, ty, 1.0, 320.0, 240.0));
    }

    /// Un slot d'inventaire joue le clic Vanilla (bouton de conteneur).
    #[test]
    fn container_slot_click_is_ui_click() {
        let mut app = test_app();
        app.open_container(ContainerKind::PlayerInventory);
        let scale = menu::gui_scale(1280, 720);
        let gw = 1280.0 / scale;
        let gh = 720.0 / scale;
        let layout =
            menu::container_layout_ex(ContainerKind::PlayerInventory, false, 1280.0, 720.0, scale);
        let slot = layout.slots[0].rect;
        let (x, y) = center(slot);
        assert!(app.ui_click_target(x, y, scale, gw, gh));
        // Hors panneau : pas de clic UI.
        assert!(!app.ui_click_target(2.0, 2.0, scale, gw, gh));
    }

    /// Échap ne joue un clic que lorsqu'il ferme un écran de menu.
    #[test]
    fn escape_click_scope() {
        let mut app = test_app();
        app.game_state = GameState::Paused;
        assert!(
            !app.menu_escape_plays_click(),
            "retour au jeu : pas de clic"
        );
        app.game_state = GameState::Playing;
        assert!(!app.menu_escape_plays_click());
        app.game_state = GameState::Settings;
        assert!(app.menu_escape_plays_click());
        app.game_state = GameState::KeyBinds;
        app.keybinds_selected = Some(0);
        assert!(
            !app.menu_escape_plays_click(),
            "réassignation : pas de clic"
        );
        app.keybinds_selected = None;
        assert!(app.menu_escape_plays_click());
    }

    /// Options en jeu : le fond passe du dirt au gradient Vanilla.
    #[test]
    fn in_game_menu_detection() {
        let mut app = test_app();
        app.prev_game_state = Some(GameState::Paused);
        assert!(app.in_game_menu());
        app.prev_game_state = Some(GameState::MainMenu);
        assert!(!app.in_game_menu());
        app.prev_game_state = None;
        assert!(!app.in_game_menu());
    }

    /// `GameModeSwitcherScreen` : quatre slots 26×26, pas de 31, centrés
    /// (`ALL_SLOTS_WIDTH = 4*31 − 5 = 119`).
    #[test]
    fn gamemode_switcher_geometry_and_hit() {
        let slots = gamemode_slots(320.0, 240.0, 1.0);
        assert_eq!(slots[0], [320.0 / 2.0 - 59.0, 240.0 / 2.0 - 31.0, 26.0, 26.0]);
        assert_eq!(slots[3][0], 101.0 + 3.0 * 31.0);
        for i in 1..4 {
            assert_eq!(slots[i][0] - slots[i - 1][0], 31.0);
            assert_eq!(slots[i][1], slots[0][1]);
        }
        // Centre du 2e slot = index 1 ; hors slots = None.
        let (cx, cy) = (slots[1][0] + 13.0, slots[1][1] + 13.0);
        assert_eq!(gamemode_slot_at(320.0, 240.0, 1.0, cx, cy), Some(1));
        assert_eq!(gamemode_slot_at(320.0, 240.0, 1.0, 0.0, 0.0), None);
        // Échelle 2 : la géométrie est doublée.
        let s2 = gamemode_slots(320.0, 240.0, 2.0);
        assert_eq!(s2[0], [202.0, 178.0, 52.0, 52.0]);
    }

    /// Nametags de mobs : un mob nommé vivant expose son nom, un mob mort ou
    /// sans nom n'apparaît pas, l'équipe (préfixe/couleur) s'applique.
    #[test]
    fn nametags_monde_des_mobs_nommes() {
        let mut app = test_app();
        app.player_name = "Player".to_string();
        let mut player = PlayerPhysics::new(cgmath::Point3::new(8.5, 64.0, 8.5));
        player.on_ground = true;
        app.player = Some(player);
        app.camera_mode = 0;
        let mut rng = 9u32;
        let mut mob = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Zombie,
            cgmath::Vector3::new(10.5, 64.0, 8.5),
            &mut rng,
        );
        app.mobs.push(mob);
        assert!(app.world_name_tags().is_empty(), "mob sans nom : aucun tag");
        app.mobs[0].custom_name = Some("Garde".to_string());
        let tags = app.world_name_tags();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].name, "Garde");
        assert!(tags[0].position[1] > 64.0, "ancrage au-dessus de la tête");
        // Mort : pas de nametag.
        app.mobs[0].health = 0.0;
        app.mobs[0].death_time = 20;
        assert!(app.world_name_tags().is_empty());
    }

    /// Nametags monde : équipe (préfixe/suffixe/couleur), `below_name`,
    /// `nameTagVisibility` et `seeFriendlyInvisibles` sur le joueur et les
    /// stands d'armure nommés.
    #[test]
    fn nametags_monde_equipe_below_name_et_visibilites() {
        use crate::world::scoreboard::{
            DisplaySlot, ScoreboardCriterion, Team, Visibility,
        };
        let mut app = test_app();
        app.player_name = "Player".to_string();
        let mut player = PlayerPhysics::new(cgmath::Point3::new(8.5, 64.0, 8.5));
        player.on_ground = true;
        app.player = Some(player);
        app.camera_mode = 1; // 3ᵉ personne

        // Sans équipe, sans objectif : un seul nametag « Player ».
        let tags = app.world_name_tags();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].name, "Player");
        assert!(tags[0].below_name.is_none());

        // 1ʳᵉ personne : le joueur local est la caméra → pas de nametag.
        app.camera_mode = 0;
        assert!(app.world_name_tags().is_empty());
        app.camera_mode = 1;

        {
            let mut world = app.world.lock().unwrap();
            world
                .scoreboard
                .add_objective("kills", ScoreboardCriterion::Dummy, "Kills");
            world.scoreboard.set_score("kills", "Player", 7);
            world
                .scoreboard
                .set_display(DisplaySlot::BelowName, "kills".to_string());
            world.scoreboard.add_team(Team {
                name: "bleu".to_string(),
                display_name: "Bleu".to_string(),
                prefix: "[B] ".to_string(),
                suffix: "!".to_string(),
                color: "red".to_string(),
                members: vec!["Player".to_string()],
                ..Default::default()
            });
        }
        let tags = app.world_name_tags();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].name, "[B] Player!");
        assert_eq!(tags[0].color, menu::team_text_color("red"));
        assert_eq!(
            tags[0].below_name.as_ref().unwrap().text,
            "7 Kills"
        );

        // `nameTagVisibility` : NEVER supprime, HIDE_FOR_OWN_TEAM masque au
        // joueur de la même équipe.
        {
            let mut world = app.world.lock().unwrap();
            world
                .scoreboard
                .team_mut("bleu")
                .unwrap()
                .nametag_visibility = Visibility::Never;
        }
        assert!(app.world_name_tags().is_empty());
        {
            let mut world = app.world.lock().unwrap();
            world
                .scoreboard
                .team_mut("bleu")
                .unwrap()
                .nametag_visibility = Visibility::HideForOwnTeam;
        }
        assert!(app.world_name_tags().is_empty());
        {
            let mut world = app.world.lock().unwrap();
            world
                .scoreboard
                .team_mut("bleu")
                .unwrap()
                .nametag_visibility = Visibility::Always;
        }
        assert_eq!(app.world_name_tags().len(), 1);

        // Stand d'armure nommé, membre de la même équipe, invisible : visible
        // tant que `seeFriendlyInvisibles` est actif.
        let uuid = [0x1111_2222, 0x3333_4444, 0x5555_6666, 0x7777_8888];
        let stand_name = crate::world::java_stats::java_uuid_string(uuid);
        let mut stand = crate::entity::armor_stand::ArmorStand::new(
            cgmath::Vector3::new(10.0, 64.0, 8.5),
            0.0,
            Some(uuid),
        );
        stand.custom_name = Some("Bob".to_string());
        stand.invisible = true;
        app.worlds.armor_stands.push(stand);
        {
            let mut world = app.world.lock().unwrap();
            world.scoreboard.add_player_to_team(&stand_name, "bleu");
        }
        let tags = app.world_name_tags();
        let bob = tags
            .iter()
            .find(|tag| tag.name.contains("Bob"))
            .expect("nametag du stand invisible allié");
        assert_eq!(bob.name, "[B] Bob!");
        // `seeFriendlyInvisibles = false` : l'allié invisible disparaît.
        {
            let mut world = app.world.lock().unwrap();
            world
                .scoreboard
                .team_mut("bleu")
                .unwrap()
                .see_friendly_invisibles = false;
        }
        assert!(app
            .world_name_tags()
            .iter()
            .all(|tag| !tag.name.contains("Bob")));
    }
}

// `GameModeSwitcherScreen` (F3+F4), porté de
// `net.minecraft.client.gui.screens.debug.GameModeSwitcherScreen`.
//
// Première position souris à l'ouverture (`setFirstMousePos`) : le survol ne
// change pas tant que la souris n'a pas bougé.
thread_local! {
    static GM_FIRST_MOUSE: std::cell::Cell<Option<(f32, f32)>> =
        const { std::cell::Cell::new(None) };
}

/// Réarme `setFirstMousePos = false` (F4, ouverture du sélecteur).
pub(crate) fn reset_gamemode_first_mouse() {
    GM_FIRST_MOUSE.with(|c| c.set(None));
}

/// Rectangles (pixels physiques) des quatre slots 26×26 :
/// `x = width/2 − 119/2 + i*31`, `y = height/2 − 31`.
pub(crate) fn gamemode_slots(gw: f32, gh: f32, scale: f32) -> [[f32; 4]; 4] {
    let mut slots = [[0.0f32; 4]; 4];
    let y = (gh / 2.0 - 31.0) * scale;
    for (i, slot) in slots.iter_mut().enumerate() {
        let x = (gw / 2.0 - 59.0 + i as f32 * 31.0) * scale;
        *slot = [x, y, 26.0 * scale, 26.0 * scale];
    }
    slots
}

/// Slot sous la souris (`GameModeSlot.isHoveredOrFocused`), s'il existe.
pub(crate) fn gamemode_slot_at(
    gw: f32,
    gh: f32,
    scale: f32,
    mx: f32,
    my: f32,
) -> Option<usize> {
    gamemode_slots(gw, gh, scale)
        .iter()
        .position(|r| menu::hit(*r, mx, my))
}

/// Met à jour `currentlyHovered` quand la souris a bougé
/// (`GameModeSwitcherScreen.render`).
fn update_gamemode_hover(
    hovered: &mut usize,
    mx: f32,
    my: f32,
    scale: f32,
    gw: f32,
    gh: f32,
) {
    GM_FIRST_MOUSE.with(|cell| match cell.get() {
        None => cell.set(Some((mx, my))),
        Some((fx, fy)) => {
            if fx != mx || fy != my {
                if let Some(i) = gamemode_slot_at(gw, gh, scale, mx, my) {
                    *hovered = i;
                }
            }
        }
    });
}

fn draw_gamemode_switcher(
    gui: &mut crate::render::gui::GuiRenderer,
    scale: f32,
    hovered: usize,
) {
    use crate::inventory::ItemStack;
    let (sw, sh) = gui.screen;
    let (gw, gh) = (sw / scale, sh / scale);
    let tex = "minecraft_textures_gui_container_gamemode_switcher";
    // Panneau 125×75 à `(width/2 − 62, height/2 − 31 − 27)`.
    let panel = [
        (gw / 2.0 - 62.0) * scale,
        (gh / 2.0 - 58.0) * scale,
        125.0 * scale,
        75.0 * scale,
    ];
    gui.draw_region(tex, panel, [0.0, 0.0, 125.0, 75.0], crate::ui::WHITE);

    let grass = ItemStack {
        id: crate::world::chunk::BLOCK_GRASS_BLOCK,
        count: 1,
        item: false,
        ..Default::default()
    };
    let item = |name: &str| ItemStack {
        id: crate::minecraft_data::item_id_by_name(name).unwrap_or(0) as u16,
        count: 1,
        item: true,
        ..Default::default()
    };
    // Ordre `GameModeIcon.VALUES` : Creative, Survival, Adventure, Spectator.
    let stacks = [grass, item("iron_sword"), item("map"), item("ender_eye")];
    let modes = [
        crate::gamerules::GameMode::Creative,
        crate::gamerules::GameMode::Survival,
        crate::gamerules::GameMode::Adventure,
        crate::gamerules::GameMode::Spectator,
    ];
    let hovered = hovered.min(3);
    for (i, slot) in gamemode_slots(gw, gh, scale).iter().enumerate() {
        gui.draw_region(tex, *slot, [0.0, 75.0, 26.0, 26.0], crate::ui::WHITE);
        crate::ui::container::draw_stack(
            gui,
            scale,
            [
                slot[0] + 5.0 * scale,
                slot[1] + 5.0 * scale,
                16.0 * scale,
                16.0 * scale,
            ],
            stacks[i],
        );
        if i == hovered {
            gui.draw_region(tex, *slot, [26.0, 75.0, 26.0, 26.0], crate::ui::WHITE);
        }
    }
    let name = modes[hovered].display();
    let w = gui.text_width(&name, scale);
    gui.draw_text_no_shadow(
        &name,
        (gw / 2.0) * scale - w / 2.0,
        (gh / 2.0 - 51.0) * scale,
        scale,
        crate::ui::WHITE,
    );
    let f4 = crate::ui::lang_or("debug.gamemodes.press_f4", "F4");
    let text = crate::ui::lang_or(
        "debug.gamemodes.select_next",
        "Press %s to select next game mode",
    )
    .replace("%s", &f4)
    .replace("%1$s", &f4);
    let w = gui.text_width(&text, scale);
    gui.draw_text_no_shadow(
        &text,
        (gw / 2.0) * scale - w / 2.0,
        (gh / 2.0 + 5.0) * scale,
        scale,
        crate::ui::WHITE,
    );
}
