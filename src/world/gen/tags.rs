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

/// Forme courte d'un nom de tag (`#minecraft:dirt` → `dirt`), identique à
/// [`tag_names`].
fn short_tag(tag: &str) -> &str {
    tag.trim_start_matches('#')
        .strip_prefix("minecraft:")
        .unwrap_or_else(|| tag.trim_start_matches('#'))
}

/// Tous les tags connus de [`tag_names`] (nom court). Sert à construire la
/// table immuable des tags une seule fois après chargement des données ; un
/// test vérifie que chaque entrée est reconnue par `tag_names`.
const ALL_TAGS: &[&str] = &[
    "dirt",
    "sand",
    "mushroom_grow_block",
    "enchantment_power_provider",
    "sniffer_egg_hatch_boost",
    "terracotta",
    "base_stone_overworld",
    "base_stone_nether",
    "nylium",
    "wart_blocks",
    "soul_fire_base_blocks",
    "beacon_base_blocks",
    "wither_immune",
    "nether_carver_replaceables",
    "stone_ore_replaceables",
    "deepslate_ore_replaceables",
    "iron_ores",
    "copper_ores",
    "overworld_carver_replaceables",
    "replaceable_by_trees",
    "logs",
    "leaves",
    "bamboo_plantable_on",
    "flowers",
    "saplings",
    "azalea_grows_on",
    "moss_replaceable",
    "lush_ground_replaceable",
    "azalea_root_replaceable",
    "features_cannot_replace",
    "geode_invalid_blocks",
    "coral_blocks",
    "coral_plants",
    "corals",
    "wall_corals",
    "dripstone_replaceable_blocks",
    "sculk_replaceable",
    "sculk_replaceable_world_gen",
    "mangrove_roots_can_grow_through",
    "mangrove_logs_can_grow_through",
    "substrate_overworld",
];

type TagKeyMap = HashMap<&'static str, usize, std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>>;

/// Table immuable des tags résolus en IDs Prismarine : listes ordonnées (pour
/// l'API `Vec<u16>` existante) et **bitsets** par bloc pour `is_in_tag`, sans
/// verrou ni allocation sur le chemin chaud.
///
/// Avant cette table, chaque `is_in_tag` (appelé par les prédicats de
/// placement, la survie des blocs, les arbres, les carvers et les features)
/// verrouillait un `Mutex<HashMap>`, clonait le `Vec<u16>` du tag puis le
/// parcourait linéairement. Ici la table est construite une fois, lue sans
/// verrou et testée en O(1) par bit.
struct TagTables {
    index: TagKeyMap,
    lists: Vec<Vec<u16>>,
    bits: Vec<Vec<u64>>,
}

impl TagTables {
    fn build() -> Option<Self> {
        let count = crate::minecraft_data::block_count();
        if count == 0 {
            return None;
        }
        let words = count.div_ceil(64).max(1);
        let mut index = TagKeyMap::default();
        let mut lists = Vec::with_capacity(ALL_TAGS.len());
        let mut bits = Vec::with_capacity(ALL_TAGS.len());
        for (i, &tag) in ALL_TAGS.iter().enumerate() {
            let names = tag_names(tag)?;
            let mut list = Vec::new();
            let mut words_bits = vec![0u64; words];
            for n in names {
                let id = block_id(n);
                if id != 0 {
                    list.push(id);
                    let w = id as usize / 64;
                    if let Some(word) = words_bits.get_mut(w) {
                        *word |= 1u64 << (id % 64);
                    }
                }
            }
            // Registre de blocs en cours d'installation : un tag connu qui ne
            // résout rien ne doit pas figer une table vide (même garde que
            // l'ancien cache). On abandonne la construction pour réessayer.
            if list.is_empty() && !names.is_empty() {
                return None;
            }
            index.insert(tag, i);
            lists.push(list);
            bits.push(words_bits);
        }
        Some(Self { index, lists, bits })
    }

    fn tag_index(&self, tag: &str) -> Option<usize> {
        self.index.get(short_tag(tag)).copied()
    }

    fn contains(&self, tag: &str, block: u16) -> bool {
        let Some(i) = self.tag_index(tag) else {
            return false;
        };
        let w = block as usize / 64;
        self.bits[i]
            .get(w)
            .is_some_and(|word| word & (1u64 << (block % 64)) != 0)
    }
}

static TAG_TABLES: OnceLock<TagTables> = OnceLock::new();

/// Table des tags si les données sont prêtes (jamais construite avant
/// l'installation du registre de blocs ; un échec de construction n'est pas
/// mémoïsé, comme l'ancien cache qui ne figeait pas un tag vide).
#[inline]
fn tag_tables() -> Option<&'static TagTables> {
    if let Some(tables) = TAG_TABLES.get() {
        return Some(tables);
    }
    let built = TagTables::build()?;
    let _ = TAG_TABLES.set(built);
    TAG_TABLES.get()
}

/// Blocs d'un tag (cache immuable par nom) ; vide si le tag est inconnu.
///
/// Sans données Prismarine chargées, aucun ID n'est résolvable : on renvoie
/// vide sans mémoïser (le prochain appel réessaiera).
pub fn tag_blocks(tag: &str) -> Vec<u16> {
    match tag_tables().and_then(|t| t.tag_index(tag).map(|i| (t, i))) {
        Some((t, i)) => t.lists[i].clone(),
        None => Vec::new(),
    }
}

/// Vrai si `block` appartient au tag (test O(1) sans verrou ni allocation).
#[inline]
pub fn is_in_tag(tag: &str, block: u16) -> bool {
    if let Some(tables) = tag_tables() {
        return tables.contains(tag, block);
    }
    false
}

/// Table dense `bloc → remplaçable` (construite une fois après chargement des
/// données) : `is_replaceable` est appelé pour chaque position candidate des
/// features (arbres, végétation, minerais) et refaisait sinon
/// `block_name` + une longue chaîne de comparaisons.
fn is_replaceable_name(name: &str) -> bool {
    matches!(
        name,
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

static REPLACEABLE_TABLE: OnceLock<Box<[bool]>> = OnceLock::new();

/// `BlockTags.REPLACEABLE` (1.20.1) : air, fluides, herbes hautes, neige…
/// Copie locale de la liste de `minecraft_data::access` (non re-exportée) ;
/// identique à celle utilisée par `place_block`.
#[inline]
pub fn is_replaceable(block: u16) -> bool {
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return is_replaceable_name(crate::minecraft_data::block_name(block));
    }
    let table = REPLACEABLE_TABLE.get_or_init(|| {
        (0..count)
            .map(|id| is_replaceable_name(crate::minecraft_data::block_name(id as u16)))
            .collect()
    });
    table
        .get(block as usize)
        .copied()
        .unwrap_or_else(|| is_replaceable_name(crate::minecraft_data::block_name(block)))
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

    /// Chaque tag listé dans `ALL_TAGS` correspond à une branche de
    /// `tag_names` et se résout en au moins un bloc.
    #[test]
    fn tous_les_tags_connus_sont_listes() {
        assert!(crate::minecraft_data::init());
        for &tag in ALL_TAGS {
            assert!(tag_names(tag).is_some(), "tag inconnu dans ALL_TAGS : {tag}");
            assert!(!tag_blocks(tag).is_empty(), "tag vide : {tag}");
        }
    }

    /// Équivalence stricte : pour **tous** les blocs du registre et **tous** les
    /// tags, la table immuable + bitset répond comme la résolution directe par
    /// noms (`tag_names` → `block_id` → `contains`), y compris pour les formes
    /// préfixées `#`/`minecraft:` et un tag inconnu.
    #[test]
    fn table_tags_egale_resolution_directe() {
        assert!(crate::minecraft_data::init());
        let count = crate::minecraft_data::block_count();
        assert!(count > 0);
        let tables = tag_tables().expect("table des tags");
        for &tag in ALL_TAGS {
            let direct: Vec<u16> = tag_names(tag)
                .unwrap()
                .iter()
                .map(|n| block_id(n))
                .filter(|id| *id != 0)
                .collect();
            assert_eq!(tag_blocks(tag), direct, "liste du tag {tag}");
            let prefixed = format!("minecraft:{tag}");
            let hashed = format!("#minecraft:{tag}");
            for block in 0..count as u16 {
                let expected = direct.contains(&block);
                assert_eq!(is_in_tag(tag, block), expected, "tag {tag}, bloc {block}");
                assert_eq!(is_in_tag(&prefixed, block), expected, "tag {prefixed}, bloc {block}");
                assert_eq!(is_in_tag(&hashed, block), expected, "tag {hashed}, bloc {block}");
                assert!(tables.contains(tag, block) == expected);
            }
        }
        assert!(tag_blocks("minecraft:tag_inconnu").is_empty());
        assert!(!is_in_tag("minecraft:tag_inconnu", block_id("stone")));
        // Bloc hors table (id inconnu) : jamais dans un tag.
        assert!(!is_in_tag("minecraft:dirt", u16::MAX));
    }

    /// Équivalence stricte de la table dense `is_replaceable` avec le calcul
    /// par nom sur tous les blocs du registre.
    #[test]
    fn table_remplacable_egale_calcul_par_nom() {
        assert!(crate::minecraft_data::init());
        let count = crate::minecraft_data::block_count();
        for block in 0..count as u16 {
            let expected = is_replaceable_name(crate::minecraft_data::block_name(block));
            assert_eq!(is_replaceable(block), expected, "bloc {block}");
        }
    }

    /// Reproduce l'ancien chemin chaud (`Mutex<HashMap>` + clone du `Vec` +
    /// `contains`) pour la mesure avant/après.
    fn ancien_is_in_tag(
        cache: &std::sync::Mutex<HashMap<String, Vec<u16>>>,
        tag: &str,
        block: u16,
    ) -> bool {
        if let Ok(guard) = cache.lock() {
            if let Some(blocks) = guard.get(tag) {
                return blocks.contains(&block);
            }
        }
        let direct: Vec<u16> = tag_names(tag)
            .unwrap_or(&[])
            .iter()
            .map(|n| block_id(n))
            .filter(|id| *id != 0)
            .collect();
        if let Ok(mut guard) = cache.lock() {
            guard.insert(tag.to_string(), direct.clone());
        }
        direct.contains(&block)
    }

    /// Mesure reproductible : 2 000 000 tests `is_in_tag` sur les tags chauds
    /// du worldgen, ancien chemin verrouillé + clone vs table immuable + bitset.
    /// `cargo test --bin minecraft_rs --profile test bench_is_in_tag_et_remplacable -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_is_in_tag_et_remplacable() {
        assert!(crate::minecraft_data::init());
        const N: usize = 2_000_000;
        let tags = [
            "minecraft:dirt",
            "minecraft:sand",
            "minecraft:logs",
            "minecraft:leaves",
            "minecraft:replaceable_by_trees",
            "minecraft:overworld_carver_replaceables",
            "minecraft:sculk_replaceable",
        ];
        let blocks: Vec<u16> = [
            "stone", "deepslate", "dirt", "grass_block", "oak_log", "oak_leaves", "water",
            "air", "sand", "tuff", "gravel", "short_grass",
        ]
        .iter()
        .map(|n| block_id(n))
        .collect();
        let mut old_cache: std::sync::Mutex<HashMap<String, Vec<u16>>> =
            std::sync::Mutex::new(HashMap::new());
        for &tag in &tags {
            let _ = ancien_is_in_tag(&old_cache, tag, 0);
        }
        let mut checksum = 0u64;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for i in 0..N {
                let tag = tags[i % tags.len()];
                let block = blocks[(i / tags.len()) % blocks.len()];
                if ancien_is_in_tag(&old_cache, tag, block) {
                    checksum += 1;
                }
            }
            best_old = best_old.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for i in 0..N {
                let tag = tags[i % tags.len()];
                let block = blocks[(i / tags.len()) % blocks.len()];
                if is_in_tag(tag, block) {
                    checksum += 1;
                }
            }
            best_new = best_new.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        let mut old_replaceable = f64::MAX;
        let mut new_replaceable = f64::MAX;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for i in 0..N {
                let block = blocks[i % blocks.len()];
                if is_replaceable_name(crate::minecraft_data::block_name(block)) {
                    checksum += 1;
                }
            }
            old_replaceable = old_replaceable.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        for _ in 0..5 {
            let start = std::time::Instant::now();
            for i in 0..N {
                let block = blocks[i % blocks.len()];
                if is_replaceable(block) {
                    checksum += 1;
                }
            }
            new_replaceable = new_replaceable.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "bench_is_in_tag ({N} appels, meilleur de 5) : ancien verrou+clone {best_old:.3} ms → table+bitset {best_new:.3} ms (gain ×{:.1})",
            best_old / best_new
        );
        eprintln!(
            "bench_is_replaceable ({N} appels, meilleur de 5) : nom+chaîne {old_replaceable:.3} ms → table dense {new_replaceable:.3} ms (gain ×{:.1})",
            old_replaceable / new_replaceable
        );
        assert!(checksum > 0);
    }
}
