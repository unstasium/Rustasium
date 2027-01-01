//! `EndCityStructure` + `EndCityPieces` — port fidèle 1:1 des templates NBT
//! (`structures/EndCityPieces.java`, Minecraft Java 1.20.1).
//!
//! La génération reproduit `EndCityPieces.startHouseTower` et les quatre
//! `SectionGenerator` Vanilla (`HOUSE_TOWER_GENERATOR`, `TOWER_GENERATOR`,
//! `TOWER_BRIDGE_GENERATOR`, `FAT_TOWER_GENERATOR`) à partir des 20 templates
//! `minecraft_data_json/worldgen/structures/end_city/*.nbt` :
//!   - `addPiece` calcule la position de la pièce via
//!     `StructureTemplate.calculateConnectedPosition` (transformation de
//!     l'offset par la rotation de la pièce parente, pivot `ZERO`) ;
//!   - `recursiveChildren` génère dans une liste temporaire, tire
//!     `nextInt()` pour `GD` (`genDepth`) de toutes les pièces du lot, puis
//!     rejette le lot si une pièce entre en collision avec une pièce déjà
//!     retenue dont `GD` diffère de celui du parent ;
//!   - `TOWER_BRIDGE_GENERATOR.shipCreated` est réinitialisé au début de la
//!     cité puis partagé par toute la récursion (un seul vaisseau par cité) ;
//!   - `EndCityPiece.makeSettings(OW, rotation)` : `ignoreEntities = true`,
//!     `BlockIgnoreProcessor.STRUCTURE_BLOCK` si `OW` (vrai) sinon
//!     `STRUCTURE_AND_AIR`, rotation demandée ;
//!   - `handleDataMarker` : marqueur `Chest` → table `chests/end_city_treasure`
//!     sur le bloc **sous** le marqueur ; `Sentry` → shulker ; `Elytra` →
//!     cadre d'objet contenant l'élytre, filtrés par la boîte inscriptible et
//!     `Level.isInSpawnableBounds`.
//!
//! `EndCityStructure.findGenerationPoint` (rotation aléatoire,
//! `getLowestYIn5by5BoxOffset7Blocks`, `y < 60` → rien) est dans
//! [`super::find_valid_generation_point`].
//!
//! Écarts documentés :
//!   - les entités/objets des marqueurs sont exposés par
//!     `Piece::spawned_entities`/`spawned_items` (canal du worldgen moteur) :
//!     le shulker est créé à `(x + 0.5, y, z + 0.5)` par `app::mobs` et le
//!     cadre d'objet porte la direction `placeSettings.getRotation()
//!     .rotate(Direction.SOUTH)` (troisième composante du tuple
//!     `spawned_items`) ;
//!   - `Level.isInSpawnableBounds` est appliqué aux positions des marqueurs
//!     (`|x|,|z| < 30 000 000`, `-20 000 000 ≤ y < 20 000 000`).

use std::rc::Rc;

use super::super::bounding::BoundingBox;
use super::super::piece::{
    transform_pos, Mirror, PieceBase, Rotation, StructureWorld,
};
use crate::world::gen::rng::Rng;
use super::super::template::{
    block_ignore_structure_and_air, block_ignore_structure_block, StructurePlaceSettings,
    StructureTemplate,
};
use super::super::GenContext;
use super::{Piece, TemplatePiece};

/// Table de butin des coffres de la cité de l'End (`BuiltInLootTables.END_CITY_TREASURE`).
pub const LOOT_TABLE: &str = "chests/end_city_treasure";

/// `EndCityPieces.MAX_GEN_DEPTH`.
pub const MAX_GEN_DEPTH: i32 = 8;

/// `EndCityPieces.TOWER_BRIDGES`.
pub const TOWER_BRIDGES: [(Rotation, (i32, i32, i32)); 4] = [
    (Rotation::None, (1, -1, 0)),
    (Rotation::Clockwise90, (6, -1, 1)),
    (Rotation::CounterClockwise90, (0, -1, 5)),
    (Rotation::Clockwise180, (5, -1, 6)),
];

/// `EndCityPieces.FAT_TOWER_BRIDGES`.
pub const FAT_TOWER_BRIDGES: [(Rotation, (i32, i32, i32)); 4] = [
    (Rotation::None, (4, -1, 0)),
    (Rotation::Clockwise90, (12, -1, 4)),
    (Rotation::CounterClockwise90, (0, -1, 8)),
    (Rotation::Clockwise180, (8, -1, 12)),
];

/// `EndCityPieces.SectionGenerator` (les quatre générateurs Vanilla).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SectionGenerator {
    HouseTower,
    Tower,
    TowerBridge,
    FatTower,
}

/// `EndCityPieces.EndCityPiece` : pièce `TemplateStructurePiece` (template
/// `end_city/<nom>`), avec la rotation, le drapeau `OW` et les marqueurs
/// d'entités/objets collectés depuis le template.
pub struct EndCityPiece {
    inner: TemplatePiece,
    /// Nom court du template (`base_floor`, `ship`…) tel que stocké dans le
    /// champ NBT `Template` (`makeResourceLocation` ajoute `end_city/`).
    short_name: String,
    rotation: Rotation,
    /// `OW` : `true` = `BlockIgnoreProcessor.STRUCTURE_BLOCK`, `false` =
    /// `STRUCTURE_AND_AIR` (air ignoré).
    overwrite: bool,
    entities: Vec<((i32, i32, i32), &'static str)>,
    items: Vec<((i32, i32, i32), &'static str, &'static str)>,
}

impl Clone for EndCityPiece {
    fn clone(&self) -> Self {
        Self {
            inner: TemplatePiece {
                base: self.inner.base.clone(),
                template_name: self.inner.template_name.clone(),
                template: self.inner.template.clone(),
                settings: self.inner.settings.clone(),
                template_position: self.inner.template_position,
            },
            short_name: self.short_name.clone(),
            rotation: self.rotation,
            overwrite: self.overwrite,
            entities: self.entities.clone(),
            items: self.items.clone(),
        }
    }
}

impl EndCityPiece {
    /// `EndCityPiece.makeSettings(overwrite, rotation)`.
    pub fn make_settings(overwrite: bool, rotation: Rotation) -> StructurePlaceSettings {
        let mut settings = StructurePlaceSettings::default()
            .set_rotation(rotation)
            .set_mirror(Mirror::None)
            .add_processor(if overwrite {
                block_ignore_structure_block()
            } else {
                block_ignore_structure_and_air()
            });
        settings.ignore_entities = true;
        settings
    }

    /// Construit une pièce depuis le template `end_city/<short_name>`.
    pub fn new(
        ctx: &GenContext<'_>,
        short_name: &str,
        template_position: (i32, i32, i32),
        rotation: Rotation,
        overwrite: bool,
    ) -> Result<Self, String> {
        let location = format!("end_city/{short_name}");
        let template: Rc<StructureTemplate> = ctx.template(&location)?;
        let settings = Self::make_settings(overwrite, rotation);
        let inner = TemplatePiece::new(
            0,
            template,
            short_name,
            settings,
            template_position,
        );
        let mut piece = Self {
            inner,
            short_name: short_name.to_string(),
            rotation,
            overwrite,
            entities: Vec::new(),
            items: Vec::new(),
        };
        piece.collect_markers();
        Ok(piece)
    }

    /// `EndCityPiece.handleDataMarker` : collecte les marqueurs `Sentry` et
    /// `Elytra` (le marqueur `Chest` est traité au `postProcess` par chunk
    /// comme Vanilla). Filtre `boundingBox.isInside` + `isInSpawnableBounds`.
    fn collect_markers(&mut self) {
        let structure_block =
            crate::minecraft_data::id_by_name("structure_block").unwrap_or(0);
        if structure_block == 0 {
            return;
        }
        let markers = self.inner.template.filter_blocks(
            self.inner.template_position,
            &self.inner.settings,
            structure_block,
        );
        let bbox = self.inner.base.bounding_box;
        for (x, y, z, _, nbt) in markers {
            let Some(nbt) = nbt else {
                continue;
            };
            if nbt.string("mode") != Some("DATA") {
                continue;
            }
            let metadata = nbt.string("metadata").unwrap_or("");
            if !bbox.is_inside(x, y, z) || !is_in_spawnable_bounds((x, y, z)) {
                continue;
            }
            if metadata.starts_with("Sentry") {
                self.entities.push(((x, y, z), "shulker"));
            } else if metadata.starts_with("Elytra") {
                // `placeSettings.getRotation().rotate(Direction.SOUTH)` :
                // le cadre d'objet est orienté comme la pièce tournée.
                let facing = match self
                    .rotation
                    .rotate_dir(crate::world::gen::block_predicate::Dir::South)
                {
                    crate::world::gen::block_predicate::Dir::North => "north",
                    crate::world::gen::block_predicate::Dir::East => "east",
                    crate::world::gen::block_predicate::Dir::West => "west",
                    _ => "south",
                };
                self.items.push(((x, y, z), "elytra", facing));
            }
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.inner.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.inner.base
    }

    pub fn rotation(&self) -> Rotation {
        self.rotation
    }

    pub fn overwrite(&self) -> bool {
        self.overwrite
    }

    pub fn template_position(&self) -> (i32, i32, i32) {
        self.inner.template_position
    }

    pub fn template_name(&self) -> &str {
        &self.short_name
    }

    pub fn spawned_entities(&self) -> &[((i32, i32, i32), &'static str)] {
        &self.entities
    }

    pub fn spawned_items(&self) -> &[((i32, i32, i32), &'static str, &'static str)] {
        &self.items
    }

    /// `EndCityPiece.addAdditionalSaveData` : `TPX/TPY/TPZ`, `Template` (nom
    /// court, sans namespace), `Rot` et `OW`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let pos = self.inner.template_position;
        let fields = vec![
            ("TPX", Tag::Int(pos.0)),
            ("TPY", Tag::Int(pos.1)),
            ("TPZ", Tag::Int(pos.2)),
            ("Template", Tag::String(self.short_name.clone())),
            ("Rot", Tag::String(self.rotation.name().to_string())),
            ("OW", nbt_bool(self.overwrite)),
        ];
        java_piece_nbt("minecraft:ecp", &self.inner.base, fields)
    }

    /// `EndCityPiece.postProcess` : place le template dans la boîte
    /// inscriptible puis traite les marqueurs `DATA` (`Chest` → table de
    /// butin sous le marqueur).
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let writable_copy = *writable;
        let mut handler = |metadata: &str,
                           pos: (i32, i32, i32),
                           world: &mut dyn StructureWorld,
                           _rng: &mut Rng| {
            if metadata.starts_with("Chest") {
                let below = (pos.0, pos.1 - 1, pos.2);
                if writable_copy.is_inside(below.0, below.1, below.2) {
                    world.set_chest_loot(below.0, below.1, below.2, LOOT_TABLE);
                }
            }
            // `Sentry`/`Elytra` sont matérialisés via `spawned_entities` /
            // `spawned_items` (canal du worldgen moteur), filtrés par chunk.
        };
        self.inner
            .post_process(world, rng, writable, chunk_center, &mut handler);
    }
}

/// `Level.isInSpawnableBounds` (1.20.1) : bornes horizontales ±30 000 000 et
/// hauteur `[-20 000 000, 20 000 000)`.
pub fn is_in_spawnable_bounds((x, y, z): (i32, i32, i32)) -> bool {
    x >= -30_000_000
        && z >= -30_000_000
        && x < 30_000_000
        && z < 30_000_000
        && y >= -20_000_000
        && y < 20_000_000
}

/// `StructureTemplate.calculateConnectedPosition(parent.settings, offset,
/// child.settings, ZERO)` : les pièces de la cité n'ont ni miroir ni pivot de
/// rotation (`ZERO`), donc la position relative est simplement l'offset
/// tourné par la rotation de la pièce parente.
pub fn relative_offset(offset: (i32, i32, i32), parent_rotation: Rotation) -> (i32, i32, i32) {
    transform_pos(offset, Mirror::None, parent_rotation, (0, 0, 0))
}

/// `EndCityPieces.addPiece` : nouvelle pièce dont la position est
/// `parent.templatePosition + relative_offset(offset, parent.rotation)`.
fn add_piece(
    ctx: &GenContext<'_>,
    parent: &EndCityPiece,
    offset: (i32, i32, i32),
    name: &str,
    rotation: Rotation,
    overwrite: bool,
) -> Result<EndCityPiece, String> {
    let rel = relative_offset(offset, parent.rotation);
    let p = parent.template_position();
    let pos = (p.0 + rel.0, p.1 + rel.1, p.2 + rel.2);
    EndCityPiece::new(ctx, name, pos, rotation, overwrite)
}

/// `EndCityPieces.recursiveChildren` : génère un lot dans une liste
/// temporaire, pose le `GD` tiré (`nextInt()`), vérifie les collisions avec
/// les pièces déjà retenues puis ajoute le lot si aucun conflit.
fn recursive_children(
    ctx: &mut GenContext<'_>,
    generator: SectionGenerator,
    depth: i32,
    parent: &EndCityPiece,
    offset: Option<(i32, i32, i32)>,
    pieces: &mut Vec<Piece>,
    ship_created: &mut bool,
) -> Result<bool, String> {
    if depth > MAX_GEN_DEPTH {
        return Ok(false);
    }
    let mut temp: Vec<Piece> = Vec::new();
    if generate_section(
        ctx,
        generator,
        depth,
        parent,
        offset,
        &mut temp,
        ship_created,
    )? {
        let mut collides = false;
        let gen_depth = ctx.random.next_int();
        for piece in &mut temp {
            match piece {
                Piece::EndCity(ec) => ec.inner.base.gen_depth = gen_depth,
                _ => {}
            }
        }
        for piece in &temp {
            let bb = piece.base().bounding_box;
            if let Some(existing) = pieces
                .iter()
                .find(|p| p.base().bounding_box.intersects(&bb))
            {
                if existing.base().gen_depth != parent.base().gen_depth {
                    collides = true;
                    break;
                }
            }
        }
        if !collides {
            pieces.extend(temp);
            return Ok(true);
        }
    }
    Ok(false)
}

/// `SectionGenerator.generate` des quatre générateurs Vanilla.
#[allow(clippy::too_many_arguments)]
fn generate_section(
    ctx: &mut GenContext<'_>,
    generator: SectionGenerator,
    depth: i32,
    parent: &EndCityPiece,
    offset: Option<(i32, i32, i32)>,
    out: &mut Vec<Piece>,
    ship_created: &mut bool,
) -> Result<bool, String> {
    match generator {
        SectionGenerator::HouseTower => {
            if depth > MAX_GEN_DEPTH {
                return Ok(false);
            }
            let rotation = parent.rotation;
            let offset = offset.unwrap_or((0, 0, 0));
            let mut piece = add_piece(ctx, parent, offset, "base_floor", rotation, true)?;
            out.push(Piece::EndCity(piece.clone()));
            let i = ctx.random.next_int_bounded(3);
            if i == 0 {
                piece = add_piece(ctx, &piece, (-1, 4, -1), "base_roof", rotation, true)?;
                out.push(Piece::EndCity(piece));
            } else if i == 1 {
                piece = add_piece(
                    ctx,
                    &piece,
                    (-1, 0, -1),
                    "second_floor_2",
                    rotation,
                    false,
                )?;
                out.push(Piece::EndCity(piece.clone()));
                piece = add_piece(ctx, &piece, (-1, 8, -1), "second_roof", rotation, false)?;
                out.push(Piece::EndCity(piece.clone()));
                recursive_children(
                    ctx,
                    SectionGenerator::Tower,
                    depth + 1,
                    &piece,
                    None,
                    out,
                    ship_created,
                )?;
            } else if i == 2 {
                piece = add_piece(
                    ctx,
                    &piece,
                    (-1, 0, -1),
                    "second_floor_2",
                    rotation,
                    false,
                )?;
                out.push(Piece::EndCity(piece.clone()));
                piece = add_piece(ctx, &piece, (-1, 4, -1), "third_floor_2", rotation, false)?;
                out.push(Piece::EndCity(piece.clone()));
                piece = add_piece(ctx, &piece, (-1, 8, -1), "third_roof", rotation, true)?;
                out.push(Piece::EndCity(piece.clone()));
                recursive_children(
                    ctx,
                    SectionGenerator::Tower,
                    depth + 1,
                    &piece,
                    None,
                    out,
                    ship_created,
                )?;
            }
            Ok(true)
        }
        SectionGenerator::Tower => {
            let rotation = parent.rotation;
            let x = 3 + ctx.random.next_int_bounded(2);
            let z = 3 + ctx.random.next_int_bounded(2);
            let mut piece =
                add_piece(ctx, parent, (x, -3, z), "tower_base", rotation, true)?;
            out.push(Piece::EndCity(piece.clone()));
            piece = add_piece(ctx, &piece, (0, 7, 0), "tower_piece", rotation, true)?;
            out.push(Piece::EndCity(piece.clone()));
            let mut bridge_anchor = if ctx.random.next_int_bounded(3) == 0 {
                Some(piece.clone())
            } else {
                None
            };
            let i = 1 + ctx.random.next_int_bounded(3);
            for j in 0..i {
                piece = add_piece(ctx, &piece, (0, 4, 0), "tower_piece", rotation, true)?;
                out.push(Piece::EndCity(piece.clone()));
                if j < i - 1 && ctx.random.next_boolean() {
                    bridge_anchor = Some(piece.clone());
                }
            }
            if let Some(anchor) = bridge_anchor {
                for (tuple_rotation, tuple_pos) in TOWER_BRIDGES {
                    if ctx.random.next_boolean() {
                        let bridge = add_piece(
                            ctx,
                            &anchor,
                            tuple_pos,
                            "bridge_end",
                            rotation.rotated(tuple_rotation),
                            true,
                        )?;
                        out.push(Piece::EndCity(bridge.clone()));
                        recursive_children(
                            ctx,
                            SectionGenerator::TowerBridge,
                            depth + 1,
                            &bridge,
                            None,
                            out,
                            ship_created,
                        )?;
                    }
                }
                piece = add_piece(ctx, &piece, (-1, 4, -1), "tower_top", rotation, true)?;
                out.push(Piece::EndCity(piece));
            } else if depth != 7 {
                return recursive_children(
                    ctx,
                    SectionGenerator::FatTower,
                    depth + 1,
                    &piece,
                    None,
                    out,
                    ship_created,
                );
            } else {
                piece = add_piece(ctx, &piece, (-1, 4, -1), "tower_top", rotation, true)?;
                out.push(Piece::EndCity(piece));
            }
            Ok(true)
        }
        SectionGenerator::TowerBridge => {
            let rotation = parent.rotation;
            let i = ctx.random.next_int_bounded(4) + 1;
            let mut piece =
                add_piece(ctx, parent, (0, 0, -4), "bridge_piece", rotation, true)?;
            piece.inner.base.gen_depth = -1;
            out.push(Piece::EndCity(piece.clone()));
            let mut j = 0;
            for _ in 0..i {
                if ctx.random.next_boolean() {
                    piece = add_piece(
                        ctx,
                        &piece,
                        (0, j, -4),
                        "bridge_piece",
                        rotation,
                        true,
                    )?;
                    j = 0;
                } else {
                    if ctx.random.next_boolean() {
                        piece = add_piece(
                            ctx,
                            &piece,
                            (0, j, -4),
                            "bridge_steep_stairs",
                            rotation,
                            true,
                        )?;
                    } else {
                        piece = add_piece(
                            ctx,
                            &piece,
                            (0, j, -8),
                            "bridge_gentle_stairs",
                            rotation,
                            true,
                        )?;
                    }
                    j = 4;
                }
                out.push(Piece::EndCity(piece.clone()));
            }
            if !*ship_created && ctx.random.next_int_bounded(10 - depth) == 0 {
                let sx = -8 + ctx.random.next_int_bounded(8);
                let sz = -70 + ctx.random.next_int_bounded(10);
                let ship = add_piece(ctx, &piece, (sx, j, sz), "ship", rotation, true)?;
                out.push(Piece::EndCity(ship));
                *ship_created = true;
            } else if !recursive_children(
                ctx,
                SectionGenerator::HouseTower,
                depth + 1,
                &piece,
                Some((-3, j + 1, -11)),
                out,
                ship_created,
            )? {
                return Ok(false);
            }
            piece = add_piece(
                ctx,
                &piece,
                (4, j, 0),
                "bridge_end",
                rotation.rotated(Rotation::Clockwise180),
                true,
            )?;
            piece.inner.base.gen_depth = -1;
            out.push(Piece::EndCity(piece));
            Ok(true)
        }
        SectionGenerator::FatTower => {
            let rotation = parent.rotation;
            let mut piece = add_piece(
                ctx,
                parent,
                (-3, 4, -3),
                "fat_tower_base",
                rotation,
                true,
            )?;
            out.push(Piece::EndCity(piece.clone()));
            piece = add_piece(
                ctx,
                &piece,
                (0, 4, 0),
                "fat_tower_middle",
                rotation,
                true,
            )?;
            out.push(Piece::EndCity(piece.clone()));
            let mut i = 0;
            while i < 2 && ctx.random.next_int_bounded(3) != 0 {
                piece = add_piece(
                    ctx,
                    &piece,
                    (0, 8, 0),
                    "fat_tower_middle",
                    rotation,
                    true,
                )?;
                out.push(Piece::EndCity(piece.clone()));
                for (tuple_rotation, tuple_pos) in FAT_TOWER_BRIDGES {
                    if ctx.random.next_boolean() {
                        let bridge = add_piece(
                            ctx,
                            &piece,
                            tuple_pos,
                            "bridge_end",
                            rotation.rotated(tuple_rotation),
                            true,
                        )?;
                        out.push(Piece::EndCity(bridge.clone()));
                        recursive_children(
                            ctx,
                            SectionGenerator::TowerBridge,
                            depth + 1,
                            &bridge,
                            None,
                            out,
                            ship_created,
                        )?;
                    }
                }
                i += 1;
            }
            piece = add_piece(ctx, &piece, (-2, 8, -2), "fat_tower_top", rotation, true)?;
            out.push(Piece::EndCity(piece));
            Ok(true)
        }
    }
}

/// `EndCityPieces.startHouseTower` : point d'entrée de la cité à partir du
/// stub (`stub` = `BlockPos` de départ Vanilla, `rotation` tirée par
/// `EndCityStructure.findGenerationPoint`).
pub fn start_house_tower(
    ctx: &mut GenContext<'_>,
    stub: (i32, i32, i32),
    rotation: Rotation,
) -> Result<Vec<Piece>, String> {
    let mut ship_created = false;
    let mut pieces: Vec<Piece> = Vec::new();
    let base = EndCityPiece::new(ctx, "base_floor", stub, rotation, true)?;
    pieces.push(Piece::EndCity(base.clone()));
    let piece = add_piece(ctx, &base, (-1, 0, -1), "second_floor_1", rotation, false)?;
    pieces.push(Piece::EndCity(piece.clone()));
    let piece = add_piece(ctx, &piece, (-1, 4, -1), "third_floor_1", rotation, false)?;
    pieces.push(Piece::EndCity(piece.clone()));
    let piece = add_piece(ctx, &piece, (-1, 8, -1), "third_roof", rotation, true)?;
    pieces.push(Piece::EndCity(piece.clone()));
    recursive_children(
        ctx,
        SectionGenerator::Tower,
        1,
        &piece,
        None,
        &mut pieces,
        &mut ship_created,
    )?;
    Ok(pieces)
}

/// `EndCityPieces.addPiece` récursif avec sortie directe (utile aux tests).
///
/// `EndCityStructure.findGenerationPoint` est implémenté dans
/// [`super::find_valid_generation_point`] via [`super::end_city_generation_point`].
#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::dimension::Dimension;
    use crate::world::gen::rng::Rng;

    fn data() {
        assert!(crate::minecraft_data::init(), "données requises");
    }

    fn end_gen(seed: i64) -> Rc<crate::world::gen::chunk_gen::OverworldGenerator> {
        crate::world::gen::world_gen_rc_dim(seed, Dimension::End).expect("générateur End")
    }

    #[test]
    fn rotation_rotated_est_l_addition_modulo_4() {
        use Rotation::*;
        for (a, b, expected) in [
            (None, None, None),
            (None, Clockwise90, Clockwise90),
            (Clockwise90, Clockwise90, Clockwise180),
            (Clockwise90, CounterClockwise90, None),
            (Clockwise180, Clockwise90, CounterClockwise90),
            (CounterClockwise90, Clockwise90, None),
            (CounterClockwise90, CounterClockwise90, Clockwise180),
        ] {
            assert_eq!(a.rotated(b), expected, "{a:?}.rotated({b:?})");
        }
    }

    #[test]
    fn offset_relatif_tourne_autour_de_zero() {
        assert_eq!(relative_offset((1, 2, 3), Rotation::None), (1, 2, 3));
        assert_eq!(
            relative_offset((1, 2, 3), Rotation::Clockwise90),
            (-3, 2, 1)
        );
        assert_eq!(
            relative_offset((1, 2, 3), Rotation::Clockwise180),
            (-1, 2, -3)
        );
        assert_eq!(
            relative_offset((1, 2, 3), Rotation::CounterClockwise90),
            (3, 2, -1)
        );
    }

    #[test]
    fn start_house_tower_genere_des_pieces_template_deterministes() {
        data();
        let gen = end_gen(42);
        let mut ctx = GenContext {
            gen: &gen,
            chunk: (0, 0),
            random: Rng::legacy_seed(0x1234_5678),
            seed: 42,
        };
        let a = start_house_tower(&mut ctx, (8, 80, 8), Rotation::None).expect("cité");
        let mut ctx_b = GenContext {
            gen: &gen,
            chunk: (0, 0),
            random: Rng::legacy_seed(0x1234_5678),
            seed: 42,
        };
        let b = start_house_tower(&mut ctx_b, (8, 80, 8), Rotation::None).expect("cité");
        assert!(!a.is_empty(), "au moins une pièce");
        assert_eq!(a.len(), b.len(), "déterminisme du nombre de pièces");
        let names: Vec<&str> = a
            .iter()
            .map(|p| match p {
                Piece::EndCity(ec) => ec.template_name(),
                _ => panic!("pièce non EndCity"),
            })
            .collect();
        assert!(names.contains(&"base_floor"));
        assert!(names.contains(&"second_floor_1"));
        assert!(names.contains(&"third_floor_1"));
        assert!(names.contains(&"third_roof"));
        for piece in &a {
            let base = piece.base();
            assert!(base.bounding_box.x_span() > 0);
            assert_eq!(piece.java_id(), "minecraft:ecp");
            match piece.java_nbt() {
                mc_anvil::nbt::Tag::Compound(entries) => {
                    let template = entries
                        .iter()
                        .find(|(k, _)| k == "Template")
                        .and_then(|(_, v)| v.as_str());
                    assert!(template.is_some(), "Template écrit");
                    let rot = entries
                        .iter()
                        .find(|(k, _)| k == "Rot")
                        .and_then(|(_, v)| v.as_str());
                    assert!(matches!(
                        rot,
                        Some("none" | "clockwise_90" | "180" | "counterclockwise_90")
                    ));
                }
                _ => panic!("NBT compound attendu"),
            }
        }
        // Le `Template` NBT est le nom court Vanilla (sans `end_city/`).
        let first = match &a[0] {
            Piece::EndCity(ec) => ec,
            _ => unreachable!(),
        };
        assert_eq!(first.template_name(), "base_floor");
        assert_eq!(first.template_position(), (8, 80, 8));
        assert!(first.overwrite());
    }

    #[test]
    fn ship_et_bridges_generes_sur_plusieurs_graines() {
        data();
        let gen = end_gen(1);
        let mut ships = 0usize;
        let mut bridges = 0usize;
        let mut fat_towers = 0usize;
        for seed in 0..512i64 {
            let mut ctx = GenContext {
                gen: &gen,
                chunk: (0, 0),
                random: Rng::legacy_seed(seed),
                seed,
            };
            let pieces =
                start_house_tower(&mut ctx, (8, 80, 8), Rotation::None).expect("cité");
            let mut city_ships = 0usize;
            for piece in &pieces {
                let Piece::EndCity(ec) = piece else {
                    panic!("pièce non EndCity");
                };
                match ec.template_name() {
                    "ship" => city_ships += 1,
                    "bridge_end" | "bridge_piece" | "bridge_steep_stairs"
                    | "bridge_gentle_stairs" => bridges += 1,
                    "fat_tower_base" | "fat_tower_middle" | "fat_tower_top" => {
                        fat_towers += 1
                    }
                    _ => {}
                }
                let name = ec.template_name();
                assert!(
                    [
                        "base_floor", "base_roof", "second_floor_1", "second_floor_2",
                        "second_roof", "third_floor_1", "third_floor_2", "third_roof",
                        "tower_base", "tower_piece", "tower_top", "bridge_end",
                        "bridge_piece", "bridge_steep_stairs", "bridge_gentle_stairs",
                        "ship", "fat_tower_base", "fat_tower_middle", "fat_tower_top",
                    ]
                    .contains(&name),
                    "template inattendu : {name}"
                );
            }
            assert!(city_ships <= 1, "au plus un vaisseau par cité");
            ships += city_ships;
        }
        assert!(ships > 0, "au moins un vaisseau sur 512 cités");
        assert!(bridges > 0, "des ponts générés");
        assert!(fat_towers > 0, "des grosses tours générées");
    }

    #[test]
    fn coffre_du_marqueur_pose_la_table_de_butin_sous_le_marqueur() {
        data();
        use std::collections::HashMap;
        struct TestWorld {
            states: HashMap<(i32, i32, i32), u16>,
            loot: Vec<((i32, i32, i32), String)>,
        }
        impl StructureWorld for TestWorld {
            fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
                *self.states.get(&(x, y, z)).unwrap_or(&0)
            }
            fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
                self.states.insert((x, y, z), state);
            }
            fn get_height(&self, _kind: crate::world::gen::chunk_gen::HeightmapKind, _x: i32, _z: i32) -> i32 {
                100
            }
            fn min_y(&self) -> i32 {
                -64
            }
            fn max_y(&self) -> i32 {
                320
            }
            fn seed(&self) -> i64 {
                0
            }
            fn set_chest_loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
                self.loot.push(((x, y, z), table.to_string()));
            }
        }
        let gen = end_gen(1);
        let ctx = GenContext {
            gen: &gen,
            chunk: (0, 0),
            random: Rng::legacy_seed(1),
            seed: 1,
        };
        let mut piece =
            EndCityPiece::new(&ctx, "ship", (0, 64, 0), Rotation::None, true).expect("ship");
        let mut writable = piece.base().bounding_box;
        let mut world = TestWorld {
            states: HashMap::new(),
            loot: Vec::new(),
        };
        piece.post_process(
            &mut world,
            &mut Rng::legacy_seed(2),
            &mut writable,
            (0, 64, 0),
        );
        assert!(!world.loot.is_empty(), "marqueurs Chest du vaisseau traités");
        assert!(
            world.loot.iter().all(|(_, table)| table == LOOT_TABLE),
            "table de butin end_city_treasure"
        );
        for &((x, y, z), _) in &world.loot {
            let state = world.get_state(x, y, z);
            assert_eq!(
                crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
                "chest",
                "coffre posé sous le marqueur ({x}, {y}, {z})"
            );
        }
    }

    #[test]
    fn marqueurs_sentry_et_elytra_collectes() {
        data();
        let gen = end_gen(1);
        let ctx = GenContext {
            gen: &gen,
            chunk: (0, 0),
            random: Rng::legacy_seed(1),
            seed: 1,
        };
        let base = EndCityPiece::new(&ctx, "base_floor", (0, 64, 0), Rotation::None, true)
            .expect("base_floor");
        assert!(
            !base.spawned_entities().is_empty(),
            "marqueurs Sentry de base_floor"
        );
        assert!(base
            .spawned_entities()
            .iter()
            .all(|(_, kind)| *kind == "shulker"));
        let ship = EndCityPiece::new(&ctx, "ship", (0, 64, 0), Rotation::None, true)
            .expect("ship");
        assert_eq!(ship.spawned_items().len(), 1, "un marqueur Elytra");
        assert_eq!(ship.spawned_items()[0].1, "elytra");
        assert_eq!(
            ship.spawned_items()[0].2,
            "south",
            "rotation None : cadre face au sud"
        );
        assert!(
            ship.spawned_entities().len() >= 1,
            "marqueurs Sentry du vaisseau"
        );
        // Rotation 90° : la position du marqueur tourne autour du coin du
        // template (pivot ZERO).
        let rotated =
            EndCityPiece::new(&ctx, "ship", (0, 64, 0), Rotation::Clockwise90, true)
                .expect("ship tourné");
        assert_eq!(rotated.spawned_items().len(), 1);
        assert_ne!(
            rotated.spawned_items()[0].0,
            ship.spawned_items()[0].0,
            "marqueur tourné"
        );
        assert_eq!(
            rotated.spawned_items()[0].2,
            "west",
            "rotation 90° : Direction.SOUTH tourne vers l'ouest"
        );
    }
}
