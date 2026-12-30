// world/block/sapling.rs — Croissance des **pousses** (Vanilla `SaplingBlock`
// + `AbstractTreeGrower`/`AbstractMegaTreeGrower`, 1.20.1).
//
// Port de `SaplingBlock.randomTick` :
//   - lumière au-dessus (`getMaxLocalRawBrightness(above)`) ≥ 9 **et**
//     `random.nextInt(7) == 0` → `advanceTree` ;
//   - `stage == 0` → `stage = 1` (`cycle(STAGE)`) ;
//   - `stage == 1` → `treeGrower.growTree` : la pousse est retirée, l'arbre
//     est posé par la **feature configurée existante** du worldgen
//     (`world/gen/feature/tree.rs` via [`place_feature`]) ; si la pose échoue,
//     la pousse est restaurée (`AbstractTreeGrower.growTree`).
//
// Mappings pousse → feature (Vanilla `TreeGrowers`) :
//   - `AbstractTreeGrower.hasFlowers` (boîte 5×4×5 autour de la pousse,
//     `BlockTags.FLOWERS`) choisit les variantes `_bees_005` :
//     `oak_sapling` → `oak`/`oak_bees_005`, 10 % `fancy_oak`/`fancy_oak_bees_005`
//     (`OakTreeGrower`) ; `birch_sapling` → `birch`/`birch_bees_005` ;
//     `cherry_sapling` → `cherry`/`cherry_bees_005` ;
//   - `acacia_sapling` → `acacia` (pas de variante abeille) ;
//     `cherry_sapling` → `cherry` (repli `cherry_bees_005` : la variante
//     simple n'est pas référencée par les biomes de l'overworld embarqués) ;
//   - `spruce_sapling` → `spruce`, 2×2 → `mega_spruce`/`mega_pine`
//     (`SpruceTreeGrower`) ;
//   - `jungle_sapling` → `jungle_tree_no_vine` (repli `jungle_tree` : la
//     variante `_no_vine` n'est pas référencée par les biomes de l'overworld
//     embarqués, donc absente du registre), 2×2 → `mega_jungle_tree` ;
//   - `dark_oak_sapling` → **2×2 uniquement** (`DarkOakTreeGrower` : la
//     feature simple est `null`, une pousse isolée ne grandit jamais) ;
//   - `mangrove_propagule` (`MangrovePropaguleBlock`, `MangroveTreeGrower`) :
//       · `hanging=true` : `canSurvive` exige `mangrove_leaves` au-dessus ;
//         `randomTick` incrémente `age` (0..4, sans tirage RNG ni lumière)
//         jusqu'à 4 ; à 4 il ne fait plus rien ;
//       · `hanging=false` : `canSurvive` exige un sol `#dirt`, `farmland` ou
//         `clay` ; `randomTick` tire `nextInt(7) == 0` **sans test de
//         lumière** (surcharge Vanilla), puis `advanceTree` : `stage` 0 → 1,
//         puis `MangroveTreeGrower` choisit `tall_mangrove` (85 %) ou
//         `mangrove` (15 %) ; la pousse est retirée et restaurée si la pose
//         échoue ; `waterlogged` est conservé.
//     `getStateForPlacement` : `age=4`, `hanging=false`, `waterlogged` selon
//     l'eau présente ; `updateShape` (hook de voisinage) retire la propagule
//     dès qu'elle ne peut plus survivre.
//
// Simplifications documentées :
//   - `birch_bees_005` n'est référencée par aucun biome/placed feature du
//     registre embarqué : elle est dérivée de `birch` (clone de `TreeConfig`
//     + décorateur `Beehive { probability: 0.05 }`, seule différence du JSON
//     `birch_bees_005.json` vs `birch.json`) ;
//   - les pousses classiques portent `BushBlock.canSurvive`/`updateShape`
//     (`SaplingBlock` → `#minecraft:dirt` ou `farmland` en dessous ; retrait
//     par le hook de voisinage [`neighbor_update`]) ;
//   - la pose de l'arbre exige les **9 chunks** de la région 3×3 chargés
//     (comme la décoration) : sinon la croissance échoue et la pousse est
//     restaurée ;
//   - l'aléa de la feature est positionnel et déterministe
//     (`RandomSource.create(getSeed(x,y,z) ^ graine)`) au lieu du
//     `level.random` partagé de Vanilla — nécessaire au déterminisme des tests ;
//   - le hook `neighbor_update` de la propagule (comme celui des autres blocs
//     de ce lot) est appelé par `block::block_neighbor_update` depuis
//     `World::on_neighbor_changed` ; il n'y a pas de tick d'eau planifié pour
//     `waterlogged` (le moteur gère le waterlogging via `world::fluid`).
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::entity::{rand01, rand_int};
use crate::world::block::{
    block_of_state, edit_world, property, state_with_over,
};
use crate::world::chunk::{Chunk, BLOCK_AIR};
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::gen::carver::CarvingMask;
use crate::world::gen::feature::tree::TreeDecorator;
use crate::world::gen::feature::{
    self, ConfiguredFeature, FeatureRegistry, InlineFeature, Pos as GenPos, WorldGenRegion,
};
use crate::world::gen::rng::Rng;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

use super::environment::max_local_raw_brightness;

/// Pousses classiques (`SaplingBlock`) : `stage` 0/1.
const SAPLING_NAMES: &[&str] = &[
    "oak_sapling",
    "spruce_sapling",
    "birch_sapling",
    "jungle_sapling",
    "acacia_sapling",
    "dark_oak_sapling",
    "cherry_sapling",
];

/// `BlockTags.FLOWERS` (1.20.1, `data/minecraft/tags/blocks/flowers.json` =
/// `#small_flowers` + `#tall_flowers` + `flowering_azalea_leaves`,
/// `flowering_azalea`, `mangrove_propagule`, `cherry_leaves`, `pink_petals`).
const FLOWERS: &[&str] = &[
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
    "torchflower",
    "sunflower",
    "lilac",
    "peony",
    "rose_bush",
    "pitcher_plant",
    "flowering_azalea_leaves",
    "flowering_azalea",
    "mangrove_propagule",
    "cherry_leaves",
    "pink_petals",
];

/// Vrai si `block` appartient à `BlockTags.FLOWERS`.
fn is_flower_block(block: u16) -> bool {
    block != 0 && FLOWERS.contains(&crate::minecraft_data::block_name(block))
}

/// `AbstractTreeGrower.hasFlowers(level, pos)` : un bloc de `#minecraft:flowers`
/// dans `pos.below().north(2).west(2)` … `pos.above().south(2).east(2)`
/// (inclus, soit `x±2`, `y-1..=y+1`, `z±2`).
pub fn has_flowers(world: &World, pos: Pos) -> bool {
    for y in (pos.1 - 1)..=(pos.1 + 1) {
        for x in (pos.0 - 2)..=(pos.0 + 2) {
            for z in (pos.2 - 2)..=(pos.2 + 2) {
                let state = world.get_state_world(x, y, z);
                if is_flower_block(block_of_state(state)) {
                    return true;
                }
            }
        }
    }
    false
}

/// Vrai si `block` est une pousse (classique ou propagule de palétuvier).
pub fn is_sapling(block: u16) -> bool {
    SAPLING_NAMES.contains(&crate::minecraft_data::block_name(block))
        || is_mangrove_propagule(block)
}

/// Vrai si `block` est `mangrove_propagule`.
pub fn is_mangrove_propagule(block: u16) -> bool {
    crate::world::block::is_installed()
        && crate::minecraft_data::block_name(block) == "mangrove_propagule"
}

/// Pré-filtre par palette du passage de random ticks.
pub fn sapling_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !crate::world::block::is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        SAPLING_NAMES
            .iter()
            .chain(std::iter::once(&"mangrove_propagule"))
            .filter_map(|n| crate::minecraft_data::id_by_name(n))
            .collect()
    })
}

/// `SaplingBlock` / `BushBlock.canSurvive` : le bloc en dessous appartient à
/// `#minecraft:dirt` ou est `farmland` (`BushBlock.mayPlaceOn`).
pub fn sapling_can_survive(world: &World, pos: Pos, state: u16) -> bool {
    if is_mangrove_propagule(block_of_state(state)) {
        return mangrove_can_survive(world, pos, state);
    }
    if !SAPLING_NAMES.contains(&crate::minecraft_data::block_name(block_of_state(state))) {
        return false;
    }
    let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
    let below_block = block_of_state(below);
    crate::world::gen::tags::is_in_tag("minecraft:dirt", below_block)
        || crate::minecraft_data::block_name(below_block) == "farmland"
}

/// `MangrovePropaguleBlock.canSurvive` :
///   - suspendue (`hanging=true`) : le bloc au-dessus est `mangrove_leaves` ;
///   - sinon : `BushBlock.mayPlaceOn` (`#dirt` ou `farmland`) + `clay`.
pub fn mangrove_can_survive(world: &World, pos: Pos, state: u16) -> bool {
    if property(state, "hanging") == Some("true") {
        let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
        return crate::minecraft_data::block_name(block_of_state(above)) == "mangrove_leaves";
    }
    let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
    let below_block = block_of_state(below);
    crate::world::gen::tags::is_in_tag("minecraft:dirt", below_block)
        || crate::minecraft_data::block_name(below_block) == "farmland"
        || crate::minecraft_data::block_name(below_block) == "clay"
}

/// `MangrovePropaguleBlock.getStateForPlacement` : état par défaut
/// (`hanging=false`, `stage=0`) + `age=4` + `waterlogged` si la case contient
/// de l'eau.
pub fn mangrove_state_for_placement(world: &World, pos: Pos) -> u16 {
    let Some(block) = crate::minecraft_data::id_by_name("mangrove_propagule") else {
        return 0;
    };
    let base = crate::world::block::default_state(block);
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    let water = fluid_of_state_or_waterlogged(current) == Some(FluidKind::Water);
    state_with_over(
        base,
        &[
            ("hanging", "false"),
            ("age", "4"),
            ("waterlogged", if water { "true" } else { "false" }),
        ],
    )
    .unwrap_or(base)
}

/// Hook `updateShape` commun aux pousses (`SaplingBlock`/`BushBlock` et
/// `MangrovePropaguleBlock` : suppression dès que `canSurvive` est faux,
/// quelle que soit la direction modifiée).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_sapling(block) {
        return dirty;
    }
    if !sapling_can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    }
    dirty
}

/// Hook `updateShape` de `MangrovePropaguleBlock` (via `BushBlock` :
/// suppression dès que `canSurvive` est faux, quelle que soit la direction
/// modifiée).
pub fn mangrove_neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_mangrove_propagule(block_of_state(state)) {
        return dirty;
    }
    if !mangrove_can_survive(world, pos, state) {
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
    }
    dirty
}

/// `MangrovePropaguleBlock.randomTick`.
fn mangrove_random_tick(
    world: &mut World,
    pos: Pos,
    state: u16,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    if property(state, "hanging") == Some("true") {
        let age = property(state, "age")
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0);
        if age != 4 {
            let next_age = (age + 1).min(4).to_string();
            if let Some(next) =
                state_with_over(state, &[("age", next_age.as_str())])
            {
                edit_world(world, pos, next, dirty);
            }
        }
        return;
    }
    if rand_int(rng, 7) != 0 {
        return;
    }
    if property(state, "stage") != Some("1") {
        if let Some(next) = state_with_over(state, &[("stage", "1")]) {
            edit_world(world, pos, next, dirty);
        }
        return;
    }
    // `MangroveTreeGrower(0.85F)` : `nextFloat() < tallProbability` →
    // TALL_MANGROVE sinon MANGROVE.
    let feature = if rand01(rng) < 0.85 {
        "minecraft:tall_mangrove"
    } else {
        "minecraft:mangrove"
    };
    let seed = world.generator.seed() as i64;
    place_single(world, pos, &[feature], seed, dirty);
}

/// `SaplingBlock.randomTick` : stage 0 → 1, puis croissance à `stage == 1`.
/// Renvoie les chunks dont un état a changé.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_sapling(block) {
        return dirty;
    }
    if is_mangrove_propagule(block) {
        mangrove_random_tick(world, pos, state, rng, &mut dirty);
        return dirty;
    }
    // `getMaxLocalRawBrightness(pos.above()) >= 9 && random.nextInt(7) == 0`
    // (lumière réelle du moteur, repli ciel/heure pour un chunk non éclairé).
    if max_local_raw_brightness(world, (pos.0, pos.1 + 1, pos.2)) < 9
        || rand_int(rng, 7) != 0
    {
        return dirty;
    }
    if property(state, "stage") != Some("1") {
        if let Some(next) = state_with_over(state, &[("stage", "1")]) {
            edit_world(world, pos, next, &mut dirty);
        }
        return dirty;
    }
    grow(world, pos, block, rng, &mut dirty);
    dirty
}

/// `BoneMealItem.growCrop` sur `SaplingBlock` / `MangrovePropaguleBlock` :
/// `None` si le bloc n'est pas une pousse ; `Some(false)` si la cible n'est pas
/// valide (propagule suspendue déjà mûre) ; `Some(true)` si la poudre d'os est
/// consommée (même quand `isBonemealSuccess` échoue à 45 %).
///
/// `performBonemeal` : propagule suspendue → `cycle(AGE)` (sans tirage) ;
/// sinon `advanceTree` : `stage` 0 → 1, puis `treeGrower.growTree` (si la pose
/// échoue, `stage` revient à 0 comme `state.cycle(STAGE)`).
pub fn try_bonemeal(
    world: &mut World,
    pos: Pos,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) -> Option<bool> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_sapling(block) {
        return None;
    }
    if is_mangrove_propagule(block) && property(state, "hanging") == Some("true") {
        let age = property(state, "age")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        if age >= 4 {
            return Some(false);
        }
        let next_age = (age + 1).to_string();
        if let Some(next) = state_with_over(state, &[("age", next_age.as_str())]) {
            edit_world(world, pos, next, dirty);
        }
        return Some(true);
    }
    // `SaplingBlock.isBonemealSuccess` : `random.nextFloat() < 0.45F`.
    if rand01(rng) >= 0.45 {
        return Some(true);
    }
    if property(state, "stage") != Some("1") {
        if let Some(next) = state_with_over(state, &[("stage", "1")]) {
            edit_world(world, pos, next, dirty);
        }
        return Some(true);
    }
    if is_mangrove_propagule(block) {
        // `MangroveTreeGrower(0.85F)`.
        let feature = if rand01(rng) < 0.85 {
            "minecraft:tall_mangrove"
        } else {
            "minecraft:mangrove"
        };
        let seed = world.generator.seed() as i64;
        place_single(world, pos, &[feature], seed, dirty);
    } else {
        grow(world, pos, block, rng, dirty);
    }
    let after = world.get_state_world(pos.0, pos.1, pos.2);
    if block_of_state(after) == block && property(after, "stage") == Some("1") {
        if let Some(cycled) = state_with_over(after, &[("stage", "0")]) {
            edit_world(world, pos, cycled, dirty);
        }
    }
    Some(true)
}

/// `OakTreeGrower.getConfiguredFeature(random, hasFlowers)`.
fn oak_feature(fancy: bool, has_flowers: bool) -> &'static str {
    match (fancy, has_flowers) {
        (true, true) => "minecraft:fancy_oak_bees_005",
        (true, false) => "minecraft:fancy_oak",
        (false, true) => "minecraft:oak_bees_005",
        (false, false) => "minecraft:oak",
    }
}

/// `BirchTreeGrower.getConfiguredFeature(random, hasFlowers)`.
fn birch_feature(has_flowers: bool) -> &'static str {
    if has_flowers {
        "minecraft:birch_bees_005"
    } else {
        "minecraft:birch"
    }
}

/// `CherryTreeGrower.getConfiguredFeature(random, hasFlowers)`.
fn cherry_feature(has_flowers: bool) -> &'static str {
    if has_flowers {
        "minecraft:cherry_bees_005"
    } else {
        "minecraft:cherry"
    }
}

/// `AbstractTreeGrower.growTree` (dispatch par pousse).
fn grow(world: &mut World, pos: Pos, sapling: u16, rng: &mut u32, dirty: &mut Vec<ChunkKey>) {
    let name = crate::minecraft_data::block_name(sapling);
    let seed = world.generator.seed() as i64;
    match name {
        "oak_sapling" => {
            // `OakTreeGrower` : `nextInt(10) == 0` → fancy, puis
            // `hasFlowers` → variante `_bees_005`.
            let fancy = rand_int(rng, 10) == 0;
            let flowers = has_flowers(world, pos);
            let feature = oak_feature(fancy, flowers);
            place_single(world, pos, &[feature], seed, dirty);
        }
        "birch_sapling" => {
            let feature = birch_feature(has_flowers(world, pos));
            place_single(world, pos, &[feature], seed, dirty);
        }
        "acacia_sapling" => place_single(world, pos, &["minecraft:acacia"], seed, dirty),
        "cherry_sapling" => {
            let feature = cherry_feature(has_flowers(world, pos));
            // Repli documenté sur `cherry_bees_005` si `cherry` est absente
            // des biomes embarqués.
            place_single(
                world,
                pos,
                &[feature, "minecraft:cherry", "minecraft:cherry_bees_005"],
                seed,
                dirty,
            );
        }
        "spruce_sapling" | "jungle_sapling" | "dark_oak_sapling" => {
            // `AbstractMegaTreeGrower` : 2×2 d'abord.
            if let Some((corner, cells)) = two_by_two(world, pos, sapling) {
                let feature = match name {
                    "spruce_sapling" => {
                        if rand_int(rng, 2) == 0 {
                            "minecraft:mega_spruce"
                        } else {
                            "minecraft:mega_pine"
                        }
                    }
                    "jungle_sapling" => "minecraft:mega_jungle_tree",
                    // `dark_oak_sapling` : seule la variante 2×2 existe.
                    _ => "minecraft:dark_oak",
                };
                place_mega(world, corner, cells, sapling, &[feature], seed, dirty);
            } else if name == "dark_oak_sapling" {
                // `DarkOakTreeGrower.getConfiguredFeature` renvoie `null` :
                // une pousse isolée ne grandit pas (elle reste en stage 1).
            } else {
                let names: &[&str] = if name == "spruce_sapling" {
                    &["minecraft:spruce"]
                } else {
                    // `JungleTreeGrower` : `jungle_tree_no_vine`, avec repli sur
                    // `jungle_tree` (variante absente du registre embarqué).
                    &["minecraft:jungle_tree_no_vine", "minecraft:jungle_tree"]
                };
                place_single(world, pos, names, seed, dirty);
            }
        }
        _ => {}
    }
}

/// `AbstractMegaTreeGrower.isTwoByTwoSapling` : cherche un carré 2×2 de la
/// même pousse, en partant de `(0, 0)` puis `(0, -1)`, `(-1, 0)`, `(-1, -1)`
/// (ordre Vanilla).
fn two_by_two(world: &World, pos: Pos, sapling: u16) -> Option<(Pos, [Pos; 4])> {
    for i in [0, -1] {
        for j in [0, -1] {
            let cells = [
                (pos.0 + i, pos.1, pos.2 + j),
                (pos.0 + i + 1, pos.1, pos.2 + j),
                (pos.0 + i, pos.1, pos.2 + j + 1),
                (pos.0 + i + 1, pos.1, pos.2 + j + 1),
            ];
            let all = cells
                .iter()
                .all(|&(x, y, z)| block_of_state(world.get_state_world(x, y, z)) == sapling);
            if all {
                return Some(((pos.0 + i, pos.1, pos.2 + j), cells));
            }
        }
    }
    None
}

/// `AbstractTreeGrower.growTree` (simple) : retire la pousse, pose la feature,
/// restaure l'état d'origine si la pose échoue.
fn place_single(world: &mut World, pos: Pos, names: &[&str], seed: i64, dirty: &mut Vec<ChunkKey>) {
    let original = world.get_state_world(pos.0, pos.1, pos.2);
    edit_world(world, pos, BLOCK_AIR, dirty);
    match place_tree_feature(world, pos, names, seed) {
        Some(keys) => {
            for key in keys {
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
        }
        None => {
            edit_world(world, pos, original, dirty);
        }
    }
}

/// `AbstractMegaTreeGrower.placeMega` : retire les 4 pousses, pose la feature
/// au coin, restaure les 4 pousses si la pose échoue.
fn place_mega(
    world: &mut World,
    corner: Pos,
    cells: [Pos; 4],
    original: u16,
    names: &[&str],
    seed: i64,
    dirty: &mut Vec<ChunkKey>,
) {
    for cell in cells {
        edit_world(world, cell, BLOCK_AIR, dirty);
    }
    match place_tree_feature(world, corner, names, seed) {
        Some(keys) => {
            for key in keys {
                if !dirty.contains(&key) {
                    dirty.push(key);
                }
            }
        }
        None => {
            for cell in cells {
                edit_world(world, cell, original, dirty);
            }
        }
    }
}

/// Résout une feature d'arbre par nom dans le registre (`configured_all`).
///
/// Les variantes `_bees_005` référencées uniquement par un `TreeGrower` et
/// absentes du registre embarqué (cas de `minecraft:birch_bees_005`) sont
/// dérivées de l'arbre de base en appliquant le décorateur `Beehive` de
/// `birch_bees_005.json` (seule différence avec `birch.json` :
/// `probability = 0.05`, `decorators` vide → `[Beehive]`).
fn resolve_tree_feature(
    registry: &FeatureRegistry,
    name: &str,
) -> Option<Rc<ConfiguredFeature>> {
    if let Some(feature) = registry.configured_all.get(name) {
        return Some(feature.clone());
    }
    let base = name.strip_suffix("_bees_005")?;
    let base_feature = registry
        .configured_all
        .get(base)
        .or_else(|| match base {
            "minecraft:birch" => registry.configured_all.get("minecraft:birch_bees_0002"),
            _ => None,
        })?
        .clone();
    match &*base_feature {
        ConfiguredFeature::Tree(config) => {
            let mut config = (**config).clone();
            config.decorators = vec![TreeDecorator::Beehive { probability: 0.05 }];
            Some(Rc::new(ConfiguredFeature::Tree(Box::new(config))))
        }
        _ => Some(base_feature),
    }
}

/// Exécute `f` dans une région `WorldGenRegion` 3×3 verrouillée autour de
/// `origin` (coordonnées **moteur**), avec l'aléa positionnel déterministe
/// `legacy_positional_at(seed, x, y Vanilla, z)`.
fn with_feature_region_3x3<R>(
    world: &mut World,
    origin: Pos,
    seed: i64,
    f: impl FnOnce(&mut WorldGenRegion, &mut Rng, GenPos) -> R,
) -> Option<(R, Vec<ChunkKey>)> {
    let generator = crate::world::gen::world_gen_rc_dim(seed, world.dimension)?;
    let center = (origin.0.div_euclid(16), origin.2.div_euclid(16));
    let mut arcs: Vec<Arc<Mutex<Chunk>>> = Vec::with_capacity(9);
    let mut keys = [(0i32, 0i32); 9];
    for dz in -1..=1 {
        for dx in -1..=1 {
            let key = (center.0 + dx, center.1 + dz);
            let arc = world.chunks.get(&key)?.clone();
            keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
            arcs.push(arc);
        }
    }
    let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
    let mask = CarvingMask::new(generator.settings.min_y, generator.settings.height);
    let vanilla = GenPos::new(origin.0, origin.1 + generator.settings.min_y, origin.2);
    let mut region = WorldGenRegion::new(guards, keys, center, &generator, &mask);
    let mut rng = Rng::legacy_positional_at(seed, origin.0, vanilla.y, origin.2);
    let result = f(&mut region, &mut rng, vanilla);
    let written = region.written_chunks();
    drop(region);
    Some((result, written))
}

/// Pose une [`ConfiguredFeature`] dans une région 3×3 autour de `origin`
/// (coordonnées moteur), avec l'aléa positionnel déterministe `seed`.
///
/// Renvoie `Some(chunks écrits)` si la feature a été posée, `None` si un chunk
/// de la région manque ou si la pose échoue (`place_feature` renvoie faux).
/// Partagé entre la croissance des pousses et la poudre d'os du distributeur
/// (`world::block_entity::dispenser`).
pub(crate) fn place_configured_feature_3x3(
    world: &mut World,
    origin: Pos,
    feature: &ConfiguredFeature,
    seed: i64,
) -> Option<Vec<ChunkKey>> {
    let (placed, written) = with_feature_region_3x3(world, origin, seed, |region, rng, vanilla| {
        feature::place_feature(feature, region, rng, vanilla)
    })?;
    placed.then_some(written)
}

/// Pose une [`InlineFeature`] (feature + placement) dans une région 3×3
/// autour de `origin`, même aléa positionnel. Utilisé par
/// `GrassBlock.performBonemeal` (feature interne d'un `RandomPatch` de fleur
/// du biome) et `grass_bonemeal`.
pub(crate) fn place_inline_feature_3x3(
    world: &mut World,
    origin: Pos,
    inline: &InlineFeature,
    seed: i64,
) -> Option<Vec<ChunkKey>> {
    let (placed, written) = with_feature_region_3x3(world, origin, seed, |region, rng, vanilla| {
        feature::place_inline(region, rng, vanilla, inline)
    })?;
    placed.then_some(written)
}

/// Pose une feature configurée (`FeatureRegistry.configured_all`) dans une
/// région 3×3 verrouillée autour de `origin` (coordonnées **moteur**).
///
/// `None` si un chunk de la région manque, si aucune feature candidate n'est
/// chargée ou si la pose échoue. Les coordonnées de la feature sont des
/// coordonnées Vanilla (`local + min_y`), comme la décoration.
fn place_tree_feature(
    world: &mut World,
    origin: Pos,
    names: &[&str],
    seed: i64,
) -> Option<Vec<ChunkKey>> {
    let generator = crate::world::gen::world_gen_rc_dim(seed, world.dimension)?;
    let feature = names
        .iter()
        .find_map(|name| resolve_tree_feature(&generator.features, name))?;
    place_configured_feature_3x3(world, origin, &feature, seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::{BLOCK_OAK_LOG, BLOCK_STONE};
    use std::rc::Rc;
use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn sapling_id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name}"))
    }

    /// Monde à région 3×3 de chunks vides (la pose d'arbre exige les 9 chunks).
    /// Le sol `y = 299` est de la terre : les pousses classiques exigent
    /// `#minecraft:dirt` en dessous (`BushBlock.canSurvive`).
    fn empty_world_3x3(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        for dz in -1..=1 {
            for dx in -1..=1 {
                world
                    .chunks
                    .insert((dx, dz), Arc::new(Mutex::new(Chunk::new(dx, dz))));
            }
        }
        let dirt = crate::world::block::default_state(crate::world::chunk::BLOCK_DIRT);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let arc = world.chunks[&(dx, dz)].clone();
                let mut chunk = arc.lock().unwrap();
                for z in 0..crate::world::chunk::CHUNK_SIZE_Z {
                    for x in 0..crate::world::chunk::CHUNK_SIZE_X {
                        chunk.set_state(x, 299, z, dirt);
                    }
                }
            }
        }
        world
    }

    /// Compte les blocs d'un nom dans le chunk `(0, 0)`.
    fn count_block(world: &World, name: &str) -> usize {
        let arc = world.chunks.get(&(0, 0)).unwrap().clone();
        let chunk = arc.lock().unwrap();
        let mut count = 0;
        for y in 0..crate::world::chunk::CHUNK_SIZE_Y {
            for x in 0..crate::world::chunk::CHUNK_SIZE_X {
                for z in 0..crate::world::chunk::CHUNK_SIZE_Z {
                    if crate::minecraft_data::block_name(crate::world::block::block_of_state(
                        chunk.get_state(x, y, z),
                    )) == name
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Pousse de chêne : stage 0 → 1 puis arbre posé par la feature `oak`
    /// (tronc à la position, feuilles autour).
    #[test]
    fn pousse_de_chene_grandit_par_etapes() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = empty_world_3x3(1);
        let pos = (8, 300, 8);
        let sapling = state_with(sapling_id("oak_sapling"), &[("stage", "0")]).unwrap();
        world.set_state_world(8, 300, 8, sapling);
        let mut rng = 0xABCD_1234u32;

        // Étape 1 : stage 1 (la pousse reste une pousse).
        let mut staged = false;
        for _ in 0..500 {
            if !random_tick(&mut world, pos, &mut rng).is_empty() {
                staged = true;
                break;
            }
        }
        assert!(staged, "la pousse avance en ≤ 500 random ticks");
        assert_eq!(world.get_block_world(8, 300, 8), sapling_id("oak_sapling"));
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "stage"),
            Some("1")
        );

        // Étape 2 : l'arbre remplace la pousse (tronc de chêne à la position).
        let mut grown = false;
        for _ in 0..500 {
            if !random_tick(&mut world, pos, &mut rng).is_empty() {
                grown = true;
                break;
            }
        }
        assert!(grown, "l'arbre est posé en ≤ 500 random ticks");
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_OAK_LOG, "tronc");
        assert!(count_block(&world, "oak_leaves") > 0, "feuillage posé");
        // Le sol sous l'arbre a été mis à la terre (`setDirtAt`).
        assert_eq!(
            world.get_block_world(8, 299, 8),
            crate::world::chunk::BLOCK_DIRT
        );
    }

    /// Sans lumière (bloc plein au-dessus), la pousse ne grandit pas ; de nuit
    /// non plus (lumière 4 < 9).
    #[test]
    fn pousse_sans_lumiere_ne_grandit_pas() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = empty_world_3x3(2);
        let pos = (8, 300, 8);
        let sapling = state_with(sapling_id("oak_sapling"), &[("stage", "0")]).unwrap();
        world.set_state_world(8, 300, 8, sapling);
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        let mut rng = 0x1234_5678u32;
        for _ in 0..200 {
            assert!(random_tick(&mut world, pos, &mut rng).is_empty());
        }
        assert_eq!(
            property(world.get_state_world(8, 300, 8), "stage"),
            Some("0"),
            "aucune avancée"
        );

        // Nuit à ciel ouvert : lumière 4 < 9.
        let mut world = empty_world_3x3(3);
        world.set_state_world(8, 300, 8, sapling);
        crate::world::block::environment::set_daytime(false);
        let mut rng = 0x1234_5678u32;
        for _ in 0..200 {
            assert!(random_tick(&mut world, pos, &mut rng).is_empty());
        }
        assert_eq!(world.get_block_world(8, 300, 8), sapling_id("oak_sapling"));
        crate::world::block::environment::set_daytime(true);
    }

    /// Région 3×3 incomplète : la pose échoue et la pousse est restaurée
    /// (`AbstractTreeGrower.growTree`).
    #[test]
    fn pose_impossible_restaure_la_pousse() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = World::with_seed(4);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        let pos = (8, 300, 8);
        let sapling = state_with(sapling_id("oak_sapling"), &[("stage", "1")]).unwrap();
        world.set_block_world(8, 299, 8, crate::world::chunk::BLOCK_DIRT);
        world.set_state_world(8, 300, 8, sapling);
        let mut rng = 0xDEAD_BEEFu32;
        let mut attempts = 0;
        for _ in 0..2000 {
            random_tick(&mut world, pos, &mut rng);
            attempts += 1;
            assert_eq!(
                world.get_block_world(8, 300, 8),
                sapling_id("oak_sapling"),
                "pousse restaurée"
            );
        }
        assert!(attempts > 0);
    }

    /// `DarkOakTreeGrower` : une pousse isolée ne grandit jamais (feature
    /// simple `null`), elle reste en stage 1.
    #[test]
    fn dark_oak_isolee_ne_grandit_pas() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = empty_world_3x3(5);
        let pos = (8, 300, 8);
        let sapling = state_with(sapling_id("dark_oak_sapling"), &[("stage", "1")]).unwrap();
        world.set_state_world(8, 300, 8, sapling);
        let mut rng = 0x0BAD_F00Du32;
        for _ in 0..500 {
            random_tick(&mut world, pos, &mut rng);
        }
        assert_eq!(
            world.get_block_world(8, 300, 8),
            sapling_id("dark_oak_sapling")
        );
    }

    /// 2×2 de pousses d'épicéa : `AbstractMegaTreeGrower` pose le mega arbre
    /// (les 4 pousses sont retirées).
    #[test]
    fn mega_2x2_de_pousses() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = empty_world_3x3(6);
        let spruce = sapling_id("spruce_sapling");
        let sapling = state_with(spruce, &[("stage", "1")]).unwrap();
        for x in 8..=9 {
            for z in 8..=9 {
                world.set_state_world(x, 300, z, sapling);
            }
        }
        let mut rng = 0xFEED_FACEu32;
        let mut grown = false;
        for _ in 0..500 {
            if !random_tick(&mut world, (8, 300, 8), &mut rng).is_empty() {
                grown = true;
                break;
            }
        }
        assert!(grown, "le mega arbre est posé");
        for x in 8..=9 {
            for z in 8..=9 {
                assert_eq!(
                    world.get_block_world(x, 300, z),
                    crate::minecraft_data::id_by_name("spruce_log").unwrap(),
                    "les 4 pousses sont remplacées par le tronc"
                );
            }
        }
        assert!(
            count_block(&world, "spruce_leaves") > 0,
            "feuillage du mega arbre"
        );
    }

    /// Dispatch et pré-filtre : les 7 pousses sont candidates et classées
    /// « comportement monde ».
    #[test]
    fn dispatch_et_candidats() {
        data();
        use crate::world::block::{random_tick_dispatch, RandomTickKind};
        let candidates = sapling_blocks();
        for name in SAPLING_NAMES {
            let id = sapling_id(name);
            assert!(is_sapling(id), "{name} reconnue");
            assert!(candidates.contains(&id), "{name} candidate");
            assert_eq!(
                random_tick_dispatch(default_state(id)),
                RandomTickKind::World
            );
        }
        assert!(!is_sapling(BLOCK_STONE));
    }

    /// Pousse de cerisier : la feature de repli `cherry_bees_005` pose bien
    /// l'arbre (décorateur `beehive` porté par `tree.rs`).
    #[test]
    fn pousse_de_cerisier_grandit() {
        data();
        crate::world::block::environment::set_daytime(true);
        let mut world = empty_world_3x3(7);
        let pos = (8, 300, 8);
        let sapling = state_with(sapling_id("cherry_sapling"), &[("stage", "1")]).unwrap();
        world.set_state_world(8, 300, 8, sapling);
        let mut rng = 0xC0DE_CAFEu32;
        let mut grown = false;
        for _ in 0..500 {
            if !random_tick(&mut world, pos, &mut rng).is_empty() {
                grown = true;
                break;
            }
        }
        assert!(grown, "le cerisier est posé");
        assert_eq!(
            world.get_block_world(8, 300, 8),
            crate::minecraft_data::id_by_name("cherry_log").unwrap(),
            "tronc de cerisier"
        );
        assert!(count_block(&world, "cherry_leaves") > 0, "feuillage");
    }

    /// Les features ciblées par les pousses sont chargées dans le registre du
    /// worldgen (garde-fou du mapping pousse → arbre ; les variantes absentes
    /// des biomes embarqués ont un repli documenté).
    #[test]
    fn features_de_pousses_chargees() {
        data();
        let generator = crate::world::gen::world_gen_rc(42).expect("générateur worldgen");
        for names in [
            &["minecraft:oak", "minecraft:fancy_oak"][..],
            &["minecraft:birch"][..],
            &["minecraft:spruce"][..],
            &["minecraft:acacia"][..],
            &["minecraft:cherry", "minecraft:cherry_bees_005"][..],
            &["minecraft:jungle_tree_no_vine", "minecraft:jungle_tree"][..],
            &["minecraft:mega_spruce", "minecraft:mega_pine"][..],
            &["minecraft:mega_jungle_tree"][..],
            &["minecraft:dark_oak"][..],
            &["minecraft:mangrove", "minecraft:tall_mangrove"][..],
        ] {
            assert!(
                names
                    .iter()
                    .any(|n| generator.features.configured_all.contains_key(*n)),
                "aucune feature chargée parmi {names:?}"
            );
        }
        // Les deux variantes mangrove sont des arbres portés (pas Unsupported).
        for name in ["minecraft:mangrove", "minecraft:tall_mangrove"] {
            let feature = generator
                .features
                .configured_all
                .get(name)
                .unwrap_or_else(|| panic!("{name} absente"));
            assert!(
                matches!(
                    &**feature,
                    crate::world::gen::feature::ConfiguredFeature::Tree(_)
                ),
                "{name} doit être une feature d'arbre"
            );
        }
    }

    /// La propagule de palétuvier est reconnue, candidate et dispatchée monde.
    #[test]
    fn mangrove_dispatch_et_candidats() {
        data();
        use crate::world::block::{random_tick_dispatch, RandomTickKind};
        let id = sapling_id("mangrove_propagule");
        assert!(is_mangrove_propagule(id));
        assert!(is_sapling(id));
        assert!(sapling_blocks().contains(&id));
        assert_eq!(
            random_tick_dispatch(default_state(id)),
            RandomTickKind::World
        );
    }

    /// Non suspendue : `stage` 0 → 1 puis arbre mangrove poussé **sans test de
    /// lumière** (`nextInt(7) == 0` seul) ; `waterlogged` conservé pendant la
    /// montée en stage.
    #[test]
    fn mangrove_non_suspendue_avance_et_pousse_un_arbre_sans_lumiere() {
        data();
        crate::world::block::environment::set_daytime(false);
        let mut world = empty_world_3x3(8);
        world.set_block_world(8, 299, 8, crate::world::chunk::BLOCK_DIRT);
        // Sol plein sur les 3×3 chunks (comme le test de feature mangrove) :
        // `MangroveRootPlacer.simulateRoots` exige que les racines butent sur
        // un bloc non traversable avant `maxRootLength` (l'air laisse la
        // récursion atteindre la limite et fait échouer la pose).
        {
            let dirt = crate::world::block::default_state(crate::world::chunk::BLOCK_DIRT);
            for arc in world.chunks.values() {
                let mut chunk = arc.lock().unwrap();
                for lz in 0..crate::world::chunk::CHUNK_SIZE_Z {
                    for lx in 0..crate::world::chunk::CHUNK_SIZE_X {
                        chunk.set_state(lx, 299, lz, dirt);
                    }
                }
            }
        }
        let propagule = state_with(
            sapling_id("mangrove_propagule"),
            &[
                ("age", "4"),
                ("hanging", "false"),
                ("stage", "0"),
                ("waterlogged", "true"),
            ],
        )
        .unwrap();
        world.set_state_world(8, 300, 8, propagule);
        let mut rng = 0x0A11_5701u32;

        let mut staged = false;
        for _ in 0..200 {
            if !random_tick(&mut world, (8, 300, 8), &mut rng).is_empty() {
                staged = true;
                break;
            }
        }
        assert!(staged, "la propagule passe en stage 1");
        let state = world.get_state_world(8, 300, 8);
        assert_eq!(block_of_state(state), sapling_id("mangrove_propagule"));
        assert_eq!(property(state, "stage"), Some("1"));
        assert_eq!(property(state, "waterlogged"), Some("true"));

        let mut grown = false;
        for _ in 0..1000 {
            random_tick(&mut world, (8, 300, 8), &mut rng);
            if count_block(&world, "mangrove_log") > 0 {
                grown = true;
                break;
            }
        }
        assert!(grown, "l'arbre mangrove est posé");
        assert_ne!(
            block_of_state(world.get_state_world(8, 300, 8)),
            sapling_id("mangrove_propagule"),
            "la propagule est remplacée par l'arbre"
        );
        assert!(count_block(&world, "mangrove_log") > 0, "tronc de mangrove");
        assert!(
            count_block(&world, "mangrove_leaves") > 0,
            "feuillage de mangrove"
        );
        crate::world::block::environment::set_daytime(true);
    }

    /// Suspendue : `age` 0 → 1 → 2 → 3 → 4 à chaque random tick (sans consommer
    /// le RNG) ; à 4, plus rien. Retirer les feuilles de mangrove au-dessus
    /// retire la propagule (hook `updateShape`).
    #[test]
    fn mangrove_suspendue_age_jusqua_4_et_survie() {
        data();
        let mut world = empty_world_3x3(9);
        let leaves = crate::world::block::default_state(sapling_id("mangrove_leaves"));
        world.set_state_world(8, 301, 8, leaves);
        let hanging = |age: u8| {
            state_with(
                sapling_id("mangrove_propagule"),
                &[
                    ("age", age.to_string().as_str()),
                    ("hanging", "true"),
                    ("stage", "0"),
                    ("waterlogged", "true"),
                ],
            )
            .unwrap()
        };
        world.set_state_world(8, 300, 8, hanging(0));
        let mut rng = 0xDEAD_BEEFu32;
        for expected in 1..=4u8 {
            let before = rng;
            let dirty = random_tick(&mut world, (8, 300, 8), &mut rng);
            assert_eq!(dirty, vec![(0, 0)], "âge {expected}");
            assert_eq!(rng, before, "aucun tirage RNG pour l'âge");
            let state = world.get_state_world(8, 300, 8);
            assert_eq!(
                property(state, "age"),
                Some(expected.to_string().as_str())
            );
            assert_eq!(property(state, "hanging"), Some("true"));
            assert_eq!(property(state, "waterlogged"), Some("true"), "conservé");
        }
        // À l'âge 4 : rien ne change, même avec une graine favorable.
        let full = world.get_state_world(8, 300, 8);
        let mut rng = 0x1234_5678u32;
        assert!(random_tick(&mut world, (8, 300, 8), &mut rng).is_empty());
        assert_eq!(world.get_state_world(8, 300, 8), full);

        // Retrait des feuilles : la propagule suspendue ne survit pas.
        world.set_block_world(8, 301, 8, BLOCK_AIR);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
    }

    /// `canSurvive`, placement (`age=4`, `waterlogged`) et retrait par le hook
    /// de voisinage d'une propagule non suspendue.
    #[test]
    fn mangrove_survie_support_placement_et_retrait() {
        data();
        use crate::world::chunk::{BLOCK_GRASS_BLOCK, BLOCK_STONE};
        let id = sapling_id("mangrove_propagule");
        let non_hanging = state_with(
            id,
            &[
                ("age", "4"),
                ("hanging", "false"),
                ("stage", "0"),
                ("waterlogged", "false"),
            ],
        )
        .unwrap();
        let hanging = state_with(
            id,
            &[
                ("age", "0"),
                ("hanging", "true"),
                ("stage", "0"),
                ("waterlogged", "false"),
            ],
        )
        .unwrap();

        let mut world = empty_world_3x3(10);
        for (name, expected) in [
            ("grass_block", true),
            ("dirt", true),
            ("mud", true),
            ("clay", true),
            ("farmland", true),
            ("stone", false),
            ("air", false),
        ] {
            let below = if name == "air" {
                BLOCK_AIR
            } else {
                sapling_id(name)
            };
            world.set_block_world(8, 299, 8, below);
            assert_eq!(
                mangrove_can_survive(&world, (8, 300, 8), non_hanging),
                expected,
                "sol {name}"
            );
        }
        // Suspendue : uniquement sous des feuilles de mangrove.
        world.set_block_world(8, 301, 8, sapling_id("mangrove_leaves"));
        assert!(mangrove_can_survive(&world, (8, 300, 8), hanging));
        world.set_block_world(8, 301, 8, sapling_id("oak_leaves"));
        assert!(!mangrove_can_survive(&world, (8, 300, 8), hanging));

        // Placement : âge 4, non suspendue, waterlogged selon la case.
        let mut world = empty_world_3x3(11);
        let state = mangrove_state_for_placement(&world, (8, 300, 8));
        assert_eq!(property(state, "age"), Some("4"));
        assert_eq!(property(state, "hanging"), Some("false"));
        assert_eq!(property(state, "stage"), Some("0"));
        assert_eq!(property(state, "waterlogged"), Some("false"));
        world.set_state_world(
            8,
            300,
            8,
            crate::world::fluid::fluid_source_state(crate::world::fluid::FluidKind::Water),
        );
        let wet = mangrove_state_for_placement(&world, (8, 300, 8));
        assert_eq!(property(wet, "waterlogged"), Some("true"));
        assert_eq!(property(wet, "age"), Some("4"));

        // Hook de voisinage : retirer le sol retire la propagule posée.
        let mut world = empty_world_3x3(12);
        world.set_block_world(8, 299, 8, BLOCK_GRASS_BLOCK);
        world.set_state_world(8, 300, 8, non_hanging);
        assert_eq!(
            block_of_state(world.get_state_world(8, 300, 8)),
            sapling_id("mangrove_propagule")
        );
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
    }

    /// `AbstractTreeGrower.hasFlowers` : boîte `x±2`, `y-1..=y+1`, `z±2`
    /// (`BlockTags.FLOWERS` 1.20.1), fleurs hautes, feuilles de cerisier,
    /// azalée fleurie et propagule comprises ; un bloc hors boîte ou une
    /// plante non fleurie (herbe, spore_blossom absent du tag 1.20.1) non.
    #[test]
    fn has_flowers_scan_box_and_flower_tag() {
        data();
        let pos = (8, 300, 8);
        for (name, expected) in [
            ("dandelion", true),
            ("sunflower", true),
            ("lilac", true),
            ("pitcher_plant", true),
            ("cherry_leaves", true),
            ("flowering_azalea", true),
            ("flowering_azalea_leaves", true),
            ("mangrove_propagule", true),
            ("pink_petals", true),
            ("torchflower", true),
            ("grass", false),
            ("spore_blossom", false),
            ("oak_leaves", false),
            ("stone", false),
        ] {
            let mut world = empty_world_3x3(20);
            world.set_block_world(8, 299, 8, sapling_id("grass_block"));
            world.set_block_world(8, 300, 8, sapling_id(name));
            assert_eq!(
                has_flowers(&world, pos),
                expected,
                "{name} (état {:?})",
                crate::minecraft_data::block_name(block_of_state(
                    world.get_state_world(8, 300, 8)
                ))
            );
        }
        // Bornes incluses : (-2, -1, -2) et (+2, +1, +2) ; dehors refusé.
        let mut world = empty_world_3x3(21);
        world.set_block_world(6, 299, 6, sapling_id("poppy"));
        assert!(has_flowers(&world, pos), "coin inférieur inclus");
        let mut world = empty_world_3x3(22);
        world.set_block_world(10, 301, 10, sapling_id("dandelion"));
        assert!(has_flowers(&world, pos), "coin supérieur inclus");
        let mut world = empty_world_3x3(23);
        world.set_block_world(5, 300, 8, sapling_id("poppy"));
        assert!(!has_flowers(&world, pos), "x-3 hors boîte");
        let mut world = empty_world_3x3(24);
        world.set_block_world(8, 302, 8, sapling_id("poppy"));
        assert!(!has_flowers(&world, pos), "y+2 hors boîte");
        // `is_flower_block` : `pink_petals` / `mangrove_propagule` uniques
        // blocs sans collision fleuris (vérification directe du tag).
        assert!(is_flower_block(sapling_id("pink_petals")));
        assert!(!is_flower_block(sapling_id("grass")));
    }

    /// Sélection `hasFlowers` des variantes `_bees_005` (Vanilla `TreeGrowers`).
    #[test]
    fn flower_variants_follow_tree_growers() {
        assert_eq!(oak_feature(false, false), "minecraft:oak");
        assert_eq!(oak_feature(false, true), "minecraft:oak_bees_005");
        assert_eq!(oak_feature(true, false), "minecraft:fancy_oak");
        assert_eq!(oak_feature(true, true), "minecraft:fancy_oak_bees_005");
        assert_eq!(birch_feature(false), "minecraft:birch");
        assert_eq!(birch_feature(true), "minecraft:birch_bees_005");
        assert_eq!(cherry_feature(false), "minecraft:cherry");
        assert_eq!(cherry_feature(true), "minecraft:cherry_bees_005");

        // Résolution des features : les variantes chargées sont utilisées
        // telles quelles ; `birch_bees_005` (absente du registre) est dérivée
        // de `birch` avec le décorateur `Beehive { probability: 0.05 }`.
        data();
        let generator = crate::world::gen::world_gen_rc(42).expect("générateur worldgen");
        for name in [
            "minecraft:oak_bees_005",
            "minecraft:fancy_oak_bees_005",
            "minecraft:cherry_bees_005",
        ] {
            assert!(
                generator.features.configured_all.contains_key(name),
                "{name} chargée par le registre"
            );
            assert!(resolve_tree_feature(&generator.features, name).is_some());
        }
        let birch_bee = resolve_tree_feature(&generator.features, "minecraft:birch_bees_005")
            .expect("birch_bees_005 dérivée");
        match &*birch_bee {
            ConfiguredFeature::Tree(config) => {
                assert_eq!(config.decorators.len(), 1);
                match &config.decorators[0] {
                    TreeDecorator::Beehive { probability } => {
                        assert!((probability - 0.05).abs() < 1e-6);
                    }
                    other => panic!("décorateur attendu Beehive, obtenu {other:?}"),
                }
            }
            other => panic!("arbre attendu, obtenu {other:?}"),
        }
    }

    /// Croissance avec fleurs : l'arbre posé provient de la variante
    /// `_bees_005` (clone exact de `oak` + `Beehive`), et non du chêne simple.
    #[test]
    fn pousse_avec_fleurs_utilise_la_feature_abeille() {
        data();
        crate::world::block::environment::set_daytime(true);
        let generator = crate::world::gen::world_gen_rc(42).expect("générateur worldgen");
        let plain = resolve_tree_feature(&generator.features, "minecraft:oak").unwrap();
        let bees = resolve_tree_feature(&generator.features, "minecraft:oak_bees_005").unwrap();
        match (&*plain, &*bees) {
            (ConfiguredFeature::Tree(a), ConfiguredFeature::Tree(b)) => {
                assert!(!a.decorators.iter().any(|d| matches!(d, TreeDecorator::Beehive { .. })));
                assert!(b.decorators.iter().any(|d| matches!(
                    d,
                    TreeDecorator::Beehive { probability } if (*probability - 0.05).abs() < 1e-6
                )));
            }
            _ => panic!("features arbre attendues"),
        }
        // Une fleur dans le rayon déclenche `has_flowers` pendant `grow`.
        let mut world = empty_world_3x3(30);
        let pos = (8, 300, 8);
        let sapling = state_with(sapling_id("oak_sapling"), &[("stage", "1")]).unwrap();
        world.set_block_world(8, 299, 8, crate::world::chunk::BLOCK_DIRT);
        world.set_state_world(8, 300, 8, sapling);
        world.set_block_world(9, 300, 9, sapling_id("dandelion"));
        assert!(has_flowers(&world, pos));
        let mut rng = 0x1357_2468u32;
        grow(&mut world, pos, sapling_id("oak_sapling"), &mut rng, &mut Vec::new());
        assert_eq!(
            world.get_block_world(8, 300, 8),
            BLOCK_OAK_LOG,
            "l'arbre à abeilles est posé (même tronc que `oak`)"
        );
        assert!(count_block(&world, "oak_leaves") > 0);
    }
    /// Pousses classiques : `SaplingBlock`/`BushBlock.canSurvive` sur
    /// `#minecraft:dirt` ou `farmland` ; retrait par le hook de voisinage.
    #[test]
    fn pousse_classique_survie_support_et_retrait() {
        data();
        let oak = state_with(sapling_id("oak_sapling"), &[("stage", "0")]).unwrap();
        let mut world = empty_world_3x3(14);
        // `empty_world_3x3` pose de la terre en y=299 : survie.
        world.set_state_world(8, 300, 8, oak);
        assert_eq!(world.get_block_world(8, 300, 8), sapling_id("oak_sapling"));
        assert!(sapling_can_survive(&world, (8, 300, 8), oak));
        // Support farmland : survie.
        world.set_block_world(
            8,
            299,
            8,
            crate::minecraft_data::id_by_name("farmland").unwrap(),
        );
        assert!(sapling_can_survive(&world, (8, 300, 8), oak));
        // Support pierre : retirée par le hook de voisinage, pousse en file.
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert!(
            world
                .take_piston_drops()
                .iter()
                .any(|&(p, s)| p == (8, 300, 8) && s == oak),
            "pousse retirée : butin en file"
        );
    }

}
