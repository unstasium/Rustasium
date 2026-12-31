//! `JungleTempleStructure` + `JungleTemplePiece` (port de
//! `structures/JungleTemple*.java`, 1.20.1) : temple de jungle 12×10×15 en
//! cobblestone/mossy cobblestone, avec pièges à tripwire + distributeurs,
//! coffre principal, coffre caché (pistons collants + levier), escaliers et
//! lianes.
//!
//! Le sélecteur de pierre (`MossStoneSelector`) tire un `nextFloat()` par bloc
//! posé, exactement comme Vanilla : cobblestone si `< 0.4`, mossy cobblestone
//! sinon. Les `createChest`/`createDispenser` consomment aussi un `nextLong()`
//! (graine de la table de butin), ce qui garde la séquence d'aléa identique.

use super::Piece;
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::GenContext;

pub const WIDTH: i32 = 12;
pub const DEPTH: i32 = 15;
pub const HEIGHT: i32 = 10;

/// Tables de butin (`BuiltInLootTables.JUNGLE_TEMPLE*`).
pub const CHEST_LOOT: &str = "chests/jungle_temple";
pub const DISPENSER_LOOT: &str = "chests/jungle_temple_dispenser";

/// Blocs utilisés par le temple (id de bloc ou état par défaut).
struct Blocks {
    cobblestone: u16,
    mossy_cobblestone: u16,
    chiseled_stone_bricks: u16,
    cobblestone_stairs: u16,
    tripwire: u16,
    tripwire_hook: u16,
    redstone_wire: u16,
    lever: u16,
    repeater: u16,
    dispenser: u16,
    sticky_piston: u16,
    vine: u16,
    /// ID de bloc du coffre (pas un état).
    chest: u16,
}

fn blocks() -> Blocks {
    let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
    Blocks {
        cobblestone: default_state(id("cobblestone")),
        mossy_cobblestone: default_state(id("mossy_cobblestone")),
        chiseled_stone_bricks: default_state(id("chiseled_stone_bricks")),
        cobblestone_stairs: id("cobblestone_stairs"),
        tripwire: id("tripwire"),
        tripwire_hook: id("tripwire_hook"),
        redstone_wire: id("redstone_wire"),
        lever: id("lever"),
        repeater: id("repeater"),
        dispenser: id("dispenser"),
        sticky_piston: id("sticky_piston"),
        vine: id("vine"),
        chest: id("chest"),
    }
}

/// `JungleTemplePiece` (`ScatteredFeaturePiece`).
pub struct JungleTemplePiece {
    base: PieceBase,
    width: i32,
    height: i32,
    depth: i32,
    height_position: i32,
    placed_main_chest: bool,
    placed_hidden_chest: bool,
    placed_trap1: bool,
    placed_trap2: bool,
}

impl Clone for JungleTemplePiece {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            width: self.width,
            height: self.height,
            depth: self.depth,
            height_position: self.height_position,
            placed_main_chest: self.placed_main_chest,
            placed_hidden_chest: self.placed_hidden_chest,
            placed_trap1: self.placed_trap1,
            placed_trap2: self.placed_trap2,
        }
    }
}

impl JungleTemplePiece {
    /// `JungleTemplePiece(RandomSource, int, int)`.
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
            placed_main_chest: false,
            placed_hidden_chest: false,
            placed_trap1: false,
            placed_trap2: false,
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

    /// `minecraft:tejp` (`StructurePieceType.JUNGLE_PYRAMID_PIECE`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:tejp"
    }

    /// `JungleTemplePiece.addAdditionalSaveData` + `ScatteredFeaturePiece`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let fields: Vec<(&'static str, Tag)> = vec![
            ("Width", Tag::Int(self.width)),
            ("Height", Tag::Int(self.height)),
            ("Depth", Tag::Int(self.depth)),
            ("HPos", Tag::Int(self.height_position)),
            ("placedMainChest", nbt_bool(self.placed_main_chest)),
            ("placedHiddenChest", nbt_bool(self.placed_hidden_chest)),
            ("placedTrap1", nbt_bool(self.placed_trap1)),
            ("placedTrap2", nbt_bool(self.placed_trap2)),
        ];
        java_piece_nbt(self.java_id(), &self.base, fields)
    }

    /// `ScatteredFeaturePiece.updateAverageGroundHeight` (`MOTION_BLOCKING_NO_LEAVES`).
    ///
    /// La boîte du temple (12×15) tient toujours dans le chunk de départ :
    /// la moyenne sur la zone inscriptible est donc stable pour tous les
    /// chunks qui référencent le start.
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

    /// `generateBox(..., RandomSource, BlockSelector)` avec le
    /// `MossStoneSelector` (un `nextFloat()` par bloc, y compris hors zone
    /// inscriptible : l'aléa Vanilla est consommé de la même façon).
    #[allow(clippy::too_many_arguments)]
    fn generate_box_moss(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
        exclude_air: bool,
    ) {
        let b = blocks();
        for y in y1..=y2 {
            for x in x1..=x2 {
                for z in z1..=z2 {
                    if exclude_air && self.base.get_block(world, writable, x, y, z) == 0 {
                        continue;
                    }
                    // `MossStoneSelector.next`.
                    let state = if rng.next_float() < 0.4 {
                        b.cobblestone
                    } else {
                        b.mossy_cobblestone
                    };
                    self.base.place_block(world, writable, state, x, y, z);
                }
            }
        }
    }

    /// `StructurePiece.createChest` : pose le coffre réorienté et met en
    /// attente `chests/jungle_temple` (tirage de graine consommé).
    fn create_chest(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        lx: i32,
        ly: i32,
        lz: i32,
        block: u16,
    ) -> bool {
        let pos = self.base.world_pos(lx, ly, lz);
        if !writable.is_inside(pos.0, pos.1, pos.2)
            || block_of_state(world.get_state(pos.0, pos.1, pos.2)) == block
        {
            return false;
        }
        let state = reorient_chest(world, pos, block);
        world.set_state(pos.0, pos.1, pos.2, state);
        let seed = rng.next_long();
        world.set_chest_loot_with_seed(pos.0, pos.1, pos.2, CHEST_LOOT, seed);
        true
    }

    /// `StructurePiece.createDispenser` : distributeur orienté + table
    /// `chests/jungle_temple_dispenser` (tirage de graine consommé).
    fn create_dispenser(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        lx: i32,
        ly: i32,
        lz: i32,
        facing: &str,
        block: u16,
    ) -> bool {
        let pos = self.base.world_pos(lx, ly, lz);
        if !writable.is_inside(pos.0, pos.1, pos.2)
            || block_of_state(world.get_state(pos.0, pos.1, pos.2)) == block
        {
            return false;
        }
        let state =
            state_with(block, &[("facing", facing)]).unwrap_or_else(|| default_state(block));
        self.base.place_block(world, writable, state, lx, ly, lz);
        let seed = rng.next_long();
        world.set_chest_loot_with_seed(pos.0, pos.1, pos.2, DISPENSER_LOOT, seed);
        true
    }

    /// `JungleTemplePiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        _chunk_center: (i32, i32, i32),
        _seed: i64,
    ) {
        if !self.update_average_ground_height(world, writable, 0) {
            return;
        }
        let b = blocks();
        let air = 0u16;

        self.generate_box_moss(
            world,
            writable,
            rng,
            0,
            -4,
            0,
            self.width - 1,
            0,
            self.depth - 1,
            false,
        );
        self.generate_box_moss(world, writable, rng, 2, 1, 2, 9, 2, 2, false);
        self.generate_box_moss(world, writable, rng, 2, 1, 12, 9, 2, 12, false);
        self.generate_box_moss(world, writable, rng, 2, 1, 3, 2, 2, 11, false);
        self.generate_box_moss(world, writable, rng, 9, 1, 3, 9, 2, 11, false);
        self.generate_box_moss(world, writable, rng, 1, 3, 1, 10, 6, 1, false);
        self.generate_box_moss(world, writable, rng, 1, 3, 13, 10, 6, 13, false);
        self.generate_box_moss(world, writable, rng, 1, 3, 2, 1, 6, 12, false);
        self.generate_box_moss(world, writable, rng, 10, 3, 2, 10, 6, 12, false);
        self.generate_box_moss(world, writable, rng, 2, 3, 2, 9, 3, 12, false);
        self.generate_box_moss(world, writable, rng, 2, 6, 2, 9, 6, 12, false);
        self.generate_box_moss(world, writable, rng, 3, 7, 3, 8, 7, 11, false);
        self.generate_box_moss(world, writable, rng, 4, 8, 4, 7, 8, 10, false);
        self.base
            .generate_air_box(world, writable, 3, 1, 3, 8, 2, 11);
        self.base
            .generate_air_box(world, writable, 4, 3, 6, 7, 3, 9);
        self.base
            .generate_air_box(world, writable, 2, 4, 2, 9, 5, 12);
        self.base
            .generate_air_box(world, writable, 4, 6, 5, 7, 6, 9);
        self.base
            .generate_air_box(world, writable, 5, 7, 6, 6, 7, 8);
        self.base
            .generate_air_box(world, writable, 5, 1, 2, 6, 2, 2);
        self.base
            .generate_air_box(world, writable, 5, 2, 12, 6, 2, 12);
        self.base
            .generate_air_box(world, writable, 5, 5, 1, 6, 5, 1);
        self.base
            .generate_air_box(world, writable, 5, 5, 13, 6, 5, 13);
        self.base.place_block(world, writable, air, 1, 5, 5);
        self.base.place_block(world, writable, air, 10, 5, 5);
        self.base.place_block(world, writable, air, 1, 5, 9);
        self.base.place_block(world, writable, air, 10, 5, 9);

        for i in [0, 14] {
            self.generate_box_moss(world, writable, rng, 2, 4, i, 2, 5, i, false);
            self.generate_box_moss(world, writable, rng, 4, 4, i, 4, 5, i, false);
            self.generate_box_moss(world, writable, rng, 7, 4, i, 7, 5, i, false);
            self.generate_box_moss(world, writable, rng, 9, 4, i, 9, 5, i, false);
        }

        self.generate_box_moss(world, writable, rng, 5, 6, 0, 6, 6, 0, false);

        for l in [0, 11] {
            for j in (2..=12).step_by(2) {
                self.generate_box_moss(world, writable, rng, l, 4, j, l, 5, j, false);
            }
            self.generate_box_moss(world, writable, rng, l, 6, 5, l, 6, 5, false);
            self.generate_box_moss(world, writable, rng, l, 6, 9, l, 6, 9, false);
        }

        self.generate_box_moss(world, writable, rng, 2, 7, 2, 2, 9, 2, false);
        self.generate_box_moss(world, writable, rng, 9, 7, 2, 9, 9, 2, false);
        self.generate_box_moss(world, writable, rng, 2, 7, 12, 2, 9, 12, false);
        self.generate_box_moss(world, writable, rng, 9, 7, 12, 9, 9, 12, false);
        self.generate_box_moss(world, writable, rng, 4, 9, 4, 4, 9, 4, false);
        self.generate_box_moss(world, writable, rng, 7, 9, 4, 7, 9, 4, false);
        self.generate_box_moss(world, writable, rng, 4, 9, 10, 4, 9, 10, false);
        self.generate_box_moss(world, writable, rng, 7, 9, 10, 7, 9, 10, false);
        self.generate_box_moss(world, writable, rng, 5, 9, 7, 6, 9, 7, false);

        let stairs_east = state_with(b.cobblestone_stairs, &[("facing", "east")]).unwrap_or(0);
        let stairs_west = state_with(b.cobblestone_stairs, &[("facing", "west")]).unwrap_or(0);
        let stairs_south = state_with(b.cobblestone_stairs, &[("facing", "south")]).unwrap_or(0);
        let stairs_north = state_with(b.cobblestone_stairs, &[("facing", "north")]).unwrap_or(0);
        self.base
            .place_block(world, writable, stairs_north, 5, 9, 6);
        self.base
            .place_block(world, writable, stairs_north, 6, 9, 6);
        self.base
            .place_block(world, writable, stairs_south, 5, 9, 8);
        self.base
            .place_block(world, writable, stairs_south, 6, 9, 8);
        self.base
            .place_block(world, writable, stairs_north, 4, 0, 0);
        self.base
            .place_block(world, writable, stairs_north, 5, 0, 0);
        self.base
            .place_block(world, writable, stairs_north, 6, 0, 0);
        self.base
            .place_block(world, writable, stairs_north, 7, 0, 0);
        self.base
            .place_block(world, writable, stairs_north, 4, 1, 8);
        self.base
            .place_block(world, writable, stairs_north, 4, 2, 9);
        self.base
            .place_block(world, writable, stairs_north, 4, 3, 10);
        self.base
            .place_block(world, writable, stairs_north, 7, 1, 8);
        self.base
            .place_block(world, writable, stairs_north, 7, 2, 9);
        self.base
            .place_block(world, writable, stairs_north, 7, 3, 10);
        self.generate_box_moss(world, writable, rng, 4, 1, 9, 4, 1, 9, false);
        self.generate_box_moss(world, writable, rng, 7, 1, 9, 7, 1, 9, false);
        self.generate_box_moss(world, writable, rng, 4, 1, 10, 7, 2, 10, false);
        self.generate_box_moss(world, writable, rng, 5, 4, 5, 6, 4, 5, false);
        self.base.place_block(world, writable, stairs_east, 4, 4, 5);
        self.base.place_block(world, writable, stairs_west, 7, 4, 5);

        for k in 0..4 {
            self.base
                .place_block(world, writable, stairs_south, 5, 0 - k, 6 + k);
            self.base
                .place_block(world, writable, stairs_south, 6, 0 - k, 6 + k);
            self.base
                .generate_air_box(world, writable, 5, 0 - k, 7 + k, 6, 0 - k, 9 + k);
        }

        self.base
            .generate_air_box(world, writable, 1, -3, 12, 10, -1, 13);
        self.base
            .generate_air_box(world, writable, 1, -3, 1, 3, -1, 13);
        self.base
            .generate_air_box(world, writable, 1, -3, 1, 9, -1, 5);

        for i1 in (1..=13).step_by(2) {
            self.generate_box_moss(world, writable, rng, 1, -3, i1, 1, -2, i1, false);
        }
        for j1 in (2..=12).step_by(2) {
            self.generate_box_moss(world, writable, rng, 1, -1, j1, 3, -1, j1, false);
        }

        self.generate_box_moss(world, writable, rng, 2, -2, 1, 5, -2, 1, false);
        self.generate_box_moss(world, writable, rng, 7, -2, 1, 9, -2, 1, false);
        self.generate_box_moss(world, writable, rng, 6, -3, 1, 6, -3, 1, false);
        self.generate_box_moss(world, writable, rng, 6, -1, 1, 6, -1, 1, false);

        // Piège 1 : tripwire est/ouest, redstone vers le distributeur nord.
        let hook_east =
            state_with(b.tripwire_hook, &[("facing", "east"), ("attached", "true")]).unwrap_or(0);
        let hook_west =
            state_with(b.tripwire_hook, &[("facing", "west"), ("attached", "true")]).unwrap_or(0);
        let wire_ew = state_with(
            b.tripwire,
            &[("east", "true"), ("west", "true"), ("attached", "true")],
        )
        .unwrap_or(0);
        self.base.place_block(world, writable, hook_east, 1, -3, 8);
        self.base.place_block(world, writable, hook_west, 4, -3, 8);
        self.base.place_block(world, writable, wire_ew, 2, -3, 8);
        self.base.place_block(world, writable, wire_ew, 3, -3, 8);
        let wire_sn =
            state_with(b.redstone_wire, &[("north", "side"), ("south", "side")]).unwrap_or(0);
        for z in (2..=7).rev() {
            self.base.place_block(world, writable, wire_sn, 5, -3, z);
        }
        let wire_nw =
            state_with(b.redstone_wire, &[("north", "side"), ("west", "side")]).unwrap_or(0);
        self.base.place_block(world, writable, wire_nw, 5, -3, 1);
        let wire_ew =
            state_with(b.redstone_wire, &[("east", "side"), ("west", "side")]).unwrap_or(0);
        self.base.place_block(world, writable, wire_ew, 4, -3, 1);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 3, -3, 1);
        if !self.placed_trap1 {
            self.placed_trap1 =
                self.create_dispenser(world, writable, rng, 3, -2, 1, "north", b.dispenser);
        }

        let vine_south = state_with(b.vine, &[("south", "true")]).unwrap_or(0);
        self.base.place_block(world, writable, vine_south, 3, -2, 2);
        let hook_north = state_with(
            b.tripwire_hook,
            &[("facing", "north"), ("attached", "true")],
        )
        .unwrap_or(0);
        let hook_south = state_with(
            b.tripwire_hook,
            &[("facing", "south"), ("attached", "true")],
        )
        .unwrap_or(0);
        let wire_ns = state_with(
            b.tripwire,
            &[("north", "true"), ("south", "true"), ("attached", "true")],
        )
        .unwrap_or(0);
        self.base.place_block(world, writable, hook_north, 7, -3, 1);
        self.base.place_block(world, writable, hook_south, 7, -3, 5);
        self.base.place_block(world, writable, wire_ns, 7, -3, 2);
        self.base.place_block(world, writable, wire_ns, 7, -3, 3);
        self.base.place_block(world, writable, wire_ns, 7, -3, 4);
        let wire_ew =
            state_with(b.redstone_wire, &[("east", "side"), ("west", "side")]).unwrap_or(0);
        self.base.place_block(world, writable, wire_ew, 8, -3, 6);
        let wire_ws =
            state_with(b.redstone_wire, &[("west", "side"), ("south", "side")]).unwrap_or(0);
        self.base.place_block(world, writable, wire_ws, 9, -3, 6);
        let wire_nsu =
            state_with(b.redstone_wire, &[("north", "side"), ("south", "up")]).unwrap_or(0);
        self.base.place_block(world, writable, wire_nsu, 9, -3, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 9, -3, 4);
        self.base.place_block(world, writable, wire_sn, 9, -2, 4);
        if !self.placed_trap2 {
            self.placed_trap2 =
                self.create_dispenser(world, writable, rng, 9, -2, 3, "west", b.dispenser);
        }

        let vine_east = state_with(b.vine, &[("east", "true")]).unwrap_or(0);
        self.base.place_block(world, writable, vine_east, 8, -1, 3);
        self.base.place_block(world, writable, vine_east, 8, -2, 3);
        if !self.placed_main_chest {
            self.placed_main_chest = self.create_chest(world, writable, rng, 8, -3, 3, b.chest);
        }

        self.base
            .place_block(world, writable, b.mossy_cobblestone, 9, -3, 2);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 8, -3, 1);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 4, -3, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 5, -2, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 5, -1, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 6, -3, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 7, -2, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 7, -1, 5);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 8, -3, 5);
        self.generate_box_moss(world, writable, rng, 9, -1, 1, 9, -1, 5, false);
        self.base
            .generate_air_box(world, writable, 8, -3, 8, 10, -1, 10);
        self.base
            .place_block(world, writable, b.chiseled_stone_bricks, 8, -2, 11);
        self.base
            .place_block(world, writable, b.chiseled_stone_bricks, 9, -2, 11);
        self.base
            .place_block(world, writable, b.chiseled_stone_bricks, 10, -2, 11);
        let lever = state_with(b.lever, &[("facing", "north"), ("face", "wall")]).unwrap_or(0);
        self.base.place_block(world, writable, lever, 8, -2, 12);
        self.base.place_block(world, writable, lever, 9, -2, 12);
        self.base.place_block(world, writable, lever, 10, -2, 12);
        self.generate_box_moss(world, writable, rng, 8, -3, 8, 8, -3, 10, false);
        self.generate_box_moss(world, writable, rng, 10, -3, 8, 10, -3, 10, false);
        self.base
            .place_block(world, writable, b.mossy_cobblestone, 10, -2, 9);
        self.base.place_block(world, writable, wire_sn, 8, -2, 9);
        self.base.place_block(world, writable, wire_sn, 8, -2, 10);
        let wire_all = state_with(
            b.redstone_wire,
            &[
                ("north", "side"),
                ("south", "side"),
                ("east", "side"),
                ("west", "side"),
            ],
        )
        .unwrap_or(0);
        self.base.place_block(world, writable, wire_all, 10, -1, 9);
        let piston_up = state_with(b.sticky_piston, &[("facing", "up")]).unwrap_or(0);
        let piston_west = state_with(b.sticky_piston, &[("facing", "west")]).unwrap_or(0);
        self.base.place_block(world, writable, piston_up, 9, -2, 8);
        self.base
            .place_block(world, writable, piston_west, 10, -2, 8);
        self.base
            .place_block(world, writable, piston_west, 10, -1, 8);
        let repeater = state_with(b.repeater, &[("facing", "north")]).unwrap_or(0);
        self.base.place_block(world, writable, repeater, 10, -2, 10);
        if !self.placed_hidden_chest {
            self.placed_hidden_chest = self.create_chest(world, writable, rng, 9, -3, 10, b.chest);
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

/// `StructurePiece.reorient` (coffre).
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

/// `JungleTempleStructure.findGenerationPoint` (`SinglePieceStructure`) :
/// refusé si le point le plus bas est sous le niveau de la mer, sinon stub au
/// centre du chunk (`WORLD_SURFACE_WG`) et pièce unique.
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    // `SinglePieceStructure.findGenerationPoint` : `getLowestY(context, 12, 15)`
    // (largeur/profondeur entières).
    if ctx.lowest_y(WIDTH, DEPTH) < ctx.gen.gen_settings.sea_level {
        return None;
    }
    let stub = ctx.on_top_of_chunk_center(HeightmapKind::WorldSurfaceWg);
    let (min_x, min_z) = (ctx.min_block_x(), ctx.min_block_z());
    let piece = JungleTemplePiece::new(&mut ctx.random, min_x, min_z);
    Some((stub, vec![Piece::JungleTemple(piece)]))
}
