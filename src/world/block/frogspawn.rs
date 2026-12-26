// world/block/frogspawn.rs — Frai de grenouille (`FrogspawnBlock`, 1.20.1).
//
// Portage fidèle de `net.minecraft.world.level.block.FrogspawnBlock` :
//   · `canSurvive` / `mayPlaceOn` : eau dans le bloc du dessous et fluide
//     vide (pas d'eau) dans le bloc du frai ;
//   · `onPlace` : planifie `tick` dans `nextInt(3600, 12000)` ticks ;
//   · `tick` : si le support n'est plus valide, détruit le bloc ; sinon
//     détruit le bloc, joue `block.frogspawn.hatch` (volume 1,0, pitch 1,0)
//     via `World::pending_block_sounds` et fait apparaître `nextInt(2, 6)`
//     têtards (`Tadpole`) aux positions aléatoires `clamp(nextDouble(),
//     HITBOX_WIDTH/2, 1 - HITBOX_WIDTH/2)` autour du bloc, à `y - 0,5`,
//     avec un lacet `nextInt(1, 361)` et `PersistenceRequired` ;
//   · `updateShape` : le voisinage modifié fait disparaître le frai si
//     `canSurvive` devient faux (`block_neighbor_update`) ;
//   · `entityInside` d'un bloc tombant : détruit le frai
//     ([`entity_inside_falling_block`], appelé par
//     `app::gameplay::update_falling_blocks` pour chaque bloc tombant dont
//     l'AABB croise la cellule : air + son `block.frogspawn.break`, sans
//     têtards, comme `destroyBlock(pos, false)`).
//
// Les têtards sont mis en file dans `World::pending_tadpole_spawns` (le
// `World` ne possède pas les entités) et créés par `app::mobs::update_mobs`.
//
// Écarts documentés :
//   · PRNG : le générateur xorshift du moteur (`world.random_tick_rng` et
//     `entity::rand01`) remplace `RandomSource` Java (LCG 48 bits) ;
//   · `FrogspawnBlock.setHatchDelay` (test-only) n'est pas exposé : les
//     délais sont les constantes Vanilla 3600/12000.

use crate::world::block::{block_of_state, is_installed};
use crate::world::chunk::BLOCK_AIR;
use crate::world::fluid::{fluid_of_state, FluidKind};
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// `FrogspawnBlock.DEFAULT_MIN_HATCH_TICK_DELAY`.
pub const MIN_HATCH_TICK_DELAY: u32 = 3_600;
/// `FrogspawnBlock.DEFAULT_MAX_HATCH_TICK_DELAY`.
pub const MAX_HATCH_TICK_DELAY: u32 = 12_000;
/// `MIN_TADPOLES_SPAWN` / `MAX_TADPOLES_SPAWN` : `nextInt(2, 6)` → 2..=5.
pub const MIN_TADPOLES_SPAWN: u32 = 2;
pub const MAX_TADPOLES_SPAWN: u32 = 5;
/// `Tadpole.HITBOX_WIDTH / 2.0` : marge des offsets de position du frai.
pub const TADPOLE_SPAWN_MARGIN: f64 = crate::entity::mob::TADPOLE_HITBOX_WIDTH as f64 / 2.0;

/// Vrai si `block` est le bloc `frogspawn`.
pub fn is_frogspawn_block(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "frogspawn"
}

/// `FrogspawnBlock.mayPlaceOn` : eau sous `below` et fluide vide dans
/// `below` (appelé avec `pos` et vérifiant `pos.below()` eau + `pos` vide).
pub fn may_place_on(world: &World, pos: Pos) -> bool {
    let below = fluid_of_state(world.get_state_world(pos.0, pos.1 - 1, pos.2));
    let here = fluid_of_state(world.get_state_world(pos.0, pos.1, pos.2));
    below == Some(FluidKind::Water) && here.is_none()
}

/// `FrogspawnBlock.canSurvive` : `mayPlaceOn(level, pos.below())`.
pub fn can_survive(world: &World, pos: Pos) -> bool {
    may_place_on(world, pos)
}

/// `FrogspawnBlock.getFrogspawnHatchDelay` : `nextInt(3600, 12000)`.
pub fn hatch_delay(rng: &mut u32) -> u32 {
    MIN_HATCH_TICK_DELAY
        + crate::entity::rand_int(rng, MAX_HATCH_TICK_DELAY - MIN_HATCH_TICK_DELAY)
}

/// `FrogspawnBlock.onPlace` : planifie le tick d'éclosion. Appelé par
/// `App::place_block` et par la ponte de `Frog` (`LAY_SPAWN`).
pub fn on_place(world: &mut World, pos: Pos, block: u16) {
    if !is_frogspawn_block(block) {
        return;
    }
    let mut rng = world.random_tick_rng;
    let delay = hatch_delay(&mut rng);
    world.random_tick_rng = rng;
    world.schedule_block_tick(pos, block, delay, TickPriority::Normal);
}

/// `FrogspawnBlock.tick` (dispatché par `block::scheduled_tick`).
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !world
        .chunks
        .contains_key(&(pos.0.div_euclid(16), pos.2.div_euclid(16)))
    {
        return dirty;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_frogspawn_block(block) {
        return dirty;
    }
    if !can_survive(world, pos) {
        // `destroyBlock(pos, false)`.
        if world.set_state_world_no_update(
            pos.0,
            pos.1,
            pos.2,
            crate::world::block::default_state(BLOCK_AIR),
        ) {
            dirty.push(chunk_key_of(pos));
        }
        return dirty;
    }
    // `hatchFrogspawn` : destroyBlock(false), son, puis spawnTadpoles.
    if world.set_state_world_no_update(
        pos.0,
        pos.1,
        pos.2,
        crate::world::block::default_state(BLOCK_AIR),
    ) {
        dirty.push(chunk_key_of(pos));
    }
    world
        .pending_block_sounds
        .push((pos, "block.frogspawn.hatch", 1.0, 1.0));
    let mut rng = world.random_tick_rng;
    let count = MIN_TADPOLES_SPAWN
        + crate::entity::rand_int(&mut rng, MAX_TADPOLES_SPAWN - MIN_TADPOLES_SPAWN + 1);
    for _ in 0..count {
        let ox = crate::entity::rand01(&mut rng) as f64;
        let oz = crate::entity::rand01(&mut rng) as f64;
        let ox = ox.clamp(TADPOLE_SPAWN_MARGIN, 1.0 - TADPOLE_SPAWN_MARGIN);
        let oz = oz.clamp(TADPOLE_SPAWN_MARGIN, 1.0 - TADPOLE_SPAWN_MARGIN);
        let yaw = 1.0f32 + crate::entity::rand_int(&mut rng, 360) as f32;
        world.pending_tadpole_spawns.push((
            pos.0 as f64 + ox,
            pos.1 as f64 - 0.5,
            pos.2 as f64 + oz,
            yaw,
        ));
    }
    world.random_tick_rng = rng;
    dirty
}

/// `FrogspawnBlock.entityInside` : tout `FallingBlock` dont l'AABB croise la
/// cellule du frai le détruit (`destroyBlock(pos, false)` : air sans butin,
/// son `block.frogspawn.break`, pitch `0,8 + rand × 0,4`). Parcours des
/// cellules intersectées comme `Entity.checkInsideBlocks` (bornes rétrécies
/// de `1e-7`).
pub fn entity_inside_falling_block(
    world: &mut World,
    aabb: &crate::physics::Aabb,
) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let x0 = (aabb.min.x + 1.0e-7).floor() as i32;
    let y0 = (aabb.min.y + 1.0e-7).floor() as i32;
    let z0 = (aabb.min.z + 1.0e-7).floor() as i32;
    let x1 = (aabb.max.x - 1.0e-7).floor() as i32;
    let y1 = (aabb.max.y - 1.0e-7).floor() as i32;
    let z1 = (aabb.max.z - 1.0e-7).floor() as i32;
    let mut rng = world.random_tick_rng;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let state = world.get_state_world(x, y, z);
                if !is_frogspawn_block(block_of_state(state)) {
                    continue;
                }
                if world.set_state_world_no_update(
                    x,
                    y,
                    z,
                    crate::world::block::default_state(BLOCK_AIR),
                ) {
                    let key = chunk_key_of((x, y, z));
                    if !dirty.contains(&key) {
                        dirty.push(key);
                    }
                    let pitch = 0.8 + crate::entity::rand01(&mut rng) * 0.4;
                    world.pending_block_sounds.push((
                        (x, y, z),
                        "block.frogspawn.break",
                        1.0,
                        pitch,
                    ));
                }
            }
        }
    }
    world.random_tick_rng = rng;
    dirty
}

/// `FrogspawnBlock.updateShape` : sans support valide, le frai devient air.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_frogspawn_block(block_of_state(state)) {
        return dirty;
    }
    if can_survive(world, pos) {
        return dirty;
    }
    if world.set_state_world_no_update(
        pos.0,
        pos.1,
        pos.2,
        crate::world::block::default_state(BLOCK_AIR),
    ) {
        dirty.push(chunk_key_of(pos));
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with_over};
    use crate::world::chunk::Chunk;
    use crate::world::world::World;
    use std::sync::{Arc, Mutex};

    fn init() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
    }

    fn frogspawn_id() -> u16 {
        crate::minecraft_data::id_by_name("frogspawn").expect("frogspawn")
    }

    fn water_state() -> u16 {
        let water = crate::minecraft_data::id_by_name("water").expect("water");
        default_state(water)
    }

    fn world_with_chunk(seed: u32) -> World {
        let mut w = World::with_seed(seed);
        w.chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        w
    }

    #[test]
    fn can_survive_eau_dessous_et_case_vide() {
        init();
        let mut w = world_with_chunk(7);
        w.set_state_world_no_update(8, 299, 8, water_state());
        w.set_state_world_no_update(8, 300, 8, default_state(frogspawn_id()));
        assert!(can_survive(&w, (8, 300, 8)));
        // Eau à la place du frai → plus valide.
        w.set_state_world_no_update(8, 300, 8, water_state());
        assert!(!can_survive(&w, (8, 300, 8)));
        // Sans eau dessous → plus valide.
        w.set_state_world_no_update(8, 300, 8, default_state(frogspawn_id()));
        w.set_state_world_no_update(8, 299, 8, default_state(BLOCK_AIR));
        assert!(!can_survive(&w, (8, 300, 8)));
    }

    #[test]
    fn hatch_delay_dans_les_bornes_vanilla() {
        init();
        let mut rng = 0x1234_5678u32;
        for _ in 0..64 {
            let d = hatch_delay(&mut rng);
            assert!(
                (MIN_HATCH_TICK_DELAY..MAX_HATCH_TICK_DELAY).contains(&d),
                "délai {d} hors [3600, 12000)"
            );
        }
    }

    #[test]
    fn on_place_planifie_un_tick() {
        init();
        let mut w = world_with_chunk(9);
        let id = frogspawn_id();
        assert!(w.ticks.is_empty());
        on_place(&mut w, (8, 300, 8), id);
        assert_eq!(w.ticks.len(), 1);
        // Non échu au tick courant : aucun tick planifié servi immédiatement.
        let _ = w.tick();
        assert!(w.last_served_ticks.is_empty());
    }

    #[test]
    fn scheduled_tick_eclot_2_a_5_tetards_et_son() {
        init();
        let mut w = world_with_chunk(11);
        w.set_state_world_no_update(8, 299, 8, water_state());
        let id = frogspawn_id();
        w.set_state_world_no_update(8, 300, 8, default_state(id));
        let dirty = scheduled_tick(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert_eq!(w.get_block_world(8, 300, 8), BLOCK_AIR);
        assert!(w
            .pending_block_sounds
            .iter()
            .any(|(p, n, v, pi)| *p == (8, 300, 8)
                && *n == "block.frogspawn.hatch"
                && *v == 1.0
                && *pi == 1.0));
        let n = w.pending_tadpole_spawns.len() as u32;
        assert!(
            (MIN_TADPOLES_SPAWN..=MAX_TADPOLES_SPAWN).contains(&n),
            "têtards = {n}"
        );
        for &(x, y, z, yaw) in &w.pending_tadpole_spawns {
            assert!((8.2 - 1e-4..=8.8 + 1e-4).contains(&x));
            assert!((8.2 - 1e-4..=8.8 + 1e-4).contains(&z));
            assert!((299.5 - 1e-4..=299.5 + 1e-4).contains(&y));
            assert!((1.0..=360.0).contains(&yaw));
        }
    }

    #[test]
    fn scheduled_tick_detruit_sans_support_et_sans_son() {
        init();
        let mut w = world_with_chunk(12);
        let id = frogspawn_id();
        w.set_state_world_no_update(8, 300, 8, default_state(id));
        assert_eq!(w.get_block_world(8, 300, 8), id);
        let dirty = scheduled_tick(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert_eq!(w.get_block_world(8, 300, 8), BLOCK_AIR);
        assert!(w.pending_block_sounds.is_empty());
        assert!(w.pending_tadpole_spawns.is_empty());
    }

    #[test]
    fn neighbor_update_retire_le_frai_sans_support() {
        init();
        let mut w = world_with_chunk(13);
        let id = frogspawn_id();
        w.set_state_world_no_update(8, 300, 8, default_state(id));
        let dirty = neighbor_update(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert_eq!(w.get_block_world(8, 300, 8), BLOCK_AIR);
        // Support valide : le frai reste en place.
        w.set_state_world_no_update(8, 299, 8, water_state());
        w.set_state_world_no_update(8, 300, 8, default_state(id));
        assert!(neighbor_update(&mut w, (8, 300, 8)).is_empty());
        assert_eq!(w.get_block_world(8, 300, 8), id);
        let _ = state_with_over;
    }

    /// `FrogspawnBlock.entityInside` : un bloc tombant (`FALLING_BLOCK`) dont
    /// l'AABB croise la cellule du frai le détruit (`destroyBlock(pos,false)`
    /// → air + son `block.frogspawn.break`, sans têtards).
    #[test]
    fn bloc_tombant_detruit_le_frai_dans_son_aabb() {
        init();
        let mut w = world_with_chunk(14);
        w.set_state_world_no_update(8, 299, 8, water_state());
        let id = frogspawn_id();
        w.set_state_world_no_update(8, 300, 8, default_state(id));
        // Loin du frai : rien.
        let away = crate::physics::Aabb::new(cgmath::Point3::new(2.5, 301.0, 2.5), 0.98, 0.98);
        assert!(entity_inside_falling_block(&mut w, &away).is_empty());
        assert_eq!(w.get_block_world(8, 300, 8), id);
        // AABB du bloc tombant (0,98) traversant la cellule du frai.
        let aabb =
            crate::physics::Aabb::new(cgmath::Point3::new(8.5, 300.1, 8.5), 0.98, 0.98);
        let dirty = entity_inside_falling_block(&mut w, &aabb);
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(w.get_block_world(8, 300, 8), BLOCK_AIR);
        assert!(w.pending_block_sounds.iter().any(|(p, n, v, pi)| {
            *p == (8, 300, 8)
                && *n == "block.frogspawn.break"
                && (*v - 1.0).abs() < 1e-6
                && (0.8..0.8 + 0.4 + 1e-5).contains(pi)
        }));
        assert!(w.pending_tadpole_spawns.is_empty(), "pas d'éclosion");
    }
}
