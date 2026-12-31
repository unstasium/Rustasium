// minecraft_data/loot.rs - Tables de butin Vanilla 1.20.1 (loot tables).
//
// Source : `data/minecraft/loot_tables/**` du client.jar, extraites dans
// `minecraft_data_json/loot_tables/**` (1091 fichiers, cf. le README du
// dossier). Le registre est **paresseux** : construit au premier appel
// (`table_exists`, `roll`…), il indexe les tables par chemin relatif sans
// extension (`chests/desert_pyramid`, `blocks/snow`, `entities/creeper`).
//
// ## Formats supportés
//
// - **pools** : `rolls` scalaire (`4.0`), `{type: uniform, min, max}`,
//   `{type: binomial, n, p}` ; conditions de pool ; `entries` ;
// - **entries** : `item` (`name`, `weight`, `functions`, `conditions`),
//   `tag` (`name`, `expand` — un item du tag tiré uniformément),
//   `loot_table` (imbriquée, profondeur bornée par construction),
//   `empty`, `alternatives` (premier enfant dont les conditions passent),
//   `sequence`/`group` (tous les enfants), `dynamic` → vide ;
// - **conditions** : `random_chance`, `random_chance_with_looting`
//   (`chance + niveau × looting_multiplier`, via [`LootContext::with_looting`]),
//   `survives_explosion`, `killed_by_player`,
//   `block_state_property` (état du bloc cassé), `location_check` (bloc
//   voisin à `offsetX/Y/Z`), `match_tool`, `table_bonus` (sans
//   enchantement : `chances[0]`), `inverted`, `any_of`/`all_of`,
//   `entity_properties` (prédicats `fishing_hook.in_open_water` et
//   `flags.is_on_fire`), `damage_source_properties`/inconnues → **permissives**
//   (`true`, documentées) ;
// - **functions** : `set_count` (`count` scalaire/uniforme/binomial, `add`),
//   `looting_enchant` (`count` continu × niveau, `limit`), `limit_count`
//   (`IntRange`), `apply_bonus`, `set_damage`, `set_name`,
//   `enchant_randomly`, `enchant_with_levels`, `set_potion`,
//   `furnace_smelt` (`SmeltItemFunction`), `set_stew_effect`,
//   `set_instrument`, `exploration_map` (via un résolveur de contexte).
//
// ## Approximations documentées
//
// - **Outils** : `LootContext.tool` porte l'outil tenu (`match_tool` :
//   cisailles, soie) et `apply_bonus` applique Fortune (`ore_drops`,
//   `uniform_bonus_count`, `binomial_with_bonus_count`). Main nue =
//   `HeldTool::NONE` : `match_tool` échoue, son `inverted` réussit —
//   herbe/fougère → graines à 12,5 %, liane/cisailles → rien, verre → rien ;
// - `looting_enchant` / `random_chance_with_looting` supposent un tueur
//   joueur : le niveau vient de `LootContext::looting` (0 par défaut, comme
//   sans Looting) ; `killed_by_player` reste permissif ;
// - `bonus_rolls` : `rolls + floor(bonus_rolls.getFloat × luck)` comme
//   `LootPool.addRandomItems` (`bonus_rolls` vaut `0.0` dans toutes les tables
//   Vanilla 1.20.1 livrées, le terme est donc nul sauf datapack) ;
// - `table_bonus` utilise le niveau de Fortune de l'outil (`chances[level]`) ;
// - `entity_properties` : seuls les prédicats `fishing_hook.in_open_water`
//   (`LootContext::open_water`) et `flags.is_on_fire`
//   (`LootContext::entity_on_fire`) sont évalués ; les autres prédicats
//   d'entité sont **permissifs** (`true`, documenté) ;
// - **`quality`** : poids effectif `max(floor(weight + quality × luck), 0)`,
//   comme `LootPoolSingletonContainer.EntryBase.getWeight` ; `luck` vient de
//   [`LootContext::luck`] (0 par défaut → aucune régression) ;
// - fonctions modélisées : `set_count`, `looting_enchant`, `limit_count`,
//   `apply_bonus`, `explosion_decay` (quand `explosion_radius` est fourni) ;
//   les fonctions à métadonnées (`set_damage`, `set_name`, `enchant_randomly`,
//   `enchant_with_levels`, `set_potion`, `furnace_smelt`, `set_stew_effect`,
//   `set_instrument`) ne s'appliquent que si le contexte active
//   [`LootContext::meta_functions`] ;
// - `set_name` résout le composant texte en chaîne lisible (`Component.getString`
//   dans la langue active) au moment du tirage : les styles/événements et la
//   résolution client ne sont pas conservés ;
// - `set_stew_effect` : un effet tiré au hasard dans la liste (ordre JSON),
//   durée `NumberProvider.getInt` × 20 sauf effet instantané, écrit dans
//   `ItemMeta::stew_effects` (premier effet du ragoût) ;
// - `set_instrument` : `#minecraft:regular_goat_horns`/`screaming_goat_horns`/
//   `goat_horns` (les autres tags instrument sont vides) ;
// - `furnace_smelt` : recette `smelting` 1.20.1 via
//   `minecraft_data::recipes::smelting_result` (pile inconnue conservée) ;
// - `exploration_map` : ne s'applique qu'à `minecraft:map` quand le contexte
//   fournit un résolveur ([`LootContext::with_exploration_map`], câblé par
//   l'ouverture des conteneurs avec le monde) ; la structure cible est
//   `#minecraft:on_treasure_maps` (`buried_treasure`) et la carte produite
//   devient un `filled_map` avec `ItemMeta::map_id` ; la décoration est déjà
//   appliquée aux `MapItemSavedData` (pas de `Decorations`/`MapColor` sur
//   l'item) ;
// - fonctions non modélisées (`set_nbt`, `copy_name`, `copy_nbt`, `copy_state`,
//   `set_contents`, `fill_player_head`, `set_attributes`,
//   `set_banner_pattern`, `set_enchantments`, `set_lore`, `set_container_loot_table`) :
//   **ignorées** (l'item reste tel quel) ; les drops d'explosion reconstituent
//   `copy_name`/`copy_nbt`/`set_contents` depuis les états de block entities ;
// - `location_check` sans accès au voisin (contexte « nu ») : condition
//   **permissive** (`true`).
//
// Le tirage est **déterministe** pour un générateur `u32` donné (même
// séquence `entity::rand01`, comme le reste du moteur).
//
// Surcharges de datapacks : `apply_datapack_loot` (appelée par
// `datapack::apply_world_datapacks`) clone les tables Vanilla, remplace une
// table `minecraft` en conservant son index stable, ajoute les namespaces
// custom en fin de registre, puis installe le résultat. La base Vanilla reste
// intacte et est réinstallée à chaque nouveau monde.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde_json::Value;

use super::datapack::{
    data_path_parts, Datapack, DatapackApplyIssue, DatapackApplyKind, DatapackApplyReport,
    DatapackOverride,
};
use crate::inventory::ItemStack;

use super::enchant;
use super::item_meta::{EnchantmentInstance, ItemMeta};

/// Racine des tables extraites (`data/minecraft/loot_tables/**`).
pub const LOOT_DIR: &str = "./minecraft_data_json/loot_tables";

/// Une pile tirée d'une table, avec ses métadonnées latérales éventuelles
/// (enchantements, durabilité, potion).
///
/// `ItemStack` reste `Copy` : comme dans [`crate::inventory::Inventory`], le
/// `ItemMeta` voyage **à côté** de la pile. Les tables sans fonction à
/// métadonnées produisent `meta: None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LootDrop {
    pub stack: ItemStack,
    pub meta: Option<ItemMeta>,
}

impl LootDrop {
    /// Pile seule (aucune métadonnée).
    pub fn stack_only(stack: ItemStack) -> Self {
        Self { stack, meta: None }
    }
}

// ────────────────────────────── Types publics ────────────────────────────────

/// `LootTable.type` (compteurs par catégorie).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableType {
    Chest,
    Block,
    Entity,
    Gift,
    /// `archaeology`, `fishing`, `barter`… et tout type inconnu.
    #[default]
    Other,
}

impl TableType {
    fn parse(name: &str) -> Self {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "chest" => TableType::Chest,
            "block" => TableType::Block,
            "entity" => TableType::Entity,
            "gift" => TableType::Gift,
            _ => TableType::Other,
        }
    }
}

/// Compteurs de tables par type (`counts()`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LootCounts {
    pub chest: usize,
    pub block: usize,
    pub entity: usize,
    pub gift: usize,
    pub other: usize,
}

impl LootCounts {
    pub fn total(&self) -> usize {
        self.chest + self.block + self.entity + self.gift + self.other
    }

    fn add(&mut self, ty: TableType) {
        match ty {
            TableType::Chest => self.chest += 1,
            TableType::Block => self.block += 1,
            TableType::Entity => self.entity += 1,
            TableType::Gift => self.gift += 1,
            TableType::Other => self.other += 1,
        }
    }
}

/// Outil tenu au moment de la casse (Vanilla `LootContextParams.TOOL`).
///
/// `item` : nom court sans namespace (`diamond_pickaxe`, `shears`) ;
/// `enchantments` : `(nom, niveau)` (`silk_touch`, `fortune`) ;
/// `shears` : cisailles (redondant avec `item`, exposé par lisibilité) ;
/// `correct_for_drops` : résultat de `hasCorrectToolForDrops` (tag
/// `mineable/*` + niveau de tier), calculé par l'appelant qui a accès à
/// l'inventaire — le contexte de butin ne connaît pas les piles.
#[derive(Clone, Copy)]
pub struct HeldTool<'a> {
    pub item: Option<&'a str>,
    pub enchantments: &'a [(&'a str, i32)],
    pub shears: bool,
    pub correct_for_drops: bool,
}

impl<'a> HeldTool<'a> {
    /// Main nue (`ItemStack.EMPTY`) : aucun outil, aucun enchantement.
    pub const NONE: HeldTool<'static> = HeldTool {
        item: None,
        enchantments: &[],
        shears: false,
        correct_for_drops: false,
    };

    /// Outil nu (sans enchantement), rangé avec son verdict de récolte.
    pub fn new(item: &'a str, correct_for_drops: bool) -> Self {
        Self {
            item: Some(item.strip_prefix("minecraft:").unwrap_or(item)),
            enchantments: &[],
            shears: item.strip_prefix("minecraft:").unwrap_or(item) == "shears",
            correct_for_drops,
        }
    }

    /// Niveau d'un enchantement (`0` s'il est absent).
    pub fn level(&self, name: &str) -> i32 {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        self.enchantments
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, level)| *level)
            .unwrap_or(0)
    }

    /// Cisailles tenues (`ShearsItem`).
    pub fn is_shears(&self) -> bool {
        self.shears
            || self
                .item
                .is_some_and(|item| item.strip_prefix("minecraft:").unwrap_or(item) == "shears")
    }
}

/// Contexte d'évaluation d'une table.
///
/// `state` : état du bloc cassé (`block_state_property` — `layers` de la
/// neige, `half` des portes, `part` des lits…) ; `None` → les conditions de
/// propriété échouent (tables de coffres : aucun état).
///
/// `neighbor` : lecture d'un bloc **relatif** au bloc cassé (dx, dy, dz) —
/// utilisé par `location_check` (moitié haute de la grande herbe…) et par le
/// choix de la moitié « qui drop » (porte basse, tête de lit). `None` =
/// inconnu → condition permissive.
///
/// `tool` : outil tenu (`match_tool` : cisailles, soie ; `fortune` :
/// `apply_bonus`). `HeldTool::NONE` = main nue.
///
/// `luck` : `LootContext.getLuck()` (attribut `generic.luck` + Luck of the
/// Sea pour la pêche) — pondère les entrées par leur `quality`.
///
/// `open_water` : résultat de `FishingHook.isOpenWaterFishing()` pour le
/// prédicat `fishing_hook.in_open_water` ; `None` = entité inconnue (condition
/// permissive).
///
/// `meta_functions` : active `set_damage`, `enchant_randomly`,
/// `enchant_with_levels` et `set_potion` (désactivées par défaut pour ne pas
/// déplacer les tirages existants).
///
/// `looting` : niveau de `Enchantments.MOB_LOOTING` du tueur joueur
/// (`EnchantmentHelper.getMobLooting`), 0 sans Looting. N'est lu que par les
/// tables d'entités, quand le tueur est le joueur.
/// Résolveur d'`exploration_map` fourni par l'appelant qui a le monde et le
/// registre de cartes : `(decoration, zoom, search_radius, skip_existing) ->
/// Some(map_id)` ou `None` si aucune structure cible n'existe.
pub type ExplorationMapResolver<'a> =
    dyn Fn(&str, u8, i32, bool) -> Option<i32> + 'a;

pub struct LootContext<'a> {
    pub state: Option<u16>,
    pub neighbor: &'a dyn Fn(i32, i32, i32) -> Option<u16>,
    pub tool: HeldTool<'a>,
    pub luck: f32,
    pub open_water: Option<bool>,
    /// `EntityFlagsPredicate.isOnFire` évalué par `entity_properties` ;
    /// `None` = entité inconnue (condition permissive).
    pub entity_on_fire: Option<bool>,
    pub meta_functions: bool,
    pub looting: i32,
    /// `LootContextParams.EXPLOSION_RADIUS` : présent pour
    /// `Explosion.BlockInteraction.DESTROY_WITH_DECAY` (condition
    /// `survives_explosion`, fonction `explosion_decay`).
    pub explosion_radius: Option<f32>,
    /// Résolveur d'`exploration_map` (aucun hors monde : la fonction est
    /// ignorée et la carte reste une `map` ordinaire).
    pub exploration_map: Option<&'a ExplorationMapResolver<'a>>,
}

fn no_neighbor(_dx: i32, _dy: i32, _dz: i32) -> Option<u16> {
    None
}

impl<'a> LootContext<'a> {
    /// Contexte sans bloc (coffres, tables d'entités) : aucun état, aucun
    /// voisin.
    pub fn bare() -> Self {
        Self {
            state: None,
            neighbor: &no_neighbor,
            tool: HeldTool::NONE,
            luck: 0.0,
            open_water: None,
            entity_on_fire: None,
            meta_functions: false,
            looting: 0,
            explosion_radius: None,
            exploration_map: None,
        }
    }

    /// Contexte d'un bloc cassé, sans accès aux voisins (conditions
    /// `location_check` permissives), à mains nues.
    pub fn with_state(state: u16) -> Self {
        Self {
            state: Some(state),
            neighbor: &no_neighbor,
            tool: HeldTool::NONE,
            luck: 0.0,
            open_water: None,
            entity_on_fire: None,
            meta_functions: false,
            looting: 0,
            explosion_radius: None,
            exploration_map: None,
        }
    }

    /// Contexte d'un bloc cassé avec l'outil tenu.
    pub fn with_state_tool(state: u16, tool: HeldTool<'a>) -> Self {
        Self {
            state: Some(state),
            neighbor: &no_neighbor,
            tool,
            luck: 0.0,
            open_water: None,
            entity_on_fire: None,
            meta_functions: false,
            looting: 0,
            explosion_radius: None,
            exploration_map: None,
        }
    }

    /// Contexte d'un bloc cassé avec voisinage et outil.
    pub fn with_neighbor_tool(
        state: u16,
        neighbor: &'a dyn Fn(i32, i32, i32) -> Option<u16>,
        tool: HeldTool<'a>,
    ) -> Self {
        Self {
            state: Some(state),
            neighbor,
            tool,
            luck: 0.0,
            open_water: None,
            entity_on_fire: None,
            meta_functions: false,
            looting: 0,
            explosion_radius: None,
            exploration_map: None,
        }
    }

    /// `LootContext.getLuck()`.
    pub fn with_luck(mut self, luck: f32) -> Self {
        self.luck = luck;
        self
    }

    /// Prédicat `fishing_hook.in_open_water`.
    pub fn with_open_water(mut self, open_water: bool) -> Self {
        self.open_water = Some(open_water);
        self
    }

    /// Prédicat `entity_properties` `flags.is_on_fire` (`Entity.isOnFire`).
    pub fn with_entity_on_fire(mut self, on_fire: bool) -> Self {
        self.entity_on_fire = Some(on_fire);
        self
    }

    /// Active les fonctions à métadonnées (`set_damage`, `enchant_*`,
    /// `set_potion`).
    pub fn with_meta_functions(mut self) -> Self {
        self.meta_functions = true;
        self
    }

    /// `EnchantmentHelper.getMobLooting(killer)` : niveau de Looting du tueur
    /// joueur (0 sans enchantement).
    pub fn with_looting(mut self, level: i32) -> Self {
        self.looting = level.max(0);
        self
    }

    /// `LootContextParams.EXPLOSION_RADIUS` : rayon d'une explosion
    /// `DESTROY_WITH_DECAY` (condition `survives_explosion` et fonction
    /// `explosion_decay`).
    pub fn with_explosion_radius(mut self, radius: f32) -> Self {
        self.explosion_radius = Some(radius);
        self
    }

    /// Fournit le résolveur d'`exploration_map` (monde + registre de cartes).
    pub fn with_exploration_map(
        mut self,
        resolver: &'a ExplorationMapResolver<'a>,
    ) -> Self {
        self.exploration_map = Some(resolver);
        self
    }
}

// ───────────────────────────── Registre paresseux ────────────────────────────

/// Une table de butin parsée.
#[derive(Debug, Clone, Default)]
struct LootTable {
    ty: TableType,
    pools: Vec<Pool>,
}

#[derive(Debug, Clone)]
struct Pool {
    conditions: Vec<Condition>,
    rolls: CountFn,
    bonus_rolls: CountFn,
    entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
enum Entry {
    Item {
        name: String,
        weight: i32,
        quality: i32,
        functions: Vec<Function>,
        conditions: Vec<Condition>,
    },
    Tag {
        name: String,
        weight: i32,
        quality: i32,
        functions: Vec<Function>,
        conditions: Vec<Condition>,
    },
    Table {
        name: String,
        weight: i32,
        quality: i32,
        conditions: Vec<Condition>,
    },
    Empty {
        weight: i32,
        quality: i32,
    },
    Alternatives(Vec<Entry>),
    Sequence(Vec<Entry>),
}

impl Entry {
    /// Poids de base et `quality` (`LootPoolSingletonContainer`).
    fn weight_quality(&self) -> (i32, i32) {
        match self {
            Entry::Item { weight, quality, .. }
            | Entry::Tag { weight, quality, .. }
            | Entry::Table { weight, quality, .. }
            | Entry::Empty { weight, quality } => (*weight, *quality),
            Entry::Alternatives(_) | Entry::Sequence(_) => (1, 0),
        }
    }

    /// `LootPoolSingletonContainer.EntryBase.getWeight(luck)` :
    /// `max(floor(weight + quality × luck), 0)` — une entrée de poids nul est
    /// exclue du tirage (`LootPool.addRandomItem`).
    fn weight_with_luck(&self, luck: f32) -> i32 {
        let (weight, quality) = self.weight_quality();
        ((weight as f32 + quality as f32 * luck).floor() as i32).max(0)
    }

    fn conditions(&self) -> &[Condition] {
        match self {
            Entry::Item { conditions, .. }
            | Entry::Tag { conditions, .. }
            | Entry::Table { conditions, .. } => conditions,
            Entry::Empty { .. } | Entry::Alternatives(_) | Entry::Sequence(_) => &[],
        }
    }
}

/// Générateur de quantité (`rolls`, `set_count`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum CountFn {
    Fixed(f32),
    Uniform { min: f32, max: f32 },
    Binomial { n: f32, p: f32 },
}

impl CountFn {
    fn sample(&self, rng: &mut u32) -> i32 {
        match *self {
            CountFn::Fixed(v) => v.round() as i32,
            CountFn::Uniform { min, max } => {
                let lo = min.min(max);
                let hi = min.max(max);
                if hi <= lo {
                    return lo.round() as i32;
                }
                // `UniformGenerator` : `min + nextInt(max - min + 1)`.
                let v = lo + crate::entity::rand01(rng) * (hi - lo + 1.0);
                (v as i32).clamp(lo.round() as i32, hi.round() as i32)
            }
            CountFn::Binomial { n, p } => {
                let mut k = 0;
                for _ in 0..n.max(0.0).round() as i32 {
                    if crate::entity::rand01(rng) < p {
                        k += 1;
                    }
                }
                k
            }
        }
    }

    /// `NumberProvider.getFloat` : uniforme **continu** `[min, max)` (utilisé
    /// par `set_damage`, jamais arrondi).
    fn sample_f32(&self, rng: &mut u32) -> f32 {
        match *self {
            CountFn::Fixed(v) => v,
            CountFn::Uniform { min, max } => {
                let lo = min.min(max);
                let hi = min.max(max);
                if hi <= lo {
                    lo
                } else {
                    lo + crate::entity::rand01(rng) * (hi - lo)
                }
            }
            CountFn::Binomial { .. } => self.sample(rng) as f32,
        }
    }
}

/// Fonction appliquée à une pile (`LootItemConditionalFunction`) : conditions
/// évaluées avant l'exécution (`conditions` du JSON), dans l'ordre des
/// fonctions de l'entrée.
#[derive(Debug, Clone, PartialEq)]
struct Function {
    kind: FunctionKind,
    conditions: Vec<Condition>,
}

impl Function {
    fn new(kind: FunctionKind, conditions: Vec<Condition>) -> Self {
        Self { kind, conditions }
    }
}

/// Corps d'une fonction de butin (`LootItemFunction`).
#[derive(Debug, Clone, PartialEq)]
enum FunctionKind {
    /// `set_count` : remplace la quantité (`add`) ou l'ajoute.
    SetCount { count: CountFn, add: bool },
    /// `apply_bonus` : multiplicateur de Fortune (`EnchantmentHelper`).
    ApplyBonus {
        enchantment: String,
        formula: BonusFormula,
        bonus_multiplier: i32,
    },
    /// `looting_enchant` (`LootingEnchantFunction`) : ajoute
    /// `round(niveau × count.getFloat())`, puis plafonne à `limit` si > 0.
    LootingEnchant { count: CountFn, limit: i32 },
    /// `set_damage` (`SetItemDamageFunction`) : fraction de durabilité perdue.
    SetDamage { damage: CountFn, add: bool },
    /// `enchant_randomly` (`EnchantRandomlyFunction`) : liste blanche vide =
    /// enchantements applicables à l'item (ou tous pour un livre).
    EnchantRandomly { enchantments: Vec<String> },
    /// `enchant_with_levels` (`EnchantWithLevelsFunction`).
    EnchantWithLevels { levels: CountFn, treasure: bool },
    /// `set_potion` (`SetPotionFunction`) : identifiant court (`water`).
    SetPotion { id: String },
    /// `limit_count` (`LimitCount` + `IntRange`) : borne la quantité.
    LimitCount {
        min: Option<CountFn>,
        max: Option<CountFn>,
    },
    /// `set_name` (`SetNameFunction`) : nom personnalisé (texte résolu).
    SetName { name: String },
    /// `furnace_smelt` (`SmeltItemFunction`).
    FurnaceSmelt,
    /// `set_stew_effect` (`SetStewEffectFunction`) : liste ordonnée
    /// `(effect_id, durée NumberProvider en secondes)`.
    SetStewEffect { effects: Vec<(i32, CountFn)> },
    /// `set_instrument` (`SetInstrumentFunction`) : identifiant de tag
    /// d'instruments (sans `#`).
    SetInstrument { options: String },
    /// `exploration_map` (`ExplorationMapFunction`) : transforme une `map` en
    /// `filled_map` vers la structure la plus proche.
    ExplorationMap {
        decoration: String,
        zoom: u8,
        search_radius: i32,
        skip_existing_chunks: bool,
    },
    /// `explosion_decay` (`ApplyExplosionDecay`) : chaque élément de la pile
    /// survit avec `1 / rayon` quand `explosion_radius` est fourni.
    ExplosionDecay,
}

/// Formules Vanilla de `apply_bonus` (1.20.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BonusFormula {
    /// `OreDrops` : `count × max(1, nextInt(level+2) - 1)`.
    OreDrops,
    /// `UniformBonusCount` : `count + nextInt(bonusMultiplier × level + 1)`.
    UniformBonusCount,
    /// `BinomialWithBonusCount` : `count + Σ nextInt(bonusMultiplier + 1)`.
    BinomialWithBonusCount,
}

/// Condition d'une entrée ou d'un pool (`LootItemCondition`).
#[derive(Debug, Clone, PartialEq)]
enum Condition {
    RandomChance(f32),
    RandomChanceWithLooting {
        chance: f32,
        looting_multiplier: f32,
    },
    SurvivesExplosion,
    KilledByPlayer,
    BlockState {
        block: String,
        properties: Vec<(String, String)>,
    },
    /// `match_tool` : items et/ou enchantements requis (cisailles, soie).
    MatchTool {
        items: Vec<String>,
        enchantments: Vec<(String, i32)>,
    },
    LocationCheck {
        offset: (i32, i32, i32),
        block: Option<String>,
        properties: Vec<(String, String)>,
    },
    TableBonus {
        chances: Vec<f32>,
    },
    /// `entity_properties` → `type_specific.fishing_hook.in_open_water`.
    FishingOpenWater(bool),
    /// `entity_properties` → `flags.is_on_fire`.
    EntityOnFire(bool),
    Inverted(Box<Condition>),
    AnyOf(Vec<Condition>),
    AllOf(Vec<Condition>),
    /// Condition permissive (prédicat non évalué, condition inconnue).
    Always,
}

#[derive(Clone)]
struct LootRegistry {
    names: Vec<String>,
    by_name: HashMap<String, u16>,
    tables: Vec<LootTable>,
    counts: LootCounts,
}

impl LootRegistry {
    fn load() -> Self {
        let root = Path::new(LOOT_DIR);
        let mut files: Vec<PathBuf> = walkdir::WalkDir::new(root)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
            .collect();
        files.sort();
        let mut names = Vec::with_capacity(files.len());
        let mut by_name = HashMap::with_capacity(files.len());
        let mut tables = Vec::with_capacity(files.len());
        let mut counts = LootCounts::default();
        for path in files {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.with_extension("");
            let Some(name) = rel.to_str() else { continue };
            let name = name.replace('\\', "/");
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let table = parse_table(&json);
            counts.add(table.ty);
            by_name.insert(name.clone(), names.len() as u16);
            names.push(name);
            tables.push(table);
        }
        Self {
            names,
            by_name,
            tables,
            counts,
        }
    }

    fn table(&self, name: &str) -> Option<&LootTable> {
        self.by_name
            .get(&normalize(name))
            .map(|&i| &self.tables[i as usize])
    }
}

/// Registre Vanilla immuable (lu à la première utilisation).
static BASE: OnceLock<LootRegistry> = OnceLock::new();
/// Registre effectif courant (base ou base + surcharges de datapacks).
static CURRENT: RwLock<Option<&'static LootRegistry>> = RwLock::new(None);

fn base_registry() -> &'static LootRegistry {
    BASE.get_or_init(LootRegistry::load)
}

fn registry() -> &'static LootRegistry {
    CURRENT
        .read()
        .ok()
        .and_then(|guard| *guard)
        .unwrap_or_else(base_registry)
}

/// Réinstalle les tables Vanilla : aucune surcharge de datapack.
///
/// Appelé au début de chaque [`super::datapack::apply_world_datapacks`], donc
/// les surcharges d'un monde précédent ne survivent jamais au chargement d'un
/// autre monde. Les index des tables Vanilla restent stables (persistance des
/// coffres) ; les tables ajoutées par un pack sont simplement ignorées après
/// réinitialisation.
pub(crate) fn reset_datapack_overrides() {
    let base = base_registry();
    if let Ok(mut guard) = CURRENT.write() {
        *guard = Some(base);
    }
}

fn install_effective(reg: LootRegistry) {
    let leaked: &'static LootRegistry = Box::leak(Box::new(reg));
    if let Ok(mut guard) = CURRENT.write() {
        *guard = Some(leaked);
    }
}

fn recount_tables(reg: &mut LootRegistry) {
    let mut counts = LootCounts::default();
    for table in &reg.tables {
        counts.add(table.ty);
    }
    reg.counts = counts;
}

fn apply_issue(report: &mut DatapackApplyReport, pack: &str, path: &str, error: impl Into<String>) {
    report.errors.push(DatapackApplyIssue {
        pack: pack.to_string(),
        path: path.to_string(),
        kind: DatapackApplyKind::LootTable,
        error: error.into(),
    });
}

/// Nom d'une table de datapack : chemin nu pour `minecraft` (comme les tables
/// Vanilla), préfixé pour un namespace custom (`mypack:custom/table`).
fn datapack_table_key(namespace: &str, relative: &str) -> String {
    let stem = relative.strip_suffix(".json").unwrap_or(relative);
    if namespace == "minecraft" {
        stem.to_string()
    } else {
        format!("{namespace}:{stem}")
    }
}

/// Applique les tables de butin des `packs` (ordre de priorité croissante).
/// Une table `minecraft` remplace la table Vanilla de même chemin en gardant
/// son **index stable** ; les autres sont ajoutées en fin de registre.
pub(crate) fn apply_datapack_loot(packs: &[Datapack], report: &mut DatapackApplyReport) {
    let mut reg = base_registry().clone();
    let mut changed = false;

    for pack in packs {
        for file in &pack.files {
            let Some((namespace, tail)) = data_path_parts(file) else {
                continue;
            };
            let Some(table_rel) = tail
                .strip_prefix("loot_tables/")
                .or_else(|| tail.strip_prefix("loot_table/"))
            else {
                continue;
            };
            if !table_rel.ends_with(".json") {
                continue;
            }
            let key = datapack_table_key(namespace, table_rel);
            let value = match pack.read_file(file) {
                Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                    Ok(value) => value,
                    Err(e) => {
                        apply_issue(report, &pack.name, file, format!("JSON invalide : {e}"));
                        continue;
                    }
                },
                Err(e) => {
                    apply_issue(report, &pack.name, file, e.to_string());
                    continue;
                }
            };
            if !value.is_object() {
                apply_issue(report, &pack.name, file, "objet JSON attendu");
                continue;
            }
            let table = parse_table(&value);
            let replaced = if let Some(&index) = reg.by_name.get(&key) {
                reg.tables[index as usize] = table;
                true
            } else {
                match u16::try_from(reg.names.len()) {
                    Ok(index) => {
                        reg.by_name.insert(key.clone(), index);
                        reg.names.push(key.clone());
                        reg.tables.push(table);
                        false
                    }
                    Err(_) => {
                        apply_issue(
                            report,
                            &pack.name,
                            file,
                            "trop de tables de butin (index u16 dépassé)",
                        );
                        continue;
                    }
                }
            };
            report.loot_tables_applied += 1;
            if replaced {
                report.loot_tables_overridden += 1;
            }
            report.overrides.push(DatapackOverride {
                pack: pack.name.clone(),
                kind: DatapackApplyKind::LootTable,
                id: key,
                replaced,
            });
            changed = true;
        }
    }

    if changed {
        recount_tables(&mut reg);
        install_effective(reg);
    }
}

/// Normalise un nom de table (`minecraft:` retiré, `\` → `/`).
fn normalize(name: &str) -> String {
    name.strip_prefix("minecraft:")
        .unwrap_or(name)
        .replace('\\', "/")
}

// ─────────────────────────────── API publique ────────────────────────────────

/// Nombre de tables indexées.
pub fn table_count() -> usize {
    registry().names.len()
}

/// La table `name` existe-t-elle (`chests/desert_pyramid`, avec ou sans
/// préfixe `minecraft:`) ?
pub fn table_exists(name: &str) -> bool {
    registry().by_name.contains_key(&normalize(name))
}

/// Compteurs de tables par type.
pub fn counts() -> LootCounts {
    registry().counts
}

/// Index stable d'une table (ordre lexicographique des chemins) — utilisé
/// pour persister une table dans `block_entities.json` (`HashMap<String, i64>`
/// ne porte que des entiers).
pub fn index_of(name: &str) -> Option<u16> {
    registry().by_name.get(&normalize(name)).copied()
}

/// Nom d'une table depuis son index stable.
pub fn table_name(index: u16) -> Option<&'static str> {
    registry().names.get(index as usize).map(|s| s.as_str())
}

/// La table de blocs `<block>` existe-t-elle (`blocks/<block>.json`) ?
pub fn block_table_exists(block: &str) -> bool {
    table_exists(&format!("blocks/{block}"))
}

/// Tirage d'une table **sans contexte** (coffres, cadeaux) : table complète
/// (`pools` → `entries` → fonctions), déterministe pour un `rng` donné.
pub fn roll(table: &str, rng: &mut u32) -> Vec<ItemStack> {
    roll_with(table, &LootContext::bare(), rng)
}

/// Tirage d'une table avec contexte de bloc.
pub fn roll_with(table: &str, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<ItemStack> {
    roll_drops_with(table, ctx, rng)
        .into_iter()
        .map(|drop| drop.stack)
        .collect()
}

/// `Util.shuffle(list, random)` : Fisher-Yates décroissant (`i` de `n` à 2,
/// `j = nextInt(i)`, échange `i-1` et `j`). Le RNG du moteur (`u32` xorshift)
/// remplace le `RandomSource` Java (écart documenté, comme le reste du loot).
fn shuffle_with_rng<T>(list: &mut [T], rng: &mut u32) {
    let mut i = list.len();
    while i > 1 {
        let j = crate::entity::rand_int(rng, i as u32) as usize;
        list.swap(i - 1, j);
        i -= 1;
    }
}

/// `LootTable.fill` : tire déjà effectué, répartit `drops` dans `slots` en
/// reproduisant exactement `getAvailableSlots` (mélange des cases vides),
/// `shuffleAndSplitItems` (découpage aléatoire des piles > 1 tant qu'il reste
/// de la place, puis mélange) et l'affectation `list.remove(list.size()-1)`.
///
/// Les piles **avec métadonnées** restent indivises tant que leur `count` ne
/// change pas ; lors d'un découpage, chaque moitié conserve ses métadonnées
/// (`ItemStack.split` copie le `tag`). Le RNG `rng` est consommé dans le même
/// ordre que Vanilla (cases disponibles, découpages, mélange final), seul le
/// générateur sous-jacent diffère.
pub fn fill_slots_drops(
    slots: &mut [ItemStack],
    drops: Vec<LootDrop>,
    rng: &mut u32,
) -> Vec<Option<ItemMeta>> {
    let n = slots.len();
    let mut metas: Vec<Option<ItemMeta>> = vec![None; n];
    // `getAvailableSlots` + `Util.shuffle(availableSlots, random)` : Vanilla
    // appelle ce mélange **avant** `shuffleAndSplitItems`.
    let mut available: Vec<usize> = (0..n).filter(|&i| slots[i].is_empty()).collect();
    shuffle_with_rng(&mut available, rng);
    let available_count = available.len();

    // `shuffleAndSplitItems` : retire les vides, isole les piles > 1, puis les
    // coupe au hasard (montant `1..=count/2`) tant que de la place reste.
    let mut out: Vec<LootDrop> = Vec::new();
    let mut multi: Vec<LootDrop> = Vec::new();
    for drop in drops {
        if drop.stack.is_empty() {
            continue;
        }
        if drop.stack.count > 1 {
            multi.push(drop);
        } else {
            out.push(drop);
        }
    }
    while available_count as i64 - out.len() as i64 - multi.len() as i64 > 0 && !multi.is_empty() {
        let idx = crate::entity::rand_int(rng, multi.len() as u32) as usize;
        let mut stack = multi.remove(idx);
        let max_split = (stack.stack.count / 2).max(1) as u32;
        let amount = 1 + crate::entity::rand_int(rng, max_split) as u8;
        let mut piece = stack.clone();
        piece.stack.count = amount;
        stack.stack.count -= amount;
        let keep_big = stack.stack.count > 1 && crate::entity::rand_int(rng, 2) != 0;
        if keep_big {
            multi.push(stack);
        } else {
            out.push(stack);
        }
        let keep_piece = piece.stack.count > 1 && crate::entity::rand_int(rng, 2) != 0;
        if keep_piece {
            multi.push(piece);
        } else {
            out.push(piece);
        }
    }
    out.extend(multi);
    shuffle_with_rng(&mut out, rng);

    // `list.remove(list.size() - 1)` : les drops mélangés écrasent les cases
    // depuis la fin du tableau mélangé.
    for drop in out {
        let Some(slot) = available.pop() else {
            break;
        };
        slots[slot] = drop.stack;
        metas[slot] = drop.meta;
    }
    metas
}

/// Tirage d'une table par index stable (`loot_table` persistant d'un coffre).
pub fn roll_index(index: u16, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<ItemStack> {
    roll_drops_index(index, ctx, rng)
        .into_iter()
        .map(|drop| drop.stack)
        .collect()
}

/// Tirage d'une table en conservant les métadonnées (`ItemMeta`) produites
/// par `set_damage`, `enchant_randomly`, `enchant_with_levels` et
/// `set_potion` (activées par [`LootContext::with_meta_functions`]).
pub fn roll_drops(table: &str, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<LootDrop> {
    roll_drops_with(table, ctx, rng)
}

/// [`roll_drops`] avec contexte explicite.
pub fn roll_drops_with(table: &str, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<LootDrop> {
    let Some(&index) = registry().by_name.get(&normalize(table)) else {
        return Vec::new();
    };
    roll_drops_index(index, ctx, rng)
}

/// [`roll_drops`] par index stable.
pub fn roll_drops_index(index: u16, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<LootDrop> {
    let mut out = Vec::new();
    if let Some(table) = registry().tables.get(index as usize) {
        generate_table(table, ctx, rng, &mut out);
    }
    out
}

/// Tirage de la table de blocs `blocks/<block>` (vide si absente).
pub fn roll_block(block: &str, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<ItemStack> {
    roll_with(&format!("blocks/{block}"), ctx, rng)
}

/// Variante de [`roll_block`] conservant les métadonnées (`LootDrop` :
/// `set_damage`, `enchant_*`, `set_potion`) pour les drops d'explosions.
pub fn roll_block_drops(block: &str, ctx: &LootContext<'_>, rng: &mut u32) -> Vec<LootDrop> {
    roll_drops(&format!("blocks/{block}"), ctx, rng)
}

/// Vrai si la table de butin `blocks/<block>` existe (extraite du jar).
///
/// Permet de distinguer « table absente » (repli Prismarine) de « table
/// présente mais résultat vide » (fidèle : verre sans soie, etc.).
pub fn has_block_table(block: &str) -> bool {
    registry()
        .by_name
        .contains_key(&normalize(&format!("blocks/{block}")))
}

// ────────────────────────────── Évaluation ───────────────────────────────────

fn generate_table(
    table: &LootTable,
    ctx: &LootContext<'_>,
    rng: &mut u32,
    out: &mut Vec<LootDrop>,
) {
    for pool in &table.pools {
        if !conditions_pass(&pool.conditions, ctx, rng) {
            continue;
        }
        let rolls = (pool.rolls.sample(rng)
            + (pool.bonus_rolls.sample_f32(rng) * ctx.luck).floor() as i32)
            .max(0);
        if pool.entries.is_empty() || rolls == 0 {
            continue;
        }
        for _ in 0..rolls {
            // `LootPool.addRandomItem` : conditions (`expand`) puis poids
            // `max(floor(weight + quality × luck), 0)` ; les entrées de poids
            // nul sont écartées. Une seule entrée éligible = pas de tirage.
            let eligible: Vec<&Entry> = pool
                .entries
                .iter()
                .filter(|e| conditions_pass(e.conditions(), ctx, rng))
                .filter(|e| e.weight_with_luck(ctx.luck) > 0)
                .collect();
            match eligible.len() {
                0 => {}
                1 => eval_entry_body(eligible[0], ctx, rng, out),
                _ => {
                    let total: i32 = eligible
                        .iter()
                        .map(|e| e.weight_with_luck(ctx.luck))
                        .sum();
                    let mut pick = (crate::entity::rand01(rng) * total as f32) as i32;
                    let mut chosen = eligible[eligible.len() - 1];
                    for e in &eligible {
                        pick -= e.weight_with_luck(ctx.luck);
                        if pick < 0 {
                            chosen = e;
                            break;
                        }
                    }
                    eval_entry_body(chosen, ctx, rng, out);
                }
            }
        }
    }
}

fn conditions_pass(conditions: &[Condition], ctx: &LootContext<'_>, rng: &mut u32) -> bool {
    conditions.iter().all(|c| c.pass(ctx, rng))
}

/// Évalue une entrée (conditions comprises) — utilisé par `sequence`/`group`.
fn eval_entry(entry: &Entry, ctx: &LootContext<'_>, rng: &mut u32, out: &mut Vec<LootDrop>) {
    if conditions_pass(entry.conditions(), ctx, rng) {
        eval_entry_body(entry, ctx, rng, out);
    }
}

/// Évalue le corps d'une entrée (conditions **déjà testées**).
fn eval_entry_body(entry: &Entry, ctx: &LootContext<'_>, rng: &mut u32, out: &mut Vec<LootDrop>) {
    match entry {
        Entry::Item {
            name, functions, ..
        } => {
            if let Some(drop) = item_drop(name, functions, ctx, rng) {
                out.push(drop);
            }
        }
        Entry::Tag {
            name, functions, ..
        } => {
            let Some(items) = crate::minecraft_data::tag_items(name) else {
                return;
            };
            if items.is_empty() {
                return;
            }
            let idx =
                ((crate::entity::rand01(rng) * items.len() as f32) as usize).min(items.len() - 1);
            let id = items[idx];
            let count = count_from_functions(functions, ctx, rng);
            if count <= 0 {
                return;
            }
            let mut drop = LootDrop::stack_only(ItemStack::new_item(
                id.min(u16::MAX as u32) as u16,
                count.min(crate::inventory::MAX_STACK as i32) as u8,
            ));
            apply_item_functions(&mut drop, functions, ctx, rng);
            if !drop.stack.is_empty() {
                out.push(drop);
            }
        }
        Entry::Table { name, .. } => {
            if let Some(table) = registry().table(name) {
                generate_table(table, ctx, rng, out);
            }
        }
        Entry::Empty { .. } => {}
        Entry::Alternatives(children) => {
            // `AlternativesEntry` : premier enfant dont les conditions passent.
            for child in children {
                if conditions_pass(child.conditions(), ctx, rng) {
                    eval_entry_body(child, ctx, rng, out);
                    break;
                }
            }
        }
        Entry::Sequence(children) => {
            for child in children {
                eval_entry(child, ctx, rng, out);
            }
        }
    }
}

/// Quantité initiale (1) modifiée par les fonctions `set_count`,
/// `looting_enchant` et `apply_bonus` (Fortune), dans l'ordre de la table
/// Vanilla.
fn count_from_functions(functions: &[Function], ctx: &LootContext<'_>, rng: &mut u32) -> i32 {
    let mut count = 1i32;
    for f in functions {
        // Seules les fonctions de quantité sont traitées ici ; leurs
        // conditions sont évaluées une fois, avant leur exécution.
        if !matches!(
            f.kind,
            FunctionKind::SetCount { .. }
                | FunctionKind::LootingEnchant { .. }
                | FunctionKind::ApplyBonus { .. }
                | FunctionKind::LimitCount { .. }
        ) {
            continue;
        }
        if !conditions_pass(&f.conditions, ctx, rng) {
            continue;
        }
        match &f.kind {
            FunctionKind::SetCount { count: c, add } => {
                let v = c.sample(rng);
                count = if *add { count + v } else { v };
            }
            FunctionKind::LootingEnchant { count: c, limit } => {
                let level = ctx.looting.max(0);
                if level == 0 {
                    continue;
                }
                let extra = (level as f32 * c.sample_f32(rng)).round() as i32;
                count = count.saturating_add(extra);
                if *limit > 0 && count > *limit {
                    count = *limit;
                }
            }
            FunctionKind::ApplyBonus {
                enchantment,
                formula,
                bonus_multiplier,
            } => {
                let level = ctx.tool.level(enchantment);
                if level <= 0 {
                    continue;
                }
                count = bonus_count(*formula, count, level, *bonus_multiplier, rng);
            }
            // `LimitCount.run` : `IntRange.clamp` — `min.getInt` puis
            // `max.getInt` (ordre d'évaluation de `Mth.clamp`).
            FunctionKind::LimitCount { min, max } => match (min, max) {
                (None, None) => {}
                (Some(lo), None) => count = count.max(lo.sample(rng)),
                (None, Some(hi)) => count = count.min(hi.sample(rng)),
                (Some(lo), Some(hi)) => {
                    let lo = lo.sample(rng);
                    let hi = hi.sample(rng);
                    count = count.clamp(lo.min(hi), lo.max(hi));
                }
            },
            _ => {}
        }
    }
    count
}

/// `nextInt(bound)` déterministe sur `rand01` (Vanilla `RandomSource`).
fn next_int(rng: &mut u32, bound: i32) -> i32 {
    if bound <= 0 {
        return 0;
    }
    ((crate::entity::rand01(rng) * bound as f32) as i32).clamp(0, bound - 1)
}

/// Formules `apply_bonus` (1.20.1) :
/// - `OreDrops` : `count × max(1, nextInt(level + 2) - 1)` ;
/// - `UniformBonusCount` : `count + nextInt(bonusMultiplier × level + 1)` ;
/// - `BinomialWithBonusCount` : `count + Σ_{level} nextInt(bonusMultiplier + 1)`.
fn bonus_count(
    formula: BonusFormula,
    count: i32,
    level: i32,
    bonus_multiplier: i32,
    rng: &mut u32,
) -> i32 {
    match formula {
        BonusFormula::OreDrops => {
            let roll = (next_int(rng, level + 2) - 1).max(0);
            count.saturating_mul(roll + 1)
        }
        BonusFormula::UniformBonusCount => {
            count.saturating_add(next_int(rng, bonus_multiplier.saturating_mul(level) + 1))
        }
        BonusFormula::BinomialWithBonusCount => {
            let mut extra = 0;
            for _ in 0..level {
                extra += next_int(rng, bonus_multiplier + 1);
            }
            count.saturating_add(extra)
        }
    }
}

/// Pile d'un item de table : **bloc** quand le nom est un bloc (icône du
/// registre de rendu), sinon **item pur** (`textures/item/<nom>.png`).
fn item_drop(
    name: &str,
    functions: &[Function],
    ctx: &LootContext<'_>,
    rng: &mut u32,
) -> Option<LootDrop> {
    let count = count_from_functions(functions, ctx, rng);
    if count <= 0 {
        return None;
    }
    let count = count.min(crate::inventory::MAX_STACK as i32) as u8;
    let stack = if let Some(block) = crate::minecraft_data::id_by_name(name) {
        ItemStack::new(block, count)
    } else if let Some(item) =
        crate::minecraft_data::item_id_by_name(name).and_then(|id| u16::try_from(id).ok())
    {
        ItemStack::new_item(item, count)
    } else {
        return None;
    };
    let mut drop = LootDrop::stack_only(stack);
    apply_item_functions(&mut drop, functions, ctx, rng);
    if drop.stack.is_empty() {
        return None;
    }
    Some(drop)
}

/// Nom court de l'item d'une pile (`block_name` pour un bloc).
fn stack_item_name(stack: ItemStack) -> &'static str {
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    }
}

/// Métadonnées de la pile, créées à la demande.
fn ensure_meta(drop: &mut LootDrop) -> &mut ItemMeta {
    drop.meta.get_or_insert_with(ItemMeta::new)
}

/// Applique les fonctions **à métadonnées** (`set_damage`, `enchant_*`,
/// `set_potion`) après le calcul de la quantité. `set_count`,
/// `looting_enchant` et `apply_bonus` sont déjà appliqués par
/// [`count_from_functions`] (l'ordre des tirages Vanilla est conservé :
/// quantité d'abord, puis fonctions).
fn apply_item_functions(
    drop: &mut LootDrop,
    functions: &[Function],
    ctx: &LootContext<'_>,
    rng: &mut u32,
) {
    for f in functions {
        if matches!(
            f.kind,
            FunctionKind::SetCount { .. }
                | FunctionKind::ApplyBonus { .. }
                | FunctionKind::LootingEnchant { .. }
                | FunctionKind::LimitCount { .. }
        ) {
            continue;
        }
        if !conditions_pass(&f.conditions, ctx, rng) {
            continue;
        }
        match &f.kind {
            FunctionKind::SetCount { .. }
            | FunctionKind::ApplyBonus { .. }
            | FunctionKind::LootingEnchant { .. }
            | FunctionKind::LimitCount { .. } => {}
            FunctionKind::SetName { name } => {
                if ctx.meta_functions && !name.is_empty() {
                    ensure_meta(drop).custom_name = Some(name.clone());
                }
            }
            FunctionKind::FurnaceSmelt => {
                if !ctx.meta_functions || drop.stack.is_empty() {
                    continue;
                }
                // `SmeltItemFunction.run` : résultat copié avec le même compte
                // (`copyWithCount`), aucun autre tag hérité.
                if let Some((out, _)) =
                    crate::minecraft_data::recipes::smelting_result(drop.stack)
                {
                    if !out.is_empty() {
                        let count = drop.stack.count;
                        drop.stack = out;
                        drop.stack.count = count;
                        drop.meta = None;
                    }
                }
            }
            FunctionKind::SetStewEffect { effects } => {
                if !ctx.meta_functions
                    || effects.is_empty()
                    || stack_item_name(drop.stack) != "suspicious_stew"
                {
                    continue;
                }
                let index = next_int(rng, effects.len() as i32) as usize;
                let (effect_id, duration) = &effects[index.min(effects.len() - 1)];
                let mut ticks = duration.sample(rng);
                if !crate::minecraft_data::mob_effect_is_instant(*effect_id) {
                    ticks = ticks.saturating_mul(20);
                }
                let meta = ensure_meta(drop);
                meta.stew_effects.clear();
                meta.stew_effects.push(crate::minecraft_data::StewEffect {
                    effect_id: *effect_id,
                    duration: ticks,
                });
            }
            FunctionKind::SetInstrument { options } => {
                if !ctx.meta_functions {
                    continue;
                }
                let list: &[&str] = match options.as_str() {
                    "regular_goat_horns" => &crate::world::instrument::REGULAR_GOAT_HORNS,
                    "screaming_goat_horns" => &crate::world::instrument::SCREAMING_GOAT_HORNS,
                    "goat_horns" => &crate::world::instrument::GOAT_HORNS,
                    _ => &[],
                };
                if list.is_empty() {
                    continue;
                }
                let index = next_int(rng, list.len() as i32) as usize;
                let id = list[index.min(list.len() - 1)];
                ensure_meta(drop).instrument = Some(format!("minecraft:{id}"));
            }
            FunctionKind::SetDamage { damage, add } => {
                if !ctx.meta_functions || !drop.stack.is_damageable() {
                    continue;
                }
                let max = drop.stack.max_damage() as f32;
                if max <= 0.0 {
                    continue;
                }
                // `SetItemDamageFunction.run` : `f` = 1 − damage/max si `add`,
                // puis `1 − clamp(damage + f, 0, 1)`, arrondi vers le bas.
                let existing = if *add {
                    1.0 - drop.stack.damage as f32 / max
                } else {
                    0.0
                };
                let frac = damage.sample_f32(rng);
                let lost = 1.0 - (frac + existing).clamp(0.0, 1.0);
                drop.stack.damage = (lost * max).floor().max(0.0) as u16;
                ensure_meta(drop).damage = drop.stack.damage as i32;
            }
            FunctionKind::EnchantRandomly { enchantments } => {
                if ctx.meta_functions {
                    enchant_randomly(drop, enchantments, rng);
                }
            }
            FunctionKind::EnchantWithLevels { levels, treasure } => {
                if ctx.meta_functions {
                    let level = levels.sample(rng);
                    enchant_with_levels(drop, level, *treasure, rng);
                }
            }
            FunctionKind::ExplorationMap {
                decoration,
                zoom,
                search_radius,
                skip_existing_chunks,
            } => {
                if !ctx.meta_functions || stack_item_name(drop.stack) != "map" {
                    continue;
                }
                let Some(resolver) = ctx.exploration_map else {
                    continue;
                };
                let Some(map_id) = resolver(
                    decoration,
                    *zoom,
                    *search_radius,
                    *skip_existing_chunks,
                ) else {
                    continue;
                };
                let Some(filled_map_id) = crate::minecraft_data::item_id_by_name("filled_map")
                    .and_then(|id| u16::try_from(id).ok())
                else {
                    continue;
                };
                let count = drop.stack.count;
                drop.stack = crate::inventory::ItemStack::new_item(filled_map_id, count);
                drop.meta = Some(crate::minecraft_data::ItemMeta::with_map_id(map_id));
            }
            FunctionKind::ExplosionDecay => {
                if let Some(radius) = ctx.explosion_radius {
                    let chance = 1.0 / radius;
                    let count = drop.stack.count as i32;
                    let mut kept = 0i32;
                    for _ in 0..count {
                        if crate::entity::rand01(rng) <= chance {
                            kept += 1;
                        }
                    }
                    drop.stack.count = kept.clamp(0, crate::inventory::MAX_STACK as i32) as u8;
                }
            }
            FunctionKind::SetPotion { id } => {
                if ctx.meta_functions && !id.is_empty() {
                    ensure_meta(drop).potion = Some(id.clone());
                }
            }
        }
    }
}

/// `Item.getEnchantmentValue()` des items de butin : table des matériaux
/// d'outils/armures, `1` par défaut (épée/arc/canne/livre Vanilla).
fn item_enchantment_value(name: &str) -> i32 {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if name == "book" || name == "enchanted_book" {
        return 1;
    }
    // `Tiers` : bois 15, pierre 5, fer 14, or 22, diamant 10, netherite 15.
    const TIER_VALUES: &[(&str, i32)] = &[
        ("netherite", 15),
        ("diamond", 10),
        ("golden", 22),
        ("iron", 14),
        ("chainmail", 12),
        ("stone", 5),
        ("wooden", 15),
        ("leather", 15),
        ("turtle", 15),
    ];
    for (material, value) in TIER_VALUES {
        if name.starts_with(material)
            && (name.ends_with("_sword")
                || name.ends_with("_pickaxe")
                || name.ends_with("_axe")
                || name.ends_with("_shovel")
                || name.ends_with("_hoe")
                || name.ends_with("_helmet")
                || name.ends_with("_chestplate")
                || name.ends_with("_leggings")
                || name.ends_with("_boots"))
        {
            return *value;
        }
    }
    1
}

/// `EnchantmentHelper.getAvailableEnchantmentResults` : enchantements
/// découvrables (trésor autorisé), applicables à l'item (ou tous pour un
/// livre), dont un niveau a un coût `[min, max]` encadrant `level`.
fn available_enchantments(
    level: i32,
    item_name: &str,
    treasure: bool,
    is_book: bool,
) -> Vec<EnchantmentInstance> {
    let mut out = Vec::new();
    for e in enchant::all_enchantments() {
        if (!treasure && e.is_treasure) || !e.discoverable {
            continue;
        }
        if !is_book && !enchant::can_enchant(item_name, &e.name) {
            continue;
        }
        for lvl in (1..=e.max_level).rev() {
            let min = enchant::min_cost(&e.name, lvl);
            let max = enchant::max_cost(&e.name, lvl);
            if level >= min && level <= max {
                out.push(EnchantmentInstance::new(&e.name, lvl));
                break;
            }
        }
    }
    out
}

/// `WeightedRandom.getRandomItem` : tirage pondéré par la rareté.
fn pick_weighted(
    list: &[EnchantmentInstance],
    rng: &mut u32,
) -> Option<EnchantmentInstance> {
    if list.is_empty() {
        return None;
    }
    let total: i32 = list
        .iter()
        .map(|i| enchant::weight(&i.id).max(1))
        .sum();
    let mut pick = (crate::entity::rand01(rng) * total as f32) as i32;
    for inst in list {
        pick -= enchant::weight(&inst.id).max(1);
        if pick < 0 {
            return Some(inst.clone());
        }
    }
    list.last().cloned()
}

/// Applique une liste d'enchantements à la pile ; un `book` devient
/// `enchanted_book` (`EnchantedBookItem.addEnchantment`).
fn apply_enchantments(drop: &mut LootDrop, list: &[EnchantmentInstance], is_book: bool) {
    if list.is_empty() {
        return;
    }
    if is_book {
        if let Some(id) = crate::minecraft_data::item_id_u16("enchanted_book") {
            drop.stack = ItemStack::new_item(id, 1);
        }
    }
    let meta = ensure_meta(drop);
    meta.enchantments.extend_from_slice(list);
}

/// `EnchantmentHelper.enchantItem` (via `enchant_with_levels`).
fn enchant_with_levels(drop: &mut LootDrop, level: i32, treasure: bool, rng: &mut u32) {
    let name = stack_item_name(drop.stack);
    let is_book = name == "book";
    let value = item_enchantment_value(name);
    if value <= 0 {
        return;
    }
    let mut level = level as f32;
    level += 1.0
        + next_int(rng, value / 4 + 1) as f32
        + next_int(rng, value / 4 + 1) as f32;
    let f = (crate::entity::rand01(rng) + crate::entity::rand01(rng) - 1.0) * 0.15;
    level = ((level + level * f).round() as i32).max(1) as f32;

    let mut available = available_enchantments(level as i32, name, treasure, is_book);
    let mut chosen: Vec<EnchantmentInstance> = Vec::new();
    if let Some(inst) = pick_weighted(&available, rng) {
        chosen.push(inst);
    }
    while next_int(rng, 50) <= level as i32 {
        if let Some(last) = chosen.last() {
            available.retain(|inst| enchant::are_compatible(&inst.id, &last.id));
        }
        if available.is_empty() {
            break;
        }
        if let Some(inst) = pick_weighted(&available, rng) {
            chosen.push(inst);
        }
        level /= 2.0;
    }
    apply_enchantments(drop, &chosen, is_book);
}

/// `EnchantmentHelper.enchantItem(rng, stack, level, treasure)` : applique
/// les enchantements tirés à `stack` via `meta` (même chemin que
/// `enchant_with_levels` des tables de butin, réutilisé par les squelettes du
/// piège à squelettes `SkeletonTrapGoal`).
pub fn enchant_item_with_levels(
    stack: &mut ItemStack,
    meta: &mut Option<ItemMeta>,
    level: i32,
    treasure: bool,
    rng: &mut u32,
) {
    let mut drop = LootDrop {
        stack: *stack,
        meta: meta.clone(),
    };
    enchant_with_levels(&mut drop, level, treasure, rng);
    *stack = drop.stack;
    *meta = drop.meta;
}

/// `EnchantRandomlyFunction.run` : liste blanche éventuelle, sinon tous les
/// enchantements découvrables applicables (ou tous pour un livre).
fn enchant_randomly(drop: &mut LootDrop, whitelist: &[String], rng: &mut u32) {
    let name = stack_item_name(drop.stack);
    let is_book = name == "book";
    let candidates: Vec<&enchant::Enchantment> = if whitelist.is_empty() {
        enchant::all_enchantments()
            .iter()
            .filter(|e| e.discoverable && (is_book || enchant::can_enchant(name, &e.name)))
            .collect()
    } else {
        whitelist
            .iter()
            .filter_map(|id| enchant::enchantment(id))
            .collect()
    };
    if candidates.is_empty() {
        return;
    }
    let idx = next_int(rng, candidates.len() as i32) as usize;
    let ench = candidates[idx];
    // `Enchantment.getMinLevel()` vaut 1 pour tous les enchantements Vanilla.
    let level = 1 + next_int(rng, ench.max_level);
    apply_enchantments(
        drop,
        &[EnchantmentInstance::new(&ench.name, level)],
        is_book,
    );
}

impl Condition {
    fn pass(&self, ctx: &LootContext<'_>, rng: &mut u32) -> bool {
        match self {
            Condition::Always | Condition::KilledByPlayer => true,
            // `ExplosionCondition` : `nextFloat() <= 1 / rayon` quand le rayon
            // d'explosion est fourni (`DESTROY_WITH_DECAY`), sinon vrai.
            Condition::SurvivesExplosion => match ctx.explosion_radius {
                Some(radius) => crate::entity::rand01(rng) <= 1.0 / radius,
                None => true,
            },
            Condition::RandomChance(chance) => crate::entity::rand01(rng) < *chance,
            // `RandomChanceWithLootingCondition` :
            // `chance + niveau × looting_multiplier`, plafonné à 1.
            Condition::RandomChanceWithLooting {
                chance,
                looting_multiplier,
            } => {
                let effective =
                    (*chance + *looting_multiplier * ctx.looting.max(0) as f32).min(1.0);
                crate::entity::rand01(rng) < effective
            }
            // `table_bonus` : `chances[fortune]` (dernier niveau si dépassé).
            Condition::TableBonus { chances } => {
                let level = ctx.tool.level("fortune").max(0) as usize;
                let chance = chances
                    .get(level)
                    .or_else(|| chances.last())
                    .copied()
                    .unwrap_or(0.0);
                crate::entity::rand01(rng) < chance
            }
            // `FishingHookPredicate` : comparé à `isOpenWaterFishing()`. Sans
            // entité de pêche dans le contexte, permissif (comme les autres
            // prédicats d'entité).
            Condition::FishingOpenWater(expected) => {
                ctx.open_water.map_or(true, |actual| actual == *expected)
            }
            Condition::EntityOnFire(expected) => {
                ctx.entity_on_fire.map_or(true, |actual| actual == *expected)
            }
            Condition::BlockState { block, properties } => {
                let Some(state) = ctx.state else {
                    return false;
                };
                state_matches(state, block.as_str(), properties)
            }
            // Outil tenu : `MatchTool` (cisailles, soie…) compare le nom et les
            // enchantements. Main nue → échec (son `inverted` réussit).
            Condition::MatchTool {
                items,
                enchantments,
            } => {
                let Some(item) = ctx.tool.item else {
                    return false;
                };
                let item = item.strip_prefix("minecraft:").unwrap_or(item);
                let item_ok = items.is_empty()
                    || items
                        .iter()
                        .any(|i| i.strip_prefix("minecraft:").unwrap_or(i) == item);
                let ench_ok = enchantments
                    .iter()
                    .all(|(name, min)| ctx.tool.level(name) >= *min);
                item_ok && ench_ok
            }
            Condition::LocationCheck {
                offset,
                block,
                properties,
            } => {
                let Some(state) = (ctx.neighbor)(offset.0, offset.1, offset.2) else {
                    // Voisin inconnu (contexte nu) : permissif.
                    return true;
                };
                let block_ok = match block {
                    Some(name) => {
                        crate::minecraft_data::block_name(crate::world::block::block_of_state(
                            state,
                        )) == name.as_str()
                    }
                    None => true,
                };
                block_ok && properties_match(state, properties)
            }
            Condition::Inverted(inner) => !inner.pass(ctx, rng),
            Condition::AnyOf(list) => list.iter().any(|c| c.pass(ctx, rng)),
            Condition::AllOf(list) => list.iter().all(|c| c.pass(ctx, rng)),
        }
    }
}

fn state_matches(state: u16, block: &str, properties: &[(String, String)]) -> bool {
    crate::minecraft_data::block_name(crate::world::block::block_of_state(state)) == block
        && properties_match(state, properties)
}

fn properties_match(state: u16, properties: &[(String, String)]) -> bool {
    properties
        .iter()
        .all(|(key, value)| crate::world::block::property(state, key) == Some(value.as_str()))
}

// ──────────────────────────────── Parsing ────────────────────────────────────

fn parse_table(json: &Value) -> LootTable {
    let ty = json
        .get("type")
        .and_then(|v| v.as_str())
        .map(TableType::parse)
        .unwrap_or_default();
    let pools = json
        .get("pools")
        .and_then(|v| v.as_array())
        .map(|pools| pools.iter().map(parse_pool).collect())
        .unwrap_or_default();
    LootTable { ty, pools }
}

fn parse_pool(json: &Value) -> Pool {
    Pool {
        conditions: parse_conditions(json.get("conditions")),
        rolls: json
            .get("rolls")
            .map(parse_count)
            .unwrap_or(CountFn::Fixed(1.0)),
        bonus_rolls: json
            .get("bonus_rolls")
            .map(parse_count)
            .unwrap_or(CountFn::Fixed(0.0)),
        entries: json
            .get("entries")
            .and_then(|v| v.as_array())
            .map(|list| list.iter().filter_map(parse_entry).collect())
            .unwrap_or_default(),
    }
}

fn parse_entry(json: &Value) -> Option<Entry> {
    let ty = json.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let weight = json.get("weight").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
    let quality = json.get("quality").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let conditions = parse_conditions(json.get("conditions"));
    let functions: Vec<Function> = json
        .get("functions")
        .and_then(|v| v.as_array())
        .map(|list| list.iter().filter_map(parse_function).collect())
        .unwrap_or_default();
    Some(match ty.strip_prefix("minecraft:").unwrap_or(ty) {
        "item" => Entry::Item {
            name: normalize(json.get("name").and_then(|v| v.as_str()).unwrap_or("")),
            weight,
            quality,
            functions,
            conditions,
        },
        "tag" => Entry::Tag {
            name: normalize(json.get("name").and_then(|v| v.as_str()).unwrap_or("")),
            weight,
            quality,
            functions,
            conditions,
        },
        "loot_table" => Entry::Table {
            name: normalize(
                json.get("value")
                    .or_else(|| json.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            ),
            weight,
            quality,
            conditions,
        },
        "empty" => Entry::Empty { weight, quality },
        "alternatives" | "sequence" | "group" => {
            let children: Vec<Entry> = json
                .get("children")
                .and_then(|v| v.as_array())
                .map(|list| list.iter().filter_map(parse_entry).collect())
                .unwrap_or_default();
            if ty.ends_with("alternatives") {
                Entry::Alternatives(children)
            } else {
                // `group` = tous les enfants (même évaluation que `sequence`) ;
                // les conditions de groupe sont portées par le pool parent en
                // 1.20.1 (aucun `group` dans les données livrées).
                Entry::Sequence(children)
            }
        }
        // `dynamic` (contenu dérivé de l'entité) : rien de portable.
        _ => return None,
    })
}

fn parse_function(json: &Value) -> Option<Function> {
    let conditions = parse_conditions(json.get("conditions"));
    let kind = parse_function_kind(json)?;
    Some(Function::new(kind, conditions))
}

fn parse_function_kind(json: &Value) -> Option<FunctionKind> {
    let ty = json.get("function").and_then(|v| v.as_str()).unwrap_or("");
    match ty.strip_prefix("minecraft:").unwrap_or(ty) {
        "set_count" => Some(FunctionKind::SetCount {
            count: json
                .get("count")
                .map(parse_count)
                .unwrap_or(CountFn::Fixed(1.0)),
            add: json.get("add").and_then(|v| v.as_bool()).unwrap_or(false),
        }),
        "apply_bonus" => {
            let formula = match normalize(
                json.get("formula").and_then(|v| v.as_str()).unwrap_or(""),
            )
            .as_str()
            {
                "ore_drops" => BonusFormula::OreDrops,
                "uniform_bonus_count" => BonusFormula::UniformBonusCount,
                "binomial_with_bonus_count" => BonusFormula::BinomialWithBonusCount,
                // Formule inconnue : ne modifie pas la quantité.
                _ => return None,
            };
            Some(FunctionKind::ApplyBonus {
                enchantment: normalize(
                    json.get("enchantment")
                        .and_then(|v| v.as_str())
                        .unwrap_or("fortune"),
                ),
                formula,
                bonus_multiplier: json
                    .pointer("/parameters/bonusMultiplier")
                    .or_else(|| json.pointer("/parameters/bonus_multiplier"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1) as i32,
            })
        }
        "looting_enchant" => Some(FunctionKind::LootingEnchant {
            count: json
                .get("count")
                .map(parse_count)
                .unwrap_or(CountFn::Fixed(1.0)),
            limit: json.get("limit").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        }),
        "set_damage" => Some(FunctionKind::SetDamage {
            damage: json
                .get("damage")
                .map(parse_count)
                .unwrap_or(CountFn::Fixed(0.0)),
            add: json.get("add").and_then(|v| v.as_bool()).unwrap_or(false),
        }),
        "enchant_randomly" => Some(FunctionKind::EnchantRandomly {
            enchantments: json
                .get("enchantments")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str())
                        .map(normalize)
                        .collect()
                })
                .unwrap_or_default(),
        }),
        "enchant_with_levels" => Some(FunctionKind::EnchantWithLevels {
            levels: json
                .get("levels")
                .map(parse_count)
                .unwrap_or(CountFn::Fixed(1.0)),
            treasure: json.get("treasure").and_then(|v| v.as_bool()).unwrap_or(false),
        }),
        "set_potion" => Some(FunctionKind::SetPotion {
            id: normalize(json.get("id").and_then(|v| v.as_str()).unwrap_or("")),
        }),
        "limit_count" => {
            let limit = json.get("limit");
            let provider = |key: &str| -> Option<CountFn> {
                limit.and_then(|l| l.get(key)).map(parse_count)
            };
            // `IntRange.exact` : un scalaire direct vaut min = max.
            if let Some(Value::Number(n)) = limit {
                let v = CountFn::Fixed(n.as_f64().unwrap_or(0.0) as f32);
                return Some(FunctionKind::LimitCount {
                    min: Some(v),
                    max: Some(v),
                });
            }
            Some(FunctionKind::LimitCount {
                min: provider("min"),
                max: provider("max"),
            })
        }
        "set_name" => {
            let name = json
                .get("name")
                .map(component_text)
                .unwrap_or_default();
            Some(FunctionKind::SetName { name })
        }
        "furnace_smelt" => Some(FunctionKind::FurnaceSmelt),
        "set_stew_effect" => {
            let mut effects = Vec::new();
            if let Some(list) = json.get("effects").and_then(|v| v.as_array()) {
                for entry in list {
                    let Some(name) = entry.get("type").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let short = normalize(name);
                    let Some(effect_id) = crate::minecraft_data::mob_effect_id(&short) else {
                        continue;
                    };
                    let duration = entry
                        .get("duration")
                        .map(parse_count)
                        .unwrap_or(CountFn::Fixed(1.0));
                    effects.push((effect_id, duration));
                }
            }
            Some(FunctionKind::SetStewEffect { effects })
        }
        "set_instrument" => {
            let options = json
                .get("options")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim_start_matches('#');
            Some(FunctionKind::SetInstrument {
                options: normalize(options),
            })
        }
        "exploration_map" => Some(FunctionKind::ExplorationMap {
            decoration: json
                .get("decoration")
                .and_then(|v| v.as_str())
                .unwrap_or("mansion")
                .to_lowercase(),
            zoom: json
                .get("zoom")
                .and_then(|v| v.as_i64())
                .unwrap_or(2)
                .clamp(0, 4) as u8,
            search_radius: json
                .get("search_radius")
                .and_then(|v| v.as_i64())
                .unwrap_or(50) as i32,
            skip_existing_chunks: json
                .get("skip_existing_chunks")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
        }),
        "explosion_decay" => Some(FunctionKind::ExplosionDecay),
        // `set_nbt`, `copy_*`, `set_contents`… : ignorées (documenté en tête).
        _ => None,
    }
}

/// Texte lisible d'un composant JSON (`Component.getString`) : styles ignorés,
/// `translate` résolu dans la langue active, `extra`/tableaux concaténés.
fn component_text(value: &Value) -> String {
    crate::command::components::from_json(value)
        .into_iter()
        .map(|segment| segment.text)
        .collect()
}

/// `rolls` / `count` : scalaire ou `{type: uniform|binomial, …}`.
fn parse_count(json: &Value) -> CountFn {
    match json {
        Value::Number(n) => CountFn::Fixed(n.as_f64().unwrap_or(1.0) as f32),
        Value::Object(_) => {
            let ty = json
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("minecraft:uniform")
                .strip_prefix("minecraft:")
                .unwrap_or("uniform");
            match ty {
                "binomial" => CountFn::Binomial {
                    n: number(json.get("n"), 1.0),
                    p: number(json.get("p"), 0.0),
                },
                _ => CountFn::Uniform {
                    min: number(json.get("min"), 0.0),
                    max: number(json.get("max"), 1.0),
                },
            }
        }
        _ => CountFn::Fixed(1.0),
    }
}

fn number(value: Option<&Value>, default: f32) -> f32 {
    value
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        .unwrap_or(default)
}

fn parse_conditions(value: Option<&Value>) -> Vec<Condition> {
    value
        .and_then(|v| v.as_array())
        .map(|list| list.iter().map(parse_condition).collect())
        .unwrap_or_default()
}

fn parse_condition(json: &Value) -> Condition {
    let ty = json.get("condition").and_then(|v| v.as_str()).unwrap_or("");
    match ty.strip_prefix("minecraft:").unwrap_or(ty) {
        "random_chance" => Condition::RandomChance(number(json.get("chance"), 0.0)),
        "random_chance_with_looting" => Condition::RandomChanceWithLooting {
            chance: number(json.get("chance"), 0.0),
            looting_multiplier: number(json.get("looting_multiplier"), 0.01),
        },
        "survives_explosion" => Condition::SurvivesExplosion,
        "killed_by_player" => Condition::KilledByPlayer,
        // Prédicats `entity_properties` modélisés : pêche en eau libre et
        // entité en feu (`flags.is_on_fire`) ; les autres restent permissifs.
        "entity_properties" => {
            if let Some(expected) = json
                .pointer("/predicate/type_specific/in_open_water")
                .and_then(|v| v.as_bool())
            {
                Condition::FishingOpenWater(expected)
            } else if let Some(expected) =
                json.pointer("/predicate/flags/is_on_fire").and_then(|v| v.as_bool())
            {
                Condition::EntityOnFire(expected)
            } else {
                Condition::Always
            }
        }
        "block_state_property" => Condition::BlockState {
            block: normalize(json.get("block").and_then(|v| v.as_str()).unwrap_or("")),
            properties: parse_properties(json.get("properties")),
        },
        "match_tool" => Condition::MatchTool {
            items: json
                .pointer("/predicate/items")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str())
                        .map(normalize)
                        .collect()
                })
                .unwrap_or_default(),
            enchantments: json
                .pointer("/predicate/enchantments")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|e| {
                            let name = normalize(e.get("enchantment")?.as_str()?);
                            let min = e
                                .pointer("/levels/min")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(1) as i32;
                            Some((name, min))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        },
        "location_check" => Condition::LocationCheck {
            offset: (
                number(json.get("offsetX"), 0.0).round() as i32,
                number(json.get("offsetY"), 0.0).round() as i32,
                number(json.get("offsetZ"), 0.0).round() as i32,
            ),
            block: json
                .pointer("/predicate/block/blocks")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
                .map(normalize),
            properties: parse_properties(json.pointer("/predicate/block/state")),
        },
        "table_bonus" => Condition::TableBonus {
            chances: json
                .get("chances")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_f64())
                        .map(|v| v as f32)
                        .collect()
                })
                .unwrap_or_default(),
        },
        "inverted" => Condition::Inverted(Box::new(
            json.get("term")
                .map(parse_condition)
                .unwrap_or(Condition::Always),
        )),
        "any_of" => Condition::AnyOf(
            json.get("terms")
                .and_then(|v| v.as_array())
                .map(|list| list.iter().map(parse_condition).collect())
                .unwrap_or_default(),
        ),
        "all_of" => Condition::AllOf(
            json.get("terms")
                .and_then(|v| v.as_array())
                .map(|list| list.iter().map(parse_condition).collect())
                .unwrap_or_default(),
        ),
        // `entity_properties`, `damage_source_properties`, inconnues :
        // permissives (prédicats d'entité non évalués).
        _ => Condition::Always,
    }
}

fn parse_properties(value: Option<&Value>) -> Vec<(String, String)> {
    let Some(Value::Object(map)) = value else {
        return Vec::new();
    };
    map.iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(s) => s.clone(),
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => n.to_string(),
                other => other.to_string(),
            };
            (key.clone(), value)
        })
        .collect()
}

// ─────────────────────────────── Tests ───────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    /// `bonus_rolls` : `rolls + floor(bonus_rolls.getFloat × luck)`, comme
    /// `LootPool.addRandomItems` (les tables Vanilla livrées portent `0.0`).
    #[test]
    fn bonus_rolls_depend_de_la_chance() {
        data();
        let table = parse_table(&serde_json::json!({
            "pools": [{
                "rolls": 1.0,
                "bonus_rolls": 0.5,
                "entries": [{
                    "type": "minecraft:item",
                    "name": "minecraft:stone",
                    "weight": 1
                }]
            }]
        }));
        let sample = |luck: f32, rng_seed: u32| {
            let ctx = LootContext::bare().with_luck(luck);
            let mut rng = rng_seed;
            let mut out = Vec::new();
            generate_table(&table, &ctx, &mut rng, &mut out);
            out.len()
        };
        assert_eq!(sample(0.0, 1), 1, "sans chance : rolls seuls");
        assert_eq!(sample(4.0, 1), 3, "1 + floor(0.5 × 4) = 3");
        assert_eq!(sample(-2.0, 1), 0, "1 + floor(-1) = 0");
        assert_eq!(sample(1.0, 1), 1, "1 + floor(0.5) = 1");
    }

    /// Le registre indexe les tables extraites ; les compteurs par type
    /// couvrent les quatre types Vanilla + les autres (pêche, archéologie…).
    #[test]
    fn registry_indexes_extracted_tables_and_counts_types() {
        data();
        let counts = counts();
        assert_eq!(counts.total(), table_count(), "compteurs = tables indexées");
        assert!(
            counts.chest >= 40,
            "coffres de structures ({})",
            counts.chest
        );
        assert!(counts.block >= 900, "tables de blocs ({})", counts.block);
        assert!(counts.entity >= 60, "tables d'entités ({})", counts.entity);
        assert!(counts.gift >= 10, "tables gift ({})", counts.gift);
        assert!(counts.other >= 5, "autres (pêche, archéologie…)");
        assert!(table_exists("chests/desert_pyramid"));
        assert!(
            table_exists("minecraft:chests/shipwreck_treasure"),
            "préfixe toléré"
        );
        assert!(table_exists("blocks/snow"));
        assert!(!table_exists("chests/__inconnue__"));
        assert!(block_table_exists("acacia_door"));
        assert!(!block_table_exists("__bloc_inconnu__"));
    }

    /// Index stable ⇄ nom (persistance `block_entities.json`).
    #[test]
    fn index_round_trip_is_stable() {
        data();
        let index = index_of("chests/desert_pyramid").expect("table connue");
        assert_eq!(table_name(index), Some("chests/desert_pyramid"));
        assert_eq!(index_of("minecraft:chests/desert_pyramid"), Some(index));
        assert_eq!(index_of("chests/__inconnue__"), None);
        assert_eq!(table_name(u16::MAX), None);
    }

    /// Pyramide du désert : la table réelle — 2 pools de tirages (2-4 et 4)
    /// plus 1 tirage de « rareté » (gabarit de forge) — donne entre 1 et 9
    /// piles, déterministes pour une graine donnée, avec les quantités
    /// `set_count` de la table.
    #[test]
    fn desert_pyramid_roll_is_deterministic_and_within_bounds() {
        data();
        let mut a = 0x1234_5678u32;
        let mut b = 0x1234_5678u32;
        let first = roll("chests/desert_pyramid", &mut a);
        let second = roll("chests/desert_pyramid", &mut b);
        assert_eq!(first, second, "même graine → même tirage");
        assert!(!first.is_empty());
        assert!(
            first.len() <= 9,
            "au plus 2-4 + 4 + 1 piles ({})",
            first.len()
        );
        assert!(a != 0x1234_5678, "le générateur a avancé");

        // Toutes les piles sont non vides et les quantités restent dans les
        // bornes Vanilla de la table (bone 4-6, rotten_flesh 3-7, etc.).
        for stack in &first {
            assert!(!stack.is_empty());
            let name = stack_name(stack);
            let (min, max) = match name.as_str() {
                "diamond" => (1, 3),
                "iron_ingot" => (1, 5),
                "gold_ingot" => (2, 7),
                "emerald" => (1, 3),
                "bone" => (1, 8),
                "spider_eye" => (1, 3),
                "rotten_flesh" => (1, 8),
                "gunpowder" | "string" | "sand" => (1, 8),
                "dune_armor_trim_smithing_template" => (2, 2),
                // Items sans `set_count` : 1.
                _ => (1, 1),
            };
            assert!(
                stack.count >= min && stack.count <= max,
                "{} ×{} hors bornes {min}..{max}",
                name,
                stack.count
            );
        }

        // Plusieurs graines : le pool 2 (`rolls: 4`) garantit ≥ 4 piles, et
        // les trois pools au plus 2-4 + 4 + 1 = 9.
        for seed in 1u32..64 {
            let mut rng = seed;
            let stacks = roll("chests/desert_pyramid", &mut rng);
            assert!((4..=9).contains(&stacks.len()), "{} piles", stacks.len());
        }
        assert!(roll("chests/__inconnue__", &mut 1).is_empty());
    }

    fn stack_name(stack: &ItemStack) -> String {
        if stack.item {
            crate::minecraft_data::item_name_by_id(stack.id as u32)
                .unwrap_or("?")
                .to_string()
        } else {
            crate::minecraft_data::block_name(stack.id).to_string()
        }
    }

    /// Entrées `alternatives` + `random_chance` + `inverted match_tool` :
    /// herbe courte (table `blocks/grass`) → graines à 12,5 %, jamais
    /// l'herbe (cisailles absentes).
    #[test]
    fn grass_table_drops_seeds_only_without_tools() {
        data();
        let grass = crate::minecraft_data::id_by_name("grass").expect("grass");
        let state = crate::world::block::default_state(grass);
        let ctx = LootContext::with_state(state);
        let mut total = 0usize;
        let seeds = crate::minecraft_data::item_id_by_name("wheat_seeds").unwrap() as u16;
        let n = 4000;
        // Un seul générateur avancé à chaque tirage (des graines consécutives
        // produisent un premier résultat corrélé).
        let mut rng = 0x1234_5678u32;
        for _ in 0..n {
            let stacks = roll_block("grass", &ctx, &mut rng);
            assert!(stacks.iter().all(|s| s.id == seeds), "seules des graines");
            total += stacks.len();
        }
        // 12,5 % ± marge (4σ ≈ 0,001).
        let ratio = total as f32 / n as f32;
        assert!((0.10..0.15).contains(&ratio), "ratio graines {ratio}");
    }

    /// `match_tool` (cisailles) et soie : les feuilles de chêne droppent le
    /// bloc avec `shears` ou Silk Touch, sinon la table normale.
    #[test]
    fn match_tool_cisailles_et_soie() {
        data();
        let leaves = crate::minecraft_data::id_by_name("oak_leaves").expect("oak_leaves");
        let state = crate::world::block::default_state(leaves);
        let shears = HeldTool::new("shears", false);
        let ctx = LootContext::with_state_tool(state, shears);
        let mut rng = 3;
        let stacks = roll_block("oak_leaves", &ctx, &mut rng);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].id, leaves, "cisailles : feuilles elles-mêmes");

        const SILK: &[(&str, i32)] = &[("silk_touch", 1)];
        let silk = HeldTool {
            item: Some("diamond_pickaxe"),
            enchantments: SILK,
            shears: false,
            correct_for_drops: true,
        };
        let ctx = LootContext::with_state_tool(state, silk);
        let mut rng = 3;
        let stacks = roll_block("oak_leaves", &ctx, &mut rng);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].id, leaves, "soie : feuilles elles-mêmes");

        // Main nue : jamais les feuilles.
        let ctx = LootContext::with_state(state);
        let mut rng = 3;
        for _ in 0..64 {
            for stack in roll_block("oak_leaves", &ctx, &mut rng) {
                assert_ne!(stack.id, leaves);
            }
        }
    }

    /// Fortune (`apply_bonus` / `ore_drops`) : moyenne ×2,2 au niveau III ;
    /// Silk Touch prend la branche `match_tool` et droppe le minerai.
    #[test]
    fn fortune_et_soie_sur_le_charbon() {
        data();
        let coal_ore = crate::minecraft_data::id_by_name("coal_ore").unwrap();
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let state = crate::world::block::default_state(coal_ore);
        const FORTUNE3: &[(&str, i32)] = &[("fortune", 3)];
        let fortune = HeldTool {
            item: Some("diamond_pickaxe"),
            enchantments: FORTUNE3,
            shears: false,
            correct_for_drops: true,
        };
        let ctx = LootContext::with_state_tool(state, fortune);
        let mut rng = 0x1234_5678;
        let mut total = 0u32;
        const N: u32 = 8_000;
        for _ in 0..N {
            let stacks = roll_block("coal_ore", &ctx, &mut rng);
            assert_eq!(stacks.len(), 1);
            assert_eq!(stacks[0].id, coal);
            total += stacks[0].count as u32;
        }
        let mean = total as f32 / N as f32;
        assert!((mean - 2.2).abs() < 0.08, "Fortune III moyen = {mean}");

        const SILK: &[(&str, i32)] = &[("silk_touch", 1)];
        let silk = HeldTool {
            item: Some("diamond_pickaxe"),
            enchantments: SILK,
            shears: false,
            correct_for_drops: true,
        };
        let ctx = LootContext::with_state_tool(state, silk);
        let mut rng = 3;
        let stacks = roll_block("coal_ore", &ctx, &mut rng);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].id, coal_ore, "soie : minerai de charbon");
    }

    /// `set_count` uniforme : la neige à `layers=5` donne exactement 5
    /// boules de neige (condition `block_state_property` sur l'état).
    #[test]
    fn snow_layers_select_count_via_block_state() {
        data();
        let snow = crate::minecraft_data::id_by_name("snow").expect("snow");
        for layers in ["1", "3", "5", "8"] {
            let state = crate::world::block::state_with(snow, &[("layers", layers)]).expect("état");
            let ctx = LootContext::with_state(state);
            let mut rng = 7;
            let stacks = roll_block("snow", &ctx, &mut rng);
            assert_eq!(stacks.len(), 1, "une pile");
            assert_eq!(stacks[0].count as usize, layers.parse::<usize>().unwrap());
            let snowball = crate::minecraft_data::item_id_by_name("snowball").unwrap() as u16;
            assert_eq!(stacks[0].id, snowball);
            assert!(stacks[0].item, "boule de neige = item pur");
        }
        // Sans état (`roll` nu) : aucune branche `block_state_property` ne
        // passe → rien.
        let mut rng = 7;
        assert!(roll("blocks/snow", &mut rng).is_empty());
    }

    /// Entrées imbriquées (`loot_table`) et tags : mouton → laine + mouton
    /// cru (sous-tables par couleur) ; creeper → poudre + disque (tag).
    #[test]
    fn nested_tables_and_tags_resolve() {
        data();
        assert!(table_exists("entities/sheep"));
        assert!(table_exists("entities/sheep/white"));
        let mut rng = 42;
        let stacks = roll("entities/sheep/white", &mut rng);
        assert!(stacks.len() >= 2, "laine + mouton cru ({})", stacks.len());
        let wool = stacks.iter().any(|s| stack_name(s).ends_with("_wool"));
        assert!(wool, "une laine (sous-table imbriquée : {stacks:?})");

        let mut saw_gunpowder = false;
        let mut saw_disc = false;
        let mut rng = 0x9E37_79B9u32;
        for _ in 0..64 {
            for stack in roll("entities/creeper", &mut rng) {
                let name = stack_name(&stack);
                saw_gunpowder |= name == "gunpowder";
                saw_disc |= name.starts_with("music_disc");
            }
        }
        assert!(saw_gunpowder, "poudre (set_count 0-2)");
        assert!(saw_disc, "disque via tag `creeper_drop_music_discs`");
    }

    /// Une table de coffre réelle expose des items du registre d'items
    /// (aucun nom inconnu perdu).
    #[test]
    fn chest_items_resolve_to_registry() {
        data();
        for table in [
            "chests/shipwreck_treasure",
            "chests/abandoned_mineshaft",
            "chests/underwater_ruin_big",
            "chests/buried_treasure",
            "chests/igloo_chest",
            "chests/ruined_portal",
        ] {
            assert!(table_exists(table), "{table}");
            let mut non_empty = 0;
            for seed in 0..32u32 {
                let mut rng = seed;
                non_empty += roll(table, &mut rng).len();
            }
            assert!(non_empty > 0, "{table} ne produit rien");
        }
    }

    /// Table racine de pêche : `quality` (−2/0/+2) et condition
    /// `fishing_hook.in_open_water` — le trésor n'apparaît qu'en eau libre,
    /// et Luck of the Sea déplace les poids.
    #[test]
    fn fishing_root_table_quality_and_open_water() {
        data();
        let fish = ["cod", "salmon", "tropical_fish", "pufferfish"];
        // `fishing_rod` existe aussi dans junk : on ne classe comme trésor que
        // les items exclusifs au trésor (`bow`, livre, selle, coquille…).
        let treasure = [
            "bow",
            "book",
            "enchanted_book",
            "name_tag",
            "nautilus_shell",
            "saddle",
        ];
        let junk = [
            "lily_pad",
            "leather_boots",
            "leather",
            "bone",
            "potion",
            "string",
            "fishing_rod",
            "bowl",
            "stick",
            "ink_sac",
            "tripwire_hook",
            "rotten_flesh",
            "bamboo",
        ];
        let classify = |name: &str| {
            if fish.contains(&name) {
                0
            } else if treasure.contains(&name) {
                1
            } else {
                assert!(junk.contains(&name), "item inattendu {name}");
                2
            }
        };

        let ctx_closed = LootContext::bare().with_open_water(false);
        let ctx_open = LootContext::bare().with_open_water(true).with_luck(3.0);
        let mut counts = [0usize; 3];
        let mut rng = 0x1F15_1234u32;
        for _ in 0..4000 {
            for stack in roll_drops("gameplay/fishing", &ctx_open, &mut rng) {
                counts[classify(&stack_name(&stack.stack))] += 1;
            }
        }
        assert!(counts[0] > 0 && counts[2] > 0);
        assert!(counts[1] > 0, "trésor possible en eau libre avec Luck III");

        // Eau fermée : le trésor est filtré quel que soit Luck.
        let mut rng = 0x2F15_5678u32;
        for _ in 0..2000 {
            for stack in roll_drops("gameplay/fishing", &ctx_closed, &mut rng) {
                assert_ne!(classify(&stack_name(&stack.stack)), 1, "trésor en eau fermée");
            }
        }

        // Luck 0 vs 3 (eau libre) : le trésor devient plus fréquent.
        let ctx_no_luck = LootContext::bare().with_open_water(true);
        let ratio = |ctx: &LootContext<'_>, seed: u32| {
            let mut treasure = 0usize;
            let mut total = 0usize;
            let mut rng = seed;
            for _ in 0..8000 {
                for stack in roll_drops("gameplay/fishing", ctx, &mut rng) {
                    total += 1;
                    treasure += usize::from(classify(&stack_name(&stack.stack)) == 1);
                }
            }
            treasure as f32 / total as f32
        };
        let luck0 = ratio(&ctx_no_luck, 0x3F15_9ABCu32);
        let luck3 = ratio(&ctx_open, 0x4F15_CDEFu32);
        assert!(
            luck3 > luck0 * 1.5,
            "Luck III doit augmenter le trésor ({luck0} → {luck3})"
        );
    }

    /// `enchant_randomly` (livre de donjon) : le livre devient
    /// `enchanted_book` et porte au moins un enchantement dans son `ItemMeta`.
    #[test]
    fn enchant_randomly_produces_enchanted_book_meta() {
        data();
        let ctx = LootContext::bare().with_meta_functions();
        let mut saw = false;
        let mut rng = 0x00D0_0B00u32;
        for _ in 0..600 {
            for drop in roll_drops("chests/simple_dungeon", &ctx, &mut rng) {
                let name = stack_name(&drop.stack);
                if name == "enchanted_book" {
                    let meta = drop.meta.as_ref().expect("métadonnées du livre");
                    assert!(
                        !meta.enchantments.is_empty(),
                        "enchant_randomly sur un livre"
                    );
                    assert!(meta.level(&meta.enchantments[0].id) >= 1);
                    saw = true;
                }
            }
        }
        assert!(saw, "aucun livre enchanté tiré");
    }

    /// Looting générique : `looting_enchant` (uniforme continu, plafond) sur
    /// les entités ; niveau 0 identique au tirage sans contexte Looting.
    #[test]
    fn looting_enchant_quantites_et_plafond() {
        data();
        // Niveau 0 : aucun tirage supplémentaire, séquence identique.
        let ctx_zero = LootContext::bare().with_looting(0);
        for seed in 0..200u32 {
            let mut a = seed.wrapping_mul(0x9E37_79B9).wrapping_add(1);
            let mut b = a;
            let left = roll_with("entities/zombie", &LootContext::bare(), &mut a);
            let right = roll_with("entities/zombie", &ctx_zero, &mut b);
            assert_eq!(left, right, "graine {seed}");
        }

        // Zombie Looting III : chair putride 0-2 + bonus 0..3 (max 5) ; le
        // bonus dépasse les bornes de base.
        let ctx3 = LootContext::bare().with_looting(3);
        let mut rng = 0x2468_ACE0u32;
        let mut max_flesh = 0u8;
        let mut saw_flesh = false;
        for _ in 0..4000 {
            for drop in roll_drops("entities/zombie", &ctx3, &mut rng) {
                if stack_name(&drop.stack) == "rotten_flesh" {
                    assert!(drop.stack.count <= 5, "chair {}", drop.stack.count);
                    max_flesh = max_flesh.max(drop.stack.count);
                    saw_flesh = true;
                }
            }
        }
        assert!(saw_flesh && max_flesh >= 3, "max chair = {max_flesh}");

        // Stray : `looting_enchant` limit 1 sur tipped_arrow.
        let mut rng = 0x0F1E_2D3Cu32;
        let mut saw_tipped = false;
        for _ in 0..4000 {
            for drop in roll_drops("entities/stray", &ctx3, &mut rng) {
                if stack_name(&drop.stack) == "tipped_arrow" {
                    saw_tipped = true;
                    assert_eq!(drop.stack.count, 1, "plafond limit=1");
                }
            }
        }
        assert!(saw_tipped, "flèche empoisonnée attendue avec Looting III");
    }

    /// `random_chance_with_looting` : chance + niveau × multiplicateur
    /// (zombie 2,5 % + 1 %/niveau ; shulker 50 % + 6,25 %/niveau).
    #[test]
    fn random_chance_with_looting_multiplicateurs() {
        data();
        let ctx3 = LootContext::bare().with_looting(3);
        let rare = ["iron_ingot", "carrot", "potato"];
        let mut rng = 0xDEAD_BEEFu32;
        const N: u32 = 40_000;
        let mut hits = 0u32;
        for _ in 0..N {
            for drop in roll_drops("entities/zombie", &ctx3, &mut rng) {
                if rare.contains(&stack_name(&drop.stack).as_str()) {
                    hits += 1;
                }
            }
        }
        let rate = hits as f32 / N as f32;
        assert!(
            (rate - 0.055).abs() < 0.008,
            "zombie Looting III = {rate:.4} (attendu 0,055)"
        );

        let mut rng = 0x1122_3344u32;
        const M: u32 = 8_000;
        let mut shells = 0u32;
        for _ in 0..M {
            shells += roll_drops("entities/shulker", &ctx3, &mut rng).len() as u32;
        }
        let rate = shells as f32 / M as f32;
        assert!(
            (rate - 0.6875).abs() < 0.04,
            "shulker Looting III = {rate:.4} (attendu 0,6875)"
        );
    }

    /// Décroissance d'explosion : sans rayon, `survives_explosion` est
    /// permissive ; avec `explosion_radius = 4`, la condition garde ≈ 1/4 des
    /// pierres et `explosion_decay` réduit la dalle double (2 items) à ≈ 0,5
    /// item par tirage en moyenne.
    #[test]
    fn explosion_decay_condition_et_fonction() {
        data();
        let stone = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("stone").unwrap(),
        );
        let ctx_permissif = LootContext::with_state(stone);
        let ctx_decay = LootContext::with_state(stone).with_explosion_radius(4.0);
        const N: u32 = 4_000;
        let mut rng = 0x0E0E_1234u32;
        let mut sans = 0u32;
        let mut avec = 0u32;
        for _ in 0..N {
            sans += roll_block_drops("stone", &ctx_permissif, &mut rng).len() as u32;
            avec += roll_block_drops("stone", &ctx_decay, &mut rng).len() as u32;
        }
        assert_eq!(sans, N, "sans rayon : cobblestone toujours lâchée");
        let rate = avec as f32 / N as f32;
        assert!(
            (rate - 0.25).abs() < 0.03,
            "survives_explosion rayon 4 : {rate:.3} (attendu ≈ 0,25)"
        );

        let slab = crate::world::block::state_with(
            crate::minecraft_data::id_by_name("oak_slab").unwrap(),
            &[("type", "double")],
        )
        .unwrap();
        let ctx_slab = LootContext::with_state(slab).with_explosion_radius(4.0);
        let mut items = 0u32;
        for _ in 0..N {
            for drop in roll_block_drops("oak_slab", &ctx_slab, &mut rng) {
                assert!(drop.stack.count <= 2, "dalle : {}", drop.stack.count);
                items += drop.stack.count as u32;
            }
        }
        let moyenne = items as f32 / N as f32;
        assert!(
            (moyenne - 0.5).abs() < 0.08,
            "explosion_decay dalle double : {moyenne:.3} (attendu ≈ 0,5)"
        );
    }


    /// Conditions portées par une **fonction** (`LootItemConditionalFunction`) :
    /// `set_count` de bougie ne s'applique que pour l'état correspondant, le
    /// verrue du Nether ne tombe qu'à maturité (`age == 3`).
    #[test]
    fn conditions_de_fonction_bougie_et_verrue_du_nether() {
        data();
        let candle = crate::minecraft_data::id_by_name("lime_candle").unwrap();
        for (candles, attendu) in [(1u8, 1u8), (2, 2), (3, 3), (4, 4)] {
            let state = crate::world::block::state_with(
                candle,
                &[("candles", &candles.to_string())],
            )
            .unwrap();
            let ctx = LootContext::with_state(state);
            let mut rng = 7u32;
            let drops = roll_block("lime_candle", &ctx, &mut rng);
            assert_eq!(drops.len(), 1);
            assert_eq!(drops[0].count, attendu, "bougie candles={candles}");
        }

        let wart = crate::minecraft_data::id_by_name("nether_wart").unwrap();
        let tool = HeldTool::new("diamond_hoe", true);
        for (age, mature) in [(0u8, false), (2, false), (3, true)] {
            let state =
                crate::world::block::state_with(wart, &[("age", &age.to_string())]).unwrap();
            let ctx = LootContext::with_state_tool(state, tool);
            let mut rng = 11u32;
            let drops = roll_block("nether_wart", &ctx, &mut rng);
            assert_eq!(drops.len(), 1);
            if mature {
                assert!((2..=4).contains(&drops[0].count), "mûre : {}", drops[0].count);
            } else {
                // `set_count` conditionnel non appliqué : compte par défaut 1.
                assert_eq!(drops[0].count, 1, "verrue age={age}");
            }
        }
    }

    /// `limit_count` (`IntRange`) plafonne le butin des blocs Vanilla :
    /// melon (max 9) et glowstone (max 4) même avec Fortune III.
    #[test]
    fn limit_count_plafonne_melon_et_glowstone() {
        data();
        let fortune = HeldTool {
            item: Some("diamond_pickaxe"),
            correct_for_drops: true,
            enchantments: &[("fortune", 3)],
            shears: false,
        };
        let mut rng = 0x5EED_u32;
        let mut max_melon = 0u8;
        for _ in 0..400 {
            let state = crate::world::block::default_state(
                crate::minecraft_data::id_by_name("melon").unwrap(),
            );
            let ctx = LootContext::with_state_tool(state, HeldTool::NONE);
            for drop in roll_block("melon", &ctx, &mut rng) {
                assert!(drop.count <= 9, "melon Fortune : {}", drop.count);
                max_melon = max_melon.max(drop.count);
            }
        }
        assert!(max_melon > 3, "le plafond doit être atteint ({max_melon})");

        let mut max_glow = 0u8;
        for _ in 0..400 {
            let state = crate::world::block::default_state(
                crate::minecraft_data::id_by_name("glowstone").unwrap(),
            );
            let ctx = LootContext::with_state_tool(state, fortune);
            for drop in roll_block("glowstone", &ctx, &mut rng) {
                assert!(drop.count <= 4, "glowstone Fortune : {}", drop.count);
                max_glow = max_glow.max(drop.count);
            }
        }
        assert!(max_glow <= 4);
    }

    /// `set_name` résout `{"translate":"filled_map.buried_treasure"}` en nom
    /// lisible (`Component.getString` dans la langue active).
    #[test]
    fn set_name_resout_la_traduction_de_la_carte() {
        data();
        let ctx = LootContext::bare().with_meta_functions();
        let mut rng = 3u32;
        let drops = roll_drops("chests/shipwreck_map", &ctx, &mut rng);
        let map = drops
            .iter()
            .find(|d| stack_name(&d.stack) == "map")
            .expect("carte de l'épave");
        let expected = crate::minecraft_data::lang("filled_map.buried_treasure");
        let expected = if expected.is_empty() {
            "filled_map.buried_treasure"
        } else {
            expected
        };
        assert_eq!(
            map.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
            Some(expected)
        );
    }

    /// `set_stew_effect` : ragoût suspect d'archéologie avec un effet tiré et
    /// une durée `secondes × 20` (tous ces effets sont non instantanés).
    #[test]
    fn set_stew_effect_ragoût_suspect_effet_et_duree() {
        data();
        let ctx = LootContext::bare().with_meta_functions();
        let mut rng = 0xA11CE_u32;
        let allowed: Vec<i32> = [
            "night_vision",
            "jump_boost",
            "weakness",
            "blindness",
            "poison",
            "saturation",
        ]
        .iter()
        .filter_map(|name| crate::minecraft_data::mob_effect_id(name))
        .collect();
        let mut found = None;
        for _ in 0..200 {
            for drop in roll_drops("archaeology/desert_well", &ctx, &mut rng) {
                if stack_name(&drop.stack) == "suspicious_stew" {
                    let meta = drop.meta.as_ref().expect("métadonnées du ragoût");
                    assert_eq!(meta.stew_effects.len(), 1);
                    let effect = &meta.stew_effects[0];
                    assert!(allowed.contains(&effect.effect_id), "effet {}", effect.effect_id);
                    assert!(
                        (100..=400).contains(&effect.duration),
                        "durée en ticks {}",
                        effect.duration
                    );
                    found = Some(effect.effect_id);
                }
            }
            if found.is_some() {
                break;
            }
        }
        assert!(found.is_some(), "ragoût suspect tiré");
    }

    /// `set_instrument` : tirage uniforme dans `#minecraft:regular_goat_horns`
    /// (4 instruments), `minecraft:` écrit dans `ItemMeta.instrument`.
    #[test]
    fn set_instrument_corne_parmi_les_reguliers() {
        data();
        let table = parse_table(&serde_json::json!({
            "pools": [{
                "rolls": 1.0,
                "entries": [{
                    "type": "minecraft:item",
                    "name": "minecraft:goat_horn",
                    "functions": [{
                        "function": "minecraft:set_instrument",
                        "options": "#minecraft:regular_goat_horns"
                    }]
                }]
            }]
        }));
        let ctx = LootContext::bare().with_meta_functions();
        let mut rng = 42u32;
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..40 {
            let mut out = Vec::new();
            generate_table(&table, &ctx, &mut rng, &mut out);
            let meta = out[0].meta.as_ref().expect("instrument");
            let id = meta.instrument.as_ref().expect("tag instrument");
            let short = id.strip_prefix("minecraft:").unwrap_or(id);
            assert!(
                crate::world::instrument::REGULAR_GOAT_HORNS.contains(&short),
                "{id}"
            );
            seen.insert(short.to_string());
        }
        assert!(seen.len() >= 3, "les 4 instruments réguliers sont tirés : {seen:?}");
    }

    /// `furnace_smelt` + condition `entity_properties flags.is_on_fire` :
    /// vache en feu → steak cuit, vache non en feu → bœuf cru, espèce tuée.
    #[test]
    fn furnace_smelt_conditionne_par_entite_en_feu() {
        data();
        let ctx_off = LootContext::bare()
            .with_meta_functions()
            .with_entity_on_fire(false);
        let ctx_on = LootContext::bare()
            .with_meta_functions()
            .with_entity_on_fire(true);
        let mut rng = 0xC0FFEE_u32;
        let mut raw = 0u32;
        let mut cooked = 0u32;
        for _ in 0..200 {
            for drop in roll_drops("entities/cow", &ctx_off, &mut rng) {
                if stack_name(&drop.stack) == "beef" {
                    raw += 1;
                }
                assert_ne!(stack_name(&drop.stack), "cooked_beef");
            }
            for drop in roll_drops("entities/cow", &ctx_on, &mut rng) {
                if stack_name(&drop.stack) == "cooked_beef" {
                    cooked += 1;
                }
                assert_ne!(stack_name(&drop.stack), "beef");
            }
        }
        assert!(raw > 0, "bœuf cru sans feu");
        assert!(cooked > 0, "steak cuit en feu");
    }

    /// `exploration_map` : une `map` devient `filled_map` avec `map_id` du
    /// résolveur (décoration/zoom/rayon transmis), puis `set_name` s'applique.
    #[test]
    fn exploration_map_transforme_la_carte_et_transmet_les_parametres() {
        data();
        let calls = std::cell::RefCell::new(Vec::new());
        let resolver = |decoration: &str, zoom: u8, radius: i32, skip: bool| {
            calls
                .borrow_mut()
                .push((decoration.to_string(), zoom, radius, skip));
            Some(77)
        };
        let table = parse_table(&serde_json::json!({
            "pools": [{
                "rolls": 1.0,
                "entries": [{
                    "type": "minecraft:item",
                    "name": "minecraft:map",
                    "functions": [
                        {
                            "function": "minecraft:exploration_map",
                            "decoration": "red_x",
                            "zoom": 1,
                            "skip_existing_chunks": false
                        },
                        {
                            "function": "minecraft:set_name",
                            "name": {"translate": "filled_map.buried_treasure"}
                        }
                    ]
                }]
            }]
        }));
        let ctx = LootContext::bare()
            .with_meta_functions()
            .with_exploration_map(&resolver);
        let mut rng = 9u32;
        let mut out = Vec::new();
        generate_table(&table, &ctx, &mut rng, &mut out);
        assert_eq!(calls.borrow().as_slice(), &[("red_x".to_string(), 1, 50, false)]);
        assert_eq!(out.len(), 1);
        assert_eq!(stack_name(&out[0].stack), "filled_map");
        let meta = out[0].meta.as_ref().expect("métadonnées");
        assert_eq!(meta.map_id, Some(77));
        assert!(meta.custom_name.is_some());
    }

    /// Sans résolveur (contexte sans monde), `exploration_map` est ignorée et
    /// la `map` reste une carte vierge (le `set_name` peut s'appliquer).
    #[test]
    fn exploration_map_sans_resolveur_laisse_la_carte_vierge() {
        data();
        let table = parse_table(&serde_json::json!({
            "pools": [{
                "rolls": 1.0,
                "entries": [{
                    "type": "minecraft:item",
                    "name": "minecraft:map",
                    "functions": [{"function": "minecraft:exploration_map"}]
                }]
            }]
        }));
        let ctx = LootContext::bare().with_meta_functions();
        let mut rng = 9u32;
        let mut out = Vec::new();
        generate_table(&table, &ctx, &mut rng, &mut out);
        assert_eq!(stack_name(&out[0].stack), "map");
        assert!(out[0].meta.is_none());
    }

    /// `LootTable.fill` : les piles > 1 sont découpées tant que de la place
    /// reste, puis mélangées ; la somme des comptes et les métadonnées sont
    /// conservées et le résultat est déterministe pour un même RNG.
    #[test]
    fn fill_slots_decoupe_melange_et_repartit_comme_vanilla() {
        data();
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        let drop = LootDrop {
            stack: ItemStack::new_item(stone, 17),
            meta: Some(ItemMeta {
                custom_name: Some("Test".to_string()),
                ..ItemMeta::default()
            }),
        };
        let fill = |seed: u32| {
            let mut slots = [ItemStack::EMPTY; 27];
            let mut rng = seed;
            let metas = fill_slots_drops(&mut slots, vec![drop.clone()], &mut rng);
            (slots, metas, rng)
        };
        let (slots_a, metas_a, rng_a) = fill(7);
        let (slots_b, metas_b, rng_b) = fill(7);
        assert_eq!(slots_a, slots_b, "déterminisme à graine égale");
        assert_eq!(rng_a, rng_b);
        let used: Vec<usize> = slots_a
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map(|(i, _)| i)
            .collect();
        assert!(used.len() > 1, "la pile de 17 a été découpée sur plusieurs cases");
        let total: u32 = slots_a.iter().map(|s| s.count as u32).sum();
        assert_eq!(total, 17, "aucun item perdu au découpage");
        for &i in &used {
            assert_eq!(
                metas_a[i].as_ref().and_then(|m| m.custom_name.as_deref()),
                Some("Test"),
                "métadonnées recopiées sur chaque moitié"
            );
        }
        assert!(metas_b.iter().all(|m| m.is_none() || m.as_ref().unwrap().custom_name.is_some()));
    }

    /// `fill_slots_drops` ne touche pas aux cases déjà occupées et remplit
    /// les cases vides dans l'ordre déterminé par le mélange.
    #[test]
    fn fill_slots_respecte_les_slots_occupes() {
        data();
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        let dirt = crate::minecraft_data::id_by_name("dirt").expect("dirt");
        let mut slots = [ItemStack::EMPTY; 9];
        slots[4] = ItemStack::new_item(dirt, 3);
        let mut rng = 11u32;
        let metas = fill_slots_drops(
            &mut slots,
            vec![LootDrop::stack_only(ItemStack::new_item(stone, 2))],
            &mut rng,
        );
        assert_eq!(slots[4].count, 3, "case occupée intacte");
        assert_eq!(metas[4], None);
        let placed: Vec<usize> = slots
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != 4 && !s.is_empty())
            .map(|(i, _)| i)
            .collect();
        // Vanilla `shuffleAndSplitItems` coupe une pile de 2 en 1 + 1 dès
        // qu'une case libre existe (`nextInt(1, count/2)` = 1).
        assert_eq!(placed.len(), 2, "pile de 2 découpée en deux cases vides");
        assert!(placed.iter().all(|&i| slots[i].count == 1));
        assert!(metas.iter().all(|m| m.is_none()));
    }

}
