// world/block/sniffer_egg.rs — Œuf de Sniffer (`SnifferEggBlock`, Minecraft
// 1.20.1).
//
// Portage fidèle de `net.minecraft.world.level.block.SnifferEggBlock` :
//   · propriété `hatch` (0..=2), état par défaut `hatch=0` ;
//   · `onPlace` : `hatchBoost` si le bloc du dessous est dans
//     `#minecraft:sniffer_egg_hatch_boost` (`moss_block`) ; événement 3009
//     (`World::pending_egg_crack_events`, particules `EGG_CRACK` sur les six
//     faces, drainées par `app/frame.rs`) si boost ; programme un tick planifié à
//     `(boost ? 12000 : 24000) / 3 + rand(300)` (`4000`/`8000` + 0..299) ;
//   · `tick` : `hatch < 2` → son `block.sniffer_egg.crack` (0,7 / pitch
//     `0,9 + rand·0,2`) et `hatch + 1` ; sinon son `block.sniffer_egg.hatch`,
//     retrait du bloc et apparition d'un bébé Sniffer au centre du bloc
//     (`setBaby(true)` → âge `-48000`, lacet `wrapDegrees(rand·360)`) ;
//   · forme `SHAPE` = `Block.box(1, 0, 2, 15, 16, 14)`.
//
// Le bébé Sniffer est mis en file dans `World::pending_egg_spawns` et créé par
// `App::spawn_pending_egg_spawns` (`app/gameplay.rs`).
//
// Écarts documentés :
//   · `GameEvent.BLOCK_PLACE` est émis par `App::place_block` pour toute pose
//     joueur (pas de double émission ici) ;
//   · PRNG : `World::random_tick_rng` remplace `RandomSource` Java.

use crate::world::block::{block_of_state, default_state, is_installed, property, state_with_over};
use crate::world::chunk::BLOCK_AIR;
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, EggSpawn, World};

/// `SnifferEggBlock.MAX_HATCH_LEVEL`.
pub const MAX_HATCH_LEVEL: i32 = 2;
/// `REGULAR_HATCH_TIME_TICKS`.
pub const REGULAR_HATCH_TIME_TICKS: u32 = 24_000;
/// `BOOSTED_HATCH_TIME_TICKS`.
pub const BOOSTED_HATCH_TIME_TICKS: u32 = 12_000;
/// `RANDOM_HATCH_OFFSET_TICKS`.
pub const RANDOM_HATCH_OFFSET_TICKS: u32 = 300;

/// `SnifferEggBlock.SHAPE` : `Block.box(1, 0, 2, 15, 16, 14)` (min, max).
pub const SHAPE: ([f32; 3], [f32; 3]) = ([1.0 / 16.0, 0.0, 2.0 / 16.0], [15.0 / 16.0, 1.0, 14.0 / 16.0]);

/// Vrai si `block` est le bloc `sniffer_egg`.
pub fn is_sniffer_egg_block(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "sniffer_egg"
}

/// Vrai si l'état appartient au bloc `sniffer_egg`.
pub fn is_sniffer_egg_state(state: u16) -> bool {
    is_sniffer_egg_block(block_of_state(state))
}

fn hatch_of(state: u16) -> i32 {
    property(state, "hatch")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0)
        .clamp(0, MAX_HATCH_LEVEL)
}

/// Niveau d'éclosion (`hatch`, 0..=2).
pub fn hatch(state: u16) -> i32 {
    hatch_of(state)
}

/// `SnifferEggBlock.getShape` (`SHAPE` fixe, `hatch` n'influence pas la forme).
pub fn shape(_state: u16) -> ([f32; 3], [f32; 3]) {
    SHAPE
}

/// `SnifferEggBlock.hatchBoost` : le bloc sous `pos` est dans
/// `#minecraft:sniffer_egg_hatch_boost` (`moss_block`).
pub fn hatch_boost(world: &World, pos: Pos) -> bool {
    let below = world.get_block_world(pos.0, pos.1 - 1, pos.2);
    crate::world::gen::tags::is_in_tag("minecraft:sniffer_egg_hatch_boost", below)
}

/// `SnifferEggBlock.onPlace` : programme le tick d'éclosion (4000/8000 +
/// `nextInt(300)` ticks).
pub fn on_place(world: &mut World, pos: Pos, block: u16) {
    if !is_sniffer_egg_block(block) {
        return;
    }
    let boost = hatch_boost(world, pos);
    if boost {
        world.pending_egg_crack_events.push(pos);
    }
    let base = if boost {
        BOOSTED_HATCH_TIME_TICKS
    } else {
        REGULAR_HATCH_TIME_TICKS
    };
    let delay = base / 3 + crate::entity::rand_int(&mut world.random_tick_rng, RANDOM_HATCH_OFFSET_TICKS);
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    world.schedule_block_tick(pos, state, delay, TickPriority::Normal);
}

/// `SnifferEggBlock.tick` : fissure puis éclosion.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !world.chunks.contains_key(&(pos.0.div_euclid(16), pos.2.div_euclid(16))) {
        return dirty;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_sniffer_egg_state(state) {
        return dirty;
    }
    let pitch = 0.9 + crate::entity::rand01(&mut world.random_tick_rng) * 0.2;
    let h = hatch_of(state);
    if h < MAX_HATCH_LEVEL {
        world
            .pending_block_sounds
            .push((pos, "block.sniffer_egg.crack", 0.7, pitch));
        if let Some(next) =
            state_with_over(state, &[("hatch", &(h + 1).to_string())])
        {
            if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
                dirty.push(chunk_key_of(pos));
            }
        }
        return dirty;
    }
    world
        .pending_block_sounds
        .push((pos, "block.sniffer_egg.hatch", 0.7, pitch));
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(BLOCK_AIR)) {
        dirty.push(chunk_key_of(pos));
    }
    let yaw = (crate::entity::rand01(&mut world.random_tick_rng) * 360.0).rem_euclid(360.0);
    world.pending_egg_spawns.push(EggSpawn {
        kind: crate::entity::registry::MobKind::Sniffer,
        x: pos.0 as f64 + 0.5,
        y: pos.1 as f64,
        z: pos.2 as f64 + 0.5,
        yaw,
        age: -48000,
        home_pos: None,
    });
    dirty
}

impl World {
    /// Draine les événements `levelEvent(3009)` (`EGG_CRACK` sur les faces).
    pub fn take_egg_crack_events(&mut self) -> Vec<Pos> {
        std::mem::take(&mut self.pending_egg_crack_events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::world::World;

    fn init() {
        assert!(crate::minecraft_data::init());
    }

    fn world_with_chunk(seed: u32) -> World {
        let mut w = World::with_seed(seed);
        w.get_or_create_chunk(0, 0);
        w
    }

    fn egg_id() -> u16 {
        crate::minecraft_data::id_by_name("sniffer_egg").unwrap()
    }

    #[test]
    fn forme_et_proprietes() {
        init();
        let s = default_state(egg_id());
        assert_eq!(hatch(s), 0);
        assert_eq!(shape(s), SHAPE);
        let id = egg_id();
        let s2 = crate::world::block::state_with(id, &[("hatch", "2")]).unwrap();
        assert_eq!(hatch(s2), 2);
    }

    #[test]
    fn boost_par_mousse_et_planification() {
        init();
        let mut w = world_with_chunk(10);
        let pos = (4, 300, 4);
        let id = egg_id();
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(id));
        assert!(!hatch_boost(&w, pos));
        assert!(w.ticks.is_empty());
        on_place(&mut w, pos, id);
        assert_eq!(w.ticks.len(), 1);
        assert!(w.take_egg_crack_events().is_empty(), "sans boost : pas de 3009");
        // Boost : mousse dessous (nouveau monde pour un scheduler vide).
        let mut wb = world_with_chunk(10);
        let moss = crate::minecraft_data::id_by_name("moss_block").unwrap();
        wb.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(moss));
        wb.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(id));
        assert!(hatch_boost(&wb, pos));
        on_place(&mut wb, pos, id);
        assert_eq!(wb.ticks.len(), 1);
        assert_eq!(wb.take_egg_crack_events(), vec![pos], "boost : levelEvent 3009");
    }

    #[test]
    fn tick_crack_puis_eclosion_sniffer() {
        init();
        let mut w = world_with_chunk(11);
        let id = egg_id();
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(id));
        for expected in 1..=2 {
            let dirty = scheduled_tick(&mut w, pos);
            assert!(!dirty.is_empty());
            assert_eq!(hatch(w.get_state_world(pos.0, pos.1, pos.2)), expected);
            assert!(w
                .pending_block_sounds
                .iter()
                .any(|(p, n, v, pi)| *p == pos
                    && *n == "block.sniffer_egg.crack"
                    && *v == 0.7
                    && (0.9..=1.1).contains(pi)));
        }
        w.pending_block_sounds.clear();
        let dirty = scheduled_tick(&mut w, pos);
        assert!(!dirty.is_empty());
        assert_eq!(w.get_block_world(pos.0, pos.1, pos.2), BLOCK_AIR);
        assert!(w
            .pending_block_sounds
            .iter()
            .any(|(_, n, _, _)| *n == "block.sniffer_egg.hatch"));
        assert_eq!(w.pending_egg_spawns.len(), 1);
        let s = &w.pending_egg_spawns[0];
        assert_eq!(s.kind, crate::entity::registry::MobKind::Sniffer);
        assert_eq!(s.age, -48000);
        assert!((s.x - 8.5).abs() < 1e-6);
        assert!((s.z - 8.5).abs() < 1e-6);
        assert!((s.y - 300.0).abs() < 1e-6);
        assert!((0.0..360.0).contains(&s.yaw));
    }
}
