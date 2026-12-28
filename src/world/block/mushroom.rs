// world/block/mushroom.rs — Petits champignons (`MushroomBlock`, 1.20.1).
//
// Port fidèle de `net.minecraft.world.level.block.MushroomBlock` :
//   · `randomTick` : tirage `nextInt(25) == 0` ; comptage des blocs du même
//     type dans `pos(-4,-1,-4)..=pos(4,1,4)` (la position incluse), abandon
//     dès que 5 occurrences ont été vues ; puis 4 essais de marche aléatoire
//     d'écart `(nextInt(3)-1, nextInt(2)-nextInt(2), nextInt(3)-1)` depuis la
//     position courante (qui avance à chaque case valide) ; la dernière case
//     vide et `canSurvive` reçoit le champignon via `setBlock(..., 2)` ;
//   · `canSurvive` : dessous dans `#minecraft:mushroom_grow_block` (mycélium,
//     podzol, nylium…) ou (`getRawBrightness(pos, 0) < 13` et dessous
//     `isSolidRender`) ;
//   · `BushBlock.updateShape` : retrait si `canSurvive` devient faux (branché
//     sur `World::on_neighbor_changed` via `block_neighbor_update`).
//
// `performBonemeal`/`growMushroom` (pousse géante) sont déjà portés par le
// module distributeur/os en poudre (`dispenser::bone_meal_use_on`) à partir
// des mêmes features `huge_brown_mushroom`/`huge_red_mushroom`.
//
// Écarts documentés :
//   · PRNG xorshift du moteur (`entity::rand_int`) au lieu de `RandomSource`
//     Java (même ordre de tirages et mêmes plages) ;
//   · `setBlock(..., 2)` n'envoie que la mise à jour clients : écriture
//     `set_state_world_no_update` + chunk sale, sans notification de voisinage.

use crate::entity::rand_int;
use crate::world::block::{
    block_of_state, is_air_state, is_installed,
};
use crate::world::tick::{chunk_key_of, Pos};
use crate::world::world::{ChunkKey, World};

/// Bloc `brown_mushroom` / `red_mushroom` (`MushroomBlock`).
pub fn is_mushroom_block(block: u16) -> bool {
    if !is_installed() {
        return false;
    }
    matches!(
        crate::minecraft_data::block_name(block),
        "brown_mushroom" | "red_mushroom"
    )
}

/// Pré-filtre de palette (`LevelChunkSection.maybeHas`) pour les random ticks.
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        ["brown_mushroom", "red_mushroom"]
            .iter()
            .filter_map(|name| crate::minecraft_data::id_by_name(name))
            .collect()
    })
}

/// `MushroomBlock.canSurvive(state, world, pos)`.
pub fn can_survive(world: &World, pos: Pos, state: u16) -> bool {
    let below_pos = (pos.0, pos.1 - 1, pos.2);
    let below = world.get_state_world(below_pos.0, below_pos.1, below_pos.2);
    let below_block = block_of_state(below);
    if crate::world::gen::tags::is_in_tag("minecraft:mushroom_grow_block", below_block) {
        return true;
    }
    let raw = crate::world::block::environment::raw_brightness_at(world, pos);
    raw < 13
        && crate::world::gen::shape_update::is_solid_render_state(below)
}

/// `BlockPos.offset(nextInt(3) - 1, nextInt(2) - nextInt(2), nextInt(3) - 1)`.
fn random_step(rng: &mut u32) -> (i32, i32, i32) {
    let dx = rand_int(rng, 3) as i32 - 1;
    let dy = rand_int(rng, 2) as i32 - rand_int(rng, 2) as i32;
    let dz = rand_int(rng, 3) as i32 - 1;
    (dx, dy, dz)
}

fn offset(pos: Pos, d: (i32, i32, i32)) -> Pos {
    (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2)
}

fn is_empty_block(world: &World, pos: Pos) -> bool {
    is_air_state(world.get_state_world(pos.0, pos.1, pos.2))
}

/// `MushroomBlock.randomTick` (retourne les chunks modifiés).
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_mushroom_block(block) {
        return dirty;
    }
    if rand_int(rng, 25) != 0 {
        return dirty;
    }
    // `BlockPos.betweenClosed(pos.offset(-4, -1, -4), pos.offset(4, 1, 4))`
    // (ordre Java : x, y, z croissants).
    let mut remaining = 5i32;
    for dy in -1..=1 {
        for dz in -4..=4 {
            for dx in -4..=4 {
                let state = world.get_state_world(pos.0 + dx, pos.1 + dy, pos.2 + dz);
                if block_of_state(state) == block {
                    remaining -= 1;
                    if remaining <= 0 {
                        return dirty;
                    }
                }
            }
        }
    }

    let mut current = pos;
    let mut target = offset(current, random_step(rng));
    for _ in 0..4 {
        if is_empty_block(world, target) && can_survive(world, target, state) {
            current = target;
        }
        target = offset(current, random_step(rng));
    }
    if is_empty_block(world, target) && can_survive(world, target, state) {
        // `setBlock(pos, state, 2)` : mise à jour clients seule.
        if world.set_state_world_no_update(target.0, target.1, target.2, state) {
            let key = chunk_key_of(target);
            if !dirty.contains(&key) {
                dirty.push(key);
            }
        }
    }
    dirty
}

/// `BushBlock.updateShape` : le champignon disparaît si son support n'est
/// plus valide (`canSurvive` faux).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_mushroom_block(block_of_state(state)) {
        return dirty;
    }
    if !can_survive(world, pos, state) {
        super::edit_world(world, pos, crate::world::chunk::BLOCK_AIR, &mut dirty);
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::default_state;
    use crate::world::block::environment::set_daytime;
    use crate::world::chunk::{Chunk, BLOCK_AIR, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn empty_world() -> World {
        let mut world = World::with_seed(1);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    /// Pose un bloc dans le chunk vide (0, 0).
    fn floor_at(world: &mut World, x: i32, y: i32, z: i32, block: u16) {
        world.set_state_world_no_update(x, y, z, default_state(block));
    }

    #[test]
    fn can_survive_exige_mycelium_ou_sol_sombre() {
        data();
        let mut world = empty_world();
        let shroom = id("brown_mushroom");
        let state = default_state(shroom);
        let pos = (8, 65, 8);
        floor_at(&mut world, 8, 64, 8, id("mycelium"));
        assert!(can_survive(&world, pos, state), "mycélium: tag grow block");
        floor_at(&mut world, 8, 64, 8, BLOCK_STONE);
        floor_at(&mut world, 8, 65, 8, BLOCK_AIR);
        set_daytime(true);
        // Ciel ouvert au-dessus d'un sol de pierre : lumière ≥ 13 → refus.
        assert!(!can_survive(&world, pos, state));
        // Support d'air : jamais valide.
        world.set_state_world_no_update(8, 64, 8, BLOCK_AIR);
        assert!(!can_survive(&world, pos, state));
    }

    #[test]
    fn random_tick_etend_le_champignon_sur_mycelium() {
        data();
        let mut world = empty_world();
        let shroom = id("brown_mushroom");
        let state = default_state(shroom);
        for x in 4..=12 {
            for z in 4..=12 {
                floor_at(&mut world, x, 64, z, id("mycelium"));
            }
        }
        floor_at(&mut world, 8, 65, 8, shroom);
        assert_eq!(world.get_state_world(8, 65, 8), state);
        let mut rng = 0x1234_5678u32;
        let mut spread = false;
        for _ in 0..400 {
            let dirty = random_tick(&mut world, (8, 65, 8), &mut rng);
            if !dirty.is_empty() {
                spread = true;
                break;
            }
        }
        assert!(spread, "au moins une propagation en 400 tirages");
        let count = (4..=12)
            .flat_map(|x| (4..=12).map(move |z| (x, 65, z)))
            .filter(|&(x, y, z)| {
                block_of_state(world.get_state_world(x, y, z)) == shroom
            })
            .count();
        assert!(count >= 2, "un nouveau champignon créé (total {count})");
        let _ = state;
    }

    #[test]
    fn random_tick_plafonne_a_cinq_champignons() {
        data();
        let mut world = empty_world();
        let shroom = id("brown_mushroom");
        for x in 4..=12 {
            for z in 4..=12 {
                floor_at(&mut world, x, 64, z, id("mycelium"));
            }
        }
        // 5 champignons déjà présents dans la boule de rayon 4.
        for (x, z) in [(8, 8), (9, 8), (10, 8), (11, 8), (12, 8)] {
            floor_at(&mut world, x, 65, z, shroom);
        }
        let mut rng = 1u32;
        for _ in 0..300 {
            let dirty = random_tick(&mut world, (8, 65, 8), &mut rng);
            assert!(dirty.is_empty(), "plafond de 5 atteint : aucune extension");
        }
        let count = (4..=12)
            .flat_map(|x| (4..=12).map(move |z| (x, 65, z)))
            .filter(|&(x, y, z)| {
                block_of_state(world.get_state_world(x, y, z)) == shroom
            })
            .count();
        assert_eq!(count, 5);
    }

    #[test]
    fn neighbor_update_retire_le_champignon_sans_support() {
        data();
        let mut world = empty_world();
        let shroom = id("brown_mushroom");
        floor_at(&mut world, 8, 64, 8, BLOCK_STONE);
        world.set_state_world_no_update(8, 65, 8, default_state(shroom));
        world.set_state_world_no_update(8, 64, 8, BLOCK_AIR);
        let dirty = neighbor_update(&mut world, (8, 65, 8));
        assert!(!dirty.is_empty());
        assert_eq!(world.get_state_world(8, 65, 8), BLOCK_AIR);
    }

    #[test]
    fn dispatch_et_candidats() {
        data();
        use crate::world::block::{random_tick_dispatch, RandomTickKind};
        for name in ["brown_mushroom", "red_mushroom"] {
            let block = id(name);
            assert!(is_mushroom_block(block));
            assert!(candidate_blocks().contains(&block));
            assert_eq!(
                random_tick_dispatch(default_state(block)),
                RandomTickKind::World
            );
        }
    }
}
