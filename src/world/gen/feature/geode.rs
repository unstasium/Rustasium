//! `GeodeFeature` (1.20.1) : géodes d'améthyste
//! (`configured_feature/amethyst_geode.json`).
//!
//! Port fidèle de `world/level/levelgen/feature/GeodeFeature.java` : points de
//! distribution, bruit `DoublePerlinNoiseSampler` (graine du niveau, création
//! legacy `CheckedRandom`), seuils de couches, fissure éventuelle, coquille
//! (`smooth_basalt`/`calcite`/`amethyst_block`), remplissage et placements
//! internes (buds orientés, waterlogged). L'ordre de `BlockPos.iterate`
//! (x le plus rapide) et tous les tirages RNG sont conservés.

use super::super::noise::{NoiseParameters, NormalNoise};
use super::super::rng::Rng;
use super::super::tags;
use super::{GeodeConfig, Pos, WorldGenRegion};
use crate::world::block::{block_of_state, state_properties, state_with};

/// `Direction.values()` (DOWN, UP, NORTH, SOUTH, WEST, EAST).
const DIRECTIONS: [(i32, i32, i32, &str); 6] = [
    (0, -1, 0, "down"),
    (0, 1, 0, "up"),
    (0, 0, -1, "north"),
    (0, 0, 1, "south"),
    (-1, 0, 0, "west"),
    (1, 0, 0, "east"),
];

fn is_air(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::world::block::is_air_state(region.get_state(pos.x, pos.y, pos.z))
}

fn cannot_replace(config: &GeodeConfig, state: u16) -> bool {
    !config.blocks.cannot_replace.contains(&block_of_state(state))
}

fn set_if(
    region: &mut WorldGenRegion,
    config: &GeodeConfig,
    pos: Pos,
    state: u16,
) -> bool {
    if cannot_replace(config, region.get_state(pos.x, pos.y, pos.z)) {
        region.set_state(pos.x, pos.y, pos.z, state);
        true
    } else {
        false
    }
}

/// Plage maximale d'un `IntProvider` (bornes connues) ; `getMax()` Java.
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

/// `BuddingAmethystBlock.canGrowIn` : air ou eau.
fn budding_can_grow_in(state: u16) -> bool {
    crate::world::block::is_air_state(state)
        || crate::minecraft_data::block_name(block_of_state(state)) == "water"
}

/// `FluidState.isStill()` (source d'eau/lave).
fn fluid_is_still(state: u16) -> bool {
    let name = crate::minecraft_data::block_name(block_of_state(state));
    if !matches!(name, "water" | "lava") {
        return false;
    }
    matches!(crate::world::block::property(state, "level"), None | Some("0"))
}

/// `GeodeFeature.place`.
pub fn place_geode(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &GeodeConfig,
) -> bool {
    let layer = &config.layers;
    let crack = &config.crack;
    let num_points = config.distribution_points.sample(rng) as f64;
    let outer_wall_max = provider_max(&config.outer_wall_distance).max(1) as f64;
    let d12 = num_points / outer_wall_max;
    let t_filling = 1.0 / layer.filling.sqrt();
    let t_inner = 1.0 / (layer.inner_layer + d12).sqrt();
    let t_middle = 1.0 / (layer.middle_layer + d12).sqrt();
    let t_outer = 1.0 / (layer.outer_layer + d12).sqrt();
    let t_crack = 1.0
        / (crack.base_crack_size
            + rng.next_double() / 2.0
            + if num_points > 3.0 { d12 } else { 0.0 })
        .sqrt();
    let generate_crack = (rng.next_float() as f64) < crack.generate_crack_chance;

    let noise = NormalNoise::create_legacy_seeded(
        region.generator().seed,
        NoiseParameters {
            first_octave: -4,
            amplitudes: vec![1.0],
        },
    );

    let mut points: Vec<(Pos, i32)> = Vec::new();
    let mut invalid = 0i32;
    for _ in 0..num_points as i32 {
        let dx = config.outer_wall_distance.sample(rng);
        let dy = config.outer_wall_distance.sample(rng);
        let dz = config.outer_wall_distance.sample(rng);
        let p = origin.offset(dx, dy, dz);
        let state = region.get_state(p.x, p.y, p.z);
        if is_air(region, p) || tags::is_in_tag("minecraft:geode_invalid_blocks", block_of_state(state))
        {
            invalid += 1;
            if invalid > config.invalid_blocks_threshold {
                return false;
            }
        }
        let offset = config.point_offset.sample(rng);
        points.push((p, offset));
    }

    let mut crack_points: Vec<Pos> = Vec::new();
    if generate_crack {
        let n = num_points as i32;
        let offset = n * 2 + 1;
        match rng.next_int_bounded(4) {
            0 => {
                crack_points.push(origin.offset(offset, 7, 0));
                crack_points.push(origin.offset(offset, 5, 0));
                crack_points.push(origin.offset(offset, 1, 0));
            }
            1 => {
                crack_points.push(origin.offset(0, 7, offset));
                crack_points.push(origin.offset(0, 5, offset));
                crack_points.push(origin.offset(0, 1, offset));
            }
            2 => {
                crack_points.push(origin.offset(offset, 7, offset));
                crack_points.push(origin.offset(offset, 5, offset));
                crack_points.push(origin.offset(offset, 1, offset));
            }
            _ => {
                crack_points.push(origin.offset(0, 7, 0));
                crack_points.push(origin.offset(0, 5, 0));
                crack_points.push(origin.offset(0, 1, 0));
            }
        }
    }

    let mut inner_placements: Vec<Pos> = Vec::new();
    let min = origin.offset(
        config.min_gen_offset,
        config.min_gen_offset,
        config.min_gen_offset,
    );
    let max = origin.offset(
        config.max_gen_offset,
        config.max_gen_offset,
        config.max_gen_offset,
    );

    // `BlockPos.iterate` : x le plus rapide, puis y, puis z.
    for z in min.z..=max.z {
        for y in min.y..=max.y {
            for x in min.x..=max.x {
                let p = Pos::new(x, y, z);
                let noise_value =
                    noise.get_value(x as f64, y as f64, z as f64) * config.noise_multiplier;
                let mut sum = 0.0;
                let mut crack_sum = 0.0;
                for (point, offset) in &points {
                    sum += 1.0 / (squared_distance_origin(p, *point) + *offset as f64).sqrt()
                        + noise_value;
                }
                for point in &crack_points {
                    crack_sum += 1.0
                        / (squared_distance_origin(p, *point) + crack.crack_point_offset as f64).sqrt()
                        + noise_value;
                }

                if sum < t_outer {
                    continue;
                }
                if generate_crack && crack_sum >= t_crack && sum < t_filling {
                    set_if(region, config, p, crate::world::chunk::BLOCK_AIR);
                } else if sum >= t_filling {
                    let state = config.blocks.filling_provider.get_state(rng, x, y, z);
                    set_if(region, config, p, state);
                } else if sum >= t_inner {
                    let alternate =
                        (rng.next_float() as f64) < config.use_alternate_layer0_chance;
                    let state = if alternate {
                        config
                            .blocks
                            .alternate_inner_layer_provider
                            .get_state(rng, x, y, z)
                    } else {
                        config.blocks.inner_layer_provider.get_state(rng, x, y, z)
                    };
                    set_if(region, config, p, state);
                    if (!config.placements_require_layer0_alternate || alternate)
                        && (rng.next_float() as f64) < config.use_potential_placements_chance
                    {
                        inner_placements.push(p);
                    }
                } else if sum >= t_middle {
                    let state = config.blocks.middle_layer_provider.get_state(rng, x, y, z);
                    set_if(region, config, p, state);
                } else if sum >= t_outer {
                    let state = config.blocks.outer_layer_provider.get_state(rng, x, y, z);
                    set_if(region, config, p, state);
                }
            }
        }
    }

    for p in inner_placements {
        if config.blocks.inner_placements.is_empty() {
            continue;
        }
        let index = rng.next_int_bounded(config.blocks.inner_placements.len() as i32) as usize;
        let mut state = config.blocks.inner_placements[index];
        for (dx, dy, dz, face) in DIRECTIONS {
            let props = state_properties(state);
            if props.iter().any(|(k, _)| k == "facing") {
                state = state_with(block_of_state(state), &[("facing", face)]).unwrap_or(state);
            }
            let q = p.offset(dx, dy, dz);
            let neighbor = region.get_state(q.x, q.y, q.z);
            if state_properties(state).iter().any(|(k, _)| k == "waterlogged") {
                let waterlogged = if fluid_is_still(neighbor) {
                    "true"
                } else {
                    "false"
                };
                state = state_with(block_of_state(state), &[("waterlogged", waterlogged)])
                    .unwrap_or(state);
            }
            if budding_can_grow_in(neighbor) {
                set_if(region, config, q, state);
                break;
            }
        }
    }
    true
}

fn squared_distance_origin(pos: Pos, other: Pos) -> f64 {
    let dx = (pos.x - other.x) as f64;
    let dy = (pos.y - other.y) as f64;
    let dz = (pos.z - other.z) as f64;
    dx * dx + dy * dy + dz * dz
}
