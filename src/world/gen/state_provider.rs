//! Port de `world/level/levelgen/feature/stateproviders/*` (1.20.1) :
//! `BlockStateProvider` utilisés par les configs de features (`to_place`,
//! `trunk_provider`, `foliage_provider`, `dirt_provider`, `state_provider`…).
//!
//! Les providers à bruit (`noise_provider`, `dual_noise_provider`,
//! `noise_threshold_provider`) sont portés : bruit `DoublePerlinNoiseSampler`
//! recréé à partir de `seed` en sémantique `CheckedRandom` legacy, comme
//! `AbstractNoiseBlockStateProvider` (1.20.1).

use serde_json::Value;

use super::block_predicate::{parse_block_predicate, parse_state, BlockGetter, BlockPredicate};
use super::noise::{NormalNoise, NoiseParameters};
use super::rng::Rng;
use super::value_providers::{parse_int_provider, IntProvider};
use crate::world::block::{block_of_state, default_state, state_with};

/// `BlockStateProvider`.
#[derive(Clone, Debug)]
pub enum BlockStateProvider {
    Simple(u16),
    Weighted(Vec<(u16, u32)>),
    RandomizedInt {
        source: Box<BlockStateProvider>,
        property: String,
        values: IntProvider,
    },
    Rotated(u16),
    RuleBased {
        fallback: Box<BlockStateProvider>,
        rules: Vec<(BlockPredicate, BlockStateProvider)>,
    },
    /// `NoiseBlockStateProvider` (`noise_provider`).
    Noise {
        noise: NormalNoise,
        states: Vec<u16>,
        scale: f32,
    },
    /// `NoiseThresholdBlockStateProvider` (`noise_threshold_provider`).
    NoiseThreshold {
        noise: NormalNoise,
        scale: f32,
        threshold: f32,
        high_chance: f32,
        default_state: u16,
        low_states: Vec<u16>,
        high_states: Vec<u16>,
    },
    /// `DualNoiseBlockStateProvider` (`dual_noise_provider`).
    DualNoise {
        fast_noise: NormalNoise,
        slow_noise: NormalNoise,
        scale: f32,
        slow_scale: f32,
        variety_min: i32,
        variety_max: i32,
        states: Vec<u16>,
    },
}

impl BlockStateProvider {
    /// `BlockStateProvider.getState(RandomSource, BlockPos)`.
    pub fn get_state(&self, rng: &mut Rng, x: i32, y: i32, z: i32) -> u16 {
        match self {
            BlockStateProvider::Simple(state) => *state,
            BlockStateProvider::Weighted(entries) => {
                let total: u32 = entries.iter().map(|(_, w)| *w).sum();
                if total == 0 {
                    return 0;
                }
                let mut roll = rng.next_int_bounded(total as i32) as u32;
                for (state, weight) in entries {
                    if roll < *weight {
                        return *state;
                    }
                    roll -= *weight;
                }
                entries.last().map(|(s, _)| *s).unwrap_or(0)
            }
            BlockStateProvider::RandomizedInt {
                source,
                property,
                values,
            } => {
                let state = source.get_state(rng, x, y, z);
                let value = values.sample(rng);
                let block = block_of_state(state);
                let value_str = value.to_string();
                state_with(block, &[(property.as_str(), value_str.as_str())]).unwrap_or(state)
            }
            BlockStateProvider::Rotated(block) => {
                // `Direction.Axis.getRandom(random)` : X, Y, Z.
                let axis = match rng.next_int_bounded(3) {
                    0 => "x",
                    1 => "y",
                    _ => "z",
                };
                state_with(*block, &[("axis", axis)]).unwrap_or(*block)
            }
            BlockStateProvider::RuleBased { fallback, rules } => {
                // `getState(level, random, pos)` : le premier `if_true` gagne ;
                // l'évaluation a besoin du niveau (voir `get_state_in_level`).
                let _ = (fallback, rules);
                0
            }
            BlockStateProvider::Noise {
                noise,
                states,
                scale,
            } => {
                let value = noise.get_value(
                    x as f64 * *scale as f64,
                    y as f64 * *scale as f64,
                    z as f64 * *scale as f64,
                );
                state_from_noise_value(states, value)
            }
            BlockStateProvider::NoiseThreshold {
                noise,
                scale,
                threshold,
                high_chance,
                default_state,
                low_states,
                high_states,
            } => {
                let value = noise.get_value(
                    x as f64 * *scale as f64,
                    y as f64 * *scale as f64,
                    z as f64 * *scale as f64,
                );
                if value < *threshold as f64 {
                    pick_state(low_states, rng)
                } else if rng.next_float() < *high_chance {
                    pick_state(high_states, rng)
                } else {
                    *default_state
                }
            }
            BlockStateProvider::DualNoise {
                fast_noise,
                slow_noise,
                scale,
                slow_scale,
                variety_min,
                variety_max,
                states,
            } => {
                let slow = slow_noise.get_value(
                    ((x as f32) * *slow_scale) as f64,
                    ((y as f32) * *slow_scale) as f64,
                    ((z as f32) * *slow_scale) as f64,
                );
                let variety = clamped_map(
                    slow,
                    -1.0,
                    1.0,
                    *variety_min as f64,
                    (*variety_max + 1) as f64,
                ) as i32;
                let mut candidates = Vec::with_capacity(variety.max(0) as usize);
                for i in 0..variety {
                    let slow_at = slow_noise.get_value(
                        (((x + i * 54545) as f32) * *slow_scale) as f64,
                        ((y as f32) * *slow_scale) as f64,
                        (((z + i * 34234) as f32) * *slow_scale) as f64,
                    );
                    candidates.push(state_from_noise_value(states, slow_at));
                }
                let value = fast_noise.get_value(
                    x as f64 * *scale as f64,
                    y as f64 * *scale as f64,
                    z as f64 * *scale as f64,
                );
                state_from_noise_value(&candidates, value)
            }
        }
    }

    /// `RuleBasedBlockStateProvider.getState(WorldGenLevel, RandomSource, BlockPos)`.
    pub fn get_state_in_level(
        &self,
        level: &impl BlockGetter,
        rng: &mut Rng,
        x: i32,
        y: i32,
        z: i32,
    ) -> u16 {
        match self {
            BlockStateProvider::RuleBased { fallback, rules } => {
                for (predicate, then) in rules {
                    if predicate.test(level, x, y, z) {
                        return then.get_state_in_level(level, rng, x, y, z);
                    }
                }
                fallback.get_state_in_level(level, rng, x, y, z)
            }
            other => other.get_state(rng, x, y, z),
        }
    }

    /// Vrai si le provider est utilisable hors d'un niveau (aucune règle).
    pub fn is_level_independent(&self) -> bool {
        match self {
            BlockStateProvider::RuleBased { .. } => false,
            BlockStateProvider::RandomizedInt { source, .. } => source.is_level_independent(),
            _ => true,
        }
    }
}

/// `NoiseParameters` (`firstOctave` + `amplitudes`).
fn parse_noise_params(v: &Value) -> Result<NoiseParameters, String> {
    let amplitudes = v
        .get("amplitudes")
        .and_then(|a| a.as_array())
        .ok_or("noise sans amplitudes")?
        .iter()
        .map(|a| a.as_f64().unwrap_or(0.0))
        .collect();
    Ok(NoiseParameters {
        first_octave: v
            .get("firstOctave")
            .and_then(|o| o.as_i64())
            .unwrap_or(0) as i32,
        amplitudes,
    })
}

fn parse_noise_fields(
    obj: &serde_json::Map<String, Value>,
) -> Result<(NormalNoise, f32), String> {
    let seed = obj.get("seed").and_then(|v| v.as_i64()).unwrap_or(0);
    let noise = NormalNoise::create_legacy_seeded(
        seed,
        parse_noise_params(obj.get("noise").ok_or("provider sans noise")?)?,
    );
    Ok((
        noise,
        obj.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
    ))
}

fn parse_state_list(v: Option<&Value>) -> Result<Vec<u16>, String> {
    let list = v.and_then(|v| v.as_array()).ok_or("liste d'états attendue")?;
    list.iter().map(|entry| parse_state(Some(entry))).collect()
}

/// `Util.getRandom(list, random)` = `list.get(random.nextInt(size))`.
fn pick_state(states: &[u16], rng: &mut Rng) -> u16 {
    if states.is_empty() {
        0
    } else {
        states[rng.next_int_bounded(states.len() as i32) as usize]
    }
}

/// `NoiseBlockStateProvider.getStateAtValue`.
fn state_from_noise_value(states: &[u16], value: f64) -> u16 {
    if states.is_empty() {
        return 0;
    }
    let scaled = (1.0 + value) / 2.0;
    let scaled = if scaled < 0.0 {
        0.0
    } else if scaled > 0.9999 {
        0.9999
    } else {
        scaled
    };
    states[(scaled * states.len() as f64) as usize]
}

/// `MathHelper.clampedMap`.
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

/// Parse un `BlockStateProvider`.
pub fn parse_state_provider(v: &Value) -> Result<BlockStateProvider, String> {
    // Forme courte : `{"Name": "minecraft:stone", "Properties": {…}}`.
    if v.get("Name").is_some() {
        return Ok(BlockStateProvider::Simple(parse_state(Some(v))?));
    }
    let obj = v.as_object().ok_or("BlockStateProvider : objet attendu")?;
    // `DiskConfiguration.state_provider` est un `RuleBasedBlockStateProvider`
    // sérialisé sans `type` (fallback + rules à la racine).
    let ty = obj
        .get("type")
        .and_then(|t| t.as_str())
        .unwrap_or("minecraft:rule_based_state_provider");
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    Ok(match short {
        "simple_state_provider" => BlockStateProvider::Simple(parse_state(obj.get("state"))?),
        "weighted_state_provider" => {
            let entries = obj
                .get("entries")
                .and_then(|e| e.as_array())
                .ok_or("weighted_state_provider sans entries")?;
            let mut list = Vec::with_capacity(entries.len());
            for entry in entries {
                let state = parse_state(entry.get("data"))?;
                let weight = entry.get("weight").and_then(|w| w.as_u64()).unwrap_or(1) as u32;
                list.push((state, weight));
            }
            BlockStateProvider::Weighted(list)
        }
        "randomized_int_state_provider" => BlockStateProvider::RandomizedInt {
            source: Box::new(parse_state_provider(
                obj.get("source").ok_or("randomized_int sans source")?,
            )?),
            property: obj
                .get("property")
                .and_then(|p| p.as_str())
                .ok_or("randomized_int sans property")?
                .to_string(),
            values: parse_int_provider(obj.get("values").ok_or("randomized_int sans values")?)?,
        },
        "rotated_block_provider" => BlockStateProvider::Rotated(parse_state(obj.get("state"))?),
        "noise_provider" => {
            let (noise, scale) = parse_noise_fields(obj)?;
            BlockStateProvider::Noise {
                noise,
                states: parse_state_list(obj.get("states"))?,
                scale,
            }
        }
        "noise_threshold_provider" => {
            let (noise, scale) = parse_noise_fields(obj)?;
            BlockStateProvider::NoiseThreshold {
                noise,
                scale,
                threshold: obj
                    .get("threshold")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(-1.0) as f32,
                high_chance: obj
                    .get("high_chance")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
                default_state: parse_state(obj.get("default_state"))?,
                low_states: parse_state_list(obj.get("low_states"))?,
                high_states: parse_state_list(obj.get("high_states"))?,
            }
        }
        "dual_noise_provider" => {
            let (fast_noise, scale) = parse_noise_fields(obj)?;
            let seed = obj.get("seed").and_then(|v| v.as_i64()).unwrap_or(0);
            let slow = obj
                .get("slow_noise")
                .ok_or("dual_noise_provider sans slow_noise")?;
            let slow_noise = NormalNoise::create_legacy_seeded(seed, parse_noise_params(slow)?);
            let variety = obj.get("variety").ok_or("dual_noise_provider sans variety")?;
            BlockStateProvider::DualNoise {
                fast_noise,
                slow_noise,
                scale,
                slow_scale: obj
                    .get("slow_scale")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32,
                variety_min: variety
                    .get("min_inclusive")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
                variety_max: variety
                    .get("max_inclusive")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
                states: parse_state_list(obj.get("states"))?,
            }
        }
        "rule_based_state_provider" => {
            let fallback = Box::new(parse_state_provider(
                obj.get("fallback").ok_or("rule_based sans fallback")?,
            )?);
            let mut rules = Vec::new();
            if let Some(arr) = obj.get("rules").and_then(|r| r.as_array()) {
                for rule in arr {
                    let if_true =
                        parse_block_predicate(rule.get("if_true").ok_or("rule sans if_true")?)?;
                    let then = parse_state_provider(rule.get("then").ok_or("rule sans then")?)?;
                    rules.push((if_true, then));
                }
            }
            BlockStateProvider::RuleBased { fallback, rules }
        }
        other => return Err(format!("BlockStateProvider inconnu : {other}")),
    })
}

/// Provider « simple » à partir d'un nom de bloc (repli par défaut).
pub fn simple_block(name: &str) -> BlockStateProvider {
    BlockStateProvider::Simple(
        crate::minecraft_data::id_by_name(name)
            .map(default_state)
            .unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_and_weighted() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let simple = parse_state_provider(&serde_json::json!({
            "type": "minecraft:simple_state_provider",
            "state": {"Name": "minecraft:dirt"},
        }))
        .unwrap();
        let mut rng = Rng::xoroshiro_seed(1);
        assert_eq!(
            simple.get_state(&mut rng, 0, 0, 0),
            default_state(crate::world::chunk::BLOCK_DIRT)
        );
        let weighted = parse_state_provider(&serde_json::json!({
            "type": "minecraft:weighted_state_provider",
            "entries": [
                {"data": {"Name": "minecraft:stone"}, "weight": 1},
                {"data": {"Name": "minecraft:dirt"}, "weight": 3},
            ],
        }))
        .unwrap();
        for _ in 0..16 {
            let state = weighted.get_state(&mut rng, 0, 0, 0);
            let block = block_of_state(state);
            assert!(
                block == crate::world::chunk::BLOCK_STONE
                    || block == crate::world::chunk::BLOCK_DIRT,
                "bloc {block}"
            );
        }
    }
}
