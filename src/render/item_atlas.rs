// render/item_atlas.rs - Icônes d'items dans l'atlas GUI.
//
// L'atlas dynamique (`DynamicTextureAtlas`, 4096×4096) charge **toutes** les
// textures de `assets/` au démarrage (`load_all_textures`) : les textures
// d'items (`textures/item/*.png`, 582 fichiers locaux, frames d'animation
// comprises) sont donc déjà présentes, comme celles des blocs et de la GUI.
// Aucun second atlas n'est nécessaire : il ne manquait que la **résolution
// item → clé d'atlas**, qui vit ici.
//
// Pour chaque pile le moteur construit une liste de clés candidates par ordre
// de préférence :
//   · texture propre à l'item (`minecraft_data::item_icon_texture`), teinte
//     blanche ;
//   · icône du bloc homonyme (registre de rendu), avec sa teinte de biome de
//     repli (herbe/feuilles) ;
//   · repli neutre `textures/misc/unknown_server.png`.
//
// Le renderer GUI choisit la **première clé réellement chargée** dans l'atlas
// (`GuiRenderer::has_region`) : une texture absente des assets ne casse jamais
// le rendu d'un slot.
//
// Les piles de **bloc** passent avant tout par une clé synthétique
// `block_item_faces` expose aussi les faces (textures/UV/teinte) du modèle
// 3D d'un `BlockItem` pour le rendu en main (`render/entity/equipment.rs`).
//
// `block_model_icon:<id>` : `GuiRenderer::draw_region` la reconnaît et rend le
// modèle d'item du bloc (`item/<nom>.json`, chaîne `parent`) avec la
// transformation `display.gui` exacte de `ItemRenderer.render` :
// `ItemTransform.apply` (`T · Rx · Ry · Rz · S`, translation × 0.0625),
// `translate(-0.5)`, puis l'échelle 16 de `GuiGraphics.renderItem`. Un cube
// standard (30°/225°, échelle 0.625) mesure ainsi 14.14×15.73 px dans une case
// de 16 px, et non 16×16. L'ombrage est la lumière diffuse GUI de 1.20.1
// (`Lighting.setupFor3DItems` + `minecraft_mix_light`), appliquée en sRGB
// comme Vanilla. Aucune texture dédiée n'est stockée : l'icône est composée à
// la volée dans l'atlas existant, une fois par dessin.
//
// Les items à **plusieurs couches** (`item/generated` : œufs de spawn, cuir,
// potions…) passent par `item_layers:<id>` : chaque couche `layerN` est teintée
// avec `ItemColors` index N (fond + taches d'un œuf, corps + liseré de cuir,
// liquide + bouteille), au lieu de teinter l'icône entière.

use crate::inventory::ItemStack;
use crate::render::atlas_dynamic::UvRect;
use crate::render::gui::WHITE;
use crate::world::world::ChunkHasher;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::{Arc, Mutex, OnceLock};

/// Préfixe des **icônes de bloc isométriques** générées à la volée par le
/// renderer GUI (`GuiRenderer::draw_region`). Le nom n'existe pas dans l'atlas :
/// il transporte l'id de bloc, et `has_region`/`draw_region` le reconnaissent
/// (Vanilla rend les BlockItems en 3D, pas comme une texture plate).
pub const BLOCK_ICON_PREFIX: &str = "block_icon:";

/// Faces d'un bloc plein pour l'icône isométrique : UVs d'atlas (top/side/
/// bottom) et teintes de biome par face.
#[derive(Clone, Copy, Debug)]
pub struct BlockIconFaces {
    pub top: UvRect,
    pub side: UvRect,
    pub bottom: UvRect,
    pub tint: [[f32; 3]; 3],
}

/// Faces d'icône d'un bloc **plein** (`BlockItem` rendu en cube 3D), `None`
/// pour un modèle non cubique, de l'air, ou si le registre/atlas n'est pas
/// encore prêt (repli : icône plate habituelle).
pub fn block_icon_faces(block_id: u16) -> Option<BlockIconFaces> {
    if !crate::registry::is_full_cube(block_id) {
        return None;
    }
    let face = |name: &str| crate::world::mesher::block_atlas_uv(block_id, name);
    Some(BlockIconFaces {
        top: face("top")?,
        side: face("side")?,
        bottom: face("bottom")?,
        tint: [
            crate::registry::tint(block_id, 0),
            crate::registry::tint(block_id, 1),
            crate::registry::tint(block_id, 2),
        ],
    })
}

/// Id de bloc d'un nom synthétique `block_icon:<id>` (aucune allocation).
pub fn block_icon_id(name: &str) -> Option<u16> {
    name.strip_prefix(BLOCK_ICON_PREFIX)?.parse().ok()
}

/// Nom synthétique d'icône isométrique pour une pile de **bloc** (pas un item
/// pur), si le bloc est un cube plein avec ses textures dans l'atlas.
pub fn block_icon_name(block_id: u16) -> Option<String> {
    block_icon_faces(block_id).map(|_| format!("{BLOCK_ICON_PREFIX}{block_id}"))
}

/// Préfixe des icônes de blocs **modélisées** : le nom porte l'id de bloc et
/// le renderer GUI compose le modèle d'item réel (`item/<nom>.json`) avec la
/// transformation `display.gui` de Vanilla. Couvre aussi les cubes pleins
/// (marges de 1 px) et les modèles d'inventaire dédiés (clôtures, murs).
pub const BLOCK_MODEL_ICON_PREFIX: &str = "block_model_icon:";

/// Quad projeté d'une icône de modèle : quatre coins écran, sous-rectangle UV
/// d'atlas et coordonnées locales (0..1) dans ce sous-rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockIconQuad {
    pub positions: [[f32; 2]; 4],
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub local: [[f32; 2]; 4],
    /// Teinte `ItemColors`/biome × lumière GUI, **en sRGB** (alpha appliqué
    /// par l'appelant, qui convertit ensuite en linéaire).
    pub color: [f32; 3],
}

/// Id de bloc d'un nom synthétique `block_model_icon:<id>`.
pub fn block_model_icon_id(name: &str) -> Option<u16> {
    name.strip_prefix(BLOCK_MODEL_ICON_PREFIX)?.parse().ok()
}

/// `ItemTransform` du `display.gui` d'un modèle + `gui_light` effectif.
///
/// Reproduit `ItemTransform.apply(false)` : `T · R · S` avec translation en
/// blocs (`ItemTransform.Deserializer` multiplie le JSON par 0.0625 et borne à
/// ±5), rotation `Rx · Ry · Rz` (JOML `rotationXYZ`) et échelle bornée à ±4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuiDisplay {
    pub rotation: [f32; 3],
    pub translation: [f32; 3],
    pub scale: [f32; 3],
    /// `gui_light` effectif : `true` = `side` (lumière de bloc), `false` =
    /// `front` (`Lighting.setupForFlatItems`).
    pub block_light: bool,
}

impl GuiDisplay {
    /// Applique `T · R · S` puis `translate(-0.5)` (ItemRenderer) à un point
    /// modèle `0..1`. Résultat en unités GUI (`1` = 16 px).
    fn transform_point(&self, p: [f32; 3]) -> [f32; 3] {
        let c = [p[0] - 0.5, p[1] - 0.5, p[2] - 0.5];
        let s = [
            c[0] * self.scale[0],
            c[1] * self.scale[1],
            c[2] * self.scale[2],
        ];
        let r = rotate_xyz(s, self.rotation);
        [
            r[0] + self.translation[0],
            r[1] + self.translation[1],
            r[2] + self.translation[2],
        ]
    }

    /// Point modèle `0..1` → pixel écran dans `rect` (16×16 unités GUI).
    fn project(&self, rect: [f32; 4], p: [f32; 3]) -> [f32; 2] {
        let q = self.transform_point(p);
        [
            rect[0] + rect[2] * 0.5 + q[0] * rect[2],
            rect[1] + rect[3] * 0.5 - q[1] * rect[3],
        ]
    }

    /// Normale modèle → espace de la pose (sans le miroir Y de `GuiGraphics`,
    /// que `PoseStack.mulPoseMatrix` n'applique pas à la normale).
    fn transform_normal(&self, n: [f32; 3]) -> [f32; 3] {
        rotate_xyz(n, self.rotation)
    }

    /// Face tournée vers la caméra GUI (+Z).
    fn is_front_facing(&self, normal: [f32; 3]) -> bool {
        self.transform_normal(normal)[2] > 1.0e-5
    }

    /// `minecraft_mix_light` (light.glsl) : `(max(0,L0·n) + max(0,L1·n)) ·
    /// 0.6 + 0.4`, borné à 1. Lumières de `Lighting.setupFor3DItems` ou
    /// `setupForFlatItems`, transformées par `GlStateManager`.
    fn light(&self, normal: [f32; 3]) -> f32 {
        let n = normalize(self.transform_normal(normal));
        let (l0, l1) = if self.block_light {
            gui_side_lights()
        } else {
            gui_flat_lights()
        };
        (((n[0] * l0[0] + n[1] * l0[1] + n[2] * l0[2]).max(0.0)
            + (n[0] * l1[0] + n[1] * l1[1] + n[2] * l1[2]).max(0.0))
            * 0.6
            + 0.4)
            .min(1.0)
    }
}

/// Une face du modèle d'icône, en coordonnées modèle `0..1`.
#[derive(Clone, Debug)]
struct IconModelFace {
    corners: [[f32; 3]; 4],
    /// Normale sortante (repère modèle, avant `display.gui`).
    normal: [f32; 3],
    /// Clé d'atlas (`minecraft_textures_block_stone`).
    texture: String,
    /// UV brutes du JSON (0..16, ordre `[u1, v1, u2, v2]`).
    uv: [f32; 4],
    /// `BlockFaceUV.rotation / 90` (0..3).
    uv_rotation: u8,
    /// `tintindex` du JSON (`-1` = aucune teinte).
    tint_index: i32,
}

/// Modèle d'icône résolu et mis en cache pour un bloc.
#[derive(Clone, Debug)]
struct IconModel {
    display: GuiDisplay,
    faces: Vec<IconModelFace>,
    /// Modèle `builtin/entity` (coffre, lit, bannière…) : géométrie rendue par
    /// un `BlockEntityRenderer` côté Vanilla, pas par le modèle d'item.
    builtin_entity: bool,
}

#[derive(serde::Deserialize, Default)]
struct IconRawModel {
    parent: Option<String>,
    #[serde(default)]
    textures: HashMap<String, String>,
    elements: Option<Vec<IconRawElement>>,
    display: Option<serde_json::Value>,
    gui_light: Option<String>,
}

#[derive(serde::Deserialize)]
struct IconRawElement {
    from: [f32; 3],
    to: [f32; 3],
    #[serde(default)]
    rotation: Option<IconRawRotation>,
    #[serde(default)]
    faces: HashMap<String, IconRawFace>,
}

#[derive(serde::Deserialize, Clone)]
struct IconRawRotation {
    origin: [f32; 3],
    axis: String,
    angle: f32,
    #[serde(default)]
    rescale: Option<bool>,
}

#[derive(serde::Deserialize)]
struct IconRawFace {
    #[serde(default)]
    uv: Option<[f32; 4]>,
    texture: String,
    #[serde(default)]
    tintindex: Option<i32>,
    #[serde(default)]
    rotation: Option<i32>,
}

type IconModelMap =
    HashMap<u16, Option<Arc<IconModel>>, BuildHasherDefault<ChunkHasher>>;

fn icon_model_cache() -> &'static Mutex<IconModelMap> {
    static CACHE: OnceLock<Mutex<IconModelMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Taille du cache thread-local direct-mapped des modèles d'icônes de blocs.
const ICON_MODEL_TLS_SLOTS: usize = 64;

thread_local! {
    static ICON_MODEL_TLS: RefCell<Vec<Option<(u16, Option<Arc<IconModel>>)>>> =
        const { RefCell::new(Vec::new()) };
}

#[inline]
fn icon_model_tls_slot(block_id: u16) -> usize {
    ((block_id as usize).wrapping_mul(0x9E37) >> 4) & (ICON_MODEL_TLS_SLOTS - 1)
}

/// Modèle d'icône d'un bloc (modèle d'**item** `item/<nom>.json`, comme
/// `ItemRenderer.getModel`), résolu une fois et mis en cache. `None` si le
/// modèle est plat (`builtin/generated`, torche…) ou absent.
///
/// Chemin chaud (icône de chaque case GUI, hotbar, main) : cache thread-local
/// direct-mapped (aucun verrou, aucun hachage) ; repli sur le cache global à
/// hachage rapide (`ChunkHasher`), puis construction hors verrou.
fn icon_model(block_id: u16) -> Option<Arc<IconModel>> {
    // Données Prismarine pas encore chargées : ne pas mémoriser un `None`
    // qui empoisonnerait le cache pour les appels suivants.
    if crate::minecraft_data::block_count() == 0 {
        return None;
    }
    let slot = icon_model_tls_slot(block_id);
    let hit = ICON_MODEL_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ICON_MODEL_TLS_SLOTS, || None);
        }
        match &slots[slot] {
            Some((id, model)) if *id == block_id => Some(model.clone()),
            _ => None,
        }
    });
    if let Some(found) = hit {
        return found;
    }
    let cached = icon_model_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&block_id).cloned());
    let parsed = match cached {
        Some(found) => found,
        None => {
            let parsed = load_icon_model(block_id).map(Arc::new);
            if let Ok(mut map) = icon_model_cache().lock() {
                map.insert(block_id, parsed.clone());
            }
            parsed
        }
    };
    ICON_MODEL_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ICON_MODEL_TLS_SLOTS, || None);
        }
        slots[slot] = Some((block_id, parsed.clone()));
    });
    parsed
}

fn normalize_model_path(name: &str) -> String {
    name.strip_prefix("minecraft:").unwrap_or(name).to_string()
}

fn load_icon_raw(name: &str) -> Option<IconRawModel> {
    let path = std::path::Path::new("./assets/minecraft/models")
        .join(format!("{}.json", normalize_model_path(name)));
    let data = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

fn model_atlas_key(path: &str) -> String {
    let (namespace, rest) = match path.split_once(':') {
        Some((ns, rest)) => (ns, rest),
        None => ("minecraft", path),
    };
    format!(
        "{namespace}_textures_{}",
        rest.replace('\\', "/").replace('/', "_")
    )
}

fn resolve_icon_texture(reference: &str, textures: &HashMap<String, String>) -> Option<String> {
    let mut key = reference.to_string();
    for _ in 0..8 {
        if let Some(rest) = key.strip_prefix('#') {
            key = textures.get(rest)?.clone();
        } else {
            return Some(key);
        }
    }
    None
}

fn vec3_from_json(value: &serde_json::Value, field: &str, default: [f32; 3]) -> [f32; 3] {
    value
        .get(field)
        .and_then(|v| v.as_array())
        .and_then(|a| {
            Some([
                a.first()?.as_f64()? as f32,
                a.get(1)?.as_f64()? as f32,
                a.get(2)?.as_f64()? as f32,
            ])
        })
        .unwrap_or(default)
}

/// `ItemTransform.Deserializer.deserialize` sur l'objet `display.gui`.
fn parse_gui_display(gui: &serde_json::Value) -> GuiDisplay {
    let rotation = vec3_from_json(gui, "rotation", [0.0; 3]);
    let mut translation = vec3_from_json(gui, "translation", [0.0; 3]);
    for v in &mut translation {
        *v = (*v * 0.0625).clamp(-5.0, 5.0);
    }
    let mut scale = vec3_from_json(gui, "scale", [1.0; 3]);
    for v in &mut scale {
        *v = v.clamp(-4.0, 4.0);
    }
    GuiDisplay {
        rotation,
        translation,
        scale,
        block_light: true,
    }
}

/// `block/block.json` : `display.gui` par défaut des BlockItems (30°/225°,
/// 0.625). Lu dans les assets, jamais codé en dur.
fn default_gui_display() -> Option<GuiDisplay> {
    static CACHE: OnceLock<Option<GuiDisplay>> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let raw = load_icon_raw("block/block")?;
        let mut display = parse_gui_display(raw.display.as_ref()?.get("gui")?);
        display.block_light = true;
        Some(display)
    })
}

fn load_icon_model(block_id: u16) -> Option<IconModel> {
    let block_name = crate::minecraft_data::block_by_id(block_id)?.name.clone();
    let item_model = crate::minecraft_data::item_for_block(block_id)
        .and_then(|item| crate::minecraft_data::item_name_by_id(item as u32))
        .map(|name| format!("item/{name}"));
    let start = item_model.unwrap_or_else(|| format!("block/{block_name}"));

    // Chaîne enfant → racine, comme `BlockModel.getElements`/`getTransform`.
    let mut chain: Vec<IconRawModel> = Vec::new();
    let mut terminal = String::new();
    let mut current = normalize_model_path(&start);
    for _ in 0..32 {
        if current.starts_with("builtin/") {
            terminal = current;
            break;
        }
        let Some(raw) = load_icon_raw(&current) else {
            break;
        };
        let parent = raw.parent.clone();
        chain.push(raw);
        match parent {
            Some(parent) => current = normalize_model_path(&parent),
            None => break,
        }
    }

    let block_light = chain
        .iter()
        .find_map(|m| m.gui_light.as_deref())
        .map(|light| light != "front")
        .unwrap_or(true);
    let mut display = chain
        .iter()
        .find_map(|m| m.display.as_ref().and_then(|d| d.get("gui")))
        .map(parse_gui_display)
        .or_else(default_gui_display)?;
    display.block_light = block_light;

    // Textures : racine → enfant (l'enfant surcharge).
    let mut textures: HashMap<String, String> = HashMap::new();
    for raw in chain.iter().rev() {
        for (k, v) in &raw.textures {
            textures.insert(k.clone(), v.clone());
        }
    }

    let mut faces: Vec<IconModelFace> = Vec::new();
    if let Some(elements) = chain.iter().find_map(|m| m.elements.as_ref()) {
        for element in elements {
            for (dir_name, face) in &element.faces {
                let Some(dir) = face_dir_index(dir_name) else {
                    continue;
                };
                let Some(texture) = resolve_icon_texture(&face.texture, &textures) else {
                    continue;
                };
                let mut corners = box_face_corners(element.from, element.to, dir);
                if let Some(rot) = &element.rotation {
                    let rot = model_rotation(rot);
                    for corner in corners.iter_mut() {
                        *corner = apply_model_rotation(*corner, &rot);
                    }
                }
                let normal = face_normal(&corners);
                faces.push(IconModelFace {
                    corners: corners.map(|c| [c[0] / 16.0, c[1] / 16.0, c[2] / 16.0]),
                    normal,
                    texture: model_atlas_key(&texture),
                    uv: face.uv.unwrap_or([0.0, 0.0, 16.0, 16.0]),
                    uv_rotation: uv_rotation_quarters(face.rotation.unwrap_or(0)),
                    tint_index: face.tintindex.unwrap_or(-1),
                });
            }
        }
    }

    // Modèle plat (`builtin/generated`) : icône d'item à deux dimensions, pas
    // de géométrie 3D (la torche se dessine avec sa texture plate).
    if faces.is_empty() && terminal == "builtin/generated" {
        return None;
    }

    // Lit (`BedRenderer.renderByItem`, niveau absent) : tête et pied sont
    // rendus ensemble, orientés `south`, le pied décalé de −1 bloc en Z
    // (`renderPiece(..., true)`). Le blockstate par défaut n'a qu'une moitié
    // (`part=foot&facing=north`), d'où un lit coupé en deux dans l'inventaire.
    if faces.is_empty() && block_name.ends_with("_bed") {
        for (part, z_offset) in [("head", 0.0f32), ("foot", -16.0f32)] {
            let props = vec![
                ("facing".to_string(), "south".to_string()),
                ("part".to_string(), part.to_string()),
            ];
            let Some(model) = crate::world::block_model::code_model(&block_name, &props) else {
                continue;
            };
            for b in &model.boxes {
                for face in &b.faces {
                    let dir = face_from_index(face.dir);
                    let mut corners = box_face_corners(b.from, b.to, dir);
                    if let Some(rot) = &b.rotation {
                        for corner in corners.iter_mut() {
                            *corner = apply_model_rotation(*corner, rot);
                        }
                    }
                    for corner in corners.iter_mut() {
                        corner[2] += z_offset;
                    }
                    let normal = face_normal(&corners);
                    faces.push(IconModelFace {
                        corners: corners.map(|c| [c[0] / 16.0, c[1] / 16.0, c[2] / 16.0]),
                        normal,
                        texture: face.texture.clone(),
                        uv: face.uv,
                        uv_rotation: face.rotation,
                        tint_index: -1,
                    });
                }
            }
        }
    }

    // Repli sur le modèle de bloc résolu (BlockEntityRenderer, modèles de code)
    // quand le modèle d'item n'a pas d'éléments : comportement historique.
    if faces.is_empty() {
        let model = crate::world::block_model::block_model(block_id)?;
        for b in &model.boxes {
            for face in &b.faces {
                let dir = face_from_index(face.dir);
                let mut corners = box_face_corners(b.from, b.to, dir);
                if let Some(rot) = &b.rotation {
                    for corner in corners.iter_mut() {
                        *corner = apply_model_rotation(*corner, rot);
                    }
                }
                let normal = face_normal(&corners);
                faces.push(IconModelFace {
                    corners: corners.map(|c| [c[0] / 16.0, c[1] / 16.0, c[2] / 16.0]),
                    normal,
                    texture: face.texture.clone(),
                    uv: face.uv,
                    uv_rotation: face.rotation,
                    tint_index: -1,
                });
            }
        }
    }
    if faces.is_empty() {
        return None;
    }
    Some(IconModel {
        display,
        faces,
        builtin_entity: terminal == "builtin/entity",
    })
}

fn model_rotation(rot: &IconRawRotation) -> crate::world::block_model::ModelRotation {
    crate::world::block_model::ModelRotation {
        origin: rot.origin,
        axis: match rot.axis.as_str() {
            "x" => 0,
            "z" => 2,
            _ => 1,
        },
        angle: rot.angle,
        rescale: rot.rescale.unwrap_or(false),
    }
}

fn uv_rotation_quarters(degrees: i32) -> u8 {
    match degrees.rem_euclid(360) {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => 0,
    }
}

fn face_dir_index(name: &str) -> Option<crate::world::chunk::Face> {
    use crate::world::chunk::Face;
    Some(match name {
        "north" => Face::North,
        "south" => Face::South,
        "west" => Face::West,
        "east" => Face::East,
        "down" => Face::Down,
        "up" => Face::Up,
        _ => return None,
    })
}

/// Coins d'une face dans l'ordre `FaceInfo` de Vanilla (CCW vu de
/// l'extérieur), base du mapping UV de `FaceBakery.bakeVertex`.
fn box_face_corners(
    from: [f32; 3],
    to: [f32; 3],
    face: crate::world::chunk::Face,
) -> [[f32; 3]; 4] {
    use crate::world::chunk::Face;
    let (fx, fy, fz) = (from[0], from[1], from[2]);
    let (tx, ty, tz) = (to[0], to[1], to[2]);
    match face {
        Face::Down => [[fx, fy, tz], [fx, fy, fz], [tx, fy, fz], [tx, fy, tz]],
        Face::Up => [[fx, ty, fz], [fx, ty, tz], [tx, ty, tz], [tx, ty, fz]],
        Face::North => [[tx, ty, fz], [tx, fy, fz], [fx, fy, fz], [fx, ty, fz]],
        Face::South => [[fx, ty, tz], [fx, fy, tz], [tx, fy, tz], [tx, ty, tz]],
        Face::West => [[fx, ty, fz], [fx, fy, fz], [fx, fy, tz], [fx, ty, tz]],
        Face::East => [[tx, ty, tz], [tx, fy, tz], [tx, fy, fz], [tx, ty, fz]],
    }
}

fn face_normal(corners: &[[f32; 3]; 4]) -> [f32; 3] {
    let a = [
        corners[1][0] - corners[0][0],
        corners[1][1] - corners[0][1],
        corners[1][2] - corners[0][2],
    ];
    let b = [
        corners[2][0] - corners[0][0],
        corners[2][1] - corners[0][1],
        corners[2][2] - corners[0][2],
    ];
    normalize([
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ])
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1.0e-8 {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

/// `Quaternionf.rotationXYZ` de JOML : `Rx · Ry · Rz` (Z appliqué d'abord).
fn rotate_xyz(p: [f32; 3], degrees: [f32; 3]) -> [f32; 3] {
    let (sx, cx) = degrees[0].to_radians().sin_cos();
    let (sy, cy) = degrees[1].to_radians().sin_cos();
    let (sz, cz) = degrees[2].to_radians().sin_cos();
    // Rz
    let x1 = p[0] * cz - p[1] * sz;
    let y1 = p[0] * sz + p[1] * cz;
    let z1 = p[2];
    // Ry
    let x2 = x1 * cy + z1 * sy;
    let y2 = y1;
    let z2 = -x1 * sy + z1 * cy;
    // Rx
    [
        x2,
        y2 * cx - z2 * sx,
        y2 * sx + z2 * cx,
    ]
}

/// `Matrix4f.rotationYXZ` de JOML (matrice ligne par ligne).
fn rotation_yxz_matrix(angle_y: f32, angle_x: f32, angle_z: f32) -> [[f32; 3]; 3] {
    let (sx, cx) = angle_x.sin_cos();
    let (sy, cy) = angle_y.sin_cos();
    let (sz, cz) = angle_z.sin_cos();
    let nm10 = sy * sx;
    let nm12 = cy * sx;
    // JOML stocke en colonne-major : m01 = colonne 0, ligne 1. La matrice
    // ligne par ligne est donc la transposée des champs `_mXY` lus dans
    // l'ordre du source.
    [
        [
            cy * cz + nm10 * sz,
            -cy * sz + nm10 * cz,
            sy * cx,
        ],
        [cx * sz, cx * cz, -sx],
        [
            -sy * cz + nm12 * sz,
            sy * sz + nm12 * cz,
            cy * cx,
        ],
    ]
}

fn rotation_x_matrix(angle: f32) -> [[f32; 3]; 3] {
    let (s, c) = angle.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn rotation_y_matrix(angle: f32) -> [[f32; 3]; 3] {
    let (s, c) = angle.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn mul3(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut out = [[0.0f32; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            out[row][col] = (0..3).map(|k| a[row][k] * b[k][col]).sum();
        }
    }
    out
}

fn mat3_vec(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Lumières GUI 3D de 1.20.1 (`Lighting.setupFor3DItems` +
/// `GlStateManager.setupGui3DDiffuseLighting`) : `DIFFUSE_LIGHT_0/1`
/// transformées par `rotationYXZ(1.0821041, 3.2375858, 0) ·
/// rotateYXZ(-π/8, 2.3561945, 0)`.
fn gui_side_lights() -> ([f32; 3], [f32; 3]) {
    static CACHE: OnceLock<([f32; 3], [f32; 3])> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let m = mul3(
            rotation_yxz_matrix(1.0821041, 3.2375858, 0.0),
            rotation_yxz_matrix(-std::f32::consts::FRAC_PI_8, 2.3561945, 0.0),
        );
        (
            normalize(mat3_vec(m, normalize([0.2, 1.0, -0.7]))),
            normalize(mat3_vec(m, normalize([-0.2, 1.0, 0.7]))),
        )
    })
}

/// Lumières GUI plates (`Lighting.setupForFlatItems` +
/// `GlStateManager.setupGuiFlatDiffuseLighting` : `scale(1,-1,1) ·
/// rotateY(-π/8) · rotateX(2.3561945)`).
fn gui_flat_lights() -> ([f32; 3], [f32; 3]) {
    static CACHE: OnceLock<([f32; 3], [f32; 3])> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let flip = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
        let m = mul3(
            mul3(flip, rotation_y_matrix(-std::f32::consts::FRAC_PI_8)),
            rotation_x_matrix(2.3561945),
        );
        (
            normalize(mat3_vec(m, normalize([0.2, 1.0, -0.7]))),
            normalize(mat3_vec(m, normalize([-0.2, 1.0, 0.7]))),
        )
    })
}

/// Rotation d'élément du modèle (axe X/Y/Z, rescale Vanilla).
pub(crate) fn apply_model_rotation(
    p: [f32; 3],
    rot: &crate::world::block_model::ModelRotation,
) -> [f32; 3] {
    let o = rot.origin;
    let mut v = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    if rot.rescale {
        // `FaceBakery.applyElementRotation` : RESCALE_22_5 / RESCALE_45
        // appliqués aux deux axes perpendiculaires à l'axe de rotation.
        let f = 1.0
            + if (rot.angle.abs() - 22.5).abs() < 1.0e-4 {
                0.082_392_2
            } else {
                0.414_213_56
            };
        match rot.axis {
            0 => {
                v[1] *= f;
                v[2] *= f;
            }
            1 => {
                v[0] *= f;
                v[2] *= f;
            }
            _ => {
                v[0] *= f;
                v[1] *= f;
            }
        }
    }
    let a = rot.angle.to_radians();
    let (s, c) = a.sin_cos();
    let r = match rot.axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c],
        2 => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]],
        _ => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
    };
    [r[0] + o[0], r[1] + o[1], r[2] + o[2]]
}

fn face_from_index(idx: u8) -> crate::world::chunk::Face {
    use crate::world::chunk::Face;
    match idx {
        0 => Face::North,
        1 => Face::South,
        2 => Face::West,
        3 => Face::East,
        4 => Face::Down,
        _ => Face::Up,
    }
}

/// Nom synthétique d'icône de modèle d'item pour un bloc dont le modèle
/// contient de la géométrie (cube, escalier, clôture d'inventaire…).
pub fn block_model_icon_name(block_id: u16) -> Option<String> {
    if crate::minecraft_data::block_count() == 0 {
        return None;
    }
    icon_model(block_id)?;
    Some(format!("{BLOCK_MODEL_ICON_PREFIX}{block_id}"))
}

/// Une texture du modèle d'icône est-elle chargée dans l'atlas GUI ? Évite de
/// sélectionner une icône 3D vide quand les assets d'un bloc manquent (repli
/// plat de `block_icon_candidates`).
pub fn block_model_icon_available(block_id: u16, has: impl Fn(&str) -> bool) -> bool {
    icon_model(block_id).is_some_and(|model| model.faces.iter().any(|f| has(&f.texture)))
}

/// Cache thread-local direct-mapped des quads d'icônes de blocs : la hotbar,
/// l'inventaire et l'écran créatif redessinent les mêmes `(bloc, rect)` à
/// chaque frame ; projeter/trier les faces et résoudre les UV à chaque appel
/// était un coût CPU évitable. `rect` fait partie de la clé (la géométrie est
/// projetée en pixels GUI). Les résultats vides ne sont pas mémorisés tant que
/// l'atlas de textures n'est pas installé.
const ICON_QUADS_TLS_SLOTS: usize = 128;

struct IconQuadsCacheEntry {
    block_id: u16,
    rect: [u32; 4],
    quads: Vec<BlockIconQuad>,
}

thread_local! {
    static ICON_QUADS_TLS: RefCell<Vec<Option<IconQuadsCacheEntry>>> =
        const { RefCell::new(Vec::new()) };
}

#[inline]
fn icon_quads_cache_index(block_id: u16, rect: [f32; 4]) -> usize {
    let mut h = (block_id as usize).wrapping_mul(0x9E37_79B9);
    for v in rect {
        h ^= v.to_bits() as usize;
        h = h.rotate_left(7).wrapping_mul(0x85EB_CA6B);
    }
    (h ^ (h >> 16)) & (ICON_QUADS_TLS_SLOTS - 1)
}

/// Calcul direct (sans cache) des quads écran d'un modèle d'item de bloc.
fn block_model_icon_quads_uncached(block_id: u16, rect: [f32; 4]) -> Vec<BlockIconQuad> {
    let Some(model) = icon_model(block_id) else {
        return Vec::new();
    };
    let mut quads: Vec<(f32, BlockIconQuad)> = Vec::new();
    for face in &model.faces {
        if !model.display.is_front_facing(face.normal) {
            continue;
        }
        let Some(region) = crate::world::mesher::texture_uv(&face.texture) else {
            continue;
        };
        let (uv_min, uv_max, local) = face_uv(face.uv, face.uv_rotation, region);
        let positions = face.corners.map(|c| model.display.project(rect, c));
        let depth = face
            .corners
            .iter()
            .map(|c| model.display.transform_point(*c)[2])
            .sum::<f32>()
            / 4.0;
        let tint = if face.tint_index >= 0 {
            crate::registry::tint(block_id, face.tint_index.clamp(0, 2) as usize)
        } else {
            [1.0; 3]
        };
        let light = model.display.light(face.normal);
        quads.push((
            depth,
            BlockIconQuad {
                positions,
                uv_min,
                uv_max,
                local,
                color: [tint[0] * light, tint[1] * light, tint[2] * light],
            },
        ));
    }
    // Caméra GUI à +Z : les faces lointaines (z petit) d'abord.
    quads.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    quads.into_iter().map(|(_, quad)| quad).collect()
}

/// Quads écran du modèle d'item d'un bloc, triés de l'arrière vers l'avant
/// (peintre). Vide si le modèle est plat, absent, ou si l'atlas n'est pas prêt.
///
/// Mémoïsé par `(block_id, rect)` dans un cache thread-local direct-mapped :
/// les appels répétés d'une frame à l'autre (HUD, inventaire) ne recalculent
/// plus projections, UV et tri. La valeur retournée reste un `Vec` possédé
/// (copie des quelques quads en cache).
pub fn block_model_icon_quads(block_id: u16, rect: [f32; 4]) -> Vec<BlockIconQuad> {
    let key_rect = [
        rect[0].to_bits(),
        rect[1].to_bits(),
        rect[2].to_bits(),
        rect[3].to_bits(),
    ];
    let hit = ICON_QUADS_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.len() != ICON_QUADS_TLS_SLOTS {
            slots.resize_with(ICON_QUADS_TLS_SLOTS, || None);
        }
        let index = icon_quads_cache_index(block_id, rect);
        slots[index]
            .as_ref()
            .filter(|entry| entry.block_id == block_id && entry.rect == key_rect)
            .map(|entry| entry.quads.clone())
    });
    if let Some(quads) = hit {
        return quads;
    }
    let out = block_model_icon_quads_uncached(block_id, rect);
    if !out.is_empty() && crate::world::mesher::atlas::texture_atlas_ready() {
        ICON_QUADS_TLS.with(|cell| {
            let mut slots = cell.borrow_mut();
            let index = icon_quads_cache_index(block_id, rect);
            slots[index] = Some(IconQuadsCacheEntry {
                block_id,
                rect: key_rect,
                quads: out.clone(),
            });
        });
    }
    out
}

/// UV d'atlas + coordonnées locales `0..1` d'une face, avec `BlockFaceUV`
/// (rotation incluse et UV miroir possibles).
fn face_uv(
    uv: [f32; 4],
    rotation: u8,
    region: UvRect,
) -> ([f32; 2], [f32; 2], [[f32; 2]; 4]) {
    let [u1, v1, u2, v2] = uv;
    let (umin, umax) = (u1.min(u2), u1.max(u2));
    let (vmin, vmax) = (v1.min(v2), v1.max(v2));
    let norm = |value: f32, min: f32, max: f32| {
        if max - min > 1.0e-6 {
            ((value - min) / (max - min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    // `BlockFaceUV.getShiftedIndex` : u1/v1, u1/v2, u2/v2, u2/v1.
    let base = [[u1, v1], [u1, v2], [u2, v2], [u2, v1]]
        .map(|[u, v]| [norm(u, umin, umax), norm(v, vmin, vmax)]);
    let mut local = [[0.0f32; 2]; 4];
    for (i, slot) in local.iter_mut().enumerate() {
        *slot = base[(i + rotation as usize) % 4];
    }
    let to_atlas = |u: f32, v: f32| {
        [
            region.u_min + (region.u_max - region.u_min) * (u / 16.0).clamp(0.0, 1.0),
            region.v_min + (region.v_max - region.v_min) * (v / 16.0).clamp(0.0, 1.0),
        ]
    };
    (to_atlas(umin, vmin), to_atlas(umax, vmax), local)
}

/// Quads de l'icône de bloc utilisée par les toasts : même modèle que
/// [`block_model_icon_quads`] (le cube plein passe par le modèle d'item).
pub fn block_icon_quads(block_id: u16, rect: [f32; 4]) -> Vec<BlockIconQuad> {
    block_model_icon_quads(block_id, rect)
}

/// Une face du modèle 3D d'un `BlockItem` tenu en main (côté entité).
///
/// Coordonnées de coin dans l'espace modèle du bloc `0..1` (Y haut, X/Z
/// centrés sur `0.5`), UV locales `0..1` dans la texture du sprite (comme
/// `ItemRenderer` sur `RenderType.entityCutout`) et teinte de biome éventuelle
/// (`BlockColors`, `tintindex`).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockItemFace {
    /// Clé d'atlas dynamique de la texture (`minecraft_textures_block_stone`).
    pub texture: String,
    pub corners: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub tint: [f32; 3],
}

/// Faces du modèle d'item 3D d'un bloc (`ItemRenderer.getModel` / `item/<nom>`
/// + `block/<nom>`), pour le rendu en main (`ItemInHandLayer`) et au sol.
///
/// `None` pour un modèle plat (`builtin/generated`, ex. torche), une entité
/// (`builtin/entity`, ex. coffre), un bloc inconnu ou sans géométrie.
pub(crate) fn block_item_faces(block_id: u16) -> Option<Vec<BlockItemFace>> {
    if crate::minecraft_data::block_count() == 0 {
        return None;
    }
    let model = icon_model(block_id)?;
    if model.builtin_entity || model.faces.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(model.faces.len());
    for face in &model.faces {
        let [u1, v1, u2, v2] = face.uv;
        let base = [[u1, v1], [u1, v2], [u2, v2], [u2, v1]];
        let rot = face.uv_rotation as usize;
        let mut uv = [[0.0f32; 2]; 4];
        for (i, slot) in uv.iter_mut().enumerate() {
            let p = base[(i + rot) % 4];
            *slot = [p[0] / 16.0, p[1] / 16.0];
        }
        let tint = if face.tint_index >= 0 {
            crate::registry::tint(block_id, face.tint_index.clamp(0, 2) as usize)
        } else {
            [1.0; 3]
        };
        out.push(BlockItemFace {
            texture: face.texture.clone(),
            corners: face.corners,
            uv,
            tint,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Teinte `ItemColors` de la texture d'icône réellement dessinée pour un item
/// (cuir `display.color`, œuf de spawn fond), avec les défauts Vanilla
/// (`ItemTintContext::new()`). `None` = texture non teintée.
pub fn item_icon_tint(item_id: u16) -> Option<[f32; 4]> {
    item_icon_tint_with(item_id, &crate::render::item_tint::ItemTintContext::new())
}

/// Variante de [`item_icon_tint`] avec un contexte NBT (couleur de cuir
/// personnalisée, potion, carte…).
pub fn item_icon_tint_with(
    item_id: u16,
    ctx: &crate::render::item_tint::ItemTintContext,
) -> Option<[f32; 4]> {
    let stack = ItemStack::new_item(item_id, 1);
    crate::render::item_tint::drawable_icon_tint(stack, ctx)
}

/// Icône d'atlas d'un item **selon l'état d'utilisation** (`ItemProperties` +
/// `ItemModelShaper.getModel` / overrides des modèles 1.20.1) :
///
/// - arbalète : `pulling_0/1/2` pendant l'armement (seuils `pull` 0.58/1.0,
///   `CrossbowItem.getChargeDuration`), puis `crossbow_arrow` / `crossbow_firework`
///   une fois chargée (`Charged` + `ChargedProjectiles`) ;
/// - arc : `bow_pulling_0/1/2` pendant la tension (seuils `pull` 0.65/0.9,
///   `pull = (useDuration − useItemRemaining) / 20`) ;
/// - tout le reste : [`crate::minecraft_data::item_icon`].
///
/// Les prédicats Vanilla n'utilisent **pas** la fraction de tick
/// (`ItemProperties` lit `getUseItemRemainingTicks()` tel quel) : aucun
/// `partial` n'entre ici.
pub fn item_icon_for_state(
    item_id: u16,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    using: bool,
    use_remaining: i32,
    use_duration: i32,
    crossbow_charge_duration: i32,
) -> String {
    item_icon_for_state_ctx(
        item_id,
        meta,
        using,
        use_remaining,
        use_duration,
        crossbow_charge_duration,
        None,
        0,
    )
}

/// Variante de [`item_icon_for_state`] avec une entité porteuse explicite
/// (items au sol : position/lacet de l'entité) et la graine `ItemOverrides`
/// (`seed`). Sans surcharge, le contexte publié par `App` (joueur local) est
/// utilisé.
#[allow(clippy::too_many_arguments)]
pub fn item_icon_for_state_ctx(
    item_id: u16,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    using: bool,
    use_remaining: i32,
    use_duration: i32,
    crossbow_charge_duration: i32,
    entity_override: Option<crate::render::item_properties::EntityOverride>,
    seed: i32,
) -> String {
    let name = crate::minecraft_data::item_name_by_id(item_id as u32).unwrap_or("");
    let tex = |suffix: &str| format!("minecraft_textures_item_{suffix}");
    match name {
        "crossbow" => {
            let charged = meta.is_some_and(|m| m.crossbow_charged());
            // `pulling` : en cours d'utilisation et pas déjà chargée.
            if using && use_remaining > 0 && !charged {
                let pull = (use_duration - use_remaining) as f32
                    / crossbow_charge_duration.max(1) as f32;
                if pull >= 1.0 {
                    return tex("crossbow_pulling_2");
                }
                if pull >= 0.58 {
                    return tex("crossbow_pulling_1");
                }
                return tex("crossbow_pulling_0");
            }
            if charged {
                // `CrossbowItem.containsChargedProjectile(stack, FIREWORK_ROCKET)`.
                let firework = meta.is_some_and(|m| {
                    m.charged_projectiles.iter().any(|p| {
                        p.id.strip_prefix("minecraft:").unwrap_or(&p.id) == "firework_rocket"
                    })
                });
                return tex(if firework {
                    "crossbow_firework"
                } else {
                    "crossbow_arrow"
                });
            }
            crate::minecraft_data::item_icon(item_id)
        }
        "bow" if using && use_remaining > 0 => {
            // `ItemProperties` BOW `pull` = (useDuration − remaining) / 20.
            let pull = (use_duration - use_remaining) as f32 / 20.0;
            if pull >= 0.9 {
                tex("bow_pulling_2")
            } else if pull >= 0.65 {
                tex("bow_pulling_1")
            } else {
                tex("bow_pulling_0")
            }
        }
        // `models/item/bundle.json` : overrides `filled` (`fullness > 0`) →
        // `item/bundle_filled` (`BundleItem.getFullnessDisplay`).
        "bundle" => {
            if meta.is_some_and(|m| m.bundle_content_weight() > 0) {
                tex("bundle_filled")
            } else {
                crate::minecraft_data::item_icon(item_id)
            }
        }
        // `ItemProperties` : horloge (`time`), boussole / boussole de
        // récupération (`angle`) — texture dynamique selon le contexte monde.
        "clock" | "compass" | "recovery_compass" => {
            crate::render::item_properties::texture_key_for_state(
                name,
                meta,
                seed,
                entity_override,
            )
            .unwrap_or_else(|| crate::minecraft_data::item_icon(item_id))
        }
        _ => crate::minecraft_data::item_icon(item_id),
    }
}

/// Variante [`item_icon_for_state`] pour une pile (`meta` de la pile).
pub fn stack_icon_for_state(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    using: bool,
    use_remaining: i32,
    use_duration: i32,
    crossbow_charge_duration: i32,
) -> Option<String> {
    if stack.is_empty() || !stack.item {
        return None;
    }
    Some(item_icon_for_state(
        stack.id,
        meta,
        using,
        use_remaining,
        use_duration,
        crossbow_charge_duration,
    ))
}

/// Clés d'atlas candidates (clé, teinte) pour l'icône d'un **item**.
pub fn item_icon_candidates(item_id: u16) -> Vec<(String, [f32; 4])> {
    item_icon_candidates_tinted(item_id, &crate::render::item_tint::ItemTintContext::new())
}

/// Variante de [`item_icon_candidates`] qui applique la teinte `ItemColors` au
/// contexte fourni (cuir teinté, potion, œuf de spawn…).
pub fn item_icon_candidates_tinted(
    item_id: u16,
    ctx: &crate::render::item_tint::ItemTintContext,
) -> Vec<(String, [f32; 4])> {
    item_icon_candidates_tinted_meta(item_id, None, ctx)
}

/// Variante de [`item_icon_candidates_tinted`] avec les métadonnées NBT de la
/// pile : les items à propriétés d'état (`ItemProperties` : arbalète chargée,
/// arc, horloge, boussole magnétisée / de récupération) résolvent leur
/// première texture via [`item_icon_for_state`].
pub fn item_icon_candidates_tinted_meta(
    item_id: u16,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    ctx: &crate::render::item_tint::ItemTintContext,
) -> Vec<(String, [f32; 4])> {
    item_icon_candidates_tinted_meta_ctx(item_id, meta, ctx, None)
}

/// Variante avec entité porteuse explicite (`ItemStack.getEntityRepresentation`
/// pour une boussole/horloge au sol ou dans un cadre : position et rotation de
/// l'entité, `CompassItemPropertyFunction`).
pub fn item_icon_candidates_tinted_meta_ctx(
    item_id: u16,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    ctx: &crate::render::item_tint::ItemTintContext,
    entity_override: Option<crate::render::item_properties::EntityOverride>,
) -> Vec<(String, [f32; 4])> {
    let mut out: Vec<(String, [f32; 4])> = Vec::new();
    let name = crate::minecraft_data::item_name_by_id(item_id as u32).unwrap_or("");
    let stateful = matches!(
        name,
        "crossbow" | "bow" | "bundle" | "clock" | "compass" | "recovery_compass"
    );
    let first = if stateful {
        Some(item_icon_for_state_ctx(
            item_id,
            meta,
            false,
            0,
            0,
            25,
            entity_override,
            0,
        ))
    } else {
        crate::minecraft_data::item_icon_texture(item_id).map(str::to_string)
    };
    if let Some(tex) = first {
        out.push((
            tex,
            item_icon_tint_with(item_id, ctx).unwrap_or(WHITE),
        ));
    }
    if let Some(block) = crate::minecraft_data::item_block_item_of(item_id) {
        if let Some(tex) = crate::registry::icon(block).filter(|t| !t.is_empty()) {
            let t = crate::registry::tint(block, 0);
            out.push((tex.to_string(), [t[0], t[1], t[2], 1.0]));
        }
    }
    out.push((crate::minecraft_data::ITEM_ICON_FALLBACK.to_string(), WHITE));
    out
}

/// Clés d'atlas candidates (clé, teinte) pour l'icône d'un **bloc**.
///
/// `ItemRenderer.getModel` résout le modèle d'**item** du `BlockItem`
/// (`item/<nom>.json`) : s'il contient des `elements`, il est rendu en 3D avec
/// la transformation `display.gui` (cube, escalier, clôture d'inventaire…) ;
/// sinon l'icône plate de l'item (`builtin/generated` : torche, hopper) est
/// préférée à la texture du dessus du bloc.
pub fn block_icon_candidates(block_id: u16) -> Vec<(String, [f32; 4])> {
    let mut out: Vec<(String, [f32; 4])> = Vec::new();
    if let Some(name) = block_model_icon_name(block_id) {
        out.push((name, WHITE));
    }
    if let Some(item) = crate::minecraft_data::item_for_block(block_id) {
        if let Some(tex) = crate::minecraft_data::item_icon_texture(item) {
            out.push((tex.to_string(), WHITE));
        } else if let Some(tex) = item_model_flat_icon(item) {
            // `item/<bloc>.json` de type `item/generated` (vitre : texture
            // `block/glass`) : icône plate Vanilla, prioritaire sur l'icône du
            // modèle de bloc (qui donnait le poteau vertical de la vitre).
            out.push((tex, WHITE));
        }
    }
    if let Some(tex) = crate::registry::icon(block_id).filter(|t| !t.is_empty()) {
        let t = crate::registry::tint(block_id, 0);
        out.push((tex.to_string(), [t[0], t[1], t[2], 1.0]));
    }
    out.push((crate::minecraft_data::ITEM_ICON_FALLBACK.to_string(), WHITE));
    out
}

/// Texture `layer0` du modèle d'item plat (`item/generated`) même quand
/// l'item n'a pas de PNG propre dans `textures/item/` (vitre, barreaux…).
/// Sert aux piles de blocs dont l'`BlockItem` utilise un modèle plat.
pub fn item_model_flat_icon(item_id: u16) -> Option<String> {
    let name = crate::minecraft_data::item_name_by_id(item_id as u32)?;
    let mut chain: Vec<IconRawModel> = Vec::new();
    let mut current = format!("item/{name}");
    for _ in 0..32 {
        if current.starts_with("builtin/") {
            break;
        }
        let Some(raw) = load_icon_raw(&current) else {
            break;
        };
        let parent = raw.parent.clone();
        chain.push(raw);
        match parent {
            Some(parent) => current = normalize_model_path(&parent),
            None => break,
        }
    }
    let mut textures: HashMap<String, String> = HashMap::new();
    for raw in chain.iter().rev() {
        for (k, v) in &raw.textures {
            textures.insert(k.clone(), v.clone());
        }
    }
    let reference = textures.get("layer0")?;
    let texture = resolve_icon_texture(reference, &textures)?;
    Some(model_atlas_key(&texture))
}

/// Préfixe des icônes d'items à **plusieurs couches** (`item/generated`
/// `layer0..layer4`). Le nom porte l'id d'item ; `draw_region` dessine chaque
/// couche avec sa propre teinte `ItemColors`.
pub const ITEM_LAYERS_PREFIX: &str = "item_layers:";

/// Une couche `layerN` du modèle d'item (`item/generated`).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemIconLayer {
    /// Clé d'atlas de la texture de la couche.
    pub texture: String,
    /// Index de teinte `ItemColors` (= numéro de couche, `ItemModelGenerator`).
    pub tint_index: i32,
}

type ItemLayersMap =
    HashMap<u16, Option<Arc<Vec<ItemIconLayer>>>, BuildHasherDefault<ChunkHasher>>;

fn item_layers_cache() -> &'static Mutex<ItemLayersMap> {
    static CACHE: OnceLock<Mutex<ItemLayersMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::default()))
}

/// Taille du cache thread-local direct-mapped des couches d'items.
const ITEM_LAYERS_TLS_SLOTS: usize = 128;

thread_local! {
    static ITEM_LAYERS_TLS: RefCell<Vec<Option<(u16, Option<Arc<Vec<ItemIconLayer>>>)>>> =
        const { RefCell::new(Vec::new()) };
}

#[inline]
fn item_layers_tls_slot(item_id: u16) -> usize {
    ((item_id as usize).wrapping_mul(0x9E37) >> 4) & (ITEM_LAYERS_TLS_SLOTS - 1)
}

/// Couches `layer0..layer4` du modèle d'item, résolues par la chaîne
/// `parent` et mises en cache. `None` pour un item mono-couche ou sans
/// modèle `item/generated` (bouclier, élytre…).
///
/// Cache thread-local direct-mapped devant le cache global `ChunkHasher`
/// (chaque case de l'inventaire résout ses couches à chaque frame).
pub fn item_icon_layers(item_id: u16) -> Option<Arc<Vec<ItemIconLayer>>> {
    if crate::minecraft_data::item_registry_len() == 0 {
        return None;
    }
    let slot = item_layers_tls_slot(item_id);
    let hit = ITEM_LAYERS_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ITEM_LAYERS_TLS_SLOTS, || None);
        }
        match &slots[slot] {
            Some((id, layers)) if *id == item_id => Some(layers.clone()),
            _ => None,
        }
    });
    if let Some(found) = hit {
        return found;
    }
    let cached = item_layers_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&item_id).cloned());
    let parsed = match cached {
        Some(found) => found,
        None => {
            let parsed = load_item_layers(item_id).map(Arc::new);
            if let Ok(mut map) = item_layers_cache().lock() {
                map.insert(item_id, parsed.clone());
            }
            parsed
        }
    };
    ITEM_LAYERS_TLS.with(|cell| {
        let mut slots = cell.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(ITEM_LAYERS_TLS_SLOTS, || None);
        }
        slots[slot] = Some((item_id, parsed.clone()));
    });
    parsed
}

fn load_item_layers(item_id: u16) -> Option<Vec<ItemIconLayer>> {
    let name = crate::minecraft_data::item_name_by_id(item_id as u32)?;
    let mut chain: Vec<IconRawModel> = Vec::new();
    let mut current = format!("item/{name}");
    for _ in 0..32 {
        if current.starts_with("builtin/") {
            break;
        }
        let Some(raw) = load_icon_raw(&current) else {
            break;
        };
        let parent = raw.parent.clone();
        chain.push(raw);
        match parent {
            Some(parent) => current = normalize_model_path(&parent),
            None => break,
        }
    }
    // Textures : racine → enfant (l'enfant surcharge).
    let mut textures: HashMap<String, String> = HashMap::new();
    for raw in chain.iter().rev() {
        for (k, v) in &raw.textures {
            textures.insert(k.clone(), v.clone());
        }
    }
    // `ItemModelGenerator.LAYERS` : on s'arrête à la première couche absente.
    let mut layers = Vec::new();
    for index in 0..5 {
        let key = format!("layer{index}");
        let Some(reference) = textures.get(&key) else {
            break;
        };
        let Some(texture) = resolve_icon_texture(reference, &textures) else {
            break;
        };
        layers.push(ItemIconLayer {
            texture: model_atlas_key(&texture),
            tint_index: index,
        });
    }
    (layers.len() >= 2).then_some(layers)
}

/// Id d'item d'un nom `item_layers:<id>`.
pub fn item_layers_id(name: &str) -> Option<u16> {
    name.strip_prefix(ITEM_LAYERS_PREFIX)?.parse().ok()
}

/// Nom synthétique d'une icône multi-couches, si l'item en a une.
pub fn item_layers_name(item_id: u16) -> Option<String> {
    item_icon_layers(item_id)?;
    Some(format!("{ITEM_LAYERS_PREFIX}{item_id}"))
}

/// Toutes les couches d'une icône multi-couches sont-elles chargées dans
/// l'atlas (`has` = `GuiRenderer::has_region`) ? Si une seule manque (overlay
/// d'œuf, liseré de cuir…), la clé synthétique est rejetée : `draw_item_layers`
/// ignorerait silencieusement la couche absente et l'icône serait incomplète
/// (les trous de la couche 0 laisseraient voir le fond de la case).
pub fn item_layers_available(item_id: u16, has: impl Fn(&str) -> bool) -> bool {
    item_icon_layers(item_id)
        .is_some_and(|layers| layers.iter().all(|l| has(&l.texture)))
}

/// Clés d'atlas candidates pour une pile (bloc **ou** item pur).
pub fn stack_icon_candidates(stack: ItemStack) -> Vec<(String, [f32; 4])> {
    stack_icon_candidates_tinted(stack, &crate::render::item_tint::ItemTintContext::new())
}

/// Variante de [`stack_icon_candidates`] avec un contexte de teinte
/// (`ItemColors` : cuir `display.color`, potion, carte remplie…).
pub fn stack_icon_candidates_tinted(
    stack: ItemStack,
    ctx: &crate::render::item_tint::ItemTintContext,
) -> Vec<(String, [f32; 4])> {
    if stack.is_empty() {
        return Vec::new();
    }
    if stack.item {
        item_icon_candidates_tinted(stack.id, ctx)
    } else {
        block_icon_candidates(stack.id)
    }
}

/// Variante de [`stack_icon_candidates`] avec les métadonnées NBT de la pile
/// et une entité porteuse explicite (`ItemFrameRenderer` : cadre = entité
/// `ItemFrame`, position et lacet du support).
pub fn stack_icon_candidates_meta_ctx(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    entity_override: Option<crate::render::item_properties::EntityOverride>,
) -> Vec<(String, [f32; 4])> {
    if stack.is_empty() {
        return Vec::new();
    }
    if stack.item {
        item_icon_candidates_tinted_meta_ctx(
            stack.id,
            meta,
            &crate::render::item_tint::ItemTintContext::from_meta(meta),
            entity_override,
        )
    } else {
        block_icon_candidates(stack.id)
    }
}

/// Variante de [`stack_icon_candidates_tinted`] utilisée par le **rendu GUI** :
/// un item à plusieurs couches (`item/generated`) est dessiné par la clé
/// synthétique `item_layers:<id>` (chaque couche reçoit sa teinte
/// `ItemColors`) avant les replis mono-texture.
pub fn stack_icon_candidates_layered(
    stack: ItemStack,
    ctx: &crate::render::item_tint::ItemTintContext,
) -> Vec<(String, [f32; 4])> {
    stack_icon_candidates_layered_meta(stack, None, ctx)
}

/// Variante de [`stack_icon_candidates_layered`] avec les métadonnées NBT de
/// la pile (boussole magnétisée, arbalète chargée…).
pub fn stack_icon_candidates_layered_meta(
    stack: ItemStack,
    meta: Option<&crate::minecraft_data::ItemMeta>,
    ctx: &crate::render::item_tint::ItemTintContext,
) -> Vec<(String, [f32; 4])> {
    if stack.is_empty() {
        return Vec::new();
    }
    if stack.item {
        if let Some(name) = item_layers_name(stack.id) {
            let mut out = vec![(name, WHITE)];
            out.extend(item_icon_candidates_tinted_meta(stack.id, meta, ctx));
            return out;
        }
        item_icon_candidates_tinted_meta(stack.id, meta, ctx)
    } else {
        block_icon_candidates(stack.id)
    }
}

/// Première clé candidate présente dans l'atlas (`has` teste la présence d'une
/// région, cf. `GuiRenderer::has_region`). `None` si même le repli manque.
pub fn first_present(
    candidates: &[(String, [f32; 4])],
    has: impl Fn(&str) -> bool,
) -> Option<(String, [f32; 4])> {
    candidates.iter().find(|(name, _)| has(name)).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemStack;
    use crate::world::chunk::BLOCK_STONE;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn item_candidates_start_with_item_texture() {
        data();
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let candidates = item_icon_candidates(diamond);
        assert_eq!(candidates[0].0, "minecraft_textures_item_diamond");
        assert_eq!(candidates[0].1, WHITE);
        // Le repli neutre ferme toujours la liste.
        assert_eq!(
            candidates.last().unwrap().0,
            crate::minecraft_data::ITEM_ICON_FALLBACK
        );
    }

    /// Intégration des propriétés d'items (`ItemProperties`) dans les clés
    /// d'atlas : horloge et boussole dynamiques selon le contexte publié.
    #[test]
    fn icones_horloge_et_boussole_dynamiques() {
        data();
        use crate::render::item_properties::{clear_context, set_context, ItemPropertyContext};
        let clock = crate::minecraft_data::item_id_by_name("clock").unwrap() as u16;
        let compass = crate::minecraft_data::item_id_by_name("compass").unwrap() as u16;
        let stack = |id| ItemStack::new_item(id, 1);
        let tint = crate::render::item_tint::ItemTintContext::new();
        clear_context();
        // Sans entité : frame 00 / compass_16 (comme avant le portage).
        assert_eq!(
            stack_icon_candidates_layered_meta(stack(clock), None, &tint)[0].0,
            "minecraft_textures_item_clock_00"
        );
        assert_eq!(
            stack_icon_candidates_layered_meta(stack(compass), None, &tint)[0].0,
            "minecraft_textures_item_compass_16"
        );
        // Contexte joueur au midi : l'horloge et la boussole restent des clés
        // d'atlas valides et changent selon l'état.
        let ctx = ItemPropertyContext {
            has_entity: true,
            entity_x: 0.5,
            entity_y: 100.0,
            entity_z: 0.5,
            entity_yaw_deg: 0.0,
            is_local_player: true,
            game_time: 10,
            day_time: 18000,
            natural_dimension: true,
            spawn_pos: [10, 100, 0],
            current_dimension: "minecraft:overworld".into(),
            last_death: None,
        };
        set_context(ctx);
        let clock_key = stack_icon_candidates_layered_meta(stack(clock), None, &tint)[0]
            .0
            .clone();
        assert!(clock_key.starts_with("minecraft_textures_item_clock_"), "{clock_key}");
        // Boussole magnétisée : même item, métadonnée transmise.
        let mut meta = crate::minecraft_data::ItemMeta::default();
        meta.set_lodestone([10, 100, 0], "minecraft:overworld");
        let key = stack_icon_candidates_layered_meta(stack(compass), Some(&meta), &tint)[0]
            .0
            .clone();
        assert!(key.starts_with("minecraft_textures_item_compass_"), "{key}");
        clear_context();
    }

    /// `ItemColors` sur l'icône d'item : cuir teinté de sa couleur par défaut
    /// (0xA06540), œuf de spawn teinté de son fond ; le reste reste blanc.
    #[test]
    fn item_candidates_apply_item_colors() {
        data();
        use crate::render::item_tint::{argb, ItemTintContext, DEFAULT_LEATHER_COLOR};
        let boots = crate::minecraft_data::item_id_by_name("leather_boots").unwrap() as u16;
        let candidates = item_icon_candidates(boots);
        assert_eq!(candidates[0].0, "minecraft_textures_item_leather_boots");
        assert_eq!(candidates[0].1, argb(DEFAULT_LEATHER_COLOR));
        assert_eq!(item_icon_tint(boots), Some(argb(DEFAULT_LEATHER_COLOR)));
        // Couleur de cuir personnalisée (`display.color`).
        let dyed = ItemTintContext::new().with_leather_color(0xFF0000);
        assert_eq!(
            item_icon_candidates_tinted(boots, &dyed)[0].1,
            argb(0x00FF_0000)
        );

        let egg = crate::minecraft_data::item_id_by_name("creeper_spawn_egg").unwrap() as u16;
        let candidates = item_icon_candidates(egg);
        assert_eq!(candidates[0].0, "minecraft_textures_item_spawn_egg");
        assert_eq!(candidates[0].1, argb(894731));

        // Potion / carte / flèche : texture dessinée non teintée (couche 1 ou
        // index 0 = `-1` dans `ItemColors`).
        for name in ["potion", "filled_map", "tipped_arrow", "diamond"] {
            let id = crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
            assert_eq!(item_icon_tint(id), None, "{name}");
            assert_eq!(item_icon_candidates(id)[0].1, WHITE, "{name}");
        }
    }

    #[test]
    fn block_item_candidates_fall_back_to_block_icon() {
        data();
        // La pierre n'a pas de texture d'item : la 1re candidate est l'icône du
        // bloc si le registre de rendu en a une (registre de test : vide →
        // repli neutre).
        let stone_item = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let stone_block = crate::minecraft_data::id_by_name("stone").unwrap();
        let registry_icon = crate::registry::icon(stone_block)
            .filter(|t| !t.is_empty())
            .map(|t| t.to_string());
        let candidates = item_icon_candidates(stone_item);
        assert_eq!(
            candidates[0].0,
            registry_icon
                .unwrap_or_else(|| { crate::minecraft_data::ITEM_ICON_FALLBACK.to_string() })
        );
        assert_ne!(candidates[0].0, "minecraft_textures_item_stone");
    }

    #[test]
    fn stack_candidates_respect_block_or_item_identity() {
        data();
        let diamond = crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16;
        let item_stack = ItemStack::new_item(diamond, 1);
        assert_eq!(
            stack_icon_candidates(item_stack)[0].0,
            "minecraft_textures_item_diamond"
        );
        let block_stack = ItemStack::new(BLOCK_STONE, 1);
        let candidates = stack_icon_candidates(block_stack);
        assert_ne!(candidates[0].0, "minecraft_textures_item_stone");
        assert!(stack_icon_candidates(ItemStack::EMPTY).is_empty());
    }

    /// Vitre : l'icône d'inventaire est le modèle **plat** `item/glass_pane`
    /// (`item/generated`, `layer0 = block/glass`), pas le poteau du modèle de
    /// bloc (`glass_pane_post`).
    #[test]
    fn glass_pane_inventory_icon_is_flat_glass() {
        data();
        let block = crate::minecraft_data::id_by_name("glass_pane").unwrap();
        let item = crate::minecraft_data::item_for_block(block).unwrap();
        assert_eq!(
            item_model_flat_icon(item).as_deref(),
            Some("minecraft_textures_block_glass")
        );
        let candidates = stack_icon_candidates(ItemStack::new(block, 1));
        assert_eq!(
            candidates[0].0, "minecraft_textures_block_glass",
            "première candidate = texture plate de la vitre"
        );
        let post = crate::registry::icon(block);
        if let Some(post) = post.filter(|t| !t.is_empty()) {
            assert!(
                candidates.iter().all(|(key, _)| key.as_str() != post),
                "le poteau de vitre ne doit pas être la première icône"
            );
        }
    }

    /// Lit : `BedRenderer.renderByItem` (niveau null) rend tête + pied
    /// ensemble, orientés `south`, le pied décalé d'un bloc — pas une seule
    /// moitié coupée.
    #[test]
    fn bed_inventory_icon_combines_head_and_foot() {
        data();
        let block = crate::minecraft_data::id_by_name("red_bed").unwrap();
        let model = icon_model(block).expect("modèle d'icône du lit");
        let single = crate::world::block_model::code_model(
            "red_bed",
            &[
                ("facing".to_string(), "south".to_string()),
                ("part".to_string(), "head".to_string()),
            ],
        )
        .expect("tête de lit");
        let single_faces: usize = single.boxes.iter().map(|b| b.faces.len()).sum();
        assert!(
            model.faces.len() > single_faces,
            "l'icône du lit doit contenir tête ET pied ({} faces vs {single_faces})",
            model.faces.len()
        );
        assert!(
            model
                .faces
                .iter()
                .all(|f| f.texture == "minecraft_textures_entity_bed_red"),
            "texture du lit rouge"
        );
        // Le pied est décalé de −1 bloc en Z par rapport à la tête : l'emprise
        // couvre deux blocs de long (et non un seul).
        let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
        for face in &model.faces {
            for corner in face.corners {
                min_x = min_x.min(corner[0]);
                max_x = max_x.max(corner[0]);
                min_z = min_z.min(corner[2]);
                max_z = max_z.max(corner[2]);
            }
        }
        let span = (max_x - min_x).max(max_z - min_z);
        assert!(span > 0.75, "emprise du lit combinée trop petite : {span}");
        // L'icône projetée reste dans la case 16×16 (display `template_bed`).
        let rect = [0.0, 0.0, 16.0, 16.0];
        let (min, max) = projected_bbox(&model, rect);
        assert!(
            min[0] > -2.0 && max[0] < 18.0 && min[1] > -2.0 && max[1] < 18.0,
            "lit projeté hors case : {min:?}..{max:?}"
        );
    }

    #[test]
    fn first_present_picks_first_available() {
        let candidates = vec![
            ("a".to_string(), WHITE),
            ("b".to_string(), WHITE),
            ("c".to_string(), WHITE),
        ];
        // La première clé réellement présente dans l'atlas gagne.
        assert_eq!(
            first_present(&candidates, |n| n == "a").map(|c| c.0),
            Some("a".to_string())
        );
        assert_eq!(
            first_present(&candidates, |n| n == "b" || n == "c").map(|c| c.0),
            Some("b".to_string())
        );
        assert_eq!(first_present(&candidates, |_| false), None);
        assert_eq!(
            first_present(&candidates, |n| n != "x").map(|c| c.0),
            Some("a".to_string())
        );
    }

    fn standard_display() -> GuiDisplay {
        GuiDisplay {
            rotation: [30.0, 225.0, 0.0],
            translation: [0.0; 3],
            scale: [0.625; 3],
            block_light: true,
        }
    }

    fn projected_bbox(model: &IconModel, rect: [f32; 4]) -> ([f32; 2], [f32; 2]) {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for face in &model.faces {
            for corner in face.corners {
                let p = model.display.project(rect, corner);
                min = [min[0].min(p[0]), min[1].min(p[1])];
                max = [max[0].max(p[0]), max[1].max(p[1])];
            }
        }
        (min, max)
    }

    /// `GuiGraphics.renderItem` + `ItemRenderer.render` : un cube standard
    /// (30°/225°, échelle 0.625) mesure 14.14×15.73 px dans une case de 16 px,
    /// centré — et non 16×16 comme l'ancien cube isométrique.
    #[test]
    fn gui_display_projects_vanilla_cube_margins() {
        let display = standard_display();
        let rect = [0.0, 0.0, 16.0, 16.0];
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for x in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                for z in [0.0, 1.0] {
                    let p = display.project(rect, [x, y, z]);
                    min = [min[0].min(p[0]), min[1].min(p[1])];
                    max = [max[0].max(p[0]), max[1].max(p[1])];
                }
            }
        }
        // Constantes de la transformation : R = Rx(30°)·Ry(225°), S = 0.625.
        assert!((min[0] - 0.928_932).abs() < 1.0e-3, "x min {}", min[0]);
        assert!((max[0] - 15.071_068).abs() < 1.0e-3, "x max {}", max[0]);
        assert!((min[1] - 0.134_339).abs() < 1.0e-3, "y min {}", min[1]);
        assert!((max[1] - 15.865_661).abs() < 1.0e-3, "y max {}", max[1]);
        assert!((max[0] - min[0] - 14.142_136).abs() < 1.0e-3);
        assert!((max[1] - min[1] - 15.731_322).abs() < 1.0e-3);
        // Marge horizontale ~0.93 px, verticale ~0.13 px (Vanilla).
        assert!(min[0] > 0.5 && max[0] < 15.5);
        // Icône centrée dans la case : (min+max)/2 = 8 px sur les deux axes.
        assert!(((min[0] + max[0]) * 0.5 - 8.0).abs() < 1.0e-3);
        assert!(((min[1] + max[1]) * 0.5 - 8.0).abs() < 1.0e-3);
        // Elle ne remplit pas la case (pas d'icône « compressée » 16×16) :
        // marges horizontale ≥ 0.9 px et verticale ≥ 0.13 px.
        assert!(min[0] >= 0.9 && 16.0 - max[0] >= 0.9);
        assert!(min[1] >= 0.13 && 16.0 - max[1] >= 0.13);

        // Même projection dans une case agrandie (GUI scale 2) : l'icône
        // occupe exactement deux fois la taille, avec des marges doublées.
        let big = [10.0, 20.0, 32.0, 32.0];
        let mut bmin = [f32::INFINITY; 2];
        let mut bmax = [f32::NEG_INFINITY; 2];
        for x in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                for z in [0.0, 1.0] {
                    let p = display.project(big, [x, y, z]);
                    bmin = [bmin[0].min(p[0]), bmin[1].min(p[1])];
                    bmax = [bmax[0].max(p[0]), bmax[1].max(p[1])];
                }
            }
        }
        assert!(((bmax[0] - bmin[0]) - 2.0 * 14.142_136).abs() < 1.0e-3);
        assert!(((bmax[1] - bmin[1]) - 2.0 * 15.731_322).abs() < 1.0e-3);
        assert!(((bmin[0] + bmax[0]) * 0.5 - 26.0).abs() < 1.0e-3);
        // Marges ×2 : 1.858 px à gauche, 0.269 px en haut.
        assert!((bmin[0] - (10.0 + 2.0 * 0.928_932)).abs() < 1.0e-3);
        assert!((bmax[1] - (20.0 + 32.0 - 2.0 * 0.134_339)).abs() < 1.0e-3);
    }

    /// Lumière diffuse GUI de 1.20.1 (`minecraft_mix_light`) : pour un bloc
    /// blanc, Vanilla donne dessus ≈ 1.0, gauche ≈ 0.650, droite ≈ 0.400
    /// (`Inventory item shading`, 21w10a–1.21.11 : #FCFCFC / #A3A3A3 / #656565).
    #[test]
    fn gui_display_lighting_matches_vanilla_white_block() {
        let display = standard_display();
        // Gauche = face est (normale +X), droite = face nord (normale -Z).
        let top = display.light([0.0, 1.0, 0.0]);
        let left = display.light([1.0, 0.0, 0.0]);
        let right = display.light([0.0, 0.0, -1.0]);
        assert!((top - 1.0).abs() < 0.002, "dessus {top}");
        assert!((left - 0.650_5).abs() < 0.005, "gauche {left}");
        assert!((right - 0.400_4).abs() < 0.005, "droite {right}");
        // Faces avant : est (gauche) et nord (droite) ; ouest/sud cachées.
        assert!(display.is_front_facing([1.0, 0.0, 0.0]));
        assert!(display.is_front_facing([0.0, 0.0, -1.0]));
        assert!(display.is_front_facing([0.0, 1.0, 0.0]));
        assert!(!display.is_front_facing([-1.0, 0.0, 0.0]));
        assert!(!display.is_front_facing([0.0, 0.0, 1.0]));
    }

    /// Luminance d'un côté de pierre : la texture sRGB est échantillonnée en
    /// linéaire, mais le facteur (teinte × lumière) doit être converti en
    /// linéaire **avant** multiplication. Sans cela, `0.65` sRGB appliqué en
    /// linéaire ressort à ~0.85 sRGB (icônes délavées).
    #[test]
    fn stone_side_luminance_matches_vanilla() {
        let stone = image::open("assets/minecraft/textures/block/stone.png")
            .unwrap()
            .to_rgba8();
        let texel = stone.get_pixel(0, 0)[0] as f32 / 255.0;
        let light = standard_display().light([1.0, 0.0, 0.0]);
        assert!((light - 0.650_5).abs() < 0.005);
        let decode = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let encode = |c: f32| {
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };
        // Multiplication Vanilla (texture et facteurs en sRGB).
        let vanilla = texel * light;
        // Notre pipeline : facteur converti en linéaire avant multiplication.
        let ours = encode(decode(texel) * decode(light));
        assert!(
            (ours - vanilla).abs() * 255.0 <= 5.0,
            "pierre écart {} niveaux",
            (ours - vanilla).abs() * 255.0
        );
        // L'ancien calcul (facteur sRGB multiplié en linéaire) était ~20
        // niveaux plus clair : c'est le « délavé » signalé.
        let old = encode(decode(texel) * light);
        assert!((old - vanilla).abs() * 255.0 > 10.0);

        // Face du dessus (lumière 1.0) : la pierre source 0x8F reste 0x8F.
        let top_light = standard_display().light([0.0, 1.0, 0.0]);
        let top = encode(decode(texel) * decode(top_light));
        assert!(
            (top - texel).abs() * 255.0 < 0.5,
            "dessus {:.0} vs source {:.0}",
            top * 255.0,
            texel * 255.0
        );
        // Face gauche : ~91/255 (Vanilla gamma 93) — nettement plus sombre que
        // la texture source, et pas délavée vers le blanc.
        let side_255 = ours * 255.0;
        assert!(
            (side_255 - 91.0).abs() <= 5.0,
            "pierre côté {side_255:.0}"
        );
        assert!(side_255 < texel * 255.0 - 30.0);
        // Face droite (normale -Z, lumière 0.400) : ~54/255.
        let right_light = standard_display().light([0.0, 0.0, -1.0]);
        assert!((right_light - 0.400_4).abs() < 0.005);
        let right_255 = encode(decode(texel) * decode(right_light)) * 255.0;
        assert!(
            (right_255 - 54.0).abs() <= 5.0,
            "pierre droite {right_255:.0}"
        );
        assert!(right_255 < side_255);
    }

    /// Directions des deux lumières GUI de 1.20.1, calculées par les matrices
    /// exactes de `GlStateManager.setupGui3DDiffuseLighting` (JOML
    /// `rotationYXZ(1.0821041, 3.2375858, 0) · rotateYXZ(-π/8, 2.3561945, 0)`)
    /// et `setupGuiFlatDiffuseLighting` (`scale(1,-1,1) · rotateY(-π/8) ·
    /// rotateX(2.3561945)`), appliquées à `(±0.2, 1, ∓0.7)` puis normalisées.
    #[test]
    fn gui_diffuse_light_directions_match_reference() {
        let (l0, l1) = gui_side_lights();
        let expected0 = [-0.933_439_3, 0.262_694_7, -0.244_300_2];
        let expected1 = [-0.103_571_4, 0.976_606_8, 0.188_446_4];
        for (got, want) in [(l0, expected0), (l1, expected1)] {
            for i in 0..3 {
                assert!(
                    (got[i] - want[i]).abs() < 1.0e-5,
                    "lumière 3D {got:?} vs {want:?}"
                );
            }
        }
        let (f0, f1) = gui_flat_lights();
        let expected0 = [-0.222_519_0, 0.171_498_6, 0.959_725_8];
        let expected1 = [-0.215_012_1, 0.971_825_3, 0.096_567_8];
        for (got, want) in [(f0, expected0), (f1, expected1)] {
            for i in 0..3 {
                assert!(
                    (got[i] - want[i]).abs() < 1.0e-5,
                    "lumière plate {got:?} vs {want:?}"
                );
            }
        }
    }

    /// `ItemTransform.Deserializer` : translation JSON × 0.0625 (bornée ±5),
    /// échelle bornée ±4.
    #[test]
    fn gui_display_parses_translation_and_scale() {
        let json = serde_json::json!({
            "rotation": [30.0, 225.0, 0.0],
            "translation": [0.0, 2.5, 0.0],
            "scale": [0.625, 0.625, 0.625]
        });
        let display = parse_gui_display(&json);
        assert_eq!(display.rotation, [30.0, 225.0, 0.0]);
        assert_eq!(display.translation, [0.0, 2.5 * 0.0625, 0.0]);
        assert_eq!(display.scale, [0.625; 3]);
        let clamped = parse_gui_display(&serde_json::json!({
            "translation": [100.0, -100.0, 0.0],
            "scale": [9.0, -9.0, 1.0]
        }));
        assert_eq!(clamped.translation, [5.0, -5.0, 0.0]);
        assert_eq!(clamped.scale, [4.0, -4.0, 1.0]);
    }

    /// Le modèle d'icône suit `item/<nom>.json` (comme `ItemRenderer.getModel`)
    /// et son `display.gui` : cube 30/225, escalier/clôture 135, herbe avec
    /// overlay teinté (tintindex 0).
    #[test]
    fn block_icon_models_use_item_display_transform() {
        data();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let model = icon_model(stone).expect("modèle de pierre");
        assert_eq!(model.display.rotation, [30.0, 225.0, 0.0]);
        assert_eq!(model.display.scale, [0.625; 3]);
        assert_eq!(model.faces.len(), 6);
        let (min, max) = projected_bbox(&model, [0.0, 0.0, 16.0, 16.0]);
        assert!((max[0] - min[0] - 14.142_136).abs() < 1.0e-3);
        assert!((max[1] - min[1] - 15.731_322).abs() < 1.0e-3);

        let stairs = crate::minecraft_data::id_by_name("oak_stairs").unwrap();
        let stairs = icon_model(stairs).expect("modèle d'escalier");
        assert_eq!(stairs.display.rotation, [30.0, 135.0, 0.0]);
        let fence = crate::minecraft_data::id_by_name("oak_fence").unwrap();
        let fence = icon_model(fence).expect("modèle de clôture d'inventaire");
        assert_eq!(fence.display.rotation, [30.0, 135.0, 0.0]);
        // `block/fence_inventory` : quatre poteaux + barres, pas le poteau
        // unique du blockstate par défaut.
        assert!(fence.faces.len() > 6, "faces {}", fence.faces.len());

        let grass = crate::minecraft_data::id_by_name("grass_block").unwrap();
        let grass = icon_model(grass).expect("modèle d'herbe");
        // Overlay latéral (`grass_block_side_overlay`) : tintindex 0.
        assert!(grass
            .faces
            .iter()
            .any(|f| f.tint_index == 0 && f.normal[1].abs() < 0.1));
    }

    /// `builtin/generated` (torche, hopper) : icône plate, pas de modèle 3D.
    #[test]
    fn flat_block_items_have_no_3d_icon_model() {
        data();
        for name in ["torch", "hopper"] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(icon_model(id).is_none(), "{name}");
            assert!(block_model_icon_name(id).is_none(), "{name}");
        }
    }

    /// `ItemModelGenerator.LAYERS` : l'œuf porte deux couches teintées
    /// séparément, fond (index 0) et taches (index 1).
    #[test]
    fn spawn_egg_icon_has_two_tinted_layers() {
        data();
        use crate::render::item_tint::{
            argb, item_color_by_name, ItemTintContext, NO_TINT,
        };
        let egg = crate::minecraft_data::item_id_by_name("creeper_spawn_egg").unwrap() as u16;
        let layers = item_icon_layers(egg).expect("deux couches");
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].texture, "minecraft_textures_item_spawn_egg");
        assert_eq!(layers[1].texture, "minecraft_textures_item_spawn_egg_overlay");
        let name = crate::minecraft_data::item_name_by_id(egg as u32).unwrap();
        let ctx = ItemTintContext::new();
        assert_eq!(item_color_by_name(name, 0, &ctx), 894731); // fond creeper
        assert_eq!(item_color_by_name(name, 1, &ctx), 0); // taches noires
        assert_eq!(
            crate::render::item_tint::rgb(item_color_by_name(name, 0, &ctx)),
            Some(argb(894731))
        );
        assert_eq!(
            crate::render::item_tint::rgb(item_color_by_name(name, 1, &ctx)),
            Some(argb(0))
        );
        // La clé GUI synthétique passe avant la texture plate mono-couche.
        let stack = ItemStack::new_item(egg, 1);
        let candidates = stack_icon_candidates_layered(stack, &ctx);
        assert_eq!(candidates[0].0, format!("{ITEM_LAYERS_PREFIX}{egg}"));
        assert_eq!(candidates[0].1, WHITE);
        assert!(item_layers_available(egg, |n| {
            n == layers[0].texture || n == layers[1].texture
        }));
        assert!(
            !item_layers_available(egg, |n| n == layers[0].texture),
            "overlay absent : clé synthétique rejetée"
        );
        assert!(!item_layers_available(egg, |_| false));
        assert_eq!(item_layers_id(&candidates[0].0), Some(egg));

        // Pixels : la texture de base a des **trous transparents** à
        // l'emplacement des taches ; sans la couche overlay, le fond de la
        // case apparaît à travers l'œuf (« se confond avec le derrière »).
        // La couche 1 remplit ces trous avec la couleur des taches.
        let base_img = image::open("assets/minecraft/textures/item/spawn_egg.png")
            .unwrap()
            .to_rgba8();
        let overlay = image::open("assets/minecraft/textures/item/spawn_egg_overlay.png")
            .unwrap()
            .to_rgba8();
        let mut holes = 0;
        let mut base_pixels = 0;
        let mut spot_pixels = 0;
        for (x, y, pixel) in overlay.enumerate_pixels() {
            let base = base_img.get_pixel(x, y);
            if pixel[3] > 0 {
                spot_pixels += 1;
                if base[3] == 0 {
                    // Trou de la couche 0 : rempli uniquement par l'overlay.
                    holes += 1;
                    assert_eq!(base[3], 0);
                }
            } else if base[3] > 0 {
                base_pixels += 1;
            }
        }
        assert!(base_pixels > 0, "couche de base vide");
        assert!(spot_pixels > 0, "aucun pixel de tache");
        assert!(
            holes > 0,
            "la base n'a aucun trou : l'overlay ne serait pas nécessaire"
        );
        // Couleur d'une tache : `texture overlay × ItemColors(1)` (vache :
        // gris 0xA1A1A1), distincte du fond sombre 0x443626 de la couche 0.
        let cow = crate::minecraft_data::item_id_by_name("cow_spawn_egg").unwrap() as u16;
        let cow_name = crate::minecraft_data::item_name_by_id(cow as u32).unwrap();
        let cow_bg = argb(item_color_by_name(cow_name, 0, &ctx));
        let cow_spot = argb(item_color_by_name(cow_name, 1, &ctx));
        let mut visible_spot = false;
        for (x, y, pixel) in overlay.enumerate_pixels() {
            if pixel[3] == 0 || base_img.get_pixel(x, y)[3] != 0 {
                continue;
            }
            let tinted = [
                pixel[0] as f32 / 255.0 * cow_spot[0],
                pixel[1] as f32 / 255.0 * cow_spot[1],
                pixel[2] as f32 / 255.0 * cow_spot[2],
            ];
            assert!(pixel[3] == 255, "tache opaque");
            assert!(tinted != [cow_bg[0], cow_bg[1], cow_bg[2]]);
            if tinted.iter().any(|c| *c > 0.1) {
                visible_spot = true;
            }
        }
        assert!(visible_spot, "aucune tache colorée visible");
        // Le liseré n'est jamais teinté pour le cuir (`-1` = blanc).
        let boots = crate::minecraft_data::item_id_by_name("leather_boots").unwrap() as u16;
        let boots_layers = item_icon_layers(boots).expect("deux couches");
        assert_eq!(boots_layers[0].texture, "minecraft_textures_item_leather_boots");
        assert_eq!(
            boots_layers[1].texture,
            "minecraft_textures_item_leather_boots_overlay"
        );
        let boots_name = crate::minecraft_data::item_name_by_id(boots as u32).unwrap();
        assert_eq!(item_color_by_name(boots_name, 1, &ctx), NO_TINT);
    }

    /// Composition réelle des deux couches d'un œuf (même ordre que
    /// `draw_item_layers`) : couche 0 teintée par `backgroundColor` (index 0),
    /// couche 1 (taches) par `highlightColor` (index 1). Les taches doivent
    /// ressortir sur le corps, et surtout **ne pas** laisser voir le fond gris
    /// de la case (`generic_54.png`) à travers les trous de `spawn_egg.png`,
    /// ce qui était le cas de l'ancienne icône mono-couche.
    #[test]
    fn spawn_egg_layers_compose_spots_over_body() {
        data();
        use crate::render::item_tint::{argb, item_color_by_name, ItemTintContext};
        let ctx = ItemTintContext::new();
        fn decode(c: f32) -> f32 {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        fn encode(c: f32) -> f32 {
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        }
        let base = image::open("assets/minecraft/textures/item/spawn_egg.png")
            .unwrap()
            .to_rgba8();
        let overlay = image::open("assets/minecraft/textures/item/spawn_egg_overlay.png")
            .unwrap()
            .to_rgba8();
        // Fond de case `generic_54.png` (gris 0x8B) sous l'icône.
        let slot = decode(0x8B as f32 / 255.0);
        let compose = |layer0: [f32; 3], layer1: [f32; 3]| {
            let mut out = vec![[0.0f32; 3]; (base.width() * base.height()) as usize];
            for (i, (b, o)) in base.pixels().zip(overlay.pixels()).enumerate() {
                let a0 = b[3] as f32 / 255.0;
                let a1 = o[3] as f32 / 255.0;
                for c in 0..3 {
                    let l0 = decode(b[c] as f32 / 255.0) * decode(layer0[c]);
                    let l1 = decode(o[c] as f32 / 255.0) * decode(layer1[c]);
                    // `push_quad` : mélange src-alpha en linéaire sur le fond
                    // de case, puis la swapchain sRGB ré-encode.
                    let dst = l0 * a0 + slot * (1.0 - a0);
                    let lin = l1 * a1 + dst * (1.0 - a1);
                    out[i][c] = encode(lin);
                }
            }
            out
        };

        // Creeper : corps vert 0x0DA70B, taches noires (highlight 0).
        let egg = crate::minecraft_data::item_id_by_name("creeper_spawn_egg").unwrap() as u16;
        let name = crate::minecraft_data::item_name_by_id(egg as u32).unwrap();
        let body_tint = argb(item_color_by_name(name, 0, &ctx));
        let spot_tint = argb(item_color_by_name(name, 1, &ctx));
        let pixels = compose(
            [body_tint[0], body_tint[1], body_tint[2]],
            [spot_tint[0], spot_tint[1], spot_tint[2]],
        );
        let mut body_green = 0;
        let mut dark_spots = 0;
        for (i, (b, o)) in base.pixels().zip(overlay.pixels()).enumerate() {
            let px = pixels[i];
            if b[3] == 255 && o[3] == 0 {
                // Corps : vert dominant (la teinte de fond est bien appliquée).
                if px[1] > px[0] + 0.2 && px[1] > px[2] + 0.2 {
                    body_green += 1;
                }
            }
            if b[3] == 0 && o[3] == 255 {
                // Tache : noire (la couche 1 est teintée séparément), et très
                // différente du gris de case 0x8B.
                assert!(px.iter().all(|c| *c < 0.1), "tache {px:?}");
                assert!(
                    px[1] < 0x8B as f32 / 255.0 - 0.4,
                    "tache confondue avec le fond {px:?}"
                );
                dark_spots += 1;
            }
        }
        assert!(body_green > 0, "aucun pixel de corps vert");
        assert!(dark_spots > 0, "aucune tache noire composée");

        // Vache : corps brun 0x443626, taches gris clair 0xA1A1A1 → la couche
        // de taches prend bien `highlightColor`, pas la couleur du fond.
        let cow = crate::minecraft_data::item_id_by_name("cow_spawn_egg").unwrap() as u16;
        let name = crate::minecraft_data::item_name_by_id(cow as u32).unwrap();
        let body = argb(item_color_by_name(name, 0, &ctx));
        let spot = argb(item_color_by_name(name, 1, &ctx));
        assert_ne!(body, spot);
        let pixels = compose([body[0], body[1], body[2]], [spot[0], spot[1], spot[2]]);
        let mut body_px = None;
        let mut spot_px = None;
        for (i, (b, o)) in base.pixels().zip(overlay.pixels()).enumerate() {
            if b[3] == 255 && o[3] == 0 {
                body_px.get_or_insert(pixels[i]);
            }
            if b[3] == 0 && o[3] == 255 {
                spot_px.get_or_insert(pixels[i]);
            }
        }
        let body_px = body_px.expect("corps");
        let spot_px = spot_px.expect("tache");
        assert!(
            body_px[0] > body_px[1] && body_px[1] > body_px[2],
            "corps brun {body_px:?}"
        );
        assert!(
            (spot_px[0] - spot_px[1]).abs() < 0.02
                && (spot_px[1] - spot_px[2]).abs() < 0.02
                && spot_px[0] > 0.2,
            "tache grise (highlightColor) {spot_px:?}"
        );
        assert!(
            (spot_px[0] - body_px[0]).abs() > 0.15,
            "tache et fond confondus {spot_px:?} / {body_px:?}"
        );
    }

    /// Potions / flèche trempée : liquide (`layer0`) teinté, bouteille/pointe
    /// (`layer1`) non teintée.
    #[test]
    fn potion_icon_layers_keep_bottle_untinted() {
        data();
        use crate::render::item_tint::{item_color_by_name, ItemTintContext, NO_TINT};
        let ctx = ItemTintContext::new();
        let potion = crate::minecraft_data::item_id_by_name("potion").unwrap() as u16;
        let layers = item_icon_layers(potion).expect("deux couches");
        assert_eq!(layers[0].texture, "minecraft_textures_item_potion_overlay");
        assert_eq!(layers[1].texture, "minecraft_textures_item_potion");
        let name = crate::minecraft_data::item_name_by_id(potion as u32).unwrap();
        assert_eq!(item_color_by_name(name, 1, &ctx), NO_TINT);
        assert_eq!(
            item_color_by_name(name, 0, &ctx),
            crate::render::item_tint::potion_color(&ctx)
        );

        let arrow = crate::minecraft_data::item_id_by_name("tipped_arrow").unwrap() as u16;
        let layers = item_icon_layers(arrow).expect("deux couches");
        assert_eq!(layers[0].texture, "minecraft_textures_item_tipped_arrow_head");
        assert_eq!(layers[1].texture, "minecraft_textures_item_tipped_arrow_base");
    }

    /// Coins `FaceInfo` de Vanilla : ordre CCW vu de l'extérieur et normale
    /// sortante (base du mapping UV de `FaceBakery`).
    #[test]
    fn model_icon_box_corners_match_face_info() {
        use crate::world::chunk::Face;
        let corners = box_face_corners([0.0, 0.0, 0.0], [16.0, 16.0, 16.0], Face::South);
        assert_eq!(corners[0], [0.0, 16.0, 16.0]);
        assert_eq!(corners[1], [0.0, 0.0, 16.0]);
        assert_eq!(corners[2], [16.0, 0.0, 16.0]);
        assert_eq!(corners[3], [16.0, 16.0, 16.0]);
        assert_eq!(face_normal(&corners), [0.0, 0.0, 1.0]);
        let top = box_face_corners([0.0, 0.0, 0.0], [16.0, 16.0, 16.0], Face::Up);
        assert!(top.iter().all(|c| c[1] == 16.0));
        assert_eq!(face_normal(&top), [0.0, 1.0, 0.0]);
        // UV par défaut : u1/v1, u1/v2, u2/v2, u2/v1 (rotation 0).
        let (uv_min, uv_max, local) = face_uv(
            [0.0, 0.0, 16.0, 16.0],
            0,
            UvRect::new(0, 0, 16, 16, 4096, 4096),
        );
        assert_eq!(local, [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
        assert!(uv_min[0] < uv_max[0] && uv_min[1] < uv_max[1]);
    }

    /// Noms synthétiques de modèle : id décodé, modèle absent → aucun quad
    /// (repli plat) sans panique.
    #[test]
    fn model_icon_names_and_empty_model() {
        assert_eq!(block_model_icon_id("block_model_icon:42"), Some(42));
        assert_eq!(block_model_icon_id("block_icon:42"), None);
        assert_eq!(block_model_icon_id("block_model_icon:x"), None);
        if crate::minecraft_data::block_count() == 0 {
            assert!(block_model_icon_name(BLOCK_STONE).is_none());
        }
        assert!(block_model_icon_quads(u16::MAX, [0.0, 0.0, 16.0, 16.0]).is_empty());
    }

    /// Noms synthétiques `block_icon:<id>` : reconnus sans atlas, rejetés sinon.
    #[test]
    fn block_icon_names_roundtrip() {
        assert_eq!(block_icon_id("block_icon:42"), Some(42));
        assert_eq!(block_icon_id("minecraft_textures_block_stone"), None);
        assert_eq!(block_icon_id("block_icon:not_a_number"), None);
        assert_eq!(block_icon_id("block_icon:"), None);
        // Registre non construit en test : aucune icône de cube legacy.
        if !crate::registry::is_ready() {
            assert!(block_icon_faces(BLOCK_STONE).is_none());
            assert!(block_icon_name(BLOCK_STONE).is_none());
        }
    }

    /// Les textures d'items et le repli sont bien des fichiers d'`assets`
    /// (chargés dans l'atlas au démarrage).
    #[test]
    fn icon_files_exist_for_item_textures() {
        data();
        for name in [
            "diamond",
            "wooden_sword",
            "clock_00",
            "spawn_egg",
            "golden_apple",
        ] {
            assert!(
                std::path::Path::new("assets/minecraft/textures/item")
                    .join(format!("{name}.png"))
                    .exists(),
                "texture item/{name}.png manquante"
            );
        }
        assert!(
            std::path::Path::new("assets/minecraft/textures/misc/unknown_server.png").exists(),
            "icône de repli manquante"
        );
    }

    /// Overrides `crossbow.json` : pulling prioritaire, puis charged
    /// flèche/fusée (`ItemProperties` + seuils 0.58/1.0).
    #[test]
    fn crossbow_icons_follow_state() {
        data();
        let crossbow = crate::minecraft_data::item_id_by_name("crossbow").unwrap() as u16;
        let base = crate::minecraft_data::item_icon(crossbow);
        // Repos, non chargée : icône standby.
        assert_eq!(
            item_icon_for_state(crossbow, None, false, 0, 0, 25),
            base
        );
        // Armement : remaining 25 (pull 3/25), puis 14 (pull 14/25 = .56),
        // 10 (15/25 = .6) et 3 (25/25 = 1).
        assert!(item_icon_for_state(crossbow, None, true, 25, 28, 25).ends_with("crossbow_pulling_0"));
        assert!(item_icon_for_state(crossbow, None, true, 10, 28, 25).ends_with("crossbow_pulling_1"));
        assert!(item_icon_for_state(crossbow, None, true, 3, 28, 25).ends_with("crossbow_pulling_2"));
        // Chargée avec une flèche puis une fusée.
        let mut arrow = crate::minecraft_data::ItemMeta {
            charged: true,
            ..Default::default()
        };
        arrow.add_charged_projectile("minecraft:arrow", 1);
        assert!(item_icon_for_state(crossbow, Some(&arrow), false, 0, 0, 25)
            .ends_with("crossbow_arrow"));
        let mut rocket = crate::minecraft_data::ItemMeta {
            charged: true,
            ..Default::default()
        };
        rocket.add_charged_projectile("minecraft:firework_rocket", 1);
        assert!(item_icon_for_state(crossbow, Some(&rocket), false, 0, 0, 25)
            .ends_with("crossbow_firework"));
    }

    /// Overrides `bow.json` : seuils 0.65/0.9 sur `(duration − remaining)/20`.
    #[test]
    fn bow_icons_follow_pull() {
        data();
        let bow = crate::minecraft_data::item_id_by_name("bow").unwrap() as u16;
        assert_eq!(item_icon_for_state(bow, None, false, 0, 0, 25), crate::minecraft_data::item_icon(bow));
        // remaining 71988 -> pull 0.6 ; 71986 -> 0.7 ; 71980 -> 1.0.
        assert!(item_icon_for_state(bow, None, true, 71988, 72000, 25).ends_with("bow_pulling_0"));
        assert!(item_icon_for_state(bow, None, true, 71986, 72000, 25).ends_with("bow_pulling_1"));
        assert!(item_icon_for_state(bow, None, true, 71980, 72000, 25).ends_with("bow_pulling_2"));
    }

    /// Caches TLS des icônes : même `Arc` sur un succès du cache thread-local,
    /// évictions direct-mapped sans confusion d'identifiants, et succès `None`
    /// (modèle plat) également mémorisé.
    #[test]
    fn caches_tls_icones_et_couches_identiques() {
        data();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let dirt = crate::minecraft_data::id_by_name("dirt").unwrap();
        let a = icon_model(stone);
        let b = icon_model(stone);
        assert!(a.is_some(), "modèle de pierre");
        assert!(Arc::ptr_eq(a.as_ref().unwrap(), b.as_ref().unwrap()));
        // Un second bloc remplit un autre créneau, puis on revient au premier.
        let c = icon_model(dirt);
        assert!(c.is_some());
        let a2 = icon_model(stone);
        assert!(Arc::ptr_eq(a.as_ref().unwrap(), a2.as_ref().unwrap()));
        // Modèle plat : cache négatif cohérent.
        let torch = crate::minecraft_data::id_by_name("torch").unwrap();
        assert!(icon_model(torch).is_none());
        assert!(icon_model(torch).is_none());

        // Couches d'un œuf de spawn : Arc identique, puis un autre item.
        let egg = crate::minecraft_data::item_id_by_name("zombie_spawn_egg").unwrap() as u16;
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let l1 = item_icon_layers(egg);
        let l2 = item_icon_layers(egg);
        if let (Some(x), Some(y)) = (&l1, &l2) {
            assert!(Arc::ptr_eq(x, y), "cache TLS des couches");
        }
        let _ = item_icon_layers(coal);
        let l3 = item_icon_layers(egg);
        assert_eq!(l1.is_some(), l3.is_some());
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches d'icônes
    /// de blocs et de couches d'items, verrou global + SipHash contre cache
    /// TLS direct-mapped. `cargo test ... bench_caches_icones_items_tls -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_caches_icones_items_tls() {
        use std::time::Instant;
        data();
        let names = [
            "stone",
            "dirt",
            "grass_block",
            "cobblestone",
            "oak_planks",
            "oak_log",
            "sand",
            "gravel",
            "glass",
            "bricks",
            "oak_leaves",
            "iron_block",
            "gold_block",
            "diamond_block",
            "coal_block",
            "redstone_block",
        ];
        let block_ids: Vec<u16> = names
            .iter()
            .filter_map(|n| crate::minecraft_data::id_by_name(n))
            .collect();
        assert!(block_ids.len() >= 8);
        for &id in &block_ids {
            let _ = icon_model(id);
        }
        let old_icon: Mutex<HashMap<u16, Option<Arc<IconModel>>>> = Mutex::new(
            block_ids
                .iter()
                .map(|&id| (id, icon_model(id)))
                .collect(),
        );
        let item_names = [
            "zombie_spawn_egg",
            "creeper_spawn_egg",
            "skeleton_spawn_egg",
            "potion",
            "leather_helmet",
            "leather_chestplate",
            "leather_leggings",
            "leather_boots",
            "coal",
            "diamond",
            "stick",
            "apple",
            "bread",
            "iron_ingot",
            "gold_ingot",
            "emerald",
        ];
        let item_ids: Vec<u16> = item_names
            .iter()
            .filter_map(|n| crate::minecraft_data::item_id_by_name(n).map(|v| v as u16))
            .collect();
        assert!(item_ids.len() >= 8);
        for &id in &item_ids {
            let _ = item_icon_layers(id);
        }
        let old_layers: Mutex<HashMap<u16, Option<Arc<Vec<ItemIconLayer>>>>> = Mutex::new(
            item_ids
                .iter()
                .map(|&id| (id, item_icon_layers(id)))
                .collect(),
        );
        const N: usize = 200_000;
        let mut best_old_icon = f64::MAX;
        let mut best_new_icon = f64::MAX;
        let mut best_old_layers = f64::MAX;
        let mut best_new_layers = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                let id = block_ids[i % block_ids.len()];
                let v = old_icon.lock().unwrap().get(&id).cloned();
                std::hint::black_box(v);
            }
            best_old_icon = best_old_icon.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let id = block_ids[i % block_ids.len()];
                std::hint::black_box(icon_model(id));
            }
            best_new_icon = best_new_icon.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let id = item_ids[i % item_ids.len()];
                let v = old_layers.lock().unwrap().get(&id).cloned();
                std::hint::black_box(v);
            }
            best_old_layers = best_old_layers.min(t.elapsed().as_secs_f64() * 1000.0);

            let t = Instant::now();
            for i in 0..N {
                let id = item_ids[i % item_ids.len()];
                std::hint::black_box(item_icon_layers(id));
            }
            best_new_layers = best_new_layers.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench caches icônes items TLS] {N} recherches icône bloc : verrou global + SipHash {best_old_icon:.3} ms → TLS {best_new_icon:.3} ms (×{:.2}) ; couches item : {best_old_layers:.3} ms → {best_new_layers:.3} ms (×{:.2})",
            best_old_icon / best_new_icon.max(1e-9),
            best_old_layers / best_new_layers.max(1e-9),
        );
        assert!(best_new_icon < best_old_icon);
        assert!(best_new_layers < best_old_layers);
    }

    /// Faces du modèle 3D des `BlockItem` : cube plein (une texture, 6 faces),
    /// herbe (textures multiples + surcouche teintée), modèle plat
    /// (`builtin/generated`) et entité (`builtin/entity`) exclus.
    #[test]
    fn block_item_faces_cube_multi_textures_et_exclusions() {
        data();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let stone_faces = block_item_faces(stone).expect("pierre : cube 3D");
        assert_eq!(stone_faces.len(), 6);
        for face in &stone_faces {
            assert_eq!(face.texture, "minecraft_textures_block_stone");
            assert_eq!(face.tint, [1.0; 3]);
            for uv in face.uv {
                assert!(uv[0] >= 0.0 && uv[0] <= 1.0 && uv[1] >= 0.0 && uv[1] <= 1.0);
            }
            assert_eq!(face.corners.len(), 4);
        }
        // `grass_block` : 6 faces de base + 4 faces de surcouche herbe.
        let grass = crate::minecraft_data::id_by_name("grass_block").unwrap();
        let grass_faces = block_item_faces(grass).expect("herbe : modèle 3D");
        assert_eq!(grass_faces.len(), 10);
        let textures: std::collections::BTreeSet<&str> =
            grass_faces.iter().map(|f| f.texture.as_str()).collect();
        assert!(textures.contains("minecraft_textures_block_grass_block_top"));
        assert!(textures.contains("minecraft_textures_block_grass_block_side_overlay"));
        assert!(textures.contains("minecraft_textures_block_dirt"));
        // Haut et surcouche portent `tintindex: 0` (teinte biome) ; la terre
        // (`tintindex` absent) reste blanche même sans registre de rendu.
        let dirt = grass_faces
            .iter()
            .find(|f| f.texture == "minecraft_textures_block_dirt")
            .unwrap();
        assert_eq!(dirt.tint, [1.0; 3]);
        // Modèle plat et modèle d'entité : pas de géométrie de bloc.
        let torch = crate::minecraft_data::id_by_name("torch").unwrap();
        assert!(block_item_faces(torch).is_none(), "torche : icône plate");
        let chest = crate::minecraft_data::id_by_name("chest").unwrap();
        assert!(block_item_faces(chest).is_none(), "coffre : builtin/entity");
    }
    /// Le cache des quads d'icônes de blocs renvoie exactement le calcul direct
    /// pour plusieurs blocs et rectangles, et se renouvelle quand le rectangle
    /// change (mise à l'échelle GUI / redimensionnement).
    #[test]
    fn block_model_icon_quads_cache_equivaut_au_calcul_direct() {
        data();
        // Atteint y compris sans atlas installé (les deux chemins sont vides) :
        // aucun résultat vide ne doit empoisonner le cache.
        for id in [
            crate::minecraft_data::id_by_name("stone").unwrap_or(u16::MAX),
            u16::MAX,
        ] {
            for rect in [[0.0, 0.0, 16.0, 16.0], [10.0, 4.0, 32.0, 32.0]] {
                let cached = block_model_icon_quads(id, rect);
                let direct = block_model_icon_quads_uncached(id, rect);
                assert_eq!(cached, direct, "id {id} rect {rect:?}");
                let again = block_model_icon_quads(id, rect);
                assert_eq!(again, direct);
            }
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 54 icônes d'inventaire sur
    /// 30 frames — recalcul direct contre cache thread-local. Installe un
    /// atlas synthétique si nécessaire (processus du bench uniquement).
    #[test]
    #[ignore]
    fn bench_block_model_icon_quads_cache() {
        data();
        let ids: Vec<u16> = [
            "stone",
            "dirt",
            "grass_block",
            "cobblestone",
            "oak_planks",
            "oak_log",
            "sand",
            "gravel",
            "glass",
            "bricks",
        ]
        .iter()
        .filter_map(|n| crate::minecraft_data::id_by_name(n))
        .collect();
        assert!(!ids.is_empty());
        if !crate::world::mesher::atlas::texture_atlas_ready() {
            let mut map = crate::render::atlas_dynamic::UvMap::default();
            for &id in &ids {
                if let Some(model) = icon_model(id) {
                    for face in &model.faces {
                        map.entry(face.texture.clone())
                            .or_insert(crate::render::atlas_dynamic::UvRect {
                                u_min: 0.0,
                                v_min: 0.0,
                                u_max: 1.0 / 16.0,
                                v_max: 1.0 / 16.0,
                            });
                    }
                }
            }
            crate::world::mesher::set_texture_atlas(map);
        }
        let rects: Vec<[f32; 4]> = (0..54)
            .map(|i| {
                let x = (i % 9) as f32 * 18.0 + 4.0;
                let y = (i / 9) as f32 * 18.0 + 4.0;
                [x, y, 16.0, 16.0]
            })
            .collect();
        let frames = 30usize;
        let mut best_direct = f64::MAX;
        let mut best_cached = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for _ in 0..frames {
                for (slot, rect) in rects.iter().enumerate() {
                    let q = block_model_icon_quads_uncached(ids[slot % ids.len()], *rect);
                    std::hint::black_box(&q);
                }
            }
            best_direct = best_direct.min(t.elapsed().as_secs_f64() * 1000.0 / frames as f64);
            let t = std::time::Instant::now();
            for _ in 0..frames {
                for (slot, rect) in rects.iter().enumerate() {
                    let q = block_model_icon_quads(ids[slot % ids.len()], *rect);
                    std::hint::black_box(&q);
                }
            }
            best_cached = best_cached.min(t.elapsed().as_secs_f64() * 1000.0 / frames as f64);
        }
        println!(
            "[ICONES] 54 icônes/frame : direct {best_direct:.3} ms → cache {best_cached:.3} ms (×{:.2})",
            best_direct / best_cached.max(1e-9)
        );
        assert!(best_cached < best_direct);
    }

    /// Icône d'item **kelp** (222) : modèle `item/kelp` (`item/generated`,
    /// `layer0 = minecraft:item/kelp`) mono-couche → première candidate
    /// `minecraft_textures_item_kelp`, sans passer par les couches ni par
    /// l'icône du bloc `kelp`.
    #[test]
    fn kelp_item_icon_uses_item_texture() {
        data();
        let kelp = crate::minecraft_data::item_id_by_name("kelp").unwrap() as u16;
        assert_eq!(kelp, 222);
        assert_eq!(
            crate::minecraft_data::item_icon(kelp),
            "minecraft_textures_item_kelp"
        );
        assert_eq!(
            item_model_flat_icon(kelp).as_deref(),
            Some("minecraft_textures_item_kelp")
        );
        assert!(item_icon_layers(kelp).is_none(), "kelp : une seule couche");
        let stack = ItemStack::new_item(kelp, 64);
        let tint = crate::render::item_tint::ItemTintContext::new();
        let candidates = stack_icon_candidates_layered_meta(stack, None, &tint);
        assert_eq!(candidates[0].0, "minecraft_textures_item_kelp");
        assert_eq!(candidates[0].1, WHITE);
        assert_eq!(item_icon_candidates(kelp)[0].0, "minecraft_textures_item_kelp");
    }

}
