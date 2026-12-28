// world/block/turtle_egg.rs — Œuf de tortue (`TurtleEggBlock`, Minecraft
// 1.20.1).
//
// Portage fidèle de `net.minecraft.world.level.block.TurtleEggBlock` :
//   · propriétés `eggs` (1..=4) et `hatch` (0..=2), état par défaut
//     `eggs=1, hatch=0` ;
//   · `onSand` / `isSand` : le bloc du dessous est dans `#minecraft:sand`
//     (sable, sable rouge, sable suspect) ;
//   · `randomTick` : si `shouldUpdateHatchLevel` (heure du jour `getTimeOfDay`
//     strictement dans `(0,65 ; 0,69)` **ou** `nextInt(500) == 0`) et sable
//     dessous : `hatch < 2` → son `entity.turtle.egg_crack`, `hatch + 1` ;
//     sinon son `entity.turtle.egg_hatch`, retrait du bloc et apparition de
//     `eggs` bébés tortues (`age = -24000`, `HomePos = pos`, positions
//     `x + 0,3 + j·0,2`, `y`, `z + 0,3`) ; le son a le pitch
//     `0,9 + nextFloat()·0,2` ;
//   · `onPlace` : sur sable, `levelEvent(2005)` (15 particules `HAPPY_VILLAGER`
//     de `BoneMealItem.addGrowthParticles`, file `dispenser` drainée par
//     `app/frame.rs`) ;
//   · `playerDestroy` : `decreaseEggs` (son `entity.turtle.egg_break`, retrait
//     si `eggs <= 1`, sinon `eggs - 1`) puis `levelEvent(2001)` (particules de
//     destruction + son `SoundType` du bloc) ;
//   · `stepOn` : écrasement avec tirage `1/100` (sauf `isSteppingCarefully`,
//     c'est-à-dire accroupi) ; `fallOn` : tirage `1/3` sauf zombie ;
//     `canDestroyEgg` refuse tortue/chauve-souris et exige joueur ou
//     `mobGriefing` pour les autres vivants ;
//   · `canBeReplaced` / `getStateForPlacement` : poser un œuf sur un œuf de
//     tortue sans accroupissement et tant que `eggs < 4` empile (`eggs + 1`) ;
//   · formes `ONE_EGG_AABB` / `MULTIPLE_EGGS_AABB` exposées.
//
// Les bébés tortues éclos sont mis en file dans `World::pending_egg_spawns`
// (le `World` ne possède pas les entités) et créés par
// `App::spawn_pending_egg_spawns` (`app/gameplay.rs`).
//
// L'éclosion émet `levelEvent(2001)` une fois par œuf (boucle Vanilla), avant
// chaque création de tortue ; le décrément et le retrait de `decreaseEggs`
// l'émettent aussi avec l'ancien état.
//
// Écarts documentés :
//   · `Block.pushEntitiesUp` associé au `destroyBlock` n'a pas d'équivalent
//     (aucune entité n'est poussée) ;
//   · PRNG : `World::random_tick_rng` (xorshift) remplace `RandomSource` Java.

use crate::world::block::{
    block_of_state, default_state, is_installed, property, state_with, state_with_over,
};
use crate::world::chunk::BLOCK_AIR;
use crate::world::tick::{chunk_key_of, Pos};
use crate::world::world::{ChunkKey, EggSpawn, World};

/// Niveau maximal de `hatch` (`TurtleEggBlock.MAX_HATCH_LEVEL`).
pub const MAX_HATCH_LEVEL: i32 = 2;
/// Nombre minimal d'œufs (`MIN_EGGS`).
pub const MIN_EGGS: i32 = 1;
/// Nombre maximal d'œufs (`MAX_EGGS`).
pub const MAX_EGGS: i32 = 4;

/// `ONE_EGG_AABB` : `Block.box(3, 0, 3, 12, 7, 12)` en blocs (min, max).
pub const ONE_EGG_AABB: ([f32; 3], [f32; 3]) = ([3.0 / 16.0, 0.0, 3.0 / 16.0], [12.0 / 16.0, 7.0 / 16.0, 12.0 / 16.0]);
/// `MULTIPLE_EGGS_AABB` : `Block.box(1, 0, 1, 15, 7, 15)`.
pub const MULTIPLE_EGGS_AABB: ([f32; 3], [f32; 3]) = ([1.0 / 16.0, 0.0, 1.0 / 16.0], [15.0 / 16.0, 7.0 / 16.0, 15.0 / 16.0]);

/// Vrai si `block` est le bloc `turtle_egg`.
pub fn is_turtle_egg_block(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "turtle_egg"
}

/// Vrai si l'état appartient au bloc `turtle_egg`.
pub fn is_turtle_egg_state(state: u16) -> bool {
    is_turtle_egg_block(block_of_state(state))
}

fn eggs_of(state: u16) -> i32 {
    property(state, "eggs")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(MIN_EGGS)
        .clamp(MIN_EGGS, MAX_EGGS)
}

fn hatch_of(state: u16) -> i32 {
    property(state, "hatch")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0)
        .clamp(0, MAX_HATCH_LEVEL)
}

/// Nombre d'œufs porté par un état (`eggs`, 1..=4).
pub fn eggs(state: u16) -> i32 {
    eggs_of(state)
}

/// Niveau d'éclosion porté par un état (`hatch`, 0..=2).
pub fn hatch(state: u16) -> i32 {
    hatch_of(state)
}

/// État `turtle_egg` à `eggs` œufs et `hatch` donné.
pub fn state_with_eggs(eggs: i32, hatch: i32) -> Option<u16> {
    let id = crate::minecraft_data::id_by_name("turtle_egg")?;
    state_with(
        id,
        &[
            ("eggs", &eggs.clamp(MIN_EGGS, MAX_EGGS).to_string()),
            ("hatch", &hatch.clamp(0, MAX_HATCH_LEVEL).to_string()),
        ],
    )
}

/// `TurtleEggBlock.getShape` : AABB (`min`, `max`) selon le nombre d'œufs.
pub fn shape(state: u16) -> ([f32; 3], [f32; 3]) {
    if eggs_of(state) > 1 {
        MULTIPLE_EGGS_AABB
    } else {
        ONE_EGG_AABB
    }
}

/// `TurtleEggBlock.isSand` : le bloc est dans `#minecraft:sand`.
pub fn is_sand_block(block: u16) -> bool {
    crate::world::gen::tags::is_in_tag("minecraft:sand", block)
}

/// `TurtleEggBlock.isSand(level, pos)`.
pub fn is_sand(world: &World, pos: Pos) -> bool {
    is_sand_block(world.get_block_world(pos.0, pos.1, pos.2))
}

/// `TurtleEggBlock.onSand(level, pos)` : le bloc **sous** `pos` est du sable.
pub fn on_sand(world: &World, pos: Pos) -> bool {
    is_sand(world, (pos.0, pos.1 - 1, pos.2))
}

/// `TurtleEggBlock.canBeReplaced` : empilement d'un œuf sur un œuf existant
/// (`!secondaryUseActive && item == turtle_egg && eggs < 4`).
pub fn can_stack_eggs(world: &World, pos: Pos, sneaking: bool) -> bool {
    if sneaking {
        return false;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    is_turtle_egg_state(state) && eggs_of(state) < MAX_EGGS
}

/// `TurtleEggBlock.getStateForPlacement` : poser sur un œuf existant
/// augmente `eggs` (plafonné à 4) en conservant `hatch` ; sinon état par
/// défaut (`eggs=1, hatch=0`).
pub fn placement_state(world: &World, pos: Pos) -> u16 {
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    if is_turtle_egg_state(current) {
        state_with_over(
            current,
            &[("eggs", &(eggs_of(current) + 1).min(MAX_EGGS).to_string())],
        )
        .unwrap_or(current)
    } else {
        crate::minecraft_data::id_by_name("turtle_egg")
            .map(default_state)
            .unwrap_or(current)
    }
}

/// `TurtleEggBlock.onPlace` : sur sable, émet `levelEvent(2005)` (15 particules
/// `HAPPY_VILLAGER` via `BoneMealItem.addGrowthParticles`), sans changer
/// l'état du bloc.
pub fn on_place(world: &mut World, pos: Pos, block: u16) {
    if !is_turtle_egg_block(block) {
        return;
    }
    if on_sand(world, pos) {
        // `levelEvent(2005, pos, 0)` → `BoneMealItem.addGrowthParticles`.
        crate::world::block_entity::dispenser::emit_growth_particles(world, pos, 0);
    }
}

/// `TurtleEggBlock.canDestroyEgg` : vrai si l'entité peut écraser/casser un
/// œuf. Refuse tortue et chauve-souris, exige un vivant ; joueur toujours
/// autorisé, autre vivant seulement si `mobGriefing`.
pub fn can_destroy_egg(
    is_player: bool,
    is_living: bool,
    is_turtle_or_bat: bool,
    mob_griefing: bool,
) -> bool {
    if is_turtle_or_bat {
        return false;
    }
    if !is_living {
        return false;
    }
    is_player || mob_griefing
}

/// `TurtleEggBlock.decreaseEggs` : joue `entity.turtle.egg_break`, retire le
/// bloc si `eggs <= 1`, sinon le remplace par `eggs - 1` (même `hatch`).
pub fn decrease_eggs(world: &mut World, pos: Pos, state: u16, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !is_turtle_egg_state(state) {
        return dirty;
    }
    let pitch = 0.9 + crate::entity::rand01(rng) * 0.2;
    world
        .pending_block_sounds
        .push((pos, "entity.turtle.egg_break", 0.7, pitch));
    let count = eggs_of(state);
    if count <= 1 {
        // `destroyBlock(pos, false)` : `levelEvent(2001)` avant le retrait.
        crate::world::block_entity::dispenser::emit_block_break_level_event(
            world, pos, state,
        );
        if world.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(BLOCK_AIR)) {
            dirty.push(chunk_key_of(pos));
        }
    } else if let Some(next) = state_with_over(
        state,
        &[("eggs", &(count - 1).to_string())],
    ) {
        if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
            // `levelEvent(2001, pos, Block.getId(state))` après `setBlock`.
            crate::world::block_entity::dispenser::emit_block_break_level_event(
                world, pos, state,
            );
            dirty.push(chunk_key_of(pos));
        }
    }
    dirty
}

/// `TurtleEggBlock.destroyEgg` : tirage `random.nextInt(chance) == 0` puis
/// [`decrease_eggs`] (si `can_destroy_egg` est vrai).
pub fn destroy_egg(
    world: &mut World,
    pos: Pos,
    state: u16,
    chance: i32,
    can_destroy: bool,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    if !can_destroy || chance <= 0 {
        return Vec::new();
    }
    if crate::entity::rand_int(rng, chance as u32) != 0 {
        return Vec::new();
    }
    if !is_turtle_egg_state(state) {
        return Vec::new();
    }
    decrease_eggs(world, pos, state, rng)
}

/// `TurtleEggBlock.stepOn` : écrasement (1/100) si `!isSteppingCarefully`.
pub fn step_on(
    world: &mut World,
    pos: Pos,
    state: u16,
    is_player: bool,
    is_living: bool,
    is_turtle_or_bat: bool,
    mob_griefing: bool,
    skipping_step: bool,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    if skipping_step {
        return Vec::new();
    }
    let ok = can_destroy_egg(is_player, is_living, is_turtle_or_bat, mob_griefing);
    destroy_egg(world, pos, state, 100, ok, rng)
}

/// `TurtleEggBlock.fallOn` : éclaboussure de chute (1/3) sauf entité zombie.
pub fn fall_on(
    world: &mut World,
    pos: Pos,
    state: u16,
    is_player: bool,
    is_living: bool,
    is_turtle_or_bat: bool,
    is_zombie: bool,
    mob_griefing: bool,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    if is_zombie {
        return Vec::new();
    }
    let ok = can_destroy_egg(is_player, is_living, is_turtle_or_bat, mob_griefing);
    destroy_egg(world, pos, state, 3, ok, rng)
}

/// `TurtleEggBlock.playerDestroy` (partie `decreaseEggs`, après le butin et la
/// mise à l'air) : décrémente les œufs restants ou retire le bloc.
pub fn player_destroy(
    world: &mut World,
    pos: Pos,
    state: u16,
    rng: &mut u32,
) -> Vec<ChunkKey> {
    decrease_eggs(world, pos, state, rng)
}

/// `TurtleEggBlock.shouldUpdateHatchLevel` : heure du jour dans `(0,65 ; 0,69)`
/// ou tirage 1/500.
pub fn should_update_hatch_level(time_of_day: f32, rng: &mut u32) -> bool {
    ((time_of_day as f64) < 0.69 && (time_of_day as f64) > 0.65)
        || crate::entity::rand_int(rng, 500) == 0
}

/// `TurtleEggBlock.randomTick` : fait avancer `hatch` ou éclore les œufs.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty = Vec::new();
    if !world.chunks.contains_key(&(pos.0.div_euclid(16), pos.2.div_euclid(16))) {
        return dirty;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_turtle_egg_state(state) || !on_sand(world, pos) {
        return dirty;
    }
    let time = crate::world::block::environment::time_of_day();
    if !should_update_hatch_level(time, rng) {
        return dirty;
    }
    let h = hatch_of(state);
    let pitch = 0.9 + crate::entity::rand01(rng) * 0.2;
    if h < MAX_HATCH_LEVEL {
        world
            .pending_block_sounds
            .push((pos, "entity.turtle.egg_crack", 0.7, pitch));
        if let Some(next) = state_with_over(state, &[("hatch", &(h + 1).to_string())]) {
            if world.set_state_world_no_update(pos.0, pos.1, pos.2, next) {
                dirty.push(chunk_key_of(pos));
            }
        }
        return dirty;
    }
    // Éclosion.
    world
        .pending_block_sounds
        .push((pos, "entity.turtle.egg_hatch", 0.7, pitch));
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(BLOCK_AIR)) {
        dirty.push(chunk_key_of(pos));
    }
    let count = eggs_of(state);
    for j in 0..count {
        // `levelEvent(2001)` émis pour chaque œuf dans la boucle Vanilla.
        crate::world::block_entity::dispenser::emit_block_break_level_event(
            world, pos, state,
        );
        world.pending_egg_spawns.push(EggSpawn {
            kind: crate::entity::registry::MobKind::Turtle,
            x: pos.0 as f64 + 0.3 + (j as f64) * 0.2,
            y: pos.1 as f64,
            z: pos.2 as f64 + 0.3,
            yaw: 0.0,
            age: -24000,
            home_pos: Some(pos),
        });
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::environment::{set_time_of_day, set_daytime};
    use crate::world::world::World;

    fn init() {
        assert!(crate::minecraft_data::init());
    }

    fn world_with_chunk(seed: u32) -> World {
        let mut w = World::with_seed(seed);
        w.get_or_create_chunk(0, 0);
        w
    }

    fn sand_id() -> u16 {
        crate::minecraft_data::id_by_name("sand").unwrap()
    }

    fn egg_id() -> u16 {
        crate::minecraft_data::id_by_name("turtle_egg").unwrap()
    }

    fn state(eggs: i32, hatch: i32) -> u16 {
        state_with_eggs(eggs, hatch).unwrap()
    }

    #[test]
    fn proprietes_et_formes() {
        init();
        let s1 = default_state(egg_id());
        assert_eq!(eggs(s1), 1);
        assert_eq!(hatch(s1), 0);
        assert_eq!(shape(s1), ONE_EGG_AABB);
        let s4 = state(4, 2);
        assert_eq!(eggs(s4), 4);
        assert_eq!(hatch(s4), 2);
        assert_eq!(shape(s4), MULTIPLE_EGGS_AABB);
        assert_eq!(s4, state_with(egg_id(), &[("eggs", "4"), ("hatch", "2")]).unwrap());
    }

    #[test]
    fn empilement_et_pose_sur_oeuf() {
        init();
        let mut w = world_with_chunk(1);
        let pos = (4, 300, 4);
        assert!(!can_stack_eggs(&w, pos, false));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(2, 1));
        assert!(can_stack_eggs(&w, pos, false));
        assert!(!can_stack_eggs(&w, pos, true), "accroupi ne remplace pas");
        assert_eq!(eggs(placement_state(&w, pos)), 3);
        assert_eq!(hatch(placement_state(&w, pos)), 1);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(4, 0));
        assert!(!can_stack_eggs(&w, pos, false));
        assert_eq!(eggs(placement_state(&w, pos)), 4, "plafonné à 4");
    }

    #[test]
    fn sur_sable_et_support() {
        init();
        let mut w = world_with_chunk(2);
        let pos = (3, 300, 3);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, default_state(egg_id()));
        assert!(!on_sand(&w, pos));
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(sand_id()));
        assert!(on_sand(&w, pos));
        w.set_state_world_no_update(
            pos.0,
            pos.1 - 1,
            pos.2,
            default_state(crate::minecraft_data::id_by_name("red_sand").unwrap()),
        );
        assert!(on_sand(&w, pos));
    }

    #[test]
    fn random_tick_crack_puis_eclosion() {
        init();
        let mut w = world_with_chunk(3);
        set_daytime(true);
        set_time_of_day(0.5);
        let pos = (5, 300, 5);
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(sand_id()));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(3, 1));
        // Forcer le tirage 1/500 avec une graine à premier rand_int nul.
        let mut rng = 0u32;
        let mut t = 1u32;
        loop {
            let mut probe = t;
            if crate::entity::rand_int(&mut probe, 500) == 0 {
                rng = t;
                break;
            }
            t = t.wrapping_add(1);
        }
        let dirty = random_tick(&mut w, pos, &mut rng);
        assert!(!dirty.is_empty());
        assert_eq!(hatch(w.get_state_world(pos.0, pos.1, pos.2)), 2);
        assert!(w
            .pending_block_sounds
            .iter()
            .any(|(p, n, v, _)| *p == pos && *n == "entity.turtle.egg_crack" && *v == 0.7));
        // Éclosion : hatch déjà à 2.
        let mut rng2 = 0u32;
        let mut t = 1u32;
        loop {
            let mut probe = t;
            if crate::entity::rand_int(&mut probe, 500) == 0 {
                rng2 = t;
                break;
            }
            t = t.wrapping_add(1);
        }
        let dirty = random_tick(&mut w, pos, &mut rng2);
        assert!(!dirty.is_empty());
        assert_eq!(w.get_block_world(pos.0, pos.1, pos.2), BLOCK_AIR);
        assert_eq!(w.pending_egg_spawns.len(), 3);
        for (j, s) in w.pending_egg_spawns.iter().enumerate() {
            assert_eq!(s.kind, crate::entity::registry::MobKind::Turtle);
            assert_eq!(s.age, -24000);
            assert_eq!(s.home_pos, Some(pos));
            assert!((s.x - (5.3 + j as f64 * 0.2)).abs() < 1e-6);
            assert!((s.z - 5.3).abs() < 1e-6);
            assert!((s.y - 300.0).abs() < 1e-6);
        }
    }

    #[test]
    fn random_tick_sans_sable_ou_mauvais_moment_ne_fait_rien() {
        init();
        let mut w = world_with_chunk(4);
        let pos = (6, 300, 6);
        set_time_of_day(0.5);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(1, 0));
        // Pas de sable dessous : aucun tirage d'éclosion.
        let mut rng = 0xDEAD_BEEF;
        random_tick(&mut w, pos, &mut rng);
        assert_eq!(hatch(w.get_state_world(pos.0, pos.1, pos.2)), 0);
        // Sable + heure dans la fenêtre (0,65 ; 0,69) : toujours actif.
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(sand_id()));
        set_time_of_day(0.67);
        let mut rng = 0x1234_5678;
        random_tick(&mut w, pos, &mut rng);
        assert_eq!(hatch(w.get_state_world(pos.0, pos.1, pos.2)), 1);
    }

    /// `levelEvent(2005)` à la pose sur sable et `levelEvent(2001)` à chaque
    /// décrément/retrait/éclosion (particules et son de casse).
    #[test]
    fn evenements_2005_et_2001_de_pose_et_casse() {
        use crate::world::block_entity::dispenser::{
            clear_dispenser_level_events, clear_dispenser_particles,
            take_dispenser_level_events, take_dispenser_particles,
            DispenserLevelEvent, DispenserParticleKind,
        };
        init();
        clear_dispenser_level_events();
        clear_dispenser_particles();
        let mut w = world_with_chunk(7);
        let pos = (6, 300, 6);
        w.set_state_world_no_update(pos.0, pos.1 - 1, pos.2, default_state(sand_id()));
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(2, 0));
        let s = w.get_state_world(pos.0, pos.1, pos.2);
        on_place(&mut w, pos, egg_id());
        let particles = take_dispenser_particles();
        assert!(
            particles
                .iter()
                .any(|p| p.kind == DispenserParticleKind::HappyVillager),
            "levelEvent 2005 : particules de poudre d'os"
        );
        assert!(take_dispenser_level_events().is_empty(), "la pose n'émet pas 2001");

        // `decreaseEggs` avec 2 œufs : `setBlock` puis `levelEvent(2001)`.
        let mut rng = 1u32;
        let _ = decrease_eggs(&mut w, pos, s, &mut rng);
        let events = take_dispenser_level_events();
        assert!(
            events.contains(&DispenserLevelEvent::BlockBreak { pos, state: s }),
            "décrément 2 → 1 : levelEvent 2001 avec l'ancien état"
        );
        // Retrait du dernier œuf : `destroyBlock(pos, false)` émet aussi 2001.
        let s1 = w.get_state_world(pos.0, pos.1, pos.2);
        let _ = decrease_eggs(&mut w, pos, s1, &mut rng);
        assert_eq!(w.get_block_world(pos.0, pos.1, pos.2), BLOCK_AIR);
        assert!(take_dispenser_level_events()
            .contains(&DispenserLevelEvent::BlockBreak { pos, state: s1 }));

        // Éclosion : un `levelEvent(2001)` par œuf (boucle Vanilla).
        let s3 = state(3, 2);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, s3);
        set_daytime(true);
        set_time_of_day(0.67);
        let mut rng = 0x1234_5678;
        let _ = random_tick(&mut w, pos, &mut rng);
        let events = take_dispenser_level_events();
        assert_eq!(
            events
                .iter()
                .filter(|e| **e == DispenserLevelEvent::BlockBreak { pos, state: s3 })
                .count(),
            3,
            "un levelEvent 2001 par œuf éclos"
        );
        clear_dispenser_level_events();
        clear_dispenser_particles();
    }

    #[test]
    fn player_destroy_decremente_jusqu_a_retrait() {
        init();
        let mut w = world_with_chunk(5);
        let pos = (7, 300, 7);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(3, 0));
        let mut rng = 1u32;
        let s = w.get_state_world(pos.0, pos.1, pos.2);
        player_destroy(&mut w, pos, s, &mut rng);
        let s = w.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(eggs(s), 2);
        player_destroy(&mut w, pos, s, &mut rng);
        let s = w.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(eggs(s), 1);
        player_destroy(&mut w, pos, s, &mut rng);
        assert_eq!(w.get_block_world(pos.0, pos.1, pos.2), BLOCK_AIR);
        assert!(w
            .pending_block_sounds
            .iter()
            .filter(|(_, n, _, _)| *n == "entity.turtle.egg_break")
            .count()
            >= 3);
    }

    #[test]
    fn ecrasement_et_chute_selon_vanilla() {
        init();
        let mut w = world_with_chunk(6);
        let pos = (8, 300, 8);
        w.set_state_world_no_update(pos.0, pos.1, pos.2, state(2, 0));
        // Accroupi : rien.
        let mut rng = 0u32;
        step_on(&mut w, pos, state(2, 0), true, true, false, true, true, &mut rng);
        assert_eq!(eggs(w.get_state_world(pos.0, pos.1, pos.2)), 2);
        // Tortue/chauve-souris : refusé.
        let mut rng = 0u32;
        step_on(&mut w, pos, state(2, 0), false, false, true, true, false, &mut rng);
        assert_eq!(eggs(w.get_state_world(pos.0, pos.1, pos.2)), 2);
        // Zombie en chute : rien.
        let mut rng = 0u32;
        fall_on(&mut w, pos, state(2, 0), false, true, false, true, true, &mut rng);
        assert_eq!(eggs(w.get_state_world(pos.0, pos.1, pos.2)), 2);
        // `can_destroy_egg` : mob sans mobGriefing refusé, joueur autorisé.
        assert!(!can_destroy_egg(false, true, false, false));
        assert!(can_destroy_egg(true, true, false, false));
        assert!(can_destroy_egg(false, true, false, true));
        assert!(!can_destroy_egg(true, true, true, true));
        assert!(!can_destroy_egg(true, false, false, true));
        // Un joueur finit par écraser (boucle bornée pour trouver un tirage 0).
        let mut rng = 1u32;
        let mut changed = false;
        for _ in 0..2000 {
            if !step_on(&mut w, pos, state(2, 0), true, true, false, true, false, &mut rng)
                .is_empty()
            {
                changed = true;
                break;
            }
        }
        assert!(changed);
        assert_eq!(eggs(w.get_state_world(pos.0, pos.1, pos.2)), 1);
    }
}
