//! Features de dripstone (1.20.1) : `DripstoneClusterFeature`
//! (`dripstone_cluster`), `LargeDripstoneFeature` (`large_dripstone`) et
//! `SmallDripstoneFeature` (`pointed_dripstone`).
//!
//! Port fidèle de `world/level/levelgen/feature/*Dripstone*.java` +
//! `feature/util/DripstoneHelper.java` + `feature/util/CaveSurface.java` :
//! `CaveSurface` (plafond/sol de grotte), épaisseurs de `dripstone_block`,
//! stalactites/stalagmites (épaisseur `base`/`middle`/`frustum`/`tip`/
//! `tip_merge`, `vertical_direction`, `waterlogged`), vent courbant les grandes
//! colonnes, gaussienne tronquée (`ClampedNormalFloatProvider`) et tous les
//! tirages RNG dans l'ordre Java.

use super::super::block_predicate::Dir;
use super::super::chunk_gen::HeightmapKind;
use super::super::rng::Rng;
use super::super::state_provider::BlockStateProvider;
use super::super::tags;
use super::{
    DripstoneClusterConfig, LargeDripstoneConfig, Pos, SmallDripstoneConfig, WorldGenRegion,
};
use crate::world::block::{block_of_state, default_state, state_with};

fn block_name(state: u16) -> &'static str {
    crate::minecraft_data::block_name(block_of_state(state))
}

fn block_id(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name)
        .map(default_state)
        .unwrap_or(0)
}

fn is_air(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::world::block::is_air_state(region.get_state(pos.x, pos.y, pos.z))
}

fn is_water(state: u16) -> bool {
    block_name(state) == "water"
}

fn is_lava(state: u16) -> bool {
    block_name(state) == "lava"
}

/// `DripstoneHelper.canGenerate` : air ou eau.
fn can_generate(state: u16) -> bool {
    crate::world::block::is_air_state(state) || is_water(state)
}

fn cannot_generate(state: u16) -> bool {
    !can_generate(state)
}

/// `DripstoneHelper.canGenerateOrLava`.
fn can_generate_or_lava(state: u16) -> bool {
    can_generate(state) || is_lava(state)
}

/// `DripstoneHelper.canReplace` : `dripstone_block` ou
/// `#dripstone_replaceable_blocks`.
fn can_replace(state: u16) -> bool {
    block_name(state) == "dripstone_block"
        || tags::is_in_tag("minecraft:dripstone_replaceable_blocks", block_of_state(state))
}

fn can_replace_or_lava(state: u16) -> bool {
    can_replace(state) || is_lava(state)
}

fn set_state(region: &mut WorldGenRegion, pos: Pos, state: u16) {
    region.set_state(pos.x, pos.y, pos.z, state);
}

/// `DripstoneHelper.generateDripstoneBlock`.
fn generate_dripstone_block(region: &mut WorldGenRegion, pos: Pos) -> bool {
    if can_replace(region.get_state(pos.x, pos.y, pos.z)) {
        set_state(region, pos, block_id("dripstone_block"));
        true
    } else {
        false
    }
}

fn direction_step(direction: Dir) -> (i32, i32, i32) {
    direction.step()
}

fn direction_name(direction: Dir) -> &'static str {
    match direction {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
    }
}

/// `DripstoneHelper.getDripstoneThickness`.
fn dripstone_thickness(direction: Dir, height: i32, merge: bool) -> Vec<u16> {
    let mut out = Vec::new();
    let state = |thickness: &str| {
        state_with(
            block_id("pointed_dripstone"),
            &[
                ("vertical_direction", direction_name(direction)),
                ("thickness", thickness),
            ],
        )
        .unwrap_or_else(|| block_id("pointed_dripstone"))
    };
    if height >= 3 {
        out.push(state("base"));
        for _ in 0..height - 3 {
            out.push(state("middle"));
        }
    }
    if height >= 2 {
        out.push(state("frustum"));
    }
    if height >= 1 {
        out.push(state(if merge { "tip_merge" } else { "tip" }));
    }
    out
}

/// `DripstoneHelper.generatePointedDripstone`.
fn generate_pointed_dripstone(
    region: &mut WorldGenRegion,
    pos: Pos,
    direction: Dir,
    height: i32,
    merge: bool,
) {
    let (dx, dy, dz) = direction_step(direction);
    let behind = Pos::new(pos.x - dx, pos.y - dy, pos.z - dz);
    if !can_replace(region.get_state(behind.x, behind.y, behind.z)) {
        return;
    }
    let mut cursor = pos;
    for mut state in dripstone_thickness(direction, height, merge) {
        if is_water(region.get_state(cursor.x, cursor.y, cursor.z)) {
            state = state_with(block_of_state(state), &[("waterlogged", "true")]).unwrap_or(state);
        }
        set_state(region, cursor, state);
        cursor = Pos::new(cursor.x + dx, cursor.y + dy, cursor.z + dz);
    }
}

/// `DripstoneHelper.scaleHeightFromRadius`.
fn scale_height_from_radius(radius: f64, scale: f64, height_scale: f64, bluntness: f64) -> f64 {
    let mut radius = radius;
    if radius < bluntness {
        radius = bluntness;
    }
    let d0 = 0.384;
    let d1 = radius / scale * 0.384;
    let d2 = 0.75 * d1.powf(1.3333333333333333);
    let d3 = d1.powf(0.6666666666666666);
    let d4 = 0.3333333333333333 * d1.ln();
    let d5 = (height_scale * (d2 - d3 - d4)).max(0.0);
    d5 / 0.384 * scale
}

/// `DripstoneHelper.canGenerateBase`.
fn can_generate_base(region: &WorldGenRegion, pos: Pos, height: i32) -> bool {
    if can_generate_or_lava(region.get_state(pos.x, pos.y, pos.z)) {
        return false;
    }
    let step = 6.0f64 / height as f64;
    let mut angle = 0.0f64;
    while angle < std::f64::consts::PI * 2.0 {
        let dx = (angle.cos() * height as f64) as i32;
        let dz = (angle.sin() * height as f64) as i32;
        if can_generate_or_lava(region.get_state(pos.x + dx, pos.y, pos.z + dz)) {
            return false;
        }
        angle += step;
    }
    true
}

/// `CaveSurface` minimale (plafond/sol de la grotte).
#[derive(Clone, Copy, Debug)]
struct CaveSurface {
    floor: Option<i32>,
    ceiling: Option<i32>,
}

impl CaveSurface {
    fn optional_height(&self) -> Option<i32> {
        match (self.floor, self.ceiling) {
            (Some(floor), Some(ceiling)) => Some(ceiling - floor - 1),
            _ => None,
        }
    }

    fn with_floor(self, floor: i32) -> Self {
        Self {
            floor: Some(floor),
            ceiling: self.ceiling,
        }
    }
}

/// `CaveSurface.create(level, pos, height, canGenerate, canReplace)`.
fn cave_surface(
    region: &WorldGenRegion,
    pos: Pos,
    height: i32,
    can_generate_fn: fn(u16) -> bool,
    can_replace_fn: fn(u16) -> bool,
) -> Option<CaveSurface> {
    if !can_generate_fn(region.get_state(pos.x, pos.y, pos.z)) {
        return None;
    }
    let ceiling = cave_surface_direction(
        region,
        pos,
        height,
        Dir::Up,
        can_generate_fn,
        can_replace_fn,
    );
    let floor = cave_surface_direction(
        region,
        pos,
        height,
        Dir::Down,
        can_generate_fn,
        can_replace_fn,
    );
    Some(CaveSurface { floor, ceiling })
}

fn cave_surface_direction(
    region: &WorldGenRegion,
    pos: Pos,
    height: i32,
    direction: Dir,
    can_generate_fn: fn(u16) -> bool,
    can_replace_fn: fn(u16) -> bool,
) -> Option<i32> {
    let (dx, dy, dz) = direction_step(direction);
    let mut cursor = pos;
    let mut i = 1;
    while i < height && can_generate_fn(region.get_state(cursor.x, cursor.y, cursor.z)) {
        cursor = Pos::new(cursor.x + dx, cursor.y + dy, cursor.z + dz);
        i += 1;
    }
    if can_replace_fn(region.get_state(cursor.x, cursor.y, cursor.z)) {
        Some(cursor.y)
    } else {
        None
    }
}

/// `MathHelper.clampedMap` (f64).
fn clamped_map(value: f64, old_start: f64, old_end: f64, new_start: f64, new_end: f64) -> f64 {
    let progress = (value - old_start) / (old_end - old_start);
    if progress < 0.0 {
        new_start
    } else if progress > 1.0 {
        new_end
    } else {
        new_start + progress * (new_end - new_start)
    }
}

/// `ClampedNormalFloatProvider.get`.
fn clamped_normal(rng: &mut Rng, mean: f32, deviation: f32, min: f32, max: f32) -> f32 {
    let gaussian = rng.next_gaussian() as f32;
    (mean + gaussian * deviation).clamp(min, max)
}

fn provider_min(provider: &super::IntProvider) -> i32 {
    use super::IntProvider;
    match provider {
        IntProvider::Constant(v) => *v,
        IntProvider::Uniform { min, .. }
        | IntProvider::BiasedToBottom { min, .. }
        | IntProvider::VeryBiasedToBottom { min, .. }
        | IntProvider::Trapezoid { min, .. }
        | IntProvider::Clamped { min, .. }
        | IntProvider::ClampedNormal { min, .. } => *min,
        IntProvider::WeightedList(list) => list
            .iter()
            .map(|(p, _)| provider_min(p))
            .min()
            .unwrap_or(0),
    }
}

fn provider_max(provider: &super::IntProvider) -> i32 {
    use super::IntProvider;
    match provider {
        IntProvider::Constant(v) => *v,
        IntProvider::Uniform { max, .. }
        | IntProvider::BiasedToBottom { max, .. }
        | IntProvider::VeryBiasedToBottom { max, .. }
        | IntProvider::Trapezoid { max, .. }
        | IntProvider::Clamped { max, .. }
        | IntProvider::ClampedNormal { max, .. } => *max,
        IntProvider::WeightedList(list) => list
            .iter()
            .map(|(p, _)| provider_max(p))
            .max()
            .unwrap_or(0),
    }
}

fn next_between_f32(rng: &mut Rng, min: f32, max: f32) -> f32 {
    min + rng.next_float() * (max - min)
}

fn next_int_between(rng: &mut Rng, min: i32, max: i32) -> i32 {
    if max <= min {
        min
    } else {
        min + rng.next_int_bounded(max - min + 1)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// DripstoneClusterFeature
// ─────────────────────────────────────────────────────────────────────────────

/// `DripstoneClusterFeature.place`.
pub fn place_dripstone_cluster(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &DripstoneClusterConfig,
) -> bool {
    if !can_generate(region.get_state(origin.x, origin.y, origin.z)) {
        return false;
    }
    let height = config.height.sample(rng);
    let wetness = config.wetness.sample(rng);
    let density = config.density.sample(rng);
    let radius_x = config.radius.sample(rng);
    let radius_z = config.radius.sample(rng);
    for dx in -radius_x..=radius_x {
        for dz in -radius_z..=radius_z {
            let chance = dripstone_chance(radius_x, radius_z, dx, dz, config);
            let pos = origin.offset(dx, 0, dz);
            generate_cluster_column(
                region, rng, pos, dx, dz, wetness, chance, height, density, config,
            );
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn generate_cluster_column(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    local_x: i32,
    local_z: i32,
    wetness: f32,
    dripstone_chance: f64,
    height: i32,
    density: f32,
    config: &DripstoneClusterConfig,
) {
    let Some(mut surface) = cave_surface(
        region,
        pos,
        config.floor_to_ceiling_search_range,
        can_generate,
        cannot_generate,
    ) else {
        return;
    };
    let ceiling_opt = surface.ceiling;
    if ceiling_opt.is_none() && surface.floor.is_none() {
        return;
    }
    let mut floor_opt = surface.floor;

    let wet = rng.next_float() < wetness;
    if wet && floor_opt.is_some() && can_water_spawn(region, Pos::new(pos.x, floor_opt.unwrap(), pos.z))
    {
        let floor_y = floor_opt.unwrap();
        surface = surface.with_floor(floor_y - 1);
        set_state(
            region,
            Pos::new(pos.x, floor_y, pos.z),
            block_id("water"),
        );
    }
    floor_opt = surface.floor;

    let has_stalactite = rng.next_double() < dripstone_chance;
    let mut stalactite_height = 0;
    if ceiling_opt.is_some()
        && has_stalactite
        && !is_lava(region.get_state(pos.x, ceiling_opt.unwrap(), pos.z))
    {
        let ceiling_y = ceiling_opt.unwrap();
        let thickness = config.dripstone_block_layer_thickness.sample(rng);
        place_dripstone_blocks(region, Pos::new(pos.x, ceiling_y, pos.z), thickness, Dir::Up);
        let available = if let Some(floor_y) = floor_opt {
            height.min(ceiling_y - floor_y)
        } else {
            height
        };
        stalactite_height = cluster_height(rng, local_x, local_z, density, available, config);
    }

    let has_stalagmite = rng.next_double() < dripstone_chance;
    let mut stalagmite_height = 0;
    if floor_opt.is_some()
        && has_stalagmite
        && !is_lava(region.get_state(pos.x, floor_opt.unwrap(), pos.z))
    {
        let floor_y = floor_opt.unwrap();
        let thickness = config.dripstone_block_layer_thickness.sample(rng);
        place_dripstone_blocks(region, Pos::new(pos.x, floor_y, pos.z), thickness, Dir::Down);
        if ceiling_opt.is_some() {
            stalagmite_height = 0.max(
                stalactite_height
                    + next_int_between(
                        rng,
                        -config.max_stalagmite_stalactite_height_diff,
                        config.max_stalagmite_stalactite_height_diff,
                    ),
            );
        } else {
            stalagmite_height = cluster_height(rng, local_x, local_z, density, height, config);
        }
    }

    let (mut stalactite, mut stalagmite) = (stalactite_height, stalagmite_height);
    if let (Some(ceiling_y), Some(floor_y)) = (ceiling_opt, floor_opt) {
        if ceiling_y - stalactite_height <= floor_y + stalagmite_height {
            let max_start = (ceiling_y - stalactite_height).max(floor_y + 1);
            let max_end = (floor_y + stalagmite_height).min(ceiling_y - 1);
            let chosen = next_int_between(rng, max_start, max_end + 1);
            let middle = chosen - 1;
            stalactite = ceiling_y - chosen;
            stalagmite = middle - floor_y;
        }
    }

    let merge = rng.next_boolean()
        && stalactite > 0
        && stalagmite > 0
        && surface
            .optional_height()
            .map(|h| stalactite + stalagmite == h)
            .unwrap_or(false);

    if let Some(ceiling_y) = ceiling_opt {
        generate_pointed_dripstone(
            region,
            Pos::new(pos.x, ceiling_y - 1, pos.z),
            Dir::Down,
            stalactite,
            merge,
        );
    }
    if let Some(floor_y) = floor_opt {
        generate_pointed_dripstone(
            region,
            Pos::new(pos.x, floor_y + 1, pos.z),
            Dir::Up,
            stalagmite,
            merge,
        );
    }
}

fn dripstone_chance(
    radius_x: i32,
    radius_z: i32,
    local_x: i32,
    local_z: i32,
    config: &DripstoneClusterConfig,
) -> f64 {
    let d5 = radius_x - local_x.abs();
    let d6 = radius_z - local_z.abs();
    let d7 = d5.min(d6);
    let progress = (d7 as f32 / config.max_distance_from_center_affecting_chance_of_dripstone_column as f32)
        .clamp(0.0, 1.0);
    let value = config.chance_of_dripstone_column_at_max_distance_from_center
        + progress
            * (1.0 - config.chance_of_dripstone_column_at_max_distance_from_center);
    value as f64
}

fn cluster_height(
    rng: &mut Rng,
    local_x: i32,
    local_z: i32,
    density: f32,
    height: i32,
    config: &DripstoneClusterConfig,
) -> i32 {
    if rng.next_float() > density {
        return 0;
    }
    let distance = local_x.abs() + local_z.abs();
    let mean = clamped_map(
        distance as f64,
        0.0,
        config.max_distance_from_center_affecting_height_bias as f64,
        height as f64 / 2.0,
        0.0,
    ) as f32;
    clamped_normal(
        rng,
        mean,
        config.height_deviation as f32,
        0.0,
        height as f32,
    ) as i32
}

fn can_water_spawn(region: &WorldGenRegion, pos: Pos) -> bool {
    let state = region.get_state(pos.x, pos.y, pos.z);
    let name = block_name(state);
    if name == "water" || name == "dripstone_block" || name == "pointed_dripstone" {
        return false;
    }
    if block_name(region.get_state(pos.x, pos.y + 1, pos.z)) == "water" {
        return false;
    }
    for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        if !is_stone_or_water(region, Pos::new(pos.x + dx, pos.y, pos.z + dz)) {
            return false;
        }
    }
    is_stone_or_water(region, pos.below())
}

fn is_stone_or_water(region: &WorldGenRegion, pos: Pos) -> bool {
    let state = region.get_state(pos.x, pos.y, pos.z);
    tags::is_in_tag("minecraft:base_stone_overworld", block_of_state(state)) || is_water(state)
}

fn place_dripstone_blocks(
    region: &mut WorldGenRegion,
    mut pos: Pos,
    height: i32,
    direction: Dir,
) {
    let (dx, dy, dz) = direction_step(direction);
    for _ in 0..height {
        if !generate_dripstone_block(region, pos) {
            return;
        }
        pos = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// LargeDripstoneFeature
// ─────────────────────────────────────────────────────────────────────────────

/// `LargeDripstoneFeature.place`.
pub fn place_large_dripstone(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &LargeDripstoneConfig,
) -> bool {
    if !can_generate(region.get_state(origin.x, origin.y, origin.z)) {
        return false;
    }
    let Some(surface) = cave_surface(
        region,
        origin,
        config.floor_to_ceiling_search_range,
        can_generate,
        can_replace_or_lava,
    ) else {
        return false;
    };
    let (Some(ceiling), Some(floor)) = (surface.ceiling, surface.floor) else {
        return false;
    };
    let cave_height = ceiling - floor - 1;
    if cave_height < 4 {
        return false;
    }
    let ratio_radius = (cave_height as f32 * config.max_column_radius_to_cave_height_ratio) as i32;
    let max_radius = ratio_radius.clamp(provider_min(&config.column_radius), provider_max(&config.column_radius));
    let scale = next_int_between(rng, provider_min(&config.column_radius), max_radius);
    let mut stalactite = DripstoneGenerator::new(
        Pos::new(origin.x, ceiling - 1, origin.z),
        false,
        scale,
        config.stalactite_bluntness.sample(rng) as f64,
        config.height_scale.sample(rng) as f64,
    );
    let mut stalagmite = DripstoneGenerator::new(
        Pos::new(origin.x, floor + 1, origin.z),
        true,
        scale,
        config.stalagmite_bluntness.sample(rng) as f64,
        config.height_scale.sample(rng) as f64,
    );
    let wind = if stalactite.generate_wind(config) && stalagmite.generate_wind(config) {
        Some(WindModifier::new(origin.y, rng, &config.wind_speed))
    } else {
        None
    };
    let can_stalactite = stalactite.can_generate(region, wind.as_ref());
    let can_stalagmite = stalagmite.can_generate(region, wind.as_ref());
    if can_stalactite {
        stalactite.generate(region, rng, wind.as_ref());
    }
    if can_stalagmite {
        stalagmite.generate(region, rng, wind.as_ref());
    }
    true
}

struct WindModifier {
    y: i32,
    wind: Option<(f64, f64)>,
}

impl WindModifier {
    fn new(y: i32, rng: &mut Rng, wind_speed: &super::FloatProvider) -> Self {
        let speed = wind_speed.sample(rng) as f64;
        let angle = rng.next_float() as f64 * std::f32::consts::PI as f64;
        Self {
            y,
            wind: Some((angle.cos() * speed, angle.sin() * speed)),
        }
    }

    fn modify(&self, pos: Pos) -> Pos {
        match self.wind {
            None => pos,
            Some((wx, wz)) => {
                let dy = (self.y - pos.y) as f64;
                Pos::new(
                    pos.x + (wx * dy).floor() as i32,
                    pos.y,
                    pos.z + (wz * dy).floor() as i32,
                )
            }
        }
    }
}

struct DripstoneGenerator {
    pos: Pos,
    stalagmite: bool,
    scale: i32,
    bluntness: f64,
    height_scale: f64,
}

impl DripstoneGenerator {
    fn new(pos: Pos, stalagmite: bool, scale: i32, bluntness: f64, height_scale: f64) -> Self {
        Self {
            pos,
            stalagmite,
            scale,
            bluntness,
            height_scale,
        }
    }

    fn base_scale(&self) -> i32 {
        self.scale_at(0.0)
    }

    fn scale_at(&self, height: f64) -> i32 {
        scale_height_from_radius(
            height,
            self.scale as f64,
            self.height_scale,
            self.bluntness,
        ) as i32
    }

    fn generate_wind(&self, config: &LargeDripstoneConfig) -> bool {
        self.scale >= config.min_radius_for_wind
            && self.bluntness >= config.min_bluntness_for_wind as f64
    }

    fn can_generate(
        &mut self,
        region: &WorldGenRegion,
        wind: Option<&WindModifier>,
    ) -> bool {
        while self.scale > 1 {
            let mut cursor = self.pos;
            let i = 10.min(self.base_scale());
            for _ in 0..i {
                if is_lava(region.get_state(cursor.x, cursor.y, cursor.z)) {
                    return false;
                }
                let p = match wind {
                    Some(wind) => wind.modify(cursor),
                    None => cursor,
                };
                if can_generate_base(region, p, self.scale) {
                    self.pos = cursor;
                    return true;
                }
                cursor = if self.stalagmite {
                    cursor.below()
                } else {
                    cursor.above(1)
                };
            }
            self.scale /= 2;
        }
        false
    }

    fn generate(
        &self,
        region: &mut WorldGenRegion,
        rng: &mut Rng,
        wind: Option<&WindModifier>,
    ) {
        for dx in -self.scale..=self.scale {
            for dz in -self.scale..=self.scale {
                let distance = ((dx * dx + dz * dz) as f32).sqrt();
                if distance > self.scale as f32 {
                    continue;
                }
                let mut height = self.scale_at(distance as f64);
                if height > 0 {
                    if rng.next_float() < 0.2 {
                        height = (height as f32 * next_between_f32(rng, 0.8, 1.0)) as i32;
                    }
                    let mut cursor = self.pos.offset(dx, 0, dz);
                    let mut flag = false;
                    let top = if self.stalagmite {
                        region.get_height(HeightmapKind::WorldSurfaceWg, cursor.x, cursor.z)
                    } else {
                        i32::MAX
                    };
                    for _ in 0..height {
                        if cursor.y >= top {
                            break;
                        }
                        let p = match wind {
                            Some(wind) => wind.modify(cursor),
                            None => cursor,
                        };
                        let state = region.get_state(p.x, p.y, p.z);
                        if can_generate_or_lava(state) {
                            flag = true;
                            set_state(region, p, block_id("dripstone_block"));
                        } else if flag
                            && tags::is_in_tag("minecraft:base_stone_overworld", block_of_state(state))
                        {
                            break;
                        }
                        cursor = if self.stalagmite {
                            cursor.above(1)
                        } else {
                            cursor.below()
                        };
                    }
                }
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SmallDripstoneFeature
// ─────────────────────────────────────────────────────────────────────────────

/// `SmallDripstoneFeature.place`.
pub fn place_small_dripstone(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &SmallDripstoneConfig,
) -> bool {
    let Some(direction) = small_dripstone_direction(region, origin, rng) else {
        return false;
    };
    let (dx, dy, dz) = direction_step(direction);
    let base = Pos::new(origin.x - dx, origin.y - dy, origin.z - dz);
    generate_small_dripstone_blocks(region, rng, base, config);
    let taller = rng.next_float() < config.chance_of_taller_dripstone
        && can_generate(region.get_state(origin.x + dx, origin.y + dy, origin.z + dz));
    let height = if taller { 2 } else { 1 };
    generate_pointed_dripstone(region, origin, direction, height, false);
    true
}

fn small_dripstone_direction(region: &WorldGenRegion, pos: Pos, rng: &mut Rng) -> Option<Dir> {
    let up = can_replace(region.get_state(pos.x, pos.y + 1, pos.z));
    let down = can_replace(region.get_state(pos.x, pos.y - 1, pos.z));
    if up && down {
        Some(if rng.next_boolean() { Dir::Down } else { Dir::Up })
    } else if up {
        Some(Dir::Down)
    } else if down {
        Some(Dir::Up)
    } else {
        None
    }
}

fn generate_small_dripstone_blocks(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    config: &SmallDripstoneConfig,
) {
    generate_dripstone_block(region, pos);
    for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        if !(rng.next_float() > config.chance_of_directional_spread) {
            let side = Pos::new(pos.x + dx, pos.y, pos.z + dz);
            generate_dripstone_block(region, side);
            if !(rng.next_float() > config.chance_of_spread_radius2) {
                let next = random_direction(rng);
                let p2 = Pos::new(
                    side.x + next.0,
                    side.y + next.1,
                    side.z + next.2,
                );
                generate_dripstone_block(region, p2);
                if !(rng.next_float() > config.chance_of_spread_radius3) {
                    let next = random_direction(rng);
                    let p3 = Pos::new(p2.x + next.0, p2.y + next.1, p2.z + next.2);
                    generate_dripstone_block(region, p3);
                }
            }
        }
    }
}

/// `Direction.random(random)` : DOWN, UP, NORTH, SOUTH, WEST, EAST.
fn random_direction(rng: &mut Rng) -> (i32, i32, i32) {
    const DIRECTIONS: [(i32, i32, i32); 6] = [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ];
    DIRECTIONS[rng.next_int_bounded(6) as usize]
}
