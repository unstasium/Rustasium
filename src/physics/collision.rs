// physics/collision.rs - AABB, boîtes de collision des blocs et résolution de collisions
use super::{EPSILON, PLAYER_HEIGHT, PLAYER_WIDTH, STEP_HEIGHT};
use crate::world::chunk::{
    Face, BLOCK_AIR, BLOCK_DANDELION, BLOCK_GRASS_PLANT, BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS,
    BLOCK_POPPY, BLOCK_SNOW, BLOCK_WATER,
};
use crate::world::block::block_of_state;
use crate::world::gen::blocks::BLOCK_POWDER_SNOW;
use crate::world::world::World;
use cgmath::{Point3, Vector3};

/// AABB (Axis-Aligned Bounding Box) pour collision
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Point3<f32>,
    pub max: Point3<f32>,
}

impl Aabb {
    pub fn new(feet_pos: Point3<f32>, width: f32, height: f32) -> Self {
        let half = width / 2.0;
        Self {
            min: Point3::new(feet_pos.x - half, feet_pos.y, feet_pos.z - half),
            max: Point3::new(feet_pos.x + half, feet_pos.y + height, feet_pos.z + half),
        }
    }

    /// Vérifie intersection avec un autre AABB
    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
            && self.min.z < other.max.z
            && self.max.z > other.min.z
    }

    /// Décale l'AABB
    pub fn offset(&self, offset: Vector3<f32>) -> Self {
        Self {
            min: self.min + offset,
            max: self.max + offset,
        }
    }

    /// Élargit l'AABB vers un déplacement (Vanilla `AABB.expandTowards`) :
    /// les composantes positives étendent `max`, les négatives étendent `min`.
    pub fn expand_towards(&self, dx: f32, dy: f32, dz: f32) -> Self {
        Self {
            min: Point3::new(
                self.min.x + dx.min(0.0),
                self.min.y + dy.min(0.0),
                self.min.z + dz.min(0.0),
            ),
            max: Point3::new(
                self.max.x + dx.max(0.0),
                self.max.y + dy.max(0.0),
                self.max.z + dz.max(0.0),
            ),
        }
    }
}

/// Blocs traversables (aucune collision) : air, eau, végétation.
#[inline]
pub fn is_passable(block_id: u16) -> bool {
    matches!(
        block_id,
        BLOCK_AIR | BLOCK_WATER | BLOCK_GRASS_PLANT | BLOCK_POPPY | BLOCK_DANDELION
    )
}

// ── Boîtes de collision locales (0..1) : [min_x,min_y,min_z, max_x,max_y,max_z] ──
const BOX_FULL: [[f32; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
const BOX_SLAB: [[f32; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]];
const BOX_STAIRS: [[f32; 6]; 2] = [
    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0], // base
    [0.5, 0.5, 0.0, 1.0, 1.0, 1.0], // marche (notre modèle d'escalier)
];
const BOX_NONE: [[f32; 6]; 0] = [];
/// Couche de neige `layers=1` (2/16) : forme représentative au niveau bloc.
const BOX_SNOW_LAYER: [[f32; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]];
/// `PowderSnowBlock.FALLING_COLLISION_SHAPE` : boîte 0..0,9 en Y, renvoyée
/// quand l'entité a chuté de plus de 2,5 blocs (`fallDistance > 2.5F`).
const POWDER_SNOW_FALLING_BOX: [[f32; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 0.9, 1.0]];

/// Contexte d'entité pour les formes de collision dépendantes de l'entité
/// (`EntityCollisionContext`, Minecraft 1.20.1). Seul `PowderSnowBlock` en
/// dépend aujourd'hui : `getCollisionShape` renvoie
///   · boîte 0..0,9 si `fallDistance > 2.5` ;
///   · forme pleine du bloc si l'entité peut marcher sur la poudreuse
///     (`#powder_snow_walkable_mobs` ou bottes en cuir), qu'elle est au-dessus
///     du bloc (`entityBottom > y + 1 − 1e-5`) et ne descend pas (accroupie) ;
///   · forme vide sinon.
/// Sans contexte (`None`), la forme stockée (vide) est conservée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityCollisionContext {
    /// `Entity.fallDistance`.
    pub fall_distance: f32,
    /// `PowderSnowBlock.canEntityWalkOnPowderSnow(entity)`.
    pub walk_on_powder_snow: bool,
    /// `Entity.isDescending()` (accroupi / `isShiftKeyDown`).
    pub descending: bool,
    /// `Entity.getY()` (bas de l'AABB) capturé pour le balayage.
    pub entity_bottom: f32,
}

/// Les 8 formes de `snow` (`layers` 1..8, Vanilla `SnowLayerBlock` : hauteur
/// `2·layers/16`, cube plein à 8).
///
/// Correction **documentée** d'une donnée Prismarine : la liste de
/// `blockCollisionShapes.json` est décalée d'un cran (index 0 = « layers=0 »
/// inexistant → vide, `layers=8` absent) — la forme se déduit donc de `layers`.
static SNOW_LAYER_BOXES: [[[f32; 6]; 1]; 8] = [
    [[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 0.25, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 0.375, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 0.625, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 0.75, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 0.875, 1.0]],
    [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
];

/// Forme de collision d'une couche de neige (`layers` 1..8, borné).
fn snow_layer_boxes(state: u16) -> &'static [[f32; 6]] {
    let layers = crate::world::block::property(state, "layers")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 8);
    &SNOW_LAYER_BOXES[layers - 1]
}

// ── Contours d'interaction (Vanilla `BlockBehaviour.getShape`) ──────────────
//
// Les données Prismarine ne fournissent que les formes de **collision**. Les
// blocs à collision vide (torches, plaques, boutons, levier, plantes, cultures,
// échelles, lianes…) ont ici leur contour `VoxelShape` **exact** du jeu
// (constantes `Block.box(...)` des classes Java 1.20.1), utilisés par le
// raycast (`world::raycast`) et le minage pour rendre ces blocs ciblables,
// comme `ClipContext.Block.OUTLINE`.
const P: f32 = 1.0 / 16.0;
const fn b(x0: f32, y0: f32, z0: f32, x1: f32, y1: f32, z1: f32) -> [f32; 6] {
    [x0 * P, y0 * P, z0 * P, x1 * P, y1 * P, z1 * P]
}

// Torches (`TorchBlock.AABB`, `WallTorchBlock.AABBS`).
const OUTLINE_TORCH: [[f32; 6]; 1] = [b(6.0, 0.0, 6.0, 10.0, 10.0, 10.0)];
const OUTLINE_WALL_TORCH_NORTH: [[f32; 6]; 1] = [b(5.5, 3.0, 11.0, 10.5, 13.0, 16.0)];
const OUTLINE_WALL_TORCH_SOUTH: [[f32; 6]; 1] = [b(5.5, 3.0, 0.0, 10.5, 13.0, 5.0)];
const OUTLINE_WALL_TORCH_WEST: [[f32; 6]; 1] = [b(11.0, 3.0, 5.5, 16.0, 13.0, 10.5)];
const OUTLINE_WALL_TORCH_EAST: [[f32; 6]; 1] = [b(0.0, 3.0, 5.5, 5.0, 13.0, 10.5)];

// Plaques de pression (`BasePressurePlateBlock.AABB` / `PRESSED_AABB`).
const OUTLINE_PRESSURE_PLATE: [[f32; 6]; 1] = [b(1.0, 0.0, 1.0, 15.0, 1.0, 15.0)];
const OUTLINE_PRESSURE_PLATE_PRESSED: [[f32; 6]; 1] = [b(1.0, 0.0, 1.0, 15.0, 0.5, 15.0)];

// Boutons (`ButtonBlock` : sol/plafond selon l'axe du `facing`, mural, pressé
// ou non ; 10/16 de large, 2/16 d'épaisseur, 1/16 pressé).
const BUTTON_FLOOR_X: [[f32; 6]; 1] = [b(6.0, 0.0, 5.0, 10.0, 2.0, 11.0)];
const BUTTON_FLOOR_Z: [[f32; 6]; 1] = [b(5.0, 0.0, 6.0, 11.0, 2.0, 10.0)];
const BUTTON_FLOOR_X_PRESSED: [[f32; 6]; 1] = [b(6.0, 0.0, 5.0, 10.0, 1.0, 11.0)];
const BUTTON_FLOOR_Z_PRESSED: [[f32; 6]; 1] = [b(5.0, 0.0, 6.0, 11.0, 1.0, 10.0)];
const BUTTON_CEILING_X: [[f32; 6]; 1] = [b(6.0, 14.0, 5.0, 10.0, 16.0, 11.0)];
const BUTTON_CEILING_Z: [[f32; 6]; 1] = [b(5.0, 14.0, 6.0, 11.0, 16.0, 10.0)];
const BUTTON_CEILING_X_PRESSED: [[f32; 6]; 1] = [b(6.0, 15.0, 5.0, 10.0, 16.0, 11.0)];
const BUTTON_CEILING_Z_PRESSED: [[f32; 6]; 1] = [b(5.0, 15.0, 6.0, 11.0, 16.0, 10.0)];
const BUTTON_WALL_NORTH: [[f32; 6]; 1] = [b(5.0, 6.0, 14.0, 11.0, 10.0, 16.0)];
const BUTTON_WALL_SOUTH: [[f32; 6]; 1] = [b(5.0, 6.0, 0.0, 11.0, 10.0, 2.0)];
const BUTTON_WALL_WEST: [[f32; 6]; 1] = [b(14.0, 6.0, 5.0, 16.0, 10.0, 11.0)];
const BUTTON_WALL_EAST: [[f32; 6]; 1] = [b(0.0, 6.0, 5.0, 2.0, 10.0, 11.0)];
const BUTTON_WALL_NORTH_PRESSED: [[f32; 6]; 1] = [b(5.0, 6.0, 15.0, 11.0, 10.0, 16.0)];
const BUTTON_WALL_SOUTH_PRESSED: [[f32; 6]; 1] = [b(5.0, 6.0, 0.0, 11.0, 10.0, 1.0)];
const BUTTON_WALL_WEST_PRESSED: [[f32; 6]; 1] = [b(15.0, 6.0, 5.0, 16.0, 10.0, 11.0)];
const BUTTON_WALL_EAST_PRESSED: [[f32; 6]; 1] = [b(0.0, 6.0, 5.0, 1.0, 10.0, 11.0)];

// Levier (`LeverBlock` : AABB mural par `facing`, au sol/plafond par axe).
const LEVER_NORTH: [[f32; 6]; 1] = [b(5.0, 4.0, 10.0, 11.0, 12.0, 16.0)];
const LEVER_SOUTH: [[f32; 6]; 1] = [b(5.0, 4.0, 0.0, 11.0, 12.0, 6.0)];
const LEVER_WEST: [[f32; 6]; 1] = [b(10.0, 4.0, 5.0, 16.0, 12.0, 11.0)];
const LEVER_EAST: [[f32; 6]; 1] = [b(0.0, 4.0, 5.0, 6.0, 12.0, 11.0)];
const LEVER_UP_X: [[f32; 6]; 1] = [b(4.0, 0.0, 5.0, 12.0, 6.0, 11.0)];
const LEVER_UP_Z: [[f32; 6]; 1] = [b(5.0, 0.0, 4.0, 11.0, 6.0, 12.0)];
const LEVER_DOWN_X: [[f32; 6]; 1] = [b(4.0, 10.0, 5.0, 12.0, 16.0, 11.0)];
const LEVER_DOWN_Z: [[f32; 6]; 1] = [b(5.0, 10.0, 4.0, 11.0, 16.0, 12.0)];

// Échelle (`LadderBlock` : 3/16 contre la face `facing`).
const LADDER_EAST: [[f32; 6]; 1] = [b(0.0, 0.0, 0.0, 3.0, 16.0, 16.0)];
const LADDER_WEST: [[f32; 6]; 1] = [b(13.0, 0.0, 0.0, 16.0, 16.0, 16.0)];
const LADDER_SOUTH: [[f32; 6]; 1] = [b(0.0, 0.0, 0.0, 16.0, 16.0, 3.0)];
const LADDER_NORTH: [[f32; 6]; 1] = [b(0.0, 0.0, 13.0, 16.0, 16.0, 16.0)];

// Plantes et petits blocs (formes `getShape` des classes Java).
const PLANT_TALL_GRASS: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 13.0, 14.0)];
const PLANT_FLOWER: [[f32; 6]; 1] = [b(5.0, 0.0, 5.0, 11.0, 10.0, 11.0)];
const PLANT_SAPLING: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 12.0, 14.0)];
const PLANT_SUGAR_CANE: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 16.0, 14.0)];
const PLANT_SEAGRASS: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 12.0, 14.0)];
const PLANT_TALL_SEAGRASS: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 16.0, 14.0)];
const PLANT_CORAL: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 15.0, 14.0)];
const PLANT_CORAL_FAN: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 4.0, 14.0)];
const CORAL_WALL_FAN_NORTH: [[f32; 6]; 1] = [b(0.0, 4.0, 5.0, 16.0, 12.0, 16.0)];
const CORAL_WALL_FAN_SOUTH: [[f32; 6]; 1] = [b(0.0, 4.0, 0.0, 16.0, 12.0, 11.0)];
const CORAL_WALL_FAN_WEST: [[f32; 6]; 1] = [b(5.0, 4.0, 0.0, 16.0, 12.0, 16.0)];
const CORAL_WALL_FAN_EAST: [[f32; 6]; 1] = [b(0.0, 4.0, 0.0, 11.0, 12.0, 16.0)];
const PLANT_LILY_PAD: [[f32; 6]; 1] = [b(1.0, 0.0, 1.0, 15.0, 1.5, 15.0)];
const PLANT_SPORE_BLOSSOM: [[f32; 6]; 1] = [b(2.0, 13.0, 2.0, 14.0, 16.0, 14.0)];
const PLANT_HANGING_ROOTS: [[f32; 6]; 1] = [b(2.0, 10.0, 2.0, 14.0, 16.0, 14.0)];
const PLANT_SMALL_DRIPLEAF: [[f32; 6]; 1] = [b(2.0, 0.0, 2.0, 14.0, 13.0, 14.0)];
const PLANT_CAVE_VINES: [[f32; 6]; 1] = [b(1.0, 0.0, 1.0, 15.0, 16.0, 15.0)];
const PLANT_FLOWER_POT: [[f32; 6]; 1] = [b(5.0, 0.0, 5.0, 11.0, 6.0, 11.0)];
const PLANT_PINK_PETALS: [[f32; 6]; 1] = [b(0.0, 0.0, 0.0, 16.0, 3.0, 16.0)];
const PLANT_BAMBOO_SAPLING: [[f32; 6]; 1] = [b(4.0, 0.0, 4.0, 12.0, 12.0, 12.0)];
const PLANT_BERRY_LOW: [[f32; 6]; 1] = [b(3.0, 0.0, 3.0, 13.0, 8.0, 13.0)];
const PLANT_BERRY_MID: [[f32; 6]; 1] = [b(1.0, 0.0, 1.0, 15.0, 16.0, 15.0)];

// Cultures (`CropBlock.SHAPE_BY_AGE`, `StemBlock`, `NetherWartBlock`).
const CROP_SHAPES: [[[f32; 6]; 1]; 8] = [
    [b(0.0, 0.0, 0.0, 16.0, 2.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 4.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 6.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 8.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 10.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 12.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 14.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 16.0, 16.0)],
];
const STEM_SHAPES: [[[f32; 6]; 1]; 8] = [
    [b(7.0, 0.0, 7.0, 9.0, 2.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 4.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 6.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 8.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 10.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 12.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 14.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 16.0, 9.0)],
];
const ATTACHED_STEM_NORTH: [[f32; 6]; 1] = [b(6.0, 0.0, 0.0, 10.0, 10.0, 10.0)];
const ATTACHED_STEM_SOUTH: [[f32; 6]; 1] = [b(6.0, 0.0, 6.0, 10.0, 10.0, 16.0)];
const ATTACHED_STEM_WEST: [[f32; 6]; 1] = [b(0.0, 0.0, 6.0, 10.0, 10.0, 10.0)];
const ATTACHED_STEM_EAST: [[f32; 6]; 1] = [b(6.0, 0.0, 6.0, 16.0, 10.0, 10.0)];
const NETHER_WART_SHAPES: [[[f32; 6]; 1]; 4] = [
    [b(0.0, 0.0, 0.0, 16.0, 5.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 8.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 11.0, 16.0)],
    [b(0.0, 0.0, 0.0, 16.0, 14.0, 16.0)],
];
const TORCHFLOWER_CROP_SHAPES: [[[f32; 6]; 1]; 2] = [
    [b(5.0, 0.0, 5.0, 11.0, 6.0, 11.0)],
    [b(5.0, 0.0, 5.0, 11.0, 10.0, 11.0)],
];
const PITCHER_LOWER_SHAPES: [[[f32; 6]; 1]; 5] = [
    [b(5.0, -1.0, 5.0, 11.0, 3.0, 11.0)],
    [b(3.0, -1.0, 3.0, 13.0, 14.0, 13.0)],
    [b(3.0, -1.0, 3.0, 13.0, 16.0, 13.0)],
    [b(3.0, -1.0, 3.0, 13.0, 16.0, 13.0)],
    [b(3.0, -1.0, 3.0, 13.0, 16.0, 13.0)],
];
const PITCHER_UPPER_SHAPES: [[[f32; 6]; 1]; 2] = [
    [b(3.0, 0.0, 3.0, 13.0, 11.0, 13.0)],
    [b(3.0, 0.0, 3.0, 13.0, 15.0, 13.0)],
];
const MANGROVE_PROPAGULE_SHAPES: [[[f32; 6]; 1]; 5] = [
    [b(7.0, 13.0, 7.0, 9.0, 16.0, 9.0)],
    [b(7.0, 10.0, 7.0, 9.0, 16.0, 9.0)],
    [b(7.0, 7.0, 7.0, 9.0, 16.0, 9.0)],
    [b(7.0, 3.0, 7.0, 9.0, 16.0, 9.0)],
    [b(7.0, 0.0, 7.0, 9.0, 16.0, 9.0)],
];
const BIG_DRIPLEAF_STEM_NORTH: [[f32; 6]; 1] = [b(5.0, 0.0, 9.0, 11.0, 16.0, 15.0)];
const BIG_DRIPLEAF_STEM_SOUTH: [[f32; 6]; 1] = [b(5.0, 0.0, 1.0, 11.0, 16.0, 7.0)];
const BIG_DRIPLEAF_STEM_EAST: [[f32; 6]; 1] = [b(1.0, 0.0, 5.0, 7.0, 16.0, 11.0)];
const BIG_DRIPLEAF_STEM_WEST: [[f32; 6]; 1] = [b(9.0, 0.0, 5.0, 15.0, 16.0, 11.0)];

/// Noms des `FlowerBlock` 1.20.1 (forme `5..11 × 0..10 × 5..11`).
const SINGLE_FLOWERS: &[&str] = &[
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "wither_rose",
    "torchflower",
];

fn facing_shape(
    state: u16,
    north: &'static [[f32; 6]],
    south: &'static [[f32; 6]],
    west: &'static [[f32; 6]],
    east: &'static [[f32; 6]],
) -> &'static [[f32; 6]] {
    match crate::world::block::property(state, "facing").unwrap_or("north") {
        "south" => south,
        "west" => west,
        "east" => east,
        _ => north,
    }
}

/// `ButtonBlock.getShape` exact (face, facing, `powered`).
fn button_outline(state: u16) -> &'static [[f32; 6]] {
    let face = crate::world::block::property(state, "face").unwrap_or("floor");
    let facing = crate::world::block::property(state, "facing").unwrap_or("north");
    let axis_x = matches!(facing, "east" | "west");
    let pressed = crate::world::block::property(state, "powered") == Some("true");
    match face {
        "ceiling" => match (axis_x, pressed) {
            (true, true) => &BUTTON_CEILING_X_PRESSED,
            (true, false) => &BUTTON_CEILING_X,
            (false, true) => &BUTTON_CEILING_Z_PRESSED,
            (false, false) => &BUTTON_CEILING_Z,
        },
        "wall" => match (facing, pressed) {
            ("east", true) => &BUTTON_WALL_EAST_PRESSED,
            ("east", false) => &BUTTON_WALL_EAST,
            ("west", true) => &BUTTON_WALL_WEST_PRESSED,
            ("west", false) => &BUTTON_WALL_WEST,
            ("south", true) => &BUTTON_WALL_SOUTH_PRESSED,
            ("south", false) => &BUTTON_WALL_SOUTH,
            (_, true) => &BUTTON_WALL_NORTH_PRESSED,
            (_, false) => &BUTTON_WALL_NORTH,
        },
        _ => match (axis_x, pressed) {
            (true, true) => &BUTTON_FLOOR_X_PRESSED,
            (true, false) => &BUTTON_FLOOR_X,
            (false, true) => &BUTTON_FLOOR_Z_PRESSED,
            (false, false) => &BUTTON_FLOOR_Z,
        },
    }
}

/// `LeverBlock.getShape` exact (face, facing axis).
fn lever_outline(state: u16) -> &'static [[f32; 6]] {
    let face = crate::world::block::property(state, "face").unwrap_or("wall");
    let facing = crate::world::block::property(state, "facing").unwrap_or("north");
    let axis_x = matches!(facing, "east" | "west");
    match face {
        "floor" => {
            if axis_x {
                &LEVER_UP_X
            } else {
                &LEVER_UP_Z
            }
        }
        "ceiling" => {
            if axis_x {
                &LEVER_DOWN_X
            } else {
                &LEVER_DOWN_Z
            }
        }
        _ => facing_shape(
            state,
            &LEVER_NORTH,
            &LEVER_SOUTH,
            &LEVER_WEST,
            &LEVER_EAST,
        ),
    }
}

fn mask_shape(
    cache: &'static std::sync::OnceLock<Vec<&'static [[f32; 6]]>>,
    mask: usize,
    faces: &[([f32; 6], u8)],
    face_count: usize,
    fallback_full: bool,
) -> &'static [[f32; 6]] {
    let table = cache.get_or_init(|| {
        (0..(1usize << face_count))
            .map(|m| {
                let mut boxes = Vec::new();
                for &(shape, bit) in faces {
                    if m & (1 << bit) != 0 {
                        boxes.push(shape);
                    }
                }
                if boxes.is_empty() && fallback_full {
                    boxes.push(b(0.0, 0.0, 0.0, 16.0, 16.0, 16.0));
                }
                &*Box::leak(boxes.into_boxed_slice())
            })
            .collect::<Vec<&'static [[f32; 6]]>>()
    });
    table[mask.min(table.len() - 1)]
}

/// `VineBlock.calculateShape` / `MultifaceBlock.calculateMultifaceShape` :
/// union des faces attachées (`up/north/south/east/west`, `down` en plus pour
/// le lichen lumineux), cube plein si aucune face (liane).
fn multiface_outline(state: u16, with_down: bool) -> &'static [[f32; 6]] {
    static VINE_CACHE: std::sync::OnceLock<Vec<&'static [[f32; 6]]>> = std::sync::OnceLock::new();
    static LICHEN_CACHE: std::sync::OnceLock<Vec<&'static [[f32; 6]]>> = std::sync::OnceLock::new();
    let prop = |name: &str| crate::world::block::property(state, name) == Some("true");
    let faces = [
        (b(0.0, 15.0, 0.0, 16.0, 16.0, 16.0), 0u8), // up
        (b(0.0, 0.0, 0.0, 1.0, 16.0, 16.0), 1u8),   // west
        (b(15.0, 0.0, 0.0, 16.0, 16.0, 16.0), 2u8), // east
        (b(0.0, 0.0, 0.0, 16.0, 16.0, 1.0), 3u8),   // north
        (b(0.0, 0.0, 15.0, 16.0, 16.0, 16.0), 4u8), // south
        (b(0.0, 0.0, 0.0, 16.0, 1.0, 16.0), 5u8),   // down
    ];
    let mut mask = 0usize;
    if prop("up") {
        mask |= 1;
    }
    if prop("west") {
        mask |= 1 << 1;
    }
    if prop("east") {
        mask |= 1 << 2;
    }
    if prop("north") {
        mask |= 1 << 3;
    }
    if prop("south") {
        mask |= 1 << 4;
    }
    if with_down && prop("down") {
        mask |= 1 << 5;
    }
    if with_down {
        mask_shape(&LICHEN_CACHE, mask, &faces, 6, false)
    } else {
        mask_shape(&VINE_CACHE, mask, &faces[..5], 5, true)
    }
}

/// `FireBlock.calculateShape` : une plaque de 1 px sur chaque face marquée
/// `up/north/south/east/west` (propriétés directionnelles de l'état, âge
/// ignoré comme `shapesCache`), `DOWN_AABB` (plaque au sol) si aucune face.
/// `SoulFireBlock.getShape` est toujours `DOWN_AABB`.
fn fire_outline(state: u16, soul: bool) -> &'static [[f32; 6]] {
    static FIRE_DOWN: [[f32; 6]; 1] = [b(0.0, 0.0, 0.0, 16.0, 1.0, 16.0)];
    if soul {
        return &FIRE_DOWN;
    }
    static FIRE_CACHE: std::sync::OnceLock<Vec<&'static [[f32; 6]]>> =
        std::sync::OnceLock::new();
    const FACES: [([f32; 6], u8); 5] = [
        (b(0.0, 15.0, 0.0, 16.0, 16.0, 16.0), 0), // up
        (b(0.0, 0.0, 0.0, 16.0, 16.0, 1.0), 1),   // north
        (b(0.0, 0.0, 15.0, 16.0, 16.0, 16.0), 2), // south
        (b(15.0, 0.0, 0.0, 16.0, 16.0, 16.0), 3), // east
        (b(0.0, 0.0, 0.0, 1.0, 16.0, 16.0), 4),   // west
    ];
    let table = FIRE_CACHE.get_or_init(|| {
        (0..32usize)
            .map(|mask| {
                let mut boxes = Vec::new();
                for &(shape, bit) in &FACES {
                    if mask & (1 << bit) != 0 {
                        boxes.push(shape);
                    }
                }
                if boxes.is_empty() {
                    boxes.push(b(0.0, 0.0, 0.0, 16.0, 1.0, 16.0));
                }
                &*Box::leak(boxes.into_boxed_slice())
            })
            .collect::<Vec<&'static [[f32; 6]]>>()
    });
    let prop = |name: &str| crate::world::block::property(state, name) == Some("true");
    let mut mask = 0usize;
    if prop("up") {
        mask |= 1;
    }
    if prop("north") {
        mask |= 1 << 1;
    }
    if prop("south") {
        mask |= 1 << 2;
    }
    if prop("east") {
        mask |= 1 << 3;
    }
    if prop("west") {
        mask |= 1 << 4;
    }
    table[mask]
}

/// Calcul direct du contour d'interaction d'un état (sans la table dense).
fn interaction_outline_for_state_raw(state: u16) -> Option<&'static [[f32; 6]]> {
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    if name == "fire" {
        return Some(fire_outline(state, false));
    }
    if name == "soul_fire" {
        return Some(fire_outline(state, true));
    }
    // Torches murales d'abord (leur nom se termine aussi par `torch`).
    if name.ends_with("wall_torch") {
        return Some(facing_shape(
            state,
            &OUTLINE_WALL_TORCH_NORTH,
            &OUTLINE_WALL_TORCH_SOUTH,
            &OUTLINE_WALL_TORCH_WEST,
            &OUTLINE_WALL_TORCH_EAST,
        ));
    }
    if name.ends_with("torch") {
        return Some(&OUTLINE_TORCH);
    }
    if name.ends_with("_pressure_plate") {
        return Some(
            if crate::world::block::property(state, "powered") == Some("true") {
                &OUTLINE_PRESSURE_PLATE_PRESSED
            } else {
                &OUTLINE_PRESSURE_PLATE
            },
        );
    }
    if name.ends_with("_button") {
        return Some(button_outline(state));
    }
    if name == "lever" {
        return Some(lever_outline(state));
    }
    if name == "ladder" {
        return Some(facing_shape(
            state,
            &LADDER_NORTH,
            &LADDER_SOUTH,
            &LADDER_WEST,
            &LADDER_EAST,
        ));
    }
    if name == "vine" {
        return Some(multiface_outline(state, false));
    }
    if name == "glow_lichen" {
        return Some(multiface_outline(state, true));
    }
    if name == "sugar_cane" {
        return Some(&PLANT_SUGAR_CANE);
    }
    if name == "grass" || name == "fern" || name == "dead_bush" {
        return Some(&PLANT_TALL_GRASS);
    }
    if SINGLE_FLOWERS.contains(&name) {
        return Some(&PLANT_FLOWER);
    }
    if name.ends_with("_sapling") {
        return Some(&PLANT_SAPLING);
    }
    if name == "bamboo_sapling" {
        return Some(&PLANT_BAMBOO_SAPLING);
    }
    if name == "flower_pot" || name.starts_with("potted_") {
        return Some(&PLANT_FLOWER_POT);
    }
    if name == "seagrass" {
        return Some(&PLANT_SEAGRASS);
    }
    if name == "tall_seagrass" {
        return Some(&PLANT_TALL_SEAGRASS);
    }
    if name == "lily_pad" {
        return Some(&PLANT_LILY_PAD);
    }
    if name == "spore_blossom" {
        return Some(&PLANT_SPORE_BLOSSOM);
    }
    if name == "hanging_roots" {
        return Some(&PLANT_HANGING_ROOTS);
    }
    if name == "small_dripleaf" {
        return Some(&PLANT_SMALL_DRIPLEAF);
    }
    if name == "cave_vines" || name == "cave_vines_plant" {
        return Some(&PLANT_CAVE_VINES);
    }
    if name == "pink_petals" {
        return Some(&PLANT_PINK_PETALS);
    }
    if name == "big_dripleaf_stem" {
        return Some(facing_shape(
            state,
            &BIG_DRIPLEAF_STEM_NORTH,
            &BIG_DRIPLEAF_STEM_SOUTH,
            &BIG_DRIPLEAF_STEM_WEST,
            &BIG_DRIPLEAF_STEM_EAST,
        ));
    }
    if name == "sweet_berry_bush" {
        let age = crate::world::block::property(state, "age")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        return match age {
            0 => Some(&PLANT_BERRY_LOW),
            1 | 2 => Some(&PLANT_BERRY_MID),
            _ => None,
        };
    }
    if name == "wheat" || name == "carrots" || name == "potatoes" || name == "beetroots" {
        let age = crate::world::block::property(state, "age")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(7);
        return Some(&CROP_SHAPES[age]);
    }
    if name == "torchflower_crop" {
        let age = crate::world::block::property(state, "age")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(1);
        return Some(&TORCHFLOWER_CROP_SHAPES[age]);
    }
    if name == "pitcher_crop" {
        let age = crate::world::block::property(state, "age")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let upper = crate::world::block::property(state, "half") == Some("upper");
        if upper {
            let idx = (4usize.saturating_sub(age + 1)).min(1);
            return Some(&PITCHER_UPPER_SHAPES[idx]);
        }
        return Some(&PITCHER_LOWER_SHAPES[age.min(4)]);
    }
    if name == "pumpkin_stem" || name == "melon_stem" {
        let age = crate::world::block::property(state, "age")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(7);
        return Some(&STEM_SHAPES[age]);
    }
    if name == "attached_pumpkin_stem" || name == "attached_melon_stem" {
        return Some(facing_shape(
            state,
            &ATTACHED_STEM_NORTH,
            &ATTACHED_STEM_SOUTH,
            &ATTACHED_STEM_WEST,
            &ATTACHED_STEM_EAST,
        ));
    }
    if name == "nether_wart" {
        let age = crate::world::block::property(state, "age")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(3);
        return Some(&NETHER_WART_SHAPES[age]);
    }
    if name == "mangrove_propagule" {
        let hanging = crate::world::block::property(state, "hanging")
            .map(|v| v == "true")
            .unwrap_or(true);
        let age = if hanging {
            crate::world::block::property(state, "age")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(4)
        } else {
            4
        };
        return Some(&MANGROVE_PROPAGULE_SHAPES[age]);
    }
    if name.ends_with("_coral_wall_fan") {
        return Some(facing_shape(
            state,
            &CORAL_WALL_FAN_NORTH,
            &CORAL_WALL_FAN_SOUTH,
            &CORAL_WALL_FAN_WEST,
            &CORAL_WALL_FAN_EAST,
        ));
    }
    if name.ends_with("_coral_fan") {
        return Some(&PLANT_CORAL_FAN);
    }
    if name.ends_with("_coral") {
        return Some(&PLANT_CORAL);
    }
    None
}

/// Table dense `état → contour d'interaction` (pointeur `Option` précalculé),
/// construite une fois : le raycast (chaque frame) appelait
/// `block_name` + `ends_with` + `property` pour chaque état traversé.
static STATE_INTERACTION_OUTLINES: std::sync::OnceLock<Vec<Option<&'static [[f32; 6]]>>> =
    std::sync::OnceLock::new();

/// Contour d'interaction d'un **état** de bloc : `Some` pour les blocs
/// cliquables à collision vide (torche murale/sol, plaque de pression, bouton,
/// levier, feu/feu d'âme), `None` sinon (le rayon utilise alors la collision,
/// ou traverse).
#[inline]
pub fn interaction_outline_for_state(state: u16) -> Option<&'static [[f32; 6]]> {
    if let Some(table) = STATE_INTERACTION_OUTLINES.get() {
        if let Some(&outline) = table.get(state as usize) {
            return outline;
        }
    }
    let count = crate::world::block::state_count();
    if count > 0 && crate::world::block::is_installed() {
        let table = STATE_INTERACTION_OUTLINES.get_or_init(|| {
            (0..count)
                .map(|s| interaction_outline_for_state_raw(s as u16))
                .collect()
        });
        if let Some(&outline) = table.get(state as usize) {
            return outline;
        }
    }
    interaction_outline_for_state_raw(state)
}

/// Boîtes de collision locales d'un bloc (unités 0..1). Vide = traversable.
/// Priorité aux **données Minecraft** (Prismarine) ; sinon fallback interne.
pub fn block_collision_boxes(id: u16) -> &'static [[f32; 6]] {
    // Neige : forme représentative = couche la plus fine (la donnée Prismarine
    // est aberrante, cf. `SNOW_LAYER_BOXES`).
    if id == BLOCK_SNOW {
        return &BOX_SNOW_LAYER;
    }
    if let Some(boxes) = crate::minecraft_data::collision_boxes(id) {
        return boxes;
    }
    match id {
        BLOCK_AIR | BLOCK_WATER => &BOX_NONE,
        BLOCK_GRASS_PLANT | BLOCK_POPPY | BLOCK_DANDELION => &BOX_NONE,
        BLOCK_OAK_SLAB => &BOX_SLAB,
        BLOCK_OAK_STAIRS => &BOX_STAIRS,
        _ => &BOX_FULL,
    }
}

/// Boîtes de collision locales d'un **état** de bloc (unités 0..1), forme
/// exacte par état (`blockCollisionShapes.json`).
///
/// C'est la source de la physique (`sweep_movement`/`try_step_up`), du raycast
/// et du contour : escalier = 2 boîtes selon `facing`, dalle = 1 boîte
/// `0..0.5` (bottom) ou `0.5..1` (top), etc. Repli documenté : forme
/// représentative du bloc quand les données par état manquent (cf.
/// `minecraft_data::collision_boxes_for_state`), puis tables internes.
/// La neige est corrigée (`snow_layer_boxes`) : sa liste Prismarine est
/// décalée d'un cran.
/// Calcule les boîtes de collision d'un état sans passer par la table dense.
fn compute_collision_boxes_for_state(state: u16) -> &'static [[f32; 6]] {
    let block = crate::world::block::block_of_state(state);
    if block == BLOCK_SNOW {
        return snow_layer_boxes(state);
    }
    if let Some(info) = crate::minecraft_data::block_by_id(block) {
        if let Some(boxes) = info.state_boxes(state) {
            return boxes;
        }
    }
    block_collision_boxes(block)
}

/// Table dense `état → boîtes de collision` (tranches `'static` vers les
/// données Prismarine chargées), construite une fois pour tous les états.
/// La physique l'appelle à chaque voxel de chaque balayage : sans ce cache,
/// chaque appel refaisait `block_of_state`, `block_by_id`, `state_index` et le
/// cas spécial neige. Si le registre n'est pas installé (ou change de taille),
/// on retombe sur le calcul direct.
static STATE_COLLISION_BOXES: std::sync::OnceLock<Vec<&'static [[f32; 6]]>> =
    std::sync::OnceLock::new();

#[inline]
fn collision_boxes_table() -> Option<&'static [&'static [[f32; 6]]]> {
    let count = crate::world::block::state_count();
    if count == 0 {
        return None;
    }
    let table = STATE_COLLISION_BOXES.get_or_init(|| {
        (0..count)
            .map(|state| compute_collision_boxes_for_state(state as u16))
            .collect()
    });
    (table.len() == count).then_some(table.as_slice())
}

pub fn block_collision_boxes_for_state(state: u16) -> &'static [[f32; 6]] {
    if let Some(table) = collision_boxes_table() {
        if let Some(&boxes) = table.get(state as usize) {
            return boxes;
        }
    }
    compute_collision_boxes_for_state(state)
}

/// Boîtes de collision d'un bloc aux coordonnées **monde**, avec l'**état
/// virtuel connecté** des barrières/murets/vitres recalculé depuis le
/// voisinage (`world::block_model::connected_state`, mêmes règles
/// `updateShape` que le multipart maillé).
///
/// C'est la source des balayages de la physique (`sweep_axis`,
/// `check_aabb_collision`) : une barrière connectée bloque aussi ses bras, pas
/// seulement son poteau. Les autres blocs (et les positions hors du monde)
/// retombent sur [`block_collision_boxes_for_state`]. Les appelants sans accès
/// au monde (raycast, pose, pathfinding) gardent la forme de l'état stocké.
pub fn block_collision_boxes_for_state_at(
    world: &World,
    x: i32,
    y: i32,
    z: i32,
) -> &'static [[f32; 6]] {
    block_collision_boxes_for_state_at_ctx(world, x, y, z, None)
}

/// Variante contextuelle de [`block_collision_boxes_for_state_at`] : applique
/// la forme de poudreuse dépendante de l'entité (`PowderSnowBlock
/// .getCollisionShape`) avant la forme stockée du bloc.
pub fn block_collision_boxes_for_state_at_ctx(
    world: &World,
    x: i32,
    y: i32,
    z: i32,
    ctx: Option<&EntityCollisionContext>,
) -> &'static [[f32; 6]] {
    let state = world.get_state_world(x, y, z);
    boxes_for_state_ctx(state, y, ctx, |dx, dy, dz| {
        world.get_state_world(x + dx, y + dy, z + dz)
    })
}

/// Entrée dense d'un état pour le chemin chaud des collisions : boîtes
/// pré-résolues, famille de connexion (`barrière`/`muret`/`vitre`) et drapeau
/// poudreuse, sans quatre `OnceLock::get` + `state_count()` par cellule.
#[derive(Clone, Copy)]
struct FastStateCollision {
    boxes: &'static [[f32; 6]],
    connect: Option<crate::world::block_model::ConnectFamily>,
    powder_snow: bool,
    /// Échafaudage : `Some((distance != 0, bottom))` (forme contextuelle
    /// `ScaffoldingBlock.getCollisionShape`).
    scaffolding: Option<(bool, bool)>,
}

static FAST_STATE_COLLISION: std::sync::OnceLock<Vec<FastStateCollision>> =
    std::sync::OnceLock::new();

#[inline]
fn fast_state_collision(state: u16) -> Option<FastStateCollision> {
    if let Some(table) = FAST_STATE_COLLISION.get() {
        return table.get(state as usize).copied();
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        return None;
    }
    let table = FAST_STATE_COLLISION.get_or_init(|| {
        (0..count)
            .map(|s| {
                let state = s as u16;
                let block = block_of_state(state);
                let scaffolding = if crate::world::block::scaffolding::is_scaffolding(block) {
                    Some((
                        crate::world::block::scaffolding::distance_of(state) != 0,
                        crate::world::block::scaffolding::bottom_of(state),
                    ))
                } else {
                    None
                };
                FastStateCollision {
                    boxes: compute_collision_boxes_for_state(state),
                    connect: crate::world::block_model::connect_family(block),
                    powder_snow: block == BLOCK_POWDER_SNOW,
                    scaffolding,
                }
            })
            .collect()
    });
    table.get(state as usize).copied()
}

/// Boîtes de collision d'un état déjà lu, avec la forme contextuelle poudreuse
/// et les connexions virtuelles (barrières/murets/vitres) résolues par
/// `neighbor` (deltas relatifs à la cellule courante).
#[inline]
fn boxes_for_state_ctx<F>(
    state: u16,
    y: i32,
    ctx: Option<&EntityCollisionContext>,
    neighbor: F,
) -> &'static [[f32; 6]]
where
    F: Fn(i32, i32, i32) -> u16,
{
    if let Some(info) = fast_state_collision(state) {
        if let Some((distance_nonzero, bottom)) = info.scaffolding {
            if let Some(ctx) = ctx {
                return crate::world::block::scaffolding::collision_shape_for_context(
                    state,
                    y,
                    ctx.descending,
                    ctx.entity_bottom as f64,
                );
            }
            let _ = (distance_nonzero, bottom);
            return info.boxes;
        }
        if let Some(ctx) = ctx {
            if info.powder_snow {
                if ctx.fall_distance > 2.5 {
                    return &POWDER_SNOW_FALLING_BOX;
                }
                if ctx.walk_on_powder_snow
                    && (ctx.entity_bottom as f64) > y as f64 + 1.0 - 1.0e-5
                    && !ctx.descending
                {
                    return &BOX_FULL;
                }
                return &BOX_NONE;
            }
        }
        if let Some(family) = info.connect {
            let virtual_state = crate::world::block_model::connected_state_with_family(
                state, family, neighbor,
            );
            return fast_state_collision(virtual_state)
                .map(|v| v.boxes)
                .unwrap_or_else(|| block_collision_boxes_for_state(virtual_state));
        }
        return info.boxes;
    }
    if crate::world::block::scaffolding::is_scaffolding(block_of_state(state)) {
        if let Some(ctx) = ctx {
            return crate::world::block::scaffolding::collision_shape_for_context(
                state,
                y,
                ctx.descending,
                ctx.entity_bottom as f64,
            );
        }
        return block_collision_boxes_for_state(state);
    }
    if let Some(ctx) = ctx {
        if block_of_state(state) == BLOCK_POWDER_SNOW {
            if ctx.fall_distance > 2.5 {
                return &POWDER_SNOW_FALLING_BOX;
            }
            if ctx.walk_on_powder_snow
                && (ctx.entity_bottom as f64) > y as f64 + 1.0 - 1.0e-5
                && !ctx.descending
            {
                return &BOX_FULL;
            }
            return &BOX_NONE;
        }
    }
    if crate::world::block_model::state_connect_family(state).is_none() {
        return block_collision_boxes_for_state(state);
    }
    let virtual_state = crate::world::block_model::connected_state(state, neighbor);
    block_collision_boxes_for_state(virtual_state)
}

/// Nombre maximal de voxels lus dans le tampon de pile d'un balayage ; au-delà
/// (très grandes entités), le balayage retombe sur les lectures voxel par
/// voxel (`get_state_world`) sans changer le résultat.
const SWEEP_GRID_MAX_CELLS: usize = 1024;

/// Vanilla `Level.isUnobstructed` pour un **état** précis : vrai si aucune
/// boîte de collision du bloc posé (forme réelle de l'état) n'intersecte
/// l'AABB `player`.
///
/// Équivalent par état de `PlayerPhysics::can_place_block_with_id` (dans
/// `physics/player.rs`, hors périmètre d'écriture de cette étape) : appelé par
/// `app/gameplay.rs` après le calcul de l'état Vanilla à poser (escalier
/// orienté, dalle top/bottom, bûche axis…).
pub fn can_place_state(player: &Aabb, pos: (i32, i32, i32), face: Face, state: u16) -> bool {
    let (fx, fy, fz) = face.normal();
    let (px, py, pz) = (pos.0 + fx, pos.1 + fy, pos.2 + fz);
    can_place_state_at(player, (px, py, pz), state)
}

/// Variante `Level.isUnobstructed` pour une **cellule cible** déjà résolue
/// (Vanilla : la pose entre *dans* le bloc cliqué quand celui-ci est
/// remplaçable — neige, herbe haute —, sinon dans la cellule voisine).
///
/// Limitation documentée : sans `&World`, la forme testée est celle de l'état
/// fourni (une barrière posée y est « poteau seul » — les connexions sont
/// calculées au maillage et dans les balayages de la physique,
/// [`block_collision_boxes_for_state_at`]).
pub fn can_place_state_at(player: &Aabb, pos: (i32, i32, i32), state: u16) -> bool {
    let (px, py, pz) = pos;
    for b in block_collision_boxes_for_state(state) {
        let block_aabb = Aabb {
            min: Point3::new(px as f32 + b[0], py as f32 + b[1], pz as f32 + b[2]),
            max: Point3::new(px as f32 + b[3], py as f32 + b[4], pz as f32 + b[5]),
        };
        if player.intersects(&block_aabb) {
            return false;
        }
    }
    true
}

/// Vérifie si l'AABB intersecte une boîte de collision d'un bloc.
///
/// Les états de la boîte sont lus **groupés** (`World::fill_states_box`, un
/// verrou par chunk touché) puis les formes connectées (barrières/murets/
/// vitres) résolues depuis la grille de pile, avec repli `get_state_world`
/// pour les voisins hors boîte — même résultat que l'ancienne lecture voxel
/// par voxel (`block_collision_boxes_for_state_at`).
pub(crate) fn check_aabb_collision(world: &World, aabb: &Aabb) -> bool {
    let min_x = (aabb.min.x - EPSILON).floor() as i32;
    let max_x = (aabb.max.x + EPSILON).floor() as i32;
    let min_y = (aabb.min.y - EPSILON).floor() as i32;
    let max_y = (aabb.max.y + EPSILON).floor() as i32;
    let min_z = (aabb.min.z - EPSILON).floor() as i32;
    let max_z = (aabb.max.z + EPSILON).floor() as i32;

    let nx = (max_x - min_x + 1) as usize;
    let ny = (max_y - min_y + 1) as usize;
    let nz = (max_z - min_z + 1) as usize;
    let cells = nx.saturating_mul(ny).saturating_mul(nz);
    let grid_index = |x: i32, y: i32, z: i32| -> usize {
        ((x - min_x) as usize * ny + (y - min_y) as usize) * nz + (z - min_z) as usize
    };

    let run_with = |grid: Option<&[u16]>| -> bool {
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                for z in min_z..=max_z {
                    let boxes = if let Some(grid) = grid {
                        let state = grid[grid_index(x, y, z)];
                        boxes_for_state_ctx(state, y, None, |dx, dy, dz| {
                            let qx = x + dx;
                            let qy = y + dy;
                            let qz = z + dz;
                            if qx >= min_x
                                && qx <= max_x
                                && qy >= min_y
                                && qy <= max_y
                                && qz >= min_z
                                && qz <= max_z
                            {
                                grid[grid_index(qx, qy, qz)]
                            } else {
                                world.get_state_world(qx, qy, qz)
                            }
                        })
                    } else {
                        block_collision_boxes_for_state_at(world, x, y, z)
                    };
                    for b in boxes {
                        let block_aabb = Aabb {
                            min: Point3::new(x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]),
                            max: Point3::new(x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]),
                        };
                        if aabb.intersects(&block_aabb) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    };

    if cells <= SWEEP_GRID_MAX_CELLS {
        crate::physics::with_state_scratch(cells, |grid| {
            world.fill_states_box([min_x, min_y, min_z], [max_x, max_y, max_z], grid);
            run_with(Some(grid))
        })
    } else {
        run_with(None)
    }
}

/// `Shapes.EPSILON` (1e-7) : marge de `VoxelShape.collideX` et
/// `Shapes.collide` (un déplacement plus petit est annulé).
const SHAPE_EPSILON: f64 = 1.0e-7;

/// Collision avec `WorldBorder.getCollisionShape()` sur un axe horizontal.
///
/// La forme Vanilla est le complément de la boîte
/// `[floor(minX), ceil(maxX)] × [floor(minZ), ceil(maxZ)]` (infinie en Y).
/// `VoxelShape.collideX` revient donc, pour une AABB déjà du bon côté, à
/// borner le déplacement par la face intérieure du mur :
///   · `delta > 0` : `min(delta, maxX − aabb.max)`, si la limite est
///     `>= −1e-7` ;
///   · `delta < 0` : `max(delta, minX − aabb.min)`, si la limite est
///     `<= 1e-7`.
/// Une AABB très en dehors de la boîte (plus de 1e-7 de pénétration) n'est pas
/// rappelée, comme `VoxelShape.collideX` qui ne borne que le premier voxel
/// solide rencontré.
fn border_axis_clamp(
    border: crate::world::world_border::BorderCollision,
    aabb: &Aabb,
    delta: f32,
    axis: usize,
) -> f32 {
    if delta == 0.0 || axis == 1 {
        return delta;
    }
    // `Shapes.collide` annule tout déplacement résiduel sous 1e-7.
    if (delta as f64).abs() < SHAPE_EPSILON {
        return 0.0;
    }
    let (a_min, a_max, b_min, b_max) = match axis {
        0 => (
            aabb.min.x as f64,
            aabb.max.x as f64,
            border.min_x,
            border.max_x,
        ),
        _ => (
            aabb.min.z as f64,
            aabb.max.z as f64,
            border.min_z,
            border.max_z,
        ),
    };
    if delta > 0.0 {
        let limit = b_max - a_max;
        if limit >= -SHAPE_EPSILON {
            (delta as f64).min(limit) as f32
        } else {
            delta
        }
    } else {
        let limit = b_min - a_min;
        if limit <= SHAPE_EPSILON {
            (delta as f64).max(limit) as f32
        } else {
            delta
        }
    }
}

/// Déplace l'AABB le long d'un axe (0=X, 1=Y, 2=Z) et s'arrête au premier contact.
/// Retourne le déplacement réellement effectué (≤ |delta|).
/// `pub` pour être réutilisé par les entités d'items au sol (`entity.rs`).
///
/// La bordure du monde (`WorldBorder.getCollisionShape`) est traitée comme une
/// forme de collision supplémentaire sur X/Z (`Entity.collideBoundingBox`).
pub fn sweep_axis(world: &World, aabb: &Aabb, delta: f32, axis: usize) -> f32 {
    sweep_axis_ctx(world, aabb, delta, axis, None)
}

/// Grille d'états pré-lus (un verrou par chunk touché) partagée par les
/// balayages d'un même déplacement. Toute case hors grille retombe sur
/// `World::get_state_world` : le résultat est identique à une lecture voxel.
struct SweepGrid<'a> {
    min: [i32; 3],
    max: [i32; 3],
    ny: usize,
    nz: usize,
    world: &'a World,
    cells: &'a [u16],
}

impl SweepGrid<'_> {
    #[inline]
    fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        if x >= self.min[0]
            && x <= self.max[0]
            && y >= self.min[1]
            && y <= self.max[1]
            && z >= self.min[2]
            && z <= self.max[2]
        {
            let idx = ((x - self.min[0]) as usize * self.ny + (y - self.min[1]) as usize)
                * self.nz
                + (z - self.min[2]) as usize;
            self.cells[idx]
        } else {
            self.world.get_state_world(x, y, z)
        }
    }
}

/// Bornes de la grille englobant toutes les boîtes de balayage de `aabb`
/// déplacée de `delta` (même marge d'un bloc autour que `sweep_axis_ctx`).
fn sweep_union_bounds(aabb: &Aabb, delta: Vector3<f32>) -> ([i32; 3], [i32; 3], usize) {
    let amin = [aabb.min.x, aabb.min.y, aabb.min.z];
    let amax = [aabb.max.x, aabb.max.y, aabb.max.z];
    let d = [delta.x, delta.y, delta.z];
    let mut min_b = [0i32; 3];
    let mut max_b = [0i32; 3];
    for i in 0..3 {
        let lo = amin[i] + d[i].min(0.0);
        let hi = amax[i] + d[i].max(0.0);
        min_b[i] = (lo - EPSILON).floor() as i32 - 1;
        max_b[i] = (hi + EPSILON).floor() as i32 + 1;
    }
    let nx = (max_b[0] - min_b[0] + 1) as usize;
    let ny = (max_b[1] - min_b[1] + 1) as usize;
    let nz = (max_b[2] - min_b[2] + 1) as usize;
    (min_b, max_b, nx.saturating_mul(ny).saturating_mul(nz))
}

/// Variante contextuelle de [`sweep_axis`] (formes dépendantes de l'entité,
/// poudreuse).
pub fn sweep_axis_ctx(
    world: &World,
    aabb: &Aabb,
    delta: f32,
    axis: usize,
    ctx: Option<&EntityCollisionContext>,
) -> f32 {
    if delta == 0.0 {
        return 0.0;
    }
    let amin = [aabb.min.x, aabb.min.y, aabb.min.z];
    let amax = [aabb.max.x, aabb.max.y, aabb.max.z];

    // `AABB.expandTowards(delta).inflate(EPSILON)` : l'expansion est
    // **directionnelle**.
    let mut lo = amin;
    let mut hi = amax;
    if delta > 0.0 {
        hi[axis] += delta;
    } else {
        lo[axis] += delta;
    }
    // `BlockCollisions` (Vanilla) élargit la requête d'un bloc de chaque côté
    // (`floor(min)-1 .. floor(max)+1`) : les formes de collision peuvent
    // dépasser la cellule (`FenceBlock`/`WallBlock` hauts de 1,5 bloc,
    // `PointedDripstone`, etc.). Sans cette marge, un balayage manquait le
    // sommet d'une clôture avant d'avoir pénétré sa base.
    let min_b = [
        (lo[0] - EPSILON).floor() as i32 - 1,
        (lo[1] - EPSILON).floor() as i32 - 1,
        (lo[2] - EPSILON).floor() as i32 - 1,
    ];
    let max_b = [
        (hi[0] + EPSILON).floor() as i32 + 1,
        (hi[1] + EPSILON).floor() as i32 + 1,
        (hi[2] + EPSILON).floor() as i32 + 1,
    ];
    let nx = (max_b[0] - min_b[0] + 1) as usize;
    let ny = (max_b[1] - min_b[1] + 1) as usize;
    let nz = (max_b[2] - min_b[2] + 1) as usize;
    let cells = nx.saturating_mul(ny).saturating_mul(nz);
    if cells <= SWEEP_GRID_MAX_CELLS {
        crate::physics::with_state_scratch(cells, |grid| {
            world.fill_states_box(min_b, max_b, grid);
            let sg = SweepGrid {
                min: min_b,
                max: max_b,
                ny,
                nz,
                world,
                cells: grid,
            };
            sweep_axis_with_states(world, aabb, delta, axis, ctx, Some(&sg))
        })
    } else {
        sweep_axis_with_states(world, aabb, delta, axis, ctx, None)
    }
}

/// Balayage d'un axe avec une grille d'états déjà pré-lue (ou lecture voxel
/// par voxel si `None`). Sert à [`sweep_axis_ctx`] et à
/// [`sweep_movement_ctx`], qui partage une unique grille entre ses axes.
fn sweep_axis_with_states(
    world: &World,
    aabb: &Aabb,
    delta: f32,
    axis: usize,
    ctx: Option<&EntityCollisionContext>,
    grid: Option<&SweepGrid<'_>>,
) -> f32 {
    if delta == 0.0 {
        return 0.0;
    }
    let amin = [aabb.min.x, aabb.min.y, aabb.min.z];
    let amax = [aabb.max.x, aabb.max.y, aabb.max.z];
    let mut lo = amin;
    let mut hi = amax;
    if delta > 0.0 {
        hi[axis] += delta;
    } else {
        lo[axis] += delta;
    }
    let min_b = [
        (lo[0] - EPSILON).floor() as i32 - 1,
        (lo[1] - EPSILON).floor() as i32 - 1,
        (lo[2] - EPSILON).floor() as i32 - 1,
    ];
    let max_b = [
        (hi[0] + EPSILON).floor() as i32 + 1,
        (hi[1] + EPSILON).floor() as i32 + 1,
        (hi[2] + EPSILON).floor() as i32 + 1,
    ];
    let other: [usize; 2] = match axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let mut d = delta;
    for x in min_b[0]..=max_b[0] {
        for y in min_b[1]..=max_b[1] {
            for z in min_b[2]..=max_b[2] {
                let origin = [x as f32, y as f32, z as f32];
                let boxes = if let Some(g) = grid {
                    let state = g.get(x, y, z);
                    boxes_for_state_ctx(state, y, ctx, |dx, dy, dz| {
                        g.get(x + dx, y + dy, z + dz)
                    })
                } else {
                    block_collision_boxes_for_state_at_ctx(world, x, y, z, ctx)
                };
                for b in boxes {
                    let bmin = [origin[0] + b[0], origin[1] + b[1], origin[2] + b[2]];
                    let bmax = [origin[0] + b[3], origin[1] + b[4], origin[2] + b[5]];

                    // Recouvrement sur les deux autres axes ?
                    let mut overlap = true;
                    for &o in &other {
                        if !(amin[o] < bmax[o] - EPSILON && amax[o] > bmin[o] + EPSILON) {
                            overlap = false;
                            break;
                        }
                    }
                    if !overlap {
                        continue;
                    }

                    if delta > 0.0 {
                        let gap = bmin[axis] - amax[axis];
                        if gap >= -EPSILON && gap < d {
                            d = gap;
                        }
                    } else {
                        let gap = bmax[axis] - amin[axis];
                        if gap <= EPSILON && gap > d {
                            d = gap;
                        }
                    }
                }
            }
        }
    }
    // Bordure du monde : forme de collision ajoutée par
    // `Entity.collideBoundingBox` (seulement X/Z, murs infinis en Y).
    if let Some(border) = world.border_collision {
        d = border_axis_clamp(border, aabb, d, axis);
    }
    d
}

/// Déplace l'AABB selon `delta` en respectant l'ordre Vanilla
/// (`Entity.collideWithShapes`) : **Y d'abord**, puis l'axe horizontal de plus
/// grand |delta| (X si |dx| ≥ |dz|, sinon Z).
pub(crate) fn sweep_movement(world: &World, aabb: &Aabb, delta: Vector3<f32>) -> Vector3<f32> {
    sweep_movement_ctx(world, aabb, delta, None)
}

/// Variante contextuelle de [`sweep_movement`] (formes dépendantes de
/// l'entité, poudreuse).
pub(crate) fn sweep_movement_ctx(
    world: &World,
    aabb: &Aabb,
    delta: Vector3<f32>,
    ctx: Option<&EntityCollisionContext>,
) -> Vector3<f32> {
    // Une **seule** grille d'états pré-lue pour les trois axes (au lieu d'un
    // verrou de chunk par axe) : les boîtes successives restent dans l'AABB
    // élargie par `delta`. Au-delà du plafond de pile, repli par axe.
    fn run_axes(
        world: &World,
        aabb: &Aabb,
        delta: Vector3<f32>,
        ctx: Option<&EntityCollisionContext>,
        shared: Option<&SweepGrid<'_>>,
    ) -> Vector3<f32> {
        let sweep = |box_now: &Aabb, d: f32, axis: usize| {
            if let Some(g) = shared {
                sweep_axis_with_states(world, box_now, d, axis, ctx, Some(g))
            } else {
                sweep_axis_ctx(world, box_now, d, axis, ctx)
            }
        };
        let mut box_now = *aabb;

        // Y
        let dy = if delta.y != 0.0 {
            sweep(&box_now, delta.y, 1)
        } else {
            0.0
        };
        box_now = box_now.offset(Vector3::new(0.0, dy, 0.0));

        // Axe horizontal dominant d'abord.
        let x_first = delta.x.abs() >= delta.z.abs();
        let mut dx = 0.0;
        let mut dz = 0.0;
        if !x_first && delta.z != 0.0 {
            dz = sweep(&box_now, delta.z, 2);
            box_now = box_now.offset(Vector3::new(0.0, 0.0, dz));
        }
        if delta.x != 0.0 {
            dx = sweep(&box_now, delta.x, 0);
            if x_first {
                box_now = box_now.offset(Vector3::new(dx, 0.0, 0.0));
            }
        }
        if x_first && delta.z != 0.0 {
            dz = sweep(&box_now, delta.z, 2);
        }

        Vector3::new(dx, dy, dz)
    }

    let (min_b, max_b, cells) = sweep_union_bounds(aabb, delta);
    if cells <= SWEEP_GRID_MAX_CELLS {
        crate::physics::with_state_scratch(cells, |grid| {
            world.fill_states_box(min_b, max_b, grid);
            let ny = (max_b[1] - min_b[1] + 1) as usize;
            let nz = (max_b[2] - min_b[2] + 1) as usize;
            let shared = SweepGrid {
                min: min_b,
                max: max_b,
                ny,
                nz,
                world,
                cells: grid,
            };
            run_axes(world, aabb, delta, ctx, Some(&shared))
        })
    } else {
        run_axes(world, aabb, delta, ctx, None)
    }
}

/// Résout les collisions d'un tick : balayage Y + axe horizontal dominant, puis
/// pas automatique Vanilla (`Entity.collide`, `maxUpStep = STEP_HEIGHT`).
/// Retourne (position_finale, on_ground, déplacement_réel effectué).
pub(crate) fn resolve_collision(
    world: &World,
    old_pos: Point3<f32>,
    velocity: Vector3<f32>,
) -> (Point3<f32>, bool, Vector3<f32>) {
    resolve_collision_ctx(world, old_pos, velocity, None)
}

/// Variante contextuelle de [`resolve_collision`] (poudreuse dépendante de
/// l'entité : `fallDistance`, bottes en cuir / tag, accroupi).
pub(crate) fn resolve_collision_ctx(
    world: &World,
    old_pos: Point3<f32>,
    velocity: Vector3<f32>,
    ctx: Option<&EntityCollisionContext>,
) -> (Point3<f32>, bool, Vector3<f32>) {
    resolve_collision_ctx_height(world, old_pos, velocity, ctx, PLAYER_HEIGHT)
}

/// Variante de [`resolve_collision_ctx`] avec la hauteur d'AABB de la pose
/// courante du joueur (`Player.getDimensions(Pose).height` : 1,8 debout,
/// 1,5 accroupi, 0,6 nage/rampement/vol plané/riptide). Vanilla `Entity.move`
/// utilise toujours `getBoundingBox()` de la pose courante ; auparavant la
/// collision du joueur utilisait 1,8 en toutes circonstances.
pub(crate) fn resolve_collision_ctx_height(
    world: &World,
    old_pos: Point3<f32>,
    velocity: Vector3<f32>,
    ctx: Option<&EntityCollisionContext>,
    height: f32,
) -> (Point3<f32>, bool, Vector3<f32>) {
    let aabb = Aabb::new(old_pos, PLAYER_WIDTH, height);
    let disp = sweep_movement_ctx(world, &aabb, velocity, ctx);
    let on_ground = velocity.y < 0.0 && disp.y > velocity.y + EPSILON;

    // --- Pas automatique (dalles/escaliers ≤ STEP_HEIGHT) ---
    let blocked_x = (velocity.x - disp.x).abs() > EPSILON;
    let blocked_z = (velocity.z - disp.z).abs() > EPSILON;
    let mut total = disp;
    let mut stepped = false;
    if on_ground && (blocked_x || blocked_z) {
        if let Some(step) = try_step_up_ctx(world, old_pos, velocity, disp, ctx, height) {
            total = step;
            stepped = true;
        }
    }

    let pos = Point3::new(
        old_pos.x + total.x,
        old_pos.y + total.y,
        old_pos.z + total.z,
    );
    (pos, on_ground || stepped, total)
}

#[inline]
fn horizontal_sqr(v: Vector3<f32>) -> f32 {
    v.x * v.x + v.z * v.z
}

/// Pas automatique Vanilla (`Entity.collide`, 3 sondes `collideBoundingBox`) :
///  1. monter de `maxUpStep` puis avancer en un balayage ;
///  2. monter de `maxUpStep` sur la boîte élargie vers le déplacement ;
///  3. avancer à la hauteur atteinte par la sonde 2.
/// Le meilleur gain horizontal est retenu, puis on redescend jusqu'à la
/// hauteur verticale demandée par le tick (`velocity.y`).
/// `normal` est le déplacement sans montée, pour comparer le gain.
fn try_step_up_ctx(
    world: &World,
    pos: Point3<f32>,
    velocity: Vector3<f32>,
    normal: Vector3<f32>,
    ctx: Option<&EntityCollisionContext>,
    height: f32,
) -> Option<Vector3<f32>> {
    let aabb = Aabb::new(pos, PLAYER_WIDTH, height);

    // Sonde 1 : (dx, maxUpStep, dz)
    let up1 = sweep_movement_ctx(
        world,
        &aabb,
        Vector3::new(velocity.x, STEP_HEIGHT, velocity.z),
        ctx,
    );

    // Sonde 2 : (0, maxUpStep, 0) avec la boîte élargie horizontalement
    let expanded = aabb.expand_towards(velocity.x, 0.0, velocity.z);
    let up2 = sweep_movement_ctx(world, &expanded, Vector3::new(0.0, STEP_HEIGHT, 0.0), ctx);

    let mut best = up1;
    if up2.y < STEP_HEIGHT {
        // Sonde 3 : avancer à la hauteur dégagée par la sonde 2
        let raised = aabb.offset(up2);
        let fwd = sweep_movement_ctx(world, &raised, Vector3::new(velocity.x, 0.0, velocity.z), ctx);
        let candidate = fwd + up2;
        if horizontal_sqr(candidate) > horizontal_sqr(best) {
            best = candidate;
        }
    }

    // Ne monte que si le gain horizontal est réel (Vanilla : > déplacement normal).
    if horizontal_sqr(best) <= horizontal_sqr(normal) + 1.0e-6 {
        return None;
    }

    // Redescendre vers la hauteur demandée (bornée par le sol rencontré).
    let fall = sweep_movement_ctx(
        world,
        &aabb.offset(best),
        Vector3::new(0.0, velocity.y - best.y, 0.0),
        ctx,
    );
    Some(best + fall)
}

/// Anti-chute de bord Vanilla (`Player.maybeBackOffFromEdge`) : en s'accroupissant
/// au sol, réduit le déplacement horizontal par pas de 0.05 tant que la
/// destination ne repose sur rien à moins de `maxUpStep` (STEP_HEIGHT) sous les
/// pieds. Retourne le déplacement (dx, dz) éventuellement réduit.
pub(crate) fn maybe_back_off_from_edge(
    world: &World,
    pos: Point3<f32>,
    dx: f32,
    dz: f32,
) -> (f32, f32) {
    maybe_back_off_from_edge_height(world, pos, dx, dz, PLAYER_HEIGHT)
}

/// Variante de [`maybe_back_off_from_edge`] utilisant la hauteur de la pose
/// courante (`Level.noCollision(box.move(...))` lit `getBoundingBox()`).
pub(crate) fn maybe_back_off_from_edge_height(
    world: &World,
    pos: Point3<f32>,
    dx: f32,
    dz: f32,
    height: f32,
) -> (f32, f32) {
    let aabb = Aabb::new(pos, PLAYER_WIDTH, height);
    // `Level.noCollision(box.move(d, -maxUpStep, e))` : vrai si rien ne soutient
    // la boîte décalée à moins de STEP_HEIGHT sous les pieds.
    let no_support = |d: f32, e: f32| {
        !check_aabb_collision(world, &aabb.offset(Vector3::new(d, -STEP_HEIGHT, e)))
    };
    let mut d = dx;
    let mut e = dz;
    while d != 0.0 && no_support(d, 0.0) {
        if d < 0.05 && d >= -0.05 {
            d = 0.0;
        } else if d > 0.0 {
            d -= 0.05;
        } else {
            d += 0.05;
        }
    }
    while e != 0.0 && no_support(0.0, e) {
        if e < 0.05 && e >= -0.05 {
            e = 0.0;
        } else if e > 0.0 {
            e -= 0.05;
        } else {
            e += 0.05;
        }
    }
    while d != 0.0 && e != 0.0 && no_support(d, e) {
        if d < 0.05 && d >= -0.05 {
            d = 0.0;
        } else if d > 0.0 {
            d -= 0.05;
        } else {
            d += 0.05;
        }
        if e < 0.05 && e >= -0.05 {
            e = 0.0;
        } else if e > 0.0 {
            e -= 0.05;
        } else {
            e += 0.05;
        }
    }
    (d, e)
}

// ── `Block.pushEntitiesUp` : différence de formes de collision ──────────────
//
// Vanilla (`Block.java:120-132`, 1.20.1) :
//
// ```java
// VoxelShape shape = Shapes.joinUnoptimized(oldState.getCollisionShape(...),
//         newState.getCollisionShape(...), BooleanOp.ONLY_SECOND)
//         .move(pos.x, pos.y, pos.z);
// if (!shape.isEmpty()) {
//    for (Entity entity : level.getEntities(null, shape.bounds())) {
//       double d0 = Shapes.collide(Axis.Y,
//           entity.getBoundingBox().move(0, 1, 0), List.of(shape), -1.0);
//       entity.teleportRelative(0, 1 + d0, 0);
//    }
// }
// ```
//
// Le moteur représente les formes par des listes de boîtes ; la différence
// ensembliste `new \ old` est calculée exactement par découpage de boîtes
// (résultat en unions de boîtes disjointes, comme `ONLY_SECOND`). Le
// déplacement vertical est ensuite calculé par boîte avec la même formule que
// `Shapes.collide(Axis.Y, bb.move(0,1,0), [shape], -1)` : `1 + d0` place le
// bas de l'entité au sommet de la boîte rencontrée, borné à `[0, 1]`.

/// Soustrait la boîte `b` de la boîte `a` (`a \ b`) en boîtes disjointes.
/// Renvoie `[a]` si les boîtes ne se chevauchent pas.
fn subtract_box_local(a: [f32; 6], b: [f32; 6]) -> Vec<[f32; 6]> {
    const E: f32 = 1.0e-6;
    let ix0 = a[0].max(b[0]);
    let iy0 = a[1].max(b[1]);
    let iz0 = a[2].max(b[2]);
    let ix1 = a[3].min(b[3]);
    let iy1 = a[4].min(b[4]);
    let iz1 = a[5].min(b[5]);
    if ix1 - ix0 <= E || iy1 - iy0 <= E || iz1 - iz0 <= E {
        return vec![a];
    }
    let mut out = Vec::new();
    let mut push = |x0: f32, y0: f32, z0: f32, x1: f32, y1: f32, z1: f32| {
        if x1 - x0 > E && y1 - y0 > E && z1 - z0 > E {
            out.push([x0, y0, z0, x1, y1, z1]);
        }
    };
    // Tranches selon X : avant, milieu, après.
    push(a[0], a[1], a[2], ix0, a[4], a[5]);
    push(ix1, a[1], a[2], a[3], a[4], a[5]);
    // Milieu X découpé selon Y : dessous, milieu, dessus.
    push(ix0, a[1], a[2], ix1, iy0, a[5]);
    push(ix0, iy1, a[2], ix1, a[4], a[5]);
    // Milieu X/Y découpé selon Z : arrière, milieu, avant.
    push(ix0, iy0, a[2], ix1, iy1, iz0);
    push(ix0, iy0, iz1, ix1, iy1, a[5]);
    out
}

/// Boîtes **monde** de `new_state \ old_state` (`BooleanOp.ONLY_SECOND` de
/// `Block.pushEntitiesUp`) pour un bloc à `pos`. Vide si la nouvelle forme ne
/// ajoute aucun volume (conversion plein → plein, etc.).
pub fn collision_only_second_boxes(old_state: u16, new_state: u16, pos: [i32; 3]) -> Vec<Aabb> {
    let old = block_collision_boxes_for_state(old_state);
    let new = block_collision_boxes_for_state(new_state);
    let mut fragments: Vec<[f32; 6]> = new.to_vec();
    for b in old {
        let len = fragments.len();
        let mut next = Vec::with_capacity(len);
        for a in fragments.into_iter().take(len) {
            next.extend(subtract_box_local(a, *b));
        }
        fragments = next;
        if fragments.is_empty() {
            break;
        }
    }
    fragments
        .into_iter()
        .map(|b| Aabb {
            min: Point3::new(
                pos[0] as f32 + b[0],
                pos[1] as f32 + b[1],
                pos[2] as f32 + b[2],
            ),
            max: Point3::new(
                pos[0] as f32 + b[3],
                pos[1] as f32 + b[4],
                pos[2] as f32 + b[5],
            ),
        })
        .collect()
}

/// Entité à soulever suite à un `Block.pushEntitiesUp` (mis en file par le
/// monde, appliqué par l'app aux joueurs et mobs : le monde ne possède pas
/// les entités).
#[derive(Clone, Debug, PartialEq)]
pub struct PendingEntityPush {
    pub pos: (i32, i32, i32),
    pub boxes: Vec<Aabb>,
}

impl PendingEntityPush {
    /// Déplacement vertical (`teleportRelative(0, 1 + d0, 0)`) à appliquer à
    /// une entité d'AABB `aabb`, ou `None` si elle n'est pas concernée.
    ///
    /// Sélection : `getEntities(null, shape.bounds())` — l'AABB doit
    /// intersecter la boîte englobante de la forme `new \ old` ; le calcul
    /// `Shapes.collide(Y, bb.move(0,1,0), [shape], -1)` se résume alors au
    /// plus haut sommet de boîte horizontalement recouvert, borné à 1 bloc.
    pub fn displacement_for(&self, aabb: &Aabb) -> Option<f32> {
        if self.boxes.is_empty() {
            return None;
        }
        let mut bounds = self.boxes[0];
        for b in &self.boxes[1..] {
            bounds.min.x = bounds.min.x.min(b.min.x);
            bounds.min.y = bounds.min.y.min(b.min.y);
            bounds.min.z = bounds.min.z.min(b.min.z);
            bounds.max.x = bounds.max.x.max(b.max.x);
            bounds.max.y = bounds.max.y.max(b.max.y);
            bounds.max.z = bounds.max.z.max(b.max.z);
        }
        if !aabb.intersects(&bounds) {
            return None;
        }
        let mut best = 0.0f32;
        let mut any = false;
        for b in &self.boxes {
            let horizontal = aabb.min.x < b.max.x
                && aabb.max.x > b.min.x
                && aabb.min.z < b.max.z
                && aabb.max.z > b.min.z;
            if !horizontal {
                continue;
            }
            // `bb.move(0, 1, 0)` : la boîte ne doit pas être entièrement
            // au-dessus de la tête décalée.
            if b.min.y >= aabb.max.y + 1.0 {
                continue;
            }
            let dy = (b.max.y - aabb.min.y).clamp(0.0, 1.0);
            if dy > 0.0 {
                any = true;
                if dy > best {
                    best = dy;
                }
            }
        }
        any.then_some(best)
    }
}

/// `BlockBehaviour.BlockStateBase.isSuffocating` (1.20.1), utilisé par
/// `Entity.isInWall` : défaut `blocksMotion() && isCollisionShapeFullBlock()`
/// (forme de collision exactement `[0,0,0,1,1,1]`), avec les surcharges
/// explicites de `Blocks.java` (`Blocks::never` pour feuilles, verre, verre
/// teinté, racines de palétuvier, piston en mouvement ; `Blocks::always` pour
/// farmland, dirt_path, mud, soul_sand ; piston/base non étendu et boîtes de
/// shulker fermées).
///
/// `isViewBlocking` et `isSuffocating` partagent les mêmes surcharges dans
/// `Blocks.java` ; la neige `LAYERS >= 8` est un cube plein de collision
/// (donc `isSuffocating` vrai) comme `isViewBlocking`.
fn is_suffocating_raw(state: u16) -> bool {
    let block = crate::world::block::block_of_state(state);
    let name = crate::minecraft_data::block_name(block);
    match name {
        // `Blocks::never` / `blocksMotion()` faux (`COBWEB`, `BAMBOO_SAPLING`).
        "mangrove_roots" | "glass" | "moving_piston" | "tinted_glass" | "cobweb"
        | "bamboo_sapling" => false,
        // `leaves()` / `stainedGlass()` : toutes les feuilles et verres teintés.
        _ if name.ends_with("_leaves") || name.ends_with("_glass") => false,
        // `Blocks::always`.
        "farmland" | "dirt_path" | "mud" | "soul_sand" => true,
        // `pistonBase` : `!EXTENDED`.
        "piston" | "sticky_piston" => {
            crate::world::block::property(state, "extended") != Some("true")
        }
        // Fluides (`noCollission`, forme vide) : jamais suffoquants.
        _ if block == crate::world::chunk::BLOCK_WATER
            || crate::world::block::fire::is_lava(block) =>
        {
            false
        }
        // Défaut : `blocksMotion() && isCollisionShapeFullBlock()`. La forme
        // de collision est lue par état (neige : `layers >= 8` cube plein).
        _ => {
            let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
            boxes.len() == 1 && boxes[0] == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
        }
    }
}

/// Table dense `état → suffocant` (octet 0/1), construite une fois depuis
/// [`is_suffocating_raw`] : `Entity.isInWall` (joueur et chaque mob à chaque
/// tick) appelait `block_name` + `ends_with` + une seconde lecture de boîtes
/// pour chaque cellule de la boîte des yeux.
static STATE_SUFFOCATING: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();

#[inline]
fn state_suffocating_table() -> Option<&'static [u8]> {
    if let Some(table) = STATE_SUFFOCATING.get() {
        return Some(table.as_ref());
    }
    let count = crate::world::block::state_count();
    if count == 0 || !crate::world::block::is_installed() {
        return None;
    }
    let table = STATE_SUFFOCATING.get_or_init(|| {
        (0..count)
            .map(|s| u8::from(is_suffocating_raw(s as u16)))
            .collect::<Box<[u8]>>()
    });
    Some(table.as_ref())
}

/// `BlockBehaviour.BlockStateBase.isSuffocating` par état, lecture dense.
#[inline]
pub fn is_suffocating(state: u16) -> bool {
    if let Some(table) = state_suffocating_table() {
        if let Some(&v) = table.get(state as usize) {
            return v != 0;
        }
    }
    is_suffocating_raw(state)
}

/// `Entity.isInWall` (l.1805-1817) : sans `noPhysics`, boîte de
/// `0,8 × largeur` sur `1e-6` de haut centrée sur les yeux ; vraie si un état
/// non-air `isSuffocating` a une forme de collision qui intersecte cette
/// boîte (`BlockPos.betweenClosedStream(AABB)` floor inclusif).
///
/// `LivingEntity.isInWall` (l.3181) ajoute `!isSleeping()` : la vérification
/// du sommeil/spectateur reste à l'appelant.
pub fn is_in_wall_eye(
    world: &crate::world::world::World,
    eye: cgmath::Point3<f32>,
    width: f32,
) -> bool {
    let half = width * 0.8 / 2.0;
    let aabb = crate::physics::collision::Aabb {
        min: cgmath::Point3::new(eye.x - half, eye.y - 0.5e-6, eye.z - half),
        max: cgmath::Point3::new(eye.x + half, eye.y + 0.5e-6, eye.z + half),
    };
    let x0 = aabb.min.x.floor() as i32;
    let y0 = aabb.min.y.floor() as i32;
    let z0 = aabb.min.z.floor() as i32;
    let x1 = aabb.max.x.floor() as i32;
    let y1 = aabb.max.y.floor() as i32;
    let z1 = aabb.max.z.floor() as i32;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let state = world.get_state_world(x, y, z);
                if crate::world::block::is_air_state(state) || !is_suffocating(state) {
                    continue;
                }
                for b in crate::physics::collision::block_collision_boxes_for_state_at(
                    world, x, y, z,
                ) {
                    let min_x = x as f32 + b[0];
                    let min_y = y as f32 + b[1];
                    let min_z = z as f32 + b[2];
                    let max_x = x as f32 + b[3];
                    let max_y = y as f32 + b[4];
                    let max_z = z as f32 + b[5];
                    if aabb.min.x < max_x
                        && aabb.max.x > min_x
                        && aabb.min.y < max_y
                        && aabb.max.y > min_y
                        && aabb.min.z < max_z
                        && aabb.max.z > min_z
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS, BLOCK_STONE};

    /// Sol de pierre à y=299 pour une zone 32×16 (au-dessus du terrain généré),
    /// deux chunks chargés pour laisser courir le joueur.
    fn flat_world() -> World {
        let mut world = World::with_seed(11);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        for x in 0..32 {
            for z in 0..16 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Grille d'états partagée (`sweep_movement_ctx`) : le déplacement multi-axes
    /// sur une grille (chunks voisins, obstacle en hauteur, grand delta avec
    /// repli) donne exactement la même collision que les balayages par axe.
    #[test]
    fn grille_partagee_equivaut_balayage_par_axe() {
        let mut world = flat_world();
        world.set_block_world(15, 300, 5, BLOCK_STONE);
        world.set_block_world(16, 301, 5, BLOCK_STONE);
        world.set_block_world(16, 302, 5, BLOCK_STONE);
        let cases = [
            (Aabb::new(Point3::new(14.5, 300.0, 5.5), 0.6, 1.8), Vector3::new(0.8, -0.4, 0.3)),
            (Aabb::new(Point3::new(14.5, 300.0, 5.5), 0.6, 1.8), Vector3::new(-6.0, 0.0, 5.0)),
            (Aabb::new(Point3::new(5.5, 300.0, 5.5), 0.2, 0.2), Vector3::new(0.0, -0.15, 0.0)),
        ];
        for (aabb, delta) in cases {
            let got = sweep_movement(&world, &aabb, delta);
            // Référence : balayage séquentiel Y puis axe horizontal dominant.
            let mut box_now = aabb;
            let dy = if delta.y != 0.0 {
                sweep_axis(&world, &box_now, delta.y, 1)
            } else {
                0.0
            };
            box_now = box_now.offset(Vector3::new(0.0, dy, 0.0));
            let x_first = delta.x.abs() >= delta.z.abs();
            let mut dx = 0.0;
            let mut dz = 0.0;
            if !x_first && delta.z != 0.0 {
                dz = sweep_axis(&world, &box_now, delta.z, 2);
                box_now = box_now.offset(Vector3::new(0.0, 0.0, dz));
            }
            if delta.x != 0.0 {
                dx = sweep_axis(&world, &box_now, delta.x, 0);
                if x_first {
                    box_now = box_now.offset(Vector3::new(dx, 0.0, 0.0));
                }
            }
            if x_first && delta.z != 0.0 {
                dz = sweep_axis(&world, &box_now, delta.z, 2);
            }
            let want = Vector3::new(dx, dy, dz);
            for i in 0..3 {
                assert!(
                    (got[i] - want[i]).abs() < 1e-5,
                    "delta={delta:?} got={got:?} want={want:?}"
                );
            }
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : coût du balayage multi-axes
    /// (`sweep_movement`, grille d'états unique) contre l'ancien balayage par
    /// axe (`sweep_axis` × 3 = un verrou de chunk par axe), sur 4 000 petites
    /// particules et 20 itérations (80 000 déplacements).
    /// `cargo test --bin minecraft_rs --profile test bench_balayage_partage_vs_par_axe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_balayage_partage_vs_par_axe() {
        let world = flat_world();
        let aabb = Aabb::new(Point3::new(5.5, 301.0, 5.5), 0.2, 0.2);
        let delta = Vector3::new(0.05, -0.08, 0.04);
        let n = 4_000usize;
        let mut best_shared = std::time::Duration::MAX;
        let mut best_axes = std::time::Duration::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for _ in 0..20 {
                for i in 0..n {
                    let mut a = aabb;
                    a.min.x += (i % 16) as f32;
                    a.max.x += (i % 16) as f32;
                    let _ = std::hint::black_box(sweep_movement(&world, &a, delta));
                }
            }
            best_shared = best_shared.min(t.elapsed());
            let t = std::time::Instant::now();
            for _ in 0..20 {
                for i in 0..n {
                    let mut a = aabb;
                    a.min.x += (i % 16) as f32;
                    a.max.x += (i % 16) as f32;
                    let dy = sweep_axis(&world, &a, delta.y, 1);
                    let a2 = a.offset(Vector3::new(0.0, dy, 0.0));
                    let dx = sweep_axis(&world, &a2, delta.x, 0);
                    let a3 = a2.offset(Vector3::new(dx, 0.0, 0.0));
                    let dz = sweep_axis(&world, &a3, delta.z, 2);
                    let _ = std::hint::black_box(Vector3::new(dx, dy, dz));
                }
            }
            best_axes = best_axes.min(t.elapsed());
        }
        eprintln!(
            "4000×20 balayages : grille partagée {:?} ({:.1} ns/déplacement), par axe {:?} ({:.1} ns/déplacement), gain ×{:.2}",
            best_shared,
            best_shared.as_secs_f64() * 1e9 / (n * 20) as f64,
            best_axes,
            best_axes.as_secs_f64() * 1e9 / (n * 20) as f64,
            best_axes.as_secs_f64() / best_shared.as_secs_f64().max(1e-12),
        );
    }

    /// **Ordre Vanilla** : Y puis l'axe horizontal de plus grand |delta|.
    /// Ici |dz| > |dx| → Z d'abord (déplacement Z complet), puis X bloqué par
    /// le coin : le joueur glisse en Z et s'arrête à 0.2 en X.
    #[test]
    fn ordre_collision_z_dominant() {
        let mut world = flat_world();
        world.set_block_world(5, 300, 5, BLOCK_STONE);

        let (pos, on_ground, disp) = resolve_collision(
            &world,
            Point3::new(4.5, 300.0, 4.5),
            Vector3::new(0.3, 0.0, 0.5),
        );

        assert!(!on_ground);
        assert!((disp.z - 0.5).abs() < 1e-4, "dz={}", disp.z);
        assert!((disp.x - 0.2).abs() < 1e-3, "dx={}", disp.x);
        assert!((pos.x - 4.7).abs() < 1e-3);
        assert!((pos.z - 5.0).abs() < 1e-4);
    }

    /// Même coin, mais |dx| ≥ |dz| → X d'abord : X complet, Z bloqué à 0.2.
    /// L'ancien ordre Y→X→Z aurait donné le même résultat ici ; combiné au test
    /// précédent, il fixe l'ordre « axe dominant d'abord ».
    #[test]
    fn ordre_collision_x_dominant() {
        let mut world = flat_world();
        world.set_block_world(5, 300, 5, BLOCK_STONE);

        let (pos, _on_ground, disp) = resolve_collision(
            &world,
            Point3::new(4.5, 300.0, 4.5),
            Vector3::new(0.5, 0.0, 0.3),
        );

        assert!((disp.x - 0.5).abs() < 1e-4, "dx={}", disp.x);
        assert!((disp.z - 0.2).abs() < 1e-3, "dz={}", disp.z);
        assert!((pos.x - 5.0).abs() < 1e-4);
        assert!((pos.z - 4.7).abs() < 1e-3);
    }

    /// Cas simple : avancer sur un sol plat ne bloque rien (comportement conservé).
    #[test]
    fn deplacement_sur_sol_plat_non_bloque() {
        let world = flat_world();
        let (pos, on_ground, disp) = resolve_collision(
            &world,
            Point3::new(4.5, 300.0, 4.5),
            Vector3::new(0.2, -0.0784, 0.0),
        );

        assert!(on_ground, "le sol doit être détecté");
        assert!((disp.x - 0.2).abs() < 1e-4);
        assert!(
            (disp.y - 0.0).abs() < 1e-4,
            "Y bloqué par le sol : dy={}",
            disp.y
        );
        assert!((pos.y - 300.0).abs() < 1e-4);
    }

    // ── Formes par état ──────────────────────────────────────────────────────

    /// La physique lit la **forme de l'état** : escalier = 2 boîtes orientées,
    /// dalle = 1 boîte (bottom 0..0.5 / top 0.5..1), bloc plein = 1 boîte.
    /// Le niveau bloc (`block_collision_boxes`) reste inchangé (compat).
    #[test]
    fn collision_boxes_par_etat() {
        data();
        use crate::world::block::{default_state, state_with};

        let east = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        let north = state_with(BLOCK_OAK_STAIRS, &[("facing", "north")]).unwrap();
        assert_eq!(block_collision_boxes_for_state(east).len(), 2);
        assert_eq!(
            block_collision_boxes_for_state(east)[1],
            [0.5, 0.5, 0.0, 1.0, 1.0, 1.0],
            "marche à l'est"
        );
        assert_eq!(
            block_collision_boxes_for_state(north)[1],
            [0.0, 0.5, 0.0, 1.0, 1.0, 0.5],
            "marche au nord"
        );

        let bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let top = state_with(BLOCK_OAK_SLAB, &[("type", "top")]).unwrap();
        assert_eq!(
            block_collision_boxes_for_state(bottom).to_vec(),
            vec![[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]
        );
        assert_eq!(
            block_collision_boxes_for_state(top).to_vec(),
            vec![[0.0, 0.5, 0.0, 1.0, 1.0, 1.0]]
        );

        assert_eq!(
            block_collision_boxes_for_state(default_state(BLOCK_STONE)).to_vec(),
            vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]
        );
        // Niveau bloc : inchangé (dalle = 1 boîte basse, escalier = 2 boîtes).
        assert_eq!(block_collision_boxes(BLOCK_OAK_SLAB).len(), 1);
        assert_eq!(block_collision_boxes(BLOCK_OAK_STAIRS).len(), 2);
    }

    /// Le joueur **monte la marche basse** d'un escalier orienté par état :
    /// état facing=east posé à (10, 300, 8), marche à l'est → le joueur qui
    /// avance vers +X monte sur la base (0.5) puis sur la marche (1.0).
    #[test]
    fn pas_automatique_escalier_par_etat() {
        data();
        let mut world = flat_world();
        let stairs =
            crate::world::block::state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        world.set_state_world(10, 300, 8, stairs);

        let mut pos = Point3::new(8.5, 300.0, 8.5);
        let mut climbed_top = false;
        for _ in 0..60 {
            let (next, _on_ground, _disp) =
                resolve_collision(&world, pos, Vector3::new(0.21586, -0.0784, 0.0));
            pos = next;
            if pos.y >= 301.0 - 1e-3 {
                climbed_top = true;
            }
            // S'arrête une fois sur la marche haute, avant de redescendre.
            if climbed_top && pos.x >= 10.6 {
                break;
            }
        }
        assert!(
            climbed_top,
            "le joueur doit monter les deux marches : y={}",
            pos.y
        );
        assert!(
            pos.x >= 10.6,
            "il avance par-dessus l'escalier : x={}",
            pos.x
        );
        assert!((pos.y - 301.0).abs() < 1e-3, "y={}", pos.y);
    }

    /// Une dalle posée aux pieds du joueur (état bottom) est refusée si elle le
    /// chevauche, autorisée s'il est exactement dessus ; le cube plein est
    /// refusé même « dessus ».
    #[test]
    fn can_place_state_dalle_et_cube() {
        data();
        use crate::world::block::{default_state, state_with};

        let slab = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        let stone = default_state(BLOCK_STONE);

        let inside = Aabb::new(Point3::new(8.5, 300.0, 8.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!(
            !can_place_state(&inside, (8, 299, 8), Face::Up, slab),
            "dalle chevauchante → refus"
        );
        assert!(
            !can_place_state(&inside, (8, 299, 8), Face::Up, stone),
            "cube chevauchant → refus"
        );

        let on_top = Aabb::new(Point3::new(8.5, 300.5, 8.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!(
            can_place_state(&on_top, (8, 299, 8), Face::Up, slab),
            "dalle sous les pieds → ok"
        );
        assert!(
            !can_place_state(&on_top, (8, 299, 8), Face::Up, stone),
            "cube → refus"
        );
    }

    // ── Couches de neige ─────────────────────────────────────────────────────

    /// **Neige** : la liste Prismarine est décalée d'un cran ; la forme est
    /// déduite de `layers` — hauteurs 2/16 … 16/16 (cube plein à 8).
    #[test]
    fn neige_hauteurs_par_couche() {
        data();
        use crate::world::block::state_with;
        use crate::world::chunk::BLOCK_SNOW;

        for layers in 1..=8u32 {
            let state = state_with(BLOCK_SNOW, &[("layers", &layers.to_string())]).unwrap();
            let boxes = block_collision_boxes_for_state(state);
            assert_eq!(boxes.len(), 1, "couche {layers} : une boîte");
            let b = boxes[0];
            assert_eq!((b[0], b[1], b[2]), (0.0, 0.0, 0.0));
            assert_eq!((b[3], b[5]), (1.0, 1.0));
            let expected = layers as f32 * 2.0 / 16.0;
            assert!(
                (b[4] - expected).abs() < 1e-6,
                "couche {layers} : hauteur {} ≠ {expected}",
                b[4]
            );
        }
        assert_eq!(
            block_collision_boxes_for_state(state_with(BLOCK_SNOW, &[("layers", "1")]).unwrap()),
            &[[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]]
        );
        assert_eq!(
            block_collision_boxes_for_state(state_with(BLOCK_SNOW, &[("layers", "8")]).unwrap()),
            &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
            "couche pleine = cube"
        );
        // Niveau bloc : forme représentative = couche la plus fine.
        assert_eq!(
            block_collision_boxes(BLOCK_SNOW),
            &[[0.0, 0.0, 0.0, 1.0, 0.125, 1.0]]
        );
    }

    /// **Contours d'interaction** : torche, plaque, bouton, levier, plantes et
    /// petits blocs ont une collision vide mais restent ciblables (Vanilla
    /// `BlockBehaviour.getShape`). Les formes sont celles des classes Java.
    #[test]
    fn contours_interaction_torche_plaque_bouton_levier() {
        data();
        use crate::world::block::{default_state, state_with};

        let torch = default_state(crate::minecraft_data::id_by_name("torch").unwrap());
        assert!(
            block_collision_boxes_for_state(torch).is_empty(),
            "torche : collision vide"
        );
        let outline = interaction_outline_for_state(torch).expect("contour de torche");
        assert_eq!(outline, &[b(6.0, 0.0, 6.0, 10.0, 10.0, 10.0)]);

        // Torche murale : boîte `WallTorchBlock.AABBS` tournée par `facing`.
        let wall_torch = crate::minecraft_data::id_by_name("wall_torch").unwrap();
        let wt_north = state_with(wall_torch, &[("facing", "north")]).unwrap();
        let wt_east = state_with(wall_torch, &[("facing", "east")]).unwrap();
        assert_eq!(
            interaction_outline_for_state(wt_north),
            Some(&OUTLINE_WALL_TORCH_NORTH[..])
        );
        assert_eq!(
            interaction_outline_for_state(wt_east),
            Some(&OUTLINE_WALL_TORCH_EAST[..])
        );
        assert_eq!(OUTLINE_WALL_TORCH_NORTH[0], b(5.5, 3.0, 11.0, 10.5, 13.0, 16.0));

        let plate = default_state(crate::minecraft_data::id_by_name("oak_pressure_plate").unwrap());
        assert!(block_collision_boxes_for_state(plate).is_empty());
        assert_eq!(
            interaction_outline_for_state(plate),
            Some(&OUTLINE_PRESSURE_PLATE[..])
        );
        let plate_down =
            state_with(crate::minecraft_data::id_by_name("oak_pressure_plate").unwrap(), &[("powered", "true")])
                .unwrap();
        assert_eq!(
            interaction_outline_for_state(plate_down),
            Some(&OUTLINE_PRESSURE_PLATE_PRESSED[..])
        );
        assert_eq!(OUTLINE_PRESSURE_PLATE_PRESSED[0][4], 0.5 * P);

        // Bouton : `ButtonBlock.getShape` (sol/plafond selon l'axe, mural, pressé).
        let button = crate::minecraft_data::id_by_name("stone_button").unwrap();
        let floor = state_with(button, &[("face", "floor"), ("facing", "north")]).unwrap();
        let floor_x = state_with(button, &[("face", "floor"), ("facing", "east")]).unwrap();
        let wall_west = state_with(button, &[("face", "wall"), ("facing", "west")]).unwrap();
        let wall_pressed =
            state_with(button, &[("face", "wall"), ("facing", "north"), ("powered", "true")])
                .unwrap();
        let ceiling = state_with(button, &[("face", "ceiling"), ("facing", "south")]).unwrap();
        assert_eq!(interaction_outline_for_state(floor), Some(&BUTTON_FLOOR_Z[..]));
        assert_eq!(
            interaction_outline_for_state(floor_x),
            Some(&BUTTON_FLOOR_X[..])
        );
        assert_eq!(
            interaction_outline_for_state(ceiling),
            Some(&BUTTON_CEILING_Z[..])
        );
        assert_eq!(
            interaction_outline_for_state(wall_west),
            Some(&BUTTON_WALL_WEST[..])
        );
        assert_eq!(
            interaction_outline_for_state(wall_pressed),
            Some(&BUTTON_WALL_NORTH_PRESSED[..])
        );
        assert_eq!(BUTTON_FLOOR_Z[0][4], 2.0 * P);
        assert_eq!(BUTTON_WALL_NORTH[0][4], 10.0 * P);

        let lever = crate::minecraft_data::id_by_name("lever").unwrap();
        assert_eq!(
            interaction_outline_for_state(default_state(lever)),
            Some(&LEVER_NORTH[..]),
            "levier mural par défaut"
        );
        let lever_floor =
            state_with(lever, &[("face", "floor"), ("facing", "east")]).unwrap();
        assert_eq!(
            interaction_outline_for_state(lever_floor),
            Some(&LEVER_UP_X[..])
        );
        assert_eq!(
            interaction_outline_for_state(default_state(BLOCK_STONE)),
            None,
            "pierre : aucun contour"
        );
    }

    /// Feu et feu d'âme : `FireBlock.calculateShape` (plaques de 1 px par face
    /// marquée, `DOWN_AABB` si aucune) et `SoulFireBlock` (`DOWN_AABB`).
    #[test]
    fn contours_interaction_feu_et_feu_d_ame() {
        data();
        use crate::world::block::{default_state, state_with};
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        let fire = id("fire");
        let bottom = b(0.0, 0.0, 0.0, 16.0, 1.0, 16.0);
        let default_fire = default_state(fire);
        assert!(
            interaction_outline_for_state(default_fire)
                .is_some_and(|o| o == &[bottom]),
            "feu par défaut : DOWN_AABB"
        );
        let up = state_with(fire, &[("up", "true")]).unwrap();
        assert_eq!(
            interaction_outline_for_state(up),
            Some(&[b(0.0, 15.0, 0.0, 16.0, 16.0, 16.0)][..])
        );
        let north_east = state_with(
            fire,
            &[("north", "true"), ("east", "true"), ("age", "12")],
        )
        .unwrap();
        assert_eq!(
            interaction_outline_for_state(north_east),
            Some(
                &[
                    b(0.0, 0.0, 0.0, 16.0, 16.0, 1.0),
                    b(15.0, 0.0, 0.0, 16.0, 16.0, 16.0),
                ][..]
            ),
            "âge ignoré comme shapesCache"
        );
        let soul = default_state(id("soul_fire"));
        assert_eq!(
            interaction_outline_for_state(soul),
            Some(&[bottom][..]),
            "feu d'âme : DOWN_AABB"
        );
    }

    /// Plantes et petits blocs : formes `getShape` exactes (herbe, fleur, culture
    /// par âge, tige, échelle, liane, canne, corail, pot de fleur…).
    #[test]
    fn contours_interaction_plantes_et_petits_blocs() {
        data();
        use crate::world::block::{default_state, state_with};
        let id = |name: &str| crate::minecraft_data::id_by_name(name).unwrap();
        let outline = |state| interaction_outline_for_state(state);

        // `TallGrassBlock`/`DeadBushBlock`, `FlowerBlock`, `SaplingBlock`.
        assert_eq!(outline(default_state(BLOCK_GRASS_PLANT)), Some(&PLANT_TALL_GRASS[..]));
        assert_eq!(outline(default_state(BLOCK_DANDELION)), Some(&PLANT_FLOWER[..]));
        assert_eq!(outline(default_state(BLOCK_POPPY)), Some(&PLANT_FLOWER[..]));
        assert_eq!(outline(default_state(id("dead_bush"))), Some(&PLANT_TALL_GRASS[..]));
        assert_eq!(outline(default_state(id("oak_sapling"))), Some(&PLANT_SAPLING[..]));
        assert_eq!(outline(default_state(id("sugar_cane"))), Some(&PLANT_SUGAR_CANE[..]));
        assert_eq!(outline(default_state(id("flower_pot"))), Some(&PLANT_FLOWER_POT[..]));

        // Culture : hauteur linéaire `2·(âge+1)/16` (`CropBlock.SHAPE_BY_AGE`).
        let wheat = id("wheat");
        let w0 = default_state(wheat);
        let w7 = state_with(wheat, &[("age", "7")]).unwrap();
        assert_eq!(outline(w0), Some(&CROP_SHAPES[0][..]));
        assert_eq!(outline(w7), Some(&CROP_SHAPES[7][..]));
        assert_eq!(CROP_SHAPES[0][0][4], 2.0 * P);
        assert_eq!(CROP_SHAPES[7][0][4], 1.0);
        assert_eq!(
            outline(
                state_with(id("beetroots"), &[("age", "3")]).unwrap()
            ),
            Some(&CROP_SHAPES[3][..])
        );
        assert_eq!(
            outline(state_with(id("torchflower_crop"), &[("age", "1")]).unwrap()),
            Some(&TORCHFLOWER_CROP_SHAPES[1][..])
        );
        assert_eq!(
            outline(state_with(id("pumpkin_stem"), &[("age", "7")]).unwrap()),
            Some(&STEM_SHAPES[7][..])
        );
        assert_eq!(
            outline(state_with(id("attached_melon_stem"), &[("facing", "east")]).unwrap()),
            Some(&ATTACHED_STEM_EAST[..])
        );
        assert_eq!(
            outline(state_with(id("nether_wart"), &[("age", "2")]).unwrap()),
            Some(&NETHER_WART_SHAPES[2][..])
        );

        // Échelle : 3/16 contre la face `facing`.
        let ladder = id("ladder");
        assert_eq!(
            outline(state_with(ladder, &[("facing", "north")]).unwrap()),
            Some(&LADDER_NORTH[..])
        );
        assert_eq!(
            outline(state_with(ladder, &[("facing", "east")]).unwrap()),
            Some(&LADDER_EAST[..])
        );

        // Liane : union des faces attachées, cube plein si aucune.
        let vine = id("vine");
        let vn = state_with(vine, &[("north", "true")]).unwrap();
        let vwe = state_with(vine, &[("west", "true"), ("east", "true")]).unwrap();
        let v_none = state_with(
            vine,
            &[
                ("up", "false"),
                ("north", "false"),
                ("south", "false"),
                ("east", "false"),
                ("west", "false"),
            ],
        )
        .unwrap();
        assert_eq!(outline(vn), Some(&[[0.0, 0.0, 0.0, 1.0, 1.0, P]][..]));
        assert_eq!(
            outline(vwe),
            Some(&[[0.0, 0.0, 0.0, P, 1.0, 1.0], [1.0 - P, 0.0, 0.0, 1.0, 1.0, 1.0]][..])
        );
        assert_eq!(
            outline(v_none),
            Some(&[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]][..])
        );

        // Baie sucrée : formes bébé/jeune, aucune à maturité (`super.getShape` vide).
        let berry = id("sweet_berry_bush");
        assert_eq!(
            outline(state_with(berry, &[("age", "0")]).unwrap()),
            Some(&PLANT_BERRY_LOW[..])
        );
        assert_eq!(
            outline(state_with(berry, &[("age", "1")]).unwrap()),
            Some(&PLANT_BERRY_MID[..])
        );
        assert_eq!(outline(state_with(berry, &[("age", "3")]).unwrap()), None);

        // Corail : plant, fan et fan mural orienté.
        assert_eq!(outline(default_state(id("tube_coral"))), Some(&PLANT_CORAL[..]));
        assert_eq!(outline(default_state(id("tube_coral_fan"))), Some(&PLANT_CORAL_FAN[..]));
        assert_eq!(
            outline(state_with(id("tube_coral_wall_fan"), &[("facing", "south")]).unwrap()),
            Some(&CORAL_WALL_FAN_SOUTH[..])
        );

        // Mangrove : propagule non suspendue = forme de graine (âge 4).
        assert_eq!(
            outline(state_with(id("mangrove_propagule"), &[("hanging", "false")]).unwrap()),
            Some(&MANGROVE_PROPAGULE_SHAPES[4][..])
        );

        // Les blocs pleins restent sans contour, et l'algue/culture d'eau aussi
        // visibles :`seagrass`, `lily_pad`, `hanging_roots`, `spore_blossom`.
        assert_eq!(outline(default_state(id("seagrass"))), Some(&PLANT_SEAGRASS[..]));
        assert_eq!(outline(default_state(id("lily_pad"))), Some(&PLANT_LILY_PAD[..]));
        assert_eq!(
            outline(default_state(id("hanging_roots"))),
            Some(&PLANT_HANGING_ROOTS[..])
        );
        assert_eq!(
            outline(default_state(id("spore_blossom"))),
            Some(&PLANT_SPORE_BLOSSOM[..])
        );
        assert_eq!(outline(default_state(id("air"))), None);
    }

    /// `can_place_state_at` cible une **cellule** (et non `pos + face`) : c'est
    /// ce qu'utilise la pose Vanilla quand le bloc cliqué est remplaçable.
    #[test]
    fn can_place_state_at_cellule_cible() {
        data();
        use crate::world::block::state_with;
        let slab = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();

        let on_top = Aabb::new(Point3::new(8.5, 300.5, 8.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!(
            can_place_state_at(&on_top, (8, 300, 8), slab),
            "cellule dégagée"
        );
        let inside = Aabb::new(Point3::new(8.5, 300.0, 8.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!(
            !can_place_state_at(&inside, (8, 300, 8), slab),
            "dalle dans le joueur → refus"
        );
        // Cohérence avec la variante `pos + face`.
        assert_eq!(
            can_place_state_at(&on_top, (8, 300, 8), slab),
            can_place_state(&on_top, (8, 299, 8), Face::Up, slab)
        );
    }

    // ── Connexions dynamiques (barrières / murets / vitres) ─────────────────

    /// Les balayages lisent l'**état virtuel connecté** : une barrière voisine
    /// d'une autre barrière bloque ses bras, pas seulement son poteau.
    #[test]
    fn collision_dynamique_barriere_connectee() {
        data();
        use crate::world::block::default_state;
        let fence = crate::minecraft_data::id_by_name("oak_fence").unwrap();
        let state = default_state(fence);

        let mut world = flat_world();
        world.set_state_world(8, 300, 8, state);
        // Poteau seul (aucun voisin) : boîte du poste uniquement.
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.375, 0.0, 0.375, 0.625, 1.5, 0.625]]
        );

        // Barrière voisine au nord : bras nord (z local 0..0.625).
        world.set_state_world(8, 300, 7, state);
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.375, 0.0, 0.0, 0.625, 1.5, 0.625]]
        );

        // Un AABB dans le bras (z 8.05..8.3 local) est bloqué…
        let arm = Aabb {
            min: Point3::new(8.4, 300.0, 8.05),
            max: Point3::new(8.6, 301.0, 8.3),
        };
        assert!(check_aabb_collision(&world, &arm), "bras nord bloquant");

        // Croix (4 barrières voisines) : 3 boîtes (barre est-ouest + bras nord
        // et sud), comme la donnée Prismarine de la combinaison.
        world.set_state_world(8, 300, 9, state);
        world.set_state_world(7, 300, 8, state);
        world.set_state_world(9, 300, 8, state);
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8).to_vec(),
            vec![
                [0.0, 0.0, 0.375, 1.0, 1.5, 0.625],
                [0.375, 0.0, 0.0, 0.625, 1.5, 0.375],
                [0.375, 0.0, 0.625, 0.625, 1.5, 1.0],
            ]
        );

        // …et libre si la barrière voisine disparaît (poteau seul).
        for (x, z) in [(8, 7), (8, 9), (7, 8), (9, 8)] {
            world.set_state_world(x, 300, z, crate::world::chunk::BLOCK_AIR);
        }
        assert!(
            !check_aabb_collision(&world, &arm),
            "sans connexion : aucun bras"
        );
    }

    /// **Muret** : le voisinage décide `up`/côtés — les boîtes de collision
    /// gagnent le bras nord et perdent le poste selon `shouldRaisePost`.
    #[test]
    fn collision_dynamique_muret() {
        data();
        use crate::world::block::default_state;
        let wall = crate::minecraft_data::id_by_name("cobblestone_wall").unwrap();
        let stone = default_state(BLOCK_STONE);

        let mut world = flat_world();
        world.set_state_world(8, 300, 8, default_state(wall));
        // Poste seul (`up=true`, aucun côté).
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.25, 0.0, 0.25, 0.75, 1.5, 0.75]]
        );

        // Voisin plein au nord : poste + bras nord (0..0.25 en z).
        world.set_state_world(8, 300, 7, stone);
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8).to_vec(),
            vec![
                [0.25, 0.0, 0.25, 0.75, 1.5, 0.75],
                [0.3125, 0.0, 0.0, 0.6875, 1.5, 0.25],
            ]
        );

        // Segment droit nord-sud (air au-dessus) : plus de poste ; les deux
        // bras forment une boîte continue 0..1 en z (donnée Prismarine).
        world.set_state_world(8, 300, 9, stone);
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8).to_vec(),
            vec![[0.3125, 0.0, 0.0, 0.6875, 1.5, 1.0]]
        );
    }

    /// **Vitre / barreaux** (`attachsTo`) : connexion à la pierre et aux autres
    /// `IronBarsBlock`, jamais à une plante.
    #[test]
    fn collision_dynamique_vitre_et_barreaux() {
        data();
        use crate::world::block::default_state;
        let pane = crate::minecraft_data::id_by_name("glass_pane").unwrap();
        let bars = crate::minecraft_data::id_by_name("iron_bars").unwrap();

        let mut world = flat_world();
        world.set_state_world(8, 300, 8, default_state(pane));
        // Vitre seule : poteau 0.4375..0.5625.
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.4375, 0.0, 0.4375, 0.5625, 1.0, 0.5625]]
        );

        // Plante au nord : aucune connexion.
        world.set_state_world(8, 300, 7, default_state(BLOCK_GRASS_PLANT));
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.4375, 0.0, 0.4375, 0.5625, 1.0, 0.5625]]
        );

        // Barreaux au nord (`IronBarsBlock`) : bord jusqu'à z=0.
        world.set_state_world(8, 300, 7, default_state(bars));
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.4375, 0.0, 0.0, 0.5625, 1.0, 0.5625]]
        );
    }

    /// **Non-régression** : les blocs sans connexions gardent leurs formes
    /// exactes par état via la lecture dynamique (et l'air reste traversable).
    #[test]
    fn collision_dynamique_non_regression() {
        data();
        use crate::world::block::{default_state, state_with};
        let mut world = flat_world();

        world.set_state_world(8, 300, 8, default_state(BLOCK_STONE));
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 8, 300, 8),
            &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]
        );

        let east = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        world.set_state_world(9, 300, 8, east);
        let boxes = block_collision_boxes_for_state_at(&world, 9, 300, 8);
        assert_eq!(boxes.len(), 2, "escalier : deux boîtes");
        assert_eq!(boxes[1], [0.5, 0.5, 0.0, 1.0, 1.0, 1.0], "marche à l'est");

        let bottom = state_with(BLOCK_OAK_SLAB, &[("type", "bottom")]).unwrap();
        world.set_state_world(10, 300, 8, bottom);
        assert_eq!(
            block_collision_boxes_for_state_at(&world, 10, 300, 8),
            &[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]
        );

        // Chunk déchargé (air) : aucune boîte.
        assert!(block_collision_boxes_for_state_at(&world, 100, 300, 100).is_empty());
    }

    // ── Bordure du monde (`WorldBorder.getCollisionShape`) ───────────────────

    /// Monde plat avec une bordure de collision `[0,10] × [0,10]` (murs aux
    /// quatre plans, infinis en Y).
    fn border_world() -> World {
        let mut world = flat_world();
        world.border_collision = Some(crate::world::world_border::BorderCollision {
            min_x: 0.0,
            max_x: 10.0,
            min_z: 0.0,
            max_z: 10.0,
        });
        world
    }

    /// Chaque plan bloque le mouvement : est (+X), ouest (−X), sud (+Z),
    /// nord (−Z) ; l'intérieur et l'axe Y ne sont pas affectés.
    #[test]
    fn bordure_bloque_les_quatre_plans() {
        let world = border_world();

        // Est : maxX = 10, AABB [9.2, 9.8] → 0.2 de course.
        let east = Aabb::new(Point3::new(9.5, 300.0, 5.0), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!((sweep_axis(&world, &east, 0.5, 0) - 0.2).abs() < 1e-5);

        // Ouest : minX = 0, AABB [0.2, 0.8] → −0.2.
        let west = Aabb::new(Point3::new(0.5, 300.0, 5.0), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!((sweep_axis(&world, &west, -0.5, 0) + 0.2).abs() < 1e-5);

        // Sud : maxZ = 10 → 0.2.
        let south = Aabb::new(Point3::new(5.0, 300.0, 9.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!((sweep_axis(&world, &south, 0.5, 2) - 0.2).abs() < 1e-5);

        // Nord : minZ = 0 → −0.2.
        let north = Aabb::new(Point3::new(5.0, 300.0, 0.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!((sweep_axis(&world, &north, -0.5, 2) + 0.2).abs() < 1e-5);

        // Intérieur : aucun mur atteint, déplacement complet.
        let inside = Aabb::new(Point3::new(5.0, 300.0, 5.0), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!((sweep_axis(&world, &inside, 0.5, 0) - 0.5).abs() < 1e-6);
        assert!((sweep_axis(&world, &inside, -0.5, 2) + 0.5).abs() < 1e-6);

        // Y : la forme est infinie verticalement, aucun contact.
        assert!((sweep_axis(&world, &inside, 0.5, 1) - 0.5).abs() < 1e-6);
    }

    /// Hors de la boîte (chargement/TP), la bordure ne rappelle pas l'AABB :
    /// le déplacement reste libre comme `VoxelShape.collideX` qui ne borne que
    /// le premier voxel solide rencontré.
    #[test]
    fn bordure_ne_rappelle_pas_une_entite_exterieure() {
        let world = border_world();
        let outside = Aabb::new(Point3::new(20.0, 300.0, 5.0), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert!((sweep_axis(&world, &outside, 0.5, 0) - 0.5).abs() < 1e-6);
        assert!((sweep_axis(&world, &outside, -0.5, 0) + 0.5).abs() < 1e-6);
    }

    /// Diagonale : les deux axes sont bornés indépendamment (glissement dans
    /// le coin), l'ordre Vanilla (ici X dominant à égalité) s'applique.
    #[test]
    fn bordure_bloque_la_diagonale() {
        let world = border_world();
        let (pos, _on_ground, disp) = resolve_collision(
            &world,
            Point3::new(9.5, 300.0, 9.5),
            Vector3::new(0.5, 0.0, 0.5),
        );
        assert!((disp.x - 0.2).abs() < 1e-5, "dx={}", disp.x);
        assert!((disp.z - 0.2).abs() < 1e-5, "dz={}", disp.z);
        assert!((pos.x - 9.7).abs() < 1e-5);
        assert!((pos.z - 9.7).abs() < 1e-5);
    }

    /// Déterminisme : deux exécutions identiques donnent le même résultat
    /// bit à bit, et la bordure n'affecte que X/Z.
    #[test]
    fn bordure_deterministe() {
        let world = border_world();
        let aabb = Aabb::new(Point3::new(9.5, 300.0, 9.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        let a = sweep_axis(&world, &aabb, 0.5, 0);
        let b = sweep_axis(&world, &aabb, 0.5, 0);
        assert_eq!(a.to_bits(), b.to_bits());
        let c = sweep_axis(&world, &aabb, 0.5, 2);
        assert_eq!(a.to_bits(), c.to_bits());
    }

    /// `Block.pushEntitiesUp` : différence exacte `new \ old` et déplacement
    /// vertical (`1 + d0` borné à 1) pour une entité recouverte.
    #[test]
    fn push_entities_up_diff_et_deplacement() {
        data();
        let snow = crate::minecraft_data::id_by_name("snow").unwrap();
        let s1 = crate::world::block::state_with(snow, &[("layers", "1")]).unwrap();
        let s2 = crate::world::block::state_with(snow, &[("layers", "2")]).unwrap();
        let boxes = collision_only_second_boxes(s1, s2, [4, 300, 4]);
        assert_eq!(boxes.len(), 1, "neige 1→2 : une tranche ajoutée");
        assert!((boxes[0].min.x - 4.0).abs() < 1e-6);
        assert!((boxes[0].min.y - 300.125).abs() < 1e-6);
        assert!((boxes[0].max.y - 300.25).abs() < 1e-6);
        // Plein → plein : aucune forme ajoutée.
        let stone = crate::world::block::default_state(BLOCK_STONE);
        let dirt = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("dirt").unwrap(),
        );
        assert!(collision_only_second_boxes(stone, dirt, [4, 300, 4]).is_empty());

        let push = PendingEntityPush {
            pos: (4, 300, 4),
            boxes: boxes.clone(),
        };
        // Entité posée sur l'ancienne surface (y = 300.125) : soulevée de 1/8.
        let pieds = Aabb::new(Point3::new(4.5, 300.125, 4.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        let dy = push.displacement_for(&pieds).expect("concernée");
        assert!((dy - 0.125).abs() < 1e-6, "dy={dy}");
        // Déjà au sommet de la nouvelle forme : pas concernée.
        let au_dessus = Aabb::new(Point3::new(4.5, 300.25, 4.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert_eq!(push.displacement_for(&au_dessus), None);
        // En dehors de la colonne : pas concernée.
        let ailleurs = Aabb::new(Point3::new(9.0, 300.125, 4.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert_eq!(push.displacement_for(&ailleurs), None);
        // Pieds 0,75 sous le nouveau sommet : d0 = −0,25 → 1 + d0 = 0,75.
        let bas = Aabb::new(Point3::new(4.5, 299.5, 4.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        assert_eq!(push.displacement_for(&bas), Some(0.75));
    }

    /// Les tables denses (`état → boîtes`, `état → famille à connexions`)
    /// donnent exactement le même résultat que le calcul direct pour tous les
    /// états du registre.
    #[test]
    fn tables_denses_collision_et_connexions_equivalentes() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 0, "registre d'états installé");
        for raw in 0..count as u32 {
            let state = raw as u16;
            assert_eq!(
                block_collision_boxes_for_state(state),
                compute_collision_boxes_for_state(state),
                "boîtes de collision de l'état {state}"
            );
            assert_eq!(
                crate::world::block_model::state_connect_family(state),
                crate::world::block_model::connect_family(
                    crate::world::block::block_of_state(state)
                ),
                "famille de connexion de l'état {state}"
            );
        }
    }

    /// `state_with_over` (sans allocation de chaînes) reproduit les mises à
    /// jour de propriétés en conservant les autres (`facing`, `half`, etc.).
    #[test]
    fn state_with_over_fidele_sur_plusieurs_blocs() {
        data();
        let trapdoor = crate::minecraft_data::id_by_name("oak_trapdoor").unwrap();
        let state = crate::world::block::state_with(
            trapdoor,
            &[("facing", "west"), ("half", "top"), ("open", "true"), ("powered", "false")],
        )
        .unwrap();
        let next = crate::world::block::state_with_over(
            state,
            &[("powered", "true"), ("open", "false")],
        )
        .expect("état dérivé");
        assert_eq!(crate::world::block::property(next, "facing"), Some("west"));
        assert_eq!(crate::world::block::property(next, "half"), Some("top"));
        assert_eq!(crate::world::block::property(next, "open"), Some("false"));
        assert_eq!(crate::world::block::property(next, "powered"), Some("true"));
        // Propriété inconnue : refus.
        assert!(crate::world::block::state_with_over(next, &[("inexistante", "x")]).is_none());
        // Mur : les 5 propriétés de connexion se mettent à jour.
        let wall = crate::minecraft_data::id_by_name("cobblestone_wall").unwrap();
        let wall_state = crate::world::block::default_state(wall);
        let updated = crate::world::block::state_with_over(
            wall_state,
            &[
                ("north", "tall"),
                ("east", "low"),
                ("south", "none"),
                ("west", "low"),
                ("up", "false"),
            ],
        )
        .expect("état de muret");
        for (k, v) in [
            ("north", "tall"),
            ("east", "low"),
            ("south", "none"),
            ("west", "low"),
            ("up", "false"),
        ] {
            assert_eq!(crate::world::block::property(updated, k), Some(v), "{k}");
        }
    }

    /// `PowderSnowBlock.getCollisionShape` contextuel : vide sans marche
    /// possible, plein si l'entité peut marcher dessus (`#powder_snow_walkable_mobs`
    /// ou bottes en cuir) et se trouve au-dessus, boîte 0..0,9 si chute
    /// > 2,5 blocs, vide si accroupie.
    #[test]
    fn poudreuse_collision_contextuelle() {
        data();
        let mut world = flat_world();
        let powder = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("powder_snow").unwrap(),
        );
        world.set_state_world(8, 300, 8, powder);

        let empty = EntityCollisionContext {
            fall_distance: 0.0,
            walk_on_powder_snow: false,
            descending: false,
            entity_bottom: 301.0,
        };
        assert!(
            block_collision_boxes_for_state_at_ctx(&world, 8, 300, 8, Some(&empty)).is_empty(),
            "sans bottes : forme vide"
        );
        let boots = EntityCollisionContext {
            walk_on_powder_snow: true,
            ..empty
        };
        assert_eq!(
            block_collision_boxes_for_state_at_ctx(&world, 8, 300, 8, Some(&boots)),
            &BOX_FULL,
            "au-dessus du bloc + bottes : plein"
        );
        let inside = EntityCollisionContext {
            entity_bottom: 300.5,
            ..boots
        };
        assert!(
            block_collision_boxes_for_state_at_ctx(&world, 8, 300, 8, Some(&inside)).is_empty(),
            "les pieds dans le bloc : forme vide"
        );
        let sneaking = EntityCollisionContext {
            descending: true,
            ..boots
        };
        assert!(
            block_collision_boxes_for_state_at_ctx(&world, 8, 300, 8, Some(&sneaking)).is_empty(),
            "accroupi : traversé"
        );
        let falling = EntityCollisionContext {
            fall_distance: 2.6,
            ..empty
        };
        assert_eq!(
            block_collision_boxes_for_state_at_ctx(&world, 8, 300, 8, Some(&falling)),
            &POWDER_SNOW_FALLING_BOX,
            "chute > 2,5 : boîte 0..0,9"
        );
        assert_eq!(POWDER_SNOW_FALLING_BOX[0][4], 0.9);

        // Balayage : bottes → arrêt au sommet (y = 301) ; sans bottes → chute libre.
        let aabb = Aabb::new(Point3::new(8.5, 301.0, 8.5), PLAYER_WIDTH, PLAYER_HEIGHT);
        let down = Vector3::new(0.0, -0.5, 0.0);
        let dy_boots = sweep_movement_ctx(&world, &aabb, down, Some(&boots)).y;
        assert!(dy_boots.abs() < 1e-6, "bottes bloquent : dy={dy_boots}");
        let dy_none = sweep_movement_ctx(&world, &aabb, down, Some(&empty)).y;
        assert!((dy_none + 0.5).abs() < 1e-6, "sans bottes : dy={dy_none}");
        let dy_sneak = sweep_movement_ctx(&world, &aabb, down, Some(&sneaking)).y;
        assert!((dy_sneak + 0.5).abs() < 1e-6, "accroupi : dy={dy_sneak}");
    }

    /// Tables denses de suffocation et de contour d'interaction : équivalence
    /// exhaustive avec le calcul direct sur tous les états du registre.
    #[test]
    fn tables_denses_suffocation_et_contour_equivalents() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 0, "registre d'états installé");
        for raw in 0..count as u32 {
            let state = raw as u16;
            assert_eq!(
                is_suffocating(state),
                is_suffocating_raw(state),
                "suffocation de l'état {state}"
            );
            assert_eq!(
                interaction_outline_for_state(state),
                interaction_outline_for_state_raw(state),
                "contour d'interaction de l'état {state}"
            );
        }
        // Hors table (état inconnu), le repli direct reste équivalent.
        let unknown = crate::world::block::state_count() as u16 + 7;
        assert_eq!(is_suffocating(unknown), is_suffocating_raw(unknown));
        assert_eq!(
            interaction_outline_for_state(unknown),
            interaction_outline_for_state_raw(unknown)
        );
    }

    /// **Mesure reproductible** (`#[ignore]`, comme les autres benches) :
    /// 1 000 000 d'appels à `is_suffocating` et `interaction_outline_for_state`
    /// en lecture dense contre le calcul direct par chaînes.
    /// `cargo test --bin minecraft_rs --profile test bench_suffocation_et_contour -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_suffocation_et_contour() {
        data();
        let count = crate::world::block::state_count();
        assert!(count > 0);
        let states: Vec<u16> = (0..count).map(|s| s as u16).collect();
        let n = 1_000_000usize;
        // Force la construction des tables avant la mesure.
        let _ = is_suffocating(0);
        let _ = interaction_outline_for_state(0);
        let mut best_dense = std::time::Duration::MAX;
        let mut best_raw = std::time::Duration::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..n {
                let s = states[i % states.len()];
                if is_suffocating(s) {
                    acc += 1;
                }
                if interaction_outline_for_state(s).is_some() {
                    acc += 1;
                }
            }
            std::hint::black_box(acc);
            best_dense = best_dense.min(t.elapsed());
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for i in 0..n {
                let s = states[i % states.len()];
                if is_suffocating_raw(s) {
                    acc += 1;
                }
                if interaction_outline_for_state_raw(s).is_some() {
                    acc += 1;
                }
            }
            std::hint::black_box(acc);
            best_raw = best_raw.min(t.elapsed());
        }
        eprintln!(
            "[SUFFOCATION-CONTOUR] {n} paires : direct {:.3} ms, dense {:.3} ms, gain ×{:.2}",
            best_raw.as_secs_f64() * 1000.0,
            best_dense.as_secs_f64() * 1000.0,
            best_raw.as_secs_f64() / best_dense.as_secs_f64().max(1e-9)
        );
    }

    /// Mesure reproductible (`#[ignore]`) : balayage de collision d'un joueur
    /// sur terrain plat avec dalles, escaliers, barrières et muret autour.
    #[test]
    #[ignore = "mesure manuelle"]
    fn bench_collision_marche_et_obstacles() {
        data();
        let mut world = flat_world();
        let fence = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("oak_fence").unwrap(),
        );
        let wall = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("cobblestone_wall").unwrap(),
        );
        let slab = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone_slab").unwrap(),
        );
        let stairs = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone_stairs").unwrap(),
        );
        for z in 0..16 {
            world.set_block_world(7, 300, z, fence);
            world.set_block_world(9, 300, z, wall);
        }
        world.set_block_world(5, 300, 4, slab);
        world.set_block_world(5, 300, 6, stairs);
        let cases = [
            (Point3::new(4.5, 300.0, 4.5), Vector3::new(0.2, -0.08, 0.12)),
            (Point3::new(6.5, 300.0, 4.5), Vector3::new(0.2, -0.08, 0.0)),
            (Point3::new(8.5, 300.0, 4.5), Vector3::new(0.2, -0.08, 0.0)),
            (Point3::new(5.5, 300.0, 6.5), Vector3::new(0.15, -0.08, 0.1)),
        ];
        // Échauffement (construction des tables paresseuses).
        for _ in 0..100 {
            for &(start, vel) in &cases {
                let _ = resolve_collision(&world, start, vel);
            }
        }
        let iters = 50_000u32;
        let t = std::time::Instant::now();
        let mut checksum = 0.0f32;
        for _ in 0..iters {
            for &(start, vel) in &cases {
                let (p, _, _) = resolve_collision(&world, start, vel);
                checksum += p.x;
            }
        }
        let calls = iters as usize * cases.len();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "bench_collision: {calls} resolve_collision en {ms:.2} ms ({:.4} ms/appel, checksum {checksum:.1})",
            ms / calls as f64
        );
    }
}
