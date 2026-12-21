//! `BuriedTreasureStructure` + `BuriedTreasurePiece` (port de
//! `structures/BuriedTreasure*.java`) : coffre enterré sous la plage, avec les
//! blocs de « plug » autour (sable/pierre) — les écritures hors du chunk
//! courant sont ignorées (documenté).

use super::Piece;
use crate::world::block::block_of_state;
use crate::world::chunk::{BLOCK_AIR, BLOCK_LAVA, BLOCK_SAND, BLOCK_WATER};
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::GenContext;

/// `BuriedTreasurePieces.BuriedTreasurePiece`.
pub struct BuriedTreasurePiece {
    base: PieceBase,
}

impl Clone for BuriedTreasurePiece {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
        }
    }
}

impl BuriedTreasurePiece {
    pub fn new(pos: (i32, i32, i32)) -> Self {
        Self {
            base: PieceBase::new(0, BoundingBox::of_block(pos.0, pos.1, pos.2)),
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// `minecraft:btp` (`StructurePieceType.BURIED_TREASURE_PIECE`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:btp"
    }

    /// `BuriedTreasurePiece.addAdditionalSaveData` est vide.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        crate::world::gen::structure::piece::java_piece_base_nbt(self.java_id(), &self.base)
    }

    /// `BuriedTreasurePiece.postProcess` : descend la colonne jusqu'à un sol
    /// dur (sandstone/stone/andesite/granite/diorite), pose les blocs de
    /// comblement puis le coffre.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
    ) {
        let x = self.base.bounding_box.min_x;
        let z = self.base.bounding_box.min_z;
        let mut y = world.get_height(
            crate::world::gen::chunk_gen::HeightmapKind::OceanFloorWg,
            x,
            z,
        );
        let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
        let sandstone = id("sandstone");
        let stone = crate::world::chunk::BLOCK_STONE;
        let andesite = id("andesite");
        let granite = id("granite");
        let diorite = id("diorite");
        while y > world.min_y() {
            let state = world.get_state(x, y, z);
            let below = world.get_state(x, y - 1, z);
            let below_block = block_of_state(below);
            if below_block == sandstone
                || below_block == stone
                || below_block == andesite
                || below_block == granite
                || below_block == diorite
            {
                let fill = if block_of_state(state) != BLOCK_AIR && !is_liquid(state) {
                    state
                } else {
                    crate::world::block::default_state(BLOCK_SAND)
                };
                for (dx, dy, dz) in [
                    (0, -1, 0),
                    (0, 1, 0),
                    (0, 0, -1),
                    (0, 0, 1),
                    (-1, 0, 0),
                    (1, 0, 0),
                ] {
                    let (px, py, pz) = (x + dx, y + dy, z + dz);
                    let neighbor = world.get_state(px, py, pz);
                    if block_of_state(neighbor) == BLOCK_AIR || is_liquid(neighbor) {
                        let below2 = world.get_state(px, py - 1, pz);
                        let below2_block = block_of_state(below2);
                        if (below2_block == BLOCK_AIR || is_liquid(below2)) && dy != 1 {
                            world.set_state(px, py, pz, below);
                        } else {
                            world.set_state(px, py, pz, fill);
                        }
                    }
                }
                self.base.bounding_box = BoundingBox::of_block(x, y, z);
                // `createChest` borné par la zone inscriptible ; table
                // `chests/buried_treasure` (`setLootTable` de Vanilla, le
                // `nextLong` de graine n'est pas consommé — cf. commentaire
                // du port).
                let chest = crate::minecraft_data::id_by_name("chest").unwrap_or(0);
                if writable.is_inside(x, y, z) && block_of_state(world.get_state(x, y, z)) != chest
                {
                    let chest_state = reorient_chest(world, x, y, z);
                    world.set_state(x, y, z, chest_state);
                    world.set_chest_loot(x, y, z, "chests/buried_treasure");
                    let _ = rng;
                }
                return;
            }
            y -= 1;
        }
    }
}

fn is_liquid(state: u16) -> bool {
    let block = block_of_state(state);
    block == BLOCK_WATER || block == BLOCK_LAVA
}

/// `StructurePiece.reorient` (coffre) : tourne le coffre vers la seule face
/// solide, sinon la face libre.
fn reorient_chest(world: &dyn StructureWorld, x: i32, y: i32, z: i32) -> u16 {
    let chest = crate::minecraft_data::id_by_name("chest").unwrap_or(0);
    let default = crate::world::block::default_state(chest);
    let dirs = ["north", "east", "south", "west"];
    let steps = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let mut solid: Option<usize> = None;
    for (i, (dx, dz)) in steps.iter().enumerate() {
        let neighbor = block_of_state(world.get_state(x + dx, y, z + dz));
        if neighbor == chest {
            return default;
        }
        if is_solid_render(neighbor) {
            if solid.is_some() {
                solid = None;
                break;
            }
            solid = Some(i);
        }
    }
    if let Some(i) = solid {
        // `direction.getOpposite()` : le coffre regarde à l'opposé du mur.
        let facing = match i {
            0 => "south",
            1 => "west",
            2 => "north",
            _ => "east",
        };
        return crate::world::block::state_with(chest, &[("facing", facing)]).unwrap_or(default);
    }
    // Face libre : conserve `facing` puis pivote s'il est bloqué.
    let mut facing = crate::world::block::property(default, "facing")
        .unwrap_or("north")
        .to_string();
    let delta = |f: &str| match f {
        "north" => (0, -1),
        "south" => (0, 1),
        "west" => (-1, 0),
        _ => (1, 0),
    };
    for _ in 0..4 {
        let (dx, dz) = delta(&facing);
        if !is_solid_render(block_of_state(world.get_state(x + dx, y, z + dz))) {
            break;
        }
        facing = match facing.as_str() {
            "north" => "east",
            "east" => "south",
            "south" => "west",
            _ => "north",
        }
        .to_string();
    }
    let _ = dirs;
    crate::world::block::state_with(chest, &[("facing", facing.as_str())]).unwrap_or(default)
}

fn is_solid_render(block: u16) -> bool {
    crate::world::gen::blocks::is_full_cube_block(block)
}

/// `BuriedTreasureStructure.findGenerationPoint`.
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let stub =
        ctx.on_top_of_chunk_center(crate::world::gen::chunk_gen::HeightmapKind::OceanFloorWg);
    let pos = (ctx.min_block_x() + 9, 90, ctx.min_block_z() + 9);
    Some((
        stub,
        vec![Piece::BuriedTreasure(BuriedTreasurePiece::new(pos))],
    ))
}
