//! `NetherFossilStructure` + `NetherFossilPieces` (port de
//! `world/level/levelgen/structure/structures/NetherFossil*.java`) : un fossile
//! NBT (`nether_fossils/fossil_1..14`) posé sur une poche d'air au-dessus du
//! sol du Nether (ou du soul sand).

use std::rc::Rc;

use super::{Piece, TemplatePiece};
use crate::world::block::block_of_state;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{Mirror, PieceBase, Rotation, StructureWorld};
use crate::world::gen::structure::template::{
    block_ignore_structure_and_air, StructurePlaceSettings, StructureTemplate,
};
use crate::world::gen::structure::GenContext;
use crate::world::gen::value_providers::{HeightProvider, WorldGenContext};

/// `NetherFossilStructure.findGenerationPoint`.
pub fn find_generation_point(
    ctx: &mut GenContext,
    height: &HeightProvider,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let x = ctx.min_block_x() + ctx.random.next_int_bounded(16);
    let z = ctx.min_block_z() + ctx.random.next_int_bounded(16);
    let sea_level = ctx.gen.gen_settings.sea_level;
    let world_ctx = WorldGenContext {
        min_y: ctx.gen.settings.min_y,
        height: ctx.gen.settings.height,
    };
    let mut y = height.sample(&mut ctx.random, &world_ctx);
    let min_y = ctx.gen.settings.min_y;
    let column = ctx.gen.base_column(x, z);
    let block_at = |y: i32| -> u16 {
        usize::try_from(y - min_y)
            .ok()
            .and_then(|i| column.get(i).copied())
            .unwrap_or(0)
    };
    let soul_sand = crate::minecraft_data::id_by_name("soul_sand").unwrap_or(u16::MAX);
    while y > sea_level {
        let current = block_at(y);
        y -= 1;
        let below = block_at(y);
        let below_block = block_of_state(below);
        // `isFaceSturdy(…, UP)` : bloc plein et non `soul_sand` (qui n'offre
        // pas de face solide vers le haut malgré son modèle plein).
        let sturdy = below_block != 0
            && crate::world::chunk::Chunk::is_solid(below_block)
            && below_block != soul_sand;
        if crate::world::block::is_air_state(current) && (below_block == soul_sand || sturdy) {
            break;
        }
    }
    if y <= sea_level {
        return None;
    }
    let stub = (x, y, z);
    // `NetherFossilPieces.addPieces` : rotation puis template au hasard.
    let rotation = Rotation::random(&mut ctx.random);
    let index = ctx.random.next_int_bounded(14) + 1;
    let name = format!("nether_fossils/fossil_{index}");
    let template = ctx.template(&name).ok()?;
    let piece = NetherFossilPiece::new(template, &name, stub, rotation);
    Some((stub, vec![Piece::NetherFossil(piece)]))
}

/// `NetherFossilPieces.NetherFossilPiece`.
pub struct NetherFossilPiece {
    inner: TemplatePiece,
}

impl Clone for NetherFossilPiece {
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

impl NetherFossilPiece {
    pub fn new(
        template: Rc<StructureTemplate>,
        name: &str,
        pos: (i32, i32, i32),
        rotation: Rotation,
    ) -> Self {
        let settings = StructurePlaceSettings::default()
            .set_rotation(rotation)
            .set_mirror(Mirror::None)
            .add_processor(block_ignore_structure_and_air());
        Self {
            inner: TemplatePiece::new(0, template, name, settings, pos),
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.inner.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.inner.base
    }

    /// `minecraft:nefos` (`StructurePieceType.NETHER_FOSSIL`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:nefos"
    }

    /// `NetherFossilPiece.addAdditionalSaveData` (template + `Rot`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::java_piece_nbt;
        use mc_anvil::nbt::Tag;
        let mut fields = self.inner.java_template_fields();
        fields.push(("Rot", Tag::String(self.inner.java_rotation().to_string())));
        java_piece_nbt(self.java_id(), &self.inner.base, fields)
    }

    /// `NetherFossilPiece.postProcess` : élargit la boîte inscriptible au fossile
    /// complet avant le placement du template.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let fossil = self
            .inner
            .template
            .bounding_box(&self.inner.settings, self.inner.template_position);
        writable.encapsulate(&fossil);
        self.inner
            .post_process(world, rng, writable, chunk_center, &mut |_, _, _, _| {});
    }
}
