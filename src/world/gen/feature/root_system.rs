//! `RootSystemFeature` (1.20.1) : racines d'azalée des grottes luxuriantes
//! (`configured_feature/rooted_azalea_tree.json`).
//!
//! Port fidèle de `world/level/levelgen/feature/RootSystemFeature.java` :
//! recherche verticale de la position de l'arbre (`allowed_tree_position`),
//! espace requis, génération de l'arbre inline (`azalea_tree`), colonne de
//! racines (`rooted_dirt`) dans `#azalea_root_replaceable` et racines
//! suspendues (`hanging_roots`) sous un plafond plein.

use super::super::block_predicate::Dir;
use super::super::rng::Rng;
use super::{place_inline, Pos, RootSystemConfig, WorldGenRegion};

fn is_air(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::world::block::is_air_state(region.get_state(pos.x, pos.y, pos.z))
}

fn is_water(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::minecraft_data::block_name(crate::world::block::block_of_state(region.get_state(
        pos.x, pos.y, pos.z,
    ))) == "water"
}

fn is_lava(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::minecraft_data::block_name(crate::world::block::block_of_state(region.get_state(
        pos.x, pos.y, pos.z,
    ))) == "lava"
}

fn is_solid(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::world::chunk::Chunk::is_solid(crate::world::block::block_of_state(
        region.get_state(pos.x, pos.y, pos.z),
    ))
}

/// `Block.isFaceFullSquare(state.getCollisionShape(...), face)` pour DOWN.
fn is_full_face_down(state: u16) -> bool {
    const EPS: f32 = 1.0e-6;
    crate::physics::collision::block_collision_boxes_for_state(state)
        .iter()
        .any(|b| b[0] <= EPS && b[3] >= 1.0 - EPS && b[2] <= EPS && b[5] >= 1.0 - EPS && b[1] <= EPS)
}

/// `RootSystemFeature.isAirOrWater`.
fn is_air_or_water(
    region: &WorldGenRegion,
    pos: Pos,
    height: i32,
    allowed_vertical_water: i32,
) -> bool {
    if is_air(region, pos) {
        true
    } else {
        height + 1 <= allowed_vertical_water && is_water(region, pos)
    }
}

fn has_space_for_tree(
    region: &WorldGenRegion,
    config: &RootSystemConfig,
    pos: Pos,
) -> bool {
    for i in 1..=config.required_vertical_space_for_tree {
        if !is_air_or_water(
            region,
            pos.above(i),
            i,
            config.allowed_vertical_water_for_tree,
        ) {
            return false;
        }
    }
    true
}

/// `RootSystemFeature.generateTreeAndRoots`.
fn generate_tree_and_roots(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &RootSystemConfig,
    origin: Pos,
) -> Option<Pos> {
    let mut cursor = origin;
    for i in 0..config.max_root_column_height {
        cursor = cursor.above(1);
        if config
            .allowed_tree_position
            .test(region, cursor.x, cursor.y, cursor.z)
            && has_space_for_tree(region, config, cursor)
        {
            let base = cursor.below();
            if is_lava(region, base) || !is_solid(region, base) {
                return None;
            }
            if place_inline(region, rng, cursor, &config.feature) {
                generate_roots_column(region, rng, config, origin, origin.y + i);
                return Some(cursor);
            }
        }
    }
    None
}

/// `RootSystemFeature.generateRootsColumn`.
fn generate_roots_column(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &RootSystemConfig,
    origin: Pos,
    max_y: i32,
) {
    for y in origin.y..max_y {
        generate_roots(region, rng, config, origin.x, y, origin.z);
    }
}

/// `RootSystemFeature.generateRoots`.
fn generate_roots(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &RootSystemConfig,
    x: i32,
    y: i32,
    z: i32,
) {
    for _ in 0..config.root_placement_attempts {
        let dx = rng.next_int_bounded(config.root_radius.max(1))
            - rng.next_int_bounded(config.root_radius.max(1));
        let dz = rng.next_int_bounded(config.root_radius.max(1))
            - rng.next_int_bounded(config.root_radius.max(1));
        let pos = Pos::new(x + dx, y, z + dz);
        let state = region.get_state(pos.x, pos.y, pos.z);
        if config
            .root_replaceable
            .contains(&crate::world::block::block_of_state(state))
        {
            let root = config.root_state_provider.get_state(rng, pos.x, pos.y, pos.z);
            region.set_state(pos.x, pos.y, pos.z, root);
        }
    }
}

/// `RootSystemFeature.generateHangingRoots`.
fn generate_hanging_roots(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &RootSystemConfig,
    origin: Pos,
) {
    for _ in 0..config.hanging_root_placement_attempts {
        let dx = rng.next_int_bounded(config.hanging_root_radius.max(1))
            - rng.next_int_bounded(config.hanging_root_radius.max(1));
        let dy = rng.next_int_bounded(config.hanging_root_vertical_span.max(1))
            - rng.next_int_bounded(config.hanging_root_vertical_span.max(1));
        let dz = rng.next_int_bounded(config.hanging_root_radius.max(1))
            - rng.next_int_bounded(config.hanging_root_radius.max(1));
        let pos = origin.offset(dx, dy, dz);
        if is_air(region, pos) {
            let state = config
                .hanging_root_state_provider
                .get_state(rng, pos.x, pos.y, pos.z);
            if is_full_face_down(region.get_state(pos.x, pos.y + 1, pos.z)) {
                region.set_state(pos.x, pos.y, pos.z, state);
            }
        }
    }
}

/// `RootSystemFeature.place`.
pub fn place_root_system(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &RootSystemConfig,
) -> bool {
    if !is_air(region, origin) {
        return false;
    }
    if let Some(tree_pos) = generate_tree_and_roots(region, rng, config, origin) {
        generate_hanging_roots(region, rng, config, tree_pos);
    }
    true
}
