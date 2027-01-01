// render/entity/decoration.rs - Cadres d'objet et tableaux (entités décoratives).
//
// Portage client de :
//   - `client/renderer/entity/ItemFrameRenderer.java`
//     (`getFrameModelResourceLoc`, `getRenderOffset`, orientation, item tenu à
//     l'échelle 0.5, rotation 0..7, variante luminescente, carte) ;
//   - `client/renderer/entity/PaintingRenderer.java` (quad à la taille de la
//     variante, texture de la variante et dossier `painting/back.png`) ;
//   - `world/entity/decoration/ItemFrame.java`, `HangingEntity.java`,
//     `Painting.java`, `PaintingVariant.java`, `PaintingVariants.java` ;
//   - modèles de bloc `models/block/template_item_frame.json` et
//     `template_item_frame_map.json` (textures `block/birch_planks` +
//     `block/item_frame` / `block/glow_item_frame`).
//
// Les entités décoratives ne sont pas articulées : comme les block entities,
// elles sont rendues en quads/boîtes texturés dans l'atlas dynamique, avec le
// même pipeline (`render::block_entity::BlockEntityVertex`). Le module est pur
// (aucun accès GPU/monde) : l'app fournit la position d'entité, la direction,
// la rotation, l'item et la lumière ; `Renderer::set_decorations` les stocke.
//
// Repères :
//   - `position` = position de l'entité (Vanilla `entity.position()`), pas le
//     coin du bloc. Les helpers [`frame_entity_position`] et
//     [`painting_entity_position`] reproduisent `recalculateBoundingBox`
//     (`HangingEntity`/`ItemFrame`) à partir du bloc support.
//   - La lumière est packée `sky << 4 | block_light` comme le reste du monde ;
//     les cadres luminescents (`glow_item_frame`) imposent au minimum 5 de
//     lumière de bloc (`ItemFrameRenderer.getBlockLightLevel`).

use crate::inventory::ItemStack;
use crate::render::atlas_dynamic::UvRect;
use crate::render::block_entity::BlockEntityVertex;
use crate::world::chunk::Face;
use cgmath::{Matrix4, Point3, Quaternion, Rad, Rotation3, Transform, Vector3};
use crate::render::atlas_dynamic::UvMap;

/// Texture du dos du cadre d'objet (`block/item_frame.png`).
pub const FRAME_TEXTURE: &str = "minecraft_textures_block_item_frame";
/// Texture du dos du cadre luminescent (`block/glow_item_frame.png`).
pub const GLOW_FRAME_TEXTURE: &str = "minecraft_textures_block_glow_item_frame";
/// Bois du cadre : `block/birch_planks` (texture du modèle Vanilla).
pub const FRAME_WOOD_TEXTURE: &str = "minecraft_textures_block_birch_planks";
/// Dos des tableaux (`painting/back.png`).
pub const PAINTING_BACK_TEXTURE: &str = "minecraft_textures_painting_back";
/// `EndCrystalRenderer.END_CRYSTAL_LOCATION`.
pub const END_CRYSTAL_TEXTURE: &str = "minecraft_textures_entity_end_crystal_end_crystal";
/// Faisceau du cristal (`EnderDragonRenderer.BEAM` : `end_crystal_beam.png`).
pub const END_CRYSTAL_BEAM_TEXTURE: &str =
    "minecraft_textures_entity_end_crystal_end_crystal_beam";
/// Planche des icônes de carte (`textures/map/map_icons.png`, 128×128).
pub const MAP_ICONS_TEXTURE: &str = "minecraft_textures_map_map_icons";

/// `ItemFrameRenderer.GLOW_FRAME_BRIGHTNESS` : lumière de bloc minimale.
pub const GLOW_FRAME_BRIGHTNESS: u8 = 5;
/// Lumière plein jour (`15728880` packé : block 15, sky 15).
pub const FULLBRIGHT: [f32; 2] = [15.0, 15.0];
/// Épaisseur du cadre / dossier en blocs (`0.03125 = 0.5/16`).
pub const FRAME_DEPTH: f32 = 0.03125;
/// `0.46875` : distance du centre de l'entité à la face d'accroche.
pub const HANGING_OFFSET: f32 = 0.46875;
/// `0.4375` : profondeur de l'item rendu devant le dossier.
pub const ITEM_DEPTH: f32 = 0.4375;

/// Un cadre d'objet (`ItemFrame`) ou luminescent (`GlowItemFrame`).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemFrameRenderData {
    /// Position de l'entité (`entity.position()`).
    pub position: [f32; 3],
    /// `ItemFrame.getDirection()` (normale de la face avant).
    pub direction: Face,
    /// `ItemFrame.getRotation()` : 0..7, multiples de 45°.
    pub rotation: u8,
    /// Item exposé (`ItemFrame.getItem()`), `None` si vide.
    pub item: Option<ItemStack>,
    /// Métadonnées NBT de la pile exposée (`ItemFrame.item_raw`), pour les
    /// propriétés d'items (`CompassItemPropertyFunction` : boussole magnétisée).
    pub item_meta: Option<crate::minecraft_data::ItemMeta>,
    /// `ItemStack.hasFoil()` de la pile exposée : reflet d'enchantement sur
    /// l'item du cadre (`ItemRenderer.getFoilBufferDirect`).
    pub foil: bool,
    /// Variante `glow_item_frame` (dos + item en pleine luminosité).
    pub glow: bool,
    /// `ItemFrame.getFramedMapId().isPresent()` : carte remplie.
    pub map: bool,
    /// Clé d'atlas optionnelle de la carte rendue (`MapRenderer`) quand l'app
    /// dispose d'une texture de carte dynamique. `None` : icône de l'item
    /// `filled_map`.
    pub map_texture: Option<String>,
    /// `MapItemSavedData.colors` (128×128 ids packés `MapColor`) : contenu
    /// rendu en quads CPU (fusion des pixels contigus identiques) quand
    /// `map = true`. `None` → icône `filled_map`.
    pub map_colors: Option<Vec<u8>>,
    /// `MapItemSavedData.decorations` rendues au-dessus du contenu
    /// (`MapRenderer.MapInstance.draw`), filtrées par `renderOnFrame`.
    pub map_decorations: Vec<crate::world::map::MapDecoration>,
    /// Lumière packée `sky << 4 | block_light` à la position de l'entité.
    pub light: u8,
}

/// Un tableau (`Painting`).
#[derive(Clone, Debug, PartialEq)]
pub struct PaintingRenderData {
    /// Position de l'entité (`entity.position()`).
    pub position: [f32; 3],
    /// `Painting.getDirection()` (uniquement horizontal).
    pub direction: Face,
    /// Nom court de la variante (`kebab`, `donkey_kong`…).
    pub variant: String,
    /// Largeur en pixels de la variante (`PaintingVariant.getWidth`, 16 px/bloc).
    pub width: u16,
    /// Hauteur en pixels de la variante (`PaintingVariant.getHeight`).
    pub height: u16,
    /// Lumière packée `sky << 4 | block_light`.
    pub light: u8,
}

/// Cristal de l'End (`EndCrystalRenderer` : base, deux cubes de verre et
/// faisceau `end_crystal_beam` vers `BeamTarget`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndCrystalRenderData {
    /// `entity.position()` (pieds du cristal, à `height + 1` du pilier).
    pub position: [f32; 3],
    /// `EndCrystal.getBeamTarget()` (centre du bloc cible).
    pub beam_target: Option<[f32; 3]>,
    /// `showsBottom()` (base de bedrock).
    pub show_bottom: bool,
    /// `EndCrystal.time` (rotation/flottement/faisceau).
    pub time: i32,
    /// Lumière packée `sky << 4 | block_light`.
    pub light: u8,
}

/// Faisceau `EnderDragonRenderer.renderCrystalBeams` (dragon → cristal le plus
/// proche), distinct du `BeamTarget` propre au cristal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndCrystalBeamRenderData {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub time: f32,
    pub light: u8,
}

/// Donnée de rendu d'une entité décorative.
#[derive(Clone, Debug, PartialEq)]
pub enum DecorationRenderData {
    Frame(ItemFrameRenderData),
    Painting(PaintingRenderData),
    EndCrystal(EndCrystalRenderData),
    EndCrystalBeam(EndCrystalBeamRenderData),
}

/// Position de l'entité `ItemFrame` pour un bloc support et une direction
/// (`ItemFrame.recalculateBoundingBox` : centre du bloc moins `0.46875` le
/// long de la normale ; pas de décalage vertical pour une taille de 12 px).
pub fn frame_entity_position(block: [i32; 3], direction: Face) -> [f32; 3] {
    let (dx, dy, dz) = direction.normal();
    [
        block[0] as f32 + 0.5 - dx as f32 * HANGING_OFFSET,
        block[1] as f32 + 0.5 - dy as f32 * HANGING_OFFSET,
        block[2] as f32 + 0.5 - dz as f32 * HANGING_OFFSET,
    ]
}

/// Position de l'entité `Painting` (`HangingEntity.recalculateBoundingBox`) à
/// partir du bloc support, de la direction et des dimensions de la variante
/// (en pixels). `offs` décale d'un demi-bloc les dimensions paires
/// (`% 32 == 0`) le long de la direction antihoraire, et rehausse la hauteur
/// paire d'un demi-bloc.
pub fn painting_entity_position(
    block: [i32; 3],
    direction: Face,
    width: u16,
    height: u16,
) -> [f32; 3] {
    let (dx, dy, dz) = direction.normal();
    let (ccw_x, ccw_z) = match direction {
        Face::North => (-1, 0),
        Face::South => (1, 0),
        Face::West => (0, 1),
        Face::East => (0, -1),
        Face::Up | Face::Down => (0, 0),
    };
    let offs_width = if width % 32 == 0 { 0.5 } else { 0.0 };
    let offs_height = if height % 32 == 0 { 0.5 } else { 0.0 };
    [
        block[0] as f32 + 0.5 - dx as f32 * HANGING_OFFSET + ccw_x as f32 * offs_width,
        block[1] as f32 + 0.5 - dy as f32 * HANGING_OFFSET + offs_height,
        block[2] as f32 + 0.5 - dz as f32 * HANGING_OFFSET + ccw_z as f32 * offs_width,
    ]
}

/// Sous-ensemble exact de `PaintingVariants.bootstrap` (largeur × hauteur en
/// pixels ; 16 px par bloc). Aucune valeur inventée : table identique à
/// `PaintingVariants.java` et aux PNG de `assets/minecraft/textures/painting`.
pub fn variant_pixels(name: &str) -> Option<(u16, u16)> {
    Some(match name {
        "kebab" | "aztec" | "alban" | "aztec2" | "bomb" | "plant" | "wasteland" => (16, 16),
        "pool" | "courbet" | "sea" | "sunset" | "creebet" => (32, 16),
        "wanderer" | "graham" => (16, 32),
        "match" | "bust" | "stage" | "void" | "skull_and_roses" | "wither" => (32, 32),
        "fighters" => (64, 32),
        "pointer" | "pigscene" | "burning_skull" => (64, 64),
        "skeleton" | "donkey_kong" => (64, 48),
        "earth" | "wind" | "water" | "fire" => (32, 32),
        _ => return None,
    })
}

/// Clé d'atlas de la texture d'une variante (`painting/<nom>.png`).
pub fn variant_texture(name: &str) -> String {
    format!("minecraft_textures_painting_{name}")
}

/// Toutes les variantes 1.20.1 (ordre de `PaintingVariants.bootstrap`).
pub const VARIANTS: [&str; 31] = [
    "kebab",
    "aztec",
    "alban",
    "aztec2",
    "bomb",
    "plant",
    "wasteland",
    "pool",
    "courbet",
    "sea",
    "sunset",
    "creebet",
    "wanderer",
    "graham",
    "match",
    "bust",
    "stage",
    "void",
    "skull_and_roses",
    "wither",
    "fighters",
    "pointer",
    "pigscene",
    "burning_skull",
    "skeleton",
    "donkey_kong",
    "earth",
    "wind",
    "water",
    "fire",
    "back",
];

// ── Direction / transformations ─────────────────────────────────────────────

/// `Direction.get2DDataValue()` : SOUTH=0, WEST=1, NORTH=2, EAST=3.
fn data2d(direction: Face) -> i32 {
    match direction {
        Face::South => 0,
        Face::West => 1,
        Face::North => 2,
        Face::East => 3,
        // Les axes verticaux n'ont pas de valeur 2D ; 0 est inutilisé.
        Face::Down | Face::Up => 0,
    }
}

/// `Entity.setDirection` (`ItemFrame`) : `(xRot, yRot)` en degrés.
fn direction_angles(direction: Face) -> (f32, f32) {
    match direction {
        Face::North | Face::South | Face::West | Face::East => (0.0, data2d(direction) as f32 * 90.0),
        // `-90 * axisDirection.getStep()` : UP = +1, DOWN = -1.
        Face::Up => (-90.0, 0.0),
        Face::Down => (90.0, 0.0),
    }
}

fn tr(x: f32, y: f32, z: f32) -> Matrix4<f32> {
    Matrix4::from_translation(cgmath::vec3(x, y, z))
}

fn transform_point(m: &Matrix4<f32>, p: [f32; 3]) -> [f32; 3] {
    let q = m.transform_point(Point3::new(p[0], p[1], p[2]));
    [q.x, q.y, q.z]
}

/// Pose de l'entité `ItemFrame` (`ItemFrameRenderer.render`) **avant** le
/// décalage `-0.5` du modèle de bloc :
/// `T(position) · T(dir·0.46875) · Ry(180-yRot) · Rx(xRot)`.
///
/// `EntityRenderDispatcher.render` applique déjà `+getRenderOffset` avant
/// d'appeler le renderer, qui le retranche aussitôt : le repère de rendu reste
/// donc la position de l'entité (le `-0.25` vertical et le `0.3` horizontal
/// s'annulent, comme dans Vanilla).
pub fn frame_render_transform(position: [f32; 3], direction: Face) -> Matrix4<f32> {
    let (dx, dy, dz) = direction.normal();
    let (xrot, yrot) = direction_angles(direction);
    tr(position[0], position[1], position[2])
        * tr(
            dx as f32 * HANGING_OFFSET,
            dy as f32 * HANGING_OFFSET,
            dz as f32 * HANGING_OFFSET,
        )
        * Matrix4::from_angle_y(Rad((180.0 - yrot).to_radians()))
        * Matrix4::from_angle_x(Rad(xrot.to_radians()))
}

/// Pose du modèle de bloc (`translate(-0.5, -0.5, -0.5)`).
fn frame_model_transform(position: [f32; 3], direction: Face) -> Matrix4<f32> {
    frame_render_transform(position, direction) * tr(-0.5, -0.5, -0.5)
}

/// Pose du tableau (`PaintingRenderer.render`) :
/// `T(position) · Ry(180-yRot) · scale(1/16)`.
pub fn painting_render_transform(position: [f32; 3], direction: Face) -> Matrix4<f32> {
    let yaw = direction_angles(direction).1;
    tr(position[0], position[1], position[2])
        * Matrix4::from_angle_y(Rad((180.0 - yaw).to_radians()))
        * Matrix4::from_scale(1.0 / 16.0)
}

// ── Primitives ──────────────────────────────────────────────────────────────

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

fn map_uv(rect: UvRect, u: f32, v: f32) -> [f32; 2] {
    [
        rect.u_min + u * (rect.u_max - rect.u_min),
        rect.v_min + v * (rect.v_max - rect.v_min),
    ]
}

#[allow(clippy::too_many_arguments)]
fn push_quad(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    transform: &Matrix4<f32>,
    tint: [f32; 4],
    light: [f32; 2],
) {
    let base = out.len() as u32;
    for i in 0..4 {
        out.push(BlockEntityVertex {
            position: transform_point(transform, corners[i]),
            uv: uvs[i],
            tint,
            light,
        });
    }
    idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Coins d'une face de boîte, dans l'ordre du dépliage Vanilla
/// (`push_box_face` de `block_entity`).
fn face_corners(face: Face, min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 4] {
    let (x0, y0, z0) = (min[0], min[1], min[2]);
    let (x1, y1, z1) = (max[0], max[1], max[2]);
    match face {
        Face::Down => [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        Face::Up => [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        Face::West => [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        Face::North => [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        Face::East => [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
        Face::South => [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
    }
}

/// UV d'une face : `side` = faces verticales (v1 en bas, v0 en haut),
/// sinon faces horizontales (dépliage à plat).
fn face_uvs(face: Face, rect: [f32; 4], atlas: UvRect, side: bool) -> [[f32; 2]; 4] {
    let [u0, u1, v0, v1] = [rect[0] / 16.0, rect[2] / 16.0, rect[1] / 16.0, rect[3] / 16.0];
    if side {
        [
            map_uv(atlas, u0, v1),
            map_uv(atlas, u1, v1),
            map_uv(atlas, u1, v0),
            map_uv(atlas, u0, v0),
        ]
    } else {
        [
            map_uv(atlas, u0, v0),
            map_uv(atlas, u1, v0),
            map_uv(atlas, u1, v1),
            map_uv(atlas, u0, v1),
        ]
    }
}

/// Émet une boîte du modèle de bloc avec les UV **exactes** du JSON
/// (`template_item_frame*.json`). `from`/`to` sont en texels (0..16).
#[allow(clippy::too_many_arguments)]
fn push_model_box(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    from: [f32; 3],
    to: [f32; 3],
    faces: &[(Face, [f32; 4])],
    atlas: UvRect,
    transform: &Matrix4<f32>,
    tint: [f32; 4],
    light: [f32; 2],
) {
    let min = [from[0] / 16.0, from[1] / 16.0, from[2] / 16.0];
    let max = [to[0] / 16.0, to[1] / 16.0, to[2] / 16.0];
    for &(face, rect) in faces {
        let side = !matches!(face, Face::Down | Face::Up);
        push_quad(
            out,
            idx,
            face_corners(face, min, max),
            face_uvs(face, rect, atlas, side),
            transform,
            tint,
            light,
        );
    }
}

// ── Cadres ──────────────────────────────────────────────────────────────────

/// Faces et UV du `template_item_frame.json` (cadre normal, 12×12).
const FRAME_BOXES: [([f32; 3], [f32; 3], &[(Face, [f32; 4])]); 5] = [
    // Dossier central.
    (
        [3.0, 3.0, 15.5],
        [13.0, 13.0, 16.0],
        &[
            (Face::North, [3.0, 3.0, 13.0, 13.0]),
            (Face::South, [3.0, 3.0, 13.0, 13.0]),
        ],
    ),
    // Barre basse.
    (
        [2.0, 2.0, 15.0],
        [14.0, 3.0, 16.0],
        &[
            (Face::Down, [2.0, 0.0, 14.0, 1.0]),
            (Face::Up, [2.0, 15.0, 14.0, 16.0]),
            (Face::North, [2.0, 13.0, 14.0, 14.0]),
            (Face::South, [2.0, 13.0, 14.0, 14.0]),
            (Face::West, [15.0, 13.0, 16.0, 14.0]),
            (Face::East, [0.0, 13.0, 1.0, 14.0]),
        ],
    ),
    // Barre haute.
    (
        [2.0, 13.0, 15.0],
        [14.0, 14.0, 16.0],
        &[
            (Face::Down, [2.0, 0.0, 14.0, 1.0]),
            (Face::Up, [2.0, 15.0, 14.0, 16.0]),
            (Face::North, [2.0, 2.0, 14.0, 3.0]),
            (Face::South, [2.0, 2.0, 14.0, 3.0]),
            (Face::West, [15.0, 2.0, 16.0, 3.0]),
            (Face::East, [0.0, 2.0, 1.0, 3.0]),
        ],
    ),
    // Montant gauche.
    (
        [2.0, 3.0, 15.0],
        [3.0, 13.0, 16.0],
        &[
            (Face::North, [13.0, 3.0, 14.0, 13.0]),
            (Face::South, [2.0, 3.0, 3.0, 13.0]),
            (Face::West, [15.0, 3.0, 16.0, 13.0]),
            (Face::East, [0.0, 3.0, 1.0, 13.0]),
        ],
    ),
    // Montant droit.
    (
        [13.0, 3.0, 15.0],
        [14.0, 13.0, 16.0],
        &[
            (Face::North, [2.0, 3.0, 3.0, 13.0]),
            (Face::South, [13.0, 3.0, 14.0, 13.0]),
            (Face::West, [15.0, 3.0, 16.0, 13.0]),
            (Face::East, [0.0, 3.0, 1.0, 13.0]),
        ],
    ),
];

/// Faces et UV du `template_item_frame_map.json` (cadre de carte, 16×16).
const MAP_FRAME_BOXES: [([f32; 3], [f32; 3], &[(Face, [f32; 4])]); 5] = [
    (
        [1.0, 1.0, 15.001],
        [15.0, 15.0, 16.0],
        &[
            (Face::North, [1.0, 1.0, 15.0, 15.0]),
            (Face::South, [1.0, 1.0, 15.0, 15.0]),
        ],
    ),
    (
        [0.0, 0.0, 15.001],
        [16.0, 1.0, 16.0],
        &[
            (Face::Down, [0.0, 0.0, 16.0, 1.0]),
            (Face::Up, [0.0, 15.0, 16.0, 16.0]),
            (Face::North, [0.0, 15.0, 16.0, 16.0]),
            (Face::South, [0.0, 15.0, 16.0, 16.0]),
            (Face::West, [15.0, 15.0, 16.0, 16.0]),
            (Face::East, [0.0, 15.0, 1.0, 16.0]),
        ],
    ),
    (
        [0.0, 15.0, 15.001],
        [16.0, 16.0, 16.0],
        &[
            (Face::Down, [0.0, 0.0, 16.0, 1.0]),
            (Face::Up, [0.0, 15.0, 16.0, 16.0]),
            (Face::North, [0.0, 0.0, 16.0, 1.0]),
            (Face::South, [0.0, 0.0, 16.0, 1.0]),
            (Face::West, [15.0, 0.0, 16.0, 1.0]),
            (Face::East, [0.0, 0.0, 1.0, 1.0]),
        ],
    ),
    (
        [0.0, 1.0, 15.001],
        [1.0, 15.0, 16.0],
        &[
            (Face::North, [15.0, 1.0, 16.0, 15.0]),
            (Face::South, [0.0, 1.0, 1.0, 15.0]),
            (Face::West, [15.0, 1.0, 16.0, 15.0]),
            (Face::East, [0.0, 1.0, 1.0, 15.0]),
        ],
    ),
    (
        [15.0, 1.0, 15.001],
        [16.0, 15.0, 16.0],
        &[
            (Face::North, [0.0, 1.0, 1.0, 15.0]),
            (Face::South, [15.0, 1.0, 16.0, 15.0]),
            (Face::West, [15.0, 1.0, 16.0, 15.0]),
            (Face::East, [0.0, 1.0, 1.0, 15.0]),
        ],
    ),
];

/// Lumière d'un cadre (`getBlockLightLevel` : minimum 5 pour un cadre glow).
fn frame_light(frame: &ItemFrameRenderData) -> [f32; 2] {
    let block = crate::world::chunk::light::block_light_of(frame.light).max(if frame.glow {
        GLOW_FRAME_BRIGHTNESS
    } else {
        0
    }) as f32;
    let sky = crate::world::chunk::light::sky_light_of(frame.light) as f32;
    [block, sky]
}

/// Première texture d'item présente dans l'atlas (icône d'atlas GUI).
fn item_atlas_entry(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    frame: &ItemFrameRenderData,
    uvs: &UvMap,
) -> Option<(String, [f32; 4])> {
    // `ItemFrameRenderer` rend l'item avec l'entité `ItemFrame` comme porteuse
    // (`ItemStack.getEntityRepresentation`) : une boussole/horloge pointe
    // depuis la position et le lacet du cadre, pas depuis le joueur.
    let yaw_deg = direction_angles(frame.direction).1;
    let entity_override = crate::render::item_properties::EntityOverride {
        position: [
            frame.position[0] as f64,
            frame.position[1] as f64,
            frame.position[2] as f64,
        ],
        yaw_deg,
        is_local_player: false,
    };
    crate::render::item_atlas::stack_icon_candidates_meta_ctx(
        stack,
        meta,
        Some(entity_override),
    )
    .into_iter()
    .find(|(key, _)| uvs.contains_key(key))
}

/// Repère du contenu de carte dans un cadre (`ItemFrameRenderer` pour une
/// carte) : `rotation % 4 · 90° + 180°`, échelle 1/128, translation −64/−64,
/// puis `translate(0, 0, −1)` du `MapRenderer`. Les sommets sont exprimés en
/// pixels de carte (`0..128`), comme `MapRenderer.MapInstance.draw`.
fn map_content_transform(frame: &ItemFrameRenderData) -> Matrix4<f32> {
    let angle_deg = (frame.rotation % 4) as f32 * 90.0 + 180.0;
    frame_render_transform(frame.position, frame.direction)
        * tr(0.0, 0.0, ITEM_DEPTH)
        * Matrix4::from_angle_z(Rad(angle_deg.to_radians()))
        * Matrix4::from_scale(1.0 / 128.0)
        * tr(-64.0, -64.0, 0.0)
}

/// Contenu d'une carte (`MapRenderer.render`) : un quad par plage horizontale
/// de pixels identiques (fusion run-length), teinté par `MapColor`, puis les
/// décorations (`MapItemDecorations`) depuis `map_icons.png`.
///
/// Le pixel `(x, y)` occupe `[x, x+1] × [y, y+1]` dans le repère carte ; le
/// `MapRenderer` dessine le quad `(0,128)…` avec `uv(0,1)…`, donc la ligne 0
/// de `colors` correspond au bord `y = 0` du repère (haut visuel après les
/// rotations du cadre).
fn push_map_content(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    frame: &ItemFrameRenderData,
    colors: &[u8],
    uvs: &UvMap,
) {
    use crate::world::map::{MapDecoration, MAP_SIZE};
    let white = crate::render::block_entity::resolve_uv(uvs, "minecraft_textures_misc_white");
    let uv = map_uv(white, 0.5, 0.5);
    let uvs4 = [uv; 4];
    let transform = map_content_transform(frame);
    let light = if frame.glow { FULLBRIGHT } else { frame_light(frame) };
    for y in 0..MAP_SIZE {
        let row = y * MAP_SIZE;
        let mut x = 0usize;
        while x < MAP_SIZE {
            let packed = colors[row + x];
            let mut end = x + 1;
            while end < MAP_SIZE && colors[row + end] == packed {
                end += 1;
            }
            let tint = crate::world::map::tint_from_packed_id(packed);
            if tint[3] > 0.0 {
                let (x0, x1) = (x as f32, end as f32);
                let (y0, y1) = (y as f32, (y + 1) as f32);
                push_quad(
                    out,
                    idx,
                    [[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]],
                    uvs4,
                    &transform,
                    tint,
                    light,
                );
            }
            x = end;
        }
    }
    // `MapRenderer` : `if (!renderOnFrame || decoration.renderOnFrame())`.
    let icons = crate::render::block_entity::resolve_uv(uvs, MAP_ICONS_TEXTURE);
    for decoration in &frame.map_decorations {
        if !decoration.kind.rendered_on_frame() {
            continue;
        }
        push_map_decoration(out, idx, decoration, &transform, icons, light);
    }
}

/// Une icône de décoration (`MapRenderer.MapInstance.draw`) : quad `−1..1`
/// tourné et placé par [`crate::world::map::decoration_icon_quad`], UV dans la
/// sous-région 16×16 de `map_icons.png`. `transform` est le repère carte du
/// cadre (échelle 1/128 incluse).
fn push_map_decoration(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    decoration: &crate::world::map::MapDecoration,
    transform: &Matrix4<f32>,
    icons: UvRect,
    light: [f32; 2],
) {
    let (corners, local_uvs) = crate::world::map::decoration_icon_quad(decoration);
    let uvs = local_uvs.map(|uv| map_uv(icons, uv[0], uv[1]));
    // Léger décalage vers la caméra pour que l'icône passe devant le contenu
    // (même profondeur que le `translate(0,0,-0.02)` de `MapRenderer`).
    let mut icon_transform = *transform;
    icon_transform = icon_transform * tr(0.0, 0.0, 0.5);
    push_quad(out, idx, corners, uvs, &icon_transform, WHITE, light);
}

/// Item d'un cadre : quad plat (modèle `item/generated` projeté), à l'échelle
/// 0.5 et tourné de `rotation · 45°` (`ItemFrameRenderer`).
fn push_frame_item(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    frame: &ItemFrameRenderData,
    uvs: &UvMap,
) {
    let Some(stack) = frame.item else {
        return;
    };
    if stack.is_empty() {
        return;
    }
    // `ItemFrameRenderer` + `MapRenderer` : contenu de la carte en quads.
    if let (true, Some(colors)) = (frame.map, frame.map_colors.as_deref()) {
        if colors.len() == crate::world::map::MAP_PIXELS {
            push_map_content(out, idx, frame, colors, uvs);
            return;
        }
    }
    let entry = if frame.map {
        frame
            .map_texture
            .as_ref()
            .map(|key| (key.clone(), WHITE))
            .or_else(|| {
                item_atlas_entry(stack, frame.item_meta.as_ref(), frame, uvs)
            })
    } else {
        item_atlas_entry(stack, frame.item_meta.as_ref(), frame, uvs)
    };
    let Some((key, tint)) = entry else {
        return;
    };
    let atlas = crate::render::block_entity::resolve_uv(uvs, &key);

    let base = frame_render_transform(frame.position, frame.direction);
    let (angle_deg, depth, scale) = if frame.map {
        // `getFramedMapId` : rotation % 4 × 2 pas + demi-tour, taille 1 bloc.
        (
            (frame.rotation % 4) as f32 * 90.0 + 180.0,
            ITEM_DEPTH,
            1.0,
        )
    } else {
        (frame.rotation as f32 * 45.0, ITEM_DEPTH, 0.5)
    };
    let transform = base
        * tr(0.0, 0.0, depth)
        * Matrix4::from_angle_z(Rad(angle_deg.to_radians()))
        * Matrix4::from_scale(scale);

    // Modèle `item/generated` : plan 1×1 centré, deux faces opposées.
    let s = 0.5;
    let light = if frame.glow { FULLBRIGHT } else { frame_light(frame) };
    let front_uvs = [
        map_uv(atlas, 0.0, 1.0),
        map_uv(atlas, 1.0, 1.0),
        map_uv(atlas, 1.0, 0.0),
        map_uv(atlas, 0.0, 0.0),
    ];
    let back_uvs = [
        map_uv(atlas, 1.0, 1.0),
        map_uv(atlas, 0.0, 1.0),
        map_uv(atlas, 0.0, 0.0),
        map_uv(atlas, 1.0, 0.0),
    ];
    push_quad(
        out,
        idx,
        [[-s, -s, 0.0], [s, -s, 0.0], [s, s, 0.0], [-s, s, 0.0]],
        front_uvs,
        &transform,
        tint,
        light,
    );
    push_quad(
        out,
        idx,
        [[s, s, 0.0], [-s, s, 0.0], [-s, -s, 0.0], [s, -s, 0.0]],
        back_uvs,
        &transform,
        tint,
        light,
    );
}

/// Reflet d'enchantement de l'item d'un cadre (`ItemRenderer.
/// getFoilBufferDirect` → `RenderType.glintDirect`). Mêmes positions/UV de
/// modèle que [`push_frame_item`] (profondeur `EQUAL`), texture
/// `misc/enchanted_glint_item.png` et échelle 8.0.
///
/// `ItemFrameRenderer` passe l'item non-carte à `ItemRenderer.renderStatic` :
/// une carte pleine suit `MapRenderer` et n'a **pas** de reflet.
fn push_frame_item_glint(
    mesh: &mut crate::render::entity::glint::GlintMesh,
    frame: &ItemFrameRenderData,
    uvs: &UvMap,
) {
    use crate::render::entity::glint::{GLINT_ATLAS_ID, GLINT_ITEM_TEXTURE, GLINT_SCALE_ITEM};
    if !frame.foil || frame.map {
        return;
    }
    let Some(stack) = frame.item else {
        return;
    };
    if stack.is_empty()
        || item_atlas_entry(stack, frame.item_meta.as_ref(), frame, uvs).is_none()
    {
        return;
    }
    let Some(glint) = uvs.get(GLINT_ITEM_TEXTURE).copied() else {
        return;
    };
    let layer = crate::world::mesher::greedy::register_atlas_layer(
        GLINT_ATLAS_ID,
        [glint.u_min, glint.v_min],
        [glint.u_max, glint.v_max],
    ) as u32;
    let transform = frame_render_transform(frame.position, frame.direction)
        * tr(0.0, 0.0, ITEM_DEPTH)
        * Matrix4::from_angle_z(Rad((frame.rotation as f32 * 45.0).to_radians()))
        * Matrix4::from_scale(0.5);
    let s = 0.5;
    let front_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let back_uvs = [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]];
    let front = [[-s, -s, 0.0], [s, -s, 0.0], [s, s, 0.0], [-s, s, 0.0]]
        .map(|p| transform_point(&transform, p));
    let back = [[s, s, 0.0], [-s, s, 0.0], [-s, -s, 0.0], [s, -s, 0.0]]
        .map(|p| transform_point(&transform, p));
    mesh.push_quad(front, front_uvs, layer, GLINT_SCALE_ITEM);
    mesh.push_quad(back, back_uvs, layer, GLINT_SCALE_ITEM);
}

/// Géométrie d'un cadre d'objet.
fn push_frame(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    frame: &ItemFrameRenderData,
    uvs: &UvMap,
) {
    let wood = crate::render::block_entity::resolve_uv(uvs, FRAME_WOOD_TEXTURE);
    let back = crate::render::block_entity::resolve_uv(
        uvs,
        if frame.glow {
            GLOW_FRAME_TEXTURE
        } else {
            FRAME_TEXTURE
        },
    );
    let light = frame_light(frame);
    let model = frame_model_transform(frame.position, frame.direction);
    let boxes: &[([f32; 3], [f32; 3], &[(Face, [f32; 4])])] = if frame.map {
        &MAP_FRAME_BOXES
    } else {
        &FRAME_BOXES
    };
    for (index, (from, to, faces)) in boxes.iter().enumerate() {
        // Le dossier porte la texture `#back`, les barres le bois `#wood`.
        // Dans les deux templates, la première boîte est le dossier.
        let atlas = if index == 0 { back } else { wood };
        push_model_box(
            out, idx, *from, *to, faces, atlas, &model, WHITE, light,
        );
    }

    push_frame_item(out, idx, frame, uvs);
}

// ── Tableaux ────────────────────────────────────────────────────────────────

/// Géométrie d'un tableau : face avant (texture de la variante), dossier et
/// tranches (`painting/back.png`), épaisseur 1/16 bloc. Le dossier et les
/// tranches sont répétés par cellule de 16 px comme
/// `PaintingRenderer.renderPainting` (`i = width/16`, `j = height/16`).
fn push_painting(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    painting: &PaintingRenderData,
    uvs: &UvMap,
) {
    let tex_key = variant_texture(&painting.variant);
    let front = crate::render::block_entity::resolve_uv(uvs, &tex_key);
    let back = crate::render::block_entity::resolve_uv(uvs, PAINTING_BACK_TEXTURE);
    let light = [
        crate::world::chunk::light::block_light_of(painting.light) as f32,
        crate::world::chunk::light::sky_light_of(painting.light) as f32,
    ];
    let transform = painting_render_transform(painting.position, painting.direction);
    let hw = painting.width as f32 / 2.0;
    let hh = painting.height as f32 / 2.0;

    // Face avant : la texture de la variante est déjà à la taille du tableau
    // (16 px par bloc), donc un seul quad 0..1 couvre exactement l'œuvre.
    // L'ordre des UV reproduit le miroir de `PaintingRenderer` vu de face.
    let front_uvs = [
        map_uv(front, 0.0, 1.0),
        map_uv(front, 1.0, 1.0),
        map_uv(front, 1.0, 0.0),
        map_uv(front, 0.0, 0.0),
    ];
    push_quad(
        out,
        idx,
        [
            [hw, -hh, -0.5],
            [-hw, -hh, -0.5],
            [-hw, hh, -0.5],
            [hw, hh, -0.5],
        ],
        front_uvs,
        &transform,
        WHITE,
        light,
    );

    // Dossier + tranches : 5 quads par cellule 16×16 (dos, haut, bas, gauche,
    // droite) avec la texture `back.png` répétée sur chaque cellule.
    let tiles_x = (painting.width / 16).max(1) as usize;
    let tiles_y = (painting.height / 16).max(1) as usize;
    let back_uvs = [
        map_uv(back, 1.0, 1.0),
        map_uv(back, 0.0, 1.0),
        map_uv(back, 0.0, 0.0),
        map_uv(back, 1.0, 0.0),
    ];
    let edge_uvs = [
        map_uv(back, 0.0, 0.0),
        map_uv(back, 1.0, 0.0),
        map_uv(back, 1.0, 1.0),
        map_uv(back, 0.0, 1.0),
    ];
    for k in 0..tiles_x {
        for l in 0..tiles_y {
            let x0 = -hw + k as f32 * 16.0;
            let x1 = x0 + 16.0;
            let y0 = -hh + l as f32 * 16.0;
            let y1 = y0 + 16.0;
            // Dos (normale locale +Z).
            push_quad(
                out,
                idx,
                [
                    [x1, y1, 0.5],
                    [x0, y1, 0.5],
                    [x0, y0, 0.5],
                    [x1, y0, 0.5],
                ],
                back_uvs,
                &transform,
                WHITE,
                light,
            );
            // Haut.
            push_quad(
                out,
                idx,
                [
                    [x1, y1, -0.5],
                    [x0, y1, -0.5],
                    [x0, y1, 0.5],
                    [x1, y1, 0.5],
                ],
                edge_uvs,
                &transform,
                WHITE,
                light,
            );
            // Bas.
            push_quad(
                out,
                idx,
                [
                    [x1, y0, 0.5],
                    [x0, y0, 0.5],
                    [x0, y0, -0.5],
                    [x1, y0, -0.5],
                ],
                edge_uvs,
                &transform,
                WHITE,
                light,
            );
            // Bord gauche (x0).
            push_quad(
                out,
                idx,
                [
                    [x0, y0, -0.5],
                    [x0, y1, -0.5],
                    [x0, y1, 0.5],
                    [x0, y0, 0.5],
                ],
                edge_uvs,
                &transform,
                WHITE,
                light,
            );
            // Bord droit (x1).
            push_quad(
                out,
                idx,
                [
                    [x1, y1, -0.5],
                    [x1, y0, -0.5],
                    [x1, y0, 0.5],
                    [x1, y1, 0.5],
                ],
                edge_uvs,
                &transform,
                WHITE,
                light,
            );
        }
    }
}

// ── Cristal de l'End ────────────────────────────────────────────────────────

/// `EndCrystalRenderer.getY` : `f1 = sin((time + partial) × 0.2)/2 + 0.5`,
/// `(f1² + f1) × 0.4 − 1.4`.
pub fn end_crystal_y(time: f32) -> f32 {
    let mut f = (time * 0.2).sin() / 2.0 + 0.5;
    f = (f * f + f) * 0.4;
    f - 1.4
}

/// Boîte texturée centrée, tournée par `rotation` (`glass`/`cube`/`base` du
/// modèle `EndCrystalRenderer.createBodyLayer`).
#[allow(clippy::too_many_arguments)]
fn push_crystal_box(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    center: [f32; 3],
    size: [f32; 3],
    rotation: &Matrix4<f32>,
    rect: [f32; 4],
    atlas: UvRect,
    tint: [f32; 4],
    light: [f32; 2],
) {
    let min = [-size[0] * 0.5, -size[1] * 0.5, -size[2] * 0.5];
    let max = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
    for face in Face::ALL {
        let side = !matches!(face, Face::Down | Face::Up);
        let corners = face_corners(face, min, max);
        let corners = corners.map(|p| {
            let r = rotation.transform_point(Point3::new(p[0], p[1], p[2]));
            [r.x + center[0], r.y + center[1], r.z + center[2]]
        });
        push_quad(
            out,
            idx,
            corners,
            face_uvs(face, rect, atlas, side),
            &Matrix4::from_scale(1.0),
            tint,
            light,
        );
    }
}

/// `EnderDragonRenderer.renderCrystalBeams` : tube à 8 pans du cristal vers la
/// cible (rayon 0.75 → 0.15, UV défilants `time × 0.01`).
#[allow(clippy::too_many_arguments)]
fn push_crystal_beam(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    start: [f32; 3],
    end: [f32; 3],
    time: f32,
    atlas: UvRect,
    light: [f32; 2],
) {
    let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1.0e-3 {
        return;
    }
    let dir = [d[0] / len, d[1] / len, d[2] / len];
    let up = if dir[1].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = [
        dir[1] * up[2] - dir[2] * up[1],
        dir[2] * up[0] - dir[0] * up[2],
        dir[0] * up[1] - dir[1] * up[0],
    ];
    let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt().max(1.0e-6);
    let u = [u[0] / ul, u[1] / ul, u[2] / ul];
    let v = [
        dir[1] * u[2] - dir[2] * u[1],
        dir[2] * u[0] - dir[0] * u[2],
        dir[0] * u[1] - dir[1] * u[0],
    ];
    let v0 = -time * 0.01;
    let v1 = len / 32.0 - time * 0.01;
    let mut prev = 0.0f32;
    for j in 1..=8 {
        let a = j as f32 * std::f32::consts::TAU / 8.0;
        let (s, c) = a.sin_cos();
        let ru = [u[0] * c + v[0] * s, u[1] * c + v[1] * s, u[2] * c + v[2] * s];
        let (sp, cp) = prev.sin_cos();
        let rp = [u[0] * cp + v[0] * sp, u[1] * cp + v[1] * sp, u[2] * cp + v[2] * sp];
        let base = out.len() as u32;
        // Anneau large au cristal, fin au portail (`f4 × 0.2 .. f4`).
        let start_outer = [start[0] + rp[0] * 0.75, start[1] + rp[1] * 0.75, start[2] + rp[2] * 0.75];
        let start_next = [start[0] + ru[0] * 0.75, start[1] + ru[1] * 0.75, start[2] + ru[2] * 0.75];
        let end_outer = [end[0] + rp[0] * 0.15, end[1] + rp[1] * 0.15, end[2] + rp[2] * 0.15];
        let end_next = [end[0] + ru[0] * 0.15, end[1] + ru[1] * 0.15, end[2] + ru[2] * 0.15];
        let u0 = (j - 1) as f32 / 8.0;
        let u1 = j as f32 / 8.0;
        let verts = [
            (end_outer, map_uv(atlas, u0, v0), [0.0, 0.0, 0.0, 1.0]),
            (start_outer, map_uv(atlas, u0, v1), WHITE),
            (start_next, map_uv(atlas, u1, v1), WHITE),
            (end_next, map_uv(atlas, u1, v0), [0.0, 0.0, 0.0, 1.0]),
        ];
        for (position, uv, tint) in verts {
            out.push(BlockEntityVertex {
                position,
                uv,
                tint,
                light,
            });
        }
        idx.extend_from_slice(&[
            base,
            base + 1,
            base + 2,
            base,
            base + 2,
            base + 3,
        ]);
        prev = a;
    }
}

fn push_end_crystal(
    out: &mut Vec<BlockEntityVertex>,
    idx: &mut Vec<u32>,
    crystal: &EndCrystalRenderData,
    uvs: &UvMap,
    time: f32,
) {
    let Some(atlas) = uvs.get(END_CRYSTAL_TEXTURE).copied() else {
        return;
    };
    let light = [
        ((crystal.light >> 4) & 0x0F) as f32,
        (crystal.light & 0x0F) as f32,
    ];
    let bob = end_crystal_y(crystal.time as f32 + time);
    // Pose Java : `scale(2) · T(0,-0.5,0) · T(0,1.5+f/2,0)` → centre des
    // cubes de verre à `position + (0, 2+f, 0)`.
    let center_y = crystal.position[1] + 2.0 + bob;
    let angle = ((crystal.time as f32 + time) * 3.0).to_radians();
    const SIN_45: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let yaw = Matrix4::from_angle_y(Rad(angle));
    let tilt = Matrix4::from(Quaternion::from_axis_angle(
        Vector3::new(SIN_45, 0.0, SIN_45),
        Rad(std::f32::consts::FRAC_PI_3),
    ));
    // Rotations cumulées de `EndCrystalRenderer.render` (échelle uniforme
    // commutant avec les rotations) :
    //   verre 1 = Ry(f1)·Q ; verre 2 = Ry(f1)·Q·Q·Ry(f1) ;
    //   cube    = verre 2 · Q · Ry(f1).
    let glass1 = yaw * tilt;
    let glass2 = glass1 * tilt * yaw;
    let cube = glass2 * tilt * yaw;
    // `scale(2)` puis `translate(0, -0.5, 0)` : base 12×4×12 px, centre à
    // `position + (0, -0.75, 0)` (boîte 1.5 × 0.5 × 1.5).
    if crystal.show_bottom {
        push_crystal_box(
            out,
            idx,
            [crystal.position[0], crystal.position[1] - 0.75, crystal.position[2]],
            [1.5, 0.5, 1.5],
            &Matrix4::from_scale(1.0),
            [0.0, 16.0, 12.0, 20.0],
            atlas,
            WHITE,
            light,
        );
    }
    // Deux cubes de verre (8³ px × 2 = 1 bloc) et le cube intérieur
    // (8 px × 2 × 0.875² = 0.765625).
    push_crystal_box(
        out,
        idx,
        [crystal.position[0], center_y, crystal.position[2]],
        [1.0, 1.0, 1.0],
        &glass1,
        [0.0, 0.0, 8.0, 8.0],
        atlas,
        WHITE,
        light,
    );
    push_crystal_box(
        out,
        idx,
        [crystal.position[0], center_y, crystal.position[2]],
        [0.875, 0.875, 0.875],
        &glass2,
        [0.0, 0.0, 8.0, 8.0],
        atlas,
        WHITE,
        light,
    );
    push_crystal_box(
        out,
        idx,
        [crystal.position[0], center_y, crystal.position[2]],
        [0.765_625, 0.765_625, 0.765_625],
        &cube,
        [32.0, 0.0, 40.0, 8.0],
        atlas,
        WHITE,
        light,
    );
    if let Some(target) = crystal.beam_target {
        if let Some(beam) = uvs.get(END_CRYSTAL_BEAM_TEXTURE).copied() {
            push_crystal_beam(
                out,
                idx,
                [crystal.position[0], center_y, crystal.position[2]],
                target,
                crystal.time as f32 + time,
                beam,
                light,
            );
        }
    }
}

// ── Entrée publique ─────────────────────────────────────────────────────────

/// Géométrie de toutes les entités décoratives (pure, testable sans GPU).
pub fn build_decoration_vertices(
    decorations: &[DecorationRenderData],
    uvs: &UvMap,
    time: f32,
) -> (Vec<BlockEntityVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    build_decoration_vertices_into(decorations, uvs, time, &mut vertices, &mut indices);
    (vertices, indices)
}

/// Variante de [`build_decoration_vertices`] qui vide puis remplit des tampons
/// réutilisés : aucune allocation par entité décorative ni par frame quand la
/// capacité est déjà suffisante (même patron que `build_block_entity_mesh_into`).
pub fn build_decoration_vertices_into(
    decorations: &[DecorationRenderData],
    uvs: &UvMap,
    time: f32,
    vertices: &mut Vec<BlockEntityVertex>,
    indices: &mut Vec<u32>,
) {
    vertices.clear();
    indices.clear();
    for decoration in decorations {
        decoration_vertices_into(decoration, uvs, time, vertices, indices);
    }
}

/// Reflet d'enchantement des items de cadres (`ItemFrameRenderData.foil`),
/// dans le même repère monde que [`build_decoration_vertices`]. Seuls les
/// cadres non-cartes dont la pile `hasFoil()` produisent de la géométrie.
pub fn build_decoration_glint(
    decorations: &[DecorationRenderData],
    uvs: &UvMap,
) -> crate::render::entity::glint::GlintMesh {
    let mut mesh = crate::render::entity::glint::GlintMesh::default();
    build_decoration_glint_into(decorations, uvs, &mut mesh);
    mesh
}

/// Variante de [`build_decoration_glint`] qui réutilise un `GlintMesh` existant
/// (tampons vidés sans libérer leur capacité).
pub fn build_decoration_glint_into(
    decorations: &[DecorationRenderData],
    uvs: &UvMap,
    mesh: &mut crate::render::entity::glint::GlintMesh,
) {
    mesh.vertices.clear();
    mesh.indices.clear();
    for decoration in decorations {
        if let DecorationRenderData::Frame(frame) = decoration {
            push_frame_item_glint(mesh, frame, uvs);
        }
    }
}

/// Géométrie d'une entité décorative (horloge fixe pour les tests).
pub fn decoration_vertices(
    decoration: &DecorationRenderData,
    uvs: &UvMap,
) -> (Vec<BlockEntityVertex>, Vec<u32>) {
    decoration_vertices_at(decoration, uvs, 0.0)
}

/// Géométrie d'une entité décorative avec l'horloge de rendu.
pub fn decoration_vertices_at(
    decoration: &DecorationRenderData,
    uvs: &UvMap,
    time: f32,
) -> (Vec<BlockEntityVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    decoration_vertices_into(decoration, uvs, time, &mut vertices, &mut indices);
    (vertices, indices)
}

/// Ajoute la géométrie d'une décoration à des tampons existants (les indices
/// locaux sont décalés de la base courante, aucune allocation temporaire).
pub fn decoration_vertices_into(
    decoration: &DecorationRenderData,
    uvs: &UvMap,
    time: f32,
    vertices: &mut Vec<BlockEntityVertex>,
    indices: &mut Vec<u32>,
) {
    let vertex_base = vertices.len() as u32;
    let index_start = indices.len();
    match decoration {
        DecorationRenderData::Frame(frame) => push_frame(vertices, indices, frame, uvs),
        DecorationRenderData::Painting(painting) => {
            push_painting(vertices, indices, painting, uvs)
        }
        DecorationRenderData::EndCrystal(crystal) => {
            push_end_crystal(vertices, indices, crystal, uvs, time)
        }
        DecorationRenderData::EndCrystalBeam(beam) => {
            if let Some(atlas) = uvs.get(END_CRYSTAL_BEAM_TEXTURE).copied() {
                let light = [
                    ((beam.light >> 4) & 0x0F) as f32,
                    (beam.light & 0x0F) as f32,
                ];
                push_crystal_beam(
                    vertices,
                    indices,
                    beam.start,
                    beam.end,
                    beam.time + time,
                    atlas,
                    light,
                );
            }
        }
    }
    for index in &mut indices[index_start..] {
        *index += vertex_base;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::atlas_dynamic::UvRect;
    use crate::world::chunk::Face;

    fn uv_map() -> UvMap {
        let mut uvs = UvMap::default();
        for (index, key) in [
            FRAME_TEXTURE,
            GLOW_FRAME_TEXTURE,
            FRAME_WOOD_TEXTURE,
            PAINTING_BACK_TEXTURE,
            MAP_ICONS_TEXTURE,
            END_CRYSTAL_TEXTURE,
            END_CRYSTAL_BEAM_TEXTURE,
            crate::render::entity::glint::GLINT_ITEM_TEXTURE,
            "minecraft_textures_painting_kebab",
            "minecraft_textures_painting_donkey_kong",
        ]
        .iter()
        .enumerate()
        {
            let x = index as u32 * 16;
            uvs.insert(
                key.to_string(),
                UvRect::new(x, 0, 16, 16, 4096, 4096),
            );
        }
        uvs.insert(
            "minecraft_textures_item_diamond".to_string(),
            UvRect::new(0, 16, 16, 16, 4096, 4096),
        );
        uvs
    }

    fn frame(direction: Face, map: bool, glow: bool) -> ItemFrameRenderData {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        ItemFrameRenderData {
            position: frame_entity_position([0, 64, 0], direction),
            direction,
            rotation: 3,
            item: Some(ItemStack {
                id: crate::minecraft_data::item_id_by_name("diamond").unwrap_or(1) as u16,
                count: 1,
                item: true,
                ..Default::default()
            }),
            item_meta: None,
            foil: false,
            glow,
            map,
            map_texture: None,
            map_colors: None,
            map_decorations: Vec::new(),
            light: 0b1111_0000,
        }
    }

    fn bounds(vertices: &[BlockEntityVertex], axis: usize) -> (f32, f32) {
        vertices.iter().fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(min, max), vertex| {
                (
                    min.min(vertex.position[axis]),
                    max.max(vertex.position[axis]),
                )
            },
        )
    }

    /// Le modèle du cadre tient dans la cellule du bloc pour les 6 directions
    /// (les 5 boîtes du JSON, sans débordement de transformation).
    #[test]
    fn cadre_oriente_sur_les_six_faces() {
        for direction in Face::ALL {
            let data = DecorationRenderData::Frame(frame(direction, false, false));
            let (vertices, indices) =
                build_decoration_vertices(&[data], &uv_map(), 0.0);
            assert_eq!(indices.len(), vertices.len() / 4 * 6);
            for axis in 0..3 {
                let (min, max) = bounds(&vertices, axis);
                let base = [0.0, 64.0, 0.0][axis];
                assert!(
                    min >= base - 0.001 && max <= base + 1.001,
                    "{direction:?} axe {axis}: [{min}, {max}] hors du bloc"
                );
            }
            assert_eq!(vertices.len() % 4, 0);
        }
    }

    /// Cadre de carte : modèle 16×16 (5 boîtes, 16 faces) au lieu de 12×12
    /// (5 boîtes, 14 faces), et item à l'échelle 1 bloc.
    #[test]
    fn cadre_carte_et_cadre_normal_ont_des_modeles_distincts() {
        let uvs = uv_map();
        let normal = decoration_vertices(
            &DecorationRenderData::Frame(frame(Face::South, false, false)),
            &uvs,
        )
        .0;
        let map = decoration_vertices(
            &DecorationRenderData::Frame(frame(Face::South, true, false)),
            &uvs,
        )
        .0;
        // 22 faces de modèle (2 dossier + 6 + 6 + 4 + 4) + 2 quads d'item.
        assert_eq!(normal.len(), 24 * 4);
        assert_eq!(map.len(), 24 * 4);
        let (nx0, nx1) = bounds(&normal, 0);
        let (mx0, mx1) = bounds(&map, 0);
        assert!((mx1 - mx0) > (nx1 - nx0), "la carte occupe 16 px de large");
        assert!((nx1 - nx0 - 0.75).abs() < 0.01, "cadre normal = 12/16");
        assert!((mx1 - mx0 - 1.0).abs() < 0.01, "cadre de carte = 16/16");
    }

    /// Reflet d'enchantement de l'item d'un cadre : émis seulement si
    /// `hasFoil()` (et jamais pour une carte), avec la géométrie exacte de
    /// l'item et l'échelle de la texture `enchanted_glint_item.png`.
    #[test]
    fn reflet_item_de_cadre_uniquement_si_foil() {
        use crate::render::entity::glint::GLINT_SCALE_ITEM;
        let uvs = uv_map();
        let plain = DecorationRenderData::Frame(frame(Face::South, false, false));
        assert!(build_decoration_glint(&[plain], &uvs).is_empty());

        let mut enchanted_frame = frame(Face::South, false, false);
        enchanted_frame.foil = true;
        let enchanted = DecorationRenderData::Frame(enchanted_frame);
        let mesh = build_decoration_glint(&[enchanted.clone()], &uvs);
        // Deux quads (face avant + dos) de l'item `item/generated`.
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
        let layer = mesh.vertices[0].layer;
        assert!(mesh
            .vertices
            .iter()
            .all(|v| v.scale == GLINT_SCALE_ITEM && v.layer == layer));
        // Mêmes positions que l'item rendu (profondeur `EQUAL`).
        let vertices = decoration_vertices(&enchanted, &uvs).0;
        let item_vertices = &vertices[22 * 4..24 * 4];
        assert_eq!(mesh.vertices.len(), item_vertices.len());
        for (glint, item) in mesh.vertices.iter().zip(item_vertices) {
            assert_eq!(glint.position, item.position);
        }
        // Une carte pleine (`MapRenderer`) n'a pas de reflet.
        let mut map_frame = frame(Face::South, true, false);
        map_frame.foil = true;
        assert!(build_decoration_glint(&[DecorationRenderData::Frame(map_frame)], &uvs).is_empty());
    }

    /// Contenu de carte : `colors` rendu en quads teintés (une plage par
    /// couleur contiguë), sans passer par l'icône `filled_map`.
    #[test]
    fn contenu_de_carte_en_quads() {
        let uvs = uv_map();
        let mut data = frame(Face::South, true, false);
        data.item = Some(ItemStack {
            id: crate::minecraft_data::item_id_by_name("filled_map").unwrap_or(1) as u16,
            count: 1,
            item: true,
            ..Default::default()
        });
        let mut colors = vec![0u8; crate::world::map::MAP_PIXELS];
        for x in 0..crate::world::map::MAP_SIZE {
            colors[x] = crate::world::map::packed_id(11, crate::world::map::Brightness::Normal);
            colors[crate::world::map::MAP_SIZE + x] =
                crate::world::map::packed_id(12, crate::world::map::Brightness::Normal);
        }
        data.map_colors = Some(colors);
        let vertices = decoration_vertices(&DecorationRenderData::Frame(data), &uvs).0;
        // 22 faces de cadre + 2 plages (une par ligne colorée).
        assert_eq!(vertices.len(), 24 * 4);
        let tint = vertices[22 * 4 + 0].tint;
        // 0x70 * 220 / 255 = 0x60 (MapColor.calculateRGBColor).
        assert!((tint[0] - 0x60 as f32 / 255.0).abs() < 1e-4, "tint STONE");
        assert!((tint[2] - 0x60 as f32 / 255.0).abs() < 1e-4);
        let tint2 = vertices[23 * 4 + 0].tint;
        assert!(tint2[2] > tint2[0], "WATER est bleu (B > R en ABGR)");
    }

    /// Décorations de carte : icônes `map_icons.png` dans les cadres,
    /// filtrées par `renderOnFrame`, UV 16×16 et rotation 0..15.
    #[test]
    fn decorations_de_carte_dans_les_cadres() {
        use crate::world::map::{MapDecoration, MapDecorationType, MAP_PIXELS};
        let uvs = uv_map();
        let mut data = frame(Face::South, true, false);
        data.item = Some(ItemStack {
            id: crate::minecraft_data::item_id_by_name("filled_map").unwrap_or(1) as u16,
            count: 1,
            item: true,
            ..Default::default()
        });
        data.map_colors = Some(vec![0; MAP_PIXELS]);
        data.map_decorations = vec![
            MapDecoration {
                kind: MapDecorationType::Player,
                x: 0,
                y: 0,
                rot: 0,
                name: None,
            },
            // `TargetX` n'est pas rendu sur un cadre.
            MapDecoration {
                kind: MapDecorationType::TargetX,
                x: 10,
                y: 10,
                rot: 0,
                name: None,
            },
            MapDecoration {
                kind: MapDecorationType::Frame,
                x: 32,
                y: -32,
                rot: 8,
                name: None,
            },
        ];
        let vertices = decoration_vertices(&DecorationRenderData::Frame(data.clone()), &uvs).0;
        // 22 faces de cadre + 2 icônes (TARGET_X, Frame) × 1 quad.
        assert_eq!(vertices.len(), (22 + 2) * 4);
        let icons = uvs[MAP_ICONS_TEXTURE];
        let du = (icons.u_max - icons.u_min) / 16.0;
        // `PLAYER` n'est pas rendu sur un cadre (`isRenderedOnFrame`) : la
        // première icône est `TARGET_X` (icône 4, colonne 4 ligne 0).
        let target = &vertices[22 * 4];
        assert!((target.uv[0] - (icons.u_min + 4.0 * du)).abs() < 1e-5);
        assert!((target.uv[1] - icons.v_min).abs() < 1e-5);
        // Cadre = icône 1, colonne 1 ligne 0.
        let frame_icon = &vertices[23 * 4];
        assert!((frame_icon.uv[0] - (icons.u_min + du)).abs() < 1e-5);
        assert!((frame_icon.uv[1] - icons.v_min).abs() < 1e-5);

        // Rotation de la décoration : positions différentes à 0 et 8 (180°).
        let mut rotated = data.clone();
        rotated.map_decorations = vec![MapDecoration {
            kind: MapDecorationType::TargetX,
            x: 0,
            y: 0,
            rot: 8,
            name: None,
        }];
        let rot_vertices =
            decoration_vertices(&DecorationRenderData::Frame(rotated), &uvs).0;
        let a = vertices[22 * 4].position;
        let b = rot_vertices[22 * 4].position;
        assert!((a[0] - b[0]).abs() > 1e-3 || (a[1] - b[1]).abs() > 1e-3);
        // Déterminisme.
        let again = decoration_vertices(&DecorationRenderData::Frame(data), &uvs).0;
        assert_eq!(vertices, again);
    }

    /// Variante luminescente : lumière de bloc minimale 5, item en plein jour ;
    /// le dos utilise `glow_item_frame.png`.
    #[test]
    fn variante_luminescente_pleine_luminosite() {
        let uvs = uv_map();
        let normal = decoration_vertices(
            &DecorationRenderData::Frame(frame(Face::South, false, false)),
            &uvs,
        )
        .0;
        let glow = decoration_vertices(
            &DecorationRenderData::Frame(frame(Face::South, false, true)),
            &uvs,
        )
        .0;
        assert!(normal.iter().all(|v| v.light[0] == 0.0));
        assert!(glow
            .iter()
            .any(|v| v.light == [GLOW_FRAME_BRIGHTNESS as f32, 15.0]));
        assert!(glow.iter().any(|v| v.light == FULLBRIGHT));
    }

    /// Tableau 4×3 blocs : dimensions monde = pixels / 16, texture de la
    /// variante, épaisseur 1/16 et uv dans la région de la variante.
    #[test]
    fn tableau_taille_et_uv_de_la_variante() {
        let (width, height) = variant_pixels("donkey_kong").unwrap();
        assert_eq!((width, height), (64, 48));
        let painting = PaintingRenderData {
            position: painting_entity_position([0, 64, 0], Face::South, 64, 48),
            direction: Face::South,
            variant: "donkey_kong".to_string(),
            width,
            height,
            light: 0b1111_0000,
        };
        let (vertices, indices) = decoration_vertices(
            &DecorationRenderData::Painting(painting),
            &uv_map(),
        );
        assert_eq!(vertices.len(), 244, "1 face + 12 cellules × 5 quads");
        assert_eq!(indices.len(), 366);
        let (x0, x1) = bounds(&vertices, 0);
        let (y0, y1) = bounds(&vertices, 1);
        let (z0, z1) = bounds(&vertices, 2);
        assert!((x1 - x0 - 4.0).abs() < 0.001, "largeur 64/16");
        assert!((y1 - y0 - 3.0).abs() < 0.001, "hauteur 48/16");
        assert!((z1 - z0 - 0.0625).abs() < 0.001, "épaisseur 1/16");
        // UV de la texture de la variante (région d'atlas) et du dos.
        let variant = uv_map()["minecraft_textures_painting_donkey_kong"];
        let back = uv_map()[PAINTING_BACK_TEXTURE];
        for vertex in &vertices {
            assert!(
                (vertex.uv[0] >= variant.u_min && vertex.uv[0] <= variant.u_max)
                    || (vertex.uv[0] >= back.u_min && vertex.uv[0] <= back.u_max)
            );
        }
    }

    /// Chaque variante 1.20.1 a une taille connue et un PNG de mêmes
    /// dimensions (16 px par bloc) : aucune valeur inventée.
    #[test]
    fn variantes_correspondent_aux_png() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/minecraft/textures/painting");
        for name in VARIANTS {
            if name == "back" {
                continue;
            }
            let expected = variant_pixels(name).unwrap_or_else(|| panic!("{name} absente"));
            let path = root.join(format!("{name}.png"));
            let (w, h) = image::image_dimensions(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!((w as u16, h as u16), expected, "{name}");
        }
    }

    /// `HangingEntity.recalculateBoundingBox` : une dimension paire décale le
    /// centre d'un demi-bloc (largeur le long de la direction antihoraire,
    /// hauteur vers le haut).
    #[test]
    fn position_tableau_dimensions_paires() {
        let pos = painting_entity_position([0, 64, 0], Face::South, 64, 32);
        assert_eq!(pos, [1.0, 65.0, 0.03125]);
        let odd = painting_entity_position([0, 64, 0], Face::South, 16, 48);
        assert_eq!(odd, [0.5, 64.5, 0.03125]);
    }

    /// Déterminisme : deux constructions identiques donnent exactement les
    /// mêmes sommets et indices (aucun état/cache global).
    #[test]
    fn construction_deterministe() {
        let decorations = vec![
            DecorationRenderData::Frame(frame(Face::East, false, true)),
            DecorationRenderData::Painting(PaintingRenderData {
                position: painting_entity_position([3, 70, -2], Face::West, 16, 16),
                direction: Face::West,
                variant: "kebab".to_string(),
                width: 16,
                height: 16,
                light: 0b0101_0101,
            }),
        ];
        let uvs = uv_map();
        let first = build_decoration_vertices(&decorations, &uvs, 1.25);
        let second = build_decoration_vertices(&decorations, &uvs, 1.25);
        assert_eq!(first, second);
    }

    /// Orientation : la face avant est tournée vers la direction de l'entité.
    /// On projette le centre du cadre sur la normale et on vérifie qu'il est
    /// du côté extérieur du bloc pour les 4 directions horizontales.
    #[test]
    fn face_avant_vers_la_direction() {
        let uvs = uv_map();
        for direction in [Face::North, Face::South, Face::West, Face::East] {
            let data = DecorationRenderData::Frame(frame(direction, false, false));
            let (vertices, _) = build_decoration_vertices(&[data], &uvs, 0.0);
            let (dx, dy, dz) = direction.normal();
            let n = [dx as f32, dy as f32, dz as f32];
            // Plan moyen du dossier = toutes les positions projetées.
            let projections: Vec<f32> = vertices
                .iter()
                .map(|v| {
                    v.position[0] * n[0] + v.position[1] * n[1] + v.position[2] * n[2]
                })
                .collect();
            let center = projections.iter().sum::<f32>() / projections.len() as f32;
            // Le bloc [0,64,0] a son centre à 0.5 ; la face d'accroche est à
            // ±0.03125 autour du bord et l'item est devant (+0.4375).
            let block_center = 0.5 * (n[0] + n[2]);
            assert!(
                (center - block_center).abs() < 0.5,
                "{direction:?}: centre projeté {center} vs bloc {block_center}"
            );
        }
    }

    // ── Cristal de l'End (`EndCrystalRenderer`) ─────────────────────────

    fn crystal(beam: bool) -> DecorationRenderData {
        DecorationRenderData::EndCrystal(EndCrystalRenderData {
            position: [0.5, 80.0, 0.5],
            beam_target: beam.then_some([0.5, 128.5, 0.5]),
            show_bottom: true,
            time: 0,
            light: 0xFF,
        })
    }

    #[test]
    fn end_crystal_geometry_and_beam() {
        let uvs = uv_map();
        let (vertices, indices) = decoration_vertices(&crystal(false), &uvs);
        // Base + deux verres + cube : 4 boîtes × 6 faces × 4 sommets.
        assert_eq!(vertices.len(), 96);
        assert_eq!(indices.len(), 96 / 4 * 6);
        let (min_y, max_y) = bounds(&vertices, 1);
        assert!(min_y < 80.0 && max_y > 80.0, "base sous l'entité");
        // `scale(2) · T(0,-0.5,0)` : base de y 0..4 px → −1..−0.5.
        assert!((min_y - 79.0).abs() < 1.0e-4, "base à −1.0 : {min_y}");

        let (vertices, indices) = decoration_vertices(&crystal(true), &uvs);
        // 8 pans de faisceau : 8 × 4 sommets et 8 × 6 indices.
        assert_eq!(vertices.len(), 96 + 32);
        assert_eq!(indices.len(), 144 + 48);
        let (min_y, max_y) = bounds(&vertices, 1);
        assert!(max_y >= 128.0, "le faisceau atteint la cible : {max_y}");
        assert!(min_y <= 80.0);

        // Faisceau dragon → cristal (`EnderDragonRenderer.nearestCrystal`).
        let beam = DecorationRenderData::EndCrystalBeam(EndCrystalBeamRenderData {
            start: [0.0, 100.0, 0.0],
            end: [40.0, 80.0, 0.0],
            time: 3.0,
            light: 0xFF,
        });
        let (vertices, indices) = decoration_vertices(&beam, &uvs);
        assert_eq!(vertices.len(), 32);
        assert_eq!(indices.len(), 48);
        let (min_x, max_x) = bounds(&vertices, 0);
        assert!(min_x <= 0.0 && max_x >= 40.0, "rayon de 0 → 40");
    }

    /// Les variantes `_into` produisent exactement les mêmes sommets/indices
    /// que les builders historiques et conservent leurs capacités.
    #[test]
    fn decoration_into_equivaut_aux_builders_et_reutilise_les_tampons() {
        let uvs = uv_map();
        let mut foil = frame(Face::North, false, false);
        foil.foil = true;
        let decorations = vec![
            DecorationRenderData::Frame(frame(Face::South, false, false)),
            DecorationRenderData::Frame(foil),
            DecorationRenderData::Painting(PaintingRenderData {
                position: [0.5, 64.5, 0.5],
                direction: Face::North,
                variant: "kebab".to_string(),
                width: 16,
                height: 16,
                light: 0xFF,
            }),
            crystal(true),
        ];
        let expected = build_decoration_vertices(&decorations, &uvs, 1.5);
        let expected_glint = build_decoration_glint(&decorations, &uvs);

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut glint = crate::render::entity::glint::GlintMesh::default();
        build_decoration_vertices_into(
            &decorations,
            &uvs,
            1.5,
            &mut vertices,
            &mut indices,
        );
        build_decoration_glint_into(&decorations, &uvs, &mut glint);
        assert_eq!(vertices, expected.0);
        assert_eq!(indices, expected.1);
        assert_eq!(glint.vertices, expected_glint.vertices);
        assert_eq!(glint.indices, expected_glint.indices);
        assert!(!glint.vertices.is_empty(), "cadre avec foil : reflet produit");

        let caps = (vertices.capacity(), indices.capacity(), glint.vertices.capacity(), glint.indices.capacity());
        build_decoration_vertices_into(
            &decorations[..1],
            &uvs,
            2.0,
            &mut vertices,
            &mut indices,
        );
        build_decoration_glint_into(&decorations[..1], &uvs, &mut glint);
        assert_eq!(
            (vertices.capacity(), indices.capacity(), glint.vertices.capacity(), glint.indices.capacity()),
            caps,
            "second passage sans réallocation"
        );
        // Un tampon vidé redevient exactement la sortie du builder unitaire.
        let single = build_decoration_vertices(&decorations[..1], &uvs, 2.0);
        assert_eq!((vertices, indices), single);
        assert!(glint.vertices.is_empty() && glint.indices.is_empty());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 300 décorations (cadres avec
    /// foil, tableaux) reconstruites pendant 60 frames. Avant :
    /// `build_decoration_vertices`/`build_decoration_glint` (un `Vec` par
    /// décoration + tampons neufs) ; après : variantes `_into` sur tampons
    /// réutilisés.
    /// `cargo test --bin minecraft_rs --profile test bench_decoration_into -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_decoration_into() {
        let uvs = uv_map();
        let mut decorations = Vec::new();
        for i in 0..150 {
            let mut f = frame(Face::North, false, false);
            f.position[0] += i as f32;
            f.foil = true;
            decorations.push(DecorationRenderData::Frame(f));
            decorations.push(DecorationRenderData::Painting(PaintingRenderData {
                position: [i as f32, 64.5, 1.5],
                direction: Face::North,
                variant: "kebab".to_string(),
                width: 32,
                height: 32,
                light: 0xFF,
            }));
        }
        let frames = 60usize;
        let mut best_before = f64::MAX;
        let mut best_after = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            for frame in 0..frames {
                let time = frame as f32 / 20.0;
                let (v, i) = build_decoration_vertices(&decorations, &uvs, time);
                let g = build_decoration_glint(&decorations, &uvs);
                std::hint::black_box((v.len(), i.len(), g.vertices.len()));
            }
            best_before = best_before.min(t.elapsed().as_secs_f64() * 1000.0);

            let mut vertices = Vec::new();
            let mut indices = Vec::new();
            let mut glint = crate::render::entity::glint::GlintMesh::default();
            let t = std::time::Instant::now();
            for frame in 0..frames {
                let time = frame as f32 / 20.0;
                build_decoration_vertices_into(
                    &decorations,
                    &uvs,
                    time,
                    &mut vertices,
                    &mut indices,
                );
                build_decoration_glint_into(&decorations, &uvs, &mut glint);
                std::hint::black_box((vertices.len(), indices.len(), glint.vertices.len()));
            }
            best_after = best_after.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench decoration into] 300 décorations × {frames} frames : avant {best_before:.3} ms, après {best_after:.3} ms (×{:.2})",
            best_before / best_after.max(1e-9)
        );
    }

    #[test]
    fn end_crystal_bob_matches_vanilla_formula() {
        // `getY` : f1 ∈ [0, 1] → (f1² + f1) × 0.4 ∈ [0, 0.8] → [-1.4, -0.6].
        for t in 0..200 {
            let y = end_crystal_y(t as f32 * 0.37);
            assert!((-1.4..=-0.6).contains(&y), "y = {y}");
        }
        assert!((end_crystal_y(0.0) - (-1.1)).abs() < 1.0e-6);
    }
}
