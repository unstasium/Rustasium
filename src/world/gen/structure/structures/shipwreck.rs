//! `ShipwreckStructure` + `ShipwreckPieces` (port de
//! `structures/Shipwreck*.java`) : épaves NBT (20 variantes, 8 palettes de
//! bois), posées sur le fond océanique ou la plage (`is_beached`).

use std::rc::Rc;

use super::{Piece, TemplatePiece};
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{Mirror, PieceBase, Rotation, StructureWorld};
use crate::world::gen::structure::template::{
    block_ignore_structure_and_air, StructurePlaceSettings, StructureTemplate,
};
use crate::world::gen::structure::GenContext;

/// `ShipwreckPieces.PIVOT`.
const PIVOT: (i32, i32, i32) = (4, 0, 15);

const STRUCTURE_LOCATION_BEACHED: &[&str] = &[
    "shipwreck/with_mast",
    "shipwreck/sideways_full",
    "shipwreck/sideways_fronthalf",
    "shipwreck/sideways_backhalf",
    "shipwreck/rightsideup_full",
    "shipwreck/rightsideup_fronthalf",
    "shipwreck/rightsideup_backhalf",
    "shipwreck/with_mast_degraded",
    "shipwreck/rightsideup_full_degraded",
    "shipwreck/rightsideup_fronthalf_degraded",
    "shipwreck/rightsideup_backhalf_degraded",
];

const STRUCTURE_LOCATION_OCEAN: &[&str] = &[
    "shipwreck/with_mast",
    "shipwreck/upsidedown_full",
    "shipwreck/upsidedown_fronthalf",
    "shipwreck/upsidedown_backhalf",
    "shipwreck/sideways_full",
    "shipwreck/sideways_fronthalf",
    "shipwreck/sideways_backhalf",
    "shipwreck/rightsideup_full",
    "shipwreck/rightsideup_fronthalf",
    "shipwreck/rightsideup_backhalf",
    "shipwreck/with_mast_degraded",
    "shipwreck/upsidedown_full_degraded",
    "shipwreck/upsidedown_fronthalf_degraded",
    "shipwreck/upsidedown_backhalf_degraded",
    "shipwreck/sideways_full_degraded",
    "shipwreck/sideways_fronthalf_degraded",
    "shipwreck/sideways_backhalf_degraded",
    "shipwreck/rightsideup_full_degraded",
    "shipwreck/rightsideup_fronthalf_degraded",
    "shipwreck/rightsideup_backhalf_degraded",
];

/// `ShipwreckPieces.ShipwreckPiece`.
pub struct ShipwreckPiece {
    inner: TemplatePiece,
    is_beached: bool,
}

impl Clone for ShipwreckPiece {
    fn clone(&self) -> Self {
        Self {
            inner: TemplatePiece {
                base: self.inner.base.clone(),
                template_name: self.inner.template_name.clone(),
                template: self.inner.template.clone(),
                settings: self.inner.settings.clone(),
                template_position: self.inner.template_position,
            },
            is_beached: self.is_beached,
        }
    }
}

impl ShipwreckPiece {
    pub fn new(
        template: Rc<StructureTemplate>,
        name: &str,
        pos: (i32, i32, i32),
        rotation: Rotation,
        is_beached: bool,
    ) -> Self {
        let settings = StructurePlaceSettings::default()
            .set_rotation(rotation)
            .set_mirror(Mirror::None)
            .set_rotation_pivot(PIVOT)
            .add_processor(block_ignore_structure_and_air());
        Self {
            inner: TemplatePiece::new(0, template, name, settings, pos),
            is_beached,
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.inner.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.inner.base
    }

    /// `minecraft:shipwreck` (`StructurePieceType.SHIPWRECK_PIECE`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:shipwreck"
    }

    /// `ShipwreckPiece.addAdditionalSaveData` (template, `Rot`, `isBeached`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let mut fields = self.inner.java_template_fields();
        fields.push(("isBeached", nbt_bool(self.is_beached)));
        fields.push(("Rot", Tag::String(self.inner.java_rotation().to_string())));
        java_piece_nbt(self.java_id(), &self.inner.base, fields)
    }

    /// `ShipwreckPiece.postProcess` : hauteur moyenne (ou minimale pour les
    /// épaves échouées) du fond, puis placement du template.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let size = self.inner.template.size;
        let heightmap = if self.is_beached {
            HeightmapKind::WorldSurfaceWg
        } else {
            HeightmapKind::OceanFloorWg
        };
        let mut max_build = world.max_y();
        let mut average;
        let k = size.0 * size.2;
        if k == 0 {
            average = world.get_height(
                heightmap,
                self.inner.template_position.0,
                self.inner.template_position.2,
            );
        } else {
            let mut sum = 0i64;
            for dx in 0..size.0 {
                for dz in 0..size.2 {
                    let l = world.get_height(
                        heightmap,
                        self.inner.template_position.0 + dx,
                        self.inner.template_position.2 + dz,
                    );
                    sum += l as i64;
                    max_build = max_build.min(l);
                }
            }
            average = (sum / k as i64) as i32;
        }
        if self.is_beached {
            average = max_build - size.1 / 2 - rng.next_int_bounded(3);
        }
        self.inner.template_position.1 = average;
        let inner = &mut self.inner;
        let mut handler = |metadata: &str,
                           pos: (i32, i32, i32),
                           world: &mut dyn StructureWorld,
                           _rng: &mut Rng| {
            // `handleDataMarker` : la table de butin est posée sur le coffre
            // **sous** le marqueur, déjà placé par le template
            // (`RandomizableContainerBlockEntity.setLootTable(level, random,
            // pos.below(), …)` — la table sera tirée à l'ouverture).
            if let Some(table) = marker_loot(metadata) {
                world.set_chest_loot(pos.0, pos.1 - 1, pos.2, table);
            }
        };
        inner.post_process(world, rng, writable, chunk_center, &mut handler);
    }
}

/// Table de butin d'un marqueur `DATA` d'épave (`ShipwreckPieces.
/// handleDataMarker` → `BuiltInLootTables`).
pub fn marker_loot(metadata: &str) -> Option<&'static str> {
    if metadata.starts_with("map_chest") {
        Some("chests/shipwreck_map")
    } else if metadata.starts_with("treasure_chest") {
        Some("chests/shipwreck_treasure")
    } else if metadata.starts_with("supply_chest") {
        Some("chests/shipwreck_supply")
    } else {
        None
    }
}

/// `ShipwreckPieces.addPieces`.
pub fn add_pieces(
    ctx: &mut GenContext,
    pos: (i32, i32, i32),
    rotation: Rotation,
    is_beached: bool,
) -> Result<Vec<Piece>, String> {
    let locations = if is_beached {
        STRUCTURE_LOCATION_BEACHED
    } else {
        STRUCTURE_LOCATION_OCEAN
    };
    let index = ctx.random.next_int_bounded(locations.len() as i32) as usize;
    let name = locations[index];
    let template = ctx.template(name)?;
    Ok(vec![Piece::Shipwreck(ShipwreckPiece::new(
        template, name, pos, rotation, is_beached,
    ))])
}

/// `ShipwreckStructure.findGenerationPoint`.
pub fn find_generation_point(
    ctx: &mut GenContext,
    is_beached: bool,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let kind = if is_beached {
        HeightmapKind::WorldSurfaceWg
    } else {
        HeightmapKind::OceanFloorWg
    };
    let stub = ctx.on_top_of_chunk_center(kind);
    let rotation = Rotation::random(&mut ctx.random);
    let pos = (ctx.min_block_x(), 90, ctx.min_block_z());
    let pieces = add_pieces(ctx, pos, rotation, is_beached).ok()?;
    Some((stub, pieces))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `handleDataMarker` de l'épave : mapping marqueur → table `chests/…`
    /// (`ShipwreckPieces.d`), et les trois tables existent réellement.
    #[test]
    fn marker_metadata_maps_to_shipwreck_loot_tables() {
        assert_eq!(marker_loot("map_chest"), Some("chests/shipwreck_map"));
        assert_eq!(
            marker_loot("treasure_chest"),
            Some("chests/shipwreck_treasure")
        );
        assert_eq!(marker_loot("supply_chest"), Some("chests/shipwreck_supply"));
        assert_eq!(marker_loot("drowned"), None);
        assert!(crate::minecraft_data::init(), "données requises");
        for table in [
            "chests/shipwreck_map",
            "chests/shipwreck_treasure",
            "chests/shipwreck_supply",
        ] {
            assert!(crate::minecraft_data::loot::table_exists(table), "{table}");
        }
    }
}
