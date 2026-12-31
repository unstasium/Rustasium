//! `DesertPyramidStructure` + `DesertPyramidPiece` (port de
//! `structures/DesertPyramid*.java`) : pyramide de sable 21×15×21 avec
//! chambre funéraire, cave, coffres et TNT.

use super::Piece;
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::rng::{random_between_inclusive, Rng};
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::GenContext;

pub const WIDTH: i32 = 21;
pub const DEPTH: i32 = 21;

/// `DesertPyramidPiece` (`ScatteredFeaturePiece`).
pub struct DesertPyramidPiece {
    base: PieceBase,
    width: i32,
    height: i32,
    depth: i32,
    height_position: i32,
    has_placed_chest: [bool; 4],
}

impl Clone for DesertPyramidPiece {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            width: self.width,
            height: self.height,
            depth: self.depth,
            height_position: self.height_position,
            has_placed_chest: self.has_placed_chest,
        }
    }
}

/// Identifiants/états de blocs utilisés par la pyramide (`default_state` pour
/// les blocs simples, IDs de blocs pour `state_with`/`create_chest`).
struct Blocks {
    sandstone: u16,
    sandstone_stairs: u16,
    cut_sandstone: u16,
    chiseled_sandstone: u16,
    sandstone_slab: u16,
    orange_terracotta: u16,
    blue_terracotta: u16,
    stone_pressure_plate: u16,
    tnt: u16,
    sand: u16,
    /// ID de bloc du coffre (pas un état).
    chest: u16,
}

fn blocks() -> Blocks {
    let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
    let st = |n: &str| crate::world::block::default_state(id(n));
    Blocks {
        sandstone: st("sandstone"),
        sandstone_stairs: id("sandstone_stairs"),
        cut_sandstone: st("cut_sandstone"),
        chiseled_sandstone: st("chiseled_sandstone"),
        sandstone_slab: st("sandstone_slab"),
        orange_terracotta: st("orange_terracotta"),
        blue_terracotta: st("blue_terracotta"),
        stone_pressure_plate: st("stone_pressure_plate"),
        tnt: st("tnt"),
        sand: st("sand"),
        chest: id("chest"),
    }
}

impl DesertPyramidPiece {
    /// `DesertPyramidPiece(RandomSource, int, int)`.
    pub fn new(rng: &mut Rng, x: i32, z: i32) -> Self {
        let dir = random_horizontal_direction(rng);
        let base = PieceBase::new(
            0,
            PieceBase::make_bounding_box(x, 64, z, dir, WIDTH, 15, DEPTH),
        );
        let mut piece = Self {
            base,
            width: WIDTH,
            height: 15,
            depth: DEPTH,
            height_position: -1,
            has_placed_chest: [false; 4],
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

    /// `minecraft:tedp` (`StructurePieceType.DESERT_PYRAMID_PIECE`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:tedp"
    }

    /// `DesertPyramidPiece.addAdditionalSaveData` + `ScatteredFeaturePiece`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let mut fields: Vec<(&'static str, Tag)> = vec![
            ("Width", Tag::Int(self.width)),
            ("Height", Tag::Int(self.height)),
            ("Depth", Tag::Int(self.depth)),
            ("HPos", Tag::Int(self.height_position)),
        ];
        for (i, placed) in self.has_placed_chest.iter().enumerate() {
            // `hasPlacedChest0` … `hasPlacedChest3`.
            match i {
                0 => fields.push(("hasPlacedChest0", nbt_bool(*placed))),
                1 => fields.push(("hasPlacedChest1", nbt_bool(*placed))),
                2 => fields.push(("hasPlacedChest2", nbt_bool(*placed))),
                _ => fields.push(("hasPlacedChest3", nbt_bool(*placed))),
            }
        }
        java_piece_nbt(self.java_id(), &self.base, fields)
    }

    /// `ScatteredFeaturePiece.updateHeightPositionToLowestGroundHeight`.
    fn update_height_position_to_lowest_ground_height(
        &mut self,
        world: &dyn StructureWorld,
        offset: i32,
    ) -> bool {
        if self.height_position >= 0 {
            return true;
        }
        let mut lowest = world.max_y();
        let mut found = false;
        for z in self.base.bounding_box.min_z..=self.base.bounding_box.max_z {
            for x in self.base.bounding_box.min_x..=self.base.bounding_box.max_x {
                lowest = lowest.min(world.get_height(
                    crate::world::gen::chunk_gen::HeightmapKind::MotionBlockingNoLeaves,
                    x,
                    z,
                ));
                found = true;
            }
        }
        if !found {
            return false;
        }
        self.height_position = lowest;
        let dy = self.height_position - self.base.bounding_box.min_y + offset;
        self.base.bounding_box = self.base.bounding_box.moved(0, dy, 0);
        true
    }

    /// `StructurePiece.createChest` : pose le coffre et lui associe la table
    /// `chests/desert_pyramid` (`ChestBlockEntity.setLootTable`).
    fn create_chest(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        lx: i32,
        ly: i32,
        lz: i32,
        chest: u16,
    ) -> bool {
        let pos = self.base.world_pos(lx, ly, lz);
        if !writable.is_inside(pos.0, pos.1, pos.2)
            || block_of_state(world.get_state(pos.0, pos.1, pos.2)) == chest
        {
            return false;
        }
        let state = reorient_chest(world, pos, chest);
        world.set_state(pos.0, pos.1, pos.2, state);
        // `ChestBlockEntity.setLootTable(level, random, pos, BuiltInLootTables.
        // DESERT_PYRAMID)` : table tirée à la première ouverture ; le tirage
        // de graine Vanilla (`random.nextLong()`) reste consommé pour la
        // séquence d'aléa de génération.
        let seed = rng.next_long();
        world.set_chest_loot_with_seed(pos.0, pos.1, pos.2, "chests/desert_pyramid", seed);
        true
    }

    /// `DesertPyramidPiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        _chunk_center: (i32, i32, i32),
        seed: i64,
    ) {
        let offset = -rng.next_int_bounded(3);
        if !self.update_height_position_to_lowest_ground_height(world, offset) {
            return;
        }
        let b = blocks();
        let air = 0u16;

        self.base.generate_box(
            world,
            writable,
            0,
            -4,
            0,
            self.width - 1,
            0,
            self.depth - 1,
            b.sandstone,
            b.sandstone,
            false,
        );
        for i in 1..=9 {
            self.base.generate_box(
                world,
                writable,
                i,
                i,
                i,
                self.width - 1 - i,
                i,
                self.depth - 1 - i,
                b.sandstone,
                b.sandstone,
                false,
            );
            self.base.generate_box(
                world,
                writable,
                i + 1,
                i,
                i + 1,
                self.width - 2 - i,
                i,
                self.depth - 2 - i,
                air,
                air,
                false,
            );
        }
        for k1 in 0..self.width {
            for j in 0..self.depth {
                self.base
                    .fill_column_down(world, writable, b.sandstone, k1, -5, j);
            }
        }

        let stairs_north = state_with(b.sandstone_stairs, &[("facing", "north")]).unwrap_or(0);
        let stairs_south = state_with(b.sandstone_stairs, &[("facing", "south")]).unwrap_or(0);
        let stairs_east = state_with(b.sandstone_stairs, &[("facing", "east")]).unwrap_or(0);
        let stairs_west = state_with(b.sandstone_stairs, &[("facing", "west")]).unwrap_or(0);

        self.base
            .generate_box(world, writable, 0, 0, 0, 4, 9, 4, b.sandstone, air, false);
        self.base.generate_box(
            world,
            writable,
            1,
            10,
            1,
            3,
            10,
            3,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base
            .place_block(world, writable, stairs_north, 2, 10, 0);
        self.base
            .place_block(world, writable, stairs_south, 2, 10, 4);
        self.base
            .place_block(world, writable, stairs_east, 0, 10, 2);
        self.base
            .place_block(world, writable, stairs_west, 4, 10, 2);
        self.base.generate_box(
            world,
            writable,
            self.width - 5,
            0,
            0,
            self.width - 1,
            9,
            4,
            b.sandstone,
            air,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            self.width - 4,
            10,
            1,
            self.width - 2,
            10,
            3,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base
            .place_block(world, writable, stairs_north, self.width - 3, 10, 0);
        self.base
            .place_block(world, writable, stairs_south, self.width - 3, 10, 4);
        self.base
            .place_block(world, writable, stairs_east, self.width - 5, 10, 2);
        self.base
            .place_block(world, writable, stairs_west, self.width - 1, 10, 2);
        self.base
            .generate_box(world, writable, 8, 0, 0, 12, 4, 4, b.sandstone, air, false);
        self.base
            .generate_box(world, writable, 9, 1, 0, 11, 3, 4, air, air, false);
        for (x, y, z) in [
            (9, 1, 1),
            (9, 2, 1),
            (9, 3, 1),
            (10, 3, 1),
            (11, 3, 1),
            (11, 2, 1),
            (11, 1, 1),
        ] {
            self.base
                .place_block(world, writable, b.cut_sandstone, x, y, z);
        }
        self.base
            .generate_box(world, writable, 4, 1, 1, 8, 3, 3, b.sandstone, air, false);
        self.base
            .generate_box(world, writable, 4, 1, 2, 8, 2, 2, air, air, false);
        self.base
            .generate_box(world, writable, 12, 1, 1, 16, 3, 3, b.sandstone, air, false);
        self.base
            .generate_box(world, writable, 12, 1, 2, 16, 2, 2, air, air, false);
        self.base.generate_box(
            world,
            writable,
            5,
            4,
            5,
            self.width - 6,
            4,
            self.depth - 6,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base
            .generate_box(world, writable, 9, 4, 9, 11, 4, 11, air, air, false);
        self.base.generate_box(
            world,
            writable,
            8,
            1,
            8,
            8,
            3,
            8,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            12,
            1,
            8,
            12,
            3,
            8,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            8,
            1,
            12,
            8,
            3,
            12,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            12,
            1,
            12,
            12,
            3,
            12,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            1,
            1,
            5,
            4,
            4,
            11,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            self.width - 5,
            1,
            5,
            self.width - 2,
            4,
            11,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            6,
            7,
            9,
            6,
            7,
            11,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            self.width - 7,
            7,
            9,
            self.width - 7,
            7,
            11,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            5,
            5,
            9,
            5,
            7,
            11,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            self.width - 6,
            5,
            9,
            self.width - 6,
            7,
            11,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        for (x, y, z) in [
            (5, 5, 10),
            (5, 6, 10),
            (6, 6, 10),
            (self.width - 6, 5, 10),
            (self.width - 6, 6, 10),
            (self.width - 7, 6, 10),
        ] {
            self.base.place_block(world, writable, air, x, y, z);
        }
        self.base
            .generate_box(world, writable, 2, 4, 4, 2, 6, 4, air, air, false);
        self.base.generate_box(
            world,
            writable,
            self.width - 3,
            4,
            4,
            self.width - 3,
            6,
            4,
            air,
            air,
            false,
        );
        self.base
            .place_block(world, writable, stairs_north, 2, 4, 5);
        self.base
            .place_block(world, writable, stairs_north, 2, 3, 4);
        self.base
            .place_block(world, writable, stairs_north, self.width - 3, 4, 5);
        self.base
            .place_block(world, writable, stairs_north, self.width - 3, 3, 4);
        self.base.generate_box(
            world,
            writable,
            1,
            1,
            3,
            2,
            2,
            3,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            self.width - 3,
            1,
            3,
            self.width - 2,
            2,
            3,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.place_block(world, writable, b.sandstone, 1, 1, 2);
        self.base
            .place_block(world, writable, b.sandstone, self.width - 2, 1, 2);
        self.base
            .place_block(world, writable, b.sandstone_slab, 1, 2, 2);
        self.base
            .place_block(world, writable, b.sandstone_slab, self.width - 2, 2, 2);
        self.base.place_block(world, writable, stairs_west, 2, 1, 2);
        self.base
            .place_block(world, writable, stairs_east, self.width - 3, 1, 2);
        self.base.generate_box(
            world,
            writable,
            4,
            3,
            5,
            4,
            3,
            17,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            self.width - 5,
            3,
            5,
            self.width - 5,
            3,
            17,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base
            .generate_box(world, writable, 3, 1, 5, 4, 2, 16, air, air, false);
        self.base.generate_box(
            world,
            writable,
            self.width - 6,
            1,
            5,
            self.width - 5,
            2,
            16,
            air,
            air,
            false,
        );

        let mut l = 5;
        while l <= 17 {
            self.base
                .place_block(world, writable, b.cut_sandstone, 4, 1, l);
            self.base
                .place_block(world, writable, b.chiseled_sandstone, 4, 2, l);
            self.base
                .place_block(world, writable, b.cut_sandstone, self.width - 5, 1, l);
            self.base
                .place_block(world, writable, b.chiseled_sandstone, self.width - 5, 2, l);
            l += 2;
        }

        for (x, z) in [
            (10, 7),
            (10, 8),
            (9, 9),
            (11, 9),
            (8, 10),
            (12, 10),
            (7, 10),
            (13, 10),
            (9, 11),
            (11, 11),
            (10, 12),
            (10, 13),
        ] {
            self.base
                .place_block(world, writable, b.orange_terracotta, x, 0, z);
        }
        self.base
            .place_block(world, writable, b.blue_terracotta, 10, 0, 10);

        let mut l1 = 0;
        while l1 <= self.width - 1 {
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 2, 1);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 2, 2);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 2, 3);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 3, 1);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 3, 2);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 3, 3);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 4, 1);
            self.base
                .place_block(world, writable, b.chiseled_sandstone, l1, 4, 2);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 4, 3);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 5, 1);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 5, 2);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 5, 3);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 6, 1);
            self.base
                .place_block(world, writable, b.chiseled_sandstone, l1, 6, 2);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 6, 3);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 7, 1);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 7, 2);
            self.base
                .place_block(world, writable, b.orange_terracotta, l1, 7, 3);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 8, 1);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 8, 2);
            self.base
                .place_block(world, writable, b.cut_sandstone, l1, 8, 3);
            l1 += self.width - 1;
        }

        let mut i2 = 2;
        while i2 <= self.width - 3 {
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 - 1, 2, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2, 2, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 + 1, 2, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 - 1, 3, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2, 3, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 + 1, 3, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2 - 1, 4, 0);
            self.base
                .place_block(world, writable, b.chiseled_sandstone, i2, 4, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2 + 1, 4, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 - 1, 5, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2, 5, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 + 1, 5, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2 - 1, 6, 0);
            self.base
                .place_block(world, writable, b.chiseled_sandstone, i2, 6, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2 + 1, 6, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2 - 1, 7, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2, 7, 0);
            self.base
                .place_block(world, writable, b.orange_terracotta, i2 + 1, 7, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 - 1, 8, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2, 8, 0);
            self.base
                .place_block(world, writable, b.cut_sandstone, i2 + 1, 8, 0);
            i2 += self.width - 3 - 2;
        }

        self.base.generate_box(
            world,
            writable,
            8,
            4,
            0,
            12,
            6,
            0,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.place_block(world, writable, air, 8, 6, 0);
        self.base.place_block(world, writable, air, 12, 6, 0);
        self.base
            .place_block(world, writable, b.orange_terracotta, 9, 5, 0);
        self.base
            .place_block(world, writable, b.chiseled_sandstone, 10, 5, 0);
        self.base
            .place_block(world, writable, b.orange_terracotta, 11, 5, 0);
        self.base.generate_box(
            world,
            writable,
            8,
            -14,
            8,
            12,
            -11,
            12,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            8,
            -10,
            8,
            12,
            -10,
            12,
            b.chiseled_sandstone,
            b.chiseled_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            8,
            -9,
            8,
            12,
            -9,
            12,
            b.cut_sandstone,
            b.cut_sandstone,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            8,
            -8,
            8,
            12,
            -1,
            12,
            b.sandstone,
            b.sandstone,
            false,
        );
        self.base
            .generate_box(world, writable, 9, -11, 9, 11, -1, 11, air, air, false);
        self.base
            .place_block(world, writable, b.stone_pressure_plate, 10, -11, 10);
        self.base
            .generate_box(world, writable, 9, -13, 9, 11, -13, 11, b.tnt, air, false);
        self.base.place_block(world, writable, air, 8, -11, 10);
        self.base.place_block(world, writable, air, 8, -10, 10);
        self.base
            .place_block(world, writable, b.chiseled_sandstone, 7, -10, 10);
        self.base
            .place_block(world, writable, b.cut_sandstone, 7, -11, 10);
        self.base.place_block(world, writable, air, 12, -11, 10);
        self.base.place_block(world, writable, air, 12, -10, 10);
        self.base
            .place_block(world, writable, b.chiseled_sandstone, 13, -10, 10);
        self.base
            .place_block(world, writable, b.cut_sandstone, 13, -11, 10);
        self.base.place_block(world, writable, air, 10, -11, 8);
        self.base.place_block(world, writable, air, 10, -10, 8);
        self.base
            .place_block(world, writable, b.chiseled_sandstone, 10, -10, 7);
        self.base
            .place_block(world, writable, b.cut_sandstone, 10, -11, 7);
        self.base.place_block(world, writable, air, 10, -11, 12);
        self.base.place_block(world, writable, air, 10, -10, 12);
        self.base
            .place_block(world, writable, b.chiseled_sandstone, 10, -10, 13);
        self.base
            .place_block(world, writable, b.cut_sandstone, 10, -11, 13);

        // Coffres : un par direction horizontale, dans l'ordre
        // NORTH, EAST, SOUTH, WEST (`Plane.HORIZONTAL`) ; l'index du tableau
        // est `get2DDataValue` (south=0, west=1, north=2, east=3).
        for (index, (sx, sz)) in [
            (2usize, (0i32, -1i32)),
            (3, (1, 0)),
            (0, (0, 1)),
            (1, (-1, 0)),
        ] {
            if !self.has_placed_chest[index] {
                let i1 = sx * 2;
                let j1 = sz * 2;
                self.has_placed_chest[index] =
                    self.create_chest(world, writable, rng, 10 + i1, -11, 10 + j1, b.chest);
            }
        }

        self.add_cellar(world, rng, writable, seed);
    }

    /// `DesertPyramidPiece.addCellar` + `addCellarStairs` + `addCellarRoom`.
    fn add_cellar(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        seed: i64,
    ) {
        let b = blocks();
        // `addCellarStairs(BlockPos(16, -4, 13), …)`.
        let (i, j, k) = (16, -4, 13);
        let stairs = default_state(b.sandstone_stairs);
        self.base.place_block(
            world,
            writable,
            crate::world::gen::structure::piece::rotate_state(
                stairs,
                crate::world::gen::structure::piece::Rotation::CounterClockwise90,
            ),
            13,
            -1,
            17,
        );
        self.base.place_block(
            world,
            writable,
            crate::world::gen::structure::piece::rotate_state(
                stairs,
                crate::world::gen::structure::piece::Rotation::CounterClockwise90,
            ),
            14,
            -2,
            17,
        );
        self.base.place_block(
            world,
            writable,
            crate::world::gen::structure::piece::rotate_state(
                stairs,
                crate::world::gen::structure::piece::Rotation::CounterClockwise90,
            ),
            15,
            -3,
            17,
        );
        let sand = b.sand;
        let sandstone = b.sandstone;
        let flag = rng.next_boolean();
        for x in (i - 4)..=(i) {
            self.base
                .place_block(world, writable, sand, x, j + 4, k + 4);
        }
        self.base
            .place_block(world, writable, sand, i - 2, j + 3, k + 4);
        self.base.place_block(
            world,
            writable,
            if flag { sand } else { sandstone },
            i - 1,
            j + 3,
            k + 4,
        );
        self.base.place_block(
            world,
            writable,
            if !flag { sand } else { sandstone },
            i,
            j + 3,
            k + 4,
        );
        self.base
            .place_block(world, writable, sand, i - 1, j + 2, k + 4);
        self.base
            .place_block(world, writable, sandstone, i, j + 2, k + 4);
        self.base
            .place_block(world, writable, sand, i, j + 1, k + 4);

        // `addCellarRoom`.
        let cut = b.cut_sandstone;
        let chiseled = b.chiseled_sandstone;
        self.base.generate_box(
            world,
            writable,
            i - 3,
            j + 1,
            k - 3,
            i - 3,
            j + 1,
            k + 2,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i + 3,
            j + 1,
            k - 3,
            i + 3,
            j + 1,
            k + 2,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            j + 1,
            k - 3,
            i + 3,
            j + 1,
            k - 2,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            j + 1,
            k + 3,
            i + 3,
            j + 1,
            k + 3,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            j + 2,
            k - 3,
            i - 3,
            j + 2,
            k + 2,
            chiseled,
            chiseled,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i + 3,
            j + 2,
            k - 3,
            i + 3,
            j + 2,
            k + 2,
            chiseled,
            chiseled,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            j + 2,
            k - 3,
            i + 3,
            j + 2,
            k - 2,
            chiseled,
            chiseled,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            j + 2,
            k + 3,
            i + 3,
            j + 2,
            k + 3,
            chiseled,
            chiseled,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            -1,
            k - 3,
            i - 3,
            -1,
            k + 2,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i + 3,
            -1,
            k - 3,
            i + 3,
            -1,
            k + 2,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            -1,
            k - 3,
            i + 3,
            -1,
            k - 2,
            cut,
            cut,
            true,
        );
        self.base.generate_box(
            world,
            writable,
            i - 3,
            -1,
            k + 3,
            i + 3,
            -1,
            k + 3,
            cut,
            cut,
            true,
        );
        self.place_collapsed_roof(
            world,
            rng,
            writable,
            i - 2,
            j + 4,
            k - 2,
            i + 2,
            k + 2,
            seed,
        );

        let orange = b.orange_terracotta;
        let blue = b.blue_terracotta;
        self.base.place_block(world, writable, blue, i, j, k);
        for (x, z) in [
            (i + 1, k - 1),
            (i + 1, k + 1),
            (i - 1, k - 1),
            (i - 1, k + 1),
            (i + 2, k),
            (i - 2, k),
            (i, k + 2),
            (i, k - 2),
            (i + 3, k),
        ] {
            self.base.place_block(world, writable, orange, x, j, z);
        }
        self.base.place_block(world, writable, cut, i + 4, j + 1, k);
        self.base
            .place_block(world, writable, chiseled, i + 4, j + 2, k);
        self.base.place_block(world, writable, orange, i - 3, j, k);
        self.base.place_block(world, writable, cut, i - 4, j + 1, k);
        self.base
            .place_block(world, writable, chiseled, i - 4, j + 2, k);
        self.base.place_block(world, writable, orange, i, j, k + 3);
        self.base.place_block(world, writable, orange, i, j, k - 3);
        self.base.place_block(world, writable, cut, i, j + 1, k - 4);
        self.base
            .place_block(world, writable, chiseled, i, -2, k - 4);
    }

    /// `placeCollapsedRoof` + `placeCollapsedRoofPiece`.
    fn place_collapsed_roof(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        x1: i32,
        y: i32,
        z1: i32,
        x2: i32,
        z2: i32,
        seed: i64,
    ) {
        let b = blocks();
        for i in x1..=x2 {
            for j in z1..=z2 {
                if rng.next_float() < 0.33 {
                    self.base.place_block(world, writable, b.sandstone, i, y, j);
                } else {
                    self.base.place_block(world, writable, b.sand, i, y, j);
                }
            }
        }
        // `RandomSource.create(level.getSeed()).forkPositional().at(pos)`.
        let (wx, wy, wz) = self.base.world_pos(x1, y, z1);
        let mut pos_rng = Rng::legacy_positional_at(seed, wx, wy, wz);
        let _ = random_between_inclusive(&mut pos_rng, x1, x2);
        let _ = random_between_inclusive(&mut pos_rng, z1, z2);
    }
}

/// `Direction.Plane.HORIZONTAL.getRandomDirection(rng)` (NORTH, EAST, SOUTH, WEST).
fn random_horizontal_direction(rng: &mut Rng) -> crate::world::gen::block_predicate::Dir {
    use crate::world::gen::block_predicate::Dir;
    match rng.next_int_bounded(4) {
        0 => Dir::North,
        1 => Dir::East,
        2 => Dir::South,
        _ => Dir::West,
    }
}

/// `StructurePiece.reorient` (coffre) — variante pour la pyramide.
fn reorient_chest(world: &dyn StructureWorld, pos: (i32, i32, i32), chest: u16) -> u16 {
    let default = default_state(chest);
    let steps = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let mut solid: Option<usize> = None;
    for (i, (dx, dz)) in steps.iter().enumerate() {
        let neighbor = block_of_state(world.get_state(pos.0 + dx, pos.1, pos.2 + dz));
        if neighbor == chest {
            return default;
        }
        if crate::world::gen::blocks::is_full_cube_block(neighbor) {
            if solid.is_some() {
                solid = None;
                break;
            }
            solid = Some(i);
        }
    }
    if let Some(i) = solid {
        let facing = match i {
            0 => "south",
            1 => "west",
            2 => "north",
            _ => "east",
        };
        return state_with(chest, &[("facing", facing)]).unwrap_or(default);
    }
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
        if !crate::world::gen::blocks::is_full_cube_block(block_of_state(world.get_state(
            pos.0 + dx,
            pos.1,
            pos.2 + dz,
        ))) {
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
    state_with(chest, &[("facing", facing.as_str())]).unwrap_or(default)
}

/// `DesertPyramidStructure.findGenerationPoint` (`SinglePieceStructure`) :
/// refusé si le point le plus bas est sous le niveau de la mer, sinon stub au
/// centre du chunk (WORLD_SURFACE_WG) et pièce unique.
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    // `SinglePieceStructure.findGenerationPoint` : `getLowestY(context, 21, 21)`
    // (largeur/profondeur **entières** ; `lowest_y` attend le décalage du coin
    // opposé, soit `width`/`depth`, pas `width - 1`).
    if ctx.lowest_y(WIDTH, DEPTH) < ctx.gen.gen_settings.sea_level {
        return None;
    }
    let stub =
        ctx.on_top_of_chunk_center(crate::world::gen::chunk_gen::HeightmapKind::WorldSurfaceWg);
    let (min_x, min_z) = (ctx.min_block_x(), ctx.min_block_z());
    let piece = DesertPyramidPiece::new(&mut ctx.random, min_x, min_z);
    Some((stub, vec![Piece::DesertPyramid(piece)]))
}
