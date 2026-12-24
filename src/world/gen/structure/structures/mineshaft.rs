//! `MineshaftStructure` + `MineshaftPieces` (port de
//! `structures/Mineshaft*.java`) : salles, corridors (rails, toiles, coffres,
//! piliers, chaînes), croisements et escaliers — tout en bois de chêne
//! (`normal`) ou de chêne noir (`mesa`).
//!
//! Fidélité : les générateurs de pièces (`createRandomShaftPiece`,
//! `generateAndAddPiece`, `addChildren` de chaque type), `moveBelowSeaLevel` et
//! l'ajustement mesa sont portés tels quels (mêmes tirages). `createChest` pose
//! le rail (`nextBoolean`) puis un **wagonnet de butin** `MinecartChest`
//! (`LootTable` `chests/abandoned_mineshaft` + `LootTableSeed` `nextLong`),
//! collecté par le `StructureWorld` → chunks → `App::spawn_pending_structure_entities`.
//! Différences documentées : les tests de forme (`isFaceSturdy`,
//! `canSupportCenter`) sont approximés par « bloc plein », et
//! `isInInvalidLocation` lit la région du chunk courant (blocs/fluides).

use crate::world::block::{block_of_state, default_state, state_with};
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::chunk_gen::HeightmapKind;
use crate::world::gen::rng::{random_between_inclusive, Rng};
use crate::world::gen::structure::bounding::BoundingBox;
use crate::world::gen::structure::piece::{
    is_replaceable_by_structures, PieceBase, StructureWorld,
};
use crate::world::gen::structure::GenContext;

use super::Piece;

const MAX_DEPTH: i32 = 8;
const MAX_PILLAR_HEIGHT: i32 = 20;
const MAX_CHAIN_HEIGHT: i32 = 50;

/// `MineshaftStructure.Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MineshaftType {
    Normal,
    Mesa,
}

impl MineshaftType {
    fn wood_state(self) -> u16 {
        default_state(block_id(match self {
            MineshaftType::Normal => "oak_log",
            MineshaftType::Mesa => "dark_oak_log",
        }))
    }

    fn planks_state(self) -> u16 {
        default_state(block_id(match self {
            MineshaftType::Normal => "oak_planks",
            MineshaftType::Mesa => "dark_oak_planks",
        }))
    }

    fn fence_state(self) -> u16 {
        default_state(block_id(match self {
            MineshaftType::Normal => "oak_fence",
            MineshaftType::Mesa => "dark_oak_fence",
        }))
    }
}

fn cave_air() -> u16 {
    default_state(block_id("cave_air"))
}

fn block_id(name: &str) -> u16 {
    crate::minecraft_data::id_by_name(name).unwrap_or(0)
}

/// Une pièce de mineshaft (`MineShaftRoom`/`Corridor`/`Crossing`/`Stairs`).
pub enum MineshaftPiece {
    Room(MineShaftRoom),
    Corridor(MineShaftCorridor),
    Crossing(MineShaftCrossing),
    Stairs(MineShaftStairs),
}

impl Clone for MineshaftPiece {
    fn clone(&self) -> Self {
        match self {
            MineshaftPiece::Room(p) => MineshaftPiece::Room(p.clone()),
            MineshaftPiece::Corridor(p) => MineshaftPiece::Corridor(p.clone()),
            MineshaftPiece::Crossing(p) => MineshaftPiece::Crossing(p.clone()),
            MineshaftPiece::Stairs(p) => MineshaftPiece::Stairs(p.clone()),
        }
    }
}

impl MineshaftPiece {
    pub fn base(&self) -> &PieceBase {
        match self {
            MineshaftPiece::Room(p) => &p.base,
            MineshaftPiece::Corridor(p) => &p.base,
            MineshaftPiece::Crossing(p) => &p.base,
            MineshaftPiece::Stairs(p) => &p.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        match self {
            MineshaftPiece::Room(p) => &mut p.base,
            MineshaftPiece::Corridor(p) => &mut p.base,
            MineshaftPiece::Crossing(p) => &mut p.base,
            MineshaftPiece::Stairs(p) => &mut p.base,
        }
    }

    /// `StructurePiece.move` (la salle déplace aussi ses entrées d'enfants).
    pub fn move_by(&mut self, dx: i32, dy: i32, dz: i32) {
        let base = self.base_mut();
        base.bounding_box = base.bounding_box.moved(dx, dy, dz);
        if let MineshaftPiece::Room(room) = self {
            for entrance in room.child_entrance_boxes.iter_mut() {
                *entrance = entrance.moved(dx, dy, dz);
            }
        }
    }

    /// Identifiant de pièce Java (`StructurePieceType` 1.20.1, minuscules).
    pub fn java_id(&self) -> &'static str {
        match self {
            MineshaftPiece::Room(_) => "minecraft:msroom",
            MineshaftPiece::Corridor(_) => "minecraft:mscorridor",
            MineshaftPiece::Crossing(_) => "minecraft:mscrossing",
            MineshaftPiece::Stairs(_) => "minecraft:msstairs",
        }
    }

    /// NBT Java de la pièce : `MST` (type de mineshaft) puis les champs de la
    /// variante (`MineShaftPieces.MineShaftPiece.addAdditionalSaveData`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::{
            java_orientation_index, java_piece_nbt, nbt_bool,
        };
        use mc_anvil::nbt::Tag;
        let mut fields: Vec<(&'static str, Tag)> = Vec::new();
        let base = self.base();
        match self {
            MineshaftPiece::Room(room) => {
                fields.push((
                    "MST",
                    Tag::Int(match room.ms_type {
                        MineshaftType::Normal => 0,
                        MineshaftType::Mesa => 1,
                    }),
                ));
                let entrances: Vec<Tag> = room
                    .child_entrance_boxes
                    .iter()
                    .map(|b| {
                        Tag::IntArray(vec![b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z])
                    })
                    .collect();
                fields.push((
                    "Entrances",
                    Tag::List {
                        elem_type: 11, // IntArray
                        items: entrances,
                    },
                ));
            }
            MineshaftPiece::Corridor(corridor) => {
                fields.push((
                    "MST",
                    Tag::Int(match corridor.ms_type {
                        MineshaftType::Normal => 0,
                        MineshaftType::Mesa => 1,
                    }),
                ));
                fields.push(("hr", nbt_bool(corridor.has_rails)));
                fields.push(("sc", nbt_bool(corridor.spider_corridor)));
                fields.push(("hps", nbt_bool(corridor.has_placed_spider)));
                fields.push(("Num", Tag::Int(corridor.num_sections)));
            }
            MineshaftPiece::Crossing(crossing) => {
                fields.push((
                    "MST",
                    Tag::Int(match crossing.ms_type {
                        MineshaftType::Normal => 0,
                        MineshaftType::Mesa => 1,
                    }),
                ));
                fields.push(("tf", nbt_bool(crossing.is_two_floored)));
                // Repli sur SOUTH (0) si la pièce n'a pas d'orientation : `D`
                // est toujours un `Direction` non nul dans `MineShaftCrossing`.
                fields.push((
                    "D",
                    Tag::Int(java_orientation_index(crossing.direction).max(0)),
                ));
            }
            MineshaftPiece::Stairs(stairs) => {
                fields.push((
                    "MST",
                    Tag::Int(match stairs.ms_type {
                        MineshaftType::Normal => 0,
                        MineshaftType::Mesa => 1,
                    }),
                ));
            }
        }
        java_piece_nbt(self.java_id(), base, fields)
    }

    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        _chunk_center: (i32, i32, i32),
    ) {
        match self {
            MineshaftPiece::Room(p) => p.post_process(world, rng, writable),
            MineshaftPiece::Corridor(p) => p.post_process(world, rng, writable),
            MineshaftPiece::Crossing(p) => p.post_process(world, rng, writable),
            MineshaftPiece::Stairs(p) => p.post_process(world, rng, writable),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Génération (`createRandomShaftPiece` / `generateAndAddPiece`)
// ─────────────────────────────────────────────────────────────────────────────

/// `StructurePieceAccessor.findCollisionPiece`.
fn find_collision_piece(pieces: &[MineshaftPiece], bbox: &BoundingBox) -> bool {
    pieces
        .iter()
        .any(|p| p.base().bounding_box.intersects(bbox))
}

/// `MineshaftPieces.createRandomShaftPiece`.
fn create_random_shaft_piece(
    pieces: &[MineshaftPiece],
    rng: &mut Rng,
    x: i32,
    y: i32,
    z: i32,
    dir: Option<Dir>,
    depth: i32,
    ms_type: MineshaftType,
) -> Option<MineshaftPiece> {
    let i = rng.next_int_bounded(100);
    if i >= 80 {
        if let Some(boundingbox) = MineShaftCrossing::find_crossing(pieces, rng, x, y, z, dir) {
            return Some(MineshaftPiece::Crossing(MineShaftCrossing::new(
                depth,
                boundingbox,
                dir,
                ms_type,
            )));
        }
    } else if i >= 70 {
        if let Some(boundingbox) = MineShaftStairs::find_stairs(pieces, x, y, z, dir) {
            return Some(MineshaftPiece::Stairs(MineShaftStairs::new(
                depth,
                boundingbox,
                dir,
                ms_type,
            )));
        }
    } else if let Some(boundingbox) =
        MineShaftCorridor::find_corridor_size(pieces, rng, x, y, z, dir)
    {
        return Some(MineshaftPiece::Corridor(MineShaftCorridor::new(
            depth,
            rng,
            boundingbox,
            dir,
            ms_type,
        )));
    }
    None
}

/// Données d'une pièce nécessaires à `addChildren` (évite les emprunts
/// conflictuels pendant que la liste grandit).
#[derive(Clone, Copy)]
struct PieceData {
    bbox: BoundingBox,
    orientation: Option<Dir>,
    gen_depth: i32,
    ms_type: MineshaftType,
    crossing_direction: Option<Dir>,
    crossing_two_floored: bool,
    corridor_num_sections: i32,
    corridor_has_rails: bool,
    corridor_spider: bool,
}

impl PieceData {
    fn of(piece: &MineshaftPiece) -> Self {
        match piece {
            MineshaftPiece::Room(p) => Self {
                bbox: p.base.bounding_box,
                orientation: p.base.orientation,
                gen_depth: p.base.gen_depth,
                ms_type: p.ms_type,
                crossing_direction: None,
                crossing_two_floored: false,
                corridor_num_sections: 0,
                corridor_has_rails: false,
                corridor_spider: false,
            },
            MineshaftPiece::Corridor(p) => Self {
                bbox: p.base.bounding_box,
                orientation: p.base.orientation,
                gen_depth: p.base.gen_depth,
                ms_type: p.ms_type,
                crossing_direction: None,
                crossing_two_floored: false,
                corridor_num_sections: p.num_sections,
                corridor_has_rails: p.has_rails,
                corridor_spider: p.spider_corridor,
            },
            MineshaftPiece::Crossing(p) => Self {
                bbox: p.base.bounding_box,
                orientation: p.base.orientation,
                gen_depth: p.base.gen_depth,
                ms_type: p.ms_type,
                crossing_direction: p.direction,
                crossing_two_floored: p.is_two_floored,
                corridor_num_sections: 0,
                corridor_has_rails: false,
                corridor_spider: false,
            },
            MineshaftPiece::Stairs(p) => Self {
                bbox: p.base.bounding_box,
                orientation: p.base.orientation,
                gen_depth: p.base.gen_depth,
                ms_type: p.ms_type,
                crossing_direction: None,
                crossing_two_floored: false,
                corridor_num_sections: 0,
                corridor_has_rails: false,
                corridor_spider: false,
            },
        }
    }
}

/// `MineshaftPieces.generateAndAddPiece` (renvoie `true` si ajouté).
#[allow(clippy::too_many_arguments)]
fn generate_and_add_piece(
    pieces: &mut Vec<MineshaftPiece>,
    rng: &mut Rng,
    parent_bbox: BoundingBox,
    x: i32,
    y: i32,
    z: i32,
    dir: Option<Dir>,
    depth: i32,
    ms_type: MineshaftType,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    if (x - parent_bbox.min_x).abs() > 80 || (z - parent_bbox.min_z).abs() > 80 {
        return false;
    }
    let Some(piece) = create_random_shaft_piece(pieces, rng, x, y, z, dir, depth + 1, ms_type)
    else {
        return false;
    };
    pieces.push(piece);
    let index = pieces.len() - 1;
    let data = PieceData::of(&pieces[index]);
    match &pieces[index] {
        MineshaftPiece::Room(_) => {}
        MineshaftPiece::Corridor(_) => corridor_add_children(&data, pieces, rng),
        MineshaftPiece::Crossing(_) => crossing_add_children(&data, pieces, rng),
        MineshaftPiece::Stairs(_) => stairs_add_children(&data, pieces, rng),
    }
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// Salle (`MineShaftRoom`)
// ─────────────────────────────────────────────────────────────────────────────

pub struct MineShaftRoom {
    base: PieceBase,
    ms_type: MineshaftType,
    child_entrance_boxes: Vec<BoundingBox>,
}

impl Clone for MineShaftRoom {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            ms_type: self.ms_type,
            child_entrance_boxes: self.child_entrance_boxes.clone(),
        }
    }
}

impl MineShaftRoom {
    /// `MineShaftRoom(int, RandomSource, x, z, type)`.
    pub fn new(depth: i32, rng: &mut Rng, x: i32, z: i32, ms_type: MineshaftType) -> Self {
        let max_x = x + 7 + rng.next_int_bounded(6);
        let max_y = 54 + rng.next_int_bounded(6);
        let max_z = z + 7 + rng.next_int_bounded(6);
        Self {
            base: PieceBase::new(depth, BoundingBox::new(x, 50, z, max_x, max_y, max_z)),
            ms_type,
            child_entrance_boxes: Vec::new(),
        }
    }

    /// `MineShaftRoom.postProcess`.
    fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        _rng: &mut Rng,
        writable: &mut BoundingBox,
    ) {
        if mineshaft_invalid_location(&self.base, world, writable) {
            return;
        }
        let bbox = self.base.bounding_box;
        let air = cave_air();
        self.base.generate_box(
            world,
            writable,
            bbox.min_x,
            bbox.min_y + 1,
            bbox.min_z,
            bbox.max_x,
            (bbox.min_y + 3).min(bbox.max_y),
            bbox.max_z,
            air,
            air,
            false,
        );
        for entrance in &self.child_entrance_boxes {
            self.base.generate_box(
                world,
                writable,
                entrance.min_x,
                entrance.max_y - 2,
                entrance.min_z,
                entrance.max_x,
                entrance.max_y,
                entrance.max_z,
                air,
                air,
                false,
            );
        }
        self.base.generate_upper_half_sphere(
            world,
            writable,
            bbox.min_x,
            bbox.min_y + 4,
            bbox.min_z,
            bbox.max_x,
            bbox.max_y,
            bbox.max_z,
            air,
            false,
        );
    }
}

/// `MineShaftRoom.addChildren` (la salle reste dans la liste pendant la
/// génération, comme Java : les collisions la voient).
fn room_add_children(
    bbox: BoundingBox,
    ms_type: MineshaftType,
    gen_depth: i32,
    pieces: &mut Vec<MineshaftPiece>,
    rng: &mut Rng,
) -> Vec<BoundingBox> {
    let j = (bbox.y_span() - 3 - 1).max(1);
    let mut entrances: Vec<BoundingBox> = Vec::new();
    // Nord.
    let mut k = 0;
    while k < bbox.x_span() {
        k += rng.next_int_bounded(bbox.x_span());
        if k + 3 > bbox.x_span() {
            break;
        }
        let y = bbox.min_y + rng.next_int_bounded(j) + 1;
        let before = pieces.len();
        generate_and_add_piece(
            pieces,
            rng,
            bbox,
            bbox.min_x + k,
            y,
            bbox.min_z - 1,
            Some(Dir::North),
            gen_depth,
            ms_type,
        );
        if pieces.len() > before {
            let child = pieces.last().unwrap().base().bounding_box;
            entrances.push(BoundingBox::new(
                child.min_x,
                child.min_y,
                bbox.min_z,
                child.max_x,
                child.max_y,
                bbox.min_z + 1,
            ));
        }
        k += 4;
    }
    // Sud.
    let mut k = 0;
    while k < bbox.x_span() {
        k += rng.next_int_bounded(bbox.x_span());
        if k + 3 > bbox.x_span() {
            break;
        }
        let y = bbox.min_y + rng.next_int_bounded(j) + 1;
        let before = pieces.len();
        generate_and_add_piece(
            pieces,
            rng,
            bbox,
            bbox.min_x + k,
            y,
            bbox.max_z + 1,
            Some(Dir::South),
            gen_depth,
            ms_type,
        );
        if pieces.len() > before {
            let child = pieces.last().unwrap().base().bounding_box;
            entrances.push(BoundingBox::new(
                child.min_x,
                child.min_y,
                bbox.max_z - 1,
                child.max_x,
                child.max_y,
                bbox.max_z,
            ));
        }
        k += 4;
    }
    // Ouest.
    let mut k = 0;
    while k < bbox.z_span() {
        k += rng.next_int_bounded(bbox.z_span());
        if k + 3 > bbox.z_span() {
            break;
        }
        let y = bbox.min_y + rng.next_int_bounded(j) + 1;
        let before = pieces.len();
        generate_and_add_piece(
            pieces,
            rng,
            bbox,
            bbox.min_x - 1,
            y,
            bbox.min_z + k,
            Some(Dir::West),
            gen_depth,
            ms_type,
        );
        if pieces.len() > before {
            let child = pieces.last().unwrap().base().bounding_box;
            entrances.push(BoundingBox::new(
                bbox.min_x,
                child.min_y,
                child.min_z,
                bbox.min_x + 1,
                child.max_y,
                child.max_z,
            ));
        }
        k += 4;
    }
    // Est.
    let mut k = 0;
    while k < bbox.z_span() {
        k += rng.next_int_bounded(bbox.z_span());
        if k + 3 > bbox.z_span() {
            break;
        }
        let y = bbox.min_y + rng.next_int_bounded(j) + 1;
        let before = pieces.len();
        generate_and_add_piece(
            pieces,
            rng,
            bbox,
            bbox.max_x + 1,
            y,
            bbox.min_z + k,
            Some(Dir::East),
            gen_depth,
            ms_type,
        );
        if pieces.len() > before {
            let child = pieces.last().unwrap().base().bounding_box;
            entrances.push(BoundingBox::new(
                bbox.max_x - 1,
                child.min_y,
                child.min_z,
                bbox.max_x,
                child.max_y,
                child.max_z,
            ));
        }
        k += 4;
    }
    entrances
}

// ─────────────────────────────────────────────────────────────────────────────
// Corridor (`MineShaftCorridor`)
// ─────────────────────────────────────────────────────────────────────────────

pub struct MineShaftCorridor {
    base: PieceBase,
    ms_type: MineshaftType,
    has_rails: bool,
    spider_corridor: bool,
    has_placed_spider: bool,
    num_sections: i32,
}

impl Clone for MineShaftCorridor {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            ms_type: self.ms_type,
            has_rails: self.has_rails,
            spider_corridor: self.spider_corridor,
            has_placed_spider: self.has_placed_spider,
            num_sections: self.num_sections,
        }
    }
}

impl MineShaftCorridor {
    /// `MineShaftCorridor(int, RandomSource, BoundingBox, Direction, Type)`.
    pub fn new(
        depth: i32,
        rng: &mut Rng,
        bbox: BoundingBox,
        dir: Option<Dir>,
        ms_type: MineshaftType,
    ) -> Self {
        let mut base = PieceBase::new(depth, bbox);
        base.set_orientation(dir);
        let has_rails = rng.next_int_bounded(3) == 0;
        let spider_corridor = !has_rails && rng.next_int_bounded(23) == 0;
        let num_sections = match dir {
            Some(Dir::North) | Some(Dir::South) => bbox.z_span() / 5,
            _ => bbox.x_span() / 5,
        };
        Self {
            base,
            ms_type,
            has_rails,
            spider_corridor,
            has_placed_spider: false,
            num_sections,
        }
    }

    /// `MineShaftCorridor.findCorridorSize`.
    fn find_corridor_size(
        pieces: &[MineshaftPiece],
        rng: &mut Rng,
        x: i32,
        y: i32,
        z: i32,
        dir: Option<Dir>,
    ) -> Option<BoundingBox> {
        let mut i = rng.next_int_bounded(3) + 2;
        while i > 0 {
            let j = i * 5;
            let bbox = match dir {
                Some(Dir::South) => BoundingBox::new(0, 0, 0, 2, 2, j - 1),
                Some(Dir::West) => BoundingBox::new(-(j - 1), 0, 0, 0, 2, 2),
                Some(Dir::East) => BoundingBox::new(0, 0, 0, j - 1, 2, 2),
                _ => BoundingBox::new(0, 0, -(j - 1), 2, 2, 0),
            }
            .moved(x, y, z);
            if !find_collision_piece(pieces, &bbox) {
                return Some(bbox);
            }
            i -= 1;
        }
        None
    }

    /// `MineShaftCorridor.postProcess`.
    fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
    ) {
        if mineshaft_invalid_location(&self.base, world, writable) {
            return;
        }
        let i1 = self.num_sections * 5 - 1;
        let planks = self.ms_type.planks_state();
        let air = cave_air();
        self.base
            .generate_box(world, writable, 0, 0, 0, 2, 1, i1, air, air, false);
        self.base.generate_maybe_box(
            world, writable, rng, 0.8, 0, 2, 0, 2, 2, i1, air, air, false, false,
        );
        if self.spider_corridor {
            let cobweb = default_state(block_id("cobweb"));
            self.base.generate_maybe_box(
                world, writable, rng, 0.6, 0, 0, 0, 2, 1, i1, cobweb, air, false, true,
            );
        }
        let mut j1 = 0;
        while j1 < self.num_sections {
            let k1 = 2 + j1 * 5;
            self.place_support(world, writable, rng, 0, 0, k1, 2, 2);
            self.maybe_place_cobweb(world, writable, rng, 0.1, 0, 2, k1 - 1);
            self.maybe_place_cobweb(world, writable, rng, 0.1, 2, 2, k1 - 1);
            self.maybe_place_cobweb(world, writable, rng, 0.1, 0, 2, k1 + 1);
            self.maybe_place_cobweb(world, writable, rng, 0.1, 2, 2, k1 + 1);
            self.maybe_place_cobweb(world, writable, rng, 0.05, 0, 2, k1 - 2);
            self.maybe_place_cobweb(world, writable, rng, 0.05, 2, 2, k1 - 2);
            self.maybe_place_cobweb(world, writable, rng, 0.05, 0, 2, k1 + 2);
            self.maybe_place_cobweb(world, writable, rng, 0.05, 2, 2, k1 + 2);
            if rng.next_int_bounded(100) == 0 {
                self.create_minecart_rail(world, writable, rng, 2, 0, k1 - 1);
            }
            if rng.next_int_bounded(100) == 0 {
                self.create_minecart_rail(world, writable, rng, 0, 0, k1 + 1);
            }
            if self.spider_corridor && !self.has_placed_spider {
                let i2 = k1 - 1 + rng.next_int_bounded(3);
                let pos = self.base.world_pos(1, 0, i2);
                if writable.is_inside(pos.0, pos.1, pos.2)
                    && self.base.is_interior(world, writable, 1, 0, i2)
                {
                    self.has_placed_spider = true;
                    let spawner = default_state(block_id("spawner"));
                    world.set_state(pos.0, pos.1, pos.2, spawner);
                    // `SpawnerBlockEntity.setEntityId(CAVE_SPIDER, random)` :
                    // l'entité du générateur, sans consommation d'aléa (la
                    // liste `SpawnPotentials` est vide).
                    crate::world::block_entity::spawner::set_entity(
                        pos,
                        crate::entity::registry::MobKind::CaveSpider,
                    );
                }
            }
            j1 += 1;
        }
        let mut j2 = 0;
        while j2 <= 2 {
            let mut l2 = 0;
            while l2 <= i1 {
                self.set_planks_block(world, writable, planks, j2, -1, l2);
                l2 += 1;
            }
            j2 += 1;
        }
        self.place_double_lower_or_upper_support(world, writable, 0, -1, 2);
        if self.num_sections > 1 {
            self.place_double_lower_or_upper_support(world, writable, 0, -1, i1 - 2);
        }
        if self.has_rails {
            let rail = state_with(block_id("rail"), &[("shape", "north_south")]).unwrap_or(0);
            let mut j3 = 0;
            while j3 <= i1 {
                let below = self.base.get_block(world, writable, 1, -1, j3);
                if below != 0
                    && crate::world::gen::blocks::is_full_cube_block(block_of_state(below))
                {
                    let f = if self.base.is_interior(world, writable, 1, 0, j3) {
                        0.7
                    } else {
                        0.9
                    };
                    if (rng.next_float() as f64) < f {
                        self.base.place_block(world, writable, rail, 1, 0, j3);
                    }
                }
                j3 += 1;
            }
        }
    }

    /// `MineShaftCorridor.createChest` : pose le rail
    /// (`RailBlock.SHAPE = nextBoolean() ? NORTH_SOUTH : EAST_WEST`) puis crée
    /// un `MinecartChest` à `(x+0.5, y+0.5, z+0.5)` avec
    /// `setLootTable(ABANDONED_MINESHAFT, nextLong())` et l'ajoute au monde
    /// (`addFreshEntity`). L'entité est transmise via
    /// `StructureWorld::spawn_template_entity` (NBT `id: minecraft:chest_minecart`,
    /// `Pos`, `LootTable`, `LootTableSeed`).
    fn create_minecart_rail(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        x: i32,
        y: i32,
        z: i32,
    ) {
        let pos = self.base.world_pos(x, y, z);
        if writable.is_inside(pos.0, pos.1, pos.2)
            && crate::world::block::is_air_state(world.get_state(pos.0, pos.1, pos.2))
            && !crate::world::block::is_air_state(world.get_state(pos.0, pos.1 - 1, pos.2))
        {
            let shape = if rng.next_boolean() {
                "north_south"
            } else {
                "east_west"
            };
            let rail = state_with(block_id("rail"), &[("shape", shape)]).unwrap_or(0);
            self.base.place_block(world, writable, rail, x, y, z);
            let seed = rng.next_long();
            let px = pos.0 as f64 + 0.5;
            let py = pos.1 as f64 + 0.5;
            let pz = pos.2 as f64 + 0.5;
            use crate::world::gen::nbt::Tag;
            let nbt = Tag::Compound(vec![
                ("id".to_string(), Tag::String("minecraft:chest_minecart".to_string())),
                (
                    "Pos".to_string(),
                    Tag::List(vec![Tag::Double(px), Tag::Double(py), Tag::Double(pz)]),
                ),
                (
                    "Rotation".to_string(),
                    Tag::List(vec![Tag::Float(0.0), Tag::Float(0.0)]),
                ),
                (
                    "LootTable".to_string(),
                    Tag::String("minecraft:chests/abandoned_mineshaft".to_string()),
                ),
                ("LootTableSeed".to_string(), Tag::Long(seed)),
            ]);
            world.spawn_template_entity(crate::world::gen::structure::StructureEntitySpawn {
                pos: (px, py, pz),
                yaw: 0.0,
                pitch: 0.0,
                id: "chest_minecart".to_string(),
                nbt,
                finalize_spawn: false,
            });
        }
    }

    /// `MineShaftCorridor.placeSupport`.
    fn place_support(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        rng: &mut Rng,
        x1: i32,
        y1: i32,
        z: i32,
        y2: i32,
        x2: i32,
    ) {
        if !self.is_supporting_box(world, writable, x1, x2, y2, z) {
            return;
        }
        let planks = self.ms_type.planks_state();
        let fence = self.ms_type.fence_state();
        let wall_air = cave_air();
        let fence_west = state_with(fence, &[("west", "true")]).unwrap_or(fence);
        let fence_east = state_with(fence, &[("east", "true")]).unwrap_or(fence);
        self.base.generate_box(
            world,
            writable,
            x1,
            y1,
            z,
            x1,
            y2 - 1,
            z,
            fence_west,
            wall_air,
            false,
        );
        self.base.generate_box(
            world,
            writable,
            x2,
            y1,
            z,
            x2,
            y2 - 1,
            z,
            fence_east,
            wall_air,
            false,
        );
        if rng.next_int_bounded(4) == 0 {
            self.base.generate_box(
                world, writable, x1, y2, z, x1, y2, z, planks, wall_air, false,
            );
            self.base.generate_box(
                world, writable, x2, y2, z, x2, y2, z, planks, wall_air, false,
            );
        } else {
            self.base.generate_box(
                world, writable, x1, y2, z, x2, y2, z, planks, wall_air, false,
            );
            if rng.next_float() < 0.05 {
                let torch = state_with(block_id("wall_torch"), &[("facing", "south")]).unwrap_or(0);
                self.base
                    .place_block(world, writable, torch, x1 + 1, y2, z - 1);
            }
            if rng.next_float() < 0.05 {
                let torch = state_with(block_id("wall_torch"), &[("facing", "north")]).unwrap_or(0);
                self.base
                    .place_block(world, writable, torch, x1 + 1, y2, z + 1);
            }
        }
    }

    /// `MineShaftCorridor.maybePlaceCobWeb`.
    #[allow(clippy::too_many_arguments)]
    fn maybe_place_cobweb(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        rng: &mut Rng,
        probability: f32,
        x: i32,
        y: i32,
        z: i32,
    ) {
        if self.base.is_interior(world, writable, x, y, z)
            && rng.next_float() < probability
            && self.has_sturdy_neighbours(world, writable, x, y, z, 2)
        {
            let cobweb = default_state(block_id("cobweb"));
            self.base.place_block(world, writable, cobweb, x, y, z);
        }
    }

    /// `MineShaftCorridor.hasSturdyNeighbours`.
    fn has_sturdy_neighbours(
        &self,
        world: &dyn StructureWorld,
        writable: &BoundingBox,
        x: i32,
        y: i32,
        z: i32,
        needed: i32,
    ) -> bool {
        let mut count = 0;
        for (dx, dy, dz) in [
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
            (-1, 0, 0),
            (1, 0, 0),
        ] {
            let (wx, wy, wz) = self.base.world_pos(x + dx, y + dy, z + dz);
            if writable.is_inside(wx, wy, wz)
                && crate::world::gen::blocks::is_full_cube_block(block_of_state(
                    world.get_state(wx, wy, wz),
                ))
            {
                count += 1;
                if count >= needed {
                    return true;
                }
            }
        }
        false
    }

    /// `MineShaftCorridor.placeDoubleLowerOrUpperSupport`.
    fn place_double_lower_or_upper_support(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        x: i32,
        y: i32,
        z: i32,
    ) {
        let planks = self.ms_type.planks_state();
        let wood = self.ms_type.wood_state();
        let planks_block = block_of_state(planks);
        if block_of_state(self.base.get_block(world, writable, x, y, z)) == planks_block {
            self.fill_pillar_down_or_chain_up(world, writable, wood, x, y, z);
        }
        if block_of_state(self.base.get_block(world, writable, x + 2, y, z)) == planks_block {
            self.fill_pillar_down_or_chain_up(world, writable, wood, x + 2, y, z);
        }
    }

    /// `MineShaftCorridor.setPlanksBlock`.
    fn set_planks_block(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        planks: u16,
        x: i32,
        y: i32,
        z: i32,
    ) {
        if !self.base.is_interior(world, writable, x, y, z) {
            return;
        }
        let (wx, wy, wz) = self.base.world_pos(x, y, z);
        let current = world.get_state(wx, wy, wz);
        if !crate::world::gen::blocks::is_full_cube_block(block_of_state(current)) {
            world.set_state(wx, wy, wz, planks);
        }
    }

    /// `MineShaftCorridor.isSupportingBox`.
    fn is_supporting_box(
        &self,
        world: &dyn StructureWorld,
        writable: &BoundingBox,
        x1: i32,
        x2: i32,
        y: i32,
        z: i32,
    ) -> bool {
        for i in x1..=x2 {
            let state = self.base.get_block(world, writable, i, y + 1, z);
            if crate::world::block::is_air_state(state) {
                return false;
            }
        }
        true
    }

    /// `MineShaftCorridor.fillPillarDownOrChainUp`.
    fn fill_pillar_down_or_chain_up(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        pillar: u16,
        x: i32,
        y: i32,
        z: i32,
    ) {
        let (wx, wy, wz) = self.base.world_pos(x, y, z);
        if !writable.is_inside(wx, wy, wz) {
            return;
        }
        let i = wy;
        let mut j = 1;
        let mut flag = true;
        let mut flag1 = true;
        while flag || flag1 {
            if flag {
                let ty = i - j;
                let state = world.get_state(wx, ty, wz);
                let lava = block_of_state(state) == crate::world::chunk::BLOCK_LAVA;
                let replaceable = is_replaceable_by_structures(state) && !lava;
                if !replaceable && is_sturdy_top(state) {
                    fill_column_between(world, writable, pillar, wx, wz, ty + 1, i);
                    return;
                }
                flag = j <= MAX_PILLAR_HEIGHT && replaceable && ty > world.min_y() + 1;
            }
            if flag1 {
                let ty = i + j;
                let state = world.get_state(wx, ty, wz);
                let replaceable = is_replaceable_by_structures(state);
                if !replaceable && can_hang_chain(state) {
                    let fence = self.ms_type.fence_state();
                    if writable.is_inside(wx, i + 1, wz) {
                        world.set_state(wx, i + 1, wz, fence);
                    }
                    fill_column_between(
                        world,
                        writable,
                        default_state(block_id("chain")),
                        wx,
                        wz,
                        i + 2,
                        i + j,
                    );
                    return;
                }
                flag1 = j <= MAX_CHAIN_HEIGHT && replaceable && ty < world.max_y() - 1;
            }
            j += 1;
        }
    }
}

/// `MineShaftCorridor.fillColumnBetween` (positions monde).
fn fill_column_between(
    world: &mut dyn StructureWorld,
    writable: &BoundingBox,
    state: u16,
    x: i32,
    z: i32,
    from_y: i32,
    to_y: i32,
) {
    let mut y = from_y;
    while y < to_y {
        if writable.is_inside(x, y, z) {
            world.set_state(x, y, z, state);
        }
        y += 1;
    }
}

/// `isFaceSturdy(…, UP)` → « bloc plein » (approximation).
fn is_sturdy_top(state: u16) -> bool {
    crate::world::gen::blocks::is_full_cube_block(block_of_state(state))
}

/// `Block.canSupportCenter(…, DOWN) && !(FallingBlock)`.
fn can_hang_chain(state: u16) -> bool {
    let block = block_of_state(state);
    if !crate::world::gen::blocks::is_full_cube_block(block) {
        return false;
    }
    let name = crate::minecraft_data::block_name(block);
    !matches!(
        name,
        "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "scaffolding"
    )
}

/// `MineShaftCorridor.addChildren`.
fn corridor_add_children(data: &PieceData, pieces: &mut Vec<MineshaftPiece>, rng: &mut Rng) {
    let bbox = data.bbox;
    let gen_depth = data.gen_depth;
    let ms_type = data.ms_type;
    let j = rng.next_int_bounded(4);
    match data.orientation {
        Some(Dir::South) => {
            if j <= 1 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x,
                    y,
                    bbox.max_z + 1,
                    Some(Dir::South),
                    gen_depth,
                    ms_type,
                );
            } else if j == 2 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x - 1,
                    y,
                    bbox.max_z - 3,
                    Some(Dir::West),
                    gen_depth,
                    ms_type,
                );
            } else {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.max_x + 1,
                    y,
                    bbox.max_z - 3,
                    Some(Dir::East),
                    gen_depth,
                    ms_type,
                );
            }
        }
        Some(Dir::West) => {
            if j <= 1 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x - 1,
                    y,
                    bbox.min_z,
                    Some(Dir::West),
                    gen_depth,
                    ms_type,
                );
            } else if j == 2 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x,
                    y,
                    bbox.min_z - 1,
                    Some(Dir::North),
                    gen_depth,
                    ms_type,
                );
            } else {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x,
                    y,
                    bbox.max_z + 1,
                    Some(Dir::South),
                    gen_depth,
                    ms_type,
                );
            }
        }
        Some(Dir::East) => {
            if j <= 1 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.max_x + 1,
                    y,
                    bbox.min_z,
                    Some(Dir::East),
                    gen_depth,
                    ms_type,
                );
            } else if j == 2 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.max_x - 3,
                    y,
                    bbox.min_z - 1,
                    Some(Dir::North),
                    gen_depth,
                    ms_type,
                );
            } else {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.max_x - 3,
                    y,
                    bbox.max_z + 1,
                    Some(Dir::South),
                    gen_depth,
                    ms_type,
                );
            }
        }
        // NORTH et repli.
        _ => {
            if j <= 1 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x,
                    y,
                    bbox.min_z - 1,
                    Some(Dir::North),
                    gen_depth,
                    ms_type,
                );
            } else if j == 2 {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.min_x - 1,
                    y,
                    bbox.min_z,
                    Some(Dir::West),
                    gen_depth,
                    ms_type,
                );
            } else {
                let y = bbox.min_y - 1 + rng.next_int_bounded(3);
                generate_and_add_piece(
                    pieces,
                    rng,
                    bbox,
                    bbox.max_x + 1,
                    y,
                    bbox.min_z,
                    Some(Dir::East),
                    gen_depth,
                    ms_type,
                );
            }
        }
    }
    if gen_depth < MAX_DEPTH {
        if !matches!(data.orientation, Some(Dir::North) | Some(Dir::South)) {
            let mut i1 = bbox.min_x + 3;
            while i1 + 3 <= bbox.max_x {
                let j1 = rng.next_int_bounded(5);
                if j1 == 0 {
                    generate_and_add_piece(
                        pieces,
                        rng,
                        bbox,
                        i1,
                        bbox.min_y,
                        bbox.min_z - 1,
                        Some(Dir::North),
                        gen_depth + 1,
                        ms_type,
                    );
                } else if j1 == 1 {
                    generate_and_add_piece(
                        pieces,
                        rng,
                        bbox,
                        i1,
                        bbox.min_y,
                        bbox.max_z + 1,
                        Some(Dir::South),
                        gen_depth + 1,
                        ms_type,
                    );
                }
                i1 += 5;
            }
        } else {
            let mut k = bbox.min_z + 3;
            while k + 3 <= bbox.max_z {
                let l = rng.next_int_bounded(5);
                if l == 0 {
                    generate_and_add_piece(
                        pieces,
                        rng,
                        bbox,
                        bbox.min_x - 1,
                        bbox.min_y,
                        k,
                        Some(Dir::West),
                        gen_depth + 1,
                        ms_type,
                    );
                } else if l == 1 {
                    generate_and_add_piece(
                        pieces,
                        rng,
                        bbox,
                        bbox.max_x + 1,
                        bbox.min_y,
                        k,
                        Some(Dir::East),
                        gen_depth + 1,
                        ms_type,
                    );
                }
                k += 5;
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Croisement (`MineShaftCrossing`)
// ─────────────────────────────────────────────────────────────────────────────

pub struct MineShaftCrossing {
    base: PieceBase,
    ms_type: MineshaftType,
    direction: Option<Dir>,
    is_two_floored: bool,
}

impl Clone for MineShaftCrossing {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            ms_type: self.ms_type,
            direction: self.direction,
            is_two_floored: self.is_two_floored,
        }
    }
}

impl MineShaftCrossing {
    pub fn new(depth: i32, bbox: BoundingBox, dir: Option<Dir>, ms_type: MineshaftType) -> Self {
        Self {
            base: PieceBase::new(depth, bbox),
            ms_type,
            direction: dir,
            is_two_floored: bbox.y_span() > 3,
        }
    }

    /// `MineShaftCrossing.findCrossing`.
    fn find_crossing(
        pieces: &[MineshaftPiece],
        rng: &mut Rng,
        x: i32,
        y: i32,
        z: i32,
        dir: Option<Dir>,
    ) -> Option<BoundingBox> {
        let i = if rng.next_int_bounded(4) == 0 { 6 } else { 2 };
        let bbox = match dir {
            Some(Dir::South) => BoundingBox::new(-1, 0, 0, 3, i, 4),
            Some(Dir::West) => BoundingBox::new(-4, 0, -1, 0, i, 3),
            Some(Dir::East) => BoundingBox::new(0, 0, -1, 4, i, 3),
            _ => BoundingBox::new(-1, 0, -4, 3, i, 0),
        }
        .moved(x, y, z);
        if find_collision_piece(pieces, &bbox) {
            None
        } else {
            Some(bbox)
        }
    }

    /// `MineShaftCrossing.postProcess`.
    fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        _rng: &mut Rng,
        writable: &mut BoundingBox,
    ) {
        if mineshaft_invalid_location(&self.base, world, writable) {
            return;
        }
        let bbox = self.base.bounding_box;
        let planks = self.ms_type.planks_state();
        let air = cave_air();
        if self.is_two_floored {
            self.base.generate_box(
                world,
                writable,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.min_z,
                bbox.max_x - 1,
                bbox.min_y + 2,
                bbox.max_z,
                air,
                air,
                false,
            );
            self.base.generate_box(
                world,
                writable,
                bbox.min_x,
                bbox.min_y,
                bbox.min_z + 1,
                bbox.max_x,
                bbox.min_y + 2,
                bbox.max_z - 1,
                air,
                air,
                false,
            );
            self.base.generate_box(
                world,
                writable,
                bbox.min_x + 1,
                bbox.max_y - 2,
                bbox.min_z,
                bbox.max_x - 1,
                bbox.max_y,
                bbox.max_z,
                air,
                air,
                false,
            );
            self.base.generate_box(
                world,
                writable,
                bbox.min_x,
                bbox.max_y - 2,
                bbox.min_z + 1,
                bbox.max_x,
                bbox.max_y,
                bbox.max_z - 1,
                air,
                air,
                false,
            );
            self.base.generate_box(
                world,
                writable,
                bbox.min_x + 1,
                bbox.min_y + 3,
                bbox.min_z + 1,
                bbox.max_x - 1,
                bbox.min_y + 3,
                bbox.max_z - 1,
                air,
                air,
                false,
            );
        } else {
            self.base.generate_box(
                world,
                writable,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.min_z,
                bbox.max_x - 1,
                bbox.max_y,
                bbox.max_z,
                air,
                air,
                false,
            );
            self.base.generate_box(
                world,
                writable,
                bbox.min_x,
                bbox.min_y,
                bbox.min_z + 1,
                bbox.max_x,
                bbox.max_y,
                bbox.max_z - 1,
                air,
                air,
                false,
            );
        }
        self.place_support_pillar(
            world,
            writable,
            bbox.min_x + 1,
            bbox.min_y,
            bbox.min_z + 1,
            bbox.max_y,
        );
        self.place_support_pillar(
            world,
            writable,
            bbox.min_x + 1,
            bbox.min_y,
            bbox.max_z - 1,
            bbox.max_y,
        );
        self.place_support_pillar(
            world,
            writable,
            bbox.max_x - 1,
            bbox.min_y,
            bbox.min_z + 1,
            bbox.max_y,
        );
        self.place_support_pillar(
            world,
            writable,
            bbox.max_x - 1,
            bbox.min_y,
            bbox.max_z - 1,
            bbox.max_y,
        );
        let i = bbox.min_y - 1;
        for j in bbox.min_x..=bbox.max_x {
            for k in bbox.min_z..=bbox.max_z {
                self.set_planks_block(world, writable, planks, j, i, k);
            }
        }
    }

    /// `MineShaftCrossing.placeSupportPillar`.
    fn place_support_pillar(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        x: i32,
        y: i32,
        z: i32,
        max_y: i32,
    ) {
        let above = self.base.get_block(world, writable, x, max_y + 1, z);
        if !crate::world::block::is_air_state(above) {
            let planks = self.ms_type.planks_state();
            let air = cave_air();
            self.base
                .generate_box(world, writable, x, y, z, x, max_y, z, planks, air, false);
        }
    }

    /// `MineShaftPiece.setPlanksBlock` (identique au corridor).
    fn set_planks_block(
        &self,
        world: &mut dyn StructureWorld,
        writable: &mut BoundingBox,
        planks: u16,
        x: i32,
        y: i32,
        z: i32,
    ) {
        if !self.base.is_interior(world, writable, x, y, z) {
            return;
        }
        let (wx, wy, wz) = self.base.world_pos(x, y, z);
        let current = world.get_state(wx, wy, wz);
        if !crate::world::gen::blocks::is_full_cube_block(block_of_state(current)) {
            world.set_state(wx, wy, wz, planks);
        }
    }
}

/// `MineShaftCrossing.addChildren`.
fn crossing_add_children(data: &PieceData, pieces: &mut Vec<MineshaftPiece>, rng: &mut Rng) {
    let bbox = data.bbox;
    let gen_depth = data.gen_depth;
    let ms_type = data.ms_type;
    match data.crossing_direction.unwrap_or(Dir::North) {
        Dir::South => {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.max_z + 1,
                Some(Dir::South),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x - 1,
                bbox.min_y,
                bbox.min_z + 1,
                Some(Dir::West),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.max_x + 1,
                bbox.min_y,
                bbox.min_z + 1,
                Some(Dir::East),
                gen_depth,
                ms_type,
            );
        }
        Dir::West => {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.min_z - 1,
                Some(Dir::North),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.max_z + 1,
                Some(Dir::South),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x - 1,
                bbox.min_y,
                bbox.min_z + 1,
                Some(Dir::West),
                gen_depth,
                ms_type,
            );
        }
        Dir::East => {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.min_z - 1,
                Some(Dir::North),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.max_z + 1,
                Some(Dir::South),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.max_x + 1,
                bbox.min_y,
                bbox.min_z + 1,
                Some(Dir::East),
                gen_depth,
                ms_type,
            );
        }
        _ => {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y,
                bbox.min_z - 1,
                Some(Dir::North),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x - 1,
                bbox.min_y,
                bbox.min_z + 1,
                Some(Dir::West),
                gen_depth,
                ms_type,
            );
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.max_x + 1,
                bbox.min_y,
                bbox.min_z + 1,
                Some(Dir::East),
                gen_depth,
                ms_type,
            );
        }
    }
    if data.crossing_two_floored {
        if rng.next_boolean() {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y + 4,
                bbox.min_z - 1,
                Some(Dir::North),
                gen_depth,
                ms_type,
            );
        }
        if rng.next_boolean() {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x - 1,
                bbox.min_y + 4,
                bbox.min_z + 1,
                Some(Dir::West),
                gen_depth,
                ms_type,
            );
        }
        if rng.next_boolean() {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.max_x + 1,
                bbox.min_y + 4,
                bbox.min_z + 1,
                Some(Dir::East),
                gen_depth,
                ms_type,
            );
        }
        if rng.next_boolean() {
            generate_and_add_piece(
                pieces,
                rng,
                bbox,
                bbox.min_x + 1,
                bbox.min_y + 4,
                bbox.max_z + 1,
                Some(Dir::South),
                gen_depth,
                ms_type,
            );
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Escaliers (`MineShaftStairs`)
// ─────────────────────────────────────────────────────────────────────────────

pub struct MineShaftStairs {
    base: PieceBase,
    ms_type: MineshaftType,
}

impl Clone for MineShaftStairs {
    fn clone(&self) -> Self {
        Self {
            base: self.base.clone(),
            ms_type: self.ms_type,
        }
    }
}

impl MineShaftStairs {
    pub fn new(depth: i32, bbox: BoundingBox, dir: Option<Dir>, ms_type: MineshaftType) -> Self {
        let mut base = PieceBase::new(depth, bbox);
        base.set_orientation(dir);
        Self { base, ms_type }
    }

    /// `MineShaftStairs.findStairs`.
    fn find_stairs(
        pieces: &[MineshaftPiece],
        x: i32,
        y: i32,
        z: i32,
        dir: Option<Dir>,
    ) -> Option<BoundingBox> {
        let bbox = match dir {
            Some(Dir::South) => BoundingBox::new(0, -5, 0, 2, 2, 8),
            Some(Dir::West) => BoundingBox::new(-8, -5, 0, 0, 2, 2),
            Some(Dir::East) => BoundingBox::new(0, -5, 0, 8, 2, 2),
            _ => BoundingBox::new(0, -5, -8, 2, 2, 0),
        }
        .moved(x, y, z);
        if find_collision_piece(pieces, &bbox) {
            None
        } else {
            Some(bbox)
        }
    }

    /// `MineShaftStairs.postProcess`.
    fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        _rng: &mut Rng,
        writable: &mut BoundingBox,
    ) {
        if mineshaft_invalid_location(&self.base, world, writable) {
            return;
        }
        let air = cave_air();
        self.base
            .generate_box(world, writable, 0, 5, 0, 2, 7, 1, air, air, false);
        self.base
            .generate_box(world, writable, 0, 0, 7, 2, 2, 8, air, air, false);
        for i in 0..5 {
            let shift = if i < 4 { 1 } else { 0 };
            self.base.generate_box(
                world,
                writable,
                0,
                5 - i - shift,
                2 + i,
                2,
                7 - i,
                2 + i,
                air,
                air,
                false,
            );
        }
    }
}

/// `MineShaftStairs.addChildren`.
fn stairs_add_children(data: &PieceData, pieces: &mut Vec<MineshaftPiece>, rng: &mut Rng) {
    let bbox = data.bbox;
    let (x, y, z, dir) = match data.orientation {
        Some(Dir::South) => (bbox.min_x, bbox.min_y, bbox.max_z + 1, Dir::South),
        Some(Dir::West) => (bbox.min_x - 1, bbox.min_y, bbox.min_z, Dir::West),
        Some(Dir::East) => (bbox.max_x + 1, bbox.min_y, bbox.min_z, Dir::East),
        Some(Dir::North) => (bbox.min_x, bbox.min_y, bbox.min_z - 1, Dir::North),
        _ => return,
    };
    generate_and_add_piece(
        pieces,
        rng,
        bbox,
        x,
        y,
        z,
        Some(dir),
        data.gen_depth,
        data.ms_type,
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Commun (`MineShaftPiece`)
// ─────────────────────────────────────────────────────────────────────────────

/// `MineShaftPiece.isInInvalidLocation`.
fn mineshaft_invalid_location(
    base: &PieceBase,
    world: &dyn StructureWorld,
    writable: &BoundingBox,
) -> bool {
    let bbox = base.bounding_box;
    let i = (bbox.min_x - 1).max(writable.min_x);
    let j = (bbox.min_y - 1).max(writable.min_y);
    let k = (bbox.min_z - 1).max(writable.min_z);
    let l = (bbox.max_x + 1).min(writable.max_x);
    let i1 = (bbox.max_y + 1).min(writable.max_y);
    let j1 = (bbox.max_z + 1).min(writable.max_z);
    let center = ((i + l) / 2, (j + i1) / 2, (k + j1) / 2);
    if world.blocking_biome(center.0, center.1, center.2) {
        return true;
    }
    let is_liquid = |state: u16| {
        let block = block_of_state(state);
        block == crate::world::chunk::BLOCK_WATER || block == crate::world::chunk::BLOCK_LAVA
    };
    for k1 in i..=l {
        for l1 in k..=j1 {
            if is_liquid(world.get_state(k1, j, l1)) || is_liquid(world.get_state(k1, i1, l1)) {
                return true;
            }
        }
    }
    for i2 in i..=l {
        for k2 in j..=i1 {
            if is_liquid(world.get_state(i2, k2, k)) || is_liquid(world.get_state(i2, k2, j1)) {
                return true;
            }
        }
    }
    for j2 in k..=j1 {
        for l2 in j..=i1 {
            if is_liquid(world.get_state(i, l2, j2)) || is_liquid(world.get_state(l, l2, j2)) {
                return true;
            }
        }
    }
    false
}

// ─────────────────────────────────────────────────────────────────────────────
// Structure (`MineshaftStructure`)
// ─────────────────────────────────────────────────────────────────────────────

/// `StructurePiecesBuilder.getBoundingBox` + `offsetPiecesVertically` ;
/// renvoie le déplacement vertical.
fn move_below_sea_level(
    pieces: &mut [MineshaftPiece],
    sea_level: i32,
    min_y: i32,
    rng: &mut Rng,
    distance: i32,
) -> i32 {
    let i = sea_level - distance;
    let boxes: Vec<BoundingBox> = pieces.iter().map(|p| p.base().bounding_box).collect();
    let bbox = BoundingBox::encapsulating(&boxes).unwrap_or(BoundingBox::new(0, 0, 0, 0, 0, 0));
    let mut j = bbox.y_span() + min_y + 1;
    if j < i {
        j += rng.next_int_bounded(i - j);
    }
    let k = j - bbox.max_y;
    for piece in pieces.iter_mut() {
        piece.move_by(0, k, 0);
    }
    k
}

/// `MineshaftStructure.findGenerationPoint`.
pub fn find_generation_point(
    ctx: &mut GenContext,
    mesa: bool,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    // `p_227964_.random().nextDouble()` (consommé, valeur ignorée).
    ctx.random.next_double();
    let ms_type = if mesa {
        MineshaftType::Mesa
    } else {
        MineshaftType::Normal
    };
    let (min_x, min_z) = (ctx.min_block_x(), ctx.min_block_z());
    let middle_x = min_x + 8;
    let room = MineShaftRoom::new(0, &mut ctx.random, min_x + 2, min_z + 2, ms_type);
    let room_bbox = room.base.bounding_box;
    let mut pieces: Vec<MineshaftPiece> = vec![MineshaftPiece::Room(room)];
    // La salle est dans la liste pendant la génération (collisions, comme Java).
    let entrances = room_add_children(room_bbox, ms_type, 0, &mut pieces, &mut ctx.random);
    if let MineshaftPiece::Room(room) = &mut pieces[0] {
        room.child_entrance_boxes = entrances;
    }
    let sea_level = ctx.gen.gen_settings.sea_level;
    let offset = if mesa {
        let boxes: Vec<BoundingBox> = pieces.iter().map(|p| p.base().bounding_box).collect();
        let bbox = BoundingBox::encapsulating(&boxes)?;
        let center = bbox.center();
        // `chunkGenerator.getBaseHeight(center.x, center.z, WORLD_SURFACE_WG)`
        // — **pas** `getFirstOccupiedHeight` (`getBaseHeight - 1`) : la variante
        // mesa utilisait ce -1 et plaçait toute la mine un bloc trop bas.
        let j = ctx
            .gen
            .base_height_of(center.0, center.2, HeightmapKind::WorldSurfaceWg);
        let k = if j <= sea_level {
            sea_level
        } else {
            random_between_inclusive(&mut ctx.random, sea_level, j)
        };
        let l = k - center.1;
        for piece in pieces.iter_mut() {
            piece.move_by(0, l, 0);
        }
        l
    } else {
        move_below_sea_level(
            &mut pieces,
            sea_level,
            ctx.gen.settings.min_y,
            &mut ctx.random,
            10,
        )
    };
    Some((
        (middle_x, 50 + offset, min_z),
        pieces.into_iter().map(Piece::Mineshaft).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::nbt::Tag;
    use crate::world::gen::structure::StructureEntitySpawn;

    struct CartWorld {
        states: std::collections::HashMap<(i32, i32, i32), u16>,
        spawns: Vec<StructureEntitySpawn>,
    }

    impl StructureWorld for CartWorld {
        fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
            self.states.get(&(x, y, z)).copied().unwrap_or(0)
        }
        fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
            self.states.insert((x, y, z), state);
        }
        fn get_height(&self, _kind: HeightmapKind, _x: i32, _z: i32) -> i32 {
            64
        }
        fn min_y(&self) -> i32 {
            -64
        }
        fn max_y(&self) -> i32 {
            320
        }
        fn seed(&self) -> i64 {
            42
        }
        fn spawn_template_entity(&mut self, spawn: StructureEntitySpawn) {
            self.spawns.push(spawn);
        }
    }

    /// `MineShaftCorridor.createChest` : rail orienté (`nextBoolean`) +
    /// wagonnet de butin `MinecartChest` (`LootTable`
    /// `minecraft:chests/abandoned_mineshaft`, `LootTableSeed` = `nextLong`),
    /// position `(x+0.5, y+0.5, z+0.5)`, aucun coffre-bloc.
    #[test]
    fn corridor_create_chest_pose_rail_et_wagonnet() {
        assert!(crate::minecraft_data::init(), "données requises");
        let bbox = BoundingBox::new(0, 64, 0, 2, 66, 9);
        let mut init_rng = Rng::legacy_seed(7);
        let corridor =
            MineShaftCorridor::new(0, &mut init_rng, bbox, Some(Dir::North), MineshaftType::Normal);
        let (x, y, z) = (0, 0, 0);
        let (wx, wy, wz) = corridor.base.world_pos(x, y, z);
        let mut world = CartWorld {
            states: std::collections::HashMap::new(),
            spawns: Vec::new(),
        };
        let stone = default_state(block_id("stone"));
        world.states.insert((wx, wy - 1, wz), stone);
        let mut writable = bbox;
        let mut rng = Rng::legacy_seed(0x51A7_7EED);
        let mut probe = Rng::legacy_seed(0x51A7_7EED);
        let expected_shape = if probe.next_boolean() {
            "north_south"
        } else {
            "east_west"
        };
        let expected_seed = probe.next_long();
        corridor.create_minecart_rail(&mut world, &mut writable, &mut rng, x, y, z);
        // Rail posé (et pas un coffre).
        let state = world.get_state(wx, wy, wz);
        let block = crate::world::block::block_of_state(state);
        assert_eq!(block, block_id("rail"), "rail posé à l'emplacement");
        let props = crate::world::block::state_properties(state);
        assert!(
            props
                .iter()
                .any(|(k, v)| k == "shape" && v == expected_shape),
            "forme du rail {props:?} = {expected_shape}"
        );
        assert_ne!(block, block_id("chest"), "aucun bloc coffre");
        // Wagonnet de butin.
        assert_eq!(world.spawns.len(), 1, "un wagonnet créé");
        let spawn = &world.spawns[0];
        assert_eq!(spawn.id, "chest_minecart");
        assert_eq!(
            spawn.pos,
            (wx as f64 + 0.5, wy as f64 + 0.5, wz as f64 + 0.5)
        );
        assert_eq!(
            spawn.nbt.string("LootTable"),
            Some("minecraft:chests/abandoned_mineshaft")
        );
        assert_eq!(
            spawn.nbt.long("LootTableSeed"),
            Some(expected_seed),
            "graine nextLong consommée dans l'ordre Vanilla"
        );
        assert_eq!(
            spawn.nbt.string("id"),
            Some("minecraft:chest_minecart")
        );
        assert!(matches!(spawn.nbt.get("Pos"), Some(Tag::List(_))));
    }

    /// Condition `isAir(blockpos) && !isAir(below)` fausse : rien n'est posé
    /// et le RNG n'est pas consommé (comme `createChest` qui retourne false).
    #[test]
    fn corridor_create_chest_condition_fausse_sans_tirage() {
        assert!(crate::minecraft_data::init(), "données requises");
        let bbox = BoundingBox::new(0, 64, 0, 2, 66, 9);
        let mut init_rng = Rng::legacy_seed(7);
        let corridor =
            MineShaftCorridor::new(0, &mut init_rng, bbox, Some(Dir::North), MineshaftType::Normal);
        let mut world = CartWorld {
            states: std::collections::HashMap::new(),
            spawns: Vec::new(),
        };
        let mut writable = bbox;
        let mut rng = Rng::legacy_seed(0x1234);
        let mut expected = Rng::legacy_seed(0x1234);
        corridor.create_minecart_rail(&mut world, &mut writable, &mut rng, 0, 0, 0);
        assert!(world.spawns.is_empty());
        assert!(world.states.is_empty(), "aucun bloc posé");
        assert_eq!(
            rng.next_long(),
            expected.next_long(),
            "aucun tirage consommé quand la condition échoue"
        );
    }
}
