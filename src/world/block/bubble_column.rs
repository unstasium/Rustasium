// world/block/bubble_column.rs — Colonnes de bulles (`BubbleColumnBlock`,
// `SoulSandBlock`, `MagmaBlock`, Minecraft 1.20.1).
//
// Portage fidèle de :
//   · `BubbleColumnBlock` (`world/level/block/BubbleColumnBlock.java`) :
//     - `canExistIn` : bloc `bubble_column` ou eau source (`amount >= 8`) ;
//     - `getColumnState` : `bubble_column` conservé, `soul_sand` → bulle
//       montante (`drag=false`), `magma_block` → bulle descendante
//       (`drag=true`), sinon eau source ;
//     - `updateColumn` : remplace la case d'entrée si `canExistIn`, puis
//       remonte toute la colonne tant que les cases peuvent exister ;
//     - `tick` : recalcule la colonne depuis le bloc du dessous ;
//     - `updateShape` : planification d'un tick à 5 ticks si le support est
//       perdu ou si le voisinage supérieur/inférieur change ;
//     - `canSurvive` : dessous `bubble_column`, `magma_block` ou `soul_sand` ;
//     - `entityInside` : `onAboveBubbleCol(drag)` si la case au-dessus est de
//       l'air, sinon `onInsideBubbleColumn(drag)` (cf. `Entity.java`) ;
//     - `BucketPickup.pickupBlock` : un seau vide prélève la colonne (le bloc
//       devient de l'air et le seau devient `water_bucket`).
//   · `SoulSandBlock` / `MagmaBlock` :
//     - `onPlace` : planifie `tick` à 20 ticks ;
//     - `updateShape` : si le voisin du dessus est de l'eau, planifie `tick`
//       à 20 ticks ;
//     - `tick` : `BubbleColumnBlock.updateColumn(pos.above(), state)`.
//
// Effets d'entité (`Entity.onAboveBubbleCol` / `onInsideBubbleColumn`) :
//   - au-dessus (`aboveBubbleCol`) : `drag` → `vy = max(-0.9, vy - 0.03)`,
//     sinon `vy = min(1.8, vy + 0.1)` ;
//   - à l'intérieur (`insideBubbleColumn`) : `drag` → `vy = max(-0.3, vy - 0.03)`,
//     sinon `vy = min(0.7, vy + 0.06)`, puis `resetFallDistance()`.
//   Les vecteurs de vitesse sont modifiés par [`apply_entity_inside`] ;
//   les appelants (joueur, mobs, objets, bateaux) appliquent l'effet dans
//   l'ordre de balayage de `Entity.checkInsideBlocks` (x, y, z).
//
// Écarts documentés :
//   · PRNG/RandomSource : aucun tirage dans ce module ;
//   · les écritures `setBlock(..., 2)` de `updateColumn` passent par
//     `set_state_world_no_update` + marquage des chunks sales (même
//     convention que les autres comportements de blocs) ;
//   · `updateShape` est approché par `block_neighbor_update` (sans direction
//     explicite) : on planifie le tick de 5 ticks dès qu'une des conditions
//     Vanilla est vérifiée (support perdu, voisin supérieur remplaçable) ;
//   · `BucketPickup.getPickupSound()` (`item.bucket.fill`) et les particules
//     sont portés par l'app/`render::particles_ambient` (déjà en place pour
//     `BUBBLE_COLUMN_UP`/`CURRENT_DOWN`).

use cgmath::Vector3;

use crate::world::block::{
    block_of_state, default_state, is_air_state, is_installed, property, state_with_over,
};
use crate::world::chunk::BLOCK_AIR;
use crate::world::fluid::{fluid_of_state, fluid_source_state, FluidKind};
use crate::world::tick::{chunk_key_of, Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

/// `BubbleColumnBlock.CHECK_PERIOD` / `SoulSandBlock`/`MagmaBlock`
/// `BUBBLE_COLUMN_CHECK_DELAY` : délai du tick de `updateColumn`.
pub const BUBBLE_COLUMN_CHECK_DELAY: u32 = 20;
/// `BubbleColumnBlock.updateShape` : délai du tick de vérification.
pub const BUBBLE_COLUMN_UPDATE_DELAY: u32 = 5;

/// Vrai si `block` est `bubble_column` (sans données chargées : faux).
pub fn is_bubble_column_block(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "bubble_column"
}

/// Vrai si `block` est `soul_sand`.
pub fn is_soul_sand_block(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "soul_sand"
}

/// Vrai si `block` est `magma_block`.
pub fn is_magma_block(block: u16) -> bool {
    is_installed() && crate::minecraft_data::block_name(block) == "magma_block"
}

/// Vrai si `state` est une colonne de bulles.
pub fn is_bubble_column_state(state: u16) -> bool {
    is_bubble_column_block(block_of_state(state))
}

/// Vrai si l'état est de l'eau ou une colonne de bulles
/// (`Entity.isInWaterOrBubble` : `wasTouchingWater || isInBubbleColumn`).
pub fn is_water_or_bubble_state(state: u16) -> bool {
    crate::world::fluid::is_water_state(state) || is_bubble_column_state(state)
}

/// `BubbleColumnBlock.canExistIn(state)` : `bubble_column` ou eau source
/// (`amount >= 8 && isSource()`).
pub fn can_exist_in(state: u16) -> bool {
    is_bubble_column_state(state)
        || (fluid_of_state(state) == Some(FluidKind::Water)
            && crate::world::fluid::state_is_source(state))
}

/// État `bubble_column` avec la propriété `drag` demandée.
pub fn bubble_column_state(drag_down: bool) -> u16 {
    let Some(block) = crate::minecraft_data::id_by_name("bubble_column") else {
        return BLOCK_AIR;
    };
    let base = default_state(block);
    let value = if drag_down { "true" } else { "false" };
    state_with_over(base, &[("drag", value)]).unwrap_or(base)
}

/// `BubbleColumnBlock.getColumnState(stateBelow)`.
pub fn get_column_state(state_below: u16) -> u16 {
    if is_bubble_column_state(state_below) {
        return state_below;
    }
    let block_below = block_of_state(state_below);
    if is_soul_sand_block(block_below) {
        bubble_column_state(false)
    } else if is_magma_block(block_below) {
        bubble_column_state(true)
    } else {
        fluid_source_state(FluidKind::Water)
    }
}

/// `BubbleColumnBlock.canSurvive(state, world, pos)` : le bloc du dessous est
/// une colonne de bulles, de la roche du Nether (`magma_block`) ou du sable
/// des âmes (`soul_sand`).
pub fn can_survive(world: &World, pos: Pos) -> bool {
    let below = block_of_state(world.get_state_world(pos.0, pos.1 - 1, pos.2));
    is_bubble_column_block(below) || is_magma_block(below) || is_soul_sand_block(below)
}

/// `BubbleColumnBlock.updateColumn(level, pos, stateHere, stateBelow)` :
/// si `stateHere` peut exister en colonne, pose l'état de colonne dérivé de
/// `stateBelow` à `pos` puis remonte toute la colonne de cases remplaçables
/// (eau source ou colonne de bulles). Renvoie les chunks modifiés.
pub fn update_column(
    world: &mut World,
    pos: Pos,
    state_here: u16,
    state_below: u16,
) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    if !can_exist_in(state_here) {
        return dirty;
    }
    if !world
        .chunks
        .contains_key(&(pos.0.div_euclid(16), pos.2.div_euclid(16)))
    {
        return dirty;
    }
    let column_state = get_column_state(state_below);
    if world.set_state_world_no_update(pos.0, pos.1, pos.2, column_state) {
        let key = chunk_key_of(pos);
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
    let mut y = pos.1 + 1;
    while y < crate::world::chunk::CHUNK_SIZE_Y as i32 {
        let here = world.get_state_world(pos.0, y, pos.2);
        if !can_exist_in(here) {
            break;
        }
        if !world
            .chunks
            .contains_key(&(pos.0.div_euclid(16), pos.2.div_euclid(16)))
        {
            break;
        }
        if !world.set_state_world_no_update(pos.0, y, pos.2, column_state) {
            break;
        }
        let key = chunk_key_of((pos.0, y, pos.2));
        if !dirty.contains(&key) {
            dirty.push(key);
        }
        y += 1;
    }
    dirty
}

/// `SoulSandBlock.tick` / `MagmaBlock.tick` : met à jour la colonne au-dessus
/// du bloc source.
pub fn tick_source(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let above = (pos.0, pos.1 + 1, pos.2);
    let state_above = world.get_state_world(above.0, above.1, above.2);
    let state_here = world.get_state_world(pos.0, pos.1, pos.2);
    update_column(world, above, state_above, state_here)
}

/// `BubbleColumnBlock.tick` : recalcule la colonne à partir de la case.
pub fn tick_bubble(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state_here = world.get_state_world(pos.0, pos.1, pos.2);
    let state_below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
    update_column(world, pos, state_here, state_below)
}

/// `Block.tick` dispatché par [`crate::world::block::scheduled_tick`].
pub fn scheduled_tick(world: &mut World, pos: Pos, block: u16) -> Vec<ChunkKey> {
    if is_soul_sand_block(block) || is_magma_block(block) {
        tick_source(world, pos)
    } else if is_bubble_column_block(block) {
        tick_bubble(world, pos)
    } else {
        Vec::new()
    }
}

/// `SoulSandBlock.onPlace` / `MagmaBlock.onPlace` : planifie le premier tick de
/// colonne dans 20 ticks. Appelé par `App::place_block`.
pub fn on_place(world: &mut World, pos: Pos, block: u16) {
    if is_soul_sand_block(block) || is_magma_block(block) {
        world.schedule_block_tick(
            pos,
            block,
            BUBBLE_COLUMN_CHECK_DELAY,
            TickPriority::Normal,
        );
    }
}

/// `SoulSandBlock`/`MagmaBlock.updateShape` + `BubbleColumnBlock.updateShape`
/// (approchés dans `block::block_neighbor_update`).
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    let block = block_of_state(state);
    if is_soul_sand_block(block) || is_magma_block(block) {
        // `updateShape` : `direction == UP && neighbor.is(Blocks.WATER)`.
        let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
        if fluid_of_state(above) == Some(FluidKind::Water) {
            world.schedule_block_tick(
                pos,
                block,
                BUBBLE_COLUMN_CHECK_DELAY,
                TickPriority::Normal,
            );
        }
        return Vec::new();
    }
    if is_bubble_column_block(block) {
        let below = world.get_state_world(pos.0, pos.1 - 1, pos.2);
        let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
        let below_block = block_of_state(below);
        let supported = is_bubble_column_block(below_block)
            || is_magma_block(below_block)
            || is_soul_sand_block(below_block);
        let above_replaces = can_exist_in(above) && !is_bubble_column_state(above);
        if !supported || above_replaces {
            world.schedule_block_tick(
                pos,
                block,
                BUBBLE_COLUMN_UPDATE_DELAY,
                TickPriority::Normal,
            );
        }
    }
    Vec::new()
}

/// Constantes `Entity.onAboveBubbleCol` / `Entity.onInsideBubbleColumn`.
pub const ABOVE_DOWN_MIN: f32 = -0.9;
pub const ABOVE_DOWN_STEP: f32 = -0.03;
pub const ABOVE_UP_MAX: f32 = 1.8;
pub const ABOVE_UP_STEP: f32 = 0.1;
pub const INSIDE_DOWN_MIN: f32 = -0.3;
pub const INSIDE_DOWN_STEP: f32 = -0.03;
pub const INSIDE_UP_MAX: f32 = 0.7;
pub const INSIDE_UP_STEP: f32 = 0.06;

/// `Entity.onAboveBubbleCol(dragDown)` : poussée verticale dans/au-dessus de
/// la colonne. Renvoie `false` (pas de `resetFallDistance`).
pub fn on_above_bubble_col(drag_down: bool, velocity: &mut Vector3<f32>) -> bool {
    if drag_down {
        velocity.y = (velocity.y + ABOVE_DOWN_STEP).max(ABOVE_DOWN_MIN);
    } else {
        velocity.y = (velocity.y + ABOVE_UP_STEP).min(ABOVE_UP_MAX);
    }
    false
}

/// `Entity.onInsideBubbleColumn(dragDown)` : poussée verticale à l'intérieur de
/// la colonne et remise à zéro de la distance de chute (`true`).
pub fn on_inside_bubble_column(drag_down: bool, velocity: &mut Vector3<f32>) -> bool {
    if drag_down {
        velocity.y = (velocity.y + INSIDE_DOWN_STEP).max(INSIDE_DOWN_MIN);
    } else {
        velocity.y = (velocity.y + INSIDE_UP_STEP).min(INSIDE_UP_MAX);
    }
    true
}

/// `BubbleColumnBlock.entityInside` : applique `onAboveBubbleCol` si la case
/// au-dessus de la colonne est de l'air, sinon `onInsideBubbleColumn`.
/// Renvoie `true` si `resetFallDistance()` doit être appelé.
pub fn apply_entity_inside(
    drag_down: bool,
    above_is_air: bool,
    velocity: &mut Vector3<f32>,
) -> bool {
    if above_is_air {
        on_above_bubble_col(drag_down, velocity)
    } else {
        on_inside_bubble_column(drag_down, velocity)
    }
}

/// Lit l'effet d'une case `(x, y, z)` si elle est une colonne de bulles :
/// `Some((drag_down, above_is_air))`.
pub fn effect_at(world: &World, x: i32, y: i32, z: i32) -> Option<(bool, bool)> {
    let state = world.get_state_world(x, y, z);
    if !is_bubble_column_state(state) {
        return None;
    }
    let above = world.get_state_world(x, y + 1, z);
    effect_for_state_and_above(state, above)
}

/// Variante [`effect_at`] quand l'appelant tient déjà l'état de la cellule
/// (`Entity.checkInsideBlocks` scanne déjà chaque cellule) : évite de relire
/// le bloc et de refaire `block_of_state` + `block_name`.
#[inline]
pub fn effect_for_state_and_above(state: u16, above: u16) -> Option<(bool, bool)> {
    if !is_bubble_column_state(state) {
        return None;
    }
    let drag_down = property(state, "drag") == Some("true");
    let above_is_air = is_air_state(above);
    Some((drag_down, above_is_air))
}

/// Balaye la boîte inclusive `[min, max]` et applique chaque colonne de bulles
/// rencontrée (ordre x, y, z comme `Entity.checkInsideBlocks`). Renvoie `true`
/// si au moins une case a demandé `resetFallDistance()`.
pub fn apply_columns_in_box(
    world: &World,
    min: (i32, i32, i32),
    max: (i32, i32, i32),
    velocity: &mut Vector3<f32>,
) -> bool {
    let mut reset_fall = false;
    for x in min.0..=max.0 {
        for y in min.1..=max.1 {
            for z in min.2..=max.2 {
                if let Some((drag_down, above_is_air)) = effect_at(world, x, y, z) {
                    if apply_entity_inside(drag_down, above_is_air, velocity) {
                        reset_fall = true;
                    }
                }
            }
        }
    }
    reset_fall
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{
        default_state, scheduled_tick as block_scheduled_tick, state_with,
    };
    use crate::world::chunk::{Chunk, BLOCK_STONE};
    use std::sync::{Arc, Mutex};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn empty_world() -> World {
        let mut world = World::with_seed(5);
        world
            .chunks
            .insert((0, 0), Arc::new(Mutex::new(Chunk::new(0, 0))));
        world
    }

    fn water_source() -> u16 {
        fluid_source_state(FluidKind::Water)
    }

    fn flowing_water() -> u16 {
        crate::world::fluid::fluid_state(FluidKind::Water, 1)
    }

    #[test]
    fn colonne_montee_sur_sable_des_ames() {
        data();
        let mut w = empty_world();
        let sand = id("soul_sand");
        let water = water_source();
        w.set_state_world_no_update(8, 299, 8, default_state(sand));
        w.set_state_world_no_update(8, 300, 8, water);
        w.set_state_world_no_update(8, 301, 8, water);
        w.set_state_world_no_update(8, 302, 8, water);
        // Le tick du sable remplit la colonne au-dessus.
        let dirty = tick_source(&mut w, (8, 299, 8));
        assert!(!dirty.is_empty());
        let up = bubble_column_state(false);
        for y in 300..=302 {
            let s = w.get_state_world(8, y, 8);
            assert!(is_bubble_column_state(s), "y={y} doit être une colonne");
            assert_eq!(property(s, "drag"), Some("false"), "sable → montée");
            assert_eq!(s, up);
        }
        // Au-dessus de l'eau : la colonne s'arrête.
        assert!(is_air_state(w.get_state_world(8, 303, 8)));

        // Eau qui coule (non source) : `canExistIn` faux, la case reste telle.
        let mut w2 = empty_world();
        w2.set_state_world_no_update(8, 300, 8, flowing_water());
        assert!(tick_source(&mut w2, (8, 299, 8)).is_empty());
        assert_eq!(w2.get_state_world(8, 300, 8), flowing_water());
    }

    #[test]
    fn colonne_descendante_sur_magma_et_drag_conserve() {
        data();
        let mut w = empty_world();
        let magma = id("magma_block");
        w.set_state_world_no_update(8, 299, 8, default_state(magma));
        w.set_state_world_no_update(8, 300, 8, water_source());
        w.set_state_world_no_update(8, 301, 8, water_source());

        // Tick de magma : `drag=true`.
        tick_source(&mut w, (8, 299, 8));
        assert_eq!(property(w.get_state_world(8, 300, 8), "drag"), Some("true"));
        assert_eq!(property(w.get_state_world(8, 301, 8), "drag"), Some("true"));

        // Tick d'une case de colonne : conserve l'état `bubble_column` du
        // dessous (`getColumnState` renvoie le bloc de bulles tel quel) et
        // propage ce `drag` vers le haut.
        w.set_state_world_no_update(8, 299, 8, bubble_column_state(false));
        w.set_state_world_no_update(8, 300, 8, bubble_column_state(true));
        w.set_state_world_no_update(8, 301, 8, water_source());
        let dirty = tick_bubble(&mut w, (8, 300, 8));
        assert!(!dirty.is_empty());
        assert_eq!(w.get_state_world(8, 300, 8), bubble_column_state(false));
        assert_eq!(w.get_state_world(8, 301, 8), bubble_column_state(false));
    }

    #[test]
    fn can_survive_et_support_perdu() {
        data();
        let mut w = empty_world();
        let col = bubble_column_state(false);
        w.set_state_world_no_update(8, 300, 8, col);
        assert!(!can_survive(&w, (8, 300, 8)), "sans support");
        w.set_state_world_no_update(8, 299, 8, default_state(id("soul_sand")));
        assert!(can_survive(&w, (8, 300, 8)));
        w.set_state_world_no_update(8, 299, 8, default_state(id("magma_block")));
        assert!(can_survive(&w, (8, 300, 8)));
        w.set_state_world_no_update(8, 299, 8, col);
        assert!(can_survive(&w, (8, 300, 8)));
        w.set_state_world_no_update(8, 299, 8, default_state(BLOCK_STONE));
        assert!(!can_survive(&w, (8, 300, 8)));

        // `neighbor_update` planifie un tick à 5 ticks quand le support est
        // perdu.
        let mut w2 = empty_world();
        w2.set_state_world_no_update(8, 300, 8, col);
        let block = block_of_state(col);
        assert!(w2.ticks.is_empty());
        neighbor_update(&mut w2, (8, 300, 8));
        assert_eq!(w2.ticks.len(), 1, "tick de vérification planifié");
        let _ = block;
    }

    #[test]
    fn voisinage_planifie_les_ticks_vanilla() {
        data();
        // Sable des âmes sous eau : planification à 20 ticks.
        let mut w = empty_world();
        let sand = id("soul_sand");
        w.set_state_world_no_update(8, 299, 8, default_state(sand));
        w.set_state_world_no_update(8, 300, 8, water_source());
        neighbor_update(&mut w, (8, 299, 8));
        assert_eq!(w.ticks.len(), 1, "tick d'âme sous eau");
        // Sans eau au-dessus : aucun tick.
        let mut w2 = empty_world();
        w2.set_state_world_no_update(8, 299, 8, default_state(sand));
        neighbor_update(&mut w2, (8, 299, 8));
        assert!(w2.ticks.is_empty());
        // Magma sous eau : planification aussi.
        let mut w3 = empty_world();
        let magma = id("magma_block");
        w3.set_state_world_no_update(8, 299, 8, default_state(magma));
        w3.set_state_world_no_update(8, 300, 8, water_source());
        neighbor_update(&mut w3, (8, 299, 8));
        assert_eq!(w3.ticks.len(), 1);
        // `onPlace` planifie toujours (même sans eau).
        let mut w4 = empty_world();
        w4.set_state_world_no_update(8, 299, 8, default_state(sand));
        on_place(&mut w4, (8, 299, 8), sand);
        assert_eq!(w4.ticks.len(), 1);
    }

    #[test]
    fn colonne_de_bulles_dispatch_et_tick_planifie() {
        data();
        let mut w = empty_world();
        let sand = id("soul_sand");
        w.set_state_world_no_update(8, 299, 8, default_state(sand));
        w.set_state_world_no_update(8, 300, 8, water_source());
        assert_eq!(
            crate::world::block::random_tick_dispatch(water_source()),
            crate::world::block::RandomTickKind::None
        );
        // Scheduled tick via le registre de blocs.
        let dirty = block_scheduled_tick(&mut w, (8, 299, 8), sand);
        assert!(!dirty.is_empty());
        assert!(is_bubble_column_state(w.get_state_world(8, 300, 8)));
    }

    #[test]
    fn effets_entite_vanilla() {
        // Au-dessus, montée : min(1.8, vy + 0.1).
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        assert!(!on_above_bubble_col(false, &mut v));
        assert!((v.y - 0.1).abs() < 1e-6);
        v.y = 1.75;
        on_above_bubble_col(false, &mut v);
        assert!((v.y - 1.8).abs() < 1e-6);
        // Au-dessus, descente : max(-0.9, vy - 0.03).
        let mut v = Vector3::new(0.0, -0.88, 0.0);
        on_above_bubble_col(true, &mut v);
        assert!((v.y + 0.9).abs() < 1e-6);
        // À l'intérieur, montée : min(0.7, vy + 0.06), reset chute.
        let mut v = Vector3::new(0.0, 0.65, 0.0);
        assert!(on_inside_bubble_column(false, &mut v));
        assert!((v.y - 0.7).abs() < 1e-6);
        // À l'intérieur, descente : max(-0.3, vy - 0.03).
        let mut v = Vector3::new(0.0, -0.29, 0.0);
        assert!(on_inside_bubble_column(true, &mut v));
        assert!((v.y + 0.3).abs() < 1e-6);
        // `apply_entity_inside` choisit selon l'air au-dessus.
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        assert!(apply_entity_inside(false, false, &mut v));
        assert!((v.y - 0.06).abs() < 1e-6);
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        assert!(!apply_entity_inside(false, true, &mut v));
        assert!((v.y - 0.1).abs() < 1e-6);
    }

    #[test]
    fn balayage_de_boite_applique_les_colonnes_et_reset_la_chute() {
        data();
        let mut w = empty_world();
        let col = bubble_column_state(false);
        w.set_state_world_no_update(8, 299, 8, water_source());
        w.set_state_world_no_update(8, 300, 8, col);
        // Au-dessus de la colonne = air → `onAboveBubbleCol` (+0.1).
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        let reset = apply_columns_in_box(&w, (8, 300, 8), (8, 300, 8), &mut v);
        assert!(!reset);
        assert!((v.y - 0.1).abs() < 1e-6);
        // Case de colonne avec eau au-dessus → intérieur (+0.06) + reset.
        w.set_state_world_no_update(8, 300, 8, col);
        w.set_state_world_no_update(8, 301, 8, col);
        w.set_state_world_no_update(8, 302, 8, water_source());
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        let reset = apply_columns_in_box(&w, (8, 301, 8), (8, 301, 8), &mut v);
        assert!(reset);
        assert!((v.y - 0.06).abs() < 1e-6);
        // Colonne descendante : drag=true.
        w.set_state_world_no_update(8, 301, 8, bubble_column_state(true));
        let mut v = Vector3::new(0.0, 0.0, 0.0);
        apply_columns_in_box(&w, (8, 301, 8), (8, 301, 8), &mut v);
        assert!((v.y + 0.03).abs() < 1e-6);
    }

    #[test]
    fn etat_bubble_column_proprietes() {
        data();
        let up = bubble_column_state(false);
        let down = bubble_column_state(true);
        assert_eq!(property(up, "drag"), Some("false"));
        assert_eq!(property(down, "drag"), Some("true"));
        assert_ne!(up, down);
        // `state_with` cohérent.
        let block = id("bubble_column");
        assert!(state_with(block, &[("drag", "true")]).is_some());
        assert_eq!(is_water_or_bubble_state(up), true);
        assert_eq!(is_water_or_bubble_state(water_source()), true);
        assert_eq!(is_water_or_bubble_state(default_state(BLOCK_STONE)), false);
    }
}
