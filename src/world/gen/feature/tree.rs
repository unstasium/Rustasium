//! Port de `TreeFeature` + `trunkplacers/*` + `foliageplacers/*` +
//! `treedecorators/*` + `featuresize/*` (1.20.1).
//!
//! Les configurations viennent des `configured_feature/*.json` (arbre vanilla,
//! variantes `_bees`, mangrove, cerisier, taïga…) : `trunk_provider`,
//! `trunk_placer`, `foliage_provider`, `foliage_placer`, `minimum_size`,
//! `decorators`, `dirt_provider`, `ignore_vines`, `force_dirt`.
//!
//! `TreeFeature.updateLeaves` est porté : après les décorateurs, la propriété
//! `distance` (1..7) est écrite sur les feuilles par parcours en largeur depuis
//! les troncs (`#minecraft:logs` = distance 0), en respectant les blocs déjà
//! pleins (racines, blocs des décorateurs) et sans jamais dépasser 7. Les
//! feuilles générées restent `persistent=false` (état par défaut des configs).
//! Le `root_placer` (mangrove) est porté
//! (`RootPlacer`/`MangroveRootPlacer`/`AboveRootPlacement`) : racines
//! `mangrove_roots`/`muddy_mangrove_roots` autour du tronc, avec l'état
//! `waterlogged` calculé comme `BlockStateBase.isFluidAtPosition`.
//!
//! `TreeFeature.place` applique ensuite `StructureTemplate.updateShapeAtEdge`
//! sur le `DiscreteVoxelShape` retourné par `updateLeaves`
//! (`super::super::shape_update`), comme Vanilla : les blocs voisins au bord
//! de l'arbre (barrières, murets, escaliers, vignes…) sont mis à jour.

use std::collections::HashSet;
use std::hash::BuildHasherDefault;

use serde_json::Value;

use super::super::block_predicate::Dir;
use super::super::blocks::BLOCK_MYCELIUM;
use super::super::mth;
use super::super::rng::{random_between_inclusive, Rng};
use super::super::shape_update::{
    update_shape_at_edge, DiscreteVoxelShape,
};
use super::super::state_provider::{parse_state_provider, BlockStateProvider};
use super::super::tags;
use super::super::structure::bounding::BoundingBox;
use super::super::value_providers::{parse_int_provider, IntProvider};
use super::{ConfiguredLoader, Pos, WorldGenRegion};
use crate::world::block::{block_of_state, property, state_with, state_with_over};
use crate::world::chunk::BLOCK_GRASS_BLOCK;
use crate::world::world::ChunkHasher;

/// Ensemble de positions de feuillage/arbre à hachage rapide (`ChunkHasher`) :
/// consulté pour chaque feuille et chaque pas du BFS `updateLeaves`.
type PosSet = HashSet<Pos, BuildHasherDefault<ChunkHasher>>;

/// `TreeConfiguration`.
#[derive(Clone, Debug)]
pub struct TreeConfig {
    pub trunk_provider: BlockStateProvider,
    pub trunk_placer: TrunkPlacer,
    pub foliage_provider: BlockStateProvider,
    pub foliage_placer: FoliagePlacer,
    pub dirt_provider: BlockStateProvider,
    pub minimum_size: FeatureSize,
    pub decorators: Vec<TreeDecorator>,
    pub ignore_vines: bool,
    pub force_dirt: bool,
    /// `root_placer` (mangrove) : racines posées avant le tronc.
    pub root_placer: Option<RootPlacer>,
}

/// `RootPlacer` : racines d'un arbre, posées autour de l'origine du tronc.
#[derive(Clone, Debug)]
pub struct RootPlacer {
    pub trunk_offset_y: IntProvider,
    pub root_provider: BlockStateProvider,
    pub above_root_placement: Option<AboveRootPlacement>,
    /// `MangroveRootPlacement` (seul type de `RootPlacer` de vanilla 1.20.1).
    pub mangrove_root_placement: MangroveRootPlacement,
}

/// `AboveRootPlacement` : bloc optionnel (mousse) au-dessus d'une racine.
#[derive(Clone, Debug)]
pub struct AboveRootPlacement {
    pub above_root_provider: BlockStateProvider,
    pub above_root_placement_chance: f32,
}

/// `MangroveRootPlacement`.
#[derive(Clone, Debug)]
pub struct MangroveRootPlacement {
    pub can_grow_through: Vec<u16>,
    pub muddy_roots_in: Vec<u16>,
    pub muddy_roots_provider: BlockStateProvider,
    pub max_root_width: i32,
    pub max_root_length: i32,
    pub random_skew_chance: f32,
}

/// `TrunkPlacer` (types référencés par les biomes de l'overworld).
#[derive(Clone, Debug)]
pub enum TrunkPlacer {
    Straight(TrunkParts),
    Fancy(TrunkParts),
    DarkOak(TrunkParts),
    Giant(TrunkParts),
    MegaJungle(TrunkParts),
    Cherry {
        parts: TrunkParts,
        branch_count: IntProvider,
        branch_horizontal_length: IntProvider,
        branch_start_offset_from_top_min: i32,
        branch_start_offset_from_top_max: i32,
        branch_end_offset_from_top: IntProvider,
    },
    Forking(TrunkParts),
    UpwardsBranching {
        parts: TrunkParts,
        extra_branch_steps: IntProvider,
        place_branch_per_log_probability: f32,
        extra_branch_length: IntProvider,
        can_grow_through: Vec<u16>,
    },
    Bending {
        parts: TrunkParts,
        min_height_for_leaves: i32,
        bend_length: IntProvider,
    },
}

/// `base_height`/`height_rand_a`/`height_rand_b` communs.
#[derive(Clone, Copy, Debug)]
pub struct TrunkParts {
    pub base_height: i32,
    pub height_rand_a: i32,
    pub height_rand_b: i32,
}

impl TrunkParts {
    /// `TrunkPlacer.getTreeHeight(random)`.
    fn tree_height(&self, rng: &mut Rng) -> i32 {
        self.base_height
            + rng.next_int_bounded(self.height_rand_a + 1)
            + rng.next_int_bounded(self.height_rand_b + 1)
    }
}

/// `FoliagePlacer`.
#[derive(Clone, Debug)]
pub enum FoliagePlacer {
    Blob {
        radius: IntProvider,
        offset: IntProvider,
        height: i32,
    },
    Fancy {
        radius: IntProvider,
        offset: IntProvider,
        height: i32,
    },
    Spruce {
        radius: IntProvider,
        offset: IntProvider,
        trunk_height: IntProvider,
    },
    Pine {
        radius: IntProvider,
        offset: IntProvider,
        height: IntProvider,
    },
    MegaPine {
        radius: IntProvider,
        offset: IntProvider,
        crown_height: IntProvider,
    },
    MegaJungle {
        radius: IntProvider,
        offset: IntProvider,
        height: i32,
    },
    Acacia {
        radius: IntProvider,
        offset: IntProvider,
    },
    DarkOak {
        radius: IntProvider,
        offset: IntProvider,
    },
    RandomSpread {
        radius: IntProvider,
        offset: IntProvider,
        foliage_height: IntProvider,
        leaf_placement_attempts: i32,
    },
    Bush {
        radius: IntProvider,
        offset: IntProvider,
        height: i32,
    },
    Cherry {
        radius: IntProvider,
        offset: IntProvider,
        height: IntProvider,
        wide_bottom_layer_hole_chance: f32,
        corner_hole_chance: f32,
        hanging_leaves_chance: f32,
        hanging_leaves_extension_chance: f32,
    },
}

/// `FoliagePlacer.shouldSkipLocation` par type (les paramètres sont signés,
/// `shouldSkipLocationSigned` applique la conversion abs/double-tronc).
#[derive(Clone, Copy, Debug)]
enum SkipKind {
    Blob,
    Fancy,
    Spruce,
    Pine,
    MegaPine,
    MegaJungle,
    Acacia,
    DarkOak,
    Bush,
    Cherry {
        wide_bottom_layer_hole_chance: f32,
        corner_hole_chance: f32,
    },
}

impl SkipKind {
    /// `FoliagePlacer.shouldSkipLocationSigned` puis `shouldSkipLocation`.
    fn should_skip(
        &self,
        rng: &mut Rng,
        sx: i32,
        sy: i32,
        sz: i32,
        r: i32,
        double_trunk: bool,
    ) -> bool {
        // DarkOakFoliagePlacer override `shouldSkipLocationSigned`.
        if let SkipKind::DarkOak = self {
            let skip_signed = if sy != 0 || !double_trunk {
                false
            } else {
                !((sx != -r && sx < r) || (sz != -r && sz < r))
            };
            if skip_signed {
                return true;
            }
        }
        let (dx, dz) = if double_trunk {
            (sx.abs().min((sx - 1).abs()), sz.abs().min((sz - 1).abs()))
        } else {
            (sx.abs(), sz.abs())
        };
        match self {
            SkipKind::Blob => dx == r && dz == r && (rng.next_int_bounded(2) == 0 || sy == 0),
            SkipKind::Fancy => {
                mth::square_f(dx as f32 + 0.5) + mth::square_f(dz as f32 + 0.5) > (r * r) as f32
            }
            SkipKind::Spruce | SkipKind::Pine => dx == r && dz == r && r > 0,
            SkipKind::MegaPine | SkipKind::MegaJungle => dx + dz >= 7 || dx * dx + dz * dz > r * r,
            SkipKind::Acacia => {
                if sy == 0 {
                    (dx > 1 || dz > 1) && dx != 0 && dz != 0
                } else {
                    dx == r && dz == r && r > 0
                }
            }
            SkipKind::DarkOak => {
                if sy == -1 && !double_trunk {
                    dx == r && dz == r
                } else if sy == 1 {
                    dx + dz > r * 2 - 2
                } else {
                    false
                }
            }
            SkipKind::Bush => dx == r && dz == r && rng.next_int_bounded(2) == 0,
            SkipKind::Cherry {
                wide_bottom_layer_hole_chance,
                corner_hole_chance,
            } => {
                if sy == -1
                    && (dx == r || dz == r)
                    && rng.next_float() < *wide_bottom_layer_hole_chance
                {
                    return true;
                }
                let flag = dx == r && dz == r;
                let flag1 = r > 2;
                if flag1 {
                    flag || (dx + dz > r * 2 - 2 && rng.next_float() < *corner_hole_chance)
                } else {
                    flag && rng.next_float() < *corner_hole_chance
                }
            }
        }
    }
}

/// `FeatureSize` (`minimum_size`).
#[derive(Clone, Copy, Debug)]
pub enum FeatureSize {
    TwoLayers {
        limit: i32,
        lower_size: i32,
        upper_size: i32,
    },
    ThreeLayers {
        limit: i32,
        lower_size: i32,
        middle_size: i32,
        upper_limit: i32,
        upper_size: i32,
    },
}

impl FeatureSize {
    /// `FeatureSize.getSizeAtHeight(treeHeight, y)`.
    fn size_at_height(&self, tree_height: i32, y: i32) -> i32 {
        let _ = tree_height;
        match self {
            FeatureSize::TwoLayers {
                limit,
                lower_size,
                upper_size,
            } => {
                if y < *limit {
                    *lower_size
                } else {
                    *upper_size
                }
            }
            FeatureSize::ThreeLayers {
                limit,
                lower_size,
                middle_size,
                upper_limit,
                upper_size,
            } => {
                if y < *limit {
                    *lower_size
                } else if y >= *upper_limit {
                    *upper_size
                } else {
                    *middle_size
                }
            }
        }
    }

    /// `FeatureSize.minClippedHeight()`.
    fn min_clipped_height(&self) -> Option<i32> {
        match self {
            FeatureSize::TwoLayers { .. } => None,
            FeatureSize::ThreeLayers { limit, .. } => Some(*limit),
        }
    }
}

/// `TreeDecorator`.
#[derive(Clone, Debug)]
pub enum TreeDecorator {
    TrunkVine,
    LeaveVine {
        probability: f32,
    },
    Cocoa {
        probability: f32,
    },
    AlterGround {
        provider: BlockStateProvider,
    },
    AttachedToLeaves {
        probability: f32,
        exclusion_radius_xz: i32,
        exclusion_radius_y: i32,
        block_provider: BlockStateProvider,
        required_empty_blocks: i32,
        directions: Vec<Dir>,
    },
    Beehive {
        probability: f32,
    },
}

/// Parse `TreeConfiguration`.
pub fn parse_tree_config(
    loader: &mut ConfiguredLoader,
    config: &Value,
) -> Result<TreeConfig, String> {
    let _ = loader;
    let trunk_provider = parse_state_provider(
        config
            .get("trunk_provider")
            .ok_or("tree sans trunk_provider")?,
    )?;
    let trunk_placer =
        parse_trunk_placer(config.get("trunk_placer").ok_or("tree sans trunk_placer")?)?;
    let foliage_provider = parse_state_provider(
        config
            .get("foliage_provider")
            .ok_or("tree sans foliage_provider")?,
    )?;
    let foliage_placer = parse_foliage_placer(
        config
            .get("foliage_placer")
            .ok_or("tree sans foliage_placer")?,
    )?;
    let dirt_provider = parse_state_provider(
        config
            .get("dirt_provider")
            .ok_or("tree sans dirt_provider")?,
    )?;
    let minimum_size =
        parse_feature_size(config.get("minimum_size").ok_or("tree sans minimum_size")?)?;
    let mut decorators = Vec::new();
    if let Some(list) = config.get("decorators").and_then(|v| v.as_array()) {
        for entry in list {
            decorators.push(parse_decorator(entry)?);
        }
    }
    let root_placer = match config.get("root_placer") {
        Some(v) => Some(parse_root_placer(v)?),
        None => None,
    };
    Ok(TreeConfig {
        trunk_provider,
        trunk_placer,
        foliage_provider,
        foliage_placer,
        dirt_provider,
        minimum_size,
        decorators,
        ignore_vines: config
            .get("ignore_vines")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        force_dirt: config
            .get("force_dirt")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        root_placer,
    })
}

/// Parse `RootPlacer` (`mangrove_root_placer` uniquement en 1.20.1).
fn parse_root_placer(v: &Value) -> Result<RootPlacer, String> {
    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("root_placer sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    if short != "mangrove_root_placer" {
        return Err(format!("RootPlacer non supporté : {short}"));
    }
    let trunk_offset_y = parse_int_provider(
        v.get("trunk_offset_y")
            .ok_or("root_placer sans trunk_offset_y")?,
    )?;
    let root_provider = parse_state_provider(
        v.get("root_provider")
            .ok_or("root_placer sans root_provider")?,
    )?;
    let above_root_placement = match v.get("above_root_placement") {
        Some(above) => Some(AboveRootPlacement {
            above_root_provider: parse_state_provider(
                above
                    .get("above_root_provider")
                    .ok_or("above_root_placement sans above_root_provider")?,
            )?,
            above_root_placement_chance: above
                .get("above_root_placement_chance")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
        }),
        None => None,
    };
    let placement = v
        .get("mangrove_root_placement")
        .ok_or("mangrove_root_placer sans mangrove_root_placement")?;
    let get_int = |name: &str| placement.get(name).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    Ok(RootPlacer {
        trunk_offset_y,
        root_provider,
        above_root_placement,
        mangrove_root_placement: MangroveRootPlacement {
            can_grow_through: super::super::block_predicate::parse_block_list(
                placement.get("can_grow_through"),
            )?,
            muddy_roots_in: super::super::block_predicate::parse_block_list(
                placement.get("muddy_roots_in"),
            )?,
            muddy_roots_provider: parse_state_provider(
                placement
                    .get("muddy_roots_provider")
                    .ok_or("mangrove_root_placement sans muddy_roots_provider")?,
            )?,
            max_root_width: get_int("max_root_width"),
            max_root_length: get_int("max_root_length"),
            random_skew_chance: placement
                .get("random_skew_chance")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
        },
    })
}

fn parse_trunk_parts(v: &Value) -> TrunkParts {
    let get = |name: &str| v.get(name).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    TrunkParts {
        base_height: get("base_height"),
        height_rand_a: get("height_rand_a"),
        height_rand_b: get("height_rand_b"),
    }
}

fn parse_trunk_placer(v: &Value) -> Result<TrunkPlacer, String> {
    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("trunk_placer sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    let parts = parse_trunk_parts(v);
    Ok(match short {
        "straight_trunk_placer" => TrunkPlacer::Straight(parts),
        "fancy_trunk_placer" => TrunkPlacer::Fancy(parts),
        "dark_oak_trunk_placer" => TrunkPlacer::DarkOak(parts),
        "giant_trunk_placer" => TrunkPlacer::Giant(parts),
        "mega_jungle_trunk_placer" => TrunkPlacer::MegaJungle(parts),
        "cherry_trunk_placer" => TrunkPlacer::Cherry {
            parts,
            branch_count: parse_int_provider(
                v.get("branch_count").ok_or("cherry sans branch_count")?,
            )?,
            branch_horizontal_length: parse_int_provider(
                v.get("branch_horizontal_length")
                    .ok_or("cherry sans branch_horizontal_length")?,
            )?,
            branch_start_offset_from_top_min: v
                .get("branch_start_offset_from_top")
                .and_then(|b| b.get("min_inclusive"))
                .and_then(|x| x.as_i64())
                .unwrap_or(-1) as i32,
            branch_start_offset_from_top_max: v
                .get("branch_start_offset_from_top")
                .and_then(|b| b.get("max_inclusive"))
                .and_then(|x| x.as_i64())
                .unwrap_or(0) as i32,
            branch_end_offset_from_top: parse_int_provider(
                v.get("branch_end_offset_from_top")
                    .ok_or("cherry sans branch_end_offset_from_top")?,
            )?,
        },
        "forking_trunk_placer" => TrunkPlacer::Forking(parts),
        "upwards_branching_trunk_placer" => TrunkPlacer::UpwardsBranching {
            parts,
            extra_branch_steps: parse_int_provider(
                v.get("extra_branch_steps")
                    .ok_or("upwards_branching sans extra_branch_steps")?,
            )?,
            place_branch_per_log_probability: v
                .get("place_branch_per_log_probability")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
            extra_branch_length: parse_int_provider(
                v.get("extra_branch_length")
                    .ok_or("upwards_branching sans extra_branch_length")?,
            )?,
            can_grow_through: match v.get("can_grow_through") {
                Some(v) => super::super::block_predicate::parse_block_list(Some(v))?,
                None => Vec::new(),
            },
        },
        "bending_trunk_placer" => TrunkPlacer::Bending {
            parts,
            min_height_for_leaves: v
                .get("min_height_for_leaves")
                .and_then(|x| x.as_i64())
                .unwrap_or(1) as i32,
            bend_length: parse_int_provider(
                v.get("bend_length").ok_or("bending sans bend_length")?,
            )?,
        },
        other => return Err(format!("TrunkPlacer non supporté : {other}")),
    })
}

fn parse_foliage_placer(v: &Value) -> Result<FoliagePlacer, String> {
    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("foliage_placer sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    let radius = parse_int_provider(v.get("radius").ok_or("foliage sans radius")?)?;
    let offset = parse_int_provider(v.get("offset").ok_or("foliage sans offset")?)?;
    Ok(match short {
        "blob_foliage_placer" => FoliagePlacer::Blob {
            radius,
            offset,
            height: v.get("height").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        },
        "fancy_foliage_placer" => FoliagePlacer::Fancy {
            radius,
            offset,
            height: v.get("height").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        },
        "spruce_foliage_placer" => FoliagePlacer::Spruce {
            radius,
            offset,
            trunk_height: parse_int_provider(
                v.get("trunk_height").ok_or("spruce sans trunk_height")?,
            )?,
        },
        "pine_foliage_placer" => FoliagePlacer::Pine {
            radius,
            offset,
            height: parse_int_provider(v.get("height").ok_or("pine sans height")?)?,
        },
        "mega_pine_foliage_placer" => FoliagePlacer::MegaPine {
            radius,
            offset,
            crown_height: parse_int_provider(
                v.get("crown_height").ok_or("mega_pine sans crown_height")?,
            )?,
        },
        // `FoliagePlacerType.MEGA_JUNGLE_FOLIAGE_PLACER` est enregistré sous
        // l'id JSON `minecraft:jungle_foliage_placer` (1.20.1).
        "mega_jungle_foliage_placer" | "jungle_foliage_placer" => FoliagePlacer::MegaJungle {
            radius,
            offset,
            height: v.get("height").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        },
        "acacia_foliage_placer" => FoliagePlacer::Acacia { radius, offset },
        "dark_oak_foliage_placer" => FoliagePlacer::DarkOak { radius, offset },
        "random_spread_foliage_placer" => FoliagePlacer::RandomSpread {
            radius,
            offset,
            foliage_height: parse_int_provider(
                v.get("foliage_height")
                    .ok_or("random_spread sans foliage_height")?,
            )?,
            leaf_placement_attempts: v
                .get("leaf_placement_attempts")
                .and_then(|x| x.as_i64())
                .unwrap_or(0) as i32,
        },
        "bush_foliage_placer" => FoliagePlacer::Bush {
            radius,
            offset,
            height: v.get("height").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        },
        "cherry_foliage_placer" => FoliagePlacer::Cherry {
            radius,
            offset,
            height: parse_int_provider(v.get("height").ok_or("cherry sans height")?)?,
            wide_bottom_layer_hole_chance: v
                .get("wide_bottom_layer_hole_chance")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
            corner_hole_chance: v
                .get("corner_hole_chance")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
            hanging_leaves_chance: v
                .get("hanging_leaves_chance")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
            hanging_leaves_extension_chance: v
                .get("hanging_leaves_extension_chance")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0) as f32,
        },
        other => return Err(format!("FoliagePlacer non supporté : {other}")),
    })
}

fn parse_feature_size(v: &Value) -> Result<FeatureSize, String> {
    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("minimum_size sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    let get = |name: &str| v.get(name).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    Ok(match short {
        "two_layers_feature_size" => FeatureSize::TwoLayers {
            limit: get("limit"),
            lower_size: get("lower_size"),
            upper_size: get("upper_size"),
        },
        "three_layers_feature_size" => FeatureSize::ThreeLayers {
            limit: get("limit"),
            lower_size: get("lower_size"),
            middle_size: get("middle_size"),
            upper_limit: get("upper_limit"),
            upper_size: get("upper_size"),
        },
        other => return Err(format!("FeatureSize non supporté : {other}")),
    })
}

fn parse_decorator(v: &Value) -> Result<TreeDecorator, String> {
    let ty = v
        .get("type")
        .and_then(|t| t.as_str())
        .ok_or("decorator sans type")?;
    let short = ty.strip_prefix("minecraft:").unwrap_or(ty);
    Ok(match short {
        "trunk_vine" => TreeDecorator::TrunkVine,
        "leave_vine" => TreeDecorator::LeaveVine {
            probability: v.get("probability").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        },
        "cocoa" => TreeDecorator::Cocoa {
            probability: v.get("probability").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        },
        "alter_ground" => TreeDecorator::AlterGround {
            provider: parse_state_provider(v.get("provider").ok_or("alter_ground sans provider")?)?,
        },
        "attached_to_leaves" => TreeDecorator::AttachedToLeaves {
            probability: v.get("probability").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
            exclusion_radius_xz: v
                .get("exclusion_radius_xz")
                .and_then(|x| x.as_i64())
                .unwrap_or(0) as i32,
            exclusion_radius_y: v
                .get("exclusion_radius_y")
                .and_then(|x| x.as_i64())
                .unwrap_or(0) as i32,
            block_provider: parse_state_provider(
                v.get("block_provider")
                    .ok_or("attached_to_leaves sans block_provider")?,
            )?,
            required_empty_blocks: v
                .get("required_empty_blocks")
                .and_then(|x| x.as_i64())
                .unwrap_or(1) as i32,
            directions: v
                .get("directions")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|d| d.as_str())
                        .map(|d| match d {
                            "down" => Dir::Down,
                            "up" => Dir::Up,
                            "north" => Dir::North,
                            "south" => Dir::South,
                            "west" => Dir::West,
                            _ => Dir::East,
                        })
                        .collect()
                })
                .unwrap_or_default(),
        },
        "beehive" => TreeDecorator::Beehive {
            probability: v.get("probability").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        },
        other => return Err(format!("TreeDecorator non supporté : {other}")),
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// RootPlacer (mangrove)
// ─────────────────────────────────────────────────────────────────────────────

impl RootPlacer {
    /// `RootPlacer.getTrunkOrigin` : origine du tronc décalée vers le haut.
    fn trunk_origin(&self, rng: &mut Rng, origin: Pos) -> Pos {
        origin.above(self.trunk_offset_y.sample(rng))
    }

    /// `RootPlacer.canPlaceRoot` surchargé par `MangroveRootPlacer`
    /// (`validTreePos` ou `#mangrove_roots_can_grow_through`).
    fn can_place_root(&self, region: &WorldGenRegion, pos: Pos) -> bool {
        valid_tree_pos(region, pos)
            || self
                .mangrove_root_placement
                .can_grow_through
                .contains(&block_of_state(region.get_state(pos.x, pos.y, pos.z)))
    }

    /// `BlockStateBase.isFluidAtPosition(pos, fluid -> fluid.is(WATER))` :
    /// le moteur représente l'eau par le bloc `water` (et `bubble_column`),
    /// ou par la propriété `waterlogged` d'un bloc hôte.
    fn is_water_at(region: &WorldGenRegion, pos: Pos) -> bool {
        let state = region.get_state(pos.x, pos.y, pos.z);
        matches!(
            crate::minecraft_data::block_name(block_of_state(state)),
            "water" | "bubble_column"
        ) || property(state, "waterlogged") == Some("true")
    }

    /// `RootPlacer.getPotentiallyWaterloggedState`.
    fn potentially_waterlogged(region: &WorldGenRegion, pos: Pos, state: u16) -> u16 {
        if property(state, "waterlogged").is_some() {
            let wet = if Self::is_water_at(region, pos) {
                "true"
            } else {
                "false"
            };
            state_with_over(state, &[("waterlogged", wet)]).unwrap_or(state)
        } else {
            state
        }
    }

    /// `MangroveRootPlacer.placeRoot` : `muddy_mangrove_roots` dans le mud,
    /// sinon `RootPlacer.placeRoot`. Enregistre les positions posées pour
    /// `updateLeaves` (`BiConsumer` racine de `TreeFeature.place`).
    fn place_root(
        &self,
        region: &mut WorldGenRegion,
        rng: &mut Rng,
        pos: Pos,
        placed: &mut Vec<Pos>,
    ) {
        let placement = &self.mangrove_root_placement;
        let current = block_of_state(region.get_state(pos.x, pos.y, pos.z));
        if placement.muddy_roots_in.contains(&current) {
            let state = placement
                .muddy_roots_provider
                .get_state(rng, pos.x, pos.y, pos.z);
            let state = Self::potentially_waterlogged(region, pos, state);
            region.set_state(pos.x, pos.y, pos.z, state);
            placed.push(pos);
            return;
        }
        // `RootPlacer.placeRoot`.
        if valid_tree_pos(region, pos) {
            let state = self.root_provider.get_state(rng, pos.x, pos.y, pos.z);
            let state = Self::potentially_waterlogged(region, pos, state);
            region.set_state(pos.x, pos.y, pos.z, state);
            placed.push(pos);
            if let Some(above) = &self.above_root_placement {
                let above_pos = pos.above(1);
                if rng.next_float() < above.above_root_placement_chance
                    && crate::world::block::is_air_state(region.get_state(
                        above_pos.x,
                        above_pos.y,
                        above_pos.z,
                    ))
                {
                    let state = above.above_root_provider.get_state(
                        rng,
                        above_pos.x,
                        above_pos.y,
                        above_pos.z,
                    );
                    let state = Self::potentially_waterlogged(region, above_pos, state);
                    region.set_state(above_pos.x, above_pos.y, above_pos.z, state);
                    placed.push(above_pos);
                }
            }
        }
    }

    /// `MangroveRootPlacer.potentialRootPositions`.
    fn potential_root_positions(
        &self,
        pos: Pos,
        (dx, dz): (i32, i32),
        rng: &mut Rng,
        trunk: Pos,
    ) -> Vec<Pos> {
        let below = pos.below();
        let side = pos.offset(dx, 0, dz);
        let distance = (pos.x - trunk.x).abs() + (pos.y - trunk.y).abs() + (pos.z - trunk.z).abs();
        let width = self.mangrove_root_placement.max_root_width;
        let skew = self.mangrove_root_placement.random_skew_chance;
        if distance > width - 3 && distance <= width {
            if rng.next_float() < skew {
                vec![below, side.below()]
            } else {
                vec![below]
            }
        } else if distance > width {
            vec![below]
        } else if rng.next_float() < skew {
            vec![below]
        } else if rng.next_boolean() {
            vec![side]
        } else {
            vec![below]
        }
    }

    /// `MangroveRootPlacer.simulateRoots` (récursif, direction horizontale
    /// conservée sur toute la longueur de la racine).
    fn simulate_roots(
        &self,
        region: &WorldGenRegion,
        rng: &mut Rng,
        pos: Pos,
        dir: (i32, i32),
        trunk: Pos,
        roots: &mut Vec<Pos>,
        depth: i32,
    ) -> bool {
        let limit = self.mangrove_root_placement.max_root_length;
        if depth == limit || roots.len() as i32 > limit {
            return false;
        }
        for candidate in self.potential_root_positions(pos, dir, rng, trunk) {
            if self.can_place_root(region, candidate) {
                roots.push(candidate);
                if !self.simulate_roots(region, rng, candidate, dir, trunk, roots, depth + 1) {
                    return false;
                }
            }
        }
        true
    }

    /// `MangroveRootPlacer.placeRoots` : vérifie la colonne entre l'origine et
    /// le tronc, simule les quatre racines horizontales puis les pose.
    fn place_roots(
        &self,
        region: &mut WorldGenRegion,
        rng: &mut Rng,
        origin: Pos,
        trunk: Pos,
        placed: &mut Vec<Pos>,
    ) -> bool {
        let mut cursor = origin;
        while cursor.y < trunk.y {
            if !self.can_place_root(region, cursor) {
                return false;
            }
            cursor = cursor.above(1);
        }
        let mut roots = Vec::new();
        roots.push(trunk.below());
        // `Direction.Plane.HORIZONTAL` : NORTH, EAST, SOUTH, WEST.
        const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
        for dir in HORIZONTAL {
            let pos = trunk.offset(dir.0, 0, dir.1);
            let mut branch = Vec::new();
            if !self.simulate_roots(region, rng, pos, dir, trunk, &mut branch, 0) {
                return false;
            }
            roots.extend(branch);
            roots.push(pos);
        }
        for pos in roots {
            self.place_root(region, rng, pos, placed);
        }
        true
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Placement (TreeFeature)
// ─────────────────────────────────────────────────────────────────────────────

/// `TrunkPlacer.isDirt` (hors herbe/mycelium).
fn is_dirt_no_grass(state: u16) -> bool {
    let block = block_of_state(state);
    if block == BLOCK_GRASS_BLOCK || block == BLOCK_MYCELIUM {
        return false;
    }
    tags::is_in_tag("minecraft:dirt", block)
}

/// `TreeFeature.validTreePos`.
fn valid_tree_pos(region: &WorldGenRegion, pos: Pos) -> bool {
    super::super::block_predicate::valid_tree_pos(region, pos.x, pos.y, pos.z)
}

/// `TrunkPlacer.isFree` : `validTreePos` ou `#logs`.
fn is_free(region: &WorldGenRegion, pos: Pos) -> bool {
    valid_tree_pos(region, pos)
        || tags::is_in_tag(
            "minecraft:logs",
            block_of_state(region.get_state(pos.x, pos.y, pos.z)),
        )
}

/// `TreeFeature.isAirOrLeaves`.
fn is_air_or_leaves(region: &WorldGenRegion, pos: Pos) -> bool {
    let state = region.get_state(pos.x, pos.y, pos.z);
    crate::world::block::is_air_state(state) || super::super::chunk_gen::is_leaves_state(state)
}

fn is_vine(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::minecraft_data::block_name(block_of_state(region.get_state(pos.x, pos.y, pos.z)))
        == "vine"
}

/// État d'un log avec l'axe éventuellement forcé.
fn log_state(provider: &BlockStateProvider, rng: &mut Rng, pos: Pos, axis: Option<&str>) -> u16 {
    let state = provider.get_state(rng, pos.x, pos.y, pos.z);
    match axis {
        Some(axis) => state_with(block_of_state(state), &[("axis", axis)]).unwrap_or(state),
        None => state,
    }
}

/// `TrunkPlacer.setDirtAt`.
fn set_dirt_at(region: &mut WorldGenRegion, rng: &mut Rng, config: &TreeConfig, pos: Pos) {
    let state = region.get_state(pos.x, pos.y, pos.z);
    if config.force_dirt || !is_dirt_no_grass(state) {
        let dirt = config.dirt_provider.get_state(rng, pos.x, pos.y, pos.z);
        region.set_state(pos.x, pos.y, pos.z, dirt);
    }
}

/// `TrunkPlacer.placeLog` (sans rotation d'axe).
fn place_log(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    pos: Pos,
    logs: &mut Vec<Pos>,
) -> bool {
    if valid_tree_pos(region, pos) {
        let state = log_state(&config.trunk_provider, rng, pos, None);
        region.set_state(pos.x, pos.y, pos.z, state);
        logs.push(pos);
        true
    } else {
        false
    }
}

/// `TrunkPlacer.placeLogIfFree`.
fn place_log_if_free(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    pos: Pos,
    logs: &mut Vec<Pos>,
) {
    if is_free(region, pos) {
        place_log(region, rng, config, pos, logs);
    }
}

/// `TreeFeature.getMaxFreeTreeHeight`.
fn max_free_tree_height(
    region: &WorldGenRegion,
    height: i32,
    pos: Pos,
    config: &TreeConfig,
) -> i32 {
    for i in 0..=height + 1 {
        let j = config.minimum_size.size_at_height(height, i);
        for k in -j..=j {
            for l in -j..=j {
                let p = pos.offset(k, i, l);
                if !is_free(region, p) || (!config.ignore_vines && is_vine(region, p)) {
                    return i - 2;
                }
            }
        }
    }
    height
}

/// Une attache de feuillage (`FoliagePlacer.FoliageAttachment`).
#[derive(Clone, Copy, Debug)]
struct FoliageAttachment {
    pos: Pos,
    radius_offset: i32,
    double_trunk: bool,
}

/// `TreeFeature.place(FeaturePlaceContext)`.
pub fn place_tree(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    origin: Pos,
    config: &TreeConfig,
) -> bool {
    let height = trunk_height(&config.trunk_placer, rng);
    let foliage_height = foliage_height(&config.foliage_placer, rng, height);
    let k = height - foliage_height;
    let radius = foliage_radius(&config.foliage_placer, rng, k);
    // `TreeFeature.doPlace` : l'origine du tronc peut être décalée vers le haut
    // par le `RootPlacer` (mangrove).
    let blockpos = match &config.root_placer {
        Some(root_placer) => root_placer.trunk_origin(rng, origin),
        None => origin,
    };
    let i1 = origin.y.min(blockpos.y);
    let j1 = origin.y.max(blockpos.y) + height + 1;
    if i1 < region.min_y() + 1 || j1 > region.max_y() {
        return false;
    }
    let min_clipped = config.minimum_size.min_clipped_height();
    let k1 = max_free_tree_height(region, height, blockpos, config);
    if !(k1 >= height || min_clipped.map(|m| k1 >= m).unwrap_or(false)) {
        return false;
    }
    let mut root_blocks: Vec<Pos> = Vec::new();
    if let Some(root_placer) = &config.root_placer {
        if !root_placer.place_roots(region, rng, origin, blockpos, &mut root_blocks) {
            return false;
        }
    }
    let mut logs: Vec<Pos> = Vec::new();
    let mut leaves: Vec<Pos> = Vec::new();
    let mut leaf_set: PosSet = PosSet::default();
    let attachments = place_trunk(region, rng, config, k1, blockpos, &mut logs);
    for attachment in attachments {
        create_foliage(
            region,
            rng,
            config,
            attachment,
            foliage_height,
            radius,
            &mut leaves,
            &mut leaf_set,
        );
    }
    if logs.is_empty() && leaves.is_empty() {
        return false;
    }
    let mut decorator_blocks: Vec<Pos> = Vec::new();
    if !config.decorators.is_empty() {
        let mut roots: Vec<Pos> = Vec::new();
        logs.sort_by_key(|p| p.y);
        leaves.sort_by_key(|p| p.y);
        for decorator in &config.decorators {
            place_decorator(
                region,
                rng,
                decorator,
                &logs,
                &leaves,
                &mut roots,
                &mut decorator_blocks,
            );
        }
    }
    // `TreeFeature.place` : boîte englobante des racines + troncs + feuilles +
    // blocs des décorateurs, puis `updateLeaves` (`distance` des feuilles).
    let bbox = bounding_box_of_positions(
        logs.iter()
            .chain(leaves.iter())
            .chain(root_blocks.iter())
            .chain(decorator_blocks.iter()),
    );
    if let Some(bbox) = bbox {
        let filled = update_leaves(region, &bbox, &logs, &decorator_blocks, &root_blocks);
        // `TreeFeature.place` : `StructureTemplate.updateShapeAtEdge(worldgenlevel, 3,
        // discretevoxelshape, bbox.minX(), bbox.minY(), bbox.minZ())`.
        if let Some(shape) =
            DiscreteVoxelShape::from_positions(filled.iter().map(|p| (p.x, p.y, p.z)))
        {
            update_shape_at_edge(
                region,
                3,
                &shape,
                (bbox.min_x, bbox.min_y, bbox.min_z),
            );
        }
    }
    true
}

/// `BoundingBox.encapsulatingPositions`.
fn bounding_box_of_positions<'a>(positions: impl Iterator<Item = &'a Pos>) -> Option<BoundingBox> {
    let mut iter = positions.copied();
    let first = iter.next()?;
    let mut min = (first.x, first.y, first.z);
    let mut max = min;
    for p in iter {
        min = (min.0.min(p.x), min.1.min(p.y), min.2.min(p.z));
        max = (max.0.max(p.x), max.1.max(p.y), max.2.max(p.z));
    }
    Some(BoundingBox::from_corners(min, max))
}

/// `LeavesBlock.getOptionalDistanceAt` : `#logs` → 0, sinon propriété
/// `distance` si présente, sinon `None`.
fn optional_distance_at(state: u16) -> Option<i32> {
    let block = block_of_state(state);
    if tags::is_in_tag("minecraft:logs", block) {
        return Some(0);
    }
    property(state, "distance").and_then(|v| v.parse::<i32>().ok())
}

/// `TreeFeature.updateLeaves` : parcours en largeur depuis les troncs
/// (`distance = 0`) ; les feuilles adjacentes reçoivent `distance = 1..6` et
/// les blocs déjà pleins (racines, décorateurs) barrent la propagation.
/// Retourne l'ensemble des positions visitées (équivalent du
/// `DiscreteVoxelShape` Java, consommé par `update_shape_at_edge` juste après,
/// comme `TreeFeature.place`).
fn update_leaves(
    region: &mut WorldGenRegion,
    bbox: &BoundingBox,
    logs: &[Pos],
    decorators: &[Pos],
    roots: &[Pos],
) -> PosSet {
    let mut shape: PosSet = PosSet::default();
    for pos in decorators.iter().chain(roots.iter()) {
        if bbox.is_inside(pos.x, pos.y, pos.z) {
            shape.insert(*pos);
        }
    }
    let mut buckets: Vec<Vec<Pos>> = vec![Vec::new(); 7];
    let mut scheduled: PosSet = PosSet::default();
    for pos in logs {
        if bbox.is_inside(pos.x, pos.y, pos.z) && scheduled.insert(*pos) {
            buckets[0].push(*pos);
        }
    }
    let mut distance = 0usize;
    const DIRECTIONS: [(i32, i32, i32); 6] = [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ];
    loop {
        while distance < 7 && buckets[distance].is_empty() {
            distance += 1;
        }
        if distance >= 7 {
            break;
        }
        let pos = buckets[distance].pop().unwrap();
        if !bbox.is_inside(pos.x, pos.y, pos.z) {
            continue;
        }
        if distance != 0 {
            let state = region.get_state(pos.x, pos.y, pos.z);
            if property(state, "distance").is_some() {
                let d = distance.to_string();
                if let Some(next) = state_with_over(state, &[("distance", d.as_str())]) {
                    region.set_state(pos.x, pos.y, pos.z, next);
                }
            }
        }
        shape.insert(pos);
        for (dx, dy, dz) in DIRECTIONS {
            let neighbor = pos.offset(dx, dy, dz);
            if !bbox.is_inside(neighbor.x, neighbor.y, neighbor.z)
                || shape.contains(&neighbor)
            {
                continue;
            }
            let state = region.get_state(neighbor.x, neighbor.y, neighbor.z);
            let Some(existing) = optional_distance_at(state) else {
                continue;
            };
            let next_distance = existing.min(distance as i32 + 1);
            if next_distance < 7
                && scheduled.insert(neighbor)
            {
                buckets[next_distance as usize].push(neighbor);
                if (next_distance as usize) < distance {
                    distance = next_distance as usize;
                }
            }
        }
    }
    shape
}

/// `TrunkPlacer.getTreeHeight`.
fn trunk_height(placer: &TrunkPlacer, rng: &mut Rng) -> i32 {
    match placer {
        TrunkPlacer::Straight(p)
        | TrunkPlacer::Fancy(p)
        | TrunkPlacer::DarkOak(p)
        | TrunkPlacer::Giant(p)
        | TrunkPlacer::MegaJungle(p)
        | TrunkPlacer::Forking(p) => p.tree_height(rng),
        TrunkPlacer::Cherry { parts, .. }
        | TrunkPlacer::UpwardsBranching { parts, .. }
        | TrunkPlacer::Bending { parts, .. } => parts.tree_height(rng),
    }
}

/// `FoliagePlacer.foliageHeight`.
fn foliage_height(placer: &FoliagePlacer, rng: &mut Rng, tree_height: i32) -> i32 {
    match placer {
        FoliagePlacer::Blob { height, .. }
        | FoliagePlacer::Fancy { height, .. }
        | FoliagePlacer::MegaJungle { height, .. }
        | FoliagePlacer::Bush { height, .. } => *height,
        FoliagePlacer::Spruce { trunk_height, .. } => {
            (tree_height - trunk_height.sample(rng)).max(4)
        }
        FoliagePlacer::Pine { height, .. } => height.sample(rng),
        FoliagePlacer::MegaPine { crown_height, .. } => crown_height.sample(rng),
        FoliagePlacer::Acacia { .. } => 0,
        FoliagePlacer::DarkOak { .. } => 4,
        FoliagePlacer::RandomSpread { foliage_height, .. } => foliage_height.sample(rng),
        FoliagePlacer::Cherry { height, .. } => height.sample(rng),
    }
}

/// `FoliagePlacer.foliageRadius`.
fn foliage_radius(placer: &FoliagePlacer, rng: &mut Rng, tree_height_minus_foliage: i32) -> i32 {
    match placer {
        FoliagePlacer::Blob { radius, .. }
        | FoliagePlacer::Fancy { radius, .. }
        | FoliagePlacer::Spruce { radius, .. }
        | FoliagePlacer::MegaJungle { radius, .. }
        | FoliagePlacer::Acacia { radius, .. }
        | FoliagePlacer::DarkOak { radius, .. }
        | FoliagePlacer::RandomSpread { radius, .. }
        | FoliagePlacer::Bush { radius, .. }
        | FoliagePlacer::Cherry { radius, .. }
        | FoliagePlacer::MegaPine { radius, .. } => radius.sample(rng),
        FoliagePlacer::Pine { radius, .. } => {
            radius.sample(rng) + rng.next_int_bounded((tree_height_minus_foliage + 1).max(1))
        }
    }
}

/// `FoliagePlacer` -> `SkipKind`.
fn skip_kind(placer: &FoliagePlacer) -> SkipKind {
    match placer {
        FoliagePlacer::Blob { .. } => SkipKind::Blob,
        FoliagePlacer::Fancy { .. } => SkipKind::Fancy,
        FoliagePlacer::Spruce { .. } => SkipKind::Spruce,
        FoliagePlacer::Pine { .. } => SkipKind::Pine,
        FoliagePlacer::MegaPine { .. } => SkipKind::MegaPine,
        FoliagePlacer::MegaJungle { .. } => SkipKind::MegaJungle,
        FoliagePlacer::Acacia { .. } => SkipKind::Acacia,
        FoliagePlacer::DarkOak { .. } => SkipKind::DarkOak,
        FoliagePlacer::Bush { .. } => SkipKind::Bush,
        FoliagePlacer::Cherry {
            wide_bottom_layer_hole_chance,
            corner_hole_chance,
            ..
        } => SkipKind::Cherry {
            wide_bottom_layer_hole_chance: *wide_bottom_layer_hole_chance,
            corner_hole_chance: *corner_hole_chance,
        },
        FoliagePlacer::RandomSpread { .. } => SkipKind::Blob,
    }
}

/// `TrunkPlacer.placeTrunk` (dispatch).
fn place_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
) -> Vec<FoliageAttachment> {
    match &config.trunk_placer {
        TrunkPlacer::Straight(_) => {
            set_dirt_at(region, rng, config, origin.below());
            for i in 0..height {
                place_log(region, rng, config, origin.above(i), logs);
            }
            vec![FoliageAttachment {
                pos: origin.above(height),
                radius_offset: 0,
                double_trunk: false,
            }]
        }
        TrunkPlacer::Fancy(_) => fancy_trunk(region, rng, config, height, origin, logs),
        TrunkPlacer::DarkOak(_) => dark_oak_trunk(region, rng, config, height, origin, logs),
        TrunkPlacer::Giant(_) => giant_trunk(region, rng, config, height, origin, logs),
        TrunkPlacer::MegaJungle(_) => mega_jungle_trunk(region, rng, config, height, origin, logs),
        TrunkPlacer::Cherry {
            branch_count,
            branch_horizontal_length,
            branch_start_offset_from_top_min,
            branch_start_offset_from_top_max,
            branch_end_offset_from_top,
            ..
        } => cherry_trunk(
            region,
            rng,
            config,
            height,
            origin,
            logs,
            branch_count,
            branch_horizontal_length,
            (
                *branch_start_offset_from_top_min,
                *branch_start_offset_from_top_max,
            ),
            branch_end_offset_from_top,
        ),
        TrunkPlacer::Forking(_) => forking_trunk(region, rng, config, height, origin, logs),
        TrunkPlacer::UpwardsBranching {
            extra_branch_steps,
            place_branch_per_log_probability,
            extra_branch_length,
            can_grow_through,
            ..
        } => upwards_branching_trunk(
            region,
            rng,
            config,
            height,
            origin,
            logs,
            extra_branch_steps,
            *place_branch_per_log_probability,
            extra_branch_length,
            can_grow_through,
        ),
        TrunkPlacer::Bending {
            min_height_for_leaves,
            bend_length,
            ..
        } => bending_trunk(
            region,
            rng,
            config,
            height,
            origin,
            logs,
            *min_height_for_leaves,
            bend_length,
        ),
    }
}

/// `FancyTrunkPlacer.placeTrunk`.
fn fancy_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
) -> Vec<FoliageAttachment> {
    let j = height + 2;
    let k = mth::floor(j as f64 * 0.618);
    set_dirt_at(region, rng, config, origin.below());
    let l = 1.min(mth::floor(1.382 + (1.0f64 * j as f64 / 13.0).powi(2)));
    let i1 = origin.y + k;
    let mut list: Vec<(FoliageAttachment, i32)> = Vec::new();
    let mut j1 = j - 5;
    list.push((
        FoliageAttachment {
            pos: origin.above(j1),
            radius_offset: 0,
            double_trunk: false,
        },
        i1,
    ));
    while j1 >= 0 {
        let f = tree_shape(j, j1);
        if f >= 0.0 {
            for _ in 0..l {
                let d2 = 1.0f64 * f as f64 * (rng.next_float() as f64 + 0.328);
                let d3 = (rng.next_float() * 2.0) as f64 * std::f64::consts::PI;
                let d4 = d2 * d3.sin() + 0.5;
                let d5 = d2 * d3.cos() + 0.5;
                let blockpos = origin.offset(mth::floor(d4), j1 - 1, mth::floor(d5));
                let blockpos1 = blockpos.above(5);
                if make_limb(region, rng, config, blockpos, blockpos1, false, logs) {
                    let l1 = origin.x - blockpos.x;
                    let i2 = origin.z - blockpos.z;
                    let d6 = blockpos.y as f64 - ((l1 * l1 + i2 * i2) as f64).sqrt() * 0.381;
                    let j2 = if d6 > i1 as f64 { i1 } else { d6 as i32 };
                    let blockpos2 = Pos::new(origin.x, j2, origin.z);
                    if make_limb(region, rng, config, blockpos2, blockpos, false, logs) {
                        list.push((
                            FoliageAttachment {
                                pos: blockpos,
                                radius_offset: 0,
                                double_trunk: false,
                            },
                            blockpos2.y,
                        ));
                    }
                }
            }
        }
        j1 -= 1;
    }
    make_limb(region, rng, config, origin, origin.above(k), true, logs);
    for (attachment, branch_base) in list.clone() {
        let blockpos = Pos::new(origin.x, branch_base, origin.z);
        if blockpos != attachment.pos && trim_branches(j, branch_base - origin.y) {
            make_limb(region, rng, config, blockpos, attachment.pos, true, logs);
        }
    }
    list.into_iter()
        .filter(|(_, branch_base)| trim_branches(j, *branch_base - origin.y))
        .map(|(attachment, _)| attachment)
        .collect()
}

/// `FancyTrunkPlacer.treeShape`.
fn tree_shape(height: i32, y: i32) -> f32 {
    if (y as f32) < height as f32 * 0.3 {
        return -1.0;
    }
    let f = height as f32 / 2.0;
    let f1 = f - y as f32;
    let mut f2 = mth::sqrt_f(f * f - f1 * f1);
    if f1 == 0.0 {
        f2 = f;
    } else if f1.abs() >= f {
        return 0.0;
    }
    f2 * 0.5
}

/// `FancyTrunkPlacer.trimBranches`.
fn trim_branches(height: i32, branch_base: i32) -> bool {
    branch_base as f64 >= height as f64 * 0.2
}

/// `FancyTrunkPlacer.makeLimb`.
fn make_limb(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    from: Pos,
    to: Pos,
    place: bool,
    logs: &mut Vec<Pos>,
) -> bool {
    if !place && from == to {
        return true;
    }
    let delta = Pos::new(to.x - from.x, to.y - from.y, to.z - from.z);
    let steps = delta.x.abs().max(delta.y.abs()).max(delta.z.abs());
    if steps == 0 {
        if place {
            let state = log_state(&config.trunk_provider, rng, from, None);
            if valid_tree_pos(region, from) {
                region.set_state(from.x, from.y, from.z, state);
                logs.push(from);
            }
        }
        return true;
    }
    let f = delta.x as f32 / steps as f32;
    let f1 = delta.y as f32 / steps as f32;
    let f2 = delta.z as f32 / steps as f32;
    for j in 0..=steps {
        let p = from.offset(
            mth::floor_f(0.5 + j as f32 * f),
            mth::floor_f(0.5 + j as f32 * f1),
            mth::floor_f(0.5 + j as f32 * f2),
        );
        if place {
            if valid_tree_pos(region, p) {
                let axis = log_axis(from, p);
                let state = log_state(&config.trunk_provider, rng, p, Some(axis));
                region.set_state(p.x, p.y, p.z, state);
                logs.push(p);
            }
        } else if !is_free(region, p) {
            return false;
        }
    }
    true
}

/// `FancyTrunkPlacer.getLogAxis`.
fn log_axis(from: Pos, to: Pos) -> &'static str {
    let i = (to.x - from.x).abs();
    let j = (to.z - from.z).abs();
    let k = i.max(j);
    if k > 0 {
        if i == k {
            "x"
        } else {
            "z"
        }
    } else {
        "y"
    }
}

/// `DarkOakTrunkPlacer.placeTrunk`.
fn dark_oak_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
) -> Vec<FoliageAttachment> {
    let mut list = Vec::new();
    let below = origin.below();
    set_dirt_at(region, rng, config, below);
    set_dirt_at(region, rng, config, below.offset(1, 0, 0));
    set_dirt_at(region, rng, config, below.offset(0, 0, 1));
    set_dirt_at(region, rng, config, below.offset(1, 0, 1));
    let direction = random_horizontal_direction(rng);
    let i = height - rng.next_int_bounded(4);
    let mut j = 2 - rng.next_int_bounded(3);
    let (mut j1, mut k1) = (origin.x, origin.z);
    let l = origin.y;
    let l1 = l + height - 1;
    for i2 in 0..height {
        if i2 >= i && j > 0 {
            j1 += direction.0;
            k1 += direction.1;
            j -= 1;
        }
        let j2 = l + i2;
        let blockpos1 = Pos::new(j1, j2, k1);
        if is_air_or_leaves(region, blockpos1) {
            place_log(region, rng, config, blockpos1, logs);
            place_log(region, rng, config, blockpos1.offset(1, 0, 0), logs);
            place_log(region, rng, config, blockpos1.offset(0, 0, 1), logs);
            place_log(region, rng, config, blockpos1.offset(1, 0, 1), logs);
        }
    }
    list.push(FoliageAttachment {
        pos: Pos::new(j1, l1, k1),
        radius_offset: 0,
        double_trunk: true,
    });
    for l2 in -1..=2 {
        for i3 in -1..=2 {
            if (l2 < 0 || l2 > 1 || i3 < 0 || i3 > 1) && rng.next_int_bounded(3) <= 0 {
                let j3 = rng.next_int_bounded(3) + 2;
                for k2 in 0..j3 {
                    place_log(
                        region,
                        rng,
                        config,
                        Pos::new(origin.x + l2, l1 - k2 - 1, origin.z + i3),
                        logs,
                    );
                }
                list.push(FoliageAttachment {
                    pos: Pos::new(j1 + l2, l1, k1 + i3),
                    radius_offset: 0,
                    double_trunk: false,
                });
            }
        }
    }
    list
}

/// `Direction.Plane.HORIZONTAL.getRandomDirection(random)` : ordre NORTH, EAST,
/// SOUTH, WEST.
fn random_horizontal_direction(rng: &mut Rng) -> (i32, i32) {
    match rng.next_int_bounded(4) {
        0 => (0, -1),
        1 => (1, 0),
        2 => (0, 1),
        _ => (-1, 0),
    }
}

/// `GiantTrunkPlacer.placeTrunk`.
fn giant_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
) -> Vec<FoliageAttachment> {
    let below = origin.below();
    set_dirt_at(region, rng, config, below);
    set_dirt_at(region, rng, config, below.offset(1, 0, 0));
    set_dirt_at(region, rng, config, below.offset(0, 0, 1));
    set_dirt_at(region, rng, config, below.offset(1, 0, 1));
    for i in 0..height {
        place_log_if_free(region, rng, config, origin.offset(0, i, 0), logs);
        if i < height - 1 {
            place_log_if_free(region, rng, config, origin.offset(1, i, 0), logs);
            place_log_if_free(region, rng, config, origin.offset(1, i, 1), logs);
            place_log_if_free(region, rng, config, origin.offset(0, i, 1), logs);
        }
    }
    vec![FoliageAttachment {
        pos: origin.above(height),
        radius_offset: 0,
        double_trunk: true,
    }]
}

/// `MegaJungleTrunkPlacer.placeTrunk`.
fn mega_jungle_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
) -> Vec<FoliageAttachment> {
    let mut list = giant_trunk(region, rng, config, height, origin, logs);
    let mut i = height - 2 - rng.next_int_bounded(4);
    while i > height / 2 {
        let f = rng.next_float() * std::f32::consts::TAU;
        let (mut j, mut k) = (0, 0);
        for l in 0..5 {
            j = (1.5 + mth::cos(f) * l as f32) as i32;
            k = (1.5 + mth::sin(f) * l as f32) as i32;
            let blockpos = origin.offset(j, i - 3 + l / 2, k);
            place_log(region, rng, config, blockpos, logs);
        }
        list.push(FoliageAttachment {
            pos: origin.offset(j, i, k),
            radius_offset: -2,
            double_trunk: false,
        });
        i -= 2 + rng.next_int_bounded(4);
    }
    list
}

/// `CherryTrunkPlacer.placeTrunk`.
#[allow(clippy::too_many_arguments)]
fn cherry_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
    branch_count: &IntProvider,
    branch_horizontal_length: &IntProvider,
    branch_start_offset_from_top: (i32, i32),
    branch_end_offset_from_top: &IntProvider,
) -> Vec<FoliageAttachment> {
    set_dirt_at(region, rng, config, origin.below());
    let i = 0.max(
        height - 1
            + random_between_inclusive(
                rng,
                branch_start_offset_from_top.0,
                branch_start_offset_from_top.1,
            ),
    );
    let j = 0.max(
        height - 1
            + random_between_inclusive(
                rng,
                branch_start_offset_from_top.0,
                (branch_start_offset_from_top.1 - 1).max(branch_start_offset_from_top.0),
            ),
    );
    let j = if j >= i { j + 1 } else { j };
    let k = branch_count.sample(rng);
    let flag = k == 3;
    let flag1 = k >= 2;
    let l = if flag {
        height
    } else if flag1 {
        i.max(j) + 1
    } else {
        i + 1
    };
    for i1 in 0..l {
        place_log(region, rng, config, origin.above(i1), logs);
    }
    let mut list = Vec::new();
    if flag {
        list.push(FoliageAttachment {
            pos: origin.above(l),
            radius_offset: 0,
            double_trunk: false,
        });
    }
    let direction = random_horizontal_direction(rng);
    list.push(cherry_generate_branch(
        region,
        rng,
        config,
        height,
        origin,
        logs,
        direction,
        i,
        i < l - 1,
        branch_horizontal_length,
        branch_end_offset_from_top,
    ));
    if flag1 {
        list.push(cherry_generate_branch(
            region,
            rng,
            config,
            height,
            origin,
            logs,
            (-direction.0, -direction.1),
            j,
            j < l - 1,
            branch_horizontal_length,
            branch_end_offset_from_top,
        ));
    }
    list
}

/// `CherryTrunkPlacer.generateBranch`.
#[allow(clippy::too_many_arguments)]
fn cherry_generate_branch(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
    direction: (i32, i32),
    branch_start: i32,
    not_top: bool,
    branch_horizontal_length: &IntProvider,
    branch_end_offset_from_top: &IntProvider,
) -> FoliageAttachment {
    let mut cursor = origin.above(branch_start);
    let i = height - 1 + branch_end_offset_from_top.sample(rng);
    let flag = not_top || i < branch_start;
    let j = branch_horizontal_length.sample(rng) + if flag { 1 } else { 0 };
    let blockpos = origin.offset(direction.0 * j, i, direction.1 * j);
    let k = if flag { 2 } else { 1 };
    let axis = if direction.0 != 0 { "x" } else { "z" };
    for _ in 0..k {
        cursor = cursor.offset(direction.0, 0, direction.1);
        let state = log_state(&config.trunk_provider, rng, cursor, Some(axis));
        if valid_tree_pos(region, cursor) {
            region.set_state(cursor.x, cursor.y, cursor.z, state);
            logs.push(cursor);
        }
    }
    let vertical_dir: i32 = if blockpos.y > cursor.y { 1 } else { -1 };
    loop {
        let i1 = (blockpos.x - cursor.x).abs()
            + (blockpos.y - cursor.y).abs()
            + (blockpos.z - cursor.z).abs();
        if i1 == 0 {
            return FoliageAttachment {
                pos: blockpos.above(1),
                radius_offset: 0,
                double_trunk: false,
            };
        }
        let f = (blockpos.y - cursor.y).abs() as f32 / i1 as f32;
        let flag1 = rng.next_float() < f;
        if flag1 {
            cursor = cursor.offset(0, vertical_dir, 0);
        } else {
            cursor = cursor.offset(direction.0, 0, direction.1);
        }
        let state = log_state(
            &config.trunk_provider,
            rng,
            cursor,
            if flag1 { None } else { Some(axis) },
        );
        if valid_tree_pos(region, cursor) {
            region.set_state(cursor.x, cursor.y, cursor.z, state);
            logs.push(cursor);
        }
    }
}

/// `ForkingTrunkPlacer.placeTrunk`.
fn forking_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
) -> Vec<FoliageAttachment> {
    set_dirt_at(region, rng, config, origin.below());
    let mut list = Vec::new();
    let direction = random_horizontal_direction(rng);
    let i = height - rng.next_int_bounded(4) - 1;
    let mut j = 3 - rng.next_int_bounded(3);
    let (mut k, mut l) = (origin.x, origin.z);
    let mut optional: Option<i32> = None;
    for i1 in 0..height {
        let j1 = origin.y + i1;
        if i1 >= i && j > 0 {
            k += direction.0;
            l += direction.1;
            j -= 1;
        }
        if place_log(region, rng, config, Pos::new(k, j1, l), logs) {
            optional = Some(j1 + 1);
        }
    }
    if let Some(y) = optional {
        list.push(FoliageAttachment {
            pos: Pos::new(k, y, l),
            radius_offset: 1,
            double_trunk: false,
        });
    }
    let (mut k, mut l) = (origin.x, origin.z);
    let direction1 = random_horizontal_direction(rng);
    if direction1 != direction {
        let mut j2 = i - rng.next_int_bounded(2) - 1;
        let mut k1 = 1 + rng.next_int_bounded(3);
        let mut optional: Option<i32> = None;
        while j2 < height && k1 > 0 {
            if j2 >= 1 {
                let i2 = origin.y + j2;
                k += direction1.0;
                l += direction1.1;
                if place_log(region, rng, config, Pos::new(k, i2, l), logs) {
                    optional = Some(i2 + 1);
                }
            }
            j2 += 1;
            k1 -= 1;
        }
        if let Some(y) = optional {
            list.push(FoliageAttachment {
                pos: Pos::new(k, y, l),
                radius_offset: 0,
                double_trunk: false,
            });
        }
    }
    list
}

/// `UpwardsBranchingTrunkPlacer.placeTrunk`.
#[allow(clippy::too_many_arguments)]
fn upwards_branching_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
    extra_branch_steps: &IntProvider,
    place_branch_per_log_probability: f32,
    extra_branch_length: &IntProvider,
    can_grow_through: &[u16],
) -> Vec<FoliageAttachment> {
    let mut list = Vec::new();
    for i in 0..height {
        let j = origin.y + i;
        let cursor = Pos::new(origin.x, j, origin.z);
        let valid = valid_tree_pos(region, cursor)
            || can_grow_through.contains(&block_of_state(
                region.get_state(cursor.x, cursor.y, cursor.z),
            ));
        if valid {
            let state = config
                .trunk_provider
                .get_state(rng, cursor.x, cursor.y, cursor.z);
            region.set_state(cursor.x, cursor.y, cursor.z, state);
            logs.push(cursor);
        }
        if i < height - 1 && rng.next_float() < place_branch_per_log_probability {
            let direction = random_horizontal_direction(rng);
            let k = extra_branch_length.sample(rng);
            let l = 0.max(k - extra_branch_length.sample(rng) - 1);
            let i1 = extra_branch_steps.sample(rng);
            upwards_place_branch(
                region, rng, config, height, &mut list, cursor, j, direction, l, i1, logs,
            );
        }
        if i == height - 1 {
            list.push(FoliageAttachment {
                pos: Pos::new(origin.x, j + 1, origin.z),
                radius_offset: 0,
                double_trunk: false,
            });
        }
    }
    list
}

/// `UpwardsBranchingTrunkPlacer.placeBranch`.
#[allow(clippy::too_many_arguments)]
fn upwards_place_branch(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    list: &mut Vec<FoliageAttachment>,
    cursor: Pos,
    y: i32,
    direction: (i32, i32),
    extra_branch_length: i32,
    mut extra_branch_steps: i32,
    logs: &mut Vec<Pos>,
) {
    let mut i = y + extra_branch_length;
    let mut j = cursor.x;
    let mut k = cursor.z;
    let mut l = extra_branch_length;
    while l < height && extra_branch_steps > 0 {
        if l >= 1 {
            let i1 = y + l;
            j += direction.0;
            k += direction.1;
            i = i1;
            let p = Pos::new(j, i1, k);
            if place_log(region, rng, config, p, logs) {
                i = i1 + 1;
            }
            list.push(FoliageAttachment {
                pos: p,
                radius_offset: 0,
                double_trunk: false,
            });
        }
        l += 1;
        extra_branch_steps -= 1;
    }
    if i - y > 1 {
        let blockpos = Pos::new(j, i, k);
        list.push(FoliageAttachment {
            pos: blockpos,
            radius_offset: 0,
            double_trunk: false,
        });
        list.push(FoliageAttachment {
            pos: blockpos.below().below(),
            radius_offset: 0,
            double_trunk: false,
        });
    }
}

/// `BendingTrunkPlacer.placeTrunk`.
#[allow(clippy::too_many_arguments)]
fn bending_trunk(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    height: i32,
    origin: Pos,
    logs: &mut Vec<Pos>,
    min_height_for_leaves: i32,
    bend_length: &IntProvider,
) -> Vec<FoliageAttachment> {
    let direction = random_horizontal_direction(rng);
    let i = height - 1;
    let mut cursor = origin;
    set_dirt_at(region, rng, config, cursor.below());
    let mut list = Vec::new();
    for j in 0..=i {
        if j + 1 >= i + rng.next_int_bounded(2) {
            cursor = cursor.offset(direction.0, 0, direction.1);
        }
        if valid_tree_pos(region, cursor) {
            place_log(region, rng, config, cursor, logs);
        }
        if j >= min_height_for_leaves {
            list.push(FoliageAttachment {
                pos: cursor,
                radius_offset: 0,
                double_trunk: false,
            });
        }
        cursor = cursor.above(1);
    }
    let l = bend_length.sample(rng);
    for _ in 0..=l {
        if valid_tree_pos(region, cursor) {
            place_log(region, rng, config, cursor, logs);
        }
        list.push(FoliageAttachment {
            pos: cursor,
            radius_offset: 0,
            double_trunk: false,
        });
        cursor = cursor.offset(direction.0, 0, direction.1);
    }
    list
}

// ─────────────────────────────────────────────────────────────────────────────
// Feuillage (`FoliagePlacer`)
// ─────────────────────────────────────────────────────────────────────────────

/// `FoliagePlacer.placeLeavesRow`.
#[allow(clippy::too_many_arguments)]
fn place_leaves_row(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    pos: Pos,
    radius: i32,
    y_offset: i32,
    double_trunk: bool,
    leaves: &mut Vec<Pos>,
    leaf_set: &mut PosSet,
) {
    let kind = skip_kind(&config.foliage_placer);
    let i = if double_trunk { 1 } else { 0 };
    for j in -radius..=radius + i {
        for k in -radius..=radius + i {
            if kind.should_skip(rng, j, y_offset, k, radius, double_trunk) {
                continue;
            }
            try_place_leaf(
                region,
                rng,
                config,
                pos.offset(j, y_offset, k),
                leaves,
                leaf_set,
            );
        }
    }
}

/// `FoliagePlacer.tryPlaceLeaf`.
fn try_place_leaf(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    pos: Pos,
    leaves: &mut Vec<Pos>,
    leaf_set: &mut PosSet,
) {
    if !valid_tree_pos(region, pos) {
        return;
    }
    let state = config.foliage_provider.get_state(rng, pos.x, pos.y, pos.z);
    region.set_state(pos.x, pos.y, pos.z, state);
    leaves.push(pos);
    leaf_set.insert(pos);
}

/// `FoliagePlacer.createFoliage` (dispatch).
#[allow(clippy::too_many_arguments)]
fn create_foliage(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    attachment: FoliageAttachment,
    foliage_height: i32,
    radius: i32,
    leaves: &mut Vec<Pos>,
    leaf_set: &mut PosSet,
) {
    let offset = match &config.foliage_placer {
        FoliagePlacer::Blob { offset, .. }
        | FoliagePlacer::Fancy { offset, .. }
        | FoliagePlacer::Spruce { offset, .. }
        | FoliagePlacer::Pine { offset, .. }
        | FoliagePlacer::MegaPine { offset, .. }
        | FoliagePlacer::MegaJungle { offset, .. }
        | FoliagePlacer::Acacia { offset, .. }
        | FoliagePlacer::DarkOak { offset, .. }
        | FoliagePlacer::RandomSpread { offset, .. }
        | FoliagePlacer::Bush { offset, .. }
        | FoliagePlacer::Cherry { offset, .. } => offset.sample(rng),
    };
    match &config.foliage_placer {
        FoliagePlacer::Blob { .. } => {
            let mut i = offset;
            while i >= offset - foliage_height {
                let j = (radius + attachment.radius_offset - 1 - i / 2).max(0);
                place_leaves_row(
                    region,
                    rng,
                    config,
                    attachment.pos,
                    j,
                    i,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                i -= 1;
            }
        }
        FoliagePlacer::Fancy { .. } => {
            let mut i = offset;
            while i >= offset - foliage_height {
                let j = radius
                    + if i != offset && i != offset - foliage_height {
                        1
                    } else {
                        0
                    };
                place_leaves_row(
                    region,
                    rng,
                    config,
                    attachment.pos,
                    j,
                    i,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                i -= 1;
            }
        }
        FoliagePlacer::Spruce { .. } => {
            let pos = attachment.pos;
            let mut i = rng.next_int_bounded(2);
            let mut j = 1;
            let mut k = 0;
            let mut l = offset;
            while l >= -foliage_height {
                place_leaves_row(
                    region,
                    rng,
                    config,
                    pos,
                    i,
                    l,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                if i >= j {
                    i = k;
                    k = 1;
                    j = (j + 1).min(radius + attachment.radius_offset);
                } else {
                    i += 1;
                }
                l -= 1;
            }
        }
        FoliagePlacer::Pine { .. } => {
            let mut i = 0;
            let mut j = offset;
            while j >= offset - foliage_height {
                place_leaves_row(
                    region,
                    rng,
                    config,
                    attachment.pos,
                    i,
                    j,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                if i >= 1 && j == offset - foliage_height + 1 {
                    i -= 1;
                } else if i < radius + attachment.radius_offset {
                    i += 1;
                }
                j -= 1;
            }
        }
        FoliagePlacer::MegaPine { .. } => {
            let pos = attachment.pos;
            let mut i = 0;
            let mut j = pos.y - foliage_height + offset;
            while j <= pos.y + offset {
                let k = pos.y - j;
                let l = radius
                    + attachment.radius_offset
                    + mth::floor_f(k as f32 / foliage_height as f32 * 3.5);
                let i1 = if k > 0 && l == i && (j & 1) == 0 {
                    l + 1
                } else {
                    l
                };
                place_leaves_row(
                    region,
                    rng,
                    config,
                    Pos::new(pos.x, j, pos.z),
                    i1,
                    0,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                i = l;
                j += 1;
            }
        }
        FoliagePlacer::MegaJungle { .. } => {
            let i = if attachment.double_trunk {
                foliage_height
            } else {
                1 + rng.next_int_bounded(2)
            };
            let mut j = offset;
            while j >= offset - i {
                let k = radius + attachment.radius_offset + 1 - j;
                place_leaves_row(
                    region,
                    rng,
                    config,
                    attachment.pos,
                    k,
                    j,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                j -= 1;
            }
        }
        FoliagePlacer::Acacia { .. } => {
            let flag = attachment.double_trunk;
            let blockpos = attachment.pos.above(offset);
            place_leaves_row(
                region,
                rng,
                config,
                blockpos,
                radius + attachment.radius_offset,
                -1 - foliage_height,
                flag,
                leaves,
                leaf_set,
            );
            place_leaves_row(
                region,
                rng,
                config,
                blockpos,
                radius - 1,
                -foliage_height,
                flag,
                leaves,
                leaf_set,
            );
            place_leaves_row(
                region,
                rng,
                config,
                blockpos,
                radius + attachment.radius_offset - 1,
                0,
                flag,
                leaves,
                leaf_set,
            );
        }
        FoliagePlacer::DarkOak { .. } => {
            let blockpos = attachment.pos.above(offset);
            let flag = attachment.double_trunk;
            if flag {
                place_leaves_row(
                    region,
                    rng,
                    config,
                    blockpos,
                    radius + 2,
                    -1,
                    flag,
                    leaves,
                    leaf_set,
                );
                place_leaves_row(
                    region,
                    rng,
                    config,
                    blockpos,
                    radius + 3,
                    0,
                    flag,
                    leaves,
                    leaf_set,
                );
                place_leaves_row(
                    region,
                    rng,
                    config,
                    blockpos,
                    radius + 2,
                    1,
                    flag,
                    leaves,
                    leaf_set,
                );
                if rng.next_boolean() {
                    place_leaves_row(
                        region, rng, config, blockpos, radius, 2, flag, leaves, leaf_set,
                    );
                }
            } else {
                place_leaves_row(
                    region,
                    rng,
                    config,
                    blockpos,
                    radius + 2,
                    -1,
                    flag,
                    leaves,
                    leaf_set,
                );
                place_leaves_row(
                    region,
                    rng,
                    config,
                    blockpos,
                    radius + 1,
                    0,
                    flag,
                    leaves,
                    leaf_set,
                );
            }
        }
        FoliagePlacer::RandomSpread {
            leaf_placement_attempts,
            ..
        } => {
            let blockpos = attachment.pos;
            for _ in 0..*leaf_placement_attempts {
                let p = blockpos.offset(
                    rng.next_int_bounded(radius) - rng.next_int_bounded(radius),
                    rng.next_int_bounded(foliage_height) - rng.next_int_bounded(foliage_height),
                    rng.next_int_bounded(radius) - rng.next_int_bounded(radius),
                );
                try_place_leaf(region, rng, config, p, leaves, leaf_set);
            }
        }
        FoliagePlacer::Bush { .. } => {
            let mut i = offset;
            while i >= offset - foliage_height {
                let j = radius + attachment.radius_offset - 1 - i;
                place_leaves_row(
                    region,
                    rng,
                    config,
                    attachment.pos,
                    j,
                    i,
                    attachment.double_trunk,
                    leaves,
                    leaf_set,
                );
                i -= 1;
            }
        }
        FoliagePlacer::Cherry {
            hanging_leaves_chance,
            hanging_leaves_extension_chance,
            ..
        } => {
            let flag = attachment.double_trunk;
            let blockpos = attachment.pos.above(offset);
            let i = radius + attachment.radius_offset - 1;
            place_leaves_row(
                region,
                rng,
                config,
                blockpos,
                i - 2,
                foliage_height - 3,
                flag,
                leaves,
                leaf_set,
            );
            place_leaves_row(
                region,
                rng,
                config,
                blockpos,
                i - 1,
                foliage_height - 4,
                flag,
                leaves,
                leaf_set,
            );
            let mut j = foliage_height - 5;
            while j >= 0 {
                place_leaves_row(region, rng, config, blockpos, i, j, flag, leaves, leaf_set);
                j -= 1;
            }
            place_leaves_row_with_hanging(
                region,
                rng,
                config,
                blockpos,
                i,
                -1,
                flag,
                *hanging_leaves_chance,
                *hanging_leaves_extension_chance,
                leaves,
                leaf_set,
            );
            place_leaves_row_with_hanging(
                region,
                rng,
                config,
                blockpos,
                i - 1,
                -2,
                flag,
                *hanging_leaves_chance,
                *hanging_leaves_extension_chance,
                leaves,
                leaf_set,
            );
        }
    }
}

/// `FoliagePlacer.placeLeavesRowWithHangingLeavesBelow` (cerisier).
#[allow(clippy::too_many_arguments)]
fn place_leaves_row_with_hanging(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    pos: Pos,
    radius: i32,
    y_offset: i32,
    double_trunk: bool,
    hanging_leaves_chance: f32,
    hanging_leaves_extension_chance: f32,
    leaves: &mut Vec<Pos>,
    leaf_set: &mut PosSet,
) {
    place_leaves_row(
        region,
        rng,
        config,
        pos,
        radius,
        y_offset,
        double_trunk,
        leaves,
        leaf_set,
    );
    let i = if double_trunk { 1 } else { 0 };
    let anchor = pos.below();
    // `Direction.Plane.HORIZONTAL` = NORTH, EAST, SOUTH, WEST ; `getClockWise`
    // donne le sens de décalage et `AxisDirection.POSITIVE` décale de +i.
    let directions: [((i32, i32), (i32, i32), bool); 4] = [
        ((0, -1), (1, 0), true),   // NORTH, clockwise EAST (+)
        ((1, 0), (0, 1), true),    // EAST, clockwise SOUTH (+)
        ((0, 1), (-1, 0), false),  // SOUTH, clockwise WEST (-)
        ((-1, 0), (0, -1), false), // WEST, clockwise NORTH (-)
    ];
    for (direction, clockwise, positive) in directions {
        let j = if positive { radius + i } else { radius };
        let mut cursor = pos.offset(0, y_offset - 1, 0);
        cursor = cursor.offset(clockwise.0 * j, 0, clockwise.1 * j);
        cursor = cursor.offset(direction.0 * -radius, 0, direction.1 * -radius);
        let mut k = -radius;
        while k < radius + i {
            let probe = cursor.above(1);
            let flag = leaf_set.contains(&probe);
            if flag
                && try_place_extension(
                    region,
                    rng,
                    config,
                    hanging_leaves_chance,
                    anchor,
                    cursor,
                    leaves,
                    leaf_set,
                )
            {
                let below = cursor.below();
                try_place_extension(
                    region,
                    rng,
                    config,
                    hanging_leaves_extension_chance,
                    anchor,
                    below,
                    leaves,
                    leaf_set,
                );
            }
            k += 1;
            cursor = cursor.offset(direction.0, 0, direction.1);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn try_place_extension(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    config: &TreeConfig,
    chance: f32,
    anchor: Pos,
    pos: Pos,
    leaves: &mut Vec<Pos>,
    leaf_set: &mut PosSet,
) -> bool {
    let dist = (pos.x - anchor.x).abs() + (pos.y - anchor.y).abs() + (pos.z - anchor.z).abs();
    if dist >= 7 {
        return false;
    }
    if rng.next_float() > chance {
        return false;
    }
    let before = leaves.len();
    try_place_leaf(region, rng, config, pos, leaves, leaf_set);
    leaves.len() > before
}

// ─────────────────────────────────────────────────────────────────────────────
// Décorateurs
// ─────────────────────────────────────────────────────────────────────────────

/// `TreeDecorator.place`.
fn place_decorator(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    decorator: &TreeDecorator,
    logs: &[Pos],
    leaves: &[Pos],
    roots: &mut Vec<Pos>,
    placed: &mut Vec<Pos>,
) {
    match decorator {
        TreeDecorator::TrunkVine => {
            for log in logs {
                if rng.next_int_bounded(3) > 0 {
                    let p = log.offset(-1, 0, 0);
                    if is_air(region, p) {
                        place_vine(region, p, "east", placed);
                    }
                }
                if rng.next_int_bounded(3) > 0 {
                    let p = log.offset(1, 0, 0);
                    if is_air(region, p) {
                        place_vine(region, p, "west", placed);
                    }
                }
                if rng.next_int_bounded(3) > 0 {
                    let p = log.offset(0, 0, -1);
                    if is_air(region, p) {
                        place_vine(region, p, "south", placed);
                    }
                }
                if rng.next_int_bounded(3) > 0 {
                    let p = log.offset(0, 0, 1);
                    if is_air(region, p) {
                        place_vine(region, p, "north", placed);
                    }
                }
            }
        }
        TreeDecorator::LeaveVine { probability } => {
            for leaf in leaves {
                if rng.next_float() < *probability {
                    let p = leaf.offset(-1, 0, 0);
                    if is_air(region, p) {
                        add_hanging_vine(region, p, "east", placed);
                    }
                }
                if rng.next_float() < *probability {
                    let p = leaf.offset(1, 0, 0);
                    if is_air(region, p) {
                        add_hanging_vine(region, p, "west", placed);
                    }
                }
                if rng.next_float() < *probability {
                    let p = leaf.offset(0, 0, -1);
                    if is_air(region, p) {
                        add_hanging_vine(region, p, "south", placed);
                    }
                }
                if rng.next_float() < *probability {
                    let p = leaf.offset(0, 0, 1);
                    if is_air(region, p) {
                        add_hanging_vine(region, p, "north", placed);
                    }
                }
            }
        }
        TreeDecorator::Cocoa { probability } => {
            if rng.next_float() >= *probability {
                return;
            }
            let i = logs.first().map(|p| p.y).unwrap_or(0);
            let selected: Vec<Pos> = logs.iter().copied().filter(|p| p.y - i <= 2).collect();
            for log in selected {
                for (dx, dz, facing) in [
                    (-1, 0, "east"),
                    (1, 0, "west"),
                    (0, -1, "south"),
                    (0, 1, "north"),
                ] {
                    if rng.next_float() <= 0.25 {
                        let p = log.offset(dx, 0, dz);
                        if is_air(region, p) {
                            let age = rng.next_int_bounded(3);
                            let age_str = age.to_string();
                            let state = crate::minecraft_data::id_by_name("cocoa")
                                .map(crate::world::block::default_state)
                                .unwrap_or(0);
                            let state = state_with(
                                block_of_state(state),
                                &[("age", age_str.as_str()), ("facing", facing)],
                            )
                            .unwrap_or(state);
                            region.set_state(p.x, p.y, p.z, state);
                            placed.push(p);
                        }
                    }
                }
            }
        }
        TreeDecorator::AlterGround { provider } => {
            let mut list: Vec<Pos> = Vec::new();
            if roots.is_empty() {
                list.extend_from_slice(logs);
            } else if !logs.is_empty() && roots[0].y == logs[0].y {
                list.extend_from_slice(logs);
                list.extend_from_slice(roots);
            } else {
                list.extend_from_slice(roots);
            }
            if list.is_empty() {
                return;
            }
            let i = list[0].y;
            let selected: Vec<Pos> = list.iter().copied().filter(|p| p.y == i).collect();
            for pos in selected {
                place_circle(region, rng, provider, pos.offset(-1, 0, -1), placed);
                place_circle(region, rng, provider, pos.offset(1, 0, -1), placed);
                place_circle(region, rng, provider, pos.offset(-1, 0, 1), placed);
                place_circle(region, rng, provider, pos.offset(1, 0, 1), placed);
                for _ in 0..5 {
                    let k = rng.next_int_bounded(64);
                    let l = k % 8;
                    let i1 = k / 8;
                    if l == 0 || l == 7 || i1 == 0 || i1 == 7 {
                        place_circle(region, rng, provider, pos.offset(-3 + l, 0, -3 + i1), placed);
                    }
                }
            }
        }
        TreeDecorator::AttachedToLeaves {
            probability,
            exclusion_radius_xz,
            exclusion_radius_y,
            block_provider,
            required_empty_blocks,
            directions,
        } => {
            let mut set: PosSet = PosSet::default();
            let mut shuffled: Vec<Pos> = leaves.to_vec();
            shuffle(&mut shuffled, rng);
            for leaf in shuffled {
                if directions.is_empty() {
                    break;
                }
                let (dx, dy, dz) =
                    directions[rng.next_int_bounded(directions.len() as i32) as usize].step();
                let p = leaf.offset(dx, dy, dz);
                if !set.contains(&p)
                    && rng.next_float() < *probability
                    && has_required_empty_blocks(region, leaf, dx, dy, dz, *required_empty_blocks)
                {
                    for x in -*exclusion_radius_xz..=*exclusion_radius_xz {
                        for y in -*exclusion_radius_y..=*exclusion_radius_y {
                            for z in -*exclusion_radius_xz..=*exclusion_radius_xz {
                                set.insert(p.offset(x, y, z));
                            }
                        }
                    }
                    let state = block_provider.get_state(rng, p.x, p.y, p.z);
                    region.set_state(p.x, p.y, p.z, state);
                    placed.push(p);
                }
            }
        }
        TreeDecorator::Beehive { probability } => {
            if rng.next_float() >= *probability {
                return;
            }
            let i = if !leaves.is_empty() {
                (leaves[0].y - 1).max(logs.first().map(|p| p.y + 1).unwrap_or(0))
            } else {
                let first = logs.first().map(|p| p.y).unwrap_or(0);
                let last = logs.last().map(|p| p.y).unwrap_or(0);
                (first + 1 + rng.next_int_bounded(3)).min(last)
            };
            let spawn_directions = [(0, -1), (1, 0), (0, 1)];
            let mut candidates: Vec<Pos> = Vec::new();
            for log in logs.iter().filter(|p| p.y == i) {
                for (dx, dz) in spawn_directions {
                    candidates.push(log.offset(dx, 0, dz));
                }
            }
            if candidates.is_empty() {
                return;
            }
            shuffle(&mut candidates, rng);
            let found = candidates
                .into_iter()
                .find(|p| is_air(region, *p) && is_air(region, p.offset(0, 0, 1)));
            if let Some(p) = found {
                let state = crate::minecraft_data::id_by_name("bee_nest")
                    .map(crate::world::block::default_state)
                    .unwrap_or(0);
                let state =
                    state_with(block_of_state(state), &[("facing", "south")]).unwrap_or(state);
                region.set_state(p.x, p.y, p.z, state);
                placed.push(p);
            }
        }
    }
}

/// `Util.shuffledCopy` (`Collections.shuffle` = Fisher-Yates descendant).
fn shuffle(list: &mut [Pos], rng: &mut Rng) {
    for i in (1..list.len()).rev() {
        let j = rng.next_int_bounded(i as i32 + 1) as usize;
        list.swap(i, j);
    }
}

fn has_required_empty_blocks(
    region: &WorldGenRegion,
    pos: Pos,
    dx: i32,
    dy: i32,
    dz: i32,
    required: i32,
) -> bool {
    for i in 1..=required {
        let p = pos.offset(dx * i, dy * i, dz * i);
        if !is_air(region, p) {
            return false;
        }
    }
    true
}

fn is_air(region: &WorldGenRegion, pos: Pos) -> bool {
    crate::world::block::is_air_state(region.get_state(pos.x, pos.y, pos.z))
}

fn place_vine(region: &mut WorldGenRegion, pos: Pos, facing: &str, placed: &mut Vec<Pos>) {
    let state = crate::minecraft_data::id_by_name("vine")
        .map(crate::world::block::default_state)
        .unwrap_or(0);
    let state = state_with(block_of_state(state), &[(facing, "true")]).unwrap_or(state);
    region.set_state(pos.x, pos.y, pos.z, state);
    placed.push(pos);
}

fn add_hanging_vine(
    region: &mut WorldGenRegion,
    pos: Pos,
    facing: &str,
    placed: &mut Vec<Pos>,
) {
    place_vine(region, pos, facing, placed);
    let mut p = pos.below();
    let mut i = 4;
    while is_air(region, p) && i > 0 {
        place_vine(region, p, facing, placed);
        p = p.below();
        i -= 1;
    }
}

fn place_circle(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    provider: &BlockStateProvider,
    pos: Pos,
    placed: &mut Vec<Pos>,
) {
    for i in -2i32..=2 {
        for j in -2i32..=2 {
            if i.abs() != 2 || j.abs() != 2 {
                place_block_at(region, rng, provider, pos.offset(i, 0, j), placed);
            }
        }
    }
}

fn place_block_at(
    region: &mut WorldGenRegion,
    rng: &mut Rng,
    provider: &BlockStateProvider,
    pos: Pos,
    placed: &mut Vec<Pos>,
) {
    let mut i = 2;
    while i >= -3 {
        let p = pos.above(i);
        let state = region.get_state(p.x, p.y, p.z);
        if tags::is_in_tag("minecraft:dirt", block_of_state(state)) {
            let new_state = provider.get_state(rng, pos.x, pos.y, pos.z);
            region.set_state(p.x, p.y, p.z, new_state);
            placed.push(p);
            break;
        }
        if !is_air(region, p) && i < 0 {
            break;
        }
        i -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{Chunk, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
    use crate::world::gen::carver::CarvingMask;
    use crate::world::gen::chunk_gen::OverworldGenerator;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    /// Générateur worldgen réel (données Prismine).
    fn generator(seed: i64) -> Rc<OverworldGenerator> {
        assert!(
            crate::minecraft_data::init(),
            "données Prismine requises pour le test mangrove"
        );
        crate::world::gen::with_world_gen(seed, |_| ()).expect("données worldgen disponibles");
        crate::world::gen::world_gen_rc(seed).expect("générateur worldgen")
    }

    /// 9 chunks vides autour de (0, 0).
    fn synthetic_chunks() -> (Vec<Arc<Mutex<Chunk>>>, [(i32, i32); 9]) {
        let mut arcs = Vec::with_capacity(9);
        let mut keys = [(0, 0); 9];
        for dz in -1..=1 {
            for dx in -1..=1 {
                let key = (dx, dz);
                keys[((dx + 1) + (dz + 1) * 3) as usize] = key;
                arcs.push(Arc::new(Mutex::new(Chunk::new(key.0, key.1))));
            }
        }
        (arcs, keys)
    }

    fn fill_world(
        arcs: &[Arc<Mutex<Chunk>>],
        keys: [(i32, i32); 9],
        min_y: i32,
        y_max: i32,
        f: impl Fn(i32, i32, i32) -> u16,
    ) {
        for (i, arc) in arcs.iter().enumerate() {
            let mut chunk = arc.lock().unwrap();
            let (cx, cz) = keys[i];
            for ly in 0..(y_max - min_y) {
                let wy = ly + min_y;
                for lx in 0..CHUNK_SIZE_X {
                    for lz in 0..CHUNK_SIZE_Z {
                        let wx = cx * 16 + lx as i32;
                        let wz = cz * 16 + lz as i32;
                        chunk.set_state(lx, ly as usize, lz, f(wx, wy, wz));
                    }
                }
            }
        }
    }

    /// Place `minecraft:mangrove` via la feature configurée (root_placer réel).
    fn place_mangrove(
        gen: &OverworldGenerator,
        arcs: &[Arc<Mutex<Chunk>>],
        keys: [(i32, i32); 9],
        seed: i64,
        origin: Pos,
    ) -> bool {
        let feature = gen
            .features
            .configured_all
            .get("minecraft:mangrove")
            .expect("configured_feature mangrove")
            .clone();
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (0, 0), gen, &mask);
        let mut rng = Rng::worldgen_seed(seed);
        crate::world::gen::feature::place_feature(&feature, &mut region, &mut rng, origin)
    }

    fn block_state(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name)
            .map(crate::world::block::default_state)
            .unwrap_or(0)
    }

    /// Compte un bloc dans la région, à partir de `min_world_y`.
    fn count_block(arcs: &[Arc<Mutex<Chunk>>], name: &str, min_y: i32, min_world_y: i32) -> usize {
        let id = crate::minecraft_data::id_by_name(name).unwrap_or(0);
        let mut count = 0;
        for arc in arcs {
            let chunk = arc.lock().unwrap();
            for ly in 0..CHUNK_SIZE_Y {
                let wy = min_y + ly as i32;
                if wy < min_world_y {
                    continue;
                }
                for lx in 0..CHUNK_SIZE_X {
                    for lz in 0..CHUNK_SIZE_Z {
                        if block_of_state(chunk.get_state(lx, ly, lz)) == id {
                            count += 1;
                        }
                    }
                }
            }
        }
        count
    }

    fn snapshot(arcs: &[Arc<Mutex<Chunk>>]) -> Vec<u16> {
        let mut states = Vec::new();
        for arc in arcs {
            let chunk = arc.lock().unwrap();
            for i in 0..Chunk::block_count() {
                states.push(chunk.state_at_index(i));
            }
        }
        states
    }

    /// `MangroveRootPlacer` : racines autour/au-dessus du tronc, à travers le
    /// mud (`muddy_mangrove_roots`) et dans l'air (`mangrove_roots`), avec
    /// déterminisme de la graine.
    #[test]
    fn mangrove_root_placer_places_roots_and_is_deterministic() {
        let gen = generator(7);
        let mud = block_state("mud");
        let stone = block_state("stone");
        let build = || {
            let (arcs, keys) = synthetic_chunks();
            fill_world(&arcs, keys, gen.settings.min_y, 100, |_, y, _| {
                if y <= 27 {
                    stone
                } else if y <= 30 {
                    mud
                } else {
                    0
                }
            });
            let ok = place_mangrove(&gen, &arcs, keys, 12345, Pos::new(8, 31, 8));
            (arcs, keys, ok)
        };

        let (arcs, _keys, ok) = build();
        assert!(ok, "la mangrove doit être générée");
        let logs = count_block(&arcs, "mangrove_log", gen.settings.min_y, i32::MIN);
        let roots = count_block(&arcs, "mangrove_roots", gen.settings.min_y, i32::MIN);
        let muddy = count_block(&arcs, "muddy_mangrove_roots", gen.settings.min_y, i32::MIN);
        let aerial = count_block(&arcs, "mangrove_roots", gen.settings.min_y, 31)
            + count_block(&arcs, "muddy_mangrove_roots", gen.settings.min_y, 31);
        println!(
            "[FEATURE] mangrove : {logs} troncs, {roots} mangrove_roots, {muddy} muddy_mangrove_roots"
        );
        assert!(logs > 0, "le tronc de mangrove est posé");
        assert!(roots + muddy > 0, "des racines sont posées autour du tronc");
        assert!(
            aerial > 0,
            "au moins une racine est posée au niveau/au-dessus du tronc"
        );

        // Même graine → même résultat.
        let first = snapshot(&arcs);
        let (arcs2, _keys2, ok2) = build();
        assert!(ok2, "seconde génération");
        assert_eq!(first, snapshot(&arcs2), "génération déterministe");
    }

    /// `TreeFeature.updateLeaves` : les feuilles de l'arbre reçoivent la
    /// propriété `distance` (1..=6 depuis un tronc, jamais 0 ni >7) et restent
    /// `persistent=false` (configs Vanilla).
    #[test]
    fn oak_tree_feature_sets_leaf_distance_and_persistent_false() {
        let gen = generator(42);
        let (arcs, keys) = synthetic_chunks();
        let dirt = block_state("dirt");
        let grass = block_state("grass_block");
        fill_world(&arcs, keys, gen.settings.min_y, 100, |_, y, _| {
            if y < 28 {
                dirt
            } else if y == 28 {
                grass
            } else {
                0
            }
        });
        let feature = gen
            .features
            .configured_all
            .get("minecraft:oak")
            .expect("configured_feature oak")
            .clone();
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
        let mut rng = Rng::worldgen_seed(123);
        assert!(
            crate::world::gen::feature::place_feature(
                &feature,
                &mut region,
                &mut rng,
                Pos::new(8, 29, 8),
            ),
            "chêne généré"
        );
        drop(region);

        let leaves_id = crate::minecraft_data::id_by_name("oak_leaves").unwrap();
        let logs_id = crate::minecraft_data::id_by_name("oak_log").unwrap();
        let mut leaf_count = 0usize;
        let mut log_count = 0usize;
        let mut distances = std::collections::HashSet::new();
        for arc in &arcs {
            let chunk = arc.lock().unwrap();
            for i in 0..Chunk::block_count() {
                let state = chunk.state_at_index(i);
                let block = block_of_state(state);
                if block == leaves_id {
                    leaf_count += 1;
                    let d = crate::world::block::property(state, "distance")
                        .unwrap_or_else(|| panic!("feuille sans propriété distance"))
                        .parse::<i32>()
                        .expect("distance entière");
                    assert!((1..=7).contains(&d), "distance {d} hors 1..=7");
                    assert_eq!(
                        crate::world::block::property(state, "persistent"),
                        Some("false"),
                        "feuille générée non persistante"
                    );
                    distances.insert(d);
                } else if block == logs_id {
                    log_count += 1;
                }
            }
        }
        assert!(log_count > 0, "tronc présent");
        assert!(leaf_count > 8, "feuilles présentes ({leaf_count})");
        assert!(
            distances.contains(&1),
            "au moins une feuille à distance 1 du tronc ({distances:?})"
        );
        assert!(
            distances.iter().any(|d| *d > 1),
            "des feuilles à distance > 1 ({distances:?})"
        );
    }

    /// `updateLeaves` : propagation en largeur depuis les troncs, plafonnée à
    /// 7 (une feuille non atteinte reste à 7), et les blocs déjà posés
    /// (racines/décorateurs) barrent la propagation.
    #[test]
    fn update_leaves_bfs_distances_cap_and_roots() {
        let gen = generator(7);
        let (arcs, keys) = synthetic_chunks();
        let log = block_state("oak_log");
        let leaf_default = {
            let id = crate::minecraft_data::id_by_name("oak_leaves").unwrap();
            crate::world::block::state_with(
                id,
                &[("distance", "7"), ("persistent", "false")],
            )
            .expect("feuilles")
        };
        let root = block_state("mangrove_roots");
        let leaves: &[(i32, i32, i32)] = &[
            // Chaîne horizontale : distances 1..=6 puis 7 (non atteinte).
            (9, 40, 8),
            (10, 40, 8),
            (11, 40, 8),
            (12, 40, 8),
            (13, 40, 8),
            (14, 40, 8),
            (15, 40, 8),
            // Seconde rangée isolée (z=11) : racine en (10, 40, 11) bloquant
            // la feuille (11, 40, 11).
            (9, 40, 11),
            (11, 40, 11),
        ];
        fill_world(&arcs, keys, gen.settings.min_y, 100, |x, y, z| {
            if (x, y, z) == (8, 40, 8) || (x, y, z) == (8, 40, 11) {
                log
            } else if leaves.contains(&(x, y, z)) {
                leaf_default
            } else if (x, y, z) == (10, 40, 11) {
                root
            } else {
                0
            }
        });
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        {
            let guards: Vec<_> = arcs.iter().map(|a| a.lock().unwrap()).collect();
            let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
            let logs = [Pos::new(8, 40, 8), Pos::new(8, 40, 11)];
            let roots = [Pos::new(10, 40, 11)];
            let bbox = BoundingBox::new(8, 40, 8, 15, 40, 11);
            update_leaves(&mut region, &bbox, &logs, &[], &roots);
        }
        let state_at = |x: i32, y: i32, z: i32| -> u16 {
            let lx = (x & 15) as usize;
            let lz = (z & 15) as usize;
            let ly = (y - gen.settings.min_y) as usize;
            for arc in &arcs {
                let c = arc.lock().unwrap();
                if c.chunk_x == (x >> 4) && c.chunk_z == (z >> 4) {
                    return c.get_state(lx, ly, lz);
                }
            }
            panic!("chunk absent")
        };
        let dist = |x: i32, z: i32| -> Option<String> {
            crate::world::block::property(state_at(x, 40, z), "distance").map(str::to_string)
        };
        for (i, x) in (9..=14).enumerate() {
            assert_eq!(
                dist(x, 8).as_deref(),
                Some((i + 1).to_string().as_str()),
                "chaîne distance {} en x={x}",
                i + 1
            );
        }
        assert_eq!(dist(15, 8).as_deref(), Some("7"), "plafond 7 : non modifiée");
        assert_eq!(state_at(15, 40, 8), leaf_default, "état d'origine conservé");
        assert_eq!(dist(9, 11).as_deref(), Some("1"));
        // La racine n'est pas une feuille et bloque le chemin vers (11, 40, 11).
        assert_eq!(state_at(10, 40, 11), root);
        assert_eq!(
            dist(11, 11).as_deref(),
            Some("7"),
            "chemin bloqué : reste à distance 7"
        );
    }

    /// `TreeFeature.place` appelle `StructureTemplate.updateShapeAtEdge` après
    /// `updateLeaves` : une barrière préexistante adjacente au tronc se connecte
    /// au tronc (propriété `east=true`, état préalablement `false`).
    #[test]
    fn tree_place_updates_neighbor_shapes_at_edges() {
        let gen = generator(42);
        let (arcs, keys) = synthetic_chunks();
        let dirt = block_state("dirt");
        let grass = block_state("grass_block");
        let fence = block_state("oak_fence");
        fill_world(&arcs, keys, gen.settings.min_y, 100, |x, y, z| {
            if (x, y, z) == (7, 29, 8) {
                fence
            } else if y < 28 {
                dirt
            } else if y == 28 {
                grass
            } else {
                0
            }
        });
        let before = {
            let chunk = arcs[4].lock().unwrap();
            chunk.get_state(7, (29 - gen.settings.min_y) as usize, 8)
        };
        assert_eq!(property(before, "east"), Some("false"));
        let feature = gen
            .features
            .configured_all
            .get("minecraft:oak")
            .expect("configured_feature oak")
            .clone();
        let mask = CarvingMask::new(gen.settings.min_y, gen.settings.height);
        let guards: Vec<_> = arcs.iter().map(|arc| arc.lock().unwrap()).collect();
        let mut region = WorldGenRegion::new(guards, keys, (0, 0), &gen, &mask);
        let mut rng = Rng::worldgen_seed(123);
        assert!(crate::world::gen::feature::place_feature(
            &feature,
            &mut region,
            &mut rng,
            Pos::new(8, 29, 8),
        ));
        drop(region);
        let chunk = arcs[4].lock().unwrap();
        let after = chunk.get_state(7, (29 - gen.settings.min_y) as usize, 8);
        assert_eq!(property(after, "east"), Some("true"), "barrière connectée au tronc");
    }

}
