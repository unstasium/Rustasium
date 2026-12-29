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
//   - **difficulté** : `Difficulty.NORMAL` (id 2, défaut Vanilla) ;
//   - **biome** `BiomeTags.INCREASED_FIRE_BURNOUT` : `k = -50` (délais
//     `checkBurnOut` 300/250 → 250/200, chance d'allumage alentour divisée par
//     2) ; tag résolu via `environment::biome_at` (mêmes biomes que
//     `worldgen/tags/worldgen/biome/increased_fire_burnout.json`) ;
//   - `TntBlock` : le TNT consumé par le feu est amorcé via [`edit_world`]
//     (`TntBlock.explode`, fuse 80) puis retiré ;
//   - **allumage autour de la lave** : `LavaFluid.randomTick` est porté ici
//     ([`random_tick_lava`]) ; la propriété `ignitedByLava` des blocs n'est pas
//     dans les données Prismarine, `isFlammable` est approché par la table de
//     combustibilité du feu ([`can_burn`], documenté) ;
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

/// `Difficulty.NORMAL.getId()` : le moteur n'a pas de réglage de difficulté,
/// la difficulté Vanilla par défaut est utilisée (`+ difficulty * 7`).
const DIFFICULTY_NORMAL: i32 = 2;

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

/// État d'un bloc au niveau monde.
fn state_at(world: &World, pos: Pos) -> u16 {
    world.get_state_world(pos.0, pos.1, pos.2)
}

/// `getStateForPlacement(level, pos)` : propriétés directionnelles marquées
/// quand le voisin peut brûler, si le sol n'est ni inflammable ni solide.
fn placement_state(world: &World, pos: Pos) -> u16 {
    let fire = fire_block();
    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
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

/// `checkBurnOut` : chance `1/delay` (pondérée par `burnOdds`) d'incendier le
/// voisin (âge `age + rand(5)/4`, si le feu ne s'éteint pas d'abord) ou de le
/// consommer.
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
    if rand_int(rng, (age + 10) as u32) < 5 && !is_raining_at(world, target) {
        let new_age = (age + rand_int(rng, 5) as i32 / 4).min(MAX_AGE as i32);
        let state = fire_state_with_age(world, target, new_age);
        edit_world(world, target, state, dirty);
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

    if !can_survive(world, pos) {
        // Vanilla retire le bloc ; le reste du tick est court-circuité
        // (simplification : plus rien à faire sur un bloc retiré).
        world.random_tick_rng = rng;
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
        return dirty;
    }

    let below = state_at(world, (pos.0, pos.1 - 1, pos.2));
    let infiniburn = is_infiniburn(world.dimension, block_of_state(below));

    // `isRaining() && isNearRain(pos) && random < 0.2 + age * 0.03` → retiré.
    if !infiniburn
        && is_raining()
        && is_near_rain(world, pos)
        && rand01(&mut rng) < 0.2 + age as f32 * 0.03
    {
        world.random_tick_rng = rng;
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
        return dirty;
    }

    let new_age = (age + rand_int(&mut rng, 3) as i32 / 2).min(MAX_AGE as i32);
    if new_age != age {
        let next = fire_state_with_age(world, pos, new_age);
        edit_world(world, pos, next, &mut dirty);
    }
    // Vanilla conserve `i` (âge **avant** le tirage) pour les tests suivants :
    // `i > 3`, `i == 15`, `checkBurnOut(..., i)` et `min(15, i + rand(5)/4)`.
    // Seul l'état écrit utilise `j` (`new_age`).

    if !infiniburn {
        if !is_valid_fire_location(world, pos) {
            // `!isFaceSturdy(below) || age > 3` → retiré, puis retour.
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
                    let mut chance = (odds as i32 + 40 + DIFFICULTY_NORMAL * 7) / (age + 30);
                    if increased_burnout {
                        chance /= 2;
                    }
                    if chance > 0
                        && rand_int(&mut rng, bound as u32) as i32 <= chance
                        && (!is_raining() || !is_near_rain(world, target))
                    {
                        let new_age = (age + rand_int(&mut rng, 5) as i32 / 4).min(MAX_AGE as i32);
                        let state = fire_state_with_age(world, target, new_age);
                        edit_world(world, target, state, &mut dirty);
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
/// `state.isFlammable(...)` — approché par [`can_burn`] (`ignitedByLava`
/// n'est pas dans les données Prismarine, documenté).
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
    can_burn(state_at(world, pos))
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
                    edit_world(world, p, fire, &mut dirty);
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
                edit_world(world, above, fire, &mut dirty);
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
        world.set_state_world(pos.0, pos.1, pos.2, state);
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
        world.set_state_world(8, 300, 8, state);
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
}