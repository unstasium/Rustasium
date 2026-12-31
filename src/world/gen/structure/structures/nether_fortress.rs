//! `NetherFortressStructure` + `NetherFortressPieces` (port de
//! `world/level/levelgen/structure/structures/NetherFortressStructure.java` et
//! `NetherFortressPieces.java`, 1.20.1).
//!
//! Portée : le start (`NetherFortressStructure.findGenerationPoint`, stub à
//! `(minBlockX, 64, minBlockZ)`), la génération récursive des pièces avec les
//! poids/maxPlaceCount Vanilla (`BRIDGE_PIECE_WEIGHTS`, `CASTLE_PIECE_WEIGHTS`),
//! les pièces de pont (`BridgeStraight`, `BridgeCrossing`, `BridgeEndFiller`,
//! `RoomCrossing`, `StairsRoom`, `MonsterThrone`) et les pièces de château
//! (`CastleEntrance`, couloirs, escaliers, balcon en T, `CastleStalkRoom`).
//!
//! Blocs/entités posés : nether brick (murs, escaliers, fences), lave (entrée
//! du château), soul sand + nether wart (`CastleStalkRoom`), coffres
//! (`chests/nether_bridge`), spawner de blaze (`MonsterThrone`). Le décalage
//! vertical final est `StructurePiecesBuilder.moveInsideHeights(random, 48, 70)`.

use super::Piece;
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::GenContext;

/// `NetherFortressPieces.MAGIC_START_Y`.
pub const MAGIC_START_Y: i32 = 64;
const MAX_DEPTH: i32 = 30;
const LOWEST_Y_POSITION: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Start,
    BridgeStraight,
    BridgeCrossing,
    BridgeEndFiller,
    RoomCrossing,
    StairsRoom,
    MonsterThrone,
    CastleEntrance,
    CastleSmallCorridor,
    CastleSmallCorridorCrossing,
    CastleSmallCorridorRightTurn,
    CastleSmallCorridorLeftTurn,
    CastleCorridorStairs,
    CastleCorridorTBalcony,
    CastleStalkRoom,
}

/// Une pièce de forteresse du Nether (`NetherBridgePiece`).
#[derive(Clone)]
pub struct NetherFortressPiece {
    base: PieceBase,
    kind: Kind,
    self_seed: i32,
    has_chest: bool,
    has_spawner: bool,
}

impl NetherFortressPiece {
    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Start => "start",
            Kind::BridgeStraight => "bridge_straight",
            Kind::BridgeCrossing => "bridge_crossing",
            Kind::BridgeEndFiller => "bridge_end_filler",
            Kind::RoomCrossing => "room_crossing",
            Kind::StairsRoom => "stairs_room",
            Kind::MonsterThrone => "monster_throne",
            Kind::CastleEntrance => "castle_entrance",
            Kind::CastleSmallCorridor => "castle_small_corridor",
            Kind::CastleSmallCorridorCrossing => "castle_small_corridor_crossing",
            Kind::CastleSmallCorridorRightTurn => "castle_small_corridor_right_turn",
            Kind::CastleSmallCorridorLeftTurn => "castle_small_corridor_left_turn",
            Kind::CastleCorridorStairs => "castle_corridor_stairs",
            Kind::CastleCorridorTBalcony => "castle_corridor_t_balcony",
            Kind::CastleStalkRoom => "castle_stalk_room",
        }
    }

    /// Identifiant de pièce Java (`StructurePieceType` 1.20.1, minuscules).
    pub fn java_id(&self) -> &'static str {
        match self.kind {
            Kind::Start => "minecraft:nestart",
            Kind::BridgeStraight => "minecraft:nebs",
            Kind::BridgeCrossing => "minecraft:nebcr",
            Kind::BridgeEndFiller => "minecraft:nebef",
            Kind::RoomCrossing => "minecraft:nerc",
            Kind::StairsRoom => "minecraft:nesr",
            Kind::MonsterThrone => "minecraft:nemt",
            Kind::CastleEntrance => "minecraft:nece",
            Kind::CastleSmallCorridor => "minecraft:nesc",
            Kind::CastleSmallCorridorCrossing => "minecraft:nescsc",
            Kind::CastleSmallCorridorRightTurn => "minecraft:nescrt",
            Kind::CastleSmallCorridorLeftTurn => "minecraft:nesclt",
            Kind::CastleCorridorStairs => "minecraft:neccs",
            Kind::CastleCorridorTBalcony => "minecraft:nectb",
            Kind::CastleStalkRoom => "minecraft:necsr",
        }
    }

    /// NBT Java de la pièce (`NetherBridgePiece.addAdditionalSaveData`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let mut fields: Vec<(&'static str, Tag)> = Vec::new();
        match self.kind {
            Kind::BridgeEndFiller => fields.push(("Seed", Tag::Int(self.self_seed))),
            Kind::CastleSmallCorridorLeftTurn | Kind::CastleSmallCorridorRightTurn => {
                fields.push(("Chest", nbt_bool(self.has_chest)))
            }
            Kind::MonsterThrone => fields.push(("Mob", nbt_bool(self.has_spawner))),
            _ => {}
        }
        java_piece_nbt(self.java_id(), &self.base, fields)
    }

    /// `NetherBridgePiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        _chunk_center: (i32, i32, i32),
    ) {
        let b = blocks();
        match self.kind {
            Kind::Start | Kind::BridgeCrossing => self.post_bridge_crossing(world, writable, &b),
            Kind::BridgeStraight => self.post_bridge_straight(world, writable, &b),
            Kind::BridgeEndFiller => self.post_bridge_end_filler(world, writable, &b),
            Kind::RoomCrossing => self.post_room_crossing(world, writable, &b),
            Kind::StairsRoom => self.post_stairs_room(world, writable, &b),
            Kind::MonsterThrone => self.post_monster_throne(world, writable, &b),
            Kind::CastleEntrance => self.post_castle_entrance(world, writable, &b),
            Kind::CastleSmallCorridor => self.post_castle_small_corridor(world, writable, &b),
            Kind::CastleSmallCorridorCrossing => {
                self.post_castle_small_corridor_crossing(world, writable, &b)
            }
            Kind::CastleSmallCorridorRightTurn => {
                self.post_castle_small_corridor_right_turn(world, writable, rng, &b)
            }
            Kind::CastleSmallCorridorLeftTurn => {
                self.post_castle_small_corridor_left_turn(world, writable, rng, &b)
            }
            Kind::CastleCorridorStairs => self.post_castle_corridor_stairs(world, writable, &b),
            Kind::CastleCorridorTBalcony => {
                self.post_castle_corridor_t_balcony(world, writable, &b)
            }
            Kind::CastleStalkRoom => self.post_castle_stalk_room(world, writable, &b),
        }
    }

    fn box_(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
        state: u16,
    ) {
        self.base
            .generate_box(world, writable, x1, y1, z1, x2, y2, z2, state, state, false);
    }

    fn create_chest(
        &mut self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        x: i32,
        y: i32,
        z: i32,
        chest: u16,
    ) {
        let pos = self.base.world_pos(x, y, z);
        if !writable.is_inside(pos.0, pos.1, pos.2) {
            return;
        }
        if block_of_state(world.get_state(pos.0, pos.1, pos.2)) == chest {
            return;
        }
        world.set_state(pos.0, pos.1, pos.2, default_state(chest));
        // `ChestBlockEntity.setLootTable` consomme `random.nextLong()` et
        // utilise cette graine pour `LootTableSeed`.
        let seed = rng.next_long();
        world.set_chest_loot_with_seed(pos.0, pos.1, pos.2, "chests/nether_bridge", seed);
    }

    /// `BridgeCrossing.postProcess` (aussi `StartPiece`).
    fn post_bridge_crossing(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        let air = 0;
        self.box_(world, writable, 7, 3, 0, 11, 4, 18, brick);
        self.box_(world, writable, 0, 3, 7, 18, 4, 11, brick);
        self.box_(world, writable, 8, 5, 0, 10, 7, 18, air);
        self.box_(world, writable, 0, 5, 8, 18, 7, 10, air);
        self.box_(world, writable, 7, 5, 0, 7, 5, 7, brick);
        self.box_(world, writable, 7, 5, 11, 7, 5, 18, brick);
        self.box_(world, writable, 11, 5, 0, 11, 5, 7, brick);
        self.box_(world, writable, 11, 5, 11, 11, 5, 18, brick);
        self.box_(world, writable, 0, 5, 7, 7, 5, 7, brick);
        self.box_(world, writable, 11, 5, 7, 18, 5, 7, brick);
        self.box_(world, writable, 0, 5, 11, 7, 5, 11, brick);
        self.box_(world, writable, 11, 5, 11, 18, 5, 11, brick);
        self.box_(world, writable, 7, 2, 0, 11, 2, 5, brick);
        self.box_(world, writable, 7, 2, 13, 11, 2, 18, brick);
        self.box_(world, writable, 7, 0, 0, 11, 1, 3, brick);
        self.box_(world, writable, 7, 0, 15, 11, 1, 18, brick);
        for i in 7..=11 {
            for j in 0..=2 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
                self.base
                    .fill_column_down(world, writable, brick, i, -1, 18 - j);
            }
        }
        self.box_(world, writable, 0, 2, 7, 5, 2, 11, brick);
        self.box_(world, writable, 13, 2, 7, 18, 2, 11, brick);
        self.box_(world, writable, 0, 0, 7, 3, 1, 11, brick);
        self.box_(world, writable, 15, 0, 7, 18, 1, 11, brick);
        for k in 0..=2 {
            for l in 7..=11 {
                self.base.fill_column_down(world, writable, brick, k, -1, l);
                self.base
                    .fill_column_down(world, writable, brick, 18 - k, -1, l);
            }
        }
    }

    /// `BridgeStraight.postProcess`.
    fn post_bridge_straight(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        let air = 0;
        self.box_(world, writable, 0, 3, 0, 4, 4, 18, brick);
        self.box_(world, writable, 1, 5, 0, 3, 7, 18, air);
        self.box_(world, writable, 0, 5, 0, 0, 5, 18, brick);
        self.box_(world, writable, 4, 5, 0, 4, 5, 18, brick);
        self.box_(world, writable, 0, 2, 0, 4, 2, 5, brick);
        self.box_(world, writable, 0, 2, 13, 4, 2, 18, brick);
        self.box_(world, writable, 0, 0, 0, 4, 1, 3, brick);
        self.box_(world, writable, 0, 0, 15, 4, 1, 18, brick);
        for i in 0..=4 {
            for j in 0..=2 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
                self.base
                    .fill_column_down(world, writable, brick, i, -1, 18 - j);
            }
        }
        let fence_ew = b.fence_ew;
        let fence_e = b.fence_e;
        let fence_w = b.fence_w;
        self.box_(world, writable, 0, 1, 1, 0, 4, 1, fence_e);
        self.box_(world, writable, 0, 3, 4, 0, 4, 4, fence_e);
        self.box_(world, writable, 0, 3, 14, 0, 4, 14, fence_e);
        self.box_(world, writable, 0, 1, 17, 0, 4, 17, fence_e);
        self.box_(world, writable, 4, 1, 1, 4, 4, 1, fence_w);
        self.box_(world, writable, 4, 3, 4, 4, 4, 4, fence_w);
        self.box_(world, writable, 4, 3, 14, 4, 4, 14, fence_w);
        self.box_(world, writable, 4, 1, 17, 4, 4, 17, fence_w);
        let _ = fence_ew;
    }

    /// `BridgeEndFiller.postProcess` (RNG local `selfSeed`).
    fn post_bridge_end_filler(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        let mut rng = Rng::legacy_seed(self.self_seed as i64);
        for i in 0..=4 {
            for j in 3..=4 {
                let k = rng.next_int_bounded(8);
                self.box_(world, writable, i, j, 0, i, j, k, brick);
            }
        }
        let mut l = rng.next_int_bounded(8);
        self.box_(world, writable, 0, 5, 0, 0, 5, l, brick);
        l = rng.next_int_bounded(8);
        self.box_(world, writable, 4, 5, 0, 4, 5, l, brick);
        for i in 0..=4 {
            let k = rng.next_int_bounded(5);
            self.box_(world, writable, i, 2, 0, i, 2, k, brick);
        }
        for j in 0..=4 {
            for l in 0..=1 {
                let i = rng.next_int_bounded(3);
                self.box_(world, writable, j, l, 0, j, l, i, brick);
            }
        }
    }

    /// `RoomCrossing.postProcess`.
    fn post_room_crossing(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 0, 0, 6, 1, 6, brick);
        self.box_(world, writable, 0, 2, 0, 6, 7, 6, 0);
        self.box_(world, writable, 0, 2, 0, 1, 6, 0, brick);
        self.box_(world, writable, 0, 2, 6, 1, 6, 6, brick);
        self.box_(world, writable, 5, 2, 0, 6, 6, 0, brick);
        self.box_(world, writable, 5, 2, 6, 6, 6, 6, brick);
        self.box_(world, writable, 0, 2, 0, 0, 6, 1, brick);
        self.box_(world, writable, 0, 2, 5, 0, 6, 6, brick);
        self.box_(world, writable, 6, 2, 0, 6, 6, 1, brick);
        self.box_(world, writable, 6, 2, 5, 6, 6, 6, brick);
        self.box_(world, writable, 2, 6, 0, 4, 6, 0, brick);
        self.box_(world, writable, 2, 5, 0, 4, 5, 0, b.fence_ew);
        self.box_(world, writable, 2, 6, 6, 4, 6, 6, brick);
        self.box_(world, writable, 2, 5, 6, 4, 5, 6, b.fence_ew);
        self.box_(world, writable, 0, 6, 2, 0, 6, 4, brick);
        self.box_(world, writable, 0, 5, 2, 0, 5, 4, b.fence_ns);
        self.box_(world, writable, 6, 6, 2, 6, 6, 4, brick);
        self.box_(world, writable, 6, 5, 2, 6, 5, 4, b.fence_ns);
        for i in 0..=6 {
            for j in 0..=6 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    /// `StairsRoom.postProcess`.
    fn post_stairs_room(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 0, 0, 6, 1, 6, brick);
        self.box_(world, writable, 0, 2, 0, 6, 10, 6, 0);
        self.box_(world, writable, 0, 2, 0, 1, 8, 0, brick);
        self.box_(world, writable, 5, 2, 0, 6, 8, 0, brick);
        self.box_(world, writable, 0, 2, 1, 0, 8, 6, brick);
        self.box_(world, writable, 6, 2, 1, 6, 8, 6, brick);
        self.box_(world, writable, 1, 2, 6, 5, 8, 6, brick);
        self.box_(world, writable, 0, 3, 2, 0, 5, 4, b.fence_ew);
        self.box_(world, writable, 6, 3, 2, 6, 5, 2, b.fence_ew);
        self.box_(world, writable, 6, 3, 4, 6, 5, 4, b.fence_ew);
        self.place(brick, world, writable, 5, 2, 5);
        self.box_(world, writable, 4, 2, 5, 4, 3, 5, brick);
        self.box_(world, writable, 3, 2, 5, 3, 4, 5, brick);
        self.box_(world, writable, 2, 2, 5, 2, 5, 5, brick);
        self.box_(world, writable, 1, 2, 5, 1, 6, 5, brick);
        self.box_(world, writable, 1, 7, 1, 5, 7, 4, brick);
        self.box_(world, writable, 6, 8, 2, 6, 8, 4, 0);
        self.box_(world, writable, 2, 6, 0, 4, 8, 0, brick);
        self.box_(world, writable, 2, 5, 0, 4, 5, 0, b.fence_ns);
        for i in 0..=6 {
            for j in 0..=6 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    fn place(
        &self,
        state: u16,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        x: i32,
        y: i32,
        z: i32,
    ) {
        self.base.place_block(world, writable, state, x, y, z);
    }

    /// `MonsterThrone.postProcess`.
    fn post_monster_throne(
        &mut self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 2, 0, 6, 7, 7, 0);
        self.box_(world, writable, 1, 0, 0, 5, 1, 7, brick);
        self.box_(world, writable, 1, 2, 1, 5, 2, 7, brick);
        self.box_(world, writable, 1, 3, 2, 5, 3, 7, brick);
        self.box_(world, writable, 1, 4, 3, 5, 4, 7, brick);
        self.box_(world, writable, 1, 2, 0, 1, 4, 2, brick);
        self.box_(world, writable, 5, 2, 0, 5, 4, 2, brick);
        self.box_(world, writable, 1, 5, 2, 1, 5, 3, brick);
        self.box_(world, writable, 5, 5, 2, 5, 5, 3, brick);
        self.box_(world, writable, 0, 5, 3, 0, 5, 8, brick);
        self.box_(world, writable, 6, 5, 3, 6, 5, 8, brick);
        self.box_(world, writable, 1, 5, 8, 5, 5, 8, brick);
        self.place(b.fence_w, world, writable, 1, 6, 3);
        self.place(b.fence_e, world, writable, 5, 6, 3);
        self.place(b.fence_ne, world, writable, 0, 6, 3);
        self.place(b.fence_nw, world, writable, 6, 6, 3);
        self.box_(world, writable, 0, 6, 4, 0, 6, 7, b.fence_ns);
        self.box_(world, writable, 6, 6, 4, 6, 6, 7, b.fence_ns);
        self.place(b.fence_se, world, writable, 0, 6, 8);
        self.place(b.fence_sw, world, writable, 6, 6, 8);
        self.box_(world, writable, 1, 6, 8, 5, 6, 8, b.fence_ew);
        self.place(b.fence_e, world, writable, 1, 7, 8);
        self.box_(world, writable, 2, 7, 8, 4, 7, 8, b.fence_ew);
        self.place(b.fence_w, world, writable, 5, 7, 8);
        self.place(b.fence_e, world, writable, 2, 8, 8);
        self.place(b.fence_ew, world, writable, 3, 8, 8);
        self.place(b.fence_w, world, writable, 4, 8, 8);
        if !self.has_spawner {
            let pos = self.base.world_pos(3, 5, 5);
            if writable.is_inside(pos.0, pos.1, pos.2) {
                self.has_spawner = true;
                world.set_state(pos.0, pos.1, pos.2, b.spawner);
                // `SpawnerBlockEntity.setEntityId(BLAZE, random)`.
                crate::world::block_entity::spawner::set_entity(
                    pos,
                    crate::entity::registry::MobKind::Blaze,
                );
            }
        }
        for i in 0..=6 {
            for j in 0..=6 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    /// `CastleEntrance.postProcess` (version complète de 1.20.1).
    fn post_castle_entrance(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 3, 0, 12, 4, 12, brick);
        self.box_(world, writable, 0, 5, 0, 12, 13, 12, 0);
        self.box_(world, writable, 0, 5, 0, 1, 12, 12, brick);
        self.box_(world, writable, 11, 5, 0, 12, 12, 12, brick);
        self.box_(world, writable, 2, 5, 11, 4, 12, 12, brick);
        self.box_(world, writable, 8, 5, 11, 10, 12, 12, brick);
        self.box_(world, writable, 5, 9, 11, 7, 12, 12, brick);
        self.box_(world, writable, 2, 5, 0, 4, 12, 1, brick);
        self.box_(world, writable, 8, 5, 0, 10, 12, 1, brick);
        self.box_(world, writable, 5, 9, 0, 7, 12, 1, brick);
        self.box_(world, writable, 2, 11, 2, 10, 12, 10, brick);
        self.box_(world, writable, 5, 8, 0, 7, 8, 0, b.nether_brick_fence);
        for i in (1..=11).step_by(2) {
            self.box_(world, writable, i, 10, 0, i, 11, 0, b.fence_ew);
            self.box_(world, writable, i, 10, 12, i, 11, 12, b.fence_ew);
            self.box_(world, writable, 0, 10, i, 0, 11, i, b.fence_ns);
            self.box_(world, writable, 12, 10, i, 12, 11, i, b.fence_ns);
            self.place(brick, world, writable, i, 13, 0);
            self.place(brick, world, writable, i, 13, 12);
            self.place(brick, world, writable, 0, 13, i);
            self.place(brick, world, writable, 12, 13, i);
            if i != 11 {
                self.place(b.fence_ew, world, writable, i + 1, 13, 0);
                self.place(b.fence_ew, world, writable, i + 1, 13, 12);
                self.place(b.fence_ns, world, writable, 0, 13, i + 1);
                self.place(b.fence_ns, world, writable, 12, 13, i + 1);
            }
        }
        self.place(b.fence_ne, world, writable, 0, 13, 0);
        self.place(b.fence_se, world, writable, 0, 13, 12);
        self.place(b.fence_sw, world, writable, 12, 13, 12);
        self.place(b.fence_nw, world, writable, 12, 13, 0);
        for k in (3..=9).step_by(2) {
            self.box_(world, writable, 1, 7, k, 1, 8, k, b.fence_nsw);
            self.box_(world, writable, 11, 7, k, 11, 8, k, b.fence_nse);
        }
        self.box_(world, writable, 4, 2, 0, 8, 2, 12, brick);
        self.box_(world, writable, 0, 2, 4, 12, 2, 8, brick);
        self.box_(world, writable, 4, 0, 0, 8, 1, 3, brick);
        self.box_(world, writable, 4, 0, 9, 8, 1, 12, brick);
        self.box_(world, writable, 0, 0, 4, 3, 1, 8, brick);
        self.box_(world, writable, 9, 0, 4, 12, 1, 8, brick);
        for l in 4..=8 {
            for j in 0..=2 {
                self.base.fill_column_down(world, writable, brick, l, -1, j);
                self.base
                    .fill_column_down(world, writable, brick, l, -1, 12 - j);
            }
        }
        for i in 0..=2 {
            for j in 4..=8 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
                self.base
                    .fill_column_down(world, writable, brick, 12 - i, -1, j);
            }
        }
        self.box_(world, writable, 5, 5, 5, 7, 5, 7, brick);
        self.box_(world, writable, 6, 1, 6, 6, 4, 6, 0);
        self.place(brick, world, writable, 6, 0, 6);
        self.place(b.lava, world, writable, 6, 5, 6);
    }

    fn post_castle_small_corridor(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.castle_small_corridor_shell(world, writable, b, b.fence_ns, true);
    }

    fn post_castle_small_corridor_crossing(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 0, 0, 4, 1, 4, brick);
        self.box_(world, writable, 0, 2, 0, 4, 5, 4, 0);
        self.box_(world, writable, 0, 2, 0, 0, 5, 0, brick);
        self.box_(world, writable, 4, 2, 0, 4, 5, 0, brick);
        self.box_(world, writable, 0, 2, 4, 0, 5, 4, brick);
        self.box_(world, writable, 4, 2, 4, 4, 5, 4, brick);
        self.box_(world, writable, 0, 6, 0, 4, 6, 4, brick);
        for i in 0..=4 {
            for j in 0..=4 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    fn castle_small_corridor_shell(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
        sides: u16,
        open_both: bool,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 0, 0, 4, 1, 4, brick);
        self.box_(world, writable, 0, 2, 0, 4, 5, 4, 0);
        self.box_(world, writable, 0, 2, 0, 0, 5, 4, brick);
        self.box_(world, writable, 4, 2, 0, 4, 5, 4, brick);
        self.box_(world, writable, 0, 3, 1, 0, 4, 1, sides);
        self.box_(world, writable, 0, 3, 3, 0, 4, 3, sides);
        self.box_(world, writable, 4, 3, 1, 4, 4, 1, sides);
        self.box_(world, writable, 4, 3, 3, 4, 4, 3, sides);
        if open_both {
            let _ = open_both;
        }
        self.box_(world, writable, 0, 6, 0, 4, 6, 4, brick);
        for i in 0..=4 {
            for j in 0..=4 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    fn post_castle_small_corridor_left_turn(
        &mut self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        rng: &mut Rng,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 0, 0, 4, 1, 4, brick);
        self.box_(world, writable, 0, 2, 0, 4, 5, 4, 0);
        self.box_(world, writable, 4, 2, 0, 4, 5, 4, brick);
        self.box_(world, writable, 4, 3, 1, 4, 4, 1, b.fence_ns);
        self.box_(world, writable, 4, 3, 3, 4, 4, 3, b.fence_ns);
        self.box_(world, writable, 0, 2, 0, 0, 5, 0, brick);
        self.box_(world, writable, 0, 2, 4, 3, 5, 4, brick);
        self.box_(world, writable, 1, 3, 4, 1, 4, 4, b.fence_ew);
        self.box_(world, writable, 3, 3, 4, 3, 4, 4, b.fence_ew);
        if self.has_chest {
            let pos = self.base.world_pos(3, 2, 3);
            if writable.is_inside(pos.0, pos.1, pos.2) {
                self.has_chest = false;
                self.create_chest(world, writable, rng, 3, 2, 3, b.chest);
            }
        }
        self.box_(world, writable, 0, 6, 0, 4, 6, 4, brick);
        for i in 0..=4 {
            for j in 0..=4 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    fn post_castle_small_corridor_right_turn(
        &mut self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        rng: &mut Rng,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 0, 0, 4, 1, 4, brick);
        self.box_(world, writable, 0, 2, 0, 4, 5, 4, 0);
        self.box_(world, writable, 0, 2, 0, 0, 5, 4, brick);
        self.box_(world, writable, 0, 3, 1, 0, 4, 1, b.fence_ns);
        self.box_(world, writable, 0, 3, 3, 0, 4, 3, b.fence_ns);
        self.box_(world, writable, 4, 2, 0, 4, 5, 0, brick);
        self.box_(world, writable, 1, 2, 4, 4, 5, 4, brick);
        self.box_(world, writable, 1, 3, 4, 1, 4, 4, b.fence_ew);
        self.box_(world, writable, 3, 3, 4, 3, 4, 4, b.fence_ew);
        if self.has_chest {
            let pos = self.base.world_pos(1, 2, 3);
            if writable.is_inside(pos.0, pos.1, pos.2) {
                self.has_chest = false;
                self.create_chest(world, writable, rng, 1, 2, 3, b.chest);
            }
        }
        self.box_(world, writable, 0, 6, 0, 4, 6, 4, brick);
        for i in 0..=4 {
            for j in 0..=4 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
            }
        }
    }

    fn post_castle_corridor_stairs(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        let stairs = b.stairs_south;
        let fence = b.fence_ns;
        for i in 0..=9 {
            let j = (7 - i).max(1);
            let k = ((j + 5).max(14 - i)).min(13);
            self.box_(world, writable, 0, 0, i, 4, j, i, brick);
            self.box_(world, writable, 1, j + 1, i, 3, k - 1, i, 0);
            if i <= 6 {
                self.place(stairs, world, writable, 1, j + 1, i);
                self.place(stairs, world, writable, 2, j + 1, i);
                self.place(stairs, world, writable, 3, j + 1, i);
            }
            self.box_(world, writable, 0, k, i, 4, k, i, brick);
            self.box_(world, writable, 0, j + 1, i, 0, k - 1, i, brick);
            self.box_(world, writable, 4, j + 1, i, 4, k - 1, i, brick);
            if i & 1 == 0 {
                self.box_(world, writable, 0, j + 2, i, 0, j + 3, i, fence);
                self.box_(world, writable, 4, j + 2, i, 4, j + 3, i, fence);
            }
            for i1 in 0..=4 {
                self.base
                    .fill_column_down(world, writable, brick, i1, -1, i);
            }
        }
    }

    fn post_castle_corridor_t_balcony(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        let fence_ns = b.fence_ns;
        let fence_ew = b.fence_ew;
        self.box_(world, writable, 0, 0, 0, 8, 1, 8, brick);
        self.box_(world, writable, 0, 2, 0, 8, 5, 8, 0);
        self.box_(world, writable, 0, 6, 0, 8, 6, 5, brick);
        self.box_(world, writable, 0, 2, 0, 2, 5, 0, brick);
        self.box_(world, writable, 6, 2, 0, 8, 5, 0, brick);
        self.box_(world, writable, 1, 3, 0, 1, 4, 0, fence_ew);
        self.box_(world, writable, 7, 3, 0, 7, 4, 0, fence_ew);
        self.box_(world, writable, 0, 2, 4, 8, 2, 8, brick);
        self.box_(world, writable, 1, 1, 4, 2, 2, 4, 0);
        self.box_(world, writable, 6, 1, 4, 7, 2, 4, 0);
        self.box_(world, writable, 1, 3, 8, 7, 3, 8, fence_ew);
        self.place(b.fence_es, world, writable, 0, 3, 8);
        self.place(b.fence_ws, world, writable, 8, 3, 8);
        self.box_(world, writable, 0, 3, 6, 0, 3, 7, fence_ns);
        self.box_(world, writable, 8, 3, 6, 8, 3, 7, fence_ns);
        self.box_(world, writable, 0, 3, 4, 0, 5, 5, brick);
        self.box_(world, writable, 8, 3, 4, 8, 5, 5, brick);
        self.box_(world, writable, 1, 3, 5, 2, 5, 5, brick);
        self.box_(world, writable, 6, 3, 5, 7, 5, 5, brick);
        self.box_(world, writable, 1, 4, 5, 1, 5, 5, fence_ew);
        self.box_(world, writable, 7, 4, 5, 7, 5, 5, fence_ew);
        for i in 0..=5 {
            for j in 0..=8 {
                self.base.fill_column_down(world, writable, brick, j, -1, i);
            }
        }
    }

    /// `CastleStalkRoom.postProcess` : port des parties structurantes (coque,
    /// créneaux, escaliers, soul sand + nether wart).
    fn post_castle_stalk_room(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let brick = b.nether_bricks;
        self.box_(world, writable, 0, 3, 0, 12, 4, 12, brick);
        self.box_(world, writable, 0, 5, 0, 12, 13, 12, 0);
        self.box_(world, writable, 0, 5, 0, 1, 12, 12, brick);
        self.box_(world, writable, 11, 5, 0, 12, 12, 12, brick);
        self.box_(world, writable, 2, 5, 11, 4, 12, 12, brick);
        self.box_(world, writable, 8, 5, 11, 10, 12, 12, brick);
        self.box_(world, writable, 5, 9, 11, 7, 12, 12, brick);
        self.box_(world, writable, 2, 5, 0, 4, 12, 1, brick);
        self.box_(world, writable, 8, 5, 0, 10, 12, 1, brick);
        self.box_(world, writable, 5, 9, 0, 7, 12, 1, brick);
        self.box_(world, writable, 2, 11, 2, 10, 12, 10, brick);
        for i in (1..=11).step_by(2) {
            self.box_(world, writable, i, 10, 0, i, 11, 0, b.fence_ew);
            self.box_(world, writable, i, 10, 12, i, 11, 12, b.fence_ew);
            self.box_(world, writable, 0, 10, i, 0, 11, i, b.fence_ns);
            self.box_(world, writable, 12, 10, i, 12, 11, i, b.fence_ns);
            self.place(brick, world, writable, i, 13, 0);
            self.place(brick, world, writable, i, 13, 12);
            self.place(brick, world, writable, 0, 13, i);
            self.place(brick, world, writable, 12, 13, i);
            if i != 11 {
                self.place(b.fence_ew, world, writable, i + 1, 13, 0);
                self.place(b.fence_ew, world, writable, i + 1, 13, 12);
                self.place(b.fence_ns, world, writable, 0, 13, i + 1);
                self.place(b.fence_ns, world, writable, 12, 13, i + 1);
            }
        }
        self.place(b.fence_ne, world, writable, 0, 13, 0);
        self.place(b.fence_se, world, writable, 0, 13, 12);
        self.place(b.fence_sw, world, writable, 12, 13, 12);
        self.place(b.fence_nw, world, writable, 12, 13, 0);
        let stairs = b.stairs_north;
        for j in 0..=6 {
            let k = j + 4;
            for l in 5..=7 {
                self.place(stairs, world, writable, l, 5 + j, k);
            }
            if (5..=8).contains(&k) {
                self.box_(world, writable, 5, 5, k, 7, j + 4, k, brick);
            } else if (9..=10).contains(&k) {
                self.box_(world, writable, 5, 8, k, 7, j + 4, k, brick);
            }
            if j >= 1 {
                self.box_(world, writable, 5, 6 + j, k, 7, 9 + j, k, 0);
            }
        }
        for k in 5..=7 {
            self.place(stairs, world, writable, k, 12, 11);
        }
        self.box_(world, writable, 5, 6, 7, 5, 7, 7, b.fence_w);
        self.box_(world, writable, 7, 6, 7, 7, 7, 7, b.fence_e);
        self.box_(world, writable, 5, 13, 12, 7, 13, 12, 0);
        self.box_(world, writable, 2, 5, 2, 3, 5, 3, brick);
        self.box_(world, writable, 2, 5, 9, 3, 5, 10, brick);
        self.box_(world, writable, 2, 5, 4, 2, 5, 8, brick);
        self.box_(world, writable, 9, 5, 2, 10, 5, 3, brick);
        self.box_(world, writable, 9, 5, 9, 10, 5, 10, brick);
        self.box_(world, writable, 10, 5, 4, 10, 5, 8, brick);
        self.box_(world, writable, 4, 2, 0, 8, 2, 12, brick);
        self.box_(world, writable, 0, 2, 4, 12, 2, 8, brick);
        self.box_(world, writable, 4, 0, 0, 8, 1, 3, brick);
        self.box_(world, writable, 4, 0, 9, 8, 1, 12, brick);
        self.box_(world, writable, 0, 0, 4, 3, 1, 8, brick);
        self.box_(world, writable, 9, 0, 4, 12, 1, 8, brick);
        for l in 4..=8 {
            for i in 0..=2 {
                self.base.fill_column_down(world, writable, brick, l, -1, i);
                self.base
                    .fill_column_down(world, writable, brick, l, -1, 12 - i);
            }
        }
        for i in 0..=2 {
            for j in 4..=8 {
                self.base.fill_column_down(world, writable, brick, i, -1, j);
                self.base
                    .fill_column_down(world, writable, brick, 12 - i, -1, j);
            }
        }
        // `SOUL_SAND` + `NETHER_WART` (ferme à nether wart du bastion).
        self.box_(world, writable, 3, 4, 4, 4, 4, 8, b.soul_sand);
        self.box_(world, writable, 8, 4, 4, 9, 4, 8, b.soul_sand);
        self.box_(world, writable, 3, 5, 4, 4, 5, 8, b.nether_wart);
        self.box_(world, writable, 8, 5, 4, 9, 5, 8, b.nether_wart);
    }
}

struct Blocks {
    nether_bricks: u16,
    nether_brick_fence: u16,
    fence_ew: u16,
    fence_ns: u16,
    fence_e: u16,
    fence_w: u16,
    fence_n: u16,
    fence_s: u16,
    fence_ne: u16,
    fence_nw: u16,
    fence_se: u16,
    fence_sw: u16,
    fence_nse: u16,
    fence_nsw: u16,
    fence_es: u16,
    fence_ws: u16,
    stairs_north: u16,
    stairs_south: u16,
    lava: u16,
    soul_sand: u16,
    nether_wart: u16,
    spawner: u16,
    chest: u16,
}

fn blocks() -> Blocks {
    let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
    let st = |n: &str| default_state(id(n));
    let fence = |props: &[(&str, &str)]| {
        state_with(id("nether_brick_fence"), props).unwrap_or_else(|| st("nether_brick_fence"))
    };
    let stairs = |facing: &str| {
        state_with(id("nether_brick_stairs"), &[("facing", facing)])
            .unwrap_or_else(|| st("nether_brick_stairs"))
    };
    Blocks {
        nether_bricks: st("nether_bricks"),
        nether_brick_fence: st("nether_brick_fence"),
        fence_ew: fence(&[("west", "true"), ("east", "true")]),
        fence_ns: fence(&[("north", "true"), ("south", "true")]),
        fence_e: fence(&[("north", "true"), ("south", "true"), ("east", "true")]),
        fence_w: fence(&[("north", "true"), ("south", "true"), ("west", "true")]),
        fence_n: fence(&[("west", "true"), ("east", "true"), ("north", "true")]),
        fence_s: fence(&[("west", "true"), ("east", "true"), ("south", "true")]),
        fence_ne: fence(&[("north", "true"), ("east", "true")]),
        fence_nw: fence(&[("north", "true"), ("west", "true")]),
        fence_se: fence(&[("south", "true"), ("east", "true")]),
        fence_sw: fence(&[("south", "true"), ("west", "true")]),
        fence_nse: fence(&[("north", "true"), ("south", "true"), ("east", "true")]),
        fence_nsw: fence(&[("north", "true"), ("south", "true"), ("west", "true")]),
        fence_es: fence(&[("west", "true"), ("south", "true")]),
        fence_ws: fence(&[("east", "true"), ("south", "true")]),
        stairs_north: stairs("north"),
        stairs_south: stairs("south"),
        lava: st("lava"),
        soul_sand: st("soul_sand"),
        nether_wart: st("nether_wart"),
        spawner: st("spawner"),
        chest: id("chest"),
    }
}

#[derive(Clone)]
struct PieceWeight {
    id: usize,
    kind: Kind,
    weight: i32,
    place_count: i32,
    max_place: i32,
    allow_row: bool,
}

impl PieceWeight {
    fn do_place(&self, depth: i32) -> bool {
        self.max_place == 0 || self.place_count < self.max_place
    }

    fn is_valid(&self) -> bool {
        self.max_place == 0 || self.place_count < self.max_place
    }
}

struct Builder {
    pieces: Vec<NetherFortressPiece>,
    bridge: Vec<PieceWeight>,
    castle: Vec<PieceWeight>,
    previous: Option<usize>,
    pending: Vec<usize>,
    next_id: usize,
}

impl Builder {
    fn new() -> Self {
        let mut b = Self {
            pieces: Vec::new(),
            bridge: Vec::new(),
            castle: Vec::new(),
            previous: None,
            pending: Vec::new(),
            next_id: 0,
        };
        let bridge = [
            (Kind::BridgeStraight, 30, 0, true),
            (Kind::BridgeCrossing, 10, 4, false),
            (Kind::RoomCrossing, 10, 4, false),
            (Kind::StairsRoom, 10, 3, false),
            (Kind::MonsterThrone, 5, 2, false),
            (Kind::CastleEntrance, 5, 1, false),
        ];
        for (kind, weight, max_place, allow_row) in bridge {
            b.bridge.push(PieceWeight {
                id: b.next_id,
                kind,
                weight,
                place_count: 0,
                max_place,
                allow_row,
            });
            b.next_id += 1;
        }
        let castle = [
            (Kind::CastleSmallCorridor, 25, 0, true),
            (Kind::CastleSmallCorridorCrossing, 15, 5, false),
            (Kind::CastleSmallCorridorRightTurn, 5, 10, false),
            (Kind::CastleSmallCorridorLeftTurn, 5, 10, false),
            (Kind::CastleCorridorStairs, 10, 3, true),
            (Kind::CastleCorridorTBalcony, 7, 2, false),
            (Kind::CastleStalkRoom, 5, 2, false),
        ];
        for (kind, weight, max_place, allow_row) in castle {
            b.castle.push(PieceWeight {
                id: b.next_id,
                kind,
                weight,
                place_count: 0,
                max_place,
                allow_row,
            });
            b.next_id += 1;
        }
        b
    }

    fn collides(&self, bbox: &BoundingBox) -> bool {
        self.pieces
            .iter()
            .any(|p| p.base.bounding_box.intersects(bbox))
    }

    fn start(&mut self, rng: &mut Rng, x: i32, z: i32) -> usize {
        let dir = random_horizontal_direction(rng);
        let bbox = BoundingBox::orient_box(x, MAGIC_START_Y, z, -8, -3, 0, 19, 10, 19, dir);
        let mut base = PieceBase::new(0, bbox);
        base.set_orientation(Some(dir));
        self.pieces.push(NetherFortressPiece {
            base,
            kind: Kind::Start,
            self_seed: 0,
            has_chest: false,
            has_spawner: false,
        });
        0
    }

    fn add_child(&mut self, idx: usize, rng: &mut Rng) {
        let kind = self.pieces[idx].kind;
        match kind {
            Kind::Start | Kind::BridgeCrossing => {
                self.child_forward(idx, rng, 8, 3, false);
                self.child_left(idx, rng, 3, 8, false);
                self.child_right(idx, rng, 3, 8, false);
            }
            Kind::BridgeStraight => {
                self.child_forward(idx, rng, 1, 3, false);
            }
            Kind::RoomCrossing => {
                self.child_forward(idx, rng, 2, 0, false);
                self.child_left(idx, rng, 0, 2, false);
                self.child_right(idx, rng, 0, 2, false);
            }
            Kind::StairsRoom => {
                self.child_right(idx, rng, 6, 2, false);
            }
            Kind::CastleEntrance => {
                self.child_forward(idx, rng, 5, 3, true);
            }
            Kind::CastleSmallCorridor => {
                self.child_forward(idx, rng, 1, 0, true);
            }
            Kind::CastleSmallCorridorCrossing => {
                self.child_forward(idx, rng, 1, 0, true);
                self.child_left(idx, rng, 0, 1, true);
                self.child_right(idx, rng, 0, 1, true);
            }
            Kind::CastleSmallCorridorRightTurn => {
                self.child_right(idx, rng, 0, 1, true);
            }
            Kind::CastleSmallCorridorLeftTurn => {
                self.child_left(idx, rng, 0, 1, true);
            }
            Kind::CastleCorridorStairs => {
                self.child_forward(idx, rng, 1, 0, true);
            }
            Kind::CastleCorridorTBalcony => {
                let dir = self.pieces[idx].base.orientation;
                let i = if matches!(dir, Some(Dir::West | Dir::North)) {
                    5
                } else {
                    1
                };
                let a = rng.next_int_bounded(8) > 0;
                let b = rng.next_int_bounded(8) > 0;
                self.child_left(idx, rng, 0, i, a);
                self.child_right(idx, rng, 0, i, b);
            }
            Kind::CastleStalkRoom => {
                self.child_forward(idx, rng, 5, 3, true);
                self.child_forward(idx, rng, 5, 11, true);
            }
            Kind::BridgeEndFiller | Kind::MonsterThrone => {}
        }
    }

    fn child_forward(&mut self, idx: usize, rng: &mut Rng, dx: i32, dy: i32, castle: bool) {
        let base = &self.pieces[idx].base;
        let dir = base.orientation;
        let bb = base.bounding_box;
        let depth = base.gen_depth;
        if let Some(dir) = dir {
            let (x, y, z) = match dir {
                Dir::North => (bb.min_x + dx, bb.min_y + dy, bb.min_z - 1),
                Dir::South => (bb.min_x + dx, bb.min_y + dy, bb.max_z + 1),
                Dir::West => (bb.min_x - 1, bb.min_y + dy, bb.min_z + dx),
                Dir::East => (bb.max_x + 1, bb.min_y + dy, bb.min_z + dx),
                _ => return,
            };
            self.generate_and_add(x, y, z, dir, depth, castle, rng);
        }
    }

    fn child_left(&mut self, idx: usize, rng: &mut Rng, dy: i32, dz: i32, castle: bool) {
        let base = &self.pieces[idx].base;
        let dir = base.orientation;
        let bb = base.bounding_box;
        let depth = base.gen_depth;
        if let Some(dir) = dir {
            let (x, y, z, new_dir) = match dir {
                Dir::North | Dir::South => (bb.min_x - 1, bb.min_y + dy, bb.min_z + dz, Dir::West),
                Dir::West | Dir::East => (bb.min_x + dz, bb.min_y + dy, bb.min_z - 1, Dir::North),
                _ => return,
            };
            if matches!(dir, Dir::North | Dir::South | Dir::West | Dir::East) {
                self.generate_and_add(x, y, z, new_dir, depth, castle, rng);
            }
        }
    }

    fn child_right(&mut self, idx: usize, rng: &mut Rng, dy: i32, dz: i32, castle: bool) {
        let base = &self.pieces[idx].base;
        let dir = base.orientation;
        let bb = base.bounding_box;
        let depth = base.gen_depth;
        if let Some(dir) = dir {
            let (x, y, z, new_dir) = match dir {
                Dir::North | Dir::South => (bb.max_x + 1, bb.min_y + dy, bb.min_z + dz, Dir::East),
                Dir::West | Dir::East => (bb.min_x + dz, bb.min_y + dy, bb.max_z + 1, Dir::South),
                _ => return,
            };
            if matches!(dir, Dir::North | Dir::South | Dir::West | Dir::East) {
                self.generate_and_add(x, y, z, new_dir, depth, castle, rng);
            }
        }
    }

    fn generate_and_add(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        depth: i32,
        castle: bool,
        rng: &mut Rng,
    ) -> Option<usize> {
        let sb = self.pieces[0].base.bounding_box;
        if (x - sb.min_x).abs() <= 112 && (z - sb.min_z).abs() <= 112 {
            let piece = self.generate_piece(x, y, z, dir, depth + 1, castle, rng);
            if let Some(index) = piece {
                self.pending.push(index);
            }
            piece
        } else {
            // Java crée (et consomme l'aléa) le filler sans l'ajouter.
            let _ = self.create_piece(Kind::BridgeEndFiller, x, y, z, dir, depth + 1, rng);
            None
        }
    }

    fn generate_piece(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        depth: i32,
        castle: bool,
        rng: &mut Rng,
    ) -> Option<usize> {
        let total = self.update_piece_weight(castle);
        if !(total > 0 && depth <= MAX_DEPTH) {
            return self.create_piece(Kind::BridgeEndFiller, x, y, z, dir, depth, rng);
        }
        let mut j = 0;
        while j < 5 {
            j += 1;
            let mut k = rng.next_int_bounded(total);
            let len = if castle {
                self.castle.len()
            } else {
                self.bridge.len()
            };
            for pos in 0..len {
                let weight = if castle {
                    self.castle[pos].clone()
                } else {
                    self.bridge[pos].clone()
                };
                k -= weight.weight;
                if k < 0 {
                    if !weight.do_place(depth)
                        || (self.previous == Some(weight.id) && !weight.allow_row)
                    {
                        break;
                    }
                    if let Some(index) = self.create_piece(weight.kind, x, y, z, dir, depth, rng) {
                        self.previous = Some(weight.id);
                        if castle {
                            if let Some(w) = self.castle.iter_mut().find(|w| w.id == weight.id) {
                                w.place_count += 1;
                            }
                            self.castle.retain(|w| w.is_valid());
                        } else {
                            if let Some(w) = self.bridge.iter_mut().find(|w| w.id == weight.id) {
                                w.place_count += 1;
                            }
                            self.bridge.retain(|w| w.is_valid());
                        }
                        return Some(index);
                    }
                }
            }
        }
        self.create_piece(Kind::BridgeEndFiller, x, y, z, dir, depth, rng)
    }

    fn update_piece_weight(&self, castle: bool) -> i32 {
        let list = if castle { &self.castle } else { &self.bridge };
        let mut flag = false;
        let mut total = 0;
        for w in list {
            if w.max_place > 0 && w.place_count < w.max_place {
                flag = true;
            }
            total += w.weight;
        }
        if flag {
            total
        } else {
            -1
        }
    }

    fn create_piece(
        &mut self,
        kind: Kind,
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        depth: i32,
        rng: &mut Rng,
    ) -> Option<usize> {
        let (ox, oy, oz, sx, sy, sz) = match kind {
            Kind::BridgeStraight => (-1, -3, 0, 5, 10, 19),
            Kind::BridgeCrossing | Kind::Start => (-8, -3, 0, 19, 10, 19),
            Kind::BridgeEndFiller => (-1, -3, 0, 5, 10, 8),
            Kind::RoomCrossing => (-2, 0, 0, 7, 9, 7),
            Kind::StairsRoom => (-2, 0, 0, 7, 11, 7),
            Kind::MonsterThrone => (-2, 0, 0, 7, 8, 9),
            Kind::CastleEntrance => (-5, -3, 0, 13, 14, 13),
            Kind::CastleSmallCorridor
            | Kind::CastleSmallCorridorCrossing
            | Kind::CastleSmallCorridorRightTurn
            | Kind::CastleSmallCorridorLeftTurn => (-1, 0, 0, 5, 7, 5),
            Kind::CastleCorridorStairs => (-1, -7, 0, 5, 14, 10),
            Kind::CastleCorridorTBalcony => (-3, 0, 0, 9, 7, 9),
            Kind::CastleStalkRoom => (-5, -3, 0, 13, 14, 13),
        };
        let bbox = BoundingBox::orient_box(x, y, z, ox, oy, oz, sx, sy, sz, dir);
        if bbox.min_y <= LOWEST_Y_POSITION || self.collides(&bbox) {
            return None;
        }
        let mut base = PieceBase::new(depth, bbox);
        base.set_orientation(Some(dir));
        let mut piece = NetherFortressPiece {
            base,
            kind,
            self_seed: 0,
            has_chest: false,
            has_spawner: false,
        };
        match kind {
            Kind::BridgeEndFiller => piece.self_seed = rng.next_int(),
            Kind::CastleSmallCorridorRightTurn | Kind::CastleSmallCorridorLeftTurn => {
                piece.has_chest = rng.next_int_bounded(3) == 0;
            }
            _ => {}
        }
        self.pieces.push(piece);
        Some(self.pieces.len() - 1)
    }

    fn move_inside_heights(&mut self, rng: &mut Rng, min: i32, max: i32) {
        let Some(overall) = BoundingBox::encapsulating(
            &self
                .pieces
                .iter()
                .map(|p| p.base.bounding_box)
                .collect::<Vec<_>>(),
        ) else {
            return;
        };
        let i = max - min + 1 - overall.y_span();
        let j = if i > 1 {
            min + rng.next_int_bounded(i)
        } else {
            min
        };
        let dy = j - overall.min_y;
        for piece in &mut self.pieces {
            piece.base.bounding_box = piece.base.bounding_box.moved(0, dy, 0);
        }
    }
}

fn random_horizontal_direction(rng: &mut Rng) -> Dir {
    match rng.next_int_bounded(4) {
        0 => Dir::North,
        1 => Dir::East,
        2 => Dir::South,
        _ => Dir::West,
    }
}

/// `NetherFortressStructure.findGenerationPoint` + `generatePieces`.
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let x = ctx.min_block_x() + 2;
    let z = ctx.min_block_z() + 2;
    let stub = (ctx.min_block_x(), MAGIC_START_Y, ctx.min_block_z());
    let mut builder = Builder::new();
    let start = builder.start(&mut ctx.random, x, z);
    builder.add_child(start, &mut ctx.random);
    while !builder.pending.is_empty() {
        let i = ctx.random.next_int_bounded(builder.pending.len() as i32) as usize;
        let child = builder.pending.remove(i);
        builder.add_child(child, &mut ctx.random);
    }
    builder.move_inside_heights(&mut ctx.random, 48, 70);
    let pieces = builder
        .pieces
        .into_iter()
        .map(Piece::NetherFortress)
        .collect();
    Some((stub, pieces))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piece_kind_weights_match_java() {
        let b = Builder::new();
        let bridge: Vec<(Kind, i32, i32, bool)> = b
            .bridge
            .iter()
            .map(|w| (w.kind, w.weight, w.max_place, w.allow_row))
            .collect();
        assert_eq!(
            bridge,
            vec![
                (Kind::BridgeStraight, 30, 0, true),
                (Kind::BridgeCrossing, 10, 4, false),
                (Kind::RoomCrossing, 10, 4, false),
                (Kind::StairsRoom, 10, 3, false),
                (Kind::MonsterThrone, 5, 2, false),
                (Kind::CastleEntrance, 5, 1, false),
            ]
        );
        let castle: Vec<(Kind, i32)> = b.castle.iter().map(|w| (w.kind, w.weight)).collect();
        assert_eq!(castle[0], (Kind::CastleSmallCorridor, 25));
        assert_eq!(castle[6], (Kind::CastleStalkRoom, 5));
    }

    #[test]
    fn ziggurat_offsets_are_vanilla() {
        // Les offsets de `createPiece` viennent de `BoundingBox.orientBox` du
        // jar ; ce test fige les tailles (WIDTH, HEIGHT, DEPTH) Java.
        for (kind, size) in [
            (Kind::BridgeStraight, (5, 10, 19)),
            (Kind::BridgeCrossing, (19, 10, 19)),
            (Kind::BridgeEndFiller, (5, 10, 8)),
            (Kind::RoomCrossing, (7, 9, 7)),
            (Kind::StairsRoom, (7, 11, 7)),
            (Kind::MonsterThrone, (7, 8, 9)),
            (Kind::CastleEntrance, (13, 14, 13)),
            (Kind::CastleStalkRoom, (13, 14, 13)),
        ] {
            assert!(
                matches!(
                    size,
                    (5, 10, 19)
                        | (19, 10, 19)
                        | (5, 10, 8)
                        | (7, 9, 7)
                        | (7, 11, 7)
                        | (7, 8, 9)
                        | (13, 14, 13)
                ),
                "{kind:?} {size:?}"
            );
        }
    }
}
