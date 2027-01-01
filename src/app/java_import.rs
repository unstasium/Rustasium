//! Import M2 : block entities et joueur Java vers l'état runtime du moteur.
//!
//! Ce module est volontairement isolé : il convertit les vues typées
//! (`JavaBlockEntity`, `JavaPlayerState`) en `BlockEntity`/`Inventory` sans
//! toucher au format de sauvegarde. Le monde Java reste en lecture seule.

use mc_anvil::nbt::Tag;
use std::collections::{HashMap, HashSet};

use crate::chatscreen;
use crate::entity::registry::MobKind;
use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::world::block_entity::{
    self, BarrelState, BeaconState, BlockEntity, BlockEntityKind, CampfireState, ChestState,
    ChiseledBookShelfState, ConduitState, DispenserState, HopperState, PotDecorations,
    ShulkerBoxState, SpawnerState,
};
use crate::container::brewing::{
    has_long, has_strong, BrewedPotion, BrewingState, PotionForm, PotionKind, PotionVariant,
};
use crate::world::java_block_entities::{JavaBeKind, JavaBlockEntity};
use crate::world::java_item::{engine_slot_from_java, java_slot_from_engine, JavaItemStack};
use crate::world::java_player::JavaPlayerState;
use crate::world::poi::PoiType;
use crate::App;

/// Convertit une pile Java (`minecraft:diamond`, `Count`, `Damage`) en pile
/// moteur. Les blocs gardent leur id de bloc ; les items purs leur id d'item.
fn item_stack(item: &JavaItemStack) -> Option<ItemStack> {
    let count = item.count.min(u8::MAX as u32) as u8;
    if count == 0 {
        return None;
    }
    let name = item.id.strip_prefix("minecraft:").unwrap_or(&item.id);
    let damage = item.damage.max(0).min(u16::MAX as i32) as u16;
    if let Some(block) = crate::minecraft_data::id_by_name(name) {
        let mut stack = ItemStack::new(block, count);
        stack.damage = damage;
        Some(stack)
    } else {
        let id =
            crate::minecraft_data::item_id_by_name(name).and_then(|id| u16::try_from(id).ok())?;
        let mut stack = ItemStack::new_item(id, count);
        stack.damage = damage;
        Some(stack)
    }
}

/// Métadonnées NBT d'une pile Java : le compound `tag` de l'item
/// (enchantements, nom, `Damage`, `Trim`, `RepairCost`, champs inconnus).
/// Le `Damage` de haut niveau (écrit par certaines versions/outils) sert de
/// repli si le tag n'en porte pas.
fn item_meta(item: &JavaItemStack) -> Option<ItemMeta> {
    let tag = item.raw.get("tag").unwrap_or(&item.raw);
    let mut meta = ItemMeta::from_nbt(tag);
    if meta.damage == 0 && item.damage > 0 {
        meta.damage = item.damage;
    }
    (!meta.is_empty()).then_some(meta)
}

/// Écrit les métadonnées connues dans le `tag` imbriqué du compound d'item
/// Java, en **préservant** tous les autres champs (lore, attributs,
/// `CustomModelData`, champs de mods…).
fn write_item_meta(item_tag: &mut Tag, meta: &ItemMeta) {
    let mut tag = match item_tag.get("tag") {
        Some(Tag::Compound(_)) => item_tag.get("tag").cloned().unwrap_or(Tag::End),
        _ => Tag::Compound(Vec::new()),
    };
    let short_id = item_tag
        .get("id")
        .and_then(Tag::as_str)
        .map(|id| id.strip_prefix("minecraft:").unwrap_or(id))
        .unwrap_or("");
    meta.write_to_nbt_for_item(&mut tag, short_id);
    if matches!(&tag, Tag::Compound(v) if v.is_empty()) {
        item_tag.remove("tag");
    } else {
        item_tag.set("tag", tag);
    }
}

fn fill_slots(slots: &mut [ItemStack], items: &[JavaItemStack]) {
    for item in items {
        let slot = item.slot.max(0) as usize;
        if let Some(target) = slots.get_mut(slot) {
            if let Some(stack) = item_stack(item) {
                *target = stack;
            }
        }
    }
}

/// Métadonnées par slot d'un conteneur Java (index = `Slot` Java).
fn slot_metas(len: usize, items: &[JavaItemStack]) -> Vec<Option<ItemMeta>> {
    let mut metas = vec![None; len];
    for item in items {
        let slot = item.slot.max(0) as usize;
        if slot < len {
            metas[slot] = item_meta(item);
        }
    }
    metas
}

/// Conserve le compound `tag` brut de chaque pile Java par slot
/// (`block_entity::raw_item_meta_at`), pour que les champs inconnus
/// (`lore`, `CustomModelData`, attributs…) survivent au chargement runtime
/// puis à l'export Java / à la sauvegarde native (`SavedStack.meta`).
fn store_slot_raws(pos: (i32, i32, i32), items: &[JavaItemStack]) {
    for item in items {
        let Ok(slot) = usize::try_from(item.slot) else {
            continue;
        };
        if slot >= 256 {
            continue;
        }
        let raw = item
            .raw
            .get("tag")
            .filter(|t| t.as_compound().is_some())
            .cloned();
        if let Some(raw) = raw {
            crate::world::block_entity::set_raw_item_meta(pos, slot, raw);
        }
    }
}

// ─────────────────────────── Sérialisation Java (export) ────────────────────

fn stack_name(stack: &ItemStack) -> Option<&'static str> {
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

/// `tag` imbriqué brut d'une pile (`raw_item_meta_at`) : soit un compound
/// `ItemStack` complet (`id`/`tag`), soit directement le compound de
/// métadonnées. Le résultat est le compound `tag` de l'item (ou `None` s'il
/// ne correspond pas à cette pile).
fn nested_tag_for(raw: &Tag, name: &str) -> Option<Tag> {
    let expected = format!("minecraft:{name}");
    match raw.get("id").and_then(Tag::as_str) {
        Some(id) => (id == expected)
            .then(|| {
                raw.get("tag")
                    .filter(|tag| tag.as_compound().is_some())
                    .cloned()
            })
            .flatten(),
        None => raw
            .as_compound()
            .is_some()
            .then(|| raw.clone()),
    }
}

/// `ItemStack.save` d'une pile sans compound d'origine connu : `id`, `Count`,
/// `Slot`, et `tag` imbriqué (base brute éventuelle + `Damage`). L'ancien
/// `Damage` de haut niveau est aussi conservé en repli de compatibilité.
fn stack_nbt(
    stack: &ItemStack,
    slot: usize,
    damage: i32,
    base_nested: Option<Tag>,
) -> Option<Tag> {
    let name = stack_name(stack)?;
    let mut entries = vec![
        ("id".to_string(), Tag::String(format!("minecraft:{name}"))),
        ("Count".to_string(), Tag::Byte(stack.count.min(127) as i8)),
        ("Slot".to_string(), Tag::Byte(slot as i8)),
    ];
    if damage != 0 {
        entries.push(("Damage".to_string(), Tag::Int(damage)));
    }
    let mut nested = base_nested
        .filter(|tag| tag.as_compound().is_some())
        .unwrap_or_else(|| Tag::Compound(Vec::new()));
    if damage != 0 {
        nested.set("Damage", Tag::Int(damage));
    } else {
        nested.remove("Damage");
    }
    if matches!(&nested, Tag::Compound(entries) if !entries.is_empty()) {
        entries.push(("tag".to_string(), nested));
    }
    Some(Tag::Compound(entries))
}

fn items_nbt(slots: &[ItemStack], original: Option<&Tag>, pos: (i32, i32, i32)) -> Tag {
    let original_items = original
        .and_then(|t| t.get("Items"))
        .and_then(|t| t.as_list());
    // `Some` = table latérale connue (import/fermeture) ; `None` = aucun NBT
    // moteur, on préserve alors le brut d'origine tel quel.
    let metas = crate::container::block_entity_meta_at(pos);
    let damage_of = |slot: usize, stack: &ItemStack| -> i32 {
        metas
            .as_ref()
            .and_then(|m| m.get(slot))
            .and_then(|m| m.as_ref())
            .map(|m| if m.damage != 0 { m.damage } else { stack.damage as i32 })
            .unwrap_or(stack.damage as i32)
    };
    let slot_of = |item: &Tag| -> Option<i32> {
        item.get("Slot").and_then(|t| match t {
            Tag::Byte(v) => Some(*v as i32),
            Tag::Short(v) => Some(*v as i32),
            Tag::Int(v) => Some(*v),
            _ => None,
        })
    };
    let mut items = Vec::new();
    for (slot, stack) in slots.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let meta = metas
            .as_ref()
            .and_then(|m| m.get(slot))
            .and_then(|m| m.as_ref());
        // Pile inchangée (même id au même slot) : on garde son NBT brut
        // (enchantements, nom, lore…), seuls Count/Slot/Damage et les champs
        // connus du `tag` sont mis à jour.
        if let Some(raw) = original_items
            .and_then(|list| list.iter().find(|item| slot_of(item) == Some(slot as i32)))
        {
            if let (Some(name), Some(id)) =
                (stack_name(stack), raw.get("id").and_then(|t| t.as_str()))
            {
                if id == format!("minecraft:{name}") {
                    let mut tag = raw.clone();
                    if tag.as_compound().is_some() {
                        tag.set("Count", Tag::Byte(stack.count.min(127) as i8));
                        tag.set("Slot", Tag::Byte(slot as i8));
                        let damage = damage_of(slot, stack);
                        if damage != 0 {
                            tag.set("Damage", Tag::Int(damage));
                        } else {
                            tag.remove("Damage");
                        }
                        if let Some(meta) = meta {
                            let mut meta = meta.clone();
                            meta.damage = damage;
                            write_item_meta(&mut tag, &meta);
                        }
                        items.push(tag);
                        continue;
                    }
                }
            }
        }
        let damage = damage_of(slot, stack);
        let name = stack_name(stack).unwrap_or("");
        let base_nested = crate::world::block_entity::raw_item_meta_at(pos, slot)
            .and_then(|raw| nested_tag_for(&raw, name));
        if let Some(mut tag) = stack_nbt(stack, slot, damage, base_nested) {
            if let Some(meta) = meta {
                let mut meta = meta.clone();
                meta.damage = damage;
                write_item_meta(&mut tag, &meta);
            }
            items.push(tag);
        }
    }
    Tag::List {
        elem_type: 10,
        items,
    }
}

/// Base d'un compound : repart du NBT original si l'id correspond (préservation
/// des champs inconnus : `CustomName`, `LootTableSeed`, etc.), puis met à jour
/// `id`/`x`/`y`/`z`. Les champs gérés sont retirés avant réécriture.
fn merged_base(id: &str, original: Option<&Tag>, x: i32, world_y: i32, z: i32) -> Tag {
    let same_id = original.and_then(|t| t.get("id")).and_then(|t| t.as_str()) == Some(id);
    let mut tag = if same_id {
        original.cloned().unwrap_or_else(|| Tag::Compound(vec![]))
    } else {
        Tag::Compound(vec![])
    };
    tag.set("id", Tag::String(id.to_string()));
    tag.set("x", Tag::Int(x));
    tag.set("y", Tag::Int(world_y));
    tag.set("z", Tag::Int(z));
    tag.remove("Items");
    tag.remove("LootTable");
    tag.remove("LootTableSeed");
    tag
}

/// `RandomizableContainerBlockEntity.trySaveLootTable` : `LootTable` (id
/// complet) et, si non nulle, `LootTableSeed` (retiré s'il vaut 0).
fn write_loot_fields(tag: &mut Tag, index: u16, seed: i64) {
    if let Some(name) = crate::minecraft_data::loot::table_name(index) {
        tag.set("LootTable", Tag::String(format!("minecraft:{name}")));
    }
    if seed != 0 {
        tag.set("LootTableSeed", Tag::Long(seed));
    } else {
        tag.remove("LootTableSeed");
    }
}

fn mob_name(kind: MobKind) -> String {
    let name = kind.name();
    if name.starts_with("minecraft:") {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    }
}

/// Compound `listener` (`VibrationSystem.Data`) d'un capteur/hurleur sculk.
///
/// Le moteur ne modélise pas la vibration en cours (`VibrationInfo`) ni le
/// sélecteur : quand le NBT d'origine en porte un, il est **conservé tel quel**
/// (aucun champ inventé, `event_delay` inclus). Pour un bloc créé sans NBT
/// d'origine, on écrit le minimum valide du codec Vanilla
/// (`selector: { tick: -1L }`, `event_delay`) — un simple `event_delay` serait
/// refusé par `VibrationSystem.Data.CODEC` (`selector` est requis).
fn sculk_listener(original: Option<&Tag>, travel_ticks: i32) -> Tag {
    if let Some(Tag::Compound(entries)) = original.and_then(|t| t.get("listener")) {
        return Tag::Compound(entries.clone());
    }
    let mut listener = Tag::Compound(vec![(
        "selector".to_string(),
        Tag::Compound(vec![("tick".to_string(), Tag::Long(-1))]),
    )]);
    listener.set("event_delay", Tag::Int(travel_ticks.max(0)));
    listener
}

/// Nom court de registre Vanilla (`Potions` 1.20.1) d'une potion moteur.
fn potion_base_name(kind: PotionKind) -> &'static str {
    match kind {
        PotionKind::Water => "water",
        PotionKind::Mundane => "mundane",
        PotionKind::Thick => "thick",
        PotionKind::Awkward => "awkward",
        PotionKind::NightVision => "night_vision",
        PotionKind::Invisibility => "invisibility",
        PotionKind::Leaping => "leaping",
        PotionKind::Slowness => "slowness",
        PotionKind::Swiftness => "swiftness",
        PotionKind::Healing => "healing",
        PotionKind::Harming => "harming",
        PotionKind::Poison => "poison",
        PotionKind::Regeneration => "regeneration",
        PotionKind::FireResistance => "fire_resistance",
        PotionKind::WaterBreathing => "water_breathing",
        PotionKind::Strength => "strength",
        PotionKind::Weakness => "weakness",
        PotionKind::Luck => "luck",
        PotionKind::SlowFalling => "slow_falling",
        PotionKind::TurtleMaster => "turtle_master",
    }
}

/// Nom Vanilla écrit dans `Item.tag.Potion` (`Potions.register`), variante
/// `long_`/`strong_` seulement si elle existe (sinon potion de base).
fn potion_java_name(potion: BrewedPotion) -> String {
    let base = potion_base_name(potion.kind);
    match potion.variant {
        PotionVariant::Normal => base.to_string(),
        PotionVariant::Long if has_long(potion.kind) => format!("long_{base}"),
        PotionVariant::Strong if has_strong(potion.kind) => format!("strong_{base}"),
        _ => base.to_string(),
    }
}

/// Potion moteur d'une pile Java de fioles (`potion` / `splash_potion` /
/// `lingering_potion` + `tag.Potion`). `None` si l'item n'est pas une potion
/// ou si l'identifiant Vanilla est inconnu (`Potions.EMPTY` n'a pas
/// d'équivalent moteur ; écart documenté).
fn potion_from_java_item(item: &JavaItemStack) -> Option<BrewedPotion> {
    let short = item.id.strip_prefix("minecraft:").unwrap_or(&item.id);
    let form = match short {
        "potion" => PotionForm::Drink,
        "splash_potion" => PotionForm::Splash,
        "lingering_potion" => PotionForm::Lingering,
        _ => return None,
    };
    // `PotionUtils.getPotion` : `tag.getString("Potion")` ; absent = EMPTY.
    let raw_name = item
        .raw
        .get("tag")
        .and_then(|t| t.get("Potion"))
        .and_then(Tag::as_str)
        .unwrap_or("water");
    let name = raw_name.strip_prefix("minecraft:").unwrap_or(raw_name);
    let (variant, base) = if let Some(rest) = name.strip_prefix("long_") {
        (PotionVariant::Long, rest)
    } else if let Some(rest) = name.strip_prefix("strong_") {
        (PotionVariant::Strong, rest)
    } else {
        (PotionVariant::Normal, name)
    };
    let kind = match base {
        "water" => PotionKind::Water,
        "mundane" => PotionKind::Mundane,
        "thick" => PotionKind::Thick,
        "awkward" => PotionKind::Awkward,
        "night_vision" => PotionKind::NightVision,
        "invisibility" => PotionKind::Invisibility,
        "leaping" => PotionKind::Leaping,
        "slowness" => PotionKind::Slowness,
        "swiftness" => PotionKind::Swiftness,
        "healing" => PotionKind::Healing,
        "harming" => PotionKind::Harming,
        "poison" => PotionKind::Poison,
        "regeneration" => PotionKind::Regeneration,
        "fire_resistance" => PotionKind::FireResistance,
        "water_breathing" => PotionKind::WaterBreathing,
        "strength" => PotionKind::Strength,
        "weakness" => PotionKind::Weakness,
        "luck" => PotionKind::Luck,
        "slow_falling" => PotionKind::SlowFalling,
        "turtle_master" => PotionKind::TurtleMaster,
        _ => return None,
    };
    if variant == PotionVariant::Long && !has_long(kind) {
        return None;
    }
    if variant == PotionVariant::Strong && !has_strong(kind) {
        return None;
    }
    Some(BrewedPotion {
        kind,
        variant,
        form,
    })
}

/// Compound `ItemStack` d'un slot d'alambic Java (`Slot`, `id`, `Count`,
/// `tag`) : réutilise `brushable::item_stack_to_anvil` avec les métadonnées
/// complètes de l'état (`Potion`, `CustomPotionEffects`, `CustomPotionColor`,
/// et `ItemMeta` de l'ingrédient/carburant).
fn brewing_slot_stack_nbt(
    slot: usize,
    stack: ItemStack,
    meta: Option<&ItemMeta>,
    original: Option<&Tag>,
) -> Tag {
    let mut item = crate::world::block_entity::brushable::item_stack_to_anvil(
        &stack, meta, original,
    );
    item.set("Slot", Tag::Byte(slot as i8));
    item
}

/// Compound `ItemStack` brut d'un slot `Items` (`Slot` Byte/Short/Int).
fn java_item_at_slot(original: Option<&Tag>, slot: usize) -> Option<&Tag> {
    original?
        .get("Items")
        .and_then(Tag::as_list)?
        .iter()
        .find(|item| {
            item.get("Slot").and_then(|t| match t {
                Tag::Byte(v) => Some(*v as i32),
                Tag::Short(v) => Some(*v as i32),
                Tag::Int(v) => Some(*v),
                _ => None,
            }) == Some(slot as i32)
        })
}

/// Sérialise un alambic (`BrewingStandBlockEntity.saveAdditional`) : `Items`
/// (5 slots : `0..=2` fioles, `3` ingrédient, `4` carburant), `BrewTime`
/// (Short) et `Fuel` (Byte). Le compound brut d'origine est cloné
/// (`merged_base`) pour préserver `CustomName` et tout champ inconnu.
fn brewing_stand_nbt(
    pos: (i32, i32, i32),
    state: &BrewingState,
    original: Option<&Tag>,
) -> Tag {
    let (x, y, z) = pos;
    let world_y = y - 64;
    let original = original.filter(|t| t.as_compound().is_some());
    let mut tag = merged_base("minecraft:brewing_stand", original, x, world_y, z);

    let mut items: Vec<Tag> = Vec::new();
    for slot in 0..5 {
        let stack = state.slot_stack(slot);
        if stack.is_empty() {
            continue;
        }
        let meta = state.slot_meta(slot);
        let raw = java_item_at_slot(original, slot);
        items.push(brewing_slot_stack_nbt(slot, stack, meta.as_ref(), raw));
    }
    items.sort_by_key(|item| {
        item.get("Slot").map_or(i32::MAX, |t| match t {
            Tag::Byte(v) => *v as i32,
            Tag::Short(v) => *v as i32,
            Tag::Int(v) => *v,
            _ => i32::MAX,
        })
    });
    tag.set(
        "Items",
        Tag::List {
            elem_type: 10,
            items,
        },
    );
    tag.set(
        "BrewTime",
        Tag::Short(state.brew_time.min(i16::MAX as u32) as i16),
    );
    tag.set("Fuel", Tag::Byte(state.fuel_uses.min(127) as i8));
    // `BaseContainerBlockEntity.saveAdditional` : `Lock` (verrou latéral de
    // l'alambic, durable).
    tag.remove("Lock");
    if let Some(lock) = crate::world::block_entity::side_lock_code(pos) {
        lock.add_to_anvil(&mut tag);
    }
    // `BaseContainerBlockEntity.saveAdditional` : `CustomName` de la table
    // latérale (absent = pas de nom personnalisé).
    match crate::world::block_entity::container_custom_name(pos) {
        Some(name) => {
            tag.set(
                "CustomName",
                Tag::String(crate::minecraft_data::component_json_text(&name)),
            );
        }
        None => {
            tag.remove("CustomName");
        }
    }
    tag
}

/// `BaseContainerBlockEntity.saveAdditional` : retire l'ancien `Lock` du
/// compound puis écrit celui de l'état runtime (absent = `NO_LOCK`).
fn write_container_lock(tag: &mut Tag, pos: (i32, i32, i32), be: &BlockEntity) {
    match crate::world::block_entity::lock_code_of_be(pos, be) {
        Some(lock) => {
            if tag.get("Lock").and_then(Tag::as_str) != Some(lock.key.as_str()) {
                tag.remove("Lock");
                lock.add_to_anvil(tag);
            }
        }
        None => {
            tag.remove("Lock");
        }
    }
    // `BaseContainerBlockEntity.saveAdditional` : `CustomName` latéral des
    // conteneurs `Copy`. La boîte de shulker écrit le sien depuis son état
    // (branche dédiée) et ne doit pas être effacée ici.
    if !matches!(be, BlockEntity::ShulkerBox(_)) {
        match crate::world::block_entity::container_custom_name(pos) {
            Some(name) => {
                tag.set(
                    "CustomName",
                    Tag::String(crate::minecraft_data::component_json_text(&name)),
                );
            }
            None => {
                tag.remove("CustomName");
            }
        }
    }
}

/// Sérialise une block entity moteur connue en compound Anvil. `None` pour les
/// types non couverts (double coffre, etc.) : leur NBT original est conservé
/// tel quel.
fn block_entity_nbt(pos: (i32, i32, i32), be: &BlockEntity, original: Option<&Tag>) -> Option<Tag> {
    block_entity_nbt_for(pos, be, original, 0)
}

/// Variante avec l'id du bloc moteur à `pos` (choisit `soul_campfire` pour un
/// feu de camp créé sans NBT d'origine).
fn block_entity_nbt_for(
    pos: (i32, i32, i32),
    be: &BlockEntity,
    original: Option<&Tag>,
    block_id: u16,
) -> Option<Tag> {
    let (x, y, z) = pos;
    let world_y = y - 64;
    let original = original.filter(|t| t.as_compound().is_some());

    let base = |id: &str| merged_base(id, original, x, world_y, z);
    let with_items = |mut tag: Tag| {
        tag.set("Items", items_nbt(be.slots(), original, pos));
        tag
    };
    match be {
        BlockEntity::Chest(state) => {
            if state.double {
                return None;
            }
            // `TrappedChestBlockEntity` hérite de `ChestBlockEntity` : même
            // état moteur, mais l'id Java d'origine (`minecraft:trapped_chest`)
            // est conservé. Le bloc chargé fait foi ; à défaut (chunk
            // déchargé), le NBT brut tranche.
            let block_name = if block_id != 0 {
                crate::minecraft_data::block_name(block_id)
            } else {
                ""
            };
            let original_id = original.and_then(|t| t.get("id")).and_then(Tag::as_str);
            let trapped = block_name == "trapped_chest"
                || (block_name != "chest"
                    && original_id == Some("minecraft:trapped_chest"));
            let chest_id = if trapped {
                "minecraft:trapped_chest"
            } else {
                "minecraft:chest"
            };
            if let Some(index) = state.loot_table {
                // Coffre non ouvert : `trySaveLootTable` court-circuite
                // `saveAllItems` (`Items` n'est pas réécrit tant que la table
                // est en attente). Le NBT original est conservé (CustomName et
                // champs inconnus), mais `LootTable`/`LootTableSeed` reflètent
                // l'état moteur.
                if original_id == Some(chest_id) {
                    let mut tag = original
                        .cloned()
                        .unwrap_or_else(|| Tag::Compound(Vec::new()));
                    write_loot_fields(&mut tag, index, state.loot_table_seed);
                    write_container_lock(&mut tag, pos, be);
                    return Some(tag);
                }
                let mut tag = base(chest_id);
                write_loot_fields(&mut tag, index, state.loot_table_seed);
                write_container_lock(&mut tag, pos, be);
                return Some(tag);
            }
            let mut tag = with_items(base(chest_id));
            write_container_lock(&mut tag, pos, be);
            Some(tag)
        }
        BlockEntity::Barrel(state) => {
            if let Some(index) = state.loot_table {
                if original.and_then(|t| t.get("id")).and_then(|t| t.as_str())
                    == Some("minecraft:barrel")
                {
                    let mut tag = original
                        .cloned()
                        .unwrap_or_else(|| Tag::Compound(Vec::new()));
                    write_loot_fields(&mut tag, index, state.loot_table_seed);
                    write_container_lock(&mut tag, pos, be);
                    return Some(tag);
                }
                let mut tag = base("minecraft:barrel");
                write_loot_fields(&mut tag, index, state.loot_table_seed);
                write_container_lock(&mut tag, pos, be);
                return Some(tag);
            }
            let mut tag = with_items(base("minecraft:barrel"));
            write_container_lock(&mut tag, pos, be);
            Some(tag)
        }
        BlockEntity::Spawner(state) => {
            let mut tag = base("minecraft:mob_spawner");
            if let Some(entity) = state.entity {
                tag.set(
                    "SpawnData",
                    Tag::Compound(vec![(
                        "entity".to_string(),
                        Tag::Compound(vec![("id".to_string(), Tag::String(mob_name(entity)))]),
                    )]),
                );
            } else {
                tag.remove("SpawnData");
            }
            for (key, value) in [
                ("Delay", state.spawn_delay),
                ("MinSpawnDelay", state.min_spawn_delay),
                ("MaxSpawnDelay", state.max_spawn_delay),
                ("SpawnCount", state.spawn_count),
                ("MaxNearbyEntities", state.max_nearby_entities),
                ("RequiredPlayerRange", state.required_player_range),
                ("SpawnRange", state.spawn_range),
            ] {
                tag.set(key, Tag::Int(value));
            }
            // `BaseSpawner.save` écrit toujours `SpawnPotentials`
            // (`SimpleWeightedRandomList.wrappedCodecAllowingEmpty` : entrées
            // `{ data: { entity: { id } }, weight }`, clés codec minuscules).
            let items = state
                .potentials
                .iter()
                .map(|p| {
                    let entity = match p.entity {
                        Some(kind) => Tag::Compound(vec![(
                            "id".to_string(),
                            Tag::String(mob_name(kind)),
                        )]),
                        None => Tag::Compound(Vec::new()),
                    };
                    Tag::Compound(vec![
                        ("weight".to_string(), Tag::Int(p.weight)),
                        (
                            "data".to_string(),
                            Tag::Compound(vec![("entity".to_string(), entity)]),
                        ),
                    ])
                })
                .collect();
            tag.set(
                "SpawnPotentials",
                Tag::List {
                    elem_type: 10,
                    items,
                },
            );
            Some(tag)
        }
        BlockEntity::Hopper(state) => {
            let mut tag = base("minecraft:hopper");
            tag.set("TransferCooldown", Tag::Int(state.cooldown));
            let mut tag = with_items(tag);
            write_container_lock(&mut tag, pos, be);
            Some(tag)
        }
        BlockEntity::Furnace(state) => {
            // Variante (`minecraft:furnace` / `smoker` / `blast_furnace`) :
            // l'id Java du block entity correspond au type de la variante.
            let mut tag = base(state.kind.java_id());
            tag.set("BurnTime", Tag::Int(state.lit_time));
            tag.set("CookTime", Tag::Int(state.cooking_progress));
            tag.set("CookTimeTotal", Tag::Int(state.cooking_total_time));
            let mut tag = with_items(tag);
            write_container_lock(&mut tag, pos, be);
            Some(tag)
        }
        BlockEntity::Dispenser(state) => {
            let id = if state.dropper {
                "minecraft:dropper"
            } else {
                "minecraft:dispenser"
            };
            let mut tag = base(id);
            if let Some(index) = state.loot_table {
                // `DispenserBlockEntity.saveAdditional` : `trySaveLootTable`
                // court-circuite `saveAllItems`.
                write_loot_fields(&mut tag, index, state.loot_table_seed);
                write_container_lock(&mut tag, pos, be);
                Some(tag)
            } else {
                let mut tag = with_items(tag);
                write_container_lock(&mut tag, pos, be);
                Some(tag)
            }
        }
        BlockEntity::Sign(state) => Some(crate::world::block_entity::sign::to_anvil(
            original, state, x, world_y, z,
        )),
        BlockEntity::Beacon(state) => {
            let mut tag = base("minecraft:beacon");
            tag.set("Levels", Tag::Int(state.levels));
            // `BeaconBlockEntity.saveAdditional` :
            // `MobEffect.getIdFromNullable(null)` = 0 (registre par défaut),
            // jamais -1.
            tag.set("Primary", Tag::Int(state.primary.unwrap_or(0)));
            tag.set("Secondary", Tag::Int(state.secondary.unwrap_or(0)));
            write_container_lock(&mut tag, pos, be);
            Some(tag)
        }
        // `CampfireBlockEntity.saveAdditional` : `Items` (ContainerHelper,
        // `Slot` Byte), `CookingTimes` et `CookingTotalTimes` en `IntArray`
        // (`putIntArray`) ; `lit` vient du blockstate, pas du NBT. L'id
        // `soul_campfire` est conservé si le bloc/brut le porte.
        BlockEntity::Campfire(state) => {
            let default_id = if block_id != 0
                && crate::minecraft_data::block_name(block_id) == "soul_campfire"
            {
                "minecraft:soul_campfire"
            } else {
                "minecraft:campfire"
            };
            let mut tag = crate::world::block_entity::campfire::to_anvil(
                original,
                state,
                default_id,
                x,
                world_y,
                z,
            );
            tag.set("Items", items_nbt(&state.slots, original, pos));
            tag.set(
                "CookingTimes",
                Tag::IntArray(state.cooking_progress.to_vec()),
            );
            tag.set(
                "CookingTotalTimes",
                Tag::IntArray(state.cooking_time.to_vec()),
            );
            Some(tag)
        }
        BlockEntity::Conduit(state) => {
            let mut tag = base("minecraft:conduit");
            if let Some(uuid) = state.destroy_target_uuid {
                tag.set("Target", Tag::IntArray(uuid.to_vec()));
            }
            Some(tag)
        }
        // Bannière : `BannerBlockEntity.saveAdditional` écrit `Patterns` et
        // `CustomName` (la couleur de base vient de l'état de bloc). On repart
        // du compound d'origine pour garder les champs inconnus, puis on
        // réécrit les motifs et le nom édités côté moteur.
        BlockEntity::Banner(state) => {
            let mut tag = base("minecraft:banner");
            if state.patterns.is_empty() {
                tag.remove("Patterns");
            } else {
                tag.set(
                    "Patterns",
                    Tag::List {
                        elem_type: 10,
                        items: state
                            .patterns
                            .iter()
                            .map(|pattern| {
                                Tag::Compound(vec![
                                    (
                                        "Pattern".to_string(),
                                        Tag::String(pattern.pattern.clone()),
                                    ),
                                    ("Color".to_string(), Tag::Int(pattern.color as i32)),
                                ])
                            })
                            .collect(),
                    },
                );
            }
            match &state.custom_name {
                Some(name) => tag.set(
                    "CustomName",
                    Tag::String(crate::minecraft_data::component_json_text(name)),
                ),
                None => {
                    tag.remove("CustomName");
                }
            }
            Some(tag)
        }
        // Bloc de structure : NBT complet du block entity (mêmes noms de
        // champs que `StructureBlockEntity.saveAdditional`).
        BlockEntity::Structure(state) => {
            let mut tag = base("minecraft:structure_block");
            tag.set("name", Tag::String(state.name.clone()));
            tag.set("author", Tag::String(state.author.clone()));
            tag.set("metadata", Tag::String(state.metadata.clone()));
            tag.set("posX", Tag::Int(state.pos.0));
            tag.set("posY", Tag::Int(state.pos.1));
            tag.set("posZ", Tag::Int(state.pos.2));
            tag.set("sizeX", Tag::Int(state.size.0));
            tag.set("sizeY", Tag::Int(state.size.1));
            tag.set("sizeZ", Tag::Int(state.size.2));
            tag.set(
                "rotation",
                Tag::String(
                    crate::world::block_entity::structure::rotation_tag_name(state.rotation)
                        .to_string(),
                ),
            );
            tag.set(
                "mirror",
                Tag::String(
                    crate::world::block_entity::structure::mirror_tag_name(state.mirror)
                        .to_string(),
                ),
            );
            tag.set("mode", Tag::String(state.mode.tag_name().to_string()));
            tag.set(
                "ignoreEntities",
                Tag::Byte(state.ignore_entities as i8),
            );
            tag.set("powered", Tag::Byte(state.powered as i8));
            tag.set("showair", Tag::Byte(state.show_air as i8));
            tag.set(
                "showboundingbox",
                Tag::Byte(state.show_bounding_box as i8),
            );
            tag.set("integrity", Tag::Float(state.integrity));
            tag.set("seed", Tag::Long(state.seed));
            Some(tag)
        }
        // Lit : `BedBlockEntity` n'a aucun `saveAdditional` (id/coordonnées
        // seulement, couleur portée par l'état de bloc).
        BlockEntity::Bed(_) => Some(crate::world::block_entity::bed::BedState::to_anvil(
            original, x, world_y, z,
        )),
        // Comparateur : `OutputSignal` (Int), toujours écrit.
        BlockEntity::Comparator(state) => Some(
            crate::world::block_entity::comparator::ComparatorState::to_anvil(
                original, state, x, world_y, z,
            ),
        ),
        // Détecteur de lumière du jour / portail de l'End : aucun champ propre.
        BlockEntity::DaylightDetector(_) => Some(
            crate::world::block_entity::markers::DaylightDetectorState::to_anvil(
                original, x, world_y, z,
            ),
        ),
        BlockEntity::EndPortal(_) => Some(
            crate::world::block_entity::markers::EndPortalState::to_anvil(
                original, x, world_y, z,
            ),
        ),
        // Capteur sculk : `SculkSensorBlockEntity.saveAdditional` écrit
        // `last_vibration_frequency` et le compound `listener`.
        BlockEntity::SculkSensor(state) => {
            let id = original
                .and_then(|t| t.get("id"))
                .and_then(|t| t.as_str())
                .filter(|id| {
                    *id == "minecraft:sculk_sensor" || *id == "minecraft:calibrated_sculk_sensor"
                })
                .unwrap_or("minecraft:sculk_sensor");
            let mut tag = base(id);
            tag.set(
                "last_vibration_frequency",
                Tag::Int(state.last_frequency),
            );
            tag.set("listener", sculk_listener(original, state.travel_ticks));
            Some(tag)
        }
        // Hurleur sculk : `warning_level` (+ `listener` Vanilla).
        BlockEntity::SculkShrieker(state) => {
            let mut tag = base("minecraft:sculk_shrieker");
            tag.set("warning_level", Tag::Int(state.warning_level));
            tag.set("listener", sculk_listener(original, state.travel_ticks));
            Some(tag)
        }
        // Catalyseur sculk : `SculkCatalystBlockEntity.saveAdditional` n'écrit
        // que la liste `cursors` du `SculkSpreader` (`bloom` est un état de bloc).
        BlockEntity::SculkCatalyst(state) => {
            let mut tag = base("minecraft:sculk_catalyst");
            // Coordonnées Java = coordonnées moteur − 64.
            state.save_nbt(&mut tag, -64);
            Some(tag)
        }
        // Bibliothèque sculptée : `ContainerHelper.saveAllItems` (toujours la
        // liste `Items`, même vide) + `last_interacted_slot`.
        BlockEntity::ChiseledBookShelf(state) => {
            let mut tag = base("minecraft:chiseled_bookshelf");
            tag.set("Items", items_nbt(&state.slots, original, pos));
            tag.set("last_interacted_slot", Tag::Int(state.last_interacted_slot));
            Some(tag)
        }
        // Pot décoré : `Decorations.save` écrit la liste `sherds` (4 chaînes),
        // toujours présente.
        BlockEntity::DecoratedPot(state) => {
            let mut tag = base("minecraft:decorated_pot");
            tag.set(crate::world::block_entity::decorated_pot::TAG_SHERDS, state.to_nbt());
            Some(tag)
        }
        // Bloc suspect : `saveAdditional` écrit `LootTable`/`LootTableSeed`
        // quand une table est en attente, sinon `item` (ItemStack.save).
        // `hit_direction` (lu par `BrushableBlockEntity.load`) est réécrit s'il
        // est connu ; les compteurs de brossage restent transitoires. Les
        // champs inconnus du compound d'origine sont conservés par `merged_base`.
        BlockEntity::Brushable(state) => {
            let mut tag = base("minecraft:brushable_block");
            tag.remove("item");
            if let Some(direction) = state.hit_direction {
                tag.set(
                    "hit_direction",
                    Tag::Int(crate::world::block_entity::brushable::direction_ordinal(
                        direction,
                    ) as i32),
                );
            } else {
                tag.remove("hit_direction");
            }
            if let Some(table) = &state.loot_table {
                tag.set(
                    "LootTable",
                    Tag::String(
                        crate::world::block_entity::brushable::loot_table_resource_location(
                            table,
                        ),
                    ),
                );
                if state.loot_table_seed != 0 {
                    tag.set("LootTableSeed", Tag::Long(state.loot_table_seed));
                }
            } else {
                let original_item = original.and_then(|t| t.get("item"));
                tag.set(
                    "item",
                    crate::world::block_entity::brushable::item_stack_to_anvil(
                        &state.item,
                        state.item_meta.as_ref(),
                        original_item,
                    ),
                );
            }
            Some(tag)
        }
        // Cloche : `BellBlockEntity` n'a pas de `saveAdditional` ; le compound
        // d'origine (champs inconnus) est conservé avec id/coordonnées.
        BlockEntity::Bell(_) => Some(base("minecraft:bell")),
        // Table d'enchantement : `EnchantmentTableBlockEntity.saveAdditional`
        // n'écrit que `CustomName` (composant JSON 1.20) ; l'animation du
        // livre est cliente et non persistée. Les champs inconnus du compound
        // d'origine sont conservés.
        BlockEntity::EnchantingTable(state) => Some(
            crate::world::block_entity::enchanting_table::EnchantingTableState::to_anvil(
                original,
                state,
                x,
                world_y,
                z,
            ),
        ),
        // Bloc jigsaw : `JigsawBlockEntity.saveAdditional` écrit `name`,
        // `target`, `pool`, `final_state` et `joint` (noms ResourceLocation) ;
        // les champs inconnus du compound d'origine sont conservés.
        BlockEntity::Jigsaw(state) => Some(
            crate::world::block_entity::jigsaw::JigsawState::to_anvil(
                original,
                state,
                x,
                world_y,
                z,
            ),
        ),
        // Juke-box : `JukeboxBlockEntity.saveAdditional` écrit `RecordItem`
        // (`ItemStack.save`), `IsPlaying`, `RecordStartTick` et `TickCount` ;
        // les champs inconnus du compound d'origine sont conservés.
        BlockEntity::Jukebox(state) => Some(
            crate::world::block_entity::jukebox::JukeboxState::to_anvil(
                original,
                state,
                state.meta.as_ref(),
                x,
                world_y,
                z,
            ),
        ),
        // Crâne / tête : `SkullBlockEntity.saveAdditional` écrit `SkullOwner`
        // (GameProfile) et `note_block_sound` ; les champs inconnus du
        // compound d'origine sont conservés par `to_anvil`.
        BlockEntity::Skull(state) => Some(
            crate::world::block_entity::skull::SkullState::to_anvil(
                original,
                state,
                x,
                world_y,
                z,
            ),
        ),
        // Bureau de lecture : `LecternBlockEntity.saveAdditional` écrit
        // `Book` (`ItemStack.save`, `tag` compris) et `Page` seulement si un
        // livre est posé.
        BlockEntity::Lectern(state) => {
            let mut tag = base("minecraft:lectern");
            tag.remove("Book");
            tag.remove("Page");
            if !state.book.is_empty() {
                let name = stack_name(&state.book).unwrap_or("written_book");
                let mut book = Tag::Compound(vec![
                    (
                        "id".to_string(),
                        Tag::String(format!("minecraft:{name}")),
                    ),
                    (
                        "Count".to_string(),
                        Tag::Byte(state.book.count.min(127) as i8),
                    ),
                ]);
                if let Some(meta) = &state.meta {
                    write_item_meta(&mut book, meta);
                }
                tag.set("Book", book);
                tag.set("Page", Tag::Int(state.page));
            }
            Some(tag)
        }
        // `ShulkerBoxBlockEntity.saveAdditional` : `LootTable` (et pas
        // `Items`) si une table est en attente, sinon `Items` ; le nom
        // personnalisé (`CustomName`) est écrit en composant JSON 1.20.
        BlockEntity::ShulkerBox(state) => {
            let mut tag = base("minecraft:shulker_box");
            if let Some(index) = state.loot_table {
                if crate::minecraft_data::loot::table_name(index).is_some() {
                    write_loot_fields(&mut tag, index, state.loot_table_seed);
                } else {
                    tag.set("Items", items_nbt(be.slots(), original, pos));
                }
            } else {
                tag.set("Items", items_nbt(be.slots(), original, pos));
            }
            match &state.custom_name {
                Some(name) => tag.set(
                    "CustomName",
                    Tag::String(crate::minecraft_data::component_json_text(name)),
                ),
                None => {}
            }
            // `BaseContainerBlockEntity.saveAdditional` :
            // `lockKey.addToTag` (ne réécrit `Lock` que si non vide).
            write_container_lock(&mut tag, pos, be);
            Some(tag)
        }
    }
}

/// Types Java réellement importés dans le registre moteur. Les autres
/// (alambic, bloc de commande…) ne doivent **jamais** être retirés par
/// la règle des BE cassées : leur NBT brut doit rester intact.
fn imported_be_kind(id: &str) -> Option<BlockEntityKind> {
    match id {
        "minecraft:chest" | "minecraft:trapped_chest" => Some(BlockEntityKind::Chest),
        "minecraft:barrel" => Some(BlockEntityKind::Barrel),
        "minecraft:mob_spawner" => Some(BlockEntityKind::Spawner),
        "minecraft:hopper" => Some(BlockEntityKind::Hopper),
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => {
            Some(BlockEntityKind::Furnace)
        }
        "minecraft:dispenser" => Some(BlockEntityKind::Dispenser),
        "minecraft:dropper" => Some(BlockEntityKind::Dropper),
        "minecraft:beacon" => Some(BlockEntityKind::Beacon),
        "minecraft:conduit" => Some(BlockEntityKind::Conduit),
        "minecraft:banner" => Some(BlockEntityKind::Banner),
        "minecraft:structure_block" => Some(BlockEntityKind::Structure),
        "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor" => {
            Some(BlockEntityKind::SculkSensor)
        }
        "minecraft:sculk_shrieker" => Some(BlockEntityKind::SculkShrieker),
        "minecraft:sculk_catalyst" => Some(BlockEntityKind::SculkCatalyst),
        "minecraft:campfire" | "minecraft:soul_campfire" => {
            Some(BlockEntityKind::Campfire)
        }
        "minecraft:chiseled_bookshelf" => Some(BlockEntityKind::ChiseledBookShelf),
        "minecraft:decorated_pot" => Some(BlockEntityKind::DecoratedPot),
        "minecraft:lectern" => Some(BlockEntityKind::Lectern),
        "minecraft:sign" => Some(BlockEntityKind::Sign),
        "minecraft:hanging_sign" => Some(BlockEntityKind::HangingSign),
        "minecraft:shulker_box" => Some(BlockEntityKind::ShulkerBox),
        "minecraft:brushable_block" => Some(BlockEntityKind::Brushable),
        "minecraft:skull" => Some(BlockEntityKind::Skull),
        "minecraft:jukebox" => Some(BlockEntityKind::Jukebox),
        "minecraft:bell" => Some(BlockEntityKind::Bell),
        "minecraft:enchanting_table" => Some(BlockEntityKind::EnchantingTable),
        "minecraft:jigsaw" => Some(BlockEntityKind::Jigsaw),
        "minecraft:bed" => Some(BlockEntityKind::Bed),
        "minecraft:comparator" => Some(BlockEntityKind::Comparator),
        "minecraft:daylight_detector" => Some(BlockEntityKind::DaylightDetector),
        "minecraft:end_portal" => Some(BlockEntityKind::EndPortal),
        _ => None,
    }
}

/// Le coffre voisin d'une moitié de double coffre est-il toujours stocké au
/// registre (clé canonique) ? Utilisé quand le chunk est déchargé : le registre
/// ne contient qu'une entrée pour le couple.
fn double_chest_partner_registered(pos: (i32, i32, i32)) -> bool {
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let neighbor = (pos.0 + dx, pos.1, pos.2 + dz);
        if let Some(BlockEntity::Chest(state)) = block_entity::get(neighbor) {
            if state.double {
                return true;
            }
        }
    }
    false
}

/// Le bloc moteur à cette position correspond-il encore à l'id Java d'origine
/// (`minecraft:blast_furnace` → `blast_furnace`) ?
fn java_be_block_matches(id: &str, block_id: u16) -> bool {
    let name = id.strip_prefix("minecraft:").unwrap_or(id);
    // `BlockEntityType.BANNER` est partagé par toutes les bannières : l'id du
    // block entity ne porte pas la couleur (`minecraft:banner`), alors que le
    // bloc s'appelle `red_banner`, `white_wall_banner`…
    if name == "banner" {
        return crate::world::block_entity::banner::is_banner_block(block_id);
    }
    // `minecraft:sign` / `minecraft:hanging_sign` couvrent toutes les essences
    // et variantes murales (`oak_sign`, `oak_wall_sign`, `oak_hanging_sign`,
    // `oak_wall_hanging_sign`…).
    if name == "sign" {
        return crate::world::block_entity::sign::is_sign_block(block_id);
    }
    if name == "hanging_sign" {
        return crate::world::block_entity::sign::is_hanging_sign_block(block_id);
    }
    // Toutes les couleurs de boîte de shulker partagent le type de block
    // entity Java `minecraft:shulker_box`.
    if name == "shulker_box" {
        return crate::world::block_entity::shulker_box::is_shulker_box_block(block_id);
    }
    // `BlockEntityType.BRUSHABLE_BLOCK` est partagé par `suspicious_sand` et
    // `suspicious_gravel` : l'id NBT (`minecraft:brushable_block`) ne porte pas
    // le nom du bloc.
    if name == "brushable_block" {
        return crate::world::block_entity::brushable::is_brushable_block(block_id);
    }
    // `BlockEntityType.SKULL` est partagé par les 14 crânes/têtes sol et muraux.
    if name == "skull" {
        return crate::world::block_entity::skull::is_skull_block(block_id);
    }
    if name == "jukebox" {
        return crate::world::block_entity::jukebox::is_jukebox_block(block_id);
    }
    if name == "bell" {
        return crate::world::block_entity::bell::is_bell_block(block_id);
    }
    // `BlockEntityType.BED` est partagé par les seize lits colorés ; l'id NBT
    // (`minecraft:bed`) ne porte pas la couleur du bloc.
    if name == "bed" {
        return crate::world::block_entity::bed::is_bed_block(block_id);
    }
    // `BlockEntityType.CAMPFIRE` couvre `campfire` et `soul_campfire` ; les
    // anciens exports pouvaient porter l'id `minecraft:soul_campfire`.
    if name == "campfire" || name == "soul_campfire" {
        return crate::world::block_entity::campfire::is_campfire_block(block_id);
    }
    block_id != 0 && crate::minecraft_data::block_name(block_id) == name
}

/// Verrou `session.lock` d'un monde Java (Vanilla `LevelStorageSource`).
/// Empêche une sauvegarde en place si un autre client/serveur tient le monde.
struct JavaSessionLock {
    file: std::fs::File,
}

impl JavaSessionLock {
    fn acquire(world: &std::path::Path) -> Result<Self, String> {
        let path = world.join("session.lock");
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("session.lock ({}) : {e}", path.display()))?;
        file.try_lock().map_err(|e| {
            format!("monde Java verrouillé par un autre processus (session.lock : {e})")
        })?;
        Ok(Self { file })
    }
}

impl Drop for JavaSessionLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn item_name(item: &crate::entity::ItemEntity) -> Option<String> {
    if item.block_id != 0 {
        let name = crate::minecraft_data::block_name(item.block_id);
        if !name.is_empty() && name != "?" {
            return Some(name.to_string());
        }
    }
    crate::minecraft_data::item_name_by_id(item.item_id as u32).map(str::to_string)
}

fn item_entity_nbt(raw: Option<&Tag>, uuid: [i32; 4], item: &crate::entity::ItemEntity) -> Tag {
    let mut nbt = raw.cloned().unwrap_or_else(|| Tag::Compound(vec![]));
    nbt.set("id", Tag::String("minecraft:item".to_string()));
    nbt.set("UUID", Tag::IntArray(uuid.to_vec()));
    nbt.set(
        "Health",
        Tag::Short(item.health.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    let y = item.position.y - 64.0;
    nbt.set(
        "Pos",
        Tag::List {
            elem_type: 6,
            items: vec![
                Tag::Double(item.position.x as f64),
                Tag::Double(y as f64),
                Tag::Double(item.position.z as f64),
            ],
        },
    );
    nbt.set(
        "Motion",
        Tag::List {
            elem_type: 6,
            items: vec![
                Tag::Double(item.velocity.x as f64),
                Tag::Double(item.velocity.y as f64),
                Tag::Double(item.velocity.z as f64),
            ],
        },
    );
    nbt.set(
        "Age",
        Tag::Short(item.age.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    nbt.set(
        "PickupDelay",
        Tag::Short(item.pickup_delay.clamp(0, i16::MAX as i32) as i16),
    );
    nbt.set("OnGround", Tag::Byte(item.on_ground as i8));
    nbt.set(
        "Rotation",
        Tag::List {
            elem_type: 5,
            items: vec![Tag::Float(item.yaw), Tag::Float(0.0)],
        },
    );

    if let Some(name) = item_name(item) {
        let id = format!("minecraft:{name}");
        let mut stack = raw
            .and_then(|t| t.get("Item"))
            .filter(|t| t.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
            .cloned()
            .unwrap_or_else(|| {
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String(id)),
                    ("Count".to_string(), Tag::Byte(1)),
                ])
            });
        stack.set("Count", Tag::Byte(item.count.min(127) as i8));
        // Métadonnées typées : `write_to_nbt` réécrit les champs connus
        // (`Enchantments`, `display.Name`, `Damage`, `Trim`…) et laisse les
        // champs inconnus du `tag` d'origine intacts.
        if let Some(meta) = &item.meta {
            write_item_meta(&mut stack, meta);
        }
        nbt.set("Item", stack);
    }
    nbt
}

fn entity_pos(tag: &Tag) -> Option<(f64, f64, f64)> {
    let pos = tag.get("Pos")?.as_list()?;
    let f = |t: &Tag| match t {
        Tag::Double(v) => Some(*v),
        Tag::Float(v) => Some(f64::from(*v)),
        _ => None,
    };
    Some((f(pos.first()?)?, f(pos.get(1)?)?, f(pos.get(2)?)?))
}

/// Vrai pour un id d'entité dont le cycle de vie est porté par le moteur
/// (`mobs`, `items`, cadres/tableaux, armor stands) : dans une sauvegarde Java
/// elles ne doivent être réémises/retirées qu'à partir de l'état runtime
/// (`self.mobs`, `self.items`, …), jamais depuis le disque brut (une entité
/// hors rayon de chargement ne doit pas être supprimée par un export).
fn is_engine_managed_entity_id(id: &str) -> bool {
    id == "minecraft:item"
        || MobKind::from_name(id).is_some()
        || crate::entity::registry::is_armor_stand(id)
        || matches!(
            id.strip_prefix("minecraft:").unwrap_or(id),
            "item_frame" | "glow_item_frame" | "painting"
        )
}

/// UUID Java (`UUID` IntArray de 4) d'un compound d'entité.
fn entity_uuid(tag: &Tag) -> Option<[i32; 4]> {
    match tag.get("UUID") {
        Some(Tag::IntArray(values)) if values.len() == 4 => {
            Some([values[0], values[1], values[2], values[3]])
        }
        _ => None,
    }
}

thread_local! {
    /// UUID des entités runtime exportées (`FallingBlock`, `XpOrb`,
    /// `Projectile` Œil/Fusée/Crocs, `AreaEffectCloud`) par dossier de monde.
    /// Ces structures ne portent pas d'UUID Java : on retient les UUID
    /// attribués/associés pour pouvoir émettre un `EntityRemove` quand elles
    /// disparaissent entre deux sauvegardes de la même session.
    static EXPORTED_RUNTIME_ENTITIES: std::cell::RefCell<
        HashMap<Option<String>, HashSet<[i32; 4]>>,
    > = std::cell::RefCell::new(HashMap::new());
}

/// UUID déterministe (v4) pour une entité runtime sans UUID Java, dérivé du
/// type, de la position, de l'âge et de l'index dans le registre. Déterministe
/// pour qu'un export répété sans sauvegarde en place n'accumule pas de
/// doublons ; `uuid_from_parts` force version 4 et variante RFC 4122.
fn runtime_entity_uuid(
    kind: &str,
    position: (f32, f32, f32),
    age: i32,
    index: usize,
) -> [i32; 4] {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(kind.as_bytes());
    for word in [
        position.0.to_bits(),
        position.1.to_bits(),
        position.2.to_bits(),
        age as u32,
        index as u32,
    ] {
        feed(&word.to_le_bytes());
    }
    let a = (hash >> 32) as u32;
    let b = hash as u32;
    let c = (hash.rotate_left(17) ^ 0x9e37_79b9) as u32;
    let d = (hash.rotate_left(41) ^ 0x7f4a_7c15) as u32;
    crate::world::java_entity::uuid_from_parts(a, b, c, d)
}

/// Cherche l'entité brute la plus proche (même `id`, rayon 16 blocs) non déjà
/// consommée par une autre entité runtime. `position` est en coordonnées
/// moteur (`y` = `y_Java + 64`) ; le `Pos` brut est en coordonnées Java.
fn nearest_runtime_raw(
    raw_map: &HashMap<[i32; 4], Tag>,
    used: &HashSet<[i32; 4]>,
    id: &str,
    position: (f32, f32, f32),
) -> Option<([i32; 4], Tag)> {
    let mut best: Option<([i32; 4], f32, Tag)> = None;
    for (&uuid, raw) in raw_map {
        if used.contains(&uuid) {
            continue;
        }
        if raw.get("id").and_then(Tag::as_str) != Some(id) {
            continue;
        }
        let Some((x, y, z)) = entity_pos(raw) else {
            continue;
        };
        let dx = x as f32 - position.0;
        let dy = (y + 64.0) as f32 - position.1;
        let dz = z as f32 - position.2;
        let distance = dx * dx + dy * dy + dz * dz;
        if distance <= 16.0 * 16.0
            && best.as_ref().is_none_or(|(_, best_d, _)| distance < *best_d)
        {
            best = Some((uuid, distance, raw.clone()));
        }
    }
    best.map(|(uuid, _, raw)| (uuid, raw))
}

/// Émet l'édition d'une entité runtime (bloc tombant, orbe, projectile, nuage)
/// : associe le NBT brut proche s'il existe, sinon génère un UUID stable et
/// appelle le helper de conversion typé (`app::java_import`).
#[allow(clippy::too_many_arguments)]
fn push_runtime_entity_edit(
    edits: &mut Vec<mc_anvil::world::EntityEdit>,
    current: &mut HashSet<[i32; 4]>,
    live: &mut HashSet<[i32; 4]>,
    region: &str,
    id: &str,
    position: (f32, f32, f32),
    age: i32,
    index: usize,
    raw_map: &HashMap<[i32; 4], Tag>,
    build: impl FnOnce(Option<&Tag>, [i32; 4]) -> Tag,
) {
    let (uuid, raw) = match nearest_runtime_raw(raw_map, current, id, position) {
        Some((uuid, raw)) => {
            current.insert(uuid);
            (uuid, Some(raw))
        }
        None => (
            runtime_entity_uuid(id, position, age, index),
            None,
        ),
    };
    live.insert(uuid);
    let nbt = build(raw.as_ref(), uuid);
    edits.push(mc_anvil::world::EntityEdit {
        x: position.0.floor() as i32,
        // `EntityEdit.y` est en coordonnées Java (`y` moteur − 64).
        y: (position.1 - 64.0).floor() as i32,
        z: position.2.floor() as i32,
        region: region.to_string(),
        uuid,
        nbt,
    });
}

/// Vrai si un chunk ne contient que de l'air (chunk void d'une dimension
/// custom absente de la source Anvil).
fn chunk_is_all_air(chunk: &crate::world::chunk::Chunk) -> bool {
    use crate::world::chunk::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
    for y in 0..CHUNK_SIZE_Y {
        for z in 0..CHUNK_SIZE_Z {
            for x in 0..CHUNK_SIZE_X {
                if !crate::world::block::is_air_state(chunk.get_state(x, y, z)) {
                    return false;
                }
            }
        }
    }
    true
}

/// Bloc de travail Vanilla → profession POI Java (`PoiTypes.bootstrap`).
fn java_job_site_poi(block: &str) -> Option<&'static str> {
    let short = block.strip_prefix("minecraft:").unwrap_or(block);
    Some(match short {
        "blast_furnace" => "minecraft:armorer",
        "smoker" => "minecraft:butcher",
        "cartography_table" => "minecraft:cartographer",
        "brewing_stand" => "minecraft:cleric",
        "composter" => "minecraft:farmer",
        "barrel" => "minecraft:fisherman",
        "fletching_table" => "minecraft:fletcher",
        "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => {
            "minecraft:leatherworker"
        }
        "lectern" => "minecraft:librarian",
        "stonecutter" => "minecraft:mason",
        "loom" => "minecraft:shepherd",
        "smithing_table" => "minecraft:toolsmith",
        "grindstone" => "minecraft:weaponsmith",
        _ => return None,
    })
}

/// ResourceLocation POI Java d'un type moteur.
///
/// `Home`/`Bed` → `minecraft:home`, `Meeting`/`Bell` → `minecraft:meeting` ;
/// un `JobSite` exige le bloc réel pour retrouver la profession. `None` si le
/// type ne peut pas être représenté sans risque (bloc de travail inconnu).
fn java_poi_type(kind: PoiType, block: Option<&str>) -> Option<&'static str> {
    Some(match kind {
        PoiType::Home | PoiType::Bed => "minecraft:home",
        PoiType::Meeting | PoiType::Bell => "minecraft:meeting",
        PoiType::JobSite => java_job_site_poi(block?)?,
        PoiType::NetherPortal => "minecraft:nether_portal",
        PoiType::Lodestone => "minecraft:lodestone",
        PoiType::Beehive => "minecraft:beehive",
        PoiType::BeeNest => "minecraft:bee_nest",
        PoiType::LightningRod => "minecraft:lightning_rod",
    })
}

/// Capacité Vanilla (`PoiType.maxTickets`) d'un type Java.
fn java_poi_max_tickets(kind: &str) -> i32 {
    match kind {
        "minecraft:meeting" => 32,
        "minecraft:beehive"
        | "minecraft:bee_nest"
        | "minecraft:nether_portal"
        | "minecraft:lodestone"
        | "minecraft:lightning_rod" => 0,
        _ => 1,
    }
}

impl App {
    /// Chunks chargés **générés** (aucun chunk Anvil source) de la dimension
    /// courante.
    fn java_generated_chunks(&self) -> std::collections::HashSet<(i32, i32)> {
        let mut out = std::collections::HashSet::new();
        if let Ok(world) = self.world.lock() {
            for (&key, arc) in &world.chunks {
                if arc
                    .lock()
                    .map(|chunk| chunk.java_data().is_none())
                    .unwrap_or(false)
                {
                    out.insert(key);
                }
            }
        }
        out
    }

    /// Ce chunk existe-t-il en version `full` dans la source Anvil (ou est-il
    /// un chunk importé chargé) ?
    fn java_chunk_has_source(
        &self,
        key: crate::world::dimension_key::DimensionKey,
        cx: i32,
        cz: i32,
        fallback: Option<&crate::world::java::JavaWorld>,
    ) -> bool {
        let (java, loaded) = match self.world.lock() {
            Ok(world) => (
                world.java_world.clone(),
                world.chunks.get(&(cx, cz)).cloned(),
            ),
            Err(_) => (None, None),
        };
        if let Some(arc) = loaded {
            return arc
                .lock()
                .map(|chunk| chunk.java_data().is_some())
                .unwrap_or(true);
        }
        java.as_deref()
            .or(fallback)
            .map(|java| java.load_chunk_by_key(cx, cz, key).is_some())
            .unwrap_or(false)
    }

    /// Champs `level.dat` à réécrire depuis l'état de jeu (`World`/`App`).
    pub(crate) fn java_level_edit(&self) -> mc_anvil::level_edit::LevelEdit {
        use std::collections::BTreeMap;

        // `GameRules` Vanilla stocke des chaînes : `true`/`false` pour les
        // règles booléennes, la valeur décimale pour les entières.
        let mut game_rules = BTreeMap::new();
        for (name, value) in &self.game_rules.values {
            let is_bool = crate::gamerules::CATEGORIES.iter().any(|(_, rules)| {
                rules.iter().any(|rule| {
                    rule.id == name && matches!(rule.kind, crate::gamerules::Kind::Bool(_))
                })
            });
            game_rules.insert(
                name.clone(),
                if is_bool {
                    if *value != 0 { "true" } else { "false" }.to_string()
                } else {
                    value.to_string()
                },
            );
        }

        let raining = self.weather >= 1;
        let thundering = self.weather >= 2;
        let timer =
            (self.weather_time >= 0).then_some(self.weather_time.clamp(0, i32::MAX as i64) as i32);
        // `level.dat SpawnX/Y/Z` décrit toujours le spawn de l'Overworld : ne
        // jamais l'écraser depuis le Nether, l'End ou une dimension custom.
        let dimension_key = self.java_dimension_key();
        let spawn =
            (dimension_key == crate::world::dimension_key::DimensionKey::OVERWORLD).then(|| {
                (
                    self.spawn_pos.x.floor() as i32,
                    self.spawn_pos.y.floor() as i32 - 64,
                    self.spawn_pos.z.floor() as i32,
                )
            });
        // `Data.CustomBossEvents` (`CustomBossEvents.save`) : barres
        // personnalisées du monde ; le joueur local est converti en UUID Java
        // quand sa source playerdata en fournit un.
        let local_uuid = self.java_player_source.as_ref().and_then(|p| p.uuid);
        let local_name = self.player_name.clone();
        let custom_boss_events = self.world.lock().ok().map(|world| {
            world.custom_bossbars.write_anvil_tag(|player| {
                if player == local_name {
                    local_uuid
                } else {
                    crate::world::bossbar::parse_uuid_string(player)
                }
            })
        });
        mc_anvil::level_edit::LevelEdit {
            // L'horloge moteur ne distingue pas temps de jeu et heure du jour.
            time: Some(self.world_time),
            day_time: Some(self.world_time),
            raining: Some(raining),
            thundering: Some(thundering),
            rain_time: if self.weather == 1 { timer } else { None },
            thunder_time: if self.weather == 2 { timer } else { None },
            clear_weather_time: if self.weather == 0 { timer } else { None },
            difficulty: Some(self.worlds.difficulty.min(3) as u8),
            // Aucun verrou de difficulté dans le moteur : champ préservé.
            difficulty_locked: None,
            spawn,
            game_rules,
            last_played: Some(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
                    .unwrap_or(0),
            ),
            custom_boss_events,
        }
    }

    /// Ouvre la source Anvil si le monde courant n'a pas déjà de
    /// `JavaWorld` en cache (tests, export avant chargement complet).
    fn java_source_fallback(
        &self,
        source: &std::path::Path,
    ) -> Option<crate::world::java::JavaWorld> {
        let needs = self
            .world
            .lock()
            .map(|world| world.java_world.is_none())
            .unwrap_or(true);
        if needs {
            crate::world::java::JavaWorld::open(source).ok()
        } else {
            None
        }
    }

    /// Construit le NBT complet des chunks générés chargés, avec les block
    /// entities du registre moteur qui leur appartiennent.
    fn java_new_chunks(
        &self,
        dimension: crate::world::gen::dimension::Dimension,
        region: &str,
        seed: i64,
        block_entities: &[mc_anvil::world::BlockEntityEdit],
        fallback: Option<&crate::world::java::JavaWorld>,
    ) -> Vec<mc_anvil::world::NewChunk> {
        let Ok(world) = self.world.lock() else {
            return Vec::new();
        };
        let source = world.java_world.as_deref().or(fallback);
        let key = world.dimension_key;
        let custom = !key.builtin();
        // Ticks planifiés en attente de la file unifiée (`block_ticks` /
        // `fluid_ticks` Vanilla, délai restant `due_tick − now`).
        let scheduled = world.ticks.pending_ticks();
        let ticks_by_chunk = crate::world::java_chunk_export::ticks_by_chunk(
            &scheduled,
            world.ticks.now(),
            dimension,
        );
        // Chunks custom réellement édités (bloc ou block entity) : seuls ceux-là
        // justifient d'exporter un chunk vide (void). Sinon un simple
        // chargement de dimension ne créerait que de l'air.
        let mut edited_chunks: HashSet<(i32, i32)> = self
            .modified_blocks
            .keys()
            .map(|&(x, _, z)| (x.div_euclid(16), z.div_euclid(16)))
            .collect();
        for be in block_entities {
            edited_chunks.insert((be.x.div_euclid(16), be.z.div_euclid(16)));
        }
        let mut out = Vec::new();
        for (&(cx, cz), arc) in &world.chunks {
            let Ok(chunk) = arc.lock() else {
                continue;
            };
            if chunk.java_data().is_some() {
                continue;
            }
            if custom && !edited_chunks.contains(&(cx, cz)) && chunk_is_all_air(&chunk) {
                continue;
            }
            // Ne jamais écraser un chunk `full` déjà présent dans la source
            // Anvil : le chunk généré n'est exporté que s'il n'existe pas.
            if source
                .map(|java| java.load_chunk_by_key(cx, cz, key).is_some())
                .unwrap_or(false)
            {
                continue;
            }
            let be_tags: Vec<mc_anvil::nbt::Tag> = block_entities
                .iter()
                .filter(|be| be.x.div_euclid(16) == cx && be.z.div_euclid(16) == cz)
                .map(|be| be.nbt.clone())
                .collect();
            let (empty, empty2) = (Vec::new(), Vec::new());
            let (block_ticks, fluid_ticks) = ticks_by_chunk
                .get(&(cx, cz))
                .map(|(b, f)| (b, f))
                .unwrap_or((&empty, &empty2));
            let root = crate::world::java_chunk_export::export_chunk_nbt_with(
                &chunk,
                dimension,
                seed,
                crate::world::java_chunk_export::ChunkExportExtras {
                    block_entities: &be_tags,
                    block_ticks,
                    fluid_ticks,
                },
            );
            out.push(mc_anvil::world::NewChunk {
                x: cx,
                z: cz,
                region: region.to_string(),
                nbt: root,
            });
        }
        out.sort_by_key(|chunk| (chunk.x, chunk.z));
        out
    }

    /// Après une sauvegarde en place, marque les chunks générés comme
    /// « importés » pour qu'une sauvegarde suivante les patche au lieu de les
    /// recréer (le fichier région existe désormais).
    fn mark_java_chunks_saved(&self, chunks: &[mc_anvil::world::NewChunk]) {
        let Ok(world) = self.world.lock() else {
            return;
        };
        for new_chunk in chunks {
            let Some(arc) = world.chunks.get(&(new_chunk.x, new_chunk.z)) else {
                continue;
            };
            let Ok(mut chunk) = arc.lock() else {
                continue;
            };
            if chunk.java_data().is_some() {
                continue;
            }
            let data = crate::world::java_chunk::JavaChunkData::from_root(
                &new_chunk.nbt,
                crate::world::java_chunk::JavaChunkSource {
                    region: new_chunk.region.clone(),
                    timestamp: 0,
                    data_version: crate::world::java::JAVA_DATA_VERSION,
                },
            );
            chunk.set_java_data(data);
        }
    }

    /// Écrit stats/advancements Java du joueur sauvegardé dans `dir`.
    ///
    /// Sans UUID connu, [`crate::world::java_stats::write_stats`] refuse
    /// d'écrire s'il existe plusieurs joueurs (jamais de devinette).
    fn write_java_stats_to(&self, dir: &std::path::Path) -> Result<(), String> {
        let uuid = self
            .java_player_source
            .as_ref()
            .and_then(|player| player.uuid);
        if let Some(stats) = &self.worlds.java_stats {
            crate::world::java_stats::write_stats(dir, uuid, stats)?;
        }
        if !self.worlds.java_advancements.is_empty() {
            crate::world::java_stats::write_advancements(
                dir,
                uuid,
                &self.worlds.java_advancements,
            )?;
        }
        Ok(())
    }

    /// Exporte le monde Java courant vers un **dossier séparé** (`out`).
    /// Applique les éditions de blocs des chunks source, écrit les chunks
    /// générés en entier, puis `level.dat` et stats/advancements. Le monde
    /// source n'est jamais modifié.
    pub fn export_java_world(&self, out: &std::path::Path) -> Result<usize, String> {
        let dir = self
            .world_dir
            .clone()
            .ok_or_else(|| "aucun monde chargé".to_string())?;
        let save = self.world_saves.iter().find(|s| s.dir == dir).cloned();
        if let Some(save) = &save {
            if !save.is_java() {
                return Err("le monde courant n'est pas un monde Java".to_string());
            }
        }
        let source = save
            .as_ref()
            .map(crate::saves::save_source_path)
            .unwrap_or_else(|| crate::saves::world_path(&dir));

        let (dimension, key) = self.java_dimension();
        let region = self.java_region_dir();
        let seed = save.as_ref().map(|s| s.seed).unwrap_or(0);
        let fallback = self.java_source_fallback(&source);
        let generated = self.java_generated_chunks();
        let (mut edits, player_edit, mut skipped) = self.java_edits();
        // Les blocs des chunks générés sont déjà dans leur NBT complet ; les
        // éditions de blocs ne concernent que les chunks source existants.
        edits.retain(|edit| {
            let chunk_key = (edit.x.div_euclid(16), edit.z.div_euclid(16));
            if generated.contains(&chunk_key) {
                return false;
            }
            if self.java_chunk_has_source(key, chunk_key.0, chunk_key.1, fallback.as_ref()) {
                true
            } else {
                skipped += 1;
                false
            }
        });
        let (block_entities, mut block_entity_removals) = self.java_block_entity_edits();
        let existing_be: Vec<_> = block_entities
            .iter()
            .filter(|be| !generated.contains(&(be.x.div_euclid(16), be.z.div_euclid(16))))
            .cloned()
            .collect();
        block_entity_removals.retain(|remove| {
            !generated.contains(&(remove.x.div_euclid(16), remove.z.div_euclid(16)))
        });
        let new_chunks =
            self.java_new_chunks(dimension, &region, seed, &block_entities, fallback.as_ref());
        let level_edit = self.java_level_edit();
        let (entities, entity_removals) = self.java_entity_edits();
        let world = mc_anvil::world::World::open(&source)?;
        let applied = world.export_full_state_with_chunks(
            out,
            &edits,
            player_edit.as_ref(),
            &existing_be,
            &block_entity_removals,
            &entities,
            &entity_removals,
            &new_chunks,
            Some(&level_edit),
        )?;
        let poi_edits = self.java_poi_edits();
        let poi_written = if poi_edits.is_empty() {
            0
        } else {
            mc_anvil::poi::write_poi(out, &poi_edits)?
        };
        if let Err(e) = self.write_java_stats_to(out) {
            eprintln!("[JAVA] export : stats/advancements non écrits : {e}");
        }
        eprintln!(
            "[JAVA] export : {applied} bloc(s), {} BE (+{} retrait(s)), {} entité(s), {} chunk(s) généré(s), {poi_written} POI, {skipped} ignoré(s) -> {}",
            existing_be.len(),
            block_entity_removals.len(),
            entities.len(),
            new_chunks.len(),
            out.display()
        );
        Ok(applied)
    }

    /// Sauvegarde **en place** d'un monde Java situé sous `saves/` : backup
    /// zip obligatoire, puis patch atomique des régions et de `level.dat` /
    /// `playerdata`. Renvoie `(blocs appliqués, chemin du backup)`.
    pub fn save_java_in_place(&mut self) -> Result<(usize, std::path::PathBuf), String> {
        let dir = self
            .world_dir
            .clone()
            .ok_or_else(|| "aucun monde chargé".to_string())?;
        let save = self
            .world_saves
            .iter()
            .find(|s| s.dir == dir)
            .cloned()
            .ok_or_else(|| "monde courant introuvable".to_string())?;
        let source = crate::saves::save_source_path(&save);
        if !save.is_java()
            || !crate::saves::is_under_saves(&source)
            || !source.join("level.dat").is_file()
        {
            return Err("la sauvegarde en place est réservée aux mondes Java de ./saves".into());
        }
        // Gate de version/modpacks : ne jamais écrire dans un monde non-1.20.1.
        crate::saves::java_write_allowed(&source)?;
        // Une dimension custom est **export-only** : jamais de patch en place
        // (même si le monde est vanilla et sous ./saves).
        let (dimension, key) = self.java_dimension();
        if !key.builtin() {
            return Err(format!(
                "dimension custom {key} : export uniquement (sauvegarde en place refusée)"
            ));
        }
        let region = self.java_region_dir();
        let generated = self.java_generated_chunks();
        let seed = save.seed;
        let fallback = self.java_source_fallback(&source);
        let (mut edits, player_edit, mut skipped) = self.java_edits();
        edits.retain(|edit| {
            let chunk_key = (edit.x.div_euclid(16), edit.z.div_euclid(16));
            if generated.contains(&chunk_key) {
                return false;
            }
            if self.java_chunk_has_source(key, chunk_key.0, chunk_key.1, fallback.as_ref()) {
                true
            } else {
                skipped += 1;
                false
            }
        });
        let (block_entities, mut block_entity_removals) = self.java_block_entity_edits();
        let existing_be: Vec<_> = block_entities
            .iter()
            .filter(|be| !generated.contains(&(be.x.div_euclid(16), be.z.div_euclid(16))))
            .cloned()
            .collect();
        block_entity_removals.retain(|remove| {
            !generated.contains(&(remove.x.div_euclid(16), remove.z.div_euclid(16)))
        });
        let new_chunks =
            self.java_new_chunks(dimension, &region, seed, &block_entities, fallback.as_ref());
        let level_edit = self.java_level_edit();
        let (entities, entity_removals) = self.java_entity_edits();
        // Verrou exclusif : refuse si Minecraft (ou un autre client) tient le
        // monde. Le verrou est relâché à la fin de la sauvegarde.
        let _session_lock = JavaSessionLock::acquire(&source)?;
        // Backup **avant** toute écriture ; on abandonne si le zip échoue.
        let (backup, _) = crate::saves::backup(&save)
            .ok_or_else(|| "backup impossible avant sauvegarde".to_string())?;
        let world = mc_anvil::world::World::open(&source)?;
        let applied = world.apply_full_state_with_chunks(
            &edits,
            player_edit.as_ref(),
            &existing_be,
            &block_entity_removals,
            &entities,
            &entity_removals,
            &new_chunks,
            Some(&level_edit),
        )?;
        // POI : même état moteur que les blocs, écrit atomiquement région par
        // région. Le backup zip couvre l'ensemble en cas d'échec ultérieur.
        let poi_edits = self.java_poi_edits();
        let poi_written = if poi_edits.is_empty() {
            0
        } else {
            mc_anvil::poi::write_poi(&source, &poi_edits)?
        };
        // Les chunks générés existent maintenant sur disque : les marquer comme
        // importés pour que la prochaine sauvegarde les patche (et ne tente pas
        // de les recréer).
        self.mark_java_chunks_saved(&new_chunks);
        if let Err(e) = self.write_java_stats_to(&source) {
            eprintln!("[JAVA] sauvegarde en place : stats/advancements non écrits : {e}");
        }
        // Rafraîchit les NBT d'origine : une seconde sauvegarde ne doit pas
        // ressusciter l'ancien coffre ni retirer le mob depuis son ancien chunk.
        // Même ordre que le patch (retraits puis éditions) : un remplacement au
        // même emplacement garde le NBT de la nouvelle BE.
        for remove in &block_entity_removals {
            self.java_block_entity_raw
                .remove(&(remove.x, remove.y + 64, remove.z));
        }
        for be in &block_entities {
            self.java_block_entity_raw
                .insert((be.x, be.y + 64, be.z), be.nbt.clone());
        }
        for edit in &entities {
            self.java_entity_raw.insert(edit.uuid, edit.nbt.clone());
        }
        for remove in &entity_removals {
            self.java_entity_raw.remove(&remove.uuid);
        }
        eprintln!(
            "[JAVA] sauvegarde en place : {applied} bloc(s), {} BE (+{} retrait(s)), {} entité(s), {} chunk(s) généré(s), {poi_written} POI, {skipped} ignoré(s), backup {}",
            existing_be.len(),
            block_entity_removals.len(),
            entities.len(),
            new_chunks.len(),
            backup.display()
        );
        Ok((applied, backup))
    }

    /// Mobs importés : met à jour `Pos`/`Health`/`Motion`/`Rotation` dans le NBT
    /// d'origine et calcule les retraits (morts, déséspawnés, changés de chunk).
    pub(crate) fn java_entity_edits(
        &self,
    ) -> (
        Vec<mc_anvil::world::EntityEdit>,
        Vec<mc_anvil::world::EntityRemove>,
    ) {
        let region = self.java_entity_dir();

        // Carte brute unifiée : entités du monde Java source (sur disque ou
        // en cache) + éditions NBT en mémoire. Le monde Java source peut
        // contenir des entités que `spawnable_entities_by_key` ne renvoie pas
        // (blocs tombants, orbes, projectiles, nuages…) : elles doivent être
        // réémises telles quelles par l'export, comme les entités de mods.
        let mut raw_map: HashMap<[i32; 4], Tag> = HashMap::new();
        let key = self.java_dimension_key();
        let java_entities = self
            .world
            .lock()
            .ok()
            .and_then(|world| world.java_world.clone())
            .map(|java| java.all_entities_by_key(key))
            .unwrap_or_default();
        for raw in java_entities {
            // Les entités gérées par le moteur (mobs/items/cadres/armor stands)
            // hors rayon de chargement ne sont pas dans l'état runtime : les
            // ajouter ici produirait des retraits à tort. Leur NBT édité est
            // fourni par `self.java_entity_raw` ; seules les entités non
            // gérées (blocs tombants, orbes, projectiles, entités de mods…)
            // sont réémises depuis la source.
            let raw_id = raw.get("id").and_then(Tag::as_str);
            if raw_id.is_some_and(is_engine_managed_entity_id) {
                continue;
            }
            if let Some(uuid) = entity_uuid(&raw) {
                raw_map.entry(uuid).or_insert(raw);
            }
        }
        for (&uuid, raw) in &self.java_entity_raw {
            raw_map.insert(uuid, raw.clone());
        }

        let mut current: HashSet<[i32; 4]> = HashSet::new();
        let mut edits = Vec::new();
        let mut removals = Vec::new();
        for mob in &self.mobs {
            let Some(uuid) = mob.java_uuid else {
                continue;
            };
            let Some(raw) = raw_map.get(&uuid) else {
                continue;
            };
            current.insert(uuid);
            let y = mob.position.y - 64.0;
            // Convertisseur testé (`world::java_entity`) : préserve le NBT brut
            // et ne réécrit que `Pos`/`Motion`/`Rotation`/`Health`/`OnGround`/
            // `Age`/`InLove`/`Size`.
            let nbt = crate::world::java_entity::mob_entity_nbt(Some(raw), uuid, mob);

            let nx = mob.position.x.floor() as i32;
            let nz = mob.position.z.floor() as i32;
            if let Some((ox, _, oz)) = entity_pos(raw) {
                let old_cx = (ox.floor() as i32).div_euclid(16);
                let old_cz = (oz.floor() as i32).div_euclid(16);
                if (old_cx, old_cz) != (nx.div_euclid(16), nz.div_euclid(16)) {
                    removals.push(mc_anvil::world::EntityRemove {
                        x: ox.floor() as i32,
                        z: oz.floor() as i32,
                        region: region.clone(),
                        uuid,
                    });
                }
            }
            edits.push(mc_anvil::world::EntityEdit {
                x: nx,
                y: y.floor() as i32,
                z: nz,
                region: region.clone(),
                uuid,
                nbt,
            });
        }

        // Items au sol : mêmes règles (UUID, position, âge, pile, retrait au
        // ramassage/expiration). Un item natif (drop d'un mob tué, bloc cassé)
        // reçoit lui aussi un UUID à la création et est donc persisté : ses
        // drops ne disparaissent pas au rechargement.
        for item in &self.items {
            let Some(uuid) = item.java_uuid else {
                continue;
            };
            let raw = raw_map.get(&uuid);
            current.insert(uuid);
            let nbt = item_entity_nbt(raw, uuid, item);
            let nx = item.position.x.floor() as i32;
            let nz = item.position.z.floor() as i32;
            if let Some((ox, _, oz)) = raw.and_then(entity_pos) {
                let old_cx = (ox.floor() as i32).div_euclid(16);
                let old_cz = (oz.floor() as i32).div_euclid(16);
                if (old_cx, old_cz) != (nx.div_euclid(16), nz.div_euclid(16)) {
                    removals.push(mc_anvil::world::EntityRemove {
                        x: ox.floor() as i32,
                        z: oz.floor() as i32,
                        region: region.clone(),
                        uuid,
                    });
                }
            }
            edits.push(mc_anvil::world::EntityEdit {
                x: nx,
                y: item.position.y.floor() as i32,
                z: nz,
                region: region.clone(),
                uuid,
                nbt,
            });
        }

        // Cadres d'objet et tableaux : `Pos`/`Tile*`/`Facing`/`Item`/`variant`
        // réécrits depuis l'état monde ; le NBT d'origine préserve le reste.
        for decoration in &self.worlds.decorations {
            let Some(uuid) = decoration.uuid() else {
                continue;
            };
            let raw = raw_map.get(&uuid);
            current.insert(uuid);
            let nbt =
                crate::world::java_entity::decoration_nbt(raw, uuid, decoration);
            let p = decoration.position();
            let nx = p.x.floor() as i32;
            let nz = p.z.floor() as i32;
            if let Some((ox, _, oz)) = raw.and_then(entity_pos) {
                let old_cx = (ox.floor() as i32).div_euclid(16);
                let old_cz = (oz.floor() as i32).div_euclid(16);
                if (old_cx, old_cz) != (nx.div_euclid(16), nz.div_euclid(16)) {
                    removals.push(mc_anvil::world::EntityRemove {
                        x: ox.floor() as i32,
                        z: oz.floor() as i32,
                        region: region.clone(),
                        uuid,
                    });
                }
            }
            edits.push(mc_anvil::world::EntityEdit {
                x: nx,
                y: p.y.floor() as i32,
                z: nz,
                region: region.clone(),
                uuid,
                nbt,
            });
        }

        // Armor stands : `Pos`/`Motion`/`Rotation`/équipement/poses/flags
        // réécrits depuis l'état monde ; le NBT d'origine préserve le reste.
        for stand in &self.worlds.armor_stands {
            let Some(uuid) = stand.uuid else {
                continue;
            };
            let raw = raw_map.get(&uuid);
            current.insert(uuid);
            let nbt = crate::world::java_entity::armor_stand_nbt(raw, uuid, stand);
            let nx = stand.position.x.floor() as i32;
            let nz = stand.position.z.floor() as i32;
            if let Some((ox, _, oz)) = raw.and_then(entity_pos) {
                let old_cx = (ox.floor() as i32).div_euclid(16);
                let old_cz = (oz.floor() as i32).div_euclid(16);
                if (old_cx, old_cz) != (nx.div_euclid(16), nz.div_euclid(16)) {
                    removals.push(mc_anvil::world::EntityRemove {
                        x: ox.floor() as i32,
                        z: oz.floor() as i32,
                        region: region.clone(),
                        uuid,
                    });
                }
            }
            edits.push(mc_anvil::world::EntityEdit {
                x: nx,
                y: stand.position.y.floor() as i32,
                z: nz,
                region: region.clone(),
                uuid,
                nbt,
            });
        }

        // Entités runtime hors mobs/véhicules (blocs tombants, orbes d'XP,
        // projectiles Œil de l'Ender / fusée / crocs d'Évoker, nuages d'effet) :
        // elles n'ont pas d'UUID Java côté moteur. On les associe à un NBT
        // brut proche (même `id`, rayon 16 blocs) ou on génère un UUID
        // déterministe, puis on sérialise avec les helpers de
        // `world::java_entity` (convertisseurs testés en aller-retour).
        let falling_blocks: Vec<crate::entity::falling_block::FallingBlock> =
            crate::entity::falling_block::with_falling_blocks(|list| list.clone());
        let xp_orbs: Vec<crate::entity::xp_orb::XpOrb> =
            crate::entity::xp_orb::with_xp_orbs(|list| list.clone());
        let projectiles: Vec<crate::entity::mob::projectile::Projectile> =
            crate::entity::mob::projectile::with_projectiles(|list| list.clone());
        let clouds: Vec<crate::entity::boss::AreaEffectCloud> =
            crate::entity::boss::with_area_effect_clouds(|list| list.to_vec());
        let mut live_runtime: HashSet<[i32; 4]> = HashSet::new();
        for (index, falling) in falling_blocks.iter().enumerate() {
            let position = (falling.position.x, falling.position.y, falling.position.z);
            push_runtime_entity_edit(
                &mut edits,
                &mut current,
                &mut live_runtime,
                &region,
                "minecraft:falling_block",
                position,
                falling.age,
                index,
                &raw_map,
                |raw, uuid| {
                    crate::world::java_entity::falling_block_nbt(raw, uuid, falling)
                },
            );
        }
        for (index, orb) in xp_orbs.iter().enumerate() {
            let position = (orb.position.x, orb.position.y, orb.position.z);
            push_runtime_entity_edit(
                &mut edits,
                &mut current,
                &mut live_runtime,
                &region,
                "minecraft:experience_orb",
                position,
                orb.age,
                index,
                &raw_map,
                |raw, uuid| crate::world::java_entity::experience_orb_nbt(raw, uuid, orb),
            );
        }
        for (index, projectile) in projectiles.iter().enumerate() {
            use crate::entity::mob::projectile::ProjectileKind;
            let id = match projectile.kind {
                ProjectileKind::EyeOfEnder => "minecraft:eye_of_ender",
                ProjectileKind::FireworkRocket => "minecraft:firework_rocket",
                ProjectileKind::EvokerFangs => "minecraft:evoker_fangs",
                _ => continue,
            };
            let position = (
                projectile.position.x,
                projectile.position.y,
                projectile.position.z,
            );
            match projectile.kind {
                ProjectileKind::EyeOfEnder => push_runtime_entity_edit(
                    &mut edits,
                    &mut current,
                    &mut live_runtime,
                    &region,
                    id,
                    position,
                    projectile.age,
                    index,
                    &raw_map,
                    |raw, uuid| {
                        crate::world::java_entity::eye_of_ender_nbt(raw, uuid, projectile)
                    },
                ),
                ProjectileKind::FireworkRocket => push_runtime_entity_edit(
                    &mut edits,
                    &mut current,
                    &mut live_runtime,
                    &region,
                    id,
                    position,
                    projectile.age,
                    index,
                    &raw_map,
                    |raw, uuid| {
                        crate::world::java_entity::firework_rocket_nbt(raw, uuid, projectile)
                    },
                ),
                ProjectileKind::EvokerFangs => push_runtime_entity_edit(
                    &mut edits,
                    &mut current,
                    &mut live_runtime,
                    &region,
                    id,
                    position,
                    projectile.age,
                    index,
                    &raw_map,
                    |raw, uuid| {
                        crate::world::java_entity::evoker_fangs_nbt(raw, uuid, projectile)
                    },
                ),
                _ => {}
            }
        }
        for (index, cloud) in clouds.iter().enumerate() {
            let position = cloud.position();
            let position = (position.x, position.y, position.z);
            push_runtime_entity_edit(
                &mut edits,
                &mut current,
                &mut live_runtime,
                &region,
                "minecraft:area_effect_cloud",
                position,
                cloud.tick_count(),
                index,
                &raw_map,
                |raw, uuid| {
                    crate::world::java_entity::area_effect_cloud_nbt(raw, uuid, cloud)
                },
            );
        }
        // Entités runtime disparues depuis la sauvegarde précédente (même
        // session) : retrait du monde Java, pas de résurrection par le NBT
        // brut resté dans la carte.
        let tracked = EXPORTED_RUNTIME_ENTITIES.with(|tracked| {
            tracked
                .borrow()
                .get(&self.world_dir)
                .cloned()
                .unwrap_or_default()
        });
        for uuid in tracked.difference(&live_runtime) {
            if let Some(raw) = raw_map.remove(uuid) {
                if let Some((x, _, z)) = entity_pos(&raw) {
                    removals.push(mc_anvil::world::EntityRemove {
                        x: x.floor() as i32,
                        z: z.floor() as i32,
                        region: region.clone(),
                        uuid: *uuid,
                    });
                }
            }
        }
        EXPORTED_RUNTIME_ENTITIES.with(|tracked| {
            // On conserve aussi les UUID déjà retirés : un `export_java_world`
            // non mutant relit la source inchangée et doit continuer à retirer
            // l'entité (idempotent) au lieu de la rééminer depuis son NBT brut.
            if !live_runtime.is_empty() {
                tracked
                    .borrow_mut()
                    .entry(self.world_dir.clone())
                    .or_default()
                    .extend(live_runtime);
            }
        });

        // Bateaux et wagonnets : l'état moteur est réécrit dans le NBT brut
        // (position, mouvement, inventaire) quand une entité runtime du même
        // type se trouve à proximité. Les véhicules importés sont instanciés
        // par `spawn_java_entities` ; sans correspondance (entité non simulée
        // d'un mod, ancienne sauvegarde) le NBT reste réémis tel quel.
        // L'appariement par proximité est nécessaire car `Boat`/`Minecart`
        // n'ont pas d'UUID Java (les vues de sauvegarde natives non plus) ; il
        // est restreint au même type et à un rayon de 16 blocs.
        let mut used_boats = vec![false; self.worlds.boats.len()];
        let mut used_carts = vec![false; self.worlds.minecarts.len()];
        for (&uuid, raw) in &raw_map {
            if current.contains(&uuid) {
                continue;
            }
            let Some(id) = raw.get("id").and_then(Tag::as_str) else {
                continue;
            };
            let old_pos = entity_pos(raw);
            // `entity_pos` renvoie le Y **Java** ; les positions moteur sont
            // décalées de +64 (comme `parse_entity`).
            let (raw_x, raw_y, raw_z) = old_pos
                .map(|(x, y, z)| (x as f32, (y + 64.0) as f32, z as f32))
                .unwrap_or((f32::INFINITY, f32::INFINITY, f32::INFINITY));
            let mut pushed = false;
            if crate::world::java_entity::is_boat_entity_id(id) {
                let chest = crate::world::java_entity::is_chest_boat_id(id);
                let mut best: Option<(usize, f32)> = None;
                for (index, boat) in self.worlds.boats.iter().enumerate() {
                    if used_boats[index] || boat.chest != chest {
                        continue;
                    }
                    let d = (boat.position.x - raw_x).powi(2)
                        + (boat.position.y - raw_y).powi(2)
                        + (boat.position.z - raw_z).powi(2);
                    if d <= 16.0 * 16.0 && best.map_or(true, |(_, bd)| d < bd) {
                        best = Some((index, d));
                    }
                }
                if let Some((index, _)) = best {
                    used_boats[index] = true;
                    let boat = &self.worlds.boats[index];
                    let nbt = crate::world::java_entity::boat_entity_nbt(Some(raw), uuid, boat);
                    let nx = boat.position.x.floor() as i32;
                    let nz = boat.position.z.floor() as i32;
                    if let Some((ox, _, oz)) = old_pos {
                        if (ox.floor() as i32).div_euclid(16) != nx.div_euclid(16)
                            || (oz.floor() as i32).div_euclid(16) != nz.div_euclid(16)
                        {
                            removals.push(mc_anvil::world::EntityRemove {
                                x: ox.floor() as i32,
                                z: oz.floor() as i32,
                                region: region.clone(),
                                uuid,
                            });
                        }
                    }
                    edits.push(mc_anvil::world::EntityEdit {
                        x: nx,
                        y: (boat.position.y - 64.0).floor() as i32,
                        z: nz,
                        region: region.clone(),
                        uuid,
                        nbt,
                    });
                    current.insert(uuid);
                    pushed = true;
                }
            } else if crate::world::java_entity::is_minecart_entity_id(id) {
                let short = id.strip_prefix("minecraft:").unwrap_or(id);
                let mut best: Option<(usize, f32)> = None;
                for (index, cart) in self.worlds.minecarts.iter().enumerate() {
                    if used_carts[index] || cart.kind.entity_name() != short {
                        continue;
                    }
                    let d = (cart.position.x - raw_x).powi(2)
                        + (cart.position.y - raw_y).powi(2)
                        + (cart.position.z - raw_z).powi(2);
                    if d <= 16.0 * 16.0 && best.map_or(true, |(_, bd)| d < bd) {
                        best = Some((index, d));
                    }
                }
                if let Some((index, _)) = best {
                    used_carts[index] = true;
                    let cart = &self.worlds.minecarts[index];
                    let nbt =
                        crate::world::java_entity::minecart_entity_nbt(Some(raw), uuid, cart);
                    let nx = cart.position.x.floor() as i32;
                    let nz = cart.position.z.floor() as i32;
                    if let Some((ox, _, oz)) = old_pos {
                        if (ox.floor() as i32).div_euclid(16) != nx.div_euclid(16)
                            || (oz.floor() as i32).div_euclid(16) != nz.div_euclid(16)
                        {
                            removals.push(mc_anvil::world::EntityRemove {
                                x: ox.floor() as i32,
                                z: oz.floor() as i32,
                                region: region.clone(),
                                uuid,
                            });
                        }
                    }
                    edits.push(mc_anvil::world::EntityEdit {
                        x: nx,
                        y: (cart.position.y - 64.0).floor() as i32,
                        z: nz,
                        region: region.clone(),
                        uuid,
                        nbt,
                    });
                    current.insert(uuid);
                    pushed = true;
                }
            }
            if pushed {
                continue;
            }
            // Entité non simulée (bateau, wagonnet, bouchon de pêche, entité de
            // mod) : le moteur ne la possède pas, elle reste la propriété du
            // monde Java. On la réémet **telle quelle** à sa position d'origine
            // au lieu de la retirer (sinon un simple export effacerait tous les
            // véhicules du monde). Aucun UUID n'est réinventé.
            let managed = raw
                .get("id")
                .and_then(Tag::as_str)
                .is_some_and(is_engine_managed_entity_id);
            if !managed {
                if let Some((x, y, z)) = entity_pos(raw) {
                    edits.push(mc_anvil::world::EntityEdit {
                        x: x.floor() as i32,
                        y: y.floor() as i32,
                        z: z.floor() as i32,
                        region: region.clone(),
                        uuid,
                        nbt: raw.clone(),
                    });
                }
                continue;
            }
            // Java imbrique les passagers dans le NBT du véhicule
            // (`Entity.save`, Entity.java:1634-1647 `Passengers`) et le moteur ne
            // les modélise pas : retirer le véhicule les supprimerait. On les
            // « détache » donc en entités de premier niveau (UUID/NBT préservés)
            // avant le retrait du véhicule.
            if let Some(passengers) = raw.get("Passengers").and_then(Tag::as_list) {
                for passenger in passengers {
                    if let (Some((px, py, pz)), Some(puuid)) =
                        (entity_pos(passenger), entity_uuid(passenger))
                    {
                        edits.push(mc_anvil::world::EntityEdit {
                            x: px.floor() as i32,
                            y: py.floor() as i32,
                            z: pz.floor() as i32,
                            region: region.clone(),
                            uuid: puuid,
                            nbt: passenger.clone(),
                        });
                    }
                }
            }
            if let Some((x, _, z)) = entity_pos(raw) {
                removals.push(mc_anvil::world::EntityRemove {
                    x: x.floor() as i32,
                    z: z.floor() as i32,
                    region: region.clone(),
                    uuid,
                });
            }
        }
        (edits, removals)
    }

    /// Clé de dimension du monde courant (builtin si le monde n'est pas
    /// chargé).
    fn java_dimension_key(&self) -> crate::world::dimension_key::DimensionKey {
        self.world
            .lock()
            .ok()
            .map(|world| world.dimension_key)
            .unwrap_or(crate::world::dimension_key::DimensionKey::OVERWORLD)
    }

    fn java_dimension(
        &self,
    ) -> (
        crate::world::gen::dimension::Dimension,
        crate::world::dimension_key::DimensionKey,
    ) {
        let key = self.java_dimension_key();
        let dimension = key
            .builtin_dim()
            .unwrap_or(crate::world::gen::dimension::Dimension::Overworld);
        (dimension, key)
    }

    /// Dossier relatif `region/` de la dimension courante (custom inclus).
    fn java_region_dir(&self) -> String {
        let key = self.java_dimension_key();
        crate::world::java::region_rel_dir_for_key(key.as_str())
            .unwrap_or_else(|| "region".to_string())
    }

    /// Dossier relatif `entities/` de la dimension courante (custom inclus).
    fn java_entity_dir(&self) -> String {
        let key = self.java_dimension_key();
        crate::world::java::entity_rel_dir_for_key(key.as_str())
            .unwrap_or_else(|| "entities".to_string())
    }

    /// Dossier relatif `poi/` de la dimension courante (custom inclus).
    fn java_poi_dir(&self) -> String {
        let key = self.java_dimension_key();
        crate::world::java::poi_rel_dir_for_key(key.as_str()).unwrap_or_else(|| "poi".to_string())
    }

    /// POI du registre moteur à exporter vers le dossier `poi/` de la
    /// dimension courante.
    ///
    /// Les POI importés d'un monde Java gardent leur ResourceLocation exacte
    /// (profession, portail…) quand le type moteur correspond ; un bloc de
    /// travail remplacé est re-dérivé du bloc réel. Un `JobSite` dont le bloc
    /// n'est pas identifiable (chunk déchargé et aucune donnée Java) est
    /// ignoré : mieux vaut ne pas écrire un type Java invalide, qui ferait
    /// rejeter toute la section par le codec Vanilla.
    fn java_poi_edits(&self) -> Vec<mc_anvil::poi::PoiRecordEdit> {
        let poi = self.java_poi_dir();
        let key = self.java_dimension_key();
        let world = match self.world.lock() {
            Ok(world) => world,
            Err(_) => return Vec::new(),
        };
        let raw: std::collections::HashMap<[i32; 3], String> = world
            .java_world
            .as_ref()
            .map(|java| java.poi_records_by_key(key))
            .unwrap_or_default()
            .into_iter()
            .map(|record| (record.pos, record.kind))
            .collect();

        let mut out = Vec::new();
        for record in world.pois().iter() {
            let java_y = record.pos.y - 64;
            if !(-64..=319).contains(&java_y) {
                continue;
            }
            let block = world.get_block_world(record.pos.x, record.pos.y, record.pos.z);
            let block_name = (block != 0).then(|| crate::minecraft_data::block_name(block));
            let pos = [record.pos.x, java_y, record.pos.z];
            let derived = java_poi_type(record.kind, block_name);
            let kind = match raw.get(&pos) {
                Some(raw_kind)
                    if crate::world::java::poi_kind_from_java(raw_kind) == Some(record.kind) =>
                {
                    match derived {
                        // Le bloc fait foi s'il a changé de profession.
                        Some(derived) if derived != raw_kind => derived.to_string(),
                        _ => raw_kind.clone(),
                    }
                }
                _ => match derived {
                    Some(derived) => derived.to_string(),
                    None => continue,
                },
            };
            let free_tickets = i32::from(record.free_tickets).min(java_poi_max_tickets(&kind));
            out.push(mc_anvil::poi::PoiRecordEdit {
                x: record.pos.x,
                y: java_y,
                z: record.pos.z,
                kind,
                free_tickets,
                poi: poi.clone(),
            });
        }
        out
    }

    /// Block entities du registre runtime sérialisées en NBT Anvil, plus les
    /// retraits des BE importées qui n'existent plus côté moteur.
    ///
    /// Une BE **connue et importée** est retirée quand son entrée de registre a
    /// disparu (bloc cassé/remplacé) ou quand le bloc chargé n'est plus celui
    /// d'origine. Les BE inconnues (panneaux, feux de camp, crânes…) ne sont
    /// jamais retirées : leur NBT brut reste intact. Une nouvelle BE moteur
    /// absente de la carte brute est sérialisée avec un template (coffre,
    /// fourneau, hopper, bloc suspect…) ; panneaux/feux de camp et doubles
    /// coffres ne sont pas modélisés.
    fn java_block_entity_edits(
        &self,
    ) -> (
        Vec<mc_anvil::world::BlockEntityEdit>,
        Vec<mc_anvil::world::BlockEntityRemove>,
    ) {
        let region = self.java_region_dir();
        let mut edits = Vec::new();
        for saved in block_entity::export_all() {
            let pos = (
                saved.pos[0] as i32,
                saved.pos[1] as i32,
                saved.pos[2] as i32,
            );
            let Some(be) = block_entity::get(pos) else {
                continue;
            };
            let original = self.java_block_entity_raw.get(&pos);
            let block_id = self
                .world
                .lock()
                .ok()
                .map(|world| world.get_block_world(pos.0, pos.1, pos.2))
                .unwrap_or(0);
            if let Some(nbt) = block_entity_nbt_for(pos, &be, original, block_id) {
                edits.push(mc_anvil::world::BlockEntityEdit {
                    x: pos.0,
                    y: pos.1 - 64,
                    z: pos.2,
                    region: region.clone(),
                    nbt,
                });
            }
        }

        // Alambics : état hors énum `BlockEntity` (`container::brewing`),
        // export `BrewingStandBlockEntity.saveAdditional` fidèle (`Items`,
        // `BrewTime` Short, `Fuel` Byte) en conservant le compound brut
        // d'origine. Un état dont le bloc a été remplacé n'est pas réémis (le
        // retrait ci-dessous le supprime du monde Java).
        for saved in crate::container::brewing::export_states() {
            let pos = (
                saved.pos[0] as i32,
                saved.pos[1] as i32,
                saved.pos[2] as i32,
            );
            let Some(state) = crate::container::brewing::state_at(pos) else {
                continue;
            };
            let loaded_block = self.world.lock().ok().and_then(|world| {
                let (cx, cz) = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                world
                    .chunks
                    .contains_key(&(cx, cz))
                    .then(|| world.get_block_world(pos.0, pos.1, pos.2))
            });
            if let Some(block) = loaded_block {
                if crate::minecraft_data::block_name(block) != "brewing_stand" {
                    continue;
                }
            }
            let original = self.java_block_entity_raw.get(&pos);
            let nbt = brewing_stand_nbt(pos, &state, original);
            edits.push(mc_anvil::world::BlockEntityEdit {
                x: pos.0,
                y: pos.1 - 64,
                z: pos.2,
                region: region.clone(),
                nbt,
            });
        }

        // Blocs de commande : registre du monde (hors registre global), export
        // `CommandBlockEntity` + `BaseCommandBlock` fidèle.
        if let Ok(world) = self.world.lock() {
            for (&pos, data) in &world.command_blocks.blocks {
                let original = self.java_block_entity_raw.get(&pos);
                let nbt =
                    crate::world::command_block::to_anvil(original, pos, data);
                edits.push(mc_anvil::world::BlockEntityEdit {
                    x: pos.0,
                    y: pos.1 - 64,
                    z: pos.2,
                    region: region.clone(),
                    nbt,
                });
            }
        }

        let mut removals = Vec::new();
        let world = self.world.lock().ok();
        // Ruches/nids : registre dédié, export `BeehiveBlockEntity.saveAdditional`
        // (`Bees` + `FlowerPos`) en conservant les champs inconnus du NBT brut.
        for (pos, state) in crate::world::block_entity::beehive::all_states() {
            if let Some(world) = world.as_ref() {
                let (cx, cz) = (pos.x.div_euclid(16), pos.z.div_euclid(16));
                if world.chunks.contains_key(&(cx, cz)) {
                    let block = world.get_block_world(pos.x, pos.y, pos.z);
                    if !crate::world::block_entity::beehive::is_beehive_block(block) {
                        continue;
                    }
                }
            }
            let engine_pos = (pos.x, pos.y, pos.z);
            let original = self.java_block_entity_raw.get(&engine_pos);
            let nbt = crate::world::block_entity::beehive::to_anvil(original, pos, &state);
            edits.push(mc_anvil::world::BlockEntityEdit {
                x: pos.x,
                y: pos.y - 64,
                z: pos.z,
                region: region.clone(),
                nbt,
            });
        }
        // Passerelles de l'End : carte `World::end_gateways` (hors registre
        // générique), export `TheEndGatewayBlockEntity.saveAdditional` :
        // `Age` toujours, `ExitPortal` seulement s'il existe, `ExactTeleport`
        // seulement s'il est vrai ; les champs inconnus du compound brut sont
        // conservés.
        if let Some(world) = world.as_ref() {
            for (&pos, state) in &world.end_gateways {
                let java_y = pos.1 - 64;
                if !(-64..=319).contains(&java_y) {
                    continue;
                }
                let original = self.java_block_entity_raw.get(&pos);
                let mut nbt = match original {
                    Some(raw)
                        if raw.as_compound().is_some()
                            && raw.get("id").and_then(Tag::as_str)
                                == Some("minecraft:end_gateway") =>
                    {
                        raw.clone()
                    }
                    _ => Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:end_gateway".to_string()),
                    )]),
                };
                nbt.set("x", Tag::Int(pos.0));
                nbt.set("y", Tag::Int(java_y));
                nbt.set("z", Tag::Int(pos.2));
                nbt.remove("ExitPortal");
                nbt.remove("ExactTeleport");
                let state_nbt = state.to_nbt();
                if let Some(entries) = state_nbt.as_compound() {
                    for (key, value) in entries {
                        nbt.set(key, value.clone());
                    }
                }
                edits.push(mc_anvil::world::BlockEntityEdit {
                    x: pos.0,
                    y: java_y,
                    z: pos.2,
                    region: region.clone(),
                    nbt,
                });
            }
        }
        for (&pos, original) in &self.java_block_entity_raw {
            let Some(id) = original.get("id").and_then(Tag::as_str) else {
                continue;
            };
            // Une BE hors monde n'a jamais été importée : ne pas la retirer.
            let java_y = pos.1 - 64;
            if !(-64..=319).contains(&java_y) {
                continue;
            }
            if let Some(mode) =
                crate::world::command_block::mode_for_java_id(id)
            {
                let still_there = match world.as_ref() {
                    Some(world) => {
                        let (cx, cz) =
                            (pos.0.div_euclid(16), pos.2.div_euclid(16));
                        if world.chunks.contains_key(&(cx, cz)) {
                            let block =
                                world.get_block_world(pos.0, pos.1, pos.2);
                            crate::world::command_block::mode_for_block_name(
                                crate::minecraft_data::block_name(block),
                            ) == Some(mode)
                        } else {
                            world
                                .command_blocks
                                .get(&pos)
                                .map(|data| data.mode)
                                == Some(mode)
                        }
                    }
                    // Verrou indisponible : ne pas retirer par prudence.
                    None => true,
                };
                if !still_there {
                    removals.push(mc_anvil::world::BlockEntityRemove {
                        x: pos.0,
                        y: java_y,
                        z: pos.2,
                        region: region.clone(),
                    });
                }
                continue;
            }
            if id == "minecraft:end_gateway" {
                let still_there = match world.as_ref() {
                    Some(world) => {
                        let (cx, cz) = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                        if world.chunks.contains_key(&(cx, cz)) {
                            crate::world::block::portal::is_end_gateway_state(
                                world.get_state_world(pos.0, pos.1, pos.2),
                            )
                        } else {
                            world.end_gateways.contains_key(&pos)
                        }
                    }
                    None => true,
                };
                if !still_there {
                    removals.push(mc_anvil::world::BlockEntityRemove {
                        x: pos.0,
                        y: java_y,
                        z: pos.2,
                        region: region.clone(),
                    });
                }
                continue;
            }
            if id == "minecraft:brewing_stand" {
                // `Alambic` : registre dédié `container::brewing` (le bloc
                // chargé fait foi ; chunk déchargé : l'état enregistré).
                let still_there = match world.as_ref() {
                    Some(world) => {
                        let (cx, cz) = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                        if world.chunks.contains_key(&(cx, cz)) {
                            crate::minecraft_data::block_name(
                                world.get_block_world(pos.0, pos.1, pos.2),
                            ) == "brewing_stand"
                        } else {
                            crate::container::brewing::state_at(pos).is_some()
                        }
                    }
                    None => true,
                };
                if !still_there {
                    removals.push(mc_anvil::world::BlockEntityRemove {
                        x: pos.0,
                        y: java_y,
                        z: pos.2,
                        region: region.clone(),
                    });
                }
                continue;
            }
            if id == "minecraft:beehive" {
                let still_there = match world.as_ref() {
                    Some(world) => {
                        let (cx, cz) =
                            (pos.0.div_euclid(16), pos.2.div_euclid(16));
                        if world.chunks.contains_key(&(cx, cz)) {
                            let block =
                                world.get_block_world(pos.0, pos.1, pos.2);
                            crate::world::block_entity::beehive::is_beehive_block(block)
                        } else {
                            crate::world::block_entity::beehive::state(
                                crate::world::gen::feature::Pos::new(pos.0, pos.1, pos.2),
                            )
                            .is_some()
                        }
                    }
                    None => true,
                };
                if !still_there {
                    removals.push(mc_anvil::world::BlockEntityRemove {
                        x: pos.0,
                        y: java_y,
                        z: pos.2,
                        region: region.clone(),
                    });
                }
                continue;
            }
            let Some(kind) = imported_be_kind(id) else {
                continue;
            };
            let mut still_there = None;
            if let Some(world) = world.as_ref() {
                let (cx, cz) = (pos.0.div_euclid(16), pos.2.div_euclid(16));
                if world.chunks.contains_key(&(cx, cz)) {
                    let block = world.get_block_world(pos.0, pos.1, pos.2);
                    still_there = Some(java_be_block_matches(id, block));
                }
            }
            let still_there = match still_there {
                // Chunk chargé : le bloc fait foi (une moitié de double coffre
                // n'a pas d'entrée propre au registre mais son bloc existe).
                Some(matches) => matches,
                // Chunk déchargé : le registre fait foi ; pour un coffre, une
                // moitié peut être stockée à la clé canonique du couple.
                None => {
                    block_entity::kind_at(pos) == Some(kind)
                        || (kind == BlockEntityKind::Chest && double_chest_partner_registered(pos))
                }
            };
            if still_there {
                continue;
            }
            removals.push(mc_anvil::world::BlockEntityRemove {
                x: pos.0,
                y: java_y,
                z: pos.2,
                region: region.clone(),
            });
        }

        // Une BE du registre peut être encore présente alors que son bloc a été
        // remplacé (élagage pas encore passé) : le retrait doit gagner sur
        // l'édition du même type, sinon le patch la réinsérerait après coup. Une
        // BE d'un **autre** type au même emplacement reste une édition.
        edits.retain(|edit| {
            let pos = (edit.x, edit.y + 64, edit.z);
            if !removals.iter().any(|r| (r.x, r.y + 64, r.z) == pos) {
                return true;
            }
            let raw_kind = self
                .java_block_entity_raw
                .get(&pos)
                .and_then(|raw| raw.get("id").and_then(Tag::as_str))
                .and_then(imported_be_kind);
            let edit_kind = edit
                .nbt
                .get("id")
                .and_then(Tag::as_str)
                .and_then(imported_be_kind);
            raw_kind.is_none() || edit_kind != raw_kind
        });

        (edits, removals)
    }

    /// Construit les éditions de blocs (y monde) et l'état joueur à écrire.
    fn java_edits(
        &self,
    ) -> (
        Vec<mc_anvil::world::BlockEdit>,
        Option<mc_anvil::world::PlayerEdit>,
        usize,
    ) {
        let key = self.java_dimension_key();
        let region = self.java_region_dir();
        let mut edits = Vec::new();
        let mut skipped = 0usize;
        for (&(x, y, z), &state) in &self.modified_blocks {
            // `modified_blocks` stocke le y **moteur** (0..383) ; Anvil attend
            // le y monde (-64..319).
            let world_y = y - 64;
            if !(-64..=319).contains(&world_y) {
                skipped += 1;
                continue;
            }
            match crate::world::java_state::state_to_anvil(state) {
                Some((name, properties)) => edits.push(mc_anvil::world::BlockEdit {
                    x,
                    y: world_y,
                    z,
                    name,
                    properties,
                    region: region.clone(),
                }),
                None => skipped += 1,
            }
        }

        // Inventaire : on repart de la liste moteur ; si une pile est au même
        // slot avec le même id que dans le Java d'origine, on réutilise son
        // `raw` (enchantements/nom/lore préservés). Une pile déplacée ou
        // remplacée est réécrite sans NBT (limite M3 v2).
        let inventory = self.java_player_source.as_ref().map(|source| {
            let mut items = Vec::new();
            for (slot, stack) in self.inventory.slots.iter().enumerate() {
                if stack.is_empty() {
                    continue;
                }
                let name = if stack.item {
                    crate::minecraft_data::item_name_by_id(stack.id as u32)
                } else {
                    let name = crate::minecraft_data::block_name(stack.id);
                    (!name.is_empty() && name != "?").then_some(name)
                };
                let Some(name) = name else { continue };
                let id = format!("minecraft:{name}");
                let original = source
                    .inventory
                    .iter()
                    .find(|item| engine_slot_from_java(item.slot) == Some(slot) && item.id == id);
                let meta = self.inventory.meta(slot);
                let damage = meta.map_or(stack.damage as i32, |m| m.damage);
                // Repart du compound brut (champs inconnus préservés), met à
                // jour Count/Slot/Damage et réécrit le `tag` depuis `ItemMeta`.
                let mut raw = match original {
                    Some(item) => item.raw.clone(),
                    None => Tag::Compound(vec![
                        ("id".to_string(), Tag::String(id.clone())),
                        ("Count".to_string(), Tag::Byte(stack.count.min(127) as i8)),
                        (
                            "Slot".to_string(),
                            Tag::Byte(java_slot_from_engine(slot) as i8),
                        ),
                    ]),
                };
                if raw.as_compound().is_some() {
                    raw.set("Count", Tag::Byte(stack.count.min(127) as i8));
                    raw.set("Slot", Tag::Byte(java_slot_from_engine(slot) as i8));
                    if damage != 0 {
                        raw.set("Damage", Tag::Int(damage));
                    } else {
                        raw.remove("Damage");
                    }
                    if let Some(meta) = meta {
                        write_item_meta(&mut raw, meta);
                    }
                }
                items.push(mc_anvil::world::PlayerItem {
                    // Armure 36..39 → 100..103, off-hand 40 → 150.
                    slot: java_slot_from_engine(slot),
                    id,
                    count: stack.count as u32,
                    damage,
                    raw: Some(raw),
                });
            }
            items
        });

        let source_uuid = self
            .java_player_source
            .as_ref()
            .and_then(|player| player.uuid);
        let player_uuid = source_uuid.unwrap_or(
            crate::world::block_entity::ender_chest::LOCAL_PLAYER_UUID,
        );
        // État vivant d'un coffre de l'Ender ouvert (non encore replié dans le
        // registre) : on le superpose avant d'exporter `EnderItems`.
        let mut ender_registry = self.ender_chests.clone();
        if let Some(c) = &self.container {
            if let (Some(owner), Some(state)) = (c.ender_player, c.ender.as_ref()) {
                ender_registry.store(owner, state.clone());
            }
        }
        let ender_items = ender_registry.java_items(player_uuid);
        let player = self
            .player
            .as_ref()
            .map(|player| mc_anvil::world::PlayerEdit {
                uuid: source_uuid,
                pos: [
                    player.position.x as f64,
                    (player.position.y - 64.0) as f64,
                    player.position.z as f64,
                ],
                rotation: [player.camera.yaw, player.camera.pitch],
                health: Some(self.player_health.health),
                food: Some(self.player_health.food.food_level()),
                saturation: Some(self.player_health.food.saturation_level()),
                exhaustion: Some(self.player_health.food.exhaustion_level()),
                // XP/effets pas simulés : on conserve les valeurs Java d'origine.
                xp_level: None,
                xp_progress: None,
                xp_total: None,
                inventory,
                ender_items,
                selected_slot: Some(self.inventory.hotbar_selected as i32),
                dimension: Some(key.as_str().to_string()),
                shoulder_left: Some(self.java_shoulder_tag(
                    self.worlds.shoulder_left.as_ref(),
                    player_uuid,
                )),
                shoulder_right: Some(self.java_shoulder_tag(
                    self.worlds.shoulder_right.as_ref(),
                    player_uuid,
                )),
                warden_spawn_tracker: Some(
                    self.world
                        .lock()
                        .map(|world| world.local_player.tracker.to_java_tag())
                        .unwrap_or_else(|_| mc_anvil::nbt::Tag::Compound(Vec::new())),
                ),
                last_death_location: self
                    .worlds
                    .last_death_location
                    .as_ref()
                    .map(|(dimension, pos)| {
                        (
                            dimension.clone(),
                            [pos[0], pos[1].saturating_sub(64), pos[2]],
                        )
                    }),
            });
        (edits, player, skipped)
    }

    /// Importe les POI Java de la dimension courante dans le registre moteur
    /// (`World.pois`), en lecture seule. Idempotent.
    ///
    /// Appelé au chargement d'un monde Java (via les imports de block entities
    /// et de joueur) ; une dimension sans région `poi/` ne fait rien.
    pub fn import_java_pois(&mut self) -> usize {
        let imported = self
            .world
            .lock()
            .map(|mut world| world.load_java_pois())
            .unwrap_or(0);
        if imported > 0 {
            eprintln!("[JAVA] POI importés : {imported}");
        }
        imported
    }

    /// Instancie les entités Java runtime hors mobs/items/véhicules :
    /// `falling_block`, `experience_orb`, `eye_of_ender`, `firework_rocket`,
    /// `evoker_fangs` et `area_effect_cloud` via les convertisseurs de
    /// `world::java_entity` (aller-retour NBT testé), dans les registres
    /// thread-local du moteur (`entity::falling_block`, `entity::xp_orb`,
    /// `entity::mob::projectile`, `entity::boss`). Le NBT brut est aussi
    /// conservé dans `java_entity_raw` pour préserver les champs non
    /// modélisés (`TileEntityData`, `Owner`, `Potion`…).
    ///
    /// **Branchement** : à appeler depuis le chargement d'une dimension Java
    /// (`app::session`, `app::mobs`, hors de ce lot) avec les entités de
    /// `JavaWorld` ; en attendant, ces entités restent réémises telles quelles
    /// depuis le NBT brut (aucune perte, mais pas de simulation runtime).
    pub fn spawn_java_runtime_entities(
        &mut self,
        entities: &[crate::world::java::JavaEntity],
    ) -> usize {
        let mut spawned = 0usize;
        for entity in entities {
            let keep_raw =
                |app: &mut App| {
                    if let Some(uuid) = entity.uuid {
                        app.java_entity_raw
                            .entry(uuid)
                            .or_insert_with(|| entity.raw.clone());
                    }
                };
            if let Some(falling) =
                crate::world::java_entity::falling_block_from_java(entity)
            {
                crate::entity::falling_block::spawn_falling_block(falling);
                keep_raw(self);
                spawned += 1;
                continue;
            }
            if let Some(orb) =
                crate::world::java_entity::experience_orb_from_java(entity)
            {
                crate::entity::xp_orb::spawn_xp_orb(orb);
                keep_raw(self);
                spawned += 1;
                continue;
            }
            if let Some(projectile) =
                crate::world::java_entity::eye_of_ender_from_java(entity, &mut self.rng)
            {
                crate::entity::mob::projectile::spawn_projectile(projectile);
                keep_raw(self);
                spawned += 1;
                continue;
            }
            if let Some(projectile) =
                crate::world::java_entity::firework_rocket_from_java(entity, &mut self.rng)
            {
                crate::entity::mob::projectile::spawn_projectile(projectile);
                keep_raw(self);
                spawned += 1;
                continue;
            }
            if let Some(projectile) =
                crate::world::java_entity::evoker_fangs_from_java(entity, &mut self.rng)
            {
                crate::entity::mob::projectile::spawn_projectile(projectile);
                keep_raw(self);
                spawned += 1;
                continue;
            }
            if let Some(cloud) =
                crate::world::java_entity::area_effect_cloud_from_java(entity)
            {
                crate::entity::boss::push_area_effect_cloud(cloud);
                keep_raw(self);
                spawned += 1;
            }
        }
        spawned
    }

    /// Instancie les block entities Java connues (coffres, générateurs,
    /// hoppers, fourneaux, tonneaux, distributeurs, blocs suspects, crânes,
    /// juke-box, tables d'enchantement, blocs jigsaw, ruches, feux de camp et
    /// alambics). Les types non modélisés restent dans le NBT brut du chunk.
    ///
    /// Le registre moteur est global et indexé par position ; on n'importe que
    /// l'Overworld (M2) et on convertit `y` monde → `y` moteur (`+ 64`).
    pub fn import_java_block_entities(&mut self, list: &[JavaBlockEntity]) {
        // Le registre moteur est global (clé = position seule) : on le vide
        // avant d'importer une dimension, sinon les coffres Overworld et
        // Nether partageant des coordonnées se mélangent.
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        if let Ok(mut world) = self.world.lock() {
            world.command_blocks.clear();
        }
        let mut imported = 0usize;
        let mut skipped = 0usize;
        for be in list {
            let (x, y, z) = be.pos;
            if !(-64..=319).contains(&y) {
                skipped += 1;
                continue;
            }
            let pos = (x, y + 64, z);
            // `BaseContainerBlockEntity.lockKey` : verrou typé décodé du NBT
            // Java (`Lock`), restauré dans la table latérale runtime (la boîte
            // de shulker le recopie aussi dans `ShulkerBoxState.lock` plus
            // bas). Persisté en `SavedBlockEntity.extra["lock_key"]`.
            if let Some(lock) = be.kind.lock_code() {
                block_entity::store_lock_code(pos, lock);
            }
            if be.kind.is_side_nameable_container() {
                block_entity::store_container_custom_name(
                    pos,
                    be.kind.container_custom_name(),
                );
            }
            match &be.kind {
                JavaBeKind::Chest { items, .. }
                | JavaBeKind::TrappedChest { items, .. }
                | JavaBeKind::Container { items, .. }
                | JavaBeKind::BrewingStand { items, .. }
                | JavaBeKind::ChiseledBookShelf { items, .. }
                | JavaBeKind::ShulkerBox { items, .. }
                | JavaBeKind::Campfire { items, .. } => store_slot_raws(pos, items),
                JavaBeKind::Brushable { item: Some(item), .. }
                | JavaBeKind::Jukebox {
                    record: Some(item),
                    ..
                }
                | JavaBeKind::Lectern {
                    book: Some(item),
                    ..
                } => store_slot_raws(pos, std::slice::from_ref(item)),
                _ => {}
            }
            // Passerelles de l'End (`minecraft:end_gateway`) : état dans la
            // carte `World::end_gateways` (hors registre générique), relu par
            // `TheEndGatewayBlockEntity.load` (`Age`/`ExitPortal`/
            // `ExactTeleport`).
            if be.id == "minecraft:end_gateway" {
                let state = crate::world::block_entity::end_gateway::EndGatewayState::from_nbt(
                    &be.raw,
                );
                if let Ok(mut world) = self.world.lock() {
                    world.end_gateways.insert(pos, state);
                }
                imported += 1;
                continue;
            }
            if be.id == "minecraft:beehive" {
                let mut state = crate::world::block_entity::beehive::from_anvil(&be.raw);
                if let Ok(world) = self.world.lock() {
                    let block_state = world.get_state_world(pos.0, pos.1, pos.2);
                    if let Some(level) = crate::world::block::property(block_state, "honey_level")
                        .and_then(|v| v.parse::<u8>().ok())
                    {
                        state.honey_level = level
                            .min(crate::entity::mob::BEEHIVE_MAX_HONEY);
                    }
                }
                crate::world::block_entity::beehive::store_state(
                    crate::world::gen::feature::Pos::new(pos.0, pos.1, pos.2),
                    state,
                );
                imported += 1;
                continue;
            }
            if let JavaBeKind::BrewingStand {
                items,
                brew_time,
                fuel,
                ..
            } = &be.kind
            {
                if be.id == "minecraft:brewing_stand" {
                    // `BrewingStandBlockEntity.load` : `Items` (0..=2 fioles,
                    // 3 ingrédient, 4 carburant), `BrewTime` (Short), `Fuel`
                    // (Byte). Les fioles sont converties de `Item.tag.Potion`
                    // vers `BrewedPotion` (effet + variante + forme).
                    let mut state = BrewingState::new();
                    for item in items {
                        match item.slot {
                            0..=2 => {
                                let slot = item.slot as usize;
                                if item.id == "minecraft:glass_bottle" {
                                    state.set_glass_bottle(slot, true);
                                } else if let Some(potion) = potion_from_java_item(item) {
                                    let extras = item_meta(item)
                                        .map(|m| {
                                            crate::container::brewing::PotionExtras::from_meta(&m)
                                        })
                                        .unwrap_or_default();
                                    state.set_bottle_with_extras(slot, Some(potion), extras);
                                }
                            }
                            3 => {
                                if let Some(stack) = item_stack(item) {
                                    state.ingredient = stack;
                                    state.ingredient_meta = item_meta(item);
                                }
                            }
                            4 => {
                                if let Some(stack) = item_stack(item) {
                                    state.fuel = stack;
                                    state.fuel_meta = item_meta(item);
                                }
                            }
                            _ => {}
                        }
                    }
                    state.brew_time = (*brew_time).clamp(0, i16::MAX as i32) as u32;
                    state.fuel_uses = (*fuel).clamp(0, 127) as u32;
                    // Métadonnées des 5 slots (ingrédient/carburant et tags
                    // de fioles) dans la table latérale, comme les autres
                    // conteneurs.
                    crate::container::store_block_entity_meta(
                        pos,
                        slot_metas(5, items),
                    );
                    crate::container::brewing::store_state(pos, state);
                    imported += 1;
                    continue;
                }
            }
            if let JavaBeKind::CommandBlock {
                command,
                success_count,
                custom_name,
                track_output,
                last_output,
                update_last_execution,
                last_execution,
                powered,
                condition_met,
                auto,
            } = &be.kind
            {
                if let Some(mode) =
                    crate::world::command_block::mode_for_java_id(&be.id)
                {
                    let track = track_output.unwrap_or(true);
                    let update = update_last_execution.unwrap_or(true);
                    let mut data = crate::world::command_block::CommandBlockData {
                        mode,
                        command: command.clone().unwrap_or_default(),
                        success_count: *success_count,
                        custom_name: custom_name.clone(),
                        track_output: track,
                        last_output: if track {
                            last_output.clone()
                        } else {
                            None
                        },
                        update_last_execution: update,
                        last_execution: if update { *last_execution } else { -1 },
                        powered: *powered,
                        condition_met: condition_met.unwrap_or(false),
                        auto: *auto,
                        ..Default::default()
                    };
                    if let Ok(mut world) = self.world.lock() {
                        let state = world.get_state_world(pos.0, pos.1, pos.2);
                        crate::world::command_block::apply_block_state(
                            &mut data, state,
                        );
                        world.command_blocks.register(pos, data);
                    }
                    imported += 1;
                    continue;
                }
            }
            let entity = match (&be.kind, be.id.as_str()) {
                (
                    JavaBeKind::Chest { items, loot_table, loot_table_seed, .. },
                    "minecraft:chest",
                )
                | (
                    JavaBeKind::TrappedChest { items, loot_table, loot_table_seed, .. },
                    "minecraft:trapped_chest",
                ) => {
                    let mut state = ChestState::single();
                    // `ChestBlockEntity.load` : `tryLoadLootTable` présent ⇒
                    // `Items` n'est pas lu (table tirée à l'ouverture).
                    // `TrappedChestBlockEntity` hérite du même `load`.
                    if loot_table.is_none() {
                        fill_slots(&mut state.slots, items);
                        crate::container::store_block_entity_meta(
                            pos,
                            slot_metas(state.slots.len(), items),
                        );
                    }
                    state.loot_table = loot_table
                        .as_deref()
                        .and_then(crate::minecraft_data::loot::index_of);
                    state.loot_table_seed =
                        if state.loot_table.is_some() { *loot_table_seed } else { 0 };
                    BlockEntity::Chest(state)
                }
                (
                    JavaBeKind::Chest { items, loot_table, loot_table_seed, .. },
                    "minecraft:barrel",
                ) => {
                    let mut state = BarrelState::single();
                    if loot_table.is_none() {
                        fill_slots(&mut state.slots, items);
                        crate::container::store_block_entity_meta(
                            pos,
                            slot_metas(state.slots.len(), items),
                        );
                    }
                    state.loot_table = loot_table
                        .as_deref()
                        .and_then(crate::minecraft_data::loot::index_of);
                    state.loot_table_seed =
                        if state.loot_table.is_some() { *loot_table_seed } else { 0 };
                    BlockEntity::Barrel(state)
                }
                (
                    JavaBeKind::Spawner {
                        entity,
                        potentials,
                        spawn_delay,
                        min_spawn_delay,
                        max_spawn_delay,
                        spawn_count,
                        max_nearby_entities,
                        required_player_range,
                        spawn_range,
                    },
                    "minecraft:mob_spawner",
                ) => {
                    let mut state = SpawnerState::default();
                    state.spawn_delay = *spawn_delay;
                    state.min_spawn_delay = *min_spawn_delay;
                    state.max_spawn_delay = *max_spawn_delay;
                    state.spawn_count = *spawn_count;
                    state.max_nearby_entities = *max_nearby_entities;
                    state.required_player_range = *required_player_range;
                    state.spawn_range = *spawn_range;
                    state.entity = entity.as_deref().and_then(MobKind::from_name);
                    // Chaque potentiel garde sa position/poids ; une entité
                    // inconnue du moteur devient `None` (entrée inerte) sans
                    // fausser les poids des autres.
                    state.potentials = potentials
                        .iter()
                        .map(|p| crate::world::block_entity::spawner::SpawnPotential {
                            entity: p.entity.as_deref().and_then(MobKind::from_name),
                            weight: p.weight,
                        })
                        .collect();
                    BlockEntity::Spawner(state)
                }
                (JavaBeKind::Container { items, .. }, "minecraft:hopper") => {
                    let mut state = HopperState::default();
                    fill_slots(&mut state.slots, items);
                    crate::container::store_block_entity_meta(
                        pos,
                        slot_metas(state.slots.len(), items),
                    );
                    BlockEntity::Hopper(state)
                }
                (
                    JavaBeKind::Container { items, .. },
                    "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker",
                ) => {
                    use crate::container::furnace::FurnaceKind;
                    let kind = FurnaceKind::from_name(&be.id).unwrap_or_default();
                    let mut state = crate::container::furnace::FurnaceState::new(kind);
                    fill_slots(&mut state.slots, items);
                    // Compteurs Vanilla (`AbstractFurnaceBlockEntity.load`) :
                    // BurnTime (short), CookTime (short), CookTimeTotal (short).
                    let raw_int = |key: &str| {
                        be.raw.get(key).and_then(|tag| {
                            tag.as_i32()
                                .or_else(|| tag.as_i16().map(i32::from))
                                .or_else(|| tag.as_i8().map(i32::from))
                        })
                    };
                    state.lit_time = raw_int("BurnTime").unwrap_or(0);
                    state.cooking_progress = raw_int("CookTime").unwrap_or(0);
                    state.cooking_total_time =
                        raw_int("CookTimeTotal").unwrap_or_else(|| kind.default_cook_time());
                    crate::container::store_block_entity_meta(
                        pos,
                        slot_metas(state.slots.len(), items),
                    );
                    BlockEntity::Furnace(state)
                }
                (
                    JavaBeKind::Container { items, loot_table, loot_table_seed, .. },
                    "minecraft:dispenser" | "minecraft:dropper",
                ) => {
                    let mut state = DispenserState::new(be.id == "minecraft:dropper");
                    // `DispenserBlockEntity.load` : `LootTable` présent ⇒
                    // inventaire laissé vide jusqu'au tirage (`unpackLootTable`).
                    if loot_table.is_none() {
                        fill_slots(&mut state.slots, items);
                        crate::container::store_block_entity_meta(
                            pos,
                            slot_metas(state.slots.len(), items),
                        );
                    }
                    state.loot_table = loot_table
                        .as_deref()
                        .and_then(crate::minecraft_data::loot::index_of);
                    state.loot_table_seed =
                        if state.loot_table.is_some() { *loot_table_seed } else { 0 };
                    BlockEntity::Dispenser(state)
                }
                (
                    JavaBeKind::Campfire {
                        items,
                        cooking_times,
                        cooking_total_times,
                    },
                    "minecraft:campfire" | "minecraft:soul_campfire",
                ) => {
                    // `CampfireBlockEntity.load` : `Items` (4 slots),
                    // `CookingTimes`/`CookingTotalTimes` (tableaux d'Int). Le
                    // blockstate `lit` est la source de vérité (non sauvé dans
                    // le NBT).
                    let lit = self
                        .world
                        .lock()
                        .ok()
                        .and_then(|world| {
                            let state = world.get_state_world(pos.0, pos.1, pos.2);
                            crate::world::block::property(state, "lit")
                                .map(|v| v == "true")
                        })
                        .unwrap_or(true);
                    let mut state = CampfireState::new(lit);
                    fill_slots(&mut state.slots, items);
                    for (index, value) in cooking_times.iter().take(4).enumerate() {
                        state.cooking_progress[index] = *value;
                    }
                    for (index, value) in cooking_total_times.iter().take(4).enumerate() {
                        state.cooking_time[index] = *value;
                    }
                    crate::container::store_block_entity_meta(
                        pos,
                        slot_metas(state.slots.len(), items),
                    );
                    BlockEntity::Campfire(state)
                }
                (
                    JavaBeKind::ChiseledBookShelf {
                        items,
                        last_interacted_slot,
                    },
                    "minecraft:chiseled_bookshelf",
                ) => {
                    let mut state = ChiseledBookShelfState::new();
                    fill_slots(&mut state.slots, items);
                    state.last_interacted_slot = (*last_interacted_slot)
                        .clamp(-1, crate::world::block_entity::BOOKSHELF_SLOTS as i32 - 1);
                    crate::container::store_block_entity_meta(
                        pos,
                        slot_metas(state.slots.len(), items),
                    );
                    BlockEntity::ChiseledBookShelf(state)
                }
                (JavaBeKind::DecoratedPot { sherds }, "minecraft:decorated_pot") => {
                    BlockEntity::DecoratedPot(PotDecorations::from_list(sherds))
                }
                (
                    JavaBeKind::Brushable {
                        loot_table,
                        loot_table_seed,
                        item,
                        hit_direction,
                    },
                    "minecraft:brushable_block",
                ) => {
                    use crate::world::block_entity::brushable;
                    let mut state = brushable::BrushableState::new();
                    state.loot_table = loot_table
                        .as_deref()
                        .map(brushable::normalize_loot_table);
                    state.loot_table_seed = *loot_table_seed;
                    state.hit_direction =
                        hit_direction.and_then(brushable::direction_from_ordinal);
                    if state.loot_table.is_none() {
                        if let Some(item) = item {
                            if let Some(stack) = item_stack(item) {
                                state.item = stack;
                            }
                            state.item_meta = item_meta(item);
                            if let Some(meta) = &state.item_meta {
                                if meta.damage > 0 {
                                    state.item.damage =
                                        meta.damage.clamp(0, u16::MAX as i32) as u16;
                                }
                            }
                        }
                    }
                    BlockEntity::Brushable(state)
                }
                (JavaBeKind::Skull { owner, note_block_sound }, "minecraft:skull") => {
                    BlockEntity::Skull(crate::world::block_entity::SkullState {
                        owner: owner.clone(),
                        note_block_sound: note_block_sound.clone(),
                    })
                }
                (
                    JavaBeKind::Jukebox {
                        record,
                        is_playing,
                        record_started_tick,
                        tick_count,
                    },
                    "minecraft:jukebox",
                ) => {
                    use crate::world::block_entity::jukebox;
                    let mut state = crate::world::block_entity::JukeboxState::new();
                    if let Some(record) = record {
                        if let Some(stack) = item_stack(record) {
                            if jukebox::disc_info_stack(stack).is_some() {
                                state.item = ItemStack { count: 1, ..stack };
                                state.meta = item_meta(record);
                                if let Some(meta) = &state.meta {
                                    crate::container::store_block_entity_meta(
                                        pos,
                                        vec![Some(meta.clone())],
                                    );
                                }
                            }
                        }
                    }
                    state.is_playing = *is_playing && !state.item.is_empty();
                    state.record_started_tick = *record_started_tick;
                    state.tick_count = *tick_count;
                    if state.is_playing {
                        state.pending_effects.push(jukebox::JukeboxEffect::Start {
                            item_id: state.item.id,
                        });
                    }
                    BlockEntity::Jukebox(state)
                }
                (JavaBeKind::Bell | JavaBeKind::Other, "minecraft:bell") => {
                    BlockEntity::Bell(crate::world::block_entity::BellState::new())
                }
                (
                    JavaBeKind::EnchantingTable { custom_name },
                    "minecraft:enchanting_table",
                ) => {
                    let mut state =
                        crate::world::block_entity::EnchantingTableState::new();
                    state.custom_name = custom_name.clone();
                    BlockEntity::EnchantingTable(state)
                }
                (
                    JavaBeKind::Jigsaw {
                        name,
                        target,
                        pool,
                        final_state,
                        joint,
                    },
                    "minecraft:jigsaw",
                ) => {
                    let mut state = crate::world::block_entity::JigsawState::new();
                    if let Some(v) = name {
                        state.name = v.clone();
                    }
                    if let Some(v) = target {
                        state.target = v.clone();
                    }
                    if let Some(v) = pool {
                        state.pool = v.clone();
                    }
                    if let Some(v) = final_state {
                        state.final_state = v.clone();
                    }
                    if let Some(v) = joint {
                        state.joint = crate::world::block_entity::JigsawJoint::from_name(v)
                            .unwrap_or_default();
                    }
                    BlockEntity::Jigsaw(state)
                }
                (JavaBeKind::Lectern { book, page }, "minecraft:lectern") => {
                    let mut state = crate::world::block_entity::LecternState::new();
                    if let Some(book) = book {
                        if let Some(stack) = item_stack(book) {
                            let meta = item_meta(book).filter(|meta| !meta.is_empty());
                            state.set_book(stack, meta);
                        }
                    }
                    state.page = state.clamp_page(*page);
                    BlockEntity::Lectern(state)
                }
                (
                    JavaBeKind::ShulkerBox {
                        items,
                        loot_table,
                        loot_table_seed,
                        custom_name,
                        lock,
                    },
                    "minecraft:shulker_box",
                ) => {
                    use crate::world::block_entity::shulker_box::LockCode;
                    let mut state = ShulkerBoxState::new();
                    if loot_table.is_none() {
                        fill_slots(&mut state.slots, items);
                        crate::container::store_block_entity_meta(
                            pos,
                            slot_metas(state.slots.len(), items),
                        );
                    }
                    state.loot_table = loot_table
                        .as_deref()
                        .and_then(crate::minecraft_data::loot::index_of);
                    state.loot_table_seed =
                        if state.loot_table.is_some() { *loot_table_seed } else { 0 };
                    state.custom_name = custom_name.clone();
                    state.lock = lock
                        .as_deref()
                        .map(LockCode::new)
                        .unwrap_or_else(LockCode::no_lock);
                    BlockEntity::ShulkerBox(state)
                }
                (
                    JavaBeKind::Sign { .. } | JavaBeKind::Other,
                    "minecraft:sign" | "minecraft:hanging_sign",
                ) => {
                    // Texte, couleurs, glow et cirage lus depuis le NBT brut ;
                    // l'id `minecraft:hanging_sign` marque le panneau suspendu
                    // (`HangingSignBlockEntity`). L'export réutilise ce même
                    // compound (`to_anvil(original, …)`) et conserve donc les
                    // champs inconnus ainsi que `front_text`/`back_text` non
                    // édités.
                    let mut state =
                        crate::world::block_entity::sign::from_anvil(&be.raw);
                    state.hanging = be.id == "minecraft:hanging_sign";
                    BlockEntity::Sign(state)
                }
                (
                    JavaBeKind::Beacon {
                        levels,
                        primary,
                        secondary,
                        ..
                    },
                    "minecraft:beacon",
                ) => {
                    use crate::world::block_entity::beacon;
                    let mut state = BeaconState::default();
                    state.levels = (*levels).clamp(0, beacon::MAX_LEVELS);
                    state.primary = *primary;
                    state.secondary = *secondary;
                    BlockEntity::Beacon(state)
                }
                (JavaBeKind::Other, "minecraft:beacon") => {
                    use crate::world::block_entity::beacon;
                    let mut state = BeaconState::default();
                    state.levels = be
                        .raw
                        .get("Levels")
                        .and_then(|t| t.as_i32())
                        .unwrap_or(0)
                        .clamp(0, beacon::MAX_LEVELS);
                    state.primary = be
                        .raw
                        .get("Primary")
                        .and_then(|t| t.as_i32())
                        .and_then(beacon::valid_effect);
                    state.secondary = be
                        .raw
                        .get("Secondary")
                        .and_then(|t| t.as_i32())
                        .and_then(beacon::valid_effect);
                    BlockEntity::Beacon(state)
                }
                (JavaBeKind::Conduit { target_uuid }, "minecraft:conduit") => {
                    let mut state = ConduitState::default();
                    state.destroy_target_uuid = *target_uuid;
                    BlockEntity::Conduit(state)
                }
                (JavaBeKind::Other, "minecraft:conduit") => {
                    let mut state = ConduitState::default();
                    state.destroy_target_uuid = match be.raw.get("Target") {
                        Some(mc_anvil::nbt::Tag::IntArray(v)) if v.len() == 4 => {
                            Some([v[0], v[1], v[2], v[3]])
                        }
                        _ => None,
                    };
                    BlockEntity::Conduit(state)
                }
                (
                    JavaBeKind::SculkSensor {
                        last_vibration_frequency,
                    },
                    "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor",
                ) => {
                    let mut state =
                        crate::world::block_entity::sculk_sensor::SculkSensorState::default();
                    state.last_frequency = (*last_vibration_frequency).clamp(0, 15);
                    BlockEntity::SculkSensor(state)
                }
                (
                    JavaBeKind::Other,
                    "minecraft:sculk_sensor" | "minecraft:calibrated_sculk_sensor",
                ) => {
                    let mut state =
                        crate::world::block_entity::sculk_sensor::SculkSensorState::default();
                    state.last_frequency = be
                        .raw
                        .get("last_vibration_frequency")
                        .and_then(|t| t.as_i32())
                        .unwrap_or(0)
                        .clamp(0, 15);
                    BlockEntity::SculkSensor(state)
                }
                (JavaBeKind::SculkShrieker { warning_level }, "minecraft:sculk_shrieker") => {
                    let mut state =
                        crate::world::block_entity::sculk_shrieker::SculkShriekerState::default();
                    state.warning_level = (*warning_level)
                        .clamp(0, crate::world::block_entity::sculk_shrieker::MAX_WARNING_LEVEL);
                    BlockEntity::SculkShrieker(state)
                }
                (JavaBeKind::Other, "minecraft:sculk_shrieker") => {
                    let mut state =
                        crate::world::block_entity::sculk_shrieker::SculkShriekerState::default();
                    state.warning_level = be
                        .raw
                        .get("warning_level")
                        .and_then(|t| t.as_i32())
                        .unwrap_or(0)
                        .clamp(0, crate::world::block_entity::sculk_shrieker::MAX_WARNING_LEVEL);
                    BlockEntity::SculkShrieker(state)
                }
                (
                    JavaBeKind::SculkCatalyst { .. } | JavaBeKind::Other,
                    "minecraft:sculk_catalyst",
                ) => {
                    let mut state =
                        crate::world::block_entity::sculk_catalyst::SculkCatalystState::default();
                    // Coordonnées moteur = coordonnées Java + 64 (`-64` compensé).
                    state.load_nbt(&be.raw, -64);
                    BlockEntity::SculkCatalyst(state)
                }
                (JavaBeKind::Banner { .. } | JavaBeKind::Other, "minecraft:banner") => {
                    // Couleur de base : `AbstractBannerBlock.getColor()` vient de
                    // l'état du bloc posé, jamais du NBT. `block_entity_from_nbt`
                    // lit `Patterns` avec les clés Java (`Pattern`/`Color`).
                    let block_id = self
                        .world
                        .lock()
                        .ok()
                        .map(|world| world.get_block_world(pos.0, pos.1, pos.2))
                        .unwrap_or(0);
                    match crate::world::block_entity::structure::block_entity_from_nbt(
                        pos,
                        &be.raw,
                        block_id,
                    ) {
                        Some(entity) => entity,
                        None => {
                            skipped += 1;
                            continue;
                        }
                    }
                }
                (JavaBeKind::StructureBlock { state }, "minecraft:structure_block") => {
                    BlockEntity::Structure(state.clone())
                }
                (JavaBeKind::Other, "minecraft:structure_block") => {
                    // `StructureBlockEntity.load` : tous les champs persistés
                    // (mode, nom, offset/taille, rotation/miroir, metadata,
                    // auteur, powered, showAir, showBoundingBox, intégrité,
                    // graine). `from_nbt` applique les clamps Vanilla.
                    let block_id = self
                        .world
                        .lock()
                        .ok()
                        .map(|world| world.get_block_world(pos.0, pos.1, pos.2))
                        .unwrap_or(0);
                    match crate::world::block_entity::structure::block_entity_from_nbt(
                        pos,
                        &be.raw,
                        block_id,
                    ) {
                        Some(entity) => entity,
                        None => {
                            skipped += 1;
                            continue;
                        }
                    }
                }
                (JavaBeKind::Bed, "minecraft:bed") => {
                    // `BedBlockEntity` : couleur lue sur le bloc posé.
                    let color = self
                        .world
                        .lock()
                        .ok()
                        .map(|world| {
                            crate::world::block::block_of_state(
                                world.get_state_world(pos.0, pos.1, pos.2),
                            )
                        })
                        .and_then(crate::world::block_entity::bed::color_from_block_id)
                        .unwrap_or(0);
                    BlockEntity::Bed(crate::world::block_entity::BedState::new(color))
                }
                (JavaBeKind::Comparator { output_signal }, "minecraft:comparator") => {
                    let mut state = crate::world::block_entity::ComparatorState::new();
                    state.set_output_signal(*output_signal);
                    BlockEntity::Comparator(state)
                }
                (JavaBeKind::DaylightDetector, "minecraft:daylight_detector") => {
                    BlockEntity::DaylightDetector(
                        crate::world::block_entity::DaylightDetectorState::new(),
                    )
                }
                (JavaBeKind::Other, "minecraft:end_portal") => {
                    BlockEntity::EndPortal(
                        crate::world::block_entity::EndPortalState::new(),
                    )
                }
                _ => {
                    skipped += 1;
                    continue;
                }
            };
            // `StructureBlockEntity.load` appelle `updateBlockState()` : le
            // mode NBT fait foi et est reporté sur la propriété `mode` du bloc.
            if let BlockEntity::Structure(state) = &entity {
                if let Ok(mut world) = self.world.lock() {
                    state.apply_mode_to_world(&mut world, pos);
                }
            }
            block_entity::store(pos, entity);
            imported += 1;
        }
        eprintln!("[JAVA] block entities importées : {imported} (ignorées : {skipped})");
        // Les POI (lits, établi, cloche, portails) suivent le même chargement :
        // lecture seule de `poi/` et alimentation du `PoiManager` moteur.
        self.import_java_pois();
    }

    /// `ShoulderEntityLeft`/`Right` Java : compound du perroquet, ou compound
    /// vide pour retirer la clé (`Player.addAdditionalSaveData` n'écrit que si
    /// le compound n'est pas vide).
    fn java_shoulder_tag(
        &self,
        parrot: Option<&crate::entity::shoulder::ShoulderParrot>,
        owner: [i32; 4],
    ) -> Tag {
        match parrot {
            Some(p) => p.to_java_tag(Some(owner)),
            None => Tag::Compound(Vec::new()),
        }
    }

    /// Applique la vie, la faim, l'inventaire, l'orientation, **l'XP et les
    /// effets de statut** du joueur Java.
    ///
    /// L'XP et les effets sont affichés tels quels par le HUD (barre verte +
    /// niveaux, liste en haut à droite) mais ne sont **pas simulés** : aucun
    /// tick d'effet ni gain d'XP n'existe encore, et les durées restent celles
    /// du NBT importé. L'ender chest reste dans le NBT brut.
    pub fn apply_java_player(&mut self, player: &JavaPlayerState) {
        self.worlds.experience = player.experience();
        // `Player.XpSeed` : absent du modèle `Experience` typé, conservé dans
        // le champ `worlds.xp_seed` (et jamais réécrit à l'export Java).
        self.worlds.xp_seed = player.raw.get("XpSeed").and_then(|tag| tag.as_i32());
        self.worlds.effects = player.active_effects();
        self.worlds.shoulder_left = player
            .raw
            .get("ShoulderEntityLeft")
            .and_then(crate::entity::shoulder::ShoulderParrot::from_java_tag);
        self.worlds.shoulder_right = player
            .raw
            .get("ShoulderEntityRight")
            .and_then(crate::entity::shoulder::ShoulderParrot::from_java_tag);
        self.worlds.shoulder_time = 0;
        // `ServerPlayer.wardenSpawnTracker` (`WardenSpawnTracker.CODEC`,
        // compound `warden_spawn_tracker` ; absent = valeurs par défaut).
        let warden_tracker = player
            .raw
            .get("warden_spawn_tracker")
            .map(crate::world::block_entity::sculk_shrieker::WardenSpawnTracker::from_java_tag)
            .unwrap_or_default();
        if let Ok(mut world) = self.world.lock() {
            world.local_player.tracker = warden_tracker;
        }
        // `Player.LastDeathLocation` (`GlobalPos.CODEC`) : cible de la
        // boussole de récupération (y converti en coordonnées moteur).
        self.worlds.last_death_location = player
            .raw
            .get("LastDeathLocation")
            .and_then(crate::world::java_player::parse_last_death_location);
        // Attributs du joueur (`LivingEntity.readAdditionalSaveData` :
        // `Attributes`) puis Health Boost/Résistance des effets : la vie Java
        // peut dépasser 20.
        self.player_attributes = crate::entity::attributes::AttributeMap::new();
        if let Some(tag) = player.raw.get("Attributes") {
            self.player_load_attributes_nbt(tag);
        }
        self.sync_player_max_health();
        self.player_health.set_resistance_multiplier(
            crate::entity::effect::resistance_damage_multiplier(&self.worlds.effects),
        );
        self.player_health.health = player
            .health
            .clamp(0.0, self.player_health.max_health());
        self.player_health
            .food
            .set_food_level(player.food.clamp(0, 20));
        self.player_health
            .food
            .set_saturation(player.saturation.max(0.0));
        self.player_health
            .food
            .set_exhaustion(player.exhaustion.max(0.0));
        // `LivingEntity.readAdditionalSaveData` : `TicksFrozen` (clé commune
        // d'`Entity`, absente = 0) restauré sur l'état de gel du joueur.
        self.player_health.breath.set_ticks_frozen(
            player
                .raw
                .get("TicksFrozen")
                .and_then(|tag| tag.as_i32())
                .unwrap_or(0)
                .clamp(0, crate::entity::breath::TICKS_REQUIRED_TO_FREEZE),
        );

        self.inventory = crate::inventory::Inventory::default();
        for item in &player.inventory {
            if let Some(stack) = item_stack(item) {
                // Slots Java : 0..35, armure 100..103, off-hand 150 (`-106`).
                if let Some(slot) = engine_slot_from_java(item.slot) {
                    if let Some(target) = self.inventory.slots.get_mut(slot) {
                        *target = stack;
                    }
                    // Enchantements/nom/trim/durabilité NBT dans la table latérale.
                    self.inventory.set_meta(slot, item_meta(item));
                }
            }
        }
        self.inventory.hotbar_selected = player.selected_slot.clamp(0, 8) as usize;

        // Coffre de l'Ender par joueur (`Player.EnderItems`) : chargé dans le
        // registre par UUID ; vide = aucune entrée (le NBT Java d'origine est
        // préservé tel quel à l'export tant que le joueur n'ouvre pas de
        // coffre de l'Ender).
        let ender_uuid = player
            .uuid
            .unwrap_or(crate::world::block_entity::ender_chest::LOCAL_PLAYER_UUID);
        if player.ender_items.is_empty() {
            self.ender_chests.remove(ender_uuid);
        } else {
            self.ender_chests
                .import_java_items(ender_uuid, &player.ender_items);
        }

        if let Some(runtime) = self.player.as_mut() {
            runtime.camera.yaw = player.yaw;
            runtime.camera.pitch = player.pitch;
            runtime.camera.target_yaw = player.yaw;
            runtime.camera.target_pitch = player.pitch;
            runtime.prev_yaw = player.yaw;
            runtime.prev_pitch = player.pitch;
        }

        eprintln!(
            "[JAVA] joueur : {:.1} PV, faim {}, {} stacks, XP niveau {} ({} total, non simulée), {} effets affichés",
            player.health,
            player.food,
            player.inventory.len(),
            player.xp_level,
            player.xp_total,
            player.effects.len()
        );
        // Les POI Java sont chargés avec le joueur (idempotent si les block
        // entities les ont déjà importés).
        self.import_java_pois();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block_entity::{self, BlockEntity};
    use crate::world::java::JavaWorld;

    fn corpus() -> Option<std::path::PathBuf> {
        let dir = std::path::PathBuf::from("test_worlds/Minecraft_Rust");
        dir.join("level.dat").is_file().then_some(dir)
    }

    fn test_app() -> App {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = App::new();
        app.audio = None;
        app
    }

    /// Ruche Java : import `BeehiveBlockEntity.load` (`Bees` + `FlowerPos` avec
    /// conversion Y ±64), export `saveAdditional` préservant les champs
    /// inconnus, retrait quand le bloc n'est plus une ruche.
    #[test]
    fn beehive_java_import_export_et_retrait() {
        use crate::world::block_entity::beehive;
        use mc_anvil::nbt::Tag;

        let mut app = test_app();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut world = crate::world::world::World::new();
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(0, 0),
            )),
        );
        let hive_block = crate::minecraft_data::id_by_name("beehive").unwrap();
        world.set_block_world(4, 100, 4, hive_block);
        app.world = std::sync::Arc::new(std::sync::Mutex::new(world));
        let engine_pos = (4, 100, 4);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:beehive".into())),
            ("x".to_string(), Tag::Int(4)),
            ("y".to_string(), Tag::Int(36)), // 100 - 64
            ("z".to_string(), Tag::Int(4)),
            ("CustomField".to_string(), Tag::Int(7)),
            (
                "FlowerPos".to_string(),
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(3)),
                    ("Y".to_string(), Tag::Int(6)), // 70 - 64
                    ("Z".to_string(), Tag::Int(5)),
                ]),
            ),
            (
                "Bees".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        (
                            "EntityData".to_string(),
                            Tag::Compound(vec![
                                ("id".to_string(), Tag::String("minecraft:bee".into())),
                                ("Health".to_string(), Tag::Float(9.0)),
                                ("HasNectar".to_string(), Tag::Byte(1)),
                                ("Age".to_string(), Tag::Int(0)),
                                ("InLove".to_string(), Tag::Int(0)),
                                (
                                    "FlowerPos".to_string(),
                                    Tag::Compound(vec![
                                        ("X".to_string(), Tag::Int(3)),
                                        ("Y".to_string(), Tag::Int(6)),
                                        ("Z".to_string(), Tag::Int(5)),
                                    ]),
                                ),
                            ]),
                        ),
                        ("TicksInHive".to_string(), Tag::Int(42)),
                        ("MinOccupationTicks".to_string(), Tag::Int(600)),
                    ])],
                },
            ),
        ]);
        app.java_block_entity_raw.insert(engine_pos, raw.clone());
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("BE Java");
        app.import_java_block_entities(&[parsed]);

        let hive_pos = crate::world::gen::feature::Pos::new(4, 100, 4);
        let flower_pos = crate::world::gen::feature::Pos::new(3, 70, 5);
        let state = beehive::state(hive_pos).expect("ruche importée");
        assert_eq!(state.saved_flower_pos, Some(flower_pos));
        assert_eq!(state.occupants.len(), 1);
        assert_eq!(state.occupants[0].ticks_in_hive, 42);
        assert_eq!(state.occupants[0].min_occupation_ticks, 600);
        assert!(state.occupants[0].mob.has_nectar());
        assert_eq!(
            state.occupants[0]
                .mob
                .bee
                .as_ref()
                .and_then(|b| b.saved_flower_pos),
            Some((3, 70, 5))
        );

        // Persistance native : snapshot → restauration du même état.
        let saved = app.block_entities_snapshot();
        assert!(
            saved.iter().any(|s| s.kind == "beehive"),
            "entrée beehive dans block_entities.json"
        );
        assert_eq!(app.restore_block_entities(&saved), 1);
        let restored = beehive::state(hive_pos).expect("ruche restaurée");
        assert_eq!(restored.saved_flower_pos, Some(flower_pos));
        assert_eq!(restored.occupants.len(), 1);
        assert!(restored.occupants[0].mob.has_nectar());

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y, e.z) == (4, 36, 4) && e.nbt.get("id").and_then(Tag::as_str) == Some("minecraft:beehive"))
            .expect("édition ruche");
        assert_eq!(edit.nbt.get("CustomField").and_then(|t| t.as_i32()), Some(7));
        assert_eq!(edit.nbt.get("y").and_then(|t| t.as_i32()), Some(36));
        assert_eq!(
            edit.nbt
                .get("FlowerPos")
                .and_then(|t| t.get("Y"))
                .and_then(|t| t.as_i32()),
            Some(6)
        );
        let bees = edit.nbt.get("Bees").and_then(|t| t.as_list()).unwrap();
        assert_eq!(bees.len(), 1);
        assert_eq!(
            bees[0].get("TicksInHive").and_then(|t| t.as_i32()),
            Some(42)
        );
        let data = bees[0].get("EntityData").unwrap();
        assert_eq!(data.get("HasNectar").and_then(|t| t.as_i8()), Some(1));
        assert!(data.get("UUID").is_none());

        // Bloc remplacé par de l'air : l'édition disparaît, le retrait arrive.
        if let Ok(mut world) = app.world.lock() {
            world.set_block_world(4, 100, 4, crate::world::chunk::BLOCK_AIR);
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(edits.iter().all(|e| !(e.x == 4 && e.y == 36 && e.z == 4)));
        assert!(
            removals
                .iter()
                .any(|r| (r.x, r.y, r.z) == (4, 36, 4)),
            "retrait de la BE Java"
        );
        crate::world::block_entity::clear_registry();
    }

    /// Passerelle de l'End Java (`minecraft:end_gateway`) : import
    /// `Age`/`ExitPortal`/`ExactTeleport` dans `World::end_gateways` (bornes
    /// `isInSpawnableBounds`), export `saveAdditional` (Age toujours,
    /// ExitPortal s'il existe, ExactTeleport s'il est vrai ; champs inconnus
    /// préservés), retrait quand le bloc n'est plus une passerelle.
    #[test]
    fn end_gateway_java_import_export_et_retrait() {
        use crate::world::block_entity::end_gateway::EndGatewayState;
        use mc_anvil::nbt::Tag;

        let mut app = test_app();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        let mut world = crate::world::world::World::new();
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(0, 0),
            )),
        );
        let gateway_block = crate::world::block::portal::end_gateway_block_id();
        world.set_block_world(4, 100, 4, gateway_block);
        app.world = std::sync::Arc::new(std::sync::Mutex::new(world));
        let engine_pos = (4, 100, 4);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:end_gateway".into()),
            ),
            ("x".to_string(), Tag::Int(4)),
            ("y".to_string(), Tag::Int(36)), // 100 - 64
            ("z".to_string(), Tag::Int(4)),
            ("Age".to_string(), Tag::Long(123)),
            (
                "ExitPortal".to_string(),
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(10)),
                    ("Y".to_string(), Tag::Int(77)),
                    ("Z".to_string(), Tag::Int(-5)),
                ]),
            ),
            ("ExactTeleport".to_string(), Tag::Byte(1)),
            ("CustomField".to_string(), Tag::String("gardé".into())),
        ]);
        app.java_block_entity_raw.insert(engine_pos, raw.clone());
        let parsed =
            crate::world::java_block_entities::parse_block_entity(&raw).expect("BE Java");
        app.import_java_block_entities(&[parsed]);

        let state = {
            let world = app.world.lock().unwrap();
            world
                .end_gateways
                .get(&engine_pos)
                .expect("passerelle importée")
                .clone()
        };
        assert_eq!(
            state,
            EndGatewayState {
                age: 123,
                teleport_cooldown: 0,
                exit_portal: Some((10, 77, -5)),
                exact_teleport: true,
            }
        );

        // Export `saveAdditional` : mêmes champs, champs inconnus conservés.
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let is_gateway_edit = |e: &mc_anvil::world::BlockEntityEdit| {
            (e.x, e.y, e.z) == (4, 36, 4)
                && e.nbt.get("id").and_then(Tag::as_str)
                    == Some("minecraft:end_gateway")
        };
        let edit = edits
            .iter()
            .find(|e| is_gateway_edit(e))
            .expect("édition passerelle");
        assert_eq!(edit.nbt.get("Age"), Some(&Tag::Long(123)));
        assert_eq!(edit.nbt.get("ExactTeleport"), Some(&Tag::Byte(1)));
        assert_eq!(
            edit.nbt.get("CustomField").and_then(Tag::as_str),
            Some("gardé")
        );
        assert_eq!(edit.nbt.get("y").and_then(Tag::as_i32), Some(36));
        let portal = edit.nbt.get("ExitPortal").expect("ExitPortal");
        assert_eq!(portal.get("X").and_then(Tag::as_i32), Some(10));
        assert_eq!(portal.get("Y").and_then(Tag::as_i32), Some(77));
        assert_eq!(portal.get("Z").and_then(Tag::as_i32), Some(-5));

        // État modifié : `Age` réécrit, `ExitPortal`/`ExactTeleport` absents
        // retirés (`saveAdditional` ne les écrit que s'ils existent/vrai).
        {
            let mut world = app.world.lock().unwrap();
            world.end_gateways.insert(
                engine_pos,
                EndGatewayState {
                    age: 250,
                    teleport_cooldown: 7,
                    exit_portal: None,
                    exact_teleport: false,
                },
            );
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| is_gateway_edit(e))
            .expect("édition passerelle");
        assert_eq!(edit.nbt.get("Age"), Some(&Tag::Long(250)));
        assert!(edit.nbt.get("ExitPortal").is_none());
        assert!(edit.nbt.get("ExactTeleport").is_none());
        assert_eq!(
            edit.nbt.get("CustomField").and_then(Tag::as_str),
            Some("gardé")
        );

        // `Level.isInSpawnableBounds` : `ExitPortal` hors bornes ignoré.
        let out_of_bounds = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:end_gateway".into()),
            ),
            ("Age".to_string(), Tag::Long(5)),
            (
                "ExitPortal".to_string(),
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(30_000_000)),
                    ("Y".to_string(), Tag::Int(77)),
                    ("Z".to_string(), Tag::Int(0)),
                ]),
            ),
        ]);
        let state = EndGatewayState::from_nbt(&out_of_bounds);
        assert_eq!(state.age, 5);
        assert_eq!(state.exit_portal, None, "ExitPortal hors bornes ignoré");

        // Bloc remplacé par de l'air : l'édition disparaît, le retrait arrive.
        {
            let mut world = app.world.lock().unwrap();
            world.set_block_world(4, 100, 4, crate::world::chunk::BLOCK_AIR);
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(edits.iter().all(|e| !(e.x == 4 && e.y == 36 && e.z == 4)));
        assert!(
            removals
                .iter()
                .any(|r| (r.x, r.y, r.z) == (4, 36, 4)),
            "retrait de la BE Java"
        );
        crate::world::block_entity::clear_registry();
    }

    /// Boîte de shulker : import NBT Java (`minecraft:shulker_box`, `Items`,
    /// `CustomName`) → `BlockEntity::ShulkerBox`, réexport `Items` et nom ; et
    /// `EnderItems` du joueur Java → `ender_chests` → `PlayerEdit.ender_items`.
    #[test]
    fn shulker_java_import_export_et_ender_items() {
        use crate::world::block_entity::BlockEntityKind;
        use mc_anvil::nbt::Tag;
        let mut app = test_app();
        let _guard = crate::world::block_entity::test_lock();
        crate::world::block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:shulker_box".into())),
            ("x".to_string(), Tag::Int(4)),
            ("y".to_string(), Tag::Int(36)), // y monde Java → y moteur 100
            ("z".to_string(), Tag::Int(4)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Boîte Java\"}".into()),
            ),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(1)),
                        ("id".to_string(), Tag::String("minecraft:stone".into())),
                        ("Count".to_string(), Tag::Byte(3)),
                    ])],
                },
            ),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("block entity shulker Java");
        assert_eq!(parsed.id, "minecraft:shulker_box");
        match parsed.kind {
            crate::world::java_block_entities::JavaBeKind::ShulkerBox {
                ref items,
                ref custom_name,
                ..
            } => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].id, "minecraft:stone");
                assert_eq!(items[0].count, 3);
                assert_eq!(custom_name.as_deref(), Some("Boîte Java"));
            }
            ref other => panic!("JavaBeKind::ShulkerBox attendu, obtenu {other:?}"),
        }
        app.import_java_block_entities(&[parsed]);
        let pos = (4, 100, 4);
        assert_eq!(
            block_entity::kind_at(pos),
            Some(BlockEntityKind::ShulkerBox)
        );
        match block_entity::get(pos) {
            Some(BlockEntity::ShulkerBox(s)) => {
                assert_eq!(s.slots[1], crate::inventory::ItemStack::new(
                    crate::world::chunk::BLOCK_STONE,
                    3
                ));
                assert_eq!(s.custom_name.as_deref(), Some("Boîte Java"));
            }
            other => panic!("ShulkerBox importé attendu, obtenu {other:?}"),
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 4 && e.y == 36 && e.z == 4)
            .expect("boîte exportée");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:shulker_box")
        );
        assert_eq!(
            edit.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Boîte Java\"}")
        );
        let items = edit
            .nbt
            .get("Items")
            .and_then(Tag::as_list)
            .expect("Items");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].get("Slot").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            items[0].get("id").and_then(Tag::as_str),
            Some("minecraft:stone")
        );
        block_entity::clear_registry();

        // Joueur Java : `EnderItems` (liste de compounds à `Slot`) importés
        // dans le registre Ender puis réexportés dans `PlayerEdit`.
        let player = JavaPlayerState {
            uuid: Some([1, 2, 3, 4]),
            pos: cgmath::Point3::new(0.5, 64.0, 0.5),
            yaw: 0.0,
            pitch: 0.0,
            health: 20.0,
            food: 20,
            selected_slot: 0,
            saturation: 5.0,
            exhaustion: 0.0,
            xp_level: 0,
            xp_progress: 0.0,
            xp_total: 0,
            inventory: Vec::new(),
            ender_items: vec![JavaItemStack {
                slot: 2,
                id: "minecraft:diamond".into(),
                count: 5,
                damage: 0,
                raw: Tag::Compound(vec![
                    ("Slot".to_string(), Tag::Byte(2)),
                    ("id".to_string(), Tag::String("minecraft:diamond".into())),
                    ("Count".to_string(), Tag::Byte(5)),
                ]),
            }],
            effects: Vec::new(),
            raw: Tag::Compound(vec![]),
        };
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.5, 64.0, 0.5,
        )));
        app.java_player_source = Some(player.clone());
        app.apply_java_player(&player);
        let ender = app
            .ender_chests
            .get([1, 2, 3, 4])
            .expect("EnderItems importés");
        assert_eq!(ender.slots[2].count, 5);
        assert!(ender.slots[2].item);
        assert_eq!(
            crate::minecraft_data::item_name_by_id(ender.slots[2].id as u32),
            Some("diamond")
        );
        let (_edits, player_edit, _skipped) = app.java_edits();
        let player_edit = player_edit.expect("PlayerEdit");
        let ender_items = player_edit.ender_items.expect("EnderItems exportés");
        assert_eq!(ender_items.len(), 1);
        assert_eq!(ender_items[0].slot, 2);
        assert_eq!(ender_items[0].id, "minecraft:diamond");
        assert_eq!(ender_items[0].count, 5);
        app.ender_chests.clear();
        block_entity::clear_registry();
    }

    /// Export complet : chunk généré hors région source, `level.dat` et
    /// stats/advancements écrits, source intacte, chunk source préservé.
    #[test]
    fn export_generated_chunk_level_dat_and_stats() {
        use std::sync::{Arc, Mutex};

        use crate::world::chunk::Chunk;
        use crate::world::gen::dimension::Dimension;
        use mc_anvil::nbt::{Root, Tag};
        use mc_anvil::region::{self, ChunkRecord};

        let dir = std::env::temp_dir().join(format!(
            "mc-java-full-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("region")).unwrap();
        let data = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("LevelName".to_string(), Tag::String("Test".into())),
            ("Time".to_string(), Tag::Long(1)),
            ("DayTime".to_string(), Tag::Long(2)),
            ("raining".to_string(), Tag::Byte(0)),
            ("thundering".to_string(), Tag::Byte(0)),
            ("SpawnX".to_string(), Tag::Int(0)),
            ("SpawnY".to_string(), Tag::Int(64)),
            ("SpawnZ".to_string(), Tag::Int(0)),
            ("UnknownKeep".to_string(), Tag::String("gardé".into())),
            (
                "GameRules".to_string(),
                Tag::Compound(vec![(
                    "doDaylightCycle".to_string(),
                    Tag::String("true".into()),
                )]),
            ),
        ]);
        std::fs::write(
            dir.join("level.dat"),
            mc_anvil::nbt::write_gzip(&Root::new(Tag::Compound(vec![("Data".to_string(), data)])))
                .unwrap(),
        )
        .unwrap();
        let source_chunk = Root::new(Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("xPos".to_string(), Tag::Int(0)),
            ("zPos".to_string(), Tag::Int(0)),
            ("Status".to_string(), Tag::String("minecraft:full".into())),
            ("marker".to_string(), Tag::Int(7)),
            (
                "sections".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
        ]));
        region::write_region(
            dir.join("region/r.0.0.mca"),
            &[ChunkRecord {
                local_x: 0,
                local_z: 0,
                timestamp: 7,
                nbt: source_chunk,
            }],
        )
        .unwrap();

        let uuid: [i32; 4] = [-88737165, -2120333825, -1281145790, 1309643132];
        let mut stats = crate::world::java_stats::JavaStats::default();
        stats.custom.insert("minecraft:jump".to_string(), 14);
        stats.custom.insert("minecraft:play_time".to_string(), 1803);
        crate::world::java_stats::write_stats(&dir, Some(uuid), &stats).unwrap();
        let advancements = vec![crate::world::java_stats::JavaAdvancement {
            id: "minecraft:story/form_obsidian".to_string(),
            done: true,
            criteria: std::collections::BTreeMap::new(),
        }];
        crate::world::java_stats::write_advancements(&dir, Some(uuid), &advancements).unwrap();

        let save = crate::saves::java_save_at(&dir).expect("monde Java");
        let mut app = test_app();
        app.world_saves = vec![save.clone()];
        app.world_dir = Some(save.dir.clone());

        let mut world = crate::world::world::World::with_seed_and_dimension_i64(
            save.seed,
            Dimension::Overworld,
        );
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let diamond = crate::world::java_state::state_from_anvil("minecraft:diamond_block", &[]);
        let mut chunk = Chunk::new(32, 32);
        chunk.set_block(1, 0, 1, stone);
        chunk.set_state(1, 63, 1, diamond);
        world.chunks.insert((32, 32), Arc::new(Mutex::new(chunk)));
        world.java_world = Some(Arc::new(JavaWorld::open(&dir).unwrap()));
        app.world = Arc::new(Mutex::new(world));

        app.modified_blocks.insert((33, 63, 33), diamond);
        app.world_time = 6000;
        app.weather = 2;
        app.weather_time = 123;
        app.worlds.difficulty = 3;
        app.spawn_pos = cgmath::Point3::new(10.0, 70.0 + 64.0, -20.0);
        app.game_rules.set("doDaylightCycle", 0);
        app.worlds.java_stats = Some(stats.clone());
        app.worlds.java_advancements = advancements.clone();
        app.java_player_source = Some(crate::world::java_player::JavaPlayerState {
            uuid: Some(uuid),
            pos: cgmath::Point3::new(0.5, 64.0, 0.5),
            yaw: 0.0,
            pitch: 0.0,
            health: 20.0,
            food: 20,
            selected_slot: 0,
            saturation: 5.0,
            exhaustion: 0.0,
            xp_level: 0,
            xp_progress: 0.0,
            xp_total: 0,
            inventory: Vec::new(),
            ender_items: Vec::new(),
            effects: Vec::new(),
            raw: Tag::Compound(vec![]),
        });

        let source_region_before = std::fs::read(dir.join("region/r.0.0.mca")).unwrap();
        let out = std::env::temp_dir().join(format!(
            "mc-java-full-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        app.export_java_world(&out).expect("export Java");

        // Source byte-identique.
        assert_eq!(
            std::fs::read(dir.join("region/r.0.0.mca")).unwrap(),
            source_region_before
        );

        // Chunk généré relu par l'import Java (bloc modifié inclus).
        let exported = JavaWorld::open(&out).expect("monde exporté");
        let chunk = exported
            .load_chunk(32, 32, Dimension::Overworld)
            .expect("chunk généré exporté");
        assert_eq!(
            crate::minecraft_data::block_name(chunk.get_block(1, 0, 1)),
            "stone"
        );
        assert_eq!(
            chunk.get_state(1, 63, 1),
            diamond,
            "édition du chunk généré"
        );
        // Chunk source toujours présent et intact.
        let source = exported
            .load_chunk(0, 0, Dimension::Overworld)
            .expect("chunk source");
        assert_eq!(source.java_data().unwrap().source.data_version, 3465);

        // `level.dat`.
        let level =
            mc_anvil::nbt::read_gzip(&std::fs::read(out.join("level.dat")).unwrap()).unwrap();
        let level_data = level.tag.get("Data").unwrap();
        assert_eq!(level_data.get("Time"), Some(&Tag::Long(6000)));
        assert_eq!(level_data.get("DayTime"), Some(&Tag::Long(6000)));
        assert_eq!(level_data.get("raining"), Some(&Tag::Byte(1)));
        assert_eq!(level_data.get("thundering"), Some(&Tag::Byte(1)));
        assert_eq!(level_data.get("thunderTime"), Some(&Tag::Int(123)));
        assert_eq!(level_data.get("Difficulty"), Some(&Tag::Byte(3)));
        assert_eq!(level_data.get("SpawnX"), Some(&Tag::Int(10)));
        assert_eq!(level_data.get("SpawnY"), Some(&Tag::Int(70)));
        assert_eq!(
            level_data.get("UnknownKeep").and_then(Tag::as_str),
            Some("gardé")
        );
        let rules = level_data.get("GameRules").unwrap().as_compound().unwrap();
        assert!(rules
            .iter()
            .any(|(k, v)| k == "doDaylightCycle" && v == &Tag::String("false".into())));

        // Stats/advancements pour le bon UUID, DataVersion préservée.
        let stats_after =
            crate::world::java_stats::load_stats(&out, Some(uuid)).expect("stats exportées");
        assert_eq!(stats_after.custom.get("minecraft:jump"), Some(&14));
        let adv_after = crate::world::java_stats::load_advancements(&out, Some(uuid));
        assert!(adv_after
            .iter()
            .any(|a| a.id == "minecraft:story/form_obsidian" && a.done));
        let stats_text = std::fs::read_to_string(out.join("stats").join(format!(
            "{}.json",
            crate::world::java_stats::java_uuid_string(uuid)
        )))
        .unwrap();
        assert!(stats_text.contains("\"DataVersion\":3465"), "{stats_text}");

        // Marqueur du chunk source dans la copie.
        let rf = mc_anvil::region::RegionFile::open(out.join("region/r.0.0.mca")).unwrap();
        let rec = rf.read_chunk(0, 0).unwrap().expect("chunk source copié");
        assert_eq!(rec.nbt.tag.get("marker").and_then(Tag::as_i32), Some(7));

        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&out).ok();
    }

    /// `session.lock` : refuse un monde tenu par un autre processus.
    #[test]
    fn session_lock_refuse_un_monde_deja_verrouille() {
        let dir = std::env::temp_dir().join(format!(
            "mc-java-lock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.lock");
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap();
        holder.try_lock().unwrap();
        assert!(
            JavaSessionLock::acquire(&dir).is_err(),
            "un verrou concurrent doit être refusé"
        );
        holder.unlock().unwrap();
        drop(holder);
        assert!(JavaSessionLock::acquire(&dir).is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Importe les 215 block entities du corpus dans le registre runtime.
    #[test]
    fn import_block_entities_du_corpus() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let java = JavaWorld::open(&dir).unwrap();
        let mut app = test_app();
        let list = java.all_block_entities();
        app.java_block_entity_raw = list
            .iter()
            .map(|be| ((be.pos.0, be.pos.1 + 64, be.pos.2), be.raw.clone()))
            .collect();
        app.import_java_block_entities(&list);

        let spawner = list
            .iter()
            .find(|be| be.id == "minecraft:mob_spawner")
            .expect("spawner");
        let key = (spawner.pos.0, spawner.pos.1 + 64, spawner.pos.2);
        match block_entity::get(key) {
            Some(BlockEntity::Spawner(state)) => {
                assert_eq!(state.entity, Some(MobKind::CaveSpider))
            }
            other => panic!("spawner attendu en {key:?}, obtenu {other:?}"),
        }

        let raw_chest = list
            .iter()
            .find(|be| be.id == "minecraft:chest")
            .expect("coffre");
        let key = (raw_chest.pos.0, raw_chest.pos.1 + 64, raw_chest.pos.2);
        match block_entity::get(key) {
            Some(BlockEntity::Chest(state)) => {
                assert!(state.loot_table.is_some(), "loot table du coffre");
            }
            other => panic!("coffre attendu en {key:?}, obtenu {other:?}"),
        }

        let raw_brushable = list
            .iter()
            .find(|be| be.id == "minecraft:brushable_block")
            .expect("brushable_block");
        let brushable_key = (
            raw_brushable.pos.0,
            raw_brushable.pos.1 + 64,
            raw_brushable.pos.2,
        );
        match block_entity::get(brushable_key) {
            Some(BlockEntity::Brushable(state)) => {
                assert!(
                    state.loot_table.is_some() || !state.item.is_empty(),
                    "brushable importé avec table ou item"
                );
            }
            other => panic!("brushable attendu en {brushable_key:?}, obtenu {other:?}"),
        }

        // Sérialisation d'export : les 215 BE du corpus (spawners, coffres et
        // 112 blocs suspects).
        let (exported, removals) = app.java_block_entity_edits();
        assert_eq!(exported.len(), 215);
        assert!(removals.is_empty(), "aucune BE importée n'a disparu");
        let brushable_edit = exported
            .iter()
            .find(|be| {
                be.x == raw_brushable.pos.0
                    && be.y == raw_brushable.pos.1
                    && be.z == raw_brushable.pos.2
            })
            .expect("brushable sérialisé");
        assert_eq!(
            brushable_edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:brushable_block")
        );
        assert!(brushable_edit.nbt.get("LootTable").is_some());
        let spawner = exported
            .iter()
            .find(|be| be.nbt.get("id").and_then(|t| t.as_str()) == Some("minecraft:mob_spawner"))
            .expect("spawner sérialisé");
        assert!(spawner.nbt.get("SpawnData").is_some());
        let chest_edit = exported
            .iter()
            .find(|be| {
                be.x == raw_chest.pos.0 && be.y == raw_chest.pos.1 && be.z == raw_chest.pos.2
            })
            .expect("coffre sérialisé");
        // Coffre non ouvert : NBT d'origine conservé à l'identique.
        assert_eq!(chest_edit.nbt, raw_chest.raw);
        assert!(chest_edit.nbt.get("LootTable").is_some());

        // Coffre ouvert + item ajouté : Items écrits, LootTable retirée.
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        block_entity::with_entity_mut(key, |be| {
            if let BlockEntity::Chest(state) = be {
                state.loot_table = None;
                state.slots[0] = ItemStack::new(stone, 1);
            }
        });
        let (exported, _) = app.java_block_entity_edits();
        let chest_edit = exported
            .iter()
            .find(|be| {
                be.x == raw_chest.pos.0 && be.y == raw_chest.pos.1 && be.z == raw_chest.pos.2
            })
            .expect("coffre réécrit");
        assert!(chest_edit.nbt.get("LootTable").is_none());
        match chest_edit.nbt.get("Items") {
            Some(Tag::List { items, .. }) => {
                assert_eq!(items.len(), 1);
                assert_eq!(
                    items[0].get("id").and_then(|t| t.as_str()),
                    Some("minecraft:stone")
                );
            }
            other => panic!("Items = {other:?}"),
        }

        block_entity::clear_registry();
    }

    /// Bannière : import `Patterns` + couleur de base du bloc, export moteur
    /// réécrit les motifs **sans** perdre `CustomName` ni les champs inconnus.
    #[test]
    fn import_export_banner_patterns_et_champs_inconnus() {
        use std::sync::{Arc, Mutex};

        use crate::world::chunk::Chunk;

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let red = crate::minecraft_data::id_by_name("red_banner").expect("red_banner");
        {
            let mut world = app.world.lock().unwrap();
            let mut chunk = Chunk::new(0, 0);
            chunk.set_block(10, 70, 12, red);
            world.chunks.insert((0, 0), Arc::new(Mutex::new(chunk)));
        }
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:banner".into())),
            ("x".to_string(), Tag::Int(10)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(12)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Drapeau\"}".into()),
            ),
            (
                "Patterns".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![
                            ("Pattern".to_string(), Tag::String("cre".into())),
                            ("Color".to_string(), Tag::Int(14)),
                        ]),
                        Tag::Compound(vec![
                            ("Pattern".to_string(), Tag::String("bo".into())),
                            ("Color".to_string(), Tag::Int(1)),
                        ]),
                    ],
                },
            ),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let list = vec![JavaBlockEntity {
            pos: (10, 6, 12),
            id: "minecraft:banner".to_string(),
            kind: JavaBeKind::Other,
            raw: raw.clone(),
        }];
        app.java_block_entity_raw = std::iter::once(((10, 70, 12), raw.clone())).collect();
        app.import_java_block_entities(&list);

        let key = (10, 70, 12);
        match block_entity::get(key) {
            Some(BlockEntity::Banner(state)) => {
                // Couleur de base lue sur le bloc (`red_banner` = 14).
                assert_eq!(state.base_color, 14);
                assert_eq!(
                    state.patterns,
                    vec![
                        crate::minecraft_data::BannerPatternInstance::new("cre", 14),
                        crate::minecraft_data::BannerPatternInstance::new("bo", 1),
                    ]
                );
            }
            other => panic!("bannière attendue en {key:?}, obtenu {other:?}"),
        }

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 10 && e.y == 6 && e.z == 12)
            .expect("bannière exportée");
        assert_eq!(
            edit.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Drapeau\"}")
        );
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        let patterns = edit
            .nbt
            .get("Patterns")
            .and_then(Tag::as_list)
            .expect("Patterns");
        assert_eq!(patterns.len(), 2);
        assert_eq!(
            patterns[0].get("Pattern").and_then(Tag::as_str),
            Some("cre")
        );
        assert_eq!(patterns[0].get("Color").and_then(Tag::as_i32), Some(14));
        assert_eq!(
            patterns[1].get("Pattern").and_then(Tag::as_str),
            Some("bo")
        );
        assert_eq!(patterns[1].get("Color").and_then(Tag::as_i32), Some(1));

        // Édition moteur : les nouveaux motifs remplacent `Patterns`, les
        // champs inconnus survivent.
        block_entity::with_entity_mut(key, |be| {
            if let BlockEntity::Banner(state) = be {
                state.patterns =
                    vec![crate::minecraft_data::BannerPatternInstance::new("flo", 4)];
            }
        });
        let (edits, _) = app.java_block_entity_edits();
        let edit = edits
            .iter()
            .find(|e| e.x == 10 && e.y == 6 && e.z == 12)
            .expect("bannière réécrite");
        let patterns = edit.nbt.get("Patterns").and_then(Tag::as_list).unwrap();
        assert_eq!(patterns.len(), 1);
        assert_eq!(
            patterns[0].get("Pattern").and_then(Tag::as_str),
            Some("flo")
        );
        assert_eq!(
            edit.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Drapeau\"}")
        );

        block_entity::clear_registry();
    }

    /// Bloc de structure : tous les champs `saveAdditional` (noms d'enum
    /// majuscules inclus) + clamps Vanilla, et réexport sans perte.
    #[test]
    fn import_export_structure_block_tous_les_champs() {
        use std::sync::{Arc, Mutex};

        use crate::world::block::property;
        use crate::world::chunk::Chunk;

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let block = crate::minecraft_data::id_by_name("structure_block").expect("structure_block");
        {
            let mut world = app.world.lock().unwrap();
            let mut chunk = Chunk::new(0, 0);
            chunk.set_block(2, 70, 3, block);
            world.chunks.insert((0, 0), Arc::new(Mutex::new(chunk)));
        }
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:structure_block".into()),
            ),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(3)),
            ("name".to_string(), Tag::String("minecraft:demo/house".into())),
            ("author".to_string(), Tag::String("Eliott".into())),
            ("metadata".to_string(), Tag::String("custom".into())),
            ("posX".to_string(), Tag::Int(-3)),
            ("posY".to_string(), Tag::Int(2)),
            ("posZ".to_string(), Tag::Int(7)),
            // Taille hors bornes : `StructureBlockEntity.load` clampe à 48.
            ("sizeX".to_string(), Tag::Int(50)),
            ("sizeY".to_string(), Tag::Int(6)),
            ("sizeZ".to_string(), Tag::Int(7)),
            ("rotation".to_string(), Tag::String("CLOCKWISE_90".into())),
            ("mirror".to_string(), Tag::String("LEFT_RIGHT".into())),
            ("mode".to_string(), Tag::String("SAVE".into())),
            ("ignoreEntities".to_string(), Tag::Byte(0)),
            ("powered".to_string(), Tag::Byte(1)),
            ("showair".to_string(), Tag::Byte(1)),
            ("showboundingbox".to_string(), Tag::Byte(0)),
            ("integrity".to_string(), Tag::Float(0.75)),
            ("seed".to_string(), Tag::Long(123456789)),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let list = vec![JavaBlockEntity {
            pos: (2, 6, 3),
            id: "minecraft:structure_block".to_string(),
            kind: JavaBeKind::Other,
            raw: raw.clone(),
        }];
        app.java_block_entity_raw = std::iter::once(((2, 70, 3), raw.clone())).collect();
        app.import_java_block_entities(&list);

        let key = (2, 70, 3);
        match block_entity::get(key) {
            Some(BlockEntity::Structure(state)) => {
                assert_eq!(state.name, "minecraft:demo/house");
                assert_eq!(state.author, "Eliott");
                assert_eq!(state.metadata, "custom");
                assert_eq!(state.pos, (-3, 2, 7));
                assert_eq!(state.size, (48, 6, 7));
                assert_eq!(state.rotation, crate::world::gen::structure::piece::Rotation::Clockwise90);
                assert_eq!(state.mirror, crate::world::gen::structure::piece::Mirror::LeftRight);
                assert_eq!(
                    state.mode,
                    crate::world::block_entity::StructureMode::Save
                );
                assert!(!state.ignore_entities);
                assert!(state.powered);
                assert!(state.show_air);
                assert!(!state.show_bounding_box);
                assert_eq!(state.integrity, 0.75);
                assert_eq!(state.seed, 123456789);
            }
            other => panic!("bloc de structure attendu en {key:?}, obtenu {other:?}"),
        }
        // `updateBlockState` : le mode NBT est reporté sur l'état de bloc.
        let state = app.world.lock().unwrap().get_state_world(2, 70, 3);
        assert_eq!(property(state, "mode"), Some("save"));

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 2 && e.y == 6 && e.z == 3)
            .expect("bloc de structure exporté");
        let text = |key: &str| edit.nbt.get(key).and_then(Tag::as_str);
        let int = |key: &str| edit.nbt.get(key).and_then(Tag::as_i32);
        let boolean = |key: &str| edit.nbt.get(key).and_then(Tag::as_i8).map(|v| v != 0);
        assert_eq!(text("name"), Some("minecraft:demo/house"));
        assert_eq!(text("author"), Some("Eliott"));
        assert_eq!(text("metadata"), Some("custom"));
        assert_eq!(int("posX"), Some(-3));
        assert_eq!(int("posY"), Some(2));
        assert_eq!(int("posZ"), Some(7));
        assert_eq!(int("sizeX"), Some(48));
        assert_eq!(int("sizeY"), Some(6));
        assert_eq!(int("sizeZ"), Some(7));
        assert_eq!(text("rotation"), Some("CLOCKWISE_90"));
        assert_eq!(text("mirror"), Some("LEFT_RIGHT"));
        assert_eq!(text("mode"), Some("SAVE"));
        assert_eq!(boolean("ignoreEntities"), Some(false));
        assert_eq!(boolean("powered"), Some(true));
        assert_eq!(boolean("showair"), Some(true));
        assert_eq!(boolean("showboundingbox"), Some(false));
        match edit.nbt.get("integrity") {
            Some(Tag::Float(v)) => assert_eq!(*v, 0.75),
            other => panic!("integrity = {other:?}"),
        }
        assert_eq!(edit.nbt.get("seed").and_then(Tag::as_i64), Some(123456789));
        assert_eq!(text("UnknownKeep"), Some("ok"));

        block_entity::clear_registry();
    }

    /// Une BE importée dont le bloc a été cassé (entrée registre disparue) est
    /// retirée de l'export ; une BE brute inconnue (ex. crâne) n'est jamais
    /// retirée. Les blocs suspects typés suivent la règle des BE importées.
    #[test]
    fn java_be_retrait_seulement_des_types_importes() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let java = JavaWorld::open(&dir).unwrap();
        let mut app = test_app();
        let list = java.all_block_entities();
        app.java_block_entity_raw = list
            .iter()
            .map(|be| ((be.pos.0, be.pos.1 + 64, be.pos.2), be.raw.clone()))
            .collect();
        app.import_java_block_entities(&list);

        let chest = list
            .iter()
            .find(|be| be.id == "minecraft:chest")
            .expect("coffre");
        let key = (chest.pos.0, chest.pos.1 + 64, chest.pos.2);
        assert!(block_entity::is_registered(key));
        block_entity::forget(key);

        let brushable = list
            .iter()
            .find(|be| be.id == "minecraft:brushable_block")
            .expect("brushable");
        let brushable_key = (
            brushable.pos.0,
            brushable.pos.1 + 64,
            brushable.pos.2,
        );
        assert!(block_entity::is_registered(brushable_key));

        let (edits, removals) = app.java_block_entity_edits();
        assert!(
            removals
                .iter()
                .any(|r| { r.x == chest.pos.0 && r.y == chest.pos.1 && r.z == chest.pos.2 }),
            "le coffre cassé doit être retiré"
        );
        assert!(
            !edits
                .iter()
                .any(|e| { e.x == chest.pos.0 && e.y == chest.pos.1 && e.z == chest.pos.2 }),
            "aucune édition pour une BE disparue"
        );
        assert!(
            !removals.iter().any(|r| {
                r.x == brushable.pos.0
                    && r.y == brushable.pos.1
                    && r.z == brushable.pos.2
            }),
            "le bloc suspect encore présent n'est pas retiré"
        );

        // Bloc suspect cassé : la BE importée disparue est retirée.
        block_entity::forget(brushable_key);
        let (edits, removals) = app.java_block_entity_edits();
        assert!(
            removals.iter().any(|r| {
                r.x == brushable.pos.0
                    && r.y == brushable.pos.1
                    && r.z == brushable.pos.2
            }),
            "le brushable cassé doit être retiré"
        );
        assert!(
            !edits.iter().any(|e| {
                e.x == brushable.pos.0
                    && e.y == brushable.pos.1
                    && e.z == brushable.pos.2
            }),
            "aucune édition pour le brushable disparu"
        );

        // Unknown raw BE (ex. piston, hors registre `BlockEntity`) : jamais
        // retirée, même sans entrée moteur.
        let unknown_key = (50, 70, 50);
        app.java_block_entity_raw.insert(
            unknown_key,
            Tag::Compound(vec![
                ("id".to_string(), Tag::String("minecraft:piston".into())),
                ("x".to_string(), Tag::Int(50)),
                ("y".to_string(), Tag::Int(6)),
                ("z".to_string(), Tag::Int(50)),
            ]),
        );
        let (_, removals) = app.java_block_entity_edits();
        assert!(
            !removals
                .iter()
                .any(|r| { r.x == 50 && r.y == 6 && r.z == 50 }),
            "les BE inconnues restent intactes"
        );

        block_entity::clear_registry();
    }

    /// Bloc suspect : import `LootTable`/`LootTableSeed`/`item`, export fidèle
    /// à `saveAdditional` sans perdre les champs inconnus du block entity ni
    /// ceux de l'item.
    #[test]
    fn import_export_brushable_loot_item_et_champs_inconnus() {
        use std::sync::{Arc, Mutex};

        use crate::world::chunk::Chunk;

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let suspicious =
            crate::minecraft_data::id_by_name("suspicious_sand").expect("suspicious_sand");
        {
            let mut world = app.world.lock().unwrap();
            let mut chunk = Chunk::new(0, 0);
            chunk.set_block(10, 70, 12, suspicious);
            chunk.set_block(11, 70, 12, suspicious);
            world.chunks.insert((0, 0), Arc::new(Mutex::new(chunk)));
        }
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brushable_block".into()),
            ),
            ("x".to_string(), Tag::Int(10)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(12)),
            (
                "LootTable".to_string(),
                Tag::String("minecraft:archaeology/ocean_ruin_warm".into()),
            ),
            ("LootTableSeed".to_string(), Tag::Long(4242)),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let list = vec![JavaBlockEntity {
            pos: (10, 6, 12),
            id: "minecraft:brushable_block".to_string(),
            kind: JavaBeKind::Brushable {
                loot_table: Some("minecraft:archaeology/ocean_ruin_warm".to_string()),
                loot_table_seed: 4242,
                item: None,
                hit_direction: None,
            },
            raw: raw.clone(),
        }];
        app.java_block_entity_raw = std::iter::once(((10, 70, 12), raw.clone())).collect();
        app.import_java_block_entities(&list);
        let key = (10, 70, 12);
        match block_entity::get(key) {
            Some(BlockEntity::Brushable(state)) => {
                assert_eq!(
                    state.loot_table.as_deref(),
                    Some("archaeology/ocean_ruin_warm")
                );
                assert_eq!(state.loot_table_seed, 4242);
                assert!(state.item.is_empty());
            }
            other => panic!("brushable attendu en {key:?}, obtenu {other:?}"),
        }

        // Export avant brossage : LootTable + seed, champs inconnus conservés.
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 10 && e.y == 6 && e.z == 12)
            .expect("brushable exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:brushable_block")
        );
        assert_eq!(
            edit.nbt.get("LootTable").and_then(Tag::as_str),
            Some("minecraft:archaeology/ocean_ruin_warm")
        );
        assert_eq!(edit.nbt.get("LootTableSeed").and_then(Tag::as_i64), Some(4242));
        assert_eq!(edit.nbt.get("UnknownKeep").and_then(Tag::as_str), Some("ok"));
        assert!(edit.nbt.get("item").is_none());

        // Après brossage (table consommée + item de loot) : `item` écrit,
        // métadonnées et champs inconnus du block entity préservés.
        let diamond = u16::try_from(crate::minecraft_data::item_id_by_name("diamond").unwrap())
            .expect("id");
        block_entity::with_entity_mut(key, |be| {
            if let BlockEntity::Brushable(state) = be {
                state.loot_table = None;
                state.loot_table_seed = 0;
                state.item = ItemStack::new_item(diamond, 1);
                state.hit_direction = Some(crate::world::chunk::Face::North);
                let mut meta = ItemMeta::default();
                meta.custom_name = Some("Trouvaille".to_string());
                meta.damage = 3;
                state.item_meta = Some(meta);
            }
        });
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 10 && e.y == 6 && e.z == 12)
            .expect("brushable réécrit");
        assert!(edit.nbt.get("LootTable").is_none());
        assert!(edit.nbt.get("LootTableSeed").is_none());
        assert_eq!(edit.nbt.get("hit_direction").and_then(Tag::as_i32), Some(2));
        assert_eq!(edit.nbt.get("UnknownKeep").and_then(Tag::as_str), Some("ok"));
        let item = edit.nbt.get("item").expect("item");
        assert_eq!(item.get("id").and_then(Tag::as_str), Some("minecraft:diamond"));
        assert_eq!(item.get("Count").and_then(Tag::as_i8), Some(1));
        let tag = item.get("tag").expect("tag de l'item");
        assert_eq!(tag.get("Damage").and_then(Tag::as_i32), Some(3));
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("Name"))
                .and_then(Tag::as_str),
            Some("{\"text\":\"Trouvaille\"}")
        );

        // Import d'un block entity portant `item` (sans LootTable) et d'un tag
        // d'item inconnu : le champ inconnu survit au réexport.
        let raw_item = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brushable_block".into()),
            ),
            ("x".to_string(), Tag::Int(11)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(12)),
            (
                "item".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:diamond".into())),
                    ("Count".to_string(), Tag::Byte(1)),
                    (
                        "tag".to_string(),
                        Tag::Compound(vec![
                            (
                                "display".to_string(),
                                Tag::Compound(vec![(
                                    "Name".to_string(),
                                    Tag::String("{\"text\":\"Trouvaille\"}".into()),
                                )]),
                            ),
                            ("UnknownItem".to_string(), Tag::String("keep".into())),
                        ]),
                    ),
                ]),
            ),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw_item)
            .expect("BE Java brushable");
        app.java_block_entity_raw
            .insert((11, 70, 12), raw_item.clone());
        app.import_java_block_entities(&[parsed]);
        match block_entity::get((11, 70, 12)) {
            Some(BlockEntity::Brushable(state)) => {
                assert_eq!(state.item.id, diamond);
                assert_eq!(
                    state.item_meta.as_ref().and_then(|m| m.custom_name.as_deref()),
                    Some("Trouvaille")
                );
            }
            other => panic!("brushable item attendu, obtenu {other:?}"),
        }
        let (edits, _) = app.java_block_entity_edits();
        let edit = edits
            .iter()
            .find(|e| e.x == 11 && e.y == 6 && e.z == 12)
            .expect("brushable item exporté");
        let item = edit.nbt.get("item").expect("item");
        assert_eq!(
            item.get("tag")
                .and_then(|t| t.get("UnknownItem"))
                .and_then(Tag::as_str),
            Some("keep")
        );

        block_entity::clear_registry();
    }

    /// Une BE moteur nouvellement posée (absente de la carte brute) reçoit un
    /// template Anvil complet, sans retrait parasite.
    #[test]
    fn java_be_nouvelle_absente_du_brut_est_exportee() {
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut app = test_app();
        let pos = (12345, 100, -12345);
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        let mut state = ChestState::single();
        state.slots[0] = ItemStack::new(stone, 4);
        block_entity::store(pos, BlockEntity::Chest(state));

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == pos)
            .expect("nouvelle BE exportée");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:chest")
        );
        match edit.nbt.get("Items") {
            Some(Tag::List { items, .. }) => {
                assert_eq!(items.len(), 1);
                assert_eq!(
                    items[0].get("id").and_then(Tag::as_str),
                    Some("minecraft:stone")
                );
                assert_eq!(items[0].get("Count").and_then(Tag::as_i8), Some(4));
            }
            other => panic!("Items = {other:?}"),
        }

        block_entity::forget(pos);
    }

    /// Double coffre importé : l'état du couple vit à la clé canonique, donc la
    /// moitié Est n'a pas d'entrée propre. Elle ne doit pas être retirée quand
    /// son chunk est déchargé (les deux NBT bruts restent intacts).
    #[test]
    fn java_be_double_coffre_non_retire_si_chunk_decharge() {
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut app = test_app();
        let west = (12346, 100, -12346);
        let east = (12347, 100, -12346);
        for p in [west, east] {
            app.java_block_entity_raw.insert(
                p,
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:chest".into())),
                    ("x".to_string(), Tag::Int(p.0)),
                    ("y".to_string(), Tag::Int(p.1 - 64)),
                    ("z".to_string(), Tag::Int(p.2)),
                ]),
            );
        }
        block_entity::store(west, BlockEntity::Chest(ChestState::double()));

        let (_, removals) = app.java_block_entity_edits();
        assert!(
            !removals.iter().any(|r| [west, east]
                .iter()
                .any(|p| { r.x == p.0 && r.y == p.1 - 64 && r.z == p.2 })),
            "les deux moitiés du double coffre restent intactes"
        );

        block_entity::forget(west);
    }

    /// Export M3 : une édition de bloc est appliquée à la copie, pas à la
    /// source.
    #[test]
    fn export_java_world_applique_les_edits() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let save = crate::saves::java_save_at(&dir).expect("monde Java");
        let mut app = test_app();
        app.world_dir = Some(save.dir.clone());
        app.world_saves = vec![save];
        let glass = crate::world::java_state::state_from_anvil("minecraft:glass", &[]);
        app.modified_blocks.insert((-132, 67 + 64, -34), glass);

        let out = std::env::temp_dir().join(format!(
            "mc-engine-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert_eq!(app.export_java_world(&out).unwrap(), 1);

        let exported = mc_anvil::world::World::open(&out).unwrap();
        assert_eq!(exported.block(-132, 67, -34).unwrap(), "minecraft:glass");
        let source = mc_anvil::world::World::open(&dir).unwrap();
        assert_eq!(source.block(-132, 67, -34).unwrap(), "minecraft:glowstone");
        std::fs::remove_dir_all(&out).ok();
    }

    /// Mobs : mise à jour `Pos`/`Health` par UUID et retrait des morts.
    #[test]
    fn java_entity_edits_maj_et_retrait() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let java = JavaWorld::open(&dir).unwrap();
        let entities = java.spawnable_entities();
        let mut app = test_app();
        app.java_entity_raw = entities
            .iter()
            .filter(|e| e.id != "minecraft:item" && MobKind::from_name(&e.id).is_some())
            .filter_map(|e| e.uuid.map(|uuid| (uuid, e.raw.clone())))
            .collect();
        app.spawn_java_entities(&entities);

        let index = app
            .mobs
            .iter()
            .position(|mob| mob.java_uuid.is_some())
            .expect("mob Java importé");
        let uuid = app.mobs[index].java_uuid.unwrap();
        app.mobs[index].position.x += 1.0;
        app.mobs[index].health = 5.0;

        let (edits, _) = app.java_entity_edits();
        let edit = edits
            .iter()
            .find(|edit| edit.uuid == uuid)
            .expect("édition du mob");
        match edit.nbt.get("Health") {
            Some(Tag::Float(v)) => assert_eq!(*v, 5.0),
            other => panic!("Health = {other:?}"),
        }
        assert!(edit.nbt.get("Pos").is_some());

        app.mobs.remove(index);
        let (_, removals) = app.java_entity_edits();
        assert!(
            removals.iter().any(|remove| remove.uuid == uuid),
            "un mob retiré doit être supprimé du monde Java"
        );
    }

    /// Les items au sol (importés **et** natifs) sont persistés avec un UUID
    /// stable : un drop de mob/bloc survit au rechargement, et un item ramassé
    /// est retiré du monde Java (pas de duplication).
    #[test]
    fn java_entity_edits_items_persistes() {
        let mut app = test_app();
        let mut rng = 0x1234_5678u32;
        let item = crate::entity::ItemEntity::spawn_item(1, 1, 3, 10, 70, 10, &mut rng);
        let uuid = item.java_uuid.expect("UUID d'item");
        app.items.push(item);

        let (edits, _) = app.java_entity_edits();
        let edit = edits
            .iter()
            .find(|e| e.uuid == uuid)
            .expect("édition d'item");
        assert_eq!(
            edit.nbt.get("id").and_then(|t| t.as_str()),
            Some("minecraft:item")
        );
        assert!(edit.nbt.get("UUID").is_some(), "UUID écrit");
        assert!(edit.nbt.get("Item").is_some(), "pile écrite");

        // Simule le rafraîchissement effectué après une sauvegarde en place :
        // l'item existe désormais dans la source, sa disparition doit produire
        // un retrait (sinon l'item rechargerait à l'infini).
        app.java_entity_raw.insert(uuid, edit.nbt.clone());
        app.items.clear();
        let (_, removals) = app.java_entity_edits();
        assert!(
            removals.iter().any(|r| r.uuid == uuid),
            "un item ramassé/expiré doit être supprimé du monde Java"
        );
    }

    /// Sauvegarde en place sous `saves/` : backup zip + patch de la source.
    #[test]
    fn save_java_in_place_backup_et_patch() {
        let Some(src) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let dir = format!(
            "__test_java_inplace_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let world_path = crate::saves::world_path(&dir);
        let _ = std::fs::remove_dir_all(&world_path);
        // Copie inscriptible du corpus.
        mc_anvil::world::World::open(&src)
            .unwrap()
            .roundtrip(&world_path)
            .unwrap();

        let save = crate::saves::java_save_at(&world_path).expect("monde Java copié");
        let mut app = test_app();
        app.world_dir = Some(dir.clone());
        app.world_saves = vec![save];
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            -124.0, 130.0, -32.0,
        )));
        let glass = crate::world::java_state::state_from_anvil("minecraft:glass", &[]);
        app.modified_blocks.insert((-132, 67 + 64, -34), glass);
        // Inventaire d'origine (vide) + une pile moteur à exporter.
        app.java_player_source = JavaWorld::open(&src).unwrap().player.clone();
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        app.inventory.slots[0] = crate::inventory::ItemStack::new(stone, 3);

        let (count, backup) = app.save_java_in_place().expect("sauvegarde en place");
        assert_eq!(count, 1);
        assert!(backup.is_file(), "backup zip créé : {}", backup.display());

        let patched = mc_anvil::world::World::open(&world_path).unwrap();
        assert_eq!(patched.block(-132, 67, -34).unwrap(), "minecraft:glass");
        let level = mc_anvil::nbt::read_gzip(&std::fs::read(world_path.join("level.dat")).unwrap())
            .unwrap();
        let inv = level
            .tag
            .get("Data")
            .and_then(|d| d.get("Player"))
            .and_then(|p| p.get("Inventory"))
            .and_then(|t| t.as_list())
            .expect("Inventory exporté");
        assert_eq!(inv.len(), 1);
        assert_eq!(
            inv[0].get("id").and_then(|t| t.as_str()),
            Some("minecraft:stone")
        );
        assert_eq!(inv[0].get("Count").and_then(|t| t.as_i8()), Some(3));
        // La source d'origine (corpus) est intacte.
        let original = mc_anvil::world::World::open(&src).unwrap();
        assert_eq!(
            original.block(-132, 67, -34).unwrap(),
            "minecraft:glowstone"
        );

        let _ = std::fs::remove_dir_all(&world_path);
        let _ = std::fs::remove_file(&backup);
    }

    /// Joueur Java minimal (aucun NBT, inventaire vide) pour tester l'XP/effets.
    fn player_synthetique() -> JavaPlayerState {
        use crate::world::java_player::JavaEffect;
        JavaPlayerState {
            uuid: None,
            pos: cgmath::Point3::new(0.0, 64.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            health: 20.0,
            food: 20,
            selected_slot: 0,
            saturation: 5.0,
            exhaustion: 0.0,
            xp_level: 17,
            xp_progress: 0.25,
            xp_total: 420,
            inventory: Vec::new(),
            ender_items: Vec::new(),
            effects: vec![JavaEffect {
                id: "minecraft:speed".to_string(),
                amplifier: 2,
                duration: 300,
                ambient: false,
                show_particles: true,
                show_icon: true,
            }],
            raw: Tag::End,
        }
    }

    /// `App` par défaut : XP/effets vides ; `apply_java_player` les remplit
    /// (niveau/progression/total + effet avec son amplificateur et sa durée).
    #[test]
    fn app_default_xp_effets_vides_puis_import_java() {
        let mut app = App::default();
        app.audio = None;
        assert_eq!(
            app.worlds.experience,
            crate::entity::experience::Experience::default(),
            "XP vide par défaut"
        );
        assert_eq!(
            app.worlds.effects.iter().count(),
            0,
            "aucun effet par défaut"
        );

        let player = player_synthetique();
        app.apply_java_player(&player);

        assert_eq!(app.worlds.experience.level, 17);
        assert!((app.worlds.experience.progress - 0.25).abs() < 1e-6);
        assert_eq!(app.worlds.experience.total, 420);
        let speed = app
            .worlds
            .effects
            .get("minecraft:speed")
            .expect("effet Speed importé");
        assert_eq!(speed.amplifier, 2);
        assert_eq!(speed.duration, 300);
        // Durées importées affichées telles quelles (aucun tick d'effet).
        assert_eq!(crate::ui::hud::format_duration(speed.duration), "00:15");
        assert_eq!(
            crate::ui::hud::effect_lines(&app.worlds.effects),
            vec!["Speed III 00:15"]
        );
    }

    /// `warden_spawn_tracker` Java : lu à l'import (`apply_java_player`) et
    /// réécrit à l'export (`java_edits` → `PlayerEdit::warden_spawn_tracker`).
    #[test]
    fn warden_spawn_tracker_java_import_export() {
        use crate::world::block_entity::sculk_shrieker::WardenSpawnTracker;
        let mut app = App::default();
        app.audio = None;
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.5, 64.0, 0.5,
        )));
        let mut player = player_synthetique();
        player.raw = Tag::Compound(vec![(
            "warden_spawn_tracker".into(),
            Tag::Compound(vec![
                ("ticks_since_last_warning".into(), Tag::Int(120)),
                ("warning_level".into(), Tag::Int(3)),
                ("cooldown_ticks".into(), Tag::Int(77)),
            ]),
        )]);
        app.java_player_source = Some(player.clone());
        app.apply_java_player(&player);
        assert_eq!(
            app.world.lock().unwrap().local_player.tracker,
            WardenSpawnTracker::new(120, 3, 77)
        );

        let (_edits, player_edit, _skipped) = app.java_edits();
        let player_edit = player_edit.expect("PlayerEdit");
        let tag = player_edit
            .warden_spawn_tracker
            .expect("warden_spawn_tracker exporté");
        assert_eq!(
            WardenSpawnTracker::from_java_tag(&tag),
            WardenSpawnTracker::new(120, 3, 77)
        );
    }

    /// Applique vie/faim/inventaire/orientation du joueur Java.
    #[test]
    fn apply_player_du_corpus() {
        let Some(dir) = corpus() else {
            eprintln!("corpus absent — test ignoré");
            return;
        };
        let java = JavaWorld::open(&dir).unwrap();
        let mut player = java.player.clone().expect("joueur Java");
        player.health = 17.0;
        player.food = 12;
        player.selected_slot = 5;
        player
            .inventory
            .push(crate::world::java_item::JavaItemStack {
                slot: 0,
                id: "minecraft:stone".to_string(),
                count: 3,
                damage: 0,
                raw: mc_anvil::nbt::Tag::End,
            });
        // Armure Java (100 = pieds) et off-hand (150, écrit -106 en Byte).
        player
            .inventory
            .push(crate::world::java_item::JavaItemStack {
                slot: 100,
                id: "minecraft:diamond_boots".to_string(),
                count: 1,
                damage: 0,
                raw: mc_anvil::nbt::Tag::End,
            });
        player
            .inventory
            .push(crate::world::java_item::JavaItemStack {
                slot: -106,
                id: "minecraft:shield".to_string(),
                count: 1,
                damage: 0,
                raw: mc_anvil::nbt::Tag::End,
            });

        let mut app = test_app();
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.0, 130.0, 0.0,
        )));
        app.apply_java_player(&player);

        assert_eq!(app.player_health.health, 17.0);
        assert_eq!(app.player_health.food.food_level(), 12);
        let held = app.inventory.slots[0];
        assert!(!held.is_empty());
        assert_eq!(held.count, 3);
        assert_eq!(
            app.inventory.slots[36].count, 1,
            "armure Java 100 → moteur 36"
        );
        assert_eq!(
            app.inventory.slots[40].count, 1,
            "off-hand Java -106/150 → moteur 40"
        );
        assert_eq!(app.inventory.hotbar_selected, 5, "SelectedItemSlot");
        assert_eq!(
            java_slot_from_engine(36),
            100,
            "export armure → slot Java 100"
        );
        assert_eq!(java_slot_from_engine(40), 150, "export off-hand");
        assert_eq!(
            app.player.as_ref().unwrap().camera.yaw,
            player.yaw,
            "orientation importée"
        );
    }

    // ── M3 v3 : équipement à la mort, passagers, nouveaux mobs ───────────────

    fn pos_list(x: f64, y: f64, z: f64) -> Tag {
        Tag::List {
            elem_type: 6,
            items: vec![Tag::Double(x), Tag::Double(y), Tag::Double(z)],
        }
    }

    /// Un mob **importé** tué largue son équipement
    /// (`Mob.dropCustomDeathLoot`) : la pile exacte (`tag`/`Damage`) devient un
    /// `ItemEntity`, et l'édition d'export porte le compound d'origine.
    #[test]
    fn mort_mob_importe_droppe_equipement_avec_tag() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        app.game_rules.set("doMobSpawning", 1);
        app.mob_spawn_cooldown = i32::MAX;
        app.worlds.difficulty = 2; // Normal : le cadavre n'est pas purgé en Paix
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.0, 100.0, 0.0,
        )));
        let uuid = [0x11, 0x22, 0x33, 0x44];
        // Épée en main droite, garantie (chance > 1), avec `Damage` dans `tag`.
        let sword = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".to_string()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Damage".to_string(), Tag::Int(7))]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:zombie".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(0.0, 100.0, 0.0)),
            (
                "HandItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![sword.clone(), Tag::Compound(vec![])],
                },
            ),
            (
                "HandDropChances".to_string(),
                Tag::List {
                    elem_type: 5,
                    items: vec![Tag::Float(2.0), Tag::Float(0.0)],
                },
            ),
        ]);
        app.java_entity_raw.insert(uuid, raw);
        let mut mob = crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Zombie,
            cgmath::Vector3::new(1.0, 100.0, 0.0),
            &mut app.rng,
        );
        mob.java_uuid = Some(uuid);
        mob.health = 0.0; // mort
        app.mobs.push(mob);

        app.update_mobs();
        // Le cadavre reste 20 ticks pour l'animation de mort Vanilla
        // (`LivingEntity.tickDeath`), puis est retiré.
        assert_eq!(app.mobs.len(), 1, "cadavre conservé pendant l'animation");
        for _ in 0..20 {
            app.update_mobs();
        }
        assert!(app.mobs.is_empty(), "le mob mort est retiré après 20 ticks");

        let item = app
            .items
            .iter()
            .find(|item| {
                item.java_uuid.is_some_and(|u| {
                    app.java_entity_raw
                        .get(&u)
                        .and_then(|r| r.get("Item"))
                        .and_then(|s| s.get("tag"))
                        .is_some()
                })
            })
            .expect("l'épée est larguée");
        // Le NBT d'origine de l'item porte la pile exacte.
        let raw_item = app
            .java_entity_raw
            .get(&item.java_uuid.unwrap())
            .and_then(|r| r.get("Item"))
            .expect("Item brut");
        assert_eq!(raw_item, &sword, "pile d'origine préservée");

        // L'édition d'export porte le compound d'origine (`tag` inclus).
        let (edits, _) = app.java_entity_edits();
        let edit = edits
            .iter()
            .find(|e| e.uuid == item.java_uuid.unwrap())
            .expect("édition de l'item largué");
        let exported = edit.nbt.get("Item").expect("Item exporté");
        assert_eq!(exported, &sword, "compound Item identique à la source");
        assert_eq!(
            exported.get("id").and_then(Tag::as_str),
            Some("minecraft:diamond_sword")
        );
        assert_eq!(
            exported.get("tag"),
            sword.get("tag"),
            "tag/Damage préservés"
        );
        assert_eq!(exported.get("Count"), sword.get("Count"));
    }

    /// Un véhicule importé retiré (mort) ne supprime pas ses passagers
    /// imbriqués : chacun est ré-émis en entité de premier niveau
    /// (UUID/NBT préservés), puis le véhicule est retiré.
    #[test]
    fn passagers_imbriques_reemis_au_retrait_du_vehicule() {
        let mut app = test_app();
        let vehicle_uuid = [10, 0, 0, 0];
        let passenger_uuid = [20, 0, 0, 0];
        let passenger = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:skeleton".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(passenger_uuid.to_vec())),
            ("Pos".to_string(), pos_list(0.0, 64.0, 0.0)),
        ]);
        let vehicle = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:spider".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(vehicle_uuid.to_vec())),
            ("Pos".to_string(), pos_list(0.0, 64.0, 0.0)),
            (
                "Passengers".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![passenger.clone()],
                },
            ),
        ]);
        app.java_entity_raw.insert(vehicle_uuid, vehicle);
        // Aucun mob moteur : le véhicule n'existe plus → retrait.
        let (edits, removals) = app.java_entity_edits();
        assert!(
            removals.iter().any(|r| r.uuid == vehicle_uuid),
            "le véhicule est retiré"
        );
        let edit = edits
            .iter()
            .find(|e| e.uuid == passenger_uuid)
            .expect("le passager est détaché en entité de premier niveau");
        assert_eq!(edit.nbt, passenger, "NBT du passager préservé");
        assert_eq!(edit.x, 0);
        assert_eq!(edit.z, 0);
    }

    /// Un véhicule importé (wagonnet coffre) sans état runtime n'est ni
    /// instancié ni retiré : son NBT brut (UUID, `Items`, champs inconnus) est
    /// réémis à l'identique. Aucun doublon n'est créé.
    #[test]
    fn vehicule_importe_preserve_sans_retrait() {
        let mut app = test_app();
        let uuid = [30, 0, 0, 0];
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chest_minecart".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(4.5, 70.0, -2.5)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(0)),
                        ("id".to_string(), Tag::String("minecraft:stone".to_string())),
                        ("Count".to_string(), Tag::Byte(3)),
                    ])],
                },
            ),
            (
                "CustomName".to_string(),
                Tag::String("\"Cargo\"".to_string()),
            ),
            ("ModUnknown".to_string(), Tag::Int(9)),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity véhicule");
        app.spawn_java_entities(&[entity]);
        assert!(app.mobs.is_empty(), "aucun mob créé");
        assert!(app.items.is_empty(), "aucun item créé");
        assert!(
            app.java_entity_raw.contains_key(&uuid),
            "NBT du véhicule suivi"
        );

        let (edits, removals) = app.java_entity_edits();
        assert!(
            !removals.iter().any(|r| r.uuid == uuid),
            "le véhicule ne doit pas être retiré"
        );
        let edit = edits
            .iter()
            .find(|e| e.uuid == uuid)
            .expect("le véhicule est réexporté");
        assert_eq!(edit.nbt, raw, "NBT brut byte-identique");
        assert_eq!(edit.x, 4);
        assert_eq!(edit.y, 70);
        assert_eq!(edit.z, -3);
        // Une seconde passe ne crée pas de doublon.
        app.spawn_java_entities(&[]);
        let (edits2, _) = app.java_entity_edits();
        assert_eq!(
            edits2.iter().filter(|e| e.uuid == uuid).count(),
            1,
            "une seule édition par véhicule"
        );
    }

    /// Bateau-coffre importé : l'inventaire moteur (slots modifiés) est
    /// réécrit dans `Items`, les piles inchangées gardent leur `tag`.
    #[test]
    fn bateau_coffre_exporte_inventaire_moteur() {
        let mut app = test_app();
        let uuid = [31, 0, 0, 0];
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chest_boat".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(1.5, 64.0, 2.5)),
            ("Type".to_string(), Tag::String("spruce".into())),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(0)),
                        (
                            "id".to_string(),
                            Tag::String("minecraft:diamond_sword".into()),
                        ),
                        ("Count".to_string(), Tag::Byte(1)),
                        (
                            "tag".to_string(),
                            Tag::Compound(vec![
                                ("Damage".to_string(), Tag::Int(6)),
                                (
                                    "Enchantments".to_string(),
                                    Tag::List {
                                        elem_type: 10,
                                        items: vec![Tag::Compound(vec![
                                            (
                                                "id".to_string(),
                                                Tag::String("minecraft:sharpness".into()),
                                            ),
                                            ("lvl".to_string(), Tag::Short(2)),
                                        ])],
                                    },
                                ),
                            ]),
                        ),
                    ])],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity bateau");
        app.spawn_java_entities(&[entity]);
        assert_eq!(app.worlds.boats.len(), 1, "bateau instancié");
        assert_eq!(
            app.worlds.boats[0].kind,
            crate::world::vehicle::BoatKind::Spruce
        );
        // Le joueur remplit un autre slot et déplace le bateau.
        app.worlds.boats[0].inventory[5] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("emerald").unwrap() as u16,
            4,
        );
        app.worlds.boats[0].position.x += 2.0;
        let (edits, removals) = app.java_entity_edits();
        assert!(!removals.iter().any(|r| r.uuid == uuid));
        let edit = edits
            .iter()
            .find(|e| e.uuid == uuid)
            .expect("bateau réexporté");
        assert_eq!(edit.nbt.get("Type").and_then(Tag::as_str), Some("spruce"));
        let pos = edit.nbt.get("Pos").and_then(Tag::as_list).unwrap();
        assert_eq!(pos[0], Tag::Double(3.5));
        let items = edit.nbt.get("Items").and_then(Tag::as_list).unwrap();
        assert_eq!(items.len(), 2);
        let sword = items
            .iter()
            .find(|item| item.get("Slot") == Some(&Tag::Byte(0)))
            .expect("pile d'origine");
        assert_eq!(
            sword
                .get("tag")
                .and_then(|t| t.get("Enchantments"))
                .and_then(Tag::as_list)
                .map(<[Tag]>::len),
            Some(1),
            "enchantements conservés"
        );
        assert_eq!(
            sword.get("tag").and_then(|t| t.get("Damage")),
            Some(&Tag::Int(6))
        );
        let emerald = items
            .iter()
            .find(|item| item.get("Slot") == Some(&Tag::Byte(5)))
            .expect("pile ajoutée");
        assert_eq!(
            emerald.get("id").and_then(Tag::as_str),
            Some("minecraft:emerald")
        );
        assert_eq!(emerald.get("Count"), Some(&Tag::Byte(4)));
    }

    /// Wagonnet de stockage importé : l'inventaire moteur est exporté et
    /// l'entité n'est pas retirée.
    #[test]
    fn wagonnet_conteneur_exporte_inventaire_moteur() {
        let mut app = test_app();
        let uuid = [32, 0, 0, 0];
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:hopper_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(0.5, 64.0, 0.5)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(1)),
                        ("id".to_string(), Tag::String("minecraft:coal".into())),
                        ("Count".to_string(), Tag::Byte(9)),
                    ])],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity wagonnet");
        app.spawn_java_entities(&[entity]);
        assert_eq!(app.worlds.minecarts.len(), 1);
        app.worlds.minecarts[0].inventory[4] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("iron_ingot").unwrap() as u16,
            2,
        );
        let (edits, removals) = app.java_entity_edits();
        assert!(!removals.iter().any(|r| r.uuid == uuid));
        let edit = edits
            .iter()
            .find(|e| e.uuid == uuid)
            .expect("wagonnet réexporté");
        let items = edit.nbt.get("Items").and_then(Tag::as_list).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|item| {
            item.get("Slot") == Some(&Tag::Byte(1))
                && item.get("Count") == Some(&Tag::Byte(9))
        }));
        assert!(items.iter().any(|item| {
            item.get("Slot") == Some(&Tag::Byte(4))
                && item.get("id").and_then(Tag::as_str)
                    == Some("minecraft:iron_ingot")
        }));
    }

    /// Capteur sculk : un `listener` d'origine (non modélisé) est conservé tel
    /// quel ; un capteur neuf reçoit un compound valide (`selector.tick`).
    #[test]
    fn sculk_listener_preserve_ou_valide() {
        let listener = Tag::Compound(vec![
            (
                "selector".to_string(),
                Tag::Compound(vec![("tick".to_string(), Tag::Long(77))]),
            ),
            ("event_delay".to_string(), Tag::Int(3)),
        ]);
        let original = Tag::Compound(vec![("listener".to_string(), listener.clone())]);
        assert_eq!(sculk_listener(Some(&original), 0), listener);
        let fresh = sculk_listener(None, 5);
        assert_eq!(
            fresh
                .get("selector")
                .and_then(|s| s.get("tick")),
            Some(&Tag::Long(-1)),
            "selector requis par VibrationSystem.Data.CODEC"
        );
        assert_eq!(fresh.get("event_delay"), Some(&Tag::Int(5)));
    }

    /// Item Java enchanté : `ItemMeta` est restaurée à l'import, conservée
    /// (`Item.tag`, champs inconnus) et réécrite à l'export.
    #[test]
    fn item_java_meta_import_export() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let uuid = [40, 0, 0, 0];
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:item".to_string())),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(1.5, 70.0, 1.5)),
            (
                "Item".to_string(),
                Tag::Compound(vec![
                    (
                        "id".to_string(),
                        Tag::String("minecraft:diamond_sword".to_string()),
                    ),
                    ("Count".to_string(), Tag::Byte(1)),
                    (
                        "tag".to_string(),
                        Tag::Compound(vec![
                            (
                                "Enchantments".to_string(),
                                Tag::List {
                                    elem_type: 10,
                                    items: vec![Tag::Compound(vec![
                                        (
                                            "id".to_string(),
                                            Tag::String("minecraft:sharpness".to_string()),
                                        ),
                                        ("lvl".to_string(), Tag::Short(5)),
                                    ])],
                                },
                            ),
                            ("Damage".to_string(), Tag::Int(8)),
                            (
                                "ModUnknown".to_string(),
                                Tag::String("lore conservée".to_string()),
                            ),
                        ]),
                    ),
                ]),
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity item");
        app.spawn_java_entities(&[entity]);
        assert_eq!(app.items.len(), 1);
        let item = &app.items[0];
        let meta = item.meta.as_ref().expect("ItemMeta restaurée");
        assert_eq!(meta.level("sharpness"), 5);
        assert_eq!(meta.damage, 8);

        let (edits, removals) = app.java_entity_edits();
        assert!(!removals.iter().any(|r| r.uuid == uuid));
        let edit = edits.iter().find(|e| e.uuid == uuid).expect("édition item");
        let tag = edit
            .nbt
            .get("Item")
            .and_then(|item| item.get("tag"))
            .expect("Item.tag exporté");
        assert_eq!(tag.get("Damage").and_then(Tag::as_i32), Some(8));
        assert!(
            tag.get("Enchantments").is_some(),
            "enchantements exportés via ItemMeta"
        );
        assert_eq!(
            tag.get("ModUnknown").and_then(Tag::as_str),
            Some("lore conservée"),
            "champ inconnu préservé"
        );
        // Ré-import : mêmes métadonnées, pas de duplication.
        let again = crate::world::java::parse_entity(&edit.nbt).expect("ré-import");
        assert_eq!(again.item_meta.as_ref(), item.meta.as_ref());
        assert_eq!(app.items.len(), 1, "aucun doublon");
    }

    /// Un villageois natif d'un monde Java reçoit UUID + template
    /// `VillagerData`/`Xp`, et est exporté avec ses champs moteur.
    #[test]
    fn villageois_natif_java_template_villager_data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let mut save = crate::saves::WorldSave::default();
        save.format = crate::saves::WorldFormat::Java;
        save.dir = format!("__java_new_villager_{}", std::process::id());
        app.world_dir = Some(save.dir.clone());
        app.world_saves = vec![save];

        let mut rng = 77u32;
        let mob = crate::entity::villager::spawn_villager(
            crate::minecraft_data::Profession::Librarian,
            Some("taiga"),
            cgmath::Vector3::new(3.5, 70.0, 4.5),
            &mut rng,
        );
        app.mobs.push(mob);
        app.assign_java_uuids_to_new_mobs();
        let uuid = app.mobs[0].java_uuid.expect("UUID Java attribué");
        let raw = app.java_entity_raw.get(&uuid).expect("template NBT");
        let data = raw.get("VillagerData").expect("VillagerData");
        assert_eq!(
            data.get("type").and_then(Tag::as_str),
            Some("minecraft:taiga")
        );
        assert_eq!(
            data.get("profession").and_then(Tag::as_str),
            Some("minecraft:librarian")
        );
        assert_eq!(data.get("level").and_then(Tag::as_i32), Some(1));
        assert_eq!(raw.get("Xp").and_then(Tag::as_i32), Some(0));

        let (edits, _) = app.java_entity_edits();
        let edit = edits.iter().find(|e| e.uuid == uuid).expect("édition");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:villager")
        );
        assert!(edit.nbt.get("VillagerData").is_some());
    }

    /// Dans un monde Java, un mob créé côté moteur (`/summon`, reproduction,
    /// œufs) reçoit un UUID Java + un template NBT et est exporté ; dans un
    /// monde natif, il reste sans UUID (sinon il échapperait au déséspawn).
    #[test]
    fn nouveau_mob_java_recu_uuid_et_exporte() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        app.game_rules.set("doMobSpawning", 1);
        app.mob_spawn_cooldown = i32::MAX;
        app.worlds.difficulty = 2; // Normal : le zombie n'est pas purgé en Paix
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.0, 100.0, 0.0,
        )));
        // Monde Java **fictif** (entrée `world_saves` Java) : active
        // l'assignation sans dépendre du corpus.
        let mut save = crate::saves::WorldSave::default();
        save.format = crate::saves::WorldFormat::Java;
        save.dir = format!("__java_new_mob_{}", std::process::id());
        app.world_dir = Some(save.dir.clone());
        app.world_saves = vec![save];

        let mut rng = 5u32;
        app.mobs.push(crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Zombie,
            cgmath::Vector3::new(1.0, 100.0, 0.0),
            &mut rng,
        ));
        app.update_mobs();

        let uuid = app
            .mobs
            .iter()
            .find_map(|mob| mob.java_uuid)
            .expect("UUID Java attribué au nouveau mob");
        assert!(
            app.java_entity_raw.contains_key(&uuid),
            "template NBT (`new_mob_nbt`) inséré"
        );
        let (edits, _) = app.java_entity_edits();
        let edit = edits
            .iter()
            .find(|e| e.uuid == uuid)
            .expect("le nouveau mob est exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:zombie")
        );
        assert!(edit.nbt.get("ArmorItems").is_some(), "template complet");

        // Contre-épreuve : monde natif → pas d'UUID.
        let mut native = test_app();
        native.game_rules.set("doMobSpawning", 1);
        native.mob_spawn_cooldown = i32::MAX;
        native.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.0, 100.0, 0.0,
        )));
        native.world_dir = Some(format!("__native_new_mob_{}", std::process::id()));
        let mut rng = 7u32;
        native.mobs.push(crate::entity::mob::Mob::new(
            crate::entity::registry::MobKind::Zombie,
            cgmath::Vector3::new(1.0, 100.0, 0.0),
            &mut rng,
        ));
        native.update_mobs();
        assert!(
            native.mobs.iter().all(|mob| mob.java_uuid.is_none()),
            "monde natif : aucun UUID Java"
        );
    }

    /// Aller-retour joueur : `tag` Java → `ItemMeta` latéral → export NBT, en
    /// préservant les champs inconnus et les enchantements.
    #[test]
    fn joueur_meta_enchantements_aller_retour() {
        let mut player = player_synthetique();
        let mut inner = Tag::Compound(vec![
            (
                "Enchantments".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        (
                            "id".to_string(),
                            Tag::String("minecraft:silk_touch".to_string()),
                        ),
                        ("lvl".to_string(), Tag::Short(1)),
                    ])],
                },
            ),
            ("Damage".to_string(), Tag::Int(7)),
            ("CustomModelData".to_string(), Tag::Int(1234)),
        ]);
        inner.set(
            "display",
            Tag::Compound(vec![(
                "Name".to_string(),
                Tag::String("{\"text\":\"Soie\"}".to_string()),
            )]),
        );
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_pickaxe".to_string()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            ("Slot".to_string(), Tag::Byte(0)),
            ("tag".to_string(), inner),
        ]);
        player.inventory.push(JavaItemStack {
            slot: 0,
            id: "minecraft:diamond_pickaxe".to_string(),
            count: 1,
            damage: 7,
            raw,
        });
        let mut app = test_app();
        app.player = Some(crate::physics::PlayerPhysics::new(cgmath::Point3::new(
            0.0, 64.0, 0.0,
        )));
        app.java_player_source = Some(player.clone());
        app.apply_java_player(&player);

        let meta = app.inventory.meta(0).expect("métadonnées importées");
        assert_eq!(meta.level("silk_touch"), 1);
        assert_eq!(meta.damage, 7);
        assert_eq!(meta.custom_name.as_deref(), Some("Soie"));
        assert_eq!(app.inventory.slots[0].damage, 7, "durabilité miroir");

        // Modification moteur (enchantement ajouté) puis export.
        let mut meta = meta.clone();
        assert!(meta.add("unbreaking", 3));
        app.inventory.set_meta(0, Some(meta));

        let (_, Some(edit), _) = app.java_edits() else {
            panic!("édition joueur");
        };
        let item = edit
            .inventory
            .as_ref()
            .expect("inventaire exporté")
            .iter()
            .find(|i| i.slot == 0)
            .expect("slot 0");
        let raw = item.raw.as_ref().expect("NBT brut réutilisé");
        assert_eq!(
            raw.get("CustomModelData"),
            None,
            "CustomModelData est dans le `tag` imbriqué"
        );
        let tag = raw.get("tag").expect("tag imbriqué");
        assert_eq!(
            tag.get("CustomModelData"),
            Some(&Tag::Int(1234)),
            "champ inconnu préservé"
        );
        let enchants = tag
            .get("Enchantments")
            .and_then(Tag::as_list)
            .expect("enchantements exportés");
        assert_eq!(enchants.len(), 2, "silk_touch + unbreaking");
        assert_eq!(tag.get("Damage"), Some(&Tag::Int(7)));
        assert!(tag
            .get("display")
            .and_then(|d| d.get("Name"))
            .and_then(Tag::as_str)
            .is_some_and(|n| n.contains("Soie")));
    }

    /// Block entity : les `ItemMeta` latéraux réécrivent le `tag` des items
    /// exportés sans perdre les champs inconnus ni `LootTable`.
    #[test]
    fn items_block_entity_preservent_le_meta() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let pos = (5, 70, 6);
        let original_item = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".to_string()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            ("Slot".to_string(), Tag::Int(0)),
            (
                "tag".to_string(),
                Tag::Compound(vec![(
                    "UnknownTag".to_string(),
                    Tag::String("gardé".into()),
                )]),
            ),
        ]);
        let original = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:chest".to_string())),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![original_item],
                },
            ),
        ]);
        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        meta.damage = 9;
        let slots = vec![Some(meta); 27];
        crate::container::store_block_entity_meta(pos, slots);
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let stacks = [ItemStack {
            id: sword,
            count: 1,
            item: true,
            damage: 9,
        }];
        let out = items_nbt(&stacks, Some(&original), pos);
        let item = out
            .as_list()
            .and_then(|items| items.first())
            .expect("un item exporté");
        let tag = item.get("tag").expect("tag");
        assert_eq!(
            tag.get("UnknownTag").and_then(Tag::as_str),
            Some("gardé"),
            "champ inconnu préservé"
        );
        assert_eq!(tag.get("Damage"), Some(&Tag::Int(9)));
        assert!(tag
            .get("Enchantments")
            .and_then(Tag::as_list)
            .is_some_and(|l| !l.is_empty()));
        crate::container::clear_block_entity_meta(pos);
    }

    /// `SavedStack` (sauvegarde native) → `ItemMeta`/`Damage` réutilisés par
    /// l'export Java, puis import Java → `SavedStack` inline enrichi ; le
    /// verrou `Lock` suit le même aller-retour.
    #[test]
    fn saved_stack_meta_damage_et_lock_export_java_et_import() {
        use crate::saves::{SavedBlockEntity, SavedItemMeta, SavedStack};
        use crate::world::block_entity::{self, BlockEntity, ChestState};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();

        let app = test_app();
        let pos = (91, 96, 91);
        let sword = crate::minecraft_data::item_id_by_name("diamond_sword").unwrap() as u16;
        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        meta.custom_name = Some("Lame".into());
        meta.damage = 9;
        let base = Tag::Compound(vec![(
            "lore".to_string(),
            Tag::String("gardé".into()),
        )]);
        let saved = SavedBlockEntity {
            pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
            kind: "chest".into(),
            slots: vec![
                None,
                None,
                Some(SavedStack {
                    id: sword,
                    count: 1,
                    item: true,
                    damage: Some(9),
                    meta: Some(SavedItemMeta::from_meta_preserving(&meta, Some(&base))),
                }),
            ],
            data: HashMap::new(),
            metas: Vec::new(),
            extra: HashMap::new(),
        };
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        assert_eq!(block_entity::import_all(&[back]), 1);
        match block_entity::get(pos) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[2].id, sword);
                assert_eq!(c.slots[2].damage, 9);
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        let side = crate::container::block_entity_meta_at(pos).expect("meta latérale");
        let side_meta = side[2].as_ref().expect("meta slot 2");
        assert_eq!(side_meta.level("sharpness"), 5);
        assert_eq!(side_meta.custom_name.as_deref(), Some("Lame"));
        assert_eq!(side_meta.damage, 9);

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == pos)
            .expect("édition du coffre");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:chest")
        );
        let items = edit.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        let item = items
            .iter()
            .find(|i| i.get("Slot").and_then(Tag::as_i8) == Some(2))
            .expect("item slot 2");
        assert_eq!(
            item.get("id").and_then(Tag::as_str),
            Some("minecraft:diamond_sword")
        );
        let tag = item.get("tag").expect("tag imbriqué");
        assert_eq!(tag.get("Damage").and_then(Tag::as_i32), Some(9));
        assert_eq!(tag.get("lore").and_then(Tag::as_str), Some("gardé"));
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("Name"))
                .and_then(Tag::as_str),
            Some("{\"text\":\"Lame\"}")
        );
        assert!(tag
            .get("Enchantments")
            .and_then(Tag::as_list)
            .is_some_and(|l| !l.is_empty()));
        block_entity::forget(pos);

        // Import Java d'un coffre verrouillé avec une épée enchantée/renommée
        // endommagée : le runtime et la sauvegarde native conservent tout.
        let java_pos = (92, 100, 92);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chest".into()),
            ),
            ("x".to_string(), Tag::Int(java_pos.0)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(java_pos.2)),
            ("Lock".to_string(), Tag::String("code_java".into())),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(4)),
                        (
                            "id".to_string(),
                            Tag::String("minecraft:diamond_sword".into()),
                        ),
                        ("Count".to_string(), Tag::Byte(1)),
                        (
                            "tag".to_string(),
                            Tag::Compound(vec![
                                ("Damage".to_string(), Tag::Int(6)),
                                (
                                    "lore".to_string(),
                                    Tag::String("inconnu".into()),
                                ),
                                (
                                    "Enchantments".to_string(),
                                    Tag::List {
                                        elem_type: 10,
                                        items: vec![Tag::Compound(vec![
                                            (
                                                "id".to_string(),
                                                Tag::String("minecraft:sharpness".into()),
                                            ),
                                            ("lvl".to_string(), Tag::Short(3)),
                                        ])],
                                    },
                                ),
                            ]),
                        ),
                    ])],
                },
            ),
        ]);
        let parsed =
            crate::world::java_block_entities::parse_block_entity(&raw).expect("BE Java");
        let mut app2 = test_app();
        app2.java_block_entity_raw.insert(java_pos, raw.clone());
        app2.import_java_block_entities(&[parsed]);
        match block_entity::get(java_pos) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.slots[4].damage, 6);
            }
            other => panic!("coffre attendu, obtenu {other:?}"),
        }
        assert_eq!(
            block_entity::lock_code_at(java_pos).map(|l| l.key),
            Some("code_java".to_string())
        );
        let exported = block_entity::export_all();
        let saved = exported
            .iter()
            .find(|e| e.pos == [java_pos.0 as i64, java_pos.1 as i64, java_pos.2 as i64])
            .expect("sauvegarde native exportée");
        let slot = saved.slots[4].as_ref().expect("slot 4");
        assert_eq!(slot.damage, Some(6));
        let inline = slot.meta.as_ref().expect("SavedStack.meta inline");
        let inline_meta = inline.to_meta();
        assert_eq!(inline_meta.level("sharpness"), 3);
        assert_eq!(inline_meta.damage, 6);
        assert_eq!(
            inline
                .raw_tag()
                .and_then(|t| t.get("lore").and_then(Tag::as_str).map(str::to_string)),
            Some("inconnu".to_string())
        );
        assert_eq!(
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
            Some("code_java")
        );

        // Export Java : verrou + pile (Damage/Enchantments/champs inconnus)
        // conservés, puis mise à jour/effacement du verrou runtime.
        let (edits, removals) = app2.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == java_pos)
            .expect("édition Java");
        assert_eq!(
            edit.nbt.get("Lock").and_then(Tag::as_str),
            Some("code_java")
        );
        let items = edit.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        let item = items
            .iter()
            .find(|i| i.get("Slot").and_then(Tag::as_i8) == Some(4))
            .expect("item slot 4");
        let tag = item.get("tag").expect("tag");
        assert_eq!(tag.get("Damage").and_then(Tag::as_i32), Some(6));
        assert_eq!(tag.get("lore").and_then(Tag::as_str), Some("inconnu"));

        block_entity::store_lock_code(
            java_pos,
            block_entity::LockCode::new("nouveau"),
        );
        let (edits, _) = app2.java_block_entity_edits();
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == java_pos)
            .expect("édition Java après changement");
        assert_eq!(
            edit.nbt.get("Lock").and_then(Tag::as_str),
            Some("nouveau")
        );
        block_entity::clear_lock_code(java_pos);
        let (edits, _) = app2.java_block_entity_edits();
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == java_pos)
            .expect("édition Java sans verrou");
        assert!(edit.nbt.get("Lock").is_none());

        block_entity::forget(java_pos);
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
    }

    /// Panneau Java : couleur/glow importés depuis le NBT brut, puis exportés
    /// en conservant les champs inconnus du compound d'origine.
    #[test]
    fn sign_java_import_export_preserves_color_glow_and_tags() {
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:sign".into())),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(3)),
            ("z".to_string(), Tag::Int(4)),
            ("is_waxed".to_string(), Tag::Byte(1)),
            (
                "front_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":"Bonjour"}"#.into()); 4],
                        },
                    ),
                    ("color".to_string(), Tag::String("red".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(1)),
                ]),
            ),
            (
                "back_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":""}"#.into()); 4],
                        },
                    ),
                    ("color".to_string(), Tag::String("blue".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(0)),
                ]),
            ),
            ("UnknownSignTag".to_string(), Tag::String("gardé".into())),
        ]);
        let state = crate::world::block_entity::sign::from_anvil(&raw);
        assert_eq!(state.front_color, "red");
        assert!(state.front_glowing);
        assert_eq!(state.back_color, "blue");
        assert!(!state.back_glowing);
        assert_eq!(state.front[0], "Bonjour");

        let out = block_entity_nbt((2, 67, 4), &BlockEntity::Sign(state), Some(&raw))
            .expect("panneau exporté");
        assert_eq!(
            out.get("UnknownSignTag").and_then(Tag::as_str),
            Some("gardé"),
            "champ inconnu préservé à l'export"
        );
        assert_eq!(
            out.get("front_text")
                .and_then(|t| t.get("color"))
                .and_then(Tag::as_str),
            Some("red")
        );
        assert_eq!(
            out.get("front_text")
                .and_then(|t| t.get("has_glowing_text"))
                .and_then(Tag::as_i8),
            Some(1)
        );
    }

    /// Panneau suspendu Java (`minecraft:hanging_sign`) : import dans le
    /// registre (type `hanging_sign`), export NBT `HangingSignBlockEntity`
    /// identique aux clés de `SignBlockEntity`, champs inconnus et
    /// `front_text`/`back_text` non édités conservés.
    #[test]
    fn hanging_sign_java_import_export_and_untouched_preservation() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:hanging_sign".into())),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(3)),
            ("z".to_string(), Tag::Int(4)),
            ("is_waxed".to_string(), Tag::Byte(0)),
            (
                "front_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":"Suspendu"}"#.into()); 4],
                        },
                    ),
                    ("color".to_string(), Tag::String("red".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(1)),
                ]),
            ),
            (
                "back_text".to_string(),
                Tag::Compound(vec![
                    (
                        "messages".to_string(),
                        Tag::List {
                            elem_type: 8,
                            items: vec![Tag::String(r#"{"text":""}"#.into()); 4],
                        },
                    ),
                    ("color".to_string(), Tag::String("blue".into())),
                    ("has_glowing_text".to_string(), Tag::Byte(0)),
                ]),
            ),
            (
                "UnknownHangingTag".to_string(),
                Tag::String("gardé".into()),
            ),
        ]);
        // Résolution des types : `hanging_sign` n'est pas retiré à tort.
        assert_eq!(
            imported_be_kind("minecraft:hanging_sign"),
            Some(BlockEntityKind::HangingSign)
        );
        let ceiling = crate::minecraft_data::id_by_name("oak_hanging_sign").unwrap();
        let wall = crate::minecraft_data::id_by_name("oak_wall_hanging_sign").unwrap();
        let standing = crate::minecraft_data::id_by_name("oak_sign").unwrap();
        assert!(java_be_block_matches("minecraft:hanging_sign", ceiling));
        assert!(java_be_block_matches("minecraft:hanging_sign", wall));
        assert!(!java_be_block_matches("minecraft:hanging_sign", standing));

        let parsed = crate::world::java_block_entities::parse_block_entity(&raw).expect("BE Java");
        let mut app = test_app();
        app.import_java_block_entities(&[parsed]);
        let pos = (2, 67, 4);
        assert_eq!(
            block_entity::kind_at(pos),
            Some(BlockEntityKind::HangingSign),
            "panneau suspendu importé"
        );
        let state = match block_entity::get(pos) {
            Some(BlockEntity::Sign(s)) => s,
            other => panic!("panneau suspendu attendu, obtenu {other:?}"),
        };
        assert!(state.hanging);
        assert_eq!(state.front[0], "Suspendu");
        assert_eq!(state.front_color, "red");
        assert!(state.front_glowing);
        assert_eq!(state.back_color, "blue");

        // Export non édité : compound brut préservé à l'identique.
        let out = block_entity_nbt(pos, &BlockEntity::Sign(state.clone()), Some(&raw))
            .expect("panneau suspendu exporté");
        assert_eq!(out, raw, "NBT suspendu non édité conservé");

        // Édition du texte : messages réécrits, id/champs inconnus gardés.
        let mut edited = state;
        edited.set_line(true, 0, "Modifié");
        edited.set_waxed(true);
        let out = block_entity_nbt(pos, &BlockEntity::Sign(edited), Some(&raw)).unwrap();
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:hanging_sign")
        );
        assert_eq!(out.get("is_waxed").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            out.get("UnknownHangingTag").and_then(Tag::as_str),
            Some("gardé")
        );
        assert_eq!(
            out.get("front_text")
                .and_then(|t| t.get("messages"))
                .and_then(Tag::as_list)
                .and_then(|l| l.first())
                .and_then(Tag::as_str),
            Some(r#"{"text":"Modifié"}"#)
        );
        assert_eq!(
            out.get("front_text")
                .and_then(|t| t.get("color"))
                .and_then(Tag::as_str),
            Some("red")
        );
        block_entity::clear_registry();
    }

    /// Export d'une dimension custom : chunks et entités dans
    /// `dimensions/<ns>/<path>/region|entities`, jamais de worldgen, et
    /// `level.dat Spawn*` (Overworld) non réécrit.
    #[test]
    fn export_custom_dimension_region_entities_and_spawn_guard() {
        use std::sync::{Arc, Mutex};

        use crate::world::chunk::Chunk;
        use crate::world::dimension_key::DimensionKey;
        use crate::world::gen::dimension::Dimension;
        use mc_anvil::nbt::{Root, Tag};

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();

        let dir = tempfile::TempDir::new().expect("dossier source temporaire unique");
        let data = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("LevelName".to_string(), Tag::String("CustomExport".into())),
            ("SpawnX".to_string(), Tag::Int(0)),
            ("SpawnY".to_string(), Tag::Int(64)),
            ("SpawnZ".to_string(), Tag::Int(0)),
        ]);
        std::fs::write(
            dir.path().join("level.dat"),
            mc_anvil::nbt::write_gzip(&Root::new(Tag::Compound(vec![("Data".to_string(), data)])))
                .unwrap(),
        )
        .unwrap();
        let save = crate::saves::java_save_at(dir.path()).expect("monde Java");

        let key = DimensionKey::parse("test:custom").unwrap();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed_and_dimension_key_i64(42, key);
        world.dimension = Dimension::Overworld;
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let mut chunk = Chunk::new(32, 32);
        chunk.set_block(1, 0, 1, stone);
        world.chunks.insert((32, 32), Arc::new(Mutex::new(chunk)));
        // Chunk void chargé mais non édité : il ne doit pas créer de région.
        world
            .chunks
            .insert((64, 64), Arc::new(Mutex::new(Chunk::new(64, 64))));
        world.java_world = Some(Arc::new(JavaWorld::open(&dir).unwrap()));

        let mut app = test_app();
        app.world_saves = vec![save.clone()];
        app.world_dir = Some(save.dir.clone());
        app.world = Arc::new(Mutex::new(world));
        app.spawn_pos = cgmath::Point3::new(999.0, 100.0, -999.0);

        // Entité non simulée : réémise telle quelle dans la région custom.
        let uuid = [5, 6, 7, 8];
        app.java_entity_raw.insert(
            uuid,
            Tag::Compound(vec![
                ("id".to_string(), Tag::String("minecraft:boat".into())),
                ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
                (
                    "Pos".to_string(),
                    Tag::List {
                        elem_type: 6,
                        items: vec![Tag::Double(2.5), Tag::Double(70.0), Tag::Double(2.5)],
                    },
                ),
            ]),
        );

        // `export_java_world` exige une destination inexistante : le `TempDir`
        // porte le parent unique, la sortie est son sous-dossier `out`.
        let out_root = tempfile::TempDir::new().expect("dossier de sortie temporaire unique");
        let out = out_root.path().join("out");
        app.export_java_world(&out).expect("export custom");

        assert!(
            out.join("dimensions/test/custom/region/r.1.1.mca")
                .is_file(),
            "chunk généré écrit dans la région custom"
        );
        assert!(
            out.join("dimensions/test/custom/entities/r.0.0.mca")
                .is_file(),
            "entité écrite dans la région d'entités custom"
        );
        assert!(
            !out.join("dimensions/test/custom/region/r.2.2.mca").exists(),
            "un chunk void non édité n'est pas exporté"
        );
        assert!(
            !dir.path().join("dimensions").exists(),
            "la source custom n'est jamais modifiée"
        );

        let exported = JavaWorld::open(&out).expect("monde exporté");
        let chunk = exported
            .load_chunk_by_key(32, 32, key)
            .expect("chunk custom exporté");
        assert_eq!(
            crate::minecraft_data::block_name(chunk.get_block(1, 0, 1)),
            "stone"
        );
        assert!(
            exported
                .all_entities_by_key(key)
                .iter()
                .any(|entity| entity.get("id").and_then(Tag::as_str) == Some("minecraft:boat")),
            "bateau préservé dans la région custom"
        );

        let level =
            mc_anvil::nbt::read_gzip(&std::fs::read(out.join("level.dat")).unwrap()).unwrap();
        let level_data = level.tag.get("Data").unwrap();
        assert_eq!(level_data.get("SpawnX"), Some(&Tag::Int(0)));
        assert_eq!(level_data.get("SpawnY"), Some(&Tag::Int(64)));
        assert_eq!(level_data.get("SpawnZ"), Some(&Tag::Int(0)));
        // `dir` et `out_root` (TempDir) sont supprimés à la fin du scope.
    }

    /// Export Java : les ticks planifiés en attente du planificateur moteur
    /// sont écrits dans `block_ticks` / `fluid_ticks` du chunk (format
    /// `SavedTick`, Y monde et délai restant).
    #[test]
    fn export_java_ecrit_les_ticks_planifies_du_chunk() {
        use std::sync::{Arc, Mutex};

        use crate::world::chunk::Chunk;
        use crate::world::dimension_key::DimensionKey;
        use crate::world::gen::dimension::Dimension;
        use crate::world::tick::TickPriority;
        use mc_anvil::nbt::{Root, Tag};

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();

        let dir = tempfile::TempDir::new().expect("dossier source temporaire unique");
        let data = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("LevelName".to_string(), Tag::String("TicksExport".into())),
            ("SpawnX".to_string(), Tag::Int(0)),
            ("SpawnY".to_string(), Tag::Int(64)),
            ("SpawnZ".to_string(), Tag::Int(0)),
        ]);
        std::fs::write(
            dir.path().join("level.dat"),
            mc_anvil::nbt::write_gzip(&Root::new(Tag::Compound(vec![("Data".to_string(), data)])))
                .unwrap(),
        )
        .unwrap();
        let save = crate::saves::java_save_at(dir.path()).expect("monde Java");

        let key = DimensionKey::parse("test:ticks").unwrap();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed_and_dimension_key_i64(42, key);
        world.dimension = Dimension::Overworld;
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let mut chunk = Chunk::new(32, 32);
        chunk.set_block(1, 0, 1, stone);
        world.chunks.insert((32, 32), Arc::new(Mutex::new(chunk)));
        world.java_world = Some(Arc::new(JavaWorld::open(&dir).unwrap()));

        // Horloge à 3 : feu planifié dans 7 ticks (échéance 10), eau dans 0
        // (échéance 3, servie au prochain tick).
        world.ticks.advance();
        world.ticks.advance();
        world.ticks.advance();
        let fire = crate::world::block::fire::fire_block();
        assert!(world.schedule_block_tick(
            (32 * 16 + 1, 64 + 70, 32 * 16 + 1),
            fire,
            7,
            TickPriority::High,
        ));
        assert!(world.schedule_fluid_tick(
            (32 * 16 + 2, 64 + 65, 32 * 16 + 2),
            crate::world::fluid::FluidKind::Water,
            0,
        ));

        let mut app = test_app();
        app.world_saves = vec![save.clone()];
        app.world_dir = Some(save.dir.clone());
        app.world = Arc::new(Mutex::new(world));

        let out_root = tempfile::TempDir::new().expect("dossier de sortie temporaire unique");
        let out = out_root.path().join("out");
        app.export_java_world(&out).expect("export ticks");

        let exported = JavaWorld::open(&out).expect("monde exporté");
        let chunk = exported
            .load_chunk_by_key(32, 32, key)
            .expect("chunk exporté");
        let data = chunk.java_data().expect("données Java du chunk");
        assert_eq!(data.block_ticks.len(), 1, "un block_tick");
        assert_eq!(data.fluid_ticks.len(), 1, "un fluid_tick");
        let bt = &data.block_ticks[0];
        assert_eq!(
            bt.get("i").and_then(Tag::as_str),
            Some("minecraft:fire")
        );
        assert_eq!(bt.get("x").and_then(Tag::as_i32), Some(32 * 16 + 1));
        assert_eq!(bt.get("y").and_then(Tag::as_i32), Some(70), "Y monde");
        assert_eq!(bt.get("z").and_then(Tag::as_i32), Some(32 * 16 + 1));
        assert_eq!(bt.get("t").and_then(Tag::as_i32), Some(7));
        assert_eq!(bt.get("p").and_then(Tag::as_i32), Some(-1));
        let ft = &data.fluid_ticks[0];
        assert_eq!(
            ft.get("i").and_then(Tag::as_str),
            Some("minecraft:water")
        );
        assert_eq!(ft.get("x").and_then(Tag::as_i32), Some(32 * 16 + 2));
        assert_eq!(ft.get("y").and_then(Tag::as_i32), Some(65));
        assert_eq!(ft.get("z").and_then(Tag::as_i32), Some(32 * 16 + 2));
        assert_eq!(ft.get("t").and_then(Tag::as_i32), Some(0));
        assert_eq!(ft.get("p").and_then(Tag::as_i32), Some(0));
    }

    /// Exporte les POI du registre moteur (`World.pois`) vers `poi/`, en
    /// préservant les records/chunks existants de la source et en dérivant la
    /// profession d'un bloc de travail.
    #[test]
    fn export_java_pois_preserves_source_and_derives_job_site() {
        use std::sync::{Arc, Mutex};

        use crate::world::chunk::Chunk;
        use crate::world::gen::dimension::Dimension;
        use crate::world::gen::feature::Pos;
        use crate::world::poi::PoiType;
        use mc_anvil::nbt::{Root, Tag};

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();

        let dir = std::env::temp_dir().join(format!(
            "mc-java-poi-src-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let data = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("LevelName".to_string(), Tag::String("PoiExport".into())),
            ("SpawnX".to_string(), Tag::Int(0)),
            ("SpawnY".to_string(), Tag::Int(64)),
            ("SpawnZ".to_string(), Tag::Int(0)),
        ]);
        std::fs::write(
            dir.join("level.dat"),
            mc_anvil::nbt::write_gzip(&Root::new(Tag::Compound(vec![("Data".to_string(), data)])))
                .unwrap(),
        )
        .unwrap();
        // Deux records source : un lit et un POI inconnu, tous deux à préserver.
        let source_edits = vec![
            mc_anvil::poi::PoiRecordEdit {
                x: 2,
                y: 0,
                z: 2,
                kind: "minecraft:home".into(),
                free_tickets: 1,
                poi: "poi".into(),
            },
            mc_anvil::poi::PoiRecordEdit {
                x: 3,
                y: 0,
                z: 2,
                kind: "minecraft:cartographer".into(),
                free_tickets: 1,
                poi: "poi".into(),
            },
            mc_anvil::poi::PoiRecordEdit {
                x: 100,
                y: 0,
                z: 100,
                kind: "minecraft:librarian".into(),
                free_tickets: 1,
                poi: "poi".into(),
            },
        ];
        mc_anvil::poi::write_poi(&dir, &source_edits).unwrap();
        let source_before = mc_anvil::poi::read_poi(&dir, "poi").unwrap();

        let save = crate::saves::java_save_at(&dir).expect("monde Java");
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed_and_dimension_i64(
            save.seed,
            Dimension::Overworld,
        );
        // Un bloc de travail réel : composter → minecraft:farmer.
        let composter = crate::minecraft_data::id_by_name("composter").unwrap();
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block(9, 64, 9, composter);
        world.chunks.insert((0, 0), Arc::new(Mutex::new(chunk)));
        world
            .pois_mut()
            .add_default(Pos::new(1, 64, 1), PoiType::Home)
            .unwrap();
        world
            .pois_mut()
            .add_default(Pos::new(3, 64, 2), PoiType::JobSite)
            .unwrap();
        world
            .pois_mut()
            .add_default(Pos::new(5, 64, 5), PoiType::Meeting)
            .unwrap();
        world
            .pois_mut()
            .add_default(Pos::new(6, 64, 6), PoiType::Bed)
            .unwrap();
        world
            .pois_mut()
            .add_default(Pos::new(7, 64, 7), PoiType::Bell)
            .unwrap();
        world
            .pois_mut()
            .add_default(Pos::new(9, 64, 9), PoiType::JobSite)
            .unwrap();

        let mut app = test_app();
        app.world_saves = vec![save.clone()];
        app.world_dir = Some(save.dir.clone());
        app.world = Arc::new(Mutex::new(world));

        let out = std::env::temp_dir().join(format!(
            "mc-java-poi-out-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        app.export_java_world(&out).expect("export POI");

        let mut exported = mc_anvil::poi::read_poi(&out, "poi").unwrap();
        exported.sort_by_key(|r| r.pos());
        let find = |x: i32, y: i32, z: i32| {
            exported
                .iter()
                .find(|r| r.pos() == [x, y, z])
                .unwrap_or_else(|| panic!("POI ({x},{y},{z}) absent : {exported:?}"))
        };
        assert_eq!(find(1, 0, 1).kind, "minecraft:home");
        assert_eq!(
            find(3, 0, 2).kind,
            "minecraft:cartographer",
            "record source préservé"
        );
        assert_eq!(find(5, 0, 5).kind, "minecraft:meeting");
        assert_eq!(find(5, 0, 5).free_tickets, 32);
        assert_eq!(find(6, 0, 6).kind, "minecraft:home", "lit → home");
        assert_eq!(find(7, 0, 7).kind, "minecraft:meeting", "cloche → meeting");
        assert_eq!(
            find(9, 0, 9).kind,
            "minecraft:farmer",
            "profession dérivée du bloc"
        );
        assert_eq!(
            find(100, 0, 100).kind,
            "minecraft:librarian",
            "record hors registre préservé"
        );

        // La source n'a pas bougé.
        assert_eq!(mc_anvil::poi::read_poi(&dir, "poi").unwrap(), source_before);

        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&out).ok();
    }

    /// Une dimension custom exporte ses POI dans
    /// `dimensions/<ns>/<path>/poi` (jamais dans `poi/` racine).
    #[test]
    fn export_java_pois_custom_dimension_path() {
        use std::sync::{Arc, Mutex};

        use crate::world::dimension_key::DimensionKey;
        use crate::world::gen::dimension::Dimension;
        use crate::world::gen::feature::Pos;
        use crate::world::poi::PoiType;
        use mc_anvil::nbt::{Root, Tag};

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();

        let dir = std::env::temp_dir().join(format!(
            "mc-java-poi-custom-src-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let data = Tag::Compound(vec![
            ("DataVersion".to_string(), Tag::Int(3465)),
            ("LevelName".to_string(), Tag::String("PoiCustom".into())),
        ]);
        std::fs::write(
            dir.join("level.dat"),
            mc_anvil::nbt::write_gzip(&Root::new(Tag::Compound(vec![("Data".to_string(), data)])))
                .unwrap(),
        )
        .unwrap();
        let save = crate::saves::java_save_at(&dir).expect("monde Java");

        let key = DimensionKey::parse("test:custom").unwrap();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = crate::world::world::World::with_seed_and_dimension_key_i64(42, key);
        world.dimension = Dimension::Overworld;
        world
            .pois_mut()
            .add_default(Pos::new(1, 64, 1), PoiType::Home)
            .unwrap();
        world.java_world = Some(Arc::new(JavaWorld::open(&dir).unwrap()));

        let mut app = test_app();
        app.world_saves = vec![save.clone()];
        app.world_dir = Some(save.dir.clone());
        app.world = Arc::new(Mutex::new(world));

        let out = std::env::temp_dir().join(format!(
            "mc-java-poi-custom-out-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        app.export_java_world(&out).expect("export POI custom");
        let records = mc_anvil::poi::read_poi(&out, "dimensions/test/custom/poi").unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].pos(), [1, 0, 1]);
        assert_eq!(records[0].kind, "minecraft:home");
        assert!(
            !out.join("poi").exists(),
            "les POI custom ne vont jamais dans poi/ racine"
        );
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&out).ok();
    }

    /// Bureau de lecture Java (`minecraft:lectern`) : import du livre
    /// (`Book` + `Page`, métadonnées pages/titre/auteur) et réexport Anvil.
    #[test]
    fn java_lectern_import_et_export_du_livre() {
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut app = test_app();
        let mut book_tag = Tag::Compound(Vec::new());
        book_tag.set(
            "pages",
            Tag::List {
                elem_type: 8,
                items: vec![
                    Tag::String("{\"text\":\"Page une\"}".into()),
                    Tag::String("{\"text\":\"Page deux\"}".into()),
                ],
            },
        );
        book_tag.set("title", Tag::String("Journal".into()));
        book_tag.set("author", Tag::String("Alex".into()));
        let book = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:written_book".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            ("tag".to_string(), book_tag),
        ]);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:lectern".into())),
            ("x".to_string(), Tag::Int(12)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(12)),
            ("Book".to_string(), book),
            ("Page".to_string(), Tag::Int(1)),
        ]);
        let parsed =
            crate::world::java_block_entities::parse_block_entity(&raw).expect("BE Java");
        app.java_block_entity_raw = std::iter::once(((12, 70, 12), raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);

        match block_entity::get((12, 70, 12)) {
            Some(BlockEntity::Lectern(l)) => {
                assert_eq!(l.page, 1);
                assert_eq!(l.book.count, 1);
                assert_eq!(
                    crate::world::block_entity::lectern::stack_name(&l.book),
                    Some("written_book")
                );
                let meta = l.meta.expect("métadonnées du livre");
                assert_eq!(meta.book_title.as_deref(), Some("Journal"));
                assert_eq!(meta.book_author.as_deref(), Some("Alex"));
                assert_eq!(
                    meta.book_pages,
                    vec![
                        "{\"text\":\"Page une\"}".to_string(),
                        "{\"text\":\"Page deux\"}".to_string(),
                    ]
                );
            }
            other => panic!("lectern importé attendu, obtenu {other:?}"),
        }

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 12 && e.y == 6 && e.z == 12)
            .expect("bureau exporté");
        assert_eq!(edit.nbt.get("id").and_then(Tag::as_str), Some("minecraft:lectern"));
        assert_eq!(edit.nbt.get("Page").and_then(Tag::as_i32), Some(1));
        fn field<'a>(entries: &'a [(String, Tag)], key: &str) -> Option<&'a Tag> {
            entries
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
        }
        let book_out = edit.nbt.get("Book").and_then(Tag::as_compound).expect("Book");
        assert_eq!(
            field(book_out, "id").and_then(Tag::as_str),
            Some("minecraft:written_book")
        );
        let tag_out = field(book_out, "tag")
            .and_then(Tag::as_compound)
            .expect("tag");
        assert_eq!(
            field(tag_out, "title").and_then(Tag::as_str),
            Some("Journal")
        );
        assert_eq!(
            field(tag_out, "author").and_then(Tag::as_str),
            Some("Alex")
        );
        assert_eq!(
            field(tag_out, "pages")
                .and_then(Tag::as_list)
                .map(|l| l.len()),
            Some(2)
        );
        block_entity::clear_registry();
    }

    /// Crâne : import NBT Java (`minecraft:skull`, `SkullOwner`,
    /// `note_block_sound`), réexport fidèle avec conservation des champs
    /// inconnus et retrait de l'ancien `ExtraType` après migration.
    #[test]
    fn skull_java_import_export_owner_note_sound_et_champs_inconnus() {
        use crate::world::block_entity::BlockEntityKind;
        use mc_anvil::nbt::Tag;
        let mut app = test_app();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let owner = Tag::Compound(vec![
            ("Name".to_string(), Tag::String("Notch".into())),
            ("Id".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
        ]);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:skull".into())),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(36)), // y Java 36 → moteur 100
            ("z".to_string(), Tag::Int(2)),
            ("SkullOwner".to_string(), owner.clone()),
            (
                "note_block_sound".to_string(),
                Tag::String("minecraft:entity.piglin.ambient".into()),
            ),
            ("ExtraType".to_string(), Tag::String("Old".into())),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("block entity skull Java");
        assert_eq!(parsed.id, "minecraft:skull");
        match parsed.kind {
            crate::world::java_block_entities::JavaBeKind::Skull {
                ref owner,
                ref note_block_sound,
            } => {
                assert_eq!(owner.as_ref(), Some(&owner_tag(&raw)));
                assert_eq!(
                    note_block_sound.as_deref(),
                    Some("minecraft:entity.piglin.ambient")
                );
            }
            ref other => panic!("JavaBeKind::Skull attendu, obtenu {other:?}"),
        }
        let key = (2, 100, 2);
        app.java_block_entity_raw = std::iter::once((key, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);
        assert_eq!(
            block_entity::kind_at(key),
            Some(BlockEntityKind::Skull)
        );
        match block_entity::get(key) {
            Some(BlockEntity::Skull(state)) => {
                assert_eq!(state.owner_name(), Some("Notch"));
                assert_eq!(
                    state.note_block_sound.as_deref(),
                    Some("minecraft:entity.piglin.ambient")
                );
            }
            other => panic!("SkullState importé attendu, obtenu {other:?}"),
        }

        // Édition : nouveau propriétaire + nouveau son, export Anvil.
        let new_owner = Tag::Compound(vec![(
            "Name".to_string(),
            Tag::String("Alex".into()),
        )]);
        block_entity::store(
            key,
            BlockEntity::Skull(crate::world::block_entity::SkullState {
                owner: Some(new_owner.clone()),
                note_block_sound: Some("minecraft:block.note_block.harp".into()),
            }),
        );
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty(), "crâne encore présent : pas de retrait");
        let edit = edits
            .iter()
            .find(|e| e.x == 2 && e.y == 36 && e.z == 2)
            .expect("crâne exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:skull")
        );
        assert_eq!(edit.nbt.get("SkullOwner"), Some(&new_owner));
        assert_eq!(
            edit.nbt.get("note_block_sound").and_then(Tag::as_str),
            Some("minecraft:block.note_block.harp")
        );
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        assert!(edit.nbt.get("ExtraType").is_none(), "ExtraType migré retiré");

        fn owner_tag(raw: &Tag) -> Tag {
            raw.get("SkullOwner").cloned().expect("SkullOwner")
        }
        block_entity::clear_registry();
    }

    /// Table d'enchantement : import NBT Java (`CustomName`), export fidèle
    /// avec conservation des champs inconnus et sans animation cliente.
    #[test]
    fn enchanting_table_java_import_export_nom_et_champs_inconnus() {
        use crate::world::block_entity::BlockEntityKind;
        use mc_anvil::nbt::Tag;
        let mut app = test_app();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:enchanting_table".into()),
            ),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(2)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Table Java\"}".into()),
            ),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("block entity enchanting_table Java");
        assert_eq!(parsed.id, "minecraft:enchanting_table");
        match parsed.kind {
            crate::world::java_block_entities::JavaBeKind::EnchantingTable {
                ref custom_name,
            } => assert_eq!(custom_name.as_deref(), Some("Table Java")),
            ref other => {
                panic!("JavaBeKind::EnchantingTable attendu, obtenu {other:?}")
            }
        }
        let key = (2, 100, 2);
        app.java_block_entity_raw = std::iter::once((key, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);
        assert_eq!(
            block_entity::kind_at(key),
            Some(BlockEntityKind::EnchantingTable)
        );
        match block_entity::get(key) {
            Some(BlockEntity::EnchantingTable(state)) => {
                assert_eq!(state.custom_name.as_deref(), Some("Table Java"));
            }
            other => {
                panic!("EnchantingTableState importé attendu, obtenu {other:?}")
            }
        }

        // Nom édité + compteurs d'animation transitoires : seuls `CustomName`
        // et les champs inconnus sont réexportés.
        block_entity::store(
            key,
            BlockEntity::EnchantingTable(
                crate::world::block_entity::EnchantingTableState {
                    time: 12,
                    open: 0.5,
                    custom_name: Some("Table éditée".into()),
                    ..Default::default()
                },
            ),
        );
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 2 && e.y == 36 && e.z == 2)
            .expect("table d'enchantement exportée");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:enchanting_table")
        );
        let custom = edit
            .nbt
            .get("CustomName")
            .and_then(Tag::as_str)
            .expect("CustomName");
        assert_eq!(
            crate::minecraft_data::component_plain_text(custom),
            "Table éditée"
        );
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        assert!(edit.nbt.get("time").is_none());
        assert!(edit.nbt.get("open").is_none());
        block_entity::clear_registry();
    }

    /// Bloc de commande : import NBT Java (`minecraft:chain_command_block`,
    /// `Command`, `SuccessCount`, `CustomName`, `LastOutput`, compteurs,
    /// `powered`/`conditionMet`/`auto`), facing/conditional lus sur l'état de
    /// bloc ; export fidèle avec champs inconnus et retrait si le bloc a
    /// disparu.
    #[test]
    fn command_block_java_import_export_et_retrait() {
        use crate::world::command_block::{CommandBlockMode, DIRECTION_EAST};
        use mc_anvil::nbt::Tag;
        let mut app = test_app();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let pos = (2, 100, 2);
        {
            let mut world = app.world.lock().unwrap();
            world.get_or_create_chunk(0, 0);
            let chain = crate::minecraft_data::id_by_name("chain_command_block").unwrap();
            let state = crate::world::block::state_with(
                chain,
                &[("facing", "east"), ("conditional", "true")],
            )
            .unwrap();
            world.set_state_world(pos.0, pos.1, pos.2, state);
        }
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chain_command_block".into()),
            ),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(2)),
            ("Command".to_string(), Tag::String("say hi".into())),
            ("SuccessCount".to_string(), Tag::Int(3)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Boucle\"}".into()),
            ),
            ("TrackOutput".to_string(), Tag::Byte(1)),
            (
                "LastOutput".to_string(),
                Tag::String("{\"text\":\"ok\"}".into()),
            ),
            ("UpdateLastExecution".to_string(), Tag::Byte(1)),
            ("LastExecution".to_string(), Tag::Long(42)),
            ("powered".to_string(), Tag::Byte(1)),
            ("conditionMet".to_string(), Tag::Byte(1)),
            ("auto".to_string(), Tag::Byte(1)),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("block entity command_block Java");
        assert_eq!(parsed.id, "minecraft:chain_command_block");
        match parsed.kind {
            crate::world::java_block_entities::JavaBeKind::CommandBlock {
                ref command,
                success_count,
                ref custom_name,
                track_output,
                ref last_output,
                update_last_execution,
                last_execution,
                powered,
                condition_met,
                auto,
            } => {
                assert_eq!(command.as_deref(), Some("say hi"));
                assert_eq!(success_count, 3);
                assert_eq!(custom_name.as_deref(), Some("Boucle"));
                assert_eq!(track_output, Some(true));
                assert_eq!(last_output.as_deref(), Some("ok"));
                assert_eq!(update_last_execution, Some(true));
                assert_eq!(last_execution, 42);
                assert!(powered);
                assert_eq!(condition_met, Some(true));
                assert!(auto);
            }
            ref other => panic!("JavaBeKind::CommandBlock attendu, obtenu {other:?}"),
        }
        app.java_block_entity_raw =
            std::iter::once((pos, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);
        {
            let world = app.world.lock().unwrap();
            let data = world
                .command_blocks
                .get(&pos)
                .expect("bloc de commande importé");
            assert_eq!(data.mode, CommandBlockMode::Chain);
            assert_eq!(data.facing, DIRECTION_EAST);
            assert!(data.conditional);
            assert_eq!(data.command, "say hi");
            assert_eq!(data.success_count, 3);
            assert_eq!(data.custom_name.as_deref(), Some("Boucle"));
            assert!(data.track_output);
            assert_eq!(data.last_output.as_deref(), Some("ok"));
            assert!(data.update_last_execution);
            assert_eq!(data.last_execution, 42);
            assert!(data.powered);
            assert!(data.condition_met);
            assert!(data.auto);
        }

        // Export : édition `minecraft:chain_command_block` à y=36.
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 2 && e.y == 36 && e.z == 2)
            .expect("bloc de commande exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:chain_command_block")
        );
        assert_eq!(
            edit.nbt.get("Command").and_then(Tag::as_str),
            Some("say hi")
        );
        assert_eq!(
            edit.nbt.get("SuccessCount").and_then(Tag::as_i32),
            Some(3)
        );
        assert_eq!(
            edit.nbt.get("LastExecution"),
            Some(&Tag::Long(42))
        );
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );

        // Bloc disparu + entrée retirée du registre → retrait Java.
        {
            let mut world = app.world.lock().unwrap();
            world.set_block_world(pos.0, pos.1, pos.2, crate::world::chunk::BLOCK_AIR);
            world.command_blocks.unregister(&pos);
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(
            removals
                .iter()
                .any(|r| r.x == 2 && r.y == 36 && r.z == 2),
            "BE de bloc de commande disparue retirée"
        );
        assert!(
            !edits
                .iter()
                .any(|e| e.x == 2 && e.y == 36 && e.z == 2),
            "aucune édition pour le bloc de commande disparu"
        );
        block_entity::clear_registry();
    }

    /// Bloc jigsaw : import NBT Java (`name`, `target`, `pool`,
    /// `final_state`, `joint`), export fidèle avec conservation des champs
    /// inconnus.
    #[test]
    fn jigsaw_java_import_export_champs_et_inconnus() {
        use crate::world::block_entity::{BlockEntityKind, JigsawJoint};
        use mc_anvil::nbt::Tag;
        let mut app = test_app();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:jigsaw".into())),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(2)),
            (
                "name".to_string(),
                Tag::String("minecraft:village/plains/streets/corner_01".into()),
            ),
            (
                "target".to_string(),
                Tag::String("minecraft:village/plains/houses".into()),
            ),
            (
                "pool".to_string(),
                Tag::String("minecraft:village/plains/houses".into()),
            ),
            (
                "final_state".to_string(),
                Tag::String("minecraft:oak_planks".into()),
            ),
            ("joint".to_string(), Tag::String("aligned".into())),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("block entity jigsaw Java");
        assert_eq!(parsed.id, "minecraft:jigsaw");
        match parsed.kind {
            crate::world::java_block_entities::JavaBeKind::Jigsaw {
                ref name,
                ref target,
                ref pool,
                ref final_state,
                ref joint,
            } => {
                assert_eq!(
                    name.as_deref(),
                    Some("minecraft:village/plains/streets/corner_01")
                );
                assert_eq!(target.as_deref(), Some("minecraft:village/plains/houses"));
                assert_eq!(pool.as_deref(), Some("minecraft:village/plains/houses"));
                assert_eq!(final_state.as_deref(), Some("minecraft:oak_planks"));
                assert_eq!(joint.as_deref(), Some("aligned"));
            }
            ref other => panic!("JavaBeKind::Jigsaw attendu, obtenu {other:?}"),
        }
        let key = (2, 100, 2);
        app.java_block_entity_raw = std::iter::once((key, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);
        assert_eq!(block_entity::kind_at(key), Some(BlockEntityKind::Jigsaw));
        match block_entity::get(key) {
            Some(BlockEntity::Jigsaw(state)) => {
                assert_eq!(
                    state.name,
                    "minecraft:village/plains/streets/corner_01"
                );
                assert_eq!(state.target, "minecraft:village/plains/houses");
                assert_eq!(state.pool, "minecraft:village/plains/houses");
                assert_eq!(state.final_state, "minecraft:oak_planks");
                assert_eq!(state.joint, JigsawJoint::Aligned);
            }
            other => panic!("JigsawState importé attendu, obtenu {other:?}"),
        }

        // Édition des champs puis export Anvil.
        let mut edited = crate::world::block_entity::JigsawState::new();
        edited.name = "minecraft:village/plains/town_centers".into();
        edited.target = "minecraft:empty".into();
        edited.pool = "minecraft:village/plains/town_centers".into();
        edited.final_state = "minecraft:stone_bricks".into();
        block_entity::store(key, BlockEntity::Jigsaw(edited));
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 2 && e.y == 36 && e.z == 2)
            .expect("jigsaw exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:jigsaw")
        );
        assert_eq!(
            edit.nbt.get("name").and_then(Tag::as_str),
            Some("minecraft:village/plains/town_centers")
        );
        assert_eq!(
            edit.nbt.get("target").and_then(Tag::as_str),
            Some("minecraft:empty")
        );
        assert_eq!(
            edit.nbt.get("pool").and_then(Tag::as_str),
            Some("minecraft:village/plains/town_centers")
        );
        assert_eq!(
            edit.nbt.get("final_state").and_then(Tag::as_str),
            Some("minecraft:stone_bricks")
        );
        assert_eq!(
            edit.nbt.get("joint").and_then(Tag::as_str),
            Some("rollable")
        );
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        block_entity::clear_registry();
    }

    /// Juke-box : import NBT Java (`RecordItem`, `IsPlaying`, compteurs),
    /// métadonnées du disque dans la table latérale, puis export fidèle avec
    /// conservation des champs inconnus.
    #[test]
    fn jukebox_java_import_export_record_et_etat() {
        use crate::world::block_entity::{jukebox, BlockEntityKind};
        use mc_anvil::nbt::Tag;
        let mut app = test_app();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:jukebox".into())),
            ("x".to_string(), Tag::Int(2)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(2)),
            (
                "RecordItem".to_string(),
                Tag::Compound(vec![
                    (
                        "id".to_string(),
                        Tag::String("minecraft:music_disc_cat".into()),
                    ),
                    ("Count".to_string(), Tag::Byte(1)),
                    (
                        "tag".to_string(),
                        Tag::Compound(vec![(
                            "display".to_string(),
                            Tag::Compound(vec![(
                                "Name".to_string(),
                                Tag::String("{\"text\":\"Minou\"}".into()),
                            )]),
                        )]),
                    ),
                ]),
            ),
            ("IsPlaying".to_string(), Tag::Byte(1)),
            ("RecordStartTick".to_string(), Tag::Long(40)),
            ("TickCount".to_string(), Tag::Long(55)),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("block entity jukebox Java");
        assert_eq!(parsed.id, "minecraft:jukebox");
        match parsed.kind {
            crate::world::java_block_entities::JavaBeKind::Jukebox {
                record: Some(ref rec),
                is_playing,
                record_started_tick,
                tick_count,
            } => {
                assert_eq!(rec.id, "minecraft:music_disc_cat");
                assert!(is_playing);
                assert_eq!(record_started_tick, 40);
                assert_eq!(tick_count, 55);
            }
            ref other => panic!("JavaBeKind::Jukebox attendu, obtenu {other:?}"),
        }
        let key = (2, 100, 2);
        app.java_block_entity_raw = std::iter::once((key, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);
        assert_eq!(
            block_entity::kind_at(key),
            Some(BlockEntityKind::Jukebox)
        );
        match block_entity::get(key) {
            Some(BlockEntity::Jukebox(state)) => {
                assert_eq!(
                    state.item.id,
                    crate::minecraft_data::item_id_by_name("music_disc_cat")
                        .and_then(|id| u16::try_from(id).ok())
                        .unwrap()
                );
                assert!(state.is_record_playing());
                assert_eq!(state.record_started_tick, 40);
                assert_eq!(state.tick_count, 55);
                assert_eq!(
                    state.meta.as_ref().and_then(|m| m.custom_name.as_deref()),
                    Some("Minou")
                );
            }
            other => panic!("JukeboxState importé attendu, obtenu {other:?}"),
        }
        assert!(matches!(
            crate::container::block_entity_meta_at(key)
                .and_then(|v| v.into_iter().next().flatten()),
            Some(m) if m.custom_name.as_deref() == Some("Minou")
        ));

        // Fin de lecture + nouveau nom, export Anvil.
        let mut new_meta = crate::minecraft_data::ItemMeta::new();
        new_meta.custom_name = Some("Nouveau".into());
        let state = match block_entity::get(key) {
            Some(BlockEntity::Jukebox(mut s)) => {
                s.meta = Some(new_meta);
                s.is_playing = false;
                s.record_started_tick = 80;
                s.tick_count = 99;
                s.pending_effects.clear();
                s
            }
            other => panic!("juke-box attendu, obtenu {other:?}"),
        };
        block_entity::store(key, BlockEntity::Jukebox(state));
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 2 && e.y == 36 && e.z == 2)
            .expect("juke-box exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:jukebox")
        );
        assert_eq!(edit.nbt.get("IsPlaying").and_then(Tag::as_i8), Some(0));
        assert_eq!(
            edit.nbt.get("RecordStartTick").and_then(Tag::as_i64),
            Some(80)
        );
        assert_eq!(edit.nbt.get("TickCount").and_then(Tag::as_i64), Some(99));
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        let rec = edit.nbt.get("RecordItem").expect("RecordItem");
        assert_eq!(
            rec.get("id").and_then(Tag::as_str),
            Some("minecraft:music_disc_cat")
        );
        let name = rec
            .get("tag")
            .and_then(|t| t.get("display"))
            .and_then(|t| t.get("Name"))
            .and_then(Tag::as_str)
            .expect("display.Name");
        assert!(name.contains("Nouveau"));
        let _ = jukebox::is_jukebox_block(0);
        crate::container::clear_all_block_entity_meta();
        block_entity::clear_registry();
    }
    /// Feu de camp Java (`minecraft:campfire`) : import des 4 slots et des
    /// tableaux `CookingTimes`/`CookingTotalTimes`, export Anvil fidèle
    /// (`IntArray`, `Items`, champs inconnus conservés).
    #[test]
    fn campfire_java_import_export_fidele() {
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut app = test_app();
        let key = (10, 70, 12);
        let item = |slot: i8, id: &str, count: i8| {
            Tag::Compound(vec![
                ("Slot".to_string(), Tag::Byte(slot)),
                ("id".to_string(), Tag::String(id.to_string())),
                ("Count".to_string(), Tag::Byte(count)),
            ])
        };
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:campfire".into())),
            ("x".to_string(), Tag::Int(10)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(12)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![item(0, "minecraft:beef", 2)],
                },
            ),
            ("CookingTimes".to_string(), Tag::IntArray(vec![15, 0, 0, 0])),
            (
                "CookingTotalTimes".to_string(),
                Tag::IntArray(vec![600, 0, 0, 0]),
            ),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed =
            crate::world::java_block_entities::parse_block_entity(&raw).expect("campfire");
        app.java_block_entity_raw = std::iter::once((key, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);

        let beef = crate::minecraft_data::item_id_by_name("beef")
            .and_then(|id| u16::try_from(id).ok())
            .expect("beef");
        let mut state = match block_entity::get(key) {
            Some(BlockEntity::Campfire(state)) => {
                assert_eq!(state.slots[0].id, beef);
                assert_eq!(state.slots[0].count, 2);
                assert_eq!(state.cooking_progress, [15, 0, 0, 0]);
                assert_eq!(state.cooking_time, [600, 0, 0, 0]);
                state
            }
            other => panic!("feu de camp attendu, obtenu {other:?}"),
        };
        state.cooking_progress[0] = 120;
        state.slots[0].count = 5;
        block_entity::store(key, BlockEntity::Campfire(state));

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 10 && e.y == 6 && e.z == 12)
            .expect("feu de camp exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:campfire")
        );
        assert_eq!(
            edit.nbt.get("CookingTimes"),
            Some(&Tag::IntArray(vec![120, 0, 0, 0])),
            "CookingTimes en IntArray (putIntArray Vanilla)"
        );
        assert_eq!(
            edit.nbt.get("CookingTotalTimes"),
            Some(&Tag::IntArray(vec![600, 0, 0, 0]))
        );
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        let items = edit.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].get("Slot"), Some(&Tag::Byte(0)));
        assert_eq!(
            items[0].get("id").and_then(Tag::as_str),
            Some("minecraft:beef")
        );
        assert_eq!(items[0].get("Count"), Some(&Tag::Byte(5)));

        // Bloc remplacé : le feu de camp importé est retiré.
        {
            use crate::world::chunk::Chunk;
            let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
            let mut world = app.world.lock().unwrap();
            world.chunks.insert(
                (0, 0),
                std::sync::Arc::new(std::sync::Mutex::new(Chunk::new(0, 0))),
            );
            world.set_block_world(10, 70, 12, stone);
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.iter().any(|r| r.x == 10 && r.y == 6 && r.z == 12));
        assert!(!edits.iter().any(|e| e.x == 10 && e.y == 6 && e.z == 12));
        block_entity::clear_registry();
    }

    /// Alambic Java (`minecraft:brewing_stand`) : import des fioles via
    /// `Item.tag.Potion`, ingrédient, carburant, `BrewTime`/`Fuel` ; export
    /// `BrewingStandBlockEntity.saveAdditional` fidèle avec champs inconnus,
    /// tag d'item inconnu et retrait quand le bloc est remplacé.
    #[test]
    fn brewing_stand_java_import_export_fidele() {
        use crate::container::brewing::{
            state_at, store_state, BrewedPotion, PotionForm, PotionKind, PotionVariant,
        };
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let mut app = test_app();
        let key = (14, 70, 12);

        let potion_item = |slot: i8, id: &str, potion: &str, extra_unknown: bool| {
            let mut tag = Tag::Compound(vec![(
                "Potion".to_string(),
                Tag::String(format!("minecraft:{potion}")),
            )]);
            if extra_unknown {
                tag.set("CustomDrug", Tag::String("keep".into()));
            }
            Tag::Compound(vec![
                ("Slot".to_string(), Tag::Byte(slot)),
                ("id".to_string(), Tag::String(id.to_string())),
                ("Count".to_string(), Tag::Byte(1)),
                ("tag".to_string(), tag),
            ])
        };
        let simple_item = |slot: i8, id: &str, count: i8| {
            Tag::Compound(vec![
                ("Slot".to_string(), Tag::Byte(slot)),
                ("id".to_string(), Tag::String(id.to_string())),
                ("Count".to_string(), Tag::Byte(count)),
            ])
        };
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brewing_stand".into()),
            ),
            ("x".to_string(), Tag::Int(14)),
            ("y".to_string(), Tag::Int(6)),
            ("z".to_string(), Tag::Int(12)),
            ("BrewTime".to_string(), Tag::Short(321)),
            ("Fuel".to_string(), Tag::Byte(12)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        potion_item(0, "minecraft:potion", "strong_swiftness", true),
                        potion_item(1, "minecraft:splash_potion", "long_poison", false),
                        potion_item(2, "minecraft:lingering_potion", "water", false),
                        simple_item(3, "minecraft:nether_wart", 2),
                        simple_item(4, "minecraft:blaze_powder", 3),
                    ],
                },
            ),
            ("UnknownKeep".to_string(), Tag::String("ok".into())),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("brewing_stand");
        app.java_block_entity_raw = std::iter::once((key, raw.clone())).collect();
        app.import_java_block_entities(&[parsed]);

        let mut state = state_at(key).expect("état d'alambic importé");
        assert_eq!(state.brew_time, 321);
        assert_eq!(state.fuel_uses, 12);
        assert_eq!(
            state.bottle(0),
            Some(BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Strong,
                form: PotionForm::Drink,
            })
        );
        assert_eq!(
            state.bottle(1),
            Some(BrewedPotion {
                kind: PotionKind::Poison,
                variant: PotionVariant::Long,
                form: PotionForm::Splash,
            })
        );
        assert_eq!(
            state.bottle(2),
            Some(BrewedPotion {
                kind: PotionKind::Water,
                variant: PotionVariant::Normal,
                form: PotionForm::Lingering,
            })
        );
        assert_eq!(
            state.ingredient.count,
            2,
            "ingrédient nether_wart importé"
        );
        assert_eq!(state.fuel.count, 3, "carburant blaze_powder importé");

        // Modification moteur : progression, carburant, fiole 1 changée,
        // ingrédient consommé.
        state.brew_time = 77;
        state.fuel_uses = 3;
        state.ingredient.count = 1;
        state.set_bottle(
            1,
            Some(BrewedPotion {
                kind: PotionKind::Slowness,
                variant: PotionVariant::Strong,
                form: PotionForm::Splash,
            }),
        );
        store_state(key, state);

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit = edits
            .iter()
            .find(|e| e.x == 14 && e.y == 6 && e.z == 12)
            .expect("alambic exporté");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:brewing_stand")
        );
        assert_eq!(edit.nbt.get("BrewTime"), Some(&Tag::Short(77)));
        assert_eq!(edit.nbt.get("Fuel"), Some(&Tag::Byte(3)));
        assert_eq!(
            edit.nbt.get("UnknownKeep").and_then(Tag::as_str),
            Some("ok")
        );
        let items = edit.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        assert_eq!(items.len(), 5, "3 fioles + ingrédient + carburant");
        let by_slot = |slot: i8| {
            items
                .iter()
                .find(|item| item.get("Slot") == Some(&Tag::Byte(slot)))
                .unwrap_or_else(|| panic!("slot {slot} absent"))
        };
        let bottle0 = by_slot(0);
        assert_eq!(
            bottle0.get("id").and_then(Tag::as_str),
            Some("minecraft:potion")
        );
        assert_eq!(
            bottle0
                .get("tag")
                .and_then(|t| t.get("Potion"))
                .and_then(Tag::as_str),
            Some("minecraft:strong_swiftness")
        );
        assert_eq!(
            bottle0
                .get("tag")
                .and_then(|t| t.get("CustomDrug"))
                .and_then(Tag::as_str),
            Some("keep"),
            "champ d'item inconnu conservé pour la fiole inchangée"
        );
        let bottle1 = by_slot(1);
        assert_eq!(
            bottle1.get("id").and_then(Tag::as_str),
            Some("minecraft:splash_potion")
        );
        assert_eq!(
            bottle1
                .get("tag")
                .and_then(|t| t.get("Potion"))
                .and_then(Tag::as_str),
            Some("minecraft:strong_slowness")
        );
        assert_eq!(
            by_slot(2)
                .get("tag")
                .and_then(|t| t.get("Potion"))
                .and_then(Tag::as_str),
            Some("minecraft:water")
        );
        let ingredient = by_slot(3);
        assert_eq!(
            ingredient.get("id").and_then(Tag::as_str),
            Some("minecraft:nether_wart")
        );
        assert_eq!(ingredient.get("Count"), Some(&Tag::Byte(1)));
        let fuel = by_slot(4);
        assert_eq!(
            fuel.get("id").and_then(Tag::as_str),
            Some("minecraft:blaze_powder")
        );
        assert_eq!(fuel.get("Count"), Some(&Tag::Byte(3)));

        // Bloc remplacé : l'alambic importé est retiré, plus d'édition.
        {
            use crate::world::chunk::Chunk;
            let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
            let mut world = app.world.lock().unwrap();
            world.chunks.insert(
                (0, 0),
                std::sync::Arc::new(std::sync::Mutex::new(Chunk::new(0, 0))),
            );
            world.set_block_world(14, 70, 12, stone);
        }
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.iter().any(|r| r.x == 14 && r.y == 6 && r.z == 12));
        assert!(!edits.iter().any(|e| {
            e.x == 14
                && e.y == 6
                && e.z == 12
                && e.nbt.get("id").and_then(Tag::as_str) == Some("minecraft:brewing_stand")
        }));
        block_entity::clear_registry();
    }

    /// Alambic Java : une potion personnalisée garde ses
    /// `CustomPotionEffects`/`CustomPotionColor` à l'import puis à l'export,
    /// une bouteille de verre vide est reconnue dans les fioles, et les tags
    /// d'ingrédient/carburant sont préservés.
    #[test]
    fn brewing_stand_java_custom_potion_glass_bottle_round_trip() {
        use crate::container::brewing::{state_at, store_state};
        assert!(crate::minecraft_data::init());
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let mut app = test_app();
        let key = (11, 68, 9);
        block_entity::clear_item_meta(key);
        let effect = |id: i32, duration: i32, amplifier: i32| {
            Tag::Compound(vec![
                ("Id".to_string(), Tag::Int(id)),
                ("Amplifier".to_string(), Tag::Byte(amplifier as i8)),
                ("Duration".to_string(), Tag::Int(duration)),
                ("Ambient".to_string(), Tag::Byte(0)),
                ("ShowParticles".to_string(), Tag::Byte(1)),
                ("ShowIcon".to_string(), Tag::Byte(1)),
            ])
        };
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brewing_stand".into()),
            ),
            ("x".to_string(), Tag::Int(11)),
            ("y".to_string(), Tag::Int(4)),
            ("z".to_string(), Tag::Int(9)),
            ("BrewTime".to_string(), Tag::Short(12)),
            ("Fuel".to_string(), Tag::Byte(4)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(0)),
                            (
                                "id".to_string(),
                                Tag::String("minecraft:splash_potion".into()),
                            ),
                            ("Count".to_string(), Tag::Byte(1)),
                            (
                                "tag".to_string(),
                                Tag::Compound(vec![
                                    (
                                        "Potion".to_string(),
                                        Tag::String("minecraft:water".into()),
                                    ),
                                    (
                                        "CustomPotionEffects".to_string(),
                                        Tag::List {
                                            elem_type: 10,
                                            items: vec![effect(22, 240, 1)],
                                        },
                                    ),
                                    ("CustomPotionColor".to_string(), Tag::Int(0x33_44_55)),
                                    (
                                        "CustomDrug".to_string(),
                                        Tag::String("keep".into()),
                                    ),
                                ]),
                            ),
                        ]),
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(1)),
                            (
                                "id".to_string(),
                                Tag::String("minecraft:glass_bottle".into()),
                            ),
                            ("Count".to_string(), Tag::Byte(1)),
                        ]),
                        Tag::Compound(vec![
                            ("Slot".to_string(), Tag::Byte(3)),
                            (
                                "id".to_string(),
                                Tag::String("minecraft:nether_wart".into()),
                            ),
                            ("Count".to_string(), Tag::Byte(2)),
                            (
                                "tag".to_string(),
                                Tag::Compound(vec![(
                                    "CustomDrug".to_string(),
                                    Tag::String("ing".into()),
                                )]),
                            ),
                        ]),
                    ],
                },
            ),
        ]);
        let parsed = crate::world::java_block_entities::parse_block_entity(&raw)
            .expect("brewing_stand");
        app.java_block_entity_raw = std::iter::once((key, raw)).collect();
        app.import_java_block_entities(&[parsed]);

        let state = state_at(key).expect("état importé");
        assert_eq!(state.bottle(0).unwrap().form, PotionForm::Splash);
        assert!(state.glass_bottles[1]);
        assert_eq!(
            state.slot_stack(1),
            crate::container::brewing::glass_bottle_stack()
        );
        let extras = state.bottle_extras(0);
        assert_eq!(extras.custom_color, Some(0x33_44_55));
        assert_eq!(extras.custom_effects.len(), 1);
        assert_eq!(extras.custom_effects[0].effect_id, 22);
        assert_eq!(extras.custom_effects[0].amplifier, 1);
        assert_eq!(extras.custom_effects[0].duration, 240);
        store_state(key, state);

        let (edits, _) = app.java_block_entity_edits();
        let edit = edits
            .iter()
            .find(|e| e.x == 11 && e.y == 4 && e.z == 9)
            .expect("alambic exporté");
        let items = edit.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        let by_slot = |slot: i8| {
            items
                .iter()
                .find(|item| item.get("Slot") == Some(&Tag::Byte(slot)))
                .unwrap_or_else(|| panic!("slot {slot} absent"))
        };
        let bottle = by_slot(0);
        assert_eq!(
            bottle.get("id").and_then(Tag::as_str),
            Some("minecraft:splash_potion")
        );
        let tag = bottle.get("tag").expect("tag fiole");
        assert_eq!(
            tag.get("Potion").and_then(Tag::as_str),
            Some("minecraft:water")
        );
        assert_eq!(
            tag.get("CustomPotionColor").and_then(|t| match t {
                Tag::Int(v) => Some(*v),
                _ => None,
            }),
            Some(0x33_44_55)
        );
        let effects = tag
            .get("CustomPotionEffects")
            .and_then(Tag::as_list)
            .expect("CustomPotionEffects");
        assert_eq!(effects.len(), 1);
        assert_eq!(
            effects[0].get("Id").and_then(|t| match t {
                Tag::Int(v) => Some(*v),
                _ => None,
            }),
            Some(22)
        );
        assert_eq!(
            tag.get("CustomDrug").and_then(Tag::as_str),
            Some("keep")
        );
        assert_eq!(
            by_slot(1).get("id").and_then(Tag::as_str),
            Some("minecraft:glass_bottle")
        );
        assert_eq!(
            by_slot(3)
                .get("tag")
                .and_then(|t| t.get("CustomDrug"))
                .and_then(Tag::as_str),
            Some("ing")
        );
        block_entity::clear_registry();
        block_entity::clear_item_meta(key);
        crate::container::clear_all_block_entity_meta();
    }

    /// Entités runtime (bloc tombant, orbe, œil de l'Ender, fusée, crocs
    /// d'Évoker, nuage) : `spawn_java_runtime_entities` utilise les
    /// convertisseurs `world::java_entity`, `java_entity_edits` les réécrit via
    /// les helpers NBT en préservant les champs bruts non modélisés, et émet
    /// un retrait quand une entité disparaît.
    #[test]
    fn entites_runtime_import_export_et_preservation() {
        use mc_anvil::nbt::Tag;

        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        crate::entity::falling_block::clear_falling_blocks();
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::mob::projectile::clear_projectiles();
        crate::entity::boss::clear_area_effect_clouds();

        let mut app = test_app();
        app.world_dir = Some(format!(
            "__test_java_runtime_{}__",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let pos = |x: f64, y: f64, z: f64| {
            Tag::List {
                elem_type: 6,
                items: vec![Tag::Double(x), Tag::Double(y), Tag::Double(z)],
            }
        };
        let uuid = |a: i32| Tag::IntArray(vec![a, a + 1, a + 2, a + 3]);
        let stack = |id: &str| {
            Tag::Compound(vec![
                ("id".to_string(), Tag::String(id.to_string())),
                ("Count".to_string(), Tag::Byte(1)),
            ])
        };
        let raws = vec![
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:falling_block".into()),
                ),
                ("UUID".to_string(), uuid(51)),
                ("Pos".to_string(), pos(3.5, 6.5, -1.5)),
                (
                    "BlockState".to_string(),
                    Tag::Compound(vec![(
                        "Name".to_string(),
                        Tag::String("minecraft:sand".into()),
                    )]),
                ),
                ("Time".to_string(), Tag::Int(4)),
                (
                    "TileEntityData".to_string(),
                    Tag::Compound(vec![("Custom".to_string(), Tag::Int(9))]),
                ),
                ("KeepMe".to_string(), Tag::String("ok".into())),
            ]),
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:experience_orb".into()),
                ),
                ("UUID".to_string(), uuid(61)),
                ("Pos".to_string(), pos(1.5, 6.0, 2.5)),
                ("Value".to_string(), Tag::Short(7)),
                ("Age".to_string(), Tag::Short(12)),
                ("Count".to_string(), Tag::Int(1)),
                ("OrbKeep".to_string(), Tag::String("ok".into())),
            ]),
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:eye_of_ender".into()),
                ),
                ("UUID".to_string(), uuid(71)),
                ("Pos".to_string(), pos(4.5, 6.0, -3.0)),
                (
                    "Rotation".to_string(),
                    Tag::List {
                        elem_type: 5,
                        items: vec![Tag::Float(12.0), Tag::Float(-5.0)],
                    },
                ),
                (
                    "Motion".to_string(),
                    Tag::List {
                        elem_type: 6,
                        items: vec![
                            Tag::Double(0.1),
                            Tag::Double(0.2),
                            Tag::Double(0.3),
                        ],
                    },
                ),
                ("Item".to_string(), stack("minecraft:ender_eye")),
                ("KeepEye".to_string(), Tag::String("ok".into())),
            ]),
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:firework_rocket".into()),
                ),
                ("UUID".to_string(), uuid(81)),
                ("Pos".to_string(), pos(5.5, 7.0, 4.5)),
                ("Life".to_string(), Tag::Int(3)),
                ("LifeTime".to_string(), Tag::Int(50)),
                ("ShotAtAngle".to_string(), Tag::Byte(1)),
                (
                    "FireworksItem".to_string(),
                    Tag::Compound(vec![
                        (
                            "id".to_string(),
                            Tag::String("minecraft:firework_rocket".into()),
                        ),
                        ("Count".to_string(), Tag::Byte(1)),
                        (
                            "tag".to_string(),
                            Tag::Compound(vec![(
                                "Fireworks".to_string(),
                                Tag::Compound(vec![
                                    ("Flight".to_string(), Tag::Byte(1)),
                                    (
                                        "Explosions".to_string(),
                                        Tag::List {
                                            elem_type: 10,
                                            items: Vec::new(),
                                        },
                                    ),
                                ]),
                            )]),
                        ),
                    ]),
                ),
                ("Owner".to_string(), uuid(91)),
                ("KeepRocket".to_string(), Tag::String("ok".into())),
            ]),
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:evoker_fangs".into()),
                ),
                ("UUID".to_string(), uuid(101)),
                ("Pos".to_string(), pos(8.5, 6.0, 8.5)),
                (
                    "Rotation".to_string(),
                    Tag::List {
                        elem_type: 5,
                        items: vec![Tag::Float(90.0), Tag::Float(0.0)],
                    },
                ),
                ("Warmup".to_string(), Tag::Int(14)),
                ("Owner".to_string(), uuid(111)),
                ("KeepFangs".to_string(), Tag::String("ok".into())),
            ]),
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:area_effect_cloud".into()),
                ),
                ("UUID".to_string(), uuid(121)),
                ("Pos".to_string(), pos(2.5, 6.5, 2.5)),
                ("Age".to_string(), Tag::Int(40)),
                ("Duration".to_string(), Tag::Int(200)),
                ("WaitTime".to_string(), Tag::Int(10)),
                ("ReapplicationDelay".to_string(), Tag::Int(7)),
                ("Radius".to_string(), Tag::Float(3.0)),
                (
                    "Particle".to_string(),
                    Tag::String("minecraft:entity_effect".into()),
                ),
                (
                    "Potion".to_string(),
                    Tag::String("minecraft:strong_harming".into()),
                ),
                ("Owner".to_string(), uuid(131)),
                ("CloudKeep".to_string(), Tag::String("ok".into())),
            ]),
        ];
        let entities: Vec<_> = raws
            .iter()
            .map(|raw| crate::world::java::parse_entity(raw).expect("JavaEntity"))
            .collect();
        assert_eq!(app.spawn_java_runtime_entities(&entities), 6);
        assert_eq!(crate::entity::falling_block::falling_block_count(), 1);
        assert_eq!(crate::entity::xp_orb::xp_orb_count(), 1);
        assert_eq!(
            crate::entity::mob::projectile::projectile_count(),
            3,
            "œil, fusée et crocs"
        );
        assert_eq!(
            crate::entity::boss::with_area_effect_clouds(|c| c.len()),
            1
        );
        assert_eq!(app.java_entity_raw.len(), 6, "NBT brut conservé");

        let (edits, removals) = app.java_entity_edits();
        assert!(removals.is_empty());
        let edit_of = |uuid: [i32; 4]| {
            edits
                .iter()
                .find(|edit| edit.uuid == uuid)
                .unwrap_or_else(|| panic!("édition absente pour {uuid:?}"))
        };
        let falling = edit_of([51, 52, 53, 54]);
        assert_eq!(
            falling.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:falling_block")
        );
        assert_eq!(
            falling
                .nbt
                .get("TileEntityData")
                .and_then(|t| t.get("Custom"))
                .and_then(Tag::as_i32),
            Some(9)
        );
        assert_eq!(
            falling.nbt.get("KeepMe").and_then(Tag::as_str),
            Some("ok")
        );
        let orb = edit_of([61, 62, 63, 64]);
        assert_eq!(
            orb.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:experience_orb")
        );
        assert_eq!(orb.nbt.get("Value"), Some(&Tag::Short(7)));
        assert_eq!(orb.nbt.get("Age"), Some(&Tag::Short(12)));
        assert_eq!(
            orb.nbt.get("OrbKeep").and_then(Tag::as_str),
            Some("ok")
        );
        let eye = edit_of([71, 72, 73, 74]);
        assert_eq!(
            eye.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:eye_of_ender")
        );
        assert!(eye.nbt.get("Item").is_some());
        assert_eq!(
            eye.nbt.get("KeepEye").and_then(Tag::as_str),
            Some("ok")
        );
        let rocket = edit_of([81, 82, 83, 84]);
        assert_eq!(
            rocket.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:firework_rocket")
        );
        assert_eq!(rocket.nbt.get("Life"), Some(&Tag::Int(3)));
        assert_eq!(rocket.nbt.get("LifeTime"), Some(&Tag::Int(50)));
        assert_eq!(rocket.nbt.get("Owner"), Some(&Tag::IntArray(vec![91, 92, 93, 94])));
        assert_eq!(
            rocket.nbt.get("KeepRocket").and_then(Tag::as_str),
            Some("ok")
        );
        let fangs = edit_of([101, 102, 103, 104]);
        assert_eq!(fangs.nbt.get("Warmup"), Some(&Tag::Int(14)));
        assert_eq!(fangs.nbt.get("Owner"), Some(&Tag::IntArray(vec![111, 112, 113, 114])));
        assert_eq!(
            fangs.nbt.get("KeepFangs").and_then(Tag::as_str),
            Some("ok")
        );
        let cloud = edit_of([121, 122, 123, 124]);
        assert_eq!(cloud.nbt.get("Age"), Some(&Tag::Int(40)));
        assert_eq!(cloud.nbt.get("ReapplicationDelay"), Some(&Tag::Int(7)));
        assert_eq!(
            cloud.nbt.get("Potion").and_then(Tag::as_str),
            Some("minecraft:strong_harming")
        );
        assert_eq!(cloud.nbt.get("Owner"), Some(&Tag::IntArray(vec![131, 132, 133, 134])));
        assert_eq!(
            cloud.nbt.get("CloudKeep").and_then(Tag::as_str),
            Some("ok")
        );

        // Disparition d'un bloc tombant : retrait émis, pas de résurrection.
        crate::entity::falling_block::clear_falling_blocks();
        let (edits, removals) = app.java_entity_edits();
        assert!(removals.iter().any(|remove| remove.uuid == [51, 52, 53, 54]));
        assert!(!edits.iter().any(|edit| edit.uuid == [51, 52, 53, 54]));
        assert_eq!(edits.len(), 5);
        // Rafraîchit la carte brute comme après une sauvegarde en place.
        for remove in &removals {
            app.java_entity_raw.remove(&remove.uuid);
        }

        // Toutes les entités runtime disparues : cinq retraits, aucune édition.
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::mob::projectile::clear_projectiles();
        crate::entity::boss::clear_area_effect_clouds();
        let (edits, removals) = app.java_entity_edits();
        assert!(edits.is_empty());
        assert_eq!(removals.len(), 5);

        crate::entity::falling_block::clear_falling_blocks();
        crate::entity::xp_orb::clear_xp_orbs();
        crate::entity::mob::projectile::clear_projectiles();
        crate::entity::boss::clear_area_effect_clouds();
    }

    /// Block entities typées restantes : balise, conduit, capteurs/hurleur
    /// sculk, alambic/boîte de shulker avec `Lock`, distributeur à table de
    /// butin en attente ; les types sans état NBT propre (lit, détecteur de
    /// lumière, portail de l'End) et le comparateur sont importés dans le
    /// registre moteur ; les autres types restent en NBT brut sans retrait.
    #[test]
    fn block_entities_types_etendus_import_export() {
        use mc_anvil::nbt::Tag;

        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let raw = |id: &str, x: i32, extra: Vec<(String, Tag)>| {
            let mut entries = vec![
                ("id".to_string(), Tag::String(format!("minecraft:{id}"))),
                ("x".to_string(), Tag::Int(x)),
                ("y".to_string(), Tag::Int(6)),
                ("z".to_string(), Tag::Int(2)),
            ];
            entries.extend(extra);
            Tag::Compound(entries)
        };
        let raws = vec![
            raw(
                "beacon",
                1,
                vec![
                    ("Levels".to_string(), Tag::Int(2)),
                    ("Primary".to_string(), Tag::Int(1)),
                    ("Secondary".to_string(), Tag::Int(99)),
                    (
                        "CustomName".to_string(),
                        Tag::String("{\"text\":\"Phare\"}".into()),
                    ),
                    ("Lock".to_string(), Tag::String("code".into())),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "conduit",
                2,
                vec![
                    ("Target".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "sculk_sensor",
                3,
                vec![
                    ("last_vibration_frequency".to_string(), Tag::Int(9)),
                    (
                        "listener".to_string(),
                        Tag::Compound(vec![("RawListener".to_string(), Tag::Int(5))]),
                    ),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "sculk_shrieker",
                4,
                vec![
                    ("warning_level".to_string(), Tag::Int(2)),
                    (
                        "listener".to_string(),
                        Tag::Compound(vec![("RawListener".to_string(), Tag::Int(6))]),
                    ),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "dispenser",
                5,
                vec![
                    (
                        "LootTable".to_string(),
                        Tag::String("minecraft:chests/simple_dungeon".into()),
                    ),
                    ("LootTableSeed".to_string(), Tag::Long(42)),
                    (
                        "Items".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                ("Slot".to_string(), Tag::Byte(0)),
                                ("id".to_string(), Tag::String("minecraft:stone".into())),
                                ("Count".to_string(), Tag::Byte(3)),
                            ])],
                        },
                    ),
                    ("Lock".to_string(), Tag::String("disp".into())),
                    (
                        "CustomName".to_string(),
                        Tag::String("{\"text\":\"Distributeur\"}".into()),
                    ),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "shulker_box",
                6,
                vec![
                    (
                        "Items".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                ("Slot".to_string(), Tag::Byte(1)),
                                ("id".to_string(), Tag::String("minecraft:diamond".into())),
                                ("Count".to_string(), Tag::Byte(1)),
                            ])],
                        },
                    ),
                    (
                        "CustomName".to_string(),
                        Tag::String("{\"text\":\"Boîte\"}".into()),
                    ),
                    ("Lock".to_string(), Tag::String("s3cr3t".into())),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "comparator",
                7,
                vec![
                    ("OutputSignal".to_string(), Tag::Int(11)),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
            raw(
                "trapped_chest",
                8,
                vec![
                    (
                        "Items".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                ("Slot".to_string(), Tag::Byte(0)),
                                ("id".to_string(), Tag::String("minecraft:gold_ingot".into())),
                                ("Count".to_string(), Tag::Byte(2)),
                            ])],
                        },
                    ),
                    ("Keep".to_string(), Tag::String("ok".into())),
                ],
            ),
        ];
        let list: Vec<_> = raws
            .iter()
            .map(|tag| {
                let pos = (
                    tag.get("x").and_then(Tag::as_i32).unwrap(),
                    tag.get("y").and_then(Tag::as_i32).unwrap(),
                    tag.get("z").and_then(Tag::as_i32).unwrap(),
                );
                crate::world::java_block_entities::parse_block_entity(tag)
                    .unwrap_or_else(|| panic!("parse BE en {pos:?}"))
            })
            .collect();
        match &list[6].kind {
            crate::world::java_block_entities::JavaBeKind::Comparator { output_signal } => {
                assert_eq!(*output_signal, 11)
            }
            other => panic!("comparator typé attendu, obtenu {other:?}"),
        }
        match &list[7].kind {
            crate::world::java_block_entities::JavaBeKind::TrappedChest {
                items,
                custom_name,
                lock,
                ..
            } => {
                assert_eq!(items.len(), 1);
                assert!(custom_name.is_none());
                assert!(lock.is_none());
            }
            other => panic!("trapped_chest typé attendu, obtenu {other:?}"),
        }
        app.java_block_entity_raw = raws
            .iter()
            .enumerate()
            .map(|(i, tag)| {
                (
                    (
                        tag.get("x").and_then(Tag::as_i32).unwrap(),
                        70,
                        tag.get("z").and_then(Tag::as_i32).unwrap(),
                    ),
                    tag.clone(),
                )
            })
            .map(|(pos, tag)| (pos, tag))
            .collect();
        // Les positions sont uniques : la map ci-dessus garde chaque entrée.
        assert_eq!(app.java_block_entity_raw.len(), 8);
        app.import_java_block_entities(&list);

        match block_entity::get((1, 70, 2)) {
            Some(BlockEntity::Beacon(state)) => {
                assert_eq!(state.levels, 2);
                assert_eq!(state.primary, Some(1));
                assert_eq!(state.secondary, None, "effet secondaire invalide");
            }
            other => panic!("balise attendue, obtenu {other:?}"),
        }
        match block_entity::get((2, 70, 2)) {
            Some(BlockEntity::Conduit(state)) => {
                assert_eq!(state.destroy_target_uuid, Some([1, 2, 3, 4]))
            }
            other => panic!("conduit attendu, obtenu {other:?}"),
        }
        match block_entity::get((3, 70, 2)) {
            Some(BlockEntity::SculkSensor(state)) => assert_eq!(state.last_frequency, 9),
            other => panic!("capteur sculk attendu, obtenu {other:?}"),
        }
        match block_entity::get((4, 70, 2)) {
            Some(BlockEntity::SculkShrieker(state)) => {
                assert_eq!(state.warning_level, 2);
            }
            other => panic!("hurleur sculk attendu, obtenu {other:?}"),
        }
        match block_entity::get((5, 70, 2)) {
            Some(BlockEntity::Dispenser(state)) => {
                assert_eq!(
                    state.loot_table,
                    crate::minecraft_data::loot::index_of("chests/simple_dungeon")
                );
                assert!(
                    state.slots.iter().all(|s| s.is_empty()),
                    "LootTable prime sur Items (load Vanilla)"
                );
            }
            other => panic!("distributeur attendu, obtenu {other:?}"),
        }
        match block_entity::get((6, 70, 2)) {
            Some(BlockEntity::ShulkerBox(state)) => {
                assert_eq!(state.lock.key, "s3cr3t");
                assert_eq!(state.custom_name.as_deref(), Some("Boîte"));
                assert_eq!(state.slots[1].count, 1);
            }
            other => panic!("boîte de shulker attendue, obtenu {other:?}"),
        }
        match block_entity::get((7, 70, 2)) {
            Some(BlockEntity::Comparator(state)) => assert_eq!(state.output_signal, 11),
            other => panic!("comparateur attendu, obtenu {other:?}"),
        }
        // Coffre piégé : hérite de `ChestBlockEntity`, importé en `ChestState`.
        match block_entity::get((8, 70, 2)) {
            Some(BlockEntity::Chest(state)) => {
                assert_eq!(state.slots[0].count, 2);
            }
            other => panic!("coffre piégé attendu, obtenu {other:?}"),
        }

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty(), "les BE brutes sans état ne sont pas retirées");
        let edit_at = |x: i32| {
            edits
                .iter()
                .find(|edit| edit.x == x && edit.z == 2)
                .unwrap_or_else(|| panic!("édition absente x={x}"))
        };
        let beacon = edit_at(1);
        assert_eq!(beacon.nbt.get("Levels"), Some(&Tag::Int(2)));
        assert_eq!(beacon.nbt.get("Primary"), Some(&Tag::Int(1)));
        assert_eq!(
            beacon.nbt.get("Secondary"),
            Some(&Tag::Int(0)),
            "getIdFromNullable(null) = 0 (registre)"
        );
        assert_eq!(
            beacon.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Phare\"}")
        );
        assert_eq!(
            beacon.nbt.get("Lock").and_then(Tag::as_str),
            Some("code")
        );
        assert_eq!(beacon.nbt.get("Keep").and_then(Tag::as_str), Some("ok"));
        let conduit = edit_at(2);
        assert_eq!(
            conduit.nbt.get("Target"),
            Some(&Tag::IntArray(vec![1, 2, 3, 4]))
        );
        let sensor = edit_at(3);
        assert_eq!(
            sensor.nbt.get("last_vibration_frequency"),
            Some(&Tag::Int(9))
        );
        assert_eq!(
            sensor
                .nbt
                .get("listener")
                .and_then(|t| t.get("RawListener"))
                .and_then(Tag::as_i32),
            Some(5),
            "listener brut préservé"
        );
        assert_eq!(sensor.nbt.get("Keep").and_then(Tag::as_str), Some("ok"));
        let shrieker = edit_at(4);
        assert_eq!(shrieker.nbt.get("warning_level"), Some(&Tag::Int(2)));
        assert_eq!(
            shrieker
                .nbt
                .get("listener")
                .and_then(|t| t.get("RawListener"))
                .and_then(Tag::as_i32),
            Some(6)
        );
        let dispenser = edit_at(5);
        assert_eq!(
            dispenser.nbt.get("LootTable").and_then(Tag::as_str),
            Some("minecraft:chests/simple_dungeon")
        );
        assert_eq!(dispenser.nbt.get("LootTableSeed"), Some(&Tag::Long(42)));
        assert!(
            dispenser.nbt.get("Items").is_none(),
            "trySaveLootTable court-circuite Items"
        );
        assert_eq!(
            dispenser.nbt.get("Lock").and_then(Tag::as_str),
            Some("disp")
        );
        assert_eq!(
            dispenser.nbt.get("Keep").and_then(Tag::as_str),
            Some("ok")
        );
        let shulker = edit_at(6);
        assert_eq!(shulker.nbt.get("Lock").and_then(Tag::as_str), Some("s3cr3t"));
        assert_eq!(
            shulker.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Boîte\"}")
        );
        assert_eq!(
            shulker
                .nbt
                .get("Items")
                .and_then(Tag::as_list)
                .map(|items| items.len()),
            Some(1)
        );
        assert_eq!(shulker.nbt.get("Keep").and_then(Tag::as_str), Some("ok"));
        // Comparateur : `OutputSignal` réécrit depuis l'état moteur, champs
        // inconnus conservés.
        let comparator = edit_at(7);
        assert_eq!(
            comparator.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:comparator")
        );
        assert_eq!(comparator.nbt.get("OutputSignal"), Some(&Tag::Int(11)));
        assert_eq!(comparator.nbt.get("Keep").and_then(Tag::as_str), Some("ok"));
        let trapped = edit_at(8);
        assert_eq!(
            trapped.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:trapped_chest")
        );
        assert_eq!(trapped.nbt.get("Keep").and_then(Tag::as_str), Some("ok"));
        assert_eq!(
            trapped
                .nbt
                .get("Items")
                .and_then(Tag::as_list)
                .map(|items| items.len()),
            Some(1)
        );

        // Table tirée côté moteur : Items réécrits, LootTableSeed retiré ;
        // verrou levé : `Lock` disparaît.
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        block_entity::with_entity_mut((5, 70, 2), |be| {
            if let BlockEntity::Dispenser(state) = be {
                state.loot_table = None;
                state.slots[0] = crate::inventory::ItemStack::new(stone, 5);
            }
        });
        block_entity::with_entity_mut((6, 70, 2), |be| {
            if let BlockEntity::ShulkerBox(state) = be {
                state.lock = crate::world::block_entity::shulker_box::LockCode::no_lock();
            }
        });
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let dispenser = edits
            .iter()
            .find(|edit| edit.x == 5 && edit.z == 2)
            .expect("distributeur réécrit");
        assert!(dispenser.nbt.get("LootTable").is_none());
        assert!(dispenser.nbt.get("LootTableSeed").is_none());
        let items = dispenser.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].get("id").and_then(Tag::as_str), Some("minecraft:stone"));
        assert_eq!(items[0].get("Count"), Some(&Tag::Byte(5)));
        assert_eq!(
            dispenser.nbt.get("Lock").and_then(Tag::as_str),
            Some("disp")
        );
        let shulker = edits
            .iter()
            .find(|edit| edit.x == 6 && edit.z == 2)
            .expect("shulker réécrite");
        assert!(shulker.nbt.get("Lock").is_none(), "NO_LOCK n'écrit pas Lock");
        assert_eq!(
            shulker.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Boîte\"}")
        );

        crate::container::clear_all_block_entity_meta();
        block_entity::clear_registry();
    }

    /// Coffre piégé (`TrappedChestBlockEntity extends ChestBlockEntity`) :
    /// importé comme `ChestState` (inventaire + métadonnées latérales),
    /// exporté avec l'id `minecraft:trapped_chest` et tous les champs bruts ;
    /// un coffre piégé posé côté moteur exporte aussi le bon id.
    #[test]
    fn trapped_chest_import_export_roundtrip() {
        use mc_anvil::nbt::Tag;

        let mut app = test_app();
        let _guard = crate::world::block_entity::test_lock();
        block_entity::clear_registry();
        crate::container::clear_all_block_entity_meta();
        let mut world = crate::world::world::World::new();
        world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(std::sync::Mutex::new(
                crate::world::chunk::Chunk::new(0, 0),
            )),
        );
        let trapped_block = crate::world::block_entity::chest::trapped_chest_block_id();
        world.set_block_world(4, 100, 4, trapped_block);
        app.world = std::sync::Arc::new(std::sync::Mutex::new(world));
        let engine_pos = (4, 100, 4);
        let sword = Tag::Compound(vec![
            ("Slot".to_string(), Tag::Byte(2)),
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    ("Damage".to_string(), Tag::Int(5)),
                    ("CustomModelData".to_string(), Tag::Int(11)),
                ]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:trapped_chest".into()),
            ),
            ("x".to_string(), Tag::Int(4)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(4)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![sword.clone()],
                },
            ),
            ("Lock".to_string(), Tag::String("code_piege".into())),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Piège\"}".into()),
            ),
            ("UnknownFuture".to_string(), Tag::String("gardé".into())),
        ]);
        app.java_block_entity_raw.insert(engine_pos, raw.clone());
        let parsed =
            crate::world::java_block_entities::parse_block_entity(&raw).expect("BE piégée");
        assert_eq!(
            parsed.lock_code().map(|lock| lock.key),
            Some("code_piege".to_string())
        );
        app.import_java_block_entities(&[parsed]);
        match block_entity::get(engine_pos) {
            Some(BlockEntity::Chest(state)) => {
                assert_eq!(state.slots[2].count, 1);
                assert_eq!(state.slots[2].damage, 5);
            }
            other => panic!("ChestState attendu, obtenu {other:?}"),
        }
        let metas = crate::container::block_entity_meta_at(engine_pos)
            .expect("métadonnées latérales");
        let meta = metas[2].as_ref().expect("ItemMeta slot 2");
        assert_eq!(meta.damage, 5);

        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty(), "aucun retrait");
        let edit = edits
            .iter()
            .find(|e| (e.x, e.y, e.z) == (4, 36, 4))
            .expect("édition du coffre piégé");
        assert_eq!(
            edit.nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:trapped_chest")
        );
        assert_eq!(
            edit.nbt.get("Lock").and_then(Tag::as_str),
            Some("code_piege")
        );
        assert_eq!(
            edit.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Piège\"}")
        );
        assert_eq!(
            edit.nbt.get("UnknownFuture").and_then(Tag::as_str),
            Some("gardé")
        );
        let items = edit.nbt.get("Items").and_then(Tag::as_list).expect("Items");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].get("Slot"), Some(&Tag::Byte(2)));
        assert_eq!(
            items[0].get("tag"),
            sword.get("tag"),
            "tag/Damage/champs inconnus de la pile préservés"
        );

        // Coffre piégé posé côté moteur (sans NBT d'origine) : id conservé.
        let fresh = block_entity_nbt_for(
            engine_pos,
            &BlockEntity::Chest(ChestState::single()),
            None,
            trapped_block,
        )
        .expect("NBT coffre piégé");
        assert_eq!(
            fresh.get("id").and_then(Tag::as_str),
            Some("minecraft:trapped_chest")
        );
        block_entity::forget(engine_pos);
        crate::container::clear_all_block_entity_meta();
    }


    /// `java_level_edit` exporte les barres de boss personnalisées dans
    /// `Data.CustomBossEvents` ; le UUID Java du joueur local est mappé pour
    /// ses destinataires, sans inventer d'UUID pour les pseudos inconnus.
    #[test]
    fn java_level_edit_exporte_les_custom_boss_events() {
        let mut app = App::new();
        app.audio = None;
        app.player_name = "Steve".into();
        let uuid = [10, 20, 30, 40];
        app.java_player_source = Some(crate::world::java_player::JavaPlayerState {
            uuid: Some(uuid),
            pos: cgmath::Point3::new(0.0, 64.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            health: 20.0,
            food: 20,
            selected_slot: 0,
            saturation: 5.0,
            exhaustion: 0.0,
            xp_level: 0,
            xp_progress: 0.0,
            xp_total: 0,
            inventory: Vec::new(),
            ender_items: Vec::new(),
            effects: Vec::new(),
            raw: Tag::Compound(Vec::new()),
        });
        {
            let mut world = app.world.lock().unwrap();
            assert!(world.custom_bossbars.create("demo:bar", "Monstre"));
            let bar = world.custom_bossbars.get_mut("demo:bar").unwrap();
            bar.set_value(5);
            bar.set_max(20);
            bar.add_player("Steve");
            bar.add_player("Alex");
        }
        let edit = app.java_level_edit();
        let tag = edit.custom_boss_events.as_ref().expect("CustomBossEvents");
        let entry = tag.get("demo:bar").expect("barre exportée");
        assert_eq!(entry.get("Max"), Some(&Tag::Int(20)));
        assert_eq!(entry.get("Value"), Some(&Tag::Int(5)));
        let players = entry.get("Players").and_then(Tag::as_list).unwrap();
        assert_eq!(players, &[Tag::IntArray(uuid.to_vec())], "Alex sans UUID ignoré");
        // Application au level.dat via `patch_level`.
        let mut root = Tag::Compound(vec![(
            "Data".to_string(),
            Tag::Compound(vec![("DataVersion".to_string(), Tag::Int(3465))]),
        )]);
        assert!(mc_anvil::level_edit::patch_level(&mut root, &edit));
        assert!(root
            .get("Data")
            .and_then(|d| d.get("CustomBossEvents"))
            .and_then(|t| t.get("demo:bar"))
            .is_some());
    }

    /// `BaseContainerBlockEntity.CustomName` : import Java d'un coffre et
    /// d'un alambic renommés, conservation en sauvegarde native et réécriture
    /// du composant JSON 1.20 à l'export.
    #[test]
    fn custom_name_conteneurs_java_import_export() {
        use crate::world::block_entity;
        use mc_anvil::nbt::Tag;

        let mut app = test_app();
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        let chest_pos = (93, 100, 93);
        let chest_raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:chest".into())),
            ("x".to_string(), Tag::Int(chest_pos.0)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(chest_pos.2)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Coffre du port\"}".into()),
            ),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![],
                },
            ),
        ]);
        let brew_pos = (94, 100, 93);
        let brew_raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:brewing_stand".into()),
            ),
            ("x".to_string(), Tag::Int(brew_pos.0)),
            ("y".to_string(), Tag::Int(36)),
            ("z".to_string(), Tag::Int(brew_pos.2)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Alambic du labo\"}".into()),
            ),
        ]);
        let parsed = vec![
            crate::world::java_block_entities::parse_block_entity(&chest_raw)
                .expect("coffre Java"),
            crate::world::java_block_entities::parse_block_entity(&brew_raw)
                .expect("alambic Java"),
        ];
        app.java_block_entity_raw.insert(chest_pos, chest_raw);
        app.java_block_entity_raw.insert(brew_pos, brew_raw);
        app.import_java_block_entities(&parsed);
        assert_eq!(
            block_entity::container_custom_name(chest_pos).as_deref(),
            Some("Coffre du port")
        );
        assert_eq!(
            block_entity::container_custom_name(brew_pos).as_deref(),
            Some("Alambic du labo")
        );
        // Sauvegarde native : `extra.custom_name`.
        let exported = block_entity::export_all();
        for (pos, name) in [(chest_pos, "Coffre du port"), (brew_pos, "Alambic du labo")] {
            let saved = exported
                .iter()
                .find(|e| e.pos == [pos.0 as i64, pos.1 as i64, pos.2 as i64])
                .expect("entrée exportée");
            assert_eq!(
                saved.extra.get("custom_name").and_then(|v| v.as_str()),
                Some(name)
            );
        }
        // Export Java : `CustomName` en composant JSON 1.20.
        let (edits, _) = app.java_block_entity_edits();
        let chest_edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == chest_pos)
            .expect("édition coffre");
        assert_eq!(
            chest_edit.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Coffre du port\"}")
        );
        let brew_edit = edits
            .iter()
            .find(|e| (e.x, e.y + 64, e.z) == brew_pos)
            .expect("édition alambic");
        assert_eq!(
            brew_edit.nbt.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Alambic du labo\"}")
        );
        block_entity::clear_registry();
    }

    /// Un livre enchanté exporté vers Java écrit `StoredEnchantments` (et non
    /// `Enchantments`), relu ensuite par `ItemMeta::from_nbt`.
    #[test]
    fn write_item_meta_livre_enchanté_stored_enchantments() {
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("sharpness", 3));
        let mut book = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:enchanted_book".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
        ]);
        write_item_meta(&mut book, &meta);
        let tag = book.get("tag").and_then(|t| t.as_compound()).expect("tag");
        assert!(tag.iter().any(|(k, _)| k == "StoredEnchantments"));
        assert!(!tag.iter().any(|(k, _)| k == "Enchantments"));
        let parsed = crate::minecraft_data::ItemMeta::from_nbt(book.get("tag").unwrap());
        assert_eq!(parsed.level("sharpness"), 3);

        // Un item ordinaire écrit `Enchantments`.
        let mut sword = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
        ]);
        write_item_meta(&mut sword, &meta);
        let tag = sword.get("tag").and_then(|t| t.as_compound()).expect("tag");
        assert!(tag.iter().any(|(k, _)| k == "Enchantments"));
        assert!(!tag.iter().any(|(k, _)| k == "StoredEnchantments"));
    }
    /// Import Java des block entities sans NBT propre (lit, détecteur de
    /// lumière du jour, portail de l'End) et du comparateur : ils entrent
    /// désormais dans le registre moteur au lieu d'être ignorés, puis
    /// reviennent à l'export avec leur `id`/coordonnées (`OutputSignal` pour
    /// le comparateur, couleur du lit relue sur le bloc).
    #[test]
    fn block_entities_lit_daylight_end_portal_et_comparateur_import() {
        use mc_anvil::nbt::Tag;
        let _guard = block_entity::test_lock();
        block_entity::clear_registry();
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut app = test_app();
        let raw = |id: &str, x: i32| {
            Tag::Compound(vec![
                ("id".to_string(), Tag::String(format!("minecraft:{id}"))),
                ("x".to_string(), Tag::Int(x)),
                ("y".to_string(), Tag::Int(6)),
                ("z".to_string(), Tag::Int(2)),
            ])
        };
        let raws = vec![
            raw("bed", 1),
            raw("daylight_detector", 2),
            raw("end_portal", 3),
            Tag::Compound(vec![
                ("id".to_string(), Tag::String("minecraft:comparator".into())),
                ("x".to_string(), Tag::Int(4)),
                ("y".to_string(), Tag::Int(6)),
                ("z".to_string(), Tag::Int(2)),
                ("OutputSignal".to_string(), Tag::Int(13)),
            ]),
        ];
        {
            let mut world = app.world.lock().unwrap();
            let _ = world.get_or_create_chunk(0, 0);
            for (x, name) in [
                (1, "red_bed"),
                (2, "daylight_detector"),
                (3, "end_portal"),
                (4, "comparator"),
            ] {
                let id = crate::minecraft_data::id_by_name(name).unwrap();
                let state = crate::world::block::default_state(id);
                world.set_state_world(x, 70, 2, state);
            }
        }
        let list: Vec<_> = raws
            .iter()
            .map(|tag| crate::world::java_block_entities::parse_block_entity(tag).unwrap())
            .collect();
        app.java_block_entity_raw = raws
            .iter()
            .map(|tag| {
                (
                    (
                        tag.get("x").and_then(Tag::as_i32).unwrap(),
                        70,
                        tag.get("z").and_then(Tag::as_i32).unwrap(),
                    ),
                    tag.clone(),
                )
            })
            .collect();
        app.import_java_block_entities(&list);

        match block_entity::get((1, 70, 2)) {
            Some(BlockEntity::Bed(state)) => assert_eq!(state.color, 14, "lit rouge"),
            other => panic!("lit attendu, obtenu {other:?}"),
        }
        assert!(matches!(
            block_entity::get((2, 70, 2)),
            Some(BlockEntity::DaylightDetector(_))
        ));
        assert!(matches!(
            block_entity::get((3, 70, 2)),
            Some(BlockEntity::EndPortal(_))
        ));
        match block_entity::get((4, 70, 2)) {
            Some(BlockEntity::Comparator(state)) => assert_eq!(state.output_signal, 13),
            other => panic!("comparateur attendu, obtenu {other:?}"),
        }
        // Export : le comparateur réécrit `OutputSignal`, les marqueurs gardent
        // leur `id` Java.
        let (edits, removals) = app.java_block_entity_edits();
        assert!(removals.is_empty());
        let edit_id = |x: i32| {
            edits
                .iter()
                .find(|e| e.x == x && e.z == 2)
                .and_then(|e| e.nbt.get("id"))
                .and_then(Tag::as_str)
                .map(str::to_string)
        };
        assert_eq!(edit_id(1).as_deref(), Some("minecraft:bed"));
        assert_eq!(edit_id(2).as_deref(), Some("minecraft:daylight_detector"));
        assert_eq!(edit_id(3).as_deref(), Some("minecraft:end_portal"));
        assert_eq!(edit_id(4).as_deref(), Some("minecraft:comparator"));
        let comp = edits.iter().find(|e| e.x == 4 && e.z == 2).unwrap();
        assert_eq!(comp.nbt.get("OutputSignal"), Some(&Tag::Int(13)));
        block_entity::clear_registry();
    }

}
