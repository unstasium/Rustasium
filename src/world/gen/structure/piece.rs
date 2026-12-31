//! `StructurePiece` (port de `world/level/levelgen/structure/StructurePiece.java`)
//! et transformations d'états (`BlockState.rotate`/`mirror`) utilisées par les
//! templates NBT.
//!
//! Une pièce porte :
//! - une `BoundingBox` **mutable** (les pièces l'ajustent : `move`, hauteur de
//!   terrain, `ScatteredFeaturePiece.updateHeightPositionToLowestGroundHeight`) ;
//! - une orientation horizontale (`Dir`) dont dérivent `mirror`/`rotation`
//!   comme `StructurePiece.setOrientation` ;
//! - les helpers d'écriture `placeBlock`/`generateBox`/`fillColumnDown`
//!   bornés par la zone inscriptible du chunk courant (`placeInChunk`).
//!
//! Les écritures passent par le trait [`StructureWorld`] (implémenté par le
//! chunk en cours de génération) : positions hors du chunk = air en lecture,
//! écriture ignorée (documenté, comme le `WorldGenRegion` hors région).

use std::rc::Rc;

use super::super::block_predicate::Dir;
use super::super::chunk_gen::HeightmapKind;
use super::super::rng::Rng;
use super::bounding::BoundingBox;
use super::template::StructureTemplate;
use crate::world::block::{block_of_state, state_properties, state_with};

// ─────────────────────────────────────────────────────────────────────────────
// Rotation / Mirror
// ─────────────────────────────────────────────────────────────────────────────

/// `world/level/block/Rotation.java`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    None,
    Clockwise90,
    Clockwise180,
    CounterClockwise90,
}

impl Rotation {
    /// `Rotation.rotate(Direction)` : **les directions verticales sont
    /// inchangées** (`Rotation.rotate` ignore l'axe Y).
    pub fn rotate_dir(self, dir: Dir) -> Dir {
        use Dir::*;
        if matches!(dir, Up | Down) {
            return dir;
        }
        match self {
            Rotation::None => dir,
            Rotation::Clockwise90 => match dir {
                North => East,
                East => South,
                South => West,
                West => North,
                other => other,
            },
            Rotation::Clockwise180 => match dir {
                North => South,
                South => North,
                East => West,
                West => East,
                other => other,
            },
            Rotation::CounterClockwise90 => match dir {
                North => West,
                West => South,
                South => East,
                East => North,
                other => other,
            },
        }
    }

    /// `Rotation.rotate(int, int)` (propriété `rotation` 16 valeurs).
    pub fn rotate_index(self, value: i32, bound: i32) -> i32 {
        match self {
            Rotation::None => value,
            Rotation::Clockwise90 => (value + bound / 4) % bound,
            Rotation::Clockwise180 => (value + bound / 2) % bound,
            Rotation::CounterClockwise90 => (value + bound * 3 / 4) % bound,
        }
    }

    /// `Rotation.getRotated(Rotation)` : composition des deux rotations
    /// autour de l'axe Y (addition modulo 4 ; les rotations commutent).
    pub fn rotated(self, other: Rotation) -> Rotation {
        let index = |r: Rotation| match r {
            Rotation::None => 0u8,
            Rotation::Clockwise90 => 1,
            Rotation::Clockwise180 => 2,
            Rotation::CounterClockwise90 => 3,
        };
        match (index(self) + index(other)) % 4 {
            0 => Rotation::None,
            1 => Rotation::Clockwise90,
            2 => Rotation::Clockwise180,
            _ => Rotation::CounterClockwise90,
        }
    }

    /// `Rotation.getRandom` (`Util.getRandom(values(), rnd)`).
    pub fn random(rng: &mut Rng) -> Self {
        match rng.next_int_bounded(4) {
            0 => Rotation::None,
            1 => Rotation::Clockwise90,
            2 => Rotation::Clockwise180,
            _ => Rotation::CounterClockwise90,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Rotation::None => "none",
            Rotation::Clockwise90 => "clockwise_90",
            Rotation::Clockwise180 => "180",
            Rotation::CounterClockwise90 => "counterclockwise_90",
        }
    }
}

/// `world/level/block/Mirror.java`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirror {
    None,
    LeftRight,
    FrontBack,
}

impl Mirror {
    /// `Mirror.mirror(Direction)`.
    pub fn mirror_dir(self, dir: Dir) -> Dir {
        match (self, dir) {
            (Mirror::FrontBack, Dir::East) => Dir::West,
            (Mirror::FrontBack, Dir::West) => Dir::East,
            (Mirror::LeftRight, Dir::North) => Dir::South,
            (Mirror::LeftRight, Dir::South) => Dir::North,
            _ => dir,
        }
    }

    /// `Mirror.mirror(int, int)` (propriété `rotation` 16 valeurs).
    pub fn mirror_index(self, value: i32, bound: i32) -> i32 {
        let half = bound / 2;
        let j = if value > half { value - bound } else { value };
        match self {
            Mirror::FrontBack => (bound - j) % bound,
            Mirror::LeftRight => (half - j + bound) % bound,
            Mirror::None => value,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mirror::None => "none",
            Mirror::LeftRight => "left_right",
            Mirror::FrontBack => "front_back",
        }
    }
}

/// `FrontAndTop` (`core/FrontAndTop.java`) : propriété `orientation` du bloc
/// `jigsaw` (front + top, 12 valeurs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontAndTop {
    pub front: Dir,
    pub top: Dir,
}

impl FrontAndTop {
    /// Parse `"north_up"` (front_top).
    pub fn parse(value: &str) -> Option<Self> {
        let (front, top) = value.split_once('_')?;
        Some(Self {
            front: dir_of_name(front)?,
            top: dir_of_name(top)?,
        })
    }

    pub fn name(self) -> String {
        format!("{}_{}", name_of_dir(self.front), name_of_dir(self.top))
    }

    /// `FrontAndTop.rotate(Rotation)` : rotation des deux directions.
    pub fn rotate(self, rotation: Rotation) -> Self {
        Self {
            front: rotation.rotate_dir(self.front),
            top: rotation.rotate_dir(self.top),
        }
    }

    /// `Mirror.mirror` sur l'orientation (`OctahedralGroup.rotate`).
    pub fn mirrored(self, mirror: Mirror) -> Self {
        Self {
            front: mirror.mirror_dir(self.front),
            top: mirror.mirror_dir(self.top),
        }
    }
}

/// `StructureTemplate.transform(Vec3, Mirror, Rotation, BlockPos)` : position
/// exacte (doubles) après miroir puis rotation autour de `pivot` (les formules
/// diffèrent de `transform_pos` : `1.0 - d` pour le miroir et `+1` de bord).
pub fn transform_vec3(
    (x, y, z): (f64, f64, f64),
    mirror: Mirror,
    rotation: Rotation,
    pivot: (i32, i32, i32),
) -> (f64, f64, f64) {
    let mut d0 = x;
    let mut d1 = y;
    let mut d2 = z;
    let mirrored = match mirror {
        Mirror::LeftRight => {
            d2 = 1.0 - d2;
            true
        }
        Mirror::FrontBack => {
            d0 = 1.0 - d0;
            true
        }
        Mirror::None => false,
    };
    let i = pivot.0 as f64;
    let j = pivot.2 as f64;
    match rotation {
        Rotation::CounterClockwise90 => (i - j + d2, d1, (i + j + 1.0) - d0),
        Rotation::Clockwise90 => ((i + j + 1.0) - d2, d1, (j - i) + d0),
        Rotation::Clockwise180 => (i + i + 1.0 - d0, d1, j + j + 1.0 - d2),
        Rotation::None => {
            if mirrored {
                (d0, d1, d2)
            } else {
                (x, y, z)
            }
        }
    }
}

/// `StructureTemplate.transform(BlockPos, mirror, rotation, pivot)` (positions).
pub fn transform_pos(
    (x, y, z): (i32, i32, i32),
    mirror: Mirror,
    rotation: Rotation,
    pivot: (i32, i32, i32),
) -> (i32, i32, i32) {
    let mut i = x;
    let mut k = z;
    let mirrored = mirror != Mirror::None;
    match mirror {
        Mirror::LeftRight => k = -k,
        Mirror::FrontBack => i = -i,
        Mirror::None => {}
    }
    let (px, pz) = (pivot.0, pivot.2);
    match rotation {
        Rotation::CounterClockwise90 => (px - pz + k, y, px + pz - i),
        Rotation::Clockwise90 => (px + pz - k, y, pz - px + i),
        Rotation::Clockwise180 => (px + px - i, y, pz + pz - k),
        Rotation::None => {
            if mirrored {
                (i, y, k)
            } else {
                (x, y, z)
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Rotation / mirror d'états de blocs (`BlockState.rotate`/`mirror`)
// ─────────────────────────────────────────────────────────────────────────────

/// Direction d'une propriété `facing` (`up`/`down` inclus).
fn dir_of_name(name: &str) -> Option<Dir> {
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

fn name_of_dir(dir: Dir) -> &'static str {
    match dir {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
    }
}

/// `Rotation.rotate` sur un état : `facing`, `axis`, `rotation` (16), `shape`
/// (rails), booléens directionnels (`north`/`east`/…, vignes).
pub fn rotate_state(state: u16, rotation: Rotation) -> u16 {
    if rotation == Rotation::None {
        return state;
    }
    let block = block_of_state(state);
    let props = state_properties(state);
    if props.is_empty() {
        return state;
    }
    let mut out: Vec<(String, String)> = Vec::with_capacity(props.len());
    for (name, value) in props {
        let new_value = match name.as_str() {
            "facing" => dir_of_name(value)
                .map(|d| name_of_dir(rotation.rotate_dir(d)).to_string())
                .unwrap_or_else(|| value.clone()),
            "axis" => match rotation {
                Rotation::Clockwise90 | Rotation::CounterClockwise90 => match value.as_str() {
                    "x" => "z".to_string(),
                    "z" => "x".to_string(),
                    _ => value.clone(),
                },
                _ => value.clone(),
            },
            "rotation" => {
                let v = value.parse::<i32>().unwrap_or(0);
                rotation.rotate_index(v, 16).to_string()
            }
            // `JigsawBlock.rotate` : rotation des directions front/top.
            "orientation" => FrontAndTop::parse(value)
                .map(|o| o.rotate(rotation).name())
                .unwrap_or_else(|| value.clone()),
            "shape" => rotate_shape(value, rotation).unwrap_or_else(|| value.clone()),
            "north" | "east" | "south" | "west" => {
                let dir = dir_of_name(name).expect("direction");
                let rotated = rotation.rotate_dir(dir);
                if rotated == dir {
                    value.clone()
                } else {
                    // La valeur booléenne migre vers la propriété de la
                    // direction tournée : gérée par `rotate_directional_bools`.
                    value.clone()
                }
            }
            _ => value.clone(),
        };
        out.push((name.clone(), new_value));
    }
    // Booléens directionnels : échange des valeurs entre propriétés.
    rotate_directional_bools(&mut out, rotation);
    let refs: Vec<(&str, &str)> = out.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    state_with(block, &refs).unwrap_or(state)
}

/// Échange les booléens `north`/`east`/`south`/`west` selon la rotation
/// (`VineBlock.rotate`, `MultifaceBlock.rotate`).
fn rotate_directional_bools(props: &mut [(String, String)], rotation: Rotation) {
    let dirs = ["north", "east", "south", "west"];
    let has = |props: &[(String, String)], name: &str| props.iter().any(|(n, _)| n == name);
    if !dirs.iter().all(|d| has(props, d)) {
        return;
    }
    let old: Vec<String> = dirs
        .iter()
        .map(|d| {
            props
                .iter()
                .find(|(n, _)| n == d)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        })
        .collect();
    for (i, name) in dirs.iter().enumerate() {
        let dir = dir_of_name(name).expect("direction");
        let source = rotation.rotate_dir(dir);
        let j = dirs
            .iter()
            .position(|d| *d == name_of_dir(source))
            .expect("direction horizontale");
        if let Some(slot) = props.iter_mut().find(|(n, _)| n == name) {
            slot.1 = old[j].clone();
            let _ = i;
        }
    }
}

/// `StairBlock`/`RailBlock` : rotation de la propriété `shape`.
fn rotate_shape(value: &str, rotation: Rotation) -> Option<String> {
    // Rails (`RailShape`).
    let rail = match value {
        "north_south" | "east_west" | "ascending_east" | "ascending_west" | "ascending_north"
        | "ascending_south" | "south_east" | "south_west" | "north_west" | "north_east" => true,
        _ => false,
    };
    if rail {
        let rotated = match rotation {
            Rotation::Clockwise180 => match value {
                "ascending_east" => "ascending_west",
                "ascending_west" => "ascending_east",
                "ascending_north" => "ascending_south",
                "ascending_south" => "ascending_north",
                "south_east" => "north_west",
                "south_west" => "north_east",
                "north_west" => "south_east",
                "north_east" => "south_west",
                other => other,
            },
            Rotation::CounterClockwise90 => match value {
                "ascending_east" => "ascending_north",
                "ascending_west" => "ascending_south",
                "ascending_north" => "ascending_west",
                "ascending_south" => "ascending_east",
                "south_east" => "north_east",
                "south_west" => "south_east",
                "north_west" => "south_west",
                "north_east" => "north_west",
                "north_south" => "east_west",
                "east_west" => "north_south",
                other => other,
            },
            Rotation::Clockwise90 => match value {
                "ascending_east" => "ascending_south",
                "ascending_west" => "ascending_north",
                "ascending_north" => "ascending_east",
                "ascending_south" => "ascending_west",
                "south_east" => "south_west",
                "south_west" => "north_west",
                "north_west" => "north_east",
                "north_east" => "south_east",
                "north_south" => "east_west",
                "east_west" => "north_south",
                other => other,
            },
            Rotation::None => value,
        };
        return Some(rotated.to_string());
    }
    // Escaliers : `rotate` ne change que `facing` (déjà traité).
    None
}

/// `Mirror.mirror` sur un état : `facing`, `rotation`, `hinge` (portes),
/// booléens directionnels, `shape` (rails/`StairBlock.mirror`).
pub fn mirror_state(state: u16, mirror: Mirror) -> u16 {
    if mirror == Mirror::None {
        return state;
    }
    let block = block_of_state(state);
    let props = state_properties(state);
    if props.is_empty() {
        return state;
    }
    // `StairBlock.mirror` : rotation 180° + inversion du `shape` selon l'axe.
    let facing = props
        .iter()
        .find(|(n, _)| n == "facing")
        .and_then(|(_, v)| dir_of_name(v));
    let shape = props
        .iter()
        .find(|(n, _)| n == "shape")
        .map(|(_, v)| v.clone());
    if let (Some(facing), Some(shape)) = (facing, shape.clone()) {
        if shape.starts_with("inner_") || shape.starts_with("outer_") {
            let axis_z = matches!(facing, Dir::North | Dir::South);
            let axis_x = matches!(facing, Dir::East | Dir::West);
            let swap =
                (mirror == Mirror::LeftRight && axis_z) || (mirror == Mirror::FrontBack && axis_x);
            if swap {
                // `LEFT_RIGHT` + axe Z inverse aussi les coudes `inner_*` ;
                // `FRONT_BACK` + axe X ne touche qu'aux `outer_*`.
                let flip_inner = mirror == Mirror::LeftRight;
                let flipped = match shape.as_str() {
                    "inner_left" if flip_inner => "inner_right",
                    "inner_right" if flip_inner => "inner_left",
                    "outer_left" => "outer_right",
                    "outer_right" => "outer_left",
                    other => other,
                };
                // `rotate(CLOCKWISE_180)` puis `setValue(SHAPE, …)`.
                let rotated = rotate_state(state, Rotation::Clockwise180);
                let block = block_of_state(rotated);
                let mut pairs: Vec<(String, String)> = state_properties(rotated).to_vec();
                for (name, value) in pairs.iter_mut() {
                    if name == "shape" {
                        *value = flipped.to_string();
                    }
                }
                let refs: Vec<(&str, &str)> = pairs
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                return state_with(block, &refs).unwrap_or(rotated);
            }
        }
    }
    let mut out: Vec<(String, String)> = Vec::with_capacity(props.len());
    for (name, value) in props {
        let new_value = match name.as_str() {
            "facing" => dir_of_name(value)
                .map(|d| name_of_dir(mirror.mirror_dir(d)).to_string())
                .unwrap_or_else(|| value.clone()),
            "rotation" => {
                let v = value.parse::<i32>().unwrap_or(0);
                mirror.mirror_index(v, 16).to_string()
            }
            // `JigsawBlock.mirror` : `Mirror.rotation().rotate(orientation)`.
            "orientation" => FrontAndTop::parse(value)
                .map(|o| o.mirrored(mirror).name())
                .unwrap_or_else(|| value.clone()),
            "hinge" => match value.as_str() {
                "left" => "right".to_string(),
                "right" => "left".to_string(),
                _ => value.clone(),
            },
            "shape" => mirror_shape(value, mirror).unwrap_or_else(|| value.clone()),
            _ => value.clone(),
        };
        out.push((name.clone(), new_value));
    }
    // Booléens directionnels.
    let dirs = ["north", "east", "south", "west"];
    let has = |props: &[(String, String)], name: &str| props.iter().any(|(n, _)| n == name);
    if dirs.iter().all(|d| has(&out, d)) {
        let old: Vec<String> = dirs
            .iter()
            .map(|d| {
                out.iter()
                    .find(|(n, _)| n == d)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default()
            })
            .collect();
        for name in dirs {
            let dir = dir_of_name(name).expect("direction");
            let source = mirror.mirror_dir(dir);
            let j = dirs
                .iter()
                .position(|d| *d == name_of_dir(source))
                .expect("direction horizontale");
            if let Some(slot) = out.iter_mut().find(|(n, _)| n == name) {
                slot.1 = old[j].clone();
            }
        }
    }
    // Escaliers : `StairBlock.mirror` ajuste aussi `shape`. Contrairement à
    // `rotate` (qui ne touche qu'à `facing`), le miroir inverse les coudes
    // `inner_*`/`outer_*` quand l'axe du `facing` d'origine est celui que le
    // miroir retourne (`LEFT_RIGHT` → axe Z, `FRONT_BACK` → axe X).
    let block_name = crate::minecraft_data::block_name(block);
    if block_name.ends_with("_stairs") {
        if let Some(orig_facing) = crate::world::block::property(state, "facing") {
            let swap_outer = matches!(
                (mirror, orig_facing),
                (Mirror::LeftRight, "north" | "south") | (Mirror::FrontBack, "east" | "west")
            );
            let swap_inner = matches!(
                (mirror, orig_facing),
                (Mirror::LeftRight, "north" | "south")
            );
            if swap_outer || swap_inner {
                if let Some(slot) = out.iter_mut().find(|(n, _)| n == "shape") {
                    slot.1 = match slot.1.as_str() {
                        "outer_left" if swap_outer => "outer_right".to_string(),
                        "outer_right" if swap_outer => "outer_left".to_string(),
                        "inner_left" if swap_inner => "inner_right".to_string(),
                        "inner_right" if swap_inner => "inner_left".to_string(),
                        other => other.to_string(),
                    };
                }
            }
        }
    }
    let refs: Vec<(&str, &str)> = out.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    state_with(block, &refs).unwrap_or(state)
}

/// `RailBlock.mirror` (partie `shape`).
fn mirror_shape(value: &str, mirror: Mirror) -> Option<String> {
    let rail = matches!(
        value,
        "north_south"
            | "east_west"
            | "ascending_east"
            | "ascending_west"
            | "ascending_north"
            | "ascending_south"
            | "south_east"
            | "south_west"
            | "north_west"
            | "north_east"
    );
    if !rail {
        return None;
    }
    let out = match mirror {
        Mirror::LeftRight => match value {
            "ascending_north" => "ascending_south",
            "ascending_south" => "ascending_north",
            "south_east" => "north_east",
            "south_west" => "north_west",
            "north_west" => "south_west",
            "north_east" => "south_east",
            other => other,
        },
        Mirror::FrontBack => match value {
            "ascending_east" => "ascending_west",
            "ascending_west" => "ascending_east",
            "south_east" => "south_west",
            "south_west" => "south_east",
            "north_west" => "north_east",
            "north_east" => "north_west",
            other => other,
        },
        Mirror::None => value,
    };
    Some(out.to_string())
}

// ─────────────────────────────────────────────────────────────────────────────
// Vue du monde pendant la génération
// ─────────────────────────────────────────────────────────────────────────────

/// Lecture/écriture des blocs pendant le placement d'une structure.
///
/// Implémenté par le chunk en cours de génération : les positions du chunk
/// courant lisent/écrivent le chunk (les écritures d'une même passe sont donc
/// relues) ; hors du chunk, la lecture renvoie de l'air et l'écriture est
/// ignorée (portée documentée — équivalent du `WorldGenRegion` hors région).
pub trait StructureWorld {
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16;
    fn set_state(&mut self, x: i32, y: i32, z: i32, state: u16);
    /// `WorldGenLevel.getHeight(type, x, z)` = premier `y` disponible
    /// au-dessus du bloc le plus haut (`Heightmap.getFirstAvailable`).
    fn get_height(&self, kind: HeightmapKind, x: i32, z: i32) -> i32;
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
    /// `Level.getSeed()` (graine des processeurs `CappedProcessor`).
    fn seed(&self) -> i64;
    /// `MineShaftPiece.isInInvalidLocation` : biome bloquant
    /// (`BiomeTags.MINESHAFT_BLOCKING` = `deep_dark`) au point demandé.
    /// Repli `false` (aucun blocage) pour les vues qui ne l'implémentent pas.
    fn blocking_biome(&self, x: i32, y: i32, z: i32) -> bool {
        let _ = (x, y, z);
        false
    }
    /// Associe la table de butin `table` au coffre en `(x, y, z)` posé par la
    /// structure (`ChestBlockEntity.setLootTable` du worldgen) : le contenu
    /// est tiré **à la première ouverture** (`unpack_loot`). Défaut : sans
    /// effet (vues de test / pièces sans coffre).
    fn set_chest_loot(&mut self, x: i32, y: i32, z: i32, table: &str) {
        let _ = (x, y, z, table);
    }
    /// Variante avec `LootTableSeed` (`RandomizableContainerBlockEntity.
    /// setLootTable(loot, random.nextLong())` / `placeInWorld`). Défaut :
    /// ignore la graine (vues de test).
    fn set_chest_loot_with_seed(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        table: &str,
        seed: i64,
    ) {
        let _ = seed;
        self.set_chest_loot(x, y, z, table);
    }
    /// `StructureTemplateManager.getOrCreate` : template NBT par nom court
    /// (utilisé par le moteur jigsaw pour poser les `PoolElement`s). Défaut :
    /// `None` (vues de test sans gestionnaire de templates).
    fn template(&self, name: &str) -> Option<Rc<StructureTemplate>> {
        let _ = name;
        None
    }
    /// `FeaturePoolElement.place` : pose la `PlacedFeature` désignée (nom court,
    /// ex. `spruce`, `sculk_patch_ancient_city`) en `pos` avec le RNG de la
    /// pièce. Défaut : sans effet (vues de test sans registre de features).
    fn place_feature(&mut self, name: &str, rng: &mut Rng, pos: (i32, i32, i32)) -> bool {
        let _ = (name, rng, pos);
        false
    }
    /// `StructureTemplate.placeInWorld` : NBT de block entity porté par un
    /// bloc posé (`StructureBlockInfo.nbt`, compound `saveWithId`). Le
    /// `StructureWorld` du worldgen le met en attente pour matérialiser le
    /// `BlockEntity` à l'insertion du chunk (`BlockEntity.load`). Défaut :
    /// sans effet (vues de test / `/place`, qui appliquent eux-mêmes le NBT).
    fn set_block_entity(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        nbt: &super::super::nbt::Tag,
    ) {
        let _ = (x, y, z, nbt);
    }
    /// `StructureTemplate.placeEntities` / `createChest` : entité créée par la
    /// structure (`addFreshEntityWithPassengers`), en coordonnées worldgen
    /// Vanilla. Défaut : sans effet (vues de test / chargement de bloc de
    /// structure).
    fn spawn_template_entity(&mut self, spawn: super::StructureEntitySpawn) {
        let _ = spawn;
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// StructurePiece
// ─────────────────────────────────────────────────────────────────────────────

/// Base commune des pièces (`StructurePiece` Java).
#[derive(Clone, Debug)]
pub struct PieceBase {
    pub bounding_box: BoundingBox,
    pub orientation: Option<Dir>,
    pub mirror: Mirror,
    pub rotation: Rotation,
    pub gen_depth: i32,
}

impl PieceBase {
    pub fn new(gen_depth: i32, bounding_box: BoundingBox) -> Self {
        Self {
            bounding_box,
            orientation: None,
            mirror: Mirror::None,
            rotation: Rotation::None,
            gen_depth,
        }
    }

    /// `StructurePiece.setOrientation` (mirror/rotation dérivés).
    pub fn set_orientation(&mut self, dir: Option<Dir>) {
        self.orientation = dir;
        match dir {
            None => {
                self.mirror = Mirror::None;
                self.rotation = Rotation::None;
            }
            Some(Dir::South) => {
                self.mirror = Mirror::LeftRight;
                self.rotation = Rotation::None;
            }
            Some(Dir::West) => {
                self.mirror = Mirror::LeftRight;
                self.rotation = Rotation::Clockwise90;
            }
            Some(Dir::East) => {
                self.mirror = Mirror::None;
                self.rotation = Rotation::Clockwise90;
            }
            // NORTH et repli : identité.
            _ => {
                self.mirror = Mirror::None;
                self.rotation = Rotation::None;
            }
        }
    }

    /// `StructurePiece.makeBoundingBox`.
    pub fn make_bounding_box(
        x: i32,
        y: i32,
        z: i32,
        dir: Dir,
        size_x: i32,
        size_y: i32,
        size_z: i32,
    ) -> BoundingBox {
        BoundingBox::orient_box(x, y, z, 0, 0, 0, size_x, size_y, size_z, dir)
    }

    /// `StructurePiece.getWorldX`.
    pub fn world_x(&self, lx: i32, lz: i32) -> i32 {
        match self.orientation {
            None => lx,
            Some(Dir::North) | Some(Dir::South) => self.bounding_box.min_x + lx,
            Some(Dir::West) => self.bounding_box.max_x - lz,
            Some(Dir::East) => self.bounding_box.min_x + lz,
            _ => lx,
        }
    }

    /// `StructurePiece.getWorldY`.
    pub fn world_y(&self, ly: i32) -> i32 {
        if self.orientation.is_none() {
            ly
        } else {
            ly + self.bounding_box.min_y
        }
    }

    /// `StructurePiece.getWorldZ`.
    pub fn world_z(&self, lx: i32, lz: i32) -> i32 {
        match self.orientation {
            None => lz,
            Some(Dir::North) => self.bounding_box.max_z - lz,
            Some(Dir::South) => self.bounding_box.min_z + lz,
            Some(Dir::West) | Some(Dir::East) => self.bounding_box.min_z + lx,
            _ => lz,
        }
    }

    /// `StructurePiece.getWorldPos`.
    pub fn world_pos(&self, lx: i32, ly: i32, lz: i32) -> (i32, i32, i32) {
        (self.world_x(lx, lz), self.world_y(ly), self.world_z(lx, lz))
    }

    /// `StructurePiece.getLocatorPosition`.
    pub fn locator_position(&self) -> (i32, i32, i32) {
        self.bounding_box.center()
    }

    /// `StructurePiece.isCloseToChunk(chunkPos, distance)`.
    pub fn is_close_to_chunk(&self, chunk_x: i32, chunk_z: i32, distance: i32) -> bool {
        let min_x = chunk_x * 16;
        let min_z = chunk_z * 16;
        self.bounding_box.intersects_xz(
            min_x - distance,
            min_z - distance,
            min_x + 15 + distance,
            min_z + 15 + distance,
        )
    }

    /// `StructurePiece.placeBlock` : état tourné/mirroré, borné par la zone
    /// inscriptible (`writable`).
    pub fn place_block(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        state: u16,
        lx: i32,
        ly: i32,
        lz: i32,
    ) {
        let (x, y, z) = self.world_pos(lx, ly, lz);
        if !writable.is_inside(x, y, z) {
            return;
        }
        let mut state = state;
        if self.mirror != Mirror::None {
            state = mirror_state(state, self.mirror);
        }
        if self.rotation != Rotation::None {
            state = rotate_state(state, self.rotation);
        }
        world.set_state(x, y, z, state);
    }

    /// `StructurePiece.getBlock` (air hors zone inscriptible).
    pub fn get_block(
        &self,
        world: &dyn StructureWorld,
        writable: &BoundingBox,
        lx: i32,
        ly: i32,
        lz: i32,
    ) -> u16 {
        let (x, y, z) = self.world_pos(lx, ly, lz);
        if !writable.is_inside(x, y, z) {
            return 0;
        }
        world.get_state(x, y, z)
    }

    /// `StructurePiece.isInterior`.
    pub fn is_interior(
        &self,
        world: &dyn StructureWorld,
        writable: &BoundingBox,
        lx: i32,
        ly: i32,
        lz: i32,
    ) -> bool {
        let (x, y, z) = self.world_pos(lx, ly + 1, lz);
        if !writable.is_inside(x, y, z) {
            return false;
        }
        y < world.get_height(HeightmapKind::OceanFloorWg, x, z)
    }

    /// `StructurePiece.generateBox` (contour `edge`, intérieur `fill`).
    #[allow(clippy::too_many_arguments)]
    pub fn generate_box(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
        edge: u16,
        fill: u16,
        exclude_air: bool,
    ) {
        for y in y1..=y2 {
            for x in x1..=x2 {
                for z in z1..=z2 {
                    if exclude_air && self.get_block(world, writable, x, y, z) == 0 {
                        continue;
                    }
                    let is_edge = y == y1 || y == y2 || x == x1 || x == x2 || z == z1 || z == z2;
                    let state = if is_edge { edge } else { fill };
                    self.place_block(world, writable, state, x, y, z);
                }
            }
        }
    }

    /// `StructurePiece.generateAirBox`.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_air_box(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
    ) {
        self.generate_box(world, writable, x1, y1, z1, x2, y2, z2, 0, 0, false);
    }

    /// `StructurePiece.generateMaybeBox`.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_maybe_box(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        rng: &mut Rng,
        probability: f32,
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
        edge: u16,
        fill: u16,
        exclude_air: bool,
        interior_only: bool,
    ) {
        for y in y1..=y2 {
            for x in x1..=x2 {
                for z in z1..=z2 {
                    if rng.next_float() > probability {
                        continue;
                    }
                    if exclude_air && self.get_block(world, writable, x, y, z) == 0 {
                        continue;
                    }
                    if interior_only && !self.is_interior(world, writable, x, y, z) {
                        continue;
                    }
                    let is_edge = y == y1 || y == y2 || x == x1 || x == x2 || z == z1 || z == z2;
                    let state = if is_edge { edge } else { fill };
                    self.place_block(world, writable, state, x, y, z);
                }
            }
        }
    }

    /// `StructurePiece.generateUpperHalfSphere` (demi-sphère supérieure).
    #[allow(clippy::too_many_arguments)]
    pub fn generate_upper_half_sphere(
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
        exclude_air: bool,
    ) {
        let f = (x2 - x1 + 1) as f32;
        let f1 = (y2 - y1 + 1) as f32;
        let f2 = (z2 - z1 + 1) as f32;
        let f3 = x1 as f32 + f / 2.0;
        let f4 = z1 as f32 + f2 / 2.0;
        for i in y1..=y2 {
            let f5 = (i - y1) as f32 / f1;
            for j in x1..=x2 {
                let f6 = (j as f32 - f3) / (f * 0.5);
                for k in z1..=z2 {
                    let f7 = (k as f32 - f4) / (f2 * 0.5);
                    if exclude_air && self.get_block(world, writable, j, i, k) == 0 {
                        continue;
                    }
                    let f8 = f6 * f6 + f5 * f5 + f7 * f7;
                    if f8 <= 1.05 {
                        self.place_block(world, writable, state, j, i, k);
                    }
                }
            }
        }
    }

    /// `StructurePiece.fillColumnDown` (remplit vers le bas tant que
    /// remplaçable : air/fluides/glow lichen/seagrass).
    pub fn fill_column_down(
        &self,
        world: &mut dyn StructureWorld,
        writable: &BoundingBox,
        state: u16,
        lx: i32,
        ly: i32,
        lz: i32,
    ) {
        let (mut x, mut y, mut z) = self.world_pos(lx, ly, lz);
        if !writable.is_inside(x, y, z) {
            return;
        }
        while y > world.min_y() + 1 {
            let current = world.get_state(x, y, z);
            if !is_replaceable_by_structures(current) {
                break;
            }
            world.set_state(x, y, z, state);
            y -= 1;
        }
        let _ = &mut x;
        let _ = &mut z;
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Sérialisation NBT Java des pièces
// ─────────────────────────────────────────────────────────────────────────────

/// `Direction.get2DDataValue()` : `SOUTH = 0`, `WEST = 1`, `NORTH = 2`,
/// `EAST = 3`, `-1` pour une pièce sans orientation (verticale ou absente).
///
/// C'est la valeur écrite dans le champ `O` de `StructurePiece.createTag`.
pub fn java_orientation_index(orientation: Option<Dir>) -> i32 {
    match orientation {
        Some(Dir::South) => 0,
        Some(Dir::West) => 1,
        Some(Dir::North) => 2,
        Some(Dir::East) => 3,
        // `Direction.get2DDataValue()` vaut -1 pour UP/DOWN ; `None` est le
        // cas `orientation == null` de `StructurePiece`.
        Some(Dir::Up) | Some(Dir::Down) | None => -1,
    }
}

/// Champs communs de `StructurePiece.createTag` (1.20.1) :
/// `id`, `BB` (`IntArray` de 6), `O` (orientation 2D), `GD` (profondeur).
pub fn java_piece_base_nbt(id: &str, base: &PieceBase) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;
    let bb = base.bounding_box;
    Tag::Compound(vec![
        ("id".to_string(), Tag::String(id.to_string())),
        (
            "BB".to_string(),
            Tag::IntArray(vec![
                bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z,
            ]),
        ),
        (
            "O".to_string(),
            Tag::Int(java_orientation_index(base.orientation)),
        ),
        ("GD".to_string(), Tag::Int(base.gen_depth)),
    ])
}

/// Compound d'une pièce : champs de base puis champs spécifiques au type
/// (`addAdditionalSaveData`, ajoutés dans le même ordre que Vanilla).
pub fn java_piece_nbt(
    id: &str,
    base: &PieceBase,
    fields: impl IntoIterator<Item = (&'static str, mc_anvil::nbt::Tag)>,
) -> mc_anvil::nbt::Tag {
    use mc_anvil::nbt::Tag;
    let mut tag = java_piece_base_nbt(id, base);
    if let Tag::Compound(entries) = &mut tag {
        for (key, value) in fields {
            entries.push((key.to_string(), value));
        }
    }
    tag
}

/// Petit helper pour les booléens NBT (`CompoundTag.putBoolean` → `Byte`).
pub fn nbt_bool(value: bool) -> mc_anvil::nbt::Tag {
    mc_anvil::nbt::Tag::Byte(i8::from(value))
}

/// `StructurePiece.isReplaceableByStructures`.
pub fn is_replaceable_by_structures(state: u16) -> bool {
    let block = block_of_state(state);
    if crate::world::block::is_air_state(state) {
        return true;
    }
    let name = crate::minecraft_data::block_name(block);
    if crate::world::gen::blocks::is_fluid_block(block) {
        return true;
    }
    matches!(name, "glow_lichen" | "seagrass" | "tall_seagrass")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_OAK_LOG, BLOCK_OAK_STAIRS};

    fn data() {
        assert!(crate::minecraft_data::init());
    }

    #[test]
    fn rotation_and_mirror_positions_match_java() {
        // Pivot (3, 0, 5) (igloo) : transform d'un coin.
        let p = (0, 0, 0);
        assert_eq!(transform_pos(p, Mirror::None, Rotation::None, (3, 0, 5)), p);
        // CLOCKWISE_90 : (pivot.x + pivot.z - k, y, pivot.z - pivot.x + i).
        assert_eq!(
            transform_pos(p, Mirror::None, Rotation::Clockwise90, (3, 0, 5)),
            (8, 0, 2)
        );
        // COUNTERCLOCKWISE_90 : (pivot.x - pivot.z + k, y, pivot.x + pivot.z - i).
        assert_eq!(
            transform_pos(p, Mirror::None, Rotation::CounterClockwise90, (3, 0, 5)),
            (-2, 0, 8)
        );
        // CLOCKWISE_180 : (2*pivot.x - i, y, 2*pivot.z - k).
        assert_eq!(
            transform_pos((1, 2, 4), Mirror::None, Rotation::Clockwise180, (3, 0, 5)),
            (5, 2, 6)
        );
        // Mirror LEFT_RIGHT (z → -z) sans rotation.
        assert_eq!(
            transform_pos((1, 2, 4), Mirror::LeftRight, Rotation::None, (0, 0, 0)),
            (1, 2, -4)
        );
        // Mirror FRONT_BACK (x → -x).
        assert_eq!(
            transform_pos((1, 2, 4), Mirror::FrontBack, Rotation::None, (0, 0, 0)),
            (-1, 2, 4)
        );
    }

    #[test]
    fn state_rotation_facing_and_axis() {
        data();
        use crate::world::block::property;
        // Escalier facing=north → facing=east en CLOCKWISE_90.
        let stairs = crate::world::block::default_state(BLOCK_OAK_STAIRS);
        let rotated = rotate_state(stairs, Rotation::Clockwise90);
        assert_eq!(property(rotated, "facing"), Some("east"));
        // Mirror LEFT_RIGHT : north → south.
        let mirrored = mirror_state(stairs, Mirror::LeftRight);
        assert_eq!(property(mirrored, "facing"), Some("south"));
        // Bûche axis=x → axis=z en CLOCKWISE_90 (et inverse en 180°? non : x/z échangés).
        let log_x = state_with(BLOCK_OAK_LOG, &[("axis", "x")]).unwrap();
        let log_rot = rotate_state(log_x, Rotation::Clockwise90);
        assert_eq!(property(log_rot, "axis"), Some("z"));
        let log_180 = rotate_state(log_x, Rotation::Clockwise180);
        assert_eq!(property(log_180, "axis"), Some("x"));
        // `rotation` (16 valeurs) : 0 → 4 en CLOCKWISE_90.
        let sign = crate::minecraft_data::id_by_name("oak_sign").expect("oak_sign");
        let s = state_with(sign, &[("rotation", "0")]).unwrap();
        assert_eq!(
            property(rotate_state(s, Rotation::Clockwise90), "rotation"),
            Some("4")
        );
        assert_eq!(
            property(mirror_state(s, Mirror::LeftRight), "rotation"),
            Some("8")
        );
    }

    #[test]
    fn piece_world_pos_follows_orientation() {
        use Dir::*;
        // Pièce 5×5×5 en (10, 60, 20) orientée SOUTH : local (x, z) → (minX+x, minZ+z).
        let mut base = PieceBase::new(0, PieceBase::make_bounding_box(10, 60, 20, South, 5, 5, 5));
        base.set_orientation(Some(South));
        assert_eq!(base.world_pos(1, 2, 3), (11, 62, 23));
        // WEST : x = maxX - lz, z = minZ + lx ; la boîte orientée est
        // (6..10, 60..64, 20..24) → (10 - 3, 62, 20 + 1).
        let mut west = PieceBase::new(0, PieceBase::make_bounding_box(10, 60, 20, West, 5, 5, 5));
        west.set_orientation(Some(West));
        assert_eq!(west.bounding_box, BoundingBox::new(6, 60, 20, 10, 64, 24));
        assert_eq!(west.world_pos(1, 2, 3), (7, 62, 21));
        assert_eq!(west.mirror, Mirror::LeftRight);
        assert_eq!(west.rotation, Rotation::Clockwise90);
        // EAST : x = minX + lz, z = minZ + lx.
        let mut east = PieceBase::new(0, PieceBase::make_bounding_box(10, 60, 20, East, 5, 5, 5));
        east.set_orientation(Some(East));
        assert_eq!(east.world_pos(1, 2, 3), (13, 62, 21));
        assert_eq!(east.mirror, Mirror::None);
        assert_eq!(east.rotation, Rotation::Clockwise90);
    }
}
