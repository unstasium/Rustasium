//! `WoodlandMansionStructure` + `WoodlandMansionPieces` — port fidèle 1:1
//! des templates NBT `woodland_mansion/*` (Minecraft Java 1.20.1).
//!
//! Reproduit `WoodlandMansionPieces.generateMansion` à partir des 73 templates
//! `minecraft_data_json/worldgen/structures/woodland_mansion/*.nbt` :
//!   - `MansionGrid` : grille 11×11 (`baseGrid`, `thirdFloorGrid`,
//!     `floorRooms[3]`) avec `recursiveCorridor` (tirage
//!     `Direction.from2DDataValue(random.nextInt(4))`, court-circuit du tirage
//!     `nextBoolean` pour `EAST`, `cleanEdges`), `setupThirdFloor` et
//!     `identifyRooms` (mélange `Util.shuffle`, salons 1×1 / 1×2 / 2×2 et
//!     drapeaux `ROOM_*`) ;
//!   - `MansionPiecePlacer.createMansion` : entrée, murs extérieurs
//!     (`traverseOuterWalls`/`traverseTurn`/`traverseInnerTurn`/
//!     `traverseWallPiece`), toits (`createRoof`), tapis, murs intérieurs,
//!     portes et salles (`addRoom1x1`, `addRoom1x2` avec miroirs, `addRoom2x2`,
//!     `addRoom2x2Secret`) dans l'ordre exact des tirages ;
//!   - `WoodlandMansionPiece` : pièce `TemplateStructurePiece` (template
//!     `woodland_mansion/<nom>`, `Mirror`+`Rotation`, `ignoreEntities=true`,
//!     `BlockIgnoreProcessor.STRUCTURE_BLOCK`), marqueurs `Chest*` →
//!     coffre orienté (`rotation.rotate(facing)`) avec table
//!     `chests/woodland_mansion`, `Mage` → évocateur, `Warrior` → vindicateur,
//!     `Group of Allays` → `1..=3` allays (`nextInt(3) + 1`), marqueur remis à
//!     l'air ;
//!   - `WoodlandMansionStructure.afterPlace` : piliers de cobblestone sous le
//!     manoir (dans [`after_place`], appelé par le gestionnaire de structures
//!     pour le chunk courant).
//!
//! Écarts documentés :
//!   - les entités (`Mage`, `Warrior`, `Group of Allays`) sont exposées via
//!     [`WoodlandMansionPiece::spawned_entities`] (canal du worldgen moteur,
//!     comme les autres structures) ; le tirage `nextInt(3)` de
//!     `Group of Allays` est fait au `post_process` de la pièce, avec le RNG
//!     de placement du chunk (comme `handleDataMarker` Java) ;
//!   - le coffre est posé par le `post_process` de la pièce (`set_state` +
//!     `set_chest_loot`) dans la boîte inscriptible du chunk courant ;
//!   - `WoodlandMansionStructure.findGenerationPoint` (rotation aléatoire,
//!     `getLowestYIn5by5BoxOffset7Blocks`, `y < 60` → rien) : voir
//!     [`super::woodland_mansion_generation_point`].

use std::rc::Rc;

use super::super::bounding::BoundingBox;
use super::super::piece::{transform_pos, Mirror, PieceBase, Rotation, StructureWorld};
use super::super::template::{
    block_ignore_structure_block, StructurePlaceSettings, StructureTemplate,
};
use super::super::GenContext;
use super::TemplatePiece;
use crate::world::block::{block_of_state, default_state, is_air_state, state_with};
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::chunk_gen::OverworldGenerator;
use crate::world::gen::rng::Rng;
use crate::world::fluid::is_liquid_state;

/// Table de butin des coffres du manoir (`BuiltInLootTables.WOODLAND_MANSION`).
pub const LOOT_TABLE: &str = "chests/woodland_mansion";

/// `MansionGrid` : taille par défaut de la grille (`DEFAULT_SIZE`).
pub const DEFAULT_SIZE: i32 = 11;

// Drapeaux de `MansionGrid`.
const CLEAR: i32 = 0;
const CORRIDOR: i32 = 1;
const ROOM: i32 = 2;
const START_ROOM: i32 = 3;
const TEST_ROOM: i32 = 4;
const BLOCKED: i32 = 5;
const ROOM_1X1: i32 = 65536;
const ROOM_1X2: i32 = 131072;
const ROOM_2X2: i32 = 262144;
const ROOM_ORIGIN_FLAG: i32 = 1048576;
const ROOM_DOOR_FLAG: i32 = 2097152;
const ROOM_STAIRS_FLAG: i32 = 4194304;
const ROOM_CORRIDOR_FLAG: i32 = 8388608;
const ROOM_TYPE_MASK: i32 = 983040;
const ROOM_ID_MASK: i32 = 65535;

// ─────────────────────────────────────────────────────────────────────────────
// Helpers direction / grille / aléa
// ─────────────────────────────────────────────────────────────────────────────

fn horizontal_directions() -> [Dir; 4] {
    [Dir::North, Dir::East, Dir::South, Dir::West]
}

/// `Direction.from2DDataValue` : `BY_2D_DATA` trié par `data2d` =
/// `[SOUTH, WEST, NORTH, EAST]`.
fn direction_from_2d_data(value: i32) -> Dir {
    match value.rem_euclid(4) {
        0 => Dir::South,
        1 => Dir::West,
        2 => Dir::North,
        _ => Dir::East,
    }
}

/// `Direction.getClockWise()` (axe Y) = rotation `CLOCKWISE_90`.
fn clockwise(dir: Dir) -> Dir {
    Rotation::Clockwise90.rotate_dir(dir)
}

/// `Direction.getCounterClockWise()` (axe Y) = rotation
/// `COUNTERCLOCKWISE_90`.
fn counter_clockwise(dir: Dir) -> Dir {
    Rotation::CounterClockwise90.rotate_dir(dir)
}

/// `BlockPos.relative(Direction, n)` avec la direction tournée par `rotation`.
fn relative_rotated(
    pos: (i32, i32, i32),
    rotation: Rotation,
    dir: Dir,
    n: i32,
) -> (i32, i32, i32) {
    let step = rotation.rotate_dir(dir).step();
    (pos.0 + step.0 * n, pos.1 + step.1 * n, pos.2 + step.2 * n)
}

fn above(pos: (i32, i32, i32), n: i32) -> (i32, i32, i32) {
    (pos.0, pos.1 + n, pos.2)
}

fn dir_name(dir: Dir) -> &'static str {
    match dir {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
    }
}

/// `Util.shuffle` (`nextInt(j)` décroissant).
fn util_shuffle<T>(list: &mut [T], rng: &mut Rng) {
    let mut i = list.len();
    while i > 1 {
        let j = rng.next_int_bounded(i as i32) as usize;
        list.swap(i - 1, j);
        i -= 1;
    }
}

/// `BlockPos.rotate(Rotation)` : rotation autour de l'origine (sans miroir).
fn block_pos_rotate(pos: (i32, i32, i32), rotation: Rotation) -> (i32, i32, i32) {
    transform_pos(pos, Mirror::None, rotation, (0, 0, 0))
}

/// `StructureTemplate.getZeroPositionWithTransform(pos, mirror, rotation, w, h)`.
fn get_zero_position_with_transform(
    pos: (i32, i32, i32),
    mirror: Mirror,
    rotation: Rotation,
    width: i32,
    height: i32,
) -> (i32, i32, i32) {
    let w = width - 1;
    let h = height - 1;
    let i = if mirror == Mirror::FrontBack { w } else { 0 };
    let j = if mirror == Mirror::LeftRight { h } else { 0 };
    match rotation {
        Rotation::CounterClockwise90 => (pos.0 + j, pos.1, pos.2 + (w - i)),
        Rotation::Clockwise90 => (pos.0 + (h - j), pos.1, pos.2 + i),
        Rotation::Clockwise180 => (pos.0 + (w - i), pos.1, pos.2 + (h - j)),
        Rotation::None => (pos.0 + i, pos.1, pos.2 + j),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SimpleGrid
// ─────────────────────────────────────────────────────────────────────────────

/// `WoodlandMansionPieces.SimpleGrid` : grille entière bornée avec valeur
/// hors bornes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimpleGrid {
    width: i32,
    height: i32,
    value_if_outside: i32,
    /// Indexé `x * height + y` (équivalent `int[width][height]` Java).
    grid: Vec<i32>,
}

impl SimpleGrid {
    pub fn new(width: i32, height: i32, value_if_outside: i32) -> Self {
        Self {
            width,
            height,
            value_if_outside,
            grid: vec![0; (width.max(0) * height.max(0)) as usize],
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        if x >= 0 && x < self.width && y >= 0 && y < self.height {
            Some((x * self.height + y) as usize)
        } else {
            None
        }
    }

    pub fn get(&self, x: i32, y: i32) -> i32 {
        match self.index(x, y) {
            Some(i) => self.grid[i],
            None => self.value_if_outside,
        }
    }

    pub fn set(&mut self, x: i32, y: i32, value: i32) {
        if let Some(i) = self.index(x, y) {
            self.grid[i] = value;
        }
    }

    pub fn set_range(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, value: i32) {
        for i in y0..=y1 {
            for j in x0..=x1 {
                self.set(j, i, value);
            }
        }
    }

    pub fn setif(&mut self, x: i32, y: i32, expected: i32, value: i32) {
        if self.get(x, y) == expected {
            self.set(x, y, value);
        }
    }

    pub fn edges_to(&self, x: i32, y: i32, value: i32) -> bool {
        self.get(x - 1, y) == value
            || self.get(x + 1, y) == value
            || self.get(x, y + 1) == value
            || self.get(x, y - 1) == value
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// MansionGrid
// ─────────────────────────────────────────────────────────────────────────────

/// `WoodlandMansionPieces.MansionGrid` : grille de salles et de couloirs.
#[derive(Clone, Debug)]
pub struct MansionGrid {
    pub base_grid: SimpleGrid,
    pub third_floor_grid: SimpleGrid,
    pub floor_rooms: [SimpleGrid; 3],
    pub entrance_x: i32,
    pub entrance_y: i32,
}

impl MansionGrid {
    pub fn new(rng: &mut Rng) -> Self {
        let entrance_x = 7;
        let entrance_y = 4;
        let mut base = SimpleGrid::new(DEFAULT_SIZE, DEFAULT_SIZE, BLOCKED);
        base.set_range(entrance_x, entrance_y, entrance_x + 1, entrance_y + 1, 3);
        base.set_range(entrance_x - 1, entrance_y, entrance_x - 1, entrance_y + 1, 2);
        base.set_range(entrance_x + 2, entrance_y - 2, entrance_x + 3, entrance_y + 3, 5);
        base.set_range(entrance_x + 1, entrance_y - 2, entrance_x + 1, entrance_y - 1, 1);
        base.set_range(entrance_x + 1, entrance_y + 2, entrance_x + 1, entrance_y + 3, 1);
        base.set(entrance_x - 1, entrance_y - 1, 1);
        base.set(entrance_x - 1, entrance_y + 2, 1);
        base.set_range(0, 0, 11, 1, 5);
        base.set_range(0, 9, 11, 11, 5);
        recursive_corridor(&mut base, entrance_x, entrance_y - 2, Dir::West, 6, rng);
        recursive_corridor(&mut base, entrance_x, entrance_y + 3, Dir::West, 6, rng);
        recursive_corridor(&mut base, entrance_x - 2, entrance_y - 1, Dir::West, 3, rng);
        recursive_corridor(&mut base, entrance_x - 2, entrance_y + 2, Dir::West, 3, rng);

        while clean_edges(&mut base) {}

        let mut floor_rooms = [
            SimpleGrid::new(DEFAULT_SIZE, DEFAULT_SIZE, BLOCKED),
            SimpleGrid::new(DEFAULT_SIZE, DEFAULT_SIZE, BLOCKED),
            SimpleGrid::new(DEFAULT_SIZE, DEFAULT_SIZE, BLOCKED),
        ];
        identify_rooms(&base, &mut floor_rooms[0], rng);
        identify_rooms(&base, &mut floor_rooms[1], rng);
        floor_rooms[0].set_range(
            entrance_x + 1,
            entrance_y,
            entrance_x + 1,
            entrance_y + 1,
            ROOM_CORRIDOR_FLAG,
        );
        floor_rooms[1].set_range(
            entrance_x + 1,
            entrance_y,
            entrance_x + 1,
            entrance_y + 1,
            ROOM_CORRIDOR_FLAG,
        );
        let mut third = SimpleGrid::new(base.width(), base.height(), BLOCKED);
        let mut grid = Self {
            base_grid: base,
            third_floor_grid: SimpleGrid::new(DEFAULT_SIZE, DEFAULT_SIZE, BLOCKED),
            floor_rooms,
            entrance_x,
            entrance_y,
        };
        grid.setup_third_floor(&mut third, rng);
        grid.third_floor_grid = third;
        identify_rooms(&grid.third_floor_grid, &mut grid.floor_rooms[2], rng);
        grid
    }

    /// `MansionGrid.isHouse` : valeur `1..=4`.
    pub fn is_house(grid: &SimpleGrid, x: i32, y: i32) -> bool {
        matches!(grid.get(x, y), CORRIDOR | ROOM | START_ROOM | TEST_ROOM)
    }

    /// `MansionGrid.isRoomId`.
    pub fn is_room_id(
        &self,
        _grid: &SimpleGrid,
        x: i32,
        y: i32,
        floor: usize,
        room_id: i32,
    ) -> bool {
        (self.floor_rooms[floor].get(x, y) & ROOM_ID_MASK) == room_id
    }

    /// `MansionGrid.get1x2RoomDirection`.
    pub fn get_1x2_room_direction(
        &self,
        grid: &SimpleGrid,
        x: i32,
        y: i32,
        floor: usize,
        room_id: i32,
    ) -> Option<Dir> {
        for direction in horizontal_directions() {
            let step = direction.step();
            if self.is_room_id(grid, x + step.0, y + step.2, floor, room_id) {
                return Some(direction);
            }
        }
        None
    }

    fn setup_third_floor(&mut self, third: &mut SimpleGrid, rng: &mut Rng) {
        let mut list: Vec<(i32, i32)> = Vec::new();
        let second = &self.floor_rooms[1];
        for i in 0..self.third_floor_grid_height() {
            for j in 0..self.third_floor_grid_width() {
                let k = second.get(j, i);
                let l = k & ROOM_TYPE_MASK;
                if l == ROOM_1X2 && (k & ROOM_DOOR_FLAG) == ROOM_DOOR_FLAG {
                    list.push((j, i));
                }
            }
        }
        if list.is_empty() {
            third.set_range(0, 0, third.width(), third.height(), BLOCKED);
            return;
        }
        let (a, b) = list[rng.next_int_bounded(list.len() as i32) as usize];
        let l1 = self.floor_rooms[1].get(a, b);
        self.floor_rooms[1].set(a, b, l1 | ROOM_STAIRS_FLAG);
        let direction1 = self
            .get_1x2_room_direction(&self.base_grid, a, b, 1, l1 & ROOM_ID_MASK)
            .expect("piece 1x2 voisine");
        let s1 = direction1.step();
        let i2 = a + s1.0;
        let i1 = b + s1.2;
        for j1 in 0..self.third_floor_grid.height() {
            for k1 in 0..self.third_floor_grid.width() {
                if !Self::is_house(&self.base_grid, k1, j1) {
                    third.set(k1, j1, BLOCKED);
                } else if k1 == a && j1 == b {
                    third.set(k1, j1, START_ROOM);
                } else if k1 == i2 && j1 == i1 {
                    third.set(k1, j1, START_ROOM);
                    self.floor_rooms[2].set(k1, j1, ROOM_CORRIDOR_FLAG);
                }
            }
        }
        let mut list1: Vec<Dir> = Vec::new();
        for direction in horizontal_directions() {
            let step = direction.step();
            if third.get(i2 + step.0, i1 + step.2) == CLEAR {
                list1.push(direction);
            }
        }
        if list1.is_empty() {
            third.set_range(0, 0, third.width(), third.height(), BLOCKED);
            self.floor_rooms[1].set(a, b, l1);
        } else {
            let direction2 = list1[rng.next_int_bounded(list1.len() as i32) as usize];
            let step = direction2.step();
            recursive_corridor(third, i2 + step.0, i1 + step.2, direction2, 4, rng);
            while clean_edges(third) {}
        }
    }

    // La grille du 3e étage a les mêmes dimensions que la grille de base, mais
    // Java lit `thirdFloorGrid.height/width` dans `setupThirdFloor` **avant**
    // de l'assigner au champ : le champ a été initialisé avec les dimensions
    // de `baseGrid` (11×11). On garde les constantes pour rester exact.
    fn third_floor_grid_width(&self) -> i32 {
        DEFAULT_SIZE
    }

    fn third_floor_grid_height(&self) -> i32 {
        DEFAULT_SIZE
    }
}

/// `MansionGrid.recursiveCorridor`.
fn recursive_corridor(
    grid: &mut SimpleGrid,
    x: i32,
    y: i32,
    direction: Dir,
    depth: i32,
    rng: &mut Rng,
) {
    if depth <= 0 {
        return;
    }
    grid.set(x, y, CORRIDOR);
    let step = direction.step();
    let (sx, sz) = (step.0, step.2);
    grid.setif(x + sx, y + sz, CLEAR, CORRIDOR);
    for _ in 0..8 {
        let d = direction_from_2d_data(rng.next_int_bounded(4));
        if d != direction.opposite() && (d != Dir::East || !rng.next_boolean()) {
            let j = x + sx;
            let k = y + sz;
            let ds = d.step();
            if grid.get(j + ds.0, k + ds.2) == CLEAR
                && grid.get(j + ds.0 * 2, k + ds.2 * 2) == CLEAR
            {
                recursive_corridor(
                    grid,
                    x + sx + ds.0,
                    y + sz + ds.2,
                    d,
                    depth - 1,
                    rng,
                );
                break;
            }
        }
    }
    let cw = clockwise(direction).step();
    let ccw = counter_clockwise(direction).step();
    grid.setif(x + cw.0, y + cw.2, CLEAR, ROOM);
    grid.setif(x + ccw.0, y + ccw.2, CLEAR, ROOM);
    grid.setif(x + sx + cw.0, y + sz + cw.2, CLEAR, ROOM);
    grid.setif(x + sx + ccw.0, y + sz + ccw.2, CLEAR, ROOM);
    grid.setif(x + sx * 2, y + sz * 2, CLEAR, ROOM);
    grid.setif(x + cw.0 * 2, y + cw.2 * 2, CLEAR, ROOM);
    grid.setif(x + ccw.0 * 2, y + ccw.2 * 2, CLEAR, ROOM);
}

/// `MansionGrid.cleanEdges`.
fn clean_edges(grid: &mut SimpleGrid) -> bool {
    let mut flag = false;
    for i in 0..grid.height() {
        for j in 0..grid.width() {
            if grid.get(j, i) == CLEAR {
                let mut k = 0;
                k += i32::from(MansionGrid::is_house(grid, j + 1, i));
                k += i32::from(MansionGrid::is_house(grid, j - 1, i));
                k += i32::from(MansionGrid::is_house(grid, j, i + 1));
                k += i32::from(MansionGrid::is_house(grid, j, i - 1));
                if k >= 3 {
                    grid.set(j, i, ROOM);
                    flag = true;
                } else if k == 2 {
                    let mut l = 0;
                    l += i32::from(MansionGrid::is_house(grid, j + 1, i + 1));
                    l += i32::from(MansionGrid::is_house(grid, j - 1, i + 1));
                    l += i32::from(MansionGrid::is_house(grid, j + 1, i - 1));
                    l += i32::from(MansionGrid::is_house(grid, j - 1, i - 1));
                    if l <= 1 {
                        grid.set(j, i, ROOM);
                        flag = true;
                    }
                }
            }
        }
    }
    flag
}

/// `MansionGrid.identifyRooms`.
fn identify_rooms(base: &SimpleGrid, rooms: &mut SimpleGrid, rng: &mut Rng) {
    let mut cells: Vec<(i32, i32)> = Vec::new();
    for i in 0..base.height() {
        for j in 0..base.width() {
            if base.get(j, i) == ROOM {
                cells.push((j, i));
            }
        }
    }
    util_shuffle(&mut cells, rng);
    let mut k3 = 10;
    for (k, l) in cells {
        if rooms.get(k, l) != 0 {
            continue;
        }
        let mut i1 = k;
        let mut j1 = k;
        let mut k1 = l;
        let mut l1 = l;
        let mut i2 = ROOM_1X1;
        if rooms.get(k + 1, l) == 0
            && rooms.get(k, l + 1) == 0
            && rooms.get(k + 1, l + 1) == 0
            && base.get(k + 1, l) == ROOM
            && base.get(k, l + 1) == ROOM
            && base.get(k + 1, l + 1) == ROOM
        {
            j1 = k + 1;
            l1 = l + 1;
            i2 = ROOM_2X2;
        } else if rooms.get(k - 1, l) == 0
            && rooms.get(k, l + 1) == 0
            && rooms.get(k - 1, l + 1) == 0
            && base.get(k - 1, l) == ROOM
            && base.get(k, l + 1) == ROOM
            && base.get(k - 1, l + 1) == ROOM
        {
            i1 = k - 1;
            l1 = l + 1;
            i2 = ROOM_2X2;
        } else if rooms.get(k - 1, l) == 0
            && rooms.get(k, l - 1) == 0
            && rooms.get(k - 1, l - 1) == 0
            && base.get(k - 1, l) == ROOM
            && base.get(k, l - 1) == ROOM
            && base.get(k - 1, l - 1) == ROOM
        {
            i1 = k - 1;
            k1 = l - 1;
            i2 = ROOM_2X2;
        } else if rooms.get(k + 1, l) == 0 && base.get(k + 1, l) == ROOM {
            j1 = k + 1;
            i2 = ROOM_1X2;
        } else if rooms.get(k, l + 1) == 0 && base.get(k, l + 1) == ROOM {
            l1 = l + 1;
            i2 = ROOM_1X2;
        } else if rooms.get(k - 1, l) == 0 && base.get(k - 1, l) == ROOM {
            i1 = k - 1;
            i2 = ROOM_1X2;
        } else if rooms.get(k, l - 1) == 0 && base.get(k, l - 1) == ROOM {
            k1 = l - 1;
            i2 = ROOM_1X2;
        }
        let mut j2 = if rng.next_boolean() { i1 } else { j1 };
        let mut k2 = if rng.next_boolean() { k1 } else { l1 };
        let mut l2 = ROOM_DOOR_FLAG;
        if !base.edges_to(j2, k2, CORRIDOR) {
            j2 = if j2 == i1 { j1 } else { i1 };
            k2 = if k2 == k1 { l1 } else { k1 };
            if !base.edges_to(j2, k2, CORRIDOR) {
                k2 = if k2 == k1 { l1 } else { k1 };
                if !base.edges_to(j2, k2, CORRIDOR) {
                    j2 = if j2 == i1 { j1 } else { i1 };
                    k2 = if k2 == k1 { l1 } else { k1 };
                    if !base.edges_to(j2, k2, CORRIDOR) {
                        l2 = 0;
                        j2 = i1;
                        k2 = k1;
                    }
                }
            }
        }
        for i3 in k1..=l1 {
            for j3 in i1..=j1 {
                if j3 == j2 && i3 == k2 {
                    rooms.set(j3, i3, ROOM_ORIGIN_FLAG | l2 | i2 | k3);
                } else {
                    rooms.set(j3, i3, i2 | k3);
                }
            }
        }
        k3 += 1;
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// FloorRoomCollection
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FloorRoomCollection {
    First,
    Second,
    Third,
}

impl FloorRoomCollection {
    fn get_1x1(self, rng: &mut Rng) -> String {
        match self {
            FloorRoomCollection::First => format!("1x1_a{}", rng.next_int_bounded(5) + 1),
            _ => format!("1x1_b{}", rng.next_int_bounded(4) + 1),
        }
    }

    fn get_1x1_secret(self, rng: &mut Rng) -> String {
        format!("1x1_as{}", rng.next_int_bounded(4) + 1)
    }

    fn get_1x2_side_entrance(self, rng: &mut Rng, stairs: bool) -> String {
        match self {
            FloorRoomCollection::First => format!("1x2_a{}", rng.next_int_bounded(9) + 1),
            _ => {
                if stairs {
                    "1x2_c_stairs".to_string()
                } else {
                    format!("1x2_c{}", rng.next_int_bounded(4) + 1)
                }
            }
        }
    }

    fn get_1x2_front_entrance(self, rng: &mut Rng, stairs: bool) -> String {
        match self {
            FloorRoomCollection::First => format!("1x2_b{}", rng.next_int_bounded(5) + 1),
            _ => {
                if stairs {
                    "1x2_d_stairs".to_string()
                } else {
                    format!("1x2_d{}", rng.next_int_bounded(5) + 1)
                }
            }
        }
    }

    fn get_1x2_secret(self, rng: &mut Rng) -> String {
        match self {
            FloorRoomCollection::First => format!("1x2_s{}", rng.next_int_bounded(2) + 1),
            _ => format!("1x2_se{}", rng.next_int_bounded(1) + 1),
        }
    }

    fn get_2x2(self, rng: &mut Rng) -> String {
        match self {
            FloorRoomCollection::First => format!("2x2_a{}", rng.next_int_bounded(4) + 1),
            _ => format!("2x2_b{}", rng.next_int_bounded(5) + 1),
        }
    }

    fn get_2x2_secret(self) -> String {
        match self {
            FloorRoomCollection::First => "2x2_s1".to_string(),
            _ => "2x2_s1".to_string(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// PlacementData + MansionPiecePlacer
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug)]
struct PlacementData {
    rotation: Rotation,
    position: (i32, i32, i32),
    wall_type: &'static str,
}

struct MansionPiecePlacer {
    start_x: i32,
    start_y: i32,
}

/// `WoodlandMansionPiece.makeSettings(mirror, rotation)`.
pub fn make_settings(mirror: Mirror, rotation: Rotation) -> StructurePlaceSettings {
    let mut settings = StructurePlaceSettings::default()
        .set_rotation(rotation)
        .set_mirror(mirror)
        .add_processor(block_ignore_structure_block());
    settings.ignore_entities = true;
    settings
}

/// `WoodlandMansionPieces.WoodlandMansionPiece` : pièce à template
/// `woodland_mansion/<nom>` avec rotation et miroir.
pub struct WoodlandMansionPiece {
    inner: TemplatePiece,
    short_name: String,
    rotation: Rotation,
    mirror: Mirror,
    entities: Vec<((i32, i32, i32), &'static str)>,
}

impl Clone for WoodlandMansionPiece {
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
            mirror: self.mirror,
            entities: self.entities.clone(),
        }
    }
}

impl WoodlandMansionPiece {
    pub fn new(
        gen: &OverworldGenerator,
        short_name: &str,
        template_position: (i32, i32, i32),
        rotation: Rotation,
        mirror: Mirror,
    ) -> Result<Self, String> {
        let location = format!("woodland_mansion/{short_name}");
        let template: Rc<StructureTemplate> = gen.template(&location)?;
        let settings = make_settings(mirror, rotation);
        let inner = TemplatePiece::new(0, template, short_name, settings, template_position);
        Ok(Self {
            inner,
            short_name: short_name.to_string(),
            rotation,
            mirror,
            entities: Vec::new(),
        })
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

    pub fn mirror(&self) -> Mirror {
        self.mirror
    }

    pub fn template_name(&self) -> &str {
        &self.short_name
    }

    pub fn template_position(&self) -> (i32, i32, i32) {
        self.inner.template_position
    }

    pub fn template(&self) -> &Rc<StructureTemplate> {
        &self.inner.template
    }

    pub fn spawned_entities(&self) -> &[((i32, i32, i32), &'static str)] {
        &self.entities
    }

    /// `WoodlandMansionPiece.addAdditionalSaveData` : `Rot` et `Mi` en plus
    /// des champs `TemplateStructurePiece` (`TPX/TPY/TPZ/Template`).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::java_piece_nbt;
        use mc_anvil::nbt::Tag;
        let pos = self.inner.template_position;
        let fields = vec![
            ("TPX", Tag::Int(pos.0)),
            ("TPY", Tag::Int(pos.1)),
            ("TPZ", Tag::Int(pos.2)),
            ("Template", Tag::String(self.short_name.clone())),
            ("Rot", Tag::String(self.rotation.name().to_string())),
            ("Mi", Tag::String(self.mirror.name().to_string())),
        ];
        java_piece_nbt("minecraft:wmp", &self.inner.base, fields)
    }

    /// `WoodlandMansionPiece.postProcess` : place le template puis traite les
    /// marqueurs `DATA` (`Chest*`, `Mage`, `Warrior`, `Group of Allays`).
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        chunk_center: (i32, i32, i32),
    ) {
        let writable_copy = *writable;
        let rotation = self.rotation;
        let mut collected = std::mem::take(&mut self.entities);
        let mut handler = |metadata: &str,
                           pos: (i32, i32, i32),
                           world: &mut dyn StructureWorld,
                           rng: &mut Rng| {
            if metadata.starts_with("Chest") {
                let chest = crate::minecraft_data::id_by_name("chest").unwrap_or(0);
                let facing = if metadata == "ChestWest" {
                    Some(rotation.rotate_dir(Dir::West))
                } else if metadata == "ChestEast" {
                    Some(rotation.rotate_dir(Dir::East))
                } else if metadata == "ChestSouth" {
                    Some(rotation.rotate_dir(Dir::South))
                } else if metadata == "ChestNorth" {
                    Some(rotation.rotate_dir(Dir::North))
                } else {
                    None
                };
                let base_state = default_state(chest);
                let state = match facing {
                    Some(dir) => {
                        state_with(chest, &[("facing", dir_name(dir))]).unwrap_or(base_state)
                    }
                    None => base_state,
                };
                if writable_copy.is_inside(pos.0, pos.1, pos.2) {
                    world.set_state(pos.0, pos.1, pos.2, state);
                    world.set_chest_loot(pos.0, pos.1, pos.2, LOOT_TABLE);
                }
                return;
            }
            let kinds: Vec<&'static str> = match metadata {
                "Mage" => vec!["evoker"],
                "Warrior" => vec!["vindicator"],
                "Group of Allays" => {
                    let n = rng.next_int_bounded(3) + 1;
                    vec!["allay"; n as usize]
                }
                _ => return,
            };
            for kind in kinds {
                collected.push((pos, kind));
                if writable_copy.is_inside(pos.0, pos.1, pos.2) {
                    world.set_state(pos.0, pos.1, pos.2, 0);
                }
            }
        };
        self.inner
            .post_process(world, rng, writable, chunk_center, &mut handler);
        self.entities = collected;
    }
}

/// `WoodlandMansionPieces.generateMansion` : remplit `pieces` avec le manoir
/// complet pour `(pos, rotation)`.
pub fn generate_mansion(
    ctx: &mut GenContext<'_>,
    pos: (i32, i32, i32),
    rotation: Rotation,
    pieces: &mut Vec<super::Piece>,
) -> Result<(), String> {
    let gen = ctx.gen;
    let rng = &mut ctx.random;
    let grid = MansionGrid::new(rng);
    let mut placer = MansionPiecePlacer {
        start_x: grid.entrance_x + 1,
        start_y: grid.entrance_y + 1,
    };
    placer.create_mansion(gen, rng, pos, rotation, pieces, &grid)
}

/// `WoodlandMansionStructure.afterPlace` : piliers de cobblestone sous le
/// manoir pour combler les vides/liquides sous la base (boîte englobante du
/// start et `isInsidePiece`).
pub fn after_place(
    world: &mut dyn StructureWorld,
    pieces: &[super::Piece],
    chunk_box: &BoundingBox,
    min_y: i32,
) {
    if pieces.is_empty() {
        return;
    }
    let mut boxes: Vec<BoundingBox> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        boxes.push(piece.base().bounding_box);
    }
    let Some(first) = boxes.first().copied() else {
        return;
    };
    let mut bounding = first;
    for bb in &boxes[1..] {
        bounding.min_x = bounding.min_x.min(bb.min_x);
        bounding.min_y = bounding.min_y.min(bb.min_y);
        bounding.min_z = bounding.min_z.min(bb.min_z);
        bounding.max_x = bounding.max_x.max(bb.max_x);
        bounding.max_y = bounding.max_y.max(bb.max_y);
        bounding.max_z = bounding.max_z.max(bb.max_z);
    }
    let j = bounding.min_y;
    let cobble = crate::minecraft_data::id_by_name("cobblestone").unwrap_or(0);
    let cobble = default_state(cobble);
    for k in chunk_box.min_x..=chunk_box.max_x {
        for l in chunk_box.min_z..=chunk_box.max_z {
            let p = (k, j, l);
            let state = world.get_state(k, j, l);
            if !is_air_state(state)
                && bounding.is_inside(k, j, l)
                && boxes.iter().any(|b| b.is_inside(k, j, l))
            {
                let mut i1 = j - 1;
                while i1 > min_y {
                    let st = world.get_state(k, i1, l);
                    if !is_air_state(st) && !is_liquid_state(st) {
                        break;
                    }
                    world.set_state(k, i1, l, cobble);
                    i1 -= 1;
                }
            }
        }
    }
}

impl MansionPiecePlacer {
    fn add(
        &self,
        gen: &OverworldGenerator,
        name: &str,
        pos: (i32, i32, i32),
        rotation: Rotation,
        mirror: Mirror,
        pieces: &mut Vec<super::Piece>,
    ) -> Result<(), String> {
        let piece = WoodlandMansionPiece::new(gen, name, pos, rotation, mirror)?;
        pieces.push(super::Piece::WoodlandMansion(piece));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn create_mansion(
        &mut self,
        gen: &OverworldGenerator,
        rng: &mut Rng,
        pos: (i32, i32, i32),
        rotation: Rotation,
        pieces: &mut Vec<super::Piece>,
        grid: &MansionGrid,
    ) -> Result<(), String> {
        let base_grid = &grid.base_grid;
        let third_grid = &grid.third_floor_grid;

        let mut data = PlacementData {
            rotation,
            position: pos,
            wall_type: "wall_flat",
        };
        let mut data1 = PlacementData {
            rotation,
            position: pos,
            wall_type: "wall_flat",
        };
        self.entrance(gen, pieces, &mut data)?;
        data1.position = above(data.position, 8);
        data1.rotation = data.rotation;
        data1.wall_type = "wall_window";

        self.start_x = grid.entrance_x + 1;
        self.start_y = grid.entrance_y + 1;
        let i = grid.entrance_x + 1;
        let j = grid.entrance_y;
        self.traverse_outer_walls(
            gen,
            pieces,
            &mut data,
            base_grid,
            Dir::South,
            self.start_x,
            self.start_y,
            i,
            j,
        )?;
        self.traverse_outer_walls(
            gen,
            pieces,
            &mut data1,
            base_grid,
            Dir::South,
            self.start_x,
            self.start_y,
            i,
            j,
        )?;

        let mut data2 = PlacementData {
            rotation: data.rotation,
            position: above(data.position, 19),
            wall_type: "wall_window",
        };
        let mut flag = false;
        'outer: for k in 0..third_grid.height() {
            let mut l = third_grid.width() - 1;
            while l >= 0 {
                if MansionGrid::is_house(third_grid, l, k) {
                    data2.position = relative_rotated(
                        data2.position,
                        rotation,
                        Dir::South,
                        8 + (k - self.start_y) * 8,
                    );
                    data2.position = relative_rotated(
                        data2.position,
                        rotation,
                        Dir::East,
                        (l - self.start_x) * 8,
                    );
                    self.traverse_wall_piece(gen, pieces, &mut data2)?;
                    self.traverse_outer_walls(
                        gen,
                        pieces,
                        &mut data2,
                        third_grid,
                        Dir::South,
                        l,
                        k,
                        l,
                        k,
                    )?;
                    flag = true;
                    break 'outer;
                }
                l -= 1;
            }
        }
        let _ = flag;

        self.create_roof(
            gen,
            pieces,
            above(pos, 16),
            rotation,
            base_grid,
            Some(third_grid),
        )?;
        self.create_roof(gen, pieces, above(pos, 27), rotation, third_grid, None)?;

        let collections = [
            FloorRoomCollection::First,
            FloorRoomCollection::Second,
            FloorRoomCollection::Third,
        ];
        for (l2, collection) in collections.into_iter().enumerate() {
            let l2 = l2 as i32;
            let blockpos = above(pos, 8 * l2 + if l2 == 2 { 3 } else { 0 });
            let grid2 = &grid.floor_rooms[l2 as usize];
            let grid3 = if l2 == 2 { third_grid } else { base_grid };
            let carpet_south = if l2 == 0 {
                "carpet_south_1"
            } else {
                "carpet_south_2"
            };
            let carpet_west = if l2 == 0 {
                "carpet_west_1"
            } else {
                "carpet_west_2"
            };

            for i1 in 0..grid3.height() {
                for j1 in 0..grid3.width() {
                    if grid3.get(j1, i1) == CORRIDOR {
                        let mut blockpos1 = relative_rotated(
                            blockpos,
                            rotation,
                            Dir::South,
                            8 + (i1 - self.start_y) * 8,
                        );
                        blockpos1 = relative_rotated(
                            blockpos1,
                            rotation,
                            Dir::East,
                            (j1 - self.start_x) * 8,
                        );
                        self.add(
                            gen,
                            "corridor_floor",
                            blockpos1,
                            rotation,
                            Mirror::None,
                            pieces,
                        )?;
                        if grid3.get(j1, i1 - 1) == CORRIDOR
                            || (grid2.get(j1, i1 - 1) & ROOM_CORRIDOR_FLAG) == ROOM_CORRIDOR_FLAG
                        {
                            let p = above(relative_rotated(blockpos1, rotation, Dir::East, 1), 1);
                            self.add(gen, "carpet_north", p, rotation, Mirror::None, pieces)?;
                        }
                        if grid3.get(j1 + 1, i1) == CORRIDOR
                            || (grid2.get(j1 + 1, i1) & ROOM_CORRIDOR_FLAG) == ROOM_CORRIDOR_FLAG
                        {
                            let p = relative_rotated(blockpos1, rotation, Dir::South, 1);
                            let p = relative_rotated(p, rotation, Dir::East, 5);
                            let p = above(p, 1);
                            self.add(gen, "carpet_east", p, rotation, Mirror::None, pieces)?;
                        }
                        if grid3.get(j1, i1 + 1) == CORRIDOR
                            || (grid2.get(j1, i1 + 1) & ROOM_CORRIDOR_FLAG) == ROOM_CORRIDOR_FLAG
                        {
                            let p = relative_rotated(blockpos1, rotation, Dir::South, 5);
                            let p = relative_rotated(p, rotation, Dir::West, 1);
                            self.add(gen, carpet_south, p, rotation, Mirror::None, pieces)?;
                        }
                        if grid3.get(j1 - 1, i1) == CORRIDOR
                            || (grid2.get(j1 - 1, i1) & ROOM_CORRIDOR_FLAG) == ROOM_CORRIDOR_FLAG
                        {
                            let p = relative_rotated(blockpos1, rotation, Dir::West, 1);
                            let p = relative_rotated(p, rotation, Dir::North, 1);
                            self.add(gen, carpet_west, p, rotation, Mirror::None, pieces)?;
                        }
                    }
                }
            }

            let indoors_wall = if l2 == 0 {
                "indoors_wall_1"
            } else {
                "indoors_wall_2"
            };
            let indoors_door = if l2 == 0 {
                "indoors_door_1"
            } else {
                "indoors_door_2"
            };
            let mut list: Vec<Dir> = Vec::new();
            for k1 in 0..grid3.height() {
                for l1 in 0..grid3.width() {
                    let mut flag1 = l2 == 2 && grid3.get(l1, k1) == START_ROOM;
                    if grid3.get(l1, k1) == ROOM || flag1 {
                        let i2 = grid2.get(l1, k1);
                        let j2 = i2 & ROOM_TYPE_MASK;
                        let k2 = i2 & ROOM_ID_MASK;
                        flag1 = flag1 && (i2 & ROOM_CORRIDOR_FLAG) == ROOM_CORRIDOR_FLAG;
                        list.clear();
                        if (i2 & ROOM_DOOR_FLAG) == ROOM_DOOR_FLAG {
                            for direction in horizontal_directions() {
                                let step = direction.step();
                                if grid3.get(l1 + step.0, k1 + step.2) == CORRIDOR {
                                    list.push(direction);
                                }
                            }
                        }
                        let direction1 = if !list.is_empty() {
                            Some(list[rng.next_int_bounded(list.len() as i32) as usize])
                        } else if (i2 & ROOM_ORIGIN_FLAG) == ROOM_ORIGIN_FLAG {
                            Some(Dir::Up)
                        } else {
                            None
                        };

                        let mut blockpos3 = relative_rotated(
                            blockpos,
                            rotation,
                            Dir::South,
                            8 + (k1 - self.start_y) * 8,
                        );
                        blockpos3 = relative_rotated(
                            blockpos3,
                            rotation,
                            Dir::East,
                            -1 + (l1 - self.start_x) * 8,
                        );
                        if MansionGrid::is_house(grid3, l1 - 1, k1)
                            && !grid.is_room_id(grid3, l1 - 1, k1, l2 as usize, k2)
                        {
                            let name = if direction1 == Some(Dir::West) {
                                indoors_door
                            } else {
                                indoors_wall
                            };
                            self.add(gen, name, blockpos3, rotation, Mirror::None, pieces)?;
                        }
                        if grid3.get(l1 + 1, k1) == CORRIDOR && !flag1 {
                            let blockpos2 =
                                relative_rotated(blockpos3, rotation, Dir::East, 8);
                            let name = if direction1 == Some(Dir::East) {
                                indoors_door
                            } else {
                                indoors_wall
                            };
                            self.add(gen, name, blockpos2, rotation, Mirror::None, pieces)?;
                        }
                        if MansionGrid::is_house(grid3, l1, k1 + 1)
                            && !grid.is_room_id(grid3, l1, k1 + 1, l2 as usize, k2)
                        {
                            let mut blockpos4 =
                                relative_rotated(blockpos3, rotation, Dir::South, 7);
                            blockpos4 = relative_rotated(blockpos4, rotation, Dir::East, 7);
                            let name = if direction1 == Some(Dir::South) {
                                indoors_door
                            } else {
                                indoors_wall
                            };
                            self.add(
                                gen,
                                name,
                                blockpos4,
                                rotation.rotated(Rotation::Clockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if grid3.get(l1, k1 - 1) == CORRIDOR && !flag1 {
                            let mut blockpos5 =
                                relative_rotated(blockpos3, rotation, Dir::North, 1);
                            blockpos5 = relative_rotated(blockpos5, rotation, Dir::East, 7);
                            let name = if direction1 == Some(Dir::North) {
                                indoors_door
                            } else {
                                indoors_wall
                            };
                            self.add(
                                gen,
                                name,
                                blockpos5,
                                rotation.rotated(Rotation::Clockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        }

                        if j2 == ROOM_1X1 {
                            self.add_room_1x1(
                                gen,
                                rng,
                                pieces,
                                blockpos3,
                                rotation,
                                direction1,
                                collection,
                            )?;
                        } else if j2 == ROOM_1X2 && direction1.is_some() {
                            let direction3 = grid
                                .get_1x2_room_direction(grid3, l1, k1, l2 as usize, k2);
                            let flag2 = (i2 & ROOM_STAIRS_FLAG) == ROOM_STAIRS_FLAG;
                            self.add_room_1x2(
                                gen,
                                rng,
                                pieces,
                                blockpos3,
                                rotation,
                                direction3,
                                direction1,
                                collection,
                                flag2,
                            )?;
                        } else if j2 == ROOM_2X2
                            && direction1.is_some()
                            && direction1 != Some(Dir::Up)
                        {
                            let door = direction1.unwrap();
                            let mut direction2 = clockwise(door);
                            let step = direction2.step();
                            if !grid.is_room_id(
                                grid3,
                                l1 + step.0,
                                k1 + step.2,
                                l2 as usize,
                                k2,
                            ) {
                                direction2 = direction2.opposite();
                            }
                            self.add_room_2x2(
                                gen,
                                rng,
                                pieces,
                                blockpos3,
                                rotation,
                                direction2,
                                door,
                                collection,
                            )?;
                        } else if j2 == ROOM_2X2 && direction1 == Some(Dir::Up) {
                            self.add_room_2x2_secret(
                                gen,
                                rng,
                                pieces,
                                blockpos3,
                                rotation,
                                collection,
                            )?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn traverse_outer_walls(
        &self,
        gen: &OverworldGenerator,
        pieces: &mut Vec<super::Piece>,
        data: &mut PlacementData,
        grid: &SimpleGrid,
        initial_dir: Dir,
        start_i: i32,
        start_j: i32,
        target_i: i32,
        target_j: i32,
    ) -> Result<(), String> {
        let mut i = start_i;
        let mut j = start_j;
        let mut dir = initial_dir;
        loop {
            let step = dir.step();
            if !MansionGrid::is_house(grid, i + step.0, j + step.2) {
                self.traverse_turn(gen, pieces, data)?;
                dir = clockwise(dir);
                if i != target_i || j != target_j || initial_dir != dir {
                    self.traverse_wall_piece(gen, pieces, data)?;
                }
            } else {
                let ccw = counter_clockwise(dir);
                let cstep = ccw.step();
                let step = dir.step();
                if MansionGrid::is_house(grid, i + step.0, j + step.2)
                    && MansionGrid::is_house(
                        grid,
                        i + step.0 + cstep.0,
                        j + step.2 + cstep.2,
                    )
                {
                    self.traverse_inner_turn(data);
                    i += step.0;
                    j += step.2;
                    dir = ccw;
                } else {
                    i += step.0;
                    j += step.2;
                    if i != target_i || j != target_j || initial_dir != dir {
                        self.traverse_wall_piece(gen, pieces, data)?;
                    }
                }
            }
            if i == target_i && j == target_j && initial_dir == dir {
                break;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn create_roof(
        &self,
        gen: &OverworldGenerator,
        pieces: &mut Vec<super::Piece>,
        pos: (i32, i32, i32),
        rotation: Rotation,
        grid: &SimpleGrid,
        upper: Option<&SimpleGrid>,
    ) -> Result<(), String> {
        for i in 0..grid.height() {
            for j in 0..grid.width() {
                let mut p =
                    relative_rotated(pos, rotation, Dir::South, 8 + (i - self.start_y) * 8);
                p = relative_rotated(p, rotation, Dir::East, (j - self.start_x) * 8);
                let flag = upper
                    .map(|u| MansionGrid::is_house(u, j, i))
                    .unwrap_or(false);
                if MansionGrid::is_house(grid, j, i) && !flag {
                    self.add(gen, "roof", above(p, 3), rotation, Mirror::None, pieces)?;
                    if !MansionGrid::is_house(grid, j + 1, i) {
                        let p1 = relative_rotated(p, rotation, Dir::East, 6);
                        self.add(gen, "roof_front", p1, rotation, Mirror::None, pieces)?;
                    }
                    if !MansionGrid::is_house(grid, j - 1, i) {
                        let mut p5 = relative_rotated(p, rotation, Dir::East, 0);
                        p5 = relative_rotated(p5, rotation, Dir::South, 7);
                        self.add(
                            gen,
                            "roof_front",
                            p5,
                            rotation.rotated(Rotation::Clockwise180),
                            Mirror::None,
                            pieces,
                        )?;
                    }
                    if !MansionGrid::is_house(grid, j, i - 1) {
                        let p6 = relative_rotated(p, rotation, Dir::West, 1);
                        self.add(
                            gen,
                            "roof_front",
                            p6,
                            rotation.rotated(Rotation::CounterClockwise90),
                            Mirror::None,
                            pieces,
                        )?;
                    }
                    if !MansionGrid::is_house(grid, j, i + 1) {
                        let mut p7 = relative_rotated(p, rotation, Dir::East, 6);
                        p7 = relative_rotated(p7, rotation, Dir::South, 6);
                        self.add(
                            gen,
                            "roof_front",
                            p7,
                            rotation.rotated(Rotation::Clockwise90),
                            Mirror::None,
                            pieces,
                        )?;
                    }
                }
            }
        }

        if let Some(upper) = upper {
            for k in 0..grid.height() {
                for i1 in 0..grid.width() {
                    let mut p =
                        relative_rotated(pos, rotation, Dir::South, 8 + (k - self.start_y) * 8);
                    p = relative_rotated(p, rotation, Dir::East, (i1 - self.start_x) * 8);
                    let flag1 = MansionGrid::is_house(upper, i1, k);
                    if MansionGrid::is_house(grid, i1, k) && flag1 {
                        if !MansionGrid::is_house(grid, i1 + 1, k) {
                            let p8 = relative_rotated(p, rotation, Dir::East, 7);
                            self.add(
                                gen,
                                "small_wall",
                                p8,
                                rotation,
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if !MansionGrid::is_house(grid, i1 - 1, k) {
                            let mut p9 = relative_rotated(p, rotation, Dir::West, 1);
                            p9 = relative_rotated(p9, rotation, Dir::South, 6);
                            self.add(
                                gen,
                                "small_wall",
                                p9,
                                rotation.rotated(Rotation::Clockwise180),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if !MansionGrid::is_house(grid, i1, k - 1) {
                            let mut p10 = relative_rotated(p, rotation, Dir::West, 0);
                            p10 = relative_rotated(p10, rotation, Dir::North, 1);
                            self.add(
                                gen,
                                "small_wall",
                                p10,
                                rotation.rotated(Rotation::CounterClockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if !MansionGrid::is_house(grid, i1, k + 1) {
                            let mut p11 = relative_rotated(p, rotation, Dir::East, 6);
                            p11 = relative_rotated(p11, rotation, Dir::South, 7);
                            self.add(
                                gen,
                                "small_wall",
                                p11,
                                rotation.rotated(Rotation::Clockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if !MansionGrid::is_house(grid, i1 + 1, k) {
                            if !MansionGrid::is_house(grid, i1, k - 1) {
                                let mut p12 = relative_rotated(p, rotation, Dir::East, 7);
                                p12 = relative_rotated(p12, rotation, Dir::North, 2);
                                self.add(
                                    gen,
                                    "small_wall_corner",
                                    p12,
                                    rotation,
                                    Mirror::None,
                                    pieces,
                                )?;
                            }
                            if !MansionGrid::is_house(grid, i1, k + 1) {
                                let mut p13 = relative_rotated(p, rotation, Dir::East, 8);
                                p13 = relative_rotated(p13, rotation, Dir::South, 7);
                                self.add(
                                    gen,
                                    "small_wall_corner",
                                    p13,
                                    rotation.rotated(Rotation::Clockwise90),
                                    Mirror::None,
                                    pieces,
                                )?;
                            }
                        }
                        if !MansionGrid::is_house(grid, i1 - 1, k) {
                            if !MansionGrid::is_house(grid, i1, k - 1) {
                                let mut p14 = relative_rotated(p, rotation, Dir::West, 2);
                                p14 = relative_rotated(p14, rotation, Dir::North, 1);
                                self.add(
                                    gen,
                                    "small_wall_corner",
                                    p14,
                                    rotation.rotated(Rotation::CounterClockwise90),
                                    Mirror::None,
                                    pieces,
                                )?;
                            }
                            if !MansionGrid::is_house(grid, i1, k + 1) {
                                let mut p15 = relative_rotated(p, rotation, Dir::West, 1);
                                p15 = relative_rotated(p15, rotation, Dir::South, 8);
                                self.add(
                                    gen,
                                    "small_wall_corner",
                                    p15,
                                    rotation.rotated(Rotation::Clockwise180),
                                    Mirror::None,
                                    pieces,
                                )?;
                            }
                        }
                    }
                }
            }
        }

        for l in 0..grid.height() {
            for j1 in 0..grid.width() {
                let mut p = relative_rotated(pos, rotation, Dir::South, 8 + (l - self.start_y) * 8);
                p = relative_rotated(p, rotation, Dir::East, (j1 - self.start_x) * 8);
                let flag2 = upper
                    .map(|u| MansionGrid::is_house(u, j1, l))
                    .unwrap_or(false);
                if MansionGrid::is_house(grid, j1, l) && !flag2 {
                    if !MansionGrid::is_house(grid, j1 + 1, l) {
                        let p16 = relative_rotated(p, rotation, Dir::East, 6);
                        if !MansionGrid::is_house(grid, j1, l + 1) {
                            let p2 = relative_rotated(p16, rotation, Dir::South, 6);
                            self.add(
                                gen,
                                "roof_corner",
                                p2,
                                rotation,
                                Mirror::None,
                                pieces,
                            )?;
                        } else if MansionGrid::is_house(grid, j1 + 1, l + 1) {
                            let p18 = relative_rotated(p16, rotation, Dir::South, 5);
                            self.add(
                                gen,
                                "roof_inner_corner",
                                p18,
                                rotation,
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if !MansionGrid::is_house(grid, j1, l - 1) {
                            self.add(
                                gen,
                                "roof_corner",
                                p16,
                                rotation.rotated(Rotation::CounterClockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        } else if MansionGrid::is_house(grid, j1 + 1, l - 1) {
                            let mut p19 = relative_rotated(p, rotation, Dir::East, 9);
                            p19 = relative_rotated(p19, rotation, Dir::North, 2);
                            self.add(
                                gen,
                                "roof_inner_corner",
                                p19,
                                rotation.rotated(Rotation::Clockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                    }
                    if !MansionGrid::is_house(grid, j1 - 1, l) {
                        let mut p17 = relative_rotated(p, rotation, Dir::East, 0);
                        p17 = relative_rotated(p17, rotation, Dir::South, 0);
                        if !MansionGrid::is_house(grid, j1, l + 1) {
                            let p20 = relative_rotated(p17, rotation, Dir::South, 6);
                            self.add(
                                gen,
                                "roof_corner",
                                p20,
                                rotation.rotated(Rotation::Clockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        } else if MansionGrid::is_house(grid, j1 - 1, l + 1) {
                            let mut p21 = relative_rotated(p17, rotation, Dir::South, 8);
                            p21 = relative_rotated(p21, rotation, Dir::West, 3);
                            self.add(
                                gen,
                                "roof_inner_corner",
                                p21,
                                rotation.rotated(Rotation::CounterClockwise90),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                        if !MansionGrid::is_house(grid, j1, l - 1) {
                            self.add(
                                gen,
                                "roof_corner",
                                p17,
                                rotation.rotated(Rotation::Clockwise180),
                                Mirror::None,
                                pieces,
                            )?;
                        } else if MansionGrid::is_house(grid, j1 - 1, l - 1) {
                            let p22 = relative_rotated(p17, rotation, Dir::South, 1);
                            self.add(
                                gen,
                                "roof_inner_corner",
                                p22,
                                rotation.rotated(Rotation::Clockwise180),
                                Mirror::None,
                                pieces,
                            )?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn entrance(
        &self,
        gen: &OverworldGenerator,
        pieces: &mut Vec<super::Piece>,
        data: &mut PlacementData,
    ) -> Result<(), String> {
        let direction = data.rotation.rotate_dir(Dir::West);
        let p = relative_rotated(data.position, data.rotation, direction, 9);
        self.add(gen, "entrance", p, data.rotation, Mirror::None, pieces)?;
        data.position = relative_rotated(data.position, data.rotation, Dir::South, 16);
        Ok(())
    }

    fn traverse_wall_piece(
        &self,
        gen: &OverworldGenerator,
        pieces: &mut Vec<super::Piece>,
        data: &mut PlacementData,
    ) -> Result<(), String> {
        let p = relative_rotated(data.position, data.rotation, Dir::East, 7);
        self.add(gen, data.wall_type, p, data.rotation, Mirror::None, pieces)?;
        data.position = relative_rotated(data.position, data.rotation, Dir::South, 8);
        Ok(())
    }

    fn traverse_turn(
        &self,
        gen: &OverworldGenerator,
        pieces: &mut Vec<super::Piece>,
        data: &mut PlacementData,
    ) -> Result<(), String> {
        data.position = relative_rotated(data.position, data.rotation, Dir::South, -1);
        self.add(
            gen,
            "wall_corner",
            data.position,
            data.rotation,
            Mirror::None,
            pieces,
        )?;
        data.position = relative_rotated(data.position, data.rotation, Dir::South, -7);
        data.position = relative_rotated(data.position, data.rotation, Dir::West, -6);
        data.rotation = data.rotation.rotated(Rotation::Clockwise90);
        Ok(())
    }

    fn traverse_inner_turn(&self, data: &mut PlacementData) {
        data.position = relative_rotated(data.position, data.rotation, Dir::South, 6);
        data.position = relative_rotated(data.position, data.rotation, Dir::East, 8);
        data.rotation = data.rotation.rotated(Rotation::CounterClockwise90);
    }

    fn add_room_1x1(
        &self,
        gen: &OverworldGenerator,
        rng: &mut Rng,
        pieces: &mut Vec<super::Piece>,
        pos: (i32, i32, i32),
        rotation: Rotation,
        door: Option<Dir>,
        collection: FloorRoomCollection,
    ) -> Result<(), String> {
        let mut local_rotation = Rotation::None;
        let mut name = collection.get_1x1(rng);
        if door != Some(Dir::East) {
            if door == Some(Dir::North) {
                local_rotation = local_rotation.rotated(Rotation::CounterClockwise90);
            } else if door == Some(Dir::West) {
                local_rotation = local_rotation.rotated(Rotation::Clockwise180);
            } else if door == Some(Dir::South) {
                local_rotation = local_rotation.rotated(Rotation::Clockwise90);
            } else {
                name = collection.get_1x1_secret(rng);
            }
        }
        let blockpos = get_zero_position_with_transform(
            (1, 0, 0),
            Mirror::None,
            local_rotation,
            7,
            7,
        );
        let final_rotation = local_rotation.rotated(rotation);
        let blockpos = block_pos_rotate(blockpos, rotation);
        let blockpos1 = (pos.0 + blockpos.0, pos.1, pos.2 + blockpos.2);
        self.add(
            gen,
            &name,
            blockpos1,
            final_rotation,
            Mirror::None,
            pieces,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn add_room_1x2(
        &self,
        gen: &OverworldGenerator,
        rng: &mut Rng,
        pieces: &mut Vec<super::Piece>,
        pos: (i32, i32, i32),
        rotation: Rotation,
        room_dir: Option<Dir>,
        door: Option<Dir>,
        collection: FloorRoomCollection,
        stairs: bool,
    ) -> Result<(), String> {
        let (Some(door), Some(room_dir)) = (door, room_dir) else {
            return Ok(());
        };
        let mut p = pos;
        let mut r = rotation;
        let mut mirror = Mirror::None;
        let mut kind = 0u8; // 0 = side, 1 = front, 2 = secret
        use Dir::*;
        match (door, room_dir) {
            (East, South) => {
                p = relative_rotated(p, rotation, Dir::East, 1);
                kind = 0;
            }
            (East, North) => {
                p = relative_rotated(p, rotation, Dir::East, 1);
                p = relative_rotated(p, rotation, Dir::South, 6);
                mirror = Mirror::LeftRight;
                kind = 0;
            }
            (West, North) => {
                p = relative_rotated(p, rotation, Dir::East, 7);
                p = relative_rotated(p, rotation, Dir::South, 6);
                r = rotation.rotated(Rotation::Clockwise180);
                kind = 0;
            }
            (West, South) => {
                p = relative_rotated(p, rotation, Dir::East, 7);
                mirror = Mirror::FrontBack;
                kind = 0;
            }
            (South, East) => {
                p = relative_rotated(p, rotation, Dir::East, 1);
                r = rotation.rotated(Rotation::Clockwise90);
                mirror = Mirror::LeftRight;
                kind = 0;
            }
            (South, West) => {
                p = relative_rotated(p, rotation, Dir::East, 7);
                r = rotation.rotated(Rotation::Clockwise90);
                kind = 0;
            }
            (North, West) => {
                p = relative_rotated(p, rotation, Dir::East, 7);
                p = relative_rotated(p, rotation, Dir::South, 6);
                r = rotation.rotated(Rotation::Clockwise90);
                mirror = Mirror::FrontBack;
                kind = 0;
            }
            (North, East) => {
                p = relative_rotated(p, rotation, Dir::East, 1);
                p = relative_rotated(p, rotation, Dir::South, 6);
                r = rotation.rotated(Rotation::CounterClockwise90);
                kind = 0;
            }
            (South, North) => {
                p = relative_rotated(p, rotation, Dir::East, 1);
                p = relative_rotated(p, rotation, Dir::North, 8);
                kind = 1;
            }
            (North, South) => {
                p = relative_rotated(p, rotation, Dir::East, 7);
                p = relative_rotated(p, rotation, Dir::South, 14);
                r = rotation.rotated(Rotation::Clockwise180);
                kind = 1;
            }
            (West, East) => {
                p = relative_rotated(p, rotation, Dir::East, 15);
                r = rotation.rotated(Rotation::Clockwise90);
                kind = 1;
            }
            (East, West) => {
                p = relative_rotated(p, rotation, Dir::West, 7);
                p = relative_rotated(p, rotation, Dir::South, 6);
                r = rotation.rotated(Rotation::CounterClockwise90);
                kind = 1;
            }
            (Up, East) => {
                p = relative_rotated(p, rotation, Dir::East, 15);
                r = rotation.rotated(Rotation::Clockwise90);
                kind = 2;
            }
            (Up, South) => {
                p = relative_rotated(p, rotation, Dir::East, 1);
                p = relative_rotated(p, rotation, Dir::North, 0);
                kind = 2;
            }
            _ => return Ok(()),
        }
        let name = match kind {
            0 => collection.get_1x2_side_entrance(rng, stairs),
            1 => collection.get_1x2_front_entrance(rng, stairs),
            _ => collection.get_1x2_secret(rng),
        };
        self.add(gen, &name, p, r, mirror, pieces)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_room_2x2(
        &self,
        gen: &OverworldGenerator,
        rng: &mut Rng,
        pieces: &mut Vec<super::Piece>,
        pos: (i32, i32, i32),
        rotation: Rotation,
        adj: Dir,
        door: Dir,
        collection: FloorRoomCollection,
    ) -> Result<(), String> {
        use Dir::*;
        let mut i = 0;
        let mut j = 0;
        let mut r = rotation;
        let mut mirror = Mirror::None;
        match (door, adj) {
            (East, South) => {
                i = -7;
            }
            (East, North) => {
                i = -7;
                j = 6;
                mirror = Mirror::LeftRight;
            }
            (North, East) => {
                i = 1;
                j = 14;
                r = rotation.rotated(Rotation::CounterClockwise90);
            }
            (North, West) => {
                i = 7;
                j = 14;
                r = rotation.rotated(Rotation::CounterClockwise90);
                mirror = Mirror::LeftRight;
            }
            (South, West) => {
                i = 7;
                j = -8;
                r = rotation.rotated(Rotation::Clockwise90);
            }
            (South, East) => {
                i = 1;
                j = -8;
                r = rotation.rotated(Rotation::Clockwise90);
                mirror = Mirror::LeftRight;
            }
            (West, North) => {
                i = 15;
                j = 6;
                r = rotation.rotated(Rotation::Clockwise180);
            }
            (West, South) => {
                i = 15;
                mirror = Mirror::FrontBack;
            }
            _ => {}
        }
        let mut p = relative_rotated(pos, rotation, Dir::East, i);
        p = relative_rotated(p, rotation, Dir::South, j);
        let name = collection.get_2x2(rng);
        self.add(gen, &name, p, r, mirror, pieces)
    }

    fn add_room_2x2_secret(
        &self,
        gen: &OverworldGenerator,
        rng: &mut Rng,
        pieces: &mut Vec<super::Piece>,
        pos: (i32, i32, i32),
        rotation: Rotation,
        collection: FloorRoomCollection,
    ) -> Result<(), String> {
        let p = relative_rotated(pos, rotation, Dir::East, 1);
        let _ = rng;
        let name = collection.get_2x2_secret();
        self.add(gen, &name, p, rotation, Mirror::None, pieces)
    }
}

/// `WoodlandMansionPieces.generateMansion` : variante autonome (sans contexte
/// de génération) utilisée par les tests.
pub fn generate_mansion_with(
    gen: &OverworldGenerator,
    rng: &mut Rng,
    pos: (i32, i32, i32),
    rotation: Rotation,
    pieces: &mut Vec<super::Piece>,
) -> Result<(), String> {
    let grid = MansionGrid::new(rng);
    let mut placer = MansionPiecePlacer {
        start_x: grid.entrance_x + 1,
        start_y: grid.entrance_y + 1,
    };
    placer.create_mansion(gen, rng, pos, rotation, pieces, &grid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::dimension::Dimension;
    use crate::world::gen::rng::Rng;

    fn data() {
        assert!(crate::minecraft_data::init(), "données requises");
    }

    fn overworld(seed: i64) -> Rc<OverworldGenerator> {
        crate::world::gen::world_gen_rc_dim(seed, Dimension::Overworld).expect("générateur")
    }

    #[test]
    fn grille_manoir_dimensions_et_entree() {
        let mut rng = Rng::legacy_seed(42);
        let grid = MansionGrid::new(&mut rng);
        assert_eq!(grid.base_grid.width(), 11);
        assert_eq!(grid.base_grid.height(), 11);
        assert_eq!(grid.entrance_x, 7);
        assert_eq!(grid.entrance_y, 4);
        assert_eq!(grid.base_grid.get(7, 4), START_ROOM);
        assert_eq!(grid.base_grid.get(6, 4), ROOM);
        assert_eq!(grid.base_grid.get(9, 2), BLOCKED);
        // Au moins quelques salles identifiées sur les deux étages.
        let mut rooms = 0;
        for i in 0..11 {
            for j in 0..11 {
                if (grid.floor_rooms[0].get(j, i) & ROOM_ID_MASK) >= 10 {
                    rooms += 1;
                }
            }
        }
        assert!(rooms > 0, "salles du rez-de-chaussée");
        // Grille du 3e étage : 11×11, valeurs valides.
        assert_eq!(grid.third_floor_grid.width(), 11);
        assert_eq!(grid.third_floor_grid.height(), 11);
    }

    #[test]
    fn grille_simple_bornes_et_edges() {
        let mut g = SimpleGrid::new(3, 4, 5);
        assert_eq!(g.get(-1, 0), 5);
        assert_eq!(g.get(3, 0), 5);
        assert_eq!(g.get(0, 4), 5);
        g.set(1, 1, 2);
        assert_eq!(g.get(1, 1), 2);
        g.set(9, 9, 7);
        assert_eq!(g.get(9, 9), 5);
        g.setif(1, 1, 2, 3);
        assert_eq!(g.get(1, 1), 3);
        g.setif(1, 1, 2, 4);
        assert_eq!(g.get(1, 1), 3);
        assert!(g.edges_to(0, 1, 3));
        assert!(g.edges_to(2, 1, 3));
        assert!(g.edges_to(1, 0, 3));
        assert!(g.edges_to(1, 2, 3));
        assert!(!g.edges_to(1, 1, 3));
    }

    #[test]
    fn zero_position_transform_et_rotations() {
        assert_eq!(
            get_zero_position_with_transform((1, 0, 0), Mirror::None, Rotation::None, 7, 7),
            (1, 0, 0)
        );
        assert_eq!(
            get_zero_position_with_transform(
                (1, 0, 0),
                Mirror::None,
                Rotation::Clockwise90,
                7,
                7
            ),
            (7, 0, 0)
        );
        assert_eq!(
            get_zero_position_with_transform(
                (1, 0, 0),
                Mirror::None,
                Rotation::Clockwise180,
                7,
                7
            ),
            (7, 0, 6)
        );
        assert_eq!(
            get_zero_position_with_transform(
                (1, 0, 0),
                Mirror::None,
                Rotation::CounterClockwise90,
                7,
                7
            ),
            (1, 0, 6)
        );
        assert_eq!(
            block_pos_rotate((1, 2, 3), Rotation::Clockwise90),
            (-3, 2, 1)
        );
        assert_eq!(
            block_pos_rotate((1, 2, 3), Rotation::CounterClockwise90),
            (3, 2, -1)
        );
    }

    #[test]
    fn generate_mansion_deterministe_et_templates_valides() {
        data();
        let gen = overworld(42);
        let mut rng_a = Rng::legacy_seed(0x1234_5678);
        let mut rng_b = Rng::legacy_seed(0x1234_5678);
        let mut a = Vec::new();
        let mut b = Vec::new();
        generate_mansion_with(&gen, &mut rng_a, (80, 70, 80), Rotation::None, &mut a)
            .expect("manoir");
        generate_mansion_with(&gen, &mut rng_b, (80, 70, 80), Rotation::None, &mut b)
            .expect("manoir");
        assert_eq!(a.len(), b.len(), "déterminisme");
        assert!(a.len() > 50, "manoir multi-pièces ({})", a.len());
        let names: Vec<&str> = a
            .iter()
            .map(|p| match p {
                super::super::Piece::WoodlandMansion(m) => m.template_name(),
                other => panic!("pièce non manoir : {:?}", other.java_id()),
            })
            .collect();
        assert!(names.contains(&"entrance"));
        assert!(names.contains(&"wall_flat"));
        assert!(names.contains(&"wall_window"));
        assert!(names.contains(&"corridor_floor"));
        assert!(names.contains(&"roof"));
        for piece in &a {
            assert_eq!(piece.java_id(), "minecraft:wmp");
            let base = piece.base();
            assert!(base.bounding_box.x_span() > 0);
            assert!(base.bounding_box.y_span() > 0);
            assert!(base.bounding_box.z_span() > 0);
            match piece.java_nbt() {
                mc_anvil::nbt::Tag::Compound(entries) => {
                    assert!(entries.iter().any(|(k, _)| k == "Template"));
                    assert!(entries.iter().any(|(k, _)| k == "Rot"));
                    assert!(entries.iter().any(|(k, _)| k == "Mi"));
                }
                _ => panic!("NBT compound attendu"),
            }
        }
        // Les quatre rotations produisent un manoir non vide et non trivial.
        for rotation in [
            Rotation::None,
            Rotation::Clockwise90,
            Rotation::Clockwise180,
            Rotation::CounterClockwise90,
        ] {
            let mut rng = Rng::legacy_seed(99);
            let mut pieces = Vec::new();
            generate_mansion_with(&gen, &mut rng, (0, 70, 0), rotation, &mut pieces)
                .expect("manoir");
            assert!(!pieces.is_empty());
        }
    }

    #[test]
    fn settings_ignore_structure_block_et_entites() {
        let settings = make_settings(Mirror::LeftRight, Rotation::Clockwise90);
        assert!(settings.ignore_entities);
        assert_eq!(settings.mirror, Mirror::LeftRight);
        assert_eq!(settings.rotation, Rotation::Clockwise90);
        assert!(!settings.processors.is_empty());
    }

    #[test]
    fn marqueurs_et_chests_du_manoir() {
        data();
        let gen = overworld(42);
        let mut rng = Rng::legacy_seed(12345);
        let mut pieces = Vec::new();
        generate_mansion_with(&gen, &mut rng, (80, 70, 80), Rotation::None, &mut pieces)
            .expect("manoir");
        // Les templates portent des marqueurs Chest* et Mage/Warrior/Allays.
        let structure_block = crate::minecraft_data::id_by_name("structure_block").unwrap();
        let mut has_chest = false;
        let mut has_mage = false;
        let mut has_warrior = false;
        let mut has_allays = false;
        for piece in &pieces {
            let m = match piece {
                super::super::Piece::WoodlandMansion(m) => m,
                _ => continue,
            };
            for (x, y, z, _, nbt) in m
                .template()
                .filter_blocks(m.template_position(), &m.inner.settings, structure_block)
            {
                let _ = (x, y, z);
                let Some(nbt) = nbt else { continue };
                if nbt.string("mode") != Some("DATA") {
                    continue;
                }
                let md = nbt.string("metadata").unwrap_or("");
                if md.starts_with("Chest") {
                    has_chest = true;
                } else if md == "Mage" {
                    has_mage = true;
                } else if md == "Warrior" {
                    has_warrior = true;
                } else if md == "Group of Allays" {
                    has_allays = true;
                }
            }
        }
        assert!(has_chest, "marqueurs de coffre dans les templates");
        assert!(has_mage, "marqueur Mage");
        assert!(has_warrior, "marqueur Warrior");
        assert!(has_allays, "marqueur Group of Allays");
    }
}
