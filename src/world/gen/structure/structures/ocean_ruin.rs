//! `OceanRuinStructure` + `OceanRuinPieces` (port de
//! `structures/OceanRuin*.java`) : ruines sous-marines NBT (chaudes/froides,
//! petites/grandes), clusters, sable/gravier suspects (`CappedProcessor`).

use std::rc::Rc;

use super::{Piece, TemplatePiece};
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::{next_int_between, random_between_inclusive, Rng};
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{
    transform_pos, Mirror, PieceBase, Rotation, StructureWorld,
};
use crate::world::gen::structure::template::{
    block_ignore_structure_and_air, Processor, StructurePlaceSettings, StructureTemplate,
};
use crate::world::gen::structure::GenContext;

const WARM_RUINS: &[&str] = &[
    "underwater_ruin/warm_1",
    "underwater_ruin/warm_2",
    "underwater_ruin/warm_3",
    "underwater_ruin/warm_4",
    "underwater_ruin/warm_5",
    "underwater_ruin/warm_6",
    "underwater_ruin/warm_7",
    "underwater_ruin/warm_8",
];
const RUINS_BRICK: &[&str] = &[
    "underwater_ruin/brick_1",
    "underwater_ruin/brick_2",
    "underwater_ruin/brick_3",
    "underwater_ruin/brick_4",
    "underwater_ruin/brick_5",
    "underwater_ruin/brick_6",
    "underwater_ruin/brick_7",
    "underwater_ruin/brick_8",
];
const RUINS_CRACKED: &[&str] = &[
    "underwater_ruin/cracked_1",
    "underwater_ruin/cracked_2",
    "underwater_ruin/cracked_3",
    "underwater_ruin/cracked_4",
    "underwater_ruin/cracked_5",
    "underwater_ruin/cracked_6",
    "underwater_ruin/cracked_7",
    "underwater_ruin/cracked_8",
];
const RUINS_MOSSY: &[&str] = &[
    "underwater_ruin/mossy_1",
    "underwater_ruin/mossy_2",
    "underwater_ruin/mossy_3",
    "underwater_ruin/mossy_4",
    "underwater_ruin/mossy_5",
    "underwater_ruin/mossy_6",
    "underwater_ruin/mossy_7",
    "underwater_ruin/mossy_8",
];
const BIG_RUINS_BRICK: &[&str] = &[
    "underwater_ruin/big_brick_1",
    "underwater_ruin/big_brick_2",
    "underwater_ruin/big_brick_3",
    "underwater_ruin/big_brick_8",
];
const BIG_RUINS_MOSSY: &[&str] = &[
    "underwater_ruin/big_mossy_1",
    "underwater_ruin/big_mossy_2",
    "underwater_ruin/big_mossy_3",
    "underwater_ruin/big_mossy_8",
];
const BIG_RUINS_CRACKED: &[&str] = &[
    "underwater_ruin/big_cracked_1",
    "underwater_ruin/big_cracked_2",
    "underwater_ruin/big_cracked_3",
    "underwater_ruin/big_cracked_8",
];
const BIG_WARM_RUINS: &[&str] = &[
    "underwater_ruin/big_warm_4",
    "underwater_ruin/big_warm_5",
    "underwater_ruin/big_warm_6",
    "underwater_ruin/big_warm_7",
];

/// `OceanRuinPiece`.
pub struct OceanRuinPiece {
    inner: TemplatePiece,
    warm: bool,
    integrity: f32,
    is_large: bool,
}

impl Clone for OceanRuinPiece {
    fn clone(&self) -> Self {
        Self {
            inner: TemplatePiece {
                base: self.inner.base.clone(),
                template_name: self.inner.template_name.clone(),
                template: self.inner.template.clone(),
                settings: self.inner.settings.clone(),
                template_position: self.inner.template_position,
            },
            warm: self.warm,
            integrity: self.integrity,
            is_large: self.is_large,
        }
    }
}

fn ruin_settings(rotation: Rotation, integrity: f32, warm: bool) -> StructurePlaceSettings {
    let input =
        crate::minecraft_data::id_by_name(if warm { "sand" } else { "gravel" }).unwrap_or(0);
    let result = crate::minecraft_data::id_by_name(if warm {
        "suspicious_sand"
    } else {
        "suspicious_gravel"
    })
    .unwrap_or(0);
    StructurePlaceSettings::default()
        .set_rotation(rotation)
        .set_mirror(Mirror::None)
        .add_processor(Processor::BlockRot {
            integrity,
            rottable: None,
        })
        .add_processor(block_ignore_structure_and_air())
        .add_processor(Processor::CappedRule {
            limit: 5,
            input_block: input,
            result,
            loot_table: Some(if warm {
                "archaeology/ocean_ruin_warm"
            } else {
                "archaeology/ocean_ruin_cold"
            }),
        })
}

impl OceanRuinPiece {
    pub fn new(
        template: Rc<StructureTemplate>,
        name: &str,
        pos: (i32, i32, i32),
        rotation: Rotation,
        integrity: f32,
        warm: bool,
        is_large: bool,
    ) -> Self {
        Self {
            inner: TemplatePiece::new(
                0,
                template,
                name,
                ruin_settings(rotation, integrity, warm),
                pos,
            ),
            warm,
            integrity,
            is_large,
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.inner.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.inner.base
    }

    /// `minecraft:orp` (`StructurePieceType.OCEAN_RUIN`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:orp"
    }

    /// `OceanRuinPiece.addAdditionalSaveData`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let mut fields = self.inner.java_template_fields();
        fields.push(("Rot", Tag::String(self.inner.java_rotation().to_string())));
        fields.push(("Integrity", Tag::Float(self.integrity)));
        fields.push((
            "BiomeType",
            Tag::String(if self.warm { "WARM" } else { "COLD" }.to_string()),
        ));
        fields.push(("IsLarge", nbt_bool(self.is_large)));
        java_piece_nbt(self.java_id(), &self.inner.base, fields)
    }

    /// `OceanRuinPiece.postProcess` : fond océanique au centre, puis hauteur
    /// de la pièce (`getHeight`), puis placement.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let i = world.get_height(
            HeightmapKind::OceanFloorWg,
            self.inner.template_position.0,
            self.inner.template_position.2,
        );
        self.inner.template_position.1 = i;
        let size = self.inner.template.size;
        let rel = transform_pos(
            (size.0 - 1, 0, size.2 - 1),
            Mirror::None,
            self.inner.settings.rotation,
            (0, 0, 0),
        );
        let blockpos = (
            self.inner.template_position.0 + rel.0,
            self.inner.template_position.1 + rel.1,
            self.inner.template_position.2 + rel.2,
        );
        self.inner.template_position.1 =
            piece_height(world, self.inner.template_position, blockpos);
        let warm = self.warm;
        let is_large = self.is_large;
        let inner = &mut self.inner;
        let mut handler = |metadata: &str,
                           pos: (i32, i32, i32),
                           world: &mut dyn StructureWorld,
                           rng: &mut Rng| {
            match metadata {
                "chest" => {
                    let chest = crate::minecraft_data::id_by_name("chest").unwrap_or(0);
                    let waterlogged = block_of_state(world.get_state(pos.0, pos.1, pos.2))
                        == crate::world::chunk::BLOCK_WATER;
                    let state = state_with(
                        chest,
                        &[("waterlogged", if waterlogged { "true" } else { "false" })],
                    )
                    .unwrap_or_else(|| default_state(chest));
                    world.set_state(pos.0, pos.1, pos.2, state);
                    // `ChestBlockEntity.setLootTable(…, UNDERWATER_RUIN_BIG/
                    // SMALL)` : table tirée à l'ouverture ; le tirage de
                    // graine Vanilla (`nextLong`) reste consommé.
                    let seed = rng.next_long();
                    world.set_chest_loot_with_seed(
                        pos.0,
                        pos.1,
                        pos.2,
                        if is_large {
                            "chests/underwater_ruin_big"
                        } else {
                            "chests/underwater_ruin_small"
                        },
                        seed,
                    );
                }
                "drowned" => {
                    let sea_level = 63;
                    if pos.1 > sea_level {
                        world.set_state(pos.0, pos.1, pos.2, 0);
                    } else {
                        world.set_state(
                            pos.0,
                            pos.1,
                            pos.2,
                            default_state(crate::world::chunk::BLOCK_WATER),
                        );
                    }
                    let _ = warm;
                }
                _ => {}
            }
        };
        inner.post_process(world, rng, writable, chunk_center, &mut handler);
    }
}

/// `OceanRuinPiece.getHeight(a, level, b)`.
fn piece_height(world: &dyn StructureWorld, a: (i32, i32, i32), b: (i32, i32, i32)) -> i32 {
    let mut i = a.1;
    let mut j = 512;
    let k = i - 1;
    let mut l = 0;
    let min_x = a.0.min(b.0);
    let max_x = a.0.max(b.0);
    let min_z = a.2.min(b.2);
    let max_z = a.2.max(b.2);
    let ice = |block: u16| {
        matches!(
            crate::minecraft_data::block_name(block),
            "ice" | "packed_ice" | "blue_ice" | "frosted_ice"
        )
    };
    for x in min_x..=max_x {
        for z in min_z..=max_z {
            let mut k1 = a.1 - 1;
            let mut state = world.get_state(x, k1, z);
            let mut fluid = block_of_state(state) == crate::world::chunk::BLOCK_WATER;
            while (crate::world::block::is_air_state(state) || fluid || ice(block_of_state(state)))
                && k1 > world.min_y() + 1
            {
                k1 -= 1;
                state = world.get_state(x, k1, z);
                fluid = block_of_state(state) == crate::world::chunk::BLOCK_WATER;
            }
            j = j.min(k1);
            if k1 < k - 2 {
                l += 1;
            }
        }
    }
    let l1 = (a.0 - b.0).abs();
    if k - j > 2 && l > l1 - 2 {
        i = j + 1;
    }
    i
}

/// `OceanRuinPieces.addPieces`.
pub fn add_pieces(
    ctx: &mut GenContext,
    pos: (i32, i32, i32),
    rotation: Rotation,
    warm: bool,
    large_probability: f32,
    cluster_probability: f32,
) -> Result<Vec<Piece>, String> {
    let mut pieces = Vec::new();
    let flag = ctx.random.next_float() <= large_probability;
    let f = if flag { 0.9 } else { 0.8 };
    add_piece(ctx, &mut pieces, pos, rotation, warm, flag, f)?;
    if flag && ctx.random.next_float() <= cluster_probability {
        add_cluster_ruins(ctx, &mut pieces, rotation, pos, warm)?;
    }
    Ok(pieces)
}

fn add_piece(
    ctx: &mut GenContext,
    pieces: &mut Vec<Piece>,
    pos: (i32, i32, i32),
    rotation: Rotation,
    warm: bool,
    large: bool,
    integrity: f32,
) -> Result<(), String> {
    if warm {
        let list = if large { BIG_WARM_RUINS } else { WARM_RUINS };
        let index = ctx.random.next_int_bounded(list.len() as i32) as usize;
        let name = list[index];
        let template = ctx.template(name)?;
        pieces.push(Piece::OceanRuin(OceanRuinPiece::new(
            template, name, pos, rotation, integrity, warm, large,
        )));
    } else {
        let (brick, cracked, mossy) = if large {
            (BIG_RUINS_BRICK, BIG_RUINS_CRACKED, BIG_RUINS_MOSSY)
        } else {
            (RUINS_BRICK, RUINS_CRACKED, RUINS_MOSSY)
        };
        let i = ctx.random.next_int_bounded(brick.len() as i32) as usize;
        for (list, integ) in [(brick, integrity), (cracked, 0.7), (mossy, 0.5)] {
            let name = list[i];
            let template = ctx.template(name)?;
            pieces.push(Piece::OceanRuin(OceanRuinPiece::new(
                template, name, pos, rotation, integ, warm, large,
            )));
        }
    }
    Ok(())
}

/// `OceanRuinPieces.addClusterRuins`.
fn add_cluster_ruins(
    ctx: &mut GenContext,
    pieces: &mut Vec<Piece>,
    rotation: Rotation,
    pos: (i32, i32, i32),
    warm: bool,
) -> Result<(), String> {
    let blockpos = (pos.0, 90, pos.2);
    let rel = transform_pos((15, 0, 15), Mirror::None, rotation, (0, 0, 0));
    let blockpos1 = (blockpos.0 + rel.0, blockpos.1 + rel.1, blockpos.2 + rel.2);
    let boundingbox = BoundingBox::from_corners(blockpos, blockpos1);
    let blockpos2 = (
        blockpos.0.min(blockpos1.0),
        blockpos.1,
        blockpos.2.min(blockpos1.2),
    );
    let mut list = all_positions(&mut ctx.random, blockpos2);
    let i = next_int_between(&mut ctx.random, 4, 8);
    for _ in 0..i {
        if list.is_empty() {
            break;
        }
        let k = ctx.random.next_int_bounded(list.len() as i32) as usize;
        let blockpos3 = list.remove(k);
        let rotation = Rotation::random(&mut ctx.random);
        let rel = transform_pos((5, 0, 6), Mirror::None, rotation, (0, 0, 0));
        let blockpos4 = (
            blockpos3.0 + rel.0,
            blockpos3.1 + rel.1,
            blockpos3.2 + rel.2,
        );
        let bbox1 = BoundingBox::from_corners(blockpos3, blockpos4);
        if !bbox1.intersects(&boundingbox) {
            add_piece(ctx, pieces, blockpos3, rotation, warm, false, 0.8)?;
        }
    }
    Ok(())
}

/// `OceanRuinPieces.allPositions`.
fn all_positions(rng: &mut Rng, pos: (i32, i32, i32)) -> Vec<(i32, i32, i32)> {
    let mut list = Vec::with_capacity(8);
    let m = |rng: &mut Rng, min: i32, max: i32| rng.next_int_bounded(max - min + 1) + min;
    list.push((pos.0 - 16 + m(rng, 1, 8), pos.1, pos.2 + 16 + m(rng, 1, 7)));
    list.push((pos.0 - 16 + m(rng, 1, 8), pos.1, pos.2 + m(rng, 1, 7)));
    list.push((pos.0 - 16 + m(rng, 1, 8), pos.1, pos.2 - 16 + m(rng, 4, 8)));
    list.push((pos.0 + m(rng, 1, 7), pos.1, pos.2 + 16 + m(rng, 1, 7)));
    list.push((pos.0 + m(rng, 1, 7), pos.1, pos.2 - 16 + m(rng, 4, 6)));
    list.push((pos.0 + 16 + m(rng, 1, 7), pos.1, pos.2 + 16 + m(rng, 3, 8)));
    list.push((pos.0 + 16 + m(rng, 1, 7), pos.1, pos.2 + m(rng, 1, 7)));
    list.push((pos.0 + 16 + m(rng, 1, 7), pos.1, pos.2 - 16 + m(rng, 4, 8)));
    list
}

/// `OceanRuinStructure.findGenerationPoint`.
pub fn find_generation_point(
    ctx: &mut GenContext,
    warm: bool,
    large_probability: f32,
    cluster_probability: f32,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let stub = ctx.on_top_of_chunk_center(HeightmapKind::OceanFloorWg);
    let blockpos = (ctx.min_block_x(), 90, ctx.min_block_z());
    let rotation = Rotation::random(&mut ctx.random);
    let pieces = add_pieces(
        ctx,
        blockpos,
        rotation,
        warm,
        large_probability,
        cluster_probability,
    )
    .ok()?;
    let _ = random_between_inclusive;
    Some((stub, pieces))
}
