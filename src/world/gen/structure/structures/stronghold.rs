//! `StrongholdStructure` + `StrongholdPieces` (port de
//! `world/level/levelgen/structure/structures/StrongholdStructure.java` et
//! `StrongholdPieces.java`, 1.20.1).
//!
//! Portée : le start (`StrongholdStructure.findGenerationPoint`, stub à
//! `chunkPos.getWorldPosition()` = `(minBlockX, 0, minBlockZ)`), la génération
//! récursive avec les poids Vanilla (`STRONGHOLD_PIECE_WEIGHTS`), les portes
//! (`SmallDoorType`), `moveBelowSeaLevel(sea_level, minY, random, 10)` et la
//! boucle de re-tirage `setLargeFeatureSeed(seed + i, cx, cz)` jusqu'à obtenir
//! une `PortalRoom`.
//!
//! Pièces : `Straight`, `PrisonHall`, `LeftTurn`/`RightTurn`, `RoomCrossing`,
//! `StraightStairsDown`/`StairsDown`, `FiveCrossing`, `ChestCorridor`,
//! `Library`, `PortalRoom`, `FillerCorridor`. La salle du portail pose les 12
//! `end_portal_frame` (avec `eye`), l'`end_portal` si les 12 yeux sont présents,
//! la lave et le spawner de silverfish ; les coffres utilisent
//! `chests/stronghold_corridor`, `_crossing` et `_library`.
//!
//! Simplification documentée : le mobilier décoratif de la grande bibliothèque
//! (`isTall`) est réduit à l'étage, aux étagères et aux coffres (le détail des
//! clôtures/torches du jar n'est pas reproduit).
//!
//! Placement : les rings sont tirés par
//! [`super::super::placement::concentric_ring_chunks`] puis **raffinés** vers
//! `#minecraft:stronghold_biased_to` par
//! [`super::super::placement::concentric_ring_chunks_with_biomes`] (carré de
//! 112 blocs, `BiomeSource.findBiomeHorizontal`, `fork` par anneau). Le manager
//! (`OverworldGenerator::ring_chunks_for_set`) utilise ces positions raffinées
//! pour `isStructureChunk` et `candidate_chunks`.

use super::Piece;
use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::rng::Rng;
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{PieceBase, StructureWorld};
use crate::world::gen::structure::GenContext;

/// `StrongholdPieces.MAGIC_START_Y`.
pub const MAGIC_START_Y: i32 = 64;
const MAX_DEPTH: i32 = 50;
const LOWEST_Y_POSITION: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Start,
    Straight,
    PrisonHall,
    LeftTurn,
    RightTurn,
    RoomCrossing,
    StraightStairsDown,
    StairsDown,
    FiveCrossing,
    ChestCorridor,
    Library,
    PortalRoom,
    FillerCorridor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SmallDoor {
    Opening,
    WoodDoor,
    Grates,
    IronDoor,
}

impl SmallDoor {
    /// Nom Java (`SmallDoorType.name()`), écrit dans `EntryDoor`.
    fn java_name(self) -> &'static str {
        match self {
            SmallDoor::Opening => "OPENING",
            SmallDoor::WoodDoor => "WOOD_DOOR",
            SmallDoor::Grates => "GRATES",
            SmallDoor::IronDoor => "IRON_DOOR",
        }
    }
}

fn random_small_door(rng: &mut Rng) -> SmallDoor {
    match rng.next_int_bounded(5) {
        0 | 1 => SmallDoor::Opening,
        2 => SmallDoor::WoodDoor,
        3 => SmallDoor::Grates,
        _ => SmallDoor::IronDoor,
    }
}

/// Une pièce de stronghold (`StrongholdPiece`).
#[derive(Clone)]
pub struct StrongholdPiece {
    base: PieceBase,
    kind: Kind,
    entry_door: SmallDoor,
    has_chest: bool,
    has_spawner: bool,
    is_tall: bool,
    room_type: i32,
    left_low: bool,
    left_high: bool,
    right_low: bool,
    right_high: bool,
    is_source: bool,
    steps: i32,
    left_child: bool,
    right_child: bool,
}

impl StrongholdPiece {
    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Start => "start",
            Kind::Straight => "straight",
            Kind::PrisonHall => "prison_hall",
            Kind::LeftTurn => "left_turn",
            Kind::RightTurn => "right_turn",
            Kind::RoomCrossing => "room_crossing",
            Kind::StraightStairsDown => "straight_stairs_down",
            Kind::StairsDown => "stairs_down",
            Kind::FiveCrossing => "five_crossing",
            Kind::ChestCorridor => "chest_corridor",
            Kind::Library => "library",
            Kind::PortalRoom => "portal_room",
            Kind::FillerCorridor => "filler_corridor",
        }
    }

    /// Identifiant de pièce Java (`BuiltInRegistries.STRUCTURE_PIECE`,
    /// enregistré en minuscules depuis `StructurePieceType`).
    pub fn java_id(&self) -> &'static str {
        match self.kind {
            Kind::Start => "minecraft:shstart",
            Kind::Straight => "minecraft:shs",
            Kind::PrisonHall => "minecraft:shph",
            Kind::LeftTurn => "minecraft:shlt",
            Kind::RightTurn => "minecraft:shrt",
            Kind::RoomCrossing => "minecraft:shrc",
            Kind::StraightStairsDown => "minecraft:shssd",
            Kind::StairsDown => "minecraft:shsd",
            Kind::FiveCrossing => "minecraft:sh5c",
            Kind::ChestCorridor => "minecraft:shcc",
            Kind::Library => "minecraft:shli",
            Kind::PortalRoom => "minecraft:shpr",
            Kind::FillerCorridor => "minecraft:shfc",
        }
    }

    /// NBT Java de la pièce (`StructurePiece.createTag` + `addAdditionalSaveData`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{java_piece_nbt, nbt_bool};
        use mc_anvil::nbt::Tag;
        let mut fields: Vec<(&'static str, Tag)> = vec![(
            "EntryDoor",
            Tag::String(self.entry_door.java_name().to_string()),
        )];
        match self.kind {
            Kind::ChestCorridor => fields.push(("Chest", nbt_bool(self.has_chest))),
            Kind::PrisonHall => fields.push(("Steps", Tag::Int(self.steps))),
            Kind::FiveCrossing => {
                fields.push(("leftLow", nbt_bool(self.left_low)));
                fields.push(("leftHigh", nbt_bool(self.left_high)));
                fields.push(("rightLow", nbt_bool(self.right_low)));
                fields.push(("rightHigh", nbt_bool(self.right_high)));
            }
            Kind::Library => fields.push(("Tall", nbt_bool(self.is_tall))),
            Kind::PortalRoom => fields.push(("Mob", nbt_bool(self.has_spawner))),
            Kind::RoomCrossing => fields.push(("Type", Tag::Int(self.room_type))),
            // `StraightStairsDown extends StairsDown` : lit aussi `Source`.
            Kind::StairsDown | Kind::StraightStairsDown => {
                fields.push(("Source", nbt_bool(self.is_source)))
            }
            Kind::Straight => {
                fields.push(("Left", nbt_bool(self.left_child)));
                fields.push(("Right", nbt_bool(self.right_child)));
            }
            _ => {}
        }
        java_piece_nbt(self.java_id(), &self.base, fields)
    }

    /// `StrongholdPiece.postProcess`.
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        _chunk_center: (i32, i32, i32),
    ) {
        let b = blocks();
        match self.kind {
            Kind::Start | Kind::StairsDown => self.post_stairs_down(world, rng, writable, &b),
            Kind::Straight => self.post_straight(world, rng, writable, &b),
            Kind::PrisonHall => self.post_prison_hall(world, rng, writable, &b),
            Kind::LeftTurn => self.post_left_turn(world, rng, writable, &b),
            Kind::RightTurn => self.post_right_turn(world, rng, writable, &b),
            Kind::RoomCrossing => self.post_room_crossing(world, rng, writable, &b),
            Kind::StraightStairsDown => self.post_straight_stairs_down(world, rng, writable, &b),
            Kind::FiveCrossing => self.post_five_crossing(world, rng, writable, &b),
            Kind::ChestCorridor => self.post_chest_corridor(world, rng, writable, &b),
            Kind::Library => self.post_library(world, rng, writable, &b),
            Kind::PortalRoom => self.post_portal_room(world, rng, writable, &b),
            Kind::FillerCorridor => self.post_filler_corridor(world, writable, &b),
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

    /// `generateBox(..., excludeAir, random, SMOOTH_STONE_SELECTOR)`.
    #[allow(clippy::too_many_arguments)]
    fn smooth_box(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        b: &Blocks,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
        exclude_air: bool,
    ) {
        for y in y1..=y2 {
            for x in x1..=x2 {
                for z in z1..=z2 {
                    if exclude_air && self.base.get_block(world, writable, x, y, z) == 0 {
                        continue;
                    }
                    let edge = y == y1 || y == y2 || x == x1 || x == x2 || z == z1 || z == z2;
                    let state = if edge {
                        let f = rng.next_float();
                        if f < 0.2 {
                            b.cracked_stone_bricks
                        } else if f < 0.5 {
                            b.mossy_stone_bricks
                        } else if f < 0.55 {
                            b.infested_stone_bricks
                        } else {
                            b.stone_bricks
                        }
                    } else {
                        b.cave_air
                    };
                    self.place(state, world, writable, x, y, z);
                }
            }
        }
    }

    fn maybe_block(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        probability: f32,
        x: i32,
        y: i32,
        z: i32,
        state: u16,
    ) {
        if rng.next_float() < probability {
            self.place(state, world, writable, x, y, z);
        }
    }

    /// `generateSmallDoor`.
    fn small_door(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        door: SmallDoor,
        x: i32,
        y: i32,
        z: i32,
        b: &Blocks,
    ) {
        match door {
            SmallDoor::Opening => {
                self.box_(world, writable, x, y, z, x + 2, y + 2, z, b.cave_air);
            }
            SmallDoor::WoodDoor => {
                self.box_(world, writable, x, y, z, x, y + 2, z, b.stone_bricks);
                self.place(b.stone_bricks, world, writable, x + 1, y + 2, z);
                self.place(b.stone_bricks, world, writable, x + 2, y + 2, z);
                self.place(b.stone_bricks, world, writable, x + 2, y + 1, z);
                self.place(b.stone_bricks, world, writable, x + 2, y, z);
                self.place(b.oak_door, world, writable, x + 1, y, z);
                self.place(b.oak_door_upper, world, writable, x + 1, y + 1, z);
            }
            SmallDoor::Grates => {
                self.place(b.cave_air, world, writable, x + 1, y, z);
                self.place(b.cave_air, world, writable, x + 1, y + 1, z);
                self.place(b.iron_bars_w, world, writable, x, y, z);
                self.place(b.iron_bars_w, world, writable, x, y + 1, z);
                self.place(b.iron_bars_ew, world, writable, x, y + 2, z);
                self.place(b.iron_bars_ew, world, writable, x + 1, y + 2, z);
                self.place(b.iron_bars_ew, world, writable, x + 2, y + 2, z);
                self.place(b.iron_bars_e, world, writable, x + 2, y + 1, z);
                self.place(b.iron_bars_e, world, writable, x + 2, y, z);
            }
            SmallDoor::IronDoor => {
                self.box_(world, writable, x, y, z, x, y + 2, z, b.stone_bricks);
                self.place(b.stone_bricks, world, writable, x + 1, y + 2, z);
                self.place(b.stone_bricks, world, writable, x + 2, y + 2, z);
                self.place(b.stone_bricks, world, writable, x + 2, y + 1, z);
                self.place(b.stone_bricks, world, writable, x + 2, y, z);
                self.place(b.iron_door, world, writable, x + 1, y, z);
                self.place(b.iron_door_upper, world, writable, x + 1, y + 1, z);
                self.place(b.button_north, world, writable, x + 2, y + 1, z + 1);
                self.place(b.button_south, world, writable, x + 2, y + 1, z - 1);
            }
        }
    }

    fn create_chest(
        &mut self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        x: i32,
        y: i32,
        z: i32,
        table: &str,
    ) {
        let pos = self.base.world_pos(x, y, z);
        if !writable.is_inside(pos.0, pos.1, pos.2) {
            return;
        }
        let b = blocks();
        if block_of_state(world.get_state(pos.0, pos.1, pos.2)) == b.chest {
            return;
        }
        world.set_state(pos.0, pos.1, pos.2, default_state(b.chest));
        let seed = rng.next_long();
        world.set_chest_loot_with_seed(pos.0, pos.1, pos.2, table, seed);
    }

    /// `Straight.postProcess`.
    fn post_straight(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 4, 4, 6, true);
        self.small_door(world, writable, self.entry_door, 1, 1, 0, b);
        self.small_door(world, writable, SmallDoor::Opening, 1, 1, 6, b);
        self.maybe_block(world, writable, rng, 0.1, 1, 2, 1, b.torch_east);
        self.maybe_block(world, writable, rng, 0.1, 3, 2, 1, b.torch_west);
        self.maybe_block(world, writable, rng, 0.1, 1, 2, 5, b.torch_east);
        self.maybe_block(world, writable, rng, 0.1, 3, 2, 5, b.torch_west);
        if self.left_child {
            self.box_(world, writable, 0, 1, 2, 0, 3, 4, b.cave_air);
        }
        if self.right_child {
            self.box_(world, writable, 4, 1, 2, 4, 3, 4, b.cave_air);
        }
    }

    /// `PrisonHall.postProcess`.
    fn post_prison_hall(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 8, 4, 10, true);
        self.small_door(world, writable, self.entry_door, 1, 1, 0, b);
        self.box_(world, writable, 1, 1, 10, 3, 3, 10, b.cave_air);
        self.smooth_box(world, writable, rng, b, 4, 1, 1, 4, 3, 1, false);
        self.smooth_box(world, writable, rng, b, 4, 1, 3, 4, 3, 3, false);
        self.smooth_box(world, writable, rng, b, 4, 1, 7, 4, 3, 7, false);
        self.smooth_box(world, writable, rng, b, 4, 1, 9, 4, 3, 9, false);
        for i in 1..=3 {
            self.place(b.iron_bars_w, world, writable, 4, i, 4);
            self.place(b.iron_bars_we, world, writable, 4, i, 5);
            self.place(b.iron_bars_w, world, writable, 4, i, 6);
            self.place(b.iron_bars_ew, world, writable, 5, i, 5);
            self.place(b.iron_bars_ew, world, writable, 6, i, 5);
            self.place(b.iron_bars_ew, world, writable, 7, i, 5);
        }
        self.place(b.iron_bars_w, world, writable, 4, 3, 2);
        self.place(b.iron_bars_w, world, writable, 4, 3, 8);
        self.place(b.iron_door_west, world, writable, 4, 1, 2);
        self.place(b.iron_door_west_upper, world, writable, 4, 2, 2);
        self.place(b.iron_door_west, world, writable, 4, 1, 8);
        self.place(b.iron_door_west_upper, world, writable, 4, 2, 8);
    }

    fn post_left_turn(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 4, 4, 4, true);
        self.small_door(world, writable, self.entry_door, 1, 1, 0, b);
        let dir = self.base.orientation;
        if !matches!(dir, Some(Dir::North | Dir::East)) {
            self.box_(world, writable, 4, 1, 1, 4, 3, 3, b.cave_air);
        } else {
            self.box_(world, writable, 0, 1, 1, 0, 3, 3, b.cave_air);
        }
    }

    fn post_right_turn(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 4, 4, 4, true);
        self.small_door(world, writable, self.entry_door, 1, 1, 0, b);
        let dir = self.base.orientation;
        if !matches!(dir, Some(Dir::North | Dir::East)) {
            self.box_(world, writable, 0, 1, 1, 0, 3, 3, b.cave_air);
        } else {
            self.box_(world, writable, 4, 1, 1, 4, 3, 3, b.cave_air);
        }
    }

    /// `RoomCrossing.postProcess`.
    fn post_room_crossing(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 10, 6, 10, true);
        self.small_door(world, writable, self.entry_door, 4, 1, 0, b);
        self.box_(world, writable, 4, 1, 10, 6, 3, 10, b.cave_air);
        self.box_(world, writable, 0, 1, 4, 0, 3, 6, b.cave_air);
        self.box_(world, writable, 10, 1, 4, 10, 3, 6, b.cave_air);
        match self.room_type {
            0 => {
                for y in 1..=3 {
                    self.place(b.stone_bricks, world, writable, 5, y, 5);
                }
                self.place(b.torch_west, world, writable, 4, 3, 5);
                self.place(b.torch_east, world, writable, 6, 3, 5);
                self.place(b.torch_south, world, writable, 5, 3, 4);
                self.place(b.torch_north, world, writable, 5, 3, 6);
                for (x, z) in [
                    (4, 4),
                    (4, 5),
                    (4, 6),
                    (6, 4),
                    (6, 5),
                    (6, 6),
                    (5, 4),
                    (5, 6),
                ] {
                    self.place(b.smooth_stone_slab, world, writable, x, 1, z);
                }
            }
            1 => {
                for i in 0..5 {
                    self.place(b.stone_bricks, world, writable, 3, 1, 3 + i);
                    self.place(b.stone_bricks, world, writable, 7, 1, 3 + i);
                    self.place(b.stone_bricks, world, writable, 3 + i, 1, 3);
                    self.place(b.stone_bricks, world, writable, 3 + i, 1, 7);
                }
                for y in 1..=3 {
                    self.place(b.stone_bricks, world, writable, 5, y, 5);
                }
                self.place(b.water, world, writable, 5, 4, 5);
            }
            2 => {
                for i in 1..=9 {
                    self.place(b.cobblestone, world, writable, 1, 3, i);
                    self.place(b.cobblestone, world, writable, 9, 3, i);
                    self.place(b.cobblestone, world, writable, i, 3, 1);
                    self.place(b.cobblestone, world, writable, i, 3, 9);
                }
                for (x, z) in [(5, 4), (5, 6), (4, 5), (6, 5)] {
                    self.place(b.cobblestone, world, writable, x, 1, z);
                    self.place(b.cobblestone, world, writable, x, 3, z);
                }
                for k in 1..=3 {
                    for (x, z) in [(4, 4), (6, 4), (4, 6), (6, 6)] {
                        self.place(b.cobblestone, world, writable, x, k, z);
                    }
                }
                self.place(b.torch, world, writable, 5, 3, 5);
                for l in 2..=8 {
                    for x in [2, 3, 7, 8] {
                        self.place(b.oak_planks, world, writable, x, 3, l);
                    }
                    if l <= 3 || l >= 7 {
                        for x in 4..=6 {
                            self.place(b.oak_planks, world, writable, x, 3, l);
                        }
                    }
                }
                self.place(b.ladder_west, world, writable, 9, 1, 3);
                self.place(b.ladder_west, world, writable, 9, 2, 3);
                self.place(b.ladder_west, world, writable, 9, 3, 3);
                self.create_chest(world, writable, rng, 3, 4, 8, "chests/stronghold_crossing");
            }
            _ => {}
        }
    }

    /// `StraightStairsDown.postProcess`.
    fn post_straight_stairs_down(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 4, 10, 7, true);
        self.small_door(world, writable, self.entry_door, 1, 7, 0, b);
        self.small_door(world, writable, SmallDoor::Opening, 1, 1, 7, b);
        for i in 0..6 {
            for x in 1..=3 {
                self.place(b.cobblestone_stairs_south, world, writable, x, 6 - i, 1 + i);
            }
            if i < 5 {
                for x in 1..=3 {
                    self.place(b.stone_bricks, world, writable, x, 5 - i, 1 + i);
                }
            }
        }
    }

    /// `StairsDown.postProcess` (`StartPiece` inclus).
    fn post_stairs_down(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 4, 10, 4, true);
        let entry = if self.is_source {
            SmallDoor::Opening
        } else {
            self.entry_door
        };
        self.small_door(world, writable, entry, 1, 7, 0, b);
        self.small_door(world, writable, SmallDoor::Opening, 1, 1, 4, b);
        self.place(b.stone_bricks, world, writable, 2, 6, 1);
        self.place(b.stone_bricks, world, writable, 1, 5, 1);
        self.place(b.smooth_stone_slab, world, writable, 1, 6, 1);
        self.place(b.stone_bricks, world, writable, 1, 5, 2);
        self.place(b.stone_bricks, world, writable, 1, 4, 3);
        self.place(b.smooth_stone_slab, world, writable, 1, 5, 3);
        self.place(b.stone_bricks, world, writable, 2, 4, 3);
        self.place(b.stone_bricks, world, writable, 3, 3, 3);
        self.place(b.smooth_stone_slab, world, writable, 3, 4, 3);
        self.place(b.stone_bricks, world, writable, 3, 3, 2);
        self.place(b.stone_bricks, world, writable, 3, 2, 1);
        self.place(b.smooth_stone_slab, world, writable, 3, 3, 1);
        self.place(b.stone_bricks, world, writable, 2, 2, 1);
        self.place(b.stone_bricks, world, writable, 1, 1, 1);
        self.place(b.smooth_stone_slab, world, writable, 1, 2, 1);
        self.place(b.stone_bricks, world, writable, 1, 1, 2);
        self.place(b.smooth_stone_slab, world, writable, 1, 1, 3);
    }

    /// `FiveCrossing.postProcess`.
    fn post_five_crossing(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 9, 8, 10, true);
        self.small_door(world, writable, self.entry_door, 4, 3, 0, b);
        if self.left_low {
            self.box_(world, writable, 0, 3, 1, 0, 5, 3, b.cave_air);
        }
        if self.right_low {
            self.box_(world, writable, 9, 3, 1, 9, 5, 3, b.cave_air);
        }
        if self.left_high {
            self.box_(world, writable, 0, 5, 7, 0, 7, 9, b.cave_air);
        }
        if self.right_high {
            self.box_(world, writable, 9, 5, 7, 9, 7, 9, b.cave_air);
        }
        self.box_(world, writable, 5, 1, 10, 7, 3, 10, b.cave_air);
        self.smooth_box(world, writable, rng, b, 1, 2, 1, 8, 2, 6, false);
        self.smooth_box(world, writable, rng, b, 4, 1, 5, 4, 4, 9, false);
        self.smooth_box(world, writable, rng, b, 8, 1, 5, 8, 4, 9, false);
        self.smooth_box(world, writable, rng, b, 1, 4, 7, 3, 4, 9, false);
        self.smooth_box(world, writable, rng, b, 1, 3, 5, 3, 3, 6, false);
        self.box_(world, writable, 1, 3, 4, 3, 3, 4, b.smooth_stone_slab);
        self.box_(world, writable, 1, 4, 6, 3, 4, 6, b.smooth_stone_slab);
        self.smooth_box(world, writable, rng, b, 5, 1, 7, 7, 1, 8, false);
        self.box_(world, writable, 5, 1, 9, 7, 1, 9, b.smooth_stone_slab);
        self.box_(world, writable, 5, 2, 7, 7, 2, 7, b.smooth_stone_slab);
        self.box_(world, writable, 4, 5, 7, 4, 5, 9, b.smooth_stone_slab);
        self.box_(world, writable, 8, 5, 7, 8, 5, 9, b.smooth_stone_slab);
        self.box_(
            world,
            writable,
            5,
            5,
            7,
            7,
            5,
            9,
            b.smooth_stone_slab_double,
        );
        self.place(b.torch_south, world, writable, 6, 5, 6);
    }

    /// `ChestCorridor.postProcess`.
    fn post_chest_corridor(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 4, 4, 6, true);
        self.small_door(world, writable, self.entry_door, 1, 1, 0, b);
        self.small_door(world, writable, SmallDoor::Opening, 1, 1, 6, b);
        self.box_(world, writable, 3, 1, 2, 3, 1, 4, b.stone_bricks);
        for (y, z) in [(1, 1), (1, 5), (2, 2), (2, 4)] {
            self.place(b.stone_brick_slab, world, writable, 3, y, z);
        }
        for i in 2..=4 {
            self.place(b.stone_brick_slab, world, writable, 2, 1, i);
        }
        if !self.has_chest {
            let pos = self.base.world_pos(3, 2, 3);
            if writable.is_inside(pos.0, pos.1, pos.2) {
                self.has_chest = true;
                self.create_chest(world, writable, rng, 3, 2, 3, "chests/stronghold_corridor");
            }
        }
    }

    /// `Library.postProcess` (version simplifiée du mobilier haut).
    fn post_library(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        let height = if self.is_tall { 11 } else { 6 };
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 13, height - 1, 14, true);
        self.small_door(world, writable, self.entry_door, 4, 1, 0, b);
        // `generateMaybeBox(0.07, cobweb)`.
        for y in 1..=4 {
            for x in 2..=11 {
                for z in 1..=13 {
                    if rng.next_float() <= 0.07 {
                        self.place(b.cobweb, world, writable, x, y, z);
                    }
                }
            }
        }
        for l in 1..=13 {
            let pillar = (l - 1) % 4 == 0;
            let state = if pillar { b.oak_planks } else { b.bookshelf };
            self.box_(world, writable, 1, 1, l, 1, 4, l, state);
            self.box_(world, writable, 12, 1, l, 12, 4, l, state);
            if pillar {
                self.place(b.torch_east, world, writable, 2, 3, l);
                self.place(b.torch_west, world, writable, 11, 3, l);
            }
            if self.is_tall {
                self.box_(world, writable, 1, 6, l, 1, 9, l, state);
                self.box_(world, writable, 12, 6, l, 12, 9, l, state);
            }
        }
        for l in (3..12).step_by(2) {
            for (x1, x2) in [(3, 4), (6, 7), (9, 10)] {
                self.box_(world, writable, x1, 1, l, x2, 3, l, b.bookshelf);
            }
        }
        if self.is_tall {
            self.box_(world, writable, 1, 5, 1, 3, 5, 13, b.oak_planks);
            self.box_(world, writable, 10, 5, 1, 12, 5, 13, b.oak_planks);
            self.box_(world, writable, 4, 5, 1, 9, 5, 2, b.oak_planks);
            self.box_(world, writable, 4, 5, 12, 9, 5, 13, b.oak_planks);
        }
        self.create_chest(world, writable, rng, 3, 3, 5, "chests/stronghold_library");
        if self.is_tall {
            self.place(b.cave_air, world, writable, 12, 9, 1);
            self.create_chest(world, writable, rng, 12, 8, 1, "chests/stronghold_library");
        }
    }

    /// `PortalRoom.postProcess`.
    fn post_portal_room(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        self.smooth_box(world, writable, rng, b, 0, 0, 0, 10, 7, 15, false);
        self.small_door(world, writable, SmallDoor::Grates, 4, 1, 0, b);
        self.smooth_box(world, writable, rng, b, 1, 6, 1, 1, 6, 14, false);
        self.smooth_box(world, writable, rng, b, 9, 6, 1, 9, 6, 14, false);
        self.smooth_box(world, writable, rng, b, 2, 6, 1, 8, 6, 2, false);
        self.smooth_box(world, writable, rng, b, 2, 6, 14, 8, 6, 14, false);
        self.smooth_box(world, writable, rng, b, 1, 1, 1, 2, 1, 4, false);
        self.smooth_box(world, writable, rng, b, 8, 1, 1, 9, 1, 4, false);
        self.box_(world, writable, 1, 1, 1, 1, 1, 3, b.lava);
        self.box_(world, writable, 9, 1, 1, 9, 1, 3, b.lava);
        self.smooth_box(world, writable, rng, b, 3, 1, 8, 7, 1, 12, false);
        self.box_(world, writable, 4, 1, 9, 6, 1, 11, b.lava);
        for j in (3..14).step_by(2) {
            self.box_(world, writable, 0, 3, j, 0, 4, j, b.iron_bars_w);
            self.box_(world, writable, 10, 3, j, 10, 4, j, b.iron_bars_w);
        }
        for i in (2..9).step_by(2) {
            self.box_(world, writable, i, 3, 15, i, 4, 15, b.iron_bars_e);
        }
        self.smooth_box(world, writable, rng, b, 4, 1, 5, 6, 1, 7, false);
        self.smooth_box(world, writable, rng, b, 4, 2, 6, 6, 2, 7, false);
        self.smooth_box(world, writable, rng, b, 4, 3, 7, 6, 3, 7, false);
        for k in 4..=6 {
            self.place(b.stone_brick_stairs_north, world, writable, k, 1, 4);
            self.place(b.stone_brick_stairs_north, world, writable, k, 2, 5);
            self.place(b.stone_brick_stairs_north, world, writable, k, 3, 6);
        }
        let mut eyes = [false; 12];
        let mut all = true;
        for eye in &mut eyes {
            *eye = rng.next_float() > 0.9;
            all &= *eye;
        }
        let frame = |facing: &str, eye: bool| {
            state_with(
                b.end_portal_frame_block,
                &[
                    ("facing", facing),
                    ("eye", if eye { "true" } else { "false" }),
                ],
            )
            .unwrap_or(b.end_portal_frame)
        };
        self.place(frame("north", eyes[0]), world, writable, 4, 3, 8);
        self.place(frame("north", eyes[1]), world, writable, 5, 3, 8);
        self.place(frame("north", eyes[2]), world, writable, 6, 3, 8);
        self.place(frame("south", eyes[3]), world, writable, 4, 3, 12);
        self.place(frame("south", eyes[4]), world, writable, 5, 3, 12);
        self.place(frame("south", eyes[5]), world, writable, 6, 3, 12);
        self.place(frame("east", eyes[6]), world, writable, 3, 3, 9);
        self.place(frame("east", eyes[7]), world, writable, 3, 3, 10);
        self.place(frame("east", eyes[8]), world, writable, 3, 3, 11);
        self.place(frame("west", eyes[9]), world, writable, 7, 3, 9);
        self.place(frame("west", eyes[10]), world, writable, 7, 3, 10);
        self.place(frame("west", eyes[11]), world, writable, 7, 3, 11);
        if all {
            for y in [3] {
                for z in 9..=11 {
                    for x in 4..=6 {
                        self.place(b.end_portal, world, writable, x, y, z);
                    }
                }
            }
        }
        if !self.has_spawner {
            let pos = self.base.world_pos(5, 3, 6);
            if writable.is_inside(pos.0, pos.1, pos.2) {
                self.has_spawner = true;
                world.set_state(pos.0, pos.1, pos.2, b.spawner);
                // `SpawnerBlockEntity.setEntityId(SILVERFISH, random)`.
                crate::world::block_entity::spawner::set_entity(
                    pos,
                    crate::entity::registry::MobKind::Silverfish,
                );
            }
        }
    }

    /// `FillerCorridor.postProcess`.
    fn post_filler_corridor(
        &mut self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        b: &Blocks,
    ) {
        for i in 0..self.steps {
            for x in 0..=4 {
                self.place(b.stone_bricks, world, writable, x, 0, i);
                self.place(b.stone_bricks, world, writable, x, 4, i);
            }
            for y in 1..=3 {
                self.place(b.stone_bricks, world, writable, 0, y, i);
                self.place(b.cave_air, world, writable, 1, y, i);
                self.place(b.cave_air, world, writable, 2, y, i);
                self.place(b.cave_air, world, writable, 3, y, i);
                self.place(b.stone_bricks, world, writable, 4, y, i);
            }
        }
    }
}

struct Blocks {
    stone_bricks: u16,
    cracked_stone_bricks: u16,
    mossy_stone_bricks: u16,
    infested_stone_bricks: u16,
    stone_brick_slab: u16,
    smooth_stone_slab: u16,
    smooth_stone_slab_double: u16,
    stone_brick_stairs_north: u16,
    cobblestone_stairs_south: u16,
    cobblestone: u16,
    cave_air: u16,
    water: u16,
    lava: u16,
    oak_planks: u16,
    bookshelf: u16,
    cobweb: u16,
    chest: u16,
    spawner: u16,
    end_portal: u16,
    end_portal_frame: u16,
    end_portal_frame_block: u16,
    torch: u16,
    torch_north: u16,
    torch_south: u16,
    torch_east: u16,
    torch_west: u16,
    ladder_west: u16,
    oak_door: u16,
    oak_door_upper: u16,
    iron_door: u16,
    iron_door_upper: u16,
    iron_door_west: u16,
    iron_door_west_upper: u16,
    iron_bars_w: u16,
    iron_bars_e: u16,
    iron_bars_ew: u16,
    iron_bars_we: u16,
    button_north: u16,
    button_south: u16,
}

fn blocks() -> Blocks {
    let id = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or(0);
    let st = |n: &str| default_state(id(n));
    let prop = |n: &str, p: &[(&str, &str)]| state_with(id(n), p).unwrap_or_else(|| st(n));
    Blocks {
        stone_bricks: st("stone_bricks"),
        cracked_stone_bricks: st("cracked_stone_bricks"),
        mossy_stone_bricks: st("mossy_stone_bricks"),
        infested_stone_bricks: st("infested_stone_bricks"),
        stone_brick_slab: st("stone_brick_slab"),
        smooth_stone_slab: st("smooth_stone_slab"),
        smooth_stone_slab_double: prop("smooth_stone_slab", &[("type", "double")]),
        stone_brick_stairs_north: prop("stone_brick_stairs", &[("facing", "north")]),
        cobblestone_stairs_south: prop("cobblestone_stairs", &[("facing", "south")]),
        cobblestone: st("cobblestone"),
        cave_air: st("cave_air"),
        water: st("water"),
        lava: st("lava"),
        oak_planks: st("oak_planks"),
        bookshelf: st("bookshelf"),
        cobweb: st("cobweb"),
        chest: id("chest"),
        spawner: st("spawner"),
        end_portal: st("end_portal"),
        end_portal_frame: st("end_portal_frame"),
        end_portal_frame_block: id("end_portal_frame"),
        torch: st("torch"),
        torch_north: prop("wall_torch", &[("facing", "north")]),
        torch_south: prop("wall_torch", &[("facing", "south")]),
        torch_east: prop("wall_torch", &[("facing", "east")]),
        torch_west: prop("wall_torch", &[("facing", "west")]),
        ladder_west: prop("ladder", &[("facing", "west")]),
        oak_door: prop("oak_door", &[("facing", "north"), ("half", "lower")]),
        oak_door_upper: prop("oak_door", &[("facing", "north"), ("half", "upper")]),
        iron_door: prop("iron_door", &[("facing", "north"), ("half", "lower")]),
        iron_door_upper: prop("iron_door", &[("facing", "north"), ("half", "upper")]),
        iron_door_west: prop("iron_door", &[("facing", "west"), ("half", "lower")]),
        iron_door_west_upper: prop("iron_door", &[("facing", "west"), ("half", "upper")]),
        iron_bars_w: prop("iron_bars", &[("west", "true")]),
        iron_bars_e: prop("iron_bars", &[("east", "true")]),
        iron_bars_ew: prop("iron_bars", &[("east", "true"), ("west", "true")]),
        iron_bars_we: prop(
            "iron_bars",
            &[
                ("west", "true"),
                ("east", "true"),
                ("north", "true"),
                ("south", "true"),
            ],
        ),
        button_north: prop("stone_button", &[("facing", "north")]),
        button_south: prop("stone_button", &[("facing", "south")]),
    }
}

#[derive(Clone)]
struct PieceWeight {
    id: usize,
    kind: Kind,
    weight: i32,
    place_count: i32,
    max_place: i32,
    min_depth: i32,
}

impl PieceWeight {
    fn do_place(&self, depth: i32) -> bool {
        (self.max_place == 0 || self.place_count < self.max_place) && depth > self.min_depth
    }

    fn is_valid(&self) -> bool {
        self.max_place == 0 || self.place_count < self.max_place
    }
}

struct Builder {
    pieces: Vec<StrongholdPiece>,
    weights: Vec<PieceWeight>,
    previous: Option<usize>,
    imposed: Option<Kind>,
    pending: Vec<usize>,
    next_id: usize,
    portal_room: Option<usize>,
}

impl Builder {
    fn new() -> Self {
        // `STRONGHOLD_PIECE_WEIGHTS` ; `min_depth` = 4 pour Library (doPlace
        // exige depth > 4) et 5 pour PortalRoom (depth > 5).
        let weights = [
            (Kind::Straight, 40, 0, 0),
            (Kind::PrisonHall, 5, 5, 0),
            (Kind::LeftTurn, 20, 0, 0),
            (Kind::RightTurn, 20, 0, 0),
            (Kind::RoomCrossing, 10, 6, 0),
            (Kind::StraightStairsDown, 5, 5, 0),
            (Kind::StairsDown, 5, 5, 0),
            (Kind::FiveCrossing, 5, 4, 0),
            (Kind::ChestCorridor, 5, 4, 0),
            (Kind::Library, 10, 2, 4),
            (Kind::PortalRoom, 20, 1, 5),
        ];
        let mut b = Self {
            pieces: Vec::new(),
            weights: Vec::new(),
            previous: None,
            imposed: None,
            pending: Vec::new(),
            next_id: 0,
            portal_room: None,
        };
        for (kind, weight, max_place, min_depth) in weights {
            b.weights.push(PieceWeight {
                id: b.next_id,
                kind,
                weight,
                place_count: 0,
                max_place,
                min_depth,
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

    fn find_collision(&self, bbox: &BoundingBox) -> Option<&StrongholdPiece> {
        self.pieces
            .iter()
            .find(|p| p.base.bounding_box.intersects(bbox))
    }

    fn start(&mut self, rng: &mut Rng, x: i32, z: i32) -> usize {
        let dir = random_horizontal_direction(rng);
        let bbox = PieceBase::make_bounding_box(x, MAGIC_START_Y, z, dir, 5, 11, 5);
        let mut base = PieceBase::new(0, bbox);
        base.set_orientation(Some(dir));
        self.pieces.push(StrongholdPiece {
            base,
            kind: Kind::Start,
            entry_door: SmallDoor::Opening,
            has_chest: false,
            has_spawner: false,
            is_tall: false,
            room_type: 0,
            left_low: false,
            left_high: false,
            right_low: false,
            right_high: false,
            is_source: true,
            steps: 0,
            left_child: false,
            right_child: false,
        });
        0
    }

    fn add_child(&mut self, idx: usize, rng: &mut Rng) {
        let kind = self.pieces[idx].kind;
        match kind {
            Kind::Start | Kind::StairsDown => {
                if self.pieces[idx].is_source {
                    self.imposed = Some(Kind::FiveCrossing);
                }
                self.child_forward(idx, rng, 1, 1);
            }
            Kind::Straight => {
                self.child_forward(idx, rng, 1, 1);
                if self.pieces[idx].left_child {
                    self.child_left(idx, rng, 1, 2);
                }
                if self.pieces[idx].right_child {
                    self.child_right(idx, rng, 1, 2);
                }
            }
            Kind::PrisonHall | Kind::ChestCorridor | Kind::StraightStairsDown => {
                self.child_forward(idx, rng, 1, 1);
                if kind == Kind::PrisonHall {
                    // Java `PrisonHall.addChildren` ne fait que l'avant.
                }
            }
            Kind::LeftTurn => {
                let dir = self.pieces[idx].base.orientation;
                if matches!(dir, Some(Dir::North | Dir::East)) {
                    self.child_left(idx, rng, 1, 1);
                } else {
                    self.child_right(idx, rng, 1, 1);
                }
            }
            Kind::RightTurn => {
                let dir = self.pieces[idx].base.orientation;
                if matches!(dir, Some(Dir::North | Dir::East)) {
                    self.child_right(idx, rng, 1, 1);
                } else {
                    self.child_left(idx, rng, 1, 1);
                }
            }
            Kind::RoomCrossing => {
                self.child_forward(idx, rng, 4, 1);
                self.child_left(idx, rng, 1, 4);
                self.child_right(idx, rng, 1, 4);
            }
            Kind::FiveCrossing => {
                let dir = self.pieces[idx].base.orientation;
                let (i, j) = if matches!(dir, Some(Dir::West | Dir::North)) {
                    (5, 3)
                } else {
                    (3, 5)
                };
                self.child_forward(idx, rng, 5, 1);
                if self.pieces[idx].left_low {
                    self.child_left(idx, rng, i, 1);
                }
                if self.pieces[idx].left_high {
                    self.child_left(idx, rng, j, 7);
                }
                if self.pieces[idx].right_low {
                    self.child_right(idx, rng, i, 1);
                }
                if self.pieces[idx].right_high {
                    self.child_right(idx, rng, j, 7);
                }
            }
            Kind::Library => {}
            Kind::PortalRoom => {
                self.portal_room = Some(idx);
            }
            Kind::FillerCorridor => {}
        }
    }

    fn child_forward(&mut self, idx: usize, rng: &mut Rng, dx: i32, dy: i32) {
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
            self.generate_and_add(x, y, z, dir, depth, rng);
        }
    }

    fn child_left(&mut self, idx: usize, rng: &mut Rng, dy: i32, dz: i32) {
        let base = &self.pieces[idx].base;
        let dir = base.orientation;
        let bb = base.bounding_box;
        let depth = base.gen_depth;
        if let Some(dir) = dir {
            let (x, y, z, nd) = match dir {
                Dir::North | Dir::South => (bb.min_x - 1, bb.min_y + dy, bb.min_z + dz, Dir::West),
                Dir::West | Dir::East => (bb.min_x + dz, bb.min_y + dy, bb.min_z - 1, Dir::North),
                _ => return,
            };
            self.generate_and_add(x, y, z, nd, depth, rng);
        }
    }

    fn child_right(&mut self, idx: usize, rng: &mut Rng, dy: i32, dz: i32) {
        let base = &self.pieces[idx].base;
        let dir = base.orientation;
        let bb = base.bounding_box;
        let depth = base.gen_depth;
        if let Some(dir) = dir {
            let (x, y, z, nd) = match dir {
                Dir::North | Dir::South => (bb.max_x + 1, bb.min_y + dy, bb.min_z + dz, Dir::East),
                Dir::West | Dir::East => (bb.min_x + dz, bb.min_y + dy, bb.max_z + 1, Dir::South),
                _ => return,
            };
            self.generate_and_add(x, y, z, nd, depth, rng);
        }
    }

    fn generate_and_add(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        depth: i32,
        rng: &mut Rng,
    ) -> Option<usize> {
        if depth > MAX_DEPTH {
            return None;
        }
        let sb = self.pieces[0].base.bounding_box;
        if (x - sb.min_x).abs() <= 112 && (z - sb.min_z).abs() <= 112 {
            let piece = self.generate_piece_from_small_door(x, y, z, dir, depth + 1, rng);
            if let Some(index) = piece {
                self.pending.push(index);
            }
            piece
        } else {
            None
        }
    }

    fn generate_piece_from_small_door(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        depth: i32,
        rng: &mut Rng,
    ) -> Option<usize> {
        let total = self.update_piece_weight();
        if total < 0 {
            return None;
        }
        if let Some(imposed) = self.imposed.take() {
            if let Some(index) = self.create_piece(imposed, x, y, z, dir, depth, rng) {
                return Some(index);
            }
        }
        let mut j = 0;
        while j < 5 {
            j += 1;
            let mut k = rng.next_int_bounded(total);
            let len = self.weights.len();
            for pos in 0..len {
                let weight = self.weights[pos].clone();
                k -= weight.weight;
                if k < 0 {
                    if !weight.do_place(depth) || self.previous == Some(weight.id) {
                        break;
                    }
                    if let Some(index) = self.create_piece(weight.kind, x, y, z, dir, depth, rng) {
                        self.previous = Some(weight.id);
                        if let Some(w) = self.weights.iter_mut().find(|w| w.id == weight.id) {
                            w.place_count += 1;
                        }
                        self.weights.retain(|w| w.is_valid());
                        return Some(index);
                    }
                }
            }
        }
        self.filler_corridor(x, y, z, dir, depth, rng)
    }

    fn update_piece_weight(&mut self) -> i32 {
        let mut flag = false;
        let mut total = 0;
        for w in &self.weights {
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
            Kind::Straight => (-1, -1, 0, 5, 5, 7),
            Kind::PrisonHall => (-1, -1, 0, 9, 5, 11),
            Kind::LeftTurn | Kind::RightTurn => (-1, -1, 0, 5, 5, 5),
            Kind::RoomCrossing => (-4, -1, 0, 11, 7, 11),
            Kind::StraightStairsDown => (-1, -7, 0, 5, 11, 8),
            Kind::StairsDown | Kind::Start => (-1, -7, 0, 5, 11, 5),
            Kind::FiveCrossing => (-4, -3, 0, 10, 9, 11),
            Kind::ChestCorridor => (-1, -1, 0, 5, 5, 7),
            Kind::Library => (-4, -1, 0, 14, 11, 15),
            Kind::PortalRoom => (-4, -1, 0, 11, 8, 16),
            Kind::FillerCorridor => (-1, -1, 0, 5, 5, 4),
        };
        let mut bbox = BoundingBox::orient_box(x, y, z, ox, oy, oz, sx, sy, sz, dir);
        if kind == Kind::Library && (bbox.min_y <= LOWEST_Y_POSITION || self.collides(&bbox)) {
            // `Library.createPiece` retente sans l'étage haut (HEIGHT=6).
            bbox = BoundingBox::orient_box(x, y, z, ox, oy, oz, 14, 6, 15, dir);
        }
        if bbox.min_y <= LOWEST_Y_POSITION || self.collides(&bbox) {
            return None;
        }
        let mut base = PieceBase::new(depth, bbox);
        base.set_orientation(Some(dir));
        let mut piece = StrongholdPiece {
            base,
            kind,
            entry_door: SmallDoor::Opening,
            has_chest: false,
            has_spawner: false,
            is_tall: bbox.y_span() > 6,
            room_type: 0,
            left_low: false,
            left_high: false,
            right_low: false,
            right_high: false,
            is_source: false,
            steps: 0,
            left_child: false,
            right_child: false,
        };
        match kind {
            Kind::Start | Kind::StairsDown => {}
            Kind::Straight => {
                piece.entry_door = random_small_door(rng);
                piece.left_child = rng.next_int_bounded(2) == 0;
                piece.right_child = rng.next_int_bounded(2) == 0;
            }
            Kind::PrisonHall
            | Kind::LeftTurn
            | Kind::RightTurn
            | Kind::StraightStairsDown
            | Kind::ChestCorridor
            | Kind::Library => piece.entry_door = random_small_door(rng),
            Kind::RoomCrossing => {
                piece.entry_door = random_small_door(rng);
                piece.room_type = rng.next_int_bounded(5);
            }
            Kind::FiveCrossing => {
                piece.entry_door = random_small_door(rng);
                piece.left_low = rng.next_boolean();
                piece.left_high = rng.next_boolean();
                piece.right_low = rng.next_boolean();
                piece.right_high = rng.next_int_bounded(3) > 0;
            }
            Kind::PortalRoom => {}
            Kind::FillerCorridor => {
                piece.steps = if matches!(dir, Dir::North | Dir::South) {
                    bbox.z_span()
                } else {
                    bbox.x_span()
                };
            }
        }
        self.pieces.push(piece);
        Some(self.pieces.len() - 1)
    }

    /// `FillerCorridor.findPieceBox` + construction.
    fn filler_corridor(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        depth: i32,
        _rng: &mut Rng,
    ) -> Option<usize> {
        let mut bbox = BoundingBox::orient_box(x, y, z, -1, -1, 0, 5, 5, 4, dir);
        let collision = self.find_collision(&bbox)?.base.bounding_box;
        if collision.min_y == bbox.min_y {
            for j in (1..=2).rev() {
                bbox = BoundingBox::orient_box(x, y, z, -1, -1, 0, 5, 5, j, dir);
                if !collision.intersects(&bbox) {
                    bbox = BoundingBox::orient_box(x, y, z, -1, -1, 0, 5, 5, j + 1, dir);
                    let steps = if matches!(dir, Dir::North | Dir::South) {
                        bbox.z_span()
                    } else {
                        bbox.x_span()
                    };
                    let mut base = PieceBase::new(depth, bbox);
                    base.set_orientation(Some(dir));
                    self.pieces.push(StrongholdPiece {
                        base,
                        kind: Kind::FillerCorridor,
                        entry_door: SmallDoor::Opening,
                        has_chest: false,
                        has_spawner: false,
                        is_tall: false,
                        room_type: 0,
                        left_low: false,
                        left_high: false,
                        right_low: false,
                        right_high: false,
                        is_source: false,
                        steps,
                        left_child: false,
                        right_child: false,
                    });
                    return Some(self.pieces.len() - 1);
                }
            }
        }
        None
    }

    fn move_below_sea_level(&mut self, sea_level: i32, min_y: i32, rng: &mut Rng, spread: i32) {
        let Some(overall) = BoundingBox::encapsulating(
            &self
                .pieces
                .iter()
                .map(|p| p.base.bounding_box)
                .collect::<Vec<_>>(),
        ) else {
            return;
        };
        let i = sea_level - spread;
        let mut j = overall.y_span() + min_y + 1;
        if j < i {
            let bound = i - j;
            if bound > 0 {
                j += rng.next_int_bounded(bound);
            }
        }
        let k = j - overall.max_y;
        for piece in &mut self.pieces {
            piece.base.bounding_box = piece.base.bounding_box.moved(0, k, 0);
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

/// `StrongholdStructure.findGenerationPoint` + `generatePieces`.
pub fn find_generation_point(ctx: &mut GenContext) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let cx = ctx.chunk.0;
    let cz = ctx.chunk.1;
    let x = cx * 16 + 2;
    let z = cz * 16 + 2;
    let stub = (ctx.min_block_x(), 0, ctx.min_block_z());
    let sea_level = ctx.gen.gen_settings.sea_level;
    let min_y = ctx.gen.settings.min_y;
    // Java boucle jusqu'à obtenir une `PortalRoom` ; on borne à 100 essais
    // (les re-tirages sont déterministes et la salle apparaît en pratique).
    for i in 0..100 {
        ctx.random
            .set_large_feature_seed(ctx.seed + i as i64, cx, cz);
        let mut builder = Builder::new();
        let start = builder.start(&mut ctx.random, x, z);
        builder.add_child(start, &mut ctx.random);
        while !builder.pending.is_empty() {
            let j = ctx.random.next_int_bounded(builder.pending.len() as i32) as usize;
            let child = builder.pending.remove(j);
            builder.add_child(child, &mut ctx.random);
        }
        builder.move_below_sea_level(sea_level, min_y, &mut ctx.random, 10);
        if !builder.pieces.is_empty() && builder.portal_room.is_some() {
            let pieces = builder.pieces.into_iter().map(Piece::Stronghold).collect();
            return Some((stub, pieces));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piece_weights_match_java() {
        let b = Builder::new();
        let weights: Vec<(Kind, i32, i32, i32)> = b
            .weights
            .iter()
            .map(|w| (w.kind, w.weight, w.max_place, w.min_depth))
            .collect();
        assert_eq!(
            weights,
            vec![
                (Kind::Straight, 40, 0, 0),
                (Kind::PrisonHall, 5, 5, 0),
                (Kind::LeftTurn, 20, 0, 0),
                (Kind::RightTurn, 20, 0, 0),
                (Kind::RoomCrossing, 10, 6, 0),
                (Kind::StraightStairsDown, 5, 5, 0),
                (Kind::StairsDown, 5, 5, 0),
                (Kind::FiveCrossing, 5, 4, 0),
                (Kind::ChestCorridor, 5, 4, 0),
                (Kind::Library, 10, 2, 4),
                (Kind::PortalRoom, 20, 1, 5),
            ]
        );
    }

    #[test]
    fn portal_room_size_matches_java() {
        // `PortalRoom.createPiece` : orientBox(-4, -1, 0, 11, 8, 16).
        let bbox = BoundingBox::orient_box(0, 64, 0, -4, -1, 0, 11, 8, 16, Dir::South);
        assert_eq!(bbox.x_span(), 11);
        assert_eq!(bbox.y_span(), 8);
        assert_eq!(bbox.z_span(), 16);
    }
}
