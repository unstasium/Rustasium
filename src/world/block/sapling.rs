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
//   - `oak_sapling` → `oak`, 10 % `fancy_oak` (`OakTreeGrower`) ;
//   - `birch_sapling` → `birch` ; `acacia_sapling` → `acacia` ;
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
//   - pas de variantes `_bees_*` (`hasFlowers`/abeilles non modélisés) ;
//   - les pousses classiques n'ont pas de `canSurvive`/`updateShape` branché
//     ici (seule la propagule de palétuvier l'est, conformément au lot) ;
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
use std::sync::{Arc, Mutex};

use crate::entity::{rand01, rand_int};
use crate::world::block::{
    block_of_state, edit_world, property, state_with_over,
};
use crate::world::chunk::{Chunk, BLOCK_AIR};
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::gen::carver::CarvingMask;
use crate::world::gen::feature::{self, Pos as GenPos, WorldGenRegion};
use crate::world::gen::rng::Rng;
use crate::world::tick::Pos;
use crate::world::world::{ChunkKey, World};

use super::environment::light_at;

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
    // `getMaxLocalRawBrightness(above) >= 9 && random.nextInt(7) == 0` : la
    // lumière est approchée à la position de la pousse (un bloc plein
    // au-dessus occulte le ciel → 0, comme Vanilla).
    if light_at(world, pos) < 9 || rand_int(rng, 7) != 0 {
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

/// `AbstractTreeGrower.growTree` (dispatch par pousse).
fn grow(world: &mut World, pos: Pos, sapling: u16, rng: &mut u32, dirty: &mut Vec<ChunkKey>) {
    let name = crate::minecraft_data::block_name(sapling);
    let seed = world.generator.seed() as i64;
    match name {
        "oak_sapling" => {
            // `OakTreeGrower` : 1/10 fancy oak (sans les variantes à abeilles).
            let feature = if rand_int(rng, 10) == 0 {
                "minecraft:fancy_oak"
            } else {
                "minecraft:oak"
            };
            place_single(world, pos, &[feature], seed, dirty);
        }
        "birch_sapling" => place_single(world, pos, &["minecraft:birch"], seed, dirty),
        "acacia_sapling" => place_single(world, pos, &["minecraft:acacia"], seed, dirty),
        "cherry_sapling" => place_single(
            world,
            pos,
            // `CherryTreeGrower` : `cherry`, avec repli sur la variante
            // `cherry_bees_005` (seule chargée par les biomes embarqués).
            &["minecraft:cherry", "minecraft:cherry_bees_005"],
            seed,
            dirty,
        ),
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
    let feature = names
        .iter()
        .find_map(|name| generator.features.configured_all.get(*name).cloned())?;
    let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
    let mask = CarvingMask::new(generator.settings.min_y, generator.settings.height);
    let vanilla = GenPos::new(origin.0, origin.1 + generator.settings.min_y, origin.2);
    let mut region = WorldGenRegion::new(guards, keys, center, &generator, &mask);
    let mut rng = Rng::legacy_positional_at(seed, origin.0, vanilla.y, origin.2);
    let placed = feature::place_feature(&feature, &mut region, &mut rng, vanilla);
    let written = region.written_chunks();
    drop(region);
    if placed {
        Some(written)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with};
    use crate::world::chunk::{BLOCK_OAK_LOG, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn sapling_id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("{name}"))
    }

    /// Monde à région 3×3 de chunks vides (la pose d'arbre exige les 9 chunks).
    fn empty_world_3x3(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        for dz in -1..=1 {
            for dx in -1..=1 {
                world
                    .chunks
                    .insert((dx, dz), Arc::new(Mutex::new(Chunk::new(dx, dz))));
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
}
