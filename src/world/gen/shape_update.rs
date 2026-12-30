//! Mises à jour de forme aux bords des volumes de génération :
//! `StructureTemplate.updateShapeAtEdge`, `Block.updateFromNeighbourShapes` et
//! `BlockState.updateShape` (1.20.1).
//!
//! Références Java (`mcp_reborn/src/main/java/net/minecraft/...`) :
//! - `world/level/levelgen/structure/templatesystem/StructureTemplate.java`
//!   (`updateShapeAtEdge` : faces du `DiscreteVoxelShape`, mise à jour des deux
//!   côtés de chaque face dans l'ordre `NONE`/`FORWARD`/`BACKWARD`, état mis à
//!   jour transmis au second côté) ;
//! - `world/level/block/Block.java` (`updateFromNeighbourShapes` :
//!   `UPDATE_SHAPE_ORDER = WEST, EAST, NORTH, SOUTH, DOWN, UP`) ;
//! - `world/phys/shapes/DiscreteVoxelShape.java` + `core/AxisCycle.java`
//!   (`forAllFaces` / `forAllAxisFaces`) ;
//! - `world/level/block/state/BlockBehaviour.java` (`updateShape` par défaut :
//!   identité) et les surcharges de blocs portées ci-dessous.
//!
//! Portés (comportement d'état immédiat ; les `scheduleTick` éventuels sont
//! sans effet au worldgen, aucun ordonnanceur de ticks n'existant dans la
//! région de génération) :
//! - connexions : `FenceBlock`, `WallBlock`, `IronBarsBlock` (barrières,
//!   murets, barreaux/vitres), `FenceGateBlock` (`in_wall`), `VineBlock`,
//!   `MultifaceBlock` (`glow_lichen`, `sculk_vein`), `ChorusPlantBlock`,
//!   `HugeMushroomBlock` ;
//! - formes : `StairBlock` (`shape`), `ChestBlock` (coffres doubles `type`),
//!   `BedBlock` (`occupied` + demi absent → air), `DoorBlock` (demi +
//!   propagation des propriétés), `DoublePlantBlock` (demi), `SnowyDirtBlock`
//!   (`snowy`) ;
//! - survie : `TorchBlock`/`WallTorchBlock` (et torches de redstone),
//!   `BannerBlock`/`WallBannerBlock`, `StandingSignBlock`/`WallSignBlock`,
//!   `LanternBlock`, `LadderBlock`, `CocoaBlock`, `BellBlock` (attachements
//!   simple/double mur), `CampfireBlock` (`signal_fire`), `SnowLayerBlock`,
//!   `CarpetBlock` (laine + `moss_carpet`), `BushBlock` et sous-classes
//!   (fleurs, pousses, fougères, herbes hautes, champignons, racines du
//!   Nether, fungus, `dead_bush`, `lily_pad`, cultures/tiges attachées,
//!   `attached_melon_stem`/`attached_pumpkin_stem`, `mangrove_propagule`),
//!   `SeaPickleBlock`, `BasePressurePlateBlock`, `FlowerPotBlock` (le
//!   `canSurvive` de `FlowerPotBlock` 1.20.1 hérite de `Block` et renvoie
//!   `true` : `updateShape` est donc identité, comme Java), `CakeBlock`/
//!   `CandleCakeBlock`, `BigDripleafBlock`, `HangingRootsBlock`,
//!   `SporeBlossomBlock`, `CeilingHangingSignBlock`, `WallHangingSignBlock`.
//!
//! Écart documenté : `BlockState.getBlockSupportShape` n'est pas exposé par le
//! registre Prismarine ; `is_face_sturdy` utilise les formes de collision
//! (`blockCollisionBoxes.json` / `blockCollisionShapes.json`) avec les
//! exceptions 1.20.1 utiles : feuilles → support vide, `soul_sand`/`mud` →
//! support plein, `snow` → forme `SHAPE_BY_LAYER[layers]`. `SupportType.CENTER`
//! et `RIGID` sont évalués sur ces mêmes boîtes (`face_slice_contains`).
//! `RedStoneWireBlock`/`RepeaterBlock`/`NoteBlock.updateShape` ne sont pas
//! appelés par les emplacements Vanilla où `updateShapeAtEdge` tourne : les
//! structures jigsaw posent `knownShape = true` (`SinglePoolElement`), les
//! arbres et les templates non-jigsaw ne contiennent pas ces blocs.
//! `MushroomBlock.canSurvive` (lumière brute < 13 hors blocs
//! `mushroom_grow_block`) ignore la composante lumière au worldgen (aucun
//! moteur de lumière dans la région de génération) et utilise
//! `is_solid_render` approché par collision pleine + `transparent == false`.


use super::block_predicate::Dir;
use super::blocks::BLOCK_AIR;
use super::feature::WorldGenRegion;
use super::structure::piece::StructureWorld;
use super::tags;
use crate::minecraft_data::block_name;
use crate::world::world::World;
use crate::physics::collision::block_collision_boxes_for_state;
use crate::world::block::{block_of_state, is_air_state, property, state_with_over};
use crate::world::block_model::{face_slice_contains, is_face_full};
use crate::world::chunk::Face;

/// Vue en lecture/écriture de blocs utilisée par les mises à jour de forme.
pub trait ShapeWorld {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16;
    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16);
}

impl ShapeWorld for dyn StructureWorld + '_ {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        StructureWorld::get_state(self, x, y, z)
    }
    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        StructureWorld::set_state(self, x, y, z, state)
    }
}

/// Vue **lecture seule** d'un `World` vivant pour `updateShape` /
/// `updateFromNeighbourShapes` (`Block.updateFromNeighbourShapes` sur une
/// édition de bloc). `updateShape` est pur et n'appelle jamais `set_state` ;
/// l'écriture des états mis à jour est faite par l'appelant.
pub struct ReadOnlyShapeWorld<'a>(pub &'a World);

impl ShapeWorld for ReadOnlyShapeWorld<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        self.0.get_state_world(x, y, z)
    }
    fn set_state(&mut self, _x: i32, _y: i32, _z: i32, _state: u16) {}
}

impl ShapeWorld for WorldGenRegion<'_> {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
        WorldGenRegion::get_state(self, x, y, z)
    }
    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let _ = WorldGenRegion::set_state(self, x, y, z, state);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Directions
// ─────────────────────────────────────────────────────────────────────────────

fn dir_from_name(name: &str) -> Option<Dir> {
    Some(match name {
        "down" => Dir::Down,
        "up" => Dir::Up,
        "north" => Dir::North,
        "south" => Dir::South,
        "west" => Dir::West,
        "east" => Dir::East,
        _ => return None,
    })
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

/// `Direction.Axis` : 0 = X, 1 = Y, 2 = Z.
fn dir_axis(dir: Dir) -> usize {
    match dir {
        Dir::West | Dir::East => 0,
        Dir::Down | Dir::Up => 1,
        Dir::North | Dir::South => 2,
    }
}

fn is_horizontal(dir: Dir) -> bool {
    dir_axis(dir) != 1
}

/// `Direction.getClockWise()` (rotation yaw +90°).
fn clockwise(dir: Dir) -> Dir {
    match dir {
        Dir::North => Dir::East,
        Dir::East => Dir::South,
        Dir::South => Dir::West,
        Dir::West => Dir::North,
        _ => dir,
    }
}

/// `Direction.getCounterClockWise()`.
fn counter_clockwise(dir: Dir) -> Dir {
    match dir {
        Dir::North => Dir::West,
        Dir::West => Dir::South,
        Dir::South => Dir::East,
        Dir::East => Dir::North,
        _ => dir,
    }
}

fn face_of(dir: Dir) -> Face {
    match dir {
        Dir::Down => Face::Down,
        Dir::Up => Face::Up,
        Dir::North => Face::North,
        Dir::South => Face::South,
        Dir::West => Face::West,
        Dir::East => Face::East,
    }
}

fn offset(pos: (i32, i32, i32), dir: Dir) -> (i32, i32, i32) {
    let (dx, dy, dz) = dir.step();
    (pos.0 + dx, pos.1 + dy, pos.2 + dz)
}

// ─────────────────────────────────────────────────────────────────────────────
// DiscreteVoxelShape + forAllFaces (ordre Java exact)
// ─────────────────────────────────────────────────────────────────────────────

/// `BitSetDiscreteVoxelShape` : grille locale pleine/vide.
pub struct DiscreteVoxelShape {
    origin: (i32, i32, i32),
    size: (i32, i32, i32),
    /// Grille locale dense de bits (1 bit par voxel) : `is_full` est appelé
    /// pour chaque face et chaque voxel lors de `for_all_faces` ; un
    /// `HashSet` hachait un triplet à chaque test (remplacé par un test de
    /// bit O(1) sans hachage).
    filled: Vec<u64>,
}

impl DiscreteVoxelShape {
    /// Construit la grille englobante à partir de positions absolues (équivalent
    /// de `new BitSetDiscreteVoxelShape(l-i+1, …)` + `fill` de Java).
    pub fn from_positions<I>(positions: I) -> Option<Self>
    where
        I: IntoIterator<Item = (i32, i32, i32)>,
    {
        let mut it = positions.into_iter();
        let first = it.next()?;
        let mut min = first;
        let mut max = first;
        let mut all = vec![first];
        for p in it {
            min = (min.0.min(p.0), min.1.min(p.1), min.2.min(p.2));
            max = (max.0.max(p.0), max.1.max(p.1), max.2.max(p.2));
            all.push(p);
        }
        let size = (max.0 - min.0 + 1, max.1 - min.1 + 1, max.2 - min.2 + 1);
        let cells = (size.0 as usize)
            .saturating_mul(size.1 as usize)
            .saturating_mul(size.2 as usize);
        let mut filled = vec![0u64; cells.div_ceil(64)];
        for (x, y, z) in all {
            let lx = (x - min.0) as usize;
            let ly = (y - min.1) as usize;
            let lz = (z - min.2) as usize;
            let index = (lx * size.1 as usize + ly) * size.2 as usize + lz;
            filled[index >> 6] |= 1u64 << (index & 63);
        }
        Some(Self {
            origin: min,
            size,
            filled,
        })
    }

    pub fn origin(&self) -> (i32, i32, i32) {
        self.origin
    }

    #[inline]
    fn is_full(&self, x: i32, y: i32, z: i32) -> bool {
        if x < 0 || y < 0 || z < 0 || x >= self.size.0 || y >= self.size.1 || z >= self.size.2 {
            return false;
        }
        let index = (x as usize * self.size.1 as usize + y as usize) * self.size.2 as usize
            + z as usize;
        (self.filled[index >> 6] >> (index & 63)) & 1 != 0
    }

    /// `DiscreteVoxelShape.forAllFaces` : trois passes `AxisCycle`
    /// (`NONE`, `FORWARD`, `BACKWARD`) dans l'ordre Java ; le callback reçoit
    /// la direction de la face et ses coordonnées **locales**.
    pub fn for_all_faces(&self, mut f: impl FnMut(Dir, i32, i32, i32)) {
        for cycle_param in [AxisCycle::None, AxisCycle::Forward, AxisCycle::Backward] {
            let ac = cycle_param.inverse();
            let dir_axis = ac.cycle_axis(2); // Z
            let sizes = [self.size.0, self.size.1, self.size.2];
            let i = sizes[ac.cycle_axis(0)];
            let j = sizes[ac.cycle_axis(1)];
            let k = sizes[dir_axis];
            let (neg, pos) = match dir_axis {
                0 => (Dir::West, Dir::East),
                1 => (Dir::Down, Dir::Up),
                _ => (Dir::North, Dir::South),
            };
            for l in 0..i {
                for i1 in 0..j {
                    let mut flag = false;
                    for j1 in 0..=k {
                        let flag1 = j1 != k
                            && self.is_full(
                                ac.cycle(l, i1, j1, 0),
                                ac.cycle(l, i1, j1, 1),
                                ac.cycle(l, i1, j1, 2),
                            );
                        if !flag && flag1 {
                            f(
                                neg,
                                ac.cycle(l, i1, j1, 0),
                                ac.cycle(l, i1, j1, 1),
                                ac.cycle(l, i1, j1, 2),
                            );
                        }
                        if flag && !flag1 {
                            let jm1 = j1 - 1;
                            f(
                                pos,
                                ac.cycle(l, i1, jm1, 0),
                                ac.cycle(l, i1, jm1, 1),
                                ac.cycle(l, i1, jm1, 2),
                            );
                        }
                        flag = flag1;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AxisCycle {
    None,
    Forward,
    Backward,
}

impl AxisCycle {
    fn inverse(self) -> Self {
        match self {
            AxisCycle::None => AxisCycle::None,
            AxisCycle::Forward => AxisCycle::Backward,
            AxisCycle::Backward => AxisCycle::Forward,
        }
    }
    fn cycle_axis(self, axis: usize) -> usize {
        match self {
            AxisCycle::None => axis,
            AxisCycle::Forward => (axis + 1) % 3,
            AxisCycle::Backward => (axis + 2) % 3,
        }
    }
    fn cycle(self, x: i32, y: i32, z: i32, axis: usize) -> i32 {
        match self {
            AxisCycle::None => [x, y, z][axis],
            AxisCycle::Forward => [z, x, y][axis],
            AxisCycle::Backward => [y, z, x][axis],
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// StructureTemplate.updateShapeAtEdge + Block.updateFromNeighbourShapes
// ─────────────────────────────────────────────────────────────────────────────

/// `StructureTemplate.updateShapeAtEdge(level, flags, shape, minX, minY, minZ)`.
///
/// `flags` n'a pas d'effet ici (les régions de génération n'ont ni clients ni
/// propagation de voisinage) ; la signature est conservée pour la parité.
pub fn update_shape_at_edge<W: ShapeWorld + ?Sized>(
    world: &mut W,
    _flags: i32,
    shape: &DiscreteVoxelShape,
    origin: (i32, i32, i32),
) {
    let mut updates: Vec<(Dir, i32, i32, i32)> = Vec::new();
    shape.for_all_faces(|dir, x, y, z| updates.push((dir, x, y, z)));
    for (dir, lx, ly, lz) in updates {
        let pos = (origin.0 + lx, origin.1 + ly, origin.2 + lz);
        let npos = offset(pos, dir);
        let state = world.get_state(pos.0, pos.1, pos.2);
        let state1 = world.get_state(npos.0, npos.1, npos.2);
        let state2 = update_shape(state, dir, state1, world, pos, npos);
        if state != state2 {
            world.set_state(pos.0, pos.1, pos.2, state2);
        }
        let state3 = update_shape(state1, dir.opposite(), state2, world, npos, pos);
        if state1 != state3 {
            world.set_state(npos.0, npos.1, npos.2, state3);
        }
    }
}

/// `BlockInput.place` / pose joueur : `Block.updateFromNeighbourShapes` avec
/// repli sur l'état d'origine si la forme obtenue est de l'air (`BlockInput.
/// place` : `if (blockstate.isAir()) blockstate = this.state`).
pub fn shape_for_placement<W: ShapeWorld + ?Sized>(
    state: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    let shaped = update_from_neighbour_shapes(state, world, pos);
    if is_air_state(shaped) {
        state
    } else {
        shaped
    }
}

/// `Block.updateFromNeighbourShapes` : ordre `UPDATE_SHAPE_ORDER` =
/// `WEST, EAST, NORTH, SOUTH, DOWN, UP` (état accumulé entre les directions).
pub fn update_from_neighbour_shapes<W: ShapeWorld + ?Sized>(
    state: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    const ORDER: [Dir; 6] = [
        Dir::West,
        Dir::East,
        Dir::North,
        Dir::South,
        Dir::Down,
        Dir::Up,
    ];
    let mut current = state;
    for dir in ORDER {
        let npos = offset(pos, dir);
        let neighbor = world.get_state(npos.0, npos.1, npos.2);
        current = update_shape(current, dir, neighbor, world, pos, npos);
    }
    current
}

/// Nature du dispatch `update_shape` d'un bloc (classification par nom une
/// seule fois, table dense `id de bloc → kind` ensuite).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ShapeKind {
    Other,
    Fence,
    NetherFence,
    IronBars,
    Wall,
    FenceGate,
    Stairs,
    Chest,
    Bed,
    Door,
    DoublePlant,
    SnowyDirt,
    Vine,
    Multiface,
    ChorusPlant,
    HugeMushroom,
    Torch,
    WallTorch,
    Lantern,
    Ladder,
    Cocoa,
    Bell,
    Campfire,
    Snow,
    Carpet,
    StandingSign,
    WallSign,
    HangingSign,
    WallHangingSign,
    StandingBanner,
    WallBanner,
    PressurePlate,
    Diode,
    FaceAttached,
    SeaPickle,
    HangingRoots,
    SporeBlossom,
    BigDripleaf,
    Cake,
    FlowerPot,
    Bush,
}

/// Classification historique par nom (repli avant chargement des données et
/// construction de la table dense). L'ordre des tests est celui de la chaîne
/// d'origine, pour conserver exactement les priorités (p. ex. `_fence` avant
/// `_stairs`, trappes avant portes).
fn shape_kind_from_name(name: &str) -> ShapeKind {
    if name.ends_with("_fence") {
        if name == "nether_brick_fence" {
            ShapeKind::NetherFence
        } else {
            ShapeKind::Fence
        }
    } else if name == "iron_bars" || name.ends_with("_pane") {
        ShapeKind::IronBars
    } else if name.ends_with("_wall") {
        ShapeKind::Wall
    } else if name.ends_with("_fence_gate") {
        ShapeKind::FenceGate
    } else if name.ends_with("_stairs") {
        ShapeKind::Stairs
    } else if name == "chest" || name == "trapped_chest" {
        ShapeKind::Chest
    } else if name.ends_with("_bed") {
        ShapeKind::Bed
    } else if name.ends_with("_door") && !name.ends_with("_trapdoor") {
        ShapeKind::Door
    } else if matches!(
        name,
        "sunflower" | "lilac" | "rose_bush" | "peony" | "tall_grass" | "large_fern"
            | "pitcher_plant"
    ) {
        ShapeKind::DoublePlant
    } else if matches!(name, "grass_block" | "podzol" | "mycelium") {
        ShapeKind::SnowyDirt
    } else if name == "vine" {
        ShapeKind::Vine
    } else if name == "glow_lichen" || name == "sculk_vein" {
        ShapeKind::Multiface
    } else if name == "chorus_plant" {
        ShapeKind::ChorusPlant
    } else if matches!(
        name,
        "brown_mushroom_block" | "red_mushroom_block" | "mushroom_stem"
    ) {
        ShapeKind::HugeMushroom
    } else if matches!(name, "torch" | "soul_torch" | "redstone_torch") {
        ShapeKind::Torch
    } else if matches!(name, "wall_torch" | "soul_wall_torch" | "redstone_wall_torch") {
        ShapeKind::WallTorch
    } else if matches!(name, "lantern" | "soul_lantern") {
        ShapeKind::Lantern
    } else if name == "ladder" {
        ShapeKind::Ladder
    } else if name == "cocoa" {
        ShapeKind::Cocoa
    } else if name == "bell" {
        ShapeKind::Bell
    } else if name == "campfire" || name == "soul_campfire" {
        ShapeKind::Campfire
    } else if name == "snow" {
        ShapeKind::Snow
    } else if name.ends_with("_carpet") || name == "moss_carpet" {
        ShapeKind::Carpet
    } else if is_standing_sign_name(name) {
        ShapeKind::StandingSign
    } else if name.ends_with("_wall_sign") {
        ShapeKind::WallSign
    } else if name.ends_with("_hanging_sign") && !name.ends_with("_wall_hanging_sign") {
        ShapeKind::HangingSign
    } else if name.ends_with("_wall_hanging_sign") {
        ShapeKind::WallHangingSign
    } else if name.ends_with("_banner") && !name.ends_with("_wall_banner") {
        ShapeKind::StandingBanner
    } else if name.ends_with("_wall_banner") {
        ShapeKind::WallBanner
    } else if is_pressure_plate_name(name) {
        ShapeKind::PressurePlate
    } else if name == "repeater" || name == "comparator" {
        ShapeKind::Diode
    } else if name == "lever" || name.ends_with("_button") {
        ShapeKind::FaceAttached
    } else if name == "sea_pickle" {
        ShapeKind::SeaPickle
    } else if name == "hanging_roots" {
        ShapeKind::HangingRoots
    } else if name == "spore_blossom" {
        ShapeKind::SporeBlossom
    } else if name == "big_dripleaf" {
        ShapeKind::BigDripleaf
    } else if name == "cake" || name.ends_with("_candle_cake") || name == "candle_cake" {
        ShapeKind::Cake
    } else if is_flower_pot_name(name) {
        ShapeKind::FlowerPot
    } else if is_bush_like_name(name) {
        ShapeKind::Bush
    } else {
        ShapeKind::Other
    }
}

/// Table dense `id de bloc → ShapeKind`, construite une seule fois après
/// chargement des données Prismarine. `update_shape` est appelé sur chaque
/// voisin de chaque édition de bloc et par les mises à jour de forme au
/// worldgen : sans table, chaque appel refaisait `block_name` + une chaîne de
/// correspondances de suffixes.
static SHAPE_KIND_TABLE: std::sync::OnceLock<Box<[ShapeKind]>> = std::sync::OnceLock::new();

#[inline]
fn shape_kind(block: u16) -> ShapeKind {
    if crate::world::block::is_installed() {
        let table = SHAPE_KIND_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| shape_kind_from_name(block_name(b as u16)))
                .collect()
        });
        if let Some(&kind) = table.get(block as usize) {
            return kind;
        }
    }
    shape_kind_from_name(block_name(block))
}

/// Classe de support d'un bloc (`isFaceSturdy`/`SupportType`) : les seules
/// exceptions Vanilla 1.20.1 aux formes de collision (`feuilles` → vide,
/// `soul_sand`/`mud` → plein, `snow` par couches, `fence_gate` pour
/// `UNSTABLE_BOTTOM_CENTER`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SupportClass {
    Normal,
    Leaves,
    Full,
    Snow,
    FenceGate,
}

fn support_class_from_name(name: &str) -> SupportClass {
    if is_leaves_name(name) {
        SupportClass::Leaves
    } else if matches!(name, "soul_sand" | "mud") {
        SupportClass::Full
    } else if name == "snow" {
        SupportClass::Snow
    } else if name.ends_with("_fence_gate") {
        SupportClass::FenceGate
    } else {
        SupportClass::Normal
    }
}

static SUPPORT_CLASS_TABLE: std::sync::OnceLock<Box<[SupportClass]>> = std::sync::OnceLock::new();

#[inline]
fn support_class_of_block(block: u16) -> SupportClass {
    if crate::world::block::is_installed() {
        let table = SUPPORT_CLASS_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| support_class_from_name(block_name(b as u16)))
                .collect()
        });
        if let Some(&class) = table.get(block as usize) {
            return class;
        }
    }
    support_class_from_name(block_name(block))
}

#[inline]
fn support_class(state: u16) -> SupportClass {
    support_class_of_block(block_of_state(state))
}

/// `BlockState.updateShape(direction, neighborState, level, pos, neighborPos)`.
pub fn update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    dir: Dir,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
    neighbor_pos: (i32, i32, i32),
) -> u16 {
    if is_air_state(state) {
        return state;
    }
    let block = block_of_state(state);
    let kind = shape_kind(block);

    match kind {
        // ── Connexions (FenceBlock / WallBlock / IronBarsBlock) ─────────────
        ShapeKind::Fence | ShapeKind::NetherFence => {
            if !is_horizontal(dir) {
                return state;
            }
            let sturdy = support_face_sturdy(dir.opposite(), neighbor);
            let conn = fence_connects_to(
                kind == ShapeKind::Fence,
                neighbor,
                sturdy,
                dir,
            );
            set_prop(state, dir_name(dir), bool_str(conn))
        }
        ShapeKind::IronBars => {
            if !is_horizontal(dir) {
                return state;
            }
            let sturdy = support_face_sturdy(dir.opposite(), neighbor);
            let conn = bars_attachs_to(neighbor, sturdy);
            set_prop(state, dir_name(dir), bool_str(conn))
        }
        ShapeKind::Wall => wall_update_shape(state, dir, neighbor, world, pos, neighbor_pos),
        ShapeKind::FenceGate => fence_gate_update_shape(state, dir, world, pos, neighbor),

        // ── Formes ──────────────────────────────────────────────────────────
        ShapeKind::Stairs => {
            if !is_horizontal(dir) {
                return state;
            }
            set_prop(state, "shape", stairs_shape(state, world, pos))
        }
        ShapeKind::Chest => chest_update_shape(state, block, dir, neighbor),
        ShapeKind::Bed => bed_update_shape(state, block, dir, neighbor),
        ShapeKind::Door => door_update_shape(state, block, dir, neighbor, world, pos),
        ShapeKind::DoublePlant => {
            double_plant_update_shape(state, block, dir, neighbor, world, pos)
        }
        ShapeKind::SnowyDirt => {
            if dir == Dir::Up {
                let snowy = matches!(
                    block_name(block_of_state(neighbor)),
                    "snow" | "snow_block" | "powder_snow"
                );
                return set_prop(state, "snowy", bool_str(snowy));
            }
            state
        }

        // ── Vignes / multifaces / chorus / grands champignons ───────────────
        ShapeKind::Vine => vine_update_shape(state, dir, world, pos),
        ShapeKind::Multiface => multiface_update_shape(state, dir, neighbor),
        ShapeKind::ChorusPlant => chorus_plant_update_shape(state, dir, neighbor, world, pos),
        ShapeKind::HugeMushroom => {
            if block_of_state(neighbor) == block {
                set_prop(state, dir_name(dir), "false")
            } else {
                state
            }
        }

        // ── Supports simples ────────────────────────────────────────────────
        ShapeKind::Torch => {
            if dir == Dir::Down {
                let p = offset(pos, Dir::Down);
                if !can_support_center(world, p, Dir::Up) {
                    return BLOCK_AIR;
                }
            }
            state
        }
        ShapeKind::WallTorch => {
            let facing = facing_of(state).unwrap_or(Dir::North);
            if dir == facing.opposite() && !support_face_sturdy(facing, neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::Lantern => {
            let hanging = property(state, "hanging") == Some("true");
            let connected = if hanging { Dir::Down } else { Dir::Up };
            if connected.opposite() == dir && !lantern_can_survive(state, world, pos) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::Ladder => {
            let facing = facing_of(state).unwrap_or(Dir::North);
            if dir.opposite() == facing && !support_face_sturdy(facing, neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::Cocoa => {
            let facing = facing_of(state).unwrap_or(Dir::North);
            if dir == facing && !is_jungle_log(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::Bell => bell_update_shape(state, dir, neighbor, world, pos),
        ShapeKind::Campfire => {
            if dir == Dir::Down {
                let signal = block_name(block_of_state(neighbor)) == "hay_block";
                return set_prop(state, "signal_fire", bool_str(signal));
            }
            state
        }
        ShapeKind::Snow => {
            if !snow_can_survive(state, world, pos) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::Carpet => {
            let below = world.get_state(pos.0, pos.1 - 1, pos.2);
            if is_air_state(below) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::StandingSign => {
            if dir == Dir::Down && !is_legacy_solid(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::WallSign => {
            let facing = facing_of(state).unwrap_or(Dir::North);
            if dir == facing.opposite() && !is_legacy_solid(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::HangingSign => {
            if dir == Dir::Up && !support_center_face(Dir::Down, neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::WallHangingSign => {
            let facing = facing_of(state).unwrap_or(Dir::North);
            let side_axis = dir_axis(clockwise(facing));
            if dir_axis(dir) == side_axis
                && !support_face_sturdy(
                    facing,
                    world.get_state(
                        pos.0 + facing.opposite().step().0,
                        pos.1 + facing.opposite().step().1,
                        pos.2 + facing.opposite().step().2,
                    ),
                )
            {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::StandingBanner => {
            if dir == Dir::Down && !is_legacy_solid(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::WallBanner => {
            let facing = facing_of(state).unwrap_or(Dir::North);
            if dir == facing.opposite() && !is_legacy_solid(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::PressurePlate => {
            if dir == Dir::Down && !pressure_plate_can_survive(world, pos) {
                return BLOCK_AIR;
            }
            state
        }
        // `DiodeBlock.canSurvive` : `canSupportRigidBlock(level, pos.below())`.
        ShapeKind::Diode => {
            if dir == Dir::Down && !can_support_rigid_block(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        // `ButtonBlock`/`LeverBlock` (`FaceAttachedHorizontalDirectionalBlock`) :
        // `getConnectedDirection(state).getOpposite() == dir` et support rigide
        // de face `connected` (sol → dessous UP, plafond → dessus DOWN, mur →
        // `facing`).
        ShapeKind::FaceAttached => {
            let connected = match property(state, "face") {
                Some("ceiling") => Dir::Down,
                Some("floor") => Dir::Up,
                _ => facing_of(state).unwrap_or(Dir::North),
            };
            if dir == connected.opposite() && !support_face_sturdy(connected, neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::SeaPickle => {
            if !sea_pickle_can_survive(world, pos) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::HangingRoots => {
            if dir == Dir::Up && !support_face_sturdy(Dir::Down, neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::SporeBlossom => {
            if dir == Dir::Up && !support_center_face(Dir::Down, neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::BigDripleaf => {
            if dir == Dir::Down && !big_dripleaf_can_survive(world, pos) {
                return BLOCK_AIR;
            }
            if dir == Dir::Up && block_name(block_of_state(neighbor)) == "big_dripleaf" {
                return with_block_properties(state, "big_dripleaf_stem");
            }
            state
        }
        ShapeKind::Cake => {
            if dir == Dir::Down && !is_legacy_solid(neighbor) {
                return BLOCK_AIR;
            }
            state
        }
        ShapeKind::FlowerPot => {
            // `FlowerPotBlock.updateShape` appelle `canSurvive`, qui n'est pas
            // surchargé en 1.20.1 (`Block.canSurvive` → true) : identité.
            state
        }
        // ── BushBlock et sous-classes ───────────────────────────────────────
        ShapeKind::Bush => bush_update_shape(state, neighbor, world, pos, dir),
        // Autres blocs sans changement d'état dans `updateShape` (LeavesBlock
        // planifie un tick, CactusBlock planifie un tick, trapdoor/slab/rail/chain
        // ne font que planifier un tick d'eau, etc.).
        ShapeKind::Other => {
            let _ = (neighbor_pos, neighbor);
            state
        }
    }
}

fn bool_str(v: bool) -> &'static str {
    if v {
        "true"
    } else {
        "false"
    }
}

fn set_prop(state: u16, name: &str, value: &str) -> u16 {
    state_with_over(state, &[(name, value)]).unwrap_or(state)
}

fn set_props(state: u16, props: &[(&str, &str)]) -> u16 {
    state_with_over(state, props).unwrap_or(state)
}

fn facing_of(state: u16) -> Option<Dir> {
    property(state, "facing").and_then(dir_from_name)
}

/// `BlockState` d'un autre bloc en copiant les propriétés existantes par nom.
/// Utilisé par `BigDripleafBlock.updateShape` (`withPropertiesOf`) :
/// seules les propriétés communes au bloc cible sont copiées (`BlockState` de
/// Prismarine peut ne pas porter `waterlogged` sur `big_dripleaf_stem`).
fn with_block_properties(state: u16, block_name_target: &str) -> u16 {
    let Some(block) = crate::minecraft_data::id_by_name(block_name_target) else {
        return state;
    };
    let base = crate::world::block::default_state(block);
    let mut props: Vec<(String, String)> = Vec::new();
    for (name, _) in crate::world::block::state_properties(base) {
        if let Some(v) = property(state, name.as_str()) {
            props.push((name.clone(), v.to_string()));
        }
    }
    let refs: Vec<(&str, &str)> = props
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    if refs.is_empty() {
        base
    } else {
        crate::world::block::state_with(block, &refs).unwrap_or(base)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Formes de support (`isFaceSturdy`, SupportType)
// ─────────────────────────────────────────────────────────────────────────────

fn is_leaves_name(name: &str) -> bool {
    name.ends_with("_leaves")
}

fn collision_face_full(state: u16, dir: Dir) -> bool {
    is_face_full(block_collision_boxes_for_state(state), face_of(dir))
}

/// Table dense `état de neige → couches` (1..=8), construite une fois : le
/// mesher et les mises à jour de forme consultent `layers` des milliers de
/// fois sur les mêmes états. Hors registre ou état inconnu, repli sur
/// `property(state, "layers").parse()`.
static SNOW_LAYERS_TABLE: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();

#[inline]
fn snow_layers_direct(state: u16) -> i32 {
    property(state, "layers")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(1)
        .clamp(1, 8)
}

#[inline]
fn snow_layers(state: u16) -> i32 {
    if crate::world::block::is_installed() {
        let table = SNOW_LAYERS_TABLE.get_or_init(|| {
            (0..crate::world::block::state_count().min(u16::MAX as usize + 1))
                .map(|s| snow_layers_direct(s as u16) as u8)
                .collect()
        });
        if let Some(&layers) = table.get(state as usize) {
            return layers as i32;
        }
    }
    snow_layers_direct(state)
}

/// `BlockState.isFaceSturdy(dir, SupportType.FULL)` (via `getBlockSupportShape`).
fn support_face_full(state: u16, dir: Dir) -> bool {
    match support_class(state) {
        SupportClass::Leaves => false,
        SupportClass::Full => true,
        // `SnowLayerBlock.getBlockSupportShape` = SHAPE_BY_LAYER[layers]
        // (hauteur 2·layers/16, cube plein à layers = 8).
        SupportClass::Snow => snow_layers(state) >= 8,
        SupportClass::Normal | SupportClass::FenceGate => collision_face_full(state, dir),
    }
}

fn support_face_sturdy(dir: Dir, neighbor: u16) -> bool {
    support_face_full(neighbor, dir)
}

/// `SupportType.CENTER` : le prisme central 2×2 (7..9/16) est couvert par la
/// tranche de face du support.
fn support_center_face(dir: Dir, neighbor: u16) -> bool {
    match support_class(neighbor) {
        SupportClass::Leaves => false,
        SupportClass::Full => true,
        SupportClass::Snow => snow_layers(neighbor) >= 8,
        SupportClass::Normal | SupportClass::FenceGate => {
            let boxes = block_collision_boxes_for_state(neighbor);
            face_slice_contains(
                boxes,
                face_of(dir),
                [7.0 / 16.0, 0.0, 7.0 / 16.0, 9.0 / 16.0, 10.0 / 16.0, 9.0 / 16.0],
            )
        }
    }
}

/// `BaseRailBlock.canSurvive`/`shouldBeRemoved` : `canSupportRigidBlock(level,
/// pos)` = face supérieure `SupportType.RIGID` de l'état `state`
/// (`BlockState.isFaceSturdy(..., Direction.UP, SupportType.RIGID)`).
pub fn can_support_rigid_block(state: u16) -> bool {
    support_rigid_face(Dir::Up, state)
}

/// `BlockState.isFaceSturdy(dir, SupportType.FULL)` (mêmes exceptions que
/// [`support_face_full`]) : utilisé par le noyau redstone pour le support des
/// torches, boutons/leviers et de la poudre de redstone.
pub fn is_face_sturdy(state: u16, dir: Dir) -> bool {
    support_face_full(state, dir)
}

/// `BlockState.isFaceSturdy(dir, SupportType.RIGID)` (rails, répéteurs,
/// comparateurs, plaques).
pub fn is_face_rigid(state: u16, dir: Dir) -> bool {
    support_rigid_face(dir, state)
}

/// `Block.canSupportCenter(level, pos, dir)` à partir de l'état du support :
/// `SupportType.CENTER` (torches au sol, lanternes…) avec l'exclusion
/// `UNSTABLE_BOTTOM_CENTER` (`#fence_gates` pour `dir == DOWN`).
pub fn can_support_center_state(state: u16, dir: Dir) -> bool {
    if dir == Dir::Down && support_class(state) == SupportClass::FenceGate {
        return false;
    }
    support_center_face(dir, state)
}

/// `SupportType.RIGID` : la bordure de 2/16 autour de la face est couverte.
fn support_rigid_face(dir: Dir, neighbor: u16) -> bool {
    match support_class(neighbor) {
        SupportClass::Leaves => false,
        SupportClass::Full => true,
        SupportClass::Snow => snow_layers(neighbor) >= 8,
        SupportClass::Normal | SupportClass::FenceGate => {
            let boxes = block_collision_boxes_for_state(neighbor);
            let f = 2.0 / 16.0;
            let strips = [
                [0.0, 0.0, 0.0, f, 1.0, 1.0],
                [1.0 - f, 0.0, 0.0, 1.0, 1.0, 1.0],
                [f, 0.0, 0.0, 1.0 - f, 1.0, f],
                [f, 0.0, 1.0 - f, 1.0 - f, 1.0, 1.0],
            ];
            strips
                .iter()
                .all(|strip| face_slice_contains(boxes, face_of(dir), *strip))
        }
    }
}

/// `Block.canSupportCenter(level, pos, dir)` (avec `UNSTABLE_BOTTOM_CENTER` =
/// `#fence_gates` pour `dir == DOWN`).
fn can_support_center<W: ShapeWorld + ?Sized>(world: &W, pos: (i32, i32, i32), dir: Dir) -> bool {
    can_support_center_state(world.get_state(pos.0, pos.1, pos.2), dir)
}

// ─────────────────────────────────────────────────────────────────────────────
// Connexions
// ─────────────────────────────────────────────────────────────────────────────

const CONN_EXCEPTION: u8 = 1 << 0;
const CONN_FENCE: u8 = 1 << 1;
const CONN_WOODEN_FENCE: u8 = 1 << 2;
const CONN_WALL: u8 = 1 << 3;
const CONN_IRON_BARS: u8 = 1 << 4;
const CONN_FENCE_GATE: u8 = 1 << 5;
const CONN_WALL_POST_OVERRIDE: u8 = 1 << 6;
const CONN_STAIRS: u8 = 1 << 7;

fn conn_flags_from_name(name: &str) -> u8 {
    let mut f = 0u8;
    if name.ends_with("_leaves")
        || matches!(
            name,
            "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin"
        )
        || name == "shulker_box"
        || name.ends_with("_shulker_box")
    {
        f |= CONN_EXCEPTION;
    }
    let ends_fence = name.ends_with("_fence");
    if ends_fence {
        f |= CONN_FENCE;
        if name != "nether_brick_fence" {
            f |= CONN_WOODEN_FENCE;
        }
    }
    if name.ends_with("_wall") {
        f |= CONN_WALL;
    }
    if name == "iron_bars" || name.ends_with("_pane") {
        f |= CONN_IRON_BARS;
    }
    if name.ends_with("_fence_gate") {
        f |= CONN_FENCE_GATE;
    }
    if matches!(name, "torch" | "soul_torch" | "redstone_torch" | "tripwire")
        || name.ends_with("_pressure_plate")
        || (name.ends_with("_sign") && !name.contains("hanging"))
        || name.ends_with("_banner")
    {
        f |= CONN_WALL_POST_OVERRIDE;
    }
    if name.ends_with("_stairs") {
        f |= CONN_STAIRS;
    }
    f
}

/// Table dense `id de bloc → drapeaux de connexion/support` (une lecture par
/// voisin au lieu de `block_name` + suffixes à chaque appel de `update_shape`).
static CONN_FLAGS_TABLE: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();

#[inline]
fn conn_flags(block: u16) -> u8 {
    if crate::world::block::is_installed() {
        let table = CONN_FLAGS_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| conn_flags_from_name(block_name(b as u16)))
                .collect()
        });
        if let Some(&flags) = table.get(block as usize) {
            return flags;
        }
    }
    conn_flags_from_name(block_name(block))
}

#[inline]
fn is_exception_for_connection(block: u16) -> bool {
    conn_flags(block) & CONN_EXCEPTION != 0
}

#[inline]
fn is_fence_block(block: u16) -> bool {
    conn_flags(block) & CONN_FENCE != 0
}

#[inline]
fn is_wooden_fence_block(block: u16) -> bool {
    conn_flags(block) & CONN_WOODEN_FENCE != 0
}

#[inline]
fn is_wall_block(block: u16) -> bool {
    conn_flags(block) & CONN_WALL != 0
}

#[inline]
fn is_iron_bars_like(block: u16) -> bool {
    conn_flags(block) & CONN_IRON_BARS != 0
}

#[inline]
fn is_fence_gate_block(block: u16) -> bool {
    conn_flags(block) & CONN_FENCE_GATE != 0
}

fn gate_connects_to_direction(gate_state: u16, dir: Dir) -> bool {
    let facing_axis = dir_axis(facing_of(gate_state).unwrap_or(Dir::North));
    let dir_cw = clockwise(dir);
    facing_axis == dir_axis(dir_cw)
}

fn fence_connects_to(this_wooden: bool, neighbor: u16, sturdy: bool, dir: Dir) -> bool {
    let n = block_of_state(neighbor);
    (!is_exception_for_connection(n) && sturdy)
        || (is_fence_block(n) && is_wooden_fence_block(n) == this_wooden)
        || (is_fence_gate_block(n) && gate_connects_to_direction(neighbor, dir))
}

fn wall_connects_to(neighbor: u16, sturdy: bool, dir: Dir) -> bool {
    let n = block_of_state(neighbor);
    is_wall_block(n)
        || (!is_exception_for_connection(n) && sturdy)
        || is_iron_bars_like(n)
        || (is_fence_gate_block(n) && gate_connects_to_direction(neighbor, dir))
}

fn bars_attachs_to(neighbor: u16, sturdy: bool) -> bool {
    let n = block_of_state(neighbor);
    (!is_exception_for_connection(n) && sturdy) || is_iron_bars_like(n) || is_wall_block(n)
}

fn fence_gate_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    dir: Dir,
    world: &W,
    pos: (i32, i32, i32),
    neighbor: u16,
) -> u16 {
    let facing = facing_of(state).unwrap_or(Dir::North);
    if dir_axis(clockwise(facing)) != dir_axis(dir) {
        return state;
    }
    let opp = offset(pos, dir.opposite());
    let opp_state = world.get_state(opp.0, opp.1, opp.2);
    let flag = is_wall_block(block_of_state(neighbor)) || is_wall_block(block_of_state(opp_state));
    set_prop(state, "in_wall", bool_str(flag))
}

fn is_wall_connected(state: u16, prop: &str) -> bool {
    property(state, prop).map(|v| v != "none").unwrap_or(false)
}

/// `WallBlock.updateShape` complet (topUpdate/sideUpdate/updateShape interne).
fn wall_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    dir: Dir,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
    _neighbor_pos: (i32, i32, i32),
) -> u16 {
    if dir == Dir::Down {
        return state;
    }
    if dir == Dir::Up {
        return wall_internal_update(state, neighbor, |d| match d {
            Dir::North => is_wall_connected(state, "north"),
            Dir::East => is_wall_connected(state, "east"),
            Dir::South => is_wall_connected(state, "south"),
            Dir::West => is_wall_connected(state, "west"),
            _ => false,
        });
    }
    let opposite = dir.opposite();
    let sturdy = support_face_full(neighbor, opposite);
    let conn = wall_connects_to(neighbor, sturdy, opposite);
    let above = world.get_state(pos.0, pos.1 + 1, pos.2);
    wall_internal_update(state, above, |d| {
        if d == dir {
            conn
        } else {
            match d {
                Dir::North => is_wall_connected(state, "north"),
                Dir::East => is_wall_connected(state, "east"),
                Dir::South => is_wall_connected(state, "south"),
                Dir::West => is_wall_connected(state, "west"),
                _ => false,
            }
        }
    })
}

/// Le paramètre `above_neighbor` porte l'état au-dessus du muret pour
/// `topUpdate` (appelé avec `dir == UP`) ; le callback `connected(dir)` donne
/// les connexions N/E/S/W.
fn wall_internal_update(
    state: u16,
    above_neighbor: u16,
    connected: impl Fn(Dir) -> bool,
) -> u16 {
    let make_side = |conn: bool, test: [f32; 6]| -> &'static str {
        if !conn {
            "none"
        } else if face_slice_contains(
            block_collision_boxes_for_state(above_neighbor),
            Face::Down,
            test,
        ) {
            "tall"
        } else {
            "low"
        }
    };
    let north_test = [7.0 / 16.0, 0.0, 0.0, 9.0 / 16.0, 1.0, 9.0 / 16.0];
    let south_test = [7.0 / 16.0, 0.0, 7.0 / 16.0, 9.0 / 16.0, 1.0, 1.0];
    let west_test = [0.0, 0.0, 7.0 / 16.0, 9.0 / 16.0, 1.0, 9.0 / 16.0];
    let east_test = [7.0 / 16.0, 0.0, 7.0 / 16.0, 1.0, 1.0, 9.0 / 16.0];
    let n = make_side(connected(Dir::North), north_test);
    let e = make_side(connected(Dir::East), east_test);
    let s = make_side(connected(Dir::South), south_test);
    let w = make_side(connected(Dir::West), west_test);
    let mut updated = set_props(
        state,
        &[("north", n), ("east", e), ("south", s), ("west", w)],
    );
    let above_block = block_of_state(above_neighbor);
    let above_is_wall_up = block_name(above_block).ends_with("_wall")
        && property(above_neighbor, "up") == Some("true");
    let up = if above_is_wall_up {
        true
    } else {
        let none_n = n == "none";
        let none_s = s == "none";
        let none_e = e == "none";
        let none_w = w == "none";
        let flag5 = (none_n && none_s && none_e && none_w)
            || (none_n != none_s)
            || (none_e != none_w);
        if flag5 {
            true
        } else {
            let flag6 = (n == "tall" && s == "tall") || (e == "tall" && w == "tall");
            if flag6 {
                false
            } else {
                is_wall_post_override(above_block)
                    || face_slice_contains(
                        block_collision_boxes_for_state(above_neighbor),
                        Face::Down,
                        [7.0 / 16.0, 0.0, 7.0 / 16.0, 9.0 / 16.0, 1.0, 9.0 / 16.0],
                    )
            }
        }
    };
    updated = set_prop(updated, "up", bool_str(up));
    updated
}

fn is_wall_post_override(block_id: u16) -> bool {
    conn_flags(block_id) & CONN_WALL_POST_OVERRIDE != 0
}

// ─────────────────────────────────────────────────────────────────────────────
// Escaliers / coffres / lits / portes / plantes doubles
// ─────────────────────────────────────────────────────────────────────────────

fn is_stairs_block(block: u16) -> bool {
    conn_flags(block) & CONN_STAIRS != 0
}

fn stairs_shape<W: ShapeWorld + ?Sized>(state: u16, world: &W, pos: (i32, i32, i32)) -> &'static str {
    let facing = facing_of(state).unwrap_or(Dir::North);
    let half = property(state, "half").unwrap_or("bottom");
    let front = offset(pos, facing);
    let fs = world.get_state(front.0, front.1, front.2);
    if is_stairs_block(block_of_state(fs)) {
        let half_n = property(fs, "half").unwrap_or("bottom");
        if half == half_n {
            let d1 = facing_of(fs).unwrap_or(Dir::North);
            if dir_axis(d1) != dir_axis(facing) {
                // `canTakeShape(state, level, pos, d1.getOpposite())`
                let p = offset(pos, d1.opposite());
                let s = world.get_state(p.0, p.1, p.2);
                let take = !is_stairs_block(block_of_state(s))
                    || facing_of(s) != facing_of(state)
                    || property(s, "half") != Some(half);
                if take {
                    return if d1 == counter_clockwise(facing) {
                        "outer_left"
                    } else {
                        "outer_right"
                    };
                }
            }
        }
    }
    let back = offset(pos, facing.opposite());
    let bs = world.get_state(back.0, back.1, back.2);
    if is_stairs_block(block_of_state(bs)) {
        let half_b = property(bs, "half").unwrap_or("bottom");
        if half == half_b {
            let d2 = facing_of(bs).unwrap_or(Dir::North);
            if dir_axis(d2) != dir_axis(facing) {
                let p = offset(pos, d2);
                let s = world.get_state(p.0, p.1, p.2);
                let take = !is_stairs_block(block_of_state(s))
                    || facing_of(s) != facing_of(state)
                    || property(s, "half") != Some(half);
                if take {
                    return if d2 == counter_clockwise(facing) {
                        "inner_left"
                    } else {
                        "inner_right"
                    };
                }
            }
        }
    }
    "straight"
}

fn chest_update_shape(state: u16, block: u16, dir: Dir, neighbor: u16) -> u16 {
    let neighbor_same = block_of_state(neighbor) == block;
    if neighbor_same && is_horizontal(dir) {
        let nt = property(neighbor, "type").unwrap_or("single");
        if property(state, "type") == Some("single")
            && nt != "single"
            && facing_of(state) == facing_of(neighbor)
            && chest_connected_direction(neighbor) == Some(dir.opposite())
        {
            let opposite = if nt == "left" { "right" } else { "left" };
            return set_prop(state, "type", opposite);
        }
        return state;
    }
    if chest_connected_direction(state) == Some(dir) {
        return set_prop(state, "type", "single");
    }
    state
}

fn chest_connected_direction(state: u16) -> Option<Dir> {
    let facing = facing_of(state)?;
    let ty = property(state, "type").unwrap_or("single");
    if ty == "left" {
        Some(clockwise(facing))
    } else {
        Some(counter_clockwise(facing))
    }
}

fn bed_update_shape(state: u16, block: u16, dir: Dir, neighbor: u16) -> u16 {
    let part = property(state, "part").unwrap_or("foot");
    let facing = facing_of(state).unwrap_or(Dir::North);
    let neighbor_dir = if part == "foot" { facing } else { facing.opposite() };
    if dir != neighbor_dir {
        return state;
    }
    if block_of_state(neighbor) == block && property(neighbor, "part") != Some(part) {
        let occ = property(neighbor, "occupied").unwrap_or("false");
        return set_prop(state, "occupied", occ);
    }
    BLOCK_AIR
}

fn door_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    block: u16,
    dir: Dir,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    let half = property(state, "half").unwrap_or("lower");
    let lower = half == "lower";
    if dir_axis(dir) == 1 && lower == (dir == Dir::Up) {
        if block_of_state(neighbor) == block
            && property(neighbor, "half") != Some(half)
        {
            let props: Vec<(&str, String)> = ["facing", "open", "hinge", "powered"]
                .iter()
                .filter_map(|name| property(neighbor, name).map(|v| (*name, v.to_string())))
                .collect();
            let refs: Vec<(&str, &str)> = props.iter().map(|(k, v)| (*k, v.as_str())).collect();
            return set_props(state, &refs);
        }
        return BLOCK_AIR;
    }
    if lower && dir == Dir::Down {
        let below = world.get_state(pos.0, pos.1 - 1, pos.2);
        if !support_face_full(below, Dir::Up) {
            return BLOCK_AIR;
        }
    }
    state
}

fn double_plant_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    block: u16,
    dir: Dir,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    let half = property(state, "half").unwrap_or("lower");
    let lower = half == "lower";
    let branch1 = dir_axis(dir) != 1
        || lower != (dir == Dir::Up)
        || (block_of_state(neighbor) == block && property(neighbor, "half") != Some(half));
    if branch1 {
        let can = if lower {
            let below = world.get_state(pos.0, pos.1 - 1, pos.2);
            is_dirt_or_farmland(block_of_state(below))
        } else {
            let below = world.get_state(pos.0, pos.1 - 1, pos.2);
            block_of_state(below) == block && property(below, "half") == Some("lower")
        };
        if can {
            state
        } else {
            BLOCK_AIR
        }
    } else {
        BLOCK_AIR
    }
}

fn is_dirt_or_farmland(block: u16) -> bool {
    let name = block_name(block);
    tags::is_in_tag("minecraft:dirt", block) || name == "farmland"
}

// ─────────────────────────────────────────────────────────────────────────────
// Vignes / multifaces / chorus
// ─────────────────────────────────────────────────────────────────────────────

/// `MultifaceBlock.canAttachTo(level, dir, neighborPos, neighborState)` :
/// face opposée du voisin pleine dans le support OU la collision.
fn can_attach_to(neighbor: u16, dir: Dir) -> bool {
    let opp = dir.opposite();
    support_face_full(neighbor, opp) || collision_face_full(neighbor, opp)
}

fn vine_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    dir: Dir,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    if dir == Dir::Down {
        return state;
    }
    let mut updated = state;
    // UP : attache au bloc au-dessus (`isAcceptableNeighbour` avec DOWN).
    if property(updated, "up") == Some("true") {
        let above = world.get_state(pos.0, pos.1 + 1, pos.2);
        let ok = can_attach_to(above, Dir::Down);
        updated = set_prop(updated, "up", bool_str(ok));
    }
    let above_state = world.get_state(pos.0, pos.1 + 1, pos.2);
    for d in [Dir::North, Dir::East, Dir::South, Dir::West] {
        let prop = dir_name(d);
        if property(updated, prop) != Some("true") {
            continue;
        }
        let np = offset(pos, d);
        let neighbor = world.get_state(np.0, np.1, np.2);
        let mut ok = can_attach_to(neighbor, d);
        if !ok {
            // `canSupportAtFace` : si horizontal et voisin non acceptable, une
            // vigne au-dessus avec la même face maintient l'attache.
            ok = block_name(block_of_state(above_state)) == "vine"
                && property(above_state, prop) == Some("true");
        }
        updated = set_prop(updated, prop, bool_str(ok));
    }
    let any = ["up", "north", "east", "south", "west"]
        .iter()
        .any(|p| property(updated, p) == Some("true"));
    if any {
        updated
    } else {
        BLOCK_AIR
    }
}

fn multiface_update_shape(state: u16, dir: Dir, neighbor: u16) -> u16 {
    let any = ["down", "up", "north", "east", "south", "west"]
        .iter()
        .any(|p| property(state, p) == Some("true"));
    if !any {
        return BLOCK_AIR;
    }
    let prop = dir_name(dir);
    if property(state, prop) == Some("true") && !can_attach_to(neighbor, dir) {
        let updated = set_prop(state, prop, "false");
        let any2 = ["down", "up", "north", "east", "south", "west"]
            .iter()
            .any(|p| property(updated, p) == Some("true"));
        if any2 {
            updated
        } else {
            BLOCK_AIR
        }
    } else {
        state
    }
}

fn chorus_plant_can_survive<W: ShapeWorld + ?Sized>(
    world: &W,
    pos: (i32, i32, i32),
) -> bool {
    let below = world.get_state(pos.0, pos.1 - 1, pos.2);
    let above = world.get_state(pos.0, pos.1 + 1, pos.2);
    let flag = !is_air_state(above) && !is_air_state(below);
    for d in [Dir::North, Dir::South, Dir::West, Dir::East] {
        let np = offset(pos, d);
        let s = world.get_state(np.0, np.1, np.2);
        if block_name(block_of_state(s)) == "chorus_plant" {
            if flag {
                return false;
            }
            let below2 = world.get_state(np.0, np.1 - 1, np.2);
            let bn = block_name(block_of_state(below2));
            if bn == "chorus_plant" || bn == "end_stone" {
                return true;
            }
        }
    }
    if flag {
        return false;
    }
    block_name(block_of_state(below)) == "chorus_plant"
        || block_name(block_of_state(below)) == "end_stone"
}

fn chorus_plant_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    dir: Dir,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    if !chorus_plant_can_survive(world, pos) {
        return state;
    }
    let nname = block_name(block_of_state(neighbor));
    let flag = nname == "chorus_plant"
        || nname == "chorus_flower"
        || (dir == Dir::Down && nname == "end_stone");
    set_prop(state, dir_name(dir), bool_str(flag))
}

// ─────────────────────────────────────────────────────────────────────────────
// Bell / lanterne / neige / plateau / buissons
// ─────────────────────────────────────────────────────────────────────────────

fn bell_connected_direction(state: u16) -> Dir {
    match property(state, "attachment").unwrap_or("floor") {
        "floor" => Dir::Up,
        "ceiling" => Dir::Down,
        _ => facing_of(state).unwrap_or(Dir::North).opposite(),
    }
}

fn bell_can_survive<W: ShapeWorld + ?Sized>(state: u16, world: &W, pos: (i32, i32, i32)) -> bool {
    let direction = bell_connected_direction(state).opposite();
    if direction == Dir::Up {
        let support = offset(pos, Dir::Up);
        return can_support_center(world, support, Dir::Down);
    }
    let support = offset(pos, direction);
    let s = world.get_state(support.0, support.1, support.2);
    support_face_full(s, direction.opposite())
}

fn bell_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    dir: Dir,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> u16 {
    let attachment = property(state, "attachment").unwrap_or("floor");
    let connected = bell_connected_direction(state);
    let direction = connected.opposite();
    if direction == dir && !bell_can_survive(state, world, pos) && attachment != "double_wall" {
        return BLOCK_AIR;
    }
    let facing = facing_of(state).unwrap_or(Dir::North);
    if dir_axis(dir) == dir_axis(facing) {
        if attachment == "double_wall" && !support_face_full(neighbor, dir) {
            return set_props(
                state,
                &[("attachment", "single_wall"), ("facing", dir_name(dir.opposite()))],
            );
        }
        if attachment == "single_wall"
            && direction.opposite() == dir
            && support_face_full(neighbor, facing)
        {
            return set_prop(state, "attachment", "double_wall");
        }
    }
    state
}

fn lantern_can_survive<W: ShapeWorld + ?Sized>(state: u16, world: &W, pos: (i32, i32, i32)) -> bool {
    let hanging = property(state, "hanging") == Some("true");
    let connected = if hanging { Dir::Down } else { Dir::Up };
    let direction = connected.opposite();
    let support = offset(pos, direction);
    can_support_center(world, support, direction.opposite())
}

fn snow_can_survive<W: ShapeWorld + ?Sized>(
    _state: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> bool {
    let below = world.get_state(pos.0, pos.1 - 1, pos.2);
    let name = block_name(block_of_state(below));
    if matches!(name, "ice" | "packed_ice" | "barrier") {
        return false;
    }
    if matches!(name, "honey_block" | "soul_sand" | "mud") {
        return true;
    }
    collision_face_full(below, Dir::Up) || (name == "snow" && snow_layers(below) == 8)
}

fn is_pressure_plate_name(name: &str) -> bool {
    name.ends_with("_pressure_plate")
}

fn pressure_plate_can_survive<W: ShapeWorld + ?Sized>(world: &W, pos: (i32, i32, i32)) -> bool {
    let support = (pos.0, pos.1 - 1, pos.2);
    let s = world.get_state(support.0, support.1, support.2);
    support_rigid_face(Dir::Up, s) || support_center_face(Dir::Up, s)
}

fn sea_pickle_can_survive<W: ShapeWorld + ?Sized>(world: &W, pos: (i32, i32, i32)) -> bool {
    let support = (pos.0, pos.1 - 1, pos.2);
    let s = world.get_state(support.0, support.1, support.2);
    // `SeaPickleBlock.mayPlaceOn` : `!getCollisionShape().getFaceShape(UP).isEmpty()
    // || isFaceSturdy(UP)`.
    let boxes = block_collision_boxes_for_state(s);
    let top_non_empty = boxes.iter().any(|b| b[4] >= 1.0 - 1.0e-4);
    top_non_empty || support_face_full(s, Dir::Up)
}

fn big_dripleaf_can_survive<W: ShapeWorld + ?Sized>(world: &W, pos: (i32, i32, i32)) -> bool {
    let below = world.get_state(pos.0, pos.1 - 1, pos.2);
    let name = block_name(block_of_state(below));
    name == "big_dripleaf"
        || name == "big_dripleaf_stem"
        || tags::is_in_tag("minecraft:dirt", block_of_state(below))
        || name == "farmland"
        || name == "clay"
        || name == "moss_block"
}

fn is_standing_sign_name(name: &str) -> bool {
    name.ends_with("_sign") && !name.ends_with("_wall_sign") && !name.contains("hanging")
}

fn is_flower_pot_name(name: &str) -> bool {
    name == "flower_pot" || name.starts_with("potted_")
}

fn is_bush_like_name(name: &str) -> bool {
    matches!(
        name,
        "oak_sapling"
            | "spruce_sapling"
            | "birch_sapling"
            | "jungle_sapling"
            | "acacia_sapling"
            | "dark_oak_sapling"
            | "cherry_sapling"
            | "mangrove_propagule"
            | "azalea"
            | "flowering_azalea"
            | "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "wither_rose"
            | "torchflower"
            | "short_grass"
            | "grass"
            | "fern"
            | "dead_bush"
            | "sweet_berry_bush"
            | "brown_mushroom"
            | "red_mushroom"
            | "crimson_fungus"
            | "warped_fungus"
            | "crimson_roots"
            | "warped_roots"
            | "nether_sprouts"
            | "melon_stem"
            | "pumpkin_stem"
            | "attached_melon_stem"
            | "attached_pumpkin_stem"
            | "wheat"
            | "beetroots"
            | "carrots"
            | "potatoes"
            | "nether_wart"
            | "lily_pad"
            | "sugar_cane"
            | "bamboo_sapling"
    )
}

fn is_jungle_log_name(name: &str) -> bool {
    matches!(
        name,
        "jungle_log" | "jungle_wood" | "stripped_jungle_log" | "stripped_jungle_wood"
    )
}

static JUNGLE_LOG_TABLE: std::sync::OnceLock<Box<[bool]>> = std::sync::OnceLock::new();

#[inline]
fn is_jungle_log(neighbor: u16) -> bool {
    let block = block_of_state(neighbor);
    if crate::world::block::is_installed() {
        let table = JUNGLE_LOG_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| is_jungle_log_name(block_name(b as u16)))
                .collect()
        });
        if let Some(&flag) = table.get(block as usize) {
            return flag;
        }
    }
    is_jungle_log_name(block_name(block))
}

fn is_solid_render_approx(block: u16) -> bool {
    if let Some(info) = crate::minecraft_data::block_by_id(block) {
        if info.transparent {
            return false;
        }
    }
    let boxes = crate::physics::collision::block_collision_boxes(block);
    is_face_full(boxes, Face::Up)
        && is_face_full(boxes, Face::Down)
        && is_face_full(boxes, Face::North)
        && is_face_full(boxes, Face::South)
        && is_face_full(boxes, Face::West)
        && is_face_full(boxes, Face::East)
}

/// `BlockState.isSolidRender(level, pos)` approché par l'état : bloc non
/// transparent dont la forme de collision couvre les six faces (cube plein).
/// Used par `RedStoneOreBlock.spawnParticles` / `animateTick`.
pub fn is_solid_render_state(state: u16) -> bool {
    let block = block_of_state(state);
    if let Some(info) = crate::minecraft_data::block_by_id(block) {
        if info.transparent {
            return false;
        }
    }
    let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
    is_face_full(boxes, Face::Up)
        && is_face_full(boxes, Face::Down)
        && is_face_full(boxes, Face::North)
        && is_face_full(boxes, Face::South)
        && is_face_full(boxes, Face::West)
        && is_face_full(boxes, Face::East)
}

fn is_legacy_solid(state: u16) -> bool {
    if is_air_state(state) {
        return false;
    }
    let boxes = block_collision_boxes_for_state(state);
    if boxes.is_empty() {
        return false;
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for b in boxes {
        for a in 0..3 {
            min[a] = min[a].min(b[a]);
            max[a] = max[a].max(b[a + 3]);
        }
    }
    let size = ((max[0] - min[0]) + (max[1] - min[1]) + (max[2] - min[2])) / 3.0;
    size >= 0.7291666666666666 || (max[1] - min[1]) >= 1.0
}

fn bush_can_survive<W: ShapeWorld + ?Sized>(
    state: u16,
    world: &W,
    pos: (i32, i32, i32),
) -> bool {
    let name = block_name(block_of_state(state));
    let below = world.get_state(pos.0, pos.1 - 1, pos.2);
    let below_name = block_name(block_of_state(below));
    match name {
        "dead_bush" => {
            tags::is_in_tag("minecraft:sand", block_of_state(below))
                || tags::is_in_tag("minecraft:terracotta", block_of_state(below))
                || tags::is_in_tag("minecraft:dirt", block_of_state(below))
        }
        "brown_mushroom" | "red_mushroom" => {
            matches!(
                below_name,
                "mycelium" | "podzol" | "crimson_nylium" | "warped_nylium"
            ) || is_solid_render_approx(block_of_state(below))
        }
        "crimson_fungus" | "warped_fungus" => {
            tags::is_in_tag("minecraft:nylium", block_of_state(below))
                || below_name == "mycelium"
                || below_name == "soul_soil"
                || is_dirt_or_farmland(block_of_state(below))
        }
        "crimson_roots" | "warped_roots" | "nether_sprouts" => {
            tags::is_in_tag("minecraft:nylium", block_of_state(below))
                || below_name == "soul_soil"
                || is_dirt_or_farmland(block_of_state(below))
        }
        "nether_wart" => below_name == "soul_sand",
        "lily_pad" => {
            let above = world.get_state(pos.0, pos.1 + 1, pos.2);
            let above_name = block_name(block_of_state(above));
            let below_ok = below_name == "water"
                || matches!(below_name, "ice" | "packed_ice" | "blue_ice" | "frosted_ice");
            let above_ok = !matches!(above_name, "water" | "lava");
            below_ok && above_ok
        }
        "melon_stem" | "pumpkin_stem" | "wheat" | "beetroots" | "carrots"
        | "potatoes" | "attached_melon_stem" | "attached_pumpkin_stem" => {
            below_name == "farmland"
        }
        "mangrove_propagule" => {
            let hanging = property(state, "hanging") == Some("true");
            if hanging {
                // `MangrovePropaguleBlock.canSurvive` : feuilles de palétuvier
                // **au-dessus** (`pos.above()`), pas en dessous.
                let above = world.get_state(pos.0, pos.1 + 1, pos.2);
                block_name(block_of_state(above)) == "mangrove_leaves"
            } else {
                is_dirt_or_farmland(block_of_state(below)) || below_name == "clay"
            }
        }
        "azalea" | "flowering_azalea" => {
            below_name == "clay" || is_dirt_or_farmland(block_of_state(below))
        }
        "sugar_cane" => {
            below_name == "sugar_cane"
                || ((tags::is_in_tag("minecraft:dirt", block_of_state(below))
                    || tags::is_in_tag("minecraft:sand", block_of_state(below)))
                    && [(-1, 0), (1, 0), (0, -1), (0, 1)]
                        .iter()
                        .any(|(dx, dz)| {
                            let s = world.get_state(pos.0 + dx, pos.1 - 1, pos.2 + dz);
                            block_name(block_of_state(s)) == "water"
                        }))
        }
        "bamboo_sapling" => {
            tags::is_in_tag("minecraft:bamboo_plantable_on", block_of_state(below))
        }
        // BushBlock par défaut : `#dirt` ou farmland.
        _ => is_dirt_or_farmland(block_of_state(below)),
    }
}

fn bush_update_shape<W: ShapeWorld + ?Sized>(
    state: u16,
    neighbor: u16,
    world: &W,
    pos: (i32, i32, i32),
    dir: Dir,
) -> u16 {
    let name = block_name(block_of_state(state));
    if name == "attached_melon_stem" || name == "attached_pumpkin_stem" {
        let facing = facing_of(state).unwrap_or(Dir::North);
        let fruit = if name == "attached_melon_stem" {
            "melon"
        } else {
            "pumpkin"
        };
        if dir == facing && block_name(block_of_state(neighbor)) != fruit {
            let stem_name = if name == "attached_melon_stem" {
                "melon_stem"
            } else {
                "pumpkin_stem"
            };
            if let Some(id) = crate::minecraft_data::id_by_name(stem_name) {
                if let Some(staker) =
                    crate::world::block::state_with(id, &[("age", "7")])
                {
                    return staker;
                }
            }
        }
    }
    if name == "mangrove_propagule" {
        let _ = dir;
        return if bush_can_survive(state, world, pos) {
            state
        } else {
            BLOCK_AIR
        };
    }
    if !bush_can_survive(state, world, pos) {
        return BLOCK_AIR;
    }
    if name == "bamboo_sapling"
        && dir == Dir::Up
        && block_name(block_of_state(neighbor)) == "bamboo"
    {
        // `BambooSaplingBlock.updateShape` : `dir == UP && neighbor.is(BAMBOO)`
        // → `setBlock(pos, BAMBOO.defaultBlockState(), 2)`.
        if let Some(bamboo) = crate::minecraft_data::id_by_name("bamboo") {
            return crate::world::block::default_state(bamboo);
        }
    }
    state
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, state_with_over};
    use std::collections::HashMap;

    struct MapWorld {
        states: HashMap<(i32, i32, i32), u16>,
    }

    impl MapWorld {
        fn new(entries: &[((i32, i32, i32), u16)]) -> Self {
            Self {
                states: entries.iter().copied().collect(),
            }
        }
        fn state(&self, x: i32, y: i32, z: i32) -> u16 {
            self.states.get(&(x, y, z)).copied().unwrap_or(0)
        }
    }

    impl ShapeWorld for MapWorld {
        fn get_state(&self, x: i32, y: i32, z: i32) -> u16 {
            self.state(x, y, z)
        }
        fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16) {
            self.states.insert((x, y, z), state);
        }
    }

    fn id(name: &str) -> u16 {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn st(name: &str) -> u16 {
        default_state(id(name))
    }

    fn prop(state: u16, name: &str) -> Option<String> {
        property(state, name).map(str::to_string)
    }

    #[test]
    fn fence_at_edge_connects_to_existing_neighbor_and_stays_stable() {
        let fence = st("oak_fence");
        let stone = st("stone");
        let mut world = MapWorld::new(&[
            ((1, 0, 0), fence),
            ((0, 0, 0), stone), // ouest
            ((2, 0, 0), stone), // est
        ]);
        // Le volume ne contient que la barrière : la pierre ouest/est est un
        // voisin existant hors forme. `updateShapeAtEdge` met à jour la
        // barrière des deux côtés (et la pierre reste inchangée).
        let shape = DiscreteVoxelShape::from_positions([(1, 0, 0)]).unwrap();
        update_shape_at_edge(&mut world, 2, &shape, shape.origin());
        let f = world.get_state(1, 0, 0);
        assert_eq!(prop(f, "west").as_deref(), Some("true"));
        assert_eq!(prop(f, "east").as_deref(), Some("true"));
        assert_eq!(prop(f, "north").as_deref(), Some("false"));
        assert_eq!(prop(f, "south").as_deref(), Some("false"));
        assert_eq!(world.get_state(0, 0, 0), stone);
        assert_eq!(world.get_state(2, 0, 0), stone);

        // `updateFromNeighbourShapes` redonne le même état (idempotent).
        let again = update_from_neighbour_shapes(f, &world, (1, 0, 0));
        assert_eq!(again, f);
    }

    #[test]
    fn stairs_shape_updates_from_perpendicular_stairs() {
        let stair_east = state_with_over(
            st("oak_stairs"),
            &[("facing", "east"), ("half", "bottom")],
        )
        .unwrap();
        let stair_south = state_with_over(
            st("oak_stairs"),
            &[("facing", "south"), ("half", "bottom")],
        )
        .unwrap();
        let world = MapWorld::new(&[
            ((0, 0, 0), stair_east),
            ((1, 0, 0), stair_south), // devant (est) de A
        ]);
        let updated = update_from_neighbour_shapes(stair_east, &world, (0, 0, 0));
        // StairBlock.getStairsShape : facing=east, voisin devant facing=south
        // (axe différent) → outer_right (counterClockWise(east) = north).
        assert_eq!(prop(updated, "shape").as_deref(), Some("outer_right"));
        // Le voisin reste inchangé (pas de forme perpendiculaire devant lui).
        assert_eq!(
            update_from_neighbour_shapes(stair_south, &world, (1, 0, 0)),
            stair_south
        );
    }

    #[test]
    fn walls_update_sides_and_post() {
        let wall = st("stone_brick_wall");
        let mut world = MapWorld::new(&[
            ((0, 0, 0), wall),
            ((1, 0, 0), st("stone")),
        ]);
        let shape = DiscreteVoxelShape::from_positions([(0, 0, 0)]).unwrap();
        update_shape_at_edge(&mut world, 2, &shape, shape.origin());
        let w = update_from_neighbour_shapes(world.get_state(0, 0, 0), &world, (0, 0, 0));
        assert_eq!(prop(w, "east").as_deref(), Some("low"));
        // Connexion d'un seul côté (asymétrie) : poteau levé.
        assert_eq!(prop(w, "up").as_deref(), Some("true"));
    }

    #[test]
    fn torch_and_sign_require_support() {
        let torch = st("torch");
        let sign = st("oak_sign");
        let stone = st("stone");
        // Support absent → air.
        let empty = MapWorld::new(&[((0, 0, 0), torch), ((1, 0, 0), sign)]);
        assert_eq!(
            update_from_neighbour_shapes(torch, &empty, (0, 0, 0)),
            BLOCK_AIR
        );
        assert_eq!(
            update_from_neighbour_shapes(sign, &empty, (1, 0, 0)),
            BLOCK_AIR
        );
        // Support plein dessous → états conservés.
        let solid = MapWorld::new(&[
            ((0, 0, 0), torch),
            ((0, -1, 0), stone),
            ((1, 0, 0), sign),
            ((1, -1, 0), stone),
        ]);
        assert_eq!(
            update_from_neighbour_shapes(torch, &solid, (0, 0, 0)),
            torch
        );
        assert_eq!(update_from_neighbour_shapes(sign, &solid, (1, 0, 0)), sign);
    }

    #[test]
    fn vine_faces_follow_support() {
        let stone = st("stone");
        let vine = state_with_over(st("vine"), &[("north", "true"), ("east", "true")]).unwrap();
        let world = MapWorld::new(&[
            ((0, 0, 0), vine),
            ((0, 0, -1), stone), // nord (accroche)
            // est : air → la face east doit disparaître
        ]);
        let updated = update_from_neighbour_shapes(vine, &world, (0, 0, 0));
        assert_eq!(prop(updated, "north").as_deref(), Some("true"));
        assert_eq!(prop(updated, "east").as_deref(), Some("false"));
        assert_eq!(block_of_state(updated), id("vine"));
    }

    #[test]
    fn update_shape_at_edge_iterates_all_six_directions() {
        // Une seule cellule entourée de six voisins : une face par direction.
        let mut face_count = 0usize;
        let shape = DiscreteVoxelShape::from_positions([(0, 0, 0)]).unwrap();
        shape.for_all_faces(|_, x, y, z| {
            assert_eq!((x, y, z), (0, 0, 0));
            face_count += 1;
        });
        assert_eq!(face_count, 6);
    }
    /// `ButtonBlock`/`LeverBlock`/`DiodeBlock` : support requis selon la face
    /// (bouton mural attaché au mur, au sol sur le dessous, diodes rigides).
    #[test]
    fn boutons_leviers_et_diodes_exigent_un_support() {
        let stone = st("stone");
        let lever_floor = state_with_over(
            st("lever"),
            &[("face", "floor"), ("facing", "north")],
        )
        .unwrap();
        let button_wall = state_with_over(
            st("stone_button"),
            &[("face", "wall"), ("facing", "north")],
        )
        .unwrap();
        let repeater = st("repeater");
        let comparator = st("comparator");

        // Avec support : conservés.
        let stone_below = MapWorld::new(&[((0, -1, 0), stone)]);
        assert_eq!(
            update_from_neighbour_shapes(lever_floor, &stone_below, (0, 0, 0)),
            lever_floor,
            "levier au sol sur pierre"
        );
        let wall_north = MapWorld::new(&[((0, 0, 1), stone)]); // sud de (0,0,0)
        assert_eq!(
            update_from_neighbour_shapes(button_wall, &wall_north, (0, 0, 0)),
            button_wall,
            "bouton mural facing north attaché au mur sud"
        );
        assert_eq!(
            update_from_neighbour_shapes(repeater, &stone_below, (0, 0, 0)),
            repeater
        );
        assert_eq!(
            update_from_neighbour_shapes(comparator, &stone_below, (0, 0, 0)),
            comparator
        );

        // Sans support : air.
        let none = MapWorld::new(&[]);
        assert_eq!(
            update_from_neighbour_shapes(lever_floor, &none, (0, 0, 0)),
            BLOCK_AIR
        );
        assert_eq!(
            update_from_neighbour_shapes(button_wall, &none, (0, 0, 0)),
            BLOCK_AIR
        );
        assert_eq!(
            update_from_neighbour_shapes(repeater, &none, (0, 0, 0)),
            BLOCK_AIR
        );
        assert_eq!(
            update_from_neighbour_shapes(comparator, &none, (0, 0, 0)),
            BLOCK_AIR
        );
    }


    /// `BambooSaplingBlock.updateShape` : un bambou au-dessus convertit la
    /// pousse en `bamboo` par défaut ; un support perdu la retire (air) ; un
    /// voisin non-bambou au-dessus la laisse intacte.
    #[test]
    fn pousse_de_bambou_convertie_par_un_bambou_au_dessus() {
        let sapling = st("bamboo_sapling");
        let bamboo = st("bamboo");
        let dirt = st("dirt");
        let with_dirt = MapWorld::new(&[((0, -1, 0), dirt)]);
        assert_eq!(
            update_shape(sapling, Dir::Up, bamboo, &with_dirt, (0, 0, 0), (0, 1, 0)),
            bamboo,
            "up = bambou → bambou par défaut"
        );
        assert_eq!(
            update_shape(sapling, Dir::Up, sapling, &with_dirt, (0, 0, 0), (0, 1, 0)),
            sapling,
            "voisin du dessus non-bambou : pousse conservée"
        );
        let beside = MapWorld::new(&[((1, 0, 0), bamboo), ((0, -1, 0), dirt)]);
        assert_eq!(
            update_shape(sapling, Dir::East, bamboo, &beside, (0, 0, 0), (1, 0, 0)),
            sapling,
            "bambou latéral : pas de conversion"
        );
        assert_eq!(
            update_shape(sapling, Dir::Down, BLOCK_AIR, &MapWorld::new(&[]), (0, 0, 0), (0, -1, 0)),
            BLOCK_AIR,
            "support perdu → air"
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : construction + `for_all_faces`
    /// d'un volume 16×16×16 creux, ancien `HashSet` contre grille de bits
    /// dense.
    /// `cargo test --bin minecraft_rs --profile test bench_discrete_voxel_shape -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_discrete_voxel_shape() {
        use std::collections::HashSet;
        let positions: Vec<(i32, i32, i32)> = {
            let mut v = Vec::new();
            for x in 0..16 {
                for y in 0..16 {
                    for z in 0..16 {
                        if x == 0 || x == 15 || y == 0 || y == 15 || z == 0 || z == 15 {
                            v.push((x, y, z));
                        }
                    }
                }
            }
            v
        };
        struct Legacy {
            origin: (i32, i32, i32),
            size: (i32, i32, i32),
            filled: HashSet<(i32, i32, i32)>,
        }
        impl Legacy {
            fn from_positions(positions: &[(i32, i32, i32)]) -> Self {
                let mut min = positions[0];
                let mut max = positions[0];
                for &p in positions {
                    min = (min.0.min(p.0), min.1.min(p.1), min.2.min(p.2));
                    max = (max.0.max(p.0), max.1.max(p.1), max.2.max(p.2));
                }
                let size = (max.0 - min.0 + 1, max.1 - min.1 + 1, max.2 - min.2 + 1);
                let filled = positions
                    .iter()
                    .map(|(x, y, z)| (x - min.0, y - min.1, z - min.2))
                    .collect();
                Self { origin: min, size, filled }
            }
            fn is_full(&self, x: i32, y: i32, z: i32) -> bool {
                x >= 0 && y >= 0 && z >= 0
                    && x < self.size.0 && y < self.size.1 && z < self.size.2
                    && self.filled.contains(&(x, y, z))
            }
            fn face_count(&self) -> usize {
                let mut n = 0usize;
                for cycle in [AxisCycle::None, AxisCycle::Forward, AxisCycle::Backward] {
                    let ac = cycle.inverse();
                    let dir_axis = ac.cycle_axis(2);
                    let sizes = [self.size.0, self.size.1, self.size.2];
                    let i = sizes[ac.cycle_axis(0)];
                    let j = sizes[ac.cycle_axis(1)];
                    let k = sizes[dir_axis];
                    for l in 0..i {
                        for i1 in 0..j {
                            let mut flag = false;
                            for j1 in 0..=k {
                                let flag1 = j1 != k
                                    && self.is_full(
                                        ac.cycle(l, i1, j1, 0),
                                        ac.cycle(l, i1, j1, 1),
                                        ac.cycle(l, i1, j1, 2),
                                    );
                                if flag1 != flag {
                                    n += 1;
                                }
                                flag = flag1;
                            }
                        }
                    }
                }
                n
            }
        }
        let legacy_count = {
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for _ in 0..200 {
                let s = Legacy::from_positions(&positions);
                acc += s.face_count();
                std::hint::black_box(s.origin);
            }
            (t.elapsed().as_secs_f64() * 1000.0, acc)
        };
        let dense_count = {
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for _ in 0..200 {
                let s = DiscreteVoxelShape::from_positions(positions.iter().copied()).unwrap();
                s.for_all_faces(|_, _, _, _| acc += 1);
                std::hint::black_box(s.origin);
            }
            (t.elapsed().as_secs_f64() * 1000.0, acc)
        };
        assert_eq!(legacy_count.1, dense_count.1, "même nombre de faces");
        println!(
            "DiscreteVoxelShape 16³ creux ×200 : HashSet {:.2} ms → bitset dense {:.2} ms (×{:.2})",
            legacy_count.0,
            dense_count.0,
            legacy_count.0 / dense_count.0.max(1e-9)
        );
        assert!(dense_count.0 < legacy_count.0);
    }

    /// La table dense `id de bloc → ShapeKind` doit classer chaque bloc du
    /// registre exactement comme la chaîne de noms d'origine (repli), et la
    /// table de support comme les exceptions de noms (feuilles, sable des
    /// âmes/boue, neige, portillons).
    #[test]
    fn table_dense_shape_kind_et_support_egales_au_calcul_direct() {
        crate::minecraft_data::init();
        for id in 0..crate::minecraft_data::block_count() {
            let block = id as u16;
            let name = block_name(block);
            assert_eq!(shape_kind(block), shape_kind_from_name(name), "kind {name}");
            assert_eq!(
                support_class_of_block(block),
                support_class_from_name(name),
                "support {name}"
            );
        }
        // Bloc hors registre : repli sûr (air/unknown), jamais de panique.
        let beyond = crate::minecraft_data::block_count() as u16;
        assert_eq!(shape_kind(beyond), ShapeKind::Other);
        assert_eq!(support_class_of_block(beyond), SupportClass::Normal);
    }

    /// Les tables denses de connexions (barrières, murets, barreaux, portillons,
    /// surcharges de poteau, escaliers), de bûches de jungle et de couches de
    /// neige doivent être strictement égales au calcul par nom/propriété
    /// pour chaque bloc et chaque état du registre.
    #[test]
    fn tables_denses_connexions_et_neige_egales_au_calcul_direct() {
        crate::minecraft_data::init();
        for id in 0..crate::minecraft_data::block_count() {
            let block = id as u16;
            let name = block_name(block);
            let direct = conn_flags_from_name(name);
            assert_eq!(conn_flags(block), direct, "drapeaux {name}");
            assert_eq!(is_exception_for_connection(block), direct & CONN_EXCEPTION != 0, "{name}");
            assert_eq!(is_fence_block(block), direct & CONN_FENCE != 0, "{name}");
            assert_eq!(is_wooden_fence_block(block), direct & CONN_WOODEN_FENCE != 0, "{name}");
            assert_eq!(is_wall_block(block), direct & CONN_WALL != 0, "{name}");
            assert_eq!(is_iron_bars_like(block), direct & CONN_IRON_BARS != 0, "{name}");
            assert_eq!(is_fence_gate_block(block), direct & CONN_FENCE_GATE != 0, "{name}");
            assert_eq!(
                is_wall_post_override(block),
                direct & CONN_WALL_POST_OVERRIDE != 0,
                "{name}"
            );
            assert_eq!(is_stairs_block(block), direct & CONN_STAIRS != 0, "{name}");
            assert_eq!(
                is_jungle_log(crate::world::block::default_state(block)),
                is_jungle_log_name(name),
                "{name}"
            );
        }
        let beyond = crate::minecraft_data::block_count() as u16;
        assert_eq!(conn_flags(beyond), 0);
        assert!(!is_jungle_log(u16::MAX));
        let states = crate::world::block::state_count().min(u16::MAX as usize + 1);
        for state in 0..states as u16 {
            assert_eq!(snow_layers(state), snow_layers_direct(state), "neige état {state}");
        }
        assert_eq!(snow_layers(u16::MAX), snow_layers_direct(u16::MAX));
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de classification des
    /// connexions (`block_name` + suffixes à chaque voisin vs table dense) et de
    /// `snow_layers` (`property` + `parse::<i32>` vs table dense).
    /// `cargo test --bin minecraft_rs --profile test bench_connexions_denses -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_connexions_denses() {
        crate::minecraft_data::init();
        let names = [
            "oak_leaves", "barrier", "pumpkin", "shulker_box", "oak_fence",
            "nether_brick_fence", "cobblestone_wall", "iron_bars", "glass_pane",
            "oak_fence_gate", "torch", "stone_pressure_plate", "oak_sign",
            "oak_hanging_sign", "white_banner", "stone_stairs", "jungle_log",
        ];
        let blocks: Vec<u16> = names
            .iter()
            .map(|n| crate::minecraft_data::id_by_name(n).expect(n))
            .collect();
        let states: Vec<u16> = blocks
            .iter()
            .map(|&b| crate::world::block::default_state(b))
            .collect();
        let snow_block = crate::minecraft_data::id_by_name("snow").unwrap();
        let snow_states: Vec<u16> = (1..=8)
            .map(|layer| {
                let value = layer.to_string();
                crate::world::block::state_with(snow_block, &[("layers", value.as_str())])
                    .unwrap()
            })
            .collect();
        let n = 500_000usize;
        let run_old = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                let name = block_name(b);
                acc = acc.wrapping_add(conn_flags_from_name(name) as usize);
                let _ = is_jungle_log_name(name);
            }
            for i in 0..n {
                acc = acc.wrapping_add(snow_layers_direct(snow_states[i % snow_states.len()]) as usize);
            }
            std::hint::black_box(acc)
        };
        let run_new = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                acc = acc.wrapping_add(conn_flags(b) as usize);
                let _ = is_jungle_log(states[i % states.len()]);
            }
            for i in 0..n {
                acc = acc.wrapping_add(snow_layers(snow_states[i % snow_states.len()]) as usize);
            }
            std::hint::black_box(acc)
        };
        let _ = (run_old(), run_new());
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = run_old();
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = run_new();
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "[CONN-DENSE] {n} classifications + {n} couches de neige : noms/property {best_old:.3} ms → tables denses {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût de la classification
    /// `update_shape` / support (chemin ancien : `block_name` + chaîne de
    /// suffixes à chaque appel ; chemin actuel : une lecture de table dense).
    /// `cargo test --bin minecraft_rs --profile test bench_dispatch_shape_kind -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_dispatch_shape_kind() {
        crate::minecraft_data::init();
        let names = [
            "stone", "oak_fence", "nether_brick_fence", "cobblestone_wall",
            "oak_fence_gate", "stone_stairs", "chest", "oak_door", "tall_grass",
            "grass_block", "vine", "glow_lichen", "torch", "redstone_wall_torch",
            "lantern", "ladder", "cocoa", "bell", "campfire", "snow",
            "white_carpet", "oak_sign", "oak_hanging_sign", "white_banner",
            "stone_pressure_plate", "repeater", "lever", "sea_pickle",
            "big_dripleaf", "flower_pot", "dandelion",
        ];
        let blocks: Vec<u16> = names
            .iter()
            .map(|n| crate::minecraft_data::id_by_name(n).expect(n))
            .collect();
        let n = 500_000usize;
        let run_old = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                let k = shape_kind_from_name(block_name(b));
                let c = support_class_from_name(block_name(b));
                acc = acc.wrapping_add(k as usize ^ (c as usize) << 8);
            }
            std::hint::black_box(acc)
        };
        let run_new = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let b = blocks[i % blocks.len()];
                let k = shape_kind(b);
                let c = support_class_of_block(b);
                acc = acc.wrapping_add(k as usize ^ (c as usize) << 8);
            }
            std::hint::black_box(acc)
        };
        let _ = (run_old(), run_new());
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = run_old();
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = run_new();
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "[SHAPE-KIND] {n} classifications : nom+suffixes {best_old:.3} ms → table dense {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}
