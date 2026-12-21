//! Port fidèle du registre `DensityFunctions` de Vanilla 1.20.1.
//!
//! Source de référence : `world/level/levelgen/DensityFunctions.java`,
//! `world/level/levelgen/DensityFunction.java`, `world/level/levelgen/NoiseRouterData.java`
//! (rarity mappers) et `world/level/levelgen/NoiseChunk.java` (sémantique des caches).
//!
//! Chaque fonction de densité est un nœud `Rc<DensityFunction>` partagé (comme les
//! instances du registre Java). Les marqueurs de cache (`flat_cache`, `cache_2d`,
//! `cache_once`, `cache_all_in_cell`) mémoïsent en interne ; `interpolated` est
//! transparent en évaluation ponctuelle (comme `NoiseInterpolator.compute` hors
//! boucle d'interpolation). L'interpolation par cellule de `NoiseChunk` relève de
//! la phase de génération de chunk (P2b).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;

use super::noise::{BlendedNoise, EndIslandNoise, NormalNoise};
use super::noise_chunk::{
    Cache2DState, CacheOnceState, CellCacheState, FlatCacheState, InterpolatorState,
};
use super::spline::apply_multipoint;

/// Contexte d'évaluation (`DensityFunction.FunctionContext`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Nœud de fonction de densité partagé.
pub type DfRef = Rc<DensityFunction>;

/// Opérateurs de `DensityFunctions.Mapped.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MappedOp {
    Abs,
    Square,
    Cube,
    HalfNegative,
    QuarterNegative,
    Squeeze,
}

impl MappedOp {
    fn apply(self, v: f64) -> f64 {
        match self {
            MappedOp::Abs => v.abs(),
            MappedOp::Square => v * v,
            MappedOp::Cube => v * v * v,
            MappedOp::HalfNegative => {
                if v > 0.0 {
                    v
                } else {
                    v * 0.5
                }
            }
            MappedOp::QuarterNegative => {
                if v > 0.0 {
                    v
                } else {
                    v * 0.25
                }
            }
            MappedOp::Squeeze => {
                // Mth.clamp(v, -1, 1) puis v/2 - v^3/24
                let v = if v < -1.0 { -1.0 } else { java_min(v, 1.0) };
                v / 2.0 - v * v * v / 24.0
            }
        }
    }
}

/// `DensityFunctions.MulOrAdd.Type` (repli de `add`/`mul` avec constante).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MulOrAddOp {
    Add,
    Mul,
}

/// `DensityFunctions.WeirdScaledSampler.RarityValueMapper`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RarityMapper {
    /// `type_1` → `getSpaghettiRarity3D`.
    Type1,
    /// `type_2` → `getSphaghettiRarity2D`.
    Type2,
}

impl RarityMapper {
    fn apply(self, v: f64) -> f64 {
        match self {
            // NoiseRouterData.QuantizedSpaghettiRarity.getSpaghettiRarity3D
            RarityMapper::Type1 => {
                if v < -0.5 {
                    0.75
                } else if v < 0.0 {
                    1.0
                } else if v < 0.5 {
                    1.5
                } else {
                    2.0
                }
            }
            // NoiseRouterData.QuantizedSpaghettiRarity.getSphaghettiRarity2D
            RarityMapper::Type2 => {
                if v < -0.75 {
                    0.5
                } else if v < -0.5 {
                    0.75
                } else if v < 0.5 {
                    1.0
                } else if v < 0.75 {
                    2.0
                } else {
                    3.0
                }
            }
        }
    }
}

/// `Math.min` Java : NaN se propage (contrairement à `f64::min`).
fn java_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

/// `Math.max` Java : NaN se propage.
fn java_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}

/// `Mth.clampedMap`.
fn clamped_map(v: f64, from: f64, to: f64, from_value: f64, to_value: f64) -> f64 {
    let t = (v - from) / (to - from);
    if t < 0.0 {
        from_value
    } else if t > 1.0 {
        to_value
    } else {
        from_value + t * (to_value - from_value)
    }
}

/// `Mth.clamp(double, double, double)`.
fn mth_clamp(v: f64, min: f64, max: f64) -> f64 {
    if v < min {
        min
    } else {
        java_min(v, max)
    }
}

/// Cache interne d'un marqueur.
#[derive(Clone, Copy, Debug)]
enum Cached {
    Column { key: (i32, i32), value: f64 },
    Point { key: Point, value: f64 },
    Cell { key: (i32, i32, i32), value: f64 },
}

/// Valeur de spline : soit constante, soit multipoint avec sa propre coordonnée.
#[derive(Clone, Debug)]
pub enum SplineValue {
    Constant(f32),
    Multipoint {
        coordinate: DfRef,
        locations: Vec<f32>,
        values: Vec<SplineValue>,
        derivatives: Vec<f32>,
    },
}

impl SplineValue {
    fn apply(&self, ctx: Point, in_chunk: bool) -> f32 {
        match self {
            SplineValue::Constant(v) => *v,
            SplineValue::Multipoint {
                coordinate,
                locations,
                values,
                derivatives,
            } => {
                let f = coordinate.compute_ctx(ctx, in_chunk) as f32;
                apply_multipoint(f, locations, derivatives, |i| {
                    values[i].apply(ctx, in_chunk)
                })
            }
        }
    }
}

/// Le type de chaque nœud (`DensityFunctions`).
#[derive(Clone, Debug)]
pub enum Kind {
    Constant(f64),
    /// `DensityFunctions.HolderHolder` (référence à une fonction nommée).
    Holder(DfRef),
    YClampedGradient {
        from_y: i32,
        to_y: i32,
        from_value: f64,
        to_value: f64,
    },
    Noise {
        noise: Rc<NormalNoise>,
        xz_scale: f64,
        y_scale: f64,
    },
    ShiftedNoise {
        shift_x: DfRef,
        shift_y: DfRef,
        shift_z: DfRef,
        xz_scale: f64,
        y_scale: f64,
        noise: Rc<NormalNoise>,
    },
    Shift {
        noise: Rc<NormalNoise>,
    },
    ShiftA {
        noise: Rc<NormalNoise>,
    },
    ShiftB {
        noise: Rc<NormalNoise>,
    },
    Mapped {
        op: MappedOp,
        input: DfRef,
    },
    Add(DfRef, DfRef),
    Mul(DfRef, DfRef),
    Min(DfRef, DfRef),
    Max(DfRef, DfRef),
    MulOrAdd {
        op: MulOrAddOp,
        input: DfRef,
        argument: f64,
    },
    Clamp {
        input: DfRef,
        min: f64,
        max: f64,
    },
    RangeChoice {
        input: DfRef,
        min_inclusive: f64,
        max_exclusive: f64,
        when_in_range: DfRef,
        when_out_of_range: DfRef,
    },
    Spline {
        spline: SplineValue,
    },
    FlatCache(DfRef),
    Cache2D(DfRef),
    CacheOnce(DfRef),
    CacheAllInCell(DfRef),
    Interpolated(DfRef),
    BlendDensity(DfRef),
    BlendAlpha,
    BlendOffset,
    /// Marqueur `beardifier` remplacé par la fonction réelle du chunk
    /// (`NoiseChunk.wrap`) : contribution des structures au `final_density`.
    Beardifier(Rc<super::structure::beardifier::Beardifier>),
    WeirdScaledSampler {
        input: DfRef,
        noise: Rc<NormalNoise>,
        mapper: RarityMapper,
    },
    OldBlendedNoise(Rc<BlendedNoise>),
    EndIslands(Rc<EndIslandNoise>),
    // ── Nœuds locaux au chunk (P2b) ─────────────────────────────────────────
    // `NoiseChunk.wrap` remplace les marqueurs (`interpolated`, `flat_cache`,
    // `cache_2d`, `cache_once`, `cache_all_in_cell`) par une version *par chunk*
    // dont les caches sont locaux au chunk en cours (état partagé via `Rc`).
    // L'évaluation hors boucle de chunk (`compute_ctx(p, false)`) délègue au
    // nœud interne, comme les classes `NoiseChunk.Cache2D`… Java.
    ChunkInterpolator(Rc<InterpolatorState>),
    ChunkFlatCache(Rc<FlatCacheState>),
    ChunkCache2D(Rc<Cache2DState>),
    ChunkCacheOnce(Rc<CacheOnceState>),
    ChunkCellCache(Rc<CellCacheState>),
}

/// Nœud évaluable avec son emplacement de cache.
#[derive(Debug)]
pub struct DensityFunction {
    kind: Kind,
    cache: RefCell<Option<Cached>>,
}

impl DensityFunction {
    /// Construit un nœud (`DensityFunctions` du registre Java).
    pub fn new(kind: Kind) -> DfRef {
        Rc::new(Self {
            kind,
            cache: RefCell::new(None),
        })
    }

    /// Accès au type du nœud (nécessaire à `map_all`/`NoiseChunk.wrap`).
    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    pub fn constant(value: f64) -> DfRef {
        Self::new(Kind::Constant(value))
    }

    /// `DensityFunction.compute(FunctionContext)` — évaluation ponctuelle hors
    /// boucle de chunk (les marqueurs `Chunk*` délèguent à leur nœud interne).
    pub fn compute(&self, p: Point) -> f64 {
        self.compute_ctx(p, false)
    }

    /// `DensityFunction.compute` avec l'identité du contexte : `in_chunk = true`
    /// signifie que `p` est le `NoiseChunk` courant (`p_209347_ == NoiseChunk.this`
    /// en Java). Les marqueurs `Chunk*` utilisent alors leur état par chunk.
    pub fn compute_ctx(&self, p: Point, in_chunk: bool) -> f64 {
        match &self.kind {
            Kind::Constant(v) => *v,
            Kind::Holder(inner) => inner.compute_ctx(p, in_chunk),
            Kind::YClampedGradient {
                from_y,
                to_y,
                from_value,
                to_value,
            } => clamped_map(
                p.y as f64,
                *from_y as f64,
                *to_y as f64,
                *from_value,
                *to_value,
            ),
            Kind::Noise {
                noise,
                xz_scale,
                y_scale,
            } => noise.get_value(
                p.x as f64 * xz_scale,
                p.y as f64 * y_scale,
                p.z as f64 * xz_scale,
            ),
            Kind::ShiftedNoise {
                shift_x,
                shift_y,
                shift_z,
                xz_scale,
                y_scale,
                noise,
            } => {
                let d0 = p.x as f64 * xz_scale + shift_x.compute_ctx(p, in_chunk);
                let d1 = p.y as f64 * y_scale + shift_y.compute_ctx(p, in_chunk);
                let d2 = p.z as f64 * xz_scale + shift_z.compute_ctx(p, in_chunk);
                noise.get_value(d0, d1, d2)
            }
            Kind::Shift { noise } => {
                noise.get_value(p.x as f64 * 0.25, p.y as f64 * 0.25, p.z as f64 * 0.25) * 4.0
            }
            Kind::ShiftA { noise } => {
                noise.get_value(p.x as f64 * 0.25, 0.0, p.z as f64 * 0.25) * 4.0
            }
            Kind::ShiftB { noise } => {
                noise.get_value(p.z as f64 * 0.25, p.x as f64 * 0.25, 0.0) * 4.0
            }
            Kind::Mapped { op, input } => op.apply(input.compute_ctx(p, in_chunk)),
            Kind::Add(a, b) => a.compute_ctx(p, in_chunk) + b.compute_ctx(p, in_chunk),
            Kind::Mul(a, b) => {
                let d0 = a.compute_ctx(p, in_chunk);
                if d0 == 0.0 {
                    0.0
                } else {
                    d0 * b.compute_ctx(p, in_chunk)
                }
            }
            Kind::Min(a, b) => {
                let d0 = a.compute_ctx(p, in_chunk);
                java_min(d0, b.compute_ctx(p, in_chunk))
            }
            Kind::Max(a, b) => {
                let d0 = a.compute_ctx(p, in_chunk);
                java_max(d0, b.compute_ctx(p, in_chunk))
            }
            Kind::MulOrAdd {
                op,
                input,
                argument,
            } => {
                let v = input.compute_ctx(p, in_chunk);
                match op {
                    MulOrAddOp::Mul => v * argument,
                    MulOrAddOp::Add => v + argument,
                }
            }
            Kind::Clamp { input, min, max } => {
                mth_clamp(input.compute_ctx(p, in_chunk), *min, *max)
            }
            Kind::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let d0 = input.compute_ctx(p, in_chunk);
                if d0 >= *min_inclusive && d0 < *max_exclusive {
                    when_in_range.compute_ctx(p, in_chunk)
                } else {
                    when_out_of_range.compute_ctx(p, in_chunk)
                }
            }
            Kind::Spline { spline } => spline.apply(p, in_chunk) as f64,
            Kind::FlatCache(inner) => {
                let key = (p.x, p.z);
                if let Some(Cached::Column { key: k, value }) = *self.cache.borrow() {
                    if k == key {
                        return value;
                    }
                }
                let value = inner.compute_ctx(p, in_chunk);
                *self.cache.borrow_mut() = Some(Cached::Column { key, value });
                value
            }
            Kind::Cache2D(inner) => {
                let key = (p.x, p.z);
                if let Some(Cached::Column { key: k, value }) = *self.cache.borrow() {
                    if k == key {
                        return value;
                    }
                }
                let value = inner.compute_ctx(p, in_chunk);
                *self.cache.borrow_mut() = Some(Cached::Column { key, value });
                value
            }
            Kind::CacheOnce(inner) => {
                if let Some(Cached::Point { key: k, value }) = *self.cache.borrow() {
                    if k == p {
                        return value;
                    }
                }
                let value = inner.compute_ctx(p, in_chunk);
                *self.cache.borrow_mut() = Some(Cached::Point { key: p, value });
                value
            }
            Kind::CacheAllInCell(inner) => {
                // Taille de cellule de l'overworld : NoiseSettings(-64, 384, 1, 2)
                // → cellWidth = 4, cellHeight = 8 (QuartPos.toBlock = ×4).
                let key = (p.x.div_euclid(4), p.y.div_euclid(8), p.z.div_euclid(4));
                if let Some(Cached::Cell { key: k, value }) = *self.cache.borrow() {
                    if k == key {
                        return value;
                    }
                }
                let value = inner.compute_ctx(p, in_chunk);
                *self.cache.borrow_mut() = Some(Cached::Cell { key, value });
                value
            }
            // Hors boucle d'interpolation de NoiseChunk, l'interpolateur délègue directement.
            Kind::Interpolated(inner) => inner.compute_ctx(p, in_chunk),
            // Blender.empty() : blendDensity est l'identité.
            Kind::BlendDensity(inner) => inner.compute_ctx(p, in_chunk),
            Kind::BlendAlpha => 1.0,
            Kind::BlendOffset => 0.0,
            Kind::Beardifier(beard) => beard.compute(p.x, p.y, p.z),
            Kind::WeirdScaledSampler {
                input,
                noise,
                mapper,
            } => {
                let d0 = mapper.apply(input.compute_ctx(p, in_chunk));
                d0 * noise
                    .get_value(p.x as f64 / d0, p.y as f64 / d0, p.z as f64 / d0)
                    .abs()
            }
            Kind::OldBlendedNoise(noise) => noise.compute(p.x, p.y, p.z),
            Kind::EndIslands(noise) => {
                // `EndIslandDensityFunction` est une fonction **pure de (x, z)**
                // (625 évaluations de bruit simplex par appel) : mémoïsation par
                // colonne, comme le `cache_2d` que Vanilla pose autour d'elle
                // (`erosion` et `initial_density_without_jaggedness` de
                // `end.json`). Valeurs **identiques** (aucun changement de
                // résultat), indispensable pour tenir < 10 ms/chunk sur les
                // îles extérieures (`interpolated` l'évalue à chaque coin de
                // cellule).
                let key = (p.x, p.z);
                if let Some(Cached::Column { key: k, value }) = *self.cache.borrow() {
                    if k == key {
                        return value;
                    }
                }
                let value = noise.compute(p.x, p.z);
                *self.cache.borrow_mut() = Some(Cached::Column { key, value });
                value
            }
            Kind::ChunkInterpolator(st) => st.compute(p, in_chunk),
            Kind::ChunkFlatCache(st) => st.compute(p, in_chunk),
            Kind::ChunkCache2D(st) => st.compute(p, in_chunk),
            Kind::ChunkCacheOnce(st) => st.compute(p, in_chunk),
            Kind::ChunkCellCache(st) => st.compute(p, in_chunk),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// `map_all` — reconstruction du graphe (NoiseChunk.wrap)
// ─────────────────────────────────────────────────────────────────────────────

/// `DensityFunction.Visitor` (sous-ensemble utile à `NoiseChunk.wrap`).
pub trait DfVisitor {
    /// Visite un nœud (déjà reconstruit : ses enfants ont été mappés).
    fn apply(&mut self, node: DfRef) -> DfRef;

    /// Mémoïsation optionnelle par **nœud d'origine** (identité) : évite de
    /// reconstruire/dupliquer un sous-graphe partagé (`Holder` multiples vers
    /// la même fonction nommée). Le visiteur par défaut ne mémoïse pas.
    fn lookup(&self, _node: &DfRef) -> Option<DfRef> {
        None
    }

    /// Enregistre le résultat du mapping d'un nœud d'origine.
    fn store(&mut self, _node: &DfRef, _mapped: DfRef) {}
}

/// `DensityFunction.mapAll(visitor)` : mappe récursivement tous les enfants,
/// puis passe le nœud reconstruit au visiteur. Un nœud feuille est passé
/// tel quel. C'est ce que fait `NoiseChunk.wrap` pour remplacer les marqueurs
/// par leurs implémentations par chunk.
pub fn map_all(df: &DfRef, visitor: &mut dyn DfVisitor) -> DfRef {
    if let Some(mapped) = visitor.lookup(df) {
        return mapped;
    }
    let out = map_all_uncached(df, visitor);
    visitor.store(df, out.clone());
    out
}

fn map_all_uncached(df: &DfRef, visitor: &mut dyn DfVisitor) -> DfRef {
    let rebuilt: Option<Kind> = match df.kind() {
        // Feuilles : rien à mapper.
        Kind::Constant(_)
        | Kind::Noise { .. }
        | Kind::Shift { .. }
        | Kind::ShiftA { .. }
        | Kind::ShiftB { .. }
        | Kind::YClampedGradient { .. }
        | Kind::BlendAlpha
        | Kind::BlendOffset
        | Kind::Beardifier(_)
        | Kind::OldBlendedNoise(_)
        | Kind::EndIslands(_)
        // Nœuds déjà locaux au chunk : ne pas les remapper.
        | Kind::ChunkInterpolator(_)
        | Kind::ChunkFlatCache(_)
        | Kind::ChunkCache2D(_)
        | Kind::ChunkCacheOnce(_)
        | Kind::ChunkCellCache(_) => None,
        Kind::Holder(inner) => Some(Kind::Holder(map_all(inner, visitor))),
        Kind::ShiftedNoise {
            shift_x,
            shift_y,
            shift_z,
            xz_scale,
            y_scale,
            noise,
        } => Some(Kind::ShiftedNoise {
            shift_x: map_all(shift_x, visitor),
            shift_y: map_all(shift_y, visitor),
            shift_z: map_all(shift_z, visitor),
            xz_scale: *xz_scale,
            y_scale: *y_scale,
            noise: noise.clone(),
        }),
        Kind::Mapped { op, input } => Some(Kind::Mapped {
            op: *op,
            input: map_all(input, visitor),
        }),
        Kind::Add(a, b) => Some(Kind::Add(map_all(a, visitor), map_all(b, visitor))),
        Kind::Mul(a, b) => Some(Kind::Mul(map_all(a, visitor), map_all(b, visitor))),
        Kind::Min(a, b) => Some(Kind::Min(map_all(a, visitor), map_all(b, visitor))),
        Kind::Max(a, b) => Some(Kind::Max(map_all(a, visitor), map_all(b, visitor))),
        Kind::MulOrAdd {
            op,
            input,
            argument,
        } => Some(Kind::MulOrAdd {
            op: *op,
            input: map_all(input, visitor),
            argument: *argument,
        }),
        Kind::Clamp { input, min, max } => Some(Kind::Clamp {
            input: map_all(input, visitor),
            min: *min,
            max: *max,
        }),
        Kind::RangeChoice {
            input,
            min_inclusive,
            max_exclusive,
            when_in_range,
            when_out_of_range,
        } => Some(Kind::RangeChoice {
            input: map_all(input, visitor),
            min_inclusive: *min_inclusive,
            max_exclusive: *max_exclusive,
            when_in_range: map_all(when_in_range, visitor),
            when_out_of_range: map_all(when_out_of_range, visitor),
        }),
        Kind::Spline { spline } => Some(Kind::Spline {
            spline: map_spline(spline, visitor),
        }),
        Kind::FlatCache(inner) => Some(Kind::FlatCache(map_all(inner, visitor))),
        Kind::Cache2D(inner) => Some(Kind::Cache2D(map_all(inner, visitor))),
        Kind::CacheOnce(inner) => Some(Kind::CacheOnce(map_all(inner, visitor))),
        Kind::CacheAllInCell(inner) => Some(Kind::CacheAllInCell(map_all(inner, visitor))),
        Kind::Interpolated(inner) => Some(Kind::Interpolated(map_all(inner, visitor))),
        Kind::BlendDensity(inner) => Some(Kind::BlendDensity(map_all(inner, visitor))),
        Kind::WeirdScaledSampler {
            input,
            noise,
            mapper,
        } => Some(Kind::WeirdScaledSampler {
            input: map_all(input, visitor),
            noise: noise.clone(),
            mapper: *mapper,
        }),
    };
    match rebuilt {
        Some(kind) => visitor.apply(DensityFunction::new(kind)),
        None => visitor.apply(df.clone()),
    }
}

fn map_spline(spline: &SplineValue, visitor: &mut dyn DfVisitor) -> SplineValue {
    match spline {
        SplineValue::Constant(v) => SplineValue::Constant(*v),
        SplineValue::Multipoint {
            coordinate,
            locations,
            values,
            derivatives,
        } => SplineValue::Multipoint {
            coordinate: map_all(coordinate, visitor),
            locations: locations.clone(),
            values: values.iter().map(|v| map_spline(v, visitor)).collect(),
            derivatives: derivatives.clone(),
        },
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Parsing JSON
// ─────────────────────────────────────────────────────────────────────────────

/// Fournit les bruits instanciés pour la graine courante (implémenté par `router.rs`).
pub trait NoiseSource {
    /// Bruit normal `minecraft:<key>` (`worldgen/noise/<key>.json`).
    fn normal_noise(&mut self, key: &str) -> Result<Rc<NormalNoise>, String>;
    /// `old_blended_noise` avec les paramètres donnés.
    fn blended_noise(
        &mut self,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> Result<Rc<BlendedNoise>, String>;
    /// `end_islands` pour la graine du monde.
    fn end_islands(&mut self) -> Rc<EndIslandNoise>;
}

/// Types de densité supportés (pour les messages d'erreur).
pub const SUPPORTED_TYPES: &[&str] = &[
    "constant",
    "y_clamped_gradient",
    "noise",
    "shifted_noise",
    "shift",
    "shift_a",
    "shift_b",
    "add",
    "mul",
    "min",
    "max",
    "abs",
    "square",
    "cube",
    "half_negative",
    "quarter_negative",
    "squeeze",
    "clamp",
    "range_choice",
    "spline",
    "flat_cache",
    "cache_2d",
    "cache_once",
    "cache_all_in_cell",
    "interpolated",
    "blend_density",
    "blend_alpha",
    "blend_offset",
    "beardifier",
    "weird_scaled_sampler",
    "old_blended_noise",
    "end_islands",
];

/// Parseur de fonctions de densité (résolution des fichiers `density_function/`).
pub struct DfParser<'a, N: NoiseSource> {
    root: PathBuf,
    noise: &'a mut N,
    resolved: HashMap<String, DfRef>,
    stack: Vec<String>,
}

impl<'a, N: NoiseSource> DfParser<'a, N> {
    /// `root` est le dossier `worldgen/` extrait du client.jar
    /// (contient `density_function/`, `noise/`, `noise_settings/`).
    pub fn new(root: &Path, noise: &'a mut N) -> Self {
        Self {
            root: root.to_path_buf(),
            noise,
            resolved: HashMap::new(),
            stack: Vec::new(),
        }
    }

    /// Résout `minecraft:<key>` depuis `density_function/<key>.json` (mis en cache).
    pub fn parse_named(&mut self, key: &str) -> Result<DfRef, String> {
        if let Some(f) = self.resolved.get(key) {
            return Ok(f.clone());
        }
        if self.stack.iter().any(|k| k == key) {
            return Err(format!(
                "cycle de références de densité détecté : {:?}",
                self.stack
            ));
        }
        let path = key.strip_prefix("minecraft:").unwrap_or(key).to_string();
        let file = self
            .root
            .join("density_function")
            .join(format!("{}.json", path));
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("lecture impossible de {} : {}", file.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", file.display(), e))?;
        self.stack.push(key.to_string());
        let node = self.parse_value(&json)?;
        self.stack.pop();
        self.resolved.insert(key.to_string(), node.clone());
        Ok(node)
    }

    /// Parse une valeur JSON de fonction de densité (nombre, référence ou objet typé).
    pub fn parse_value(&mut self, v: &Value) -> Result<DfRef, String> {
        match v {
            Value::Number(n) => {
                let d = n
                    .as_f64()
                    .ok_or_else(|| format!("nombre non f64 : {}", n))?;
                Ok(DensityFunction::constant(d))
            }
            Value::String(s) => Ok(DensityFunction::new(Kind::Holder(self.parse_named(s)?))),
            Value::Object(o) => self.parse_object(o),
            other => Err(format!("valeur de densité inattendue : {}", other)),
        }
    }

    fn parse_object(&mut self, o: &serde_json::Map<String, Value>) -> Result<DfRef, String> {
        let raw_type = get_str(o, "type")?;
        let ty = raw_type.strip_prefix("minecraft:").unwrap_or(raw_type);
        match ty {
            "constant" => {
                let value = get_f64(o, "argument")?;
                Ok(DensityFunction::constant(value))
            }
            "y_clamped_gradient" => Ok(DensityFunction::new(Kind::YClampedGradient {
                from_y: get_i32(o, "from_y")?,
                to_y: get_i32(o, "to_y")?,
                from_value: get_f64(o, "from_value")?,
                to_value: get_f64(o, "to_value")?,
            })),
            "noise" => {
                let key = get_str(o, "noise")?;
                let noise = self.noise.normal_noise(key)?;
                Ok(DensityFunction::new(Kind::Noise {
                    noise,
                    xz_scale: get_f64_opt(o, "xz_scale").unwrap_or(1.0),
                    y_scale: get_f64_opt(o, "y_scale").unwrap_or(1.0),
                }))
            }
            "shifted_noise" => {
                let key = get_str(o, "noise")?;
                let noise = self.noise.normal_noise(key)?;
                let shift_x =
                    self.parse_value(o.get("shift_x").ok_or("shifted_noise: shift_x manquant")?)?;
                let shift_y =
                    self.parse_value(o.get("shift_y").ok_or("shifted_noise: shift_y manquant")?)?;
                let shift_z =
                    self.parse_value(o.get("shift_z").ok_or("shifted_noise: shift_z manquant")?)?;
                Ok(DensityFunction::new(Kind::ShiftedNoise {
                    shift_x,
                    shift_y,
                    shift_z,
                    xz_scale: get_f64_opt(o, "xz_scale").unwrap_or(1.0),
                    y_scale: get_f64_opt(o, "y_scale").unwrap_or(1.0),
                    noise,
                }))
            }
            "shift" | "shift_a" | "shift_b" => {
                let key = get_str(o, "argument")?;
                let noise = self.noise.normal_noise(key)?;
                Ok(DensityFunction::new(match ty {
                    "shift" => Kind::Shift { noise },
                    "shift_a" => Kind::ShiftA { noise },
                    _ => Kind::ShiftB { noise },
                }))
            }
            "abs" | "square" | "cube" | "half_negative" | "quarter_negative" | "squeeze" => {
                let op = match ty {
                    "abs" => MappedOp::Abs,
                    "square" => MappedOp::Square,
                    "cube" => MappedOp::Cube,
                    "half_negative" => MappedOp::HalfNegative,
                    "quarter_negative" => MappedOp::QuarterNegative,
                    _ => MappedOp::Squeeze,
                };
                let input = self.parse_value(get(o, "argument")?)?;
                Ok(DensityFunction::new(Kind::Mapped { op, input }))
            }
            "add" | "mul" => {
                let v1 = get(o, "argument1")?;
                let v2 = get(o, "argument2")?;
                let a1 = self.parse_value(v1)?;
                let a2 = self.parse_value(v2)?;
                // Repli de Vanilla : si un des arguments est un littéral constant,
                // `TwoArgumentSimpleFunction.create` produit un `MulOrAdd`.
                if let Value::Number(n) = v1 {
                    let argument = n.as_f64().ok_or("argument1 non f64")?;
                    return Ok(DensityFunction::new(Kind::MulOrAdd {
                        op: if ty == "add" {
                            MulOrAddOp::Add
                        } else {
                            MulOrAddOp::Mul
                        },
                        input: a2,
                        argument,
                    }));
                }
                if let Value::Number(n) = v2 {
                    let argument = n.as_f64().ok_or("argument2 non f64")?;
                    return Ok(DensityFunction::new(Kind::MulOrAdd {
                        op: if ty == "add" {
                            MulOrAddOp::Add
                        } else {
                            MulOrAddOp::Mul
                        },
                        input: a1,
                        argument,
                    }));
                }
                Ok(DensityFunction::new(if ty == "add" {
                    Kind::Add(a1, a2)
                } else {
                    Kind::Mul(a1, a2)
                }))
            }
            "min" | "max" => {
                let a1 = self.parse_value(get(o, "argument1")?)?;
                let a2 = self.parse_value(get(o, "argument2")?)?;
                Ok(DensityFunction::new(if ty == "min" {
                    Kind::Min(a1, a2)
                } else {
                    Kind::Max(a1, a2)
                }))
            }
            "clamp" => Ok(DensityFunction::new(Kind::Clamp {
                input: self.parse_value(get(o, "input")?)?,
                min: get_f64(o, "min")?,
                max: get_f64(o, "max")?,
            })),
            "range_choice" => Ok(DensityFunction::new(Kind::RangeChoice {
                input: self.parse_value(get(o, "input")?)?,
                min_inclusive: get_f64(o, "min_inclusive")?,
                max_exclusive: get_f64(o, "max_exclusive")?,
                when_in_range: self.parse_value(get(o, "when_in_range")?)?,
                when_out_of_range: self.parse_value(get(o, "when_out_of_range")?)?,
            })),
            "spline" => Ok(DensityFunction::new(Kind::Spline {
                spline: self.parse_spline(get(o, "spline")?)?,
            })),
            "flat_cache" | "cache_2d" | "cache_once" | "cache_all_in_cell" | "interpolated" => {
                let input = self.parse_value(get(o, "argument")?)?;
                Ok(DensityFunction::new(match ty {
                    "flat_cache" => Kind::FlatCache(input),
                    "cache_2d" => Kind::Cache2D(input),
                    "cache_once" => Kind::CacheOnce(input),
                    "cache_all_in_cell" => Kind::CacheAllInCell(input),
                    _ => Kind::Interpolated(input),
                }))
            }
            "blend_density" => Ok(DensityFunction::new(Kind::BlendDensity(
                self.parse_value(get(o, "argument")?)?,
            ))),
            "blend_alpha" => Ok(DensityFunction::new(Kind::BlendAlpha)),
            "blend_offset" => Ok(DensityFunction::new(Kind::BlendOffset)),
            "beardifier" => Ok(DensityFunction::new(Kind::Beardifier(Rc::new(
                super::structure::beardifier::Beardifier::empty(),
            )))),
            "weird_scaled_sampler" => {
                let key = get_str(o, "noise")?;
                let noise = self.noise.normal_noise(key)?;
                let mapper = match get_str(o, "rarity_value_mapper")? {
                    "type_1" => RarityMapper::Type1,
                    "type_2" => RarityMapper::Type2,
                    other => {
                        return Err(format!(
                            "weird_scaled_sampler: rarity_value_mapper inconnu {:?}",
                            other
                        ))
                    }
                };
                Ok(DensityFunction::new(Kind::WeirdScaledSampler {
                    input: self.parse_value(get(o, "input")?)?,
                    noise,
                    mapper,
                }))
            }
            "old_blended_noise" => {
                let xz_scale = get_f64(o, "xz_scale")?;
                let y_scale = get_f64(o, "y_scale")?;
                let xz_factor = get_f64(o, "xz_factor")?;
                let y_factor = get_f64(o, "y_factor")?;
                let smear = get_f64(o, "smear_scale_multiplier")?;
                let noise = self
                    .noise
                    .blended_noise(xz_scale, y_scale, xz_factor, y_factor, smear)?;
                Ok(DensityFunction::new(Kind::OldBlendedNoise(noise)))
            }
            "end_islands" => Ok(DensityFunction::new(Kind::EndIslands(
                self.noise.end_islands(),
            ))),
            other => Err(format!(
                "type de fonction de densité non supporté : {:?} (supportés : {})",
                other,
                SUPPORTED_TYPES.join(", ")
            )),
        }
    }

    /// Parse un `spline` (nombre constant ou multipoint avec coordonnée et points).
    fn parse_spline(&mut self, v: &Value) -> Result<SplineValue, String> {
        match v {
            Value::Number(n) => Ok(SplineValue::Constant(
                n.as_f64().ok_or("spline non f64")? as f32
            )),
            Value::Object(o) => {
                let coordinate = self.parse_value(get(o, "coordinate")?)?;
                let points = o
                    .get("points")
                    .and_then(|p| p.as_array())
                    .ok_or("spline: points manquants")?;
                let mut locations = Vec::with_capacity(points.len());
                let mut values = Vec::with_capacity(points.len());
                let mut derivatives = Vec::with_capacity(points.len());
                for point in points {
                    let p = point.as_object().ok_or("spline: point non objet")?;
                    locations.push(get_f64(p, "location")? as f32);
                    values.push(self.parse_spline(get(p, "value")?)?);
                    derivatives.push(get_f64(p, "derivative")? as f32);
                }
                Ok(SplineValue::Multipoint {
                    coordinate,
                    locations,
                    values,
                    derivatives,
                })
            }
            other => Err(format!("spline invalide : {}", other)),
        }
    }
}

fn get<'a>(o: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a Value, String> {
    o.get(key)
        .ok_or_else(|| format!("champ {:?} manquant", key))
}

fn get_str<'a>(o: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str, String> {
    get(o, key)?
        .as_str()
        .ok_or_else(|| format!("champ {:?} : chaîne attendue", key))
}

fn get_f64(o: &serde_json::Map<String, Value>, key: &str) -> Result<f64, String> {
    get(o, key)?
        .as_f64()
        .ok_or_else(|| format!("champ {:?} : nombre attendu", key))
}

fn get_f64_opt(o: &serde_json::Map<String, Value>, key: &str) -> Option<f64> {
    o.get(key).and_then(|v| v.as_f64())
}

fn get_i32(o: &serde_json::Map<String, Value>, key: &str) -> Result<i32, String> {
    let v = get(o, key)?;
    v.as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| format!("champ {:?} : entier 32 bits attendu", key))
}
