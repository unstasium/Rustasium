// world/block/dripstone.rs — Pointe de dripstone (Vanilla
// `PointedDripstoneBlock` + `DripstoneBlock`, 1.20.1).
//
// Port fidèle de `PointedDripstoneBlock` (propriétés `vertical_direction`,
// `thickness` ∈ {tip_merge, tip, frustum, middle, base}, `waterlogged`) :
//   - `randomTick` : `maybeTransferFluid(random.nextFloat())` puis tirage
//     `random.nextFloat() < 0.011377778F` sur un sommet de stalactite
//     (`isStalactiteStartPos`) → `growStalactiteOrStalagmiteIfPossible` :
//       · `canGrow` exige `dripstone_block` au-dessus + eau **source** deux
//         cases au-dessus ;
//       · recherche de la pointe (`findTip`, 7 blocs max) ;
//       · `canDrip(tip)` et `canTipGrow` puis tirage `nextBoolean()` :
//         `grow(DOWN)` (prolonge la stalactite, ou fusionne deux pointes) ou
//         `growStalagmiteBelow` (descend jusqu'à 10 blocs à travers les
//         espaces `canDripThrough` pour poser une stalagmite sur un sol, ou
//         prolonger/fusionner une stalagmite existante) ;
//   - transfert de fluide (`maybeTransferFluid`) : eau 17,578125 %, lave
//     5,859375 % ; au-dessus d'une stalactite (`getFluidAboveStalactite` :
//     bloc non-pointed au-dessus de la chaîne, fluide de la case au-dessus,
//     ou eau si cette case est du `mud` hors Nether) :
//       · si `mud` + eau → `clay` (avec `Block.pushEntitiesUp`) ;
//       · sinon chaudron recevable sous la pointe (`canDripThrough`,
//         11 blocs) → tick planifié du chaudron à `50 + (tipY - cauldronY)` ;
//   - `tick` planifié (`scheduled_tick`) : stalagmite non supportée →
//     suppression ; sinon `spawnFallingStalactite` : chaque bloc de la
//     stalactite devient une entité `FallingBlock` (state conservé sans
//     waterlogged, source remplacée par de l'eau source si waterlogged, sinon
//     air), seule la pointe (`tip`/`tip_merge`) blesse les entités avec
//     `perDistance = max(1 + startY - tipY, 6)` et `max = 40` ;
//   - `updateShape` approché par le hook de voisinage `neighbor_update` :
//     support absent → tick planifié (2 ticks pour une stalactite DOWN,
//     1 tick pour une stalagmite UP) ; sinon `calculateDripstoneThickness`
//     recalcule `thickness` (base/middle/frustum/tip/tip_merge) ;
//   - `getStateForPlacement` exposé par [`state_for_placement`] ;
//   - `canSurvive` : face du support (opposée à `vertical_direction`) pleine
//     ou pointe de même direction (`isFaceSturdy` via la forme de collision) ;
//   - dégâts de stalagmite : [`stalagmite_fall_damage`] =
//     `ceil(((fallDistance + 2) - 3) × 2)` (branché dans
//     `app::gameplay::update_environment`) ; dégâts de stalactite tombante :
//     [`FallingBlock::impact_damage`] appliqué par
//     `app::gameplay::update_falling_blocks` ;
//   - chaudron : `cauldron::scheduled_tick` (remplissage eau/lave par drip).
//
// Écarts documentés :
//   - pas de `hasScheduledTick` consulté dans `neighbor_update` (le
//     planificateur déduplique déjà `(pos, bloc)` ; la garde Vanilla évite
//     seulement de recalculer l'épaisseur pendant l'attente, sans effet
//     observable ici car on ne modifie l'état que si l'épaisseur change) ;
//   - pas d'item lâché par `destroyBlock` d'une stalagmite non supportée (le
//     monde ne porte pas les drops ; `onBrokenAfterFall`/drop d'atterrissage
//     passent par le système d'items de l'app) ; les `levelEvent` 1504
//     (goutte), 1045 (chute brisée), 1046/1047 (chaudron) sont émis via la
//     file `DispenserLevelEvent` drainée par l'app ;
//   - `animateTick` est porté par `render::particles_ambient` (gouttes
//     `DRIPPING_DRIPSTONE_WATER`/`_LAVA`, `drip_fluid_source`) ; les enfants
//     `FALLING_DRIPSTONE_*`/`LANDING_*` et le son local d'impact sont portés
//     par le tick de `ParticleSystem` (`DripParticle`, collision de
//     `Particle.move` comprise) ; `PointedDripstoneBlock.onProjectileHit`
//     (trident rapide `> 0.6` + `mayInteract` → bloc détruit, chute d'item
//     gérée par l'app) est porté par `world::projectile_hit` ;
//   - le tick planifié est dispatché par `world::block::scheduled_tick` ;
//     les chaudrons reçoivent leur tick via `cauldron::scheduled_tick` ;
//   - `world::fluid::sim::on_neighbor_changed` appelle
//     `block::block_neighbor_update` (hook minimal) pour déclencher
//     `neighbor_update` sur les blocs concernés.
use crate::entity::{rand01, rand_int};
use crate::world::block::cauldron;
use crate::world::block::{
    block_of_state, default_state, edit_world, is_air_state, is_installed, property,
    state_with_over,
};
use crate::world::chunk::{Face, BLOCK_AIR};
use crate::world::fluid::{
    fluid_of_state, fluid_of_state_or_waterlogged, fluid_source_state, is_waterlogged,
    state_is_source, FluidKind,
};
use crate::world::gen::dimension::Dimension;
use crate::world::tick::{Pos, TickPriority};
use crate::world::world::{ChunkKey, World};

pub const MAX_SEARCH_LENGTH_WHEN_CHECKING_DRIP_TYPE: i32 = 11;
pub const DELAY_BEFORE_FALLING: u32 = 2;
pub const WATER_TRANSFER_PROBABILITY_PER_RANDOM_TICK: f32 = 0.17578125;
pub const LAVA_TRANSFER_PROBABILITY_PER_RANDOM_TICK: f32 = 0.05859375;
pub const GROWTH_PROBABILITY_PER_RANDOM_TICK: f32 = 0.011377778;
pub const MAX_GROWTH_LENGTH: i32 = 7;
pub const MAX_STALAGMITE_SEARCH_RANGE_WHEN_GROWING: i32 = 10;
pub const MAX_STALACTITE_HEIGHT_FOR_DAMAGE_CALCULATION: i32 = 6;
pub const STALACTITE_MAX_DAMAGE: i32 = 40;

const THICKNESSES: [&str; 5] = ["tip_merge", "tip", "frustum", "middle", "base"];

fn pointed_id() -> u16 {
    crate::minecraft_data::id_by_name("pointed_dripstone").unwrap_or(u16::MAX)
}

/// Vrai si `block` est `pointed_dripstone`.
pub fn is_pointed_dripstone(block: u16) -> bool {
    is_installed()
        && block == pointed_id()
        && crate::minecraft_data::block_name(block) == "pointed_dripstone"
}

/// Pré-filtre par palette du passage de random ticks.
pub fn candidate_blocks() -> &'static [u16] {
    static BLOCKS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    if !is_installed() {
        return &[];
    }
    BLOCKS.get_or_init(|| {
        crate::minecraft_data::id_by_name("pointed_dripstone")
            .into_iter()
            .collect()
    })
}

fn direction_of(state: u16) -> &'static str {
    match property(state, "vertical_direction") {
        Some("down") => "down",
        _ => "up",
    }
}

fn opposite(direction: &str) -> &'static str {
    if direction == "up" {
        "down"
    } else {
        "up"
    }
}

fn step_y(direction: &str) -> i32 {
    if direction == "up" {
        1
    } else {
        -1
    }
}

fn thickness_of(state: u16) -> &'static str {
    property(state, "thickness").unwrap_or("tip")
}

fn is_pointed_with_direction(state: u16, direction: &str) -> bool {
    is_pointed_dripstone(block_of_state(state)) && direction_of(state) == direction
}

fn is_tip(state: u16, include_merge: bool) -> bool {
    if !is_pointed_dripstone(block_of_state(state)) {
        return false;
    }
    let t = thickness_of(state);
    t == "tip" || (include_merge && t == "tip_merge")
}

fn is_unmerged_tip_with_direction(state: u16, direction: &str) -> bool {
    is_tip(state, false) && direction_of(state) == direction
}

fn is_stalactite(state: u16) -> bool {
    is_pointed_with_direction(state, "down")
}

fn is_stalagmite(state: u16) -> bool {
    is_pointed_with_direction(state, "up")
}

/// `PointedDripstoneBlock.canDrip` : stalactite dont la pointe est TIP et non
/// waterlogged.
pub fn can_drip(state: u16) -> bool {
    is_stalactite(state) && thickness_of(state) == "tip" && !is_waterlogged(state)
}

fn is_stalactite_start_pos(world: &World, pos: Pos, state: u16) -> bool {
    is_stalactite(state)
        && !is_pointed_dripstone(block_of_state(world.get_state_world(pos.0, pos.1 + 1, pos.2)))
}

fn outside_build_height(world: &World, y: i32) -> bool {
    let min_y = world.dimension.min_y();
    let max_y = min_y + world.dimension.height();
    y < min_y || y >= max_y
}

/// `BlockState.isFaceSturdy` (SupportType.FULL) via la forme de collision.
/// `amethyst::is_face_sturdy` porte l'implémentation partagée.
fn is_face_sturdy(state: u16, face: Face) -> bool {
    super::amethyst::is_face_sturdy(state, face)
}

fn dir_face(direction: &str) -> Face {
    if direction == "down" {
        Face::Down
    } else {
        Face::Up
    }
}

/// `PointedDripstoneBlock.isValidPointedDripstonePlacement`.
pub fn is_valid_placement(world: &World, pos: Pos, direction: &str) -> bool {
    let dy = -step_y(direction);
    let support = (pos.0, pos.1 + dy, pos.2);
    let support_state = world.get_state_world(support.0, support.1, support.2);
    is_face_sturdy(support_state, dir_face(direction))
        || is_pointed_with_direction(support_state, direction)
}

/// `PointedDripstoneBlock.canSurvive`.
pub fn can_survive(world: &World, pos: Pos, state: u16) -> bool {
    if !is_pointed_dripstone(block_of_state(state)) {
        return false;
    }
    is_valid_placement(world, pos, direction_of(state))
}

/// `PointedDripstoneBlock.calculateTipDirection`.
fn calculate_tip_direction(world: &World, pos: Pos, direction: &str) -> Option<&'static str> {
    let canonical = |d: &str| if d == "down" { "down" } else { "up" };
    if is_valid_placement(world, pos, direction) {
        Some(canonical(direction))
    } else if is_valid_placement(world, pos, opposite(direction)) {
        Some(canonical(opposite(direction)))
    } else {
        None
    }
}

/// `PointedDripstoneBlock.calculateDripstoneThickness`.
fn calculate_dripstone_thickness(
    world: &World,
    pos: Pos,
    direction: &str,
    merge_tip: bool,
) -> &'static str {
    let opp = opposite(direction);
    let step = step_y(direction);
    let nb = world.get_state_world(pos.0, pos.1 + step, pos.2);
    if is_pointed_with_direction(nb, opp) {
        if !merge_tip && thickness_of(nb) != "tip_merge" {
            "tip"
        } else {
            "tip_merge"
        }
    } else if !is_pointed_with_direction(nb, direction) {
        "tip"
    } else {
        let t = thickness_of(nb);
        if t != "tip" && t != "tip_merge" {
            let other = world.get_state_world(pos.0, pos.1 - step, pos.2);
            if !is_pointed_with_direction(other, direction) {
                "base"
            } else {
                "middle"
            }
        } else {
            "frustum"
        }
    }
}

/// `PointedDripstoneBlock.getStateForPlacement` : direction préférée
/// (`getNearestLookingVerticalDirection().getOpposite()` en Vanilla), repli
/// sur l'opposée ; `secondary_use = true` force TIP au lieu de TIP_MERGE.
pub fn state_for_placement(
    world: &World,
    pos: Pos,
    preferred_direction: &str,
    secondary_use: bool,
) -> Option<u16> {
    let direction = calculate_tip_direction(world, pos, preferred_direction)?;
    let thickness = calculate_dripstone_thickness(world, pos, direction, !secondary_use);
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    let waterlogged = fluid_of_state_or_waterlogged(current) == Some(FluidKind::Water);
    let thickness = THICKNESSES
        .iter()
        .find(|t| **t == thickness)
        .copied()
        .unwrap_or("tip");
    crate::world::block::state_with(
        pointed_id(),
        &[
            ("vertical_direction", direction),
            ("thickness", thickness),
            ("waterlogged", if waterlogged { "true" } else { "false" }),
        ],
    )
}

/// Hook de voisinage (`updateShape` de `PointedDripstoneBlock`) : recale
/// l'épaisseur ou planifie la chute / suppression si le support a disparu.
pub fn neighbor_update(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_pointed_dripstone(block_of_state(state)) {
        return dirty;
    }
    if !can_survive(world, pos, state) {
        let direction = direction_of(state);
        let delay = if direction == "down" {
            DELAY_BEFORE_FALLING
        } else {
            1
        };
        world.schedule_block_tick(
            pos,
            block_of_state(state),
            delay,
            TickPriority::Normal,
        );
        return dirty;
    }
    let direction = direction_of(state);
    let merge_tip = thickness_of(state) == "tip_merge";
    let new_thickness = calculate_dripstone_thickness(world, pos, direction, merge_tip);
    if new_thickness != thickness_of(state) {
        if let Some(next) = state_with_over(state, &[("thickness", new_thickness)]) {
            edit_world(world, pos, next, &mut dirty);
        }
    }
    dirty
}

/// `PointedDripstoneBlock.canTipGrow`.
fn can_tip_grow(world: &World, pos: Pos, state: u16) -> bool {
    let direction = direction_of(state);
    let target = (pos.0, pos.1 + step_y(direction), pos.2);
    let target_state = world.get_state_world(target.0, target.1, target.2);
    if fluid_of_state_or_waterlogged(target_state).is_some() {
        return false;
    }
    is_air_state(target_state)
        || is_unmerged_tip_with_direction(target_state, opposite(direction))
}

fn is_water_at(world: &World, pos: Pos) -> bool {
    fluid_of_state_or_waterlogged(world.get_state_world(pos.0, pos.1, pos.2))
        == Some(FluidKind::Water)
}

/// `PointedDripstoneBlock.canDripThrough` : air, pas de fluide, et la forme de
/// collision ne recouvre pas le prisme central 4×16×4 (`REQUIRED_SPACE...`).
pub fn can_drip_through(world: &World, pos: Pos, state: u16) -> bool {
    if is_air_state(state) {
        return true;
    }
    if fluid_of_state_or_waterlogged(state).is_some() {
        return false;
    }
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    // REQUIRED_SPACE_TO_DRIP_THROUGH_NON_SOLID_BLOCK : [6/16,0,6/16]..[10/16,1,10/16]
    let req = [6.0 / 16.0, 0.0, 6.0 / 16.0, 10.0 / 16.0, 1.0, 10.0 / 16.0];
    let eps = 1.0e-5;
    let intersects = boxes.iter().any(|b| {
        b[0] < req[3] - eps
            && b[3] > req[0] + eps
            && b[1] < req[4] - eps
            && b[4] > req[1] + eps
            && b[2] < req[5] - eps
            && b[5] > req[2] + eps
    });
    !intersects
}

fn find_block_vertical<F, G>(
    world: &World,
    start: Pos,
    dy: i32,
    allowed: F,
    terminal: G,
    max_length: i32,
) -> Option<Pos>
where
    F: Fn(&World, Pos, u16) -> bool,
    G: Fn(u16) -> bool,
{
    let mut cursor = start;
    for _ in 1..max_length {
        cursor.1 += dy;
        let state = world.get_state_world(cursor.0, cursor.1, cursor.2);
        if terminal(state) {
            return Some(cursor);
        }
        if outside_build_height(world, cursor.1) || !allowed(world, cursor, state) {
            return None;
        }
    }
    None
}

fn find_tip(
    world: &World,
    pos: Pos,
    state: u16,
    max_length: i32,
    include_merge: bool,
) -> Option<Pos> {
    if is_tip(state, include_merge) {
        return Some(pos);
    }
    let direction = direction_of(state);
    let dy = step_y(direction);
    find_block_vertical(
        world,
        pos,
        dy,
        |_, _, s| is_pointed_with_direction(s, direction),
        |s| is_tip(s, include_merge),
        max_length,
    )
}

fn find_root_block(
    world: &World,
    pos: Pos,
    state: u16,
    max_length: i32,
) -> Option<Pos> {
    let direction = direction_of(state);
    let dy = -step_y(direction);
    find_block_vertical(
        world,
        pos,
        dy,
        |_, _, s| is_pointed_with_direction(s, direction),
        |s| !is_pointed_dripstone(block_of_state(s)),
        max_length,
    )
}

struct FluidInfo {
    pos: Pos,
    fluid: Option<FluidKind>,
    source_state: u16,
}

fn get_fluid_above_stalactite(
    world: &World,
    pos: Pos,
    state: u16,
) -> Option<FluidInfo> {
    if !is_stalactite(state) {
        return None;
    }
    let root = find_root_block(world, pos, state, MAX_SEARCH_LENGTH_WHEN_CHECKING_DRIP_TYPE)?;
    let info_pos = (root.0, root.1 + 1, root.2);
    let source_state = world.get_state_world(info_pos.0, info_pos.1, info_pos.2);
    let fluid = if crate::minecraft_data::block_name(block_of_state(source_state)) == "mud"
        && world.dimension != Dimension::Nether
    {
        Some(FluidKind::Water)
    } else {
        fluid_of_state_or_waterlogged(source_state)
    };
    Some(FluidInfo {
        pos: info_pos,
        fluid,
        source_state,
    })
}

/// `PointedDripstoneBlock.getFluidAboveStalactite` exposé pour
/// `animateTick` (`DRIPPING_DRIPSTONE_WATER`/`_LAVA`) : `None` si le bloc
/// n'est pas une stalactite ou n'a pas de racine ; `Some(fluid)` où `fluid`
/// vaut `None` pour l'absence de fluide (le Nether retombe alors sur la lave
/// via `getDripFluid`, hors Nether sur l'eau).
pub fn drip_fluid_source(world: &World, pos: Pos, state: u16) -> Option<Option<FluidKind>> {
    get_fluid_above_stalactite(world, pos, state).map(|info| info.fluid)
}

/// `PointedDripstoneBlock.findStalactiteTipAboveCauldron`.
pub fn find_stalactite_tip_above_cauldron(world: &World, cauldron_pos: Pos) -> Option<Pos> {
    find_block_vertical(
        world,
        cauldron_pos,
        1,
        |w, p, s| can_drip_through(w, p, s),
        can_drip,
        MAX_SEARCH_LENGTH_WHEN_CHECKING_DRIP_TYPE,
    )
}

/// `PointedDripstoneBlock.getCauldronFillFluidType`.
pub fn get_cauldron_fill_fluid_type(world: &World, tip_pos: Pos) -> Option<FluidKind> {
    let state = world.get_state_world(tip_pos.0, tip_pos.1, tip_pos.2);
    get_fluid_above_stalactite(world, tip_pos, state)
        .and_then(|info| info.fluid)
        .filter(|f| matches!(f, FluidKind::Water | FluidKind::Lava))
}

fn find_fillable_cauldron_below_stalactite_tip(
    world: &World,
    tip_pos: Pos,
    fluid: FluidKind,
) -> Option<Pos> {
    find_block_vertical(
        world,
        tip_pos,
        -1,
        |w, p, s| can_drip_through(w, p, s),
        |s| cauldron::can_receive_stalactite_drip(s, fluid),
        MAX_SEARCH_LENGTH_WHEN_CHECKING_DRIP_TYPE,
    )
}

fn can_grow(above: u16, above2: u16) -> bool {
    crate::minecraft_data::block_name(block_of_state(above)) == "dripstone_block"
        && fluid_of_state(above2) == Some(FluidKind::Water)
        && state_is_source(above2)
}

fn create_dripstone(
    world: &mut World,
    pos: Pos,
    direction: &str,
    thickness: &str,
    dirty: &mut Vec<ChunkKey>,
) {
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    let waterlogged = fluid_of_state_or_waterlogged(current) == Some(FluidKind::Water);
    let state = crate::world::block::state_with(
        pointed_id(),
        &[
            ("vertical_direction", direction),
            ("thickness", thickness),
            ("waterlogged", if waterlogged { "true" } else { "false" }),
        ],
    );
    if let Some(state) = state {
        edit_world(world, pos, state, dirty);
    }
}

fn create_merged_tips(
    world: &mut World,
    state: u16,
    pos: Pos,
    dirty: &mut Vec<ChunkKey>,
) {
    let (down_pos, up_pos) = if direction_of(state) == "up" {
        ((pos.0, pos.1 + 1, pos.2), pos)
    } else {
        (pos, (pos.0, pos.1 - 1, pos.2))
    };
    create_dripstone(world, down_pos, "down", "tip_merge", dirty);
    create_dripstone(world, up_pos, "up", "tip_merge", dirty);
}

fn grow(world: &mut World, pos: Pos, direction: &str, dirty: &mut Vec<ChunkKey>) {
    let target = (pos.0, pos.1 + step_y(direction), pos.2);
    let target_state = world.get_state_world(target.0, target.1, target.2);
    if is_unmerged_tip_with_direction(target_state, opposite(direction)) {
        create_merged_tips(world, target_state, target, dirty);
    } else if is_air_state(target_state)
        || fluid_of_state(target_state) == Some(FluidKind::Water)
    {
        create_dripstone(world, target, direction, "tip", dirty);
    }
}

fn grow_stalagmite_below(world: &mut World, tip_pos: Pos, dirty: &mut Vec<ChunkKey>) {
    let mut cursor = tip_pos;
    for _ in 0..MAX_STALAGMITE_SEARCH_RANGE_WHEN_GROWING {
        cursor.1 -= 1;
        let state = world.get_state_world(cursor.0, cursor.1, cursor.2);
        if fluid_of_state_or_waterlogged(state).is_some() {
            return;
        }
        if is_unmerged_tip_with_direction(state, "up") && can_tip_grow(world, cursor, state) {
            grow(world, cursor, "up", dirty);
            return;
        }
        if is_valid_placement(world, cursor, "up") && !is_water_at(world, (cursor.0, cursor.1 - 1, cursor.2)) {
            grow(world, (cursor.0, cursor.1 - 1, cursor.2), "up", dirty);
            return;
        }
        if !can_drip_through(world, cursor, state) {
            return;
        }
    }
}

/// `PointedDripstoneBlock.growStalactiteOrStalagmiteIfPossible`
/// (Vanilla `@VisibleForTesting public static`).
pub fn grow_stalactite_or_stalagmite_if_possible(
    world: &mut World,
    pos: Pos,
    state: u16,
    rng: &mut u32,
    dirty: &mut Vec<ChunkKey>,
) {
    let above = world.get_state_world(pos.0, pos.1 + 1, pos.2);
    let above2 = world.get_state_world(pos.0, pos.1 + 2, pos.2);
    if !can_grow(above, above2) {
        return;
    }
    let Some(tip_pos) = find_tip(world, pos, state, MAX_GROWTH_LENGTH, false) else {
        return;
    };
    let tip_state = world.get_state_world(tip_pos.0, tip_pos.1, tip_pos.2);
    if can_drip(tip_state) && can_tip_grow(world, tip_pos, tip_state) {
        // `random.nextBoolean()` : true → stalactite, false → stalagmite.
        if rand_int(rng, 2) == 0 {
            grow(world, tip_pos, "down", dirty);
        } else {
            grow_stalagmite_below(world, tip_pos, dirty);
        }
    }
}

/// `PointedDripstoneBlock.maybeTransferFluid` (Vanilla `@VisibleForTesting
/// public static`) : transfert d'eau/lave vers l'argile ou un chaudron.
pub fn maybe_transfer_fluid(
    world: &mut World,
    pos: Pos,
    state: u16,
    roll: f32,
) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    // Garde Vanilla `!(roll > 0.17578125) || !(roll > 0.05859375)` : le bloc
    // n'est atteint que sous le seuil eau, puis chaque fluide a son seuil.
    if roll > WATER_TRANSFER_PROBABILITY_PER_RANDOM_TICK {
        return dirty;
    }
    if !is_stalactite_start_pos(world, pos, state) {
        return dirty;
    }
    let Some(info) = get_fluid_above_stalactite(world, pos, state) else {
        return dirty;
    };
    let Some(fluid) = info.fluid else {
        return dirty;
    };
    let threshold = match fluid {
        FluidKind::Water => WATER_TRANSFER_PROBABILITY_PER_RANDOM_TICK,
        FluidKind::Lava => LAVA_TRANSFER_PROBABILITY_PER_RANDOM_TICK,
    };
    if roll >= threshold {
        return dirty;
    }
    let Some(tip_pos) = find_tip(world, pos, state, MAX_SEARCH_LENGTH_WHEN_CHECKING_DRIP_TYPE, false)
    else {
        return dirty;
    };
    if crate::minecraft_data::block_name(block_of_state(info.source_state)) == "mud"
        && fluid == FluidKind::Water
        && world.dimension != Dimension::Nether
    {
        if let Some(clay) = crate::minecraft_data::id_by_name("clay") {
            let clay_state = default_state(clay);
            // `Block.pushEntitiesUp(sourceState, clay, level, pos)`.
            crate::world::block::push_entities_up(
                world,
                info.pos,
                info.source_state,
                clay_state,
            );
            edit_world(world, info.pos, clay_state, &mut dirty);
            // `PointedDripstoneBlock.maybeTransferFluid` : `gameEvent(BLOCK_CHANGE)`
            // au bloc source (mud → clay), puis `levelEvent(1504)` à la pointe
            // de la stalactite (goutte suspendue).
            crate::world::game_event::emit(
                world,
                crate::world::game_event::GameEvent::BlockChange,
                [
                    info.pos.0 as f64 + 0.5,
                    info.pos.1 as f64 + 0.5,
                    info.pos.2 as f64 + 0.5,
                ],
                crate::world::game_event::GameEventContext::new(false, Some(clay_state)),
            );
            crate::world::block_entity::dispenser::emit_dripstone_drip_event(
                world, tip_pos, false,
            );
        }
    } else if let Some(cauldron_pos) =
        find_fillable_cauldron_below_stalactite_tip(world, tip_pos, fluid)
    {
        // `levelEvent(1504, blockpos, 0)` avant la planification du chaudron.
        crate::world::block_entity::dispenser::emit_dripstone_drip_event(
            world,
            tip_pos,
            fluid == FluidKind::Lava,
        );
        let i = tip_pos.1 - cauldron_pos.1;
        let delay = (50 + i).max(0) as u32;
        let cauldron_state = world.get_state_world(cauldron_pos.0, cauldron_pos.1, cauldron_pos.2);
        world.schedule_block_tick(
            cauldron_pos,
            block_of_state(cauldron_state),
            delay,
            TickPriority::Normal,
        );
    }
    dirty
}

/// `PointedDripstoneBlock.randomTick`.
pub fn random_tick(world: &mut World, pos: Pos, rng: &mut u32) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_pointed_dripstone(block_of_state(state)) {
        return dirty;
    }
    let roll = rand01(rng);
    for key in maybe_transfer_fluid(world, pos, state, roll) {
        if !dirty.contains(&key) {
            dirty.push(key);
        }
    }
    if rand01(rng) < GROWTH_PROBABILITY_PER_RANDOM_TICK && is_stalactite_start_pos(world, pos, state) {
        grow_stalactite_or_stalagmite_if_possible(world, pos, state, rng, &mut dirty);
    }
    dirty
}

fn spawn_falling_stalactite(world: &mut World, pos: Pos, state: u16, dirty: &mut Vec<ChunkKey>) {
    use crate::entity::falling_block::{spawn_falling_block, FallingBlock};
    let start_y = pos.1;
    let mut cursor = pos;
    let mut blockstate = state;
    while is_stalactite(blockstate) {
        let falling_state =
            state_with_over(blockstate, &[("waterlogged", "false")]).unwrap_or(blockstate);
        let replacement = if is_waterlogged(blockstate) {
            fluid_source_state(FluidKind::Water)
        } else {
            BLOCK_AIR
        };
        edit_world(world, cursor, replacement, dirty);
        let mut entity =
            FallingBlock::from_state_block(falling_state, cursor.0, cursor.1, cursor.2);
        if is_tip(blockstate, true) {
            let i = (1 + start_y - cursor.1).max(MAX_STALACTITE_HEIGHT_FOR_DAMAGE_CALCULATION);
            entity.set_hurts_entities(i as f32, STALACTITE_MAX_DAMAGE);
            spawn_falling_block(entity);
            break;
        }
        spawn_falling_block(entity);
        cursor.1 -= 1;
        blockstate = world.get_state_world(cursor.0, cursor.1, cursor.2);
    }
}

/// `PointedDripstoneBlock.tick` servi par la phase de ticks planifiés de
/// [`World::tick`] (`world::block::scheduled_tick`).
pub fn scheduled_tick(world: &mut World, pos: Pos) -> Vec<ChunkKey> {
    let mut dirty: Vec<ChunkKey> = Vec::new();
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if !is_pointed_dripstone(block_of_state(state)) {
        return dirty;
    }
    if is_stalagmite(state) && !can_survive(world, pos, state) {
        // `PointedDripstoneBlock.tick` : `destroyBlock(pos, true)`.
        world.pending_piston_drops.push((pos, state));
        edit_world(world, pos, BLOCK_AIR, &mut dirty);
        return dirty;
    }
    spawn_falling_stalactite(world, pos, state, &mut dirty);
    dirty
}

/// `PointedDripstoneBlock.fallOn` pour une stalagmite (TIP_DIRECTION UP,
/// THICKNESS TIP) : `causeFallDamage(fallDistance + 2, 2, stalagmite)` →
/// `ceil((fallDistance + 2 − 3) × 2)`.
pub fn stalagmite_fall_damage(fall_distance: f32) -> i32 {
    crate::entity::health::fall_damage(fall_distance + 2.0, 2.0)
}

/// `PointedDripstoneBlock.fallOn` → `causeFallDamage(distance + 2, 2)` avec
/// `MobEffects.JUMP` (`amplifier + 1`) soustrait par
/// `LivingEntity.calculateFallDamage`.
pub fn stalagmite_fall_damage_with_jump_boost(fall_distance: f32, jump_boost: f32) -> i32 {
    crate::entity::health::fall_damage_with_jump_boost(
        fall_distance + 2.0,
        2.0,
        jump_boost,
    )
}

/// Vrai si l'état est une stalagmite qui blesse à la chute.
pub fn is_hurting_stalagmite(state: u16) -> bool {
    is_stalagmite(state) && thickness_of(state) == "tip"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::falling_block::{
        clear_falling_blocks, falling_block_count, take_falling_blocks,
    };
    use crate::world::block::{random_tick_dispatch, state_with, RandomTickKind};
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

    fn pointed(dir: &str, thickness: &str, waterlogged: bool) -> u16 {
        state_with(
            pointed_id(),
            &[
                ("vertical_direction", dir),
                ("thickness", thickness),
                ("waterlogged", if waterlogged { "true" } else { "false" }),
            ],
        )
        .unwrap()
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn thickness_at(world: &World, pos: Pos) -> &'static str {
        thickness_of(world.get_state_world(pos.0, pos.1, pos.2))
    }

    fn seed_boolean(want_zero: bool) -> u32 {
        for seed in 1..100_000u32 {
            let mut rng = seed;
            let v = rand_int(&mut rng, 2) == 0;
            if v == want_zero {
                return seed;
            }
        }
        panic!("aucune graine booléenne");
    }

    #[test]
    fn etat_par_defaut_dispatch_et_candidats() {
        data();
        let state = default_state(pointed_id());
        assert_eq!(property(state, "vertical_direction"), Some("up"));
        assert_eq!(property(state, "thickness"), Some("tip"));
        assert_eq!(property(state, "waterlogged"), Some("false"));
        assert!(is_pointed_dripstone(pointed_id()));
        assert!(candidate_blocks().contains(&pointed_id()));
        assert_eq!(
            random_tick_dispatch(state),
            RandomTickKind::World
        );
        // Une pointe waterlogged n'est pas `canDrip`.
        assert!(can_drip(pointed("down", "tip", false)));
        assert!(!can_drip(pointed("down", "tip", true)));
        assert!(!can_drip(pointed("down", "frustum", false)));
        assert!(!can_drip(pointed("up", "tip", false)));
    }

    #[test]
    fn survie_et_orientation_au_placement() {
        data();
        let mut world = empty_world(1);
        let stone = BLOCK_STONE;
        // Plafond en pierre y=303 : stalactite possible en dessous (dir down).
        world.set_block_world(8, 303, 8, stone);
        assert!(is_valid_placement(&world, (8, 302, 8), "down"));
        assert!(!is_valid_placement(&world, (8, 302, 8), "up"));
        let s = state_for_placement(&world, (8, 302, 8), "down", false).unwrap();
        assert_eq!(property(s, "vertical_direction"), Some("down"));
        assert_eq!(property(s, "thickness"), Some("tip"));
        assert_eq!(property(s, "waterlogged"), Some("false"));

        // Sol en pierre y=299 : stalagmite au-dessus (dir up).
        world.set_block_world(8, 299, 8, stone);
        assert!(is_valid_placement(&world, (8, 300, 8), "up"));
        assert!(!is_valid_placement(&world, (8, 300, 8), "down"));
        // Direction préférée down invalide → repli automatique sur up.
        let s = state_for_placement(&world, (8, 300, 8), "down", false).unwrap();
        assert_eq!(property(s, "vertical_direction"), Some("up"));
        // Dans l'eau : waterlogged=true.
        let mut world = empty_world(2);
        world.set_block_world(8, 299, 8, stone);
        world.set_state_world(8, 300, 8, fluid_source_state(FluidKind::Water));
        let s = state_for_placement(&world, (8, 300, 8), "up", false).unwrap();
        assert_eq!(property(s, "waterlogged"), Some("true"));
        // Aucun support : pas de placement.
        let world = empty_world(3);
        assert!(state_for_placement(&world, (8, 300, 8), "up", false).is_none());
    }

    #[test]
    fn chaine_epaisseurs_stalactite_et_stalagmite() {
        data();
        // Stalactite de 4 blocs sous plafond y=303 : y302 base, y301 middle,
        // y300 frustum, y299 tip.
        let mut world = empty_world(4);
        world.set_block_world(8, 303, 8, BLOCK_STONE);
        for y in [299, 300, 301, 302] {
            world.set_state_world(8, y, 8, pointed("down", "tip", false));
        }
        assert_eq!(thickness_at(&world, (8, 302, 8)), "base");
        assert_eq!(thickness_at(&world, (8, 301, 8)), "middle");
        assert_eq!(thickness_at(&world, (8, 300, 8)), "frustum");
        assert_eq!(thickness_at(&world, (8, 299, 8)), "tip");

        // Stalagmite de 4 blocs sur sol y=299 : y300 base, y301 middle,
        // y302 frustum, y303 tip.
        let mut world = empty_world(5);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        for y in [300, 301, 302, 303] {
            world.set_state_world(8, y, 8, pointed("up", "tip", false));
        }
        assert_eq!(thickness_at(&world, (8, 300, 8)), "base");
        assert_eq!(thickness_at(&world, (8, 301, 8)), "middle");
        assert_eq!(thickness_at(&world, (8, 302, 8)), "frustum");
        assert_eq!(thickness_at(&world, (8, 303, 8)), "tip");
    }

    #[test]
    fn fusion_de_pointes_opposees() {
        data();
        // Stalactite y300 sous dripstone_block y301 + eau source y302 ;
        // stalagmite y299 sur pierre y298.
        for zero in [true, false] {
            let mut world = empty_world(6);
            let mut dirty = Vec::new();
            world.set_block_world(8, 301, 8, id("dripstone_block"));
            world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
            world.set_block_world(8, 298, 8, BLOCK_STONE);
            world.set_state_world(8, 300, 8, pointed("down", "tip", false));
            world.set_state_world(8, 299, 8, pointed("up", "tip", false));
            let state = world.get_state_world(8, 300, 8);
            let mut rng = seed_boolean(zero);
            grow_stalactite_or_stalagmite_if_possible(
                &mut world,
                (8, 300, 8),
                state,
                &mut rng,
                &mut dirty,
            );
            assert_eq!(thickness_at(&world, (8, 300, 8)), "tip_merge");
            assert_eq!(property(world.get_state_world(8, 300, 8), "vertical_direction"), Some("down"));
            assert_eq!(thickness_at(&world, (8, 299, 8)), "tip_merge");
            assert_eq!(property(world.get_state_world(8, 299, 8), "vertical_direction"), Some("up"));
            assert_eq!(dirty, vec![(0, 0)]);
        }
    }

    #[test]
    fn croissance_stalactite_stalagmite_et_garde_fous() {
        data();
        // Branche stalactite (DOWN) : nouveau tip sous l'ancien (frustum).
        let mut world = empty_world(7);
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let state = world.get_state_world(8, 300, 8);
        let mut dirty = Vec::new();
        let mut rng = seed_boolean(true);
        grow_stalactite_or_stalagmite_if_possible(
            &mut world,
            (8, 300, 8),
            state,
            &mut rng,
            &mut dirty,
        );
        assert_eq!(
            block_of_state(world.get_state_world(8, 299, 8)),
            pointed_id()
        );
        assert_eq!(property(world.get_state_world(8, 299, 8), "vertical_direction"), Some("down"));
        assert_eq!(thickness_at(&world, (8, 299, 8)), "tip");
        assert_eq!(thickness_at(&world, (8, 300, 8)), "frustum");
        assert!(!dirty.is_empty());

        // Branche stalagmite (UP) : floor à y295 → pointe à y296.
        let mut world = empty_world(8);
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_block_world(8, 295, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let state = world.get_state_world(8, 300, 8);
        let mut dirty = Vec::new();
        let mut rng = seed_boolean(false);
        grow_stalactite_or_stalagmite_if_possible(
            &mut world,
            (8, 300, 8),
            state,
            &mut rng,
            &mut dirty,
        );
        assert_eq!(
            block_of_state(world.get_state_world(8, 296, 8)),
            pointed_id()
        );
        assert_eq!(property(world.get_state_world(8, 296, 8), "vertical_direction"), Some("up"));
        assert_eq!(thickness_at(&world, (8, 296, 8)), "tip");
        assert_eq!(thickness_at(&world, (8, 300, 8)), "tip", "stalactite inchangée");

        // Eau non source : pas de croissance.
        let mut world = empty_world(9);
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 302, 8, crate::world::fluid::fluid_state(FluidKind::Water, 1));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let state = world.get_state_world(8, 300, 8);
        let mut dirty = Vec::new();
        let mut rng = seed_boolean(true);
        grow_stalactite_or_stalagmite_if_possible(
            &mut world,
            (8, 300, 8),
            state,
            &mut rng,
            &mut dirty,
        );
        assert!(dirty.is_empty());
        assert_eq!(world.get_block_world(8, 299, 8), BLOCK_AIR);

        // `canTipGrow` refuse une cible dans l'eau (fluide non vide) : le
        // randomTick ne prolonge pas dans l'eau ; `createDripstone` sur de
        // l'eau pose en revanche `waterlogged=true` (chemin worldgen/fusion).
        let mut world = empty_world(10);
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(8, 299, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let state = world.get_state_world(8, 300, 8);
        assert!(!can_tip_grow(&world, (8, 300, 8), state));
        let mut dirty = Vec::new();
        let mut rng = seed_boolean(true);
        grow_stalactite_or_stalagmite_if_possible(
            &mut world,
            (8, 300, 8),
            state,
            &mut rng,
            &mut dirty,
        );
        assert!(dirty.is_empty());
        assert_eq!(
            block_of_state(world.get_state_world(8, 299, 8)),
            crate::world::chunk::BLOCK_WATER
        );
        // `createDripstone` dans l'eau : état waterlogged=true, eau remplacée.
        create_dripstone(&mut world, (8, 299, 8), "down", "tip", &mut dirty);
        let target = world.get_state_world(8, 299, 8);
        assert_eq!(block_of_state(target), pointed_id());
        assert_eq!(property(target, "waterlogged"), Some("true"));

        // `random_tick` réel finit par faire croître la stalactite.
        let mut world = empty_world(11);
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let mut rng = 0x1234_5678u32;
        let mut grew = false;
        for _ in 0..4000 {
            if block_of_state(world.get_state_world(8, 299, 8)) == pointed_id() {
                grew = true;
                break;
            }
            let _ = random_tick(&mut world, (8, 300, 8), &mut rng);
        }
        assert!(grew, "randomTick doit finir par prolonger la stalactite");
    }

    #[test]
    fn chute_stalactite_et_stalagmite_non_supportee() {
        data();
        clear_falling_blocks();
        let mut world = empty_world(12);
        world.random_tick_speed = 0;
        world.set_block_world(8, 303, 8, BLOCK_STONE);
        world.set_state_world(8, 302, 8, pointed("down", "tip", false));
        world.set_state_world(8, 301, 8, pointed("down", "tip", false));
        assert_eq!(thickness_at(&world, (8, 302, 8)), "frustum");
        assert_eq!(thickness_at(&world, (8, 301, 8)), "tip");
        // Retrait du plafond : tick planifié à 2 ticks sur y302.
        world.set_block_world(8, 303, 8, BLOCK_AIR);
        assert!(!world.ticks.is_empty(), "chute planifiée");
        world.tick();
        assert_eq!(
            block_of_state(world.get_state_world(8, 302, 8)),
            pointed_id(),
            "pas encore servi (délai 2)"
        );
        world.tick();
        assert_eq!(world.get_block_world(8, 302, 8), BLOCK_AIR);
        assert_eq!(world.get_block_world(8, 301, 8), BLOCK_AIR);
        assert_eq!(falling_block_count(), 2, "2 entités tombantes");
        let list = take_falling_blocks();
        assert_eq!(block_of_state(list[0].block_state), pointed_id());
        assert_eq!(property(list[0].block_state, "thickness"), Some("frustum"));
        assert!(!list[0].hurts_entities);
        assert_eq!(property(list[1].block_state, "thickness"), Some("tip"));
        assert!(list[1].hurts_entities);
        assert_eq!(list[1].fall_damage_per_distance, 6.0);
        assert_eq!(list[1].fall_damage_max, 40);

        // Stalagmite non supportée : supprimée au tick (délai 1).
        clear_falling_blocks();
        let mut world = empty_world(13);
        world.random_tick_speed = 0;
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, pointed("up", "tip", false));
        let stalagmite = world.get_state_world(8, 300, 8);
        world.set_block_world(8, 299, 8, BLOCK_AIR);
        world.tick();
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
        assert_eq!(falling_block_count(), 0);
        assert!(
            world
                .take_piston_drops()
                .iter()
                .any(|&(p, s)| p == (8, 300, 8) && s == stalagmite),
            "stalagmite non supportée : butin en file"
        );
        // Stalagmite supportée : le tick planifié ne fait rien.
        let mut world = empty_world(14);
        world.set_block_world(8, 299, 8, BLOCK_STONE);
        world.set_state_world(8, 300, 8, pointed("up", "tip", false));
        let dirty = scheduled_tick(&mut world, (8, 300, 8));
        assert!(dirty.is_empty());
        assert_eq!(
            block_of_state(world.get_state_world(8, 300, 8)),
            pointed_id()
        );
    }

    #[test]
    fn transfert_fluide_chaudron_et_argile() {
        data();
        // Eau source au-dessus d'un dripstone_block, stalactite dessous,
        // chaudron trois blocs sous la pointe.
        let mut world = empty_world(15);
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        world.set_block_world(8, 297, 8, id("cauldron"));
        let state = world.get_state_world(8, 300, 8);
        let dirty = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.1);
        assert!(dirty.is_empty());
        assert!(!world.ticks.is_empty(), "tick de chaudron planifié");
        let next = cauldron::scheduled_tick(&mut world, (8, 297, 8));
        assert_eq!(next, vec![(0, 0)]);
        let cauldron_state = world.get_state_world(8, 297, 8);
        assert_eq!(block_of_state(cauldron_state), id("water_cauldron"));
        assert_eq!(property(cauldron_state, "level"), Some("1"));
        // Une deuxième goutte passe le chaudron au niveau 2.
        cauldron::scheduled_tick(&mut world, (8, 297, 8));
        assert_eq!(
            property(world.get_state_world(8, 297, 8), "level"),
            Some("2")
        );

        // Lave source : seuil plus bas ; chaudron vide → lava_cauldron.
        let mut world = empty_world(16);
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Lava));
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        world.set_block_world(8, 297, 8, id("cauldron"));
        let state = world.get_state_world(8, 300, 8);
        // Le tick de fluide de la lave source (30 ticks) est déjà en file :
        // seule une planification de chaudron supplémentaire doit l'augmenter.
        let pending_before = world.ticks.len();
        let dirty = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.1);
        assert!(dirty.is_empty());
        assert_eq!(
            world.ticks.len(),
            pending_before,
            "roll 0.1 > seuil lave 0.0586 : aucun tick de chaudron planifié"
        );
        let dirty = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.05);
        assert!(dirty.is_empty());
        assert_eq!(
            world.ticks.len(),
            pending_before + 1,
            "tick de chaudron planifié"
        );
        cauldron::scheduled_tick(&mut world, (8, 297, 8));
        assert_eq!(
            block_of_state(world.get_state_world(8, 297, 8)),
            id("lava_cauldron")
        );

        // Mud : sourceState mud avec eau → clay (fidèle à
        // `getFluidAboveStalactite` : le bloc au-dessus du support).
        let mut world = empty_world(17);
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        world.set_block_world(8, 302, 8, id("mud"));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let state = world.get_state_world(8, 300, 8);
        let dirty = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.1);
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 302, 8), id("clay"));
    }

    /// Événements : mud → clay émet `GameEvent.BLOCK_CHANGE` au bloc source
    /// et `levelEvent(1504)` (goutte) à la pointe ; le transfert vers un
    /// chaudron émet aussi `1504` avec le fluide exact (eau/lave).
    #[test]
    fn transfert_fluide_emet_block_change_et_goutte_1504() {
        data();
        use crate::world::block_entity::dispenser::{
            clear_dispenser_level_events, take_dispenser_level_events,
            DispenserLevelEvent,
        };
        clear_dispenser_level_events();
        let mut world = empty_world(31);
        world.set_block_world(8, 301, 8, BLOCK_STONE);
        world.set_block_world(8, 302, 8, id("mud"));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        let state = world.get_state_world(8, 300, 8);
        world.vibration_log.clear();
        let dirty = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.1);
        assert_eq!(dirty, vec![(0, 0)]);
        assert_eq!(world.get_block_world(8, 302, 8), id("clay"));
        assert!(
            world.vibration_log.iter().any(|(_, ev, src)| {
                *ev == crate::world::game_event::GameEvent::BlockChange
                    && src[0].floor() as i32 == 8
                    && src[1].floor() as i32 == 302
                    && src[2].floor() as i32 == 8
            }),
            "mud → clay : BLOCK_CHANGE au bloc source"
        );
        let events = take_dispenser_level_events();
        assert!(
            events.contains(&DispenserLevelEvent::DripstoneDrip {
                pos: (8, 300, 8),
                lava: false,
            }),
            "1504 à la pointe : {events:?}"
        );

        // Eau vers chaudron : 1504 eau à la pointe et tick du chaudron planifié.
        clear_dispenser_level_events();
        let mut world = empty_world(32);
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Water));
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        world.set_block_world(8, 297, 8, id("cauldron"));
        let state = world.get_state_world(8, 300, 8);
        let _ = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.1);
        assert!(take_dispenser_level_events().contains(
            &DispenserLevelEvent::DripstoneDrip {
                pos: (8, 300, 8),
                lava: false,
            }
        ));

        // Lave vers chaudron : 1504 avec `lava = true`.
        clear_dispenser_level_events();
        let mut world = empty_world(33);
        world.set_state_world(8, 302, 8, fluid_source_state(FluidKind::Lava));
        world.set_block_world(8, 301, 8, id("dripstone_block"));
        world.set_state_world(8, 300, 8, pointed("down", "tip", false));
        world.set_block_world(8, 297, 8, id("cauldron"));
        let state = world.get_state_world(8, 300, 8);
        let _ = maybe_transfer_fluid(&mut world, (8, 300, 8), state, 0.05);
        assert!(take_dispenser_level_events().contains(
            &DispenserLevelEvent::DripstoneDrip {
                pos: (8, 300, 8),
                lava: true,
            }
        ));
    }

    #[test]
    fn degats_stalagmite_et_impact_stalactite() {
        data();
        // fallOn : ceil(((distance + 2) - 3) * 2).
        assert_eq!(stalagmite_fall_damage(0.5), 0);
        assert_eq!(stalagmite_fall_damage(1.0), 0);
        assert_eq!(stalagmite_fall_damage(1.5), 1);
        assert_eq!(stalagmite_fall_damage(2.0), 2);
        assert_eq!(stalagmite_fall_damage(4.0), 6);
        // Impact de stalactite : ceil(fallDistance - 1) × perDistance,
        // plafonné à fallDamageMax.
        let mut fb = crate::entity::falling_block::FallingBlock::from_state_block(
            pointed("down", "tip", false),
            8,
            310,
            8,
        );
        fb.set_hurts_entities(6.0, 40);
        fb.fall_distance = 3.2;
        assert_eq!(fb.impact_damage(), 18.0);
        fb.fall_distance = 20.0;
        assert_eq!(fb.impact_damage(), 40.0);
        fb.fall_distance = 0.5;
        assert_eq!(fb.impact_damage(), 0.0);
    }
}
