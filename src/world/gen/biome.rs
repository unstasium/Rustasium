//! Biomes 1.20.1 : `Climate.java` (Parameter/ParameterPoint/ParameterList/
//! RTree), `OverworldBiomeBuilder.java` (liste de paramètres du preset
//! `minecraft:overworld`), `MultiNoiseBiomeSource.java` et les fichiers
//! `worldgen/biome/*.json` (température, downfall, effets, `has_precipitation`,
//! `carvers`, `features`).
//!
//! `multi_noise_biome_source_parameter_list/overworld.json` ne contient que
//! `{"preset": "minecraft:overworld"}` : la liste réelle est construite en code
//! par `OverworldBiomeBuilder` (Vanilla), portée ici fidèlement (ordre d'ajout
//! compris, car l'ordre influence l'arbre de recherche et les égalités).

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::Value;

use super::density::{DfRef, Point};
use super::noise::PerlinSimplexNoise;
use super::rng::LegacyRandomSource;
use super::router::DEFAULT_DATA_ROOT;

// ─────────────────────────────────────────────────────────────────────────────
// Climate
// ─────────────────────────────────────────────────────────────────────────────

/// `Climate.quantizeCoord` = `(long)(f * 10000.0F)` (f32 puis troncature).
pub fn quantize_coord(v: f32) -> i64 {
    (v * 10000.0f32) as i64
}

/// `Climate.unquantizeCoord`.
pub fn unquantize_coord(v: i64) -> f32 {
    v as f32 / 10000.0f32
}

/// `Climate.Parameter` (intervalle quantifié).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub min: i64,
    pub max: i64,
}

impl Parameter {
    pub fn point(v: f32) -> Self {
        Self::span(v, v)
    }

    pub fn span(a: f32, b: f32) -> Self {
        assert!(a <= b, "min > max: {} {}", a, b);
        Self {
            min: quantize_coord(a),
            max: quantize_coord(b),
        }
    }

    /// `Parameter.span(Parameter)` (union de deux intervalles).
    pub fn span_with(&self, other: Option<&Parameter>) -> Parameter {
        match other {
            None => *self,
            Some(o) => Parameter {
                min: self.min.min(o.min),
                max: self.max.max(o.max),
            },
        }
    }

    /// `Parameter.distance(long)`.
    pub fn distance_to_value(&self, value: i64) -> i64 {
        let i = value.wrapping_sub(self.max);
        let j = self.min.wrapping_sub(value);
        if i > 0 {
            i
        } else {
            j.max(0)
        }
    }

    /// `Parameter.distance(Parameter)`.
    pub fn distance_to(&self, other: &Parameter) -> i64 {
        let i = other.min.wrapping_sub(self.max);
        let j = self.min.wrapping_sub(other.max);
        if i > 0 {
            i
        } else {
            j.max(0)
        }
    }
}

/// `Mth.square(long)` (débordement silencieux comme Java).
#[inline]
fn square(v: i64) -> i64 {
    v.wrapping_mul(v)
}

/// `Climate.ParameterPoint` (les 7 paramètres, dont `offset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParameterPoint {
    pub temperature: Parameter,
    pub humidity: Parameter,
    pub continentalness: Parameter,
    pub erosion: Parameter,
    pub depth: Parameter,
    pub weirdness: Parameter,
    pub offset: i64,
}

impl ParameterPoint {
    /// `Climate.parameters(...)` avec 6 intervalles + offset.
    #[allow(clippy::too_many_arguments)]
    pub fn parameters(
        temperature: Parameter,
        humidity: Parameter,
        continentalness: Parameter,
        erosion: Parameter,
        depth: Parameter,
        weirdness: Parameter,
        offset: f32,
    ) -> Self {
        Self {
            temperature,
            humidity,
            continentalness,
            erosion,
            depth,
            weirdness,
            offset: quantize_coord(offset),
        }
    }

    /// `ParameterPoint.parameterSpace()`.
    pub fn parameter_space(&self) -> [Parameter; 7] {
        [
            self.temperature,
            self.humidity,
            self.continentalness,
            self.erosion,
            self.depth,
            self.weirdness,
            Parameter {
                min: self.offset,
                max: self.offset,
            },
        ]
    }

    /// `ParameterPoint.fitness(TargetPoint)`.
    pub fn fitness(&self, target: &TargetPoint) -> i64 {
        square(self.temperature.distance_to_value(target.temperature))
            .wrapping_add(square(self.humidity.distance_to_value(target.humidity)))
            .wrapping_add(square(
                self.continentalness
                    .distance_to_value(target.continentalness),
            ))
            .wrapping_add(square(self.erosion.distance_to_value(target.erosion)))
            .wrapping_add(square(self.depth.distance_to_value(target.depth)))
            .wrapping_add(square(self.weirdness.distance_to_value(target.weirdness)))
            .wrapping_add(square(self.offset))
    }
}

/// `Climate.TargetPoint` (6 coordonnées quantifiées).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetPoint {
    pub temperature: i64,
    pub humidity: i64,
    pub continentalness: i64,
    pub erosion: i64,
    pub depth: i64,
    pub weirdness: i64,
}

impl TargetPoint {
    pub fn to_parameter_array(&self) -> [i64; 7] {
        [
            self.temperature,
            self.humidity,
            self.continentalness,
            self.erosion,
            self.depth,
            self.weirdness,
            0,
        ]
    }
}

/// `Climate.target(...)`.
pub fn target(
    temperature: f32,
    humidity: f32,
    continentalness: f32,
    erosion: f32,
    depth: f32,
    weirdness: f32,
) -> TargetPoint {
    TargetPoint {
        temperature: quantize_coord(temperature),
        humidity: quantize_coord(humidity),
        continentalness: quantize_coord(continentalness),
        erosion: quantize_coord(erosion),
        depth: quantize_coord(depth),
        weirdness: quantize_coord(weirdness),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Climate.RTree (recherche du point le plus proche)
// ─────────────────────────────────────────────────────────────────────────────

const PARAMETER_COUNT: usize = 7;
const CHILDREN_PER_NODE: usize = 6;

#[derive(Clone)]
enum RTreeNode {
    Leaf {
        parameter_space: [Parameter; 7],
        value_index: usize,
    },
    SubTree {
        parameter_space: [Parameter; 7],
        children: Vec<RTreeNode>,
    },
}

impl RTreeNode {
    fn parameter_space(&self) -> &[Parameter; 7] {
        match self {
            RTreeNode::Leaf {
                parameter_space, ..
            } => parameter_space,
            RTreeNode::SubTree {
                parameter_space, ..
            } => parameter_space,
        }
    }

    fn is_leaf(&self) -> bool {
        matches!(self, RTreeNode::Leaf { .. })
    }

    /// `RTree.Node.distance(long[])` : borne inférieure (distance à la boîte).
    fn distance(&self, along: &[i64; 7]) -> i64 {
        let mut i = 0i64;
        let space = self.parameter_space();
        for j in 0..PARAMETER_COUNT {
            i = i.wrapping_add(square(space[j].distance_to_value(along[j])));
        }
        i
    }

    fn leaf_distance(&self, along: &[i64; 7]) -> i64 {
        debug_assert!(self.is_leaf());
        self.distance(along)
    }

    /// `RTree.Node.search`.
    fn search<'a>(&'a self, along: &[i64; 7], candidate: Option<&'a RTreeNode>) -> &'a RTreeNode {
        match self {
            RTreeNode::Leaf { .. } => self,
            RTreeNode::SubTree { children, .. } => {
                let mut best_distance = candidate
                    .map(|c| c.leaf_distance(along))
                    .unwrap_or(i64::MAX);
                let mut best_leaf = candidate;
                for node in children {
                    let j = node.distance(along);
                    if best_distance > j {
                        let leaf1 = node.search(along, best_leaf);
                        // Java : `node == leaf1 ? j : metric.distance(leaf1)`.
                        let k = if node.is_leaf() {
                            j
                        } else {
                            leaf1.leaf_distance(along)
                        };
                        if best_distance > k {
                            best_distance = k;
                            best_leaf = Some(leaf1);
                        }
                    }
                }
                best_leaf.expect("RTree.search : au moins une feuille atteinte")
            }
        }
    }
}

/// `RTree.buildParameterSpace` : union des boîtes des enfants.
fn build_parameter_space(nodes: &[RTreeNode]) -> [Parameter; 7] {
    assert!(!nodes.is_empty(), "SubTree needs at least one child");
    let mut space: [Option<Parameter>; 7] = [None; 7];
    for node in nodes {
        for k in 0..PARAMETER_COUNT {
            space[k] = Some(node.parameter_space()[k].span_with(space[k].as_ref()));
        }
    }
    let mut out = [Parameter { min: 0, max: 0 }; 7];
    for (k, s) in space.iter().enumerate() {
        out[k] = s.expect("paramètre non vide");
    }
    out
}

/// `RTree.cost`.
fn cost(space: &[Parameter; 7]) -> i64 {
    let mut i = 0i64;
    for p in space {
        i = i.wrapping_add(p.max.wrapping_sub(p.min).wrapping_abs());
    }
    i
}

/// Comparateur `RTree.comparator(dim, abs)` : clé = milieu de l'intervalle.
fn compare_nodes(a: &RTreeNode, b: &RTreeNode, dim: usize, abs: bool) -> std::cmp::Ordering {
    let key = |n: &RTreeNode| {
        let p = n.parameter_space()[dim];
        let mid = p.min.wrapping_add(p.max) / 2;
        if abs {
            mid.wrapping_abs()
        } else {
            mid
        }
    };
    key(a).cmp(&key(b))
}

/// `RTree.sort(nodes, dims, dim, abs)` : comparateur en chaîne sur les 7 dims.
fn sort_nodes(nodes: &mut [RTreeNode], dim: usize, abs: bool) {
    nodes.sort_by(|a, b| {
        for i in 0..PARAMETER_COUNT {
            let ord = compare_nodes(a, b, (dim + i) % PARAMETER_COUNT, abs);
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        }
        std::cmp::Ordering::Equal
    });
}

/// `RTree.build` (construction déterministe de l'arbre).
fn build_tree(dims: usize, mut nodes: Vec<RTreeNode>) -> RTreeNode {
    assert!(!nodes.is_empty(), "Need at least one child to build a node");
    if nodes.len() == 1 {
        return nodes.pop().expect("un nœud");
    }
    if nodes.len() <= CHILDREN_PER_NODE {
        nodes.sort_by(|a, b| {
            let key = |n: &RTreeNode| {
                let mut sum = 0i64;
                for j in 0..dims {
                    let p = n.parameter_space()[j];
                    sum = sum.wrapping_add((p.min.wrapping_add(p.max) / 2).wrapping_abs());
                }
                sum
            };
            key(a).cmp(&key(b))
        });
        let space = build_parameter_space(&nodes);
        return RTreeNode::SubTree {
            parameter_space: space,
            children: nodes,
        };
    }

    let mut best_cost = i64::MAX;
    let mut best_dim = 0usize;
    let mut best_buckets: Option<Vec<Vec<RTreeNode>>> = None;
    for k in 0..dims {
        sort_nodes(&mut nodes, k, false);
        let buckets = bucketize(nodes.clone());
        let total: i64 = buckets
            .iter()
            .map(|b| cost(&build_parameter_space(b)))
            .fold(0i64, |a, b| a.wrapping_add(b));
        if best_cost > total {
            best_cost = total;
            best_dim = k;
            best_buckets = Some(buckets);
        }
    }
    let mut buckets = best_buckets.expect("au moins une dimension");
    // `sort(list, dims, bestDim, true)` sur les sous-arbres.
    let mut subtrees: Vec<RTreeNode> = buckets
        .drain(..)
        .map(|children| {
            let space = build_parameter_space(&children);
            RTreeNode::SubTree {
                parameter_space: space,
                children,
            }
        })
        .collect();
    sort_nodes(&mut subtrees, best_dim, true);
    let children: Vec<RTreeNode> = subtrees
        .into_iter()
        .map(|st| match st {
            RTreeNode::SubTree { children, .. } => build_tree(dims, children),
            leaf => leaf,
        })
        .collect();
    let space = build_parameter_space(&children);
    RTreeNode::SubTree {
        parameter_space: space,
        children,
    }
}

/// `RTree.bucketize`.
fn bucketize(nodes: Vec<RTreeNode>) -> Vec<Vec<RTreeNode>> {
    let n = nodes.len();
    let bucket_size = 6.0f64.powf(((n as f64 - 0.01).ln() / 6.0f64.ln()).floor()) as usize;
    let bucket_size = bucket_size.max(1);
    let mut out: Vec<Vec<RTreeNode>> = Vec::new();
    let mut current: Vec<RTreeNode> = Vec::new();
    for node in nodes {
        current.push(node);
        if current.len() >= bucket_size {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// `Climate.RTree` : index spatial des points de paramètres.
pub struct RTree {
    root: RTreeNode,
}

impl RTree {
    /// `RTree.create(list)`.
    pub fn create(points: &[ParameterPoint]) -> Self {
        assert!(
            !points.is_empty(),
            "Need at least one value to build the search tree."
        );
        let leaves: Vec<RTreeNode> = points
            .iter()
            .enumerate()
            .map(|(i, p)| RTreeNode::Leaf {
                parameter_space: p.parameter_space(),
                value_index: i,
            })
            .collect();
        Self {
            root: build_tree(PARAMETER_COUNT, leaves),
        }
    }

    /// `RTree.search(target)` : index de la feuille la plus proche.
    pub fn search(&self, target: &TargetPoint) -> usize {
        let along = target.to_parameter_array();
        let leaf = self.root.search(&along, None);
        match leaf {
            RTreeNode::Leaf { value_index, .. } => *value_index,
            _ => unreachable!("RTree.search renvoie une feuille"),
        }
    }
}

/// `Climate.ParameterList<T>`.
pub struct ParameterList<T> {
    values: Vec<(ParameterPoint, T)>,
    index: RTree,
}

impl<T> ParameterList<T> {
    pub fn new(values: Vec<(ParameterPoint, T)>) -> Self {
        let points: Vec<ParameterPoint> = values.iter().map(|(p, _)| *p).collect();
        Self {
            values,
            index: RTree::create(&points),
        }
    }

    pub fn values(&self) -> &[(ParameterPoint, T)] {
        &self.values
    }
    /// `ParameterList.findValue` (recherche RTree).
    pub fn find_value(&self, target: &TargetPoint) -> &T {
        &self.values[self.index.search(target)].1
    }

    /// `ParameterList.findValueBruteForce` (référence des tests).
    pub fn find_value_brute_force(&self, target: &TargetPoint) -> &T {
        let mut best = self.values[0].0.fitness(target);
        let mut value = &self.values[0].1;
        for (point, v) in &self.values[1..] {
            let fitness = point.fitness(target);
            if fitness < best {
                best = fitness;
                value = v;
            }
        }
        value
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// OverworldBiomeBuilder
// ─────────────────────────────────────────────────────────────────────────────

const VALLEY_SIZE: f32 = 0.05;
const LOW_START: f32 = 0.26666668;
const HIGH_START: f32 = 0.4;
const HIGH_END: f32 = 0.93333334;
const PEAK_SIZE: f32 = 0.1;
const PEAK_START: f32 = 0.56666666;
const PEAK_END: f32 = 0.7666667;
const NEAR_INLAND_START: f32 = -0.11;
const MID_INLAND_START: f32 = 0.03;
const FAR_INLAND_START: f32 = 0.3;
const EROSION_INDEX_1_START: f32 = -0.78;
const EROSION_INDEX_2_START: f32 = -0.375;

type BiomeTable = [[Option<&'static str>; 5]; 5];

const fn table(
    r0: [Option<&'static str>; 5],
    r1: [Option<&'static str>; 5],
    r2: [Option<&'static str>; 5],
    r3: [Option<&'static str>; 5],
    r4: [Option<&'static str>; 5],
) -> BiomeTable {
    [r0, r1, r2, r3, r4]
}

/// Port de `OverworldBiomeBuilder.java` : construit la liste
/// `(ParameterPoint, biome)` du preset `minecraft:overworld`.
pub struct OverworldBiomeBuilder {
    full_range: Parameter,
    temperatures: [Parameter; 5],
    humidities: [Parameter; 5],
    erosions: [Parameter; 7],
    frozen_range: Parameter,
    unfrozen_range: Parameter,
    mushroom_fields_continentalness: Parameter,
    deep_ocean_continentalness: Parameter,
    ocean_continentalness: Parameter,
    coast_continentalness: Parameter,
    inland_continentalness: Parameter,
    near_inland_continentalness: Parameter,
    mid_inland_continentalness: Parameter,
    far_inland_continentalness: Parameter,
    out: Vec<(ParameterPoint, &'static str)>,
}

impl OverworldBiomeBuilder {
    pub fn new() -> Self {
        let temperatures = [
            Parameter::span(-1.0, -0.45),
            Parameter::span(-0.45, -0.15),
            Parameter::span(-0.15, 0.2),
            Parameter::span(0.2, 0.55),
            Parameter::span(0.55, 1.0),
        ];
        let humidities = [
            Parameter::span(-1.0, -0.35),
            Parameter::span(-0.35, -0.1),
            Parameter::span(-0.1, 0.1),
            Parameter::span(0.1, 0.3),
            Parameter::span(0.3, 1.0),
        ];
        let erosions = [
            Parameter::span(-1.0, EROSION_INDEX_1_START),
            Parameter::span(EROSION_INDEX_1_START, EROSION_INDEX_2_START),
            Parameter::span(EROSION_INDEX_2_START, -0.2225),
            Parameter::span(-0.2225, 0.05),
            Parameter::span(0.05, 0.45),
            Parameter::span(0.45, 0.55),
            Parameter::span(0.55, 1.0),
        ];
        Self {
            full_range: Parameter::span(-1.0, 1.0),
            frozen_range: temperatures[0],
            unfrozen_range: Parameter {
                min: temperatures[1].min,
                max: temperatures[4].max,
            },
            temperatures,
            humidities,
            erosions,
            mushroom_fields_continentalness: Parameter::span(-1.2, -1.05),
            deep_ocean_continentalness: Parameter::span(-1.05, -0.455),
            ocean_continentalness: Parameter::span(-0.455, -0.19),
            coast_continentalness: Parameter::span(-0.19, -0.11),
            inland_continentalness: Parameter::span(NEAR_INLAND_START, 0.55),
            near_inland_continentalness: Parameter::span(NEAR_INLAND_START, MID_INLAND_START),
            mid_inland_continentalness: Parameter::span(MID_INLAND_START, FAR_INLAND_START),
            far_inland_continentalness: Parameter::span(FAR_INLAND_START, 1.0),
            out: Vec::new(),
        }
    }

    /// `OverworldBiomeBuilder.spawnTarget()`.
    pub fn spawn_target(&self) -> Vec<ParameterPoint> {
        let depth = Parameter::point(0.0);
        vec![
            ParameterPoint::parameters(
                self.full_range,
                self.full_range,
                Parameter {
                    min: self.inland_continentalness.min,
                    max: self.full_range.max,
                },
                self.full_range,
                depth,
                Parameter::span(-1.0, -0.16),
                0.0,
            ),
            ParameterPoint::parameters(
                self.full_range,
                self.full_range,
                Parameter {
                    min: self.inland_continentalness.min,
                    max: self.full_range.max,
                },
                self.full_range,
                depth,
                Parameter::span(0.16, 1.0),
                0.0,
            ),
        ]
    }

    /// `OverworldBiomeBuilder.addBiomes` (ordre Vanilla).
    pub fn add_biomes(&mut self) {
        self.add_off_coast_biomes();
        self.add_inland_biomes();
        self.add_underground_biomes();
    }

    /// Liste construite `(ParameterPoint, clé de biome)` (7593 entrées en 1.20.1).
    pub fn entries(&self) -> &[(ParameterPoint, &'static str)] {
        &self.out
    }

    fn add_off_coast_biomes(&mut self) {
        self.add_surface_biome(
            self.full_range,
            self.full_range,
            self.mushroom_fields_continentalness,
            self.full_range,
            self.full_range,
            0.0,
            "minecraft:mushroom_fields",
        );
        for i in 0..self.temperatures.len() {
            let temperature = self.temperatures[i];
            self.add_surface_biome(
                temperature,
                self.full_range,
                self.deep_ocean_continentalness,
                self.full_range,
                self.full_range,
                0.0,
                OCEANS[0][i].expect("océan profond"),
            );
            self.add_surface_biome(
                temperature,
                self.full_range,
                self.ocean_continentalness,
                self.full_range,
                self.full_range,
                0.0,
                OCEANS[1][i].expect("océan"),
            );
        }
    }

    fn add_inland_biomes(&mut self) {
        self.add_mid_slice(Parameter::span(-1.0, -HIGH_END));
        self.add_high_slice(Parameter::span(-HIGH_END, -PEAK_END));
        self.add_peaks(Parameter::span(-PEAK_END, -PEAK_START));
        self.add_high_slice(Parameter::span(-PEAK_START, -HIGH_START));
        self.add_mid_slice(Parameter::span(-HIGH_START, -LOW_START));
        self.add_low_slice(Parameter::span(-LOW_START, -VALLEY_SIZE));
        self.add_valleys(Parameter::span(-VALLEY_SIZE, VALLEY_SIZE));
        self.add_low_slice(Parameter::span(VALLEY_SIZE, LOW_START));
        self.add_mid_slice(Parameter::span(LOW_START, HIGH_START));
        self.add_high_slice(Parameter::span(HIGH_START, PEAK_START));
        self.add_peaks(Parameter::span(PEAK_START, PEAK_END));
        self.add_high_slice(Parameter::span(PEAK_END, HIGH_END));
        self.add_mid_slice(Parameter::span(HIGH_END, 1.0));
    }

    fn add_peaks(&mut self, weirdness: Parameter) {
        for i in 0..5 {
            let temperature = self.temperatures[i];
            for j in 0..5 {
                let humidity = self.humidities[j];
                let middle = self.pick_middle_biome(i, j, weirdness);
                let badlands = self.pick_middle_biome_or_badlands_if_hot(i, j, weirdness);
                let slope_or_badlands =
                    self.pick_middle_biome_or_badlands_if_hot_or_slope_if_cold(i, j, weirdness);
                let plateau = self.pick_plateau_biome(i, j, weirdness);
                let shattered = self.pick_shattered_biome(i, j, weirdness);
                let windswept_savanna =
                    self.maybe_pick_windswept_savanna(i, j, weirdness, shattered);
                let peak = self.pick_peak_biome(i, j, weirdness);
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[0],
                    weirdness,
                    0.0,
                    peak,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.near_inland_continentalness.max,
                    },
                    self.erosions[1],
                    weirdness,
                    0.0,
                    slope_or_badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[1],
                    weirdness,
                    0.0,
                    peak,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.near_inland_continentalness.max,
                    },
                    Parameter {
                        min: self.erosions[2].min,
                        max: self.erosions[3].max,
                    },
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[2],
                    weirdness,
                    0.0,
                    plateau,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.mid_inland_continentalness,
                    self.erosions[3],
                    weirdness,
                    0.0,
                    badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.far_inland_continentalness,
                    self.erosions[3],
                    weirdness,
                    0.0,
                    plateau,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[4],
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.near_inland_continentalness.max,
                    },
                    self.erosions[5],
                    weirdness,
                    0.0,
                    windswept_savanna,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[5],
                    weirdness,
                    0.0,
                    shattered,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[6],
                    weirdness,
                    0.0,
                    middle,
                );
            }
        }
    }

    fn add_high_slice(&mut self, weirdness: Parameter) {
        for i in 0..5 {
            let temperature = self.temperatures[i];
            for j in 0..5 {
                let humidity = self.humidities[j];
                let middle = self.pick_middle_biome(i, j, weirdness);
                let badlands = self.pick_middle_biome_or_badlands_if_hot(i, j, weirdness);
                let slope_or_badlands =
                    self.pick_middle_biome_or_badlands_if_hot_or_slope_if_cold(i, j, weirdness);
                let plateau = self.pick_plateau_biome(i, j, weirdness);
                let shattered = self.pick_shattered_biome(i, j, weirdness);
                let windswept_savanna = self.maybe_pick_windswept_savanna(i, j, weirdness, middle);
                let slope = self.pick_slope_biome(i, j, weirdness);
                let peak = self.pick_peak_biome(i, j, weirdness);
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.coast_continentalness,
                    Parameter {
                        min: self.erosions[0].min,
                        max: self.erosions[1].max,
                    },
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    self.erosions[0],
                    weirdness,
                    0.0,
                    slope,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[0],
                    weirdness,
                    0.0,
                    peak,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    self.erosions[1],
                    weirdness,
                    0.0,
                    slope_or_badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[1],
                    weirdness,
                    0.0,
                    slope,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.near_inland_continentalness.max,
                    },
                    Parameter {
                        min: self.erosions[2].min,
                        max: self.erosions[3].max,
                    },
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[2],
                    weirdness,
                    0.0,
                    plateau,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.mid_inland_continentalness,
                    self.erosions[3],
                    weirdness,
                    0.0,
                    badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.far_inland_continentalness,
                    self.erosions[3],
                    weirdness,
                    0.0,
                    plateau,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[4],
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.near_inland_continentalness.max,
                    },
                    self.erosions[5],
                    weirdness,
                    0.0,
                    windswept_savanna,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[5],
                    weirdness,
                    0.0,
                    shattered,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[6],
                    weirdness,
                    0.0,
                    middle,
                );
            }
        }
    }

    fn add_mid_slice(&mut self, weirdness: Parameter) {
        self.add_surface_biome(
            self.full_range,
            self.full_range,
            self.coast_continentalness,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[2].max,
            },
            weirdness,
            0.0,
            "minecraft:stony_shore",
        );
        self.add_surface_biome(
            Parameter {
                min: self.temperatures[1].min,
                max: self.temperatures[2].max,
            },
            self.full_range,
            Parameter {
                min: self.near_inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:swamp",
        );
        self.add_surface_biome(
            Parameter {
                min: self.temperatures[3].min,
                max: self.temperatures[4].max,
            },
            self.full_range,
            Parameter {
                min: self.near_inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:mangrove_swamp",
        );
        for i in 0..5 {
            let temperature = self.temperatures[i];
            for j in 0..5 {
                let humidity = self.humidities[j];
                let middle = self.pick_middle_biome(i, j, weirdness);
                let badlands = self.pick_middle_biome_or_badlands_if_hot(i, j, weirdness);
                let slope_or_badlands =
                    self.pick_middle_biome_or_badlands_if_hot_or_slope_if_cold(i, j, weirdness);
                let shattered = self.pick_shattered_biome(i, j, weirdness);
                let plateau = self.pick_plateau_biome(i, j, weirdness);
                let beach = self.pick_beach_biome(i, j);
                let windswept_savanna = self.maybe_pick_windswept_savanna(i, j, weirdness, middle);
                let shattered_coast = self.pick_shattered_coast_biome(i, j, weirdness);
                let slope = self.pick_slope_biome(i, j, weirdness);
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.near_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[0],
                    weirdness,
                    0.0,
                    slope,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.near_inland_continentalness.min,
                        max: self.mid_inland_continentalness.max,
                    },
                    self.erosions[1],
                    weirdness,
                    0.0,
                    slope_or_badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.far_inland_continentalness,
                    self.erosions[1],
                    weirdness,
                    0.0,
                    if i == 0 { slope } else { plateau },
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    self.erosions[2],
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.mid_inland_continentalness,
                    self.erosions[2],
                    weirdness,
                    0.0,
                    badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.far_inland_continentalness,
                    self.erosions[2],
                    weirdness,
                    0.0,
                    plateau,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.coast_continentalness.min,
                        max: self.near_inland_continentalness.max,
                    },
                    self.erosions[3],
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[3],
                    weirdness,
                    0.0,
                    badlands,
                );
                if weirdness.max < 0 {
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        self.coast_continentalness,
                        self.erosions[4],
                        weirdness,
                        0.0,
                        beach,
                    );
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        Parameter {
                            min: self.near_inland_continentalness.min,
                            max: self.far_inland_continentalness.max,
                        },
                        self.erosions[4],
                        weirdness,
                        0.0,
                        middle,
                    );
                } else {
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        Parameter {
                            min: self.coast_continentalness.min,
                            max: self.far_inland_continentalness.max,
                        },
                        self.erosions[4],
                        weirdness,
                        0.0,
                        middle,
                    );
                }
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.coast_continentalness,
                    self.erosions[5],
                    weirdness,
                    0.0,
                    shattered_coast,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    self.erosions[5],
                    weirdness,
                    0.0,
                    windswept_savanna,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[5],
                    weirdness,
                    0.0,
                    shattered,
                );
                if weirdness.max < 0 {
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        self.coast_continentalness,
                        self.erosions[6],
                        weirdness,
                        0.0,
                        beach,
                    );
                } else {
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        self.coast_continentalness,
                        self.erosions[6],
                        weirdness,
                        0.0,
                        middle,
                    );
                }
                if i == 0 {
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        Parameter {
                            min: self.near_inland_continentalness.min,
                            max: self.far_inland_continentalness.max,
                        },
                        self.erosions[6],
                        weirdness,
                        0.0,
                        middle,
                    );
                }
            }
        }
    }

    fn add_low_slice(&mut self, weirdness: Parameter) {
        self.add_surface_biome(
            self.full_range,
            self.full_range,
            self.coast_continentalness,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[2].max,
            },
            weirdness,
            0.0,
            "minecraft:stony_shore",
        );
        self.add_surface_biome(
            Parameter {
                min: self.temperatures[1].min,
                max: self.temperatures[2].max,
            },
            self.full_range,
            Parameter {
                min: self.near_inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:swamp",
        );
        self.add_surface_biome(
            Parameter {
                min: self.temperatures[3].min,
                max: self.temperatures[4].max,
            },
            self.full_range,
            Parameter {
                min: self.near_inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:mangrove_swamp",
        );
        for i in 0..5 {
            let temperature = self.temperatures[i];
            for j in 0..5 {
                let humidity = self.humidities[j];
                let middle = self.pick_middle_biome(i, j, weirdness);
                let badlands = self.pick_middle_biome_or_badlands_if_hot(i, j, weirdness);
                let slope_or_badlands =
                    self.pick_middle_biome_or_badlands_if_hot_or_slope_if_cold(i, j, weirdness);
                let beach = self.pick_beach_biome(i, j);
                let windswept_savanna = self.maybe_pick_windswept_savanna(i, j, weirdness, middle);
                let shattered_coast = self.pick_shattered_coast_biome(i, j, weirdness);
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    Parameter {
                        min: self.erosions[0].min,
                        max: self.erosions[1].max,
                    },
                    weirdness,
                    0.0,
                    badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    Parameter {
                        min: self.erosions[0].min,
                        max: self.erosions[1].max,
                    },
                    weirdness,
                    0.0,
                    slope_or_badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    Parameter {
                        min: self.erosions[2].min,
                        max: self.erosions[3].max,
                    },
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    Parameter {
                        min: self.erosions[2].min,
                        max: self.erosions[3].max,
                    },
                    weirdness,
                    0.0,
                    badlands,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.coast_continentalness,
                    Parameter {
                        min: self.erosions[3].min,
                        max: self.erosions[4].max,
                    },
                    weirdness,
                    0.0,
                    beach,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.near_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[4],
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.coast_continentalness,
                    self.erosions[5],
                    weirdness,
                    0.0,
                    shattered_coast,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.near_inland_continentalness,
                    self.erosions[5],
                    weirdness,
                    0.0,
                    windswept_savanna,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    self.erosions[5],
                    weirdness,
                    0.0,
                    middle,
                );
                self.add_surface_biome(
                    temperature,
                    humidity,
                    self.coast_continentalness,
                    self.erosions[6],
                    weirdness,
                    0.0,
                    beach,
                );
                if i == 0 {
                    self.add_surface_biome(
                        temperature,
                        humidity,
                        Parameter {
                            min: self.near_inland_continentalness.min,
                            max: self.far_inland_continentalness.max,
                        },
                        self.erosions[6],
                        weirdness,
                        0.0,
                        middle,
                    );
                }
            }
        }
    }

    fn add_valleys(&mut self, weirdness: Parameter) {
        let stony_or_frozen = if weirdness.max < 0 {
            "minecraft:stony_shore"
        } else {
            "minecraft:frozen_river"
        };
        let stony_or_river = if weirdness.max < 0 {
            "minecraft:stony_shore"
        } else {
            "minecraft:river"
        };
        self.add_surface_biome(
            self.frozen_range,
            self.full_range,
            self.coast_continentalness,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[1].max,
            },
            weirdness,
            0.0,
            stony_or_frozen,
        );
        self.add_surface_biome(
            self.unfrozen_range,
            self.full_range,
            self.coast_continentalness,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[1].max,
            },
            weirdness,
            0.0,
            stony_or_river,
        );
        self.add_surface_biome(
            self.frozen_range,
            self.full_range,
            self.near_inland_continentalness,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[1].max,
            },
            weirdness,
            0.0,
            "minecraft:frozen_river",
        );
        self.add_surface_biome(
            self.unfrozen_range,
            self.full_range,
            self.near_inland_continentalness,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[1].max,
            },
            weirdness,
            0.0,
            "minecraft:river",
        );
        self.add_surface_biome(
            self.frozen_range,
            self.full_range,
            Parameter {
                min: self.coast_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            Parameter {
                min: self.erosions[2].min,
                max: self.erosions[5].max,
            },
            weirdness,
            0.0,
            "minecraft:frozen_river",
        );
        self.add_surface_biome(
            self.unfrozen_range,
            self.full_range,
            Parameter {
                min: self.coast_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            Parameter {
                min: self.erosions[2].min,
                max: self.erosions[5].max,
            },
            weirdness,
            0.0,
            "minecraft:river",
        );
        self.add_surface_biome(
            self.frozen_range,
            self.full_range,
            self.coast_continentalness,
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:frozen_river",
        );
        self.add_surface_biome(
            self.unfrozen_range,
            self.full_range,
            self.coast_continentalness,
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:river",
        );
        self.add_surface_biome(
            Parameter {
                min: self.temperatures[1].min,
                max: self.temperatures[2].max,
            },
            self.full_range,
            Parameter {
                min: self.inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:swamp",
        );
        self.add_surface_biome(
            Parameter {
                min: self.temperatures[3].min,
                max: self.temperatures[4].max,
            },
            self.full_range,
            Parameter {
                min: self.inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:mangrove_swamp",
        );
        self.add_surface_biome(
            self.frozen_range,
            self.full_range,
            Parameter {
                min: self.inland_continentalness.min,
                max: self.far_inland_continentalness.max,
            },
            self.erosions[6],
            weirdness,
            0.0,
            "minecraft:frozen_river",
        );
        for i in 0..5 {
            let temperature = self.temperatures[i];
            for j in 0..5 {
                let humidity = self.humidities[j];
                let badlands = self.pick_middle_biome_or_badlands_if_hot(i, j, weirdness);
                self.add_surface_biome(
                    temperature,
                    humidity,
                    Parameter {
                        min: self.mid_inland_continentalness.min,
                        max: self.far_inland_continentalness.max,
                    },
                    Parameter {
                        min: self.erosions[0].min,
                        max: self.erosions[1].max,
                    },
                    weirdness,
                    0.0,
                    badlands,
                );
            }
        }
    }

    fn add_underground_biomes(&mut self) {
        self.add_underground_biome(
            self.full_range,
            self.full_range,
            Parameter::span(0.8, 1.0),
            self.full_range,
            self.full_range,
            0.0,
            "minecraft:dripstone_caves",
        );
        self.add_underground_biome(
            self.full_range,
            Parameter::span(0.7, 1.0),
            self.full_range,
            self.full_range,
            self.full_range,
            0.0,
            "minecraft:lush_caves",
        );
        self.add_bottom_biome(
            self.full_range,
            self.full_range,
            self.full_range,
            Parameter {
                min: self.erosions[0].min,
                max: self.erosions[1].max,
            },
            self.full_range,
            0.0,
            "minecraft:deep_dark",
        );
    }

    fn pick_middle_biome(&self, i: usize, j: usize, weirdness: Parameter) -> &'static str {
        if weirdness.max < 0 {
            MIDDLE_BIOMES[i][j].expect("biome intermédiaire")
        } else {
            MIDDLE_BIOMES_VARIANT[i][j].unwrap_or(MIDDLE_BIOMES[i][j].expect("biome intermédiaire"))
        }
    }

    fn pick_middle_biome_or_badlands_if_hot(
        &self,
        i: usize,
        j: usize,
        weirdness: Parameter,
    ) -> &'static str {
        if i == 4 {
            self.pick_badlands_biome(j, weirdness)
        } else {
            self.pick_middle_biome(i, j, weirdness)
        }
    }

    fn pick_middle_biome_or_badlands_if_hot_or_slope_if_cold(
        &self,
        i: usize,
        j: usize,
        weirdness: Parameter,
    ) -> &'static str {
        if i == 0 {
            self.pick_slope_biome(i, j, weirdness)
        } else {
            self.pick_middle_biome_or_badlands_if_hot(i, j, weirdness)
        }
    }

    fn maybe_pick_windswept_savanna(
        &self,
        i: usize,
        j: usize,
        weirdness: Parameter,
        fallback: &'static str,
    ) -> &'static str {
        if i > 1 && j < 4 && weirdness.max >= 0 {
            "minecraft:windswept_savanna"
        } else {
            fallback
        }
    }

    fn pick_shattered_coast_biome(&self, i: usize, j: usize, weirdness: Parameter) -> &'static str {
        let base = if weirdness.max >= 0 {
            self.pick_middle_biome(i, j, weirdness)
        } else {
            self.pick_beach_biome(i, j)
        };
        self.maybe_pick_windswept_savanna(i, j, weirdness, base)
    }

    fn pick_beach_biome(&self, i: usize, _j: usize) -> &'static str {
        if i == 0 {
            "minecraft:snowy_beach"
        } else if i == 4 {
            "minecraft:desert"
        } else {
            "minecraft:beach"
        }
    }

    fn pick_badlands_biome(&self, j: usize, weirdness: Parameter) -> &'static str {
        if j < 2 {
            if weirdness.max < 0 {
                "minecraft:badlands"
            } else {
                "minecraft:eroded_badlands"
            }
        } else if j < 3 {
            "minecraft:badlands"
        } else {
            "minecraft:wooded_badlands"
        }
    }

    fn pick_plateau_biome(&self, i: usize, j: usize, weirdness: Parameter) -> &'static str {
        if weirdness.max >= 0 {
            if let Some(v) = PLATEAU_BIOMES_VARIANT[i][j] {
                return v;
            }
        }
        PLATEAU_BIOMES[i][j].expect("biome de plateau")
    }

    fn pick_peak_biome(&self, i: usize, j: usize, weirdness: Parameter) -> &'static str {
        if i <= 2 {
            if weirdness.max < 0 {
                "minecraft:jagged_peaks"
            } else {
                "minecraft:frozen_peaks"
            }
        } else if i == 3 {
            "minecraft:stony_peaks"
        } else {
            self.pick_badlands_biome(j, weirdness)
        }
    }

    fn pick_slope_biome(&self, i: usize, j: usize, weirdness: Parameter) -> &'static str {
        if i >= 3 {
            self.pick_plateau_biome(i, j, weirdness)
        } else if j <= 1 {
            "minecraft:snowy_slopes"
        } else {
            "minecraft:grove"
        }
    }

    fn pick_shattered_biome(&self, i: usize, j: usize, weirdness: Parameter) -> &'static str {
        SHATTERED_BIOMES[i][j].unwrap_or_else(|| self.pick_middle_biome(i, j, weirdness))
    }

    #[allow(clippy::too_many_arguments)]
    fn add_surface_biome(
        &mut self,
        temperature: Parameter,
        humidity: Parameter,
        continentalness: Parameter,
        erosion: Parameter,
        weirdness: Parameter,
        offset: f32,
        biome: &'static str,
    ) {
        let depth0 = Parameter::point(0.0);
        let depth1 = Parameter::point(1.0);
        self.out.push((
            ParameterPoint::parameters(
                temperature,
                humidity,
                continentalness,
                erosion,
                depth0,
                weirdness,
                offset,
            ),
            biome,
        ));
        self.out.push((
            ParameterPoint::parameters(
                temperature,
                humidity,
                continentalness,
                erosion,
                depth1,
                weirdness,
                offset,
            ),
            biome,
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn add_underground_biome(
        &mut self,
        temperature: Parameter,
        humidity: Parameter,
        continentalness: Parameter,
        erosion: Parameter,
        weirdness: Parameter,
        offset: f32,
        biome: &'static str,
    ) {
        self.out.push((
            ParameterPoint::parameters(
                temperature,
                humidity,
                continentalness,
                erosion,
                Parameter::span(0.2, 0.9),
                weirdness,
                offset,
            ),
            biome,
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn add_bottom_biome(
        &mut self,
        temperature: Parameter,
        humidity: Parameter,
        continentalness: Parameter,
        erosion: Parameter,
        weirdness: Parameter,
        offset: f32,
        biome: &'static str,
    ) {
        self.out.push((
            ParameterPoint::parameters(
                temperature,
                humidity,
                continentalness,
                erosion,
                Parameter::point(1.1),
                weirdness,
                offset,
            ),
            biome,
        ));
    }
}

const OCEANS: BiomeTable = table(
    [
        Some("minecraft:deep_frozen_ocean"),
        Some("minecraft:deep_cold_ocean"),
        Some("minecraft:deep_ocean"),
        Some("minecraft:deep_lukewarm_ocean"),
        Some("minecraft:warm_ocean"),
    ],
    [
        Some("minecraft:frozen_ocean"),
        Some("minecraft:cold_ocean"),
        Some("minecraft:ocean"),
        Some("minecraft:lukewarm_ocean"),
        Some("minecraft:warm_ocean"),
    ],
    [None; 5],
    [None; 5],
    [None; 5],
);

const MIDDLE_BIOMES: BiomeTable = table(
    [
        Some("minecraft:snowy_plains"),
        Some("minecraft:snowy_plains"),
        Some("minecraft:snowy_plains"),
        Some("minecraft:snowy_taiga"),
        Some("minecraft:taiga"),
    ],
    [
        Some("minecraft:plains"),
        Some("minecraft:plains"),
        Some("minecraft:forest"),
        Some("minecraft:taiga"),
        Some("minecraft:old_growth_spruce_taiga"),
    ],
    [
        Some("minecraft:flower_forest"),
        Some("minecraft:plains"),
        Some("minecraft:forest"),
        Some("minecraft:birch_forest"),
        Some("minecraft:dark_forest"),
    ],
    [
        Some("minecraft:savanna"),
        Some("minecraft:savanna"),
        Some("minecraft:forest"),
        Some("minecraft:jungle"),
        Some("minecraft:jungle"),
    ],
    [
        Some("minecraft:desert"),
        Some("minecraft:desert"),
        Some("minecraft:desert"),
        Some("minecraft:desert"),
        Some("minecraft:desert"),
    ],
);

const MIDDLE_BIOMES_VARIANT: BiomeTable = table(
    [
        Some("minecraft:ice_spikes"),
        None,
        Some("minecraft:snowy_taiga"),
        None,
        None,
    ],
    [
        None,
        None,
        None,
        None,
        Some("minecraft:old_growth_pine_taiga"),
    ],
    [
        Some("minecraft:sunflower_plains"),
        None,
        None,
        Some("minecraft:old_growth_birch_forest"),
        None,
    ],
    [
        None,
        None,
        Some("minecraft:plains"),
        Some("minecraft:sparse_jungle"),
        Some("minecraft:bamboo_jungle"),
    ],
    [None; 5],
);

const PLATEAU_BIOMES: BiomeTable = table(
    [
        Some("minecraft:snowy_plains"),
        Some("minecraft:snowy_plains"),
        Some("minecraft:snowy_plains"),
        Some("minecraft:snowy_taiga"),
        Some("minecraft:snowy_taiga"),
    ],
    [
        Some("minecraft:meadow"),
        Some("minecraft:meadow"),
        Some("minecraft:forest"),
        Some("minecraft:taiga"),
        Some("minecraft:old_growth_spruce_taiga"),
    ],
    [
        Some("minecraft:meadow"),
        Some("minecraft:meadow"),
        Some("minecraft:meadow"),
        Some("minecraft:meadow"),
        Some("minecraft:dark_forest"),
    ],
    [
        Some("minecraft:savanna_plateau"),
        Some("minecraft:savanna_plateau"),
        Some("minecraft:forest"),
        Some("minecraft:forest"),
        Some("minecraft:jungle"),
    ],
    [
        Some("minecraft:badlands"),
        Some("minecraft:badlands"),
        Some("minecraft:badlands"),
        Some("minecraft:wooded_badlands"),
        Some("minecraft:wooded_badlands"),
    ],
);

const PLATEAU_BIOMES_VARIANT: BiomeTable = table(
    [Some("minecraft:ice_spikes"), None, None, None, None],
    [
        Some("minecraft:cherry_grove"),
        None,
        Some("minecraft:meadow"),
        Some("minecraft:meadow"),
        Some("minecraft:old_growth_pine_taiga"),
    ],
    [
        Some("minecraft:cherry_grove"),
        Some("minecraft:cherry_grove"),
        Some("minecraft:forest"),
        Some("minecraft:birch_forest"),
        None,
    ],
    [None; 5],
    [
        Some("minecraft:eroded_badlands"),
        Some("minecraft:eroded_badlands"),
        None,
        None,
        None,
    ],
);

const SHATTERED_BIOMES: BiomeTable = table(
    [
        Some("minecraft:windswept_gravelly_hills"),
        Some("minecraft:windswept_gravelly_hills"),
        Some("minecraft:windswept_hills"),
        Some("minecraft:windswept_forest"),
        Some("minecraft:windswept_forest"),
    ],
    [
        Some("minecraft:windswept_gravelly_hills"),
        Some("minecraft:windswept_gravelly_hills"),
        Some("minecraft:windswept_hills"),
        Some("minecraft:windswept_forest"),
        Some("minecraft:windswept_forest"),
    ],
    [
        Some("minecraft:windswept_hills"),
        Some("minecraft:windswept_hills"),
        Some("minecraft:windswept_hills"),
        Some("minecraft:windswept_forest"),
        Some("minecraft:windswept_forest"),
    ],
    [None; 5],
    [None; 5],
);

// ─────────────────────────────────────────────────────────────────────────────
// Biomes (JSON)
// ─────────────────────────────────────────────────────────────────────────────

/// Identifiant d'un biome = index dans le registre global (ordre alphabétique
/// des fichiers `biome/*.json`, donc déterministe).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BiomeId(pub u16);

/// `AmbientParticleSettings` (1.20.1) : particule d'ambiance d'un biome
/// (`effects.particle` de `worldgen/biome/*.json`). `option` est le nom court
/// du type (`white_ash`, `crimson_spore`, `warped_spore`, `ash`…) et
/// `probability` le seuil `nextFloat() <= probability`.
#[derive(Clone, Debug, PartialEq)]
pub struct AmbientParticleSettings {
    pub option: String,
    pub probability: f32,
}

impl AmbientParticleSettings {
    /// `AmbientParticleSettings.canSpawn(RandomSource)` : `r < probability`
    /// avec `r` dans `[0, 1)` (`nextFloat() <= probability`, bord inclus).
    pub fn can_spawn(&self, roll: f32) -> bool {
        roll <= self.probability
    }
}

/// Effets visuels d'un biome (`BiomeSpecialEffects`).
#[derive(Clone, Debug)]
pub struct BiomeEffects {
    pub sky_color: u32,
    pub fog_color: u32,
    pub water_color: u32,
    pub water_fog_color: u32,
    pub grass_color: Option<u32>,
    pub foliage_color: Option<u32>,
    pub grass_color_modifier: Option<String>,
    pub ambient_sound: Option<String>,
    pub mood_sound: Option<Value>,
    pub additions_sound: Option<Value>,
    pub music: Option<Value>,
    /// `BiomeSpecialEffects.ambientParticleSettings`
    /// (`effects.particle` : `{ options: { type }, probability }`).
    pub ambient_particle: Option<AmbientParticleSettings>,
}

/// `Biome.Precipitation` (1.20.1) : résultat de `Biome.getPrecipitationAt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precipitation {
    None,
    Rain,
    Snow,
}

/// Un biome (`worldgen/biome/<nom>.json`).
#[derive(Clone, Debug)]
pub struct Biome {
    /// Clé `minecraft:<nom>` (chaîne fuitée une fois au chargement : le
    /// registre vit toute la durée du processus, `biome_key` renvoie un
    /// `&'static str` sans `unsafe`).
    pub key: &'static str,
    pub temperature: f32,
    pub downfall: f32,
    pub has_precipitation: bool,
    pub temperature_modifier: Option<String>,
    pub effects: BiomeEffects,
    /// `Biome.getBackgroundMusic()` : emplacement de l'événement `sounds.json`
    /// (`music.overworld.badlands`, sans namespace), fuité au chargement comme
    /// [`Biome::key`]. `None` = `Musics.GAME` par défaut.
    pub music_event: Option<&'static str>,
    /// `carvers` : catégorie (`air` / `liquid`) → carvers configurés.
    pub carvers: Vec<(String, Vec<String>)>,
    /// `features` : une liste par étape de décoration (11 étapes en 1.20.1).
    pub features: Vec<Vec<String>>,
    /// `spawners` et `spawn_costs` conservés bruts (P2d : apparition des mobs).
    pub spawners: Value,
    pub spawn_costs: Value,
    /// `MobSpawnSettings.getCreatureProbability()` (JSON
    /// `creature_spawn_probability`, défaut 0,1 comme
    /// `MobSpawnSettings.CODEC`).
    pub creature_spawn_probability: f32,
}

// ─────────────────────────────────────────────────────────────────────────────
// Température de biome (`Biome.getTemperature`, conditions de surface)
// ─────────────────────────────────────────────────────────────────────────────

/// `Biome.TEMPERATURE_NOISE` (`new WorldgenRandom(new LegacyRandomSource(1234L))`,
/// octaves `[0]`).
fn temperature_noise() -> &'static PerlinSimplexNoise {
    static NOISE: OnceLock<PerlinSimplexNoise> = OnceLock::new();
    NOISE.get_or_init(|| PerlinSimplexNoise::new(&mut LegacyRandomSource::new(1234), &[0]))
}

/// `Biome.FROZEN_TEMPERATURE_NOISE` (graine 3456, octaves `[-2, -1, 0]`).
fn frozen_temperature_noise() -> &'static PerlinSimplexNoise {
    static NOISE: OnceLock<PerlinSimplexNoise> = OnceLock::new();
    NOISE.get_or_init(|| PerlinSimplexNoise::new(&mut LegacyRandomSource::new(3456), &[-2, -1, 0]))
}

/// `Biome.BIOME_INFO_NOISE` (graine 2345, octaves `[0]`).
pub(crate) fn biome_info_noise() -> &'static PerlinSimplexNoise {
    static NOISE: OnceLock<PerlinSimplexNoise> = OnceLock::new();
    NOISE.get_or_init(|| PerlinSimplexNoise::new(&mut LegacyRandomSource::new(2345), &[0]))
}

impl Biome {
    /// `Biome.TemperatureModifier.modifyTemperature` (FROZEN ou NONE).
    fn modified_temperature(&self, x: i32, z: i32) -> f32 {
        if self.temperature_modifier.as_deref() == Some("frozen") {
            let d0 =
                frozen_temperature_noise().get_value(x as f64 * 0.05, z as f64 * 0.05, false) * 7.0;
            let d1 = biome_info_noise().get_value(x as f64 * 0.2, z as f64 * 0.2, false);
            let d2 = d0 + d1;
            if d2 < 0.3 {
                let d3 = biome_info_noise().get_value(x as f64 * 0.09, z as f64 * 0.09, false);
                if d3 < 0.8 {
                    return 0.2;
                }
            }
        }
        self.temperature
    }

    /// `Biome.getHeightAdjustedTemperature` (f32, y > 80 → atténuation).
    fn height_adjusted_temperature(&self, x: i32, y: i32, z: i32) -> f32 {
        let f = self.modified_temperature(x, z);
        if y > 80 {
            let f1 = (temperature_noise().get_value(
                (x as f32 / 8.0) as f64,
                (z as f32 / 8.0) as f64,
                false,
            ) * 8.0) as f32;
            f - (f1 + y as f32 - 80.0) * 0.05f32 / 40.0f32
        } else {
            f
        }
    }

    /// `Biome.getTemperature(BlockPos)` (température ajustée altitude/frozen).
    pub fn temperature_at(&self, x: i32, y: i32, z: i32) -> f32 {
        self.height_adjusted_temperature(x, y, z)
    }

    /// `Biome.warmEnoughToRain` : `getTemperature(pos) >= 0.15F`.
    pub fn warm_enough_to_rain(&self, x: i32, y: i32, z: i32) -> bool {
        self.height_adjusted_temperature(x, y, z) >= 0.15
    }

    /// `Biome.coldEnoughToSnow` : `!warmEnoughToRain` (température < 0,15).
    pub fn cold_enough_to_snow(&self, x: i32, y: i32, z: i32) -> bool {
        !self.warm_enough_to_rain(x, y, z)
    }

    /// `Biome.getPrecipitationAt` : `NONE` sans précipitations, `SNOW` si
    /// `coldEnoughToSnow(pos)`, `RAIN` sinon.
    pub fn get_precipitation_at(&self, x: i32, y: i32, z: i32) -> Precipitation {
        if !self.has_precipitation {
            Precipitation::None
        } else if self.cold_enough_to_snow(x, y, z) {
            Precipitation::Snow
        } else {
            Precipitation::Rain
        }
    }

    /// `Biome.shouldMeltFrozenOceanIcebergSlightly` : `getTemperature(pos) > 0.1`.
    pub fn should_melt_frozen_ocean_iceberg_slightly(&self, x: i32, y: i32, z: i32) -> bool {
        self.height_adjusted_temperature(x, y, z) > 0.1
    }
}

/// Registre des biomes chargés depuis `worldgen/biome/*.json`.
pub struct BiomeRegistry {
    biomes: Vec<Biome>,
    by_key: HashMap<
        &'static str,
        BiomeId,
        std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
    >,
}

impl BiomeRegistry {
    pub fn load(root: &Path) -> Result<Self, String> {
        let dir = root.join("biome");
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .map_err(|e| format!("lecture impossible de {} : {}", dir.display(), e))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!("aucun biome dans {}", dir.display()));
        }
        let mut biomes = Vec::with_capacity(files.len());
        let mut by_key = HashMap::default();
        for path in files {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| format!("nom de biome invalide : {}", path.display()))?;
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
            let json: Value = serde_json::from_str(&text)
                .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
            let key: &'static str = Box::leak(format!("minecraft:{}", stem).into_boxed_str());
            let id = BiomeId(biomes.len() as u16);
            biomes.push(parse_biome(key, &json)?);
            by_key.insert(key, id);
        }
        Ok(Self { biomes, by_key })
    }

    pub fn id(&self, key: &str) -> Option<BiomeId> {
        self.by_key.get(key).copied()
    }

    pub fn biome(&self, id: BiomeId) -> Option<&Biome> {
        self.biomes.get(id.0 as usize)
    }

    pub fn key(&self, id: BiomeId) -> &'static str {
        self.biomes
            .get(id.0 as usize)
            .map(|b| b.key)
            .unwrap_or("minecraft:unknown")
    }

    pub fn len(&self) -> usize {
        self.biomes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.biomes.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Biome> {
        self.biomes.iter()
    }
}

fn parse_biome(key: &'static str, json: &Value) -> Result<Biome, String> {
    let get_f32 = |name: &str, default: f32| -> f32 {
        json.get(name)
            .and_then(|v| v.as_f64())
            .unwrap_or(default as f64) as f32
    };
    let effects_json = json.get("effects").cloned().unwrap_or(Value::Null);
    let color = |name: &str, default: u32| -> u32 {
        effects_json
            .get(name)
            .and_then(|v| v.as_i64())
            .map(|v| v as u32)
            .unwrap_or(default)
    };
    let effects = BiomeEffects {
        sky_color: color("sky_color", 0),
        fog_color: color("fog_color", 0),
        water_color: color("water_color", 0),
        water_fog_color: color("water_fog_color", 0),
        grass_color: effects_json
            .get("grass_color")
            .and_then(|v| v.as_i64())
            .map(|v| v as u32),
        foliage_color: effects_json
            .get("foliage_color")
            .and_then(|v| v.as_i64())
            .map(|v| v as u32),
        grass_color_modifier: effects_json
            .get("grass_color_modifier")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        ambient_sound: effects_json
            .get("ambient_sound")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        mood_sound: effects_json.get("mood_sound").cloned(),
        additions_sound: effects_json.get("additions_sound").cloned(),
        music: effects_json.get("music").cloned(),
        ambient_particle: effects_json
            .get("particle")
            .and_then(|p| {
                let option = p
                    .get("options")
                    .and_then(|o| o.get("type"))
                    .and_then(|v| v.as_str())?
                    .strip_prefix("minecraft:")
                    .unwrap_or(
                        p.get("options")
                            .and_then(|o| o.get("type"))
                            .and_then(|v| v.as_str())
                            .unwrap_or(""),
                    )
                    .to_string();
                let probability = p.get("probability").and_then(|v| v.as_f64())? as f32;
                if option.is_empty() || !probability.is_finite() {
                    return None;
                }
                Some(AmbientParticleSettings { option, probability })
            }),
    };
    let music_event = effects
        .music
        .as_ref()
        .and_then(|m| m.get("sound"))
        .and_then(|v| v.as_str())
        .map(|name| {
            let short = name.strip_prefix("minecraft:").unwrap_or(name);
            &*Box::leak(short.to_string().into_boxed_str())
        });
    let carvers = json
        .get("carvers")
        .and_then(|v| v.as_object())
        .map(|o| {
            o.iter()
                .map(|(k, v)| {
                    let list = v
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    (k.clone(), list)
                })
                .collect()
        })
        .unwrap_or_default();
    let features = json
        .get("features")
        .and_then(|v| v.as_array())
        .map(|steps| {
            steps
                .iter()
                .map(|step| {
                    step.as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Biome {
        key,
        temperature: get_f32("temperature", 0.5),
        downfall: get_f32("downfall", 0.5),
        has_precipitation: json
            .get("has_precipitation")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        temperature_modifier: json
            .get("temperature_modifier")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        effects,
        music_event,
        carvers,
        features,
        spawners: json.get("spawners").cloned().unwrap_or(Value::Null),
        spawn_costs: json.get("spawn_costs").cloned().unwrap_or(Value::Null),
        creature_spawn_probability: json
            .get("creature_spawn_probability")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.1) as f32,
    })
}

/// Registre global (chargé une fois depuis `DEFAULT_DATA_ROOT`).
static BIOME_REGISTRY: OnceLock<Result<BiomeRegistry, String>> = OnceLock::new();

/// Registre global des biomes (erreur si les données sont absentes).
pub fn biome_registry() -> Result<&'static BiomeRegistry, String> {
    BIOME_REGISTRY
        .get_or_init(|| BiomeRegistry::load(Path::new(DEFAULT_DATA_ROOT)))
        .as_ref()
        .map_err(|e| e.clone())
}

/// Clé d'un biome (`minecraft:plains`) pour la suite (rendu, commandes…).
pub fn biome_key(biome_id: BiomeId) -> &'static str {
    match biome_registry() {
        Ok(reg) => reg.key(biome_id),
        Err(_) => "minecraft:unknown",
    }
}

/// Accès à un biome du registre global.
pub fn biome(biome_id: BiomeId) -> Option<&'static Biome> {
    biome_registry().ok().and_then(|r| r.biome(biome_id))
}

/// Événement `sounds.json` de la musique de fond d'un biome
/// (`Biome.getBackgroundMusic`), sans préfixe `minecraft:`.
pub fn background_music_event(biome_id: BiomeId) -> Option<&'static str> {
    biome(biome_id).and_then(|b| b.music_event)
}

/// `BiomeTags.PLAYS_UNDERWATER_MUSIC` (`#minecraft:is_ocean` ∪
/// `#minecraft:is_river`) : chargé depuis
/// `worldgen/tags/worldgen/biome/plays_underwater_music.json` (résolution
/// récursive des `#tags`, cache global).
pub fn plays_underwater_music(biome_id: BiomeId) -> bool {
    static NAMES: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        fn load(
            dir: &std::path::Path,
            tag: &str,
            out: &mut std::collections::HashSet<String>,
            visiting: &mut Vec<String>,
        ) {
            let short = tag.trim_start_matches('#');
            let short = short.strip_prefix("minecraft:").unwrap_or(short);
            if visiting.iter().any(|v| v == short) {
                return;
            }
            let path = dir.join(format!("{short}.json"));
            let Ok(text) = std::fs::read_to_string(&path) else {
                return;
            };
            let Ok(json) = serde_json::from_str::<Value>(&text) else {
                return;
            };
            let Some(values) = json.get("values").and_then(|v| v.as_array()) else {
                return;
            };
            visiting.push(short.to_string());
            for value in values {
                let Some(name) = value.as_str() else { continue };
                if let Some(tag) = name.strip_prefix('#') {
                    load(dir, tag, out, visiting);
                } else {
                    out.insert(name.strip_prefix("minecraft:").unwrap_or(name).to_string());
                }
            }
            visiting.pop();
        }
        let mut out = std::collections::HashSet::new();
        if let Some(dir) = Path::new(DEFAULT_DATA_ROOT)
            .parent()
            .map(|p| p.join("tags").join("worldgen").join("biome"))
        {
            load(&dir, "plays_underwater_music", &mut out, &mut Vec::new());
        }
        out
    });
    let Some(b) = biome(biome_id) else { return false };
    let key = b.key.strip_prefix("minecraft:").unwrap_or(b.key);
    names.contains(key)
}

// ─────────────────────────────────────────────────────────────────────────────
// TheEndBiomeSource (P8)
// ─────────────────────────────────────────────────────────────────────────────

/// `TheEndBiomeSource` (1.20.1) : la source de biomes de l'End ne passe pas par
/// un `ParameterList` multi-noise mais choisit le biome d'après la **position du
/// chunk** (île centrale) et la valeur d'`erosion` (`end_islands`) au centre du
/// chunk :
///
/// ```java
/// int l = SectionPos.blockToSectionCoord(i);      // i = QuartPos.toBlock(x)
/// int i1 = SectionPos.blockToSectionCoord(k);
/// if ((long)l * l + (long)i1 * i1 <= 4096L) return this.end;
/// double d0 = sampler.erosion().compute(new SinglePointContext(j1, j, k1));
/// if (d0 > 0.25) highlands; else if (d0 >= -0.0625) midlands;
/// else if (d0 < -0.21875) islands; else barrens;
/// ```
pub struct TheEndBiomeSource {
    pub end: BiomeId,
    pub highlands: BiomeId,
    pub midlands: BiomeId,
    pub islands: BiomeId,
    pub barrens: BiomeId,
}

impl TheEndBiomeSource {
    /// `TheEndBiomeSource.create(registry)` : les 5 biomes de l'End.
    pub fn create(registry: &BiomeRegistry) -> Result<Self, String> {
        let get = |key: &str| -> Result<BiomeId, String> {
            registry
                .id(key)
                .ok_or_else(|| format!("biome de l'End absent du registre : {}", key))
        };
        Ok(Self {
            end: get("minecraft:the_end")?,
            highlands: get("minecraft:end_highlands")?,
            midlands: get("minecraft:end_midlands")?,
            islands: get("minecraft:small_end_islands")?,
            barrens: get("minecraft:end_barrens")?,
        })
    }

    /// `TheEndBiomeSource.getNoiseBiome(quartX, quartY, quartZ, sampler)`.
    ///
    /// `erosion` est le champ `erosion` du routeur (`cache_2d(end_islands)`
    /// dans `noise_settings/end.json`).
    pub fn get_noise_biome(
        &self,
        quart_x: i32,
        quart_y: i32,
        quart_z: i32,
        erosion: &DfRef,
    ) -> BiomeId {
        let i = quart_x << 2; // QuartPos.toBlock
        let j = quart_y << 2;
        let k = quart_z << 2;
        let l = i >> 4; // SectionPos.blockToSectionCoord
        let i1 = k >> 4;
        if (l as i64) * (l as i64) + (i1 as i64) * (i1 as i64) <= 4096 {
            return self.end;
        }
        let j1 = (l * 2 + 1) * 8;
        let k1 = (i1 * 2 + 1) * 8;
        let d0 = erosion.compute(Point { x: j1, y: j, z: k1 });
        if d0 > 0.25 {
            self.highlands
        } else if d0 >= -0.0625 {
            self.midlands
        } else if d0 < -0.21875 {
            self.islands
        } else {
            self.barrens
        }
    }

    /// `BiomeSource.getNoiseBiome` à un point **bloc** : `QuartPos.fromBlock`
    /// sur les trois axes (comme `ChunkAccess.fillBiomesFromNoise`).
    pub fn biome_at(&self, x: i32, y: i32, z: i32, erosion: &DfRef) -> BiomeId {
        self.get_noise_biome(x >> 2, y >> 2, z >> 2, erosion)
    }

    /// Les cinq biomes possibles (`BiomeSource.possibleBiomes`).
    pub fn possible_biomes(&self) -> Vec<BiomeId> {
        vec![
            self.end,
            self.highlands,
            self.midlands,
            self.islands,
            self.barrens,
        ]
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// FixedBiomeSource / BiomeSource / MultiNoiseBiomeSource / Climate.Sampler
// ─────────────────────────────────────────────────────────────────────────────

/// `FixedBiomeSource` (`world/level/biome/FixedBiomeSource.java`) : source à
/// biome unique du preset `single_biome_surface` (et des mondes « biome
/// unique » du moteur). Toutes les requêtes renvoient ce biome ; les
/// surcharges `findBiomeHorizontal`/`getBiomesWithin` de Vanilla sont
/// portées (elles ne parcourent pas le carré quart et consomment le RNG
/// différemment).
#[derive(Clone, Debug)]
pub struct FixedBiomeSource {
    pub biome: BiomeId,
}

impl FixedBiomeSource {
    pub fn new(biome: BiomeId) -> Self {
        Self { biome }
    }

    /// `FixedBiomeSource.getNoiseBiome(quartX, quartY, quartZ)` (ignore les
    /// coordonnées et l'échantillonneur climatique).
    pub fn get_noise_biome(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> BiomeId {
        let _ = (quart_x, quart_y, quart_z);
        self.biome
    }

    /// `BiomeSource.getNoiseBiome` à un point **bloc** (`QuartPos.fromBlock`).
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> BiomeId {
        self.get_noise_biome(x >> 2, y >> 2, z >> 2)
    }

    /// `BiomeSource.possibleBiomes` : l'ensemble à un seul biome.
    pub fn possible_biomes(&self) -> Vec<BiomeId> {
        vec![self.biome]
    }

    /// `FixedBiomeSource.getBiomesWithin` : `Set.of(biome)`.
    pub fn get_biomes_within(&self) -> Vec<BiomeId> {
        vec![self.biome]
    }

    /// `FixedBiomeSource.findBiomeHorizontal` : si le biome fixe satisfait le
    /// prédicat, renvoie le centre (`findClosest`) ou un point aléatoire du
    /// carré `x ± radius`, `z ± radius` (`nextInt(radius * 2 + 1)` sur x puis
    /// z) ; sinon `None`. L'incrément et l'échantillonneur sont ignorés comme
    /// en Java.
    pub fn find_biome_horizontal(
        &self,
        block_x: i32,
        block_y: i32,
        block_z: i32,
        radius: i32,
        mut predicate: impl FnMut(BiomeId) -> bool,
        random: &mut super::rng::Rng,
        find_closest: bool,
    ) -> Option<(i32, i32, i32)> {
        if !predicate(self.biome) {
            return None;
        }
        if find_closest {
            Some((block_x, block_y, block_z))
        } else {
            let dx = random.next_int_bounded(radius * 2 + 1);
            let dz = random.next_int_bounded(radius * 2 + 1);
            Some((block_x - radius + dx, block_y, block_z - radius + dz))
        }
    }

    /// `FixedBiomeSource.findClosestBiome3d` : `pos` si le prédicat accepte le
    /// biome fixe, sinon `None` (aucune spirale ni RNG).
    pub fn find_closest_biome_3d(
        &self,
        pos: (i32, i32, i32),
        mut predicate: impl FnMut(BiomeId) -> bool,
    ) -> Option<(i32, i32, i32)> {
        predicate(self.biome).then_some(pos)
    }
}

/// `BiomeSource` de Vanilla : multi-noise (Overworld/Nether), `FixedBiomeSource`
/// (world preset `single_biome_surface`) ou `TheEndBiomeSource` (End).
pub enum BiomeSource {
    /// `MultiNoiseBiomeSource` (presets `minecraft:overworld`/`nether`).
    MultiNoise(MultiNoiseBiomeSource),
    /// `FixedBiomeSource` (preset `minecraft:single_biome_surface`).
    Fixed(FixedBiomeSource),
    /// `TheEndBiomeSource` (dimension `the_end`).
    TheEnd(TheEndBiomeSource),
}

impl BiomeSource {
    /// Charge la source de biomes d'une dimension.
    ///
    /// `preset_file == "the_end"` construit `TheEndBiomeSource` (Vanilla ne
    /// fournit **aucun** fichier
    /// `multi_noise_biome_source_parameter_list/the_end.json` : la source est
    /// fixée par `dimension/the_end.json`, `biome_source: minecraft:the_end`) ;
    /// les autres presets lisent le fichier multi-noise.
    pub fn load(root: &Path, preset_file: &str, registry: &BiomeRegistry) -> Result<Self, String> {
        if preset_file == "the_end" {
            return Ok(BiomeSource::TheEnd(TheEndBiomeSource::create(registry)?));
        }
        Ok(BiomeSource::MultiNoise(
            MultiNoiseBiomeSource::from_data_root(root, preset_file, registry)?,
        ))
    }

    /// `new FixedBiomeSource(holder)` : source à biome unique.
    pub fn fixed_biome(biome: BiomeId) -> Self {
        BiomeSource::Fixed(FixedBiomeSource::new(biome))
    }

    /// Biomes distincts référencés par la source (`BiomeSource.possibleBiomes`).
    pub fn possible_biomes(&self) -> Vec<BiomeId> {
        match self {
            BiomeSource::MultiNoise(source) => source.possible_biomes(),
            BiomeSource::Fixed(source) => source.possible_biomes(),
            BiomeSource::TheEnd(source) => source.possible_biomes(),
        }
    }

    /// `BiomeSource.getNoiseBiome(quartX, quartY, quartZ, sampler)` pour les
    /// sources sans paramètres propres (End et Fixed) ; `None` pour MultiNoise
    /// qui exige l'échantillon climatique.
    pub fn get_noise_biome(
        &self,
        quart_x: i32,
        quart_y: i32,
        quart_z: i32,
        erosion: &DfRef,
    ) -> Option<BiomeId> {
        match self {
            BiomeSource::Fixed(source) => Some(source.get_noise_biome(quart_x, quart_y, quart_z)),
            BiomeSource::TheEnd(source) => {
                Some(source.get_noise_biome(quart_x, quart_y, quart_z, erosion))
            }
            BiomeSource::MultiNoise(_) => None,
        }
    }

    /// La source multi-noise, si c'en est une (`None` pour Fixed/End).
    pub fn multi_noise(&self) -> Option<&MultiNoiseBiomeSource> {
        match self {
            BiomeSource::MultiNoise(source) => Some(source),
            BiomeSource::Fixed(_) | BiomeSource::TheEnd(_) => None,
        }
    }

    /// La source à biome unique, si c'en est une.
    pub fn fixed(&self) -> Option<&FixedBiomeSource> {
        match self {
            BiomeSource::Fixed(source) => Some(source),
            BiomeSource::MultiNoise(_) | BiomeSource::TheEnd(_) => None,
        }
    }

    /// La source de l'End, si c'en est une (`None` sinon).
    pub fn the_end(&self) -> Option<&TheEndBiomeSource> {
        match self {
            BiomeSource::TheEnd(source) => Some(source),
            BiomeSource::MultiNoise(_) | BiomeSource::Fixed(_) => None,
        }
    }

    /// Étiquette de cache (deux sources de même graine mais de type/biome
    /// différent ne doivent pas partager les caches de biomes).
    pub fn cache_tag(&self) -> u16 {
        match self {
            BiomeSource::MultiNoise(_) => 0,
            BiomeSource::TheEnd(_) => 1,
            BiomeSource::Fixed(source) => 2u16.saturating_add(source.biome.0),
        }
    }
}

/// `MultiNoiseBiomeSource` (preset `minecraft:overworld`).
pub struct MultiNoiseBiomeSource {
    pub parameters: ParameterList<BiomeId>,
}

impl MultiNoiseBiomeSource {
    /// `BiomeSource.possibleBiomes()` : biomes distincts référencés par la liste
    /// de paramètres (`FeatureSorter.buildFeaturesPerStep` les parcourt).
    pub fn possible_biomes(&self) -> Vec<BiomeId> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for (_, id) in self.parameters.values() {
            if seen.insert(id.0) {
                out.push(*id);
            }
        }
        out
    }

    /// Charge `multi_noise_biome_source_parameter_list/<preset>.json` et
    /// construit la source. Le fichier ne contient qu'un `preset` en 1.20.1
    /// (la liste réelle vient d'`OverworldBiomeBuilder`) ; une liste directe
    /// (`"biomes"`) reste acceptée pour les datapacks.
    pub fn from_data_root(
        root: &Path,
        preset_file: &str,
        registry: &BiomeRegistry,
    ) -> Result<Self, String> {
        let path = root
            .join("multi_noise_biome_source_parameter_list")
            .join(format!("{}.json", preset_file));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;

        if let Some(biomes) = json.get("biomes").and_then(|v| v.as_array()) {
            let mut values = Vec::with_capacity(biomes.len());
            for entry in biomes {
                let params = entry
                    .get("parameters")
                    .ok_or_else(|| format!("{}: entrée sans parameters", path.display()))?;
                let point = parse_parameter_point(params)?;
                let biome_key = entry
                    .get("biome")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| format!("{}: entrée sans biome", path.display()))?;
                let id = registry
                    .id(biome_key)
                    .ok_or_else(|| format!("{}: biome inconnu {}", path.display(), biome_key))?;
                values.push((point, id));
            }
            return Ok(Self {
                parameters: ParameterList::new(values),
            });
        }

        let preset = json
            .get("preset")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("{}: ni \"biomes\" ni \"preset\"", path.display()))?;
        match preset {
            "minecraft:overworld" => {
                let mut builder = OverworldBiomeBuilder::new();
                builder.add_biomes();
                let mut values = Vec::with_capacity(builder.out.len());
                for (point, key) in builder.entries() {
                    let id = registry
                        .id(key)
                        .ok_or_else(|| format!("biome du preset absent du registre : {}", key))?;
                    values.push((*point, id));
                }
                Ok(Self {
                    parameters: ParameterList::new(values),
                })
            }
            // `MultiNoiseBiomeSourceParameterList.Preset.NETHER` (1.20.1) :
            // cinq points `Climate.parameters(temperature, humidity,
            // continentalness, erosion, depth, weirdness, offset)`, tous les
            // autres paramètres à 0. L'ordre de `List.of` de Java est conservé.
            "minecraft:nether" => {
                let point = |temperature: f32,
                             humidity: f32,
                             weirdness: f32,
                             offset: f32|
                 -> ParameterPoint {
                    ParameterPoint::parameters(
                        Parameter::point(temperature),
                        Parameter::point(humidity),
                        Parameter::point(0.0),
                        Parameter::point(0.0),
                        Parameter::point(0.0),
                        Parameter::point(weirdness),
                        offset,
                    )
                };
                let entries: [(&str, ParameterPoint); 5] = [
                    ("minecraft:nether_wastes", point(0.0, 0.0, 0.0, 0.0)),
                    ("minecraft:soul_sand_valley", point(0.0, -0.5, 0.0, 0.0)),
                    ("minecraft:crimson_forest", point(0.4, 0.0, 0.0, 0.0)),
                    ("minecraft:warped_forest", point(0.0, 0.5, 0.0, 0.375)),
                    ("minecraft:basalt_deltas", point(-0.5, 0.0, 0.0, 0.175)),
                ];
                let mut values = Vec::with_capacity(entries.len());
                for (key, point) in entries {
                    let id = registry
                        .id(key)
                        .ok_or_else(|| format!("biome du preset absent du registre : {}", key))?;
                    values.push((point, id));
                }
                Ok(Self {
                    parameters: ParameterList::new(values),
                })
            }
            other => Err(format!("preset de biomes non supporté : {}", other)),
        }
    }

    /// `MultiNoiseBiomeSource.getNoiseBiome(TargetPoint)`.
    pub fn biome_at(&self, target: &TargetPoint) -> BiomeId {
        *self.parameters.find_value(target)
    }

    /// Référence par force brute (tests).
    pub fn biome_at_brute_force(&self, target: &TargetPoint) -> BiomeId {
        *self.parameters.find_value_brute_force(target)
    }
}

/// Parse un `Climate.ParameterPoint` JSON (clés `temperature`, `humidity`, …).
pub fn parse_parameter_point(json: &Value) -> Result<ParameterPoint, String> {
    let param = |name: &str| -> Result<Parameter, String> {
        let v = json
            .get(name)
            .ok_or_else(|| format!("parameters: champ {:?} manquant", name))?;
        match v {
            Value::Array(a) if a.len() == 2 => {
                let min = a[0].as_f64().ok_or("min non numérique")? as f32;
                let max = a[1].as_f64().ok_or("max non numérique")? as f32;
                Ok(Parameter::span(min, max))
            }
            Value::Number(n) => {
                let v = n.as_f64().ok_or("paramètre non numérique")? as f32;
                Ok(Parameter::point(v))
            }
            other => Err(format!("paramètre {:?} invalide : {}", name, other)),
        }
    };
    let offset = json.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    Ok(ParameterPoint::parameters(
        param("temperature")?,
        param("humidity")?,
        param("continentalness")?,
        param("erosion")?,
        param("depth")?,
        param("weirdness")?,
        offset,
    ))
}

/// `Climate.Sampler` : échantillonne les 6 paramètres climatiques du routeur.
pub struct ClimateSampler {
    pub temperature: DfRef,
    pub humidity: DfRef,
    pub continentalness: DfRef,
    pub erosion: DfRef,
    pub depth: DfRef,
    pub weirdness: DfRef,
}

impl ClimateSampler {
    /// `Climate.Sampler.sample(quartX, quartY, quartZ)` : convertit en blocs
    /// (`QuartPos.toBlock`) puis évalue les 6 champs du routeur.
    pub fn sample(&self, quart_x: i32, quart_y: i32, quart_z: i32) -> TargetPoint {
        let p = Point {
            x: quart_x << 2,
            y: quart_y << 2,
            z: quart_z << 2,
        };
        target(
            self.temperature.compute(p) as f32,
            self.humidity.compute(p) as f32,
            self.continentalness.compute(p) as f32,
            self.erosion.compute(p) as f32,
            self.depth.compute(p) as f32,
            self.weirdness.compute(p) as f32,
        )
    }

    /// `Climate.Sampler.findSpawnPosition` : `Climate.findSpawnPosition(spawnTarget, this)`.
    pub fn find_spawn_position(&self, spawn_target: &[ParameterPoint]) -> (i32, i32) {
        if spawn_target.is_empty() {
            return (0, 0);
        }
        SpawnFinder::run(spawn_target, self).location
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Climate.SpawnFinder
// ─────────────────────────────────────────────────────────────────────────────

/// `Climate.SpawnFinder.Result`.
#[derive(Clone, Copy, Debug)]
struct SpawnResult {
    location: (i32, i32),
    fitness: i64,
}

/// `Climate.SpawnFinder` : recherche radiale (2048/512 puis 512/32) du point de
/// `spawn_target` le moins « coûteux ».
struct SpawnFinder;

impl SpawnFinder {
    fn run(target: &[ParameterPoint], sampler: &ClimateSampler) -> SpawnResult {
        let mut result = Self::position_and_fitness(target, sampler, 0, 0);
        Self::radial_search(target, sampler, 2048.0, 512.0, &mut result);
        Self::radial_search(target, sampler, 512.0, 32.0, &mut result);
        result
    }

    /// `SpawnFinder.radialSearch` (f32 comme Java).
    fn radial_search(
        target: &[ParameterPoint],
        sampler: &ClimateSampler,
        range: f32,
        step: f32,
        result: &mut SpawnResult,
    ) {
        let mut f = 0.0f32;
        let mut f1 = step;
        let (base_x, base_z) = result.location;
        while f1 <= range {
            let i = base_x + ((f as f64).sin() * f1 as f64) as i32;
            let j = base_z + ((f as f64).cos() * f1 as f64) as i32;
            let candidate = Self::position_and_fitness(target, sampler, i, j);
            if candidate.fitness < result.fitness {
                *result = candidate;
            }
            f += step / f1;
            if (f as f64) > std::f64::consts::PI * 2.0 {
                f = 0.0;
                f1 += step;
            }
        }
    }

    /// `SpawnFinder.getSpawnPositionAndFitness`.
    fn position_and_fitness(
        target: &[ParameterPoint],
        sampler: &ClimateSampler,
        x: i32,
        z: i32,
    ) -> SpawnResult {
        let d0 = 2500.0f64 * 2500.0f64; // Mth.square(2500.0)
        let sq = |v: i32| -> i64 { (v as i64).wrapping_mul(v as i64) };
        let dist = (sq(x).wrapping_add(sq(z)) as f64 / d0).powf(2.0);
        // (long)((double)Mth.square(10000.0F) * Math.pow(...))
        let j = ((10000.0f32 * 10000.0f32) as f64 * dist) as i64;
        let t = sampler.sample(x >> 2, 0, z >> 2);
        let t1 = TargetPoint {
            temperature: t.temperature,
            humidity: t.humidity,
            continentalness: t.continentalness,
            erosion: t.erosion,
            depth: 0,
            weirdness: t.weirdness,
        };
        let mut k = i64::MAX;
        for point in target {
            k = k.min(point.fitness(&t1));
        }
        SpawnResult {
            location: (x, z),
            fitness: j + k,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::rng::Rng;

    /// `FixedBiomeSource` : toutes les requêtes renvoient le biome unique ;
    /// `findBiomeHorizontal` suit la surcharge Java (deux `nextInt(2*radius+1)`
    /// si le prédicat accepte le biome et `findClosest = false`, aucun tirage
    /// sinon ou si `findClosest = true`).
    #[test]
    fn fixed_biome_source_matches_vanilla_overrides() {
        assert!(crate::minecraft_data::init());
        let registry = biome_registry().expect("registre des biomes");
        let desert = registry.id("minecraft:desert").expect("desert");
        let source = FixedBiomeSource::new(desert);
        assert_eq!(source.possible_biomes(), vec![desert]);
        assert_eq!(source.get_biomes_within(), vec![desert]);
        for (qx, qy, qz) in [(0, 0, 0), (123, -7, 456), (-9999, 90, 3)] {
            assert_eq!(source.get_noise_biome(qx, qy, qz), desert);
        }
        assert_eq!(source.biome_at(8, 64, -9), desert);
        assert_eq!(
            source.find_closest_biome_3d((10, 20, 30), |b| b == desert),
            Some((10, 20, 30))
        );
        assert_eq!(
            source.find_closest_biome_3d((10, 20, 30), |b| b != desert),
            None
        );

        // `findClosest = false` : point dans `x/z ± radius` tiré sur le RNG.
        let mut rng = Rng::legacy_seed(42);
        let mut oracle = Rng::legacy_seed(42);
        let dx = oracle.next_int_bounded(112 * 2 + 1);
        let dz = oracle.next_int_bounded(112 * 2 + 1);
        assert_eq!(
            source.find_biome_horizontal(100, 5, -50, 112, |b| b == desert, &mut rng, false),
            Some((100 - 112 + dx, 5, -50 - 112 + dz))
        );
        assert_eq!(rng.next_long(), oracle.next_long());

        // Prédicat faux : `None`, aucun tirage.
        let mut rng = Rng::legacy_seed(7);
        let mut oracle = Rng::legacy_seed(7);
        assert_eq!(
            source.find_biome_horizontal(1, 2, 3, 112, |b| b != desert, &mut rng, false),
            None
        );
        assert_eq!(rng.next_long(), oracle.next_long());

        // `findClosest = true` : centre direct, aucun tirage.
        let mut rng = Rng::legacy_seed(7);
        let mut oracle = Rng::legacy_seed(7);
        assert_eq!(
            source.find_biome_horizontal(1, 2, 3, 112, |b| b == desert, &mut rng, true),
            Some((1, 2, 3))
        );
        assert_eq!(rng.next_long(), oracle.next_long());

        let bs = BiomeSource::fixed_biome(desert);
        assert_eq!(bs.possible_biomes(), vec![desert]);
        assert_eq!(bs.fixed().map(|s| s.biome), Some(desert));
        assert_eq!(bs.cache_tag(), 2 + desert.0);
        assert!(bs.multi_noise().is_none() && bs.the_end().is_none());
    }

    /// Musiques de biome (`Biome.getBackgroundMusic`) et tag
    /// `#minecraft:plays_underwater_music` (océans + rivières).
    #[test]
    fn musique_de_biome_et_tag_sous_marin() {
        let reg = biome_registry().expect("registre des biomes");
        let id = |key: &str| reg.id(key).unwrap_or_else(|| panic!("biome {key}"));
        assert_eq!(
            background_music_event(id("minecraft:badlands")),
            Some("music.overworld.badlands")
        );
        assert_eq!(
            background_music_event(id("minecraft:eroded_badlands")),
            Some("music.overworld.badlands")
        );
        assert_eq!(
            background_music_event(id("minecraft:crimson_forest")),
            Some("music.nether.crimson_forest")
        );
        assert_eq!(background_music_event(id("minecraft:plains")), None);
        assert!(plays_underwater_music(id("minecraft:ocean")));
        assert!(plays_underwater_music(id("minecraft:warm_ocean")));
        assert!(plays_underwater_music(id("minecraft:deep_frozen_ocean")));
        assert!(plays_underwater_music(id("minecraft:river")));
        assert!(plays_underwater_music(id("minecraft:frozen_river")));
        assert!(!plays_underwater_music(id("minecraft:plains")));
        assert!(!plays_underwater_music(id("minecraft:swamp")));
        assert!(!plays_underwater_music(id("minecraft:desert")));
    }

    /// `BiomeSpecialEffects.ambientParticleSettings` (`effects.particle`) :
    /// types et probabilités Vanilla des quatre biomes du Nether.
    #[test]
    fn particules_ambiance_des_biomes_vanilla() {
        let reg = biome_registry().expect("registre des biomes");
        let id = |key: &str| reg.id(key).unwrap_or_else(|| panic!("biome {key}"));
        let settings = |key: &str| {
            biome(id(key))
                .and_then(|b| b.effects.ambient_particle.clone())
                .unwrap_or_else(|| panic!("particule d'ambiance {key}"))
        };
        let ash = settings("minecraft:soul_sand_valley");
        assert_eq!(ash.option, "ash");
        assert!((ash.probability - 0.00625).abs() < 1e-6);
        let white = settings("minecraft:basalt_deltas");
        assert_eq!(white.option, "white_ash");
        assert!((white.probability - 0.118093334).abs() < 1e-6);
        let crimson = settings("minecraft:crimson_forest");
        assert_eq!(crimson.option, "crimson_spore");
        assert!((crimson.probability - 0.025).abs() < 1e-6);
        let warped = settings("minecraft:warped_forest");
        assert_eq!(warped.option, "warped_spore");
        assert!((warped.probability - 0.01428).abs() < 1e-6);
        // `canSpawn` : `roll <= probability` (bord inclus).
        assert!(crimson.can_spawn(0.02));
        assert!(!crimson.can_spawn(0.03));
        assert!(crimson.can_spawn(0.025));
        // Biome sans particule d'ambiance.
        assert!(biome(id("minecraft:plains"))
            .unwrap()
            .effects
            .ambient_particle
            .is_none());
    }

}
