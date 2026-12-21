//! Features de coraux (1.20.1) : `CoralTreeFeature`, `CoralClawFeature`,
//! `CoralMushroomFeature` et leur base `CoralFeature` (bloc de corail vivant
//! tiré de `#minecraft:coral_blocks`, plantes/fans de `#minecraft:corals`,
//! `#minecraft:wall_corals`, algues et `sea_pickle`).
//!
//! Port fidèle de `world/level/levelgen/feature/Coral*Feature.java` : l'ordre
//! des `Direction.Type.HORIZONTAL` (NORTH, EAST, SOUTH, WEST) et tous les
//! tirages du RNG (y compris les `nextFloat` de branches) sont conservés.

use super::super::rng::Rng;
use super::super::tags;
use super::{Pos, WorldGenRegion};
use crate::world::block::{block_of_state, default_state, state_properties, state_with};

/// `Direction.Type.HORIZONTAL` (ordre Java : NORTH, EAST, SOUTH, WEST).
const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

fn is_air(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::world::block::is_air_state(region.get_state(pos.x, pos.y, pos.z))
}

fn is_water(region: &WorldGenRegion, pos: Pos) -> bool {
    block_name(region, pos) == "water"
}

fn block_name(region: &WorldGenRegion, pos: Pos) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(region.get_state(pos.x, pos.y, pos.z)))
}

fn block_id(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name)
        .map(default_state)
        .unwrap_or(0)
}

fn pick_state(ids: &[u16], rng: &mut Rng) -> u16 {
    if ids.is_empty() {
        0
    } else {
        // `tags::tag_blocks` renvoie des **IDs de blocs** Prismarine ; les
        // écritures de `WorldGenRegion` attendent un **ID d'état** (les deux
        // espaces diffèrent dès que les blocs ont plusieurs états, ex. 688 =
        // `note_block` en état par défaut).
        default_state(ids[rng.next_int_bounded(ids.len() as i32) as usize])
    }
}

/// `CoralFeature.generate` : choisit un bloc de `#coral_blocks`.
fn random_coral_block(rng: &mut Rng) -> u16 {
    pick_state(&tags::tag_blocks("minecraft:coral_blocks"), rng)
}

/// `CoralFeature.generateCoralPiece`.
fn generate_coral_piece(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    state: u16,
) -> bool {
    let above = pos.above(1);
    let here = block_name(region, pos);
    let corals = tags::tag_blocks("minecraft:corals");
    let here_block = block_of_state(region.get_state(pos.x, pos.y, pos.z));
    if !(here == "water" || corals.contains(&here_block)) || !is_water(region, above) {
        return false;
    }
    region.set_state(pos.x, pos.y, pos.z, state);
    if rng.next_float() < 0.25 {
        let coral = pick_state(&corals, rng);
        if coral != 0 {
            region.set_state(above.x, above.y, above.z, coral);
        }
    } else if rng.next_float() < 0.05 {
        let pickles = rng.next_int_bounded(4) + 1;
        let value = pickles.to_string();
        let pickle = state_with(block_id("sea_pickle"), &[("pickles", value.as_str())])
            .unwrap_or_else(|| block_id("sea_pickle"));
        region.set_state(above.x, above.y, above.z, pickle);
    }

    for (dx, dz) in HORIZONTAL {
        if rng.next_float() < 0.2 {
            let side = pos.offset(dx, 0, dz);
            if is_water(region, side) {
                let wall = pick_state(&tags::tag_blocks("minecraft:wall_corals"), rng);
                if wall != 0 {
                    let facing = match (dx, dz) {
                        (0, -1) => "north",
                        (1, 0) => "east",
                        (0, 1) => "south",
                        _ => "west",
                    };
                    let state = if state_properties(wall).iter().any(|(k, _)| k == "facing") {
                        state_with(block_of_state(wall), &[("facing", facing)]).unwrap_or(wall)
                    } else {
                        wall
                    };
                    region.set_state(side.x, side.y, side.z, state);
                }
            }
        }
    }
    true
}

fn horizontal_random(rng: &mut Rng) -> (i32, i32) {
    HORIZONTAL[rng.next_int_bounded(4) as usize]
}

/// `Direction.rotateYClockwise` pour une horizontale.
fn clockwise(dir: (i32, i32)) -> (i32, i32) {
    match dir {
        (0, -1) => (1, 0),
        (1, 0) => (0, 1),
        (0, 1) => (-1, 0),
        _ => (0, -1),
    }
}

fn counter_clockwise(dir: (i32, i32)) -> (i32, i32) {
    match dir {
        (0, -1) => (-1, 0),
        (-1, 0) => (0, 1),
        (0, 1) => (1, 0),
        _ => (0, -1),
    }
}

/// `Util.shuffle` (Fisher-Yates Java).
fn shuffle<T>(list: &mut [T], rng: &mut Rng) {
    for i in (1..list.len()).rev() {
        let j = rng.next_int_bounded(i as i32 + 1) as usize;
        list.swap(i, j);
    }
}

/// `CoralTreeFeature.generateCoral`.
pub fn place_coral_tree(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    let state = random_coral_block(rng);
    if state == 0 {
        return false;
    }
    let mut cursor = origin;
    let height = rng.next_int_bounded(3) + 1;
    for _ in 0..height {
        if !generate_coral_piece(region, rng, cursor, state) {
            return true;
        }
        cursor = cursor.above(1);
    }
    let branch_base = cursor;
    let branches = rng.next_int_bounded(3) + 2;
    let mut dirs = HORIZONTAL;
    shuffle(&mut dirs, rng);
    for dir in dirs.iter().take(branches as usize) {
        let (dx, dz) = *dir;
        cursor = branch_base.offset(dx, 0, dz);
        let length = rng.next_int_bounded(5) + 2;
        let mut run = 0;
        for step in 0..length {
            if !generate_coral_piece(region, rng, cursor, state) {
                break;
            }
            run += 1;
            cursor = cursor.above(1);
            if step == 0 || (run >= 2 && rng.next_float() < 0.25) {
                cursor = cursor.offset(dx, 0, dz);
                run = 0;
            }
        }
    }
    true
}

/// `CoralClawFeature.generateCoral`.
pub fn place_coral_claw(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    let state = random_coral_block(rng);
    if state == 0 || !generate_coral_piece(region, rng, origin, state) {
        return false;
    }
    let main_dir = horizontal_random(rng);
    let directions = rng.next_int_bounded(2) + 2;
    let mut branches = [main_dir, clockwise(main_dir), counter_clockwise(main_dir)];
    shuffle(&mut branches, rng);
    for dir in branches.iter().take(directions as usize) {
        let mut cursor = origin.offset(dir.0, 0, dir.1);
        let length = rng.next_int_bounded(2) + 1;
        let (grow_dir, height) = if *dir == main_dir {
            (main_dir, rng.next_int_bounded(3) + 2)
        } else {
            cursor = cursor.above(1);
            let choices = [*dir, (0, 1)];
            let grow = choices[rng.next_int_bounded(2) as usize];
            (grow, rng.next_int_bounded(3) + 3)
        };
        for _ in 0..length {
            if !generate_coral_piece(region, rng, cursor, state) {
                break;
            }
            cursor = step_dir(cursor, grow_dir);
        }
        // `move($$11.getOpposite())` puis `move(UP)`.
        if grow_dir != (0, 1) {
            cursor = cursor.offset(-grow_dir.0, 0, -grow_dir.1);
        } else {
            cursor = cursor.below();
        }
        cursor = cursor.above(1);
        for _ in 0..height {
            cursor = cursor.offset(dir.0, 0, dir.1);
            if !generate_coral_piece(region, rng, cursor, state) {
                break;
            }
            if rng.next_float() < 0.25 {
                cursor = cursor.above(1);
            }
        }
    }
    true
}

fn step_dir(pos: Pos, dir: (i32, i32)) -> Pos {
    if dir == (0, 1) {
        pos.above(1)
    } else {
        pos.offset(dir.0, 0, dir.1)
    }
}

/// `CoralMushroomFeature.generateCoral`.
pub fn place_coral_mushroom(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    let state = random_coral_block(rng);
    if state == 0 {
        return false;
    }
    let size_x = rng.next_int_bounded(3) + 3;
    let size_y = rng.next_int_bounded(3) + 3;
    let size_z = rng.next_int_bounded(3) + 3;
    let down = rng.next_int_bounded(3) + 1;

    for dx in 0..=size_x {
        for dy in 0..=size_y {
            for dz in 0..=size_z {
                let p = origin.offset(dx, dy, dz).offset(0, -down, 0);
                let out_x = dx == 0 || dx == size_x;
                let out_y = dy == 0 || dy == size_y;
                let out_z = dz == 0 || dz == size_z;
                if !(out_x && out_y)
                    && !(out_z && out_y)
                    && !(out_x && out_z)
                    && (out_x || out_y || out_z)
                    && !(rng.next_float() < 0.1)
                {
                    generate_coral_piece(region, rng, p, state);
                }
            }
        }
    }
    true
}
