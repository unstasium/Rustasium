//! `SwampHutStructure` + `SwampHutPiece` (port de `structures/SwampHut*.java`,
//! 1.20.1) : hutte de sorcière 7×7×9 en planches d'épicéa, poteaux en bûches de
//! chêne, toit en escaliers d'épicéa, table de craft, chaudron, champignon en
//! pot, clôtures et placeholders de spawn (sorcière + chat).
//!
//! Vanilla 1.20.1 ne place **pas** de coffre dans la hutte des marais (le
//! `SwampHutPiece` n'appelle jamais `createChest`) : le « coffre » parfois cité
//! dans les descriptions ne fait pas partie de la structure. C'est documenté
//! ici plutôt que d'ajouter un bloc non-Vanilla.

use super::Piece;
use crate::world::block::{default_state, state_with};
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::GenContext;

pub const WIDTH: i32 = 7;
pub const HEIGHT: i32 = 7;
pub const DEPTH: i32 = 9;

/// `SwampHutPiece` (`ScatteredFeaturePiece`) + placeholders de spawn.
pub struct SwampHutPiece {
    base: PieceBase,
    width: i32,
    height: i32,
    depth: i32,
    height_position: i32,
    spawned_witch: bool,
    spawned_cat: bool,
    /// Entités repères effectivement placées (`witch`, `cat`), exposées par
    /// [`Piece::spawned_entities`] : le worldgen n'a pas de pipeline d'entités.
    entities: Vec<((i32, i32, i32), &'static str)>,
}

impl Clone for SwampHutPiece {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            width: self.width,
            height: self.height,
            depth: self.depth,
            height_position: self.height_position,
            spawned_witch: self.spawned_witch,
            spawned_cat: self.spawned_cat,
            entities: self.entities.clone(),
        }
    }
}

impl SwampHutPiece {
    /// `SwampHutPiece(RandomSource, int, int)`.
    pub fn new(rng: &mut Rng, x: i32, z: i32) -> Self {
        let dir = random_horizontal_direction(rng);
        let base = PieceBase::new(
            0,
            PieceBase::make_bounding_box(x, 64, z, dir, WIDTH, HEIGHT, DEPTH),
        );
        let mut piece = Self {
            base,
            width: WIDTH,
            height: HEIGHT,
            depth: DEPTH,
            height_position: -1,
            spawned_witch: false,
            spawned_cat: false,
            entities: Vec::new(),
        };
        piece.base.set_orientation(Some(dir));
        piece
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// `minecraft:tesh` (`StructurePieceType.SWAMPLAND_HUT`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:tesh"
    }

    /// `SwampHutPiece.addAdditionalSaveData` + `ScatteredFeaturePiece`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let fields: Vec<(&'static str, Tag)> = vec![
            ("Width", Tag::Int(self.width)),
            ("Height", Tag::Int(self.height)),
            ("Depth", Tag::Int(self.depth)),
            ("HPos", Tag::Int(self.height_position)),
            ("Witch", nbt_bool(self.spawned_witch)),
            ("Cat", nbt_bool(self.spawned_cat)),
        ];
        java_piece_nbt(self.java_id(), &self.base, fields)
    }

    /// Placeholders de spawn (`Witch`/`Cat`), remplis au placement.
    pub fn spawned_entities(&self) -> &[((i32, i32, i32), &'static str)] {
        &self.entities
    }

    /// `ScatteredFeaturePiece.updateAverageGroundHeight`.
    fn update_average_ground_height(
        &mut self,
        world: &dyn StructureWorld,
        writable: &BoundingBox,
        offset: i32,
    ) -> bool {
        if self.height_position >= 0 {
            return true;
        }
        let mut total: i64 = 0;
        let mut count: i64 = 0;
        for z in self.base.bounding_box.min_z..=self.base.bounding_box.max_z {
            for x in self.base.bounding_box.min_x..=self.base.bounding_box.max_x {
                if !writable.is_inside(x, 64, z) {
                    continue;
                }
                total += world.get_height(HeightmapKind::MotionBlockingNoLeaves, x, z) as i64;
                count += 1;
            }
        }
        if count == 0 {
            return false;
        }
        self.height_position = (total / count) as i32;
        let dy = self.height_position - self.base.bounding_box.min_y + offset;
        self.base.bounding_box = self.base.bounding_box.moved(0, dy, 0);
        true
    }

    /// `SwampHutPiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        _rng: &mut Rng,
        writable: &mut BoundingBox,
        _chunk_center: (i32, i32, i32),
    ) {
        if !self.update_average_ground_height(world, writable, 0) {
            return;
        }
        let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
        let planks = default_state(id("spruce_planks"));
        let log = default_state(id("oak_log"));
        let fence = default_state(id("oak_fence"));
        let air = 0u16;
        let stairs = id("spruce_stairs");
        let stairs_north = state_with(stairs, &[("facing", "north")]).unwrap_or(0);
        let stairs_east = state_with(stairs, &[("facing", "east")]).unwrap_or(0);
        let stairs_west = state_with(stairs, &[("facing", "west")]).unwrap_or(0);
        let stairs_south = state_with(stairs, &[("facing", "south")]).unwrap_or(0);

        self.base
            .generate_box(world, writable, 1, 1, 1, 5, 1, 7, planks, planks, false);
        self.base
            .generate_box(world, writable, 1, 4, 2, 5, 4, 7, planks, planks, false);
        self.base
            .generate_box(world, writable, 2, 1, 0, 4, 1, 0, planks, planks, false);
        self.base
            .generate_box(world, writable, 2, 2, 2, 3, 3, 2, planks, planks, false);
        self.base
            .generate_box(world, writable, 1, 2, 3, 1, 3, 6, planks, planks, false);
        self.base
            .generate_box(world, writable, 5, 2, 3, 5, 3, 6, planks, planks, false);
        self.base
            .generate_box(world, writable, 2, 2, 7, 4, 3, 7, planks, planks, false);

        // Poteaux d'angle (`OAK_LOG`).
        for (x, z) in [(1, 2), (5, 2), (1, 7), (5, 7)] {
            self.base
                .generate_box(world, writable, x, 0, z, x, 3, z, log, log, false);
        }

        self.base.place_block(world, writable, fence, 2, 3, 2);
        self.base.place_block(world, writable, fence, 3, 3, 7);
        self.base.place_block(world, writable, air, 1, 3, 4);
        self.base.place_block(world, writable, air, 5, 3, 4);
        self.base.place_block(world, writable, air, 5, 3, 5);
        self.base.place_block(
            world,
            writable,
            default_state(id("potted_red_mushroom")),
            1,
            3,
            5,
        );
        self.base.place_block(
            world,
            writable,
            default_state(id("crafting_table")),
            3,
            2,
            6,
        );
        self.base
            .place_block(world, writable, default_state(id("cauldron")), 4, 2, 6);
        self.base.place_block(world, writable, fence, 1, 2, 1);
        self.base.place_block(world, writable, fence, 5, 2, 1);

        // Toit en escaliers d'épicéa (bordure).
        self.base.generate_box(
            world,
            writable,
            0,
            4,
            1,
            6,
            4,
            1,
            stairs_north,
            stairs_north,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            0,
            4,
            2,
            0,
            4,
            7,
            stairs_east,
            stairs_east,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            6,
            4,
            2,
            6,
            4,
            7,
            stairs_west,
            stairs_west,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            0,
            4,
            8,
            6,
            4,
            8,
            stairs_south,
            stairs_south,
            false,
        );
        let outer_right = |base: u16| {
            crate::world::block::state_with_over(base, &[("shape", "outer_right")]).unwrap_or(base)
        };
        let outer_left = |base: u16| {
            crate::world::block::state_with_over(base, &[("shape", "outer_left")]).unwrap_or(base)
        };
        self.base
            .place_block(world, writable, outer_right(stairs_north), 0, 4, 1);
        self.base
            .place_block(world, writable, outer_left(stairs_north), 6, 4, 1);
        self.base
            .place_block(world, writable, outer_left(stairs_south), 0, 4, 8);
        self.base
            .place_block(world, writable, outer_right(stairs_south), 6, 4, 8);

        // Fondations de bûches (`fillColumnDown`).
        for i in [2, 7] {
            for j in [1, 5] {
                self.base.fill_column_down(world, writable, log, j, -1, i);
            }
        }

        // Placeholders d'entités : sorcière puis chat en (2, 2, 5).
        let pos = self.base.world_pos(2, 2, 5);
        if writable.is_inside(pos.0, pos.1, pos.2) {
            if !self.spawned_witch {
                self.spawned_witch = true;
                self.entities.push((pos, "witch"));
            }
            if !self.spawned_cat {
                self.spawned_cat = true;
                self.entities.push((pos, "cat"));
            }
        }
    }
}

/// `Direction.Plane.HORIZONTAL.getRandomDirection(rng)` (N, E, S, W).
fn random_horizontal_direction(rng: &mut Rng) -> crate::world::gen::block_predicate::Dir {
    use crate::world::gen::block_predicate::Dir;
    match rng.next_int_bounded(4) {
        0 => Dir::North,
        1 => Dir::East,
        2 => Dir::South,
        _ => Dir::West,
    }
}

/// `SwampHutStructure.findGenerationPoint` (`onTopOfChunkCenter`).
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let stub = ctx.on_top_of_chunk_center(HeightmapKind::WorldSurfaceWg);
    let (min_x, min_z) = (ctx.min_block_x(), ctx.min_block_z());
    let piece = SwampHutPiece::new(&mut ctx.random, min_x, min_z);
    Some((stub, vec![Piece::SwampHut(piece)]))
}
