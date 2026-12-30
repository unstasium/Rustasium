// world/block_model.rs - Parseur de modèles de blocs JSON (format Minecraft Java)
//
// Minecraft décrit la géométrie des blocs non-cubiques (escaliers, dalles,
// herbes/fleurs en croix, etc.) dans des fichiers `assets/minecraft/models/block/*.json`.
// Chaque modèle peut hériter d'un `parent` (chaîne d'héritage), surcharger des
// `textures`, et définir une liste d'`elements` (boîtes `from`/`to` en unités 0..16).
//
// Ce module résout la chaîne d'héritage, la substitution de variables de texture
// (`#all`, `#side`…), puis expose des boîtes prêtes à être maillées.
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// ─────────────────────────── Structures JSON brutes ───────────────────────────

#[derive(Deserialize, Default)]
struct RawModel {
    parent: Option<String>,
    #[serde(default)]
    textures: HashMap<String, String>,
    elements: Option<Vec<RawElement>>,
}

#[derive(Deserialize)]
struct RawElement {
    from: [f32; 3],
    to: [f32; 3],
    #[serde(default)]
    rotation: Option<RawRotation>,
    faces: HashMap<String, RawFace>,
    #[serde(default)]
    shade: Option<bool>,
}

#[derive(Deserialize, Clone)]
struct RawRotation {
    origin: [f32; 3],
    axis: String,
    angle: f32,
    #[serde(default)]
    rescale: Option<bool>,
}

#[derive(Deserialize)]
struct RawFace {
    #[serde(default)]
    uv: Option<[f32; 4]>,
    texture: String,
    #[serde(default)]
    cullface: Option<String>,
    #[serde(default)]
    tintindex: Option<i32>,
    /// Rotation UV de la face (`BlockFaceUV.rotation`) : 0/90/180/270.
    #[serde(default)]
    rotation: Option<i32>,
}

// ─────────────────────────── Structures résolues ─────────────────────────────

/// Rotation d'un élément de modèle (autour d'un axe, avec rescale optionnel).
#[derive(Debug, Clone)]
pub struct ModelRotation {
    pub origin: [f32; 3],
    /// 0 = X, 1 = Y, 2 = Z
    pub axis: u8,
    pub angle: f32,
    pub rescale: bool,
}

/// Une face résolue : direction (0..5), UV (0..16) et nom d'atlas de la texture.
#[derive(Debug, Clone)]
pub struct ModelFace {
    /// Direction de face, même indexation que `Face` (North=0..Up=5)
    pub dir: u8,
    /// UV dans l'espace modèle [u1, v1, u2, v2] (0..16)
    pub uv: [f32; 4],
    /// Nom de la texture dans l'atlas dynamique (ex: `minecraft_textures_block_oak_planks`)
    pub texture: String,
    /// Rotation UV (`BlockFaceUV.rotation / 90`, 0..3) : décale l'index des
    /// 4 coins UV comme `BlockFaceUV.getShiftedIndex`.
    pub rotation: u8,
    /// Cache thread-safe de l'UV résolue dans l'atlas global, rempli au
    /// premier maillage réussi. Évite un hachage `HashMap<String, UvRect>` par
    /// face et par bloc pour les modèles non cubiques (le même `ModelFace` est
    /// partagé par tous les blocs d'une variante via `Arc<ResolvedModel>`).
    /// Un échec (atlas pas encore installé) n'est pas mémoïsé.
    pub cached_uv: std::sync::OnceLock<crate::render::atlas_dynamic::UvRect>,
}

/// Rotation UV d'une face, normalisée en quarts de tour (0..3).
fn uv_rotation_quarters(degrees: i32) -> u8 {
    match degrees.rem_euclid(360) {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => 0,
    }
}

/// `BlockBehaviour.OffsetType` 1.20.1 (offset déterministe des plantes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetType {
    None,
    Xz,
    Xyz,
}

/// Table 1.20.1 des blocs à `offsetType` (extraits de `Blocks.java`) :
/// herbes/fleurs/fougères/bambou/pousses… (`XZ`), `grass`/`fern`/
/// `small_dripleaf` (`XYZ`).
pub fn offset_type(block_name: &str) -> OffsetType {
    match block_name {
        "grass" | "fern" | "small_dripleaf" => OffsetType::Xyz,
        "allium" | "azure_bluet" | "bamboo" | "bamboo_sapling" | "blue_orchid"
        | "cornflower" | "crimson_roots" | "dandelion" | "hanging_roots" | "large_fern"
        | "lilac" | "lily_of_the_valley" | "mangrove_propagule" | "nether_sprouts"
        | "orange_tulip" | "oxeye_daisy" | "peony" | "pink_tulip" | "pitcher_plant"
        | "pointed_dripstone" | "poppy" | "red_tulip" | "rose_bush" | "sunflower"
        | "tall_grass" | "tall_seagrass" | "torchflower" | "warped_roots"
        | "white_tulip" | "wither_rose" => OffsetType::Xz,
        _ => OffsetType::None,
    }
}

/// `Block.getMaxHorizontalOffset` / `getMaxVerticalOffset` (surchargés par
/// `pointed_dripstone` et `small_dripleaf`).
fn max_offsets(block_name: &str) -> (f32, f32) {
    match block_name {
        "pointed_dripstone" => (0.125, 0.2),
        "small_dripleaf" => (0.25, 0.1),
        _ => (0.25, 0.2),
    }
}

/// Calcule l'offset Vanilla à partir des paramètres résolus (type + bornes).
#[inline]
fn plant_offset_from(kind: OffsetType, max_h: f32, max_v: f32, x: i32, z: i32) -> [f32; 3] {
    if kind == OffsetType::None {
        return [0.0; 3];
    }
    let seed = crate::world::gen::rng::mth_get_seed(x, 0, z);
    let horizontal = |v: u64| {
        ((((v & 15) as f32) / 15.0 - 0.5) * 0.5).clamp(-max_h, max_h)
    };
    let dx = horizontal(seed);
    let dz = horizontal(seed >> 8);
    let dy = if kind == OffsetType::Xyz {
        ((((seed >> 4) & 15) as f32) / 15.0 - 1.0) * max_v
    } else {
        0.0
    };
    [dx, dy, dz]
}

/// Offset de modèle Vanilla (`BlockBehaviour.Properties.offsetType`) :
/// hash `Mth.getSeed(x, 0, z)`, X/Z dans ±maxHorizontal, Y dans [-maxV, 0]
/// (`XYZ` seulement). Résultat en blocs.
pub fn plant_offset(block_name: &str, x: i32, z: i32) -> [f32; 3] {
    let kind = offset_type(block_name);
    if kind == OffsetType::None {
        return [0.0; 3];
    }
    let (max_h, max_v) = max_offsets(block_name);
    plant_offset_from(kind, max_h, max_v, x, z)
}

/// Paramètres `(offsetType, maxHorizontal, maxVertical)` d'un bloc, précompilés
/// dans une table dense `block_id -> info` : le mesher appelait `offset_type`
/// et `max_offsets` (correspondances de chaînes) pour chaque bloc non cubique
/// émis.
#[derive(Clone, Copy)]
struct PlantOffsetInfo {
    kind: OffsetType,
    max_h: f32,
    max_v: f32,
}

static PLANT_OFFSET_TABLE: OnceLock<Vec<PlantOffsetInfo>> = OnceLock::new();

/// Offset d'un bloc par son **id** (table dense, sans nom ni comparaison de
/// chaînes). Repli sur le calcul par nom tant que les données ne sont pas
/// installées.
#[inline]
pub fn plant_offset_for_id(block_id: u16, x: i32, z: i32) -> [f32; 3] {
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return plant_offset(crate::minecraft_data::block_name(block_id), x, z);
    }
    let table = PLANT_OFFSET_TABLE.get_or_init(|| {
        (0..count)
            .map(|b| {
                let name = crate::minecraft_data::block_name(b as u16);
                let kind = offset_type(name);
                let (max_h, max_v) = max_offsets(name);
                PlantOffsetInfo { kind, max_h, max_v }
            })
            .collect()
    });
    let info = table.get(block_id as usize).copied().unwrap_or(PlantOffsetInfo {
        kind: OffsetType::None,
        max_h: 0.25,
        max_v: 0.2,
    });
    plant_offset_from(info.kind, info.max_h, info.max_v, x, z)
}

/// Une boîte du modèle (unités 0..16).
#[derive(Debug, Clone)]
pub struct ModelBox {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub rotation: Option<ModelRotation>,
    pub faces: Vec<ModelFace>,
    /// `elements[].shade` (défaut `true`) : `false` désactive l'ombrage
    /// directionnel Vanilla (`ModelBlockRenderer`), ex. torches, croix,
    /// chaînes, tripwire…
    pub shade: bool,
}

/// Modèle résolu prêt à être maillé.
#[derive(Debug, Clone, Default)]
pub struct ResolvedModel {
    pub boxes: Vec<ModelBox>,
}

static GLOBAL_MODELS: OnceLock<HashMap<u16, ResolvedModel>> = OnceLock::new();

/// Enregistre les modèles de blocs (une fois, au démarrage).
pub fn set_block_models(models: HashMap<u16, ResolvedModel>) {
    let _ = GLOBAL_MODELS.set(models);
}

/// Récupère le modèle résolu d'un bloc (None pour les cubes → greedy meshing).
pub fn block_model(id: u16) -> Option<&'static ResolvedModel> {
    GLOBAL_MODELS.get()?.get(&id)
}

// ─────────────────────────── Résolution ──────────────────────────────────────

fn models_dir() -> PathBuf {
    Path::new("./assets/minecraft/models").to_path_buf()
}

/// Normalise un nom de modèle : enlève le namespace `minecraft:`.
fn normalize(name: &str) -> String {
    name.strip_prefix("minecraft:").unwrap_or(name).to_string()
}

/// Charge le JSON brut d'un modèle (sans résoudre le parent).
fn load_raw(name: &str) -> Option<RawModel> {
    let path = models_dir().join(format!("{}.json", normalize(name)));
    let data = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str::<RawModel>(&data).ok()
}

/// Construit le modèle résolu d'un nom (`block/oak_stairs`, `minecraft:block/slab`…).
pub fn load_block_model(name: &str) -> Option<ResolvedModel> {
    // 1. Remonter la chaîne d'héritage : enfant -> ... -> racine
    let mut chain: Vec<RawModel> = Vec::new();
    let mut current = normalize(name);
    let mut guard = 0;
    loop {
        let raw = load_raw(&current)?;
        let parent = raw.parent.clone();
        chain.push(raw);
        guard += 1;
        if guard > 32 {
            break;
        }
        match parent {
            Some(p) => current = p,
            None => break,
        }
    }

    // 2. Fusionner les textures : de la racine vers l'enfant (l'enfant surcharge).
    let mut textures: HashMap<String, String> = HashMap::new();
    for raw in chain.iter().rev() {
        for (k, v) in &raw.textures {
            textures.insert(k.clone(), v.clone());
        }
    }

    // 3. Trouver les éléments : le premier (en partant de l'enfant) qui en définit.
    let raw_elements = chain.iter().find_map(|m| m.elements.as_ref());

    let mut boxes = Vec::new();
    if let Some(elements) = raw_elements {
        for el in elements {
            let mut faces = Vec::new();
            for (dir_name, face) in &el.faces {
                let dir = match face_dir_index(dir_name) {
                    Some(d) => d,
                    None => continue,
                };
                // Résoudre la variable de texture (#xxx) puis le chemin de fichier
                let resolved = resolve_texture(&face.texture, &textures);
                let atlas = match resolved {
                    Some(t) => atlas_name(&t),
                    None => continue,
                };
                let uv = face.uv.unwrap_or([0.0, 0.0, 16.0, 16.0]);
                faces.push(ModelFace {
                    dir,
                    uv,
                    texture: atlas,
                    rotation: uv_rotation_quarters(face.rotation.unwrap_or(0)),
                    cached_uv: std::sync::OnceLock::new(),
                });
            }
            if faces.is_empty() {
                continue;
            }
            let rotation = el.rotation.as_ref().map(|r| ModelRotation {
                origin: r.origin,
                axis: match r.axis.as_str() {
                    "x" => 0,
                    "z" => 2,
                    _ => 1, // y par défaut
                },
                angle: r.angle,
                rescale: r.rescale.unwrap_or(false),
            });
            boxes.push(ModelBox {
                from: el.from,
                to: el.to,
                rotation,
                faces,
                shade: el.shade.unwrap_or(true),
            });
        }
    }

    Some(ResolvedModel { boxes })
}

/// Résout une référence `#var` (possiblement chaînée) vers un chemin complet.
fn resolve_texture(reference: &str, textures: &HashMap<String, String>) -> Option<String> {
    let mut key = reference.to_string();
    for _ in 0..8 {
        if let Some(rest) = key.strip_prefix('#') {
            match textures.get(rest) {
                Some(v) => key = v.clone(),
                None => return None,
            }
        } else {
            return Some(key);
        }
    }
    Some(key)
}

/// Convertit `minecraft:block/oak_planks` en nom d'entrée d'atlas.
fn atlas_name(texture: &str) -> String {
    let path = texture.strip_prefix("minecraft:").unwrap_or(texture);
    format!("minecraft_textures_{}", path.replace('/', "_"))
}

/// Index de direction (cohérent avec `Face` : North=0, South=1, West=2, East=3, Down=4, Up=5).
fn face_dir_index(name: &str) -> Option<u8> {
    Some(match name {
        "north" => 0,
        "south" => 1,
        "west" => 2,
        "east" => 3,
        "down" => 4,
        "up" => 5,
        _ => return None,
    })
}

// ─────────────────────────── Blockstates ─────────────────────────────────────

#[derive(Deserialize)]
struct RawBlockstate {
    variants: Option<HashMap<String, VariantValue>>,
    multipart: Option<Vec<RawMultiPart>>,
}

/// Entrée `multipart` : `apply` (un ou plusieurs modèles) sous condition
/// `when` optionnelle (clôtures, murets, vitres…).
#[derive(Deserialize)]
struct RawMultiPart {
    apply: VariantValue,
    #[serde(default)]
    when: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum VariantValue {
    One(Variant),
    Many(Vec<Variant>),
}

#[derive(Deserialize)]
struct Variant {
    model: String,
}

/// Score d'une clé de variante (`"facing=east,half=bottom"`) contre les
/// propriétés d'un état : `Some(nb de paires satisfaites)` si **toutes** les
/// paires de la clé existent dans l'état, `None` sinon. Même règle que le
/// mesher (`mesher::models::variant_key_score`) : une clé vide matche tout.
fn key_score(key: &str, props: &[(String, String)]) -> Option<usize> {
    if key.is_empty() {
        return Some(0);
    }
    let mut n = 0usize;
    for pair in key.split(',') {
        let (k, v) = pair.split_once('=')?;
        if !props.iter().any(|(pn, pv)| pn == k && pv == v) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

/// Renvoie le nom du modèle par défaut d'un bloc depuis son blockstate
/// (`assets/minecraft/blockstates/<bloc>.json`).
///
/// Variante choisie : celle qui correspond le **mieux à l'état par défaut** du
/// bloc (`default_state`, propriétés de `blocks.json`), tie-break
/// lexicographique — déterministe. C'est le modèle que le registre de rendu
/// utilise pour classer le bloc (cube plein / modèle) et pour l'icône ; pour la
/// neige, cela évite de tomber sur `layers=8` (`snow_block`, cube plein) qui
/// ferait classer la couche de neige en cube.
///
/// Blocs **multipart** (clôtures, murets, vitres) : le premier `apply` sert de
/// modèle représentatif — il n'est pas cubique, ce qui classe bien le bloc en
/// `Kind::Model` ; le mesher, lui, sélectionne les parties par état
/// (`mesher::models`).
///
/// Sans registre d'états (données non chargées) : repli documenté sur la dalle
/// basse (`type=bottom`), l'escalier droit bas (`shape=straight`), sinon la
/// première clé triée.
pub fn default_model(block_name: &str) -> Option<String> {
    let path = Path::new("./assets/minecraft/blockstates").join(format!("{}.json", block_name));
    let data = std::fs::read_to_string(&path).ok()?;
    let bs: RawBlockstate = serde_json::from_str(&data).ok()?;
    let variants = match bs.variants {
        Some(v) if !v.is_empty() => v,
        _ => {
            // Bloc multipart : premier modèle du premier `apply`.
            let parts = bs.multipart?;
            let first = parts.first()?;
            let variant = match &first.apply {
                VariantValue::One(v) => v,
                VariantValue::Many(list) => list.first()?,
            };
            return Some(variant.model.clone());
        }
    };

    // Propriétés de l'état par défaut du bloc (vide sans registre).
    let props: Vec<(String, String)> = crate::minecraft_data::id_by_name(block_name)
        .map(crate::world::block::default_state)
        .map(|state| crate::world::block::state_properties(state).to_vec())
        .unwrap_or_default();

    let mut best: Option<(usize, &String)> = None;
    for key in variants.keys() {
        let score = if props.is_empty() {
            // Repli : dalle basse puis escalier droit bas, sinon 0.
            if key.contains("type=bottom") {
                2
            } else if key.contains("shape=straight") && key.contains("half=bottom") {
                1
            } else {
                0
            }
        } else {
            match key_score(key, &props) {
                Some(s) => s,
                None => continue,
            }
        };
        if best.map_or(true, |(s, k)| score > s || (score == s && key < k)) {
            best = Some((score, key));
        }
    }
    let (_, key) = best?;
    let chosen = variants.get(key)?;
    let variant = match chosen {
        VariantValue::One(v) => v,
        VariantValue::Many(list) => list.first()?,
    };
    Some(variant.model.clone())
}

// ─────────── Connexions des barrières, murets et vitres (updateShape) ────────
//
// Vanilla recalcule les propriétés de connexion des barrières
// (`north`/`east`/`south`/`west`), des murets (`up` + hauteur `low`/`tall` des
// côtés) et des vitres/barreaux à chaque changement de voisinage
// (`Block.updateShape`). Le moteur ne rejoue pas ces mises à jour : le mesher
// (multipart) et la physique (formes de collision) calculent donc un **état
// virtuel connecté** depuis les états voisins, avec les règles exactes de
// MCP-Reborn 1.20.1 :
//   - `FenceBlock.connectsTo` / `isSameFence` ;
//   - `WallBlock.connectsTo` + `updateSides` / `shouldRaisePost` ;
//   - `IronBarsBlock.attachsTo` ;
//   - `Block.isExceptionForConnection` / `Block.isFaceFull`, et les ensembles
//     de tags FENCES / WOODEN_FENCES / WALLS / WALL_POST_OVERRIDE (1.20.1,
//     reproduits par nom — `VanillaBlockTagsProvider` de MCP-Reborn).
//
// L'état virtuel est un **vrai** ID d'état du même bloc : il sert directement
// au multipart (`mesher::models`) et aux formes `blockCollisionShapes`.

use crate::world::block::{block_of_state, property, state_with_over};
use crate::world::chunk::Face;

/// Marge des comparaisons de coordonnées (formes alignées sur 1/16).
const CONNECT_EPS: f32 = 1.0e-4;

/// Famille à connexions horizontales (sous-classes Vanilla).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectFamily {
    /// `FenceBlock` : tous les `*_fence` (bois + `nether_brick_fence`).
    Fence,
    /// `WallBlock` : tous les `*_wall`.
    Wall,
    /// `IronBarsBlock` : `iron_bars` et les `*_pane` (verre teinté compris).
    Bars,
}

/// Informations de connexion dérivées du nom d'un bloc (tags 1.20.1).
///
/// Regroupées dans une seule table dense `id de bloc -> drapeaux` pour éviter
/// de rejouer `block_name` + suffixes à chaque voisin de barrière, muret ou
/// vitre dans `connected_state` (mesher et collisions).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ConnectInfo {
    family: Option<ConnectFamily>,
    exception: bool,
    fence: bool,
    wooden_fence: bool,
    wall: bool,
    bars: bool,
    fence_gate: bool,
    wall_post_override: bool,
}

/// Calcul direct des informations de connexion depuis le nom Prismarine.
fn connect_info_slow(block_id: u16) -> ConnectInfo {
    let name = crate::minecraft_data::block_name(block_id);
    let fence = name.ends_with("_fence");
    let wall = name.ends_with("_wall");
    let bars = name == "iron_bars" || name.ends_with("_pane");
    let family = if fence {
        Some(ConnectFamily::Fence)
    } else if wall {
        Some(ConnectFamily::Wall)
    } else if bars {
        Some(ConnectFamily::Bars)
    } else {
        None
    };
    let exception = name.ends_with("_leaves")
        || matches!(
            name,
            "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin"
        )
        || name == "shulker_box"
        || name.ends_with("_shulker_box");
    let wooden_fence = fence && name != "nether_brick_fence";
    let fence_gate = name.ends_with("_fence_gate");
    let wall_post_override = matches!(
        name,
        "torch" | "soul_torch" | "redstone_torch" | "tripwire"
    ) || name.ends_with("_pressure_plate")
        || (name.ends_with("_sign") && !name.contains("hanging"))
        || name.ends_with("_banner");
    ConnectInfo {
        family,
        exception,
        fence,
        wooden_fence,
        wall,
        bars,
        fence_gate,
        wall_post_override,
    }
}

/// Table dense `id de bloc -> ConnectInfo`, construite une fois après
/// chargement des données Prismarine (jamais figée vide avant installation).
static CONNECT_INFO_TABLE: std::sync::OnceLock<Vec<ConnectInfo>> =
    std::sync::OnceLock::new();

#[inline]
fn connect_info(block_id: u16) -> ConnectInfo {
    if crate::world::block::is_installed() {
        let table = CONNECT_INFO_TABLE.get_or_init(|| {
            (0..crate::minecraft_data::block_count())
                .map(|b| connect_info_slow(b as u16))
                .collect()
        });
        if let Some(&info) = table.get(block_id as usize) {
            return info;
        }
    }
    connect_info_slow(block_id)
}

/// Famille de connexion d'un bloc (`None` = bloc sans `updateShape`).
pub fn connect_family(block_id: u16) -> Option<ConnectFamily> {
    connect_info(block_id).family
}

/// Table dense `état → famille à connexions` (`ConnectFamily`) : évite
/// `block_of_state` + `block_name` (suffixes `_fence`/`_wall`/`_pane`) à chaque
/// voxel du mesher et des collisions.
static STATE_CONNECT_FAMILY: std::sync::OnceLock<Vec<Option<ConnectFamily>>> =
    std::sync::OnceLock::new();

#[inline]
pub fn state_connect_family(state: u16) -> Option<ConnectFamily> {
    let count = crate::world::block::state_count();
    if count == 0 {
        return connect_family(block_of_state(state));
    }
    let table = STATE_CONNECT_FAMILY.get_or_init(|| {
        (0..count)
            .map(|s| connect_family(block_of_state(s as u16)))
            .collect()
    });
    if table.len() == count {
        if let Some(&family) = table.get(state as usize) {
            return family;
        }
    }
    connect_family(block_of_state(state))
}

/// Face opposée (le voisin nous tourne sa face opposée à la direction qui mène
/// à lui).
fn opposite(dir: Face) -> Face {
    match dir {
        Face::North => Face::South,
        Face::South => Face::North,
        Face::West => Face::East,
        Face::East => Face::West,
        Face::Down => Face::Up,
        Face::Up => Face::Down,
    }
}

/// Axe (0=X, 1=Y, 2=Z) et sens positif d'une face.
fn face_axis(dir: Face) -> (usize, bool) {
    match dir {
        Face::East => (0, true),
        Face::West => (0, false),
        Face::Up => (1, true),
        Face::Down => (1, false),
        Face::South => (2, true),
        Face::North => (2, false),
    }
}

/// Les deux axes perpendiculaires à `axis`.
fn other_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// Bornes uniques triées des boîtes sur un axe, ramenées à [0, 1].
fn axis_coords(boxes: &[[f32; 6]], axis: usize) -> Vec<f32> {
    let mut coords: Vec<f32> = vec![0.0, 1.0];
    for b in boxes {
        coords.push(b[axis].clamp(0.0, 1.0));
        coords.push(b[axis + 3].clamp(0.0, 1.0));
    }
    coords.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    coords.dedup_by(|a, b| (*a - *b).abs() < CONNECT_EPS);
    coords
}

/// L'union de `boxes` couvre-t-elle tout le cube unité ? (cellules
/// élémentaires de la grille des bornes — exact pour des unions de boîtes.)
fn boxes_cover_cube(boxes: &[[f32; 6]]) -> bool {
    if boxes.is_empty() {
        return false;
    }
    // Rejet O(n) avant les allocations de `axis_coords` : une union qui ne
    // couvre pas tout le cube sur un axe ne peut pas le recouvrir.
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for b in boxes {
        for a in 0..3 {
            lo[a] = lo[a].min(b[a]);
            hi[a] = hi[a].max(b[a + 3]);
        }
    }
    if lo.iter().zip(hi.iter()).any(|(l, h)| *l > CONNECT_EPS || *h < 1.0 - CONNECT_EPS) {
        return false;
    }
    let xs = axis_coords(boxes, 0);
    let ys = axis_coords(boxes, 1);
    let zs = axis_coords(boxes, 2);
    for i in 0..xs.len().saturating_sub(1) {
        for j in 0..ys.len().saturating_sub(1) {
            for k in 0..zs.len().saturating_sub(1) {
                let c = [
                    (xs[i] + xs[i + 1]) * 0.5,
                    (ys[j] + ys[j + 1]) * 0.5,
                    (zs[k] + zs[k + 1]) * 0.5,
                ];
                if !boxes.iter().any(|b| {
                    b[0] <= c[0]
                        && c[0] <= b[3]
                        && b[1] <= c[1]
                        && c[1] <= b[4]
                        && b[2] <= c[2]
                        && c[2] <= b[5]
                }) {
                    return false;
                }
            }
        }
    }
    true
}

/// Les projections de `boxes` sur le plan perpendiculaire à `axis` couvrent-
/// elles tout [0, 1]² ? (cellules élémentaires de la grille des bornes.)
fn projections_cover(boxes: &[[f32; 6]], axis: usize) -> bool {
    let (u, v) = other_axes(axis);
    let us = axis_coords(boxes, u);
    let vs = axis_coords(boxes, v);
    for i in 0..us.len().saturating_sub(1) {
        for j in 0..vs.len().saturating_sub(1) {
            let (u0, u1) = (us[i], us[i + 1]);
            let (v0, v1) = (vs[j], vs[j + 1]);
            if u1 - u0 < CONNECT_EPS || v1 - v0 < CONNECT_EPS {
                continue;
            }
            let cu = (u0 + u1) * 0.5;
            let cv = (v0 + v1) * 0.5;
            let covered = boxes
                .iter()
                .any(|b| b[u] <= cu && cu <= b[u + 3] && b[v] <= cv && cv <= b[v + 3]);
            if !covered {
                return false;
            }
        }
    }
    true
}

/// Le prisme `test` est-il entièrement couvert par l'union `boxes` ?
/// (cellules élémentaires de la grille `test ∪ boxes`, bornée à `test`.)
fn box_covered(test: &[f32; 6], boxes: &[[f32; 6]]) -> bool {
    let mut coords = [Vec::new(), Vec::new(), Vec::new()];
    for a in 0..3 {
        coords[a].push(test[a]);
        coords[a].push(test[a + 3]);
        for b in boxes {
            coords[a].push(b[a].clamp(test[a], test[a + 3]));
            coords[a].push(b[a + 3].clamp(test[a], test[a + 3]));
        }
        coords[a].sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        coords[a].dedup_by(|x, y| (*x - *y).abs() < CONNECT_EPS);
    }
    for i in 0..coords[0].len().saturating_sub(1) {
        for j in 0..coords[1].len().saturating_sub(1) {
            for k in 0..coords[2].len().saturating_sub(1) {
                let c = [
                    (coords[0][i] + coords[0][i + 1]) * 0.5,
                    (coords[1][j] + coords[1][j + 1]) * 0.5,
                    (coords[2][k] + coords[2][k + 1]) * 0.5,
                ];
                if !boxes.iter().any(|b| {
                    b[0] <= c[0]
                        && c[0] <= b[3]
                        && b[1] <= c[1]
                        && c[1] <= b[4]
                        && b[2] <= c[2]
                        && c[2] <= b[5]
                }) {
                    return false;
                }
            }
        }
    }
    true
}

/// `Block.isFaceFull(shape, dir)` : la face `dir` de l'union de boîtes couvre-
/// t-elle tout le carré 16×16 ? Transcription de `VoxelShape.getFaceShape` +
/// `isShapeFullBlock` (coordonnées 0..1) :
/// - forme couvrant le cube → pleine ;
/// - forme couvrant tout l'axe de la face → `getFaceShape` renvoie la forme
///   entière, pleine seulement si elle couvre le cube ;
/// - sinon, tranche à la cellule extrême : les boîtes atteignant la face
///   doivent couvrir toute la section perpendiculaire.
pub fn is_face_full(boxes: &[[f32; 6]], dir: Face) -> bool {
    if boxes.is_empty() {
        return false;
    }
    let (axis, positive) = face_axis(dir);
    if boxes.len() == 1 {
        // Cas le plus fréquent (cube plein, dalle, escalier simple) : aucun
        // recouvrement de projections à calculer, pas d'allocation.
        let b = boxes[0];
        let full_axis = b[axis] <= CONNECT_EPS && b[axis + 3] >= 1.0 - CONNECT_EPS;
        let full_cube = full_axis
            && b[0] <= CONNECT_EPS
            && b[3] >= 1.0 - CONNECT_EPS
            && b[1] <= CONNECT_EPS
            && b[4] >= 1.0 - CONNECT_EPS
            && b[2] <= CONNECT_EPS
            && b[5] >= 1.0 - CONNECT_EPS;
        if full_cube {
            return true;
        }
        // `boxes.iter().all(spans full axis)` → tranche non pleine → faux.
        if full_axis {
            return false;
        }
        let reaches = if positive {
            b[axis + 3] >= 1.0 - CONNECT_EPS
        } else {
            b[axis] <= CONNECT_EPS
        };
        if !reaches {
            return false;
        }
        let (u, v) = other_axes(axis);
        return b[u] <= CONNECT_EPS
            && b[u + 3] >= 1.0 - CONNECT_EPS
            && b[v] <= CONNECT_EPS
            && b[v + 3] >= 1.0 - CONNECT_EPS;
    }
    if boxes_cover_cube(boxes) {
        return true;
    }
    if boxes
        .iter()
        .all(|b| b[axis] <= CONNECT_EPS && b[axis + 3] >= 1.0 - CONNECT_EPS)
    {
        return false;
    }
    let reaches = |b: &[f32; 6]| {
        if positive {
            b[axis + 3] >= 1.0 - CONNECT_EPS
        } else {
            b[axis] <= CONNECT_EPS
        }
    };
    if !boxes.iter().any(reaches) {
        return false;
    }
    let slice: Vec<[f32; 6]> = boxes.iter().copied().filter(|b| reaches(b)).collect();
    projections_cover(&slice, axis)
}

/// `isCovered(shape.getFaceShape(dir), test)` (`WallBlock`) : le prisme `test`
/// (0..1) est-il entièrement couvert par la tranche de face `dir` de l'union
/// `boxes` ? Même découpage que [`is_face_full`] ; pour une tranche non pleine,
/// la cellule extrême est normalisée sur son axe (modèle discret Vanilla), le
/// test se réduit donc à la couverture 2D de sa projection.
pub fn face_slice_contains(boxes: &[[f32; 6]], dir: Face, test: [f32; 6]) -> bool {
    if boxes.is_empty() {
        return false;
    }
    if boxes_cover_cube(boxes) {
        return true;
    }
    let (axis, positive) = face_axis(dir);
    if boxes
        .iter()
        .all(|b| b[axis] <= CONNECT_EPS && b[axis + 3] >= 1.0 - CONNECT_EPS)
    {
        return box_covered(&test, boxes);
    }
    let reaches = |b: &[f32; 6]| {
        if positive {
            b[axis + 3] >= 1.0 - CONNECT_EPS
        } else {
            b[axis] <= CONNECT_EPS
        }
    };
    let slice: Vec<[f32; 6]> = boxes.iter().copied().filter(|b| reaches(b)).collect();
    if slice.is_empty() {
        return false;
    }
    // Tranche normalisée à une cellule sur `axis` : containment 2D.
    let (u, v) = other_axes(axis);
    let mut us = vec![test[u], test[u + 3]];
    let mut vs = vec![test[v], test[v + 3]];
    for b in &slice {
        us.push(b[u].clamp(test[u], test[u + 3]));
        us.push(b[u + 3].clamp(test[u], test[u + 3]));
        vs.push(b[v].clamp(test[v], test[v + 3]));
        vs.push(b[v + 3].clamp(test[v], test[v + 3]));
    }
    us.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    us.dedup_by(|a, b| (*a - *b).abs() < CONNECT_EPS);
    vs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    vs.dedup_by(|a, b| (*a - *b).abs() < CONNECT_EPS);
    for i in 0..us.len().saturating_sub(1) {
        for j in 0..vs.len().saturating_sub(1) {
            if us[i + 1] - us[i] < CONNECT_EPS || vs[j + 1] - vs[j] < CONNECT_EPS {
                continue;
            }
            let cu = (us[i] + us[i + 1]) * 0.5;
            let cv = (vs[j] + vs[j + 1]) * 0.5;
            let covered = slice
                .iter()
                .any(|b| b[u] <= cu && cu <= b[u + 3] && b[v] <= cv && cv <= b[v + 3]);
            if !covered {
                return false;
            }
        }
    }
    true
}

// ── Ensembles de blocs (tags 1.20.1) ─────────────────────────────────────────

/// `Block.isExceptionForConnection` : feuilles, barrier, citrouilles/melon,
/// boîtes de shulker (jamais « pleines » pour une connexion).
fn is_exception_for_connection(block_id: u16) -> bool {
    connect_info(block_id).exception
}

/// `BlockTags.FENCES` : tous les `*_fence`.
fn is_fence(block_id: u16) -> bool {
    connect_info(block_id).fence
}

/// `BlockTags.WOODEN_FENCES` : FENCES sauf `nether_brick_fence`.
fn is_wooden_fence(block_id: u16) -> bool {
    connect_info(block_id).wooden_fence
}

/// `BlockTags.WALLS` : tous les `*_wall`.
fn is_wall(block_id: u16) -> bool {
    connect_info(block_id).wall
}

/// `instanceof IronBarsBlock` : `iron_bars` et toutes les vitres `*_pane`
/// (`StainedGlassPaneBlock extends IronBarsBlock`).
fn is_iron_bars_like(block_id: u16) -> bool {
    connect_info(block_id).bars
}

fn is_fence_gate(block_id: u16) -> bool {
    connect_info(block_id).fence_gate
}

/// `FenceGateBlock.connectsToDirection` : l'axe du `facing` de la barrière est
/// perpendiculaire à `dir` (`dir.getClockWise().getAxis()`).
fn gate_connects_to_direction(gate_state: u16, dir: Face) -> bool {
    let facing_axis = match property(gate_state, "facing").unwrap_or("north") {
        "east" | "west" => 0, // X
        _ => 2,               // Z
    };
    let clock_axis = match dir {
        Face::North | Face::South => 0, // X
        _ => 2,                         // Z
    };
    facing_axis == clock_axis
}

/// `BlockTags.WALL_POST_OVERRIDE` (1.20.1) : torches au sol, tripwire,
/// plaques de pression, panneaux (hors suspendus) et bannières.
fn is_wall_post_override(block_id: u16) -> bool {
    connect_info(block_id).wall_post_override
}

// ── Règles de connexion (MCP-Reborn 1.20.1) ─────────────────────────────────

/// `FenceBlock.connectsTo` (`this_wooden` = la barrière courante).
fn fence_connects_to(this_wooden: bool, neighbor: u16, sturdy: bool, dir: Face) -> bool {
    let n = block_of_state(neighbor);
    (!is_exception_for_connection(n) && sturdy)
        || (is_fence(n) && is_wooden_fence(n) == this_wooden)
        || (is_fence_gate(n) && gate_connects_to_direction(neighbor, dir))
}

/// `WallBlock.connectsTo`.
fn wall_connects_to(neighbor: u16, sturdy: bool, dir: Face) -> bool {
    let n = block_of_state(neighbor);
    is_wall(n)
        || (!is_exception_for_connection(n) && sturdy)
        || is_iron_bars_like(n)
        || (is_fence_gate(n) && gate_connects_to_direction(neighbor, dir))
}

/// `IronBarsBlock.attachsTo`.
fn bars_attachs_to(neighbor: u16, sturdy: bool) -> bool {
    let n = block_of_state(neighbor);
    (!is_exception_for_connection(n) && sturdy) || is_iron_bars_like(n) || is_wall(n)
}

/// `BlockState.isFaceSturdy` d'un voisin, `SupportType.FULL` : sa face `dir`
/// (`getBlockSupportShape` = forme de collision par défaut) est pleine.
///
/// Les surcharges de `getBlockSupportShape` de 1.20.1 n'inversent aucune
/// connexion ici : les feuilles sont exclues en amont
/// (`is_exception_for_connection`), et les barrières de clôture se connectent
/// par leur `facing` (`connectsToDirection`), pas par leur support.
fn neighbor_face_sturdy(neighbor_state: u16, dir: Face) -> bool {
    state_face_full(neighbor_state, dir)
}

/// `BlockState.isFaceSturdy(..., dir, SupportType.FULL)` précalculé par état
/// (table dense `[état][face]`) : le chemin des connexions (collision, mesher)
/// l'appelait à chaque voisin de chaque barrière/muret/vitre, avec allocations
/// de projections. Repli direct si le registre n'est pas installé.
static STATE_FACE_FULL: std::sync::OnceLock<Vec<[bool; 6]>> = std::sync::OnceLock::new();

#[inline]
pub fn state_face_full(state: u16, dir: Face) -> bool {
    if let Some(table) = STATE_FACE_FULL.get() {
        if let Some(entry) = table.get(state as usize) {
            return entry[dir as usize];
        }
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
        return is_face_full(boxes, dir);
    }
    let table = STATE_FACE_FULL.get_or_init(|| {
        (0..count)
            .map(|s| {
                let state = s as u16;
                let boxes = crate::physics::collision::block_collision_boxes_for_state(state);
                [
                    is_face_full(boxes, Face::North),
                    is_face_full(boxes, Face::South),
                    is_face_full(boxes, Face::West),
                    is_face_full(boxes, Face::East),
                    is_face_full(boxes, Face::Down),
                    is_face_full(boxes, Face::Up),
                ]
            })
            .collect()
    });
    table
        .get(state as usize)
        .map(|entry| entry[dir as usize])
        .unwrap_or(false)
}

// ── État virtuel connecté ───────────────────────────────────────────────────

/// Prisme de test d'un côté de muret (`WallBlock.NORTH_TEST`…, 0..1).
fn side_test(dir: Face) -> [f32; 6] {
    let (a, b) = (7.0 / 16.0, 9.0 / 16.0);
    match dir {
        Face::North => [a, 0.0, 0.0, b, 1.0, b],
        Face::South => [a, 0.0, a, b, 1.0, 1.0],
        Face::West => [0.0, 0.0, a, b, 1.0, b],
        _ => [a, 0.0, a, 1.0, 1.0, b], // East
    }
}

/// `WallBlock.POST_TEST` (colonne centrale 2×2, pleine hauteur).
const POST_TEST: [f32; 6] = [7.0 / 16.0, 0.0, 7.0 / 16.0, 9.0 / 16.0, 1.0, 9.0 / 16.0];

/// N'encode un nouvel état que si au moins une propriété change (sinon l'état
/// original est renvoyé tel quel : aucun coût pour les blocs isolés).
fn set_props_if_changed(state: u16, props: &[(&str, &str)]) -> u16 {
    // `state_with_over` reconstruit l'état encodé ; si toutes les propriétés
    // demandées étaient déjà celles de `state`, le résultat est identique et
    // l'état original est renvoyé (un seul décodage/encodage au lieu de
    // plusieurs `property()` + un second décodage).
    match state_with_over(state, props) {
        Some(new_state) if new_state != state => new_state,
        _ => state,
    }
}

/// État **virtuel connecté** d'un bloc : les propriétés de connexion
/// (`north`/`east`/`south`/`west`, `up` pour les murets) sont recalculées
/// depuis les voisins fournis par `neighbor(dx, dy, dz)` (états relatifs, air
/// hors du monde). L'état original est renvoyé pour les autres blocs.
///
/// L'état renvoyé est un ID d'état réel du même bloc (registre Prismarine),
/// utilisable tel quel par le multipart et `blockCollisionShapes`.
pub fn connected_state<F>(state: u16, neighbor: F) -> u16
where
    F: Fn(i32, i32, i32) -> u16,
{
    let Some(family) = state_connect_family(state) else {
        return state;
    };
    connected_state_with_family(state, family, neighbor)
}

/// Variante de [`connected_state`] avec la famille de connexion déjà résolue
/// (chemin chaud des collisions : évite un second `state_connect_family`).
pub fn connected_state_with_family<F>(state: u16, family: ConnectFamily, neighbor: F) -> u16
where
    F: Fn(i32, i32, i32) -> u16,
{
    let block = block_of_state(state);

    // Connexions horizontales : `updateShape` de chaque famille.
    let dirs = [Face::North, Face::East, Face::South, Face::West];
    let mut conn = [false; 4];
    for (i, dir) in dirs.iter().enumerate() {
        let (dx, dy, dz) = dir.normal();
        let n = neighbor(dx, dy, dz);
        let sturdy = neighbor_face_sturdy(n, opposite(*dir));
        conn[i] = match family {
            ConnectFamily::Fence => fence_connects_to(is_wooden_fence(block), n, sturdy, *dir),
            ConnectFamily::Wall => wall_connects_to(n, sturdy, *dir),
            ConnectFamily::Bars => bars_attachs_to(n, sturdy),
        };
    }

    let b = |c: bool| if c { "true" } else { "false" };
    if family != ConnectFamily::Wall {
        let props = [
            ("north", b(conn[0])),
            ("east", b(conn[1])),
            ("south", b(conn[2])),
            ("west", b(conn[3])),
        ];
        return set_props_if_changed(state, &props);
    }

    // Muret (`WallBlock.updateShape`) : tranche basse de la forme du bloc
    // au-dessus pour la hauteur des côtés (`updateSides`) et le poste
    // (`shouldRaisePost`).
    let above = neighbor(0, 1, 0);
    let above_boxes = crate::physics::collision::block_collision_boxes_for_state(above);
    let side_value = |dir: Face, connected: bool| -> &'static str {
        if !connected {
            return "none";
        }
        if face_slice_contains(above_boxes, Face::Down, side_test(dir)) {
            "tall"
        } else {
            "low"
        }
    };
    let sides: [&'static str; 4] = [
        side_value(Face::North, conn[0]),
        side_value(Face::East, conn[1]),
        side_value(Face::South, conn[2]),
        side_value(Face::West, conn[3]),
    ];

    // `shouldRaisePost` sur l'état après `updateSides`.
    let above_is_wall = is_wall(block_of_state(above));
    let up = if above_is_wall && property(above, "up") == Some("true") {
        true
    } else {
        let none = [conn[0], conn[1], conn[2], conn[3]].map(|c| !c);
        let all_none = none.iter().all(|n| *n);
        let flag5 = all_none || (none[0] != none[2]) || (none[1] != none[3]);
        if flag5 {
            true
        } else {
            let tall = |i: usize| sides[i] == "tall";
            let flag6 = (tall(0) && tall(2)) || (tall(1) && tall(3));
            if flag6 {
                false
            } else {
                is_wall_post_override(block_of_state(above))
                    || face_slice_contains(above_boxes, Face::Down, POST_TEST)
            }
        }
    };

    let props = [
        ("north", sides[0]),
        ("east", sides[1]),
        ("south", sides[2]),
        ("west", sides[3]),
        ("up", b(up)),
    ];
    set_props_if_changed(state, &props)
}

// ─────────────── Modèles d'entités-bloc (géométrie de code MCP-Reborn) ────────
//
// En Vanilla 1.20.1, les blocs à **BlockEntityRenderer** (coffre, lit, boîte de
// shulker, panneau, bannière, crâne, conduit, pot décoré) n'ont **aucun
// `elements`** dans leurs JSON d'assets : leur géométrie est définie en **code**
// (`ChestRenderer`, `BedRenderer`, … de MCP-Reborn, source de vérité 1.20.1).
// Le parseur JSON ci-dessus les résout donc en modèles vides → blocs invisibles.
//
// Cette table transcrit fidèlement ces modèles de code en `ResolvedModel` par
// état : boîtes `addBox` + `texOffs` (+ `CubeDeformation`, `mirror`), poses
// `PartPose`, transformations des renderers (`PoseStack`) et orientation des
// blockstates (`facing`, `part`, `half`, `rotation`). Les boîtes restent
// alignées sur les axes (rotations par multiples de 90°, axes diagonaux et
// miroirs Y compris) ; une rotation Y résiduelle non multiple de 90° (panneaux
// debout, crânes, bannières) est portée par `ModelRotation`, appliquée par le
// mesher après le choix des UV — comme pour les éléments JSON tournés.

/// Transformation affine (matrice 3×3 + translation), unités modèle (1/16).
///
/// Convention Java (`PoseStack`) : `mul` applique `rhs` **avant** `self`, et
/// les rotations sont directes (main droite) autour des axes X/Y/Z.
#[derive(Clone, Copy, Debug)]
struct Xf {
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Xf {
    fn id() -> Self {
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            t: [0.0; 3],
        }
    }

    fn tr(x: f32, y: f32, z: f32) -> Self {
        Self {
            t: [x, y, z],
            ..Self::id()
        }
    }

    fn rx(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
            t: [0.0; 3],
        }
    }

    fn ry(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            m: [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
            t: [0.0; 3],
        }
    }

    fn rz(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            m: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
            t: [0.0; 3],
        }
    }

    fn scale(x: f32, y: f32, z: f32) -> Self {
        Self {
            m: [[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]],
            t: [0.0; 3],
        }
    }

    /// `self ∘ rhs` (`rhs` appliqué en premier, comme `PoseStack`).
    fn mul(&self, rhs: &Xf) -> Xf {
        let mut m = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = self.m[i][0] * rhs.m[0][j]
                    + self.m[i][1] * rhs.m[1][j]
                    + self.m[i][2] * rhs.m[2][j];
            }
        }
        let t = self.apply(rhs.t);
        Xf { m, t }
    }

    fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let mut out = self.t;
        for i in 0..3 {
            out[i] += self.m[i][0] * p[0] + self.m[i][1] * p[1] + self.m[i][2] * p[2];
        }
        out
    }
}

/// Boîte d'un modèle d'entité (`addBox` Java) + sa texture d'atlas.
#[derive(Clone)]
struct CodeCube {
    from: [f32; 3],
    to: [f32; 3],
    /// `texOffs` (px dans la texture, `addBox` du `CubeListBuilder`).
    tex: [f32; 2],
    tex_size: [f32; 2],
    texture: String,
    /// `CubeDeformation` : extension (`-0.1` = retrait).
    grow: [f32; 3],
    mirror: bool,
    /// Faces activées : bit `i` = direction **Java** (0=DOWN, 1=UP, 2=WEST,
    /// 3=NORTH, 4=EAST, 5=SOUTH) — `EnumSet.of(...)` de `CubeListBuilder`.
    faces: u8,
}

impl CodeCube {
    fn new(
        from: [f32; 3],
        size: [f32; 3],
        tex: [f32; 2],
        tex_size: [f32; 2],
        texture: &str,
    ) -> Self {
        Self {
            from,
            to: [from[0] + size[0], from[1] + size[1], from[2] + size[2]],
            tex,
            tex_size,
            texture: texture.to_string(),
            grow: [0.0; 3],
            mirror: false,
            faces: 0x3F,
        }
    }

    fn grown(mut self, d: f32) -> Self {
        self.grow = [d; 3];
        self
    }

    fn mirrored(mut self) -> Self {
        self.mirror = true;
        self
    }

    fn only_java_face(mut self, java_dir: u8) -> Self {
        self.faces = 1 << java_dir;
        self
    }
}

/// Partie d'un modèle d'entité : cubes + pose (`PartPose`, `translateAndRotate`).
struct CodePart {
    cubes: Vec<CodeCube>,
    pose: Xf,
}

fn part(cubes: Vec<CodeCube>, pose: Xf) -> CodePart {
    CodePart { cubes, pose }
}

/// Pose `PartPose.offsetAndRotation` : translation puis `rotationZYX(z, y, x)`.
fn pose_xyz(x: f32, y: f32, z: f32, rx: f32, ry: f32, rz: f32) -> Xf {
    Xf::tr(x, y, z)
        .mul(&Xf::rz(rz))
        .mul(&Xf::ry(ry))
        .mul(&Xf::rx(rx))
}

/// Polygone d'un cube de modèle d'entité (`ModelPart.Cube`), en repère Java.
struct JavaPoly {
    /// Direction Java (0=DOWN, 1=UP, 2=WEST, 3=NORTH, 4=EAST, 5=SOUTH).
    dir: u8,
    pos: [[f32; 3]; 4],
    /// UV en pixels de texture.
    uv: [[f32; 2]; 4],
}

/// Les polygones d'un cube — transcription exacte de `ModelPart.Cube`
/// (y compris `CubeDeformation` et `mirror`, qui inverse les UV en X).
fn java_cube_polys(c: &CodeCube) -> Vec<JavaPoly> {
    let lo = [
        c.from[0] - c.grow[0],
        c.from[1] - c.grow[1],
        c.from[2] - c.grow[2],
    ];
    let hi = [
        c.to[0] + c.grow[0],
        c.to[1] + c.grow[1],
        c.to[2] + c.grow[2],
    ];
    // `mirror` échange les bornes X des sommets (UV en miroir).
    let (x_lo, x_hi) = if c.mirror {
        (hi[0], lo[0])
    } else {
        (lo[0], hi[0])
    };
    let (w, h, d) = (
        c.to[0] - c.from[0],
        c.to[1] - c.from[1],
        c.to[2] - c.from[2],
    );
    let (u, v) = (c.tex[0], c.tex[1]);
    let (f4, f5, f6, f7) = (u, u + d, u + d + w, u + d + w + w);
    let (f8, f9) = (u + d + w + d, u + d + w + d + w);
    let (f10, f11, f12) = (v, v + d, v + d + h);
    let v7 = [x_lo, lo[1], lo[2]];
    let v0 = [x_hi, lo[1], lo[2]];
    let v1 = [x_hi, hi[1], lo[2]];
    let v2 = [x_lo, hi[1], lo[2]];
    let v3 = [x_lo, lo[1], hi[2]];
    let v4 = [x_hi, lo[1], hi[2]];
    let v5 = [x_hi, hi[1], hi[2]];
    let v6 = [x_lo, hi[1], hi[2]];
    let poly = |dir: u8, pos: [[f32; 3]; 4], x0: f32, y0: f32, x1: f32, y1: f32| JavaPoly {
        dir,
        pos,
        uv: [[x1, y0], [x0, y0], [x0, y1], [x1, y1]],
    };
    let mut out = vec![
        poly(0, [v4, v3, v7, v0], f5, f10, f6, f11), // DOWN
        poly(1, [v1, v2, v6, v5], f6, f11, f7, f10), // UP
        poly(2, [v7, v3, v6, v2], f4, f11, f5, f12), // WEST
        poly(3, [v0, v7, v2, v1], f5, f11, f6, f12), // NORTH
        poly(4, [v4, v0, v1, v5], f6, f11, f8, f12), // EAST
        poly(5, [v3, v4, v5, v6], f8, f11, f9, f12), // SOUTH
    ];
    out.retain(|p| c.faces & (1 << p.dir) != 0);
    out
}

fn mat_mul(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut m = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    m
}

/// Vrai si la matrice est une permutation signée d'axes (échelle uniforme et
/// miroirs compris) de déterminant positif : les boîtes restent alignées.
fn is_axis_perm(m: &[[f32; 3]; 3]) -> bool {
    for i in 0..3 {
        let row = m[i].iter().filter(|v| v.abs() > 1e-3).count();
        let col = (0..3).filter(|j| m[*j][i].abs() > 1e-3).count();
        if row != 1 || col != 1 {
            return false;
        }
    }
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    det > 0.0
}

/// Facteur d'une rotation directe autour d'un axe, dans le plan (u1, u2) :
/// `R(ψ) u1 = cos·u1 + sin·u2`, `R(ψ) u2 = -sin·u1 + cos·u2`.
fn axis_plane(axis: u8) -> ([f32; 3], [f32; 3]) {
    match axis {
        0 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]), // X : (y, z)
        1 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), // Y : (z, x)
        _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), // Z : (x, y)
    }
}

fn rot_axis(axis: u8, deg: f32) -> Xf {
    match axis {
        0 => Xf::rx(deg),
        1 => Xf::ry(deg),
        _ => Xf::rz(deg),
    }
}

/// Factorise `xf = R_a(ψ) ∘ B` avec `B` alignée sur les axes et `a` ∈ {X, Y, Z}.
/// `B` porte les boîtes (translation `xf.t` comprise) et `R_a(ψ)` la rotation
/// résiduelle autour de `xf.t` (formes canoniques des renderers : translation
/// finale). Toutes les factorisations valides étant équivalentes, la plus
/// petite rotation résiduelle est retenue (souvent nulle).
fn factor_rotation(xf: &Xf) -> (Option<(u8, f32)>, Xf) {
    let m = xf.m;
    let mut best: Option<(u8, f32, [[f32; 3]; 3])> = None;
    // Y d'abord (orientation la plus courante), puis X (mâchoire), Z (oreilles).
    for axis in [1u8, 0, 2] {
        let (u1, u2) = axis_plane(axis);
        for j in 0..3 {
            let v = [m[0][j], m[1][j], m[2][j]];
            let c1 = v[0] * u1[0] + v[1] * u1[1] + v[2] * u1[2];
            let c2 = v[0] * u2[0] + v[1] * u2[1] + v[2] * u2[2];
            if (c1 * c1 + c2 * c2).sqrt() < 0.5 {
                continue; // vecteur parallèle à l'axe : aucune information d'angle
            }
            for s in [1.0f32, -1.0] {
                for cand in [
                    (s * c2).atan2(s * c1).to_degrees(),
                    (-s * c1).atan2(s * c2).to_degrees(),
                ] {
                    let psi = (cand * 100.0).round() / 100.0;
                    let bm = mat_mul(&rot_axis(axis, -psi).m, &m);
                    if is_axis_perm(&bm)
                        && best.map_or(true, |(_, p, _)| psi.abs() < p.abs() - 1e-6)
                    {
                        best = Some((axis, psi, bm));
                    }
                }
            }
        }
    }
    match best {
        Some((axis, psi, bm)) => {
            let residual = if psi.abs() > 1e-3 {
                Some((axis, psi))
            } else {
                None
            };
            (residual, Xf { m: bm, t: xf.t })
        }
        None => (None, *xf),
    }
}

/// Coins de la face `dir` (index `Face` du mesher) d'une boîte `from`/`to`,
/// même ordre que `mesher::models::box_face_corners`.
fn code_face_corners(from: [f32; 3], to: [f32; 3], dir: u8) -> [[f32; 3]; 4] {
    let (fx, fy, fz) = (from[0], from[1], from[2]);
    let (tx, ty, tz) = (to[0], to[1], to[2]);
    match dir {
        0 => [[tx, fy, fz], [fx, fy, fz], [fx, ty, fz], [tx, ty, fz]], // North
        1 => [[fx, fy, tz], [tx, fy, tz], [tx, ty, tz], [fx, ty, tz]], // South
        2 => [[fx, fy, fz], [fx, fy, tz], [fx, ty, tz], [fx, ty, fz]], // West
        3 => [[tx, fy, tz], [tx, fy, fz], [tx, ty, fz], [tx, ty, tz]], // East
        4 => [[fx, fy, fz], [tx, fy, fz], [tx, fy, tz], [fx, fy, tz]], // Down
        _ => [[fx, ty, tz], [tx, ty, tz], [tx, ty, fz], [fx, ty, fz]], // Up
    }
}

fn quad_area(p: &[[f32; 3]; 4]) -> f32 {
    let d1 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let d2 = [p[3][0] - p[1][0], p[3][1] - p[1][1], p[3][2] - p[1][2]];
    let c = [
        d1[1] * d2[2] - d1[2] * d2[1],
        d1[2] * d2[0] - d1[0] * d2[2],
        d1[0] * d2[1] - d1[1] * d2[0],
    ];
    0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
}

/// Direction `Face` du mesher d'une normale (arrondie au cardinal le plus proche).
fn mesher_dir_of_normal(v: [f32; 3]) -> u8 {
    let (ax, ay, az) = (v[0].abs(), v[1].abs(), v[2].abs());
    if ax >= ay && ax >= az {
        if v[0] > 0.0 {
            3
        } else {
            2
        }
    } else if ay >= az {
        if v[1] > 0.0 {
            5
        } else {
            4
        }
    } else if v[2] > 0.0 {
        1
    } else {
        0
    }
}

/// Vecteur normal d'un quad (produit des diagonales, orienté par le sens de
/// parcours) : robuste aux faces `mirror`, où la direction **Java** du polygone
/// ne correspond pas au côté géométrique.
fn quad_normal(p: &[[f32; 3]; 4]) -> [f32; 3] {
    let d1 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let d2 = [p[3][0] - p[1][0], p[3][1] - p[1][1], p[3][2] - p[1][2]];
    [
        d1[1] * d2[2] - d1[2] * d2[1],
        d1[2] * d2[0] - d1[0] * d2[2],
        d1[0] * d2[1] - d1[1] * d2[0],
    ]
}

/// UV d'une face (convention du mesher : `c0=(u1,v2)`, `c1=(u2,v2)`,
/// `c2=(u2,v1)`, `c3=(u1,v1)`) à partir des UV Java du polygone, ramenées en
/// 0..16. Les UV négatifs (`texOffs(-14, 13)`) sont ramenés par +taille
/// (comportement `GL_REPEAT` de Vanilla).
fn code_face_uv(
    dir: u8,
    from: [f32; 3],
    to: [f32; 3],
    pos: &[[f32; 3]; 4],
    uv: &[[f32; 2]; 4],
    tex_size: [f32; 2],
) -> Option<[f32; 4]> {
    let corners = code_face_corners(from, to, dir);
    let mut u = [0.0f32; 4];
    let mut v = [0.0f32; 4];
    for (i, corner) in corners.iter().enumerate() {
        let j = (0..4).find(|&j| {
            (pos[j][0] - corner[0]).abs() < 1e-3
                && (pos[j][1] - corner[1]).abs() < 1e-3
                && (pos[j][2] - corner[2]).abs() < 1e-3
        })?;
        u[i] = uv[j][0];
        v[i] = uv[j][1];
    }
    let consistent = (u[0] - u[3]).abs() < 1e-3
        && (u[1] - u[2]).abs() < 1e-3
        && (v[0] - v[1]).abs() < 1e-3
        && (v[2] - v[3]).abs() < 1e-3;
    let (u1, v1, u2, v2) = if consistent {
        (u[0], v[2], u[1], v[0])
    } else {
        // Orientation non représentable par un rectangle : englobant
        // (limitation documentée, aucune face de ces modèles n'est concernée).
        (
            u.iter().cloned().fold(f32::INFINITY, f32::min),
            v.iter().cloned().fold(f32::INFINITY, f32::min),
            u.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
            v.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
        )
    };
    let norm = |x: f32, s: f32| {
        let x = if x < 0.0 { x + s } else { x };
        x * 16.0 / s
    };
    Some([
        norm(u1, tex_size[0]),
        norm(v1, tex_size[1]),
        norm(u2, tex_size[0]),
        norm(v2, tex_size[1]),
    ])
}

/// Construit un `ResolvedModel` à partir de parties de modèle d'entité et de
/// la transformation `outer` du renderer (repère bloc, unités 0..16).
fn build_code_model(parts: &[CodePart], outer: &Xf) -> ResolvedModel {
    let mut boxes = Vec::new();
    for p in parts {
        let xf = outer.mul(&p.pose);
        let (residual, b) = factor_rotation(&xf);
        for cube in &p.cubes {
            let mut from = [f32::INFINITY; 3];
            let mut to = [f32::NEG_INFINITY; 3];
            for i in 0..8 {
                let c = [
                    if i & 1 == 0 {
                        cube.from[0] - cube.grow[0]
                    } else {
                        cube.to[0] + cube.grow[0]
                    },
                    if i & 2 == 0 {
                        cube.from[1] - cube.grow[1]
                    } else {
                        cube.to[1] + cube.grow[1]
                    },
                    if i & 4 == 0 {
                        cube.from[2] - cube.grow[2]
                    } else {
                        cube.to[2] + cube.grow[2]
                    },
                ];
                let q = b.apply(c);
                for k in 0..3 {
                    from[k] = from[k].min(q[k]);
                    to[k] = to[k].max(q[k]);
                }
            }
            let mut faces = Vec::new();
            for poly in java_cube_polys(cube) {
                let pos = poly.pos.map(|q| b.apply(q));
                let mut normal = quad_normal(&pos);
                if quad_area(&pos) < 1e-5 {
                    continue;
                }
                // `mirror` reflète les sommets en X : le sens de parcours du
                // polygone est inversé (Vanilla rend ces faces sans culling).
                if cube.mirror {
                    normal = [-normal[0], -normal[1], -normal[2]];
                }
                let dir = mesher_dir_of_normal(normal);
                let Some(uv) = code_face_uv(dir, from, to, &pos, &poly.uv, cube.tex_size) else {
                    continue;
                };
                faces.push(ModelFace {
                    dir,
                    uv,
                    texture: cube.texture.clone(),
                    rotation: 0,
                    cached_uv: std::sync::OnceLock::new(),
                });
            }
            if faces.is_empty() {
                continue;
            }
            let rotation = residual.map(|(axis, angle)| ModelRotation {
                origin: xf.t,
                axis,
                angle,
                rescale: false,
            });
            boxes.push(ModelBox {
                from,
                to,
                rotation,
                faces,
                // Géométrie construite en code (lit, panneau…) : Vanilla
                // applique l'ombrage directionnel par défaut.
                shade: true,
            });
        }
    }
    ResolvedModel { boxes }
}

/// Propriété d'état (parmi celles de `blocks.json`).
fn cprop<'a>(props: &'a [(String, String)], k: &str) -> Option<&'a str> {
    props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// `Direction.toYRot()` (MCP-Reborn) : nord=180, sud=0, ouest=90, est=270.
fn to_y_rot(dir: &str) -> f32 {
    match dir {
        "north" => 180.0,
        "west" => 90.0,
        "east" => 270.0,
        _ => 0.0,
    }
}

/// Segment de rotation (16 valeurs) d'une direction horizontale :
/// `Direction.get2DDataValue() << 2` (nord=8, sud=0, ouest=4, est=12).
fn facing_segment(dir: &str) -> i32 {
    match dir {
        "north" => 8,
        "west" => 4,
        "east" => 12,
        _ => 0,
    }
}

/// `RotationSegment.convertToDegrees` (repli dans [-180, 180)).
fn segment_degrees(seg: i32) -> f32 {
    let f = seg as f32 * 22.5;
    if f >= 180.0 {
        f - 360.0
    } else {
        f
    }
}

fn opposite_dir(dir: &str) -> &'static str {
    match dir {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

/// Rotation de modèle par direction (`Direction.getRotation()`, quaternions
/// JOML : `rotationXYZ(x, y, z)` = `Rx·Ry·Rz`).
fn dir_rotation(dir: &str) -> Xf {
    match dir {
        "down" => Xf::rx(180.0),
        "north" => Xf::rx(90.0).mul(&Xf::rz(180.0)),
        "south" => Xf::rx(90.0),
        "west" => Xf::rx(90.0).mul(&Xf::rz(90.0)),
        "east" => Xf::rx(90.0).mul(&Xf::rz(-90.0)),
        _ => Xf::id(), // up
    }
}

/// Bois d'un panneau depuis son nom (`oak_sign`, `oak_wall_hanging_sign`…).
fn sign_wood(name: &str) -> String {
    let base = name.split("_wall_").next().unwrap_or(name);
    base.trim_end_matches("_sign")
        .trim_end_matches("_hanging")
        .to_string()
}

/// Modèle de **code** d'un bloc pour un état donné (propriétés `blocks.json`).
///
/// `None` si le bloc n'est pas rendu par un `BlockEntityRenderer` en Vanilla.
pub fn code_model(block_name: &str, props: &[(String, String)]) -> Option<ResolvedModel> {
    match block_name {
        "chest" | "trapped_chest" | "ender_chest" => Some(chest_code_model(block_name, props)),
        "shulker_box" => Some(shulker_code_model(block_name, props)),
        "conduit" => Some(conduit_code_model()),
        "decorated_pot" => Some(pot_code_model(props)),
        _ => {
            if block_name.ends_with("_bed") {
                Some(bed_code_model(block_name, props))
            } else if block_name.ends_with("_shulker_box") {
                Some(shulker_code_model(block_name, props))
            } else if block_name.ends_with("hanging_sign") {
                Some(hanging_sign_code_model(block_name, props))
            } else if block_name.ends_with("_sign") {
                Some(sign_code_model(block_name, props))
            } else if block_name.ends_with("_banner") {
                Some(banner_code_model(block_name, props))
            } else if SKULL_BLOCKS.contains(&block_name) {
                skull_code_model(block_name, props)
            } else {
                None
            }
        }
    }
}

/// Vrai pour les blocs dont la géométrie Vanilla est entièrement produite par
/// un `BlockEntityRenderer` (`blockstates` → modèle `builtin/entity` vide) :
/// coffres, boîtes de shulker, conduit, panneaux (y compris suspendus),
/// bannières et crânes/têtes. Le mesher ne doit **pas** émettre leur
/// `code_model` dans le maillage statique du chunk (sinon la géométrie
/// statique se superpose au rendu animé de la block entity : couvercle de
/// coffre resté fermé, crânes/bannières en double…).
///
/// Exceptions : le **lit** est rendu par le maillage statique (le moteur
/// n'émet pas de block entity `Bed`, cf. `app/frame.rs`) et le **pot décoré**
/// garde sa base statique (`DecoratedPotRenderer` n'ajoute que les faces de
/// motif). Ces deux familles restent dans [`code_model`].
pub fn uses_block_entity_renderer(block_name: &str) -> bool {
    match block_name {
        "chest" | "trapped_chest" | "ender_chest" | "shulker_box" | "conduit" => true,
        _ => {
            block_name.ends_with("_shulker_box")
                || block_name.ends_with("_sign")
                || block_name.ends_with("_banner")
                || SKULL_BLOCKS.contains(&block_name)
        }
    }
}

/// Blocs `AbstractSkullBlock` (crânes et têtes) — `piston_head` exclu.
const SKULL_BLOCKS: &[&str] = &[
    "skeleton_skull",
    "skeleton_wall_skull",
    "wither_skeleton_skull",
    "wither_skeleton_wall_skull",
    "zombie_head",
    "zombie_wall_head",
    "player_head",
    "player_wall_head",
    "creeper_head",
    "creeper_wall_head",
    "dragon_head",
    "dragon_wall_head",
    "piglin_head",
    "piglin_wall_head",
];

/// **Coffre** (`ChestRenderer`) : bas + couvercle + loquet, orienté `facing`,
/// modèle `single`/`left`/`right` (coffre double), textures par bloc.
fn chest_code_model(name: &str, props: &[(String, String)]) -> ResolvedModel {
    let facing = cprop(props, "facing").unwrap_or("north");
    let ty = cprop(props, "type").unwrap_or("single");
    let base = match name {
        "trapped_chest" => "trapped",
        "ender_chest" => "ender",
        _ => "normal",
    };
    let tex = match ty {
        "left" | "right" => format!("minecraft_textures_entity_chest_{}_{}", base, ty),
        _ => format!("minecraft_textures_entity_chest_{}", base),
    };
    let ts = [64.0, 64.0];
    let (bottom, lid, lock) = match ty {
        "left" => (
            CodeCube::new([0.0, 0.0, 1.0], [15.0, 10.0, 14.0], [0.0, 19.0], ts, &tex),
            CodeCube::new([0.0, 0.0, 0.0], [15.0, 5.0, 14.0], [0.0, 0.0], ts, &tex),
            CodeCube::new([0.0, -2.0, 14.0], [1.0, 4.0, 1.0], [0.0, 0.0], ts, &tex),
        ),
        "right" => (
            CodeCube::new([1.0, 0.0, 1.0], [15.0, 10.0, 14.0], [0.0, 19.0], ts, &tex),
            CodeCube::new([1.0, 0.0, 0.0], [15.0, 5.0, 14.0], [0.0, 0.0], ts, &tex),
            CodeCube::new([15.0, -2.0, 14.0], [1.0, 4.0, 1.0], [0.0, 0.0], ts, &tex),
        ),
        _ => (
            CodeCube::new([1.0, 0.0, 1.0], [14.0, 10.0, 14.0], [0.0, 19.0], ts, &tex),
            CodeCube::new([1.0, 0.0, 0.0], [14.0, 5.0, 14.0], [0.0, 0.0], ts, &tex),
            CodeCube::new([7.0, -2.0, 14.0], [2.0, 4.0, 1.0], [0.0, 0.0], ts, &tex),
        ),
    };
    let lid_pose = Xf::tr(0.0, 9.0, 1.0);
    // `render` : T(0.5) · Ry(-toYRot) · T(-0.5) (rotation autour du centre).
    let outer = Xf::tr(8.0, 8.0, 8.0)
        .mul(&Xf::ry(-to_y_rot(facing)))
        .mul(&Xf::tr(-8.0, -8.0, -8.0));
    build_code_model(
        &[
            part(vec![bottom], Xf::id()),
            part(vec![lid, lock], lid_pose),
        ],
        &outer,
    )
}

/// **Lit** (`BedRenderer`) : tête (`part=head`) ou pied (`part=foot`), orienté
/// `facing` ; quatre orientations distinctes, jambes comprises.
fn bed_code_model(name: &str, props: &[(String, String)]) -> ResolvedModel {
    let facing = cprop(props, "facing").unwrap_or("north");
    let part_name = cprop(props, "part").unwrap_or("head");
    let color = name.strip_suffix("_bed").unwrap_or("red");
    let tex = format!("minecraft_textures_entity_bed_{}", color);
    let ts = [64.0, 64.0];
    let (main_tex, l_tex, r_tex, l_pose, r_pose, l_from, r_from) = if part_name == "foot" {
        (
            [0.0, 22.0],
            [50.0, 0.0],
            [50.0, 12.0],
            pose_xyz(0.0, 0.0, 0.0, 90.0, 0.0, 0.0),
            pose_xyz(0.0, 0.0, 0.0, 90.0, 0.0, 270.0),
            [0.0, 6.0, -16.0],
            [-16.0, 6.0, -16.0],
        )
    } else {
        (
            [0.0, 0.0],
            [50.0, 6.0],
            [50.0, 18.0],
            pose_xyz(0.0, 0.0, 0.0, 90.0, 0.0, 90.0),
            pose_xyz(0.0, 0.0, 0.0, 90.0, 0.0, 180.0),
            [0.0, 6.0, 0.0],
            [-16.0, 6.0, 0.0],
        )
    };
    let main = CodeCube::new([0.0, 0.0, 0.0], [16.0, 16.0, 6.0], main_tex, ts, &tex);
    let left = CodeCube::new(l_from, [3.0, 3.0, 3.0], l_tex, ts, &tex);
    let right = CodeCube::new(r_from, [3.0, 3.0, 3.0], r_tex, ts, &tex);
    // `renderPiece` : T(0, 0.5625, 0) · Rx(90) · T(c) · Rz(180 + toYRot) · T(-c).
    let outer = Xf::tr(0.0, 9.0, 0.0)
        .mul(&Xf::rx(90.0))
        .mul(&Xf::tr(8.0, 8.0, 8.0))
        .mul(&Xf::rz(180.0 + to_y_rot(facing)))
        .mul(&Xf::tr(-8.0, -8.0, -8.0));
    build_code_model(
        &[
            part(vec![main], Xf::id()),
            part(vec![left], l_pose),
            part(vec![right], r_pose),
        ],
        &outer,
    )
}

/// **Boîte de shulker** (`ShulkerBoxRenderer`) : base + couvercle fermés,
/// orientés `facing` (dont `up`/`down`), échelle 0.9995 de Vanilla.
fn shulker_code_model(name: &str, props: &[(String, String)]) -> ResolvedModel {
    let facing = cprop(props, "facing").unwrap_or("up");
    let tex = if name == "shulker_box" {
        "minecraft_textures_entity_shulker_shulker".to_string()
    } else {
        format!(
            "minecraft_textures_entity_shulker_shulker_{}",
            name.strip_suffix("_shulker_box").unwrap_or("")
        )
    };
    let ts = [64.0, 64.0];
    let lid = CodeCube::new(
        [-8.0, -16.0, -8.0],
        [16.0, 12.0, 16.0],
        [0.0, 0.0],
        ts,
        &tex,
    );
    let base = CodeCube::new([-8.0, -8.0, -8.0], [16.0, 8.0, 16.0], [0.0, 28.0], ts, &tex);
    let outer = Xf::tr(8.0, 8.0, 8.0)
        .mul(&dir_rotation(facing))
        .mul(&Xf::scale(0.9995, -0.9995, -0.9995))
        .mul(&Xf::tr(0.0, -16.0, 0.0));
    let pose = Xf::tr(0.0, 24.0, 0.0);
    build_code_model(&[part(vec![lid, base], pose)], &outer)
}

/// **Panneau** (`SignRenderer`) : planche (+ pied pour un panneau debout),
/// `rotation` (0..15 × 22.5°) ou `facing` (mural).
fn sign_code_model(name: &str, props: &[(String, String)]) -> ResolvedModel {
    let tex = format!("minecraft_textures_entity_signs_{}", sign_wood(name));
    let ts = [64.0, 32.0];
    let board = CodeCube::new(
        [-12.0, -14.0, -1.0],
        [24.0, 12.0, 2.0],
        [0.0, 0.0],
        ts,
        &tex,
    );
    let stick = CodeCube::new([-1.0, -2.0, -1.0], [2.0, 14.0, 2.0], [0.0, 14.0], ts, &tex);
    let wall = name.contains("_wall_");
    let outer = if wall {
        let f = to_y_rot(cprop(props, "facing").unwrap_or("north"));
        Xf::tr(8.0, 8.0, 8.0)
            .mul(&Xf::ry(-f))
            .mul(&Xf::tr(0.0, -5.0, -7.0))
            .mul(&Xf::scale(2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0))
    } else {
        let rot: f32 = cprop(props, "rotation")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        Xf::tr(8.0, 8.0, 8.0)
            .mul(&Xf::ry(-rot * 22.5))
            .mul(&Xf::scale(2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0))
    };
    let parts = if wall {
        vec![part(vec![board], Xf::id())]
    } else {
        vec![part(vec![board, stick], Xf::id())]
    };
    build_code_model(&parts, &outer)
}

/// **Panneau suspendu** (`HangingSignRenderer`) : planche murale + chaînes
/// (`normalChains`), ou chaînes en V pour un panneau de plafond `attached`.
fn hanging_sign_code_model(name: &str, props: &[(String, String)]) -> ResolvedModel {
    let tex = format!(
        "minecraft_textures_entity_signs_hanging_{}",
        sign_wood(name)
    );
    let ts = [64.0, 32.0];
    let wall = name.contains("_wall_");
    let outer = if wall {
        let f = to_y_rot(cprop(props, "facing").unwrap_or("north"));
        Xf::tr(8.0, 15.0, 8.0)
            .mul(&Xf::ry(-f))
            .mul(&Xf::tr(0.0, -5.0, 0.0))
            .mul(&Xf::scale(1.0, -1.0, -1.0))
    } else {
        let rot: f32 = cprop(props, "rotation")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        Xf::tr(8.0, 15.0, 8.0)
            .mul(&Xf::ry(-rot * 22.5))
            .mul(&Xf::tr(0.0, -5.0, 0.0))
            .mul(&Xf::scale(1.0, -1.0, -1.0))
    };
    let board = CodeCube::new([-7.0, 0.0, -1.0], [14.0, 10.0, 2.0], [0.0, 12.0], ts, &tex);
    let plank = CodeCube::new([-8.0, -6.0, -2.0], [16.0, 2.0, 4.0], [0.0, 0.0], ts, &tex);
    let vchains = CodeCube::new([-6.0, -6.0, 0.0], [12.0, 6.0, 0.0], [14.0, 6.0], ts, &tex);
    let chain = |x: f32, y_rot: f32, tex_off: [f32; 2]| {
        part(
            vec![CodeCube::new(
                [-1.5, 0.0, 0.0],
                [3.0, 6.0, 0.0],
                tex_off,
                ts,
                &tex,
            )],
            Xf::tr(x, -6.0, 0.0).mul(&Xf::ry(y_rot)),
        )
    };
    let chains = || {
        vec![
            chain(-5.0, -45.0, [0.0, 6.0]),
            chain(-5.0, 45.0, [6.0, 6.0]),
            chain(5.0, -45.0, [0.0, 6.0]),
            chain(5.0, 45.0, [6.0, 6.0]),
        ]
    };
    let parts = if wall {
        let mut parts = vec![part(vec![board], Xf::id()), part(vec![plank], Xf::id())];
        parts.extend(chains());
        parts
    } else if cprop(props, "attached")
        .map(|v| v == "true")
        .unwrap_or(false)
    {
        vec![part(vec![vchains], Xf::id())]
    } else {
        chains()
    };
    build_code_model(&parts, &outer)
}

/// **Bannière** (`BannerRenderer`) : drapeau + barre (+ mât debout), `rotation`
/// ou `facing`. Seule la base (`banner_base`) est rendue : les motifs sont des
/// données de block entity (limitation documentée).
fn banner_code_model(name: &str, props: &[(String, String)]) -> ResolvedModel {
    let tex = "minecraft_textures_entity_banner_base";
    let ts = [64.0, 64.0];
    let wall = name.contains("_wall_");
    let outer = if wall {
        let f = to_y_rot(cprop(props, "facing").unwrap_or("north"));
        Xf::tr(8.0, -8.0 / 3.0, 8.0)
            .mul(&Xf::ry(-f))
            .mul(&Xf::tr(0.0, -5.0, -7.0))
            .mul(&Xf::scale(2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0))
    } else {
        let rot: f32 = cprop(props, "rotation")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        Xf::tr(8.0, 8.0, 8.0)
            .mul(&Xf::ry(-rot * 22.5))
            .mul(&Xf::scale(2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0))
    };
    // `flag.y = -32` ; le `xRot` de balancement dépend du temps et de la
    // position du bloc (animation), non appliqué au maillage statique.
    let flag = CodeCube::new([-10.0, 0.0, -2.0], [20.0, 40.0, 1.0], [0.0, 0.0], ts, tex);
    let flag_pose = Xf::tr(0.0, -32.0, 0.0);
    let pole = CodeCube::new([-1.0, -30.0, -1.0], [2.0, 42.0, 2.0], [44.0, 0.0], ts, tex);
    let bar = CodeCube::new([-10.0, -32.0, -1.0], [20.0, 2.0, 2.0], [0.0, 42.0], ts, tex);
    let mut parts = vec![part(vec![flag], flag_pose), part(vec![bar], Xf::id())];
    if !wall {
        parts.push(part(vec![pole], Xf::id()));
    }
    build_code_model(&parts, &outer)
}

/// **Crâne / tête** (`SkullBlockRenderer`) : sol (`rotation` 0..15) ou mural
/// (`facing`), avec le modèle par type (crâne mobile, tête humanoïde + chapeau,
/// tête piglin + oreilles, tête de dragon + mâchoire).
fn skull_code_model(name: &str, props: &[(String, String)]) -> Option<ResolvedModel> {
    let base = name.replace("_wall", "");
    let ty = base.trim_end_matches("_skull").trim_end_matches("_head");
    let wall = name.contains("_wall");
    let (phi, t) = if wall {
        let facing = cprop(props, "facing").unwrap_or("north");
        let seg = facing_segment(opposite_dir(facing));
        let (sx, sz) = match facing {
            "west" => (-1.0, 0.0),
            "east" => (1.0, 0.0),
            "north" => (0.0, -1.0),
            _ => (0.0, 1.0),
        };
        (segment_degrees(seg), [8.0 - 4.0 * sx, 4.0, 8.0 - 4.0 * sz])
    } else {
        let rot: i32 = cprop(props, "rotation")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        (segment_degrees(rot), [8.0, 0.0, 8.0])
    };
    let head_pose = Xf::ry(phi);
    let outer = Xf::tr(t[0], t[1], t[2]).mul(&Xf::scale(-1.0, -1.0, 1.0));
    match ty {
        "skeleton" | "wither_skeleton" | "creeper" => {
            let tex = match ty {
                "skeleton" => "minecraft_textures_entity_skeleton_skeleton",
                "wither_skeleton" => "minecraft_textures_entity_skeleton_wither_skeleton",
                _ => "minecraft_textures_entity_creeper_creeper",
            };
            let ts = [64.0, 32.0];
            let head = CodeCube::new([-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 0.0], ts, tex);
            Some(build_code_model(&[part(vec![head], head_pose)], &outer))
        }
        "zombie" | "player" => {
            let (tex, ts) = if ty == "zombie" {
                ("minecraft_textures_entity_zombie_zombie", [64.0, 64.0])
            } else {
                ("minecraft_textures_entity_player_wide_steve", [64.0, 64.0])
            };
            let head = CodeCube::new([-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [0.0, 0.0], ts, tex);
            let hat = CodeCube::new([-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], [32.0, 0.0], ts, tex)
                .grown(0.25);
            Some(build_code_model(
                &[part(vec![head, hat], head_pose)],
                &outer,
            ))
        }
        "piglin" => {
            let tex = "minecraft_textures_entity_piglin_piglin";
            let ts = [64.0, 64.0];
            let head = vec![
                CodeCube::new([-5.0, -8.0, -4.0], [10.0, 8.0, 8.0], [0.0, 0.0], ts, tex),
                CodeCube::new([-2.0, -4.0, -5.0], [4.0, 4.0, 1.0], [31.0, 1.0], ts, tex),
                CodeCube::new([2.0, -2.0, -5.0], [1.0, 2.0, 1.0], [2.0, 4.0], ts, tex),
                CodeCube::new([-3.0, -2.0, -5.0], [1.0, 2.0, 1.0], [2.0, 0.0], ts, tex),
            ];
            let ear_l = CodeCube::new([0.0, 0.0, -2.0], [1.0, 5.0, 4.0], [51.0, 6.0], ts, tex);
            let ear_r = CodeCube::new([-1.0, 0.0, -2.0], [1.0, 5.0, 4.0], [39.0, 6.0], ts, tex);
            let ear_l_pose = head_pose.mul(&pose_xyz(4.5, -6.0, 0.0, 0.0, 0.0, -30.0));
            let ear_r_pose = head_pose.mul(&pose_xyz(-4.5, -6.0, 0.0, 0.0, 0.0, 30.0));
            Some(build_code_model(
                &[
                    part(head, head_pose),
                    part(vec![ear_l], ear_l_pose),
                    part(vec![ear_r], ear_r_pose),
                ],
                &outer,
            ))
        }
        "dragon" => {
            let tex = "minecraft_textures_entity_enderdragon_dragon";
            let ts = [256.0, 256.0];
            // `renderToBuffer` : T(0, -0.374375, 0) · S(0.75).
            let extra = Xf::tr(0.0, -0.374375 * 16.0, 0.0).mul(&Xf::scale(0.75, 0.75, 0.75));
            let head = vec![
                CodeCube::new(
                    [-6.0, -1.0, -24.0],
                    [12.0, 5.0, 16.0],
                    [176.0, 44.0],
                    ts,
                    tex,
                ),
                CodeCube::new(
                    [-8.0, -8.0, -10.0],
                    [16.0, 16.0, 16.0],
                    [112.0, 30.0],
                    ts,
                    tex,
                ),
                CodeCube::new([-5.0, -12.0, -4.0], [2.0, 4.0, 6.0], [0.0, 0.0], ts, tex).mirrored(),
                CodeCube::new([-5.0, -3.0, -22.0], [2.0, 2.0, 4.0], [112.0, 0.0], ts, tex),
                CodeCube::new([3.0, -12.0, -4.0], [2.0, 4.0, 6.0], [0.0, 0.0], ts, tex),
                CodeCube::new([3.0, -3.0, -22.0], [2.0, 2.0, 4.0], [112.0, 0.0], ts, tex),
            ];
            // Mâchoire : enfant de la tête ; `xRot` au repos (animation = 0) = 0.2 rad.
            let jaw = CodeCube::new(
                [-6.0, 0.0, -16.0],
                [12.0, 4.0, 16.0],
                [176.0, 65.0],
                ts,
                tex,
            );
            let head_pose = extra.mul(&head_pose);
            let jaw_pose = head_pose.mul(&pose_xyz(0.0, 4.0, -8.0, 0.2f32.to_degrees(), 0.0, 0.0));
            Some(build_code_model(
                &[part(head, head_pose), part(vec![jaw], jaw_pose)],
                &outer,
            ))
        }
        _ => None,
    }
}

/// **Conduit** (`ConduitRenderer`, inactif) : coquille 6³ centrée (rotation
/// d'animation au repos).
fn conduit_code_model() -> ResolvedModel {
    let tex = "minecraft_textures_entity_conduit_base";
    let shell = CodeCube::new(
        [-3.0, -3.0, -3.0],
        [6.0, 6.0, 6.0],
        [0.0, 0.0],
        [32.0, 16.0],
        tex,
    );
    build_code_model(&[part(vec![shell], Xf::id())], &Xf::tr(8.0, 8.0, 8.0))
}

/// **Pot décoré** (`DecoratedPotRenderer`) : col + fond + couvercle + 4 faces
/// (seule la face NORTH de chaque plan est rendue, comme `EnumSet.of(NORTH)`),
/// orienté `facing`.
fn pot_code_model(props: &[(String, String)]) -> ResolvedModel {
    let facing = cprop(props, "facing").unwrap_or("north");
    let base_tex = "minecraft_textures_entity_decorated_pot_decorated_pot_base";
    let side_tex = "minecraft_textures_entity_decorated_pot_decorated_pot_side";
    let base_ts = [32.0, 32.0];
    let side_ts = [16.0, 16.0];
    let neck = vec![
        CodeCube::new(
            [4.0, 17.0, 4.0],
            [8.0, 3.0, 8.0],
            [0.0, 0.0],
            base_ts,
            base_tex,
        )
        .grown(-0.1),
        CodeCube::new(
            [5.0, 20.0, 5.0],
            [6.0, 1.0, 6.0],
            [0.0, 5.0],
            base_ts,
            base_tex,
        )
        .grown(0.2),
    ];
    let neck_pose = pose_xyz(0.0, 37.0, 16.0, 180.0, 0.0, 0.0);
    let top = CodeCube::new(
        [0.0, 0.0, 0.0],
        [14.0, 0.0, 14.0],
        [-14.0, 13.0],
        base_ts,
        base_tex,
    );
    let bottom = CodeCube::new(
        [0.0, 0.0, 0.0],
        [14.0, 0.0, 14.0],
        [-14.0, 13.0],
        base_ts,
        base_tex,
    );
    let side = CodeCube::new(
        [0.0, 0.0, 0.0],
        [14.0, 16.0, 0.0],
        [1.0, 0.0],
        side_ts,
        side_tex,
    )
    .only_java_face(3);
    let outer = Xf::tr(8.0, 0.0, 8.0)
        .mul(&Xf::ry(180.0 - to_y_rot(facing)))
        .mul(&Xf::tr(-8.0, 0.0, -8.0));
    build_code_model(
        &[
            part(neck, neck_pose),
            part(vec![top], pose_xyz(1.0, 16.0, 1.0, 0.0, 0.0, 0.0)),
            part(vec![bottom], pose_xyz(1.0, 0.0, 1.0, 0.0, 0.0, 0.0)),
            part(
                vec![side.clone()],
                pose_xyz(15.0, 16.0, 1.0, 0.0, 0.0, 180.0),
            ),
            part(
                vec![side.clone()],
                pose_xyz(1.0, 16.0, 1.0, 0.0, -90.0, 180.0),
            ),
            part(
                vec![side.clone()],
                pose_xyz(15.0, 16.0, 15.0, 0.0, 90.0, 180.0),
            ),
            part(vec![side], pose_xyz(1.0, 16.0, 15.0, 180.0, 0.0, 0.0)),
        ],
        &outer,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::state_with;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// La variante représentative est celle de l'**état par défaut** : bûche
    /// verticale (`axis=y`), dalle basse (`type=bottom`), neige `layers=1`
    /// (jamais `snow_block`, cube plein) — choix déterministe.
    #[test]
    fn modele_par_defaut_suit_letat_par_defaut() {
        data();
        assert_eq!(
            default_model("oak_log").as_deref(),
            Some("minecraft:block/oak_log")
        );
        assert_eq!(
            default_model("oak_slab").as_deref(),
            Some("minecraft:block/oak_slab")
        );
        assert_eq!(
            default_model("snow").as_deref(),
            Some("minecraft:block/snow_height2")
        );
        assert_eq!(
            default_model("oak_stairs").as_deref(),
            Some("minecraft:block/oak_stairs"),
            "escalier droit bas"
        );
        assert_eq!(
            default_model("cactus").as_deref(),
            Some("minecraft:block/cactus")
        );
        // Déterminisme : deux appels identiques.
        assert_eq!(default_model("snow"), default_model("snow"));
    }

    /// Blocs **multipart** : le modèle représentatif est le premier `apply`
    /// (post), jamais un cube plein — c'est ce qui les classe en `Kind::Model`.
    #[test]
    fn modele_par_defaut_des_multipart() {
        data();
        assert_eq!(
            default_model("oak_fence").as_deref(),
            Some("minecraft:block/oak_fence_post")
        );
        assert_eq!(
            default_model("nether_brick_fence").as_deref(),
            Some("minecraft:block/nether_brick_fence_post")
        );
        assert_eq!(
            default_model("cobblestone_wall").as_deref(),
            Some("minecraft:block/cobblestone_wall_post")
        );
        assert_eq!(
            default_model("glass_pane").as_deref(),
            Some("minecraft:block/glass_pane_post")
        );
        assert_eq!(
            default_model("iron_bars").as_deref(),
            Some("minecraft:block/iron_bars_post_ends")
        );
    }

    /// Les familles de blocs supportées ne sont **jamais** classées « cube
    /// plein » par le registre (leur modèle représentatif n'a pas de boîte
    /// 16³), et il se résout sans erreur.
    ///
    /// Le lit (`red_bed`) est hors liste : ses assets 1.20.1 n'ont **aucune
    /// géométrie** (`block/bed` = textures seules ; Vanilla le dessine via un
    /// `BlockEntityRenderer`). Sa géométrie visible vient désormais de la
    /// table de **code** ci-dessus (`code_model`, MCP-Reborn) ; sa collision,
    /// elle, vient des données Prismarine.
    #[test]
    fn familles_supportees_ne_sont_pas_des_cubes() {
        data();
        for name in [
            "oak_fence",
            "nether_brick_fence",
            "cobblestone_wall",
            "glass_pane",
            "iron_bars",
            "oak_door",
            "iron_door",
            "oak_trapdoor",
            "iron_trapdoor",
            "torch",
            "wall_torch",
            "ladder",
            "lantern",
            "chain",
            "snow",
            "grass",
            "dandelion",
            "poppy",
            "wheat",
            "carrots",
            "potatoes",
            "beetroots",
            "sugar_cane",
            "oak_pressure_plate",
            "stone_button",
            "lever",
        ] {
            let model_name =
                default_model(name).unwrap_or_else(|| panic!("{name} : blockstate sans modèle"));
            let model = load_block_model(&model_name)
                .unwrap_or_else(|| panic!("{name} : modèle {model_name} non résolu"));
            assert!(!model.boxes.is_empty(), "{name} : modèle sans boîte");
            assert!(
                crate::render::models::find_full_box(&model).is_none(),
                "{name} ({model_name}) : ne doit pas être classé cube plein"
            );
        }
        // Lit : le JSON n'a pas de géométrie (limitation documentée des
        // assets) — la table de code fournit les boîtes pour le rendu.
        let bed = load_block_model(&default_model("red_bed").expect("blockstate du lit"))
            .expect("modèle du lit");
        assert!(
            bed.boxes.is_empty(),
            "le lit n'a pas de géométrie dans ces assets"
        );
        let code = code_model("red_bed", &[("part".to_string(), "head".to_string())])
            .expect("modèle de code du lit");
        assert!(
            !code.boxes.is_empty(),
            "le lit doit avoir une géométrie de code"
        );
    }

    /// La table de code couvre les familles de blocs à `BlockEntityRenderer`
    /// (assets sans `elements`) et **pas** les autres : chaque modèle a des
    /// boîtes, des faces texturées et pas de boîte pleine 16³ (classement
    /// `Kind::Model` préservé).
    #[test]
    fn modeles_de_code_des_blocs_a_entite() {
        data();
        let cases: &[(&str, &[(&str, &str)])] = &[
            ("chest", &[("facing", "north"), ("type", "single")]),
            ("trapped_chest", &[("facing", "east"), ("type", "left")]),
            ("ender_chest", &[("facing", "south")]),
            ("red_bed", &[("facing", "north"), ("part", "head")]),
            ("red_bed", &[("facing", "east"), ("part", "foot")]),
            ("white_bed", &[("facing", "west"), ("part", "head")]),
            ("shulker_box", &[("facing", "up")]),
            ("light_blue_shulker_box", &[("facing", "north")]),
            ("oak_sign", &[("rotation", "3")]),
            ("oak_wall_sign", &[("facing", "east")]),
            (
                "oak_hanging_sign",
                &[("rotation", "0"), ("attached", "false")],
            ),
            ("oak_wall_hanging_sign", &[("facing", "south")]),
            ("white_banner", &[("rotation", "1")]),
            ("white_wall_banner", &[("facing", "west")]),
            ("skeleton_skull", &[("rotation", "8")]),
            ("skeleton_wall_skull", &[("facing", "north")]),
            ("player_head", &[("rotation", "0")]),
            ("dragon_head", &[("rotation", "4")]),
            ("conduit", &[]),
            ("decorated_pot", &[("facing", "north")]),
        ];
        for (name, props) in cases {
            let props: Vec<(String, String)> = props
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            let model = code_model(name, &props)
                .unwrap_or_else(|| panic!("{name} : pas de modèle de code"));
            assert!(!model.boxes.is_empty(), "{name} : modèle de code vide");
            assert!(
                crate::render::models::find_full_box(&model).is_none(),
                "{name} : ne doit pas être un cube plein"
            );
            for b in &model.boxes {
                assert!(!b.faces.is_empty(), "{name} : boîte sans face");
                for f in &b.faces {
                    assert!(
                        f.texture.starts_with("minecraft_textures_"),
                        "{name} : texture d'atlas invalide {}",
                        f.texture
                    );
                    assert!(
                        f.uv[0] >= 0.0 && f.uv[1] >= 0.0,
                        "{name} : UV négatifs {:?}",
                        f.uv
                    );
                }
            }
        }
        // Hors familles : aucun modèle de code (le JSON fait foi).
        for name in ["stone", "oak_stairs", "oak_log", "piston_head", "water"] {
            assert!(
                code_model(name, &[]).is_none(),
                "{name} : pas de modèle de code"
            );
        }
    }

    /// **Tous** les blocs des familles prioritaires (coffre, lit, shulker,
    /// panneaux, bannières, crânes, conduit, pot décoré) ont un modèle de code
    /// pour leur état par défaut — sans quoi ils resteraient invisibles
    /// (assets sans `elements`). Soit 128 blocs en 1.20.1.
    #[test]
    fn familles_prioritaires_toutes_couvertes() {
        data();
        let mut n = 0usize;
        for id in 0..crate::minecraft_data::block_count() as u16 {
            let name = crate::minecraft_data::block_name(id);
            let family = name == "chest"
                || name == "trapped_chest"
                || name == "ender_chest"
                || name == "shulker_box"
                || name == "conduit"
                || name == "decorated_pot"
                || name.ends_with("_bed")
                || name.ends_with("_shulker_box")
                || name.ends_with("_sign")
                || name.ends_with("_banner")
                || SKULL_BLOCKS.contains(&name);
            if !family {
                continue;
            }
            let state = crate::world::block::default_state(id);
            let props = crate::world::block::state_properties(state);
            let model =
                code_model(name, props).unwrap_or_else(|| panic!("{name} : pas de modèle de code"));
            assert!(!model.boxes.is_empty(), "{name} : modèle de code vide");
            n += 1;
        }
        assert_eq!(
            n, 128,
            "familles prioritaires 1.20.1 (3 + 16 + 17 + 22 + 22 + 32 + 14 + 1 + 1)"
        );
    }

    // ── Connexions des barrières / murets / vitres (`updateShape`) ──────────

    /// Identifiant de bloc par nom.
    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    fn stone() -> u16 {
        crate::world::block::default_state(crate::world::chunk::BLOCK_STONE)
    }

    fn prop_of(state: u16, name: &str) -> &'static str {
        property(state, name).unwrap_or("<absente>")
    }

    /// Voisinage de test : états par offset relatif (défaut : air).
    #[derive(Default)]
    struct Neigh(std::collections::HashMap<(i32, i32, i32), u16>);

    impl Neigh {
        fn at(mut self, dx: i32, dy: i32, dz: i32, state: u16) -> Self {
            self.0.insert((dx, dy, dz), state);
            self
        }
        fn get(&self, dx: i32, dy: i32, dz: i32) -> u16 {
            self.0.get(&(dx, dy, dz)).copied().unwrap_or(0)
        }
        fn virtual_state(&self, state: u16) -> u16 {
            connected_state(state, |dx, dy, dz| self.get(dx, dy, dz))
        }
    }

    /// **Barrières** (`FenceBlock.connectsTo`) : droite (nord-sud), coin
    /// (nord-est), T (nord-est-sud) et croix (4 côtés) — propriétés de
    /// connexion déduites des voisins, `waterlogged` conservé.
    #[test]
    fn barriere_droite_coin_t_croix() {
        data();
        let fence = id("oak_fence");
        let base = crate::world::block::default_state(fence);
        let st = stone();

        let alone = Neigh::default().virtual_state(base);
        for p in ["north", "east", "south", "west"] {
            assert_eq!(prop_of(alone, p), "false", "seule : {p}");
        }

        let straight = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .virtual_state(base);
        assert_eq!(
            (prop_of(straight, "north"), prop_of(straight, "south")),
            ("true", "true")
        );
        assert_eq!(
            (prop_of(straight, "east"), prop_of(straight, "west")),
            ("false", "false")
        );

        let corner = Neigh::default()
            .at(0, 0, -1, st)
            .at(1, 0, 0, st)
            .virtual_state(base);
        assert_eq!(
            (prop_of(corner, "north"), prop_of(corner, "east")),
            ("true", "true")
        );
        assert_eq!(
            (prop_of(corner, "south"), prop_of(corner, "west")),
            ("false", "false")
        );

        let t = Neigh::default()
            .at(0, 0, -1, st)
            .at(1, 0, 0, st)
            .at(0, 0, 1, st)
            .virtual_state(base);
        assert_eq!(
            (
                prop_of(t, "north"),
                prop_of(t, "east"),
                prop_of(t, "south"),
                prop_of(t, "west")
            ),
            ("true", "true", "true", "false")
        );

        let cross = Neigh::default()
            .at(0, 0, -1, st)
            .at(1, 0, 0, st)
            .at(0, 0, 1, st)
            .at(-1, 0, 0, st)
            .virtual_state(base);
        for p in ["north", "east", "south", "west"] {
            assert_eq!(prop_of(cross, p), "true", "croix : {p}");
        }

        // `waterlogged` est conservé par l'état virtuel.
        let wet = state_with(fence, &[("waterlogged", "true")]).unwrap();
        let wet_v = Neigh::default().at(0, 0, -1, st).virtual_state(wet);
        assert_eq!(prop_of(wet_v, "waterlogged"), "true");
        assert_eq!(prop_of(wet_v, "north"), "true");
    }

    /// **Barrières : types de voisins** — plein oui ; air, plante, feuilles,
    /// dalle, melon non ; barrière de même bois oui, bois différent non ;
    /// barrière de clôture selon l'axe de son `facing`.
    #[test]
    fn barriere_types_de_voisins() {
        data();
        let fence = id("oak_fence");
        let base = crate::world::block::default_state(fence);
        let st = stone();
        let with = |dx: i32, dz: i32, state: u16| {
            Neigh::default().at(dx, 0, dz, state).virtual_state(base)
        };

        assert_eq!(
            prop_of(Neigh::default().virtual_state(base), "north"),
            "false",
            "air"
        );
        let plant = crate::world::block::default_state(crate::world::chunk::BLOCK_GRASS_PLANT);
        assert_eq!(prop_of(with(0, -1, plant), "north"), "false", "plante");
        let leaves = crate::world::block::default_state(id("oak_leaves"));
        assert_eq!(prop_of(with(0, -1, leaves), "north"), "false", "feuilles");
        let slab = state_with(id("oak_slab"), &[("type", "bottom")]).unwrap();
        assert_eq!(prop_of(with(0, -1, slab), "north"), "false", "dalle");
        let glass = crate::world::block::default_state(crate::world::chunk::BLOCK_GLASS);
        assert_eq!(prop_of(with(0, -1, glass), "north"), "true", "verre plein");
        assert_eq!(prop_of(with(0, -1, st), "north"), "true", "pierre");
        let melon = crate::world::block::default_state(id("melon"));
        assert_eq!(prop_of(with(0, -1, melon), "north"), "false", "melon exclu");

        // Même bois seulement (`isSameFence`) : le nether_brick_fence ne se
        // connecte qu'à lui-même.
        let nether = crate::world::block::default_state(id("nether_brick_fence"));
        assert_eq!(
            prop_of(with(0, -1, nether), "north"),
            "false",
            "bois différent"
        );
        assert_eq!(
            prop_of(
                Neigh::default().at(0, 0, -1, nether).virtual_state(nether),
                "north"
            ),
            "true",
            "nether_brick_fence : même famille"
        );
        assert_eq!(prop_of(with(0, -1, base), "north"), "true", "même bois");

        // Barrière de clôture : axe du `facing` perpendiculaire à la direction.
        let gate = id("oak_fence_gate");
        let gate_west = state_with(gate, &[("facing", "west")]).unwrap();
        let gate_north = state_with(gate, &[("facing", "north")]).unwrap();
        assert_eq!(
            prop_of(with(0, -1, gate_west), "north"),
            "true",
            "est-ouest → nord"
        );
        assert_eq!(
            prop_of(with(0, -1, gate_north), "north"),
            "false",
            "nord-sud → nord"
        );
        assert_eq!(
            prop_of(with(1, 0, gate_north), "east"),
            "true",
            "nord-sud → est"
        );
        assert_eq!(
            prop_of(with(1, 0, gate_west), "east"),
            "false",
            "est-ouest → est"
        );
    }

    /// **Murets** (`WallBlock.updateShape`) : `up` (poste) et hauteur des côtés
    /// (`low`/`tall`) selon le bloc au-dessus et l'asymétrie des connexions.
    #[test]
    fn muret_up_et_hauteurs() {
        data();
        let wall = id("cobblestone_wall");
        let base = crate::world::block::default_state(wall);
        let st = stone();

        // Seul : aucune connexion, poste (`up=true`).
        let alone = Neigh::default().virtual_state(base);
        assert_eq!(prop_of(alone, "up"), "true", "poste seul");
        for p in ["north", "east", "south", "west"] {
            assert_eq!(prop_of(alone, p), "none");
        }

        // Voisin plein au nord, air au-dessus : côté bas + poste (asymétrie).
        let low = Neigh::default().at(0, 0, -1, st).virtual_state(base);
        assert_eq!(prop_of(low, "north"), "low");
        assert_eq!(prop_of(low, "up"), "true");

        // Bloc plein au-dessus : côté haut.
        let tall = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 1, 0, st)
            .virtual_state(base);
        assert_eq!(prop_of(tall, "north"), "tall");
        assert_eq!(prop_of(tall, "up"), "true");

        // Segment droit nord-sud, air au-dessus : pas de poste.
        let straight = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .virtual_state(base);
        assert_eq!(
            (prop_of(straight, "north"), prop_of(straight, "south")),
            ("low", "low")
        );
        assert_eq!(
            prop_of(straight, "up"),
            "false",
            "côtés opposés : pas de poste"
        );

        // … avec bloc plein au-dessus : côtés hauts, toujours pas de poste.
        let straight_tall = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .at(0, 1, 0, st)
            .virtual_state(base);
        assert_eq!(
            (
                prop_of(straight_tall, "north"),
                prop_of(straight_tall, "south")
            ),
            ("tall", "tall")
        );
        assert_eq!(prop_of(straight_tall, "up"), "false");

        // Muret au-dessus (`up=true`) : poste levé (règle 1 de `shouldRaisePost`).
        let wall_above = crate::world::block::default_state(wall);
        let raised = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .at(0, 1, 0, wall_above)
            .virtual_state(base);
        assert_eq!(prop_of(raised, "up"), "true", "muret au-dessus");

        // Clôture au-dessus : côtés bas (test latéral non couvert), poste levé
        // par la tranche basse (`isCovered`, pas `WALL_POST_OVERRIDE`).
        let fence_above = crate::world::block::default_state(id("oak_fence"));
        let covered = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .at(0, 1, 0, fence_above)
            .virtual_state(base);
        assert_eq!(
            (prop_of(covered, "north"), prop_of(covered, "south")),
            ("low", "low")
        );
        assert_eq!(prop_of(covered, "up"), "true", "clôture au-dessus");

        // Torche au-dessus (`WALL_POST_OVERRIDE`) : poste levé.
        let torch = crate::world::block::default_state(crate::world::chunk::BLOCK_TORCH);
        let torch_above = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .at(0, 1, 0, torch)
            .virtual_state(base);
        assert_eq!(prop_of(torch_above, "up"), "true", "torche au-dessus");

        // Dalle basse au-dessus : côtés hauts → pas de poste (flag6).
        let slab = state_with(id("oak_slab"), &[("type", "bottom")]).unwrap();
        let slab_above = Neigh::default()
            .at(0, 0, -1, st)
            .at(0, 0, 1, st)
            .at(0, 1, 0, slab)
            .virtual_state(base);
        assert_eq!(
            (prop_of(slab_above, "north"), prop_of(slab_above, "south")),
            ("tall", "tall")
        );
        assert_eq!(prop_of(slab_above, "up"), "false");
    }

    /// **Vitres et barreaux** (`IronBarsBlock.attachsTo`) : connexion à la
    /// pierre, aux autres `IronBarsBlock` et aux murets ; jamais à l'air, aux
    /// plantes, feuilles ou barrières.
    #[test]
    fn vitre_et_barreaux_connexions() {
        data();
        let pane = id("glass_pane");
        let bars = id("iron_bars");
        let st = stone();
        let pane_state = crate::world::block::default_state(pane);
        let bars_state = crate::world::block::default_state(bars);
        let with = |base: u16, dx: i32, dz: i32, state: u16| {
            Neigh::default().at(dx, 0, dz, state).virtual_state(base)
        };

        assert_eq!(
            prop_of(Neigh::default().virtual_state(pane_state), "north"),
            "false",
            "vitre seule"
        );
        assert_eq!(
            prop_of(with(pane_state, 0, -1, st), "north"),
            "true",
            "vitre + pierre"
        );
        let plant = crate::world::block::default_state(crate::world::chunk::BLOCK_GRASS_PLANT);
        assert_eq!(
            prop_of(with(pane_state, 0, -1, plant), "north"),
            "false",
            "vitre + plante"
        );
        let leaves = crate::world::block::default_state(id("oak_leaves"));
        assert_eq!(
            prop_of(with(pane_state, 0, -1, leaves), "north"),
            "false",
            "vitre + feuilles"
        );
        assert_eq!(
            prop_of(with(pane_state, 0, -1, bars_state), "north"),
            "true",
            "vitre + barreaux"
        );
        let stained = crate::world::block::default_state(id("red_stained_glass_pane"));
        assert_eq!(
            prop_of(with(pane_state, 0, -1, stained), "north"),
            "true",
            "vitre + vitre teintée"
        );
        let wall = crate::world::block::default_state(id("cobblestone_wall"));
        assert_eq!(
            prop_of(with(pane_state, 0, -1, wall), "north"),
            "true",
            "vitre + muret"
        );
        let fence = crate::world::block::default_state(id("oak_fence"));
        assert_eq!(
            prop_of(with(pane_state, 0, -1, fence), "north"),
            "false",
            "vitre + barrière"
        );

        assert_eq!(
            prop_of(with(bars_state, 0, -1, pane_state), "north"),
            "true",
            "barreaux + vitre"
        );
        assert_eq!(
            prop_of(with(bars_state, 0, -1, wall), "north"),
            "true",
            "barreaux + muret"
        );
        assert_eq!(
            prop_of(with(bars_state, 0, -1, fence), "north"),
            "false",
            "barreaux + barrière"
        );
        assert_eq!(
            prop_of(with(bars_state, 0, -1, st), "north"),
            "true",
            "barreaux + pierre"
        );
    }

    /// **`Block.isFaceFull`** sur les formes réelles : cube plein (toutes
    /// faces), dalle (seule la face du bas d'une dalle basse est pleine, comme
    /// Vanilla), escalier orienté (face arrière pleine), barrière (aucune).
    #[test]
    fn is_face_full_sur_formes_reelles() {
        data();
        use crate::world::chunk::BLOCK_OAK_STAIRS;
        let full = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        for dir in [
            Face::North,
            Face::East,
            Face::South,
            Face::West,
            Face::Up,
            Face::Down,
        ] {
            assert!(is_face_full(&full, dir), "cube plein : {dir:?}");
        }

        let boxes = |state: u16| crate::physics::collision::block_collision_boxes_for_state(state);
        let bottom = boxes(state_with(id("oak_slab"), &[("type", "bottom")]).unwrap());
        assert!(
            is_face_full(bottom, Face::Down),
            "dalle basse : dessous plein"
        );
        assert!(
            !is_face_full(bottom, Face::Up),
            "dalle basse : dessus non plein (Vanilla)"
        );
        assert!(
            !is_face_full(bottom, Face::North),
            "dalle basse : côté non plein"
        );
        let top = boxes(state_with(id("oak_slab"), &[("type", "top")]).unwrap());
        assert!(is_face_full(top, Face::Up), "dalle haute : dessus plein");
        assert!(
            !is_face_full(top, Face::Down),
            "dalle haute : dessous non plein"
        );

        let stairs = boxes(state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap());
        assert!(
            is_face_full(stairs, Face::East),
            "escalier est : face arrière pleine"
        );
        assert!(
            !is_face_full(stairs, Face::North),
            "escalier est : côté non plein"
        );

        let fence = boxes(crate::world::block::default_state(id("oak_fence")));
        for dir in [Face::North, Face::East, Face::Up] {
            assert!(
                !is_face_full(fence, dir),
                "barrière : jamais pleine ({dir:?})"
            );
        }
    }

    /// **Non-régression** : les blocs sans connexions ne sont jamais modifiés,
    /// et `connect_family` ne couvre que les trois familles Vanilla.
    #[test]
    fn etat_virtuel_inchange_pour_les_autres_blocs() {
        data();
        use crate::world::chunk::{BLOCK_OAK_STAIRS, BLOCK_STONE};

        let stairs = state_with(BLOCK_OAK_STAIRS, &[("facing", "east")]).unwrap();
        assert_eq!(
            Neigh::default().virtual_state(stairs),
            stairs,
            "escalier inchangé"
        );
        let st = crate::world::block::default_state(BLOCK_STONE);
        assert_eq!(Neigh::default().virtual_state(st), st, "pierre inchangée");

        assert_eq!(connect_family(id("oak_fence")), Some(ConnectFamily::Fence));
        assert_eq!(
            connect_family(id("nether_brick_fence")),
            Some(ConnectFamily::Fence)
        );
        assert_eq!(
            connect_family(id("cobblestone_wall")),
            Some(ConnectFamily::Wall)
        );
        assert_eq!(connect_family(id("glass_pane")), Some(ConnectFamily::Bars));
        assert_eq!(connect_family(id("iron_bars")), Some(ConnectFamily::Bars));
        assert_eq!(
            connect_family(id("oak_fence_gate")),
            None,
            "barrière de clôture exclue"
        );
        assert_eq!(connect_family(id("oak_door")), None);
        assert_eq!(connect_family(BLOCK_STONE), None);
    }

    /// **Non-régression** : la table dense de connexion (`id de bloc ->
    /// drapeaux`) est strictement égale au calcul direct par nom sur **tous**
    /// les blocs du registre Prismarine (famille, exception, tags FENCES /
    /// WOODEN_FENCES / WALLS / barreaux / portails / WALL_POST_OVERRIDE).
    #[test]
    fn table_dense_connexions_egale_le_calcul_direct() {
        data();
        let count = crate::minecraft_data::block_count();
        assert!(count > 1000, "registre Prismarine attendu ({count} blocs)");
        let mut fences = 0usize;
        let mut walls = 0usize;
        let mut bars = 0usize;
        for b in 0..count as u32 {
            let id = b as u16;
            let dense = connect_info(id);
            let slow = connect_info_slow(id);
            assert_eq!(dense, slow, "bloc {id} ({})", crate::minecraft_data::block_name(id));
            assert_eq!(connect_family(id), slow.family);
            assert_eq!(is_exception_for_connection(id), slow.exception);
            assert_eq!(is_fence(id), slow.fence);
            assert_eq!(is_wooden_fence(id), slow.wooden_fence);
            assert_eq!(is_wall(id), slow.wall);
            assert_eq!(is_iron_bars_like(id), slow.bars);
            assert_eq!(is_fence_gate(id), slow.fence_gate);
            assert_eq!(is_wall_post_override(id), slow.wall_post_override);
            if dense.family == Some(ConnectFamily::Fence) {
                fences += 1;
            } else if dense.family == Some(ConnectFamily::Wall) {
                walls += 1;
            } else if dense.family == Some(ConnectFamily::Bars) {
                bars += 1;
            }
        }
        assert!(fences >= 10 && walls >= 10 && bars >= 10);
    }

    /// **Mesure reproductible** (`#[ignore]`) : classification de voisins de
    /// connexions (mesher/collisions) par noms/suffixes contre table dense.
    /// `cargo test --bin minecraft_rs --profile test bench_connexions_blocs_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_connexions_blocs_dense() {
        data();
        let mut ids = Vec::new();
        for name in [
            "oak_fence", "nether_brick_fence", "crimson_fence", "cobblestone_wall",
            "blackstone_wall", "glass_pane", "white_stained_glass_pane", "iron_bars",
            "oak_fence_gate", "oak_leaves", "azalea_leaves", "pumpkin", "melon",
            "white_shulker_box", "torch", "soul_torch", "redstone_torch", "tripwire",
            "oak_pressure_plate", "oak_sign", "oak_hanging_sign", "white_banner",
            "stone", "dirt", "water", "air",
        ] {
            if let Some(id) = crate::minecraft_data::id_by_name(name) {
                ids.push(id);
            }
        }
        assert!(ids.len() >= 20);
        let n = 400_000usize;
        let old = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let id = ids[i % ids.len()];
                let info = connect_info_slow(id);
                acc = acc.wrapping_add(info.family.is_some() as usize)
                    + info.exception as usize
                    + info.fence as usize
                    + info.wooden_fence as usize
                    + info.wall as usize
                    + info.bars as usize
                    + info.fence_gate as usize
                    + info.wall_post_override as usize;
            }
            std::hint::black_box(acc)
        };
        let new = || -> usize {
            let mut acc = 0usize;
            for i in 0..n {
                let id = ids[i % ids.len()];
                acc = acc.wrapping_add(connect_family(id).is_some() as usize)
                    + is_exception_for_connection(id) as usize
                    + is_fence(id) as usize
                    + is_wooden_fence(id) as usize
                    + is_wall(id) as usize
                    + is_iron_bars_like(id) as usize
                    + is_fence_gate(id) as usize
                    + is_wall_post_override(id) as usize;
            }
            std::hint::black_box(acc)
        };
        let _ = (old(), new());
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let a = old();
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            let b = new();
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box((a, b));
        }
        println!(
            "[CONNEXIONS-BLOCS] {n} classifications : direct {best_old:.3} ms → table dense {best_new:.3} ms (×{:.1})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}

// ─────────────────────────── UV lock (FaceBakery) ────────────────────────────

/// Matrice de rotation locale→globale d'une direction (`BlockMath.VANILLA_UV_TRANSFORM_LOCAL_TO_GLOBAL`).
/// Indexation `Face` du moteur : North=0, South=1, West=2, East=3, Down=4, Up=5.
fn uv_local_to_global(dir: u8) -> cgmath::Matrix4<f32> {
    use cgmath::{Deg, Matrix4};
    match dir {
        0 => Matrix4::from_angle_y(Deg(180.0)), // north
        1 => Matrix4::from_scale(1.0),           // south (identité)
        2 => Matrix4::from_angle_y(Deg(-90.0)), // west
        3 => Matrix4::from_angle_y(Deg(90.0)),  // east
        4 => Matrix4::from_angle_x(Deg(90.0)),  // down
        _ => Matrix4::from_angle_x(Deg(-90.0)), // up
    }
}

/// Port de `FaceBakery.recomputeUVs` + `BlockMath.getUVLockTransform`
/// (1.20.1) pour une face de modèle tournée par une variante `x`/`y`.
///
/// Renvoie le nouveau rectangle UV (`[u1, v1, u2, v2]`, unités 0..16) et la
/// nouvelle rotation UV en quarts de tour (0..3). La rotation d'élément
/// (`elements[].rotation`) n'intervient pas : Vanilla ne l'inclut pas dans le
/// calcul d'uvlock.
pub fn uv_lock_uv(
    uv: [f32; 4],
    uv_rotation_quarters: u8,
    face_dir: u8,
    rot_x: f32,
    rot_y: f32,
) -> ([f32; 4], u8) {
    use cgmath::{Deg, Matrix3, Matrix4, SquareMatrix, Vector3, Vector4};

    // `BlockModelRotation` : rotation pure Ry(-y)·Rx(-x).
    let r = Matrix4::from_angle_y(Deg(-rot_y)) * Matrix4::from_angle_x(Deg(-rot_x));
    let mut r_inv = r;
    r_inv.transpose_self(); // rotation pure → inverse = transposée

    // `Direction.rotate(matrix, face)` : direction monde de la face.
    let world_dir = crate::world::mesher::models::rotate_face_dir(face_dir, rot_x, rot_y);

    let center = Matrix4::from_translation(Vector3::new(0.5, 0.5, 0.5));
    let uncenter = Matrix4::from_translation(Vector3::new(-0.5, -0.5, -0.5));
    // `blockCenterToCorner(G2L · R⁻¹ · L2G)`.
    let m = center
        * uv_local_to_global(face_dir)
        * r_inv
        * uv_local_to_global(world_dir)
        * uncenter;

    // `getReverseIndex(0)` / `(2)` ramènent toujours aux coins (uv[0],uv[1])
    // et (uv[2],uv[3]) du rectangle d'origine (cf. BlockFaceUV).
    let (u0, v0) = (uv[0], uv[1]);
    let (u1, v1) = (uv[2], uv[3]);
    let p0 = m * Vector4::new(u0 / 16.0, v0 / 16.0, 0.0, 1.0);
    let p1 = m * Vector4::new(u1 / 16.0, v1 / 16.0, 0.0, 1.0);
    let (t0u, t0v) = (p0.x * 16.0, p0.y * 16.0);
    let (t1u, t1v) = (p1.x * 16.0, p1.y * 16.0);

    let same_sign = |a: f32, b: f32| a.signum() == b.signum();
    let (u_min, u_max) = if same_sign(u1 - u0, t1u - t0u) {
        (t0u, t1u)
    } else {
        (t1u, t0u)
    };
    let (v_min, v_max) = if same_sign(v1 - v0, t1v - t0v) {
        (t0v, t1v)
    } else {
        (t1v, t0v)
    };

    // Nouvelle rotation UV : `matrix3f · (cos(r), sin(r), 0)`.
    let m3 = Matrix3::from_cols(m.x.truncate(), m.y.truncate(), m.z.truncate());
    let rad = (uv_rotation_quarters as f32 * 90.0).to_radians();
    let dir = m3 * Vector3::new(rad.cos(), rad.sin(), 0.0);
    let deg = dir.y.atan2(dir.x).to_degrees();
    let quarters = ((-(deg / 90.0).round() as i32).rem_euclid(4)) as u8;

    ([u_min, v_min, u_max, v_max], quarters)
}

#[cfg(test)]
mod uvlock_tests {
    use super::*;

    #[test]
    fn uvlock_sans_rotation_est_identite() {
        let uv = [2.0, 3.0, 14.0, 11.0];
        let (locked, rotation) = uv_lock_uv(uv, 0, 0, 0.0, 0.0);
        for (a, b) in locked.iter().zip(uv.iter()) {
            assert!((a - b).abs() < 1e-4, "{locked:?} vs {uv:?}");
        }
        assert_eq!(rotation, 0);
    }

    #[test]
    fn uvlock_north_y90_est_identite() {
        // North (local -Z) tournée de 90° devient East : les repères UV
        // globaux de North et East se compensent, `recomputeUVs` est identité.
        let uv = [2.0, 3.0, 14.0, 11.0];
        let (locked, rotation) = uv_lock_uv(uv, 0, 0, 0.0, 90.0);
        for (a, b) in locked.iter().zip(uv.iter()) {
            assert!((a - b).abs() < 1e-4, "{locked:?} vs {uv:?}");
        }
        assert_eq!(rotation, 0);
    }

    #[test]
    fn uvlock_face_superieure_y90_reste_dans_le_rectangle() {
        let (locked, rotation) = uv_lock_uv([0.0, 0.0, 16.0, 16.0], 0, 5, 0.0, 90.0);
        assert!((0.0..=16.0).contains(&locked[0]) && (0.0..=16.0).contains(&locked[1]));
        assert!((0.0..=16.0).contains(&locked[2]) && (0.0..=16.0).contains(&locked[3]));
        assert!(locked[2] > locked[0] && locked[3] > locked[1]);
        assert!(rotation <= 3);
        // Un carré plein reste un carré plein (rotation dans le plan).
        let area = (locked[2] - locked[0]) * (locked[3] - locked[1]);
        assert!((area - 256.0).abs() < 1e-3, "aire {area}");
    }

    #[test]
    fn offset_plantes_hash_vanilla() {
        // `Mth.getSeed(0, 0, 0)` = 0 → décalage X/Z = (-0.25, -0.25) (n=0),
        // Y XZ = 0 ; bornes et déterminisme.
        let a = plant_offset("poppy", 0, 0);
        let b = plant_offset("poppy", 0, 0);
        assert_eq!(a, b);
        assert!(a[1] == 0.0);
        assert!((-0.25..=0.25).contains(&a[0]) && (-0.25..=0.25).contains(&a[2]));
        // XYZ : Y dans [-0.2, 0].
        let g = plant_offset("grass", 12, -7);
        assert!((-0.2..=0.0).contains(&g[1]), "{g:?}");
        // Bloc sans offset : zéro exact.
        assert_eq!(plant_offset("stone", 3, 4), [0.0; 3]);
    }

    #[test]
    fn offset_type_table_vanilla() {
        assert_eq!(offset_type("grass"), OffsetType::Xyz);
        assert_eq!(offset_type("fern"), OffsetType::Xyz);
        assert_eq!(offset_type("small_dripleaf"), OffsetType::Xyz);
        assert_eq!(offset_type("poppy"), OffsetType::Xz);
        assert_eq!(offset_type("bamboo"), OffsetType::Xz);
        assert_eq!(offset_type("oak_stairs"), OffsetType::None);
    }

    /// La table dense `bloc -> infos d'offset` donne exactement le même résultat
    /// que le calcul par nom pour tous les blocs du registre (plusieurs coords).
    #[test]
    fn offset_dense_egale_le_par_nom() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let count = crate::minecraft_data::block_count();
        assert!(count > 0);
        let coords = [(0, 0), (12, -7), (-31, 44), (1000, -999)];
        for id in 0..count {
            let name = crate::minecraft_data::block_name(id as u16);
            for &(x, z) in &coords {
                assert_eq!(
                    plant_offset_for_id(id as u16, x, z),
                    plant_offset(name, x, z),
                    "bloc {name} ({id}) en ({x}, {z})"
                );
            }
        }
    }
}
