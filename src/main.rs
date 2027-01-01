// rustasium - moteur Minecraft-like en Rust
// Beaucoup d'API "publiques" servent au fur et à mesure du développement : on
// désactive les avertissements de code mort/imports pour garder la console propre.
#![allow(dead_code)]
#![allow(unused_imports)]
#![allow(unused_variables)]
#![allow(unused_assignments)]
#![allow(unused_mut)]

mod advancements;
mod alert;
mod app;
mod assets;
mod audio;
mod chatscreen;
mod command;
mod confirm;
mod confirm_link;
mod container;
mod credits;
mod data;
mod death;
mod entity;
mod experiments;
mod gamerules;
mod gui_layout;
mod input;
mod inventory;
mod keybinds;
mod language;
mod listentry;
mod menu;
mod minecraft_data;
mod network;
mod onboarding;
mod options;
mod pause;
mod physics;
mod redstone;
mod registry;
mod render;
#[cfg(test)]
mod shader_validation;
mod saves;
mod servers;
mod sharetolan;
mod social;
mod statistics;
mod telemetry;
mod ui;
mod verbose;
mod world;

use assets::extract_vanilla_assets;
use cgmath::{perspective, Deg, Matrix4, Point3, SquareMatrix, Vector3};
use container::{Container, ContainerKind, SlotRef};
use entity::{mob::Mob, ItemEntity};
use input::{
    handle_keyboard_input, handle_mouse_input, handle_mouse_motion, handle_scroll,
    input_to_actions, Action, InputState,
};
use inventory::Inventory;
use physics::{PlayerInput, PlayerPhysics};
use render::Renderer;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowAttributes},
};
use world::mesher::GreedyMesher;
use world::raycast::raycast_from_camera;
use world::world::{AsyncMesher, World};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameState {
    MainMenu,
    Playing,
    Paused,
    Settings,
    /// Inventaire plein ouvert (touche E)
    Inventory,
    /// Table de craft ouverte
    Crafting,
    /// Fourneau ouvert
    Furnace,
    /// Sous-écran d'options (Video, Sounds, …)
    OptionsSub,
    /// Sélection du monde (Singleplayer)
    SelectWorld,
    /// Liste des serveurs (Multiplayer)
    Multiplayer,
    /// Création d'un monde (Singleplayer)
    CreateWorld,
    /// Édition / ajout d'un serveur (Multiplayer)
    EditServer,
    /// Connexion directe à un serveur (Multiplayer)
    DirectJoinServer,
    /// Édition des règles de jeu (CreateWorld → More)
    GameRules,
    /// Sélection des data packs (CreateWorld → More)
    DataPacks,
    /// Dialogue de confirmation (ConfirmScreen)
    Confirm,
    /// Contrôles : touches (KeyBindsScreen)
    KeyBinds,
    /// Sélection de la langue (LanguageSelectScreen)
    Language,
    /// Crédits & attribution (CreditsAndAttributionScreen)
    Credits,
    /// Confidentialité / télémétrie (TelemetryInfoScreen)
    Telemetry,
    /// Expériences (CreateWorld → More)
    Experiments,
    /// Ouvrir en LAN (Pause)
    ShareToLan,
    /// Statistiques (Pause → Statistics)
    Statistics,
    /// Écran du premier lancement (AccessibilityOnboardingScreen)
    Onboarding,
    /// Advancements (Pause → Advancements)
    Advancements,
    /// Interactions sociales (SocialInteractionsScreen)
    SocialInteractions,
    /// Popup d'avertissement (PopupScreen)
    Popup,
}

/// Action déclenchée par « Oui » dans une confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfirmAction {
    None,
    DeleteWorld(usize),
    DeleteServer(usize),
    /// Ouvre `confirm_link_url` (lien de confiance ou lien de chat).
    OpenLink,
}

/// Résultat d'une génération de monde en arrière-plan (thread worker).
///
/// `World` est `Send` (test `app::session::tests::world_and_mesh_are_send`) :
/// génération **et** maillage initial sont faits hors du thread principal, seul
/// l'upload GPU (`rebuild_chunk_meshes`) reste sur le thread de rendu.
struct LoadedWorld {
    save: saves::WorldSave,
    world: World,
    /// Blocs modifiés relus du disque (rejoués avant le maillage).
    modified_blocks: Vec<[i64; 4]>,
    spawn_pos: Point3<f32>,
    /// Entités Java (mobs/items) à instancier après le chargement.
    java_entities: Vec<world::java::JavaEntity>,
    /// Joueur Java (vie, faim, inventaire, orientation) à appliquer après les
    /// remises à zéro du chargement.
    java_player: Option<world::java_player::JavaPlayerState>,
    /// Block entities Java à importer dans le registre runtime.
    java_block_entities: Vec<world::java_block_entities::JavaBlockEntity>,
    /// Erreur d'import Java : ne jamais jouer/sauvegarder un monde de secours
    /// à la place du monde demandé.
    java_error: Option<String>,
}

/// Voyage de portail en cours : la dimension d'arrivée est chargée dans le
/// worker du canal de `WorldLoadState`, puis `App::finish_portal_load` calcule
/// le portail de sortie et installe le monde (le thread de rendu reste fluide
/// pendant la génération, écran `multiplayer.downloadingTerrain`).
struct PortalLoad {
    target_dim: crate::world::gen::dimension::Dimension,
    from_dim: crate::world::gen::dimension::Dimension,
    in_end_portal: bool,
    pos: Point3<f64>,
}

/// Chargement de monde en cours (`GenericDirtMessageScreen`).
///
/// Le worker envoie le monde prêt sur le canal ; `app/frame.rs` le récupère
/// sans bloquer (`try_recv`) et termine l'installation.
struct WorldLoadState {
    rx: std::sync::mpsc::Receiver<LoadedWorld>,
    /// Écran d'origine : `GenericDirtMessageScreen.shouldCloseOnEsc() = false`,
    /// donc l'écran reste affiché (et l'état d'origine est réimposé).
    origin: GameState,
    /// Titre affiché (`selectWorld.data_read` ou `createWorld.preparing`).
    title: String,
    /// Instant de départ (mesure du chargement, `MC_PERF`).
    started: Instant,
}

/// Boss suivi par le gameplay solo (dragon / wither).
///
/// Le modèle pur vit dans `entity::boss` et ne connaît ni `World` ni `App` ;
/// ce runtime garde le lien avec le mob rendu (`Mob::boss_id`) et les derniers
/// événements consommés (sons, projectiles, XP, butin).
#[derive(Debug, Clone)]
pub struct BossRuntime {
    /// Identifiant stable, stocké dans `Mob::boss_id`.
    pub id: u32,
    /// Modèle de boss (dragon ou wither).
    pub boss: crate::entity::boss::Boss,
    /// Dernière phase observée (HUD/debug).
    pub last_phase: crate::entity::boss::BossPhase,
}

/// Projectile de boss en vol (boule de feu du dragon / crâne du wither).
///
/// Les projectiles Vanilla ne sont pas dans `entity::projectile` (flèches,
/// œufs, boules de neige uniquement) : ce runtime porte la physique
/// `AbstractHurtingProjectile` (accélération `direction × 0.1`, inertie
/// 0.95 / 0.73 crâne bleu / 0.8 dans l'eau), les impacts bloc/joueur et les
/// effets `onHit` (nuage du dragon, explosion rayon 1.0 du crâne).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BossProjectileRuntime {
    pub kind: crate::entity::boss::BossProjectile,
    pub position: cgmath::Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au tick précédent (rendu interpolé).
    pub prev_position: cgmath::Vector3<f32>,
    pub direction: cgmath::Vector3<f32>,
    /// `Entity.getDeltaMovement()` : vitesse courante du projectile
    /// (`AbstractHurtingProjectile` : `v_0 = 0`, puis
    /// `v_{n+1} = (v_n + direction × 0.1) × inertie`).
    pub velocity: cgmath::Vector3<f32>,
    /// Ticks restants avant disparition.
    pub life: i32,
}

/// Événements de raid consommés par le gameplay (aucun affichage ici).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaidEvent {
    Started {
        center: [i32; 3],
        level: u8,
        total_waves: u32,
    },
    Wave {
        wave: u32,
        total: u32,
        mobs: u32,
    },
    IllagerKilled,
    VillagerKilled,
    Victory {
        level: u8,
    },
    Loss,
}

/// État des écrans de gestion des mondes (SelectWorld / EditWorld / chargement).
///
/// **Choix d'architecture** : EditWorld et l'écran de chargement sont des
/// *modaux* au-dessus de SelectWorld/CreateWorld (champs `edit_world` /
/// `loading`) au lieu de nouvelles variantes de `GameState` — `gui.rs` et
/// `keyboard.rs` (fichiers d'autres agents, hors périmètre) matchent
/// `GameState` exhaustivement et seraient cassés par
/// `GameState::EditWorld` / `GameState::LoadingWorld`. Le dessin des deux
/// écrans est fait par `app/frame.rs` par-dessus `build_gui` (même mécanisme
/// que le DeathScreen) et le routage des clics par `click_worlds.rs`.
///
/// Regroupé en un seul champ d'`App` pour garder `app/mod.rs` (partagé avec les
/// autres agents) aussi stable que possible.
#[derive(Default)]
struct WorldsUi {
    /// Indice du villageois dont l'écran de commerce est ouvert (mise à jour
    /// de `Mob.villager` à la fermeture).
    open_villager: Option<usize>,
    /// Scroll (px) de la liste SelectWorld (`AbstractSelectionList`).
    scroll: f64,
    /// Dernier clic dans la liste (index du monde, instant) : double-clic = jouer
    /// (`WorldListEntry.mouseClicked`, délai 250 ms).
    last_click: Option<(usize, Instant)>,
    /// Écran EditWorld ouvert au-dessus de SelectWorld.
    edit_world: Option<ui::screens::edit_world::EditWorldState>,
    /// Snapshot des game rules pris à l'ouverture de l'écran GameRules
    /// (`EditGameRulesScreen` édite une copie) — restauré sur Cancel.
    rules_snapshot: Option<gamerules::GameRules>,
    /// Chargement de monde en arrière-plan (`GenericDirtMessageScreen`).
    loading: Option<WorldLoadState>,
    /// Voyage de portail associé au chargement en cours (sinon création/ouverture).
    portal_load: Option<PortalLoad>,
    /// Difficulté du monde courant (0..3) — persistée et relue, pas encore
    /// simulée par le gameplay (aucun dégât de mob).
    difficulty: usize,
    /// `LevelSettings.allowCommands()` du monde courant — relu au chargement ;
    /// aucun système de permission n'existe encore (les commandes passent
    /// toujours), donc le drapeau est conservé/documenté seulement.
    allow_cheats: bool,
    /// Type de monde du monde courant (index `saves::WORLD_TYPES`) : `flat`
    /// aplatit les chunks (cf. `app::session::fill_flat_chunk`).
    world_type: usize,
    /// Type de monde choisi dans CreateWorld (cycle `selectWorld.mapType`).
    create_world_type: usize,
    /// `CreateFlatWorldScreen` ouvert par le bouton Customize (superflat).
    create_flat_editor: Option<ui::screens::flat_world::FlatWorldState>,
    /// `PresetFlatWorldScreen` ouvert depuis `CreateFlatWorldScreen`.
    create_flat_presets: Option<ui::screens::flat_world::PresetFlatWorldState>,
    /// `CreateBuffetWorldScreen` ouvert par le bouton Customize (biome unique).
    create_biome_editor: Option<ui::screens::single_biome::SingleBiomeState>,
    /// Générateur superflat appliqué par « Done » (`WorldCreationUiState.updateDimensions`).
    create_flat_settings: Option<ui::screens::flat_world::FlatGeneratorSettings>,
    /// Biome fixe appliqué par « Done » (preset `single_biome_surface`).
    create_biome: Option<String>,
    /// Data packs sélectionnés dans CreateWorld (`DataPackConfig`, persisté dans
    /// `level.json` — sans effet moteur : aucun système de packs).
    data_packs: Vec<String>,
    /// Expérience du joueur courant (importée d'un monde Java ; native = vide).
    ///
    /// **Emplacement** : ces deux champs vivent dans `WorldsUi` (défini dans ce
    /// fichier, initialisé par `WorldsUi::default()` dans `app/mod.rs`) et non
    /// directement dans `App` : `app/mod.rs` appartient à un autre lot et son
    /// littéral d'initialisation ne peut pas être étendu ici. L'accès public
    /// reste `app.worlds.experience` / `app.worlds.effects`.
    ///
    /// L'XP n'est **pas simulée** : l'état importé (`XpLevel`/`XpP`/`XpTotal`)
    /// est affiché tel quel et conservé jusqu'au prochain chargement de monde.
    pub experience: crate::entity::experience::Experience,
    /// `Player.XpSeed` (graine d'enchantement), conservé tel quel par
    /// `player.json` ; absent du modèle `Experience` (plumbing minimal).
    pub xp_seed: Option<i32>,
    /// Effets de statut actifs (importés ou persistés dans `player.json`).
    pub effects: crate::entity::effect::ActiveEffects,
    /// `Player.LastDeathLocation` (`GlobalPos` : dimension, bloc en
    /// coordonnées moteur) — cible de la boussole de récupération, persistée
    /// dans `player.json` et le NBT Java `LastDeathLocation`.
    pub last_death_location: Option<(String, [i32; 3])>,
    /// Statistiques du joueur Java (`stats/<uuid>.json`) — `None` pour un monde
    /// natif, lu à la fin du chargement (`finish_world_load`).
    pub java_stats: Option<crate::world::java_stats::JavaStats>,
    /// Advancements du joueur Java (`advancements/<uuid>.json`), triés par id ;
    /// vide pour un monde natif.
    pub java_advancements: Vec<crate::world::java_stats::JavaAdvancement>,
    /// `CreditsAndAttributionScreen` : la vue défilement (`WinScreen`) est
    /// ouverte depuis le bouton « Credits » (même écran, pas de nouvel état).
    ///
    /// **Emplacement** : comme `experience`/`effects` ci-dessus, ce champ vit
    /// dans `WorldsUi` (`WorldsUi::default()` dans `app/mod.rs`) parce que
    /// `app/mod.rs` n'appartient pas à ce lot et que son littéral
    /// d'initialisation ne peut pas être étendu. Accès :
    /// `app.worlds.credits_scroll_view`.
    credits_scroll_view: bool,
    /// `game_state == Credits` à la frame précédente : détecte l'entrée dans
    /// l'écran pour réarmer la vue à trois boutons (`about_to_wait`).
    credits_active: bool,
    /// Écran de retour mémorisé pendant la vue défilement (le `credits_prev`
    /// public est temporairement détourné pour que le rendu existant de
    /// `app/gui.rs` choisisse `WinScreen`).
    credits_return: Option<GameState>,
    /// Boss actifs (dragon/wither invoqués ou présents dans le monde).
    pub bosses: Vec<BossRuntime>,
    /// Projectiles de boss en vol.
    pub boss_projectiles: Vec<BossProjectileRuntime>,
    /// Derniers événements de boss consommés (borné, debug/HUD futur).
    pub boss_events: Vec<crate::entity::boss::BossEvent>,
    /// Compteur d'ids de boss (jamais réutilisé pendant une session).
    pub next_boss_id: u32,
    /// Combat du dragon de l'End (`EndDragonFight`) : cristaux, portail de
    /// sortie, œuf, passerelles et `DragonRespawnAnimation`. `None` hors de
    /// l'End ou avant la première visite. Non persisté (l'état du monde — blocs
    /// du podium, de l'œuf et des passerelles — l'est).
    pub end_fight: Option<crate::entity::boss::DragonFight>,
    /// Raids de village en cours/terminés.
    pub raids: crate::world::raid::RaidManager,
    /// Niveau de Bad Omen actif sur le joueur (0 = absent).
    pub bad_omen: u8,
    /// Effet Héros du village après une victoire.
    pub hero_of_village: Option<crate::world::raid::HeroOfTheVillage>,
    /// Journal borné des événements de raid.
    pub raid_events: Vec<RaidEvent>,
    /// Graine déterministe des raids (dérivée du monde au 1er déclenchement).
    pub raid_seed: u64,
    /// Bateaux actifs (physique + sièges).
    pub boats: Vec<world::vehicle::Boat>,
    /// Cadres d'objet et tableaux (entités décoratives, état monde).
    pub decorations: Vec<crate::entity::decoration::Decoration>,
    /// Armor stands (entités `LivingEntity` décoratives, état monde).
    pub armor_stands: Vec<crate::entity::armor_stand::ArmorStand>,
    /// Wagonnets actifs (physique + inventaire éventuel).
    pub minecarts: Vec<world::vehicle::Minecart>,
    /// Événements de véhicules du/des derniers ticks (borné).
    pub vehicle_events: Vec<world::vehicle::VehicleEvent>,
    /// Spawner du marchand errant (`WanderingTraderSpawner` : délais/chance).
    pub wandering_trader_spawner: crate::world::wandering_trader::WanderingTraderSpawner,
    /// Spawner de phantoms (`PhantomSpawner` : minuterie `nextTick`).
    pub phantom_spawner: crate::world::custom_spawners::PhantomSpawner,
    /// Spawner de patrouilles de pillards (`PatrolSpawner` : minuterie).
    pub patrol_spawner: crate::world::custom_spawners::PatrolSpawner,
    /// Spawner de chats de village/hutte (`CatSpawner` : minuterie).
    pub cat_spawner: crate::world::custom_spawners::CatSpawner,
    /// Siège de zombies de village (`VillageSiege` : état transitoire).
    pub village_siege: crate::world::custom_spawners::VillageSiege,
    /// Partie de pêche courante (canne lancée ou non).
    pub fishing: world::fishing::FishingState,
    /// Événements de pêche consommés (borné).
    pub fishing_events: Vec<world::fishing::FishingEvent>,
    /// XP de pêche cumulée créditée au joueur.
    pub fishing_xp: u32,
    /// Perroquet sur l'épaule gauche (`Player.ShoulderEntityLeft`).
    pub shoulder_left: Option<crate::entity::shoulder::ShoulderParrot>,
    /// Perroquet sur l'épaule droite (`Player.ShoulderEntityRight`).
    pub shoulder_right: Option<crate::entity::shoulder::ShoulderParrot>,
    /// `Player.timeEntitySatOnShoulder` : tick monde de la dernière pose.
    pub shoulder_time: u64,
    /// Éclairs actifs (`LightningBolt`) : état serveur + rendu de la frame.
    pub lightnings: Vec<crate::entity::lightning::LightningBolt>,
    /// `ClientLevel.skyFlashTime` : 0 = aucun flash, 2..1 = flash restant
    /// (décrémenté à chaque tick par `entity::lightning::tick_sky_flash`).
    pub sky_flash_time: i32,
}

struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    world: Arc<Mutex<World>>,
    mesher: Option<AsyncMesher>,
    /// Décoration des chunks streamés hors du thread principal (features).
    decorator: Option<world::world::AsyncDecorator>,
    player: Option<PlayerPhysics>,
    mvp_matrix: [[f32; 4]; 4],
    proj_matrix: [[f32; 4]; 4],
    /// Projection de la main 1ʳᵉ personne : `getFov(camera, partialTick,
    /// false)` = FOV **fixe 70°** (`GameRenderer.renderItemInHand`), distincte
    /// de la projection du monde.
    hand_proj_matrix: [[f32; 4]; 4],
    /// `ItemInHandRenderer.mainHandHeight` : hauteur de la main principale
    /// (1 = levée, 0 = baissée pendant un changement d'item).
    hand_main_height: f32,
    /// `ItemInHandRenderer.oMainHandHeight` (tick précédent).
    hand_o_main_height: f32,
    /// `ItemInHandRenderer.mainHandItem` : identité (`id`, `item`) de la pile
    /// suivie pour l'animation d'équipement (`ItemStack.matches` simplifié).
    hand_main_item: Option<(u16, bool)>,
    /// `Gui.vignetteBrightness` (suivi lissé de la lumière locale).
    vignette_brightness: f32,
    /// `Gui.toolHighlightTimer` : ticks restants du nom d'item tenu affiché
    /// au-dessus de la hotbar (0 = rien).
    tool_highlight_timer: i32,
    /// `Gui.lastToolHighlight` : pile suivie pour détecter un changement.
    tool_highlight: crate::inventory::ItemStack,
    /// Nom d'affichage courant (`lastToolHighlight.getHoverName()`).
    tool_highlight_name: String,
    /// Couleur de rareté du nom (`ItemStack.getRarity().color`).
    tool_highlight_color: [f32; 4],
    frame_count: u32,
    last_fps_time: Instant,
    input_state: InputState,
    prev_input_state: InputState,
    mouse_grabbed: bool,
    /// Inventaire du joueur (remplace l'ancien selected_block)
    inventory: Inventory,
    /// Barres d'action sauvegardées du créatif (`HotbarManager`, `hotbar.nbt`).
    /// Encadré pour ne pas grossir `App` sur la pile des tests (9×9 piles +
    /// `ItemMeta`).
    creative_hotbars: Box<crate::container::creative_hotbars::HotbarManager>,
    last_rebuild_time: Instant,
    targeted_block: Option<(i32, i32, i32)>,
    targeted_face: Option<world::chunk::Face>,
    // `GameRenderer.fov` / `oldFov` : modificateur de FOV lissé (× champ de
    // base), mis à jour à chaque tick client par `tick_fov`.
    fov: f32,
    prev_fov: f32,
    /// `LocalPlayer.deathTime` (0..20) : progression de l'animation de mort,
    /// utilisée par `bobHurt` / `getFov` (plafonnée comme Vanilla).
    death_time: i32,
    // Game state machine
    game_state: GameState,
    prev_game_state: Option<GameState>,
    // Menu selection
    menu_selected: usize,
    settings_selected: usize,
    // Settings values
    render_distance: i32,
    // Caméra panoramique du menu principal (angle d'orbite)
    menu_cam_angle: f32,
    // Horodatage de la frame précédente (pour dt réel)
    last_frame_time: Instant,
    /// Prochaine frame autorisée quand `MaxFramerate` impose une limite
    /// (`RenderSystem.limitDisplayFPS`) ; `None` = pas de limite, la frame
    /// suivante est redemandée immédiatement (`ControlFlow::Poll`).
    next_redraw_at: Option<Instant>,
    // Protocole MC_PERF : durées de frame (ms) des 30 dernières secondes.
    perf_frames: std::collections::VecDeque<(Instant, f32)>,
    perf_update_ms: f32,
    perf_tick_max_ms: f32,
    /// `/debug start` : instant de départ + tick du monde
    /// (`MinecraftServer.debugCommandProfiler`).
    debug_profiler: Option<(Instant, i64)>,
    /// Profileur continu du pie chart F3+Maj (`fpsPieProfiler`) : actif tant
    /// que `renderDebug && renderDebugCharts` est vrai, cumule les frames.
    pie_profiler: render::profiler::ActiveProfiler,
    pie_profiler_enabled: bool,
    /// Derniers résultats affichés (`fpsPieResults` de la frame précédente).
    pie_results: Option<render::profiler::ProfileResults>,
    /// Chemin courant dans le pie chart (`debugPath`, ex. `root\u{1e}tick`).
    pie_path: String,
    /// `/function` en cours d'exécution via une commande différée
    /// (`ServerFunctionManager.ExecutionContext`) : appel et profondeur.
    command_function_call: Option<u64>,
    command_function_depth: Option<u32>,
    /// `/return` dans une fonction :abandon des commandes restantes du même
    /// appel à profondeur >= seuil (consommé par le lot de commandes en cours).
    function_return_abort: Option<(u64, u32)>,
    /// Fonctions récompense d'advancements (`AdvancementRewards.grant`) en
    /// attente de planification quand le mutex du monde était déjà tenu par
    /// l'appelant (`apply_advancement_trigger` peut être appelé sous verrou).
    pending_advancement_functions: Vec<String>,
    // Accumulateur pour la physique à tick fixe (20 TPS)
    tick_accumulator: f32,
    // Animation de marche du joueur (`LivingEntity.walkAnimation` +
    // `tickCount`) : mise à jour à chaque tick par `app/frame.rs` avec la
    // distance parcourue (`calculateEntityAnimation`), lue au rendu avec le
    // `partialTick` (`LivingEntityRenderer`).
    player_walk: render::models::WalkAnimation,
    /// `AbstractClientPlayer.elytraRotX/Y/Z` : rotations lissées des ailes
    /// d'élytre du joueur (mise à jour à chaque frame × 0,1).
    player_elytra_rot: [f32; 3],
    /// Tampons de la boucle de rendu réutilisés d'une frame à l'autre :
    /// positions de requête, lumières groupées (`get_light_world_batch_into`)
    /// et lignes bloc+état+lumière des block entities. Aucune allocation par
    /// frame pour ces lectures.
    frame_scratch_positions: Vec<(i32, i32, i32)>,
    frame_scratch_lights: Vec<u8>,
    frame_scratch_block_rows: Vec<(u16, u16, u8)>,
    /// `LocalPlayer.waterVisionTime` (0..=600) : avance dans `aiStep` les yeux
    /// dans l'eau (+1/tick, +10 en spectateur, −10 hors de l'eau) et alimente
    /// `getWaterVision` (Conduit Power + brouillard sous l'eau).
    player_water_vision_time: i32,
    // Chunks déjà envoyés au mesher (évite les requêtes redondantes)
    mesh_requests: std::collections::HashSet<crate::world::world::SectionKey>,
    // Écran de debug F3
    debug_open: bool,
    // F3 maintenu (F3+F4 : changement de mode de jeu, comme Vanilla)
    f3_held: bool,
    // `KeyboardHandler.handledDebugKey` : un combo F3+X a consommé l'appui.
    debug_key_handled: bool,
    // Alt maintenu (`renderFpsChart` = F3 + Alt, `KeyboardHandler.java:395`)
    alt_held: bool,
    // Front montant de `key.drop` (Q), pour ne pas jeter à chaque répétition.
    drop_key_held: bool,
    // Écran `GameModeSwitcherScreen` (F3+F4) : index d'icône 0..3.
    gm_switcher_open: bool,
    gm_hovered: usize,
    // Vue : 0 = 1ère personne, 1 = 3ème arrière, 2 = 3ème avant (F5)
    camera_mode: u8,
    /// `/spectate <target>` : entité suivie par la caméra du joueur
    /// spectateur (`Minecraft.cameraEntity` / `Player.setCamera`). `None` =
    /// caméra sur le joueur local.
    spectate_target: Option<crate::command::dispatcher::CommandEntity>,
    // Chat
    chat_open: bool,
    chat_input: String,
    /// Journal du chat (lignes colorées) — remplace l'ancien `Vec<(String, f32)>`.
    chat_messages: chatscreen::ChatLog,
    /// Historique des messages/commandes envoyés (le plus récent en dernier),
    /// façon `ChatComponent.getRecentChat()` (plafond 100).
    chat_history: Vec<String>,
    /// Index de navigation dans l'historique (`ChatScreen.historyPos`) ;
    /// `chat_history.len()` = « après la fin » (brouillon).
    chat_history_pos: usize,
    /// Brouillon conservé en remontant dans l'historique (`historyBuffer`).
    chat_history_buffer: String,
    // Liste des joueurs (Tab)
    tab_open: bool,
    player_name: String,
    /// Menu spectateur (`SpectatorMenu` 1.20.1) : overlay de hotbar ouvert au
    /// clic droit/molette en mode spectateur.
    pub spectator_menu: crate::ui::screens::spectator::SpectatorMenu,
    // Texte du splash (tiré de assets/minecraft/texts/splashes.txt)
    splash: String,
    // État persistant des options + écran de sous-options
    opts: options::OptionsState,
    options_sub: options::SubScreen,
    options_scroll: f64,
    // Écran Singleplayer (SelectWorld) : recherche
    world_search: String,
    world_search_focused: bool,
    // Dernière valeur de l'option plein écran (pour ne changer que sur modification)
    last_fullscreen: bool,
    // Singleplayer : sauvegardes de mondes + sélection + création
    world_saves: Vec<saves::WorldSave>,
    world_selected: Option<usize>,
    world_entries: Vec<(usize, String, String)>,
    /// Écrans de mondes (scroll, EditWorld, chargement, règles de jeu…) —
    /// voir [`WorldsUi`].
    worlds: WorldsUi,
    create_name: String,
    create_seed: String,
    create_gamemode: usize,
    create_focus: u8,
    create_tab: usize,
    create_difficulty: usize,
    create_allow_cheats: bool,
    create_structures: bool,
    create_bonus: bool,
    // Blocs modifiés (minés/posés) du monde courant + dossier de sauvegarde.
    // Valeur = **ID d'état** de bloc (registre Prismarine), pas un ID de bloc :
    // les orientations (escaliers, dalles, portes…) survivent au rechargement.
    modified_blocks: std::collections::HashMap<(i32, i32, i32), u16>,
    world_dir: Option<String>,
    /// `ServerLevel.noSave` (`/save-off` / `/save-on`) : sauvegarde
    /// automatique désactivée ; `/save-all` force toujours l'écriture.
    no_save: bool,
    /// Compteur de ticks serveur (`MinecraftServer.tickCount`) : déclenche
    /// l'autosave toutes les 6000 ticks (`AUTOSAVE_INTERVAL`).
    autosave_ticks: u64,
    /// Indicateur de sauvegarde automatique (`Gui.autosaveIndicatorValue` /
    /// `lastAutosaveIndicatorValue`, `Gui.tickAutosaveIndicator`) affiché en
    /// bas à droite si `showAutosaveIndicator` est actif.
    autosave_indicator: crate::ui::hud::AutosaveIndicator,
    // Multiplayer : liste de serveurs + édition
    servers: Vec<servers::ServerEntry>,
    server_selected: Option<usize>,
    server_entries: Vec<(usize, String, String)>,
    edit_name: String,
    edit_ip: String,
    edit_pack: usize,
    edit_focus: u8,
    edit_index: Option<usize>,
    direct_ip: String,
    // Règles de jeu (EditGameRulesScreen)
    game_rules: gamerules::GameRules,
    rules_scroll: f64,
    rules_focus: Option<String>,
    rules_edit: String,
    // Confirmation (ConfirmScreen)
    confirm_title: String,
    confirm_lines: Vec<String>,
    confirm_yes: String,
    confirm_no: String,
    confirm_action: ConfirmAction,
    confirm_prev: Option<GameState>,
    /// URL de la `ConfirmLinkScreen` ouverte (`None` pour un `ConfirmScreen` normal).
    confirm_link_url: Option<String>,
    /// Lien de confiance (`true` : libellés `chat.link.confirmTrusted` /
    /// `chat.link.open` / `gui.cancel`, sans avertissement).
    confirm_link_trusted: bool,
    // Key Binds
    keybinds_scroll: f64,
    keybinds_selected: Option<usize>,
    keybinds_prev: GameState,
    // Language
    language_selected: usize,
    language_scroll: f64,
    language_prev: GameState,
    // Écran de packs (Data Packs / Resource Packs)
    packs_return: GameState,
    packs_available: Vec<(String, String)>,
    packs_selected: Vec<(String, String)>,
    packs_title: String,
    // Crédits
    credits_lines: Vec<String>,
    credits_scroll: f64,
    credits_prev: GameState,
    // Telemetry / Experiments / LAN
    telemetry_level: usize,
    telemetry_prev: GameState,
    experiments_packs: Vec<experiments::ExperimentPack>,
    experiments_prev: GameState,
    lan_state: sharetolan::ShareToLanState,
    chat_unread: bool,
    /// État du voyage inter-dimensions (`PortalForcer` : cooldown 300 ticks).
    portal_state: world::block::portal::PortalTravelState,
    /// Défilement du chat (nombre de lignes remontées, `ChatComponent.scrollChat`).
    chat_scroll: usize,
    // Statistiques
    stats_scroll: f64,
    stats_tab: usize,
    stat_blocks_mined: u64,
    stat_items_picked: u64,
    /// L'écran d'accueil du 1er lancement a-t-il été vu ?
    onboarding_done: bool,
    // Slider en cours de glissement (opt, rect en pixels)
    dragging_slider: Option<(options::Opt, [f32; 4])>,
    // Popup d'avertissement
    popup_title: String,
    popup_lines: Vec<String>,
    popup_b1: String,
    popup_b2: String,
    popup_prev: GameState,
    // Advancements
    adv_tab: usize,
    adv_empty: bool,
    adv_prev: GameState,
    // Social Interactions (SocialInteractionsScreen)
    social_prev: GameState,
    social_tab: usize,
    social_scroll: f64,
    social_search: String,
    social_search_focused: bool,
    social_selected: Option<String>,
    social_players: Vec<social::SocialPlayer>,
    social_manager: social::PlayerSocialManager,
    // État au démarrage
    spawn_pos: cgmath::Point3<f32>,
    // Rebuild GPU nécessaire ?
    needs_rebuild: bool,
    // Moteur audio (None si pas de périphérique)
    audio: Option<audio::AudioEngine>,
    // Minage (durée selon la dureté)
    mining_target: Option<(i32, i32, i32)>,
    mining_progress: f32,
    /// `MultiPlayerGameMode.destroyDelay` (5 ticks entre deux blocs).
    destroy_cooldown: f32,
    /// Mode de jeu (**`gamerules::GameMode`** : survie, créatif, aventure,
    /// spectateur ; défaut survie). Persisté dans `level.json` et relu au
    /// chargement. Tous les comportements dérivent de ses helpers
    /// (`can_break`, `can_place`, `can_interact`, `has_collision`, `can_fly`,
    /// `is_creative_like`), plus jamais de test `== 1` dans le gameplay.
    game_mode: gamerules::GameMode,
    /// Fenêtre de double-tap du saut, en ticks (Vanilla `flyToggleTimer` = 7) :
    /// un second appui pendant la fenêtre bascule le vol (créatif/spectateur).
    fly_toggle_window: i32,
    /// Le saut était-il maintenu au tick précédent ? (front montant du
    /// double-tap, détection au tick 20 Hz).
    prev_jump: bool,
    /// `doMobSpawning` false a-t-il déjà purgé les mobs existants ? Purge
    /// **une fois** au chargement / au changement de règle (`app/mobs.rs`),
    /// pour que `/summon` reste possible règle éteinte.
    mob_spawning_purged: bool,
    /// Délai de répétition du clic droit maintenu, en ticks (Vanilla
    /// `MultiPlayerGameMode.rightClickDelay` = 4).
    right_click_delay: i32,
    // PRNG léger (drops, etc.)
    rng: u32,
    // Fenêtre de conteneur ouverte (inventaire E 2x2 / établi 3x3)
    container: Option<Container>,
    // Entités d'items au sol (drops pilotés par blockLoot.json)
    items: Vec<ItemEntity>,
    /// Mobs vivants (P5a) : physique + IA à 20 Hz, rendus chaque frame par
    /// `renderer.set_entities` (`app/mobs.rs`).
    mobs: Vec<Mob>,
    /// Ticks restants avant le prochain cycle de spawn de mobs (1 cycle/s,
    /// `entity::spawn::SPAWN_INTERVAL_TICKS`).
    mob_spawn_cooldown: i32,
    /// Heure du monde en ticks (0 = début du jour, 6000 = midi, 13000 = nuit…).
    /// À déplacer dans `World` quand le cycle jour/nuit arrivera.
    world_time: i64,
    /// Météo : 0 = clair, 1 = pluie, 2 = orage.
    weather: u8,
    /// Durée restante de la météo en ticks (-1 = durée par défaut Vanilla) —
    /// non simulée pour l'instant.
    weather_time: i64,
    /// `Level.oRainLevel`/`rainLevel` + `oThunderLevel`/`thunderLevel`
    /// (`ServerLevel.advanceWeatherCycle` : ±0.01 par tick, `getRainLevel`).
    weather_levels: crate::render::weather::WeatherLevels,
    /// `LevelRenderer.ticks` (compteur de rendu, graine de `tickRain`),
    /// incrémenté à chaque tick de jeu indépendamment de `world_time`.
    level_render_ticks: i32,
    /// `LevelRenderer.rainSoundTime` (`weather.rain` / `.above`).
    rain_sound: crate::audio::RainSoundState,
    /// Bordure du monde (`WorldBorder` 1.20.1) : centre, taille interpolée,
    /// buffer/dégâts et avertissements ; `/worldborder` et `level.json` (clés
    /// `Border*` de `level.dat`) la pilotent.
    world_border: world::world_border::WorldBorder,
    /// Sommeil dans un lit (`Player.startSleepInBed` / `ServerPlayer.tick`) :
    /// compteur, lit occupé et point de réapparition. Le passage au lit, la
    /// caméra et le fondu sont appliqués par `app/gameplay.rs` / `app/gui.rs`.
    sleep: crate::entity::sleep::SleepState,
    /// Dernier `PlayerHealth.hurt_events` observé par le tick de sommeil :
    /// tout dégât encaissé réveille (`LivingEntity.hurt` → `stopSleeping`).
    sleep_last_hurt: u64,
    /// Vie du joueur (P5b) : PV (20), invulnérabilité 10 ticks, régénération
    /// naturelle (+1 PV / 4 s). Alimentée par les dégâts des mobs
    /// (`app/frame.rs` → `player_health.apply_damage`), mort à 0 PV gérée par
    /// [`App::check_player_death`] (mêmes effets que `/kill`).
    player_health: entity::health::PlayerHealth,
    /// Attributs du joueur (`Player.createAttributes` + instances créées par
    /// `/attribute` ou le NBT `Attributes`, cf. `entity::attributes`).
    player_attributes: entity::attributes::AttributeMap,
    /// État joueur Java importé (inventaire d'origine, pour préserver le NBT
    /// des piles inchangées lors de l'export). `None` pour un monde natif.
    java_player_source: Option<world::java_player::JavaPlayerState>,
    /// NBT brut des block entities Java importées, par position moteur
    /// (`y` interne). Sert à préserver les champs inconnus à l'export.
    java_block_entity_raw: std::collections::HashMap<(i32, i32, i32), mc_anvil::nbt::Tag>,
    /// NBT brut des **mobs** Java importés, par UUID (les items/véhicules ne
    /// sont pas réécrits). Sert à mettre à jour position/vie sans perdre le
    /// reste du NBT.
    java_entity_raw: std::collections::HashMap<[i32; 4], mc_anvil::nbt::Tag>,
    /// Inventaires de coffre de l'Ender par UUID de joueur (`EnderItems` dans
    /// `playerdata` Java ; sidecar natif `ender_chest.json`).
    ender_chests: world::block_entity::ender_chest::EnderChestRegistry,
    /// Écran de mort ouvert (`/kill` ou PV à 0) : `app/frame.rs` dessine
    /// `death.rs` tant que ce drapeau est vrai.
    dead: bool,
    /// Frames écoulées depuis la mort (délai des boutons du DeathScreen).
    death_ticks: u32,
    /// Message de mort construit à la dernière mort (`CombatTracker
    /// .getDeathMessage`), affiché comme `causeOfDeath` de l'écran de mort
    /// (`DeathScreen.setCauseOfDeath`). `None` si `showDeathMessages` est faux.
    death_cause: Option<String>,
    /// Source de dégâts à associer au prochain `mob_damage` appliqué par
    /// `app/frame.rs` (`update_mobs` agrège les coups du tick et perd
    /// l'espèce de l'attaquant dans son `Option<f32>`).
    pending_mob_damage_source: Option<entity::damage_source::DamageSource>,
    /// Suivi des critères de scoreboard en lecture seule
    /// (`ServerPlayer.lastRecorded*` : santé, faim, air, armure, XP, niveau).
    scoreboard_criteria: crate::world::scoreboard::ScoreboardCriteriaTracker,
    /// Titre / sous-titre / action bar du HUD (`/title`, `Gui.title` et
    /// `overlayMessageString`) : textes convertis + minuterie Vanilla.
    title_display: crate::ui::hud::TitleDisplay,
}

/// `App::default()` == `App::new()` (les tests et le HUD lisent l'état XP/effets
/// sur une instance par défaut, vide).
impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// Choisit un splash aléatoire dans `assets/minecraft/texts/splashes.txt`.
fn load_splash() -> String {
    if let Ok(text) = std::fs::read_to_string("assets/minecraft/texts/splashes.txt") {
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        if !lines.is_empty() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0) as usize;
            return lines[nanos % lines.len()].to_string();
        }
    }
    // Repli Vanilla (première entrée de `texts/splashes.txt`).
    "As seen on TV!".to_string()
}

/// Copie les vignettes `saves/<monde>/icon.png` dans l'atlas GUI, sous
/// `assets/minecraft/textures/gui/world_icons/<index>.png` (nom d'atlas
/// `minecraft_textures_gui_world_icons_<index>`). L'index est celui de
/// `saves::list()`, le même que `App::world_saves` / `world_entries`.
fn prepare_world_icons() {
    let dir = std::path::Path::new("assets/minecraft/textures/gui/world_icons");
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    for (i, save) in saves::list().iter().enumerate() {
        let src = std::path::Path::new(&save.dir).join("icon.png");
        if src.is_file() {
            let _ = std::fs::copy(src, dir.join(format!("{i}.png")));
        }
    }
}

#[tokio::main]
async fn main() {
    extract_vanilla_assets();
    prepare_world_icons();

    // Charge les données Minecraft (Prismarine) — IDs officiels
    let loaded = minecraft_data::init();

    // Redstone : injecte le registre de blocs et les accesseurs d'états (le
    // module est pur et a besoin de ces tables pour classifier/résoudre).
    redstone::install_block_registry(minecraft_data::id_by_name, minecraft_data::block_name);
    redstone::install_state_accessors(
        world::block::property,
        world::block::state_with_over,
        world::block::default_state,
    );
    if std::env::var("MC_STATS").is_ok() {
        if loaded {
            eprintln!(
                "[DATA] Prismarine chargé : {} blocs, {} items, {} recettes",
                minecraft_data::block_count(),
                minecraft_data::item_count(),
                minecraft_data::recipe_count()
            );
            eprintln!(
                "[DATA] hitbox oak_slab  = {:?}",
                minecraft_data::collision_boxes(539)
            );
            eprintln!(
                "[DATA] hitbox oak_stairs= {:?}",
                minecraft_data::collision_boxes(176)
            );
            eprintln!(
                "[DATA] hardness stone={} diamond_ore={}",
                minecraft_data::hardness(1),
                minecraft_data::hardness(179)
            );
            eprintln!("[DATA] drops oak_leaves = {:?}", minecraft_data::drops(82));
        } else {
            eprintln!("[DATA] minecraft_data_json absent — fallback interne");
        }
        // Test : 2x2 planches → table de craft
        let mut g = [0u16; 9];
        let planks = crate::world::chunk::BLOCK_OAK_PLANKS;
        g[0] = planks;
        g[1] = planks;
        g[3] = planks;
        g[4] = planks;
        eprintln!("[CRAFT] 2x2 oak_planks -> {:?}", container::find_recipe(&g));
    }

    let event_loop = EventLoop::new().expect("Impossible de créer l'event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new();
    // Les ouvertures directes (`MC_OPEN_WORLD`/`MC_OPEN_SAVE`) sont lancées
    // dans `resumed`, une fois le renderer et l'atlas de textures initialisés
    // (cf. `open_startup_world_from_env`) : les charger ici lançait le worker
    // de maillage avant `setup_registry` et corrompait les UV des chunks.
    // Charger les options tout de suite pour que `render_distance` soit la
    // bonne valeur au démarrage.
    if std::env::var("MC_OPEN_WORLD").is_ok() || std::env::var("MC_OPEN_SAVE").is_ok() {
        app.opts.ensure_loaded();
        app.ensure_creative_hotbars_loaded();
        app.apply_options();
    }
    event_loop
        .run_app(&mut app)
        .expect("Erreur dans la boucle d'événements");
}
