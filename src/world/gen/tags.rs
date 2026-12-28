//! Tags de blocs Vanilla 1.20.1 nécessaires au worldgen (carvers, features,
//! prédicats de placement).
//!
//! Les données Prismarine embarquées (`minecraft_data_json/data/`) ne
//! contiennent **pas** `data/minecraft/tags/blocks/**` et le client.jar n'est
//! pas disponible hors ligne : les listes ci-dessous sont donc **reconstruites**
//! d'après les tags officiels 1.20.1 (liste documentée, source
//! `data/minecraft/tags/blocks/<nom>.json`). Elles couvrent exactement les tags
//! référencés par les `configured_feature`/`placed_feature`/`configured_carver`
//! de l'overworld.
//!
//! Résolution en ID Prismarine à la demande (cache `OnceLock`) : sans données
//! chargées, un tag est vide (repli documenté, aucune panique).

use std::collections::HashMap;
use std::sync::OnceLock;

/// Contenu des tags (noms de blocs sans préfixe `minecraft:`).
fn tag_names(tag: &str) -> Option<&'static [&'static str]> {
    // Accepte `minecraft:x`, `#minecraft:x` et `#x` (JSON `replaceable`).
    let short = tag
        .trim_start_matches('#')
        .strip_prefix("minecraft:")
        .unwrap_or_else(|| tag.trim_start_matches('#'));
    Some(match short {
        // ── Sols ────────────────────────────────────────────────────────────
        "dirt" => &[
            "grass_block",
            "dirt",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
        ],
        "sand" => &["sand", "red_sand", "suspicious_sand"],
        // `data/minecraft/tags/blocks/mushroom_grow_block.json` (1.20.1) :
        // support des petits champignons (`MushroomBlock.canSurvive`) et des
        // énormes champignons (`HugeMushroomFeature`).
        "mushroom_grow_block" => &[
            "mycelium",
            "podzol",
            "crimson_nylium",
            "warped_nylium",
        ],
        // `data/minecraft/tags/blocks/enchantment_power_provider.json`
        // (1.20.1) : comptage des bibliothèques de
        // `EnchantmentTableBlock.isValidBookShelf`. Le tag transmetteur ne
        // contient que les trois airs (id 0, filtré comme « inconnu » ici) :
        // les appelants utilisent `world::block::is_air_state`.
        "enchantment_power_provider" => &["bookshelf", "chiseled_bookshelf"],
        // `data/minecraft/tags/blocks/sniffer_egg_hatch_boost.json` (1.20.1).
        "sniffer_egg_hatch_boost" => &["moss_block"],
        "terracotta" => &[
            "terracotta",
            "white_terracotta",
            "orange_terracotta",
            "magenta_terracotta",
            "light_blue_terracotta",
            "yellow_terracotta",
            "lime_terracotta",
            "pink_terracotta",
            "gray_terracotta",
            "light_gray_terracotta",
            "cyan_terracotta",
            "purple_terracotta",
            "blue_terracotta",
            "brown_terracotta",
            "green_terracotta",
            "red_terracotta",
            "black_terracotta",
        ],
        // ── Pierres ─────────────────────────────────────────────────────────
        "base_stone_overworld" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
        ],
        // ── Nether (tags officiels 1.20.1, extraits du client.jar) ──────────
        "base_stone_nether" => &["netherrack", "basalt", "blackstone"],
        "nylium" => &["crimson_nylium", "warped_nylium"],
        "wart_blocks" => &["nether_wart_block", "warped_wart_block"],
        "soul_fire_base_blocks" => &["soul_sand", "soul_soil"],
        // `data/minecraft/tags/blocks/beacon_base_blocks.json` (1.20.1) :
        // pyramide de balise (`BeaconBlockEntity.updateBase`).
        "beacon_base_blocks" => &[
            "iron_block",
            "gold_block",
            "diamond_block",
            "emerald_block",
            "netherite_block",
        ],
        // `data/minecraft/tags/blocks/wither_immune.json` (1.20.1) :
        // `WitherBoss.canDestroy` refuse ces blocs.
        "wither_immune" => &[
            "barrier",
            "bedrock",
            "chain_command_block",
            "command_block",
            "end_gateway",
            "end_portal",
            "end_portal_frame",
            "jigsaw",
            "light",
            "moving_piston",
            "repeating_command_block",
            "structure_block",
            "reinforced_deepslate",
        ],
        "nether_carver_replaceables" => &[
            // #base_stone_overworld + #base_stone_nether + #dirt + #nylium + #wart_blocks
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            "netherrack",
            "basalt",
            "blackstone",
            "grass_block",
            "dirt",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "crimson_nylium",
            "warped_nylium",
            "nether_wart_block",
            "warped_wart_block",
            "soul_sand",
            "soul_soil",
        ],
        "stone_ore_replaceables" => &["stone", "granite", "diorite", "andesite"],
        "deepslate_ore_replaceables" => &["deepslate", "tuff"],
        "iron_ores" => &["iron_ore", "deepslate_iron_ore"],
        "copper_ores" => &["copper_ore", "deepslate_copper_ore"],
        // ── Carvers ─────────────────────────────────────────────────────────
        "overworld_carver_replaceables" => &[
            // #base_stone_overworld
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            // #dirt
            "grass_block",
            "dirt",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            // #sand
            "sand",
            "red_sand",
            "suspicious_sand",
            // #terracotta
            "terracotta",
            "white_terracotta",
            "orange_terracotta",
            "magenta_terracotta",
            "light_blue_terracotta",
            "yellow_terracotta",
            "lime_terracotta",
            "pink_terracotta",
            "gray_terracotta",
            "light_gray_terracotta",
            "cyan_terracotta",
            "purple_terracotta",
            "blue_terracotta",
            "brown_terracotta",
            "green_terracotta",
            "red_terracotta",
            "black_terracotta",
            // #iron_ores / #copper_ores
            "iron_ore",
            "deepslate_iron_ore",
            "copper_ore",
            "deepslate_copper_ore",
            "water",
            "gravel",
            "suspicious_gravel",
            "sandstone",
            "red_sandstone",
            "calcite",
            "snow",
            "snow_block",
            "packed_ice",
            "raw_iron_block",
            "raw_copper_block",
        ],
        // ── Végétation ──────────────────────────────────────────────────────
        "replaceable_by_trees" => &[
            "short_grass",
            "grass",
            "fern",
            "dead_bush",
            "glow_lichen",
            "vine",
            "tall_grass",
            "large_fern",
            "hanging_roots",
            "water",
            "seagrass",
            "snow",
            "light",
            "cave_vines",
            "cave_vines_plant",
            "big_dripleaf",
            "big_dripleaf_stem",
            "small_dripleaf",
            "moss_carpet",
            "azalea",
            "flowering_azalea",
            "mangrove_propagule",
            "sculk_vein",
            "frogspawn",
            "pink_petals",
            "torchflower",
            "torchflower_crop",
            "pitcher_plant",
            "pitcher_crop",
            "nether_sprouts",
            "warped_roots",
            "crimson_roots",
            "nether_wart",
            "weeping_vines",
            "weeping_vines_plant",
            "twisting_vines",
            "twisting_vines_plant",
            "lily_pad",
            "cocoa",
            "sweet_berry_bush",
            "crimson_fungus",
            "warped_fungus",
            "red_mushroom",
            "brown_mushroom",
            "kelp",
            "kelp_plant",
            "bamboo_sapling",
            "sugar_cane",
            "dandelion",
            "poppy",
            "blue_orchid",
            "allium",
            "azure_bluet",
            "red_tulip",
            "orange_tulip",
            "white_tulip",
            "pink_tulip",
            "oxeye_daisy",
            "cornflower",
            "lily_of_the_valley",
            "wither_rose",
            "sunflower",
            "lilac",
            "rose_bush",
            "peony",
            "oak_sapling",
            "spruce_sapling",
            "birch_sapling",
            "jungle_sapling",
            "acacia_sapling",
            "dark_oak_sapling",
            "cherry_sapling",
        ],
        "logs" => &[
            "oak_log",
            "spruce_log",
            "birch_log",
            "jungle_log",
            "acacia_log",
            "dark_oak_log",
            "mangrove_log",
            "cherry_log",
            "oak_wood",
            "spruce_wood",
            "birch_wood",
            "jungle_wood",
            "acacia_wood",
            "dark_oak_wood",
            "mangrove_wood",
            "cherry_wood",
            "stripped_oak_log",
            "stripped_spruce_log",
            "stripped_birch_log",
            "stripped_jungle_log",
            "stripped_acacia_log",
            "stripped_dark_oak_log",
            "stripped_mangrove_log",
            "stripped_cherry_log",
            "stripped_oak_wood",
            "stripped_spruce_wood",
            "stripped_birch_wood",
            "stripped_jungle_wood",
            "stripped_acacia_wood",
            "stripped_dark_oak_wood",
            "stripped_mangrove_wood",
            "stripped_cherry_wood",
            "crimson_stem",
            "warped_stem",
            "crimson_hyphae",
            "warped_hyphae",
            "stripped_crimson_stem",
            "stripped_warped_stem",
            "stripped_crimson_hyphae",
            "stripped_warped_hyphae",
        ],
        "leaves" => &[
            "oak_leaves",
            "spruce_leaves",
            "birch_leaves",
            "jungle_leaves",
            "acacia_leaves",
            "dark_oak_leaves",
            "mangrove_leaves",
            "cherry_leaves",
            "azalea_leaves",
            "flowering_azalea_leaves",
        ],
        "bamboo_plantable_on" => &[
            "sand",
            "red_sand",
            "bamboo",
            "dirt",
            "grass_block",
            "podzol",
            "coarse_dirt",
            "mycelium",
            "rooted_dirt",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "gravel",
            "suspicious_gravel",
        ],
        "flowers" => &[
            "dandelion",
            "poppy",
            "blue_orchid",
            "allium",
            "azure_bluet",
            "red_tulip",
            "orange_tulip",
            "white_tulip",
            "pink_tulip",
            "oxeye_daisy",
            "cornflower",
            "lily_of_the_valley",
            "wither_rose",
            "sunflower",
            "lilac",
            "rose_bush",
            "peony",
            "torchflower",
            "pink_petals",
            "cherry_leaves",
            "mangrove_propagule",
            "spore_blossom",
        ],
        "saplings" => &[
            "oak_sapling",
            "spruce_sapling",
            "birch_sapling",
            "jungle_sapling",
            "acacia_sapling",
            "dark_oak_sapling",
            "cherry_sapling",
            "mangrove_propagule",
        ],
        // ── Grottes luxuriantes / géodes / mangrove ──────────────────────────
        "azalea_grows_on" => &[
            "grass_block",
            "dirt",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "sand",
            "red_sand",
            "snow_block",
            "powder_snow",
            "clay",
            "gravel",
        ],
        "moss_replaceable" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            "dirt",
            "grass_block",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "clay",
            "gravel",
        ],
        "lush_ground_replaceable" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            "dirt",
            "grass_block",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "clay",
            "gravel",
            "sand",
            "red_sand",
        ],
        "azalea_root_replaceable" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            "dirt",
            "grass_block",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "clay",
            "gravel",
            "sand",
            "red_sand",
            "snow_block",
            "powder_snow",
        ],
        "features_cannot_replace" => &[
            "bedrock",
            "spawner",
            "chest",
            "end_portal_frame",
            "reinforced_deepslate",
        ],
        "geode_invalid_blocks" => &["bedrock", "water", "lava", "ice", "packed_ice", "blue_ice"],
        // ── Coraux (P2d+) ───────────────────────────────────────────────────
        "coral_blocks" => &[
            "tube_coral_block",
            "brain_coral_block",
            "bubble_coral_block",
            "fire_coral_block",
            "horn_coral_block",
        ],
        "coral_plants" => &[
            "tube_coral",
            "brain_coral",
            "bubble_coral",
            "fire_coral",
            "horn_coral",
        ],
        "corals" => &[
            "tube_coral",
            "brain_coral",
            "bubble_coral",
            "fire_coral",
            "horn_coral",
            "tube_coral_fan",
            "brain_coral_fan",
            "bubble_coral_fan",
            "fire_coral_fan",
            "horn_coral_fan",
        ],
        "wall_corals" => &[
            "tube_coral_wall_fan",
            "brain_coral_wall_fan",
            "bubble_coral_wall_fan",
            "fire_coral_wall_fan",
            "horn_coral_wall_fan",
        ],
        // ── Dripstone / sculk / root system (P2d+) ─────────────────────────
        "dripstone_replaceable_blocks" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
        ],
        "sculk_replaceable" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            "dirt",
            "grass_block",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "terracotta",
            "white_terracotta",
            "orange_terracotta",
            "magenta_terracotta",
            "light_blue_terracotta",
            "yellow_terracotta",
            "lime_terracotta",
            "pink_terracotta",
            "gray_terracotta",
            "light_gray_terracotta",
            "cyan_terracotta",
            "purple_terracotta",
            "blue_terracotta",
            "brown_terracotta",
            "green_terracotta",
            "red_terracotta",
            "black_terracotta",
            "crimson_nylium",
            "warped_nylium",
            "netherrack",
            "basalt",
            "blackstone",
            "sand",
            "red_sand",
            "gravel",
            "soul_sand",
            "soul_soil",
            "calcite",
            "smooth_basalt",
            "clay",
            "dripstone_block",
            "end_stone",
            "red_sandstone",
            "sandstone",
        ],
        "sculk_replaceable_world_gen" => &[
            "stone",
            "granite",
            "diorite",
            "andesite",
            "tuff",
            "deepslate",
            "dirt",
            "grass_block",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "terracotta",
            "white_terracotta",
            "orange_terracotta",
            "magenta_terracotta",
            "light_blue_terracotta",
            "yellow_terracotta",
            "lime_terracotta",
            "pink_terracotta",
            "gray_terracotta",
            "light_gray_terracotta",
            "cyan_terracotta",
            "purple_terracotta",
            "blue_terracotta",
            "brown_terracotta",
            "green_terracotta",
            "red_terracotta",
            "black_terracotta",
            "crimson_nylium",
            "warped_nylium",
            "netherrack",
            "basalt",
            "blackstone",
            "sand",
            "red_sand",
            "gravel",
            "soul_sand",
            "soul_soil",
            "calcite",
            "smooth_basalt",
            "clay",
            "dripstone_block",
            "end_stone",
            "red_sandstone",
            "sandstone",
            "deepslate_bricks",
            "deepslate_tiles",
            "cobbled_deepslate",
            "cracked_deepslate_bricks",
            "cracked_deepslate_tiles",
            "polished_deepslate",
        ],
        "mangrove_roots_can_grow_through" => &[
            "mud",
            "muddy_mangrove_roots",
            "moss_carpet",
            "vine",
            "mangrove_roots",
            "mangrove_propagule",
            "snow",
            "snow_block",
            "moss_block",
        ],
        "mangrove_logs_can_grow_through" => &[
            "mud",
            "muddy_mangrove_roots",
            "moss_carpet",
            "vine",
            "mangrove_roots",
            "mangrove_propagule",
        ],
        "substrate_overworld" => &[
            "dirt",
            "grass_block",
            "coarse_dirt",
            "podzol",
            "rooted_dirt",
            "mycelium",
            "moss_block",
            "mud",
            "muddy_mangrove_roots",
            "sand",
            "red_sand",
            "gravel",
            "clay",
        ],
        _ => return None,
    })
}

/// Résout un nom de bloc en ID Prismarine (0 si inconnu).
pub fn block_id(name: &str) -> u16 {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    crate::minecraft_data::id_by_name(short).unwrap_or(0)
}

/// Blocs d'un tag (cache par nom) ; vide si le tag est inconnu.
///
/// Sans données Prismarine chargées, aucun ID n'est résolvable : on renvoie
/// vide **sans mémoïser** (sinon le premier appel avant `init()` figerait un
/// tag vide pour tout le processus).
pub fn tag_blocks(tag: &str) -> Vec<u16> {
    if crate::minecraft_data::block_count() == 0 {
        return Vec::new();
    }
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, Vec<u16>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(blocks) = guard.get(tag) {
            return blocks.clone();
        }
    }
    let names = tag_names(tag);
    let blocks: Vec<u16> = names
        .map(|names| {
            names
                .iter()
                .map(|n| block_id(n))
                .filter(|id| *id != 0)
                .collect()
        })
        .unwrap_or_default();
    // Un tag connu qui ne résout **rien** (registre de blocs en cours
    // d'installation, cf. `init()` non atomique) n'est pas mémoïsé : le
    // prochain appel réessaiera.
    let retry = blocks.is_empty() && names.map(|n| !n.is_empty()).unwrap_or(false);
    if !retry {
        if let Ok(mut guard) = cache.lock() {
            guard.insert(tag.to_string(), blocks.clone());
        }
    }
    blocks
}

/// Vrai si `block` appartient au tag.
pub fn is_in_tag(tag: &str, block: u16) -> bool {
    tag_blocks(tag).contains(&block)
}

/// `BlockTags.REPLACEABLE` (1.20.1) : air, fluides, herbes hautes, neige…
/// Copie locale de la liste de `minecraft_data::access` (non re-exportée) ;
/// identique à celle utilisée par `place_block`.
pub fn is_replaceable(block: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block),
        "air"
            | "cave_air"
            | "void_air"
            | "water"
            | "lava"
            | "bubble_column"
            | "grass"
            | "short_grass"
            | "fern"
            | "dead_bush"
            | "tall_grass"
            | "seagrass"
            | "vine"
            | "glow_lichen"
            | "hanging_roots"
            | "moss_carpet"
            | "mangrove_roots"
            | "snow"
            | "fire"
            | "soul_fire"
            | "light"
            | "structure_void"
            | "sculk_vein"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ore_replaceable_tags_resolve() {
        assert!(crate::minecraft_data::init());
        let stone = block_id("stone");
        let deepslate = block_id("deepslate");
        assert!(is_in_tag("minecraft:stone_ore_replaceables", stone));
        assert!(!is_in_tag("minecraft:stone_ore_replaceables", deepslate));
        assert!(is_in_tag("minecraft:deepslate_ore_replaceables", deepslate));
        assert!(is_in_tag(
            "minecraft:deepslate_ore_replaceables",
            block_id("tuff")
        ));
    }

    /// Tags `logs`/`leaves` 1.20.1 utilisés par `TreeFeature.updateLeaves` et
    /// `LeavesBlock.getOptionalDistanceAt`.
    #[test]
    fn logs_and_leaves_tags_resolve() {
        assert!(crate::minecraft_data::init());
        for name in ["oak_log", "spruce_wood", "stripped_birch_log", "mangrove_log", "cherry_log", "crimson_stem", "warped_hyphae"] {
            assert!(is_in_tag("minecraft:logs", block_id(name)), "logs : {name}");
        }
        for name in ["oak_leaves", "azalea_leaves", "flowering_azalea_leaves", "cherry_leaves", "mangrove_leaves"] {
            assert!(is_in_tag("minecraft:leaves", block_id(name)), "leaves : {name}");
        }
        assert!(!is_in_tag("minecraft:logs", block_id("stone")));
        assert!(!is_in_tag("minecraft:leaves", block_id("stone")));
    }

    #[test]
    fn enchantment_power_tags_resolve() {
        assert!(crate::minecraft_data::init());
        assert!(is_in_tag("enchantment_power_provider", block_id("bookshelf")));
        assert!(is_in_tag("minecraft:enchantment_power_provider", block_id("chiseled_bookshelf")));
        assert!(!is_in_tag("enchantment_power_provider", block_id("stone")));
    }

    #[test]
    fn dirt_tag_includes_grass() {
        assert!(crate::minecraft_data::init());
        assert!(is_in_tag("minecraft:dirt", block_id("grass_block")));
        assert!(is_in_tag("minecraft:dirt", block_id("mycelium")));
        assert!(!is_in_tag("minecraft:dirt", block_id("stone")));
        for name in ["mycelium", "podzol", "crimson_nylium", "warped_nylium"] {
            assert!(is_in_tag("minecraft:mushroom_grow_block", block_id(name)));
        }
        assert!(!is_in_tag("minecraft:mushroom_grow_block", block_id("stone")));
    }
}
