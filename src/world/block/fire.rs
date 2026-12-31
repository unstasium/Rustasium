// world/block/fire.rs — Propagation et extinction du **feu** (Vanilla
// `FireBlock` + `BaseFireBlock`, 1.20.1).
//
// Port fidèle des mécanismes de `FireBlock` :
//   - `tick` (tick **planifié** : `getFireTickDelay` = 30 + rand(10), ré-armé
//     à chaque tick) : survie (`canSurvive`), extinction par la pluie
//     (`0.2 + age * 0.03`), vieillissement (`min(15, age + rand(3)/2)`),
//     extinction quand plus aucun bloc inflammable n'est adjacent, incendie
//     des voisins (`checkBurnOut` : chances `300`/`250`) et allumage alentour
//     (3×3×6, chances d'allumage par bloc, difficulté × 7, `age + 30`) ;
//   - `getStateForPlacement` : propriétés directionnelles (`north`…`up`)
//     marquées pour les voisins inflammables ;
//   - `setFlammable` (`bootStrap`) : table (chances d'allumage, chances de
//     combustion) des blocs courants — liste complète du bootstrap Vanilla.
//
// Simplifications documentées (le moteur n'a pas les éléments correspondants) :
//   - **planification** : Vanilla planifie le premier tick dans `onPlace` ; le
//     moteur n'a pas de hook de pose, le premier tick est planifié par le
//     **random tick** qui échantillonne le feu (dédup par `(position, bloc)`) ;
//   - **pluie** : l'état météo est porté par [`super::environment`] (thread-
//     local, pas de champ `World`, poussé par `App::update_environment` depuis
//     `App.weather`) ; `isRainingAt` vérifie pluie active + ciel visible +
//     précipitation `RAIN` du biome (`Biome.getPrecipitationAt`, la neige et
//     les biomes secs ne comptent pas ; repli « pluie + ciel visible » sans
//     worldgen) ;
//   - **difficulté** : `world.difficulty` réel (0 Paix … 3 Difficile) ;
//   - **biome** `BiomeTags.INCREASED_FIRE_BURNOUT` : `k = -50` (délais
//     `checkBurnOut` 300/250 → 250/200, chance d'allumage alentour divisée par
//     2) ; tag résolu via `environment::biome_at` (mêmes biomes que
//     `worldgen/tags/worldgen/biome/increased_fire_burnout.json`) ;
//   - `TntBlock` : le TNT consumé par le feu est amorcé via [`edit_world`]
//     (`TntBlock.explode`, fuse 80) puis retiré ;
//   - **allumage autour de la lave** : `LavaFluid.randomTick` est porté ici
//     ([`random_tick_lava`]) ; `isFlammable` utilise la table exacte
//     `ignitedByLava` de `Blocks.java` ([`ignited_by_lava`], 264 blocs, bûches/
//     feuilles/lits inclus via leurs fabriques `log`/`leaves`/`bed`) ;
//   - **updateShape** : `neighbor_update` (`FireBlock.updateShape` /
//     `SoulFireBlock.updateShape`) retire immédiatement le feu sans support et
//     réévalue son état (`getStateWithAge` → `BaseFireBlock.getState`, qui
//     produit `soul_fire` sur sable/terre des âmes) en replanifiant un tick
//     (`onPlace`) ; le feu retiré par `!canSurvive` dans `tick` poursuit le
//     tick comme Vanilla (pas de retour anticipé, RNG conservé) ;
//   - **onPlace** : toute pose de feu sur un autre bloc tente aussi
//     `BaseFireBlock.onPlace` (allumage d'un cadre d'obsidienne) ;
//   - **contour** : `FireBlock.calculateShape` / `SoulFireBlock.getShape`
//     (plaques 1 px / `DOWN_AABB`) sont portés par
//     `physics::collision::interaction_outline_for_state`, donc ciblables au
//     raycast comme les autres blocs à collision vide ;
//   - la fumée/les particules et `onPlace` (portail) sont hors périmètre.
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::entity::{rand01, rand_int};
use crate::world::block::{
    block_of_state, default_state, edit_world, is_air_state, property, state_with_over,
};
use crate::world::chunk::{Chunk, BLOCK_AIR};
use crate::world::fluid::{fluid_of_state, FluidKind};
use crate::world::gen::dimension::Dimension;
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

use super::environment::{is_raining, is_raining_at};

/// `FireBlock.MAX_AGE`.
pub const MAX_AGE: u32 = 15;

/// `getFireTickDelay(random)` = `30 + random.nextInt(10)`.
const FIRE_TICK_DELAY_BASE: u32 = 30;

/// Bloc `fire` (0 si les données ne sont pas chargées : `is_fire` est faux).
pub fn fire_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("fire").unwrap_or(0))
}

/// Bloc `lava` (les fluides `water`/`lava` sont des blocs dans le registre).
pub fn lava_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("lava").unwrap_or(0))
}

/// Vrai si `block` est le bloc feu.
pub fn is_fire(block: u16) -> bool {
    block != 0 && block == fire_block()
}

/// Vrai si `block` est un bloc de lave (tous les états).
pub fn is_lava(block: u16) -> bool {
    block != 0 && block == lava_block()
}

/// Pré-filtre par palette : le feu (dont le random tick planifie le tick
/// manquant) et la lave (`LavaFluid.randomTick` : allumage alentour).
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: OnceLock<Vec<u16>> = OnceLock::new();
    if !crate::world::block::is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        let mut blocks = Vec::new();
        if fire_block() != 0 {
            blocks.push(fire_block());
        }
        if lava_block() != 0 {
            blocks.push(lava_block());
        }
        blocks
    })
}

// ─────────────────────────── Table de combustibilité ─────────────────────────

/// Types de bois du bootstrap Vanilla (`*_planks`, `*_slab`, `*_fence_gate`,
/// `*_fence`, `*_stairs`, `bamboo_mosaic*`).
const WOOD_TYPES: &[&str] = &[
    "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove", "bamboo",
];

/// Types à bûches/bois (`*_log`, `stripped_*_log`, `*_wood`, `stripped_*_wood`).
const LOG_TYPES: &[&str] = &[
    "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove",
];

/// Types à feuilles (`*_leaves`).
const LEAF_TYPES: &[&str] = &[
    "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove",
];

/// Couleurs de laine/tapis (`setFlammable` de `bootStrap`).
const DYE_COLORS: &[&str] = &[
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// Végétaux et petites plantes à 60/100 (bootstrap `setFlammable`).
const FLAMMABLE_PLANTS: &[&str] = &[
    "grass",
    "fern",
    "dead_bush",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
    "tall_grass",
    "large_fern",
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
    "torchflower",
    "pitcher_plant",
    "wither_rose",
    "pink_petals",
];

/// Table `igniteOdds`/`burnOdds` (Vanilla `FireBlock.bootStrap`), résolue en
/// IDs Prismarine à la demande puis densifiée en `Vec` indexé par ID de bloc :
/// `ignite_odds`/`burn_odds` sont appelés plusieurs fois par tick de feu
/// (voisins 3×3×6), un accès direct remplace le hachage `HashMap`.
fn flammability() -> &'static [(u32, u32)] {
    static TABLE: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table: HashMap<u16, (u32, u32)> = HashMap::new();
        let mut put = |name: String, ignite: u32, burn: u32| {
            if let Some(id) = crate::minecraft_data::id_by_name(&name) {
                table.insert(id, (ignite, burn));
            }
        };
        for w in WOOD_TYPES {
            for suffix in ["_planks", "_slab", "_fence_gate", "_fence", "_stairs"] {
                put(format!("{w}{suffix}"), 5, 20);
            }
        }
        put("bamboo_mosaic".into(), 5, 20);
        put("bamboo_mosaic_slab".into(), 5, 20);
        put("bamboo_mosaic_stairs".into(), 5, 20);
        for t in LOG_TYPES {
            for suffix in ["_log", "_wood"] {
                put(format!("{t}{suffix}"), 5, 5);
                put(format!("stripped_{t}{suffix}"), 5, 5);
            }
        }
        put("bamboo_block".into(), 5, 5);
        put("stripped_bamboo_block".into(), 5, 5);
        put("mangrove_roots".into(), 5, 20);
        for t in LEAF_TYPES {
            put(format!("{t}_leaves"), 30, 60);
        }
        put("azalea_leaves".into(), 30, 60);
        put("flowering_azalea_leaves".into(), 30, 60);
        put("bookshelf".into(), 30, 20);
        put("tnt".into(), 15, 100);
        for p in FLAMMABLE_PLANTS {
            put((*p).into(), 60, 100);
        }
        for c in DYE_COLORS {
            put(format!("{c}_wool"), 30, 60);
        }
        put("vine".into(), 15, 100);
        put("coal_block".into(), 5, 5);
        put("hay_block".into(), 60, 20);
        put("target".into(), 15, 20);
        for c in DYE_COLORS {
            put(format!("{c}_carpet"), 60, 20);
        }
        put("dried_kelp_block".into(), 30, 60);
        put("bamboo".into(), 60, 60);
        put("scaffolding".into(), 60, 60);
        put("lectern".into(), 30, 20);
        put("composter".into(), 5, 20);
        put("sweet_berry_bush".into(), 60, 100);
        put("beehive".into(), 5, 20);
        put("bee_nest".into(), 30, 20);
        put("cave_vines".into(), 15, 60);
        put("cave_vines_plant".into(), 15, 60);
        put("spore_blossom".into(), 60, 100);
        put("azalea".into(), 30, 60);
        put("flowering_azalea".into(), 30, 60);
        put("big_dripleaf".into(), 60, 100);
        put("big_dripleaf_stem".into(), 60, 100);
        put("small_dripleaf".into(), 60, 100);
        put("hanging_roots".into(), 30, 60);
        put("glow_lichen".into(), 15, 100);
        let max_id = table.keys().copied().max().unwrap_or(0) as usize;
        let mut dense = vec![(0u32, 0u32); max_id + 1];
        for (id, odds) in table {
            dense[id as usize] = odds;
        }
        dense
    })
}

/// `getIgniteOdds(BlockState)` : 0 si waterloggé, sinon la chance du bloc.
pub fn ignite_odds(state: u16) -> u32 {
    if property(state, "waterlogged") == Some("true") {
        return 0;
    }
    flammability()
        .get(block_of_state(state) as usize)
        .map(|&(ignite, _)| ignite)
        .unwrap_or(0)
}

/// `getBurnOdds(BlockState)` : 0 si waterloggé, sinon la chance du bloc.
pub fn burn_odds(state: u16) -> u32 {
    if property(state, "waterlogged") == Some("true") {
        return 0;
    }
    flammability()
        .get(block_of_state(state) as usize)
        .map(|&(_, burn)| burn)
        .unwrap_or(0)
}

/// `FireBlock.canBurn` : `getIgniteOdds(state) > 0`.
pub fn can_burn(state: u16) -> bool {
    ignite_odds(state) > 0
}

/// Table `ignitedByLava` de `Blocks.java` (1.20.1) : blocs que la lave peut
/// enflammer (`BlockBehaviour.Properties.ignitedByLava()`), dense par ID de
/// bloc comme `flammability()`. Inclut les bûches/planches/feuilles/lits via
/// leurs fabriques `log`/`leaves`/`bed`.
fn ignited_by_lava_table() -> &'static [bool] {
    static TABLE: OnceLock<Vec<bool>> = OnceLock::new();
    TABLE.get_or_init(|| {
        const NAMES: &[&str] = &[
            "oak_planks", "spruce_planks", "birch_planks", "jungle_planks", "acacia_planks", "cherry_planks", "dark_oak_planks", "mangrove_planks",
            "bamboo_planks", "bamboo_mosaic", "oak_log", "spruce_log", "birch_log", "jungle_log", "acacia_log", "cherry_log",
            "dark_oak_log", "mangrove_log", "mangrove_roots", "bamboo_block", "stripped_spruce_log", "stripped_birch_log", "stripped_jungle_log", "stripped_acacia_log",
            "stripped_cherry_log", "stripped_dark_oak_log", "stripped_oak_log", "stripped_mangrove_log", "stripped_bamboo_block", "oak_wood", "spruce_wood", "birch_wood",
            "jungle_wood", "acacia_wood", "cherry_wood", "dark_oak_wood", "mangrove_wood", "stripped_oak_wood", "stripped_spruce_wood", "stripped_birch_wood",
            "stripped_jungle_wood", "stripped_acacia_wood", "stripped_cherry_wood", "stripped_dark_oak_wood", "stripped_mangrove_wood", "oak_leaves", "spruce_leaves", "birch_leaves",
            "jungle_leaves", "acacia_leaves", "cherry_leaves", "dark_oak_leaves", "mangrove_leaves", "azalea_leaves", "flowering_azalea_leaves", "note_block",
            "white_bed", "orange_bed", "magenta_bed", "light_blue_bed", "yellow_bed", "lime_bed", "pink_bed", "gray_bed",
            "light_gray_bed", "cyan_bed", "purple_bed", "blue_bed", "brown_bed", "green_bed", "red_bed", "black_bed",
            "grass", "fern", "dead_bush", "white_wool", "orange_wool", "magenta_wool", "light_blue_wool", "yellow_wool",
            "lime_wool", "pink_wool", "gray_wool", "light_gray_wool", "cyan_wool", "purple_wool", "blue_wool", "brown_wool",
            "green_wool", "red_wool", "black_wool", "tnt", "bookshelf", "chiseled_bookshelf", "chest", "crafting_table",
            "oak_sign", "spruce_sign", "birch_sign", "acacia_sign", "cherry_sign", "jungle_sign", "dark_oak_sign", "mangrove_sign",
            "bamboo_sign", "oak_door", "oak_wall_sign", "spruce_wall_sign", "birch_wall_sign", "acacia_wall_sign", "cherry_wall_sign", "jungle_wall_sign",
            "dark_oak_wall_sign", "mangrove_wall_sign", "bamboo_wall_sign", "oak_hanging_sign", "spruce_hanging_sign", "birch_hanging_sign", "acacia_hanging_sign", "cherry_hanging_sign",
            "jungle_hanging_sign", "dark_oak_hanging_sign", "mangrove_hanging_sign", "bamboo_hanging_sign", "oak_wall_hanging_sign", "spruce_wall_hanging_sign", "birch_wall_hanging_sign", "acacia_wall_hanging_sign",
            "cherry_wall_hanging_sign", "jungle_wall_hanging_sign", "dark_oak_wall_hanging_sign", "mangrove_wall_hanging_sign", "bamboo_wall_hanging_sign", "oak_pressure_plate", "spruce_pressure_plate", "birch_pressure_plate",
            "jungle_pressure_plate", "acacia_pressure_plate", "cherry_pressure_plate", "dark_oak_pressure_plate", "mangrove_pressure_plate", "bamboo_pressure_plate", "jukebox", "oak_fence",
            "oak_trapdoor", "spruce_trapdoor", "birch_trapdoor", "jungle_trapdoor", "acacia_trapdoor", "cherry_trapdoor", "dark_oak_trapdoor", "mangrove_trapdoor",
            "bamboo_trapdoor", "brown_mushroom_block", "red_mushroom_block", "mushroom_stem", "vine", "glow_lichen", "oak_fence_gate", "trapped_chest",
            "daylight_detector", "white_carpet", "orange_carpet", "magenta_carpet", "light_blue_carpet", "yellow_carpet", "lime_carpet", "pink_carpet",
            "gray_carpet", "light_gray_carpet", "cyan_carpet", "purple_carpet", "blue_carpet", "brown_carpet", "green_carpet", "red_carpet",
            "black_carpet", "sunflower", "lilac", "rose_bush", "peony", "tall_grass", "large_fern", "white_banner",
            "orange_banner", "magenta_banner", "light_blue_banner", "yellow_banner", "lime_banner", "pink_banner", "gray_banner", "light_gray_banner",
            "cyan_banner", "purple_banner", "blue_banner", "brown_banner", "green_banner", "red_banner", "black_banner", "white_wall_banner",
            "orange_wall_banner", "magenta_wall_banner", "light_blue_wall_banner", "yellow_wall_banner", "lime_wall_banner", "pink_wall_banner", "gray_wall_banner", "light_gray_wall_banner",
            "cyan_wall_banner", "purple_wall_banner", "blue_wall_banner", "brown_wall_banner", "green_wall_banner", "red_wall_banner", "black_wall_banner", "oak_slab",
            "spruce_slab", "birch_slab", "jungle_slab", "acacia_slab", "cherry_slab", "dark_oak_slab", "mangrove_slab", "bamboo_slab",
            "bamboo_mosaic_slab", "spruce_fence_gate", "birch_fence_gate", "jungle_fence_gate", "acacia_fence_gate", "cherry_fence_gate", "dark_oak_fence_gate", "mangrove_fence_gate",
            "bamboo_fence_gate", "spruce_fence", "birch_fence", "jungle_fence", "acacia_fence", "cherry_fence", "dark_oak_fence", "mangrove_fence",
            "bamboo_fence", "spruce_door", "birch_door", "jungle_door", "acacia_door", "cherry_door", "dark_oak_door", "mangrove_door",
            "bamboo_door", "pitcher_plant", "bamboo_sapling", "bamboo", "loom", "barrel", "cartography_table", "fletching_table",
            "lectern", "smithing_table", "campfire", "soul_campfire", "composter", "bee_nest", "beehive", "hanging_roots",
        ];
        let max_id = crate::minecraft_data::block_count().max(1);
        let mut dense = vec![false; max_id];
        for name in NAMES {
            if let Some(id) = crate::minecraft_data::id_by_name(name) {
                if (id as usize) < dense.len() {
                    dense[id as usize] = true;
                }
            }
        }
        dense
    })
}

/// `BlockState.ignitedByLava()` : vrai si le bloc porte la propriété
/// `ignitedByLava` (table `Blocks.java`), quel que soit l'état.
pub fn ignited_by_lava(state: u16) -> bool {
    ignited_by_lava_table()
        .get(block_of_state(state) as usize)
        .copied()
        .unwrap_or(false)
}

// ──────────────────────────── États du feu ───────────────────────────────────

/// `getFireTickDelay(random)`.
pub fn tick_delay(rng: &mut u32) -> u32 {
    FIRE_TICK_DELAY_BASE + rand_int(rng, 10)
}

/// Biomes de `minecraft:increased_fire_burnout`
/// (`worldgen/tags/worldgen/biome/increased_fire_burnout.json`, 1.20.1).
pub const INCREASED_FIRE_BURNOUT_BIOMES: &[&str] = &[
    "minecraft:bamboo_jungle",
    "minecraft:mushroom_fields",
    "minecraft:mangrove_swamp",
    "minecraft:snowy_slopes",
    "minecraft:frozen_peaks",
    "minecraft:jagged_peaks",
    "minecraft:swamp",
    "minecraft:jungle",
];

/// Vrai si la clé de biome appartient à `BiomeTags.INCREASED_FIRE_BURNOUT`.
pub fn biome_increased_fire_burnout(biome_key: &str) -> bool {
    INCREASED_FIRE_BURNOUT_BIOMES.contains(&biome_key)
}

/// `Level.getBiome(pos).is(BiomeTags.INCREASED_FIRE_BURNOUT)` : faux si le
/// biome n'est pas résoluble (dimension custom sans worldgen, repli documenté).
pub fn has_increased_fire_burnout(world: &World, pos: Pos) -> bool {
    crate::world::block::environment::biome_at(world, pos)
        .map(|biome| biome_increased_fire_burnout(biome.key))
        .unwrap_or(false)
}

/// `k` de `FireBlock.tick` : `flag1 ? -50 : 0` (soustrait aux délais
/// `checkBurnOut` 300/250 ; la chance d'allumage est divisée par 2 si vrai).
pub fn burnout_delay_offset(increased: bool) -> i32 {
    if increased {
        -50
    } else {
        0
    }
}

/// Bloc `soul_fire` (0 si données absentes).
pub fn soul_fire_block() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| crate::minecraft_data::id_by_name("soul_fire").unwrap_or(0))
}

/// Vrai si `block` est `soul_fire` (`SoulFireBlock`).
pub fn is_soul_fire(block: u16) -> bool {
    let soul = soul_fire_block();
    soul != 0 && block == soul
}

/// `BlockTags.SOUL_FIRE_BASE_BLOCKS` (1.20.1) : `soul_sand`, `soul_soil`.
pub fn is_soul_fire_base(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "soul_sand" | "soul_soil"
    )
}

/// État d'un bloc au niveau monde.
fn state_at(world: &World, pos: Pos) -> u16 {
    world.get_state_world(pos.0, pos.1, pos.2)
}

/// `BaseFireBlock.getState(BlockGetter, BlockPos)` : `soul_fire` sur
/// `#soul_fire_base_blocks`, sinon `FireBlock.getStateForPlacement`
/// (propriétés directionnelles marquées quand le voisin peut brûler, si le
/// sol n'est ni inflammable ni solide).
fn placement_state(world: &World, pos: Pos) -> u16 {
    let fire = fire_block();
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    if is_soul_fire_base(below) {
        let soul = soul_fire_block();
        if soul != 0 {
            return default_state(soul);
        }
    }
    if can_burn(below) || Chunk::is_solid(block_of_state(below)) {
        return default_state(fire);
    }
    let mut state = default_state(fire);
    for (delta, name) in [
        ((-1, 0, 0), "west"),
        ((1, 0, 0), "east"),
        ((0, 0, -1), "north"),
        ((0, 0, 1), "south"),
        ((0, 1, 0), "up"),
    ] {
        let neighbor = state_at(world, (pos.0 + delta.0, pos.1 + delta.1, pos.2 + delta.2));
        let value = if can_burn(neighbor) { "true" } else { "false" };
        state = state_with_over(state, &[(name, value)]).unwrap_or(state);
    }
    state
}

/// `getStateWithAge(level, pos, age)` : état de feu (fraîchement évalué) avec
/// l'âge demandé.
fn fire_state_with_age(world: &World, pos: Pos, age: i32) -> u16 {
    let base = placement_state(world, pos);
    if block_of_state(base) != fire_block() {
        return base;
    }
    let age = age.to_string();
    state_with_over(base, &[("age", age.as_str())]).unwrap_or(base)
}

/// `isValidFireLocation` : au moins un des 6 voisins peut brûler.
fn is_valid_fire_location(world: &World, pos: Pos) -> bool {
    [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .iter()
    .any(|d| can_burn(state_at(world, (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2))))
}

/// `canSurvive` : base solide (`isFaceSturdy(..., UP)` approximé par
/// « bloc plein », comme `block_predicate`) ou voisin inflammable.
fn can_survive(world: &World, pos: Pos) -> bool {
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    Chunk::is_solid(block_of_state(below)) || is_valid_fire_location(world, pos)
}

/// `SoulFireBlock.canSurvive` : le bloc du dessous appartient à
/// `#soul_fire_base_blocks`.
fn can_survive_soul(world: &World, pos: Pos) -> bool {
    is_soul_fire_base(state_at(world, (pos.0, pos.1 - 1, pos.2)))
}

/// `FireBlock.updateShape` / `SoulFireBlock.updateShape` (`updateShape`
/// approché par le hook de voisinage) : un feu dont le support ou les voisins
/// inflammables disparaissent est retiré immédiatement ; sinon son état est
/// réévalué avec le même âge (`FireBlock.updateShape` →
/// `getStateWithAge` → `BaseFireBlock.getState`). L'écriture d'un feu passe
/// par `onPlace` : un tick est planifié (délai `30 + rand(10)`) comme
/// `FireBlock.onPlace`, en consommant le RNG du monde.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = state_at(world, pos);
    let block = block_of_state(state);
    if is_fire(block) {
        if !can_survive(world, pos) {
            edit_world(world, pos, BLOCK_AIR, &mut dirty);
            return dirty;
        }
        let age = property(state, "age")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0);
        let next = fire_state_with_age(world, pos, age);
        if next != state {
            edit_world(world, pos, next, &mut dirty);
            if block_of_state(next) == fire_block() {
                let mut rng = world.random_tick_rng;
                let delay = tick_delay(&mut rng);
                world.random_tick_rng = rng;
                world.schedule_block_tick(pos, fire_block(), delay, TickPriority::Normal);
            }
        }
    } else if is_soul_fire(block) {
        if !can_survive_soul(world, pos) {
            edit_world(world, pos, BLOCK_AIR, &mut dirty);
        } else {
            let next = default_state(soul_fire_block());
            if next != state {
                edit_world(world, pos, next, &mut dirty);
            }
        }
    }
    dirty
}

/// `getIgniteOdds(LevelReader, pos)` : 0 si la position n'est pas vide, sinon
/// le maximum des chances d'allumage des 6 voisins.
fn ignite_odds_at(world: &World, pos: Pos) -> u32 {
    if !is_air_state(state_at(world, pos)) {
        return 0;
    }
    let mut odds = 0;
    for d in [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ] {
        odds = odds.max(ignite_odds(state_at(
            world,
            (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2),
        )));
    }
    odds
}

/// `dimensionType().infiniburn()` : le feu ne s'éteint jamais sur ces blocs.
///
/// Tags officiels 1.20.1 (les `dimension_type` ne sont pas dans les données
/// embarquées, listes documentées) : Overworld → `#infiniburn_overworld`
/// (`netherrack`), Nether → `#infiniburn_nether` (`#base_stone_nether`),
/// End → `#infiniburn_end` (`bedrock`).
fn is_infiniburn(dimension: Dimension, below: u16) -> bool {
    match dimension {
        Dimension::Overworld => crate::minecraft_data::block_name(below) == "netherrack",
        Dimension::Nether => {
            crate::world::gen::tags::is_in_tag("minecraft:base_stone_nether", below)
        }
        Dimension::End => crate::minecraft_data::block_name(below) == "bedrock",
    }
}

/// `isNearRain` : `isRainingAt` sur la position ou un de ses 4 voisins
/// horizontaux.
fn is_near_rain(world: &World, pos: Pos) -> bool {
    is_raining_at(world, pos)
        || is_raining_at(world, (pos.0 - 1, pos.1, pos.2))
        || is_raining_at(world, (pos.0 + 1, pos.1, pos.2))
        || is_raining_at(world, (pos.0, pos.1, pos.2 - 1))
        || is_raining_at(world, (pos.0, pos.1, pos.2 + 1))
}

/// Chance d'allumage du feu alentour (`FireBlock.tick` :
/// `(odds + 40 + difficulty * 7) / (age + 30)`, divisée par 2 en biome
/// `increased_fire_burnout`). Retourne un entier, seuil de comparaison de
/// `random.nextInt(bound) <= chance`.
pub fn ignite_chance(odds: u32, difficulty: u8, age: i32, increased_burnout: bool) -> i32 {
    let mut chance = (odds as i32 + 40 + i32::from(difficulty.min(3)) * 7) / (age + 30);
    if increased_burnout {
        chance /= 2;
    }
    chance
}

/// Écrit un état de feu puis applique `FireBlock.onPlace` : si l'état écrit
/// est bien `fire` (et non `soul_fire`/air), planifie un tick dans
/// `30 + rand(10)` ticks en consommant `rng` (`scheduleTick` de `onPlace`).
/// L'ordre `setBlock` → `onPlace` est celui de `Level.setBlock` ; la file du
/// monde déduplique `(pos, bloc)` sans consommer d'autre aléa.
fn write_fire_with_on_place(
    world: &mut World,
    pos: Pos,
    state: u16,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let old_block = block_of_state(state_at(world, pos));
    let new_block = block_of_state(state);
    edit_world(world, pos, state, dirty);
    // `BaseFireBlock.onPlace` : un feu posé sur un autre bloc (pas un simple
    // vieillissement de feu) tente d'allumer un cadre d'obsidienne.
    if old_block != new_block && (is_fire(new_block) || is_soul_fire(new_block)) {
        let _ = crate::world::block::portal::try_ignite_portal_from_fire(world, pos);
    }
    if new_block == fire_block() {
        let delay = tick_delay(rng);
        world.schedule_block_tick(pos, fire_block(), delay, TickPriority::Normal);
    }
}

/// `checkBurnOut` : chance `1/delay` (pondérée par `burnOdds`) d'incendier le
/// voisin (âge `age + rand(5)/4`, si le feu ne s'éteint pas d'abord) ou de le
/// consommer. Un TNT touché est amorcé dans les deux branches (`TntBlock.
/// explode`) ; un feu posé déclenche `onPlace` (tick planifié + RNG).
fn check_burn_out(
    world: &mut World,
    target: Pos,
    delay: i32,
    age: i32,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let state = state_at(world, target);
    let odds = burn_odds(state);
    if odds == 0 || rand_int(rng, delay as u32) >= odds {
        return;
    }
    let was_tnt = crate::world::block_entity::tnt::is_tnt_block(block_of_state(state));
    if rand_int(rng, (age + 10) as u32) < 5 && !is_raining_at(world, target) {
        let new_age = (age + rand_int(rng, 5) as i32 / 4).min(MAX_AGE as i32);
        let next = fire_state_with_age(world, target, new_age);
        write_fire_with_on_place(world, target, next, rng, dirty);
        if was_tnt {
            // `edit_world` n'amorce le TNT que sur écriture d'air ; ici le feu
            // remplace le TNT, `TntBlock.explode` l'amorce quand même.
            crate::world::block_entity::tnt::prime_at(
                world,
                target,
                crate::world::block_entity::tnt::TntTrigger::Fire,
            );
        }
    } else {
        edit_world(world, target, BLOCK_AIR, dirty);
    }
}

// ─────────────────────────────── Tick planifié ───────────────────────────────

/// `FireBlock.tick` (tick planifié) : ré-armement, survie, pluie, âge,
/// combustion des voisins et allumage alentour. Renvoie les chunks dont un
/// état a changé.
pub fn tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let fire = fire_block();
    let state = state_at(world, pos);
    if block_of_state(state) != fire {
        return dirty;
    }
    let mut rng = world.random_tick_rng;
    // `FireBlock.tick` ligne 1 : le tick se ré-arme toujours.
    world.schedule_block_tick(pos, fire, tick_delay(&mut rng), TickPriority::Normal);
    // `if (getGameRules().getBoolean(RULE_DOFIRETICK))` : sans la règle, le feu
    // se ré-arme mais ne s'éteint, ne vieillit ni ne propage.
    if !world.do_fire_tick {
        world.random_tick_rng = rng;
        return dirty;
    }

    let age = property(state, "age")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);

    // `if (!state.canSurvive(level, pos)) level.removeBlock(pos, false);` —
    // Vanilla **poursuit** ensuite le tick (l'ancien état `state` reste lu pour
    // l'âge et la suite ; un feu re-posé par la branche d'âge est retiré plus
    // bas par `!isValidFireLocation`). Ne pas retourner ici : les tirages RNG
    // suivants (`nextInt(3)`, pluie, combustion) font partie de la séquence.
    if !can_survive(world, pos) {
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    }

    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    let infiniburn = is_infiniburn(world.dimension, block_of_state(below));

    // `isRaining() && isNearRain(pos) && random < 0.2 + age * 0.03` → retiré,
    // et la branche `else` (âge, combustion, allumage) est sautée.
    if !infiniburn
        && is_raining()
        && is_near_rain(world, pos)
        && rand01(&mut rng) < 0.2 + age as f32 * 0.03
    {
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    } else {
        let new_age = (age + rand_int(&mut rng, 3) as i32 / 2).min(MAX_AGE as i32);
        if new_age != age {
            let next = fire_state_with_age(world, pos, new_age);
            // `setBlock(pos, agedState, 4)` → `onPlace` (FireBlock) planifie un
            // tick et consomme le délai RNG (dédupliqué dans la file).
            write_fire_with_on_place(world, pos, next, &mut rng, &mut dirty);
        }
        // Vanilla conserve `i` (âge **avant** le tirage) pour les tests
        // suivants : `i > 3`, `i == 15`, `checkBurnOut(..., i)` et
        // `min(15, i + rand(5)/4)`. Seul l'état écrit utilise `j`.
        if !infiniburn {
            if !is_valid_fire_location(world, pos) {
                // `!below.isFaceSturdy(UP) || age > 3` → retiré, puis retour.
                if !Chunk::is_solid(block_of_state(below)) || age > 3 {
                    edit_world(world, pos, BLOCK_AIR, &mut dirty);
                }
                world.random_tick_rng = rng;
                return dirty;
            }
            // Feu à l'âge maximal sans combustible au sol : 1 chance sur 4 de
            // s'éteindre par tick.
            if age == MAX_AGE as i32 && rand_int(&mut rng, 4) == 0 && !can_burn(below) {
                world.random_tick_rng = rng;
                edit_world(world, pos, BLOCK_AIR, &mut dirty);
                return dirty;
            }
        }

        // `boolean flag1 = getBiome(pos).is(INCREASED_FIRE_BURNOUT); int k = flag1 ? -50 : 0;`
        let increased_burnout = has_increased_fire_burnout(world, pos);
        let k = burnout_delay_offset(increased_burnout);

        // `checkBurnOut` : east/west/north/south à 300 + k, down/up à 250 + k.
        check_burn_out(
            world,
            (pos.0 + 1, pos.1, pos.2),
            300 + k,
            age,
            &mut rng,
            &mut dirty,
        );
        check_burn_out(
            world,
            (pos.0 - 1, pos.1, pos.2),
            300 + k,
            age,
            &mut rng,
            &mut dirty,
        );
        check_burn_out(
            world,
            (pos.0, pos.1 - 1, pos.2),
            250 + k,
            age,
            &mut rng,
            &mut dirty,
        );
        check_burn_out(
            world,
            (pos.0, pos.1 + 1, pos.2),
            250 + k,
            age,
            &mut rng,
            &mut dirty,
        );
        check_burn_out(
            world,
            (pos.0, pos.1, pos.2 - 1),
            300 + k,
            age,
            &mut rng,
            &mut dirty,
        );
        check_burn_out(
            world,
            (pos.0, pos.1, pos.2 + 1),
            300 + k,
            age,
            &mut rng,
            &mut dirty,
        );

        // Allumage alentour : `for l (x) -1..=1, i1 (z) -1..=1, j1 (y) -1..=4`
        // (ordre Vanilla, pour un flux d'aléa identique).
        // `(l1 + 40 + difficulty * 7) / (age + 30)` : difficulté réelle du
        // monde (`Level.getDifficulty().getId()`), Paix 0 … Difficile 3.
        let difficulty = world.difficulty.min(3);
        for dx in -1..=1 {
            for dz in -1..=1 {
                for dy in -1..=4 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let mut bound = 100;
                    if dy > 1 {
                        bound += (dy - 1) * 100;
                    }
                    let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
                    let odds = ignite_odds_at(world, target);
                    if odds > 0 {
                        let chance = ignite_chance(odds, difficulty, age, increased_burnout);
                        if chance > 0
                            && rand_int(&mut rng, bound as u32) as i32 <= chance
                            && (!is_raining() || !is_near_rain(world, target))
                        {
                            let new_age =
                                (age + rand_int(&mut rng, 5) as i32 / 4).min(MAX_AGE as i32);
                            let next = fire_state_with_age(world, target, new_age);
                            write_fire_with_on_place(
                                world,
                                target,
                                next,
                                &mut rng,
                                &mut dirty,
                            );
                        }
                    }
                }
            }
        }
    }

    world.random_tick_rng = rng;
    dirty
}

/// Random tick d'un **état de feu** : Vanilla planifie le premier tick dans
/// `onPlace` ; sans hook de pose, le premier tick est planifié ici (dédupliqué
/// tant qu'un tick est en attente — le tick se ré-arme ensuite lui-même).
/// Aucun état ne change ici.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    world.schedule_block_tick(pos, fire_block(), tick_delay(rng), TickPriority::Normal);
    Vec::new()
}

/// `LavaFluid.isFlammable(level, pos)` : dans les bornes, chunk chargé et
/// `state.ignitedByLava()` (table `Blocks.java`, cf. [`ignited_by_lava`]).
fn is_flammable(world: &World, pos: Pos) -> bool {
    if pos.1 < 0 || pos.1 >= crate::world::chunk::CHUNK_SIZE_Y as i32 {
        return false;
    }
    if world
        .get_chunk(
            pos.0.div_euclid(crate::world::chunk::CHUNK_SIZE_X as i32),
            pos.2.div_euclid(crate::world::chunk::CHUNK_SIZE_Z as i32),
        )
        .is_none()
    {
        return false;
    }
    ignited_by_lava(state_at(world, pos))
}

/// `LavaFluid.hasFlammableNeighbours` : un des 6 voisins est inflammable.
fn has_flammable_neighbours(world: &World, pos: Pos) -> bool {
    [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .iter()
    .any(|d| is_flammable(world, (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2)))
}

/// `LavaFluid.randomTick` (random tick du **bloc de lave**, Vanilla
/// `LiquidBlock.randomTick` → `FluidState.randomTick`) : en montant, allume un
/// voisinage inflammable (`BaseFireBlock.getState`) ; sinon, pose du feu
/// au-dessus d'un bloc inflammable (même quirk que Vanilla : l'état de pose est
/// évalué à la position du bloc inflammable).
///
/// Renvoie les chunks dont un état a changé.
pub fn random_tick_lava(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    // `if (level.getGameRules().getBoolean(GameRules.RULE_DOFIRETICK))` : le
    // Java 1.20.1 ne teste **pas** la difficulté ici (seulement `doFireTick`).
    if !world.do_fire_tick {
        return dirty;
    }
    if fluid_of_state(state_at(world, pos)) != Some(FluidKind::Lava) {
        return dirty;
    }
    let i = rand_int(rng, 3) as i32;
    if i > 0 {
        let mut p = pos;
        for _ in 0..i {
            p = (
                p.0 + rand_int(rng, 3) as i32 - 1,
                p.1 + 1,
                p.2 + rand_int(rng, 3) as i32 - 1,
            );
            // `!level.isLoaded(p)` → arrêt (chunk déchargé).
            if world
                .get_chunk(p.0.div_euclid(16), p.2.div_euclid(16))
                .is_none()
            {
                return dirty;
            }
            let state = state_at(world, p);
            if is_air_state(state) {
                if has_flammable_neighbours(world, p) {
                    let fire = placement_state(world, p);
                    write_fire_with_on_place(world, p, fire, rng, &mut dirty);
                    return dirty;
                }
            } else if Chunk::is_solid(block_of_state(state)) {
                // `blockstate.blocksMotion()` : arrêt.
                return dirty;
            }
        }
    } else {
        for _ in 0..3 {
            let p = (
                pos.0 + rand_int(rng, 3) as i32 - 1,
                pos.1,
                pos.2 + rand_int(rng, 3) as i32 - 1,
            );
            if world
                .get_chunk(p.0.div_euclid(16), p.2.div_euclid(16))
                .is_none()
            {
                return dirty;
            }
            let above = (p.0, p.1 + 1, p.2);
            if is_air_state(state_at(world, above)) && is_flammable(world, p) {
                let fire = placement_state(world, p);
                write_fire_with_on_place(world, above, fire, rng, &mut dirty);
            }
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{property, state_with};
    use crate::world::chunk::{
        Chunk, BLOCK_AIR, BLOCK_OAK_PLANKS, BLOCK_STONE, CHUNK_SIZE_X, CHUNK_SIZE_Z,
    };
    use crate::world::gen::dimension::Dimension;
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Monde à un chunk vide (pas de worldgen : tests rapides et déterministes).
    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    /// Sol de pierre sous `y` et feu à `y` : tick planifié immédiat.
    fn fire_on_stone(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
        world.set_block_world(pos.0, pos.1 - 1, pos.2, BLOCK_STONE);
        let state = state_with(fire_block(), &[("age", "0")]).unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, state);
        world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
        tick(world, pos)
    }

    /// Table de combustibilité : quelques valeurs du bootstrap Vanilla.
    #[test]
    fn table_de_combustibilite_vanilla() {
        data();
        let planks = crate::world::block::default_state(BLOCK_OAK_PLANKS);
        let leaves = crate::world::block::default_state(crate::world::chunk::BLOCK_OAK_LEAVES);
        let stone = crate::world::block::default_state(BLOCK_STONE);
        assert_eq!(ignite_odds(planks), 5);
        assert_eq!(burn_odds(planks), 20);
        assert_eq!(ignite_odds(leaves), 30);
        assert_eq!(burn_odds(leaves), 60);
        assert_eq!(ignite_odds(stone), 0, "la pierre ne brûle pas");
        assert!(!can_burn(stone));
        assert!(can_burn(planks));
    }

    /// Sans sol solide ni voisin inflammable, le feu s'éteint à son tick.
    #[test]
    fn feu_s_eteint_sans_combustible() {
        data();
        let mut world = empty_world(1);
        let pos = (8, 300, 8);
        let state = state_with(fire_block(), &[("age", "0")]).unwrap();
        // Écriture directe (sans `updateShape`/`onPlace` synchrone) pour isoler
        // le tick planifié : `set_state_world` retirerait le feu immédiatement
        // (`BaseFireBlock.onPlace` → `canSurvive` faux).
        world.set_state_world_no_update(pos.0, pos.1, pos.2, state);
        world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
        let dirty = tick(&mut world, pos);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR, "feu retiré");
        assert_eq!(dirty, vec![(0, 0)], "chunk du feu sale");
    }

    /// Sur un sol solide, le feu survit et son tick se ré-arme.
    #[test]
    fn feu_survit_et_re_arme_son_tick() {
        data();
        let mut world = empty_world(2);
        let pos = (8, 300, 8);
        let dirty = fire_on_stone(&mut world, pos);
        assert!(is_fire(world.get_block_world(8, 300, 8)), "feu toujours là");
        assert_eq!(dirty.len(), 1);
        assert_eq!(world.ticks.len(), 1, "tick suivant en attente (ré-armé)");
    }

    /// `getStateForPlacement` : les propriétés directionnelles marquent les
    /// voisins inflammables quand le sol n'est ni solide ni inflammable.
    #[test]
    fn etat_de_pose_marque_les_voisins_inflammables() {
        data();
        let mut world = empty_world(3);
        world.set_block_world(9, 300, 8, BLOCK_OAK_PLANKS);
        let state = placement_state(&world, (8, 300, 8));
        assert_eq!(property(state, "east"), Some("true"), "planches à l'est");
        assert_eq!(property(state, "west"), Some("false"));
        assert_eq!(property(state, "age"), Some("0"));

        // Sol solide : état par défaut (aucune direction marquée).
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        let state = placement_state(&world, (8, 300, 8));
        assert_eq!(property(state, "east"), Some("false"));
    }

    /// Le bois adjacent finit par brûler (checkBurnOut : 300/20 pour les
    /// planches, allumage `age + rand(5)/4`).
    #[test]
    fn feu_consomme_le_bois_adjacent() {
        data();
        let mut world = empty_world(4);
        let pos = (8, 300, 8);
        fire_on_stone(&mut world, pos);
        world.set_block_world(9, 300, 8, BLOCK_OAK_PLANKS);
        // La pose des planches a pu être notifiée ; on planifie le feu.
        world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
        let mut consumed = false;
        for _ in 0..500 {
            world.tick();
            if world.get_block_world(9, 300, 8) != BLOCK_OAK_PLANKS {
                consumed = true;
                break;
            }
        }
        assert!(
            consumed,
            "les planches adjacentes doivent brûler en ≤ 500 ticks"
        );
    }

    /// Extinction par la pluie : à ciel ouvert, le feu disparaît ; sous un
    /// toit, `isNearRain` est faux et le feu survit.
    #[test]
    fn extinction_par_la_pluie() {
        data();
        crate::world::block::environment::set_raining(true);
        let mut world = empty_world(5);
        let pos = (8, 300, 8);
        fire_on_stone(&mut world, pos);
        let mut gone = false;
        // Le tirage d'extinction (~0.2 + âge×0.03) tombe au tick planifié du
        // feu (30–40 ticks) ; la séquence RNG du monde est partagée avec
        // `tickChunk` (glace/neige), donc on laisse plus de ticks qu'avant.
        for _ in 0..1000 {
            world.tick();
            if world.get_block_world(8, 300, 8) == BLOCK_AIR {
                gone = true;
                break;
            }
        }
        assert!(gone, "le feu s'éteint sous la pluie à ciel ouvert");
        crate::world::block::environment::set_raining(false);

        // Toit au-dessus du feu et de ses 4 voisins horizontaux : pas de pluie.
        crate::world::block::environment::set_raining(true);
        let mut world = empty_world(6);
        let pos = (8, 300, 8);
        fire_on_stone(&mut world, pos);
        for dx in -1..=1 {
            for dz in -1..=1 {
                world.set_block_world(8 + dx, 301, 8 + dz, BLOCK_STONE);
            }
        }
        for _ in 0..10 {
            world.tick();
        }
        assert!(
            is_fire(world.get_block_world(8, 300, 8)),
            "feu abrité de la pluie"
        );
        crate::world::block::environment::set_raining(false);
    }

    /// L'âge ne dépasse jamais 15 et progresse sur un sol solide.
    #[test]
    fn age_borne_a_15() {
        data();
        let mut world = empty_world(7);
        let pos = (8, 300, 8);
        fire_on_stone(&mut world, pos);
        let mut max_seen = 0u32;
        for _ in 0..3000 {
            world.tick();
            let state = world.get_state_world(8, 300, 8);
            if !is_fire(block_of_state(state)) {
                break;
            }
            max_seen = max_seen.max(
                property(state, "age")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
            );
        }
        assert!(max_seen >= 1, "l'âge avance (observé {max_seen})");
        assert!(
            max_seen <= MAX_AGE,
            "âge borné à {MAX_AGE} (observé {max_seen})"
        );
    }

    /// `infiniburn` : le feu sur netherrack (Overworld) ne s'éteint pas par
    /// âge/combustion ; la pluie ne l'atteint pas dans le Nether (pas de ciel).
    #[test]
    fn netherrack_est_ininflammable() {
        data();
        let netherrack = crate::minecraft_data::id_by_name("netherrack").expect("netherrack");
        let mut world = empty_world(8);
        let pos = (8, 300, 8);
        world.set_block_world(8, 299, 8, netherrack);
        let state = state_with(fire_block(), &[("age", "0")]).unwrap();
        world.set_state_world(8, 300, 8, state);
        assert!(is_infiniburn(Dimension::Overworld, netherrack));
        assert!(!is_infiniburn(Dimension::Overworld, BLOCK_STONE));
        // Le tick ré-armé ne s'éteint pas même à l'âge max : on force age=15.
        let max = state_with(fire_block(), &[("age", "15")]).unwrap();
        world.set_state_world(8, 300, 8, max);
        world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
        for _ in 0..20 {
            tick(&mut world, pos);
            world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
        }
        assert!(
            is_fire(world.get_block_world(8, 300, 8)),
            "netherrack : jamais éteint"
        );
    }

    /// Le dispatch : le feu est candidat au pré-filtre et son random tick
    /// planifie un tick (sans changer d'état).
    #[test]
    fn random_tick_planifie_le_premier_tick() {
        data();
        assert!(candidate_blocks().contains(&fire_block()));
        assert!(
            candidate_blocks().contains(&lava_block()),
            "la lave est candidate"
        );
        let mut world = empty_world(9);
        let pos = (8, 300, 8);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        let state = state_with(fire_block(), &[("age", "0")]).unwrap();
        world.set_state_world(8, 300, 8, state);
        let mut rng = 0x1234_5678u32;
        let dirty = random_tick(&mut world, pos, &mut rng);
        assert!(dirty.is_empty(), "aucun état changé par la planification");
        assert_eq!(world.ticks.len(), 1, "un tick de feu en attente");
        // Dédup : un second random tick ne double pas le tick.
        random_tick(&mut world, pos, &mut rng);
        assert_eq!(world.ticks.len(), 1);
    }

    /// `LavaFluid.randomTick` : la lave allume le voisinage inflammable (feu
    /// posé au-dessus des planches) et n'allume pas la pierre.
    #[test]
    fn lave_allume_le_bois() {
        data();
        use crate::world::fluid::{fluid_source_state, FluidKind};
        let mut world = empty_world(12);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_block_world(9, 300, 8, BLOCK_OAK_PLANKS);
        let mut rng = 0x5EED_CAFEu32;
        let mut ignited = false;
        for _ in 0..100 {
            if !random_tick_lava(&mut world, (8, 300, 8), &mut rng).is_empty() {
                ignited = true;
                break;
            }
        }
        assert!(ignited, "la lave allume le voisinage inflammable");
        let mut fire_found = false;
        for x in 7..=10 {
            for y in 300..=303 {
                for z in 7..=9 {
                    if is_fire(world.get_block_world(x, y, z)) {
                        fire_found = true;
                    }
                }
            }
        }
        assert!(fire_found, "un feu a été posé");

        // Pierre seule : aucun allumage (non inflammable).
        let mut world = empty_world(13);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Lava));
        world.set_block_world(9, 300, 8, BLOCK_STONE);
        let mut rng = 0x5EED_CAFEu32;
        for _ in 0..100 {
            assert!(random_tick_lava(&mut world, (8, 300, 8), &mut rng).is_empty());
        }
    }

    /// Le tick servi par `World::tick` (phase planifiée) retire un feu sans
    /// support et renvoie le chunk sale.
    #[test]
    fn world_tick_sert_le_tick_de_feu() {
        data();
        let mut world = empty_world(10);
        let pos = (8, 300, 8);
        let state = state_with(fire_block(), &[("age", "0")]).unwrap();
        world.set_state_world_no_update(8, 300, 8, state);
        world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
        let dirty = world.tick();
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert!(dirty.contains(&(0, 0)), "le chunk est renvoyé sale");
    }

    /// Les boucles de test utilisent bien un sol à `y-1` (garde-fou).
    #[test]
    fn placement_dans_les_bornes_du_chunk() {
        data();
        let mut world = empty_world(11);
        for x in 0..CHUNK_SIZE_X as i32 {
            for z in 0..CHUNK_SIZE_Z as i32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        let pos = (8, 300, 8);
        fire_on_stone(&mut world, pos);
        assert!(is_fire(world.get_block_world(8, 300, 8)));
    }

    /// Déterminisme : deux mondes identiques (même graine, mêmes poses)
    /// évoluent à l'identique sous les ticks de feu.
    #[test]
    fn feu_deterministe() {
        data();
        let run = || {
            let mut world = empty_world(21);
            let pos = (8, 300, 8);
            world.set_block_world(8, 299, 8, BLOCK_STONE);
            world.set_block_world(9, 299, 8, BLOCK_STONE);
            world.set_block_world(9, 300, 8, BLOCK_OAK_PLANKS);
            world.set_state_world(
                8,
                300,
                8,
                state_with(fire_block(), &[("age", "0")]).unwrap(),
            );
            world.schedule_block_tick(pos, fire_block(), 0, TickPriority::Normal);
            for _ in 0..300 {
                world.tick();
            }
            (
                world.get_state_world(8, 300, 8),
                world.get_state_world(9, 300, 8),
                world.get_state_world(9, 301, 8),
            )
        };
        assert_eq!(run(), run(), "même graine + mêmes poses → même évolution");
    }

    /// `BiomeTags.INCREASED_FIRE_BURNOUT` : liste 1.20.1 et k = -50.
    #[test]
    fn increased_fire_burnout_biome_and_delays() {
        data();
        assert!(biome_increased_fire_burnout("minecraft:jungle"));
        assert!(biome_increased_fire_burnout("minecraft:swamp"));
        assert!(biome_increased_fire_burnout("minecraft:bamboo_jungle"));
        assert!(biome_increased_fire_burnout("minecraft:mushroom_fields"));
        assert!(!biome_increased_fire_burnout("minecraft:plains"));
        assert!(!biome_increased_fire_burnout("minecraft:desert"));
        assert_eq!(burnout_delay_offset(true), -50);
        assert_eq!(burnout_delay_offset(false), 0);
        assert_eq!(300 + burnout_delay_offset(true), 250);
        assert_eq!(250 + burnout_delay_offset(true), 200);
    }

    /// Effet du biome sur le délai : `checkBurnOut` à 250 (jungle, k=-50) vs
    /// 300 (plains) consomme plus souvent les planches voisines ; et
    /// `has_increased_fire_burnout` délègue bien à `environment::biome_at`.
    #[test]
    fn increased_fire_burnout_tick_delays_and_resolution() {
        data();
        crate::world::block::environment::set_raining(false);
        // `check_burn_out` : planches (burnOdds 20), âge 0, même graine RNG ;
        // on cherche une graine où `nextInt(250) < 20` mais pas `nextInt(300)`.
        let mut distinguished = false;
        for seed in 1..=2000u32 {
            let mut run = |delay: i32| {
                let mut w = empty_world(33);
                w.set_block_world(8, 299, 8, BLOCK_STONE);
                w.set_block_world(9, 300, 8, BLOCK_OAK_PLANKS);
                let mut rng = seed;
                let mut dirty = Vec::new();
                check_burn_out(&mut w, (9, 300, 8), delay, 0, &mut rng, &mut dirty);
                w.get_block_world(9, 300, 8) == BLOCK_OAK_PLANKS
            };
            let remains_250 = run(300 + burnout_delay_offset(true));
            let remains_300 = run(300 + burnout_delay_offset(false));
            if remains_250 != remains_300 {
                distinguished = true;
                break;
            }
        }
        assert!(
            distinguished,
            "le délai 250 (k=-50) doit différer du délai 300 pour au moins une graine"
        );
        // Résolution monde : `has_increased_fire_burnout` suit la clé du biome
        // retournée par le worldgen.
        let world = World::with_seed(42);
        let expected = crate::world::block::environment::biome_at(&world, (8, 300, 8))
            .map(|b| biome_increased_fire_burnout(b.key));
        assert_eq!(
            expected.is_some(),
            true,
            "biome résolu pour la graine 42"
        );
        assert_eq!(
            has_increased_fire_burnout(&world, (8, 300, 8)),
            expected.unwrap_or(false)
        );
    }

    /// `ignitedByLava` : table exacte de `Blocks.java` (planches, bûches,
    /// feuilles, lits, panneaux, coffres… oui ; pierre, terre, pousse non).
    #[test]
    fn table_ignited_by_lava_vanilla() {
        data();
        for yes in [
            "oak_planks",
            "oak_log",
            "stripped_oak_log",
            "oak_leaves",
            "white_bed",
            "oak_sign",
            "oak_hanging_sign",
            "chest",
            "trapped_chest",
            "bookshelf",
            "white_wool",
            "tnt",
            "bamboo",
            "soul_campfire",
            "composter",
            "beehive",
        ] {
            let id = crate::minecraft_data::id_by_name(yes)
                .unwrap_or_else(|| panic!("bloc absent : {yes}"));
            assert!(
                ignited_by_lava(crate::world::block::default_state(id)),
                "{yes} est ignitedByLava"
            );
        }
        for no in [
            "stone",
            "dirt",
            "oak_sapling",
            "glass",
            "iron_block",
            "netherrack",
            "obsidian",
        ] {
            let id = crate::minecraft_data::id_by_name(no).unwrap();
            assert!(
                !ignited_by_lava(crate::world::block::default_state(id)),
                "{no} n'est pas ignitedByLava"
            );
        }
    }

    /// `FireBlock.updateShape` / `SoulFireBlock.updateShape` : retrait
    /// immédiat du feu dont le support disparaît, conversion en `soul_fire`
    /// sur sable/terre des âmes, retrait du feu d'âme sans base.
    #[test]
    fn update_shape_feu_et_feu_d_ame() {
        data();
        let mut world = empty_world(21);
        let pos = (8, 300, 8);
        world.set_state_world(8, 299, 8, crate::world::block::default_state(BLOCK_STONE));
        let fire = state_with(fire_block(), &[("age", "4")]).unwrap();
        world.set_state_world(pos.0, pos.1, pos.2, fire);
        assert_eq!(world.get_block_world(8, 300, 8), fire_block());

        // Support retiré → updateShape retire le feu immédiatement (sans
        // attendre son tick planifié).
        world.set_state_world(8, 299, 8, BLOCK_AIR);
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_AIR,
            "feu retiré dès la perte du support"
        );

        // Sable des âmes sous un feu → `updateShape` le convertit en
        // `soul_fire` (`BaseFireBlock.getState`).
        let soul_sand = crate::minecraft_data::id_by_name("soul_sand").unwrap();
        world.set_state_world(8, 299, 8, crate::world::block::default_state(BLOCK_STONE));
        world.set_state_world(9, 300, 8, BLOCK_AIR);
        let fire = state_with(fire_block(), &[("age", "2")]).unwrap();
        world.set_state_world_no_update(pos.0, pos.1, pos.2, fire);
        world.set_state_world(8, 299, 8, crate::world::block::default_state(soul_sand));
        assert_eq!(
            world.get_block_world(8, 300, 8),
            soul_fire_block(),
            "feu → feu d'âme sur sable des âmes"
        );
        // Base du feu d'âme retirée → retiré immédiatement.
        world.set_state_world(8, 299, 8, BLOCK_AIR);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);

        // `place_fire_at` sur sable des âmes pose `soul_fire` sans planifier de
        // tick de feu ordinaire (SoulFireBlock n'a pas d'`onPlace` FireBlock).
        world.set_state_world(8, 299, 8, crate::world::block::default_state(soul_sand));
        let before_ticks = world.ticks.len();
        assert!(crate::world::block::place_fire_at(&mut world, pos));
        assert_eq!(world.get_block_world(8, 300, 8), soul_fire_block());
        assert_eq!(world.ticks.len(), before_ticks, "aucun tick de feu ordinaire");
    }

    /// Chance d'allumage : difficulté réelle (0..3) et biome à combustion
    /// accrue (`increased_fire_burnout` divise par deux).
    #[test]
    fn chance_allumage_difficulte() {
        assert_eq!(ignite_chance(5, 0, 0, false), 45 / 30);
        assert_eq!(ignite_chance(5, 2, 0, false), 59 / 30);
        assert_eq!(ignite_chance(5, 3, 0, false), 66 / 30);
        assert_eq!(ignite_chance(5, 3, 15, false), 66 / 45);
        assert_eq!(ignite_chance(5, 3, 15, true), (66 / 45) / 2);
        // Difficulté au-delà de 3 bornée.
        assert_eq!(ignite_chance(5, 9, 0, false), ignite_chance(5, 3, 0, false));
    }
}
