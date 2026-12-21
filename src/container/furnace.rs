// container/furnace.rs - Fourneau, fumoir et haut-fourneau :
// `AbstractFurnaceBlockEntity` + `AbstractFurnaceMenu` (Minecraft Java 1.20.1).
//
// Contenu :
//   - `FurnaceState` : les 3 slots (entrée, carburant, résultat) et les 4
//     valeurs de données Vanilla (`litTime`, `litDuration`, `cookingProgress`,
//     `cookingTotalTime`), avec `tick()` = traduction de `serverTick` ;
//   - `FurnaceKind` : les trois variantes Vanilla (`FurnaceBlock`,
//     `SmokerBlock`, `BlastFurnaceBlock`) : type de recette (`smelting`,
//     `smoking`, `blasting`), durée de cuisson (200 / 100 / 100 ticks) et
//     durée de combustion du carburant (divisée par 2 au fumoir et au
//     haut-fourneau, `SmokerBlockEntity.getBurnDuration`) ;
//   - les **carburants** (table Vanilla documentée) ;
//   - les **recettes de cuisson** : registre `minecraft_data::recipes`
//     (`smelting` / `smoking` / `blasting`, résultat + XP + durée Vanilla) ;
//   - le registre par position : fourneaux, fumoirs et hauts-fourneaux sont
//     **intégrés** au registre générique des block entities
//     (`crate::world::block_entity`) sous `BlockEntity::Furnace` ; la variante
//     est portée par `FurnaceState::kind` et persistée ; l'état d'un fourneau
//     **ouvert** vit dans son `Container` et fait l'aller-retour avec le
//     registre ;
//   - `sync_block_states` : report de `isLit()` sur la propriété `lit` du bloc
//     (lumière 13 + remaillage via `World::set_state_world`).
//
// Unités : 1 tick = 1/20 s ; temps de cuisson 200 ticks (four) ou 100 ticks
// (fumoir / haut-fourneau) ; les durées de carburant sont celles de
// `Item.getBurnTime` (Vanilla 1.20.1).

use crate::inventory::{ItemStack, MAX_STACK};
use crate::world::block::{block_of_state, property, state_with_over};
use crate::world::chunk::{BLOCK_BLAST_FURNACE, BLOCK_FURNACE, BLOCK_SMOKER};
use crate::world::world::World;

/// Index des slots (`AbstractFurnaceBlockEntity`).
pub const SLOT_INPUT: usize = 0;
pub const SLOT_FUEL: usize = 1;
pub const SLOT_RESULT: usize = 2;
/// Nombre de slots du fourneau.
pub const FURNACE_SLOTS: usize = 3;

/// Temps de cuisson Vanilla (`AbstractFurnaceBlockEntity.BURN_TIME_STANDARD`).
pub const BURN_TIME_STANDARD: i32 = 200;
/// Refroidissement de la progression sans cuisson (`BURN_COOL_SPEED`).
pub const BURN_COOL_SPEED: i32 = 2;

/// Variante de fourneau Vanilla (`AbstractFurnaceBlock`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FurnaceKind {
    /// `FurnaceBlock` / `FurnaceBlockEntity` : recettes `smelting`, 200 ticks.
    Furnace,
    /// `SmokerBlock` / `SmokerBlockEntity` : recettes `smoking`, 100 ticks,
    /// carburant consumé deux fois plus vite.
    Smoker,
    /// `BlastFurnaceBlock` / `BlastFurnaceBlockEntity` : recettes `blasting`,
    /// 100 ticks, carburant consumé deux fois plus vite.
    BlastFurnace,
}

impl Default for FurnaceKind {
    fn default() -> Self {
        Self::Furnace
    }
}

impl FurnaceKind {
    pub const ALL: [FurnaceKind; 3] = [
        FurnaceKind::Furnace,
        FurnaceKind::Smoker,
        FurnaceKind::BlastFurnace,
    ];

    /// Nom Vanilla du bloc / block entity (`furnace`, `smoker`, `blast_furnace`).
    pub fn name(self) -> &'static str {
        match self {
            FurnaceKind::Furnace => "furnace",
            FurnaceKind::Smoker => "smoker",
            FurnaceKind::BlastFurnace => "blast_furnace",
        }
    }

    /// Identifiant Java complet (`minecraft:furnace`, …).
    pub fn java_id(self) -> &'static str {
        match self {
            FurnaceKind::Furnace => "minecraft:furnace",
            FurnaceKind::Smoker => "minecraft:smoker",
            FurnaceKind::BlastFurnace => "minecraft:blast_furnace",
        }
    }

    /// Depuis un nom court ou un identifiant Java (`minecraft:smoker` → `Smoker`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "furnace" => Some(FurnaceKind::Furnace),
            "smoker" => Some(FurnaceKind::Smoker),
            "blast_furnace" => Some(FurnaceKind::BlastFurnace),
            _ => None,
        }
    }

    /// Variante d'un id de bloc du registre (`furnace` / `smoker` /
    /// `blast_furnace`), `None` pour tout autre bloc.
    pub fn from_block(id: u16) -> Option<Self> {
        match id {
            BLOCK_FURNACE => Some(FurnaceKind::Furnace),
            BLOCK_SMOKER => Some(FurnaceKind::Smoker),
            BLOCK_BLAST_FURNACE => Some(FurnaceKind::BlastFurnace),
            _ => None,
        }
    }

    /// Indice stable de persistance (`block_entities.json`, champ
    /// `furnace_kind`).
    pub fn index(self) -> i64 {
        match self {
            FurnaceKind::Furnace => 0,
            FurnaceKind::Smoker => 1,
            FurnaceKind::BlastFurnace => 2,
        }
    }

    pub fn from_index(index: i64) -> Option<Self> {
        match index {
            0 => Some(FurnaceKind::Furnace),
            1 => Some(FurnaceKind::Smoker),
            2 => Some(FurnaceKind::BlastFurnace),
            _ => None,
        }
    }

    /// Type de recette Vanilla (`RecipeType.SMELTING` / `SMOKING` / `BLASTING`).
    pub fn cooking_kind(self) -> crate::minecraft_data::CookingKind {
        use crate::minecraft_data::CookingKind;
        match self {
            FurnaceKind::Furnace => CookingKind::Smelting,
            FurnaceKind::Smoker => CookingKind::Smoking,
            FurnaceKind::BlastFurnace => CookingKind::Blasting,
        }
    }

    /// Durée de cuisson par défaut d'une recette de cette variante
    /// (`AbstractCookingRecipe.getCookingTime` : 200 pour la fonte, 100 pour
    /// le fumage et le grillage).
    pub fn default_cook_time(self) -> i32 {
        match self {
            FurnaceKind::Furnace => BURN_TIME_STANDARD,
            FurnaceKind::Smoker | FurnaceKind::BlastFurnace => 100,
        }
    }

    /// `getBurnDuration` : `SmokerBlockEntity` / `BlastFurnaceBlockEntity`
    /// divisent la durée de carburant de base par 2.
    pub fn burn_duration(self, fuel: ItemStack) -> i32 {
        let base = burn_time(fuel);
        match self {
            FurnaceKind::Furnace => base,
            FurnaceKind::Smoker | FurnaceKind::BlastFurnace => base / 2,
        }
    }

    /// Recette de cette variante pour une entrée (`RecipeManager` avec
    /// `RecipeType` propre à la variante), `None` si la pile n'est pas
    /// cuisinable par cette variante.
    pub fn recipe(self, input: ItemStack) -> Option<SmeltRecipe> {
        if let Some(recipe) =
            crate::minecraft_data::registry().cooking_recipe(self.cooking_kind(), input)
        {
            return Some(SmeltRecipe {
                output: recipe.result.to_stack(),
                time: recipe.time as i32,
                experience_milli: (recipe.experience * 1000.0).round() as u32,
            });
        }
        // Repli documenté si le registre de recettes n'est pas chargé (les
        // tests init les données ; la table historique ne couvre que la fonte).
        if self == FurnaceKind::Furnace && !crate::minecraft_data::loaded() {
            let name = stack_name(input)?;
            let (output, count) = smelting_output(name)?;
            return Some(SmeltRecipe {
                output: output_stack(output, count)?,
                time: BURN_TIME_STANDARD,
                experience_milli: smelting_experience_milli(name),
            });
        }
        None
    }

    /// Vrai si la pile possède une recette pour cette variante
    /// (`AbstractFurnaceMenu.canSmelt`).
    pub fn can_cook(self, input: ItemStack) -> bool {
        self.recipe(input).is_some()
    }

    /// Fenêtre de conteneur correspondante (`ContainerKind::Furnace` /
    /// `Smoker` / `BlastFurnace`).
    pub fn container_kind(self) -> crate::container::ContainerKind {
        match self {
            FurnaceKind::Furnace => crate::container::ContainerKind::Furnace,
            FurnaceKind::Smoker => crate::container::ContainerKind::Smoker,
            FurnaceKind::BlastFurnace => crate::container::ContainerKind::BlastFurnace,
        }
    }

    /// Variante d'un `ContainerKind`, `None` pour les autres fenêtres.
    pub fn from_container_kind(kind: crate::container::ContainerKind) -> Option<Self> {
        use crate::container::ContainerKind;
        match kind {
            ContainerKind::Furnace => Some(FurnaceKind::Furnace),
            ContainerKind::Smoker => Some(FurnaceKind::Smoker),
            ContainerKind::BlastFurnace => Some(FurnaceKind::BlastFurnace),
            _ => None,
        }
    }
}

// ─────────────────────────── Recettes de fonte ───────────────────────────────

/// Une recette de fonte résolue : pile produite + durée en ticks
/// (`AbstractCookingRecipe.getCookingTime` = 200 pour la fonte) + expérience
/// accordée par unité (`AbstractCookingRecipe.getExperience`, en milli-points
/// pour rester entier et `Eq`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmeltRecipe {
    pub output: ItemStack,
    pub time: i32,
    /// Expérience Vanilla par unité cuite (`experience × 1000`).
    pub experience_milli: u32,
}

/// Table Vanilla de fonte : `(entrée, sortie, quantité)`.
///
/// Entrées désignées par leur nom Prismarine (bloc **ou** item) ; les bûches et
/// bois (`*_log`, `*_wood`, y compris strippés) sont traitées par motif →
/// charbon de bois (`AbstractFurnaceBlockEntity` : `RecipeType.SMELTING`).
pub const SMELTING_TABLE: &[(&str, &str, u8)] = &[
    // Minerais et matières premières → lingots / gemmes
    ("iron_ore", "iron_ingot", 1),
    ("deepslate_iron_ore", "iron_ingot", 1),
    ("raw_iron", "iron_ingot", 1),
    ("copper_ore", "copper_ingot", 1),
    ("deepslate_copper_ore", "copper_ingot", 1),
    ("raw_copper", "copper_ingot", 1),
    ("gold_ore", "gold_ingot", 1),
    ("deepslate_gold_ore", "gold_ingot", 1),
    ("nether_gold_ore", "gold_ingot", 1),
    ("raw_gold", "gold_ingot", 1),
    ("diamond_ore", "diamond", 1),
    ("deepslate_diamond_ore", "diamond", 1),
    ("emerald_ore", "emerald", 1),
    ("deepslate_emerald_ore", "emerald", 1),
    ("coal_ore", "coal", 1),
    ("deepslate_coal_ore", "coal", 1),
    ("lapis_ore", "lapis_lazuli", 1),
    ("deepslate_lapis_ore", "lapis_lazuli", 1),
    ("redstone_ore", "redstone", 1),
    ("deepslate_redstone_ore", "redstone", 1),
    ("nether_quartz_ore", "quartz", 1),
    ("ancient_debris", "netherite_scrap", 1),
    // Blocs
    ("sand", "glass", 1),
    ("red_sand", "glass", 1),
    ("stone", "smooth_stone", 1),
    ("cobblestone", "stone", 1),
    ("cobbled_deepslate", "deepslate", 1),
    ("clay", "terracotta", 1),
    ("clay_ball", "brick", 1),
    ("netherrack", "nether_brick", 1),
    ("cactus", "green_dye", 1),
    ("sea_pickle", "lime_dye", 1),
    ("wet_sponge", "sponge", 1),
    ("chorus_fruit", "popped_chorus_fruit", 1),
    // Nourriture
    ("potato", "baked_potato", 1),
    ("beef", "cooked_beef", 1),
    ("porkchop", "cooked_porkchop", 1),
    ("chicken", "cooked_chicken", 1),
    ("mutton", "cooked_mutton", 1),
    ("rabbit", "cooked_rabbit", 1),
    ("cod", "cooked_cod", 1),
    ("salmon", "cooked_salmon", 1),
    ("kelp", "dried_kelp", 1),
];

/// Nom Vanilla d'une pile : nom de bloc, ou nom d'item pour un item pur.
/// `None` si la pile est vide ou l'id inconnu.
pub fn stack_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        return crate::minecraft_data::item_name_by_id(stack.id as u32);
    }
    let name = crate::minecraft_data::block_name(stack.id);
    if name == "unknown" {
        None
    } else {
        Some(name)
    }
}

/// Résout une pile « moteur » depuis un nom Vanilla : bloc homonyme si le nom
/// est un bloc (verre, pierre lisse…), sinon item pur (`items.json`).
fn output_stack(name: &str, count: u8) -> Option<ItemStack> {
    if let Some(block) = crate::minecraft_data::id_by_name(name) {
        return Some(ItemStack::new(block, count));
    }
    let item = crate::minecraft_data::item_id_by_name(name)?;
    let item = u16::try_from(item).ok()?;
    Some(ItemStack::new_item(item, count))
}

/// Sortie de la table pour un nom d'entrée (`*_log`/`*_wood` → charbon de bois).
fn smelting_output(name: &str) -> Option<(&'static str, u8)> {
    if name.ends_with("_log") || name.ends_with("_wood") {
        return Some(("charcoal", 1));
    }
    SMELTING_TABLE
        .iter()
        .find(|(input, _, _)| *input == name)
        .map(|(_, output, count)| (*output, *count))
}

/// Expérience Vanilla d'une fonte (`AbstractCookingRecipe.getExperience`,
/// valeurs des recettes `minecraft:smelting` de 1.20.1), ×1000.
///
/// Les minerais précieux rapportent le plus (1.0), le fer/redstone/cuivre 0.7,
/// les nourritures 0.35, le verre et la plupart des blocs 0.1 ; le bois
/// (charbon de bois) 0.15 et les débris antiques 2.0.
pub fn smelting_experience_milli(name: &str) -> u32 {
    match name {
        "diamond_ore"
        | "deepslate_diamond_ore"
        | "emerald_ore"
        | "deepslate_emerald_ore"
        | "gold_ore"
        | "deepslate_gold_ore"
        | "nether_gold_ore"
        | "raw_gold" => 1000,
        "iron_ore"
        | "deepslate_iron_ore"
        | "raw_iron"
        | "copper_ore"
        | "deepslate_copper_ore"
        | "raw_copper"
        | "redstone_ore"
        | "deepslate_redstone_ore" => 700,
        "nether_quartz_ore" | "lapis_ore" | "deepslate_lapis_ore" => 200,
        "coal_ore" | "deepslate_coal_ore" => 100,
        "ancient_debris" => 2000,
        "potato" | "beef" | "porkchop" | "chicken" | "mutton" | "rabbit" | "cod" | "salmon" => 350,
        "clay" => 350,
        "clay_ball" => 300,
        "wet_sponge" => 150,
        "kelp" => 100,
        "cactus" => 1000,
        "sea_pickle" => 100,
        "chorus_fruit" => 100,
        name if name.ends_with("_log") || name.ends_with("_wood") => 150,
        _ => 100,
    }
}

/// Recette de fonte d'une entrée (`RecipeManager.getRecipeFor(SMELTING)`),
/// `None` si la pile ne fond pas.
pub fn smelt_recipe(input: ItemStack) -> Option<SmeltRecipe> {
    FurnaceKind::Furnace.recipe(input)
}

/// Vrai si la pile peut fondre (entrée du fourneau).
pub fn smeltable(stack: ItemStack) -> bool {
    smelt_recipe(stack).is_some()
}

/// Vrai si la pile possède une recette pour la variante donnée (entrée du
/// menu — `AbstractFurnaceMenu.canSmelt`).
pub fn smeltable_for(kind: FurnaceKind, stack: ItemStack) -> bool {
    kind.can_cook(stack)
}

// ─────────────────────────────── Carburants ──────────────────────────────────

/// Table Vanilla des carburants explicites (`Item.getBurnTime`, 1.20.1) :
/// charbon / charbon de bois 1600, bloc de charbon 16000, seau de lave 20000,
/// bâton 100, bâton de blaze 2400, bloc d'algues séchées 4001, bambou 50.
/// Les familles de bois sont traitées par motif ci-dessous.
const FUEL_TABLE: &[(&str, i32)] = &[
    ("coal", 1600),
    ("charcoal", 1600),
    ("coal_block", 16000),
    ("lava_bucket", 20000),
    ("blaze_rod", 2400),
    ("dried_kelp_block", 4001),
    ("stick", 100),
    ("bamboo", 50),
    ("crafting_table", 300),
    ("chest", 300),
    ("trapped_chest", 300),
    ("bookshelf", 300),
    ("barrel", 300),
    ("cartography_table", 300),
    ("fletching_table", 300),
    ("smithing_table", 300),
    ("loom", 300),
    ("lectern", 300),
    ("composter", 300),
    ("note_block", 300),
    ("jukebox", 300),
    ("beehive", 300),
    ("bee_nest", 300),
    ("daylight_detector", 300),
    ("scaffolding", 400),
    ("bowl", 200),
    ("ladder", 300),
    ("bow", 300),
    ("fishing_rod", 300),
];

/// Préfixe de bois Vanilla (`WoodenSlabBlock` & co. : seules ces familles
/// brûlent — `stone_slab`, `cobblestone_stairs`… ne sont pas des carburants).
fn is_wood_name(name: &str) -> bool {
    const WOODS: &[&str] = &[
        "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "bamboo",
        "crimson", "warped",
    ];
    WOODS.iter().any(|w| name.starts_with(w))
}

/// Durée de combustion Vanilla d'une pile (ticks), 0 si ce n'est pas un carburant.
///
/// Note moteur : les items purs sans bloc (bâton, seau de lave…) ne sont
/// présents dans l'inventaire que par la fonte ou un chemin item direct ;
/// `item_render_block` les représente sinon par un bloc visuel (bâton →
/// planches → 300 ticks, cf. `app::gameplay::item_render_block`).
pub fn burn_time(fuel: ItemStack) -> i32 {
    let Some(name) = stack_name(fuel) else {
        return 0;
    };
    if let Some((_, time)) = FUEL_TABLE.iter().find(|(n, _)| *n == name) {
        return *time;
    }
    // Familles de bois (bûches, planches, dalles/escaliers/clôtures… en bois).
    if name.ends_with("_log") || name.ends_with("_wood") {
        return 300; // bûche / bois / bois strippé
    }
    if name.ends_with("_planks") {
        return 300;
    }
    if name.ends_with("_sapling") {
        return 100;
    }
    if !is_wood_name(name) {
        return 0;
    }
    if name.ends_with("_slab") {
        return 150; // dalle en bois
    }
    if name.ends_with("_stairs")
        || name.ends_with("_fence")
        || name.ends_with("_fence_gate")
        || name.ends_with("_trapdoor")
        || name.ends_with("_pressure_plate")
        || name.ends_with("_button")
        || name.ends_with("_sign")
        || name.ends_with("_hanging_sign")
    {
        return 300;
    }
    if name.ends_with("_door") {
        return 200; // porte en bois
    }
    if name.ends_with("_boat") || name.ends_with("_raft") {
        return 1200;
    }
    0
}

/// Vrai si la pile est un carburant (slot carburant du fourneau).
pub fn is_fuel(stack: ItemStack) -> bool {
    burn_time(stack) > 0
}

/// `FurnaceFuelSlot.mayPlace` : le slot carburant n'accepte qu'un carburant —
/// ou un **seau vide** (nécessaire au cycle seau de lave → seau vide).
pub fn fuel_slot_accepts(stack: ItemStack) -> bool {
    stack.is_empty() || is_fuel(stack) || stack_name(stack) == Some("bucket")
}

/// Bloc visuel d'un item pur produit par la fonte (icône de repli et entité au
/// sol — le monde ne rend que des blocs, cf. `app::gameplay::item_render_block`).
/// Bloc homonyme quand il existe, sinon équivalent documenté ; 0 si inconnu.
pub fn visual_block(item_name: &str) -> u16 {
    let mapped = match item_name {
        "iron_ingot" => "iron_block",
        "gold_ingot" => "gold_block",
        "copper_ingot" => "copper_block",
        "netherite_scrap" => "ancient_debris",
        "diamond" => "diamond_block",
        "emerald" => "emerald_block",
        "coal" | "charcoal" => "coal_block",
        "lapis_lazuli" => "lapis_block",
        "redstone" => "redstone_block",
        "quartz" => "quartz_block",
        "brick" => "bricks",
        "nether_brick" => "nether_bricks",
        "dried_kelp" => "dried_kelp_block",
        "green_dye" => "cactus",
        "lime_dye" => "sea_pickle",
        "popped_chorus_fruit" => "purpur_block",
        // Nourriture cuite : aucune texture de bloc dédiée — repère visuel.
        "cooked_beef" | "cooked_porkchop" | "cooked_chicken" | "cooked_mutton"
        | "cooked_rabbit" | "cooked_cod" | "cooked_salmon" | "baked_potato" => "campfire",
        _ => "",
    };
    if !mapped.is_empty() {
        if let Some(id) = crate::minecraft_data::id_by_name(mapped) {
            return id;
        }
    }
    crate::app::item_render_block(item_name)
}

/// Seau vide (`Item.getCraftingRemainingItem` du seau de lave).
fn bucket_stack() -> ItemStack {
    crate::minecraft_data::item_id_by_name("bucket")
        .and_then(|i| u16::try_from(i).ok())
        .map(|i| ItemStack::new_item(i, 1))
        .unwrap_or(ItemStack::EMPTY)
}

// ────────────────────────────── État du fourneau ─────────────────────────────

/// État d'un fourneau : slots + 4 valeurs de données
/// (`AbstractFurnaceBlockEntity.DATA_LIT_TIME`, `DATA_LIT_DURATION`,
/// `DATA_COOKING_PROGRESS`, `DATA_COOKING_TOTAL_TIME`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FurnaceState {
    /// Variante du fourneau (`furnace` / `smoker` / `blast_furnace`) : choisit
    /// le type de recette, la durée de cuisson et la durée du carburant.
    pub kind: FurnaceKind,
    pub slots: [ItemStack; FURNACE_SLOTS],
    /// Ticks de combustion restants (`litTime`).
    pub lit_time: i32,
    /// Durée totale du carburant en cours (`litDuration`).
    pub lit_duration: i32,
    /// Progression de cuisson en ticks (`cookingProgress`).
    pub cooking_progress: i32,
    /// Durée de cuisson courante (`cookingTotalTime`, 200 ou 100).
    pub cooking_total_time: i32,
    /// Expérience accumulée par les cuissons terminées, en milli-points
    /// (`recipesUsed` de Vanilla, mais sommé en experience). Versée au joueur
    /// quand il retire le résultat (`FurnaceResultSlot.checkTakeAchievements`).
    pub stored_xp_milli: u32,
}

impl Default for FurnaceState {
    fn default() -> Self {
        Self {
            kind: FurnaceKind::Furnace,
            slots: [ItemStack::EMPTY; FURNACE_SLOTS],
            lit_time: 0,
            lit_duration: 0,
            cooking_progress: 0,
            // Vanilla : la première cuisson dure 200 ticks (100 pour le fumoir
            // et le haut-fourneau) ; la flèche se remplit dès le premier tick
            // (`getBurnProgress` divise par cette valeur).
            cooking_total_time: BURN_TIME_STANDARD,
            stored_xp_milli: 0,
        }
    }
}

impl FurnaceState {
    /// État vierge d'une variante (`FurnaceState::default` = fourneau).
    pub fn new(kind: FurnaceKind) -> Self {
        let mut state = Self::default();
        state.kind = kind;
        state.cooking_total_time = kind.default_cook_time();
        state
    }

    /// Change la variante en conservant l'inventaire ; réaligne la durée de
    /// cuisson si elle était encore la durée par défaut de l'ancienne variante.
    pub fn set_kind(&mut self, kind: FurnaceKind) {
        if self.kind == kind {
            return;
        }
        let old_default = self.kind.default_cook_time();
        self.kind = kind;
        if self.cooking_total_time == 0 || self.cooking_total_time == old_default {
            self.cooking_total_time = kind.default_cook_time();
        }
        if self.cooking_progress > self.cooking_total_time {
            self.cooking_progress = self.cooking_total_time;
        }
    }

    /// Le fourneau brûle-t-il (`isLit`) ?
    pub fn is_lit(&self) -> bool {
        self.lit_time > 0
    }

    /// Expérience en attente, en points (`stored_xp_milli / 1000`).
    pub fn stored_xp(&self) -> f32 {
        self.stored_xp_milli as f32 / 1000.0
    }

    /// Verse l'expérience accumulée (`FurnaceResultSlot.checkTakeAchievements`
    /// → `awardUsedRecipesAndPopExperience`) : arrondit au point entier le plus
    /// proche et remet le compteur à zéro. `0` s'il n'y a rien à donner.
    pub fn take_stored_xp(&mut self) -> i32 {
        let points = ((self.stored_xp_milli as u64 + 500) / 1000) as i32;
        self.stored_xp_milli = 0;
        points
    }

    /// Progression de la flamme 0..=13 (`AbstractFurnaceMenu.getLitProgress`).
    pub fn lit_progress(&self) -> i32 {
        let duration = if self.lit_duration == 0 {
            BURN_TIME_STANDARD
        } else {
            self.lit_duration
        };
        (self.lit_time * 13 / duration).clamp(0, 13)
    }

    /// Progression de la flèche 0..=24 (`getBurnProgress`).
    pub fn burn_progress(&self) -> i32 {
        if self.cooking_total_time != 0 && self.cooking_progress != 0 {
            (self.cooking_progress * 24 / self.cooking_total_time).clamp(0, 24)
        } else {
            0
        }
    }

    /// `AbstractFurnaceBlockEntity.canBurn` : recette valide pour l'entrée et
    /// le slot de résultat (vide, même pile, ou place pour la sortie).
    fn can_burn(&self, recipe: Option<SmeltRecipe>) -> bool {
        let Some(recipe) = recipe else { return false };
        if self.slots[SLOT_INPUT].is_empty() {
            return false;
        }
        let out = self.slots[SLOT_RESULT];
        if out.is_empty() {
            return true;
        }
        if !out.same_kind(recipe.output) {
            return false;
        }
        out.count as u32 + recipe.output.count as u32 <= MAX_STACK as u32
    }

    /// Consomme un carburant (`FurnaceFuelSlot` : seau de lave → seau vide).
    fn consume_fuel(&mut self) {
        let remainder = if stack_name(self.slots[SLOT_FUEL]) == Some("lava_bucket") {
            bucket_stack()
        } else {
            ItemStack::EMPTY
        };
        let fuel = &mut self.slots[SLOT_FUEL];
        fuel.count -= 1;
        if fuel.count == 0 {
            *fuel = remainder;
        }
    }

    /// `AbstractFurnaceBlockEntity.burn` : produit la sortie et consomme l'entrée.
    fn burn(&mut self, recipe: Option<SmeltRecipe>) {
        let Some(recipe) = recipe else { return };
        if !self.can_burn(Some(recipe)) {
            return;
        }
        let out = &mut self.slots[SLOT_RESULT];
        if out.is_empty() {
            *out = recipe.output;
        } else {
            out.count = (out.count as u32 + recipe.output.count as u32).min(MAX_STACK as u32) as u8;
        }
        let input = &mut self.slots[SLOT_INPUT];
        input.count -= 1;
        if input.count == 0 {
            *input = ItemStack::EMPTY;
        }
        self.stored_xp_milli = self.stored_xp_milli.saturating_add(recipe.experience_milli);
    }

    /// Un tick de cuisson — traduction de `serverTick` (20 Hz).
    pub fn tick(&mut self) {
        if self.is_lit() {
            self.lit_time -= 1;
        }

        let has_input = !self.slots[SLOT_INPUT].is_empty();
        let has_fuel = !self.slots[SLOT_FUEL].is_empty();

        if self.is_lit() || (has_fuel && has_input) {
            let recipe = if has_input {
                self.kind.recipe(self.slots[SLOT_INPUT])
            } else {
                None
            };

            // Allumage : premier tick de combustion. Le fumoir et le
            // haut-fourneau divisent la durée du carburant par deux.
            if !self.is_lit() && self.can_burn(recipe) {
                let burn = self.kind.burn_duration(self.slots[SLOT_FUEL]);
                self.lit_time = burn;
                self.lit_duration = burn;
                if self.is_lit() {
                    self.consume_fuel();
                }
            }

            if self.is_lit() && self.can_burn(recipe) {
                if self.cooking_progress == 0 {
                    self.cooking_total_time =
                        recipe.map(|r| r.time).unwrap_or(BURN_TIME_STANDARD);
                }
                self.cooking_progress += 1;
                if self.cooking_progress == self.cooking_total_time {
                    self.cooking_progress = 0;
                    self.cooking_total_time = recipe.map(|r| r.time).unwrap_or(BURN_TIME_STANDARD);
                    self.burn(recipe);
                }
            } else {
                self.cooking_progress = 0;
            }
        } else if !self.is_lit() && self.cooking_progress > 0 {
            // Refroidissement (`BURN_COOL_SPEED` par tick).
            self.cooking_progress = (self.cooking_progress - BURN_COOL_SPEED).max(0);
        }
    }
}

// ──────────────────── Registre des fourneaux (par position) ──────────────────
//
// Le fourneau est **intégré** au registre générique des block entities
// (`crate::world::block_entity`) : une seule table par position, un seul tick
// (`App::tick_block_entities_frame`). Ces fonctions gardent l'API historique
// de `container::furnace` et ne manipulent que les entrées de type `Furnace`.

use crate::world::block_entity::{self, BlockEntity, BlockEntityKind};

/// Vrai si l'id de bloc est un fourneau, un fumoir ou un haut-fourneau
/// (`furnace` / `smoker` / `blast_furnace`) : tous trois portent un
/// `AbstractFurnaceBlockEntity` et partagent slots, carburant et tick.
pub fn is_furnace_block(id: u16) -> bool {
    FurnaceKind::from_block(id).is_some()
}

/// Variante de fourneau d'un id de bloc (`None` si ce n'est pas un fourneau).
pub fn block_kind(id: u16) -> Option<FurnaceKind> {
    FurnaceKind::from_block(id)
}

// ─────────────── Report de l'état `lit` sur le bloc (lumière/rendu) ──────────

/// Écrit `lit` sur l'état du bloc fourneau/fumoir/haut-fourneau à `pos`
/// (`AbstractFurnaceBlockEntity.serverTick` : `setValue(LIT, isLit())` via
/// `Level.setBlock(..., 3)`). `World::set_state_world` met à jour la lumière
/// (émission 13) et marque la section à re-mailler. Retourne `true` si l'état
/// a changé.
pub fn update_lit_state(world: &mut World, pos: (i32, i32, i32), lit: bool) -> bool {
    let current = world.get_state_world(pos.0, pos.1, pos.2);
    if FurnaceKind::from_block(block_of_state(current)).is_none() {
        return false;
    }
    let want = if lit { "true" } else { "false" };
    if property(current, "lit") == Some(want) {
        return false;
    }
    let Some(next) = state_with_over(current, &[("lit", want)]) else {
        return false;
    };
    world.set_state_world(pos.0, pos.1, pos.2, next);
    true
}

/// Réaligne la variante (`kind`) d'après le bloc du monde et la propriété
/// `lit` de tous les fourneaux enregistrés, ainsi que d'un éventuel fourneau
/// **ouvert** (dont l'état vit dans son menu et non dans le registre). À
/// appeler après le tick des block entities ; les sections salies sont ensuite
/// demandées au maillage par le budget de la frame.
pub fn sync_block_states(world: &mut World, open: &mut Option<((i32, i32, i32), FurnaceState)>) {
    for pos in registered_positions() {
        let current = world.get_state_world(pos.0, pos.1, pos.2);
        let Some(block_kind) = FurnaceKind::from_block(block_of_state(current)) else {
            continue;
        };
        let mut lit = false;
        block_entity::with_entity_mut(pos, |be| {
            if let BlockEntity::Furnace(state) = be {
                if state.kind != block_kind {
                    state.set_kind(block_kind);
                }
                lit = state.is_lit();
            }
        });
        update_lit_state(world, pos, lit);
    }
    if let Some((pos, state)) = open.as_mut() {
        let current = world.get_state_world(pos.0, pos.1, pos.2);
        if let Some(block_kind) = FurnaceKind::from_block(block_of_state(current)) {
            if state.kind != block_kind {
                state.set_kind(block_kind);
            }
            update_lit_state(world, *pos, state.is_lit());
        }
    }
}

/// Reprend l'état sauvegardé d'une position (défaut si absent).
pub fn take_state(pos: (i32, i32, i32)) -> FurnaceState {
    match block_entity::take(pos) {
        Some(BlockEntity::Furnace(f)) => f,
        // Une autre entité occupait la position (ne devrait pas arriver) :
        // on la remet en place sans la perdre.
        Some(other) => {
            block_entity::store(pos, other);
            FurnaceState::default()
        }
        None => FurnaceState::default(),
    }
}

/// Sauvegarde l'état d'un fourneau fermé à sa position.
pub fn store_state(pos: (i32, i32, i32), state: FurnaceState) {
    block_entity::store(pos, BlockEntity::Furnace(state));
}

/// Oublie un fourneau (bloc cassé / chunk déchargé) — retourne true s'il
/// existait. Une entité d'un autre type à la même position n'est pas retirée.
pub fn forget(pos: (i32, i32, i32)) -> bool {
    if is_registered(pos) {
        block_entity::forget(pos)
    } else {
        false
    }
}

/// Vrai si un **fourneau** est sauvegardé à cette position.
pub fn is_registered(pos: (i32, i32, i32)) -> bool {
    block_entity::kind_at(pos) == Some(BlockEntityKind::Furnace)
}

/// Positions des fourneaux sauvegardés (nettoyage par la boucle de jeu).
pub fn registered_positions() -> Vec<(i32, i32, i32)> {
    block_entity::positions_of(BlockEntityKind::Furnace)
}

/// Nombre de fourneaux sauvegardés (tests).
pub fn registered_count() -> usize {
    registered_positions().len()
}

/// Retire tous les fourneaux sauvegardés (tests) — les autres block entities
/// sont conservés.
pub fn clear_registry() {
    block_entity::forget_kind(BlockEntityKind::Furnace);
}

/// Un tick pour tous les fourneaux sauvegardés (ceux qui ne sont pas ouverts).
/// Préférer [`crate::world::block_entity::tick_all`], qui ticke **tous** les
/// block entities (coffres, hoppers, fourneaux) en un seul passage.
pub fn tick_all() {
    block_entity::tick_kind(BlockEntityKind::Furnace);
}

/// Voir [`crate::world::block_entity::advance_clock`] : l'horloge 20 Hz est
/// partagée par tous les block entities (un seul accumulateur).
pub fn advance_clock(dt: f32) -> i32 {
    block_entity::advance_clock(dt)
}

/// Voir [`crate::world::block_entity::reset_clock`].
pub fn reset_clock() {
    block_entity::reset_clock();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_COAL_ORE, BLOCK_DIAMOND_ORE, BLOCK_IRON_ORE, BLOCK_OAK_LOG, BLOCK_OAK_PLANKS,
        BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS, BLOCK_SAND,
    };

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn input(stack: ItemStack, fuel: ItemStack) -> FurnaceState {
        let mut f = FurnaceState::default();
        f.slots[SLOT_INPUT] = stack;
        f.slots[SLOT_FUEL] = fuel;
        f
    }

    fn pure_item(name: &str, count: u8) -> ItemStack {
        let id = crate::minecraft_data::item_id_u16(name)
            .unwrap_or_else(|| panic!("item {name}"));
        ItemStack::new_item(id, count)
    }

    #[test]
    fn smelting_table_resolves_vanilla_outputs() {
        data();
        // fer → lingot (item pur : id `items.json`, drapeau `item`)
        let iron = smelt_recipe(ItemStack::new(BLOCK_IRON_ORE, 1)).expect("iron_ore fond");
        assert_eq!(
            iron.output.id,
            crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16
        );
        assert!(iron.output.item, "un lingot est un item pur");
        assert_eq!(iron.time, 200);
        // sable → verre (bloc homonyme)
        let glass = smelt_recipe(ItemStack::new(BLOCK_SAND, 1)).expect("sable fond");
        assert_eq!(
            glass.output.id,
            crate::minecraft_data::id_by_name("glass").unwrap()
        );
        assert!(!glass.output.item);
        // diamant : minerai → diamant
        let diamond = smelt_recipe(ItemStack::new(BLOCK_DIAMOND_ORE, 1)).expect("diamond_ore fond");
        assert_eq!(
            diamond.output.id,
            crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16
        );
        // pierre → pierre lisse
        let smooth =
            smelt_recipe(ItemStack::new(crate::world::chunk::BLOCK_STONE, 1)).expect("stone fond");
        assert_eq!(
            smooth.output.id,
            crate::minecraft_data::id_by_name("smooth_stone").unwrap()
        );
        // bûche → charbon de bois (item pur)
        let charcoal = smelt_recipe(ItemStack::new(BLOCK_OAK_LOG, 1)).expect("bûche fond");
        assert_eq!(
            charcoal.output.id,
            crate::minecraft_data::item_id_by_name("charcoal").unwrap() as u16
        );
        assert!(charcoal.output.item);
        // rien pour la terre
        assert!(smelt_recipe(ItemStack::new(crate::world::chunk::BLOCK_DIRT, 1)).is_none());
    }

    #[test]
    fn burn_times_match_vanilla() {
        data();
        let coal = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("coal").unwrap() as u16,
            1,
        );
        let charcoal = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("charcoal").unwrap() as u16,
            1,
        );
        let coal_block =
            ItemStack::new(crate::minecraft_data::id_by_name("coal_block").unwrap(), 1);
        let stick = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("stick").unwrap() as u16,
            1,
        );
        let lava = ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("lava_bucket").unwrap() as u16,
            1,
        );
        assert_eq!(burn_time(coal), 1600);
        assert_eq!(burn_time(charcoal), 1600);
        assert_eq!(burn_time(coal_block), 16000);
        assert_eq!(burn_time(stick), 100);
        assert_eq!(burn_time(lava), 20000);
        assert_eq!(burn_time(ItemStack::new(BLOCK_OAK_LOG, 1)), 300);
        assert_eq!(burn_time(ItemStack::new(BLOCK_OAK_PLANKS, 1)), 300);
        assert_eq!(burn_time(ItemStack::new(BLOCK_OAK_SLAB, 1)), 150);
        assert_eq!(burn_time(ItemStack::new(BLOCK_OAK_STAIRS, 1)), 300);
        // Familles non ligneuses : pas des carburants.
        assert_eq!(
            burn_time(ItemStack::new(
                crate::minecraft_data::id_by_name("stone_slab").unwrap(),
                1
            )),
            0
        );
        assert_eq!(
            burn_time(ItemStack::new(
                crate::minecraft_data::id_by_name("cobblestone_stairs").unwrap(),
                1
            )),
            0
        );
        assert_eq!(
            burn_time(ItemStack::new(
                crate::minecraft_data::id_by_name("stone_button").unwrap(),
                1
            )),
            0
        );
        assert_eq!(
            burn_time(ItemStack::new(BLOCK_COAL_ORE, 1)),
            0,
            "le minerai n'est pas un carburant"
        );
        assert!(is_fuel(ItemStack::new(BLOCK_OAK_PLANKS, 1)));
    }

    #[test]
    fn cooks_200_ticks_then_produces_result_and_consumes_fuel() {
        data();
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let mut f = input(
            ItemStack::new(BLOCK_IRON_ORE, 1),
            ItemStack::new(coal_block, 2),
        );

        // Allumage au premier tick (le carburant est consommé immédiatement).
        f.tick();
        assert!(f.is_lit());
        assert_eq!(f.lit_time, 16000);
        assert_eq!(f.lit_duration, 16000);
        assert_eq!(f.slots[SLOT_FUEL].count, 1);
        assert_eq!(f.slots[SLOT_RESULT], ItemStack::EMPTY);
        assert_eq!(f.burn_progress(), 0);

        // 198 ticks plus tard : 199 ticks de cuisson au total, toujours rien
        // (la cuisson est terminée au 200e tick).
        for _ in 0..198 {
            f.tick();
        }
        assert_eq!(f.cooking_progress, 199);
        assert_eq!(f.slots[SLOT_RESULT], ItemStack::EMPTY);

        // 200e tick : le lingot apparaît, l'entrée est consommée.
        f.tick();
        let ingot = crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16;
        assert_eq!(f.slots[SLOT_RESULT].id, ingot);
        assert!(f.slots[SLOT_RESULT].item);
        assert_eq!(f.slots[SLOT_RESULT].count, 1);
        assert!(f.slots[SLOT_INPUT].is_empty());
        assert_eq!(f.cooking_progress, 0);
        // Le carburant restant n'a pas été touché par la cuisson.
        assert_eq!(f.slots[SLOT_FUEL].count, 1);
    }

    #[test]
    fn stack_results_up_to_max_stack() {
        data();
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let mut f = input(
            ItemStack::new(BLOCK_SAND, 64),
            ItemStack::new(coal_block, 1),
        );
        f.slots[SLOT_RESULT] =
            ItemStack::new(crate::minecraft_data::id_by_name("glass").unwrap(), 63);
        // Une seule cuisson possible : 63 + 1 = 64.
        f.tick();
        assert_eq!(f.cooking_total_time, 200);
        for _ in 0..200 {
            f.tick();
        }
        assert_eq!(f.slots[SLOT_RESULT].count, 64);
        // Résultat plein : la cuisson s'arrête (canBurn faux), la flamme continue.
        f.slots[SLOT_INPUT] = ItemStack::new(BLOCK_SAND, 1);
        let progress_before = f.cooking_progress;
        for _ in 0..10 {
            f.tick();
        }
        assert_eq!(
            f.cooking_progress, progress_before,
            "résultat plein → pas de cuisson"
        );
    }

    #[test]
    fn extinguishes_when_fuel_runs_out_and_progress_cools_down() {
        data();
        let mut f = input(ItemStack::new(BLOCK_IRON_ORE, 1), ItemStack::EMPTY);
        // Pas de carburant : jamais allumé.
        for _ in 0..10 {
            f.tick();
        }
        assert!(!f.is_lit());
        assert_eq!(f.cooking_progress, 0);

        // Allume avec un bâton (100 ticks), puis épuise le carburant.
        let stick = crate::minecraft_data::item_id_by_name("stick").unwrap() as u16;
        f.slots[SLOT_FUEL] = ItemStack::new_item(stick, 1);
        f.tick();
        assert!(f.is_lit());
        assert_eq!(f.lit_duration, 100);
        for _ in 0..100 {
            f.tick();
        }
        assert!(!f.is_lit(), "le carburant est épuisé");
        assert!(f.slots[SLOT_FUEL].is_empty());
        // Progression entamée puis refroidissement de 2/tick.
        let progress = f.cooking_progress;
        assert!(progress > 0);
        f.tick();
        assert_eq!(f.cooking_progress, progress - BURN_COOL_SPEED);
        for _ in 0..200 {
            f.tick();
        }
        assert_eq!(f.cooking_progress, 0);
        assert_eq!(f.slots[SLOT_RESULT], ItemStack::EMPTY);
    }

    /// Expérience Vanilla : accumulée à chaque cuisson puis versée d'un bloc
    /// quand le résultat est retiré (`awardUsedRecipesAndPopExperience`).
    #[test]
    fn smelting_accumulates_then_awards_experience() {
        data();
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let mut f = input(
            ItemStack::new(BLOCK_IRON_ORE, 2),
            ItemStack::new(coal_block, 1),
        );
        for _ in 0..=BURN_TIME_STANDARD {
            f.tick();
        }
        assert_eq!(f.stored_xp_milli, 700, "fer : 0.7 XP");
        assert!((f.stored_xp() - 0.7).abs() < 1e-6);
        // Deuxième cuisson : l'expérience s'ajoute (0.7 + 0.7).
        for _ in 0..BURN_TIME_STANDARD {
            f.tick();
        }
        assert_eq!(f.stored_xp_milli, 1400);
        assert_eq!(f.take_stored_xp(), 1, "arrondi au point le plus proche");
        assert_eq!(f.stored_xp_milli, 0, "compteur remis à zéro");

        // Verre : 0.1 XP ; diamant : 1.0 ; bûche (charbon de bois) : 0.15.
        assert_eq!(
            smelt_recipe(ItemStack::new(BLOCK_SAND, 1))
                .unwrap()
                .experience_milli,
            100
        );
        assert_eq!(
            smelt_recipe(ItemStack::new(BLOCK_DIAMOND_ORE, 1))
                .unwrap()
                .experience_milli,
            1000
        );
        assert_eq!(
            smelt_recipe(ItemStack::new(BLOCK_OAK_LOG, 1))
                .unwrap()
                .experience_milli,
            150
        );
    }

    #[test]
    fn lava_bucket_leaves_an_empty_bucket() {
        data();
        let lava = crate::minecraft_data::item_id_by_name("lava_bucket").unwrap() as u16;
        let mut f = input(
            ItemStack::new(BLOCK_IRON_ORE, 1),
            ItemStack::new_item(lava, 1),
        );
        f.tick();
        let bucket = crate::minecraft_data::item_id_by_name("bucket").unwrap() as u16;
        assert_eq!(f.slots[SLOT_FUEL].id, bucket);
        assert!(f.slots[SLOT_FUEL].item);
        assert_eq!(f.lit_duration, 20000);
    }

    /// Bloc visuel de repli des items purs (entité au sol / icône sans jar).
    #[test]
    fn visual_block_maps_pure_items() {
        data();
        assert_eq!(
            visual_block("iron_ingot"),
            crate::minecraft_data::id_by_name("iron_block").unwrap()
        );
        assert_eq!(
            visual_block("gold_ingot"),
            crate::minecraft_data::id_by_name("gold_block").unwrap()
        );
        assert_eq!(
            visual_block("charcoal"),
            crate::minecraft_data::id_by_name("coal_block").unwrap()
        );
        assert_eq!(
            visual_block("diamond"),
            crate::minecraft_data::id_by_name("diamond_block").unwrap()
        );
        assert_eq!(
            visual_block("baked_potato"),
            crate::minecraft_data::id_by_name("campfire").unwrap()
        );
    }

    /// Les trois variantes sont reconnues comme blocs à block entity de
    /// fourneau et mappées sur leur `ContainerKind` / type de recette.
    #[test]
    fn variantes_de_fourneau_blocs_et_fenetres() {
        data();
        use crate::container::ContainerKind;
        use crate::minecraft_data::CookingKind;
        use crate::world::chunk::{BLOCK_BLAST_FURNACE, BLOCK_SMOKER};
        for (block, kind, container, cooking, time) in [
            (
                BLOCK_FURNACE,
                FurnaceKind::Furnace,
                ContainerKind::Furnace,
                CookingKind::Smelting,
                200,
            ),
            (
                BLOCK_SMOKER,
                FurnaceKind::Smoker,
                ContainerKind::Smoker,
                CookingKind::Smoking,
                100,
            ),
            (
                BLOCK_BLAST_FURNACE,
                FurnaceKind::BlastFurnace,
                ContainerKind::BlastFurnace,
                CookingKind::Blasting,
                100,
            ),
        ] {
            assert!(is_furnace_block(block));
            assert_eq!(block_kind(block), Some(kind));
            assert_eq!(kind.container_kind(), container);
            assert_eq!(container.furnace_kind(), Some(kind));
            assert_eq!(kind.cooking_kind(), cooking);
            assert_eq!(kind.default_cook_time(), time);
            assert_eq!(FurnaceKind::from_name(kind.name()), Some(kind));
            assert_eq!(FurnaceKind::from_name(kind.java_id()), Some(kind));
            assert_eq!(FurnaceKind::from_index(kind.index()), Some(kind));
        }
        assert!(!is_furnace_block(crate::world::chunk::BLOCK_STONE));
        assert!(!is_furnace_block(crate::world::chunk::BLOCK_SAND));
    }

    /// Fumoir : recette `smoking` (bœuf cru → steak cuit, 0.35 XP) en 100
    /// ticks, carburant consumé deux fois plus vite, et aucune recette
    /// `smelting`/`blasting` (minerai de fer refusé).
    #[test]
    fn smoker_cooks_smoking_recipe_in_100_ticks() {
        data();
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let mut f = input(
            pure_item("beef", 1),
            ItemStack::new(coal_block, 2),
        );
        f.kind = FurnaceKind::Smoker;
        f.cooking_total_time = f.kind.default_cook_time();

        // Allumage au premier tick : durée du carburant divisée par 2.
        f.tick();
        assert!(f.is_lit());
        assert_eq!(f.lit_time, 8000, "coal_block 16000 / 2");
        assert_eq!(f.lit_duration, 8000);
        assert_eq!(f.slots[SLOT_FUEL].count, 1);
        assert_eq!(f.cooking_total_time, 100);
        assert_eq!(f.cooking_progress, 1);
        assert_eq!(f.slots[SLOT_RESULT], ItemStack::EMPTY);

        // 98 ticks plus tard : 99 de progression, toujours rien.
        for _ in 0..98 {
            f.tick();
        }
        assert_eq!(f.cooking_progress, 99);
        assert_eq!(f.slots[SLOT_RESULT], ItemStack::EMPTY);

        // 100e tick : steak cuit, entrée consommée, 0.35 XP.
        f.tick();
        let cooked = crate::minecraft_data::item_id_u16("cooked_beef").unwrap();
        assert_eq!(f.slots[SLOT_RESULT].id, cooked);
        assert!(f.slots[SLOT_RESULT].item);
        assert_eq!(f.slots[SLOT_RESULT].count, 1);
        assert!(f.slots[SLOT_INPUT].is_empty());
        assert_eq!(f.stored_xp_milli, 350);
        assert_eq!(f.cooking_progress, 0);

        // Le fumoir ne cuit pas une recette de fonte/grillage.
        let mut wrong = input(
            ItemStack::new(BLOCK_IRON_ORE, 1),
            ItemStack::new(coal_block, 1),
        );
        wrong.kind = FurnaceKind::Smoker;
        wrong.cooking_total_time = wrong.kind.default_cook_time();
        wrong.tick();
        assert!(!wrong.is_lit(), "aucune recette smoking pour le minerai de fer");
        for _ in 0..110 {
            wrong.tick();
        }
        assert!(wrong.slots[SLOT_RESULT].is_empty());
        assert_eq!(wrong.cooking_progress, 0);
    }

    /// Haut-fourneau : recette `blasting` (minerai de fer → lingot, 0.7 XP)
    /// en 100 ticks, carburant /2, et pas de recette `smoking`/`smelting`.
    #[test]
    fn blast_furnace_cooks_blasting_recipe_in_100_ticks() {
        data();
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let mut f = FurnaceState::new(FurnaceKind::BlastFurnace);
        f.slots[SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        f.slots[SLOT_FUEL] = ItemStack::new(coal_block, 1);
        assert_eq!(f.cooking_total_time, 100);

        f.tick();
        assert!(f.is_lit());
        assert_eq!(f.lit_duration, 8000);
        assert_eq!(f.cooking_progress, 1);
        for _ in 0..98 {
            f.tick();
        }
        assert_eq!(f.cooking_progress, 99);
        assert_eq!(f.slots[SLOT_RESULT], ItemStack::EMPTY);
        f.tick();
        let ingot = crate::minecraft_data::item_id_u16("iron_ingot").unwrap();
        assert_eq!(f.slots[SLOT_RESULT].id, ingot);
        assert_eq!(f.slots[SLOT_RESULT].count, 1);
        assert!(f.slots[SLOT_INPUT].is_empty());
        assert_eq!(f.stored_xp_milli, 700);

        // Bœuf cru : pas de recette blasting → jamais allumé.
        let mut wrong = FurnaceState::new(FurnaceKind::BlastFurnace);
        wrong.slots[SLOT_INPUT] = pure_item("beef", 1);
        wrong.slots[SLOT_FUEL] = ItemStack::new(coal_block, 1);
        wrong.tick();
        assert!(!wrong.is_lit());
        for _ in 0..110 {
            wrong.tick();
        }
        assert!(wrong.slots[SLOT_RESULT].is_empty());
    }

    /// `sync_block_states` reporte `lit=true/false` sur le bloc (lumière 13,
    /// section salie donc remaillée) et réaligne la variante sur le bloc.
    #[test]
    fn sync_block_states_updates_lit_light_and_kind() {
        data();
        let _guard = crate::world::block_entity::test_lock();
        use crate::world::block::property;
        use crate::world::chunk::{BLOCK_BLAST_FURNACE, BLOCK_SMOKER};
        let mut world = crate::world::world::World::with_seed(77);
        let (cx, cz) = (90, 90);
        world.get_or_create_chunk(cx, cz);
        let pos = (cx * 16 + 4, 64, cz * 16 + 4);
        world.set_block_world(pos.0, pos.1, pos.2, BLOCK_SMOKER);
        world.flush_light();
        assert_eq!(
            crate::world::chunk::light::state_light_emission(world.get_state_world(pos.0, pos.1, pos.2)),
            0
        );

        // État enregistré avec une variante erronée (ancienne sauvegarde) :
        // le bloc smoker fait foi et `lit_time > 0` allume le bloc.
        let mut state = FurnaceState::new(FurnaceKind::Furnace);
        state.lit_time = 50;
        state.lit_duration = 1600;
        store_state(pos, state);
        world.dirty_sections.clear();
        let mut open = None;
        sync_block_states(&mut world, &mut open);
        let block_state = world.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(property(block_state, "lit"), Some("true"));
        assert_eq!(
            crate::world::chunk::light::state_light_emission(block_state),
            13
        );
        assert_eq!(
            crate::world::chunk::light::block_light_of(world.get_light_world(pos.0, pos.1, pos.2)),
            13
        );
        assert!(
            !world.dirty_sections.is_empty(),
            "section salie pour le remaillage du modèle furnace_on"
        );
        match crate::world::block_entity::get(pos) {
            Some(BlockEntity::Furnace(f)) => {
                assert_eq!(f.kind, FurnaceKind::Smoker, "variante réalignée");
                assert_eq!(f.cooking_total_time, 100);
            }
            other => panic!("fourneau attendu, obtenu {other:?}"),
        }

        // Extinction : `lit_time = 0` → `lit=false` et lumière 0.
        if let Some(BlockEntity::Furnace(f)) = crate::world::block_entity::take(pos) {
            let mut f = f;
            f.lit_time = 0;
            store_state(pos, f);
        }
        sync_block_states(&mut world, &mut open);
        let off = world.get_state_world(pos.0, pos.1, pos.2);
        assert_eq!(property(off, "lit"), Some("false"));
        assert_eq!(crate::world::chunk::light::state_light_emission(off), 0);
        assert_eq!(
            crate::world::chunk::light::block_light_of(world.get_light_world(pos.0, pos.1, pos.2)),
            0
        );

        // État ouvert (hors registre) : pris en compte pour la variante et lit.
        let pos2 = (cx * 16 + 6, 64, cz * 16 + 4);
        world.set_block_world(pos2.0, pos2.1, pos2.2, BLOCK_BLAST_FURNACE);
        let mut open_state = FurnaceState::new(FurnaceKind::Smoker);
        open_state.lit_time = 10;
        let mut open = Some((pos2, open_state));
        sync_block_states(&mut world, &mut open);
        let open_after = open.expect("état ouvert conservé").1;
        assert_eq!(open_after.kind, FurnaceKind::BlastFurnace);
        assert_eq!(
            property(world.get_state_world(pos2.0, pos2.1, pos2.2), "lit"),
            Some("true")
        );
        forget(pos);
    }

    #[test]
    fn registry_round_trip() {
        // Position unique au test : le registre est global (les tests tournent
        // en parallèle), on ne teste que des aller-retours déterministes.
        let pos = (10, 64, -3);
        let mut state = FurnaceState::default();
        state.lit_time = 42;
        store_state(pos, state);
        assert!(is_registered(pos));
        assert_eq!(take_state(pos).lit_time, 42);
        assert!(!is_registered(pos), "take_state retire l'entrée");
        assert_eq!(take_state(pos).lit_time, 0, "défaut si absent");
        store_state(pos, state);
        assert!(forget(pos));
        assert!(!forget(pos));
        assert!(!is_registered(pos));
    }
}
