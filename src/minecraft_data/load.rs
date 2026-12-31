// minecraft_data/load.rs - Lecture et parsing des registres JSON Prismarine.

use serde::Deserialize;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// Langue active (hors `en_us`, qui reste la base de repli).
static ACTIVE_LANG: OnceLock<Mutex<Option<&'static HashMap<String, String>>>> = OnceLock::new();
static ACTIVE_CODE: OnceLock<Mutex<String>> = OnceLock::new();

fn active_lang_cell() -> &'static Mutex<Option<&'static HashMap<String, String>>> {
    ACTIVE_LANG.get_or_init(|| Mutex::new(None))
}

fn active_code_cell() -> &'static Mutex<String> {
    ACTIVE_CODE.get_or_init(|| Mutex::new("en_us".to_string()))
}

/// Traduction de la langue active (leakée pour rester `'static`), ou `None`.
pub(super) fn locale_lang(key: &str) -> Option<&'static str> {
    let guard = active_lang_cell().lock().ok()?;
    let map = (*guard)?;
    map.get(key).map(|s| s.as_str())
}

/// Code de la langue active (`en_us` par défaut).
pub fn active_locale() -> String {
    active_code_cell()
        .lock()
        .map(|c| c.clone())
        .unwrap_or_else(|_| "en_us".to_string())
}

/// Charge `assets/minecraft/lang/<code>.json` et l'active. `en_us` désactive
/// l'overlay (la table Prismarine `language.json` reste la base anglaise).
/// Retourne `false` si le fichier est absent/illisible.
pub fn set_locale(code: &str) -> bool {
    let code = if code.is_empty() { "en_us" } else { code };
    if active_locale() == code {
        return true;
    }
    if code == "en_us" {
        if let Ok(mut guard) = active_lang_cell().lock() {
            *guard = None;
        }
        if let Ok(mut guard) = active_code_cell().lock() {
            *guard = "en_us".to_string();
        }
        return true;
    }
    let path = Path::new("assets/minecraft/lang").join(format!("{code}.json"));
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&text) else {
        return false;
    };
    let leaked: &'static HashMap<String, String> = Box::leak(Box::new(map));
    if let Ok(mut guard) = active_lang_cell().lock() {
        *guard = Some(leaked);
    }
    if let Ok(mut guard) = active_code_cell().lock() {
        *guard = code.to_string();
    }
    true
}

use super::types::{BlockInfo, DropEntry, Recipe};
use crate::world::block::{BlockStatesDef, PropertyKind, StatePropertyDef};

const DATA_DIR: &str = "./minecraft_data_json/data/pc/1.20";

// ─────────────────────────── Structures JSON ─────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBlock {
    id: u16,
    name: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    hardness: f32,
    #[serde(default)]
    resistance: f32,
    #[serde(default)]
    diggable: bool,
    #[serde(default)]
    transparent: bool,
    #[serde(default)]
    emit_light: u32,
    #[serde(default)]
    filter_light: u32,
    #[serde(default)]
    stack_size: u32,
    #[serde(default)]
    material: String,
    /// `harvestTools` de blocks.json : outil(s) requis pour récolter le bloc
    /// (clé = id d'item de l'outil). Absent/vide = minable à la main.
    #[serde(default)]
    harvest_tools: Option<HashMap<String, bool>>,
    /// Première / dernière / état par défaut des états globaux du bloc.
    #[serde(default)]
    min_state_id: u16,
    #[serde(default)]
    max_state_id: u16,
    #[serde(default)]
    default_state: u16,
    /// Propriétés d'état (`facing`, `half`, `axis`, `level`…) — vide pour un
    /// bloc sans variantes (pierre, table de craft…).
    #[serde(default)]
    states: Vec<RawState>,
}

/// Propriété d'état d'un bloc dans blocks.json.
#[derive(Deserialize)]
struct RawState {
    name: String,
    #[serde(rename = "type", default)]
    data_type: String,
    #[serde(default)]
    num_values: u16,
    #[serde(default)]
    values: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct RawShapes {
    blocks: HashMap<String, ShapeIndex>,
    shapes: HashMap<String, Vec<[f32; 6]>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ShapeIndex {
    One(i64),
    Many(Vec<i64>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawItem {
    id: u32,
    name: String,
}

#[derive(Deserialize)]
struct RawLoot {
    block: String,
    #[serde(default)]
    drops: Vec<RawDrop>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDrop {
    item: String,
    #[serde(default = "one_f32")]
    drop_chance: f32,
    #[serde(default)]
    stack_size_range: Option<[u32; 2]>,
}

fn one_f32() -> f32 {
    1.0
}

// ─────────────────────────── Registres chargés ───────────────────────────────

pub(super) static BY_ID: OnceLock<Vec<BlockInfo>> = OnceLock::new();

/// Hachage Fx-like pour les tables `nom → id` (blocs, items) : les clés sont
/// de courts identifiants ASCII (`oak_stairs`, `iron_ingot`…) relus dans les
/// chemins chauds (recettes, rendu, commandes, IA). Le `HashMap` par défaut
/// (SipHash) dominait le coût d'`id_by_name`/`item_id_by_name` ; traitement
/// par mots de 8/4/2/1 octets sans allocation, résultat interne au processus.
#[derive(Default)]
pub struct FastStrHasher {
    hash: u64,
}

const FAST_STR_SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

impl FastStrHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(FAST_STR_SEED);
    }
}

impl Hasher for FastStrHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i + 8 <= bytes.len() {
            let mut w = [0u8; 8];
            w.copy_from_slice(&bytes[i..i + 8]);
            self.add(u64::from_ne_bytes(w));
            i += 8;
        }
        if i + 4 <= bytes.len() {
            let mut w = [0u8; 4];
            w.copy_from_slice(&bytes[i..i + 4]);
            self.add(u32::from_ne_bytes(w) as u64);
            i += 4;
        }
        if i + 2 <= bytes.len() {
            let mut w = [0u8; 2];
            w.copy_from_slice(&bytes[i..i + 2]);
            self.add(u16::from_ne_bytes(w) as u64);
            i += 2;
        }
        if i < bytes.len() {
            self.add(bytes[i] as u64);
        }
    }
}

pub(super) type FastStrMap<V> = HashMap<String, V, BuildHasherDefault<FastStrHasher>>;

pub(super) static BY_NAME: OnceLock<FastStrMap<u16>> = OnceLock::new();
pub(super) static ITEM_NAME: OnceLock<HashMap<u32, String>> = OnceLock::new();
/// Table dense `id d'item → nom` (chaînes internées une fois) : `item_name_by_id`
/// est appelé des centaines de fois par frame (équipement, main, rendu, IA) et
/// faisait un hachage `HashMap<u32, String>` à chaque appel.
pub(super) static ITEM_NAME_DENSE: OnceLock<Vec<Option<&'static str>>> = OnceLock::new();
/// Table dense `id de bloc → nom` (chaînes internées une fois) : `block_name`
/// est appelé des centaines de fois par frame (IA, physique, mesher, rendu,
/// pose/casse) et refaisait un `OnceLock` + `Option<BlockInfo>` + accès
/// `String` à chaque appel.
pub(super) static BLOCK_NAME_DENSE: OnceLock<Vec<&'static str>> = OnceLock::new();
pub(super) static ITEM_ID: OnceLock<FastStrMap<u32>> = OnceLock::new();
/// Par id de bloc : exige-t-il un outil correct (`harvestTools` non vide) ?
pub(super) static REQUIRES_TOOL: OnceLock<Vec<bool>> = OnceLock::new();
pub(super) static RECIPES: OnceLock<HashMap<u32, Vec<Recipe>>> = OnceLock::new();
pub(super) static DROPS: OnceLock<HashMap<u16, Vec<DropEntry>>> = OnceLock::new();
pub(super) static ID_BOXES: OnceLock<Vec<Vec<[f32; 6]>>> = OnceLock::new();
pub(super) static LANG: OnceLock<HashMap<String, String>> = OnceLock::new();

fn read_json<T: for<'de> Deserialize<'de>>(file: &str) -> Option<T> {
    let path = Path::new(DATA_DIR).join(file);
    let data = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&data).ok()
}

/// Choisit une forme représentative (le moteur ne stocke pas les états).
fn pick_shape(name: &str, shapes: &[Vec<[f32; 6]>]) -> Vec<[f32; 6]> {
    if shapes.is_empty() {
        return Vec::new();
    }
    if name.ends_with("_slab") {
        for s in shapes {
            if !s.is_empty() && s.iter().all(|b| b[4] <= 0.5001) {
                return s.clone();
            }
        }
    }
    if name.ends_with("_stairs") {
        for s in shapes {
            if s.len() == 2
                && (s[0][4] - 0.5).abs() < 1e-3
                && (s[1][0] - 0.5).abs() < 1e-3
                && (s[1][4] - 1.0).abs() < 1e-3
                && s[1][2] < 0.01
                && s[1][5] > 0.99
            {
                return s.clone();
            }
        }
    }
    shapes[0].clone()
}

/// Charge les registres. Renvoie true si les blocs ont été chargés.
///
/// **Idempotent** : les appelants de la génération de chunks appellent cette
/// fonction à chaque `load_dimension` (une fois par dimension **et** par
/// thread de génération). Sans garde, chaque appel relisait tous les JSON,
/// réinstallait le registre de recettes et relançait son auto-test (~30 fois
/// au démarrage d'un monde). Un échec (données absentes) n'est pas mémorisé :
/// un appel ultérieur réessaie.
pub fn init() -> bool {
    static INITIALIZED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    if INITIALIZED.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    let ok = init_registries();
    if ok {
        INITIALIZED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    ok
}

fn init_registries() -> bool {
    let _ = super::advancements::init_advancements();
    let Some(raw_blocks) = read_json::<Vec<RawBlock>>("blocks.json") else {
        return false;
    };
    let raw_shapes = read_json::<RawShapes>("blockCollisionShapes.json");
    let shape_index: HashMap<String, Vec<i64>> = raw_shapes
        .as_ref()
        .map(|s| {
            s.blocks
                .iter()
                .map(|(k, v)| {
                    let idx = match v {
                        ShapeIndex::One(i) => vec![*i],
                        ShapeIndex::Many(v) => v.clone(),
                    };
                    (k.clone(), idx)
                })
                .collect()
        })
        .unwrap_or_default();
    let shapes_by_id: HashMap<i64, Vec<[f32; 6]>> = raw_shapes
        .as_ref()
        .map(|s| {
            s.shapes
                .iter()
                .filter_map(|(k, v)| k.parse::<i64>().ok().map(|i| (i, v.clone())))
                .collect()
        })
        .unwrap_or_default();

    // Table par ID (index) + par nom
    let n = raw_blocks
        .iter()
        .map(|b| b.id as usize + 1)
        .max()
        .unwrap_or(0);
    let mut by_id: Vec<BlockInfo> = vec![BlockInfo::default(); n];
    let mut block_name_dense: Vec<&'static str> = vec!["unknown"; n];
    let mut by_name: FastStrMap<u16> = HashMap::default();
    let mut boxes_by_id: Vec<Vec<[f32; 6]>> = vec![Vec::new(); n];
    let mut requires_tool: Vec<bool> = vec![false; n];
    // Registre d'états (state id ↔ bloc + propriétés) construit en parallèle.
    let mut state_defs: Vec<BlockStatesDef> = Vec::with_capacity(raw_blocks.len());
    for b in raw_blocks {
        let idx = b.id as usize;
        requires_tool[idx] = b
            .harvest_tools
            .as_ref()
            .map(|m| !m.is_empty())
            .unwrap_or(false);
        let properties: Vec<StatePropertyDef> = b
            .states
            .iter()
            .map(|s| StatePropertyDef {
                name: s.name.clone(),
                kind: PropertyKind::from_data_type(&s.data_type),
                num_values: s.num_values.max(1),
                values: s.values.clone().unwrap_or_default(),
            })
            .collect();
        state_defs.push(BlockStatesDef::new(
            b.id,
            b.name.clone(),
            b.min_state_id,
            b.max_state_id,
            b.default_state,
            properties,
        ));
        let shapes = shape_index
            .get(&b.name)
            .map(|idxs| {
                idxs.iter()
                    .map(|i| shapes_by_id.get(i).cloned().unwrap_or_default())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let boxes = pick_shape(&b.name, &shapes);
        by_name.insert(b.name.clone(), b.id);
        block_name_dense[idx] = Box::leak(b.name.clone().into_boxed_str());
        boxes_by_id[idx] = boxes;
        by_id[idx] = BlockInfo {
            id: b.id,
            name: b.name,
            display_name: b.display_name,
            hardness: b.hardness,
            resistance: b.resistance,
            diggable: b.diggable,
            transparent: b.transparent,
            emit_light: b.emit_light,
            filter_light: b.filter_light,
            stack_size: b.stack_size,
            material: b.material,
            shapes,
        };
    }
    let _ = BY_ID.set(by_id);
    let _ = BLOCK_NAME_DENSE.set(block_name_dense);
    let _ = BY_NAME.set(by_name.clone());
    let _ = ID_BOXES.set(boxes_by_id);
    let _ = REQUIRES_TOOL.set(requires_tool);

    // Registre d'états global (`world::block`) : state id ↔ bloc + propriétés.
    // Construit ici pour que tout le crate dispose des états dès `init()`.
    // Sans IDs d'états dans blocks.json (données anciennes), on n'installe
    // rien : les états retombent proprement sur l'identité bloc ↔ état.
    if state_defs.iter().any(|d| d.max_state > 0) {
        crate::world::block::registry::install(state_defs);
    }

    // Items
    if let Some(items) = read_json::<Vec<RawItem>>("items.json") {
        let mut names = HashMap::new();
        let mut ids: FastStrMap<u32> = HashMap::default();
        let mut dense: Vec<Option<&'static str>> = Vec::new();
        for it in items {
            if it.id as usize >= dense.len() {
                dense.resize(it.id as usize + 1, None);
            }
            dense[it.id as usize] = Some(Box::leak(it.name.clone().into_boxed_str()));
            names.insert(it.id, it.name.clone());
            ids.insert(it.name, it.id);
        }
        let _ = ITEM_NAME.set(names);
        let _ = ITEM_NAME_DENSE.set(dense);
        let _ = ITEM_ID.set(ids);
    }

    // Traductions (language.json, en_us)
    if let Some(lang) = read_json::<HashMap<String, String>>("language.json") {
        let _ = LANG.set(lang);
    }

    // Registre d'items complet (noms localisés, icônes, piles, blocs posables)
    // — après les blocs et les traductions, qu'il consulte.
    super::items::init();

    // Recettes (clé = id d'item résultat)
    if let Some(raw) = read_json::<HashMap<String, Vec<serde_json::Value>>>("recipes.json") {
        let mut map: HashMap<u32, Vec<Recipe>> = HashMap::new();
        for (k, list) in raw {
            let Ok(result_id) = k.parse::<u32>() else {
                continue;
            };
            let mut recipes = Vec::new();
            for rec in list {
                let result = rec.get("result").and_then(parse_result);
                let Some(result) = result else { continue };
                if let Some(shape) = rec.get("inShape").and_then(parse_shape) {
                    recipes.push(Recipe::Shaped { shape, result });
                } else if let Some(ing) = rec.get("ingredients").and_then(parse_ingredients) {
                    recipes.push(Recipe::Shapeless {
                        ingredients: ing,
                        result,
                    });
                }
            }
            if !recipes.is_empty() {
                map.insert(result_id, recipes);
            }
        }
        let _ = RECIPES.set(map);
    }

    // Recettes Vanilla complètes (toutes catégories + tags), extraites du
    // client.jar 1.20.1 : registre typé séparé (`recipes`), qui ne remplace pas
    // `RECIPES`. Silencieux si `minecraft_data_json/vanilla/` est absent.
    super::recipes::init();

    // Drops (blockLoot.json) — parsing tolérant (conditions silkTouch, etc.)
    if let Some(loot) = read_json::<serde_json::Value>("blockLoot.json") {
        let mut map: HashMap<u16, Vec<DropEntry>> = HashMap::new();
        if let Some(arr) = loot.as_array() {
            for e in arr {
                let block = e.get("block").and_then(|b| b.as_str()).unwrap_or("");
                let Some(&bid) = by_name.get(block) else {
                    continue;
                };
                let mut entries = Vec::new();
                if let Some(drops) = e.get("drops").and_then(|d| d.as_array()) {
                    for d in drops {
                        // Sans toucher soie : on ignore les variantes silkTouch
                        if d.get("silkTouch")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            continue;
                        }
                        let item = d
                            .get("item")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if item.is_empty() {
                            continue;
                        }
                        // `dropChance` explicite respectée ; 1.0 seulement si absente.
                        // (On ne force plus les variantes `noSilkTouch` à 1.0.)
                        let chance =
                            d.get("dropChance").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                        let (mn, mx) = match d.get("stackSizeRange").and_then(|v| v.as_array()) {
                            Some(a) if a.len() >= 2 => (
                                a[0].as_u64().unwrap_or(1) as u32,
                                a[1].as_u64().unwrap_or(1) as u32,
                            ),
                            _ => (1, 1),
                        };
                        entries.push(DropEntry {
                            item,
                            chance,
                            min: mn,
                            max: mx,
                        });
                    }
                }
                map.insert(bid, entries);
            }
        }
        let _ = DROPS.set(map);
    }

    true
}

fn parse_result(v: &serde_json::Value) -> Option<(u32, u32)> {
    let id = v.get("id")?.as_u64()? as u32;
    let count = v.get("count").and_then(|c| c.as_u64()).unwrap_or(1) as u32;
    Some((id, count))
}

fn parse_shape(v: &serde_json::Value) -> Option<Vec<Vec<u32>>> {
    let rows = v.as_array()?;
    let mut out = Vec::new();
    for row in rows {
        let cells = row.as_array()?;
        let mut r = Vec::new();
        for c in cells {
            // -1 ou null = vide
            let id = c.as_i64().unwrap_or(-1);
            r.push(if id < 0 { u32::MAX } else { id as u32 });
        }
        out.push(r);
    }
    Some(out)
}

fn parse_ingredients(v: &serde_json::Value) -> Option<Vec<u32>> {
    let arr = v.as_array()?;
    Some(
        arr.iter()
            .filter_map(|x| x.as_u64().map(|i| i as u32))
            .collect(),
    )
}
