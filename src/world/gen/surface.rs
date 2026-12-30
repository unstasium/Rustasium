//! Port de `SurfaceSystem.java` + `SurfaceRules.java` (1.20.1) : matériaux de
//! surface appliqués **après** l'étape NOISE (ordre Vanilla : NOISE → SURFACE →
//! CARVERS → FEATURES ; les carvers, qui peuvent creuser sous la surface et
//! déclencher `topMaterial`, relèvent de `carver.rs`).
//!
//! L'arbre de règles n'est pas recodé en dur : il est parsé depuis le champ
//! `surface_rule` de `noise_settings/overworld.json`, qui est la forme
//! sérialisée exacte de `SurfaceRuleData.overworldLike(true, false, true)`
//! (`bedrock_floor`, `above_preliminary_surface` → matériaux par biome,
//! `deepslate`). Toutes les conditions utilisées par l'overworld 1.20.1 sont
//! supportées : `above_preliminary_surface`, `biome`, `hole`, `noise_threshold`,
//! `not`, `steep`, `stone_depth`, `temperature`, `vertical_gradient`, `water`,
//! `y_above` (et les règles `block`/`sequence`/`condition`/`bandlands`).
//!
//! Sont également portés, car utilisés par `SurfaceSystem` :
//! - `getSurfaceDepth` / `getSurfaceSecondary` / `getBand` (+ `generateBands`) ;
//! - `erodedBadlandsExtension` et `frozenOceanExtension` ;
//! - le biome « zoomé » de `BiomeManager.getBiome` (recherche floue sur les 8
//!   coins quart, `getFiddledDistance` + `obfuscateSeed`), qui alimente les
//!   conditions `biome`/`temperature` et les extensions ;
//! - la température de biome (`Biome.getTemperature`, modificateur FROZEN,
//!   atténuation au-dessus de y=80) pour la condition `temperature`.
//!
//! Les conditions sont mémoïsées comme Java : `LazyXZCondition` par colonne
//! (compteur `lastUpdateXZ`) et `LazyYCondition` par niveau (compteur
//! `lastUpdateY`) ; chaque nœud de l'arbre reçoit un identifiant à la
//! construction, les caches sont deux petits tableaux dans le contexte.

use std::rc::Rc;

use serde_json::Value;

use super::biome::{biome, biome_registry, BiomeId};
use super::blocks::{is_fluid_block, surface_block_fallback, BLOCK_AIR, BLOCK_STONE, BLOCK_WATER};
use super::chunk_gen::{parse_anchor, HeightmapKind, Heightmaps, OverworldGenerator};
use super::density::NoiseSource;
use super::noise::NormalNoise;
use super::noise_chunk::{lerp2, NoiseChunk, PreliminarySurface};
use super::rng::{PositionalFactory, RandomSourceLike, RngLike};
use super::router::NoiseFactory;
use crate::world::block::{block_of_state, default_state, is_air_state, state_with};
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Z};

/// `DimensionType.WAY_BELOW_MIN_Y` (`MIN_Y << 4`).
const WAY_BELOW_MIN_Y: i32 = -1024;

// ─────────────────────────────────────────────────────────────────────────────
// Arbre de règles (`SurfaceRules.RuleSource`)
// ─────────────────────────────────────────────────────────────────────────────

/// `SurfaceRules.RuleSource` : `block`, `sequence`, `condition`, `bandlands`.
#[derive(Clone, Debug)]
pub enum SurfaceRule {
    /// `SequenceRuleSource` : première règle qui renvoie un état gagne.
    Sequence(Vec<SurfaceRule>),
    /// `BlockRuleSource` : état par défaut du bloc (résolu au chargement).
    Block(u16),
    /// `TestRuleSource` : `if_true` → `then_run`.
    Condition {
        condition: Condition,
        then_run: Box<SurfaceRule>,
    },
    /// `Bandlands` : `SurfaceSystem.getBand(x, y, z)`.
    Bandlands,
}

/// `SurfaceRules.ConditionSource` appliquée (avec son identifiant de cache).
#[derive(Clone, Debug)]
pub struct Condition {
    pub id: usize,
    pub kind: ConditionKind,
}

/// Les conditions de l'overworld 1.20.1.
#[derive(Clone, Debug)]
pub enum ConditionKind {
    AbovePreliminarySurface,
    Biome(Vec<BiomeId>),
    Hole,
    NoiseThreshold {
        noise: Rc<NormalNoise>,
        min: f64,
        max: f64,
    },
    Not(Box<Condition>),
    Steep,
    StoneDepth {
        offset: i32,
        add_surface_depth: bool,
        secondary_depth_range: i32,
        ceiling: bool,
    },
    Temperature,
    VerticalGradient {
        factory: PositionalFactory,
        true_at_and_below: i32,
        false_at_and_above: i32,
    },
    Water {
        offset: i32,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
    YAbove {
        y: i32,
        surface_depth_multiplier: i32,
        add_stone_depth: bool,
    },
}

impl Condition {
    /// `Condition.test()` (les conditions « lazy » sont mémoïsées comme Java).
    fn test(&self, ctx: &mut SurfaceContext, heightmaps: &Heightmaps) -> bool {
        match &self.kind {
            // Non lazy en Java : `blockY >= getMinSurfaceLevel()` (lui-même caché).
            ConditionKind::AbovePreliminarySurface => ctx.block_y >= ctx.get_min_surface_level(),
            ConditionKind::Hole => ctx.xz_cached(self.id, |c| c.surface_depth <= 0),
            ConditionKind::Steep => ctx.xz_cached(self.id, |c| c.steep(heightmaps)),
            ConditionKind::NoiseThreshold { noise, min, max } => ctx.xz_cached(self.id, |c| {
                let v = noise.get_value(c.block_x as f64, 0.0, c.block_z as f64);
                v >= *min && v <= *max
            }),
            ConditionKind::Biome(list) => ctx.y_cached(self.id, |c| {
                let b = c.biome();
                list.contains(&b)
            }),
            ConditionKind::Temperature => ctx.y_cached(self.id, |c| {
                let b = c.biome();
                biome(b)
                    .map(|biome| biome.cold_enough_to_snow(c.block_x, c.block_y, c.block_z))
                    .unwrap_or(false)
            }),
            ConditionKind::Not(inner) => !inner.test(ctx, heightmaps),
            ConditionKind::StoneDepth {
                offset,
                add_surface_depth,
                secondary_depth_range,
                ceiling,
            } => ctx.y_cached(self.id, |c| {
                let i = if *ceiling {
                    c.stone_depth_below
                } else {
                    c.stone_depth_above
                };
                let j = if *add_surface_depth {
                    c.surface_depth
                } else {
                    0
                };
                let k = if *secondary_depth_range == 0 {
                    0
                } else {
                    mth_map(
                        c.get_surface_secondary(),
                        -1.0,
                        1.0,
                        0.0,
                        *secondary_depth_range as f64,
                    ) as i32
                };
                i <= 1 + offset + j + k
            }),
            ConditionKind::Water {
                offset,
                surface_depth_multiplier,
                add_stone_depth,
            } => ctx.y_cached(self.id, |c| {
                c.water_height == i32::MIN
                    || c.block_y
                        + (if *add_stone_depth {
                            c.stone_depth_above
                        } else {
                            0
                        })
                        >= c.water_height + offset + c.surface_depth * surface_depth_multiplier
            }),
            ConditionKind::YAbove {
                y,
                surface_depth_multiplier,
                add_stone_depth,
            } => ctx.y_cached(self.id, |c| {
                c.block_y
                    + (if *add_stone_depth {
                        c.stone_depth_above
                    } else {
                        0
                    })
                    >= y + c.surface_depth * surface_depth_multiplier
            }),
            ConditionKind::VerticalGradient {
                factory,
                true_at_and_below,
                false_at_and_above,
            } => ctx.y_cached(self.id, |c| {
                let y = c.block_y;
                if y <= *true_at_and_below {
                    true
                } else if y >= *false_at_and_above {
                    false
                } else {
                    let d0 = mth_map(
                        y as f64,
                        *true_at_and_below as f64,
                        *false_at_and_above as f64,
                        1.0,
                        0.0,
                    );
                    (factory.at(c.block_x, y, c.block_z).next_float() as f64) < d0
                }
            }),
        }
    }
}

impl SurfaceRule {
    /// `SurfaceRule.tryApply(x, y, z)`.
    pub(crate) fn try_apply(
        &self,
        ctx: &mut SurfaceContext,
        heightmaps: &Heightmaps,
    ) -> Option<u16> {
        match self {
            SurfaceRule::Sequence(rules) => rules
                .iter()
                .find_map(|rule| rule.try_apply(ctx, heightmaps)),
            SurfaceRule::Block(state) => Some(*state),
            SurfaceRule::Condition {
                condition,
                then_run,
            } => {
                if condition.test(ctx, heightmaps) {
                    then_run.try_apply(ctx, heightmaps)
                } else {
                    None
                }
            }
            SurfaceRule::Bandlands => {
                Some(ctx.system.get_band(ctx.block_x, ctx.block_y, ctx.block_z))
            }
        }
    }
}

/// `Mth.map` (double).
fn mth_map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    from_value + (v - from) * (to_value - from_value) / (to - from)
}

// ─────────────────────────────────────────────────────────────────────────────
// Parsing de l'arbre `surface_rule`
// ─────────────────────────────────────────────────────────────────────────────

/// Parseur de l'arbre `surface_rule` (JSON sérialisé de `SurfaceRuleData`).
pub struct SurfaceRuleParser<'a> {
    /// Fabrique de bruits (`RandomState.getOrCreateNoise`).
    pub factory: &'a mut NoiseFactory,
    /// `RandomState.random` (fabriques `vertical_gradient` par nom).
    pub noise_random: &'a PositionalFactory,
    pub min_y: i32,
    pub height: i32,
    /// Prochain identifiant de condition (taille des caches du contexte).
    pub next_condition_id: usize,
}

impl SurfaceRuleParser<'_> {
    /// `RuleSource.CODEC` : `sequence` / `block` / `condition` / `bandlands`.
    pub fn parse_rule(&mut self, json: &Value) -> Result<SurfaceRule, String> {
        let kind = json
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "surface_rule: champ \"type\" manquant".to_string())?;
        match kind {
            "minecraft:sequence" => {
                let sequence = json
                    .get("sequence")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "surface_rule: \"sequence\" manquante".to_string())?;
                let mut rules = Vec::with_capacity(sequence.len());
                for child in sequence {
                    rules.push(self.parse_rule(child)?);
                }
                Ok(SurfaceRule::Sequence(rules))
            }
            "minecraft:block" => {
                let state = json
                    .get("result_state")
                    .ok_or_else(|| "surface_rule: \"result_state\" manquant".to_string())?;
                Ok(SurfaceRule::Block(parse_block_state(state)?))
            }
            "minecraft:condition" => {
                let if_true = json
                    .get("if_true")
                    .ok_or_else(|| "surface_rule: \"if_true\" manquant".to_string())?;
                let then_run = json
                    .get("then_run")
                    .ok_or_else(|| "surface_rule: \"then_run\" manquant".to_string())?;
                let condition = self.parse_condition(if_true)?;
                Ok(SurfaceRule::Condition {
                    condition,
                    then_run: Box::new(self.parse_rule(then_run)?),
                })
            }
            "minecraft:bandlands" => Ok(SurfaceRule::Bandlands),
            other => Err(format!(
                "surface_rule: type de règle non supporté : {other}"
            )),
        }
    }

    /// `ConditionSource.CODEC` (les 12 conditions de l'overworld).
    pub fn parse_condition(&mut self, json: &Value) -> Result<Condition, String> {
        let kind = json
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "surface_rule: condition sans \"type\"".to_string())?;
        let condition_kind = match kind {
            "minecraft:above_preliminary_surface" => ConditionKind::AbovePreliminarySurface,
            "minecraft:biome" => {
                let list = json
                    .get("biome_is")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "biome: \"biome_is\" manquant".to_string())?;
                let registry = biome_registry()?;
                let mut ids = Vec::with_capacity(list.len());
                for entry in list {
                    let name = entry
                        .as_str()
                        .ok_or_else(|| "biome_is: entrée non textuelle".to_string())?;
                    let id = registry
                        .id(name)
                        .ok_or_else(|| format!("biome_is: biome inconnu {name}"))?;
                    ids.push(id);
                }
                ConditionKind::Biome(ids)
            }
            "minecraft:hole" => ConditionKind::Hole,
            "minecraft:noise_threshold" => {
                let noise_name = json
                    .get("noise")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "noise_threshold: \"noise\" manquant".to_string())?;
                let min = json
                    .get("min_threshold")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "noise_threshold: \"min_threshold\" manquant".to_string())?;
                let max = json
                    .get("max_threshold")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "noise_threshold: \"max_threshold\" manquant".to_string())?;
                let noise = self.factory.normal_noise(noise_name)?;
                ConditionKind::NoiseThreshold { noise, min, max }
            }
            "minecraft:not" => {
                let inner = json
                    .get("invert")
                    .ok_or_else(|| "not: \"invert\" manquant".to_string())?;
                ConditionKind::Not(Box::new(self.parse_condition(inner)?))
            }
            "minecraft:steep" => ConditionKind::Steep,
            "minecraft:stone_depth" => {
                let offset = int_field(json, "offset")?;
                let add_surface_depth = bool_field(json, "add_surface_depth")?;
                let secondary_depth_range = int_field(json, "secondary_depth_range")?;
                let surface_type = json
                    .get("surface_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("floor");
                let ceiling = match surface_type {
                    "floor" => false,
                    "ceiling" => true,
                    other => return Err(format!("stone_depth: surface_type inconnu {other}")),
                };
                ConditionKind::StoneDepth {
                    offset,
                    add_surface_depth,
                    secondary_depth_range,
                    ceiling,
                }
            }
            "minecraft:temperature" => ConditionKind::Temperature,
            "minecraft:vertical_gradient" => {
                let name = json
                    .get("random_name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "vertical_gradient: \"random_name\" manquant".to_string())?;
                let true_at_and_below =
                    parse_anchor(json.get("true_at_and_below")).resolve_y(self.min_y, self.height);
                let false_at_and_above =
                    parse_anchor(json.get("false_at_and_above")).resolve_y(self.min_y, self.height);
                // `RandomState.getOrCreateRandomFactory(name)` =
                // `random.fromHashOf(name).forkPositional()`.
                let mut gradient_random = self.noise_random.from_hash_of(name);
                ConditionKind::VerticalGradient {
                    factory: gradient_random.fork_positional(),
                    true_at_and_below,
                    false_at_and_above,
                }
            }
            "minecraft:water" => ConditionKind::Water {
                offset: int_field(json, "offset")?,
                surface_depth_multiplier: int_field(json, "surface_depth_multiplier")?,
                add_stone_depth: bool_field(json, "add_stone_depth")?,
            },
            "minecraft:y_above" => {
                let y = parse_anchor(json.get("anchor")).resolve_y(self.min_y, self.height);
                ConditionKind::YAbove {
                    y,
                    surface_depth_multiplier: int_field(json, "surface_depth_multiplier")?,
                    add_stone_depth: bool_field(json, "add_stone_depth")?,
                }
            }
            other => return Err(format!("surface_rule: condition non supportée : {other}")),
        };
        let id = self.next_condition_id;
        self.next_condition_id += 1;
        Ok(Condition {
            id,
            kind: condition_kind,
        })
    }
}

fn int_field(json: &Value, name: &str) -> Result<i32, String> {
    json.get(name)
        .and_then(|v| v.as_i64())
        .map(|v| v as i32)
        .ok_or_else(|| format!("surface_rule: champ entier {name:?} manquant"))
}

fn bool_field(json: &Value, name: &str) -> Result<bool, String> {
    json.get(name)
        .and_then(|v| v.as_bool())
        .ok_or_else(|| format!("surface_rule: champ booléen {name:?} manquant"))
}

/// `BlockState.CODEC` : `Name` + `Properties` → ID d'état Prismarine.
fn parse_block_state(json: &Value) -> Result<u16, String> {
    let name = json
        .get("Name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "result_state: \"Name\" manquant".to_string())?;
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let fallback = surface_block_fallback(short)
        .ok_or_else(|| format!("result_state: bloc non supporté {name}"))?;
    let block = crate::minecraft_data::id_by_name(short).unwrap_or(fallback);
    let mut props: Vec<(&str, &str)> = Vec::new();
    if let Some(Value::Object(map)) = json.get("Properties") {
        for (key, value) in map {
            if let Some(v) = value.as_str() {
                props.push((key.as_str(), v));
            }
        }
    }
    if props.is_empty() {
        Ok(default_state(block))
    } else {
        // Registre absent (tests sans données) : état par défaut documenté.
        Ok(state_with(block, &props).unwrap_or_else(|| default_state(block)))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SurfaceSystem
// ─────────────────────────────────────────────────────────────────────────────

/// `SurfaceSystem` : bruits dédiés, bandes d'argile et matériaux des extensions.
pub struct SurfaceSystem {
    /// État par défaut (`settings.defaultBlock()`, pierre).
    pub default_block_state: u16,
    /// Bloc par défaut (pierre) — comparaisons `is(defaultBlock.getBlock())`.
    pub default_block_id: u16,
    pub sea_level: i32,
    /// `generateBands` : 192 états de terracotta.
    clay_bands: [u16; 192],
    clay_bands_offset_noise: Rc<NormalNoise>,
    surface_noise: Rc<NormalNoise>,
    surface_secondary_noise: Rc<NormalNoise>,
    badlands_pillar_noise: Rc<NormalNoise>,
    badlands_pillar_roof_noise: Rc<NormalNoise>,
    badlands_surface_noise: Rc<NormalNoise>,
    iceberg_pillar_noise: Rc<NormalNoise>,
    iceberg_pillar_roof_noise: Rc<NormalNoise>,
    iceberg_surface_noise: Rc<NormalNoise>,
    /// `RandomState.random` (`SurfaceSystem.noiseRandom`).
    noise_random: PositionalFactory,
    /// `minecraft:eroded_badlands` (`erodedBadlandsExtension`).
    pub eroded_badlands: BiomeId,
    /// `frozen_ocean` / `deep_frozen_ocean` (`frozenOceanExtension`).
    pub frozen_oceans: [BiomeId; 2],
    snow_block_state: u16,
    packed_ice_state: u16,
}

impl SurfaceSystem {
    /// `new SurfaceSystem(randomState, defaultBlock, seaLevel, random)`.
    pub fn load(
        noise_random: PositionalFactory,
        default_block_id: u16,
        default_block_state: u16,
        sea_level: i32,
        factory: &mut NoiseFactory,
    ) -> Result<Self, String> {
        let clay_bands_offset_noise = factory.normal_noise("minecraft:clay_bands_offset")?;
        let surface_noise = factory.normal_noise("minecraft:surface")?;
        let surface_secondary_noise = factory.normal_noise("minecraft:surface_secondary")?;
        let badlands_pillar_noise = factory.normal_noise("minecraft:badlands_pillar")?;
        let badlands_pillar_roof_noise = factory.normal_noise("minecraft:badlands_pillar_roof")?;
        let badlands_surface_noise = factory.normal_noise("minecraft:badlands_surface")?;
        let iceberg_pillar_noise = factory.normal_noise("minecraft:iceberg_pillar")?;
        let iceberg_pillar_roof_noise = factory.normal_noise("minecraft:iceberg_pillar_roof")?;
        let iceberg_surface_noise = factory.normal_noise("minecraft:iceberg_surface")?;

        // `clayBands = generateBands(random.fromHashOf(new ResourceLocation("clay_bands")))`.
        let mut clay_random = noise_random.from_hash_of("minecraft:clay_bands");
        let clay_bands = generate_bands(&mut clay_random);

        let registry = biome_registry()?;
        let eroded_badlands = registry
            .id("minecraft:eroded_badlands")
            .ok_or("biome minecraft:eroded_badlands absent du registre")?;
        let frozen_ocean = registry
            .id("minecraft:frozen_ocean")
            .ok_or("biome minecraft:frozen_ocean absent du registre")?;
        let deep_frozen_ocean = registry
            .id("minecraft:deep_frozen_ocean")
            .ok_or("biome minecraft:deep_frozen_ocean absent du registre")?;

        Ok(Self {
            default_block_state,
            default_block_id,
            sea_level,
            clay_bands,
            clay_bands_offset_noise,
            surface_noise,
            surface_secondary_noise,
            badlands_pillar_noise,
            badlands_pillar_roof_noise,
            badlands_surface_noise,
            iceberg_pillar_noise,
            iceberg_pillar_roof_noise,
            iceberg_surface_noise,
            noise_random,
            eroded_badlands,
            frozen_oceans: [frozen_ocean, deep_frozen_ocean],
            snow_block_state: surface_state("snow_block"),
            packed_ice_state: surface_state("packed_ice"),
        })
    }

    /// `SurfaceSystem.getSurfaceDepth(x, z)`.
    fn get_surface_depth(&self, x: i32, z: i32) -> i32 {
        let d0 = self.surface_noise.get_value(x as f64, 0.0, z as f64);
        (d0 * 2.75 + 3.0 + self.noise_random.at(x, 0, z).next_double() * 0.25) as i32
    }

    /// `SurfaceSystem.getSurfaceSecondary(x, z)`.
    fn get_surface_secondary(&self, x: i32, z: i32) -> f64 {
        self.surface_secondary_noise
            .get_value(x as f64, 0.0, z as f64)
    }

    /// `SurfaceSystem.getBand(x, y, z)` (`Math.round` = `floor(x + 0.5)`).
    fn get_band(&self, x: i32, y: i32, z: i32) -> u16 {
        let i = ((self
            .clay_bands_offset_noise
            .get_value(x as f64, 0.0, z as f64)
            * 4.0)
            + 0.5)
            .floor() as i32;
        let len = self.clay_bands.len() as i32;
        let index = (y + i + len).rem_euclid(len);
        self.clay_bands[index as usize]
    }

    /// `biome.is(Biomes.FROZEN_OCEAN) || biome.is(Biomes.DEEP_FROZEN_OCEAN)`.
    pub fn is_frozen_ocean(&self, biome: BiomeId) -> bool {
        self.frozen_oceans.contains(&biome)
    }

    /// `SurfaceSystem.erodedBadlandsExtension(column, x, z, surfaceY, heightAccessor)`.
    fn eroded_badlands_extension(
        &self,
        chunk: &mut Chunk,
        heightmaps: &mut Heightmaps,
        x: i32,
        z: i32,
        surface_y: i32,
    ) {
        let d1 = (self
            .badlands_surface_noise
            .get_value(x as f64, 0.0, z as f64)
            * 8.25)
            .abs()
            .min(
                self.badlands_pillar_noise
                    .get_value(x as f64 * 0.2, 0.0, z as f64 * 0.2)
                    * 15.0,
            );
        if d1 <= 0.0 {
            return;
        }
        let d4 = (self
            .badlands_pillar_roof_noise
            .get_value(x as f64 * 0.75, 0.0, z as f64 * 0.75)
            * 1.5)
            .abs();
        let d5 = 64.0 + (d1 * d1 * 2.5).min((d4 * 50.0).ceil() + 24.0);
        let i = d5.floor() as i32;
        if surface_y > i {
            return;
        }
        let min_y = heightmaps.min_y();
        let lx = (x - chunk.chunk_x * CHUNK_SIZE_X as i32) as usize;
        let lz = (z - chunk.chunk_z * CHUNK_SIZE_Z as i32) as usize;

        let mut j = i;
        while j >= min_y {
            let state = chunk.get_state(lx, (j - min_y) as usize, lz);
            if block_of_state(state) == self.default_block_id {
                break;
            }
            if block_of_state(state) == BLOCK_WATER {
                return;
            }
            j -= 1;
        }
        let mut k = i;
        while k >= min_y && is_air_state(chunk.get_state(lx, (k - min_y) as usize, lz)) {
            chunk.set_state(lx, (k - min_y) as usize, lz, self.default_block_state);
            heightmaps.update(chunk, lx, k, lz);
            k -= 1;
        }
    }

    /// `SurfaceSystem.frozenOceanExtension(minSurfaceLevel, biome, column, pos, x, z, surfaceY)`.
    #[allow(clippy::too_many_arguments)]
    fn frozen_ocean_extension(
        &self,
        chunk: &mut Chunk,
        heightmaps: &mut Heightmaps,
        biome_id: BiomeId,
        x: i32,
        z: i32,
        surface_y: i32,
        min_surface_level: i32,
    ) {
        let d1 = (self
            .iceberg_surface_noise
            .get_value(x as f64, 0.0, z as f64)
            * 8.25)
            .abs()
            .min(
                self.iceberg_pillar_noise
                    .get_value(x as f64 * 1.28, 0.0, z as f64 * 1.28)
                    * 15.0,
            );
        if d1 <= 1.8 {
            return;
        }
        let d5 = (self
            .iceberg_pillar_roof_noise
            .get_value(x as f64 * 1.17, 0.0, z as f64 * 1.17)
            * 1.5)
            .abs();
        let mut d6 = (d1 * d1 * 1.2).min((d5 * 40.0).ceil() + 14.0);
        let melt = super::biome::biome(biome_id)
            .map(|b| b.should_melt_frozen_ocean_iceberg_slightly(x, 63, z))
            .unwrap_or(false);
        if melt {
            d6 -= 2.0;
        }
        let (d6, d2) = if d6 > 2.0 {
            (d6 + self.sea_level as f64, self.sea_level as f64 - d6 - 7.0)
        } else {
            (0.0, 0.0)
        };
        let d7 = d6;

        let min_y = heightmaps.min_y();
        let lx = (x - chunk.chunk_x * CHUNK_SIZE_X as i32) as usize;
        let lz = (z - chunk.chunk_z * CHUNK_SIZE_Z as i32) as usize;
        let mut random = self.noise_random.at(x, 0, z);
        let i = 2 + random.next_int_bounded(4);
        let j = self.sea_level + 18 + random.next_int_bounded(10);
        let mut k = 0;
        let mut l = surface_y.max((d6 as i32) + 1);
        while l >= min_surface_level {
            let state = chunk.get_state(lx, (l - min_y) as usize, lz);
            let is_air = is_air_state(state);
            let is_water = block_of_state(state) == BLOCK_WATER;
            let mut place = false;
            if is_air && l < d7 as i32 && random.next_double() > 0.01 {
                place = true;
            } else if is_water
                && l > d2 as i32
                && l < self.sea_level
                && d2 != 0.0
                && random.next_double() > 0.15
            {
                place = true;
            }
            if place {
                let state = if k <= i && l > j {
                    k += 1;
                    self.snow_block_state
                } else {
                    self.packed_ice_state
                };
                chunk.set_state(lx, (l - min_y) as usize, lz, state);
                heightmaps.update(chunk, lx, l, lz);
            }
            l -= 1;
        }
    }
}

/// État par défaut d'un matériau de surface (`snow_block`, …), avec repli.
fn surface_state(name: &str) -> u16 {
    let block = crate::minecraft_data::id_by_name(name)
        .or_else(|| surface_block_fallback(name))
        .unwrap_or(BLOCK_STONE);
    default_state(block)
}

/// `SurfaceSystem.generateBands(RandomSource)` : 192 états de terracotta.
fn generate_bands<R: RandomSourceLike>(rng: &mut R) -> [u16; 192] {
    let terracotta = surface_state("terracotta");
    let orange = surface_state("orange_terracotta");
    let yellow = surface_state("yellow_terracotta");
    let brown = surface_state("brown_terracotta");
    let red = surface_state("red_terracotta");
    let white = surface_state("white_terracotta");
    let light_gray = surface_state("light_gray_terracotta");

    let mut bands = [terracotta; 192];
    let mut k: i32 = 0;
    loop {
        if k >= 192 {
            break;
        }
        k += rng.next_int_bounded(5) + 1;
        if k < 192 {
            bands[k as usize] = orange;
        }
        k += 1;
    }

    make_bands(rng, &mut bands, 1, yellow);
    make_bands(rng, &mut bands, 2, brown);
    make_bands(rng, &mut bands, 1, red);

    let l = 9 + rng.next_int_bounded(7); // nextIntBetweenInclusive(9, 15)
    let mut i = 0;
    let mut j = 0;
    while i < l && j < 192 {
        bands[j as usize] = white;
        if j - 1 > 0 && rng.next_boolean() {
            bands[(j - 1) as usize] = light_gray;
        }
        if j + 1 < 192 && rng.next_boolean() {
            bands[(j + 1) as usize] = light_gray;
        }
        i += 1;
        j += rng.next_int_bounded(16) + 4;
    }

    bands
}

/// `SurfaceSystem.makeBands(RandomSource, BlockState[], int, BlockState)`.
fn make_bands<R: RandomSourceLike>(rng: &mut R, bands: &mut [u16; 192], count: i32, block: u16) {
    let i = 6 + rng.next_int_bounded(10); // nextIntBetweenInclusive(6, 15)
    for _ in 0..i {
        let k = count + rng.next_int_bounded(3);
        let l = rng.next_int_bounded(192);
        let mut i1 = 0;
        while (l + i1) < 192 && i1 < k {
            bands[(l + i1) as usize] = block;
            i1 += 1;
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SurfaceRules.Context
// ─────────────────────────────────────────────────────────────────────────────

/// `SurfaceRules.Context` : état de la passe par colonne + caches des conditions.
pub struct SurfaceContext<'a> {
    system: &'a SurfaceSystem,
    generator: &'a OverworldGenerator,
    preliminary: &'a PreliminarySurface,
    last_update_xz: i64,
    last_update_y: i64,
    block_x: i32,
    block_z: i32,
    surface_depth: i32,
    last_surface_depth2_update: i64,
    surface_secondary: f64,
    last_min_surface_level_update: i64,
    min_surface_level: i32,
    last_preliminary_cell: Option<(i32, i32)>,
    preliminary_cache: [i32; 4],
    block_y: i32,
    water_height: i32,
    stone_depth_above: i32,
    stone_depth_below: i32,
    biome: Option<BiomeId>,
    /// Vrai si le biome est **y-indépendant** pour cette dimension (Nether :
    /// `Preset.NETHER` a continentalness/erosion/depth/weirdness nuls et
    /// température/végétation sans composante y) : le biome est alors mémoïsé
    /// tant que la cellule quart de y ne change pas (Vanilla recalcule et
    /// obtient la même valeur).
    y_independent_biome: bool,
    /// Dernière cellule quart de y dont le biome a été échantillonné.
    biome_quart_y: i32,
    xz_stamp: Vec<i64>,
    xz_value: Vec<bool>,
    y_stamp: Vec<i64>,
    y_value: Vec<bool>,
}

impl<'a> SurfaceContext<'a> {
    fn new(
        system: &'a SurfaceSystem,
        generator: &'a OverworldGenerator,
        preliminary: &'a PreliminarySurface,
        condition_count: usize,
    ) -> Self {
        Self {
            system,
            generator,
            preliminary,
            last_update_xz: i64::MIN,
            last_update_y: i64::MIN,
            block_x: 0,
            block_z: 0,
            surface_depth: 0,
            // Java : `lastUpdateXZ - 1` avec débordement → Long.MAX_VALUE.
            last_surface_depth2_update: i64::MAX,
            surface_secondary: 0.0,
            last_min_surface_level_update: i64::MAX,
            min_surface_level: 0,
            last_preliminary_cell: None,
            preliminary_cache: [0; 4],
            block_y: 0,
            water_height: i32::MIN,
            stone_depth_above: 0,
            stone_depth_below: 0,
            biome: None,
            y_independent_biome: generator.dimension == super::dimension::Dimension::Nether,
            biome_quart_y: i32::MIN,
            xz_stamp: vec![i64::MIN; condition_count],
            xz_value: vec![false; condition_count],
            y_stamp: vec![i64::MIN; condition_count],
            y_value: vec![false; condition_count],
        }
    }

    /// `Context.updateXZ`.
    fn update_xz(&mut self, x: i32, z: i32) {
        self.last_update_xz += 1;
        self.last_update_y += 1;
        self.block_x = x;
        self.block_z = z;
        self.surface_depth = self.system.get_surface_depth(x, z);
        // Nouvelle colonne : le biome doit être ré-échantillonné.
        self.biome = None;
    }

    /// `Context.updateY`.
    fn update_y(
        &mut self,
        stone_depth_above: i32,
        stone_depth_below: i32,
        water_height: i32,
        _x: i32,
        y: i32,
        _z: i32,
    ) {
        self.last_update_y += 1;
        if !self.y_independent_biome || self.biome_quart_y != (y >> 2) {
            self.biome = None;
            self.biome_quart_y = y >> 2;
        }
        self.block_y = y;
        self.water_height = water_height;
        self.stone_depth_below = stone_depth_below;
        self.stone_depth_above = stone_depth_above;
    }

    /// `Context.biome` (`Suppliers.memoize` par `updateY`).
    fn biome(&mut self) -> BiomeId {
        if let Some(biome) = self.biome {
            return biome;
        }
        let biome = self
            .generator
            .biome_at_fiddled(self.block_x, self.block_y, self.block_z);
        self.biome = Some(biome);
        biome
    }

    /// `Context.getSurfaceSecondary` (cache par colonne).
    fn get_surface_secondary(&mut self) -> f64 {
        if self.last_surface_depth2_update != self.last_update_xz {
            self.last_surface_depth2_update = self.last_update_xz;
            self.surface_secondary = self
                .system
                .get_surface_secondary(self.block_x, self.block_z);
        }
        self.surface_secondary
    }

    /// `Context.getMinSurfaceLevel` (cache par colonne et par cellule 16×16).
    fn get_min_surface_level(&mut self) -> i32 {
        if self.last_min_surface_level_update != self.last_update_xz {
            self.last_min_surface_level_update = self.last_update_xz;
            let i = self.block_x >> 4;
            let j = self.block_z >> 4;
            if self.last_preliminary_cell != Some((i, j)) {
                self.last_preliminary_cell = Some((i, j));
                self.preliminary_cache = [
                    self.preliminary.level(i << 4, j << 4),
                    self.preliminary.level((i + 1) << 4, j << 4),
                    self.preliminary.level(i << 4, (j + 1) << 4),
                    self.preliminary.level((i + 1) << 4, (j + 1) << 4),
                ];
            }
            let t1 = (self.block_x & 15) as f64 / 16.0;
            let t2 = (self.block_z & 15) as f64 / 16.0;
            let l = lerp2(
                t1,
                t2,
                self.preliminary_cache[0] as f64,
                self.preliminary_cache[1] as f64,
                self.preliminary_cache[2] as f64,
                self.preliminary_cache[3] as f64,
            )
            .floor() as i32;
            // Java déborde silencieusement (`i32::MAX + surfaceDepth - 8`) ;
            // un `NoiseSettings` au `initial_density_without_jaggedness`
            // constant (Nether) renvoie `MAX_VALUE` sans jamais lire la valeur.
            self.min_surface_level = l.wrapping_add(self.surface_depth).wrapping_sub(8);
        }
        self.min_surface_level
    }

    /// `Context.SteepMaterialCondition.compute` (heightmaps voisins).
    fn steep(&mut self, heightmaps: &Heightmaps) -> bool {
        let i = (self.block_x & 15) as usize;
        let j = (self.block_z & 15) as usize;
        let k = j.saturating_sub(1);
        let l = (j + 1).min(15);
        let i1 = heightmaps.get(HeightmapKind::WorldSurfaceWg, i, k);
        let j1 = heightmaps.get(HeightmapKind::WorldSurfaceWg, i, l);
        if j1 >= i1 + 4 {
            return true;
        }
        let k1 = i.saturating_sub(1);
        let l1 = (i + 1).min(15);
        let i2 = heightmaps.get(HeightmapKind::WorldSurfaceWg, k1, j);
        let j2 = heightmaps.get(HeightmapKind::WorldSurfaceWg, l1, j);
        i2 >= j2 + 4
    }

    /// `LazyXZCondition.test` (cache invalidé par `updateXZ`).
    fn xz_cached(&mut self, id: usize, compute: impl FnOnce(&mut Self) -> bool) -> bool {
        if self.xz_stamp[id] == self.last_update_xz {
            return self.xz_value[id];
        }
        let value = compute(self);
        self.xz_stamp[id] = self.last_update_xz;
        self.xz_value[id] = value;
        value
    }

    /// `LazyYCondition.test` (cache invalidé par `updateY`).
    fn y_cached(&mut self, id: usize, compute: impl FnOnce(&mut Self) -> bool) -> bool {
        if self.y_stamp[id] == self.last_update_y {
            return self.y_value[id];
        }
        let value = compute(self);
        self.y_stamp[id] = self.last_update_y;
        self.y_value[id] = value;
        value
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SurfaceSystem.buildSurface
// ─────────────────────────────────────────────────────────────────────────────

/// Vrai si l'état est un fluide (eau/lave) — `blockstate.getFluidState().isEmpty()`.
fn is_fluid_state(state: u16) -> bool {
    is_fluid_block(block_of_state(state))
}

/// `SurfaceSystem.isStone` : non-air et non-fluide.
fn is_stone_state(state: u16) -> bool {
    !is_air_state(state) && !is_fluid_state(state)
}

/// Variante sur l'ID de **bloc** (table `palette_blocks`) de `is_air_state` :
/// air et ses variantes `cave_air`/`void_air` (IDs résolus une fois).
#[inline]
fn is_air_block_gen_ids() -> &'static [u16; 3] {
    static AIR_BLOCKS: std::sync::OnceLock<[u16; 3]> = std::sync::OnceLock::new();
    AIR_BLOCKS.get_or_init(|| {
        let look = |name: &str| crate::minecraft_data::id_by_name(name).unwrap_or(u16::MAX);
        [look("air"), look("cave_air"), look("void_air")]
    })
}

#[cfg(test)]
fn is_air_block_gen(block: u16) -> bool {
    if block == BLOCK_AIR || block == 0 {
        return true;
    }
    let ids = is_air_block_gen_ids();
    block == ids[0] || block == ids[1] || block == ids[2]
}

/// `SurfaceSystem.buildSurface(randomState, biomeManager, registry, legacy,
/// context, chunk, noiseChunk, rule)` — boucle 16×16 des colonnes, puis
/// application de l'arbre sur les blocs `defaultBlock`.
pub fn build_surface(
    generator: &OverworldGenerator,
    rule: &SurfaceRule,
    chunk: &mut Chunk,
    nc: &NoiseChunk,
    heightmaps: &mut Heightmaps,
) {
    let system = &generator.surface;
    let min_y = generator.settings.min_y;
    let min_x = chunk.chunk_x * CHUNK_SIZE_X as i32;
    let min_z = chunk.chunk_z * CHUNK_SIZE_Z as i32;
    // `noiseChunk.preliminarySurfaceLevel` : instance unique du `NoiseChunk`
    // partagée avec l'aquifère (comme Vanilla), déjà remplie pendant NOISE.
    let preliminary: &PreliminarySurface = nc.preliminary.as_ref();
    let mut ctx = SurfaceContext::new(system, generator, preliminary, generator.condition_count);
    // IDs d'air résolus une fois par chunk (évite un `OnceLock` par voxel).
    let air_ids = *is_air_block_gen_ids();
    let is_air_block = |block: u16| {
        block == BLOCK_AIR || block == air_ids[0] || block == air_ids[1] || block == air_ids[2]
    };

    for k in 0..CHUNK_SIZE_X {
        for l in 0..CHUNK_SIZE_Z {
            let x = min_x + k as i32;
            let z = min_z + l as i32;
            let k1 = heightmaps.get(HeightmapKind::WorldSurfaceWg, k, l) + 1;
            // `biomeManager.getBiome(x, legacy ? 0 : k1, z)`.
            let biome_y = if generator.gen_settings.use_legacy_random_source {
                0
            } else {
                k1
            };
            let biome = generator.biome_at_fiddled(x, biome_y, z);
            if biome == system.eroded_badlands {
                system.eroded_badlands_extension(chunk, heightmaps, x, z, k1);
            }
            // Java relit la heightmap après l'extension badlands.
            let l1 = heightmaps.get(HeightmapKind::WorldSurfaceWg, k, l) + 1;

            ctx.update_xz(x, z);
            let mut stone_depth_above = 0;
            let mut water_height = i32::MIN;
            let mut k2 = i32::MAX;
            let mut y = l1;
            while y >= min_y {
                let ly = (y - min_y) as usize;
                // Lecture groupée état + bloc : les tests air/fluide/pierre se
                // font sur l'ID de bloc (table dense), sans `block_of_state` ni
                // comparaison de noms de blocs par voxel.
                let (state, block) = chunk.state_and_block_in_bounds(k, ly, l);
                if is_air_block(block) {
                    stone_depth_above = 0;
                    water_height = i32::MIN;
                } else if is_fluid_block(block) {
                    if water_height == i32::MIN {
                        water_height = y + 1;
                    }
                } else {
                    if k2 >= y {
                        k2 = WAY_BELOW_MIN_Y;
                        let mut j3 = y - 1;
                        loop {
                            let below = if j3 >= min_y {
                                chunk.block_in_bounds(k, (j3 - min_y) as usize, l)
                            } else {
                                BLOCK_AIR
                            };
                            if is_air_block(below) || is_fluid_block(below) || j3 <= min_y - 1 {
                                k2 = j3 + 1;
                                break;
                            }
                            j3 -= 1;
                        }
                    }
                    stone_depth_above += 1;
                    let stone_depth_below = y - k2 + 1;
                    ctx.update_y(stone_depth_above, stone_depth_below, water_height, x, y, z);
                    if state == system.default_block_state {
                        if let Some(new_state) = rule.try_apply(&mut ctx, heightmaps) {
                            chunk.set_state(k, ly, l, new_state);
                            heightmaps.update(chunk, k, y, l);
                        }
                    }
                }
                y -= 1;
            }

            if system.is_frozen_ocean(biome) {
                let min_surface_level = ctx.get_min_surface_level();
                system.frozen_ocean_extension(
                    chunk,
                    heightmaps,
                    biome,
                    x,
                    z,
                    k1,
                    min_surface_level,
                );
            }
        }
    }
}

/// `SurfaceSystem.topMaterial(ruleSource, carvingContext, biome, chunk,
/// noiseChunk, pos, water)` — utilisé par `WorldCarver.carveBlock` quand un
/// bloc de terre se trouve sous un bloc creusé qui portait de l'herbe.
///
/// Comme Java, un `SurfaceRules.Context` neuf est créé, mis à jour pour
/// `(x, z)` puis `(y)` avec `stoneDepthAbove/Below = 1` et
/// `waterHeight = water ? y + 1 : Integer.MIN_VALUE`, et la règle est évaluée
/// ponctuellement (les caches par colonne/niveau sont propres à cet appel).
#[allow(clippy::too_many_arguments)]
pub fn top_material(
    generator: &OverworldGenerator,
    rule: &SurfaceRule,
    heightmaps: &Heightmaps,
    nc: &NoiseChunk,
    x: i32,
    y: i32,
    z: i32,
    water: bool,
) -> Option<u16> {
    let preliminary: &PreliminarySurface = nc.preliminary.as_ref();
    let mut ctx = SurfaceContext::new(
        &generator.surface,
        generator,
        preliminary,
        generator.condition_count,
    );
    ctx.update_xz(x, z);
    ctx.update_y(1, 1, if water { y + 1 } else { i32::MIN }, x, y, z);
    rule.try_apply(&mut ctx, heightmaps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::router::DEFAULT_DATA_ROOT;
    use std::path::Path;

    fn test_system(seed: i64) -> SurfaceSystem {
        let random = PositionalFactory::from_seed(seed, false);
        let mut factory =
            NoiseFactory::new(Path::new(DEFAULT_DATA_ROOT).to_path_buf(), seed, false);
        SurfaceSystem::load(
            random,
            BLOCK_STONE,
            default_state(BLOCK_STONE),
            63,
            &mut factory,
        )
        .expect("SurfaceSystem")
    }

    /// **Cross-validation Java** (`/tmp/opencode/refgen3/SurfaceRef.java`) :
    /// `SurfaceSystem.generateBands` (graine 42) — les 192 bandes d'argile
    /// (IDs de blocs Prismarine, indépendants des données chargées ou non).
    #[test]
    fn clay_bands_match_java_reference() {
        let expected: [u16; 192] = [
            425, 494, 494, 426, 437, 425, 433, 426, 494, 494, 437, 433, 425, 433, 494, 494, 494,
            426, 494, 437, 437, 439, 426, 494, 494, 494, 426, 494, 494, 494, 426, 425, 433, 494,
            426, 494, 494, 426, 494, 439, 426, 494, 426, 494, 494, 494, 426, 439, 439, 433, 425,
            426, 494, 494, 494, 426, 494, 426, 494, 494, 494, 426, 494, 494, 494, 494, 494, 426,
            425, 494, 494, 494, 426, 494, 494, 426, 494, 426, 494, 494, 426, 494, 494, 429, 494,
            425, 433, 429, 494, 494, 494, 426, 494, 425, 439, 439, 494, 429, 494, 433, 425, 494,
            494, 494, 494, 494, 426, 494, 494, 494, 426, 494, 433, 425, 494, 494, 426, 494, 494,
            494, 426, 494, 426, 494, 433, 425, 437, 494, 426, 494, 494, 426, 429, 425, 433, 426,
            494, 425, 437, 437, 437, 437, 437, 437, 437, 437, 426, 494, 494, 426, 439, 426, 494,
            494, 433, 425, 433, 437, 439, 439, 437, 494, 494, 494, 426, 494, 494, 494, 429, 429,
            429, 494, 494, 494, 437, 437, 437, 494, 426, 494, 426, 494, 439, 439, 494, 426, 494,
            494, 426, 494, 426, 494,
        ];
        let random = PositionalFactory::from_seed(42, false);
        let mut rng = random.from_hash_of("minecraft:clay_bands");
        let bands = generate_bands(&mut rng);
        for (i, (actual, expected)) in bands.iter().zip(expected.iter()).enumerate() {
            assert_eq!(
                block_of_state(*actual),
                *expected,
                "bande {i} (état {actual})"
            );
        }
        // Hash FNV-1a 64 du dump Java (contrôle global).
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for band in bands {
            hash ^= block_of_state(band) as u64;
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
        assert_eq!(hash, -1450299841286348093i64 as u64);
    }

    /// **Cross-validation Java** : `SurfaceSystem.getSurfaceDepth` (bruit
    /// `minecraft:surface` + `noiseRandom.at(x,0,z).nextDouble()`) et
    /// `getSurfaceSecondary` (bits IEEE-754).
    #[test]
    fn surface_depth_matches_java_reference() {
        let system = test_system(42);
        let cases: [(i32, i32, i32, u64); 5] = [
            (0, 0, 5, 4603619483516594670),
            (1, 0, 5, 4603523204771003729),
            (15, 15, 4, 4593336532193797148),
            (-123, 456, 4, 4599592681502866561),
            (1000, -2000, 2, -4624453430429128592i64 as u64),
        ];
        for (x, z, depth, secondary_bits) in cases {
            assert_eq!(
                system.get_surface_depth(x, z),
                depth,
                "profondeur ({x},{z})"
            );
            assert_eq!(
                system.get_surface_secondary(x, z).to_bits(),
                secondary_bits,
                "secondaire ({x},{z})"
            );
        }
    }

    /// **Cross-validation Java** : `SurfaceSystem.getBand` (bruit
    /// `minecraft:clay_bands_offset` + `Math.round`).
    #[test]
    fn clay_band_lookup_matches_java_reference() {
        let system = test_system(42);
        let cases: [(i32, i32, i32, u16); 4] = [
            (0, 64, 0, 494),
            (0, -64, 0, 494),
            (7, 100, -3, 433),
            (100, 5, 100, 433),
        ];
        for (x, y, z, expected) in cases {
            assert_eq!(
                block_of_state(system.get_band(x, y, z)),
                expected,
                "bande ({x},{y},{z})"
            );
        }
    }
}
