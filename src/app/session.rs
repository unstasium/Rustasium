// app/session.rs - regles de jeu, mondes sauvegardes, sauvegarde des blocs.
//
// Chargement de monde **non bloquant** (P0/P1 de l'audit) : la génération et le
// maillage initial (~0,7 s mesuré en release, générateur worldgen compris)
// tournent dans un thread dédié pendant que `frame.rs` affiche
// `GenericDirtMessageScreen` ; le monde prêt arrive par canal puis est installé
// sur le thread de rendu (seul l'upload GPU y reste).
use crate::*;

use rayon::prelude::*;

use crate::world::chunk::{
    Chunk, BLOCK_AIR, BLOCK_DIRT, BLOCK_GRASS_BLOCK, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z,
};
use crate::world::gen::dimension::Dimension;
use crate::world::mesher::GreedyMesh;
use crate::world::world::{SectionKey, SECTION_COUNT};

impl App {
    /// Valide la saisie d'une règle entière (IntegerRuleEntry : `tryDeserialize`).
    pub fn commit_rules_edit(&mut self) {
        if let Some(id) = self.rules_focus.clone() {
            if let Ok(v) = self.rules_edit.parse::<i64>() {
                self.game_rules.set(&id, v);
            }
        }
    }

    /// Entrées filtrées de la liste des mondes (index d'origine, nom, info).
    pub fn filtered_saves(&self) -> Vec<(usize, String, String)> {
        let q = self.world_search.to_lowercase();
        self.world_saves
            .iter()
            .enumerate()
            .filter(|(_, s)| q.is_empty() || s.name.to_lowercase().contains(&q))
            .map(|(i, s)| (i, s.name.clone(), s.info()))
            .collect()
    }

    // ─────────────────────── Chargement de monde (thread) ───────────────────

    /// Démarre un monde sauvegardé : génération + maillage dans un thread,
    /// écran de chargement `selectWorld.data_read` jusqu'à l'arrivée du monde.
    pub fn start_world(&mut self, save: &saves::WorldSave) {
        // Ouverture directe d'une dimension (tests/smoke) :
        // `MC_OPEN_DIMENSION=minecraft:the_nether` ou `namespace:path`.
        let key = std::env::var("MC_OPEN_DIMENSION")
            .ok()
            .and_then(|value| crate::world::dimension_key::DimensionKey::parse(&value));
        match key {
            Some(key) if !key.builtin() => self.start_world_in_dimension(save, key),
            Some(key) => {
                let dimension = key.builtin_dim().unwrap_or(Dimension::Overworld);
                self.start_world_in_builtin(save, dimension);
            }
            None => {
                // Monde natif : reprendre la dimension du joueur sauvegardée
                // dans `player.json` (Overworld par défaut, Nether/End si le
                // joueur s'y trouvait à la fermeture). Un monde Java garde son
                // comportement d'import (Overworld).
                let saved_dimension = if save.is_java() {
                    Dimension::Overworld
                } else {
                    let root = saves::save_source_path(save);
                    saves::load_player_save(&root)
                        .and_then(|player| player.dimension)
                        .and_then(|key| {
                            crate::world::dimension_key::DimensionKey::parse(&key)
                        })
                        .and_then(|key| key.builtin_dim())
                        .unwrap_or(Dimension::Overworld)
                };
                if saved_dimension == Dimension::Overworld {
                    self.begin_world_load(save, "selectWorld.data_read", "Reading world data...");
                } else {
                    self.start_world_in_builtin(save, saved_dimension);
                }
            }
        }
    }

    /// Ouvre au démarrage le monde demandé par `MC_OPEN_WORLD` (import Java)
    /// ou `MC_OPEN_SAVE` (sauvegarde native). À appeler **après**
    /// l'initialisation du renderer (`resumed`) : le worker de chargement
    /// maille les chunks initiaux et a besoin de l'atlas de textures global
    /// (`setup_registry`) déjà construit, sinon les meshes reçoivent des UV de
    /// repli (textures corrompues quand le cache de lumière accélère le
    /// chargement).
    pub fn open_startup_world_from_env(&mut self) {
        // Import direct d'un monde Java (tests/smoke) : `MC_OPEN_WORLD=/chemin`.
        if let Ok(path) = std::env::var("MC_OPEN_WORLD") {
            match saves::java_save_at(std::path::Path::new(&path)) {
                Some(save) => self.start_world(&save),
                None => eprintln!("[JAVA] monde introuvable ou invalide : {path}"),
            }
        } else if let Ok(selector) = std::env::var("MC_OPEN_SAVE") {
            // Outil de test/smoke : `MC_OPEN_SAVE=<dossier ou nom>` ouvre
            // directement une sauvegarde native de `saves/`.
            match saves::list()
                .into_iter()
                .find(|s| s.dir == selector || s.name == selector)
            {
                Some(save) => self.start_world(&save),
                None => eprintln!("[SAVE] monde natif introuvable : {selector}"),
            }
        }
    }

    /// Démarre un monde dans une **clé de dimension** arbitraire (custom Java
    /// incluse). Export-only : aucune génération, aucun portail.
    pub fn start_world_in_dimension(
        &mut self,
        save: &saves::WorldSave,
        key: crate::world::dimension_key::DimensionKey,
    ) {
        let rx = App::spawn_world_load_key(save.clone(), key, self.render_distance);
        self.worlds.loading = Some(WorldLoadState {
            rx,
            origin: self.game_state,
            title: crate::ui::lang_or("selectWorld.data_read", "Reading world data..."),
            started: Instant::now(),
        });
        self.release_mouse();
    }

    /// Variante builtin (compatibilité avec `start_world` historique).
    fn start_world_in_builtin(
        &mut self,
        save: &saves::WorldSave,
        dimension: crate::world::gen::dimension::Dimension,
    ) {
        self.start_world_in_dimension(
            save,
            crate::world::dimension_key::DimensionKey::from_builtin(dimension),
        );
    }

    /// Idem pour un monde fraîchement créé (`CreateWorldScreen.createNewWorld`
    /// affiche `createWorld.preparing`).
    pub fn start_new_world(&mut self, save: &saves::WorldSave) {
        self.begin_world_load(
            save,
            "createWorld.preparing",
            "Preparing for world creation...",
        );
    }

    /// Lance le worker puis affiche l'écran de chargement (`worlds.loading`).
    fn begin_world_load(&mut self, save: &saves::WorldSave, title_key: &str, title_fallback: &str) {
        let rx = App::spawn_world_load(save.clone(), self.render_distance);
        self.worlds.loading = Some(WorldLoadState {
            rx,
            origin: self.game_state,
            title: crate::ui::lang_or(title_key, title_fallback),
            started: Instant::now(),
        });
        self.release_mouse();
    }

    /// Lance `load_world_blocking` dans un thread dédié et renvoie le canal de
    /// résultat (le worker ne touche ni au renderer ni à l'`App`).
    pub fn spawn_world_load(
        save: saves::WorldSave,
        render_distance: i32,
    ) -> std::sync::mpsc::Receiver<LoadedWorld> {
        Self::spawn_world_load_key(
            save,
            crate::world::dimension_key::DimensionKey::OVERWORLD,
            render_distance,
        )
    }

    /// Variante par clé de dimension (builtin ou custom).
    pub fn spawn_world_load_key(
        save: saves::WorldSave,
        key: crate::world::dimension_key::DimensionKey,
        render_distance: i32,
    ) -> std::sync::mpsc::Receiver<LoadedWorld> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(load_dimension_key_blocking(save, key, render_distance));
        });
        rx
    }

    /// Capture l'état joueur natif pour `player.json` (position, rotation,
    /// dimension, santé/faim/XP, effets, inventaire + métadonnées + curseur).
    fn native_player_snapshot(&self, dimension: &str) -> saves::PlayerSave {
        let mut inventory = self.inventory.to_saved();
        if let Some(container) = &self.container {
            if !container.cursor.is_empty() {
                inventory.cursor = Some(saves::SavedVehicleStack::from_stack_with_meta(
                    container.cursor,
                    container.cursor_meta.as_ref(),
                    None,
                ));
            }
        }
        let effects_tag = self.worlds.effects.to_nbt();
        let effects_nbt = effects_tag
            .as_list()
            .is_some_and(|list| !list.is_empty())
            .then(|| crate::minecraft_data::tag_to_hex(&effects_tag));
        let attributes_tag = self.player_attributes.to_nbt();
        let attributes_nbt = attributes_tag
            .as_list()
            .is_some_and(|list| !list.is_empty())
            .then(|| crate::minecraft_data::tag_to_hex(&attributes_tag));
        let player = self.player.as_ref();
        saves::PlayerSave {
            format: saves::PLAYER_SAVE_FORMAT,
            dimension: Some(dimension.to_string()),
            position: player.map(|p| {
                saves::SavedVec3::new(p.position.x, p.position.y, p.position.z)
            }),
            yaw: player.map(|p| p.camera.yaw).unwrap_or(0.0),
            pitch: player.map(|p| p.camera.pitch).unwrap_or(0.0),
            health: self.player_health.to_saved(),
            food: saves::SavedFood {
                food_level: self.player_health.food.food_level(),
                saturation: self.player_health.food.saturation_level(),
                exhaustion: self.player_health.food.exhaustion_level(),
                tick_timer: self.player_health.food.tick_timer(),
                last_food_level: self.player_health.food.last_food_level(),
            },
            experience: saves::SavedExperience {
                level: self.worlds.experience.level,
                progress: self.worlds.experience.progress,
                total: self.worlds.experience.total,
                xp_seed: self.worlds.xp_seed,
            },
            effects_nbt,
            attributes_nbt,
            shoulder_left: self.worlds.shoulder_left.as_ref().map(|p| p.to_saved()),
            shoulder_right: self.worlds.shoulder_right.as_ref().map(|p| p.to_saved()),
            warden_spawn_tracker: self
                .world
                .lock()
                .map(|world| world.local_player.tracker)
                .unwrap_or_default(),
            last_death_location: self
                .worlds
                .last_death_location
                .as_ref()
                .map(|(dimension, pos)| saves::SavedGlobalPos {
                    dimension: dimension.clone(),
                    x: pos[0],
                    y: pos[1],
                    z: pos[2],
                }),
            inventory,
        }
    }

    /// Capture la progression native pour `progress.json`.
    fn native_progress_snapshot(&self) -> saves::ProgressSave {
        saves::ProgressSave {
            format: saves::PLAYER_SAVE_FORMAT,
            advancements: saves::saved_advancements(&self.worlds.java_advancements),
            statistics: Some(statistics::snapshot().to_saved()),
            recipe_book: Some(crate::container::recipe_book::to_saved()),
        }
    }

    /// Écrit les sidecars `player.json` et `progress.json` d'un monde natif.
    /// N'est jamais appelé pour un monde Java (lecture seule).
    fn write_native_player_progress(&self, root: &std::path::Path) {
        let dimension = self
            .world
            .lock()
            .ok()
            .map(|world| world.dimension_key.as_str().to_string())
            .unwrap_or_else(|| {
                crate::world::dimension_key::DimensionKey::OVERWORLD
                    .as_str()
                    .to_string()
            });
        let player = self.native_player_snapshot(&dimension);
        if let Err(e) = saves::write_player_save(root, &player) {
            eprintln!("[JOUEUR] sauvegarde impossible : {e}");
        }
        let progress = self.native_progress_snapshot();
        if let Err(e) = saves::write_progress_save(root, &progress) {
            eprintln!("[PROGRESSION] sauvegarde impossible : {e}");
        }
    }

    /// Installe un monde prêt sur le thread de rendu (fin du chargement) :
    /// mode de jeu, difficulté, game rules, blocs modifiés, joueur, upload GPU,
    /// mesher asynchrone puis passage en `Playing`.
    pub fn finish_world_load(&mut self, loaded: LoadedWorld) {
        // Un échec d'import Java ne doit jamais être remplacé par un monde
        // généré (qui serait ensuite sauvegardé dans la source Java).
        if let Some(error) = loaded.java_error {
            eprintln!("[JAVA] import impossible : {error}");
            self.chat_messages
                .push(chatscreen::ChatLine::system(format!(
                    "Import Java impossible : {error}"
                )));
            self.world_dir = None;
            self.worlds.loading = None;
            self.worlds.java_stats = None;
            self.worlds.java_advancements.clear();
            self.game_state = GameState::MainMenu;
            self.release_mouse();
            return;
        }
        let save = loaded.save;
        let mut world = loaded.world;
        let loaded_dimension = world.dimension;
        // Heure, météo et point de spawn du monde (`level.json` / `level.dat`) :
        // restaurés avant la création du joueur pour que son spawn et l'horloge
        // reprennent là où la session précédente les avait laissés.
        self.world_time = save.world_time;
        self.autosave_ticks = 0;
        self.autosave_indicator.reset();
        self.weather = save.weather.min(2);
        self.weather_time = save.weather_time;
        self.weather_levels = crate::render::weather::WeatherLevels::new();
        self.weather_levels
            .prepare_weather(self.weather >= 1, self.weather == 2);
        let loaded_spawn = save
            .spawn
            .map(|[x, y, z]| Point3::new(x, y, z))
            .unwrap_or(loaded.spawn_pos);
        self.spawn_pos = loaded_spawn;
        // Cartes remplies (`data/map_<id>.dat` + `data/idcounts.dat`) : le
        // registre est process-global, on le remet à zéro puis on relit le
        // monde ouvert. Un monde Java est lu **en lecture seule** ici ; son
        // écriture est refusée plus bas dans `save_world`.
        let map_root = if save.path.as_os_str().is_empty() {
            saves::world_path(&save.dir)
        } else {
            save.path.clone()
        };
        crate::world::map::clear();
        let map_count = crate::world::map::load_world_maps(&map_root);
        if map_count > 0 {
            eprintln!("[CARTES] {map_count} carte(s) chargée(s) depuis {}", map_root.display());
        }
        // Sidecars natifs du joueur et de sa progression (`player.json` /
        // `progress.json`) : jamais lus pour un monde Java (lecture seule).
        let native_sidecars = if save.is_java() {
            None
        } else {
            Some((
                saves::load_player_save(&map_root),
                saves::load_progress_save(&map_root),
            ))
        };
        // Clé de dimension du monde chargé (le `player.json` n'applique sa
        // position que si sa dimension sauvegardée correspond).
        let loaded_dimension_key = world.dimension_key;
        // Les éditions de sauvegarde/worldgen ont marqué des sections pendant le
        // chargement ; le maillage initial les a déjà traitées.
        world.dirty_sections.clear();
        let java_entities = loaded.java_entities;
        let java_player = loaded.java_player;
        let java_block_entities = loaded.java_block_entities;
        world.render_distance = self.render_distance;
        // Marge de streaming uniquement pour les mondes natifs : un monde Java
        // importé ne doit pas générer de chunks supplémentaires autour de lui.
        world.stream_margin = if save.is_java() {
            0
        } else {
            crate::world::streaming::preload_margin(self.render_distance)
        };
        // État dynamique natif relu **avant** l'installation du monde : mobs,
        // items, véhicules, boss, raids et pêche (`entities.json`), puis POI
        // (`poi.json`). Les mondes Java n'ont pas de sidecar natif.
        let native_entities = if save.is_java() {
            None
        } else {
            Some((
                saves::load_entities_dim(&save.dir, world.dimension),
                saves::load_pois_dim(&save.dir, world.dimension),
            ))
        };
        // Un nouveau monde ne doit jamais hériter des boss/raids/véhicules de
        // la session précédente (les mobs/items sont vidés plus bas).
        self.reset_native_dynamic_state();
        // `Minecraft.clearLevel` : les mobs du monde précédent ne doivent
        // jamais s'ajouter à ceux restaurés/créés dans le nouveau monde (sinon
        // chaque retour au titre puis « Rejouer » doublerait la population).
        // Vidé avant `spawn_autoplay_mobs`, la restauration native/Java et les
        // spawns de structures/villages ci-dessous.
        self.mobs.clear();

        // Mode de jeu de la sauvegarde (`level.json`, `GameType.getId()` :
        // 0 survie … 3 spectateur) : détermine la portée du raycast (4.5/5.0),
        // la casse, la pose, les interactions, la collision (spectateur) et le
        // vol (créatif/spectateur).
        self.set_game_mode(gamerules::GameMode::from_index(save.game_mode as u8));
        // Réglages persistés du monde, relus depuis `level.json` :
        //   · difficulté (0..3) : conservée, pas encore simulée (aucun dégât) ;
        //   · allow_cheats : conservée, aucun système de permission ;
        //   · world_type : le plat aplatit aussi les chunks générés plus tard
        //     (`frame.rs`) ; `single_biome_surface` branche `FixedBiomeSource`
        //     à la génération native (`load_native_dimension_blocking`) ;
        //     `large_biomes`/`amplified` sélectionnent leur `noise_settings`
        //     et leur routeur (`chunk_gen`, preset global par graine +
        //     dimension) ;
        //   · generate_structures : appliqué par le worldgen (registre de
        //     structures vide, cf. `load_native_dimension_blocking`) ;
        //   · bonus_chest / experiments : persistés et relus, sans
        //     consommateur moteur (pas de coffre bonus) ; `data_packs` est
        //     relu dans `worlds.data_packs` et discipline le chargement des
        //     data packs du monde (`/datapack`, `/reload`).
        self.worlds.difficulty = save.difficulty.min(3);
        self.worlds.allow_cheats = save.allow_cheats;
        self.worlds.world_type = save.world_type.min(saves::WORLD_TYPES.len() - 1);
        // Data packs activés (`DataPackConfig` du `level.json`) : relus pour
        // `/datapack` et `/reload` (liste basse → haute priorité).
        self.worlds.data_packs = save.data_packs.clone();
        // Game rules du monde (`level.json`) : jusqu'ici seules celles de
        // `/gamerule` existaient en mémoire.
        self.game_rules = gamerules::GameRules::from_map(&save.game_rules);
        // Bordure du monde (`WorldBorder.applySettings`, clés `Border*` de
        // `level.dat`) : un nouveau monde repart des défauts Vanilla.
        self.world_border = crate::world::world_border::WorldBorder::new();
        self.world_border.apply_settings(
            &save.border,
            crate::world::world_border::now_ms(),
        );
        // Block entities (coffres/hoppers/fourneaux) : contenu restauré depuis
        // `block_entities.json` (tolérant : fichier absent → registre vide).
        let saved_entities = saves::load_block_entities(&save.dir);
        self.restore_block_entities(&saved_entities);
        // Coffres de l'Ender par joueur : sidecar natif à la racine du monde
        // (`ender_chest.json`) ; un monde Java repart vide et reçoit ses
        // `EnderItems` dans `apply_java_player` (UUID du playerdata).
        if save.is_java() {
            self.ender_chests.clear();
        } else {
            self.ender_chests = crate::world::block_entity::ender_chest::load_native(
                &saves::world_path(&save.dir),
            );
        }
        // Block entities du monde Java : coffres, générateurs, hoppers…
        self.java_block_entity_raw = java_block_entities
            .iter()
            .map(|be| ((be.pos.0, be.pos.1 + 64, be.pos.2), be.raw.clone()))
            .collect();
        if !java_block_entities.is_empty() {
            self.import_java_block_entities(&java_block_entities);
        }
        // Un monde Java ouvert hors du dossier `saves` (corpus, import direct)
        // doit être connu de l'App pour que `save_world` le protège.
        if !self.world_saves.iter().any(|s| s.dir == save.dir) {
            self.world_saves.push(save.clone());
        }
        self.world_dir = Some(save.dir.clone());
        // Monde Java : signaler la lecture seule une fois en jeu (les edits
        // restent en mémoire mais ne sont jamais écrits dans le monde).
        if save.is_java() {
            self.chat_messages.push(chatscreen::ChatLine::system(
                "Monde Java 1.20.1 importé — lecture seule (sauvegarde désactivée)",
            ));
        }
        // Valeurs = **états** de bloc (format 2 de `states.json`).
        self.adopt_saved_states(&loaded.modified_blocks);

        let mut player = PlayerPhysics::new(loaded_spawn);
        player.camera.settings.sensitivity =
            (0.30 * self.opts.get(options::Opt::Sensitivity) as f32).max(0.01);
        player.camera.settings.fov_base = self.opts.get(options::Opt::Fov) as f32;
        // Position / rotation sauvegardées (`player.json`) : uniquement si la
        // dimension du sidecar correspond au monde réellement chargé (sinon on
        // garde le spawn de la dimension demandée).
        if let Some((Some(player_save), _)) = &native_sidecars {
            let same_dimension = player_save
                .dimension
                .as_deref()
                .is_none_or(|dimension| dimension == loaded_dimension_key.as_str());
            if same_dimension {
                if let Some(pos) = player_save.position {
                    if pos.x.is_finite() && pos.y.is_finite() && pos.z.is_finite() {
                        let restored = Point3::new(pos.x, pos.y, pos.z);
                        player.position = restored;
                        player.prev_position = restored;
                    }
                }
                if player_save.yaw.is_finite() && player_save.pitch.is_finite() {
                    let yaw = player_save.yaw;
                    let pitch = player_save.pitch.clamp(-90.0, 90.0);
                    player.camera.yaw = yaw;
                    player.camera.pitch = pitch;
                    player.camera.target_yaw = yaw;
                    player.camera.target_pitch = pitch;
                    player.prev_yaw = yaw;
                    player.prev_pitch = pitch;
                    player.body_yaw = yaw;
                    player.prev_body_yaw = yaw;
                    player.snap_render_state();
                }
            }
        }

        // Mobs (P5a) : nouveau monde → population vidée, puis outil de test
        // `MC_AUTOPLAY` (3 mobs devant le spawn, cf. `app/mobs.rs`).
        self.spawn_autoplay_mobs(&world, loaded_spawn);

        // L'upload GPU se fait désormais par sections, sous budget, dans la
        // boucle de frame (`sync_chunk_meshes`). On n'uploade pas des dizaines
        // de milliers de sections d'un coup ici : cela créait un pic mémoire
        // de plusieurs Go et bloquait l'entrée dans le monde.
        // Statistiques / advancements du joueur Java : lus depuis
        // `stats/<uuid>.json` et `advancements/<uuid>.json` du monde importé
        // (avant que `world` ne passe dans l'`Arc`). Monde natif : relus depuis
        // `progress.json` (absents = listes vides, compteurs moteur).
        let native_progress = native_sidecars
            .as_ref()
            .and_then(|(_, progress)| progress.as_ref());
        if let Some(java) = &world.java_world {
            self.worlds.java_stats = java.player_stats();
            self.worlds.java_advancements = java.player_advancements();
        } else {
            self.worlds.java_stats = None;
            self.worlds.java_advancements = native_progress
                .map(|progress| saves::to_java_advancements(&progress.advancements))
                .unwrap_or_default();
        }
        // Livre de recettes et statistiques : remis à zéro au chargement d'un
        // monde, puis restaurés depuis `progress.json` s'il existe.
        crate::container::recipe_book::reset_session();
        if let Some(progress) = native_progress {
            if let Some(book) = &progress.recipe_book {
                crate::container::recipe_book::load_saved(book);
            }
        }
        statistics::load_world_saved(native_progress.and_then(|progress| progress.statistics.as_ref()));
        // Barres de boss personnalisées (`level.json` natif ou
        // `Data.CustomBossEvents` Java) : restaurées avant l'installation du
        // monde ; les UUID Java sont remappés sur le joueur local.
        {
            let local_uuid = java_player.as_ref().and_then(|p| p.uuid);
            let mut bars = crate::world::bossbar::CustomBossBars::new();
            for saved_bar in &save.custom_bossbars {
                bars.insert_restored(saved_bar.to_custom(local_uuid, &self.player_name));
            }
            world.custom_bossbars = bars;
        }
        let world_arc = Arc::new(Mutex::new(world));
        let mesher = AsyncMesher::new(world_arc.clone());
        let decorator = crate::world::world::AsyncDecorator::new(world_arc.clone());
        if let Ok(mut w) = world_arc.lock() {
            w.set_async_decoration(true);
        }
        self.world = world_arc;
        self.mesher = Some(mesher);
        self.decorator = Some(decorator);
        // Nouveau monde : vie remise à plein (`PlayerHealth` ne survit pas au
        // chargement d'un autre monde).
        self.player_health.reset();
        self.death_cause = None;
        self.pending_mob_damage_source = None;
        self.player_attributes = crate::entity::attributes::AttributeMap::new();
        self.scoreboard_criteria.reset();
        self.player_elytra_rot = [0.0; 3];
        self.player = Some(player);
        // Le mode de jeu relu plus haut s'applique **au nouveau joueur** :
        // `set_game_mode` avait vu `player = None` (spectateur → vol permanent,
        // créatif → vol coupé).
        self.set_game_mode(self.game_mode);
        self.mesh_requests.clear();
        self.needs_rebuild = false;
        self.items.clear();
        self.inventory = Inventory::default();
        // Monde natif : restaure POI puis entités dynamiques. Les POI d'abord
        // (les villageois restaurés gardent leurs réservations) ; les mobs
        // restaurés avant `spawn_pending_village_villagers` empêchent la
        // re-création worldgen d'un village déjà peuplé.
        if let Some((entities, saved_pois)) = &native_entities {
            if let Ok(mut world) = self.world.lock() {
                saves::restore_pois(world.pois_mut(), saved_pois);
            }
            self.restore_native_entities(entities);
            // Monde déjà sauvegardé (`entities.json` présent) : les chunks
            // préchargés autour du spawn ont déjà reçu leur population
            // initiale (`ChunkStatus.SPAWN`) lors d'une session précédente.
            // Ne pas rejouer le batch déterministe par-dessus les mobs
            // restaurés (sinon chaque rechargement double les troupeaux).
            let entities_file =
                saves::dimension_path(&save.dir, loaded_dimension).join("entities.json");
            if entities_file.is_file() {
                if let Ok(mut world) = self.world.lock() {
                    let _ = world.drain_pending_initial_mob_spawns();
                }
            }
        }
        // Monde Java : `Data.DragonFight` de `level.dat` est lu (jamais écrit).
        self.install_java_dragon_fight(&save, loaded_dimension);
        // XP/effets : remis à vide pour un monde natif ; `apply_java_player`
        // les remplit juste après pour un monde Java (durées non simulées).
        self.worlds.experience = Default::default();
        self.worlds.xp_seed = None;
        self.worlds.effects = Default::default();
        self.worlds.shoulder_left = None;
        self.worlds.shoulder_right = None;
        self.worlds.shoulder_time = 0;
        if let Ok(mut world) = self.world.lock() {
            world.local_player.tracker = Default::default();
        }
        self.worlds.last_death_location = None;
        // Monde natif : état joueur complet relu de `player.json` (santé,
        // faim, XP, effets, inventaire + ItemMeta + curseur). L'absence de
        // sidecar laisse les valeurs par défaut ci-dessus.
        if let Some((Some(player_save), _)) = &native_sidecars {
            self.worlds.effects = player_save
                .effects_nbt
                .as_deref()
                .and_then(crate::minecraft_data::hex_to_tag)
                .map(|tag| crate::entity::effect::ActiveEffects::from_nbt(&tag))
                .unwrap_or_default();
            self.worlds.experience.set_from_java(
                player_save.experience.level,
                player_save.experience.progress,
                player_save.experience.total,
            );
            // `Player.readAdditionalSaveData` : `XpSeed == 0` vaut graine absente
        // (retirée ici ; `ensure_enchantment_seed` en tirera une nouvelle).
        self.worlds.xp_seed = player_save.experience.xp_seed.filter(|seed| *seed != 0);
            if let Some(tag) = player_save
                .attributes_nbt
                .as_deref()
                .and_then(crate::minecraft_data::hex_to_tag)
            {
                self.player_load_attributes_nbt(&tag);
            }
            self.player_health
                .restore_from_saved(&player_save.health, &self.worlds.effects);
            // `restore_from_saved` repart d'un `PlayerHealth::new` : réapplique
            // la base `MAX_HEALTH` de l'attribut (et Health Boost) puis borne
            // les PV restaurés au maximum effectif.
            self.sync_player_max_health();
            self.player_health.health = self
                .player_health
                .health
                .clamp(0.0, self.player_health.max_health());
            self.player_health
                .food
                .set_food_level(player_save.food.food_level);
            self.player_health
                .food
                .set_saturation(player_save.food.saturation);
            self.player_health
                .food
                .set_exhaustion(player_save.food.exhaustion);
            self.player_health
                .food
                .set_tick_timer(player_save.food.tick_timer);
            self.player_health
                .food
                .set_last_food_level(player_save.food.last_food_level);
            self.worlds.shoulder_left = player_save
                .shoulder_left
                .as_ref()
                .map(crate::entity::shoulder::ShoulderParrot::from_saved);
            self.worlds.shoulder_right = player_save
                .shoulder_right
                .as_ref()
                .map(crate::entity::shoulder::ShoulderParrot::from_saved);
            if let Ok(mut world) = self.world.lock() {
                world.local_player.tracker = player_save.warden_spawn_tracker;
            }
            self.worlds.last_death_location = player_save
                .last_death_location
                .as_ref()
                .map(|p| (p.dimension.clone(), [p.x, p.y, p.z]));
            self.inventory.restore_from_saved(&player_save.inventory);
            // Curseur d'une fenêtre ouverte à la sauvegarde : replacé dans la
            // fenêtre si elle est encore ouverte, sinon dans le premier
            // emplacement libre de l'inventaire (écart documenté).
            if let Some(cursor) = &player_save.inventory.cursor {
                let stack = cursor.clone().to_stack();
                if !stack.is_empty() {
                    let meta = cursor.to_meta().filter(|meta| !meta.is_empty());
                    if let Some(container) = &mut self.container {
                        container.cursor = stack;
                        container.cursor_meta = meta;
                    } else {
                        let _ = self.inventory.add_stack_with_meta_remainder(stack, meta);
                    }
                }
            }
        }
        // Vie, faim, inventaire et orientation du joueur Java (après les
        // remises à zéro ci-dessus, sinon elles seraient écrasées). On garde
        // aussi l'inventaire d'origine pour préserver le NBT des piles
        // inchangées à l'export.
        self.java_player_source = java_player.clone();
        self.java_entity_raw = java_entities
            .iter()
            .filter(|entity| {
                entity.id == "minecraft:item"
                    || crate::entity::registry::MobKind::from_name(&entity.id).is_some()
            })
            .filter_map(|entity| entity.uuid.map(|uuid| (uuid, entity.raw.clone())))
            .collect();
        if let Some(player) = &java_player {
            self.apply_java_player(player);
        }
        // Entités sauvegardées du monde Java (mobs/items), déjà filtrées aux
        // chunks chargés par `load_java_overworld`. Après les `clear()` pour
        // que les items importés ne soient pas effacés par le nouveau monde.
        if !java_entities.is_empty() {
            self.spawn_java_entities(&java_entities);
        }
        // Entités/objets repères des structures des chunks générés
        // (sorcière/chat, illagers, shulkers, gardiens, élytre) et entités des
        // templates (villageois/animaux réels) — avant les villageois
        // heuristiques de repli pour éviter les doublons.
        self.spawn_pending_structure_entities();
        // Villages natifs des chunks initiaux (Overworld) : les starts ont été
        // mis en attente par `World::get_or_create_chunk`. Les villageois sont
        // instanciés ici (persistants, cf. `app/mobs.rs`).
        self.spawn_pending_village_villagers();
        self.game_state = GameState::Playing;
        self.grab_mouse();
    }

    /// Voyage inter-dimensions (`PortalForcer`) : si le joueur est dans un bloc
    /// de portail, sauvegarde la dimension courante, lance en **arrière-plan**
    /// le chargement de la dimension d'arrivée puis affiche l'écran
    /// `multiplayer.downloadingTerrain` (`ReceivingLevelScreen`). Renvoie
    /// `true` si le voyage a démarré (l'appelant interrompt le tick en cours) ;
    /// l'installation réelle a lieu dans [`Self::finish_portal_load`] quand le
    /// worker a terminé, sans gel du thread de rendu.
    pub fn try_portal_travel(&mut self) -> bool {
        use crate::world::gen::dimension::Dimension;

        // `Entity.processPortalCooldown()` : le délai de 300 ticks est décompté
        // **chaque tick**, même hors portail. Sans ce tick le cooldown posé au
        // voyage ne retomberait jamais à zéro et le joueur ne pourrait plus
        // repasser un portail de la session.
        self.portal_state.tick();

        // 1. Le joueur est-il dans un portail ? (verrou bref). Deux blocs :
        // `nether_portal` (cadre d'obsidienne, Overworld ↔ Nether) et
        // `end_portal` (portail de sortie de l'End → Overworld).
        let (pos, from_dim, in_end_portal) = {
            let Ok(world) = self.world.lock() else {
                return false;
            };
            let Some(player) = &self.player else {
                return false;
            };
            let nether_portal = player.is_in_portal(&world);
            let aabb = player.aabb();
            let end_portal = crate::world::block::portal::is_in_end_portal(
                &world,
                (aabb.min.x as f64, aabb.min.y as f64, aabb.min.z as f64),
                (aabb.max.x as f64, aabb.max.y as f64, aabb.max.z as f64),
            );
            if !nether_portal && !end_portal {
                return false;
            }
            (player.position, world.dimension, end_portal)
        };
        // Dans l'End, seul le bloc `end_portal` (portail de sortie) fait
        // voyager : un portail d'obsidienne construit sur place ne mène nulle
        // part (Vanilla `Entity.findDimensionEntryPoint`).
        if from_dim == Dimension::End && !in_end_portal {
            return false;
        }
        if self.portal_state.in_cooldown() || self.worlds.loading.is_some() {
            return false;
        }

        // 2. Sauvegarde de la dimension courante avant de changer.
        self.save_world();

        // 3. Chargement (asynchrone) de la dimension d'arrivée. Le **type de
        // bloc** traversé décide de la destination : `end_portal` → End (depuis
        // l'Overworld ou le Nether) / Overworld (sortie du podium) ; portail
        // d'obsidienne → Overworld ↔ Nether (`PortalForcer`).
        let Some(target_dim) = from_dim.portal_destination_for(in_end_portal) else {
            return false;
        };
        // `world_saves` contient aussi les mondes Java ouverts hors `saves/`
        // (`MC_OPEN_WORLD`) ; `saves::list()` reste le repli.
        let Some(save) = self
            .world_saves
            .iter()
            .find(|s| Some(&s.dir) == self.world_dir.as_ref())
            .cloned()
            .or_else(|| {
                saves::list()
                    .into_iter()
                    .find(|s| Some(&s.dir) == self.world_dir.as_ref())
            })
        else {
            return false;
        };
        let rx = App::spawn_world_load_key(
            save,
            crate::world::dimension_key::DimensionKey::from_builtin(target_dim),
            self.render_distance,
        );
        self.worlds.portal_load = Some(crate::PortalLoad {
            target_dim,
            from_dim,
            in_end_portal,
            pos: Point3::new(pos.x as f64, pos.y as f64, pos.z as f64),
        });
        self.worlds.loading = Some(WorldLoadState {
            rx,
            origin: GameState::Playing,
            title: crate::ui::lang_or("multiplayer.downloadingTerrain", "Loading terrain..."),
            started: Instant::now(),
        });
        self.release_mouse();
        true
    }

    /// Installe la dimension d'arrivée d'un portail une fois son chargement
    /// terminé (worker en arrière-plan) : portail de sortie, téléportation,
    /// remise à zéro de l'état dynamique, block entities/entités de la
    /// dimension et progression du joueur.
    pub fn finish_portal_load(&mut self, loaded: LoadedWorld, portal: crate::PortalLoad) -> bool {
        use crate::world::gen::dimension::Dimension;
        if let Some(error) = loaded.java_error {
            eprintln!("[JAVA] import impossible : {error}");
            self.chat_messages
                .push(chatscreen::ChatLine::system(format!(
                    "Import Java impossible : {error}"
                )));
            return false;
        }
        let mut to_world = loaded.world;
        // Barres de boss personnalisées : état du monde (non propre à la
        // dimension) restauré depuis la sauvegarde en cours.
        {
            let local_uuid = self
                .java_player_source
                .as_ref()
                .and_then(|p| p.uuid);
            let mut bars = crate::world::bossbar::CustomBossBars::new();
            for saved_bar in &loaded.save.custom_bossbars {
                bars.insert_restored(saved_bar.to_custom(local_uuid, &self.player_name));
            }
            to_world.custom_bossbars = bars;
        }

        // 4. Portail d'arrivée : le plus proche, sinon créé
        // (`ServerPlayer.getExitPortal`). Sortie de l'End : le joueur
        // réapparaît au **spawn du monde** d'arrivée
        // (`Entity.findDimensionEntryPoint` End → Overworld :
        // `getHeightmapPos(MOTION_BLOCKING_NO_LEAVES, getSharedSpawnPos())`),
        // soit la position de spawn calculée par `load_dimension_blocking`.
        let travel = {
            let Ok(from_world) = self.world.lock() else {
                return false;
            };
            if portal.from_dim == Dimension::End {
                let spawn_xz = (
                    loaded.spawn_pos.x.floor() as i32,
                    loaded.spawn_pos.z.floor() as i32,
                );
                crate::world::block::portal::end_portal_travel(
                    &mut self.portal_state,
                    &from_world,
                    &mut to_world,
                    spawn_xz,
                )
            } else if portal.in_end_portal {
                // Entrée dans l'End (`EndPortalBlock` d'un stronghold ou d'un
                // monde Java) : `ServerLevel.makeObsidianPlatform` a déjà posé
                // la plateforme au chargement (`load_dimension_blocking`), le
                // joueur apparaît à `END_SPAWN_POINT`, sans portail à
                // chercher ni mise à l'échelle.
                self.portal_state.mark_travelled();
                Some(crate::world::block::portal::PortalTravel {
                    position: loaded.spawn_pos,
                    axis: crate::world::block::portal::PortalAxis::X,
                })
            } else {
                crate::world::block::portal::portal_travel(
                    &mut self.portal_state,
                    &from_world,
                    &mut to_world,
                    (portal.pos.x, portal.pos.y, portal.pos.z),
                )
            }
        };
        let Some(travel) = travel else { return false };

        // 5. Installation de la nouvelle dimension + téléportation.
        let world_arc = Arc::new(Mutex::new(to_world));
        let decorator = crate::world::world::AsyncDecorator::new(world_arc.clone());
        if let Ok(mut w) = world_arc.lock() {
            w.set_async_decoration(true);
        }
        self.mesher = Some(AsyncMesher::new(world_arc.clone()));
        self.decorator = Some(decorator);
        self.world = world_arc;
        // États modifiés de la dimension d'arrivée **réinjectés** : sans cela,
        // le prochain `save_world` écraserait `states.json` avec une carte
        // vide (constructions de la dimension perdues).
        self.adopt_saved_states(&loaded.modified_blocks);
        // État dynamique de la dimension d'arrivée : les boss/raids/véhicules
        // de la dimension quittée ne suivent jamais le joueur.
        self.reset_native_dynamic_state();
        // Block entities : le registre est **global** ; `restore_block_entities`
        // (`import_all`) le remplace intégralement par ceux de la dimension
        // d'arrivée — sinon les coffres d'une dimension fuient dans l'autre et
        // le fichier d'arrivée est écrasé.
        if loaded.save.is_java() {
            // Block entities Java de la dimension d'arrivée (déjà filtrées par
            // `load_java_dimension`), jamais le sidecar JSON natif.
            self.java_block_entity_raw = loaded
                .java_block_entities
                .iter()
                .map(|be| ((be.pos.0, be.pos.1 + 64, be.pos.2), be.raw.clone()))
                .collect();
            self.import_java_block_entities(&loaded.java_block_entities);
        } else {
            self.java_block_entity_raw.clear();
            self.java_entity_raw.clear();
            let entities = saves::load_block_entities_dim(&loaded.save.dir, portal.target_dim);
            self.restore_block_entities(&entities);
        }
        self.items.clear();
        self.mobs.clear();
        if !loaded.save.is_java() {
            let saved_pois = saves::load_pois_dim(&loaded.save.dir, portal.target_dim);
            if let Ok(mut world) = self.world.lock() {
                saves::restore_pois(world.pois_mut(), &saved_pois);
            }
            let native = saves::load_entities_dim(&loaded.save.dir, portal.target_dim);
            self.restore_native_entities(&native);
            // Dimension native déjà visitée/sauvegardée : ne pas rejouer le
            // spawn initial déterministe des chunks préchargés (doublons).
            let entities_file = saves::dimension_path(&loaded.save.dir, portal.target_dim)
                .join("entities.json");
            if entities_file.is_file() {
                if let Ok(mut world) = self.world.lock() {
                    let _ = world.drain_pending_initial_mob_spawns();
                }
            }
        }
        // `Data.DragonFight` d'un monde Java (lecture seule) : état du combat
        // relu à l'entrée dans l'End, sans jamais écrire dans `level.dat`.
        self.install_java_dragon_fight(&loaded.save, portal.target_dim);
        self.java_entity_raw = loaded
            .java_entities
            .iter()
            .filter(|entity| {
                entity.id == "minecraft:item"
                    || crate::entity::registry::MobKind::from_name(&entity.id).is_some()
            })
            .filter_map(|entity| entity.uuid.map(|uuid| (uuid, entity.raw.clone())))
            .collect();
        if !loaded.java_entities.is_empty() {
            self.spawn_java_entities(&loaded.java_entities);
        }
        // L'état redstone vit désormais dans le `World` : le nouveau monde
        // (`world_arc`) repart donc avec un réseau neuf, rien à réinitialiser
        // ici.
        if let Some(player) = &mut self.player {
            player.position = travel.position;
            // Changement de dimension (`ServerPlayer.changeDimension`) :
            // `setOldPosAndRot`, aucune interpolation à travers le monde.
            player.snap_render_state();
            player.velocity = cgmath::Vector3::new(0.0, 0.0, 0.0);
        }
        // `ServerPlayer.changeDimension` → `ClientboundLevelEventPacket(1032)` :
        // ambiance locale `block.portal.travel` au point d'arrivée.
        if let Some(a) = &mut self.audio {
            a.play_at(
                crate::audio::SoundEvent::PortalTravel,
                [
                    travel.position.x,
                    travel.position.y + 0.8,
                    travel.position.z,
                ],
            );
        }
        // `changed_dimension` (Vanilla `ServerPlayer.changeDimension` →
        // `CriteriaTriggers.CHANGED_DIMENSION`) : une seule fois par voyage
        // réussi, la progression Java (`worlds.java_advancements`) suit
        // immédiatement.
        self.advancement_dimension_changed(portal.target_dim.dir_name());
        // Monde natif : la dimension et la position d'arrivée sont écrites
        // tout de suite dans `player.json`/`progress.json` (sinon un crash
        // avant la prochaine sauvegarde rouvrirait l'ancienne dimension avec
        // la position pré-voyage). Jamais pour un monde Java (lecture seule).
        if !loaded.save.is_java() {
            let root = saves::save_source_path(&loaded.save);
            self.write_native_player_progress(&root);
        }
        // Upload GPU de la dimension d'arrivée + libération des meshes CPU
        // (même chemin que `finish_world_load`).
        // Même politique que `finish_world_load` : upload par frame, sous
        // budget, pour ne pas refaire un pic mémoire lors d'un portail.
        true
    }

    /// Installe `Data.DragonFight` d'un `level.dat` Java dans l'End.
    ///
    /// Les mondes Java sont **lecture seule** : cette fonction ne fait que
    /// lire le compound Vanilla (`DragonKilled`, `PreviouslyKilled`,
    /// `DragonUUID`, `Gateways`, `ExitPortalLocation`) et les entités
    /// `minecraft:end_crystal` importées de `DIM1/entities`
    /// (`load_java_dragon_fight`). Les cristaux viennent des entités quand il y
    /// en a (un cristal de pilier détruit est donc absent) ; sans aucune
    /// entité cristal, `load_java_dragon_fight` replie sur les piliers de la
    /// graine (compatibilité).
    fn install_java_dragon_fight(&mut self, save: &saves::WorldSave, dimension: Dimension) {
        if !save.is_java() || dimension != Dimension::End {
            return;
        }
        let root = if save.path.as_os_str().is_empty() {
            saves::world_path(&save.dir)
        } else {
            save.path.clone()
        };
        if let Some(saved) = saves::load_java_dragon_fight(&root, save.seed) {
            self.worlds.end_fight = Some(saved.to_fight());
        }
    }

    /// Réinjecte les **états** modifiés d'une dimension dans la carte en
    /// mémoire (`modified_blocks`).
    ///
    /// `save_world` réécrit `states.json` **en entier** : repartir d'une carte
    /// vide (chargement de monde, voyage de portail) effacerait au prochain
    /// enregistrement les constructions déjà sauvegardées de la dimension.
    fn adopt_saved_states(&mut self, states: &[[i64; 4]]) {
        self.modified_blocks = states
            .iter()
            .map(|&[x, y, z, state]| ((x as i32, y as i32, z as i32), state as u16))
            .collect();
    }

    /// Sauvegarde les **états** de bloc modifiés du monde courant sur disque,
    /// **dans la dimension du monde chargé** (P7) : Overworld → `states.json`
    /// racine (compatibilité), Nether → `dimensions/nether/states.json`.
    ///
    /// Format 2 (`states.json`) : les **orientations** (escaliers, dalles,
    /// portes…) et niveaux de fluide sont écrits tels quels.
    ///
    /// Le **mode de jeu courant** est réécrit dans `level.json` (comme la
    /// sauvegarde Vanilla du `ServerLevel`) : `/gamemode` survit à la session.
    pub fn save_world(&mut self) {
        let Some(dir) = self.world_dir.clone() else {
            return;
        };
        // Monde Java : lecture seule. Ne jamais écrire de `states.json` /
        // `block_entities.json` / `level.json` dans le monde importé.
        // Les cartes (`data/map_*.dat`) sont chargées à l'ouverture mais **ne
        // sont jamais réécrites** : `MapRegistry::save_world_maps` n'est
        // appelé que dans la branche native ci-dessous (`return` plus bas).
        let is_java = self.world_saves.iter().any(|s| s.dir == dir && s.is_java())
            || saves::is_java_world(&dir);
        if is_java {
            let dimension_key = self
                .world
                .lock()
                .ok()
                .map(|world| world.dimension_key)
                .unwrap_or(crate::world::dimension_key::DimensionKey::OVERWORLD);
            // Monde Java sous `./saves` : sauvegarde en place avec backup zip
            // obligatoire. Hors de `saves` (corpus, import direct) et pour une
            // dimension custom (**export-only**), on se contente d'un export
            // séparé pour ne jamais écrire la source.
            let source = self
                .world_saves
                .iter()
                .find(|s| s.dir == dir)
                .map(saves::save_source_path)
                .unwrap_or_else(|| saves::world_path(&dir));
            if !dimension_key.builtin()
                && saves::is_under_saves(&source)
                && source.join("level.dat").is_file()
            {
                self.chat_messages.push(chatscreen::ChatLine::system(format!(
                    "Dimension custom {dimension_key} : export uniquement (aucune sauvegarde en place)"
                )));
            } else if saves::is_under_saves(&source) && source.join("level.dat").is_file() {
                match self.save_java_in_place() {
                    Ok((count, backup)) => {
                        self.chat_messages
                            .push(chatscreen::ChatLine::system(format!(
                                "Monde Java sauvegardé ({} bloc(s)) — backup : {}",
                                count,
                                backup.display()
                            )));
                    }
                    Err(e) => self
                        .chat_messages
                        .push(chatscreen::ChatLine::system(format!(
                            "Sauvegarde Java impossible : {e}"
                        ))),
                }
                return;
            }

            // Export M3 : copie séparée, jamais d'écriture dans le monde
            // source. On remplace l'export précédent de façon atomique
            // (dossier temporaire → rename) pour ne pas accumuler 18 Mo.
            let backups = saves::backups_root();
            // Les builtins gardent le nom d'export historique ; une dimension
            // custom ajoute sa clé (les exports de dimensions ne s'écrasent
            // pas entre eux).
            let export_name = if dimension_key.builtin() {
                format!("{dir}_rustexport")
            } else {
                format!(
                    "{dir}_rustexport_{}",
                    dimension_key.as_str().replace([':', '/'], "_")
                )
            };
            let out = backups.join(&export_name);
            let tmp = backups.join(format!("{export_name}_tmp"));
            let _ = std::fs::remove_dir_all(&tmp);
            match self.export_java_world(&tmp) {
                Ok(count) => {
                    if out.exists() {
                        let _ = std::fs::remove_dir_all(&out);
                    }
                    match std::fs::rename(&tmp, &out) {
                        Ok(()) => self
                            .chat_messages
                            .push(chatscreen::ChatLine::system(format!(
                                "Monde Java exporté : {} ({} bloc(s) modifié(s))",
                                out.display(),
                                count
                            ))),
                        Err(e) => {
                            let _ = std::fs::remove_dir_all(&tmp);
                            self.chat_messages
                                .push(chatscreen::ChatLine::system(format!(
                                    "Export Java impossible : {e}"
                                )));
                        }
                    }
                }
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&tmp);
                    self.chat_messages
                        .push(chatscreen::ChatLine::system(format!(
                            "Export Java impossible : {e}"
                        )));
                }
            }
            return;
        }
        let dimension = match self.world.lock() {
            Ok(world) => world.dimension,
            Err(_) => return,
        };
        let mut states: Vec<[i64; 4]> = self
            .modified_blocks
            .iter()
            .map(|(&(x, y, z), &state)| [x as i64, y as i64, z as i64, state as i64])
            .collect();
        states.sort();
        saves::write_states_dim(&dir, dimension, &states);
        // Cache de lumière de la dimension : valide tant que les états et le
        // level ne changent pas (empreinte identique à celle du chargement).
        if let Some(entry) = saves::list().into_iter().find(|s| s.dir == dir) {
            let fp = saves::light_cache_fingerprint(
                entry.seed,
                entry.world_type,
                entry.generate_structures,
                dimension,
                &states,
            );
            if let Ok(world) = self.world.lock() {
                let _ = world.write_light_cache(&dir, dimension, fp);
            }
        }
        // Block entities (coffres, hoppers, fourneaux, boîtes de shulker) :
        // contenu + compteurs.
        let entities = self.block_entities_snapshot();
        saves::write_block_entities_dim(&dir, dimension, &entities);
        // Coffres de l'Ender par joueur (indépendants de la dimension) : une
        // fenêtre ouverte porte l'état vivant, on le replie avant l'écriture.
        if let Some(c) = &self.container {
            if let (Some(player), Some(state)) = (c.ender_player, c.ender.as_ref()) {
                self.ender_chests.store(player, state.clone());
            }
        }
        let ender_root = saves::world_path(&dir);
        if let Err(e) =
            crate::world::block_entity::ender_chest::write_native(&ender_root, &self.ender_chests)
        {
            eprintln!("[ENDER] sauvegarde impossible : {e}");
        }
        // Entités dynamiques natives (mobs/items/véhicules/boss/raids/pêche)
        // et POI : jamais écrits pour un monde Java (retour plus haut).
        let native = self.native_entities_snapshot();
        saves::write_entities_dim(&dir, dimension, &native);
        let pois = self
            .world
            .lock()
            .map(|world| saves::snapshot_pois(world.pois()))
            .unwrap_or_default();
        saves::write_pois_dim(&dir, dimension, &pois);
        // Cartes remplies : `data/map_<id>.dat` + `data/idcounts.dat` (format
        // Java `MapItemSavedData.save` / `MapIndex`). Un monde Java ne passe
        // jamais ici : sa branche ci-dessus retourne avant (lecture seule).
        let map_root = self
            .world_saves
            .iter()
            .find(|s| s.dir == dir)
            .map(|s| s.path.clone())
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| saves::world_path(&dir));
        match crate::world::map::save_world_maps(&map_root) {
            Ok(count) if count > 0 => {
                eprintln!("[CARTES] {count} carte(s) sauvegardée(s) dans {}", map_root.display());
            }
            Ok(_) => {}
            Err(e) => eprintln!("[CARTES] sauvegarde impossible : {e}"),
        }
        // `level.json` : mode de jeu courant persisté (`game_mode` de
        // `level.dat`). Le monde peut ne plus être listé (dossier supprimé
        // entre-temps) : on n'écrit alors rien.
        if let Some(mut save) = saves::list().into_iter().find(|s| s.dir == dir) {
            let index = self.game_mode.index() as usize;
            let mut changed = false;
            if save.game_mode != index {
                save.game_mode = index;
                changed = true;
            }
            // Bordure du monde (`WorldBorder.Settings.write`) : taille
            // interpolée et durée restante persistées à la fermeture.
            let border = self
                .world_border
                .settings(crate::world::world_border::now_ms());
            if save.border != border {
                save.border = border;
                changed = true;
            }
            if save.data_packs != self.worlds.data_packs {
                save.data_packs = self.worlds.data_packs.clone();
                changed = true;
            }
            // Heure, météo et point de spawn (`PrimaryLevelData`) : persistés à
            // la fermeture / sortie de dimension.
            if save.world_time != self.world_time {
                save.world_time = self.world_time;
                changed = true;
            }
            let weather = self.weather.min(2);
            if save.weather != weather {
                save.weather = weather;
                changed = true;
            }
            if save.weather_time != self.weather_time {
                save.weather_time = self.weather_time;
                changed = true;
            }
            let spawn = [self.spawn_pos.x, self.spawn_pos.y, self.spawn_pos.z];
            if save.spawn != Some(spawn) {
                save.spawn = Some(spawn);
                changed = true;
            }
            // Barres de boss personnalisées (`CustomBossEvents.save`) : état
            // runtime sérialisé en JSON natif.
            let bossbars: Vec<saves::SavedBossBar> = self
                .world
                .lock()
                .map(|w| {
                    w.custom_bossbars
                        .iter()
                        .map(saves::SavedBossBar::from_custom)
                        .collect()
                })
                .unwrap_or_default();
            if save.custom_bossbars != bossbars {
                save.custom_bossbars = bossbars;
                changed = true;
            }
            if changed {
                let _ = saves::write(&save);
            }
            if let Some(entry) = self.world_saves.iter_mut().find(|w| w.dir == dir) {
                entry.game_mode = index;
                entry.border = save.border;
                entry.data_packs = save.data_packs.clone();
                entry.world_time = save.world_time;
                entry.weather = save.weather;
                entry.weather_time = save.weather_time;
                entry.spawn = save.spawn;
                entry.custom_bossbars = save.custom_bossbars.clone();
            }
        }
        // État joueur et progression (`player.json` / `progress.json`) : monde
        // natif uniquement (la branche Java a retourné plus haut).
        self.write_native_player_progress(&map_root);
    }

    /// Lignes de l'écran Statistiques selon l'onglet actif (General/Items/Mobs) :
    ///   · General : stats custom `lang` triées alphabétiquement (Vanilla) ;
    ///   · Items : tout le registre d'items (icône + compteur d'obtention) ;
    ///   · Mobs : registre des mobs (compteur de tués).
    /// Cf. [`statistics::general_rows`], [`statistics::item_rows`] et
    /// [`statistics::mob_rows`].
    pub fn stats_rows(&self) -> Vec<statistics::StatsEntryRow> {
        // Monde Java : les trois onglets Vanilla lisent les compteurs importés
        // (General = custom, Items = picked/crafted/used/mined/broken,
        // Mobs = killed/killed_by) au lieu des compteurs moteur.
        let stats = statistics::snapshot();
        statistics::rows_for_tab(self.stats_tab, &stats, self.worlds.java_stats.as_ref())
    }

    /// Nombre de lignes **visibles** de l'onglet actif, en tenant compte des
    /// stats Java (utilisé par la molette / `getMaxScroll`). Items et Mobs ne
    /// comptent que les entrées à compteur non nul.
    pub fn stats_row_count(&self) -> usize {
        statistics::visible_row_count_for_tab(
            self.stats_tab,
            &statistics::snapshot(),
            self.worlds.java_stats.as_ref(),
        )
    }

    /// Molette de l'écran Statistiques (`AbstractSelectionList.mouseScrolled`) :
    /// `scroll -= wheel · itemHeight / 2`, borné à `getMaxScroll` de l'onglet
    /// actif. À câbler dans `app/frame.rs` (fichier d'un autre agent) :
    ///
    /// ```ignore
    /// if self.game_state == GameState::Statistics {
    ///     let scroll = self.input_state.consume_scroll();
    ///     if scroll != 0.0 {
    ///         let (sw, sh) = self.renderer.as_ref().map(|r| r.screen_size()).unwrap_or((1280, 720));
    ///         let scale = menu::gui_scale(sw, sh);
    ///         self.statistics_scroll_wheel(scroll, sh as f32 / scale);
    ///     }
    /// }
    /// ```
    pub fn statistics_scroll_wheel(&mut self, wheel: f32, gh: f32) {
        let rows = self.stats_row_count();
        let height = statistics::row_height(self.stats_tab);
        let max = statistics::max_scroll_for(rows, gh, height);
        self.stats_scroll =
            (self.stats_scroll - wheel as f64 * height as f64 / 2.0).clamp(0.0, max);
    }

    /// Un pas par frame des statistiques (appelé par `app/gui.rs::build_gui`) :
    ///   · **morts** : transition `dead` faux → vrai (`/kill` de `commands.rs`,
    ///     hors périmètre) → `minecraft:deaths` ;
    ///   · **crafts** : un conteneur ouvert (`Inventory`/`Crafting`) est observé
    ///     chaque frame ; quand le total (curseur + inventaire) de l'item
    ///     résultat augmente du nombre d'exemplaires affiché, le slot de
    ///     résultat a été prélevé (`ResultSlot.onTake`) → `minecraft:crafted`
    ///     (détection nécessaire : `app/containers.rs` n'est pas modifiable ici).
    pub fn update_statistics_frame(&mut self) {
        let dead = self.dead;
        let mut stats = statistics::stats();
        stats.note_death(dead);
        if let Some(c) = &self.container {
            let inv = &self.inventory;
            stats.observe_container(c.kind, c.result, |s| container_total(s, c, inv));
        } else {
            stats.clear_craft_watch();
        }
    }

    /// Hook « mob tué » pour `app/mobs.rs` (fichier d'un autre agent) : à
    /// appeler au retrait d'un mob mort, avec son `kind` (`minecraft:killed`).
    pub fn stat_mob_kill(&mut self, kind: entity::registry::MobKind) {
        statistics::stats().add_mob_kill(kind);
    }

    /// Hook « dégâts subis » pour `app/frame.rs` (fichier d'un autre agent) :
    /// à appeler avec la somme retournée par `update_mobs` (`minecraft:damage_taken`).
    pub fn stat_damage_taken(&mut self, amount: f32) {
        statistics::stats().add_damage_taken(amount);
    }

    /// Hook « dégâts infligés » (attaque joueur — inexistante aujourd'hui) :
    /// `minecraft:damage_dealt`.
    pub fn stat_damage_dealt(&mut self, amount: f32) {
        statistics::stats().add_damage_dealt(amount);
    }

    /// Hook « animal né » pour `app/mobs.rs` (élevage P5c) :
    /// `minecraft:animals_bred`.
    pub fn stat_animal_bred(&mut self) {
        statistics::stats().add_animal_bred();
    }

    /// Hook « résultat de craft prélevé » pour `app/containers.rs` (fichier d'un
    /// autre agent), en complément de la détection par frame : à appeler après
    /// un clic/transfert du slot `SlotRef::Result` avec l'id et la quantité du
    /// résultat (`minecraft:crafted`).
    pub fn stat_craft_taken(&mut self, id: u16, count: u32) {
        statistics::stats().add_craft(id, count);
    }
}

/// Total « curseur + inventaire » (piles de blocs) d'un id d'item — base de la
/// détection de craft de [`App::update_statistics_frame`] : un prélèvement du
/// slot de résultat ajoute la quantité du résultat à ce total.
fn container_total(stack: crate::inventory::ItemStack, c: &Container, inv: &Inventory) -> u64 {
    let mut n = if !c.cursor.is_empty() && c.cursor.same_kind(stack) {
        c.cursor.count as u64
    } else {
        0
    };
    for s in inv.slots.iter() {
        if !s.is_empty() && s.same_kind(stack) {
            n += s.count as u64;
        }
    }
    n
}

/// Génère et maille un monde **hors du thread principal** (reprend l'ancien
/// `start_world` synchrone, moins l'installation GPU) :
///   1. chunks initiaux 5×5 (worldgen Vanilla, ou couches superflat) ;
///   2. blocs modifiés sauvegardés (`states.json`) rejoués ;
///   3. maillage initial avec bordures inter-chunks (comme le démarrage) ;
///   4. position de spawn (`Climate.SpawnFinder`, ou (0,0) pour le plat).
///
/// Le générateur worldgen est chargé dans le cache **thread-local** du worker :
/// le thread principal ne paie plus cette initialisation (~0,65 s mesuré).
pub fn load_world_blocking(save: saves::WorldSave, render_distance: i32) -> LoadedWorld {
    load_dimension_blocking(
        save,
        crate::world::gen::dimension::Dimension::Overworld,
        render_distance,
    )
}

/// Charge un monde dans une dimension.
///
/// - **Overworld d'un monde Java** (`format == Java`) : import Anvil en lecture
///   seule (chunks `full`, lumière, position du joueur) ;
/// - sinon : worldgen natif, comportement historique.
///
/// Un échec d'import Java retombe sur le worldgen (le monde reste jouable).
pub fn load_dimension_blocking(
    save: saves::WorldSave,
    dimension: crate::world::gen::dimension::Dimension,
    render_distance: i32,
) -> LoadedWorld {
    load_dimension_key_blocking(
        save,
        crate::world::dimension_key::DimensionKey::from_builtin(dimension),
        render_distance,
    )
}

/// Charge un monde dans une **clé de dimension** arbitraire.
///
/// Une clé custom n'existe que pour les mondes Java : elle est importée en
/// lecture seule (`dimensions/<ns>/<path>/region`) et les chunks absents
/// restent vides. Toute autre combinaison renvoie `java_error`.
pub fn load_dimension_key_blocking(
    save: saves::WorldSave,
    key: crate::world::dimension_key::DimensionKey,
    render_distance: i32,
) -> LoadedWorld {
    let dimension = key.builtin_dim().unwrap_or(Dimension::Overworld);
    if save.format == saves::WorldFormat::Java {
        match load_java_dimension_key(save.clone(), key, render_distance) {
            Ok(loaded) => return loaded,
            Err(e) => {
                // Ne jamais générer un monde natif à la place d'un monde Java
                // (il serait ensuite sauvegardé dans la source Java).
                eprintln!("[JAVA] import impossible : {e}");
                let mut world = World::with_seed_and_dimension_key_i64(save.seed, key);
                world.render_distance = render_distance;
                return LoadedWorld {
                    save,
                    world,
                    modified_blocks: Vec::new(),
                    spawn_pos: Point3::new(0.5, 128.0, 0.5),
                    java_entities: Vec::new(),
                    java_player: None,
                    java_block_entities: Vec::new(),
                    java_error: Some(e),
                };
            }
        }
    }
    if !key.builtin() {
        let mut world = World::with_seed_and_dimension_key_i64(save.seed, key);
        world.render_distance = render_distance;
        return LoadedWorld {
            save,
            world,
            modified_blocks: Vec::new(),
            spawn_pos: Point3::new(0.5, 128.0, 0.5),
            java_entities: Vec::new(),
            java_player: None,
            java_block_entities: Vec::new(),
            java_error: Some(
                "une dimension custom est réservée aux mondes Java (import Anvil)".to_string(),
            ),
        };
    }
    let mut loaded = load_native_dimension_blocking(save, dimension, render_distance);
    // Data packs du monde : fonctions `.mcfunction` et tags (les recettes et
    // tables de butin sont déjà appliquées par `minecraft_data`). Filtre
    // selon `DataPacks.Enabled` (`save.data_packs`, `level.json`).
    let world_dir = loaded.save.path.clone();
    let enabled_packs = loaded.save.data_packs.clone();
    loaded
        .world
        .load_world_data_packs_selected(&world_dir, &enabled_packs);
    loaded
}

/// Import d'une dimension Java par clé (builtin ou custom).
fn load_java_dimension_key(
    mut save: saves::WorldSave,
    key: crate::world::dimension_key::DimensionKey,
    render_distance: i32,
) -> Result<LoadedWorld, String> {
    use crate::world::gen::dimension::Dimension;
    use crate::world::mesher::GreedyMesh;
    use crate::world::world::{SectionKey, SECTION_COUNT};
    let dimension = key.builtin_dim().unwrap_or(Dimension::Overworld);
    let path = if save.path.as_os_str().is_empty() {
        saves::world_path(&save.dir)
    } else {
        save.path.clone()
    };
    let java = crate::world::java::JavaWorld::open(&path)?;
    // Une clé custom doit être déclarée par le monde (datapack) et son type
    // doit tenir dans le stockage moteur.
    let info = if key.builtin() {
        java.dimension_info(key)
    } else {
        java.dimension_info(key).filter(|info| !info.builtin)
    };
    let dimension_type = info
        .as_ref()
        .map(|info| info.dimension_type.clone())
        .ok_or_else(|| format!("dimension inconnue ou hors bornes : {key}"))?;
    let level = java.level.clone();
    save.seed = level.seed;
    save.game_mode = level.game_mode as usize;
    save.difficulty = level.difficulty as usize;
    save.allow_cheats = level.allow_commands;
    save.world_type = level.world_type;
    save.data_version = level.data_version;
    save.path = path;
    save.format = saves::WorldFormat::Java;
    // `generateStructures` du `level.dat` : les chunks générés à la bordure du
    // monde importé doivent respecter le réglage (les chunks Anvil existants
    // restent tels quels).
    crate::world::gen::chunk_gen::set_generate_structures(
        save.seed,
        dimension,
        save.generate_structures,
    );

    let java_entities = java.spawnable_entities_by_key(key);
    let java_player = java.player.clone();
    let java_block_entities = java.all_block_entities_by_key(key);
    let mut world = World::with_seed_and_dimension_key_i64(level.seed, key);
    world.render_distance = render_distance;
    world.java_world = Some(Arc::new(java));

    // Position du joueur si elle est dans cette dimension ; sinon spawn par
    // défaut de la dimension. `playerdata/<uuid>.dat` est prioritaire.
    let player_dim = level.player_dimension.as_deref();
    let player_matches = if let Some(builtin) = key.builtin_dim() {
        match builtin {
            Dimension::Overworld => {
                player_dim.is_none() || player_dim == Some("minecraft:overworld")
            }
            Dimension::Nether => player_dim == Some("minecraft:the_nether"),
            Dimension::End => player_dim == Some("minecraft:the_end"),
        }
    } else {
        player_dim == Some(key.as_str())
    };
    let saved_pos = if player_matches {
        java_player.as_ref().map(|p| p.pos).or(level.player_pos)
    } else {
        None
    };
    // Bornes de stockage de la dimension (`DimensionType`) en coordonnées
    // moteur (`y_monde + 64`).
    let min_engine = dimension_type.min_y + 64;
    let max_engine = dimension_type.min_y + dimension_type.height - 1 + 64;
    let (sx, sy, sz) = match saved_pos {
        Some(pos) => (pos.x, pos.y, pos.z),
        None => match key.builtin_dim() {
            Some(Dimension::Overworld) => level
                .spawn
                .map(|(x, y, z)| (x as f32 + 0.5, (y + 64) as f32, z as f32 + 0.5))
                .unwrap_or((0.5, 128.0, 0.5)),
            // Le portail remplace cette position par le portail de sortie.
            Some(Dimension::Nether) => (0.5, 128.0, 0.5),
            Some(Dimension::End) => (100.5, 114.0, 0.5),
            // Custom : centre horizontal, milieu de la hauteur déclarée.
            None => (
                0.5,
                ((dimension_type.min_y + dimension_type.height / 2) + 64) as f32,
                0.5,
            ),
        },
    };
    // Clamp dans le stockage Java de la dimension, puis dans le chunk moteur.
    let sy = sy.clamp(
        min_engine.max(0) as f32,
        max_engine.min(CHUNK_SIZE_Y as i32 - 1) as f32,
    );
    let spawn_pos = Point3::new(sx, sy, sz);
    let pcx = (sx / CHUNK_SIZE_X as f32).floor() as i32;
    let pcz = (sz / CHUNK_SIZE_Z as f32).floor() as i32;
    for cx in (pcx - render_distance)..=(pcx + render_distance) {
        for cz in (pcz - render_distance)..=(pcz + render_distance) {
            world.get_or_create_chunk(cx, cz);
        }
    }
    world.flush_light();
    mesh_initial_chunks(&mut world);

    // Ticks planifiés Java (M2) : les `block_ticks`/`fluid_ticks` des chunks
    // importés (données Java brutes attachées par `load_chunk`) sont injectés
    // dans la file unifiée du monde. L'horloge moteur n'a pas de game time :
    // origine 0, cf. `world::java_runtime`. Les chunks générés à la bordure
    // (sans données Java) ne sont pas concernés ; le monde natif non plus.
    let java_schedule = crate::world::java_runtime::schedule_java_ticks(&mut world);
    crate::vlog!(
        "[JAVA] ticks planifiés : {} (blocs {}, fluides {}), duplicats {}, inconnus {}",
        java_schedule.scheduled,
        java_schedule.block,
        java_schedule.fluid,
        java_schedule.skipped_duplicate,
        java_schedule.skipped_unknown
    );

    // Les entités Java sont filtrées à un rayon de 20 chunks autour du joueur
    // (le reste du monde est chargé par `update_around_player` juste après ;
    // les mobs trop loin sont déséspawn par l'IA, les items restent locaux).
    const JAVA_ENTITY_RADIUS: i32 = 20;
    let java_entities: Vec<_> = java_entities
        .into_iter()
        .filter(|e| {
            let cx = (e.pos.x / CHUNK_SIZE_X as f32).floor() as i32;
            let cz = (e.pos.z / CHUNK_SIZE_Z as f32).floor() as i32;
            (cx - pcx).abs() <= JAVA_ENTITY_RADIUS && (cz - pcz).abs() <= JAVA_ENTITY_RADIUS
        })
        .collect();
    crate::vlog!(
        "[JAVA] entités retenues (rayon {JAVA_ENTITY_RADIUS}) : {}",
        java_entities.len()
    );

    Ok(LoadedWorld {
        save,
        world,
        modified_blocks: Vec::new(),
        spawn_pos,
        java_entities,
        java_player,
        java_block_entities,
        java_error: None,
    })
}

/// Comme [`load_world_blocking`], pour une **dimension** donnée (P7/P8) : le
/// Nether se charge depuis `saves/<monde>/dimensions/nether/` et son spawn est
/// cherché dans une poche d'air sous le toit de bedrock (`nether_spawn_height`) ;
/// l'**End** se charge depuis `saves/<monde>/dimensions/end/`, pose la
/// plateforme d'obsidienne d'arrivée (`END_SPAWN_POINT` = (100, 50, 0), comme
/// `ServerLevel.makeObsidianPlatform`) et y place le joueur.
/// Adaptateur `BonusChestLevel` sur un `World` jouable au chargement d'un
/// monde neuf : hauteur `MOTION_BLOCKING_NO_LEAVES` pré-calculée sur le chunk
/// de spawn, lectures/écritures par les accesseurs d'état du monde, et traçage
/// des écritures pour les ajouter aux états modifiés persistés (`states.json`).
struct BonusChestWorld<'a> {
    world: &'a mut World,
    heights: [i32; 256],
    writes: Vec<[i64; 4]>,
}

impl<'a> BonusChestWorld<'a> {
    fn new(world: &'a mut World, key: (i32, i32)) -> Option<Self> {
        let heights = {
            let arc = world.chunks.get(&key)?;
            let chunk = arc.lock().ok()?;
            let hm = crate::world::gen::chunk_gen::Heightmaps::prime(&chunk, 0);
            let mut arr = [0i32; 256];
            for z in 0..CHUNK_SIZE_Z {
                for x in 0..CHUNK_SIZE_X {
                    arr[x + z * CHUNK_SIZE_X] = hm.get_first_available(
                        crate::world::gen::chunk_gen::HeightmapKind::MotionBlockingNoLeaves,
                        x,
                        z,
                    );
                }
            }
            arr
        };
        Some(Self {
            world,
            heights,
            writes: Vec::new(),
        })
    }
}

impl crate::world::gen::feature::types::BonusChestLevel for BonusChestWorld<'_> {
    fn bonus_height(&mut self, x: i32, z: i32) -> i32 {
        let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
        let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
        self.heights[lx + lz * CHUNK_SIZE_X]
    }
    fn bonus_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.world.get_state_world(x, y, z)
    }
    fn bonus_set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.world.set_state_world(x, y, z, state);
        self.writes.push([x as i64, y as i64, z as i64, state as i64]);
    }
}

fn load_native_dimension_blocking(
    mut save: saves::WorldSave,
    dimension: crate::world::gen::dimension::Dimension,
    render_distance: i32,
) -> LoadedWorld {
    use crate::world::gen::dimension::{Dimension, WorldPreset};
    use crate::world::mesher::GreedyMesh;
    use crate::world::world::{SectionKey, SECTION_COUNT};
    crate::world::gen::chunk_gen::set_generate_structures(
        save.seed,
        dimension,
        save.generate_structures,
    );
    let mut world = World::with_seed_and_dimension_i64(save.seed, dimension);
    world.render_distance = render_distance;
    // Preset de monde (`world_preset/*.json`) : seul l'Overworld en dépend
    // (le Nether et l'End gardent leurs `noise_settings`). `large_biomes` et
    // `amplified` sélectionnent respectivement `noise_settings/large_biomes`
    // et `noise_settings/amplified` (+ leurs densités `overworld_large_biomes`
    // / `overworld_amplified`) via le générateur global par graine+dimension.
    let world_preset = if dimension == Dimension::Overworld {
        WorldPreset::from_world_type(save.world_type)
    } else {
        WorldPreset::Normal
    };
    world.set_world_preset(world_preset);
    // Le type de monde (superflat) ne s'applique qu'à l'Overworld.
    let flat = dimension == Dimension::Overworld && save.world_type == saves::WORLD_TYPE_FLAT;
    // Génération native du plat : le générateur (synchrone et workers
    // asynchrones) pose directement les couches du preset (ou les couches
    // personnalisées sauvegardées `flat_settings`, format
    // `FlatLevelGeneratorSettings`) et les chunks sont marqués décorés à
    // l'insertion → aucun worldgen normal, aucune feature (pas
    // d'arbres/champignons flottants ni de flicker d'aplatissement).
    world.set_superflat(flat);
    world.set_flat_layers(if flat {
        save.flat_settings.as_ref().map(|s| s.expanded_block_ids())
    } else {
        None
    });
    // Preset `single_biome_surface` (Overworld) : `FixedBiomeSource` avec le
    // biome choisi à la création (`WorldSave.single_biome`), `minecraft:plains`
    // par défaut comme `WorldPresets.SINGLE_BIOME_SURFACE`, ou repli `plains`
    // si la clé est inconnue/absente. Les autres types de monde (et le Nether/
    // l'End) gardent la source multi-noise de leur dimension.
    let single_biome =
        dimension == Dimension::Overworld && world_preset.uses_fixed_biome_source();
    let fixed_biome = if single_biome {
        match crate::world::gen::biome::biome_registry() {
            Ok(registry) => {
                let requested = save.single_biome.as_deref().unwrap_or("minecraft:plains");
                let key = if requested.contains(':') {
                    requested.to_string()
                } else {
                    format!("minecraft:{requested}")
                };
                let id = registry.id(&key).or_else(|| registry.id("minecraft:plains"));
                if id.is_none() {
                    eprintln!(
                        "[WORLDGEN] biome unique inconnu '{requested}' et 'minecraft:plains' absent du registre"
                    );
                }
                id
            }
            Err(error) => {
                eprintln!("[WORLDGEN] registre des biomes indisponible : {error}");
                None
            }
        }
    } else {
        None
    };
    world.set_fixed_biome(fixed_biome);
    let is_nether = dimension == Dimension::Nether;
    let is_end = dimension == Dimension::End;

    // 1. Chunks initiaux (5×5 autour de (0,0), comme au démarrage ; l'End
    // ajoute la zone de la plateforme d'arrivée, chunk (6, 0)).
    for cx in -2..=2 {
        for cz in -2..=2 {
            world.get_or_create_chunk(cx, cz);
        }
    }
    if is_end {
        // 5..7 × -1..1 : la plateforme (x 98..102, z -2..2) et son voisinage.
        for cx in 5..=7 {
            for cz in -1..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
    }

    // 2. États modifiés sauvegardés (avant le maillage) : les chunks manquants
    // (exploration lointaine) sont générés (directement plats en superflat).
    // Chargés au **niveau état** (format 2) : orientations et niveaux de fluide
    // sont rejoués tels quels.
    let mut mods = saves::load_states_dim(&save.dir, dimension);
    for &[x, _, z, _] in &mods {
        let key = (
            (x as i32).div_euclid(CHUNK_SIZE_X as i32),
            (z as i32).div_euclid(CHUNK_SIZE_Z as i32),
        );
        world.get_or_create_chunk(key.0, key.1);
    }
    for [x, y, z, state] in &mods {
        world.set_state_world(*x as i32, *y as i32, *z as i32, *state as u16);
    }
    // 2 bis. Cache de lumière `light.bin` : installé **avant** le premier
    // flush (qui a lieu dans `update_around_player`), il évite de recalculer
    // les chunks déjà éclairés lors d'une session précédente. L'empreinte
    // couvre graine/level/états : toute modification l'invalide.
    let light_fp = saves::light_cache_fingerprint(
        save.seed,
        save.world_type,
        save.generate_structures,
        dimension,
        &mods,
    );
    if let Some(cache) = saves::load_light_cache(&save.dir, dimension, light_fp) {
        crate::vlog!(
            "[LIGHT] cache chaud : {} chunks restaurés ({} octets compressés)",
            cache.len(),
            std::fs::metadata(
                saves::dimension_path(&save.dir, dimension).join(saves::LIGHT_CACHE_FILE)
            )
            .map(|m| m.len())
            .unwrap_or(0)
        );
        crate::world::chunk::light::install_light_cache(cache);
    }
    // 3. Spawn : sur la terre ferme (`Climate.SpawnFinder`) ; le plat n'a pas de
    // générateur, on part de (0,0) ; le Nether cherche une poche d'air sous le
    // toit (les portails placent le joueur précisément, cf. `block::portal`) ;
    // l'End arrive sur la plateforme d'obsidienne (`END_SPAWN_POINT`).
    let (sx, sz, spawn_y) = if is_end {
        // `ServerLevel.END_SPAWN_POINT` = (100, 50, 0) ; la plateforme
        // d'obsidienne est posée avant (les blocs modifiés sauvegardés peuvent
        // l'avoir modifiée : `make_obsidian_platform` la réécrit, comme Vanilla
        // la reconstruit à chaque arrivée).
        crate::world::block::portal::make_obsidian_platform(&mut world);
        let (px, py, pz) = crate::world::block::portal::END_SPAWN_POINT;
        (px, pz, py as f32)
    } else {
        let (sx, sz) = if flat || is_nether {
            (0, 0)
        } else {
            crate::world::gen::find_spawn(save.seed as u64)
        };
        // Le chunk de spawn peut être loin de (0,0) : le charger avant de lire
        // sa hauteur de surface.
        world.get_or_create_chunk(
            sx.div_euclid(CHUNK_SIZE_X as i32),
            sz.div_euclid(CHUNK_SIZE_Z as i32),
        );
        let spawn_y = if is_nether {
            let y = nether_spawn_height(&world, sx, sz);
            // Sécurité (spawn direct sans portail) : dégage une poche de deux
            // blocs au-dessus d'un sol solide, comme la plateforme du serveur
            // Vanilla. `nether_spawn_height` renvoie le premier bloc d'air :
            // les pieds y sont.
            ensure_spawn_pocket(&mut world, sx, y, sz);
            y as f32
        } else {
            top_solid_at(&world, sx, sz) as f32 + 1.0
        };
        (sx, sz, spawn_y)
    };

    // 4. Pré-génération autour du spawn AVANT d'entrer dans le monde, comme le
    // chargement Vanilla. On charge la distance demandée **plus une marge** :
    // les chunks de la marge sont générés/décorés/éclairés mais pas maillés,
    // afin que le streaming se produise hors champ quand le joueur avance.
    // Plafond dur 40 : au-delà, le coût mémoire/chargement explose.
    let margin = crate::world::streaming::preload_margin(render_distance);
    let preload_radius = if is_end {
        // L'End garde l'île centrale (portail de sortie, chunks 0,0) chargée
        // en plus de la plateforme d'arrivée à x=100 : rayon mini 8.
        (render_distance + margin).clamp(2, 40).max(8)
    } else {
        (render_distance + margin).clamp(2, 40)
    };
    let preload_started = std::time::Instant::now();
    let pcx = sx.div_euclid(CHUNK_SIZE_X as i32);
    let pcz = sz.div_euclid(CHUNK_SIZE_Z as i32);
    {
        // Génération **par lots parallèles** + décoration + lumière, tout de
        // suite, avant de rendre la main au jeu. On réduit temporairement la
        // distance de rendu au rayon préchargé pour que Vanilla-like le
        // chargement s'arrête à cette couronne. Le superflat passe par le même
        // chemin (chunks plats générés directement, sans décoration).
        let saved_rd = world.render_distance;
        world.render_distance = preload_radius;
        world.update_around_player(Point3::new(sx as f32 + 0.5, spawn_y, sz as f32 + 0.5));
        // Le chunk de spawn a pu être généré seul avant le calcul de hauteur :
        // il est déjà dans `chunks` mais pas encore décoré.
        world.decorate_all();
        world.render_distance = saved_rd;
    }
    // L'End : la décoration de la zone de spawn peut repasser sur la
    // plateforme ; on la reconstruit après le préchargement (comme Vanilla à
    // chaque arrivée).
    if is_end {
        crate::world::block::portal::make_obsidian_platform(&mut world);
    }
    // Spawn initial d'un monde natif neuf (`MinecraftServer.setInitialSpawn` :
    // `!serverleveldata.isInitialized()`) : en Overworld, pose unique du coffre
    // bonus quand `generateBonusChest()` est actif, puis `initialized = true`
    // persisté pour ne jamais le rejouer. Le Nether et l'End ne dépendent pas
    // du spawn initial et ne touchent pas au drapeau.
    if dimension == Dimension::Overworld && !save.initialized {
        if save.bonus_chest {
            let key = (
                sx.div_euclid(CHUNK_SIZE_X as i32),
                sz.div_euclid(CHUNK_SIZE_Z as i32),
            );
            if let Some(mut access) = BonusChestWorld::new(&mut world, key) {
                // `MinecraftServer` utilise `serverlevel.random` ; le worker de
                // chargement n'a pas ce générateur partagé : graine dérivée
                // déterministe de la graine du monde (écart documenté).
                let mut rng = crate::world::gen::rng::Rng::worldgen_seed(
                    save.seed ^ 0x426f_6e75_7343_6865,
                );
                let placed = crate::world::gen::feature::types::place_bonus_chest_in(
                    &mut access,
                    &mut rng,
                    crate::world::gen::feature::Pos::new(sx, spawn_y as i32, sz),
                );
                if placed {
                    for [x, y, z, state] in access.writes {
                        mods.push([x, y, z, state]);
                    }
                    // Les tables `pending_loot` deviennent de vrais block
                    // entities coffre avec `LootTable` (`spawn_bonus_chest`).
                    world.register_pending_containers(key);
                }
            }
        }
        save.initialized = true;
        if save.path.as_os_str().is_empty() {
            let _ = saves::write(&save);
        } else {
            let _ = saves::write_to_dir(&save, &save.path);
        }
    }
    world.flush_light();
    // Cache de lumière : écrit après le calcul (ou après restauration) pour
    // rendre le prochain chargement quasi gratuit.
    crate::world::chunk::light::clear_light_cache();
    let light_bytes = world.write_light_cache(&save.dir, dimension, light_fp);
    if let Some(bytes) = light_bytes {
        crate::vlog!(
            "[LIGHT] cache écrit : {} chunks, {} octets (light.bin)",
            world.chunks.len(),
            bytes
        );
    }
    // On ne maille que la zone réellement rendue. En grande distance, le
    // maillage est laissé à l'AsyncMesher et étalé par budget (sinon 36 000
    // sections à pré-mailler = plusieurs Go de CPU et un démarrage de 4 min).
    if render_distance < 16 {
        mesh_initial_chunks_around(&mut world, (pcx, pcz), render_distance.clamp(2, 32));
    }
    crate::vlog!(
        "[PRELOAD] rayon {preload_radius} (rendu {render_distance}, marge {margin}) : {} chunks prêts en {:?}",
        world.chunks.len(),
        preload_started.elapsed()
    );

    LoadedWorld {
        save,
        world,
        modified_blocks: mods,
        spawn_pos: Point3::new(sx as f32 + 0.5, spawn_y, sz as f32 + 0.5),
        java_entities: Vec::new(),
        java_player: None,
        java_block_entities: Vec::new(),
        java_error: None,
    }
}

/// Maille les chunks sales dans un rayon autour de `center` (marge de
/// streaming exclue : elle sera maillée à l'approche par l'AsyncMesher).
fn mesh_initial_chunks_around(world: &mut World, center: (i32, i32), radius: i32) {
    let keys: Vec<_> = world
        .chunks
        .keys()
        .copied()
        .filter(|&(cx, cz)| (cx - center.0).abs() <= radius && (cz - center.1).abs() <= radius)
        .collect();
    mesh_chunk_keys(world, keys);
}

/// Maille tous les chunks sales déjà chargés (bordures copiées avant de
/// verrouiller le chunk principal : un seul verrou de chunk tenu à la fois).
fn mesh_initial_chunks(world: &mut World) {
    let keys: Vec<_> = world.chunks.keys().copied().collect();
    mesh_chunk_keys(world, keys);
}

fn mesh_chunk_keys(world: &mut World, keys: Vec<(i32, i32)>) {
    // Bordures copiées une fois par colonne ; le maillage 16³ est indépendant
    // par section et passe sur rayon. Les sections vides ne sont pas maillées.
    let seed = world.generator.seed() as u64;
    let mut work = Vec::with_capacity(keys.len());
    for key in keys {
        let Some(arc) = world.chunks.get(&key).cloned() else {
            continue;
        };
        let nb = world.neighbor_borders_raw(key);
        let java_nb = world.java_biome_neighborhood(key);
        work.push((key, arc, nb, java_nb));
    }
    let sections: Vec<(SectionKey, Option<GreedyMesh>)> = work
        .into_par_iter()
        .flat_map_iter(|(key, arc, nb, java_nb)| {
            crate::world::mesher::set_world_seed(seed);
            let Ok(mut chunk) = arc.lock() else {
                return Vec::new().into_iter();
            };
            if !chunk.dirty {
                return Vec::new().into_iter();
            }
            let out: Vec<(SectionKey, Option<GreedyMesh>)> =
                GreedyMesher::mesh_column_sections_with_java(&chunk, &nb, java_nb)
                    .into_iter()
                    .map(|(sy, mesh)| (SectionKey::at(key.0, key.1, sy as usize), mesh))
                    .collect();
            chunk.dirty = false;
            out.into_iter()
        })
        .collect();
    for (key, mesh) in sections {
        match mesh {
            Some(mesh) => world.store_section_mesh(key, mesh),
            None => {
                world.meshed_sections.insert(key);
            }
        }
    }
}

/// Ordonnée de spawn du Nether : première poche de deux blocs d'air au-dessus
/// d'un sol solide, cherchée de `y=64` vers le haut puis vers le bas, sous la
/// couche de bedrock du toit (y=127). Repli : 64 (surface de la mer de lave,
/// jamais dans le bedrock).
pub fn nether_spawn_height(world: &World, x: i32, z: i32) -> i32 {
    let key = (
        x.div_euclid(CHUNK_SIZE_X as i32),
        z.div_euclid(CHUNK_SIZE_Z as i32),
    );
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    let Some(arc) = world.chunks.get(&key) else {
        return 64;
    };
    let Ok(chunk) = arc.lock() else { return 64 };
    let solid_at = |y: i32| -> bool {
        if y < 0 || y > 126 {
            return false;
        }
        let block = chunk.get_block(lx, y as usize, lz);
        // Sol **solide** : ni air ni fluide (la mer de lave ne porte pas le
        // joueur).
        block != BLOCK_AIR
            && block != crate::world::chunk::BLOCK_LAVA
            && block != crate::world::chunk::BLOCK_WATER
    };
    let open_at = |y: i32| -> bool {
        y > 0
            && y + 1 < 127
            && chunk.get_block(lx, y as usize, lz) == BLOCK_AIR
            && chunk.get_block(lx, (y + 1) as usize, lz) == BLOCK_AIR
            && solid_at(y - 1)
    };
    for y in 64..126 {
        if open_at(y) {
            return y;
        }
    }
    for y in (1..64).rev() {
        if open_at(y) {
            return y;
        }
    }
    64
}

/// Détermine une poche de spawn sûre dans le Nether : si le sol sous `y` n'est
/// pas solide (air/lave), pose du netherrack ; puis dégage `y` et `y+1`.
/// (Utilisé uniquement par le chargement direct d'un monde du Nether : les
/// portails placent le joueur précisément, cf. `world::block::portal`.)
pub fn ensure_spawn_pocket(world: &mut World, x: i32, y: i32, z: i32) {
    let below = crate::minecraft_data::block_name(world.get_block_world(x, y - 1, z));
    if below == "air" || below == "lava" || below == "water" {
        world.set_block_world(x, y - 1, z, crate::world::gen::blocks::BLOCK_NETHERRACK);
    }
    world.set_block_world(x, y, z, BLOCK_AIR);
    world.set_block_world(x, y + 1, z, BLOCK_AIR);
}

/// Ordonnée (y local moteur, 0..383) du premier bloc non-air d'une colonne,
/// `0` si la colonne est vide ou le chunk absent.
pub fn top_solid_at(world: &World, x: i32, z: i32) -> i32 {
    let key = (
        x.div_euclid(CHUNK_SIZE_X as i32),
        z.div_euclid(CHUNK_SIZE_Z as i32),
    );
    let lx = x.rem_euclid(CHUNK_SIZE_X as i32) as usize;
    let lz = z.rem_euclid(CHUNK_SIZE_Z as i32) as usize;
    let Some(arc) = world.chunks.get(&key) else {
        return 0;
    };
    let Ok(chunk) = arc.lock() else { return 0 };
    for y in (0..CHUNK_SIZE_Y).rev() {
        if chunk.get_block(lx, y, lz) != BLOCK_AIR {
            return y as i32;
        }
    }
    0
}

/// Couches du preset **superflat** 1.20.1 (`world_preset/flat.json`) : bedrock 1,
/// dirt 2, grass_block 1, empilées depuis `min_y` = −64 → couches locales 0..3.
///
/// `fill_flat_chunk` remplit un chunk **vide** (`Chunk::new`) ; `flatten_chunk`
/// aplatit un chunk **déjà généré** (utilitaire historique/tests).
pub fn fill_flat_chunk(chunk: &mut Chunk) {
    crate::world::world::fill_flat_chunk(chunk);
}

/// Aplatit un chunk existant (idempotent) : couches 0..3 puis air au-dessus.
pub fn flatten_chunk(chunk: &mut Chunk) {
    let bedrock = bedrock_id();
    for x in 0..CHUNK_SIZE_X {
        for z in 0..CHUNK_SIZE_Z {
            chunk.set_block(x, 0, z, bedrock);
            chunk.set_block(x, 1, z, BLOCK_DIRT);
            chunk.set_block(x, 2, z, BLOCK_DIRT);
            chunk.set_block(x, 3, z, BLOCK_GRASS_BLOCK);
            for y in 4..CHUNK_SIZE_Y {
                if chunk.get_block(x, y, z) != BLOCK_AIR {
                    chunk.set_block(x, y, z, BLOCK_AIR);
                }
            }
        }
    }
    chunk.dirty = true;
}

/// Id Prismarine de `minecraft:bedrock` (31 dans `blocks.json` 1.20) — repli
/// constant si les données Prismarine ne sont pas chargées.
fn bedrock_id() -> u16 {
    crate::minecraft_data::id_by_name("bedrock").unwrap_or(31)
}

/// Retire le monde courant et tout son état dynamique au retour à l'écran
/// titre (`Minecraft.clearLevel` / `disconnect`, « Save and Quit to Title » et
/// `DeathScreen.handleExitToTitleScreen`).
///
/// L'appelant sauvegarde d'abord (`save_world`) ; ce nettoyage vide ensuite
/// entités, items, état dynamique (boss/raids/véhicules/projectiles/TNT…),
/// block entities, joueur, monde (remplacé par un monde vide) et buffers de
/// rendu des entités, pour qu'aucune entité du monde précédent ne reste
/// visible derrière le panorama du menu et qu'un monde rechargé reparte d'un
/// état propre (`self.mobs` ne se cumule pas avec les mobs restaurés).
impl App {
    pub fn unload_world_for_title(&mut self) {
        if let Some(a) = &mut self.audio {
            a.stop_all();
        }
        self.mobs.clear();
        self.items.clear();
        self.reset_native_dynamic_state();
        // Registre global des block entities (coffres, panneaux, générateurs,
        // commandes, ruches, passerelles) : remplacé par un registre vide.
        self.restore_block_entities(&[]);
        self.player = None;
        self.world = Arc::new(Mutex::new(World::new()));
        self.mesher = None;
        self.decorator = None;
        self.world_dir = None;
        self.modified_blocks.clear();
        self.java_entity_raw.clear();
        self.java_block_entity_raw.clear();
        self.java_player_source = None;
        self.pending_mob_damage_source = None;
        self.dead = false;
        self.death_ticks = 0;
        self.confirm_prev = None;
        self.targeted_block = None;
        self.mining_target = None;
        self.container = None;
        self.chat_open = false;
        // Sparse les buffers GPU tout de suite : même si la frame suivante
        // court-circuite le rendu des entités, aucun lot du monde précédent ne
        // subsiste dans le renderer.
        if let Some(r) = &mut self.renderer {
            r.set_entities_layers(&[], &[]);
            r.set_armor_stands(&[]);
            r.set_items_lit(&[], 0.0, &[]);
            r.set_block_entities(&[]);
        }
        self.game_state = GameState::MainMenu;
        self.release_mouse();
    }

    /// Retour au menu principal depuis une partie en cours : sauvegarde puis
    /// déchargement complet du monde (`Vanilla`: `Minecraft.clearLevel`).
    pub fn leave_world_to_title(&mut self) {
        self.save_world();
        self.unload_world_for_title();
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn test_app() -> App {
        let mut app = App::new();
        app.audio = None;
        app
    }

    /// Retour au titre : le monde, les entités, le joueur et l'état dynamique
    /// sont déchargés (plus d'entités visibles au menu, aucun cumul au
    /// prochain chargement de monde).
    #[test]
    fn retour_au_titre_decharge_monde_entites_et_joueur() {
        use crate::entity::registry::MobKind;
        let mut app = test_app();
        app.game_state = GameState::Playing;
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 65.0, 0.5)));
        let mut rng = 5u32;
        app.mobs.push(Mob::new(
            MobKind::Sheep,
            Vector3::new(1.5, 65.0, 1.5),
            &mut rng,
        ));
        app.world = Arc::new(Mutex::new(World::with_seed(9)));
        if let Ok(mut world) = app.world.lock() {
            world.get_or_create_chunk(0, 0);
            assert!(world.loaded_chunk_count() > 0);
        }
        app.dead = true;
        app.death_ticks = 3;
        app.confirm_prev = Some(GameState::Playing);
        app.world_dir = Some("__test_decharge".to_string());
        app.modified_blocks.insert((1, 2, 3), 1);

        app.unload_world_for_title();

        assert_eq!(app.game_state, GameState::MainMenu);
        assert!(app.mobs.is_empty(), "mobs du monde précédent vidés");
        assert!(app.items.is_empty());
        assert!(app.player.is_none(), "joueur déchargé");
        assert!(app.world_dir.is_none(), "plus de monde à sauvegarder");
        assert!(app.modified_blocks.is_empty());
        assert!(!app.dead);
        assert_eq!(app.death_ticks, 0);
        assert_eq!(app.confirm_prev, None);
        assert_eq!(
            app.world.lock().unwrap().loaded_chunk_count(),
            0,
            "monde remplacé par un monde vide"
        );
        // Un nouveau monde repart d'une liste de mobs vide.
        app.mobs.push(Mob::new(
            MobKind::Cow,
            Vector3::new(0.5, 65.0, 0.5),
            &mut rng,
        ));
        assert!(app.mobs.iter().all(|m| m.initial_spawn_chunk.is_none()));
    }

    /// Dossier de sauvegarde temporaire sous `./saves` (le worker relit les
    /// blocs modifiés via `saves::load_blocks`, qui passe par `./saves`).
    fn temp_world(tag: &str, save: &mut saves::WorldSave) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = format!("__test_{tag}_{}_{nanos}", std::process::id());
        save.dir = dir.clone();
        std::fs::create_dir_all(saves::world_path(&dir)).unwrap();
        saves::write(save).unwrap();
        dir
    }

    fn cleanup(dir: &str) {
        let _ = std::fs::remove_dir_all(saves::world_path(dir));
    }

    /// Pompe la frame en attendant la fin du chargement asynchrone d'un portail.
    fn wait_portal_load(app: &mut App) {
        for _ in 0..10_000 {
            app.update_world_screens();
            if app.worlds.loading.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("chargement de dimension de portail non terminé");
    }

    /// Voyage de portail Java : Overworld → Nether avec sauvegarde en place.
    #[test]
    fn portal_travel_java_overworld_vers_nether() {
        let src = std::path::Path::new("test_worlds/Minecraft_Rust_Multidim");
        if !src.join("DIM-1/region").is_dir() {
            eprintln!("corpus multi-dimensions absent — test ignoré");
            return;
        }
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = format!(
            "__test_java_portal_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let world_path = saves::world_path(&dir);
        mc_anvil::world::World::open(src)
            .unwrap()
            .roundtrip(&world_path)
            .unwrap();
        let save = saves::java_save_at(&world_path).expect("monde Java copié");

        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world_saves = vec![save.clone()];
        let loaded =
            load_dimension_blocking(save, crate::world::gen::dimension::Dimension::Overworld, 2);
        app.world = Arc::new(Mutex::new(loaded.world));
        // Joueur dans le portail du corpus (x=-133, y interne 131, z=-30.5).
        app.player = Some(PlayerPhysics::new(Point3::new(-133.0, 131.0, -30.5)));

        assert!(
            app.try_portal_travel(),
            "le portail doit déclencher le voyage"
        );
        assert!(
            app.worlds.loading.is_some() && app.worlds.portal_load.is_some(),
            "chargement d'arrière-plan + écran de terrain"
        );
        assert_eq!(
            app.world.lock().unwrap().dimension,
            crate::world::gen::dimension::Dimension::Overworld,
            "la dimension courante reste active tant que le worker n'a pas fini"
        );
        wait_portal_load(&mut app);
        assert_eq!(
            app.world.lock().unwrap().dimension,
            crate::world::gen::dimension::Dimension::Nether
        );
        // `changed_dimension` : le voyage réussi valide le critère et l'écrit
        // dans la liste Java du joueur.
        assert!(
            app.advancement_done("story/enter_the_nether"),
            "voyage Overworld → Nether → advancement"
        );
        let java_done = app
            .worlds
            .java_advancements
            .iter()
            .find(|entry| entry.id == "minecraft:story/enter_the_nether")
            .expect("advancement écrit dans la liste Java");
        assert!(java_done.done);
        assert!(java_done.criteria.contains_key("entered_nether"));
        let player = app.player.as_ref().expect("joueur");
        assert!(player.position.y > 0.0 && player.position.y < 384.0);

        let _ = std::fs::remove_dir_all(&world_path);
        if let Ok(entries) = std::fs::read_dir(saves::backups_root()) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(&dir) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// Import des dimensions Java Nether/End (`DIM-1`/`DIM1`).
    #[test]
    fn load_java_nether_et_end_blocking() {
        let dir = std::path::Path::new("test_worlds/Minecraft_Rust_Multidim");
        if !dir.join("DIM-1/region").is_dir() || !dir.join("DIM1/region").is_dir() {
            eprintln!("corpus multi-dimensions absent — test ignoré");
            return;
        }
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let save = saves::java_save_at(dir).expect("monde Java multi-dimensions");

        let nether = load_dimension_blocking(
            save.clone(),
            crate::world::gen::dimension::Dimension::Nether,
            2,
        );
        assert_eq!(
            nether.world.dimension,
            crate::world::gen::dimension::Dimension::Nether
        );
        assert!(nether.world.get_chunk(0, 0).is_some(), "chunk Nether (0,0)");
        assert!(nether.world.java_world.is_some());

        let end = load_dimension_blocking(save, crate::world::gen::dimension::Dimension::End, 2);
        assert_eq!(
            end.world.dimension,
            crate::world::gen::dimension::Dimension::End
        );
        assert!(
            end.world.get_chunk(6, 0).is_some(),
            "chunk End (6,0) — plateforme"
        );
    }

    /// Import d'un monde Java : spawn du joueur, chunk du portail, meshes.
    #[test]
    fn load_java_overworld_blocking() {
        let root = std::path::Path::new("test_worlds");
        if !root.join("Minecraft_Rust/level.dat").is_file() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let save = saves::list_in(root)
            .into_iter()
            .find(|s| s.dir == "Minecraft_Rust")
            .expect("monde Java listé");
        assert!(save.is_java());

        let loaded =
            load_dimension_blocking(save, crate::world::gen::dimension::Dimension::Overworld, 2);
        assert_eq!(loaded.save.format, saves::WorldFormat::Java);
        assert!(
            loaded.spawn_pos.y > 100.0,
            "position moteur attendue > 100, obtenu {}",
            loaded.spawn_pos.y
        );
        assert!(loaded.java_player.is_some(), "joueur Java importé");
        assert_eq!(loaded.java_block_entities.len(), 215);
        // 181 entités + 32 bateaux/wagonnets, désormais réellement instanciés
        // depuis les mondes Java (`spawnable_from`).
        assert_eq!(loaded.java_entities.len(), 213);

        let (x, y, z) = (-133i32, 68 + 64, -31i32);
        let chunk = loaded
            .world
            .get_chunk(x.div_euclid(16), z.div_euclid(16))
            .expect("chunk du portail chargé");
        let chunk = chunk.lock().unwrap();
        let state = chunk.get_state(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize);
        assert!(
            crate::world::block::state_name(state).contains("nether_portal"),
            "état importé : {}",
            crate::world::block::state_name(state)
        );
        drop(chunk);
        assert!(
            !loaded.world.section_meshes.is_empty(),
            "meshes de sections initiaux attendus"
        );

        // Fin de chargement dans l'App : les stats/advancements du joueur Java
        // alimentent les écrans (mêmes fichiers `<uuid>.json`).
        let mut app = test_app();
        app.finish_world_load(loaded);
        let stats = app.worlds.java_stats.as_ref().expect("stats Java chargées");
        assert_eq!(stats.custom.get("minecraft:jump"), Some(&14));
        assert_eq!(stats.used.get("minecraft:obsidian"), Some(&19));
        assert_eq!(stats.used.get("minecraft:flint_and_steel"), Some(&1));
        assert_eq!(app.worlds.java_advancements.len(), 9);
        assert!(app
            .worlds
            .java_advancements
            .iter()
            .any(|a| a.id == "minecraft:story/form_obsidian" && a.done));
    }

    /// Les ticks planifiés Java (`block_ticks`/`fluid_ticks`) des chunks
    /// importés sont injectés dans la file du monde par `load_java_dimension`.
    #[test]
    fn load_java_overworld_schedules_java_ticks() {
        let root = std::path::Path::new("test_worlds");
        if !root.join("Minecraft_Rust/level.dat").is_file() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let save = saves::list_in(root)
            .into_iter()
            .find(|s| s.dir == "Minecraft_Rust")
            .expect("monde Java listé");
        assert!(save.is_java());

        // Assez large pour atteindre la zone du corpus qui porte les ticks
        // planifiés (le rayon est centré sur le joueur sauvegardé).
        let loaded =
            load_dimension_blocking(save, crate::world::gen::dimension::Dimension::Overworld, 8);
        let queued = loaded.world.ticks.len();
        eprintln!(
            "[JAVA-TEST] chunks = {}, ticks planifiés = {queued}",
            loaded.world.chunks.len()
        );
        assert!(queued > 0, "aucun tick Java planifié");
        assert!(queued <= 20_000, "trop de ticks planifiés : {queued}");
    }

    /// `World` et `GreedyMesh` traversent le canal du worker (thread → main).
    #[test]
    fn world_and_mesh_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<World>();
        assert_send::<crate::world::mesher::GreedyMesh>();
        assert_send::<LoadedWorld>();
    }

    /// Preset superflat (`world_preset/flat.json`) : bedrock 1, dirt 2, grass 1
    /// depuis `min_y` = −64 (couches locales 0..3), air au-dessus.
    #[test]
    fn flat_generation_layers() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        let mut chunk = Chunk::new(0, 0);
        fill_flat_chunk(&mut chunk);
        for x in [0, 7, 15] {
            for z in [0, 9, 15] {
                assert_eq!(chunk.get_block(x, 0, z), bedrock, "bedrock en y=0");
                assert_eq!(chunk.get_block(x, 1, z), BLOCK_DIRT);
                assert_eq!(chunk.get_block(x, 2, z), BLOCK_DIRT);
                assert_eq!(chunk.get_block(x, 3, z), BLOCK_GRASS_BLOCK, "herbe en y=3");
                assert_eq!(chunk.get_block(x, 4, z), BLOCK_AIR);
                assert_eq!(chunk.get_block(x, 200, z), BLOCK_AIR);
            }
        }
        assert!(chunk.dirty, "le chunk plat doit être maillé");

        // `flatten_chunk` vide tout ce qui est au-dessus (chunk worldgen).
        let mut normal = Chunk::new(0, 0);
        normal.set_block(5, 70, 5, crate::world::chunk::BLOCK_STONE);
        flatten_chunk(&mut normal);
        assert_eq!(normal.get_block(5, 70, 5), BLOCK_AIR);
        assert_eq!(normal.get_block(5, 3, 5), BLOCK_GRASS_BLOCK);
        assert_eq!(normal.get_block(5, 0, 5), bedrock);
    }

    /// Génération complète (worker) d'un monde plat : chunks + meshes + spawn.
    #[test]
    fn load_world_blocking_flat() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "FlatTest".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("flat", &mut save);
        let loaded = load_world_blocking(save, 3);
        // Rayon de préchargement 3 + marge 2 (`preload_margin`) → 5 → 11×11
        // chunks (la marge couvre les 8 voisins 3×3 de la couronne visible,
        // seul le rayon visible 3 est maillé : 7×7 sections).
        assert_eq!(loaded.world.chunks.len(), 121, "11×11 chunks préchargés");
        assert_eq!(
            loaded.world.section_meshes.len(),
            49,
            "maillage initial de la couronne visible (7×7 sections plates)"
        );
        // Spawn au-dessus de l'herbe (y local 3 → 4) au centre (0,0).
        assert_eq!(loaded.spawn_pos, Point3::new(0.5, 4.0, 0.5));
        assert_eq!(top_solid_at(&loaded.world, 8, 8), 3);
        cleanup(&dir);
    }

    /// Superflat personnalisé (`flat_settings` du `level.json`) : les couches
    /// de `FlatLevelGeneratorSettings` (désert : bedrock 1, stone 3,
    /// sandstone 52, sand 8) sont posées à la génération native et la hauteur
    /// de spawn suit la surface (local 63 → spawn 64).
    #[test]
    fn load_world_blocking_flat_custom_layers() {
        use crate::ui::screens::flat_world::flat_presets;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let desert = flat_presets()
            .iter()
            .find(|p| p.id == "desert")
            .expect("preset desert");
        let mut save = saves::WorldSave {
            name: "FlatCustomTest".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            flat_settings: Some(desert.settings.clone()),
            ..saves::WorldSave::default()
        };
        let dir = temp_world("flat_custom", &mut save);
        let loaded = load_world_blocking(save, 1);
        assert_eq!(top_solid_at(&loaded.world, 8, 8), 63);
        assert_eq!(loaded.spawn_pos, Point3::new(0.5, 64.0, 0.5));
        let bedrock = crate::minecraft_data::id_by_name("bedrock").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let sandstone = crate::minecraft_data::id_by_name("sandstone").unwrap();
        let sand = crate::minecraft_data::id_by_name("sand").unwrap();
        assert_eq!(loaded.world.get_block_world(8, 0, 8), bedrock);
        assert_eq!(loaded.world.get_block_world(8, 1, 8), stone);
        assert_eq!(loaded.world.get_block_world(8, 3, 8), stone);
        assert_eq!(loaded.world.get_block_world(8, 4, 8), sandstone);
        assert_eq!(loaded.world.get_block_world(8, 55, 8), sandstone);
        assert_eq!(loaded.world.get_block_world(8, 56, 8), sand);
        assert_eq!(loaded.world.get_block_world(8, 63, 8), sand);
        assert_eq!(loaded.world.get_block_world(8, 64, 8), BLOCK_AIR);
        cleanup(&dir);
    }

    /// Les blocs modifiés (`states.json`) sont rejoués avant le maillage.
    #[test]
    fn load_world_blocking_applies_saved_blocks() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "ModsTest".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("mods", &mut save);
        // Pose une pierre au-dessus de l'herbe (y=4) et vérifie qu'elle survit
        // à la génération (elle est appliquée avant le maillage).
        saves::write_blocks(&dir, &[[3, 4, 5, crate::world::chunk::BLOCK_STONE as i64]]);
        let loaded = load_world_blocking(save, 3);
        assert_eq!(
            loaded.world.get_block_world(3, 4, 5),
            crate::world::chunk::BLOCK_STONE
        );
        assert_eq!(
            loaded.modified_blocks,
            vec![[
                3,
                4,
                5,
                crate::world::block::default_state(crate::world::chunk::BLOCK_STONE) as i64
            ]]
        );
        cleanup(&dir);
    }

    /// Coffre bonus (`WorldOptions.generateBonusChest` +
    /// `MinecraftServer.setInitialSpawn`) : posé une seule fois au premier
    /// chargement d'un monde neuf, avec sa table `chests/spawn_bonus_chest` et
    /// ses torches, puis `initialized` passe à vrai dans `level.json`.
    #[test]
    fn bonus_chest_pose_une_fois_au_chargement_neuf() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "BonusChestTest".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            bonus_chest: true,
            initialized: false,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("bonus", &mut save);
        let loaded = load_world_blocking(save.clone(), 2);
        assert!(loaded.save.initialized, "initialized persisté après pose");
        let chest_id = crate::minecraft_data::id_by_name("chest").unwrap();
        let torch_id = crate::minecraft_data::id_by_name("torch").unwrap();
        let mut chest_positions = Vec::new();
        let mut torches = 0usize;
        for x in 0..=15 {
            for z in 0..=15 {
                for y in 0..=8 {
                    let b = loaded.world.get_block_world(x, y, z);
                    if b == chest_id {
                        chest_positions.push((x, y, z));
                    } else if b == torch_id {
                        torches += 1;
                    }
                }
            }
        }
        assert_eq!(chest_positions.len(), 1, "un seul coffre bonus posé");
        assert!(torches >= 1, "torches autour du coffre");
        let pos = chest_positions[0];
        match crate::world::block_entity::get(pos) {
            Some(crate::world::block_entity::BlockEntity::Chest(c)) => {
                let expected =
                    crate::minecraft_data::loot::index_of("chests/spawn_bonus_chest")
                        .expect("table spawn_bonus_chest");
                assert_eq!(c.loot_table, Some(expected), "LootTable du coffre bonus");
            }
            other => panic!("coffre bonus enregistré attendu, obtenu {other:?}"),
        }
        assert!(
            loaded.modified_blocks.iter().any(|e| (e[0], e[1], e[2])
                == (pos.0 as i64, pos.1 as i64, pos.2 as i64)
                && e[3] == crate::world::block::default_state(chest_id) as i64),
            "le coffre est consigné dans les états modifiés"
        );
        // Relecture du `level.json` sur disque : drapeau `initialized` à vrai.
        let reread = saves::list_in(std::path::Path::new("./saves"))
            .into_iter()
            .find(|s| s.dir == dir)
            .expect("level.json relu");
        assert!(reread.initialized);
        // Rechargement : aucun second coffre n'est posé (états effacés exprès
        // pour distinguer une nouvelle pose d'un rejeu de `states.json`).
        let _ = std::fs::remove_file(saves::world_path(&dir).join("states.json"));
        let reloaded = load_world_blocking(reread, 2);
        let count_chests = |world: &World| {
            let mut n = 0;
            for x in 0..=15 {
                for z in 0..=15 {
                    for y in 0..=8 {
                        if world.get_block_world(x, y, z) == chest_id {
                            n += 1;
                        }
                    }
                }
            }
            n
        };
        assert_eq!(
            count_chests(&reloaded.world),
            0,
            "pas de seconde pose à la relecture"
        );
        cleanup(&dir);
    }

    /// **Régression** : les états non par défaut (demi-dalle haute, orientation)
    /// survivent à l'aller-retour sauvegarde → chargement. L'ancienne
    /// persistance ramenait chaque bloc modifié à son état par défaut.
    #[test]
    fn load_world_blocking_preserves_block_states() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "StatesTest".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("states", &mut save);
        // Dalle chêne `type=top` : état ≠ état par défaut, exige le format 2.
        let slab = crate::minecraft_data::id_by_name("oak_slab").expect("oak_slab");
        let top = crate::world::block::state_with(slab, &[("type", "top")]).expect("état type=top");
        assert_ne!(
            top,
            crate::world::block::default_state(slab),
            "l'état testé doit différer du défaut"
        );
        saves::write_states(&dir, &[[3, 4, 5, top as i64]]);

        let loaded = load_world_blocking(save, 3);
        assert_eq!(
            loaded.world.get_state_world(3, 4, 5),
            top,
            "état rejoué au chargement"
        );
        assert_eq!(
            loaded.modified_blocks,
            vec![[3, 4, 5, top as i64]],
            "état conservé"
        );
        cleanup(&dir);
    }

    /// `adopt_saved_states` **remplace** la carte en mémoire : un voyage de
    /// portail ne doit pas repartir d'une carte vide, sinon le prochain
    /// `save_world` effacerait les constructions de la dimension d'arrivée.
    #[test]
    fn adopt_saved_states_remplace_la_carte() {
        let mut app = test_app();
        app.modified_blocks.insert((1, 2, 3), 42);
        let saved = vec![[4i64, 5, 6, 777], [7, 8, 9, 0]];
        app.adopt_saved_states(&saved);
        assert_eq!(
            app.modified_blocks.len(),
            2,
            "carte remplacée, pas fusionnée"
        );
        assert_eq!(app.modified_blocks.get(&(4, 5, 6)), Some(&777));
        assert_eq!(app.modified_blocks.get(&(7, 8, 9)), Some(&0));
        assert_eq!(
            app.modified_blocks.get(&(1, 2, 3)),
            None,
            "ancienne entrée évincée"
        );
    }

    /// Un monde `normal` passe par le worldgen (spawn sur la terre ferme) et le
    /// maillage produit des vertices.
    #[test]
    fn load_world_blocking_normal() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "NormalTest".into(),
            seed: 42,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("normal", &mut save);
        let t0 = Instant::now();
        let loaded = load_world_blocking(save, 3);
        eprintln!(
            "[LOAD-TEST] load_world_blocking(normal, worldgen + maillage) = {:?}",
            t0.elapsed()
        );
        assert!(
            loaded.world.chunks.len() >= 49,
            "zone de spawn préchargée (rayon 3)"
        );
        assert!(
            loaded.world.section_meshes.len() >= 40,
            "la plupart des chunks sont maillés"
        );
        // Spawn au-dessus du sol : la colonne du spawn n'est pas vide.
        let (sx, sz) = (
            loaded.spawn_pos.x.floor() as i32,
            loaded.spawn_pos.z.floor() as i32,
        );
        assert!(top_solid_at(&loaded.world, sx, sz) > 0);
        assert!(loaded.spawn_pos.y > 0.0);
        cleanup(&dir);
    }

    /// Preset **biome unique** (`world_type = single_biome_surface`) :
    /// `load_world_blocking` branche `FixedBiomeSource` (biome sauvegardé
    /// `single_biome`, `minecraft:plains` par défaut) ; tous les chunks
    /// préchargés et le spawn voient ce biome, les blocs de surface suivent
    /// ses règles.
    #[test]
    fn load_world_blocking_single_biome_branche_fixed_biome_source() {
        use crate::world::gen::biome::biome_registry;
        use crate::world::gen::dimension::Dimension;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let registry = biome_registry().expect("registre des biomes");
        let desert = registry.id("minecraft:desert").expect("desert");
        let plains = registry.id("minecraft:plains").expect("plains");
        let single_type = saves::WORLD_TYPES
            .iter()
            .position(|t| *t == "single_biome_surface")
            .expect("type single_biome_surface");
        let seed = 812_345_678_i64;

        let mut save = saves::WorldSave {
            name: "SingleBiomeTest".into(),
            seed,
            world_type: single_type,
            single_biome: Some("minecraft:desert".into()),
            ..saves::WorldSave::default()
        };
        let dir = temp_world("single_biome", &mut save);
        let loaded = load_world_blocking(save, 1);
        assert_eq!(loaded.world.fixed_biome, Some(desert));
        assert!(
            loaded.world.chunks.len() >= 25,
            "zone préchargée autour du spawn ({})",
            loaded.world.chunks.len()
        );
        // Les appelants cross-module (rendu/audio/surface/spawn) résolvent le
        // générateur par (graine, dimension) : ils voient le biome fixe.
        let biome = crate::world::gen::with_world_gen(seed, |g| {
            assert_eq!(g.biomes.possible_biomes(), vec![desert]);
            assert!(g.biomes.multi_noise().is_none());
            g.biome_at(8, 64, 8)
        })
        .expect("générateur worldgen");
        assert_eq!(biome, desert);
        assert_eq!(
            crate::world::gen::worldgen_biome_at_fiddled(seed, 8, 64, 8),
            Some(desert)
        );
        assert_eq!(
            crate::world::gen::worldgen_biome_at(seed, 100, 70, -100),
            Some(desert)
        );
        // Surface du chunk de spawn : sable/grès du désert, pas d'herbe.
        let (sx, sz) = (
            loaded.spawn_pos.x.floor() as i32,
            loaded.spawn_pos.z.floor() as i32,
        );
        let top_y = top_solid_at(&loaded.world, sx, sz);
        assert!(top_y > 0, "colonne de spawn non vide");
        let top_block = crate::world::block::block_of_state(
            loaded.world.get_state_world(sx, top_y, sz),
        );
        let top_name = crate::minecraft_data::block_name(top_block);
        assert!(
            !matches!(
                top_name,
                "grass_block" | "dirt" | "snow_block" | "ice" | "podzol" | "mycelium"
            ),
            "surface de spawn en désert : {top_name}"
        );
        cleanup(&dir);

        // `single_biome: None` sur un preset biome unique : `minecraft:plains`
        // par défaut (`WorldPresets.SINGLE_BIOME_SURFACE`).
        let seed_default = 812_345_679_i64;
        let mut save_default = saves::WorldSave {
            name: "SingleBiomeDefault".into(),
            seed: seed_default,
            world_type: single_type,
            single_biome: None,
            ..saves::WorldSave::default()
        };
        let dir2 = temp_world("single_biome_default", &mut save_default);
        let loaded2 = load_world_blocking(save_default, 0);
        assert_eq!(loaded2.world.fixed_biome, Some(plains));
        assert_eq!(
            crate::world::gen::worldgen_biome_at(seed_default, 0, 64, 0),
            Some(plains)
        );
        cleanup(&dir2);
        // Nettoyage des réglages globaux de graine.
        crate::world::gen::chunk_gen::set_fixed_biome(seed, Dimension::Overworld, None);
        crate::world::gen::chunk_gen::set_fixed_biome(seed_default, Dimension::Overworld, None);
    }

    /// Presets **`large_biomes`** (index 2) et **`amplified`** (index 3) :
    /// `load_dimension_blocking` propage `save.world_type` au générateur
    /// (`World::set_world_preset` → `chunk_gen::set_world_preset` par graine +
    /// dimension) ; le générateur résolu par graine+dimension (workers,
    /// décoration, spawn) porte le preset et son routeur est celui du
    /// `noise_settings` du preset (`large_biomes`/`amplified`), pas celui de
    /// l'Overworld normal.
    #[test]
    fn load_world_blocking_large_biomes_and_amplified_use_preset_generator() {
        use crate::world::gen::dimension::{Dimension, WorldPreset};
        use crate::world::gen::router::{NoiseRouter, DEFAULT_DATA_ROOT};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let large_type = saves::WORLD_TYPES
            .iter()
            .position(|t| *t == "large_biomes")
            .expect("type large_biomes");
        let amplified_type = saves::WORLD_TYPES
            .iter()
            .position(|t| *t == "amplified")
            .expect("type amplified");
        assert_eq!(large_type, 2);
        assert_eq!(amplified_type, 3);
        for (tag, world_type, seed, preset, settings) in [
            (
                "large_biomes",
                large_type,
                812_345_700_i64,
                WorldPreset::LargeBiomes,
                "large_biomes",
            ),
            (
                "amplified",
                amplified_type,
                812_345_701_i64,
                WorldPreset::Amplified,
                "amplified",
            ),
        ] {
            let mut save = saves::WorldSave {
                name: tag.into(),
                seed,
                world_type,
                ..saves::WorldSave::default()
            };
            let dir = temp_world(tag, &mut save);
            let loaded = load_dimension_blocking(save, Dimension::Overworld, 0);
            assert_eq!(loaded.world.world_preset, preset);
            assert_eq!(loaded.world.fixed_biome, None);
            assert!(
                loaded.world.chunks.len() >= 25,
                "{tag}: zone de spawn préchargée"
            );
            // Résolution cross-module par (graine, dimension) : même preset et
            // même routeur que le noise_settings du world preset.
            let expected = NoiseRouter::from_data_root(
                std::path::Path::new(DEFAULT_DATA_ROOT),
                settings,
                seed,
            )
            .unwrap_or_else(|e| panic!("parse {settings} : {e}"));
            let normal = NoiseRouter::from_data_root(
                std::path::Path::new(DEFAULT_DATA_ROOT),
                "overworld",
                seed,
            )
            .expect("parse overworld");
            let gen = crate::world::gen::world_gen_rc_dim(seed, Dimension::Overworld)
                .unwrap_or_else(|| panic!("{tag}: générateur worldgen"));
            assert_eq!(gen.world_preset, preset);
            let mut differs = false;
            for (x, y, z) in [(0, 64, 0), (100, 70, 100), (-300, 90, 250)] {
                assert_eq!(
                    gen.router.compute(x, y, z),
                    expected.compute(x, y, z),
                    "{tag}: routeur en ({x},{y},{z})"
                );
                if gen.router.compute(x, y, z) != normal.compute(x, y, z) {
                    differs = true;
                }
            }
            assert!(differs, "{tag}: routeur distinct de l'Overworld normal");
            cleanup(&dir);
            crate::world::gen::chunk_gen::set_world_preset(
                seed,
                Dimension::Overworld,
                WorldPreset::Normal,
            );
            crate::world::gen::chunk_gen::set_fixed_biome(seed, Dimension::Overworld, None);
        }
    }

    /// **Dimension Nether** (P7) : `load_dimension_blocking` génère 5×5 chunks
    /// du Nether, les maille, et place le spawn dans une poche d'air sous le
    /// toit de bedrock (0 < y < 127).
    #[test]
    fn load_nether_blocking_generates_and_spawns_under_roof() {
        use crate::world::gen::dimension::Dimension;
        use crate::world::mesher::GreedyMesh;
        use crate::world::world::{SectionKey, SECTION_COUNT};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "NetherTest".into(),
            seed: 42,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("nether", &mut save);
        let loaded = load_dimension_blocking(save, Dimension::Nether, 3);
        assert_eq!(loaded.world.dimension, Dimension::Nether);
        assert!(
            loaded.world.chunks.len() >= 49,
            "zone de spawn du Nether préchargée (rayon 3)"
        );
        assert!(
            loaded.world.section_meshes.len() >= 40,
            "maillage initial du Nether"
        );
        assert!(
            loaded.spawn_pos.y > 1.0 && loaded.spawn_pos.y < 127.0,
            "spawn sous le toit : {}",
            loaded.spawn_pos.y
        );
        // Le bloc au spawn est du netherrack (pas du bedrock) et l'air est
        // présent au-dessus.
        let (sx, sz) = (
            loaded.spawn_pos.x.floor() as i32,
            loaded.spawn_pos.z.floor() as i32,
        );
        let y = loaded.spawn_pos.y as i32;
        let below = crate::minecraft_data::block_name(loaded.world.get_block_world(sx, y - 1, sz));
        assert!(
            below != "air" && below != "lava",
            "sol solide du spawn (pas de lave) : {below}"
        );
        assert_eq!(
            loaded.world.get_block_world(sx, y, sz),
            crate::world::chunk::BLOCK_AIR
        );
        assert_eq!(
            loaded.world.get_block_world(sx, y + 1, sz),
            crate::world::chunk::BLOCK_AIR
        );

        // Les blocs modifiés du Nether sont écrits/relus dans
        // `dimensions/nether/states.json` (l'Overworld reste à la racine).
        saves::write_blocks_dim(&dir, Dimension::Nether, &[[3, 70, 5, 256]]);
        let nether_dir = saves::dimension_path(&dir, Dimension::Nether);
        assert!(
            nether_dir.join("states.json").exists(),
            "states.json du Nether"
        );
        assert_eq!(
            saves::load_blocks_dim(&dir, Dimension::Nether),
            vec![[3, 70, 5, 256]]
        );
        assert!(
            !saves::dimension_path(&dir, Dimension::Overworld)
                .join("states.json")
                .exists(),
            "aucun fichier racine écrit pour le Nether"
        );
        cleanup(&dir);
    }

    /// **Dimension End** (P8) : `load_dimension_blocking` génère l'île centrale
    /// (5×5 chunks), la zone de la plateforme d'arrivée (chunk (6, 0)), pose la
    /// plateforme d'obsidienne et place le joueur sur `END_SPAWN_POINT`
    /// (100, 50, 0). Les modifications vont dans `dimensions/end/`.
    #[test]
    fn load_end_blocking_generates_platform_and_spawns_on_it() {
        use crate::world::gen::dimension::Dimension;
        use crate::world::mesher::GreedyMesh;
        use crate::world::world::{SectionKey, SECTION_COUNT};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "EndTest".into(),
            seed: 42,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("end", &mut save);
        let loaded = load_dimension_blocking(save, Dimension::End, 3);
        assert_eq!(loaded.world.dimension, Dimension::End);
        // 5×5 (île) + 3×3 (plateforme, dont 6 chunks déjà présents).
        assert!(
            loaded.world.chunks.len() >= 49,
            "zone de spawn de l'End préchargée (rayon 3)"
        );
        assert!(
            loaded.world.section_meshes.len() >= 30,
            "maillage initial de l'End (zone de spawn seulement)"
        );
        // Spawn Vanilla : (100, 50, 0) sur la plateforme d'obsidienne (y=48).
        assert_eq!(loaded.spawn_pos, Point3::new(100.5, 50.0, 0.5));
        assert_eq!(
            crate::minecraft_data::block_name(loaded.world.get_block_world(100, 48, 0)),
            "obsidian",
            "plateforme sous le spawn"
        );
        assert_eq!(
            loaded.world.get_block_world(100, 50, 0),
            crate::world::chunk::BLOCK_AIR,
            "air au spawn"
        );
        // Le portail de sortie est dans l'île centrale (chunk (0, 0)).
        assert!(
            crate::world::block::portal::is_end_portal_state(
                loaded.world.get_state_world(1, 61, 0)
            ),
            "end_portal du podium"
        );
        // Les blocs modifiés de l'End sont écrits/relus dans
        // `dimensions/end/states.json` (la racine reste à l'Overworld).
        saves::write_blocks_dim(&dir, Dimension::End, &[[1, 61, 0, 335]]);
        let end_dir = saves::dimension_path(&dir, Dimension::End);
        assert!(end_dir.join("states.json").exists(), "states.json de l'End");
        assert_eq!(
            saves::load_blocks_dim(&dir, Dimension::End),
            vec![[1, 61, 0, 335]]
        );
        assert!(
            !saves::dimension_path(&dir, Dimension::Overworld)
                .join("states.json")
                .exists(),
            "aucun fichier racine écrit pour l'End"
        );
        cleanup(&dir);
    }

    /// **Entrée dans l'End par un `end_portal` de l'Overworld** (cadre de
    /// stronghold actif ou monde Java importé) : le voyage charge la dimension
    /// End et pose le joueur sur la plateforme d'obsidienne
    /// (`END_SPAWN_POINT`), sans mise à l'échelle. Le retour reste le podium.
    #[test]
    fn overworld_end_portal_travels_to_end_platform() {
        use crate::world::gen::dimension::Dimension;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "EndPortalTest".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("end_portal", &mut save);
        let loaded = load_dimension_blocking(save.clone(), Dimension::Overworld, 2);
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world_saves = vec![save];
        app.world = Arc::new(Mutex::new(loaded.world));
        // Bloc `end_portal` sous les pieds, comme un cadre de stronghold activé.
        {
            let mut world = app.world.lock().unwrap();
            world.set_state_world(
                0,
                5,
                0,
                crate::world::block::default_state(
                    crate::world::block::portal::end_portal_block_id(),
                ),
            );
        }
        app.player = Some(PlayerPhysics::new(Point3::new(0.5, 5.0, 0.5)));
        assert!(
            app.try_portal_travel(),
            "un end_portal actif doit déclencher le voyage"
        );
        wait_portal_load(&mut app);
        let world = app.world.lock().unwrap();
        assert_eq!(world.dimension, Dimension::End, "arrivée dans l'End");
        assert_eq!(
            crate::minecraft_data::block_name(world.get_block_world(100, 48, 0)),
            "obsidian",
            "plateforme d'arrivée"
        );
        drop(world);
        let player = app.player.as_ref().expect("joueur");
        assert_eq!(player.position, Point3::new(100.5, 50.0, 0.5));
        assert_eq!(
            app.portal_state.cooldown(),
            300,
            "cooldown de changement de dimension"
        );
        cleanup(&dir);
    }

    /// Autosave Vanilla : plusieurs de 6000 ticks serveur, sautée par
    /// `/save-off` (`no_save`) ou sans monde ouvert, et alimente l'indicateur
    /// (`Gui.tickAutosaveIndicator` : 0 → 0.2 au tick de sauvegarde puis
    /// décroissance 0.04, 0.008…).
    #[test]
    fn autosave_periodique_respecte_no_save_et_indicateur() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "AutoSave".into(),
            seed: 23,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("autosave", &mut save);
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world = Arc::new(Mutex::new(World::with_seed(23)));
        app.world_time = 4242;

        // Tick 5999 : pas encore d'échéance, rien n'est écrit.
        app.autosave_ticks = App::AUTOSAVE_INTERVAL_TICKS - 2;
        app.tick_autosave();
        let raw = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let saved: saves::WorldSave = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.world_time, 0, "avant 6000 ticks : aucune écriture");
        assert_eq!(app.autosave_indicator.value(), 0.0);

        // Tick 6000 : `saveEverything` écrit le monde et l'indicateur monte à 0.2.
        app.tick_autosave();
        let raw = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let saved: saves::WorldSave = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.world_time, 4242);
        assert!((app.autosave_indicator.value() - 0.2).abs() < 1e-6);
        assert_eq!(app.autosave_indicator.last_value(), 0.0);
        assert!(!app.autosave_indicator.is_saving());
        assert!(app.autosave_indicator.alpha(1.0) > 8);
        assert_eq!(app.autosave_ticks, App::AUTOSAVE_INTERVAL_TICKS);

        // Tick suivant : l'indicateur redescend (0.2 × 0.8 = 0.16).
        app.tick_autosave();
        assert!((app.autosave_indicator.value() - 0.16).abs() < 1e-6);
        assert!((app.autosave_indicator.last_value() - 0.2).abs() < 1e-6);

        // `/save-off` : l'échéance passe sans écriture.
        app.no_save = true;
        app.world_time = 9999;
        app.autosave_ticks = App::AUTOSAVE_INTERVAL_TICKS - 1;
        app.tick_autosave();
        let raw = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let saved: saves::WorldSave = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.world_time, 4242, "noSave : autosave sautée");
        assert!((app.autosave_indicator.value() - 0.128).abs() < 1e-6);

        // Sans dossier de monde ouvert (`world_dir = None`) : rien non plus.
        app.no_save = false;
        app.world_dir = None;
        app.autosave_ticks = App::AUTOSAVE_INTERVAL_TICKS - 1;
        app.tick_autosave();
        let raw = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let saved: saves::WorldSave = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.world_time, 4242);
        cleanup(&dir);
    }

    /// `save_world` persiste l'heure, la météo et le point de spawn dans
    /// `level.json` (et un ancien `level.json` sans ces champs garde les
    /// défauts Vanilla : 0h, clair, durée -1, pas de spawn explicite).
    #[test]
    fn save_world_persiste_heure_meteo_et_spawn() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "SaveTime".into(),
            seed: 11,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("savetime", &mut save);
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world = Arc::new(Mutex::new(World::with_seed(11)));
        app.world_time = 18_000;
        app.weather = 2;
        app.weather_time = 1234;
        app.spawn_pos = Point3::new(12.5, 70.0, -4.5);
        app.save_world();
        let raw = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let saved: saves::WorldSave = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.world_time, 18_000);
        assert_eq!(saved.weather, 2);
        assert_eq!(saved.weather_time, 1234);
        assert_eq!(saved.spawn, Some([12.5, 70.0, -4.5]));
        // Compatibilité : absence des champs → défauts.
        let legacy: saves::WorldSave = serde_json::from_str(
            r#"{"name":"Old","seed":1,"game_mode":0}"#,
        )
        .unwrap();
        assert_eq!(legacy.world_time, 0);
        assert_eq!(legacy.weather, 0);
        assert_eq!(legacy.weather_time, -1);
        assert!(legacy.spawn.is_none());
        cleanup(&dir);
    }

    /// Barres de boss personnalisées : `save_world` les écrit dans
    /// `level.json` et le chargement les restaure (style, valeurs, drapeaux,
    /// destinataires) ; un monde Java les lit/écrit dans `CustomBossEvents`.
    #[test]
    fn save_world_persiste_les_bossbars_personnalisees() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "SaveBoss".into(),
            seed: 19,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("saveboss", &mut save);
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world = Arc::new(Mutex::new(World::with_seed(19)));
        {
            let mut world = app.world.lock().unwrap();
            assert!(world.custom_bossbars.create("demo:bar", "Monstre"));
            let bar = world.custom_bossbars.get_mut("demo:bar").unwrap();
            bar.set_value(7);
            bar.set_max(10);
            bar.set_color(crate::entity::boss::BossBarColor::Red);
            bar.set_overlay(crate::entity::boss::BossBarOverlay::Notched6);
            bar.set_darken_screen(true);
            bar.add_player(&app.player_name);
        }
        app.save_world();
        let raw = std::fs::read_to_string(saves::world_path(&dir).join("level.json")).unwrap();
        let saved: saves::WorldSave = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.custom_bossbars.len(), 1);
        assert_eq!(saved.custom_bossbars[0].id, "demo:bar");
        assert_eq!(saved.custom_bossbars[0].color, "red");
        assert_eq!(saved.custom_bossbars[0].overlay, "notched_6");
        assert_eq!(saved.custom_bossbars[0].value, 7);

        let mut app2 = test_app();
        app2.finish_world_load(load_world_blocking(saved, 1));
        let world = app2.world.lock().unwrap();
        let bar = world
            .custom_bossbars
            .get("demo:bar")
            .expect("barre restaurée");
        assert_eq!(bar.name, "Monstre");
        assert_eq!(bar.value, 7);
        assert_eq!(bar.max, 10);
        assert!(bar.darken_screen);
        assert!(bar.is_shown_to(&app2.player_name));
        drop(world);
        cleanup(&dir);
    }

    /// `save_world` persiste le registre des cartes dans `data/` et
    /// `load_world_maps` relit les mêmes couleurs (format Java).
    #[test]
    fn save_world_persiste_les_cartes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "SaveMaps".into(),
            seed: 3,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("savemaps", &mut save);
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world = Arc::new(Mutex::new(World::with_seed(3)));

        let id = crate::world::map::create_map(
            12.0,
            -34.0,
            0,
            crate::world::dimension_key::DimensionKey::OVERWORLD,
        );
        let color = crate::world::map::packed_id(
            11,
            crate::world::map::Brightness::Normal,
        );
        crate::world::map::with_registry(|r| {
            r.get_mut(id).unwrap().set_color(4, 5, color);
        });

        app.save_world();
        let root = saves::world_path(&dir);
        assert!(
            root.join("data").join(format!("map_{id}.dat")).is_file(),
            "map_<id>.dat écrit"
        );
        assert!(root.join("data/idcounts.dat").is_file(), "idcounts.dat écrit");

        // Relecture disque dans un registre neuf (le registre global est
        // partagé avec les autres tests parallèles).
        let mut reloaded = crate::world::map::MapRegistry::default();
        assert!(reloaded.load_dir(&root) >= 1, "au moins la carte sauvegardée");
        let data = reloaded.get(id).expect("carte rechargée");
        assert_eq!(data.get_packed_color(4, 5), color);
        cleanup(&dir);
    }

    /// `save_world` suit la dimension du monde chargé : un monde du Nether
    /// écrit `dimensions/nether/` et laisse la racine intacte.
    #[test]
    fn save_world_uses_world_dimension() {
        use crate::world::gen::dimension::Dimension;
        use crate::world::mesher::GreedyMesh;
        use crate::world::world::{SectionKey, SECTION_COUNT};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "SaveNether".into(),
            seed: 7,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("savenether", &mut save);
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world = Arc::new(Mutex::new(World::with_seed_and_dimension(
            7,
            Dimension::Nether,
        )));
        app.modified_blocks.insert(
            (5, 30, 5),
            crate::world::block::default_state(crate::world::chunk::BLOCK_STONE),
        );
        app.save_world();
        assert_eq!(
            saves::load_blocks_dim(&dir, Dimension::Nether),
            vec![[5, 30, 5, crate::world::chunk::BLOCK_STONE as i64]]
        );
        assert!(
            !saves::dimension_path(&dir, Dimension::Overworld)
                .join("states.json")
                .exists(),
            "l'Overworld n'est pas touché"
        );
        // Retour à un monde Overworld : écriture à la racine (compatibilité).
        app.world = Arc::new(Mutex::new(World::with_seed(7)));
        app.save_world();
        assert_eq!(
            saves::load_states(&dir),
            vec![[
                5,
                30,
                5,
                crate::world::block::default_state(crate::world::chunk::BLOCK_STONE) as i64
            ]]
        );
        cleanup(&dir);
    }

    /// `start_world` est **non bloquant** : l'écran de chargement est actif
    /// immédiatement, le monde arrive par le canal puis `finish_world_load`
    /// applique les réglages persistés (difficulté, game rules, type, blocs).
    #[test]
    fn start_world_is_non_blocking_and_applies_settings() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "AsyncTest".into(),
            seed: 42,
            game_mode: 1,
            difficulty: 3,
            allow_cheats: true,
            world_type: saves::WORLD_TYPE_FLAT,
            game_rules: HashMap::from([
                ("keepInventory".to_string(), 1),
                ("randomTickSpeed".to_string(), 0),
            ]),
            ..saves::WorldSave::default()
        };
        let dir = temp_world("async", &mut save);
        saves::write_blocks(&dir, &[[2, 4, 2, crate::world::chunk::BLOCK_STONE as i64]]);

        let mut app = test_app();
        app.game_state = GameState::SelectWorld;
        let t0 = Instant::now();
        app.start_world(&save);
        let main_thread = t0.elapsed();

        // Immédiat : écran de chargement affiché, état d'origine inchangé.
        assert!(app.worlds.loading.is_some(), "chargement en arrière-plan");
        assert_eq!(app.game_state, GameState::SelectWorld);
        assert_eq!(
            app.worlds.loading.as_ref().unwrap().title,
            "Reading world data..."
        );

        // Le monde arrive par le canal (le worker a fait génération + maillage).
        let loaded = app
            .worlds
            .loading
            .as_ref()
            .unwrap()
            .rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("le worker doit livrer le monde");
        eprintln!(
            "[LOAD-TEST] retour de start_world (thread principal) = {main_thread:?}, worker = {:?}",
            t0.elapsed()
        );
        app.worlds.loading = None;
        app.finish_world_load(loaded);

        assert_eq!(app.game_state, GameState::Playing);
        assert_eq!(
            app.game_mode,
            gamerules::GameMode::Creative,
            "mode créatif persisté"
        );
        assert_eq!(app.worlds.difficulty, 3, "difficulté persistée");
        assert_eq!(app.worlds.world_type, saves::WORLD_TYPE_FLAT);
        assert_eq!(
            app.game_rules.get("keepInventory"),
            1,
            "game rules chargées"
        );
        assert_eq!(app.game_rules.get("randomTickSpeed"), 0);
        assert_eq!(app.game_rules.get("doDaylightCycle"), 1, "défaut conservé");
        assert_eq!(app.world_dir.as_deref(), Some(dir.as_str()));
        assert_eq!(
            app.modified_blocks.get(&(2, 4, 2)),
            Some(&crate::world::block::default_state(
                crate::world::chunk::BLOCK_STONE
            ))
        );
        assert!(app.player.is_some());
        assert_eq!(app.player.as_ref().unwrap().position.y, 4.0, "spawn plat");
        cleanup(&dir);
    }

    /// **Persistance du mode de jeu** (0..3) dans `level.json` : `/gamemode`
    /// puis `save_world` → le mode est relu au chargement du monde (vol
    /// permanent en spectateur compris, mobs absents par défaut).
    #[test]
    fn game_mode_persiste_dans_level_json() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        for (index, mode) in [
            (0usize, gamerules::GameMode::Survival),
            (1, gamerules::GameMode::Creative),
            (2, gamerules::GameMode::Adventure),
            (3, gamerules::GameMode::Spectator),
        ] {
            let mut save = saves::WorldSave {
                name: format!("Mode{index}"),
                seed: 42,
                world_type: saves::WORLD_TYPE_FLAT,
                ..saves::WorldSave::default()
            };
            let dir = temp_world("mode", &mut save);
            let mut app = test_app();
            app.world_dir = Some(dir.clone());
            app.set_game_mode(mode);
            app.save_world();

            // Relecture disque : le mode est bien écrit (`level.json`).
            let written = saves::list()
                .into_iter()
                .find(|s| s.dir == dir)
                .expect("monde listé");
            assert_eq!(written.game_mode, index, "{mode:?} : level.json");
            let expected_name = match index {
                1 => "Creative",
                2 => "Adventure",
                3 => "Spectator",
                _ => "Survival",
            };
            assert_eq!(written.game_mode_name(), expected_name);

            // Chargement (worker) : le mode est réappliqué au joueur.
            let loaded = load_world_blocking(written, 3);
            app.finish_world_load(loaded);
            assert_eq!(app.game_mode, mode, "{mode:?} : relu au chargement");
            if mode == gamerules::GameMode::Spectator {
                assert!(
                    app.player.as_ref().unwrap().flying,
                    "vol permanent spectateur"
                );
                assert!(!app.game_mode.has_collision());
            }
            cleanup(&dir);
        }
    }

    /// Molette sur SelectWorld : 18 px par cran (`itemHeight / 2`), borné à
    /// `getMaxScroll` (la frame complète est exécutée sans renderer).
    #[test]
    fn select_world_scroll_wheel_and_clamp() {
        let mut app = test_app();
        app.game_state = GameState::SelectWorld;
        // 1280×720, scale auto = 3 → gh = 240 → max = n·36 − 124.
        // (`apply_options` reconstruit `world_entries` depuis `world_saves`.)
        app.world_saves = (0..40)
            .map(|i| saves::WorldSave {
                name: format!("World {i}"),
                dir: format!("World_{i}"),
                ..saves::WorldSave::default()
            })
            .collect();

        // Une première frame remplit `world_entries` (`apply_options`).
        app.on_redraw();
        assert_eq!(app.world_entries.len(), 40);

        crate::input::handle_scroll(&mut app.input_state, -1.0);
        app.on_redraw();
        assert_eq!(app.worlds.scroll, 18.0, "un cran vers le bas = +18 px");

        crate::input::handle_scroll(&mut app.input_state, 5.0);
        app.on_redraw();
        assert_eq!(app.worlds.scroll, 0.0, "borné à 0");

        crate::input::handle_scroll(&mut app.input_state, -1000.0);
        app.on_redraw();
        assert_eq!(app.worlds.scroll, 40.0 * 36.0 - 124.0, "borné au max");
    }

    /// L'échec du worker (canal déconnecté) ne bloque pas l'écran de chargement :
    /// `update_world_screens` revient au menu. (Testé via un canal fermé.)
    #[test]
    fn loading_disconnected_channel_recovers() {
        let mut app = test_app();
        let (tx, rx) = std::sync::mpsc::channel();
        drop(tx);
        app.worlds.loading = Some(WorldLoadState {
            rx,
            origin: GameState::SelectWorld,
            title: "Reading world data...".to_string(),
            started: Instant::now(),
        });
        app.game_state = GameState::SelectWorld;
        app.update_world_screens();
        assert!(app.worlds.loading.is_none());
        assert_eq!(app.game_state, GameState::MainMenu);
    }

    /// Molette de l'écran Statistiques : 5 px par cran (`itemHeight / 2`),
    /// bornée à `getMaxScroll` de l'onglet actif (General puis Items).
    #[test]
    fn statistics_scroll_wheel_clamped() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        app.game_state = GameState::Statistics;
        // gh = 240 (1280×720, échelle auto 3) ; General = 19 lignes → 19·10 − 140.
        app.statistics_scroll_wheel(-1.0, 240.0);
        assert_eq!(app.stats_scroll, 5.0, "un cran vers le bas = itemHeight/2");
        app.statistics_scroll_wheel(1.0, 240.0);
        assert_eq!(app.stats_scroll, 0.0, "borné à 0");
        app.statistics_scroll_wheel(-100_000.0, 240.0);
        let max_general = statistics::max_scroll(statistics::row_count(0), 240.0);
        assert_eq!(app.stats_scroll, max_general, "borné au max (General)");

        // Onglet Items : seules les lignes à compteur non nul existent
        // (`ItemStatisticsList`) ; pas 20 px, pas de scroll ItemHeight/2 = 10.
        app.stats_tab = 1;
        app.statistics_scroll_wheel(-100_000.0, 240.0);
        let max_items = statistics::max_scroll_for(app.stats_row_count(), 240.0, 20);
        assert_eq!(app.stats_scroll, max_items, "borné au max (Items)");
        // Mobs : pas 36 px, lignes non nulles seulement.
        app.stats_tab = 2;
        app.statistics_scroll_wheel(-100_000.0, 240.0);
        let max_mobs = statistics::max_scroll_for(app.stats_row_count(), 240.0, 36);
        assert_eq!(app.stats_scroll, max_mobs, "borné au max (Mobs)");
    }

    /// Les lignes des trois onglets correspondent au registre (`row_count`) et
    /// une frame complète sans renderer ne panique pas (`build_gui`).
    #[test]
    fn statistics_rows_per_tab_and_headless_frame() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        app.game_state = GameState::Statistics;
        for tab in 0..3 {
            app.stats_tab = tab;
            let rows = app.stats_rows();
            assert_eq!(rows.len(), statistics::row_count(tab), "onglet {tab}");
            assert!(rows
                .iter()
                .all(|r| !r.label.is_empty() && !r.value.is_empty()));
            // Aucune clé de traduction brute affichée.
            assert!(rows.iter().all(|r| !r.label.starts_with("stat.")));
        }
        // Frame complète (renderer absent) : `update_statistics_frame` + lignes.
        app.stats_tab = 0;
        app.on_redraw();
        assert_eq!(app.game_state, GameState::Statistics);
        assert_eq!(app.stats_rows().len(), statistics::row_count(0));
    }

    /// Monde Java : l'écran Statistics (onglet General) et la liste
    /// Advancements lisent les données importées, triées et formatées.
    #[test]
    fn java_stats_and_advancements_feed_screens() {
        let dir = std::path::PathBuf::from("test_worlds/Minecraft_Rust");
        if !dir.join("stats").is_dir() {
            eprintln!("corpus Java absent — test ignoré");
            return;
        }
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let uuid = [-88737165, -2120333825, -1281145790, 1309643132];
        let stats = crate::world::java_stats::load_stats(&dir, Some(uuid))
            .expect("stats du corpus lisibles");
        let advancements = crate::world::java_stats::load_advancements(&dir, Some(uuid));

        let mut app = test_app();
        app.worlds.java_stats = Some(stats);
        app.worlds.java_advancements = advancements;
        app.stats_tab = 0;

        // General : uniquement les stats `minecraft:custom`, sans en-têtes.
        let rows = app.stats_rows();
        let value = |label: &str| {
            rows.iter()
                .find(|r| r.label == label)
                .unwrap_or_else(|| panic!("ligne {label} absente : {rows:?}"))
                .value
                .as_str()
        };
        assert_eq!(value("Jumps"), "14");
        assert!(rows.iter().all(|r| !r.header), "pas d'en-tête custom");
        assert_eq!(app.stats_row_count(), rows.len());
        // Items : compteurs Java (used/crafted/picked/mined/broken).
        app.stats_tab = 1;
        let items = app.stats_rows();
        let item_value = |label: &str| {
            items
                .iter()
                .find(|r| r.label == label)
                .unwrap_or_else(|| panic!("item {label} absent : {items:?}"))
                .value
                .as_str()
        };
        assert_eq!(item_value("Obsidian"), "19");
        assert_eq!(item_value("Flint and Steel"), "1");
        assert_eq!(
            app.stats_row_count(),
            items.iter().filter(|row| row.nonzero).count(),
            "seules les lignes d'items non nulles défilent"
        );
        // Molette bornée à la hauteur de la liste Java (onglet General).
        app.stats_tab = 0;
        app.statistics_scroll_wheel(-100_000.0, 240.0);
        assert_eq!(
            app.stats_scroll,
            statistics::max_scroll_for(rows.len(), 240.0, 10)
        );

        // Advancements : l'écran Vanilla (`draw_advancements`) reçoit la liste
        // Java triée par id avec l'état « obtenu » conservé.
        let mut ids: Vec<&str> = app
            .worlds
            .java_advancements
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted);
        assert_eq!(ids.len(), 9);
        let obsidian = app
            .worlds
            .java_advancements
            .iter()
            .find(|a| a.id == "minecraft:story/form_obsidian")
            .expect("form_obsidian présent");
        assert!(obsidian.done);
    }

    /// Monde natif : aucune donnée Java, les onglets restent ceux du moteur.
    #[test]
    fn native_world_keeps_empty_java_lists() {
        let app = test_app();
        assert!(app.worlds.java_stats.is_none());
        assert!(app.worlds.java_advancements.is_empty());
        assert_eq!(app.stats_row_count(), statistics::row_count(0));
        // Une frame complète sans renderer reste sûre.
        let mut app = app;
        app.game_state = GameState::Advancements;
        app.on_redraw();
        assert_eq!(app.game_state, GameState::Advancements);
    }

    /// Frame stats : morts comptées (`/kill` → `dead`) et crafts prélevés d'un
    /// établi détectés sans modifier `app/containers.rs`.
    #[test]
    fn statistics_frame_counts_deaths_and_crafts() {
        use crate::inventory::ItemStack;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();

        // Morts : transition faux → vrai (deltas : les compteurs sont globaux).
        let before = statistics::snapshot().deaths;
        app.dead = true;
        app.update_statistics_frame();
        assert!(
            statistics::snapshot().deaths >= before + 1,
            "minecraft:deaths"
        );
        app.dead = false;
        app.update_statistics_frame();

        // Craft : grille 2×2 de planches → table, puis prélèvement du résultat.
        let planks = crate::world::chunk::BLOCK_OAK_PLANKS;
        let table = crate::world::chunk::BLOCK_CRAFTING_TABLE;
        let mut detected = false;
        for _ in 0..3 {
            // Le résultat a pu être invalidé par une frame parallèle (registre
            // global partagé entre tests) : nouvelle tentative sinon.
            app.open_container(ContainerKind::Crafting);
            {
                let c = app.container.as_mut().unwrap();
                c.grid[0] = ItemStack::new(planks, 1);
                c.grid[1] = ItemStack::new(planks, 1);
                c.grid[3] = ItemStack::new(planks, 1);
                c.grid[4] = ItemStack::new(planks, 1);
                c.refresh();
                assert_eq!(c.result.map(|s| s.id), Some(table));
            }
            app.update_statistics_frame(); // observation : résultat affiché
            let before = statistics::snapshot().items_crafted;
            app.container
                .as_mut()
                .unwrap()
                .click(SlotRef::Result, false, &mut app.inventory);
            app.update_statistics_frame(); // prélèvement → craft compté
            if statistics::snapshot().items_crafted >= before + 1 {
                detected = true;
                break;
            }
            app.close_container();
        }
        assert!(detected, "minecraft:crafted (détection du prélèvement)");
        assert_eq!(
            app.container.as_ref().unwrap().cursor.id,
            table,
            "le résultat prélevé va sur le curseur"
        );
        app.close_container();
        app.update_statistics_frame();
    }

    // ── Dimension custom Java (import-only) ─────────────────────────────────

    fn temp_custom_dimension_world(tag: &str) -> std::path::PathBuf {
        temp_custom_dimension_world_with(tag, -64, 384, 5.0)
    }

    fn temp_custom_dimension_world_with(
        tag: &str,
        min_y: i32,
        height: i32,
        player_y: f64,
    ) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-custom-dim-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let data = mc_anvil::nbt::Tag::Compound(vec![
            (
                "DataVersion".to_string(),
                mc_anvil::nbt::Tag::Int(crate::world::java::JAVA_DATA_VERSION),
            ),
            (
                "LevelName".to_string(),
                mc_anvil::nbt::Tag::String("Custom".into()),
            ),
            (
                "WorldGenSettings".to_string(),
                mc_anvil::nbt::Tag::Compound(vec![
                    ("seed".to_string(), mc_anvil::nbt::Tag::Long(42)),
                    (
                        "dimensions".to_string(),
                        mc_anvil::nbt::Tag::Compound(vec![(
                            "test:custom".to_string(),
                            mc_anvil::nbt::Tag::Compound(vec![(
                                "type".to_string(),
                                mc_anvil::nbt::Tag::Compound(vec![
                                    ("min_y".to_string(), mc_anvil::nbt::Tag::Int(min_y)),
                                    ("height".to_string(), mc_anvil::nbt::Tag::Int(height)),
                                    ("has_skylight".to_string(), mc_anvil::nbt::Tag::Byte(1)),
                                ]),
                            )]),
                        )]),
                    ),
                ]),
            ),
            (
                "Player".to_string(),
                mc_anvil::nbt::Tag::Compound(vec![
                    (
                        "Dimension".to_string(),
                        mc_anvil::nbt::Tag::String("test:custom".into()),
                    ),
                    (
                        "Pos".to_string(),
                        mc_anvil::nbt::Tag::List {
                            elem_type: 6,
                            items: vec![
                                mc_anvil::nbt::Tag::Double(10.5),
                                mc_anvil::nbt::Tag::Double(player_y),
                                mc_anvil::nbt::Tag::Double(10.5),
                            ],
                        },
                    ),
                ]),
            ),
        ]);
        std::fs::write(
            dir.join("level.dat"),
            mc_anvil::nbt::write_gzip(&mc_anvil::nbt::Root::new(mc_anvil::nbt::Tag::Compound(
                vec![("Data".to_string(), data)],
            )))
            .unwrap(),
        )
        .unwrap();
        dir
    }

    /// Charge une dimension custom par clé : joueur de la bonne dimension,
    /// spawn clippé, chunks absents vides (aucun worldgen).
    #[test]
    fn load_custom_dimension_by_key_void_and_player() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = temp_custom_dimension_world("session");
        let save = saves::java_save_at(&dir).expect("monde Java custom");
        let key = crate::world::dimension_key::DimensionKey::parse("test:custom").unwrap();
        let loaded = load_dimension_key_blocking(save, key, 1);
        assert_eq!(loaded.java_error, None, "import custom");
        assert!(loaded.world.is_custom_dimension());
        assert_eq!(loaded.world.dimension_key, key);
        // Position du joueur conservée (y monde 5 → y moteur 69).
        assert!((loaded.spawn_pos.x - 10.5).abs() < 0.01);
        assert!((loaded.spawn_pos.y - 69.0).abs() < 0.01);
        assert!((loaded.spawn_pos.z - 10.5).abs() < 0.01);
        // 3×3 chunks (render_distance 1), tous vides : aucune génération.
        assert_eq!(loaded.world.chunks.len(), 9);
        for (_, chunk) in &loaded.world.chunks {
            let chunk = chunk.lock().unwrap();
            assert!(chunk.java_data().is_none());
            assert_eq!(chunk.get_state(0, 64, 0), BLOCK_AIR);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Le spawn d'une dimension custom est clippé au stockage déclaré.
    #[test]
    fn custom_dimension_spawn_is_clamped() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = temp_custom_dimension_world_with("clamp", 0, 128, 500.0);
        let save = saves::java_save_at(&dir).expect("monde Java custom");
        let key = crate::world::dimension_key::DimensionKey::parse("test:custom").unwrap();
        let loaded = load_dimension_key_blocking(save, key, 0);
        assert_eq!(loaded.java_error, None);
        // min_y=0, height=128 : y monde max 127 → y moteur max 191.
        assert!(
            (loaded.spawn_pos.y - 191.0).abs() < 0.01,
            "spawn clippé : {}",
            loaded.spawn_pos.y
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Le spawn édité dans `level.dat` est réservé à l'Overworld : depuis une
    /// dimension custom, le champ n'est pas réécrit.
    #[test]
    fn custom_dimension_does_not_overwrite_level_spawn() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let dir = temp_custom_dimension_world("spawn-guard");
        let save = saves::java_save_at(&dir).expect("monde Java custom");
        let key = crate::world::dimension_key::DimensionKey::parse("test:custom").unwrap();
        let loaded = load_dimension_key_blocking(save, key, 0);
        let mut app = App::new();
        app.audio = None;
        app.world = Arc::new(Mutex::new(loaded.world));
        app.spawn_pos = Point3::new(999.0, 100.0, -999.0);
        let edit = app.java_level_edit();
        assert_eq!(edit.spawn, None, "SpawnX/Y/Z restent ceux de l'Overworld");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Snapshot/restauration App : villageois, item enchanté, bateau, boss
    /// (phase/PV), raid/Bad Omen/Héros et pêche — sans doublon.
    #[test]
    fn native_dynamic_state_snapshot_restore() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        use crate::entity::boss::{Boss, BossPhase, DragonPhase, EnderDragon};
        use crate::entity::mob::Mob;
        use crate::entity::registry::MobKind;
        use crate::entity::villager::VillagerState;
        use crate::entity::ItemEntity;
        use crate::minecraft_data::{ItemMeta, Profession};
        use crate::world::poi::PoiType;
        use crate::world::vehicle::{Boat, BoatKind};

        let mut app = test_app();
        app.world = Arc::new(Mutex::new(World::with_seed(1)));
        let mut rng = 0xABCD_1234u32;
        let mut villager = Mob::new(
            MobKind::Villager,
            cgmath::Vector3::new(10.5, 70.0, 10.5),
            &mut rng,
        );
        let mut state = VillagerState::new(Profession::Farmer, 5);
        state.data.level = 2;
        state.data.xp = 11;
        villager.villager = Some(state);
        app.mobs.push(villager);
        let mut item = ItemEntity::spawn_item(764, 764, 1, 10, 70, 10, &mut rng);
        let mut meta = ItemMeta::default();
        assert!(meta.add("sharpness", 3));
        item.meta = Some(meta);
        app.items.push(item);
        app.worlds.boats.push(Boat::new(
            BoatKind::Oak,
            cgmath::Vector3::new(1.0, 62.0, 1.0),
        ));
        let mut dragon = EnderDragon::new(cgmath::Vector3::new(0.0, 90.0, 0.0), 3);
        dragon.set_health(111.0);
        dragon.set_phase(DragonPhase::Strafe);
        app.worlds.bosses.push(BossRuntime {
            id: 7,
            last_phase: BossPhase::Dragon(DragonPhase::Strafe),
            boss: Boss::Dragon(dragon),
        });
        app.worlds.next_boss_id = 8;
        app.worlds.bad_omen = 4;
        app.worlds.hero_of_village = crate::world::raid::HeroOfTheVillage::new(2);
        app.worlds.raid_seed = 99;
        let mut fishing = crate::world::fishing::FishingState::new(1, 2, 7);
        fishing.cast = true;
        fishing.rod_damage = 4;
        app.worlds.fishing = fishing;
        app.worlds.fishing_xp = 3;
        crate::world::block_entity::tnt::clear_primed();
        crate::world::block_entity::tnt::restore_primed(vec![
            crate::world::block_entity::tnt::PrimedTnt {
                position: cgmath::Vector3::new(4.5, 71.0, -2.5),
                prev_position: cgmath::Vector3::new(4.5, 71.0, -2.5),
                velocity: cgmath::Vector3::new(0.1, 0.2, -0.05),
                fuse: 53,
                on_ground: false,
                owner: Some(crate::world::block_entity::tnt::TntOwner::Player),
            },
        ]);
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::xp_orb::spawn_xp_orbs([
            crate::entity::xp_orb::XpOrb {
                value: 7,
                position: cgmath::Vector3::new(2.5, 70.25, 3.5),
                prev_position: cgmath::Vector3::new(2.5, 70.25, 3.5),
                velocity: cgmath::Vector3::new(-0.1, 0.2, 0.05),
                age: 77,
                health: 4,
                count: 2,
                on_ground: false,
            },
            crate::entity::xp_orb::XpOrb::new(3, cgmath::Vector3::new(4.5, 70.0, 4.5)),
        ]);
        crate::entity::falling_block::clear_falling_blocks();
        let sand = crate::world::chunk::BLOCK_SAND;
        let mut falling = crate::entity::falling_block::FallingBlock::from_block(sand, 3, 72, 5);
        falling.velocity = cgmath::Vector3::new(0.05, -0.4, 0.0);
        falling.age = 11;
        falling.fall_distance = 2.5;
        falling.set_hurts_entities(0.5, 20);
        crate::entity::falling_block::spawn_falling_block(falling);
        crate::entity::boss::clear_area_effect_clouds();
        let mut cloud = crate::entity::boss::AreaEffectCloud::new(
            cgmath::Vector3::new(6.5, 70.0, 6.5),
            0x5EED_C10D,
        );
        cloud.set_wait_time(10);
        cloud.set_radius(2.5);
        cloud.set_potion(Some("swiftness"));
        cloud.add_effect(crate::entity::boss::CloudEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 1,
            duration: 120,
            ambient: false,
            visible: true,
            instant: false,
            color: crate::minecraft_data::mob_effect_color(19),
        });
        cloud.set_tick_count(7);
        crate::entity::boss::push_area_effect_cloud(cloud);
        if let Ok(mut world) = app.world.lock() {
            world
                .pois_mut()
                .add_default(
                    crate::world::gen::feature::Pos::new(0, 64, 0),
                    PoiType::Home,
                )
                .unwrap();
        }

        let snapshot = app.native_entities_snapshot();
        let pois = app
            .world
            .lock()
            .map(|world| saves::snapshot_pois(world.pois()))
            .unwrap();
        app.mobs.clear();
        app.items.clear();
        app.reset_native_dynamic_state();
        app.restore_native_entities(&snapshot);
        if let Ok(mut world) = app.world.lock() {
            saves::restore_pois(world.pois_mut(), &pois);
        }

        assert_eq!(app.mobs.len(), 1);
        assert_eq!(app.items.len(), 1);
        assert_eq!(
            app.mobs[0]
                .villager
                .as_ref()
                .map(|s| (s.profession(), s.level(), s.xp())),
            Some((Profession::Farmer, 2, 11))
        );
        assert_eq!(
            app.items[0].meta.as_ref().map(|m| m.level("sharpness")),
            Some(3),
            "ItemMeta conservée"
        );
        assert_eq!(app.worlds.boats.len(), 1);
        assert_eq!(app.worlds.bosses.len(), 1);
        assert_eq!(
            app.worlds.bosses[0].boss.phase(),
            BossPhase::Dragon(DragonPhase::Strafe)
        );
        assert_eq!(app.worlds.bosses[0].boss.health(), 111.0);
        assert_eq!(app.worlds.bad_omen, 4);
        assert!(app.worlds.hero_of_village.is_some());
        assert!(app.worlds.fishing.cast);
        assert_eq!(app.worlds.fishing.rod_damage, 4);
        let restored_tnt = crate::world::block_entity::tnt::snapshot_primed();
        assert_eq!(restored_tnt.len(), 1);
        assert_eq!(restored_tnt[0].fuse, 53);
        assert_eq!(
            restored_tnt[0].position,
            cgmath::Vector3::new(4.5, 71.0, -2.5)
        );
        assert_eq!(
            restored_tnt[0].velocity,
            cgmath::Vector3::new(0.1, 0.2, -0.05)
        );
        assert!(restored_tnt[0].owner.is_none());
        let restored_orbs = crate::entity::xp_orb::with_xp_orbs(|list| list.clone());
        assert_eq!(restored_orbs.len(), 2, "orbes persistées sans doublon");
        assert_eq!(restored_orbs[0].value, 7);
        assert_eq!(restored_orbs[0].count, 2);
        assert_eq!(restored_orbs[0].health, 4);
        assert_eq!(restored_orbs[0].age, 77);
        assert_eq!(restored_orbs[0].velocity, cgmath::Vector3::new(-0.1, 0.2, 0.05));
        let restored_falling =
            crate::entity::falling_block::with_falling_blocks(|list| list.clone());
        assert_eq!(restored_falling.len(), 1, "bloc tombant restauré");
        assert_eq!(restored_falling[0].block_id, sand);
        assert_eq!(restored_falling[0].age, 11);
        assert_eq!(restored_falling[0].fall_distance, 2.5);
        assert!(restored_falling[0].hurts_entities);
        assert_eq!(restored_falling[0].fall_damage_per_distance, 0.5);
        assert_eq!(restored_falling[0].fall_damage_max, 20);
        assert_eq!(
            restored_falling[0].velocity,
            cgmath::Vector3::new(0.05, -0.4, 0.0)
        );
        crate::entity::boss::with_area_effect_clouds(|clouds| {
            assert_eq!(clouds.len(), 1, "nuage d'effet restauré sans doublon");
            let cloud = &clouds[0];
            assert_eq!(cloud.position(), cgmath::Vector3::new(6.5, 70.0, 6.5));
            assert_eq!(cloud.radius(), 2.5);
            assert_eq!(cloud.wait_time(), 10);
            assert_eq!(cloud.tick_count(), 7);
            assert_eq!(cloud.potion(), Some("minecraft:swiftness"));
            assert_eq!(cloud.effects().len(), 1);
            assert_eq!(cloud.effects()[0].id, "minecraft:poison");
            assert_eq!(cloud.effects()[0].duration, 120);
            assert_eq!(cloud.rng_state(), 0x5EED_C10D);
        });
        assert_eq!(
            app.world
                .lock()
                .map(|world| world.pois().len())
                .unwrap_or(0),
            1,
            "un seul POI (aucun doublon)"
        );
        crate::world::block_entity::tnt::clear_primed();
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::falling_block::clear_falling_blocks();
        crate::entity::boss::clear_area_effect_clouds();
    }

    /// Monde Java : `save_world` ne crée jamais `entities.json` / `poi.json`
    /// (l'état dynamique passe uniquement par l'export Anvil).
    #[test]
    fn save_world_java_ne_cree_pas_les_sidecars_natifs() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = format!("__test_java_sidecars_{}_{}", std::process::id(), nanos);
        let path = saves::world_path(&dir);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("level.dat"), b"nbt invalide").unwrap();
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world_saves.push(saves::WorldSave {
            name: "Java".into(),
            dir: dir.clone(),
            format: saves::WorldFormat::Java,
            ..saves::WorldSave::default()
        });
        app.save_world();
        assert!(!path.join("entities.json").exists());
        assert!(!path.join("poi.json").exists());
        assert!(!path.join("states.json").exists());
        assert!(!path.join(saves::PLAYER_SAVE_FILE).exists());
        assert!(!path.join(saves::PROGRESS_SAVE_FILE).exists());
        std::fs::remove_dir_all(&path).ok();
    }

    /// Cache de lumière : le second chargement du même monde restaure la
    /// lumière depuis `light.bin` (aucun recalcul) et produit le même résultat.
    #[test]
    fn chargement_reutilise_le_cache_de_lumiere() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "LightCache".into(),
            seed: 4242,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("lightcache", &mut save);
        let loaded = load_world_blocking(save.clone(), 2);
        let path = saves::dimension_path(&dir, Dimension::Overworld).join(saves::LIGHT_CACHE_FILE);
        assert!(path.is_file(), "cache écrit après le premier chargement");
        let cache_size = std::fs::metadata(&path).unwrap().len();
        assert!(cache_size > 0);
        let reference: Vec<(i32, i32, Vec<u8>)> =
            {
                let mut keys: Vec<_> = loaded.world.chunks.keys().copied().collect();
                keys.sort_unstable();
                keys.into_iter()
                    .filter_map(|k| {
                        loaded.world.chunks.get(&k).and_then(|a| {
                            a.lock().ok().map(|c| (k.0, k.1, c.light_slice().to_vec()))
                        })
                    })
                    .collect()
            };
        drop(loaded);

        let warm = load_world_blocking(save, 2);
        assert!(
            warm.world.light_pending_chunks().is_empty(),
            "cache consommé, rien à recalculer"
        );
        for (cx, cz, light) in reference {
            let arc = warm.world.chunks.get(&(cx, cz)).expect("chunk rechargé");
            assert_eq!(
                arc.lock().unwrap().light_slice(),
                &light[..],
                "lumière identique pour ({cx},{cz})"
            );
        }
        cleanup(&dir);
    }

    /// **Cooldown de portail décompté chaque tick** (`Entity.processPortalCooldown`) :
    /// `try_portal_travel` est appelé à chaque tick de jeu ; même hors portail,
    /// le délai de 300 ticks doit retomber à zéro.
    #[test]
    fn portal_cooldown_decroit_a_chaque_tick() {
        let mut app = test_app();
        app.portal_state.mark_travelled();
        assert_eq!(app.portal_state.cooldown(), 300);
        for remaining in (0..300).rev() {
            assert!(!app.try_portal_travel(), "aucun portail autour du joueur");
            assert_eq!(app.portal_state.cooldown(), remaining);
        }
        assert!(!app.portal_state.in_cooldown(), "cooldown écoulé");
    }

    /// `install_java_dragon_fight` : les entités `minecraft:end_crystal` de
    /// l'End Java (`DIM1/entities`) alimentent le combat (9 cristaux si un
    /// pilier est détruit) avec `BeamTarget`/`ShowBottom` relus.
    #[test]
    fn install_java_dragon_fight_utilise_les_cristaux_importes() {
        use mc_anvil::nbt::{self, Tag};

        let dir = std::env::temp_dir().join(format!(
            "mc-session-java-crystals-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(dir.join("DIM1/entities")).unwrap();
        let data = Tag::Compound(vec![
            ("LevelName".to_string(), Tag::String("java".to_string())),
            ("DataVersion".to_string(), Tag::Int(3465)),
            (
                "DragonFight".to_string(),
                Tag::Compound(vec![(
                    "ExitPortalLocation".to_string(),
                    Tag::IntArray(vec![0, 61, 0]),
                )]),
            ),
        ]);
        let root = nbt::Root::new(Tag::Compound(vec![("Data".to_string(), data)]));
        std::fs::write(dir.join("level.dat"), nbt::write_gzip(&root).unwrap()).unwrap();
        let spikes = crate::world::gen::chunk_gen::end_spikes(42);
        let mut entities = Vec::new();
        for (index, spike) in spikes.iter().take(9).enumerate() {
            let mut fields: Vec<(String, Tag)> = vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:end_crystal".to_string()),
                ),
                (
                    "UUID".to_string(),
                    Tag::IntArray(vec![200 + index as i32, 4, 3, 2]),
                ),
                (
                    "Pos".to_string(),
                    Tag::List {
                        elem_type: 6,
                        items: vec![
                            Tag::Double(spike.center_x as f64 + 0.5),
                            Tag::Double((spike.height + 1) as f64 - 64.0),
                            Tag::Double(spike.center_z as f64 + 0.5),
                        ],
                    },
                ),
                (
                    "ShowBottom".to_string(),
                    Tag::Byte(if index == 0 { 0 } else { 1 }),
                ),
            ];
            if index == 0 {
                fields.push((
                    "BeamTarget".to_string(),
                    Tag::Compound(vec![
                        ("X".to_string(), Tag::Int(1)),
                        ("Y".to_string(), Tag::Int(70)),
                        ("Z".to_string(), Tag::Int(2)),
                    ]),
                ));
            }
            entities.push(Tag::Compound(fields));
        }
        mc_anvil::region::write_region(
            dir.join("DIM1/entities/r.0.0.mca"),
            &[mc_anvil::region::ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 1,
                nbt: nbt::Root::new(Tag::Compound(vec![(
                    "Entities".to_string(),
                    Tag::List {
                        elem_type: 10,
                        items: entities,
                    },
                )])),
            }],
        )
        .unwrap();

        let save = saves::WorldSave {
            name: "JavaCrystals".into(),
            seed: 42,
            format: saves::WorldFormat::Java,
            path: dir.clone(),
            ..saves::WorldSave::default()
        };
        let mut app = test_app();
        app.install_java_dragon_fight(&save, Dimension::End);
        let fight = app.worlds.end_fight.as_ref().expect("combat installé");
        assert_eq!(fight.crystals.len(), 9, "9 cristaux importés");
        assert_eq!(fight.crystals_alive, 9);
        assert_eq!(fight.crystals[0].beam_target, Some([1, 134, 2]));
        assert!(!fight.crystals[0].show_bottom);
        assert!(fight.crystals[1].beam_target.is_none());
        assert!(fight.crystals[1].show_bottom);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cycle sauvegarde → chargement d'un monde natif : `player.json` et
    /// `progress.json` restaurent position/rotation, vie, absorption, faim
    /// (tickTimer), XP (seed comprise), effets avec `hiddenEffect` chaîné,
    /// inventaire + `ItemMeta`, advancements, statistiques et livre de recettes.
    #[test]
    fn native_player_progress_save_load_cycle() {
        use crate::container::recipe_book::{self, BookTab, RecipeBookType};
        use crate::entity::effect::{ActiveEffect, ActiveEffects};
        use crate::inventory::{ItemStack, OFFHAND_SLOT};
        use crate::minecraft_data::ItemMeta;
        use crate::world::java_stats::JavaAdvancement;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        recipe_book::reset_session();

        let mut save = saves::WorldSave {
            name: "PlayerCycle".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("player_cycle", &mut save);
        let mut app = test_app();
        app.finish_world_load(load_world_blocking(save.clone(), 1));

        // Position / rotation.
        let position = Point3::new(3.25, 4.0, -2.75);
        {
            let player = app.player.as_mut().expect("joueur");
            player.position = position;
            player.prev_position = position;
            player.camera.yaw = 123.5;
            player.camera.pitch = -21.25;
            player.camera.target_yaw = 123.5;
            player.camera.target_pitch = -21.25;
            player.prev_yaw = 123.5;
            player.prev_pitch = -21.25;
            player.body_yaw = 123.5;
            player.prev_body_yaw = 123.5;
            player.snap_render_state();
        }
        // Vie, absorption, invulnérabilité, faim + tickTimer.
        app.player_health.health = 13.5;
        app.player_health.set_absorption(4.5);
        app.player_health.invulnerable = 7;
        app.player_health.fire_ticks = 33;
        app.player_health.shield_cooldown = 12;
        app.player_health.food.set_food_level(12);
        app.player_health.food.set_saturation(3.5);
        app.player_health.food.set_exhaustion(2.25);
        app.player_health.food.set_tick_timer(17);
        app.player_health.food.set_last_food_level(13);
        // XP + XpSeed + tracker de hurleurs sculk.
        app.worlds.experience.set_from_java(17, 0.25, 420);
        app.worlds.xp_seed = Some(987_654);
        app.world
            .lock()
            .unwrap()
            .local_player
            .tracker = crate::world::block_entity::sculk_shrieker::WardenSpawnTracker::new(
            240, 3, 77,
        );
        // Effets avec chaîne `hiddenEffect` (Speed I 100 ticks → Speed II 50).
        let mut effects = ActiveEffects::default();
        effects.add(ActiveEffect {
            id: "minecraft:speed".into(),
            amplifier: 0,
            duration: 100,
            ambient: true,
            show_particles: false,
            show_icon: false,
        });
        effects.add(ActiveEffect {
            id: "minecraft:speed".into(),
            amplifier: 1,
            duration: 50,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        app.worlds.effects = effects.clone();

        // Inventaire : hotbar, sac, armure, main secondaire + ItemMeta.
        let stone = crate::world::chunk::BLOCK_STONE;
        app.inventory.slots[2] = ItemStack::new(stone, 10);
        let sword_id =
            crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let mut sword_meta = ItemMeta::new();
        sword_meta.add("sharpness", 3);
        sword_meta.custom_name = Some("Lame".into());
        sword_meta.damage = 7;
        sword_meta.unbreakable = true;
        app.inventory.slots[15] = ItemStack {
            id: sword_id,
            count: 1,
            item: true,
            damage: 7,
        };
        app.inventory.set_meta(15, Some(sword_meta.clone()));
        let boots_id =
            crate::minecraft_data::item_id_by_name("iron_boots").unwrap() as u16;
        let mut boots_meta = ItemMeta::new();
        boots_meta.add("protection", 2);
        app.inventory.slots[36] = ItemStack::new_item(boots_id, 1);
        app.inventory.set_meta(36, Some(boots_meta.clone()));
        let shield_id =
            crate::minecraft_data::item_id_by_name("shield").unwrap() as u16;
        let mut shield_meta = ItemMeta::new();
        shield_meta.custom_name = Some("Bouclier".into());
        app.inventory.slots[OFFHAND_SLOT] = ItemStack::new_item(shield_id, 1);
        app.inventory.set_meta(OFFHAND_SLOT, Some(shield_meta.clone()));
        app.inventory.hotbar_selected = 2;

        // Curseur d'une fenêtre ouverte au moment de la sauvegarde.
        let cursor_id = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let mut cursor_meta = ItemMeta::new();
        cursor_meta.custom_name = Some("Curseur".into());
        let mut open = Container::new(ContainerKind::PlayerInventory);
        open.cursor = ItemStack::new_item(cursor_id, 3);
        open.cursor_meta = Some(cursor_meta.clone());
        app.container = Some(open);

        // Advancements horodatés.
        app.worlds.java_advancements = vec![
            JavaAdvancement {
                id: "minecraft:story/root".into(),
                done: true,
                criteria: std::collections::BTreeMap::from([(
                    "crafting_table".to_string(),
                    "2026-01-02 03:04:05 +0000".to_string(),
                )]),
            },
            JavaAdvancement {
                id: "minecraft:adventure/root".into(),
                done: false,
                criteria: std::collections::BTreeMap::new(),
            },
        ];
        // Statistiques.
        {
            let mut stats = statistics::stats();
            stats.play_ticks = 4321;
            stats.deaths = 2;
            stats.jumps = 9;
            stats.picked_items.insert(1, 7);
            stats.mob_kills_by_kind.insert("minecraft:zombie", 4);
        }
        // Livre de recettes : recette connue + réglages.
        let planks = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("oak_planks.json"))
            .expect("recette planches");
        recipe_book::learn(planks);
        recipe_book::set_open(RecipeBookType::Crafting, true);
        recipe_book::set_selected_tab(RecipeBookType::Crafting, BookTab::CraftingBuilding);
        recipe_book::toggle_filter(RecipeBookType::Crafting);
        recipe_book::set_search("plan");
        recipe_book::set_page(RecipeBookType::Crafting, 1);
        recipe_book::set_search_focused(true);

        app.save_world();
        let root = saves::world_path(&dir);
        assert!(root.join(saves::PLAYER_SAVE_FILE).is_file(), "player.json");
        assert!(
            root.join(saves::PROGRESS_SAVE_FILE).is_file(),
            "progress.json"
        );
        let disk_progress = saves::load_progress_save(&root).expect("progress.json lisible");
        assert_eq!(
            disk_progress.statistics.as_ref().map(|s| s.play_ticks),
            Some(4321)
        );

        // Rechargement complet dans une nouvelle App.
        let mut app2 = test_app();
        let written = saves::list()
            .into_iter()
            .find(|s| s.dir == dir)
            .expect("monde listé");
        app2.finish_world_load(load_world_blocking(written, 1));

        let player = app2.player.as_ref().expect("joueur rechargé");
        assert_eq!(player.position, position, "position restaurée");
        assert_eq!(player.camera.yaw, 123.5, "yaw restauré");
        assert_eq!(player.camera.pitch, -21.25, "pitch restauré");
        assert_eq!(player.camera.target_yaw, 123.5);
        assert_eq!(player.prev_yaw, 123.5);
        assert_eq!(app2.player_health.health, 13.5);
        assert_eq!(app2.player_health.absorption_amount(), 4.5);
        assert_eq!(app2.player_health.invulnerable, 7);
        assert_eq!(app2.player_health.fire_ticks, 33);
        assert_eq!(app2.player_health.shield_cooldown, 12);
        assert_eq!(app2.player_health.food.food_level(), 12);
        assert_eq!(app2.player_health.food.saturation_level(), 3.5);
        assert_eq!(app2.player_health.food.exhaustion_level(), 2.25);
        assert_eq!(app2.player_health.food.tick_timer(), 17);
        assert_eq!(app2.player_health.food.last_food_level(), 13);
        assert_eq!(app2.worlds.experience.level, 17);
        assert!((app2.worlds.experience.progress - 0.25).abs() < 1e-6);
        assert_eq!(app2.worlds.experience.total, 420);
        assert_eq!(app2.worlds.xp_seed, Some(987_654));
        assert_eq!(
            app2.world.lock().unwrap().local_player.tracker,
            crate::world::block_entity::sculk_shrieker::WardenSpawnTracker::new(240, 3, 77),
            "warden_spawn_tracker restauré depuis player.json"
        );
        let speed = app2
            .worlds
            .effects
            .get("minecraft:speed")
            .expect("effet Speed restauré");
        assert_eq!((speed.amplifier, speed.duration), (1, 50));
        assert!(speed.show_particles && speed.show_icon && !speed.ambient);
        let hidden = app2
            .worlds
            .effects
            .hidden_effect("minecraft:speed")
            .expect("hiddenEffect restauré");
        assert_eq!((hidden.amplifier, hidden.duration), (0, 100));
        assert!(hidden.ambient && !hidden.show_particles && !hidden.show_icon);
        assert_eq!(app2.worlds.effects, effects, "chaîne d'effets identique");

        assert_eq!(app2.inventory.slots[2], ItemStack::new(stone, 10));
        let sword = app2.inventory.slots[15];
        assert_eq!((sword.id, sword.count, sword.item, sword.damage), (sword_id, 1, true, 7));
        assert_eq!(
            app2.inventory.meta(15),
            Some(&sword_meta),
            "ItemMeta de l'épée conservée"
        );
        assert_eq!(app2.inventory.slots[36].id, boots_id);
        assert_eq!(app2.inventory.meta(36), Some(&boots_meta));
        assert_eq!(app2.inventory.slots[OFFHAND_SLOT].id, shield_id);
        assert_eq!(app2.inventory.meta(OFFHAND_SLOT), Some(&shield_meta));
        assert_eq!(app2.inventory.hotbar_selected, 2);
        // Curseur restauré dans le premier emplacement libre (aucune fenêtre
        // ouverte au chargement) avec sa métadonnée.
        assert_eq!(app2.inventory.slots[0].id, cursor_id);
        assert_eq!(app2.inventory.slots[0].count, 3);
        assert_eq!(app2.inventory.meta(0), Some(&cursor_meta));

        assert_eq!(app2.worlds.java_advancements.len(), 2);
        let story = app2
            .worlds
            .java_advancements
            .iter()
            .find(|a| a.id == "minecraft:story/root")
            .expect("advancement restauré");
        assert!(story.done);
        assert_eq!(
            story.criteria.get("crafting_table").map(String::as_str),
            Some("2026-01-02 03:04:05 +0000")
        );
        let adventure = app2
            .worlds
            .java_advancements
            .iter()
            .find(|a| a.id == "minecraft:adventure/root")
            .expect("advancement non obtenu restauré");
        assert!(!adventure.done);

        let stats = statistics::snapshot();
        assert_eq!(stats.play_ticks, 4321);
        assert_eq!(stats.deaths, 2);
        assert_eq!(stats.jumps, 9);
        assert_eq!(stats.picked_items.get(&1), Some(&7));
        assert_eq!(
            stats.mob_kills_by_kind.get("minecraft:zombie"),
            Some(&4)
        );

        assert!(recipe_book::is_known(planks), "recette connue restaurée");
        assert!(recipe_book::is_open(RecipeBookType::Crafting));
        assert_eq!(
            recipe_book::selected_tab(RecipeBookType::Crafting),
            BookTab::CraftingBuilding
        );
        assert_eq!(recipe_book::page(RecipeBookType::Crafting), 1);
        assert!(recipe_book::filter_craftable(RecipeBookType::Crafting));
        assert_eq!(recipe_book::search(), "plan");
        assert!(recipe_book::search_focused());
        assert!(recipe_book::is_seeded());

        recipe_book::reset_session();
        cleanup(&dir);
    }

    /// Ancien `level.json` sans `player.json`/`progress.json` : chargement
    /// rétrocompatible, toutes les valeurs du joueur et de la progression
    /// repartent des défauts Vanilla (aucune fuite de la session précédente).
    #[test]
    fn legacy_world_without_sidecar_uses_defaults() {
        use crate::container::recipe_book::{self, RecipeBookType};
        use crate::entity::effect::{ActiveEffect, ActiveEffects};
        use crate::inventory::ItemStack;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        recipe_book::reset_session();

        let mut save = saves::WorldSave {
            name: "LegacyDefaults".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("legacy_defaults", &mut save);
        let root = saves::world_path(&dir);
        assert!(!root.join(saves::PLAYER_SAVE_FILE).exists());
        assert!(!root.join(saves::PROGRESS_SAVE_FILE).exists());

        let mut app = test_app();
        // État « sale » d'une session précédente.
        app.player_health.health = 3.0;
        app.player_health.set_absorption(2.0);
        app.player_health.food.set_food_level(1);
        app.player_health.food.set_tick_timer(5);
        app.worlds.experience.set_from_java(9, 0.5, 100);
        app.worlds.xp_seed = Some(7);
        let mut effects = ActiveEffects::default();
        effects.add(ActiveEffect {
            id: "minecraft:haste".into(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        app.worlds.effects = effects;
        app.inventory.slots[0] = ItemStack::new(crate::world::chunk::BLOCK_STONE, 5);
        app.inventory.hotbar_selected = 3;
        app.worlds.java_advancements = vec![crate::world::java_stats::JavaAdvancement {
            id: "minecraft:story/root".into(),
            done: true,
            criteria: Default::default(),
        }];
        {
            let mut stats = statistics::stats();
            stats.play_ticks = 999;
            stats.deaths = 5;
            stats.jumps = 3;
        }
        let planks = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("oak_planks.json"))
            .expect("recette planches");
        recipe_book::learn(planks);
        recipe_book::set_open(RecipeBookType::Crafting, true);

        app.finish_world_load(load_world_blocking(save, 1));

        let player = app.player.as_ref().expect("joueur");
        assert_eq!(
            player.position,
            Point3::new(0.5, 4.0, 0.5),
            "spawn du monde (aucune position sauvegardée)"
        );
        assert_eq!(player.camera.yaw, 0.0);
        assert_eq!(app.player_health.health, 20.0);
        assert_eq!(app.player_health.absorption_amount(), 0.0);
        assert_eq!(app.player_health.food.food_level(), 20);
        assert_eq!(app.player_health.food.saturation_level(), 5.0);
        assert_eq!(app.player_health.food.exhaustion_level(), 0.0);
        assert_eq!(app.player_health.food.tick_timer(), 0);
        assert_eq!(app.worlds.experience, Default::default());
        assert_eq!(app.worlds.xp_seed, None);
        assert_eq!(app.worlds.effects.iter().count(), 0);
        assert!(app.inventory.slots.iter().all(|stack| stack.is_empty()));
        assert_eq!(app.inventory.hotbar_selected, 0);
        assert!(app.worlds.java_advancements.is_empty());
        assert!(!recipe_book::is_known(planks), "livre réinitialisé");
        assert!(!recipe_book::is_open(RecipeBookType::Crafting));
        assert!(!recipe_book::is_seeded());
        let stats = statistics::snapshot();
        assert_eq!(stats.play_ticks, 0);
        assert_eq!(stats.deaths, 0);
        assert_eq!(stats.jumps, 0);

        recipe_book::reset_session();
        cleanup(&dir);
    }

    /// `start_world` relit la dimension de `player.json` : un joueur sauvegardé
    /// dans le Nether rouvre directement le Nether, à sa position sauvegardée.
    #[test]
    fn start_world_restores_saved_dimension() {
        use crate::world::gen::dimension::Dimension;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "SavedDimension".into(),
            seed: 42,
            world_type: saves::WORLD_TYPE_FLAT,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("saved_dimension", &mut save);
        let root = saves::world_path(&dir);
        let saved_player = saves::PlayerSave {
            dimension: Some("minecraft:the_nether".into()),
            position: Some(saves::SavedVec3::new(7.5, 80.0, -9.5)),
            ..saves::PlayerSave::default()
        };
        saves::write_player_save(&root, &saved_player).unwrap();

        let mut app = test_app();
        app.render_distance = 1;
        app.game_state = GameState::SelectWorld;
        app.start_world(&save);
        let loaded = app
            .worlds
            .loading
            .as_ref()
            .expect("chargement lancé")
            .rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("worker dimension");
        app.worlds.loading = None;
        app.finish_world_load(loaded);

        assert_eq!(
            app.world.lock().unwrap().dimension,
            Dimension::Nether,
            "dimension sauvegardée restaurée"
        );
        let player = app.player.as_ref().expect("joueur");
        assert_eq!(player.position, Point3::new(7.5, 80.0, -9.5));
        cleanup(&dir);
    }

    /// Benchmark manuel (ignoré par défaut) : chargement froid puis chaud à
    /// 32 chunks de distance de rendu, avec tailles du cache.
    /// `cargo test -p minecraft_rs chargement_froid_chaud_32 -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark long (32 chunks de rayon)"]
    fn chargement_froid_chaud_32() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut save = saves::WorldSave {
            name: "Bench32".into(),
            seed: 42,
            ..saves::WorldSave::default()
        };
        let dir = temp_world("bench32", &mut save);
        let t0 = std::time::Instant::now();
        let cold = load_world_blocking(save.clone(), 32);
        let cold_ms = t0.elapsed().as_millis();
        let chunks = cold.world.chunks.len();
        drop(cold);
        let path = saves::dimension_path(&dir, Dimension::Overworld).join(saves::LIGHT_CACHE_FILE);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let t1 = std::time::Instant::now();
        let warm = load_world_blocking(save, 32);
        let warm_ms = t1.elapsed().as_millis();
        eprintln!(
            "[BENCH] {chunks} chunks : froid {cold_ms} ms, chaud {warm_ms} ms, cache {} octets",
            size
        );
        cleanup(&dir);
    }
}
