//! Moteur de décoration Vanilla 1.20.1 (`ChunkStatus.FEATURES`) :
//! `PlacedFeature`/`ConfiguredFeature`, `FeatureSorter` (ordre global par
//! étape), `PlacementModifier` et `WorldGenRegion` local.
//!
//! ## Ordre et aléa (fidèles à Vanilla)
//!
//! 1. `ChunkGenerator.applyBiomeDecoration` : `worldgenrandom.setDecorationSeed(
//!    levelSeed, minX, minZ)` → graine de décoration du chunk.
//! 2. `FeatureSorter.buildFeaturesPerStep(biomes)` : liste **globale** par étape
//!    (tri topologique des ordres par biome), l'index `l1` d'une feature dans
//!    cette liste entre dans la graine (`setFeatureSeed(seed, l1, k)` →
//!    `decorationSeed + l1 + 10000*k`) : c'est cet ordre qui est porté ici.
//! 3. Les biomes présents dans la région 3×3 sont échantillonnés sur les
//!    4×4×96 cellules quart de chacun des 9 chunks (`region_biomes`, comme
//!    `LevelChunkSection.getBiomes().getAll` de `applyBiomeDecoration`, avec
//!    cache partagé `biome_quart_column`) ; seuls les indices des features de
//!    ces biomes sont tirés, dans l'ordre croissant (comme Java `intset`).
//! 4. `placeWithBiomeCheck` : la chaîne de modifiers est évaluée **paresseusement**
//!    (récursion, un tirage de RNG par élément produit) puis la feature est
//!    posée aux positions finales.
//!
//! ## WorldGenRegion local
//!
//! Vanilla écrit dans les chunks voisins via le `WorldGenRegion` (rayon 1 :
//! 3×3 chunks). Ici, la région verrouille les 9 chunks (déjà générés jusqu'à
//! CARVERS) pendant la décoration du chunk central : les features à cheval
//! écrivent dans les voisins (arbres, feuilles), les lectures hors région
//! renvoient de l'air (documenté). Les heightmaps des 9 chunks sont primées à
//! la demande et mises à jour à chaque écriture, comme `ProtoChunk.setBlockState`.

pub mod corals;
pub mod dripstone;
pub mod end;
pub mod fossil;
pub mod geode;
pub mod iceberg;
pub mod root_system;
pub mod sculk;
pub mod tree;
pub mod types;

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::path::Path;
use std::rc::Rc;
use std::sync::MutexGuard;

use serde_json::Value;

use super::biome::{biome_registry, BiomeId};
use super::block_predicate::{
    parse_block_predicate, parse_state, BlockGetter, BlockPredicate, Dir,
};
use super::carver::CarvingMask;
use super::chunk_gen::{is_leaves_state, HeightmapKind, Heightmaps, OverworldGenerator};
use super::mth;
use super::profile;
use super::rng::Rng;
use super::state_provider::parse_state_provider;
pub use super::state_provider::BlockStateProvider;
use super::tags;
pub use super::value_providers::{FloatProvider, HeightProvider, IntProvider};
use super::value_providers::{
    parse_float_provider, parse_height_provider, parse_int_provider, WorldGenContext,
};
use crate::world::block::block_of_state;
use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Z};
use crate::world::world::{ChunkHasher, PosMap};

/// Table `String → V` à hachage rapide (`ChunkHasher`) pour les caches du
/// registre de features, consultés à la pose de chaque feature et au chargement.
type FastStringMap<V> = HashMap<String, V, BuildHasherDefault<ChunkHasher>>;

/// Position absolue (bloc).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Pos {
    pub fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.z + dz)
    }

    pub fn above(self, dy: i32) -> Self {
        self.offset(0, dy, 0)
    }

    pub fn below(self) -> Self {
        self.offset(0, -1, 0)
    }

    pub fn chunk(self) -> (i32, i32) {
        (self.x >> 4, self.z >> 4)
    }
}

/// Nombre d'étapes de décoration (`GenerationStep.Decoration` 1.20.1).
pub const DECORATION_STEPS: usize = 11;

/// Identifiant **global** d'une feature : `(étape, index dans l'étape)`.
///
/// `BiomeGenerationSettings.hasFeature` de Vanilla teste l'identité de la
/// `PlacedFeature`, pas un index nu : un index d'étape ne doit jamais être
/// comparé à la liste d'une autre étape (sinon `biome_has_feature` renvoie des
/// faux positifs quand un même numéro existe dans une autre étape du biome).
pub const FEATURE_UID_STRIDE: usize = 1 << 20;

/// `(step, index)` → identifiant unique inter-étapes.
pub fn feature_uid(step: usize, index: usize) -> usize {
    step * FEATURE_UID_STRIDE + index
}

/// `GenerationStep.Decoration` (ordre Vanilla, utilisé par FeatureSorter).
pub const STEP_NAMES: [&str; DECORATION_STEPS] = [
    "raw_generation",
    "lakes",
    "local_modifications",
    "underground_structures",
    "surface_structures",
    "strongholds",
    "underground_ores",
    "underground_decoration",
    "fluid_springs",
    "vegetal_decoration",
    "top_layer_modification",
];

// ─────────────────────────────────────────────────────────────────────────────
// PlacementModifier
// ─────────────────────────────────────────────────────────────────────────────

/// `PlacementModifier` (les 15 types des biomes de l'overworld + `unsupported`).
#[derive(Clone, Debug)]
pub enum PlacementModifier {
    /// `CountPlacement` (RepeatingPlacement).
    Count(IntProvider),
    /// `RarityFilter` : `nextFloat() < 1/chance`.
    RarityFilter(i32),
    /// `InSquarePlacement` : `nextInt(16)` en x et z.
    InSquare,
    /// `HeightmapPlacement` : y = hauteur du heightmap (si > min).
    Heightmap(HeightmapKind),
    /// `HeightRangePlacement`.
    HeightRange(HeightProvider),
    /// `BiomeFilter` : la feature doit appartenir au biome de la position.
    Biome,
    /// `BlockPredicateFilter`.
    BlockPredicateFilter(BlockPredicate),
    /// `RandomOffsetPlacement`.
    RandomOffset { xz: IntProvider, y: IntProvider },
    /// `CarvingMaskPlacement` : positions marquées du masque de carving.
    CarvingMask,
    /// `EnvironmentScanPlacement` (recherche verticale).
    EnvironmentScan {
        direction: Dir,
        target: BlockPredicate,
        allowed: BlockPredicate,
        max_steps: i32,
    },
    /// `SurfaceWaterDepthFilter`.
    SurfaceWaterDepthFilter(i32),
    /// `SurfaceRelativeThresholdFilter`.
    SurfaceRelativeThresholdFilter {
        heightmap: HeightmapKind,
        min: i32,
        max: i32,
    },
    /// `NoiseBasedCountPlacement`.
    NoiseBasedCount {
        noise_to_count_ratio: i32,
        noise_factor: f64,
        noise_offset: f64,
    },
    /// `NoiseThresholdCountPlacement`.
    NoiseThresholdCount {
        noise_level: f64,
        below_noise: i32,
        above_noise: i32,
    },
    /// `CountOnEveryLayerPlacement`.
    CountOnEveryLayer(IntProvider),
    /// Modifier inconnu (les 15 modifiers des biomes 1.20.1 sont portés ;
    /// un type de datapack inconnu est ignoré à l'évaluation).
    Unsupported(String),
}

impl PlacementModifier {
    fn parse(json: &Value) -> Result<Self, String> {
        let obj = json.as_object().ok_or("placement : objet attendu")?;
        let ty = obj
            .get("type")
            .and_then(|t| t.as_str())
            .ok_or("placement sans type")?;
        let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
        Self::parse_kind(short, obj).map_err(|e| format!("placement {short} : {e}"))
    }

    fn parse_kind(short: &str, obj: &serde_json::Map<String, Value>) -> Result<Self, String> {
        Ok(match short {
            "count" => PlacementModifier::Count(parse_int_provider(
                obj.get("count").ok_or("count sans valeur")?,
            )?),
            "rarity_filter" => PlacementModifier::RarityFilter(
                obj.get("chance").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
            ),
            "in_square" => PlacementModifier::InSquare,
            "heightmap" => PlacementModifier::Heightmap(parse_heightmap_kind(
                obj.get("heightmap")
                    .and_then(|v| v.as_str())
                    .unwrap_or("WORLD_SURFACE_WG"),
            )),
            "height_range" => PlacementModifier::HeightRange(parse_height_provider(
                obj.get("height").ok_or("height_range sans height")?,
            )?),
            "biome" => PlacementModifier::Biome,
            "block_predicate_filter" => PlacementModifier::BlockPredicateFilter(
                parse_block_predicate(obj.get("predicate").ok_or("sans predicate")?)?,
            ),
            "random_offset" => PlacementModifier::RandomOffset {
                xz: parse_int_provider(obj.get("xz_spread").ok_or("random_offset sans xz")?)?,
                y: parse_int_provider(obj.get("y_spread").ok_or("random_offset sans y")?)?,
            },
            "carving_mask" => PlacementModifier::CarvingMask,
            "environment_scan" => PlacementModifier::EnvironmentScan {
                direction: Dir::parse(
                    obj.get("direction_of_search")
                        .and_then(|v| v.as_str())
                        .unwrap_or("down"),
                ),
                target: parse_block_predicate(
                    obj.get("target_condition")
                        .ok_or("environment_scan sans target")?,
                )?,
                allowed: match obj.get("allowed_search_condition") {
                    Some(v) => parse_block_predicate(v)?,
                    None => BlockPredicate::True,
                },
                max_steps: obj.get("max_steps").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
            },
            "surface_water_depth_filter" => PlacementModifier::SurfaceWaterDepthFilter(
                obj.get("max_water_depth")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
            ),
            "surface_relative_threshold_filter" => {
                PlacementModifier::SurfaceRelativeThresholdFilter {
                    heightmap: parse_heightmap_kind(
                        obj.get("heightmap")
                            .and_then(|v| v.as_str())
                            .unwrap_or("OCEAN_FLOOR_WG"),
                    ),
                    min: obj
                        .get("min_inclusive")
                        .and_then(|v| v.as_i64())
                        .map(|v| v as i32)
                        .unwrap_or(i32::MIN),
                    max: obj
                        .get("max_inclusive")
                        .and_then(|v| v.as_i64())
                        .map(|v| v as i32)
                        .unwrap_or(i32::MAX),
                }
            }
            "noise_based_count" => PlacementModifier::NoiseBasedCount {
                noise_to_count_ratio: obj
                    .get("noise_to_count_ratio")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
                noise_factor: obj
                    .get("noise_factor")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0),
                noise_offset: obj
                    .get("noise_offset")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
            },
            "noise_threshold_count" => PlacementModifier::NoiseThresholdCount {
                noise_level: obj
                    .get("noise_level")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
                below_noise: obj.get("below_noise").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                above_noise: obj.get("above_noise").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            },
            "count_on_every_layer" => PlacementModifier::CountOnEveryLayer(parse_int_provider(
                obj.get("count").ok_or("count_on_every_layer sans count")?,
            )?),
            other => PlacementModifier::Unsupported(other.to_string()),
        })
    }
}

/// `Heightmap.Types` JSON (`WORLD_SURFACE_WG`, `OCEAN_FLOOR`, …).
fn parse_heightmap_kind(name: &str) -> HeightmapKind {
    match name {
        "WORLD_SURFACE_WG" => HeightmapKind::WorldSurfaceWg,
        "OCEAN_FLOOR_WG" => HeightmapKind::OceanFloorWg,
        "WORLD_SURFACE" => HeightmapKind::WorldSurface,
        "OCEAN_FLOOR" => HeightmapKind::OceanFloor,
        "MOTION_BLOCKING_NO_LEAVES" => HeightmapKind::MotionBlockingNoLeaves,
        _ => HeightmapKind::MotionBlocking,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Configurations de features (types portés)
// ─────────────────────────────────────────────────────────────────────────────

/// `RuleTest` (`OreConfiguration.TargetBlockState.target`).
#[derive(Clone, Debug)]
pub enum RuleTest {
    AlwaysTrue,
    BlockMatch(u16),
    TagMatch(Vec<u16>),
    RandomBlockMatch(u16, f32),
}

impl RuleTest {
    fn parse(json: &Value) -> Result<Self, String> {
        let obj = json.as_object().ok_or("rule test : objet attendu")?;
        let ty = obj
            .get("predicate_type")
            .or_else(|| obj.get("type"))
            .and_then(|t| t.as_str())
            .ok_or("rule test sans type")?;
        let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
        Ok(match short {
            "always_true" => RuleTest::AlwaysTrue,
            "block_match" => RuleTest::BlockMatch(super::block_predicate::resolve_block_name(
                obj.get("block")
                    .and_then(|v| v.as_str())
                    .ok_or("block_match sans block")?,
            )?),
            "tag_match" => RuleTest::TagMatch(tags::tag_blocks(
                obj.get("tag")
                    .and_then(|v| v.as_str())
                    .ok_or("tag_match sans tag")?,
            )),
            "random_block_match" => RuleTest::RandomBlockMatch(
                super::block_predicate::resolve_block_name(
                    obj.get("block")
                        .and_then(|v| v.as_str())
                        .ok_or("random_block_match sans block")?,
                )?,
                obj.get("probability")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32,
            ),
            other => return Err(format!("RuleTest inconnu : {other}")),
        })
    }

    /// `RuleTest.test(state, random)`.
    fn test(&self, state: u16, rng: &mut Rng) -> bool {
        let block = block_of_state(state);
        match self {
            RuleTest::AlwaysTrue => true,
            RuleTest::BlockMatch(id) => block == *id,
            RuleTest::TagMatch(ids) => ids.contains(&block),
            RuleTest::RandomBlockMatch(id, probability) => {
                block == *id && rng.next_float() < *probability
            }
        }
    }
}

/// `OreConfiguration` (porté pour `ore` et `scattered_ore`).
#[derive(Clone, Debug)]
pub struct OreConfig {
    pub size: i32,
    pub discard_chance_on_air_exposure: f32,
    pub targets: Vec<(RuleTest, u16)>,
}

/// `RandomPatchConfiguration` (`random_patch`, `flower`, `no_bonemeal_flower`).
#[derive(Clone, Debug)]
pub struct RandomPatchConfig {
    pub tries: i32,
    pub xz_spread: i32,
    pub y_spread: i32,
    pub feature: InlineFeature,
}

/// `SimpleBlockConfiguration`.
#[derive(Clone, Debug)]
pub struct SimpleBlockConfig {
    pub to_place: BlockStateProvider,
}

/// `BlockColumnConfiguration`.
#[derive(Clone, Debug)]
pub struct BlockColumnConfig {
    pub layers: Vec<(IntProvider, BlockStateProvider)>,
    pub direction: Dir,
    pub allowed_placement: BlockPredicate,
    pub prioritize_tip: bool,
}

/// `BlockPileConfiguration`.
#[derive(Clone, Debug)]
pub struct BlockPileConfig {
    pub state_provider: BlockStateProvider,
}

/// `LakeFeature.Configuration`.
#[derive(Clone, Debug)]
pub struct LakeConfig {
    pub fluid: BlockStateProvider,
    pub barrier: BlockStateProvider,
}

/// `DiskConfiguration`.
#[derive(Clone, Debug)]
pub struct DiskConfig {
    pub state_provider: BlockStateProvider,
    pub radius: IntProvider,
    pub half_height: i32,
    pub target: BlockPredicate,
}

/// `SpringConfiguration`.
#[derive(Clone, Debug)]
pub struct SpringConfig {
    pub state: u16,
    pub requires_block_below: bool,
    pub rock_count: i32,
    pub hole_count: i32,
    pub valid_blocks: Vec<u16>,
}

/// `HugeMushroomFeatureConfiguration`.
#[derive(Clone, Debug)]
pub struct HugeMushroomConfig {
    pub cap_provider: BlockStateProvider,
    pub stem_provider: BlockStateProvider,
    pub foliage_radius: i32,
}

/// `UnderwaterMagmaConfiguration`.
#[derive(Clone, Debug)]
pub struct UnderwaterMagmaConfig {
    pub floor_search_range: i32,
    pub placement_radius: i32,
    pub placement_probability: f32,
}

/// `MultifaceGrowthConfiguration`.
#[derive(Clone, Debug)]
pub struct MultifaceGrowthConfig {
    pub block: u16,
    pub search_range: i32,
    pub can_place_on_floor: bool,
    pub can_place_on_ceiling: bool,
    pub can_place_on_wall: bool,
    pub can_be_placed_on: Vec<u16>,
    pub can_place_on: Vec<BlockPredicate>,
    /// `MultifaceGrowthConfiguration.chanceOfSpreading`.
    pub chance_of_spreading: f32,
}

/// `VegetationPatchConfiguration` (`vegetation_patch`,
/// `waterlogged_vegetation_patch` : mousse des lush caves, vasques d'argile).
#[derive(Clone, Debug)]
pub struct VegetationPatchConfig {
    /// `surface` : `Dir::Up` pour `ceiling`, `Dir::Down` pour `floor`
    /// (`CaveSurface.CEILING.getDirection() == UP`).
    pub surface: Dir,
    pub depth: IntProvider,
    pub extra_bottom_block_chance: f32,
    pub vertical_range: i32,
    pub vegetation_chance: f32,
    pub xz_radius: IntProvider,
    pub extra_edge_column_chance: f32,
    pub ground_state: BlockStateProvider,
    /// Blocs de `#replaceable` (tag résolu).
    pub replaceable: Vec<u16>,
    pub vegetation_feature: InlineFeature,
    /// `waterlogged_vegetation_patch`.
    pub waterlogged: bool,
}

/// `RandomFeatureConfiguration` (entrée inline).
#[derive(Clone, Debug)]
pub struct RandomSelectorConfig {
    pub default: InlineFeature,
    pub features: Vec<(f32, InlineFeature)>,
}

// ─────────────────────── Configurations du Nether (P7) ──────────────────────

/// `HugeFungusConfiguration` (crimson/warped fungus).
#[derive(Clone, Debug)]
pub struct HugeFungusConfig {
    pub valid_base_state: u16,
    pub stem_state: u16,
    pub hat_state: u16,
    pub decor_state: u16,
    pub replaceable_blocks: BlockPredicate,
    pub planted: bool,
}

/// `NetherForestVegetationConfig` (racines, pousses, champignons miniatures).
#[derive(Clone, Debug)]
pub struct NetherForestVegetationConfig {
    pub spread_width: i32,
    pub spread_height: i32,
    pub state_provider: BlockStateProvider,
}

/// `TwistingVinesConfig` (lianes torsadées).
#[derive(Clone, Debug)]
pub struct TwistingVinesConfig {
    pub spread_width: i32,
    pub spread_height: i32,
    pub max_height: i32,
}

/// `ColumnFeatureConfiguration` (`basalt_columns` : hauteur + portée).
#[derive(Clone, Debug)]
pub struct ColumnConfig {
    pub height: IntProvider,
    pub reach: IntProvider,
}

/// `DeltaFeatureConfiguration` (`delta_feature` : lave + anneau de magma).
#[derive(Clone, Debug)]
pub struct DeltaConfig {
    pub contents: u16,
    pub rim: u16,
    pub size: IntProvider,
    pub rim_size: IntProvider,
}

/// `ReplaceSphereConfiguration` (`netherrack_replace_blobs`).
#[derive(Clone, Debug)]
pub struct ReplaceSphereConfig {
    pub target: u16,
    pub state: u16,
    pub radius: IntProvider,
}

/// `GeodeLayerConfig` (`geode.blocks`).
#[derive(Clone, Debug)]
pub struct GeodeBlockSettings {
    pub filling_provider: BlockStateProvider,
    pub inner_layer_provider: BlockStateProvider,
    pub alternate_inner_layer_provider: BlockStateProvider,
    pub middle_layer_provider: BlockStateProvider,
    pub outer_layer_provider: BlockStateProvider,
    pub inner_placements: Vec<u16>,
    pub cannot_replace: Vec<u16>,
    pub invalid_blocks: Vec<u16>,
}

/// `GeodeLayerThicknessConfig` (`geode.layers`).
#[derive(Clone, Debug)]
pub struct GeodeLayerSettings {
    pub filling: f64,
    pub inner_layer: f64,
    pub middle_layer: f64,
    pub outer_layer: f64,
}

/// `GeodeCrackConfig` (`geode.crack`).
#[derive(Clone, Debug)]
pub struct GeodeCrackSettings {
    pub generate_crack_chance: f64,
    pub base_crack_size: f64,
    pub crack_point_offset: i32,
}

/// `GeodeFeatureConfig` (`amethyst_geode`).
#[derive(Clone, Debug)]
pub struct GeodeConfig {
    pub blocks: GeodeBlockSettings,
    pub layers: GeodeLayerSettings,
    pub crack: GeodeCrackSettings,
    pub use_potential_placements_chance: f64,
    pub use_alternate_layer0_chance: f64,
    pub placements_require_layer0_alternate: bool,
    pub outer_wall_distance: IntProvider,
    pub distribution_points: IntProvider,
    pub point_offset: IntProvider,
    pub min_gen_offset: i32,
    pub max_gen_offset: i32,
    pub noise_multiplier: f64,
    pub invalid_blocks_threshold: i32,
}

/// `DripstoneClusterFeatureConfig` (`dripstone_cluster`).
#[derive(Clone, Debug)]
pub struct DripstoneClusterConfig {
    pub floor_to_ceiling_search_range: i32,
    pub height: IntProvider,
    pub wetness: FloatProvider,
    pub density: FloatProvider,
    pub radius: IntProvider,
    pub dripstone_block_layer_thickness: IntProvider,
    pub max_distance_from_center_affecting_height_bias: i32,
    pub max_distance_from_center_affecting_chance_of_dripstone_column: i32,
    pub chance_of_dripstone_column_at_max_distance_from_center: f32,
    pub height_deviation: i32,
    pub max_stalagmite_stalactite_height_diff: i32,
}

/// `LargeDripstoneFeatureConfig` (`large_dripstone`).
#[derive(Clone, Debug)]
pub struct LargeDripstoneConfig {
    pub floor_to_ceiling_search_range: i32,
    pub column_radius: IntProvider,
    pub height_scale: FloatProvider,
    pub max_column_radius_to_cave_height_ratio: f32,
    pub stalactite_bluntness: FloatProvider,
    pub stalagmite_bluntness: FloatProvider,
    pub wind_speed: FloatProvider,
    pub min_radius_for_wind: i32,
    pub min_bluntness_for_wind: f32,
}

/// `SmallDripstoneFeatureConfig` (`pointed_dripstone`).
#[derive(Clone, Debug)]
pub struct SmallDripstoneConfig {
    pub chance_of_taller_dripstone: f32,
    pub chance_of_directional_spread: f32,
    pub chance_of_spread_radius2: f32,
    pub chance_of_spread_radius3: f32,
}

/// `SculkPatchFeatureConfig` (`sculk_patch`).
#[derive(Clone, Debug)]
pub struct SculkPatchConfig {
    pub charge_count: i32,
    pub amount_per_charge: i32,
    pub spread_attempts: i32,
    pub growth_rounds: i32,
    pub spread_rounds: i32,
    pub extra_rare_growths: IntProvider,
    pub catalyst_chance: f32,
}

/// `RootSystemFeatureConfig` (`root_system`).
#[derive(Clone, Debug)]
pub struct RootSystemConfig {
    pub feature: InlineFeature,
    pub required_vertical_space_for_tree: i32,
    pub root_radius: i32,
    pub root_replaceable: Vec<u16>,
    pub root_state_provider: BlockStateProvider,
    pub root_placement_attempts: i32,
    pub max_root_column_height: i32,
    pub hanging_root_radius: i32,
    pub hanging_root_vertical_span: i32,
    pub hanging_root_state_provider: BlockStateProvider,
    pub hanging_root_placement_attempts: i32,
    pub allowed_vertical_water_for_tree: i32,
    pub allowed_tree_position: BlockPredicate,
}

/// Une `PlacedFeature` sans filtre de biome (configs inline).
#[derive(Clone, Debug)]
pub struct InlineFeature {
    pub feature: Rc<ConfiguredFeature>,
    pub placement: Vec<PlacementModifier>,
}

/// `ConfiguredFeature` : un variant par type porté.
#[derive(Clone, Debug)]
pub enum ConfiguredFeature {
    NoOp,
    Ore(OreConfig),
    ScatteredOre(OreConfig),
    Tree(Box<tree::TreeConfig>),
    RandomPatch(RandomPatchConfig),
    SimpleBlock(SimpleBlockConfig),
    BlockColumn(BlockColumnConfig),
    BlockPile(BlockPileConfig),
    Bamboo(f32),
    Lake(LakeConfig),
    Seagrass(f32),
    Kelp,
    FreezeTopLayer,
    Disk(DiskConfig),
    Spring(SpringConfig),
    SeaPickle(i32),
    Vines,
    BlockBlob(u16),
    Iceberg(u16),
    BlueIce,
    IceSpike,
    HugeMushroom {
        brown: bool,
        config: HugeMushroomConfig,
    },
    DesertWell,
    MonsterRoom,
    UnderwaterMagma(UnderwaterMagmaConfig),
    MultifaceGrowth(MultifaceGrowthConfig),
    VegetationPatch(VegetationPatchConfig),
    RandomSelector(RandomSelectorConfig),
    SimpleRandomSelector(Vec<InlineFeature>),
    RandomBooleanSelector {
        feature_true: InlineFeature,
        feature_false: InlineFeature,
    },
    // ── Nether (P7) ────────────────────────────────────────────────────────
    /// `GlowstoneFeature` (`glowstone_blob`).
    GlowstoneBlob,
    /// `HugeFungusFeature` (`crimson_fungus`/`warped_fungus`).
    HugeFungus(HugeFungusConfig),
    /// `NetherForestVegetationFeature` (racines/pousses des forêts).
    NetherForestVegetation(NetherForestVegetationConfig),
    /// `WeepingVinesFeature` (lianes pleureuses du toit).
    WeepingVines,
    /// `TwistingVinesFeature` (lianes torsadées du sol).
    TwistingVines(TwistingVinesConfig),
    /// `BasaltPillarFeature` (piliers de basalte).
    BasaltPillar,
    /// `BasaltColumnsFeature` (colonnes de basalte).
    BasaltColumns(ColumnConfig),
    /// `DeltaFeature` (flaque de lave à anneau de magma).
    Delta(DeltaConfig),
    /// `ReplaceBlobsFeature` (`netherrack_replace_blobs`).
    ReplaceBlobs(ReplaceSphereConfig),
    // ── Overworld (P2d+) : features « manquantes » 1.20.1 ──────────────────
    /// `GeodeFeature` (`amethyst_geode`).
    Geode(GeodeConfig),
    /// `DripstoneClusterFeature` (`dripstone_cluster`).
    DripstoneCluster(DripstoneClusterConfig),
    /// `LargeDripstoneFeature` (`large_dripstone`).
    LargeDripstone(LargeDripstoneConfig),
    /// `SmallDripstoneFeature` (`pointed_dripstone`).
    PointedDripstone(SmallDripstoneConfig),
    /// `SculkPatchFeature` (`sculk_patch`).
    SculkPatch(SculkPatchConfig),
    /// `RootSystemFeature` (`root_system`).
    RootSystem(RootSystemConfig),
    /// `CoralTreeFeature` (`coral_tree`).
    CoralTree,
    /// `CoralClawFeature` (`coral_claw`).
    CoralClaw,
    /// `CoralMushroomFeature` (`coral_mushroom`).
    CoralMushroom,
    /// `FossilFeature` (`fossil_coal`/`fossil_diamonds`) : templates NBT
    /// `fossil/*` + overlay (`fossil_coal`/`fossil_diamonds`).
    Fossil(fossil::FossilConfig),
    // ── End (P8) ───────────────────────────────────────────────────────────
    /// `ChorusPlantFeature` (plantes de chorus des hautes terres).
    ChorusPlant(end::ChorusPlantConfig),
    /// `EndIslandFeature` (petites îles de `end_stone`).
    EndIsland(end::EndIslandConfig),
    /// `SpikeFeature` (piliers d'obsidienne autour de l'île centrale).
    EndSpike(end::EndSpikeConfig),
    /// `EndGatewayFeature` (bloc `end_gateway` + cadre de bedrock).
    EndGateway(end::EndGatewayConfig),
    /// `BonusChestFeature` (`bonus_chest` : coffre + torches au-dessus du
    /// heightmap le plus proche, table `chests/spawn_bonus_chest`).
    BonusChest,
    /// `VoidStartPlatformFeature` (`void_start_platform` : plateforme de
    /// cobblestone/stone du monde debug, chunks autour de (0,0)).
    VoidStartPlatform,
    /// Type inconnu (les 55 types `configured_feature` du jar 1.20.1 sont
    /// portés, dont `bonus_chest` et `void_start_platform` ; un type de
    /// datapack inconnu est ignoré à la pose et listé dans
    /// `FeatureRegistry::unsupported_types`).
    Unsupported(String),
}

// ─────────────────────────────────────────────────────────────────────────────
// PlacedFeature + FeatureRegistry
// ─────────────────────────────────────────────────────────────────────────────

/// `PlacedFeature` : feature + chaîne de modifiers.
#[derive(Debug)]
pub struct PlacedFeature {
    pub name: String,
    pub feature: Rc<ConfiguredFeature>,
    pub placement: Vec<PlacementModifier>,
}

/// `FeatureSorter.StepFeatureData` : liste globale par étape.
#[derive(Debug)]
pub struct StepFeatureData {
    pub features: Vec<Rc<PlacedFeature>>,
}

/// Registre des features (chargé une fois par générateur).
pub struct FeatureRegistry {
    /// Index (étape, position) de chaque placed feature nommée.
    pub global_index: FastStringMap<(usize, usize)>,
    /// Listes globales par étape (ordre `FeatureSorter`).
    pub steps: Vec<StepFeatureData>,
    /// Indices globaux par biome et par étape (`biome_steps[biome][step]`).
    pub biome_steps: Vec<Vec<Vec<usize>>>,
    /// Types de features inconnus rencontrés (diagnostic).
    pub unsupported_types: Vec<String>,
    /// Toutes les placed features chargées (biomes **et** références inline
    /// des `random_selector`/`random_patch`/…), par nom.
    pub placed_all: FastStringMap<Rc<PlacedFeature>>,
    /// Toutes les configured features chargées par nom (y compris celles
    /// référencées seulement par un `random_selector`, comme les champignons
    /// géants).
    pub configured_all: FastStringMap<Rc<ConfiguredFeature>>,
}

impl FeatureRegistry {
    /// Charge les features des biomes du `MultiNoiseBiomeSource` et calcule
    /// l'ordre global (`FeatureSorter.buildFeaturesPerStep`).
    pub fn load(root: &Path, possible_biomes: &[BiomeId]) -> Result<Self, String> {
        let registry = biome_registry()?;
        let mut loader = ConfiguredLoader {
            root: root.to_path_buf(),
            cache: FastStringMap::default(),
            in_progress: Vec::new(),
            placed_cache: FastStringMap::default(),
            placed_in_progress: Vec::new(),
            unsupported: Vec::new(),
        };
        // 1) Toutes les placed features référencées par les biomes possibles.
        let mut placed_names: Vec<String> = Vec::new();
        for biome in possible_biomes {
            if let Some(b) = registry.biome(*biome) {
                for step in &b.features {
                    for name in step {
                        if !placed_names.contains(name) {
                            placed_names.push(name.clone());
                        }
                    }
                }
            }
        }
        let mut placed: FastStringMap<Rc<PlacedFeature>> = FastStringMap::default();
        for name in &placed_names {
            let pf = load_placed_feature(&mut loader, name)?;
            placed.insert(name.clone(), pf);
        }
        // 2) `FeatureSorter` : ordre global par étape + index par biome.
        let sorter = build_features_per_step(possible_biomes, &placed)?;
        let mut global_index: FastStringMap<(usize, usize)> = FastStringMap::default();
        for (step, data) in sorter.iter().enumerate() {
            for (i, pf) in data.features.iter().enumerate() {
                global_index.insert(pf.name.clone(), (step, i));
            }
        }
        let mut biome_steps = vec![vec![Vec::new(); DECORATION_STEPS]; registry.len()];
        for biome in possible_biomes {
            let Some(b) = registry.biome(*biome) else {
                continue;
            };
            for (step, list) in b.features.iter().enumerate().take(DECORATION_STEPS) {
                let mut indices: Vec<usize> = list
                    .iter()
                    .filter_map(|name| global_index.get(name).map(|(s, i)| feature_uid(*s, *i)))
                    .collect();
                indices.sort_unstable();
                indices.dedup();
                biome_steps[biome.0 as usize][step] = indices;
            }
        }
        // Les placed features référencées inline (arbres des `random_selector`,
        // `random_patch`…) rejoignent le registre complet.
        let mut placed_all: FastStringMap<Rc<PlacedFeature>> = loader.placed_cache.clone();
        for (name, pf) in placed {
            placed_all.insert(name, pf);
        }
        // `FeaturePoolElement` des structures jigsaw : charger les
        // `PlacedFeature` référencées par `template_pool/**` (décor des
        // villages, `sculk_patch_ancient_city`…) sans entrer dans le tri par
        // biome (`global_index`/`FeatureSorter` inchangés).
        for name in template_pool_feature_names(root) {
            if !placed_all.contains_key(&name) {
                let pf = load_placed_feature(&mut loader, &name)?;
                placed_all.insert(name, pf);
            }
        }
        Ok(Self {
            global_index,
            steps: sorter,
            biome_steps,
            unsupported_types: loader.unsupported,
            placed_all,
            configured_all: loader.cache.clone(),
        })
    }

    /// `BiomeGenerationSettings.hasFeature(feature)` : la feature appartient
    /// à au moins une étape du biome.
    pub fn biome_has_feature(&self, biome: BiomeId, global_index: usize) -> bool {
        self.biome_steps
            .get(biome.0 as usize)
            .map(|steps| steps.iter().any(|list| list.contains(&global_index)))
            .unwrap_or(false)
    }

    /// Liste globale d'une étape.
    pub fn step_features(&self, step: usize) -> &[Rc<PlacedFeature>] {
        self.steps
            .get(step)
            .map(|s| s.features.as_slice())
            .unwrap_or(&[])
    }

    /// Nombre total de placed features.
    pub fn placed_count(&self) -> usize {
        self.global_index.len()
    }
}

/// Noms complets (`minecraft:...`) des `PlacedFeature` référencées par les
/// `feature_pool_element` de `template_pool/**` (parcours récursif des
/// `list_pool_element`).
fn template_pool_feature_names(root: &Path) -> Vec<String> {
    let dir = root.join("template_pool");
    let mut files: Vec<std::path::PathBuf> = walkdir::WalkDir::new(&dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
        .collect();
    files.sort();
    fn scan_element(value: &Value, out: &mut Vec<String>) {
        if let Some(elements) = value.get("elements").and_then(|v| v.as_array()) {
            for element in elements {
                scan_element(element, out);
            }
        }
        let ty = value
            .get("element_type")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if ty.strip_prefix("minecraft:").unwrap_or(ty) == "feature_pool_element" {
            if let Some(feature) = value.get("feature").and_then(|v| v.as_str()) {
                let full = if feature.contains(':') {
                    feature.to_string()
                } else {
                    format!("minecraft:{feature}")
                };
                out.push(full);
            }
        }
    }
    let mut names = Vec::new();
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(elements) = json.get("elements").and_then(|v| v.as_array()) {
            for entry in elements {
                if let Some(element) = entry.get("element") {
                    scan_element(element, &mut names);
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Chargeur récursif des `configured_feature` (références par nom + inline).
pub(crate) struct ConfiguredLoader {
    root: std::path::PathBuf,
    cache: FastStringMap<Rc<ConfiguredFeature>>,
    in_progress: Vec<String>,
    placed_cache: FastStringMap<Rc<PlacedFeature>>,
    placed_in_progress: Vec<String>,
    unsupported: Vec<String>,
}

impl ConfiguredLoader {
    pub(crate) fn by_name(&mut self, name: &str) -> Result<Rc<ConfiguredFeature>, String> {
        if let Some(f) = self.cache.get(name) {
            return Ok(f.clone());
        }
        if self.in_progress.iter().any(|n| n == name) {
            return Err(format!("référence cyclique : {name}"));
        }
        self.in_progress.push(name.to_string());
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        let path = self
            .root
            .join("configured_feature")
            .join(format!("{short}.json"));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
        let parsed = self.parse(&json)?;
        self.in_progress.pop();
        self.cache.insert(name.to_string(), parsed.clone());
        Ok(parsed)
    }

    pub(crate) fn parse(&mut self, json: &Value) -> Result<Rc<ConfiguredFeature>, String> {
        let ty = json
            .get("type")
            .and_then(|t| t.as_str())
            .ok_or("configured_feature sans type")?;
        let short = ty.strip_prefix("minecraft:").unwrap_or(ty).to_string();
        let config = json.get("config").cloned().unwrap_or(Value::Null);
        match self.parse_known(&short, &config) {
            Ok(Some(feature)) => Ok(Rc::new(feature)),
            Ok(None) => {
                self.mark_unsupported(&short, None);
                Ok(Rc::new(ConfiguredFeature::Unsupported(short)))
            }
            // Un sous-type inconnu (state provider ou placer d'un datapack
            // 1.21+, config malformée…) rend la feature entière non supportée
            // plutôt que fatale.
            Err(error) => {
                self.mark_unsupported(&short, Some(&error));
                Ok(Rc::new(ConfiguredFeature::Unsupported(short)))
            }
        }
    }

    /// Enregistre un type inconnu (une seule fois par type).
    fn mark_unsupported(&mut self, short: &str, error: Option<&str>) {
        let entry = match error {
            Some(error) => format!("{short} ({error})"),
            None => short.to_string(),
        };
        if !self
            .unsupported
            .iter()
            .any(|t| t == short || t.starts_with(&format!("{short} ")))
        {
            self.unsupported.push(entry);
        }
    }

    /// Parse une feature connue (`None` = type inconnu).
    fn parse_known(
        &mut self,
        short: &str,
        config: &Value,
    ) -> Result<Option<ConfiguredFeature>, String> {
        let feature = match short {
            "no_op" => ConfiguredFeature::NoOp,
            "ore" => ConfiguredFeature::Ore(parse_ore_config(&config)?),
            "scattered_ore" => ConfiguredFeature::ScatteredOre(parse_ore_config(&config)?),
            "tree" => ConfiguredFeature::Tree(Box::new(tree::parse_tree_config(self, &config)?)),
            "random_patch" | "flower" | "no_bonemeal_flower" => {
                ConfiguredFeature::RandomPatch(parse_random_patch(self, &config)?)
            }
            "simple_block" => ConfiguredFeature::SimpleBlock(SimpleBlockConfig {
                to_place: parse_state_provider(
                    config.get("to_place").ok_or("simple_block sans to_place")?,
                )?,
            }),
            "block_column" => {
                let layers = config
                    .get("layers")
                    .and_then(|l| l.as_array())
                    .ok_or("block_column sans layers")?;
                let mut list = Vec::with_capacity(layers.len());
                for layer in layers {
                    let provider = layer
                        .get("provider")
                        .or_else(|| layer.get("state"))
                        .ok_or("layer sans provider")?;
                    list.push((
                        parse_int_provider(layer.get("height").ok_or("layer sans height")?)?,
                        parse_state_provider(provider)?,
                    ));
                }
                ConfiguredFeature::BlockColumn(BlockColumnConfig {
                    layers: list,
                    direction: Dir::parse(
                        config
                            .get("direction")
                            .and_then(|v| v.as_str())
                            .unwrap_or("up"),
                    ),
                    allowed_placement: parse_block_predicate(
                        config
                            .get("allowed_placement")
                            .ok_or("block_column sans allowed_placement")?,
                    )?,
                    prioritize_tip: config
                        .get("prioritize_tip")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                })
            }
            "block_pile" => ConfiguredFeature::BlockPile(BlockPileConfig {
                state_provider: parse_state_provider(
                    config
                        .get("state_provider")
                        .ok_or("block_pile sans provider")?,
                )?,
            }),
            "bamboo" => ConfiguredFeature::Bamboo(
                config
                    .get("probability")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
            ),
            "lake" => ConfiguredFeature::Lake(LakeConfig {
                fluid: parse_state_provider(config.get("fluid").ok_or("lake sans fluid")?)?,
                barrier: parse_state_provider(config.get("barrier").ok_or("lake sans barrier")?)?,
            }),
            "seagrass" => ConfiguredFeature::Seagrass(
                config
                    .get("probability")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
            ),
            "kelp" => ConfiguredFeature::Kelp,
            "freeze_top_layer" => ConfiguredFeature::FreezeTopLayer,
            "disk" => ConfiguredFeature::Disk(DiskConfig {
                state_provider: parse_state_provider(
                    config.get("state_provider").ok_or("disk sans provider")?,
                )?,
                radius: parse_int_provider(config.get("radius").ok_or("disk sans radius")?)?,
                half_height: config
                    .get("half_height")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                target: parse_block_predicate(config.get("target").ok_or("disk sans target")?)?,
            }),
            "spring_feature" => ConfiguredFeature::Spring(SpringConfig {
                state: parse_state(config.get("state"))?,
                requires_block_below: config
                    .get("requires_block_below")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                rock_count: config
                    .get("rock_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(4) as i32,
                hole_count: config
                    .get("hole_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
                valid_blocks: match config.get("valid_blocks") {
                    Some(v) => parse_block_list_value(v)?,
                    None => Vec::new(),
                },
            }),
            "sea_pickle" => ConfiguredFeature::SeaPickle(
                config.get("count").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
            ),
            "vines" => ConfiguredFeature::Vines,
            "forest_rock" => ConfiguredFeature::BlockBlob(parse_state(config.get("state"))?),
            "iceberg" => ConfiguredFeature::Iceberg(parse_state(config.get("state"))?),
            "blue_ice" => ConfiguredFeature::BlueIce,
            "ice_spike" => ConfiguredFeature::IceSpike,
            "huge_red_mushroom" | "huge_brown_mushroom" => ConfiguredFeature::HugeMushroom {
                brown: short == "huge_brown_mushroom",
                config: HugeMushroomConfig {
                    cap_provider: parse_state_provider(
                        config.get("cap_provider").ok_or("mushroom sans cap")?,
                    )?,
                    stem_provider: parse_state_provider(
                        config.get("stem_provider").ok_or("mushroom sans stem")?,
                    )?,
                    foliage_radius: config
                        .get("foliage_radius")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(2) as i32,
                },
            },
            "desert_well" => ConfiguredFeature::DesertWell,
            "monster_room" => ConfiguredFeature::MonsterRoom,
            "underwater_magma" => ConfiguredFeature::UnderwaterMagma(UnderwaterMagmaConfig {
                floor_search_range: config
                    .get("floor_search_range")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                placement_radius: config
                    .get("placement_radius")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                placement_probability: config
                    .get("placement_probability")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
            }),
            "multiface_growth" => {
                let can_be_placed_on = match config.get("can_be_placed_on") {
                    Some(v) => parse_block_list_value(v)?,
                    None => Vec::new(),
                };
                let can_place_on = match config.get("can_place_on").and_then(|v| v.as_array()) {
                    Some(list) => list
                        .iter()
                        .map(parse_block_predicate)
                        .collect::<Result<Vec<_>, _>>()?,
                    None => Vec::new(),
                };
                ConfiguredFeature::MultifaceGrowth(MultifaceGrowthConfig {
                    block: parse_state(config.get("block"))?,
                    search_range: config
                        .get("search_range")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(10) as i32,
                    can_place_on_floor: config
                        .get("can_place_on_floor")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    can_place_on_ceiling: config
                        .get("can_place_on_ceiling")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    can_place_on_wall: config
                        .get("can_place_on_wall")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    can_be_placed_on,
                    can_place_on,
                    chance_of_spreading: config
                        .get("chance_of_spreading")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32,
                })
            }
            "vegetation_patch" | "waterlogged_vegetation_patch" => {
                ConfiguredFeature::VegetationPatch(VegetationPatchConfig {
                    surface: match config.get("surface").and_then(|v| v.as_str()) {
                        Some("ceiling") => Dir::Up,
                        _ => Dir::Down,
                    },
                    depth: parse_int_provider(
                        config.get("depth").ok_or("vegetation_patch sans depth")?,
                    )?,
                    extra_bottom_block_chance: config
                        .get("extra_bottom_block_chance")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32,
                    vertical_range: config
                        .get("vertical_range")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1) as i32,
                    vegetation_chance: config
                        .get("vegetation_chance")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32,
                    xz_radius: parse_int_provider(
                        config
                            .get("xz_radius")
                            .ok_or("vegetation_patch sans xz_radius")?,
                    )?,
                    extra_edge_column_chance: config
                        .get("extra_edge_column_chance")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as f32,
                    ground_state: parse_state_provider(
                        config
                            .get("ground_state")
                            .ok_or("vegetation_patch sans ground_state")?,
                    )?,
                    replaceable: parse_block_list_value(
                        config
                            .get("replaceable")
                            .ok_or("vegetation_patch sans replaceable")?,
                    )?,
                    vegetation_feature: parse_inline_feature(
                        self,
                        config
                            .get("vegetation_feature")
                            .ok_or("vegetation_patch sans vegetation_feature")?,
                    )?,
                    waterlogged: short == "waterlogged_vegetation_patch",
                })
            }
            "random_selector" => {
                let default = parse_inline_feature(
                    self,
                    config
                        .get("default")
                        .ok_or("random_selector sans default")?,
                )?;
                let mut features = Vec::new();
                if let Some(list) = config.get("features").and_then(|v| v.as_array()) {
                    for entry in list {
                        let chance =
                            entry.get("chance").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        let feature = parse_inline_feature(
                            self,
                            entry
                                .get("feature")
                                .ok_or("random_selector : feature manquante")?,
                        )?;
                        features.push((chance, feature));
                    }
                }
                ConfiguredFeature::RandomSelector(RandomSelectorConfig { default, features })
            }
            "simple_random_selector" => {
                let list = config
                    .get("features")
                    .and_then(|v| v.as_array())
                    .ok_or("simple_random_selector sans features")?;
                let mut features = Vec::with_capacity(list.len());
                for entry in list {
                    features.push(parse_inline_feature(self, entry)?);
                }
                ConfiguredFeature::SimpleRandomSelector(features)
            }
            "random_boolean_selector" => ConfiguredFeature::RandomBooleanSelector {
                feature_true: parse_inline_feature(
                    self,
                    config
                        .get("feature_true")
                        .ok_or("random_boolean_selector sans feature_true")?,
                )?,
                feature_false: parse_inline_feature(
                    self,
                    config
                        .get("feature_false")
                        .ok_or("random_boolean_selector sans feature_false")?,
                )?,
            },
            // ── Nether (P7) ────────────────────────────────────────────────
            "glowstone_blob" => ConfiguredFeature::GlowstoneBlob,
            "huge_fungus" => ConfiguredFeature::HugeFungus(HugeFungusConfig {
                valid_base_state: parse_state(config.get("valid_base_block"))?,
                stem_state: parse_state(config.get("stem_state"))?,
                hat_state: parse_state(config.get("hat_state"))?,
                decor_state: parse_state(config.get("decor_state"))?,
                replaceable_blocks: parse_block_predicate(
                    match config.get("replaceable_blocks") {
                        Some(predicate) => predicate,
                        None => return Err("huge_fungus sans replaceable_blocks".to_string()),
                    },
                )?,
                planted: config
                    .get("planted")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            }),
            "nether_forest_vegetation" => {
                ConfiguredFeature::NetherForestVegetation(NetherForestVegetationConfig {
                    spread_width: config
                        .get("spread_width")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(8) as i32,
                    spread_height: config
                        .get("spread_height")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(4) as i32,
                    state_provider: parse_state_provider(
                        config
                            .get("state_provider")
                            .ok_or("nether_forest_vegetation sans state_provider")?,
                    )?,
                })
            }
            "weeping_vines" => ConfiguredFeature::WeepingVines,
            "twisting_vines" => ConfiguredFeature::TwistingVines(TwistingVinesConfig {
                spread_width: config
                    .get("spread_width")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(8) as i32,
                spread_height: config
                    .get("spread_height")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(4) as i32,
                max_height: config
                    .get("max_height")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(8) as i32,
            }),
            "basalt_pillar" => ConfiguredFeature::BasaltPillar,
            "basalt_columns" => ConfiguredFeature::BasaltColumns(ColumnConfig {
                height: parse_int_provider(
                    config.get("height").ok_or("basalt_columns sans height")?,
                )?,
                reach: parse_int_provider(config.get("reach").ok_or("basalt_columns sans reach")?)?,
            }),
            "delta_feature" => ConfiguredFeature::Delta(DeltaConfig {
                contents: parse_state(config.get("contents"))?,
                rim: parse_state(config.get("rim"))?,
                size: parse_int_provider(config.get("size").ok_or("delta sans size")?)?,
                rim_size: parse_int_provider(config.get("rim_size").ok_or("delta sans rim_size")?)?,
            }),
            "netherrack_replace_blobs" => ConfiguredFeature::ReplaceBlobs(ReplaceSphereConfig {
                target: parse_state(config.get("target"))?,
                state: parse_state(config.get("state"))?,
                radius: parse_int_provider(config.get("radius").ok_or("blobs sans radius")?)?,
            }),
            // ── Overworld (P2d+) : features « manquantes » 1.20.1 ──────────
            "geode" => ConfiguredFeature::Geode(parse_geode_config(config)?),
            "dripstone_cluster" => ConfiguredFeature::DripstoneCluster(
                parse_dripstone_cluster_config(config)?,
            ),
            "large_dripstone" => {
                ConfiguredFeature::LargeDripstone(parse_large_dripstone_config(config)?)
            }
            "pointed_dripstone" => {
                ConfiguredFeature::PointedDripstone(parse_small_dripstone_config(config)?)
            }
            "sculk_patch" => ConfiguredFeature::SculkPatch(SculkPatchConfig {
                charge_count: config
                    .get("charge_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(10) as i32,
                amount_per_charge: config
                    .get("amount_per_charge")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(32) as i32,
                spread_attempts: config
                    .get("spread_attempts")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(64) as i32,
                growth_rounds: config
                    .get("growth_rounds")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                spread_rounds: config
                    .get("spread_rounds")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
                extra_rare_growths: parse_int_provider(
                    config
                        .get("extra_rare_growths")
                        .ok_or("sculk_patch sans extra_rare_growths")?,
                )?,
                catalyst_chance: config
                    .get("catalyst_chance")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32,
            }),
            "root_system" => ConfiguredFeature::RootSystem(RootSystemConfig {
                feature: parse_inline_feature(
                    self,
                    config.get("feature").ok_or("root_system sans feature")?,
                )?,
                required_vertical_space_for_tree: config
                    .get("required_vertical_space_for_tree")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
                root_radius: config
                    .get("root_radius")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                root_replaceable: parse_block_list_value(
                    config
                        .get("root_replaceable")
                        .ok_or("root_system sans root_replaceable")?,
                )?,
                root_state_provider: parse_state_provider(
                    config
                        .get("root_state_provider")
                        .ok_or("root_system sans root_state_provider")?,
                )?,
                root_placement_attempts: config
                    .get("root_placement_attempts")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                max_root_column_height: config
                    .get("root_column_max_height")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                hanging_root_radius: config
                    .get("hanging_root_radius")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                hanging_root_vertical_span: config
                    .get("hanging_roots_vertical_span")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                hanging_root_state_provider: parse_state_provider(
                    config
                        .get("hanging_root_state_provider")
                        .ok_or("root_system sans hanging_root_state_provider")?,
                )?,
                hanging_root_placement_attempts: config
                    .get("hanging_root_placement_attempts")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                allowed_vertical_water_for_tree: config
                    .get("allowed_vertical_water_for_tree")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32,
                allowed_tree_position: parse_block_predicate(
                    config
                        .get("allowed_tree_position")
                        .ok_or("root_system sans allowed_tree_position")?,
                )?,
            }),
            "coral_tree" => ConfiguredFeature::CoralTree,
            "coral_claw" => ConfiguredFeature::CoralClaw,
            "coral_mushroom" => ConfiguredFeature::CoralMushroom,
            "fossil" => {
                ConfiguredFeature::Fossil(fossil::parse_fossil_config(&self.root, &config)?)
            }
            // ── End (P8) ───────────────────────────────────────────────────
            "chorus_plant" => ConfiguredFeature::ChorusPlant(end::ChorusPlantConfig {}),
            "end_island" => ConfiguredFeature::EndIsland(end::EndIslandConfig {}),
            "end_spike" => {
                let mut spikes = Vec::new();
                if let Some(list) = config.get("spikes").and_then(|v| v.as_array()) {
                    for entry in list {
                        let get_i = |name: &str| -> i32 {
                            entry.get(name).and_then(|v| v.as_i64()).unwrap_or(0) as i32
                        };
                        spikes.push(super::chunk_gen::EndSpike {
                            center_x: get_i("centerX"),
                            center_z: get_i("centerZ"),
                            radius: get_i("radius"),
                            height: get_i("height"),
                            guarded: entry
                                .get("guarded")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                        });
                    }
                }
                ConfiguredFeature::EndSpike(end::EndSpikeConfig {
                    crystal_invulnerable: config
                        .get("crystal_invulnerable")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    spikes,
                })
            }
            "end_gateway" => {
                let exit = config.get("exit").and_then(|v| v.as_array()).and_then(|a| {
                    if a.len() == 3 {
                        Some((
                            a[0].as_i64()? as i32,
                            a[1].as_i64()? as i32,
                            a[2].as_i64()? as i32,
                        ))
                    } else {
                        None
                    }
                });
                ConfiguredFeature::EndGateway(end::EndGatewayConfig {
                    exact: config
                        .get("exact")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    exit,
                })
            }
            // ── Divers (`NoneFeatureConfiguration`) ───────────────────────
            "bonus_chest" => ConfiguredFeature::BonusChest,
            "void_start_platform" => ConfiguredFeature::VoidStartPlatform,
            _ => return Ok(None),
        };
        Ok(Some(feature))
    }
}

fn parse_block_list_value(v: &Value) -> Result<Vec<u16>, String> {
    let mut out = Vec::new();
    match v {
        Value::String(s) => {
            if let Some(tag) = s.strip_prefix('#') {
                out.extend(tags::tag_blocks(tag));
            } else {
                out.push(super::block_predicate::resolve_block_name(s)?);
            }
        }
        Value::Array(arr) => {
            for entry in arr {
                let s = entry.as_str().ok_or("nom de bloc attendu")?;
                if let Some(tag) = s.strip_prefix('#') {
                    out.extend(tags::tag_blocks(tag));
                } else {
                    out.push(super::block_predicate::resolve_block_name(s)?);
                }
            }
        }
        _ => return Err("liste de blocs attendue".to_string()),
    }
    Ok(out)
}

fn parse_ore_config(config: &Value) -> Result<OreConfig, String> {
    let targets = config
        .get("targets")
        .and_then(|v| v.as_array())
        .ok_or("ore sans targets")?;
    let mut list = Vec::with_capacity(targets.len());
    for target in targets {
        let test = RuleTest::parse(target.get("target").ok_or("target sans target")?)?;
        let state = parse_state(target.get("state"))?;
        list.push((test, state));
    }
    Ok(OreConfig {
        size: config.get("size").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        discard_chance_on_air_exposure: config
            .get("discard_chance_on_air_exposure")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32,
        targets: list,
    })
}

fn parse_random_patch(
    loader: &mut ConfiguredLoader,
    config: &Value,
) -> Result<RandomPatchConfig, String> {
    Ok(RandomPatchConfig {
        tries: config.get("tries").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        xz_spread: config
            .get("xz_spread")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32,
        y_spread: config.get("y_spread").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        feature: parse_inline_feature(
            loader,
            config.get("feature").ok_or("random_patch sans feature")?,
        )?,
    })
}

fn parse_geode_config(config: &Value) -> Result<GeodeConfig, String> {
    let blocks = config.get("blocks").ok_or("geode sans blocks")?;
    let layers = config.get("layers").ok_or("geode sans layers")?;
    let crack = config.get("crack").ok_or("geode sans crack")?;
    let get_f64 = |v: &Value, k: &str, default: f64| -> f64 {
        v.get(k).and_then(|x| x.as_f64()).unwrap_or(default)
    };
    let get_i32 = |v: &Value, k: &str, default: i32| -> i32 {
        v.get(k).and_then(|x| x.as_i64()).unwrap_or(default as i64) as i32
    };
    Ok(GeodeConfig {
        blocks: GeodeBlockSettings {
            filling_provider: parse_state_provider(
                blocks.get("filling_provider").ok_or("geode sans filling")?,
            )?,
            inner_layer_provider: parse_state_provider(
                blocks
                    .get("inner_layer_provider")
                    .ok_or("geode sans inner_layer")?,
            )?,
            alternate_inner_layer_provider: parse_state_provider(
                blocks
                    .get("alternate_inner_layer_provider")
                    .ok_or("geode sans alternate_inner_layer")?,
            )?,
            middle_layer_provider: parse_state_provider(
                blocks
                    .get("middle_layer_provider")
                    .ok_or("geode sans middle_layer")?,
            )?,
            outer_layer_provider: parse_state_provider(
                blocks
                    .get("outer_layer_provider")
                    .ok_or("geode sans outer_layer")?,
            )?,
            inner_placements: blocks
                .get("inner_placements")
                .and_then(|v| v.as_array())
                .ok_or("geode sans inner_placements")?
                .iter()
                .map(|entry| super::block_predicate::parse_state(Some(entry)))
                .collect::<Result<Vec<_>, _>>()?,
            cannot_replace: parse_block_list_value(
                blocks
                    .get("cannot_replace")
                    .ok_or("geode sans cannot_replace")?,
            )?,
            invalid_blocks: parse_block_list_value(
                blocks
                    .get("invalid_blocks")
                    .ok_or("geode sans invalid_blocks")?,
            )?,
        },
        layers: GeodeLayerSettings {
            filling: get_f64(layers, "filling", 1.7),
            inner_layer: get_f64(layers, "inner_layer", 2.2),
            middle_layer: get_f64(layers, "middle_layer", 3.2),
            outer_layer: get_f64(layers, "outer_layer", 4.2),
        },
        crack: GeodeCrackSettings {
            generate_crack_chance: get_f64(crack, "generate_crack_chance", 1.0),
            base_crack_size: get_f64(crack, "base_crack_size", 2.0),
            crack_point_offset: get_i32(crack, "crack_point_offset", 2),
        },
        use_potential_placements_chance: get_f64(
            config,
            "use_potential_placements_chance",
            0.35,
        ),
        use_alternate_layer0_chance: get_f64(config, "use_alternate_layer0_chance", 0.0),
        placements_require_layer0_alternate: config
            .get("placements_require_layer0_alternate")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        outer_wall_distance: parse_int_provider(
            config
                .get("outer_wall_distance")
                .ok_or("geode sans outer_wall_distance")?,
        )?,
        distribution_points: parse_int_provider(
            config
                .get("distribution_points")
                .ok_or("geode sans distribution_points")?,
        )?,
        point_offset: parse_int_provider(
            config.get("point_offset").ok_or("geode sans point_offset")?,
        )?,
        min_gen_offset: get_i32(config, "min_gen_offset", -16),
        max_gen_offset: get_i32(config, "max_gen_offset", 16),
        noise_multiplier: get_f64(config, "noise_multiplier", 0.05),
        invalid_blocks_threshold: get_i32(config, "invalid_blocks_threshold", 0),
    })
}

fn parse_dripstone_cluster_config(config: &Value) -> Result<DripstoneClusterConfig, String> {
    let get_i32 = |k: &str, default: i32| -> i32 {
        config
            .get(k)
            .and_then(|v| v.as_i64())
            .unwrap_or(default as i64) as i32
    };
    Ok(DripstoneClusterConfig {
        floor_to_ceiling_search_range: get_i32("floor_to_ceiling_search_range", 12),
        height: parse_int_provider(config.get("height").ok_or("dripstone sans height")?)?,
        wetness: parse_float_provider(config.get("wetness").ok_or("dripstone sans wetness")?)?,
        density: parse_float_provider(config.get("density").ok_or("dripstone sans density")?)?,
        radius: parse_int_provider(config.get("radius").ok_or("dripstone sans radius")?)?,
        dripstone_block_layer_thickness: parse_int_provider(
            config
                .get("dripstone_block_layer_thickness")
                .ok_or("dripstone sans layer_thickness")?,
        )?,
        max_distance_from_center_affecting_height_bias: get_i32(
            "max_distance_from_center_affecting_height_bias",
            8,
        ),
        max_distance_from_center_affecting_chance_of_dripstone_column: get_i32(
            "max_distance_from_edge_affecting_chance_of_dripstone_column",
            3,
        ),
        chance_of_dripstone_column_at_max_distance_from_center: config
            .get("chance_of_dripstone_column_at_max_distance_from_center")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.1) as f32,
        height_deviation: get_i32("height_deviation", 3),
        max_stalagmite_stalactite_height_diff: get_i32(
            "max_stalagmite_stalactite_height_diff",
            1,
        ),
    })
}

fn parse_large_dripstone_config(config: &Value) -> Result<LargeDripstoneConfig, String> {
    Ok(LargeDripstoneConfig {
        floor_to_ceiling_search_range: config
            .get("floor_to_ceiling_search_range")
            .and_then(|v| v.as_i64())
            .unwrap_or(30) as i32,
        column_radius: parse_int_provider(
            config
                .get("column_radius")
                .ok_or("large_dripstone sans column_radius")?,
        )?,
        height_scale: parse_float_provider(
            config
                .get("height_scale")
                .ok_or("large_dripstone sans height_scale")?,
        )?,
        max_column_radius_to_cave_height_ratio: config
            .get("max_column_radius_to_cave_height_ratio")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.33) as f32,
        stalactite_bluntness: parse_float_provider(
            config
                .get("stalactite_bluntness")
                .ok_or("large_dripstone sans stalactite_bluntness")?,
        )?,
        stalagmite_bluntness: parse_float_provider(
            config
                .get("stalagmite_bluntness")
                .ok_or("large_dripstone sans stalagmite_bluntness")?,
        )?,
        wind_speed: parse_float_provider(
            config
                .get("wind_speed")
                .ok_or("large_dripstone sans wind_speed")?,
        )?,
        min_radius_for_wind: config
            .get("min_radius_for_wind")
            .and_then(|v| v.as_i64())
            .unwrap_or(4) as i32,
        min_bluntness_for_wind: config
            .get("min_bluntness_for_wind")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.6) as f32,
    })
}

fn parse_small_dripstone_config(config: &Value) -> Result<SmallDripstoneConfig, String> {
    let get_f32 = |k: &str, default: f32| -> f32 {
        config
            .get(k)
            .and_then(|v| v.as_f64())
            .unwrap_or(default as f64) as f32
    };
    Ok(SmallDripstoneConfig {
        chance_of_taller_dripstone: get_f32("chance_of_taller_dripstone", 0.2),
        chance_of_directional_spread: get_f32("chance_of_directional_spread", 0.7),
        chance_of_spread_radius2: get_f32("chance_of_spread_radius2", 0.5),
        chance_of_spread_radius3: get_f32("chance_of_spread_radius3", 0.5),
    })
}

/// Référence vers une **ConfiguredFeature** : `"minecraft:oak"` (fichier
/// `configured_feature/oak.json`) ou objet inline.
fn parse_configured_ref(
    loader: &mut ConfiguredLoader,
    v: &Value,
) -> Result<Rc<ConfiguredFeature>, String> {
    match v.as_str() {
        Some(name) => loader.by_name(name),
        None => loader.parse(v),
    }
}

/// Une **PlacedFeature** inline (configs `random_patch`, `random_selector`,
/// `simple_random_selector`, `random_boolean_selector`) : `"minecraft:oak_checked"`
/// (fichier `placed_feature/oak_checked.json`, placement inclus) ou
/// `{"feature": …, "placement": […]}`.
fn parse_inline_feature(loader: &mut ConfiguredLoader, v: &Value) -> Result<InlineFeature, String> {
    if let Some(name) = v.as_str() {
        let pf = load_placed_feature(loader, name)?;
        return Ok(InlineFeature {
            feature: pf.feature.clone(),
            placement: pf.placement.clone(),
        });
    }
    let obj = v.as_object().ok_or("feature inline attendue")?;
    let feature = parse_configured_ref(
        loader,
        obj.get("feature").ok_or("feature inline sans feature")?,
    )?;
    let mut placement = Vec::new();
    if let Some(list) = obj.get("placement").and_then(|v| v.as_array()) {
        for entry in list {
            placement.push(PlacementModifier::parse(entry)?);
        }
    }
    Ok(InlineFeature { feature, placement })
}

/// Charge une `placed_feature/<nom>.json` (mémoïsée).
fn load_placed_feature(
    loader: &mut ConfiguredLoader,
    name: &str,
) -> Result<Rc<PlacedFeature>, String> {
    if let Some(pf) = loader.placed_cache.get(name) {
        return Ok(pf.clone());
    }
    if loader.placed_in_progress.iter().any(|n| n == name) {
        return Err(format!("référence cyclique de placed feature : {name}"));
    }
    loader.placed_in_progress.push(name.to_string());
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let path = loader
        .root
        .join("placed_feature")
        .join(format!("{short}.json"));
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
    let json: Value = serde_json::from_str(&text)
        .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
    let feature = parse_configured_ref(
        loader,
        json.get("feature").ok_or("placed_feature sans feature")?,
    )?;
    let mut placement = Vec::new();
    if let Some(list) = json.get("placement").and_then(|v| v.as_array()) {
        for entry in list {
            placement.push(PlacementModifier::parse(entry)?);
        }
    }
    let pf = Rc::new(PlacedFeature {
        name: name.to_string(),
        feature,
        placement,
    });
    loader.placed_in_progress.pop();
    loader.placed_cache.insert(name.to_string(), pf.clone());
    Ok(pf)
}

// ─────────────────────────────────────────────────────────────────────────────
// FeatureSorter (`world/level/biome/FeatureSorter.java`)
// ─────────────────────────────────────────────────────────────────────────────

/// `FeatureData(featureIndex, step, feature)`.
///
/// Vanilla trie les nœuds par `(step, featureIndex)`
/// (`FeatureSorter.java` :
/// `Comparator.comparingInt(FeatureData::step).thenComparingInt(FeatureData::featureIndex)`),
/// l'ordre de déclaration des champs porte donc `step` en premier pour que
/// l'`Ord` dérivé reproduise ce tri.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct FeatureData {
    step: i32,
    feature_index: i32,
}

/// `FeatureSorter.buildFeaturesPerStep(biomes, biome -> features, …)`.
///
/// Port fidèle : nœuds `(featureIndex, step)` triés par (step, index),
/// arêtes « feature k précède feature k+1 » de chaque liste de biome, DFS
/// (ordre trié) produisant un postordre inversé.
fn build_features_per_step(
    possible_biomes: &[BiomeId],
    placed: &FastStringMap<Rc<PlacedFeature>>,
) -> Result<Vec<StepFeatureData>, String> {
    let registry = biome_registry()?;
    let mut feature_index: FastStringMap<i32> = FastStringMap::default();
    let mut next_index = 0i32;
    // listes par biome : (feature_index, step, name)
    let mut per_biome: Vec<Vec<(i32, i32, String)>> = Vec::new();
    let mut max_steps = 0usize;
    for biome in possible_biomes {
        let Some(b) = registry.biome(*biome) else {
            continue;
        };
        let mut list = Vec::new();
        max_steps = max_steps.max(b.features.len());
        for (step, names) in b.features.iter().enumerate() {
            for name in names {
                let index = *feature_index.entry(name.clone()).or_insert_with(|| {
                    let i = next_index;
                    next_index += 1;
                    i
                });
                list.push((index, step as i32, name.clone()));
            }
        }
        per_biome.push(list);
    }
    // arêtes : map (featureIndex, step) -> set trié de successeurs.
    let mut edges: std::collections::BTreeMap<
        FeatureData,
        std::collections::BTreeSet<FeatureData>,
    > = std::collections::BTreeMap::new();
    for list in &per_biome {
        for k in 0..list.len() {
            let node = FeatureData {
                feature_index: list[k].0,
                step: list[k].1,
            };
            edges.entry(node).or_default();
            if k < list.len() - 1 {
                edges.entry(node).or_default().insert(FeatureData {
                    feature_index: list[k + 1].0,
                    step: list[k + 1].1,
                });
            }
        }
    }
    // DFS (postordre) sur les clés triées.
    let mut visited = std::collections::BTreeSet::new();
    let mut visiting = std::collections::BTreeSet::new();
    let mut postorder: Vec<FeatureData> = Vec::new();
    for node in edges.keys() {
        if visited.contains(node) {
            continue;
        }
        dfs_features(&edges, &mut visited, &mut visiting, &mut postorder, *node)?;
    }
    postorder.reverse();
    let mut steps: Vec<StepFeatureData> = (0..max_steps)
        .map(|_| StepFeatureData {
            features: Vec::new(),
        })
        .collect();
    for node in &postorder {
        let step = node.step as usize;
        if step >= steps.len() {
            continue;
        }
        let name = per_biome
            .iter()
            .flatten()
            .find(|(i, s, _)| *i == node.feature_index && *s == node.step)
            .map(|(_, _, n)| n.clone());
        if let Some(name) = name {
            if let Some(pf) = placed.get(&name) {
                steps[step].features.push(pf.clone());
            }
        }
    }
    Ok(steps)
}

/// `Graph.depthFirstSearch` (détection de cycle incluse).
fn dfs_features(
    edges: &std::collections::BTreeMap<FeatureData, std::collections::BTreeSet<FeatureData>>,
    visited: &mut std::collections::BTreeSet<FeatureData>,
    visiting: &mut std::collections::BTreeSet<FeatureData>,
    postorder: &mut Vec<FeatureData>,
    current: FeatureData,
) -> Result<(), String> {
    if visited.contains(&current) {
        return Ok(());
    }
    if visiting.contains(&current) {
        return Err("Feature order cycle found".to_string());
    }
    visiting.insert(current);
    if let Some(successors) = edges.get(&current) {
        for next in successors {
            dfs_features(edges, visited, visiting, postorder, *next)?;
        }
    }
    visiting.remove(&current);
    visited.insert(current);
    postorder.push(current);
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// WorldGenRegion local (3×3 chunks)
// ─────────────────────────────────────────────────────────────────────────────

/// Stockage des chunks d'un [`WorldGenRegion`] : décoration classique 3×3
/// (verrous) ou vue mono-chunk (phase structures / `FeaturePoolElement`).
enum RegionChunks<'a> {
    /// 9 chunks, index `(dx + 1) + (dz + 1) * 3`.
    Multi {
        guards: Vec<MutexGuard<'a, Chunk>>,
        keys: [(i32, i32); 9],
        heights: [Option<Heightmaps>; 9],
        written: [bool; 9],
    },
    /// Un seul chunk (mutable) : le reste de la région est hors bornes.
    Single {
        chunk: &'a mut Chunk,
        height: Option<Heightmaps>,
        written: bool,
    },
}

/// Région 3×3 verrouillée pour la décoration (`WorldGenRegion` Vanilla), ou
/// vue mono-chunk pour la pose d'une `PlacedFeature` pendant les structures.
pub struct WorldGenRegion<'a> {
    chunks: RegionChunks<'a>,
    center: (i32, i32),
    min_y: i32,
    max_y: i32,
    generator: &'a OverworldGenerator,
    /// Masque de carving du chunk central (`carving_mask` placement).
    carving_mask: &'a CarvingMask,
    /// Cache des biomes par cellule quart : `BiomeFilter`/`getBiome` sont
    /// appelés des centaines de fois par chunk (positions voisines → mêmes
    /// cellules quart) ; Vanilla refait le `Climate.Sampler` + RTree à chaque
    /// fois, ce cache ne change pas le résultat, seulement le coût.
    biome_cache: std::cell::RefCell<PosMap<BiomeId>>,
}

impl<'a> WorldGenRegion<'a> {
    /// Construit la région autour du chunk central (les 9 chunks doivent être
    /// présents et à l'état CARVERS).
    pub fn new(
        guards: Vec<MutexGuard<'a, Chunk>>,
        keys: [(i32, i32); 9],
        center: (i32, i32),
        generator: &'a OverworldGenerator,
        carving_mask: &'a CarvingMask,
    ) -> Self {
        let min_y = generator.settings.min_y;
        let max_y = min_y + generator.settings.height;
        Self {
            chunks: RegionChunks::Multi {
                guards,
                keys,
                heights: std::array::from_fn(|_| None),
                written: [false; 9],
            },
            center,
            min_y,
            max_y,
            generator,
            carving_mask,
            biome_cache: std::cell::RefCell::new(PosMap::default()),
        }
    }

    /// Vue mono-chunk (écritures hors du chunk courant ignorées, lectures hors
    /// chunk = air) pour poser une feature pendant la phase structures.
    pub fn new_single(
        chunk: &'a mut Chunk,
        center: (i32, i32),
        generator: &'a OverworldGenerator,
        carving_mask: &'a CarvingMask,
    ) -> Self {
        let min_y = generator.settings.min_y;
        let max_y = min_y + generator.settings.height;
        Self {
            chunks: RegionChunks::Single {
                chunk,
                height: None,
                written: false,
            },
            center,
            min_y,
            max_y,
            generator,
            carving_mask,
            biome_cache: std::cell::RefCell::new(PosMap::default()),
        }
    }

    /// Index du chunk contenant `(x, z)`, si dans la région.
    #[inline]
    fn index(&self, x: i32, z: i32) -> Option<usize> {
        match &self.chunks {
            RegionChunks::Multi { .. } => {
                let dx = (x >> 4) - self.center.0 + 1;
                let dz = (z >> 4) - self.center.1 + 1;
                if !(0..3).contains(&dx) || !(0..3).contains(&dz) {
                    return None;
                }
                Some((dx + dz * 3) as usize)
            }
            RegionChunks::Single { .. } => {
                if (x >> 4) == self.center.0 && (z >> 4) == self.center.1 {
                    Some(0)
                } else {
                    None
                }
            }
        }
    }

    /// `WorldGenRegion.getBlockState(pos)` (air hors région, documenté).
    pub fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < self.min_y || y >= self.max_y {
            return 0;
        }
        let Some(i) = self.index(x, z) else {
            return 0;
        };
        let lx = (x & 15) as usize;
        let ly = (y - self.min_y) as usize;
        let lz = (z & 15) as usize;
        match &self.chunks {
            RegionChunks::Multi { guards, .. } => guards[i].get_state(lx, ly, lz),
            RegionChunks::Single { chunk, .. } => chunk.get_state(lx, ly, lz),
        }
    }

    /// `WorldGenRegion.setBlock(pos, state, flags)` — écrit dans le chunk
    /// contenant la position (voisin compris), met à jour son heightmap.
    pub fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) -> bool {
        if y < self.min_y || y >= self.max_y {
            return false;
        }
        let Some(i) = self.index(x, z) else {
            return false;
        };
        let lx = (x & 15) as usize;
        let ly = (y - self.min_y) as usize;
        let lz = (z & 15) as usize;
        let min_y = self.min_y;
        match &mut self.chunks {
            RegionChunks::Multi {
                guards,
                heights,
                written,
                ..
            } => {
                let set_start = profile::begin();
                guards[i].set_state(lx, ly, lz, state);
                profile::record(profile::Scope::SetBlock, set_start);
                profile::add_block();
                written[i] = true;
                let height_start = profile::begin();
                if heights[i].is_none() {
                    heights[i] = Some(Heightmaps::prime(&guards[i], min_y));
                }
                if let Some(hm) = heights[i].as_mut() {
                    hm.update(&guards[i], lx, y, lz);
                }
                profile::record(profile::Scope::Heightmap, height_start);
            }
            RegionChunks::Single {
                chunk,
                height,
                written,
            } => {
                let set_start = profile::begin();
                chunk.set_state(lx, ly, lz, state);
                profile::record(profile::Scope::SetBlock, set_start);
                profile::add_block();
                *written = true;
                let height_start = profile::begin();
                if height.is_none() {
                    *height = Some(Heightmaps::prime(&*chunk, min_y));
                }
                if let Some(hm) = height.as_mut() {
                    hm.update(&*chunk, lx, y, lz);
                }
                profile::record(profile::Scope::Heightmap, height_start);
            }
        }
        true
    }

    /// `LevelHeightAccessor.getMinBuildHeight()`.
    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    /// `getMaxBuildHeight()` (exclusif).
    pub fn max_y(&self) -> i32 {
        self.max_y
    }

    /// `WorldGenLevel.isOutsideBuildHeight(y)`.
    pub fn is_outside_build_height(&self, y: i32) -> bool {
        y < self.min_y || y >= self.max_y
    }

    /// `WorldGenLevel.getHeight(type, x, z)` = `Heightmap.getFirstAvailable + 1`
    /// (premier `y` disponible au-dessus du bloc le plus haut ; `min_y` si
    /// aucun) — convention de `HeightmapPlacement`, `SeagrassFeature`, etc.
    pub fn get_height(&mut self, kind: HeightmapKind, x: i32, z: i32) -> i32 {
        let Some(i) = self.index(x, z) else {
            return self.min_y;
        };
        self.prime_heights(i);
        let min_y = self.min_y;
        match &self.chunks {
            RegionChunks::Multi { heights, .. } => heights[i]
                .as_ref()
                .map(|hm| hm.get_first_available(kind, (x & 15) as usize, (z & 15) as usize))
                .unwrap_or(min_y),
            RegionChunks::Single { height, .. } => height
                .as_ref()
                .map(|hm| hm.get_first_available(kind, (x & 15) as usize, (z & 15) as usize))
                .unwrap_or(min_y),
        }
    }

    /// `MultiNoiseBiomeSource.getNoiseBiome(quartX, quartY, quartZ)` mémoïsé.
    ///
    /// Le cache local évite les appels répétés d'une même feature ; en cas de
    /// défaut, la colonne quart est lue dans le cache partagé du générateur
    /// (`biome_quart_column`), déjà rempli par `region_biomes` : les
    /// `BiomeFilter` des features ne recalculent donc pas le bruit des biomes.
    pub fn biome_quart(&self, qx: i32, qy: i32, qz: i32) -> BiomeId {
        if let Some(biome) = self.biome_cache.borrow().get(&(qx, qy, qz)) {
            return *biome;
        }
        let column = self.generator.biome_quart_column(qx, qz);
        let min_quart_y = self.min_y >> 2;
        let biome = column
            .get((qy - min_quart_y) as usize)
            .copied()
            .unwrap_or_else(|| self.generator.biome_at_quart(qx, qy, qz));
        self.biome_cache.borrow_mut().insert((qx, qy, qz), biome);
        biome
    }

    /// `BiomeManager.getFiddledDistance` (LCG Java : le **premier** argument
    /// est l'état, le second l'addend). `chunk_gen::get_fiddled_distance`
    /// inverse les deux, ce qui décale le biome « fiddled » aux frontières de
    /// poches (BiomeFilter des features lush) ; on garde ici la sémantique
    /// exacte de `LinearCongruentialGenerator.next`.
    fn fiddled_distance(seed: i64, x: i32, y: i32, z: i32, dx: f64, dy: f64, dz: f64) -> f64 {
        let next = |state: i64, addend: i64| {
            state
                .wrapping_mul(
                    state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407),
                )
                .wrapping_add(addend)
        };
        let fiddle = |value: i64| {
            let d0 = (value >> 24).rem_euclid(1024) as f64 / 1024.0;
            (d0 - 0.5) * 0.9
        };
        let mut i = next(seed, x as i64);
        i = next(i, y as i64);
        i = next(i, z as i64);
        i = next(i, x as i64);
        i = next(i, y as i64);
        i = next(i, z as i64);
        let d0 = fiddle(i);
        i = next(i, seed);
        let d1 = fiddle(i);
        i = next(i, seed);
        let d2 = fiddle(i);
        (dz + d2) * (dz + d2) + (dy + d1) * (dy + d1) + (dx + d0) * (dx + d0)
    }

    /// `WorldGenLevel.getBiome(pos)` = `BiomeManager.getBiome` (fiddled, avec
    /// cache des cellules quart).
    pub fn biome_at(&self, x: i32, y: i32, z: i32) -> BiomeId {
        let i = x - 2;
        let j = y - 2;
        let k = z - 2;
        let l = i >> 2;
        let i1 = j >> 2;
        let j1 = k >> 2;
        let d0 = (i & 3) as f64 / 4.0;
        let d1 = (j & 3) as f64 / 4.0;
        let d2 = (k & 3) as f64 / 4.0;
        let mut best = 0usize;
        let mut best_distance = f64::INFINITY;
        for l1 in 0..8usize {
            let flag = (l1 & 4) == 0;
            let flag1 = (l1 & 2) == 0;
            let flag2 = (l1 & 1) == 0;
            let i2 = if flag { l } else { l + 1 };
            let j2 = if flag1 { i1 } else { i1 + 1 };
            let k2 = if flag2 { j1 } else { j1 + 1 };
            let d4 = if flag { d0 } else { d0 - 1.0 };
            let d5 = if flag1 { d1 } else { d1 - 1.0 };
            let d6 = if flag2 { d2 } else { d2 - 1.0 };
            let d7 = Self::fiddled_distance(self.generator.biome_zoom_seed, i2, j2, k2, d4, d5, d6);
            if best_distance > d7 {
                best = l1;
                best_distance = d7;
            }
        }
        let l2 = if best & 4 == 0 { l } else { l + 1 };
        let i3 = if best & 2 == 0 { i1 } else { i1 + 1 };
        let j3 = if best & 1 == 0 { j1 } else { j1 + 1 };
        self.biome_quart(l2, i3, j3)
    }

    /// `PlacementContext.getMinBuildHeight()`.
    pub fn generator(&self) -> &OverworldGenerator {
        self.generator
    }

    /// Positions marquées du masque de carving du chunk central (les positions
    /// d'un autre chunk n'ont pas de masque dans cette implémentation).
    pub fn carving_mask_positions(&self, chunk_x: i32, chunk_z: i32) -> Vec<Pos> {
        if (chunk_x, chunk_z) != self.center {
            return Vec::new();
        }
        self.carving_mask
            .stream(chunk_x, chunk_z)
            .into_iter()
            .map(|(x, y, z)| Pos::new(x, y, z))
            .collect()
    }

    fn prime_heights(&mut self, i: usize) {
        let min_y = self.min_y;
        match &mut self.chunks {
            RegionChunks::Multi { guards, heights, .. } => {
                if heights[i].is_none() {
                    heights[i] = Some(Heightmaps::prime(&guards[i], min_y));
                }
            }
            RegionChunks::Single { chunk, height, .. } => {
                if i == 0 && height.is_none() {
                    *height = Some(Heightmaps::prime(&*chunk, min_y));
                }
            }
        }
    }

    /// Chunks effectivement modifiés par la décoration (à re-mailler).
    pub fn written_chunks(&self) -> Vec<(i32, i32)> {
        match &self.chunks {
            RegionChunks::Multi {
                keys, written, ..
            } => written
                .iter()
                .enumerate()
                .filter(|(_, w)| **w)
                .map(|(i, _)| keys[i])
                .collect(),
            RegionChunks::Single { written, .. } => {
                if *written {
                    vec![self.center]
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// `EndGatewayFeature.place` : enregistre la configuration `exit`/`exact`
    /// de la passerelle posée dans le chunk qui la contient (coordonnées
    /// Vanilla), pour que le `World` crée son `EndGatewayState` après la
    /// décoration.
    pub fn record_end_gateway(
        &mut self,
        origin: Pos,
        exit: Option<(i32, i32, i32)>,
        exact: bool,
    ) {
        let Some(i) = self.index(origin.x, origin.z) else {
            return;
        };
        let entry = ((origin.x, origin.y, origin.z), exit, exact);
        match &mut self.chunks {
            RegionChunks::Multi { guards, .. } => {
                guards[i].pending_end_gateways.push(entry);
            }
            RegionChunks::Single { chunk, .. } => {
                chunk.pending_end_gateways.push(entry);
            }
        }
    }

    /// Vrai si le chunk central a été écrit.
    pub fn center_written(&self) -> bool {
        match &self.chunks {
            RegionChunks::Multi { written, .. } => written[4],
            RegionChunks::Single { written, .. } => *written,
        }
    }

    /// Nombre de blocs non-air de la région (diagnostic/tests).
    pub fn non_air_count(&self) -> usize {
        match &self.chunks {
            RegionChunks::Multi { guards, .. } => guards.iter().map(|g| g.non_air_count()).sum(),
            RegionChunks::Single { chunk, .. } => chunk.non_air_count(),
        }
    }
}

impl BlockGetter for WorldGenRegion<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        WorldGenRegion::get_state(self, x, y, z)
    }
    fn min_y(&self) -> i32 {
        self.min_y
    }
    fn max_y(&self) -> i32 {
        self.max_y
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Décoration d'un chunk
// ─────────────────────────────────────────────────────────────────────────────

/// `MC_DECOR_DEBUG=1` : traces de profilage/ordres (résolu une seule fois pour
/// ne pas payer un accès à l'environnement à chaque feature).
fn debug_enabled() -> bool {
    static DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DEBUG.get_or_init(|| std::env::var_os("MC_DECOR_DEBUG").is_some())
}

/// `WorldgenRandom.setDecorationSeed(levelSeed, x, z)`.
///
/// Vanilla : `new WorldgenRandom(new XoroshiroRandomSource(seed))` puis
/// `BitRandomSource.nextLong()` — **pas** `LegacyRandomSource.nextLong()` ni la
/// concaténation non signée de deux `next(32)` (cf. ci-dessous).
///
/// ⚠️ `BitRandomSource.nextLong()` n'est **pas** la concaténation naïve de deux
/// `next(32)` non signés : chaque moitié est un `int` Java **signé**, donc
/// `(long)j` vaut `j - 2^32` quand le bit 31 de `j` est posé. Le résultat est
/// `((long)i << 32) + (long)j` (addition 64 bits, retenue comprise) — d'où un
/// écart de `2^32` avec une composition non signée, qui décale la graine de
/// **tous les chunks non nuls** (les features d'un chunk se re-calent ensuite
/// via `setFeatureSeed`, donc le chunk (0,0) reste juste et masquait le bug).
pub fn set_decoration_seed(level_seed: i64, x: i32, z: i32) -> i64 {
    // `WorldgenRandom(new XoroshiroRandomSource(seed))` + `BitRandomSource`
    // (`nextLong` = deux moitiés 32 bits **signées**, cf. `Rng::Worldgen`).
    let mut rng = Rng::worldgen_seed(level_seed);
    let i = rng.next_long() | 1;
    let j = rng.next_long() | 1;
    // `WorldgenRandom.setDecorationSeed` :
    // `long k = (long)x * i + (long)z * j ^ seed;` — la somme est évaluée
    // avant le XOR (`+` lie plus fort que `^`), pas un XOR des deux produits.
    (x as i64)
        .wrapping_mul(i)
        .wrapping_add((z as i64).wrapping_mul(j))
        ^ level_seed
}

/// Biomes présents dans la région 3×3 (`LevelChunkSection.getBiomes().getAll`).
///
/// Scan **fidèle** : Vanilla parcourt les 4×4×4 cellules quart de **chaque
/// section verticale** des 9 chunks (`applyBiomeDecoration` →
/// `LevelChunkSection.getBiomes().getAll`), soit 3×3×4×4×96 = 13 824
/// échantillons ici. L'ancienne approximation (12 niveaux au centre, 3 autour
/// du niveau de la mer pour les voisins) ratait les poches `lush_caves`
/// profondes des chunks voisins, donc les features `moss_patch`/`cave_vines`
/// n'étaient jamais exécutées pour la région de (0,0). Le coût (~15 ms/chunk)
/// est accepté pour la parité.
pub fn region_biomes(region: &mut WorldGenRegion, center: (i32, i32)) -> Vec<BiomeId> {
    let mut set: Vec<BiomeId> = Vec::new();
    let min_y = region.min_y();
    let max_y = region.max_y();
    let min_quart_y = min_y >> 2;
    let max_quart_y = max_y >> 2;
    for dz in -1..=1 {
        for dx in -1..=1 {
            let min_x = (center.0 + dx) * CHUNK_SIZE_X as i32;
            let min_z = (center.1 + dz) * CHUNK_SIZE_Z as i32;
            for i in 0..4 {
                for j in 0..4 {
                    let qx = (min_x >> 2) + i;
                    let qz = (min_z >> 2) + j;
                    // Une seule évaluation de bruit par colonne quart, partagée
                    // entre les chunks voisins (cache générique, cf.
                    // `OverworldGenerator::biome_quart_column`). Le résultat
                    // reste exactement `biome_at_quart(qx, qy, qz)` pour chaque
                    // `qy`.
                    let column = region.generator().biome_quart_column(qx, qz);
                    for qy in min_quart_y..max_quart_y {
                        let biome = column
                            .get((qy - min_quart_y) as usize)
                            .copied()
                            .unwrap_or_else(|| region.biome_quart(qx, qy, qz));
                        if !set.contains(&biome) {
                            set.push(biome);
                        }
                    }
                }
            }
        }
    }
    set
}

/// `ChunkGenerator.applyBiomeDecoration` pour un chunk.
///
/// `biomes` : biomes présents dans la région 3×3 (approximation documentée,
/// cf. README). Renvoie le nombre de features posées.
pub fn decorate_chunk(
    region: &mut WorldGenRegion,
    registry: &FeatureRegistry,
    biomes: &[BiomeId],
    chunk_x: i32,
    chunk_z: i32,
) -> usize {
    // Diagnostic `MC_DECOR_DEBUG=1` : détail ms/feature (aucun coût sinon).
    let debug_profile = debug_enabled();
    let debug_start = std::time::Instant::now();
    let mut debug_features = 0usize;
    let mut debug_timings: Vec<(String, f64)> = Vec::new();
    let min_x = chunk_x * CHUNK_SIZE_X as i32;
    let min_z = chunk_z * CHUNK_SIZE_Z as i32;
    if debug_enabled() && chunk_x == 0 && chunk_z == 0 {
        for (step, data) in registry.steps.iter().enumerate() {
            let names: Vec<String> = data
                .features
                .iter()
                .enumerate()
                .map(|(i, pf)| format!("{i}:{}", pf.name.trim_start_matches("minecraft:")))
                .collect();
            eprintln!("[DECOR-LIST] step={step} {}", names.join(" "));
        }
    }
    let min_y = region.min_y();
    let decoration_seed = set_decoration_seed(region.generator().seed, min_x, min_z);
    let origin = Pos::new(min_x, min_y, min_z);
    let mut placed = 0usize;
    for step in 0..DECORATION_STEPS {
        // `intset` : indices des features des biomes présents, triés.
        let mut indices: Vec<usize> = Vec::new();
        for biome in biomes {
            if let Some(list) = registry
                .biome_steps
                .get(biome.0 as usize)
                .and_then(|steps| steps.get(step))
            {
                for uid in list {
                    // `biome_steps` stocke des identifiants inter-étapes
                    // (`feature_uid`) ; la graine et `steps[step]` utilisent
                    // l'index **dans l'étape**. Une feature listée par un biome
                    // à une autre étape que celle du `FeatureSorter` est posée à
                    // sa propre étape, pas ici.
                    if uid / FEATURE_UID_STRIDE != step {
                        continue;
                    }
                    let index = uid - feature_uid(step, 0);
                    if !indices.contains(&index) {
                        indices.push(index);
                    }
                }
            }
        }
        indices.sort_unstable();
        for index in indices {
            let Some(feature) = registry.step_features(step).get(index) else {
                continue;
            };
            // `worldgenrandom.setFeatureSeed(decorationSeed, index, step)`.
            let seed = decoration_seed
                .wrapping_add(index as i64)
                .wrapping_add(10_000i64.wrapping_mul(step as i64));
            // `applyBiomeDecoration` : `new WorldgenRandom(new
            // XoroshiroRandomSource(seed))`, sémantique `BitRandomSource`
            // (`next(bits)` = bits de poids fort du `nextLong`).
            let mut rng = Rng::worldgen_seed(seed);
            if debug_enabled() && feature.name.contains("ore_") {
                eprintln!(
                    "[DECOR-SEED] chunk=({chunk_x},{chunk_z}) {} step={step} index={index} decoration_seed={decoration_seed} feature_seed={seed}",
                    feature.name.trim_start_matches("minecraft:")
                );
            }
            let feature_start = std::time::Instant::now();
            if place_with_biome_check(
                region,
                registry,
                feature,
                feature_uid(step, index),
                &mut rng,
                origin,
            ) {
                placed += 1;
            }
            if debug_profile {
                let us = feature_start.elapsed().as_secs_f64() * 1e6;
                debug_timings.push((feature.name.clone(), us));
            }
            debug_features += 1;
        }
    }
    if debug_profile {
        debug_timings.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        let top: Vec<String> = debug_timings
            .iter()
            .take(8)
            .map(|(n, us)| format!("{}={:.0}us", n.trim_start_matches("minecraft:"), us))
            .collect();
        eprintln!(
            "[DECOR] chunk ({chunk_x},{chunk_z}) : {:.2} ms, {debug_features} features tentées, {placed} posées | {}",
            debug_start.elapsed().as_secs_f64() * 1000.0,
            top.join(" ")
        );
    }
    placed
}

/// `PlacedFeature.placeWithBiomeCheck(level, generator, random, pos)`.
pub fn place_with_biome_check(
    region: &mut WorldGenRegion,
    registry: &FeatureRegistry,
    placed: &PlacedFeature,
    global_index: usize,
    rng: &mut Rng,
    origin: Pos,
) -> bool {
    // `PlacedFeature.placeWithContext` : les modifiers forment un `Stream`
    // **paresseux** et `forEach(feature::place)` pose chaque position dès
    // qu'elle est produite. La feature (ex. `OreFeature`) consomme donc le RNG
    // *avant* que les modifiers ne produisent la position suivante — c'est ce
    // qui compte pour `count > 1` (cf. `applyBiomeDecoration`).
    let mut any = false;
    {
        let mut sink = |region: &mut WorldGenRegion, rng: &mut Rng, pos: Pos| -> bool {
            let ok = place_feature(&placed.feature, region, rng, pos);
            any |= ok;
            ok
        };
        apply_modifiers(
            &placed.placement,
            0,
            region,
            Some(registry),
            rng,
            origin,
            global_index,
            &mut sink,
        );
    }
    any
}

/// Évaluation paresseuse de la chaîne de modifiers (récursion, ordre Java).
///
/// `registry`/`global_index` servent au filtre `biome` ; `None` = placement
/// inline (aucun `BiomeFilter` dans ces listes, comme Java).
#[allow(clippy::too_many_arguments)]
fn apply_modifiers(
    mods: &[PlacementModifier],
    index: usize,
    region: &mut WorldGenRegion,
    registry: Option<&FeatureRegistry>,
    rng: &mut Rng,
    pos: Pos,
    global_index: usize,
    out: &mut dyn FnMut(&mut WorldGenRegion, &mut Rng, Pos) -> bool,
) {
    if index >= mods.len() {
        out(region, rng, pos);
        return;
    }
    let ctx = WorldGenContext {
        min_y: region.min_y(),
        height: region.max_y() - region.min_y(),
    };
    match &mods[index] {
        PlacementModifier::Count(count) => {
            let n = count.sample(rng);
            for _ in 0..n {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::RarityFilter(chance) => {
            if (rng.next_float() as f64) < 1.0 / (*chance).max(1) as f64 {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::InSquare => {
            let x = rng.next_int_bounded(16) + pos.x;
            let z = rng.next_int_bounded(16) + pos.z;
            apply_modifiers(
                mods,
                index + 1,
                region,
                registry,
                rng,
                Pos::new(x, pos.y, z),
                global_index,
                out,
            );
        }
        PlacementModifier::Heightmap(kind) => {
            let h = region.get_height(*kind, pos.x, pos.z);
            if h > region.min_y() {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    Pos::new(pos.x, h, pos.z),
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::HeightRange(height) => {
            let y = height.sample(rng, &ctx);
            apply_modifiers(
                mods,
                index + 1,
                region,
                registry,
                rng,
                Pos::new(pos.x, y, pos.z),
                global_index,
                out,
            );
        }
        PlacementModifier::Biome => {
            let biome = region.biome_at(pos.x, pos.y, pos.z);
            let allowed = match registry {
                Some(registry) => registry.biome_has_feature(biome, global_index),
                // Aucun `BiomeFilter` dans les placements inline (Java lève).
                None => true,
            };
            if allowed {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::BlockPredicateFilter(predicate) => {
            if predicate.test(region, pos.x, pos.y, pos.z) {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::RandomOffset { xz, y } => {
            let x = pos.x + xz.sample(rng);
            let yy = pos.y + y.sample(rng);
            let z = pos.z + xz.sample(rng);
            apply_modifiers(
                mods,
                index + 1,
                region,
                registry,
                rng,
                Pos::new(x, yy, z),
                global_index,
                out,
            );
        }
        PlacementModifier::CarvingMask => {
            let (cx, cz) = pos.chunk();
            for marked in region.carving_mask_positions(cx, cz) {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    marked,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::EnvironmentScan {
            direction,
            target,
            allowed,
            max_steps,
        } => {
            let mut current = pos;
            if !allowed.test(region, current.x, current.y, current.z) {
                return;
            }
            let mut i = 0;
            loop {
                if i < *max_steps {
                    if target.test(region, current.x, current.y, current.z) {
                        // Le filtre rend **une position** ; les modifiers
                        // suivants (`random_offset`, `biome`…) doivent encore
                        // s'appliquer (Vanilla : `Stream.flatMap`).
                        apply_modifiers(
                            mods,
                            index + 1,
                            region,
                            registry,
                            rng,
                            current,
                            global_index,
                            out,
                        );
                        return;
                    }
                    let (dx, dy, dz) = direction.step();
                    current = current.offset(dx, dy, dz);
                    if region.is_outside_build_height(current.y) {
                        return;
                    }
                    if allowed.test(region, current.x, current.y, current.z) {
                        i += 1;
                        continue;
                    }
                }
                if target.test(region, current.x, current.y, current.z) {
                    apply_modifiers(
                        mods,
                        index + 1,
                        region,
                        registry,
                        rng,
                        current,
                        global_index,
                        out,
                    );
                }
                return;
            }
        }
        PlacementModifier::SurfaceWaterDepthFilter(max_depth) => {
            let ocean = region.get_height(HeightmapKind::OceanFloor, pos.x, pos.z);
            let surface = region.get_height(HeightmapKind::WorldSurface, pos.x, pos.z);
            if surface - ocean <= *max_depth {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::SurfaceRelativeThresholdFilter {
            heightmap,
            min,
            max,
        } => {
            let h = region.get_height(*heightmap, pos.x, pos.z) as i64;
            if h + *min as i64 <= pos.y as i64 && pos.y as i64 <= h + *max as i64 {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::NoiseBasedCount {
            noise_to_count_ratio,
            noise_factor,
            noise_offset,
        } => {
            let d0 = super::biome::biome_info_noise().get_value(
                pos.x as f64 / noise_factor,
                pos.z as f64 / noise_factor,
                false,
            );
            let n = ((d0 + noise_offset) * *noise_to_count_ratio as f64).ceil() as i32;
            for _ in 0..n.max(0) {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::NoiseThresholdCount {
            noise_level,
            below_noise,
            above_noise,
        } => {
            let d0 = super::biome::biome_info_noise().get_value(
                pos.x as f64 / 200.0,
                pos.z as f64 / 200.0,
                false,
            );
            let n = if d0 < *noise_level {
                *below_noise
            } else {
                *above_noise
            };
            for _ in 0..n.max(0) {
                apply_modifiers(
                    mods,
                    index + 1,
                    region,
                    registry,
                    rng,
                    pos,
                    global_index,
                    out,
                );
            }
        }
        PlacementModifier::CountOnEveryLayer(count) => {
            let mut layer = 0;
            loop {
                let mut flag = false;
                let n = count.sample(rng);
                for _ in 0..n {
                    let x = rng.next_int_bounded(16) + pos.x;
                    let z = rng.next_int_bounded(16) + pos.z;
                    let h = region.get_height(HeightmapKind::MotionBlocking, x, z);
                    if let Some(y) = find_on_ground_y(region, x, h, z, layer) {
                        apply_modifiers(
                            mods,
                            index + 1,
                            region,
                            registry,
                            rng,
                            Pos::new(x, y, z),
                            global_index,
                            out,
                        );
                        flag = true;
                    }
                }
                layer += 1;
                if !flag {
                    break;
                }
            }
        }
        PlacementModifier::Unsupported(_) => {}
    }
}

/// `CountOnEveryLayerPlacement.findOnGroundYPosition`.
fn find_on_ground_y(
    region: &WorldGenRegion,
    x: i32,
    top_y: i32,
    z: i32,
    wanted_layer: i32,
) -> Option<i32> {
    let mut state = region.get_state(x, top_y, z);
    let mut count = 0;
    let mut y = top_y;
    while y >= region.min_y() + 1 {
        let below = region.get_state(x, y - 1, z);
        let below_block = block_of_state(below);
        if is_empty_state(below) == false
            && is_empty_state(state)
            && below_block != super::blocks::BLOCK_BEDROCK
        {
            if count == wanted_layer {
                return Some(y);
            }
            count += 1;
        }
        state = below;
        y -= 1;
    }
    None
}

/// `CountOnEveryLayerPlacement.isEmpty(state)`.
fn is_empty_state(state: u16) -> bool {
    let block = block_of_state(state);
    block == crate::world::chunk::BLOCK_AIR
        || block == super::blocks::BLOCK_WATER
        || block == super::blocks::BLOCK_LAVA
}

/// Pose une feature configurée (dispatch vers `tree`/`types`).
pub fn place_feature(
    feature: &ConfiguredFeature,
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
) -> bool {
    if debug_enabled() {
        if let ConfiguredFeature::Ore(config) = feature {
            let target = config
                .targets
                .first()
                .map(|(_, s)| {
                    crate::minecraft_data::block_name(crate::world::block::block_of_state(*s))
                })
                .unwrap_or("?");
            eprintln!(
                "[ORE] target={target} size={} origin=({},{},{})",
                config.size, origin.x, origin.y, origin.z
            );
        }
    }
    match feature {
        ConfiguredFeature::NoOp => false,
        ConfiguredFeature::Ore(config) => types::place_ore(region, rng, origin, config),
        ConfiguredFeature::ScatteredOre(config) => {
            types::place_scattered_ore(region, rng, origin, config)
        }
        ConfiguredFeature::Tree(config) => tree::place_tree(region, rng, origin, config),
        ConfiguredFeature::RandomPatch(config) => {
            types::place_random_patch(region, rng, origin, config)
        }
        ConfiguredFeature::SimpleBlock(config) => {
            types::place_simple_block(region, rng, origin, config)
        }
        ConfiguredFeature::BlockColumn(config) => {
            types::place_block_column(region, rng, origin, config)
        }
        ConfiguredFeature::BlockPile(config) => {
            types::place_block_pile(region, rng, origin, config)
        }
        ConfiguredFeature::Bamboo(probability) => {
            types::place_bamboo(region, rng, origin, *probability)
        }
        ConfiguredFeature::Lake(config) => types::place_lake(region, rng, origin, config),
        ConfiguredFeature::Seagrass(probability) => {
            types::place_seagrass(region, rng, origin, *probability)
        }
        ConfiguredFeature::Kelp => types::place_kelp(region, rng, origin),
        ConfiguredFeature::FreezeTopLayer => types::place_freeze_top_layer(region, origin),
        ConfiguredFeature::Disk(config) => types::place_disk(region, rng, origin, config),
        ConfiguredFeature::Spring(config) => types::place_spring(region, origin, config),
        ConfiguredFeature::SeaPickle(count) => types::place_sea_pickle(region, rng, origin, *count),
        ConfiguredFeature::Vines => types::place_vines(region, rng, origin),
        ConfiguredFeature::BlockBlob(state) => types::place_block_blob(region, rng, origin, *state),
        ConfiguredFeature::Iceberg(state) => iceberg::place_iceberg(region, rng, origin, *state),
        ConfiguredFeature::BlueIce => types::place_blue_ice(region, rng, origin),
        ConfiguredFeature::IceSpike => types::place_ice_spike(region, rng, origin),
        ConfiguredFeature::HugeMushroom { brown, config } => {
            types::place_huge_mushroom(region, rng, origin, config, *brown)
        }
        ConfiguredFeature::DesertWell => types::place_desert_well(region, rng, origin),
        ConfiguredFeature::MonsterRoom => types::place_monster_room(region, rng, origin),
        ConfiguredFeature::UnderwaterMagma(config) => {
            types::place_underwater_magma(region, rng, origin, config)
        }
        ConfiguredFeature::MultifaceGrowth(config) => {
            types::place_multiface_growth(region, rng, origin, config)
        }
        ConfiguredFeature::VegetationPatch(config) => {
            types::place_vegetation_patch(region, rng, origin, config)
        }
        // ── Nether (P7) ────────────────────────────────────────────────────
        ConfiguredFeature::GlowstoneBlob => types::place_glowstone_blob(region, rng, origin),
        ConfiguredFeature::HugeFungus(config) => {
            types::place_huge_fungus(region, rng, origin, config)
        }
        ConfiguredFeature::NetherForestVegetation(config) => {
            types::place_nether_forest_vegetation(region, rng, origin, config)
        }
        ConfiguredFeature::WeepingVines => types::place_weeping_vines(region, rng, origin),
        ConfiguredFeature::TwistingVines(config) => {
            types::place_twisting_vines(region, rng, origin, config)
        }
        ConfiguredFeature::BasaltPillar => types::place_basalt_pillar(region, rng, origin),
        ConfiguredFeature::BasaltColumns(config) => {
            types::place_basalt_columns(region, rng, origin, config)
        }
        ConfiguredFeature::Delta(config) => types::place_delta(region, rng, origin, config),
        ConfiguredFeature::ReplaceBlobs(config) => {
            types::place_replace_blobs(region, rng, origin, config)
        }
        // ── Overworld (P2d+) : features « manquantes » 1.20.1 ──────────────
        ConfiguredFeature::Geode(config) => geode::place_geode(region, rng, origin, config),
        ConfiguredFeature::DripstoneCluster(config) => {
            dripstone::place_dripstone_cluster(region, rng, origin, config)
        }
        ConfiguredFeature::LargeDripstone(config) => {
            dripstone::place_large_dripstone(region, rng, origin, config)
        }
        ConfiguredFeature::PointedDripstone(config) => {
            dripstone::place_small_dripstone(region, rng, origin, config)
        }
        ConfiguredFeature::SculkPatch(config) => {
            sculk::place_sculk_patch(region, rng, origin, config)
        }
        ConfiguredFeature::RootSystem(config) => {
            root_system::place_root_system(region, rng, origin, config)
        }
        ConfiguredFeature::CoralTree => corals::place_coral_tree(region, rng, origin),
        ConfiguredFeature::CoralClaw => corals::place_coral_claw(region, rng, origin),
        ConfiguredFeature::CoralMushroom => corals::place_coral_mushroom(region, rng, origin),
        ConfiguredFeature::Fossil(config) => fossil::place_fossil(region, rng, origin, config),
        // ── End (P8) ───────────────────────────────────────────────────────
        ConfiguredFeature::ChorusPlant(config) => {
            end::place_chorus_plant(region, rng, origin, config)
        }
        ConfiguredFeature::EndIsland(config) => end::place_end_island(region, rng, origin, config),
        ConfiguredFeature::EndSpike(config) => end::place_end_spike(region, rng, origin, config),
        ConfiguredFeature::EndGateway(config) => {
            end::place_end_gateway(region, rng, origin, config)
        }
        ConfiguredFeature::BonusChest => types::place_bonus_chest(region, rng, origin),
        ConfiguredFeature::VoidStartPlatform => {
            types::place_void_start_platform(region, origin)
        }
        ConfiguredFeature::RandomSelector(config) => {
            // `RandomSelectorFeature` : premier tirage < chance, sinon default.
            for (chance, inline) in &config.features {
                if rng.next_float() < *chance {
                    return place_inline(region, rng, origin, inline);
                }
            }
            place_inline(region, rng, origin, &config.default)
        }
        ConfiguredFeature::SimpleRandomSelector(list) => {
            if list.is_empty() {
                return false;
            }
            let index = rng.next_int_bounded(list.len() as i32) as usize;
            place_inline(region, rng, origin, &list[index])
        }
        ConfiguredFeature::RandomBooleanSelector {
            feature_true,
            feature_false,
        } => {
            let inline = if rng.next_boolean() {
                feature_true
            } else {
                feature_false
            };
            place_inline(region, rng, origin, inline)
        }
        ConfiguredFeature::Unsupported(_) => false,
    }
}

/// `PlacedFeature.place(level, generator, random, pos)` : applique la chaîne de
/// modifiers sans `BiomeFilter` (`PlacementContext` sans `BiomeCheck`) puis pose
/// la configured feature (utilisé par `FeaturePoolElement`).
pub fn place_placed_without_biome(
    region: &mut WorldGenRegion,
    placed: &PlacedFeature,
    rng: &mut Rng,
    origin: Pos,
) -> bool {
    let mut any = false;
    {
        let mut sink = |region: &mut WorldGenRegion, rng: &mut Rng, pos: Pos| -> bool {
            let ok = place_feature(&placed.feature, region, rng, pos);
            any |= ok;
            ok
        };
        apply_modifiers(
            &placed.placement,
            0,
            region,
            None,
            rng,
            origin,
            0,
            &mut sink,
        );
    }
    any
}

/// Pose une feature inline (`PlacedFeature` sans filtre de biome).
pub fn place_inline(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    inline: &InlineFeature,
) -> bool {
    let mut any = false;
    {
        let mut sink = |region: &mut WorldGenRegion, rng: &mut Rng, pos: Pos| -> bool {
            let ok = place_feature(&inline.feature, region, rng, pos);
            any |= ok;
            ok
        };
        apply_modifiers(
            &inline.placement,
            0,
            region,
            None,
            rng,
            origin,
            0,
            &mut sink,
        );
    }
    any
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    /// Tous les `configured_feature/*.json` du jar 1.20.1 se parsent : leurs
    /// 55 types (dont `bonus_chest` et `void_start_platform`) sont portés et
    /// aucun ne retombe sur `ConfiguredFeature::Unsupported`.
    #[test]
    fn all_vanilla_configured_features_parse_without_unsupported() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let root = std::path::PathBuf::from(super::super::router::DEFAULT_DATA_ROOT);
        let dir = root.join("configured_feature");
        let mut loader = ConfiguredLoader {
            root: root.clone(),
            cache: FastStringMap::default(),
            in_progress: Vec::new(),
            placed_cache: FastStringMap::default(),
            placed_in_progress: Vec::new(),
            unsupported: Vec::new(),
        };
        let mut files: Vec<_> = walkdir::WalkDir::new(&dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "configured_feature introuvables");
        let mut parsed = 0usize;
        for path in files {
            let text = std::fs::read_to_string(&path).expect("lecture configured_feature");
            let json: Value = serde_json::from_str(&text).expect("JSON configured_feature");
            let feature = loader.parse(&json).expect("parse configured_feature");
            assert!(
                !matches!(*feature, ConfiguredFeature::Unsupported(_)),
                "type non reconnu dans {}",
                path.display()
            );
            parsed += 1;
        }
        assert!(
            loader.unsupported.is_empty(),
            "types non portés : {:?}",
            loader.unsupported
        );
        assert!(parsed >= 50, "fichiers parsés : {parsed}");
    }

    /// Les tables rapides (`ChunkHasher`) donnent exactement les mêmes
    /// résultats que `HashMap`/`HashSet` par défaut, sans collision ni perte
    /// sur les clés de position, de biome quart et de nom de feature.
    #[test]
    fn caches_hachage_rapide_equivalents() {
        let mut old_pos: HashMap<(i32, i32, i32), BiomeId> = HashMap::new();
        let mut new_pos: PosMap<BiomeId> = PosMap::default();
        let mut old_str: HashMap<String, i32> = HashMap::new();
        let mut new_str: FastStringMap<i32> = FastStringMap::default();
        for i in 0..200i32 {
            let key = ((i % 7) * 4096 - 8192, i - 100, (i % 11) * 1024);
            let value = BiomeId(i as u16);
            old_pos.insert(key, value);
            new_pos.insert(key, value);
            let name = format!("minecraft:feature_{}", i % 64);
            old_str.insert(name.clone(), i);
            new_str.insert(name, i);
        }
        for i in 0..200i32 {
            let key = ((i % 7) * 4096 - 8192, i - 100, (i % 11) * 1024);
            assert_eq!(old_pos.get(&key), new_pos.get(&key));
            assert_eq!(new_pos.get(&key), Some(&BiomeId(i as u16)));
            let name = format!("minecraft:feature_{}", i % 64);
            assert_eq!(old_str.get(&name), new_str.get(&name));
            let last = (i % 64) + 64 * ((199 - (i % 64)) / 64);
            assert_eq!(new_str.get(&name), Some(&last));
        }
        assert_eq!(old_pos.len(), new_pos.len());
        assert_eq!(old_str.len(), new_str.len());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches dans le
    /// cache des biomes quart (`PosMap`, clé `(qx, qy, qz)`) sur 64 clés :
    /// `HashMap` SipHash par défaut contre `ChunkHasher`.
    /// `cargo test ... bench_biome_quart_cache_hachage -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_biome_quart_cache_hachage() {
        use std::collections::HashMap;
        use std::hash::BuildHasherDefault;
        use std::time::Instant;
        let keys: Vec<(i32, i32, i32)> = (0..64)
            .map(|i| ((i % 8) * 5 - 20, i / 8 - 4, (i % 7) * 5 - 15))
            .collect();
        let old: HashMap<(i32, i32, i32), BiomeId> =
            keys.iter().enumerate().map(|(i, &k)| (k, BiomeId(i as u16))).collect();
        let new: PosMap<BiomeId> =
            keys.iter().enumerate().map(|(i, &k)| (k, BiomeId(i as u16))).collect();
        const N: usize = 200_000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                std::hint::black_box(old.get(&keys[i & 63]));
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            for i in 0..N {
                std::hint::black_box(new.get(&keys[i & 63]));
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let _ = BuildHasherDefault::<crate::world::world::ChunkHasher>::default();
        eprintln!(
            "[bench biome quart cache] {N} recherches : SipHash {best_old:.3} ms → ChunkHasher {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}
