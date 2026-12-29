//! Moteur **Jigsaw** Vanilla 1.20.1 (port de `JigsawStructure.java`,
//! `pools/JigsawPlacement.java`, `pools/StructureTemplatePool.java`,
//! `pools/{Single,LegacySingle,List,Feature,Empty}PoolElement.java` et
//! `PoolElementStructurePiece.java`).
//!
//! ## Portée
//!
//! - `template_pool/*.json` : éléments `single`/`legacy_single`/`list`/
//!   `feature`/`empty`, poids (liste aplatie), `projection` (`rigid`/
//!   `terrain_matching`), `processors` (nom de `processor_list` ou liste
//!   inline) ;
//! - `JigsawPlacement.addPieces` : `Rotation.getRandom`, `getRandomTemplate`,
//!   `getShuffledJigsawBlocks` (mélange `Util.shuffle`), `canAttach`
//!   (`JigsawBlock.canAttach`), BFS `tryPlacingChildren` avec
//!   `use_expansion_hack`, collision `VoxelShape` (`Shapes.joinIsNotEmpty` /
//!   `joinUnoptimized` — représentation exacte « région \ boîtes bloquées »
//!   équivalente aux boîtes `deflate(0.25)` de Java),
//!   `max_distance_from_center`,
//!   `start_jigsaw_name`, `project_start_to_heightmap`
//!   (`getFirstFreeHeight` = `getBaseHeight` **bruit**), `terrain_adaptation`
//!   (beardifier déjà branché par le gestionnaire) ;
//! - `PoolElementStructurePiece` : pose du template (rotation,
//!   `BlockIgnore`, `JigsawReplacement`, processeurs d'élément puis de
//!   projection `GravityProcessor`), `ground_level_delta`, junctions.
//!
//! ## Écarts documentés
//!
//! - `feature_pool_element` (décor des villages : arbres/fleurs/meules ;
//!   sculk de l'ancienne cité) : la `PlacedFeature` est posée via
//!   `StructureWorld::place_feature` dans une vue `WorldGenRegion` mono-chunk
//!   au worldgen (les écritures hors du chunk courant sont ignorées, comme
//!   pour les templates de structures — approximation documentée) ; en vue
//!   vivante (`runtime.rs`), une région 3×3 sur les chunks chargés est
//!   utilisée quand ils sont tous présents (sinon repli mono-chunk) ;
//! - `pool_aliases`/`dimension_padding` : absents du format 1.20.1
//!   (`JigsawStructure.CODEC` n'a pas ces champs) ;
//! - entités des templates (villageois, animaux, piglins…) : chargées depuis
//!   `entities` et posées par `StructureTemplate.placeInWorld` →
//!   `placeEntities` (position exacte `transform(Vec3)` + translation,
//!   rotation `Entity.rotate`/`mirror`, `Pos`/`Rotation` réécrits, `UUID`
//!   retiré, filtre `boundingBox`, remise au `StructureWorld` via
//!   `spawn_template_entity` → chunks → `App::spawn_pending_structure_entities`).
//!   `SinglePoolElement.getSettings` pose `finalize_entities = true`
//!   (`StructureEntitySpawn.finalize_spawn`) : l'app rejoue un `finalizeSpawn`
//!   partiel (variantes aléatoires `Horse`/`Sheep`/`Cat`,
//!   `Villager.assignProfessionWhenSpawned`, cf. `app/mobs.rs`) ; la
//!   profession `minecraft:none` des villageois retombe sur `farmer`
//!   (limitation `Profession` moteur, cf. `entity/villager.rs`).
//! - génération manuelle (`JigsawBlockEntity.generate` via le bouton
//!   Generate) : [`add_pieces_at`] + [`place_jigsaw_pieces`] acceptent une
//!   position de départ explicite et `keep_jigsaws` ; la vue monde vivant vit
//!   dans `runtime.rs` (`generate_jigsaw_in_world`).
//!
//! L'aléa suit Vanilla pas à pas (même ordre de consommation) : rotation du
//! start, tirage pondéré du pool, mélanges, BFS — pour un même
//! `GenerationContext.random` (Legacy `setLargeFeatureSeed`), la disposition
//! est identique.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;

use super::bounding::BoundingBox;
use super::piece::{FrontAndTop, PieceBase, Rotation, StructureWorld};
use super::structures::{Piece, TemplatePiece};
use super::template::{
    block_ignore_structure_and_air, block_ignore_structure_block, parse_heightmap, parse_processor,
    Processor, StructurePlaceSettings,
};
use super::GenContext;
use crate::world::gen::block_predicate::Dir;
use crate::world::gen::chunk_gen::{Anchor, HeightmapKind, OverworldGenerator};
use crate::world::gen::rng::Rng;
use crate::world::gen::value_providers::{parse_height_provider, HeightProvider, WorldGenContext};

/// `StructureTemplatePool.Projection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    Rigid,
    TerrainMatching,
}

impl Projection {
    pub fn parse(name: &str) -> Self {
        let short = name.strip_prefix("minecraft:").unwrap_or(name);
        if short == "terrain_matching" {
            Projection::TerrainMatching
        } else {
            Projection::Rigid
        }
    }

    /// `Projection.getName()` (champ `projection` / `dest_proj`).
    pub fn name(self) -> &'static str {
        match self {
            Projection::Rigid => "rigid",
            Projection::TerrainMatching => "terrain_matching",
        }
    }
}

/// Nom court (`minecraft:village/plains/streets` → `village/plains/streets`).
pub fn short_name(name: &str) -> String {
    name.strip_prefix("minecraft:").unwrap_or(name).to_string()
}

// ─────────────────────────────────────────────────────────────────────────────
// StructureTemplatePool / StructurePoolElement
// ─────────────────────────────────────────────────────────────────────────────

/// Un `StructurePoolElement` (sous-ensemble : single/legacy/list/feature/empty).
#[derive(Clone, Debug)]
pub enum PoolElementKind {
    Empty,
    Single {
        /// Nom court du template (`village/plains/town_centers/...`).
        location: String,
        /// `legacy_single_pool_element` : `BlockIgnore(STRUCTURE_AND_AIR)`.
        legacy: bool,
        processors: Rc<Vec<Processor>>,
    },
    List(Vec<Rc<PoolElementDef>>),
    Feature {
        /// Nom court de la `PlacedFeature` (posée via
        /// `StructureWorld::place_feature`).
        feature: String,
    },
}

/// Un élément de pool + sa projection.
#[derive(Clone, Debug)]
pub struct PoolElementDef {
    pub projection: Projection,
    pub kind: PoolElementKind,
}

impl PoolElementDef {
    /// `StructurePoolElement.getGroundLevelDelta()` (1 par défaut).
    pub fn ground_level_delta(&self) -> i32 {
        1
    }

    /// `StructurePoolElement.CODEC` : compound typé par `element_type`.
    ///
    /// Les `processors` d'un `single_pool_element` sont stockés résolus dans le
    /// moteur ; on écrit la liste vide `minecraft:empty`, valide et sans effet
    /// sur un chunk déjà généré (les pièces chargées servent aux références et
    /// à la boîte de structure, elles ne replacent pas les blocs).
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use mc_anvil::nbt::Tag;
        match &self.kind {
            PoolElementKind::Empty => Tag::Compound(vec![(
                "element_type".to_string(),
                Tag::String("minecraft:empty_pool_element".to_string()),
            )]),
            PoolElementKind::Single {
                location, legacy, ..
            } => {
                let element_type = if *legacy {
                    "minecraft:legacy_single_pool_element"
                } else {
                    "minecraft:single_pool_element"
                };
                Tag::Compound(vec![
                    (
                        "element_type".to_string(),
                        Tag::String(element_type.to_string()),
                    ),
                    (
                        "location".to_string(),
                        Tag::String(
                            crate::world::gen::structure::structures::java_template_name(location),
                        ),
                    ),
                    (
                        "processors".to_string(),
                        Tag::String("minecraft:empty".to_string()),
                    ),
                    (
                        "projection".to_string(),
                        Tag::String(self.projection.name().to_string()),
                    ),
                ])
            }
            PoolElementKind::List(elements) => {
                let items: Vec<Tag> = elements.iter().map(|e| e.java_nbt()).collect();
                Tag::Compound(vec![
                    (
                        "element_type".to_string(),
                        Tag::String("minecraft:list_pool_element".to_string()),
                    ),
                    (
                        "elements".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items,
                        },
                    ),
                    (
                        "projection".to_string(),
                        Tag::String(self.projection.name().to_string()),
                    ),
                ])
            }
            PoolElementKind::Feature { feature } => Tag::Compound(vec![
                (
                    "element_type".to_string(),
                    Tag::String("minecraft:feature_pool_element".to_string()),
                ),
                (
                    "feature".to_string(),
                    Tag::String(
                        crate::world::gen::structure::structures::java_template_name(feature),
                    ),
                ),
                (
                    "projection".to_string(),
                    Tag::String(self.projection.name().to_string()),
                ),
            ]),
        }
    }
}

/// `PoolElementStructurePiece` : compound `pool_element`.
fn pool_element_nbt(element: &PoolElementDef) -> mc_anvil::nbt::Tag {
    element.java_nbt()
}

/// `StructureTemplatePool` : `templates` aplati par poids (ordre JSON),
/// `fallback` résolu par nom.
pub struct TemplatePool {
    pub name: String,
    pub fallback: String,
    /// Éléments répétés `weight` fois (`ObjectArrayList templates`).
    pub templates: Vec<Rc<PoolElementDef>>,
    max_size: RefCell<Option<i32>>,
}

impl TemplatePool {
    /// `StructureTemplatePool.getRandomTemplate`.
    pub fn random_template(&self, rng: &mut Rng) -> Option<Rc<PoolElementDef>> {
        if self.templates.is_empty() {
            return None;
        }
        let index = rng.next_int_bounded(self.templates.len() as i32) as usize;
        self.templates.get(index).cloned()
    }

    /// `StructureTemplatePool.getShuffledTemplates` (`Util.shuffledCopy`).
    pub fn shuffled_templates(&self, rng: &mut Rng) -> Vec<Rc<PoolElementDef>> {
        let mut list = self.templates.clone();
        shuffle(&mut list, rng);
        list
    }

    /// `StructureTemplatePool.getMaxSize` (mémoïsé).
    pub fn max_size(&self, gen: &OverworldGenerator) -> i32 {
        if let Some(value) = *self.max_size.borrow() {
            return value;
        }
        let mut max = 0;
        for element in &self.templates {
            if matches!(element.kind, PoolElementKind::Empty) {
                continue;
            }
            if let Some(bbox) = element_bounding_box(gen, element, (0, 0, 0), Rotation::None) {
                max = max.max(bbox.y_span());
            }
        }
        *self.max_size.borrow_mut() = Some(max);
        max
    }
}

/// Registre des `template_pool` (+ résolution des `processor_list`).
pub struct TemplatePoolRegistry {
    pools: HashMap<
        String,
        Rc<TemplatePool>,
        std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
    >,
    /// Types d'éléments/processeurs inconnus (datapack) rencontrés
    /// (diagnostic ; tous les types Vanilla 1.20.1 sont portés).
    pub unsupported: Vec<String>,
    /// Cache des blocs `jigsaw` d'un template par (pointeur, rotation) — liste
    /// **non mélangée** : le mélange consomme l'aléa à chaque appel.
    template_jigsaws: RefCell<
        HashMap<
            (usize, u8),
            Rc<Vec<JigsawBlockInfo>>,
            std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
        >,
    >,
    /// Cache des boîtes d'éléments (position ZERO) par (pointeur, rotation).
    element_boxes: RefCell<
        HashMap<
            (usize, u8),
            Option<BoundingBox>,
            std::hash::BuildHasherDefault<crate::world::world::ChunkHasher>,
        >,
    >,
}

impl TemplatePoolRegistry {
    /// Registre vide (`generate_structures: false`) : aucun pool jigsaw.
    pub fn empty() -> Self {
        Self {
            pools: HashMap::default(),
            unsupported: Vec::new(),
            template_jigsaws: RefCell::new(HashMap::default()),
            element_boxes: RefCell::new(HashMap::default()),
        }
    }

    /// Charge `worldgen/template_pool/**` et `worldgen/processor_list/*.json`.
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut unsupported = Vec::new();
        let processor_lists = load_processor_lists(root, &mut unsupported)?;
        let dir = root.join("template_pool");
        let mut files: Vec<PathBuf> = walkdir::WalkDir::new(&dir)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        files.sort();
        let mut pools = HashMap::default();
        for path in files {
            let short = path
                .strip_prefix(&dir)
                .map_err(|e| format!("pool invalide : {} ({e})", path.display()))?
                .with_extension("");
            let short = short
                .to_str()
                .ok_or_else(|| format!("pool invalide : {}", path.display()))?
                .replace('\\', "/");
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
            let json: Value = serde_json::from_str(&text)
                .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
            let pool = parse_pool(&short, &json, &processor_lists, &mut unsupported)?;
            pools.insert(short, Rc::new(pool));
        }
        Ok(Self {
            pools,
            unsupported,
            template_jigsaws: RefCell::new(HashMap::default()),
            element_boxes: RefCell::new(HashMap::default()),
        })
    }

    /// `Registry.getHolder(pool)` (nom court).
    pub fn get(&self, name: &str) -> Option<&Rc<TemplatePool>> {
        self.pools.get(name)
    }

    pub fn pool_count(&self) -> usize {
        self.pools.len()
    }

    /// Blocs `jigsaw` d'un template (position ZERO, liste non mélangée),
    /// mémoïsé par (pointeur du template, rotation).
    fn template_jigsaws(
        &self,
        gen: &OverworldGenerator,
        location: &str,
        rotation: Rotation,
    ) -> Rc<Vec<JigsawBlockInfo>> {
        let jigsaw = crate::minecraft_data::id_by_name("jigsaw").unwrap_or(0);
        let template = gen.template(location).ok();
        let key = (
            template
                .as_ref()
                .map(|t| Rc::as_ptr(t) as usize)
                .unwrap_or(0),
            rotation_index(rotation),
        );
        if let Some(value) = self.template_jigsaws.borrow().get(&key) {
            return value.clone();
        }
        let list = match &template {
            Some(template) if jigsaw != 0 => {
                let settings = StructurePlaceSettings::default().set_rotation(rotation);
                template
                    .filter_blocks((0, 0, 0), &settings, jigsaw)
                    .into_iter()
                    .filter_map(|(x, y, z, state, nbt)| jigsaw_info(x, y, z, state, nbt.as_ref()))
                    .collect()
            }
            _ => Vec::new(),
        };
        let value = Rc::new(list);
        self.template_jigsaws
            .borrow_mut()
            .insert(key, value.clone());
        value
    }

    /// Boîte d'un élément à la position ZERO (mémoïsé par pointeur/rotation).
    fn element_box(
        &self,
        gen: &OverworldGenerator,
        element: &Rc<PoolElementDef>,
        rotation: Rotation,
    ) -> Option<BoundingBox> {
        let key = (Rc::as_ptr(element) as usize, rotation_index(rotation));
        if let Some(value) = self.element_boxes.borrow().get(&key) {
            return *value;
        }
        let value = compute_element_bounding_box(gen, element, rotation);
        self.element_boxes.borrow_mut().insert(key, value);
        value
    }
}

fn rotation_index(rotation: Rotation) -> u8 {
    match rotation {
        Rotation::None => 0,
        Rotation::Clockwise90 => 1,
        Rotation::Clockwise180 => 2,
        Rotation::CounterClockwise90 => 3,
    }
}

/// Charge les `processor_list/*.json` (`{processors: [...]}`).
fn load_processor_lists(
    root: &Path,
    unsupported: &mut Vec<String>,
) -> Result<HashMap<String, Rc<Vec<Processor>>>, String> {
    let dir = root.join("processor_list");
    let mut out: HashMap<String, Rc<Vec<Processor>>> = HashMap::new();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        // Répertoire absent : listes vides (repli documenté).
        Err(_) => return Ok(out),
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
        .collect();
    files.sort();
    for path in files {
        let short = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("processor_list invalide : {}", path.display()))?
            .to_string();
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lecture impossible de {} : {}", path.display(), e))?;
        let json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("JSON invalide dans {} : {}", path.display(), e))?;
        let mut processors = Vec::new();
        if let Some(list) = json.get("processors").and_then(|v| v.as_array()) {
            for p in list {
                if let Some(processor) = parse_processor(p, unsupported)? {
                    processors.push(processor);
                }
            }
        }
        out.insert(short, Rc::new(processors));
    }
    Ok(out)
}

fn parse_pool(
    name: &str,
    json: &Value,
    lists: &HashMap<String, Rc<Vec<Processor>>>,
    unsupported: &mut Vec<String>,
) -> Result<TemplatePool, String> {
    let fallback = short_name(
        json.get("fallback")
            .and_then(|v| v.as_str())
            .unwrap_or("minecraft:empty"),
    );
    let mut templates = Vec::new();
    if let Some(elements) = json.get("elements").and_then(|v| v.as_array()) {
        for entry in elements {
            let weight = entry.get("weight").and_then(|v| v.as_i64()).unwrap_or(1);
            let element_json = entry
                .get("element")
                .ok_or_else(|| format!("pool {name} : élément sans `element`"))?;
            let element = parse_element(element_json, lists, unsupported)?;
            for _ in 0..weight.max(0) {
                templates.push(element.clone());
            }
        }
    }
    Ok(TemplatePool {
        name: name.to_string(),
        fallback,
        templates,
        max_size: RefCell::new(None),
    })
}

fn parse_element(
    json: &Value,
    lists: &HashMap<String, Rc<Vec<Processor>>>,
    unsupported: &mut Vec<String>,
) -> Result<Rc<PoolElementDef>, String> {
    let ty_raw = json
        .get("element_type")
        .and_then(|v| v.as_str())
        .unwrap_or("minecraft:empty_pool_element");
    let ty = ty_raw.strip_prefix("minecraft:").unwrap_or(ty_raw);
    let projection = Projection::parse(
        json.get("projection")
            .and_then(|v| v.as_str())
            .unwrap_or("rigid"),
    );
    let kind = match ty {
        "empty_pool_element" => PoolElementKind::Empty,
        "single_pool_element" | "legacy_single_pool_element" => {
            let location = json
                .get("location")
                .and_then(|v| v.as_str())
                .ok_or("single_pool_element sans `location`")?;
            let processors = parse_processors_field(json.get("processors"), lists, unsupported)?;
            PoolElementKind::Single {
                location: short_name(location),
                legacy: ty == "legacy_single_pool_element",
                processors,
            }
        }
        "list_pool_element" => {
            let mut elements = Vec::new();
            if let Some(list) = json.get("elements").and_then(|v| v.as_array()) {
                for sub in list {
                    let mut element = (*parse_element(sub, lists, unsupported)?).clone();
                    // `ListPoolElement.setProjectionOnEachElement`.
                    element.projection = projection;
                    elements.push(Rc::new(element));
                }
            }
            PoolElementKind::List(elements)
        }
        "feature_pool_element" => {
            let feature = json
                .get("feature")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:empty");
            PoolElementKind::Feature {
                feature: short_name(feature),
            }
        }
        other => {
            unsupported.push(format!("element_type:{other}"));
            PoolElementKind::Empty
        }
    };
    Ok(Rc::new(PoolElementDef { projection, kind }))
}

/// `processors` : nom de `processor_list`, liste inline, ou absent.
fn parse_processors_field(
    value: Option<&Value>,
    lists: &HashMap<String, Rc<Vec<Processor>>>,
    unsupported: &mut Vec<String>,
) -> Result<Rc<Vec<Processor>>, String> {
    match value {
        None => Ok(Rc::new(Vec::new())),
        Some(Value::String(name)) => {
            let short = short_name(name);
            Ok(lists
                .get(&short)
                .cloned()
                .unwrap_or_else(|| Rc::new(Vec::new())))
        }
        Some(Value::Object(_)) => {
            let mut out = Vec::new();
            if let Some(list) = value
                .and_then(|v| v.get("processors"))
                .and_then(|v| v.as_array())
            {
                for p in list {
                    if let Some(processor) = parse_processor(p, unsupported)? {
                        out.push(processor);
                    }
                }
            }
            Ok(Rc::new(out))
        }
        Some(_) => Ok(Rc::new(Vec::new())),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// JigsawStructure (config JSON)
// ─────────────────────────────────────────────────────────────────────────────

/// `JigsawStructure` (sous-ensemble 1.20.1 : pas de `pool_aliases`).
///
/// `start_height` reste un `i32` (valeur absolue) pour compatibilité des
/// constructeurs externes (commande `/place jigsaw`), mais les JSON peuvent
/// fournir un `HeightProvider` complet (`constant`, `uniform`,
/// `biased_to_bottom`, `very_biased_to_bottom`, `trapezoid`, `weighted_list`) ;
/// il est alors conservé dans la table latérale [`START_HEIGHT_PROVIDERS`] et
/// récupéré par [`JigsawConfig::start_height_provider`] (tirage avant rotation
/// dans [`find_stub`], comme `JigsawStructure.findGenerationPoint`).
#[derive(Clone, Debug)]
pub struct JigsawConfig {
    pub start_pool: String,
    pub start_jigsaw_name: Option<String>,
    pub max_depth: i32,
    /// Valeur absolue (`{"absolute": n}`) ou 0 si un `HeightProvider` non
    /// constant est fourni via [`Self::start_height_provider`].
    pub start_height: i32,
    pub use_expansion_hack: bool,
    pub project_start_to_heightmap: Option<HeightmapKind>,
    pub max_distance_from_center: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct JigsawConfigKey {
    start_pool: String,
    start_jigsaw_name: Option<String>,
    max_depth: i32,
    start_height: i32,
    use_expansion_hack: bool,
    project_start_to_heightmap: Option<u8>,
    max_distance_from_center: i32,
}

impl JigsawConfigKey {
    fn of(config: &JigsawConfig) -> Self {
        let heightmap = config.project_start_to_heightmap.map(|hm| match hm {
            HeightmapKind::WorldSurfaceWg => 0,
            HeightmapKind::OceanFloorWg => 1,
            HeightmapKind::WorldSurface => 2,
            HeightmapKind::OceanFloor => 3,
            HeightmapKind::MotionBlocking => 4,
            HeightmapKind::MotionBlockingNoLeaves => 5,
        });
        Self {
            start_pool: config.start_pool.clone(),
            start_jigsaw_name: config.start_jigsaw_name.clone(),
            max_depth: config.max_depth,
            start_height: config.start_height,
            use_expansion_hack: config.use_expansion_hack,
            project_start_to_heightmap: heightmap,
            max_distance_from_center: config.max_distance_from_center,
        }
    }
}

fn start_height_overrides(
) -> &'static std::sync::Mutex<HashMap<JigsawConfigKey, HeightProvider>> {
    static OVERRIDES: std::sync::OnceLock<
        std::sync::Mutex<HashMap<JigsawConfigKey, HeightProvider>>,
    > = std::sync::OnceLock::new();
    OVERRIDES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

impl JigsawConfig {
    /// `HeightProvider` effectif du `start_height` (`JigsawStructure.startHeight`).
    pub fn start_height_provider(&self) -> HeightProvider {
        let key = JigsawConfigKey::of(self);
        if let Ok(guard) = start_height_overrides().lock() {
            if let Some(provider) = guard.get(&key) {
                return provider.clone();
            }
        }
        HeightProvider::Constant(Anchor::Absolute(self.start_height))
    }
}

impl JigsawConfig {
    pub fn parse(json: &Value) -> Result<Self, String> {
        let start_pool = json
            .get("start_pool")
            .and_then(|v| v.as_str())
            .ok_or("jigsaw : `start_pool` manquant")?;
        let start_jigsaw_name = json
            .get("start_jigsaw_name")
            .and_then(|v| v.as_str())
            .map(short_name);
        let max_depth = json.get("size").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let (start_height, start_height_override) =
            parse_start_height(json.get("start_height"))?;
        let use_expansion_hack = json
            .get("use_expansion_hack")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let project_start_to_heightmap = match json
            .get("project_start_to_heightmap")
            .and_then(|v| v.as_str())
        {
            Some(name) => Some(
                parse_heightmap(name)
                    .ok_or_else(|| format!("jigsaw : heightmap inconnu `{name}`"))?,
            ),
            None => None,
        };
        let max_distance_from_center = json
            .get("max_distance_from_center")
            .and_then(|v| v.as_i64())
            .unwrap_or(80) as i32;
        let config = Self {
            start_pool: short_name(start_pool),
            start_jigsaw_name,
            max_depth,
            start_height,
            use_expansion_hack,
            project_start_to_heightmap,
            max_distance_from_center,
        };
        if let Some(provider) = start_height_override {
            if let Ok(mut guard) = start_height_overrides().lock() {
                guard.insert(JigsawConfigKey::of(&config), provider);
            }
        }
        Ok(config)
    }
}

/// Parse `start_height` : renvoie `(valeur absolue de compatibilité,
/// HeightProvider optionnel si non constant-absolu)`. La forme simplifiée
/// `{"absolute": n}` du jeu de données reste stockée dans le champ `i32`
/// (`None`), les autres formes (`above_bottom`, `below_top`, `uniform`,
/// `biased_to_bottom`, `very_biased_to_bottom`, `trapezoid`, `weighted_list`,
/// `constant`) passent par la table latérale.
fn parse_start_height(json: Option<&Value>) -> Result<(i32, Option<HeightProvider>), String> {
    let json = json.ok_or("jigsaw : `start_height` manquant")?;
    let provider = if json.get("type").is_some() {
        parse_height_provider(json).map_err(|e| format!("jigsaw : `start_height` invalide : {e}"))?
    } else if json.get("absolute").is_some()
        || json.get("above_bottom").is_some()
        || json.get("below_top").is_some()
    {
        HeightProvider::Constant(crate::world::gen::chunk_gen::parse_anchor(Some(json)))
    } else if let Some(value) = json.get("value") {
        if let Some(n) = value.as_i64() {
            HeightProvider::Constant(Anchor::Absolute(n as i32))
        } else {
            HeightProvider::Constant(crate::world::gen::chunk_gen::parse_anchor(Some(value)))
        }
    } else {
        return Err("jigsaw : `start_height` invalide (HeightProvider attendu)".to_string());
    };
    if let HeightProvider::Constant(Anchor::Absolute(y)) = &provider {
        return Ok((*y, None));
    }
    Ok((0, Some(provider)))
}

// ─────────────────────────────────────────────────────────────────────────────
// PoolElementStructurePiece
// ─────────────────────────────────────────────────────────────────────────────

/// `pools/JigsawJunction.java` (deltas du `Beardifier`).
#[derive(Clone, Copy, Debug)]
pub struct JigsawJunction {
    pub source_x: i32,
    pub source_ground_y: i32,
    pub source_z: i32,
    pub delta_y: i32,
    pub dest_projection: Projection,
}

/// `PoolElementStructurePiece`.
#[derive(Clone)]
pub struct JigsawPiece {
    pub base: PieceBase,
    pub element: Rc<PoolElementDef>,
    pub position: (i32, i32, i32),
    pub ground_level_delta: i32,
    pub rotation: Rotation,
    pub junctions: Vec<JigsawJunction>,
}

impl JigsawPiece {
    pub fn new(
        element: Rc<PoolElementDef>,
        position: (i32, i32, i32),
        ground_level_delta: i32,
        rotation: Rotation,
        bounding_box: BoundingBox,
    ) -> Self {
        Self {
            base: PieceBase::new(0, bounding_box),
            element,
            position,
            ground_level_delta,
            rotation,
            junctions: Vec::new(),
        }
    }

    /// `minecraft:jigsaw` (`StructurePieceType.JIGSAW`).
    pub fn java_id(&self) -> &'static str {
        "minecraft:jigsaw"
    }

    /// `PoolElementStructurePiece.addAdditionalSaveData` (1.20.1) :
    /// position, `ground_level_delta`, `pool_element`, `rotation`, `junctions`.
    pub fn java_nbt(&self) -> mc_anvil::nbt::Tag {
        use crate::world::gen::structure::piece::java_piece_nbt;
        use mc_anvil::nbt::Tag;
        let mut fields: Vec<(&'static str, Tag)> = vec![
            ("PosX", Tag::Int(self.position.0)),
            ("PosY", Tag::Int(self.position.1)),
            ("PosZ", Tag::Int(self.position.2)),
            ("ground_level_delta", Tag::Int(self.ground_level_delta)),
            ("pool_element", pool_element_nbt(&self.element)),
            ("rotation", Tag::String(self.rotation.name().to_string())),
        ];
        let junctions: Vec<Tag> = self
            .junctions
            .iter()
            .map(|j| {
                Tag::Compound(vec![
                    ("source_x".to_string(), Tag::Int(j.source_x)),
                    ("source_ground_y".to_string(), Tag::Int(j.source_ground_y)),
                    ("source_z".to_string(), Tag::Int(j.source_z)),
                    ("delta_y".to_string(), Tag::Int(j.delta_y)),
                    (
                        "dest_proj".to_string(),
                        Tag::String(j.dest_projection.name().to_string()),
                    ),
                ])
            })
            .collect();
        fields.push((
            "junctions",
            Tag::List {
                elem_type: 10,
                items: junctions,
            },
        ));
        java_piece_nbt(self.java_id(), &self.base, fields)
    }

    /// `PoolElementStructurePiece.move`.
    pub fn move_(&mut self, dx: i32, dy: i32, dz: i32) {
        self.base.bounding_box = self.base.bounding_box.moved(dx, dy, dz);
        self.position = (
            self.position.0 + dx,
            self.position.1 + dy,
            self.position.2 + dz,
        );
    }

    /// `PoolElementStructurePiece.postProcess` : pose l'élément (templates),
    /// `keepJigsaws = false` (worldgen).
    pub fn post_process(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        original_pos: (i32, i32, i32),
        _seed: i64,
    ) {
        self.place_runtime(world, rng, writable, original_pos, false);
    }

    /// `PoolElementStructurePiece.place(..., keepJigsaws)` : `keep_jigsaws`
    /// vrai conserve les blocs `jigsaw` du template (bouton Generate de
    /// `JigsawBlockEditScreen`).
    pub fn place_runtime(
        &mut self,
        world: &mut dyn StructureWorld,
        rng: &mut Rng,
        writable: &mut BoundingBox,
        original_pos: (i32, i32, i32),
        keep_jigsaws: bool,
    ) {
        let element = self.element.clone();
        let mut box_ = *writable;
        place_element(
            &element,
            world,
            self.position,
            self.rotation,
            original_pos,
            &mut box_,
            rng,
            keep_jigsaws,
        );
    }
}

/// `StructurePoolElement.place` récursif (list) + `SinglePoolElement.place`.
#[allow(clippy::too_many_arguments)]
fn place_element(
    element: &PoolElementDef,
    world: &mut dyn StructureWorld,
    pos: (i32, i32, i32),
    rotation: Rotation,
    original_pos: (i32, i32, i32),
    writable: &mut BoundingBox,
    rng: &mut Rng,
    keep_jigsaws: bool,
) {
    match &element.kind {
        PoolElementKind::Empty => {}
        PoolElementKind::Single {
            location,
            legacy,
            processors,
        } => {
            let Some(template) = world.template(location) else {
                return;
            };
            // `SinglePoolElement.getSettings` : BlockIgnore, puis
            // `JigsawReplacement` si `!keepJigsaws`, puis les processeurs de
            // l'élément, puis ceux de la projection ; `LegacySinglePoolElement`
            // retire `STRUCTURE_BLOCK` et ajoute `STRUCTURE_AND_AIR` en fin de
            // chaîne.
            let mut chain: Vec<Processor> = Vec::new();
            if *legacy {
                if !keep_jigsaws {
                    chain.push(Processor::JigsawReplacement);
                }
                chain.extend(processors.iter().cloned());
                push_projection_processors(&mut chain, element.projection);
                chain.push(block_ignore_structure_and_air());
            } else {
                chain.push(block_ignore_structure_block());
                if !keep_jigsaws {
                    chain.push(Processor::JigsawReplacement);
                }
                chain.extend(processors.iter().cloned());
                push_projection_processors(&mut chain, element.projection);
            }
            // `SinglePoolElement.getSettings` : `setKnownShape(true)` (pas de
            // `updateShapeAtEdge`/`updateFromNeighbourShapes` sur les templates
            // jigsaw, comme Vanilla), `setIgnoreEntities(false)`,
            // `setFinalizeEntities(true)` et `keepJigsaws`.
            let mut settings = StructurePlaceSettings::default()
                .set_rotation(rotation)
                .set_known_shape(true)
                .set_finalize_entities(true)
                .set_keep_jigsaws(keep_jigsaws);
            settings.processors = chain;
            settings.bounding_box = Some(*writable);
            let mut piece = TemplatePiece {
                base: PieceBase::new(0, BoundingBox::of_block(pos.0, pos.1, pos.2)),
                template_name: location.clone(),
                template,
                settings,
                template_position: pos,
            };
            let mut writable_copy = *writable;
            // Marqueurs de données : `SinglePoolElement.handleDataMarker` est
            // vide par défaut ; les entités du template (villageois, animaux…)
            // sont posées par `place_in_world` → `StructureWorld::spawn_template_entity`.
            piece.post_process(
                world,
                rng,
                &mut writable_copy,
                original_pos,
                &mut |_, _, _, _| {},
            );
        }
        PoolElementKind::List(elements) => {
            for sub in elements {
                place_element(
                    sub,
                    world,
                    pos,
                    rotation,
                    original_pos,
                    writable,
                    rng,
                    keep_jigsaws,
                );
            }
        }
        // `FeaturePoolElement.place` : `feature.value().place(level, generator,
        // random, pos)` — même RNG de pièce, `PlacedFeature.place` sans filtre
        // de biome.
        PoolElementKind::Feature { feature } => {
            world.place_feature(feature, rng, pos);
        }
    }
}

fn push_projection_processors(chain: &mut Vec<Processor>, projection: Projection) {
    if projection == Projection::TerrainMatching {
        // `Projection.TERRAIN_MATCHING` : `GravityProcessor(WORLD_SURFACE_WG, -1)`.
        chain.push(Processor::Gravity {
            kind: HeightmapKind::WorldSurfaceWg,
            offset: -1,
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// VoxelShape exact (boîtes) — `Shapes.joinIsNotEmpty`/`joinUnoptimized`
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug)]
struct BoxD {
    min_x: f64,
    min_y: f64,
    min_z: f64,
    max_x: f64,
    max_y: f64,
    max_z: f64,
}

impl BoxD {
    /// `AABB.of(BoundingBox)` (max + 1).
    fn of_bounding_box(b: &BoundingBox) -> Self {
        Self {
            min_x: b.min_x as f64,
            min_y: b.min_y as f64,
            min_z: b.min_z as f64,
            max_x: b.max_x as f64 + 1.0,
            max_y: b.max_y as f64 + 1.0,
            max_z: b.max_z as f64 + 1.0,
        }
    }

    /// `AABB.deflate(0.25)`.
    fn deflated(self, amount: f64) -> Self {
        Self {
            min_x: self.min_x + amount,
            min_y: self.min_y + amount,
            min_z: self.min_z + amount,
            max_x: self.max_x - amount,
            max_y: self.max_y - amount,
            max_z: self.max_z - amount,
        }
    }

    /// `Shapes.create` : boîte dégénérée (span < 1e-7) = vide.
    fn is_empty(self) -> bool {
        self.max_x - self.min_x < 1e-7
            || self.max_y - self.min_y < 1e-7
            || self.max_z - self.min_z < 1e-7
    }

    fn intersects(&self, other: &BoxD) -> bool {
        self.min_x < other.max_x
            && other.min_x < self.max_x
            && self.min_y < other.max_y
            && other.min_y < self.max_y
            && self.min_z < other.max_z
            && other.min_z < self.max_z
    }

    /// `self ⊆ other` (bornes inclusives).
    fn inside(&self, other: &BoxD) -> bool {
        self.min_x >= other.min_x
            && self.min_y >= other.min_y
            && self.min_z >= other.min_z
            && self.max_x <= other.max_x
            && self.max_y <= other.max_y
            && self.max_z <= other.max_z
    }
}

/// Espace libre du `Placer` (`VoxelShape` de Java) sous forme **exacte et
/// compacte** : `région \ boîtes bloquées`.
///
/// Java construit `free = joinUnoptimized(...)`/`joinIsNotEmpty(...)` sur des
/// `VoxelShape` ; la sémantique (boîtes à faces entières, `deflate(0.25)`,
/// cellules au quart) est équivalente à : « la boîte candidate (déflatée) est
/// incluse dans la région **et** ne recoupe aucune boîte bloquée ». La liste
/// des boîtes bloquées ne fait que croître (la région ne rétrécit qu'en
/// retirant des boîtes), ce qui évite l'explosion combinatoire d'une union de
/// boîtes complémentaires.
#[derive(Clone, Debug)]
struct FreeSpace {
    region: BoxD,
    blocked: Vec<BoxD>,
}

impl FreeSpace {
    fn new(region: BoxD, initial: Vec<BoxD>) -> Self {
        Self {
            region,
            blocked: initial,
        }
    }

    /// `Shapes.joinIsNotEmpty(free, b, ONLY_SECOND)` : `b ⊄ free`.
    fn blocks(&self, b: &BoxD) -> bool {
        if b.is_empty() {
            return false;
        }
        !b.inside(&self.region) || self.blocked.iter().any(|c| b.intersects(c))
    }

    /// `free = joinUnoptimized(free, b, ONLY_FIRST)`.
    fn block(&mut self, b: BoxD) {
        if !b.is_empty() {
            self.blocked.push(b);
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// JigsawPlacement
// ─────────────────────────────────────────────────────────────────────────────

/// `JigsawBlock` d'un template : position monde + NBT (`Rc<str>` : le BFS
/// clone ces structures des milliers de fois par village).
#[derive(Clone, Debug)]
struct JigsawBlockInfo {
    pos: (i32, i32, i32),
    front: Dir,
    top: Dir,
    name: Rc<str>,
    target: Rc<str>,
    /// Nom de pool brut (`minecraft:village/...`).
    pool: Rc<str>,
    /// Nom court du pool (`village/...`), précalculé.
    pool_short: Rc<str>,
    joint: Rc<str>,
}

/// État d'un start jigsaw après le stub : la pièce de départ et la zone
/// « libre » de collision. Les enfants ne sont construits que si le biome du
/// stub est valide (comme le `Consumer<StructurePiecesBuilder>` paresseux de
/// `Structure.GenerationStub`).
pub struct JigsawStart {
    piece: JigsawPiece,
    free: Option<Rc<RefCell<FreeSpace>>>,
}

/// `JigsawStructure.findGenerationPoint` **sans** les enfants
/// (`JigsawPlacement.addPieces` jusqu'au stub).
pub fn find_stub(
    ctx: &mut GenContext,
    config: &JigsawConfig,
) -> Option<((i32, i32, i32), JigsawStart)> {
    let gen = ctx.gen;
    let world_ctx = WorldGenContext {
        min_y: gen.settings.min_y,
        height: gen.settings.height,
    };
    // `JigsawStructure.findGenerationPoint` : `startHeight.sample(random,
    // WorldGenerationContext)` est tiré **avant** `JigsawPlacement.addPieces`
    // (donc avant `Rotation.getRandom`).
    let min_block_x = ctx.min_block_x();
    let min_block_z = ctx.min_block_z();
    let start_y = config
        .start_height_provider()
        .sample(&mut ctx.random, &world_ctx);
    let start_pos = (min_block_x, start_y, min_block_z);
    find_stub_at(
        gen,
        &mut ctx.random,
        &config.start_pool,
        config.start_jigsaw_name.as_deref(),
        config.max_depth,
        start_pos,
        config.use_expansion_hack,
        config.project_start_to_heightmap,
        config.max_distance_from_center,
    )
}

/// Variante de [`find_stub`] avec position de départ explicite (sans tirage
/// `start_height`) : utilisée par `JigsawPlacement.generateJigsaw` (bouton
/// Generate, `pos` = bloc devant le jigsaw, `project_start_to_heightmap =
/// None`, `max_distance_from_center = 128`).
#[allow(clippy::too_many_arguments)]
pub fn find_stub_at(
    gen: &OverworldGenerator,
    rng: &mut Rng,
    start_pool: &str,
    start_jigsaw_name: Option<&str>,
    max_depth: i32,
    start_pos: (i32, i32, i32),
    use_expansion_hack: bool,
    project_start_to_heightmap: Option<HeightmapKind>,
    max_distance_from_center: i32,
) -> Option<((i32, i32, i32), JigsawStart)> {
    let pools = &gen.structures.pools;
    // `Rotation.getRandom(context.random)`.
    let rotation = Rotation::random(rng);
    let start_pool_short = short_name(start_pool);
    let start_pool = pools.get(&start_pool_short)?;
    // `StructureTemplatePool.getRandomTemplate`.
    let element = start_pool.random_template(rng)?;
    if matches!(element.kind, PoolElementKind::Empty) {
        return None;
    }
    // `start_jigsaw_name` : bloc jigsaw nommé du template de départ.
    let blockpos = match start_jigsaw_name {
        Some(name) => get_random_named_jigsaw(gen, rng, &element, name, start_pos, rotation)?,
        None => start_pos,
    };
    let vec3i = (
        blockpos.0 - start_pos.0,
        blockpos.1 - start_pos.1,
        blockpos.2 - start_pos.2,
    );
    let blockpos1 = (
        start_pos.0 - vec3i.0,
        start_pos.1 - vec3i.1,
        start_pos.2 - vec3i.2,
    );
    let bbox = element_bounding_box(gen, &element, blockpos1, rotation)?;
    let ground_level_delta = element.ground_level_delta();
    let mut piece = JigsawPiece::new(element, blockpos1, ground_level_delta, rotation, bbox);
    let i = (bbox.max_x + bbox.min_x) / 2;
    let j = (bbox.max_z + bbox.min_z) / 2;
    // `project_start_to_heightmap` : `getFirstFreeHeight` (hauteur **bruit**).
    let k = match project_start_to_heightmap {
        Some(kind) => start_pos.1 + gen.base_height_of(i, j, kind),
        None => blockpos1.1,
    };
    let l = bbox.min_y + piece.ground_level_delta;
    piece.move_(0, k - l, 0);
    let i1 = k + vec3i.1;

    let free = if max_depth > 0 {
        // `VoxelShape` de travail : grande boîte ± `max_distance_from_center`
        // **moins** la pièce de départ.
        let d = max_distance_from_center;
        let big = BoxD {
            min_x: (i - d) as f64,
            min_y: (i1 - d) as f64,
            min_z: (j - d) as f64,
            max_x: (i + d + 1) as f64,
            max_y: (i1 + d + 1) as f64,
            max_z: (j + d + 1) as f64,
        };
        Some(Rc::new(RefCell::new(FreeSpace::new(
            big,
            vec![BoxD::of_bounding_box(&piece.base.bounding_box)],
        ))))
    } else {
        None
    };
    Some(((i, i1, j), JigsawStart { piece, free }))
}

/// `JigsawPlacement.addPieces` (BFS des enfants) — appelé après le filtre de
/// biome du stub.
pub fn build_pieces(ctx: &mut GenContext, config: &JigsawConfig, start: JigsawStart) -> Vec<Piece> {
    build_pieces_at(
        ctx.gen,
        &mut ctx.random,
        config.max_depth,
        config.use_expansion_hack,
        start,
    )
}

/// Variante de [`build_pieces`] avec `max_depth`/`use_expansion_hack`
/// explicites (génération manuelle `generateJigsaw` : `useExpansionHack =
/// false`).
pub fn build_pieces_at(
    gen: &OverworldGenerator,
    rng: &mut Rng,
    max_depth: i32,
    use_expansion_hack: bool,
    start: JigsawStart,
) -> Vec<Piece> {
    let mut pieces: Vec<JigsawPiece> = vec![start.piece.clone()];
    if let Some(free) = start.free {
        // L'indice du parent dans `pieces` est conservé pour ajouter les
        // jonctions que Vanilla pose sur la pièce **source** (en plus de
        // celles de l'enfant).
        let mut placing: VecDeque<(JigsawPiece, Rc<RefCell<FreeSpace>>, i32, usize)> =
            VecDeque::new();
        placing.push_back((start.piece, free, 0, 0));
        while let Some((piece, free, depth, parent_index)) = placing.pop_front() {
            try_placing_children(
                gen,
                rng,
                max_depth,
                use_expansion_hack,
                &piece,
                free,
                depth,
                parent_index,
                &mut pieces,
                &mut placing,
            );
        }
    }
    pieces.into_iter().map(Piece::Jigsaw).collect()
}

/// `JigsawStructure.findGenerationPoint` complet (stub + enfants).
pub fn add_pieces(
    ctx: &mut GenContext,
    config: &JigsawConfig,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let (stub, start) = find_stub(ctx, config)?;
    let pieces = build_pieces(ctx, config, start);
    Some((stub, pieces))
}

/// `JigsawPlacement.addPieces` avec position de départ explicite
/// (`JigsawPlacement.generateJigsaw` : `start_jigsaw_name = Some(target)`,
/// `max_depth = levels`, `use_expansion_hack = false`,
/// `project_start_to_heightmap = None`, `max_distance_from_center = 128`).
pub fn add_pieces_at(
    gen: &OverworldGenerator,
    rng: &mut Rng,
    start_pool: &str,
    start_jigsaw_name: Option<&str>,
    max_depth: i32,
    start_pos: (i32, i32, i32),
    use_expansion_hack: bool,
    project_start_to_heightmap: Option<HeightmapKind>,
    max_distance_from_center: i32,
) -> Option<((i32, i32, i32), Vec<Piece>)> {
    let (stub, start) = find_stub_at(
        gen,
        rng,
        start_pool,
        start_jigsaw_name,
        max_depth,
        start_pos,
        use_expansion_hack,
        project_start_to_heightmap,
        max_distance_from_center,
    )?;
    let pieces = build_pieces_at(gen, rng, max_depth, use_expansion_hack, start);
    Some((stub, pieces))
}

/// Pose chaque `Piece::Jigsaw` d'un start (ou d'un stub) sur un
/// `StructureWorld` vivant : `PoolElementStructurePiece.place` avec
/// `original_pos` et `keep_jigsaws` (`JigsawPlacement.generateJigsaw`).
pub fn place_jigsaw_pieces(
    pieces: &mut [Piece],
    world: &mut dyn StructureWorld,
    rng: &mut Rng,
    original_pos: (i32, i32, i32),
    keep_jigsaws: bool,
) -> usize {
    // `BoundingBox.infinite()`.
    let writable = BoundingBox::new(
        i32::MIN / 4,
        i32::MIN / 4,
        i32::MIN / 4,
        i32::MAX / 4,
        i32::MAX / 4,
        i32::MAX / 4,
    );
    let mut placed = 0usize;
    for piece in pieces.iter_mut() {
        if let Piece::Jigsaw(jigsaw) = piece {
            let mut box_ = writable;
            jigsaw.place_runtime(
                world,
                rng,
                &mut box_,
                original_pos,
                keep_jigsaws,
            );
            placed += 1;
        }
    }
    placed
}

/// `JigsawPlacement.getRandomNamedJigsaw`.
fn get_random_named_jigsaw(
    gen: &OverworldGenerator,
    rng: &mut Rng,
    element: &PoolElementDef,
    name: &str,
    pos: (i32, i32, i32),
    rotation: Rotation,
) -> Option<(i32, i32, i32)> {
    let list = element_shuffled_jigsaws(gen, element, pos, rotation, rng);
    let wanted = name.strip_prefix("minecraft:").unwrap_or(name);
    for info in list {
        let short = info.name.strip_prefix("minecraft:").unwrap_or(&info.name);
        if short == wanted {
            return Some(info.pos);
        }
    }
    None
}

/// `JigsawPlacement.Placer.tryPlacingChildren`.
#[allow(clippy::too_many_arguments)]
fn try_placing_children(
    gen: &OverworldGenerator,
    rng: &mut Rng,
    max_depth: i32,
    use_expansion_hack: bool,
    piece: &JigsawPiece,
    free: Rc<RefCell<FreeSpace>>,
    depth: i32,
    parent_index: usize,
    out: &mut Vec<JigsawPiece>,
    placing: &mut VecDeque<(JigsawPiece, Rc<RefCell<FreeSpace>>, i32, usize)>,
) {
    let pools = &gen.structures.pools;
    // Jonctions ajoutées à la pièce source (`p_227265_.addJunction`).
    let mut parent_junctions: Vec<JigsawJunction> = Vec::new();
    let element = &piece.element;
    let blockpos = piece.position;
    let rotation = piece.rotation;
    let rigid = element.projection == Projection::Rigid;
    // `MutableObject<VoxelShape>` local (jigsaws internes à la boîte).
    let mut local_free: Option<Rc<RefCell<FreeSpace>>> = None;
    let bbox = piece.base.bounding_box;
    let i = bbox.min_y;

    'jigsaws: for info in element_shuffled_jigsaws(gen, element, blockpos, rotation, rng) {
        let blockpos1 = info.pos;
        let step = info.front.step();
        let blockpos2 = (
            blockpos1.0 + step.0,
            blockpos1.1 + step.1,
            blockpos1.2 + step.2,
        );
        let j = blockpos1.1 - i;
        let mut k = -1;
        let pool_name = info.pool_short.clone();
        let Some(pool) = pools.get(pool_name.as_ref()) else {
            continue;
        };
        if pool.templates.is_empty() && pool_name.as_ref() != "empty" {
            // Pool vide non `minecraft:empty` : connexion impossible.
            continue;
        }
        let fallback = pools.get(&pool.fallback).cloned();
        // `flag1` : le connecteur vise l'intérieur de la boîte de la pièce.
        let flag1 = bbox.is_inside(blockpos2.0, blockpos2.1, blockpos2.2);
        let mutableobject1 = if flag1 {
            if local_free.is_none() {
                // `Shapes.create(AABB.of(boundingbox))` : la boîte de la pièce
                // elle-même, sans blocage initial.
                local_free = Some(Rc::new(RefCell::new(FreeSpace::new(
                    BoxD::of_bounding_box(&bbox),
                    Vec::new(),
                ))));
            }
            local_free.clone().unwrap()
        } else {
            free.clone()
        };

        let mut list: Vec<Rc<PoolElementDef>> = Vec::new();
        if depth != max_depth {
            list.extend(pool.shuffled_templates(rng));
        }
        if let Some(fallback) = &fallback {
            list.extend(fallback.shuffled_templates(rng));
        }

        for element1 in list {
            if matches!(element1.kind, PoolElementKind::Empty) {
                // `EmptyPoolElement` interrompt la liste (`break`).
                break;
            }
            for rotation1 in shuffled_rotations(rng) {
                let list1 = element_shuffled_jigsaws(gen, &element1, (0, 0, 0), rotation1, rng);
                let Some(bbox1) = element_bounding_box(gen, &element1, (0, 0, 0), rotation1) else {
                    continue;
                };
                // `use_expansion_hack` : hauteur maximale des pools atteignables
                // par les jigsaws internes à la boîte candidate.
                let l = if use_expansion_hack && bbox1.y_span() <= 16 {
                    let mut max = 0;
                    for info1 in &list1 {
                        let p = {
                            let step = info1.front.step();
                            (
                                info1.pos.0 + step.0,
                                info1.pos.1 + step.1,
                                info1.pos.2 + step.2,
                            )
                        };
                        if !bbox1.is_inside(p.0, p.1, p.2) {
                            continue;
                        }
                        let pool_a = pools.get(info1.pool_short.as_ref());
                        let a = pool_a.map(|p| p.max_size(gen)).unwrap_or(0);
                        let b = pool_a
                            .and_then(|p| pools.get(&p.fallback))
                            .map(|p| p.max_size(gen))
                            .unwrap_or(0);
                        max = max.max(a.max(b));
                    }
                    max
                } else {
                    0
                };

                for info1 in &list1 {
                    if !can_attach(&info, info1) {
                        continue;
                    }
                    let blockpos3 = info1.pos;
                    let blockpos4 = (
                        blockpos2.0 - blockpos3.0,
                        blockpos2.1 - blockpos3.1,
                        blockpos2.2 - blockpos3.2,
                    );
                    let Some(bbox2) = element_bounding_box(gen, &element1, blockpos4, rotation1)
                    else {
                        continue;
                    };
                    let i1 = bbox2.min_y;
                    let rigid1 = element1.projection == Projection::Rigid;
                    let j1 = blockpos3.1;
                    let k1 = j - j1 + info.front.step().1;
                    let l1 = if rigid && rigid1 {
                        i + k1
                    } else {
                        if k == -1 {
                            k = gen.base_height_of(
                                blockpos1.0,
                                blockpos1.2,
                                HeightmapKind::WorldSurfaceWg,
                            );
                        }
                        k - j1
                    };
                    let i2 = l1 - i1;
                    let mut bbox3 = bbox2.moved(0, i2, 0);
                    let blockpos5 = (blockpos4.0, blockpos4.1 + i2, blockpos4.2);
                    if l > 0 {
                        let j2 = (l + 1).max(bbox3.y_span());
                        bbox3.encapsulate(&BoundingBox::of_block(
                            bbox3.min_x,
                            bbox3.min_y + j2,
                            bbox3.min_z,
                        ));
                    }
                    // `Shapes.joinIsNotEmpty(free, newDeflated, ONLY_SECOND)`.
                    let deflated = BoxD::of_bounding_box(&bbox3).deflated(0.25);
                    let collides = mutableobject1.borrow().blocks(&deflated);
                    if collides {
                        continue;
                    }
                    // `joinUnoptimized(free, newBox, ONLY_FIRST)`.
                    mutableobject1
                        .borrow_mut()
                        .block(BoxD::of_bounding_box(&bbox3));
                    let i3 = piece.ground_level_delta;
                    let k2 = if rigid1 {
                        i3 - k1
                    } else {
                        element1.ground_level_delta()
                    };
                    let mut child =
                        JigsawPiece::new(element1.clone(), blockpos5, k2, rotation1, bbox3);
                    // Junctions (`Beardifier`, conservées pour diagnostic).
                    let l2 = if rigid {
                        i + j
                    } else if rigid1 {
                        l1 + j1
                    } else {
                        if k == -1 {
                            k = gen.base_height_of(
                                blockpos1.0,
                                blockpos1.2,
                                HeightmapKind::WorldSurfaceWg,
                            );
                        }
                        k + k1 / 2
                    };
                    child.junctions.push(JigsawJunction {
                        source_x: blockpos1.0,
                        source_ground_y: l2 - j1 + k2,
                        source_z: blockpos1.2,
                        delta_y: -k1,
                        dest_projection: element.projection,
                    });
                    // `parent.addJunction(new JigsawJunction(blockpos2, l2 - j + i3,
                    // ..., -k1, childProjection))`.
                    parent_junctions.push(JigsawJunction {
                        source_x: blockpos2.0,
                        source_ground_y: l2 - j + i3,
                        source_z: blockpos2.2,
                        // `JigsawPlacement` : la jonction du parent porte `+k1`
                        // (la jonction enfant porte `-k1`).
                        delta_y: k1,
                        dest_projection: element1.projection,
                    });
                    let child_index = out.len();
                    out.push(child.clone());
                    if depth + 1 <= max_depth {
                        placing.push_back((child, mutableobject1.clone(), depth + 1, child_index));
                    }
                    continue 'jigsaws;
                }
            }
        }
    }
    if !parent_junctions.is_empty() {
        if let Some(parent) = out.get_mut(parent_index) {
            parent.junctions.extend(parent_junctions);
        }
    }
}

/// `JigsawBlock.canAttach`.
fn can_attach(parent: &JigsawBlockInfo, child: &JigsawBlockInfo) -> bool {
    let joint = if parent.joint.is_empty() {
        if matches!(
            parent.front,
            Dir::North | Dir::South | Dir::East | Dir::West
        ) {
            "aligned"
        } else {
            "rollable"
        }
    } else {
        parent.joint.as_ref()
    };
    let rollable = joint == "rollable";
    parent.front == child.front.opposite()
        && (rollable || parent.top == child.top)
        && parent.target.as_ref() == child.name.as_ref()
}

// ─────────────────────────────────────────────────────────────────────────────
// Helpers templates / aléa
// ─────────────────────────────────────────────────────────────────────────────

/// `Util.shuffle` (`nextInt(j)` décroissant).
fn shuffle<T>(list: &mut [T], rng: &mut Rng) {
    let mut i = list.len();
    while i > 1 {
        let j = rng.next_int_bounded(i as i32) as usize;
        list.swap(i - 1, j);
        i -= 1;
    }
}

/// `Rotation.getShuffled` (`Util.shuffledCopy(values(), rnd)`).
fn shuffled_rotations(rng: &mut Rng) -> [Rotation; 4] {
    let mut rotations = [
        Rotation::None,
        Rotation::Clockwise90,
        Rotation::Clockwise180,
        Rotation::CounterClockwise90,
    ];
    shuffle(&mut rotations, rng);
    rotations
}

/// `StructurePoolElement.getBoundingBox` (mémoïsé à ZERO puis translaté).
fn element_bounding_box(
    gen: &OverworldGenerator,
    element: &Rc<PoolElementDef>,
    pos: (i32, i32, i32),
    rotation: Rotation,
) -> Option<BoundingBox> {
    gen.structures
        .pools
        .element_box(gen, element, rotation)
        .map(|bbox| bbox.moved(pos.0, pos.1, pos.2))
}

/// Calcul de la boîte d'un élément à ZERO (récursif pour `list`).
fn compute_element_bounding_box(
    gen: &OverworldGenerator,
    element: &Rc<PoolElementDef>,
    rotation: Rotation,
) -> Option<BoundingBox> {
    match &element.kind {
        PoolElementKind::Empty => Some(BoundingBox::of_block(0, 0, 0)),
        PoolElementKind::Single { location, .. } => {
            let template = gen.template(location).ok()?;
            Some(template.bounding_box(
                &StructurePlaceSettings::default().set_rotation(rotation),
                (0, 0, 0),
            ))
        }
        PoolElementKind::List(elements) => {
            let mut boxes = Vec::new();
            for sub in elements {
                if matches!(sub.kind, PoolElementKind::Empty) {
                    continue;
                }
                boxes.push(compute_element_bounding_box(gen, sub, rotation)?);
            }
            BoundingBox::encapsulating(&boxes)
        }
        // `FeaturePoolElement.getSize` = `Vec3i.ZERO` (boîte d'un bloc).
        PoolElementKind::Feature { .. } => Some(BoundingBox::of_block(0, 0, 0)),
    }
}

/// `StructurePoolElement.getShuffledJigsawBlocks` (mélangé).
fn element_shuffled_jigsaws(
    gen: &OverworldGenerator,
    element: &PoolElementDef,
    pos: (i32, i32, i32),
    rotation: Rotation,
    rng: &mut Rng,
) -> Vec<JigsawBlockInfo> {
    // `ListPoolElement.getShuffledJigsawBlocks` : délègue au premier élément
    // (un seul mélange, comme Java).
    if let PoolElementKind::List(elements) = &element.kind {
        return match elements.first() {
            Some(sub) => element_shuffled_jigsaws(gen, sub, pos, rotation, rng),
            None => Vec::new(),
        };
    }
    let mut out = match &element.kind {
        PoolElementKind::Empty => Vec::new(),
        PoolElementKind::Single { location, .. } => {
            // Liste mémoïsée à ZERO (filtre palette, sans aléa), translatée
            // puis mélangée — même consommation d'aléa que Java.
            let base = gen
                .structures
                .pools
                .template_jigsaws(gen, location, rotation);
            base.iter()
                .map(|info| JigsawBlockInfo {
                    pos: (info.pos.0 + pos.0, info.pos.1 + pos.1, info.pos.2 + pos.2),
                    ..info.clone()
                })
                .collect()
        }
        // Traité plus haut (délégation sans re-mélange).
        PoolElementKind::List(_) => Vec::new(),
        // Jigsaw synthétique `FeaturePoolElement` (front DOWN, top SOUTH).
        PoolElementKind::Feature { .. } => vec![JigsawBlockInfo {
            pos,
            front: Dir::Down,
            top: Dir::South,
            name: Rc::from("minecraft:bottom"),
            target: Rc::from("minecraft:empty"),
            pool: Rc::from("minecraft:empty"),
            pool_short: Rc::from("empty"),
            joint: Rc::from("rollable"),
        }],
    };
    shuffle(&mut out, rng);
    out
}

fn jigsaw_info(
    x: i32,
    y: i32,
    z: i32,
    state: u16,
    nbt: Option<&super::super::nbt::Tag>,
) -> Option<JigsawBlockInfo> {
    let orientation = crate::world::block::property(state, "orientation")?;
    let front_and_top = FrontAndTop::parse(orientation)?;
    let nbt = nbt?;
    let pool: Rc<str> = Rc::from(nbt.string("pool").unwrap_or("minecraft:empty"));
    let pool_short: Rc<str> = Rc::from(pool.strip_prefix("minecraft:").unwrap_or(&pool));
    Some(JigsawBlockInfo {
        pos: (x, y, z),
        front: front_and_top.front,
        top: front_and_top.top,
        name: Rc::from(nbt.string("name").unwrap_or("")),
        target: Rc::from(nbt.string("target").unwrap_or("")),
        pool,
        pool_short,
        joint: Rc::from(nbt.string("joint").unwrap_or("")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::gen::value_providers::WorldGenContext;
    use serde_json::json;

    fn structure_json(start_height: serde_json::Value) -> serde_json::Value {
        json!({
            "type": "minecraft:jigsaw",
            "max_distance_from_center": 80,
            "size": 2,
            "start_height": start_height,
            "start_pool": "minecraft:village/plains/town_centers",
            "use_expansion_hack": false
        })
    }

    /// `start_height` : forme simplifiée `{"absolute": n}` du jeu de données
    /// **et** `HeightProvider` complet 1.20.1 (`constant`, `uniform`,
    /// `biased_to_bottom`, `very_biased_to_bottom`, `trapezoid`,
    /// `weighted_list`) sont parsés et échantillonnés avec
    /// `WorldGenerationContext`.
    #[test]
    fn jigsaw_start_height_parses_all_height_providers() {
        let ctx = WorldGenContext {
            min_y: -64,
            height: 384,
        };
        // Forme simplifiée du jeu de données.
        let cfg = JigsawConfig::parse(&structure_json(json!({"absolute": 33}))).unwrap();
        assert_eq!(cfg.start_height, 33);
        assert!(matches!(
            cfg.start_height_provider(),
            HeightProvider::Constant(Anchor::Absolute(33))
        ));
        let mut rng = Rng::legacy_seed(1);
        assert_eq!(cfg.start_height_provider().sample(&mut rng, &ctx), 33);

        // `constant` complet avec ancre absolue.
        let cfg = JigsawConfig::parse(&structure_json(json!({
            "type": "minecraft:constant",
            "value": {"absolute": -27}
        })))
        .unwrap();
        assert_eq!(cfg.start_height, -27);
        assert_eq!(cfg.start_height_provider().sample(&mut Rng::legacy_seed(1), &ctx), -27);

        // `constant` avec ancre relative (`above_bottom`).
        let cfg = JigsawConfig::parse(&structure_json(json!({
            "type": "minecraft:constant",
            "value": {"above_bottom": 8}
        })))
        .unwrap();
        assert_eq!(cfg.start_height, 0, "valeur de compatibilité");
        assert_eq!(cfg.start_height_provider().sample(&mut Rng::legacy_seed(1), &ctx), -56);
        // Le clone retrouve le provider via la table latérale.
        let clone = cfg.clone();
        assert_eq!(clone.start_height_provider().sample(&mut Rng::legacy_seed(1), &ctx), -56);

        let cases: Vec<(serde_json::Value, i32, i32, bool)> = vec![
            (
                json!({
                    "type": "minecraft:uniform",
                    "min_inclusive": {"absolute": 0},
                    "max_inclusive": {"absolute": 10}
                }),
                0,
                10,
                false,
            ),
            (
                json!({
                    "type": "minecraft:biased_to_bottom",
                    "min_inclusive": {"absolute": -10},
                    "max_inclusive": {"absolute": 20},
                    "inner": 2
                }),
                -10,
                20,
                false,
            ),
            (
                json!({
                    "type": "minecraft:very_biased_to_bottom",
                    "min_inclusive": {"absolute": 0},
                    "max_inclusive": {"absolute": 30},
                    "inner": 3
                }),
                0,
                30,
                false,
            ),
            (
                json!({
                    "type": "minecraft:trapezoid",
                    "min_inclusive": {"absolute": 5},
                    "max_inclusive": {"absolute": 25},
                    "plateau": 4
                }),
                5,
                25,
                false,
            ),
            (
                json!({
                    "type": "minecraft:weighted_list",
                    "distribution": [
                        {"data": {"type": "minecraft:constant", "value": {"absolute": 7}}, "weight": 1},
                        {"data": {"type": "minecraft:uniform", "min_inclusive": {"above_bottom": 0}, "max_inclusive": {"above_bottom": 4}}, "weight": 3}
                    ]
                }),
                -64,
                7,
                true,
            ),
        ];
        for (json, min, max, _multi) in cases {
            let cfg = JigsawConfig::parse(&structure_json(json)).expect("height provider");
            let mut a = Rng::legacy_seed(42);
            let mut b = Rng::legacy_seed(42);
            let provider = cfg.start_height_provider();
            for _ in 0..32 {
                let va = provider.sample(&mut a, &ctx);
                let vb = cfg.start_height_provider().sample(&mut b, &ctx);
                assert_eq!(va, vb, "déterministe");
                assert!(
                    (min..=max).contains(&va),
                    "échantillon {va} hors [{min}, {max}]"
                );
            }
        }
    }

    /// Les `element_type`/`processor_type` inconnus des pools/processor_list
    /// sont listés dans `unsupported` (diagnostic) ; un processeur inline
    /// inconnu l'est aussi.
    #[test]
    fn jigsaw_registry_records_unsupported_processors_and_elements() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pools_dir = dir.path().join("template_pool");
        let proc_dir = dir.path().join("processor_list");
        std::fs::create_dir_all(&pools_dir).unwrap();
        std::fs::create_dir_all(&proc_dir).unwrap();
        std::fs::write(
            proc_dir.join("bad_list.json"),
            r#"{"processors":[{"processor_type":"minecraft:unknown_list_processor"}]}"#,
        )
        .unwrap();
        std::fs::write(
            pools_dir.join("named.json"),
            json!({
                "fallback": "minecraft:empty",
                "elements": [{
                    "weight": 1,
                    "element": {
                        "element_type": "minecraft:single_pool_element",
                        "location": "minecraft:village/plains/town_centers/plains_fountain_01",
                        "processors": "minecraft:bad_list",
                        "projection": "rigid"
                    }
                }]
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            pools_dir.join("inline.json"),
            json!({
                "fallback": "minecraft:empty",
                "elements": [{
                    "weight": 1,
                    "element": {
                        "element_type": "minecraft:varre_pool_element"
                    }
                }]
            })
            .to_string(),
        )
        .unwrap();
        let registry = TemplatePoolRegistry::load(dir.path()).expect("registre pools");
        assert!(
            registry.unsupported.iter().any(|s| s == "processor:minecraft:unknown_list_processor"),
            "{:?}",
            registry.unsupported
        );
        assert!(
            registry.unsupported.iter().any(|s| s == "element_type:varre_pool_element"),
            "{:?}",
            registry.unsupported
        );
        assert_eq!(registry.pool_count(), 2);
    }
}
