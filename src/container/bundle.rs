// container/bundle.rs — Sac (`BundleItem`, Minecraft Java 1.20.1, feature
// expérimentale `bundle`).
//
// Portage fidèle de `net.minecraft.world.item.BundleItem` :
//   · poids d'une pile : `getWeight(ItemStack)` = `64 / maxStackSize` (1 pour
//     une pile de 64, 4 pour 16, 64 pour un outil) ; un sac emboîté pèse
//     `4 + getContentWeight` ; une ruche/nid avec des abeilles pèse 64 ;
//   · capacité 64 (`MAX_WEIGHT`) ; `add` insère `min(count, place / weight)`
//     exemplaires dans la pile correspondante de la liste `Items` (triée par
//     `isSameItemSameTags`), la remonte en tête (`list.add(0, …)`), ou crée
//     une entrée en tête ;
//   · `removeOne` retire la première entrée entière (pas un exemplaire du
//     groupe) ; `dropContents` vide la liste et rend toutes les piles dans
//     l'ordre (`ItemStack.use` en jeu) ;
//   · un conteneur de blocs de shulker ne rentre pas dans un sac
//     (`Item.canFitInsideContainerItems` → `BlockItem` : `!ShulkerBoxBlock`).
//
// Le contenu vit dans `ItemMeta::bundle_items` (liste de `BlockEntityItem`,
// sans `Slot`), sérialisé/relu dans le tag NBT raciné `Items` par
// `ItemMeta::write_to_nbt_inner`/`from_nbt` — donc conservé aussi par
// `SavedItemMeta` et l'export Java.
//
// Écarts documentés :
//   · les entrées d'un sac dont l'identifiant n'existe pas dans le registre
//     du moteur sont retirées sans produire de pile (comme `ItemStack.of`
//     invalide côté Vanilla) ;
//   · `ItemEntity.onDestroyed` (sac détruit au feu/lave/cactus/explosion) est
//     câblé dans `App::update_items` et les explosions (`app/frame.rs`) via
//     [`destroyed_drops`] : les piles internes sont relâchées à la position du
//     sac avec `pickupDelay = 0` (`ItemUtils.onContainerDestroyed`) ;
//   · la recette expérimentale (`BundleRecipeProvider`) n'est pas dans les
//     données Prismarine par défaut ; le sac reste accessible par `/give`,
//     l'import Java et le créatif avec paquet `bundle`.

use crate::inventory::ItemStack;
use crate::minecraft_data::{BlockEntityItem, ItemMeta};

/// `BundleItem.MAX_WEIGHT` (capacité totale du sac).
pub const BUNDLE_MAX_WEIGHT: i32 = 64;
/// `BundleItem.BUNDLE_IN_BUNDLE_WEIGHT` (poids de base d'un sac emboîté).
pub const BUNDLE_IN_BUNDLE_WEIGHT: i32 = 4;
/// `BundleItem.BAR_COLOR` : `Mth.color(0.4F, 0.4F, 1.0F)` → (102, 102, 255).
pub const BUNDLE_BAR_COLOR: [f32; 4] = [102.0 / 255.0, 102.0 / 255.0, 1.0, 1.0];

/// Nom court de registre d'un sac (`Items.BUNDLE`).
pub fn is_bundle_name(name: &str) -> bool {
    name.strip_prefix("minecraft:").unwrap_or(name) == "bundle"
}

/// La pile est-elle un sac (`ItemStack.is(Items.BUNDLE)`) ?
pub fn is_bundle_stack(stack: ItemStack) -> bool {
    if stack.is_empty() || !stack.item {
        return false;
    }
    crate::minecraft_data::item_name_by_id(stack.id as u32).is_some_and(is_bundle_name)
}

/// Nom court d'une pile (item ou bloc), namespace retiré.
fn stack_short_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        let name = crate::minecraft_data::block_name(stack.id);
        (!name.is_empty() && name != "?").then_some(name)
    }
}

/// Identifiant complet (`minecraft:<nom>`) d'une pile.
fn stack_full_id(stack: ItemStack) -> Option<String> {
    stack_short_name(stack).map(|name| format!("minecraft:{name}"))
}

/// Nom court d'une entrée de sac (sans namespace).
fn entry_short_name(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Taille de pile Vanilla d'un nom de registre, dans la convention du moteur
/// (`ItemStack::max_stack` : bloc prioritaire s'il existe, sinon item pur).
fn max_stack_for_name(id: &str) -> i32 {
    let short = entry_short_name(id);
    if let Some(block) = crate::minecraft_data::id_by_name(short) {
        let size = crate::minecraft_data::stack_size(block);
        if size == 0 {
            64
        } else {
            size.min(64) as i32
        }
    } else if let Some(item) = crate::minecraft_data::item_id_by_name(short) {
        crate::minecraft_data::item_max_stack(item as u16).max(1) as i32
    } else {
        64
    }
}

/// `Item.canFitInsideContainerItems()` : tout sauf un bloc de boîte de shulker.
pub fn can_fit_inside_container(stack: ItemStack) -> bool {
    crate::world::block_entity::shulker_box::can_fit_inside_container(stack)
}

fn hive_with_bees(meta: Option<&ItemMeta>) -> bool {
    meta.is_some_and(|m| m.beehive_has_bees())
}

/// `BundleItem.getWeight(ItemStack)` pour une entrée du sac (métadonnées
/// imbriquées comprises : sac emboîté, ruche habitée).
pub fn entry_weight(entry: &BlockEntityItem) -> i32 {
    let short = entry_short_name(&entry.id);
    if is_bundle_name(short) {
        return BUNDLE_IN_BUNDLE_WEIGHT + entry.meta.as_deref().map_or(0, content_weight);
    }
    if (short == "beehive" || short == "bee_nest") && hive_with_bees(entry.meta.as_deref()) {
        return BUNDLE_MAX_WEIGHT;
    }
    (BUNDLE_MAX_WEIGHT / max_stack_for_name(&entry.id).max(1)).max(1)
}

/// `BundleItem.getWeight(ItemStack)` pour une pile vivante.
pub fn stack_weight(stack: ItemStack, meta: Option<&ItemMeta>) -> i32 {
    let Some(short) = stack_short_name(stack) else {
        return BUNDLE_MAX_WEIGHT;
    };
    if is_bundle_name(short) {
        return BUNDLE_IN_BUNDLE_WEIGHT + meta.map_or(0, content_weight);
    }
    if (short == "beehive" || short == "bee_nest") && hive_with_bees(meta) {
        return BUNDLE_MAX_WEIGHT;
    }
    (BUNDLE_MAX_WEIGHT / stack.max_stack().max(1) as i32).max(1)
}

/// `BundleItem.getContentWeight(ItemStack)` : somme des poids × quantités.
pub fn content_weight(meta: &ItemMeta) -> i32 {
    meta.bundle_items
        .iter()
        .map(|entry| entry_weight(entry) * entry.count as i32)
        .sum()
}

/// `BundleItem.getFullnessDisplay(ItemStack)` : contenu / 64.
pub fn fullness_display(meta: Option<&ItemMeta>) -> f32 {
    meta.map_or(0.0, |m| content_weight(m) as f32 / BUNDLE_MAX_WEIGHT as f32)
}

/// `BundleItem.isBarVisible(ItemStack)` : contenu non vide.
pub fn bar_visible(meta: Option<&ItemMeta>) -> bool {
    meta.is_some_and(|m| content_weight(m) > 0)
}

/// `BundleItem.getBarWidth(ItemStack)` : `min(1 + 12 × poids / 64, 13)`.
pub fn bar_width(meta: Option<&ItemMeta>) -> i32 {
    let weight = meta.map_or(0, content_weight);
    (1 + 12 * weight / BUNDLE_MAX_WEIGHT).min(13)
}

/// `BundleItem.getBarColor(ItemStack)`.
pub fn bar_color() -> [f32; 4] {
    BUNDLE_BAR_COLOR
}

/// Construit une entrée de sac depuis une pile (`ItemStack.save` : `id`,
/// `Count`, métadonnées dans `tag` — la durabilité est reportée dans `damage`).
pub fn entry_from_stack(
    stack: ItemStack,
    meta: Option<&ItemMeta>,
) -> Option<BlockEntityItem> {
    let id = stack_full_id(stack)?;
    let mut nested = meta.cloned().unwrap_or_default();
    let stack_damage = stack.damage as i32;
    if stack_damage > nested.damage {
        nested.damage = stack_damage;
    }
    let damage = nested.damage.clamp(0, u16::MAX as i32);
    let nested = (!nested.is_empty()).then(|| Box::new(nested));
    Some(BlockEntityItem {
        slot: 0,
        id,
        count: stack.count,
        damage,
        meta: nested,
        raw_tag: None,
    })
}

/// Relit une entrée de sac en pile moteur + métadonnées. `None` si
/// l'identifiant est inconnu ou la quantité nulle.
pub fn entry_to_stack(entry: &BlockEntityItem) -> Option<(ItemStack, Option<ItemMeta>)> {
    let short = entry_short_name(&entry.id);
    if short == "air" || entry.count == 0 {
        return None;
    }
    let mut stack = if let Some(block) = crate::minecraft_data::id_by_name(short) {
        ItemStack::new(block, entry.count)
    } else {
        let item = crate::minecraft_data::item_id_by_name(short)?;
        ItemStack::new_item(u16::try_from(item).ok()?, entry.count)
    };
    let mut meta = entry
        .meta
        .as_deref()
        .cloned()
        .unwrap_or_default();
    if meta.damage == 0 && entry.damage != 0 {
        meta.damage = entry.damage;
    }
    if meta.damage > 0 {
        stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
    }
    let meta = (!meta.is_empty()).then_some(meta);
    Some((stack, meta))
}

/// `BundleItem.add(ItemStack bundle, ItemStack added)` : range jusqu'à
/// `k = min(count, (64 − poids) / poidsPile)` exemplaires, retourne `k`.
/// L'entrée correspondante (`isSameItemSameTags`) est mise en tête, sinon une
/// nouvelle entrée est insérée en tête. Un sac ne fusionne jamais avec une
/// entrée de sac existante (`getMatchingItem` renvoie vide pour `Items.BUNDLE`).
pub fn add(
    meta: &mut ItemMeta,
    stack: ItemStack,
    source_meta: Option<&ItemMeta>,
) -> u8 {
    if stack.is_empty() || !can_fit_inside_container(stack) {
        return 0;
    }
    let weight = stack_weight(stack, source_meta);
    if weight <= 0 {
        return 0;
    }
    let capacity = BUNDLE_MAX_WEIGHT - content_weight(meta);
    if capacity < weight {
        return 0;
    }
    let k = (stack.count as i32).min(capacity / weight).max(0);
    if k == 0 {
        return 0;
    }
    let k = k.min(u8::MAX as i32) as u8;
    let probe = ItemStack {
        count: k,
        ..stack
    };
    let Some(mut entry) = entry_from_stack(probe, source_meta) else {
        return 0;
    };
    entry.count = k;
    let is_bundle = entry_short_name(&entry.id) == "bundle";
    if !is_bundle {
        if let Some(pos) = meta
            .bundle_items
            .iter()
            .position(|e| e.id == entry.id && e.meta == entry.meta)
        {
            let mut existing = meta.bundle_items.remove(pos);
            existing.count = existing.count.saturating_add(k);
            meta.bundle_items.insert(0, existing);
            return k;
        }
    }
    meta.bundle_items.insert(0, entry);
    k
}

/// `BundleItem.removeOne(ItemStack bundle)` : retire la première entrée
/// (pile entière) et la relit en pile moteur.
pub fn remove_one(meta: &mut ItemMeta) -> Option<(ItemStack, Option<ItemMeta>)> {
    if meta.bundle_items.is_empty() {
        return None;
    }
    let entry = meta.bundle_items.remove(0);
    entry_to_stack(&entry)
}

/// `BundleItem.dropContents` : vide le sac et rend toutes les piles dans
/// l'ordre de `Items` (la première entrée en premier).
pub fn drop_contents(meta: &mut ItemMeta) -> Vec<(ItemStack, Option<ItemMeta>)> {
    let entries = std::mem::take(&mut meta.bundle_items);
    entries
        .iter()
        .filter_map(entry_to_stack)
        .collect()
}

/// `BundleItem.onDestroyed(ItemEntity)` : un sac détruit par des dégâts
/// (feu, lave, cactus, explosion) relâche son contenu. `item_id` est
/// l'identifiant d'item de l'entité (`items.json`) ; `None` si ce n'est pas
/// un sac ou s'il est vide.
pub fn destroyed_drops(
    item_id: u16,
    meta: Option<&ItemMeta>,
) -> Vec<(ItemStack, Option<ItemMeta>)> {
    if crate::minecraft_data::item_name_by_id(item_id as u32) != Some("bundle") {
        return Vec::new();
    }
    let Some(meta) = meta else {
        return Vec::new();
    };
    if meta.bundle_items.is_empty() {
        return Vec::new();
    }
    let mut meta = meta.clone();
    drop_contents(&mut meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données prismarine requises");
    }

    fn item(name: &str, count: u8) -> ItemStack {
        ItemStack::new_item(crate::minecraft_data::item_id_by_name(name).expect(name) as u16, count)
    }

    fn block(name: &str, count: u8) -> ItemStack {
        ItemStack::new(crate::minecraft_data::id_by_name(name).expect(name), count)
    }

    #[test]
    fn poids_vanilla_et_capacite() {
        data();
        // Bloc de pierre (64) : poids 1 ; outil (1) : poids 64 ; œuf (16) : 4.
        assert_eq!(stack_weight(block("stone", 1), None), 1);
        assert_eq!(stack_weight(item("diamond_pickaxe", 1), None), 64);
        assert_eq!(stack_weight(item("egg", 1), None), 4);
        // Sac emboîté : 4 + contenu.
        let mut inner = ItemMeta::new();
        assert_eq!(add(&mut inner, block("stone", 10), None), 10);
        assert_eq!(stack_weight(item("bundle", 1), Some(&inner)), 4 + 10);
        assert_eq!(content_weight(&inner), 10);
        assert!((fullness_display(Some(&inner)) - 10.0 / 64.0).abs() < 1e-6);
    }

    #[test]
    fn ajout_fusion_ordre_et_retrait() {
        data();
        let mut meta = ItemMeta::new();
        assert_eq!(add(&mut meta, block("stone", 10), None), 10);
        assert_eq!(add(&mut meta, block("dirt", 5), None), 5);
        assert_eq!(add(&mut meta, block("stone", 5), None), 5);
        // Fusion : pierre = 15, remontée en tête ; terre reste derrière.
        assert_eq!(meta.bundle_items.len(), 2);
        assert_eq!(meta.bundle_items[0].id, "minecraft:stone");
        assert_eq!(meta.bundle_items[0].count, 15);
        assert_eq!(meta.bundle_items[1].id, "minecraft:dirt");
        assert_eq!(meta.bundle_items[1].count, 5);
        // Un outil (poids 64) ne rentre pas : 20 + 64 > 64.
        assert_eq!(add(&mut meta, item("diamond_pickaxe", 1), None), 0);
        // removeOne retire toute l'entrée de tête.
        let (stack, _) = remove_one(&mut meta).expect("pierre retirée");
        assert_eq!(stack.count, 15);
        assert_eq!(stack_short_name(stack), Some("stone"));
        assert_eq!(meta.bundle_items.len(), 1);
    }

    #[test]
    fn capacite_tronquee_et_shulker_refuse() {
        data();
        let mut meta = ItemMeta::new();
        assert_eq!(add(&mut meta, block("stone", 60), None), 60);
        // Plus que 4 de place : on ne range que 4.
        assert_eq!(add(&mut meta, block("dirt", 10), None), 4);
        assert_eq!(content_weight(&meta), 64);
        assert!(bar_visible(Some(&meta)));
        assert_eq!(bar_width(Some(&meta)), 13);
        // Boîte de shulker : `canFitInsideContainerItems` faux.
        let shulker = block("shulker_box", 1);
        assert!(!can_fit_inside_container(shulker));
        assert_eq!(add(&mut ItemMeta::new(), shulker, None), 0);
    }

    #[test]
    fn ruche_habituee_pese_64() {
        data();
        let mut hive_meta = ItemMeta::new();
        hive_meta.beehive_bees_nbt = Some("0a00000000".to_string()); // compound, pas une liste
        assert!(!hive_meta.beehive_has_bees());
        let empty_list = {
            let tag = mc_anvil::nbt::Tag::List {
                elem_type: 10,
                items: Vec::new(),
            };
            hex(&tag)
        };
        hive_meta.beehive_bees_nbt = Some(empty_list);
        assert!(!hive_meta.beehive_has_bees());
        let one_bee = {
            let tag = mc_anvil::nbt::Tag::List {
                elem_type: 10,
                items: vec![mc_anvil::nbt::Tag::Compound(vec![(
                    "id".to_string(),
                    mc_anvil::nbt::Tag::String("minecraft:bee".to_string()),
                )])],
            };
            hex(&tag)
        };
        hive_meta.beehive_bees_nbt = Some(one_bee);
        assert!(hive_meta.beehive_has_bees());
        let hive = block("beehive", 1);
        assert_eq!(stack_weight(hive, Some(&hive_meta)), 64);
    }

    fn hex(tag: &mc_anvil::nbt::Tag) -> String {
        let bytes = mc_anvil::nbt::write(&mc_anvil::nbt::Root::new(tag.clone()));
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn drop_contents_rend_les_piles_dans_l_ordre() {
        data();
        let mut meta = ItemMeta::new();
        add(&mut meta, block("stone", 3), None);
        add(&mut meta, block("dirt", 2), None);
        let dropped = drop_contents(&mut meta);
        assert_eq!(dropped.len(), 2);
        assert_eq!(stack_short_name(dropped[0].0), Some("dirt"));
        assert_eq!(stack_short_name(dropped[1].0), Some("stone"));
        assert!(meta.bundle_items.is_empty());
        assert!(!bar_visible(Some(&meta)));
    }

    #[test]
    fn nbt_racine_items_aller_retour_et_imbrication() {
        data();
        let mut inner = ItemMeta::new();
        assert_eq!(add(&mut inner, block("dirt", 8), None), 8);
        let mut outer = ItemMeta::new();
        // Sac emboîté (poids 4 + 8) puis pierre : l'ordre d'insertion est tête.
        assert_eq!(
            add(&mut outer, item("bundle", 1), Some(&inner)),
            1
        );
        assert_eq!(add(&mut outer, block("stone", 4), None), 4);
        let tag = outer.to_nbt_for_item("bundle");
        assert!(matches!(tag.get("Items"), Some(mc_anvil::nbt::Tag::List { .. })));
        let back = ItemMeta::from_nbt(&tag);
        assert_eq!(back.bundle_items.len(), 2);
        assert_eq!(back.bundle_items[0].id, "minecraft:stone");
        assert_eq!(back.bundle_items[1].id, "minecraft:bundle");
        let nested_bundle = back.bundle_items[1].meta.as_deref().expect("sac imbriqué");
        assert_eq!(nested_bundle.bundle_items.len(), 1);
        assert_eq!(nested_bundle.bundle_items[0].id, "minecraft:dirt");
        // Épée enchantée + usée dans un sac (poids d'un outil = 64, seule
        // dans le sac) : métadonnées imbriquées préservées.
        let sword = item("diamond_sword", 1);
        let mut sword_meta = ItemMeta::new();
        assert!(sword_meta.add("sharpness", 5));
        let damaged = ItemStack {
            damage: 7,
            ..sword
        };
        let mut armed = ItemMeta::new();
        assert_eq!(add(&mut armed, damaged, Some(&sword_meta)), 1);
        let tag = armed.to_nbt_for_item("bundle");
        let back = ItemMeta::from_nbt(&tag);
        assert_eq!(back.bundle_items.len(), 1);
        assert_eq!(back.bundle_items[0].id, "minecraft:diamond_sword");
        let nested = back.bundle_items[0].meta.as_deref().expect("NBT de l'épée");
        assert_eq!(nested.damage, 7);
        assert_eq!(nested.level("sharpness"), 5);
        // Sac vidé : la clé `Items` disparaît même si un autre tag (nom) reste.
        let mut emptied = outer.clone();
        drop_contents(&mut emptied);
        emptied.custom_name = Some("Sac".to_string());
        let tag = emptied.to_nbt_for_item("bundle");
        assert!(tag.get("Items").is_none());
        let back = ItemMeta::from_nbt(&tag);
        assert!(back.bundle_items.is_empty());
        assert_eq!(back.custom_name.as_deref(), Some("Sac"));
    }

    #[test]
    fn icone_remplie_et_infobulle_fullness() {
        data();
        let id = crate::minecraft_data::item_id_u16("bundle").expect("bundle");
        let mut meta = ItemMeta::new();
        add(&mut meta, block("stone", 1), None);
        assert_eq!(
            crate::render::item_atlas::item_icon_for_state(id, Some(&meta), false, 0, 0, 25),
            "minecraft_textures_item_bundle_filled"
        );
        assert_eq!(
            crate::render::item_atlas::item_icon_for_state(id, None, false, 0, 0, 25),
            crate::minecraft_data::item_icon(id)
        );
        let lines = crate::ui::tooltip::item_lines(item("bundle", 1), Some(&meta));
        assert!(
            lines.iter().any(|l| l.text == "1/64"),
            "ligne item.minecraft.bundle.fullness attendue : {lines:?}"
        );
        let empty_lines = crate::ui::tooltip::item_lines(item("bundle", 1), None);
        assert!(empty_lines.iter().any(|l| l.text == "0/64"), "{empty_lines:?}");
    }

    #[test]
    fn sac_detruit_relache_son_contenu() {
        data();
        let bundle_id = crate::minecraft_data::item_id_u16("bundle").expect("bundle");
        let mut meta = ItemMeta::new();
        add(&mut meta, block("stone", 7), None);
        let drops = destroyed_drops(bundle_id, Some(&meta));
        assert_eq!(drops.len(), 1);
        assert_eq!(stack_short_name(drops[0].0), Some("stone"));
        assert_eq!(drops[0].0.count, 7);
        assert!(destroyed_drops(bundle_id, None).is_empty());
        assert!(destroyed_drops(
            crate::minecraft_data::item_id_u16("stick").unwrap(),
            Some(&meta)
        )
        .is_empty());
    }

    #[test]
    fn barre_et_plein_vide() {
        data();
        assert!(!bar_visible(None));
        assert_eq!(bar_width(None), 1);
        let mut meta = ItemMeta::new();
        add(&mut meta, block("stone", 32), None);
        assert!(bar_visible(Some(&meta)));
        assert_eq!(bar_width(Some(&meta)), 1 + 12 * 32 / 64);
        assert_eq!(bar_color(), BUNDLE_BAR_COLOR);
    }
}
