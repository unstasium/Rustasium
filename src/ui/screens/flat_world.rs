// ui/screens/flat_world.rs — Écrans de personnalisation **superflat** :
//   · `CreateFlatWorldScreen`  (client/gui/screens/CreateFlatWorldScreen.java)
//   · `PresetFlatWorldScreen`  (client/gui/screens/PresetFlatWorldScreen.java)
// et modèle de configuration `FlatLevelGeneratorSettings` / `FlatLayerInfo`
// (world/level/levelgen/flat/) au format JSON Vanilla 1.20.1 :
//   `{structure_overrides?, layers:[{height,block}], lakes, features, biome}`.
//
// Géométrie Vanilla (unités GUI, `width`/`height` = gw/gh, `scale` px/GUI) :
//   CreateFlatWorldScreen
//     · titre             : (width/2, 8) centré, blanc
//     · colonnes          : « Layer Material » à (width/2 − 108, 32) ;
//                           « Height » aligné à droite sur width/2 + 107, y 32
//     · liste             : `ObjectSelectionList(width, height, 43, height−60, 24)`,
//                           largeur de rangée 220, barre à `width − 70`
//     · lignes            : couches affichées **de haut en bas** (dernière
//                           couche de `layers` en premier), icône d'item dans un
//                           slot 18×18 `stats_icons.png` à (rowLeft+1, rowTop+1),
//                           item 16×16 à +2/+2, nom à (rowLeft+23, rowTop+3),
//                           hauteur alignée à droite sur rowLeft+215, y+3
//     · Remove Layer      : (width/2 − 155, height − 52, 150, 20) — grisé sans
//                           sélection ; retire la couche sélectionnée
//     · Presets           : (width/2 + 5,   height − 52, 150, 20)
//     · Done / Cancel     : (width/2 − 155 / width/2 + 5, height − 28, 150, 20)
//   PresetFlatWorldScreen
//     · titre             : (width/2, 8) centré
//     · label partage     : (50, 30) couleur 10526880 (0xA0A0A0)
//     · EditBox export    : (50, 40, width − 100, 20), max 1230 caractères,
//                           valeur initiale `save(parent.settings())`
//     · label liste       : (50, 70) couleur 10526880
//     · liste             : `ObjectSelectionList(width, height, 80, height−37, 24)`
//     · Use Preset / Cancel : (width/2 − 155 / +5, height − 28, 150, 20)
//     · Use Preset actif si une entrée est sélectionnée **ou** si la longueur
//       de l'export > 1 (`updateButtonValidity`)
//   Presets Vanilla : ordre de `FlatLevelGeneratorPresets` / tag `visible`
//   (classic_flat, tunnelers_dream, water_world, overworld, snowy_kingdom,
//   bottomless_pit, desert, redstone_ready, the_void).
//
// Chaîne de format (`save` / `fromString`) :
//   `couche,couche,…;biome` avec `FlatLayerInfo.toString()` =
//   `(height != 1 ? "height*" : "") + "minecraft:<bloc>"` (les hauteurs sont
//   empilées depuis `min_y` = −64 ; la somme est bornée à `DimensionType.Y_SIZE`
//   = 384 ; une chaîne invalide retombe sur `FlatLevelGeneratorSettings.getDefault`).
//
// Écarts documentés :
//   · le rendu du fond de liste reprend `draw_list_area` du projet (dirt 0.125
//     + séparateurs) au lieu du blit tuilé Vanilla — même géométrie et teinte ;
//   · l'EditBox d'export ne défile pas horizontalement (pas de scissor/curseur
//     mobile dans le helper `draw_edit_box_styled` du projet).

use std::sync::OnceLock;

use serde::{Deserialize, Deserializer, Serialize};

use crate::inventory::ItemStack;
use crate::render::gui::GuiRenderer;
use crate::ui::screens::select_world::draw_edit_box_styled;
use crate::ui::{draw_button_labeled, draw_dirt_background, draw_list_area, hit, lang_or, WHITE};

/// `DimensionType.Y_SIZE` (1.20.1 : hauteur totale −64..319).
pub const Y_SIZE: u32 = 384;
/// Biome par défaut (`Biomes.PLAINS`).
pub const DEFAULT_BIOME: &str = "minecraft:plains";
/// Matière par défaut d'une couche sans bloc (`Blocks.AIR`).
const DEFAULT_BLOCK: &str = "minecraft:air";

/// `FlatLayerInfo` (1.20.1) : une couche et son épaisseur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlatLayerInfo {
    pub height: u32,
    #[serde(default = "default_block")]
    pub block: String,
}

fn default_block() -> String {
    DEFAULT_BLOCK.to_string()
}

fn default_biome() -> String {
    DEFAULT_BIOME.to_string()
}

impl FlatLayerInfo {
    pub fn new(height: u32, block: &str) -> Self {
        Self {
            height: height.min(Y_SIZE),
            block: normalize_resource_location(block)
                .unwrap_or_else(|| DEFAULT_BLOCK.to_string()),
        }
    }

    /// `FlatLayerInfo.toString()` : `"2*minecraft:dirt"`, `"minecraft:bedrock"`.
    pub fn to_java_string(&self) -> String {
        let block = normalize_resource_location(&self.block)
            .unwrap_or_else(|| self.block.clone());
        if self.height != 1 {
            format!("{}*{}", self.height, block)
        } else {
            block
        }
    }
}

/// `FlatLevelGeneratorSettings` (format JSON du codec Vanilla).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlatGeneratorSettings {
    /// `Optional<HolderSet<StructureSet>>` : `None` = tous les structure sets.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_overrides"
    )]
    pub structure_overrides: Option<Vec<String>>,
    /// Couches **de bas en haut** (depuis `min_y`), comme `layers` Vanilla.
    pub layers: Vec<FlatLayerInfo>,
    #[serde(default)]
    pub lakes: bool,
    #[serde(default)]
    pub features: bool,
    #[serde(default = "default_biome")]
    pub biome: String,
}

impl Default for FlatGeneratorSettings {
    fn default() -> Self {
        default_flat_settings()
    }
}

impl FlatGeneratorSettings {
    /// `withBiomeAndLayers` : nouvelles couches + biome, mêmes overrides/lacs/
    /// décoration que `self`.
    pub fn with_biome_and_layers(
        &self,
        layers: Vec<FlatLayerInfo>,
        biome: String,
    ) -> FlatGeneratorSettings {
        FlatGeneratorSettings {
            structure_overrides: self.structure_overrides.clone(),
            layers,
            lakes: self.lakes,
            features: self.features,
            biome: normalize_resource_location(&biome)
                .unwrap_or_else(|| DEFAULT_BIOME.to_string()),
        }
    }

    /// Somme des hauteurs (bornée à `Y_SIZE` par le parseur).
    pub fn total_height(&self) -> u32 {
        self.layers.iter().map(|l| l.height).sum()
    }

    /// Développe les couches en IDs de blocs Prismarine empilés depuis
    /// `min_y` (index 0), longueur bornée à [`Y_SIZE`] — format attendu par
    /// `world::world::fill_flat_chunk_layers` (`FlatLevelSource.fillFromNoise`).
    /// Un bloc inconnu (données absentes) retombe sur `air` (0).
    pub fn expanded_block_ids(&self) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::new();
        for layer in &self.layers {
            let id = block_id(&layer.block).unwrap_or(0);
            let remaining = (Y_SIZE as usize).saturating_sub(out.len());
            let count = (layer.height as usize).min(remaining);
            out.extend(std::iter::repeat(id).take(count));
            if out.len() >= Y_SIZE as usize {
                break;
            }
        }
        out
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrManyStrings {
    One(String),
    Many(Vec<String>),
}

fn deserialize_overrides<'de, D>(deserializer: D) -> Result<Option<Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<OneOrManyStrings>::deserialize(deserializer)?;
    Ok(value.map(|v| match v {
        OneOrManyStrings::One(s) => vec![s],
        OneOrManyStrings::Many(list) => list,
    }))
}

/// `FlatLevelGeneratorSettings.getDefault` : bedrock 1, dirt 2, grass_block 1,
/// biome plains, structure overrides strongholds + villages.
pub fn default_flat_settings() -> FlatGeneratorSettings {
    FlatGeneratorSettings {
        structure_overrides: Some(vec![
            "minecraft:strongholds".to_string(),
            "minecraft:villages".to_string(),
        ]),
        layers: vec![
            FlatLayerInfo::new(1, "minecraft:bedrock"),
            FlatLayerInfo::new(2, "minecraft:dirt"),
            FlatLayerInfo::new(1, "minecraft:grass_block"),
        ],
        lakes: false,
        features: false,
        biome: DEFAULT_BIOME.to_string(),
    }
}

/// `ResourceLocation` (1.20.1) : namespace par défaut `minecraft`, chemin
/// `[a-z0-9/._-]`, namespace `[a-z0-9._-]`. `None` si invalide.
pub fn normalize_resource_location(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    let (ns, path) = match s.split_once(':') {
        Some((ns, path)) => (ns, path),
        None => ("minecraft", s),
    };
    if ns.is_empty() || path.is_empty() || path.contains(':') {
        return None;
    }
    let ok_ns = ns
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'));
    let ok_path = path.chars().all(|c| {
        c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || matches!(c, '_' | '.' | '-' | '/')
    });
    if !ok_ns || !ok_path {
        return None;
    }
    Some(format!("{ns}:{path}"))
}

/// Nom court d'un bloc/objet à partir de sa clé de registre.
pub fn strip_minecraft(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

/// Repli minimal (données Prismarine absentes) pour les blocs des presets.
fn fallback_known_block(name: &str) -> bool {
    matches!(
        name,
        "air"
            | "bedrock"
            | "cobblestone"
            | "deepslate"
            | "dirt"
            | "grass_block"
            | "gravel"
            | "lava"
            | "sand"
            | "sandstone"
            | "snow"
            | "stone"
            | "water"
            | "barrier"
    )
}

/// Le bloc existe-t-il dans le registre (namespace `minecraft` uniquement) ?
pub fn is_known_block(canonical: &str) -> bool {
    let Some(rest) = canonical.strip_prefix("minecraft:") else {
        return false;
    };
    if crate::minecraft_data::block_count() > 0 {
        crate::minecraft_data::id_by_name(rest).is_some()
    } else {
        fallback_known_block(rest)
    }
}

/// Id Prismarine d'un bloc (nom court ou `minecraft:<nom>`).
pub fn block_id(block: &str) -> Option<u16> {
    let canonical = normalize_resource_location(block)?;
    let rest = canonical.strip_prefix("minecraft:")?;
    crate::minecraft_data::id_by_name(rest)
}

/// Convertit une chaîne de couches (`"minecraft:bedrock,2*minecraft:dirt"`)
/// en `Vec<FlatLayerInfo>`. Vide si une couche est invalide
/// (`getLayersInfoFromString`).
pub fn layers_from_string(value: &str) -> Vec<FlatLayerInfo> {
    let mut out = Vec::new();
    let mut current_height: u32 = 0;
    for part in value.split(',') {
        let (height_i64, block_str) = match part.split_once('*') {
            Some((h, b)) => match h.parse::<i32>() {
                Ok(v) => ((v.max(0)) as i64, b),
                Err(_) => {
                    eprintln!("[FLAT] hauteur invalide dans la chaîne superflat : {part}");
                    return Vec::new();
                }
            },
            None => (1i64, part),
        };
        let Some(canonical) = normalize_resource_location(block_str) else {
            eprintln!("[FLAT] bloc invalide dans la chaîne superflat : {block_str}");
            return Vec::new();
        };
        if !is_known_block(&canonical) {
            eprintln!("[FLAT] bloc inconnu dans la chaîne superflat : {canonical}");
            return Vec::new();
        }
        let end = (current_height as i64 + height_i64).min(Y_SIZE as i64);
        let layer_height = (end - current_height as i64).max(0) as u32;
        out.push(FlatLayerInfo {
            height: layer_height,
            block: canonical,
        });
        current_height = current_height.saturating_add(layer_height);
    }
    out
}

/// `PresetFlatWorldScreen.fromString` : couches + biome (`;biome` optionnel),
/// avec repli `getDefault` si les couches sont invalides. Le biome inconnu
/// retombe sur plains ; les overrides/lacs/décoration viennent de `base`.
pub fn parse_flat_string(value: &str, base: &FlatGeneratorSettings) -> FlatGeneratorSettings {
    let mut parts = value.split(';');
    let Some(first) = parts.next() else {
        return default_flat_settings();
    };
    let layers = layers_from_string(first);
    if layers.is_empty() {
        return default_flat_settings();
    }
    let mut biome = DEFAULT_BIOME.to_string();
    if let Some(raw_biome) = parts.next() {
        match normalize_resource_location(raw_biome) {
            Some(key) if is_known_biome(&key) => biome = key,
            Some(key) => eprintln!("[FLAT] biome invalide : {key}"),
            None => eprintln!("[FLAT] biome invalide : {raw_biome}"),
        }
    }
    base.with_biome_and_layers(layers, biome)
}

/// `PresetFlatWorldScreen.save` : `couches;biome`.
pub fn save_flat_string(settings: &FlatGeneratorSettings) -> String {
    let mut out = String::new();
    for (i, layer) in settings.layers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&layer.to_java_string());
    }
    out.push(';');
    out.push_str(
        &normalize_resource_location(&settings.biome)
            .unwrap_or_else(|| DEFAULT_BIOME.to_string()),
    );
    out
}

// ─────────────────────────────── Biomes ─────────────────────────────────────

/// Liste des clés de biomes du registre `worldgen/biome/*.json` (64 en 1.20.1).
pub fn all_biome_keys() -> &'static [String] {
    static KEYS: OnceLock<Vec<String>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut keys: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir("./minecraft_data_json/worldgen/worldgen/biome") {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    keys.push(format!("minecraft:{stem}"));
                }
            }
        }
        if keys.is_empty() {
            if let Ok(text) =
                std::fs::read_to_string("./minecraft_data_json/data/pc/1.20/biomes.json")
            {
                if let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&text) {
                    for item in list {
                        if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                            keys.push(format!("minecraft:{name}"));
                        }
                    }
                }
            }
        }
        if keys.is_empty() {
            keys.push(DEFAULT_BIOME.to_string());
        }
        keys.sort();
        keys
    })
}

/// Le biome (`minecraft:<nom>`) existe-t-il dans le registre ?
pub fn is_known_biome(canonical: &str) -> bool {
    all_biome_keys().iter().any(|k| k == canonical)
}

// ─────────────────────────── Presets Vanilla ────────────────────────────────

/// Clés des presets visibles, dans l'ordre de `FlatLevelGeneratorPresets` /
/// du tag `flat_level_generator_preset/visible` 1.20.1.
pub const PRESET_IDS: [&str; 9] = [
    "classic_flat",
    "tunnelers_dream",
    "water_world",
    "overworld",
    "snowy_kingdom",
    "bottomless_pit",
    "desert",
    "redstone_ready",
    "the_void",
];

/// Replis des libellés si `language.json` est absent.
pub fn preset_name_fallback(id: &str) -> &'static str {
    match id {
        "classic_flat" => "Classic Flat",
        "tunnelers_dream" => "Tunnelers' Dream",
        "water_world" => "Water World",
        "overworld" => "Overworld",
        "snowy_kingdom" => "Snowy Kingdom",
        "bottomless_pit" => "Bottomless Pit",
        "desert" => "Desert",
        "redstone_ready" => "Redstone Ready",
        "the_void" => "The Void",
        _ => "???",
    }
}

/// Un preset superflat (`FlatLevelGeneratorPreset`).
#[derive(Clone, Debug)]
pub struct FlatPreset {
    pub id: &'static str,
    /// Item d'affichage (`display` du JSON, sans namespace).
    pub display_item: String,
    pub settings: FlatGeneratorSettings,
}

impl FlatPreset {
    /// `flat_world_preset.minecraft.<id>` (UNKNOWN_PRESET sinon).
    pub fn name(&self) -> String {
        lang_or(
            &format!("flat_world_preset.minecraft.{}", self.id),
            preset_name_fallback(self.id),
        )
    }
}

#[derive(Deserialize)]
struct RawFlatPreset {
    display: String,
    settings: FlatGeneratorSettings,
}

fn load_preset_file(id: &str) -> Option<(String, FlatGeneratorSettings)> {
    let path = format!(
        "./minecraft_data_json/worldgen/worldgen/flat_level_generator_preset/{id}.json"
    );
    let text = std::fs::read_to_string(path).ok()?;
    let raw: RawFlatPreset = serde_json::from_str(&text).ok()?;
    Some((strip_minecraft(&raw.display).to_string(), raw.settings))
}

fn layer(height: u32, block: &str) -> FlatLayerInfo {
    FlatLayerInfo::new(height, block)
}

/// Repli exact de `FlatLevelGeneratorPresets.bootstrap` (si les JSON sont
/// absents). L'ordre des couches est celui des JSON (bas → haut).
fn fallback_preset(id: &str) -> FlatPreset {
    let overrides = |list: &[&str]| Some(list.iter().map(|s| s.to_string()).collect());
    let (display_item, biome, features, lakes, layers, structures) = match id {
        "tunnelers_dream" => (
            "stone",
            "minecraft:windswept_hills",
            true,
            false,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(230, "minecraft:stone"),
                layer(5, "minecraft:dirt"),
                layer(1, "minecraft:grass_block"),
            ],
            vec!["minecraft:mineshafts", "minecraft:strongholds"],
        ),
        "water_world" => (
            "water_bucket",
            "minecraft:deep_ocean",
            false,
            false,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(64, "minecraft:deepslate"),
                layer(5, "minecraft:stone"),
                layer(5, "minecraft:dirt"),
                layer(5, "minecraft:gravel"),
                layer(90, "minecraft:water"),
            ],
            vec![
                "minecraft:ocean_ruins",
                "minecraft:shipwrecks",
                "minecraft:ocean_monuments",
            ],
        ),
        "overworld" => (
            "grass",
            "minecraft:plains",
            true,
            true,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(59, "minecraft:stone"),
                layer(3, "minecraft:dirt"),
                layer(1, "minecraft:grass_block"),
            ],
            vec![
                "minecraft:villages",
                "minecraft:mineshafts",
                "minecraft:pillager_outposts",
                "minecraft:ruined_portals",
                "minecraft:strongholds",
            ],
        ),
        "snowy_kingdom" => (
            "snow",
            "minecraft:snowy_plains",
            false,
            false,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(59, "minecraft:stone"),
                layer(3, "minecraft:dirt"),
                layer(1, "minecraft:grass_block"),
                layer(1, "minecraft:snow"),
            ],
            vec!["minecraft:villages", "minecraft:igloos"],
        ),
        "bottomless_pit" => (
            "feather",
            "minecraft:plains",
            false,
            false,
            vec![
                layer(2, "minecraft:cobblestone"),
                layer(3, "minecraft:dirt"),
                layer(1, "minecraft:grass_block"),
            ],
            vec!["minecraft:villages"],
        ),
        "desert" => (
            "sand",
            "minecraft:desert",
            true,
            false,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(3, "minecraft:stone"),
                layer(52, "minecraft:sandstone"),
                layer(8, "minecraft:sand"),
            ],
            vec![
                "minecraft:villages",
                "minecraft:desert_pyramids",
                "minecraft:mineshafts",
                "minecraft:strongholds",
            ],
        ),
        "redstone_ready" => (
            "redstone",
            "minecraft:desert",
            false,
            false,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(3, "minecraft:stone"),
                layer(116, "minecraft:sandstone"),
            ],
            vec![],
        ),
        "the_void" => (
            "barrier",
            "minecraft:the_void",
            true,
            false,
            vec![layer(1, "minecraft:air")],
            vec![],
        ),
        _ => (
            "grass_block",
            "minecraft:plains",
            false,
            false,
            vec![
                layer(1, "minecraft:bedrock"),
                layer(2, "minecraft:dirt"),
                layer(1, "minecraft:grass_block"),
            ],
            vec!["minecraft:villages"],
        ),
    };
    FlatPreset {
        id: PRESET_IDS.iter().copied().find(|p| *p == id).unwrap_or("classic_flat"),
        display_item: display_item.to_string(),
        settings: FlatGeneratorSettings {
            structure_overrides: overrides(&structures),
            layers,
            lakes,
            features,
            biome: biome.to_string(),
        },
    }
}

/// Presets superflat visibles (ordre Vanilla, chargés depuis les JSON 1.20.1).
pub fn flat_presets() -> &'static [FlatPreset] {
    static PRESETS: OnceLock<Vec<FlatPreset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        PRESET_IDS
            .iter()
            .map(|id| match load_preset_file(id) {
                Some((display_item, settings)) => FlatPreset {
                    id,
                    display_item,
                    settings,
                },
                None => fallback_preset(id),
            })
            .collect()
    })
}

/// Item d'affichage d'une couche/entrée (`getDisplayItem` de
/// `CreateFlatWorldScreen`) : item du bloc, seau d'eau/lave pour les fluides,
/// `None` (pile vide) pour l'air. Renvoie aussi le nom d'affichage
/// (`ItemStack.getHoverName`).
pub fn layer_display(block: &str) -> (Option<u16>, String) {
    let canonical = normalize_resource_location(block).unwrap_or_else(|| block.into());
    let short = strip_minecraft(&canonical);
    let mut item_id: Option<u16> = None;
    if let Some(id) = block_id(block) {
        if let Some(item) = crate::minecraft_data::item_for_block(id) {
            item_id = Some(item);
        }
    }
    match short {
        "water" => item_id = crate::minecraft_data::item_id_by_name("water_bucket").map(|i| i as u16),
        "lava" => item_id = crate::minecraft_data::item_id_by_name("lava_bucket").map(|i| i as u16),
        "air" => item_id = None,
        _ => {}
    }
    if item_id.is_none() && short != "air" {
        // Repli si le registre d'items n'est pas chargé : bloc → item homonyme.
        if let Some(id) = crate::minecraft_data::item_id_by_name(short) {
            item_id = Some(id as u16);
        }
    }
    if item_id == Some(0) {
        item_id = None;
    }
    let name = match item_id {
        Some(id) => crate::minecraft_data::item_display_name(id),
        None => {
            let key = format!("item.minecraft.{short}");
            let translated = crate::minecraft_data::lang(&key);
            if !translated.is_empty() {
                translated.to_string()
            } else if short == "air" {
                "Air".to_string()
            } else {
                // Repli lisible sans données.
                short
                    .split('_')
                    .map(|w| {
                        let mut c = w.chars();
                        match c.next() {
                            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
    };
    (item_id, name)
}

/// Item d'affichage d'un preset (`FlatLevelGeneratorPreset.displayItem`).
pub fn preset_display_item(display_item: &str) -> Option<u16> {
    let short = strip_minecraft(display_item);
    crate::minecraft_data::item_id_by_name(short)
        .map(|id| id as u16)
        .filter(|id| *id != 0)
}

/// Libellé de hauteur d'une ligne (`createWorld.customize.flat.layer[.top|.bottom]`).
pub fn layer_height_label(row: usize, count: usize, height: u32) -> String {
    let key = if row == 0 {
        ("createWorld.customize.flat.layer.top", "Top - %s")
    } else if row + 1 == count {
        ("createWorld.customize.flat.layer.bottom", "Bottom - %s")
    } else {
        ("createWorld.customize.flat.layer", "%s")
    };
    lang_or(key.0, key.1).replace("%s", &height.to_string())
}

// ───────────────────────────── Géométrie liste ──────────────────────────────

/// `AbstractSelectionList.getRowTop(i)` (ItemHeight paramétrable).
pub fn row_top(y0: f32, row: usize, scroll: f64, item_height: f32) -> f32 {
    y0 + 4.0 - (scroll as i32) as f32 + row as f32 * item_height
}

/// `AbstractSelectionList.getRowLeft()` (largeur de rangée 220 par défaut).
pub fn default_row_left(gw: f32) -> f32 {
    ((gw as i32) / 2 - 220 / 2 + 2) as f32
}

/// `AbstractSelectionList.getMaxScroll()`.
pub fn list_max_scroll(count: usize, y0: f32, y1: f32, item_height: f32) -> f64 {
    (count as f32 * item_height - ((y1 - y0) - 4.0)).max(0.0) as f64
}

/// `AbstractSelectionList.getEntryAtPosition` : index de la ligne sous
/// `(mx, my)` pixels, avec les bornes `y0..y1` de la liste.
#[allow(clippy::too_many_arguments)]
pub fn list_row_at(
    mx: f32,
    my: f32,
    scale: f32,
    gw: f32,
    y0: f32,
    y1: f32,
    scroll: f64,
    item_height: f32,
    count: usize,
    row_width: f32,
    scrollbar_x: f32,
) -> Option<usize> {
    let x = mx / scale;
    let y = my / scale;
    if y < y0 || y > y1 || x < 0.0 || x > gw || x >= scrollbar_x {
        return None;
    }
    let half = (row_width as i32) / 2;
    let j = (gw as i32) / 2;
    let k = j - half;
    let l = j + half;
    if x < k as f32 || x > l as f32 {
        return None;
    }
    let i1 = (y - y0).floor() as i32 + scroll as i32 - 4;
    if i1 < 0 {
        return None;
    }
    let row = i1 / item_height as i32;
    if row < 0 || row as usize >= count {
        return None;
    }
    Some(row as usize)
}

/// Rectangle de sélection d'une ligne (`renderSelection`), en unités GUI.
fn selection_rect(gw: f32, row_y: f32, row_width: f32, content_height: f32) -> [f32; 4] {
    let w = gw as i32;
    let left = (w - row_width as i32) / 2;
    let right = (w + row_width as i32) / 2;
    [
        left as f32,
        row_y - 2.0,
        (right - left) as f32,
        content_height + 4.0,
    ]
}

// ─────────────────────────── CreateFlatWorldScreen ──────────────────────────

/// Layout de `CreateFlatWorldScreen`.
pub struct FlatWorldLayout {
    pub title_y: f32,
    pub column_type: [f32; 2],
    pub column_height: [f32; 2],
    pub list: [f32; 4],
    pub y0: f32,
    pub y1: f32,
    pub remove: [f32; 4],
    pub presets: [f32; 4],
    pub done: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn flat_world_layout(gw: f32, gh: f32, scale: f32) -> FlatWorldLayout {
    let width = gw as i32;
    let height = gh as i32;
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    let y0 = 43.0;
    let y1 = gh - 60.0;
    let i = width / 2 - 92 - 16;
    FlatWorldLayout {
        title_y: 8.0 * scale,
        column_type: [i as f32 * scale, 32.0 * scale],
        column_height: [(i + 2 + 213) as f32 * scale, 32.0 * scale],
        list: [0.0, y0 * scale, gw * scale, (y1 - y0) * scale],
        y0,
        y1,
        remove: r((width / 2) as f32 - 155.0, height as f32 - 52.0, 150.0, 20.0),
        presets: r((width / 2) as f32 + 5.0, height as f32 - 52.0, 150.0, 20.0),
        done: r((width / 2) as f32 - 155.0, height as f32 - 28.0, 150.0, 20.0),
        cancel: r((width / 2) as f32 + 5.0, height as f32 - 28.0, 150.0, 20.0),
    }
}

/// État de `CreateFlatWorldScreen` (copie de travail du générateur).
#[derive(Clone, Debug)]
pub struct FlatWorldState {
    pub generator: FlatGeneratorSettings,
    /// Index de la ligne sélectionnée (0 = couche du haut) — `None` si aucune.
    pub selected_row: Option<usize>,
    pub scroll: f64,
}

impl FlatWorldState {
    pub fn new(generator: FlatGeneratorSettings) -> Self {
        Self {
            generator,
            selected_row: None,
            scroll: 0.0,
        }
    }

    pub fn rows(&self) -> usize {
        self.generator.layers.len()
    }

    pub fn max_scroll(&self, gh: f32) -> f64 {
        list_max_scroll(self.rows(), 43.0, gh - 60.0, 24.0)
    }

    pub fn scroll_by(&mut self, wheel: f32, gh: f32) {
        self.scroll = (self.scroll - wheel as f64 * 12.0).clamp(0.0, self.max_scroll(gh));
    }

    /// Couche affichée à la ligne `row` (de haut en bas).
    pub fn layer_at_row(&self, row: usize) -> Option<&FlatLayerInfo> {
        let count = self.generator.layers.len();
        if row >= count {
            return None;
        }
        self.generator.layers.get(count - 1 - row)
    }

    pub fn can_remove_selected(&self) -> bool {
        self.selected_row.is_some()
    }

    /// `deleteLayerButton` : retire la couche sélectionnée, garde la sélection
    /// à la même ligne (bornée) comme `resetRows`.
    pub fn remove_selected(&mut self) {
        let Some(row) = self.selected_row else {
            return;
        };
        let count = self.generator.layers.len();
        if row >= count {
            self.selected_row = None;
            return;
        }
        let layer_index = count - 1 - row;
        self.generator.layers.remove(layer_index);
        let new_count = self.generator.layers.len();
        self.selected_row = if new_count == 0 {
            None
        } else {
            Some(row.min(new_count - 1))
        };
    }

    pub fn select_row(&mut self, row: usize) {
        if row < self.generator.layers.len() {
            self.selected_row = Some(row);
        }
    }
}

/// Dessine `CreateFlatWorldScreen`.
pub fn draw_flat_world(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    gh: f32,
    l: &FlatWorldLayout,
    state: &FlatWorldState,
    mouse: (f32, f32),
) {
    draw_dirt_background(gui, scale, 0.0);
    draw_list_area(gui, scale, l.list);

    let rows = state.rows();
    let row_left = default_row_left(gw);
    let content_height = 20.0; // itemHeight 24 − 4
    let row_width = 220.0;
    for row in 0..rows {
        let top = row_top(l.y0, row, state.scroll, 24.0);
        if top + 24.0 < l.y0 || top > l.y1 {
            continue;
        }
        if state.selected_row == Some(row) {
            let sr = selection_rect(gw, top, row_width, content_height);
            // `renderSelection` : bord blanc/gris 2 px + intérieur noir 1 px.
            let px = |r: [f32; 4]| [r[0] * scale, r[1] * scale, r[2] * scale, r[3] * scale];
            gui.draw_rect(px(sr), WHITE);
            let inner = [
                (sr[0] + 1.0) * scale,
                (sr[1] + 1.0) * scale,
                (sr[2] - 2.0) * scale,
                (sr[3] - 2.0) * scale,
            ];
            gui.draw_rect(inner, [0.0, 0.0, 0.0, 1.0]);
        }
        let Some(layer) = state.layer_at_row(row) else {
            continue;
        };
        // `blitSlot` : fond 18×18 `stats_icons.png` à (x+1,y+1), item à (x+2,y+2).
        let sx = row_left + 1.0;
        let sy = top + 1.0;
        gui.draw_region(
            "minecraft_textures_gui_container_stats_icons",
            [sx * scale, sy * scale, 18.0 * scale, 18.0 * scale],
            [0.0, 0.0, 18.0, 18.0],
            WHITE,
        );
        let (item_id, name) = layer_display(&layer.block);
        if let Some(id) = item_id {
            crate::ui::container::draw_stack(
                gui,
                scale,
                [(sx + 1.0) * scale, (sy + 1.0) * scale, 16.0 * scale, 16.0 * scale],
                ItemStack::new_item(id, 1),
            );
        }
        gui.draw_text_no_shadow(
            &name,
            (row_left + 18.0 + 5.0) * scale,
            (top + 3.0) * scale,
            scale,
            WHITE,
        );
        let height_label = layer_height_label(row, rows, layer.height);
        let hw = gui.text_width(&height_label, scale);
        let right = (row_left + 2.0 + 213.0) * scale;
        gui.draw_text_no_shadow(
            &height_label,
            right - hw,
            (top + 3.0) * scale,
            scale,
            WHITE,
        );
    }

    // Titre + en-têtes de colonnes (dessinés après la liste, comme le Java).
    let width = gw as i32;
    let title = lang_or(
        "createWorld.customize.flat.title",
        "Superflat Customization",
    );
    let tw = gui.text_width(&title, scale);
    gui.draw_text(
        &title,
        (width / 2) as f32 * scale - tw / 2.0,
        l.title_y,
        scale,
        WHITE,
    );
    gui.draw_text(
        &lang_or("createWorld.customize.flat.tile", "Layer Material"),
        l.column_type[0],
        l.column_type[1],
        scale,
        WHITE,
    );
    let height_text = lang_or("createWorld.customize.flat.height", "Height");
    let hw = gui.text_width(&height_text, scale);
    gui.draw_text(
        &height_text,
        l.column_height[0] - hw,
        l.column_height[1],
        scale,
        WHITE,
    );

    // Boutons.
    draw_button_labeled(
        gui,
        l.remove,
        &lang_or("createWorld.customize.flat.removeLayer", "Remove Layer"),
        hit(l.remove, mouse.0, mouse.1),
        !state.can_remove_selected(),
        scale,
    );
    draw_button_labeled(
        gui,
        l.presets,
        &lang_or("createWorld.customize.presets", "Presets"),
        hit(l.presets, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.done,
        &lang_or("gui.done", "Done"),
        hit(l.done, mouse.0, mouse.1),
        false,
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        &lang_or("gui.cancel", "Cancel"),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
    let _ = gh;
}

// ─────────────────────────── PresetFlatWorldScreen ──────────────────────────

/// Layout de `PresetFlatWorldScreen`.
pub struct FlatPresetLayout {
    pub title_y: f32,
    pub share_label: [f32; 2],
    pub export: [f32; 4],
    pub list_label: [f32; 2],
    pub list: [f32; 4],
    pub y0: f32,
    pub y1: f32,
    pub select: [f32; 4],
    pub cancel: [f32; 4],
}

pub fn flat_preset_layout(gw: f32, gh: f32, scale: f32) -> FlatPresetLayout {
    let width = gw as i32;
    let height = gh as i32;
    let r = |x: f32, y: f32, w: f32, h: f32| [x * scale, y * scale, w * scale, h * scale];
    let y0 = 80.0;
    let y1 = gh - 37.0;
    FlatPresetLayout {
        title_y: 8.0 * scale,
        share_label: [50.0 * scale, 30.0 * scale],
        export: r(50.0, 40.0, gw - 100.0, 20.0),
        list_label: [50.0 * scale, 70.0 * scale],
        list: [0.0, y0 * scale, gw * scale, (y1 - y0) * scale],
        y0,
        y1,
        select: r((width / 2) as f32 - 155.0, height as f32 - 28.0, 150.0, 20.0),
        cancel: r((width / 2) as f32 + 5.0, height as f32 - 28.0, 150.0, 20.0),
    }
}

/// État de `PresetFlatWorldScreen`.
#[derive(Clone, Debug)]
pub struct PresetFlatWorldState {
    /// Contenu de l'EditBox d'export (`PresetFlatWorldScreen.export`).
    pub export: String,
    /// Ligne sélectionnée dans la liste des presets.
    pub selected: Option<usize>,
    /// `PresetFlatWorldScreen.settings` : base de `fromString` (dernier preset
    /// sélectionné ou réglages du parent).
    pub settings: FlatGeneratorSettings,
    pub focused: bool,
    pub scroll: f64,
}

impl PresetFlatWorldState {
    pub fn new(parent: &FlatGeneratorSettings) -> Self {
        let settings = parent.clone();
        let export = save_flat_string(&settings);
        Self {
            export,
            selected: None,
            settings,
            focused: false,
            scroll: 0.0,
        }
    }

    pub fn max_scroll(&self, gh: f32) -> f64 {
        list_max_scroll(flat_presets().len(), 80.0, gh - 37.0, 24.0)
    }

    pub fn scroll_by(&mut self, wheel: f32, gh: f32) {
        self.scroll = (self.scroll - wheel as f64 * 12.0).clamp(0.0, self.max_scroll(gh));
    }

    pub fn select_preset(&mut self, index: usize) {
        let Some(preset) = flat_presets().get(index) else {
            return;
        };
        self.selected = Some(index);
        self.settings = preset.settings.clone();
        self.export = save_flat_string(&self.settings);
    }

    /// `updateButtonValidity(selected != null)`.
    pub fn select_active(&self) -> bool {
        self.selected.is_some() || self.export.encode_utf16().count() > 1
    }

    /// `fromString(..., export, settings)` : met à jour le générateur parent.
    pub fn apply_to(&self, parent: &mut FlatGeneratorSettings) {
        *parent = parse_flat_string(&self.export, &self.settings);
    }
}

/// Dessine `PresetFlatWorldScreen`.
pub fn draw_flat_presets(
    gui: &mut GuiRenderer,
    scale: f32,
    gw: f32,
    l: &FlatPresetLayout,
    state: &PresetFlatWorldState,
    mouse: (f32, f32),
) {
    draw_dirt_background(gui, scale, 0.0);
    draw_list_area(gui, scale, l.list);

    let presets = flat_presets();
    let row_left = default_row_left(gw);
    for (i, preset) in presets.iter().enumerate() {
        let top = row_top(l.y0, i, state.scroll, 24.0);
        if top + 24.0 < l.y0 || top > l.y1 {
            continue;
        }
        if state.selected == Some(i) {
            let sr = selection_rect(gw, top, 220.0, 20.0);
            gui.draw_rect(
                [sr[0] * scale, sr[1] * scale, sr[2] * scale, sr[3] * scale],
                WHITE,
            );
            gui.draw_rect(
                [
                    (sr[0] + 1.0) * scale,
                    (sr[1] + 1.0) * scale,
                    (sr[2] - 2.0) * scale,
                    (sr[3] - 2.0) * scale,
                ],
                [0.0, 0.0, 0.0, 1.0],
            );
        }
        let sx = row_left + 1.0;
        let sy = top + 1.0;
        gui.draw_region(
            "minecraft_textures_gui_container_stats_icons",
            [sx * scale, sy * scale, 18.0 * scale, 18.0 * scale],
            [0.0, 0.0, 18.0, 18.0],
            WHITE,
        );
        if let Some(id) = preset_display_item(&preset.display_item) {
            crate::ui::container::draw_stack(
                gui,
                scale,
                [(sx + 1.0) * scale, (sy + 1.0) * scale, 16.0 * scale, 16.0 * scale],
                ItemStack::new_item(id, 1),
            );
        }
        let name = preset.name();
        gui.draw_text_no_shadow(
            &name,
            (row_left + 18.0 + 5.0) * scale,
            (top + 6.0) * scale,
            scale,
            WHITE,
        );
    }

    let width = gw as i32;
    let title = lang_or("createWorld.customize.presets.title", "Select a Preset");
    let tw = gui.text_width(&title, scale);
    gui.draw_text(
        &title,
        (width / 2) as f32 * scale - tw / 2.0,
        l.title_y,
        scale,
        WHITE,
    );
    let gray = [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0];
    gui.draw_text(
        &lang_or(
            "createWorld.customize.presets.share",
            "Want to share your preset with someone? Use the box below!",
        ),
        l.share_label[0],
        l.share_label[1],
        scale,
        gray,
    );
    gui.draw_text(
        &lang_or(
            "createWorld.customize.presets.list",
            "Alternatively, here's some we made earlier!",
        ),
        l.list_label[0],
        l.list_label[1],
        scale,
        gray,
    );
    draw_edit_box_styled(gui, scale, l.export, &state.export, "", state.focused, gray);

    draw_button_labeled(
        gui,
        l.select,
        &lang_or("createWorld.customize.presets.select", "Use Preset"),
        hit(l.select, mouse.0, mouse.1),
        !state.select_active(),
        scale,
    );
    draw_button_labeled(
        gui,
        l.cancel,
        &lang_or("gui.cancel", "Cancel"),
        hit(l.cancel, mouse.0, mouse.1),
        false,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    #[test]
    fn default_settings_match_vanilla_and_roundtrip() {
        let d = default_flat_settings();
        assert_eq!(d.biome, "minecraft:plains");
        assert_eq!(
            d.layers,
            vec![
                FlatLayerInfo::new(1, "minecraft:bedrock"),
                FlatLayerInfo::new(2, "minecraft:dirt"),
                FlatLayerInfo::new(1, "minecraft:grass_block"),
            ]
        );
        assert_eq!(d.total_height(), 4);
        assert_eq!(
            save_flat_string(&d),
            "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;minecraft:plains"
        );
        // `fromString` sans données : le format et les noms par défaut suffisent.
        let parsed = parse_flat_string(
            "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;minecraft:plains",
            &d,
        );
        assert_eq!(parsed, d);
    }

    #[test]
    fn parse_layers_clamps_to_y_size_and_handles_errors() {
        let d = default_flat_settings();
        // Namespace implicite `minecraft`, hauteur décimale, somme bornée à 384.
        let parsed = parse_flat_string("2*stone,10*dirt;plains", &d);
        assert_eq!(parsed.layers[0], FlatLayerInfo::new(2, "minecraft:stone"));
        assert_eq!(parsed.layers[1], FlatLayerInfo::new(10, "minecraft:dirt"));
        assert_eq!(parsed.biome, "minecraft:plains");
        // Hauteur négative → 0 (`Math.max(parseInt, 0)`).
        let zero = parse_flat_string("-5*minecraft:stone,minecraft:dirt", &d);
        assert_eq!(zero.layers[0].height, 0);
        assert_eq!(zero.layers[1].height, 1);
        // Somme > 384 : la couche suivante est tronquée puis les suivantes à 0.
        let clamped = parse_flat_string("300*minecraft:stone,100*minecraft:dirt,5*sand", &d);
        assert_eq!(clamped.layers[0].height, 300);
        assert_eq!(clamped.layers[1].height, 84);
        assert_eq!(clamped.layers[2].height, 0);
        assert_eq!(clamped.total_height(), Y_SIZE);
        // Bloc inconnu / hauteur invalide → getDefault (plains + couches défaut).
        assert_eq!(parse_flat_string("42*minecraft:not_a_block", &d), default_flat_settings());
        assert_eq!(parse_flat_string("abc*minecraft:stone", &d), default_flat_settings());
        assert_eq!(parse_flat_string("", &d), default_flat_settings());
        // Biome inconnu → plains mais couches conservées.
        let unknown_biome = parse_flat_string("minecraft:stone;minecraft:nope", &d);
        assert_eq!(unknown_biome.biome, "minecraft:plains");
        assert_eq!(unknown_biome.layers, vec![FlatLayerInfo::new(1, "minecraft:stone")]);
        // `withBiomeAndLayers` conserve les drapeaux de `base`.
        let mut base = d.clone();
        base.features = true;
        base.lakes = true;
        base.structure_overrides = Some(vec!["minecraft:villages".to_string()]);
        let kept = parse_flat_string("3*sand;minecraft:desert", &base);
        assert!(kept.features && kept.lakes);
        assert_eq!(kept.biome, "minecraft:desert");
        assert_eq!(
            kept.structure_overrides,
            Some(vec!["minecraft:villages".to_string()])
        );
    }

    #[test]
    fn presets_match_vanilla_json() {
        assert!(data(), "données Prismarine requises");
        let presets = flat_presets();
        assert_eq!(presets.len(), PRESET_IDS.len());
        assert_eq!(
            presets.iter().map(|p| p.id).collect::<Vec<_>>(),
            PRESET_IDS.to_vec()
        );
        let classic = &presets[0];
        assert_eq!(classic.display_item, "grass_block");
        assert_eq!(classic.name(), "Classic Flat");
        assert_eq!(classic.settings.biome, "minecraft:plains");
        assert_eq!(
            classic.settings.layers,
            vec![
                FlatLayerInfo::new(1, "minecraft:bedrock"),
                FlatLayerInfo::new(2, "minecraft:dirt"),
                FlatLayerInfo::new(1, "minecraft:grass_block"),
            ]
        );
        assert!(!classic.settings.features && !classic.settings.lakes);
        // Overworld : 1 + 59 + 3 + 1 = 64, features/lakes activés.
        let overworld = presets.iter().find(|p| p.id == "overworld").unwrap();
        assert_eq!(overworld.name(), "Overworld");
        assert_eq!(overworld.settings.total_height(), 64);
        assert!(overworld.settings.features && overworld.settings.lakes);
        assert_eq!(overworld.display_item, "grass");
        // The Void : une couche d'air.
        let voidp = presets.iter().find(|p| p.id == "the_void").unwrap();
        assert_eq!(voidp.name(), "The Void");
        assert_eq!(voidp.settings.biome, "minecraft:the_void");
        assert_eq!(
            voidp.settings.layers,
            vec![FlatLayerInfo::new(1, "minecraft:air")]
        );
        assert_eq!(voidp.settings.structure_overrides, Some(vec![]));
        // Redstone Ready : 120 blocs.
        let redstone = presets.iter().find(|p| p.id == "redstone_ready").unwrap();
        assert_eq!(redstone.settings.total_height(), 120);
        // Water World : 170 blocs, biome deep_ocean.
        let water = presets.iter().find(|p| p.id == "water_world").unwrap();
        assert_eq!(water.settings.total_height(), 170);
        assert_eq!(water.settings.biome, "minecraft:deep_ocean");
        // `save` d'un preset puis `fromString` restitue les couches.
        let exported = save_flat_string(&overworld.settings);
        assert!(exported.starts_with("minecraft:bedrock,59*minecraft:stone,3*minecraft:dirt,minecraft:grass_block;minecraft:plains"));
        let parsed = parse_flat_string(&exported, &default_flat_settings());
        assert_eq!(parsed.layers, overworld.settings.layers);
        assert_eq!(parsed.biome, overworld.settings.biome);
    }

    #[test]
    fn flat_world_remove_selection_matches_java() {
        let state = &mut FlatWorldState::new(default_flat_settings());
        // 3 entrées `FlatLayerInfo` (bedrock 1, dirt 2, grass_block 1 = 4 blocs).
        assert_eq!(state.rows(), 3);
        // Ligne 0 = grass_block (dernière couche), ligne 2 = bedrock.
        assert_eq!(state.layer_at_row(0).unwrap().block, "minecraft:grass_block");
        assert_eq!(state.layer_at_row(2).unwrap().block, "minecraft:bedrock");
        assert!(!state.can_remove_selected());
        state.remove_selected(); // sans sélection : rien
        assert_eq!(state.rows(), 3);

        // Sélection ligne 0 (grass) puis suppression.
        state.select_row(0);
        assert!(state.can_remove_selected());
        state.remove_selected();
        assert_eq!(
            state.generator.layers,
            vec![
                FlatLayerInfo::new(1, "minecraft:bedrock"),
                FlatLayerInfo::new(2, "minecraft:dirt"),
            ]
        );
        assert_eq!(state.selected_row, Some(0));
        // Ligne 0 = dirt maintenant (top), hauteur 2.
        assert_eq!(state.layer_at_row(0).unwrap(), &FlatLayerInfo::new(2, "minecraft:dirt"));
        // Supprimer la ligne 1 (bedrock) garde la sélection bornée.
        state.select_row(1);
        state.remove_selected();
        assert_eq!(state.generator.layers, vec![FlatLayerInfo::new(2, "minecraft:dirt")]);
        assert_eq!(state.selected_row, Some(0));
        // Dernière couche → sélection nulle.
        state.remove_selected();
        assert!(state.generator.layers.is_empty());
        assert_eq!(state.selected_row, None);
        assert!(!state.can_remove_selected());
    }

    #[test]
    fn layout_values_match_vanilla() {
        let l = flat_world_layout(320.0, 240.0, 1.0);
        assert_eq!(l.title_y, 8.0);
        assert_eq!(l.column_type, [52.0, 32.0]);
        assert_eq!(l.column_height, [267.0, 32.0]);
        assert_eq!(l.list, [0.0, 43.0, 320.0, 137.0]);
        assert_eq!(l.remove, [5.0, 188.0, 150.0, 20.0]);
        assert_eq!(l.presets, [165.0, 188.0, 150.0, 20.0]);
        assert_eq!(l.done, [5.0, 212.0, 150.0, 20.0]);
        assert_eq!(l.cancel, [165.0, 212.0, 150.0, 20.0]);
        // Scale 2 : tout est multiplié.
        let s = flat_world_layout(320.0, 240.0, 2.0);
        assert_eq!(s.remove, [10.0, 376.0, 300.0, 40.0]);
        assert_eq!(s.column_type, [104.0, 64.0]);

        let p = flat_preset_layout(320.0, 240.0, 1.0);
        assert_eq!(p.export, [50.0, 40.0, 220.0, 20.0]);
        assert_eq!(p.share_label, [50.0, 30.0]);
        assert_eq!(p.list_label, [50.0, 70.0]);
        assert_eq!(p.list, [0.0, 80.0, 320.0, 123.0]);
        assert_eq!(p.select, [5.0, 212.0, 150.0, 20.0]);
        assert_eq!(p.cancel, [165.0, 212.0, 150.0, 20.0]);
    }

    #[test]
    fn list_geometry_and_hit_mapping() {
        // Largeur de rangée 220, rowLeft = 320/2 − 110 + 2 = 52.
        assert_eq!(default_row_left(320.0), 52.0);
        assert_eq!(row_top(43.0, 0, 0.0, 24.0), 47.0);
        assert_eq!(row_top(43.0, 1, 12.0, 24.0), 59.0);
        // Max scroll : n·24 − ((180 − 43) − 4) = n·24 − 133, borné à 0.
        assert_eq!(list_max_scroll(4, 43.0, 180.0, 24.0), 0.0);
        assert_eq!(list_max_scroll(10, 43.0, 180.0, 24.0), 240.0 - 133.0);
        // Hit : x doit être dans la rangée [50..270], y dans la liste.
        assert_eq!(
            list_row_at(60.0, 50.0, 1.0, 320.0, 43.0, 180.0, 0.0, 24.0, 4, 220.0, 250.0),
            Some(0)
        );
        assert_eq!(
            list_row_at(60.0, 80.0, 1.0, 320.0, 43.0, 180.0, 0.0, 24.0, 4, 220.0, 250.0),
            Some(1)
        );
        assert_eq!(
            list_row_at(250.0, 50.0, 1.0, 320.0, 43.0, 180.0, 0.0, 24.0, 4, 220.0, 250.0),
            None,
            "à droite de la barre de défilement"
        );
        assert_eq!(
            list_row_at(60.0, 20.0, 1.0, 320.0, 43.0, 180.0, 0.0, 24.0, 4, 220.0, 250.0),
            None
        );
    }

    #[test]
    fn preset_state_selection_and_apply() {
        assert!(data(), "données Prismarine requises");
        let parent = default_flat_settings();
        let mut st = PresetFlatWorldState::new(&parent);
        assert_eq!(
            st.export,
            "minecraft:bedrock,2*minecraft:dirt,minecraft:grass_block;minecraft:plains"
        );
        assert!(st.select_active(), "export non vide → bouton actif");
        assert_eq!(st.selected, None);

        // Sélection du preset desert (index 6).
        st.select_preset(6);
        assert_eq!(st.selected, Some(6));
        let preset = &flat_presets()[6];
        assert_eq!(st.settings, preset.settings);
        assert!(st.export.starts_with("minecraft:bedrock,3*minecraft:stone,52*minecraft:sandstone,8*minecraft:sand;minecraft:desert"));

        // Export modifié puis appliqué au parent.
        st.export = "minecraft:bedrock,4*minecraft:sand;minecraft:desert".to_string();
        let mut applied = parent.clone();
        st.apply_to(&mut applied);
        assert_eq!(applied.biome, "minecraft:desert");
        assert_eq!(applied.layers.len(), 2);
        assert_eq!(applied.layers[1], FlatLayerInfo::new(4, "minecraft:sand"));
        // Les drapeaux viennent de `st.settings` (preset desert : features=true).
        assert!(applied.features);
        assert_eq!(
            applied.structure_overrides,
            preset.settings.structure_overrides
        );

        // Export trop court → bouton grisé tant qu'aucune sélection.
        let mut st2 = PresetFlatWorldState::new(&parent);
        st2.export.clear();
        assert!(!st2.select_active());
        st2.export = "x".to_string();
        assert!(!st2.select_active());
        // Sélection non nulle → actif même avec export vide.
        st2.selected = Some(0);
        assert!(st2.select_active());
    }

    #[test]
    fn layer_display_items_follow_get_display_item() {
        if !data() {
            return;
        }
        let (stone, stone_name) = layer_display("minecraft:stone");
        assert_eq!(stone, crate::minecraft_data::item_id_by_name("stone").map(|i| i as u16));
        assert_eq!(stone_name, "Stone");
        let (water, water_name) = layer_display("minecraft:water");
        assert_eq!(
            water,
            crate::minecraft_data::item_id_by_name("water_bucket").map(|i| i as u16)
        );
        assert_eq!(water_name, "Water Bucket");
        let (lava, lava_name) = layer_display("minecraft:lava");
        assert_eq!(
            lava,
            crate::minecraft_data::item_id_by_name("lava_bucket").map(|i| i as u16)
        );
        assert_eq!(lava_name, "Lava Bucket");
        let (air, air_name) = layer_display("minecraft:air");
        assert_eq!(air, None);
        assert_eq!(air_name, "Air");
        // Libellés de hauteur top / bottom / middle.
        assert_eq!(layer_height_label(0, 3, 1), "Top - 1");
        assert_eq!(layer_height_label(1, 3, 2), "2");
        assert_eq!(layer_height_label(2, 3, 1), "Bottom - 1");
        assert!(is_known_biome("minecraft:plains"));
        assert!(!is_known_biome("minecraft:not_a_biome"));
    }

    /// Expansion en IDs de blocs pour `fill_flat_chunk_layers` : bas → haut,
    /// somme bornée à 384, air ignoré par le remplissage.
    #[test]
    fn expanded_block_ids_match_layers() {
        if !data() {
            return;
        }
        let d = default_flat_settings();
        let ids = d.expanded_block_ids();
        assert_eq!(ids.len(), 4);
        assert_eq!(ids[0], crate::minecraft_data::id_by_name("bedrock").unwrap());
        assert_eq!(ids[1], crate::minecraft_data::id_by_name("dirt").unwrap());
        assert_eq!(ids[2], ids[1]);
        assert_eq!(ids[3], crate::minecraft_data::id_by_name("grass_block").unwrap());

        let desert = flat_presets()
            .iter()
            .find(|p| p.id == "desert")
            .unwrap();
        let ids = desert.settings.expanded_block_ids();
        assert_eq!(ids.len(), 64);
        assert_eq!(ids[0], crate::minecraft_data::id_by_name("bedrock").unwrap());
        assert_eq!(ids[63], crate::minecraft_data::id_by_name("sand").unwrap());

        // The Void : une seule couche d'air (id 0).
        let voidp = flat_presets().iter().find(|p| p.id == "the_void").unwrap();
        assert_eq!(voidp.settings.expanded_block_ids(), vec![0]);

        // Couches > 384 (forgées hors parseur) : tronquées proprement.
        let mut too_tall = default_flat_settings();
        too_tall.layers = vec![FlatLayerInfo {
            height: 500,
            block: "minecraft:stone".to_string(),
        }];
        assert_eq!(too_tall.expanded_block_ids().len(), Y_SIZE as usize);
    }
}
