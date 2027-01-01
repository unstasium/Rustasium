// container/mod.rs - Fenêtres de conteneur style Vanilla (inventaire joueur,
// établi, fourneau, coffre, hopper, stations artisanales).
//
// Portage de la logique de `InventoryMenu.java` (grille de craft 2x2 du joueur),
// `CraftingMenu.java` (établi 3x3), `AbstractFurnaceMenu.java` (fourneau),
// `ChestMenu.java` (coffre simple 3×9 / double 6×9), `HopperMenu.java`
// (hopper 5 slots) et des menus de stations (`stations.rs`) : table
// d'enchantement, alambic, tailleur de pierre, table de forge, enclume, meule,
// métier à tisser et table de cartographie, ainsi
// que du comportement de clic de `AbstractContainerMenu` / `Slot` (Minecraft
// Java 1.20.1) :
//   · clic gauche/droit (`ClickType.PICKUP`) ;
//   · **shift-clic** (`ClickType.QUICK_MOVE` → `quickMoveStack`) ;
//   · **touches 1-9** (`ClickType.SWAP`, échange avec la hotbar) ;
//   · **clic hors fenêtre** (`slotId -999` : gauche = jette la pile portée,
//     droite = jette un item).
//
// Le joueur possède UN inventaire (`Inventory`, 41 slots) ; un `Container` ajoute
// une grille de craft temporaire (2x2 ou 3x3), son slot de résultat, les trois
// slots d'un fourneau, les 27/54 slots d'un coffre ou les 5 slots d'un hopper,
// plus l'item actuellement « tenu » par le curseur de la souris (comme
// `AbstractContainerMenu.carried`).

pub mod anvil;
pub mod beacon;
pub mod brewing;
pub mod bundle;
pub mod cartography;
pub mod creative;
pub mod creative_hotbars;
pub mod decorated_pot;
pub mod enchanting;
pub mod furnace;
pub mod grindstone;
pub mod loom;
pub mod merchant;
pub mod recipe;
pub mod recipe_book;
pub mod shield;
pub mod smithing;
pub mod special_recipes;
pub mod stations;
pub mod stonecutter;
pub mod suspicious_stew;

pub use creative::{CreativeState, CreativeTab, CREATIVE_TAB_COUNT, GRID_COLS, GRID_ROWS};
pub use creative_hotbars::{HotbarManager, SavedHotbar};
pub use beacon::BeaconMenuState;
pub use furnace::{FurnaceKind, FurnaceState, SLOT_FUEL, SLOT_INPUT, SLOT_RESULT};
pub use merchant::{MerchantState, MERCHANT_TEXTURE, VISIBLE_TRADES};
pub use recipe::find_recipe;
pub use recipe_book::{
    BookTab, GhostRecipe, RecipeBookState, RecipeBookType, RECIPE_BOOK_TEXTURE,
    RECIPE_BUTTON_TEXTURE,
};

use crate::container::brewing::BrewedPotion;
use std::cell::Cell;

thread_local! {
    /// Règle de jeu `doLimitedCrafting` (Vanilla `RULE_LIMITED_CRAFTING`) :
    /// quand vraie, le résultat d'une recette façonnée/sans forme n'apparaît
    /// que si la recette est débloquée dans le livre (`RecipeHolder.
    /// setRecipeUsed`). Les recettes spéciales (`CustomRecipe`) ne sont pas
    /// concernées. Synchronisée par l'app depuis `gamerules`.
    static LIMITED_CRAFTING: Cell<bool> = const { Cell::new(false) };
}

/// Publie la règle `doLimitedCrafting` (thread local, un seul joueur local).
pub fn set_limited_crafting(enabled: bool) {
    LIMITED_CRAFTING.with(|cell| cell.set(enabled));
}

/// Règle `doLimitedCrafting` courante.
pub fn limited_crafting() -> bool {
    LIMITED_CRAFTING.with(|cell| cell.get())
}

use crate::inventory::{Inventory, ItemStack};
use crate::minecraft_data::ItemMeta;
use crate::world::block_entity::{
    self, ender_chest, shulker_box, BarrelState, BlockEntity, ChestState, DispenserState,
    HopperState, Pos, ShulkerBoxState, SignState, BARREL_SLOTS, DISPENSER_SLOTS,
    SHULKER_BOX_SLOTS,
};
use std::time::{Duration, Instant};

// ────────────── Métadonnées latérales des block entities ──────────────
//
// Les états de block entity (`ChestState`, `HopperState`, `FurnaceState`…) sont
// hors du périmètre d'écriture de ce lot : pour que les enchantements/noms/trims
// d'un item rangé dans un coffre survivent à la fermeture **et** à l'export
// Java, une table latérale globale indexée par position garde un `ItemMeta` par
// slot. Elle est alimentée à l'import Java, à la fermeture du menu et au tick
// (aller-retour registre ↔ `Container`).
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

static BLOCK_ENTITY_META: OnceLock<Mutex<HashMap<Pos, Vec<Option<ItemMeta>>>>> = OnceLock::new();

fn block_entity_meta_registry() -> &'static Mutex<HashMap<Pos, Vec<Option<ItemMeta>>>> {
    BLOCK_ENTITY_META.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Remplace les métadonnées de tous les slots d'un block entity.
pub fn store_block_entity_meta(pos: Pos, metas: Vec<Option<ItemMeta>>) {
    if let Ok(mut registry) = block_entity_meta_registry().lock() {
        registry.insert(pos, metas);
    }
}

/// Métadonnées d'un block entity, si elles ont été importées/stockées.
pub fn take_block_entity_meta(pos: Pos) -> Option<Vec<Option<ItemMeta>>> {
    block_entity_meta_registry()
        .lock()
        .ok()
        .and_then(|mut registry| registry.remove(&pos))
}

/// Copie des métadonnées d'un block entity (`None` si aucune table connue).
pub fn block_entity_meta_at(pos: Pos) -> Option<Vec<Option<ItemMeta>>> {
    block_entity_meta_registry()
        .lock()
        .ok()
        .and_then(|registry| registry.get(&pos).cloned())
}

/// Oublie les métadonnées d'un block entity (bloc cassé/remplacé).
pub fn clear_block_entity_meta(pos: Pos) {
    if let Ok(mut registry) = block_entity_meta_registry().lock() {
        registry.remove(&pos);
    }
}

/// Vide toute la table latérale (import d'une nouvelle dimension/monde).
pub fn clear_all_block_entity_meta() {
    if let Ok(mut registry) = block_entity_meta_registry().lock() {
        registry.clear();
    }
}

/// Type de fenêtre ouverte.
///
/// **Tonneau et panneau réutilisent des variantes existantes** (les `match`
/// exhaustifs d'autres modules — `RecipeBookType::for_container`,
/// `statistics::container_kind_id` — sont hors périmètre d'écriture) :
///   · tonneau → `Chest` (`BarrelBlockEntity.createMenu` = `ChestMenu.
///     threeRows`, mêmes règles de clic ; `Container::barrel` porte l'état) ;
///   · panneau → `Hopper` (fenêtre sans livre ni grille ; `Container::sign`
///     porte l'écran de saisie, dessiné par `ui::container::draw_container`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ContainerKind {
    /// `InventoryMenu` : inventaire du joueur avec grille de craft 2x2.
    PlayerInventory,
    /// `CraftingMenu` : établi avec grille de craft 3x3.
    Crafting,
    /// `AbstractFurnaceMenu` / `FurnaceMenu` : fourneau (entrée, carburant,
    /// résultat ; recettes `smelting`, 200 ticks).
    Furnace,
    /// `SmokerMenu` : fumoir (même grille que le fourneau ; recettes
    /// `smoking`, 100 ticks, carburant consumé deux fois plus vite).
    Smoker,
    /// `BlastFurnaceMenu` : haut-fourneau (même grille que le fourneau ;
    /// recettes `blasting`, 100 ticks, carburant consumé deux fois plus vite).
    BlastFurnace,
    /// `ChestMenu` : coffre 3×9 (simple) ou 6×9 (double coffre) — et tonneau.
    Chest,
    /// `ShulkerBoxMenu` : boîte de shulker 3×9 (`shulker_box.png`, 176×167,
    /// inventaire joueur 1 px plus haut qu'un coffre). Le coffre de l'Ender
    /// réutilise `Chest` (même `ChestMenu.threeRows`, `generic_54.png`).
    ShulkerBox,
    /// `HopperMenu` : hopper 5 slots — et éditeur de panneau.
    Hopper,
    /// `DispenserMenu` : distributeur/goutteur, grille machine 3×3 (9 slots)
    /// + inventaire joueur (`dispenser.png`).
    Dispenser,
    /// `EnchantmentMenu` : table d'enchantement (item + lapis + 3 offres).
    Enchanting,
    /// `BrewingStandMenu` : alambic (3 fioles + ingrédient + carburant).
    Brewing,
    /// `StonecutterMenu` : tailleur de pierre (entrée + résultat + recettes).
    Stonecutter,
    /// `SmithingMenu` : table de forge (modèle + base + addition + résultat).
    Smithing,
    /// `AnvilMenu` : enclume (gauche + droite + résultat).
    Anvil,
    /// `GrindstoneMenu` : meule (item + second item + résultat).
    Grindstone,
    /// `LoomMenu` : métier à tisser (bannière + teinture + motif + résultat).
    Loom,
    /// `CartographyTableMenu` : table de cartographie (carte + addition +
    /// résultat).
    CartographyTable,
    /// `MerchantMenu` : commerce de villageois (2 paiements + résultat,
    /// liste d'offres défilante).
    Villager,
    /// `BeaconMenu` : balise (slot de paiement + boutons d'effets).
    Beacon,
    /// `HorseInventoryMenu` : selle + armure + coffre 3×5 (`horse.png`).
    Horse,
}

/// État du menu `HorseInventoryMenu` (`HorseInventoryMenu.java:17-64`).
///
/// Slots : `0` selle (`INV_SLOT_SADDLE`), `1` armure (`INV_SLOT_ARMOR`), puis
/// `2..17` le coffre **3 rangées × 5 colonnes** (`getInventoryColumns` = 5),
/// soit 15 slots — le menu n'en crée que si `hasChest`.
#[derive(Clone, Debug, PartialEq)]
pub struct HorseState {
    pub saddle: ItemStack,
    pub armor: ItemStack,
    /// 15 piles de stockage (`AbstractChestedHorse.getInventorySize` = 17).
    pub storage: Vec<ItemStack>,
    pub has_chest: bool,
    pub saddleable: bool,
    pub can_wear_armor: bool,
    /// `AbstractChestedHorse.getInventoryColumns()` : 5 pour âne/mule,
    /// `Strength` (1..=5) pour un lama (`HorseInventoryMenu` : 3 rangées de
    /// `columns` slots).
    pub columns: usize,
    /// Vrai pour un lama : le slot « armure » accepte un tapis
    /// (`Llama.isArmor` = `ItemTags.WOOL_CARPETS`) et affiche l'icône tapis.
    pub is_llama: bool,
    /// Nom affiché (`AbstractHorse.getDisplayName`).
    pub name: String,
}

impl Default for HorseState {
    fn default() -> Self {
        Self {
            saddle: ItemStack::EMPTY,
            armor: ItemStack::EMPTY,
            storage: vec![ItemStack::EMPTY; crate::world::vehicle::HORSE_STORAGE_SLOTS],
            has_chest: false,
            saddleable: true,
            can_wear_armor: true,
            columns: crate::world::vehicle::HORSE_CHEST_COLUMNS,
            is_llama: false,
            name: "Horse".to_string(),
        }
    }
}

/// Couleur de tapis depuis un nom d'item (`red_carpet`, `light_blue_carpet`…).
fn carpet_color_from_name(name: &str) -> Option<crate::render::entity::variants::SheepColor> {
    use crate::render::entity::variants::SheepColor;
    let color = match name.strip_prefix("minecraft:").unwrap_or(name).strip_suffix("_carpet")? {
        "white" => SheepColor::White,
        "orange" => SheepColor::Orange,
        "magenta" => SheepColor::Magenta,
        "light_blue" => SheepColor::LightBlue,
        "yellow" => SheepColor::Yellow,
        "lime" => SheepColor::Lime,
        "pink" => SheepColor::Pink,
        "gray" => SheepColor::Gray,
        "light_gray" => SheepColor::LightGray,
        "cyan" => SheepColor::Cyan,
        "purple" => SheepColor::Purple,
        "blue" => SheepColor::Blue,
        "brown" => SheepColor::Brown,
        "green" => SheepColor::Green,
        "red" => SheepColor::Red,
        "black" => SheepColor::Black,
        _ => return None,
    };
    Some(color)
}

fn item_name_of_stack(stack: ItemStack) -> String {
    if stack.is_empty() {
        String::new()
    } else if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
            .unwrap_or("")
            .to_string()
    } else {
        crate::minecraft_data::block_name(stack.id).to_string()
    }
}

impl HorseState {
    /// Construit l'état `HorseInventoryMenu` d'une monture du moteur
    /// (`HorseInventoryScreen`/`HorseInventoryMenu` : selle, armure ou tapis
    /// de lama, coffre de `3 × getInventoryColumns()` slots, `Strength` pour
    /// un lama).
    pub fn from_mob(mob: &crate::entity::mob::Mob) -> Self {
        use crate::render::entity::variants::{
            HorseArmor, LlamaDecor,
        };
        use crate::entity::registry::MobKind;
        let is_llama = matches!(mob.kind, MobKind::Llama | MobKind::TraderLlama);
        let columns = mob.horse_storage_columns();
        let mut storage = mob.horse_storage.clone();
        storage.resize(columns * 3, ItemStack::EMPTY);
        let saddle = if mob.horse_saddled {
            crate::minecraft_data::item_id_by_name("saddle")
                .and_then(|id| u16::try_from(id).ok())
                .map(|id| ItemStack::new(id, 1))
                .unwrap_or(ItemStack::EMPTY)
        } else {
            ItemStack::EMPTY
        };
        let armor = if is_llama {
            match mob.variants.llama_decor {
                Some(LlamaDecor::Carpet(color)) => {
                    let name = format!(
                        "{}_carpet",
                        color.wool_name().trim_end_matches("_wool")
                    );
                    crate::minecraft_data::item_id_by_name(&name)
                        .and_then(|id| u16::try_from(id).ok())
                        .map(|id| ItemStack::new_item(id, 1))
                        .unwrap_or(ItemStack::EMPTY)
                }
                _ => ItemStack::EMPTY,
            }
        } else {
            mob.variants
                .horse_armor
                .and_then(|a| {
                    let name = match a {
                        HorseArmor::Leather => "leather_horse_armor",
                        HorseArmor::Iron => "iron_horse_armor",
                        HorseArmor::Gold => "golden_horse_armor",
                        HorseArmor::Diamond => "diamond_horse_armor",
                    };
                    crate::minecraft_data::item_id_by_name(name)
                })
                .and_then(|id| u16::try_from(id).ok())
                .map(|id| ItemStack::new(id, 1))
                .unwrap_or(ItemStack::EMPTY)
        };
        Self {
            saddle,
            armor,
            storage,
            has_chest: mob.horse_chest,
            saddleable: mob.is_horse_saddleable(),
            can_wear_armor: mob.kind == MobKind::Horse || is_llama,
            columns,
            is_llama,
            name: mob.kind.display_name().to_string(),
        }
    }

    /// Réécrit l'état du menu dans la monture (`HorseInventoryMenu.removed` /
    /// `containerChanged` → inventaire `AbstractHorse`) : selle, stockage,
    /// armure de cheval ou tapis de lama (`Swag`).
    pub fn sync_to_mob(&self, mob: &mut crate::entity::mob::Mob) {
        use crate::render::entity::variants::{
            HorseArmor, LlamaDecor,
        };
        use crate::entity::registry::MobKind;
        mob.horse_saddled = !self.saddle.is_empty();
        mob.horse_storage.clone_from(&self.storage);
        if self.is_llama || matches!(mob.kind, MobKind::Llama | MobKind::TraderLlama) {
            if self.armor.is_empty() {
                if matches!(mob.variants.llama_decor, Some(LlamaDecor::Carpet(_))) {
                    mob.variants.llama_decor = if mob.kind == MobKind::TraderLlama {
                        Some(LlamaDecor::Trader)
                    } else {
                        None
                    };
                }
            } else {
                let name = item_name_of_stack(self.armor);
                if let Some(color) = carpet_color_from_name(&name) {
                    mob.variants.llama_decor = Some(LlamaDecor::Carpet(color));
                }
            }
        } else {
            mob.variants.horse_armor = if self.armor.is_empty() {
                None
            } else {
                let name = item_name_of_stack(self.armor);
                match name.as_str() {
                    "leather_horse_armor" => Some(HorseArmor::Leather),
                    "iron_horse_armor" => Some(HorseArmor::Iron),
                    "golden_horse_armor" | "gold_horse_armor" => Some(HorseArmor::Gold),
                    "diamond_horse_armor" => Some(HorseArmor::Diamond),
                    _ => None,
                }
            };
        }
    }
}

impl ContainerKind {
    /// Alias Vanilla 1.20.1 de [`ContainerKind::Villager`] (l'écran
    /// `MerchantScreen` et son menu `MerchantMenu`).
    #[allow(non_upper_case_globals)]
    pub const Merchant: ContainerKind = ContainerKind::Villager;
}

/// Nom Vanilla d'une pile (`item_name` pour un item, `block_name` sinon).
fn item_name_of(stack: ItemStack) -> &'static str {
    if stack.is_empty() {
        ""
    } else if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    }
}

/// Traduction `en_us` d'une clé avec repli littéral (`container.crafting`…).
fn lang_or(key: &str, fallback: &str) -> String {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
}

impl ContainerKind {
    /// Variante de fourneau de cette fenêtre (`ContainerKind::Furnace` /
    /// `Smoker` / `BlastFurnace`), `None` pour les autres menus.
    pub fn furnace_kind(self) -> Option<furnace::FurnaceKind> {
        match self {
            ContainerKind::Furnace => Some(furnace::FurnaceKind::Furnace),
            ContainerKind::Smoker => Some(furnace::FurnaceKind::Smoker),
            ContainerKind::BlastFurnace => Some(furnace::FurnaceKind::BlastFurnace),
            _ => None,
        }
    }

    /// Vrai pour les trois fenêtres de fourneau (`AbstractFurnaceMenu`).
    pub fn is_furnace(self) -> bool {
        self.furnace_kind().is_some()
    }

    /// Dimension de la grille de craft (2 pour le joueur, 3 pour l'établi, 0
    /// pour les fenêtres de block entity).
    pub fn grid_dim(self) -> usize {
        match self {
            ContainerKind::PlayerInventory => 2,
            ContainerKind::Crafting => 3,
            ContainerKind::Furnace
            | ContainerKind::Smoker
            | ContainerKind::BlastFurnace
            | ContainerKind::Chest
            | ContainerKind::ShulkerBox
            | ContainerKind::Hopper
            | ContainerKind::Dispenser => 0,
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
            | ContainerKind::Horse => 0,
        }
    }

    /// Nom d'atlas du fond GUI Vanilla (`gui/container/*.png`).
    ///
    /// `generic_54.png` est le fond commun des `ChestMenu` (3×9 et 6×9,
    /// `ContainerScreen.renderBg`) ; `hopper.png` celui du `HopperMenu`.
    pub fn texture(self) -> &'static str {
        match self {
            ContainerKind::PlayerInventory => "minecraft_textures_gui_container_inventory",
            ContainerKind::Crafting => "minecraft_textures_gui_container_crafting_table",
            ContainerKind::Furnace => "minecraft_textures_gui_container_furnace",
            ContainerKind::Smoker => "minecraft_textures_gui_container_smoker",
            ContainerKind::BlastFurnace => {
                "minecraft_textures_gui_container_blast_furnace"
            }
            ContainerKind::Chest => "minecraft_textures_gui_container_generic_54",
            ContainerKind::ShulkerBox => "minecraft_textures_gui_container_shulker_box",
            ContainerKind::Hopper => "minecraft_textures_gui_container_hopper",
            ContainerKind::Dispenser => "minecraft_textures_gui_container_dispenser",
            ContainerKind::Enchanting => "minecraft_textures_gui_container_enchanting_table",
            ContainerKind::Brewing => "minecraft_textures_gui_container_brewing_stand",
            ContainerKind::Stonecutter => "minecraft_textures_gui_container_stonecutter",
            ContainerKind::Smithing => "minecraft_textures_gui_container_smithing",
            ContainerKind::Anvil => "minecraft_textures_gui_container_anvil",
            ContainerKind::Grindstone => "minecraft_textures_gui_container_grindstone",
            ContainerKind::Loom => "minecraft_textures_gui_container_loom",
            ContainerKind::CartographyTable => {
                "minecraft_textures_gui_container_cartography_table"
            }
            ContainerKind::Villager => MERCHANT_TEXTURE,
            ContainerKind::Beacon => "minecraft_textures_gui_container_beacon",
            ContainerKind::Horse => "minecraft_textures_gui_container_horse",
        }
    }

    /// Dimensions du fond en pixels GUI Vanilla : 176×166 pour l'inventaire,
    /// l'établi et le fourneau ; 176×(114 + rangées×18) pour un coffre
    /// (`ContainerScreen` : 168 en simple, 222 en double) ; 176×133 pour le
    /// hopper (`HopperScreen`).
    pub fn gui_width(self) -> f32 {
        match self {
            // `MerchantScreen` : `imageWidth = 276` (liste à gauche).
            ContainerKind::Villager => 276.0,
            // `BeaconScreen` : `imageWidth = 230`.
            ContainerKind::Beacon => 230.0,
            _ => 176.0,
        }
    }
    pub fn gui_height(self) -> f32 {
        self.gui_height_double(false)
    }

    /// Hauteur du fond, avec la variante double coffre (`ContainerScreen` :
    /// `114 + rows * 18`).
    pub fn gui_height_double(self, double_chest: bool) -> f32 {
        match self {
            ContainerKind::Chest if double_chest => 222.0,
            ContainerKind::Chest => 168.0,
            // `ShulkerBoxScreen` : `++this.imageHeight` (166 → 167).
            ContainerKind::ShulkerBox => 167.0,
            ContainerKind::Hopper => 133.0,
            // `BeaconScreen` : `imageHeight = 219`.
            ContainerKind::Beacon => 219.0,
            _ => 166.0,
        }
    }

    /// Titre de la fenêtre (`container.crafting` / `container.furnace` /
    /// `container.chest` / `container.hopper`) : `InventoryScreen` et
    /// `CraftingScreen` passent tous deux
    /// `Component.translatable("container.crafting")`.
    pub fn title(self) -> String {
        self.title_double(false)
    }

    /// Titre, avec la variante double coffre (`container.chestDouble`).
    pub fn title_double(self, double_chest: bool) -> String {
        match self {
            ContainerKind::PlayerInventory | ContainerKind::Crafting => {
                lang_or("container.crafting", "Crafting")
            }
            ContainerKind::Furnace => lang_or("container.furnace", "Furnace"),
            ContainerKind::Smoker => lang_or("container.smoker", "Smoker"),
            ContainerKind::BlastFurnace => {
                lang_or("container.blast_furnace", "Blast Furnace")
            }
            ContainerKind::Chest if double_chest => lang_or("container.chestDouble", "Large Chest"),
            ContainerKind::Chest => lang_or("container.chest", "Chest"),
            ContainerKind::ShulkerBox => lang_or("container.shulkerBox", "Shulker Box"),
            ContainerKind::Hopper => lang_or("container.hopper", "Item Hopper"),
            // `DispenserBlockEntity.getDefaultName` ; le goutteur override via
            // `container_title` (`container.dropper`).
            ContainerKind::Dispenser => lang_or("container.dispenser", "Dispenser"),
            ContainerKind::Enchanting => lang_or("container.enchant", "Enchant"),
            ContainerKind::Brewing => lang_or("container.brewing", "Brewing Stand"),
            ContainerKind::Stonecutter => lang_or("container.stonecutter", "Stonecutter"),
            ContainerKind::Smithing => lang_or("container.upgrade", "Upgrade Gear"),
            // `AnvilScreen` utilise `container.repair` (« Repair & Name »).
            ContainerKind::Anvil => lang_or("container.repair", "Repair & Name"),
            ContainerKind::Grindstone => {
                lang_or("container.grindstone_title", "Repair & Disenchant")
            }
            ContainerKind::Loom => lang_or("container.loom", "Loom"),
            ContainerKind::CartographyTable => {
                lang_or("container.cartography_table", "Cartography Table")
            }
            // En-tête de la liste (`MerchantScreen.TRADES_LABEL`) ; le nom du
            // métier est dessiné à droite par `ui::container`.
            ContainerKind::Villager => lang_or("merchant.trades", "Trades"),
            ContainerKind::Beacon => lang_or("container.beacon", "Beacon"),
            // `HorseInventoryScreen` passe `horse.getDisplayName()` : le nom de
            // l'entité, pas une clé de traduction.
            ContainerKind::Horse => "Horse".to_string(),
        }
    }

    /// Décalage du texte de titre (`AbstractContainerScreen.titleLabelX`) :
    /// `InventoryScreen` = 97, `CraftingScreen.init` = 29, `AbstractFurnaceScreen`
    /// = `(imageWidth − font.width(title)) / 2`, centrage mesuré au rendu par
    /// [`crate::ui::container::title_pos`] (64 pour le titre anglais de repli) ;
    /// les écrans de coffre et de hopper gardent le défaut de
    /// `AbstractContainerScreen` (8).
    pub fn title_x(self) -> f32 {
        match self {
            ContainerKind::PlayerInventory => 97.0,
            ContainerKind::Crafting => 29.0,
            // `DispenserScreen.init` centre aussi le titre sur sa largeur
            // mesurée (`title_pos`) ; 64 = repli pour « Dispenser ».
            ContainerKind::Furnace
            | ContainerKind::Smoker
            | ContainerKind::BlastFurnace
            | ContainerKind::Dispenser => 64.0,
            ContainerKind::Chest | ContainerKind::ShulkerBox | ContainerKind::Hopper => 8.0,
            // `EnchantmentScreen`, `BrewingStandScreen` (recentré au rendu),
            // meule, métier à tisser et cartographie gardent le défaut (8).
            ContainerKind::Enchanting => 8.0,
            // `AnvilScreen` : `titleLabelX = 60` ; `SmithingScreen` : 44.
            ContainerKind::Anvil => 60.0,
            ContainerKind::Smithing => 44.0,
            ContainerKind::Brewing | ContainerKind::Stonecutter => 8.0,
            ContainerKind::Grindstone | ContainerKind::Loom | ContainerKind::CartographyTable => {
                8.0
            }
            // « Trades » est centré dans la colonne gauche de 99 px
            // (`5 − font.width/2 + 48`, `MerchantScreen.renderLabels`).
            ContainerKind::Villager => 5.0,
            // `BeaconScreen.renderLabels` ne dessine pas de titre.
            ContainerKind::Beacon => 8.0,
            ContainerKind::Horse => 8.0,
        }
    }

    /// Ordonnée du titre (`titleLabelY`) : `LoomScreen` et
    /// `CartographyTableScreen` font `titleLabelY -= 2` (4) ; `StonecutterScreen`
    /// le décrémente (5) ; `SmithingScreen` le fixe à 15 ; les autres gardent 6.
    pub fn title_y(self) -> f32 {
        match self {
            ContainerKind::Loom | ContainerKind::CartographyTable => 4.0,
            ContainerKind::Stonecutter => 5.0,
            ContainerKind::Smithing => 15.0,
            _ => 6.0,
        }
    }

    /// Décalage du libellé « Inventory » (`inventoryLabelX` = 8).
    pub fn inventory_label_x(self) -> f32 {
        match self {
            ContainerKind::Villager => 107.0,
            _ => 8.0,
        }
    }

    /// Ordonnée du libellé « Inventory » (`inventoryLabelY = imageHeight − 94`).
    pub fn inventory_label_y(self) -> f32 {
        self.inventory_label_y_double(false)
    }

    /// Ordonnée du libellé, avec la variante double coffre.
    pub fn inventory_label_y_double(self, double_chest: bool) -> f32 {
        self.gui_height_double(double_chest) - 94.0
    }
}

/// Référence à un slot cliquable, utilisée par le layout GUI et la logique de clic.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotRef {
    /// Slot de l'inventaire du joueur (0..=40, layout `Inventory.slots`).
    Player(usize),
    /// Slot de la grille de craft (0..dim*dim).
    Craft(usize),
    /// Slot de résultat de craft (lecture seule).
    Result,
    /// Slot du fourneau : 0 = entrée, 1 = carburant, 2 = résultat (lecture seule).
    Furnace(usize),
    /// Slot du coffre (0..27 simple, 0..54 double coffre).
    Chest(usize),
    /// Slot du hopper (0..5).
    Hopper(usize),
    /// Slot de la grille 3×3 d'un distributeur/goutteur (0..9).
    Dispenser(usize),
    /// Table d'enchantement : item à enchanter.
    EnchantItem,
    /// Table d'enchantement : lapis-lazuli.
    EnchantLapis,
    /// Table d'enchantement : offre `0..3` (bouton Vanilla).
    EnchantOffer(usize),
    /// Alambic : `0..=2` fioles, `3` ingrédient, `4` carburant.
    Brew(usize),
    /// Tailleur de pierre : entrée.
    StonecutterInput,
    /// Tailleur de pierre : résultat (lecture seule).
    StonecutterResult,
    /// Tailleur de pierre : recette affichée `i` de la liste.
    StonecutterRecipe(usize),
    /// Table de forge : `0` modèle, `1` base, `2` addition, `3` résultat.
    Smithing(usize),
    /// Enclume : entrée de gauche.
    AnvilLeft,
    /// Enclume : entrée de droite.
    AnvilRight,
    /// Enclume : résultat (lecture seule, débite les niveaux).
    AnvilResult,
    /// Meule : `0` item, `1` second item, `2` résultat (lecture seule).
    Grindstone(usize),
    /// Métier à tisser : `0` bannière, `1` teinture, `2` motif, `3` résultat.
    Loom(usize),
    /// Métier à tisser : motif `i` de la grille 4×4 (bouton, pas un slot).
    LoomPattern(usize),
    /// Table de cartographie : `0` carte, `1` addition, `2` résultat.
    Cartography(usize),
    /// Villageois : paiement 1 (`PAYMENT1_SLOT`, index 0) ou paiement 2
    /// (`PAYMENT2_SLOT`, index 1).
    VillagerInput(usize),
    /// Villageois : résultat (lecture seule, dérivé du paiement).
    VillagerResult,
    /// Villageois : ligne d'offre `i` de la liste (bouton
    /// `MerchantScreen.TradeOfferButton`, pas un slot du menu).
    VillagerOffer(usize),
    /// Balise : slot de paiement (`BeaconMenu.PAYMENT_SLOT`).
    BeaconPayment,
    /// Balise : bouton d'effet `(ligne, colonne)` de `BEACON_EFFECTS`
    /// (`BeaconScreen.BeaconPowerButton`).
    BeaconEffect(usize, usize),
    /// Balise : bouton « amplifier » (effet primaire en secondaire,
    /// `BeaconUpgradePowerButton`).
    BeaconUpgrade,
    /// Balise : bouton « Done » (`BeaconConfirmButton`).
    BeaconConfirm,
    /// Balise : bouton « Cancel » (`BeaconCancelButton`).
    BeaconCancel,
    /// Cheval : selle (`HorseInventoryMenu`, slot 0).
    HorseSaddle,
    /// Cheval : armure (`HorseInventoryMenu`, slot 1).
    HorseArmor,
    /// Cheval : coffre `0..15` (`HorseInventoryMenu`, slots 2..17).
    HorseStorage(usize),
}

impl SlotRef {
    /// Alias des deux slots de paiement (noms de menu Vanilla).
    #[allow(non_upper_case_globals)]
    pub const MerchantInput1: SlotRef = SlotRef::VillagerInput(0);
    #[allow(non_upper_case_globals)]
    pub const MerchantInput2: SlotRef = SlotRef::VillagerInput(1);
    /// Alias du slot de résultat.
    #[allow(non_upper_case_globals)]
    pub const MerchantResult: SlotRef = SlotRef::VillagerResult;
}

/// Mode d'un glisser `ClickType.QUICK_CRAFT` (`AbstractContainerMenu` :
/// `QUICKCRAFT_TYPE_CHARITABLE` / `_GREEDY` / `_CLONE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCraftMode {
    /// Bouton gauche : répartit la pile également entre les slots peints.
    Even,
    /// Bouton droit : dépose un exemplaire dans chaque slot peint.
    One,
    /// Bouton du milieu en créatif : clone une pile pleine dans chaque slot.
    Clone,
}

impl QuickCraftMode {
    /// Bouton de clic Vanilla (0 gauche, 1 droit, 2 milieu).
    pub fn button(self) -> usize {
        match self {
            QuickCraftMode::Even => 0,
            QuickCraftMode::One => 1,
            QuickCraftMode::Clone => 2,
        }
    }
}

/// Glisser en cours (`quickcraftStatus == 1` dans `AbstractContainerMenu`).
#[derive(Debug, Clone)]
struct QuickCraftDrag {
    mode: QuickCraftMode,
    /// Slots peints, dans l'ordre de passage de la souris (Vanilla utilise un
    /// `Set` ; l'ordre n'a pas d'effet visible sur la répartition).
    slots: Vec<SlotRef>,
}

/// Fenêtre de double-clic (`AbstractContainerScreen` : 250 ms entre deux
/// clics sur le même slot avec le même bouton).
const DOUBLE_CLICK_DELAY: Duration = Duration::from_millis(250);

/// État d'une fenêtre de conteneur ouverte.
pub struct Container {
    pub kind: ContainerKind,
    /// Grille de craft : index = row * dim + col (les entrées >= dim*dim restent vides).
    pub grid: [ItemStack; 9],
    /// Métadonnées latérales de la grille (enchantements/noms/durabilité NBT).
    pub grid_meta: [Option<ItemMeta>; 9],
    /// Item tenu par le curseur (`AbstractContainerMenu.carried`).
    pub cursor: ItemStack,
    /// Métadonnées de l'item tenu par le curseur.
    pub cursor_meta: Option<ItemMeta>,
    /// Son `BundleItem` à jouer par l'app après un clic (`item.bundle.insert`,
    /// `item.bundle.remove_one`) : le module conteneur n'a pas accès à l'audio.
    pub pending_bundle_sound: Option<&'static str>,
    /// Résultat de craft courant (id de bloc, quantité) — `None` si aucun.
    pub result: Option<ItemStack>,
    /// Métadonnées du résultat de craft (décoration de bouclier : `Patterns`
    /// + `Base`, recettes spéciales : NBT du résultat). `None` pour les
    /// recettes ordinaires.
    pub result_meta: Option<ItemMeta>,
    /// Restes rendus dans la grille par la recette courante
    /// (`Recipe.getRemainingItems` → `ResultSlot.onTake`) : `(case, pile, NBT)`.
    /// Utilisé par la duplication de bannière et la copie de livre écrit.
    pub craft_remaining: Vec<(usize, ItemStack, Option<ItemMeta>)>,
    /// Restes de recette qui n'ont pas pu être rendus à la grille ni à
    /// l'inventaire plein (`ResultSlot.onTake` → `player.drop` en Vanilla) :
    /// l'app les lâche au sol après l'action ([`Container::take_craft_overflow`]).
    pub craft_overflow: Vec<(ItemStack, Option<ItemMeta>)>,
    /// Fourneau : slots + valeurs de cuisson (`ContainerKind::Furnace`).
    pub furnace: FurnaceState,
    /// Métadonnées latérales des slots du fourneau.
    pub furnace_meta: [Option<ItemMeta>; furnace::FURNACE_SLOTS],
    /// Position du bloc fourneau ouvert (registre de persistance, cf.
    /// [`furnace`] et `App::open_furnace`).
    pub furnace_pos: Option<Pos>,
    /// Coffre : slots + drapeau double (`ContainerKind::Chest`).
    pub chest: ChestState,
    /// Métadonnées latérales du coffre (54 slots, double coffre compris).
    pub chest_meta: [Option<ItemMeta>; crate::world::block_entity::DOUBLE_CHEST_SLOTS],
    /// Position du bloc coffre ouvert (clé **canonique** du couple pour un
    /// double coffre, cf. `block_entity::store_chest`).
    pub chest_pos: Option<Pos>,
    /// Hopper : slots + compteurs (`ContainerKind::Hopper`).
    pub hopper: HopperState,
    /// Métadonnées latérales du hopper.
    pub hopper_meta: [Option<ItemMeta>; crate::world::block_entity::HOPPER_SLOTS],
    /// Position du bloc hopper ouvert.
    pub hopper_pos: Option<Pos>,
    /// Distributeur/goutteur : 9 slots + drapeau goutteur + butin
    /// (`ContainerKind::Dispenser`).
    pub dispenser: Option<DispenserState>,
    /// Métadonnées latérales des 9 slots du distributeur/goutteur.
    pub dispenser_meta: [Option<ItemMeta>; DISPENSER_SLOTS],
    /// Position du bloc distributeur/goutteur ouvert.
    pub dispenser_pos: Option<Pos>,
    /// **Tonneau** ouvert (`kind = Chest`) : 27 slots + table de butin. `None`
    /// = fenêtre de coffre normale.
    pub barrel: Option<BarrelState>,
    /// Métadonnées latérales du tonneau.
    pub barrel_meta: [Option<ItemMeta>; BARREL_SLOTS],
    /// Position du bloc tonneau ouvert.
    pub barrel_pos: Option<Pos>,
    /// **Boîte de shulker** ouverte (`ContainerKind::ShulkerBox`) : 27 slots +
    /// table de butin + animation.
    pub shulker: Option<ShulkerBoxState>,
    /// Métadonnées latérales des 27 slots de la boîte de shulker.
    pub shulker_meta: [Option<ItemMeta>; SHULKER_BOX_SLOTS],
    /// Position de la boîte de shulker ouverte.
    pub shulker_pos: Option<Pos>,
    /// **Coffre de l'Ender** ouvert (réutilise `ContainerKind::Chest`, 27
    /// slots) : inventaire du joueur (`PlayerEnderChestContainer`).
    pub ender: Option<ender_chest::EnderChestState>,
    /// UUID du joueur propriétaire de l'inventaire Ender ouvert.
    pub ender_player: Option<[i32; 4]>,
    /// Position du bloc `ender_chest` ouvert (sons/événements).
    pub ender_pos: Option<Pos>,
    /// **Éditeur de panneau** ouvert (`kind = Hopper`) : texte édité (4 lignes
    /// avant). `None` = fenêtre normale.
    pub sign: Option<SignState>,
    /// Position du panneau édité.
    pub sign_pos: Option<Pos>,
    /// Ligne éditée (0..`SIGN_LINES`) de l'écran de saisie.
    pub sign_line: usize,
    /// Face éditée : `true` = `front_text`, `false` = `back_text`
    /// (`SignBlockEntity.isFacingFrontText`).
    pub sign_front: bool,
    /// Table d'enchantement : item, lapis, bibliothèques et 3 offres.
    pub enchanting: enchanting::EnchantingState,
    /// Position de la table d'enchantement ouverte.
    pub enchanting_pos: Option<Pos>,
    /// Nom personnalisé de la table ouverte (`EnchantmentTableBlockEntity.
    /// CustomName` lu par `getMenuProvider` → titre du menu).
    pub enchanting_title: Option<String>,
    /// `CustomName` d'un conteneur de base (`BaseContainerBlockEntity.name`) :
    /// prioritaire sur le titre par défaut dans `container_title` (coffre,
    /// tonneau, fourneau, entonnoir, distributeur/goutteur, alambic, balise).
    pub custom_title: Option<String>,
    /// Alambic : fioles, ingrédient, carburant et progression.
    pub brewing: brewing::BrewingState,
    /// Position de l'alambic ouvert.
    pub brewing_pos: Option<Pos>,
    /// Tailleur de pierre : entrée, recettes et sélection.
    pub stonecutter: stonecutter::StonecutterState,
    /// Position du tailleur de pierre ouvert.
    pub stonecutter_pos: Option<Pos>,
    /// Table de forge : modèle, base, addition et résultat.
    pub smithing: smithing::SmithingState,
    /// Position de la table de forge ouverte.
    pub smithing_pos: Option<Pos>,
    /// Enclume : entrées, renommage et résultat.
    pub anvil: anvil::AnvilState,
    /// Position de l'enclume ouverte.
    pub anvil_pos: Option<Pos>,
    /// Meule : deux entrées et résultat.
    pub grindstone: grindstone::GrindstoneState,
    /// Position de la meule ouverte.
    pub grindstone_pos: Option<Pos>,
    /// Métier à tisser : bannière, teinture, motif et résultat.
    pub loom: loom::LoomState,
    /// Position du métier à tisser ouvert.
    pub loom_pos: Option<Pos>,
    /// Table de cartographie : carte, addition et résultat.
    pub cartography: cartography::CartographyState,
    /// Position de la table de cartographie ouverte.
    pub cartography_pos: Option<Pos>,
    /// Villageois : offres, sélection et paiements (`ContainerKind::Villager`).
    pub merchant: Option<MerchantState>,
    /// Balise : paiement et effets sélectionnés (`ContainerKind::Beacon`).
    pub beacon: Option<BeaconMenuState>,
    /// Cheval : selle/armure/coffre (`ContainerKind::Horse`).
    pub horse: Option<HorseState>,
    /// Index du mob cheval dont cette fenêtre est l'inventaire (réécriture à
    /// la fermeture, `App::close_container`).
    pub horse_entity: Option<usize>,
    /// Index du bateau-coffre ouvert (`ChestBoat`, 27 slots).
    pub boat_entity: Option<usize>,
    /// Index du wagonnet-conteneur ouvert (`MinecartChest`/`Hopper`).
    pub minecart_entity: Option<usize>,
    /// Niveaux d'expérience disponibles pour l'enclume (miroir de
    /// `Experience.level`, synchronisé par `App` à l'ouverture et après clic).
    pub levels: i32,
    /// Points d'expérience gagnés dans cette fenêtre et pas encore versés au
    /// joueur (fonte : `FurnaceResultSlot.checkTakeAchievements`). L'app les
    /// draine après chaque action avec [`Container::take_pending_xp`].
    pub pending_xp: i32,
    /// Bases `i1 = ceil(total/2)` des meules ayant crédité `pending_xp` : le
    /// bonus aléatoire `random.nextInt(i1)` de
    /// `GrindstoneMenu.getExperienceAmount` est tiré par l'app au drainage
    /// (`take_pending_xp_with_rolls` + RNG de l'App). Vide pour la fonte.
    pub pending_xp_rolls: Vec<i32>,
    /// Recette **fantôme** affichée (`placeRecipe` sans shift) : ingrédients
    /// semi-transparents posés sur la grille / le slot d'entrée, résultat
    /// affiché — jamais consommés tant qu'un vrai craft n'a pas lieu.
    pub ghost: GhostRecipe,
    /// État de l'**inventaire créatif** (picker) : `Some` = fenêtre créative
    /// ouverte (`kind` reste `PlayerInventory`, pour les slots du joueur et les
    /// clics de l'inventaire normal).
    pub creative: Option<CreativeState>,
    /// Joueur en mode créatif (`Player.isCreative()`), indispensable à
    /// `ArmorSlot.mayPickup` : la malédiction du lien n'empêche pas de retirer
    /// une pièce maudite en créatif. Renseigné par `set_station_creative` et
    /// par l'app à l'ouverture de chaque fenêtre.
    pub player_creative: bool,
    /// Dernier clic `(slot, bouton droit, instant)` — détection du double-clic
    /// (`ClickType.PICKUP_ALL`, ramassage de tous les exemplaires identiques).
    last_click: Option<(SlotRef, bool, Instant)>,
    /// Glisser `QUICK_CRAFT` en cours, `None` hors geste.
    quick_craft: Option<QuickCraftDrag>,
    /// Un clic a déjà été exécuté à l'appui : le relâchement ne doit rien
    /// rejouer (`AbstractContainerScreen.skipNextRelease`).
    skip_next_release: bool,
    /// Double-clic gauche en attente : `PICKUP_ALL` est joué au **relâchement**
    /// (`AbstractContainerScreen.mouseReleased`).
    pending_pickup_all: Option<SlotRef>,
}

impl Container {
    pub fn new(kind: ContainerKind) -> Self {
        Self {
            kind,
            grid: [ItemStack::EMPTY; 9],
            grid_meta: std::array::from_fn(|_| None),
            cursor: ItemStack::EMPTY,
            cursor_meta: None,
            pending_bundle_sound: None,
            result: None,
            result_meta: None,
            craft_remaining: Vec::new(),
            craft_overflow: Vec::new(),
            furnace: FurnaceState::new(kind.furnace_kind().unwrap_or_default()),
            furnace_meta: std::array::from_fn(|_| None),
            furnace_pos: None,
            chest: ChestState::single(),
            chest_meta: std::array::from_fn(|_| None),
            chest_pos: None,
            hopper: HopperState::default(),
            hopper_meta: std::array::from_fn(|_| None),
            hopper_pos: None,
            dispenser: None,
            dispenser_meta: std::array::from_fn(|_| None),
            dispenser_pos: None,
            barrel: None,
            barrel_meta: std::array::from_fn(|_| None),
            barrel_pos: None,
            shulker: None,
            shulker_meta: std::array::from_fn(|_| None),
            shulker_pos: None,
            ender: None,
            ender_player: None,
            ender_pos: None,
            sign: None,
            sign_pos: None,
            sign_line: 0,
            sign_front: true,
            enchanting: enchanting::EnchantingState::new(),
            enchanting_pos: None,
            enchanting_title: None,
            custom_title: None,
            brewing: brewing::BrewingState::new(),
            brewing_pos: None,
            stonecutter: stonecutter::StonecutterState::new(),
            stonecutter_pos: None,
            smithing: smithing::SmithingState::new(),
            smithing_pos: None,
            anvil: anvil::AnvilState::new(),
            anvil_pos: None,
            grindstone: grindstone::GrindstoneState::new(),
            grindstone_pos: None,
            loom: loom::LoomState::new(),
            loom_pos: None,
            cartography: cartography::CartographyState::new(),
            cartography_pos: None,
            merchant: None,
            beacon: None,
            horse: None,
            horse_entity: None,
            boat_entity: None,
            minecart_entity: None,
            levels: 0,
            pending_xp: 0,
            pending_xp_rolls: Vec::new(),
            ghost: GhostRecipe::default(),
            creative: None,
            player_creative: false,
            last_click: None,
            quick_craft: None,
            skip_next_release: false,
            pending_pickup_all: None,
        }
    }

    /// Fenêtre de l'**inventaire créatif** (`CreativeModeInventoryScreen`) :
    /// picker d'items + slots du joueur. Le `kind` reste `PlayerInventory`
    /// (grille de craft 2×2 disponible depuis l'onglet Survival Inventory,
    /// clics routés par l'inventaire normal) ; `creative` porte l'état du
    /// picker (onglet, recherche, défilement).
    pub fn new_creative() -> Self {
        let mut c = Self::new(ContainerKind::PlayerInventory);
        c.creative = Some(CreativeState::new());
        c
    }

    /// Fenêtre de **commerce de villageois** (`MerchantMenu`) : reprend l'état
    /// du villageois (offres, uses, XP) et ouvre la première offre.
    pub fn new_villager(villager: crate::entity::villager::VillagerState) -> Self {
        let mut c = Self::new(ContainerKind::Villager);
        c.merchant = Some(MerchantState::new(villager));
        c.refresh();
        c
    }

    /// Alias Vanilla (`MerchantMenu`) de [`Container::new_villager`].
    pub fn new_merchant(villager: crate::entity::villager::VillagerState) -> Self {
        Self::new_villager(villager)
    }

    /// Fenêtre `HorseInventoryMenu` d'un cheval (selle, armure, coffre 3×5).
    pub fn new_horse(horse: HorseState) -> Self {
        let mut c = Self::new(ContainerKind::Horse);
        c.horse = Some(horse);
        c
    }

    /// Type de livre de cette fenêtre (`RecipeBookMenu.getRecipeBookType`),
    /// `None` pour le coffre et le hopper.
    pub fn recipe_book_type(&self) -> Option<RecipeBookType> {
        RecipeBookType::for_container(self.kind)
    }

    /// Affiche la recette en **fantôme** (`RecipeBookComponent.showGhostRecipe`) :
    /// pose les cases prévues sans rien consommer ; `false` si la recette ne
    /// convient pas à la fenêtre.
    pub fn set_ghost(&mut self, recipe: crate::minecraft_data::RecipeRef, inv: &Inventory) -> bool {
        let Some(placement) = recipe_book::placement(recipe, self.kind) else {
            return false;
        };
        self.ghost = recipe_book::ghost_from_placement(recipe, &placement, inv);
        true
    }

    /// Efface le fantôme (`GhostRecipe.clear`).
    pub fn clear_ghost(&mut self) {
        if !self.ghost.is_empty() {
            self.ghost = GhostRecipe::default();
        }
    }

    /// Fenêtre de fourneau rattachée à un bloc : reprend l'état sauvegardé de
    /// cette position (`furnace::take_state`) ; les slots restent dans le
    /// fourneau à la fermeture (`App::close_container` les sauvegarde).
    /// La variante sauvegardée du block entity choisit la fenêtre
    /// (`Furnace` / `Smoker` / `BlastFurnace`).
    pub fn new_furnace(pos: Pos) -> Self {
        let state = furnace::take_state(pos);
        let mut c = Self::new(state.kind.container_kind());
        c.furnace = state;
        c.furnace_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre d'une **variante** de fourneau (`FurnaceBlock.use` /
    /// `SmokerBlock.use` / `BlastFurnaceBlock.use`) : le bloc fait foi pour le
    /// type de recette et la variante de menu, l'état sauvegardé fournit les
    /// slots et compteurs.
    pub fn new_furnace_kind(pos: Pos, kind: furnace::FurnaceKind) -> Self {
        let mut state = furnace::take_state(pos);
        if state == FurnaceState::default() {
            state = FurnaceState::new(kind);
        } else if state.kind != kind {
            state.set_kind(kind);
        }
        let mut c = Self::new(kind.container_kind());
        c.furnace = state;
        c.furnace_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre de coffre rattachée à un bloc : `state` vient du registre
    /// (`block_entity::take_chest`), `pos` est la clé canonique du couple
    /// (simple ou double coffre).
    pub fn new_chest(pos: Pos, state: ChestState) -> Self {
        let mut c = Self::new(ContainerKind::Chest);
        c.chest = state;
        c.chest_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre de hopper rattachée à un bloc.
    pub fn new_hopper(pos: Pos, state: HopperState) -> Self {
        let mut c = Self::new(ContainerKind::Hopper);
        c.hopper = state;
        c.hopper_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre de **distributeur/goutteur** rattachée à un bloc
    /// (`DispenserBlockEntity.createMenu` → `DispenserMenu`) : 9 slots
    /// machine (3×3) + inventaire joueur, état `BlockEntity::Dispenser`.
    pub fn new_dispenser(pos: Pos, state: DispenserState) -> Self {
        let mut c = Self::new(ContainerKind::Dispenser);
        c.dispenser = Some(state);
        c.dispenser_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre de **tonneau** rattachée à un bloc (`BarrelBlockEntity.
    /// createMenu` → `ChestMenu.threeRows`, `kind = Chest`) : mêmes règles de
    /// clic/shift-clic qu'un coffre simple (27 slots).
    pub fn new_barrel(pos: Pos, state: BarrelState) -> Self {
        let mut c = Self::new(ContainerKind::Chest);
        c.barrel = Some(state);
        c.barrel_pos = Some(pos);
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre de **boîte de shulker** (`ShulkerBoxBlockEntity.createMenu` →
    /// `ShulkerBoxMenu`) : 27 slots (3×9) + inventaire joueur. `state` vient du
    /// registre (`block_entity::take`) ; `pos` est la position du bloc.
    pub fn new_shulker_box(pos: Pos, state: ShulkerBoxState) -> Self {
        let mut c = Self::new(ContainerKind::ShulkerBox);
        c.shulker = Some(state);
        c.shulker_pos = Some(pos);
        c.load_block_entity_meta(pos);
        c
    }

    /// Fenêtre de **coffre de l'Ender** (`EnderChestBlock.use` →
    /// `ChestMenu.threeRows` sur `PlayerEnderChestContainer`) : 27 slots,
    /// `kind = Chest` (même mise en page/`generic_54.png` que le coffre simple)
    /// mais titre `container.enderchest` et inventaire par joueur.
    pub fn new_ender_chest(
        pos: Pos,
        player: [i32; 4],
        state: ender_chest::EnderChestState,
    ) -> Self {
        let mut c = Self::new(ContainerKind::Chest);
        c.ender = Some(state);
        c.ender_player = Some(player);
        c.ender_pos = Some(pos);
        c
    }

    /// Fenêtre de **balise** (`BeaconBlock.use` → `BeaconMenu`) : un slot de
    /// paiement, les niveaux de pyramide et les deux effets du block entity.
    pub fn new_beacon(
        pos: Pos,
        levels: i32,
        primary: Option<i32>,
        secondary: Option<i32>,
    ) -> Self {
        let mut c = Self::new(ContainerKind::Beacon);
        c.beacon = Some(BeaconMenuState::new(pos, levels, primary, secondary));
        c.custom_title = crate::world::block_entity::container_custom_name(pos);
        c
    }

    /// **Écran de saisie d'un panneau** (`SignBlock.use` → `openTextEdit`) :    /// `kind = Hopper` (fenêtre sans livre), `sign` porte le texte édité
    /// (avant), `sign_line` la ligne active. Le rendu 2D vit dans
    /// `ui::container::draw_container` (branche `c.sign`).
    pub fn new_sign(pos: Pos, state: SignState) -> Self {
        let mut c = Self::new(ContainerKind::Hopper);
        c.sign = Some(state);
        c.sign_pos = Some(pos);
        c.sign_line = 0;
        c.sign_front = true;
        c
    }

    /// L'écran ouvert est-il un éditeur de panneau ?
    pub fn sign_editor(&self) -> bool {
        self.sign.is_some()
    }

    /// Ajoute un caractère à la ligne éditée du panneau (`EditBox.charTyped`),
    /// borné à `block_entity::MAX_LINE_CHARS` (15) ; `false` si refusé (ligne
    /// pleine, caractère de contrôle, panneau ciré).
    pub fn sign_push_char(&mut self, ch: char) -> bool {
        let line = self.sign_line;
        let front = self.sign_front;
        match &mut self.sign {
            Some(s) if s.is_editable() => s.push_char(front, line, ch),
            _ => false,
        }
    }

    /// Retire le dernier caractère de la ligne éditée (Backspace).
    pub fn sign_backspace(&mut self) -> bool {
        let line = self.sign_line;
        let front = self.sign_front;
        match &mut self.sign {
            Some(s) if s.is_editable() => s.pop_char(front, line),
            _ => false,
        }
    }

    /// Change la ligne éditée (`AbstractSignEditScreen` ↑/↓ : `(line ± 1) & 3`).
    pub fn sign_set_line(&mut self, line: usize) -> bool {
        if self.sign.is_none() || line >= block_entity::SIGN_LINES {
            return false;
        }
        self.sign_line = line;
        true
    }

    /// Décale la ligne éditée de `delta` (`& 3`, comme les flèches Vanilla).
    pub fn sign_scroll_line(&mut self, delta: i32) -> bool {
        if self.sign.is_none() {
            return false;
        }
        let n = block_entity::SIGN_LINES as i32;
        self.sign_line = ((self.sign_line as i32 + delta).rem_euclid(n)) as usize;
        true
    }

    /// Charge les métadonnées latérales du block entity ouvert depuis la table
    /// globale (import Java ou fermeture précédente).
    fn load_block_entity_meta(&mut self, pos: Pos) {
        let Some(metas) = block_entity_meta_at(pos) else {
            return;
        };
        if self.barrel.is_some() {
            for (i, meta) in metas.iter().take(self.barrel_meta.len()).enumerate() {
                self.barrel_meta[i] = meta.clone();
            }
        } else {
            match self.kind {
                ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
                    for (i, meta) in metas.iter().take(self.furnace_meta.len()).enumerate() {
                        self.furnace_meta[i] = meta.clone();
                    }
                }
                ContainerKind::ShulkerBox => {
                    for (i, meta) in metas.iter().take(self.shulker_meta.len()).enumerate() {
                        self.shulker_meta[i] = meta.clone();
                    }
                }
                ContainerKind::Chest => {
                    for (i, meta) in metas.iter().take(self.chest_meta.len()).enumerate() {
                        self.chest_meta[i] = meta.clone();
                    }
                }
                ContainerKind::Hopper => {
                    for (i, meta) in metas.iter().take(self.hopper_meta.len()).enumerate() {
                        self.hopper_meta[i] = meta.clone();
                    }
                }
                ContainerKind::Dispenser => {
                    for (i, meta) in metas.iter().take(self.dispenser_meta.len()).enumerate() {
                        self.dispenser_meta[i] = meta.clone();
                    }
                }
                _ => {}
            }
        }
    }

    /// Replie les métadonnées latérales du block entity ouvert dans la table
    /// globale (fermeture du menu, tick, export Java).
    pub fn sync_block_entity_meta(&self) {
        if let (Some(pos), Some(_)) = (self.barrel_pos, &self.barrel) {
            store_block_entity_meta(pos, self.barrel_meta.to_vec());
            return;
        }
        if let (Some(pos), Some(_)) = (self.shulker_pos, &self.shulker) {
            store_block_entity_meta(pos, self.shulker_meta.to_vec());
            return;
        }
        match self.kind {
            ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
                if let Some(pos) = self.furnace_pos {
                    store_block_entity_meta(pos, self.furnace_meta.to_vec());
                }
            }
            ContainerKind::ShulkerBox => {
                if let Some(pos) = self.shulker_pos {
                    store_block_entity_meta(pos, self.shulker_meta.to_vec());
                }
            }
            ContainerKind::Chest => {
                // Coffre de l'Ender : pas de table latérale par position
                // (l'inventaire vit dans `ender` / `EnderChestRegistry`).
                if self.ender.is_none() {
                    if let Some(pos) = self.chest_pos {
                        store_block_entity_meta(pos, self.chest_meta.to_vec());
                    }
                }
            }
            ContainerKind::Hopper => {
                if let Some(pos) = self.hopper_pos {
                    store_block_entity_meta(pos, self.hopper_meta.to_vec());
                }
            }
            ContainerKind::Dispenser => {
                if let Some(pos) = self.dispenser_pos {
                    store_block_entity_meta(pos, self.dispenser_meta.to_vec());
                }
            }
            _ => {}
        }
    }

    /// Recharge les métadonnées latérales depuis la table globale (après un
    /// tick qui a pu déplacer un item NBT dans le conteneur ouvert, ex. hopper).
    /// Sans effet pour une station sans block entity.
    pub fn reload_block_entity_meta(&mut self) {
        let pos = if let Some(pos) = self.barrel_pos {
            Some(pos)
        } else if let Some(pos) = self.shulker_pos {
            Some(pos)
        } else {
            match self.kind {
                ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
                    self.furnace_pos
                }
                ContainerKind::Chest => self.chest_pos,
                ContainerKind::ShulkerBox => self.shulker_pos,
                ContainerKind::Hopper => self.hopper_pos,
                ContainerKind::Dispenser => self.dispenser_pos,
                _ => None,
            }
        };
        if let Some(pos) = pos {
            self.load_block_entity_meta(pos);
        }
    }

    /// Le coffre ouvert est-il une moitié de double coffre ?
    pub fn chest_double(&self) -> bool {
        self.kind == ContainerKind::Chest
            && self.barrel.is_none()
            && self.ender.is_none()
            && self.chest.double
    }

    /// État du block entity ouvert (pour le replier dans le registre pendant
    /// les ticks / la sauvegarde). L'éditeur de panneau n'a pas de `serverTick`
    /// : il est replié à la **fermeture** seulement (`close_container`).
    pub fn block_entity_state(&self) -> Option<(Pos, BlockEntity)> {
        self.sync_block_entity_meta();
        if let Some(sign) = &self.sign {
            return self.sign_pos.map(|p| (p, BlockEntity::Sign(sign.clone())));
        }
        if let Some(barrel) = &self.barrel {
            return self.barrel_pos.map(|p| (p, BlockEntity::Barrel(*barrel)));
        }
        if let Some(shulker) = &self.shulker {
            return self
                .shulker_pos
                .map(|p| (p, BlockEntity::ShulkerBox(shulker.clone())));
        }
        if self.ender.is_some() {
            // Le coffre de l'Ender n'a pas de block entity de contenu.
            return None;
        }
        match self.kind {
            ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => self
                .furnace_pos
                .map(|p| (p, BlockEntity::Furnace(self.furnace))),
            ContainerKind::Chest => self.chest_pos.map(|p| (p, BlockEntity::Chest(self.chest))),
            ContainerKind::Hopper => self
                .hopper_pos
                .map(|p| (p, BlockEntity::Hopper(self.hopper))),
            ContainerKind::Dispenser => self
                .dispenser_pos
                .and_then(|p| self.dispenser.map(|d| (p, BlockEntity::Dispenser(d)))),
            _ => None,
        }
    }

    /// Reprend un état tické depuis le registre (même type uniquement).
    pub fn set_block_entity(&mut self, be: BlockEntity) {
        match be {
            BlockEntity::Barrel(b) if self.barrel.is_some() => self.barrel = Some(b),
            BlockEntity::Sign(s) if self.sign.is_some() => self.sign = Some(s),
            BlockEntity::ShulkerBox(s) if self.shulker.is_some() => self.shulker = Some(s),
            be => match (self.kind, be) {
                (
                    ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace,
                    BlockEntity::Furnace(f),
                ) => self.furnace = f,
                (ContainerKind::Chest, BlockEntity::Chest(c)) => self.chest = c,
                (ContainerKind::ShulkerBox, BlockEntity::ShulkerBox(s)) => {
                    self.shulker = Some(s)
                }
                (ContainerKind::Hopper, BlockEntity::Hopper(h)) => self.hopper = h,
                (ContainerKind::Dispenser, BlockEntity::Dispenser(d)) => {
                    self.dispenser = Some(d)
                }
                _ => {}
            },
        }
    }

    /// Nombre de slots du conteneur ouvert (coffre simple/double, tonneau,
    /// hopper ; 0 pour l'éditeur de panneau).
    pub fn container_slots(&self) -> usize {
        if self.sign.is_some() {
            return 0;
        }
        if self.barrel.is_some() {
            return BARREL_SLOTS;
        }
        if self.shulker.is_some() {
            return SHULKER_BOX_SLOTS;
        }
        if self.ender.is_some() {
            return ender_chest::ENDER_CHEST_SLOTS;
        }
        match self.kind {
            ContainerKind::Chest => self.chest.slot_count(),
            ContainerKind::ShulkerBox => SHULKER_BOX_SLOTS,
            ContainerKind::Hopper => crate::world::block_entity::HOPPER_SLOTS,
            ContainerKind::Dispenser => DISPENSER_SLOTS,
            ContainerKind::Enchanting
            | ContainerKind::Brewing
            | ContainerKind::Stonecutter
            | ContainerKind::Smithing
            | ContainerKind::Anvil
            | ContainerKind::Grindstone
            | ContainerKind::Loom
            | ContainerKind::CartographyTable
            | ContainerKind::Villager
            | ContainerKind::Beacon => 0,
            ContainerKind::Horse => self
                .horse
                .as_ref()
                .map(|h| if h.has_chest { 2 + h.storage.len() } else { 2 })
                .unwrap_or(0),
            _ => 0,
        }
    }

    pub fn dim(&self) -> usize {
        self.kind.grid_dim()
    }

    /// Nombre de cases utilisées par la grille (4, 9 ou 0).
    pub fn grid_len(&self) -> usize {
        let d = self.dim();
        d * d
    }

    /// Recalcule le résultat de craft à partir de la grille (équivalent `slotsChanged`).
    /// Sans effet pour les fenêtres sans grille (fourneau, coffre, hopper).
    pub fn refresh(&mut self) {
        self.craft_remaining.clear();
        if let Some(merchant) = &mut self.merchant {
            merchant.refresh();
            self.result = None;
            self.result_meta = None;
            return;
        }
        if self.kind.grid_dim() == 0 {
            self.result = None;
            self.result_meta = None;
            return;
        }
        let d = self.dim();
        // Grille → cellules 3x3 (coin haut-gauche) pour le matcher **Vanilla**
        // (`match_any_crafting`) : l'identité item/bloc est préservée (bâtons,
        // lingots, seaux…) — l'ancien matcher Prismarine ne rendait que des
        // blocs (319/1174 recettes Vanilla incraftables).
        let mut cells: [Option<ItemStack>; 9] = [None; 9];
        let mut metas: [Option<ItemMeta>; 9] = std::array::from_fn(|_| None);
        for r in 0..d {
            for c in 0..d {
                let s = self.grid[r * d + c];
                if !s.is_empty() {
                    cells[r * 3 + c] = Some(s);
                    metas[r * 3 + c] = self.grid_meta[r * d + c].clone();
                }
            }
        }
        // Recette spéciale (`ShieldDecorationRecipe`) : bannière + bouclier
        // uni. Aucune recette façonnée/sans forme ne couvre cette grille.
        if let Some(decorated) = crate::container::shield::match_shield_decoration(&cells, &metas)
        {
            self.result = Some(decorated.stack);
            self.result_meta = Some(decorated.meta);
            return;
        }
        // Recette spéciale `SuspiciousStewRecipe` : bol + 2 champignons +
        // petite fleur → ragoût suspect avec son tag `Effects`.
        if let Some(stew) = crate::container::suspicious_stew::match_suspicious_stew(&cells) {
            self.result = Some(stew.stack);
            self.result_meta = Some(stew.meta);
            return;
        }
        // Recette spéciale `DecoratedPotRecipe` : croix 3×3 de briques/fragments
        // → pot décoré portant `BlockEntityTag.sherds` (ordre back/left/right/
        // front = cases 1, 3, 5, 7).
        if let Some(pot) = crate::container::decorated_pot::match_decorated_pot(&cells, d) {
            self.result = Some(pot.stack);
            self.result_meta = Some(pot.meta);
            return;
        }
        // Recettes spéciales Vanilla (`CustomRecipe`) : teinture d'armure,
        // duplication de bannière, copie de livre, feux d'artifice, cartes,
        // réparation, coloration de boîte de shulker, flèches imprégnées.
        if let Some(special) = crate::container::special_recipes::match_special_recipe(
            &cells, &metas, d,
        ) {
            self.result = Some(special.stack);
            self.result_meta = special.meta;
            self.craft_remaining = special.remaining;
            return;
        }
        // `CraftingMenu.slotChangedCraftingGrid` → `ResultContainer.
        // setRecipeUsed(level, player, recipe)` : en `doLimitedCrafting`, une
        // recette façonnée/sans forme non débloquée laisse le résultat vide.
        let matched = crate::minecraft_data::match_any_crafting_ref(&cells, d)
            .filter(|(recipe, _)| !limited_crafting() || crate::container::recipe_book::is_known(*recipe));
        self.result = matched.map(|(_, r)| r.to_stack());
        self.result_meta = None;
        if self.result.is_some() {
            // `ShapedRecipe`/`ShapelessRecipe.getRemainingItems` : un reste
            // (`craftRemainder`, ex. seau vide d'un gâteau au lait) remplace
            // l'ingrédient consommé dans sa case.
            for i in 0..self.grid_len() {
                if let Some(rem) =
                    crate::container::special_recipes::crafting_remainder(self.grid[i])
                {
                    self.craft_remaining.push((i, rem, None));
                }
            }
        }
    }

    /// Pile d'un slot (lecture), quel que soit le type de fenêtre. Un tonneau
    /// ouvert (`barrel`) route les slots `Chest` vers ses 27 slots.
    pub fn slot_stack(&self, slot: SlotRef, inv: &Inventory) -> ItemStack {
        match slot {
            SlotRef::Player(i) => inv.slots.get(i).copied().unwrap_or(ItemStack::EMPTY),
            SlotRef::Craft(i) => self.grid.get(i).copied().unwrap_or(ItemStack::EMPTY),
            SlotRef::Result => self.result.unwrap_or(ItemStack::EMPTY),
            SlotRef::Furnace(i) => self
                .furnace
                .slots
                .get(i)
                .copied()
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::Chest(i) => {
                if let Some(s) = &self.shulker {
                    s.slots.get(i).copied().unwrap_or(ItemStack::EMPTY)
                } else if let Some(e) = &self.ender {
                    e.slots.get(i).copied().unwrap_or(ItemStack::EMPTY)
                } else if let Some(b) = &self.barrel {
                    b.slots.get(i).copied().unwrap_or(ItemStack::EMPTY)
                } else {
                    self.chest.slots.get(i).copied().unwrap_or(ItemStack::EMPTY)
                }
            }
            SlotRef::Hopper(i) => self
                .hopper
                .slots
                .get(i)
                .copied()
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::Dispenser(i) => self
                .dispenser
                .as_ref()
                .and_then(|d| d.slots.get(i))
                .copied()
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::EnchantItem
            | SlotRef::EnchantLapis
            | SlotRef::EnchantOffer(_)
            | SlotRef::Brew(_)
            | SlotRef::StonecutterInput
            | SlotRef::StonecutterResult
            | SlotRef::StonecutterRecipe(_)
            | SlotRef::Smithing(_)
            | SlotRef::AnvilLeft
            | SlotRef::AnvilRight
            | SlotRef::AnvilResult
            | SlotRef::Grindstone(_)
            | SlotRef::Loom(_)
            | SlotRef::LoomPattern(_)
            | SlotRef::Cartography(_) => self.station_slot_stack(slot),
            SlotRef::VillagerInput(0) => self
                .merchant
                .as_ref()
                .map(|m| m.input1)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::VillagerInput(1) => self
                .merchant
                .as_ref()
                .map(|m| m.input2)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::VillagerInput(_) => ItemStack::EMPTY,
            SlotRef::VillagerResult => self
                .merchant
                .as_ref()
                .and_then(|m| m.result())
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::VillagerOffer(i) => self
                .merchant
                .as_ref()
                .and_then(|m| m.offer(i))
                .map(|o| o.sell)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::BeaconPayment => self
                .beacon
                .as_ref()
                .map(|b| b.payment)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::BeaconEffect(..)
            | SlotRef::BeaconUpgrade
            | SlotRef::BeaconConfirm
            | SlotRef::BeaconCancel => ItemStack::EMPTY,
            SlotRef::HorseSaddle => self
                .horse
                .as_ref()
                .map(|h| h.saddle)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::HorseArmor => self
                .horse
                .as_ref()
                .map(|h| h.armor)
                .unwrap_or(ItemStack::EMPTY),
            SlotRef::HorseStorage(i) => self
                .horse
                .as_ref()
                .and_then(|h| h.storage.get(i))
                .copied()
                .unwrap_or(ItemStack::EMPTY),
        }
    }

    /// Métadonnées d'un slot (lecture), quel que soit le type de fenêtre.
    /// Les slots de résultat renvoient les métadonnées calculées par la station
    /// (enclume/forge) ; la grille de craft n'en produit pas.
    pub fn slot_meta(&self, slot: SlotRef, inv: &Inventory) -> Option<ItemMeta> {
        if let SlotRef::Brew(i) = slot {
            return match i {
                0..=2 => self.brewing.bottle_meta(i),
                3 => self.brewing.ingredient_meta.clone(),
                4 => self.brewing.fuel_meta.clone(),
                _ => None,
            };
        }
        let meta = match slot {
            SlotRef::Player(i) => inv.meta(i),
            SlotRef::Craft(i) => self.grid_meta.get(i).and_then(Option::as_ref),
            SlotRef::Result => self.result_meta.as_ref(),
            SlotRef::Furnace(i) => self.furnace_meta.get(i).and_then(Option::as_ref),
            SlotRef::Chest(i) => {
                if self.shulker.is_some() {
                    self.shulker_meta.get(i).and_then(Option::as_ref)
                } else if let Some(e) = &self.ender {
                    e.metas.get(i).and_then(Option::as_ref)
                } else if self.barrel.is_some() {
                    self.barrel_meta.get(i).and_then(Option::as_ref)
                } else {
                    self.chest_meta.get(i).and_then(Option::as_ref)
                }
            }
            SlotRef::Hopper(i) => self.hopper_meta.get(i).and_then(Option::as_ref),
            SlotRef::Dispenser(i) => self.dispenser_meta.get(i).and_then(Option::as_ref),
            SlotRef::EnchantItem => self.enchanting.item_meta.as_ref(),
            SlotRef::EnchantLapis => None,
            SlotRef::Smithing(0) => self.smithing.template_meta.as_ref(),
            SlotRef::Smithing(1) => self.smithing.base_meta.as_ref(),
            SlotRef::Smithing(2) => self.smithing.addition_meta.as_ref(),
            SlotRef::Smithing(3) => self.smithing.result_meta.as_ref(),
            SlotRef::AnvilLeft => self.anvil.left.as_ref().map(|i| i.meta()),
            SlotRef::AnvilRight => self.anvil.right.as_ref().map(|i| i.meta()),
            SlotRef::AnvilResult => self.anvil.result().map(|r| r.item.meta()),
            SlotRef::Grindstone(0) => self.grindstone.input_meta.as_ref(),
            SlotRef::Grindstone(1) => self.grindstone.additional_meta.as_ref(),
            SlotRef::Grindstone(2) => self.grindstone.result_meta.as_ref(),
            SlotRef::Grindstone(_) => None,
            SlotRef::Loom(0) => self.loom.banner_meta.as_ref(),
            // Le résultat est dérivé de la bannière + teinture.
            SlotRef::Loom(3) => self.loom.result_meta.as_ref(),
            SlotRef::Loom(_) | SlotRef::LoomPattern(_) => None,
            SlotRef::Cartography(0) => self.cartography.map_meta.as_ref(),
            SlotRef::Cartography(1) => self.cartography.additional_meta.as_ref(),
            SlotRef::Cartography(2) => self.cartography.result_meta.as_ref(),
            SlotRef::Cartography(_) => None,
            SlotRef::VillagerInput(0) => {
                self.merchant.as_ref().and_then(|m| m.input1_meta.as_ref())
            }
            SlotRef::VillagerInput(1) => {
                self.merchant.as_ref().and_then(|m| m.input2_meta.as_ref())
            }
            SlotRef::VillagerInput(_) | SlotRef::VillagerResult | SlotRef::VillagerOffer(_) => None,
            SlotRef::BeaconEffect(..)
            | SlotRef::BeaconUpgrade
            | SlotRef::BeaconConfirm
            | SlotRef::BeaconCancel => None,
            _ => None,
        };
        meta.cloned()
    }

    /// Écrit les métadonnées d'un slot de stockage (le slot de résultat est
    /// dérivé et ignore l'écriture).
    pub fn set_slot_meta(&mut self, slot: SlotRef, meta: Option<ItemMeta>, inv: &mut Inventory) {
        match slot {
            SlotRef::Player(i) => inv.set_meta(i, meta),
            SlotRef::Craft(i) => {
                if i < self.grid_meta.len() {
                    self.grid_meta[i] = meta;
                }
            }
            SlotRef::Furnace(i) => {
                if i < self.furnace_meta.len() {
                    self.furnace_meta[i] = meta;
                }
            }
            SlotRef::Chest(i) => {
                if self.shulker.is_some() {
                    if i < self.shulker_meta.len() {
                        self.shulker_meta[i] = meta;
                    }
                } else if let Some(e) = &mut self.ender {
                    if i < e.metas.len() {
                        e.metas[i] = meta;
                    }
                } else if self.barrel.is_some() {
                    if i < self.barrel_meta.len() {
                        self.barrel_meta[i] = meta;
                    }
                } else if i < self.chest_meta.len() {
                    self.chest_meta[i] = meta;
                }
            }
            SlotRef::Hopper(i) => {
                if i < self.hopper_meta.len() {
                    self.hopper_meta[i] = meta;
                }
            }
            SlotRef::Dispenser(i) => {
                if i < self.dispenser_meta.len() {
                    self.dispenser_meta[i] = meta;
                }
            }
            // Fioles de l'alambic : le tag `Potion` et les données
            // personnalisées (`CustomPotionEffects`/`Color`) reçus au
            // dépôt/transfert mettent à jour la fiole.
            SlotRef::Brew(i) if i < 3 => {
                let stack = self.station_slot_stack(slot);
                if meta.is_none() && !stack.is_empty() {
                    // Dépôt d'une potion sans métadonnées (eau) ou d'une
                    // bouteille vide : le type de base a déjà été posé par
                    // `station_set_slot`, on garde ses extras vides.
                } else if let Some(meta) = meta {
                    if let Some((potion, extras)) =
                        BrewedPotion::from_item_meta_with_extras(stack, Some(&meta))
                    {
                        self.brewing.set_bottle_with_extras(i, Some(potion), extras);
                    }
                }
            }
            SlotRef::Brew(3) => {
                self.brewing.ingredient_meta = meta;
            }
            SlotRef::Brew(4) => {
                self.brewing.fuel_meta = meta;
            }
            SlotRef::EnchantItem => self.enchanting.set_item_meta(meta),
            SlotRef::Smithing(0) => self.smithing.template_meta = meta,
            SlotRef::Smithing(1) => {
                self.smithing.base_meta = meta;
                self.smithing.refresh();
            }
            SlotRef::Smithing(2) => self.smithing.addition_meta = meta,
            SlotRef::AnvilLeft => {
                if let Some(item) = &mut self.anvil.left {
                    item.apply_meta(meta);
                }
                self.anvil.refresh();
            }
            SlotRef::AnvilRight => {
                if let Some(item) = &mut self.anvil.right {
                    item.apply_meta(meta);
                }
                self.anvil.refresh();
            }
            SlotRef::VillagerInput(0) => {
                if let Some(merchant) = &mut self.merchant {
                    merchant.input1_meta = meta;
                }
            }
            SlotRef::VillagerInput(1) => {
                if let Some(merchant) = &mut self.merchant {
                    merchant.input2_meta = meta;
                }
            }
            SlotRef::Grindstone(0) => {
                self.grindstone.input_meta = meta;
                self.grindstone.refresh();
            }
            SlotRef::Grindstone(1) => {
                self.grindstone.additional_meta = meta;
                self.grindstone.refresh();
            }
            SlotRef::Cartography(0) => self.cartography.set_map_meta(meta),
            SlotRef::Cartography(1) => {
                self.cartography.additional_meta = meta;
            }
            // Le résultat du métier à tisser est dérivé : seule l'entrée
            // bannière porte une métadonnée modifiable.
            SlotRef::Loom(0) => self.loom.set_banner_meta(meta),
            _ => {}
        }
    }

    /// Vrai si le slot participe au transfert de métadonnées lors d'un clic
    /// (les slots de résultat sont dérivés, les boutons d'offre n'ont pas de
    /// pile).
    fn slot_has_meta_state(slot: SlotRef) -> bool {
        matches!(
            slot,
            SlotRef::Player(_)
                | SlotRef::Craft(_)
                | SlotRef::Furnace(_)
                | SlotRef::Chest(_)
                | SlotRef::Hopper(_)
                | SlotRef::Dispenser(_)
                | SlotRef::Brew(0..=4)
                | SlotRef::EnchantItem
                | SlotRef::Smithing(0..=3)
                | SlotRef::AnvilLeft
                | SlotRef::AnvilRight
                | SlotRef::AnvilResult
                | SlotRef::Grindstone(0..=1)
                | SlotRef::Cartography(0..=1)
                | SlotRef::Loom(0)
                | SlotRef::Loom(3)
                | SlotRef::VillagerInput(_)
                | SlotRef::BeaconPayment
        )
    }

    /// Réconcilie les métadonnées après un clic : une pile déplacée emmène son
    /// NBT, un slot vidé l'efface, un échange les permute.
    fn reconcile_click_meta(
        &mut self,
        slot: SlotRef,
        inv: &mut Inventory,
        before_slot: ItemStack,
        before_slot_meta: Option<ItemMeta>,
        before_cursor: ItemStack,
        before_cursor_meta: Option<ItemMeta>,
    ) {
        if !Self::slot_has_meta_state(slot) {
            return;
        }
        // Le résultat du métier à tisser est recalculé par `take_loom_result`
        // (qui pousse déjà `result_meta` sur le curseur) : ne pas le
        // réconcilier comme un slot de stockage.
        if slot == SlotRef::Loom(3) {
            return;
        }
        let after_slot = self.slot_stack(slot, inv);
        let after_cursor = self.cursor;
        let (slot_meta, cursor_meta) = if before_slot.is_empty() && !before_cursor.is_empty() {
            // Dépôt du curseur dans un slot vide.
            if after_cursor.is_empty() {
                (before_cursor_meta, None)
            } else {
                (None, before_cursor_meta)
            }
        } else if !before_slot.is_empty() && before_cursor.is_empty() {
            // Prise depuis un slot vers le curseur.
            if after_slot.is_empty() {
                (None, before_slot_meta)
            } else {
                (before_slot_meta, None)
            }
        } else if !before_slot.is_empty() && !before_cursor.is_empty() {
            if before_slot.same_kind(before_cursor) {
                // Empilement/fusion même item : le NBT reste avec sa pile.
                (before_slot_meta, before_cursor_meta)
            } else {
                // Échange de deux items différents.
                (before_cursor_meta, before_slot_meta)
            }
        } else {
            (before_slot_meta, before_cursor_meta)
        };
        if after_slot.is_empty() {
            self.set_slot_meta(slot, None, inv);
        } else {
            self.set_slot_meta(slot, slot_meta, inv);
        }
        self.cursor_meta = if after_cursor.is_empty() {
            None
        } else {
            cursor_meta
        };
    }

    /// Déplace les métadonnées après un shift-clic : les piles qui n'ont pas
    /// bougé gardent leur NBT ; une pile déplacée (slot source vidé) emmène son
    /// NBT vers la première destination de même item sans métadonnées.
    fn transfer_meta_after_move(
        &mut self,
        order: &[SlotRef],
        before_stacks: &[ItemStack],
        before_metas: &[Option<ItemMeta>],
        inv: &mut Inventory,
    ) {
        let mut moved: Vec<(ItemStack, Option<ItemMeta>)> = Vec::new();
        for (i, slot) in order.iter().enumerate() {
            if !Self::slot_has_meta_state(*slot) {
                continue;
            }
            let before = before_stacks[i];
            let meta = before_metas[i].clone();
            let after = self.slot_stack(*slot, inv);
            if before.is_empty() {
                continue;
            }
            if after.is_empty() || !after.same_kind(before) {
                if let Some(meta) = meta {
                    moved.push((before, Some(meta)));
                }
                if after.is_empty() {
                    self.set_slot_meta(*slot, None, inv);
                }
            }
            // Slot resté sur le même item : son NBT est conservé tel quel.
        }
        // Distribue les métadonnées orphelines aux nouveaux slots de même item.
        for (stack, meta) in moved {
            let Some(meta) = meta else { continue };
            for (i, slot) in order.iter().enumerate() {
                if !Self::slot_has_meta_state(*slot) {
                    continue;
                }
                let after = self.slot_stack(*slot, inv);
                if after.is_empty() || !after.same_kind(stack) {
                    continue;
                }
                let occupied_now = self.slot_meta(*slot, inv).is_some();
                let was_here = before_stacks[i].same_kind(stack) && !before_stacks[i].is_empty();
                // Une fiole d'alambic reçoit sa métadonnée `Potion` dérivée
                // dès l'écriture de la pile (potion d'eau par défaut) : le
                // transfert écrase cette valeur par le tag réel de la source.
                let brew_bottle = matches!(*slot, SlotRef::Brew(0..=2));
                if (!occupied_now || brew_bottle) && !was_here {
                    self.set_slot_meta(*slot, Some(meta.clone()), inv);
                    break;
                }
            }
        }
    }

    /// Écrit une pile dans un slot (interne : la grille, les slots des block
    /// entities et l'inventaire joueur ; le slot de résultat est dérivé de la
    /// grille). Un tonneau ouvert route `Chest` vers ses 27 slots.
    fn set_slot_stack(&mut self, slot: SlotRef, stack: ItemStack, inv: &mut Inventory) {
        match slot {
            SlotRef::Player(i) => {
                if i < inv.slots.len() {
                    inv.slots[i] = stack;
                }
            }
            SlotRef::Craft(i) => {
                if i < self.grid_len() {
                    self.grid[i] = stack;
                }
            }
            SlotRef::Result => {}
            SlotRef::Furnace(i) => {
                if i < self.furnace.slots.len() {
                    self.furnace.slots[i] = stack;
                }
            }
            SlotRef::Chest(i) => {
                if let Some(s) = &mut self.shulker {
                    if i < s.slots.len() {
                        s.slots[i] = stack;
                    }
                } else if let Some(e) = &mut self.ender {
                    if i < e.slots.len() {
                        let old = e.slots[i];
                        e.slots[i] = stack;
                        if stack.is_empty() || !stack.same_kind(old) {
                            e.raw[i] = None;
                        }
                    }
                } else if let Some(b) = &mut self.barrel {
                    if i < b.slots.len() {
                        b.slots[i] = stack;
                    }
                } else if i < self.chest.slots.len() {
                    self.chest.slots[i] = stack;
                }
            }
            SlotRef::Hopper(i) => {
                if i < self.hopper.slots.len() {
                    self.hopper.slots[i] = stack;
                }
            }
            SlotRef::Dispenser(i) => {
                if let Some(d) = &mut self.dispenser {
                    if i < d.slots.len() {
                        d.slots[i] = stack;
                    }
                }
            }
            SlotRef::EnchantItem
            | SlotRef::EnchantLapis
            | SlotRef::Brew(_)
            | SlotRef::StonecutterInput
            | SlotRef::Smithing(0..=2)
            | SlotRef::AnvilLeft
            | SlotRef::AnvilRight
            | SlotRef::Grindstone(0..=1)
            | SlotRef::Loom(0..=2)
            | SlotRef::Cartography(0..=1) => self.station_set_slot(slot, stack),
            SlotRef::VillagerInput(0) => {
                if let Some(merchant) = &mut self.merchant {
                    merchant.input1 = stack;
                }
            }
            SlotRef::VillagerInput(1) => {
                if let Some(merchant) = &mut self.merchant {
                    merchant.input2 = stack;
                }
            }
            SlotRef::BeaconPayment => {
                if let Some(beacon) = &mut self.beacon {
                    beacon.payment = stack;
                }
            }
            SlotRef::HorseSaddle => {
                if let Some(horse) = &mut self.horse {
                    horse.saddle = stack;
                }
            }
            SlotRef::HorseArmor => {
                if let Some(horse) = &mut self.horse {
                    horse.armor = stack;
                }
            }
            SlotRef::HorseStorage(i) => {
                if let Some(horse) = &mut self.horse {
                    if i < horse.storage.len() {
                        horse.storage[i] = stack;
                    }
                }
            }
            _ => {}
        }
    }

    /// `Slot.mayPlace` : le slot carburant n'accepte que les carburants
    /// (`FurnaceFuelSlot`), les slots de résultat n'acceptent aucun dépôt ;
    /// les slots d'**armure** n'acceptent que la pièce du bon type
    /// (`InventoryMenu` : `equipmentslot == Mob.getEquipmentSlotForItem`) ;
    /// les slots de coffre et de hopper acceptent tout.
    fn may_place(&self, slot: SlotRef, stack: ItemStack) -> bool {
        match slot {
            SlotRef::Furnace(furnace::SLOT_FUEL) => furnace::fuel_slot_accepts(stack),
            SlotRef::Furnace(furnace::SLOT_RESULT) | SlotRef::Result => false,
            SlotRef::EnchantItem
            | SlotRef::EnchantLapis
            | SlotRef::EnchantOffer(_)
            | SlotRef::Brew(_)
            | SlotRef::StonecutterInput
            | SlotRef::StonecutterResult
            | SlotRef::StonecutterRecipe(_)
            | SlotRef::Smithing(_)
            | SlotRef::AnvilLeft
            | SlotRef::AnvilRight
            | SlotRef::AnvilResult
            | SlotRef::Grindstone(_)
            | SlotRef::Loom(_)
            | SlotRef::LoomPattern(_)
            | SlotRef::Cartography(_) => self.station_may_place(slot, stack),
            // Paiements : tout item non vide est accepté, comme `Slot` par
            // défaut ; le résultat et les lignes d'offre n'acceptent rien.
            SlotRef::VillagerInput(_) => !stack.is_empty(),
            SlotRef::VillagerResult | SlotRef::VillagerOffer(_) => false,
            // `PaymentSlot.mayPlace` : tag `beacon_payment_items`, pile de 1.
            SlotRef::BeaconPayment => self
                .beacon
                .as_ref()
                .map(|b| b.may_place(stack))
                .unwrap_or(false),
            SlotRef::BeaconEffect(..)
            | SlotRef::BeaconUpgrade
            | SlotRef::BeaconConfirm
            | SlotRef::BeaconCancel => false,
            // `HorseInventoryMenu` : la selle exige `Items.SADDLE` et un slot
            // vide, l'armure `horse.isArmor(stack)`, le coffre n'existe que si
            // `hasChest`.
            SlotRef::HorseSaddle => {
                let name = item_name_of(stack);
                name == "saddle"
                    && self
                        .horse
                        .as_ref()
                        .is_some_and(|h| h.saddleable && h.saddle.is_empty())
            }
            SlotRef::HorseArmor => {
                let name = item_name_of(stack);
                self.horse.as_ref().is_some_and(|h| {
                    h.can_wear_armor
                        && if h.is_llama {
                            name.ends_with("_carpet")
                        } else {
                            name.ends_with("_horse_armor")
                        }
                })
            }
            SlotRef::HorseStorage(_) => self.horse.as_ref().is_some_and(|h| h.has_chest),
            // `ShulkerBoxSlot.mayPlace` : `Item.canFitInsideContainerItems()`,
            // faux pour toute boîte de shulker (`ShulkerBoxBlock`).
            SlotRef::Chest(_) if self.shulker.is_some() => {
                shulker_box::can_fit_inside_container(stack)
            }
            // Slots d'armure 36..40 (`Inventory.armor` : 36 = pieds … 39 = tête).
            // `Mob.getEquipmentSlotForItem` accepte aussi citrouille/têtes
            // (tête) et élytres (torse).
            SlotRef::Player(i) if (36..40).contains(&i) => {
                crate::inventory::armor_slot_index_for(stack)
                    .map(|slot| Inventory::armor_slot(slot) == i)
                    .unwrap_or(false)
            }
            _ => true,
        }
    }

    /// Gère un clic (gauche/droite) sur un slot — `ClickType.PICKUP`.
    pub fn click(&mut self, slot: SlotRef, right: bool, inv: &mut Inventory) {
        // `AbstractContainerMenu.doClick` : un slot non vide dont
        // `mayPickup` est faux (armure maudite en survie) ignore le clic.
        if self.cursed_armor_locked(slot, inv) {
            return;
        }
        // `AbstractContainerMenu.tryItemClickBehaviourOverride` : clic droit
        // (`SECONDARY`) avec un sac sur le curseur ou dans le slot.
        if self.try_bundle_override(slot, right, inv) {
            return;
        }
        let track_meta = Self::slot_has_meta_state(slot);
        let before_slot = if track_meta {
            self.slot_stack(slot, inv)
        } else {
            ItemStack::EMPTY
        };
        let before_slot_meta = if track_meta {
            self.slot_meta(slot, inv)
        } else {
            None
        };
        let before_cursor = self.cursor;
        let before_cursor_meta = self.cursor_meta.clone();
        match slot {
            SlotRef::Result => {
                // `RecipeBookComponent.slotClicked` : cliquer une case de craft
                // (ou le résultat) efface le fantôme.
                self.clear_ghost();
                self.take_result(inv, right);
            }
            // `FurnaceResultSlot.mayPlace == false` : retrait uniquement
            // (clic droit = moitié haute, comme le slot générique).
            SlotRef::Furnace(furnace::SLOT_RESULT) => {
                self.clear_ghost();
                self.take_furnace_result(inv, right);
            }
            SlotRef::Furnace(i) => {
                self.clear_ghost();
                if i < self.furnace.slots.len() {
                    // Un curseur non vide que le slot n'accepte pas ne fait rien
                    // (ni dépôt ni échange), comme `doClick` avec `mayPlace == false`.
                    if !self.cursor.is_empty() && !self.may_place(slot, self.cursor) {
                        return;
                    }
                    let mut s = self.furnace.slots[i];
                    click_slot(&mut s, &mut self.cursor, right);
                    self.furnace.slots[i] = s;
                }
            }
            SlotRef::Craft(i) => {
                self.clear_ghost();
                if i < self.grid_len() {
                    let mut s = self.grid[i];
                    click_slot(&mut s, &mut self.cursor, right);
                    self.grid[i] = s;
                    self.refresh();
                }
            }
            SlotRef::Chest(i) => {
                if let Some(s) = &mut self.shulker {
                    if i < s.slots.len() {
                        // `ShulkerBoxSlot.mayPlace` : le curseur porteur d'une
                        // boîte de shulker ne peut pas être déposé.
                        if !self.cursor.is_empty()
                            && !shulker_box::can_fit_inside_container(self.cursor)
                        {
                            return;
                        }
                        let mut slot = s.slots[i];
                        click_slot(&mut slot, &mut self.cursor, right);
                        s.slots[i] = slot;
                    }
                } else if let Some(e) = &mut self.ender {
                    if i < e.slots.len() {
                        let mut slot = e.slots[i];
                        let old = slot;
                        click_slot(&mut slot, &mut self.cursor, right);
                        if slot.is_empty() || !slot.same_kind(old) {
                            e.raw[i] = None;
                        }
                        e.slots[i] = slot;
                    }
                } else if let Some(b) = &mut self.barrel {
                    if i < b.slots.len() {
                        let mut s = b.slots[i];
                        click_slot(&mut s, &mut self.cursor, right);
                        b.slots[i] = s;
                    }
                } else if i < self.chest.slots.len() {
                    let mut s = self.chest.slots[i];
                    click_slot(&mut s, &mut self.cursor, right);
                    self.chest.slots[i] = s;
                }
            }
            SlotRef::Hopper(i) => {
                if i < self.hopper.slots.len() {
                    let mut s = self.hopper.slots[i];
                    click_slot(&mut s, &mut self.cursor, right);
                    self.hopper.slots[i] = s;
                }
            }
            SlotRef::Dispenser(i) => {
                if let Some(d) = &mut self.dispenser {
                    if i < d.slots.len() {
                        let mut s = d.slots[i];
                        click_slot(&mut s, &mut self.cursor, right);
                        d.slots[i] = s;
                    }
                }
            }
            SlotRef::Player(i) => {
                if i < inv.slots.len() {
                    // Un curseur non vide que le slot d'armure n'accepte pas ne
                    // fait rien (`mayPlace == false`), comme `doClick`.
                    if !self.cursor.is_empty() && !self.may_place(slot, self.cursor) {
                        return;
                    }
                    let mut s = inv.slots[i];
                    click_slot(&mut s, &mut self.cursor, right);
                    inv.slots[i] = s;
                }
            }
            SlotRef::EnchantItem
            | SlotRef::EnchantLapis
            | SlotRef::EnchantOffer(_)
            | SlotRef::Brew(_)
            | SlotRef::StonecutterInput
            | SlotRef::StonecutterResult
            | SlotRef::StonecutterRecipe(_)
            | SlotRef::Smithing(_)
            | SlotRef::AnvilLeft
            | SlotRef::AnvilRight
            | SlotRef::AnvilResult
            | SlotRef::Grindstone(_)
            | SlotRef::Loom(_)
            | SlotRef::LoomPattern(_)
            | SlotRef::Cartography(_) => self.station_click(slot, right, inv),
            SlotRef::VillagerInput(_) | SlotRef::VillagerResult | SlotRef::VillagerOffer(_) => {
                self.merchant_click(slot, right, inv)
            }
            SlotRef::BeaconPayment => {
                if let Some(beacon) = &mut self.beacon {
                    if !self.cursor.is_empty() && !beacon.may_place(self.cursor) {
                        return;
                    }
                    let mut s = beacon.payment;
                    click_slot(&mut s, &mut self.cursor, right);
                    beacon.payment = s;
                }
            }
            SlotRef::BeaconEffect(row, index) => {
                if !right {
                    if let Some(beacon) = &mut self.beacon {
                        beacon.select(row, index);
                    }
                }
            }
            SlotRef::BeaconUpgrade => {
                if !right {
                    if let Some(beacon) = &mut self.beacon {
                        beacon.select_upgrade();
                    }
                }
            }
            // « Done »/« Cancel » sont traités par `App` (fermeture de fenêtre
            // et écriture du block entity).
            SlotRef::BeaconConfirm | SlotRef::BeaconCancel => {}
            SlotRef::HorseSaddle | SlotRef::HorseArmor | SlotRef::HorseStorage(_) => {
                if !self.cursor.is_empty() && !self.may_place(slot, self.cursor) {
                    return;
                }
                if let Some(horse) = &mut self.horse {
                    let target = match slot {
                        SlotRef::HorseSaddle => Some(&mut horse.saddle),
                        SlotRef::HorseArmor => Some(&mut horse.armor),
                        SlotRef::HorseStorage(i) => horse.storage.get_mut(i),
                        _ => None,
                    };
                    if let Some(s) = target {
                        click_slot(s, &mut self.cursor, right);
                    }
                }
            }
        }
        if track_meta {
            self.reconcile_click_meta(
                slot,
                inv,
                before_slot,
                before_slot_meta,
                before_cursor,
                before_cursor_meta,
            );
        }
    }

    /// `AbstractContainerMenu.tryItemClickBehaviourOverride` : clic droit
    /// (`ClickAction.SECONDARY`) avec un `bundle` tenu par le curseur
    /// (`overrideStackedOnOther`) ou dans le slot cliqué
    /// (`overrideOtherStackedOnMe`). Retourne `true` si le clic a été traité.
    fn try_bundle_override(
        &mut self,
        slot: SlotRef,
        right: bool,
        inv: &mut Inventory,
    ) -> bool {
        use crate::container::bundle;
        if !right || !Self::slot_has_meta_state(slot) {
            return false;
        }
        let slot_stack = self.slot_stack(slot, inv);
        let cursor = self.cursor;
        let carried_bundle = bundle::is_bundle_stack(cursor);
        let slot_bundle = bundle::is_bundle_stack(slot_stack);
        if !carried_bundle && !slot_bundle {
            return false;
        }
        self.pending_bundle_sound = None;
        if carried_bundle {
            let mut bundle_meta = self.cursor_meta.clone().unwrap_or_default();
            let slot_meta = self.slot_meta(slot, inv);
            if slot_stack.is_empty() {
                // `removeOne(bundle)` puis `slot.safeInsert(removed)`.
                if let Some((removed, removed_meta)) = bundle::remove_one(&mut bundle_meta) {
                    self.cursor_meta = (!bundle_meta.is_empty()).then_some(bundle_meta);
                    self.set_slot_stack(slot, removed, inv);
                    self.set_slot_meta(slot, removed_meta, inv);
                    self.pending_bundle_sound = Some("item.bundle.remove_one");
                }
                return true;
            }
            if bundle::can_fit_inside_container(slot_stack) {
                let weight = bundle::stack_weight(slot_stack, slot_meta.as_ref());
                let capacity =
                    bundle::BUNDLE_MAX_WEIGHT - bundle::content_weight(&bundle_meta);
                let max_take = if weight > 0 {
                    (capacity / weight).clamp(0, u8::MAX as i32) as u8
                } else {
                    0
                };
                let take = slot_stack.count.min(max_take);
                if take > 0 {
                    let source = ItemStack {
                        count: take,
                        ..slot_stack
                    };
                    let added = bundle::add(&mut bundle_meta, source, slot_meta.as_ref());
                    if added > 0 {
                        let rest = slot_stack.count - added;
                        if rest == 0 {
                            self.set_slot_stack(slot, ItemStack::EMPTY, inv);
                            self.set_slot_meta(slot, None, inv);
                        } else {
                            self.set_slot_stack(
                                slot,
                                ItemStack {
                                    count: rest,
                                    ..slot_stack
                                },
                                inv,
                            );
                        }
                        self.cursor_meta = Some(bundle_meta);
                        self.pending_bundle_sound = Some("item.bundle.insert");
                    }
                }
            }
            // `overrideStackedOnOther` rend toujours `true` pour SECONDARY.
            return true;
        }
        // Le slot porte le sac : `overrideOtherStackedOnMe`.
        let mut bundle_meta = self.slot_meta(slot, inv).unwrap_or_default();
        let cursor_meta = self.cursor_meta.clone();
        if cursor.is_empty() {
            if let Some((removed, removed_meta)) = bundle::remove_one(&mut bundle_meta) {
                self.set_slot_meta(
                    slot,
                    (!bundle_meta.is_empty()).then_some(bundle_meta),
                    inv,
                );
                self.cursor = removed;
                self.cursor_meta = removed_meta;
                self.pending_bundle_sound = Some("item.bundle.remove_one");
            }
            return true;
        }
        if bundle::can_fit_inside_container(cursor) {
            let added = bundle::add(&mut bundle_meta, cursor, cursor_meta.as_ref());
            if added > 0 {
                if added >= cursor.count {
                    self.cursor = ItemStack::EMPTY;
                    self.cursor_meta = None;
                } else {
                    self.cursor.count -= added;
                }
                self.set_slot_meta(slot, Some(bundle_meta), inv);
                self.pending_bundle_sound = Some("item.bundle.insert");
            }
        }
        true
    }

    /// Ramasse le résultat de craft (équivalent `ResultSlot.onTake`).
    ///
    /// `ClickType.PICKUP` : bouton gauche = toute la pile ; bouton droit =
    /// moitié haute (`(count + 1) / 2`, `AbstractContainerMenu.doClick`). Dans
    /// les deux cas un exemplaire de chaque ingrédient est consommé (Vanilla
    /// `ResultSlot.onTake`, même si l'output n'est retiré que partiellement).
    fn take_result(&mut self, inv: &mut Inventory, right: bool) {
        let Some(result) = self.result else { return };

        // Quantité retirée : tout (gauche) ou moitié haute (droite) avec un
        // curseur vide. Curseur non vide et même item : `Slot.mayPlace` est
        // faux, la branche `isSameItem` retire tout ce qui rentre
        // (`tryRemove(clicked.count, espace)`), quel que soit le bouton.
        let requested = if right && self.cursor.is_empty() {
            (result.count + 1) / 2
        } else {
            result.count
        };
        let take = if self.cursor.is_empty() {
            requested.min(result.max_stack().max(1))
        } else if self.cursor.same_kind(result) {
            requested.min(self.cursor.max_stack().saturating_sub(self.cursor.count))
        } else {
            0
        };
        if take == 0 {
            return;
        }

        if self.cursor.is_empty() {
            self.cursor = ItemStack {
                count: take,
                ..result
            };
        } else {
            self.cursor.count += take;
        }
        // NBT du résultat (bouclier décoré, recettes spéciales) : il
        // accompagne la pile prise. Les recettes ordinaires n'en produisent pas.
        if let Some(meta) = self.result_meta.clone() {
            self.cursor_meta = Some(meta);
        }

        self.consume_craft_ingredients(inv);
        self.refresh();
        // Obtenir l'item crafté débloque les recettes qui l'utilisent comme
        // ingrédient (`ServerRecipeBook`, acquisition).
        recipe_book::note_stack(result);
        let _ = inv;
    }

    /// Prend le résultat du fourneau (`FurnaceResultSlot`, lecture seule) :
    /// va sur le curseur, le slot se vide. Clic droit = moitié haute.
    fn take_furnace_result(&mut self, _inv: &mut Inventory, right: bool) {
        let out = self.furnace.slots[furnace::SLOT_RESULT];
        if out.is_empty() {
            return;
        }
        let requested = if right && self.cursor.is_empty() {
            (out.count + 1) / 2
        } else {
            out.count
        };
        // `FurnaceResultSlot.mayPickup` : le curseur doit pouvoir accueillir la
        // quantité retirée ; un curseur d'un autre item bloque le retrait.
        let take = if self.cursor.is_empty() {
            requested
        } else if self.cursor.same_kind(out) {
            requested.min(self.cursor.max_stack().saturating_sub(self.cursor.count))
        } else {
            0
        };
        if take == 0 {
            return;
        }
        if self.cursor.is_empty() {
            self.cursor = ItemStack { count: take, ..out };
        } else {
            self.cursor.count += take;
        }
        // Le slot de résultat ne garde que l'excédent (Vanilla `tryRemove`).
        self.furnace.slots[furnace::SLOT_RESULT].count -= take;
        if self.furnace.slots[furnace::SLOT_RESULT].count == 0 {
            self.furnace.slots[furnace::SLOT_RESULT] = ItemStack::EMPTY;
        }
        // `FurnaceResultSlot.checkTakeAchievements` : l'expérience accumulée
        // par les cuissons est versée au joueur à la prise du résultat.
        self.pending_xp += self.furnace.take_stored_xp();
    }

    /// Draine les points d'expérience gagnés dans la fenêtre (fonte) pour que
    /// l'app les ajoute à `worlds.experience`. Retourne `0` s'il n'y a rien.
    /// Les bases de bonus de meule sont écartées sans tirage (variante
    /// déterministe ; l'App utilise `take_pending_xp_with_rolls`).
    pub fn take_pending_xp(&mut self) -> i32 {
        self.pending_xp_rolls.clear();
        std::mem::take(&mut self.pending_xp)
    }

    /// Variante pour l'App : renvoie `(base, bases_bonus_meule)`. Chaque base
    /// `i1 > 0` reçoit `nextInt(i1)` de `GrindstoneMenu.getExperienceAmount`.
    pub fn take_pending_xp_with_rolls(&mut self) -> (i32, Vec<i32>) {
        (
            std::mem::take(&mut self.pending_xp),
            std::mem::take(&mut self.pending_xp_rolls),
        )
    }

    /// Consomme un ingrédient par case non vide de la grille (`ResultSlot.onTake`)
    /// puis réapplique les restes de la recette (`getRemainingItems`) :
    ///   · case vide après consommation → le reste y est posé ;
    ///   · même item et mêmes métadonnées que ce qui reste → compteurs cumulés ;
    ///   · sinon le reste part dans l'inventaire du joueur, et l'excédent d'un
    ///     inventaire plein est mis dans `craft_overflow` pour être lâché au
    ///     sol par l'app (`ResultSlot.onTake` → `player.drop`).
    fn consume_craft_ingredients(&mut self, inv: &mut Inventory) {
        let remaining = std::mem::take(&mut self.craft_remaining);
        for i in 0..self.grid_len() {
            let s = &mut self.grid[i];
            if !s.is_empty() {
                s.count -= 1;
                if s.count == 0 {
                    *s = ItemStack::EMPTY;
                }
            }
        }
        for (i, rem, rem_meta) in remaining {
            if i >= self.grid_len() || rem.is_empty() {
                continue;
            }
            if self.grid[i].is_empty() {
                self.grid[i] = rem;
                self.grid_meta[i] = rem_meta;
            } else if self.grid[i].same_kind(rem)
                && self.grid_meta[i].as_ref() == rem_meta.as_ref()
            {
                self.grid[i].count = self.grid[i].count.saturating_add(rem.count);
            } else {
                let leftover_meta = rem_meta.clone();
                let leftover = inv.add_stack_with_meta_remainder(rem, rem_meta);
                if !leftover.is_empty() {
                    self.craft_overflow.push((leftover, leftover_meta));
                }
            }
        }
    }

    /// Restes de recette non rangés (inventaire plein) à lâcher au sol par
    /// l'appelant (`player.drop(remainder, false)`).
    pub fn take_craft_overflow(&mut self) -> Vec<(ItemStack, Option<ItemMeta>)> {
        std::mem::take(&mut self.craft_overflow)
    }

    /// Rend au joueur l'item tenu par le curseur (à la fermeture de la fenêtre,
    /// `AbstractContainerMenu.removed` → `placeItemBackInInventory`).
    /// L'identité bloc/item et le NBT sont préservés ; retourne l'excédent que
    /// l'inventaire plein n'a pas pu prendre (à jeter au sol par l'appelant,
    /// comme `placeItemBackInInventory`).
    pub fn return_cursor_remainder(
        &mut self,
        inv: &mut Inventory,
    ) -> Option<(ItemStack, Option<ItemMeta>)> {
        if self.cursor.is_empty() {
            return None;
        }
        let meta = self.cursor_meta.take();
        let meta_for_overflow = meta.clone();
        let leftover = inv.add_stack_with_meta_remainder(self.cursor, meta);
        self.cursor = ItemStack::EMPTY;
        if leftover.is_empty() {
            None
        } else {
            Some((leftover, meta_for_overflow))
        }
    }

    /// Variante sans excédent (compatibilité) : l'excédent éventuel est perdu.
    pub fn return_cursor(&mut self, inv: &mut Inventory) {
        let _ = self.return_cursor_remainder(inv);
    }

    /// Rend au joueur les ingrédients restants dans la grille (à la fermeture,
    /// `AbstractContainerMenu.clearContainer` : remise à l'inventaire, excédent
    /// au sol). Retourne les piles non ajoutées (avec leur NBT) pour que
    /// l'appelant les jette au sol.
    /// Sans effet pour les block entities : leurs slots restent dans le bloc.
    pub fn return_grid_remainder(
        &mut self,
        inv: &mut Inventory,
    ) -> Vec<(ItemStack, Option<ItemMeta>)> {
        let mut overflow = Vec::new();
        for i in 0..self.grid_len() {
            let s = self.grid[i];
            let meta = self.grid_meta[i].take();
            let leftover = inv.add_stack_with_meta_remainder(s, meta.clone());
            if !leftover.is_empty() {
                overflow.push((leftover, meta));
            }
            self.grid[i] = ItemStack::EMPTY;
        }
        self.result = None;
        self.result_meta = None;
        overflow
    }

    /// Variante sans excédent (compatibilité) : l'excédent éventuel est perdu.
    pub fn return_grid(&mut self, inv: &mut Inventory) {
        let _ = self.return_grid_remainder(inv);
    }

    // ─────────────────── Shift-clic (`quickMoveStack`) ──────────────────────

    /// Slots de la fenêtre dans l'**ordre Vanilla du menu**
    /// (`AbstractContainerMenu.slots`) : le résultat d'abord, puis les slots du
    /// conteneur, puis l'inventaire joueur (sac, hotbar), l'off-hand en dernier
    /// pour l'inventaire.
    ///
    /// `ChestMenu` : grille du coffre (rangées×9), puis sac, hotbar.
    /// `HopperMenu` : 5 slots, puis sac, hotbar.
    pub fn menu_slots(&self) -> Vec<SlotRef> {
        let mut v = Vec::with_capacity(54 + 36);
        match self.kind {
            ContainerKind::PlayerInventory => {
                v.push(SlotRef::Result);
                v.extend((0..4).map(SlotRef::Craft)); // grille 2×2
                v.extend((0..4).map(|k| SlotRef::Player(39 - k))); // armure
                v.extend((9..36).map(SlotRef::Player)); // sac principal
                v.extend((0..9).map(SlotRef::Player)); // hotbar
                v.push(SlotRef::Player(40)); // off-hand
            }
            ContainerKind::Crafting => {
                v.push(SlotRef::Result);
                v.extend((0..9).map(SlotRef::Craft)); // grille 3×3
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
                v.extend((0..furnace::FURNACE_SLOTS).map(SlotRef::Furnace));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Chest | ContainerKind::ShulkerBox => {
                // Coffre simple/double, tonneau, coffre de l'Ender **ou** boîte
                // de shulker : 27/54 slots ; `slot_stack` route selon
                // `self.shulker`/`self.ender`/`self.barrel`.
                v.extend((0..self.container_slots()).map(SlotRef::Chest));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Hopper => {
                v.extend((0..crate::world::block_entity::HOPPER_SLOTS).map(SlotRef::Hopper));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Dispenser => {
                // `DispenserMenu` : 9 slots machine (3×3), puis sac, hotbar.
                v.extend((0..DISPENSER_SLOTS).map(SlotRef::Dispenser));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Enchanting => {
                v.push(SlotRef::EnchantItem);
                v.push(SlotRef::EnchantLapis);
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Brewing => {
                v.extend((0..5).map(SlotRef::Brew));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Stonecutter => {
                v.push(SlotRef::StonecutterInput);
                v.push(SlotRef::StonecutterResult);
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Smithing => {
                v.extend((0..4).map(SlotRef::Smithing));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Anvil => {
                v.push(SlotRef::AnvilLeft);
                v.push(SlotRef::AnvilRight);
                v.push(SlotRef::AnvilResult);
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Grindstone => {
                v.extend((0..2).map(SlotRef::Grindstone));
                v.push(SlotRef::Grindstone(2));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Loom => {
                v.extend((0..4).map(SlotRef::Loom));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::CartographyTable => {
                v.extend((0..3).map(SlotRef::Cartography));
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Villager => {
                v.push(SlotRef::VillagerInput(0));
                v.push(SlotRef::VillagerInput(1));
                v.push(SlotRef::VillagerResult);
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Beacon => {
                // `BeaconMenu` : slot de paiement puis inventaire joueur.
                v.push(SlotRef::BeaconPayment);
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
            ContainerKind::Horse => {
                v.push(SlotRef::HorseSaddle);
                v.push(SlotRef::HorseArmor);
                if let Some(h) = self.horse.as_ref().filter(|h| h.has_chest) {
                    v.extend((0..h.storage.len()).map(SlotRef::HorseStorage));
                }
                v.extend((9..36).map(SlotRef::Player));
                v.extend((0..9).map(SlotRef::Player));
            }
        }
        v
    }

    /// Transfert rapide (shift-clic) — `AbstractContainerMenu.quickMoveStack`.
    pub fn quick_move(&mut self, slot: SlotRef, inv: &mut Inventory) {
        // `ClickType.QUICK_MOVE` : `slot.mayPickup(player)` obligatoire.
        if self.cursed_armor_locked(slot, inv) {
            return;
        }
        // Un clic sur une case de craft efface le fantôme (`slotClicked`).
        if matches!(
            slot,
            SlotRef::Craft(_) | SlotRef::Result | SlotRef::Furnace(_)
        ) {
            self.clear_ghost();
        }
        // `ResultSlot` + `AbstractContainerMenu.doClick(QUICK_MOVE)` : le
        // shift-clic répète `quickMoveStack` tant que le résultat se remplit
        // (craft du maximum possible, 2×2 comme 3×3).
        if slot == SlotRef::Result && self.kind.grid_dim() > 0 {
            self.quick_move_craft_result(inv);
            return;
        }
        let order = self.menu_slots();
        let Some(from) = order.iter().position(|s| *s == slot) else {
            return;
        };
        if self.merchant.is_some() {
            self.quick_move_merchant(slot, from, inv);
            return;
        }
        let before_stacks: Vec<ItemStack> =
            order.iter().map(|s| self.slot_stack(*s, inv)).collect();
        let before_metas: Vec<Option<ItemMeta>> = order
            .iter()
            .map(|s| self.slot_meta(*s, inv))
            .collect();
        let mut stacks: Vec<ItemStack> = order.iter().map(|s| self.slot_stack(*s, inv)).collect();
        let mut stack = stacks[from];
        if stack.is_empty() {
            return;
        }

        let moved = match self.kind {
            ContainerKind::PlayerInventory => {
                quick_move_player_inventory(from, &mut stack, &mut stacks)
            }
            ContainerKind::Crafting => quick_move_crafting(from, &mut stack, &mut stacks),
            ContainerKind::Furnace | ContainerKind::Smoker | ContainerKind::BlastFurnace => {
                let kind = self.kind.furnace_kind().unwrap_or_default();
                quick_move_furnace(from, &mut stack, &mut stacks, kind)
            }
            ContainerKind::Chest => quick_move_chest(from, &mut stack, &mut stacks),
            ContainerKind::ShulkerBox => {
                // `ShulkerBoxMenu.quickMoveStack` : conteneur → joueur ; joueur
                // → boîte uniquement si `ShulkerBoxSlot.mayPlace` accepte
                // (aucune boîte de shulker rangée dans une boîte de shulker).
                let n = stacks.len().saturating_sub(36);
                if from < n {
                    move_item_stack_to(&mut stacks, &mut stack, n, n + 36, true)
                } else if shulker_box::can_fit_inside_container(stack) {
                    move_item_stack_to(&mut stacks, &mut stack, 0, n, false)
                } else {
                    false
                }
            }
            ContainerKind::Hopper => quick_move_hopper(from, &mut stack, &mut stacks),
            ContainerKind::Dispenser => quick_move_dispenser(from, &mut stack, &mut stacks),
            ContainerKind::Enchanting
            | ContainerKind::Brewing
            | ContainerKind::Stonecutter
            | ContainerKind::Smithing
            | ContainerKind::Anvil
            | ContainerKind::Grindstone
            | ContainerKind::Loom
            | ContainerKind::CartographyTable => {
                stations::quick_move_station(self, from, &mut stacks, &mut stack)
            }
            ContainerKind::Villager => false,
            ContainerKind::Beacon => quick_move_beacon(from, &mut stack, &mut stacks),
            ContainerKind::Horse => {
                let is_llama = self.horse.as_ref().is_some_and(|h| h.is_llama);
                let can_wear_armor = self
                    .horse
                    .as_ref()
                    .is_some_and(|h| h.can_wear_armor);
                quick_move_horse(from, &mut stack, &mut stacks, is_llama, can_wear_armor)
            }
        };
        if !moved {
            return;
        }
        // Une pile vidée par le transfert redevient `EMPTY` (Vanilla ne stocke
        // jamais de pile à 0).
        if stack.count == 0 {
            stack = ItemStack::EMPTY;
        }
        stacks[from] = stack;
        // Résultat de fourneau **entièrement** déplacé : verse l'expérience
        // accumulée (même règle que le clic, `FurnaceResultSlot`).
        if self.kind.is_furnace()
            && order.get(from) == Some(&SlotRef::Furnace(furnace::SLOT_RESULT))
            && !before_stacks[from].is_empty()
            && stack.is_empty()
        {
            self.pending_xp += self.furnace.take_stored_xp();
        }
        for (i, s) in order.iter().enumerate() {
            self.set_slot_stack(*s, stacks[i], inv);
        }
        self.transfer_meta_after_move(&order, &before_stacks, &before_metas, inv);
        // Résultat de craft déplacé : consomme les ingrédients (comme
        // `ResultSlot.onTake`), puis recalcule le résultat.
        if self.kind.grid_dim() > 0 && slot == SlotRef::Result {
            if let Some(result) = self.result {
                recipe_book::note_stack(result);
            }
            self.clear_ghost();
            self.consume_craft_ingredients(inv);
        }
        if self.kind.grid_dim() > 0 {
            self.refresh();
        }
    }

    /// Shift-clic sur le résultat de craft : craft répété tant que l'inventaire
    /// peut accueillir la pile de résultat **entière** (Vanilla
    /// `AbstractContainerMenu.doClick` boucle sur `quickMoveStack` tant que le
    /// slot de résultat se remplit). Sans place, la grille reste intacte.
    fn quick_move_craft_result(&mut self, inv: &mut Inventory) -> bool {
        let indices: Vec<usize> = (9..36).chain(0..9).collect();
        // Résultat porteur de NBT (bouclier décoré) : `ItemStack.isSameItemSameTags`
        // interdit la fusion avec un bouclier uni, il faut un slot vide.
        if let Some(meta) = self.result_meta.clone() {
            let Some(result) = self.result else {
                return false;
            };
            let Some(&slot) = indices.iter().find(|i| inv.slots[**i].is_empty()) else {
                return false;
            };
            inv.slots[slot] = result;
            inv.set_meta(slot, Some(meta));
            recipe_book::note_stack(result);
            self.consume_craft_ingredients(inv);
            self.refresh();
            return true;
        }
        let mut crafted = false;
        loop {
            let Some(result) = self.result else { break };
            let mut stacks: Vec<ItemStack> = indices.iter().map(|i| inv.slots[*i]).collect();
            let count = stacks.len();
            let mut moving = result;
            let moved = move_item_stack_to(&mut stacks, &mut moving, 0, count, true);
            if !moved || !moving.is_empty() {
                // Vanilla ne consomme pas les ingrédients si l'output ne peut
                // pas être déplacé en totalité (`ResultSlot.onTake`).
                break;
            }
            for (k, i) in indices.iter().enumerate() {
                inv.slots[*i] = stacks[k];
            }
            recipe_book::note_stack(result);
            self.consume_craft_ingredients(inv);
            self.refresh();
            crafted = true;
        }
        crafted
    }

    // ─────────────── Échange avec la hotbar (`ClickType.SWAP`) ───────────────

    /// Touche 1-9 sur un slot : échange avec la hotbar (`ClickType.SWAP`).
    /// Les slots de résultat (`mayPlace == false`) ne peuvent que se vider.
    pub fn swap_with_hotbar(&mut self, slot: SlotRef, hotbar: usize, inv: &mut Inventory) {
        self.swap_with_inventory_slot(slot, hotbar, inv);
    }

    /// Touche **F** sur un slot : échange avec l'off-hand
    /// (`InventoryMenu.SHIELD_SLOT` = 40, `ClickType.SWAP` bouton 40).
    pub fn swap_with_offhand(&mut self, slot: SlotRef, inv: &mut Inventory) {
        self.swap_with_inventory_slot(slot, crate::inventory::OFFHAND_SLOT, inv);
    }

    fn swap_with_inventory_slot(&mut self, slot: SlotRef, hotbar: usize, inv: &mut Inventory) {
        if hotbar >= crate::inventory::HOTBAR_SIZE && hotbar != crate::inventory::OFFHAND_SLOT {
            return;
        }
        // `ClickType.SWAP` : `slot.mayPickup(player)` pour retirer/échanger.
        if self.cursed_armor_locked(slot, inv) {
            return;
        }
        // `AbstractContainerScreen.checkHotbarKeyPressed` n'envoie `SWAP` que
        // si le curseur est vide.
        if !self.cursor.is_empty() {
            return;
        }
        // Les boutons/lignes de recette ne sont pas des slots de menu : aucun
        // échange possible (sinon duplication de l'item affiché).
        if matches!(
            slot,
            SlotRef::EnchantOffer(_)
                | SlotRef::StonecutterRecipe(_)
                | SlotRef::LoomPattern(_)
                | SlotRef::VillagerOffer(_)
                | SlotRef::BeaconEffect(..)
                | SlotRef::BeaconUpgrade
                | SlotRef::BeaconConfirm
                | SlotRef::BeaconCancel
        ) {
            return;
        }
        // Un clic sur une case de craft efface le fantôme (`slotClicked`).
        if matches!(
            slot,
            SlotRef::Craft(_) | SlotRef::Result | SlotRef::Furnace(_)
        ) {
            self.clear_ghost();
        }
        let hotbar_stack = inv.slots[hotbar];
        let hotbar_meta = inv.meta(hotbar).cloned();
        let slot_stack = self.slot_stack(slot, inv);
        let slot_meta = self.slot_meta(slot, inv);
        let track_meta = Self::slot_has_meta_state(slot);
        if hotbar_stack.is_empty() && slot_stack.is_empty() {
            return;
        }
        match slot {
            SlotRef::Result => {
                // Retrait du résultat vers la hotbar (hotbar vide uniquement).
                if !slot_stack.is_empty() && hotbar_stack.is_empty() {
                    inv.slots[hotbar] = slot_stack;
                    if let Some(meta) = self.result_meta.clone() {
                        inv.set_meta(hotbar, Some(meta));
                    }
                    recipe_book::note_stack(slot_stack);
                    self.clear_ghost();
                    self.consume_craft_ingredients(inv);
                    self.refresh();
                }
            }
            SlotRef::Furnace(furnace::SLOT_RESULT) => {
                if !slot_stack.is_empty() && hotbar_stack.is_empty() {
                    inv.slots[hotbar] = slot_stack;
                    self.furnace.slots[furnace::SLOT_RESULT] = ItemStack::EMPTY;
                    self.pending_xp += self.furnace.take_stored_xp();
                }
            }
            SlotRef::StonecutterResult
            | SlotRef::Smithing(3)
            | SlotRef::AnvilResult
            | SlotRef::Grindstone(2)
            | SlotRef::Loom(3)
            | SlotRef::Cartography(2) => {
                if hotbar_stack.is_empty() && self.cursor.is_empty() {
                    self.station_click(slot, false, inv);
                    if !self.cursor.is_empty() {
                        inv.slots[hotbar] = self.cursor;
                        self.cursor = ItemStack::EMPTY;
                    }
                }
            }
            SlotRef::VillagerResult => {
                if hotbar_stack.is_empty() && self.cursor.is_empty() {
                    self.merchant_click(slot, false, inv);
                    if !self.cursor.is_empty() {
                        inv.slots[hotbar] = self.cursor;
                        self.cursor = ItemStack::EMPTY;
                    }
                }
            }
            SlotRef::EnchantOffer(_)
            | SlotRef::StonecutterRecipe(_)
            | SlotRef::LoomPattern(_)
            | SlotRef::VillagerOffer(_) => {}
            SlotRef::BeaconEffect(..)
            | SlotRef::BeaconUpgrade
            | SlotRef::BeaconConfirm
            | SlotRef::BeaconCancel => {}
            _ => {
                if hotbar_stack.is_empty() {
                    self.set_slot_stack(slot, ItemStack::EMPTY, inv);
                    inv.slots[hotbar] = slot_stack;
                } else if slot_stack.is_empty() {
                    if self.may_place(slot, hotbar_stack) {
                        self.set_slot_stack(slot, hotbar_stack, inv);
                        inv.slots[hotbar] = ItemStack::EMPTY;
                    }
                } else if self.may_place(slot, hotbar_stack) {
                    self.set_slot_stack(slot, hotbar_stack, inv);
                    inv.slots[hotbar] = slot_stack;
                }
            }
        }
        if track_meta {
            let after_slot = self.slot_stack(slot, inv);
            let after_hotbar = inv.slots[hotbar];
            if hotbar_stack.is_empty() && !slot_stack.is_empty() {
                // Slot → hotbar.
                inv.set_meta(hotbar, slot_meta);
                if after_slot.is_empty() {
                    self.set_slot_meta(slot, None, inv);
                }
            } else if slot_stack.is_empty() && !hotbar_stack.is_empty() {
                // Hotbar → slot.
                self.set_slot_meta(slot, hotbar_meta, inv);
                if after_hotbar.is_empty() {
                    inv.set_meta(hotbar, None);
                }
            } else if !hotbar_stack.is_empty() && !slot_stack.is_empty() {
                // Échange des deux piles.
                self.set_slot_meta(slot, hotbar_meta, inv);
                inv.set_meta(hotbar, slot_meta);
            }
        }
    }

    // ────────────── Clic hors fenêtre (`slotId -999`) ──────────────

    /// Clic hors de la fenêtre avec un item porté — branche `slotId == -999` de
    /// `AbstractContainerMenu.doClick` : bouton gauche = toute la pile,
    /// bouton droit = un seul item. Retourne la pile à jeter.
    pub fn drop_cursor(&mut self, one: bool) -> ItemStack {
        if self.cursor.is_empty() {
            return ItemStack::EMPTY;
        }
        if one {
            let dropped = ItemStack {
                count: 1,
                ..self.cursor
            };
            self.cursor.count -= 1;
            if self.cursor.count == 0 {
                self.cursor = ItemStack::EMPTY;
            }
            dropped
        } else {
            std::mem::replace(&mut self.cursor, ItemStack::EMPTY)
        }
    }

    /// `ClickType.THROW` (`AbstractContainerScreen.keyPressed`) : jette la
    /// pile du slot, ou **un** exemplaire si `single` (Ctrl+Q). Retourne la
    /// pile jetée et ses métadonnées.
    pub fn throw_slot(
        &mut self,
        slot: SlotRef,
        inv: &mut Inventory,
        single: bool,
    ) -> Option<(ItemStack, Option<ItemMeta>)> {
        // Slot de résultat : le retrait direct contournerait `onTake`
        // (consommation des ingrédients / XP de fonte).
        if matches!(slot, SlotRef::Result | SlotRef::VillagerResult) {
            return None;
        }
        // `Slot.safeTake` → `tryRemove` → `mayPickup`.
        if self.cursed_armor_locked(slot, inv) {
            return None;
        }
        let stack = self.slot_stack(slot, inv);
        if stack.is_empty() {
            return None;
        }
        let meta = self.slot_meta(slot, inv);
        let (thrown, remaining) = if single && stack.count > 1 {
            (
                ItemStack {
                    count: 1,
                    ..stack
                },
                ItemStack {
                    count: stack.count - 1,
                    ..stack
                },
            )
        } else {
            (stack, ItemStack::EMPTY)
        };
        self.set_slot_stack(slot, remaining, inv);
        if remaining.is_empty() {
            self.set_slot_meta(slot, None, inv);
        }
        if self.kind.grid_dim() > 0 {
            self.refresh();
        }
        Some((thrown, meta))
    }

    // ───────── Double-clic (`ClickType.PICKUP_ALL`) ─────────

    /// Enregistre l'appui d'un clic et retourne `true` si c'est un double-clic
    /// Vanilla : même slot, même bouton, moins de 250 ms
    /// (`AbstractContainerScreen.doubleclick`).
    ///
    /// Le double-clic est **consommé** : `AbstractContainerScreen.mouseReleased`
    /// remet `lastButtonClickTime` à zéro après un `PICKUP_ALL`, donc un
    /// troisième clic rapproché redevient un clic simple.
    pub fn note_click(&mut self, slot: SlotRef, right: bool) -> bool {
        let now = Instant::now();
        let double = self
            .last_click
            .is_some_and(|(last_slot, last_right, last_time)| {
                last_slot == slot
                    && last_right == right
                    && now.duration_since(last_time) < DOUBLE_CLICK_DELAY
            });
        self.last_click = if double {
            None
        } else {
            Some((slot, right, now))
        };
        double
    }

    /// Oublie le dernier clic (fermeture / changement de fenêtre).
    pub fn reset_click_tracking(&mut self) {
        self.last_click = None;
        self.quick_craft = None;
        self.skip_next_release = false;
        self.pending_pickup_all = None;
    }

    /// Arme un `PICKUP_ALL` qui sera joué au relâchement.
    pub fn set_pending_pickup_all(&mut self, slot: SlotRef) {
        self.pending_pickup_all = Some(slot);
    }

    /// Récupère (et efface) le `PICKUP_ALL` en attente.
    pub fn take_pending_pickup_all(&mut self) -> Option<SlotRef> {
        self.pending_pickup_all.take()
    }

    pub fn pending_pickup_all(&self) -> Option<SlotRef> {
        self.pending_pickup_all
    }

    /// Un relâchement doit-il être ignoré (le clic a déjà été joué à l'appui) ?
    pub fn mark_skip_release(&mut self) {
        self.skip_next_release = true;
    }

    /// Consomme le drapeau `skipNextRelease`.
    pub fn take_skip_release(&mut self) -> bool {
        std::mem::take(&mut self.skip_next_release)
    }

    /// Vrai si le joueur de cette fenêtre est en créatif
    /// (`Player.isCreative()`).
    fn is_player_creative(&self) -> bool {
        self.player_creative || self.creative.is_some()
    }

    /// `InventoryMenu.ArmorSlot.mayPickup` : une pièce d'armure
    /// (`SlotRef::Player(36..40)`) non vide portant la malédiction du lien
    /// (`binding_curse`) ne peut être retirée qu'en créatif. Refuse donc prise,
    /// échange, shift-clic, touche 1-9/F et jet.
    fn cursed_armor_locked(&self, slot: SlotRef, inv: &Inventory) -> bool {
        if self.is_player_creative() {
            return false;
        }
        let SlotRef::Player(i) = slot else {
            return false;
        };
        if !(36..40).contains(&i) {
            return false;
        }
        let stack = inv.slots.get(i).copied().unwrap_or(ItemStack::EMPTY);
        if stack.is_empty() {
            return false;
        }
        inv.meta(i).is_some_and(|m| m.level("binding_curse") > 0)
    }

    /// Un slot peut-il être vidé par un clic (`Slot.mayPickup`) ? Les boutons
    /// d'offre du marchand et les lignes de recettes ne sont pas des slots ;
    /// l'armure maudite en survie suit `ArmorSlot.mayPickup`.
    fn may_pickup(&self, slot: SlotRef, inv: &Inventory) -> bool {
        if self.cursed_armor_locked(slot, inv) {
            return false;
        }
        !matches!(
            slot,
            SlotRef::EnchantOffer(_)
                | SlotRef::StonecutterRecipe(_)
                | SlotRef::LoomPattern(_)
                | SlotRef::VillagerOffer(_)
                | SlotRef::BeaconEffect(..)
                | SlotRef::BeaconUpgrade
                | SlotRef::BeaconConfirm
                | SlotRef::BeaconCancel
        )
    }

    /// `InventoryMenu.canTakeItemForPickAll` / `AbstractContainerMenu` : le
    /// ramassage par double-clic ne touche jamais un slot de résultat (sinon
    /// l'output serait pris sans consommer les ingrédients).
    fn can_pick_all_slot(slot: SlotRef) -> bool {
        matches!(
            slot,
            SlotRef::Player(_)
                | SlotRef::Craft(_)
                | SlotRef::Furnace(0..=1)
                | SlotRef::Chest(_)
                | SlotRef::Hopper(_)
                | SlotRef::Dispenser(_)
                | SlotRef::EnchantItem
                | SlotRef::EnchantLapis
                | SlotRef::Brew(_)
                | SlotRef::StonecutterInput
                | SlotRef::Smithing(0..=2)
                | SlotRef::AnvilLeft
                | SlotRef::AnvilRight
                | SlotRef::VillagerInput(_)
                | SlotRef::BeaconPayment
        )
    }

    /// Double-clic (`ClickType.PICKUP_ALL`) : aspire dans le curseur toutes les
    /// piles identiques de la fenêtre, dans l'ordre du menu (bouton droit =
    /// ordre inverse), en deux passes : d'abord les piles incomplètes, puis les
    /// piles pleines (`AbstractContainerMenu.doClick`, branche PICKUP_ALL).
    pub fn pickup_all(&mut self, slot: SlotRef, right: bool, inv: &mut Inventory) -> bool {
        if self.cursor.is_empty() {
            return false;
        }
        if self.kind.grid_dim() > 0 {
            self.clear_ghost();
        }
        // Condition Vanilla : le slot double-cliqué doit être vide ou non
        // prélevable (après le premier clic d'un double-clic).
        let clicked = self.slot_stack(slot, inv);
        if !clicked.is_empty() && self.may_pickup(slot, inv) {
            return false;
        }
        let order = self.menu_slots();
        let cursor_max = self.cursor.max_stack().max(1) as u32;
        let cursor_meta = self.cursor_meta.clone();
        let mut moved = false;
        for pass in 0..2 {
            let indices: Vec<usize> = if right {
                (0..order.len()).rev().collect()
            } else {
                (0..order.len()).collect()
            };
            for i in indices {
                if self.cursor.count >= cursor_max as u8 {
                    break;
                }
                let target_slot = order[i];
                if !Self::can_pick_all_slot(target_slot) || !self.may_pickup(target_slot, inv) {
                    continue;
                }
                let target = self.slot_stack(target_slot, inv);
                if target.is_empty() {
                    continue;
                }
                let target_meta = self.slot_meta(target_slot, inv);
                // Vanilla `ItemStack.isSameItemSameComponents` : même item,
                // mêmes dégâts et mêmes composants NBT.
                if !target.same_kind(self.cursor)
                    || target.damage != self.cursor.damage
                    || target_meta != cursor_meta
                {
                    continue;
                }
                // Passe 0 : uniquement les piles non pleines (les piles
                // pleines sont traitées en passe 1).
                if pass == 0 && target.count == target.max_stack().max(1) {
                    continue;
                }
                let space = cursor_max.saturating_sub(self.cursor.count as u32);
                let take = space.min(target.count as u32) as u8;
                if take == 0 {
                    continue;
                }
                let mut remaining = target;
                remaining.count -= take;
                if remaining.count == 0 {
                    self.set_slot_stack(target_slot, ItemStack::EMPTY, inv);
                    self.set_slot_meta(target_slot, None, inv);
                } else {
                    self.set_slot_stack(target_slot, remaining, inv);
                }
                if self.cursor.is_empty() {
                    self.cursor = ItemStack {
                        count: take,
                        ..target
                    };
                    self.cursor_meta = target_meta;
                } else {
                    self.cursor.count += take;
                }
                moved = true;
            }
        }
        if moved && self.kind.grid_dim() > 0 {
            // Une case de grille vidée change le résultat de craft.
            self.refresh();
        }
        moved
    }

    // ───────── Clic molette créatif (`ClickType.CLONE`) ─────────

    /// Clic molette en créatif : copie une pile **pleine** du slot dans le
    /// curseur sans vider le slot (`AbstractContainerMenu.doClick`, branche
    /// CLONE, `Slot.safeClone`). Sans effet si le curseur n'est pas vide.
    pub fn clone_slot(&mut self, slot: SlotRef, inv: &mut Inventory) -> bool {
        if !self.cursor.is_empty() {
            return false;
        }
        // Les boutons/lignes de recette ne sont pas des slots réels.
        if matches!(
            slot,
            SlotRef::EnchantOffer(_)
                | SlotRef::StonecutterRecipe(_)
                | SlotRef::LoomPattern(_)
                | SlotRef::VillagerOffer(_)
                | SlotRef::BeaconEffect(..)
                | SlotRef::BeaconUpgrade
                | SlotRef::BeaconConfirm
                | SlotRef::BeaconCancel
        ) {
            return false;
        }
        let stack = self.slot_stack(slot, inv);
        if stack.is_empty() {
            return false;
        }
        self.cursor = ItemStack {
            count: stack.max_stack().max(1),
            ..stack
        };
        self.cursor_meta = self.slot_meta(slot, inv);
        true
    }

    // ───────── Glisser (`ClickType.QUICK_CRAFT`) ─────────

    /// Un glisser est-il en cours ?
    pub fn quick_craft_active(&self) -> bool {
        self.quick_craft.is_some()
    }

    /// Mode du glisser en cours.
    pub fn quick_craft_mode(&self) -> Option<QuickCraftMode> {
        self.quick_craft.as_ref().map(|d| d.mode)
    }

    /// Slots déjà peints par le glisser.
    pub fn quick_craft_slots(&self) -> &[SlotRef] {
        self.quick_craft
            .as_ref()
            .map(|d| d.slots.as_slice())
            .unwrap_or(&[])
    }

    /// Démarre un glisser (`QUICK_CRAFT` phase START). Le slot sous l'appui est
    /// déjà peint, comme le fait le serveur à la phase END pour un clic sans
    /// mouvement (repli `PICKUP` si un seul slot).
    pub fn begin_quick_craft(&mut self, slot: SlotRef, right: bool, inv: &mut Inventory) -> bool {
        if self.cursor.is_empty() {
            self.quick_craft = None;
            return false;
        }
        self.quick_craft = Some(QuickCraftDrag {
            mode: if right {
                QuickCraftMode::One
            } else {
                QuickCraftMode::Even
            },
            slots: Vec::new(),
        });
        let _ = self.quick_craft_add(slot, inv);
        true
    }

    /// Peint un slot (`QUICK_CRAFT` phase CONTINUE).
    pub fn quick_craft_add(&mut self, slot: SlotRef, inv: &mut Inventory) -> bool {
        let Some(mode) = self.quick_craft.as_ref().map(|d| d.mode) else {
            return false;
        };
        if self.cursor.is_empty() {
            self.quick_craft = None;
            return false;
        }
        let painted = self.quick_craft.as_ref().map_or(0, |d| d.slots.len());
        if self
            .quick_craft
            .as_ref()
            .is_some_and(|d| d.slots.contains(&slot))
        {
            return false;
        }
        // `canItemQuickReplace` + `Slot.mayPlace` : slot vide ou même item,
        // place disponible et type de slot compatible.
        let target = self.slot_stack(slot, inv);
        if !self.may_place(slot, self.cursor) {
            return false;
        }
        if !target.is_empty() {
            let target_meta = self.slot_meta(slot, inv);
            if !target.same_kind(self.cursor)
                || target.damage != self.cursor.damage
                || target_meta != self.cursor_meta
            {
                return false;
            }
        }
        // Vanilla : `carried.count > quickCraftSlots.size()` (sauf clone).
        if mode != QuickCraftMode::Clone && self.cursor.count as usize <= painted {
            return false;
        }
        match &mut self.quick_craft {
            Some(drag) => {
                drag.slots.push(slot);
                true
            }
            None => false,
        }
    }

    /// Annule le glisser sans rien déposer.
    pub fn quick_craft_cancel(&mut self) {
        self.quick_craft = None;
    }

    /// Termine le glisser (`QUICK_CRAFT` phase END) : répartit la pile portée
    /// sur les slots peints. Un seul slot peint = clic normal (`PICKUP`), comme
    /// `AbstractContainerMenu.doClick` (branche `quickcraftSlots.size() == 1`).
    pub fn quick_craft_commit(&mut self, inv: &mut Inventory) -> bool {
        let Some(drag) = self.quick_craft.take() else {
            return false;
        };
        if drag.slots.is_empty() {
            return false;
        }
        // Un dépôt réel dans la fenêtre efface la recette fantôme.
        self.clear_ghost();
        if drag.slots.len() == 1 {
            self.click(drag.slots[0], drag.mode == QuickCraftMode::One, inv);
            return true;
        }
        let source = self.cursor;
        if source.is_empty() {
            return false;
        }
        let per_slot = match drag.mode {
            QuickCraftMode::Even => (source.count as usize / drag.slots.len()) as u8,
            QuickCraftMode::One => 1,
            QuickCraftMode::Clone => source.max_stack().max(1),
        };
        let mut remaining = source.count as i32;
        let cursor_meta = self.cursor_meta.clone();
        for slot in drag.slots {
            // Revalide au moment du dépôt (le curseur a pu changer).
            let target = self.slot_stack(slot, inv);
            if !self.may_place(slot, self.cursor) {
                continue;
            }
            if !target.is_empty() {
                let target_meta = self.slot_meta(slot, inv);
                if !target.same_kind(self.cursor)
                    || target.damage != self.cursor.damage
                    || target_meta != cursor_meta
                {
                    continue;
                }
            }
            let carry = target.count as i32;
            let max_size = source.max_stack().min(target.max_stack().max(1)) as i32;
            let new_count = (per_slot as i32 + carry).min(max_size).max(0) as u8;
            if new_count as i32 == carry {
                continue;
            }
            remaining -= new_count as i32 - carry;
            self.set_slot_stack(
                slot,
                ItemStack {
                    count: new_count,
                    ..source
                },
                inv,
            );
            self.set_slot_meta(slot, cursor_meta.clone(), inv);
        }
        if drag.mode != QuickCraftMode::Clone {
            if remaining <= 0 {
                self.cursor = ItemStack::EMPTY;
                self.cursor_meta = None;
            } else {
                self.cursor.count = remaining as u8;
            }
        }
        if self.kind.grid_dim() > 0 {
            self.refresh();
        }
        true
    }
}

/// Index de menu du slot off-hand dans `InventoryMenu` (45 = dernier slot,
/// `InventoryMenu.SHIELD_SLOT`). Utilisé pour l'équipement automatique du
/// bouclier au shift-clic (Vanilla `InventoryMenu.quickMoveStack`).
fn shield_offhand_menu_index(stack: ItemStack) -> Option<usize> {
    if stack.is_empty() || !stack.item {
        return None;
    }
    (crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("shield")).then_some(45)
}

/// `InventoryMenu.quickMoveStack` (indices dans l'ordre de [`Container::menu_slots`]).
fn quick_move_player_inventory(
    from: usize,
    stack: &mut ItemStack,
    stacks: &mut [ItemStack],
) -> bool {
    match from {
        // Résultat de craft → inventaire joueur (sac + hotbar), en partant de la fin.
        // Transfert **complet** exigé : le résultat est dérivé de la grille.
        0 => move_item_stack_to(stacks, stack, 9, 45, true) && stack.is_empty(),
        // Grille 2×2 ou armure → inventaire joueur.
        1..=8 => move_item_stack_to(stacks, stack, 9, 45, false),
        // Armure (`Mob.getEquipmentSlotForItem` → `EquipmentSlot.Type.ARMOR`) :
        // la pièce va dans son slot d'armure s'il est vide (index de menu
        // `8 − getIndex`, slots 5..9) ; sinon répartition habituelle. Le
        // bouclier va dans l'off-hand (slot de menu 45) s'il est vide.
        _ => {
            if let Some(index) = shield_offhand_menu_index(*stack) {
                if stacks.get(index).is_some_and(|s| s.is_empty()) {
                    return move_item_stack_to(stacks, stack, index, index + 1, false);
                }
            }
            if let Some(armor) = crate::inventory::armor_slot_index_for(*stack) {
                let i = 8 - armor;
                if stacks.get(i).is_some_and(|s| s.is_empty()) {
                    return move_item_stack_to(stacks, stack, i, i + 1, false);
                }
            }
            match from {
                // Sac principal → hotbar.
                9..=35 => move_item_stack_to(stacks, stack, 36, 45, false),
                // Hotbar → sac principal.
                36..=44 => move_item_stack_to(stacks, stack, 9, 36, false),
                // Off-hand → inventaire joueur.
                _ => move_item_stack_to(stacks, stack, 9, 45, false),
            }
        }
    }
}

/// `CraftingMenu.quickMoveStack`.
fn quick_move_crafting(from: usize, stack: &mut ItemStack, stacks: &mut [ItemStack]) -> bool {
    match from {
        // Résultat → inventaire joueur (transfert complet exigé, cf. 2×2).
        0 => move_item_stack_to(stacks, stack, 10, 46, true) && stack.is_empty(),
        // Grille 3×3 → inventaire joueur.
        1..=9 => move_item_stack_to(stacks, stack, 10, 46, false),
        // Inventaire joueur → grille de craft.
        _ => move_item_stack_to(stacks, stack, 1, 10, false),
    }
}

/// `AbstractFurnaceMenu.quickMoveStack` : `kind` choisit le type de recette
/// testé par `canSmelt` (`smelting` / `smoking` / `blasting`).
fn quick_move_furnace(
    from: usize,
    stack: &mut ItemStack,
    stacks: &mut [ItemStack],
    kind: furnace::FurnaceKind,
) -> bool {
    match from {
        // Résultat → inventaire joueur (en partant de la fin).
        2 => move_item_stack_to(stacks, stack, 3, 39, true),
        // Entrée / carburant → inventaire joueur.
        0 | 1 => move_item_stack_to(stacks, stack, 3, 39, false),
        // Inventaire joueur : entrée si cuisinable par cette variante, sinon
        // carburant, sinon sac ↔ hotbar (`canSmelt` / `isFuel`).
        3..=38 => {
            if furnace::smeltable_for(kind, *stack) {
                move_item_stack_to(stacks, stack, 0, 1, false)
            } else if furnace::is_fuel(*stack) {
                move_item_stack_to(stacks, stack, 1, 2, false)
            } else if from < 30 {
                move_item_stack_to(stacks, stack, 30, 39, false)
            } else {
                move_item_stack_to(stacks, stack, 3, 30, false)
            }
        }
        _ => false,
    }
}

/// `ChestMenu.quickMoveStack` / `HopperMenu.quickMoveStack` : les slots du
/// conteneur vont vers l'inventaire joueur (en partant de la fin), l'inventaire
/// va vers le conteneur (dans l'ordre). `stacks` suit [`Container::menu_slots`] :
/// `n` slots de conteneur puis 27 (sac) + 9 (hotbar) slots joueur.
fn quick_move_block_container(
    from: usize,
    stack: &mut ItemStack,
    stacks: &mut [ItemStack],
) -> bool {
    let n = stacks.len().saturating_sub(36);
    if from < n {
        move_item_stack_to(stacks, stack, n, n + 36, true)
    } else {
        move_item_stack_to(stacks, stack, 0, n, false)
    }
}

/// `ChestMenu.quickMoveStack` (indices dans l'ordre de [`Container::menu_slots`]).
fn quick_move_chest(from: usize, stack: &mut ItemStack, stacks: &mut [ItemStack]) -> bool {
    quick_move_block_container(from, stack, stacks)
}

/// `HopperMenu.quickMoveStack` (5 slots, mêmes règles que le coffre).
fn quick_move_hopper(from: usize, stack: &mut ItemStack, stacks: &mut [ItemStack]) -> bool {
    quick_move_block_container(from, stack, stacks)
}

/// `DispenserMenu.quickMoveStack` : 9 slots machine → inventaire joueur
/// (9..45, en partant de la fin) ; inventaire → 0..9 (comme Vanilla).
fn quick_move_dispenser(from: usize, stack: &mut ItemStack, stacks: &mut [ItemStack]) -> bool {
    quick_move_block_container(from, stack, stacks)
}

/// `BeaconMenu.quickMoveStack` : paiement (slot 0) → inventaire ; inventaire →
/// paiement si vide et pile de 1, sinon entre sac et hotbar. `menu_slots` de la
/// balise suit exactement les indices Vanilla (1..28 = sac, 28..37 = hotbar).
fn quick_move_beacon(from: usize, stack: &mut ItemStack, stacks: &mut [ItemStack]) -> bool {
    if from == 0 {
        return move_item_stack_to(stacks, stack, 1, 37, true);
    }
    let payment_empty = stacks.first().is_some_and(|s| s.is_empty());
    if payment_empty
        && stack.count == 1
        && crate::world::block_entity::beacon::is_payment_item(*stack)
    {
        return move_item_stack_to(stacks, stack, 0, 1, false);
    }
    if (1..28).contains(&from) {
        return move_item_stack_to(stacks, stack, 28, 37, false);
    }
    if (28..37).contains(&from) {
        return move_item_stack_to(stacks, stack, 1, 28, false);
    }
    move_item_stack_to(stacks, stack, 1, 37, false)
}

/// `HorseInventoryMenu.quickMoveStack` : conteneur → joueur ; joueur → armure,
/// puis selle, puis stockage, sinon sac ↔ hotbar (`HorseInventoryMenu.java:75-116`).
fn quick_move_horse(
    from: usize,
    stack: &mut ItemStack,
    stacks: &mut [ItemStack],
    is_llama: bool,
    can_wear_armor: bool,
) -> bool {
    let n = stacks.len().saturating_sub(36);
    if from < n {
        return move_item_stack_to(stacks, stack, n, n + 36, true);
    }
    let name = item_name_of(*stack);
    let armor_ok = can_wear_armor
        && if is_llama {
            name.ends_with("_carpet")
        } else {
            name.ends_with("_horse_armor")
        };
    if armor_ok
        && stacks.get(1).is_some_and(|s| s.is_empty())
        && move_item_stack_to(stacks, stack, 1, 2, false)
    {
        return true;
    }
    if !is_llama
        && name == "saddle"
        && stacks.first().is_some_and(|s| s.is_empty())
        && move_item_stack_to(stacks, stack, 0, 1, false)
    {
        return true;
    }
    if n > 2 && move_item_stack_to(stacks, stack, 2, n, false) {
        return true;
    }
    let bag_start = n;
    let bag_end = n + 27;
    if (bag_start..bag_end).contains(&from) {
        move_item_stack_to(stacks, stack, bag_end, bag_end + 9, false)
    } else {
        move_item_stack_to(stacks, stack, bag_start, bag_end, false)
    }
}

/// Port de `AbstractContainerMenu.moveItemStackTo` : empile d'abord sur les
/// piles identiques de la plage `[start, end)`, puis remplit la première case
/// vide. `reverse` parcourt la plage en sens inverse (résultat → joueur).
fn move_item_stack_to(
    stacks: &mut [ItemStack],
    stack: &mut ItemStack,
    start: usize,
    end: usize,
    reverse: bool,
) -> bool {
    if stack.is_empty() || start >= end || end > stacks.len() {
        return false;
    }
    let mut moved = false;

    // 1. Empilement sur les piles identiques.
    let mut i = if reverse { end - 1 } else { start };
    while (reverse && i >= start) || (!reverse && i < end) {
        if !stacks[i].is_empty() && stacks[i].same_kind(*stack) {
            let space = stacks[i].max_stack().saturating_sub(stacks[i].count) as u32;
            let take = space.min(stack.count as u32);
            if take > 0 {
                stacks[i].count += take as u8;
                stack.count -= take as u8;
                moved = true;
            }
            if stack.count == 0 {
                return true;
            }
        }
        if reverse {
            if i == start {
                break;
            }
            i -= 1;
        } else {
            i += 1;
        }
    }

    // 2. Première case vide de la plage.
    let mut i = if reverse { end - 1 } else { start };
    while (reverse && i >= start) || (!reverse && i < end) {
        if stacks[i].is_empty() {
            let take = (stack.count as u32).min(stack.max_stack() as u32);
            stacks[i] = ItemStack {
                id: stack.id,
                count: take as u8,
                item: stack.item,
                damage: stack.damage,
            };
            stack.count -= take as u8;
            moved = true;
            break;
        }
        if reverse {
            if i == start {
                break;
            }
            i -= 1;
        } else {
            i += 1;
        }
    }
    moved
}

/// Comportement d'un clic `PICKUP` sur un slot — traduction fidèle de
/// `AbstractContainerMenu.doClick` (branche PICKUP, bouton 0 = gauche / 1 = droite).
/// Hypothèse : tous les slots concernés acceptent le dépôt (`mayPlace == true`) et
/// peuvent être pris (`mayPickup == true`), sauf les slots de résultat gérés à part.
/// La capacité d'une pile suit `Item.getMaxStackSize` ([`ItemStack::max_stack`]).
fn click_slot(slot: &mut ItemStack, cursor: &mut ItemStack, right: bool) {
    let primary = !right;

    if slot.is_empty() {
        // Slot vide : dépose (tout en gauche, un seul en droite).
        if !cursor.is_empty() {
            let amount = if primary { cursor.count } else { 1 };
            let moved = amount.min(cursor.max_stack()).min(cursor.count);
            *slot = ItemStack {
                id: cursor.id,
                count: moved,
                item: cursor.item,
                damage: cursor.damage,
            };
            cursor.count -= moved;
            if cursor.count == 0 {
                *cursor = ItemStack::EMPTY;
            }
        }
        return;
    }

    // Slot non vide et prélevable.
    if cursor.is_empty() {
        // Main vide : prend tout (gauche) ou la moitié haute arrondie (droite).
        let take = if primary {
            slot.count
        } else {
            (slot.count + 1) / 2
        };
        *cursor = ItemStack {
            count: take,
            ..*slot
        };
        slot.count -= take;
        if slot.count == 0 {
            *slot = ItemStack::EMPTY;
        }
    } else if slot.same_kind(*cursor) {
        // Même item : dépose (tout en gauche, un seul en droite) dans la limite du stack.
        let amount = if primary { cursor.count } else { 1 };
        let space = slot.max_stack().saturating_sub(slot.count);
        let moved = amount.min(space).min(cursor.count);
        slot.count += moved;
        cursor.count -= moved;
        if cursor.count == 0 {
            *cursor = ItemStack::EMPTY;
        }
    } else if cursor.count <= cursor.max_stack() {
        // Item différent et le curseur tient dans un stack : échange.
        std::mem::swap(slot, cursor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::{
        BLOCK_CRAFTING_TABLE, BLOCK_IRON_ORE, BLOCK_OAK_LOG, BLOCK_OAK_PLANKS, BLOCK_STONE,
    };

    #[test]
    fn click_take_then_place_one() {
        let mut slot = ItemStack::new(1, 10);
        let mut cursor = ItemStack::EMPTY;
        click_slot(&mut slot, &mut cursor, false); // gauche : prend tout
        assert!(slot.is_empty());
        assert_eq!((cursor.id, cursor.count), (1, 10));
        click_slot(&mut slot, &mut cursor, true); // droite : dépose un
        assert_eq!((slot.id, slot.count), (1, 1));
        assert_eq!(cursor.count, 9);
    }

    #[test]
    fn right_click_takes_half_ceil() {
        let mut slot = ItemStack::new(5, 7);
        let mut cursor = ItemStack::EMPTY;
        click_slot(&mut slot, &mut cursor, true);
        assert_eq!(cursor.count, 4); // ceil(7/2)
        assert_eq!(slot.count, 3);
    }

    #[test]
    fn swap_on_different_items() {
        let mut slot = ItemStack::new(1, 4);
        let mut cursor = ItemStack::new(2, 3);
        click_slot(&mut slot, &mut cursor, false);
        assert_eq!((slot.id, slot.count), (2, 3));
        assert_eq!((cursor.id, cursor.count), (1, 4));
    }

    #[test]
    fn crafting_takes_result_and_consumes_ingredients() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        c.grid[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[1] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[3] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[4] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(BLOCK_CRAFTING_TABLE));

        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(c.cursor.id, BLOCK_CRAFTING_TABLE);
        assert!(
            c.grid[0].is_empty()
                && c.grid[1].is_empty()
                && c.grid[3].is_empty()
                && c.grid[4].is_empty()
        );
        assert_eq!(c.result, None);
    }

    /// **Régression** : les recettes à résultat **item pur** sont craftables
    /// (2 planches verticales → 4 bâtons). L'ancien matcher Prismarine ne
    /// rendait que des blocs : 319/1174 recettes Vanilla étaient incraftables.
    #[test]
    fn decoration_bouclier_recette_speciale_et_nbt() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        let banner = crate::minecraft_data::item_id_by_name("red_banner").unwrap() as u16;
        let shield = crate::minecraft_data::item_id_by_name("shield").unwrap() as u16;
        c.grid[0] = ItemStack::new_item(banner, 1);
        c.grid[4] = ItemStack::new_item(shield, 1);
        c.grid_meta[0] = Some(ItemMeta {
            patterns: vec![crate::minecraft_data::BannerPatternInstance::new("cre", 15)],
            ..ItemMeta::default()
        });
        c.refresh();
        let result = c.result.expect("bannière + bouclier → bouclier décoré");
        assert_eq!(result.id, shield);
        assert_eq!(result.count, 1);
        let result_meta = c.result_meta.clone().expect("NBT du résultat");
        assert_eq!(result_meta.shield_base, Some(14), "Base = rouge");
        assert_eq!(
            result_meta.patterns,
            vec![crate::minecraft_data::BannerPatternInstance::new("cre", 15)]
        );

        // Prise du résultat : le NBT suit le curseur puis l'inventaire.
        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(c.cursor.id, shield);
        assert_eq!(c.cursor_meta.as_ref().map(|m| m.shield_base), Some(Some(14)));
        assert!(c.grid[0].is_empty() && c.grid[4].is_empty(), "ingrédients consommés");
        assert!(c.result.is_none() && c.result_meta.is_none());

        // Un bouclier déjà décoré est refusé (`getBlockEntityData != null`).
        let mut c = Container::new(ContainerKind::Crafting);
        c.grid[0] = ItemStack::new_item(banner, 1);
        c.grid[4] = ItemStack::new_item(shield, 1);
        c.grid_meta[4] = Some(ItemMeta {
            shield_base: Some(0),
            ..ItemMeta::default()
        });
        c.refresh();
        assert!(c.result.is_none(), "bouclier déjà décoré refusé");
    }

    #[test]
    fn decoration_bouclier_shift_clic_conserve_le_nbt() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        let banner = crate::minecraft_data::item_id_by_name("blue_banner").unwrap() as u16;
        let shield = crate::minecraft_data::item_id_by_name("shield").unwrap() as u16;
        c.grid[0] = ItemStack::new_item(banner, 1);
        c.grid[4] = ItemStack::new_item(shield, 1);
        c.grid_meta[0] = Some(ItemMeta {
            patterns: vec![crate::minecraft_data::BannerPatternInstance::new("bo", 0)],
            ..ItemMeta::default()
        });
        c.refresh();
        c.quick_move(SlotRef::Result, &mut inv);
        let slot = (9..36)
            .find(|i| inv.slots[*i].id == shield)
            .expect("bouclier décoré rangé");
        let meta = inv.meta(slot).expect("NBT du bouclier conservé");
        assert_eq!(meta.shield_base, Some(11), "Base = bleu");
        assert_eq!(
            meta.patterns,
            vec![crate::minecraft_data::BannerPatternInstance::new("bo", 0)]
        );
        assert!(c.grid[0].is_empty() && c.grid[4].is_empty());
    }

    #[test]
    fn craft_item_pur_deux_planches_donnent_des_batons() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut c = Container::new(ContainerKind::Crafting);
        c.grid[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[3] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.refresh();
        let result = c.result.expect("recette bâtons trouvée");
        assert!(result.item, "les bâtons sont un item pur (non posable)");
        assert_eq!(result.count, 4, "recette Vanilla : 4 bâtons");
        assert_eq!(
            result.id as u32,
            crate::minecraft_data::item_id_by_name("stick").unwrap_or(u32::MAX),
            "résultat = minecraft:stick"
        );
    }

    /// Le craft manuel (clic sur le résultat) débloque les recettes des items
    /// obtenus : 1 bûche → 4 planches débloque la table de craft et les bâtons
    /// (les planches sont leur ingrédient, `ServerRecipeBook`).
    #[test]
    fn crafting_result_unlocks_recipes_in_book() {
        if !crate::minecraft_data::init() {
            return;
        }
        crate::container::recipe_book::reset_session();
        let table = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("crafting_table.json"))
            .expect("table de craft");
        let stick = crate::minecraft_data::book_recipes()
            .into_iter()
            .find(|r| r.source() == Some("stick.json"))
            .expect("bâtons");
        assert!(!crate::container::recipe_book::is_known(table));
        assert!(!crate::container::recipe_book::is_known(stick));

        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::Crafting);
        c.grid[0] = ItemStack::new(BLOCK_OAK_LOG, 1);
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(BLOCK_OAK_PLANKS));
        c.click(SlotRef::Result, false, &mut inv);
        assert!(
            crate::container::recipe_book::is_known(table)
                && crate::container::recipe_book::is_known(stick),
            "obtenir des planches débloque les recettes qui les utilisent"
        );
        crate::container::recipe_book::reset_session();
    }

    /// Titre / libellé : positions Vanilla (`InventoryScreen.titleLabelX` = 97,
    /// `CraftingScreen` = 29, fourneau centré = 64, `inventoryLabelY` = 72).
    #[test]
    fn titles_and_labels_match_vanilla() {
        assert_eq!(ContainerKind::PlayerInventory.title(), "Crafting");
        assert_eq!(ContainerKind::Crafting.title(), "Crafting");
        assert_eq!(ContainerKind::Furnace.title(), "Furnace");
        assert_eq!(ContainerKind::PlayerInventory.title_x(), 97.0);
        assert_eq!(ContainerKind::Crafting.title_x(), 29.0);
        assert_eq!(ContainerKind::Furnace.title_x(), 64.0);
        for kind in [
            ContainerKind::PlayerInventory,
            ContainerKind::Crafting,
            ContainerKind::Furnace,
        ] {
            assert_eq!(kind.inventory_label_x(), 8.0);
            assert_eq!(kind.inventory_label_y(), 72.0);
        }
        assert_eq!(
            ContainerKind::Furnace.texture(),
            "minecraft_textures_gui_container_furnace"
        );
        assert_eq!(ContainerKind::Furnace.grid_dim(), 0);

        // Variantes : titre/texture Vanilla (`SmokerScreen`,
        // `BlastFurnaceScreen`), même grille 176×166 et même livre centré.
        assert_eq!(ContainerKind::Smoker.title(), "Smoker");
        assert_eq!(ContainerKind::BlastFurnace.title(), "Blast Furnace");
        assert_eq!(
            ContainerKind::Smoker.texture(),
            "minecraft_textures_gui_container_smoker"
        );
        assert_eq!(
            ContainerKind::BlastFurnace.texture(),
            "minecraft_textures_gui_container_blast_furnace"
        );
        for kind in [
            ContainerKind::Smoker,
            ContainerKind::BlastFurnace,
        ] {
            assert_eq!(kind.grid_dim(), 0);
            assert_eq!(kind.gui_height(), 166.0);
            assert_eq!(kind.title_x(), 64.0);
            assert_eq!(kind.inventory_label_y(), 72.0);
            assert!(kind.is_furnace());
        }
        assert_eq!(ContainerKind::Furnace.furnace_kind(), Some(furnace::FurnaceKind::Furnace));
        assert_eq!(ContainerKind::Smoker.furnace_kind(), Some(furnace::FurnaceKind::Smoker));
        assert_eq!(
            ContainerKind::BlastFurnace.furnace_kind(),
            Some(furnace::FurnaceKind::BlastFurnace)
        );
        assert_eq!(ContainerKind::Chest.furnace_kind(), None);
    }

    /// Variantes de fourneau : `Container::new_furnace_kind` initialise la
    /// bonne variante (durée 100 ticks), l'état sauvegardé fait l'aller-retour
    /// et le shift-clic route selon le type de recette de la variante.
    #[test]
    fn furnace_variants_container_state_and_recipe_routing() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = crate::world::block_entity::test_lock();
        let pos = (500, 64, 500);
        let smoker = Container::new_furnace_kind(pos, furnace::FurnaceKind::Smoker);
        assert_eq!(smoker.kind, ContainerKind::Smoker);
        assert_eq!(smoker.furnace.kind, furnace::FurnaceKind::Smoker);
        assert_eq!(smoker.furnace.cooking_total_time, 100);
        assert_eq!(
            smoker.recipe_book_type(),
            Some(RecipeBookType::Smoker)
        );

        // Persistance de l'état ouvert (variante + slots + compteurs).
        let mut state = smoker.furnace;
        state.slots[SLOT_INPUT] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("beef").unwrap(),
            2,
        );
        state.lit_time = 42;
        state.lit_duration = 800;
        furnace::store_state(pos, state);
        let reopened =
            Container::new_furnace_kind(pos, furnace::FurnaceKind::Smoker);
        assert_eq!(reopened.kind, ContainerKind::Smoker);
        assert_eq!(reopened.furnace, state, "variante et état conservés");
        assert_eq!(reopened.furnace.lit_time, 42);

        // Le haut-fourneau force sa variante même si l'état sauvegardé était
        // un fourneau (le bloc fait foi).
        furnace::store_state(pos, FurnaceState::default());
        let blast = Container::new_furnace_kind(pos, furnace::FurnaceKind::BlastFurnace);
        assert_eq!(blast.kind, ContainerKind::BlastFurnace);
        assert_eq!(blast.furnace.kind, furnace::FurnaceKind::BlastFurnace);
        assert_eq!(blast.furnace.cooking_total_time, 100);

        // Shift-clic : le fumoir route le bœuf cru vers l'entrée, le
        // haut-fourneau le minerai de fer ; chacun refuse la recette de
        // l'autre variante.
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("beef").unwrap(),
            1,
        );
        let mut c = Container::new(ContainerKind::Smoker);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(
            c.furnace.slots[SLOT_INPUT].id,
            crate::minecraft_data::item_id_u16("beef").unwrap()
        );
        assert!(inv.slots[9].is_empty());

        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_IRON_ORE, 1);
        let mut c = Container::new(ContainerKind::BlastFurnace);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.furnace.slots[SLOT_INPUT].id, BLOCK_IRON_ORE);
        assert!(inv.slots[9].is_empty());

        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_IRON_ORE, 1);
        let mut c = Container::new(ContainerKind::Smoker);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert!(
            c.furnace.slots[SLOT_INPUT].is_empty(),
            "le fumoir refuse le minerai de fer (pas de recette smoking)"
        );
        furnace::take_state(pos);
    }

    /// `menu_slots` suit l'ordre Vanilla (résultat en tête, off-hand en dernier
    /// pour l'inventaire joueur).
    #[test]
    fn menu_slots_follow_vanilla_order() {
        let inv_kind = Container::new(ContainerKind::PlayerInventory);
        let slots = inv_kind.menu_slots();
        assert_eq!(slots.len(), 46);
        assert_eq!(slots[0], SlotRef::Result);
        assert_eq!(slots[1], SlotRef::Craft(0));
        assert_eq!(slots[5], SlotRef::Player(39));
        assert_eq!(slots[9], SlotRef::Player(9));
        assert_eq!(slots[36], SlotRef::Player(0));
        assert_eq!(slots[45], SlotRef::Player(40));

        let craft = Container::new(ContainerKind::Crafting);
        let slots = craft.menu_slots();
        assert_eq!(slots.len(), 46);
        assert_eq!(slots[0], SlotRef::Result);
        assert_eq!(slots[9], SlotRef::Craft(8));
        assert_eq!(slots[10], SlotRef::Player(9));
        assert_eq!(slots[37], SlotRef::Player(0));

        let furnace = Container::new(ContainerKind::Furnace);
        let slots = furnace.menu_slots();
        assert_eq!(slots.len(), 39);
        assert_eq!(slots[0], SlotRef::Furnace(0));
        assert_eq!(slots[1], SlotRef::Furnace(1));
        assert_eq!(slots[2], SlotRef::Furnace(2));
        assert_eq!(slots[3], SlotRef::Player(9));
        assert_eq!(slots[30], SlotRef::Player(0));
    }

    /// Shift-clic inventaire joueur : sac → hotbar, hotbar → sac (Vanilla),
    /// empilement d'abord puis première case vide.
    #[test]
    fn quick_move_player_inventory_main_to_hotbar() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        // Sac : 10 planches dans le slot 9 ; hotbar : 60 planches dans le slot 0.
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 10);
        inv.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 60);
        let mut c = Container::new(ContainerKind::PlayerInventory);

        c.quick_move(SlotRef::Player(9), &mut inv);
        // 4 planches complètent le slot 0 (64), les 6 restantes vont dans la
        // première case vide de la hotbar (slot 1) : `moveItemStackTo` empile
        // puis remplit, en un seul appel.
        assert_eq!(inv.slots[0].count, 64);
        assert_eq!(inv.slots[1].count, 6);
        assert!(inv.slots[9].is_empty(), "la source est vidée proprement");

        // 20 planches de plus : tout tient dans le slot 1 (26 ≤ 64).
        inv.slots[10] = ItemStack::new(BLOCK_OAK_PLANKS, 20);
        c.quick_move(SlotRef::Player(10), &mut inv);
        assert_eq!(inv.slots[1].count, 26);
        assert!(inv.slots[2].is_empty());
        assert!(inv.slots[10].is_empty());
    }

    /// Shift-clic bouclier → off-hand ; citrouille/tête acceptée dans le slot
    /// casque (`Mob.getEquipmentSlotForItem`), élytres dans le torse.
    #[test]
    fn shield_offhand_and_special_armor_slots() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let shield = item("shield", 1);
        inv.slots[9] = shield;
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(
            inv.slots[crate::inventory::OFFHAND_SLOT],
            shield,
            "bouclier équipé en off-hand"
        );
        assert!(inv.slots[9].is_empty());
        c.quick_move(SlotRef::Player(crate::inventory::OFFHAND_SLOT), &mut inv);
        assert_eq!(inv.slots[9], shield, "off-hand → inventaire");
        assert!(inv.slots[crate::inventory::OFFHAND_SLOT].is_empty());

        assert!(c.may_place(SlotRef::Player(39), item("carved_pumpkin", 1)));
        assert!(!c.may_place(SlotRef::Player(38), item("carved_pumpkin", 1)));
        assert!(c.may_place(SlotRef::Player(38), item("elytra", 1)));
        assert!(!c.may_place(SlotRef::Player(39), item("elytra", 1)));
    }

    /// `InventoryMenu.ArmorSlot.mayPickup` : une pièce d'armure maudite
    /// (`binding_curse`) reste verrouillée en survie (clic, échange de
    /// curseur, shift-clic, touche hotbar/off-hand, jet, PICKUP_ALL), mais se
    /// retire en créatif (`Player.isCreative()`). Un objet maudit hors armure
    /// n'est pas concerné.
    #[test]
    fn binding_curse_verrouille_armure_en_survie_seulement() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let helmet = item("diamond_helmet", 1);
        inv.slots[39] = helmet;
        let mut curse = ItemMeta::new();
        assert!(curse.add("binding_curse", 1));
        inv.set_meta(39, Some(curse.clone()));
        let mut c = Container::new(ContainerKind::PlayerInventory);

        // Clic main vide : la pièce reste dans le casque.
        c.click(SlotRef::Player(39), false, &mut inv);
        assert!(c.cursor.is_empty());
        assert_eq!(inv.slots[39], helmet);
        // Clic avec curseur : ni prise ni échange.
        inv.slots[9] = item("iron_helmet", 1);
        c.cursor = inv.slots[9];
        inv.slots[9] = ItemStack::EMPTY;
        c.click(SlotRef::Player(39), false, &mut inv);
        assert_eq!(c.cursor, item("iron_helmet", 1));
        assert_eq!(inv.slots[39], helmet);
        // Shift-clic : refuse de sortir l'armure maudite.
        c.cursor = ItemStack::EMPTY;
        c.quick_move(SlotRef::Player(39), &mut inv);
        assert_eq!(inv.slots[39], helmet);
        assert!(
            inv.slots
                .iter()
                .enumerate()
                .all(|(i, s)| i == 39 || *s == ItemStack::EMPTY),
            "aucun transfert"
        );
        // Touche hotbar / F (off-hand) : refusé.
        c.swap_with_hotbar(SlotRef::Player(39), 0, &mut inv);
        assert_eq!(inv.slots[39], helmet);
        assert!(inv.slots[0].is_empty());
        c.swap_with_offhand(SlotRef::Player(39), &mut inv);
        assert_eq!(inv.slots[39], helmet);
        assert!(inv.slots[crate::inventory::OFFHAND_SLOT].is_empty());
        // Jet (Q) : refusé.
        assert!(c.throw_slot(SlotRef::Player(39), &mut inv, false).is_none());
        assert_eq!(inv.slots[39], helmet);
        // PICKUP_ALL : l'armure maudite n'est pas aspirée dans le curseur.
        c.cursor = helmet;
        inv.slots[9] = ItemStack::EMPTY;
        let mut c2 = Container::new(ContainerKind::PlayerInventory);
        c2.cursor = helmet;
        c2.pickup_all(SlotRef::Player(9), false, &mut inv);
        assert_eq!(c2.cursor, helmet, "pas de doublon depuis le casque maudit");
        assert_eq!(inv.slots[39], helmet);

        // Créatif : la même pièce maudite se retire normalement.
        let mut inv = empty_inventory();
        inv.slots[39] = helmet;
        inv.set_meta(39, Some(curse.clone()));
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.set_station_creative(true);
        c.click(SlotRef::Player(39), false, &mut inv);
        assert!(inv.slots[39].is_empty(), "créatif : pièce retirée");
        assert_eq!(c.cursor, helmet);
        assert_eq!(c.slot_meta(SlotRef::Player(39), &inv), None);

        // Objet maudit hors armure (slot 9) : jamais verrouillé.
        let mut inv = empty_inventory();
        inv.slots[9] = helmet;
        inv.set_meta(9, Some(curse));
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert!(inv.slots[9].is_empty());
    }

    /// Shift-clic hotbar → sac principal.
    #[test]
    fn quick_move_player_inventory_hotbar_to_main() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        inv.slots[0] = ItemStack::new(BLOCK_OAK_PLANKS, 5);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.quick_move(SlotRef::Player(0), &mut inv);
        assert!(inv.slots[0].is_empty());
        assert_eq!(inv.slots[9].count, 5, "premier slot du sac");
    }

    /// Shift-clic d'une pièce d'armure (`InventoryMenu.quickMoveStack`) : la
    /// pièce va dans son slot d'armure s'il est **vide** (index de menu
    /// `8 − getIndex` : tête 5, torse 6, jambes 7, pieds 8), sinon dans
    /// l'inventaire ; un shift-clic d'un slot d'armure renvoie au sac.
    #[test]
    fn quick_move_equipe_l_armure() {
        if !crate::minecraft_data::init() {
            return;
        }
        let item = |name: &str| {
            ItemStack::new_item(
                crate::minecraft_data::item_id_by_name(name).unwrap() as u16,
                1,
            )
        };
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::PlayerInventory);

        // Casque du sac (slot 9) → slot de tête (39).
        let helmet = item("iron_helmet");
        inv.slots[9] = helmet;
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(inv.slots[39], helmet, "casque → tête");
        assert!(inv.slots[9].is_empty());

        // Casque porté → sac (slots d'armure 5..9 → 9..45).
        c.quick_move(SlotRef::Player(39), &mut inv);
        assert!(inv.slots[39].is_empty());
        assert_eq!(inv.slots[9], helmet, "retour au sac");

        // Bottes depuis la **hotbar** (slot 0) → slot des pieds (36).
        let boots = item("diamond_boots");
        inv.slots[0] = boots;
        c.quick_move(SlotRef::Player(0), &mut inv);
        assert_eq!(inv.slots[36], boots, "bottes → pieds");
        assert!(inv.slots[0].is_empty());

        // Un bloc ne va jamais dans les slots d'armure : sac → hotbar.
        inv.slots[10] = ItemStack::new(BLOCK_STONE, 4);
        c.quick_move(SlotRef::Player(10), &mut inv);
        assert_eq!(inv.slots[0].id, BLOCK_STONE, "bloc → hotbar");
        assert!(inv.slots[36..40].iter().all(|s| s.id != BLOCK_STONE));
    }

    /// Shift-clic établi : le sac envoie vers la grille de craft, la grille vers
    /// le sac, et le résultat vers le sac + hotbar (transfert complet).
    #[test]
    fn quick_move_crafting_grid_and_result() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::Crafting);
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 8);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.grid[0].count, 8, "sac → grille de craft");
        assert!(inv.slots[9].is_empty());

        // Grille 3×3 → sac.
        c.quick_move(SlotRef::Craft(0), &mut inv);
        assert!(c.grid[0].is_empty());
        assert_eq!(inv.slots[9].count, 8, "grille → sac");

        // 1 bûche → 4 planches, résultat → sac.
        c.grid[0] = ItemStack::new(BLOCK_OAK_LOG, 1);
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(BLOCK_OAK_PLANKS));
        c.quick_move(SlotRef::Result, &mut inv);
        assert!(c.grid[0].is_empty(), "ingrédient consommé");
        assert_eq!(c.result, None);
        assert_eq!(inv.slots[9].count, 8 + 4);
    }

    /// Shift-clic fourneau : entrée fondable → slot entrée ; carburant → slot
    /// carburant ; sinon sac ↔ hotbar ; résultat → joueur.
    #[test]
    fn quick_move_furnace_routes_input_and_fuel() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::Furnace);
        inv.slots[9] = ItemStack::new(BLOCK_IRON_ORE, 3);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.furnace.slots[SLOT_INPUT].count, 3, "minerai → entrée");
        assert!(inv.slots[9].is_empty());

        inv.slots[10] = ItemStack::new(BLOCK_OAK_LOG, 2);
        c.quick_move(SlotRef::Player(10), &mut inv);
        // Une bûche est **aussi** fondable (charbon de bois) : Vanilla la met
        // dans l'entrée d'abord (`canSmelt` avant `isFuel`).
        assert_eq!(c.furnace.slots[SLOT_INPUT].id, BLOCK_IRON_ORE);
        assert_eq!(
            c.furnace.slots[SLOT_INPUT].count, 3,
            "l'entrée ne fusionne pas"
        );
        // L'entrée est occupée par un autre item → rien ne bouge.
        assert_eq!(inv.slots[10].count, 2);

        // Planches (non fondables) → carburant.
        inv.slots[11] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        c.quick_move(SlotRef::Player(11), &mut inv);
        assert_eq!(c.furnace.slots[SLOT_FUEL].count, 4);
        assert!(inv.slots[11].is_empty());

        // Résultat → joueur (plage inversée : la première case libre en partant
        // de la fin de la hotbar = slot 8).
        c.furnace.slots[SLOT_RESULT] = ItemStack::new(BLOCK_CRAFTING_TABLE, 1);
        c.quick_move(SlotRef::Furnace(SLOT_RESULT), &mut inv);
        assert_eq!(c.furnace.slots[SLOT_RESULT], ItemStack::EMPTY);
        assert_eq!(inv.slots[8].id, BLOCK_CRAFTING_TABLE);
        assert_eq!(inv.slots[8].count, 1);
    }

    /// Fonte : l'expérience accumulée n'est versée qu'à la prise du résultat
    /// (clic, shift-clic ou échange hotbar), comme `FurnaceResultSlot`.
    #[test]
    fn furnace_output_awards_accumulated_xp_on_take() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::Furnace);
        c.furnace.slots[SLOT_RESULT] = ItemStack::new(BLOCK_CRAFTING_TABLE, 1);
        c.furnace.stored_xp_milli = 1400;
        // Tant que le résultat n'est pas retiré, rien n'est versé.
        assert_eq!(c.take_pending_xp(), 0);
        c.click(SlotRef::Furnace(SLOT_RESULT), false, &mut inv);
        assert_eq!(c.furnace.slots[SLOT_RESULT], ItemStack::EMPTY);
        assert_eq!(c.furnace.stored_xp_milli, 0);
        assert_eq!(c.take_pending_xp(), 1, "1.4 XP arrondi à 1 point");
        assert_eq!(c.take_pending_xp(), 0, "drainé une seule fois");

        // Shift-clic : même règle.
        c.furnace.slots[SLOT_RESULT] = ItemStack::new(BLOCK_CRAFTING_TABLE, 1);
        c.furnace.stored_xp_milli = 700;
        c.quick_move(SlotRef::Furnace(SLOT_RESULT), &mut inv);
        assert_eq!(c.take_pending_xp(), 1);
    }

    /// Échange avec la hotbar (touches 1-9) : échange, dépose dans un slot
    /// vide, et retrait du résultat de craft.
    #[test]
    fn swap_with_hotbar_behaviour() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::PlayerInventory);
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 7);
        inv.slots[0] = ItemStack::new(BLOCK_CRAFTING_TABLE, 2);
        c.swap_with_hotbar(SlotRef::Player(9), 0, &mut inv);
        assert_eq!(inv.slots[9].id, BLOCK_CRAFTING_TABLE);
        assert_eq!(inv.slots[9].count, 2);
        assert_eq!(inv.slots[0].id, BLOCK_OAK_PLANKS);
        assert_eq!(inv.slots[0].count, 7);

        // Hotbar vide : le slot se vide dans la hotbar.
        c.swap_with_hotbar(SlotRef::Player(9), 1, &mut inv);
        assert!(inv.slots[9].is_empty());
        assert_eq!(inv.slots[1].count, 2);

        // Résultat de craft → hotbar vide (grille 2×2 : cases 0,1,2,3).
        c.grid[0] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[1] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[2] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.grid[3] = ItemStack::new(BLOCK_OAK_PLANKS, 1);
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(BLOCK_CRAFTING_TABLE));
        c.swap_with_hotbar(SlotRef::Result, 2, &mut inv);
        assert_eq!(inv.slots[2].id, BLOCK_CRAFTING_TABLE);
        assert!(c.grid[0].is_empty() && c.grid[3].is_empty());
        assert_eq!(c.result, None);
    }

    /// `FurnaceFuelSlot.mayPlace` : la pierre ne peut pas entrer dans le slot
    /// carburant (ni par clic ni par échange), les planches oui.
    #[test]
    fn furnace_fuel_slot_only_accepts_fuel() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::Furnace);
        c.cursor = ItemStack::new(BLOCK_STONE, 1);
        c.click(SlotRef::Furnace(SLOT_FUEL), false, &mut inv);
        assert!(c.furnace.slots[SLOT_FUEL].is_empty(), "pierre refusée");
        assert_eq!(c.cursor.count, 1, "le curseur garde la pierre");

        c.cursor = ItemStack::new(BLOCK_OAK_PLANKS, 3);
        c.click(SlotRef::Furnace(SLOT_FUEL), false, &mut inv);
        assert_eq!(c.furnace.slots[SLOT_FUEL].count, 3, "planches acceptées");
        assert!(c.cursor.is_empty());

        // Échange hotbar → slot carburant refusé pour un non-carburant.
        inv.slots[4] = ItemStack::new(BLOCK_STONE, 2);
        c.swap_with_hotbar(SlotRef::Furnace(SLOT_FUEL), 4, &mut inv);
        assert_eq!(
            c.furnace.slots[SLOT_FUEL].id, BLOCK_OAK_PLANKS,
            "pas d'échange"
        );
        assert_eq!(inv.slots[4].count, 2);
    }

    /// Clic hors fenêtre : gauche = toute la pile, droite = un item.
    #[test]
    fn drop_cursor_takes_all_or_one() {
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_OAK_PLANKS, 5);
        let one = c.drop_cursor(true);
        assert_eq!((one.id, one.count), (BLOCK_OAK_PLANKS, 1));
        assert_eq!(c.cursor.count, 4);
        let all = c.drop_cursor(false);
        assert_eq!(all.count, 4);
        assert!(c.cursor.is_empty());
        assert!(c.drop_cursor(false).is_empty());
    }

    /// Le fourneau ouvert garde ses slots à la fermeture (pas de `return_grid`),
    /// le curseur revient au joueur.
    #[test]
    fn furnace_keeps_slots_but_returns_cursor() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new_furnace((1, 2, 3));
        c.furnace.slots[SLOT_INPUT] = ItemStack::new(BLOCK_IRON_ORE, 1);
        c.cursor = ItemStack::new(BLOCK_OAK_PLANKS, 3);
        c.return_cursor(&mut inv);
        assert!(c.cursor.is_empty());
        assert_eq!(inv.slots[0].count, 3);
        assert_eq!(
            c.furnace.slots[SLOT_INPUT].count, 1,
            "les slots restent dans le bloc"
        );
        furnace::store_state((1, 2, 3), c.furnace);
        let restored = furnace::take_state((1, 2, 3));
        assert_eq!(restored.slots[SLOT_INPUT].count, 1);
    }

    // ─────────────────────────── Coffres et hoppers ──────────────────────────

    /// Métadonnées Vanilla : fond 176×168 (simple) / 176×222 (double) /
    /// 176×133 (hopper), libellé à `imageHeight − 94`, titres traduits.
    #[test]
    fn chest_and_hopper_kind_metadata() {
        assert_eq!(ContainerKind::Chest.gui_height_double(false), 168.0);
        assert_eq!(ContainerKind::Chest.gui_height_double(true), 222.0);
        assert_eq!(ContainerKind::Chest.inventory_label_y_double(false), 74.0);
        assert_eq!(ContainerKind::Chest.inventory_label_y_double(true), 128.0);
        assert_eq!(ContainerKind::Hopper.gui_height(), 133.0);
        assert_eq!(ContainerKind::Hopper.inventory_label_y(), 39.0);
        assert_eq!(
            ContainerKind::Chest.texture(),
            "minecraft_textures_gui_container_generic_54"
        );
        assert_eq!(
            ContainerKind::Hopper.texture(),
            "minecraft_textures_gui_container_hopper"
        );
        assert_eq!(ContainerKind::Chest.title(), "Chest");
        assert_eq!(ContainerKind::Chest.title_double(true), "Large Chest");
        assert_eq!(ContainerKind::Hopper.title(), "Item Hopper");
        assert_eq!(ContainerKind::Chest.title_x(), 8.0);
        assert_eq!(ContainerKind::Hopper.title_x(), 8.0);
        assert_eq!(ContainerKind::Chest.grid_dim(), 0);
        assert_eq!(ContainerKind::Hopper.grid_dim(), 0);
    }

    /// `menu_slots` : les slots du conteneur d'abord (`ChestMenu` /
    /// `HopperMenu`), puis le sac (9..36), puis la hotbar (0..9).
    #[test]
    fn chest_and_hopper_menu_slots_follow_vanilla_order() {
        let single = Container::new_chest((0, 64, 0), ChestState::single());
        let slots = single.menu_slots();
        assert_eq!(slots.len(), 27 + 36);
        assert_eq!(slots[0], SlotRef::Chest(0));
        assert_eq!(slots[26], SlotRef::Chest(26));
        assert_eq!(slots[27], SlotRef::Player(9));
        assert_eq!(slots[53], SlotRef::Player(35));
        assert_eq!(slots[54], SlotRef::Player(0));
        assert_eq!(slots[62], SlotRef::Player(8));

        let double = Container::new_chest((0, 64, 0), ChestState::double());
        let slots = double.menu_slots();
        assert_eq!(slots.len(), 54 + 36);
        assert_eq!(slots[53], SlotRef::Chest(53));
        assert_eq!(slots[54], SlotRef::Player(9));
        assert_eq!(slots[89], SlotRef::Player(8));

        let hopper = Container::new_hopper((0, 64, 0), HopperState::default());
        let slots = hopper.menu_slots();
        assert_eq!(slots.len(), 5 + 36);
        assert_eq!(slots[0], SlotRef::Hopper(0));
        assert_eq!(slots[4], SlotRef::Hopper(4));
        assert_eq!(slots[5], SlotRef::Player(9));
        assert_eq!(slots[40], SlotRef::Player(8));
    }

    /// Double coffre : 54 slots accessibles, clic sur le slot 53, état
    /// sérialisable avec le drapeau `double`.
    #[test]
    fn double_chest_has_54_accessible_slots() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new_chest((10, 64, 10), ChestState::double());
        assert!(c.chest_double());
        assert_eq!(c.container_slots(), 54);
        c.chest.slots[53] = ItemStack::new(BLOCK_STONE, 2);
        assert_eq!(c.slot_stack(SlotRef::Chest(53), &inv).count, 2);
        c.click(SlotRef::Chest(53), false, &mut inv);
        assert!(c.chest.slots[53].is_empty());
        assert_eq!(c.cursor.count, 2);

        // Un coffre simple n'expose que 27 slots (le 53 reste caché).
        let single = Container::new_chest((10, 64, 10), ChestState::single());
        assert!(!single.chest_double());
        assert_eq!(single.container_slots(), 27);
    }

    /// Shift-clic coffre : sac → coffre, puis coffre → joueur (hotbar, en
    /// partant de la fin comme `moveItemStackTo(..., true)`).
    #[test]
    fn quick_move_chest_both_ways() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new_chest((0, 64, 0), ChestState::single());
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 10);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.chest.slots[0].count, 10, "sac → coffre");
        assert!(inv.slots[9].is_empty());

        c.quick_move(SlotRef::Chest(0), &mut inv);
        assert!(c.chest.slots[0].is_empty(), "coffre → joueur");
        assert_eq!(
            inv.slots[8].count, 10,
            "première case libre en partant de la fin"
        );
    }

    /// Shift-clic hopper : 5 slots, mêmes règles que le coffre.
    #[test]
    fn quick_move_hopper_routes_both_ways() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new_hopper((0, 64, 0), HopperState::default());
        inv.slots[10] = ItemStack::new(BLOCK_STONE, 3);
        c.quick_move(SlotRef::Player(10), &mut inv);
        assert_eq!(c.hopper.slots[0].count, 3);
        assert!(inv.slots[10].is_empty());

        c.quick_move(SlotRef::Hopper(0), &mut inv);
        assert!(c.hopper.slots[0].is_empty());
        assert_eq!(inv.slots[8].count, 3);
    }

    /// Distributeur/goutteur : `DispenserMenu` (9 slots 3×3 + inventaire),
    /// clics gauche/droit, shift-clic dans les deux sens et état replié
    /// `BlockEntity::Dispenser`.
    #[test]
    fn dispenser_container_slots_click_and_quick_move() {
        let mut inv = empty_inventory();
        let mut state = DispenserState::new(false);
        state.slots[2] = ItemStack::new(BLOCK_STONE, 4);
        let mut c = Container::new_dispenser((10, 64, 10), state);
        assert_eq!(c.kind, ContainerKind::Dispenser);
        assert_eq!(c.container_slots(), DISPENSER_SLOTS);
        assert_eq!(c.kind.grid_dim(), 0);
        let slots = c.menu_slots();
        assert_eq!(slots.len(), 9 + 36);
        assert_eq!(slots[0], SlotRef::Dispenser(0));
        assert_eq!(slots[8], SlotRef::Dispenser(8));
        assert_eq!(slots[9], SlotRef::Player(9));
        assert_eq!(slots[44], SlotRef::Player(8));
        // Bornes : un index hors des 9 slots machine reste vide.
        assert!(c.slot_stack(SlotRef::Dispenser(9), &inv).is_empty());

        // Clic gauche : retrait puis dépôt dans un autre slot machine.
        c.click(SlotRef::Dispenser(2), false, &mut inv);
        assert_eq!(c.cursor.count, 4);
        assert!(c.dispenser.as_ref().unwrap().slots[2].is_empty());
        c.click(SlotRef::Dispenser(5), false, &mut inv);
        assert_eq!(c.dispenser.as_ref().unwrap().slots[5].count, 4);
        assert!(c.cursor.is_empty());
        // Clic droit : moitié haute (ceil(4/2) = 2) sur le curseur.
        c.click(SlotRef::Dispenser(5), true, &mut inv);
        assert_eq!(c.cursor.count, 2);
        assert_eq!(c.dispenser.as_ref().unwrap().slots[5].count, 2);
        c.click(SlotRef::Dispenser(8), false, &mut inv);
        assert_eq!(c.dispenser.as_ref().unwrap().slots[8].count, 2);

        // Shift-clic inventaire → machine, puis machine → inventaire.
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.dispenser.as_ref().unwrap().slots[0].count, 4);
        assert!(inv.slots[9].is_empty());
        c.quick_move(SlotRef::Dispenser(0), &mut inv);
        assert!(c.dispenser.as_ref().unwrap().slots[0].is_empty());
        assert_eq!(inv.slots[8].count, 4);

        // État replié et reprise.
        match c.block_entity_state() {
            Some((pos, BlockEntity::Dispenser(d))) => {
                assert_eq!(pos, (10, 64, 10));
                assert!(!d.dropper);
                assert_eq!(d.slots[5].count, 2);
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        let mut other = DispenserState::new(true);
        other.slots[0] = ItemStack::new(BLOCK_STONE, 9);
        c.set_block_entity(BlockEntity::Dispenser(other));
        assert!(c.dispenser.as_ref().unwrap().dropper);
        assert_eq!(c.dispenser.as_ref().unwrap().slots[0].count, 9);
        c.set_block_entity(BlockEntity::Hopper(HopperState::default()));
        assert!(
            c.dispenser.as_ref().unwrap().dropper,
            "type différent : ignoré"
        );
    }

    /// Les métadonnées NBT des 9 slots d'un distributeur suivent l'ouverture et
    /// le repli (`load_block_entity_meta` / `sync_block_entity_meta`).
    #[test]
    fn dispenser_container_meta_roundtrip() {
        if !crate::minecraft_data::init() {
            return;
        }
        let pos = (322, 64, -12);
        let meta = ItemMeta {
            custom_name: Some("Butin".to_string()),
            ..ItemMeta::new()
        };
        let mut metas: Vec<Option<ItemMeta>> = vec![None; DISPENSER_SLOTS];
        metas[4] = Some(meta.clone());
        store_block_entity_meta(pos, metas);
        let mut state = DispenserState::new(false);
        state.slots[4] = item("diamond", 2);
        let mut c = Container::new_dispenser(pos, state);
        let inv = empty_inventory();
        assert_eq!(c.slot_meta(SlotRef::Dispenser(4), &inv), Some(meta.clone()));
        c.sync_block_entity_meta();
        let stored = block_entity_meta_at(pos).expect("table du distributeur");
        assert_eq!(stored[4], Some(meta));
        clear_block_entity_meta(pos);
    }

    /// Les slots d'un coffre/hopper restent dans le bloc à la fermeture, le
    /// curseur revient au joueur, et l'état ouvert est récupérable pour le
    /// registre (`block_entity_state`).
    #[test]
    fn block_entity_container_keeps_slots_and_exposes_state() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new_chest((5, 6, 7), ChestState::single());
        c.chest.slots[4] = ItemStack::new(BLOCK_STONE, 1);
        c.cursor = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        c.return_cursor(&mut inv);
        assert_eq!(inv.slots[0].count, 2);
        assert_eq!(c.chest.slots[4].count, 1, "les slots restent dans le bloc");
        match c.block_entity_state() {
            Some((pos, BlockEntity::Chest(state))) => {
                assert_eq!(pos, (5, 6, 7));
                assert_eq!(state.slots[4].count, 1);
            }
            other => panic!("état coffre attendu, obtenu {other:?}"),
        }

        let mut h = Container::new_hopper((8, 9, 10), HopperState::default());
        h.hopper.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        h.hopper.cooldown = 6;
        match h.block_entity_state() {
            Some((pos, BlockEntity::Hopper(state))) => {
                assert_eq!(pos, (8, 9, 10));
                assert_eq!(state.cooldown, 6);
            }
            other => panic!("état hopper attendu, obtenu {other:?}"),
        }
    }

    /// `set_block_entity` ne reprend que le type de la fenêtre ouverte.
    #[test]
    fn set_block_entity_matches_window_kind() {
        let mut c = Container::new_chest((0, 0, 0), ChestState::single());
        c.set_block_entity(BlockEntity::Chest(ChestState::double()));
        assert!(c.chest.double, "même type : repris");
        c.set_block_entity(BlockEntity::Hopper(HopperState::default()));
        assert!(c.chest.double, "type différent : ignoré");
    }

    // ───────────────────── Tonneaux et panneaux (lot 1) ─────────────────────

    /// Tonneau : menu de coffre simple (`ChestMenu.threeRows`) mais **27 slots
    /// du tonneau**, mêmes règles de clic et de shift-clic, état registre
    /// `BlockEntity::Barrel`.
    #[test]
    fn barrel_opens_as_chest_menu_with_27_barrel_slots() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut b = BarrelState::single();
        b.slots[5] = ItemStack::new(BLOCK_STONE, 3);
        let mut c = Container::new_barrel((10, 64, 10), b);
        assert_eq!(c.kind, ContainerKind::Chest);
        assert_eq!(c.container_slots(), 27);
        assert!(!c.chest_double());
        assert!(c.barrel.is_some());

        // Clic : la pile sort du **tonneau**, pas du coffre par défaut.
        c.click(SlotRef::Chest(5), false, &mut inv);
        assert!(c.barrel.as_ref().unwrap().slots[5].is_empty());
        assert_eq!(c.cursor.count, 3);
        assert!(c.chest.is_empty(), "le coffre interne reste vide");
        c.cursor = ItemStack::EMPTY;

        // Shift-clic sac → tonneau, puis tonneau → joueur.
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.barrel.as_ref().unwrap().slots[0].count, 4);
        assert!(inv.slots[9].is_empty());
        c.quick_move(SlotRef::Chest(0), &mut inv);
        assert!(c.barrel.as_ref().unwrap().slots[0].is_empty());
        assert_eq!(
            inv.slots[8].count, 4,
            "première case libre en partant de la fin"
        );

        // L'état replié est bien un tonneau (persistance `block_entities.json`).
        match c.block_entity_state() {
            Some((pos, BlockEntity::Barrel(state))) => {
                assert_eq!(pos, (10, 64, 10));
                assert!(
                    state.is_empty(),
                    "les 4 planches sont ressorties vers le joueur"
                );
                assert_eq!(state.loot_table, None);
            }
            other => panic!("tonneau attendu, obtenu {other:?}"),
        }
    }

    /// Éditeur de panneau : `EditBox` simple borné à 15 caractères par ligne
    /// (`block_entity::MAX_LINE_CHARS`), navigation de ligne, état replié
    /// `BlockEntity::Sign`.
    #[test]
    fn sign_editor_bounds_lines_and_exposes_sign_state() {
        let mut c = Container::new_sign((3, 64, 3), SignState::default());
        assert!(c.sign_editor());
        assert_eq!(c.container_slots(), 0);
        assert_eq!(c.recipe_book_type(), None, "aucun livre sur l'éditeur");

        for ch in "abcdefghijklmnopqrstuvwxyz".chars() {
            c.sign_push_char(ch);
        }
        let line0 = c.sign.as_ref().unwrap().front[0].clone();
        assert_eq!(line0.chars().count(), block_entity::MAX_LINE_CHARS);
        assert_eq!(line0, "abcdefghijklmno");
        assert!(!c.sign_push_char('X'), "ligne pleine : refusé");
        assert!(c.sign_backspace());
        assert!(c.sign_push_char('X'));
        assert_eq!(c.sign.as_ref().unwrap().front[0], "abcdefghijklmnX");
        assert!(!c.sign_push_char('\n'), "contrôle refusé");

        // Ligne 3 puis navigation circulaire (`(line + 1) & 3`).
        assert!(c.sign_set_line(3));
        c.sign_push_char('z');
        assert_eq!(c.sign.as_ref().unwrap().front[3], "z");
        assert!(c.sign_scroll_line(1));
        assert_eq!(c.sign_line, 0, "3 + 1 → 0");
        assert!(!c.sign_set_line(block_entity::SIGN_LINES), "hors bornes");

        match c.block_entity_state() {
            Some((pos, BlockEntity::Sign(s))) => {
                assert_eq!(pos, (3, 64, 3));
                assert_eq!(s.front[0], "abcdefghijklmnX");
                assert_eq!(s.front[3], "z");
            }
            other => panic!("panneau attendu, obtenu {other:?}"),
        }
    }

    // ─────────────────── Stations artisanales Vanilla ───────────────────────

    fn item(name: &str, count: u8) -> ItemStack {
        crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .map(|id| ItemStack::new_item(id, count))
            .unwrap_or(ItemStack::EMPTY)
    }

    fn name_of(stack: ItemStack) -> Option<&'static str> {
        if stack.item {
            crate::minecraft_data::item_name_by_id(stack.id as u32)
        } else {
            Some(crate::minecraft_data::block_name(stack.id))
        }
    }

    fn empty_inventory() -> Inventory {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        inv
    }

    /// Titres, textures et ordre des menus des cinq stations.
    #[test]
    fn stations_metadata_and_menu_order() {
        let cases = [
            (
                ContainerKind::Enchanting,
                "minecraft_textures_gui_container_enchanting_table",
                "Enchant",
                8.0,
            ),
            (
                ContainerKind::Brewing,
                "minecraft_textures_gui_container_brewing_stand",
                "Brewing Stand",
                8.0,
            ),
            (
                ContainerKind::Stonecutter,
                "minecraft_textures_gui_container_stonecutter",
                "Stonecutter",
                8.0,
            ),
            (
                ContainerKind::Smithing,
                "minecraft_textures_gui_container_smithing",
                "Upgrade Gear",
                44.0,
            ),
            (
                ContainerKind::Anvil,
                "minecraft_textures_gui_container_anvil",
                "Repair & Name",
                60.0,
            ),
            (
                ContainerKind::Grindstone,
                "minecraft_textures_gui_container_grindstone",
                "Repair & Disenchant",
                8.0,
            ),
            (
                ContainerKind::Loom,
                "minecraft_textures_gui_container_loom",
                "Loom",
                8.0,
            ),
            (
                ContainerKind::CartographyTable,
                "minecraft_textures_gui_container_cartography_table",
                "Cartography Table",
                8.0,
            ),
        ];
        for (kind, texture, title, title_x) in cases {
            assert_eq!(kind.texture(), texture);
            assert_eq!(kind.title(), title);
            assert_eq!(kind.grid_dim(), 0);
            assert_eq!(kind.gui_height(), 166.0);
            assert_eq!(kind.title_x(), title_x);
            assert_eq!(kind.inventory_label_y(), 72.0);
        }
        // `titleLabelY` : défaut 6, Loom/Cartography −2, Stonecutter −1,
        // Smithing fixé à 15.
        assert_eq!(ContainerKind::Stonecutter.title_y(), 5.0);
        assert_eq!(ContainerKind::Smithing.title_y(), 15.0);
        assert_eq!(ContainerKind::Loom.title_y(), 4.0);
        assert_eq!(ContainerKind::CartographyTable.title_y(), 4.0);
        assert_eq!(ContainerKind::Enchanting.title_y(), 6.0);

        let enc = Container::new(ContainerKind::Enchanting).menu_slots();
        assert_eq!(enc[0], SlotRef::EnchantItem);
        assert_eq!(enc[1], SlotRef::EnchantLapis);
        assert_eq!(enc[2], SlotRef::Player(9));

        let brew = Container::new(ContainerKind::Brewing).menu_slots();
        assert_eq!(brew[0], SlotRef::Brew(0));
        assert_eq!(brew[4], SlotRef::Brew(4));
        assert_eq!(brew[5], SlotRef::Player(9));

        let stone = Container::new(ContainerKind::Stonecutter).menu_slots();
        assert_eq!(stone[0], SlotRef::StonecutterInput);
        assert_eq!(stone[1], SlotRef::StonecutterResult);

        let smith = Container::new(ContainerKind::Smithing).menu_slots();
        assert_eq!(smith[0], SlotRef::Smithing(0));
        assert_eq!(smith[3], SlotRef::Smithing(3));

        let grind = Container::new(ContainerKind::Grindstone).menu_slots();
        assert_eq!(grind[0], SlotRef::Grindstone(0));
        assert_eq!(grind[1], SlotRef::Grindstone(1));
        assert_eq!(grind[2], SlotRef::Grindstone(2));
        assert_eq!(grind[3], SlotRef::Player(9));

        let loom = Container::new(ContainerKind::Loom).menu_slots();
        assert_eq!(loom[0], SlotRef::Loom(0));
        assert_eq!(loom[3], SlotRef::Loom(3));
        assert_eq!(loom[4], SlotRef::Player(9));

        let carto = Container::new(ContainerKind::CartographyTable).menu_slots();
        assert_eq!(carto[0], SlotRef::Cartography(0));
        assert_eq!(carto[2], SlotRef::Cartography(2));
        assert_eq!(carto[3], SlotRef::Player(9));

        let anvil = Container::new(ContainerKind::Anvil).menu_slots();
        assert_eq!(anvil[0], SlotRef::AnvilLeft);
        assert_eq!(anvil[1], SlotRef::AnvilRight);
        assert_eq!(anvil[2], SlotRef::AnvilResult);
    }

    /// Alambic : 400 ticks, une poudre de blaze = 20 brassages, ingrédient
    /// consommé une seule fois pour trois fioles.
    #[test]
    fn brewing_ticks_through_container() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut c = Container::new_brewing((1, 64, 1));
        c.brewing
            .set_bottle(0, Some(brewing::BrewedPotion::water()));
        c.brewing
            .set_bottle(2, Some(brewing::BrewedPotion::water()));
        c.brewing.set_ingredient(item("nether_wart", 2));
        c.brewing.set_fuel(item("blaze_powder", 1));
        assert!(c.brewing.can_brew());
        c.tick_stations();
        assert_eq!(c.brewing.brew_time, brewing::BREW_TIME);
        for _ in 0..brewing::BREW_TIME {
            c.tick_stations();
        }
        assert_eq!(
            c.brewing.bottle(0).unwrap().kind,
            brewing::PotionKind::Awkward
        );
        assert_eq!(
            c.brewing.bottle(2).unwrap().kind,
            brewing::PotionKind::Awkward
        );
        assert_eq!(c.brewing.ingredient.count, 1);
        assert_eq!(c.brewing.fuel_uses, brewing::MAX_FUEL_USES - 1);
    }

    /// Table d'enchantement : trois offres déterministes, lapis + niveaux
    /// débités, enchantements conservés dans `applied` (pas de NBT).
    #[test]
    fn enchanting_offers_and_apply() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut c = Container::new_enchanting((0, 64, 0));
        c.set_enchanting_context(15, 30, false);
        c.enchanting.set_item(item("diamond_sword", 1));
        c.enchanting.set_lapis(item("lapis_lazuli", 64));

        // Cherche une graine avec au moins une offre compatible.
        let mut chosen = None;
        for seed in 0..200 {
            c.enchanting.set_seed(seed);
            if let Some(i) = (0..enchanting::OFFER_COUNT).find(|i| {
                c.enchanting
                    .offer(*i)
                    .is_some_and(|o| !o.enchantments.is_empty())
            }) {
                chosen = Some(i);
                break;
            }
        }
        let slot = chosen.expect("au moins une offre en diamant");
        let offer = c.enchanting.offer(slot).unwrap().clone();
        let before_lapis = c.enchanting.lapis.count;
        let before_levels = c.levels;
        let mut inv = empty_inventory();
        c.click(SlotRef::EnchantOffer(slot), false, &mut inv);

        assert_eq!(c.enchanting.lapis.count, before_lapis - offer.lapis_cost);
        assert_eq!(
            c.levels,
            before_levels - (slot as i32 + 1),
            "le coût affiché est un prérequis, seuls slot+1 niveaux sont dépensés"
        );
        assert!(!c.enchanting.applied.is_empty());
        assert_eq!(c.enchanting.item.id, item("diamond_sword", 1).id);
        assert_eq!(c.enchanting.item.count, 1);

        // Créatif : niveaux non débités.
        let mut creative = Container::new_enchanting((0, 64, 0));
        creative.set_enchanting_context(15, 0, true);
        creative.enchanting.set_item(item("diamond_sword", 1));
        creative.enchanting.set_lapis(item("lapis_lazuli", 64));
        let mut slot_ok = None;
        for seed in 0..200 {
            creative.enchanting.set_seed(seed);
            if let Some(i) = (0..enchanting::OFFER_COUNT).find(|i| {
                creative
                    .enchanting
                    .offer(*i)
                    .is_some_and(|o| !o.enchantments.is_empty())
            }) {
                slot_ok = Some(i);
                break;
            }
        }
        let mut inv = empty_inventory();
        creative.click(SlotRef::EnchantOffer(slot_ok.unwrap()), false, &mut inv);
        assert_eq!(creative.levels, 0);
    }

    /// Tailleur de pierre : sélection de recette, fabrication (1 entrée),
    /// résultat au clic puis shift-clic.
    #[test]
    fn stonecutter_recipe_and_take() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut c = Container::new_stonecutter((0, 64, 0));
        c.stonecutter.set_input(item("stone", 2));
        let slab = c
            .stonecutter
            .recipes
            .iter()
            .position(|r| name_of(*r) == Some("stone_slab"))
            .expect("dalle");
        c.click(
            SlotRef::StonecutterRecipe(slab),
            false,
            &mut empty_inventory(),
        );
        assert_eq!(c.stonecutter.selected, slab);

        let mut inv = empty_inventory();
        c.click(SlotRef::StonecutterResult, false, &mut inv);
        assert_eq!(name_of(c.cursor), Some("stone_slab"));
        assert_eq!(c.cursor.count, 2);
        assert_eq!(c.stonecutter.input.count, 1);

        // Shift-clic : le résultat va directement dans l'inventaire.
        c.cursor = ItemStack::EMPTY;
        c.quick_move(SlotRef::StonecutterResult, &mut inv);
        assert!(c.stonecutter.input.is_empty(), "dernière entrée consommée");
        let total: u32 = inv
            .slots
            .iter()
            .filter(|s| name_of(**s) == Some("stone_slab"))
            .map(|s| s.count as u32)
            .sum();
        assert_eq!(total, 2);
    }

    /// Table de forge : transformation netherite puis trim (motif + matériau
    /// exposés, base conservée).
    #[test]
    fn smithing_netherite_and_trim() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut c = Container::new_smithing((0, 64, 0));
        c.smithing.set_slots(
            item("netherite_upgrade_smithing_template", 1),
            item("diamond_sword", 1),
            item("netherite_ingot", 1),
        );
        assert_eq!(
            c.smithing.result().map(|r| name_of(r.stack())),
            Some(Some("netherite_sword"))
        );
        let mut inv = empty_inventory();
        c.click(SlotRef::Smithing(3), false, &mut inv);
        assert_eq!(name_of(c.cursor), Some("netherite_sword"));
        assert!(c.smithing.template.is_empty() && c.smithing.base.is_empty());

        c.smithing.set_slots(
            item("coast_armor_trim_smithing_template", 1),
            item("diamond_chestplate", 1),
            item("gold_ingot", 1),
        );
        let output = c.smithing.result().unwrap();
        assert_eq!(
            output
                .trim()
                .map(|t| (t.pattern.as_str(), t.material.as_str())),
            Some(("coast", "gold"))
        );
        assert_eq!(name_of(output.stack()), Some("diamond_chestplate"));

        // Shift-clic du résultat : consomme les trois entrées.
        c.cursor = ItemStack::EMPTY;
        c.quick_move(SlotRef::Smithing(3), &mut inv);
        assert!(c.smithing.template.is_empty());
        assert!(c.smithing.addition.is_empty());
        let chest = inv
            .slots
            .iter()
            .find(|s| name_of(**s) == Some("diamond_chestplate"))
            .copied();
        assert!(chest.is_some(), "armure décorée dans l'inventaire");
    }

    /// Enclume : réparation (matériau), renommage, combinaison, coût et
    /// débit des niveaux, blocage « trop cher », contournement créatif.
    #[test]
    fn anvil_repair_rename_combine_and_cost() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();

        // Réparation : 400 dégâts, un diamant = 390 → 10 restants, coût 1.
        let mut c = Container::new_anvil((0, 64, 0));
        c.anvil.set_left(anvil::AnvilItem::new(ItemStack {
            damage: 400,
            ..item("diamond_sword", 1)
        }));
        c.anvil.set_right_stack(item("diamond", 1));
        assert_eq!(c.anvil.result().unwrap().xp_cost, 1);
        c.levels = 10;
        c.click(SlotRef::AnvilResult, false, &mut inv);
        assert_eq!(c.levels, 9, "coût débité");
        assert_eq!(c.cursor.damage, 10);
        assert!(c.anvil.left.is_none() && c.anvil.right.is_none());

        // Renommage seul : 1 niveau.
        let mut c = Container::new_anvil((0, 64, 0));
        c.anvil.set_left_stack(item("diamond_sword", 1));
        c.set_anvil_name(Some("Excalibur".to_string()));
        let result = c.anvil.result().unwrap().clone();
        assert_eq!(result.item.name.as_deref(), Some("Excalibur"));
        assert_eq!(result.xp_cost, 1);
        c.levels = 3;
        c.cursor = ItemStack::EMPTY;
        c.click(SlotRef::AnvilResult, false, &mut inv);
        assert_eq!(c.levels, 2);

        // Combinaison : durabilité + enchantements fusionnés, pénalité de
        // travaux antérieurs.
        let mut c = Container::new_anvil((0, 64, 0));
        c.anvil.set_left(
            anvil::AnvilItem::new(ItemStack {
                damage: 100,
                ..item("diamond_sword", 1)
            })
            .with_enchantment("sharpness", 2)
            .with_repair_count(1),
        );
        c.anvil.set_right(
            anvil::AnvilItem::new(ItemStack {
                damage: 100,
                ..item("diamond_sword", 1)
            })
            .with_enchantment("sharpness", 2),
        );
        let result = c.anvil.result().unwrap().clone();
        assert!(result.combined);
        assert_eq!(result.item.stack.damage, 0);
        assert_eq!(result.item.enchantment_level("sharpness"), 3);
        // Durabilité (+2) + sharpness 3 × poids 1 (+3) + pénalité 1 = 6.
        assert_eq!(result.xp_cost, 6, "2 (durabilité) + 3 (enchantement) + 1");

        // Trop cher en survie (coût > 39), autorisé en créatif. Vanilla ajoute
        // la valeur NBT `RepairCost` telle quelle : 40 + réparation = 41.
        let mut c = Container::new_anvil((0, 64, 0));
        c.anvil.set_left(anvil::AnvilItem::new(ItemStack {
            damage: 400,
            ..item("diamond_sword", 1)
        }).with_repair_count(40));
        c.anvil.set_right_stack(item("diamond", 1));
        assert!(c.anvil.result().unwrap().xp_cost > anvil::MAX_SURVIVAL_COST);
        c.levels = 100;
        c.cursor = ItemStack::EMPTY;
        c.click(SlotRef::AnvilResult, false, &mut inv);
        assert!(c.cursor.is_empty(), "trop cher : résultat refusé");
        c.set_station_creative(true);
        c.click(SlotRef::AnvilResult, false, &mut inv);
        assert!(!c.cursor.is_empty(), "créatif : résultat pris sans coût");
    }

    /// Shift-clic dans l'alambic : potion → fiole, poudre de blaze → carburant,
    /// ingrédient → slot ingrédient. L'état se sérialise (persistance, plus de
    /// restitution au joueur à la fermeture).
    #[test]
    fn brewing_quick_move_and_state_round_trip() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let mut c = Container::new_brewing((0, 64, 0));
        inv.slots[9] = item("potion", 1);
        let mut potion_meta = ItemMeta::default();
        potion_meta.potion = Some("minecraft:long_swiftness".to_string());
        inv.set_meta(9, Some(potion_meta));
        inv.slots[10] = item("blaze_powder", 3);
        inv.slots[11] = item("nether_wart", 2);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(
            c.brewing.bottle(0),
            Some(brewing::BrewedPotion {
                kind: brewing::PotionKind::Swiftness,
                variant: brewing::PotionVariant::Long,
                form: brewing::PotionForm::Drink,
            }),
            "potion → fiole avec son tag Potion"
        );
        c.quick_move(SlotRef::Player(10), &mut inv);
        assert_eq!(c.brewing.fuel.count, 3);
        c.quick_move(SlotRef::Player(11), &mut inv);
        assert_eq!(c.brewing.ingredient.count, 2);

        let saved = c.brewing.to_saved((0, 64, 0));
        let (pos, restored) = brewing::BrewingState::from_saved(&saved).expect("alambic relu");
        assert_eq!(pos, (0, 64, 0));
        assert!(restored.bottle(0).is_some(), "fiole conservée");
        assert_eq!(restored.fuel.count, 3);
        assert_eq!(restored.ingredient.count, 2);
        assert_eq!(&restored, &c.brewing, "round-trip identique");

        // Retour fiole → inventaire : le tag `Potion` suit la pile.
        c.quick_move(SlotRef::Brew(0), &mut inv);
        assert!(c.brewing.bottle(0).is_none());
        assert!(
            (0..inv.slots.len())
                .any(|i| inv.slots[i].id == item("potion", 1).id
                    && inv.meta(i).and_then(|m| m.potion.as_deref())
                        == Some("minecraft:long_swiftness")),
            "potion sortie avec sa métadonnée"
        );
    }

    /// Table d'enchantement : lapis uniquement dans son slot, enchantable dans
    /// le slot item, shift-clic de l'inventaire vers les bons slots.
    #[test]
    fn enchanting_slot_filters_and_quick_move() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut c = Container::new(ContainerKind::Enchanting);
        let mut inv = empty_inventory();
        c.cursor = item("diamond_sword", 1);
        c.click(SlotRef::EnchantLapis, false, &mut inv);
        assert!(c.enchanting.lapis.is_empty(), "épée refusée dans le lapis");
        c.click(SlotRef::EnchantItem, false, &mut inv);
        assert_eq!(c.enchanting.item.id, item("diamond_sword", 1).id);

        inv.slots[9] = item("lapis_lazuli", 5);
        c.quick_move(SlotRef::Player(9), &mut inv);
        assert_eq!(c.enchanting.lapis.count, 5, "lapis → slot lapis");
    }

    /// Enclume : le NBT (nom, enchantements, dégâts) suit la pile déposée et
    /// ressort sur le curseur/le résultat, puis à la fermeture vers l'inventaire.
    #[test]
    fn anvil_transfere_et_persiste_le_nbt() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let mut c = Container::new_anvil((0, 64, 0));
        let sword = item("diamond_sword", 1);
        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 2));
        meta.damage = 10;
        c.cursor = ItemStack {
            damage: 10,
            ..sword
        };
        c.cursor_meta = Some(meta.clone());
        c.click(SlotRef::AnvilLeft, false, &mut inv);
        assert!(c.cursor.is_empty());
        assert_eq!(
            c.anvil
                .left
                .as_ref()
                .unwrap()
                .enchantment_level("sharpness"),
            2
        );
        assert_eq!(c.anvil.left.as_ref().unwrap().meta().damage, 10);

        // Renommage : le résultat porte le nom dans son `ItemMeta`.
        c.set_anvil_name(Some("Excalibur".to_string()));
        c.levels = 100;
        c.click(SlotRef::AnvilResult, false, &mut inv);
        let out_meta = c.cursor_meta.as_ref().expect("NBT du résultat");
        assert_eq!(out_meta.custom_name.as_deref(), Some("Excalibur"));
        assert_eq!(out_meta.level("sharpness"), 2);
        assert_eq!(out_meta.damage, 10);

        // Fermeture : les entrées restantes sont rendues avec leur NBT.
        c.click(SlotRef::AnvilLeft, false, &mut inv); // remet le curseur à gauche
        c.return_station_items(&mut inv);
        let slot = inv
            .slots
            .iter()
            .position(|s| !s.is_empty())
            .expect("pile rendue");
        assert!(
            inv.meta(slot).is_some(),
            "la pile rendue conserve sa table latérale"
        );
    }

    /// Table d'enchantement : les enchantements appliqués sont écrits dans le
    /// `ItemMeta` de l'item et survivent à la fermeture (retour inventaire).
    #[test]
    fn enchanting_ecrit_les_enchantements_dans_le_meta() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let mut c = Container::new_enchanting((0, 64, 0));
        c.set_enchanting_context(15, 30, false);
        c.enchanting.set_item(item("diamond_sword", 1));
        c.enchanting.set_lapis(item("lapis_lazuli", 64));
        c.enchanting.set_seed(42);
        let slot = (0..enchanting::OFFER_COUNT)
            .find(|i| c.enchanting.can_apply(*i))
            .expect("une offre applicable");
        let applied = c.apply_enchantment(slot).expect("enchantement appliqué");
        let meta = c.enchanting.item_meta.as_ref().expect("NBT de l'item");
        for e in &applied {
            assert!(meta.level(&e.id) >= e.level, "{} écrit dans le meta", e.id);
        }

        c.return_station_items(&mut inv);
        let slot = inv
            .slots
            .iter()
            .position(|s| !s.is_empty())
            .expect("item rendu");
        assert_eq!(
            inv.meta(slot).unwrap().enchantments.len(),
            applied.len(),
            "les enchantements persistent dans l'inventaire"
        );
    }

    // ─────────── Gestes Vanilla : double-clic, glisser, molette ───────────

    /// Double-clic (`PICKUP_ALL`) : aspire les piles identiques en deux passes
    /// (piles incomplètes d'abord, piles pleines ensuite), plafonné au stack max.
    #[test]
    fn pickup_all_gathers_partial_then_full_stacks() {
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_STONE, 2);
        inv.slots[10] = ItemStack::new(BLOCK_STONE, 64);
        inv.slots[11] = ItemStack::new(BLOCK_OAK_PLANKS, 5);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 10);

        // Le slot double-cliqué est vide (le premier clic a pris sa pile).
        assert!(c.pickup_all(SlotRef::Player(0), false, &mut inv));
        assert_eq!(c.cursor.count, 64, "curseur rempli au stack max");
        assert!(inv.slots[9].is_empty(), "pile incomplète absorbée");
        assert_eq!(
            inv.slots[10].count, 12,
            "passe 1 : la pile pleine est entamée ensuite"
        );
        assert_eq!(inv.slots[11].count, 5, "un autre item n'est jamais aspiré");
        // Curseur plein : plus rien à prendre.
        assert!(!c.pickup_all(SlotRef::Player(0), false, &mut inv));
    }

    /// Le double-clic est consommé (`lastButtonClickTime = 0` au relâchement
    /// Vanilla) : un troisième clic rapproché redevient un clic simple.
    #[test]
    fn note_click_consumes_the_double_click() {
        let mut c = Container::new(ContainerKind::PlayerInventory);
        let slot = SlotRef::Player(9);
        assert!(!c.note_click(slot, false));
        assert!(c.note_click(slot, false), "deuxième clic = double-clic");
        assert!(!c.note_click(slot, false), "troisième clic = simple");
    }

    /// `PICKUP_ALL` exige un slot double-cliqué vide (après le premier clic) ;
    /// un slot encore prélevable bloque le ramassage.
    #[test]
    fn pickup_all_requires_clicked_slot_empty() {
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_STONE, 3);
        inv.slots[10] = ItemStack::new(BLOCK_STONE, 3);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 1);
        assert!(
            !c.pickup_all(SlotRef::Player(9), false, &mut inv),
            "le slot cliqué contient encore une pile prélevable"
        );
        assert_eq!(c.cursor.count, 1);
    }

    /// Clic molette créatif (`CLONE`) : pile pleine copiée dans le curseur,
    /// slot source intact ; refusé si le curseur n'est pas vide.
    #[test]
    fn clone_slot_copies_full_stack_without_consuming() {
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_STONE, 7);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        assert!(c.clone_slot(SlotRef::Player(9), &mut inv));
        assert_eq!(c.cursor.count, 64);
        assert_eq!(inv.slots[9].count, 7, "slot source intact");
        assert!(
            !c.clone_slot(SlotRef::Player(9), &mut inv),
            "curseur non vide : pas de clone"
        );
    }

    /// Glisser gauche (`QUICK_CRAFT` charitable) : répartition égale, reste sur
    /// le curseur (division entière Vanilla).
    #[test]
    fn quick_craft_even_split() {
        let mut inv = empty_inventory();
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 10);
        assert!(c.begin_quick_craft(SlotRef::Player(9), false, &mut inv));
        assert!(c.quick_craft_add(SlotRef::Player(10), &mut inv));
        assert!(c.quick_craft_add(SlotRef::Player(11), &mut inv));
        assert!(c.quick_craft_commit(&mut inv));
        assert_eq!(inv.slots[9].count, 3);
        assert_eq!(inv.slots[10].count, 3);
        assert_eq!(inv.slots[11].count, 3);
        assert_eq!(c.cursor.count, 1, "reste de 10 / 3");
    }

    /// Glisser droit (`QUICK_CRAFT` greedy) : un exemplaire par slot peint.
    #[test]
    fn quick_craft_one_each() {
        let mut inv = empty_inventory();
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 5);
        assert!(c.begin_quick_craft(SlotRef::Player(9), true, &mut inv));
        assert!(c.quick_craft_add(SlotRef::Player(10), &mut inv));
        assert!(c.quick_craft_add(SlotRef::Player(11), &mut inv));
        assert!(c.quick_craft_commit(&mut inv));
        assert_eq!(inv.slots[9].count, 1);
        assert_eq!(inv.slots[10].count, 1);
        assert_eq!(inv.slots[11].count, 1);
        assert_eq!(c.cursor.count, 2);
    }

    /// Un seul slot peint = clic normal (`quickCraftSlots.size() == 1`) :
    /// tout le curseur est déposé à gauche.
    #[test]
    fn quick_craft_single_slot_is_plain_click() {
        let mut inv = empty_inventory();
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 10);
        assert!(c.begin_quick_craft(SlotRef::Player(9), false, &mut inv));
        assert!(c.quick_craft_commit(&mut inv));
        assert_eq!(inv.slots[9].count, 10);
        assert!(c.cursor.is_empty());
    }

    /// Le glisser ne peint pas un slot occupé par un autre item et respecte la
    /// taille de pile du slot.
    #[test]
    fn quick_craft_skips_other_items_and_caps_stack() {
        let mut inv = empty_inventory();
        inv.slots[10] = ItemStack::new(BLOCK_STONE, 62);
        inv.slots[11] = ItemStack::new(BLOCK_OAK_PLANKS, 4);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 10);
        assert!(c.begin_quick_craft(SlotRef::Player(9), false, &mut inv));
        assert!(c.quick_craft_add(SlotRef::Player(10), &mut inv));
        assert!(
            !c.quick_craft_add(SlotRef::Player(11), &mut inv),
            "item différent : pas peint"
        );
        assert!(c.quick_craft_commit(&mut inv));
        assert_eq!(inv.slots[9].count, 5);
        assert_eq!(inv.slots[10].count, 64, "plafonné à 64");
        assert_eq!(inv.slots[11].count, 4, "planches intactes");
        assert_eq!(c.cursor.count, 3, "10 − 5 − 2");
    }

    /// Touche 1-9 (`SWAP`) : refusée si le curseur n'est pas vide (le client
    /// Vanilla n'envoie `SWAP` que dans ce cas).
    #[test]
    fn swap_with_hotbar_requires_empty_cursor() {
        let mut inv = empty_inventory();
        inv.slots[0] = ItemStack::new(BLOCK_STONE, 5);
        inv.slots[9] = ItemStack::new(BLOCK_OAK_PLANKS, 3);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.cursor = ItemStack::new(BLOCK_STONE, 1);
        c.swap_with_hotbar(SlotRef::Player(9), 0, &mut inv);
        assert_eq!(inv.slots[0].count, 5);
        assert_eq!(inv.slots[9].count, 3);
        assert_eq!(c.cursor.count, 1);
    }

    /// Touche F (`SWAP` bouton 40) : échange avec le slot off-hand.
    #[test]
    fn offhand_swap_exchanges_hovered_slot() {
        let mut inv = empty_inventory();
        inv.slots[9] = ItemStack::new(BLOCK_IRON_ORE, 4);
        inv.slots[crate::inventory::OFFHAND_SLOT] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.swap_with_offhand(SlotRef::Player(9), &mut inv);
        assert_eq!(inv.slots[9].id, BLOCK_OAK_PLANKS);
        assert_eq!(inv.slots[9].count, 2);
        assert_eq!(inv.slots[crate::inventory::OFFHAND_SLOT].id, BLOCK_IRON_ORE);
        assert_eq!(inv.slots[crate::inventory::OFFHAND_SLOT].count, 4);
    }

    /// Shift-clic sur le résultat : craft répété du maximum possible (2×2),
    /// chaque craft consomme une bûche et dépose 4 planches.
    #[test]
    fn shift_click_craft_result_crafts_maximum() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.grid[0] = ItemStack::new(BLOCK_OAK_LOG, 4);
        c.refresh();
        c.quick_move(SlotRef::Result, &mut inv);
        let planks: u32 = inv
            .slots
            .iter()
            .filter(|s| s.id == BLOCK_OAK_PLANKS && !s.item)
            .map(|s| s.count as u32)
            .sum();
        assert_eq!(planks, 16, "4 crafts × 4 planches");
        assert!(c.grid[0].is_empty(), "les 4 bûches sont consommées");
        assert_eq!(c.result, None);
    }

    /// Clic droit sur le résultat avec main vide : moitié haute
    /// (`(count + 1) / 2`) mais un exemplaire de chaque ingrédient est consommé.
    #[test]
    fn right_click_result_takes_half() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = empty_inventory();
        let mut c = Container::new(ContainerKind::PlayerInventory);
        c.grid[0] = ItemStack::new(BLOCK_OAK_LOG, 1);
        c.refresh();
        assert_eq!(c.result.map(|r| r.count), Some(4), "1 bûche → 4 planches");
        c.click(SlotRef::Result, true, &mut inv);
        assert_eq!(c.cursor.id, BLOCK_OAK_PLANKS);
        assert_eq!(c.cursor.count, 2, "moitié haute de 4");
        assert!(c.grid[0].is_empty());
        assert_eq!(c.result, None);
    }

    /// Clic droit sur le résultat du fourneau : moitié haute, l'excédent reste
    /// dans le slot (Vanilla `tryRemove`).
    #[test]
    fn right_click_furnace_result_takes_half() {
        let mut inv = empty_inventory();
        let mut c = Container::new_furnace((0, 64, 0));
        c.furnace.slots[SLOT_RESULT] = ItemStack::new(BLOCK_IRON_ORE, 5);
        c.click(SlotRef::Furnace(SLOT_RESULT), true, &mut inv);
        assert_eq!(c.cursor.count, 3);
        assert_eq!(c.furnace.slots[SLOT_RESULT].count, 2);
        // Curseur non vide et même item : `mayPlace` est faux, la branche
        // `isSameItem` retire tout ce qui rentre (2 restants), même à droite.
        c.click(SlotRef::Furnace(SLOT_RESULT), true, &mut inv);
        assert_eq!(c.cursor.count, 5);
        assert!(c.furnace.slots[SLOT_RESULT].is_empty());
    }

    /// Fermeture : l'excédent que l'inventaire plein ne peut pas reprendre est
    /// retourné pour être jeté au sol (aucune pile perdue).
    #[test]
    fn close_remainders_are_returned_for_dropping() {
        let mut inv = empty_inventory();
        for i in 0..crate::inventory::HOTBAR_SIZE + crate::inventory::INVENTORY_MAIN_SIZE {
            inv.slots[i] = ItemStack::new(BLOCK_STONE, 64);
        }
        let mut c = Container::new(ContainerKind::Crafting);
        c.grid[0] = ItemStack::new(BLOCK_OAK_PLANKS, 3);
        c.cursor = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        let grid_overflow = c.return_grid_remainder(&mut inv);
        assert_eq!(grid_overflow.len(), 1);
        assert_eq!(grid_overflow[0].0.count, 3);
        let cursor_overflow = c
            .return_cursor_remainder(&mut inv)
            .expect("curseur plein → excédent");
        assert_eq!(cursor_overflow.0.count, 2);
        assert!(c.cursor.is_empty());
        assert!(c.grid[0].is_empty());
    }

    /// Les métadonnées latérales d'un block entity font l'aller-retour
    /// ouverture/fermeture (coffre), sans modifier l'état `ChestState`.
    #[test]
    fn coffre_conserve_le_nbt_des_items() {
        if !crate::minecraft_data::init() {
            return;
        }
        let pos = (321, 64, -12);
        let meta = ItemMeta {
            custom_name: Some("Butin".to_string()),
            ..ItemMeta::new()
        };
        let mut metas: Vec<Option<ItemMeta>> = vec![None; crate::world::block_entity::CHEST_SLOTS];
        metas[2] = Some(meta.clone());
        store_block_entity_meta(pos, metas);
        let mut state = ChestState::single();
        state.slots[2] = item("diamond", 4);
        let mut c = Container::new_chest(pos, state);
        assert_eq!(
            c.slot_meta(SlotRef::Chest(2), &empty_inventory()),
            Some(meta.clone())
        );
        c.sync_block_entity_meta();
        let stored = block_entity_meta_at(pos).expect("table du coffre");
        assert_eq!(stored[2], Some(meta));
        clear_block_entity_meta(pos);
    }

    /// `HorseInventoryMenu` : selle + armure + **15** slots de coffre (3×5),
    /// pas 27 (`AbstractChestedHorse.getInventoryColumns` = 5).
    #[test]
    fn horse_inventory_slots_match_vanilla() {
        let mut horse = HorseState::default();
        horse.has_chest = true;
        let c = Container::new_horse(horse.clone());
        assert_eq!(c.container_slots(), 2 + 15);
        let slots = c.menu_slots();
        assert_eq!(slots[0], SlotRef::HorseSaddle);
        assert_eq!(slots[1], SlotRef::HorseArmor);
        assert_eq!(slots[2], SlotRef::HorseStorage(0));
        assert_eq!(slots[16], SlotRef::HorseStorage(14));
        assert_eq!(slots[17], SlotRef::Player(9));
        assert_eq!(slots.len(), 17 + 36);

        // Sans coffre, seuls selle + armure + inventaire joueur.
        horse.has_chest = false;
        let c = Container::new_horse(horse);
        assert_eq!(c.container_slots(), 2);
        assert_eq!(c.menu_slots().len(), 2 + 36);
        assert_eq!(
            crate::world::vehicle::HORSE_STORAGE_SLOTS,
            15,
            "coffre de cheval = 3 × 5 (HorseInventoryMenu)"
        );
    }

    /// `DecoratedPotRecipe` : croix 3×3 (cases 1/3/5/7) de briques/fragments →
    /// pot décoré avec `sherds` ; la prise consomme les 4 ingrédients et
    /// transporte `BlockEntityTag.sherds` sur le curseur.
    #[test]
    fn pot_decore_recette_speciale_et_sherds() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        let heart = crate::minecraft_data::item_id_by_name("heart_pottery_sherd").unwrap() as u16;
        let brick = crate::minecraft_data::item_id_by_name("brick").unwrap() as u16;
        let skull = crate::minecraft_data::item_id_by_name("skull_pottery_sherd").unwrap() as u16;
        c.grid[1] = ItemStack::new_item(heart, 1);
        c.grid[3] = ItemStack::new_item(brick, 1);
        c.grid[5] = ItemStack::new_item(skull, 1);
        c.grid[7] = ItemStack::new_item(brick, 1);
        c.refresh();
        let result = c.result.expect("pot décoré");
        assert_eq!(
            crate::minecraft_data::item_name_by_id(result.id as u32),
            Some("decorated_pot")
        );
        let expected = [
            "minecraft:heart_pottery_sherd".to_string(),
            "minecraft:brick".to_string(),
            "minecraft:skull_pottery_sherd".to_string(),
            "minecraft:brick".to_string(),
        ];
        assert_eq!(
            c.result_meta.as_ref().and_then(|m| m.sherds.clone()),
            Some(expected.clone())
        );
        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(c.cursor.id as u32),
            Some("decorated_pot")
        );
        assert_eq!(
            c.cursor_meta.as_ref().and_then(|m| m.sherds.clone()),
            Some(expected)
        );
        assert!(c.grid[1].is_empty()
            && c.grid[3].is_empty()
            && c.grid[5].is_empty()
            && c.grid[7].is_empty());
        assert!(c.result.is_none() && c.result_meta.is_none());
    }

    /// `SuspiciousStewRecipe` : bol + champignon brun + champignon rouge +
    /// petite fleur → ragoût suspect avec `Effects` de la fleur ; la prise du
    /// résultat consomme les 4 ingrédients et transporte le NBT sur le curseur.
    #[test]
    fn ragoût_suspect_recette_speciale_et_effets() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        let bowl = crate::minecraft_data::item_id_by_name("bowl").unwrap() as u16;
        let brown =
            crate::minecraft_data::id_by_name("brown_mushroom").unwrap();
        let red = crate::minecraft_data::id_by_name("red_mushroom").unwrap();
        let dandelion = crate::minecraft_data::id_by_name("dandelion").unwrap();
        c.grid[0] = ItemStack::new_item(bowl, 1);
        c.grid[1] = ItemStack::new(brown, 1);
        c.grid[2] = ItemStack::new(red, 1);
        c.grid[4] = ItemStack::new(dandelion, 1);
        c.refresh();
        let result = c.result.expect("ragoût suspect");
        assert_eq!(
            crate::minecraft_data::item_name_by_id(result.id as u32),
            Some("suspicious_stew")
        );
        let expected_effects = vec![crate::minecraft_data::StewEffect {
            effect_id: 23,
            duration: 7,
        }];
        let meta = c.result_meta.as_ref().expect("Effects du ragoût");
        assert_eq!(
            meta.stew_effects, expected_effects,
            "pissenlit : Saturation 7 ticks"
        );
        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(c.cursor.id as u32),
            Some("suspicious_stew")
        );
        assert_eq!(
            c.cursor_meta.as_ref().map(|m| m.stew_effects.clone()),
            Some(expected_effects)
        );
        assert!(c.grid[0].is_empty()
            && c.grid[1].is_empty()
            && c.grid[2].is_empty()
            && c.grid[4].is_empty());
        assert!(c.result.is_none() && c.result_meta.is_none());

        // Ingrédient manquant / doublon : pas de résultat.
        c.grid[0] = ItemStack::new_item(bowl, 1);
        c.grid[1] = ItemStack::new(brown, 1);
        c.grid[2] = ItemStack::new(brown, 1);
        c.grid[4] = ItemStack::new(dandelion, 1);
        c.refresh();
        assert!(c.result.is_none());
    }

    /// Les slots de cheval font l'aller-retour clic → pile.
    #[test]
    fn horse_inventory_click_roundtrip() {
        let mut inv = empty_inventory();
        let mut c = Container::new_horse(HorseState::default());
        c.cursor = ItemStack::new(77, 1);
        // Premier clic sur le slot selle : `mayPlace` laisse passer selon le
        // nom d'item ; sans données chargées l'item est inconnu, on passe donc
        // par `set_slot_stack` (interne) via un clic sur le stockage, qui
        // accepte tout quand le coffre existe.
        let mut horse = HorseState::default();
        horse.has_chest = true;
        let mut c = Container::new_horse(horse);
        c.cursor = ItemStack::new(77, 1);
        c.click(SlotRef::HorseStorage(0), false, &mut inv);
        assert_eq!(c.slot_stack(SlotRef::HorseStorage(0), &inv).count, 1);
        c.click(SlotRef::HorseStorage(0), false, &mut inv);
        assert_eq!(c.cursor.count, 1);
        assert!(c.slot_stack(SlotRef::HorseStorage(0), &inv).is_empty());
    }

    /// Lama : `HorseState::from_mob` expose `Strength` colonnes, tapis en
    /// slot armure, pas de selle (`Llama.isSaddleable` faux) ; `sync_to_mob`
    /// reporte tapis/stockage.
    #[test]
    fn horse_state_lama_force_tapis_et_stockage() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 31u32;
        let mut llama = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Llama,
            cgmath::Vector3::new(0.0, 64.0, 0.0),
            &mut rng,
        );
        llama.horse_tamed = true;
        llama.horse_chest = true;
        llama.set_llama_strength(3);
        llama.variants.llama_decor =
            Some(crate::render::entity::variants::LlamaDecor::Carpet(
                crate::render::entity::variants::SheepColor::Red,
            ));
        let state = HorseState::from_mob(&llama);
        assert!(state.is_llama);
        assert_eq!(state.columns, 3);
        assert_eq!(state.storage.len(), 9);
        assert!(!state.saddleable, "pas de selle sur un lama");
        assert!(state.can_wear_armor, "slot tapis");
        assert_eq!(
            item_name_of_stack(state.armor),
            "red_carpet",
            "tapis affiché dans le slot armure"
        );
        let c = Container::new_horse(state.clone());
        assert_eq!(c.container_slots(), 2 + 9);
        assert_eq!(c.menu_slots().len(), 2 + 9 + 36);

        // Retrait du tapis : le décor repasse à None.
        let mut emptied = state.clone();
        emptied.armor = ItemStack::EMPTY;
        emptied.storage[2] = ItemStack::new(
            crate::minecraft_data::id_by_name("stone").unwrap(),
            4,
        );
        emptied.sync_to_mob(&mut llama);
        assert_eq!(llama.variants.llama_decor, None);
        assert_eq!(llama.horse_storage.len(), 9);
        assert_eq!(llama.horse_storage[2].count, 4);
    }

    /// Recettes spéciales intégrées à la grille 2×2 / 3×3 : les restes
    /// (`getRemainingItems`) sont rendus dans la grille après la prise.
    #[test]
    fn recettes_speciales_duplication_banniere_et_copie_livre() {
        if !crate::minecraft_data::init() {
            return;
        }
        use crate::minecraft_data::BannerPatternInstance;
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        let red_banner = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("red_banner").unwrap(),
            1,
        );
        c.grid[0] = red_banner;
        c.grid[1] = red_banner;
        c.grid_meta[0] = Some(ItemMeta {
            patterns: vec![BannerPatternInstance::new("cre", 15)],
            ..ItemMeta::default()
        });
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(red_banner.id));
        assert_eq!(c.result_meta.as_ref().unwrap().patterns.len(), 1);
        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(c.cursor.same_kind(red_banner), true);
        assert_eq!(c.cursor.count, 1);
        assert_eq!(
            c.cursor_meta.as_ref().unwrap().patterns.len(),
            1,
            "motifs sur le curseur"
        );
        assert!(!c.grid[0].is_empty(), "bannière à motifs rendue");
        assert_eq!(c.grid_meta[0].as_ref().unwrap().patterns.len(), 1);
        assert!(c.grid[1].is_empty(), "bannière unie consommée");
        assert!(c.result.is_none());

        // Copie de livre écrit : 2 exemplaires, génération +1, l'original reste.
        let mut c = Container::new(ContainerKind::Crafting);
        let written = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("written_book").unwrap(),
            1,
        );
        let writable = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("writable_book").unwrap(),
            1,
        );
        c.grid[0] = written;
        c.grid[1] = writable;
        c.grid[2] = writable;
        c.grid_meta[0] = Some(ItemMeta {
            book_title: Some("Notes".into()),
            book_pages: vec!["p".into()],
            ..ItemMeta::default()
        });
        c.refresh();
        assert_eq!(c.result.map(|s| s.count), Some(2));
        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(c.cursor.count, 2);
        assert_eq!(c.cursor_meta.as_ref().unwrap().book_generation, 1);
        assert_eq!(c.cursor_meta.as_ref().unwrap().book_title.as_deref(), Some("Notes"));
        assert!(!c.grid[0].is_empty(), "livre écrit original rendu");
        assert!(c.grid[1].is_empty() && c.grid[2].is_empty());
    }

    /// `getCraftingRemainingItems` des recettes ordinaires : un ingrédient à
    /// reste (`craftRemainder`) est remplacé par ce reste (seau vide, bouteille).
    #[test]
    fn reste_d_ingredient_ordinaire_seau_et_bouteille() {
        if !crate::minecraft_data::init() {
            return;
        }
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::Crafting);
        let honey_bottle = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("honey_bottle").unwrap(),
            1,
        );
        let glass_bottle = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("glass_bottle").unwrap(),
            1,
        );
        let honey_block = crate::minecraft_data::id_by_name("honey_block").unwrap();
        for i in [0usize, 1, 3, 4] {
            c.grid[i] = honey_bottle;
        }
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(honey_block));
        c.click(SlotRef::Result, false, &mut inv);
        assert_eq!(c.cursor.id, honey_block);
        for i in [0usize, 1, 3, 4] {
            assert_eq!(c.grid[i], glass_bottle, "bouteille vide rendue case {i}");
        }

        let mut c = Container::new(ContainerKind::Crafting);
        let milk = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("milk_bucket").unwrap(),
            1,
        );
        let bucket = ItemStack::new_item(
            crate::minecraft_data::item_id_u16("bucket").unwrap(),
            1,
        );
        let sugar = ItemStack::new_item(crate::minecraft_data::item_id_u16("sugar").unwrap(), 1);
        let egg = ItemStack::new_item(crate::minecraft_data::item_id_u16("egg").unwrap(), 1);
        let wheat = ItemStack::new_item(crate::minecraft_data::item_id_u16("wheat").unwrap(), 1);
        // Gâteau : lait ×3, sucre, œuf, blé (ligne du milieu : sucre, œuf, blé).
        for i in [0usize, 1, 2] {
            c.grid[i] = milk;
        }
        c.grid[3] = sugar;
        c.grid[4] = egg;
        c.grid[5] = sugar;
        c.grid[6] = wheat;
        c.grid[7] = wheat;
        c.grid[8] = wheat;
        c.refresh();
        let cake = crate::minecraft_data::id_by_name("cake").unwrap();
        assert_eq!(c.result.map(|s| s.id), Some(cake));
        c.click(SlotRef::Result, false, &mut inv);
        for i in [0usize, 1, 2] {
            assert_eq!(c.grid[i], bucket, "seau vide rendu case {i}");
        }
        for i in [3usize, 4, 5, 6, 7, 8] {
            assert!(c.grid[i].is_empty(), "ingrédient consommé case {i}");
        }
    }


    /// Règle `doLimitedCrafting` (`RecipeHolder.setRecipeUsed`) : une recette
    /// non débloquée ne produit aucun résultat ; dès qu'elle est apprise, le
    /// résultat apparaît ; les recettes spéciales restent autorisées.
    #[test]
    fn limited_crafting_bloque_les_recettes_non_debloquees() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        recipe_book::reset_session();
        crate::container::set_limited_crafting(true);
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let mut c = Container::new(ContainerKind::Crafting);
        c.grid[0] = ItemStack::new(BLOCK_OAK_LOG, 1);
        c.refresh();
        assert!(
            c.result.is_none(),
            "doLimitedCrafting : recette inconnue → aucun résultat"
        );
        // Apprendre la recette des planches la rend craftable.
        let planks = crate::minecraft_data::recipe_by_id("oak_planks")
            .expect("recette oak_planks");
        assert!(recipe_book::learn(planks));
        c.refresh();
        assert_eq!(
            c.result.map(|s| s.id),
            Some(BLOCK_OAK_PLANKS),
            "recette débloquée → résultat présent"
        );
        // Règle désactivée : toutes les recettes sont de nouveau visibles.
        crate::container::set_limited_crafting(false);
        recipe_book::reset_session();
        c.refresh();
        assert_eq!(c.result.map(|s| s.id), Some(BLOCK_OAK_PLANKS));
        // Recette spéciale (ragoût suspect) : `isSpecial()` → autorisée même
        // sans recette connue et avec la règle active.
        crate::container::set_limited_crafting(true);
        recipe_book::reset_session();
        for s in c.grid.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        c.craft_remaining.clear();
        let bowl = crate::minecraft_data::item_id_u16("bowl").unwrap();
        let red = crate::minecraft_data::item_id_u16("red_mushroom").unwrap();
        let brown = crate::minecraft_data::item_id_u16("brown_mushroom").unwrap();
        let flower = crate::minecraft_data::item_id_u16("dandelion").unwrap();
        // Les champignons/fleurs peuvent être des blocs ou des items purs.
        let stack_for = |name: &str, id_item: u16| {
            if let Some(b) = crate::minecraft_data::id_by_name(name) {
                if b != 0 {
                    return ItemStack::new(b, 1);
                }
            }
            ItemStack::new_item(id_item, 1)
        };
        c.grid[0] = ItemStack::new_item(bowl, 1);
        c.grid[1] = stack_for("red_mushroom", red);
        c.grid[2] = stack_for("brown_mushroom", brown);
        c.grid[3] = stack_for("dandelion", flower);
        c.refresh();
        assert!(
            c.result.is_some(),
            "recette spéciale (ragoût suspect) autorisée en limited crafting"
        );
        crate::container::set_limited_crafting(false);
        recipe_book::reset_session();
    }

    #[test]
    fn clic_droit_sac_range_et_ressort() {
        if !crate::minecraft_data::init() {
            return;
        }
        let bundle_id = crate::minecraft_data::item_id_u16("bundle").expect("bundle");
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        let mut inv = Inventory::default();
        let mut c = Container::new(ContainerKind::PlayerInventory);
        inv.slots[9] = ItemStack::new(stone, 10);
        c.cursor = ItemStack::new_item(bundle_id, 1);
        // Curseur = sac, slot = pierre : clic droit → les 10 pierres entrent
        // dans le sac (poids 10), le slot se vide, son `insert` est mis en file.
        c.click(SlotRef::Player(9), true, &mut inv);
        assert!(inv.slots[9].is_empty());
        assert_eq!(c.pending_bundle_sound, Some("item.bundle.insert"));
        assert_eq!(c.cursor.count, 1);
        let meta = c.cursor_meta.as_ref().expect("contenu du sac");
        assert_eq!(meta.bundle_items.len(), 1);
        assert_eq!(meta.bundle_items[0].id, "minecraft:stone");
        assert_eq!(meta.bundle_items[0].count, 10);
        // Clic droit sur un slot vide : `removeOne` ressort la pile entière.
        c.click(SlotRef::Player(9), true, &mut inv);
        assert_eq!(inv.slots[9].id, stone);
        assert_eq!(inv.slots[9].count, 10);
        assert!(c.cursor_meta.is_none(), "sac vide sans autre NBT");
        assert_eq!(c.pending_bundle_sound, Some("item.bundle.remove_one"));
        // Sac dans le slot, terre sur le curseur : le curseur est rangé.
        inv.slots[10] = ItemStack::new_item(bundle_id, 1);
        let dirt = crate::minecraft_data::id_by_name("dirt").expect("dirt");
        c.cursor = ItemStack::new(dirt, 3);
        c.click(SlotRef::Player(10), true, &mut inv);
        assert!(c.cursor.is_empty());
        let slot_meta = c.slot_meta(SlotRef::Player(10), &inv).expect("sac du slot");
        assert_eq!(slot_meta.bundle_items[0].id, "minecraft:dirt");
        assert_eq!(slot_meta.bundle_items[0].count, 3);
        // Clic gauche : pas d'interception `BundleItem` (le clic normal prend).
        inv.slots[10] = ItemStack::new_item(bundle_id, 1);
        inv.set_meta(10, None);
        c.cursor = ItemStack::EMPTY;
        c.click(SlotRef::Player(10), false, &mut inv);
        assert!(c.cursor_meta.is_none());
        assert_eq!(c.cursor.id, bundle_id);
        assert!(inv.slots[10].is_empty());
    }

    /// Restes de recette (`getRemainingItems`) : si la grille et l'inventaire
    /// sont pleins, l'excédent est mis dans `craft_overflow` (au lieu d'être
    /// perdu) pour être jeté au sol par l'App.
    #[test]
    fn craft_overflow_conserve_les_restes_quand_l_inventaire_est_plein() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let bowl = crate::minecraft_data::item_id_u16("bowl").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let mut inv = Inventory::default();
        for slot in inv.slots.iter_mut() {
            *slot = ItemStack::new(stone, 64);
        }
        let mut c = Container::new(ContainerKind::Crafting);
        // La case 0 reste occupée par un autre item (pas de place pour le reste).
        c.grid[0] = ItemStack::new(BLOCK_OAK_PLANKS, 2);
        c.craft_remaining = vec![(0, ItemStack::new_item(bowl, 1), None)];
        c.consume_craft_ingredients(&mut inv);
        let overflow = c.take_craft_overflow();
        assert_eq!(overflow.len(), 1, "reste non rangé conservé");
        assert_eq!(overflow[0].0.id, bowl);
        assert_eq!(overflow[0].0.count, 1);
        assert!(c.take_craft_overflow().is_empty(), "drainé une seule fois");
    }
}
