// redstone/registry.rs - Classification des blocs redstone + heuristiques.
//
// Le module est **pur** : il ne connaît pas les IDs du moteur. L'appelant
// injecte une fois :
//   - `id_of(nom)`  : nom technique Prismarine → ID de bloc ;
//   - `name_of(id)` : ID de bloc → nom technique Prismarine.
// Câblage moteur attendu :
// ```ignore
// redstone::install_block_registry(
//     crate::minecraft_data::id_by_name,
//     crate::minecraft_data::block_name,
// );
// ```
//
// Toutes les familles (boutons, plaques, poudre…) sont résolues à
// l'installation. Sans registre, `kind()` renvoie [`Kind::Unknown`] et le
// module est inerte.
//
// Les heuristiques `default_is_solid` / `default_is_pushable` imitent Vanilla
// (`BlockState.isSolidBlock` / `PistonBaseBlock.isPushable`) à partir des
// **noms** de blocs ; l'intégration peut les surcharger via les méthodes
// fournies de [`super::RedstoneWorld`] (données de collision / block entities).
use std::sync::OnceLock;

use super::props;

/// Familles de blocs redstone reconnues.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Registre non installé : le bloc est inconnu du module.
    Unknown,
    /// Bloc sans comportement redstone porté ici.
    Other,
    Wire,
    Torch,
    WallTorch,
    Repeater,
    Comparator,
    Lever,
    Button,
    Plate,
    Piston,
    StickyPiston,
    PistonHead,
    MovingPiston,
    Observer,
    Lamp,
    RedstoneBlock,
    /// Distributeur (`DispenserBlock` : `triggered` + tick 4).
    Dispenser,
    /// Goutteur (`DropperBlock`, même déclenchement).
    Dropper,
    /// TNT (`TntBlock` : explose au signal).
    Tnt,
    /// Détecteur de lumière du jour (`DaylightDetectorBlock`).
    DaylightDetector,
    /// Bloc cible (`TargetBlock`).
    Target,
    /// Bloc de note (`NoteBlock`).
    NoteBlock,
    /// Rail simple (aucun comportement redstone).
    Rail,
    /// Rail propulsé (`PoweredRailBlock` : propagation 8 blocs).
    PoweredRail,
    /// Rail détecteur (`DetectorRailBlock` : alimenté par un wagonnet).
    DetectorRail,
    /// Rail activateur (`ActivatorRailBlock`).
    ActivatorRail,
    /// Cloche (`BellBlock` : sonne sur front montant, n'émet pas).
    Bell,
    /// Hopper (`HopperBlock` : `enabled` = `!hasNeighborSignal`, n'émet pas).
    Hopper,
    /// Jukebox (`JukeboxBlock` : signal 15 tant qu'un disque joue).
    Jukebox,
    /// Capteur sculk (`SculkSensorBlock` / `CalibratedSculkSensorBlock` :
    /// `power` 0..15, signal fort vers le bas seulement ; le calibré exclut en
    /// plus la direction `facing` en signal faible).
    SculkSensor,
    /// Paratonnerre (`LightningRodBlock` : 15 pendant 8 ticks après impact).
    LightningRod,
    /// Fil de déclenchement (`TripWireBlock` : connexions, `powered` 10 ticks,
    /// `disarmed` aux cisailles).
    Tripwire,
    /// Crochet de fil de déclenchement (`TripWireHookBlock` : émet 15).
    TripwireHook,
    /// Porte (`DoorBlock` : `open`/`powered`, paire haut/bas).
    Door,
    /// Trappe (`TrapDoorBlock` : `open`/`powered`, bois ou fer).
    Trapdoor,
    /// Portillon (`FenceGateBlock` : `open`/`powered`, `in_wall`).
    FenceGate,
    /// Composteur (`ComposterBlock` : niveau 0-7, prêt 8).
    Composter,
    /// Chaudron (vide, eau/lave/neige poudreuse ; sortie analogique).
    Cauldron,
    /// Bloc de structure (`StructureBlock.neighborChanged` : front montant →
    /// `trigger`, via un hook de l'intégration).
    StructureBlock,
    /// Bureau de lecture (`LecternBlock` : `powered` émet 15 faible, fort vers
    /// le haut ; sortie analogique via `RedstoneWorld::lectern_analog_output`).
    Lectern,
    /// Bloc de commande (`CommandBlock.neighborChanged`/`tick` : powered,
    /// exécution via `CommandBlockRegistry`, sortie analogique successCount).
    CommandBlock,
}

/// IDs sentinelles (noms absents des données).
const NONE: u16 = u16::MAX;

struct Registry {
    name_of: fn(u16) -> &'static str,
    wire: u16,
    torch: u16,
    wall_torch: u16,
    repeater: u16,
    comparator: u16,
    lever: u16,
    buttons: Vec<u16>,
    plates: Vec<u16>,
    weighted_plates: Vec<u16>,
    piston: u16,
    sticky_piston: u16,
    piston_head: u16,
    moving_piston: u16,
    observer: u16,
    lamp: u16,
    redstone_block: u16,
    dispenser: u16,
    dropper: u16,
    tnt: u16,
    hopper: u16,
    daylight_detector: u16,
    target: u16,
    note_block: u16,
    rail: u16,
    powered_rail: u16,
    detector_rail: u16,
    activator_rail: u16,
    bell: u16,
    jukebox: u16,
    sculk_sensor: u16,
    calibrated_sculk_sensor: u16,
    lightning_rod: u16,
    tripwire: u16,
    tripwire_hook: u16,
    doors: Vec<u16>,
    trapdoors: Vec<u16>,
    fence_gates: Vec<u16>,
    composter: u16,
    cauldrons: Vec<u16>,
    structure_block: u16,
    lectern: u16,
    /// Les trois blocs de commande (impulse, chaîne, répétition).
    command_blocks: Vec<u16>,
    /// Blocs jamais poussés (obsidienne, bedrock, blocs à entité explicites).
    non_pushable: Vec<u16>,
    /// Blocs `PistonBehavior.DESTROY` (fluides, feu, plantes) : détruits par
    /// le piston au lieu d'être poussés.
    destroyable: Vec<u16>,
}

#[cfg(not(test))]
static REGISTRY: OnceLock<Registry> = OnceLock::new();

// En tests, chaque thread possède son propre registre : les tests `redstone`
// installent un registre factice tandis que les tests d'intégration du monde
// installent le registre de production, sans course sur un `OnceLock` global.
#[cfg(test)]
thread_local! {
    static REGISTRY: std::cell::RefCell<Option<&'static Registry>> =
        const { std::cell::RefCell::new(None) };
}

fn registry() -> Option<&'static Registry> {
    #[cfg(not(test))]
    {
        REGISTRY.get()
    }
    #[cfg(test)]
    {
        REGISTRY.with(|reg| *reg.borrow())
    }
}

/// Informations dérivées par bloc (famille redstone + heuristiques de nom),
/// mémorisées dans un cache direct-mappé par thread pour éviter de refaire la
/// chaîne de comparaisons et les recherches de suffixes à chaque lecture
/// redstone (`kind`, solidité et poussabilité sont consultées sur chaque
/// voisin de chaque pâte/édition). La clé porte l'adresse du registre courant :
/// en production le `OnceLock` est unique, en test chaque réinstallation
/// thread-local obtient une nouvelle allocation et invalide donc le cache.
#[derive(Clone, Copy)]
struct BlockInfo {
    kind: Kind,
    air_name: bool,
    solid_name: bool,
    block_entity_name: bool,
    listed_non_pushable: bool,
}

const BLOCK_INFO_CACHE_SLOTS: usize = 512;
const BLOCK_INFO_CACHE_MASK: usize = BLOCK_INFO_CACHE_SLOTS - 1;

#[derive(Clone, Copy)]
struct BlockInfoCacheEntry {
    registry_id: usize,
    block: u16,
    valid: bool,
    info: BlockInfo,
}

const EMPTY_BLOCK_INFO: BlockInfo = BlockInfo {
    kind: Kind::Unknown,
    air_name: false,
    solid_name: false,
    block_entity_name: false,
    listed_non_pushable: false,
};

const EMPTY_BLOCK_INFO_ENTRY: BlockInfoCacheEntry = BlockInfoCacheEntry {
    registry_id: 0,
    block: 0,
    valid: false,
    info: EMPTY_BLOCK_INFO,
};

thread_local! {
    static BLOCK_INFO_CACHE: std::cell::RefCell<[BlockInfoCacheEntry; BLOCK_INFO_CACHE_SLOTS]> =
        const { std::cell::RefCell::new([EMPTY_BLOCK_INFO_ENTRY; BLOCK_INFO_CACHE_SLOTS]) };
}

#[inline]
fn block_info_cache_slot(registry_id: usize, block: u16) -> usize {
    let h = (registry_id as u64)
        .wrapping_mul(0x9E37_79B1_85EB_CA87)
        .wrapping_add((block as u64).wrapping_mul(0x9E37_79B1));
    ((h ^ (h >> 32)) as usize) & BLOCK_INFO_CACHE_MASK
}

#[inline]
fn block_info(block: u16) -> Option<BlockInfo> {
    let reg = registry()?;
    let registry_id = reg as *const Registry as usize;
    let slot = block_info_cache_slot(registry_id, block);
    let hit = BLOCK_INFO_CACHE.with(|cache| {
        let e = cache.borrow()[slot];
        (e.valid && e.registry_id == registry_id && e.block == block).then_some(e.info)
    });
    if let Some(info) = hit {
        return Some(info);
    }
    let name = (reg.name_of)(block);
    let info = BlockInfo {
        kind: kind_slow(reg, block),
        air_name: matches!(name, "air" | "cave_air" | "void_air"),
        solid_name: !is_non_solid_name(name),
        block_entity_name: is_block_entity_name(name),
        listed_non_pushable: reg.non_pushable.contains(&block),
    };
    BLOCK_INFO_CACHE.with(|cache| {
        cache.borrow_mut()[slot] = BlockInfoCacheEntry {
            registry_id,
            block,
            valid: true,
            info,
        };
    });
    Some(info)
}

fn install_registry(reg: Registry) -> bool {
    #[cfg(not(test))]
    {
        REGISTRY.set(reg).is_ok()
    }
    #[cfg(test)]
    {
        // En test, chaque test (ré)installe son registre sur son thread : un
        // test d'intégration du monde (registre de production) et un test
        // `redstone` (registre factice) ne partagent jamais le même.
        REGISTRY.with(|slot| {
            *slot.borrow_mut() = Some(Box::leak(Box::new(reg)));
            true
        })
    }
}

fn resolve(id_of: fn(&str) -> Option<u16>, name: &str) -> u16 {
    id_of(name).unwrap_or(NONE)
}

fn resolve_all(id_of: fn(&str) -> Option<u16>, names: &[&str]) -> Vec<u16> {
    names.iter().filter_map(|n| id_of(n)).collect()
}

/// Noms des boutons 1.20.1 (pierre = 20 ticks, bois/bois noirci = 30).
const BUTTON_NAMES: &[&str] = &[
    "stone_button",
    "oak_button",
    "spruce_button",
    "birch_button",
    "jungle_button",
    "acacia_button",
    "cherry_button",
    "dark_oak_button",
    "mangrove_button",
    "bamboo_button",
    "crimson_button",
    "warped_button",
    "polished_blackstone_button",
];

/// Plaques de pression 1.20.1 (bool `powered`, tick 20) + pondérées (`power`,
/// tick 10).
const PLATE_NAMES: &[&str] = &[
    "stone_pressure_plate",
    "oak_pressure_plate",
    "spruce_pressure_plate",
    "birch_pressure_plate",
    "jungle_pressure_plate",
    "acacia_pressure_plate",
    "cherry_pressure_plate",
    "dark_oak_pressure_plate",
    "mangrove_pressure_plate",
    "bamboo_pressure_plate",
    "crimson_pressure_plate",
    "warped_pressure_plate",
    "polished_blackstone_pressure_plate",
];

const WEIGHTED_PLATE_NAMES: &[&str] = &[
    "light_weighted_pressure_plate",
    "heavy_weighted_pressure_plate",
];

/// Portes 1.20.1 (`DoorBlock`) : bois (ouverture à la main) et fer (redstone
/// uniquement). Les deux répondent au signal (`open`/`powered`).
const DOOR_NAMES: &[&str] = &[
    "oak_door",
    "spruce_door",
    "birch_door",
    "jungle_door",
    "acacia_door",
    "cherry_door",
    "dark_oak_door",
    "mangrove_door",
    "bamboo_door",
    "crimson_door",
    "warped_door",
    "iron_door",
];

/// Trappes 1.20.1 (`TrapDoorBlock`).
const TRAPDOOR_NAMES: &[&str] = &[
    "oak_trapdoor",
    "spruce_trapdoor",
    "birch_trapdoor",
    "jungle_trapdoor",
    "acacia_trapdoor",
    "cherry_trapdoor",
    "dark_oak_trapdoor",
    "mangrove_trapdoor",
    "bamboo_trapdoor",
    "crimson_trapdoor",
    "warped_trapdoor",
    "iron_trapdoor",
];

/// Portillons 1.20.1 (`FenceGateBlock`).
const FENCE_GATE_NAMES: &[&str] = &[
    "oak_fence_gate",
    "spruce_fence_gate",
    "birch_fence_gate",
    "jungle_fence_gate",
    "acacia_fence_gate",
    "cherry_fence_gate",
    "dark_oak_fence_gate",
    "mangrove_fence_gate",
    "bamboo_fence_gate",
    "crimson_fence_gate",
    "warped_fence_gate",
];

/// Chaudrons 1.20.1 (blocs distincts ; `level` seulement pour l'eau et la
/// neige poudreuse).
const CAULDRON_NAMES: &[&str] = &[
    "cauldron",
    "water_cauldron",
    "lava_cauldron",
    "powder_snow_cauldron",
];

/// Blocs non poussables : liste Vanilla explicite (`isPushable` :
/// obsidienne & co, dureté -1) + principaux blocs à entité 1.20.1.
/// Les familles (coffres de shulker, panneaux, bannières, têtes) sont
/// reconnues par suffixe dans [`is_block_entity_name`].
const NON_PUSHABLE_NAMES: &[&str] = &[
    // `isPushable` : refus explicite
    "obsidian",
    "crying_obsidian",
    "respawn_anchor",
    "reinforced_deepslate",
    // dureté -1 (`getDestroySpeed == -1`)
    "bedrock",
    "barrier",
    "structure_block",
    "structure_void",
    "jigsaw",
    "command_block",
    "chain_command_block",
    "repeating_command_block",
    "end_portal",
    "end_portal_frame",
    "end_gateway",
    "nether_portal",
    "light",
    // blocs à entité (liste principale)
    "chest",
    "trapped_chest",
    "ender_chest",
    "barrel",
    "furnace",
    "blast_furnace",
    "smoker",
    "hopper",
    "dispenser",
    "dropper",
    "brewing_stand",
    "beacon",
    "enchanting_table",
    "jukebox",
    "lectern",
    "mob_spawner",
    "conduit",
    "bell",
    "beehive",
    "bee_nest",
    "campfire",
    "soul_campfire",
    "daylight_detector",
    "sculk_sensor",
    "calibrated_sculk_sensor",
    "sculk_shrieker",
    "chiseled_bookshelf",
    "decorated_pot",
    "flower_pot",
    "crafter",
];

/// Blocs `PistonBehavior.DESTROY` : traversés/détruits par la poussée.
const DESTROYABLE_NAMES: &[&str] = &[
    "acacia_door",
    "acacia_pressure_plate",
    "acacia_sapling",
    "allium",
    "amethyst_cluster",
    "attached_melon_stem",
    "attached_pumpkin_stem",
    "azalea",
    "azure_bluet",
    "bamboo",
    "bamboo_door",
    "bamboo_pressure_plate",
    "bamboo_sapling",
    "beetroots",
    "bell",
    "big_dripleaf",
    "big_dripleaf_stem",
    "birch_door",
    "birch_pressure_plate",
    "birch_sapling",
    "blue_orchid",
    "brain_coral",
    "brain_coral_fan",
    "brain_coral_wall_fan",
    "brown_mushroom",
    "bubble_column",
    "bubble_coral",
    "bubble_coral_fan",
    "bubble_coral_wall_fan",
    "budding_amethyst",
    "cactus",
    "cake",
    "carrots",
    "carved_pumpkin",
    "cave_vines",
    "cave_vines_plant",
    "cherry_door",
    "cherry_leaves",
    "cherry_pressure_plate",
    "cherry_sapling",
    "chorus_flower",
    "chorus_plant",
    "cobweb",
    "cocoa",
    "comparator",
    "cornflower",
    "creeper_head",
    "creeper_wall_head",
    "crimson_door",
    "crimson_fungus",
    "crimson_pressure_plate",
    "crimson_roots",
    "dandelion",
    "dark_oak_door",
    "dark_oak_pressure_plate",
    "dark_oak_sapling",
    "dead_bush",
    "decorated_pot",
    "dragon_egg",
    "dragon_head",
    "dragon_wall_head",
    "fern",
    "fire",
    "fire_coral",
    "fire_coral_fan",
    "fire_coral_wall_fan",
    "flowering_azalea",
    "frogspawn",
    "glow_lichen",
    "grass",
    "hanging_roots",
    "heavy_weighted_pressure_plate",
    "horn_coral",
    "horn_coral_fan",
    "horn_coral_wall_fan",
    "iron_door",
    "jack_o_lantern",
    "jungle_door",
    "jungle_pressure_plate",
    "jungle_sapling",
    "kelp",
    "kelp_plant",
    "ladder",
    "lantern",
    "large_amethyst_bud",
    "large_fern",
    "lava",
    "lever",
    "light_weighted_pressure_plate",
    "lilac",
    "lily_of_the_valley",
    "lily_pad",
    "mangrove_door",
    "mangrove_leaves",
    "mangrove_pressure_plate",
    "mangrove_propagule",
    "medium_amethyst_bud",
    "melon",
    "melon_stem",
    "moss_block",
    "moss_carpet",
    "nether_sprouts",
    "nether_wart",
    "oak_door",
    "oak_pressure_plate",
    "oak_sapling",
    "orange_tulip",
    "oxeye_daisy",
    "peony",
    "piglin_head",
    "piglin_wall_head",
    "pink_petals",
    "pink_tulip",
    "pitcher_crop",
    "pitcher_plant",
    "player_head",
    "player_wall_head",
    "pointed_dripstone",
    "polished_blackstone_pressure_plate",
    "poppy",
    "potatoes",
    "pumpkin",
    "pumpkin_stem",
    "red_mushroom",
    "red_tulip",
    "redstone_torch",
    "redstone_wall_torch",
    "redstone_wire",
    "repeater",
    "rose_bush",
    "scaffolding",
    "sculk_vein",
    "sea_pickle",
    "seagrass",
    "skeleton_skull",
    "skeleton_wall_skull",
    "small_amethyst_bud",
    "small_dripleaf",
    "snow",
    "soul_fire",
    "soul_lantern",
    "soul_torch",
    "soul_wall_torch",
    "spore_blossom",
    "spruce_door",
    "spruce_pressure_plate",
    "spruce_sapling",
    "stone_pressure_plate",
    "structure_void",
    "sugar_cane",
    "sunflower",
    "suspicious_gravel",
    "suspicious_sand",
    "sweet_berry_bush",
    "tall_grass",
    "tall_seagrass",
    "torch",
    "torchflower",
    "torchflower_crop",
    "tripwire",
    "tripwire_hook",
    "tube_coral",
    "tube_coral_fan",
    "tube_coral_wall_fan",
    "turtle_egg",
    "twisting_vines",
    "twisting_vines_plant",
    "vine",
    "wall_torch",
    "warped_door",
    "warped_fungus",
    "warped_pressure_plate",
    "warped_roots",
    "water",
    "weeping_vines",
    "weeping_vines_plant",
    "wheat",
    "white_tulip",
    "wither_rose",
    "wither_skeleton_skull",
    "wither_skeleton_wall_skull",
    "zombie_head",
    "zombie_wall_head",
];

/// Installe le registre de blocs (idempotent : seul le premier appel gagne).
pub fn install_block_registry(
    id_of: fn(&str) -> Option<u16>,
    name_of: fn(u16) -> &'static str,
) -> bool {
    let reg = Registry {
        name_of,
        wire: resolve(id_of, "redstone_wire"),
        torch: resolve(id_of, "redstone_torch"),
        wall_torch: resolve(id_of, "redstone_wall_torch"),
        repeater: resolve(id_of, "repeater"),
        comparator: resolve(id_of, "comparator"),
        lever: resolve(id_of, "lever"),
        buttons: resolve_all(id_of, BUTTON_NAMES),
        plates: resolve_all(id_of, PLATE_NAMES),
        weighted_plates: resolve_all(id_of, WEIGHTED_PLATE_NAMES),
        piston: resolve(id_of, "piston"),
        sticky_piston: resolve(id_of, "sticky_piston"),
        piston_head: resolve(id_of, "piston_head"),
        moving_piston: resolve(id_of, "moving_piston"),
        observer: resolve(id_of, "observer"),
        lamp: resolve(id_of, "redstone_lamp"),
        redstone_block: resolve(id_of, "redstone_block"),
        dispenser: resolve(id_of, "dispenser"),
        dropper: resolve(id_of, "dropper"),
        tnt: resolve(id_of, "tnt"),
        hopper: resolve(id_of, "hopper"),
        daylight_detector: resolve(id_of, "daylight_detector"),
        target: resolve(id_of, "target"),
        note_block: resolve(id_of, "note_block"),
        rail: resolve(id_of, "rail"),
        powered_rail: resolve(id_of, "powered_rail"),
        detector_rail: resolve(id_of, "detector_rail"),
        activator_rail: resolve(id_of, "activator_rail"),
        bell: resolve(id_of, "bell"),
        jukebox: resolve(id_of, "jukebox"),
        sculk_sensor: resolve(id_of, "sculk_sensor"),
        calibrated_sculk_sensor: resolve(id_of, "calibrated_sculk_sensor"),
        lightning_rod: resolve(id_of, "lightning_rod"),
        tripwire: resolve(id_of, "tripwire"),
        tripwire_hook: resolve(id_of, "tripwire_hook"),
        doors: resolve_all(id_of, DOOR_NAMES),
        trapdoors: resolve_all(id_of, TRAPDOOR_NAMES),
        fence_gates: resolve_all(id_of, FENCE_GATE_NAMES),
        composter: resolve(id_of, "composter"),
        cauldrons: resolve_all(id_of, CAULDRON_NAMES),
        structure_block: resolve(id_of, "structure_block"),
        lectern: resolve(id_of, "lectern"),
        command_blocks: resolve_all(
            id_of,
            &[
                "command_block",
                "chain_command_block",
                "repeating_command_block",
            ],
        ),
        non_pushable: resolve_all(id_of, NON_PUSHABLE_NAMES),
        destroyable: resolve_all(id_of, DESTROYABLE_NAMES),
    };
    install_registry(reg)
}

/// Vrai si le registre de blocs est installé.
pub fn installed() -> bool {
    registry().is_some()
}

/// Famille redstone d'un ID de bloc (cache direct-mappé par thread).
pub fn kind(block: u16) -> Kind {
    match block_info(block) {
        Some(info) => info.kind,
        None => Kind::Unknown,
    }
}

fn kind_slow(reg: &Registry, block: u16) -> Kind {
    if block == reg.wire {
        Kind::Wire
    } else if block == reg.torch {
        Kind::Torch
    } else if block == reg.wall_torch {
        Kind::WallTorch
    } else if block == reg.repeater {
        Kind::Repeater
    } else if block == reg.comparator {
        Kind::Comparator
    } else if block == reg.lever {
        Kind::Lever
    } else if reg.buttons.contains(&block) {
        Kind::Button
    } else if reg.plates.contains(&block) || reg.weighted_plates.contains(&block) {
        Kind::Plate
    } else if block == reg.piston {
        Kind::Piston
    } else if block == reg.sticky_piston {
        Kind::StickyPiston
    } else if block == reg.piston_head {
        Kind::PistonHead
    } else if block == reg.moving_piston {
        Kind::MovingPiston
    } else if block == reg.observer {
        Kind::Observer
    } else if block == reg.lamp {
        Kind::Lamp
    } else if block == reg.redstone_block {
        Kind::RedstoneBlock
    } else if block == reg.dispenser {
        Kind::Dispenser
    } else if block == reg.dropper {
        Kind::Dropper
    } else if block == reg.tnt {
        Kind::Tnt
    } else if block == reg.daylight_detector {
        Kind::DaylightDetector
    } else if block == reg.target {
        Kind::Target
    } else if block == reg.note_block {
        Kind::NoteBlock
    } else if block == reg.rail {
        Kind::Rail
    } else if block == reg.powered_rail {
        Kind::PoweredRail
    } else if block == reg.detector_rail {
        Kind::DetectorRail
    } else if block == reg.activator_rail {
        Kind::ActivatorRail
    } else if block == reg.bell {
        Kind::Bell
    } else if block == reg.hopper {
        Kind::Hopper
    } else if block == reg.jukebox {
        Kind::Jukebox
    } else if block == reg.sculk_sensor || block == reg.calibrated_sculk_sensor {
        // `CalibratedSculkSensorBlock` étend `SculkSensorBlock` (même puissance,
        // `facing` en plus pour la sortie/filtre comparateur, cf. `power.rs`).
        Kind::SculkSensor
    } else if block == reg.lightning_rod {
        Kind::LightningRod
    } else if block == reg.tripwire {
        Kind::Tripwire
    } else if block == reg.tripwire_hook {
        Kind::TripwireHook
    } else if reg.trapdoors.contains(&block) {
        // Avant les portes : « oak_trapdoor ».ends_with("_door") est vrai.
        Kind::Trapdoor
    } else if reg.doors.contains(&block) {
        Kind::Door
    } else if reg.fence_gates.contains(&block) {
        Kind::FenceGate
    } else if block == reg.composter {
        Kind::Composter
    } else if reg.cauldrons.contains(&block) {
        Kind::Cauldron
    } else if reg.command_blocks.contains(&block) {
        Kind::CommandBlock
    } else if block == reg.structure_block {
        Kind::StructureBlock
    } else if block == reg.lectern {
        Kind::Lectern
    } else {
        Kind::Other
    }
}

/// Bloc « source de redstone » au sens `BlockState.emitsRedstonePower`
/// (poudre, torches, portes logiques, levier, bouton, plaque, observateur,
/// bloc de redstone).
pub fn emits(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Wire
            | Kind::Torch
            | Kind::WallTorch
            | Kind::Repeater
            | Kind::Comparator
            | Kind::Lever
            | Kind::Button
            | Kind::Plate
            | Kind::Observer
            | Kind::RedstoneBlock
            | Kind::DaylightDetector
            | Kind::Target
            | Kind::DetectorRail
            | Kind::Jukebox
            | Kind::SculkSensor
            | Kind::LightningRod
            | Kind::TripwireHook
            | Kind::Lectern
    )
}

/// Vrai si le bloc est de l'air (`air`, `cave_air`, `void_air`, id 0).
pub fn is_air(block: u16) -> bool {
    if block == 0 {
        return true;
    }
    block_info(block).is_some_and(|info| info.air_name)
}

/// Vrai si le bloc est détruit par une poussée (`PistonBehavior.DESTROY`).
pub fn is_destroyable(block: u16) -> bool {
    registry()
        
        .is_some_and(|reg| reg.destroyable.contains(&block))
}

/// Vrai si le bloc est une trappe (`TrapdoorBlock`, connecteur de poudre).
pub fn is_trapdoor(block: u16) -> bool {
    name_of(block).ends_with("_trapdoor")
}

/// ID du hopper (la poudre peut reposer dessus : `canRunOnTop`).
pub fn hopper() -> u16 {
    registry().map(|reg| reg.hopper).unwrap_or(NONE)
}

/// ID de la tête de piston (créée lors d'une extension).
pub fn piston_head() -> u16 {
    registry().map(|reg| reg.piston_head).unwrap_or(NONE)
}

/// ID du bloc temporaire de déplacement (`moving_piston`).
pub fn moving_piston() -> u16 {
    registry().map(|reg| reg.moving_piston).unwrap_or(NONE)
}

/// ID du fil de déclenchement.
pub fn tripwire() -> u16 {
    registry().map(|reg| reg.tripwire).unwrap_or(NONE)
}

/// ID du crochet de fil de déclenchement.
pub fn tripwire_hook() -> u16 {
    registry().map(|reg| reg.tripwire_hook).unwrap_or(NONE)
}

/// ID du composteur (sortie analogique `level`).
pub fn composter() -> u16 {
    registry().map(|reg| reg.composter).unwrap_or(NONE)
}

/// Vrai si le bloc est une porte/trappe en fer (ouverture à la main refusée,
/// `BlockSetType.canOpenByHand == false`).
pub fn is_iron_openable(block: u16) -> bool {
    name_of(block).starts_with("iron_")
}

/// Nom technique d'un bloc (`"unknown"` sans registre).
pub fn name_of(block: u16) -> &'static str {
    match registry() {
        Some(reg) => (reg.name_of)(block),
        None => "unknown",
    }
}

/// Durée d'appui d'un bouton : 20 ticks (pierre) / 30 (bois) — Vanilla
/// `Blocks.registerButton(BlockSetType, pressTicks)`.
pub fn press_ticks(block: u16) -> u8 {
    match name_of(block) {
        "stone_button" | "polished_blackstone_button" => 20,
        _ => 30,
    }
}

/// Période de re-vérification d'une plaque : 10 ticks (pondérées) / 20.
pub fn plate_tick_rate(block: u16) -> u8 {
    let weighted = registry()
        
        .is_some_and(|reg| reg.weighted_plates.contains(&block));
    if weighted {
        10
    } else {
        20
    }
}

/// `WeightedPressurePlateBlock.maxWeight` : 15 pour la plaque dorée
/// (`light_weighted_pressure_plate`), 150 pour la plaque de fer
/// (`heavy_weighted_pressure_plate`), `None` pour une plaque booléenne
/// (`Blocks.java` 1.20.1, l. 509-510).
pub fn plate_max_weight(block: u16) -> Option<u16> {
    match name_of(block) {
        "light_weighted_pressure_plate" => Some(15),
        "heavy_weighted_pressure_plate" => Some(150),
        _ => None,
    }
}

/// `PressurePlateBlock.Sensitivity.MOBS` : pierre et pierre noire polie ne
/// réagissent qu'aux `LivingEntity` ; les plaques en bois/autres réagissent à
/// toutes les entités (`EVERYTHING`). Les plaques pondérées comptent
/// `Entity.class` (`WeightedPressurePlateBlock.getSignalStrength`).
pub fn plate_sensitivity_mobs(block: u16) -> bool {
    matches!(
        name_of(block),
        "stone_pressure_plate" | "polished_blackstone_pressure_plate"
    )
}

/// Vrai si le bloc est le capteur sculk calibré
/// (`CalibratedSculkSensorBlock`, sous-classe de `SculkSensorBlock`).
pub fn is_calibrated_sculk_sensor(block: u16) -> bool {
    registry()
        
        .is_some_and(|reg| reg.calibrated_sculk_sensor != NONE && block == reg.calibrated_sculk_sensor)
}

/// Vrai si le nom correspond à un bloc à entité (poussée refusée).
///
/// Suffixes : coffres de shulker, panneaux, bannières, têtes/crânes, lits.
fn is_block_entity_name(name: &str) -> bool {
    name.ends_with("_shulker_box")
        || name == "shulker_box"
        || name.ends_with("_sign")
        || name.ends_with("_banner")
        || name.ends_with("_skull")
        || name.ends_with("_head")
        || name.ends_with("_bed")
}

/// Heuristique de cube plein opaque (`BlockState.isSolidBlock`), par nom.
///
/// Approximation documentée : les familles (escaliers, dalles, portes,
/// trappes, vitres, barrières…) sont reconnues par suffixe. L'intégration peut
/// fournir la vraie solidité via `RedstoneWorld::is_solid`.
pub fn default_is_solid(state: u16, block: u16) -> bool {
    if block == 0 {
        return false;
    }
    let Some(info) = block_info(block) else {
        return true;
    };
    if info.air_name {
        return false;
    }
    match info.kind {
        Kind::Wire
        | Kind::Torch
        | Kind::WallTorch
        | Kind::Repeater
        | Kind::Comparator
        | Kind::Lever
        | Kind::Button
        | Kind::Plate
        | Kind::PistonHead
        | Kind::MovingPiston
        | Kind::DaylightDetector
        | Kind::Rail
        | Kind::PoweredRail
        | Kind::DetectorRail
        | Kind::ActivatorRail
        | Kind::Bell
        | Kind::LightningRod
        | Kind::Tripwire
        | Kind::TripwireHook => return false,
        Kind::Piston | Kind::StickyPiston => {
            // Piston étendu : forme partielle, il ne conduit plus.
            return !props::prop_bool(state, "extended").unwrap_or(false);
        }
        _ => {}
    }
    info.solid_name
}

/// Heuristique de poussabilité (`PistonBaseBlock.isPushable`).
pub fn default_is_pushable(state: u16, block: u16) -> bool {
    let Some(info) = block_info(block) else {
        return true;
    };
    match info.kind {
        Kind::Piston | Kind::StickyPiston => {
            return !props::prop_bool(state, "extended").unwrap_or(false);
        }
        Kind::PistonHead | Kind::MovingPiston => return false,
        _ => {}
    }
    if info.listed_non_pushable {
        return false;
    }
    !info.block_entity_name
}

/// Vrai si le nom de bloc n'est pas un cube plein opaque (heuristique).
fn is_non_solid_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    name.ends_with("_air")
        || name.ends_with("_stairs")
        || name.ends_with("_slab")
        || name.ends_with("_door")
        || name.ends_with("_trapdoor")
        || name.ends_with("_fence")
        || name.ends_with("_fence_gate")
        || name.ends_with("_wall")
        || name.ends_with("_pane")
        || name.ends_with("_banner")
        || name.ends_with("_sign")
        || name.ends_with("_bed")
        || name.ends_with("_candle")
        || name.ends_with("_button")
        || name.ends_with("_pressure_plate")
        || name.ends_with("_sapling")
        || name.ends_with("_carpet")
        || name.ends_with("_torch")
        || name.ends_with("_rail")
        || name.ends_with("_vines")
        || name.ends_with("_pot")
        || name.contains("glass")
        || matches!(
            name,
            "air"
                | "cave_air"
                | "void_air"
                | "water"
                | "lava"
                | "bubble_column"
                | "torch"
                | "soul_torch"
                | "rail"
                | "grass"
                | "fern"
                | "dead_bush"
                | "tall_grass"
                | "seagrass"
                | "vine"
                | "glow_lichen"
                | "hanging_roots"
                | "moss_carpet"
                | "mangrove_roots"
                | "lily_pad"
                | "sugar_cane"
                | "kelp"
                | "kelp_plant"
                | "sea_pickle"
                | "sweet_berry_bush"
                | "spore_blossom"
                | "azalea"
                | "flowering_azalea"
                | "big_dripleaf"
                | "small_dripleaf"
                | "chorus_flower"
                | "chorus_plant"
                | "cactus"
                | "bamboo"
                | "bamboo_sapling"
                | "pointed_dripstone"
                | "end_rod"
                | "lantern"
                | "soul_lantern"
                | "lightning_rod"
                | "chain"
                | "hopper"
                | "cauldron"
                | "water_cauldron"
                | "lava_cauldron"
                | "powder_snow_cauldron"
                | "composter"
                | "anvil"
                | "chipped_anvil"
                | "damaged_anvil"
                | "dragon_egg"
                | "conduit"
                | "bell"
                | "grindstone"
                | "stonecutter"
                | "lectern"
                | "loom"
                | "cartography_table"
                | "smithing_table"
                | "fletching_table"
                | "daylight_detector"
                | "sculk_sensor"
                | "calibrated_sculk_sensor"
                | "sculk_shrieker"
                | "sculk_vein"
                | "turtle_egg"
                | "frogspawn"
                | "cocoa"
                | "cake"
                | "snow"
                | "nether_portal"
                | "piston_head"
                | "moving_piston"
                | "comparator"
                | "repeater"
                | "redstone_wire"
                | "lever"
                | "stone_button"
                | "stone_pressure_plate"
                | "oak_button"
                | "oak_pressure_plate"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_block_info_egal_le_calcul_direct_et_sinvalide() {
        assert!(crate::minecraft_data::init());
        let _ = install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let reg = registry().expect("registre installé");
        for id in 0..crate::minecraft_data::block_count() {
            let block = id as u16;
            let name = (reg.name_of)(block);
            assert_eq!(kind(block), kind_slow(reg, block), "kind {name}");
            assert_eq!(
                is_air(block),
                block == 0 || matches!(name, "air" | "cave_air" | "void_air"),
                "air {name}"
            );
            let expected_solid = {
                let k = kind_slow(reg, block);
                if block == 0
                    || matches!(name, "air" | "cave_air" | "void_air")
                    || matches!(
                        k,
                        Kind::Wire
                            | Kind::Torch
                            | Kind::WallTorch
                            | Kind::Repeater
                            | Kind::Comparator
                            | Kind::Lever
                            | Kind::Button
                            | Kind::Plate
                            | Kind::PistonHead
                            | Kind::MovingPiston
                            | Kind::DaylightDetector
                            | Kind::Rail
                            | Kind::PoweredRail
                            | Kind::DetectorRail
                            | Kind::ActivatorRail
                            | Kind::Bell
                            | Kind::LightningRod
                            | Kind::Tripwire
                            | Kind::TripwireHook
                    )
                {
                    false
                } else if matches!(k, Kind::Piston | Kind::StickyPiston) {
                    !props::prop_bool(0, "extended").unwrap_or(false)
                } else {
                    !is_non_solid_name(name)
                }
            };
            assert_eq!(default_is_solid(0, block), expected_solid, "solid {name}");
            assert_eq!(
                default_is_pushable(0, block),
                match kind_slow(reg, block) {
                    Kind::Piston | Kind::StickyPiston =>
                        !props::prop_bool(0, "extended").unwrap_or(false),
                    Kind::PistonHead | Kind::MovingPiston => false,
                    _ => !reg.non_pushable.contains(&block) && !is_block_entity_name(name),
                },
                "pushable {name}"
            );
        }

        // Réinstallation d'un registre : le cache (clé = adresse du registre)
        // doit être invalidé immédiatement.
        fn name_a(id: u16) -> &'static str {
            match id {
                0 => "air",
                1 => "glass",
                _ => "stone",
            }
        }
        fn name_b(id: u16) -> &'static str {
            match id {
                0 => "air",
                1 => "stone",
                _ => "glass",
            }
        }
        fn id_a(n: &str) -> Option<u16> {
            match n {
                "air" => Some(0),
                "glass" => Some(1),
                "stone" => Some(2),
                _ => None,
            }
        }
        let _ = install_block_registry(id_a, name_a);
        assert!(!default_is_solid(0, 1), "glass non solide sous le registre A");
        let _ = install_block_registry(id_a, name_b);
        assert!(default_is_solid(0, 1), "stone solide sous le registre B");
    }

    /// **Mesure reproductible** (`#[ignore]`) : famille redstone + solidité +
    /// poussabilité sur 24 blocs répétés, ancienne heuristique de noms à chaque
    /// appel contre cache direct-mappé actuel.
    /// `cargo test --bin minecraft_rs --profile test bench_kind_solid_pushable -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_kind_solid_pushable() {
        assert!(crate::minecraft_data::init());
        let _ = install_block_registry(
            crate::minecraft_data::id_by_name,
            crate::minecraft_data::block_name,
        );
        let reg = registry().unwrap();
        let names = [
            "stone", "dirt", "glass", "oak_planks", "redstone_wire", "repeater",
            "comparator", "lever", "stone_button", "oak_pressure_plate",
            "piston", "sticky_piston", "observer", "redstone_lamp",
            "redstone_block", "dispenser", "hopper", "oak_door", "oak_trapdoor",
            "oak_fence", "oak_sign", "chest", "slime_block", "oak_stairs",
        ];
        let blocks: Vec<u16> = names
            .iter()
            .map(|n| crate::minecraft_data::id_by_name(n).expect(n))
            .collect();
        let n = 300_000usize;
        let old = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                let name = (reg.name_of)(b);
                let k = kind_slow(reg, b);
                let solid = !is_non_solid_name(name);
                let push = !reg.non_pushable.contains(&b) && !is_block_entity_name(name);
                acc = acc.wrapping_add(k as usize + solid as usize + (push as usize) * 2);
            }
            std::hint::black_box(acc)
        };
        let new = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                let k = kind(b);
                let solid = default_is_solid(0, b);
                let push = default_is_pushable(0, b);
                acc = acc.wrapping_add(k as usize + solid as usize + (push as usize) * 2);
            }
            std::hint::black_box(acc)
        };
        let _ = (old(), new());
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = old();
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = new();
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "[REDSTONE-KIND] {n} triplets (kind/solid/pushable) : noms {best_old:.3} ms → cache {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}
