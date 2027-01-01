// app/mod.rs (impl App decoupee par theme)
mod click;
mod click_misc;
mod click_multiplayer;
mod click_options;
mod click_title;
mod click_worlds;
mod containers;
mod events;
mod frame;
mod gameplay;
mod gui;
mod java_import;
mod keyboard;
mod mobs;
mod session;
mod settings;
#[cfg(test)]
mod shulker_ender_tests;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cgmath::Point3;

use crate::input::InputState;
use crate::inventory::Inventory;
use crate::load_splash;
use crate::world::world::World;
use crate::{
    audio, chatscreen, confirm_link, credits, gamerules, options, sharetolan, social, App,
    ConfirmAction,
    GameState, WorldsUi,
};

// Ré-export de la résolution item → bloc des drops (`/give`, `/summon item`) :
// `gameplay` est privé, mais `commands` (module frère) a besoin de cette règle.
pub(crate) use gameplay::item_render_block;
// Même principe pour la résolution `<mob>_spawn_egg` → `MobKind` utilisée par
// le comportement des œufs de spawn du distributeur.
pub(crate) use gameplay::spawn_egg_kind;

/// Équipe un pillard de la bannière funeste (`Raid.setLeader`), pour
/// `/raid spawnleader` (`RaidCommand.spawnLeader`).
pub(crate) fn equip_ominous_banner_on_mob(mob: &mut crate::entity::mob::Mob) {
    mobs::equip_ominous_banner(mob);
}

impl App {
    /// Construit l'etat initial de l'application.
    pub fn new() -> Self {
        Self {
            window: None,
            renderer: None,
            world: Arc::new(Mutex::new(World::new())),
            mesher: None,
            decorator: None,
            player: None,
            mvp_matrix: [[0.0; 4]; 4],
            proj_matrix: [[0.0; 4]; 4],
            hand_proj_matrix: [[0.0; 4]; 4],
            hand_main_height: 1.0,
            hand_o_main_height: 1.0,
            hand_main_item: None,
            vignette_brightness: 1.0,
            tool_highlight_timer: 0,
            tool_highlight: crate::inventory::ItemStack::EMPTY,
            tool_highlight_name: String::new(),
            tool_highlight_color: [1.0, 1.0, 1.0, 1.0],
            frame_count: 0,
            last_fps_time: Instant::now(),
            input_state: InputState::new(),
            prev_input_state: InputState::new(),
            mouse_grabbed: false,
            inventory: Inventory::new(),
            creative_hotbars: Box::new(
                crate::container::creative_hotbars::HotbarManager::new(),
            ),
            last_rebuild_time: Instant::now(),
            targeted_block: None,
            targeted_face: None,
            fov: 1.0,
            prev_fov: 1.0,
            death_time: 0,
            game_state: GameState::MainMenu,
            prev_game_state: None,
            menu_selected: 0,
            settings_selected: 0,
            render_distance: 3,
            menu_cam_angle: 0.0,
            last_frame_time: Instant::now(),
            next_redraw_at: None,
            perf_frames: std::collections::VecDeque::new(),
            perf_update_ms: 0.0,
            perf_tick_max_ms: 0.0,
            debug_profiler: None,
            pie_profiler: crate::render::profiler::ActiveProfiler::new(),
            pie_profiler_enabled: false,
            pie_results: None,
            pie_path: "root".to_string(),
            command_function_call: None,
            command_function_depth: None,
            function_return_abort: None,
            pending_advancement_functions: Vec::new(),
            tick_accumulator: 0.0,
            player_walk: Default::default(),
            player_elytra_rot: [0.0; 3],
            frame_scratch_positions: Vec::new(),
            frame_scratch_lights: Vec::new(),
            frame_scratch_block_rows: Vec::new(),
            player_water_vision_time: 0,
            mesh_requests: std::collections::HashSet::new(),
            debug_open: false,
            f3_held: false,
            debug_key_handled: false,
            alt_held: false,
            drop_key_held: false,
            gm_switcher_open: false,
            gm_hovered: 0,
            camera_mode: 0,
            spectate_target: None,
            chat_open: false,
            chat_input: String::new(),
            chat_messages: chatscreen::ChatLog::default(),
            chat_history: Vec::new(),
            chat_history_pos: 0,
            chat_history_buffer: String::new(),
            tab_open: false,
            player_name: "Player".to_string(),
            spectator_menu: Default::default(),
            splash: load_splash(),
            opts: options::OptionsState::default(),
            options_sub: options::SubScreen::Sound,
            options_scroll: 0.0,
            world_search: String::new(),
            world_search_focused: false,
            last_fullscreen: false,
            world_saves: Vec::new(),
            world_selected: None,
            world_entries: Vec::new(),
            worlds: WorldsUi::default(),
            create_name: "New World".to_string(),
            create_seed: String::new(),
            create_gamemode: 0,
            create_focus: 1,
            create_tab: 0,
            create_difficulty: 2,
            create_allow_cheats: false,
            create_structures: true,
            create_bonus: false,
            modified_blocks: std::collections::HashMap::new(),
            world_dir: None,
            no_save: false,
            autosave_ticks: 0,
            autosave_indicator: crate::ui::hud::AutosaveIndicator::new(),
            servers: Vec::new(),
            server_selected: None,
            server_entries: Vec::new(),
            edit_name: String::new(),
            edit_ip: String::new(),
            edit_pack: 1,
            edit_focus: 1,
            edit_index: None,
            direct_ip: String::new(),
            game_rules: gamerules::GameRules::default(),
            rules_scroll: 0.0,
            rules_focus: None,
            rules_edit: String::new(),
            confirm_title: String::new(),
            confirm_lines: Vec::new(),
            confirm_yes: String::new(),
            confirm_no: String::new(),
            confirm_action: ConfirmAction::None,
            confirm_prev: None,
            confirm_link_url: None,
            confirm_link_trusted: false,
            keybinds_scroll: 0.0,
            keybinds_selected: None,
            keybinds_prev: GameState::OptionsSub,
            language_selected: 0,
            language_scroll: 0.0,
            language_prev: GameState::Settings,
            packs_return: GameState::CreateWorld,
            packs_available: Vec::new(),
            packs_selected: Vec::new(),
            packs_title: "Select Data Packs".to_string(),
            credits_lines: credits::load_credits(),
            credits_scroll: 0.0,
            credits_prev: GameState::Settings,
            telemetry_level: 1,
            telemetry_prev: GameState::Settings,
            experiments_packs: Vec::new(),
            experiments_prev: GameState::CreateWorld,
            lan_state: sharetolan::ShareToLanState::new(0, false),
            chat_unread: false,
            portal_state: crate::world::block::portal::PortalTravelState::new(),
            chat_scroll: 0,
            stats_scroll: 0.0,
            stats_tab: 0,
            stat_blocks_mined: 0,
            stat_items_picked: 0,
            onboarding_done: std::path::Path::new("./onboarding_done").exists(),
            dragging_slider: None,
            popup_title: String::new(),
            popup_lines: Vec::new(),
            popup_b1: String::new(),
            popup_b2: String::new(),
            popup_prev: GameState::OptionsSub,
            adv_tab: 0,
            adv_empty: true,
            adv_prev: GameState::Paused,
            social_prev: GameState::Paused,
            social_tab: social::TAB_ALL,
            social_scroll: 0.0,
            social_search: String::new(),
            social_search_focused: false,
            social_selected: None,
            social_players: Vec::new(),
            social_manager: social::PlayerSocialManager::default(),
            spawn_pos: Point3::new(8.0, 100.0, 8.0),
            needs_rebuild: false,
            // En tests, cpal/ALSA+PipeWire peut bloquer dans `snd_pcm_prepare`
            // (pas de serveur audio ou device occupé) : pas de sortie audio.
            audio: if cfg!(test) || std::env::var("MC_NO_AUDIO").is_ok() {
                None
            } else {
                audio::AudioEngine::new()
            },
            mining_target: None,
            mining_progress: 0.0,
            destroy_cooldown: 0.0,
            game_mode: gamerules::GameMode::Survival, // survie par défaut
            fly_toggle_window: 0,
            prev_jump: false,
            mob_spawning_purged: false,
            right_click_delay: 0,
            rng: 0x1234_5678,
            container: None,
            items: Vec::new(),
            mobs: Vec::new(),
            mob_spawn_cooldown: crate::entity::spawn::SPAWN_INTERVAL_TICKS,
            world_time: 0,
            weather: 0,
            weather_time: -1,
            weather_levels: crate::render::weather::WeatherLevels::new(),
            level_render_ticks: 0,
            rain_sound: crate::audio::RainSoundState::new(),
            world_border: crate::world::world_border::WorldBorder::new(),
            sleep: crate::entity::sleep::SleepState::new(),
            sleep_last_hurt: 0,
            player_health: crate::entity::health::PlayerHealth::new(),
            player_attributes: crate::entity::attributes::AttributeMap::new(),
            scoreboard_criteria: crate::world::scoreboard::ScoreboardCriteriaTracker::new(),
            java_player_source: None,
            java_block_entity_raw: std::collections::HashMap::new(),
            java_entity_raw: std::collections::HashMap::new(),
            ender_chests: crate::world::block_entity::ender_chest::EnderChestRegistry::new(),
            dead: false,
            death_ticks: 0,
            death_cause: None,
            pending_mob_damage_source: None,
            title_display: crate::ui::hud::TitleDisplay::default(),
        }
    }

    /// Change le mode de jeu (**application immédiate**, `ServerPlayer.setGameMode`) :
    ///
    ///   - **vol coupé** en quittant le créatif/spectateur (`abilities.flying`)
    ///     et **activé** en entrant en spectateur (vol permanent) ;
    ///   - **inventaire conservé** : aucun mode ne droppe les items ;
    ///   - en spectateur, la cible/minage en cours est abandonnée et plus
    ///     aucune interaction n'est possible (`can_interact`).
    ///
    /// (`start_world` branche `save.game_mode` sur ce champ via
    /// `GameMode::from_index`.)
    /// `Minecraft.showOnlyReducedInfo()` : `player.isReducedDebugInfo() ||
    /// options.reducedDebugInfo().get()`. En solo le drapeau du joueur est
    /// initialisé depuis la gamerule `reducedDebugInfo` à la connexion puis
    /// mis à jour quand la règle change (`GameRules.RULE_REDUCEDDEBUGINFO`),
    /// il est donc équivalent ici à la valeur courante de la règle.
    pub fn show_only_reduced_info(&self) -> bool {
        self.game_rules.get("reducedDebugInfo") != 0
            || self.opts.index(options::Opt::ReducedDebugInfo) == 1
    }

    pub fn set_game_mode(&mut self, mode: gamerules::GameMode) {
        // Quitter le mode spectateur détache la caméra (`ServerPlayer.setCamera`
        // n'est conservé que tant que `gameMode == SPECTATOR`).
        if mode != gamerules::GameMode::Spectator {
            self.spectate_target = None;
        }
        self.game_mode = mode;
        if let Some(player) = &mut self.player {
            if mode.can_fly() {
                // Spectateur : vol permanent ; créatif : vol disponible mais
                // désactivé jusqu'au double-tap (Vanilla `mayfly`).
                player.flying = mode == gamerules::GameMode::Spectator;
            } else {
                player.flying = false;
            }
        }
        // Plus d'interaction : on relâche la cible et la progression de minage.
        if !mode.can_interact() {
            self.targeted_block = None;
            self.targeted_face = None;
            self.mining_target = None;
            self.mining_progress = 0.0;
            self.destroy_cooldown = 0.0;
        }
        self.fly_toggle_window = 0;
    }

    /// Respawn après l'écran de mort (`ServerPlayer.respawn`) : retour à une
    /// colonne dégagée près du spawn, vélocité nulle, **vie remise à plein**
    /// (`PlayerHealth.reset`).
    pub fn respawn_player(&mut self) {
        self.dead = false;
        self.death_ticks = 0;
        self.death_time = 0;
        self.death_cause = None;
        self.pending_mob_damage_source = None;
        self.player_health.reset();
        self.scoreboard_criteria.reset();
        let spawn = self.spawn_pos;
        let x = spawn.x.floor();
        let z = spawn.z.floor();
        let y = self
            .world
            .lock()
            .map(|w| {
                let sx = spawn.x.floor() as i32;
                let sy = spawn.y.floor() as i32;
                let sz = spawn.z.floor() as i32;
                // Point de spawn explicite (lit, ancre, `/setworldspawn`)
                // s'il est dans un espace libre ; sinon hauteur du terrain.
                let free = crate::world::block::is_air_state(w.get_state_world(sx, sy, sz))
                    && crate::world::block::is_air_state(w.get_state_world(sx, sy + 1, sz));
                if free {
                    spawn.y
                } else {
                    w.get_height(spawn.x, spawn.z) as f32 + 1.0
                }
            })
            .unwrap_or(spawn.y);
        self.player_elytra_rot = [0.0; 3];
        if let Some(player) = &mut self.player {
            let pos = Point3::new(x + 0.5, y, z + 0.5);
            player.position = pos;
            player.prev_position = pos;
            player.prev_yaw = player.camera.yaw;
            player.prev_pitch = player.camera.pitch;
            player.velocity = cgmath::Vector3::new(0.0, 0.0, 0.0);
            player.on_ground = false;
            // Nouvelle entité côté client : bobbing/dégâts remis à zéro.
            player.walk_dist = 0.0;
            player.prev_walk_dist = 0.0;
            player.bob = 0.0;
            player.prev_bob = 0.0;
            player.hurt_time = 0;
            player.last_hurt_event = self.player_health.hurt_events;
        }
    }

    /// Avance l'horloge du monde d'un tick (`doDaylightCycle`) et l'échéance
    /// météo (`doWeatherCycle`) — appelé à chaque pas de la boucle à tick fixe
    /// (`app/frame.rs`). `/time` et `/weather` restent les seuls setters.
    pub fn tick_world_clock(&mut self) {
        // `ServerLevel.tick` → `getWorldBorder().tick()` : l'interpolation de
        // taille arrivée à échéance devient statique (même horloge murale que
        // `Util.getMillis`).
        self.world_border
            .tick(crate::world::world_border::now_ms());
        if self.game_rules.get("doDaylightCycle") != 0 {
            self.world_time += 1;
        }
        if self.game_rules.get("doWeatherCycle") != 0 && self.weather_time > 0 {
            self.weather_time -= 1;
            if self.weather_time == 0 {
                // Fin de la météo (`ServerLevel.advanceWeatherCycle`) : retour
                // au temps clair, durée réarmée « par défaut » (-1).
                self.weather = 0;
                self.weather_time = -1;
            }
        }
        // `LevelRenderer.tick` : `++this.ticks` à chaque tick de jeu (graine de
        // `tickRain`, indépendante de `world_time` et de `doDaylightCycle`).
        self.level_render_ticks = self.level_render_ticks.wrapping_add(1);
        // `ServerLevel.advanceWeatherCycle` : `oRainLevel/rainLevel` et
        // `oThunderLevel/thunderLevel` varient de ±0.01 par tick.
        self.weather_levels
            .tick(self.weather >= 1, self.weather == 2);
    }

    /// Intervalle d'autosave Vanilla (`MinecraftServer.AUTOSAVE_INTERVAL`) :
    /// 6000 ticks serveur, soit 5 minutes à 20 Hz.
    pub const AUTOSAVE_INTERVAL_TICKS: u64 = 6000;

    /// Tick de sauvegarde automatique (`MinecraftServer.tickServer` +
    /// `Gui.tickAutosaveIndicator`).
    ///
    /// Chaque tick incrémente le compteur serveur ; tous les 6000 ticks, si
    /// la sauvegarde automatique n'est pas coupée (`/save-off`,
    /// `ServerLevel.noSave`) et qu'un monde est ouvert, `save_world` est
    /// appelé (comme `saveEverything(true, false, false)` → `saveAllChunks`
    /// qui saute les niveaux en `noSave`). `save_world` étant synchrone, la
    /// sauvegarde s'achève dans ce même tick : l'état `saving` est maintenu
    /// le temps du tick d'indicateur pour que l'affichage (`Gui`) observe la
    /// sauvegarde comme avec le serveur intégré Java, puis relâché.
    pub fn tick_autosave(&mut self) {
        self.autosave_ticks = self.autosave_ticks.wrapping_add(1);
        let due = self.autosave_ticks % Self::AUTOSAVE_INTERVAL_TICKS == 0;
        if due && !self.no_save && self.world_dir.is_some() {
            self.autosave_indicator.set_saving(true);
            self.save_world();
            self.autosave_indicator.tick();
            self.autosave_indicator.set_saving(false);
        } else {
            self.autosave_indicator.tick();
        }
    }

    /// Ouvre l'écran de mort si les PV sont à 0 (dégâts des mobs, `/kill`) —
    /// effets partagés avec la commande : curseur libéré, cible/minage
    /// abandonnés, vélocité nulle. **Idempotent** : sans effet si déjà mort.
    pub fn check_player_death(&mut self) {
        if self.dead || !self.player_health.is_dead() {
            return;
        }
        self.dead = true;
        self.death_ticks = 0;
        // `LivingEntity.hurt` : `getDeathSound()` (`entity.player.death`) joué
        // une fois quand le joueur meurt (les coups mortels ne jouent pas
        // `playHurtSound`).
        if let Some(a) = &mut self.audio {
            if let Some(player) = self.player.as_ref() {
                a.play_at(
                    crate::audio::SoundEvent::PlayerDeath,
                    [
                        player.position.x,
                        player.position.y + 1.0,
                        player.position.z,
                    ],
                );
            }
        }
        // `Player.die` (l.593) : `setLastDeathLocation(GlobalPos.of(dimension,
        // blockPosition()))` — cible de la boussole de récupération. La
        // position est convertie en bloc moteur (y déjà moteur).
        if let Some(player) = self.player.as_ref() {
            let pos = [
                player.position.x.floor() as i32,
                player.position.y.floor() as i32,
                player.position.z.floor() as i32,
            ];
            let dimension = self
                .world
                .lock()
                .ok()
                .map(|w| w.dimension_key.as_str().to_string());
            if let Some(dimension) = dimension {
                self.worlds.last_death_location = Some((dimension, pos));
            }
        }
        // `ServerPlayer.die` : `forAllObjectives(DEATH_COUNT, ..., increment)`.
        if let Ok(mut world) = self.world.lock() {
            world.scoreboard.on_player_death(&self.player_name);
        }
        // `ServerPlayer.die` → `tellNeutralMobsThatIDied()` : sous
        // `GameRules.RULE_FORGIVE_DEAD_PLAYERS`, les mobs `NeutralMob`
        // oublient leur colère envers le joueur mort.
        if self.game_rules.get("forgiveDeadPlayers") != 0 {
            for mob in self.mobs.iter_mut() {
                mob.on_player_died();
            }
        }
        // `entity_killed_player` (Vanilla `ServerPlayer.die` →
        // `CriteriaTriggers.ENTITY_KILLED_PLAYER`) : la garde ci-dessus rend
        // l'appel unique par mort (pas de doublon de critère).
        self.advancement_player_died();
        // `ServerPlayer.die` émet `GameEvent.ENTITY_DIE` (joueur = LivingEntity) :
        // un catalyseur sculk à moins de 8 blocs consomme l'XP de mort
        // (`Player.getExperienceReward` : `level * 7` plafonné à 100, 0 si
        // `keepInventory` ou spectateur) et fait bloomer son bloc.
        let keep_inventory = self.game_rules.get("keepInventory") != 0;
        let spectator = self.game_mode == gamerules::GameMode::Spectator;
        let reward = if !keep_inventory && !spectator {
            (self.worlds.experience.level * 7).clamp(0, 100)
        } else {
            0
        };
        let mut xp_consumed = false;
        if let Some(player_pos) = self.player.as_ref().map(|p| p.position) {
            if let Ok(mut world) = self.world.lock() {
                let entity = crate::world::game_event::GameEventEntity::living(
                    Some("player"),
                    true,
                    true,
                    reward,
                );
                let outcome = crate::world::game_event::emit_detailed(
                    &mut world,
                    crate::world::game_event::GameEvent::EntityDie,
                    [player_pos.x as f64, player_pos.y as f64, player_pos.z as f64],
                    crate::world::game_event::GameEventContext::default()
                        .with_entity(entity),
                );
                xp_consumed = outcome.experience_consumed;
            }
        }
        // `ServerPlayer.die` → `LivingEntity.dropAllDeathLoot` :
        // `Player.dropEquipment` détruit d'abord les objets maudits
        // (`Vanishing Curse`), puis `Inventory.dropAll` lâche chaque pile
        // aléatoirement (`Player.drop(stack, true, false)`), et
        // `dropExperience` (via `Player.getExperienceReward`) disperse en
        // orbes `min(level × 7, 100)` XP — sauf si un catalyseur sculk les a
        // consommés. Avec `keepInventory` ou en spectateur, l'inventaire et
        // l'XP sont conservés (`ServerPlayer.restoreFrom`).
        if !keep_inventory && !spectator {
            let slots = self.inventory.slots.len();
            for slot in 0..slots {
                let stack = self.inventory.slots[slot];
                if stack.is_empty() {
                    continue;
                }
                let meta = self.inventory.take_meta(slot);
                self.inventory.slots[slot] = crate::inventory::ItemStack::EMPTY;
                let vanishing = meta
                    .as_ref()
                    .is_some_and(|m| m.level("vanishing_curse") > 0);
                if vanishing {
                    // `destroyVanishingCursedItems` : la pile est retirée sans
                    // être lâchée.
                    continue;
                }
                self.drop_item_stack_on_death(stack, meta);
            }
            self.inventory.hotbar_selected = 0;
            if reward > 0 && !xp_consumed {
                if let Some(pos) = self.player.as_ref().map(|p| p.position) {
                    let mut rng = self.rng;
                    let pos = cgmath::Vector3::new(pos.x, pos.y, pos.z);
                    let orbs = crate::entity::xp_orb::award(reward, pos, &mut rng);
                    self.rng = rng;
                    crate::entity::xp_orb::spawn_xp_orbs(orbs);
                }
            }
            self.worlds.experience = crate::entity::experience::Experience::default();
        }
        self.targeted_block = None;
        self.mining_target = None;
        self.mining_progress = 0.0;
        // Le DeathScreen est un écran : le curseur redevient visible (Vanilla).
        self.release_mouse();
        if let Some(player) = self.player.as_mut() {
            player.velocity = cgmath::Vector3::new(0.0, 0.0, 0.0);
        }
        // `GameRules.RULE_DO_IMMEDIATE_RESPAWN` : `ServerPlayer.die` saute
        // l'écran de mort et réapparaît immédiatement (`respawn()`).
        if self.game_rules.get("doImmediateRespawn") != 0 {
            self.respawn_player();
        }
    }

    /// `ServerLevel.levelEvent(player, id, pos, data)` : l'événement n'est
    /// envoyé qu'aux joueurs à **64 blocs** ou moins. Le moteur n'a qu'un
    /// joueur local (pas de joueur → audible par défaut pour les tests).
    pub(crate) fn level_event_position_audible(&self, pos: [f64; 3]) -> bool {
        let Some(player) = self.player.as_ref() else {
            return true;
        };
        let dx = player.position.x as f64 - pos[0];
        let dy = player.position.y as f64 - pos[1];
        let dz = player.position.z as f64 - pos[2];
        dx * dx + dy * dy + dz * dz <= 64.0 * 64.0
    }

    /// `ServerLevel.globalLevelEvent(id, pos, data)` : avec
    /// `GameRules.RULE_GLOBAL_SOUND_EVENTS` (défaut vrai), l'événement est
    /// diffusé à tous les joueurs ; sinon il retombe sur `levelEvent`
    /// (rayon 64 blocs).
    pub(crate) fn global_level_event_position_audible(&self, pos: [f64; 3]) -> bool {
        self.game_rules.get("globalSoundEvents") != 0
            || self.level_event_position_audible(pos)
    }

    /// Joue le son d'un **événement de niveau** Vanilla
    /// (`LevelRenderer.globalLevelEvent` / `LevelRenderer.levelEvent`) :
    /// 1023 (apparition du Wither), 1028 (mort du dragon), 1038 (ouverture du
    /// portail de l'End), 1503 (œil dans un cadre), 3000 (apparition d'une
    /// passerelle de l'End), 3001 (rugissement du dragon à la renaissance).
    /// Retourne vrai si un son a été demandé au moteur audio.
    ///
    /// Écarts documentés : `globalLevelEvent` place le son à 2 blocs devant la
    /// caméra vers l'événement (quirk client) ; ici il est joué à la position
    /// de l'événement avec le volume Vanilla (même atténuation). Les hasards
    /// de pitch sont tirés du PRNG déterministe de l'app.
    pub(crate) fn play_level_event_sound(&mut self, id: i32, pos: [f64; 3]) -> bool {
        use crate::audio::SoundCategory;
        let audible = self.level_event_position_audible(pos);
        let global_audible = self.global_level_event_position_audible(pos);
        let (name, category, volume, pitch) = match id {
            1023 if global_audible => ("entity.wither.spawn", SoundCategory::Hostile, 1.0, 1.0),
            1028 if global_audible => ("entity.ender_dragon.death", SoundCategory::Hostile, 5.0, 1.0),
            1038 if global_audible => ("block.end_portal.spawn", SoundCategory::Hostile, 1.0, 1.0),
            1503 if audible => ("block.end_portal_frame.fill", SoundCategory::Blocks, 1.0, 1.0),
            3000 if audible => {
                let mut rng = self.rng;
                let r1 = crate::entity::rand01(&mut rng);
                let r2 = crate::entity::rand01(&mut rng);
                self.rng = rng;
                (
                    "block.end_gateway.spawn",
                    SoundCategory::Blocks,
                    10.0,
                    (1.0 + (r1 - r2) * 0.2) * 0.7,
                )
            }
            3001 if audible => {
                let mut rng = self.rng;
                let r = crate::entity::rand01(&mut rng);
                self.rng = rng;
                (
                    "entity.ender_dragon.growl",
                    SoundCategory::Hostile,
                    64.0,
                    0.8 + r * 0.3,
                )
            }
            _ => return false,
        };
        let Some(audio) = self.audio.as_mut() else {
            return false;
        };
        audio.play_named(
            name,
            category,
            [pos[0] as f32, pos[1] as f32, pos[2] as f32],
            volume,
            pitch,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `GameRules.RULE_FORGIVE_DEAD_PLAYERS` : à la mort du joueur, les mobs
    /// `NeutralMob` (ici loup et enderman) oublient leur colère ; la règle à
    /// false la conserve.
    #[test]
    fn forgive_dead_players_efface_la_colere_des_mobs_neutres() {
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        fn angry_mob(kind: MobKind, rng: &mut u32) -> Mob {
            let mut mob = Mob::new(
                kind,
                cgmath::Vector3::new(0.0, 64.0, 0.0),
                rng,
            );
            mob.ai.anger_ticks = 100;
            mob.ai.target = Some(crate::entity::ai::EntityId::PLAYER);
            mob.ai.last_hurt_by_mob = Some(crate::entity::ai::EntityId::PLAYER);
            mob
        }
        fn kill(app: &mut App) {
            app.player_health.health = 0.0;
            app.check_player_death();
            assert!(app.dead);
        }
        let mut rng = 7u32;
        // Règle active : colère effacée.
        let mut app = App::new();
        app.audio = None;
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            8.5, 70.0, 8.5,
        )));
        app.mobs = vec![
            angry_mob(MobKind::Wolf, &mut rng),
            angry_mob(MobKind::Enderman, &mut rng),
        ];
        kill(&mut app);
        for mob in &app.mobs {
            assert_eq!(mob.ai.anger_ticks, 0);
            assert_eq!(mob.ai.target, None);
            assert_eq!(mob.ai.last_hurt_by_mob, None);
        }
        // Règle désactivée : la colère persiste.
        let mut kept = App::new();
        kept.audio = None;
        kept.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            8.5, 70.0, 8.5,
        )));
        kept.game_rules.set("forgiveDeadPlayers", 0);
        kept.mobs = vec![angry_mob(MobKind::Wolf, &mut rng)];
        kill(&mut kept);
        assert_eq!(kept.mobs[0].ai.anger_ticks, 100);
        assert_eq!(
            kept.mobs[0].ai.target,
            Some(crate::entity::ai::EntityId::PLAYER)
        );
    }

    /// `globalSoundEvents` et le rayon de 64 blocs des événements de niveau.
    #[test]
    fn evenements_de_niveau_borne_64_et_global_sound_events() {
        let mut app = App::new();
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.5, 64.0, 0.5,
        )));
        assert!(app.level_event_position_audible([64.5, 64.0, 0.5]));
        assert!(!app.level_event_position_audible([65.5, 64.0, 0.5]));
        // globalSoundEvents = true (défaut) : les événements globaux portent loin.
        assert!(app.global_level_event_position_audible([10_000.5, 64.0, 0.5]));
        app.game_rules.set("globalSoundEvents", 0);
        assert!(!app.global_level_event_position_audible([65.5, 64.0, 0.5]));
        assert!(app.global_level_event_position_audible([10.5, 64.0, 0.5]));
        // Sans joueur (tests/chargement), l'événement reste traité.
        app.player = None;
        assert!(app.level_event_position_audible([10_000.5, 64.0, 0.5]));
    }

    /// `Minecraft.showOnlyReducedInfo` = gamerule `reducedDebugInfo` OU option
    /// client `reducedDebugInfo` ; `/gamerule reducedDebugInfo true` active la
    /// réduction (comme l'événement d'entité 22/23 envoyé par le callback Java).
    #[test]
    fn reduced_debug_info_gamerule_ou_option() {
        use crate::options::Opt;
        let mut app = App::new();
        assert!(!app.show_only_reduced_info());
        crate::command::run_command(&mut app, "/gamerule reducedDebugInfo true");
        assert!(app.show_only_reduced_info());
        crate::command::run_command(&mut app, "/gamerule reducedDebugInfo false");
        assert!(!app.show_only_reduced_info());
        app.opts.set_index(Opt::ReducedDebugInfo, 1);
        assert!(app.show_only_reduced_info());
        app.opts.set_index(Opt::ReducedDebugInfo, 0);
        assert!(!app.show_only_reduced_info());
    }

    /// `Player.getLuck()` = attribut `generic.luck` (base/modificateurs
    /// `/attribute`) + effets Luck/Unluck (`+1`/`−1` par niveau).
    #[test]
    fn player_luck_attribut_et_effets() {
        use crate::entity::effect::{ActiveEffect, LUCK_EFFECT, UNLUCK_EFFECT};
        let mut app = App::new();
        assert_eq!(app.player_luck(), 0.0);
        app.worlds.effects.add(ActiveEffect {
            id: LUCK_EFFECT.to_string(),
            amplifier: 1,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(app.player_luck(), 2.0, "Luck II = +2");
        app.worlds.effects.add(ActiveEffect {
            id: UNLUCK_EFFECT.to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(app.player_luck(), 1.0, "Luck II + Unluck I = +1");
        app.worlds.effects.clear();
        app.player_set_attribute_base(crate::entity::attributes::Attribute::Luck, 2.5);
        assert_eq!(app.player_luck(), 2.5, "base /attribute");
        assert_eq!(
            app.player_attribute_value(crate::entity::attributes::Attribute::Luck),
            Some(2.5)
        );
    }

    /// Les dégâts des mobs (appliqués via `PlayerHealth`) mènent à l'écran de
    /// mort idempotent, et le respawn remet la vie à plein (P5b).
    #[test]
    fn degats_mort_et_respawn_branches() {
        let mut app = App::new();
        for _ in 0..10 {
            assert!(app.player_health.apply_damage(2.0));
            for _ in 0..crate::entity::health::HURT_INVULNERABILITY_TICKS {
                app.player_health.tick();
            }
        }
        assert!(app.player_health.is_dead());
        app.check_player_death();
        assert!(app.dead, "écran de mort ouvert à 0 PV");
        assert_eq!(app.death_ticks, 0);
        // `entity_killed_player` : le critère est validé et recopié dans la
        // liste Java (écran + export suivent immédiatement).
        assert!(
            app.advancement_done("adventure/root"),
            "mort du joueur → advancement racine aventure"
        );
        let java_done = app
            .worlds
            .java_advancements
            .iter()
            .find(|entry| entry.id == "minecraft:adventure/root")
            .expect("advancement écrit dans la liste Java");
        assert!(java_done.done);
        assert!(java_done.criteria.contains_key("killed_by_something"));
        // Idempotent : un second appel ne relance pas le minuteur de l'écran.
        app.death_ticks = 5;
        app.check_player_death();
        assert_eq!(app.death_ticks, 5);
        assert_eq!(
            app.worlds
                .java_advancements
                .iter()
                .filter(|entry| entry.id == "minecraft:adventure/root")
                .count(),
            1,
            "pas de doublon de déclencheur"
        );
        // Respawn : plus de mort en attente, PV pleins.
        app.respawn_player();
        assert!(!app.dead);
        assert_eq!(
            app.player_health.health,
            crate::entity::health::PLAYER_MAX_HEALTH,
            "vie remise à plein"
        );
    }

    /// `ServerPlayer.die` : sans `keepInventory`, l'inventaire est lâché au
    /// sol (`Player.drop(stack, true, false)` aléatoire), les objets portant
    /// `vanishing_curse` sont détruits, l'XP devient `min(level × 7, 100)`
    /// orbes puis est remise à zéro ; avec `keepInventory`, tout est conservé.
    #[test]
    fn mort_joueur_lache_inventaire_detruit_vanishing_et_rend_xp() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item = |name: &str, count: u8| {
            crate::inventory::ItemStack::new_item(
                crate::minecraft_data::item_id_u16(name).expect("item Vanilla"),
                count,
            )
        };
        let kill = |app: &mut App| {
            for _ in 0..12 {
                if app.player_health.is_dead() {
                    break;
                }
                app.player_health.apply_damage(2.0);
                for _ in 0..crate::entity::health::HURT_INVULNERABILITY_TICKS {
                    app.player_health.tick();
                }
            }
            assert!(app.player_health.is_dead());
            app.check_player_death();
        };

        crate::entity::xp_orb::clear_xp_orbs();
        let mut app = App::new();
        app.audio = None;
        app.player = Some(crate::physics::PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        app.inventory.slots[0] = item("diamond", 3);
        app.inventory.slots[40] = item("shield", 1);
        let mut cursed = crate::minecraft_data::ItemMeta::new();
        assert!(cursed.add("vanishing_curse", 1));
        assert!(cursed.add("protection", 4));
        app.inventory.slots[36] = item("diamond_boots", 1);
        app.inventory.set_meta(36, Some(cursed.clone()));
        app.inventory.slots[10] = item("stone", 64);
        app.worlds.experience.set_from_java(7, 0.25, 100);

        kill(&mut app);
        assert!(
            app.inventory.slots.iter().all(|s| s.is_empty()),
            "inventaire vidé après la chute"
        );
        assert_eq!(app.inventory.hotbar_selected, 0);
        assert_eq!(app.items.len(), 3, "3 piles lâchées, bottes maudites détruites");
        assert!(
            !app.items.iter().any(|e| e.count == 1
                && e.item_id == crate::minecraft_data::item_id_u16("diamond_boots").unwrap()),
            "Vanishing Curse : la pièce maudite n'est pas lâchée"
        );
        assert_eq!(app.items.iter().map(|e| e.count).sum::<u32>(), 3 + 1 + 64);
        assert!(
            app.items.iter().all(|e| e.pickup_delay == 40),
            "pickupDelay 40 ticks"
        );
        // `getExperienceReward` : 7 × 7 = 49 XP en orbes, niveau remis à 0.
        let orbs_total: i32 = crate::entity::xp_orb::with_xp_orbs(|orbs| {
            orbs.iter().map(|o| o.value).sum()
        });
        assert_eq!(orbs_total, 49);
        assert_eq!(app.worlds.experience, Default::default());
        crate::entity::xp_orb::clear_xp_orbs();

        // `keepInventory` : inventaire et XP conservés, aucun drop.
        let mut kept = App::new();
        kept.audio = None;
        kept.player = Some(crate::physics::PlayerPhysics::new(Point3::new(8.5, 70.0, 8.5)));
        kept.game_rules.set("keepInventory", 1);
        kept.inventory.slots[0] = item("diamond", 3);
        kept.inventory.set_meta(36, Some(cursed));
        kept.inventory.slots[36] = item("diamond_boots", 1);
        kept.worlds.experience.set_from_java(7, 0.25, 100);
        kill(&mut kept);
        assert_eq!(kept.inventory.slots[0].count, 3, "pile conservée");
        assert_eq!(kept.inventory.slots[36].count, 1, "armure conservée");
        assert!(kept.items.is_empty(), "aucun lâcher avec keepInventory");
        assert_eq!(kept.worlds.experience.level, 7, "XP conservée");
        assert_eq!(crate::entity::xp_orb::xp_orb_count(), 0);
    }

    /// Horloge du monde (`doDaylightCycle`) et expiration de la météo
    /// (`doWeatherCycle`) : avancées au tick fixe, gelées par les règles.
    #[test]
    fn horloge_du_monde_et_fin_de_meteo() {
        let mut app = App::new();
        let t0 = app.world_time;
        app.tick_world_clock();
        assert_eq!(app.world_time, t0 + 1, "l'heure avance d'un tick");

        app.weather = 1;
        app.weather_time = 2;
        app.tick_world_clock();
        assert_eq!(app.weather_time, 1, "météo décrémentée");
        app.tick_world_clock();
        assert_eq!(app.weather, 0, "retour au temps clair");
        assert_eq!(app.weather_time, -1, "durée réarmée");

        app.game_rules.set("doDaylightCycle", 0);
        let t1 = app.world_time;
        app.tick_world_clock();
        assert_eq!(app.world_time, t1, "règle éteinte : horloge gelée");
    }

    /// `ServerLevel.advanceWeatherCycle` (±0.01/tick) et `LevelRenderer.ticks`
    /// (graine de `tickRain`, indépendante de `world_time`).
    #[test]
    fn niveaux_de_pluie_et_ticks_de_rendu() {
        let mut app = App::new();
        assert_eq!(app.weather_levels.rain_level(), 0.0);
        assert_eq!(app.level_render_ticks, 0);
        app.game_rules.set("doDaylightCycle", 0);
        app.weather = 1;
        app.weather_time = -1;
        for _ in 0..100 {
            app.tick_world_clock();
        }
        assert!((app.weather_levels.rain_level() - 1.0).abs() < 1e-4);
        assert_eq!(app.level_render_ticks, 100);
        assert_eq!(app.world_time, 0, "horloge du jour gelée");
        app.weather = 0;
        app.tick_world_clock();
        assert!(app.weather_levels.rain_level() < 1.0);
        assert!(app.weather_levels.get_rain_level(0.0) > 0.99);
        assert!(app.weather_levels.get_rain_level(1.0) < 1.0);
    }

    /// Critères scoreboard branchés sur l'App : mort → `deathCount`, et
    /// `update_scoreboard_criteria` reporte santé/faim/air/armure/XP/niveau.
    #[test]
    fn criteres_scoreboard_mort_et_valeurs_vivantes() {
        use crate::world::scoreboard::ScoreboardCriterion;
        let mut app = App::new();
        {
            let mut world = app.world.lock().unwrap();
            assert!(world.scoreboard.add_objective(
                "morts",
                ScoreboardCriterion::DeathCount,
                "Morts"
            ));
            assert!(world.scoreboard.add_objective(
                "vie",
                ScoreboardCriterion::Health,
                "Vie"
            ));
            assert!(world.scoreboard.add_objective(
                "niveau",
                ScoreboardCriterion::Level,
                "Niveau"
            ));
        }
        app.player_health.kill();
        app.check_player_death();
        assert!(app.dead);
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.get_score("morts", "Player"), Some(1));
        }
        // Un second appel (idempotent) ne recompte pas la mort.
        app.check_player_death();
        assert_eq!(
            app.world
                .lock()
                .unwrap()
                .scoreboard
                .get_score("morts", "Player"),
            Some(1)
        );

        // Valeurs vivantes : santé plafonnée/arrondie au plafond, niveau.
        app.player_health.health = 12.2;
        app.player_health.absorption = 3.0;
        app.worlds.experience.level = 7;
        app.update_scoreboard_criteria();
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.get_score("vie", "Player"), Some(16));
            assert_eq!(world.scoreboard.get_score("niveau", "Player"), Some(7));
        }
        app.player_health.health = 5.0;
        app.worlds.experience.level = 8;
        app.update_scoreboard_criteria();
        {
            let world = app.world.lock().unwrap();
            assert_eq!(world.scoreboard.get_score("vie", "Player"), Some(8));
            assert_eq!(world.scoreboard.get_score("niveau", "Player"), Some(8));
        }
    }


    /// `doImmediateRespawn=true` : la mort enchaîne directement le respawn
    /// (pas d'écran de mort, PV restaurés, position du spawn).
    #[test]
    fn do_immediate_respawn_saute_ecran_de_mort() {
        let mut app = App::new();
        app.audio = None;
        app.player = Some(crate::physics::PlayerPhysics::new(Point3::new(0.5, 64.0, 0.5)));
        app.player_health = crate::entity::health::PlayerHealth::new();
        app.game_rules.set("doImmediateRespawn", 1);
        app.player_health.apply_damage(1000.0);
        assert!(app.player_health.is_dead());
        app.check_player_death();
        assert!(!app.dead, "pas d'écran de mort");
        assert_eq!(app.death_ticks, 0);
        assert!(!app.player_health.is_dead(), "PV restaurés");
        assert!(app.player_health.health > 0.0);
        let spawn = app.spawn_pos;
        let p = app.player.as_ref().unwrap();
        assert!((p.position.x - (spawn.x.floor() + 0.5)).abs() < 1e-4);
        assert!((p.position.z - (spawn.z.floor() + 0.5)).abs() < 1e-4);
    }
}

impl App {
    /// Base par défaut d'un attribut du joueur (`Player.createAttributes`) ;
    /// `None` si le joueur ne possède pas l'attribut (Vanilla 1.20.1 :
    /// `FOLLOW_RANGE`, `FLYING_SPEED`, `ATTACK_KNOCKBACK`,
    /// `SPAWN_REINFORCEMENTS_CHANCE` et `JUMP_STRENGTH` absents).
    pub(crate) fn player_default_attribute_base(
        attr: crate::entity::attributes::Attribute,
    ) -> Option<f64> {
        use crate::entity::attributes::Attribute as A;
        Some(match attr {
            A::MaxHealth => crate::entity::health::PLAYER_MAX_HEALTH as f64,
            A::KnockbackResistance => 0.0,
            A::MovementSpeed => 0.1,
            A::AttackDamage => 1.0,
            A::AttackSpeed => 4.0,
            A::Armor => 0.0,
            A::ArmorToughness => 0.0,
            A::Luck => 0.0,
            _ => return None,
        })
    }

    /// `LivingEntity.getAttributes().hasAttribute(attr)` pour le joueur.
    pub(crate) fn player_has_attribute(
        &self,
        attr: crate::entity::attributes::Attribute,
    ) -> bool {
        self.player_attributes.has_instance(attr)
            || Self::player_default_attribute_base(attr).is_some()
    }

    /// `getAttributeBaseValue` : instance créée sinon défaut.
    pub(crate) fn player_attribute_base(
        &self,
        attr: crate::entity::attributes::Attribute,
    ) -> Option<f64> {
        if let Some(inst) = self.player_attributes.instances.get(&attr) {
            return Some(inst.base);
        }
        Self::player_default_attribute_base(attr)
    }

    /// `getAttributeValue` : valeur effective (modificateurs de `/attribute`,
    /// puis effets/équipement appliqués par le moteur : Health Boost, Vitesse/
    /// Lenteur, Force/Faiblesse, points d'armure et robustesse de
    /// l'inventaire).
    pub(crate) fn player_attribute_value(
        &self,
        attr: crate::entity::attributes::Attribute,
    ) -> Option<f64> {
        use crate::entity::attributes::Attribute as A;
        if !self.player_has_attribute(attr) {
            return None;
        }
        let raw = match self.player_attributes.instances.get(&attr) {
            Some(inst) => inst.value(),
            None => attr.sanitize(Self::player_default_attribute_base(attr)?),
        };
        Some(match attr {
            A::MaxHealth => {
                raw + crate::entity::effect::health_boost_bonus(&self.worlds.effects) as f64
            }
            A::MovementSpeed => {
                raw * crate::physics::player::movement_multiplier(&self.worlds.effects) as f64
            }
            A::AttackDamage => {
                (raw + crate::entity::effect::attack_damage_modifier(&self.worlds.effects) as f64)
                    .max(0.0)
            }
            A::Armor => A::Armor.sanitize(raw + self.inventory.armor_points() as f64),
            A::ArmorToughness => {
                A::ArmorToughness.sanitize(raw + self.inventory.armor_toughness() as f64)
            }
            A::Luck => A::Luck.sanitize(
                raw + crate::entity::effect::luck_modifier(&self.worlds.effects),
            ),
            _ => raw,
        })
    }

    /// `Player.getLuck()` : `(float) getAttributeValue(Attributes.LUCK)`
    /// (base + modificateurs `/attribute` + effets Luck/Unluck).
    pub(crate) fn player_luck(&self) -> f32 {
        self.player_attribute_value(crate::entity::attributes::Attribute::Luck)
            .unwrap_or(0.0) as f32
    }

    /// Dégâts d'attaque effectifs du joueur (`LivingEntity.getAttributeValue`
    /// de `ATTACK_DAMAGE`) : attribut (base + modificateurs `/attribute`,
    /// Force/Faiblesse) additionné au bonus de l'arme tenue au-dessus de la
    /// base nue 1,0 (`ItemAttributeModifiers` du `SwordItem`/`DiggerItem`).
    /// Sans `/attribute`, égale `held_attack_damage + effet Force/Faiblesse`.
    pub(crate) fn player_attack_damage(&self) -> f32 {
        let attr = self
            .player_attribute_value(crate::entity::attributes::Attribute::AttackDamage)
            .unwrap_or(1.0) as f32;
        let tool_bonus = self.inventory.held_attack_damage() - 1.0;
        (attr + tool_bonus).max(0.0)
    }

    /// Vitesse d'attaque effective du joueur (`LivingEntity.getAttributeValue`
    /// de `ATTACK_SPEED`) : attribut (base + modificateurs `/attribute`)
    /// additionné au modificateur d'arme au-dessus de la base nue 4,0
    /// (`BASE_ATTACK_SPEED`), puis multiplicateur d'effets existant
    /// (`attack_speed_multiplier`). Sans `/attribute`, égale
    /// `held_attack_speed × multiplicateur`.
    pub(crate) fn player_attack_speed(&self) -> f32 {
        let attr = self
            .player_attribute_value(crate::entity::attributes::Attribute::AttackSpeed)
            .unwrap_or(crate::inventory::BASE_ATTACK_SPEED as f64) as f32;
        let tool_delta =
            self.inventory.held_attack_speed() - crate::inventory::BASE_ATTACK_SPEED;
        (attr + tool_delta).max(0.0)
            * crate::entity::effect::attack_speed_multiplier(&self.worlds.effects)
    }

    /// `AttributeMap.getInstance(...).setBaseValue` (`/attribute … base set`).
    pub(crate) fn player_set_attribute_base(
        &mut self,
        attr: crate::entity::attributes::Attribute,
        value: f64,
    ) -> bool {
        let Some(default) = Self::player_default_attribute_base(attr) else {
            return false;
        };
        self.player_attributes.set_base(attr, default, value);
        if attr == crate::entity::attributes::Attribute::MaxHealth {
            self.sync_player_max_health();
        }
        true
    }

    pub(crate) fn player_add_attribute_modifier(
        &mut self,
        attr: crate::entity::attributes::Attribute,
        modifier: crate::entity::attributes::AttributeModifier,
    ) -> bool {
        let Some(default) = Self::player_default_attribute_base(attr) else {
            return false;
        };
        let added = self
            .player_attributes
            .add_permanent_modifier(attr, default, modifier);
        if added && attr == crate::entity::attributes::Attribute::MaxHealth {
            self.sync_player_max_health();
        }
        added
    }

    pub(crate) fn player_remove_attribute_modifier(
        &mut self,
        attr: crate::entity::attributes::Attribute,
        uuid: [i32; 4],
    ) -> bool {
        let removed = self.player_attributes.remove_permanent_modifier(attr, uuid);
        if removed && attr == crate::entity::attributes::Attribute::MaxHealth {
            self.sync_player_max_health();
        }
        removed
    }

    pub(crate) fn player_has_attribute_modifier(
        &self,
        attr: crate::entity::attributes::Attribute,
        uuid: [i32; 4],
    ) -> bool {
        self.player_attributes.has_modifier(attr, uuid)
    }

    pub(crate) fn player_attribute_modifier_value(
        &self,
        attr: crate::entity::attributes::Attribute,
        uuid: [i32; 4],
    ) -> Option<f64> {
        self.player_attributes.modifier_value(attr, uuid)
    }

    /// `LivingEntity.getMaxHealth()` côté joueur : valeur de l'instance
    /// `MAX_HEALTH` (ou 20) + Health Boost.
    pub(crate) fn player_max_health_attribute(&self) -> f32 {
        let base = match self.player_attributes.instances.get(&crate::entity::attributes::Attribute::MaxHealth) {
            Some(inst) => inst.value() as f32,
            None => crate::entity::health::PLAYER_MAX_HEALTH,
        };
        base + crate::entity::effect::health_boost_bonus(&self.worlds.effects)
    }

    /// Recalcule `PlayerHealth.max_health` depuis l'attribut `MAX_HEALTH` et
    /// les effets actifs (borne les PV courants au nouveau maximum).
    pub(crate) fn sync_player_max_health(&mut self) {
        let base = match self.player_attributes.instances.get(&crate::entity::attributes::Attribute::MaxHealth) {
            Some(inst) => inst.value() as f32,
            None => crate::entity::health::PLAYER_MAX_HEALTH,
        };
        self.player_health.set_max_health_base(base);
        self.player_health.set_max_health(
            base + crate::entity::effect::health_boost_bonus(&self.worlds.effects),
        );
    }

    /// `AttributeMap.load` du joueur (NBT `Attributes`, filtré sur les
    /// attributs possédés).
    pub(crate) fn player_load_attributes_nbt(&mut self, tag: &mc_anvil::nbt::Tag) {
        self.player_attributes.load_nbt_filtered(tag, |attr| {
            Self::player_default_attribute_base(attr).is_some()
        });
        self.sync_player_max_health();
    }

}
