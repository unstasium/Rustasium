// container/creative.rs - Inventaire créatif (picker) : onglets, recherche,
// grille 9×5 défilante, poubelle.
//
// Portage de `CreativeModeTabs` / `CreativeModeInventoryScreen` (Minecraft Java
// 1.20.1, `mcp_reborn/`) :
//   · **14 onglets** Vanilla : 5 catégories de la rangée haute + **HOTBAR**
//     (l.1096) + **SEARCH** (l.1099, variante historique `AllItems`) ; 5
//     catégories de la rangée basse + **OP_BLOCKS** (l.1554) + **Survival
//     Inventory** (l.1580) — soit 7 onglets par rangée ;
//   · **rangées/colonnes** de `CreativeModeTab.row()/column()` : rangée haute
//     Building(0), Colored(1), Natural(2), Functional(3), Redstone(4),
//     Hotbar(5), Search(6) ; rangée basse Tools(0), Combat(1), Food(2),
//     Ingredients(3), Spawn Eggs(4), OP(5), Inventory(6) (l.1112-1582) ;
//   · **classement** : table `TAB_DATA` copiée des `accept(...)` de
//     `CreativeModeTabs.java` — un item peut appartenir à plusieurs onglets
//     (172 cas : bûches Building+Natural, TNT Redstone+Combat, œuf Combat+
//     Ingredients…) et l'ordre Java est conservé ;
//   · **œufs d'apparition** : onglet SPAWN_EGGS (l.1474-1553) = `spawner` +
//     75 œufs ; `ender_dragon_spawn_egg` et `wither_spawn_egg` existent
//     (Items.java:1004,1057) mais ne sont acceptés par **aucun** onglet ;
//     teintes par mob `SPAWN_EGG_COLORS` (`new SpawnEggItem(…, fond, reflet)`,
//     Items.java:988-1064 ; `SpawnEggItem.getColor`, SpawnEggItem.java:126) —
//     le rendu d'items (`render/item_atlas.rs`) ne compose pas encore ces
//     teintes : la texture `item/spawn_egg.png` est utilisée telle quelle ;
//   · **grille 9×5** (45 slots) défilante par lignes (`CreativeModeInventoryScreen`
//     `calculateRowCount` / `getRowIndexForScroll`) ;
//   · **générateurs d'items** :
//     – `generatePresetPaintings` (l.911-914) : `functional_blocks` contient
//       `painting` + les 26 variantes du tag `PaintingVariantTags.PLACEABLE`
//       triées par `PAINTING_COMPARATOR` (surface puis largeur, ordre stable
//       du registre `PaintingVariants.bootstrap`) ;
//     – l.1554-1579 (`op_blocks`) : les 9 items opérateur, 16 variantes de
//       `light` (`LightBlock.setLightOnStack`, niveau 15→0, tag absent à 15)
//       et les 4 variantes de peinture **hors** `PLACEABLE` (`earth`, `wind`,
//       `water`, `fire`) triées par le même comparateur ;
//   · **recherche** (EditBox `itemGroup.search`, 50 caractères) : l'onglet
//     Search agrège les `getSearchTabDisplayItems()` de tous les autres
//     onglets (`CreativeModeTabs.java` l.1099-1111, ordre du registre des
//     onglets, dédoublonnage par item+tag comme
//     `ItemStackLinkedSet.createTypeAndTagSet`) puis filtre sur le nom
//     registry (`diamond`) et le nom affiché (`Diamond`) ; les items hors de
//     tout onglet (`ITEMS_WITHOUT_TAB`) n'y figurent pas, comme Vanilla ;
//   · clic sur un item → **pile complète sur le curseur** ; shift-clic → dans
//     l'inventaire ; slot **Destroy Item** (poubelle) vidant le curseur.
//
// Écarts documentés :
//   · **recherche** : les piles générées par NBT (livres enchantés à tous les
//     niveaux `SEARCH_TAB_ONLY` l.1471, potions/fusées/stews déclinées) ne
//     sont représentées que par leur item de base dans la table (même
//     convention que les onglets) ; l'ensemble des items et leur ordre sont
//     ceux de `getSearchTabDisplayItems` (items hors onglet exclus) ;
//   · **variantes de piles** (peintures presets `EntityTag.variant`, niveaux
//     de `light` `BlockStateTag.level`) : les entrées et leur ordre Java sont
//     portés (`CreativeVariant`, `CreativeState::item_variant` /
//     `slot_variant`) ; le picker attache la variante au curseur via
//     `ItemMeta` (`CreativeVariant::item_meta` : `painting_variant` /
//     `block_state_level`), la pose d'une peinture utilise la variante
//     demandée et celle d'un bloc de lumière recopie le niveau ;
//   · **œufs d'apparition** : les teintes par mob (`SPAWN_EGG_COLORS`) sont
//     composées par `render/item_tint.rs` et `render/item_atlas.rs` (fond
//     `spawn_egg.png` teinté index 0, taches `spawn_egg_overlay.png` index 1,
//     comme `ItemColors` / `ItemModelGenerator`), la table du module restant
//     la référence de parité vérifiée par les tests ;
//   · **Saved Hotbars** (`CreativeModeInventoryScreen.selectTab`, branche
//     `CreativeModeTab.Type.HOTBAR`, l.460-481) : 9 groupes de 9 piles lus
//     dans `HotbarManager` (`hotbar.nbt`, cf. `container::creative_hotbars`) ;
//     un groupe vide affiche un papier verrouillé (`CustomCreativeLock`,
//     `inventory.hotbarInfo`) sur la diagonale `(col == groupe)`. Les piles
//     sauvegardées sont cliquables avec leur quantité et leur `ItemMeta`
//     (enchantements, nom…), le papier verrouillé ne l'est pas
//     (`CustomCreativeSlot.mayPickup`).
//
// Les données des onglets (taille de pile, bloc posable, icône) viennent du
// registre d'items complet (`minecraft_data::items`).

use crate::inventory::ItemStack;
use crate::world::chunk::BLOCK_AIR;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Nombre d'onglets de la barre : **14** comme Vanilla 1.20.1 (10 onglets
/// d'items + All Items/Search + Hotbar + OP + Survival Inventory).
pub const CREATIVE_TAB_COUNT: usize = 14;
/// Colonnes / lignes de la grille du picker (Vanilla : 9×5).
pub const GRID_COLS: usize = 9;
pub const GRID_ROWS: usize = 5;
/// Taille maximale du champ de recherche (`EditBox` : 50).
pub const SEARCH_MAX: usize = 50;

/// Onglet de la barre de l'inventaire créatif.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CreativeTab {
    BuildingBlocks,
    ColoredBlocks,
    NaturalBlocks,
    FunctionalBlocks,
    RedstoneBlocks,
    /// Onglet **Search** Vanilla (background `item_search.png`, champ de
    /// recherche) : agrégat des `getSearchTabDisplayItems()` des autres
    /// onglets quand la recherche est vide, résultats filtrés sinon. Conservé
    /// sous le nom historique `AllItems` pour ne pas casser les appelants
    /// (`app/containers.rs`).
    AllItems,
    ToolsAndUtilities,
    Combat,
    FoodAndDrinks,
    Ingredients,
    SpawnEggs,
    /// Onglet **Survival Inventory** (pas de grille d'items).
    Inventory,
    /// Onglet **Saved Hotbars** Vanilla : 9 groupes de 9 piles sauvegardées
    /// (`HotbarManager`, `hotbar.nbt`), papier verrouillé sur la diagonale
    /// d'un groupe vide.
    Hotbar,
    /// Onglet **Operator Utilities** Vanilla (l.1554-1579), réservé aux
    /// opérateurs — tout le monde est opérateur en créatif solo.
    OpBlocks,
}

impl CreativeTab {
    /// Ordre de [`ALL`](Self::ALL). Les 12 premiers index sont **stables**
    /// (appelants/tests historiques) : 5 catégories de la rangée haute, puis
    /// All Items/Search, puis les 5 catégories de la rangée basse et
    /// l'inventaire. Hotbar et OP sont ajoutés en fin de liste mais rendus à
    /// leur position Vanilla (colonnes 5 de chaque rangée).
    pub const ALL: [CreativeTab; CREATIVE_TAB_COUNT] = [
        CreativeTab::BuildingBlocks,
        CreativeTab::ColoredBlocks,
        CreativeTab::NaturalBlocks,
        CreativeTab::FunctionalBlocks,
        CreativeTab::RedstoneBlocks,
        CreativeTab::AllItems,
        CreativeTab::ToolsAndUtilities,
        CreativeTab::Combat,
        CreativeTab::FoodAndDrinks,
        CreativeTab::Ingredients,
        CreativeTab::SpawnEggs,
        CreativeTab::Inventory,
        CreativeTab::Hotbar,
        CreativeTab::OpBlocks,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// Rangée d'onglets : `true` = rangée du haut (au-dessus du panneau).
    /// Haut : Building..Redstone (0-4) + Hotbar (5) + Search (6) ;
    /// bas : Tools..Spawn Eggs (0-4) + OP (5) + Inventory (6).
    pub fn top_row(self) -> bool {
        matches!(
            self,
            CreativeTab::BuildingBlocks
                | CreativeTab::ColoredBlocks
                | CreativeTab::NaturalBlocks
                | CreativeTab::FunctionalBlocks
                | CreativeTab::RedstoneBlocks
                | CreativeTab::Hotbar
                | CreativeTab::AllItems
        )
    }

    /// Colonne dans la rangée (0..6) — sprite `tabs.png` `u = colonne * 26`.
    pub fn column(self) -> usize {
        match self {
            CreativeTab::BuildingBlocks | CreativeTab::ToolsAndUtilities => 0,
            CreativeTab::ColoredBlocks | CreativeTab::Combat => 1,
            CreativeTab::NaturalBlocks | CreativeTab::FoodAndDrinks => 2,
            CreativeTab::FunctionalBlocks | CreativeTab::Ingredients => 3,
            CreativeTab::RedstoneBlocks | CreativeTab::SpawnEggs => 4,
            CreativeTab::Hotbar | CreativeTab::OpBlocks => 5,
            CreativeTab::AllItems | CreativeTab::Inventory => 6,
        }
    }

    /// Onglet aligné à **droite** (`alignedRight()`, colonnes 5 et 6 de
    /// `CreativeModeTabs.java`) : `getTabX` le décale vers le bord du panneau.
    pub fn aligned_right(self) -> bool {
        matches!(
            self,
            CreativeTab::Hotbar
                | CreativeTab::AllItems
                | CreativeTab::OpBlocks
                | CreativeTab::Inventory
        )
    }

    /// Type d'onglet Vanilla : SEARCH, HOTBAR, INVENTORY ou catégorie.
    pub fn is_search(self) -> bool {
        self == CreativeTab::AllItems
    }

    /// Clé de traduction + repli littéral (`CreativeModeTab.getDisplayName`).
    pub fn title(self) -> String {
        let (key, fallback) = match self {
            CreativeTab::BuildingBlocks => ("itemGroup.buildingBlocks", "Building Blocks"),
            CreativeTab::ColoredBlocks => ("itemGroup.coloredBlocks", "Colored Blocks"),
            CreativeTab::NaturalBlocks => ("itemGroup.natural", "Natural Blocks"),
            CreativeTab::FunctionalBlocks => ("itemGroup.functional", "Functional Blocks"),
            CreativeTab::RedstoneBlocks => ("itemGroup.redstone", "Redstone Blocks"),
            CreativeTab::ToolsAndUtilities => ("itemGroup.tools", "Tools & Utilities"),
            CreativeTab::Combat => ("itemGroup.combat", "Combat"),
            CreativeTab::FoodAndDrinks => ("itemGroup.foodAndDrink", "Food & Drinks"),
            CreativeTab::Ingredients => ("itemGroup.ingredients", "Ingredients"),
            CreativeTab::SpawnEggs => ("itemGroup.spawnEggs", "Spawn Eggs"),
            // AllItems est l'onglet **SEARCH** Vanilla (l.1099).
            CreativeTab::AllItems => ("itemGroup.search", "Search Items"),
            CreativeTab::Inventory => ("itemGroup.inventory", "Survival Inventory"),
            CreativeTab::Hotbar => ("itemGroup.hotbar", "Saved Hotbars"),
            CreativeTab::OpBlocks => ("itemGroup.op", "Operator Utilities"),
        };
        crate::ui::lang_or(key, fallback)
    }

    /// Item dont l'icône illustre l'onglet (`CreativeModeTab` : `iconItem`),
    /// ligne `icon(...)` de `CreativeModeTabs.java`.
    pub fn icon_item_name(self) -> &'static str {
        match self {
            CreativeTab::BuildingBlocks => "bricks",             // l.68
            CreativeTab::ColoredBlocks => "cyan_wool",           // l.420
            CreativeTab::NaturalBlocks => "grass_block",         // l.622
            CreativeTab::FunctionalBlocks => "oak_sign",         // l.852
            CreativeTab::RedstoneBlocks => "redstone",           // l.1031
            CreativeTab::ToolsAndUtilities => "diamond_pickaxe", // l.1113
            CreativeTab::Combat => "netherite_sword",            // l.1223
            CreativeTab::FoodAndDrinks => "golden_apple",        // l.1283
            CreativeTab::Ingredients => "iron_ingot",            // l.1334
            CreativeTab::SpawnEggs => "pig_spawn_egg",           // l.1475
            CreativeTab::AllItems => "compass",                  // l.1100
            CreativeTab::Inventory => "chest",                   // l.1581
            CreativeTab::Hotbar => "bookshelf",                  // l.1097
            CreativeTab::OpBlocks => "command_block",            // l.1555
        }
    }

    /// Icône de l'onglet (1 exemplaire) ; vide si l'item est absent du registre.
    pub fn icon_stack(self) -> ItemStack {
        match crate::minecraft_data::item_id_by_name(self.icon_item_name()) {
            Some(id) => full_stack(id as u16, 1),
            None => ItemStack::EMPTY,
        }
    }
}

/// Pile **réelle** d'un item du registre : bloc posable si un bloc homonyme
/// existe (le stack reste posable), item pur sinon. Délègue à
/// [`crate::inventory::pickup_stack`] (mêmes règles que le ramassage des drops).
pub fn creative_stack(item_id: u16, count: u8) -> ItemStack {
    let block = crate::minecraft_data::item_block_item_of(item_id).unwrap_or(BLOCK_AIR);
    crate::inventory::pickup_stack(item_id, block, count as u32)
}

/// Pile complète d'un item (taille de pile Vanilla : 64 / 16 / 1), bornée au
/// minimum à `min_count` (1 pour un clic droit ou une icône d'onglet).
pub fn full_stack(item_id: u16, min_count: u8) -> ItemStack {
    let max = crate::minecraft_data::item_max_stack(item_id);
    creative_stack(item_id, max.max(min_count))
}

// ── Classement des items (`CreativeModeTabs.java`) ───────────────────────────
//
// Table de vérité : pour chaque onglet, la liste **ordonnée** des items
// `accept`és par `CreativeModeTabs.java` (1.20.1). Un item peut figurer dans
// plusieurs sections (172 items) : `tab_matches` répond onglet par onglet.
//
// Items générés : potions (`generatePotionEffectTypes` l.1328-1330), stew
// (l.1324), livre enchanté (l.1470), corne de chèvre (l.1203), fusées
// (l.1171/1275) — insérés à leur position d'appel (l'item de base représente
// la variante NBT). `bundle` (l.1158-1160) est **omis** : sa condition
// `FeatureFlags.BUNDLE` n'est pas dans `DEFAULT_FLAGS` (`VANILLA_SET =
// {vanilla}`, FeatureFlags.java:35-39).
//
// Syntaxe d'une entrée : `nom` ou `nom:variante` (`painting:kebab`,
// `light:15`). Les peintures presets sont triées comme `PAINTING_COMPARATOR`
// (surface `width*height`, puis largeur, ordre du registre à égalité).
//
// Les items hors de tout onglet d'items (œufs boss, items techniques) ne sont
// pas dans **Search** (`getSearchTabDisplayItems` ne fait qu'agréger les
// onglets, `CreativeModeTabs.java` l.1104-1107) ; la liste exacte est vérifiée
// par le test `items_without_category_tab_are_documented`.
const TAB_DATA: &str = r#"# Listes d'items par onglet, copiées de `CreativeModeTabs.java` (1.20.1) :
# une ligne `[clé]` puis les noms registry `accept`és, dans l'ordre Java ;
# `nom:variante` pour les piles générées (peintures presets, niveaux de light).
# Les items générés (potions l.1328-1330, stew l.1324, livre enchanté
# l.1470, corne l.1203, fusée l.1171/1275) sont insérés à leur position
# d'appel ; `bundle` est omis (condition FeatureFlags l.1158, VANILLA_SET
# = {vanilla} seulement, FeatureFlags.java:38).
# building_blocks — CreativeModeTabs.java:67-418 (348 items)
[building_blocks]
oak_log oak_wood stripped_oak_log stripped_oak_wood oak_planks oak_stairs oak_slab oak_fence
oak_fence_gate oak_door oak_trapdoor oak_pressure_plate oak_button spruce_log spruce_wood
stripped_spruce_log stripped_spruce_wood spruce_planks spruce_stairs spruce_slab spruce_fence
spruce_fence_gate spruce_door spruce_trapdoor spruce_pressure_plate spruce_button birch_log
birch_wood stripped_birch_log stripped_birch_wood birch_planks birch_stairs birch_slab
birch_fence birch_fence_gate birch_door birch_trapdoor birch_pressure_plate birch_button
jungle_log jungle_wood stripped_jungle_log stripped_jungle_wood jungle_planks jungle_stairs
jungle_slab jungle_fence jungle_fence_gate jungle_door jungle_trapdoor jungle_pressure_plate
jungle_button acacia_log acacia_wood stripped_acacia_log stripped_acacia_wood acacia_planks
acacia_stairs acacia_slab acacia_fence acacia_fence_gate acacia_door acacia_trapdoor
acacia_pressure_plate acacia_button dark_oak_log dark_oak_wood stripped_dark_oak_log
stripped_dark_oak_wood dark_oak_planks dark_oak_stairs dark_oak_slab dark_oak_fence
dark_oak_fence_gate dark_oak_door dark_oak_trapdoor dark_oak_pressure_plate dark_oak_button
mangrove_log mangrove_wood stripped_mangrove_log stripped_mangrove_wood mangrove_planks
mangrove_stairs mangrove_slab mangrove_fence mangrove_fence_gate mangrove_door mangrove_trapdoor
mangrove_pressure_plate mangrove_button cherry_log cherry_wood stripped_cherry_log
stripped_cherry_wood cherry_planks cherry_stairs cherry_slab cherry_fence cherry_fence_gate
cherry_door cherry_trapdoor cherry_pressure_plate cherry_button bamboo_block
stripped_bamboo_block bamboo_planks bamboo_mosaic bamboo_stairs bamboo_mosaic_stairs bamboo_slab
bamboo_mosaic_slab bamboo_fence bamboo_fence_gate bamboo_door bamboo_trapdoor
bamboo_pressure_plate bamboo_button crimson_stem crimson_hyphae stripped_crimson_stem
stripped_crimson_hyphae crimson_planks crimson_stairs crimson_slab crimson_fence
crimson_fence_gate crimson_door crimson_trapdoor crimson_pressure_plate crimson_button
warped_stem warped_hyphae stripped_warped_stem stripped_warped_hyphae warped_planks
warped_stairs warped_slab warped_fence warped_fence_gate warped_door warped_trapdoor
warped_pressure_plate warped_button stone stone_stairs stone_slab stone_pressure_plate
stone_button cobblestone cobblestone_stairs cobblestone_slab cobblestone_wall mossy_cobblestone
mossy_cobblestone_stairs mossy_cobblestone_slab mossy_cobblestone_wall smooth_stone
smooth_stone_slab stone_bricks cracked_stone_bricks stone_brick_stairs stone_brick_slab
stone_brick_wall chiseled_stone_bricks mossy_stone_bricks mossy_stone_brick_stairs
mossy_stone_brick_slab mossy_stone_brick_wall granite granite_stairs granite_slab granite_wall
polished_granite polished_granite_stairs polished_granite_slab diorite diorite_stairs
diorite_slab diorite_wall polished_diorite polished_diorite_stairs polished_diorite_slab
andesite andesite_stairs andesite_slab andesite_wall polished_andesite polished_andesite_stairs
polished_andesite_slab deepslate cobbled_deepslate cobbled_deepslate_stairs
cobbled_deepslate_slab cobbled_deepslate_wall chiseled_deepslate polished_deepslate
polished_deepslate_stairs polished_deepslate_slab polished_deepslate_wall deepslate_bricks
cracked_deepslate_bricks deepslate_brick_stairs deepslate_brick_slab deepslate_brick_wall
deepslate_tiles cracked_deepslate_tiles deepslate_tile_stairs deepslate_tile_slab
deepslate_tile_wall reinforced_deepslate bricks brick_stairs brick_slab brick_wall packed_mud
mud_bricks mud_brick_stairs mud_brick_slab mud_brick_wall sandstone sandstone_stairs
sandstone_slab sandstone_wall chiseled_sandstone smooth_sandstone smooth_sandstone_stairs
smooth_sandstone_slab cut_sandstone cut_sandstone_slab red_sandstone red_sandstone_stairs
red_sandstone_slab red_sandstone_wall chiseled_red_sandstone smooth_red_sandstone
smooth_red_sandstone_stairs smooth_red_sandstone_slab cut_red_sandstone cut_red_sandstone_slab
sea_lantern prismarine prismarine_stairs prismarine_slab prismarine_wall prismarine_bricks
prismarine_brick_stairs prismarine_brick_slab dark_prismarine dark_prismarine_stairs
dark_prismarine_slab netherrack nether_bricks cracked_nether_bricks nether_brick_stairs
nether_brick_slab nether_brick_wall nether_brick_fence chiseled_nether_bricks red_nether_bricks
red_nether_brick_stairs red_nether_brick_slab red_nether_brick_wall basalt smooth_basalt
polished_basalt blackstone gilded_blackstone blackstone_stairs blackstone_slab blackstone_wall
chiseled_polished_blackstone polished_blackstone polished_blackstone_stairs
polished_blackstone_slab polished_blackstone_wall polished_blackstone_pressure_plate
polished_blackstone_button polished_blackstone_bricks cracked_polished_blackstone_bricks
polished_blackstone_brick_stairs polished_blackstone_brick_slab polished_blackstone_brick_wall
end_stone end_stone_bricks end_stone_brick_stairs end_stone_brick_slab end_stone_brick_wall
purpur_block purpur_pillar purpur_stairs purpur_slab coal_block iron_block iron_bars iron_door
iron_trapdoor heavy_weighted_pressure_plate chain gold_block light_weighted_pressure_plate
redstone_block emerald_block lapis_block diamond_block netherite_block quartz_block
quartz_stairs quartz_slab chiseled_quartz_block quartz_bricks quartz_pillar smooth_quartz
smooth_quartz_stairs smooth_quartz_slab amethyst_block copper_block cut_copper cut_copper_stairs
cut_copper_slab exposed_copper exposed_cut_copper exposed_cut_copper_stairs
exposed_cut_copper_slab weathered_copper weathered_cut_copper weathered_cut_copper_stairs
weathered_cut_copper_slab oxidized_copper oxidized_cut_copper oxidized_cut_copper_stairs
oxidized_cut_copper_slab waxed_copper_block waxed_cut_copper waxed_cut_copper_stairs
waxed_cut_copper_slab waxed_exposed_copper waxed_exposed_cut_copper
waxed_exposed_cut_copper_stairs waxed_exposed_cut_copper_slab waxed_weathered_copper
waxed_weathered_cut_copper waxed_weathered_cut_copper_stairs waxed_weathered_cut_copper_slab
waxed_oxidized_copper waxed_oxidized_cut_copper waxed_oxidized_cut_copper_stairs
waxed_oxidized_cut_copper_slab

# colored_blocks — l.419-620 (198 items)
[colored_blocks]
white_wool light_gray_wool gray_wool black_wool brown_wool red_wool orange_wool yellow_wool
lime_wool green_wool cyan_wool light_blue_wool blue_wool purple_wool magenta_wool pink_wool
white_carpet light_gray_carpet gray_carpet black_carpet brown_carpet red_carpet orange_carpet
yellow_carpet lime_carpet green_carpet cyan_carpet light_blue_carpet blue_carpet purple_carpet
magenta_carpet pink_carpet terracotta white_terracotta light_gray_terracotta gray_terracotta
black_terracotta brown_terracotta red_terracotta orange_terracotta yellow_terracotta
lime_terracotta green_terracotta cyan_terracotta light_blue_terracotta blue_terracotta
purple_terracotta magenta_terracotta pink_terracotta white_concrete light_gray_concrete
gray_concrete black_concrete brown_concrete red_concrete orange_concrete yellow_concrete
lime_concrete green_concrete cyan_concrete light_blue_concrete blue_concrete purple_concrete
magenta_concrete pink_concrete white_concrete_powder light_gray_concrete_powder
gray_concrete_powder black_concrete_powder brown_concrete_powder red_concrete_powder
orange_concrete_powder yellow_concrete_powder lime_concrete_powder green_concrete_powder
cyan_concrete_powder light_blue_concrete_powder blue_concrete_powder purple_concrete_powder
magenta_concrete_powder pink_concrete_powder white_glazed_terracotta
light_gray_glazed_terracotta gray_glazed_terracotta black_glazed_terracotta
brown_glazed_terracotta red_glazed_terracotta orange_glazed_terracotta yellow_glazed_terracotta
lime_glazed_terracotta green_glazed_terracotta cyan_glazed_terracotta
light_blue_glazed_terracotta blue_glazed_terracotta purple_glazed_terracotta
magenta_glazed_terracotta pink_glazed_terracotta glass tinted_glass white_stained_glass
light_gray_stained_glass gray_stained_glass black_stained_glass brown_stained_glass
red_stained_glass orange_stained_glass yellow_stained_glass lime_stained_glass
green_stained_glass cyan_stained_glass light_blue_stained_glass blue_stained_glass
purple_stained_glass magenta_stained_glass pink_stained_glass glass_pane
white_stained_glass_pane light_gray_stained_glass_pane gray_stained_glass_pane
black_stained_glass_pane brown_stained_glass_pane red_stained_glass_pane
orange_stained_glass_pane yellow_stained_glass_pane lime_stained_glass_pane
green_stained_glass_pane cyan_stained_glass_pane light_blue_stained_glass_pane
blue_stained_glass_pane purple_stained_glass_pane magenta_stained_glass_pane
pink_stained_glass_pane shulker_box white_shulker_box light_gray_shulker_box gray_shulker_box
black_shulker_box brown_shulker_box red_shulker_box orange_shulker_box yellow_shulker_box
lime_shulker_box green_shulker_box cyan_shulker_box light_blue_shulker_box blue_shulker_box
purple_shulker_box magenta_shulker_box pink_shulker_box white_bed light_gray_bed gray_bed
black_bed brown_bed red_bed orange_bed yellow_bed lime_bed green_bed cyan_bed light_blue_bed
blue_bed purple_bed magenta_bed pink_bed candle white_candle light_gray_candle gray_candle
black_candle brown_candle red_candle orange_candle yellow_candle lime_candle green_candle
cyan_candle light_blue_candle blue_candle purple_candle magenta_candle pink_candle white_banner
light_gray_banner gray_banner black_banner brown_banner red_banner orange_banner yellow_banner
lime_banner green_banner cyan_banner light_blue_banner blue_banner purple_banner magenta_banner
pink_banner

# natural_blocks — l.621-850 (226 items)
[natural_blocks]
grass_block podzol mycelium dirt_path dirt coarse_dirt rooted_dirt farmland mud clay gravel sand
sandstone red_sand red_sandstone ice packed_ice blue_ice snow_block snow moss_block moss_carpet
stone deepslate granite diorite andesite calcite tuff dripstone_block pointed_dripstone
prismarine magma_block obsidian crying_obsidian netherrack crimson_nylium warped_nylium
soul_sand soul_soil bone_block blackstone basalt smooth_basalt end_stone coal_ore
deepslate_coal_ore iron_ore deepslate_iron_ore copper_ore deepslate_copper_ore gold_ore
deepslate_gold_ore redstone_ore deepslate_redstone_ore emerald_ore deepslate_emerald_ore
lapis_ore deepslate_lapis_ore diamond_ore deepslate_diamond_ore nether_gold_ore
nether_quartz_ore ancient_debris raw_iron_block raw_copper_block raw_gold_block glowstone
amethyst_block budding_amethyst small_amethyst_bud medium_amethyst_bud large_amethyst_bud
amethyst_cluster oak_log spruce_log birch_log jungle_log acacia_log dark_oak_log mangrove_log
mangrove_roots muddy_mangrove_roots cherry_log mushroom_stem crimson_stem warped_stem oak_leaves
spruce_leaves birch_leaves jungle_leaves acacia_leaves dark_oak_leaves mangrove_leaves
cherry_leaves azalea_leaves flowering_azalea_leaves brown_mushroom_block red_mushroom_block
nether_wart_block warped_wart_block shroomlight oak_sapling spruce_sapling birch_sapling
jungle_sapling acacia_sapling dark_oak_sapling mangrove_propagule cherry_sapling azalea
flowering_azalea brown_mushroom red_mushroom crimson_fungus warped_fungus grass fern dead_bush
dandelion poppy blue_orchid allium azure_bluet red_tulip orange_tulip white_tulip pink_tulip
oxeye_daisy cornflower lily_of_the_valley torchflower wither_rose pink_petals spore_blossom
bamboo sugar_cane cactus crimson_roots warped_roots nether_sprouts weeping_vines twisting_vines
vine tall_grass large_fern sunflower lilac rose_bush peony pitcher_plant big_dripleaf
small_dripleaf chorus_plant chorus_flower glow_lichen hanging_roots frogspawn turtle_egg
sniffer_egg wheat_seeds cocoa_beans pumpkin_seeds melon_seeds beetroot_seeds torchflower_seeds
pitcher_pod glow_berries sweet_berries nether_wart lily_pad seagrass sea_pickle kelp
dried_kelp_block tube_coral_block brain_coral_block bubble_coral_block fire_coral_block
horn_coral_block dead_tube_coral_block dead_brain_coral_block dead_bubble_coral_block
dead_fire_coral_block dead_horn_coral_block tube_coral brain_coral bubble_coral fire_coral
horn_coral dead_tube_coral dead_brain_coral dead_bubble_coral dead_fire_coral dead_horn_coral
tube_coral_fan brain_coral_fan bubble_coral_fan fire_coral_fan horn_coral_fan
dead_tube_coral_fan dead_brain_coral_fan dead_bubble_coral_fan dead_fire_coral_fan
dead_horn_coral_fan sponge wet_sponge melon pumpkin carved_pumpkin jack_o_lantern hay_block
bee_nest honeycomb_block slime_block honey_block ochre_froglight verdant_froglight
pearlescent_froglight sculk sculk_vein sculk_catalyst sculk_shrieker sculk_sensor cobweb bedrock

# functional_blocks — l.851-1029 (169 accept + 26 peintures presets = 195 piles)
[functional_blocks]
torch soul_torch redstone_torch lantern soul_lantern chain end_rod sea_lantern redstone_lamp
glowstone shroomlight ochre_froglight verdant_froglight pearlescent_froglight crying_obsidian
glow_lichen magma_block crafting_table stonecutter cartography_table fletching_table
smithing_table grindstone loom furnace smoker blast_furnace campfire soul_campfire anvil
chipped_anvil damaged_anvil composter note_block jukebox enchanting_table end_crystal
brewing_stand cauldron bell beacon conduit lodestone ladder scaffolding bee_nest beehive
suspicious_sand suspicious_gravel lightning_rod flower_pot decorated_pot armor_stand item_frame
glow_item_frame painting painting:kebab painting:aztec painting:alban painting:aztec2
painting:bomb painting:plant painting:wasteland painting:wanderer painting:graham painting:pool
painting:courbet painting:sea painting:sunset painting:creebet painting:match painting:bust
painting:stage painting:void painting:skull_and_roses painting:wither painting:fighters
painting:skeleton painting:donkey_kong painting:pointer painting:pigscene painting:burning_skull
bookshelf chiseled_bookshelf lectern tinted_glass oak_sign
oak_hanging_sign spruce_sign spruce_hanging_sign birch_sign birch_hanging_sign jungle_sign
jungle_hanging_sign acacia_sign acacia_hanging_sign dark_oak_sign dark_oak_hanging_sign
mangrove_sign mangrove_hanging_sign cherry_sign cherry_hanging_sign bamboo_sign
bamboo_hanging_sign crimson_sign crimson_hanging_sign warped_sign warped_hanging_sign chest
barrel ender_chest shulker_box white_shulker_box light_gray_shulker_box gray_shulker_box
black_shulker_box brown_shulker_box red_shulker_box orange_shulker_box yellow_shulker_box
lime_shulker_box green_shulker_box cyan_shulker_box light_blue_shulker_box blue_shulker_box
purple_shulker_box magenta_shulker_box pink_shulker_box respawn_anchor white_bed light_gray_bed
gray_bed black_bed brown_bed red_bed orange_bed yellow_bed lime_bed green_bed cyan_bed
light_blue_bed blue_bed purple_bed magenta_bed pink_bed candle white_candle light_gray_candle
gray_candle black_candle brown_candle red_candle orange_candle yellow_candle lime_candle
green_candle cyan_candle light_blue_candle blue_candle purple_candle magenta_candle pink_candle
white_banner light_gray_banner gray_banner black_banner brown_banner red_banner orange_banner
yellow_banner lime_banner green_banner cyan_banner light_blue_banner blue_banner purple_banner
magenta_banner pink_banner skeleton_skull wither_skeleton_skull player_head zombie_head
creeper_head piglin_head dragon_head dragon_egg end_portal_frame ender_eye infested_stone
infested_cobblestone infested_stone_bricks infested_mossy_stone_bricks
infested_cracked_stone_bricks infested_chiseled_stone_bricks infested_deepslate

# redstone_blocks — l.1030-1095 (62 items)
[redstone_blocks]
redstone redstone_torch redstone_block repeater comparator target lever oak_button stone_button
oak_pressure_plate stone_pressure_plate light_weighted_pressure_plate
heavy_weighted_pressure_plate sculk_sensor calibrated_sculk_sensor sculk_shrieker amethyst_block
white_wool tripwire_hook string lectern daylight_detector lightning_rod piston sticky_piston
slime_block honey_block dispenser dropper hopper chest barrel chiseled_bookshelf furnace
trapped_chest jukebox observer note_block composter cauldron rail powered_rail detector_rail
activator_rail minecart hopper_minecart chest_minecart furnace_minecart tnt_minecart
oak_chest_boat bamboo_chest_raft oak_door iron_door oak_fence_gate oak_trapdoor iron_trapdoor
tnt redstone_lamp bell big_dripleaf armor_stand redstone_ore

# tools_and_utilities — l.1112-1221 (100 items)
[tools_and_utilities]
wooden_shovel wooden_pickaxe wooden_axe wooden_hoe stone_shovel stone_pickaxe stone_axe
stone_hoe iron_shovel iron_pickaxe iron_axe iron_hoe golden_shovel golden_pickaxe golden_axe
golden_hoe diamond_shovel diamond_pickaxe diamond_axe diamond_hoe netherite_shovel
netherite_pickaxe netherite_axe netherite_hoe bucket water_bucket cod_bucket salmon_bucket
tropical_fish_bucket pufferfish_bucket axolotl_bucket tadpole_bucket lava_bucket
powder_snow_bucket milk_bucket fishing_rod flint_and_steel fire_charge bone_meal shears brush
name_tag lead compass recovery_compass clock spyglass map writable_book ender_pearl ender_eye
elytra firework_rocket saddle carrot_on_a_stick warped_fungus_on_a_stick oak_boat oak_chest_boat
spruce_boat spruce_chest_boat birch_boat birch_chest_boat jungle_boat jungle_chest_boat
acacia_boat acacia_chest_boat dark_oak_boat dark_oak_chest_boat mangrove_boat
mangrove_chest_boat cherry_boat cherry_chest_boat bamboo_raft bamboo_chest_raft rail
powered_rail detector_rail activator_rail minecart hopper_minecart chest_minecart
furnace_minecart tnt_minecart goat_horn music_disc_13 music_disc_cat music_disc_blocks
music_disc_chirp music_disc_far music_disc_mall music_disc_mellohi music_disc_stal
music_disc_strad music_disc_ward music_disc_11 music_disc_wait music_disc_otherside music_disc_5
music_disc_pigstep music_disc_relic

# combat — l.1222-1281 (54 items)
[combat]
wooden_sword stone_sword iron_sword golden_sword diamond_sword netherite_sword wooden_axe
stone_axe iron_axe golden_axe diamond_axe netherite_axe trident shield leather_helmet
leather_chestplate leather_leggings leather_boots chainmail_helmet chainmail_chestplate
chainmail_leggings chainmail_boots iron_helmet iron_chestplate iron_leggings iron_boots
golden_helmet golden_chestplate golden_leggings golden_boots diamond_helmet diamond_chestplate
diamond_leggings diamond_boots netherite_helmet netherite_chestplate netherite_leggings
netherite_boots turtle_helmet leather_horse_armor iron_horse_armor golden_horse_armor
diamond_horse_armor totem_of_undying tnt end_crystal snowball egg bow crossbow firework_rocket
arrow spectral_arrow tipped_arrow

# food_and_drinks — l.1282-1332 (45 items)
[food_and_drinks]
apple golden_apple enchanted_golden_apple melon_slice sweet_berries glow_berries chorus_fruit
carrot golden_carrot potato baked_potato poisonous_potato beetroot dried_kelp beef cooked_beef
porkchop cooked_porkchop mutton cooked_mutton chicken cooked_chicken rabbit cooked_rabbit cod
cooked_cod salmon cooked_salmon tropical_fish pufferfish bread cookie cake pumpkin_pie
rotten_flesh spider_eye mushroom_stew beetroot_soup rabbit_stew suspicious_stew milk_bucket
honey_bottle potion splash_potion lingering_potion

# ingredients — l.1333-1473 (133 items)
[ingredients]
coal charcoal raw_iron raw_copper raw_gold emerald lapis_lazuli diamond ancient_debris quartz
amethyst_shard iron_nugget gold_nugget iron_ingot copper_ingot gold_ingot netherite_scrap
netherite_ingot stick flint wheat bone bone_meal string feather snowball egg leather rabbit_hide
honeycomb ink_sac glow_ink_sac scute slime_ball clay_ball prismarine_shard prismarine_crystals
nautilus_shell heart_of_the_sea fire_charge blaze_rod nether_star ender_pearl ender_eye
shulker_shell popped_chorus_fruit echo_shard disc_fragment_5 white_dye light_gray_dye gray_dye
black_dye brown_dye red_dye orange_dye yellow_dye lime_dye green_dye cyan_dye light_blue_dye
blue_dye purple_dye magenta_dye pink_dye bowl brick nether_brick paper book firework_star
glass_bottle nether_wart redstone glowstone_dust gunpowder dragon_breath fermented_spider_eye
blaze_powder sugar rabbit_foot glistering_melon_slice spider_eye pufferfish magma_cream
golden_carrot ghast_tear turtle_helmet phantom_membrane flower_banner_pattern
creeper_banner_pattern skull_banner_pattern mojang_banner_pattern globe_banner_pattern
piglin_banner_pattern angler_pottery_sherd archer_pottery_sherd arms_up_pottery_sherd
blade_pottery_sherd brewer_pottery_sherd burn_pottery_sherd danger_pottery_sherd
explorer_pottery_sherd friend_pottery_sherd heart_pottery_sherd heartbreak_pottery_sherd
howl_pottery_sherd miner_pottery_sherd mourner_pottery_sherd plenty_pottery_sherd
prize_pottery_sherd sheaf_pottery_sherd shelter_pottery_sherd skull_pottery_sherd
snort_pottery_sherd netherite_upgrade_smithing_template sentry_armor_trim_smithing_template
vex_armor_trim_smithing_template wild_armor_trim_smithing_template
coast_armor_trim_smithing_template dune_armor_trim_smithing_template
wayfinder_armor_trim_smithing_template raiser_armor_trim_smithing_template
shaper_armor_trim_smithing_template host_armor_trim_smithing_template
ward_armor_trim_smithing_template silence_armor_trim_smithing_template
tide_armor_trim_smithing_template snout_armor_trim_smithing_template
rib_armor_trim_smithing_template eye_armor_trim_smithing_template
spire_armor_trim_smithing_template experience_bottle enchanted_book

# spawn_eggs — l.1474-1553 (76 items)
[spawn_eggs]
spawner allay_spawn_egg axolotl_spawn_egg bat_spawn_egg bee_spawn_egg blaze_spawn_egg
camel_spawn_egg cat_spawn_egg cave_spider_spawn_egg chicken_spawn_egg cod_spawn_egg
cow_spawn_egg creeper_spawn_egg dolphin_spawn_egg donkey_spawn_egg drowned_spawn_egg
elder_guardian_spawn_egg enderman_spawn_egg endermite_spawn_egg evoker_spawn_egg fox_spawn_egg
frog_spawn_egg ghast_spawn_egg glow_squid_spawn_egg goat_spawn_egg guardian_spawn_egg
hoglin_spawn_egg horse_spawn_egg husk_spawn_egg iron_golem_spawn_egg llama_spawn_egg
magma_cube_spawn_egg mooshroom_spawn_egg mule_spawn_egg ocelot_spawn_egg panda_spawn_egg
parrot_spawn_egg phantom_spawn_egg pig_spawn_egg piglin_spawn_egg piglin_brute_spawn_egg
pillager_spawn_egg polar_bear_spawn_egg pufferfish_spawn_egg rabbit_spawn_egg ravager_spawn_egg
salmon_spawn_egg sheep_spawn_egg shulker_spawn_egg silverfish_spawn_egg skeleton_spawn_egg
skeleton_horse_spawn_egg slime_spawn_egg sniffer_spawn_egg snow_golem_spawn_egg spider_spawn_egg
squid_spawn_egg stray_spawn_egg strider_spawn_egg tadpole_spawn_egg trader_llama_spawn_egg
tropical_fish_spawn_egg turtle_spawn_egg vex_spawn_egg villager_spawn_egg vindicator_spawn_egg
wandering_trader_spawn_egg warden_spawn_egg witch_spawn_egg wither_skeleton_spawn_egg
wolf_spawn_egg zoglin_spawn_egg zombie_spawn_egg zombie_horse_spawn_egg
zombie_villager_spawn_egg zombified_piglin_spawn_egg

# op_blocks — l.1554-1579 : 9 items opérateur + 16 niveaux de `light`
# (`for (int i = 15; i >= 0; --i)`) + 4 peintures hors `PLACEABLE`.
[op_blocks]
command_block chain_command_block repeating_command_block command_block_minecart jigsaw
structure_block structure_void barrier debug_stick
light:15 light:14 light:13 light:12 light:11 light:10 light:9 light:8
light:7 light:6 light:5 light:4 light:3 light:2 light:1 light:0
painting:earth painting:wind painting:water painting:fire
"#;

/// Variante portée par une pile générée d'un onglet :
///   · `Painting(nom)` : `EntityTag.variant = minecraft:<nom>`
///     (`CreativeModeTabs.generatePresetPaintings` → `Painting.storeVariant`) ;
///   · `Light(niveau)` : `BlockStateTag.level = "<niveau>"` (`LightBlock.
///     setLightOnStack`, absent du tag quand le niveau vaut 15).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CreativeVariant {
    Painting(&'static str),
    Light(u8),
}

impl CreativeVariant {
    /// Nom court de la variante de peinture (`kebab`, `donkey_kong`…).
    pub fn painting(self) -> Option<&'static str> {
        match self {
            CreativeVariant::Painting(name) => Some(name),
            _ => None,
        }
    }

    /// Niveau de lumière 0..15.
    pub fn light_level(self) -> Option<u8> {
        match self {
            CreativeVariant::Light(level) => Some(level),
            _ => None,
        }
    }

    /// `ItemMeta` porté par la pile prélevée pour cette variante :
    /// `Painting` → `EntityTag.variant` (`painting_variant`) ; `Light` →
    /// `BlockStateTag.level` (`block_state_level`, omis pour le niveau 15
    /// comme `LightBlock.setLightOnStack`).
    pub fn item_meta(self) -> Option<crate::minecraft_data::ItemMeta> {
        match self {
            CreativeVariant::Painting(name) => Some(crate::minecraft_data::ItemMeta {
                painting_variant: Some(name.to_string()),
                ..Default::default()
            }),
            CreativeVariant::Light(level) if level < 15 => {
                Some(crate::minecraft_data::ItemMeta {
                    block_state_level: Some(level),
                    ..Default::default()
                })
            }
            CreativeVariant::Light(_) => None,
        }
    }
}

/// Entrée ordonnée d'un onglet : nom registry + variante éventuelle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct TabEntry {
    name: &'static str,
    variant: Option<CreativeVariant>,
}

impl TabEntry {
    fn parse(token: &'static str) -> Self {
        match token.split_once(':') {
            Some(("painting", variant)) => Self {
                name: "painting",
                variant: Some(CreativeVariant::Painting(variant)),
            },
            Some(("light", level)) => Self {
                name: "light",
                variant: level.parse::<u8>().ok().map(CreativeVariant::Light),
            },
            _ => Self {
                name: token,
                variant: None,
            },
        }
    }
}

/// Clé de section `TAB_DATA` → onglet.
fn section_tab(key: &str) -> Option<CreativeTab> {
    match key {
        "building_blocks" => Some(CreativeTab::BuildingBlocks),
        "colored_blocks" => Some(CreativeTab::ColoredBlocks),
        "natural_blocks" => Some(CreativeTab::NaturalBlocks),
        "functional_blocks" => Some(CreativeTab::FunctionalBlocks),
        "redstone_blocks" => Some(CreativeTab::RedstoneBlocks),
        "tools_and_utilities" => Some(CreativeTab::ToolsAndUtilities),
        "combat" => Some(CreativeTab::Combat),
        "food_and_drinks" => Some(CreativeTab::FoodAndDrinks),
        "ingredients" => Some(CreativeTab::Ingredients),
        "spawn_eggs" => Some(CreativeTab::SpawnEggs),
        "op_blocks" => Some(CreativeTab::OpBlocks),
        _ => None,
    }
}

/// Table parsée de [`TAB_DATA`] (construite une fois).
struct TabData {
    /// Listes ordonnées par onglet (index = [`CreativeTab::index`]). Une même
    /// base (`painting`, `light`) peut apparaître plusieurs fois avec des
    /// variantes différentes (piles distinctes en Vanilla).
    lists: [Vec<TabEntry>; CREATIVE_TAB_COUNT],
    /// Agrégat ordonné des `getSearchTabDisplayItems()` de tous les onglets
    /// hors Search (`CreativeModeTabs.java` l.1099-1111), dédoublonné par
    /// item+tag (`ItemStackLinkedSet.createTypeAndTagSet`).
    search: Vec<TabEntry>,
    /// Nom registry → masque des onglets (`1 << index`).
    masks: HashMap<&'static str, u32>,
}

static TAB_DATA_PARSED: OnceLock<TabData> = OnceLock::new();

fn tab_data() -> &'static TabData {
    TAB_DATA_PARSED.get_or_init(|| {
        let mut lists: [Vec<TabEntry>; CREATIVE_TAB_COUNT] =
            std::array::from_fn(|_| Vec::new());
        let mut masks: HashMap<&'static str, u32> = HashMap::new();
        let mut current: Option<usize> = None;
        for raw in TAB_DATA.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(key) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = section_tab(key).map(CreativeTab::index);
                continue;
            }
            let Some(index) = current else { continue };
            for token in line.split_whitespace() {
                let entry = TabEntry::parse(token);
                if lists[index].contains(&entry) {
                    continue; // dédoublonnage (entrées Java sans doublon)
                }
                lists[index].push(entry);
                *masks.entry(entry.name).or_insert(0) |= 1 << index;
            }
        }
        let mut search: Vec<TabEntry> = Vec::new();
        for tab in CreativeTab::ALL {
            if tab.is_search() {
                continue;
            }
            for &entry in &lists[tab.index()] {
                if !search.contains(&entry) {
                    search.push(entry);
                }
            }
        }
        TabData {
            lists,
            search,
            masks,
        }
    })
}

/// Piles acceptées par l'onglet, dans l'ordre Java (`accept(...)`).
fn tab_entries(tab: CreativeTab) -> &'static [TabEntry] {
    &tab_data().lists[tab.index()]
}

/// L'item appartient-il à l'onglet ? (`AllItems` = agrégat des onglets,
/// items hors onglet exclus ; `Inventory` n'a pas de grille d'items.) Un item
/// peut répondre `true` pour plusieurs onglets, comme en Vanilla (173 items
/// dont `painting`, présent en Functional via ses variantes placeables et en
/// OP via ses variantes hors `PLACEABLE`).
pub fn tab_matches(tab: CreativeTab, item_id: u16) -> bool {
    let Some(name) = crate::minecraft_data::item_registry_name(item_id) else {
        return false;
    };
    match tab {
        CreativeTab::AllItems => tab_data().search.iter().any(|e| e.name == name),
        CreativeTab::Inventory => false,
        _ => tab_data()
            .masks
            .get(name)
            .map_or(false, |m| m & (1 << tab.index()) != 0),
    }
}

// ── Œufs d'apparition ────────────────────────────────────────────────────────

/// Teintes des œufs d'apparition : (nom registry, couleur de fond, reflet).
/// Copiées de `new SpawnEggItem(EntityType.X, fond, reflet, …)` (Items.java
/// l.988-1064, 77 œufs) ; consommées par `SpawnEggItem.getColor(0|1)`
/// (SpawnEggItem.java:126-128). `SpawnEggItem` **a** donc bien des couleurs par
/// mob en 1.20.1 (pas de table dans `EntityType`) ; la texture unique
/// `item/spawn_egg.png` (résolue par `minecraft_data`, items.rs:110-112) est
/// teintée de ces couleurs. Le rendu d'items (`render/item_atlas.rs`) ne
/// compose pas encore la teinte : la texture est utilisée telle quelle.
const SPAWN_EGG_COLORS: [(&str, u32, u32); 77] = [
    ("allay_spawn_egg", 56063, 44543),                 // Items.java:988
    ("axolotl_spawn_egg", 16499171, 10890612),         // Items.java:989
    ("bat_spawn_egg", 4996656, 986895),                // Items.java:990
    ("bee_spawn_egg", 15582019, 4400155),              // Items.java:991
    ("blaze_spawn_egg", 16167425, 16775294),           // Items.java:992
    ("cat_spawn_egg", 15714446, 9794134),              // Items.java:993
    ("camel_spawn_egg", 16565097, 13341495),           // Items.java:994
    ("cave_spider_spawn_egg", 803406, 11013646),       // Items.java:995
    ("chicken_spawn_egg", 10592673, 16711680),         // Items.java:996
    ("cod_spawn_egg", 12691306, 15058059),             // Items.java:997
    ("cow_spawn_egg", 4470310, 10592673),              // Items.java:998
    ("creeper_spawn_egg", 894731, 0),                  // Items.java:999
    ("dolphin_spawn_egg", 2243405, 16382457),          // Items.java:1000
    ("donkey_spawn_egg", 5457209, 8811878),            // Items.java:1001
    ("drowned_spawn_egg", 9433559, 7969893),           // Items.java:1002
    ("elder_guardian_spawn_egg", 13552826, 7632531),   // Items.java:1003
    ("ender_dragon_spawn_egg", 1842204, 14711290),     // Items.java:1004 (hors onglet)
    ("enderman_spawn_egg", 1447446, 0),                // Items.java:1005
    ("endermite_spawn_egg", 1447446, 7237230),         // Items.java:1006
    ("evoker_spawn_egg", 9804699, 1973274),            // Items.java:1007
    ("fox_spawn_egg", 14005919, 13396256),             // Items.java:1008
    ("frog_spawn_egg", 13661252, 16762748),            // Items.java:1009
    ("ghast_spawn_egg", 16382457, 12369084),           // Items.java:1010
    ("glow_squid_spawn_egg", 611926, 8778172),         // Items.java:1011
    ("goat_spawn_egg", 10851452, 5589310),             // Items.java:1012
    ("guardian_spawn_egg", 5931634, 15826224),         // Items.java:1013
    ("hoglin_spawn_egg", 13004373, 6251620),           // Items.java:1014
    ("horse_spawn_egg", 12623485, 15656192),           // Items.java:1015
    ("husk_spawn_egg", 7958625, 15125652),             // Items.java:1016
    ("iron_golem_spawn_egg", 14405058, 7643954),       // Items.java:1017
    ("llama_spawn_egg", 12623485, 10051392),           // Items.java:1018
    ("magma_cube_spawn_egg", 3407872, 16579584),       // Items.java:1019
    ("mooshroom_spawn_egg", 10489616, 12040119),       // Items.java:1020
    ("mule_spawn_egg", 1769984, 5321501),              // Items.java:1021
    ("ocelot_spawn_egg", 15720061, 5653556),           // Items.java:1022
    ("panda_spawn_egg", 15198183, 1776418),            // Items.java:1023
    ("parrot_spawn_egg", 894731, 16711680),            // Items.java:1024
    ("phantom_spawn_egg", 4411786, 8978176),           // Items.java:1025
    ("pig_spawn_egg", 15771042, 14377823),             // Items.java:1026
    ("piglin_spawn_egg", 10051392, 16380836),          // Items.java:1027
    ("piglin_brute_spawn_egg", 5843472, 16380836),     // Items.java:1028
    ("pillager_spawn_egg", 5451574, 9804699),          // Items.java:1029
    ("polar_bear_spawn_egg", 15658718, 14014157),      // Items.java:1030
    ("pufferfish_spawn_egg", 16167425, 3654642),       // Items.java:1031
    ("rabbit_spawn_egg", 10051392, 7555121),           // Items.java:1032
    ("ravager_spawn_egg", 7697520, 5984329),           // Items.java:1033
    ("salmon_spawn_egg", 10489616, 951412),            // Items.java:1034
    ("sheep_spawn_egg", 15198183, 16758197),           // Items.java:1035
    ("shulker_spawn_egg", 9725844, 5060690),           // Items.java:1036
    ("silverfish_spawn_egg", 7237230, 3158064),        // Items.java:1037
    ("skeleton_spawn_egg", 12698049, 4802889),         // Items.java:1038
    ("skeleton_horse_spawn_egg", 6842447, 15066584),   // Items.java:1039
    ("slime_spawn_egg", 5349438, 8306542),             // Items.java:1040
    ("sniffer_spawn_egg", 8855049, 2468720),           // Items.java:1041
    ("snow_golem_spawn_egg", 14283506, 8496292),       // Items.java:1042
    ("spider_spawn_egg", 3419431, 11013646),           // Items.java:1043
    ("squid_spawn_egg", 2243405, 7375001),             // Items.java:1044
    ("stray_spawn_egg", 6387319, 14543594),            // Items.java:1045
    ("strider_spawn_egg", 10236982, 5065037),          // Items.java:1046
    ("tadpole_spawn_egg", 7164733, 1444352),           // Items.java:1047
    ("trader_llama_spawn_egg", 15377456, 4547222),     // Items.java:1048
    ("tropical_fish_spawn_egg", 15690005, 16775663),   // Items.java:1049
    ("turtle_spawn_egg", 15198183, 44975),             // Items.java:1050
    ("vex_spawn_egg", 8032420, 15265265),              // Items.java:1051
    ("villager_spawn_egg", 5651507, 12422002),         // Items.java:1052
    ("vindicator_spawn_egg", 9804699, 2580065),        // Items.java:1053
    ("wandering_trader_spawn_egg", 4547222, 15377456), // Items.java:1054
    ("warden_spawn_egg", 1001033, 3790560),            // Items.java:1055
    ("witch_spawn_egg", 3407872, 5349438),             // Items.java:1056
    ("wither_spawn_egg", 1315860, 5075616),            // Items.java:1057 (hors onglet)
    ("wither_skeleton_spawn_egg", 1315860, 4672845),   // Items.java:1058
    ("wolf_spawn_egg", 14144467, 13545366),            // Items.java:1059
    ("zoglin_spawn_egg", 13004373, 15132390),          // Items.java:1060
    ("zombie_spawn_egg", 44975, 7969893),              // Items.java:1061
    ("zombie_horse_spawn_egg", 3232308, 9945732),      // Items.java:1062
    ("zombie_villager_spawn_egg", 5651507, 7969893),   // Items.java:1063
    ("zombified_piglin_spawn_egg", 15373203, 5009705), // Items.java:1064
];

/// Teintes (fond, reflet) d'un œuf d'apparition, `None` pour un autre item.
pub fn spawn_egg_colors(item_id: u16) -> Option<(u32, u32)> {
    let name = crate::minecraft_data::item_registry_name(item_id)?;
    SPAWN_EGG_COLORS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|&(_, bg, fg)| (bg, fg))
}

/// État du picker créatif (vit dans le `Container` ouvert).
#[derive(Debug, Clone)]
pub struct CreativeState {
    pub tab: CreativeTab,
    /// Texte de recherche (`EditBox`, 50 max).
    pub search: String,
    pub search_focused: bool,
    /// Première ligne visible de la grille.
    pub scroll_row: usize,
    /// Glissement de la barre de défilement en cours (souris maintenue).
    pub dragging_scrollbar: bool,
    cache_valid: bool,
    items: Vec<u16>,
    /// Variante de la pile à la même position que `items` (`None` pour les
    /// items simples) : peintures presets, niveaux de `light`.
    variants: Vec<Option<CreativeVariant>>,
    /// Barres sauvegardées (9 groupes × 9 piles) pour l'onglet Saved Hotbars,
    /// synchronisées depuis `HotbarManager` à l'ouverture de l'onglet.
    /// Encadré : `CreativeState` vit dans `Container` lui-même inline dans
    /// `App`, que les tests construisent sur la pile (2 Mio).
    saved_hotbars: Box<[crate::container::creative_hotbars::SavedHotbar; 9]>,
}

/// Cellule de la grille de l'onglet Saved Hotbars.
#[derive(Clone, Debug, PartialEq)]
pub struct CreativeHotbarCell {
    pub stack: ItemStack,
    pub meta: Option<crate::minecraft_data::ItemMeta>,
    /// Papier verrouillé (`CustomCreativeLock`) : non prélevable.
    pub locked: bool,
}

impl Default for CreativeState {
    fn default() -> Self {
        Self {
            tab: CreativeTab::BuildingBlocks,
            search: String::new(),
            search_focused: false,
            scroll_row: 0,
            dragging_scrollbar: false,
            cache_valid: false,
            items: Vec::new(),
            variants: Vec::new(),
            saved_hotbars: Box::new(std::array::from_fn(|_| {
                crate::container::creative_hotbars::SavedHotbar::default()
            })),
        }
    }
}

impl CreativeState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sélectionne un onglet. `selectTab` Vanilla vide le champ de recherche et
    /// ne le focalise que sur l'onglet **Search** (`setVisible/setFocused`).
    pub fn set_tab(&mut self, tab: CreativeTab) {
        if tab != self.tab {
            self.tab = tab;
            self.scroll_row = 0;
            self.cache_valid = false;
            self.search.clear();
            self.search_focused = tab.is_search();
        }
    }

    /// Remplace l'instantané des barres sauvegardées affichées par l'onglet
    /// Saved Hotbars (`CreativeModeInventoryScreen.selectTab`).
    pub fn set_saved_hotbars(
        &mut self,
        hotbars: [crate::container::creative_hotbars::SavedHotbar; 9],
    ) {
        self.saved_hotbars = Box::new(hotbars);
        self.cache_valid = false;
    }

    /// L'onglet Saved Hotbars est-il l'onglet courant (sans filtre de
    /// recherche) ? Les onglets Hotbar/Inventory n'utilisent pas `items`.
    fn hotbar_active(&self) -> bool {
        self.tab == CreativeTab::Hotbar && self.search.trim().is_empty()
    }

    /// Cellule `flat` (`0..81`) de l'onglet Saved Hotbars :
    ///   · groupe non vide → pile sauvegardée (ou `None` si slot vide) ;
    ///   · groupe vide → papier verrouillé en diagonale `(ligne i, colonne i)`
    ///     avec le nom `inventory.hotbarInfo` (`selectTab` l.466-477).
    fn hotbar_cell(&self, flat: usize) -> Option<CreativeHotbarCell> {
        if flat >= 81 {
            return None;
        }
        let group = flat / 9;
        let slot = flat % 9;
        let bar = self.saved_hotbars.get(group)?;
        if bar.is_empty() {
            if slot != group {
                return None;
            }
            let paper = crate::minecraft_data::item_id_by_name("paper")? as u16;
            let mut meta = crate::minecraft_data::ItemMeta::new();
            meta.custom_name =
                Some(crate::container::creative_hotbars::hotbar_info_message(group));
            return Some(CreativeHotbarCell {
                stack: crate::container::creative::creative_stack(paper, 1),
                meta: Some(meta),
                locked: true,
            });
        }
        let stack = bar.stacks[slot];
        if stack.is_empty() {
            return None;
        }
        Some(CreativeHotbarCell {
            stack,
            meta: bar.metas[slot].clone(),
            locked: false,
        })
    }

    /// Cellule `index` (`0..45`) de la grille visible sur l'onglet Saved
    /// Hotbars.
    fn hotbar_visible_cell(&self, index: usize) -> Option<CreativeHotbarCell> {
        if index >= GRID_COLS * GRID_ROWS || !self.hotbar_active() {
            return None;
        }
        let row = self.scroll_row + index / GRID_COLS;
        let col = index % GRID_COLS;
        self.hotbar_cell(row * GRID_COLS + col)
    }

    /// Remplace la recherche (`setValue` : remet la grille en tête). Une
    /// recherche non vide bascule sur l'onglet **Search** (c'est le seul dont
    /// le résultat est filtré, comme Vanilla).
    pub fn set_search(&mut self, text: String) {
        if text != self.search {
            self.search = text;
            self.scroll_row = 0;
            self.cache_valid = false;
            if !self.search.is_empty() {
                self.tab = CreativeTab::AllItems;
            }
        }
    }

    /// Saisie dans l'EditBox ; `false` si non focalisé ou refusée.
    pub fn search_push(&mut self, text: &str) -> bool {
        if !self.search_focused {
            return false;
        }
        let mut changed = false;
        for ch in text.chars() {
            if ch.is_control() || self.search.chars().count() >= SEARCH_MAX {
                continue;
            }
            self.search.push(ch);
            changed = true;
        }
        if changed {
            self.scroll_row = 0;
            self.cache_valid = false;
            // La saisie n'est possible que sur Search dans Vanilla ; le champ
            // reste cliquable ailleurs pour compatibilité, on bascule donc.
            self.tab = CreativeTab::AllItems;
        }
        changed
    }

    /// Retour arrière dans l'EditBox ; `false` si non focalisé.
    pub fn search_backspace(&mut self) -> bool {
        if !self.search_focused || self.search.is_empty() {
            return false;
        }
        self.search.pop();
        self.scroll_row = 0;
        self.cache_valid = false;
        true
    }

    /// Items de la grille (onglet + recherche), recalculés à la demande puis
    /// mémorisés. `air` est exclu ; l'onglet garde l'ordre Java (`accept`),
    /// **All Items** suit l'ordre du registre.
    pub fn items(&mut self) -> &[u16] {
        if !self.cache_valid {
            let filter = self.search.trim().to_lowercase();
            self.items.clear();
            self.variants.clear();
            if filter.is_empty() {
                match self.tab {
                    CreativeTab::AllItems => self.fill_entries(&tab_data().search, None),
                    // Vanilla : Saved Hotbars est une grille de barres
                    // sauvegardées (non persistées ici) et Survival Inventory
                    // affiche les slots joueur, jamais la grille d'items.
                    CreativeTab::Inventory | CreativeTab::Hotbar => {}
                    tab => self.fill_tab_entries(tab),
                }
            } else {
                // Vanilla : la recherche ne filtre que l'onglet **Search** ; les
                // onglets de catégorie gardent leur liste `accept` complète.
                match self.tab {
                    CreativeTab::AllItems => {
                        self.fill_entries(&tab_data().search, Some(&filter))
                    }
                    CreativeTab::Inventory | CreativeTab::Hotbar => {}
                    tab => self.fill_tab_entries(tab),
                }
            }
            self.cache_valid = true;
        }
        &self.items
    }

    fn fill_tab_entries(&mut self, tab: CreativeTab) {
        self.fill_entries(tab_entries(tab), None);
    }

    /// Ajoute les entrées résolues dans le registre d'items, avec leur
    /// variante (`painting`, `light`) et un filtre optionnel de recherche sur
    /// le nom registry ou le nom affiché (`CreativeModeInventoryScreen`).
    fn fill_entries(&mut self, entries: &[TabEntry], filter: Option<&str>) {
        for entry in entries {
            if let Some(id) = crate::minecraft_data::item_id_by_name(entry.name) {
                if let Ok(id) = u16::try_from(id) {
                    if let Some(filter) = filter {
                        let name = crate::minecraft_data::item_registry_name(id).unwrap_or("");
                        let display =
                            crate::minecraft_data::item_display_name(id).to_lowercase();
                        if !name.contains(filter) && !display.contains(filter) {
                            continue;
                        }
                    }
                    self.items.push(id);
                    self.variants.push(entry.variant);
                }
            }
        }
    }

    /// Nombre de lignes de la grille (`calculateRowCount`). L'onglet Saved
    /// Hotbars a toujours 81 cellules (`9 × 9`), donc 9 lignes même si des
    /// barres sont vides (`ItemPickerMenu.items` contient les `ItemStack.EMPTY`).
    pub fn row_count(&mut self) -> usize {
        if self.hotbar_active() {
            return crate::container::creative_hotbars::HOTBAR_GROUPS;
        }
        let len = self.items().len();
        len.div_ceil(GRID_COLS)
    }

    /// Défilement maximal (première ligne visible).
    pub fn max_scroll(&mut self) -> usize {
        self.row_count().saturating_sub(GRID_ROWS)
    }

    /// Molette : ±1 ligne.
    pub fn scroll_by(&mut self, delta: i32) {
        let max = self.max_scroll();
        let next = (self.scroll_row as i32 + delta).clamp(0, max as i32);
        self.scroll_row = next as usize;
    }

    /// Position de la barre (0..1) → position de défilement.
    pub fn scroll_to_fraction(&mut self, t: f32) {
        let max = self.max_scroll();
        self.scroll_row = ((t.clamp(0.0, 1.0) * max as f32).round() as usize).min(max);
    }

    /// Fraction de défilement courante (position du curseur de la barre).
    pub fn scroll_fraction(&mut self) -> f32 {
        let max = self.max_scroll();
        if max == 0 {
            0.0
        } else {
            self.scroll_row as f32 / max as f32
        }
    }

    /// Item de la case `index` (0..45) de la grille visible, `None` si vide.
    pub fn slot_item(&mut self, index: usize) -> Option<u16> {
        if index >= GRID_COLS * GRID_ROWS {
            return None;
        }
        if self.hotbar_active() {
            return self.hotbar_visible_cell(index).map(|c| c.stack.id);
        }
        let row = self.scroll_row + index / GRID_COLS;
        let col = index % GRID_COLS;
        let flat = row * GRID_COLS + col;
        self.items().get(flat).copied()
    }

    /// Variante de la pile d'index plat `index` dans la liste courante
    /// (`items()`) : peinture preset (`CreativeVariant::Painting`) ou niveau de
    /// lumière (`CreativeVariant::Light`). `None` pour un item simple ou hors
    /// liste. La métadonnée NBT correspondante est portée par
    /// [`CreativeVariant::item_meta`].
    pub fn item_variant(&mut self, index: usize) -> Option<CreativeVariant> {
        if self.hotbar_active() {
            return None;
        }
        self.items();
        self.variants.get(index).copied().flatten()
    }

    /// Variante de la pile de la case `index` (0..45) de la grille visible.
    pub fn slot_variant(&mut self, index: usize) -> Option<CreativeVariant> {
        if self.hotbar_active() {
            return None;
        }
        if index >= GRID_COLS * GRID_ROWS || self.items().is_empty() {
            return None;
        }
        let row = self.scroll_row + index / GRID_COLS;
        let col = index % GRID_COLS;
        let flat = row * GRID_COLS + col;
        self.item_variant(flat)
    }

    /// Pile affichée par la case `index` (`0..45`) avec ses métadonnées :
    /// item simple (un exemplaire), variante (peinture/light) ou pile
    /// sauvegardée de l'onglet Saved Hotbars.
    pub fn slot_display(&mut self, index: usize) -> Option<(ItemStack, Option<crate::minecraft_data::ItemMeta>)> {
        if self.hotbar_active() {
            let cell = self.hotbar_visible_cell(index)?;
            return Some((cell.stack, cell.meta));
        }
        let id = self.slot_item(index)?;
        let meta = self
            .slot_variant(index)
            .and_then(CreativeVariant::item_meta);
        Some((creative_stack(id, 1), meta))
    }

    /// Métadonnées de la pile de la case `index` (variante ou pile
    /// sauvegardée, papier verrouillé compris).
    pub fn slot_meta(&mut self, index: usize) -> Option<crate::minecraft_data::ItemMeta> {
        if self.hotbar_active() {
            return self.hotbar_visible_cell(index).and_then(|c| c.meta);
        }
        self.slot_variant(index)
            .and_then(CreativeVariant::item_meta)
    }

    /// La case `index` est-elle un papier verrouillé (`CustomCreativeLock`,
    /// `mayPickup` faux) ? Toujours faux hors onglet Saved Hotbars.
    pub fn slot_locked(&mut self, index: usize) -> bool {
        self.hotbar_active()
            && self
                .hotbar_visible_cell(index)
                .is_some_and(|c| c.locked)
    }

    /// Pile complète de la case `index` (clic gauche/shift), sans
    /// consommation. Onglet Saved Hotbars : copie de la pile sauvegardée à sa
    /// taille maximale (`copyWithCount(getMaxStackSize())`, `slotClicked`),
    /// refusée pour un papier verrouillé.
    pub fn slot_stack(&mut self, index: usize) -> Option<ItemStack> {
        if self.hotbar_active() {
            let cell = self.hotbar_visible_cell(index)?;
            if cell.locked {
                return None;
            }
            return Some(ItemStack {
                count: cell.stack.max_stack(),
                ..cell.stack
            });
        }
        self.slot_item(index)
            .map(|id| full_stack(id, 1))
            .filter(|s| !s.is_empty())
    }

    /// Pile d'**un** exemplaire (clic droit), ou pile sauvegardée telle
    /// quelle sur l'onglet Saved Hotbars (`slotClicked` : `copyWithCount(
    /// itemstack7.getCount())`), refusée pour un papier verrouillé.
    pub fn slot_single_stack(&mut self, index: usize) -> Option<ItemStack> {
        if self.hotbar_active() {
            let cell = self.hotbar_visible_cell(index)?;
            if cell.locked {
                return None;
            }
            return Some(cell.stack);
        }
        self.slot_item(index)
            .map(|id| creative_stack(id, 1))
            .filter(|s| !s.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    fn id(name: &str) -> u16 {
        crate::minecraft_data::item_id_by_name(name)
            .unwrap_or_else(|| panic!("item `{name}` absent du registre")) as u16
    }

    /// Items du registre qu'aucun onglet d'items ne `accept` en 1.20.1 —
    /// liste exhaustive : `bundle` (feature flag éteinte : FeatureFlags.java:38
    /// + CreativeModeTabs.java:1158), œufs boss (Items.java:1004,1057), items
    /// techniques hors onglets. Les items d'OP_BLOCKS sont désormais dans
    /// l'onglet OpBlocks (l.1554-1579). `air` est exclu (case vide du picker).
    const ITEMS_WITHOUT_TAB: [&str; 7] = [
        "bundle",
        "ender_dragon_spawn_egg",
        "filled_map",
        "knowledge_book",
        "petrified_oak_slab",
        "wither_spawn_egg",
        "written_book",
    ];

    #[test]
    fn tabs_have_titles_and_icons() {
        data();
        assert_eq!(CreativeTab::ALL.len(), CREATIVE_TAB_COUNT);
        assert_eq!(
            crate::ui::lang_or("itemGroup.buildingBlocks", "?"),
            "Building Blocks"
        );
        assert_eq!(CreativeTab::BuildingBlocks.title(), "Building Blocks");
        assert_eq!(CreativeTab::RedstoneBlocks.title(), "Redstone Blocks");
        assert_eq!(CreativeTab::SpawnEggs.title(), "Spawn Eggs");
        assert_eq!(CreativeTab::AllItems.title(), "Search Items");
        assert_eq!(CreativeTab::Inventory.title(), "Survival Inventory");
        assert_eq!(CreativeTab::Hotbar.title(), "Saved Hotbars");
        assert_eq!(CreativeTab::OpBlocks.title(), "Operator Utilities");
        // Icônes = `icon(...)` de CreativeModeTabs.java (lignes citées).
        assert_eq!(CreativeTab::BuildingBlocks.icon_item_name(), "bricks"); // l.68
        assert_eq!(CreativeTab::ColoredBlocks.icon_item_name(), "cyan_wool"); // l.420
        assert_eq!(CreativeTab::NaturalBlocks.icon_item_name(), "grass_block"); // l.622
        assert_eq!(CreativeTab::FunctionalBlocks.icon_item_name(), "oak_sign"); // l.852
        assert_eq!(CreativeTab::RedstoneBlocks.icon_item_name(), "redstone"); // l.1031
        assert_eq!(
            CreativeTab::ToolsAndUtilities.icon_item_name(),
            "diamond_pickaxe"
        ); // l.1113
        assert_eq!(CreativeTab::Combat.icon_item_name(), "netherite_sword"); // l.1223
        assert_eq!(CreativeTab::FoodAndDrinks.icon_item_name(), "golden_apple"); // l.1283
        assert_eq!(CreativeTab::Ingredients.icon_item_name(), "iron_ingot"); // l.1334
        assert_eq!(CreativeTab::SpawnEggs.icon_item_name(), "pig_spawn_egg"); // l.1475
        assert_eq!(CreativeTab::AllItems.icon_item_name(), "compass"); // icône SEARCH l.1100
        assert_eq!(CreativeTab::Inventory.icon_item_name(), "chest"); // l.1581
        assert_eq!(CreativeTab::Hotbar.icon_item_name(), "bookshelf"); // l.1097
        assert_eq!(CreativeTab::OpBlocks.icon_item_name(), "command_block"); // l.1555
        for tab in CreativeTab::ALL {
            assert!(!tab.icon_stack().is_empty(), "icône de l'onglet {:?}", tab);
        }
    }

    /// Rangées/colonnes Vanilla (14 onglets, 7 colonnes) : Hotbar/Search en
    /// haut à droite (`alignedRight`), OP/Inventory en bas à droite.
    #[test]
    fn tab_rows_and_columns_match_java() {
        let top = [
            (CreativeTab::BuildingBlocks, 0),
            (CreativeTab::ColoredBlocks, 1),
            (CreativeTab::NaturalBlocks, 2),
            (CreativeTab::FunctionalBlocks, 3),
            (CreativeTab::RedstoneBlocks, 4),
            (CreativeTab::Hotbar, 5),   // l.1096
            (CreativeTab::AllItems, 6), // SEARCH l.1099
        ];
        for (tab, col) in top {
            assert!(tab.top_row(), "{tab:?}");
            assert_eq!(tab.column(), col, "{tab:?}");
        }
        let bottom = [
            (CreativeTab::ToolsAndUtilities, 0), // Row.BOTTOM, 0 — l.1112
            (CreativeTab::Combat, 1),            // l.1222
            (CreativeTab::FoodAndDrinks, 2),     // l.1282
            (CreativeTab::Ingredients, 3),       // l.1333
            (CreativeTab::SpawnEggs, 4),         // l.1474
            (CreativeTab::OpBlocks, 5),          // l.1554
            (CreativeTab::Inventory, 6),         // l.1580
        ];
        for (tab, col) in bottom {
            assert!(!tab.top_row(), "{tab:?}");
            assert_eq!(tab.column(), col, "{tab:?}");
        }
        for tab in [
            CreativeTab::Hotbar,
            CreativeTab::AllItems,
            CreativeTab::OpBlocks,
            CreativeTab::Inventory,
        ] {
            assert!(tab.aligned_right(), "{tab:?}");
        }
        assert!(!CreativeTab::BuildingBlocks.aligned_right());
        // Les 12 premiers index historiques sont stables (appelants/tests).
        assert_eq!(CreativeTab::ALL.len(), CREATIVE_TAB_COUNT);
        assert_eq!(CreativeTab::ALL[0], CreativeTab::BuildingBlocks);
        assert_eq!(CreativeTab::ALL[5], CreativeTab::AllItems);
        assert_eq!(CreativeTab::ALL[6], CreativeTab::ToolsAndUtilities);
        assert_eq!(CreativeTab::ALL[7], CreativeTab::Combat);
        assert_eq!(CreativeTab::ALL[10], CreativeTab::SpawnEggs);
        assert_eq!(CreativeTab::ALL[11], CreativeTab::Inventory);
        assert_eq!(CreativeTab::ALL[12], CreativeTab::Hotbar);
        assert_eq!(CreativeTab::ALL[13], CreativeTab::OpBlocks);
        for (i, tab) in CreativeTab::ALL.iter().enumerate() {
            assert_eq!(tab.index(), i);
        }
    }

    /// Compteurs par onglet = longueurs des listes `accept` de
    /// `CreativeModeTabs.java` (TAB_DATA) ; le picker les rend exactement.
    #[test]
    fn tab_counts_match_java_accept_lists() {
        data();
        let expected = [
            (CreativeTab::BuildingBlocks, 348),
            (CreativeTab::ColoredBlocks, 198),
            (CreativeTab::NaturalBlocks, 226),
            // 169 `accept` + 26 peintures presets (`generatePresetPaintings`).
            (CreativeTab::FunctionalBlocks, 195),
            (CreativeTab::RedstoneBlocks, 62),
            (CreativeTab::ToolsAndUtilities, 100),
            (CreativeTab::Combat, 54),
            (CreativeTab::FoodAndDrinks, 45),
            (CreativeTab::Ingredients, 133),
            (CreativeTab::SpawnEggs, 76),
            (CreativeTab::Inventory, 0),
            (CreativeTab::Hotbar, 0),
            // 9 items opérateur + 16 niveaux de `light` + 4 peintures op.
            (CreativeTab::OpBlocks, 29),
        ];
        for (tab, count) in expected {
            assert_eq!(tab_entries(tab).len(), count, "{tab:?}");
            // Aucun nom de la table n'est absent du registre.
            for entry in tab_entries(tab) {
                assert!(
                    crate::minecraft_data::item_id_by_name(entry.name).is_some(),
                    "`{}` absent du registre ({tab:?})",
                    entry.name
                );
            }
        }
        let mut state = CreativeState::new();
        for (tab, count) in expected {
            state.set_tab(tab);
            assert_eq!(state.items().len(), count, "{tab:?}");
        }
        // Search = agrégat dédoublonné (item, variante) des autres onglets
        // (`getSearchTabDisplayItems`) : 1247 items d'onglets + 30 variantes de
        // peinture hors peinture nue + 15 niveaux de `light` supplémentaires.
        state.set_tab(CreativeTab::AllItems);
        let search = state.items().len();
        assert_eq!(search, 1292);
        assert_eq!(tab_data().search.len(), 1292);
    }

    /// Les items hors de tout onglet d'items sont exactement la liste
    /// documentée (aucun item perdu, aucun item inventé) et **Search** ne les
    /// propose pas (`getSearchTabDisplayItems` agrège seulement les onglets).
    #[test]
    fn every_item_is_reachable_and_without_tab_are_documented() {
        data();
        let ids: Vec<u16> = crate::minecraft_data::all_item_ids()
            .iter()
            .copied()
            .filter(|&id| id != 0)
            .collect();
        let mut state = CreativeState::new();
        state.set_tab(CreativeTab::AllItems);
        assert_eq!(state.items().len(), tab_data().search.len());
        for &id in &ids {
            let name = crate::minecraft_data::item_registry_name(id).unwrap_or("");
            let expected = !ITEMS_WITHOUT_TAB.contains(&name);
            assert_eq!(
                tab_matches(CreativeTab::AllItems, id),
                expected,
                "Search pour `{name}`"
            );
            assert_eq!(state.items().contains(&id), expected, "Search pour `{name}`");
        }

        // Hors de tout onglet d'items : liste exacte (testée triée).
        let mut without: Vec<&str> = ids
            .iter()
            .filter_map(|&id| crate::minecraft_data::item_registry_name(id))
            .filter(|name| !tab_data().masks.contains_key(name))
            .collect();
        without.sort_unstable();
        assert_eq!(without, ITEMS_WITHOUT_TAB);
    }

    /// 173 items appartiennent à ≥2 onglets : les 172 cas de 1.20.1 (bûches
    /// Building+Natural, portes Building+Redstone, TNT Redstone+Combat…) plus
    /// `painting`, accepté en Functional (variantes placeables) et en OP
    /// (variantes hors `PLACEABLE`).
    #[test]
    fn multi_tab_items_match_java() {
        data();
        let multi = crate::minecraft_data::all_item_ids()
            .iter()
            .filter(|&&id| id != 0)
            .filter(|&&id| {
                crate::minecraft_data::item_registry_name(id)
                    .and_then(|name| tab_data().masks.get(name))
                    .map_or(0, |m| m.count_ones())
                    > 1
            })
            .count();
        assert_eq!(multi, 173);
        assert!(tab_matches(CreativeTab::FunctionalBlocks, id("painting")));
        assert!(tab_matches(CreativeTab::OpBlocks, id("painting")));
    }

    /// Peintures presets : `generatePresetPaintings` insère `painting` (sans
    /// tag) puis 26 variantes `PLACEABLE` en Functional, et 4 variantes hors
    /// `PLACEABLE` en OP, triées par `PAINTING_COMPARATOR` (surface puis
    /// largeur, ordre du registre à égalité) ; `light` est décliné 15→0.
    #[test]
    fn preset_paintings_and_light_variants_match_java() {
        data();
        use crate::render::entity::decoration::variant_pixels;
        // Tag `PaintingVariantTags.PLACEABLE` (PaintingVariantTagsProvider).
        let placeable = [
            "kebab",
            "aztec",
            "alban",
            "aztec2",
            "bomb",
            "plant",
            "wasteland",
            "pool",
            "courbet",
            "sea",
            "sunset",
            "creebet",
            "wanderer",
            "graham",
            "match",
            "bust",
            "stage",
            "void",
            "skull_and_roses",
            "wither",
            "fighters",
            "pointer",
            "pigscene",
            "burning_skull",
            "skeleton",
            "donkey_kong",
        ];
        let non_placeable = ["earth", "wind", "water", "fire"];
        // Ordre de `PaintingVariants.bootstrap` (stable sort à clé égale).
        let registry = crate::render::entity::decoration::VARIANTS;
        let sorted = |allowed: &[&str]| -> Vec<&'static str> {
            let mut list: Vec<&'static str> = registry
                .iter()
                .copied()
                .filter(|name| allowed.contains(name))
                .collect();
            list.sort_by_key(|name| {
                let (w, h) = variant_pixels(name).unwrap();
                (u32::from(w) * u32::from(h), w)
            });
            list
        };

        let functional = tab_entries(CreativeTab::FunctionalBlocks);
        let p = functional
            .iter()
            .position(|e| e.name == "painting" && e.variant.is_none())
            .expect("painting nu dans functional_blocks (l.911)");
        let functional_variants: Vec<&str> = functional[p + 1..]
            .iter()
            .take_while(|e| e.name == "painting")
            .map(|e| e.variant.unwrap().painting().unwrap())
            .collect();
        assert_eq!(functional_variants, sorted(&placeable));
        assert_eq!(functional_variants.len(), 26);
        // Juste après les peintures : `bookshelf` (l.915).
        assert_eq!(functional[p + 1 + 26].name, "bookshelf");
        assert!(functional[p + 1 + 26].variant.is_none());

        let op = tab_entries(CreativeTab::OpBlocks);
        let op_names: Vec<&str> = op.iter().map(|e| e.name).collect();
        assert_eq!(
            &op_names[..9],
            &[
                "command_block",
                "chain_command_block",
                "repeating_command_block",
                "command_block_minecart",
                "jigsaw",
                "structure_block",
                "structure_void",
                "barrier",
                "debug_stick",
            ]
        );
        let lights: Vec<u8> = op[9..25]
            .iter()
            .map(|e| {
                assert_eq!(e.name, "light");
                e.variant.unwrap().light_level().unwrap()
            })
            .collect();
        assert_eq!(lights, (0..=15).rev().collect::<Vec<u8>>());
        let op_paintings: Vec<&str> = op[25..]
            .iter()
            .map(|e| {
                assert_eq!(e.name, "painting");
                e.variant.unwrap().painting().unwrap()
            })
            .collect();
        let op_sorted = sorted(&non_placeable);
        assert_eq!(op_paintings, op_sorted);
        assert_eq!(op.len(), 29);

        // État picker : ordre et variante exposée par case.
        let mut state = CreativeState::new();
        state.set_tab(CreativeTab::FunctionalBlocks);
        let items = state.items().to_vec();
        assert_eq!(items.len(), 195);
        let paint_id = id("painting");
        assert_eq!(items[p], paint_id);
        assert!(items[p + 1..p + 27].iter().all(|&i| i == paint_id));
        assert_eq!(state.item_variant(p), None, "peinture sans variante");
        assert_eq!(
            state.item_variant(p + 1),
            Some(CreativeVariant::Painting("kebab"))
        );
        assert_eq!(
            state.item_variant(p + 26),
            Some(CreativeVariant::Painting("burning_skull"))
        );
        state.set_tab(CreativeTab::OpBlocks);
        assert_eq!(state.items().len(), 29);
        assert_eq!(state.slot_item(9), Some(id("light")));
        assert_eq!(state.slot_variant(9), Some(CreativeVariant::Light(15)));
        assert_eq!(state.slot_variant(24), Some(CreativeVariant::Light(0)));
        assert_eq!(
            state.slot_variant(25),
            Some(CreativeVariant::Painting(op_sorted[0]))
        );
        // Le clic prélève la pile de base (pas de tag de variante dans ItemStack).
        assert_eq!(
            state.slot_single_stack(25).map(|s| s.id),
            Some(paint_id)
        );
        // `light` est un BlockItem : la pile prélevée porte l'id de bloc
        // (`creative_stack`), comme les autres blocs posables.
        assert_eq!(
            state.slot_single_stack(9).map(|s| s.id),
            Some(creative_stack(id("light"), 1).id)
        );
    }

    /// Ordre Java conservé : premier `accept` de chaque onglet (lignes citées).
    #[test]
    fn tab_items_keep_java_order() {
        data();
        let mut state = CreativeState::new();
        let first = |state: &mut CreativeState, tab| {
            state.set_tab(tab);
            state.items().first().copied().unwrap()
        };
        assert_eq!(
            first(&mut state, CreativeTab::BuildingBlocks),
            id("oak_log")
        ); // l.70
        assert_eq!(
            first(&mut state, CreativeTab::ColoredBlocks),
            id("white_wool")
        ); // l.422
        assert_eq!(
            first(&mut state, CreativeTab::NaturalBlocks),
            id("grass_block")
        ); // l.624
        assert_eq!(
            first(&mut state, CreativeTab::FunctionalBlocks),
            id("torch")
        ); // l.854
        assert_eq!(
            first(&mut state, CreativeTab::RedstoneBlocks),
            id("redstone")
        ); // l.1033
        assert_eq!(
            first(&mut state, CreativeTab::ToolsAndUtilities),
            id("wooden_shovel")
        ); // l.1115
        assert_eq!(first(&mut state, CreativeTab::Combat), id("wooden_sword")); // l.1225
        assert_eq!(first(&mut state, CreativeTab::FoodAndDrinks), id("apple")); // l.1285
        assert_eq!(first(&mut state, CreativeTab::Ingredients), id("coal")); // l.1336
        assert_eq!(first(&mut state, CreativeTab::SpawnEggs), id("spawner")); // l.1477
    }

    /// Échantillon de classement : chaque assertion cite la ligne Java du
    /// `accept` (ou du générateur) correspondant.
    #[test]
    fn categories_sample_matches_java_lines() {
        data();
        let m = |tab: CreativeTab, name: &str| tab_matches(tab, id(name));

        // Bûches/bois : Building (l.70) **et** Natural (l.698).
        assert!(m(CreativeTab::BuildingBlocks, "oak_log"));
        assert!(m(CreativeTab::NaturalBlocks, "oak_log"));
        // Portes/trappes/plaques/boutons : Building (l.79-82) et Redstone (l.1084-1087, 1040).
        assert!(m(CreativeTab::BuildingBlocks, "oak_door"));
        assert!(m(CreativeTab::RedstoneBlocks, "oak_door")); // l.1084
        assert!(m(CreativeTab::BuildingBlocks, "oak_trapdoor"));
        assert!(m(CreativeTab::RedstoneBlocks, "oak_trapdoor")); // l.1087
        assert!(m(CreativeTab::BuildingBlocks, "oak_pressure_plate"));
        assert!(m(CreativeTab::RedstoneBlocks, "oak_pressure_plate")); // l.1042
        assert!(m(CreativeTab::BuildingBlocks, "oak_button"));
        assert!(m(CreativeTab::RedstoneBlocks, "oak_button")); // l.1040
                                                               // Fleurs : Natural (l.743), pas Building.
        assert!(m(CreativeTab::NaturalBlocks, "dandelion"));
        assert!(!m(CreativeTab::BuildingBlocks, "dandelion"));
        // Verre/terracotta/shulker/cire : Colored (l.519, 455, 554, 587).
        assert!(m(CreativeTab::ColoredBlocks, "glass")); // l.519
        assert!(!m(CreativeTab::BuildingBlocks, "glass"));
        assert!(m(CreativeTab::ColoredBlocks, "white_terracotta")); // l.455
        assert!(m(CreativeTab::ColoredBlocks, "shulker_box")); // l.554
        assert!(m(CreativeTab::FunctionalBlocks, "shulker_box")); // l.944
        assert!(m(CreativeTab::ColoredBlocks, "cyan_candle")); // l.598
        assert!(m(CreativeTab::FunctionalBlocks, "cyan_candle")); // l.989
                                                                  // Coffre/fourneau/bibliothèque : Functional (l.941, 878, 915) et
                                                                  // Redstone pour les deux premiers (l.1063, 1066).
        assert!(m(CreativeTab::FunctionalBlocks, "chest"));
        assert!(m(CreativeTab::RedstoneBlocks, "chest"));
        assert!(m(CreativeTab::FunctionalBlocks, "furnace"));
        assert!(m(CreativeTab::RedstoneBlocks, "furnace"));
        assert!(m(CreativeTab::FunctionalBlocks, "bookshelf"));
        assert!(!m(CreativeTab::RedstoneBlocks, "bookshelf"));
        // Redstone : poudre (l.1033) aussi Ingredients (l.1408) ; piston (l.1056).
        assert!(m(CreativeTab::RedstoneBlocks, "redstone"));
        assert!(m(CreativeTab::Ingredients, "redstone"));
        assert!(m(CreativeTab::RedstoneBlocks, "redstone_torch")); // l.1034
        assert!(m(CreativeTab::FunctionalBlocks, "redstone_torch")); // l.856
        assert!(m(CreativeTab::RedstoneBlocks, "piston")); // l.1056
        assert!(!m(CreativeTab::ToolsAndUtilities, "piston"));
        // Rails/wagonnets : Redstone (l.1073, 1077) **et** Tools (l.1193, 1197) ;
        // disques : Tools (l.1205) seulement.
        assert!(m(CreativeTab::RedstoneBlocks, "rail"));
        assert!(m(CreativeTab::ToolsAndUtilities, "rail"));
        assert!(m(CreativeTab::RedstoneBlocks, "minecart"));
        assert!(m(CreativeTab::ToolsAndUtilities, "minecart"));
        assert!(m(CreativeTab::ToolsAndUtilities, "music_disc_13"));
        assert!(!m(CreativeTab::RedstoneBlocks, "music_disc_13"));
        // Haches : Tools (l.1117) **et** Combat (l.1231).
        assert!(m(CreativeTab::ToolsAndUtilities, "wooden_axe"));
        assert!(m(CreativeTab::Combat, "wooden_axe"));
        assert!(m(CreativeTab::ToolsAndUtilities, "diamond_axe")); // l.1133
        assert!(m(CreativeTab::Combat, "diamond_axe")); // l.1235
                                                        // Épées/armures : Combat (l.1227, 1239) ; armures de cheval (l.1264).
        assert!(m(CreativeTab::Combat, "iron_sword"));
        assert!(!m(CreativeTab::ToolsAndUtilities, "iron_sword"));
        assert!(m(CreativeTab::Combat, "leather_helmet"));
        assert!(m(CreativeTab::Combat, "leather_horse_armor"));
        assert!(!m(CreativeTab::Ingredients, "leather_horse_armor"));
        // Œuf/neige/TNT : Combat (l.1271-1272, 1269) + Ingredients/Redstone.
        assert!(m(CreativeTab::Combat, "snowball"));
        assert!(m(CreativeTab::Ingredients, "snowball")); // l.1361
        assert!(m(CreativeTab::Combat, "egg"));
        assert!(m(CreativeTab::Ingredients, "egg")); // l.1362
        assert!(m(CreativeTab::Combat, "tnt"));
        assert!(m(CreativeTab::RedstoneBlocks, "tnt")); // l.1089
                                                        // Nourriture : Food (l.1285, 1300) ; potions Food (générées l.1328-1330).
        assert!(m(CreativeTab::FoodAndDrinks, "apple"));
        assert!(!m(CreativeTab::Ingredients, "apple"));
        assert!(m(CreativeTab::FoodAndDrinks, "cooked_beef"));
        assert!(m(CreativeTab::FoodAndDrinks, "potion"));
        assert!(m(CreativeTab::FoodAndDrinks, "splash_potion"));
        assert!(m(CreativeTab::FoodAndDrinks, "lingering_potion"));
        assert!(m(CreativeTab::Combat, "tipped_arrow")); // généré l.1279
        assert!(!m(CreativeTab::FoodAndDrinks, "tipped_arrow"));
        assert!(m(CreativeTab::FoodAndDrinks, "suspicious_stew")); // généré l.1324
                                                                   // Ingrédients : diamant (l.1343), bâton (l.1354), charbon (l.1336),
                                                                   // ficelle (l.1359, aussi Redstone l.1052), livre enchanté (l.1470).
        assert!(m(CreativeTab::Ingredients, "diamond"));
        assert!(m(CreativeTab::Ingredients, "stick"));
        assert!(m(CreativeTab::Ingredients, "coal"));
        assert!(m(CreativeTab::Ingredients, "string"));
        assert!(m(CreativeTab::RedstoneBlocks, "string"));
        assert!(m(CreativeTab::Ingredients, "enchanted_book"));
        assert!(!m(CreativeTab::Ingredients, "oak_planks"));
        // Outils : seaux (l.1140, 1149), poudre d'os (l.1153 aussi Ingredients
        // l.1358), corne (générée l.1203), fusée (l.1171 et Combat l.1275).
        assert!(m(CreativeTab::ToolsAndUtilities, "water_bucket"));
        assert!(m(CreativeTab::ToolsAndUtilities, "milk_bucket"));
        assert!(m(CreativeTab::FoodAndDrinks, "milk_bucket")); // l.1325
        assert!(m(CreativeTab::ToolsAndUtilities, "bone_meal"));
        assert!(m(CreativeTab::Ingredients, "bone_meal"));
        assert!(m(CreativeTab::ToolsAndUtilities, "goat_horn"));
        assert!(m(CreativeTab::ToolsAndUtilities, "firework_rocket"));
        assert!(m(CreativeTab::Combat, "firework_rocket"));
        // Naturel : minerais (l.669), cultures (l.784), baies (l.791 + Food l.1290).
        assert!(m(CreativeTab::NaturalBlocks, "coal_ore"));
        assert!(m(CreativeTab::NaturalBlocks, "wheat_seeds"));
        assert!(m(CreativeTab::NaturalBlocks, "glow_berries"));
        assert!(m(CreativeTab::FoodAndDrinks, "glow_berries"));
        // Blocs de construction : pierre (l.214, aussi Natural l.646).
        assert!(m(CreativeTab::BuildingBlocks, "stone_bricks")); // l.229
        assert!(m(CreativeTab::BuildingBlocks, "stone"));
        assert!(m(CreativeTab::NaturalBlocks, "stone"));
        assert!(m(CreativeTab::Combat, "shield")); // l.1238
        assert!(m(CreativeTab::Combat, "totem_of_undying")); // l.1268
    }

    /// Onglet Spawn Eggs : `spawner` + 75 œufs (CreativeModeTabs.java:1477-1552).
    /// Les 77 œufs du registre ont des teintes ; les œufs boss ne sont dans
    /// aucun onglet (Items.java:1004,1057 absents de la liste `accept`).
    #[test]
    fn spawn_eggs_tab_follows_java() {
        data();
        let mut state = CreativeState::new();
        state.set_tab(CreativeTab::SpawnEggs);
        let items = state.items().to_vec();
        assert_eq!(items.len(), 76);
        assert_eq!(items[0], id("spawner")); // l.1477
        assert_eq!(items[1], id("allay_spawn_egg")); // l.1478
        assert_eq!(*items.last().unwrap(), id("zombified_piglin_spawn_egg")); // l.1552

        let mut eggs = 0;
        for name in crate::minecraft_data::all_item_ids()
            .iter()
            .filter_map(|&i| crate::minecraft_data::item_registry_name(i))
        {
            if !name.ends_with("_spawn_egg") {
                continue;
            }
            eggs += 1;
            // Chaque œuf du registre est dans l'onglet, sauf les deux boss.
            let expected = name != "ender_dragon_spawn_egg" && name != "wither_spawn_egg";
            assert_eq!(
                tab_matches(CreativeTab::SpawnEggs, id(name)),
                expected,
                "{name}"
            );
            // Teintes par mob (Items.java:988-1064).
            assert!(spawn_egg_colors(id(name)).is_some(), "{name}");
        }
        assert_eq!(eggs, 77, "77 œufs enregistrés (Items.java:988-1064)");
    }

    /// Teintes d'œufs = `new SpawnEggItem(EntityType, fond, reflet, …)`.
    #[test]
    fn spawn_egg_colors_match_items_java() {
        data();
        assert_eq!(
            spawn_egg_colors(id("allay_spawn_egg")),
            Some((56063, 44543))
        ); // l.988
        assert_eq!(spawn_egg_colors(id("creeper_spawn_egg")), Some((894731, 0))); // l.999
        assert_eq!(
            spawn_egg_colors(id("pig_spawn_egg")),
            Some((15771042, 14377823))
        ); // l.1026
        assert_eq!(
            spawn_egg_colors(id("zombified_piglin_spawn_egg")),
            Some((15373203, 5009705))
        ); // l.1064
           // Enregistré mais hors onglet : la teinte existe quand même.
        assert_eq!(
            spawn_egg_colors(id("wither_spawn_egg")),
            Some((1315860, 5075616))
        ); // l.1057
        assert_eq!(spawn_egg_colors(id("diamond")), None);
        assert_eq!(SPAWN_EGG_COLORS.len(), 77);
    }

    #[test]
    fn search_filters_by_name_and_display_name() {
        data();
        let mut state = CreativeState::new();
        state.set_tab(CreativeTab::BuildingBlocks);
        let base = state.items().len();
        assert_eq!(base, 348);

        // Non focalisé : aucune saisie.
        assert!(!state.search_push("diamond"));
        state.search_focused = true;
        assert!(state.search_push("diamond"));
        assert_eq!(state.search, "diamond");
        let items = state.items();
        assert!(!items.is_empty());
        assert!(
            items.iter().all(|&id| {
                let name = crate::minecraft_data::item_registry_name(id).unwrap_or("");
                name.contains("diamond")
            }),
            "filtre global sur le nom registry"
        );
        // Le nom affiché compte aussi (« Oak Planks »).
        state.set_search("Oak Planks".to_lowercase());
        assert!(state
            .items()
            .iter()
            .any(|&id| id == crate::minecraft_data::item_id_by_name("oak_planks").unwrap() as u16));
        // Retour arrière puis recherche vide → retour à l'onglet.
        state.set_search("diamond".to_string());
        assert!(state.search_backspace());
        assert_eq!(state.search, "diamon");
        assert!(state.search_backspace());
        assert!(state.search_backspace());
        assert_eq!(state.search, "diam");
        // Une recherche non vide bascule sur l'onglet Search ; une fois vide,
        // Search affiche l'agrégat des onglets (Vanilla `refreshSearchResults`).
        assert_eq!(state.tab, CreativeTab::AllItems);
        state.set_search(String::new());
        assert_eq!(state.items().len(), 1292);
        // Les items hors de tout onglet n'apparaissent pas non plus filtrés.
        state.set_search("bundle".to_string());
        assert!(state.items().is_empty());
        state.set_search("diamond".to_string());
        // Les variantes de peinture sont conservées dans les résultats filtrés.
        state.set_search("painting".to_string());
        assert!(state.items().len() >= 31);
        assert!(state.variants.iter().any(|v| matches!(v, Some(CreativeVariant::Painting("kebab")))));
        state.set_search(String::new());
        // Retour à une catégorie : sa liste complète, sans filtre résiduel.
        state.set_tab(CreativeTab::BuildingBlocks);
        assert_eq!(state.items().len(), base);
        // Limite de 50 caractères.
        state.set_search("x".repeat(SEARCH_MAX));
        assert!(!state.search_push("y"));
        assert_eq!(state.search.len(), SEARCH_MAX);
    }

    /// `selectTab` : le champ de recherche est vidé au changement d'onglet et
    /// focalisé uniquement sur l'onglet Search (`setVisible/setFocused`).
    #[test]
    fn switching_tabs_resets_search_focus_and_text() {
        let mut state = CreativeState::new();
        assert!(!state.search_focused, "pas de focus sur une catégorie");
        assert!(!state.search_push("diamond"));
        state.set_tab(CreativeTab::AllItems);
        assert!(state.search_focused, "Search focalise l'EditBox");
        assert!(state.search_push("diamond"));
        state.set_tab(CreativeTab::Combat);
        assert!(state.search.is_empty(), "valeur vidée en quittant Search");
        assert!(!state.search_focused);
        assert!(!state.search_push("diamond"));
        // Revenir sur Search ne restaure pas l'ancien texte.
        state.set_tab(CreativeTab::AllItems);
        assert!(state.search.is_empty());
        assert!(state.search_focused);
        // Même onglet : rien n'est vidé (`creativemodetab != p_98561_`).
        state.search_push("x");
        state.set_tab(CreativeTab::AllItems);
        assert_eq!(state.search, "x");
    }

    #[test]
    fn grid_pages_and_scroll() {
        data();
        let mut state = CreativeState::new();
        state.set_tab(CreativeTab::AllItems);
        let count = state.items().len();
        assert_eq!(count, 1292);
        let rows = state.row_count();
        assert_eq!(rows, count.div_ceil(9));
        let max = state.max_scroll();
        assert_eq!(max, rows - GRID_ROWS);
        // Première page : premier `accept` de Building Blocks (`oak_log`).
        assert_eq!(
            state.slot_item(0),
            Some(crate::minecraft_data::item_id_by_name("oak_log").unwrap() as u16)
        );
        state.scroll_by(1);
        assert_eq!(state.scroll_row, 1);
        state.scroll_by(-5);
        assert_eq!(state.scroll_row, 0, "borné en haut");
        state.scroll_by(10_000);
        assert_eq!(state.scroll_row, max, "borné en bas");
        // Dernière page : la première case correspond à l'item `max * 9`.
        let expected = state.items()[max * 9];
        assert_eq!(state.slot_item(0), Some(expected));
        // Fraction de la barre.
        state.scroll_to_fraction(0.0);
        assert_eq!(state.scroll_row, 0);
        assert_eq!(state.scroll_fraction(), 0.0);
        state.scroll_to_fraction(1.0);
        assert_eq!(state.scroll_row, max);
        assert_eq!(state.scroll_fraction(), 1.0);
        state.scroll_to_fraction(0.5);
        assert!(state.scroll_row <= max);
    }

    #[test]
    fn stacks_are_full_and_placeable_blocks_stay_blocks() {
        data();
        let stone = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let egg = crate::minecraft_data::item_id_by_name("egg").unwrap() as u16;

        let stack = creative_stack(stone, 64);
        assert!(!stack.item, "un bloc posable reste une pile de bloc");
        assert_eq!(
            stack.id,
            crate::minecraft_data::id_by_name("stone").unwrap()
        );
        assert_eq!(full_stack(stone, 1).count, 64);
        assert_eq!(full_stack(sword, 1).count, 1);
        assert_eq!(full_stack(egg, 1).count, 16);
        assert!(creative_stack(sword, 1).item, "épée = item pur");
        assert_eq!(full_stack(sword, 1).max_stack(), 1);
    }

    /// `ItemNameBlockItem` (Vanilla) : poudre de redstone, graines, nether
    /// wart… gardent leur **identité d'item** (nom + icône `textures/item`) dans
    /// l'inventaire créatif et en main, tout en posant leur bloc via
    /// `item_block_of` (culture/wire) — et ne sont plus convertis en blocs.
    #[test]
    fn item_name_block_items_keep_item_identity_and_place_block() {
        data();
        let cases = [
            ("redstone", "redstone_wire"),
            ("wheat_seeds", "wheat"),
            ("beetroot_seeds", "beetroots"),
            ("melon_seeds", "melon_stem"),
            ("pumpkin_seeds", "pumpkin_stem"),
            ("carrot", "carrots"),
            ("potato", "potatoes"),
            ("cocoa_beans", "cocoa"),
            ("nether_wart", "nether_wart"),
            ("torchflower_seeds", "torchflower_crop"),
            ("pitcher_pod", "pitcher_crop"),
        ];
        for (name, block_name) in cases {
            let item = crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
            let block = crate::minecraft_data::id_by_name(block_name).unwrap();
            let stack = creative_stack(item, 64);
            assert!(stack.item, "{name} : doit rester un item (id {})", stack.id);
            assert_eq!(stack.id, item, "{name} : id d'item conservé");
            assert_eq!(
                crate::minecraft_data::item_block_of(item),
                Some(block),
                "{name} : pose le bloc {block_name}"
            );
            assert!(
                crate::minecraft_data::item_has_icon_texture(item),
                "{name} : icône item/{} disponible",
                name
            );
            assert_eq!(
                crate::minecraft_data::item_display_name(item).is_empty(),
                false,
                "{name} : nom d'item"
            );
            let full = full_stack(item, 1);
            assert_eq!(full.count, crate::minecraft_data::item_max_stack(item));
            // En main : icône plate d'item (pas de cube de bloc).
            let mut inv = crate::inventory::Inventory::new();
            inv.slots[0] = stack;
            inv.hotbar_selected = 0;
            assert_eq!(inv.held_item_icon(), Some(item), "{name} en main");
            assert_eq!(inv.held_block_id(), 0, "{name} : pas un bloc seul");
        }
        // Un vrai BlockItem (vitre) reste une pile de bloc.
        let pane = crate::minecraft_data::item_id_by_name("glass_pane").unwrap() as u16;
        let pane_stack = creative_stack(pane, 64);
        assert!(!pane_stack.item, "la vitre reste un BlockItem");
        assert_eq!(
            pane_stack.id,
            crate::minecraft_data::id_by_name("glass_pane").unwrap()
        );
    }
    #[test]
    fn variantes_emettent_les_metadonnees_nbt_attendues() {
        use crate::minecraft_data::ItemMeta;
        assert_eq!(
            CreativeVariant::Painting("donkey_kong").item_meta(),
            Some(ItemMeta {
                painting_variant: Some("donkey_kong".to_string()),
                ..Default::default()
            })
        );
        assert_eq!(
            CreativeVariant::Light(7).item_meta(),
            Some(ItemMeta {
                block_state_level: Some(7),
                ..Default::default()
            })
        );
        assert_eq!(
            CreativeVariant::Light(15).item_meta(),
            None,
            "niveau 15 par défaut : aucun BlockStateTag"
        );
    }

}
