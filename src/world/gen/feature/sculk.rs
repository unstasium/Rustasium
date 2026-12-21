//! `SculkPatchFeature` (1.20.1) : patchs de sculk du deep dark
//! (`configured_feature/sculk_patch_deep_dark.json`,
//! `sculk_patch_ancient_city.json`).
//!
//! Port fidèle de `SculkPatchFeature` + `SculkSpreadManager` (curseurs de
//! charge, propagation, conversion en `sculk`, veines `sculk_vein`,
//! `sculk_catalyst` et `sculk_shrieker`). Les détails de rendu (sons/events
//! `3006`) ne sont pas simulés ; l'ordre des tirages RNG et des écritures de
//! blocs suit Java.

use super::super::block_predicate::Dir;
use super::super::rng::Rng;
use super::super::tags;
use super::{Pos, SculkPatchConfig, WorldGenRegion};
use crate::world::block::{block_of_state, default_state, property, state_properties, state_with};

const DIRECTIONS: [Dir; 6] = [
    Dir::Down,
    Dir::Up,
    Dir::North,
    Dir::South,
    Dir::West,
    Dir::East,
];

fn block_id(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name)
        .map(default_state)
        .unwrap_or(0)
}

fn name(state: u16) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(state))
}

fn is_air(state: u16) -> bool {
    crate::world::block::is_air_state(state)
}

fn is_water(state: u16) -> bool {
    name(state) == "water"
}

fn is_lava(state: u16) -> bool {
    name(state) == "lava"
}

fn is_sculk_spreadable(state: u16) -> bool {
    matches!(name(state), "sculk" | "sculk_vein")
}

fn get_state(region: &WorldGenRegion, pos: Pos) -> u16 {
    region.get_state(pos.x, pos.y, pos.z)
}

fn set_state(region: &mut WorldGenRegion, pos: Pos, state: u16) {
    region.set_state(pos.x, pos.y, pos.z, state);
}

/// `Block.isFaceFull(shape, face)` pour une boîte de collision pleine.
fn is_full_face(state: u16, face: Dir) -> bool {
    const EPS: f32 = 1.0e-6;
    crate::physics::collision::block_collision_boxes_for_state(state)
        .iter()
        .any(|b| {
            let full_x = b[0] <= EPS && b[3] >= 1.0 - EPS;
            let full_y = b[1] <= EPS && b[4] >= 1.0 - EPS;
            let full_z = b[2] <= EPS && b[5] >= 1.0 - EPS;
            let touching = match face {
                Dir::Up => b[4] >= 1.0 - EPS,
                Dir::Down => b[1] <= EPS,
                Dir::East => b[3] >= 1.0 - EPS,
                Dir::West => b[0] <= EPS,
                Dir::South => b[5] >= 1.0 - EPS,
                Dir::North => b[2] <= EPS,
            };
            let covers = match face {
                Dir::Up | Dir::Down => full_x && full_z,
                Dir::East | Dir::West => full_y && full_z,
                Dir::North | Dir::South => full_x && full_y,
            };
            touching && covers
        })
}

fn is_full_cube(state: u16) -> bool {
    const EPS: f32 = 1.0e-6;
    crate::physics::collision::block_collision_boxes_for_state(state)
        .iter()
        .any(|b| {
            b[0] <= EPS
                && b[3] >= 1.0 - EPS
                && b[1] <= EPS
                && b[4] >= 1.0 - EPS
                && b[2] <= EPS
                && b[5] >= 1.0 - EPS
        })
}

fn side_solid_full_square(region: &WorldGenRegion, pos: Pos, face: Dir) -> bool {
    is_full_face(get_state(region, pos), face)
}

// ─────────────────────────────────────────────────────────────────────────────
// MultifaceGrowthBlock / LichenGrower (sculk vein)
// ─────────────────────────────────────────────────────────────────────────────

fn has_direction(state: u16, direction: Dir) -> bool {
    state_properties(state)
        .iter()
        .any(|(k, v)| *k == face_name(direction) && v == "true")
}

fn has_any_direction(state: u16) -> bool {
    DIRECTIONS.iter().any(|d| has_direction(state, *d))
}

fn face_name(direction: Dir) -> &'static str {
    match direction {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
    }
}

/// `MultifaceGrowthBlock.canGrowWithDirection`.
fn can_grow_with_direction(region: &WorldGenRegion, state: u16, pos: Pos, direction: Dir) -> bool {
    if name(state) == "sculk_vein" && has_direction(state, direction) {
        return false;
    }
    let (dx, dy, dz) = direction.step();
    let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
    is_full_face(get_state(region, neighbor), direction.opposite())
}

/// `MultifaceGrowthBlock.withDirection`.
fn with_direction(
    region: &WorldGenRegion,
    state: u16,
    pos: Pos,
    direction: Dir,
) -> Option<u16> {
    if !can_grow_with_direction(region, state, pos, direction) {
        return None;
    }
    let mut base = if name(state) == "sculk_vein" {
        state
    } else if is_water(state) && property(state, "level").map(|l| l == "0").unwrap_or(true) {
        state_with(block_id("sculk_vein"), &[("waterlogged", "true")])
            .unwrap_or_else(|| block_id("sculk_vein"))
    } else {
        block_id("sculk_vein")
    };
    base = state_with(block_of_state(base), &[(face_name(direction), "true")]).unwrap_or(base);
    Some(base)
}

fn collect_directions(state: u16) -> Vec<Dir> {
    DIRECTIONS
        .iter()
        .copied()
        .filter(|d| has_direction(state, *d))
        .collect()
}

fn shuffle_directions(rng: &mut Rng) -> [Dir; 6] {
    let mut list = DIRECTIONS;
    for i in (1..list.len()).rev() {
        let j = rng.next_int_bounded(i as i32 + 1) as usize;
        list.swap(i, j);
    }
    list
}

/// `SculkVeinBlock.SculkVeinGrowChecker.canGrow(world, pos, growPos, face, state)`.
fn vein_can_grow_at(region: &WorldGenRegion, pos: Pos, grow_pos: Pos, face: Dir, state: u16) -> bool {
    let grow_name = name(state);
    if matches!(grow_name, "sculk" | "sculk_catalyst" | "moving_piston") {
        return false;
    }
    if manhattan(pos, grow_pos) == 2 {
        let (dx, dy, dz) = face.step();
        let support = Pos::new(pos.x - dx, pos.y - dy, pos.z - dz);
        if side_solid_full_square(region, support, face) {
            return false;
        }
    }
    if is_water(state) || is_lava(state) {
        if !is_water(state) {
            return false;
        }
    }
    if grow_name == "fire" || grow_name == "soul_fire" {
        return false;
    }
    tags::is_replaceable(block_of_state(state))
        || is_air(state)
        || grow_name == "sculk_vein"
        || is_water(state)
}

fn manhattan(a: Pos, b: Pos) -> i32 {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs()
}

#[derive(Clone, Copy)]
enum GrowType {
    SamePosition,
    SamePlane,
    WrapAround,
}

impl GrowType {
    fn target(self, pos: Pos, new_direction: Dir, old_direction: Dir) -> (Pos, Dir) {
        let (tx, ty, tz) = new_direction.step();
        let (fx, fy, fz) = old_direction.step();
        match self {
            GrowType::SamePosition => (pos, new_direction),
            GrowType::SamePlane => (Pos::new(pos.x + tx, pos.y + ty, pos.z + tz), old_direction),
            GrowType::WrapAround => (
                Pos::new(pos.x + tx + fx, pos.y + ty + fy, pos.z + tz + fz),
                new_direction.opposite(),
            ),
        }
    }
}

/// `LichenGrower.getGrowPos` (sans le tirage aléatoire).
fn get_grow_pos(
    region: &WorldGenRegion,
    state: u16,
    pos: Pos,
    old_direction: Dir,
    new_direction: Dir,
    grow_types: &[GrowType],
) -> Option<(Pos, Dir)> {
    if dir_axis(new_direction) == dir_axis(old_direction) {
        return None;
    }
    let is_vein = name(state) == "sculk_vein";
    if is_vein && !(has_direction(state, old_direction) && !has_direction(state, new_direction)) {
        return None;
    }
    for grow_type in grow_types {
        let (target, face) = grow_type.target(pos, new_direction, old_direction);
        let target_state = get_state(region, target);
        if vein_can_grow_at(region, pos, target, face, target_state)
            && can_grow_with_direction(region, target_state, target, face)
        {
            return Some((target, face));
        }
    }
    None
}

fn dir_axis(direction: Dir) -> u8 {
    match direction {
        Dir::Up | Dir::Down => 0,
        Dir::East | Dir::West => 1,
        Dir::North | Dir::South => 2,
    }
}

/// `LichenGrower.grow(state, world, pos, markForPostProcessing)` (toutes
/// directions, **sans** tirage aléatoire).
fn grow_all(region: &mut WorldGenRegion, state: u16, pos: Pos) -> bool {
    let grow_types = [
        GrowType::SamePosition,
        GrowType::SamePlane,
        GrowType::WrapAround,
    ];
    let mut placed = false;
    for old_dir in DIRECTIONS {
        let can_grow = name(state) != "sculk_vein" || has_direction(state, old_dir);
        if !can_grow {
            continue;
        }
        for new_dir in DIRECTIONS {
            if let Some((target, face)) =
                get_grow_pos(region, state, pos, old_dir, new_dir, &grow_types)
            {
                let target_state = get_state(region, target);
                if let Some(new_state) = with_direction(region, target_state, target, face) {
                    set_state(region, target, new_state);
                    placed = true;
                }
            }
        }
    }
    placed
}

/// `SculkVeinBlock.spreadAtSamePosition`.
fn vein_spread_at_same_position(region: &mut WorldGenRegion, state: u16, pos: Pos) {
    if name(state) != "sculk_vein" {
        return;
    }
    let mut new_state = state;
    for dir in DIRECTIONS {
        if has_direction(new_state, dir) {
            let (dx, dy, dz) = dir.step();
            let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
            if name(get_state(region, neighbor)) == "sculk" {
                new_state = state_with(block_of_state(new_state), &[(face_name(dir), "false")])
                    .unwrap_or(new_state);
            }
        }
    }
    if !has_any_direction(new_state) {
        let fluid = get_state(region, pos);
        new_state = if is_air(fluid) || !(is_water(fluid) || is_lava(fluid)) {
            crate::world::chunk::BLOCK_AIR
        } else {
            block_id("water")
        };
    }
    set_state(region, pos, new_state);
}

/// `SculkVeinBlock.place` (veine avec les faces données).
fn vein_place(region: &mut WorldGenRegion, pos: Pos, state: u16, directions: &[Dir]) -> bool {
    let mut vein = block_id("sculk_vein");
    let mut any = false;
    for direction in directions {
        let (dx, dy, dz) = direction.step();
        let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
        if is_full_face(get_state(region, neighbor), direction.opposite()) {
            vein = state_with(block_of_state(vein), &[(face_name(*direction), "true")])
                .unwrap_or(vein);
            any = true;
        }
    }
    if !any {
        return false;
    }
    if is_water(state) || is_lava(state) {
        vein = state_with(block_of_state(vein), &[("waterlogged", "true")]).unwrap_or(vein);
    }
    set_state(region, pos, vein);
    true
}

/// `SculkVeinBlock.veinCoversSculkReplaceable`.
fn vein_covers_sculk_replaceable(region: &WorldGenRegion, state: u16, pos: Pos) -> bool {
    if name(state) != "sculk_vein" {
        return false;
    }
    for dir in DIRECTIONS {
        if has_direction(state, dir) {
            let (dx, dy, dz) = dir.step();
            let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
            if tags::is_in_tag(
                "minecraft:sculk_replaceable",
                block_of_state(get_state(region, neighbor)),
            ) {
                return true;
            }
        }
    }
    false
}

// ─────────────────────────────────────────────────────────────────────────────
// SculkSpreadManager
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Cursor {
    pos: Pos,
    charge: i32,
    update: i32,
    decay: i32,
    faces: Option<Vec<Dir>>,
}

struct SculkSpreadManager {
    cursors: Vec<Cursor>,
}

impl SculkSpreadManager {
    fn world_gen() -> Self {
        Self { cursors: Vec::new() }
    }

    fn spread(&mut self, pos: Pos, mut charge: i32) {
        while charge > 0 {
            let amount = charge.min(1000);
            if self.cursors.len() < 32 {
                self.cursors.push(Cursor {
                    pos,
                    charge: amount,
                    update: 0,
                    decay: 1,
                    faces: None,
                });
            }
            charge -= amount;
        }
    }

    fn clear_cursors(&mut self) {
        self.cursors.clear();
    }

    fn tick(
        &mut self,
        region: &mut WorldGenRegion,
        catalyst_pos: Pos,
        rng: &mut Rng,
        should_convert: bool,
    ) {
        if self.cursors.is_empty() {
            return;
        }
        let mut next = Vec::with_capacity(self.cursors.len());
        for mut cursor in self.cursors.drain(..) {
            cursor.spread(region, catalyst_pos, rng, should_convert);
            if cursor.charge > 0 {
                next.push(cursor);
            }
        }
        self.cursors = next;
    }
}

impl Cursor {
    fn spread(
        &mut self,
        region: &mut WorldGenRegion,
        catalyst_pos: Pos,
        rng: &mut Rng,
        should_convert: bool,
    ) {
        if self.charge <= 0 {
            return;
        }
        if self.update > 0 {
            self.update -= 1;
            return;
        }
        let mut state = get_state(region, self.pos);
        let mut kind = spreadable_kind(state);
        if should_convert && spread_vein_attempt(region, self.pos, state, self.faces.as_deref()) {
            if kind.should_convert_to_spreadable() {
                state = get_state(region, self.pos);
                kind = spreadable_kind(state);
            }
        }
        self.charge = spread_cursor(kind, self, region, catalyst_pos, rng, should_convert);
        if self.charge <= 0 {
            spread_at_same_position(kind, region, state, self.pos);
            return;
        }
        if let Some(next) = get_spread_pos(region, self.pos, rng) {
            spread_at_same_position(kind, region, state, self.pos);
            self.pos = next;
            let reference = Pos::new(catalyst_pos.x, self.pos.y, catalyst_pos.z);
            if squared_distance(self.pos, reference) > 15.0 * 15.0 {
                self.charge = 0;
                return;
            }
            state = get_state(region, self.pos);
        }
        if is_sculk_spreadable(state) {
            self.faces = Some(collect_directions(state));
        }
        self.decay = get_decay(kind, self.decay);
        self.update = get_update(kind);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SpreadKind {
    Sculk,
    Vein,
    Other,
}

fn spreadable_kind(state: u16) -> SpreadKind {
    match name(state) {
        "sculk" => SpreadKind::Sculk,
        "sculk_vein" => SpreadKind::Vein,
        _ => SpreadKind::Other,
    }
}

impl SpreadKind {
    fn should_convert_to_spreadable(self) -> bool {
        !matches!(self, SpreadKind::Sculk)
    }
}

fn squared_distance(a: Pos, b: Pos) -> f64 {
    let dx = (a.x - b.x) as f64;
    let dy = (a.y - b.y) as f64;
    let dz = (a.z - b.z) as f64;
    dx * dx + dy * dy + dz * dz
}

fn spread_vein_attempt(
    region: &mut WorldGenRegion,
    pos: Pos,
    state: u16,
    faces: Option<&[Dir]>,
) -> bool {
    if faces.is_none() {
        // `samePositionOnlyGrower` : GrowType SAME_POSITION uniquement.
        let grow_types = [GrowType::SamePosition];
        let mut placed = false;
        for old_dir in DIRECTIONS {
            if name(state) == "sculk_vein" && !has_direction(state, old_dir) {
                continue;
            }
            for new_dir in DIRECTIONS {
                if let Some((target, face)) =
                    get_grow_pos(region, state, pos, old_dir, new_dir, &grow_types)
                {
                    let target_state = get_state(region, target);
                    if let Some(new_state) = with_direction(region, target_state, target, face) {
                        set_state(region, target, new_state);
                        placed = true;
                    }
                }
            }
        }
        return placed;
    }
    let faces = faces.unwrap_or(&[]);
    if !faces.is_empty() {
        if !(is_air(state) || is_water(state)) {
            return false;
        }
        return vein_place(region, pos, state, faces);
    }
    grow_all(region, state, pos)
}

fn spread_cursor(
    kind: SpreadKind,
    cursor: &mut Cursor,
    region: &mut WorldGenRegion,
    catalyst_pos: Pos,
    rng: &mut Rng,
    should_convert: bool,
) -> i32 {
    match kind {
        SpreadKind::Sculk => {
            let charge = cursor.charge;
            if charge != 0 && rng.next_int_bounded(5) == 0 {
                let cursor_pos = cursor.pos;
                let within = squared_distance(cursor_pos, catalyst_pos) < 1.0;
                if !within && should_not_decay(region, cursor_pos) {
                    if rng.next_int_bounded(50) < charge {
                        let extra_pos = cursor_pos.above(1);
                        let state = extra_block_state(region, extra_pos, rng, true);
                        set_state(region, extra_pos, state);
                    }
                    (charge - 50).max(0)
                } else if rng.next_int_bounded(10) != 0 {
                    charge
                } else {
                    charge - if within {
                        1
                    } else {
                        sculk_decay(cursor_pos, catalyst_pos, charge)
                    }
                }
            } else {
                charge
            }
        }
        SpreadKind::Vein => {
            if should_convert && vein_convert_to_block(region, cursor.pos, rng) {
                cursor.charge - 1
            } else if rng.next_int_bounded(5) == 0 {
                (cursor.charge as f32 * 0.5).floor() as i32
            } else {
                cursor.charge
            }
        }
        SpreadKind::Other => {
            if cursor.decay > 0 {
                cursor.charge
            } else {
                0
            }
        }
    }
}

fn spread_at_same_position(
    kind: SpreadKind,
    region: &mut WorldGenRegion,
    state: u16,
    pos: Pos,
) {
    if kind == SpreadKind::Vein {
        vein_spread_at_same_position(region, state, pos);
    }
}

fn get_decay(kind: SpreadKind, old_decay: i32) -> i32 {
    match kind {
        SpreadKind::Other => (old_decay - 1).max(0),
        _ => 1,
    }
}

fn get_update(kind: SpreadKind) -> i32 {
    let _ = kind;
    1
}

/// `SculkBlock.getExtraBlockState`.
fn extra_block_state(
    region: &WorldGenRegion,
    pos: Pos,
    rng: &mut Rng,
    allow_shrieker: bool,
) -> u16 {
    let mut state = if rng.next_int_bounded(11) == 0 {
        let value = if allow_shrieker { "true" } else { "false" };
        state_with(block_id("sculk_shrieker"), &[("can_summon", value)])
            .unwrap_or_else(|| block_id("sculk_shrieker"))
    } else {
        block_id("sculk_sensor")
    };
    if state_properties(state).iter().any(|(k, _)| k == "waterlogged") {
        let fluid = get_state(region, pos);
        if is_water(fluid) || is_lava(fluid) {
            state = state_with(block_of_state(state), &[("waterlogged", "true")]).unwrap_or(state);
        }
    }
    state
}

/// `SculkBlock.shouldNotDecay`.
fn should_not_decay(region: &WorldGenRegion, pos: Pos) -> bool {
    let above = get_state(region, pos.above(1));
    if is_air(above) || is_water(above) {
        let mut count = 0;
        for y in pos.y..=pos.y + 2 {
            for z in pos.z - 4..=pos.z + 4 {
                for x in pos.x - 4..=pos.x + 4 {
                    let state = get_state(region, Pos::new(x, y, z));
                    if matches!(name(state), "sculk_sensor" | "sculk_shrieker") {
                        count += 1;
                    }
                    if count > 2 {
                        return false;
                    }
                }
            }
        }
        true
    } else {
        false
    }
}

/// `SculkBlock.getDecay`.
fn sculk_decay(cursor_pos: Pos, catalyst_pos: Pos, charge: i32) -> i32 {
    let distance = squared_distance(cursor_pos, catalyst_pos).sqrt() as f32;
    let d5 = (distance - 1.0f32).powi(2);
    let d6 = (24.0f32 - 1.0f32).powi(2);
    let d7 = (d5 / d6).min(1.0);
    ((charge as f32 * d7 * 0.5) as i32).max(1)
}

/// `SculkVeinBlock.convertToBlock`.
fn vein_convert_to_block(region: &mut WorldGenRegion, pos: Pos, rng: &mut Rng) -> bool {
    let state = get_state(region, pos);
    for direction in shuffle_directions(rng) {
        if !has_direction(state, direction) {
            continue;
        }
        let (dx, dy, dz) = direction.step();
        let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
        let neighbor_state = get_state(region, neighbor);
        if tags::is_in_tag(
            "minecraft:sculk_replaceable_world_gen",
            block_of_state(neighbor_state),
        ) {
            let sculk = block_id("sculk");
            set_state(region, neighbor, sculk);
            grow_all(region, sculk, neighbor);
            let opposite = direction.opposite();
            for d2 in DIRECTIONS {
                if d2 == opposite {
                    continue;
                }
                let (ex, ey, ez) = d2.step();
                let n2 = Pos::new(neighbor.x + ex, neighbor.y + ey, neighbor.z + ez);
                let n2_state = get_state(region, n2);
                if name(n2_state) == "sculk_vein" {
                    vein_spread_at_same_position(region, n2_state, n2);
                }
            }
            return true;
        }
    }
    false
}

/// `Cursor.getSpreadPos`.
fn get_spread_pos(region: &WorldGenRegion, pos: Pos, rng: &mut Rng) -> Option<Pos> {
    let mut offsets = Vec::with_capacity(18);
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                if (x == 0 || y == 0 || z == 0) && !(x == 0 && y == 0 && z == 0) {
                    offsets.push((x, y, z));
                }
            }
        }
    }
    for i in (1..offsets.len()).rev() {
        let j = rng.next_int_bounded(i as i32 + 1) as usize;
        offsets.swap(i, j);
    }
    let mut result = pos;
    for (dx, dy, dz) in offsets {
        let target = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
        let state = get_state(region, target);
        if is_sculk_spreadable(state) && cursor_can_spread(region, pos, target) {
            result = target;
            if vein_covers_sculk_replaceable(region, state, target) {
                break;
            }
        }
    }
    if result == pos {
        None
    } else {
        Some(result)
    }
}

fn cursor_can_spread(region: &WorldGenRegion, source: Pos, target: Pos) -> bool {
    if manhattan(source, target) == 1 {
        return true;
    }
    let dx = target.x - source.x;
    let dy = target.y - source.y;
    let dz = target.z - source.z;
    let x_dir = if dx < 0 { Dir::West } else { Dir::East };
    let y_dir = if dy < 0 { Dir::Down } else { Dir::Up };
    let z_dir = if dz < 0 { Dir::North } else { Dir::South };
    if dx == 0 {
        cursor_can_spread_dir(region, source, y_dir) || cursor_can_spread_dir(region, source, z_dir)
    } else if dy == 0 {
        cursor_can_spread_dir(region, source, x_dir) || cursor_can_spread_dir(region, source, z_dir)
    } else {
        cursor_can_spread_dir(region, source, x_dir) || cursor_can_spread_dir(region, source, y_dir)
    }
}

fn cursor_can_spread_dir(region: &WorldGenRegion, pos: Pos, direction: Dir) -> bool {
    let (dx, dy, dz) = direction.step();
    let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
    !side_solid_full_square(region, neighbor, direction.opposite())
}

// ─────────────────────────────────────────────────────────────────────────────
// SculkPatchFeature
// ─────────────────────────────────────────────────────────────────────────────

fn can_generate(region: &WorldGenRegion, pos: Pos) -> bool {
    let state = get_state(region, pos);
    if is_sculk_spreadable(state) {
        return true;
    }
    let allowed = is_air(state)
        || (is_water(state) && property(state, "level").map(|l| l == "0").unwrap_or(true));
    if !allowed {
        return false;
    }
    DIRECTIONS.iter().any(|direction| {
        let (dx, dy, dz) = direction.step();
        is_full_cube(get_state(region, Pos::new(pos.x + dx, pos.y + dy, pos.z + dz)))
    })
}

/// `SculkPatchFeature.place`.
pub fn place_sculk_patch(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &SculkPatchConfig,
) -> bool {
    if !can_generate(region, origin) {
        return false;
    }
    let mut manager = SculkSpreadManager::world_gen();
    let rounds = config.spread_rounds + config.growth_rounds;
    for round in 0..rounds {
        for _ in 0..config.charge_count {
            manager.spread(origin, config.amount_per_charge);
        }
        let spread = round < config.spread_rounds;
        for _ in 0..config.spread_attempts {
            manager.tick(region, origin, rng, spread);
        }
        manager.clear_cursors();
    }

    let below = origin.below();
    if rng.next_float() <= config.catalyst_chance && is_full_cube(get_state(region, below)) {
        set_state(region, origin, block_id("sculk_catalyst"));
    }

    let rare = config.extra_rare_growths.sample(rng);
    for _ in 0..rare {
        let p = origin.offset(
            rng.next_int_bounded(5) - 2,
            0,
            rng.next_int_bounded(5) - 2,
        );
        if is_air(get_state(region, p))
            && side_solid_full_square(region, p.below(), Dir::Up)
        {
            let state = state_with(block_id("sculk_shrieker"), &[("can_summon", "true")])
                .unwrap_or_else(|| block_id("sculk_shrieker"));
            set_state(region, p, state);
        }
    }
    true
}
