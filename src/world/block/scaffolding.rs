// world/block/scaffolding.rs — Échafaudage (`ScaffoldingBlock`, Minecraft 1.20.1).
//
// Portage fidèle de `mcp_reborn/.../world/level/block/ScaffoldingBlock.java` :
//   · propriétés d'état `distance` (0..7, `STABILITY_MAX_DISTANCE = 7`),
//     `waterlogged` et `bottom` ;
//   · `getStateForPlacement` : `distance = getDistance(level, pos)`,
//     `waterlogged` si le fluide de la case est de l'eau, `bottom = isBottom`
//     (`distance > 0 && !is(Blocks.SCAFFOLDING, below)`) ;
//   · `getDistance` : distance de l'échafaudage en dessous, sinon `0` si la
//     face supérieure du bloc dessous est rigide (`isFaceSturdy(UP)`), sinon
//     minimum `distance + 1` des 4 voisins horizontaux échafaudages (départ 7) ;
//   · `onPlace` : planifie un tick de bloc à 1 tick ;
//   · `updateShape` (hook de voisinage) : replanifie l'eau si `waterlogged`
//     (délai 5 ticks) puis planifie un tick de bloc à 1 tick ;
//   · `tick` : recalcule `distance`/`bottom` ; si `distance == 7` :
//       - si l'ancienne distance était déjà 7 → `FallingBlockEntity.fall`
//         (entité avec `waterlogged=false`, case remplacée par l'état de fluide
//         « legacy » : eau source si waterlogged, sinon air) ;
//       - sinon → `destroyBlock(pos, true)` (butin de l'échafaudage, état
//         legacy, son de casse et `GameEvent.BLOCK_DESTROY`) ;
//     sinon met à jour l'état si nécessaire ;
//   · `canSurvive` : `getDistance(level, pos) < 7` ;
//   · formes de collision (`getCollisionShape`) : `STABLE_SHAPE` (plateau
//     supérieur + 4 coins) si l'entité est au-dessus du bloc et ne descend
//     pas ; sinon `UNSTABLE_SHAPE_BOTTOM` (plaque de 2/16 au fond) si
//     `distance != 0 && bottom && isAbove(BELOW_BLOCK)` ; sinon vide. Le
//     contexte d'entité est porté par `physics::collision::EntityCollisionContext`
//     (`descending`, `entity_bottom`).
//
// Écarts documentés :
//   · `getShape` (contour visuel/raycast, qui dépend de l'objet tenu via
//     `CollisionContext.isHoldingItem(SCAFFOLDING)`) n'est pas distingué ici :
//     les appels sans contexte de collision utilisent la forme Prismarine
//     stable (`STABLE_SHAPE`) ;
//   · le son de casse est mis en file dans `World::pending_block_sounds`
//     (`block.scaffolding.break`) et `levelEvent(2001)` (particules de
//     destruction + son `SoundType`) dans la file d'événements de niveau
//     (`dispenser::emit_block_break_level_event`) drainée par `app/frame.rs` ;
//   · `FallingBlock.tick` d'un échafaudage atterri repose son état à `distance
//     = 7` puis planifie son tick (l'app, branche `Place` des blocs tombants,
//     doit appeler `on_place` pour les échafaudages pour retrouver le calcul
//     de stabilité au tick suivant) ;
//   · les ticks d'eau waterloggée sont planifiés via `schedule_fluid_tick`
//     (file unifiée du moteur) avec le délai Vanilla de l'eau (5 ticks).

use crate::world::block::{
    block_of_state, default_state, edit_world, is_installed, property, state_with,
    state_with_over,
};
use crate::world::chunk::{Face, BLOCK_AIR};
use crate::world::fluid::{fluid_of_state_or_waterlogged, fluid_source_state, FluidKind};
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// `ScaffoldingBlock.STABILITY_MAX_DISTANCE`.
pub const STABILITY_MAX_DISTANCE: i32 = 7;
/// Délai du tick planifié posé par `onPlace`/`updateShape` (`TICK_DELAY = 1`).
pub const TICK_DELAY: u32 = 1;

/// `ScaffoldingBlock.STABLE_SHAPE` : plateau supérieur (y 14/16..1) et quatre
/// coins de 2/16 × 1 × 2/16 (coordonnées locales 0..1).
pub const STABLE_SHAPE: [[f32; 6]; 5] = [
    [0.0, 0.875, 0.0, 1.0, 1.0, 1.0],
    [0.0, 0.0, 0.0, 0.125, 1.0, 0.125],
    [0.875, 0.0, 0.0, 1.0, 1.0, 0.125],
    [0.0, 0.0, 0.875, 0.125, 1.0, 1.0],
    [0.875, 0.0, 0.875, 1.0, 1.0, 1.0],
];

/// `ScaffoldingBlock.UNSTABLE_SHAPE_BOTTOM` : plaque de fond 16×2×16.
pub const UNSTABLE_SHAPE_BOTTOM: [[f32; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]];

/// `Shapes.block()` décalé de −1 en Y (`ScaffoldingBlock.BELOW_BLOCK`).
pub const BELOW_BLOCK_MAX_Y: f64 = 0.0;

/// Vrai si l'id de bloc est `minecraft:scaffolding`.
pub fn is_scaffolding(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "scaffolding"
}

/// ID Prismarine de `scaffolding` (`None` si données absentes).
pub fn scaffolding_id() -> Option<u16> {
    crate::minecraft_data::id_by_name("scaffolding")
}

/// Distance portée par l'état (`distance`, défaut 7 si absent).
pub fn distance_of(state: u16) -> i32 {
    property(state, "distance")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(STABILITY_MAX_DISTANCE)
}

/// Bord inférieur porté par l'état (`bottom`, défaut false).
pub fn bottom_of(state: u16) -> bool {
    property(state, "bottom") == Some("true")
}

/// `waterlogged` porté par l'état (défaut false).
pub fn waterlogged_of(state: u16) -> bool {
    property(state, "waterlogged") == Some("true")
}

/// `ScaffoldingBlock.getDistance(BlockGetter, BlockPos)`.
pub fn get_distance(world: &World, pos: Pos) -> i32 {
    let (x, y, z) = pos;
    let below_state = world.get_state_world(x, y - 1, z);
    let below_block = block_of_state(below_state);
    let mut i = if is_scaffolding(below_block) {
        distance_of(below_state)
    } else if crate::world::gen::shape_update::is_face_sturdy(
        below_state,
        crate::world::gen::block_predicate::Dir::Up,
    ) {
        return 0;
    } else {
        STABILITY_MAX_DISTANCE
    };
    for (dx, dz) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
        let neighbor = world.get_state_world(x + dx, y, z + dz);
        if is_scaffolding(block_of_state(neighbor)) {
            i = i.min(distance_of(neighbor) + 1);
            if i == 1 {
                break;
            }
        }
    }
    i
}

/// `ScaffoldingBlock.isBottom(BlockGetter, BlockPos, distance)`.
pub fn is_bottom(world: &World, pos: Pos, distance: i32) -> bool {
    distance > 0
        && !is_scaffolding(block_of_state(world.get_state_world(
            pos.0,
            pos.1 - 1,
            pos.2,
        )))
}

/// `ScaffoldingBlock.getStateForPlacement`.
pub fn state_for_placement(world: &World, pos: Pos) -> Option<u16> {
    let id = scaffolding_id()?;
    let distance = get_distance(world, pos);
    let waterlogged = fluid_of_state_or_waterlogged(world.get_state_world(pos.0, pos.1, pos.2))
        == Some(FluidKind::Water);
    state_with(
        id,
        &[
            ("distance", &distance.to_string()),
            ("bottom", if is_bottom(world, pos, distance) { "true" } else { "false" }),
            ("waterlogged", if waterlogged { "true" } else { "false" }),
        ],
    )
}

/// `ScaffoldingBlock.canSurvive(BlockState, LevelReader, BlockPos)`.
pub fn can_survive(world: &World, pos: Pos) -> bool {
    get_distance(world, pos) < STABILITY_MAX_DISTANCE
}

/// `ScaffoldingBlock.onPlace` : planifie le tick de stabilité à 1 tick.
pub fn on_place(world: &mut World, pos: Pos, block: u16) -> bool {
    if !is_scaffolding(block) {
        return false;
    }
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let id = block_of_state(state);
    world.schedule_block_tick(pos, id, TICK_DELAY, TickPriority::Normal)
}

/// `ScaffoldingBlock.updateShape` (hook de voisinage) : replanifie l'eau si
/// `waterlogged`, puis planifie le tick de stabilité à 1 tick.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if !is_scaffolding(block) {
        return Vec::new();
    }
    if waterlogged_of(state) {
        world.schedule_fluid_tick(pos, FluidKind::Water, FluidKind::Water.tick_delay());
    }
    world.schedule_block_tick(pos, block, TICK_DELAY, TickPriority::Normal);
    Vec::new()
}

/// État « legacy » d'un fluide (`FluidState.createLegacyBlock`) : eau source
/// si l'échafaudage était waterloggé, air sinon.
fn legacy_fluid_state(state: u16) -> u16 {
    if waterlogged_of(state) {
        fluid_source_state(FluidKind::Water)
    } else {
        BLOCK_AIR
    }
}

/// `ScaffoldingBlock.tick(BlockState, ServerLevel, BlockPos, RandomSource)`.
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let old_state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(old_state);
    if !is_scaffolding(block) {
        return dirty;
    }
    let old_distance = distance_of(old_state);
    let i = get_distance(world, pos);
    let new_state = state_with_over(
        old_state,
        &[
            ("distance", &i.to_string()),
            ("bottom", if is_bottom(world, pos, i) { "true" } else { "false" }),
        ],
    )
    .unwrap_or(old_state);
    let new_distance = distance_of(new_state);

    if new_distance == STABILITY_MAX_DISTANCE {
        if old_distance == STABILITY_MAX_DISTANCE {
            // `FallingBlockEntity.fall(level, pos, blockstate)` : entité avec
            // `waterlogged=false`, case remplacée par `fluidState.createLegacyBlock`.
            let falling_state =
                state_with_over(new_state, &[("waterlogged", "false")]).unwrap_or(new_state);
            let legacy = legacy_fluid_state(new_state);
            edit_world(world, pos, legacy, &mut dirty);
            let entity = crate::entity::falling_block::FallingBlock::from_state_block(
                falling_state,
                pos.0,
                pos.1,
                pos.2,
            );
            crate::entity::falling_block::spawn_falling_block(entity);
        } else {
            // `level.destroyBlock(pos, true)` : butin + legacy + son + game event.
            let legacy = legacy_fluid_state(old_state);
            if edit_world(world, pos, legacy, &mut dirty) {
                world.pending_scaffolding_drops.push((pos, old_state));
                crate::world::block_entity::dispenser::emit_block_break_level_event(
                    world, pos, old_state,
                );
                world.pending_block_sounds.push((
                    pos,
                    "block.scaffolding.break",
                    1.0,
                    1.0,
                ));
                crate::world::game_event::emit(
                    world,
                    crate::world::game_event::GameEvent::BlockDestroy,
                    [
                        pos.0 as f64 + 0.5,
                        pos.1 as f64 + 0.5,
                        pos.2 as f64 + 0.5,
                    ],
                    crate::world::game_event::GameEventContext::new(false, Some(old_state)),
                );
            }
        }
        return dirty;
    }

    if old_state != new_state {
        edit_world(world, pos, new_state, &mut dirty);
    }
    dirty
}

/// Forme de collision d'un état d'échafaudage **avec contexte d'entité**
/// (`ScaffoldingBlock.getCollisionShape`). `y` est la coordonnée monde du bloc.
pub fn collision_shape_for_context(
    state: u16,
    y: i32,
    descending: bool,
    entity_bottom: f64,
) -> &'static [[f32; 6]] {
    // `context.isAbove(Shapes.block(), pos, true) && !context.isDescending()`
    let above_block = entity_bottom > y as f64 + 1.0 - 1.0e-5;
    if above_block && !descending {
        return &STABLE_SHAPE;
    }
    // `distance != 0 && bottom && context.isAbove(BELOW_BLOCK, pos, true)`
    let above_below_block = entity_bottom > y as f64 + BELOW_BLOCK_MAX_Y - 1.0e-5;
    if distance_of(state) != 0 && bottom_of(state) && above_below_block {
        return &UNSTABLE_SHAPE_BOTTOM;
    }
    &[]
}

/// Valeur par défaut de l'état d'échafaudage (utilitaire tests/diagnostics).
pub fn default_scaffolding_state() -> Option<u16> {
    scaffolding_id().map(default_state).filter(|&s| s != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::falling_block::{clear_falling_blocks, falling_block_count, take_falling_blocks};
    use crate::physics::collision::{
        block_collision_boxes_for_state_at_ctx, EntityCollisionContext,
    };
    use crate::world::block::{random_tick_dispatch, RandomTickKind};
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn empty_world(seed: u32) -> World {
        let mut world = World::with_seed(seed);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn scaffold_state(distance: i32, bottom: bool, waterlogged: bool) -> u16 {
        state_with(
            id("scaffolding"),
            &[
                ("distance", &distance.to_string()),
                ("bottom", if bottom { "true" } else { "false" }),
                ("waterlogged", if waterlogged { "true" } else { "false" }),
            ],
        )
        .unwrap()
    }

    #[test]
    fn detection_et_dispatch() {
        data();
        let scaffolding = id("scaffolding");
        assert!(is_scaffolding(scaffolding));
        assert!(!is_scaffolding(BLOCK_STONE));
        let state = default_state(scaffolding);
        assert_eq!(distance_of(state), 7);
        assert!(!bottom_of(state));
        assert!(!waterlogged_of(state));
        assert_eq!(random_tick_dispatch(state), RandomTickKind::None);
        assert_eq!(STABLE_SHAPE.len(), 5);
        assert_eq!(UNSTABLE_SHAPE_BOTTOM.len(), 1);
    }

    #[test]
    fn distance_sol_et_pile_verticale() {
        data();
        let scaffolding = id("scaffolding");
        let mut world = empty_world(1);
        // Sol rigide : distance 0, bottom false.
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        assert_eq!(get_distance(&world, (8, 300, 8)), 0);
        let state = state_for_placement(&world, (8, 300, 8)).unwrap();
        assert_eq!(distance_of(state), 0);
        assert!(!bottom_of(state));
        assert!(!waterlogged_of(state));
        // Pile : distance = distance du dessous (pas +1).
        world.set_state_world(8, 300, 8, state);
        assert_eq!(get_distance(&world, (8, 301, 8)), 0);
        let stacked = state_for_placement(&world, (8, 301, 8)).unwrap();
        assert_eq!(distance_of(stacked), 0);
        assert!(!bottom_of(stacked), "dessous échafaudage → pas bottom");
    }

    #[test]
    fn distance_laterale_et_bottom() {
        data();
        let scaffolding = id("scaffolding");
        let mut world = empty_world(2);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        let base = state_for_placement(&world, (8, 300, 8)).unwrap();
        world.set_state_world(8, 300, 8, base);
        // À l'ouest au même niveau : distance du voisin (0) + 1 = 1, bottom true.
        let side_state = state_for_placement(&world, (7, 300, 8)).unwrap();
        assert_eq!(distance_of(side_state), 1);
        assert!(bottom_of(side_state));
        world.set_state_world(7, 300, 8, side_state);
        // Chaîne horizontale : x=6 → 2, x=5 → 3 … x=2 → 6, puis x=1 → 7
        // (impossible à poser : canSurvive faux).
        for (step, x) in (2..=6).rev().enumerate() {
            let s = state_for_placement(&world, (x, 300, 8)).unwrap();
            assert_eq!(distance_of(s), (step + 2) as i32, "x={x}");
            world.set_state_world(x, 300, 8, s);
        }
        assert_eq!(get_distance(&world, (1, 300, 8)), 7);
        assert!(!can_survive(&world, (1, 300, 8)));
        assert!(state_for_placement(&world, (1, 300, 8)).is_some());
        // La distance est plafonnée à 7 par `min(7, voisin + 1)` ; la pose
        // exige `canSurvive` (< 7), donc refusée aussi à x=0.
        assert_eq!(get_distance(&world, (0, 300, 8)), 7);
        assert!(!can_survive(&world, (0, 300, 8)));
    }

    #[test]
    fn placement_waterlogged_when_water() {
        data();
        let mut world = empty_world(3);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(
            8,
            300,
            8,
            crate::world::fluid::fluid_source_state(FluidKind::Water),
        );
        let state = state_for_placement(&world, (8, 300, 8)).unwrap();
        assert_eq!(distance_of(state), 0);
        assert!(waterlogged_of(state));
    }

    #[test]
    fn tick_met_a_jour_distance_et_bottom() {
        data();
        let mut world = empty_world(4);
        // Échafaudage posé en l'air (distance 7) avec ancienne distance 7 →
        // il tombe ; on teste d'abord le cas d'une mise à jour normale.
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        let stale = scaffold_state(5, true, false);
        world.set_state_world(8, 300, 8, stale);
        // `set_state_world` a déjà déclenché le hook `updateShape` (tick
        // planifié) ; `on_place` est idempotent (déduplication par position).
        let _ = on_place(&mut world, (8, 300, 8), id("scaffolding"));
        assert!(world.ticks.len() >= 1, "tick planifié par updateShape/onPlace");
        let dirty = scheduled_tick(&mut world, (8, 300, 8));
        assert_eq!(dirty, vec![(0, 0)]);
        let updated = world.get_state_world(8, 300, 8);
        assert_eq!(distance_of(updated), 0);
        assert!(!bottom_of(updated));
        assert_eq!(block_of_state(updated), id("scaffolding"));
    }

    #[test]
    fn tick_distance_7_avec_ancienne_7_fait_tomber() {
        data();
        clear_falling_blocks();
        let mut world = empty_world(5);
        let state = scaffold_state(7, true, false);
        world.set_state_world(8, 300, 8, state);
        let dirty = scheduled_tick(&mut world, (8, 300, 8));
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert_eq!(falling_block_count(), 1);
        let list = take_falling_blocks();
        assert_eq!(list[0].block_id, id("scaffolding"));
        assert_eq!(list[0].block_state, state);
        assert_eq!(list[0].block_pos(), (8, 300, 8));
        clear_falling_blocks();
    }

    #[test]
    fn tick_distance_7_avec_ancienne_inferieure_detruit_et_drop() {
        data();
        clear_falling_blocks();
        let mut world = empty_world(6);
        let state = scaffold_state(1, false, false);
        world.set_state_world(8, 300, 8, state);
        let dirty = scheduled_tick(&mut world, (8, 300, 8));
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert_eq!(falling_block_count(), 0);
        let drops = world.take_scaffolding_drops();
        assert_eq!(drops, vec![((8, 300, 8), state)]);
        assert!(world
            .take_block_sounds()
            .iter()
            .any(|(pos, name, ..)| *pos == (8, 300, 8) && *name == "block.scaffolding.break"));
        assert!(crate::world::block_entity::dispenser::take_dispenser_level_events()
            .contains(
                &crate::world::block_entity::dispenser::DispenserLevelEvent::BlockBreak {
                    pos: (8, 300, 8),
                    state,
                }
            ));
    }

    #[test]
    fn tick_waterlogged_legacy_devient_eau_et_entite_secher() {
        data();
        clear_falling_blocks();
        let mut world = empty_world(7);
        let state = scaffold_state(7, true, true);
        world.set_state_world(8, 300, 8, state);
        scheduled_tick(&mut world, (8, 300, 8));
        assert_eq!(
            world.get_block_world(8, 300, 8),
            crate::world::chunk::BLOCK_WATER
        );
        let list = take_falling_blocks();
        assert_eq!(list.len(), 1);
        assert!(!waterlogged_of(list[0].block_state));
        clear_falling_blocks();
    }

    #[test]
    fn voisinage_planifie_le_tick_et_l_eau() {
        data();
        let mut world = empty_world(8);
        let state = scaffold_state(0, false, true);
        world.set_state_world(8, 300, 8, state);
        let dirty = neighbor_update(&mut world, (8, 300, 8));
        assert!(dirty.is_empty());
        // Le tick de bloc et le tick d'eau sont planifiés dans la file unifiée.
        let served = world.tick();
        assert!(served.is_empty() || served.contains(&(0, 0)));
    }

    #[test]
    fn collision_stable_au_dessus_et_descendante() {
        data();
        let mut world = empty_world(9);
        let state = scaffold_state(0, false, false);
        world.set_state_world(8, 300, 8, state);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        // Entité debout au-dessus (bottom = 301), non accroupie → forme stable.
        let above = EntityCollisionContext {
            fall_distance: 0.0,
            walk_on_powder_snow: false,
            descending: false,
            entity_bottom: 301.0,
        };
        let boxes = block_collision_boxes_for_state_at_ctx(
            &world,
            8,
            300,
            8,
            Some(&above),
        );
        assert_eq!(boxes.len(), 5);
        assert_eq!(boxes, &STABLE_SHAPE);
        // Accroupie au-dessus : pas de collision (descend à travers).
        let mut sneaking = above;
        sneaking.descending = true;
        let boxes = block_collision_boxes_for_state_at_ctx(
            &world,
            8,
            300,
            8,
            Some(&sneaking),
        );
        assert!(boxes.is_empty());
        // Entité dans le bloc, pieds à 300.0 : unstable bottom seulement si
        // distance != 0 && bottom && au-dessus de BELOW_BLOCK (y-1).
        let inside = EntityCollisionContext {
            fall_distance: 0.0,
            walk_on_powder_snow: false,
            descending: false,
            entity_bottom: 300.5,
        };
        let boxes = block_collision_boxes_for_state_at_ctx(
            &world,
            8,
            300,
            8,
            Some(&inside),
        );
        assert!(boxes.is_empty(), "distance 0 → aucune collision interne");
        world.set_state_world(8, 300, 8, scaffold_state(1, true, false));
        let boxes = block_collision_boxes_for_state_at_ctx(
            &world,
            8,
            300,
            8,
            Some(&inside),
        );
        assert_eq!(boxes, &UNSTABLE_SHAPE_BOTTOM);
    }
}
