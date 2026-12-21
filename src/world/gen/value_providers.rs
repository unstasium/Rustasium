//! Port de `util/valueproviders/*` et `world/level/levelgen/heightproviders/*`
//! (1.20.1) : `IntProvider`, `FloatProvider`, `HeightProvider`.
//!
//! Utilisés par les carvers (`configured_carver/*.json` : `y`, `yScale`,
//! `horizontal_radius_multiplier`, …) et par les features/placements
//! (`count`, `radius`, `height`, `height_range`, `xz_spread`, …).
//!
//! Les tirages reproduisent exactement les formules Java (`Mth.randomBetween`,
//! `Mth.randomBetweenInclusive`, `nextInt(nextInt(...) + 1)`, …).

use serde_json::Value;

use super::chunk_gen::Anchor;
use super::rng::{next_int_between, random_between, random_between_inclusive, Rng};

/// `WorldGenerationContext` : bornes verticales résolues (`resolveY`).
#[derive(Clone, Copy, Debug)]
pub struct WorldGenContext {
    pub min_y: i32,
    pub height: i32,
}

impl WorldGenContext {
    pub fn resolve(&self, anchor: Anchor) -> i32 {
        anchor.resolve_y(self.min_y, self.height)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// IntProvider
// ─────────────────────────────────────────────────────────────────────────────

/// `IntProvider` (constant, uniform, biased_to_bottom, very_biased_to_bottom,
/// trapezoid, weighted_list, clamped, clamped_normal).
#[derive(Clone, Debug)]
pub enum IntProvider {
    Constant(i32),
    Uniform {
        min: i32,
        max: i32,
    },
    BiasedToBottom {
        min: i32,
        max: i32,
    },
    VeryBiasedToBottom {
        min: i32,
        max: i32,
    },
    Trapezoid {
        min: i32,
        max: i32,
        plateau: i32,
    },
    WeightedList(Vec<(IntProvider, u32)>),
    Clamped {
        source: Box<IntProvider>,
        min: i32,
        max: i32,
    },
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min: i32,
        max: i32,
    },
}

impl IntProvider {
    /// `IntProvider.sample(RandomSource)`.
    pub fn sample(&self, rng: &mut Rng) -> i32 {
        match self {
            IntProvider::Constant(v) => *v,
            IntProvider::Uniform { min, max } => random_between_inclusive(rng, *min, *max),
            IntProvider::BiasedToBottom { min, max } => {
                let bound = *max - *min + 1;
                if bound <= 0 {
                    return *min;
                }
                let inner = rng.next_int_bounded(bound);
                *min + rng.next_int_bounded(inner + 1)
            }
            IntProvider::VeryBiasedToBottom { min, max } => {
                if *max <= *min {
                    return *min;
                }
                let k = next_int_between(rng, *min + 1, *max);
                let l = next_int_between(rng, *min, k - 1);
                next_int_between(rng, *min, l)
            }
            IntProvider::Trapezoid { min, max, plateau } => {
                let span = *max - *min;
                let lower = (span - *plateau) / 2;
                let upper = span - lower;
                if span <= 0 {
                    return *min;
                }
                // `TrapezoidInt`: min + nextInt(lower) + nextInt(upper + 1)
                *min + rng.next_int_bounded(lower + 1) + rng.next_int_bounded(upper + 1)
            }
            IntProvider::WeightedList(entries) => {
                let total: u32 = entries.iter().map(|(_, w)| *w).sum();
                if total == 0 {
                    return 0;
                }
                let mut roll = rng.next_int_bounded(total as i32) as u32;
                for (provider, weight) in entries {
                    if roll < *weight {
                        return provider.sample(rng);
                    }
                    roll -= *weight;
                }
                entries.last().map(|(p, _)| p.sample(rng)).unwrap_or(0)
            }
            IntProvider::Clamped { source, min, max } => source.sample(rng).clamp(*min, *max),
            IntProvider::ClampedNormal {
                mean,
                deviation,
                min,
                max,
            } => {
                // `Mth.clamp(Mth.nextGaussian(random, mean, deviation), min, max)` :
                // le cast `(float)` de la gaussienne précède la multiplication.
                let gaussian = rng.next_gaussian() as f32;
                let value = *mean + gaussian * *deviation;
                (value.clamp(*min as f32, *max as f32)) as i32
            }
        }
    }
}

/// Parse un `IntProvider` (entier nu = `constant`).
pub fn parse_int_provider(v: &Value) -> Result<IntProvider, String> {
    if let Some(i) = v.as_i64() {
        return Ok(IntProvider::Constant(i as i32));
    }
    let obj = v.as_object().ok_or("IntProvider : objet attendu")?;
    let ty = obj
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("IntProvider sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    // Forme imbriquée `{"type": …, "value": {…}}` (JSON Vanilla) : les champs
    // de configuration sont alors dans `value` (`constant` garde un scalaire).
    let fields = match obj.get("value").and_then(|v| v.as_object()) {
        Some(inner) => inner,
        None => obj,
    };
    let get_i =
        |o: &Value, k: &str| -> i32 { o.get(k).and_then(|v| v.as_i64()).unwrap_or(0) as i32 };
    Ok(match short {
        "constant" => IntProvider::Constant(get_i(v, "value")),
        "uniform" | "biased_to_bottom" | "very_biased_to_bottom" | "trapezoid" => {
            let min = get_i(&Value::Object(fields.clone()), "min_inclusive");
            let max = get_i(&Value::Object(fields.clone()), "max_inclusive");
            match short {
                "uniform" => IntProvider::Uniform { min, max },
                "biased_to_bottom" => IntProvider::BiasedToBottom { min, max },
                "very_biased_to_bottom" => IntProvider::VeryBiasedToBottom { min, max },
                _ => IntProvider::Trapezoid {
                    min,
                    max,
                    plateau: get_i(&Value::Object(fields.clone()), "plateau"),
                },
            }
        }
        "weighted_list" => {
            let dist = fields
                .get("distribution")
                .and_then(|d| d.as_array())
                .ok_or("weighted_list sans distribution")?;
            let mut entries = Vec::with_capacity(dist.len());
            for entry in dist {
                let data = entry.get("data").ok_or("weighted_list : data manquant")?;
                let weight = entry.get("weight").and_then(|w| w.as_u64()).unwrap_or(1) as u32;
                entries.push((parse_int_provider(data)?, weight));
            }
            IntProvider::WeightedList(entries)
        }
        "clamped" => IntProvider::Clamped {
            source: Box::new(parse_int_provider(
                fields.get("source").ok_or("clamped sans source")?,
            )?),
            min: get_i(&Value::Object(fields.clone()), "min_inclusive"),
            max: get_i(&Value::Object(fields.clone()), "max_inclusive"),
        },
        "clamped_normal" => IntProvider::ClampedNormal {
            mean: fields.get("mean").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            deviation: fields
                .get("deviation")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32,
            min: get_i(&Value::Object(fields.clone()), "min_inclusive"),
            max: get_i(&Value::Object(fields.clone()), "max_inclusive"),
        },
        other => return Err(format!("IntProvider inconnu : {other}")),
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// FloatProvider
// ─────────────────────────────────────────────────────────────────────────────

/// `FloatProvider` (constant, uniform, trapezoid, clamped_normal).
#[derive(Clone, Debug)]
pub enum FloatProvider {
    Constant(f32),
    Uniform {
        min: f32,
        max: f32,
    },
    Trapezoid {
        min: f32,
        max: f32,
        plateau: f32,
    },
    ClampedNormal {
        mean: f32,
        deviation: f32,
        min: f32,
        max: f32,
    },
}

impl FloatProvider {
    /// `FloatProvider.sample(RandomSource)`.
    pub fn sample(&self, rng: &mut Rng) -> f32 {
        match self {
            FloatProvider::Constant(v) => *v,
            FloatProvider::Uniform { min, max } => random_between(rng, *min, *max),
            FloatProvider::Trapezoid { min, max, plateau } => {
                let span = max - min;
                let f1 = (span - plateau) / 2.0;
                let f2 = span - f1;
                min + rng.next_float() * f2 + rng.next_float() * f1
            }
            // `Mth.clamp(Mth.nextGaussian(random, mean, deviation), min, max)`.
            FloatProvider::ClampedNormal {
                mean,
                deviation,
                min,
                max,
            } => {
                let gaussian = rng.next_gaussian() as f32;
                (*mean + gaussian * *deviation).clamp(*min, *max)
            }
        }
    }
}

/// Parse un `FloatProvider` (nombre nu = `constant`).
pub fn parse_float_provider(v: &Value) -> Result<FloatProvider, String> {
    if let Some(f) = v.as_f64() {
        return Ok(FloatProvider::Constant(f as f32));
    }
    let obj = v.as_object().ok_or("FloatProvider : objet attendu")?;
    let ty = obj
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("FloatProvider sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    let fields = match obj.get("value").and_then(|v| v.as_object()) {
        Some(inner) => inner,
        None => obj,
    };
    let get_f = |o: &serde_json::Map<String, Value>, k: &str| -> f32 {
        o.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
    };
    Ok(match short {
        "constant" => FloatProvider::Constant(get_f(obj, "value")),
        "uniform" => FloatProvider::Uniform {
            min: get_f(fields, "min_inclusive"),
            max: get_f(fields, "max_exclusive"),
        },
        "trapezoid" => FloatProvider::Trapezoid {
            min: get_f(fields, "min"),
            max: get_f(fields, "max"),
            plateau: get_f(fields, "plateau"),
        },
        "clamped_normal" => FloatProvider::ClampedNormal {
            mean: get_f(fields, "mean"),
            deviation: get_f(fields, "deviation"),
            min: get_f(fields, "min"),
            max: get_f(fields, "max"),
        },
        other => return Err(format!("FloatProvider inconnu : {other}")),
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// HeightProvider
// ─────────────────────────────────────────────────────────────────────────────

/// `HeightProvider` (constant, uniform, biased_to_bottom,
/// very_biased_to_bottom, trapezoid, weighted_list).
#[derive(Clone, Debug)]
pub enum HeightProvider {
    Constant(Anchor),
    Uniform {
        min: Anchor,
        max: Anchor,
    },
    BiasedToBottom {
        min: Anchor,
        max: Anchor,
        inner: i32,
    },
    VeryBiasedToBottom {
        min: Anchor,
        max: Anchor,
        inner: i32,
    },
    Trapezoid {
        min: Anchor,
        max: Anchor,
        plateau: i32,
    },
    WeightedList(Vec<(HeightProvider, u32)>),
}

impl HeightProvider {
    /// `HeightProvider.sample(RandomSource, WorldGenerationContext)`.
    pub fn sample(&self, rng: &mut Rng, ctx: &WorldGenContext) -> i32 {
        match self {
            HeightProvider::Constant(anchor) => ctx.resolve(*anchor),
            HeightProvider::Uniform { min, max } => {
                let i = ctx.resolve(*min);
                let j = ctx.resolve(*max);
                if i > j {
                    return i;
                }
                random_between_inclusive(rng, i, j)
            }
            HeightProvider::BiasedToBottom { min, max, inner } => {
                let i = ctx.resolve(*min);
                let j = ctx.resolve(*max);
                if j - i - *inner + 1 <= 0 {
                    return i;
                }
                let k = rng.next_int_bounded(j - i - *inner + 1);
                rng.next_int_bounded(k + *inner) + i
            }
            HeightProvider::VeryBiasedToBottom { min, max, inner } => {
                let i = ctx.resolve(*min);
                let j = ctx.resolve(*max);
                if j - i - *inner + 1 <= 0 {
                    return i;
                }
                let k = next_int_between(rng, i + *inner, j);
                let l = next_int_between(rng, i, k - 1);
                next_int_between(rng, i, l - 1 + *inner)
            }
            HeightProvider::Trapezoid { min, max, plateau } => {
                let i = ctx.resolve(*min);
                let j = ctx.resolve(*max);
                let span = j - i;
                if span <= 0 {
                    return i;
                }
                // `TrapezoidHeight.sample`.
                if *plateau >= span {
                    return random_between_inclusive(rng, i, j);
                }
                let lower = (span - *plateau) / 2;
                let upper = span - lower;
                i + random_between_inclusive(rng, 0, upper)
                    + random_between_inclusive(rng, 0, lower)
            }
            HeightProvider::WeightedList(entries) => {
                let total: u32 = entries.iter().map(|(_, w)| *w).sum();
                if total == 0 {
                    return 0;
                }
                let mut roll = rng.next_int_bounded(total as i32) as u32;
                for (provider, weight) in entries {
                    if roll < *weight {
                        return provider.sample(rng, ctx);
                    }
                    roll -= *weight;
                }
                entries.last().map(|(p, _)| p.sample(rng, ctx)).unwrap_or(0)
            }
        }
    }
}

/// Parse un `HeightProvider`.
pub fn parse_height_provider(v: &Value) -> Result<HeightProvider, String> {
    let obj = v.as_object().ok_or("HeightProvider : objet attendu")?;
    let ty = obj
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("HeightProvider sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    let anchor = |name: &str| -> Anchor { super::chunk_gen::parse_anchor(obj.get(name)) };
    Ok(match short {
        "constant" => HeightProvider::Constant(anchor("value")),
        "uniform" => HeightProvider::Uniform {
            min: anchor("min_inclusive"),
            max: anchor("max_inclusive"),
        },
        "biased_to_bottom" => HeightProvider::BiasedToBottom {
            min: anchor("min_inclusive"),
            max: anchor("max_inclusive"),
            inner: obj.get("inner").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
        },
        "very_biased_to_bottom" => HeightProvider::VeryBiasedToBottom {
            min: anchor("min_inclusive"),
            max: anchor("max_inclusive"),
            inner: obj.get("inner").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
        },
        "trapezoid" => HeightProvider::Trapezoid {
            min: anchor("min_inclusive"),
            max: anchor("max_inclusive"),
            plateau: obj.get("plateau").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        },
        "weighted_list" => {
            let dist = obj
                .get("distribution")
                .and_then(|d| d.as_array())
                .ok_or("weighted_list sans distribution")?;
            let mut entries = Vec::with_capacity(dist.len());
            for entry in dist {
                let data = entry.get("data").ok_or("weighted_list : data manquant")?;
                let weight = entry.get("weight").and_then(|w| w.as_u64()).unwrap_or(1) as u32;
                entries.push((parse_height_provider(data)?, weight));
            }
            HeightProvider::WeightedList(entries)
        }
        other => return Err(format!("HeightProvider inconnu : {other}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::rng::Rng;

    /// Tirages uniformes reproductibles (mêmes valeurs pour la même graine).
    #[test]
    fn uniform_providers_are_deterministic() {
        let provider = IntProvider::Uniform { min: -5, max: 9 };
        let mut a = Rng::xoroshiro_seed(42);
        let mut b = Rng::xoroshiro_seed(42);
        for _ in 0..32 {
            assert_eq!(provider.sample(&mut a), provider.sample(&mut b));
        }
        let fp = FloatProvider::Uniform { min: 0.7, max: 1.4 };
        let mut a = Rng::xoroshiro_seed(7);
        let mut b = Rng::xoroshiro_seed(7);
        for _ in 0..32 {
            assert_eq!(fp.sample(&mut a).to_bits(), fp.sample(&mut b).to_bits());
        }
    }

    /// `UniformHeight` : bornes résolues (`above_bottom`/`absolute`).
    #[test]
    fn height_provider_resolves_anchors() {
        let provider = HeightProvider::Uniform {
            min: Anchor::AboveBottom(8),
            max: Anchor::Absolute(180),
        };
        let ctx = WorldGenContext {
            min_y: -64,
            height: 384,
        };
        let mut rng = Rng::xoroshiro_seed(1);
        for _ in 0..64 {
            let y = provider.sample(&mut rng, &ctx);
            assert!((-56..=180).contains(&y), "y = {y}");
        }
    }

    /// Parse les JSON réels des carvers (`cave.json`, `canyon.json`).
    #[test]
    fn parses_carver_value_providers() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let root = std::path::Path::new(super::super::router::DEFAULT_DATA_ROOT);
        for name in ["cave", "cave_extra_underground", "canyon"] {
            let text = std::fs::read_to_string(
                root.join("configured_carver").join(format!("{name}.json")),
            )
            .expect("configured_carver");
            let json: Value = serde_json::from_str(&text).unwrap();
            let config = &json["config"];
            parse_float_provider(&config["yScale"]).expect("yScale");
            if name == "canyon" {
                parse_float_provider(&config["vertical_rotation"]).expect("vertical_rotation");
                parse_float_provider(&config["shape"]["thickness"]).expect("thickness");
            } else {
                parse_float_provider(&config["horizontal_radius_multiplier"]).expect("horizontal");
            }
            parse_height_provider(&config["y"]).expect("y");
        }
    }
}
