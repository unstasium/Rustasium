//! IDs de blocs Prismarine/minecraft-data 1.20.1 utilisés par la génération
//! worldgen (P2b). Les IDs sont ceux du registre officiel déjà utilisé par
//! `world::chunk` (`BLOCK_STONE = 1`, `BLOCK_WATER = 32`, …) ; les constantes
//! manquantes sont ajoutées ici pour ne pas toucher `world/chunk.rs`.
//!
//! Repli sûr : sans données d'états chargées, `default_state(id) == id`
//! (cf. `world::block::registry`), donc la génération reste déterministe.

pub use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE, BLOCK_WATER};

/// Vrai si le bloc est « plein » pour le **worldgen** (collision non vide).
///
/// **Ne jamais utiliser `crate::world::chunk::is_full_cube` dans le worldgen** :
/// cette fonction interroge le registre de **rendu** (`crate::registry`), un
/// `OnceLock` installé au démarrage graphique (ou par les tests de maillage).
/// Le worldgen s'exécute aussi en headless, avant cette installation, et sur
/// plusieurs threads : le résultat variait donc selon *quand* et *sur quel
/// thread* un chunk était généré (mineshafts/portails/trésors différents pour
/// la même graine — cause du flaky `async_generation_loads_same_chunks_as_sync`).
///
/// La solidité vient ici des **données de collision** (`blocks.json`),
/// chargées par `minecraft_data::init()` avant tout générateur : déterministe,
/// indépendante du rendu et identique sur tous les threads.
#[inline]
pub fn is_full_cube_block(block: u16) -> bool {
    crate::world::chunk::Chunk::is_solid(block)
}

/// `minecraft:bedrock`
pub const BLOCK_BEDROCK: u16 = 31;
/// `minecraft:lava`
pub const BLOCK_LAVA: u16 = 33;
/// `minecraft:granite` (remplissage des filons de cuivre)
pub const BLOCK_GRANITE: u16 = 2;
/// `minecraft:tuff` (remplissage des filons de fer)
pub const BLOCK_TUFF: u16 = 909;
/// `minecraft:deepslate`
pub const BLOCK_DEEPSLATE: u16 = 970;
/// `minecraft:copper_ore`
pub const BLOCK_COPPER_ORE: u16 = 923;
/// `minecraft:raw_copper_block`
pub const BLOCK_RAW_COPPER_BLOCK: u16 = 993;
/// `minecraft:deepslate_iron_ore`
pub const BLOCK_DEEPSLATE_IRON_ORE: u16 = 42;
/// `minecraft:raw_iron_block`
pub const BLOCK_RAW_IRON_BLOCK: u16 = 992;

// ─────────────────────────────────────────────────────────────────────────────
// Matériaux de surface (P2c) : IDs Prismarine des blocs posés par
// `SurfaceRuleData.overworld()` / `SurfaceSystem` (repli sans données).
// ─────────────────────────────────────────────────────────────────────────────

/// `minecraft:grass_block`
pub const BLOCK_GRASS_BLOCK: u16 = 8;
/// `minecraft:dirt`
pub const BLOCK_DIRT: u16 = 9;
/// `minecraft:coarse_dirt`
pub const BLOCK_COARSE_DIRT: u16 = 10;
/// `minecraft:podzol`
pub const BLOCK_PODZOL: u16 = 11;
/// `minecraft:sand`
pub const BLOCK_SAND: u16 = 34;
/// `minecraft:red_sand`
pub const BLOCK_RED_SAND: u16 = 36;
/// `minecraft:gravel`
pub const BLOCK_GRAVEL: u16 = 37;
/// `minecraft:sandstone`
pub const BLOCK_SANDSTONE: u16 = 99;
/// `minecraft:ice`
pub const BLOCK_ICE: u16 = 248;
/// `minecraft:snow_block`
pub const BLOCK_SNOW_BLOCK: u16 = 249;
/// `minecraft:mycelium`
pub const BLOCK_MYCELIUM: u16 = 323;
/// `minecraft:white_terracotta`
pub const BLOCK_WHITE_TERRACOTTA: u16 = 425;
/// `minecraft:orange_terracotta`
pub const BLOCK_ORANGE_TERRACOTTA: u16 = 426;
/// `minecraft:yellow_terracotta`
pub const BLOCK_YELLOW_TERRACOTTA: u16 = 429;
/// `minecraft:light_gray_terracotta`
pub const BLOCK_LIGHT_GRAY_TERRACOTTA: u16 = 433;
/// `minecraft:brown_terracotta`
pub const BLOCK_BROWN_TERRACOTTA: u16 = 437;
/// `minecraft:red_terracotta`
pub const BLOCK_RED_TERRACOTTA: u16 = 439;
/// `minecraft:terracotta`
pub const BLOCK_TERRACOTTA: u16 = 494;
/// `minecraft:packed_ice`
pub const BLOCK_PACKED_ICE: u16 = 496;
/// `minecraft:red_sandstone`
pub const BLOCK_RED_SANDSTONE: u16 = 535;
/// `minecraft:calcite`
pub const BLOCK_CALCITE: u16 = 910;
/// `minecraft:powder_snow`
pub const BLOCK_POWDER_SNOW: u16 = 912;
/// `minecraft:mud`
pub const BLOCK_MUD: u16 = 969;

// ─────────────────────────────────────────────────────────────────────────────
// Blocs du Nether (P7) : IDs Prismarine des matériaux de `noise_settings/nether.json`
// et des features/décorations du Nether.
// ─────────────────────────────────────────────────────────────────────────────

/// `minecraft:netherrack` (`default_block` du Nether).
pub const BLOCK_NETHERRACK: u16 = 256;
/// `minecraft:soul_sand`
pub const BLOCK_SOUL_SAND: u16 = 257;
/// `minecraft:soul_soil`
pub const BLOCK_SOUL_SOIL: u16 = 258;
/// `minecraft:basalt` (propriété `axis`, défaut y).
pub const BLOCK_BASALT: u16 = 259;
/// `minecraft:blackstone`
pub const BLOCK_BLACKSTONE: u16 = 849;
/// `minecraft:crimson_nylium`
pub const BLOCK_CRIMSON_NYLIUM: u16 = 802;
/// `minecraft:warped_nylium`
pub const BLOCK_WARPED_NYLIUM: u16 = 793;
/// `minecraft:nether_wart_block`
pub const BLOCK_NETHER_WART_BLOCK: u16 = 608;
/// `minecraft:warped_wart_block`
pub const BLOCK_WARPED_WART_BLOCK: u16 = 795;
/// `minecraft:magma_block`
pub const BLOCK_MAGMA_BLOCK: u16 = 607;
/// `minecraft:glowstone`
pub const BLOCK_GLOWSTONE: u16 = 263;
/// `minecraft:nether_quartz_ore`
pub const BLOCK_NETHER_QUARTZ_ORE: u16 = 417;
/// `minecraft:shroomlight`
pub const BLOCK_SHROOMLIGHT: u16 = 804;
/// `minecraft:weeping_vines` (propriété `age`, tête).
pub const BLOCK_WEEPING_VINES: u16 = 805;
/// `minecraft:weeping_vines_plant`
pub const BLOCK_WEEPING_VINES_PLANT: u16 = 806;
/// `minecraft:twisting_vines` (propriété `age`, tête).
pub const BLOCK_TWISTING_VINES: u16 = 807;
/// `minecraft:twisting_vines_plant`
pub const BLOCK_TWISTING_VINES_PLANT: u16 = 808;
/// `minecraft:crimson_roots`
pub const BLOCK_CRIMSON_ROOTS: u16 = 809;
/// `minecraft:warped_roots`
pub const BLOCK_WARPED_ROOTS: u16 = 796;
/// `minecraft:nether_sprouts`
pub const BLOCK_NETHER_SPROUTS: u16 = 797;
/// `minecraft:crimson_fungus`
pub const BLOCK_CRIMSON_FUNGUS: u16 = 803;
/// `minecraft:warped_fungus`
pub const BLOCK_WARPED_FUNGUS: u16 = 794;
/// `minecraft:fire`
pub const BLOCK_FIRE: u16 = 173;
/// `minecraft:soul_fire`
pub const BLOCK_SOUL_FIRE: u16 = 174;
/// `minecraft:nether_portal` (propriété `axis`, défaut x).
pub const BLOCK_NETHER_PORTAL: u16 = 264;
/// `minecraft:obsidian`
pub const BLOCK_OBSIDIAN: u16 = 170;
/// `minecraft:nether_wart`
pub const BLOCK_NETHER_WART: u16 = 328;
/// `minecraft:crimson_stem` (propriété `axis`, défaut y).
pub const BLOCK_CRIMSON_STEM: u16 = 798;
/// `minecraft:warped_stem` (propriété `axis`, défaut y).
pub const BLOCK_WARPED_STEM: u16 = 789;
/// `minecraft:ancient_debris`
pub const BLOCK_ANCIENT_DEBRIS: u16 = 841;
/// `minecraft:nether_gold_ore`
pub const BLOCK_NETHER_GOLD_ORE: u16 = 45;
/// `minecraft:gilded_blackstone`
pub const BLOCK_GILDED_BLACKSTONE: u16 = 860;

// ─────────────────────────────────────────────────────────────────────────────
// Blocs de l'End (P8) : IDs Prismarine des matériaux de `noise_settings/end.json`
// et des features/décorations de l'End (`end_stone`, chorus, portail…).
// ─────────────────────────────────────────────────────────────────────────────

/// `minecraft:end_stone` (`default_block` de l'End).
pub const BLOCK_END_STONE: u16 = 337;
/// `minecraft:end_portal` (bloc du portail de sortie, sans propriété).
pub const BLOCK_END_PORTAL: u16 = 335;
/// `minecraft:end_gateway` (bloc de téléportation `end_gateway_return`).
pub const BLOCK_END_GATEWAY: u16 = 603;
/// `minecraft:chorus_plant` (6 propriétés de connexion, défaut : toutes false).
pub const BLOCK_CHORUS_PLANT: u16 = 592;
/// `minecraft:chorus_flower` (propriété `age` 0..5).
pub const BLOCK_CHORUS_FLOWER: u16 = 593;
/// `minecraft:iron_bars` (propriétés `north`/`east`/`south`/`west`, waterlogged).
pub const BLOCK_IRON_BARS: u16 = 309;
/// `minecraft:wall_torch` (propriété `facing`).
pub const BLOCK_WALL_TORCH: u16 = 172;

/// ID de bloc de repli d'un nom de matériau de surface (`stone`, `sand`, …).
///
/// Utilisé quand `minecraft_data` n'est pas chargé (tests sans données) : les
/// IDs sont ceux du registre Prismarine officiel (index de `blocks.json`).
pub fn surface_block_fallback(name: &str) -> Option<u16> {
    Some(match name {
        "air" => BLOCK_AIR,
        "stone" => BLOCK_STONE,
        "grass_block" => BLOCK_GRASS_BLOCK,
        "dirt" => BLOCK_DIRT,
        "coarse_dirt" => BLOCK_COARSE_DIRT,
        "podzol" => BLOCK_PODZOL,
        "bedrock" => BLOCK_BEDROCK,
        "water" => BLOCK_WATER,
        "lava" => BLOCK_LAVA,
        "sand" => BLOCK_SAND,
        "red_sand" => BLOCK_RED_SAND,
        "gravel" => BLOCK_GRAVEL,
        "sandstone" => BLOCK_SANDSTONE,
        "ice" => BLOCK_ICE,
        "snow_block" => BLOCK_SNOW_BLOCK,
        "mycelium" => BLOCK_MYCELIUM,
        "white_terracotta" => BLOCK_WHITE_TERRACOTTA,
        "orange_terracotta" => BLOCK_ORANGE_TERRACOTTA,
        "yellow_terracotta" => BLOCK_YELLOW_TERRACOTTA,
        "light_gray_terracotta" => BLOCK_LIGHT_GRAY_TERRACOTTA,
        "brown_terracotta" => BLOCK_BROWN_TERRACOTTA,
        "red_terracotta" => BLOCK_RED_TERRACOTTA,
        "terracotta" => BLOCK_TERRACOTTA,
        "packed_ice" => BLOCK_PACKED_ICE,
        "red_sandstone" => BLOCK_RED_SANDSTONE,
        "calcite" => BLOCK_CALCITE,
        "powder_snow" => BLOCK_POWDER_SNOW,
        "mud" => BLOCK_MUD,
        "deepslate" => BLOCK_DEEPSLATE,
        // ── Matériaux du Nether (`noise_settings/nether.json`) ──────────────
        "netherrack" => BLOCK_NETHERRACK,
        "soul_sand" => BLOCK_SOUL_SAND,
        "soul_soil" => BLOCK_SOUL_SOIL,
        "basalt" => BLOCK_BASALT,
        "blackstone" => BLOCK_BLACKSTONE,
        "crimson_nylium" => BLOCK_CRIMSON_NYLIUM,
        "warped_nylium" => BLOCK_WARPED_NYLIUM,
        "nether_wart_block" => BLOCK_NETHER_WART_BLOCK,
        "warped_wart_block" => BLOCK_WARPED_WART_BLOCK,
        // ── Matériaux de l'End (`noise_settings/end.json`) ──────────────────
        "end_stone" => BLOCK_END_STONE,
        _ => return None,
    })
}

/// Vrai si le bloc est un fluide (`water`, `lava`, ou tout fluide Prismarine).
/// Repli sans données : eau/lave connues par leurs IDs.
///
/// `minecraft_data::is_fluid` ne reconnaît que les noms `water`/`lava`, qui
/// correspondent exactement à `BLOCK_WATER`/`BLOCK_LAVA` (IDs Prismarine) : la
/// comparaison directe évite une lecture de nom par voxel dans les boucles
/// chaudes (`buildSurface`, `applyCarvers`, prédicats worldgen).
#[inline]
pub fn is_fluid_block(block: u16) -> bool {
    block == BLOCK_WATER || block == BLOCK_LAVA
}
