// minecraft_data/recipes.rs - Registre typé des recettes Vanilla 1.20.1.
//
// Données : `minecraft_data_json/vanilla/recipes.json` + `item_tags.json`,
// extraites du `client.jar` 1.20.1 (1174 recettes, 99 tags d'items ; provenance,
// compteurs et limites dans `minecraft_data_json/vanilla/README.md`).
//
// Le registre Prismarine historique (`RECIPES`, type `Recipe`, chargé par
// `load.rs`) reste en place pour les appelants existants ; ce module ajoute le
// registre **complet**, typé par catégorie :
//
//   - `crafting_shaped` / `crafting_shapeless` : correspondance de grille
//     (`ShapedRecipe.matches` : glissement + miroir, formes normalisées) ;
//   - `smelting` / `blasting` / `smoking` / `campfire_cooking` : cuisson
//     (résultat, expérience, durée) ;
//   - `stonecutting` : **toutes** les sorties possibles pour une entrée ;
//   - `smithing_transform` / `smithing_trim` : forge ;
//   - `crafting_special_*` + `crafting_decorated_pot` : comptées mais non
//     simulées (résultat dépendant de la NBT : colorants, motifs, cartes…).
//
// Ingrédients : un item précis (`Ingredient::Item`) ou un **tag**
// (`minecraft:planks`, `minecraft:logs`, `minecraft:coals`…), résolu
// récursivement en ids d'items Prismarine. Une case de grille (`ItemStack`) est
// ramenée à son id d'item : un stack d'item pur garde son id, un stack de bloc
// passe par `nom de bloc -> id d'item` (les deux registres Prismarine
// partagent les noms) ; les blocs sans item (eau, cultures…) ne correspondent
// donc à aucun ingrédient, comme en Vanilla.
//
// Départage des conflits : le registre Vanilla est un `HashMap` d'ordre non
// spécifié ; ici la première recette qui matche dans l'ordre **alphabétique des
// fichiers sources** (`source`) gagne — déterministe et documenté.
//
// Surcharges de datapacks : `apply_datapack_recipes` (appelée par
// `datapack::apply_world_datapacks`) clone le registre Vanilla, applique les
// tags puis les recettes des packs par priorité croissante, et installe le
// résultat comme registre effectif. Une recette `minecraft` remplace celle de
// même `source` (extension `.json` comprise) ; les namespaces custom sont
// préfixés (`mypack:foo.json`). La base Vanilla reste intacte et est
// réinstallée à chaque nouveau monde.

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use super::access::{block_name, id_by_name, item_id_by_name, item_name_by_id};
use super::datapack::{
    data_path_parts, Datapack, DatapackApplyIssue, DatapackApplyKind, DatapackApplyReport,
    DatapackOverride,
};
use crate::inventory::ItemStack;

/// Dossier des données Vanilla extraites du client.jar (cf. son README).
const VANILLA_DIR: &str = "./minecraft_data_json/vanilla";

// ─────────────────────────── Types exposés ───────────────────────────────────

/// Résultat d'une recette : id d'item Prismarine (`items.json`) + quantité.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftResult {
    pub item: u32,
    pub count: u32,
}

impl CraftResult {
    fn count_u8(&self) -> u8 {
        self.count.min(u8::MAX as u32) as u8
    }

    /// Convertit en `ItemStack` : stack de **bloc** si un bloc du même nom
    /// existe (planches, fourneau…), sinon stack d'**item pur** (bâton,
    /// lingot…). Même politique que `container::furnace::output_stack`.
    pub fn to_stack(&self) -> ItemStack {
        if let Some(name) = item_name_by_id(self.item) {
            if let Some(block) = id_by_name(name) {
                if block != 0 {
                    return ItemStack::new(block, self.count_u8());
                }
            }
        }
        self.to_item_stack()
    }

    /// Convertit en `ItemStack` d'**item pur** (`item = true`), même si un bloc
    /// homonyme existe.
    pub fn to_item_stack(&self) -> ItemStack {
        match u16::try_from(self.item) {
            Ok(id) => ItemStack::new_item(id, self.count_u8()),
            Err(_) => ItemStack::EMPTY,
        }
    }
}

/// Ingrédient de recette : item précis, tag d'items (résolu), ou alternative
/// explicite (`ingredients: [...]` du JSON Vanilla, ex. recette des lits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ingredient {
    /// Item précis (id Prismarine d'`items.json`).
    Item(u32),
    /// Tag d'items (`minecraft:planks`…) résolu en liste d'ids d'items.
    Tag { name: String, items: Vec<u32> },
    /// N'importe laquelle des alternatives.
    Any(Vec<Ingredient>),
}

impl Ingredient {
    /// Vrai si la case correspond (n'importe quelle variante d'un tag).
    pub fn matches(&self, stack: ItemStack) -> bool {
        match stack_item_id(stack) {
            Some(id) => self.matches_item(id),
            None => false,
        }
    }

    /// Vrai si l'ingrédient accepte l'id d'item Prismarine `id`.
    pub fn matches_item(&self, id: u32) -> bool {
        match self {
            Ingredient::Item(want) => *want == id,
            Ingredient::Tag { items, .. } => items.contains(&id),
            Ingredient::Any(list) => list.iter().any(|i| i.matches_item(id)),
        }
    }

    /// Tous les ids d'items acceptés (`Tag` = toutes ses variantes, `Any` =
    /// union des alternatives), sans doublon.
    pub fn item_ids(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.collect_item_ids(&mut out);
        out
    }

    fn collect_item_ids(&self, out: &mut Vec<u32>) {
        match self {
            Ingredient::Item(id) => {
                if !out.contains(id) {
                    out.push(*id);
                }
            }
            Ingredient::Tag { items, .. } => {
                for id in items {
                    if !out.contains(id) {
                        out.push(*id);
                    }
                }
            }
            Ingredient::Any(list) => {
                for sub in list {
                    sub.collect_item_ids(out);
                }
            }
        }
    }

    /// Pile de représentation de l'ingrédient (icône du fantôme / tooltip) :
    /// premier item accepté, résolu comme les résultats (`stack_for_item`).
    pub fn display_stack(&self) -> Option<ItemStack> {
        self.item_ids().first().copied().and_then(stack_for_item)
    }

    /// Nom du tag pour un ingrédient `Tag` (sans namespace), sinon `None`.
    pub fn tag_name(&self) -> Option<&str> {
        match self {
            Ingredient::Tag { name, .. } => Some(name),
            _ => None,
        }
    }
}

/// Recette façonnée : `pattern` = cadre minimal (cases `None` = vides),
/// `width` × `height` ≤ 3 × 3. `source` = fichier Vanilla d'origine (ordre de
/// départage des conflits).
#[derive(Debug, Clone)]
pub struct ShapedRecipe {
    pub pattern: Vec<Vec<Option<Ingredient>>>,
    pub width: usize,
    pub height: usize,
    pub result: CraftResult,
    /// Catégorie de livre (`CraftingBookCategory`) — onglet du livre.
    pub category: CraftingBookCategory,
    pub source: String,
}

/// Recette sans forme : ingrédients consommés un par case, dans n'importe quel
/// ordre (multiset exact).
#[derive(Debug, Clone)]
pub struct ShapelessRecipe {
    pub ingredients: Vec<Ingredient>,
    pub result: CraftResult,
    /// Catégorie de livre (`CraftingBookCategory`) — onglet du livre.
    pub category: CraftingBookCategory,
    pub source: String,
}

/// Catégorie de cuisson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookingKind {
    Smelting,
    Blasting,
    Smoking,
    Campfire,
}

impl CookingKind {
    /// Durée par défaut (ticks) si `cookingtime` manque dans le JSON.
    fn default_time(self) -> u32 {
        match self {
            CookingKind::Smelting => 200,
            CookingKind::Blasting => 100,
            CookingKind::Smoking => 100,
            CookingKind::Campfire => 600,
        }
    }
}

/// Catégorie de livre des recettes de craft (`CraftingBookCategory` 1.20.1) :
/// champ `category` des JSON `crafting_shaped` / `crafting_shapeless`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftingBookCategory {
    Building,
    Redstone,
    Equipment,
    Misc,
}

impl CraftingBookCategory {
    /// Depuis le nom JSON (`building`, `redstone`, `equipment`, `misc`).
    /// Repli `Misc` — catégorie par défaut de `CraftingBookCategory` Vanilla.
    pub fn from_name(name: &str) -> Self {
        match name {
            "building" => Self::Building,
            "redstone" => Self::Redstone,
            "equipment" => Self::Equipment,
            _ => Self::Misc,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Building => "building",
            Self::Redstone => "redstone",
            Self::Equipment => "equipment",
            Self::Misc => "misc",
        }
    }
}

/// Catégorie de livre des cuissons (`CookingBookCategory` 1.20.1) : champ
/// `category` des JSON `smelting` / `blasting` / `smoking` / `campfire_cooking`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookingBookCategory {
    Food,
    Blocks,
    Misc,
}

impl CookingBookCategory {
    /// Depuis le nom JSON (`food`, `blocks`, `misc`). Repli `Misc`.
    pub fn from_name(name: &str) -> Self {
        match name {
            "food" => Self::Food,
            "blocks" => Self::Blocks,
            _ => Self::Misc,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Food => "food",
            Self::Blocks => "blocks",
            Self::Misc => "misc",
        }
    }
}

/// Recette de cuisson (fonte, grillage, fumage, feu de camp).
#[derive(Debug, Clone)]
pub struct CookingRecipe {
    pub kind: CookingKind,
    pub input: Ingredient,
    pub result: CraftResult,
    pub experience: f32,
    pub time: u32,
    pub category: CookingBookCategory,
    /// Fichier Vanilla d'origine (identité, comme les recettes de craft).
    pub source: String,
}

/// Recette de taille de pierre : une entrée, plusieurs sorties possibles.
#[derive(Debug, Clone)]
pub struct StonecuttingRecipe {
    pub input: Ingredient,
    pub result: CraftResult,
    /// Fichier Vanilla d'origine (identité, comme les recettes de craft).
    pub source: String,
}

/// Recette de forge (netherite) : modèle + base + addition -> résultat.
#[derive(Debug, Clone)]
pub struct SmithingTransformRecipe {
    pub template: Ingredient,
    pub base: Ingredient,
    pub addition: Ingredient,
    pub result: CraftResult,
    /// Fichier Vanilla d'origine (identité, comme les recettes de craft).
    pub source: String,
}

/// Recette de **trim** de forge : modèle + base + addition -> armure décorée
/// (aucun résultat statique : dépend du motif appliqué).
#[derive(Debug, Clone)]
pub struct SmithingTrimRecipe {
    pub template: Ingredient,
    pub base: Ingredient,
    pub addition: Ingredient,
    /// Fichier Vanilla d'origine (identité, comme les recettes de craft).
    pub source: String,
}

/// Recette spéciale comptée mais non simulée (`crafting_special_*`,
/// `crafting_decorated_pot`). `kind` sans namespace, `count` = nombre de
/// recettes de ce type (1 en 1.20.1).
#[derive(Debug, Clone)]
pub struct SpecialRecipe {
    pub kind: String,
    pub count: usize,
}

/// Tag d'items résolu : nom sans namespace + ids d'items Prismarine.
#[derive(Debug, Clone)]
pub struct TagDef {
    pub name: String,
    pub items: Vec<u32>,
}

/// Nombre de recettes par catégorie (stats/tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecipeCounts {
    pub shaped: usize,
    pub shapeless: usize,
    pub smelting: usize,
    pub blasting: usize,
    pub smoking: usize,
    pub campfire_cooking: usize,
    pub stonecutting: usize,
    pub smithing_transform: usize,
    pub smithing_trim: usize,
    pub specials: usize,
}

impl RecipeCounts {
    /// Total toutes catégories confondues.
    pub fn total(&self) -> usize {
        self.shaped
            + self.shapeless
            + self.smelting
            + self.blasting
            + self.smoking
            + self.campfire_cooking
            + self.stonecutting
            + self.smithing_transform
            + self.smithing_trim
            + self.specials
    }
}

/// Registre complet des recettes Vanilla (toutes catégories) + tags résolus.
#[derive(Debug, Default, Clone)]
pub struct RecipeRegistry {
    pub shaped: Vec<ShapedRecipe>,
    pub shapeless: Vec<ShapelessRecipe>,
    /// Toutes les recettes de cuisson ; `kind` distingue les 4 catégories.
    pub cooking: Vec<CookingRecipe>,
    pub stonecutting: Vec<StonecuttingRecipe>,
    pub smithing_transform: Vec<SmithingTransformRecipe>,
    pub smithing_trim: Vec<SmithingTrimRecipe>,
    pub specials: Vec<SpecialRecipe>,
    pub tags: Vec<TagDef>,
    pub tag_index: HashMap<String, usize>,
    /// Recettes ignorées au chargement (type/ingrédient/tag inconnu) — 0 attendu.
    pub skipped: usize,
}

impl RecipeRegistry {
    /// Itère les recettes de cuisson d'une catégorie.
    pub fn cooking_of(&self, kind: CookingKind) -> impl Iterator<Item = &CookingRecipe> + '_ {
        self.cooking.iter().filter(move |r| r.kind == kind)
    }

    /// Première recette de cuisson qui accepte `input` (ordre du registre).
    pub fn cooking_recipe(&self, kind: CookingKind, input: ItemStack) -> Option<&CookingRecipe> {
        self.cooking_of(kind).find(|r| r.input.matches(input))
    }

    /// Items d'un tag résolu, `None` si le tag n'existe pas.
    pub fn tag_items(&self, name: &str) -> Option<&[u32]> {
        self.tag_index
            .get(name)
            .and_then(|&i| self.tags.get(i))
            .map(|t| t.items.as_slice())
    }

    /// Compteurs par catégorie.
    pub fn counts(&self) -> RecipeCounts {
        let mut c = RecipeCounts {
            shaped: self.shaped.len(),
            shapeless: self.shapeless.len(),
            stonecutting: self.stonecutting.len(),
            smithing_transform: self.smithing_transform.len(),
            smithing_trim: self.smithing_trim.len(),
            specials: self.specials.iter().map(|s| s.count).sum(),
            ..RecipeCounts::default()
        };
        for r in &self.cooking {
            match r.kind {
                CookingKind::Smelting => c.smelting += 1,
                CookingKind::Blasting => c.blasting += 1,
                CookingKind::Smoking => c.smoking += 1,
                CookingKind::Campfire => c.campfire_cooking += 1,
            }
        }
        c
    }
}

// ─────────────────────── Références de recette (livre) ───────────────────────

/// Référence stable vers une recette du registre complet : index dans sa
/// catégorie (`registry().shaped`, `shapeless`, `cooking`, `stonecutting`,
/// `smithing_transform`). Sert de clé au livre de recettes — équivalent de
/// l'`ResourceLocation` de recette côté Vanilla (`ServerRecipeBook.known`).
///
/// Les recettes **spéciales** (`crafting_special_*`, pot décoré) et les
/// **trim** de forge n'y figurent jamais : `Recipe.isSpecial()` les exclut du
/// livre Vanilla (`ServerRecipeBook.addRecipes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeRef {
    Shaped(u32),
    Shapeless(u32),
    /// Index dans `RecipeRegistry::cooking` (toutes cuissons mêlées).
    Cooking(u32),
    Stonecutting(u32),
    SmithingTransform(u32),
}

/// Catégorie brute d'une recette du registre (catégories de livre Vanilla).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeCategory {
    /// Craft : `CraftingBookCategory` (`building` / `redstone` / `equipment` / `misc`).
    Crafting(CraftingBookCategory),
    /// Cuisson : type + `CookingBookCategory` (`food` / `blocks` / `misc`).
    Cooking(CookingKind, CookingBookCategory),
    Stonecutting,
    Smithing,
}

impl RecipeRef {
    pub fn shaped(self) -> Option<&'static ShapedRecipe> {
        match self {
            RecipeRef::Shaped(i) => registry().shaped.get(i as usize),
            _ => None,
        }
    }

    pub fn shapeless(self) -> Option<&'static ShapelessRecipe> {
        match self {
            RecipeRef::Shapeless(i) => registry().shapeless.get(i as usize),
            _ => None,
        }
    }

    pub fn cooking(self) -> Option<&'static CookingRecipe> {
        match self {
            RecipeRef::Cooking(i) => registry().cooking.get(i as usize),
            _ => None,
        }
    }

    pub fn stonecutting(self) -> Option<&'static StonecuttingRecipe> {
        match self {
            RecipeRef::Stonecutting(i) => registry().stonecutting.get(i as usize),
            _ => None,
        }
    }

    pub fn smithing_transform(self) -> Option<&'static SmithingTransformRecipe> {
        match self {
            RecipeRef::SmithingTransform(i) => registry().smithing_transform.get(i as usize),
            _ => None,
        }
    }

    /// Fichier Vanilla d'origine (identité textuelle, tests/débogage).
    pub fn source(self) -> Option<&'static str> {
        if let Some(r) = self.shaped() {
            return Some(r.source.as_str());
        }
        if let Some(r) = self.shapeless() {
            return Some(r.source.as_str());
        }
        if let Some(r) = self.cooking() {
            return Some(r.source.as_str());
        }
        if let Some(r) = self.stonecutting() {
            return Some(r.source.as_str());
        }
        self.smithing_transform().map(|r| r.source.as_str())
    }

    /// Résultat de la recette.
    pub fn result(self) -> Option<CraftResult> {
        if let Some(r) = self.shaped() {
            return Some(r.result);
        }
        if let Some(r) = self.shapeless() {
            return Some(r.result);
        }
        if let Some(r) = self.cooking() {
            return Some(r.result);
        }
        if let Some(r) = self.stonecutting() {
            return Some(r.result);
        }
        self.smithing_transform().map(|r| r.result)
    }

    /// Catégorie de livre de la recette (`None` : feu de camp, hors livre).
    pub fn category(self) -> Option<RecipeCategory> {
        if let Some(r) = self.shaped() {
            return Some(RecipeCategory::Crafting(r.category));
        }
        if let Some(r) = self.shapeless() {
            return Some(RecipeCategory::Crafting(r.category));
        }
        if let Some(r) = self.cooking() {
            return Some(RecipeCategory::Cooking(r.kind, r.category));
        }
        if self.stonecutting().is_some() {
            return Some(RecipeCategory::Stonecutting);
        }
        if self.smithing_transform().is_some() {
            return Some(RecipeCategory::Smithing);
        }
        None
    }

    /// Tous les ingrédients non vides de la recette (façonnée : cellules du
    /// cadre, ligne par ligne ; forge : modèle, base, addition).
    pub fn ingredients(self) -> Vec<Ingredient> {
        if let Some(r) = self.shaped() {
            return r.pattern.iter().flatten().flatten().cloned().collect();
        }
        if let Some(r) = self.shapeless() {
            return r.ingredients.clone();
        }
        if let Some(r) = self.cooking() {
            return vec![r.input.clone()];
        }
        if let Some(r) = self.stonecutting() {
            return vec![r.input.clone()];
        }
        if let Some(r) = self.smithing_transform() {
            return vec![r.template.clone(), r.base.clone(), r.addition.clone()];
        }
        Vec::new()
    }

    /// Cadre façonné : `(largeur, hauteur, cellules ligne par ligne)`, `None`
    /// pour les autres catégories. Les cellules vides (`None`) sont conservées
    /// (trous de forme) — c'est ce cadre que `placeRecipe` aligne.
    pub fn pattern(self) -> Option<(usize, usize, Vec<Option<Ingredient>>)> {
        let r = self.shaped()?;
        Some((
            r.width,
            r.height,
            r.pattern.iter().flatten().cloned().collect(),
        ))
    }
}

/// Pile de représentation d'un item `items.json` : bloc homonyme si possible
/// (planches, fourneau…), sinon item pur ; `None` si l'id est inconnu.
pub fn stack_for_item(item: u32) -> Option<ItemStack> {
    let stack = CraftResult { item, count: 1 }.to_stack();
    if stack.is_empty() {
        None
    } else {
        Some(stack)
    }
}

/// Résout un identifiant de recette (`minecraft:oak_planks`, `oak_planks`) en
/// `RecipeRef` du registre courant (`RecipeManager.byKey`). Le registre stocke
/// les recettes par fichier source (`oak_planks.json`, ou
/// `<namespace>/<chemin>.json` pour les data packs) : on compare le chemin sans
/// l'extension et sans le namespace `minecraft:`.
pub fn recipe_by_id(id: &str) -> Option<RecipeRef> {
    let (ns, path) = match id.split_once(':') {
        Some((ns, path)) => (ns, path),
        None => ("minecraft", id),
    };
    book_recipes().into_iter().find(|recipe| {
        let Some(source) = recipe.source() else {
            return false;
        };
        let source = source.strip_suffix(".json").unwrap_or(source);
        if ns == "minecraft" {
            source == path
        } else {
            source == format!("{ns}/{path}")
        }
    })
}

/// Toutes les recettes **visibles au livre** (catégories de livre Vanilla) dans
/// l'ordre du registre : façonnées, sans forme, cuissons (hors feu de camp),
/// taille de pierre, forge. Ni les recettes spéciales ni les trim n'y figurent.
pub fn book_recipes() -> Vec<RecipeRef> {
    let reg = registry();
    let mut out = Vec::with_capacity(
        reg.shaped.len()
            + reg.shapeless.len()
            + reg.cooking.len()
            + reg.stonecutting.len()
            + reg.smithing_transform.len(),
    );
    out.extend((0..reg.shaped.len() as u32).map(RecipeRef::Shaped));
    out.extend((0..reg.shapeless.len() as u32).map(RecipeRef::Shapeless));
    out.extend(
        reg.cooking
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind != CookingKind::Campfire)
            .map(|(i, _)| RecipeRef::Cooking(i as u32)),
    );
    out.extend((0..reg.stonecutting.len() as u32).map(RecipeRef::Stonecutting));
    out.extend((0..reg.smithing_transform.len() as u32).map(RecipeRef::SmithingTransform));
    out
}

/// Index inverse « id d'item → recettes » construit au chargement (déblocage
/// à l'acquisition d'un ingrédient). `None` tant que `init` n'a pas tourné :
/// `recipes_with_ingredient` retombe alors sur un scan linéaire.
///
/// Politique d'état global : le registre Vanilla de base reste immuable dans
/// [`BASE`]. Les surcharges de datapacks sont compilées dans un registre
/// effectif distinct, installé dans [`CURRENT`] (pointeur `'static` fuité).
/// [`reset_datapack_overrides`] réinstalle la base : charger un autre monde
/// efface donc toujours les surcharges du précédent. L'index est reconstruit
/// à chaque bascule.
static INGREDIENT_INDEX: RwLock<Option<HashMap<u32, Vec<RecipeRef>>>> = RwLock::new(None);

fn build_ingredient_index() -> HashMap<u32, Vec<RecipeRef>> {
    let mut map: HashMap<u32, Vec<RecipeRef>> = HashMap::new();
    for recipe in book_recipes() {
        for ingredient in recipe.ingredients() {
            for id in ingredient.item_ids() {
                let list = map.entry(id).or_default();
                if !list.contains(&recipe) {
                    list.push(recipe);
                }
            }
        }
    }
    map
}

/// Recettes du livre dont un ingrédient accepte l'item `item` — c'est la table
/// du déblocage Vanilla : obtenir un item débloque toutes les recettes qui
/// l'utilisent comme ingrédient (`ServerRecipeBook.addRecipes`).
pub fn recipes_with_ingredient(item: u32) -> Vec<RecipeRef> {
    if let Some(index) = INGREDIENT_INDEX
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    {
        return index.get(&item).cloned().unwrap_or_default();
    }
    book_recipes()
        .into_iter()
        .filter(|r| r.ingredients().iter().any(|i| i.matches_item(item)))
        .collect()
}

/// Nombre d'items présents dans l'index inverse (tests/statistiques).
pub fn indexed_item_count() -> usize {
    INGREDIENT_INDEX
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(HashMap::len))
        .unwrap_or(0)
}

// ─────────────────────────── Registre global ─────────────────────────────────

/// Registre Vanilla immuable, installé une seule fois par [`init`].
static BASE: OnceLock<RecipeRegistry> = OnceLock::new();

/// Registre effectif courant (base ou base + surcharges de datapacks).
static CURRENT: RwLock<Option<&'static RecipeRegistry>> = RwLock::new(None);

fn install(reg: RecipeRegistry) {
    // `init()` est idempotent et appelé par de nombreux tests/appelants : seul
    // le premier chargement installe la base. Les appels suivants ne doivent
    // surtout pas réinitialiser les surcharges de datapacks déjà appliquées.
    if BASE.set(reg).is_ok() {
        reset_datapack_overrides();
    }
}

fn rebuild_ingredient_index() {
    let index = build_ingredient_index();
    if let Ok(mut guard) = INGREDIENT_INDEX.write() {
        *guard = Some(index);
    }
}

/// Registre global (vide tant que [`crate::minecraft_data::init`] n'a pas
/// chargé les données — l'API répond alors `None` partout, sans panic).
pub fn registry() -> &'static RecipeRegistry {
    static EMPTY: OnceLock<RecipeRegistry> = OnceLock::new();
    CURRENT
        .read()
        .ok()
        .and_then(|guard| *guard)
        .unwrap_or_else(|| EMPTY.get_or_init(RecipeRegistry::default))
}

/// Les données Vanilla sont-elles chargées ?
pub fn loaded() -> bool {
    BASE.get().is_some()
}

/// Réinstalle le registre Vanilla de base : aucune surcharge de datapack.
///
/// Appelé au début de chaque [`super::datapack::apply_world_datapacks`], donc
/// charger un autre monde (ou un monde sans datapack) ne conserve jamais les
/// surcharges du monde précédent. Sans données Vanilla chargées, ne fait rien.
pub(crate) fn reset_datapack_overrides() {
    let Some(base) = BASE.get() else {
        return;
    };
    if let Ok(mut guard) = CURRENT.write() {
        *guard = Some(base);
    }
    rebuild_ingredient_index();
}

fn install_effective(reg: RecipeRegistry) {
    let leaked: &'static RecipeRegistry = Box::leak(Box::new(reg));
    if let Ok(mut guard) = CURRENT.write() {
        *guard = Some(leaked);
    }
    rebuild_ingredient_index();
}

/// Compteurs réels par catégorie (stats/tests).
pub fn recipe_counts() -> RecipeCounts {
    registry().counts()
}

/// Items d'un tag résolu (`planks`, `logs`, `coals`…), `None` si inconnu.
pub fn tag_items(name: &str) -> Option<&'static [u32]> {
    registry().tag_items(name)
}

/// Ramène un `ItemStack` à son id d'item Prismarine, `None` si la case est vide
/// ou si le bloc n'a pas d'item équivalent (eau, cultures…).
pub fn stack_item_id(stack: ItemStack) -> Option<u32> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        Some(stack.id as u32)
    } else {
        item_id_by_name(block_name(stack.id))
    }
}

// ─────────────────────────── Correspondance ──────────────────────────────────

/// Grille de craft : 9 cases ligne par ligne (pas 3). `size` = côté utilisable
/// (2 pour la grille du joueur, 3 pour l'établi) ; les cases hors zone sont
/// considérées vides. La zone 2×2 occupe les indices 0, 1, 3, 4.
fn grid_cells(grid: &[Option<ItemStack>; 9], size: usize) -> [Option<ItemStack>; 9] {
    let s = size.clamp(1, 3);
    let mut out = [None; 9];
    for y in 0..s {
        for x in 0..s {
            out[y * 3 + x] = grid[y * 3 + x];
        }
    }
    out
}

/// Recette façonnée correspondant à la grille (première dans l'ordre du
/// registre), ou `None`.
pub fn match_crafting_recipe(
    grid: &[Option<ItemStack>; 9],
    size: usize,
) -> Option<&'static ShapedRecipe> {
    let cells = grid_cells(grid, size);
    registry().shaped.iter().find(|r| shaped_matches(r, &cells))
}

/// Recette façonnée correspondant à la grille (résultat seul).
pub fn match_crafting(grid: &[Option<ItemStack>; 9], size: usize) -> Option<CraftResult> {
    match_crafting_in(registry(), grid, size)
}

/// Variante pure de [`match_crafting`], testable sur un registre quelconque.
pub fn match_crafting_in(
    reg: &RecipeRegistry,
    grid: &[Option<ItemStack>; 9],
    size: usize,
) -> Option<CraftResult> {
    let cells = grid_cells(grid, size);
    reg.shaped
        .iter()
        .find(|r| shaped_matches(r, &cells))
        .map(|r| r.result)
}

/// Recette sans forme correspondant à la grille (première dans l'ordre du
/// registre), ou `None`.
pub fn match_shapeless_recipe(
    grid: &[Option<ItemStack>; 9],
    size: usize,
) -> Option<&'static ShapelessRecipe> {
    let cells = grid_cells(grid, size);
    let pool = occupied(&cells);
    if pool.is_empty() {
        return None;
    }
    registry()
        .shapeless
        .iter()
        .find(|r| shapeless_matches(r, &pool))
}

/// Recette sans forme correspondant à la grille (résultat seul).
pub fn match_shapeless(grid: &[Option<ItemStack>; 9], size: usize) -> Option<CraftResult> {
    match_shapeless_in(registry(), grid, size)
}

/// Variante pure de [`match_shapeless`], testable sur un registre quelconque.
pub fn match_shapeless_in(
    reg: &RecipeRegistry,
    grid: &[Option<ItemStack>; 9],
    size: usize,
) -> Option<CraftResult> {
    let cells = grid_cells(grid, size);
    let pool = occupied(&cells);
    if pool.is_empty() {
        return None;
    }
    reg.shapeless
        .iter()
        .find(|r| shapeless_matches(r, &pool))
        .map(|r| r.result)
}

/// Essaie d'abord une recette façonnée, puis une recette sans forme (ordre
/// documenté : le registre Vanilla mélange les deux types, nous privilégions le
/// façonnée à forme égale).
pub fn match_any_crafting(grid: &[Option<ItemStack>; 9], size: usize) -> Option<CraftResult> {
    match_any_crafting_ref(grid, size).map(|(_, result)| result)
}

/// Comme [`match_any_crafting`], en retournant aussi la **référence** de la
/// recette trouvée (nécessaire à `doLimitedCrafting` :
/// `RecipeHolder.setRecipeUsed` vérifie `RecipeBook.contains(recipe)`).
pub fn match_any_crafting_ref(
    grid: &[Option<ItemStack>; 9],
    size: usize,
) -> Option<(RecipeRef, CraftResult)> {
    let cells = grid_cells(grid, size);
    let reg = registry();
    if let Some((i, r)) = reg
        .shaped
        .iter()
        .enumerate()
        .find(|(_, r)| shaped_matches(r, &cells))
    {
        return Some((RecipeRef::Shaped(i as u32), r.result));
    }
    let pool = occupied(&cells);
    if pool.is_empty() {
        return None;
    }
    reg.shapeless
        .iter()
        .enumerate()
        .find(|(_, r)| shapeless_matches(r, &pool))
        .map(|(i, r)| (RecipeRef::Shapeless(i as u32), r.result))
}

/// Cases non vides de la grille (une case = un ingrédient, comme Vanilla : la
/// quantité du stack ne compte pas).
fn occupied(cells: &[Option<ItemStack>; 9]) -> Vec<ItemStack> {
    cells
        .iter()
        .flatten()
        .copied()
        .filter(|s| !s.is_empty())
        .collect()
}

/// Équivalent `ShapedRecipe.matches` 1.20.1 : à chaque décalage possible,
/// la forme est testée normale **et** en miroir, et toute case hors forme doit
/// être vide.
fn shaped_matches(r: &ShapedRecipe, grid: &[Option<ItemStack>; 9]) -> bool {
    if r.width == 0 || r.height == 0 || r.width > 3 || r.height > 3 {
        return false;
    }
    for mirror in [true, false] {
        for oy in 0..=(3 - r.height) {
            for ox in 0..=(3 - r.width) {
                if shaped_matches_at(r, grid, ox, oy, mirror) {
                    return true;
                }
            }
        }
    }
    false
}

fn shaped_matches_at(
    r: &ShapedRecipe,
    grid: &[Option<ItemStack>; 9],
    ox: usize,
    oy: usize,
    mirror: bool,
) -> bool {
    for gy in 0..3 {
        for gx in 0..3 {
            let inside = gy >= oy && gy < oy + r.height && gx >= ox && gx < ox + r.width;
            let cell = grid[gy * 3 + gx];
            if inside {
                let cx = if mirror {
                    r.width - 1 - (gx - ox)
                } else {
                    gx - ox
                };
                match &r.pattern[gy - oy][cx] {
                    Some(ing) => {
                        if !cell.is_some_and(|s| ing.matches(s)) {
                            return false;
                        }
                    }
                    None => {
                        if cell.is_some_and(|s| !s.is_empty()) {
                            return false;
                        }
                    }
                }
            } else if cell.is_some_and(|s| !s.is_empty()) {
                return false;
            }
        }
    }
    true
}

/// Équivalent `ShapelessRecipe.matches` : chaque ingrédient consomme une case
/// correspondante, et **toutes** les cases doivent être consommées (multiset
/// exact, sans tenir compte des quantités).
fn shapeless_matches(r: &ShapelessRecipe, pool: &[ItemStack]) -> bool {
    if r.ingredients.len() != pool.len() {
        return false;
    }
    let mut used = vec![false; pool.len()];
    for ing in &r.ingredients {
        let mut found = false;
        for (i, stack) in pool.iter().enumerate() {
            if !used[i] && ing.matches(*stack) {
                used[i] = true;
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

// ─────────────────────────── Cuisson / taille / forge ────────────────────────

/// Résultat d'une cuisson : `(pile, expérience)`, ou `None`.
pub fn cooking_result(kind: CookingKind, input: ItemStack) -> Option<(ItemStack, f32)> {
    registry()
        .cooking_recipe(kind, input)
        .map(|r| (r.result.to_stack(), r.experience))
}

/// Fonte (`RecipeType.SMELTING`) : résultat + expérience.
pub fn smelting_result(input: ItemStack) -> Option<(ItemStack, f32)> {
    cooking_result(CookingKind::Smelting, input)
}

/// Grillage (`RecipeType.BLASTING`) : résultat + expérience.
pub fn blasting_result(input: ItemStack) -> Option<(ItemStack, f32)> {
    cooking_result(CookingKind::Blasting, input)
}

/// Fumage (`RecipeType.SMOKING`) : résultat + expérience.
pub fn smoking_result(input: ItemStack) -> Option<(ItemStack, f32)> {
    cooking_result(CookingKind::Smoking, input)
}

/// Feu de camp (`RecipeType.CAMPFIRE_COOKING`) : résultat + expérience.
pub fn campfire_result(input: ItemStack) -> Option<(ItemStack, f32)> {
    cooking_result(CookingKind::Campfire, input)
}

/// Toutes les sorties de la taille de pierre pour `input` (comme le menu du
/// tailleur : la première est le résultat par défaut), `None` si aucune.
pub fn stonecutting_result(input: ItemStack) -> Option<Vec<ItemStack>> {
    let out: Vec<ItemStack> = registry()
        .stonecutting
        .iter()
        .filter(|r| r.input.matches(input))
        .map(|r| r.result.to_stack())
        .collect();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Forge netherite : `(modèle, base, addition)` -> résultat, ou `None`.
pub fn smithing_transform_result(
    template: ItemStack,
    base: ItemStack,
    addition: ItemStack,
) -> Option<ItemStack> {
    registry()
        .smithing_transform
        .iter()
        .find(|r| {
            r.template.matches(template) && r.base.matches(base) && r.addition.matches(addition)
        })
        .map(|r| r.result.to_stack())
}

/// Trim de forge : le trio `(modèle, base, addition)` est-il valide ?
/// (Le résultat dépend du motif ; aucun item statique à renvoyer.)
pub fn smithing_trim_matches(template: ItemStack, base: ItemStack, addition: ItemStack) -> bool {
    registry().smithing_trim.iter().any(|r| {
        r.template.matches(template) && r.base.matches(base) && r.addition.matches(addition)
    })
}

// ─────────────────────────── Chargement ──────────────────────────────────────

/// Charge le registre Vanilla (silencieux si les fichiers extraits sont
/// absents : les appelants retombent sur le registre Prismarine historique).
pub(super) fn init() {
    if let Some(reg) = load_registry() {
        install(reg);
        self_check();
    }
}

/// Auto-vérification au démarrage : exerce l'API publique sur des cas connus,
/// valide les tags et résume les compteurs par catégorie sur stderr. Renvoie
/// `false` si un cas échoue (données corrompues) — sans panic.
pub(super) fn self_check() -> bool {
    let reg = registry();
    let mut failures: Vec<String> = Vec::new();
    if !loaded() {
        failures.push("registre non installé".into());
    }
    if reg.skipped != 0 {
        failures.push(format!("{} recettes ignorées (attendu 0)", reg.skipped));
    }

    // Tags : planches (11 variantes), charbons (2), table cohérente.
    let planks = tag_items("planks").unwrap_or(&[]);
    if planks.len() != 11 {
        failures.push(format!("tag planks: {} items (11 attendus)", planks.len()));
    }
    let coals = tag_items("coals").unwrap_or(&[]);
    if coals.len() != 2 {
        failures.push(format!("tag coals: {} items (2 attendus)", coals.len()));
    }
    if reg
        .tags
        .iter()
        .find(|t| t.name == "planks")
        .map_or(true, |t| t.items != planks)
    {
        failures.push("table des tags incohérente avec tag_items(planks)".into());
    }

    // Façonné : bâtons <- 2 planches (tag `planks`, n'importe quelle essence).
    let mut grid: [Option<ItemStack>; 9] = [None; 9];
    if let (Some(plank), Some(stick)) = (item_id_by_name("oak_planks"), item_id_by_name("stick")) {
        grid[0] = Some(ItemStack::new_item(plank as u16, 1));
        grid[3] = Some(ItemStack::new_item(plank as u16, 1));
        match match_crafting_recipe(&grid, 2) {
            Some(r)
                if r.result.item == stick
                    && r.result.count == 4
                    && r.pattern
                        .iter()
                        .flatten()
                        .flatten()
                        .any(|i| i.tag_name() == Some("planks")) => {}
            Some(r) => failures.push(format!(
                "bâtons: {} x{} (source {})",
                r.result.item, r.result.count, r.source
            )),
            None => failures.push("bâtons: recette introuvable".into()),
        }
    } else {
        failures.push("items oak_planks/stick introuvables".into());
    }

    // Sans forme : planches <- 1 bûche (stack de bloc -> id d'item).
    let mut grid: [Option<ItemStack>; 9] = [None; 9];
    if let (Some(log), Some(planks_item)) = (id_by_name("oak_log"), item_id_by_name("oak_planks")) {
        grid[0] = Some(ItemStack::new(log, 1));
        if !match_shapeless(&grid, 2).is_some_and(|r| r.item == planks_item && r.count == 4) {
            failures.push("planches <- bûche: échec".into());
        }
        if match_shapeless_recipe(&grid, 2).map(|r| r.source.as_str()) != Some("oak_planks.json") {
            failures.push("planches <- bûche: mauvaise recette (source)".into());
        }
        if match_any_crafting(&grid, 2).is_none() {
            failures.push("match_any_crafting(planches): échec".into());
        }
    } else {
        failures.push("items oak_log/oak_planks introuvables".into());
    }

    // Cuisson : fer brut -> lingot (XP 0.7), sable -> verre (XP 0.1),
    // grillage, fumage (durée), feu de camp (durée 600).
    if let (Some(ore), Some(ingot)) = (id_by_name("iron_ore"), item_id_by_name("iron_ingot")) {
        let iron = ItemStack::new(ore, 1);
        if !smelting_result(iron).is_some_and(|(s, xp)| {
            s == ItemStack::new_item(ingot as u16, 1) && (xp - 0.7).abs() < 1e-6
        }) {
            failures.push("fonte fer brut -> lingot: échec".into());
        }
        if blasting_result(iron).is_none() {
            failures.push("grillage fer brut: échec".into());
        }
    }
    if let (Some(sand), Some(glass)) = (id_by_name("sand"), id_by_name("glass")) {
        if !smelting_result(ItemStack::new(sand, 1))
            .is_some_and(|(s, xp)| s == ItemStack::new(glass, 1) && (xp - 0.1).abs() < 1e-6)
        {
            failures.push("fonte sable -> verre: échec".into());
        }
    }
    if let Some(beef) = item_id_by_name("beef") {
        let raw = ItemStack::new_item(beef as u16, 1);
        if smoking_result(raw).is_none() {
            failures.push("fumage bœuf: échec".into());
        }
        if !reg
            .cooking_recipe(CookingKind::Campfire, raw)
            .is_some_and(|r| r.time == 600)
        {
            failures.push("feu de camp bœuf: durée 600 attendue".into());
        }
    }

    // Taille de pierre : pierre -> dalle ×2.
    if let (Some(stone), Some(slab)) = (id_by_name("stone"), id_by_name("stone_slab")) {
        if !stonecutting_result(ItemStack::new(stone, 1))
            .is_some_and(|v| v.iter().any(|s| *s == ItemStack::new(slab, 2)))
        {
            failures.push("taille de pierre: pierre -> dalles ×2".into());
        }
    }

    // Forge : casque diamant + lingot netherite + modèle -> casque netherite,
    // et trim (modèle + armure + matériau).
    if let (Some(t), Some(b), Some(a), Some(helmet)) = (
        item_id_by_name("netherite_upgrade_smithing_template"),
        item_id_by_name("diamond_helmet"),
        item_id_by_name("netherite_ingot"),
        item_id_by_name("netherite_helmet"),
    ) {
        let out = smithing_transform_result(
            ItemStack::new_item(t as u16, 1),
            ItemStack::new_item(b as u16, 1),
            ItemStack::new_item(a as u16, 1),
        );
        if !out.is_some_and(|s| s == ItemStack::new_item(helmet as u16, 1)) {
            failures.push("forge netherite: échec".into());
        }
    }
    if let (Some(t), Some(b), Some(a)) = (
        item_id_by_name("coast_armor_trim_smithing_template"),
        item_id_by_name("diamond_helmet"),
        item_id_by_name("gold_ingot"),
    ) {
        if !smithing_trim_matches(
            ItemStack::new_item(t as u16, 1),
            ItemStack::new_item(b as u16, 1),
            ItemStack::new_item(a as u16, 1),
        ) {
            failures.push("trim de forge: échec".into());
        }
    }

    // Aucun faux positif sur grille vide.
    let empty: [Option<ItemStack>; 9] = [None; 9];
    if match_crafting(&empty, 3).is_some() || match_shapeless(&empty, 3).is_some() {
        failures.push("grille vide: faux positif".into());
    }

    let c = recipe_counts();
    crate::vlog!(
        "[RECETTES] {} recettes — façonnées {}, sans forme {}, fonte {}, grillage {}, fumage {}, feu de camp {}, taille de pierre {}, forge {}, trim {}, spéciales {} — {} tags, {} items indexés, {} ignorées, auto-test {}",
        c.total(),
        c.shaped,
        c.shapeless,
        c.smelting,
        c.blasting,
        c.smoking,
        c.campfire_cooking,
        c.stonecutting,
        c.smithing_transform,
        c.smithing_trim,
        c.specials,
        reg.tags.len(),
        indexed_item_count(),
        reg.skipped,
        if failures.is_empty() {
            "OK".to_string()
        } else {
            format!("ÉCHEC ({}): {}", failures.len(), failures.join(" ; "))
        }
    );
    failures.is_empty()
}

// ─────────────────────────── Structures JSON brutes ──────────────────────────

#[derive(Deserialize)]
struct RawRecipe {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    pattern: Option<Vec<String>>,
    #[serde(default)]
    key: Option<HashMap<String, RawIngredient>>,
    #[serde(default)]
    ingredients: Option<Vec<RawIngredient>>,
    #[serde(default)]
    ingredient: Option<RawIngredient>,
    #[serde(default)]
    template: Option<RawIngredient>,
    #[serde(default)]
    base: Option<RawIngredient>,
    #[serde(default)]
    addition: Option<RawIngredient>,
    #[serde(default)]
    result: Option<RawResult>,
    #[serde(default)]
    experience: Option<f32>,
    #[serde(default)]
    cookingtime: Option<u32>,
    #[serde(default)]
    source: String,
}

/// Ingrédient brut : un item (`{"item": …}`), un tag (`{"tag": …}`) ou une
/// liste d'alternatives (`[...]` de Vanilla, ex. recette des lits, ou
/// `{"any": [...]}` produite par l'extracteur).
#[derive(Debug)]
struct RawIngredient {
    item: Option<String>,
    tag: Option<String>,
    any: Option<Vec<RawIngredient>>,
}

impl<'de> Deserialize<'de> for RawIngredient {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct ObjectIngredient {
            #[serde(default)]
            item: Option<String>,
            #[serde(default)]
            tag: Option<String>,
            #[serde(default)]
            any: Option<Vec<RawIngredient>>,
        }

        match Value::deserialize(deserializer)? {
            Value::Array(values) => {
                if values.is_empty() {
                    return Err(D::Error::custom("ingrédient vide"));
                }
                let any = values
                    .into_iter()
                    .map(serde_json::from_value::<RawIngredient>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(D::Error::custom)?;
                Ok(RawIngredient {
                    item: None,
                    tag: None,
                    any: Some(any),
                })
            }
            // Forme abrégée tolérée : `"minecraft:stick"`.
            Value::String(item) => Ok(RawIngredient {
                item: Some(item),
                tag: None,
                any: None,
            }),
            value @ Value::Object(_) => {
                let object: ObjectIngredient =
                    serde_json::from_value(value).map_err(D::Error::custom)?;
                Ok(RawIngredient {
                    item: object.item,
                    tag: object.tag,
                    any: object.any,
                })
            }
            _ => Err(D::Error::custom("ingrédient JSON invalide")),
        }
    }
}

#[derive(Deserialize)]
struct RawResult {
    item: String,
    #[serde(default = "one_u32")]
    count: u32,
}

fn one_u32() -> u32 {
    1
}

// ─────────────────────────── Conversion ──────────────────────────────────────

enum ParsedRecipe {
    Shaped(ShapedRecipe),
    Shapeless(ShapelessRecipe),
    Cooking(CookingRecipe),
    Stonecutting(StonecuttingRecipe),
    SmithingTransform(SmithingTransformRecipe),
    SmithingTrim(SmithingTrimRecipe),
    Special(String),
}

fn load_registry() -> Option<RecipeRegistry> {
    let dir = Path::new(VANILLA_DIR);
    let tags_text = std::fs::read_to_string(dir.join("item_tags.json")).ok()?;
    let raw_tags: HashMap<String, Vec<String>> = serde_json::from_str(&tags_text).ok()?;
    let recipes_text = std::fs::read_to_string(dir.join("recipes.json")).ok()?;
    let raw_recipes: Vec<RawRecipe> = serde_json::from_str(&recipes_text).ok()?;

    let (tags, tag_index, unresolved_tags) = resolve_tags(&raw_tags);
    let mut reg = RecipeRegistry {
        tags,
        tag_index,
        skipped: unresolved_tags,
        ..RecipeRegistry::default()
    };
    for raw in &raw_recipes {
        let parsed = parse_recipe(raw, &reg.tag_index, &reg.tags);
        match parsed {
            Ok(ParsedRecipe::Shaped(r)) => reg.shaped.push(r),
            Ok(ParsedRecipe::Shapeless(r)) => reg.shapeless.push(r),
            Ok(ParsedRecipe::Cooking(r)) => reg.cooking.push(r),
            Ok(ParsedRecipe::Stonecutting(r)) => reg.stonecutting.push(r),
            Ok(ParsedRecipe::SmithingTransform(r)) => reg.smithing_transform.push(r),
            Ok(ParsedRecipe::SmithingTrim(r)) => reg.smithing_trim.push(r),
            Ok(ParsedRecipe::Special(kind)) => {
                if let Some(s) = reg.specials.iter_mut().find(|s| s.kind == kind) {
                    s.count += 1;
                } else {
                    reg.specials.push(SpecialRecipe { kind, count: 1 });
                }
            }
            Err(()) => reg.skipped += 1,
        }
    }
    Some(reg)
}

fn parse_recipe(
    raw: &RawRecipe,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<ParsedRecipe, ()> {
    let kind = raw
        .kind
        .strip_prefix("minecraft:")
        .unwrap_or(raw.kind.as_str());
    match kind {
        "crafting_shaped" => Ok(ParsedRecipe::Shaped(convert_shaped(raw, tag_index, tags)?)),
        "crafting_shapeless" => Ok(ParsedRecipe::Shapeless(convert_shapeless(
            raw, tag_index, tags,
        )?)),
        "smelting" => Ok(ParsedRecipe::Cooking(convert_cooking(
            raw,
            CookingKind::Smelting,
            tag_index,
            tags,
        )?)),
        "blasting" => Ok(ParsedRecipe::Cooking(convert_cooking(
            raw,
            CookingKind::Blasting,
            tag_index,
            tags,
        )?)),
        "smoking" => Ok(ParsedRecipe::Cooking(convert_cooking(
            raw,
            CookingKind::Smoking,
            tag_index,
            tags,
        )?)),
        "campfire_cooking" => Ok(ParsedRecipe::Cooking(convert_cooking(
            raw,
            CookingKind::Campfire,
            tag_index,
            tags,
        )?)),
        "stonecutting" => Ok(ParsedRecipe::Stonecutting(convert_stonecutting(
            raw, tag_index, tags,
        )?)),
        "smithing_transform" => Ok(ParsedRecipe::SmithingTransform(convert_smithing_transform(
            raw, tag_index, tags,
        )?)),
        "smithing_trim" => Ok(ParsedRecipe::SmithingTrim(convert_smithing_trim(
            raw, tag_index, tags,
        )?)),
        // Recettes spéciales : comptées, non simulées (NBT dynamique).
        other if other == "crafting_decorated_pot" || other.starts_with("crafting_special_") => {
            Ok(ParsedRecipe::Special(other.to_string()))
        }
        _ => Err(()),
    }
}

/// Nom d'item sans namespace (`minecraft:oak_planks` → `oak_planks`), forme
/// utilisée par les registres Prismarine. Les namespaces custom sont conservés.
fn normalize_item_name(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Nom de tag normalisé : `#minecraft:planks` → `planks`, `mypack:foo` reste
/// `mypack:foo`. Les tags Vanilla extraits sont mémorisés sans namespace.
fn normalize_tag_name(name: &str) -> String {
    let name = name.strip_prefix('#').unwrap_or(name);
    name.strip_prefix("minecraft:").unwrap_or(name).to_string()
}

fn convert_ingredient(
    raw: &RawIngredient,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<Ingredient, ()> {
    if let Some(list) = &raw.any {
        let mut out = Vec::with_capacity(list.len());
        for sub in list {
            out.push(convert_ingredient(sub, tag_index, tags)?);
        }
        return Ok(Ingredient::Any(out));
    }
    if let Some(item) = &raw.item {
        let id = item_id_by_name(normalize_item_name(item)).ok_or(())?;
        return Ok(Ingredient::Item(id));
    }
    if let Some(tag) = &raw.tag {
        let key = normalize_tag_name(tag);
        let items = tag_index
            .get(&key)
            .and_then(|&i| tags.get(i))
            .map(|t| t.items.clone())
            .ok_or(())?;
        return Ok(Ingredient::Tag { name: key, items });
    }
    Err(())
}

fn convert_result(raw: &RawResult) -> Result<CraftResult, ()> {
    let item = item_id_by_name(normalize_item_name(&raw.item)).ok_or(())?;
    Ok(CraftResult {
        item,
        count: raw.count.max(1),
    })
}

/// Cadre minimal de la forme (comme `ShapedRecipe.Pattern.fromJson`) : les
/// lignes/colonnes vides en bord sont retirées, les trous intérieurs restent.
fn normalize_pattern(pattern: &[String]) -> Option<(Vec<Vec<char>>, usize, usize)> {
    if pattern.is_empty() || pattern.len() > 3 {
        return None;
    }
    let width = pattern.iter().map(|r| r.chars().count()).max()?;
    if width == 0 || width > 3 {
        return None;
    }
    let rows: Vec<Vec<char>> = pattern
        .iter()
        .map(|r| {
            let mut v: Vec<char> = r.chars().collect();
            v.resize(width, ' ');
            v
        })
        .collect();
    let height = rows.len();
    let top = rows.iter().position(|r| r.iter().any(|c| *c != ' '))?;
    let bottom = rows.iter().rposition(|r| r.iter().any(|c| *c != ' '))?;
    let left = (0..width).find(|&x| (top..=bottom).any(|y| rows[y][x] != ' '))?;
    let right = (0..width).rposition(|x| (top..=bottom).any(|y| rows[y][x] != ' '))?;
    let cropped = (top..=bottom)
        .map(|y| rows[y][left..=right].to_vec())
        .collect();
    Some((cropped, right - left + 1, bottom - top + 1))
}

fn convert_shaped(
    raw: &RawRecipe,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<ShapedRecipe, ()> {
    let pattern = raw.pattern.as_ref().ok_or(())?;
    let key_raw = raw.key.as_ref().ok_or(())?;
    let (rows, width, height) = normalize_pattern(pattern).ok_or(())?;
    let mut key: HashMap<char, Ingredient> = HashMap::with_capacity(key_raw.len());
    for (sym, ing) in key_raw {
        let ch = sym.chars().next().ok_or(())?;
        key.insert(ch, convert_ingredient(ing, tag_index, tags)?);
    }
    let mut cells = Vec::with_capacity(height);
    for y in 0..height {
        let mut row = Vec::with_capacity(width);
        for x in 0..width {
            let ch = rows[y][x];
            if ch == ' ' {
                row.push(None);
            } else {
                row.push(Some(key.get(&ch).ok_or(())?.clone()));
            }
        }
        cells.push(row);
    }
    Ok(ShapedRecipe {
        pattern: cells,
        width,
        height,
        result: convert_result(raw.result.as_ref().ok_or(())?)?,
        category: raw
            .category
            .as_deref()
            .map(CraftingBookCategory::from_name)
            .unwrap_or(CraftingBookCategory::Misc),
        source: raw.source.clone(),
    })
}

fn convert_shapeless(
    raw: &RawRecipe,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<ShapelessRecipe, ()> {
    let raw_ing = raw.ingredients.as_ref().ok_or(())?;
    let mut ingredients = Vec::with_capacity(raw_ing.len());
    for ing in raw_ing {
        ingredients.push(convert_ingredient(ing, tag_index, tags)?);
    }
    Ok(ShapelessRecipe {
        ingredients,
        result: convert_result(raw.result.as_ref().ok_or(())?)?,
        category: raw
            .category
            .as_deref()
            .map(CraftingBookCategory::from_name)
            .unwrap_or(CraftingBookCategory::Misc),
        source: raw.source.clone(),
    })
}

fn convert_cooking(
    raw: &RawRecipe,
    kind: CookingKind,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<CookingRecipe, ()> {
    Ok(CookingRecipe {
        kind,
        input: convert_ingredient(raw.ingredient.as_ref().ok_or(())?, tag_index, tags)?,
        result: convert_result(raw.result.as_ref().ok_or(())?)?,
        experience: raw.experience.unwrap_or(0.0),
        time: raw.cookingtime.unwrap_or_else(|| kind.default_time()),
        category: raw
            .category
            .as_deref()
            .map(CookingBookCategory::from_name)
            .unwrap_or(CookingBookCategory::Misc),
        source: raw.source.clone(),
    })
}

fn convert_stonecutting(
    raw: &RawRecipe,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<StonecuttingRecipe, ()> {
    Ok(StonecuttingRecipe {
        input: convert_ingredient(raw.ingredient.as_ref().ok_or(())?, tag_index, tags)?,
        result: convert_result(raw.result.as_ref().ok_or(())?)?,
        source: raw.source.clone(),
    })
}

fn convert_smithing_transform(
    raw: &RawRecipe,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<SmithingTransformRecipe, ()> {
    Ok(SmithingTransformRecipe {
        template: convert_ingredient(raw.template.as_ref().ok_or(())?, tag_index, tags)?,
        base: convert_ingredient(raw.base.as_ref().ok_or(())?, tag_index, tags)?,
        addition: convert_ingredient(raw.addition.as_ref().ok_or(())?, tag_index, tags)?,
        result: convert_result(raw.result.as_ref().ok_or(())?)?,
        source: raw.source.clone(),
    })
}

fn convert_smithing_trim(
    raw: &RawRecipe,
    tag_index: &HashMap<String, usize>,
    tags: &[TagDef],
) -> Result<SmithingTrimRecipe, ()> {
    Ok(SmithingTrimRecipe {
        template: convert_ingredient(raw.template.as_ref().ok_or(())?, tag_index, tags)?,
        base: convert_ingredient(raw.base.as_ref().ok_or(())?, tag_index, tags)?,
        addition: convert_ingredient(raw.addition.as_ref().ok_or(())?, tag_index, tags)?,
        source: raw.source.clone(),
    })
}

// ─────────────────────────── Résolution des tags ─────────────────────────────

/// Résout tous les tags (références `#tag` incluses, récursivement) en ids
/// d'items triés sans doublon. Renvoie (tags triés par nom, index, non résolus).
fn resolve_tags(
    raw: &HashMap<String, Vec<String>>,
) -> (Vec<TagDef>, HashMap<String, usize>, usize) {
    let mut names: Vec<&str> = raw.keys().map(String::as_str).collect();
    names.sort_unstable();
    let mut memo: HashMap<String, Option<Vec<u32>>> = HashMap::new();
    let mut tags = Vec::with_capacity(names.len());
    let mut index = HashMap::with_capacity(names.len());
    let mut unresolved = 0usize;
    for name in names {
        let mut stack = Vec::new();
        match resolve_tag(name, raw, &mut memo, &mut stack) {
            Some(items) => {
                index.insert(name.to_string(), tags.len());
                tags.push(TagDef {
                    name: name.to_string(),
                    items,
                });
            }
            None => unresolved += 1,
        }
    }
    (tags, index, unresolved)
}

fn resolve_tag(
    name: &str,
    raw: &HashMap<String, Vec<String>>,
    memo: &mut HashMap<String, Option<Vec<u32>>>,
    stack: &mut Vec<String>,
) -> Option<Vec<u32>> {
    let key = normalize_tag_name(name);
    if let Some(cached) = memo.get(&key) {
        return cached.clone();
    }
    if stack.iter().any(|s| *s == key) {
        return None; // cycle (ne devrait pas arriver dans les données Vanilla)
    }
    let values = raw.get(&key)?.clone();
    stack.push(key.clone());
    let mut out: Vec<u32> = Vec::new();
    let mut ok = true;
    for value in &values {
        if let Some(sub) = value.strip_prefix('#') {
            match resolve_tag(sub, raw, memo, stack) {
                Some(items) => out.extend(items),
                None => {
                    ok = false;
                    break;
                }
            }
        } else {
            match item_id_by_name(normalize_item_name(value)) {
                Some(id) => out.push(id),
                None => {
                    ok = false;
                    break;
                }
            }
        }
    }
    stack.pop();
    let result = if ok {
        out.sort_unstable();
        out.dedup();
        Some(out)
    } else {
        None
    };
    memo.insert(key, result.clone());
    result
}

// ─────────────────── Surcharges de datapacks (monde) ─────────────────────────

fn apply_issue(
    report: &mut DatapackApplyReport,
    pack: &str,
    path: &str,
    kind: DatapackApplyKind,
    error: impl Into<String>,
) {
    report.errors.push(DatapackApplyIssue {
        pack: pack.to_string(),
        path: path.to_string(),
        kind,
        error: error.into(),
    });
}

/// Identité d'une recette de datapack : chemin complet **avec** `.json` pour
/// `minecraft` (les sources Vanilla incluent l'extension), préfixé du namespace
/// pour les packs custom (`mypack:foo.json`).
fn datapack_recipe_key(namespace: &str, relative: &str) -> String {
    if namespace == "minecraft" {
        relative.to_string()
    } else {
        format!("{namespace}:{relative}")
    }
}

fn remove_recipe_by_source(reg: &mut RecipeRegistry, source: &str) -> bool {
    let before = reg.shaped.len()
        + reg.shapeless.len()
        + reg.cooking.len()
        + reg.stonecutting.len()
        + reg.smithing_transform.len()
        + reg.smithing_trim.len();
    reg.shaped.retain(|r| r.source != source);
    reg.shapeless.retain(|r| r.source != source);
    reg.cooking.retain(|r| r.source != source);
    reg.stonecutting.retain(|r| r.source != source);
    reg.smithing_transform.retain(|r| r.source != source);
    reg.smithing_trim.retain(|r| r.source != source);
    let after = reg.shaped.len()
        + reg.shapeless.len()
        + reg.cooking.len()
        + reg.stonecutting.len()
        + reg.smithing_transform.len()
        + reg.smithing_trim.len();
    before != after
}

/// Applique les recettes et tags d'items des `packs` (dans l'ordre de priorité
/// croissante) au registre Vanilla de base. Ne panique jamais : chaque fichier
/// fautif est consigné dans `report.errors` et ignoré.
pub(crate) fn apply_datapack_recipes(packs: &[Datapack], report: &mut DatapackApplyReport) {
    let Some(base) = BASE.get() else {
        return;
    };
    let mut reg = (*base).clone();
    let mut changed = false;

    // ── Tags d'items (`data/<ns>/tags/items/**`) ─────────────────────────────
    // On repart des tags résolus Vanilla (reconstruits en noms d'items) pour
    // conserver exactement les mêmes ensembles quand aucun pack ne les touche.
    let mut tag_files = 0usize;
    let mut applied_tags: Vec<(String, String, String)> = Vec::new();
    let mut raw_tags: HashMap<String, Vec<String>> = reg
        .tags
        .iter()
        .map(|tag| {
            (
                tag.name.clone(),
                tag.items
                    .iter()
                    .filter_map(|id| item_name_by_id(*id))
                    .map(str::to_string)
                    .collect(),
            )
        })
        .collect();

    for pack in packs {
        for file in &pack.files {
            let Some((namespace, tail)) = data_path_parts(file) else {
                continue;
            };
            let Some(tag_rel) = tail.strip_prefix("tags/") else {
                continue;
            };
            let Some(item_rel) = tag_rel
                .strip_prefix("items/")
                .or_else(|| tag_rel.strip_prefix("item/"))
            else {
                // Les autres tags (blocs, entités…) ne sont pas utilisés par
                // les recettes ni par les tables de butin : ignorés sans bruit.
                continue;
            };
            if !item_rel.ends_with(".json") {
                continue;
            }
            let value = match pack.read_file(file) {
                Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                    Ok(value) => value,
                    Err(e) => {
                        apply_issue(
                            report,
                            &pack.name,
                            file,
                            DatapackApplyKind::Tag,
                            format!("JSON invalide : {e}"),
                        );
                        continue;
                    }
                },
                Err(e) => {
                    apply_issue(
                        report,
                        &pack.name,
                        file,
                        DatapackApplyKind::Tag,
                        e.to_string(),
                    );
                    continue;
                }
            };
            let Some(values) = value.get("values").and_then(Value::as_array) else {
                apply_issue(
                    report,
                    &pack.name,
                    file,
                    DatapackApplyKind::Tag,
                    "champ `values` (tableau) manquant",
                );
                continue;
            };
            let mut parsed = Vec::with_capacity(values.len());
            let mut valid = true;
            for raw in values {
                match raw.as_str() {
                    Some(name) => {
                        if let Some(name) = name.strip_prefix('#') {
                            parsed.push(format!("#{}", normalize_tag_name(name)));
                        } else {
                            parsed.push(normalize_item_name(name).to_string());
                        }
                    }
                    None => {
                        apply_issue(
                            report,
                            &pack.name,
                            file,
                            DatapackApplyKind::Tag,
                            "chaque valeur de tag doit être une chaîne",
                        );
                        valid = false;
                        break;
                    }
                }
            }
            if !valid {
                continue;
            }
            let stem = item_rel.strip_suffix(".json").unwrap_or(item_rel);
            let key = if namespace == "minecraft" {
                stem.to_string()
            } else {
                format!("{namespace}:{stem}")
            };
            let replace = value
                .get("replace")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let replaced = raw_tags.contains_key(&key);
            let entry = raw_tags.entry(key.clone()).or_default();
            if replace {
                entry.clear();
            }
            entry.extend(parsed);
            tag_files += 1;
            applied_tags.push((pack.name.clone(), file.clone(), key.clone()));
            report.overrides.push(DatapackOverride {
                pack: pack.name.clone(),
                kind: DatapackApplyKind::Tag,
                id: key,
                replaced,
            });
        }
    }

    if tag_files > 0 {
        let (tags, tag_index, unresolved) = resolve_tags(&raw_tags);
        reg.tags = tags;
        reg.tag_index = tag_index;
        reg.skipped = unresolved;
        for (pack, path, key) in &applied_tags {
            if !reg.tag_index.contains_key(key) {
                apply_issue(
                    report,
                    pack,
                    path,
                    DatapackApplyKind::Tag,
                    format!("tag `{key}` non résolu (item inconnu ou cycle)"),
                );
            }
        }
        changed = true;
    }

    // ── Recettes (`data/<ns>/recipes/**` ou `recipe/**`) ─────────────────────
    for pack in packs {
        for file in &pack.files {
            let Some((namespace, tail)) = data_path_parts(file) else {
                continue;
            };
            let Some(recipe_rel) = tail
                .strip_prefix("recipes/")
                .or_else(|| tail.strip_prefix("recipe/"))
            else {
                continue;
            };
            if !recipe_rel.ends_with(".json") {
                continue;
            }
            let key = datapack_recipe_key(namespace, recipe_rel);
            let mut value = match pack.read_file(file) {
                Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                    Ok(value) => value,
                    Err(e) => {
                        apply_issue(
                            report,
                            &pack.name,
                            file,
                            DatapackApplyKind::Recipe,
                            format!("JSON invalide : {e}"),
                        );
                        continue;
                    }
                },
                Err(e) => {
                    apply_issue(
                        report,
                        &pack.name,
                        file,
                        DatapackApplyKind::Recipe,
                        e.to_string(),
                    );
                    continue;
                }
            };
            if !value.is_object() {
                apply_issue(
                    report,
                    &pack.name,
                    file,
                    DatapackApplyKind::Recipe,
                    "objet JSON attendu",
                );
                continue;
            }
            if let Value::Object(map) = &mut value {
                map.insert("source".to_string(), Value::String(key.clone()));
            }
            let raw: RawRecipe = match serde_json::from_value(value) {
                Ok(raw) => raw,
                Err(e) => {
                    apply_issue(
                        report,
                        &pack.name,
                        file,
                        DatapackApplyKind::Recipe,
                        format!("recette invalide : {e}"),
                    );
                    continue;
                }
            };
            match parse_recipe(&raw, &reg.tag_index, &reg.tags) {
                Ok(parsed) => {
                    let replaced = remove_recipe_by_source(&mut reg, &key);
                    match parsed {
                        ParsedRecipe::Shaped(r) => reg.shaped.push(r),
                        ParsedRecipe::Shapeless(r) => reg.shapeless.push(r),
                        ParsedRecipe::Cooking(r) => reg.cooking.push(r),
                        ParsedRecipe::Stonecutting(r) => reg.stonecutting.push(r),
                        ParsedRecipe::SmithingTransform(r) => reg.smithing_transform.push(r),
                        ParsedRecipe::SmithingTrim(r) => reg.smithing_trim.push(r),
                        ParsedRecipe::Special(kind) => {
                            if let Some(s) = reg.specials.iter_mut().find(|s| s.kind == kind) {
                                s.count += 1;
                            } else {
                                reg.specials.push(SpecialRecipe { kind, count: 1 });
                            }
                        }
                    }
                    report.recipes_applied += 1;
                    if replaced {
                        report.recipes_overridden += 1;
                    }
                    report.overrides.push(DatapackOverride {
                        pack: pack.name.clone(),
                        kind: DatapackApplyKind::Recipe,
                        id: key,
                        replaced,
                    });
                    changed = true;
                }
                Err(()) => apply_issue(
                    report,
                    &pack.name,
                    file,
                    DatapackApplyKind::Recipe,
                    "recette ignorée : type, ingrédient ou tag non supporté",
                ),
            }
        }
    }

    if changed {
        install_effective(reg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{BLOCK_GLASS, BLOCK_OAK_PLANKS, BLOCK_STONE, BLOCK_WATER};

    fn data() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
    }

    /// Stack « naturel » : bloc s'il existe, sinon item pur.
    fn stack_of(name: &str) -> ItemStack {
        if let Some(block) = id_by_name(name) {
            ItemStack::new(block, 1)
        } else {
            let id = item_id_by_name(name).expect(name) as u16;
            ItemStack::new_item(id, 1)
        }
    }

    fn name_of(stack: ItemStack) -> &'static str {
        item_name_by_id(stack_item_id(stack).expect("stack non vide")).expect("item connu")
    }

    fn grid2(cells: &[(usize, usize, &str)]) -> [Option<ItemStack>; 9] {
        let mut g = [None; 9];
        for &(y, x, name) in cells {
            g[y * 3 + x] = Some(stack_of(name));
        }
        g
    }

    #[test]
    fn baguettes_faconnees_tag_planches() {
        data();
        // Bâtons <- 2 planches empilées (recette façonnée, tag `planks`).
        let g = grid2(&[(0, 0, "oak_planks"), (1, 0, "oak_planks")]);
        let r = match_crafting(&g, 2).expect("bâtons");
        assert_eq!(name_of(ItemStack::new_item(r.item as u16, 1)), "stick");
        assert_eq!(r.count, 4);
        // Tag `planks` : n'importe quelle essence (sapin ici).
        let g = grid2(&[(0, 0, "spruce_planks"), (1, 0, "spruce_planks")]);
        let r = match_crafting(&g, 2).expect("bâtons (sapin)");
        assert_eq!(name_of(ItemStack::new_item(r.item as u16, 1)), "stick");
        // La recette gagnante porte bien le tag, et l'ordre du registre est
        // déterministe (ordre alphabétique des fichiers sources).
        let rec = match_crafting_recipe(&g, 2).expect("recette");
        assert!(rec
            .pattern
            .iter()
            .flatten()
            .flatten()
            .any(|i| i.tag_name() == Some("planks")));
        assert_eq!(rec.source, "stick.json");
    }

    #[test]
    fn planches_par_tag_par_essence() {
        data();
        // Planches <- 1 bûche (sans forme) : un tag par essence.
        for (log, planks) in [
            ("oak_log", "oak_planks"),
            ("spruce_log", "spruce_planks"),
            ("acacia_log", "acacia_planks"),
        ] {
            let g = grid2(&[(0, 0, log)]);
            let r = match_shapeless(&g, 2).unwrap_or_else(|| panic!("{log}"));
            assert_eq!(name_of(ItemStack::new_item(r.item as u16, 1)), planks);
            assert_eq!(r.count, 4, "1 bûche -> 4 planches");
        }
    }

    #[test]
    fn planches_sans_forme_une_buche() {
        data();
        // La grille 2×2 n'utilise que les indices 0,1,3,4 : une bûche posée en
        // (1,0) compte.
        let g = grid2(&[(1, 0, "oak_log")]);
        assert_eq!(
            name_of(ItemStack::new_item(
                match_shapeless(&g, 2).expect("planches").item as u16,
                1
            )),
            "oak_planks"
        );
        // Multiset exact : 2 bûches ou bûche + terre ne donnent rien.
        assert!(match_shapeless(&grid2(&[(0, 0, "oak_log"), (1, 0, "oak_log")]), 2).is_none());
        assert!(match_shapeless(&grid2(&[(0, 0, "oak_log"), (1, 0, "dirt")]), 2).is_none());
    }

    #[test]
    fn grille_2x2_glissee_dans_3x3() {
        data();
        // Table de craft : 2×2 de planches en haut-gauche d'une grille 3×3.
        let g = grid2(&[
            (0, 0, "oak_planks"),
            (0, 1, "oak_planks"),
            (1, 0, "oak_planks"),
            (1, 1, "oak_planks"),
        ]);
        assert_eq!(
            name_of(ItemStack::new_item(
                match_crafting(&g, 3).expect("table de craft").item as u16,
                1
            )),
            "crafting_table"
        );
        // Même forme glissée en bas-droite : Vanilla accepte les 4 positions.
        let g = grid2(&[
            (1, 1, "oak_planks"),
            (1, 2, "oak_planks"),
            (2, 1, "oak_planks"),
            (2, 2, "oak_planks"),
        ]);
        assert_eq!(
            name_of(ItemStack::new_item(
                match_crafting(&g, 3).expect("table glissée").item as u16,
                1
            )),
            "crafting_table"
        );
        // En grille 2×2 (joueur), la zone utile est le 2×2 haut-gauche : les
        // cases du bas-droite sont hors zone -> rien.
        assert!(match_crafting(&g, 2).is_none());
    }

    #[test]
    fn miroir_comme_vanilla() {
        data();
        // Escalier en chêne "#  / ## / ###" : la version en miroir matche aussi.
        let g = grid2(&[
            (0, 2, "oak_planks"),
            (1, 1, "oak_planks"),
            (1, 2, "oak_planks"),
            (2, 0, "oak_planks"),
            (2, 1, "oak_planks"),
            (2, 2, "oak_planks"),
        ]);
        let r = match_crafting(&g, 3).expect("escalier en miroir");
        assert_eq!(name_of(ItemStack::new_item(r.item as u16, 1)), "oak_stairs");
        assert_eq!(r.count, 4);
    }

    #[test]
    fn fonte_fer_et_verre_avec_xp() {
        data();
        // Fer brut (bloc) -> lingot de fer (item pur), XP 0.7.
        let (out, xp) = smelting_result(stack_of("iron_ore")).expect("fer");
        assert_eq!(
            out,
            ItemStack::new_item(item_id_by_name("iron_ingot").unwrap() as u16, 1)
        );
        assert!((xp - 0.7).abs() < 1e-6);
        // Sable (bloc) -> verre (bloc), XP 0.1 ; durée 200 ticks.
        let (out, xp) = smelting_result(stack_of("sand")).expect("verre");
        assert_eq!(out, ItemStack::new(BLOCK_GLASS, 1));
        assert!((xp - 0.1).abs() < 1e-6);
        let rec = registry()
            .cooking_recipe(CookingKind::Smelting, stack_of("sand"))
            .expect("recette verre");
        assert_eq!(rec.time, 200);
        // Terre : ne fond pas.
        assert!(smelting_result(stack_of("dirt")).is_none());
    }

    #[test]
    fn grillage_fumage_feu_de_camp() {
        data();
        // Grillage : fer brut -> lingot, XP 0.7, durée 100.
        let (out, xp) = blasting_result(stack_of("iron_ore")).expect("grillage fer");
        assert_eq!(name_of(out), "iron_ingot");
        assert!((xp - 0.7).abs() < 1e-6);
        assert_eq!(
            registry()
                .cooking_recipe(CookingKind::Blasting, stack_of("iron_ore"))
                .unwrap()
                .time,
            100
        );
        // Fumage et feu de camp : bœuf cru -> steak, XP 0.35 ; 100 vs 600 ticks.
        let (out, xp) = smoking_result(stack_of("beef")).expect("fumage bœuf");
        assert_eq!(name_of(out), "cooked_beef");
        assert!((xp - 0.35).abs() < 1e-6);
        let (out, xp) = campfire_result(stack_of("beef")).expect("feu de camp bœuf");
        assert_eq!(name_of(out), "cooked_beef");
        assert!((xp - 0.35).abs() < 1e-6);
        assert_eq!(
            registry()
                .cooking_recipe(CookingKind::Campfire, stack_of("beef"))
                .unwrap()
                .time,
            600
        );
        // Le fourneau cuit aussi la nourriture (recette `smelting`, 200 ticks),
        // mais le sable ne se grille pas : les catégories restent séparées.
        let (out, xp) = smelting_result(stack_of("beef")).expect("four bœuf");
        assert_eq!(name_of(out), "cooked_beef");
        assert!((xp - 0.35).abs() < 1e-6);
        assert_eq!(
            registry()
                .cooking_recipe(CookingKind::Smelting, stack_of("beef"))
                .unwrap()
                .time,
            200
        );
        assert!(blasting_result(stack_of("sand")).is_none());
    }

    #[test]
    fn taille_de_pierre() {
        data();
        // Pierre -> 7 sorties possibles, dont dalles ×2 (count racine Vanilla).
        let outs = stonecutting_result(ItemStack::new(BLOCK_STONE, 1)).expect("pierre");
        assert!(outs.len() >= 7, "7 sorties attendues, {}", outs.len());
        let slab = id_by_name("stone_slab").unwrap();
        assert!(
            outs.contains(&ItemStack::new(slab, 2)),
            "pierre -> dalles ×2"
        );
        assert!(outs.iter().all(|s| !s.is_empty()));
        // Terre : pas de taille de pierre.
        assert!(stonecutting_result(stack_of("dirt")).is_none());
    }

    #[test]
    fn forge_netherite_et_trim() {
        data();
        // Casque en diamant + lingot netherite + modèle -> casque netherite.
        let out = smithing_transform_result(
            stack_of("netherite_upgrade_smithing_template"),
            stack_of("diamond_helmet"),
            stack_of("netherite_ingot"),
        )
        .expect("forge netherite");
        assert_eq!(name_of(out), "netherite_helmet");
        // Mauvais modèle : rien.
        assert!(smithing_transform_result(
            stack_of("coast_armor_trim_smithing_template"),
            stack_of("diamond_helmet"),
            stack_of("netherite_ingot"),
        )
        .is_none());
        // Trim : modèle coast + armure + or -> valide ; avec de la terre -> non.
        assert!(smithing_trim_matches(
            stack_of("coast_armor_trim_smithing_template"),
            stack_of("diamond_helmet"),
            stack_of("gold_ingot"),
        ));
        assert!(!smithing_trim_matches(
            stack_of("coast_armor_trim_smithing_template"),
            stack_of("diamond_helmet"),
            stack_of("dirt"),
        ));
    }

    #[test]
    fn compteurs_par_categorie() {
        data();
        let c = recipe_counts();
        assert_eq!(c.shaped, 590, "crafting_shaped 1.20.1");
        assert_eq!(c.shapeless, 232, "crafting_shapeless 1.20.1");
        assert_eq!(c.smelting, 70, "smelting 1.20.1");
        assert_eq!(c.blasting, 24, "blasting 1.20.1");
        assert_eq!(c.smoking, 9, "smoking 1.20.1");
        assert_eq!(c.campfire_cooking, 9, "campfire_cooking 1.20.1");
        assert_eq!(c.stonecutting, 201, "stonecutting 1.20.1");
        assert_eq!(c.smithing_transform, 9, "smithing_transform 1.20.1");
        assert_eq!(c.smithing_trim, 16, "smithing_trim 1.20.1");
        assert_eq!(c.specials, 14, "crafting_special_* + decorated_pot 1.20.1");
        assert_eq!(c.total(), 1174);
        assert_eq!(registry().skipped, 0, "aucune recette ignorée");
        assert!(loaded());
    }

    #[test]
    fn grille_vide_aucun_faux_positif() {
        data();
        let empty: [Option<ItemStack>; 9] = [None; 9];
        assert!(match_crafting(&empty, 2).is_none());
        assert!(match_crafting(&empty, 3).is_none());
        assert!(match_shapeless(&empty, 3).is_none());
        assert!(match_any_crafting(&empty, 3).is_none());
        // Stacks vides explicites = cases vides.
        let empty_stacks: [Option<ItemStack>; 9] = [Some(ItemStack::EMPTY); 9];
        assert!(match_crafting(&empty_stacks, 3).is_none());
        assert!(match_shapeless(&empty_stacks, 3).is_none());
    }

    #[test]
    fn shaped_exige_cases_vides_autour() {
        data();
        // 3 planches en L : ne correspond à aucune forme, et une recette ne
        // doit pas accepter d'ingrédient parasite hors de sa forme.
        let g = grid2(&[
            (0, 0, "oak_planks"),
            (1, 0, "oak_planks"),
            (0, 1, "oak_planks"),
        ]);
        assert!(match_crafting(&g, 2).is_none());
        // Bâtons (1×2) + une planche parasite -> refusé.
        let g = grid2(&[
            (0, 0, "oak_planks"),
            (1, 0, "oak_planks"),
            (0, 1, "oak_planks"),
        ]);
        assert!(match_crafting(&g, 3).is_none());
    }

    #[test]
    fn tags_resolus() {
        data();
        // Planches : les 11 variantes 1.20.1.
        let planks = tag_items("planks").expect("tag planks");
        assert_eq!(planks.len(), 11);
        for p in [
            "oak_planks",
            "spruce_planks",
            "cherry_planks",
            "bamboo_planks",
        ] {
            assert!(planks.contains(&item_id_by_name(p).unwrap()), "{p}");
        }
        // Charbons : charbon + charbon de bois.
        let coals = tag_items("coals").expect("tag coals");
        assert_eq!(coals.len(), 2);
        assert!(coals.contains(&item_id_by_name("coal").unwrap()));
        assert!(coals.contains(&item_id_by_name("charcoal").unwrap()));
        // Bûches : les 8 essences de l'overworld (tag dérivé `logs`).
        let logs = tag_items("logs").expect("tag logs");
        for l in [
            "oak_log",
            "spruce_log",
            "birch_log",
            "jungle_log",
            "acacia_log",
            "dark_oak_log",
            "mangrove_log",
            "cherry_log",
        ] {
            assert!(logs.contains(&item_id_by_name(l).unwrap()), "{l}");
        }
        // Tag inconnu.
        assert_eq!(tag_items("inconnu_xyz"), None);
    }

    #[test]
    fn ingredient_alternatives_any() {
        data();
        // Teinture d'un lit : 1 colorant précis + n'importe quel autre lit
        // (liste d'alternatives `[...]` de Vanilla -> `Ingredient::Any`).
        let g = grid2(&[(0, 0, "black_dye"), (1, 0, "white_bed")]);
        let r = match_shapeless(&g, 2).expect("lit noir");
        assert_eq!(name_of(ItemStack::new_item(r.item as u16, 1)), "black_bed");
        // Le colorant est contraint : rouge + lit blanc -> lit rouge.
        let g = grid2(&[(0, 0, "red_dye"), (1, 0, "white_bed")]);
        let r = match_shapeless(&g, 2).expect("lit rouge");
        assert_eq!(name_of(ItemStack::new_item(r.item as u16, 1)), "red_bed");
    }

    #[test]
    fn conflits_departages_par_ordre_du_registre() {
        // Test pur (sans données) : à forme identique, la première recette du
        // registre gagne — ordre documenté = alphabétique des fichiers sources.
        let mut reg = RecipeRegistry::default();
        let ing = Ingredient::Item(42);
        let result_a = CraftResult { item: 1, count: 1 };
        let result_b = CraftResult { item: 2, count: 1 };
        reg.shaped.push(ShapedRecipe {
            pattern: vec![vec![Some(ing.clone())]],
            width: 1,
            height: 1,
            result: result_a,
            category: CraftingBookCategory::Misc,
            source: "aaa.json".into(),
        });
        reg.shaped.push(ShapedRecipe {
            pattern: vec![vec![Some(ing.clone())]],
            width: 1,
            height: 1,
            result: result_b,
            category: CraftingBookCategory::Misc,
            source: "bbb.json".into(),
        });
        let mut grid: [Option<ItemStack>; 9] = [None; 9];
        grid[4] = Some(ItemStack::new_item(42, 1));
        assert_eq!(match_crafting_in(&reg, &grid, 3), Some(result_a));
        // Même règle sans forme.
        reg.shapeless.push(ShapelessRecipe {
            ingredients: vec![ing.clone()],
            result: result_a,
            category: CraftingBookCategory::Misc,
            source: "aaa.json".into(),
        });
        reg.shapeless.push(ShapelessRecipe {
            ingredients: vec![ing],
            result: result_b,
            category: CraftingBookCategory::Misc,
            source: "bbb.json".into(),
        });
        assert_eq!(match_shapeless_in(&reg, &grid, 3), Some(result_a));
    }

    #[test]
    fn canonicalisation_bloc_item() {
        data();
        // Le même nom en bloc ou en item donne le même id canonique.
        let block = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        let item = ItemStack::new_item(item_id_by_name("oak_planks").unwrap() as u16, 1);
        assert_eq!(stack_item_id(block), stack_item_id(item));
        assert_eq!(stack_item_id(block), item_id_by_name("oak_planks"));
        // Case vide / bloc sans item (eau) : aucun ingrédient.
        assert_eq!(stack_item_id(ItemStack::EMPTY), None);
        assert_eq!(stack_item_id(ItemStack::new(BLOCK_WATER, 1)), None);
    }

    // ─────────────────── Catégories et références (livre) ────────────────────

    /// Le champ `category` des JSON est parsé : briques `building`, bouton
    /// `redstone`, épée `equipment`, bateau `misc` ; fonte : `blocks`/`food`.
    #[test]
    fn categories_de_livre_parsee() {
        data();
        let crafted = |name: &str| -> CraftingBookCategory {
            let g = match name {
                "bricks" => grid2(&[
                    (0, 0, "brick"),
                    (0, 1, "brick"),
                    (1, 0, "brick"),
                    (1, 1, "brick"),
                ]),
                "iron_sword" => {
                    grid2(&[(0, 0, "iron_ingot"), (1, 0, "iron_ingot"), (2, 0, "stick")])
                }
                other => panic!("couleur inattendue : {other}"),
            };
            let r = match_crafting_recipe(&g, 3).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(r.result.item, item_id_by_name(name).unwrap(), "{name}");
            r.category
        };
        assert_eq!(crafted("bricks"), CraftingBookCategory::Building);
        assert_eq!(crafted("iron_sword"), CraftingBookCategory::Equipment);
        // Bouton en planches (sans forme, `redstone`).
        let g = grid2(&[(0, 0, "oak_planks")]);
        let r = match_shapeless_recipe(&g, 2).expect("bouton");
        assert_eq!(r.result.item, item_id_by_name("oak_button").unwrap());
        assert_eq!(r.category, CraftingBookCategory::Redstone);
        // Fonte : sable -> verre est `blocks`.
        let glass = registry()
            .cooking_recipe(CookingKind::Smelting, stack_of("sand"))
            .expect("verre");
        assert_eq!(glass.category, CookingBookCategory::Blocks);
        assert_eq!(
            CookingBookCategory::from_name("food"),
            CookingBookCategory::Food
        );
        assert_eq!(
            CookingBookCategory::from_name("inconnu"),
            CookingBookCategory::Misc
        );
    }

    /// `book_recipes` : 1 135 recettes visibles (1174 − 14 spéciales − 16 trim
    /// − 9 feu de camp) et jamais de recette spéciale.
    #[test]
    fn book_recipes_excluent_speciales_trim_et_feu_de_camp() {
        data();
        let refs = book_recipes();
        let counts = recipe_counts();
        let expected = counts.shaped
            + counts.shapeless
            + counts.smelting
            + counts.blasting
            + counts.smoking
            + counts.stonecutting
            + counts.smithing_transform;
        assert_eq!(refs.len(), expected);
        assert_eq!(
            refs.len(),
            1135,
            "1174 − 14 spéciales − 16 trim − 9 feu de camp"
        );
        assert!(refs.iter().all(|r| r.category().is_some()));
        assert!(
            indexed_item_count() > 0,
            "index ingrédients construit à l'init"
        );
    }

    /// `recipes_with_ingredient` : tout ingrédient d'une recette la débloque —
    /// planches (tag) → bâtons, bûche → planches, fer → nombreuses recettes.
    #[test]
    fn index_ingredients_par_item() {
        data();
        let planks = item_id_by_name("oak_planks").unwrap();
        let refs = recipes_with_ingredient(planks);
        let stick = refs
            .iter()
            .find(|r| r.source() == Some("stick.json"))
            .expect("bâtons utilisent le tag planks");
        assert_eq!(stick.result().map(|r| r.item), item_id_by_name("stick"));
        assert_eq!(
            stick.category(),
            Some(RecipeCategory::Crafting(CraftingBookCategory::Misc))
        );
        // Le tag accepte n'importe quelle essence : sapin aussi.
        let refs = recipes_with_ingredient(item_id_by_name("spruce_planks").unwrap());
        assert!(refs.iter().any(|r| r.source() == Some("stick.json")));
        // Bûche de chêne (bloc) -> recettes de planches.
        let log = item_id_by_name("oak_log").unwrap();
        assert!(recipes_with_ingredient(log)
            .iter()
            .any(|r| r.result().map(|x| x.item) == item_id_by_name("oak_planks")));
        // Item inconnu : aucune recette.
        assert!(recipes_with_ingredient(999_999).is_empty());
    }

    /// Accesseurs de `RecipeRef` : cadre façonné, ingrédients, résultat.
    #[test]
    fn recipe_ref_accesseurs() {
        data();
        let stick = book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("stick.json"))
            .expect("recette bâtons");
        let (w, h, cells) = stick.pattern().expect("façonnée");
        assert_eq!((w, h), (1, 2));
        assert_eq!(cells.len(), 2);
        assert!(cells.iter().all(|c| c.is_some()));
        assert_eq!(stick.ingredients().len(), 2);
        assert!(stick.ingredients()[0].matches_item(item_id_by_name("birch_planks").unwrap()));
        assert_eq!(stick.source(), Some("stick.json"));
        // La table de craft n'est l'ingrédient d'aucune recette 1.20.1.
        let table = item_id_by_name("crafting_table").unwrap();
        assert!(recipes_with_ingredient(table).is_empty());
        // `stack_for_item` : bloc homonyme ou item pur.
        let planks = stack_for_item(item_id_by_name("oak_planks").unwrap()).unwrap();
        assert!(!planks.item, "les planches ont un bloc homonyme");
        let ingot = stack_for_item(item_id_by_name("iron_ingot").unwrap()).unwrap();
        assert!(ingot.item, "un lingot est un item pur");
        assert_eq!(stack_for_item(999_999), None);
    }
}
