// world/mesher/models.rs - Meshing des blocs non-cubiques à partir des modèles JSON
//
// Deux apports par rapport au modèle « un bloc = un modèle » :
//   1. **sélection de variante par état** (`blockstates/<bloc>.json`) : la clé
//      de variante (`facing=east,half=bottom,shape=straight`) est comparée aux
//      propriétés de l'état (`state_properties`) ; repli sur le modèle par
//      défaut du bloc si aucune clé ne matche (ou `multipart`) ;
//   2. **rotation de blockstate** (`x`/`y` en degrés, convention Java
//      `Ry(-y)·Rx(-x)` autour du centre [8,8,8] en unités modèle), appliquée
//      après la rotation d'élément du modèle — comme Vanilla.
//
// Le greedy meshing des blocs **pleins** profite aussi de la sélection : les
// directions de faces du modèle tourné sont remappées dans le repère monde
// (`state_face_uv`, cache dense `état → 6 faces`), ce qui oriente les bûches
// `axis=x/z` sans sortir du greedy. Les offsets de plantes (`plant_offset`)
// passent par une table dense `bloc → infos`. `uvlock` est ignoré (les UV
// d'atlas sont des rectangles par face ; la géométrie reste exacte) —
// limitation documentée.
use super::atlas::texture_uv;
use super::biome_color::ChunkBiomeTints;
use super::greedy::{GreedyMesher, GreedyVertex, MeshCtx};
use crate::render::atlas_dynamic::UvRect;
use crate::world::block::{block_of_state, state_properties};
use crate::world::block_model::{self, ResolvedModel};
use crate::world::chunk::{is_cutout, Face, CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::atlas::texture_atlas_ready;
use crate::world::world::ChunkHasher;

/// Cache des variantes par `(bloc, état)` à hachage rapide (`ChunkHasher`).
type VariantMap<V> = HashMap<(u16, u16), V, BuildHasherDefault<ChunkHasher>>;
/// Cache des modèles résolus par nom à hachage rapide (`ChunkHasher`).
type ModelMap<V> = HashMap<String, V, BuildHasherDefault<ChunkHasher>>;
use serde::Deserialize;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

impl GreedyMesher {
    /// Émet la géométrie d'un bloc non-cubique à partir de son modèle JSON
    /// résolu, en sélectionnant la variante (ou les **parties** multipart) de
    /// son **état**, rotations comprises. La teinte vient de la colonne
    /// (`ChunkBiomeTints`) pour les blocs teintés Vanilla (herbe haute,
    /// fougères, lianes…), sinon du registre.
    pub(super) fn emit_model_block(
        ctx: &MeshCtx,
        x: usize,
        y: usize,
        z: usize,
        state: u16,
        tints: &ChunkBiomeTints,
        vertices: &mut Vec<GreedyVertex>,
        indices: &mut Vec<u32>,
    ) {
        // Barrières/murets/vitres : l'état virtuel connecté (propriétés
        // `north`/`east`/`south`/`west`/`up` lues dans le voisinage) choisit
        // les parties multipart, comme `updateShape` côté serveur.
        let state = virtual_state(ctx, x, y, z, state);
        let id = block_of_state(state);
        let entries = variant_entries(id, state);
        if entries.is_empty() {
            // Pas de variante (blockstate absent) : repli sur le modèle de
            // **code** par état (coffre, lit, shulker… — blocs rendus par
            // entité en Vanilla), puis sur le modèle par défaut du bloc, sans
            // rotation.
            let name = crate::minecraft_data::block_name(id);
            let props = state_properties(state);
            if block_model::uses_block_entity_renderer(name) {
                // Bloc rendu par sa block entity : aucune géométrie statique.
                return;
            }
            if let Some(m) = block_model::code_model(name, props) {
                let m = Arc::new(m);
                Self::emit_model_part(ctx, x, y, z, id, &m, 0.0, 0.0, false, tints, vertices, indices);
            } else if let Some(m) = block_model::block_model(id) {
                Self::emit_model_part(ctx, x, y, z, id, m, 0.0, 0.0, false, tints, vertices, indices);
            }
            return;
        }
        for entry in entries.iter() {
            Self::emit_model_part(
                ctx,
                x,
                y,
                z,
                id,
                &entry.model,
                entry.rot_x,
                entry.rot_y,
                entry.uvlock,
                tints,
                vertices,
                indices,
            );
        }
    }

    /// Émet une **partie** de modèle (une variante, ou une entrée multipart) :
    /// toutes ses boîtes/faces, tournées par la rotation de blockstate de la
    /// partie. L'AO dépend du **bloc**.
    fn emit_model_part(
        ctx: &MeshCtx,
        x: usize,
        y: usize,
        z: usize,
        id: u16,
        model: &ResolvedModel,
        rot_x: f32,
        rot_y: f32,
        uvlock: bool,
        tints: &ChunkBiomeTints,
        vertices: &mut Vec<GreedyVertex>,
        indices: &mut Vec<u32>,
    ) {
        let base_x = (ctx.chunk.chunk_x * CHUNK_SIZE_X as i32 + x as i32) as f32;
        let base_y = y as f32;
        let base_z = (ctx.chunk.chunk_z * CHUNK_SIZE_Z as i32 + z as i32) as f32;
        let cutout = is_cutout(id);
        // Décalage déterministe Vanilla des plantes (`OffsetType` XZ/XYZ) :
        // hash `Mth.getSeed(x, 0, z)`, identique pour toutes les faces et
        // boîtes du modèle (calculé une fois par bloc, pas par face).
        let plant_offset = block_model::plant_offset_for_id(
            id,
            base_x.floor() as i32,
            base_z.floor() as i32,
        );
        let has_plant_offset = plant_offset != [0.0; 3];

        for b in &model.boxes {
            for face in &b.faces {
                let dir = face_dir_from_index(face.dir);

                // Direction **monde** de la face après rotation de blockstate :
                // sert à l'AO (voisins monde) et au face-shading du shader.
                let world_dir_idx = if rot_x != 0.0 || rot_y != 0.0 {
                    rotate_face_dir(face.dir, rot_x, rot_y)
                } else {
                    face.dir
                };
                let world_dir = face_dir_from_index(world_dir_idx);

                // 4 coins de la face dans l'espace modèle (0..16)
                let mut corners = box_face_corners(b.from, b.to, dir);

                // Rotation d'élément du modèle (« croix » en X, etc.).
                if let Some(rot) = &b.rotation {
                    for c in corners.iter_mut() {
                        *c = apply_rotation(*c, rot);
                    }
                }

                // Rotation de blockstate (variante/partie), après la rotation d'élément.
                if rot_x != 0.0 || rot_y != 0.0 {
                    for c in corners.iter_mut() {
                        *c = rotate_blockstate(*c, rot_x, rot_y);
                    }
                }

                // Convertir en coordonnées monde (1 bloc = 16 unités modèle)
                let mut world: [[f32; 3]; 4] = corners.map(|c| {
                    [
                        base_x + c[0] / 16.0,
                        base_y + c[1] / 16.0,
                        base_z + c[2] / 16.0,
                    ]
                });

                if has_plant_offset {
                    for c in world.iter_mut() {
                        c[0] += plant_offset[0];
                        c[1] += plant_offset[1];
                        c[2] += plant_offset[2];
                    }
                }

                let uvs = face
                    .cached_uv
                    .get()
                    .copied()
                    .or_else(|| {
                        let uv = texture_uv(&face.texture)?;
                        let _ = face.cached_uv.set(uv);
                        Some(uv)
                    })
                    .unwrap_or_else(|| UvRect::new(0, 0, 16, 16, 4096, 4096));
                let min = [uvs.u_min, uvs.v_min];
                let max = [uvs.u_max, uvs.v_max];

                // `uvlock` : Vanilla `FaceBakery.recomputeUVs` contre-tourne le
                // rectangle UV et recalcule la rotation de la face.
                let (face_uv, face_rotation) = if uvlock && (rot_x != 0.0 || rot_y != 0.0) {
                    block_model::uv_lock_uv(
                        face.uv,
                        face.rotation,
                        face.dir,
                        rot_x,
                        rot_y,
                    )
                } else {
                    (face.uv, face.rotation)
                };
                let (u1, v1, u2, v2) = (face_uv[0], face_uv[1], face_uv[2], face_uv[3]);
                let base_uv = [
                    [u1 / 16.0, v2 / 16.0], // v0 bas-gauche
                    [u2 / 16.0, v2 / 16.0], // v1 bas-droit
                    [u2 / 16.0, v1 / 16.0], // v2 haut-droit
                    [u1 / 16.0, v1 / 16.0], // v3 haut-gauche
                ];
                // `BlockFaceUV.getShiftedIndex(i) = (i + rotation/90) % 4` : la
                // rotation UV décale l'assignation des 4 coins (0/90/180/270).
                let r = (face_rotation & 3) as usize;
                let corner_uv = [
                    base_uv[r % 4],
                    base_uv[(1 + r) % 4],
                    base_uv[(2 + r) % 4],
                    base_uv[(3 + r) % 4],
                ];

                // AO : échantillonnée autour de la face **monde** ; l'ordre des
                // coins reste celui du modèle (approximation documentée pour les
                // modèles tournés).
                let ao = if cutout {
                    1.0
                } else {
                    face_ao_at(ctx, x, y, z, world_dir)
                };

                // Lumière par coin (smooth lighting), autour de la face monde :
                // sans cela les modèles (escaliers, dalles, clôtures…) étaient
                // éclairés en plein ciel fixe (`FULL_SKY`) et ignoraient les
                // torches. Vanilla `ModelBlockRenderer` échantillonne de même.
                let light = if cutout {
                    let (nx, ny, nz) = world_dir.normal();
                    let l = ctx.light_color(
                        x as i32 + nx,
                        y as i32 + ny,
                        z as i32 + nz,
                    );
                    [l; 4]
                } else {
                    super::greedy::GreedyMesher::face_light(ctx, x, y, z, world_dir)
                };

                // Teinte biome de la colonne (herbe haute, fougères, lianes…),
                // sinon teinte du registre.
                let tint = tints.face_tint(id, x, z, world_dir).unwrap_or_else(|| {
                    crate::registry::tint(id, super::biome_color::registry_tint_index(world_dir))
                });

                // Face avant
                let base = vertices.len() as u32;
                for i in 0..4usize {
                    let mut v = GreedyVertex::new_packed_light_at(
                        ctx.origin,
                        world[i],
                        corner_uv[i],
                        min,
                        max,
                        tint,
                        ao,
                        light[i],
                        id,
                        world_dir_idx,
                        [1, 1],
                    );
                    // `elements[].shade == false` : pas d'ombrage directionnel.
                    v.set_no_shade(!b.shade);
                    vertices.push(v);
                }
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);

                // Pas de face arrière ajoutée ici : les modèles Vanilla des
                // plantes (`cross`, `tinted_cross`, `template_seagrass`,
                // `lily_pad`…) déclarent déjà leurs deux faces opposées
                // (`north`/`south`, `east`/`west`, `up`/`down`) et la couche
                // `cutout` est rendue avec backface culling comme Java
                // (`RenderType.cutout` : cull par défaut). Rajouter une face
                // arrière créait deux quads coplanaires par plan (z-fighting
                // et textures superposées/miroir sur toutes les herbes).
            }
        }
    }
}

/// État **virtuel connecté** d'un bloc au point de maillage : barrières,
/// murets et vitres/barreaux lisent leurs 4 voisins (et le bloc au-dessus pour
/// les murets) et reçoivent les propriétés de connexion Vanilla (`updateShape`)
/// via `block_model::connected_state`. Les autres blocs sont renvoyés
/// inchangés.
///
/// Les voisins hors du chunk maillé sont lus via le snapshot **par état** de
/// `NeighborBorders` (`MeshCtx::state`) : la variante exacte d'une barrière ou
/// d'un mur de bordure est connue. Repli documenté : une diagonale de coin
/// (pas de snapshot diagonal) retombe sur l'état par défaut du bloc.
fn virtual_state(ctx: &MeshCtx, x: usize, y: usize, z: usize, state: u16) -> u16 {
    if block_model::state_connect_family(state).is_none() {
        return state;
    }
    block_model::connected_state(state, |dx, dy, dz| {
        ctx.state(x as i32 + dx, y as i32 + dy, z as i32 + dz)
    })
}

// ─────────────────── Sélection de variante par état ──────────────────────────

#[derive(Deserialize, Default)]
struct RawBlockstate {
    variants: Option<HashMap<String, VariantValue>>,
    multipart: Option<Vec<RawMultiPart>>,
}

/// Entrée `multipart` (clôtures, murets, vitres, barrières) : `apply` (un ou
/// plusieurs modèles) sous la condition `when` optionnelle.
#[derive(Deserialize)]
struct RawMultiPart {
    apply: VariantValue,
    #[serde(default)]
    when: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum VariantValue {
    One(RawVariant),
    Many(Vec<RawVariant>),
}

impl VariantValue {
    /// Tous les modèles d'un `apply` (un seul en général).
    fn raw_variants(&self) -> &[RawVariant] {
        match self {
            VariantValue::One(v) => std::slice::from_ref(v),
            VariantValue::Many(list) => list,
        }
    }
}

#[derive(Deserialize, Default)]
struct RawVariant {
    model: String,
    /// Rotation du modèle autour de X (degrés, convention Java).
    #[serde(default)]
    x: f32,
    /// Rotation du modèle autour de Y (degrés, convention Java).
    #[serde(default)]
    y: f32,
    /// `uvlock` : contre-rotation des UV (`FaceBakery.recomputeUVs`).
    #[serde(default)]
    uvlock: bool,
}

/// Variante résolue d'un état : modèle + rotation + texture de chaque
/// direction **monde** après rotation.
struct VariantEntry {
    model: Arc<ResolvedModel>,
    rot_x: f32,
    rot_y: f32,
    /// `uvlock` de la variante (contre-rotation des UV).
    uvlock: bool,
    /// Indexé par direction de face (`Face` : North=0 … Up=5).
    face_textures: [Option<String>; 6],
}

/// Variante publique d'un état (modèle partagé + rotation Java en degrés).
pub struct StateVariant {
    pub model: Arc<ResolvedModel>,
    pub rot_x: f32,
    pub rot_y: f32,
    pub uvlock: bool,
}

static VARIANTS: OnceLock<Mutex<VariantMap<Arc<Vec<Arc<VariantEntry>>>>>> =
    OnceLock::new();
static MODELS: OnceLock<Mutex<ModelMap<Option<Arc<ResolvedModel>>>>> = OnceLock::new();
/// Cache dense `bloc -> variantes tournées ?` : `0` = inconnu, `1` = non,
/// `2` = oui. Évite le verrou `Mutex<HashMap>` par quad à état non par défaut.
static ROTATED_BLOCKS: OnceLock<Vec<std::sync::atomic::AtomicU8>> = OnceLock::new();

fn blockstates_path(name: &str) -> PathBuf {
    Path::new("./assets/minecraft/blockstates").join(format!("{}.json", name))
}

/// Lit le blockstate d'un bloc (`None` si fichier absent ou illisible).
fn read_blockstate(name: &str) -> Option<RawBlockstate> {
    let data = std::fs::read_to_string(blockstates_path(name)).ok()?;
    serde_json::from_str::<RawBlockstate>(&data).ok()
}

/// Modèle résolu d'un nom (`block/oak_stairs`), mémoïsé.
fn load_model_cached(name: &str) -> Option<Arc<ResolvedModel>> {
    let cache = MODELS.get_or_init(|| Mutex::new(ModelMap::default()));
    if let Ok(map) = cache.lock() {
        if let Some(entry) = map.get(name) {
            return entry.clone();
        }
    }
    let loaded = block_model::load_block_model(name).map(Arc::new);
    if let Ok(mut map) = cache.lock() {
        map.insert(name.to_string(), loaded.clone());
    }
    loaded
}

/// Score d'une clé de variante (`"facing=east,half=bottom"`) contre les
/// propriétés d'un état : `Some(nb de paires)` si **toutes** matchent, `None`
/// sinon. La clé vide (`""`, variante par défaut) matche tout avec un score 0.
fn variant_key_score(key: &str, props: &[(String, String)]) -> Option<usize> {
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

/// Vrai si une condition `when` de `multipart` est satisfaite par les
/// propriétés d'un état (Vanilla `MultiPartBlockStateModel`).
///
/// Formes gérées :
/// - chaîne `"north=true"` : ET sur les paires séparées par `,`, OU sur les
///   valeurs séparées par `|` (`"facing=north|south"`) ;
/// - objet : clés `AND`/`OR` (sous-conditions, chaînes ou objets imbriqués) et
///   **noms de propriétés** (`{"up": "true"}`, `{"north": ["low", "tall"]}`).
fn when_matches(when: &serde_json::Value, props: &[(String, String)]) -> bool {
    use serde_json::Value;
    match when {
        Value::Null => true,
        Value::String(s) => condition_matches(s, props),
        // Tableau nu = ET implicite (robustesse).
        Value::Array(list) => list.iter().all(|v| when_matches(v, props)),
        Value::Object(map) => map.iter().all(|(key, value)| {
            let sub = sub_conditions(value);
            match key.as_str() {
                "AND" => sub.iter().all(|v| when_matches(v, props)),
                "OR" => sub.iter().any(|v| when_matches(v, props)),
                // Condition sur une propriété : `key=valeur` (OU sur `|`).
                prop => property_values(value)
                    .iter()
                    .any(|v| props.iter().any(|(pn, pv)| pn == prop && pv == v)),
            }
        }),
        _ => false,
    }
}

/// Sous-conditions d'une clé `AND`/`OR` (valeur unique ou tableau).
fn sub_conditions(value: &serde_json::Value) -> Vec<&serde_json::Value> {
    match value {
        serde_json::Value::Array(list) => list.iter().collect(),
        other => vec![other],
    }
}

/// Valeurs candidates d'une condition d'objet : `"true"`, `"north|south"` ou
/// un tableau de telles chaînes.
fn property_values(value: &serde_json::Value) -> Vec<&str> {
    sub_conditions(value)
        .into_iter()
        .filter_map(|v| v.as_str())
        .flat_map(|s| s.split('|'))
        .collect()
}

/// Condition unique `"propriété=valeur"` (ET sur `,`, OU sur `|` dans la valeur).
fn condition_matches(cond: &str, props: &[(String, String)]) -> bool {
    if cond.trim().is_empty() {
        return true;
    }
    cond.split(',').all(|pair| {
        let Some((k, v)) = pair.trim().split_once('=') else {
            return false;
        };
        props
            .iter()
            .any(|(pn, pv)| pn == k && v.split('|').any(|alt| alt == pv))
    })
}

/// Construit la variante d'un état depuis `variants` : meilleure clé (le plus de
/// propriétés satisfaites, tie-break lexicographique pour être déterministe).
///
/// Le modèle JSON peut être **vide** : c'est le cas des blocs rendus par un
/// `BlockEntityRenderer` Vanilla (assets avec seulement une texture
/// `particle`, modèle `builtin/entity`). Leur géométrie vient exclusivement de
/// la passe block entity (`render/block_entity.rs`) : on ne produit donc
/// aucune variante statique (`None`), pour éviter le double rendu. Les deux
/// exceptions à base statique (lit, pot décoré) gardent le repli
/// `block_model::code_model`.
fn build_variant_entry(
    raw: &RawVariant,
    block_name: &str,
    props: &[(String, String)],
) -> Option<Arc<VariantEntry>> {
    let model = match load_model_cached(&raw.model) {
        Some(m) if !m.boxes.is_empty() => m,
        _ => {
            if block_model::uses_block_entity_renderer(block_name) {
                return None;
            }
            Arc::new(block_model::code_model(block_name, props)?)
        }
    };
    let face_textures = rotated_face_textures(&model, raw.x, raw.y);
    Some(Arc::new(VariantEntry {
        model,
        rot_x: raw.x,
        rot_y: raw.y,
        uvlock: raw.uvlock,
        face_textures,
    }))
}

/// Construit les **parties** d'un état :
/// - blockstate à `variants` : une seule partie (meilleure clé) ;
/// - blockstate à `multipart` : **toutes** les parties dont la condition `when`
///   est satisfaite par l'état (post de clôture, côtés connectés, vitre…).
fn build_variants(block_id: u16, state: u16) -> Vec<Arc<VariantEntry>> {
    let name = crate::minecraft_data::block_name(block_id);
    if name.is_empty() {
        return Vec::new();
    }
    let Some(bs) = read_blockstate(name) else {
        return Vec::new();
    };
    let props: Vec<(String, String)> = state_properties(state).to_vec();
    let mut out: Vec<Arc<VariantEntry>> = Vec::new();

    if let Some(variants) = bs.variants.as_ref().filter(|v| !v.is_empty()) {
        let mut best: Option<(usize, &String, &RawVariant)> = None;
        for (key, value) in variants {
            let Some(score) = variant_key_score(key, &props) else {
                continue;
            };
            let Some(raw) = value.raw_variants().first() else {
                continue;
            };
            if best.map_or(true, |(s, k, _)| score > s || (score == s && key < k)) {
                best = Some((score, key, raw));
            }
        }
        if let Some((_, _, raw)) = best {
            if let Some(entry) = build_variant_entry(raw, name, &props) {
                out.push(entry);
            }
        }
        return out;
    }

    if let Some(parts) = bs.multipart.as_ref() {
        for part in parts {
            if let Some(when) = &part.when {
                if !when_matches(when, &props) {
                    continue;
                }
            }
            for raw in part.apply.raw_variants() {
                if let Some(entry) = build_variant_entry(raw, name, &props) {
                    out.push(entry);
                }
            }
        }
    }
    out
}

/// Parties mémoïsées d'un état (liste vide mémoïsée aussi : pas de relecture
/// disque ; sans registre d'états, rien n'est mémoïsé pour laisser l'appelant
/// retomber sur le modèle par défaut du bloc).
fn variant_entries(block_id: u16, state: u16) -> Arc<Vec<Arc<VariantEntry>>> {
    if !crate::world::block::is_installed() {
        return Arc::new(Vec::new());
    }
    // Le mesher émet les quads d'une même face par blocs/états consécutifs :
    // un cache thread-local du dernier état évite les hachages pour les quatre
    // sommets et les quads voisins. Au-delà du dernier état, un cache
    // thread-local multi-entrées par worker (`AsyncMesher`) sert les sections
    // riches en blocs non cubiques (végétation, clôtures, escaliers alternés)
    // sans verrouiller ni cloner la table globale à chaque appel.
    thread_local! {
        static LAST_VARIANT: std::cell::RefCell<
            Option<((u16, u16), Arc<Vec<Arc<VariantEntry>>>)>,
        > = const { std::cell::RefCell::new(None) };
        static THREAD_VARIANTS: std::cell::RefCell<
            VariantMap<Arc<Vec<Arc<VariantEntry>>>>,
        > = std::cell::RefCell::new(VariantMap::default());
    }
    if let Some(entries) = LAST_VARIANT.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|((b, s), _)| *b == block_id && *s == state)
            .map(|(_, entries)| entries.clone())
    }) {
        return entries;
    }
    let key = (block_id, state);
    if let Some(entry) = THREAD_VARIANTS.with(|cell| cell.borrow().get(&key).cloned()) {
        LAST_VARIANT.with(|cell| cell.borrow_mut().replace((key, entry.clone())));
        return entry;
    }
    let cache = VARIANTS.get_or_init(|| Mutex::new(VariantMap::default()));
    if let Ok(map) = cache.lock() {
        if let Some(entry) = map.get(&key) {
            let entry = entry.clone();
            drop(map);
            THREAD_VARIANTS.with(|cell| {
                let mut local = cell.borrow_mut();
                if local.len() >= 8192 {
                    local.clear();
                }
                local.insert(key, entry.clone());
            });
            LAST_VARIANT.with(|cell| cell.borrow_mut().replace((key, entry.clone())));
            return entry;
        }
    }
    let built = Arc::new(build_variants(block_id, state));
    if let Ok(mut map) = cache.lock() {
        map.insert(key, built.clone());
    }
    THREAD_VARIANTS.with(|cell| {
        let mut local = cell.borrow_mut();
        if local.len() >= 8192 {
            local.clear();
        }
        local.insert(key, built.clone());
    });
    LAST_VARIANT.with(|cell| cell.borrow_mut().replace((key, built.clone())));
    built
}

/// Variante de blockstate d'un état : modèle + rotation (degrés Java).
///
/// Pour un bloc **multipart**, c'est la **première partie** satisfaite qui est
/// renvoyée (représentative : post de clôture, post de vitre…). Le maillage, lui,
/// émet **toutes** les parties (`emit_model_block`) ; `None` = blockstate absent
/// → repli sur le modèle par défaut du bloc (`block_model::block_model`).
pub fn state_variant(block_id: u16, state: u16) -> Option<StateVariant> {
    let entries = variant_entries(block_id, state);
    let e = entries.first()?;
    Some(StateVariant {
        model: e.model.clone(),
        rot_x: e.rot_x,
        rot_y: e.rot_y,
        uvlock: e.uvlock,
    })
}

/// Vrai si le blockstate du bloc contient au moins une variante **tournée**
/// (`x`/`y` non nuls) : seuls ces blocs ont besoin du remappage par état dans
/// le greedy meshing (bûches `axis`, fourneaux `facing`…).
pub fn block_has_rotated_variants(block_id: u16) -> bool {
    use std::sync::atomic::Ordering;
    let count = crate::minecraft_data::block_count();
    let dense = if count == 0 {
        None
    } else {
        Some(ROTATED_BLOCKS.get_or_init(|| {
            (0..count)
                .map(|_| std::sync::atomic::AtomicU8::new(0))
                .collect()
        }))
    };
    if let Some(slot) = dense.and_then(|table| table.get(block_id as usize)) {
        match slot.load(Ordering::Relaxed) {
            1 => return false,
            2 => return true,
            _ => {}
        }
    }
    let rotated = |v: &RawVariant| v.x % 360.0 != 0.0 || v.y % 360.0 != 0.0;
    let has = read_blockstate(crate::minecraft_data::block_name(block_id))
        .map(|bs| {
            let in_variants = bs
                .variants
                .as_ref()
                .map(|vars| {
                    vars.values()
                        .any(|value| value.raw_variants().iter().any(rotated))
                })
                .unwrap_or(false);
            let in_multipart = bs
                .multipart
                .as_ref()
                .map(|parts| {
                    parts
                        .iter()
                        .any(|p| p.apply.raw_variants().iter().any(rotated))
                })
                .unwrap_or(false);
            in_variants || in_multipart
        })
        .unwrap_or(false);
    if let Some(slot) = dense.and_then(|table| table.get(block_id as usize)) {
        slot.store(if has { 2 } else { 1 }, Ordering::Relaxed);
    }
    has
}

/// UV d'atlas de la face **monde** `face` d'un état dont la variante est
/// tournée : les directions de faces du modèle sont tournées dans le repère
/// monde (bûche `axis=x` → texture de bout sur est/ouest).
///
/// `None` si l'état n'a pas de variante tournée (l'appelant garde alors
/// `block_atlas_uv(block_id, …)`) ou si la texture n'est pas dans l'atlas.
pub fn state_face_uv(state: u16, face: Face) -> Option<UvRect> {
    let block = block_of_state(state);
    if !block_has_rotated_variants(block) {
        return None;
    }
    // Cache dense `état → 6 faces` : le greedy appelait `state_face_uv` par
    // quad (bûches, fourneaux, escaliers…) et refaisait à chaque fois le cache
    // `variant_entries` (RefCell + clone d'`Arc`) puis le hachage de chaîne
    // `texture_uv`. Seuls les résultats `Some` (atlas installé) sont mémorisés.
    let count = crate::world::block::state_count();
    if count > 0 && texture_atlas_ready() {
        let table = STATE_FACE_UV.get_or_init(|| {
            (0..count)
                .map(|_| std::array::from_fn(|_| OnceLock::new()))
                .collect()
        });
        if let Some(slot) = table
            .get(state as usize)
            .and_then(|faces| faces.get(face as usize))
        {
            if let Some(cached) = slot.get() {
                return *cached;
            }
            let uv = compute_state_face_uv(state, face, block)?;
            let _ = slot.set(Some(uv));
            return Some(uv);
        }
    }
    compute_state_face_uv(state, face, block)
}

/// Table dense `état → [OnceLock<Option<UvRect>>; 6]` du cache de
/// [`state_face_uv`].
static STATE_FACE_UV: OnceLock<Vec<[OnceLock<Option<UvRect>>; 6]>> = OnceLock::new();

/// Calcul direct de l'UV de face d'un état à variante tournée.
fn compute_state_face_uv(state: u16, face: Face, block: u16) -> Option<UvRect> {
    let entries = variant_entries(block, state);
    let e = entries.first()?;
    if e.rot_x == 0.0 && e.rot_y == 0.0 {
        return None;
    }
    let name = e.face_textures[face as usize].as_deref()?;
    texture_uv(name)
}

/// Texture de chaque direction monde d'un modèle après rotation de blockstate.
fn rotated_face_textures(model: &ResolvedModel, rot_x: f32, rot_y: f32) -> [Option<String>; 6] {
    let mut out: [Option<String>; 6] = std::array::from_fn(|_| None);
    for b in &model.boxes {
        for f in &b.faces {
            let dir = rotate_face_dir(f.dir, rot_x, rot_y) as usize;
            if out[dir].is_none() {
                out[dir] = Some(f.texture.clone());
            }
        }
    }
    out
}

/// Rotation Java d'un modèle : `Ry(-y) · Rx(-x)` (JOML `rotateYXZ(-y, -x, 0)`),
/// autour du centre [8,8,8] en unités modèle.
fn rotate_blockstate(p: [f32; 3], rot_x: f32, rot_y: f32) -> [f32; 3] {
    let v = rotate_model_vec([p[0] - 8.0, p[1] - 8.0, p[2] - 8.0], rot_x, rot_y);
    [v[0] + 8.0, v[1] + 8.0, v[2] + 8.0]
}

/// Vecteur tourné par la rotation de blockstate (même convention que la géométrie).
fn rotate_model_vec(v: [f32; 3], rot_x: f32, rot_y: f32) -> [f32; 3] {
    let (sx, cx) = (-rot_x.to_radians()).sin_cos();
    let v = [v[0], v[1] * cx - v[2] * sx, v[1] * sx + v[2] * cx];
    let (sy, cy) = (-rot_y.to_radians()).sin_cos();
    [v[0] * cy + v[2] * sy, v[1], -v[0] * sy + v[2] * cy]
}

/// Direction de face (index `Face`) tournée par la rotation de blockstate,
/// ré-arrondie au cardinal le plus proche.
pub(crate) fn rotate_face_dir(dir: u8, rot_x: f32, rot_y: f32) -> u8 {
    if rot_x == 0.0 && rot_y == 0.0 {
        return dir;
    }
    let v = match dir {
        0 => [0.0, 0.0, -1.0], // North
        1 => [0.0, 0.0, 1.0],  // South
        2 => [-1.0, 0.0, 0.0], // West
        3 => [1.0, 0.0, 0.0],  // East
        4 => [0.0, -1.0, 0.0], // Down
        _ => [0.0, 1.0, 0.0],  // Up
    };
    let r = rotate_model_vec(v, rot_x, rot_y);
    let (ax, ay, az) = (r[0].abs(), r[1].abs(), r[2].abs());
    if ax >= ay && ax >= az {
        if r[0] > 0.0 {
            3
        } else {
            2
        }
    } else if ay >= az {
        if r[1] > 0.0 {
            5
        } else {
            4
        }
    } else if r[2] > 0.0 {
        1
    } else {
        0
    }
}

/// AO d'une face d'un bloc (utilise la valeur du premier sommet, suffisant pour ces modèles).
fn face_ao_at(ctx: &MeshCtx, x: usize, y: usize, z: usize, face: Face) -> f32 {
    GreedyMesher::face_ao(ctx, x, y, z, face)[0]
}

/// Indice de direction (0..5) → `Face`.
fn face_dir_from_index(idx: u8) -> Face {
    match idx {
        0 => Face::North,
        1 => Face::South,
        2 => Face::West,
        3 => Face::East,
        4 => Face::Down,
        _ => Face::Up,
    }
}

/// Les 4 coins (CCW) d'une face d'une boîte `from`/`to` (unités modèle 0..16).
fn box_face_corners(from: [f32; 3], to: [f32; 3], face: Face) -> [[f32; 3]; 4] {
    let (fx, fy, fz) = (from[0], from[1], from[2]);
    let (tx, ty, tz) = (to[0], to[1], to[2]);
    match face {
        Face::Up => [[fx, ty, tz], [tx, ty, tz], [tx, ty, fz], [fx, ty, fz]],
        Face::Down => [[fx, fy, fz], [tx, fy, fz], [tx, fy, tz], [fx, fy, tz]],
        Face::North => [[tx, fy, fz], [fx, fy, fz], [fx, ty, fz], [tx, ty, fz]],
        Face::South => [[fx, fy, tz], [tx, fy, tz], [tx, ty, tz], [fx, ty, tz]],
        Face::West => [[fx, fy, fz], [fx, fy, tz], [fx, ty, tz], [fx, ty, fz]],
        Face::East => [[tx, fy, tz], [tx, fy, fz], [tx, ty, fz], [tx, ty, tz]],
    }
}

/// Applique la rotation d'un élément de modèle (`FaceBakery.applyElementRotation`) :
/// rotation directe autour de l'axe, puis `rescale` **le long des axes
/// perpendiculaires à l'axe uniquement** (jamais l'axe de rotation : une croix
/// tournée de 45° autour de Y reste haute de 16/16, elle ne déborde pas en Y).
/// Vanilla n'a que deux facteurs : `1/cos(22.5°)` pour un angle de ±22.5° et
/// `1/cos(45°)` sinon (`RESCALE_22_5`/`RESCALE_45`).
fn apply_rotation(p: [f32; 3], rot: &block_model::ModelRotation) -> [f32; 3] {
    let o = rot.origin;
    let v = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    let a = rot.angle.to_radians();
    let (s, c) = a.sin_cos();
    let r = match rot.axis {
        0 => [v[0], v[1] * c - v[2] * s, v[1] * s + v[2] * c], // X
        2 => [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]], // Z
        _ => [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c], // Y
    };
    let (sx, sy, sz) = if rot.rescale {
        let f = if rot.angle.abs() == 22.5 {
            1.0 / (std::f32::consts::PI / 8.0).cos()
        } else {
            1.0 / (std::f32::consts::PI / 4.0).cos()
        };
        match rot.axis {
            0 => (1.0, f, f),
            2 => (f, f, 1.0),
            _ => (f, 1.0, f),
        }
    } else {
        (1.0, 1.0, 1.0)
    };
    [r[0] * sx + o[0], r[1] * sy + o[1], r[2] * sz + o[2]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::{default_state, property, state_with};
    use crate::world::chunk::{Chunk, BLOCK_OAK_LOG, BLOCK_OAK_STAIRS};

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// Identifiant de bloc par nom (les familles multipart n'ont pas de
    /// constante dédiée).
    fn id(name: &str) -> u16 {
        crate::minecraft_data::id_by_name(name).unwrap_or_else(|| panic!("bloc {name}"))
    }

    /// Positions (en 1/16 de bloc, locales au bloc (8,10,8)) des sommets émis
    /// par le chemin **modèle** pour l'état `state`, dédupliquées et triées.
    ///
    /// Passe directement par `emit_model_block` : le registre de rendu (qui
    /// décide *quel* bloc passe par le chemin modèle) n'est construit qu'au
    /// démarrage du renderer, indisponible en test.
    fn model_positions(state: u16) -> Vec<[i32; 3]> {
        let chunk = Chunk::new(0, 0);
        let nb = crate::world::world::NeighborBorders::default();
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let tints = ChunkBiomeTints::new(&chunk, None);
        GreedyMesher::emit_model_block(&ctx, 8, 10, 8, state, &tints, &mut verts, &mut indices);
        assert!(!verts.is_empty(), "aucune géométrie émise");
        assert_eq!(indices.len() % 6, 0, "deux triangles par quad");
        let mut v: Vec<[i32; 3]> = verts
            .iter()
            .map(|v| {
                [
                    (v.world_position([0.0; 3])[0] * 16.0).round() as i32 - 8 * 16,
                    (v.world_position([0.0; 3])[1] * 16.0).round() as i32 - 10 * 16,
                    (v.world_position([0.0; 3])[2] * 16.0).round() as i32 - 8 * 16,
                ]
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Sommets (1/16 locaux au bloc `(x, y, z)`) du chemin modèle pour l'état
    /// de ce bloc dans un **chunk** donné : le voisinage est lu par
    /// `emit_model_block`, connexions virtuelles des barrières/murets/vitres
    /// comprises.
    fn positions_in(chunk: &Chunk, x: usize, y: usize, z: usize, state: u16) -> Vec<[i32; 3]> {
        let nb = crate::world::world::NeighborBorders::default();
        let ctx = MeshCtx {
            chunk,
            nb: &nb,
            origin: [
                chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
                0.0,
                chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
            ],
        };
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let tints = ChunkBiomeTints::new(chunk, None);
        GreedyMesher::emit_model_block(&ctx, x, y, z, state, &tints, &mut verts, &mut indices);
        assert!(!verts.is_empty(), "aucune géométrie émise");
        assert_eq!(indices.len() % 6, 0, "deux triangles par quad");
        let mut v: Vec<[i32; 3]> = verts
            .iter()
            .map(|v| {
                [
                    (v.world_position([0.0; 3])[0] * 16.0).round() as i32 - x as i32 * 16,
                    (v.world_position([0.0; 3])[1] * 16.0).round() as i32 - y as i32 * 16,
                    (v.world_position([0.0; 3])[2] * 16.0).round() as i32 - z as i32 * 16,
                ]
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// État virtuel connecté d'un bloc `(x, y, z)` d'un chunk (barrières,
    /// murets, vitres) — le même que celui utilisé par `emit_model_block`.
    fn virtual_of(chunk: &Chunk, x: usize, y: usize, z: usize, state: u16) -> u16 {
        let nb = crate::world::world::NeighborBorders::default();
        let ctx = MeshCtx {
            chunk,
            nb: &nb,
            origin: [
                chunk.chunk_x as f32 * CHUNK_SIZE_X as f32,
                0.0,
                chunk.chunk_z as f32 * CHUNK_SIZE_Z as f32,
            ],
        };
        virtual_state(&ctx, x, y, z, state)
    }

    /// Directions de faces après rotation de blockstate (convention Java
    /// `Ry(-y)·Rx(-x)`) : bout de bûche `axis=x` → est/ouest, `axis=z` →
    /// nord/sud, marche d'escalier `facing=south` → +Z.
    #[test]
    fn directions_de_faces_tournees() {
        // Bûche axis=x (x=90, y=90) : le bout (face Up du modèle) part à l'est.
        assert_eq!(rotate_face_dir(5, 90.0, 90.0), Face::East as u8);
        assert_eq!(rotate_face_dir(4, 90.0, 90.0), Face::West as u8);
        // Bûche axis=z (x=90) : bout → nord/sud.
        assert_eq!(rotate_face_dir(5, 90.0, 0.0), Face::North as u8);
        assert_eq!(rotate_face_dir(4, 90.0, 0.0), Face::South as u8);
        // Escalier facing=south (y=90) : marche +X → +Z.
        assert_eq!(rotate_face_dir(3, 0.0, 90.0), Face::South as u8);
        // Sans rotation : identité.
        assert_eq!(rotate_face_dir(5, 0.0, 0.0), Face::Up as u8);
    }

    /// Sélection de variante : la bûche `axis=y/x/z` choisit le bon modèle et la
    /// bonne rotation (axis=y : aucun ; axis=x : x=90,y=90 ; axis=z : x=90).
    #[test]
    fn variante_buche_par_axe() {
        data();
        let y = default_state(BLOCK_OAK_LOG);
        let x = state_with(BLOCK_OAK_LOG, &[("axis", "x")]).unwrap();
        let z = state_with(BLOCK_OAK_LOG, &[("axis", "z")]).unwrap();

        let vy = state_variant(BLOCK_OAK_LOG, y).expect("variante axis=y");
        assert_eq!((vy.rot_x, vy.rot_y), (0.0, 0.0));
        let vx = state_variant(BLOCK_OAK_LOG, x).expect("variante axis=x");
        assert_eq!((vx.rot_x, vx.rot_y), (90.0, 90.0));
        let vz = state_variant(BLOCK_OAK_LOG, z).expect("variante axis=z");
        assert_eq!((vz.rot_x, vz.rot_y), (90.0, 0.0));

        // Le bloc est détecté comme ayant des variantes tournées (greedy).
        assert!(block_has_rotated_variants(BLOCK_OAK_LOG));
        // Gravel : une seule variante, aucune rotation.
        assert!(!block_has_rotated_variants(
            crate::minecraft_data::id_by_name("gravel").unwrap()
        ));
        // Pierre : variantes de *variété de texture* (y=90/180/270) mais un seul
        // état (= l'état par défaut) → le greedy ne consulte jamais le remappage.
        assert!(block_has_rotated_variants(crate::world::chunk::BLOCK_STONE));
        let stone = default_state(crate::world::chunk::BLOCK_STONE);
        let sv = state_variant(crate::world::chunk::BLOCK_STONE, stone).expect("variante stone");
        assert_eq!(
            (sv.rot_x, sv.rot_y),
            (0.0, 0.0),
            "1re variante de pierre : sans rotation"
        );
    }

    /// **Textures orientées par état** (greedy) : le bout de la bûche suit
    /// `axis` (nord/sud pour z, est/ouest pour x) et les flancs restent sur les
    /// autres faces. Atlas minimal posé par le test (noms de textures Vanilla).
    #[test]
    fn textures_buche_orientes_par_axe() {
        data();
        let mut map = crate::render::atlas_dynamic::UvMap::default();
        map.insert(
            "minecraft_textures_block_oak_log_top".to_string(),
            UvRect::new(0, 0, 16, 16, 4096, 4096),
        );
        map.insert(
            "minecraft_textures_block_oak_log".to_string(),
            UvRect::new(16, 0, 16, 16, 4096, 4096),
        );
        crate::world::mesher::set_texture_atlas(map);

        let end = UvRect::new(0, 0, 16, 16, 4096, 4096).u_min;
        let side = UvRect::new(16, 0, 16, 16, 4096, 4096).u_min;

        let y = default_state(BLOCK_OAK_LOG);
        let x = state_with(BLOCK_OAK_LOG, &[("axis", "x")]).unwrap();
        let z = state_with(BLOCK_OAK_LOG, &[("axis", "z")]).unwrap();

        // axis=y (état par défaut) : pas de remappage → l'appelant garde les
        // faces du bloc (identiques au modèle vertical).
        assert!(state_face_uv(y, Face::Up).is_none());

        // axis=z : bout de bûche au nord/sud, flanc en haut.
        assert_eq!(state_face_uv(z, Face::North).unwrap().u_min, end);
        assert_eq!(state_face_uv(z, Face::South).unwrap().u_min, end);
        assert_eq!(state_face_uv(z, Face::Up).unwrap().u_min, side);
        // axis=x : bout à l'est/ouest.
        assert_eq!(state_face_uv(x, Face::East).unwrap().u_min, end);
        assert_eq!(state_face_uv(x, Face::West).unwrap().u_min, end);
        assert_eq!(state_face_uv(x, Face::North).unwrap().u_min, side);
    }

    /// **Les 4 orientations d'escalier produisent 4 géométries distinctes**
    /// (mêmes sommets pour deux maillages identiques).
    #[test]
    fn quatre_orientations_escaliers() {
        data();
        crate::world::mesher::greedy::init_test_registry();

        let mesh_of = |state: u16| -> Vec<[f32; 3]> {
            let mut chunk = Chunk::new(0, 0);
            chunk.set_state(8, 10, 8, state);
            chunk.dirty = false;
            let mut v: Vec<[f32; 3]> = GreedyMesher::mesh_chunk(&chunk)
                .opaque_vertices
                .iter()
                .map(|v| v.world_position([0.0; 3]))
                .collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v.dedup();
            v
        };

        let states: Vec<u16> = ["north", "south", "west", "east"]
            .iter()
            .map(|f| state_with(BLOCK_OAK_STAIRS, &[("facing", *f)]).unwrap())
            .collect();
        let meshes: Vec<Vec<[f32; 3]>> = states.iter().map(|&s| mesh_of(s)).collect();
        assert!(
            !meshes[0].is_empty(),
            "l'escalier doit produire des sommets"
        );
        for i in 0..4 {
            for j in (i + 1)..4 {
                assert_ne!(
                    meshes[i],
                    meshes[j],
                    "facing={} et facing={} doivent différer",
                    ["north", "south", "west", "east"][i],
                    ["north", "south", "west", "east"][j]
                );
            }
        }
        // Déterminisme : même état → même géométrie.
        assert_eq!(meshes[0], mesh_of(states[0]));

        // La marche (boîte haute) est du bon côté : facing=east → x ∈ [0.5, 1],
        // facing=north → z ∈ [0, 0.5] (en coordonnées locales du bloc 8,10,8).
        let east_high = meshes[3].iter().any(|p| p[1] > 10.5 && p[0] >= 8.5);
        let north_low_z = meshes[0].iter().any(|p| p[1] > 10.5 && p[2] <= 8.5);
        assert!(east_high, "facing=east : marche à l'est");
        assert!(north_low_z, "facing=north : marche au nord");
    }

    // ── Multipart : clôtures, murets, vitres ────────────────────────────────

    /// Conditions `when` de multipart : ET sur `,`, OU sur `|`, objets
    /// `AND`/`OR` (Vanilla `MultiPartBlockStateModel`).
    #[test]
    fn conditions_multipart_and_or() {
        let props: Vec<(String, String)> = vec![
            ("north".to_string(), "true".to_string()),
            ("east".to_string(), "false".to_string()),
            ("facing".to_string(), "south".to_string()),
        ];
        let json = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();

        assert!(when_matches(&json("\"north=true\""), &props));
        assert!(!when_matches(&json("\"north=false\""), &props));
        // ET : les deux paires doivent matcher.
        assert!(when_matches(&json("\"north=true,east=false\""), &props));
        assert!(!when_matches(&json("\"north=true,east=true\""), &props));
        // OU dans une valeur.
        assert!(when_matches(&json("\"facing=north|south\""), &props));
        assert!(!when_matches(&json("\"facing=north|west\""), &props));
        // Objets AND / OR (imbrication comprise).
        assert!(when_matches(
            &json("{\"OR\": [{\"north\": \"false\"}, {\"east\": \"false\"}]}"),
            &props
        ));
        assert!(!when_matches(
            &json("{\"AND\": [{\"north\": \"true\"}, {\"east\": \"true\"}]}"),
            &props
        ));
        assert!(when_matches(
            &json("{\"OR\": [{\"AND\": [{\"north\": \"true\"}, {\"east\": \"false\"}]}, {\"facing\": \"north\"}]}"),
            &props
        ));
        // Pas de condition → toujours vrai ; propriété inconnue → faux.
        assert!(when_matches(&json("null"), &props));
        assert!(!when_matches(&json("\"up=true\""), &props));
        // Objet à clé de propriété (forme la plus courante des multipart).
        assert!(when_matches(&json("{\"north\": \"true\"}"), &props));
        assert!(!when_matches(&json("{\"north\": \"false\"}"), &props));
        assert!(when_matches(&json("{\"east\": \"false\"}"), &props));
        // Tableau de valeurs = OU.
        assert!(when_matches(
            &json("{\"north\": [\"true\", \"false\"]}"),
            &props
        ));
        assert!(!when_matches(
            &json("{\"up\": [\"true\", \"false\"]}"),
            &props
        ));
        assert!(when_matches(&json("{\"facing\": \"east|south\"}"), &props));
    }

    /// **Clôture** (`oak_fence`) : post seul sans connexion, + un côté par
    /// direction connectée (`north/south/east/west`, rotations 0/180/90/270).
    #[test]
    fn multipart_cloture_post_et_cotes() {
        data();
        let fence = id("oak_fence");

        // État par défaut : aucune connexion → post seul (boîte 6..10 × 0..16).
        let alone = variant_entries(fence, default_state(fence));
        assert_eq!(alone.len(), 1, "clôture seule = post");
        assert_eq!(alone[0].model.boxes.len(), 1);
        assert_eq!(alone[0].model.boxes[0].from, [6.0, 0.0, 6.0]);
        assert_eq!(alone[0].model.boxes[0].to, [10.0, 16.0, 10.0]);
        assert_eq!((alone[0].rot_x, alone[0].rot_y), (0.0, 0.0));

        // Connectée au nord : post + côté (barre qui part vers z=0).
        let north = state_with(fence, &[("north", "true")]).unwrap();
        let with_north = variant_entries(fence, north);
        assert_eq!(with_north.len(), 2, "post + côté nord");
        assert_eq!(with_north[1].model.boxes.len(), 2, "deux barres");
        assert_eq!(with_north[1].model.boxes[0].from, [7.0, 12.0, 0.0]);
        assert_eq!((with_north[1].rot_x, with_north[1].rot_y), (0.0, 0.0));

        // Connectée à l'est : même modèle, tourné de 90° (Java) autour de Y.
        let east = state_with(fence, &[("east", "true")]).unwrap();
        let with_east = variant_entries(fence, east);
        assert_eq!(with_east.len(), 2);
        assert_eq!((with_east[1].rot_x, with_east[1].rot_y), (0.0, 90.0));
        // Sud → 180°, ouest → 270°.
        let south = state_with(fence, &[("south", "true")]).unwrap();
        assert_eq!(variant_entries(fence, south)[1].rot_y, 180.0);
        let west = state_with(fence, &[("west", "true")]).unwrap();
        assert_eq!(variant_entries(fence, west)[1].rot_y, 270.0);

        // Les 4 connexions : post + 4 côtés.
        let all = state_with(
            fence,
            &[
                ("north", "true"),
                ("south", "true"),
                ("east", "true"),
                ("west", "true"),
            ],
        )
        .unwrap();
        assert_eq!(variant_entries(fence, all).len(), 5);

        // Géométrie : la barre du côté nord atteint z=0 (le post commence à 6).
        let alone_pos = model_positions(default_state(fence));
        assert!(
            alone_pos.iter().all(|p| p[2] >= 6),
            "clôture seule : rien au nord du post"
        );
        // Avec une clôture voisine au nord, l'état **virtuel** émet le côté
        // (aucune propriété posée manuellement).
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, default_state(fence));
        chunk.set_state(8, 10, 7, default_state(fence));
        let north_pos = positions_in(&chunk, 8, 10, 8, default_state(fence));
        assert!(
            north_pos
                .iter()
                .any(|p| p[2] == 0 && (12..=15).contains(&p[1])),
            "côté nord : barre jusqu'à z=0 en y 12..15"
        );
    }

    /// **Muret** (`cobblestone_wall`) : `up=true` → post central, `north=low` →
    /// côté bas, `north=tall` → côté haut (16 de haut).
    #[test]
    fn multipart_muret_post_et_cotes() {
        data();
        let wall = id("cobblestone_wall");

        // Sans `up` : aucun post.
        let none = state_with(wall, &[("up", "false")]).unwrap();
        assert!(
            variant_entries(wall, none).is_empty(),
            "up=false : pas de post"
        );

        let up = state_with(wall, &[("up", "true")]).unwrap();
        let post = variant_entries(wall, up);
        assert_eq!(post.len(), 1);
        assert_eq!(post[0].model.boxes[0].from, [4.0, 0.0, 4.0]);
        assert_eq!(post[0].model.boxes[0].to, [12.0, 16.0, 12.0]);

        // `up=true` + connexion basse au nord : post + côté 0..14.
        let low = state_with(wall, &[("up", "true"), ("north", "low")]).unwrap();
        let entries = variant_entries(wall, low);
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[1].model.boxes[0].to[1], 14.0,
            "côté bas : 14 de haut"
        );

        // `tall` : côté plein (16), modèle distinct.
        let tall = state_with(wall, &[("up", "true"), ("north", "tall")]).unwrap();
        let entries = variant_entries(wall, tall);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].model.boxes[0].to[1], 16.0, "côté haut : 16");
        assert_ne!(
            entries[1].model.boxes[0].to,
            variant_entries(wall, low)[1].model.boxes[0].to
        );

        // Un muret à 4 connexions basses : post + 4 côtés (rotations 0/90/180/270).
        let all = state_with(
            wall,
            &[
                ("up", "true"),
                ("north", "low"),
                ("south", "low"),
                ("east", "low"),
                ("west", "low"),
            ],
        )
        .unwrap();
        let entries = variant_entries(wall, all);
        assert_eq!(entries.len(), 5);
        let rots: Vec<f32> = entries[1..].iter().map(|e| e.rot_y).collect();
        assert_eq!(rots, vec![0.0, 90.0, 180.0, 270.0]);
    }

    /// **Vitre** (`glass_pane`) : panneau plein (post + 4 plans) sans
    /// connexion ; connectée au nord, le plan nord devient un bord (`edge`) et
    /// les faces internes apparaissent.
    #[test]
    fn multipart_vitre_seule_vs_connectee() {
        data();
        let pane = id("glass_pane");

        // Seule : post (2 faces) + 4 plans d'un seul côté.
        let alone = variant_entries(pane, default_state(pane));
        assert_eq!(alone.len(), 5, "post + 4 plans");
        assert_eq!(alone[0].model.boxes.len(), 1, "post de vitre");
        let face_count =
            |e: &VariantEntry| -> usize { e.model.boxes.iter().map(|b| b.faces.len()).sum() };
        assert_eq!(face_count(&alone[0]), 2, "post : dessus/dessous seulement");
        assert!(
            alone[1..].iter().all(|e| face_count(e) == 1),
            "plans : 1 face"
        );

        // Connectée au nord : le plan nord est remplacé par un bord à 5 faces.
        let north = state_with(pane, &[("north", "true")]).unwrap();
        let connected = variant_entries(pane, north);
        assert_eq!(connected.len(), 5, "post + bord nord + 3 plans");
        assert_eq!(
            face_count(&connected[1]),
            5,
            "bord : bord + 2 panneaux + haut/bas"
        );
        // Le côté connecté garde la boîte 7..9 × 0..7 (du post vers le nord).
        assert_eq!(connected[1].model.boxes[0].from, [7.0, 0.0, 0.0]);
        assert_eq!(connected[1].model.boxes[0].to, [9.0, 16.0, 7.0]);

        // Géométrie : la vitre connectée produit plus de faces (le bord a 5
        // faces contre 1 pour le plan) que la vitre seule.
        let alone_faces: usize = alone
            .iter()
            .map(|e| e.model.boxes.iter().map(|b| b.faces.len()).sum::<usize>())
            .sum();
        let connected_faces: usize = connected
            .iter()
            .map(|e| e.model.boxes.iter().map(|b| b.faces.len()).sum::<usize>())
            .sum();
        assert!(
            connected_faces > alone_faces,
            "vitre connectée : plus de faces ({connected_faces} vs {alone_faces})"
        );
        // Les deux passent bien par le chemin modèle (sommets émis).
        assert!(!model_positions(default_state(pane)).is_empty());
        // Vitre voisine d'une pierre : l'état virtuel émet le bord nord (z=0) ;
        // voisine d'une plante, elle reste « seule » (aucun sommet à z=0).
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, default_state(pane));
        chunk.set_state(
            8,
            10,
            7,
            default_state(crate::world::chunk::BLOCK_GRASS_PLANT),
        );
        let plant_pos = positions_in(&chunk, 8, 10, 8, default_state(pane));
        assert!(
            plant_pos.iter().all(|p| p[2] >= 7),
            "plante au nord : pas de connexion"
        );
        chunk.set_state(8, 10, 7, default_state(crate::world::chunk::BLOCK_STONE));
        let stone_pos = positions_in(&chunk, 8, 10, 8, default_state(pane));
        assert!(
            stone_pos.iter().any(|p| p[2] == 0),
            "pierre au nord : bord à z=0"
        );
    }

    // ── Connexions par voisinage (état virtuel `updateShape`) ───────────────

    /// **Barrières** : droite (nord-sud), coin (nord-est), T et croix — les
    /// connexions sont déduites des voisins (aucune propriété posée à la main).
    #[test]
    fn multipart_barriere_droite_coin_t_croix() {
        data();
        let fence = id("oak_fence");
        let state = default_state(fence);

        let build = |cells: &[(usize, usize)]| -> Chunk {
            let mut chunk = Chunk::new(0, 0);
            chunk.set_state(8, 10, 8, state);
            for (x, z) in cells {
                chunk.set_state(*x, 10, *z, state);
            }
            chunk
        };
        let has_bar = |pos: &[[i32; 3]], axis: usize, value: i32| {
            pos.iter()
                .any(|p| p[axis] == value && (12..=15).contains(&p[1]))
        };

        // Droite nord-sud : post + 2 côtés (z=0 et z=16).
        let straight = build(&[(8, 7), (8, 9)]);
        let vs = virtual_of(&straight, 8, 10, 8, state);
        assert_eq!(
            (property(vs, "north"), property(vs, "south")),
            (Some("true"), Some("true"))
        );
        assert_eq!(
            (property(vs, "east"), property(vs, "west")),
            (Some("false"), Some("false"))
        );
        assert_eq!(variant_entries(fence, vs).len(), 3, "post + 2 côtés");
        let pos = positions_in(&straight, 8, 10, 8, state);
        assert!(has_bar(&pos, 2, 0), "droite : côté nord à z=0");
        assert!(has_bar(&pos, 2, 16), "droite : côté sud à z=16");

        // Coin nord-est : côtés nord et est.
        let corner = build(&[(8, 7), (9, 8)]);
        let vs = virtual_of(&corner, 8, 10, 8, state);
        assert_eq!(
            (property(vs, "north"), property(vs, "east")),
            (Some("true"), Some("true"))
        );
        assert_eq!(
            (property(vs, "south"), property(vs, "west")),
            (Some("false"), Some("false"))
        );
        let pos = positions_in(&corner, 8, 10, 8, state);
        assert!(has_bar(&pos, 2, 0) && has_bar(&pos, 0, 16), "coin nord-est");

        // T nord-est-sud : post + 3 côtés.
        let t = build(&[(8, 7), (9, 8), (8, 9)]);
        let vs = virtual_of(&t, 8, 10, 8, state);
        assert_eq!(variant_entries(fence, vs).len(), 4, "post + 3 côtés");
        let pos = positions_in(&t, 8, 10, 8, state);
        assert!(
            has_bar(&pos, 2, 0) && has_bar(&pos, 0, 16) && has_bar(&pos, 2, 16),
            "T"
        );

        // Croix : post + 4 côtés.
        let cross = build(&[(8, 7), (9, 8), (8, 9), (7, 8)]);
        let vs = virtual_of(&cross, 8, 10, 8, state);
        for p in ["north", "east", "south", "west"] {
            assert_eq!(property(vs, p), Some("true"), "croix : {p}");
        }
        assert_eq!(variant_entries(fence, vs).len(), 5, "post + 4 côtés");
        let pos = positions_in(&cross, 8, 10, 8, state);
        assert!(
            has_bar(&pos, 2, 0)
                && has_bar(&pos, 0, 16)
                && has_bar(&pos, 2, 16)
                && has_bar(&pos, 0, 0),
            "croix : 4 côtés"
        );
    }

    /// **Muret** : le bloc au-dessus décide `up` (poste) et la hauteur des
    /// côtés (`low`/`tall`) ; le voisin latéral plein décide la connexion.
    #[test]
    fn multipart_muret_up_et_cotes_par_voisinage() {
        data();
        let wall = id("cobblestone_wall");
        let state = default_state(wall);
        let stone = default_state(crate::world::chunk::BLOCK_STONE);

        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, state);
        chunk.set_state(8, 10, 7, stone);

        // Air au-dessus : côté bas + poste (connexion asymétrique).
        let vs = virtual_of(&chunk, 8, 10, 8, state);
        assert_eq!(property(vs, "north"), Some("low"));
        assert_eq!(property(vs, "up"), Some("true"));
        let pos = positions_in(&chunk, 8, 10, 8, state);
        assert!(
            pos.iter().any(|p| p[2] == 0 && p[1] == 14),
            "côté bas à 14/16"
        );

        // Bloc plein au-dessus : côté haut, poste conservé.
        chunk.set_state(8, 11, 8, stone);
        let vs = virtual_of(&chunk, 8, 10, 8, state);
        assert_eq!(property(vs, "north"), Some("tall"));
        assert_eq!(property(vs, "up"), Some("true"));
        let pos = positions_in(&chunk, 8, 10, 8, state);
        assert!(
            pos.iter().any(|p| p[2] == 0 && p[1] == 16),
            "côté haut à 16/16"
        );

        // Segment droit nord-sud, air au-dessus : deux côtés bas, pas de poste
        // (`shouldRaisePost` : côtés opposés symétriques).
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, state);
        chunk.set_state(8, 10, 7, stone);
        chunk.set_state(8, 10, 9, stone);
        let vs = virtual_of(&chunk, 8, 10, 8, state);
        assert_eq!(
            (property(vs, "north"), property(vs, "south")),
            (Some("low"), Some("low"))
        );
        assert_eq!(
            property(vs, "up"),
            Some("false"),
            "segment droit : pas de poste"
        );
        let entries = variant_entries(wall, vs);
        assert_eq!(entries.len(), 2, "deux côtés, aucun poste");
        assert!(
            !entries
                .iter()
                .any(|e| e.model.boxes.iter().any(|b| b.from == [4.0, 0.0, 4.0])),
            "aucun poste central"
        );
    }

    /// **Vitre / barreaux** : connexion déduite du voisinage — pierre,
    /// barreaux et murets connectent ; air, plante et barrières non.
    #[test]
    fn multipart_vitre_et_barreaux_par_voisinage() {
        data();
        let pane = id("glass_pane");
        let state = default_state(pane);

        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, state);

        // Air : poteau + 4 plans, aucun sommet à z=0.
        let pos = positions_in(&chunk, 8, 10, 8, state);
        assert!(pos.iter().all(|p| p[2] >= 7), "air : pas de connexion");
        assert_eq!(
            property(virtual_of(&chunk, 8, 10, 8, state), "north"),
            Some("false")
        );

        // Plante : pas de connexion non plus.
        chunk.set_state(
            8,
            10,
            7,
            default_state(crate::world::chunk::BLOCK_GRASS_PLANT),
        );
        assert_eq!(
            property(virtual_of(&chunk, 8, 10, 8, state), "north"),
            Some("false")
        );
        let pos = positions_in(&chunk, 8, 10, 8, state);
        assert!(pos.iter().all(|p| p[2] >= 7), "plante : pas de connexion");

        // Barreaux (`IronBarsBlock`) : connexion, bord jusqu'à z=0.
        chunk.set_state(8, 10, 7, default_state(id("iron_bars")));
        assert_eq!(
            property(virtual_of(&chunk, 8, 10, 8, state), "north"),
            Some("true")
        );
        let pos = positions_in(&chunk, 8, 10, 8, state);
        assert!(pos.iter().any(|p| p[2] == 0), "barreaux : bord à z=0");

        // Barrière : pas de connexion (ni tag WALLS ni `IronBarsBlock`).
        chunk.set_state(8, 10, 7, default_state(id("oak_fence")));
        assert_eq!(
            property(virtual_of(&chunk, 8, 10, 8, state), "north"),
            Some("false")
        );

        // Muret : connexion (tag WALLS).
        chunk.set_state(8, 10, 7, default_state(id("cobblestone_wall")));
        assert_eq!(
            property(virtual_of(&chunk, 8, 10, 8, state), "north"),
            Some("true")
        );
    }

    // ── Portes, trappes, neige ──────────────────────────────────────────────

    /// **Porte** (`oak_door`) : `half` choisit le modèle bas/haut, `open` le
    /// modèle ouvert, `facing` la rotation de blockstate.
    #[test]
    fn variantes_porte_par_etat() {
        data();
        let door = id("oak_door");
        let model_boxes = |state: u16| -> (usize, f32, f32) {
            let e = variant_entries(door, state);
            assert_eq!(e.len(), 1, "une seule variante par état de porte");
            (e[0].model.boxes.len(), e[0].rot_x, e[0].rot_y)
        };

        let closed_lower = state_with(
            door,
            &[("half", "lower"), ("open", "false"), ("facing", "north")],
        )
        .unwrap();
        let open_lower = state_with(
            door,
            &[("half", "lower"), ("open", "true"), ("facing", "north")],
        )
        .unwrap();
        let closed_upper = state_with(
            door,
            &[("half", "upper"), ("open", "false"), ("facing", "north")],
        )
        .unwrap();

        assert_eq!(model_boxes(closed_lower).0, 1, "porte : 1 boîte");
        assert_eq!(model_boxes(closed_upper).0, 1);
        // Modèles distincts entre bas/haut et ouvert/fermé.
        let a = variant_entries(door, closed_lower)[0].model.clone();
        let b = variant_entries(door, open_lower)[0].model.clone();
        let c = variant_entries(door, closed_upper)[0].model.clone();
        assert!(!Arc::ptr_eq(&a, &b), "ouvert ≠ fermé");
        assert!(!Arc::ptr_eq(&a, &c), "bas ≠ haut");
        // facing=north fermée : rotation Java y=270 (panneau au sud) ; facing=east : y=0.
        assert_eq!(
            (model_boxes(closed_lower).1, model_boxes(closed_lower).2),
            (0.0, 270.0)
        );
        let east = state_with(
            door,
            &[("half", "lower"), ("open", "false"), ("facing", "east")],
        )
        .unwrap();
        assert_eq!(model_boxes(east).2, 0.0);
        // Ouverte au nord : pas de rotation (modèle ouvert déjà aligné).
        assert_eq!(model_boxes(open_lower).2, 0.0);

        // Géométrie : la porte fermée `facing=north` occupe le bord sud du bloc
        // (modèle 0..3 tourné de 270° → z 13..16, conforme à la collision
        // Prismarine de cet état) ; ouverte, elle bascule sur le bord ouest.
        let closed_pos = model_positions(closed_lower);
        assert!(
            closed_pos.iter().all(|p| (13..=16).contains(&p[2])),
            "fermée au nord : panneau z 13..16"
        );
        let open_pos = model_positions(open_lower);
        assert!(
            open_pos.iter().all(|p| (0..=3).contains(&p[0])),
            "ouverte au nord : panneau x 0..3"
        );
    }

    /// **Trappe** (`oak_trapdoor`) : `half=top/bottom` (modèle haut/bas) et
    /// `open=true` (modèle ouvert + rotation selon `facing`).
    #[test]
    fn variantes_trappe_par_etat() {
        data();
        let trap = id("oak_trapdoor");
        let bottom = state_with(
            trap,
            &[("half", "bottom"), ("open", "false"), ("facing", "north")],
        )
        .unwrap();
        let top = state_with(
            trap,
            &[("half", "top"), ("open", "false"), ("facing", "north")],
        )
        .unwrap();
        let open = state_with(
            trap,
            &[("half", "bottom"), ("open", "true"), ("facing", "north")],
        )
        .unwrap();
        let open_east = state_with(
            trap,
            &[("half", "bottom"), ("open", "true"), ("facing", "east")],
        )
        .unwrap();

        let model_of = |state: u16| variant_entries(trap, state)[0].model.clone();
        assert!(
            !Arc::ptr_eq(&model_of(bottom), &model_of(top)),
            "haut ≠ bas"
        );
        assert!(
            !Arc::ptr_eq(&model_of(bottom), &model_of(open)),
            "ouvert ≠ fermé"
        );
        assert_eq!(variant_entries(trap, open_east)[0].rot_y, 90.0);

        // Fermée basse : dalle pleine y 0..3 ; ouverte `facing=north` : panneau
        // vertical z 13..16 (modèle `oak_trapdoor_open`, sans rotation).
        let bottom_pos = model_positions(bottom);
        assert!(
            bottom_pos.iter().all(|p| (0..=3).contains(&p[1])),
            "trappe basse : y 0..3"
        );
        let open_pos = model_positions(open);
        assert!(
            open_pos.iter().all(|p| (13..=16).contains(&p[2])),
            "ouverte au nord : z 13..16"
        );
    }

    /// **Neige** : `layers` 1..8 → hauteurs 2/16 … 16/16 (le dernier état est le
    /// cube plein `snow_block`).
    #[test]
    fn variantes_neige_hauteurs_par_couche() {
        data();
        let snow = id("snow");
        let mut heights = Vec::new();
        for layers in 1..=8 {
            let state = state_with(snow, &[("layers", &layers.to_string())]).unwrap();
            let e = variant_entries(snow, state);
            assert_eq!(e.len(), 1, "neige : une variante");
            assert_eq!(e[0].model.boxes.len(), 1, "neige : une boîte");
            let b = &e[0].model.boxes[0];
            assert_eq!(b.from, [0.0, 0.0, 0.0]);
            assert_eq!(b.to[0], 16.0);
            assert_eq!(b.to[2], 16.0);
            heights.push(b.to[1] / 16.0);
        }
        let expected: Vec<f32> = (1..=8).map(|l| l as f32 * 2.0 / 16.0).collect();
        assert_eq!(heights, expected, "hauteurs 0.125 … 1.0");
        assert_eq!(heights[0], 0.125);
        assert_eq!(heights[7], 1.0);

        // Géométrie : la couche 1 monte à 2/16, la couche 8 remplit le bloc.
        let low = model_positions(state_with(snow, &[("layers", "1")]).unwrap());
        assert!(
            low.iter().all(|p| (0..=2).contains(&p[1])),
            "couche 1 : 2/16"
        );
        let high = model_positions(state_with(snow, &[("layers", "8")]).unwrap());
        assert!(high.iter().any(|p| p[1] == 16), "couche 8 : 16/16");
    }

    /// **Bout-en-bout dans un chunk** : le chemin modèle est bien choisi par le
    /// registre (`is_non_cube`) pour les familles multipart et pour le cactus
    /// (classé cube à tort à cause de sa boîte pleine interne).
    #[test]
    fn chunk_maillage_multipart_et_cactus() {
        data();
        crate::world::mesher::greedy::init_test_registry();

        // Clôture connectée au nord (clôture voisine) : le côté part jusqu'à
        // z=0 (local) en y 12..15 — connexion calculée par le voisinage.
        let fence = id("oak_fence");
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, default_state(fence));
        chunk.set_state(8, 10, 7, default_state(fence));
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        assert!(
            !mesh.opaque_vertices.is_empty(),
            "clôture : géométrie émise"
        );
        assert!(
            mesh.opaque_vertices.iter().any(|v| {
                let z = (v.world_position([0.0; 3])[2] * 16.0).round() as i32 - 8 * 16;
                let y = (v.world_position([0.0; 3])[1] * 16.0).round() as i32 - 10 * 16;
                z == 0 && (12..=15).contains(&y)
            }),
            "côté nord : barre jusqu'à z=0"
        );

        // Cactus : faces latérales **en retrait** de 1/16 (15/16 de large), et
        // non au bord de la cellule comme un cube plein.
        let cactus = crate::world::chunk::BLOCK_CACTUS;
        let mut chunk = Chunk::new(0, 0);
        chunk.set_state(8, 10, 8, default_state(cactus));
        chunk.dirty = false;
        let mesh = GreedyMesher::mesh_chunk(&chunk);
        // Cactus = `RenderType.cutout` Vanilla (couche LOD 0).
        assert!(
            !mesh.cutout_vertices.is_empty(),
            "cactus : géométrie cutout émise"
        );
        let east = Face::East as u8;
        let xs: Vec<i32> = mesh
            .cutout_vertices
            .iter()
            .filter(|v| v.face_id() == east)
            .map(|v| (v.world_position([0.0; 3])[0] * 16.0).round() as i32 - 8 * 16)
            .collect();
        assert!(xs.contains(&15), "cactus : face est à 15/16");
        assert!(
            !xs.contains(&16),
            "cactus : pas de face est au bord (cube plein)"
        );
        // Le cœur fournit le dessus/dessous (faces 4/5).
        assert!(mesh
            .cutout_vertices
            .iter()
            .any(|v| v.face_id() == Face::Up as u8));
        assert!(mesh
            .cutout_vertices
            .iter()
            .any(|v| v.face_id() == Face::Down as u8));
    }

    // ── Blocs à entité (BER : statique vide) et bases statiques (lit, pot) ─

    /// Maillage brut du chemin modèle pour un état : (sommets, indices).
    fn model_mesh(state: u16) -> (Vec<GreedyVertex>, Vec<u32>) {
        let chunk = Chunk::new(0, 0);
        let nb = crate::world::world::NeighborBorders::default();
        let ctx = MeshCtx {
            chunk: &chunk,
            nb: &nb,
            origin: [0.0; 3],
        };
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let tints = ChunkBiomeTints::new(&chunk, None);
        GreedyMesher::emit_model_block(&ctx, 8, 10, 8, state, &tints, &mut verts, &mut indices);
        (verts, indices)
    }

    /// **Coffres** : rendus uniquement par `render/block_entity.rs`
    /// (`BlockEntityRenderer` Vanilla) — aucune géométrie statique dans le
    /// maillage du chunk, pour éviter le double rendu (le couvercle animé se
    /// superposait au couvercle statique resté fermé).
    #[test]
    fn coffres_rendus_par_block_entity_sans_maillage_statique() {
        data();
        let chest = id("chest");
        let state = |f: &str| state_with(chest, &[("facing", f)]).unwrap();
        for f in ["north", "south", "west", "east"] {
            let (v, i) = model_mesh(state(f));
            assert!(v.is_empty() && i.is_empty(), "coffre facing={f} : statique vide");
        }
        let left = state_with(chest, &[("facing", "south"), ("type", "left")]).unwrap();
        let right = state_with(chest, &[("facing", "south"), ("type", "right")]).unwrap();
        assert!(model_mesh(left).0.is_empty());
        assert!(model_mesh(right).0.is_empty());
        for name in ["trapped_chest", "ender_chest"] {
            let block = id(name);
            assert!(model_mesh(default_state(block)).0.is_empty(), "{name} : statique vide");
        }
        // La table de code conserve la géométrie pour les icônes d'item.
        let props: Vec<(String, String)> = vec![("facing".into(), "south".into())];
        let model = crate::world::block_model::code_model("chest", &props).unwrap();
        assert_eq!(model.boxes.len(), 3);
    }

    /// **Lit** : tête et pied orientés — jambes distinctes, emprise identique,
    /// et `facing=west` = `facing=south` tourné de +90° autour du bloc.
    #[test]
    fn lit_tete_pied_et_orientations() {
        data();
        let bed = id("red_bed");
        let st = |part: &str, facing: &str| {
            state_with(bed, &[("part", part), ("facing", facing)]).unwrap()
        };

        let head_s = model_positions(st("head", "south"));
        let foot_s = model_positions(st("foot", "south"));
        assert_eq!(model_mesh(st("head", "south")).0.len(), 72, "3 boîtes");
        assert_eq!(model_mesh(st("foot", "south")).0.len(), 72, "3 boîtes");
        assert_ne!(head_s, foot_s, "tête ≠ pied (jambes)");
        // Jambes au sol, matelas entre 3 et 9 (16ièmes).
        assert!(head_s.iter().any(|p| p[1] == 0), "jambe au sol");
        assert!(
            head_s.iter().all(|p| (0..=9).contains(&p[1])),
            "rien au-dessus du matelas"
        );
        assert!(head_s.iter().any(|p| p[1] == 9), "dessus du matelas à 9/16");

        // Rotations autour du centre (16ièmes locaux) : est = sud +90°
        // (Ry : x' = z, z' = 16 - x), ouest = sud -90° (x' = 16 - z, z' = x),
        // nord = sud 180°.
        let rot_east = |p: [i32; 3]| [p[2], p[1], 16 - p[0]];
        let rot_west = |p: [i32; 3]| [16 - p[2], p[1], p[0]];
        let rot_180 = |p: [i32; 3]| [16 - p[0], p[1], 16 - p[2]];
        let rotated = |src: &[[i32; 3]], f: &dyn Fn([i32; 3]) -> [i32; 3]| -> Vec<[i32; 3]> {
            let mut v: Vec<[i32; 3]> = src.iter().map(|p| f(*p)).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        assert_eq!(
            model_positions(st("head", "east")),
            rotated(&head_s, &rot_east),
            "est = sud tourné +90°"
        );
        assert_eq!(
            model_positions(st("head", "west")),
            rotated(&head_s, &rot_west),
            "ouest = sud tourné -90°"
        );
        assert_eq!(
            model_positions(st("head", "north")),
            rotated(&head_s, &rot_180),
            "nord = sud tourné 180°"
        );
        // Les 16 lits partagent la même géométrie par couleur.
        let black = id("black_bed");
        let black_head = state_with(black, &[("part", "head"), ("facing", "south")]).unwrap();
        assert_eq!(
            model_positions(black_head),
            head_s,
            "même géométrie, texture différente"
        );
    }

    /// **Boîtes de shulker** : rendues par `ShulkerBoxRenderer` (BER) —
    /// maillage statique vide, le couvercle animé vient de la block entity.
    #[test]
    fn shulker_rendu_par_block_entity_sans_maillage_statique() {
        data();
        for name in ["shulker_box", "black_shulker_box", "light_blue_shulker_box"] {
            let shulker = id(name);
            for f in ["up", "north", "down", "east"] {
                let st = state_with(shulker, &[("facing", f)]).unwrap();
                let (v, i) = model_mesh(st);
                assert!(v.is_empty() && i.is_empty(), "{name} facing={f} : statique vide");
            }
        }
    }

    /// **Panneaux** : rendus par `SignRenderer` (BER) — maillage statique
    /// vide pour les panneaux debout, muraux et suspendus.
    #[test]
    fn panneaux_rendus_par_block_entity_sans_maillage_statique() {
        data();
        for (name, props) in [
            ("oak_sign", vec![("rotation", "0")]),
            ("oak_sign", vec![("rotation", "4")]),
            ("oak_wall_sign", vec![("facing", "north")]),
            ("oak_wall_sign", vec![("facing", "east")]),
        ] {
            let block = id(name);
            let st = state_with(block, &props).unwrap();
            let (v, i) = model_mesh(st);
            assert!(v.is_empty() && i.is_empty(), "{name} {props:?} : statique vide");
        }
    }

    /// **Panneaux suspendus** : rendus par `HangingSignRenderer` (BER) —
    /// maillage statique vide (mural comme plafond).
    #[test]
    fn panneaux_suspendus_sans_maillage_statique() {
        data();
        for (name, props) in [
            ("oak_wall_hanging_sign", vec![("facing", "north")]),
            ("oak_hanging_sign", vec![("attached", "false"), ("rotation", "0")]),
            ("oak_hanging_sign", vec![("attached", "true"), ("rotation", "0")]),
        ] {
            let block = id(name);
            let st = state_with(block, &props).unwrap();
            let (v, i) = model_mesh(st);
            assert!(v.is_empty() && i.is_empty(), "{name} {props:?} : statique vide");
        }
    }

    /// **Bannières** : rendues par `BannerRenderer` (BER) — maillage
    /// statique vide (debout et murale).
    #[test]
    fn bannieres_sans_maillage_statique() {
        data();
        for (name, props) in [
            ("white_banner", vec![("rotation", "0")]),
            ("white_wall_banner", vec![("facing", "north")]),
        ] {
            let block = id(name);
            let st = state_with(block, &props).unwrap();
            let (v, i) = model_mesh(st);
            assert!(v.is_empty() && i.is_empty(), "{name} {props:?} : statique vide");
        }
    }

    /// **Crânes / têtes** : rendus par `SkullBlockRenderer` (BER, animation
    /// mâchoire/oreilles) — maillage statique vide pour tous les types.
    #[test]
    fn cranes_sans_maillage_statique() {
        data();
        for name in [
            "skeleton_skull",
            "skeleton_wall_skull",
            "zombie_head",
            "player_head",
            "creeper_head",
            "dragon_head",
            "piglin_head",
        ] {
            let block = id(name);
            let (v, i) = model_mesh(default_state(block));
            assert!(v.is_empty() && i.is_empty(), "{name} : statique vide");
        }
    }

    /// **Conduit** (rendu par `ConduitRenderer`, BER) : statique vide ;
    /// **pot décoré** (base statique + surcouche BER) : toujours visible.
    #[test]
    fn conduit_sans_maillage_et_pot_decore_visible() {
        data();
        let conduit = id("conduit");
        let (v, i) = model_mesh(default_state(conduit));
        assert!(v.is_empty() && i.is_empty(), "conduit : statique vide");

        let pot = id("decorated_pot");
        // col (2 cubes) + couvercle + fond (2 plans) + 4 faces d'un seul quad.
        assert_eq!(
            model_mesh(default_state(pot)).0.len(),
            80,
            "col + plans + faces"
        );
        let p = model_positions(default_state(pot));
        assert!(p.iter().all(|v| (0..=16).contains(&v[0])));
        assert!(p.iter().any(|v| v[1] == 16), "couvercle au sommet");
    }

    /// **Compteurs de sommets par état** des familles à entité : déterministes
    /// et distincts quand l'état change (aucun maillage vide).
    #[test]
    fn compteurs_de_sommets_des_familles_a_entite() {
        data();
        let counts: Vec<(&str, u16, usize)> = vec![
            // Blocs rendus par block entity : aucun maillage statique.
            ("chest", id("chest"), 0),
            ("trapped_chest", id("trapped_chest"), 0),
            ("ender_chest", id("ender_chest"), 0),
            ("shulker_box", id("shulker_box"), 0),
            ("oak_sign", id("oak_sign"), 0),
            ("oak_wall_sign", id("oak_wall_sign"), 0),
            ("oak_hanging_sign", id("oak_hanging_sign"), 0),
            ("oak_wall_hanging_sign", id("oak_wall_hanging_sign"), 0),
            ("white_banner", id("white_banner"), 0),
            ("white_wall_banner", id("white_wall_banner"), 0),
            ("skeleton_skull", id("skeleton_skull"), 0),
            ("skeleton_wall_skull", id("skeleton_wall_skull"), 0),
            ("zombie_head", id("zombie_head"), 0),
            ("player_head", id("player_head"), 0),
            ("creeper_head", id("creeper_head"), 0),
            ("dragon_head", id("dragon_head"), 0),
            ("piglin_head", id("piglin_head"), 0),
            ("conduit", id("conduit"), 0),
            // Base statique conservée : lit (pas de block entity émise) et
            // pot décoré (le BER n'ajoute que les faces de motif).
            ("red_bed", id("red_bed"), 72),
            ("decorated_pot", id("decorated_pot"), 80),
        ];
        for (name, block, expected) in counts {
            let state = default_state(block);
            let (v, i) = model_mesh(state);
            assert_eq!(v.len(), expected, "{name} : compteur de sommets");
            assert_eq!(i.len() % 6, 0, "{name} : deux triangles par quad");
            // Déterminisme : même état → même géométrie.
            assert_eq!(model_mesh(state).0.len(), v.len(), "{name} : déterministe");
        }
        // Les 16 variantes de lits partagent le même compteur (texture seule) ;
        // les 17 shulkers restent sans géométrie statique.
        for color in ["white", "orange", "black"] {
            let bed = id(&format!("{color}_bed"));
            assert_eq!(model_mesh(default_state(bed)).0.len(), 72, "lit {color}");
            let shulker = id(&format!("{color}_shulker_box"));
            assert_eq!(model_mesh(default_state(shulker)).0.len(), 0, "shulker {color}");
        }
    }
    /// **Plantes en croix sans faces dupliquées** : les modèles JSON Vanilla
    /// (`tinted_cross`, `template_seagrass`, `lily_pad`…) déclarent déjà leurs
    /// deux faces opposées et la couche `cutout` est rendue avec backface
    /// culling. Le mesher ne doit donc pas rajouter de face arrière : cela
    /// produisait deux quads coplanaires par plan (z-fighting et textures
    /// miroir superposées sur toutes les herbes).
    #[test]
    fn plantes_croix_sans_faces_dupliquees() {
        data();
        use crate::world::block::{default_state, state_with};
        let quad_key = |v: &[GreedyVertex], base: usize| -> (u8, Vec<[i32; 3]>) {
            let mut pts: Vec<[i32; 3]> = v[base..base + 4]
                .iter()
                .map(|vert| {
                    let p = vert.world_position([0.0; 3]);
                    [
                        (p[0] * 16.0).round() as i32,
                        (p[1] * 16.0).round() as i32,
                        (p[2] * 16.0).round() as i32,
                    ]
                })
                .collect();
            pts.sort_unstable();
            (v[base].face_id(), pts)
        };
        let assert_unique = |v: &[GreedyVertex], name: &str| {
            let mut seen = std::collections::HashSet::new();
            for base in (0..v.len()).step_by(4) {
                assert!(
                    seen.insert(quad_key(v, base)),
                    "{name} : quad dupliqué (face arrière superposée)"
                );
            }
        };

        let grass = id("grass");
        let (v, i) = model_mesh(default_state(grass));
        assert_eq!(v.len(), 4 * 4, "herbe : 2 plans × 2 faces = 4 quads");
        assert_eq!(i.len(), 4 * 6, "herbe : 4 quads × 6 indices");
        assert_unique(&v, "grass");

        let tall = id("tall_grass");
        let lower = state_with(tall, &[("half", "lower")]).unwrap();
        let upper = state_with(tall, &[("half", "upper")]).unwrap();
        let (vl, _) = model_mesh(lower);
        let (vu, _) = model_mesh(upper);
        assert_eq!(vl.len(), 16, "tall_grass bas : 4 quads");
        assert_eq!(vu.len(), 16, "tall_grass haut : 4 quads");
        assert_unique(&vl, "tall_grass bas");
        assert_unique(&vu, "tall_grass haut");
        // Variante de blockstate distincte : bottom vs top.
        let tex = |state: u16| -> String {
            let block = crate::world::block::block_of_state(state);
            variant_entries(block, state)[0].model.boxes[0].faces[0]
                .texture
                .clone()
        };
        assert_eq!(tex(lower), "minecraft_textures_block_tall_grass_bottom");
        assert_eq!(tex(upper), "minecraft_textures_block_tall_grass_top");

        let seagrass = id("seagrass");
        let (vs, _) = model_mesh(default_state(seagrass));
        assert_eq!(vs.len(), 8 * 4, "seagrass : 4 plans × 2 faces = 8 quads");
        assert_unique(&vs, "seagrass");

        let lily = id("lily_pad");
        let (vly, _) = model_mesh(default_state(lily));
        assert_eq!(vly.len(), 2 * 4, "lily_pad : dessus + dessous = 2 quads");
        assert_unique(&vly, "lily_pad");
    }

    /// **Offset `BlockBehaviour.OffsetType`** appliqué aux sommets du modèle :
    /// centre X/Z décalé de `Mth.getSeed(x,0,z)`, Y dans [-maxV, 0] pour `grass`
    /// (`XYZ`), nul en Y pour `tall_grass` (`XZ`), et **identique pour les deux
    /// moitiés** d'une plante double (même x/z).
    #[test]
    fn offset_de_plante_applique_et_identique_sur_les_deux_moities() {
        data();
        use crate::world::block::{default_state, state_with};
        let bounds = |state: u16| -> (f32, f32, f32, f32) {
            let (v, _) = model_mesh(state);
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for vert in &v {
                let p = vert.world_position([0.0; 3]);
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
            ((min_x + max_x) * 0.5, (min_y + max_y) * 0.5, min_y, max_y)
        };

        let grass = id("grass");
        let (cx, _, min_y, max_y) = bounds(default_state(grass));
        let off = crate::world::block_model::plant_offset("grass", 8, 8);
        assert!(
            (cx - (8.5 + off[0])).abs() < 2e-2,
            "offset X herbe : centre={cx} off={off:?}"
        );
        // Le plan en croix est symétrique : le centre Z vaut 8.5 + offset Z.
        let (v, _) = model_mesh(default_state(grass));
        let cz: f32 = {
            let zs: Vec<f32> = v.iter().map(|vert| vert.world_position([0.0; 3])[2]).collect();
            (zs.iter().cloned().fold(f32::INFINITY, f32::min)
                + zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max))
                * 0.5
        };
        assert!((cz - (8.5 + off[2])).abs() < 2e-2, "offset Z herbe");
        assert!(
            (min_y - (10.0 + off[1])).abs() < 2e-2,
            "offset Y bas herbe : min_y={min_y} off={off:?}"
        );
        assert!((max_y - (11.0 + off[1])).abs() < 2e-2, "offset Y haut herbe");

        let tall = id("tall_grass");
        let lower = state_with(tall, &[("half", "lower")]).unwrap();
        let upper = state_with(tall, &[("half", "upper")]).unwrap();
        let (cxl, _, min_yl, max_yl) = bounds(lower);
        let (cxu, _, min_yu, max_yu) = bounds(upper);
        let tall_off = crate::world::block_model::plant_offset("tall_grass", 8, 8);
        assert_eq!(tall_off[1], 0.0, "tall_grass : offset horizontal seul (XZ)");
        assert!((cxl - (8.5 + tall_off[0])).abs() < 2e-2);
        assert!((cxu - (8.5 + tall_off[0])).abs() < 2e-2);
        assert!(
            (cxl - cxu).abs() < 2e-2,
            "les deux moitiés partagent le même offset X/Z"
        );
        assert!((min_yl - 10.0).abs() < 2e-2 && (max_yl - 11.0).abs() < 2e-2);
        assert!((min_yu - 10.0).abs() < 2e-2 && (max_yu - 11.0).abs() < 2e-2);
    }

    /// **Mesure reproductible** (`#[ignore]`) : résolution répétée de variantes
    /// d'états non cubiques alternés (le cache mono-entrée `LAST_VARIANT` rate
    /// à chaque appel). Compare l'ancien chemin (verrou global + hachage +
    /// clone d'`Arc` à chaque appel) au cache thread-local multi-entrées.
    /// `cargo test --bin minecraft_rs --profile test bench_variantes_par_thread -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_variantes_par_thread() {
        data();
        let names = [
            "oak_stairs",
            "torch",
            "oak_fence",
            "cobblestone_wall",
            "glass_pane",
            "redstone_wire",
            "oak_door",
            "tripwire",
        ];
        let mut states: Vec<(u16, u16)> = Vec::new();
        for name in names {
            let block = id(name);
            let state = default_state(block);
            states.push((block, state));
        }
        // Préchauffe les deux caches (construction modèles) hors mesure.
        for &(b, st) in &states {
            std::hint::black_box(variant_entries(b, st));
        }
        let iterations = 2_000usize;
        // Quatre workers concurrents (comme l'`AsyncMesher` en streaming) :
        // l'ancien chemin prend le mutex global à chaque appel.
        let workers = 4usize;
        let barrier = std::sync::Barrier::new(workers + 1);
        let barrier = &barrier;
        let old_ms = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let states = &states;
                    scope.spawn(move || {
                        barrier.wait();
                        let mut acc = 0usize;
                        for _ in 0..iterations {
                            for &(b, st) in states {
                                let cache = VARIANTS.get_or_init(|| Mutex::new(VariantMap::default()));
                                let entry =
                                    cache.lock().unwrap().get(&(b, st)).cloned().unwrap();
                                acc += entry.len();
                            }
                        }
                        acc
                    })
                })
                .collect();
            barrier.wait();
            let t = std::time::Instant::now();
            let total: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
            std::hint::black_box(total);
            t.elapsed().as_secs_f64() * 1000.0
        });
        let new_ms = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    let states = &states;
                    scope.spawn(move || {
                        barrier.wait();
                        let mut acc = 0usize;
                        for _ in 0..iterations {
                            for &(b, st) in states {
                                let entry = variant_entries(b, st);
                                acc += entry.len();
                            }
                        }
                        acc
                    })
                })
                .collect();
            barrier.wait();
            let t = std::time::Instant::now();
            let total: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
            std::hint::black_box(total);
            t.elapsed().as_secs_f64() * 1000.0
        });
        assert_eq!(old_ms > 0.0, new_ms > 0.0);
        println!(
            "[VARIANTS-TLS] {} états × {iterations} × {workers} threads : verrou global {old_ms:.2} ms, cache worker {new_ms:.2} ms, gain ×{:.1}",
            states.len(),
            old_ms / new_ms.max(1e-6)
        );
    }

    /// **Mesure reproductible** (`#[ignore]`) : émission d'une section riche en
    /// blocs non cubiques (escaliers, clôtures, vitres, torches, dalles) —
    /// coût par section de l'émission modèle (UV d'atlas mémoïsées par face,
    /// offset de plante et nom de bloc calculés une fois par bloc).
    /// `cargo test --bin minecraft_rs --profile test bench_emission_modeles_non_cubiques -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_emission_modeles_non_cubiques() {
        data();
        let names = [
            "oak_stairs",
            "oak_fence",
            "glass_pane",
            "torch",
            "oak_slab",
            "cobblestone_wall",
            "grass",
            "oak_door",
        ];
        let mut states: Vec<u16> = Vec::new();
        for name in names {
            let block = id(name);
            states.push(default_state(block));
        }
        // Atlas minimal couvrant les textures des modèles (les noms sont ceux
        // des faces résolues) ; sans effet si un autre test l'a déjà posé.
        let mut atlas = crate::render::atlas_dynamic::UvMap::default();
        let mut idx = 0u32;
        for &state in &states {
            let block = crate::world::block::block_of_state(state);
            if let Some(entries) = variant_entries(block, state).first().cloned() {
                for bx in &entries.model.boxes {
                    for face in &bx.faces {
                        if !atlas.contains_key(&face.texture) {
                            let x = (idx % 32) * 16;
                            let y = (idx / 32) * 16;
                            atlas.insert(
                                face.texture.clone(),
                                UvRect::new(x, y, 16, 16, 4096, 4096),
                            );
                            idx += 1;
                        }
                    }
                }
            }
        }
        crate::world::mesher::set_texture_atlas(atlas);

        let mut chunk = Chunk::new(0, 0);
        // 8 couches (y 96..104) : ~2048 blocs non cubiques alternés.
        for y in 96..104usize {
            for z in 0..16usize {
                for x in 0..16usize {
                    let state = states[(x + z * 3 + y) % states.len()];
                    chunk.set_state(x, y, z, state);
                }
            }
        }
        let nb = crate::world::world::NeighborBorders::default();
        let tints = ChunkBiomeTints::new(&chunk, None);
        // Préchauffe (résolution des variantes + cache UV).
        let warm = GreedyMesher::mesh_section_with_borders_and_tints(&chunk, &nb, 6, &tints);
        let iterations = 40usize;
        let t = std::time::Instant::now();
        let mut total_vertices = 0usize;
        for _ in 0..iterations {
            let mesh = GreedyMesher::mesh_section_with_borders_and_tints(&chunk, &nb, 6, &tints);
            total_vertices = mesh.vertex_count;
            std::hint::black_box(&mesh);
        }
        let elapsed_ms = t.elapsed().as_secs_f64() * 1000.0 / iterations as f64;
        assert_eq!(warm.vertex_count, total_vertices);
        println!(
            "[MODELS-EMIT] section 2048 blocs non cubiques : {elapsed_ms:.3} ms/section ({total_vertices} sommets)"
        );
    }


    /// Les tables de caches de variantes et de modèles à `ChunkHasher`
    /// donnent les mêmes résultats que les `HashMap` SipHash par défaut.
    #[test]
    fn caches_modeles_hachage_rapide_equivalents() {
        use std::collections::HashMap;
        let mut old_v: HashMap<(u16, u16), usize> = HashMap::new();
        let mut new_v: VariantMap<usize> = VariantMap::default();
        for i in 0..128u16 {
            let key = (i % 37, i.wrapping_mul(97));
            old_v.insert(key, i as usize);
            new_v.insert(key, i as usize);
        }
        let mut old_m: HashMap<String, usize> = HashMap::new();
        let mut new_m: ModelMap<usize> = ModelMap::default();
        for i in 0..128u16 {
            let name = format!("block/model_{}", i % 37);
            old_m.insert(name.clone(), i as usize);
            new_m.insert(name, i as usize);
        }
        for i in 0..128u16 {
            let key = (i % 37, i.wrapping_mul(97));
            assert_eq!(old_v.get(&key), new_v.get(&key));
            let name = format!("block/model_{}", i % 37);
            assert_eq!(old_m.get(&name), new_m.get(&name));
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 200 000 recherches dans la
    /// table des variantes `(bloc, état)` sur 64 clés : `HashMap` SipHash par
    /// défaut contre `ChunkHasher` (`VariantMap`).
    /// `cargo test ... bench_cache_variantes_hachage_rapide -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_cache_variantes_hachage_rapide() {
        use std::collections::HashMap;
        use std::time::Instant;
        let keys: Vec<(u16, u16)> = (0..64u16).map(|i| (i % 12, 1000 + i * 7)).collect();
        let old: HashMap<(u16, u16), usize> = keys.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        let new: VariantMap<usize> = keys.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        const N: usize = 200_000;
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            for i in 0..N {
                std::hint::black_box(old.get(&keys[i & 63]));
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            for i in 0..N {
                std::hint::black_box(new.get(&keys[i & 63]));
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        eprintln!(
            "[bench cache variantes] {N} recherches : SipHash {best_old:.3} ms → ChunkHasher {best_new:.3} ms (×{:.2})",
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }

    /// Le cache dense `état -> 6 faces` de [`state_face_uv`] retourne exactement
    /// le calcul direct original (variante + `texture_uv`) pour tous les états
    /// à variantes tournées (et `None` pour les autres).
    #[test]
    fn cache_uv_faces_tournees_egal_au_chemin_direct() {
        data();
        let mut map = crate::render::atlas_dynamic::UvMap::default();
        for (i, name) in [
            "minecraft_textures_block_oak_log_top",
            "minecraft_textures_block_oak_log",
            "minecraft_textures_block_furnace_top",
            "minecraft_textures_block_furnace_front",
            "minecraft_textures_block_furnace_side",
        ]
        .into_iter()
        .enumerate()
        {
            map.insert(name.to_string(), UvRect::new(i as u32 * 16, 0, 16, 16, 4096, 4096));
        }
        crate::world::mesher::set_texture_atlas(map);
        let direct = |state: u16, face: Face| -> Option<UvRect> {
            let block = crate::world::block::block_of_state(state);
            if !block_has_rotated_variants(block) {
                return None;
            }
            let entries = variant_entries(block, state);
            let e = entries.first()?;
            if e.rot_x == 0.0 && e.rot_y == 0.0 {
                return None;
            }
            let name = e.face_textures[face as usize].as_deref()?;
            texture_uv(name)
        };
        let count = crate::world::block::state_count();
        assert!(count > 0);
        let mut some = 0usize;
        for state in 0..count as u16 {
            for face in Face::ALL {
                let got = state_face_uv(state, face);
                let expected = direct(state, face);
                assert_eq!(got, expected, "état {state}, face {face:?}");
                if got.is_some() {
                    some += 1;
                }
            }
        }
        assert!(some > 0, "au moins des UV de bûches/fourneaux attendues");
    }

    /// **Mesure reproductible** (`#[ignore]`) : appels répétés de
    /// `state_face_uv` sur des états tournés (bûche `axis=x`, fourneau
    /// `facing=east`, escalier) — ancien chemin (cache variante + hachage de
    /// chaîne `texture_uv`) contre cache dense `état -> faces`.
    /// `cargo test ... bench_uv_faces_tournees -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_uv_faces_tournees() {
        data();
        let mut map = crate::render::atlas_dynamic::UvMap::default();
        map.insert(
            "minecraft_textures_block_oak_log_top".to_string(),
            UvRect::new(0, 0, 16, 16, 4096, 4096),
        );
        map.insert(
            "minecraft_textures_block_oak_log".to_string(),
            UvRect::new(16, 0, 16, 16, 4096, 4096),
        );
        map.insert(
            "minecraft_textures_block_furnace_top".to_string(),
            UvRect::new(32, 0, 16, 16, 4096, 4096),
        );
        crate::world::mesher::set_texture_atlas(map);
        let log_x = state_with(BLOCK_OAK_LOG, &[("axis", "x")]).unwrap();
        let log_z = state_with(BLOCK_OAK_LOG, &[("axis", "z")]).unwrap();
        let states = [log_x, log_z];
        for &state in &states {
            for face in Face::ALL {
                std::hint::black_box(state_face_uv(state, face));
            }
        }
        let iterations = 25_000usize;
        let direct = |state: u16, face: Face| -> Option<UvRect> {
            let block = crate::world::block::block_of_state(state);
            let entries = variant_entries(block, state);
            let e = entries.first()?;
            if e.rot_x == 0.0 && e.rot_y == 0.0 {
                return None;
            }
            let name = e.face_textures[face as usize].as_deref()?;
            texture_uv(name)
        };
        let mut best_old = f64::MAX;
        let mut best_new = f64::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for _ in 0..iterations {
                for &state in &states {
                    for face in Face::ALL {
                        if std::hint::black_box(direct(state, face)).is_some() {
                            acc += 1;
                        }
                    }
                }
            }
            best_old = best_old.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(acc);
            let t = std::time::Instant::now();
            let mut acc = 0usize;
            for _ in 0..iterations {
                for &state in &states {
                    for face in Face::ALL {
                        if std::hint::black_box(state_face_uv(state, face)).is_some() {
                            acc += 1;
                        }
                    }
                }
            }
            best_new = best_new.min(t.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(acc);
        }
        println!(
            "[UV-FACES] {} appels : direct {best_old:.2} ms → cache dense {best_new:.2} ms (×{:.1})",
            iterations * states.len() * 6,
            best_old / best_new.max(1e-9)
        );
        assert!(best_new < best_old);
    }
}
