// container/recipe_book.rs - Livre de recettes (Minecraft Java 1.20.1).
//
// Portage de :
//   · `ServerRecipeBook` : ensemble `known` des recettes débloquées, alimenté
//     à l'**obtention d'un ingrédient** (`note_stack`/`note_item`) ;
//   · `ClientRecipeBook` + `RecipeCollection` : regroupement des recettes
//     débloquées par (onglet, résultat) et calcul `isCraftable` /
//     `hasAllIngredients` (`StackedContents.canCraft`) ;
//   · `RecipeBookComponent` / `RecipeBookPage` / `RecipeButton` /
//     `RecipeBookTabButton` : géométrie Vanilla exacte (147×166, grille 4×5 de
//     boutons 25×25, onglets 35×27 à `-30`, pagination à `+137`, recherche
//     `EditBox`, filtre « fabricable ») ;
//   · `GhostRecipe` / `ServerPlaceRecipe.recipeClicked` : placement en
//     **fantôme** (non consommé) puis craft répété (shift-clic).
//
// État **par joueur** : ce moteur n'a qu'un joueur local ; l'état vit dans un
// `thread_local` (le jeu est mono-thread côté `App`) et se réinitialise via
// [`reset_session`], appelé au chargement d'un monde (`app::session`). Le
// livre est persisté pour un monde natif dans `progress.json` (recettes
// connues = `ServerRecipeBook.known`, réglages d'ouverture/onglet/page/filtre
// des 6 types + recherche) via [`to_saved`] / [`load_saved`] ; au premier
// accès d'un monde sans sidecar, les recettes des items **déjà présents dans
// l'inventaire** sont débloquées (`seed_from_inventory`), ce qui reproduit
// « le joueur a obtenu ces items avant ».
//
// Références Vanilla : `RecipeBookComponent.IMAGE_WIDTH/HEIGHT`,
// `RecipeBookPage.init` (boutons, flèches), `RecipeBookTabButton`,
// `RecipeButton.renderWidget` (sprites craftable/uncraftable/many/hover),
// `RecipeGridAligner.alignRecipeToGrid` (centrage des formes), `Ingredient`.

use std::cell::RefCell;
use std::collections::HashSet;

use super::{ContainerKind, SlotRef};
use crate::inventory::{Inventory, ItemStack, HOTBAR_SIZE, INVENTORY_MAIN_SIZE};
use crate::minecraft_data::{
    self, CookingKind, CraftResult, Ingredient, RecipeCategory, RecipeRef,
};

// ────────────────────────────── Constantes Vanilla ───────────────────────────

/// `RecipeBookComponent.IMAGE_WIDTH`.
pub const IMAGE_WIDTH: f32 = 147.0;
/// `RecipeBookComponent.IMAGE_HEIGHT`.
pub const IMAGE_HEIGHT: f32 = 166.0;
/// `RecipeBookComponent.OFFSET_X_POSITION` : xOffset du livre ouvert (large).
pub const OFFSET_X_POSITION: f32 = 86.0;
/// Décalage du conteneur quand le livre est ouvert : `177 - (200 - 176) / 2`
/// (`updateScreenPosition` : `177 + (width - imageWidth - 200) / 2` contre
/// `(width - imageWidth) / 2` fermé).
pub const CONTAINER_SHIFT: f32 = 77.0;
/// `InventoryScreen.widthTooNarrow` : largeur GUI < 379 (livre centré, pas de
/// décalage du conteneur).
pub const NARROW_WIDTH: f32 = 379.0;
/// `RecipeBookPage.ITEMS_PER_PAGE` : 4 rangées × 5 colonnes.
pub const ITEMS_PER_PAGE: usize = 20;
pub const GRID_COLS: usize = 5;
pub const GRID_ROWS: usize = 4;
/// `RecipeButton.BACKGROUND_SIZE` (bouton 25×25, pas 25 px exactement).
pub const SLOT_SIZE: f32 = 25.0;
/// Bouton « livre » du conteneur (`ImageButton` 20×18, sprite `recipe_button`).
pub const BOOK_BUTTON_SIZE: f32 = 20.0;
/// Hauteur du bouton (le sprite `recipe_button.png` fait 20×18).
pub const BOOK_BUTTON_HEIGHT: f32 = 18.0;
/// Décalage `v` du sprite survolé (`ImageButton` : `yDiffTex = 19`).
pub const BOOK_BUTTON_HOVER_V: f32 = 19.0;
/// `RecipeBookTabButton` : 35×27, collé à `-30` du panneau, pas vertical 27.
pub const TAB_WIDTH: f32 = 35.0;
pub const TAB_HEIGHT: f32 = 27.0;
pub const TAB_SPACING: f32 = 27.0;
pub const TAB_OFFSET_X: f32 = 30.0;
/// Nombre de slots de la pile joueur utilisés par `StackedContents`
/// (`Inventory.items` : hotbar + sac, sans armure ni main secondaire).
pub const INVENTORY_STACK_SLOTS: usize = HOTBAR_SIZE + INVENTORY_MAIN_SIZE;
/// `EditBox.setMaxLength(50)` du champ de recherche.
pub const SEARCH_MAX_LEN: usize = 50;
/// Nombre maximal d'onglets d'un type de livre (crafting : 5 avec la recherche).
pub const MAX_TABS: usize = 8;

/// Texture Vanilla du livre (`textures/gui/recipe_book.png`, atlas dynamique).
pub const RECIPE_BOOK_TEXTURE: &str = "minecraft_textures_gui_recipe_book";
/// Texture Vanilla du bouton (`textures/gui/recipe_button.png`).
pub const RECIPE_BUTTON_TEXTURE: &str = "minecraft_textures_gui_recipe_button";

// ─────────────────────────── Types de livre (onglets) ────────────────────────

/// `RecipeBookType` 1.20.1 : type de livre d'une fenêtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeBookType {
    Crafting,
    Furnace,
    BlastFurnace,
    Smoker,
    Stonecutter,
    Smithing,
}

impl RecipeBookType {
    pub const ALL: [RecipeBookType; 6] = [
        RecipeBookType::Crafting,
        RecipeBookType::Furnace,
        RecipeBookType::BlastFurnace,
        RecipeBookType::Smoker,
        RecipeBookType::Stonecutter,
        RecipeBookType::Smithing,
    ];

    /// Indice dans les tableaux d'état (0..6).
    pub fn index(self) -> usize {
        match self {
            RecipeBookType::Crafting => 0,
            RecipeBookType::Furnace => 1,
            RecipeBookType::BlastFurnace => 2,
            RecipeBookType::Smoker => 3,
            RecipeBookType::Stonecutter => 4,
            RecipeBookType::Smithing => 5,
        }
    }

    /// Le livre d'une fenêtre (`RecipeBookMenu.getRecipeBookType`) : l'établi et
    /// l'inventaire partagent `CRAFTING` (la grille 2×2 filtre les recettes),
    /// les trois fourneaux ont leur type (`FURNACE`, `BLAST_FURNACE`,
    /// `SMOKER`) ; coffre et hopper n'ont pas de livre.
    pub fn for_container(kind: ContainerKind) -> Option<RecipeBookType> {
        match kind {
            ContainerKind::PlayerInventory | ContainerKind::Crafting => {
                Some(RecipeBookType::Crafting)
            }
            ContainerKind::Furnace => Some(RecipeBookType::Furnace),
            ContainerKind::Smoker => Some(RecipeBookType::Smoker),
            ContainerKind::BlastFurnace => Some(RecipeBookType::BlastFurnace),
            ContainerKind::Chest
            | ContainerKind::ShulkerBox
            | ContainerKind::Hopper
            | ContainerKind::Dispenser => None,
            ContainerKind::Enchanting
            | ContainerKind::Brewing
            | ContainerKind::Stonecutter
            | ContainerKind::Smithing
            | ContainerKind::Anvil
            | ContainerKind::Grindstone
            | ContainerKind::Loom
            | ContainerKind::CartographyTable
            | ContainerKind::Villager
            | ContainerKind::Beacon
            | ContainerKind::Horse => None,
        }
    }

    /// Onglets du type, **ordre Vanilla** (`RecipeBookGroup.CRAFTING`, `FURNACE`,
    /// `BLAST_FURNACE`, `SMOKER`) : la recherche d'abord.
    pub fn tabs(self) -> &'static [BookTab] {
        match self {
            RecipeBookType::Crafting => &[
                BookTab::CraftingSearch,
                BookTab::CraftingEquipment,
                BookTab::CraftingBuilding,
                BookTab::CraftingMisc,
                BookTab::CraftingRedstone,
            ],
            RecipeBookType::Furnace => &[
                BookTab::FurnaceSearch,
                BookTab::FurnaceFood,
                BookTab::FurnaceBlocks,
                BookTab::FurnaceMisc,
            ],
            RecipeBookType::BlastFurnace => &[
                BookTab::BlastSearch,
                BookTab::BlastBlocks,
                BookTab::BlastMisc,
            ],
            RecipeBookType::Smoker => &[BookTab::SmokerSearch, BookTab::SmokerFood],
            RecipeBookType::Stonecutter => &[BookTab::Stonecutter],
            RecipeBookType::Smithing => &[BookTab::Smithing],
        }
    }

    /// Premier onglet (la recherche), sélection par défaut.
    pub fn default_tab(self) -> BookTab {
        self.tabs()[0]
    }

    /// Clé de traduction du bouton filtre (`getRecipeFilterName`) : seule la
    /// première catégorie du type change le libellé (« Showing Craftable »).
    pub fn filter_key(self) -> &'static str {
        match self {
            RecipeBookType::Crafting => "gui.recipebook.toggleRecipes.craftable",
            RecipeBookType::Furnace => "gui.recipebook.toggleRecipes.smeltable",
            RecipeBookType::BlastFurnace => "gui.recipebook.toggleRecipes.blastable",
            RecipeBookType::Smoker => "gui.recipebook.toggleRecipes.smokable",
            RecipeBookType::Stonecutter | RecipeBookType::Smithing => {
                "gui.recipebook.toggleRecipes.craftable"
            }
        }
    }
}

/// Catégorie de livre d'une recette (mappe `CraftingBookCategory` /
/// `CookingBookCategory` / taille de pierre / forge sur les onglets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BookCategory {
    CraftingBuilding,
    CraftingRedstone,
    CraftingEquipment,
    CraftingMisc,
    FurnaceFood,
    FurnaceBlocks,
    FurnaceMisc,
    BlastBlocks,
    BlastMisc,
    SmokerFood,
    Stonecutter,
    Smithing,
}

/// Onglet affiché (`RecipeBookGroup` + onglet de recherche).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BookTab {
    CraftingSearch,
    CraftingBuilding,
    CraftingRedstone,
    CraftingEquipment,
    CraftingMisc,
    FurnaceSearch,
    FurnaceFood,
    FurnaceBlocks,
    FurnaceMisc,
    BlastSearch,
    BlastBlocks,
    BlastMisc,
    SmokerSearch,
    SmokerFood,
    Stonecutter,
    Smithing,
}

/// Catégories agrégées par l'onglet de recherche (`RecipeBookGroup.SEARCH_MAP`).
const CRAFTING_SEARCH_CATEGORIES: [BookCategory; 4] = [
    BookCategory::CraftingEquipment,
    BookCategory::CraftingBuilding,
    BookCategory::CraftingMisc,
    BookCategory::CraftingRedstone,
];
const FURNACE_SEARCH_CATEGORIES: [BookCategory; 3] = [
    BookCategory::FurnaceFood,
    BookCategory::FurnaceBlocks,
    BookCategory::FurnaceMisc,
];
const BLAST_SEARCH_CATEGORIES: [BookCategory; 2] =
    [BookCategory::BlastBlocks, BookCategory::BlastMisc];
const SMOKER_SEARCH_CATEGORIES: [BookCategory; 1] = [BookCategory::SmokerFood];

impl BookTab {
    pub fn recipe_book_type(self) -> RecipeBookType {
        match self {
            BookTab::CraftingSearch
            | BookTab::CraftingBuilding
            | BookTab::CraftingRedstone
            | BookTab::CraftingEquipment
            | BookTab::CraftingMisc => RecipeBookType::Crafting,
            BookTab::FurnaceSearch
            | BookTab::FurnaceFood
            | BookTab::FurnaceBlocks
            | BookTab::FurnaceMisc => RecipeBookType::Furnace,
            BookTab::BlastSearch | BookTab::BlastBlocks | BookTab::BlastMisc => {
                RecipeBookType::BlastFurnace
            }
            BookTab::SmokerSearch | BookTab::SmokerFood => RecipeBookType::Smoker,
            BookTab::Stonecutter => RecipeBookType::Stonecutter,
            BookTab::Smithing => RecipeBookType::Smithing,
        }
    }

    /// Vrai si l'onglet est un onglet « recherche » (toujours visible).
    pub fn is_search(self) -> bool {
        matches!(
            self,
            BookTab::CraftingSearch
                | BookTab::FurnaceSearch
                | BookTab::BlastSearch
                | BookTab::SmokerSearch
        )
    }

    /// Catégories montrées par l'onglet (union pour la recherche).
    pub fn categories(self) -> &'static [BookCategory] {
        match self {
            BookTab::CraftingSearch => &CRAFTING_SEARCH_CATEGORIES,
            BookTab::CraftingBuilding => &[BookCategory::CraftingBuilding],
            BookTab::CraftingRedstone => &[BookCategory::CraftingRedstone],
            BookTab::CraftingEquipment => &[BookCategory::CraftingEquipment],
            BookTab::CraftingMisc => &[BookCategory::CraftingMisc],
            BookTab::FurnaceSearch => &FURNACE_SEARCH_CATEGORIES,
            BookTab::FurnaceFood => &[BookCategory::FurnaceFood],
            BookTab::FurnaceBlocks => &[BookCategory::FurnaceBlocks],
            BookTab::FurnaceMisc => &[BookCategory::FurnaceMisc],
            BookTab::BlastSearch => &BLAST_SEARCH_CATEGORIES,
            BookTab::BlastBlocks => &[BookCategory::BlastBlocks],
            BookTab::BlastMisc => &[BookCategory::BlastMisc],
            BookTab::SmokerSearch => &SMOKER_SEARCH_CATEGORIES,
            BookTab::SmokerFood => &[BookCategory::SmokerFood],
            BookTab::Stonecutter => &[BookCategory::Stonecutter],
            BookTab::Smithing => &[BookCategory::Smithing],
        }
    }

    pub fn accepts(self, category: BookCategory) -> bool {
        self.categories().contains(&category)
    }

    /// Icônes Vanilla (`RecipeBookGroup.getIcons`, 1.20.1) : 1 ou 2 piles.
    /// La boussole est animée (`compass_00`…), on utilise la frame 16.
    pub fn icons(self) -> &'static [&'static str] {
        match self {
            BookTab::CraftingSearch
            | BookTab::FurnaceSearch
            | BookTab::BlastSearch
            | BookTab::SmokerSearch => &["compass"],
            BookTab::CraftingBuilding => &["bricks"],
            BookTab::CraftingRedstone => &["redstone"],
            BookTab::CraftingEquipment => &["iron_axe", "golden_sword"],
            BookTab::CraftingMisc => &["lava_bucket", "apple"],
            BookTab::FurnaceFood | BookTab::SmokerFood => &["porkchop"],
            BookTab::FurnaceBlocks => &["stone"],
            BookTab::FurnaceMisc => &["lava_bucket", "emerald"],
            BookTab::BlastBlocks => &["redstone_ore"],
            BookTab::BlastMisc => &["iron_shovel", "golden_leggings"],
            BookTab::Stonecutter => &["chiseled_stone_bricks"],
            BookTab::Smithing => &["netherite_chestplate"],
        }
    }

    fn index_in(self, book_type: RecipeBookType) -> Option<usize> {
        book_type.tabs().iter().position(|t| *t == self)
    }
}

/// Catégorie de livre d'une recette, `None` si elle n'apparaît dans aucun
/// onglet (feu de camp — pas de `RecipeBookType` en 1.20.1).
pub fn category_of(recipe: RecipeRef) -> Option<BookCategory> {
    Some(match recipe.category()? {
        RecipeCategory::Crafting(c) => match c {
            minecraft_data::CraftingBookCategory::Building => BookCategory::CraftingBuilding,
            minecraft_data::CraftingBookCategory::Redstone => BookCategory::CraftingRedstone,
            minecraft_data::CraftingBookCategory::Equipment => BookCategory::CraftingEquipment,
            minecraft_data::CraftingBookCategory::Misc => BookCategory::CraftingMisc,
        },
        RecipeCategory::Cooking(kind, category) => match (kind, category) {
            (CookingKind::Smelting, minecraft_data::CookingBookCategory::Food) => {
                BookCategory::FurnaceFood
            }
            (CookingKind::Smelting, minecraft_data::CookingBookCategory::Blocks) => {
                BookCategory::FurnaceBlocks
            }
            (CookingKind::Smelting, minecraft_data::CookingBookCategory::Misc) => {
                BookCategory::FurnaceMisc
            }
            // Grillage : `ClientRecipeBook` ne garde que BLOCKS, tout le reste
            // retombe dans MISC (la nourriture ne se grille pas).
            (CookingKind::Blasting, minecraft_data::CookingBookCategory::Blocks) => {
                BookCategory::BlastBlocks
            }
            (CookingKind::Blasting, _) => BookCategory::BlastMisc,
            (CookingKind::Smoking, _) => BookCategory::SmokerFood,
            (CookingKind::Campfire, _) => return None,
        },
        RecipeCategory::Stonecutting => BookCategory::Stonecutter,
        RecipeCategory::Smithing => BookCategory::Smithing,
    })
}

// ────────────────────────────── État de session ──────────────────────────────

/// État du livre pour le joueur local (session) — équivalent du couple
/// `ServerRecipeBook.known` + `RecipeBookOptions` (ouverture/onglet/page/
/// filtre/recherche) côté Vanilla.
#[derive(Debug)]
pub struct RecipeBookState {
    known: HashSet<RecipeRef>,
    open: [bool; 6],
    tab: [BookTab; 6],
    page: [usize; 6],
    filter: [bool; 6],
    search: String,
    search_focused: bool,
    seeded: bool,
}

impl Default for RecipeBookState {
    fn default() -> Self {
        Self {
            known: HashSet::new(),
            open: [false; 6],
            tab: RecipeBookType::ALL.map(RecipeBookType::default_tab),
            page: [0; 6],
            filter: [false; 6],
            search: String::new(),
            search_focused: false,
            seeded: false,
        }
    }
}

thread_local! {
    /// État du livre du **joueur local**. Le jeu est mono-thread côté `App`
    /// (boucle winit + rendu sur le thread principal) : un `thread_local`
    /// suffit et isole naturellement les tests parallèles.
    static STATE: RefCell<RecipeBookState> = RefCell::new(RecipeBookState::default());
}

/// Accès en lecture/écriture à l'état du thread courant.
///
/// Aucune fonction ne relit l'état pendant qu'un emprunt est tenu (les appels
/// imbriqués sont évités) — un emprunt réentrant paniquerait.
fn with_state<T>(f: impl FnOnce(&mut RecipeBookState) -> T) -> T {
    STATE.with(|cell| f(&mut cell.borrow_mut()))
}

/// Réinitialise le livre (nouvelle session/monde) : recettes débloquées,
/// onglets, pages, recherche, filtre. Appelé au chargement d'un monde
/// (`app::session::finish_world_load`) avant de recharger un éventuel
/// `progress.json`. Le livre se remplira de nouveau à l'acquisition d'items
/// (`seed_from_inventory` / `note_stack`).
pub fn reset_session() {
    with_state(|s| *s = RecipeBookState::default());
}

// ─────────────────────── Persistance native (`progress.json`) ──────────────

/// Nom stable d'un onglet pour `progress.json`.
fn book_tab_name(tab: BookTab) -> &'static str {
    match tab {
        BookTab::CraftingSearch => "crafting_search",
        BookTab::CraftingBuilding => "crafting_building",
        BookTab::CraftingRedstone => "crafting_redstone",
        BookTab::CraftingEquipment => "crafting_equipment",
        BookTab::CraftingMisc => "crafting_misc",
        BookTab::FurnaceSearch => "furnace_search",
        BookTab::FurnaceFood => "furnace_food",
        BookTab::FurnaceBlocks => "furnace_blocks",
        BookTab::FurnaceMisc => "furnace_misc",
        BookTab::BlastSearch => "blast_search",
        BookTab::BlastBlocks => "blast_blocks",
        BookTab::BlastMisc => "blast_misc",
        BookTab::SmokerSearch => "smoker_search",
        BookTab::SmokerFood => "smoker_food",
        BookTab::Stonecutter => "stonecutter",
        BookTab::Smithing => "smithing",
    }
}

fn book_tab_from_name(name: &str) -> Option<BookTab> {
    Some(match name {
        "crafting_search" => BookTab::CraftingSearch,
        "crafting_building" => BookTab::CraftingBuilding,
        "crafting_redstone" => BookTab::CraftingRedstone,
        "crafting_equipment" => BookTab::CraftingEquipment,
        "crafting_misc" => BookTab::CraftingMisc,
        "furnace_search" => BookTab::FurnaceSearch,
        "furnace_food" => BookTab::FurnaceFood,
        "furnace_blocks" => BookTab::FurnaceBlocks,
        "furnace_misc" => BookTab::FurnaceMisc,
        "blast_search" => BookTab::BlastSearch,
        "blast_blocks" => BookTab::BlastBlocks,
        "blast_misc" => BookTab::BlastMisc,
        "smoker_search" => BookTab::SmokerSearch,
        "smoker_food" => BookTab::SmokerFood,
        "stonecutter" => BookTab::Stonecutter,
        "smithing" => BookTab::Smithing,
        _ => return None,
    })
}

fn saved_recipe_ref(recipe: RecipeRef) -> crate::saves::SavedRecipeRef {
    let (kind, index) = match recipe {
        RecipeRef::Shaped(i) => ("shaped", i),
        RecipeRef::Shapeless(i) => ("shapeless", i),
        RecipeRef::Cooking(i) => ("cooking", i),
        RecipeRef::Stonecutting(i) => ("stonecutting", i),
        RecipeRef::SmithingTransform(i) => ("smithing_transform", i),
    };
    crate::saves::SavedRecipeRef {
        kind: kind.to_string(),
        index,
        source: recipe.source().map(str::to_string),
    }
}

fn resolved_recipe_ref(saved: &crate::saves::SavedRecipeRef) -> Option<RecipeRef> {
    let candidate = match saved.kind.as_str() {
        "shaped" => Some(RecipeRef::Shaped(saved.index)),
        "shapeless" => Some(RecipeRef::Shapeless(saved.index)),
        "cooking" => Some(RecipeRef::Cooking(saved.index)),
        "stonecutting" => Some(RecipeRef::Stonecutting(saved.index)),
        "smithing_transform" => Some(RecipeRef::SmithingTransform(saved.index)),
        _ => None,
    };
    let source_matches = |recipe: RecipeRef| {
        saved
            .source
            .as_deref()
            .is_none_or(|source| recipe.source() == Some(source))
    };
    if let Some(recipe) = candidate {
        if category_of(recipe).is_some() && source_matches(recipe) {
            return Some(recipe);
        }
    }
    // Repli si l'index du registre a changé (datapack/mise à jour) : même
    // type + même fichier source.
    let source = saved.source.as_deref()?;
    minecraft_data::book_recipes().into_iter().find(|recipe| {
        recipe.source() == Some(source)
            && saved_recipe_ref(*recipe).kind == saved.kind
            && category_of(*recipe).is_some()
    })
}

/// Capture le livre pour `progress.json` (recettes connues triées
/// déterministiquement, réglages des 6 types, recherche, amorçage).
pub fn to_saved() -> crate::saves::SavedRecipeBook {
    with_state(|s| {
        let mut known: Vec<crate::saves::SavedRecipeRef> =
            s.known.iter().map(|recipe| saved_recipe_ref(*recipe)).collect();
        known.sort_by(|a, b| (a.kind.as_str(), a.index).cmp(&(b.kind.as_str(), b.index)));
        crate::saves::SavedRecipeBook {
            known,
            open: s.open.to_vec(),
            tab: s.tab.iter().map(|tab| book_tab_name(*tab).to_string()).collect(),
            page: s.page.to_vec(),
            filter: s.filter.to_vec(),
            search: s.search.clone(),
            search_focused: s.search_focused,
            seeded: s.seeded,
        }
    })
}

/// Restaure un livre sauvegardé (`progress.json`) : remplace l'état courant ;
/// retourne le nombre de recettes connues effectivement réenregistrées (les
/// références inconnues/hors registre sont ignorées).
pub fn load_saved(saved: &crate::saves::SavedRecipeBook) -> usize {
    let mut loaded = 0usize;
    with_state(|s| {
        *s = RecipeBookState::default();
        for saved_ref in &saved.known {
            if let Some(recipe) = resolved_recipe_ref(saved_ref) {
                if s.known.insert(recipe) {
                    loaded += 1;
                }
            }
        }
        for (i, open) in saved.open.iter().enumerate().take(6) {
            s.open[i] = *open;
        }
        for (i, name) in saved.tab.iter().enumerate().take(6) {
            if let Some(tab) = book_tab_from_name(name) {
                if tab.index_in(RecipeBookType::ALL[i]).is_some() {
                    s.tab[i] = tab;
                }
            }
        }
        for (i, page) in saved.page.iter().enumerate().take(6) {
            s.page[i] = *page;
        }
        for (i, filter) in saved.filter.iter().enumerate().take(6) {
            s.filter[i] = *filter;
        }
        s.search = saved.search.chars().take(SEARCH_MAX_LEN).collect();
        s.search_focused = saved.search_focused;
        s.seeded = saved.seeded || !s.known.is_empty();
    });
    loaded
}

/// Vrai si le livre a déjà été amorcé depuis un inventaire.
pub fn is_seeded() -> bool {
    with_state(|s| s.seeded)
}

/// Amorce le livre depuis l'inventaire si ce n'est pas déjà fait (premier
/// accès) — voir [`seed_from_inventory`].
pub fn seed_if_needed(inv: &Inventory) -> usize {
    if is_seeded() {
        return 0;
    }
    seed_from_inventory(inv)
}

/// Débloque les recettes de tous les items présents dans l'inventaire (hors
/// armure/main secondaire, comme `Inventory.fillStackedContents`). À appeler au
/// chargement d'un monde ou au premier accès : « le joueur possède ces items,
/// donc il connaît leurs recettes ». Marque l'état comme amorcé.
pub fn seed_from_inventory(inv: &Inventory) -> usize {
    let mut unlocked = 0usize;
    let mut seen: Vec<u32> = Vec::new();
    for i in 0..INVENTORY_STACK_SLOTS {
        let stack = inv.slots[i];
        if stack.is_empty() {
            continue;
        }
        let Some(item) = minecraft_data::stack_item_id(stack) else {
            continue;
        };
        if seen.contains(&item) {
            continue;
        }
        seen.push(item);
        unlocked += note_item(item);
    }
    with_state(|s| s.seeded = true);
    unlocked
}

/// Débloque la recette (idempotent) ; retourne `true` si elle était inconnue.
pub fn learn(recipe: RecipeRef) -> bool {
    if category_of(recipe).is_none() {
        return false;
    }
    with_state(|s| s.known.insert(recipe))
}

/// Débloque toutes les recettes du livre (mode créatif / débogage) ;
/// retourne le nombre de recettes nouvellement apprises.
pub fn learn_all() -> usize {
    let recipes = minecraft_data::book_recipes();
    with_state(|s| {
        let mut unlocked = 0;
        for recipe in recipes {
            if category_of(recipe).is_none() {
                continue;
            }
            if s.known.insert(recipe) {
                unlocked += 1;
            }
        }
        unlocked
    })
}

/// Débloque les recettes dont un ingrédient accepte l'item `item`
/// (`ServerRecipeBook.addRecipes` déclenché par l'obtention) ; retourne le
/// nombre de recettes nouvellement apprises.
pub fn note_item(item: u32) -> usize {
    let recipes = minecraft_data::recipes_with_ingredient(item);
    with_state(|s| {
        let mut unlocked = 0;
        for recipe in recipes {
            if category_of(recipe).is_none() {
                continue;
            }
            if s.known.insert(recipe) {
                unlocked += 1;
            }
        }
        unlocked
    })
}

/// Débloque les recettes liées à la pile obtenue (ramassage, craft, `/give`).
pub fn note_stack(stack: ItemStack) -> usize {
    match minecraft_data::stack_item_id(stack) {
        Some(item) => note_item(item),
        None => 0,
    }
}

/// Oublie une recette (`ServerRecipeBook.removeRecipes`) ; retourne `true` si
/// elle était connue.
pub fn forget(recipe: RecipeRef) -> bool {
    with_state(|s| s.known.remove(&recipe))
}

/// Oublie toutes les recettes connues ; retourne le nombre de recettes
/// retirées.
pub fn forget_all() -> usize {
    with_state(|s| {
        let removed = s.known.len();
        s.known.clear();
        removed
    })
}

pub fn is_known(recipe: RecipeRef) -> bool {
    with_state(|s| s.known.contains(&recipe))
}

/// Nombre de recettes débloquées (tests/statistiques).
pub fn known_count() -> usize {
    with_state(|s| s.known.len())
}

// ─────────────────────────── Ouverture / onglets ─────────────────────────────

pub fn is_open(book_type: RecipeBookType) -> bool {
    with_state(|s| s.open[book_type.index()])
}

pub fn set_open(book_type: RecipeBookType, open: bool) {
    with_state(|s| s.open[book_type.index()] = open);
}

/// Bascule l'ouverture du livre ; retourne le nouvel état.
pub fn toggle_open(book_type: RecipeBookType) -> bool {
    with_state(|s| {
        let i = book_type.index();
        s.open[i] = !s.open[i];
        s.open[i]
    })
}

pub fn selected_tab(book_type: RecipeBookType) -> BookTab {
    with_state(|s| s.tab[book_type.index()])
}

/// Sélectionne un onglet du type et remet la page à zéro
/// (`RecipeBookComponent.onTabButtonPress` → `updateCollections(true, …)`).
pub fn set_selected_tab(book_type: RecipeBookType, tab: BookTab) {
    if tab.index_in(book_type).is_none() {
        return;
    }
    with_state(|s| {
        s.tab[book_type.index()] = tab;
        s.page[book_type.index()] = 0;
    });
}

pub fn page(book_type: RecipeBookType) -> usize {
    with_state(|s| s.page[book_type.index()])
}

pub fn set_page(book_type: RecipeBookType, page: usize) {
    with_state(|s| s.page[book_type.index()] = page);
}

pub fn filter_craftable(book_type: RecipeBookType) -> bool {
    with_state(|s| s.filter[book_type.index()])
}

/// Bascule le filtre « fabricable » ; retourne le nouvel état.
pub fn toggle_filter(book_type: RecipeBookType) -> bool {
    with_state(|s| {
        let i = book_type.index();
        s.filter[i] = !s.filter[i];
        s.filter[i]
    })
}

pub fn search() -> String {
    with_state(|s| s.search.clone())
}

pub fn set_search(text: &str) {
    with_state(|s| {
        s.search = text.chars().take(SEARCH_MAX_LEN).collect();
        s.page.fill(0);
    });
}

/// Ajoute des caractères au champ de recherche (`EditBox.charTyped`), dans la
/// limite de 50 caractères ; sans effet si le champ n'est pas focalisé.
pub fn search_push(text: &str) -> bool {
    with_state(|s| {
        if !s.search_focused {
            return false;
        }
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            if s.search.chars().count() >= SEARCH_MAX_LEN {
                break;
            }
            s.search.push(ch);
        }
        s.page = [0; 6];
        true
    })
}

/// Retire le dernier caractère (`EditBox.keyPressed` ← Backspace).
pub fn search_backspace() -> bool {
    with_state(|s| {
        if !s.search_focused || s.search.is_empty() {
            return false;
        }
        s.search.pop();
        s.page = [0; 6];
        true
    })
}

pub fn search_focused() -> bool {
    with_state(|s| s.search_focused)
}

pub fn set_search_focused(focused: bool) {
    with_state(|s| s.search_focused = focused);
}

// ─────────────────────────── Disponibilité (craftable) ───────────────────────

/// Multiset d'items disponible pour le craft : inventaire joueur (hotbar +
/// sac, comme `Inventory.fillStackedContents`) **plus** la grille ouverte
/// (`menu.fillCraftSlotsStackedContents`). Les items sont ramenés à leur id
/// d'item Prismarine (`stack_item_id`), comme les ingrédients.
#[derive(Debug, Clone, Default)]
pub struct ItemPool {
    items: Vec<(u32, u32)>,
}

impl ItemPool {
    pub fn new() -> Self {
        Self::default()
    }

    fn add(&mut self, stack: ItemStack) {
        if stack.is_empty() {
            return;
        }
        let Some(id) = minecraft_data::stack_item_id(stack) else {
            return;
        };
        match self.items.iter_mut().find(|(i, _)| *i == id) {
            Some((_, count)) => *count += stack.count as u32,
            None => self.items.push((id, stack.count as u32)),
        }
    }

    /// Inventaire joueur seul (fonte, taille de pierre).
    pub fn from_inventory(inv: &Inventory) -> Self {
        let mut pool = Self::new();
        for i in 0..INVENTORY_STACK_SLOTS {
            pool.add(inv.slots[i]);
        }
        pool
    }

    /// Inventaire + grille de craft (`dim` × `dim`).
    pub fn with_grid(inv: &Inventory, grid: &[ItemStack], dim: usize) -> Self {
        let mut pool = Self::from_inventory(inv);
        for stack in grid.iter().take(dim * dim) {
            pool.add(*stack);
        }
        pool
    }

    /// Nombre d'items acceptés par l'ingrédient. Comme
    /// `StackedContents`, un item qui appartient à deux tags comptés
    /// séparément peut être compté deux fois (comportement Vanilla).
    pub fn count(&self, ingredient: &Ingredient) -> u32 {
        self.items
            .iter()
            .filter(|(id, _)| ingredient.matches_item(*id))
            .map(|(_, count)| *count)
            .sum()
    }

    /// Retire `n` items acceptés par l'ingrédient ; `false` si insuffisant.
    pub fn take(&mut self, ingredient: &Ingredient, n: u32) -> bool {
        let mut left = n;
        for (id, have) in self.items.iter_mut() {
            if left == 0 {
                break;
            }
            if ingredient.matches_item(*id) {
                let take = left.min(*have);
                *have -= take;
                left -= take;
            }
        }
        left == 0
    }

    pub fn is_empty(&self) -> bool {
        self.items.iter().all(|(_, n)| *n == 0)
    }
}

/// `StackedContents.canCraft(recipe, 1)` : une recette est **fabricable** si
/// toutes ses cases/ingrédients trouvent un item dans la réserve (multiset).
pub fn has_all_ingredients(recipe: RecipeRef, pool: &ItemPool) -> bool {
    let mut pool = pool.clone();
    recipe.ingredients().iter().all(|ing| pool.take(ing, 1))
}

/// Nombre maximal de crafts réalisables (`ServerPlaceRecipe.recipeClicked`
/// avec `useMaxItems = true`) : minimum des quantités disponibles par
/// ingrédient (répétitions de forme incluses), borné à **une pile de sortie**
/// (`64 / résultat`), comme le plafond Vanilla d'un shift-clic.
pub fn max_crafts(recipe: RecipeRef, pool: &ItemPool) -> u32 {
    let occurrences = recipe.ingredients();
    if occurrences.is_empty() {
        return 0;
    }
    let mut groups: Vec<(Ingredient, u32)> = Vec::with_capacity(occurrences.len());
    for ing in &occurrences {
        match groups.iter_mut().find(|(other, _)| other == ing) {
            Some((_, count)) => *count += 1,
            None => groups.push((ing.clone(), 1)),
        }
    }
    let mut max = u32::MAX;
    for (ing, per_craft) in &groups {
        max = max.min(pool.count(ing) / (*per_craft).max(1));
    }
    if max == u32::MAX {
        return 0;
    }
    let per_craft = recipe.result().map(|r| r.count.max(1)).unwrap_or(1);
    max.min(crate::inventory::MAX_STACK as u32 / per_craft)
}

/// Consomme les ingrédients de `crafts` fabrications depuis l'inventaire joueur
/// (hotbar + sac). Retourne le nombre d'items réellement retirés — l'appelant
/// vérifie `max_crafts` avant.
pub fn consume_crafts(recipe: RecipeRef, crafts: u32, inv: &mut Inventory) -> u32 {
    let mut consumed = 0u32;
    for ingredient in recipe.ingredients() {
        let mut left = crafts;
        for i in 0..INVENTORY_STACK_SLOTS {
            if left == 0 {
                break;
            }
            let stack = &mut inv.slots[i];
            if stack.is_empty() || !ingredient.matches(*stack) {
                continue;
            }
            let take = left.min(stack.count as u32);
            stack.count -= take as u8;
            if stack.count == 0 {
                *stack = ItemStack::EMPTY;
            }
            left -= take;
            consumed += take;
        }
    }
    consumed
}

// ─────────────────────── Placement (grille / fourneau) ───────────────────────

/// Placement réel ou fantôme d'une recette dans une fenêtre.
#[derive(Debug, Clone)]
pub enum Placement {
    /// Grille de craft : index de case (`row * dim + col`) ↔ ingrédient.
    Grid {
        dim: usize,
        cells: Vec<(usize, Ingredient)>,
        result: CraftResult,
    },
    /// Slot d'entrée d'un fourneau (fonte).
    Furnace {
        input: Ingredient,
        result: CraftResult,
    },
}

impl Placement {
    pub fn result_stack(&self) -> ItemStack {
        match self {
            Placement::Grid { result, .. } => result.to_stack(),
            Placement::Furnace { result, .. } => result.to_stack(),
        }
    }

    /// Nombre de cases utilisées (grille).
    pub fn cell_count(&self) -> usize {
        match self {
            Placement::Grid { cells, .. } => cells.len(),
            Placement::Furnace { .. } => 1,
        }
    }
}

/// `RecipeGridAligner.alignRecipeToGrid` : origine `(colonne, ligne)` d'une
/// forme `w` × `h` dans une grille `dim` × `dim`. Une dimension plus petite
/// que la moitié de la grille est **centrée** (`floor(dim/2 - size/2)`),
/// sinon la forme reste collée en haut à gauche.
pub fn alignment(dim: usize, w: usize, h: usize) -> (usize, usize) {
    let half = dim as f32 / 2.0;
    let axis = |size: usize| -> usize {
        if (size as f32) < half {
            (half - size as f32 / 2.0).floor().max(0.0) as usize
        } else {
            0
        }
    };
    (
        axis(w).min(dim.saturating_sub(w)),
        axis(h).min(dim.saturating_sub(h)),
    )
}

/// Placement d'une recette dans une fenêtre (Vanilla `RecipeBookMenu`),
/// `None` si la recette ne convient pas (forme trop grande pour la grille,
/// cuisson hors fourneau, taille de pierre/forge sans fenêtre dédiée).
pub fn placement(recipe: RecipeRef, kind: ContainerKind) -> Option<Placement> {
    if let Some((w, h, cells)) = recipe.pattern() {
        let dim = kind.grid_dim();
        if dim == 0 || w == 0 || h == 0 || w > dim || h > dim {
            return None;
        }
        let (x0, y0) = alignment(dim, w, h);
        let mut placed = Vec::new();
        for row in 0..h {
            for col in 0..w {
                if let Some(ingredient) = cells[row * w + col].clone() {
                    placed.push(((y0 + row) * dim + x0 + col, ingredient));
                }
            }
        }
        return Some(Placement::Grid {
            dim,
            cells: placed,
            result: recipe.result()?,
        });
    }
    if let Some(shapeless) = recipe.shapeless() {
        let dim = kind.grid_dim();
        if dim == 0 || shapeless.ingredients.len() > dim * dim {
            return None;
        }
        // Sans forme : remplissage ligne par ligne depuis le coin haut-gauche
        // (`alignRecipeToGrid` avec les dimensions de la grille entière).
        let cells = shapeless
            .ingredients
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, ing)| (i, ing))
            .collect();
        return Some(Placement::Grid {
            dim,
            cells,
            result: shapeless.result,
        });
    }
    if let Some(cooking) = recipe.cooking() {
        // Chaque variante de fourneau n'accepte que son `RecipeType`
        // (`FurnaceMenu` = smelting, `SmokerMenu` = smoking,
        // `BlastFurnaceMenu` = blasting).
        let accepted = match cooking.kind {
            CookingKind::Smelting => kind == ContainerKind::Furnace,
            CookingKind::Smoking => kind == ContainerKind::Smoker,
            CookingKind::Blasting => kind == ContainerKind::BlastFurnace,
            CookingKind::Campfire => false,
        };
        if accepted {
            return Some(Placement::Furnace {
                input: cooking.input.clone(),
                result: cooking.result,
            });
        }
    }
    None
}

// ──────────────────────────── Recette fantôme ────────────────────────────────

/// `GhostRecipe` : cases à mettre en évidence avec l'icône de l'ingrédient
/// (semi-transparente, jamais consommée) et résultat affiché.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GhostRecipe {
    pub recipe: Option<RecipeRef>,
    /// (slot de la fenêtre, pile à dessiner) — SlotRef::Craft / Furnace(entrée).
    pub cells: Vec<(SlotRef, ItemStack)>,
    /// Résultat affiché en fantôme dans le slot résultat.
    pub result: ItemStack,
}

impl GhostRecipe {
    pub fn is_empty(&self) -> bool {
        self.recipe.is_none() && self.cells.is_empty()
    }

    /// Stack fantôme d'un slot, s'il y en a un.
    pub fn stack_at(&self, slot: SlotRef) -> Option<ItemStack> {
        self.cells
            .iter()
            .find(|(s, _)| *s == slot)
            .map(|(_, st)| *st)
    }
}

/// Icône d'un ingrédient pour le fantôme : un item **présent dans
/// l'inventaire** (celui qui serait consommé) sinon le premier accepté.
fn display_for(ingredient: &Ingredient, inv: &Inventory) -> ItemStack {
    for i in 0..INVENTORY_STACK_SLOTS {
        let stack = inv.slots[i];
        if !stack.is_empty() && ingredient.matches(stack) {
            return ItemStack { count: 1, ..stack };
        }
    }
    ingredient.display_stack().unwrap_or(ItemStack::EMPTY)
}

/// Construit la recette fantôme d'un placement (`showGhostRecipe`).
pub fn ghost_from_placement(
    recipe: RecipeRef,
    placement: &Placement,
    inv: &Inventory,
) -> GhostRecipe {
    let mut ghost = GhostRecipe {
        recipe: Some(recipe),
        ..GhostRecipe::default()
    };
    match placement {
        Placement::Grid { cells, result, .. } => {
            for (index, ingredient) in cells {
                let stack = display_for(ingredient, inv);
                if !stack.is_empty() {
                    ghost.cells.push((SlotRef::Craft(*index), stack));
                }
            }
            ghost.result = result.to_stack();
        }
        Placement::Furnace { input, result } => {
            let stack = display_for(input, inv);
            if !stack.is_empty() {
                ghost
                    .cells
                    .push((SlotRef::Furnace(crate::container::SLOT_INPUT), stack));
            }
            ghost.result = result.to_stack();
        }
    }
    ghost
}

// ───────────────────────── Entrées du livre (collections) ────────────────────

/// Un bouton du livre : toutes les recettes débloquées qui produisent le même
/// résultat (`RecipeCollection`).
#[derive(Debug, Clone, PartialEq)]
pub struct BookEntry {
    pub result: ItemStack,
    pub recipes: Vec<RecipeRef>,
    pub category: BookCategory,
}

impl BookEntry {
    /// Vanilla `RecipeCollection.hasCraftableRecipes` : au moins une variante
    /// dont tous les ingrédients sont disponibles.
    pub fn is_craftable(&self, pool: &ItemPool) -> bool {
        self.recipes.iter().any(|r| has_all_ingredients(*r, pool))
    }

    /// Recette posée par défaut : première variante fabricable, sinon la
    /// première connue (`RecipeCollection.getRecipes(true)` + repli).
    pub fn preferred_recipe(&self, pool: &ItemPool) -> Option<RecipeRef> {
        self.recipes
            .iter()
            .find(|r| has_all_ingredients(**r, pool))
            .or_else(|| self.recipes.first())
            .copied()
    }

    /// Plusieurs variantes pour le même résultat (`hasMultipleRecipes`).
    pub fn has_alternatives(&self) -> bool {
        self.recipes.len() > 1
    }
}

fn entry_key(category: BookCategory, result: ItemStack) -> (BookCategory, u16, bool, u8) {
    (category, result.id, result.item, result.count)
}

/// Recettes débloquées et compatibles avec la fenêtre, regroupées par
/// (catégorie, résultat), dans l'ordre du registre (déterministe).
fn known_entries(book_type: RecipeBookType, dim: usize) -> Vec<BookEntry> {
    let known: HashSet<RecipeRef> = with_state(|s| s.known.iter().copied().collect());
    let mut entries: Vec<BookEntry> = Vec::new();
    for recipe in minecraft_data::book_recipes() {
        if !known.contains(&recipe) {
            continue;
        }
        let Some(category) = category_of(recipe) else {
            continue;
        };
        if !book_type.tabs().iter().any(|t| t.accepts(category)) {
            continue;
        }
        if book_type == RecipeBookType::Crafting {
            if dim == 0 {
                continue;
            }
            if let Some((w, h, _)) = recipe.pattern() {
                if w > dim || h > dim {
                    continue;
                }
            } else if let Some(shapeless) = recipe.shapeless() {
                if shapeless.ingredients.len() > dim * dim {
                    continue;
                }
            }
        }
        let Some(result) = recipe.result().map(|r| r.to_stack()) else {
            continue;
        };
        if result.is_empty() {
            continue;
        }
        let key = entry_key(category, result);
        match entries
            .iter_mut()
            .find(|e| entry_key(e.category, e.result) == key)
        {
            Some(entry) => entry.recipes.push(recipe),
            None => entries.push(BookEntry {
                result,
                recipes: vec![recipe],
                category,
            }),
        }
    }
    entries
}

/// Filtre de recherche (`RecipeBookComponent.updateCollections`) : le nom
/// affiché du résultat contient la recherche (insensible à la casse).
fn matches_search(entry: &BookEntry, search: &str) -> bool {
    if search.is_empty() {
        return true;
    }
    let needle = search.to_lowercase();
    crate::ui::container::stack_display_name(entry.result)
        .to_lowercase()
        .contains(&needle)
}

/// Vue du livre pour un rendu/clic : onglets visibles, entrées de l'onglet
/// courant (recherche + filtre appliqués), pagination, réserve d'items.
#[derive(Debug, Clone)]
pub struct BookView {
    pub book_type: RecipeBookType,
    /// Entrées de l'onglet sélectionné (toutes pages confondues).
    pub entries: Vec<BookEntry>,
    pub pages: usize,
    pub page: usize,
    /// Onglets visibles (`refreshTabButtons`), dans l'ordre du type.
    pub tabs: Vec<BookTab>,
    pub selected_tab: BookTab,
    /// Position de l'onglet sélectionné dans `tabs` (aucun si caché).
    pub selected_tab_index: Option<usize>,
    pub search: String,
    pub search_focused: bool,
    pub filter_craftable: bool,
    pub pool: ItemPool,
}

impl BookView {
    /// Entrées de la page courante (20 maximum, `ITEMS_PER_PAGE`).
    pub fn page_entries(&self) -> &[BookEntry] {
        let start = (self.page * ITEMS_PER_PAGE).min(self.entries.len());
        let end = (start + ITEMS_PER_PAGE).min(self.entries.len());
        &self.entries[start..end]
    }
}

/// Construit la vue du livre d'une fenêtre ouverte ; `None` si le conteneur
/// n'a pas de livre ou si le livre est fermé. `grid`/`dim` = grille de craft
/// courante (les items qui y sont comptent comme disponibles, comme Vanilla).
pub fn view(
    kind: ContainerKind,
    inv: &Inventory,
    grid: &[ItemStack],
    dim: usize,
) -> Option<BookView> {
    let book_type = RecipeBookType::for_container(kind)?;
    let (open, selected, stored_page, filter, search, focus) = with_state(|s| {
        let idx = book_type.index();
        (
            s.open[idx],
            s.tab[idx],
            s.page[idx],
            s.filter[idx],
            s.search.clone(),
            s.search_focused,
        )
    });
    if !open {
        return None;
    }
    let dim = if book_type == RecipeBookType::Crafting {
        dim.max(2)
    } else {
        dim
    };
    let all = known_entries(book_type, dim);
    let pool = ItemPool::with_grid(inv, grid, dim.max(2));
    let tabs: Vec<BookTab> = book_type
        .tabs()
        .iter()
        .copied()
        .filter(|tab| {
            tab.is_search()
                || all
                    .iter()
                    .any(|e| tab.accepts(e.category) && matches_search(e, &search))
        })
        .collect();
    let selected_tab_index = tabs.iter().position(|t| *t == selected);
    let mut entries: Vec<BookEntry> = all
        .into_iter()
        .filter(|e| selected.accepts(e.category) && matches_search(e, &search))
        .collect();
    if filter {
        entries.retain(|e| e.is_craftable(&pool));
    }
    let pages = entries.len().div_ceil(ITEMS_PER_PAGE);
    let page = if pages == 0 {
        0
    } else {
        stored_page.min(pages - 1)
    };
    if page != stored_page {
        set_page(book_type, page);
    }
    Some(BookView {
        book_type,
        entries,
        pages,
        page,
        tabs,
        selected_tab: selected,
        selected_tab_index,
        search,
        search_focused: focus,
        filter_craftable: filter,
        pool,
    })
}

// ──────────────────────────── Géométrie (Vanilla) ────────────────────────────

/// `InventoryScreen.widthTooNarrow` : largeur GUI insuffisante → le livre est
/// centré et le conteneur n'est pas décalé.
pub fn is_narrow(sw: f32, scale: f32) -> bool {
    sw / scale < NARROW_WIDTH
}

/// Décalage horizontal du livre (`RecipeBookComponent.xOffset`) : 86 quand il
/// est ouvert sur un écran large, 0 sinon.
pub fn x_offset(sw: f32, scale: f32, open: bool) -> f32 {
    if open && !is_narrow(sw, scale) {
        OFFSET_X_POSITION
    } else {
        0.0
    }
}

/// Décalage du conteneur (`updateScreenPosition`) quand le livre est ouvert :
/// `+77` GUI (0 si fermé ou écran étroit).
pub fn container_shift(sw: f32, scale: f32, open: bool) -> f32 {
    if open && !is_narrow(sw, scale) {
        CONTAINER_SHIFT
    } else {
        0.0
    }
}

/// Origine du panneau du livre en pixels : `((width − 147)/2 − xOffset, (height
/// − 166)/2)`.
pub fn origin(sw: f32, sh: f32, scale: f32, open: bool) -> [f32; 2] {
    let xoff = x_offset(sw, scale, open);
    [
        ((sw / scale - IMAGE_WIDTH) / 2.0 - xoff) * scale,
        ((sh / scale - IMAGE_HEIGHT) / 2.0) * scale,
    ]
}

/// Position du bouton « livre » propre à chaque écran (Vanilla 1.20.1) :
/// `InventoryScreen` `(104, −22)`, `CraftingScreen` `(5, −49)`,
/// `AbstractFurnaceScreen` `(20, −49)` — décalages depuis `leftPos` et
/// `height/2`, `None` pour les écrans sans livre (coffre, hopper).
pub fn book_button_offset(kind: ContainerKind) -> Option<[f32; 2]> {
    match kind {
        ContainerKind::PlayerInventory => Some([104.0, -22.0]),
        ContainerKind::Crafting => Some([5.0, -49.0]),
        ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
            Some([20.0, -49.0])
        }
        ContainerKind::Chest
        | ContainerKind::ShulkerBox
        | ContainerKind::Hopper
        | ContainerKind::Dispenser => None,
        ContainerKind::Enchanting
        | ContainerKind::Brewing
        | ContainerKind::Stonecutter
        | ContainerKind::Smithing
        | ContainerKind::Anvil
        | ContainerKind::Grindstone
        | ContainerKind::Loom
        | ContainerKind::CartographyTable
        | ContainerKind::Villager
        | ContainerKind::Beacon
        | ContainerKind::Horse => None,
    }
}

/// Bouton « livre » du conteneur (`leftPos + dx`, `height/2 + dy`, 20×18).
pub fn book_button_rect(
    kind: ContainerKind,
    panel_left_px: f32,
    sh: f32,
    scale: f32,
) -> Option<[f32; 4]> {
    let [dx, dy] = book_button_offset(kind)?;
    Some([
        panel_left_px + dx * scale,
        sh / 2.0 + dy * scale,
        BOOK_BUTTON_SIZE * scale,
        BOOK_BUTTON_HEIGHT * scale,
    ])
}

/// Rectangle (pixels) de toutes les pièces du livre ouvert.
#[derive(Debug, Clone, PartialEq)]
pub struct BookGeometry {
    pub panel: [f32; 4],
    pub tabs: Vec<[f32; 4]>,
    pub search: [f32; 4],
    pub filter: [f32; 4],
    pub grid: Vec<[f32; 4]>,
    pub prev: [f32; 4],
    pub next: [f32; 4],
    /// Coin haut-gauche du texte « page/total » (`draw` centre le texte).
    pub page_text: [f32; 2],
}

/// Géométrie Vanilla : panneau 147×166, onglets 35×27 à `(-30, +3 + 27·i)`,
/// recherche `(25, 13, 81, 14)`, filtre `(110, 12, 26, 16)`, boutons 25×25 à
/// `(11 + 25·col, 31 + 25·row)`, flèches `(38|93, 137, 12, 17)`, texte `(73, 141)`.
pub fn geometry(sw: f32, sh: f32, scale: f32, open: bool) -> BookGeometry {
    let [bx, by] = origin(sw, sh, scale, open);
    let rect = |x: f32, y: f32, w: f32, h: f32| [x, y, w * scale, h * scale];
    let panel = [bx, by, IMAGE_WIDTH * scale, IMAGE_HEIGHT * scale];
    let tabs = (0..MAX_TABS)
        .map(|i| {
            [
                bx - TAB_OFFSET_X * scale,
                by + 3.0 * scale + i as f32 * TAB_SPACING * scale,
                TAB_WIDTH * scale,
                TAB_HEIGHT * scale,
            ]
        })
        .collect();
    let search = rect(bx + 25.0 * scale, by + 13.0 * scale, 81.0, 14.0);
    let filter = rect(bx + 110.0 * scale, by + 12.0 * scale, 26.0, 16.0);
    let grid = (0..ITEMS_PER_PAGE)
        .map(|i| {
            let col = i % GRID_COLS;
            let row = i / GRID_COLS;
            rect(
                bx + 11.0 * scale + col as f32 * SLOT_SIZE * scale,
                by + 31.0 * scale + row as f32 * SLOT_SIZE * scale,
                SLOT_SIZE,
                SLOT_SIZE,
            )
        })
        .collect();
    let prev = rect(bx + 38.0 * scale, by + 137.0 * scale, 12.0, 17.0);
    let next = rect(bx + 93.0 * scale, by + 137.0 * scale, 12.0, 17.0);
    BookGeometry {
        panel,
        tabs,
        search,
        filter,
        grid,
        prev,
        next,
        page_text: [bx + 73.0 * scale, by + 141.0 * scale],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::Container;
    use crate::inventory::Inventory;
    use crate::world::chunk::{BLOCK_OAK_LOG, BLOCK_OAK_PLANKS, BLOCK_STONE};

    fn data() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json requis");
    }

    fn empty_inventory() -> Inventory {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        inv
    }

    /// Recette du registre par fichier source et nom d'item résultat.
    fn recipe_for(source: &str, result_name: &str) -> RecipeRef {
        let item = minecraft_data::item_id_by_name(result_name)
            .unwrap_or_else(|| panic!("item {result_name} inconnu"));
        minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some(source) && r.result().map(|x| x.item) == Some(item))
            .unwrap_or_else(|| panic!("recette {source} introuvable"))
    }

    /// Déblocage : obtenir un ingrédient (bûche, planches, sable) débloque les
    /// recettes qui l'utilisent — et rien n'est débloqué pour un item sans
    /// recette.
    #[test]
    fn unlock_on_ingredient_acquired() {
        data();
        reset_session();
        let plank_recipes = note_stack(ItemStack::new(BLOCK_OAK_LOG, 1));
        assert!(
            plank_recipes > 0,
            "la bûche débloque les recettes de planches"
        );
        let planks_recipe = recipe_for("oak_planks.json", "oak_planks");
        assert!(is_known(planks_recipe));
        // Les planches (tag) débloquent les bâtons et beaucoup d'autres recettes.
        let before = known_count();
        let stick_recipes = note_stack(ItemStack::new(BLOCK_OAK_PLANKS, 1));
        assert!(stick_recipes > 0);
        assert!(is_known(recipe_for("stick.json", "stick")));
        assert!(known_count() > before);
        // Idempotent : re-obtenir le même item ne redébloque rien.
        assert_eq!(note_stack(ItemStack::new(BLOCK_OAK_PLANKS, 1)), 0);
        // La pierre débloque des recettes de building (dalles, escaliers…).
        assert!(note_stack(ItemStack::new(BLOCK_STONE, 1)) > 0);
        // La barrière n'est l'ingrédient d'aucune recette.
        let barrier = minecraft_data::item_id_by_name("barrier").unwrap() as u16;
        assert_eq!(
            note_stack(ItemStack::new_item(barrier, 1)),
            0,
            "items sans recette"
        );
        // Une pile vide ne débloque rien.
        assert_eq!(note_stack(ItemStack::EMPTY), 0);
    }

    /// `has_all_ingredients` / `max_crafts` : les quantités comptent, la
    /// grille ouverte compte (`StackedContents`), la recette doit être connue
    /// pour la surbrillance.
    #[test]
    fn craftable_and_max_crafts() {
        data();
        reset_session();
        let table = recipe_for("crafting_table.json", "crafting_table");
        assert!(!is_known(table));
        learn(table);
        assert!(is_known(table));

        // 2 planches seulement : bâtons fabricables (1 en haut, 1 en bas)
        // mais pas la table (il en faut 4).
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        let pool = ItemPool::from_inventory(&inv);
        let stick = recipe_for("stick.json", "stick");
        assert!(has_all_ingredients(stick, &pool));
        assert!(!has_all_ingredients(table, &pool));
        assert_eq!(max_crafts(table, &pool), 0);

        // 4 planches → table fabricable ; un paquet de 16 permet 4 crafts.
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 16);
        let pool = ItemPool::from_inventory(&inv);
        assert!(has_all_ingredients(table, &pool));
        assert_eq!(max_crafts(table, &pool), 4);
        // Bâtons : 2 planches par craft, 16 disponibles → 8 crafts.
        assert_eq!(max_crafts(stick, &pool), 8);

        // La grille compte comme réserve (Vanilla `fillCraftSlotsStackedContents`).
        let grid = [
            ItemStack::new(BLOCK_OAK_PLANKS, 4),
            ItemStack::EMPTY,
            ItemStack::EMPTY,
            ItemStack::EMPTY,
        ];
        let pool = ItemPool::with_grid(&inv, &grid, 2);
        assert!(has_all_ingredients(table, &pool));
    }

    /// Placement fantôme : 2×2 en haut-gauche d'une grille 3×3, forme 1 large
    /// centrée horizontalement (`RecipeGridAligner`), sans forme ligne par ligne,
    /// et refus si la forme dépasse la grille.
    #[test]
    fn ghost_placement_matches_recipe_grid_aligner() {
        data();
        reset_session();

        // Table de craft (2×2 de planches) : coin haut-gauche en 3×3.
        let table = recipe_for("crafting_table.json", "crafting_table");
        let placed = placement(table, ContainerKind::Crafting).expect("3×3");
        match &placed {
            Placement::Grid { dim, cells, .. } => {
                assert_eq!(*dim, 3);
                let indices: Vec<usize> = cells.iter().map(|(i, _)| *i).collect();
                assert_eq!(indices, vec![0, 1, 3, 4], "2×2 en haut-gauche");
            }
            _ => panic!("grille attendue"),
        }
        // En grille joueur 2×2 : les 4 cases.
        let placed = placement(table, ContainerKind::PlayerInventory).expect("2×2");
        match placed {
            Placement::Grid { dim, cells, .. } => {
                assert_eq!(dim, 2);
                let indices: Vec<usize> = cells.iter().map(|(i, _)| *i).collect();
                assert_eq!(indices, vec![0, 1, 2, 3]);
            }
            _ => panic!("grille attendue"),
        }

        // Bâtons (1×2) : centrés horizontalement en 3×3 (colonne 1).
        let stick = recipe_for("stick.json", "stick");
        match placement(stick, ContainerKind::Crafting).expect("bâtons 3×3") {
            Placement::Grid { cells, .. } => {
                let indices: Vec<usize> = cells.iter().map(|(i, _)| *i).collect();
                assert_eq!(indices, vec![1, 4], "colonne du milieu");
            }
            _ => panic!("grille attendue"),
        }
        // … et collés à gauche en 2×2 (1 n'est pas < 2/2 = 1).
        match placement(stick, ContainerKind::PlayerInventory).expect("bâtons 2×2") {
            Placement::Grid { cells, .. } => {
                let indices: Vec<usize> = cells.iter().map(|(i, _)| *i).collect();
                assert_eq!(indices, vec![0, 2]);
            }
            _ => panic!("grille attendue"),
        }

        // Sans forme : planches <- 1 bûche, ligne par ligne.
        let planks = recipe_for("oak_planks.json", "oak_planks");
        match placement(planks, ContainerKind::Crafting).expect("planches 3×3") {
            Placement::Grid { dim, cells, .. } => {
                assert_eq!(dim, 3);
                assert_eq!(cells.len(), 1);
                assert_eq!(cells[0].0, 0, "première case");
            }
            _ => panic!("grille attendue"),
        }

        // Une forme 3×3 (fourneau : 8 cobblestones) ne rentre pas en 2×2.
        let furnace = recipe_for("furnace.json", "furnace");
        assert!(placement(furnace, ContainerKind::Crafting).is_some());
        assert!(placement(furnace, ContainerKind::PlayerInventory).is_none());

        // Fonte : le placement vise le slot d'entrée du fourneau, pas la grille.
        let smelt = minecraft_data::book_recipes()
            .into_iter()
            .find(|r| {
                matches!(
                    r.category(),
                    Some(RecipeCategory::Cooking(CookingKind::Smelting, _))
                )
            })
            .expect("recette de fonte");
        let place = placement(smelt, ContainerKind::Furnace).expect("fonte au fourneau");
        assert!(matches!(place, Placement::Furnace { .. }));
        assert!(placement(smelt, ContainerKind::Crafting).is_none());
        // Grillage : pas dans le fourneau simple (il faudrait un haut fourneau).
        let blast = minecraft_data::book_recipes()
            .into_iter()
            .find(|r| {
                matches!(
                    r.category(),
                    Some(RecipeCategory::Cooking(CookingKind::Blasting, _))
                )
            })
            .expect("recette de grillage");
        assert!(placement(blast, ContainerKind::Furnace).is_none());
        let blast_place =
            placement(blast, ContainerKind::BlastFurnace).expect("grillage au haut-fourneau");
        assert!(matches!(blast_place, Placement::Furnace { .. }));
        assert!(placement(blast, ContainerKind::Smoker).is_none());
        assert!(placement(blast, ContainerKind::Crafting).is_none());

        // Fumage : uniquement dans le fumoir.
        let smoke = minecraft_data::book_recipes()
            .into_iter()
            .find(|r| {
                matches!(
                    r.category(),
                    Some(RecipeCategory::Cooking(CookingKind::Smoking, _))
                )
            })
            .expect("recette de fumage");
        let smoke_place =
            placement(smoke, ContainerKind::Smoker).expect("fumage au fumoir");
        assert!(matches!(smoke_place, Placement::Furnace { .. }));
        assert!(placement(smoke, ContainerKind::Furnace).is_none());
        assert!(placement(smoke, ContainerKind::BlastFurnace).is_none());
    }

    /// Craft répété : consommation exacte des ingrédients et résultat calculé.
    #[test]
    fn shift_craft_consumes_and_reports_result() {
        data();
        reset_session();
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_OAK_LOG, 3);
        let planks = recipe_for("oak_planks.json", "oak_planks");
        let pool = ItemPool::from_inventory(&inv);
        assert_eq!(max_crafts(planks, &pool), 3, "1 bûche par craft");
        let consumed = consume_crafts(planks, 3, &mut inv);
        assert_eq!(consumed, 3);
        assert!(inv.slots[9].is_empty(), "les 3 bûches sont consommées");
        let result = planks.result().unwrap();
        assert_eq!(result.count, 4, "1 bûche -> 4 planches");

        // Consommation partielle dans une pile : table de craft.
        let table = recipe_for("crafting_table.json", "crafting_table");
        inv.slots[10] = ItemStack::new(BLOCK_OAK_PLANKS, 6);
        let pool = ItemPool::from_inventory(&inv);
        assert_eq!(max_crafts(table, &pool), 1);
        assert_eq!(consume_crafts(table, 1, &mut inv), 4);
        assert_eq!(inv.slots[10].count, 2, "4 planches consommées sur 6");
    }

    /// Fantôme : construit depuis un placement, jamais consommé ; le résultat
    /// et les cases sont les bonnes.
    #[test]
    fn ghost_recipe_does_not_touch_inventory() {
        data();
        reset_session();
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        let table = recipe_for("crafting_table.json", "crafting_table");
        let mut container = Container::new(ContainerKind::Crafting);
        assert!(container.set_ghost(table, &inv));
        assert_eq!(container.ghost.cells.len(), 4);
        assert_eq!(
            container.ghost.result.id,
            minecraft_data::id_by_name("crafting_table").unwrap()
        );
        assert_eq!(inv.slots[9].count, 4, "le fantôme ne consomme rien");
        assert!(
            container.grid.iter().all(|s| s.is_empty()),
            "la grille reste vide"
        );
        assert_eq!(
            container.ghost.stack_at(SlotRef::Craft(0)).map(|s| s.id),
            Some(BLOCK_OAK_PLANKS)
        );
        container.clear_ghost();
        assert!(container.ghost.cells.is_empty());

        // Un ingrédient d'un tag montre une variante réellement possédée.
        inv.slots[9] = ItemStack::new(minecraft_data::id_by_name("spruce_planks").unwrap(), 2);
        let stick = recipe_for("stick.json", "stick");
        assert!(container.set_ghost(stick, &inv));
        assert_eq!(
            container.ghost.cells[0].1.id,
            minecraft_data::id_by_name("spruce_planks").unwrap()
        );
    }

    /// Pagination : 20 entrées par page, bornes des flèches, onglet recherche
    /// = union des catégories.
    #[test]
    fn pagination_and_tabs() {
        data();
        reset_session();
        learn_all();
        set_open(RecipeBookType::Crafting, true);
        let inv = empty_inventory();
        let grid = [ItemStack::EMPTY; 9];
        let v = view(ContainerKind::Crafting, &inv, &grid, 3).expect("livre crafting");
        assert_eq!(v.book_type, RecipeBookType::Crafting);
        assert_eq!(v.pages, v.entries.len().div_ceil(ITEMS_PER_PAGE));
        assert!(v.pages > 1, "le livre créatif dépasse une page");
        // Le livre 2×2 (inventaire) expose moins de recettes que l'établi 3×3.
        let v2 = view(
            ContainerKind::PlayerInventory,
            &inv,
            &[ItemStack::EMPTY; 4],
            2,
        )
        .expect("livre inventaire");
        assert!(v2.entries.len() < v.entries.len());
        assert!(v2.entries.iter().all(|e| e
            .recipes
            .iter()
            .all(|r| { r.pattern().map_or(true, |(w, h, _)| w <= 2 && h <= 2) })));
        // Page bornée à la dernière.
        set_page(RecipeBookType::Crafting, 999);
        let v = view(ContainerKind::Crafting, &inv, &grid, 3).unwrap();
        assert_eq!(v.page, v.pages - 1);
        assert!(!v.page_entries().is_empty());
        // Onglets Vanilla : recherche + 4 catégories, la recherche d'abord.
        assert_eq!(v.tabs[0], BookTab::CraftingSearch);
        assert_eq!(v.tabs.len(), 5);
        assert_eq!(
            RecipeBookType::Crafting.tabs(),
            &[
                BookTab::CraftingSearch,
                BookTab::CraftingEquipment,
                BookTab::CraftingBuilding,
                BookTab::CraftingMisc,
                BookTab::CraftingRedstone,
            ]
        );
        // Le fourneau n'a pas d'onglet craft.
        let vf = {
            set_open(RecipeBookType::Furnace, true);
            view(ContainerKind::Furnace, &inv, &[ItemStack::EMPTY; 9], 0).expect("livre fourneau")
        };
        assert_eq!(vf.book_type, RecipeBookType::Furnace);
        assert_eq!(
            vf.tabs,
            vec![
                BookTab::FurnaceSearch,
                BookTab::FurnaceFood,
                BookTab::FurnaceBlocks,
                BookTab::FurnaceMisc
            ]
        );
        assert!(vf.entries.iter().all(|e| matches!(
            e.category,
            BookCategory::FurnaceFood | BookCategory::FurnaceBlocks | BookCategory::FurnaceMisc
        )));
        set_open(RecipeBookType::Furnace, false);

        // Variantes : le fumoir n'affiche que l'onglet nourriture `SMOKER`,
        // le haut-fourneau que les onglets blocs/misc `BLAST_FURNACE`.
        let vsm = {
            set_open(RecipeBookType::Smoker, true);
            view(ContainerKind::Smoker, &inv, &[ItemStack::EMPTY; 9], 0)
                .expect("livre fumoir")
        };
        assert_eq!(vsm.book_type, RecipeBookType::Smoker);
        assert_eq!(
            vsm.tabs,
            vec![BookTab::SmokerSearch, BookTab::SmokerFood]
        );
        assert!(vsm
            .entries
            .iter()
            .all(|e| e.category == BookCategory::SmokerFood));
        set_open(RecipeBookType::Smoker, false);

        let vbf = {
            set_open(RecipeBookType::BlastFurnace, true);
            view(ContainerKind::BlastFurnace, &inv, &[ItemStack::EMPTY; 9], 0)
                .expect("livre haut-fourneau")
        };
        assert_eq!(vbf.book_type, RecipeBookType::BlastFurnace);
        assert_eq!(
            vbf.tabs,
            vec![BookTab::BlastSearch, BookTab::BlastBlocks, BookTab::BlastMisc]
        );
        assert!(vbf.entries.iter().all(|e| matches!(
            e.category,
            BookCategory::BlastBlocks | BookCategory::BlastMisc
        )));
        set_open(RecipeBookType::BlastFurnace, false);
        // Recherche + filtre fabricable.
        set_open(RecipeBookType::Crafting, true);
        set_selected_tab(RecipeBookType::Crafting, BookTab::CraftingSearch);
        set_search("planks");
        let vs = view(ContainerKind::Crafting, &inv, &grid, 3).unwrap();
        assert!(!vs.entries.is_empty());
        assert!(vs
            .entries
            .iter()
            .all(|e| crate::ui::container::stack_display_name(e.result)
                .to_lowercase()
                .contains("planks")));
        set_search("");
        set_search_focused(false);
        // Filtre « fabricable » : inventaire vide → plus aucune entrée.
        assert!(!filter_craftable(RecipeBookType::Crafting));
        assert!(toggle_filter(RecipeBookType::Crafting));
        let vf2 = view(ContainerKind::Crafting, &inv, &grid, 3).unwrap();
        assert!(
            vf2.entries.is_empty(),
            "inventaire vide → rien de fabricable"
        );
        toggle_filter(RecipeBookType::Crafting);
        // Sans recette connue, seul l'onglet recherche est visible.
        reset_session();
        set_open(RecipeBookType::Crafting, true);
        let ve = view(ContainerKind::Crafting, &empty_inventory(), &grid, 3).unwrap();
        assert_eq!(ve.tabs, vec![BookTab::CraftingSearch]);
        assert!(ve.entries.is_empty());
        reset_session();
    }

    /// Catégories par `ContainerKind` : inventaire/établi → crafting, fourneau
    /// → fonte, coffre/hopper → aucun livre.
    #[test]
    fn categories_by_container_kind() {
        assert_eq!(
            RecipeBookType::for_container(ContainerKind::PlayerInventory),
            Some(RecipeBookType::Crafting)
        );
        assert_eq!(
            RecipeBookType::for_container(ContainerKind::Crafting),
            Some(RecipeBookType::Crafting)
        );
        assert_eq!(
            RecipeBookType::for_container(ContainerKind::Furnace),
            Some(RecipeBookType::Furnace)
        );
        assert_eq!(
            RecipeBookType::for_container(ContainerKind::Smoker),
            Some(RecipeBookType::Smoker)
        );
        assert_eq!(
            RecipeBookType::for_container(ContainerKind::BlastFurnace),
            Some(RecipeBookType::BlastFurnace)
        );
        assert_eq!(RecipeBookType::for_container(ContainerKind::Chest), None);
        assert_eq!(RecipeBookType::for_container(ContainerKind::Hopper), None);
        assert_eq!(RecipeBookType::ALL.len(), 6);
        // Chaque type a ses onglets ; la recherche en tête pour les quatre
        // types de craft/cuisson, catégorie unique pour la taille de pierre et
        // la forge (Vanilla `CAMPFIRE`/`STONECUTTER`/`SMITHING` sans onglet de
        // recherche).
        for t in RecipeBookType::ALL {
            let tabs = t.tabs();
            assert!(!tabs.is_empty());
            assert!(tabs.iter().all(|tab| tab.recipe_book_type() == t));
            match t {
                RecipeBookType::Stonecutter => assert_eq!(tabs[0], BookTab::Stonecutter),
                RecipeBookType::Smithing => assert_eq!(tabs[0], BookTab::Smithing),
                _ => assert!(tabs[0].is_search()),
            }
        }
        assert_eq!(
            BookTab::Stonecutter.categories(),
            &[BookCategory::Stonecutter]
        );
        assert_eq!(BookTab::Smithing.categories(), &[BookCategory::Smithing]);
        assert!(BookTab::FurnaceSearch.accepts(BookCategory::FurnaceFood));
        assert!(!BookTab::FurnaceFood.accepts(BookCategory::FurnaceBlocks));
    }

    /// Amorçage : l'inventaire de départ débloque les recettes de ses items,
    /// une seule fois (`seed_if_needed`).
    #[test]
    fn seed_from_inventory_once() {
        data();
        reset_session();
        let mut inv = empty_inventory();
        inv.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 64);
        inv.slots[36] = ItemStack::new(BLOCK_STONE, 64); // armure : ignorée
        assert!(!is_seeded());
        let first = seed_if_needed(&inv);
        assert!(first > 0);
        assert!(is_seeded());
        assert!(is_known(recipe_for("stick.json", "stick")));
        assert_eq!(seed_if_needed(&inv), 0, "amorcé une seule fois");
        // L'armure n'est pas une réserve d'ingrédients (`Inventory.items`).
        let inv2 = {
            let mut i = empty_inventory();
            i.slots[38] = ItemStack::new(BLOCK_STONE, 64);
            i
        };
        reset_session();
        assert_eq!(seed_from_inventory(&inv2), 0, "slot d'armure ignoré");
        reset_session();
    }

    /// Géométrie : panneau 147×166, onglets à −30, grille 4×5, flèches à 137,
    /// décalage du conteneur quand le livre est ouvert et l'écran large.
    #[test]
    fn geometry_matches_vanilla() {
        // Écran 426.67×240 (1280×720 à l'échelle 3) : large (≥ 379).
        let sw = 1280.0;
        let sh = 720.0;
        let scale = 3.0;
        let g = geometry(sw, sh, scale, true);
        // width GUI = 426.67 ; (426.67 − 147)/2 − 86 = 53.83 → ×3.
        let bx = ((sw / scale - IMAGE_WIDTH) / 2.0 - OFFSET_X_POSITION) * scale;
        let by = ((sh / scale - IMAGE_HEIGHT) / 2.0) * scale;
        assert!((g.panel[0] - bx).abs() < 0.01);
        assert!((g.panel[1] - by).abs() < 0.01);
        assert_eq!(g.panel[2], IMAGE_WIDTH * scale);
        assert_eq!(g.panel[3], IMAGE_HEIGHT * scale);
        assert_eq!(
            g.tabs[0],
            [
                bx - 30.0 * scale,
                by + 3.0 * scale,
                35.0 * scale,
                27.0 * scale
            ]
        );
        assert_eq!(
            g.search,
            [
                bx + 25.0 * scale,
                by + 13.0 * scale,
                81.0 * scale,
                14.0 * scale
            ]
        );
        assert_eq!(
            g.filter,
            [
                bx + 110.0 * scale,
                by + 12.0 * scale,
                26.0 * scale,
                16.0 * scale
            ]
        );
        assert_eq!(g.grid.len(), ITEMS_PER_PAGE);
        assert_eq!(
            g.grid[0],
            [
                bx + 11.0 * scale,
                by + 31.0 * scale,
                25.0 * scale,
                25.0 * scale
            ]
        );
        assert_eq!(
            g.grid[4],
            [
                bx + 11.0 * scale + 4.0 * 25.0 * scale,
                by + 31.0 * scale,
                25.0 * scale,
                25.0 * scale
            ]
        );
        assert_eq!(
            g.grid[5],
            [
                bx + 11.0 * scale,
                by + 31.0 * scale + 25.0 * scale,
                25.0 * scale,
                25.0 * scale
            ]
        );
        assert_eq!(
            g.prev,
            [
                bx + 38.0 * scale,
                by + 137.0 * scale,
                12.0 * scale,
                17.0 * scale
            ]
        );
        assert_eq!(
            g.next,
            [
                bx + 93.0 * scale,
                by + 137.0 * scale,
                12.0 * scale,
                17.0 * scale
            ]
        );
        assert_eq!(g.page_text, [bx + 73.0 * scale, by + 141.0 * scale]);
        // Livre fermé : livre centré, conteneur non décalé.
        assert_eq!(x_offset(sw, scale, false), 0.0);
        assert_eq!(container_shift(sw, scale, false), 0.0);
        assert_eq!(container_shift(sw, scale, true), CONTAINER_SHIFT);
        // Écran étroit (< 379 GUI) : pas de décalage, livre centré.
        assert!(is_narrow(320.0, 1.0));
        assert_eq!(x_offset(320.0, 1.0, true), 0.0);
        assert_eq!(container_shift(320.0, 1.0, true), 0.0);
        let g = geometry(320.0, 240.0, 1.0, true);
        assert_eq!(g.panel[0], (320.0 - IMAGE_WIDTH) / 2.0);
        assert_eq!(g.panel[1], (240.0 - IMAGE_HEIGHT) / 2.0);
        // Bouton livre : `CraftingScreen` (`leftPos + 5`, `hauteur/2 − 49`,
        // 20×18) ; l'inventaire et le fourneau ont leur propre position.
        assert_eq!(
            book_button_rect(ContainerKind::Crafting, 100.0, 240.0, 1.0),
            Some([105.0, 71.0, BOOK_BUTTON_SIZE, BOOK_BUTTON_HEIGHT])
        );
        assert_eq!(
            book_button_rect(ContainerKind::PlayerInventory, 100.0, 240.0, 1.0),
            Some([204.0, 98.0, BOOK_BUTTON_SIZE, BOOK_BUTTON_HEIGHT])
        );
        assert_eq!(
            book_button_rect(ContainerKind::Furnace, 100.0, 240.0, 1.0),
            Some([120.0, 71.0, BOOK_BUTTON_SIZE, BOOK_BUTTON_HEIGHT])
        );
        assert_eq!(
            book_button_rect(ContainerKind::Chest, 100.0, 240.0, 1.0),
            None
        );
    }

    /// Recherche : saisie limitée à 50 caractères, focus requis, retour arrière.
    #[test]
    fn search_field_behaviour() {
        reset_session();
        assert!(!search_push("abc"), "sans focus, ignoré");
        set_search_focused(true);
        assert!(search_push("abc"));
        assert_eq!(search(), "abc");
        assert!(search_backspace());
        assert_eq!(search(), "ab");
        let long = "x".repeat(80);
        search_push(&long);
        assert_eq!(search().chars().count(), SEARCH_MAX_LEN);
        set_search("");
        set_search_focused(false);
    }

    /// Persistance native (`progress.json`) : recettes connues + réglages des
    /// quatre livres (crafting/furnace/blast_furnace/smoker), recherche et
    /// filtre survivent au JSON ; `load_saved` remplace l'état et ignore les
    /// références inconnues.
    #[test]
    fn saved_recipe_book_roundtrip_et_reset() {
        data();
        reset_session();
        let planks = recipe_for("oak_planks.json", "oak_planks");
        let stick = recipe_for("stick.json", "stick");
        learn(planks);
        learn(stick);
        set_open(RecipeBookType::Crafting, true);
        set_selected_tab(RecipeBookType::Crafting, BookTab::CraftingBuilding);
        toggle_filter(RecipeBookType::Crafting);
        set_open(RecipeBookType::Furnace, true);
        set_selected_tab(RecipeBookType::Furnace, BookTab::FurnaceFood);
        toggle_filter(RecipeBookType::Furnace);
        set_open(RecipeBookType::BlastFurnace, true);
        set_selected_tab(RecipeBookType::BlastFurnace, BookTab::BlastBlocks);
        set_open(RecipeBookType::Smoker, true);
        set_selected_tab(RecipeBookType::Smoker, BookTab::SmokerFood);
        toggle_filter(RecipeBookType::Smoker);
        set_search("plan");
        set_page(RecipeBookType::Crafting, 1);
        set_search_focused(true);

        let saved = to_saved();
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::saves::SavedRecipeBook = serde_json::from_str(&json).unwrap();
        assert_eq!(back, saved);

        reset_session();
        assert!(!is_known(planks) && !is_known(stick));
        assert!(!is_open(RecipeBookType::Crafting));
        assert!(!is_seeded());
        assert_eq!(load_saved(&back), 2);
        assert!(is_known(planks) && is_known(stick));
        assert!(is_seeded());
        assert!(is_open(RecipeBookType::Crafting));
        assert!(is_open(RecipeBookType::Furnace));
        assert!(is_open(RecipeBookType::BlastFurnace));
        assert!(is_open(RecipeBookType::Smoker));
        assert_eq!(selected_tab(RecipeBookType::Crafting), BookTab::CraftingBuilding);
        assert_eq!(selected_tab(RecipeBookType::Furnace), BookTab::FurnaceFood);
        assert_eq!(
            selected_tab(RecipeBookType::BlastFurnace),
            BookTab::BlastBlocks
        );
        assert_eq!(selected_tab(RecipeBookType::Smoker), BookTab::SmokerFood);
        assert_eq!(page(RecipeBookType::Crafting), 1);
        assert!(filter_craftable(RecipeBookType::Crafting));
        assert!(filter_craftable(RecipeBookType::Furnace));
        assert!(!filter_craftable(RecipeBookType::BlastFurnace));
        assert!(filter_craftable(RecipeBookType::Smoker));
        assert_eq!(search(), "plan");
        assert!(search_focused());

        // Référence inconnue / onglet invalide : ignorés sans panique.
        let bogus = crate::saves::SavedRecipeBook {
            known: vec![crate::saves::SavedRecipeRef {
                kind: "inconnu".into(),
                index: 99,
                source: None,
            }],
            tab: vec!["furnace_food".into()],
            ..crate::saves::SavedRecipeBook::default()
        };
        assert_eq!(load_saved(&bogus), 0);
        assert_eq!(selected_tab(RecipeBookType::Crafting), BookTab::CraftingSearch);
        reset_session();
    }
}
