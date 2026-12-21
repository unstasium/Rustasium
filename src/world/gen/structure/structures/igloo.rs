//! `IglooStructure` + `IglooPieces` (port de `structures/Igloo*.java`) :
//! igloo NBT (`igloo/top`), échelle (`igloo/middle`) et laboratoire
//! (`igloo/bottom`) — la variante souterraine apparaît une fois sur deux.

use std::rc::Rc;

use super::{Piece, TemplatePiece};
use crate::world::block::block_of_state;
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::template::{
    block_ignore_structure_block, StructurePlaceSettings, StructureTemplate,
};
use crate::world::gen::structure::GenContext;

const STRUCTURE_LOCATION_IGLOO: &str = "igloo/top";
const STRUCTURE_LOCATION_LADDER: &str = "igloo/middle";
const STRUCTURE_LOCATION_LABORATORY: &str = "igloo/bottom";

/// `IglooPieces.PIVOTS`.
fn pivot(name: &str) -> (i32, i32, i32) {
    match name {
        STRUCTURE_LOCATION_IGLOO => (3, 5, 5),
        STRUCTURE_LOCATION_LADDER => (1, 3, 1),
        _ => (3, 6, 7),
    }
}

/// `IglooPieces.OFFSETS`.
fn offset(name: &str) -> (i32, i32, i32) {
    match name {
        STRUCTURE_LOCATION_IGLOO => (0, 0, 0),
        STRUCTURE_LOCATION_LADDER => (2, -3, 4),
        _ => (0, -3, -2),
    }
}

/// `IglooPieces.IglooPiece`.
pub struct IglooPiece {
    inner: TemplatePiece,
}

impl Clone for IglooPiece {
    fn clone(&self) -> Self {
        Self {
            inner: TemplatePiece {
                base: self.inner.base.clone(),
                template_name: self.inner.template_name.clone(),
                template: self.inner.template.clone(),
                settings: self.inner.settings.clone(),
                template_position: self.inner.template_position,
            },
        }
    }
}

impl IglooPiece {
    /// `IglooPiece(templateManager, location, pos, rotation, depth)`.
    pub fn new(
        template: Rc<StructureTemplate>,
        name: &str,
        pos: (i32, i32, i32),
        rotation: crate::world::gen::structure::piece::Rotation,
        depth: i32,
    ) -> Self {
        let settings = StructurePlaceSettings::default()
            .set_rotation(rotation)
            .set_mirror(crate::world::gen::structure::piece::Mirror::None)
            .set_rotation_pivot(pivot(name))
            .add_processor(block_ignore_structure_block());
        let (ox, oy, oz) = offset(name);
        let template_position = (pos.0 + ox, pos.1 + oy - depth, pos.2 + oz);
        Self {
            inner: TemplatePiece::new(0, template, name, settings, template_position),
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.inner.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.inner.base
    }

    /// `minecraft:iglu` (`StructurePieceType.IGLOO`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:iglu"
    }

    /// `IglooPiece.addAdditionalSaveData` (template + `Rot`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::java_piece_nbt;
        use mc_anvil::nbt::Tag;
        let mut fields = self.inner.java_template_fields();
        fields.push(("Rot", Tag::String(self.inner.java_rotation().to_string())));
        java_piece_nbt(self.java_id(), &self.inner.base, fields)
    }

    /// `IglooPiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let name = self.inner.template_name.clone();
        let settings = self.inner.settings.clone();
        let (ox, _, oz) = offset(&name);
        // `calculateRelativePosition(settings, (3 - offX, 0, -offZ))`.
        let rel = crate::world::gen::structure::piece::transform_pos(
            (3 - ox, 0, -oz),
            settings.mirror,
            settings.rotation,
            settings.rotation_pivot,
        );
        let check = (
            self.inner.template_position.0 + rel.0,
            self.inner.template_position.1 + rel.1,
            self.inner.template_position.2 + rel.2,
        );
        let i = world.get_height(HeightmapKind::WorldSurfaceWg, check.0, check.2);
        let saved = self.inner.template_position;
        self.inner.template_position.1 = saved.1 + (i - 90 - 1);
        {
            let inner = &mut self.inner;
            let mut handler = |metadata: &str,
                               pos: (i32, i32, i32),
                               world: &mut dyn StructureWorld,
                               _rng: &mut Rng| {
                // `handleDataMarker("chest")` : air au marqueur, table
                // `chests/igloo_chest` sur le coffre **dessous** (déjà posé
                // par `igloo/bottom`, `setLootTable(…, pos.below(), …)`).
                if metadata.starts_with("chest") {
                    world.set_chest_loot(pos.0, pos.1 - 1, pos.2, "chests/igloo_chest");
                }
                world.set_state(pos.0, pos.1, pos.2, 0);
            };
            inner.post_process(world, rng, writable, chunk_center, &mut handler);
        }
        if name == STRUCTURE_LOCATION_IGLOO {
            let rel = crate::world::gen::structure::piece::transform_pos(
                (3, 0, 5),
                settings.mirror,
                settings.rotation,
                settings.rotation_pivot,
            );
            let blockpos = (
                self.inner.template_position.0 + rel.0,
                self.inner.template_position.1 + rel.1,
                self.inner.template_position.2 + rel.2,
            );
            let below = world.get_state(blockpos.0, blockpos.1 - 1, blockpos.2);
            let below_block = block_of_state(below);
            let ladder = crate::minecraft_data::id_by_name("ladder").unwrap_or(0);
            let snow_block = crate::minecraft_data::id_by_name("snow_block").unwrap_or(0);
            if below_block != 0 && below_block != ladder {
                world.set_state(
                    blockpos.0,
                    blockpos.1,
                    blockpos.2,
                    crate::world::block::default_state(snow_block),
                );
            }
        }
        self.inner.template_position = saved;
    }
}

/// `IglooPieces.addPieces`.
pub fn add_pieces(
    ctx: &mut GenContext,
    pos: (i32, i32, i32),
    rotation: crate::world::gen::structure::piece::Rotation,
) -> Result<Vec<Piece>, String> {
    let mut pieces = Vec::new();
    if ctx.random.next_double() < 0.5 {
        let i = ctx.random.next_int_bounded(8) + 4;
        let laboratory = ctx.template(STRUCTURE_LOCATION_LABORATORY)?;
        pieces.push(Piece::Igloo(IglooPiece::new(
            laboratory,
            STRUCTURE_LOCATION_LABORATORY,
            pos,
            rotation,
            i * 3,
        )));
        for j in 0..i - 1 {
            let ladder = ctx.template(STRUCTURE_LOCATION_LADDER)?;
            pieces.push(Piece::Igloo(IglooPiece::new(
                ladder,
                STRUCTURE_LOCATION_LADDER,
                pos,
                rotation,
                j * 3,
            )));
        }
    }
    let top = ctx.template(STRUCTURE_LOCATION_IGLOO)?;
    pieces.push(Piece::Igloo(IglooPiece::new(
        top,
        STRUCTURE_LOCATION_IGLOO,
        pos,
        rotation,
        0,
    )));
    Ok(pieces)
}

/// `IglooStructure.findGenerationPoint`.
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let stub = ctx.on_top_of_chunk_center(HeightmapKind::WorldSurfaceWg);
    let pos = (ctx.min_block_x(), 90, ctx.min_block_z());
    let rotation = crate::world::gen::structure::piece::Rotation::random(&mut ctx.random);
    let pieces = add_pieces(ctx, pos, rotation).ok()?;
    Some((stub, pieces))
}
