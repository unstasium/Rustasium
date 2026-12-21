// minecraft_data/enchant.rs - Registre Vanilla des enchantements (1.20.1).
//
// Source : `minecraft_data_json/data/pc/1.20/enchantments.json` (format
// Prismarine, 39 enchantements Vanilla). Le fichier ne contient ni `anvilCost`
// ni `slots` :
//   - `anvil_cost` est dérivé de la rareté (`weight`) comme en 1.20 :
//     weight 10 -> 1, 5 -> 2, 2 -> 4, 1 -> 8 (cout d'enclume par niveau) ;
//   - `slots` est dérivé de `category` (emplacements d'équipement compatibles).
//
// Le registre est chargé une seule fois (`OnceLock`). Si le fichier est absent
// ou illisible, une table de repli embarquée (les 39 entrées Vanilla) est
// utilisée : l'API reste donc totalement fonctionnelle hors corpus.
//
// Aucune intégration UI/enclume/table d'enchantement ici : uniquement les
// données et les règles de compatibilité item <-> catégorie.

use serde::Deserialize;
use std::path::Path;
use std::sync::OnceLock;

/// Chemin du registre Prismarine 1.20 (relatif à la racine du crate).
pub const ENCHANTMENTS_PATH: &str = "./minecraft_data_json/data/pc/1.20/enchantments.json";

/// Un enchantement Vanilla résolu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enchantment {
    /// Nom court sans namespace (`sharpness`, `mending`…).
    pub name: String,
    /// Niveau maximal Vanilla (`Enchantment.getMaxLevel`).
    pub max_level: i32,
    /// Coût d'enclume par niveau (rareté 1.20 : `weight` 10/5/2/1 -> 1/2/4/8).
    pub anvil_cost: i32,
    /// Coefficients `(a, b)` de `Enchantment.getMinCost(level)` : `a*level + b`
    /// (`minCost` du registre Prismarine ; repli `(10, 1)` = formule de base
    /// `1 + level * 10` quand le JSON est absent).
    pub min_cost: (i32, i32),
    /// Coefficients `(a, b)` de `Enchantment.getMaxCost(level)` : `a*level + b`
    /// (`maxCost` Prismarine ; repli `(10, 1)` pour la formule de base).
    pub max_cost: (i32, i32),
    /// Poids de rareté (`Enchantment.Rarity.getWeight` : 10/5/2/1).
    pub weight: i32,
    /// Catégorie Vanilla (`Enchantment.category`, ex. `weapon`, `armor`).
    pub category: String,
    /// Trésor uniquement (`treasureOnly`) : inaccessible à la table d'enchantement.
    pub is_treasure: bool,
    /// Malédiction (`Enchantment.isCurse`) : nom affiché en rouge.
    pub curse: bool,
    /// Échangeable (`Enchantment.isTradeable`) : les livres enchantés des
    /// bibliothécaires excluent les enchantements non tradeables.
    pub tradeable: bool,
    /// Découvrable (`Enchantment.isDiscoverable`) : `soul_speed` et
    /// `swift_sneak` sont exclus de la table d'enchantement.
    pub discoverable: bool,
    /// Enchantements incompatibles (`exclude` du registre, qui reproduit les
    /// `checkCompatibility` Java : protections, dégâts, soie/fortune, etc.).
    pub exclude: Vec<String>,
    /// Emplacements d'équipement compatibles (`head`, `chest`, `hand`…).
    pub slots: Vec<String>,
}

static ENCHANTMENTS: OnceLock<Vec<Enchantment>> = OnceLock::new();

/// Tous les enchantements, dans l'ordre du fichier (ou de la table de repli).
pub fn all_enchantments() -> &'static [Enchantment] {
    ENCHANTMENTS.get_or_init(load_enchantments)
}

/// Enchantement par nom court (`"sharpness"`, `"minecraft:sharpness"` accepté).
pub fn enchantment(name: &str) -> Option<&'static Enchantment> {
    let name = normalize(name);
    all_enchantments().iter().find(|e| e.name == name)
}

/// Niveau maximal d'un enchantement ; `0` si le nom est inconnu.
pub fn max_level(name: &str) -> i32 {
    enchantment(name).map_or(0, |e| e.max_level)
}

/// `Enchantment.getMinCost(level)` d'un enchantement nommé (formule propre au
/// registre, cf. [`Enchantment::min_cost`]) ; `0` si le nom est inconnu.
pub fn min_cost(name: &str, level: i32) -> i32 {
    enchantment(name).map_or(0, |e| get_min_cost(level, e.min_cost.0, e.min_cost.1))
}

/// `Enchantment.getMaxCost(level)` d'un enchantement nommé ; `0` si inconnu.
pub fn max_cost(name: &str, level: i32) -> i32 {
    enchantment(name).map_or(0, |e| get_max_cost(level, e.max_cost.0, e.max_cost.1))
}

/// Poids de rareté d'un enchantement (`Enchantment.Rarity.getWeight`) ;
/// `0` si le nom est inconnu.
pub fn weight(name: &str) -> i32 {
    enchantment(name).map_or(0, |e| e.weight)
}

/// `Enchantment.isCompatibleWith` : vrai si `a` et `b` ne figurent pas dans
/// les listes `exclude` l'un de l'autre (le registre reprend les
/// `checkCompatibility` Java). Deux fois le même enchantement est incompatible.
pub fn are_compatible(a: &str, b: &str) -> bool {
    let a = normalize(a);
    let b = normalize(b);
    if a == b {
        return false;
    }
    let excluded = |from: &str, target: &str| {
        enchantment(from).is_some_and(|e| e.exclude.iter().any(|x| normalize(x) == target))
    };
    !excluded(a, b) && !excluded(b, a)
}

/// Vrai si `enchantment` peut s'appliquer à `item_name` (règles Vanilla
/// simplifiées par catégorie, cf. `item_matches_category`).
pub fn can_enchant(item_name: &str, enchant_name: &str) -> bool {
    let Some(enchant) = enchantment(enchant_name) else {
        return false;
    };
    item_matches_category(item_name, &enchant.category)
}

/// Puissance effective d'un niveau, bornée à `[min, max]`
/// (équivalent de `Mth.clamp(level, min, max)`). Si `min > max`, `min` gagne.
pub fn enchantment_power(level: i32, min: i32, max: i32) -> i32 {
    if min > max {
        return min;
    }
    level.clamp(min, max)
}

/// `Enchantment.getMinCost(level)` : `a * level + b`.
pub fn get_min_cost(level: i32, a: i32, b: i32) -> i32 {
    a.saturating_mul(level).saturating_add(b)
}

/// `Enchantment.getMaxCost(level)` : `a * level + b`.
///
/// Dans le JSON Prismarine, `minCost` et `maxCost` portent chacun leurs propres
/// coefficients `{a, b}` — cette fonction applique la formule Vanilla à ceux de
/// `maxCost`.
pub fn get_max_cost(level: i32, a: i32, b: i32) -> i32 {
    a.saturating_mul(level).saturating_add(b)
}

// ───────────────────────────── Chargement ───────────────────────────────────

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
struct CostCoefficients {
    a: i32,
    b: i32,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEnchantment {
    name: String,
    #[serde(default, alias = "max_level")]
    max_level: i32,
    #[serde(default, alias = "anvil_cost")]
    anvil_cost: Option<i32>,
    #[serde(default)]
    min_cost: Option<CostCoefficients>,
    #[serde(default)]
    max_cost: Option<CostCoefficients>,
    #[serde(default, alias = "treasure_only")]
    treasure_only: bool,
    #[serde(default)]
    curse: bool,
    #[serde(default = "default_true")]
    tradeable: bool,
    #[serde(default = "default_true")]
    discoverable: bool,
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    weight: i32,
    #[serde(default)]
    category: String,
}

impl RawEnchantment {
    fn into_enchantment(self) -> Enchantment {
        let anvil_cost = self
            .anvil_cost
            .filter(|c| *c > 0)
            .unwrap_or_else(|| anvil_cost_from_weight(self.weight));
        let min_cost = self.min_cost.map_or((10, 1), |c| (c.a, c.b));
        let slots = category_slots(&self.category);
        Enchantment {
            name: self.name,
            max_level: self.max_level.max(1),
            anvil_cost,
            min_cost,
            // `Enchantment.getMaxCost` par défaut = `getMinCost(level) + 5`.
            max_cost: self
                .max_cost
                .map_or((min_cost.0, min_cost.1 + 5), |c| (c.a, c.b)),
            weight: self.weight.max(1),
            category: self.category,
            is_treasure: self.treasure_only,
            curse: self.curse,
            tradeable: self.tradeable,
            discoverable: self.discoverable,
            exclude: self.exclude,
            slots,
        }
    }
}

fn load_enchantments() -> Vec<Enchantment> {
    let text = std::fs::read_to_string(Path::new(ENCHANTMENTS_PATH)).ok();
    build_registry(text.as_deref())
}

/// Construit le registre depuis un JSON optionnel ; toute erreur (fichier
/// absent, JSON invalide, tableau vide) bascule sur la table de repli.
fn build_registry(json: Option<&str>) -> Vec<Enchantment> {
    json.and_then(parse_enchantments)
        .unwrap_or_else(fallback_enchantments)
}

fn parse_enchantments(text: &str) -> Option<Vec<Enchantment>> {
    let raw: Vec<RawEnchantment> = serde_json::from_str(text).ok()?;
    if raw.is_empty() {
        return None;
    }
    Some(
        raw.into_iter()
            .map(RawEnchantment::into_enchantment)
            .collect(),
    )
}

/// Rareté 1.20 -> coût d'enclume par niveau. Les poids connus sont
/// 10 (commune), 5 (peu commune), 2 (rare), 1 (très rare).
fn anvil_cost_from_weight(weight: i32) -> i32 {
    match weight {
        0 => 1,
        1 => 8,
        2 => 4,
        3..=5 => 2,
        _ => 1,
    }
}

fn category_slots(category: &str) -> Vec<String> {
    let slots: &[&str] = match category {
        "armor" => &["head", "chest", "legs", "feet"],
        "armor_head" | "helmet" => &["head"],
        "armor_chest" | "chestplate" => &["chest"],
        "armor_legs" | "leggings" => &["legs"],
        "armor_feet" | "boots" => &["feet"],
        "weapon" | "digger" | "tool" | "bow" | "crossbow" | "trident" | "fishing_rod" => {
            &["mainhand", "offhand"]
        }
        "wearable" => &["head", "chest", "legs", "feet", "offhand"],
        "breakable" | "vanishable" => &["mainhand", "offhand", "head", "chest", "legs", "feet"],
        _ => &["any"],
    };
    slots.iter().map(|s| (*s).to_string()).collect()
}

// ─────────────────────── Compatibilité item <-> catégorie ───────────────────

#[derive(Default, Clone, Copy)]
struct ItemFlags {
    helmet: bool,
    chestplate: bool,
    leggings: bool,
    boots: bool,
    elytra: bool,
    shield: bool,
    sword: bool,
    axe: bool,
    pickaxe: bool,
    shovel: bool,
    hoe: bool,
    bow: bool,
    crossbow: bool,
    trident: bool,
    fishing_rod: bool,
    tool: bool,
    damageable: bool,
}

fn item_flags(item_name: &str) -> ItemFlags {
    let item = normalize(item_name);
    let mut f = ItemFlags::default();
    f.helmet = item.ends_with("_helmet");
    f.chestplate = item.ends_with("_chestplate");
    f.leggings = item.ends_with("_leggings");
    f.boots = item.ends_with("_boots");
    f.elytra = item == "elytra";
    f.shield = item == "shield";
    f.sword = item.ends_with("_sword");
    f.axe = item.ends_with("_axe");
    f.pickaxe = item.ends_with("_pickaxe");
    f.shovel = item.ends_with("_shovel");
    f.hoe = item.ends_with("_hoe");
    f.bow = item == "bow" || item.ends_with("_bow");
    f.crossbow = item == "crossbow" || item.ends_with("_crossbow");
    f.trident = item == "trident" || item.ends_with("_trident");
    f.fishing_rod = item == "fishing_rod" || item.ends_with("_fishing_rod");
    f.tool = f.pickaxe
        || f.shovel
        || f.hoe
        || f.axe
        || matches!(
            item,
            "shears"
                | "flint_and_steel"
                | "brush"
                | "carrot_on_a_stick"
                | "warped_fungus_on_a_stick"
        );
    f.damageable = f.tool
        || f.sword
        || f.bow
        || f.crossbow
        || f.trident
        || f.fishing_rod
        || f.helmet
        || f.chestplate
        || f.leggings
        || f.boots
        || f.elytra
        || f.shield;
    f
}

/// Vrai si l'item appartient à la catégorie d'enchantement Vanilla `category`.
///
/// Catégories du JSON 1.20 : `armor`, `armor_head`, `armor_chest`, `armor_legs`,
/// `armor_feet`, `wearable`, `weapon`, `digger`, `breakable`, `bow`,
/// `crossbow`, `trident`, `fishing_rod`, `vanishable`. Les alias en clair
/// (`helmet`, `chestplate`, `leggings`, `boots`, `tool`) sont aussi acceptés.
fn item_matches_category(item_name: &str, category: &str) -> bool {
    let f = item_flags(item_name);
    match category {
        // `armor` : les 4 pièces d'armure, pas l'elytra ni le bouclier (1.20).
        "armor" => f.helmet || f.chestplate || f.leggings || f.boots,
        "armor_head" | "helmet" => f.helmet,
        "armor_chest" | "chestplate" => f.chestplate,
        "armor_legs" | "leggings" => f.leggings,
        "armor_feet" | "boots" => f.boots,
        // `weapon` : épées uniquement (`SwordItem`, `EnchantmentCategory.WEAPON`).
        // Les haches sont des `DiggerItem` et relèvent de `digger`.
        "weapon" => f.sword,
        // `digger` : pioche, pelle, houe **et hache** (`DiggerItem`).
        "digger" => f.pickaxe || f.shovel || f.hoe || f.axe,
        "tool" => f.tool,
        "breakable" | "vanishable" => f.damageable,
        "wearable" => f.helmet || f.chestplate || f.leggings || f.boots || f.elytra || f.shield,
        "bow" => f.bow && !f.crossbow,
        "crossbow" => f.crossbow,
        "trident" => f.trident,
        "fishing_rod" => f.fishing_rod,
        _ => false,
    }
}

fn normalize(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

// ───────────────────────────── Repli embarqué ───────────────────────────────

/// Table de repli : les 39 enchantements Vanilla 1.20, valeurs identiques au
/// JSON Prismarine (coûts `minCost`/`maxCost`, poids de rareté, catégorie,
/// trésor, malédiction, tradeable, discoverable et exclusions).
fn fallback_enchantments() -> Vec<Enchantment> {
    const FALLBACK: &[FallbackEnchantment] = &[
        FallbackEnchantment {
            name: "protection",
            max_level: 4,
            min_cost: (11, -10),
            max_cost: (11, 1),
            weight: 10,
            category: "armor",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["fire_protection", "blast_protection", "projectile_protection"],
        },
        FallbackEnchantment {
            name: "fire_protection",
            max_level: 4,
            min_cost: (8, 2),
            max_cost: (8, 10),
            weight: 5,
            category: "armor",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["protection", "blast_protection", "projectile_protection"],
        },
        FallbackEnchantment {
            name: "feather_falling",
            max_level: 4,
            min_cost: (6, -1),
            max_cost: (6, 5),
            weight: 5,
            category: "armor_feet",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "blast_protection",
            max_level: 4,
            min_cost: (8, -3),
            max_cost: (8, 5),
            weight: 2,
            category: "armor",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["protection", "fire_protection", "projectile_protection"],
        },
        FallbackEnchantment {
            name: "projectile_protection",
            max_level: 4,
            min_cost: (6, -3),
            max_cost: (6, 3),
            weight: 5,
            category: "armor",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["protection", "fire_protection", "blast_protection"],
        },
        FallbackEnchantment {
            name: "respiration",
            max_level: 3,
            min_cost: (10, 0),
            max_cost: (10, 30),
            weight: 2,
            category: "armor_head",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "aqua_affinity",
            max_level: 1,
            min_cost: (0, 1),
            max_cost: (0, 41),
            weight: 2,
            category: "armor_head",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "thorns",
            max_level: 3,
            min_cost: (20, -10),
            max_cost: (10, 51),
            weight: 1,
            category: "armor_chest",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "depth_strider",
            max_level: 3,
            min_cost: (10, 0),
            max_cost: (10, 15),
            weight: 2,
            category: "armor_feet",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["frost_walker"],
        },
        FallbackEnchantment {
            name: "frost_walker",
            max_level: 2,
            min_cost: (10, 0),
            max_cost: (10, 15),
            weight: 2,
            category: "armor_feet",
            is_treasure: true,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["depth_strider"],
        },
        FallbackEnchantment {
            name: "binding_curse",
            max_level: 1,
            min_cost: (0, 25),
            max_cost: (0, 50),
            weight: 1,
            category: "wearable",
            is_treasure: true,
            curse: true,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "soul_speed",
            max_level: 3,
            min_cost: (10, 0),
            max_cost: (10, 15),
            weight: 1,
            category: "armor_feet",
            is_treasure: true,
            curse: false,
            tradeable: false,
            discoverable: false,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "swift_sneak",
            max_level: 3,
            min_cost: (25, 0),
            max_cost: (25, 50),
            weight: 1,
            category: "armor_legs",
            is_treasure: true,
            curse: false,
            tradeable: false,
            discoverable: false,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "sharpness",
            max_level: 5,
            min_cost: (11, -10),
            max_cost: (11, 10),
            weight: 10,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["smite", "bane_of_arthropods"],
        },
        FallbackEnchantment {
            name: "smite",
            max_level: 5,
            min_cost: (8, -3),
            max_cost: (8, 17),
            weight: 5,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["sharpness", "bane_of_arthropods"],
        },
        FallbackEnchantment {
            name: "bane_of_arthropods",
            max_level: 5,
            min_cost: (8, -3),
            max_cost: (8, 17),
            weight: 5,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["sharpness", "smite"],
        },
        FallbackEnchantment {
            name: "knockback",
            max_level: 2,
            min_cost: (20, -15),
            max_cost: (10, 51),
            weight: 5,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "fire_aspect",
            max_level: 2,
            min_cost: (20, -10),
            max_cost: (10, 51),
            weight: 2,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "looting",
            max_level: 3,
            min_cost: (9, 6),
            max_cost: (10, 51),
            weight: 2,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["silk_touch"],
        },
        FallbackEnchantment {
            name: "sweeping",
            max_level: 3,
            min_cost: (9, -4),
            max_cost: (9, 11),
            weight: 2,
            category: "weapon",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "efficiency",
            max_level: 5,
            min_cost: (10, -9),
            max_cost: (10, 51),
            weight: 10,
            category: "digger",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "silk_touch",
            max_level: 1,
            min_cost: (0, 15),
            max_cost: (10, 51),
            weight: 1,
            category: "digger",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["looting", "fortune", "luck_of_the_sea"],
        },
        FallbackEnchantment {
            name: "unbreaking",
            max_level: 3,
            min_cost: (8, -3),
            max_cost: (10, 51),
            weight: 5,
            category: "breakable",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "fortune",
            max_level: 3,
            min_cost: (9, 6),
            max_cost: (10, 51),
            weight: 2,
            category: "digger",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["silk_touch"],
        },
        FallbackEnchantment {
            name: "power",
            max_level: 5,
            min_cost: (10, -9),
            max_cost: (10, 6),
            weight: 10,
            category: "bow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "punch",
            max_level: 2,
            min_cost: (20, -8),
            max_cost: (20, 17),
            weight: 2,
            category: "bow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "flame",
            max_level: 1,
            min_cost: (0, 20),
            max_cost: (0, 50),
            weight: 2,
            category: "bow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "infinity",
            max_level: 1,
            min_cost: (0, 20),
            max_cost: (0, 50),
            weight: 1,
            category: "bow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["mending"],
        },
        FallbackEnchantment {
            name: "luck_of_the_sea",
            max_level: 3,
            min_cost: (9, 6),
            max_cost: (10, 51),
            weight: 2,
            category: "fishing_rod",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["silk_touch"],
        },
        FallbackEnchantment {
            name: "lure",
            max_level: 3,
            min_cost: (9, 6),
            max_cost: (10, 51),
            weight: 2,
            category: "fishing_rod",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "loyalty",
            max_level: 3,
            min_cost: (7, 5),
            max_cost: (0, 50),
            weight: 5,
            category: "trident",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["riptide"],
        },
        FallbackEnchantment {
            name: "impaling",
            max_level: 5,
            min_cost: (8, -7),
            max_cost: (8, 13),
            weight: 2,
            category: "trident",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "riptide",
            max_level: 3,
            min_cost: (7, 10),
            max_cost: (0, 50),
            weight: 2,
            category: "trident",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["loyalty", "channeling"],
        },
        FallbackEnchantment {
            name: "channeling",
            max_level: 1,
            min_cost: (0, 25),
            max_cost: (0, 50),
            weight: 1,
            category: "trident",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["riptide"],
        },
        FallbackEnchantment {
            name: "multishot",
            max_level: 1,
            min_cost: (0, 20),
            max_cost: (0, 50),
            weight: 2,
            category: "crossbow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["piercing"],
        },
        FallbackEnchantment {
            name: "quick_charge",
            max_level: 3,
            min_cost: (20, -8),
            max_cost: (0, 50),
            weight: 5,
            category: "crossbow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
        FallbackEnchantment {
            name: "piercing",
            max_level: 4,
            min_cost: (10, -9),
            max_cost: (0, 50),
            weight: 10,
            category: "crossbow",
            is_treasure: false,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["multishot"],
        },
        FallbackEnchantment {
            name: "mending",
            max_level: 1,
            min_cost: (25, 0),
            max_cost: (25, 50),
            weight: 2,
            category: "breakable",
            is_treasure: true,
            curse: false,
            tradeable: true,
            discoverable: true,
            exclude: &["infinity"],
        },
        FallbackEnchantment {
            name: "vanishing_curse",
            max_level: 1,
            min_cost: (0, 25),
            max_cost: (0, 50),
            weight: 1,
            category: "vanishable",
            is_treasure: true,
            curse: true,
            tradeable: true,
            discoverable: true,
            exclude: &[],
        },
    ];

    FALLBACK
        .iter()
        .map(|e| Enchantment {
            name: e.name.to_string(),
            max_level: e.max_level,
            anvil_cost: anvil_cost_from_weight(e.weight),
            min_cost: e.min_cost,
            max_cost: e.max_cost,
            weight: e.weight,
            category: e.category.to_string(),
            is_treasure: e.is_treasure,
            curse: e.curse,
            tradeable: e.tradeable,
            discoverable: e.discoverable,
            exclude: e.exclude.iter().map(|s| (*s).to_string()).collect(),
            slots: category_slots(e.category),
        })
        .collect()
}

/// Entrée de la table de repli embarquée.
struct FallbackEnchantment {
    name: &'static str,
    max_level: i32,
    min_cost: (i32, i32),
    max_cost: (i32, i32),
    weight: i32,
    category: &'static str,
    is_treasure: bool,
    curse: bool,
    tradeable: bool,
    discoverable: bool,
    exclude: &'static [&'static str],
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(reg: &'a [Enchantment], name: &str) -> &'a Enchantment {
        reg.iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name} manquant"))
    }

    #[test]
    fn fallback_contient_les_39_enchantements_vanilla() {
        let reg = fallback_enchantments();
        assert_eq!(reg.len(), 39);
        for name in [
            "sharpness",
            "protection",
            "mending",
            "frost_walker",
            "vanishing_curse",
            "sweeping",
        ] {
            find(&reg, name);
        }
    }

    #[test]
    fn fallback_utilise_si_json_absent_ou_invalide() {
        for reg in [
            build_registry(None),
            build_registry(Some("not json")),
            build_registry(Some("[]")),
        ] {
            assert_eq!(reg.len(), 39);
            assert_eq!(find(&reg, "sharpness").max_level, 5);
        }
    }

    #[test]
    fn valeurs_connues_sharpness_protection_mending() {
        let reg = fallback_enchantments();
        let sharpness = find(&reg, "sharpness");
        assert_eq!(sharpness.max_level, 5);
        assert_eq!(sharpness.anvil_cost, 1);
        assert!(!sharpness.is_treasure);
        assert_eq!(sharpness.slots, vec!["mainhand", "offhand"]);

        let protection = find(&reg, "protection");
        assert_eq!(protection.max_level, 4);
        assert_eq!(protection.anvil_cost, 1);
        assert_eq!(protection.slots, vec!["head", "chest", "legs", "feet"]);

        let mending = find(&reg, "mending");
        assert_eq!(mending.max_level, 1);
        assert_eq!(mending.anvil_cost, 4);
        assert!(mending.is_treasure);
    }

    #[test]
    fn flags_tresor() {
        let reg = fallback_enchantments();
        for name in [
            "frost_walker",
            "soul_speed",
            "swift_sneak",
            "mending",
            "binding_curse",
            "vanishing_curse",
        ] {
            assert!(find(&reg, name).is_treasure, "{name} doit être trésor");
        }
        for name in [
            "sharpness",
            "protection",
            "efficiency",
            "power",
            "unbreaking",
        ] {
            assert!(
                !find(&reg, name).is_treasure,
                "{name} ne doit pas être trésor"
            );
        }
    }

    #[test]
    fn json_reel_est_parse_si_present() {
        let Ok(text) = std::fs::read_to_string(ENCHANTMENTS_PATH) else {
            return; // corpus absent : le repli est déjà couvert
        };
        let reg = parse_enchantments(&text).expect("enchantments.json valide");
        assert_eq!(reg.len(), 39);
        let sharpness = find(&reg, "sharpness");
        assert_eq!(sharpness.max_level, 5);
        assert_eq!(sharpness.anvil_cost, 1);
        assert_eq!(find(&reg, "protection").max_level, 4);
        let mending = find(&reg, "mending");
        assert_eq!(mending.max_level, 1);
        assert!(mending.is_treasure);
        assert_eq!(find(&reg, "silk_touch").anvil_cost, 8);
        assert_eq!(find(&reg, "fire_protection").anvil_cost, 2);
        // `minCost` du registre (`Enchantment.getMinCost`).
        // Sharpness et Protection : `1 + (level - 1) * 11` = `11 * level - 10`.
        assert_eq!(find(&reg, "sharpness").min_cost, (11, -10));
        assert_eq!(find(&reg, "protection").min_cost, (11, -10));
        assert_eq!(find(&reg, "sharpness").max_cost, (11, 10));
        assert_eq!(find(&reg, "protection").max_cost, (11, 1));
        assert_eq!(find(&reg, "sharpness").weight, 10);
        assert_eq!(find(&reg, "thorns").weight, 1);
        assert!(find(&reg, "binding_curse").curse);
        assert!(!find(&reg, "sharpness").curse);
        assert!(!find(&reg, "soul_speed").discoverable);
        assert!(!find(&reg, "swift_sneak").discoverable);
        assert!(find(&reg, "sharpness").discoverable);
    }

    #[test]
    fn exclusions_du_registre() {
        assert!(!are_compatible("sharpness", "smite"));
        assert!(!are_compatible("protection", "fire_protection"));
        assert!(!are_compatible("silk_touch", "fortune"));
        assert!(!are_compatible("silk_touch", "looting"));
        assert!(!are_compatible("multishot", "piercing"));
        assert!(!are_compatible("riptide", "channeling"));
        assert!(!are_compatible("infinity", "mending"));
        assert!(!are_compatible("depth_strider", "frost_walker"));
        // Même enchantement : `checkCompatibility` renvoie faux.
        assert!(!are_compatible("sharpness", "sharpness"));
        // Compatibles.
        assert!(are_compatible("sharpness", "looting"));
        assert!(are_compatible("mending", "unbreaking"));
        assert!(are_compatible("protection", "thorns"));
    }

    #[test]
    fn categories_item_vanilla() {
        // Épées : `WEAPON` (`SwordItem`). Les haches sont `DIGGER`.
        assert!(can_enchant("diamond_sword", "sharpness"));
        assert!(!can_enchant("netherite_axe", "sharpness"));
        assert!(can_enchant("netherite_axe", "efficiency"));
        assert!(!can_enchant("netherite_axe", "looting"));
        assert!(can_enchant("iron_sword", "looting"));
        assert!(!can_enchant("diamond_pickaxe", "sharpness"));

        // Pioches / pelles / houes / haches : digger.
        assert!(can_enchant("diamond_pickaxe", "efficiency"));
        assert!(can_enchant("wooden_shovel", "fortune"));
        assert!(can_enchant("golden_hoe", "silk_touch"));
        assert!(!can_enchant("diamond_sword", "efficiency"));
        assert!(!can_enchant("shears", "efficiency"));

        // Armures : catégories spécifiques.
        assert!(can_enchant("diamond_helmet", "protection"));
        assert!(can_enchant("diamond_chestplate", "thorns"));
        assert!(can_enchant("diamond_leggings", "swift_sneak"));
        assert!(can_enchant("diamond_boots", "feather_falling"));
        assert!(!can_enchant("diamond_helmet", "feather_falling"));
        assert!(!can_enchant("diamond_boots", "thorns"));
        assert!(can_enchant("turtle_helmet", "respiration"));

        // Élytra / bouclier.
        assert!(can_enchant("elytra", "unbreaking"));
        assert!(can_enchant("elytra", "binding_curse"));
        assert!(!can_enchant("elytra", "protection"));
        assert!(can_enchant("shield", "unbreaking"));
        assert!(!can_enchant("shield", "protection"));

        // Arcs / arbalètes / tridents / cannes.
        assert!(can_enchant("bow", "power"));
        assert!(!can_enchant("bow", "multishot"));
        assert!(can_enchant("crossbow", "multishot"));
        assert!(!can_enchant("crossbow", "power"));
        assert!(can_enchant("trident", "loyalty"));
        assert!(!can_enchant("trident", "sharpness"));
        assert!(can_enchant("fishing_rod", "lure"));
        assert!(!can_enchant("fishing_rod", "power"));

        // Item inconnu ou enchantement inconnu.
        assert!(!can_enchant("apple", "sharpness"));
        assert!(!can_enchant("diamond_sword", "unknown_enchant"));
        // Namespace accepté.
        assert!(can_enchant(
            "minecraft:diamond_sword",
            "minecraft:sharpness"
        ));
    }

    #[test]
    fn puissance_et_couts_lineaires() {
        assert_eq!(enchantment_power(1, 1, 5), 1);
        assert_eq!(enchantment_power(5, 1, 5), 5);
        assert_eq!(enchantment_power(9, 1, 5), 5);
        assert_eq!(enchantment_power(0, 1, 5), 1);
        assert_eq!(enchantment_power(3, 5, 1), 5); // bornes inversées

        // Protection : minCost {11,-10}, maxCost {11,1}.
        assert_eq!(get_min_cost(1, 11, -10), 1);
        assert_eq!(get_min_cost(4, 11, -10), 34);
        assert_eq!(get_max_cost(1, 11, 1), 12);
        assert_eq!(get_max_cost(4, 11, 1), 45);
    }

    #[test]
    fn registre_global_expose_les_memes_valeurs() {
        assert_eq!(all_enchantments().len(), 39);
        assert_eq!(max_level("sharpness"), 5);
        assert_eq!(max_level("protection"), 4);
        assert_eq!(max_level("mending"), 1);
        assert_eq!(max_level("inconnu"), 0);
        assert!(enchantment("minecraft:mending").is_some());
        assert!(enchantment("inconnu").is_none());
    }
}
