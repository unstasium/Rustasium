//! Implémentations des features de l'overworld (P2d), portées depuis
//! `world/level/levelgen/feature/*.java` (1.20.1) :
//!
//! `OreFeature`, `ScatteredOreFeature`, `RandomPatchFeature`,
//! `SimpleBlockFeature`, `BlockColumnFeature`, `BlockPileFeature`,
//! `BambooFeature`, `LakeFeature`, `SeagrassFeature`, `KelpFeature`,
//! `SnowAndFreezeFeature`, `DiskFeature`, `SpringFeature`, `SeaPickleFeature`,
//! `VinesFeature`, `BlockBlobFeature`, `HugeBrown/RedMushroomFeature`,
//! `DesertWellFeature`, `MonsterRoomFeature`, `UnderwaterMagmaFeature`,
//! `MultifaceGrowthFeature` (propagation `MultifaceSpreader` comprise),
//! `VegetationPatchFeature`/`WaterloggedVegetationPatchFeature`,
//! `BlueIceFeature`, `IceSpikeFeature`, `BonusChestFeature`,
//! `VoidStartPlatformFeature`, `FossilFeature` (templates NBT
//! `fossil/*` + overlays `fossil_coal`/`fossil_diamonds`).
//!
//! Tous les types `configured_feature` des biomes 1.20.1 et du jar (55 types,
//! dont `bonus_chest` et `void_start_platform`) sont portés ; un type inconnu
//! (datapack) est ignoré à la pose (`ConfiguredFeature::Unsupported`) et
//! listé dans le README. Les autres types (géode, dripstone, sculk, racines,
//! coraux, iceberg) sont dans leurs modules dédiés (`geode`, `dripstone`,
//! `sculk`, `root_system`, `corals`, `iceberg`).

use super::super::block_predicate::{can_survive, BlockGetter, Dir};
use super::super::blocks::{BLOCK_AIR, BLOCK_LAVA, BLOCK_WATER};
use super::super::mth;
use super::super::rng::Rng;
use super::super::state_provider::BlockStateProvider;
use super::super::tags;
use super::{
    place_inline, BlockColumnConfig, BlockPileConfig, DiskConfig, HugeMushroomConfig, LakeConfig,
    MultifaceGrowthConfig, OreConfig, Pos, RandomPatchConfig, SimpleBlockConfig, SpringConfig,
    UnderwaterMagmaConfig, VegetationPatchConfig, WorldGenRegion,
};
use crate::world::block::{
    block_of_state, default_state, state_properties, state_with, state_with_over,
};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Z};

/// `BLOCK_CAVE_AIR` (Prismarine) : posé par `LakeFeature` et `MonsterRoomFeature`.
fn cave_air_state() -> u16 {
    crate::minecraft_data::id_by_name("cave_air")
        .map(default_state)
        .unwrap_or(BLOCK_AIR)
}

fn state_of(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name)
        .map(default_state)
        .unwrap_or(0)
}

fn block_is(state: u16, name: &str) -> bool {
    crate::minecraft_data::block_name(block_of_state(state)) == name
}

/// `LevelSimulatedReader.isStateAtPosition(…, BlockStateBase::isAir)`.
fn is_air(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    crate::world::block::is_air_state(region.get_state(x, y, z))
}

/// `BlockState.isSolid()`.
fn is_solid_state(state: u16) -> bool {
    Chunk::is_solid(block_of_state(state))
}

/// `blockstate.getFluidState().isEmpty()` (fluide → non vide).
fn is_liquid_state(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "water" | "lava" | "bubble_column"
    )
}

// ─────────────────────────────────────────────────────────────────────────────
// Minerais
// ─────────────────────────────────────────────────────────────────────────────

/// `OreFeature.place`.
pub fn place_ore(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &OreConfig,
) -> bool {
    let f = rng.next_float() * std::f32::consts::PI;
    let f1 = config.size as f32 / 8.0;
    let i = mth::ceil_f((config.size as f32 / 16.0 * 2.0 + 1.0) / 2.0);
    let d0 = origin.x as f64 + (f as f64).sin() * f1 as f64;
    let d1 = origin.x as f64 - (f as f64).sin() * f1 as f64;
    let d2 = origin.z as f64 + (f as f64).cos() * f1 as f64;
    let d3 = origin.z as f64 - (f as f64).cos() * f1 as f64;
    let d4 = (origin.y + rng.next_int_bounded(3) - 2) as f64;
    let d5 = (origin.y + rng.next_int_bounded(3) - 2) as f64;
    let k = origin.x - mth::ceil_f(f1) - i;
    let l = origin.y - 2 - i;
    let i1 = origin.z - mth::ceil_f(f1) - i;
    let j1 = 2 * (mth::ceil_f(f1) + i);
    let k1 = 2 * (2 + i);
    for l1 in k..=k + j1 {
        for i2 in i1..=i1 + j1 {
            let h = region.get_height(super::super::chunk_gen::HeightmapKind::OceanFloorWg, l1, i2);
            if l <= h {
                return ore_do_place(
                    region, rng, config, d0, d1, d2, d3, d4, d5, k, l, i1, j1, k1,
                );
            }
        }
    }
    false
}

/// `OreFeature.doPlace`.
#[allow(clippy::too_many_arguments)]
fn ore_do_place(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &OreConfig,
    x0: f64,
    x1: f64,
    z0: f64,
    z1: f64,
    y0: f64,
    y1: f64,
    min_x: i32,
    min_y: i32,
    min_z: i32,
    size_x: i32,
    size_y: i32,
) -> bool {
    let j = config.size;
    let mut placed = 0;
    let mut bitset = vec![false; (size_x * size_y * size_x) as usize];
    let mut points: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(j as usize);
    for k in 0..j {
        let f = k as f32 / j as f32;
        let d0 = mth::lerp_f64(f as f64, x0, x1);
        let d1 = mth::lerp_f64(f as f64, y0, y1);
        let d2 = mth::lerp_f64(f as f64, z0, z1);
        let d3 = rng.next_double() * j as f64 / 16.0;
        // `OreFeature.doPlace` : `Mth.sin((float)Math.PI * f) + 1.0F` est une
        // addition **float** avant la conversion en double.
        let d4 = ((mth::sin(std::f32::consts::PI * f) + 1.0f32) as f64 * d3 + 1.0) / 2.0;
        points.push((d0, d1, d2, d4));
    }
    for l3 in 0..(j - 1) {
        if points[l3 as usize].3 <= 0.0 {
            continue;
        }
        for i4 in (l3 + 1)..j {
            if points[i4 as usize].3 <= 0.0 {
                continue;
            }
            let d8 = points[l3 as usize].0 - points[i4 as usize].0;
            let d10 = points[l3 as usize].1 - points[i4 as usize].1;
            let d12 = points[l3 as usize].2 - points[i4 as usize].2;
            let d14 = points[l3 as usize].3 - points[i4 as usize].3;
            if d14 * d14 > d8 * d8 + d10 * d10 + d12 * d12 {
                if d14 > 0.0 {
                    points[i4 as usize].3 = -1.0;
                } else {
                    points[l3 as usize].3 = -1.0;
                }
            }
        }
    }
    for (d11, d13, d15, d9) in points {
        if d9 < 0.0 {
            continue;
        }
        let k4 = mth::floor(d11 - d9).max(min_x);
        let l = mth::floor(d13 - d9).max(min_y);
        let i1 = mth::floor(d15 - d9).max(min_z);
        let j1 = mth::floor(d11 + d9).max(k4);
        let k1 = mth::floor(d13 + d9).max(l);
        let l1 = mth::floor(d15 + d9).max(i1);
        for i2 in k4..=j1 {
            let d5 = (i2 as f64 + 0.5 - d11) / d9;
            if d5 * d5 >= 1.0 {
                continue;
            }
            for j2 in l..=k1 {
                let d6 = (j2 as f64 + 0.5 - d13) / d9;
                if d5 * d5 + d6 * d6 >= 1.0 {
                    continue;
                }
                for k2 in i1..=l1 {
                    let d7 = (k2 as f64 + 0.5 - d15) / d9;
                    if d5 * d5 + d6 * d6 + d7 * d7 >= 1.0 {
                        continue;
                    }
                    if region.is_outside_build_height(j2) {
                        continue;
                    }
                    let l2 = i2 - min_x + (j2 - min_y) * size_x + (k2 - min_z) * size_x * size_y;
                    if bitset[l2 as usize] {
                        continue;
                    }
                    bitset[l2 as usize] = true;
                    let state = region.get_state(i2, j2, k2);
                    for (test, target) in &config.targets {
                        if ore_can_place(region, rng, config, state, test, i2, j2, k2) {
                            region.set_state(i2, j2, k2, *target);
                            placed += 1;
                            break;
                        }
                    }
                }
            }
        }
    }
    placed > 0
}

/// `OreFeature.canPlaceOre`.
#[allow(clippy::too_many_arguments)]
fn ore_can_place(
    region: &WorldGenRegion,
    rng: &mut Rng,
    config: &OreConfig,
    state: u16,
    test: &super::RuleTest,
    x: i32,
    y: i32,
    z: i32,
) -> bool {
    if !test.test(state, rng) {
        return false;
    }
    if should_skip_air_check(rng, config.discard_chance_on_air_exposure) {
        return true;
    }
    !is_adjacent_to_air(region, x, y, z)
}

/// `OreFeature.shouldSkipAirCheck`.
fn should_skip_air_check(rng: &mut Rng, discard_chance: f32) -> bool {
    if discard_chance <= 0.0 {
        true
    } else if discard_chance >= 1.0 {
        false
    } else {
        rng.next_float() >= discard_chance
    }
}

/// `Feature.isAdjacentToAir`.
fn is_adjacent_to_air(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ]
    .iter()
    .any(|(dx, dy, dz)| is_air(region, x + dx, y + dy, z + dz))
}

/// `ScatteredOreFeature.place`.
pub fn place_scattered_ore(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &OreConfig,
) -> bool {
    let i = rng.next_int_bounded(config.size + 1);
    for j in 0..i {
        let limit = j.min(7);
        let dx = ((rng.next_float() - rng.next_float()) * limit as f32).round() as i32;
        let dy = ((rng.next_float() - rng.next_float()) * limit as f32).round() as i32;
        let dz = ((rng.next_float() - rng.next_float()) * limit as f32).round() as i32;
        let (x, y, z) = (origin.x + dx, origin.y + dy, origin.z + dz);
        let state = region.get_state(x, y, z);
        for (test, target) in &config.targets {
            if ore_can_place(region, rng, config, state, test, x, y, z) {
                region.set_state(x, y, z, *target);
                break;
            }
        }
    }
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// Végétation
// ─────────────────────────────────────────────────────────────────────────────

/// `RandomPatchFeature.place`.
pub fn place_random_patch(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &RandomPatchConfig,
) -> bool {
    let mut i = 0;
    let j = config.xz_spread + 1;
    let k = config.y_spread + 1;
    for _ in 0..config.tries {
        let pos = origin.offset(
            rng.next_int_bounded(j) - rng.next_int_bounded(j),
            rng.next_int_bounded(k) - rng.next_int_bounded(k),
            rng.next_int_bounded(j) - rng.next_int_bounded(j),
        );
        if place_inline(region, rng, pos, &config.feature) {
            i += 1;
        }
    }
    i > 0
}

/// `SimpleBlockFeature.place`.
pub fn place_simple_block(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &SimpleBlockConfig,
) -> bool {
    let state = config.to_place.get_state(rng, origin.x, origin.y, origin.z);
    if !can_survive(state, region, origin.x, origin.y, origin.z) {
        return false;
    }
    // `DoublePlantBlock.placeAt` : pose aussi la moitié supérieure.
    let props = state_properties(state);
    if let Some((_, half)) = props.iter().find(|(k, _)| k == "half") {
        if half == "lower" {
            if !is_air(region, origin.x, origin.y + 1, origin.z) {
                return false;
            }
            let upper = state_with(block_of_state(state), &[("half", "upper")]);
            region.set_state(origin.x, origin.y, origin.z, state);
            if let Some(upper) = upper {
                region.set_state(origin.x, origin.y + 1, origin.z, upper);
            }
            return true;
        }
    }
    region.set_state(origin.x, origin.y, origin.z, state);
    true
}

/// `BlockColumnFeature.place`.
pub fn place_block_column(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &BlockColumnConfig,
) -> bool {
    let i = config.layers.len();
    let mut aint = vec![0i32; i];
    let mut j = 0;
    for k in 0..i {
        aint[k] = config.layers[k].0.sample(rng);
        j += aint[k];
    }
    if j == 0 {
        return false;
    }
    let (dx, dy, dz) = config.direction.step();
    let mut cursor = origin.offset(dx, dy, dz);
    for l in 0..j {
        if !config
            .allowed_placement
            .test(region, cursor.x, cursor.y, cursor.z)
        {
            truncate(&mut aint, j, l, config.prioritize_tip);
            break;
        }
        cursor = cursor.offset(dx, dy, dz);
    }
    let mut cursor = origin;
    for k1 in 0..i {
        let i1 = aint[k1];
        if i1 != 0 {
            for _ in 0..i1 {
                let state = config.layers[k1]
                    .1
                    .get_state(rng, cursor.x, cursor.y, cursor.z);
                region.set_state(cursor.x, cursor.y, cursor.z, state);
                cursor = cursor.offset(dx, dy, dz);
            }
        }
    }
    true
}

/// `BlockColumnFeature.truncate`.
fn truncate(layers: &mut [i32], mut remaining: i32, placed: i32, prioritize_tip: bool) {
    let mut i = remaining - placed;
    remaining = i;
    let j = if prioritize_tip { 1 } else { -1 };
    let mut k: i32 = if prioritize_tip {
        0
    } else {
        layers.len() as i32 - 1
    };
    let l: i32 = if prioritize_tip {
        layers.len() as i32
    } else {
        -1
    };
    while k != l && remaining > 0 {
        let j1 = layers[k as usize];
        let k1 = j1.min(remaining);
        remaining -= k1;
        layers[k as usize] -= k1;
        k += j;
    }
    let _ = i;
    i = remaining;
}

/// `BlockPileFeature.place`.
pub fn place_block_pile(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &BlockPileConfig,
) -> bool {
    if origin.y < region.min_y() + 5 {
        return false;
    }
    let i = 2 + rng.next_int_bounded(2);
    let j = 2 + rng.next_int_bounded(2);
    for x in (origin.x - i)..=(origin.x + i) {
        for y in origin.y..=(origin.y + 1) {
            for z in (origin.z - j)..=(origin.z + j) {
                let k = origin.x - x;
                let l = origin.z - z;
                if (k * k + l * l) as f32 <= rng.next_float() * 10.0 - rng.next_float() * 6.0
                    || (rng.next_float() as f64) < 0.031
                {
                    try_place_pile_block(region, rng, config, Pos::new(x, y, z));
                }
            }
        }
    }
    true
}

fn try_place_pile_block(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &BlockPileConfig,
    pos: Pos,
) {
    if !is_air(region, pos.x, pos.y, pos.z) {
        return;
    }
    let below = block_of_state(region.get_state(pos.x, pos.y - 1, pos.z));
    let may_place = if block_is(default_state(below), "dirt_path") {
        rng.next_boolean()
    } else {
        is_solid_state(default_state(below))
    };
    if may_place {
        let state = config.state_provider.get_state(rng, pos.x, pos.y, pos.z);
        region.set_state(pos.x, pos.y, pos.z, state);
    }
}

/// `BambooFeature.place`.
pub fn place_bamboo(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    probability: f32,
) -> bool {
    let mut i = 0;
    if is_air(region, origin.x, origin.y, origin.z)
        && can_survive(state_of("bamboo"), region, origin.x, origin.y, origin.z)
    {
        let j = rng.next_int_bounded(12) + 5;
        if rng.next_float() < probability {
            let k = rng.next_int_bounded(4) + 1;
            for l in (origin.x - k)..=(origin.x + k) {
                for i1 in (origin.z - k)..=(origin.z + k) {
                    let j1 = l - origin.x;
                    let k1 = i1 - origin.z;
                    if j1 * j1 + k1 * k1 <= k * k {
                        let h = region.get_height(
                            super::super::chunk_gen::HeightmapKind::WorldSurface,
                            l,
                            i1,
                        );
                        let state = region.get_state(l, h - 1, i1);
                        if tags::is_in_tag("minecraft:dirt", block_of_state(state)) {
                            region.set_state(l, h - 1, i1, state_of("podzol"));
                        }
                    }
                }
            }
        }
        let mut cursor = origin;
        for _ in 0..j {
            if !is_air(region, cursor.x, cursor.y, cursor.z) {
                break;
            }
            // `BAMBOO_TRUNK` (age=1, leaves=none, stage=0).
            let trunk = state_with(
                block_of_state(state_of("bamboo")),
                &[("age", "1"), ("leaves", "none"), ("stage", "0")],
            )
            .unwrap_or(state_of("bamboo"));
            region.set_state(cursor.x, cursor.y, cursor.z, trunk);
            cursor = cursor.above(1);
        }
        if cursor.y - origin.y >= 3 {
            let final_large = state_with(
                block_of_state(state_of("bamboo")),
                &[("age", "1"), ("leaves", "large"), ("stage", "1")],
            )
            .unwrap_or(trunk_default());
            region.set_state(cursor.x, cursor.y, cursor.z, final_large);
            let below = cursor.below();
            let top_large = state_with(
                block_of_state(state_of("bamboo")),
                &[("age", "1"), ("leaves", "large"), ("stage", "0")],
            )
            .unwrap_or(trunk_default());
            region.set_state(below.x, below.y, below.z, top_large);
            let below2 = below.below();
            let top_small = state_with(
                block_of_state(state_of("bamboo")),
                &[("age", "1"), ("leaves", "small"), ("stage", "0")],
            )
            .unwrap_or(trunk_default());
            region.set_state(below2.x, below2.y, below2.z, top_small);
        }
        i += 1;
    }
    i > 0
}

fn trunk_default() -> u16 {
    state_of("bamboo")
}

/// `LakeFeature.place`.
pub fn place_lake(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &LakeConfig,
) -> bool {
    if origin.y <= region.min_y() + 4 {
        return false;
    }
    let origin = origin.below().below().below().below();
    let mut mask = [false; 2048];
    let i = rng.next_int_bounded(4) + 4;
    for _ in 0..i {
        let d0 = rng.next_double() * 6.0 + 3.0;
        let d1 = rng.next_double() * 4.0 + 2.0;
        let d2 = rng.next_double() * 6.0 + 3.0;
        let d3 = rng.next_double() * (16.0 - d0 - 2.0) + 1.0 + d0 / 2.0;
        let d4 = rng.next_double() * (8.0 - d1 - 4.0) + 2.0 + d1 / 2.0;
        let d5 = rng.next_double() * (16.0 - d2 - 2.0) + 1.0 + d2 / 2.0;
        for l in 1..15 {
            for i1 in 1..15 {
                for j1 in 1..7 {
                    let d6 = (l as f64 - d3) / (d0 / 2.0);
                    let d7 = (j1 as f64 - d4) / (d1 / 2.0);
                    let d8 = (i1 as f64 - d5) / (d2 / 2.0);
                    let d9 = d6 * d6 + d7 * d7 + d8 * d8;
                    if d9 < 1.0 {
                        mask[((l * 16 + i1) * 8 + j1) as usize] = true;
                    }
                }
            }
        }
    }
    let fluid_state = config.fluid.get_state(rng, origin.x, origin.y, origin.z);
    let mut ok = true;
    'outer: for k1 in 0..16 {
        for k in 0..16 {
            for l2 in 0..8 {
                let flag = !mask[((k1 * 16 + k) * 8 + l2) as usize]
                    && (k1 < 15 && mask[(((k1 + 1) * 16 + k) * 8 + l2) as usize]
                        || k1 > 0 && mask[(((k1 - 1) * 16 + k) * 8 + l2) as usize]
                        || k < 15 && mask[((k1 * 16 + k + 1) * 8 + l2) as usize]
                        || k > 0 && mask[((k1 * 16 + (k - 1)) * 8 + l2) as usize]
                        || l2 < 7 && mask[((k1 * 16 + k) * 8 + l2 + 1) as usize]
                        || l2 > 0 && mask[((k1 * 16 + k) * 8 + (l2 - 1)) as usize]);
                if flag {
                    let p = origin.offset(k1, l2, k);
                    let state = region.get_state(p.x, p.y, p.z);
                    if l2 >= 4 && is_liquid_state(state) {
                        ok = false;
                        break 'outer;
                    }
                    if l2 < 4 && !is_solid_state(state) && state != fluid_state {
                        ok = false;
                        break 'outer;
                    }
                }
            }
        }
    }
    if !ok {
        return false;
    }
    let cave_air = cave_air_state();
    for l1 in 0..16 {
        for i2 in 0..16 {
            for i3 in 0..8 {
                if mask[((l1 * 16 + i2) * 8 + i3) as usize] {
                    let p = origin.offset(l1, i3, i2);
                    if can_replace_lake(region.get_state(p.x, p.y, p.z)) {
                        let flag1 = i3 >= 4;
                        region.set_state(p.x, p.y, p.z, if flag1 { cave_air } else { fluid_state });
                    }
                }
            }
        }
    }
    let barrier_state = config.barrier.get_state(rng, origin.x, origin.y, origin.z);
    if !crate::world::block::is_air_state(barrier_state) {
        for j2 in 0..16 {
            for j3 in 0..16 {
                for l3 in 0..8 {
                    let flag2 = !mask[((j2 * 16 + j3) * 8 + l3) as usize]
                        && (j2 < 15 && mask[(((j2 + 1) * 16 + j3) * 8 + l3) as usize]
                            || j2 > 0 && mask[(((j2 - 1) * 16 + j3) * 8 + l3) as usize]
                            || j3 < 15 && mask[((j2 * 16 + j3 + 1) * 8 + l3) as usize]
                            || j3 > 0 && mask[((j2 * 16 + (j3 - 1)) * 8 + l3) as usize]
                            || l3 < 7 && mask[((j2 * 16 + j3) * 8 + l3 + 1) as usize]
                            || l3 > 0 && mask[((j2 * 16 + j3) * 8 + (l3 - 1)) as usize]);
                    if flag2 && (l3 < 4 || rng.next_int_bounded(2) != 0) {
                        let p = origin.offset(j2, l3, j3);
                        let state = region.get_state(p.x, p.y, p.z);
                        if is_solid_state(state) && !in_tag_lava_pool_cannot_replace(state) {
                            region.set_state(p.x, p.y, p.z, barrier_state);
                        }
                    }
                }
            }
        }
    }
    if block_is(fluid_state, "water") {
        for k2 in 0..16 {
            for k3 in 0..16 {
                let p = origin.offset(k2, 4, k3);
                let biome = region.biome_at(p.x, p.y, p.z);
                let cold = crate::world::gen::biome::biome_registry()
                    .ok()
                    .and_then(|r| r.biome(biome))
                    .map(|b| b.cold_enough_to_snow(p.x, p.y, p.z))
                    .unwrap_or(false);
                if cold && can_replace_lake(region.get_state(p.x, p.y, p.z)) {
                    region.set_state(p.x, p.y, p.z, state_of("ice"));
                }
            }
        }
    }
    true
}

/// `LakeFeature.canReplaceBlock` : `!FEATURES_CANNOT_REPLACE`.
fn can_replace_lake(state: u16) -> bool {
    !tags::is_in_tag("minecraft:features_cannot_replace", block_of_state(state))
}

/// `lava_pool_stone_cannot_replace` (approximation : features_cannot_replace +
/// feuilles + logs, comme Vanilla).
fn in_tag_lava_pool_cannot_replace(state: u16) -> bool {
    let block = block_of_state(state);
    tags::is_in_tag("minecraft:features_cannot_replace", block)
        || super::super::chunk_gen::is_leaves_state(state)
        || tags::is_in_tag("minecraft:logs", block)
}

/// `SeagrassFeature.place`.
pub fn place_seagrass(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    probability: f32,
) -> bool {
    let mut flag = false;
    let i = rng.next_int_bounded(8) - rng.next_int_bounded(8);
    let j = rng.next_int_bounded(8) - rng.next_int_bounded(8);
    let k = region.get_height(
        super::super::chunk_gen::HeightmapKind::OceanFloor,
        origin.x + i,
        origin.z + j,
    );
    let pos = Pos::new(origin.x + i, k, origin.z + j);
    if block_is(region.get_state(pos.x, pos.y, pos.z), "water") {
        let flag1 = rng.next_double() < probability as f64;
        let state = if flag1 {
            state_of("tall_seagrass")
        } else {
            state_of("seagrass")
        };
        if can_survive(state, region, pos.x, pos.y, pos.z) {
            if flag1 {
                let upper = state_with(block_of_state(state), &[("half", "upper")]);
                let above = pos.above(1);
                if block_is(region.get_state(above.x, above.y, above.z), "water") {
                    region.set_state(pos.x, pos.y, pos.z, state);
                    if let Some(upper) = upper {
                        region.set_state(above.x, above.y, above.z, upper);
                    }
                }
            } else {
                region.set_state(pos.x, pos.y, pos.z, state);
            }
            flag = true;
        }
    }
    flag
}

/// `KelpFeature.place`.
pub fn place_kelp(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    let mut i = 0;
    let j = region.get_height(
        super::super::chunk_gen::HeightmapKind::OceanFloor,
        origin.x,
        origin.z,
    );
    let mut pos = Pos::new(origin.x, j, origin.z);
    if block_is(region.get_state(pos.x, pos.y, pos.z), "water") {
        let k = 1 + rng.next_int_bounded(10);
        let mut l = 0;
        while l <= k {
            let here = region.get_state(pos.x, pos.y, pos.z);
            let above = region.get_state(pos.x, pos.y + 1, pos.z);
            if block_is(here, "water") && block_is(above, "water") {
                if l == k {
                    let age = rng.next_int_bounded(4) + 20;
                    let age_str = age.to_string();
                    let state = state_with(
                        block_of_state(state_of("kelp")),
                        &[("age", age_str.as_str())],
                    )
                    .unwrap_or(state_of("kelp"));
                    region.set_state(pos.x, pos.y, pos.z, state);
                    i += 1;
                } else {
                    region.set_state(pos.x, pos.y, pos.z, state_of("kelp_plant"));
                }
            } else if l > 0 {
                let below = pos.below();
                let below_below = region.get_state(below.x, below.y - 1, below.z);
                if can_survive(state_of("kelp"), region, below.x, below.y, below.z)
                    && !block_is(below_below, "kelp")
                {
                    let age = rng.next_int_bounded(4) + 20;
                    let age_str = age.to_string();
                    let state = state_with(
                        block_of_state(state_of("kelp")),
                        &[("age", age_str.as_str())],
                    )
                    .unwrap_or(state_of("kelp"));
                    region.set_state(below.x, below.y, below.z, state);
                    i += 1;
                }
                break;
            }
            pos = pos.above(1);
            l += 1;
        }
    }
    i > 0
}

/// `SnowAndFreezeFeature.place` (+ `Biome.shouldFreeze`/`shouldSnow`).
pub fn place_freeze_top_layer(region: &mut WorldGenRegion, origin: Pos) -> bool {
    for i in 0..16 {
        for j in 0..16 {
            let x = origin.x + i;
            let z = origin.z + j;
            let h = region.get_height(super::super::chunk_gen::HeightmapKind::MotionBlocking, x, z);
            let top = Pos::new(x, h, z);
            let below = top.below();
            let biome_id = region.biome_at(top.x, top.y, top.z);
            let (cold, _) = match crate::world::gen::biome::biome_registry()
                .ok()
                .and_then(|r| r.biome(biome_id))
            {
                Some(b) => (
                    b.cold_enough_to_snow(top.x, top.y, top.z),
                    b.should_melt_frozen_ocean_iceberg_slightly(top.x, top.y, top.z),
                ),
                None => (false, false),
            };
            if cold {
                let below_state = region.get_state(below.x, below.y, below.z);
                if block_is(below_state, "water") {
                    region.set_state(below.x, below.y, below.z, state_of("ice"));
                }
            }
            if cold {
                let state = region.get_state(top.x, top.y, top.z);
                if crate::world::block::is_air_state(state)
                    && snow_can_survive(region, below.x, below.y, below.z)
                {
                    region.set_state(top.x, top.y, top.z, state_of("snow"));
                    let below_state = region.get_state(below.x, below.y, below.z);
                    if below_state != 0 {
                        let props = state_properties(below_state);
                        if props.iter().any(|(k, _)| k == "snowy") {
                            if let Some(new_state) =
                                state_with(block_of_state(below_state), &[("snowy", "true")])
                            {
                                region.set_state(below.x, below.y, below.z, new_state);
                            }
                        }
                    }
                }
            }
        }
    }
    true
}

/// `SnowLayerBlock.canSurvive` (approximation par « bloc solide », hors
/// `snow_layer_cannot_survive_on`).
fn snow_can_survive(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    let state = region.get_state(x, y, z);
    let name = crate::minecraft_data::block_name(block_of_state(state));
    if matches!(name, "ice" | "packed_ice" | "barrier") {
        return false;
    }
    if matches!(name, "honey_block" | "soul_sand" | "mud") {
        return true;
    }
    is_solid_state(state)
}

/// `DiskFeature.place`.
pub fn place_disk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &DiskConfig,
) -> bool {
    let mut flag = false;
    let i = origin.y;
    let j = i + config.half_height;
    let k = i - config.half_height - 1;
    let l = config.radius.sample(rng);
    for x in (origin.x - l)..=(origin.x + l) {
        for z in (origin.z - l)..=(origin.z + l) {
            let i1 = x - origin.x;
            let j1 = z - origin.z;
            if i1 * i1 + j1 * j1 > l * l {
                continue;
            }
            let mut y = j;
            while y > k {
                if config.target.test(region, x, y, z) {
                    let state = config
                        .state_provider
                        .get_state_in_level(region, rng, x, y, z);
                    region.set_state(x, y, z, state);
                    flag = true;
                }
                y -= 1;
            }
        }
    }
    flag
}

/// `SpringFeature.place`.
pub fn place_spring(region: &mut WorldGenRegion, origin: Pos, config: &SpringConfig) -> bool {
    let above = block_of_state(region.get_state(origin.x, origin.y + 1, origin.z));
    if !config.valid_blocks.contains(&above) {
        return false;
    }
    if config.requires_block_below
        && !config
            .valid_blocks
            .contains(&block_of_state(region.get_state(
                origin.x,
                origin.y - 1,
                origin.z,
            )))
    {
        return false;
    }
    let state = region.get_state(origin.x, origin.y, origin.z);
    let block = block_of_state(state);
    if !crate::world::block::is_air_state(state) && !config.valid_blocks.contains(&block) {
        return false;
    }
    let mut j = 0;
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)] {
        let y = origin.y - if (dx, dz) == (0, 0) { 1 } else { 0 };
        if config
            .valid_blocks
            .contains(&block_of_state(region.get_state(
                origin.x + dx,
                y,
                origin.z + dz,
            )))
        {
            j += 1;
        }
    }
    let mut k = 0;
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)] {
        let y = origin.y - if (dx, dz) == (0, 0) { 1 } else { 0 };
        if crate::world::block::is_air_state(region.get_state(origin.x + dx, y, origin.z + dz)) {
            k += 1;
        }
    }
    if j == config.rock_count && k == config.hole_count {
        region.set_state(origin.x, origin.y, origin.z, config.state);
        true
    } else {
        false
    }
}

/// `SeaPickleFeature.place`.
pub fn place_sea_pickle(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    count: i32,
) -> bool {
    let mut i = 0;
    for _ in 0..count {
        let l = rng.next_int_bounded(8) - rng.next_int_bounded(8);
        let i1 = rng.next_int_bounded(8) - rng.next_int_bounded(8);
        let j1 = region.get_height(
            super::super::chunk_gen::HeightmapKind::OceanFloor,
            origin.x + l,
            origin.z + i1,
        );
        let pos = Pos::new(origin.x + l, j1, origin.z + i1);
        let pickles = rng.next_int_bounded(4) + 1;
        let pickles_str = pickles.to_string();
        let state = state_with(
            block_of_state(state_of("sea_pickle")),
            &[("pickles", pickles_str.as_str())],
        )
        .unwrap_or(state_of("sea_pickle"));
        if block_is(region.get_state(pos.x, pos.y, pos.z), "water")
            && can_survive(state, region, pos.x, pos.y, pos.z)
        {
            region.set_state(pos.x, pos.y, pos.z, state);
            i += 1;
        }
    }
    i > 0
}

/// `VinesFeature.place`.
pub fn place_vines(region: &mut WorldGenRegion, _rng: &mut Rng, origin: Pos) -> bool {
    if !is_air(region, origin.x, origin.y, origin.z) {
        return false;
    }
    // `Direction.values()` : DOWN, UP, NORTH, SOUTH, WEST, EAST (DOWN exclu).
    let candidates = [
        ((0, 1, 0), "bottom", (0, -1, 0)),
        ((0, 0, -1), "north", (0, 0, 1)),
        ((0, 0, 1), "south", (0, 0, -1)),
        ((-1, 0, 0), "west", (1, 0, 0)),
        ((1, 0, 0), "east", (-1, 0, 0)),
    ];
    for ((dx, dy, dz), prop, (nx, ny, nz)) in candidates {
        let neighbor = region.get_state(origin.x + dx, origin.y + dy, origin.z + dz);
        if is_solid_state(neighbor)
            || is_solid_state(region.get_state(origin.x + nx, origin.y + ny, origin.z + nz))
        {
            let state = state_with(block_of_state(state_of("vine")), &[(prop, "true")])
                .unwrap_or(state_of("vine"));
            region.set_state(origin.x, origin.y, origin.z, state);
            return true;
        }
    }
    false
}

/// `BlockBlobFeature.place` (`forest_rock`).
pub fn place_block_blob(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    mut origin: Pos,
    state: u16,
) -> bool {
    while origin.y > region.min_y() + 3 {
        if !is_air(region, origin.x, origin.y - 1, origin.z) {
            let below = region.get_state(origin.x, origin.y - 1, origin.z);
            if tags::is_in_tag("minecraft:dirt", block_of_state(below))
                || tags::is_in_tag("minecraft:base_stone_overworld", block_of_state(below))
            {
                break;
            }
        }
        origin = origin.below();
    }
    if origin.y <= region.min_y() + 3 {
        return false;
    }
    for _ in 0..3 {
        let i = rng.next_int_bounded(2);
        let j = rng.next_int_bounded(2);
        let k = rng.next_int_bounded(2);
        let f = (i + j + k) as f32 * 0.333 + 0.5;
        for x in (origin.x - i)..=(origin.x + i) {
            for y in (origin.y - j)..=(origin.y + j) {
                for z in (origin.z - k)..=(origin.z + k) {
                    let dx = x - origin.x;
                    let dy = y - origin.y;
                    let dz = z - origin.z;
                    if (dx * dx + dy * dy + dz * dz) as f64 <= (f * f) as f64 {
                        region.set_state(x, y, z, state);
                    }
                }
            }
        }
        origin = origin.offset(
            -1 + rng.next_int_bounded(2),
            -rng.next_int_bounded(2),
            -1 + rng.next_int_bounded(2),
        );
    }
    true
}

/// `HugeBrown/RedMushroomFeature.place` (`AbstractHugeMushroomFeature`).
pub fn place_huge_mushroom(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &HugeMushroomConfig,
    brown: bool,
) -> bool {
    let height = {
        let mut i = rng.next_int_bounded(3) + 4;
        if rng.next_int_bounded(12) == 0 {
            i *= 2;
        }
        i
    };
    if !huge_mushroom_valid(region, origin, height, config, brown) {
        return false;
    }
    if brown {
        huge_brown_cap(region, rng, origin, height, config);
    } else {
        huge_red_cap(region, rng, origin, height, config);
    }
    for i in 0..height {
        let p = origin.above(i);
        let state = region.get_state(p.x, p.y, p.z);
        if !is_solid_state(state) {
            let stem = config
                .stem_provider
                .get_state(rng, origin.x, origin.y, origin.z);
            region.set_state(p.x, p.y, p.z, stem);
        }
    }
    true
}

fn huge_mushroom_valid(
    region: &WorldGenRegion,
    origin: Pos,
    height: i32,
    config: &HugeMushroomConfig,
    brown: bool,
) -> bool {
    if origin.y < region.min_y() + 1 || origin.y + height + 1 >= region.max_y() {
        return false;
    }
    let below = region.get_state(origin.x, origin.y - 1, origin.z);
    if !tags::is_in_tag("minecraft:dirt", block_of_state(below))
        && !tags::is_in_tag("minecraft:mushroom_grow_block", block_of_state(below))
    {
        return false;
    }
    for j in 0..=height {
        let k = if brown {
            if j <= 3 {
                0
            } else {
                config.foliage_radius
            }
        } else if j < height && j >= height - 3 {
            config.foliage_radius
        } else if j == height {
            config.foliage_radius
        } else {
            0
        };
        for l in -k..=k {
            for i1 in -k..=k {
                let state = region.get_state(origin.x + l, origin.y + j, origin.z + i1);
                if !crate::world::block::is_air_state(state)
                    && !super::super::chunk_gen::is_leaves_state(state)
                {
                    return false;
                }
            }
        }
    }
    true
}

fn huge_brown_cap(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    height: i32,
    config: &HugeMushroomConfig,
) {
    let i = config.foliage_radius;
    for j in -i..=i {
        for k in -i..=i {
            let flag = j == -i;
            let flag1 = j == i;
            let flag2 = k == -i;
            let flag3 = k == i;
            let flag4 = flag || flag1;
            let flag5 = flag2 || flag3;
            if flag4 && flag5 {
                continue;
            }
            let p = origin.offset(j, height, k);
            if is_solid_state(region.get_state(p.x, p.y, p.z)) {
                continue;
            }
            let flag6 = flag || (flag5 && j == 1 - i);
            let flag7 = flag1 || (flag5 && j == i - 1);
            let flag8 = flag2 || (flag4 && k == 1 - i);
            let flag9 = flag3 || (flag4 && k == i - 1);
            let base = config
                .cap_provider
                .get_state(rng, origin.x, origin.y, origin.z);
            let props: Vec<(String, String)> = vec![
                ("west".to_string(), flag6.to_string()),
                ("east".to_string(), flag7.to_string()),
                ("north".to_string(), flag8.to_string()),
                ("south".to_string(), flag9.to_string()),
            ];
            let refs: Vec<(&str, &str)> = props
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            let state = state_with(block_of_state(base), &refs).unwrap_or(base);
            region.set_state(p.x, p.y, p.z, state);
        }
    }
}

fn huge_red_cap(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    height: i32,
    config: &HugeMushroomConfig,
) {
    for i in (height - 3)..=height {
        let j = if i < height {
            config.foliage_radius
        } else {
            config.foliage_radius - 1
        };
        let k = config.foliage_radius - 2;
        for l in -j..=j {
            for i1 in -j..=j {
                let flag = l == -j;
                let flag1 = l == j;
                let flag2 = i1 == -j;
                let flag3 = i1 == j;
                let flag4 = flag || flag1;
                let flag5 = flag2 || flag3;
                if i < height || flag4 != flag5 {
                    let p = origin.offset(l, i, i1);
                    if is_solid_state(region.get_state(p.x, p.y, p.z)) {
                        continue;
                    }
                    let base = config
                        .cap_provider
                        .get_state(rng, origin.x, origin.y, origin.z);
                    let props: Vec<(String, String)> = vec![
                        ("up".to_string(), (i >= height - 1).to_string()),
                        ("west".to_string(), (l < -k).to_string()),
                        ("east".to_string(), (l > k).to_string()),
                        ("north".to_string(), (i1 < -k).to_string()),
                        ("south".to_string(), (i1 > k).to_string()),
                    ];
                    let refs: Vec<(&str, &str)> = props
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str()))
                        .collect();
                    let state = state_with(block_of_state(base), &refs).unwrap_or(base);
                    region.set_state(p.x, p.y, p.z, state);
                }
            }
        }
    }
}

/// `DesertWellFeature.place`.
pub fn place_desert_well(region: &mut WorldGenRegion, rng: &mut Rng, mut origin: Pos) -> bool {
    origin = origin.above(1);
    while is_air(region, origin.x, origin.y, origin.z) && origin.y > region.min_y() + 2 {
        origin = origin.below();
    }
    if !block_is(region.get_state(origin.x, origin.y, origin.z), "sand") {
        return false;
    }
    for i in -2..=2 {
        for j in -2..=2 {
            if is_air(region, origin.x + i, origin.y - 1, origin.z + j)
                && is_air(region, origin.x + i, origin.y - 2, origin.z + j)
            {
                return false;
            }
        }
    }
    let sandstone = state_of("sandstone");
    let sand = state_of("sand");
    let water = state_of("water");
    let slab = state_of("sandstone_slab");
    for l in -2..=0 {
        for i1 in -2..=2 {
            for k in -2..=2 {
                region.set_state(origin.x + i1, origin.y + l, origin.z + k, sandstone);
            }
        }
    }
    region.set_state(origin.x, origin.y, origin.z, water);
    for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        region.set_state(origin.x + dx, origin.y, origin.z + dz, water);
    }
    let below = origin.below();
    region.set_state(below.x, below.y, below.z, sand);
    for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        region.set_state(below.x + dx, below.y, below.z + dz, sand);
    }
    for j1 in -2..=2 {
        for i2 in -2..=2 {
            if j1 == -2 || j1 == 2 || i2 == -2 || i2 == 2 {
                region.set_state(origin.x + j1, origin.y + 1, origin.z + i2, sandstone);
            }
        }
    }
    region.set_state(origin.x + 2, origin.y + 1, origin.z, slab);
    region.set_state(origin.x - 2, origin.y + 1, origin.z, slab);
    region.set_state(origin.x, origin.y + 1, origin.z + 2, slab);
    region.set_state(origin.x, origin.y + 1, origin.z - 2, slab);
    for k1 in -1..=1 {
        for j2 in -1..=1 {
            if k1 == 0 && j2 == 0 {
                region.set_state(origin.x + k1, origin.y + 4, origin.z + j2, sandstone);
            } else {
                region.set_state(origin.x + k1, origin.y + 4, origin.z + j2, slab);
            }
        }
    }
    for l1 in 1..=3 {
        region.set_state(origin.x - 1, origin.y + l1, origin.z - 1, sandstone);
        region.set_state(origin.x - 1, origin.y + l1, origin.z + 1, sandstone);
        region.set_state(origin.x + 1, origin.y + l1, origin.z - 1, sandstone);
        region.set_state(origin.x + 1, origin.y + l1, origin.z + 1, sandstone);
    }
    let list = [
        origin,
        origin.offset(1, 0, 0),
        origin.offset(0, 0, 1),
        origin.offset(-1, 0, 0),
        origin.offset(0, 0, -1),
    ];
    let a = list[rng.next_int_bounded(5) as usize].below();
    let b = list[rng.next_int_bounded(5) as usize].below().below();
    region.set_state(a.x, a.y, a.z, state_of("suspicious_sand"));
    region.set_state(b.x, b.y, b.z, state_of("suspicious_sand"));
    true
}

/// `MonsterRoomFeature.place` (sans entités : spawner + coffre posés en blocs).
pub fn place_monster_room(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    let j = rng.next_int_bounded(2) + 2;
    let k = -j - 1;
    let l = j + 1;
    let k1 = rng.next_int_bounded(2) + 2;
    let l1 = -k1 - 1;
    let i2 = k1 + 1;
    let mut j2 = 0;
    for k2 in k..=l {
        for l2 in -1..=4 {
            for i3 in l1..=i2 {
                let p = origin.offset(k2, l2, i3);
                let flag = is_solid_state(region.get_state(p.x, p.y, p.z));
                if l2 == -1 && !flag {
                    return false;
                }
                if l2 == 4 && !flag {
                    return false;
                }
                if (k2 == k || k2 == l || i3 == l1 || i3 == i2)
                    && l2 == 0
                    && is_air(region, p.x, p.y, p.z)
                    && is_air(region, p.x, p.y + 1, p.z)
                {
                    j2 += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&j2) {
        return false;
    }
    let cave_air = cave_air_state();
    for k3 in k..=l {
        for i4 in (3..=-1).rev() {
            for k4 in l1..=i2 {
                let p = origin.offset(k3, i4, k4);
                let state = region.get_state(p.x, p.y, p.z);
                if k3 != k && i4 != -1 && k4 != l1 && k3 != l && i4 != 4 && k4 != i2 {
                    if !block_is(state, "chest") && !block_is(state, "spawner") {
                        region.set_state(p.x, p.y, p.z, cave_air);
                    }
                } else if p.y >= region.min_y()
                    && !is_solid_state(region.get_state(p.x, p.y - 1, p.z))
                {
                    region.set_state(p.x, p.y, p.z, cave_air);
                } else if is_solid_state(state) && !block_is(state, "chest") {
                    if i4 == -1 && rng.next_int_bounded(4) != 0 {
                        region.set_state(p.x, p.y, p.z, state_of("mossy_cobblestone"));
                    } else {
                        region.set_state(p.x, p.y, p.z, state_of("cobblestone"));
                    }
                }
            }
        }
    }
    let mut placed_chest = false;
    for _ in 0..2 {
        for _ in 0..3 {
            let l4 = origin.x + rng.next_int_bounded(j * 2 + 1) - j;
            let i5 = origin.y;
            let j5 = origin.z + rng.next_int_bounded(k1 * 2 + 1) - k1;
            let p = Pos::new(l4, i5, j5);
            if is_air(region, p.x, p.y, p.z) {
                let mut j3 = 0;
                for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
                    if is_solid_state(region.get_state(p.x + dx, p.y, p.z + dz)) {
                        j3 += 1;
                    }
                }
                if j3 == 1 {
                    region.set_state(p.x, p.y, p.z, state_of("chest"));
                    // `setLootTable(level, random, pos, loot)` : consomme un `nextLong`.
                    let _ = rng.next_long();
                    placed_chest = true;
                    break;
                }
            }
        }
        if placed_chest {
            break;
        }
    }
    region.set_state(origin.x, origin.y, origin.z, state_of("spawner"));
    // `SpawnerBlockEntity.setEntityId(randomEntityId(random), random)` :
    // `Util.getRandom(MOBS, random)` = `nextInt(4)`.
    let _ = rng.next_int_bounded(4);
    true
}

/// `UnderwaterMagmaFeature.place`.
pub fn place_underwater_magma(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &UnderwaterMagmaConfig,
) -> bool {
    let Some(floor_y) = underwater_floor_y(region, origin, config.floor_search_range) else {
        return false;
    };
    let floor = Pos::new(origin.x, floor_y, origin.z);
    let r = config.placement_radius;
    let mut placed = 0;
    for x in (floor.x - r)..=(floor.x + r) {
        for y in (floor.y - r)..=(floor.y + r) {
            for z in (floor.z - r)..=(floor.z + r) {
                if rng.next_float() < config.placement_probability
                    && underwater_magma_valid(region, x, y, z)
                {
                    region.set_state(x, y, z, state_of("magma_block"));
                    placed += 1;
                }
            }
        }
    }
    placed > 0
}

/// `Column.scan(…).getFloor()` pour `UnderwaterMagmaFeature`.
fn underwater_floor_y(region: &WorldGenRegion, origin: Pos, range: i32) -> Option<i32> {
    if !block_is(region.get_state(origin.x, origin.y, origin.z), "water") {
        return None;
    }
    // `scanDirection(…, DOWN)` : premier bloc non-eau sous l'origine.
    let mut y = origin.y;
    for _ in 1..=range {
        y -= 1;
        if !block_is(region.get_state(origin.x, y, origin.z), "water") {
            return Some(y);
        }
    }
    None
}

/// `UnderwaterMagmaFeature.isValidPlacement`.
fn underwater_magma_valid(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    if is_water_or_air(region, x, y, z) || is_water_or_air(region, x, y - 1, z) {
        return false;
    }
    for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
        if is_water_or_air(region, x + dx, y, z + dz) {
            return false;
        }
    }
    true
}

fn is_water_or_air(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    let state = region.get_state(x, y, z);
    crate::world::block::is_air_state(state) || block_is(state, "water")
}

/// `MultifaceGrowthFeature.place` (glow lichen / sculk vein).
pub fn place_multiface_growth(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &MultifaceGrowthConfig,
) -> bool {
    let state = region.get_state(origin.x, origin.y, origin.z);
    if !is_air_or_water(state) {
        return false;
    }
    let directions = shuffled_directions(rng, config);
    if place_growth_if_possible(region, rng, origin, state, config, &directions) {
        return true;
    }
    for direction in directions {
        let (dx, dy, dz) = direction.step();
        // `getShuffledDirectionsExcept` est tiré **une fois** par direction
        // extérieure (et non à chaque pas), comme Java : la consommation du
        // RNG doit rester identique pour les features suivantes.
        let others = shuffled_directions_except(rng, direction.opposite(), config);
        // Vanilla 1.20.1 réévalue `origin.relative(direction)` à chaque pas
        // (`setWithOffset(blockpos, direction)` dans la boucle, sans avancer) :
        // les `search_range` tentatives portent sur la **même** position.
        let cursor = origin.offset(dx, dy, dz);
        for _ in 0..config.search_range {
            let state = region.get_state(cursor.x, cursor.y, cursor.z);
            if !is_air_or_water(state) && block_of_state(state) != block_of_state(config.block) {
                break;
            }
            if place_growth_if_possible(region, rng, cursor, state, config, &others) {
                return true;
            }
        }
    }
    false
}

/// `MultifaceGrowthFeature.placeGrowthIfPossible`.
fn place_growth_if_possible(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    existing: u16,
    config: &MultifaceGrowthConfig,
    directions: &[Dir],
) -> bool {
    for direction in directions {
        let (dx, dy, dz) = direction.step();
        let neighbor = region.get_state(pos.x + dx, pos.y + dy, pos.z + dz);
        if config.can_be_placed_on.contains(&block_of_state(neighbor)) {
            let Some(state) =
                multiface_state_for_placement(region, existing, pos, *direction, config)
            else {
                return false;
            };
            region.set_state(pos.x, pos.y, pos.z, state);
            // `if (random.nextFloat() < chanceOfSpreading) spreader.spread…`
            // tire toujours le float, même quand la chance vaut 0 (sculk).
            if rng.next_float() < config.chance_of_spreading {
                spread_from_face_toward_random_direction(
                    region, rng, pos, state, *direction, config,
                );
            }
            return true;
        }
    }
    false
}

/// `MultifaceBlock.getStateForPlacement(state, level, pos, direction)`.
fn multiface_state_for_placement(
    region: &WorldGenRegion,
    existing: u16,
    pos: Pos,
    direction: Dir,
    config: &MultifaceGrowthConfig,
) -> Option<u16> {
    let block = block_of_state(config.block);
    if !multiface_valid_state_for_placement(region, existing, pos, direction, config) {
        return None;
    }
    let state = if block_of_state(existing) == block {
        existing
    } else if is_water_source(region, pos.x, pos.y, pos.z)
        && state_with(block, &[("waterlogged", "true")]).is_some()
    {
        // `isWaterloggable() && fluidState.isSourceOfType(WATER)`.
        state_with(block, &[("waterlogged", "true")])?
    } else {
        default_state(block)
    };
    state_with_over(state, &[(face_name(direction), "true")])
}

/// `MultifaceBlock.isValidStateForPlacement`.
fn multiface_valid_state_for_placement(
    region: &WorldGenRegion,
    state: u16,
    pos: Pos,
    direction: Dir,
    config: &MultifaceGrowthConfig,
) -> bool {
    let block = block_of_state(config.block);
    let supported = state_with(block, &[(face_name(direction), "true")]).is_some();
    let occupied = block_of_state(state) == block && multiface_has_face(state, direction);
    if !supported || occupied {
        return false;
    }
    let (dx, dy, dz) = direction.step();
    let neighbor = region.get_state(pos.x + dx, pos.y + dy, pos.z + dz);
    // `canAttachTo(level, direction, relative(pos, direction), state)` teste
    // `isFaceFull(shape, direction.getOpposite())`.
    is_full_face(neighbor, direction.opposite())
}

/// `Block.isFaceFull(shape, face)` : une boîte couvre toute la face.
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

fn multiface_has_face(state: u16, direction: Dir) -> bool {
    state_properties(state)
        .iter()
        .any(|(k, v)| k == face_name(direction) && v == "true")
}

fn is_water_source(region: &WorldGenRegion, x: i32, y: i32, z: i32) -> bool {
    let state = region.get_state(x, y, z);
    if !block_is(state, "water") {
        return false;
    }
    matches!(
        crate::world::block::property(state, "level"),
        None | Some("0")
    )
}

/// `MultifaceSpreader.spreadFromFaceTowardRandomDirection` : `Direction.allShuffled`
/// (5 `nextInt`, consommation RNG fidèle) puis première propagation possible.
fn spread_from_face_toward_random_direction(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    pos: Pos,
    state: u16,
    face: Dir,
    config: &MultifaceGrowthConfig,
) {
    for toward in all_shuffled_directions(rng) {
        if spread_from_face_toward_direction(region, pos, state, face, toward, config) {
            return;
        }
    }
}

/// `MultifaceSpreader.spreadFromFaceTowardDirection`.
fn spread_from_face_toward_direction(
    region: &mut WorldGenRegion,
    pos: Pos,
    state: u16,
    face: Dir,
    toward: Dir,
    config: &MultifaceGrowthConfig,
) -> bool {
    if dir_axis(toward) == dir_axis(face) {
        return false;
    }
    if !(multiface_has_face(state, face) && !multiface_has_face(state, toward)) {
        return false;
    }
    for spread_type in [
        SpreadType::SamePosition,
        SpreadType::SamePlane,
        SpreadType::WrapAround,
    ] {
        let (target, target_face) = spread_type.target(pos, toward, face);
        if can_spread_into(region, target, target_face, config) {
            return spread_to_face(region, target, target_face, config);
        }
    }
    false
}

fn can_spread_into(
    region: &WorldGenRegion,
    pos: Pos,
    face: Dir,
    config: &MultifaceGrowthConfig,
) -> bool {
    let state = region.get_state(pos.x, pos.y, pos.z);
    let block = block_of_state(config.block);
    let replaceable = crate::world::block::is_air_state(state)
        || block_of_state(state) == block
        || is_water_source(region, pos.x, pos.y, pos.z);
    replaceable && multiface_valid_state_for_placement(region, state, pos, face, config)
}

/// `MultifaceSpreader.spreadToFace` (pose via `placeBlock`).
fn spread_to_face(
    region: &mut WorldGenRegion,
    pos: Pos,
    face: Dir,
    config: &MultifaceGrowthConfig,
) -> bool {
    let existing = region.get_state(pos.x, pos.y, pos.z);
    let Some(state) = multiface_state_for_placement(region, existing, pos, face, config) else {
        return false;
    };
    region.set_state(pos.x, pos.y, pos.z, state);
    true
}

/// `MultifaceSpreader.SpreadType` (`SAME_POSITION`, `SAME_PLANE`, `WRAP_AROUND`).
#[derive(Clone, Copy)]
enum SpreadType {
    SamePosition,
    SamePlane,
    WrapAround,
}

impl SpreadType {
    fn target(self, pos: Pos, toward: Dir, face: Dir) -> (Pos, Dir) {
        let (tx, ty, tz) = toward.step();
        let (fx, fy, fz) = face.step();
        match self {
            SpreadType::SamePosition => (pos, toward),
            SpreadType::SamePlane => (pos.offset(tx, ty, tz), face),
            SpreadType::WrapAround => {
                (pos.offset(tx, ty, tz).offset(fx, fy, fz), toward.opposite())
            }
        }
    }
}

fn dir_axis(direction: Dir) -> u8 {
    match direction {
        Dir::Up | Dir::Down => 0,
        Dir::East | Dir::West => 1,
        Dir::North | Dir::South => 2,
    }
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

/// `MultifaceGrowthConfiguration.validDirections` : seules les faces autorisées
/// (`can_place_on_ceiling` → UP, `floor` → DOWN, `wall` → horizontales) sont
/// tirées, dans l'ordre de l'`EnumSet` Java (UP, DOWN, NORTH, SOUTH, WEST,
/// EAST). Le nombre de tirages du shuffle en dépend.
fn valid_directions(config: &MultifaceGrowthConfig) -> Vec<Dir> {
    let mut list = Vec::with_capacity(6);
    if config.can_place_on_ceiling {
        list.push(Dir::Up);
    }
    if config.can_place_on_floor {
        list.push(Dir::Down);
    }
    if config.can_place_on_wall {
        list.extend([Dir::North, Dir::South, Dir::West, Dir::East]);
    }
    list
}

/// `Direction.allShuffled` (spreader) : les **six** directions, contrairement
/// aux `validDirections` de la configuration.
fn all_shuffled_directions(rng: &mut Rng) -> Vec<Dir> {
    let mut list = vec![
        Dir::Down,
        Dir::Up,
        Dir::North,
        Dir::South,
        Dir::West,
        Dir::East,
    ];
    shuffle_dirs(&mut list, rng);
    list
}

/// `MultifaceGrowthConfiguration.getShuffledDirections`.
fn shuffled_directions(rng: &mut Rng, config: &MultifaceGrowthConfig) -> Vec<Dir> {
    let mut list = valid_directions(config);
    shuffle_dirs(&mut list, rng);
    list
}

fn shuffled_directions_except(
    rng: &mut Rng,
    except: Dir,
    config: &MultifaceGrowthConfig,
) -> Vec<Dir> {
    let mut list: Vec<Dir> = valid_directions(config)
        .into_iter()
        .filter(|d| *d != except)
        .collect();
    shuffle_dirs(&mut list, rng);
    list
}

fn shuffle_dirs(list: &mut [Dir], rng: &mut Rng) {
    for i in (1..list.len()).rev() {
        let j = rng.next_int_bounded(i as i32 + 1) as usize;
        list.swap(i, j);
    }
}

fn is_air_or_water(state: u16) -> bool {
    crate::world::block::is_air_state(state) || block_is(state, "water")
}

// ─────────────────────────────────────────────────────────────────────────────
// `vegetation_patch` / `waterlogged_vegetation_patch`
// ─────────────────────────────────────────────────────────────────────────────

/// `java.util.HashSet<BlockPos>` : l'ordre d'itération de `distributeVegetation`
/// (et donc la consommation du RNG) dépend de la table de hachage Java. On
/// reproduit `HashMap` (capacité 16, facteur 0,75, `hash = h ^ (h >>> 16)`,
/// redimensionnement par scission ordonnée) plutôt que le `HashSet` de Rust.
struct JavaPosSet {
    table: Vec<Vec<Pos>>,
    capacity: usize,
    size: usize,
}

impl JavaPosSet {
    fn new() -> Self {
        Self {
            table: vec![Vec::new(); 16],
            capacity: 16,
            size: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// `Vec3i.hashCode()` = `(y + z * 31) * 31 + x`, puis `HashMap.hash`.
    fn spread_hash(pos: Pos) -> u32 {
        let h = pos
            .y
            .wrapping_add(pos.z.wrapping_mul(31))
            .wrapping_mul(31)
            .wrapping_add(pos.x);
        let u = h as u32;
        u ^ (u >> 16)
    }

    fn insert(&mut self, pos: Pos) {
        let index = Self::spread_hash(pos) as usize & (self.capacity - 1);
        if !self.table[index].contains(&pos) {
            self.table[index].push(pos);
            self.size += 1;
        }
        if self.size > self.capacity * 3 / 4 {
            self.resize();
        }
    }

    /// `HashMap.resize()` 1.8 : chaque seau est scindé en `lo`/`hi` en
    /// conservant l'ordre relatif.
    fn resize(&mut self) {
        let old_capacity = self.capacity;
        let old = std::mem::replace(&mut self.table, vec![Vec::new(); old_capacity * 2]);
        self.capacity = old_capacity * 2;
        for (j, bucket) in old.into_iter().enumerate() {
            if bucket.is_empty() {
                continue;
            }
            let mut lo = Vec::new();
            let mut hi = Vec::new();
            for pos in bucket {
                if Self::spread_hash(pos) as usize & old_capacity == 0 {
                    lo.push(pos);
                } else {
                    hi.push(pos);
                }
            }
            self.table[j] = lo;
            self.table[j + old_capacity] = hi;
        }
    }

    fn iter(&self) -> impl Iterator<Item = Pos> + '_ {
        self.table.iter().flatten().copied()
    }
}

/// `VegetationPatchFeature.place`.
pub fn place_vegetation_patch(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &VegetationPatchConfig,
) -> bool {
    let radius_x = config.xz_radius.sample(rng) + 1;
    let radius_z = config.xz_radius.sample(rng) + 1;
    let set = place_ground_patch(region, rng, origin, config, radius_x, radius_z);
    distribute_patch_vegetation(region, rng, config, &set);
    !set.is_empty()
}

/// `VegetationPatchFeature.placeGroundPatch` (et la surcharge waterlogged).
fn place_ground_patch(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &VegetationPatchConfig,
    radius_x: i32,
    radius_z: i32,
) -> JavaPosSet {
    let (dx, dy, dz) = config.surface.step();
    let mut set = JavaPosSet::new();
    for i in -radius_x..=radius_x {
        let edge_x = i == -radius_x || i == radius_x;
        for j in -radius_z..=radius_z {
            let edge_z = j == -radius_z || j == radius_z;
            let edge = edge_x || edge_z;
            let corner = edge_x && edge_z;
            let side = edge && !corner;
            if corner {
                continue;
            }
            if side
                && !(config.extra_edge_column_chance != 0.0
                    && !(rng.next_float() > config.extra_edge_column_chance))
            {
                continue;
            }
            let mut cursor = origin.offset(i, 0, j);
            let mut k = 0;
            while crate::world::block::is_air_state(region.get_state(cursor.x, cursor.y, cursor.z))
                && k < config.vertical_range
            {
                cursor = cursor.offset(dx, dy, dz);
                k += 1;
            }
            let mut i1 = 0;
            while !crate::world::block::is_air_state(region.get_state(cursor.x, cursor.y, cursor.z))
                && i1 < config.vertical_range
            {
                cursor = cursor.offset(-dx, -dy, -dz);
                i1 += 1;
            }
            let above = cursor.offset(dx, dy, dz);
            let support = region.get_state(above.x, above.y, above.z);
            if crate::world::block::is_air_state(region.get_state(cursor.x, cursor.y, cursor.z))
                && is_full_face(support, config.surface.opposite())
            {
                let mut depth = config.depth.sample(rng);
                if config.extra_bottom_block_chance > 0.0
                    && rng.next_float() < config.extra_bottom_block_chance
                {
                    depth += 1;
                }
                if place_patch_ground(region, rng, config, above, depth) {
                    set.insert(above);
                }
            }
        }
    }
    if config.waterlogged {
        // `WaterloggedVegetationPatchFeature.placeGroundPatch` : les colonnes
        // non exposées deviennent de l'eau, et ce sont elles qui reçoivent la
        // végétation.
        let mut covered = JavaPosSet::new();
        for pos in set.iter() {
            if !patch_is_exposed(region, pos) {
                covered.insert(pos);
            }
        }
        for pos in covered.iter() {
            region.set_state(pos.x, pos.y, pos.z, state_of("water"));
        }
        covered
    } else {
        set
    }
}

/// `VegetationPatchFeature.placeGround`.
fn place_patch_ground(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &VegetationPatchConfig,
    start: Pos,
    depth: i32,
) -> bool {
    let (dx, dy, dz) = config.surface.step();
    let mut cursor = start;
    for i in 0..depth {
        let state = config
            .ground_state
            .get_state(rng, cursor.x, cursor.y, cursor.z);
        let existing = region.get_state(cursor.x, cursor.y, cursor.z);
        if block_of_state(state) != block_of_state(existing) {
            if !config.replaceable.contains(&block_of_state(existing)) {
                return i != 0;
            }
            region.set_state(cursor.x, cursor.y, cursor.z, state);
            cursor = cursor.offset(dx, dy, dz);
        }
    }
    true
}

/// `WaterloggedVegetationPatchFeature.isExposed` (N, E, S, W, DOWN).
fn patch_is_exposed(region: &WorldGenRegion, pos: Pos) -> bool {
    [Dir::North, Dir::East, Dir::South, Dir::West, Dir::Down]
        .iter()
        .any(|direction| {
            let (dx, dy, dz) = direction.step();
            let neighbor = Pos::new(pos.x + dx, pos.y + dy, pos.z + dz);
            let state = region.get_state(neighbor.x, neighbor.y, neighbor.z);
            !is_full_face(state, direction.opposite())
        })
}

/// `VegetationPatchFeature.distributeVegetation`.
fn distribute_patch_vegetation(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &VegetationPatchConfig,
    set: &JavaPosSet,
) {
    for pos in set.iter() {
        if config.vegetation_chance > 0.0 && rng.next_float() < config.vegetation_chance {
            if config.waterlogged {
                place_patch_vegetation_waterlogged(region, rng, config, pos);
            } else {
                place_patch_vegetation(region, rng, config, pos);
            }
        }
    }
}

/// `VegetationPatchFeature.placeVegetation`.
fn place_patch_vegetation(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &VegetationPatchConfig,
    pos: Pos,
) -> bool {
    let (dx, dy, dz) = config.surface.opposite().step();
    let target = pos.offset(dx, dy, dz);
    super::place_inline(region, rng, target, &config.vegetation_feature)
}

/// `WaterloggedVegetationPatchFeature.placeVegetation`.
fn place_patch_vegetation_waterlogged(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &VegetationPatchConfig,
    pos: Pos,
) -> bool {
    if place_patch_vegetation(region, rng, config, pos.below()) {
        let state = region.get_state(pos.x, pos.y, pos.z);
        if crate::world::block::property(state, "waterlogged") == Some("false") {
            if let Some(new) = state_with_over(state, &[("waterlogged", "true")]) {
                region.set_state(pos.x, pos.y, pos.z, new);
            }
        }
        true
    } else {
        false
    }
}

/// `BlueIceFeature.place`.
pub fn place_blue_ice(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    let sea_level = region.generator().gen_settings.sea_level;
    if origin.y > sea_level - 1 {
        return false;
    }
    let here = region.get_state(origin.x, origin.y, origin.z);
    let below = region.get_state(origin.x, origin.y - 1, origin.z);
    if !block_is(here, "water") && !block_is(below, "water") {
        return false;
    }
    let mut flag = false;
    for (dx, dy, dz) in [(0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)] {
        if block_is(
            region.get_state(origin.x + dx, origin.y + dy, origin.z + dz),
            "packed_ice",
        ) {
            flag = true;
            break;
        }
    }
    if !flag {
        return false;
    }
    region.set_state(origin.x, origin.y, origin.z, state_of("blue_ice"));
    for _ in 0..200 {
        let j = rng.next_int_bounded(5) - rng.next_int_bounded(6);
        let mut k = 3;
        if j < 2 {
            k += j / 2;
        }
        if k >= 1 {
            let p = origin.offset(
                rng.next_int_bounded(k) - rng.next_int_bounded(k),
                j,
                rng.next_int_bounded(k) - rng.next_int_bounded(k),
            );
            let state = region.get_state(p.x, p.y, p.z);
            if crate::world::block::is_air_state(state)
                || block_is(state, "water")
                || block_is(state, "packed_ice")
                || block_is(state, "ice")
            {
                for (dx, dy, dz) in [
                    (0, -1, 0),
                    (0, 1, 0),
                    (0, 0, -1),
                    (0, 0, 1),
                    (-1, 0, 0),
                    (1, 0, 0),
                ] {
                    if block_is(region.get_state(p.x + dx, p.y + dy, p.z + dz), "blue_ice") {
                        region.set_state(p.x, p.y, p.z, state_of("blue_ice"));
                        break;
                    }
                }
            }
        }
    }
    true
}

/// `IceSpikeFeature.place`.
pub fn place_ice_spike(region: &mut WorldGenRegion, rng: &mut Rng, mut origin: Pos) -> bool {
    while is_air(region, origin.x, origin.y, origin.z) && origin.y > region.min_y() + 2 {
        origin = origin.below();
    }
    if !block_is(region.get_state(origin.x, origin.y, origin.z), "snow_block") {
        return false;
    }
    origin = origin.above(rng.next_int_bounded(4));
    let i = rng.next_int_bounded(4) + 7;
    let j = i / 4 + rng.next_int_bounded(2);
    if j > 1 && rng.next_int_bounded(60) == 0 {
        origin = origin.above(10 + rng.next_int_bounded(30));
    }
    for k in 0..i {
        let f = (1.0 - k as f32 / i as f32) * j as f32;
        let l = mth::ceil_f(f);
        for i1 in -l..=l {
            let f1 = mth::abs_i(i1) as f32 - 0.25;
            for j1 in -l..=l {
                let f2 = mth::abs_i(j1) as f32 - 0.25;
                if (i1 == 0 && j1 == 0 || !(f1 * f1 + f2 * f2 > f * f))
                    && (i1 != -l && i1 != l && j1 != -l && j1 != l || !(rng.next_float() > 0.75))
                {
                    let p = origin.offset(i1, k, j1);
                    let state = region.get_state(p.x, p.y, p.z);
                    if crate::world::block::is_air_state(state)
                        || tags::is_in_tag("minecraft:dirt", block_of_state(state))
                        || block_is(state, "snow_block")
                        || block_is(state, "ice")
                    {
                        region.set_state(p.x, p.y, p.z, state_of("packed_ice"));
                    }
                    if k != 0 && l > 1 {
                        let q = origin.offset(i1, -k, j1);
                        let state = region.get_state(q.x, q.y, q.z);
                        if crate::world::block::is_air_state(state)
                            || tags::is_in_tag("minecraft:dirt", block_of_state(state))
                            || block_is(state, "snow_block")
                            || block_is(state, "ice")
                        {
                            region.set_state(q.x, q.y, q.z, state_of("packed_ice"));
                        }
                    }
                }
            }
        }
    }
    let mut k1 = j - 1;
    if k1 < 0 {
        k1 = 0;
    } else if k1 > 1 {
        k1 = 1;
    }
    for l1 in -k1..=k1 {
        for i2 in -k1..=k1 {
            let mut p = origin.offset(l1, -1, i2);
            let mut j2 = 50;
            if l1.abs() == 1 && i2.abs() == 1 {
                j2 = rng.next_int_bounded(5);
            }
            while p.y > 50 {
                let state = region.get_state(p.x, p.y, p.z);
                if !crate::world::block::is_air_state(state)
                    && !tags::is_in_tag("minecraft:dirt", block_of_state(state))
                    && !block_is(state, "snow_block")
                    && !block_is(state, "ice")
                    && !block_is(state, "packed_ice")
                {
                    break;
                }
                region.set_state(p.x, p.y, p.z, state_of("packed_ice"));
                p = p.below();
                j2 -= 1;
                if j2 <= 0 {
                    p = p.offset(0, -(rng.next_int_bounded(5) + 1), 0);
                    j2 = rng.next_int_bounded(5);
                }
            }
        }
    }
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// Features du Nether (P7)
// ─────────────────────────────────────────────────────────────────────────────

/// `GlowstoneFeature.place` (`glowstone_blob`).
pub fn place_glowstone_blob(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    if !is_air(region, origin.x, origin.y, origin.z) {
        return false;
    }
    let above = block_of_state(region.get_state(origin.x, origin.y + 1, origin.z));
    let above_name = crate::minecraft_data::block_name(above);
    if !matches!(above_name, "netherrack" | "basalt" | "blackstone") {
        return false;
    }
    region.set_state(origin.x, origin.y, origin.z, state_of("glowstone"));
    for _ in 0..1500 {
        let p = origin.offset(
            rng.next_int_bounded(8) - rng.next_int_bounded(8),
            -rng.next_int_bounded(12),
            rng.next_int_bounded(8) - rng.next_int_bounded(8),
        );
        if !is_air(region, p.x, p.y, p.z) {
            continue;
        }
        // `Direction.values()` : DOWN, UP, NORTH, SOUTH, WEST, EAST.
        let mut j = 0;
        for (dx, dy, dz) in [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ] {
            if block_is(region.get_state(p.x + dx, p.y + dy, p.z + dz), "glowstone") {
                j += 1;
            }
            if j > 1 {
                break;
            }
        }
        if j == 1 {
            region.set_state(p.x, p.y, p.z, state_of("glowstone"));
        }
    }
    true
}

/// `HugeFungusFeature.isReplaceable`.
fn fungus_replaceable(
    region: &WorldGenRegion,
    p: Pos,
    config: &super::HugeFungusConfig,
    allow: bool,
) -> bool {
    let state = region.get_state(p.x, p.y, p.z);
    if tags::is_replaceable(block_of_state(state)) {
        return true;
    }
    allow && config.replaceable_blocks.test(region, p.x, p.y, p.z)
}

/// `HugeFungusFeature.placeStem`.
fn place_fungus_stem(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &super::HugeFungusConfig,
    origin: Pos,
    height: i32,
    huge: bool,
) {
    let i: i32 = if huge { 1 } else { 0 };
    for j in -i..=i {
        for k in -i..=i {
            let corner = huge && j.abs() == i && k.abs() == i;
            for l in 0..height {
                let cursor = origin.offset(j, l, k);
                if !fungus_replaceable(region, cursor, config, true) {
                    continue;
                }
                // `planted` : le bloc du dessous est détruit (`destroyBlock`)
                // puis la tige est posée ; hors `planted` la tige s'arrête aux
                // positions remplaçables (et les coins de la variante géante
                // ne sont posés qu'à 10 %).
                if !config.planted && corner {
                    if rng.next_float() < 0.1 {
                        region.set_state(cursor.x, cursor.y, cursor.z, config.stem_state);
                    }
                } else {
                    region.set_state(cursor.x, cursor.y, cursor.z, config.stem_state);
                }
            }
        }
    }
}

/// `HugeFungusFeature.placeHatBlock`.
fn place_fungus_hat_block(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &super::HugeFungusConfig,
    p: Pos,
    decor_chance: f32,
    hat_chance: f32,
    vine_chance: f32,
) {
    if rng.next_float() < decor_chance {
        region.set_state(p.x, p.y, p.z, config.decor_state);
    } else if rng.next_float() < hat_chance {
        region.set_state(p.x, p.y, p.z, config.hat_state);
        if rng.next_float() < vine_chance {
            try_place_weeping_vines(p, region, rng);
        }
    }
}

/// `HugeFungusFeature.placeHatDropBlock`.
fn place_fungus_hat_drop_block(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    p: Pos,
    hat_state: u16,
    huge: bool,
) {
    if block_of_state(region.get_state(p.x, p.y - 1, p.z)) == block_of_state(hat_state) {
        region.set_state(p.x, p.y, p.z, hat_state);
    } else if rng.next_float() < 0.15 {
        region.set_state(p.x, p.y, p.z, hat_state);
        if huge && rng.next_int_bounded(11) == 0 {
            try_place_weeping_vines(p, region, rng);
        }
    }
}

/// `HugeFungusFeature.placeHat`.
fn place_fungus_hat(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &super::HugeFungusConfig,
    origin: Pos,
    height: i32,
    huge: bool,
) {
    let wart = block_of_state(config.hat_state) == tags::block_id("minecraft:nether_wart_block");
    let i = (rng.next_int_bounded(1 + height / 3) + 5).min(height);
    let j = height - i;
    for k in j..=height {
        let mut l = if k < height - rng.next_int_bounded(3) {
            2
        } else {
            1
        };
        if i > 8 && k < j + 4 {
            l = 3;
        }
        if huge {
            l += 1;
        }
        for i1 in -l..=l {
            for j1 in -l..=l {
                let flag1 = i1 == -l || i1 == l;
                let flag2 = j1 == -l || j1 == l;
                let flag3 = !flag1 && !flag2 && k != height;
                let flag4 = flag1 && flag2;
                let flag5 = k < j + 3;
                let p = origin.offset(i1, k, j1);
                if !fungus_replaceable(region, p, config, false) {
                    continue;
                }
                if flag5 {
                    if !flag3 {
                        place_fungus_hat_drop_block(region, rng, p, config.hat_state, wart);
                    }
                } else if flag3 {
                    place_fungus_hat_block(
                        region,
                        rng,
                        config,
                        p,
                        0.1,
                        0.2,
                        if wart { 0.1 } else { 0.0 },
                    );
                } else if flag4 {
                    place_fungus_hat_block(
                        region,
                        rng,
                        config,
                        p,
                        0.01,
                        0.7,
                        if wart { 0.083 } else { 0.0 },
                    );
                } else {
                    place_fungus_hat_block(
                        region,
                        rng,
                        config,
                        p,
                        5.0e-4,
                        0.98,
                        if wart { 0.07 } else { 0.0 },
                    );
                }
            }
        }
    }
}

/// `HugeFungusFeature.place`.
pub fn place_huge_fungus(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &super::HugeFungusConfig,
) -> bool {
    let valid_base = block_of_state(config.valid_base_state);
    if block_of_state(region.get_state(origin.x, origin.y - 1, origin.z)) != valid_base {
        return false;
    }
    let mut i = rng.next_int_bounded(10) + 4;
    if rng.next_int_bounded(12) == 0 {
        i *= 2;
    }
    if !config.planted {
        let gen_depth = region.max_y() - region.min_y();
        if origin.y + i + 1 >= gen_depth + region.min_y() {
            return false;
        }
    }
    let huge = !config.planted && rng.next_float() < 0.06;
    region.set_state(origin.x, origin.y, origin.z, BLOCK_AIR);
    place_fungus_stem(region, rng, config, origin, i, huge);
    place_fungus_hat(region, rng, config, origin, i, huge);
    true
}

/// `WeepingVinesFeature.placeWeepingVinesColumn`.
pub fn place_weeping_vines_column(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    mut pos: Pos,
    height: i32,
    min_age: i32,
    max_age: i32,
) {
    for i in 0..=height {
        if !is_air(region, pos.x, pos.y, pos.z) {
            pos = pos.below();
            continue;
        }
        if i == height || !is_air(region, pos.x, pos.y - 1, pos.z) {
            let age = (rng.next_int_bounded(max_age - min_age + 1) + min_age).to_string();
            let state = state_with(
                block_of_state(state_of("weeping_vines")),
                &[("age", age.as_str())],
            )
            .unwrap_or(state_of("weeping_vines"));
            region.set_state(pos.x, pos.y, pos.z, state);
            break;
        }
        region.set_state(pos.x, pos.y, pos.z, state_of("weeping_vines_plant"));
        pos = pos.below();
    }
}

/// `HugeFungusFeature.tryPlaceWeepingVines`.
fn try_place_weeping_vines(p: Pos, region: &mut WorldGenRegion, rng: &mut Rng) {
    let below = p.below();
    if !is_air(region, below.x, below.y, below.z) {
        return;
    }
    let mut i = rng.next_int_bounded(5) + 1; // Mth.nextInt(1, 5)
    if rng.next_int_bounded(7) == 0 {
        i *= 2;
    }
    place_weeping_vines_column(region, rng, below, i, 17, 25);
}

/// `WeepingVinesFeature.place` (toit : netherrack ou nether_wart_block).
pub fn place_weeping_vines(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    if !is_air(region, origin.x, origin.y, origin.z) {
        return false;
    }
    let above = block_of_state(region.get_state(origin.x, origin.y + 1, origin.z));
    let above_name = crate::minecraft_data::block_name(above);
    if !matches!(above_name, "netherrack" | "nether_wart_block") {
        return false;
    }
    // `placeRoofNetherWart` : 200 rendez-vous, un seul voisin netherrack/wart.
    region.set_state(origin.x, origin.y, origin.z, state_of("nether_wart_block"));
    for _ in 0..200 {
        let p = origin.offset(
            rng.next_int_bounded(6) - rng.next_int_bounded(6),
            rng.next_int_bounded(2) - rng.next_int_bounded(5),
            rng.next_int_bounded(6) - rng.next_int_bounded(6),
        );
        if !is_air(region, p.x, p.y, p.z) {
            continue;
        }
        let mut j = 0;
        for (dx, dy, dz) in [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ] {
            let name = crate::minecraft_data::block_name(block_of_state(region.get_state(
                p.x + dx,
                p.y + dy,
                p.z + dz,
            )));
            if name == "netherrack" || name == "nether_wart_block" {
                j += 1;
            }
            if j > 1 {
                break;
            }
        }
        if j == 1 {
            region.set_state(p.x, p.y, p.z, state_of("nether_wart_block"));
        }
    }
    // `placeRoofWeepingVines` : 100 colonnes.
    for _ in 0..100 {
        let p = origin.offset(
            rng.next_int_bounded(8) - rng.next_int_bounded(8),
            rng.next_int_bounded(2) - rng.next_int_bounded(7),
            rng.next_int_bounded(8) - rng.next_int_bounded(8),
        );
        if !is_air(region, p.x, p.y, p.z) {
            continue;
        }
        let above =
            crate::minecraft_data::block_name(block_of_state(region.get_state(p.x, p.y + 1, p.z)));
        if above == "netherrack" || above == "nether_wart_block" {
            let mut j = rng.next_int_bounded(8) + 1; // Mth.nextInt(1, 8)
            if rng.next_int_bounded(6) == 0 {
                j *= 2;
            }
            if rng.next_int_bounded(5) == 0 {
                j = 1;
            }
            place_weeping_vines_column(region, rng, p, j, 17, 25);
        }
    }
    true
}

/// `TwistingVinesFeature.isInvalidPlacementLocation`.
fn twisting_invalid_location(region: &WorldGenRegion, pos: Pos) -> bool {
    if !is_air(region, pos.x, pos.y, pos.z) {
        return true;
    }
    let below = crate::minecraft_data::block_name(block_of_state(region.get_state(
        pos.x,
        pos.y - 1,
        pos.z,
    )));
    !matches!(below, "netherrack" | "warped_nylium" | "warped_wart_block")
}

/// `TwistingVinesFeature.findFirstAirBlockAboveGround`.
fn find_first_air_above_ground(region: &WorldGenRegion, mut pos: Pos) -> Option<Pos> {
    loop {
        pos = pos.below();
        if region.is_outside_build_height(pos.y) {
            return None;
        }
        if !is_air(region, pos.x, pos.y, pos.z) {
            return Some(pos.above(1));
        }
    }
}

/// `TwistingVinesFeature.placeTwistingVinesColumn` (via `placeWeepingVinesColumn`).
pub fn place_twisting_vines_column(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    mut pos: Pos,
    height: i32,
    min_age: i32,
    max_age: i32,
) {
    for i in 1..=height {
        if !is_air(region, pos.x, pos.y, pos.z) {
            pos = pos.above(1);
            continue;
        }
        if i == height || !is_air(region, pos.x, pos.y + 1, pos.z) {
            let age = (rng.next_int_bounded(max_age - min_age + 1) + min_age).to_string();
            let state = state_with(
                block_of_state(state_of("twisting_vines")),
                &[("age", age.as_str())],
            )
            .unwrap_or(state_of("twisting_vines"));
            region.set_state(pos.x, pos.y, pos.z, state);
            break;
        }
        region.set_state(pos.x, pos.y, pos.z, state_of("twisting_vines_plant"));
        pos = pos.above(1);
    }
}

/// `TwistingVinesFeature.place`.
pub fn place_twisting_vines(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &super::TwistingVinesConfig,
) -> bool {
    if twisting_invalid_location(region, origin) {
        return false;
    }
    let i = config.spread_width;
    let j = config.spread_height;
    let k = config.max_height;
    for _ in 0..(i * i) {
        let pos = origin.offset(
            rng.next_int_bounded(2 * i + 1) - i,
            rng.next_int_bounded(2 * j + 1) - j,
            rng.next_int_bounded(2 * i + 1) - i,
        );
        let Some(pos) = find_first_air_above_ground(region, pos) else {
            continue;
        };
        if twisting_invalid_location(region, pos) {
            continue;
        }
        let mut i1 = rng.next_int_bounded(k) + 1; // Mth.nextInt(1, k)
        if rng.next_int_bounded(6) == 0 {
            i1 *= 2;
        }
        if rng.next_int_bounded(5) == 0 {
            i1 = 1;
        }
        place_twisting_vines_column(region, rng, pos, i1, 17, 25);
    }
    true
}

/// `NetherForestVegetationFeature.place` (racines/pousses/champignons).
pub fn place_nether_forest_vegetation(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &super::NetherForestVegetationConfig,
) -> bool {
    let below = block_of_state(region.get_state(origin.x, origin.y - 1, origin.z));
    if !tags::is_in_tag("minecraft:nylium", below) {
        return false;
    }
    let i = origin.y;
    if i < region.min_y() + 1 || i + 1 >= region.max_y() {
        return false;
    }
    let mut j = 0;
    for _ in 0..(config.spread_width * config.spread_width) {
        let p = origin.offset(
            rng.next_int_bounded(config.spread_width) - rng.next_int_bounded(config.spread_width),
            rng.next_int_bounded(config.spread_height) - rng.next_int_bounded(config.spread_height),
            rng.next_int_bounded(config.spread_width) - rng.next_int_bounded(config.spread_width),
        );
        let state = config.state_provider.get_state(rng, p.x, p.y, p.z);
        if is_air(region, p.x, p.y, p.z)
            && p.y > region.min_y()
            && can_survive(state, region, p.x, p.y, p.z)
        {
            region.set_state(p.x, p.y, p.z, state);
            j += 1;
        }
    }
    j > 0
}

/// `BasaltPillarFeature.place`.
pub fn place_basalt_pillar(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    if !is_air(region, origin.x, origin.y, origin.z)
        || is_air(region, origin.x, origin.y + 1, origin.z)
    {
        return false;
    }
    let mut cursor = origin;
    let mut flag = true;
    let mut flag1 = true;
    let mut flag2 = true;
    let mut flag3 = true;
    while is_air(region, cursor.x, cursor.y, cursor.z) {
        if region.is_outside_build_height(cursor.y) {
            return true;
        }
        region.set_state(cursor.x, cursor.y, cursor.z, state_of("basalt"));
        flag = flag && hang_off(region, rng, cursor.offset(0, 0, -1));
        flag1 = flag1 && hang_off(region, rng, cursor.offset(0, 0, 1));
        flag2 = flag2 && hang_off(region, rng, cursor.offset(-1, 0, 0));
        flag3 = flag3 && hang_off(region, rng, cursor.offset(1, 0, 0));
        cursor = cursor.below();
    }
    cursor = cursor.above(1);
    base_hang_off(region, rng, cursor.offset(0, 0, -1));
    base_hang_off(region, rng, cursor.offset(0, 0, 1));
    base_hang_off(region, rng, cursor.offset(-1, 0, 0));
    base_hang_off(region, rng, cursor.offset(1, 0, 0));
    cursor = cursor.below();
    for i in -3i32..4 {
        for j in -3i32..4 {
            let k = i.abs() * j.abs();
            if rng.next_int_bounded(10) < 10 - k {
                let mut p = cursor.offset(i, 0, j);
                let mut l = 3;
                while is_air(region, p.x, p.y - 1, p.z) {
                    p = p.below();
                    l -= 1;
                    if l <= 0 {
                        break;
                    }
                }
                if !is_air(region, p.x, p.y - 1, p.z) {
                    region.set_state(p.x, p.y, p.z, state_of("basalt"));
                }
            }
        }
    }
    true
}

/// `BasaltPillarFeature.placeHangOff`.
fn hang_off(region: &mut WorldGenRegion, rng: &mut Rng, pos: Pos) -> bool {
    if rng.next_int_bounded(10) != 0 {
        region.set_state(pos.x, pos.y, pos.z, state_of("basalt"));
        true
    } else {
        false
    }
}

/// `BasaltPillarFeature.placeBaseHangOff`.
fn base_hang_off(region: &mut WorldGenRegion, rng: &mut Rng, pos: Pos) {
    if rng.next_boolean() {
        region.set_state(pos.x, pos.y, pos.z, state_of("basalt"));
    }
}

/// `BasaltColumnsFeature.CANNOT_PLACE_ON`.
fn column_cannot_place_on(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "lava"
            | "bedrock"
            | "magma_block"
            | "soul_sand"
            | "nether_bricks"
            | "nether_brick_fence"
            | "nether_brick_stairs"
            | "nether_wart"
            | "chest"
            | "spawner"
    )
}

/// `BasaltColumnsFeature.place`.
pub fn place_basalt_columns(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &super::ColumnConfig,
) -> bool {
    let i = region.generator().gen_settings.sea_level;
    if !column_can_place_at(region, i, origin) {
        return false;
    }
    let height = config.height.sample(rng);
    let flag = rng.next_float() < 0.9;
    let k = height.min(if flag { 5 } else { 8 });
    let l = if flag { 50 } else { 15 };
    let mut result = false;
    // `BlockPos.randomBetweenClosed(random, l, x-k, y, z-k, x+k, y, z+k)` :
    // `nextInt` consommés dans l'ordre x, y, z (le y est fixe → `nextInt(1)`).
    for _ in 0..l {
        let x = origin.x - k + rng.next_int_bounded(2 * k + 1);
        let _y = origin.y + rng.next_int_bounded(1);
        let z = origin.z - k + rng.next_int_bounded(2 * k + 1);
        let p = Pos::new(x, origin.y, z);
        let i1 =
            height - ((p.x - origin.x).abs() + (p.y - origin.y).abs() + (p.z - origin.z).abs());
        if i1 >= 0 {
            let reach = config.reach.sample(rng);
            result |= place_basalt_column(region, i, p, i1, reach);
        }
    }
    result
}

/// `BasaltColumnsFeature.placeColumn`.
fn place_basalt_column(
    region: &mut WorldGenRegion,
    sea_level: i32,
    pos: Pos,
    height: i32,
    reach: i32,
) -> bool {
    let mut flag = false;
    for x in (pos.x - reach)..=(pos.x + reach) {
        for z in (pos.z - reach)..=(pos.z + reach) {
            let i = (x - pos.x).abs() + (z - pos.z).abs();
            let column_pos = Pos::new(x, pos.y, z);
            let found = if is_air_or_lava_ocean(region, sea_level, column_pos) {
                find_basalt_surface(region, sea_level, column_pos, i)
            } else {
                find_basalt_air(region, column_pos, i)
            };
            let Some(mut cursor) = found else { continue };
            let mut j = height - i / 2;
            while j >= 0 {
                if is_air_or_lava_ocean(region, sea_level, cursor) {
                    region.set_state(cursor.x, cursor.y, cursor.z, state_of("basalt"));
                    cursor = cursor.above(1);
                    flag = true;
                } else {
                    if block_of_state(region.get_state(cursor.x, cursor.y, cursor.z))
                        != block_of_state(state_of("basalt"))
                    {
                        break;
                    }
                    cursor = cursor.above(1);
                }
                j -= 1;
            }
        }
    }
    flag
}

/// `BasaltColumnsFeature.canPlaceAt`.
fn column_can_place_at(region: &WorldGenRegion, sea_level: i32, pos: Pos) -> bool {
    if !is_air_or_lava_ocean(region, sea_level, pos) {
        return false;
    }
    let below = region.get_state(pos.x, pos.y - 1, pos.z);
    !crate::world::block::is_air_state(below) && !column_cannot_place_on(below)
}

/// `BasaltColumnsFeature.findSurface`.
fn find_basalt_surface(
    region: &WorldGenRegion,
    sea_level: i32,
    mut pos: Pos,
    mut reach: i32,
) -> Option<Pos> {
    while pos.y > region.min_y() + 1 && reach > 0 {
        reach -= 1;
        if column_can_place_at(region, sea_level, pos) {
            return Some(pos);
        }
        pos = pos.below();
    }
    None
}

/// `BasaltColumnsFeature.findAir`.
fn find_basalt_air(region: &WorldGenRegion, mut pos: Pos, mut reach: i32) -> Option<Pos> {
    while pos.y < region.max_y() && reach > 0 {
        reach -= 1;
        let state = region.get_state(pos.x, pos.y, pos.z);
        if column_cannot_place_on(state) {
            return None;
        }
        if crate::world::block::is_air_state(state) {
            return Some(pos);
        }
        pos = pos.above(1);
    }
    None
}

/// `BasaltColumnsFeature.isAirOrLavaOcean`.
fn is_air_or_lava_ocean(region: &WorldGenRegion, sea_level: i32, pos: Pos) -> bool {
    let state = region.get_state(pos.x, pos.y, pos.z);
    crate::world::block::is_air_state(state) || (block_is(state, "lava") && pos.y <= sea_level)
}

/// `DeltaFeature.CANNOT_REPLACE`.
fn delta_cannot_replace(state: u16) -> bool {
    matches!(
        crate::minecraft_data::block_name(block_of_state(state)),
        "bedrock"
            | "nether_bricks"
            | "nether_brick_fence"
            | "nether_brick_stairs"
            | "nether_wart"
            | "chest"
            | "spawner"
    )
}

/// `DeltaFeature.isClear`.
fn delta_is_clear(region: &WorldGenRegion, p: Pos, contents: u16) -> bool {
    let state = region.get_state(p.x, p.y, p.z);
    if block_of_state(state) == block_of_state(contents) {
        return false;
    }
    if delta_cannot_replace(state) {
        return false;
    }
    for (dx, dy, dz) in [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ] {
        let flag = is_air(region, p.x + dx, p.y + dy, p.z + dz);
        if (flag && (dx, dy, dz) != (0, 1, 0)) || (!flag && (dx, dy, dz) == (0, 1, 0)) {
            return false;
        }
    }
    true
}

/// `DeltaFeature.place`.
pub fn place_delta(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &super::DeltaConfig,
) -> bool {
    let mut flag = false;
    let flag1 = rng.next_double() < 0.9;
    let i = if flag1 {
        config.rim_size.sample(rng)
    } else {
        0
    };
    let j = if flag1 {
        config.rim_size.sample(rng)
    } else {
        0
    };
    let flag2 = flag1 && i != 0 && j != 0;
    let k = config.size.sample(rng);
    let l = config.size.sample(rng);
    let i1 = k.max(l);
    // `BlockPos.withinManhattan` : positions à distance de Manhattan
    // croissante (`break` au-delà de `i1`); on trie par distance pour garder
    // l'ordre de recouvrement des écritures.
    let mut positions: Vec<(i32, i32)> = Vec::new();
    for dx in -k..=k {
        for dz in -l..=l {
            if dx.abs() + dz.abs() <= i1 {
                positions.push((dx, dz));
            }
        }
    }
    positions.sort_by_key(|(dx, dz)| dx.abs() + dz.abs());
    for (dx, dz) in positions {
        let p = origin.offset(dx, 0, dz);
        if delta_is_clear(region, p, config.contents) {
            if flag2 {
                flag = true;
                region.set_state(p.x, p.y, p.z, config.rim);
            }
            let p2 = p.offset(i, 0, j);
            if delta_is_clear(region, p2, config.contents) {
                flag = true;
                region.set_state(p2.x, p2.y, p2.z, config.contents);
            }
        }
    }
    flag
}

/// `ReplaceBlobsFeature.place` (`netherrack_replace_blobs`).
pub fn place_replace_blobs(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &super::ReplaceSphereConfig,
) -> bool {
    let target = block_of_state(config.target);
    // `findTarget` : descend tant que le bloc cible n'est pas trouvé.
    let mut pos = origin;
    let found = loop {
        if pos.y <= region.min_y() + 1 {
            break None;
        }
        if block_of_state(region.get_state(pos.x, pos.y, pos.z)) == target {
            break Some(pos);
        }
        pos = pos.below();
    };
    let Some(center) = found else {
        return false;
    };
    let i = config.radius.sample(rng);
    let j = config.radius.sample(rng);
    let k = config.radius.sample(rng);
    let l = i.max(j).max(k);
    let mut flag = false;
    for dx in -i..=i {
        for dy in -j..=j {
            for dz in -k..=k {
                if dx.abs() + dy.abs() + dz.abs() > l {
                    continue;
                }
                let p = center.offset(dx, dy, dz);
                if block_of_state(region.get_state(p.x, p.y, p.z)) == target {
                    region.set_state(p.x, p.y, p.z, config.state);
                    flag = true;
                }
            }
        }
    }
    flag
}

/// `Util.toShuffledList(IntStream.rangeClosed(min, max), random)` : liste
/// ordonnée mélangée par Fisher-Yates (`nextInt(j)` de `j = n` à `2`).
fn shuffled_range(min: i32, max: i32, rng: &mut Rng) -> Vec<i32> {
    let mut list: Vec<i32> = (min..=max).collect();
    let n = list.len();
    for j in (2..=n).rev() {
        let k = rng.next_int_bounded(j as i32) as usize;
        list.swap(j - 1, k);
    }
    list
}

/// `BonusChestFeature.place` (`bonus_chest`) : parcourt les 16×16 colonnes du
/// chunk dans un ordre mélangé (`xs` puis `zs`, deux
/// `Util.toShuffledList`), s'arrête à la première colonne dont le heightmap
/// `MOTION_BLOCKING_NO_LEAVES` est vide ou sans collision, y pose un coffre et
/// sa table `chests/spawn_bonus_chest` (`RandomizableContainerBlockEntity.
/// setLootTable` consomme `random.nextLong()`), puis une torche sur chaque
/// côté horizontal (`TorchBlock.canSurvive` : support plein dessous).
pub fn place_bonus_chest(region: &mut WorldGenRegion, rng: &mut Rng, origin: Pos) -> bool {
    place_bonus_chest_in(region, rng, origin)
}

/// Accès minimal requis par [`place_bonus_chest_in`] : le `WorldGenRegion` de
/// décoration et, au chargement d'un monde neuf, le `World` jouable.
pub trait BonusChestLevel {
    /// `Level.getHeight(MOTION_BLOCKING_NO_LEAVES, x, z)` (premier y
    /// disponible au-dessus du bloc le plus haut).
    fn bonus_height(&mut self, x: i32, z: i32) -> i32;
    fn bonus_state(&self, x: i32, y: i32, z: i32) -> u16;
    fn bonus_set_state(&mut self, x: i32, y: i32, z: i32, state: u16);
}

impl BonusChestLevel for WorldGenRegion<'_> {
    fn bonus_height(&mut self, x: i32, z: i32) -> i32 {
        self.get_height(
            super::super::chunk_gen::HeightmapKind::MotionBlockingNoLeaves,
            x,
            z,
        )
    }
    fn bonus_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.get_state(x, y, z)
    }
    fn bonus_set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        self.set_state(x, y, z, state);
    }
}

/// Cœur de `BonusChestFeature.place` sur un accès quelconque : ordre des
/// tirages `Util.toShuffledList` (x puis z), arrêt à la première colonne
/// disponible, coffre + table `chests/spawn_bonus_chest` (`nextLong`), puis
/// torche sur chaque côté horizontal ayant un support solide.
pub fn place_bonus_chest_in<L: BonusChestLevel + ?Sized>(
    level: &mut L,
    rng: &mut Rng,
    origin: Pos,
) -> bool {
    let min_x = (origin.x >> 4) * CHUNK_SIZE_X as i32;
    let max_x = min_x + CHUNK_SIZE_X as i32 - 1;
    let min_z = (origin.z >> 4) * CHUNK_SIZE_Z as i32;
    let max_z = min_z + CHUNK_SIZE_Z as i32 - 1;
    let xs = shuffled_range(min_x, max_x, rng);
    let zs = shuffled_range(min_z, max_z, rng);
    let chest = crate::minecraft_data::id_by_name("chest").map(default_state);
    let torch = crate::minecraft_data::id_by_name("torch").map(default_state);
    let (chest, torch) = match (chest, torch) {
        (Some(c), Some(t)) => (c, t),
        _ => return false,
    };
    for x in xs {
        for &z in &zs {
            let y = level.bonus_height(x, z);
            let state = level.bonus_state(x, y, z);
            if crate::world::block::is_air_state(state)
                || !Chunk::is_solid(block_of_state(state))
            {
                level.bonus_set_state(x, y, z, chest);
                // `RandomizableContainerBlockEntity.setLootTable(level, random,
                // pos, BuiltInLootTables.SPAWN_BONUS_CHEST)` : graine tirée
                // sur le RNG de la feature.
                crate::world::block_entity::pending_loot::set_pending_chest_loot(
                    (x, y, z),
                    "chests/spawn_bonus_chest",
                );
                let _ = rng.next_long();
                // `Direction.Plane.HORIZONTAL` = NORTH, EAST, SOUTH, WEST.
                for dir in [Dir::North, Dir::East, Dir::South, Dir::West] {
                    let (dx, dy, dz) = dir.step();
                    let (tx, ty, tz) = (x + dx, y + dy, z + dz);
                    let below = block_of_state(level.bonus_state(tx, ty - 1, tz));
                    if Chunk::is_solid(below) {
                        level.bonus_set_state(tx, ty, tz, torch);
                    }
                }
                return true;
            }
        }
    }
    false
}

/// `VoidStartPlatformFeature.place` (`void_start_platform`) : rien hors du
/// carré de chunks `[-1, 1]` autour de (0,0) ; sinon plateforme de rayon 16
/// (distance Tchebychev) autour de `(8, origin.y + 3, 8)` : cobblestone au
/// centre, stone ailleurs, uniquement pour la part du chunk d'origine.
pub fn place_void_start_platform(region: &mut WorldGenRegion, origin: Pos) -> bool {
    let chunk_x = origin.x >> 4;
    let chunk_z = origin.z >> 4;
    if chunk_x.abs().max(chunk_z.abs()) > 1 {
        return true;
    }
    let (Some(cobble), Some(stone)) = (
        crate::minecraft_data::id_by_name("cobblestone").map(default_state),
        crate::minecraft_data::id_by_name("stone").map(default_state),
    ) else {
        return true;
    };
    let y = origin.y + 3;
    let min_x = chunk_x * CHUNK_SIZE_X as i32;
    let max_x = min_x + CHUNK_SIZE_X as i32 - 1;
    let min_z = chunk_z * CHUNK_SIZE_Z as i32;
    let max_z = min_z + CHUNK_SIZE_Z as i32 - 1;
    for z in min_z..=max_z {
        for x in min_x..=max_x {
            if (x - 8).abs().max((z - 8).abs()) <= 16 {
                let state = if x == 8 && z == 8 { cobble } else { stone };
                region.set_state(x, y, z, state);
            }
        }
    }
    true
}
