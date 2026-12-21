// minecraft_data/advancements.rs - Advancements Vanilla 1.20.1 (client.jar).
//
// Charge `minecraft_data_json/advancements/**` (1271 JSON bruts extraits du
// jar, cf. `minecraft_data_json/advancements/README.md`) et construit :
//   - le registre `id -> AdvancementDef` (parent, display, criteria,
//     requirements, rewards, enfants) ;
//   - les 5 racines d'onglets (`story/root`, `adventure/root`,
//     `husbandry/root`, `nether/root`, `end/root`) — `recipes/root` n'a pas de
//     `display` et ne crée donc pas d'onglet, comme dans le jeu ;
//   - la résolution **icône -> texture** : `item/<nom>.png`, `block/<nom>.png`,
//     puis chaîne des modèles (`assets/minecraft/models/item/<nom>.json` et
//     parents : `layer0`, `all`, `side`, `side0`, `front`, `top`, `bottom`,
//     `particle`), avec une table d'alias documentée pour les icônes rendues
//     par un modèle `builtin/entity` (coffre, bannière, lit, crânes…).
//
// Le format Vanilla est lu tel quel (aucune normalisation) ; les champs
// inconnus (`sends_telemetry_event`, `nbt` des icônes…) sont ignorés. Un JSON
// illisible est ignoré (compté) sans panic ; `requirements` absent est calculé
// comme Vanilla (`RequirementsStrategy.AND` : un groupe par critère).
//
// Positions des nœuds : PAS dans les JSON — elles sont calculées par
// `crate::advancements::tree` (portage de `TreeNodePosition`), pas ici.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::access::lang;

/// Dossier des advancements extraits du client.jar.
pub const ADVANCEMENTS_DIR: &str = "./minecraft_data_json/advancements";
/// Racine des textures Vanilla (assets extraits).
const TEXTURES_DIR: &str = "./assets/minecraft/textures";
/// Racine des modèles Vanilla (résolution des icônes).
const MODELS_DIR: &str = "./assets/minecraft/models";

/// Ordre canonique des onglets (l'ordre Vanilla dépend de l'itération d'une
/// `HashMap` côté serveur : non spécifié — on fixe un ordre reproductible).
const TAB_ORDER: [&str; 5] = [
    "story/root",
    "adventure/root",
    "husbandry/root",
    "nether/root",
    "end/root",
];

/// `FrameType` (task/goal/challenge) — `FrameType.getTexture()` = offset u dans
/// `textures/gui/advancements/widgets.png` (0/26/52).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Task,
    Goal,
    Challenge,
}

impl Frame {
    /// `FrameType.byName` : inconnu → `task` (comportement Vanilla : lève une
    /// exception ; ici repli documenté sans panic).
    pub fn from_name(name: &str) -> Self {
        match name {
            "goal" => Frame::Goal,
            "challenge" => Frame::Challenge,
            _ => Frame::Task,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Frame::Task => "task",
            Frame::Goal => "goal",
            Frame::Challenge => "challenge",
        }
    }

    /// Offset u du cadre dans `widgets.png` (0 task / 26 challenge / 52 goal).
    pub fn texture_u(self) -> f32 {
        match self {
            Frame::Task => 0.0,
            Frame::Challenge => 26.0,
            Frame::Goal => 52.0,
        }
    }
}

/// Composant texte Vanilla minimal : littéral (`{"text": …}`) ou traduisible
/// (`{"translate": …}`, résolu via `language.json`/en_us, repli `fallback`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextComponent {
    Literal(String),
    Translatable {
        key: String,
        fallback: Option<String>,
    },
}

impl TextComponent {
    /// Texte affichable (jamais vide si la clé ou le repli existe).
    pub fn resolve(&self) -> String {
        match self {
            TextComponent::Literal(s) => s.clone(),
            TextComponent::Translatable { key, fallback } => {
                let t = lang(key);
                if !t.is_empty() {
                    t.to_string()
                } else if let Some(f) = fallback {
                    f.clone()
                } else {
                    key.clone()
                }
            }
        }
    }

    /// Clé de traduction si traduisible (sinon `None`).
    pub fn key(&self) -> Option<&str> {
        match self {
            TextComponent::Literal(_) => None,
            TextComponent::Translatable { key, .. } => Some(key),
        }
    }
}

/// `DisplayInfo` (titre, description, icône, cadre, fond, drapeaux).
#[derive(Debug, Clone)]
pub struct DisplayInfo {
    pub title: TextComponent,
    pub description: TextComponent,
    /// Item de l'icône, sans namespace (`grass_block`).
    pub icon_item: String,
    /// Texture résolue sans extension (`block/grass_block_side`) — `None` si
    /// aucun asset ne correspond (repli d'affichage géré par l'écran).
    pub icon_texture: Option<String>,
    pub frame: Frame,
    /// Fond d'onglet sans `minecraft:textures/` ni `.png`
    /// (`gui/advancements/backgrounds/stone`) — racines uniquement.
    pub background: Option<String>,
    pub show_toast: bool,
    pub announce_to_chat: bool,
    pub hidden: bool,
}

/// `AdvancementRewards` (xp, recettes, tables de butin, fonction).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rewards {
    pub experience: i32,
    pub recipes: Vec<String>,
    pub loot: Vec<String>,
    pub function: Option<String>,
}

/// Advancement résolu (id sans namespace : `story/mine_stone`).
#[derive(Debug, Clone)]
pub struct AdvancementDef {
    pub id: String,
    pub parent: Option<String>,
    pub display: Option<DisplayInfo>,
    /// Noms des critères, triés (ordre JSON non conservé par serde_json).
    pub criteria: Vec<String>,
    /// Groupes requis (`requirements`) ; absent ⇒ un groupe par critère.
    pub requirements: Vec<Vec<String>>,
    pub rewards: Rewards,
    /// Enfants directs, triés par id (ordre déterministe).
    pub children: Vec<String>,
}

/// Registre complet des advancements chargés.
pub struct AdvancementRegistry {
    by_id: HashMap<String, AdvancementDef>,
    /// Racines **avec display**, ordre canonique (`TAB_ORDER` puis id).
    tabs: Vec<String>,
    /// Toutes les racines (y compris `recipes/root`), triées.
    roots: Vec<String>,
}

impl AdvancementRegistry {
    pub fn get(&self, id: &str) -> Option<&AdvancementDef> {
        self.by_id.get(id)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Racines d'onglets (display), ordre canonique.
    pub fn tabs(&self) -> &[String] {
        &self.tabs
    }

    /// Toutes les racines, triées.
    pub fn roots(&self) -> &[String] {
        &self.roots
    }

    /// Itère les advancements (ordre indéterminé).
    pub fn iter(&self) -> impl Iterator<Item = &AdvancementDef> {
        self.by_id.values()
    }
}

static REGISTRY: OnceLock<AdvancementRegistry> = OnceLock::new();

/// Registre des advancements, chargé paresseusement (une fois).
pub fn advancement_registry() -> &'static AdvancementRegistry {
    REGISTRY.get_or_init(|| load_registry(Path::new(ADVANCEMENTS_DIR)))
}

/// Charge (ou retourne) le registre ; renvoie le nombre d'advancements.
pub fn init_advancements() -> usize {
    advancement_registry().len()
}

/// Nom de région atlas d'une texture (`block/stone` →
/// `minecraft_textures_block_stone`), convention de `render::atlas_dynamic`.
pub fn texture_atlas_name(texture: &str) -> String {
    format!("minecraft_textures_{}", texture.replace('/', "_"))
}

// ─────────────────────────── Structures JSON brutes ──────────────────────────

#[derive(Deserialize)]
struct RawAdvancement {
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    display: Option<RawDisplay>,
    #[serde(default)]
    criteria: HashMap<String, serde_json::Value>,
    #[serde(default)]
    requirements: Vec<Vec<String>>,
    #[serde(default)]
    rewards: Option<RawRewards>,
}

#[derive(Deserialize)]
struct RawDisplay {
    title: RawText,
    description: RawText,
    icon: RawIcon,
    #[serde(default)]
    frame: Option<String>,
    #[serde(default)]
    background: Option<String>,
    #[serde(default)]
    show_toast: Option<bool>,
    #[serde(default)]
    announce_to_chat: Option<bool>,
    #[serde(default)]
    hidden: Option<bool>,
}

/// Texte Vanilla : chaîne brute, `{"text": …}` ou `{"translate": …}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawText {
    Plain(String),
    Object {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        translate: Option<String>,
        #[serde(default)]
        fallback: Option<String>,
    },
}

#[derive(Deserialize)]
struct RawIcon {
    item: String,
}

#[derive(Deserialize)]
struct RawRewards {
    #[serde(default)]
    experience: i32,
    #[serde(default)]
    recipes: Vec<String>,
    #[serde(default)]
    loot: Vec<String>,
    #[serde(default)]
    function: Option<String>,
}

#[derive(Deserialize)]
struct RawModel {
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    textures: HashMap<String, String>,
}

// ─────────────────────────────── Chargement ──────────────────────────────────

fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_json(&path, out);
        } else if path.extension().map(|e| e == "json").unwrap_or(false) {
            out.push(path);
        }
    }
}

/// `story/root.json` → `story/root` (id sans namespace).
fn id_from_path(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.with_extension("").to_string_lossy().replace('\\', "/")
}

fn strip_ns(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Texte brut → composant.
fn to_text(raw: &RawText) -> TextComponent {
    match raw {
        RawText::Plain(s) => TextComponent::Literal(s.clone()),
        RawText::Object {
            text,
            translate,
            fallback,
        } => {
            if let Some(key) = translate {
                TextComponent::Translatable {
                    key: key.clone(),
                    fallback: fallback.clone(),
                }
            } else {
                TextComponent::Literal(
                    text.clone()
                        .or_else(|| fallback.clone())
                        .unwrap_or_default(),
                )
            }
        }
    }
}

fn into_def(id: String, raw: RawAdvancement) -> AdvancementDef {
    let mut criteria: Vec<String> = raw.criteria.keys().cloned().collect();
    criteria.sort();
    let requirements = if raw.requirements.is_empty() {
        // `RequirementsStrategy.AND` : un groupe par critère.
        criteria.iter().map(|c| vec![c.clone()]).collect()
    } else {
        raw.requirements
    };
    let display = raw.display.map(|d| {
        let bg = d
            .background
            .as_deref()
            .map(strip_ns)
            .map(|b| b.strip_prefix("textures/").unwrap_or(b).to_string())
            .map(|b| b.strip_suffix(".png").unwrap_or(&b).to_string());
        DisplayInfo {
            title: to_text(&d.title),
            description: to_text(&d.description),
            icon_item: strip_ns(&d.icon.item).to_string(),
            icon_texture: resolve_icon(&d.icon.item),
            frame: Frame::from_name(d.frame.as_deref().unwrap_or("task")),
            background: bg,
            show_toast: d.show_toast.unwrap_or(true),
            announce_to_chat: d.announce_to_chat.unwrap_or(true),
            hidden: d.hidden.unwrap_or(false),
        }
    });
    let rewards = raw
        .rewards
        .map(|r| Rewards {
            experience: r.experience,
            recipes: r.recipes.iter().map(|s| strip_ns(s).to_string()).collect(),
            loot: r.loot.iter().map(|s| strip_ns(s).to_string()).collect(),
            function: r.function.as_deref().map(|s| strip_ns(s).to_string()),
        })
        .unwrap_or_default();
    AdvancementDef {
        id,
        parent: raw.parent.as_deref().map(|p| strip_ns(p).to_string()),
        display,
        criteria,
        requirements,
        rewards,
        children: Vec::new(),
    }
}

fn load_registry(root: &Path) -> AdvancementRegistry {
    let mut files = Vec::new();
    collect_json(root, &mut files);
    files.sort();

    let mut by_id: HashMap<String, AdvancementDef> = HashMap::new();
    for path in &files {
        let Ok(data) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(raw) = serde_json::from_str::<RawAdvancement>(&data) else {
            continue;
        };
        let def = into_def(id_from_path(root, path), raw);
        by_id.insert(def.id.clone(), def);
    }

    // Enfants (triés pour un ordre déterministe, cf. README des données).
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for def in by_id.values() {
        if let Some(parent) = &def.parent {
            if by_id.contains_key(parent) {
                children
                    .entry(parent.clone())
                    .or_default()
                    .push(def.id.clone());
            }
        }
    }
    for (parent, mut kids) in children {
        kids.sort();
        if let Some(def) = by_id.get_mut(&parent) {
            def.children = kids;
        }
    }

    let mut roots: Vec<String> = by_id
        .values()
        .filter(|d| d.parent.is_none())
        .map(|d| d.id.clone())
        .collect();
    roots.sort();

    let mut tabs: Vec<String> = by_id
        .values()
        .filter(|d| d.parent.is_none() && d.display.is_some())
        .map(|d| d.id.clone())
        .collect();
    tabs.sort_by_key(|id| {
        let rank = TAB_ORDER
            .iter()
            .position(|t| t == id)
            .unwrap_or(TAB_ORDER.len());
        (rank, id.clone())
    });

    AdvancementRegistry { by_id, tabs, roots }
}

// ─────────────────────────── Résolution des icônes ───────────────────────────

/// Icônes rendues par un modèle `builtin/entity` (coffre, lit, bannière…) :
/// texture plate représentative choisie par le moteur (documenté) — le rendu
/// 3D des entités n'existe pas dans l'atlas GUI.
const ICON_ALIASES: [(&str, &str); 9] = [
    ("chest", "block/oak_planks"),
    ("trapped_chest", "block/oak_planks"),
    ("ender_chest", "block/obsidian"),
    ("white_banner", "block/white_wool"),
    ("red_bed", "block/red_wool"),
    ("shield", "block/dark_oak_planks"),
    ("dragon_head", "block/black_wool"),
    ("wither_skeleton_skull", "block/coal_block"),
    ("decorated_pot", "entity/decorated_pot/decorated_pot_side"),
];

fn texture_exists(texture: &str) -> bool {
    Path::new(TEXTURES_DIR)
        .join(format!("{texture}.png"))
        .is_file()
}

/// Textures des modèles d'un item, enfant → parents (première clé gagnante).
fn model_textures(item: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = format!("item/{item}");
    let mut seen = std::collections::HashSet::new();
    for _ in 0..32 {
        if !seen.insert(cur.clone()) {
            break;
        }
        let path = Path::new(MODELS_DIR).join(format!("{cur}.json"));
        let Ok(data) = std::fs::read_to_string(&path) else {
            break;
        };
        let Ok(model) = serde_json::from_str::<RawModel>(&data) else {
            break;
        };
        for (k, v) in model.textures {
            out.push((k, v));
        }
        match model.parent {
            Some(parent) if !parent.starts_with("builtin/") => {
                cur = strip_ns(&parent).to_string();
            }
            _ => break,
        }
    }
    out
}

/// Item d'icône → texture (sans extension), ou `None` si aucun asset.
pub fn resolve_icon(item: &str) -> Option<String> {
    let name = strip_ns(item);
    // 1. texture d'item directe, puis de bloc (items-blocs).
    for candidate in [format!("item/{name}"), format!("block/{name}")] {
        if texture_exists(&candidate) {
            return Some(candidate);
        }
    }
    // 2. alias documentés (modèles `builtin/entity`).
    for (alias, texture) in ICON_ALIASES {
        if alias == name && texture_exists(texture) {
            return Some(texture.to_string());
        }
    }
    // 3. chaîne de modèles : `layer0`, `all`, `side`… puis n'importe quelle clé.
    let textures = model_textures(name);
    const PREF: [&str; 8] = [
        "layer0", "all", "side", "side0", "front", "top", "bottom", "particle",
    ];
    for key in PREF {
        if let Some((_, value)) = textures.iter().find(|(k, _)| k == key) {
            let tex = strip_ns(value);
            if !tex.starts_with('#') && texture_exists(tex) {
                return Some(tex.to_string());
            }
        }
    }
    let mut remaining: Vec<&String> = textures
        .iter()
        .map(|(_, v)| v)
        .filter(|v| !v.starts_with('#'))
        .collect();
    remaining.sort();
    remaining
        .into_iter()
        .map(|v| strip_ns(v))
        .find(|t| texture_exists(t))
        .map(|t| t.to_string())
}

// ──────────────────────────────── Tests ─────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> &'static AdvancementRegistry {
        advancement_registry()
    }

    /// Le vrai jeu se charge : 1271 advancements, 5 onglets, > 0 par onglet.
    #[test]
    fn registre_vanilla_complet() {
        let r = reg();
        assert_eq!(r.len(), 1271, "1271 JSON extraits du client.jar");
        assert_eq!(r.tabs().len(), 5);
        for id in TAB_ORDER {
            assert!(r.tabs().iter().any(|t| t == id), "racine absente: {id}");
            assert!(
                r.get(id).and_then(|d| d.display.as_ref()).is_some(),
                "racine sans display: {id}"
            );
        }
        // `recipes/root` est une racine sans display → pas d'onglet.
        assert!(r.roots().iter().any(|t| t == "recipes/root"));
        assert!(!r.tabs().iter().any(|t| t == "recipes/root"));
    }

    #[test]
    fn compte_par_onglet() {
        let r = reg();
        // Fichiers du jar : story 16, adventure 35, husbandry 26, nether 24, end 9.
        let expected = [
            ("story/root", 16),
            ("adventure/root", 35),
            ("husbandry/root", 26),
            ("nether/root", 24),
            ("end/root", 9),
        ];
        for (root, n) in expected {
            let count = r
                .iter()
                .filter(|d| d.display.is_some() && under_root(r, &d.id, root))
                .count();
            assert_eq!(count, n, "nombre d'advancements de {root}");
        }
    }

    fn under_root(r: &AdvancementRegistry, id: &str, root: &str) -> bool {
        let mut cur = id;
        loop {
            if cur == root {
                return true;
            }
            match r.get(cur).and_then(|d| d.parent.as_deref()) {
                Some(p) => cur = p,
                None => return false,
            }
        }
    }

    /// Critères/requirements/rewards lus comme Vanilla.
    #[test]
    fn criteres_et_rewards() {
        let r = reg();
        let stone = r.get("story/mine_stone").expect("story/mine_stone");
        assert_eq!(stone.criteria, vec!["get_stone"]);
        assert_eq!(stone.requirements, vec![vec!["get_stone"]]);
        assert_eq!(stone.parent.as_deref(), Some("story/root"));
        assert_eq!(stone.display.as_ref().unwrap().frame, Frame::Task);
        assert_eq!(stone.display.as_ref().unwrap().icon_item, "wooden_pickaxe");

        // Racine : fond + show_toast=false (comme le JSON).
        let root = r.get("story/root").unwrap().display.as_ref().unwrap();
        assert_eq!(
            root.background.as_deref(),
            Some("gui/advancements/backgrounds/stone")
        );
        assert!(!root.show_toast);
        assert_eq!(root.frame.name(), "task");

        // Frame challenge (`end/levitate`) + rewards xp.
        let levitate = r.get("end/levitate").unwrap();
        assert_eq!(levitate.display.as_ref().unwrap().frame, Frame::Challenge);
        assert_eq!(levitate.display.as_ref().unwrap().frame.name(), "challenge");
        // `end/kill_dragon` est une tâche (vérifié dans le JSON).
        let dragon = r.get("end/kill_dragon").unwrap();
        assert_eq!(dragon.display.as_ref().unwrap().frame, Frame::Task);

        // Rewards : xp (ex. `husbandry/bred_all_animals` = 100) et recettes.
        let bred = r
            .get("husbandry/bred_all_animals")
            .expect("bred_all_animals");
        assert_eq!(bred.rewards.experience, 100);
        assert_eq!(bred.rewards.loot, Vec::<String>::new());
        let recipe = r
            .get("recipes/decorations/pink_bed")
            .expect("recipes/decorations/pink_bed");
        assert!(
            recipe.display.is_none(),
            "advancement de recette sans display"
        );
        assert_eq!(
            recipe.rewards.recipes,
            vec!["pink_bed".to_string()],
            "namespace retiré comme le reste du moteur"
        );
    }

    /// Toutes les icônes des onglets sont résolues vers un asset existant.
    #[test]
    fn icones_resolues() {
        let r = reg();
        let mut missing = Vec::new();
        for def in r.iter() {
            if let Some(d) = &def.display {
                match &d.icon_texture {
                    Some(tex) if texture_exists(tex) => {}
                    other => missing.push((def.id.clone(), other.clone())),
                }
            }
        }
        assert!(missing.is_empty(), "icônes non résolues: {missing:?}");
    }

    /// Résolution directe : item, bloc, alias, chaîne de modèles.
    #[test]
    fn resolution_icone_par_cas() {
        assert_eq!(
            resolve_icon("minecraft:diamond").as_deref(),
            Some("item/diamond")
        );
        assert_eq!(
            resolve_icon("minecraft:stone").as_deref(),
            Some("block/stone")
        );
        assert_eq!(
            resolve_icon("minecraft:grass_block").as_deref(),
            Some("block/grass_block_side")
        );
        assert_eq!(
            resolve_icon("minecraft:crossbow").as_deref(),
            Some("item/crossbow_standby")
        );
        assert_eq!(
            resolve_icon("minecraft:red_bed").as_deref(),
            Some("block/red_wool")
        );
        assert_eq!(resolve_icon("minecraft:inconnu_total").as_deref(), None);
    }

    #[test]
    fn texte_resolu() {
        assert!(crate::minecraft_data::init(), "données Prismarine absentes");
        let t = TextComponent::Translatable {
            key: "advancements.story.root.title".to_string(),
            fallback: None,
        };
        assert_eq!(t.resolve(), "Minecraft");
        let lit = TextComponent::Literal("Custom".to_string());
        assert_eq!(lit.resolve(), "Custom");
        assert_eq!(lit.key(), None);
        // Repli si la clé est absente de la langue.
        let miss = TextComponent::Translatable {
            key: "advancements.inconnu.title".to_string(),
            fallback: Some("Repli".to_string()),
        };
        assert_eq!(miss.resolve(), "Repli");
    }

    #[test]
    fn nom_region_atlas() {
        assert_eq!(
            texture_atlas_name("gui/advancements/backgrounds/stone"),
            "minecraft_textures_gui_advancements_backgrounds_stone"
        );
        assert_eq!(
            texture_atlas_name("item/diamond"),
            "minecraft_textures_item_diamond"
        );
    }
}
