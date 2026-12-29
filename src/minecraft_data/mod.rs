// minecraft_data - Intégration des données Minecraft (Prismarine / minecraft-data)
//
// Charge les registres JSON extraits du jeu (projet PrismarineJS) et les expose :
//   - blocks.json               : 1003 blocs (IDs officiels = index du tableau)
//   - blockCollisionShapes.json : hitboxes exactes (boîtes 0..1)
//   - blockLoot.json            : tables de drop (probabilités)
//   - items.json                : 1255 items (id <-> nom)
//   - recipes.json              : 2409 recettes façonnées/sans forme (format
//                                 Prismarine compact, sans tags) — registre
//                                 historique conservé tel quel
//
// S'y ajoute le registre **Vanilla complet** (`vanilla/recipes.json` +
// `vanilla/item_tags.json`, extraits du client.jar 1.20.1) :
//   - 1174 recettes typées par catégorie : façonnées, sans forme, fonte,
//     grillage, fumage, feu de camp, taille de pierre, forge, trim, spéciales ;
//   - 99 tags d'items résolus (`planks`, `logs`, `coals`…) utilisables comme
//     ingrédients ;
//   - API de correspondance : `match_crafting`, `match_shapeless`,
//     `smelting_result`, `stonecutting_result`, `smithing_transform_result`…
//   - compteurs par catégorie : `recipe_counts()`.
//
// Les **datapacks** de monde (`<monde>/datapacks/`) peuvent surcharger ces
// registres en mémoire via `apply_world_datapacks` : recettes, tables de butin
// et tags d'items. L'ordre suit `level.dat` `DataPacks.Enabled` (sinon l'ordre
// alphabétique) ; un pack appliqué plus tard gagne. L'état global est remis à
// Vanilla à chaque appel, donc changer de monde efface les surcharges.
//
// Les IDs moteur = IDs officiels Prismarine (0..1002).
//
// Découpage :
//   - `types`   : structures résolues (BlockInfo, DropEntry, Recipe)
//   - `load`    : lecture/parsing des JSON Prismarine + `init()`
//   - `recipes` : registre Vanilla complet (recettes + tags) et correspondance
//   - `loot`    : tables de butin Vanilla 1.20.1 (coffres, blocs, entités…)
//   - `access`  : accesseurs publics sur les registres chargés
//   - `advancements` : advancements Vanilla 1.20.1 (arbres, critères, icônes)
//   - `items`   : registre d'items complet (noms, icônes, piles, blocs)

mod access;
mod advancements;
pub mod datapack;
mod enchant;
mod food_effects;
mod item_meta;
mod items;
mod load;
pub mod loot;
mod recipes;
pub mod resource_pack;
mod trades;
mod types;

pub use access::{
    all_recipe_results, block_by_id, block_count, block_info, block_name, collision_boxes,
    collision_boxes_for_state, diggable, display_name, drops, hardness, id_by_name, is_fluid,
    item_count, item_id_by_name,
    item_id_u16, item_name_by_id, lang, lang_exists, material, recipe_count, recipes_for,
    recipes_for_block, stack_size,
};
pub use advancements::{
    advancement_registry, init_advancements, resolve_icon, texture_atlas_name, AdvancementDef,
    AdvancementRegistry, DisplayInfo, Frame, Rewards, TextComponent, ADVANCEMENTS_DIR,
};
pub use datapack::{
    apply_world_datapacks, apply_world_datapacks_selected, discover_datapacks,
    discover_datapacks_in_dir, is_safe_relative_path,
    is_valid_namespace, safe_join, Datapack, DatapackApplyIssue, DatapackApplyKind,
    DatapackApplyReport, DatapackCounts, DatapackOverride, DatapackPriority, DatapackScan,
    PackError, PackIssue, PackMeta, PackSource, PACK_FORMAT_1_20_1,
};
pub use enchant::{
    all_enchantments, are_compatible, can_enchant, enchantment, enchantment_power, get_max_cost, get_min_cost,
    max_level, min_cost, Enchantment, ENCHANTMENTS_PATH,
};
pub use food_effects::{clears_effects, food_effects, FoodEffect};
pub use item_meta::{
    component_json_text, component_plain_text, hex_to_tag, instant_effect_values,
    mob_effect_color, mob_effect_id, mob_effect_is_instant, mob_effect_name,
    potion_base_effects, potion_effects_color, potion_is_empty, tag_to_hex, ArmorTrim,
    BannerPatternInstance, BlockEntityItem, BucketTag, ChargedProjectile, EnchantmentInstance,
    FireworkExplosion, FireworkShape, Fireworks, ItemMeta, PotionEffectInstance, StewEffect,
    EMPTY_POTION_COLOR, NO_EFFECT_POTION_COLOR,
};
pub use items::{
    all_item_ids, item_block_item_of, item_block_of, item_display_name, item_for_block, item_has_icon_texture,
    item_icon, item_icon_texture, item_info, item_max_stack, item_registry_len, item_registry_name,
    ItemInfo, ITEM_ICON_FALLBACK,
};
pub use load::{active_locale, init, set_locale};
pub use loot::{LootContext, LootCounts, LootDrop, TableType};
pub use recipes::{
    blasting_result, book_recipes, campfire_result, cooking_result, indexed_item_count, loaded,
    match_any_crafting, match_any_crafting_ref, match_crafting, match_crafting_in, match_crafting_recipe, match_shapeless,
    match_shapeless_in, match_shapeless_recipe, recipe_by_id, recipe_counts,
    recipes_with_ingredient, registry,
    smelting_result, smithing_transform_result, smithing_trim_matches, smoking_result,
    stack_for_item, stack_item_id, stonecutting_result, tag_items, CookingBookCategory,
    CookingKind, CookingRecipe, CraftResult, CraftingBookCategory, Ingredient, RecipeCategory,
    RecipeCounts, RecipeRef, RecipeRegistry, ShapedRecipe, ShapelessRecipe,
    SmithingTransformRecipe, SmithingTrimRecipe, SpecialRecipe, StonecuttingRecipe, TagDef,
};
pub use resource_pack::{
    discover_resource_packs, discover_resource_packs_in, ResourcePack, ResourcePackScan,
};
pub use trades::{
    add_target_decoration, apply_map_decorations, item_stack_from_nbt,
    item_stack_meta_from_nbt, item_stack_to_nbt, item_stack_to_nbt_with_meta,
    merchant_offer_from_nbt, merchant_offer_to_nbt, merchant_offers_to_nbt,
    parse_merchant_offers, trades_added_at_level, trades_for, trades_for_type, treasure_map_tag,
    wandering_trader_trades, MerchantOfferEntry, Profession, TradeOffer, TradeSellTag,
    TreasureMapKind, VillagerData, MAX_LEVEL as MAX_VILLAGER_LEVEL,
};
pub use types::{BlockInfo, DropEntry, Recipe};
