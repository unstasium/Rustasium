//! Conversion entité moteur ↔ NBT Java 1.20.1 (M3 v3).
//!
//! Helpers **purs** (aucune dépendance à `App`) qui réécrivent le NBT d'une
//! entité Java à partir de l'entité moteur, en préservant tout champ inconnu
//! du NBT d'origine. Prévu pour être câblé dans `src/app/java_import.rs`.
//!
//! Sources Java 1.20.1 (décompilées, `mcp_reborn/…`) :
//!   - `world/entity/Mob.java:359-431` (`addAdditionalSaveData`) : écrit
//!     `PersistenceRequired` (booléen = Byte), `ArmorItems` (liste de 4
//!     `CompoundTag`, vide si la case l'est), `HandItems` (liste de 2),
//!     `ArmorDropChances`/`HandDropChances` (listes de `FloatTag`) ;
//!   - `world/entity/LivingEntity.java:661` : `Health` = `putFloat` ;
//!   - `world/entity/Entity.java` : `Pos`/`Motion` (3 doubles), `Rotation`
//!     (2 floats, `[yaw, pitch]`), `OnGround` (booléen = Byte), `UUID`
//!     (`IntArray` de 4) ;
//!   - `world/entity/AgeableMob.java:99` : `Age` (`putInt`) ;
//!   - `world/entity/animal/Animal.java:86` : `InLove` (`putInt`) ;
//!   - `world/entity/monster/Slime.java:98` : `Size` (`putInt`, `getSize()-1`) ;
//!   - `world/entity/item/ItemEntity.java:276-291` (`addAdditionalSaveData`) :
//!     `Health`/`Age`/`PickupDelay` = `putShort`, `Item` = `ItemStack.save` ;
//!   - `world/entity/vehicle/Boat.java:725` (`Type`), `ChestBoat` /
//!     `AbstractMinecartContainer` (`ContainerEntity.addChestVehicleSaveData` →
//!     `Items`), `MinecartTNT` (`TNTFuse`) ;
//!   - `world/entity/player/Inventory.java:387-…` / `ItemStack.save` : `id`
//!     (String, `minecraft:`), `Count` (Byte), `tag` (Compound), `Damage`
//!     (`tag` → Int).
//!
//! Le moteur rend la rotation avec un décalage de −90° (`yaw - 90`), cf.
//! `src/app/java_import.rs` (`java_entity_edits`) et `src/app/mobs.rs`
//! (import : `mob.yaw = rot[0] + 90.0`).
//!
//! Note de compatibilité : le moteur lit/écrit `Age`, `InLove` et `PickupDelay`
//! en **Short** (cf. `app/mobs.rs` : `as_i16()`), alors que la Vanilla 1.20.1
//! les stocke en Int pour `Age`/`InLove` (`AgeableMob`/`Animal`). On conserve la
//! convention moteur existante pour que l'aller-retour import/export soit
//! cohérent ; `ItemEntity` stocke bien ces trois champs en Short côté Vanilla.
//!
//! Entités hors mobs : item ([`item_entity_nbt`]), bateaux/wagonnets
//! ([`boat_entity_nbt`], [`minecart_entity_nbt`]), cadre/tableau
//! ([`decoration_nbt`]), armor stand ([`armor_stand_nbt`]) et cristal de
//! l'End ([`end_crystal_nbt`]), bloc tombant, orbe d'expérience, œil de
//! l'Ender, fusée de feu d'artifice, crocs d'Évoker et nuage d'effet
//! ([`falling_block_nbt`], [`experience_orb_nbt`], [`eye_of_ender_nbt`],
//! [`firework_rocket_nbt`], [`evoker_fangs_nbt`], [`area_effect_cloud_nbt`]).
//! Les autres entités Vanilla 1.20.1 non simulées par le moteur
//! (`lightning_bolt`, `marker`, `interaction`, `display`, `tnt`, `leash_knot`,
//! `fishing_bobber`, flèches…) sont réémises **telles quelles** depuis le NBT
//! brut (`app::java_import`) ; les helpers ci-dessus sont appelés à l'export
//! runtime (`app::java_import::java_entity_edits`) et à l'import par
//! `App::spawn_java_runtime_entities`.
//! Écarts restants : `Passengers` reste brut (les IDs de passagers moteur ne
//! sont pas des UUID Java) ; `TileEntityData` et `DropItem` d'un
//! `falling_block`, l'`Owner` d'un projectile/nuage, `Potion`, `fixedColor`
//! (sans getter), `Age`/`ReapplicationDelay` bruts d'un `AreaEffectCloud`
//! (pas de setter runtime) et les champs inconnus de ses `Effects` sont
//! préservés depuis le NBT d'origine, sans être modélisés. `MinecartFurnace`
//! (`PushX`/`PushZ`/`Fuel`) est modélisé dans `world::vehicle::Minecart` et
//! relu/réécrit par [`minecart_from_java`]/[`minecart_entity_nbt`] ; les
//! inventaires `InventoryCarrier` (`AbstractVillager`/`Villager`, `Allay`)
//! sont relus et réécrits ; les véhicules portent `inventory_meta`/
//! `inventory_raw` par slot.

use mc_anvil::nbt::Tag;

use crate::entity::mob::{EquippedItem, EquippedItems, Mob, MooshroomVariant, PandaGene};
use crate::entity::registry::MobKind;
use crate::entity::ItemEntity;
use crate::minecraft_data::ItemMeta;
use crate::world::chunk::Face;
use crate::render::entity::variants::{
    AxolotlVariant, CatVariant, FoxVariant, HorseArmor, HorseColor, HorseMarking, LlamaColor,
    LlamaDecor, ParrotVariant, RabbitVariant, SheepColor, TropicalFishPattern, TropicalFishShape,
    TropicalFishVariant, VillagerLevel, VillagerProfession, VillagerType,
};

/// Yaw moteur → yaw Java (le moteur rend `yaw - 90`).
///
/// Le moteur mesure le yaw depuis +X (0 = +X, 90 = +Z) ; Java depuis +Z
/// (0 = sud/+Z). L'export retire donc l'offset (`app/java_import.rs`).
pub fn engine_yaw_to_java(yaw: f32) -> f32 {
    yaw - 90.0
}

/// Yaw Java → yaw moteur (réciproque de [`engine_yaw_to_java`]) ; l'import
/// ajoute +90 (`app/mobs.rs`).
pub fn java_yaw_to_engine(yaw: f32) -> f32 {
    yaw + 90.0
}

/// Construit un UUID v4 (`[i32; 4]`, ordre NBT `UUID`) depuis 4 `u32`.
///
/// Le 3e groupe formaté porte la version (`0100` dans `xxxx-xxxx-4xxx-…`), le
/// 4e la variante RFC 4122 (`10xx` dans `…-yxxx-…`). La disposition des `i32`
/// est celle de [`uuid_to_java_string`] / `app/java_import.rs` :
/// `[msb >> 32, msb, lsb >> 32, lsb]`.
pub fn uuid_from_parts(a: u32, b: u32, c: u32, d: u32) -> [i32; 4] {
    // `b` porte le 3e groupe : on force la version 4 (nibble bits 12-15).
    let b = (b & 0xFFFF_0FFF) | 0x0000_4000;
    // `c` porte le 4e groupe : on force la variante RFC 4122 (bits 30-31 = 10).
    let c = (c & 0x3FFF_FFFF) | 0x8000_0000;
    [a as i32, b as i32, c as i32, d as i32]
}

/// UUID Java « formaté » (`8-4-4-4-12`) depuis les 4 `i32` NBT (complément à
/// deux) — même disposition que `world/java_stats.rs::java_uuid_string`.
pub fn uuid_to_java_string(uuid: [i32; 4]) -> String {
    let [a, b, c, d] = uuid.map(|v| v as u32);
    format!(
        "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
        b >> 16,
        b & 0xffff,
        c >> 16,
        c & 0xffff,
    )
}

/// Nom moteur d'un item (sans namespace) : le bloc de rendu prime s'il existe
/// (`ItemEntity.block_id`), sinon l'id d'item réel (`ItemEntity.item_id`).
///
/// Même résolution que `app/java_import.rs::item_name` (préférence bloc) ; on
/// garde ce comportement pour que l'export existant reste identique.
fn engine_item_name(item_id: u16, block_id: u16) -> Option<String> {
    if block_id != 0 {
        let name = crate::minecraft_data::block_name(block_id);
        if !name.is_empty() && name != "?" {
            return Some(name.to_string());
        }
    }
    crate::minecraft_data::item_name_by_id(item_id as u32).map(str::to_string)
}

/// Id d'item Java complet (`minecraft:…`), ou `None` si le registre ne
/// connaît ni le bloc de rendu ni l'id d'item.
fn item_java_id(item_id: u16, block_id: u16) -> Option<String> {
    engine_item_name(item_id, block_id).map(|name| {
        if name.starts_with("minecraft:") {
            name
        } else {
            format!("minecraft:{name}")
        }
    })
}

/// Métadonnées d'une pile Java : `tag` du compound `ItemStack`
/// (`Enchantments`, `display.Name`, `Damage`, `Trim`, `RepairCost`, champs
/// inconnus). `None` si la pile n'en porte pas. Le NBT brut reste la source de
/// vérité : cette vue typée est portée par `ItemEntity.meta` et réécrite à
/// l'export Java.
pub fn item_meta_from_nbt(stack: &Tag) -> Option<ItemMeta> {
    let tag = stack.get("tag").unwrap_or(stack);
    let meta = ItemMeta::from_nbt(tag);
    (!meta.is_empty()).then_some(meta)
}

/// Écrit les métadonnées connues dans le `tag` d'un compound `ItemStack` en
/// préservant tous les champs inconnus (`ItemMeta::write_to_nbt`).
pub fn write_item_meta(stack: &mut Tag, meta: &ItemMeta) {
    let mut tag = match stack.get("tag") {
        Some(Tag::Compound(_)) => stack.get("tag").cloned().unwrap_or(Tag::End),
        _ => Tag::Compound(Vec::new()),
    };
    meta.write_to_nbt(&mut tag);
    if matches!(&tag, Tag::Compound(v) if v.is_empty()) {
        stack.remove("tag");
    } else {
        stack.set("tag", tag);
    }
}

/// `Damage` d'un compound `ItemStack` Java : `tag.Damage` (1.20.1) avec repli
/// sur le `Damage` de haut niveau écrit par certains outils/versions.
fn stack_damage_from_nbt(tag: &Tag) -> i32 {
    tag.get("tag")
        .and_then(|t| t.get("Damage"))
        .and_then(nbt_int)
        .or_else(|| tag.get("Damage").and_then(nbt_int))
        .unwrap_or(0)
        .max(0)
}

/// `ItemMeta` d'un compound `ItemStack` Java, avec le repli `Damage` de haut
/// niveau. `None` si aucune métadonnée connue (le compound brut reste source
/// de vérité pour les champs inconnus).
fn stack_meta_from_nbt(tag: &Tag) -> Option<ItemMeta> {
    let damage = stack_damage_from_nbt(tag);
    let mut meta = item_meta_from_nbt(tag);
    match meta.as_mut() {
        Some(meta) => {
            if meta.damage == 0 {
                meta.damage = damage;
            }
        }
        None if damage > 0 => {
            meta = Some(ItemMeta {
                damage,
                ..Default::default()
            });
        }
        None => {}
    }
    meta.filter(|meta| !meta.is_empty())
}

/// Construit un compound `ItemStack` Java en réutilisant `raw` (même id) pour
/// préserver `tag`/enchantements/nom/champs inconnus, puis réécrit `Count`,
/// `Damage` (dans `tag.Damage`, forme 1.20.1) et les champs connus de `meta`.
fn item_tag_with_meta(
    stack: &crate::inventory::ItemStack,
    item_id: u16,
    block_id: u16,
    raw: Option<&Tag>,
    meta: Option<&ItemMeta>,
) -> Tag {
    let mut compound = item_stack_nbt(item_id, block_id, stack.count as u32, raw);
    // La durabilité moteur (`ItemStack.damage`) et `ItemMeta.damage` sont
    // normalement alignées ; en cas de divergence, une valeur non nulle prime
    // (une réparation explicite remet les deux à 0).
    let desired_damage = meta
        .map(|meta| {
            if meta.damage != 0 {
                meta.damage
            } else {
                stack.damage as i32
            }
        })
        .unwrap_or(stack.damage as i32);
    // Pile inchangée : le compound brut (ordre des clés compris) est réémis
    // tel quel, comme `ItemStack.save` (enchantements, nom, `CustomModelData`,
    // champs inconnus).
    if let Some(raw) = raw.filter(|raw| {
        raw.as_compound().is_some()
            && raw.get("id").and_then(Tag::as_str)
                == compound.get("id").and_then(Tag::as_str)
    }) {
        let raw_damage = stack_damage_from_nbt(raw);
        let raw_meta = stack_meta_from_nbt(raw);
        let effective_meta = meta.map(|meta| {
            let mut meta = meta.clone();
            if meta.damage == 0 {
                meta.damage = desired_damage;
            }
            meta
        });
        if desired_damage == raw_damage
            && (effective_meta.is_none() || effective_meta == raw_meta)
        {
            return compound;
        }
    }
    if let Some(meta) = meta {
        let mut meta = meta.clone();
        meta.damage = desired_damage;
        if !meta.is_empty() {
            write_item_meta(&mut compound, &meta);
        } else {
            // Métadonnée explicitement vide : retire `Damage` connu sans
            // toucher aux champs inconnus du tag brut.
            let mut tag = match compound.get("tag") {
                Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
                _ => Tag::Compound(Vec::new()),
            };
            tag.remove("Damage");
            if matches!(&tag, Tag::Compound(v) if v.is_empty()) {
                compound.remove("tag");
            } else {
                compound.set("tag", tag);
            }
        }
    } else {
        let mut tag = match compound.get("tag") {
            Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
            _ => Tag::Compound(Vec::new()),
        };
        if desired_damage != 0 {
            tag.set("Damage", Tag::Int(desired_damage));
        } else {
            tag.remove("Damage");
        }
        if matches!(&tag, Tag::Compound(v) if v.is_empty()) {
            compound.remove("tag");
        } else {
            compound.set("tag", tag);
        }
    }
    compound
}

/// Lit une liste `Inventory` d'`InventoryCarrier` (`SimpleContainer.fromTag` :
/// `ItemStack.of` puis `addItem`, empilement des piles identiques et premiers
/// slots libres ; les items inconnus deviennent vides comme côté Vanilla).
fn read_inventory_list(raw: &Tag, size: usize) -> Option<Vec<crate::inventory::ItemStack>> {
    let items = raw.get("Inventory").and_then(Tag::as_list)?;
    let mut inventory = vec![crate::inventory::ItemStack::EMPTY; size];
    for item in items {
        let stack = crate::minecraft_data::item_stack_from_nbt(item);
        if stack.is_empty() {
            continue;
        }
        let max = stack.max_stack().max(1);
        let mut remaining = stack;
        for slot in inventory.iter_mut() {
            if remaining.is_empty() {
                break;
            }
            if !slot.is_empty() && slot.same_kind(remaining) && slot.count < max {
                let moved = (max - slot.count).min(remaining.count);
                slot.count += moved;
                remaining.count -= moved;
            }
        }
        for slot in inventory.iter_mut() {
            if remaining.is_empty() {
                break;
            }
            if slot.is_empty() {
                let moved = remaining.count.min(max);
                *slot = crate::inventory::ItemStack {
                    count: moved,
                    ..remaining
                };
                remaining.count -= moved;
            }
        }
    }
    Some(inventory)
}

/// Écrit une liste `Inventory` d'`InventoryCarrier` (`SimpleContainer.createTag` :
/// seulement les slots non vides, `ItemStack.save` sans `Slot`). Les compounds
/// d'origine sont réutilisés par identité d'item (même position prioritaire)
/// pour préserver enchantements, nom et clés inconnues.
fn write_inventory_list(
    nbt: &mut Tag,
    key: &str,
    inventory: &[crate::inventory::ItemStack],
) {
    let original: Vec<Tag> = nbt
        .get(key)
        .and_then(Tag::as_list)
        .map(|list| list.to_vec())
        .unwrap_or_default();
    let mut used = vec![false; original.len()];
    let mut items = Vec::new();
    let mut out_index = 0usize;
    for stack in inventory {
        if stack.is_empty() {
            continue;
        }
        let (item_id, block_id) = stack_ids(stack);
        let id = item_java_id(item_id, block_id);
        let mut chosen = None;
        if let Some(id) = &id {
            if original.get(out_index).is_some_and(|raw| {
                !used[out_index]
                    && raw.get("id").and_then(Tag::as_str) == Some(id.as_str())
            }) {
                chosen = Some(out_index);
            }
            if chosen.is_none() {
                chosen = original
                    .iter()
                    .enumerate()
                    .find(|(index, raw)| {
                        !used[*index]
                            && raw.get("id").and_then(Tag::as_str) == Some(id.as_str())
                    })
                    .map(|(index, _)| index);
            }
        }
        let raw = chosen.map(|index| {
            used[index] = true;
            &original[index]
        });
        let compound = item_tag_with_meta(stack, item_id, block_id, raw, None);
        if !matches!(&compound, Tag::Compound(v) if v.is_empty()) {
            items.push(compound);
        }
        out_index += 1;
    }
    // Entrées brutes d'un item inconnu du registre (mods, version future) :
    // le runtime ne peut pas les porter dans `ItemStack`, on les réémet tels
    // quels au lieu de les perdre silencieusement.
    for (index, raw) in original.iter().enumerate() {
        if used[index] {
            continue;
        }
        let known = raw
            .get("id")
            .and_then(Tag::as_str)
            .map(|id| id.strip_prefix("minecraft:").unwrap_or(id))
            .is_some_and(|id| crate::minecraft_data::item_id_u16(id).is_some());
        if !known {
            items.push(raw.clone());
        }
    }
    nbt.set(
        key,
        Tag::List {
            elem_type: 10,
            items,
        },
    );
}

/// Convertit un item moteur en compound `ItemStack` Java (`id`, `Count`, plus
/// `tag`/`Damage` si `raw` est fourni et de même id).
///
/// `raw` est le **compound `ItemStack` d'origine** (`raw["Item"]`), pas le NBT
/// de l'entité. S'il porte le même `id` que l'item moteur, il est conservé
/// tel quel (enchantements, `tag`, `Damage`, nom, lore…) et seul `Count` est
/// réécrit (`ItemStack.save`, `ItemStack.java:259-262`). Sinon on repart d'un
/// compound neuf `{id, Count}`. `Count` est borné à `0..=127` (Byte signé).
pub fn item_stack_nbt(item_id: u16, block_id: u16, count: u32, raw: Option<&Tag>) -> Tag {
    let count = count.min(127) as i8;
    let id = item_java_id(item_id, block_id);
    if let Some(raw) = raw {
        let same = match &id {
            Some(id) => raw.get("id").and_then(Tag::as_str) == Some(id.as_str()),
            // Identité moteur inconnue : on ne peut pas contredire le `raw`.
            None => raw.get("id").is_some(),
        };
        if same && raw.as_compound().is_some() {
            let mut stack = raw.clone();
            stack.set("Count", Tag::Byte(count));
            return stack;
        }
    }
    Tag::Compound(vec![
        (
            "id".to_string(),
            Tag::String(id.unwrap_or_else(|| "minecraft:air".to_string())),
        ),
        ("Count".to_string(), Tag::Byte(count)),
    ])
}

/// `Pos` (3 doubles, y monde = y moteur − 64).
fn pos_tag(x: f32, y: f32, z: f32) -> Tag {
    Tag::List {
        elem_type: 6,
        items: vec![
            Tag::Double(x as f64),
            Tag::Double((y - 64.0) as f64),
            Tag::Double(z as f64),
        ],
    }
}

/// `Motion` (3 doubles).
fn motion_tag(vx: f32, vy: f32, vz: f32) -> Tag {
    Tag::List {
        elem_type: 6,
        items: vec![
            Tag::Double(vx as f64),
            Tag::Double(vy as f64),
            Tag::Double(vz as f64),
        ],
    }
}

/// `Rotation` (2 floats : `[yaw Java, pitch]`).
fn rotation_tag(yaw_java: f32, pitch: f32) -> Tag {
    Tag::List {
        elem_type: 5,
        items: vec![Tag::Float(yaw_java), Tag::Float(pitch)],
    }
}

/// Base d'entité commune : clone le NBT d'origine (si compound) sinon un
/// compound vide, puis réécrit `id`, `UUID`, `Pos`, `Motion`, `OnGround`.
fn entity_base(raw: Option<&Tag>, id: &str, uuid: [i32; 4]) -> Tag {
    let mut nbt = raw
        .filter(|t| t.as_compound().is_some())
        .cloned()
        .unwrap_or_else(|| Tag::Compound(vec![]));
    nbt.set("id", Tag::String(id.to_string()));
    nbt.set("UUID", Tag::IntArray(uuid.to_vec()));
    nbt
}

/// NBT complet d'une entité item ; `raw` (NBT d'origine importé) est cloné puis
/// seuls `Pos`/`Motion`/`Age`/`PickupDelay`/`OnGround`/`Rotation`/`Item` sont
/// réécrits (`ItemEntity.java:276-291`). `Health` est réécrit depuis
/// `ItemEntity::health` (Short, défaut 5).
pub fn item_entity_nbt(raw: Option<&Tag>, uuid: [i32; 4], item: &ItemEntity) -> Tag {
    let mut nbt = entity_base(raw, "minecraft:item", uuid);
    nbt.set(
        "Pos",
        pos_tag(item.position.x, item.position.y, item.position.z),
    );
    nbt.set(
        "Motion",
        motion_tag(item.velocity.x, item.velocity.y, item.velocity.z),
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
    nbt.set("Rotation", rotation_tag(item.yaw, 0.0));
    // `ItemEntity.addAdditionalSaveData` : `Health` = putShort.
    nbt.set(
        "Health",
        Tag::Short(item.health.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    // `Entity.addAdditionalSaveData` : `Fire` = putShort seulement si > 0.
    if item.remaining_fire_ticks > 0 {
        nbt.set(
            "Fire",
            Tag::Short(item.remaining_fire_ticks.clamp(0, i16::MAX as i32) as i16),
        );
    } else {
        nbt.remove("Fire");
    }
    // `ItemEntity.addAdditionalSaveData` (`Thrower` = UUID de l'expéditeur).
    // Seuls les expéditeurs mobs portent un UUID Java ici ; un joueur local ou
    // un expéditeur sans UUID n'écrit pas `Thrower` (écart documenté).
    match item.owner {
        Some(crate::entity::ItemOwner::Mob {
            java_uuid: Some(uuid),
            ..
        }) => {
            nbt.set("Thrower", Tag::IntArray(uuid.to_vec()));
        }
        _ => {}
    }
    // `ItemEntity.addAdditionalSaveData` (`Owner` = UUID de la cible de
    // fusion/ramassage, distinct de `Thrower`).
    match item.target {
        Some(uuid) => {
            nbt.set("Owner", Tag::IntArray(uuid.to_vec()));
        }
        None => {
            nbt.remove("Owner");
        }
    }
    // `raw["Item"]` est le compound `ItemStack` d'origine (cf. `item_stack_nbt`).
    let raw_item = raw.and_then(|t| t.get("Item"));
    let mut stack = item_stack_nbt(item.item_id, item.block_id, item.count, raw_item);
    // Métadonnées typées (`ItemMeta`) : enchantements/nom/dégâts/trim. Les
    // champs inconnus du `tag` d'origine restent intacts.
    if let Some(meta) = &item.meta {
        write_item_meta(&mut stack, meta);
    }
    nbt.set("Item", stack);
    nbt
}

// ── Véhicules (bateaux, wagonnets) ─────────────────────────────────────────
//
// Références : `Boat.addAdditionalSaveData` (clé `Type` = variante),
// `ChestBoat`/`AbstractMinecartContainer` (`ContainerEntity.addChestVehicleSaveData`
// → `ContainerHelper.saveAllItems`, clé `Items`), `MinecartTNT` (`TNTFuse`),
// `MinecartFurnace` (`PushX`/`PushZ`/`Fuel` modélisés dans `Minecart`),
// `MinecartHopper` (`Enabled`, préservé), `MinecartSpawner`/`MinecartCommandBlock`
// (données propres, préservées).
//
// Les variantes de bois ne sont **pas** des ids d'entité en 1.20.1 : l'id
// Vanilla est `minecraft:boat` / `minecraft:chest_boat`, la variante vit dans
// `Type` (`oak`, `spruce`, …, `bamboo`). Les ids historiques `*_boat` restent
// acceptés à l'import/export pour ne pas casser les mondes déjà convertis.

/// Vrai pour un id d'entité de bateau (Vanilla ou variante historique).
pub fn is_boat_entity_id(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    id == "boat"
        || id == "chest_boat"
        || id.ends_with("_boat")
        || id.ends_with("_chest_boat")
        || id.ends_with("_raft")
        || id.ends_with("_chest_raft")
}

/// Vrai pour un id d'entité de wagonnet (les sept variantes Vanilla).
pub fn is_minecart_entity_id(id: &str) -> bool {
    matches!(
        id.strip_prefix("minecraft:").unwrap_or(id),
        "minecart"
            | "chest_minecart"
            | "furnace_minecart"
            | "hopper_minecart"
            | "tnt_minecart"
            | "spawner_minecart"
            | "command_block_minecart"
    )
}

/// `Boat.Type.getSerializedName()` d'une variante moteur.
fn boat_type_name(kind: crate::world::vehicle::BoatKind) -> &'static str {
    use crate::world::vehicle::BoatKind;
    match kind {
        BoatKind::Oak => "oak",
        BoatKind::Spruce => "spruce",
        BoatKind::Birch => "birch",
        BoatKind::Jungle => "jungle",
        BoatKind::Acacia => "acacia",
        BoatKind::DarkOak => "dark_oak",
        BoatKind::Mangrove => "mangrove",
        BoatKind::Cherry => "cherry",
        BoatKind::Bamboo => "bamboo",
    }
}

/// Variante de bateau depuis `Type`, sinon depuis le suffixe de l'id
/// (`oak_boat`, `oak_chest_boat`, `bamboo_raft`, `bamboo_chest_raft`).
fn boat_kind_from_java(id: &str, raw: &Tag) -> Option<crate::world::vehicle::BoatKind> {
    use crate::world::vehicle::BoatKind;
    let name = raw
        .get("Type")
        .and_then(Tag::as_str)
        .map(|s| s.strip_prefix("minecraft:").unwrap_or(s))
        .map(str::to_string)
        .unwrap_or_else(|| {
            let short = id.strip_prefix("minecraft:").unwrap_or(id);
            short
                .strip_suffix("_chest_boat")
                .or_else(|| short.strip_suffix("_chest_raft"))
                .or_else(|| short.strip_suffix("_boat"))
                .or_else(|| short.strip_suffix("_raft"))
                .unwrap_or(short)
                .to_string()
        });
    Some(match name.as_str() {
        "oak" => BoatKind::Oak,
        "spruce" => BoatKind::Spruce,
        "birch" => BoatKind::Birch,
        "jungle" => BoatKind::Jungle,
        "acacia" => BoatKind::Acacia,
        "dark_oak" => BoatKind::DarkOak,
        "mangrove" => BoatKind::Mangrove,
        "cherry" => BoatKind::Cherry,
        "bamboo" => BoatKind::Bamboo,
        _ => return None,
    })
}

/// Vrai si l'id décrit un bateau à coffre (`chest_boat` ou variante).
pub fn is_chest_boat_id(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    id.contains("chest_boat") || id.contains("chest_raft")
}

/// Wagonnet Vanilla depuis son id d'entité.
fn minecart_kind_from_id(id: &str) -> Option<crate::world::vehicle::MinecartKind> {
    use crate::world::vehicle::MinecartKind;
    Some(match id.strip_prefix("minecraft:").unwrap_or(id) {
        "minecart" => MinecartKind::Rideable,
        "chest_minecart" => MinecartKind::Chest,
        "furnace_minecart" => MinecartKind::Furnace,
        "hopper_minecart" => MinecartKind::Hopper,
        "tnt_minecart" => MinecartKind::Tnt,
        "spawner_minecart" => MinecartKind::Spawner,
        "command_block_minecart" => MinecartKind::CommandBlock,
        _ => return None,
    })
}

/// Slot Java (`Slot` Byte/Short/Int) d'une entrée `Items`.
fn item_slot_number(tag: &Tag) -> Option<i32> {
    match tag.get("Slot")? {
        Tag::Byte(v) => Some(*v as i32),
        Tag::Short(v) => Some(*v as i32),
        Tag::Int(v) => Some(*v),
        _ => None,
    }
}

/// Liste `Items` d'un conteneur de véhicule, dans l'ordre des slots moteur.
///
/// Les piles inchangées (même id au même slot) reprennent leur compound brut :
/// `tag` (enchantements, nom, `Damage` dans le tag…), champs inconnus et
/// `Damage` de haut niveau sont donc conservés. `Slot` est toujours réécrit en
/// Byte, comme `ContainerHelper.saveAllItems`.
pub fn vehicle_items_nbt(
    slots: &[crate::inventory::ItemStack],
    raw_items: Option<&Tag>,
) -> Tag {
    vehicle_items_nbt_with_meta(slots, raw_items, None, None)
}

/// Variante de [`vehicle_items_nbt`] qui réécrit aussi les métadonnées d'item
/// par slot (`ItemMeta` : enchantements, nom, `Damage`, champs connus) et les
/// compounds bruts conservés par le véhicule runtime (champs inconnus). Une
/// pile inchangée garde son `tag` complet ; une pile éditée applique sa
/// `ItemMeta` sur le compound brut.
pub fn vehicle_items_nbt_with_meta(
    slots: &[crate::inventory::ItemStack],
    raw_items: Option<&Tag>,
    metas: Option<&[Option<ItemMeta>]>,
    raws: Option<&[Option<Tag>]>,
) -> Tag {
    let raw = raw_items.and_then(Tag::as_list);
    let mut items = Vec::new();
    for (slot, stack) in slots.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        let (item_id, block_id) = stack_ids(stack);
        let original_from_items = raw.and_then(|list| {
            list.iter()
                .find(|entry| item_slot_number(entry) == Some(slot as i32))
        });
        let runtime_raw = raws
            .and_then(|list| list.get(slot))
            .and_then(|entry| entry.as_ref());
        let expected_id = item_java_id(item_id, block_id);
        // Une pile remplacée dans le même slot ne doit pas hériter des
        // métadonnées/du compound brut de l'ancienne pile.
        let runtime_matches = match (runtime_raw, &expected_id) {
            (Some(raw), Some(id)) => {
                raw.get("id").and_then(Tag::as_str) == Some(id.as_str())
            }
            (Some(_), None) => true,
            (None, _) => true,
        };
        let original = if runtime_matches {
            runtime_raw.or(original_from_items)
        } else {
            None
        };
        let meta = if runtime_matches {
            metas
                .and_then(|list| list.get(slot))
                .and_then(|entry| entry.as_ref())
        } else {
            None
        };
        let mut compound = item_tag_with_meta(stack, item_id, block_id, original, meta);
        compound.set("Slot", Tag::Byte(slot as i8));
        let damage = meta
            .map(|meta| {
                if meta.damage != 0 {
                    meta.damage
                } else {
                    stack.damage as i32
                }
            })
            .unwrap_or(stack.damage as i32);
        compound.remove("Damage");
        if damage != 0 {
            compound.set("Damage", Tag::Int(damage));
        }
        items.push(compound);
    }
    Tag::List {
        elem_type: 10,
        items,
    }
}

/// NBT d'un bateau : `Pos`/`Motion`/`Rotation`/`Type` réécrits depuis l'état
/// moteur ; `Items` (27 slots) pour un `ChestBoat`. Les autres clés (dont
/// `Passengers`, non modélisé) restent celles du NBT d'origine.
pub fn boat_entity_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    boat: &crate::world::vehicle::Boat,
) -> Tag {
    let mut nbt = raw
        .filter(|t| t.as_compound().is_some())
        .cloned()
        .unwrap_or_else(|| Tag::Compound(vec![]));
    if nbt.get("id").and_then(Tag::as_str).is_none() {
        nbt.set(
            "id",
            Tag::String(if boat.chest {
                "minecraft:chest_boat".to_string()
            } else {
                "minecraft:boat".to_string()
            }),
        );
    }
    nbt.set("UUID", Tag::IntArray(uuid.to_vec()));
    nbt.set(
        "Pos",
        pos_tag(boat.position.x, boat.position.y, boat.position.z),
    );
    if nbt.get("Motion").is_some()
        || boat.velocity.x != 0.0
        || boat.velocity.y != 0.0
        || boat.velocity.z != 0.0
    {
        nbt.set(
            "Motion",
            motion_tag(boat.velocity.x, boat.velocity.y, boat.velocity.z),
        );
    }
    nbt.set(
        "Rotation",
        rotation_tag(engine_yaw_to_java(boat.yaw), 0.0),
    );
    nbt.set(
        "Type",
        Tag::String(boat_type_name(boat.kind).to_string()),
    );
    if boat.chest {
        let raw_items = raw.and_then(|t| t.get("Items"));
        nbt.set(
            "Items",
            vehicle_items_nbt_with_meta(
                &boat.inventory,
                raw_items,
                Some(&boat.inventory_meta),
                Some(&boat.inventory_raw),
            ),
        );
    } else {
        nbt.remove("Items");
    }
    nbt
}

/// NBT d'un wagonnet : `Pos`/`Motion` et `Items` (conteneur) réécrits ; pour un
/// wagonnet de TNT, `TNTFuse` (Int, `-1` = non amorcé) ; pour un wagonnet
/// fourneau, `PushX`/`PushZ` (Double) et `Fuel` (Short). Les champs non
/// modélisés (`Enabled`, données de spawner/commande, `Passengers`) restent
/// ceux du NBT d'origine.
pub fn minecart_entity_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    cart: &crate::world::vehicle::Minecart,
) -> Tag {
    let mut nbt = raw
        .filter(|t| t.as_compound().is_some())
        .cloned()
        .unwrap_or_else(|| Tag::Compound(vec![]));
    if nbt.get("id").and_then(Tag::as_str).is_none() {
        nbt.set(
            "id",
            Tag::String(format!("minecraft:{}", cart.kind.entity_name())),
        );
    }
    nbt.set("UUID", Tag::IntArray(uuid.to_vec()));
    nbt.set(
        "Pos",
        pos_tag(cart.position.x, cart.position.y, cart.position.z),
    );
    if nbt.get("Motion").is_some()
        || cart.velocity.x != 0.0
        || cart.velocity.y != 0.0
        || cart.velocity.z != 0.0
    {
        nbt.set(
            "Motion",
            motion_tag(cart.velocity.x, cart.velocity.y, cart.velocity.z),
        );
    }
    // Seuls `MinecartChest`/`MinecartHopper` sont des
    // `AbstractMinecartContainer` et sauvegardent `Items` **ou** la table de
    // butin (`ContainerEntity.addChestVehicleSaveData` : si `lootTable != null`,
    // écrit `LootTable` + `LootTableSeed` (si non nul), sinon `Items`). Le
    // wagonnet-fourneau Vanilla n'a **pas** d'inventaire Java
    // (`MinecartFurnace.save` n'écrit que `PushX`/`PushZ`/`Fuel`) : ses 3 slots
    // moteur ne doivent pas produire un faux `Items`.
    if matches!(
        cart.kind,
        crate::world::vehicle::MinecartKind::Chest
            | crate::world::vehicle::MinecartKind::Hopper
    ) {
        if let Some(table) = &cart.loot_table {
            let full = if table.contains(':') {
                table.clone()
            } else {
                format!("minecraft:{table}")
            };
            nbt.set("LootTable", Tag::String(full));
            if cart.loot_table_seed != 0 {
                nbt.set("LootTableSeed", Tag::Long(cart.loot_table_seed));
            } else {
                nbt.remove("LootTableSeed");
            }
            nbt.remove("Items");
        } else {
            nbt.remove("LootTable");
            nbt.remove("LootTableSeed");
            let raw_items = raw.and_then(|t| t.get("Items"));
            nbt.set(
                "Items",
                vehicle_items_nbt_with_meta(
                    &cart.inventory,
                    raw_items,
                    Some(&cart.inventory_meta),
                    Some(&cart.inventory_raw),
                ),
            );
        }
    } else {
        nbt.remove("Items");
        nbt.remove("LootTable");
        nbt.remove("LootTableSeed");
    }
    if cart.kind == crate::world::vehicle::MinecartKind::Tnt {
        nbt.set(
            "TNTFuse",
            Tag::Int(cart.fuse.map(i32::from).unwrap_or(-1)),
        );
    }
    // `MinecartFurnace.addAdditionalSaveData` écrit toujours `PushX`/`PushZ`
    // (double) et `Fuel` (short). Un wagonnet-fourneau neuf reçoit les valeurs
    // par défaut Vanilla (0.0, 0.0, 0) ; un wagonnet importé conserve les
    // siennes et les réécrit si le runtime les a modifiées.
    if cart.kind == crate::world::vehicle::MinecartKind::Furnace {
        nbt.set("PushX", Tag::Double(cart.push_x));
        nbt.set("PushZ", Tag::Double(cart.push_z));
        nbt.set("Fuel", Tag::Short(cart.fuel));
    }
    if cart.kind == crate::world::vehicle::MinecartKind::Hopper {
        nbt.set("Enabled", Tag::Byte(cart.enabled as i8));
    } else {
        nbt.remove("Enabled");
    }
    // `MinecartSpawner.addAdditionalSaveData` → `BaseSpawner.save` : mêmes
    // clés `Delay`/`SpawnData`/`SpawnPotentials`… que le bloc `mob_spawner`.
    if cart.kind == crate::world::vehicle::MinecartKind::Spawner {
        let state = cart
            .spawner
            .clone()
            .unwrap_or_default();
        crate::world::block_entity::spawner::write_anvil_tag(&mut nbt, &state);
    } else {
        for key in [
            "Delay",
            "MinSpawnDelay",
            "MaxSpawnDelay",
            "SpawnCount",
            "MaxNearbyEntities",
            "RequiredPlayerRange",
            "SpawnRange",
            "SpawnData",
            "SpawnPotentials",
        ] {
            nbt.remove(key);
        }
    }
    // `MinecartCommandBlock.addAdditionalSaveData` → `BaseCommandBlock.save`.
    if cart.kind == crate::world::vehicle::MinecartKind::CommandBlock {
        let data = cart.command_block.clone().unwrap_or_default();
        crate::world::command_block::write_base_command_nbt(&mut nbt, &data);
    } else {
        // `CustomName` est un champ commun d'`Entity` (`Entity.saveWithoutId`),
        // pas une donnée de `BaseCommandBlock` : il est conservé sur tous les
        // wagonnets.
        for key in [
            "Command",
            "SuccessCount",
            "TrackOutput",
            "LastOutput",
            "UpdateLastExecution",
            "LastExecution",
        ] {
            nbt.remove(key);
        }
    }
    nbt
}

/// Construit un bateau moteur depuis une entité Java (`boat`/`chest_boat`).
/// `None` si l'id ou la variante (`Type`) est inconnue.
pub fn boat_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::world::vehicle::Boat> {
    use crate::world::vehicle::Boat;
    if !is_boat_entity_id(&entity.id) {
        return None;
    }
    let kind = boat_kind_from_java(&entity.id, &entity.raw)?;
    let chest = is_chest_boat_id(&entity.id);
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    let mut boat = if chest {
        Boat::with_chest(kind, position)
    } else {
        Boat::new(kind, position)
    };
    // `Motion` est stocké en double côté Vanilla.
    if let Some(motion) = entity.raw.get("Motion").and_then(Tag::as_list) {
        let value = |i: usize| {
            motion
                .get(i)
                .and_then(|t| match t {
                    Tag::Double(v) => Some(*v as f32),
                    Tag::Float(v) => Some(*v),
                    _ => None,
                })
                .unwrap_or(0.0)
        };
        boat.velocity = cgmath::Vector3::new(value(0), value(1), value(2));
    }
    if let Some(rot) = entity.raw.get("Rotation").and_then(Tag::as_list) {
        let yaw = rot
            .first()
            .and_then(tag_f32_value)
            .map(java_yaw_to_engine)
            .unwrap_or(90.0);
        boat.yaw = yaw;
    }
    if chest {
        if let Some(items) = entity.raw.get("Items").and_then(Tag::as_list) {
            for item in items {
                let Some(slot) = item_slot_number(item) else {
                    continue;
                };
                let slot = slot.max(0) as usize;
                let stack = item_stack_from_tag(item);
                let meta = stack_meta_from_nbt(item);
                if let Some(target) = boat.inventory.get_mut(slot) {
                    *target = stack;
                }
                if let Some(target) = boat.inventory_meta.get_mut(slot) {
                    *target = meta;
                }
                if let Some(target) = boat.inventory_raw.get_mut(slot) {
                    *target = Some(item.clone());
                }
            }
        }
    }
    Some(boat)
}

/// Construit un wagonnet moteur depuis une entité Java. `None` si l'id est
/// inconnu. Le contenu (`Items`) est lu dans les slots propres au type.
pub fn minecart_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::world::vehicle::Minecart> {
    use crate::world::vehicle::Minecart;
    if !is_minecart_entity_id(&entity.id) {
        return None;
    }
    let kind = minecart_kind_from_id(&entity.id)?;
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    let mut cart = Minecart::new(kind, position);
    if let Some(motion) = entity.raw.get("Motion").and_then(Tag::as_list) {
        let value = |i: usize| {
            motion
                .get(i)
                .and_then(|t| match t {
                    Tag::Double(v) => Some(*v as f32),
                    Tag::Float(v) => Some(*v),
                    _ => None,
                })
                .unwrap_or(0.0)
        };
        cart.velocity = cgmath::Vector3::new(value(0), value(1), value(2));
    }
    // `ContainerEntity.readChestVehicleSaveData` : `LootTable` présent ⇒
    // table en attente et inventaire vidé, sinon lecture de `Items`.
    if let Some(table) = entity.raw.get("LootTable").and_then(Tag::as_str) {
        cart.loot_table =
            Some(table.strip_prefix("minecraft:").unwrap_or(table).to_string());
        cart.loot_table_seed = entity
            .raw
            .get("LootTableSeed")
            .and_then(Tag::as_i64)
            .unwrap_or(0);
        for slot in &mut cart.inventory {
            *slot = crate::inventory::ItemStack::EMPTY;
        }
    } else if let Some(items) = entity.raw.get("Items").and_then(Tag::as_list) {
        for item in items {
            let Some(slot) = item_slot_number(item) else {
                continue;
            };
            let slot = slot.max(0) as usize;
            let stack = item_stack_from_tag(item);
            let meta = stack_meta_from_nbt(item);
            if let Some(target) = cart.inventory.get_mut(slot) {
                *target = stack;
            }
            if let Some(target) = cart.inventory_meta.get_mut(slot) {
                *target = meta;
            }
            if let Some(target) = cart.inventory_raw.get_mut(slot) {
                *target = Some(item.clone());
            }
        }
    }
    if kind == crate::world::vehicle::MinecartKind::Tnt {
        cart.fuse = entity
            .raw
            .get("TNTFuse")
            .and_then(Tag::as_i32)
            .filter(|fuse| *fuse >= 0)
            .map(|fuse| fuse.min(u8::MAX as i32) as u8);
    }
    if kind == crate::world::vehicle::MinecartKind::Hopper {
        cart.enabled = match entity.raw.get("Enabled") {
            Some(Tag::Byte(v)) => *v != 0,
            Some(Tag::Int(v)) => *v != 0,
            Some(Tag::Short(v)) => *v != 0,
            _ => true,
        };
    }
    if kind == crate::world::vehicle::MinecartKind::Furnace {
        let double = |key: &str| match entity.raw.get(key) {
            Some(Tag::Double(v)) => Some(*v),
            Some(Tag::Float(v)) => Some(f64::from(*v)),
            Some(Tag::Int(v)) => Some(f64::from(*v)),
            _ => None,
        };
        cart.push_x = double("PushX").unwrap_or(0.0);
        cart.push_z = double("PushZ").unwrap_or(0.0);
        cart.fuel = entity
            .raw
            .get("Fuel")
            .and_then(nbt_int)
            .unwrap_or(0)
            .clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    }
    if kind == crate::world::vehicle::MinecartKind::Spawner {
        cart.spawner = Some(crate::world::block_entity::spawner::from_anvil_tag(
            &entity.raw,
        ));
    }
    if kind == crate::world::vehicle::MinecartKind::CommandBlock {
        let mut data = crate::world::command_block::read_base_command_nbt(&entity.raw);
        data.mode = crate::world::command_block::CommandBlockMode::Impulse;
        cart.command_block = Some(data);
    }
    Some(cart)
}

/// `Age` d'un mob : négatif si bébé (`-baby_age`), sinon `breed_cooldown`
/// (`AgeableMob.setAge`). Vanilla 1.20.1 stocke `Age` en **Int** (`putInt`,
/// AgeableMob.java:99).
fn mob_age(mob: &Mob) -> i32 {
    if mob.baby {
        -mob.baby_age.max(1)
    } else {
        mob.breed_cooldown.max(0)
    }
}

/// Écrit `VillagerData` (`type`, `profession`, `level`) et `Xp` d'un
/// villageois. Le compound existant est cloné : les clés inconnues (datapacks,
/// mods) sont conservées. Vanilla écrit `Xp` **à la racine**
/// (`Villager.addAdditionalSaveData`), pas dans `VillagerData`.
///
/// `Offers` est réécrit depuis l'état moteur (`MerchantOffers.createTag`) :
/// `uses`, `demand`, `specialPrice` et les montées de niveau y sont persistés.
/// Les compounds de recette et les tags d'item d'origine sont réutilisés
/// (`offer_raw`), donc les champs inconnus ne sont pas écrasés. Un villageois
/// sans offre (Nitwit) n'écrit pas `Offers`, comme `AbstractVillager` qui
/// n'ajoute la clé que si la liste est non vide. `RestocksToday`/`LastRestock`
/// sont réécrits depuis l'état moteur (horloge de restock Vanilla).
fn write_villager_data(nbt: &mut Tag, mob: &Mob) {
    let (villager_type, profession, level, xp) = match &mob.villager {
        Some(state) => (
            state.villager_type.as_str(),
            state.data.profession.id(),
            state.data.level,
            state.data.xp,
        ),
        // Villageois créé sans état (`/summon` brut) : données Vanilla par
        // défaut (`plains:farmer:1`, XP 0) pour rester lisible par Java.
        None => (
            crate::entity::villager::DEFAULT_VILLAGER_TYPE,
            crate::minecraft_data::Profession::Farmer.id(),
            1,
            0,
        ),
    };
    // Les variantes importées (`VillagerData` typé) priment sur l'état moteur.
    let villager_type = mob
        .variants
        .villager_type
        .map(|t| villager_type_name(t))
        .unwrap_or(villager_type);
    let profession = mob
        .variants
        .villager_profession
        .map(|p| p.name())
        .unwrap_or(profession);
    let level = mob
        .variants
        .villager_level
        .map(villager_level_number)
        .unwrap_or(level as u32);
    let mut data = match nbt.get("VillagerData") {
        Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
        _ => Tag::Compound(Vec::new()),
    };
    data.set("type", Tag::String(format!("minecraft:{villager_type}")));
    data.set("profession", Tag::String(format!("minecraft:{profession}")));
    data.set("level", Tag::Int(level as i32));
    nbt.set("VillagerData", data);
    nbt.set("Xp", Tag::Int(xp.min(i32::MAX as u32) as i32));
    if let Some(state) = &mob.villager {
        // `Villager.addAdditionalSaveData` : `Gossips`, `LastGossipDecay`,
        // `LastRestock` et `RestocksToday` (deux restocks quotidiens).
        nbt.set("Gossips", state.gossips.store());
        nbt.set("LastGossipDecay", Tag::Long(state.last_gossip_decay_time));
        nbt.set("LastRestock", Tag::Long(state.last_restock_game_time));
        nbt.set(
            "RestocksToday",
            Tag::Int(state.number_of_restocks_today),
        );
        // `Villager.addAdditionalSaveData` : `putByte("FoodLevel", ...)`.
        nbt.set("FoodLevel", Tag::Byte(state.food_level as i8));
        // `AbstractVillager.addAdditionalSaveData` : `Offers` seulement si la
        // liste est non vide (`MerchantOffers.createTag`).
        if state.offers.is_empty() {
            nbt.remove("Offers");
        } else {
            nbt.set(
                "Offers",
                crate::minecraft_data::merchant_offers_to_nbt(
                    &state.offers,
                    &state.uses,
                    &state.offer_raw,
                ),
            );
        }
        // `InventoryCarrier.writeInventoryToTag` (`AbstractVillager`) : 8
        // slots `SimpleContainer`, liste `ItemStack.save` (sans `Slot`, seuls
        // les slots non vides) ; les compounds bruts d'origine sont réutilisés
        // pour préserver enchantements/nom/champs inconnus.
        write_inventory_list(nbt, "Inventory", &state.inventory);
    }
    if mob.villager.is_none() && nbt.get("Inventory").is_none() {
        // Villageois neuf sans état : `writeInventoryToTag` écrit une liste
        // vide, lisible par Java.
        nbt.set(
            "Inventory",
            Tag::List {
                elem_type: 10,
                items: Vec::new(),
            },
        );
    }
    // Villageois issu d'une guérison : le NBT brut provient du zombie et porte
    // encore `ConversionTime`/`ConversionPlayer`/`ActiveEffects` (faiblesse).
    // Vanilla ne les conserve pas sur le villageois final.
    if nbt.get("ConversionTime").is_some() || nbt.get("ConversionPlayer").is_some() {
        nbt.remove("ConversionTime");
        nbt.remove("ConversionPlayer");
        write_active_effects_nbt(nbt, mob);
    }
}

/// Nom court d'un [`VillagerType`] (`VillagerData.type`).
fn villager_type_name(kind: VillagerType) -> &'static str {
    match kind {
        VillagerType::Plains => "plains",
        VillagerType::Desert => "desert",
        VillagerType::Jungle => "jungle",
        VillagerType::Savanna => "savanna",
        VillagerType::Snow => "snow",
        VillagerType::Swamp => "swamp",
        VillagerType::Taiga => "taiga",
    }
}

/// `VillagerData.type` → [`VillagerType`] (inconnu → `Plains`).
pub(crate) fn villager_type_from_name(name: &str) -> VillagerType {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    VillagerType::ALL
        .iter()
        .copied()
        .find(|kind| villager_type_name(*kind) == name)
        .unwrap_or(VillagerType::Plains)
}

/// Numéro de niveau Vanilla 1..5 d'un [`VillagerLevel`].
fn villager_level_number(level: VillagerLevel) -> u32 {
    match level {
        VillagerLevel::Novice => 1,
        VillagerLevel::Apprentice => 2,
        VillagerLevel::Journeyman => 3,
        VillagerLevel::Expert => 4,
        VillagerLevel::Master => 5,
    }
}

// ── Variantes Vanilla (NBT ↔ `MobVariantData`) ───────────────────────────────
//
// Clés 1.20.1 (cf. entités décompilées) :
//   - chat : `variant` (String `minecraft:tabby`…), `CollarColor` (Byte) ;
//   - loup : `CollarColor` (Byte) ;
//   - mouton : `Sheared` (Byte/bool), `Color` (Byte, `DyeColor`) ;
//   - cheval : `Variant` (Int : couleur | marques << 8), `ArmorItem`
//     (compound `ItemStack`) ; `HorseType` accepté en repli ;
//   - perroquet / axolotl : `Variant` (Int 0..4) ;
//   - poisson tropical : `Variant` (Int empaqueté motif | couleurs) ;
//   - renard : `Type` (String `red`/`snow`), `Sleeping` (Byte/bool) ;
//   - lapin : `RabbitType` (Int, 99 = tueur) ;
//   - lama : `Variant` (Int 0..3), `DecorItem` (compound `ItemStack`) ;
//   - vache champignon : `Type` (String `red`/`brown`) ;
//   - villageois : `VillagerData.{type,profession,level}`.
//
// Toute valeur inconnue est ignorée (champ laissé `None`) : le NBT brut reste
// la source de vérité et l'export ne réécrit que les champs explicitement
// portés par le mob.

/// Entier NBT quelconque (Byte/Short/Int/Long) → `i32`.
fn nbt_int(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(*v as i32),
        Tag::Short(v) => Some(*v as i32),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

/// Booléen NBT (Byte/Short/Int en 1.20.1, String `true`/`false` en secours).
fn nbt_bool(tag: &Tag) -> Option<bool> {
    match tag {
        Tag::Byte(v) => Some(*v != 0),
        Tag::Short(v) => Some(*v != 0),
        Tag::Int(v) => Some(*v != 0),
        Tag::String(s) => Some(s.eq_ignore_ascii_case("true")),
        _ => None,
    }
}

/// Nom court d'une couleur de teinture (`DyeColor.getSerializedName`).
fn dye_name(color: SheepColor) -> &'static str {
    match color {
        SheepColor::White => "white",
        SheepColor::Orange => "orange",
        SheepColor::Magenta => "magenta",
        SheepColor::LightBlue => "light_blue",
        SheepColor::Yellow => "yellow",
        SheepColor::Lime => "lime",
        SheepColor::Pink => "pink",
        SheepColor::Gray => "gray",
        SheepColor::LightGray => "light_gray",
        SheepColor::Cyan => "cyan",
        SheepColor::Purple => "purple",
        SheepColor::Blue => "blue",
        SheepColor::Brown => "brown",
        SheepColor::Green => "green",
        SheepColor::Red => "red",
        SheepColor::Black => "black",
    }
}

/// `DyeColor` depuis son id 0..15 (`ByIdMap.continuous` : clamp Vanilla, ici
/// `None` si hors bornes pour préserver le NBT brut).
fn dye_by_id(id: i32) -> Option<SheepColor> {
    usize::try_from(id)
        .ok()
        .and_then(|i| SheepColor::ALL.get(i).copied())
}

/// `DyeColor` depuis un nom court ou complet (`minecraft:light_blue`).
fn dye_by_name(name: &str) -> Option<SheepColor> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    SheepColor::ALL
        .iter()
        .copied()
        .find(|c| dye_name(*c) == name)
}

/// Couleur NBT (`Color`/`CollarColor`) : Byte/Int ou String (`DyeColor`).
fn dye_from_tag(tag: &Tag) -> Option<SheepColor> {
    if let Some(name) = tag.as_str() {
        dye_by_name(name)
    } else {
        nbt_int(tag).and_then(dye_by_id)
    }
}

/// Id NBT `DyeColor` d'une couleur.
fn dye_id(color: SheepColor) -> i8 {
    SheepColor::ALL
        .iter()
        .position(|c| *c == color)
        .unwrap_or(0) as i8
}

/// Robe de chat depuis `variant` (String `minecraft:tabby`, nom court, ou
/// index numérique des anciennes versions).
fn cat_variant_from_tag(tag: &Tag) -> Option<CatVariant> {
    if let Some(name) = tag.as_str() {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        CatVariant::ALL.iter().copied().find(|v| v.name() == name)
    } else {
        usize::try_from(nbt_int(tag)?)
            .ok()
            .and_then(|i| CatVariant::ALL.get(i).copied())
    }
}

/// Couleur de cheval (0..6, `Variant & 255`).
fn horse_color_by_id(id: i32) -> Option<HorseColor> {
    usize::try_from(id)
        .ok()
        .and_then(|i| HorseColor::ALL.get(i).copied())
}

/// Marques de cheval (0..4, `Variant >> 8 & 255`).
fn horse_marking_by_id(id: i32) -> Option<HorseMarking> {
    usize::try_from(id)
        .ok()
        .and_then(|i| HorseMarking::ALL.get(i).copied())
}

/// Armure de cheval depuis l'id d'item (`minecraft:iron_horse_armor`).
fn horse_armor_from_item(id: &str) -> Option<HorseArmor> {
    match id.strip_prefix("minecraft:").unwrap_or(id) {
        "leather_horse_armor" => Some(HorseArmor::Leather),
        "iron_horse_armor" => Some(HorseArmor::Iron),
        "golden_horse_armor" | "gold_horse_armor" => Some(HorseArmor::Gold),
        "diamond_horse_armor" => Some(HorseArmor::Diamond),
        _ => None,
    }
}

/// Id d'item d'une armure de cheval.
fn horse_armor_item(armor: HorseArmor) -> &'static str {
    match armor {
        HorseArmor::Leather => "minecraft:leather_horse_armor",
        HorseArmor::Iron => "minecraft:iron_horse_armor",
        HorseArmor::Gold => "minecraft:golden_horse_armor",
        HorseArmor::Diamond => "minecraft:diamond_horse_armor",
    }
}

/// Variante de lama 0..3 (`Llama.Variant` : creamy, white, brown, gray).
fn llama_color_by_id(id: i32) -> Option<LlamaColor> {
    usize::try_from(id)
        .ok()
        .and_then(|i| LlamaColor::ALL.get(i).copied())
}

/// Décor de lama depuis `DecorItem.id` (`*_carpet`, `trader_llama`).
fn llama_decor_from_item(id: &str) -> Option<LlamaDecor> {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    if id.contains("trader") {
        return Some(LlamaDecor::Trader);
    }
    id.strip_suffix("_carpet")
        .and_then(dye_by_name)
        .map(LlamaDecor::Carpet)
}

/// Id d'item d'un décor de lama.
fn llama_decor_item(decor: LlamaDecor) -> Option<String> {
    match decor {
        LlamaDecor::None => None,
        LlamaDecor::Trader => Some("minecraft:trader_llama_spawn_egg".to_string()),
        LlamaDecor::Carpet(color) => Some(format!("minecraft:{}_carpet", dye_name(color))),
    }
}

/// Perroquet 0..4 (`Parrot.Variant`).
fn parrot_by_id(id: i32) -> Option<ParrotVariant> {
    usize::try_from(id)
        .ok()
        .and_then(|i| ParrotVariant::ALL.get(i).copied())
}

/// Axolotl 0..4 (`Axolotl.Variant`).
fn axolotl_by_id(id: i32) -> Option<AxolotlVariant> {
    usize::try_from(id)
        .ok()
        .and_then(|i| AxolotlVariant::ALL.get(i).copied())
}

/// Lapin (`Rabbit.Variant` : 0..5, 99 = tueur). `Toast` n'a pas d'id NBT
/// (Vanilla le réserve au nom personnalisé) : jamais produit à la lecture.
fn rabbit_by_id(id: i32) -> Option<RabbitVariant> {
    Some(match id {
        0 => RabbitVariant::Brown,
        1 => RabbitVariant::White,
        2 => RabbitVariant::Black,
        3 => RabbitVariant::WhiteSplotched,
        4 => RabbitVariant::Gold,
        5 => RabbitVariant::Salt,
        99 => RabbitVariant::Killer,
        _ => return None,
    })
}

/// Id NBT d'un lapin (`Toast` → 0, non représentable).
fn rabbit_id(variant: RabbitVariant) -> i32 {
    match variant {
        RabbitVariant::Brown | RabbitVariant::Toast => 0,
        RabbitVariant::White => 1,
        RabbitVariant::Black => 2,
        RabbitVariant::WhiteSplotched => 3,
        RabbitVariant::Gold => 4,
        RabbitVariant::Salt => 5,
        RabbitVariant::Killer => 99,
    }
}

/// Poisson tropical depuis l'entier empaqueté
/// (`Pattern.getPackedId() | base << 16 | motif << 24`).
fn tropical_fish_from_packed(packed: i32) -> TropicalFishVariant {
    let packed = packed as u32;
    let shape = if packed & 1 == 0 {
        TropicalFishShape::Small
    } else {
        TropicalFishShape::Large
    };
    let pattern = TropicalFishPattern::ALL
        .get(((packed >> 8) & 0x0f) as usize)
        .copied()
        .unwrap_or_default();
    let base_color = SheepColor::ALL
        .get(((packed >> 16) & 0xff) as usize)
        .copied()
        .unwrap_or_default();
    let pattern_color = SheepColor::ALL
        .get(((packed >> 24) & 0xff) as usize)
        .copied()
        .unwrap_or_default();
    TropicalFishVariant {
        shape,
        pattern,
        base_color,
        pattern_color,
    }
}

/// Entier empaqueté d'un poisson tropical (réciproque de
/// [`tropical_fish_from_packed`]).
fn tropical_fish_packed(v: &TropicalFishVariant) -> i32 {
    let base = match v.shape {
        TropicalFishShape::Small => 0,
        TropicalFishShape::Large => 1,
    };
    let pattern = TropicalFishPattern::ALL
        .iter()
        .position(|p| *p == v.pattern)
        .unwrap_or(0) as i32;
    base | (pattern << 8)
        | ((dye_id(v.base_color) as i32) << 16)
        | ((dye_id(v.pattern_color) as i32) << 24)
}

/// Chance de drop d'un slot (`ArmorDropChances`/`HandDropChances`), ou la
/// valeur Vanilla `Mob.DEFAULT_EQUIPMENT_DROP_CHANCE`.
fn drop_chance_at(raw: &Tag, key: &str, index: usize) -> f32 {
    raw.get(key)
        .and_then(Tag::as_list)
        .and_then(|list| list.get(index))
        .and_then(|t| match t {
            Tag::Float(v) => Some(*v),
            Tag::Double(v) => Some(*v as f32),
            _ => None,
        })
        .unwrap_or(DEFAULT_EQUIPMENT_DROP_CHANCE)
}

/// Lit un `ItemStack` Java (`{id, Count, tag}`) d'un slot d'équipement.
///
/// Un compound vide = slot vide. Un item inconnu du registre garde son NBT
/// brut (`raw`) mais aucune pile moteur : il ne sera pas rendu, et l'export le
/// réémettra à l'identique (aucune perte).
pub(crate) fn parse_equipped_item(stack: &Tag, drop_chance: f32) -> EquippedItem {
    let Some(entries) = stack.as_compound() else {
        return EquippedItem {
            drop_chance,
            ..EquippedItem::default()
        };
    };
    if entries.is_empty() {
        return EquippedItem {
            drop_chance,
            ..EquippedItem::default()
        };
    }
    let raw = Some(stack.clone());
    let count = raw
        .as_ref()
        .and_then(|s| s.get("Count"))
        .and_then(nbt_int)
        .unwrap_or(1);
    let item_id = raw
        .as_ref()
        .and_then(|s| s.get("id"))
        .and_then(Tag::as_str)
        .and_then(|id| {
            let id = id.strip_prefix("minecraft:").unwrap_or(id);
            crate::minecraft_data::item_id_u16(id)
        })
        .filter(|_| count > 0);
    let mut meta = item_meta_from_nbt(stack);
    // `Damage` de haut niveau (écrit par certaines versions/outils) quand le
    // `tag` n'en porte pas.
    if let Some(meta) = meta.as_mut() {
        if meta.damage == 0 {
            meta.damage = raw
                .as_ref()
                .and_then(|s| s.get("Damage"))
                .and_then(nbt_int)
                .unwrap_or(0);
        }
    }
    let stack = item_id
        .map(|id| crate::inventory::ItemStack::new_item(id, count.clamp(0, 127) as u8))
        .unwrap_or(crate::inventory::ItemStack::EMPTY);
    EquippedItem {
        stack,
        meta,
        raw,
        drop_chance,
    }
}

/// Lit `ArmorItems`/`HandItems` (et leurs chances de drop) dans
/// [`Mob::equipment`]. Préserve chaque compound d'item d'origine dans
/// [`EquippedItem::raw`] pour un export sans perte.
///
/// Appelé par [`apply_variant_nbt`] ; peut aussi être appelé seul par l'import
/// (`app/mobs.rs`) pour un mob sans variante. Les listes absentes laissent les
/// slots vides (Vanilla : un mob sans équipement n'a pas ces clés).
pub fn apply_equipment_nbt(raw: &Tag, mob: &mut Mob) {
    let armor_chance = |index: usize| drop_chance_at(raw, "ArmorDropChances", index);
    let hand_chance = |index: usize| drop_chance_at(raw, "HandDropChances", index);
    let armor_slot = |index: usize| {
        raw.get("ArmorItems")
            .and_then(Tag::as_list)
            .and_then(|list| list.get(index))
            .map(|stack| parse_equipped_item(stack, armor_chance(index)))
            .unwrap_or_else(|| EquippedItem {
                drop_chance: armor_chance(index),
                ..EquippedItem::default()
            })
    };
    let hand_slot = |index: usize| {
        raw.get("HandItems")
            .and_then(Tag::as_list)
            .and_then(|list| list.get(index))
            .map(|stack| parse_equipped_item(stack, hand_chance(index)))
            .unwrap_or_else(|| EquippedItem {
                drop_chance: hand_chance(index),
                ..EquippedItem::default()
            })
    };

    mob.equipment = EquippedItems {
        feet: armor_slot(0),
        legs: armor_slot(1),
        chest: armor_slot(2),
        head: armor_slot(3),
        main_hand: hand_slot(0),
        off_hand: hand_slot(1),
        armor_drop_chances: [
            armor_chance(0),
            armor_chance(1),
            armor_chance(2),
            armor_chance(3),
        ],
        hand_drop_chances: [hand_chance(0), hand_chance(1)],
        from_java: true,
    };
}

/// `ItemStack` d'un compound Java (`{id, Count, tag}`), ou vide si l'id est
/// inconnu.
///
/// Le moteur de monture ne stocke que les piles (`Mob::horse_storage`), sans
/// `ItemMeta` : à l'export, un slot **inchangé** reprend son compound brut
/// (enchantements/durabilité conservés, cf. `write_horse_tags`) ; une pile
/// déplacée ou remplacée depuis l'inventaire cheval perd son `tag`, faute de
/// vue typée côté moteur (écart documenté).
fn item_stack_from_tag(tag: &Tag) -> crate::inventory::ItemStack {
    let Some(name) = tag.get("id").and_then(Tag::as_str) else {
        return crate::inventory::ItemStack::EMPTY;
    };
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let count = tag
        .get("Count")
        .and_then(nbt_int)
        .unwrap_or(1)
        .clamp(0, 127) as u8;
    match crate::minecraft_data::item_id_u16(name) {
        Some(id) if count > 0 => {
            let mut stack = crate::inventory::ItemStack::new_item(id, count);
            stack.damage = stack_damage_from_nbt(tag)
                .clamp(0, u16::MAX as i32) as u16;
            stack
        }
        _ => crate::inventory::ItemStack::EMPTY,
    }
}

/// NBT d'une pile moteur (`AbstractHorse.inventory` → `SaddleItem`,
/// `ArmorItem`, `Items`). Les items purs passent par `item_stack_nbt`.
fn horse_stack_tag(stack: crate::inventory::ItemStack) -> Tag {
    let item_id = if stack.item {
        stack.id
    } else {
        crate::minecraft_data::item_for_block(stack.id)
            .or_else(|| {
                let name = crate::minecraft_data::block_name(stack.id);
                crate::minecraft_data::item_id_by_name(name).and_then(|id| u16::try_from(id).ok())
            })
            .unwrap_or(0)
    };
    let block_id = if stack.item {
        crate::minecraft_data::item_block_item_of(stack.id).unwrap_or(0)
    } else {
        stack.id
    };
    item_stack_nbt(item_id, block_id, stack.count as u32, None)
}

/// Attribut `HorseArmor` depuis le nom d'item (`Horse.isArmor`).
fn horse_armor_from_item_name(name: &str) -> Option<HorseArmor> {
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "leather_horse_armor" => Some(HorseArmor::Leather),
        "iron_horse_armor" => Some(HorseArmor::Iron),
        "golden_horse_armor" | "gold_horse_armor" => Some(HorseArmor::Gold),
        "diamond_horse_armor" => Some(HorseArmor::Diamond),
        _ => None,
    }
}

/// UUID NBT (`IntArray` de 4, ou chaîne `8-4-4-4-12` héritée des anciennes
/// versions / `OldUsersConverter`).
pub(crate) fn uuid_from_nbt(tag: &Tag) -> Option<[i32; 4]> {
    match tag {
        Tag::IntArray(parts) if parts.len() == 4 => {
            Some([parts[0], parts[1], parts[2], parts[3]])
        }
        Tag::String(s) => uuid_from_java_string(s),
        _ => None,
    }
}

fn uuid_from_java_string(s: &str) -> Option<[i32; 4]> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let part = |i: usize| u32::from_str_radix(&hex[i..i + 8], 16).ok().map(|v| v as i32);
    Some([part(0)?, part(8)?, part(16)?, part(24)?])
}

/// `AbstractHorse.readAdditionalSaveData` / `AbstractChestedHorse` :
/// `Tame`, `Owner`, `Temper`, `SaddleItem`, `ArmorItem`, `ChestedHorse`,
/// `Items`.
fn apply_horse_nbt(raw: &Tag, mob: &mut Mob) {
    // Le chameau étend `AbstractHorse` en Vanilla (attributs, `Tame`,
    // `SaddleItem`, `LastPoseTick`) sans être un cheval à coffre.
    if !crate::entity::mob::is_horse_like(mob.kind) && mob.kind != MobKind::Camel {
        return;
    }
    if let Some(tamed) = raw.get("Tame").and_then(nbt_bool) {
        mob.horse_tamed = tamed;
    }
    if mob.kind == MobKind::SkeletonHorse {
        if let Some(trap) = raw.get("SkeletonTrap").and_then(nbt_bool) {
            mob.skeleton_trap = trap;
        }
        if let Some(time) = raw.get("SkeletonTrapTime").and_then(nbt_int) {
            mob.skeleton_trap_time = time.max(0);
        }
    }
    if let Some(owner) = raw.get("Owner").and_then(uuid_from_nbt) {
        mob.horse_owner = Some(owner);
    }
    if let Some(temper) = raw.get("Temper").and_then(nbt_int) {
        mob.horse_temper = temper.max(0);
    }
    // `AbstractHorse.readAdditionalSaveData` : `setEating(getBoolean("EatingHaystack"))`.
    if let Some(eating) = raw.get("EatingHaystack").and_then(nbt_bool) {
        mob.horse_set_eating(eating);
    }
    // `Attributes` (`AttributeInstance.save` : `{Name, Base}`) : vitesse,
    // saut et santé de base du cheval.
    if let Some(list) = raw.get("Attributes").and_then(Tag::as_list) {
        for entry in list {
            let Some(name) = entry.get("Name").and_then(Tag::as_str) else {
                continue;
            };
            let base = entry.get("Base").and_then(|tag| match tag {
                Tag::Double(v) => Some(*v as f32),
                Tag::Float(v) => Some(*v),
                Tag::Int(v) => Some(*v as f32),
                Tag::Long(v) => Some(*v as f32),
                Tag::Short(v) => Some(*v as f32),
                Tag::Byte(v) => Some(*v as f32),
                _ => None,
            });
            let Some(base) = base else { continue };
            match name.strip_prefix("minecraft:").unwrap_or(name) {
                "generic.max_health" => mob.horse_max_health = base,
                "generic.movement_speed" => mob.horse_movement_speed = base,
                "horse.jump_strength" => mob.horse_jump_strength = base,
                _ => {}
            }
        }
    }
    // `SaddleItem` : uniquement une selle (`AbstractHorse.java:835-840`).
    if let Some(tag) = raw.get("SaddleItem") {
        let stack = item_stack_from_tag(tag);
        let name = if stack.is_empty() {
            ""
        } else {
            crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
        };
        if name == "saddle" {
            mob.horse_saddled = true;
        }
    }
    // `ArmorItem` (Horse.java:66-80) ; `ArmorItems[2]` pour un import d'une
    // version antérieure.
    let armor = raw
        .get("ArmorItem")
        .or_else(|| {
            raw.get("ArmorItems")
                .and_then(Tag::as_list)
                .and_then(|list| list.get(2))
        })
        .and_then(|stack| stack.get("id"))
        .and_then(Tag::as_str)
        .and_then(horse_armor_from_item_name);
    if armor.is_some() {
        mob.variants.horse_armor = armor;
    }
    // `Llama.readAdditionalSaveData` (Llama.java:103-112) : `Strength` lu
    // **avant** `super.readAdditionalSaveData` qui recrée l'inventaire
    // (`2 + 3 × force` slots). Absent → `setStrength(0)` borné à 1.
    if matches!(mob.kind, MobKind::Llama | MobKind::TraderLlama) {
        let strength = raw.get("Strength").and_then(nbt_int).unwrap_or(1);
        mob.set_llama_strength(strength);
    }
    // `ChestedHorse` + `Items` : slots Java 2..(2 + stockage) → index 0..
    if let Some(chest) = raw.get("ChestedHorse").and_then(nbt_bool) {
        mob.horse_chest = chest;
    }
    let storage_slots = mob.horse_storage_slots();
    mob.horse_storage = vec![crate::inventory::ItemStack::EMPTY; storage_slots];
    if mob.horse_chest {
        if let Some(list) = raw.get("Items").and_then(Tag::as_list) {
            for entry in list {
                let slot = entry.get("Slot").and_then(nbt_int).unwrap_or(-1);
                if slot >= 2 && (slot as usize) < 2 + storage_slots {
                    mob.horse_storage[(slot - 2) as usize] = item_stack_from_tag(entry);
                }
            }
        }
    }
}

/// Écrit `Tame`, `Owner`, `SaddleItem`, `ArmorItem`, `ChestedHorse` et
/// `Items` (slots non vides uniquement, comme Vanilla).
fn write_horse_tags(nbt: &mut Tag, mob: &Mob) {
    if !crate::entity::mob::is_horse_like(mob.kind) && mob.kind != MobKind::Camel {
        return;
    }
    // `Attributes` : ne réécrit que les trois attributs du cheval, en
    // conservant les modificateurs et attributs inconnus du compound importé.
    let mut attributes = match nbt.get("Attributes") {
        Some(Tag::List { items, .. }) => items.clone(),
        _ => Vec::new(),
    };
    for (name, value) in [
        ("minecraft:generic.max_health", mob.horse_max_health),
        ("minecraft:horse.jump_strength", mob.horse_jump_strength),
        ("minecraft:generic.movement_speed", mob.horse_movement_speed),
    ] {
        let mut found = false;
        for entry in attributes.iter_mut() {
            if entry.get("Name").and_then(Tag::as_str) == Some(name) {
                entry.set("Base", Tag::Double(value as f64));
                found = true;
                break;
            }
        }
        if !found {
            attributes.push(Tag::Compound(vec![
                ("Name".to_string(), Tag::String(name.to_string())),
                ("Base".to_string(), Tag::Double(value as f64)),
            ]));
        }
    }
    nbt.set(
        "Attributes",
        Tag::List {
            elem_type: 10,
            items: attributes,
        },
    );
    nbt.set(
        "EatingHaystack",
        Tag::Byte(
            mob.horse_anim
                .as_ref()
                .is_some_and(|st| st.eating) as i8,
        ),
    );
    nbt.set("Tame", Tag::Byte(mob.horse_tamed as i8));
    nbt.set("Temper", Tag::Int(mob.horse_temper.max(0)));
    if mob.kind == MobKind::SkeletonHorse {
        nbt.set("SkeletonTrap", Tag::Byte(mob.skeleton_trap as i8));
        nbt.set("SkeletonTrapTime", Tag::Int(mob.skeleton_trap_time.max(0)));
    }
    if let Some(owner) = mob.horse_owner {
        nbt.set("Owner", Tag::IntArray(owner.to_vec()));
    } else {
        nbt.remove("Owner");
    }
    if mob.horse_saddled {
        if let Some(id) = crate::minecraft_data::item_id_by_name("saddle") {
            if let Ok(id) = u16::try_from(id) {
                // Le compound d'origine (tag éventuel) est conservé quand la
                // selle n'a pas changé, comme les slots d'équipement.
                nbt.set(
                    "SaddleItem",
                    item_stack_nbt(id, 0, 1, nbt.get("SaddleItem")),
                );
            }
        }
    } else {
        nbt.remove("SaddleItem");
    }
    // `ArmorItem` est écrit par `write_variant_tags` (Horse.java:54-60) en
    // conservant le compound d'origine ; ne pas l'écraser ici.
    // `ChestedHorse` n'existe que pour les espèces à coffre ; les autres
    // chevaux ignorent la clé (Vanilla `AbstractChestedHorse` uniquement).
    if mob.can_have_horse_chest() {
        nbt.set("ChestedHorse", Tag::Byte(mob.horse_chest as i8));
        if mob.horse_chest {
            // Les entrées d'origine (`Items`) servent de base : un item
            // inchangé conserve son `tag` (enchantements, durabilité dans le
            // tag, nom…) et ses champs inconnus. La durabilité moteur est
            // réécrite en `Damage` de haut niveau.
            let raw_items = nbt.get("Items").and_then(Tag::as_list);
            let items: Vec<Tag> = mob
                .horse_storage
                .iter()
                .enumerate()
                .filter(|(_, stack)| !stack.is_empty())
                .map(|(i, stack)| {
                    let slot = (i + 2) as i32;
                    let original = raw_items.and_then(|list| {
                        list.iter().find(|entry| {
                            item_slot_number(entry) == Some(slot)
                        })
                    });
                    let (item_id, block_id) = stack_ids(stack);
                    let mut compound = if original.is_some() {
                        item_stack_nbt(
                            item_id,
                            block_id,
                            stack.count as u32,
                            original,
                        )
                    } else {
                        horse_stack_tag(*stack)
                    };
                    compound.set("Slot", Tag::Byte(slot as i8));
                    if stack.damage != 0 {
                        compound.set("Damage", Tag::Int(stack.damage as i32));
                    }
                    compound
                })
                .collect();
            nbt.set(
                "Items",
                Tag::List {
                    elem_type: 10,
                    items,
                },
            );
        } else {
            nbt.remove("Items");
        }
    }
}

/// Noms des 33 effets `MobEffects` 1.20.1, indexés par `Id` − 1.
///
/// `MobEffectInstance.save` écrit l'identifiant **numérique** (`Id`, Int) en
/// 1.20.1 ; ce tableau permet de le relire en clé de registre et de le
/// réécrire sans perte pour les effets connus.
const MOB_EFFECT_IDS: [&str; 33] = [
    "speed",
    "slowness",
    "haste",
    "mining_fatigue",
    "strength",
    "instant_health",
    "instant_damage",
    "jump_boost",
    "nausea",
    "regeneration",
    "resistance",
    "fire_resistance",
    "water_breathing",
    "invisibility",
    "blindness",
    "night_vision",
    "hunger",
    "weakness",
    "poison",
    "wither",
    "health_boost",
    "absorption",
    "saturation",
    "glowing",
    "levitation",
    "luck",
    "unluck",
    "slow_falling",
    "conduit_power",
    "dolphins_grace",
    "bad_omen",
    "hero_of_the_village",
    "darkness",
];

/// `MobEffect` numérique 1.20.1 → clé de registre (`minecraft:weakness`).
/// Les ids inconnus (mods) restent `minecraft:effect_<id>`.
fn mob_effect_name(id: i32) -> String {
    if id >= 1 {
        if let Some(name) = MOB_EFFECT_IDS.get((id - 1) as usize) {
            return format!("minecraft:{name}");
        }
    }
    format!("minecraft:effect_{id}")
}

/// Clé de registre → `MobEffect` numérique 1.20.1 (si connue).
fn mob_effect_id(name: &str) -> Option<i32> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    MOB_EFFECT_IDS
        .iter()
        .position(|candidate| *candidate == short)
        .map(|index| index as i32 + 1)
        .or_else(|| {
            short
                .strip_prefix("effect_")
                .and_then(|id| id.parse::<i32>().ok())
        })
}

/// Lit `ActiveEffects` (`LivingEntity.addAdditionalSaveData`) dans
/// [`Mob::effects`]. Utilisé pour les villageois zombies importés (faiblesse),
/// afin que la pomme dorée puisse démarrer la guérison.
fn apply_active_effects_nbt(raw: &Tag, mob: &mut Mob) {
    let Some(items) = raw.get("ActiveEffects").and_then(Tag::as_list) else {
        return;
    };
    let mut effects = crate::entity::effect::ActiveEffects::default();
    for item in items {
        let id = item
            .get("id")
            .and_then(Tag::as_str)
            .map(|name| {
                let short = name.strip_prefix("minecraft:").unwrap_or(name);
                format!("minecraft:{short}")
            })
            .or_else(|| item.get("Id").and_then(nbt_int).map(mob_effect_name));
        let Some(id) = id else {
            continue;
        };
        effects.add(crate::entity::effect::ActiveEffect {
            id,
            amplifier: item.get("Amplifier").and_then(nbt_int).unwrap_or(0),
            duration: item.get("Duration").and_then(nbt_int).unwrap_or(0),
            ambient: item.get("Ambient").and_then(nbt_bool).unwrap_or(false),
            show_particles: item
                .get("ShowParticles")
                .and_then(nbt_bool)
                .unwrap_or(true),
            show_icon: item.get("ShowIcon").and_then(nbt_bool).unwrap_or(true),
        });
    }
    mob.effects = effects;
}

/// `ZombieVillager.readAdditionalSaveData` : `VillagerData` (déjà lu dans
/// `variants`), `Offers`, `Gossips`, `ConversionTime`, `ConversionPlayer` et
/// `Xp`. L'état complet est conservé pour la fin de conversion.
fn apply_zombie_villager_nbt(raw: &Tag, mob: &mut Mob) {
    let Some(state) = mob.zombie_conversion.as_mut() else {
        return;
    };
    if let Some(data) = raw.get("VillagerData") {
        if let Some(name) = data.get("type").and_then(Tag::as_str) {
            state.villager_type =
                villager_type_name(villager_type_from_name(name)).to_string();
        }
        if let Some(name) = data.get("profession").and_then(Tag::as_str) {
            if let Some(profession) =
                crate::minecraft_data::Profession::from_id(name.strip_prefix("minecraft:").unwrap_or(name))
            {
                state.profession = profession;
            }
        }
        if let Some(level) = data.get("level").and_then(nbt_int) {
            state.level = level.clamp(1, crate::minecraft_data::MAX_VILLAGER_LEVEL as i32) as u8;
        }
    }
    if let Some(offers) = raw.get("Offers") {
        state.trade_offers = Some(offers.clone());
    }
    if let Some(gossips) = raw.get("Gossips") {
        state.gossips = Some(gossips.clone());
    }
    if let Some(xp) = raw.get("Xp").and_then(nbt_int) {
        state.villager_xp = xp;
    }
    apply_active_effects_nbt(raw, mob);
    // `readAdditionalSaveData` démarre la conversion si `ConversionTime > -1`.
    if let Some(time) = raw.get("ConversionTime").and_then(nbt_int) {
        if time > -1 {
            let starter = raw.get("ConversionPlayer").and_then(|tag| match tag {
                Tag::IntArray(values) if values.len() == 4 => {
                    Some([values[0], values[1], values[2], values[3]])
                }
                _ => None,
            });
            if let Some(state) = mob.zombie_conversion.as_mut() {
                state.start(starter, time);
            }
        }
    }
}

/// Écrit `ActiveEffects` depuis [`Mob::effects`] (format `MobEffectInstance`
/// 1.20.1 : `Id` Int, `Amplifier` Byte, `Duration` Int, `Ambient`/
/// `ShowParticles`/`ShowIcon` Byte).
fn write_active_effects_nbt(nbt: &mut Tag, mob: &Mob) {
    let items = mob
        .effects
        .iter()
        .map(|effect| {
            let mut entries = Vec::new();
            if let Some(id) = mob_effect_id(&effect.id) {
                entries.push(("Id".to_string(), Tag::Int(id)));
            } else {
                entries.push(("id".to_string(), Tag::String(effect.id.clone())));
            }
            entries.push((
                "Amplifier".to_string(),
                Tag::Byte(effect.amplifier.clamp(-128, 127) as i8),
            ));
            entries.push(("Duration".to_string(), Tag::Int(effect.duration)));
            entries.push(("Ambient".to_string(), Tag::Byte(effect.ambient as i8)));
            entries.push((
                "ShowParticles".to_string(),
                Tag::Byte(effect.show_particles as i8),
            ));
            entries.push(("ShowIcon".to_string(), Tag::Byte(effect.show_icon as i8)));
            Tag::Compound(entries)
        })
        .collect();
    nbt.set(
        "ActiveEffects",
        Tag::List {
            elem_type: 10,
            items,
        },
    );
}

/// Écrit les données propres à `ZombieVillager` : `VillagerData`, `Xp`,
/// `Gossips`, `Offers` (conservés), `ConversionTime` et `ConversionPlayer`.
fn write_zombie_villager_data(nbt: &mut Tag, mob: &Mob) {
    let Some(state) = mob.zombie_conversion.as_ref() else {
        return;
    };
    // Les champs typés importés (`variants`) gardent la valeur NBT d'origine,
    // y compris une profession `none` que `Profession` du moteur ne représente
    // pas ; l'état de conversion sert de repli pour un zombie natif.
    let villager_type = mob
        .variants
        .villager_type
        .map(villager_type_name)
        .unwrap_or(state.villager_type.as_str());
    let profession = mob
        .variants
        .villager_profession
        .map(|p| p.name())
        .unwrap_or(state.profession.id());
    let level = mob
        .variants
        .villager_level
        .map(villager_level_number)
        .unwrap_or(state.level as u32);
    let mut data = match nbt.get("VillagerData") {
        Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
        _ => Tag::Compound(Vec::new()),
    };
    data.set("type", Tag::String(format!("minecraft:{villager_type}")));
    data.set(
        "profession",
        Tag::String(format!("minecraft:{profession}")),
    );
    data.set("level", Tag::Int(level as i32));
    nbt.set("VillagerData", data);
    nbt.set("Xp", Tag::Int(state.villager_xp));
    if let Some(gossips) = &state.gossips {
        nbt.set("Gossips", gossips.clone());
    }
    if let Some(offers) = &state.trade_offers {
        nbt.set("Offers", offers.clone());
    }
    nbt.set(
        "ConversionTime",
        Tag::Int(if state.converting {
            state.conversion_time
        } else {
            -1
        }),
    );
    if let Some(starter) = state.conversion_starter {
        nbt.set("ConversionPlayer", Tag::IntArray(starter.to_vec()));
    } else {
        nbt.remove("ConversionPlayer");
    }
    write_active_effects_nbt(nbt, mob);
}

/// `AgeableMob`/`Animal`/`TamableAnimal`/`Ocelot` : état d'âge, love mode,
/// apprivoisement et assise (NBT `Age`, `ForcedAge`, `InLove`, `LoveCause`,
/// `Owner`, `Tame`, `Sitting`, `Trusting`). Les valeurs numériques sont lues
/// en Byte/Short/Int/Long (Vanilla écrit Int pour Age/ForcedAge/InLove).
fn apply_breeding_state_nbt(raw: &Tag, mob: &mut Mob) {
    if mob.kind == MobKind::Tadpole {
        // `Tadpole.readAdditionalSaveData` : `Age` (0..24000), champ propre au
        // têtard (ce n'est pas un `AgeableMob`).
        if let Some(age) = raw.get("Age").and_then(nbt_int) {
            mob.tadpole_age = age.clamp(0, crate::entity::mob::TADPOLE_TICKS_TO_FROG);
        }
    } else if let Some(age) = raw.get("Age").and_then(nbt_int) {
        if age < 0 {
            mob.baby = true;
            mob.baby_age = (-age).max(1);
            mob.breed_cooldown = 0;
        } else {
            mob.baby = false;
            mob.baby_age = 0;
            mob.breed_cooldown = age.max(0);
        }
    }
    if let Some(forced) = raw.get("ForcedAge").and_then(nbt_int) {
        mob.forced_age = forced;
    }
    if let Some(in_love) = raw.get("InLove").and_then(nbt_int) {
        mob.in_love = in_love.max(0);
    }
    if let Some(uuid) = raw.get("LoveCause").and_then(uuid_from_nbt) {
        mob.love_cause = Some(uuid);
    }
    match mob.kind {
        MobKind::Wolf | MobKind::Cat | MobKind::Parrot => {
            if let Some(tame) = raw.get("Tame").and_then(nbt_bool) {
                mob.tame = tame;
            }
            if let Some(owner) = raw.get("Owner").and_then(uuid_from_nbt) {
                mob.owner = Some(owner);
                mob.tame = true;
            }
            if let Some(sitting) = raw.get("Sitting").and_then(nbt_bool) {
                mob.sitting = sitting;
                mob.in_sitting_pose = sitting;
            }
            if mob.tame {
                // `CollarColor` par défaut rouge (Wolf/Cat defineSynchedData).
                match mob.kind {
                    MobKind::Wolf => {
                        if mob.variants.wolf_collar.is_none() {
                            mob.variants.wolf_collar = Some(SheepColor::Red);
                        }
                    }
                    MobKind::Cat => {
                        if mob.variants.cat.is_none() {
                            mob.variants.cat = Some(CatVariant::Black);
                        }
                        if mob.variants.cat_collar.is_none() {
                            mob.variants.cat_collar = Some(SheepColor::Red);
                        }
                    }
                    _ => {}
                }
            }
        }
        MobKind::Ocelot => {
            if let Some(trusting) = raw.get("Trusting").and_then(nbt_bool) {
                mob.trusting = trusting;
            }
        }
        _ => {}
    }
}

/// Écrit `Owner`/`Sitting` (TamableAnimal), `Trusting` (Ocelot).
fn write_breeding_state_nbt(nbt: &mut Tag, mob: &Mob) {
    match mob.kind {
        MobKind::Wolf | MobKind::Cat | MobKind::Parrot => {
            if let Some(owner) = mob.owner {
                nbt.set("Owner", Tag::IntArray(owner.to_vec()));
            } else {
                nbt.remove("Owner");
            }
            nbt.set("Sitting", Tag::Byte(mob.sitting as i8));
        }
        MobKind::Ocelot => {
            nbt.set("Trusting", Tag::Byte(mob.trusting as i8));
        }
        _ => {}
    }
}

/// Champs communs d'`Entity` et `Mob` (`Entity.readAdditionalSaveData`
/// l.1692-1703, `Mob.readAdditionalSaveData` l.475-481) : `CustomName`,
/// `CustomNameVisible`, `Silent`, `LeftHanded`, `NoAI`, `Glowing`,
/// `Invulnerable`.
pub fn apply_entity_base_nbt(raw: &Tag, mob: &mut Mob) {
    if let Some(name) = raw.get("CustomName").and_then(Tag::as_str) {
        mob.set_custom_name(Some(crate::minecraft_data::component_plain_text(name)));
    }
    // `Vindicator.readAdditionalSaveData` (Vindicator.java:136-142).
    if raw.get("Johnny").is_some() {
        if let Some(v) = raw.get("Johnny").and_then(nbt_bool) {
            if v && mob.kind == MobKind::Vindicator {
                mob.is_johnny = true;
            }
        }
    }
    // `SpellcasterIllager.readAdditionalSaveData` (l. 33-36).
    if let Some(ticks) = raw.get("SpellTicks").and_then(|t| t.as_i32()) {
        if let Some(st) = mob.evoker.as_mut() {
            st.spell_ticks = ticks.max(0);
        }
    }
    if let Some(flag) = raw.get("CustomNameVisible").and_then(nbt_bool) {
        mob.custom_name_visible = flag;
    }
    if let Some(flag) = raw.get("Silent").and_then(nbt_bool) {
        mob.silent = flag;
    }
    if let Some(flag) = raw.get("LeftHanded").and_then(nbt_bool) {
        mob.left_handed = flag;
    }
    if let Some(flag) = raw.get("NoAI").and_then(nbt_bool) {
        mob.no_ai = flag;
    }
    if let Some(flag) = raw.get("Glowing").and_then(nbt_bool) {
        mob.glowing = flag;
    }
    if let Some(flag) = raw.get("Invulnerable").and_then(nbt_bool) {
        mob.invulnerable = flag;
    }
    // `Entity.readAdditionalSaveData` (`Entity.java:1706`) :
    // `setTicksFrozen(tag.getInt("TicksFrozen"))` (absent → 0).
    mob.ticks_frozen = raw
        .get("TicksFrozen")
        .and_then(nbt_int)
        .unwrap_or(0)
        .clamp(0, crate::entity::breath::TICKS_REQUIRED_TO_FREEZE);
    // `Entity.readAdditionalSaveData` (`Entity.java:1676-1678`) :
    // `setAirSupply(tag.getShort("Air"))` (absent → max de l'espèce).
    if let Some(air) = raw.get("Air").and_then(nbt_int) {
        mob.air_supply = air.clamp(i16::MIN as i32, i16::MAX as i32);
    }
    // `LivingEntity.readAdditionalSaveData` : `Attributes` (liste de
    // compounds `Name`/`Base`/`Modifiers`, filtrés sur les attributs fournis
    // par l'espèce comme `AttributeMap.load`/`getInstance`).
    if let Some(attributes) = raw.get("Attributes") {
        mob.load_attributes_nbt(attributes);
    }
}

/// Remplit [`Mob::variants`] depuis le NBT Java d'une entité **du type du
/// mob**, ainsi que [`Mob::equipment`] (`ArmorItems`/`HandItems`). Appelé par
/// l'import (`app/mobs.rs`) ; ne touche pas au NBT brut, qui reste la source
/// de vérité pour les clés inconnues.
pub fn apply_variant_nbt(raw: &Tag, mob: &mut Mob) {
    // `Entity.readAdditionalSaveData` (`Entity.java:1674`) : `FallDistance`.
    if let Some(distance) = raw.get("FallDistance").and_then(|t| match t {
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        _ => None,
    }) {
        mob.fall_distance = distance.max(0.0);
    }
    apply_entity_base_nbt(raw, mob);
    // L'équipement est commun à tous les types et doit être lu avant les
    // branches de variante (certaines retournent tôt, ex. villageois).
    apply_equipment_nbt(raw, mob);
    apply_horse_nbt(raw, mob);
    apply_breeding_state_nbt(raw, mob);
    if mob.kind == MobKind::Allay {
        if let Some(state) = mob.allay.as_mut() {
            // `InventoryCarrier.readInventoryFromTag` : `SimpleContainer(1)`
            // lit `Inventory` (liste `ItemStack.save`, `addItem` empile).
            if let Some(inventory) = read_inventory_list(raw, 1) {
                state.inventory = inventory
                    .into_iter()
                    .find(|stack| !stack.is_empty());
            }
            // `Allay.readAdditionalSaveData` : `DuplicationCooldown`,
            // `CanDuplicate` (défaut vrai).
            if let Some(value) = raw.get("DuplicationCooldown").and_then(nbt_int) {
                state.duplication_cooldown = value;
            }
            if let Some(flag) = raw.get("CanDuplicate").and_then(nbt_bool) {
                state.can_duplicate = flag;
            }
        }
    }
    if mob.kind == MobKind::Piglin {
        // `Piglin.readAdditionalSaveData` → `InventoryCarrier` :
        // `SimpleContainer(8)` des objets portés/troc.
        if let Some(inventory) =
            read_inventory_list(raw, crate::entity::mob::PIGLIN_INVENTORY_SIZE)
        {
            mob.ai.piglin_inventory = inventory;
        }
    }
    if mob.kind == MobKind::Goat {
        // `Goat.readAdditionalSaveData` : `IsScreamingGoat`.
        if let Some(flag) = raw.get("IsScreamingGoat").and_then(nbt_bool) {
            if let Some(st) = mob.goat.as_mut() {
                st.screaming = flag;
            }
        }
    }
    if mob.kind == MobKind::Fox {
        // `Fox.readAdditionalSaveData` (Fox.java:391-394) : liste `Trusted`
        // d'UUID (IntArray), au plus deux emplacements.
        if let Some(Tag::List { items, .. }) = raw.get("Trusted") {
            for item in items {
                if let Some(uuid) = uuid_from_nbt(item) {
                    if mob.fox_trusted[0].is_none() || mob.fox_trusted[1].is_none() {
                        mob.fox_add_trusted(uuid);
                    }
                }
            }
        }
    }
    let v = &mut mob.variants;
    match mob.kind {
        MobKind::Cat => {
            if let Some(tag) = raw.get("variant") {
                v.cat = cat_variant_from_tag(tag);
            }
            if let Some(color) = raw.get("CollarColor").and_then(dye_from_tag) {
                v.cat_collar = Some(color);
            }
        }
        MobKind::Wolf => {
            if let Some(color) = raw.get("CollarColor").and_then(dye_from_tag) {
                v.wolf_collar = Some(color);
            }
        }
        MobKind::Sheep => {
            if let Some(sheared) = raw.get("Sheared").and_then(nbt_bool) {
                v.sheep_sheared = Some(sheared);
            }
            if let Some(color) = raw.get("Color").and_then(dye_from_tag) {
                v.sheep_color = Some(color);
            }
        }
        MobKind::Horse | MobKind::SkeletonHorse | MobKind::ZombieHorse => {
            let variant = raw
                .get("Variant")
                .or_else(|| raw.get("HorseType"))
                .and_then(nbt_int);
            if let Some(packed) = variant {
                v.horse_color = horse_color_by_id(packed & 255);
                v.horse_marking = horse_marking_by_id((packed >> 8) & 255);
            }
            let armor = raw
                .get("ArmorItem")
                .or_else(|| {
                    raw.get("ArmorItems")
                        .and_then(Tag::as_list)
                        .and_then(|list| list.get(2))
                })
                .and_then(|stack| stack.get("id"))
                .and_then(Tag::as_str)
                .and_then(horse_armor_from_item);
            if armor.is_some() {
                v.horse_armor = armor;
            }
        }
        MobKind::Parrot => {
            if let Some(id) = raw.get("Variant").and_then(nbt_int) {
                v.parrot = parrot_by_id(id);
            }
        }
        MobKind::Axolotl => {
            if let Some(id) = raw.get("Variant").and_then(nbt_int) {
                v.axolotl = axolotl_by_id(id);
            }
        }
        MobKind::TropicalFish => {
            if let Some(packed) = raw.get("Variant").and_then(nbt_int) {
                v.tropical_fish = Some(tropical_fish_from_packed(packed));
            }
        }
        MobKind::Fox => {
            if let Some(name) = raw.get("Type").and_then(Tag::as_str) {
                v.fox = Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
                    "snow" => FoxVariant::Snow,
                    _ => FoxVariant::Red,
                });
            }
            if let Some(sleeping) = raw.get("Sleeping").and_then(nbt_bool) {
                v.fox_sleeping = Some(sleeping);
            }
            if let Some(sitting) = raw.get("Sitting").and_then(nbt_bool) {
                mob.sitting = sitting;
                mob.in_sitting_pose = sitting;
            }
            if let Some(crouching) = raw.get("Crouching").and_then(nbt_bool) {
                if let Some(st) = mob.fox_anim.as_mut() {
                    st.crouching = crouching;
                }
            }
            // `Fox.setTargetGoals()` (Fox.java:316-330 + l. 398) : le
            // `targetSelector` dépend de la variante.
            mob.fox_refresh_target_selector();
        }
        MobKind::Turtle => {
            // `Turtle.readAdditionalSaveData` : `HomePosX/Y/Z`, `HasEgg`,
            // `TravelPosX/Y/Z`.
            if let (Some(x), Some(y), Some(z)) = (
                raw.get("HomePosX").and_then(nbt_int),
                raw.get("HomePosY").and_then(nbt_int),
                raw.get("HomePosZ").and_then(nbt_int),
            ) {
                mob.turtle_set_home_pos([x, y, z]);
            }
            if let (Some(x), Some(y), Some(z)) = (
                raw.get("TravelPosX").and_then(nbt_int),
                raw.get("TravelPosY").and_then(nbt_int),
                raw.get("TravelPosZ").and_then(nbt_int),
            ) {
                mob.turtle_set_travel_pos([x, y, z]);
            }
            if let Some(has_egg) = raw.get("HasEgg").and_then(nbt_bool) {
                mob.turtle_set_has_egg(has_egg);
            }
        }
        MobKind::Rabbit => {
            if let Some(id) = raw.get("RabbitType").and_then(nbt_int) {
                v.rabbit = rabbit_by_id(id);
                mob.rabbit_refresh_variant_goals();
            }
            // `Rabbit.readAdditionalSaveData` : `MoreCarrotTicks`.
            if let Some(ticks) = raw.get("MoreCarrotTicks").and_then(nbt_int) {
                mob.more_carrot_ticks = ticks.max(0);
            }
        }
        MobKind::Dolphin => {
            // `Dolphin.addAdditionalSaveData` : `TreasurePosX/Y/Z`, `GotFish`,
            // `Moistness` (2400 par défaut capturé par `DolphinState::new`).
            if let Some(st) = mob.dolphin.as_mut() {
                let tx = raw.get("TreasurePosX").and_then(nbt_int).unwrap_or(0);
                let ty = raw.get("TreasurePosY").and_then(nbt_int).unwrap_or(0);
                let tz = raw.get("TreasurePosZ").and_then(nbt_int).unwrap_or(0);
                st.treasure_pos = [tx, ty, tz];
                if let Some(got) = raw.get("GotFish").and_then(nbt_bool) {
                    st.got_fish = got;
                }
                if let Some(m) = raw.get("Moistness").and_then(nbt_int) {
                    st.moistness_level = m;
                }
            }
        }
        MobKind::Llama | MobKind::TraderLlama => {
            if let Some(id) = raw.get("Variant").and_then(nbt_int) {
                v.llama_color = llama_color_by_id(id);
            }
            if let Some(decor) = raw
                .get("DecorItem")
                .and_then(|stack| stack.get("id"))
                .and_then(Tag::as_str)
                .and_then(llama_decor_from_item)
            {
                v.llama_decor = Some(decor);
            }
            v.llama_trader = Some(mob.kind == MobKind::TraderLlama);
        }
        MobKind::Mooshroom => {
            if let Some(name) = raw.get("Type").and_then(Tag::as_str) {
                v.mooshroom = Some(MooshroomVariant::from_name(name));
            }
            // `MushroomCow.readAdditionalSaveData` : `EffectId` (MobEffect.byId,
            // id inconnu → null) et `EffectDuration`.
            if let Some(id) = raw.get("EffectId").and_then(nbt_int) {
                if crate::minecraft_data::mob_effect_name(id).is_some() {
                    v.mooshroom_effect_id = Some(id);
                }
            }
            if let Some(duration) = raw.get("EffectDuration").and_then(nbt_int) {
                v.mooshroom_effect_duration = duration;
            }
        }
        MobKind::Frog => {
            if let Some(name) = raw.get("variant").and_then(Tag::as_str) {
                if let Some(variant) = crate::entity::drops::FrogVariant::from_name(name) {
                    if let Some(st) = mob.frog.as_mut() {
                        st.variant = variant;
                    }
                }
            }
        }
        MobKind::Camel => {
            // `Camel.readAdditionalSaveData` : `LastPoseTick` (négatif = assis).
            let tick = raw.get("LastPoseTick").and_then(|tag| match tag {
                Tag::Long(v) => Some(*v),
                Tag::Int(v) => Some(*v as i64),
                _ => None,
            });
            if let (Some(tick), Some(st)) = (tick, mob.camel.as_mut()) {
                st.last_pose_change_tick = tick;
            }
        }
        MobKind::Panda => {
            // `Panda.readAdditionalSaveData` : `MainGene`/`HiddenGene`.
            if let Some(name) = raw.get("MainGene").and_then(Tag::as_str) {
                v.panda_main_gene = Some(PandaGene::by_name(name));
            }
            if let Some(name) = raw.get("HiddenGene").and_then(Tag::as_str) {
                v.panda_hidden_gene = Some(PandaGene::by_name(name));
            }
        }
        MobKind::Shulker => {
            // `Shulker.readAdditionalSaveData` (Shulker.java:158-166) :
            // `AttachFace` (byte `Direction.get3DDataValue`), `Peek` (byte,
            // 0..=100), `Color` (byte `DyeColor`, 16 = incolore).
            if let Some(st) = mob.shulker.as_mut() {
                if let Some(value) = raw.get("AttachFace").and_then(nbt_int) {
                    st.attach_face =
                        crate::entity::decoration::face_from_3d_data(value as i8);
                }
                if let Some(value) = raw.get("Peek").and_then(nbt_int) {
                    st.raw_peek = value.clamp(0, 100);
                }
                if raw.get("Color").is_some() {
                    st.color = raw.get("Color").and_then(dye_from_tag);
                }
            }
        }

        MobKind::Villager | MobKind::ZombieVillager => {
            if let Some(data) = raw.get("VillagerData") {
                if let Some(name) = data.get("type").and_then(Tag::as_str) {
                    v.villager_type = Some(villager_type_from_name(name));
                }
                if let Some(name) = data.get("profession").and_then(Tag::as_str) {
                    v.villager_profession = Some(crate::entity::mob::villager_profession(name));
                }
                if let Some(level) = data.get("level").and_then(nbt_int) {
                    v.villager_level = Some(VillagerLevel::from_level(level.clamp(0, 255) as u8));
                }
            }
        }
        _ => {}
    }
    if mob.kind == MobKind::ZombieVillager {
        apply_zombie_villager_nbt(raw, mob);
    }
    if mob.kind == MobKind::Shulker {
        mob.resync_shulker_covered_armor();
    }
    // `Bucketable` (`AbstractFish`, `Axolotl` ; le têtard renvoie toujours
    // vrai) : `FromBucket`.
    if matches!(
        mob.kind,
        MobKind::Cod
            | MobKind::Salmon
            | MobKind::TropicalFish
            | MobKind::Pufferfish
            | MobKind::Axolotl
            | MobKind::Tadpole
    ) {
        if let Some(from_bucket) = raw.get("FromBucket").and_then(nbt_bool) {
            mob.from_bucket = from_bucket;
        }
        if mob.kind == MobKind::Tadpole {
            mob.from_bucket = true;
        }
        if mob.kind == MobKind::Axolotl {
            if let Some(cd) = raw.get("HuntingCooldown").and_then(nbt_int) {
                if let Some(st) = mob.axolotl.as_mut() {
                    st.hunting_cooldown = cd.max(0);
                }
            }
        }
    }
}

/// Espèce d'un œuf de spawn d'après son `EntityTag` (`SpawnEggItem.getType` :
/// `EntityTag.id` s'il désigne un type d'entité du registre, sinon l'espèce
/// par défaut de l'œuf). Un `id` non-mob (ou inconnu) retombe sur l'œuf.
pub fn entity_tag_mob_kind(default: MobKind, entity_tag: Option<&Tag>) -> MobKind {
    entity_tag
        .and_then(|tag| tag.get("id"))
        .and_then(Tag::as_str)
        .and_then(|id| {
            let name = id.strip_prefix("minecraft:").unwrap_or(id);
            MobKind::from_name(name)
        })
        .unwrap_or(default)
}

/// `EntityType.updateCustomEntityTag` pour un mob fraîchement créé : applique
/// les champs de l'`EntityTag` (nom, drapeaux, âge, variantes, équipement,
/// santé…) sans toucher à la position ni à l'UUID. Les clés inconnues sont
/// ignorées (le NBT brut reste conservé côté pile).
pub fn apply_entity_tag_to_mob(raw: &Tag, mob: &mut Mob) {
    if raw.as_compound().is_none() {
        return;
    }
    apply_variant_nbt(raw, mob);
    // `LivingEntity.readAdditionalSaveData` : `Health` (absent = PV maximaux,
    // valeur négative/absente bornée aux PV maximaux comme `setHealth`).
    if let Some(health) = raw.get("Health").and_then(tag_f32_value) {
        let max = mob.max_health();
        mob.health = if health > 0.0 {
            health.min(max)
        } else {
            max
        };
    }
    if let Some(flag) = raw.get("NoGravity").and_then(nbt_bool) {
        mob.no_gravity = flag;
    }
    if let Some(flag) = raw.get("PersistenceRequired").and_then(nbt_bool) {
        mob.persistence_required = flag;
    }
}

/// Écrit les clés de variante connues dans `nbt`. Avec `fill_defaults`, les
/// valeurs Vanilla par défaut sont écrites pour le type du mob (templates de
/// mobs générés) ; sinon seuls les champs explicitement portés par le mob sont
/// réécrits, ce qui **préserve** les clés inconnues du NBT importé.
fn write_variant_tags(nbt: &mut Tag, mob: &Mob, fill_defaults: bool) {
    let v = &mob.variants;
    match mob.kind {
        MobKind::Cat => {
            let cat = v.cat.or(fill_defaults.then_some(CatVariant::Black));
            if let Some(cat) = cat {
                nbt.set("variant", Tag::String(format!("minecraft:{}", cat.name())));
            }
            let collar = v
                .cat_collar
                .or_else(|| mob.tame.then_some(SheepColor::Red))
                .or(fill_defaults.then_some(SheepColor::Red));
            if let Some(collar) = collar {
                nbt.set("CollarColor", Tag::Byte(dye_id(collar)));
            }
        }
        MobKind::Wolf => {
            let collar = v
                .wolf_collar
                .or_else(|| mob.tame.then_some(SheepColor::Red))
                .or(fill_defaults.then_some(SheepColor::Red));
            if let Some(collar) = collar {
                nbt.set("CollarColor", Tag::Byte(dye_id(collar)));
            }
        }
        MobKind::Sheep => {
            if let Some(sheared) = v.sheep_sheared.or(fill_defaults.then_some(false)) {
                nbt.set("Sheared", Tag::Byte(sheared as i8));
            }
            if let Some(color) = v.sheep_color.or(fill_defaults.then_some(SheepColor::White)) {
                nbt.set("Color", Tag::Byte(dye_id(color)));
            }
        }
        MobKind::SnowGolem => {
            if fill_defaults || v.snow_golem_pumpkin.is_some() {
                nbt.set(
                    "Pumpkin",
                    Tag::Byte(v.snow_golem_pumpkin.unwrap_or(true) as i8),
                );
            }
        }
        MobKind::Horse | MobKind::SkeletonHorse | MobKind::ZombieHorse => {
            if fill_defaults || v.horse_color.is_some() || v.horse_marking.is_some() {
                let color = v.horse_color.unwrap_or_default();
                let marking = v.horse_marking.unwrap_or_default();
                let color_id = HorseColor::ALL
                    .iter()
                    .position(|c| *c == color)
                    .unwrap_or(0) as i32;
                let marking_id = HorseMarking::ALL
                    .iter()
                    .position(|m| *m == marking)
                    .unwrap_or(0) as i32;
                nbt.set("Variant", Tag::Int(color_id | marking_id << 8));
            }
            // `Horse.addAdditionalSaveData` écrit `ArmorItem` à la racine ;
            // le compound d'origine (tag inconnu) est conservé. Pas d'armure
            // par défaut : un cheval Vanilla généré est nu.
            if let Some(armor) = v.horse_armor {
                let mut stack = match nbt.get("ArmorItem") {
                    Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
                    _ => Tag::Compound(vec![]),
                };
                stack.set("id", Tag::String(horse_armor_item(armor).to_string()));
                stack.set("Count", Tag::Byte(1));
                nbt.set("ArmorItem", stack);
            } else {
                // Armure retirée : supprimer `ArmorItem` **si** l'id d'origine
                // est une armure de cheval connue (un item moddé/inconnu reste
                // intact, faute d'état moteur qui le contredise).
                let known_armor = nbt
                    .get("ArmorItem")
                    .and_then(|stack| stack.get("id"))
                    .and_then(Tag::as_str)
                    .is_some_and(|id| horse_armor_from_item_name(id).is_some());
                if known_armor {
                    nbt.remove("ArmorItem");
                }
            }
        }
        MobKind::Parrot => {
            if fill_defaults || v.parrot.is_some() {
                let id = ParrotVariant::ALL
                    .iter()
                    .position(|p| Some(*p) == v.parrot)
                    .unwrap_or(0) as i32;
                nbt.set("Variant", Tag::Int(id));
            }
        }
        MobKind::Axolotl => {
            if fill_defaults || v.axolotl.is_some() {
                let id = AxolotlVariant::ALL
                    .iter()
                    .position(|a| Some(*a) == v.axolotl)
                    .unwrap_or(0) as i32;
                nbt.set("Variant", Tag::Int(id));
            }
            if let Some(cd) = mob
                .axolotl
                .as_ref()
                .map(|st| st.hunting_cooldown)
                .filter(|cd| *cd > 0)
            {
                nbt.set("HuntingCooldown", Tag::Long(cd as i64));
            } else if fill_defaults {
                nbt.remove("HuntingCooldown");
            }
        }
        MobKind::TropicalFish => {
            if fill_defaults || v.tropical_fish.is_some() {
                let packed = v
                    .tropical_fish
                    .map(|fish| tropical_fish_packed(&fish))
                    .unwrap_or(0);
                nbt.set("Variant", Tag::Int(packed));
            }
        }
        MobKind::Fox => {
            if fill_defaults || v.fox.is_some() {
                let name = match v.fox.unwrap_or_default() {
                    FoxVariant::Red => "red",
                    FoxVariant::Snow => "snow",
                };
                nbt.set("Type", Tag::String(name.to_string()));
            }
            // `Fox.addAdditionalSaveData` (Fox.java:369-376) : `Trusted`
            // (liste de ByteArray/IntArray d'UUID) et `Sleeping`.
            let trusted: Vec<Tag> = mob
                .fox_trusted_uuids()
                .into_iter()
                .map(|u| Tag::IntArray(u.to_vec()))
                .collect();
            if fill_defaults || !trusted.is_empty() {
                nbt.set(
                    "Trusted",
                    Tag::List {
                        elem_type: 11,
                        items: trusted,
                    },
                );
            } else {
                nbt.remove("Trusted");
            }
            if let Some(sleeping) = v.fox_sleeping.or(fill_defaults.then_some(false)) {
                nbt.set("Sleeping", Tag::Byte(sleeping as i8));
            }
            if fill_defaults || mob.sitting {
                nbt.set("Sitting", Tag::Byte(mob.sitting as i8));
            }
            if let Some(st) = mob.fox_anim.as_ref() {
                if fill_defaults || st.crouching {
                    nbt.set("Crouching", Tag::Byte(st.crouching as i8));
                }
            }
        }
        MobKind::Turtle => {
            if let Some(st) = mob.turtle.as_ref() {
                if fill_defaults || st.has_egg {
                    nbt.set("HasEgg", Tag::Byte(st.has_egg as i8));
                }
                if fill_defaults || st.home_pos != [0, 0, 0] {
                    nbt.set("HomePosX", Tag::Int(st.home_pos[0]));
                    nbt.set("HomePosY", Tag::Int(st.home_pos[1]));
                    nbt.set("HomePosZ", Tag::Int(st.home_pos[2]));
                }
                if fill_defaults || st.travel_pos != [0, 0, 0] {
                    nbt.set("TravelPosX", Tag::Int(st.travel_pos[0]));
                    nbt.set("TravelPosY", Tag::Int(st.travel_pos[1]));
                    nbt.set("TravelPosZ", Tag::Int(st.travel_pos[2]));
                }
            }
        }
        MobKind::Rabbit => {
            if fill_defaults || v.rabbit.is_some() {
                let id = rabbit_id(v.rabbit.unwrap_or_default());
                nbt.set("RabbitType", Tag::Int(id));
            }
            if fill_defaults || mob.more_carrot_ticks != 0 {
                nbt.set("MoreCarrotTicks", Tag::Int(mob.more_carrot_ticks));
            }
        }
        MobKind::Dolphin => {
            if fill_defaults || mob.dolphin.is_some() {
                let (tx, ty, tz, got, moist) = mob
                    .dolphin
                    .as_ref()
                    .map(|st| {
                        (
                            st.treasure_pos[0],
                            st.treasure_pos[1],
                            st.treasure_pos[2],
                            st.got_fish,
                            st.moistness_level,
                        )
                    })
                    .unwrap_or((0, 0, 0, false, crate::entity::mob::DOLPHIN_TOTAL_MOISTNESS));
                nbt.set("TreasurePosX", Tag::Int(tx));
                nbt.set("TreasurePosY", Tag::Int(ty));
                nbt.set("TreasurePosZ", Tag::Int(tz));
                nbt.set("GotFish", Tag::Byte(got as i8));
                nbt.set("Moistness", Tag::Int(moist));
            }
        }
        MobKind::Shulker => {
            // `Shulker.addAdditionalSaveData` (Shulker.java:168-176) :
            // `AttachFace`/`Peek`/`Color` toujours écrits (Color 16 si nul).
            let st = mob.shulker.as_ref();
            let face = st
                .map(|s| s.attach_face)
                .unwrap_or(crate::world::chunk::Face::Down);
            let peek = st.map(|s| s.raw_peek).unwrap_or(0).clamp(0, 100);
            let color = st.and_then(|s| s.color);
            nbt.set(
                "AttachFace",
                Tag::Byte(crate::entity::decoration::face_3d_data(face)),
            );
            nbt.set("Peek", Tag::Byte(peek as i8));
            nbt.set(
                "Color",
                Tag::Byte(color.map(dye_id).unwrap_or(16)),
            );
        }
        MobKind::Llama | MobKind::TraderLlama => {
            // `Llama.addAdditionalSaveData` (Llama.java:94-101) : `Strength`
            // toujours écrit (`getStrength()`, 1..=5).
            nbt.set("Strength", Tag::Int(mob.llama_strength()));
            if fill_defaults || v.llama_color.is_some() {
                let id = LlamaColor::ALL
                    .iter()
                    .position(|c| Some(*c) == v.llama_color)
                    .unwrap_or(0) as i32;
                nbt.set("Variant", Tag::Int(id));
            }
            let decor = v
                .llama_decor
                .or_else(|| (mob.kind == MobKind::TraderLlama).then_some(LlamaDecor::Trader));
            if let Some(item) = decor.and_then(llama_decor_item) {
                let mut stack = match nbt.get("DecorItem") {
                    Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
                    _ => Tag::Compound(vec![]),
                };
                stack.set("id", Tag::String(item));
                stack.set("Count", Tag::Byte(1));
                nbt.set("DecorItem", stack);
            } else {
                // Tapis retiré : ne supprimer que si l'id d'origine est un
                // décor de lama Vanilla connu.
                let known = nbt
                    .get("DecorItem")
                    .and_then(|stack| stack.get("id"))
                    .and_then(Tag::as_str)
                    .is_some_and(|id| llama_decor_from_item(id).is_some());
                if known {
                    nbt.remove("DecorItem");
                }
            }
        }
        MobKind::Mooshroom => {
            if fill_defaults || v.mooshroom.is_some() {
                nbt.set(
                    "Type",
                    Tag::String(v.mooshroom.unwrap_or_default().name().to_string()),
                );
            }
            // `MushroomCow.addAdditionalSaveData` : `EffectId`/`EffectDuration`
            // écrits seulement quand `effect != null`.
            if let Some(id) = v.mooshroom_effect_id {
                nbt.set("EffectId", Tag::Int(id));
                nbt.set("EffectDuration", Tag::Int(v.mooshroom_effect_duration));
            } else {
                nbt.remove("EffectId");
                nbt.remove("EffectDuration");
            }
        }
        MobKind::Panda => {
            if fill_defaults || v.panda_main_gene.is_some() {
                nbt.set(
                    "MainGene",
                    Tag::String(
                        v.panda_main_gene
                            .unwrap_or_default()
                            .name()
                            .to_string(),
                    ),
                );
            }
            if fill_defaults || v.panda_hidden_gene.is_some() {
                nbt.set(
                    "HiddenGene",
                    Tag::String(
                        v.panda_hidden_gene
                            .unwrap_or_default()
                            .name()
                            .to_string(),
                    ),
                );
            }
        }
        MobKind::Goat => {
            if fill_defaults || mob.goat.is_some() {
                let screaming = mob.goat.as_ref().is_some_and(|g| g.screaming);
                nbt.set("IsScreamingGoat", Tag::Byte(screaming as i8));
            }
        }
        MobKind::Frog => {
            if fill_defaults || mob.frog.is_some() {
                let variant = mob
                    .frog
                    .as_ref()
                    .map(|st| st.variant)
                    .unwrap_or_default();
                nbt.set(
                    "variant",
                    Tag::String(format!("minecraft:{}", variant.name())),
                );
            }
        }
        MobKind::Camel => {
            if fill_defaults || mob.camel.is_some() {
                let tick = mob
                    .camel
                    .as_ref()
                    .map_or(947, |st| st.last_pose_change_tick);
                nbt.set("LastPoseTick", Tag::Long(tick));
            }
        }
        _ => {}
    }
    // `AbstractFish`/`Axolotl` écrivent toujours `FromBucket` dans
    // `addAdditionalSaveData` (le têtard hérite d'`AbstractFish`).
    if matches!(
        mob.kind,
        MobKind::Cod
            | MobKind::Salmon
            | MobKind::TropicalFish
            | MobKind::Pufferfish
            | MobKind::Axolotl
            | MobKind::Tadpole
    ) {
        let from_bucket = mob.from_bucket || mob.kind == MobKind::Tadpole;
        nbt.set("FromBucket", Tag::Byte(from_bucket as i8));
    }
}

/// Réécrit un slot d'équipement depuis l'état moteur.
///
/// - slot vide : `{}` Vanilla (ou le compound d'origine pour un item inconnu) ;
/// - item connu : `item_stack_nbt` préserve le compound d'origine quand l'id
///   n'a pas changé (enchantements, `display`, `Trim`, clés inconnues…), puis
///   [`write_item_meta`] applique les métadonnées typées en conservant les
///   champs inconnus.
fn equipped_item_tag(item: &EquippedItem) -> Tag {
    if item.stack.is_empty() {
        // Item Java inconnu du registre : NBT d'origine réémis à l'identique.
        if let Some(raw) = &item.raw {
            return raw.clone();
        }
        return Tag::Compound(vec![]);
    }
    let block_id = if item.stack.item {
        crate::minecraft_data::item_block_item_of(item.stack.id).unwrap_or(0)
    } else {
        item.stack.id
    };
    let item_id = if item.stack.item {
        item.stack.id
    } else {
        crate::minecraft_data::item_for_block(item.stack.id)
            .or_else(|| {
                let name = crate::minecraft_data::block_name(item.stack.id);
                if name.is_empty() || name == "?" {
                    None
                } else {
                    crate::minecraft_data::item_id_by_name(name)
                        .and_then(|id| u16::try_from(id).ok())
                }
            })
            .unwrap_or(0)
    };
    let mut stack = item_stack_nbt(
        item_id,
        block_id,
        item.stack.count as u32,
        item.raw.as_ref(),
    );
    let meta = item.meta.clone().or_else(|| {
        (item.stack.damage != 0).then(|| crate::minecraft_data::ItemMeta {
            damage: item.stack.damage as i32,
            ..Default::default()
        })
    });
    if let Some(meta) = meta {
        write_item_meta(&mut stack, &meta);
    }
    stack
}

/// Écrit `ArmorItems`/`HandItems` + chances de drop depuis
/// [`Mob::equipment`]. `fill_defaults` = mob généré (aucun `raw`). Pour un
/// import dont l'équipement n'a pas été chargé, les listes brutes restent
/// intactes (aucune perte).
fn write_equipment_tags(nbt: &mut Tag, mob: &Mob, fill_defaults: bool) {
    let eq = &mob.equipment;
    if !fill_defaults && !eq.from_java {
        return;
    }
    let armor = eq.armor_slots().map(equipped_item_tag);
    let hands = eq.hand_slots().map(equipped_item_tag);
    nbt.set(
        "ArmorItems",
        Tag::List {
            elem_type: 10,
            items: armor.to_vec(),
        },
    );
    nbt.set(
        "HandItems",
        Tag::List {
            elem_type: 10,
            items: hands.to_vec(),
        },
    );
    nbt.set(
        "ArmorDropChances",
        Tag::List {
            elem_type: 5,
            items: eq
                .armor_drop_chances
                .iter()
                .map(|chance| Tag::Float(*chance))
                .collect(),
        },
    );
    nbt.set(
        "HandDropChances",
        Tag::List {
            elem_type: 5,
            items: eq
                .hand_drop_chances
                .iter()
                .map(|chance| Tag::Float(*chance))
                .collect(),
        },
    );
}

/// NBT d'un mob ; `raw` cloné puis `Pos`/`Motion`/`Rotation`/`Health`/
/// `OnGround`/`Age`/`InLove` (+ `Size` pour Slime/MagmaCube) réécrits.
/// `ArmorItems`/`HandItems` + chances de drop sont réécrits depuis
/// [`Mob::equipment`] si l'équipement a été chargé (`apply_equipment_nbt`) ou
/// pour un mob généré ; sinon les listes brutes restent intactes.
/// `CustomName`/`PersistenceRequired`/`Brain`/`Attributes` restent intacts.
///
/// Villageois : `VillagerData` et `Xp` sont réécrits depuis l'état moteur
/// (profession/niveau/XP/type), les autres clés étant préservées. Boss
/// (`ender_dragon`/`wither`) : les tags de phase (`DragonPhase`,
/// `DragonDeathTime`, `Invul`…) ne sont jamais supprimés ; le moteur n'écrit
/// que `Health`/`Pos`/`Motion`/`Rotation`, donc aucune duplication d'XP ou de
/// butin n'est introduite par l'export.
pub fn mob_entity_nbt(raw: Option<&Tag>, uuid: [i32; 4], mob: &Mob) -> Tag {
    let mut nbt = entity_base(raw, mob.kind.name(), uuid);
    nbt.set(
        "Pos",
        pos_tag(mob.position.x, mob.position.y, mob.position.z),
    );
    nbt.set(
        "Motion",
        motion_tag(mob.velocity.x, mob.velocity.y, mob.velocity.z),
    );
    nbt.set(
        "Rotation",
        rotation_tag(engine_yaw_to_java(mob.yaw), mob.head_pitch),
    );
    nbt.set("Health", Tag::Float(mob.health));
    // `LivingEntity.addAdditionalSaveData` : `Attributes` (`AttributeMap.save`
    // écrit les instances créées — liste vide si aucune).
    nbt.set("Attributes", mob.attributes.to_nbt());
    nbt.set("OnGround", Tag::Byte(mob.on_ground as i8));
    // `Entity.addAdditionalSaveData` (`Entity.java:1586`).
    nbt.set("FallDistance", Tag::Float(mob.fall_distance));
    // `Entity.saveWithoutId` (`Entity.java:1588`) : `Air` en Short.
    nbt.set(
        "Air",
        Tag::Short(mob.air_supply.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    // `Entity.saveWithoutId` (`Entity.java:1613-1617`) : `TicksFrozen` écrit
    // seulement s'il est strictement positif.
    if mob.ticks_frozen > 0 {
        nbt.set("TicksFrozen", Tag::Int(mob.ticks_frozen));
    } else {
        nbt.remove("TicksFrozen");
    }
    // `Mob.addAdditionalSaveData` (Mob.java:359-362).
    nbt.set("CanPickUpLoot", Tag::Byte(mob.can_pick_up_loot as i8));
    nbt.set("PersistenceRequired", Tag::Byte(mob.persistence_required as i8));
    // `Entity.addAdditionalSaveData` (`Entity.java:1593-1603`) : `CustomName`
    // (composant JSON), `CustomNameVisible`/`Silent` seulement si vrais ;
    // `Mob.addAdditionalSaveData` (`Mob.java:418-428`) : `LeftHanded` toujours,
    // `NoAI` seulement si vrai.
    if let Some(name) = &mob.custom_name {
        let preserve_raw = raw
            .and_then(|r| r.get("CustomName"))
            .and_then(Tag::as_str)
            .is_some_and(|existing| {
                crate::minecraft_data::component_plain_text(existing) == *name
            });
        if !preserve_raw {
            nbt.set(
                "CustomName",
                Tag::String(crate::minecraft_data::component_json_text(name)),
            );
        }
    }
    if mob.custom_name_visible {
        nbt.set("CustomNameVisible", Tag::Byte(1));
    } else {
        nbt.remove("CustomNameVisible");
    }
    if mob.silent {
        nbt.set("Silent", Tag::Byte(1));
    } else {
        nbt.remove("Silent");
    }
    nbt.set("LeftHanded", Tag::Byte(mob.left_handed as i8));
    if mob.no_ai {
        nbt.set("NoAI", Tag::Byte(1));
    } else {
        nbt.remove("NoAI");
    }
    // `Vindicator.addAdditionalSaveData` (Vindicator.java:116-122) et
    // `SpellcasterIllager.addAdditionalSaveData` (l. 38-41).
    if mob.is_johnny {
        nbt.set("Johnny", Tag::Byte(1));
    } else {
        nbt.remove("Johnny");
    }
    if let Some(st) = mob.evoker.as_ref() {
        nbt.set("SpellTicks", Tag::Int(st.spell_ticks));
    }
    // `Entity.addAdditionalSaveData` : `Glowing` / `Invulnerable` seulement
    // s'ils sont vrais.
    if mob.glowing {
        nbt.set("Glowing", Tag::Byte(1));
    } else {
        nbt.remove("Glowing");
    }
    if mob.invulnerable {
        nbt.set("Invulnerable", Tag::Byte(1));
    } else {
        nbt.remove("Invulnerable");
    }
    nbt.set(
        "Age",
        Tag::Int(if mob.kind == MobKind::Tadpole {
            mob.tadpole_age
        } else {
            mob_age(mob)
        }),
    );
    nbt.set("ForcedAge", Tag::Int(mob.forced_age));
    nbt.set(
        "InLove",
        Tag::Int(mob.in_love.clamp(0, i32::MAX)),
    );
    if let Some(cause) = mob.love_cause {
        nbt.set("LoveCause", Tag::IntArray(cause.to_vec()));
    } else {
        nbt.remove("LoveCause");
    }
    if matches!(mob.kind, MobKind::Slime | MobKind::MagmaCube) {
        nbt.set("Size", Tag::Int(mob.size));
        // `Slime.addAdditionalSaveData` (Slime.java:98-99) : `putBoolean("wasOnGround", ...)`.
        if let Some(st) = mob.slime.as_ref() {
            nbt.set("wasOnGround", Tag::Byte(st.was_on_ground as i8));
        }
    }
    // Variantes : jamais réécrites pour un import sans donnée typée (les clés
    // inconnues du `raw` restent intactes) ; valeurs Vanilla par défaut pour
    // un mob généré (`raw == None`, cf. `new_mob_nbt`).
    write_variant_tags(&mut nbt, mob, raw.is_none());
    // Équipement : listes vides/chances Vanilla pour un mob généré, ou
    // réécriture depuis l'état moteur si l'import les a chargées.
    write_equipment_tags(&mut nbt, mob, raw.is_none());
    // Cheval (`AbstractHorse`/`AbstractChestedHorse`) : `Tame`, `Owner`,
    // `SaddleItem`, `ArmorItem`, `ChestedHorse`, `Items`.
    write_horse_tags(&mut nbt, mob);
    // TamableAnimal (`Owner`/`Sitting`) et Ocelot (`Trusting`).
    write_breeding_state_nbt(&mut nbt, mob);
    // Laisse (`Mob.addAdditionalSaveData`, `Leash`) : UUID ou BlockPos moteur
    // → Y Java, ou retrait si le mob n'est plus attaché.
    mob.write_leash_nbt(&mut nbt);
    if mob.kind == MobKind::Villager {
        write_villager_data(&mut nbt, mob);
    } else if mob.kind == MobKind::ZombieVillager {
        write_zombie_villager_data(&mut nbt, mob);
    } else if mob.kind == MobKind::Allay {
        write_allay_data(&mut nbt, mob);
    } else if mob.kind == MobKind::Piglin {
        // `Piglin.addAdditionalSaveData` : `writeInventoryToTag`.
        write_inventory_list(&mut nbt, "Inventory", &mob.ai.piglin_inventory);
    } else if matches!(
        mob.kind,
        MobKind::Pillager | MobKind::WanderingTrader
    ) && nbt.get("Inventory").is_none()
    {
        // `InventoryCarrier` de ces mobs n'a pas encore de conteneur runtime :
        // un mob neuf écrit la liste vide Vanilla ; un NBT importé garde son
        // `Inventory` brut intact (aucune perte).
        nbt.set(
            "Inventory",
            Tag::List {
                elem_type: 10,
                items: Vec::new(),
            },
        );
    }
    nbt
}

/// `Allay.addAdditionalSaveData` : `Inventory` (`InventoryCarrier`,
/// `SimpleContainer(1)`), `DuplicationCooldown` (Long) et `CanDuplicate`
/// (booléen) ; les autres clés (`listener` de vibration, champs inconnus)
/// restent celles du NBT brut cloné.
fn write_allay_data(nbt: &mut Tag, mob: &Mob) {
    let Some(state) = mob.allay.as_ref() else {
        return;
    };
    let inventory = [state
        .inventory
        .filter(|stack| !stack.is_empty())
        .unwrap_or(crate::inventory::ItemStack::EMPTY)];
    write_inventory_list(nbt, "Inventory", &inventory);
    nbt.set(
        "DuplicationCooldown",
        Tag::Long(i64::from(state.duplication_cooldown)),
    );
    nbt.set(
        "CanDuplicate",
        Tag::Byte(state.can_duplicate as i8),
    );
}

/// Liste `elem_type` répétant `item` `n` fois.
fn repeated_list(elem_type: u8, item: Tag, n: usize) -> Tag {
    Tag::List {
        elem_type,
        items: vec![item; n],
    }
}

/// Template minimal par type pour un nouveau mob (aucun `raw`) : base NBT de
/// [`mob_entity_nbt`] (+ `DragonPhase`/`Invul` pour les boss).
///
/// [`mob_entity_nbt`] écrit déjà `ArmorItems` (4 compounds vides) /
/// `HandItems` (2 compounds vides), `ArmorDropChances`/`HandDropChances`
/// (0.085), `CanPickUpLoot` et `PersistenceRequired` (état runtime),
/// comme `Mob.java:359-405` (`addAdditionalSaveData`).
pub fn new_mob_nbt(uuid: [i32; 4], mob: &Mob) -> Tag {
    let mut nbt = mob_entity_nbt(None, uuid, mob);
    // Boss générés (`/summon`/œuf) : phase initiale Vanilla. Les compteurs de
    // mort/phase seront réécrits par le runtime Java s'il les modélise un jour ;
    // l'import les préserve tels quels.
    match mob.kind {
        MobKind::EnderDragon => {
            nbt.set("DragonPhase", Tag::Int(0));
            nbt.set("DragonDeathTime", Tag::Int(0));
        }
        MobKind::Wither => {
            nbt.set("Invul", Tag::Short(0));
        }
        _ => {}
    }
    nbt
}

/// Chance de drop d'équipement par défaut (`Mob.DEFAULT_EQUIPMENT_DROP_CHANCE`
/// = 0.085F, `Mob.java:117`) — utilisée quand les listes de chances manquent.
pub const DEFAULT_EQUIPMENT_DROP_CHANCE: f32 = 0.085;

/// Nouvel UUID v4 pour un mob **natif** créé pendant une partie Java
/// (`/summon`, reproduction, œufs), même source que les items
/// ([`crate::entity::new_java_uuid`]). Les mondes natifs n'en reçoivent pas
/// (un UUID Java protégerait le mob du déséspawn).
pub fn new_mob_uuid(rng: &mut u32) -> [i32; 4] {
    crate::entity::new_java_uuid(rng)
}

/// Lit un slot d'équipement (`HandItems`/`ArmorItems`) + sa chance de drop
/// (`HandDropChances`/`ArmorDropChances`). `None` si le slot est vide/absent.
fn equipment_slot(raw: &Tag, hand: bool, index: usize) -> Option<(Tag, f32)> {
    let (items_key, chances_key) = if hand {
        ("HandItems", "HandDropChances")
    } else {
        ("ArmorItems", "ArmorDropChances")
    };
    let stack = raw.get(items_key)?.as_list()?.get(index).cloned()?;
    if stack.as_compound().map(|c| c.is_empty()).unwrap_or(true) {
        return None;
    }
    let chance = raw
        .get(chances_key)
        .and_then(Tag::as_list)
        .and_then(|list| list.get(index))
        .and_then(|t| match t {
            Tag::Float(v) => Some(*v),
            Tag::Double(v) => Some(*v as f32),
            _ => None,
        })
        .unwrap_or(DEFAULT_EQUIPMENT_DROP_CHANCE);
    Some((stack, chance))
}

/// Vrai si la pile porte la malédiction de disparition
/// (`EnchantmentHelper.hasVanishingCurse`, `Mob.java:879`) : elle n'est alors
/// jamais larguée.
fn has_vanishing_curse(stack: &Tag) -> bool {
    stack
        .get("tag")
        .and_then(|t| t.get("Enchantments"))
        .and_then(Tag::as_list)
        .map(|list| {
            list.iter()
                .any(|e| e.get("id").and_then(Tag::as_str) == Some("minecraft:vanishing_curse"))
        })
        .unwrap_or(false)
}

/// Équipement largué à la mort d'un mob — `Mob.dropCustomDeathLoot`
/// (`Mob.java:872-889`).
///
/// Parcourt les slots dans l'ordre de `EquipmentSlot.values()` (main,
/// off-hand, bottes, jambières, plastron, casque) et tire chaque pile non vide
/// avec `rand01 < chance` (Vanilla `Math.max(nextFloat() - looting*0.01, 0) <
/// f` ; le moteur ne modélise ni looting ni les dégâts d'usure). `recently_hit`
/// correspond à `lastHurtByPlayerTime > 0` ; une chance `> 1.0`
/// (`setGuaranteedDrop`) garantit le drop même sans coup récent.
///
/// Retourne les compounds `ItemStack` **d'origine** (en préservant `tag`/
/// `Damage`) dans l'ordre d'itération Vanilla.
pub fn equipment_drops(raw: &Tag, rng: &mut u32, recently_hit: bool) -> Vec<Tag> {
    // `true` = main (`HandItems`), `false` = armure (`ArmorItems`).
    const SLOTS: [(bool, usize); 6] = [
        (true, 0),  // MAINHAND
        (true, 1),  // OFFHAND
        (false, 0), // FEET
        (false, 1), // LEGS
        (false, 2), // CHEST
        (false, 3), // HEAD
    ];
    let mut out = Vec::new();
    for (hand, index) in SLOTS {
        let Some((stack, chance)) = equipment_slot(raw, hand, index) else {
            continue;
        };
        let guaranteed = chance > 1.0;
        if (!recently_hit && !guaranteed) || has_vanishing_curse(&stack) {
            continue;
        }
        if crate::entity::rand01(rng) < chance {
            out.push(stack);
        }
    }
    out
}

// ── Entités décoratives (cadres d'objet, tableaux) ──────────────────────────
//
// Références : `ItemFrame.addAdditionalSaveData`/`readAdditionalSaveData`,
// `HangingEntity` (`TileX/TileY/TileZ`), `Painting.storeVariant`.
// Les Y NBT sont monde (`moteur − 64`), comme tout le module.

/// Lecture d'un float NBT (`Float`/`Double`/`Int`), pour les champs Vanilla
/// écrits en `putFloat` mais parfois relus depuis un `Int`.
fn tag_f32_value(tag: &Tag) -> Option<f32> {
    match tag {
        Tag::Float(v) => Some(*v),
        Tag::Double(v) => Some(*v as f32),
        Tag::Int(v) => Some(*v as f32),
        _ => None,
    }
}

/// Item à réécrire dans `Item` d'un cadre : `(item_id, block_id, name)`.
fn stack_ids(stack: &crate::inventory::ItemStack) -> (u16, u16) {
    if stack.item {
        (stack.id, 0)
    } else {
        (
            crate::minecraft_data::item_for_block(stack.id).unwrap_or(0),
            stack.id,
        )
    }
}

/// NBT complet d'une entité décorative (`raw` : compound d'origine importé,
/// cloné pour préserver les champs inconnus).
pub fn decoration_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    decoration: &crate::entity::decoration::Decoration,
) -> Tag {
    use crate::entity::decoration::{face_2d_data, face_3d_data, Decoration};
    let mut nbt = entity_base(raw, decoration.entity_id(), uuid);
    let position = decoration.position();
    nbt.set("Pos", pos_tag(position.x, position.y, position.z));
    nbt.set("Motion", motion_tag(0.0, 0.0, 0.0));
    let direction = decoration.direction();
    let (yaw, pitch) = match direction {
        Face::North | Face::South | Face::West | Face::East => {
            (face_2d_data(direction) as f32 * 90.0, 0.0)
        }
        Face::Up => (0.0, -90.0),
        Face::Down => (0.0, 90.0),
    };
    nbt.set("Rotation", rotation_tag(yaw, pitch));
    let tile = decoration.tile();
    nbt.set("TileX", Tag::Int(tile[0]));
    nbt.set("TileY", Tag::Int(tile[1] - 64));
    nbt.set("TileZ", Tag::Int(tile[2]));
    match decoration {
        Decoration::Frame(frame) => {
            nbt.set("Facing", Tag::Byte(face_3d_data(frame.direction)));
            if !frame.item.is_empty() {
                let (item_id, block_id) = stack_ids(&frame.item);
                let stack = item_stack_nbt(
                    item_id,
                    block_id,
                    1,
                    frame.item_raw.as_ref().or_else(|| raw.and_then(|r| r.get("Item"))),
                );
                nbt.set("Item", stack);
                nbt.set("ItemRotation", Tag::Byte(frame.rotation as i8));
                nbt.set("ItemDropChance", Tag::Float(frame.drop_chance));
            } else {
                // Cadre vidé : Vanilla n'écrit ces clés que si `Item` existe.
                nbt.remove("Item");
                nbt.remove("ItemRotation");
                nbt.remove("ItemDropChance");
            }
            nbt.set("Invisible", Tag::Byte(frame.invisible as i8));
            nbt.set("Fixed", Tag::Byte(frame.fixed as i8));
        }
        Decoration::Painting(painting) => {
            nbt.set("Facing", Tag::Byte(face_2d_data(painting.direction)));
            nbt.set(
                "variant",
                Tag::String(format!("minecraft:{}", painting.variant)),
            );
        }
    }
    nbt
}

/// Lit une pile `Item` d'un cadre en préservant son compound brut.
fn frame_item_from_nbt(tag: &Tag) -> (crate::inventory::ItemStack, Option<Tag>) {
    use crate::inventory::ItemStack;
    let Some(stack) = tag.get("Item") else {
        return (ItemStack::EMPTY, None);
    };
    let Some(name) = stack.get("id").and_then(Tag::as_str) else {
        return (ItemStack::EMPTY, None);
    };
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let count = stack
        .get("Count")
        .and_then(Tag::as_i8)
        .map(|v| v.max(0) as u8)
        .unwrap_or(1);
    let item = ItemStack {
        id: crate::minecraft_data::item_id_by_name(short)
            .and_then(|id| u16::try_from(id).ok())
            .or_else(|| crate::minecraft_data::id_by_name(short))
            .unwrap_or(0),
        count,
        item: crate::minecraft_data::item_id_by_name(short).is_some(),
        ..Default::default()
    };
    (item, stack.as_compound().map(|_| stack.clone()))
}

/// Convertit une entité Java (`item_frame`, `glow_item_frame`, `painting`) en
/// entité décorative moteur. `None` pour les autres ids ou un NBT invalide.
pub fn decoration_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::entity::decoration::Decoration> {
    use crate::entity::decoration::{Decoration, ItemFrame, Painting};
    let id = entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id);
    let tile = match (
        entity.raw.get("TileX").and_then(Tag::as_i32),
        entity.raw.get("TileY").and_then(Tag::as_i32),
        entity.raw.get("TileZ").and_then(Tag::as_i32),
    ) {
        (Some(x), Some(y), Some(z)) => [x, y + 64, z],
        _ => [
            entity.pos.x.floor() as i32,
            entity.pos.y.floor() as i32,
            entity.pos.z.floor() as i32,
        ],
    };
    match id {
        "item_frame" | "glow_item_frame" => {
            let direction = crate::entity::decoration::face_from_3d_data(
                entity.raw.get("Facing").and_then(Tag::as_i8).unwrap_or(3),
            );
            let mut frame = ItemFrame::new(tile, direction, id == "glow_item_frame", entity.uuid);
            let (item, raw) = frame_item_from_nbt(&entity.raw);
            frame.item = item;
            frame.item_raw = raw;
            frame.set_rotation(
                entity
                    .raw
                    .get("ItemRotation")
                    .and_then(Tag::as_i8)
                    .map(|v| v as u8)
                    .unwrap_or(0),
            );
            frame.drop_chance = entity
                .raw
                .get("ItemDropChance")
                .and_then(tag_f32_value)
                .unwrap_or(1.0);
            frame.invisible = entity
                .raw
                .get("Invisible")
                .and_then(Tag::as_i8)
                .map(|v| v != 0)
                .unwrap_or(false);
            frame.fixed = entity
                .raw
                .get("Fixed")
                .and_then(Tag::as_i8)
                .map(|v| v != 0)
                .unwrap_or(false);
            Some(Decoration::Frame(frame))
        }
        "painting" => {
            let direction = crate::entity::decoration::face_from_2d_data(
                entity.raw.get("Facing").and_then(Tag::as_i8).unwrap_or(0),
            );
            let variant = entity
                .raw
                .get("variant")
                .and_then(Tag::as_str)
                .map(|v| v.strip_prefix("minecraft:").unwrap_or(v))
                .filter(|v| crate::render::entity::decoration::variant_pixels(v).is_some())
                .unwrap_or("kebab");
            Painting::new(tile, direction, variant, entity.uuid).map(Decoration::Painting)
        }
        _ => None,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Armor stand (`ArmorStand.java`)
// ─────────────────────────────────────────────────────────────────────────────

/// Liste `Pose` d'une `Rotations` (`{X, Y, Z}` Float) — `Rotations.save`.
fn rotations_tag(rot: crate::entity::armor_stand::Rotations) -> Tag {
    Tag::List {
        elem_type: 5,
        items: vec![Tag::Float(rot.x), Tag::Float(rot.y), Tag::Float(rot.z)],
    }
}

/// Lit une `Rotations` NBT (`List` de 3 floats), sinon la valeur par défaut
/// Vanilla (`ArmorStand.readPose`).
fn rotations_from_tag(tag: Option<&Tag>, default: crate::entity::armor_stand::Rotations) -> crate::entity::armor_stand::Rotations {
    let Some(list) = tag.and_then(Tag::as_list) else {
        return default;
    };
    if list.is_empty() {
        return default;
    }
    let value = |index: usize| list.get(index).and_then(tag_f32_value).unwrap_or(0.0);
    crate::entity::armor_stand::Rotations::new(value(0), value(1), value(2))
}

/// Écrit la liste d'équipement d'un armor stand (`ArmorItems` ou `HandItems`) :
/// 4/2 compounds, vides pour les slots vides (`ArmorStand.addAdditionalSaveData`).
fn armor_stand_items_tag(items: &[&EquippedItem]) -> Tag {
    Tag::List {
        elem_type: 10,
        items: items.iter().map(|item| equipped_item_tag(item)).collect(),
    }
}

/// NBT d'un armor stand : `Pos`/`Motion`/`Rotation`/`Health`/`OnGround` +
/// `ArmorItems`/`HandItems`, `Invisible`, `Small`, `ShowArms`,
/// `DisabledSlots`, `NoBasePlate`, `Marker` (si vrai) et `Pose`.
///
/// `raw` (NBT importé) est cloné : `CustomName`, `NoGravity`, `Tags`, etc.
/// restent intacts.
pub fn armor_stand_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    stand: &crate::entity::armor_stand::ArmorStand,
) -> Tag {
    use crate::entity::armor_stand::{
        DEFAULT_BODY_POSE, DEFAULT_HEAD_POSE, DEFAULT_LEFT_ARM_POSE, DEFAULT_LEFT_LEG_POSE,
        DEFAULT_RIGHT_ARM_POSE, DEFAULT_RIGHT_LEG_POSE, PosePart,
    };
    let mut nbt = entity_base(raw, "minecraft:armor_stand", uuid);
    nbt.set("Pos", pos_tag(stand.position.x, stand.position.y, stand.position.z));
    nbt.set(
        "Motion",
        motion_tag(stand.velocity.x, stand.velocity.y, stand.velocity.z),
    );
    nbt.set(
        "Rotation",
        rotation_tag(engine_yaw_to_java(stand.yaw), stand.pitch),
    );
    nbt.set("Health", Tag::Float(stand.health));
    nbt.set("OnGround", Tag::Byte(stand.on_ground as i8));
    if stand.no_gravity {
        nbt.set("NoGravity", Tag::Byte(1));
    }
    // `ArmorItems` (pieds → tête) / `HandItems` (main → secondaire).
    nbt.set(
        "ArmorItems",
        armor_stand_items_tag(&[
            &stand.equipment.feet,
            &stand.equipment.legs,
            &stand.equipment.chest,
            &stand.equipment.head,
        ]),
    );
    nbt.set(
        "HandItems",
        armor_stand_items_tag(&[&stand.equipment.main_hand, &stand.equipment.off_hand]),
    );
    nbt.set("Invisible", Tag::Byte(stand.invisible as i8));
    nbt.set("Small", Tag::Byte(stand.small as i8));
    nbt.set("ShowArms", Tag::Byte(stand.show_arms as i8));
    // `Entity.addAdditionalSaveData` (`Entity.java:1593-1603`) : `CustomName`
    // (composant JSON) réécrit seulement s'il a changé depuis le NBT importé.
    if let Some(name) = &stand.custom_name {
        let preserve_raw = raw
            .and_then(|r| r.get("CustomName"))
            .and_then(Tag::as_str)
            .is_some_and(|existing| {
                crate::minecraft_data::component_plain_text(existing) == *name
            });
        if !preserve_raw {
            nbt.set(
                "CustomName",
                Tag::String(crate::minecraft_data::component_json_text(name)),
            );
        }
    }
    nbt.set("DisabledSlots", Tag::Int(stand.disabled_slots));
    nbt.set("NoBasePlate", Tag::Byte(stand.no_base_plate as i8));
    if stand.marker {
        nbt.set("Marker", Tag::Byte(1));
    }
    // `writePose` : seules les poses non par défaut sont écrites.
    let mut pose = Tag::Compound(vec![]);
    let defaults = [
        DEFAULT_HEAD_POSE,
        DEFAULT_BODY_POSE,
        DEFAULT_LEFT_ARM_POSE,
        DEFAULT_RIGHT_ARM_POSE,
        DEFAULT_LEFT_LEG_POSE,
        DEFAULT_RIGHT_LEG_POSE,
    ];
    for part in PosePart::ALL {
        let rot = stand.pose(part);
        if rot != defaults[part as usize] {
            pose.set(part.nbt_key(), rotations_tag(rot));
        }
    }
    nbt.set("Pose", pose);
    nbt
}

/// `EntityType.updateCustomEntityTag` pour un armor stand posé depuis un item
/// (`ArmorStandItem.useOn` → `createDefaultStackConfig`) : applique les
/// champs présents de l'`EntityTag` (nom, drapeaux, slots désactivés, pose,
/// équipement, gravité, santé, mouvement) sans écraser position/lacet fixés
/// par la pose.
pub fn apply_armor_stand_entity_tag(
    raw: &Tag,
    stand: &mut crate::entity::armor_stand::ArmorStand,
) {
    use crate::entity::armor_stand::{
        PosePart, DEFAULT_BODY_POSE, DEFAULT_HEAD_POSE, DEFAULT_LEFT_ARM_POSE,
        DEFAULT_LEFT_LEG_POSE, DEFAULT_RIGHT_ARM_POSE, DEFAULT_RIGHT_LEG_POSE,
    };
    if raw.as_compound().is_none() {
        return;
    }
    if let Some(name) = raw.get("CustomName").and_then(Tag::as_str) {
        stand.custom_name = Some(crate::minecraft_data::component_plain_text(name));
    }
    let flag = |key: &str| raw.get(key).and_then(nbt_bool);
    if let Some(v) = flag("Invisible") {
        stand.invisible = v;
    }
    if let Some(v) = flag("Small") {
        stand.small = v;
    }
    if let Some(v) = flag("ShowArms") {
        stand.show_arms = v;
    }
    if let Some(v) = flag("NoBasePlate") {
        stand.no_base_plate = v;
    }
    if let Some(v) = flag("Marker") {
        stand.marker = v;
    }
    if let Some(v) = flag("NoGravity") {
        stand.no_gravity = v;
    }
    if let Some(v) = flag("OnGround") {
        stand.on_ground = v;
    }
    if let Some(slots) = raw.get("DisabledSlots").and_then(nbt_int) {
        stand.disabled_slots = slots;
    }
    if let Some(health) = raw.get("Health").and_then(tag_f32_value) {
        let max = 20.0;
        stand.health = if health > 0.0 { health.min(max) } else { max };
    }
    if let Some(motion) = raw.get("Motion").and_then(Tag::as_list) {
        let axis = |i: usize| motion.get(i).and_then(tag_f32_value).unwrap_or(0.0);
        stand.velocity = cgmath::Vector3::new(axis(0), axis(1), axis(2));
    }
    let slot = |key: &str, index: usize| {
        raw.get(key)
            .and_then(Tag::as_list)
            .and_then(|list| list.get(index))
            .map(|tag| parse_equipped_item(tag, DEFAULT_EQUIPMENT_DROP_CHANCE))
    };
    let mut any_item = false;
    if let Some(item) = slot("ArmorItems", 0) {
        stand.equipment.feet = item;
        any_item = true;
    }
    if let Some(item) = slot("ArmorItems", 1) {
        stand.equipment.legs = item;
        any_item = true;
    }
    if let Some(item) = slot("ArmorItems", 2) {
        stand.equipment.chest = item;
        any_item = true;
    }
    if let Some(item) = slot("ArmorItems", 3) {
        stand.equipment.head = item;
        any_item = true;
    }
    if let Some(item) = slot("HandItems", 0) {
        stand.equipment.main_hand = item;
        any_item = true;
    }
    if let Some(item) = slot("HandItems", 1) {
        stand.equipment.off_hand = item;
        any_item = true;
    }
    if any_item {
        stand.equipment.from_java = true;
    }
    if let Some(pose) = raw.get("Pose") {
        let read = |part: PosePart, default| rotations_from_tag(pose.get(part.nbt_key()), default);
        if pose.get("Head").is_some() {
            stand.set_pose(PosePart::Head, read(PosePart::Head, DEFAULT_HEAD_POSE));
        }
        if pose.get("Body").is_some() {
            stand.set_pose(PosePart::Body, read(PosePart::Body, DEFAULT_BODY_POSE));
        }
        if pose.get("LeftArm").is_some() {
            stand.set_pose(
                PosePart::LeftArm,
                read(PosePart::LeftArm, DEFAULT_LEFT_ARM_POSE),
            );
        }
        if pose.get("RightArm").is_some() {
            stand.set_pose(
                PosePart::RightArm,
                read(PosePart::RightArm, DEFAULT_RIGHT_ARM_POSE),
            );
        }
        if pose.get("LeftLeg").is_some() {
            stand.set_pose(
                PosePart::LeftLeg,
                read(PosePart::LeftLeg, DEFAULT_LEFT_LEG_POSE),
            );
        }
        if pose.get("RightLeg").is_some() {
            stand.set_pose(
                PosePart::RightLeg,
                read(PosePart::RightLeg, DEFAULT_RIGHT_LEG_POSE),
            );
        }
    }
}

/// Convertit une entité Java `minecraft:armor_stand` en armor stand moteur.
/// `None` pour un autre id.
pub fn armor_stand_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::entity::armor_stand::ArmorStand> {
    use crate::entity::armor_stand::{
        ArmorStand, PosePart, DEFAULT_BODY_POSE, DEFAULT_HEAD_POSE, DEFAULT_LEFT_ARM_POSE,
        DEFAULT_LEFT_LEG_POSE, DEFAULT_RIGHT_ARM_POSE, DEFAULT_RIGHT_LEG_POSE,
    };
    if !crate::entity::registry::is_armor_stand(&entity.id) {
        return None;
    }
    let raw = &entity.raw;
    let yaw = raw
        .get("Rotation")
        .and_then(Tag::as_list)
        .and_then(|list| list.first())
        .and_then(tag_f32_value)
        .map(java_yaw_to_engine)
        .unwrap_or(90.0);
    let pitch = raw
        .get("Rotation")
        .and_then(Tag::as_list)
        .and_then(|list| list.get(1))
        .and_then(tag_f32_value)
        .unwrap_or(0.0);
    let mut stand = ArmorStand::new(
        cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z),
        yaw,
        entity.uuid,
    );
    stand.pitch = pitch;
    stand.health = entity.health.unwrap_or(20.0);
    stand.on_ground = raw
        .get("OnGround")
        .and_then(Tag::as_i8)
        .map(|v| v != 0)
        .unwrap_or(false);
    stand.no_gravity = raw
        .get("NoGravity")
        .and_then(Tag::as_i8)
        .map(|v| v != 0)
        .unwrap_or(false);
    stand.velocity = raw
        .get("Motion")
        .and_then(Tag::as_list)
        .map(|list| {
            cgmath::Vector3::new(
                list.first().and_then(tag_f32_value).unwrap_or(0.0),
                list.get(1).and_then(tag_f32_value).unwrap_or(0.0),
                list.get(2).and_then(tag_f32_value).unwrap_or(0.0),
            )
        })
        .unwrap_or_else(|| cgmath::Vector3::new(0.0, 0.0, 0.0));
    let flag = |key: &str| {
        raw.get(key)
            .and_then(Tag::as_i8)
            .map(|v| v != 0)
            .unwrap_or(false)
    };
    stand.invisible = flag("Invisible");
    stand.small = flag("Small");
    stand.show_arms = flag("ShowArms");
    stand.no_base_plate = flag("NoBasePlate");
    stand.marker = flag("Marker");
    stand.disabled_slots = raw.get("DisabledSlots").and_then(nbt_int).unwrap_or(0);
    // `Entity.readAdditionalSaveData` : `CustomName` (composant JSON) est lu
    // pour toutes les entités, armor stand compris (étiquette visible).
    if let Some(name) = raw.get("CustomName").and_then(Tag::as_str) {
        stand.custom_name = Some(crate::minecraft_data::component_plain_text(name));
    }

    let slot = |key: &str, index: usize| {
        raw.get(key)
            .and_then(Tag::as_list)
            .and_then(|list| list.get(index))
            .map(|tag| parse_equipped_item(tag, DEFAULT_EQUIPMENT_DROP_CHANCE))
            .unwrap_or_default()
    };
    stand.equipment.feet = slot("ArmorItems", 0);
    stand.equipment.legs = slot("ArmorItems", 1);
    stand.equipment.chest = slot("ArmorItems", 2);
    stand.equipment.head = slot("ArmorItems", 3);
    stand.equipment.main_hand = slot("HandItems", 0);
    stand.equipment.off_hand = slot("HandItems", 1);
    stand.equipment.from_java = true;

    let pose = raw.get("Pose");
    let read = |part: PosePart, default| {
        rotations_from_tag(pose.and_then(|p| p.get(part.nbt_key())), default)
    };
    stand.set_pose(PosePart::Head, read(PosePart::Head, DEFAULT_HEAD_POSE));
    stand.set_pose(PosePart::Body, read(PosePart::Body, DEFAULT_BODY_POSE));
    stand.set_pose(
        PosePart::LeftArm,
        read(PosePart::LeftArm, DEFAULT_LEFT_ARM_POSE),
    );
    stand.set_pose(
        PosePart::RightArm,
        read(PosePart::RightArm, DEFAULT_RIGHT_ARM_POSE),
    );
    stand.set_pose(
        PosePart::LeftLeg,
        read(PosePart::LeftLeg, DEFAULT_LEFT_LEG_POSE),
    );
    stand.set_pose(
        PosePart::RightLeg,
        read(PosePart::RightLeg, DEFAULT_RIGHT_LEG_POSE),
    );
    Some(stand)
}

// ── Cristaux de l'End (`EndCrystal.java`) ────────────────────────────────────
//
// Références : `EndCrystal.addAdditionalSaveData` écrit `BeamTarget` (compound
// `X`/`Y`/`Z` de `NbtUtils.writeBlockPos`, uniquement si non nul) puis
// `ShowBottom` (`putBoolean`, toujours écrit). `readAdditionalSaveData` ne lit
// `BeamTarget` que si c'est un compound (type 10) et `ShowBottom` que si c'est
// un Byte (type 1) ; défauts de `defineSynchedData` : aucun faisceau, base
// visible (`true`). `EndCrystal.time` n'est pas persisté par Vanilla : il est
// initialisé aléatoirement à la création (`EndCrystal.<init>`), l'import
// repart donc de 0 comme les cristaux reconstruits.
//
// Comme tout le module, les Y NBT sont en coordonnées Vanilla : `Pos` et
// `BeamTarget` sont convertis `y_moteur = y_Java + 64` à l'import et
// `y_Java = y_moteur − 64` à l'export.

/// Id Java d'un cristal de l'End (`EntityType.END_CRYSTAL`).
pub fn is_end_crystal_id(id: &str) -> bool {
    id.strip_prefix("minecraft:").unwrap_or(id) == "end_crystal"
}

/// NBT Java d'un `EndCrystal` : clone `raw` (champs inconnus préservés) puis
/// réécrit `id`, `UUID`, `Pos`, `BeamTarget` (retiré si `beam_target` est
/// `None`, comme `addAdditionalSaveData`) et `ShowBottom`.
pub fn end_crystal_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    crystal: &crate::entity::boss::EndCrystal,
) -> Tag {
    let mut nbt = entity_base(raw, "minecraft:end_crystal", uuid);
    nbt.set(
        "Pos",
        pos_tag(crystal.position.x, crystal.position.y, crystal.position.z),
    );
    if let Some([x, y, z]) = crystal.beam_target {
        nbt.set(
            "BeamTarget",
            Tag::Compound(vec![
                ("X".to_string(), Tag::Int(x)),
                ("Y".to_string(), Tag::Int(y - 64)),
                ("Z".to_string(), Tag::Int(z)),
            ]),
        );
    } else {
        nbt.remove("BeamTarget");
    }
    nbt.set("ShowBottom", Tag::Byte(crystal.show_bottom as i8));
    nbt
}

/// Lit `BeamTarget` (`NbtUtils.readBlockPos` : compound `X`/`Y`/`Z`, Int) en
/// coordonnées moteur. `None` si absent ou d'un autre type (`load` Java
/// n'accepte que le type compound 10).
fn beam_target_from_nbt(raw: &Tag) -> Option<[i32; 3]> {
    let tag = raw.get("BeamTarget")?;
    if tag.as_compound().is_none() {
        return None;
    }
    // `CompoundTag.getInt` : 0 pour une clé absente ou d'un autre type.
    let x = tag.get("X").and_then(nbt_int).unwrap_or(0);
    let y = tag.get("Y").and_then(nbt_int).unwrap_or(0);
    let z = tag.get("Z").and_then(nbt_int).unwrap_or(0);
    Some([x, y + 64, z])
}

/// Convertit une entité Java `minecraft:end_crystal` en `EndCrystal` moteur.
/// `None` pour un autre id.
///
/// `Pos` est déjà en coordonnées moteur dans [`crate::world::java::JavaEntity`]
/// (`y = y_Java + 64`) ; `BeamTarget` est converti de la même façon. Sans
/// `ShowBottom`, `defineSynchedData` impose `true`.
pub fn end_crystal_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::entity::boss::EndCrystal> {
    if !is_end_crystal_id(&entity.id) {
        return None;
    }
    let show_bottom = entity
        .raw
        .get("ShowBottom")
        .and_then(nbt_bool)
        .unwrap_or(true);
    Some(crate::entity::boss::EndCrystal {
        position: cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z),
        alive: true,
        beam_target: beam_target_from_nbt(&entity.raw),
        show_bottom,
        time: 0,
        invulnerable: false,
        removed: false,
    })
}

// ── Entités Vanilla hors mobs : blocs tombants, orbes, projectiles ──────────
//
// Sources Java 1.20.1 :
//   - `item/FallingBlockEntity.java:248-286` (`addAdditionalSaveData`/
//     `readAdditionalSaveData`) ;
//   - `ExperienceOrb.java:190-202` ;
//   - `projectile/EyeOfEnder.java:145-155` ;
//   - `projectile/FireworkRocketEntity.java:249-273` ;
//   - `projectile/EvokerFangs.java:60-74` ;
//   - `AreaEffectCloud.java:333-407`.
//
// Les positions restent en coordonnées moteur (`y` = `y_Java + 64`) côté
// runtime et sont converties à l'export, comme le reste du module.

/// Convertit un état de bloc moteur en compound `BlockState` Vanilla
/// (`NbtUtils.writeBlockState` : `Name` + `Properties` si non vide).
fn block_state_to_nbt(state: u16, fallback_block: u16) -> Tag {
    let (name, properties) = match crate::world::java_state::state_to_anvil(state) {
        Some(value) => value,
        None => {
            let block = crate::world::block::block_of_state(state);
            let block = if block != 0 { block } else { fallback_block };
            let name = crate::minecraft_data::block_name(block);
            let name = if name.is_empty() || name == "?" {
                "minecraft:air".to_string()
            } else if name.starts_with("minecraft:") {
                name.to_string()
            } else {
                format!("minecraft:{name}")
            };
            (name, Vec::new())
        }
    };
    let mut compound = Tag::Compound(vec![(
        "Name".to_string(),
        Tag::String(name),
    )]);
    if !properties.is_empty() {
        let mut props = Tag::Compound(Vec::new());
        for (key, value) in properties {
            props.set(&key, Tag::String(value));
        }
        compound.set("Properties", props);
    }
    compound
}

/// Lit un compound `BlockState` (`Name` + `Properties` éventuel) en état de
/// bloc moteur. Retombe sur `None` si le compound manque.
fn block_state_from_nbt(tag: &Tag) -> Option<u16> {
    let name = tag.get("Name")?.as_str()?;
    let properties: Vec<(String, String)> = tag
        .get("Properties")
        .and_then(Tag::as_compound)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|v| (key.clone(), v.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(crate::world::java_state::state_from_anvil(name, &properties))
}

/// Vitesse `Motion` (`List` de 3 doubles/floats) ou zéro.
fn motion_from_nbt(raw: &Tag) -> cgmath::Vector3<f32> {
    let value = |index: usize| {
        raw.get("Motion")
            .and_then(Tag::as_list)
            .and_then(|list| list.get(index))
            .and_then(tag_f32_value)
            .unwrap_or(0.0)
    };
    cgmath::Vector3::new(value(0), value(1), value(2))
}

/// `OnGround` booléen NBT (Byte/Short/Int) ou `false`.
fn on_ground_from_nbt(raw: &Tag) -> bool {
    raw.get("OnGround").and_then(nbt_bool).unwrap_or(false)
}

/// `Rotation` (`[yaw, pitch]` floats) ou `(0, 0)`.
fn rotation_from_nbt(raw: &Tag) -> (f32, f32) {
    let value = |index: usize| {
        raw.get("Rotation")
            .and_then(Tag::as_list)
            .and_then(|list| list.get(index))
            .and_then(tag_f32_value)
            .unwrap_or(0.0)
    };
    (value(0), value(1))
}

/// NBT Java d'un bloc tombant (`FallingBlockEntity.addAdditionalSaveData`).
///
/// `BlockState` (compound `Name`/`Properties`), `Time`, `DropItem`,
/// `HurtEntities`, `FallHurtAmount`, `FallHurtMax` et `CancelDrop` sont
/// réécrits depuis l'état moteur ; `TileEntityData` et les autres clés
/// inconnues du NBT d'origine sont conservés. `DropItem` n'est pas modélisé
/// (préservé s'il existe, `true` sinon, comme le défaut Vanilla).
pub fn falling_block_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    falling: &crate::entity::falling_block::FallingBlock,
) -> Tag {
    let mut nbt = entity_base(raw, "minecraft:falling_block", uuid);
    nbt.set(
        "Pos",
        pos_tag(falling.position.x, falling.position.y, falling.position.z),
    );
    nbt.set(
        "Motion",
        motion_tag(falling.velocity.x, falling.velocity.y, falling.velocity.z),
    );
    if nbt.get("Rotation").is_none() {
        nbt.set("Rotation", rotation_tag(0.0, 0.0));
    }
    if nbt.get("OnGround").is_none() {
        nbt.set("OnGround", Tag::Byte(0));
    }
    let block_state = block_state_to_nbt(falling.block_state, falling.block_id);
    nbt.set("BlockState", block_state);
    nbt.set("Time", Tag::Int(falling.age));
    let drop_item = raw
        .and_then(|r| r.get("DropItem"))
        .and_then(nbt_bool)
        .unwrap_or(true);
    nbt.set("DropItem", Tag::Byte(drop_item as i8));
    nbt.set("HurtEntities", Tag::Byte(falling.hurts_entities as i8));
    nbt.set(
        "FallHurtAmount",
        Tag::Float(falling.fall_damage_per_distance),
    );
    nbt.set("FallHurtMax", Tag::Int(falling.fall_damage_max));
    nbt.set("CancelDrop", Tag::Byte(falling.cancel_drop as i8));
    nbt.set("FallDistance", Tag::Float(falling.fall_distance));
    nbt
}

/// Convertit une entité Java `minecraft:falling_block` en
/// [`crate::entity::falling_block::FallingBlock`].
///
/// `BlockState` absent/inconnu/air retombe sur `minecraft:sand` (Vanilla
/// `FallingBlockEntity.readAdditionalSaveData`). `HurtEntities` pilote
/// `fall_damage_*` ; sinon un bloc `#minecraft:anvil` blesse par défaut.
/// `TileEntityData` et `DropItem` ne sont pas portés par la structure moteur
/// (écart documenté).
pub fn falling_block_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::entity::falling_block::FallingBlock> {
    use crate::entity::falling_block::FallingBlock;
    if entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id) != "falling_block" {
        return None;
    }
    let sand = crate::minecraft_data::id_by_name("sand")
        .map(crate::world::block::default_state)
        .unwrap_or(0);
    let air = crate::minecraft_data::id_by_name("air")
        .map(crate::world::block::default_state)
        .unwrap_or(0);
    let mut block_state = entity
        .raw
        .get("BlockState")
        .and_then(block_state_from_nbt)
        .unwrap_or(air);
    if block_state == air
        || crate::minecraft_data::block_name(crate::world::block::block_of_state(block_state))
            == "air"
    {
        block_state = sand;
    }
    let block_id = crate::world::block::block_of_state(block_state);
    let age = entity.raw.get("Time").and_then(nbt_int).unwrap_or(0);
    let has_hurt = entity.raw.get("HurtEntities").is_some();
    let mut hurts_entities = entity
        .raw
        .get("HurtEntities")
        .and_then(nbt_bool)
        .unwrap_or(false);
    let fall_damage_max = if has_hurt {
        entity.raw.get("FallHurtMax").and_then(nbt_int).unwrap_or(0)
    } else {
        40
    };
    let fall_damage_per_distance = if has_hurt {
        entity
            .raw
            .get("FallHurtAmount")
            .and_then(tag_f32_value)
            .unwrap_or(0.0)
    } else {
        let name = crate::minecraft_data::block_name(block_id);
        if !has_hurt
            && matches!(name, "anvil" | "chipped_anvil" | "damaged_anvil")
        {
            hurts_entities = true;
        }
        0.0
    };
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    Some(FallingBlock {
        block_id,
        block_state,
        position,
        prev_position: position,
        velocity: motion_from_nbt(&entity.raw),
        age,
        fall_distance: entity
            .raw
            .get("FallDistance")
            .and_then(tag_f32_value)
            .unwrap_or(0.0),
        hurts_entities,
        fall_damage_per_distance,
        fall_damage_max,
        cancel_drop: entity
            .raw
            .get("CancelDrop")
            .and_then(nbt_bool)
            .unwrap_or(false),
    })
}

/// NBT Java d'une orbe d'expérience (`ExperienceOrb.addAdditionalSaveData`).
///
/// Vanilla écrit `Health`/`Age`/`Value` en Short et `Count` en Int ; les
/// quatre champs sont portés par [`crate::entity::xp_orb::XpOrb`].
pub fn experience_orb_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    orb: &crate::entity::xp_orb::XpOrb,
) -> Tag {
    let mut nbt = entity_base(raw, "minecraft:experience_orb", uuid);
    nbt.set("Pos", pos_tag(orb.position.x, orb.position.y, orb.position.z));
    nbt.set(
        "Motion",
        motion_tag(orb.velocity.x, orb.velocity.y, orb.velocity.z),
    );
    if nbt.get("Rotation").is_none() {
        nbt.set("Rotation", rotation_tag(0.0, 0.0));
    }
    if nbt.get("OnGround").is_none() {
        nbt.set("OnGround", Tag::Byte(0));
    }
    nbt.set(
        "Health",
        Tag::Short(orb.health.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    nbt.set("Count", Tag::Int(orb.count.max(1)));
    nbt.set(
        "Age",
        Tag::Short(orb.age.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    nbt.set(
        "Value",
        Tag::Short(orb.value.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
    );
    nbt
}

/// Convertit une entité Java `minecraft:experience_orb` en
/// [`crate::entity::xp_orb::XpOrb`] (`Health` défaut 5, `Count` minimum 1
/// comme `ExperienceOrb.readAdditionalSaveData`).
pub fn experience_orb_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::entity::xp_orb::XpOrb> {
    use crate::entity::xp_orb::XpOrb;
    if entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id) != "experience_orb" {
        return None;
    }
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    Some(XpOrb {
        value: entity.raw.get("Value").and_then(nbt_int).unwrap_or(0),
        position,
        prev_position: position,
        velocity: motion_from_nbt(&entity.raw),
        age: entity.raw.get("Age").and_then(nbt_int).unwrap_or(0),
        health: entity.raw.get("Health").and_then(nbt_int).unwrap_or(5),
        count: entity.raw.get("Count").and_then(nbt_int).unwrap_or(1).max(1),
        on_ground: false,
    })
}

/// NBT Java d'un œil de l'Ender (`EyeOfEnder.addAdditionalSaveData`) : seul
/// `Item` (`ItemStack.save` du tag de pile non vide) est propre au type, en
/// plus des champs d'entité (`Pos`/`Motion`/`Rotation`). Le `Item` d'origine
/// est conservé tel quel : la métadonnée de pile runtime n'est pas exposée par
/// `Projectile` (écart documenté).
pub fn eye_of_ender_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    projectile: &crate::entity::mob::projectile::Projectile,
) -> Tag {
    let mut nbt = entity_base(raw, "minecraft:eye_of_ender", uuid);
    nbt.set(
        "Pos",
        pos_tag(
            projectile.position.x,
            projectile.position.y,
            projectile.position.z,
        ),
    );
    nbt.set(
        "Motion",
        motion_tag(
            projectile.velocity.x,
            projectile.velocity.y,
            projectile.velocity.z,
        ),
    );
    nbt.set("Rotation", rotation_tag(projectile.yaw, projectile.pitch));
    nbt
}

/// Convertit une entité Java `minecraft:eye_of_ender` en
/// [`crate::entity::mob::projectile::Projectile`]. La cible `tx/ty/tz` n'est pas
/// sauvée par Vanilla (elle vaut `(0,0,0)` après `readAdditionalSaveData`) ;
/// `surviveAfterDeath` n'est pas modélisé non plus (écart documenté).
pub fn eye_of_ender_from_java(
    entity: &crate::world::java::JavaEntity,
    rng: &mut u32,
) -> Option<crate::entity::mob::projectile::Projectile> {
    use crate::entity::mob::projectile::Projectile;
    if entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id) != "eye_of_ender" {
        return None;
    }
    let meta = entity
        .raw
        .get("Item")
        .filter(|tag| tag.as_compound().is_some())
        .and_then(item_meta_from_nbt);
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    let mut projectile = Projectile::eye_of_ender(position, (0, 0, 0), meta, rng);
    projectile.velocity = motion_from_nbt(&entity.raw);
    let (yaw, pitch) = rotation_from_nbt(&entity.raw);
    projectile.yaw = yaw;
    projectile.pitch = pitch;
    projectile.life = 0;
    projectile.eye_target = cgmath::Vector3::new(0.0, 0.0, 0.0);
    Some(projectile)
}

/// NBT Java d'une fusée de feu d'artifice
/// (`FireworkRocketEntity.addAdditionalSaveData`) : `Life`, `LifeTime`,
/// `FireworksItem` (`ItemStack.save`) et `ShotAtAngle`, plus les champs
/// d'entité. Le compound `ItemStack` d'origine est réutilisé (champs inconnus
/// conservés) et seul `tag.Fireworks` est réécrit depuis l'état moteur.
pub fn firework_rocket_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    projectile: &crate::entity::mob::projectile::Projectile,
) -> Tag {
    use crate::minecraft_data::ItemMeta;
    let mut nbt = entity_base(raw, "minecraft:firework_rocket", uuid);
    nbt.set(
        "Pos",
        pos_tag(
            projectile.position.x,
            projectile.position.y,
            projectile.position.z,
        ),
    );
    nbt.set(
        "Motion",
        motion_tag(
            projectile.velocity.x,
            projectile.velocity.y,
            projectile.velocity.z,
        ),
    );
    nbt.set("Rotation", rotation_tag(projectile.yaw, projectile.pitch));
    nbt.set("Life", Tag::Int(projectile.age));
    nbt.set("LifeTime", Tag::Int(projectile.lifetime));
    nbt.set("ShotAtAngle", Tag::Byte(projectile.shot_at_angle as i8));
    if let Some(fireworks) = &projectile.fireworks {
        let raw_stack = raw.and_then(|r| r.get("FireworksItem"));
        let same_id = raw_stack
            .and_then(|stack| stack.get("id"))
            .and_then(Tag::as_str)
            == Some("minecraft:firework_rocket");
        let mut stack = if same_id {
            raw_stack.cloned().unwrap_or_else(|| Tag::Compound(Vec::new()))
        } else {
            Tag::Compound(vec![
                (
                    "id".to_string(),
                    Tag::String("minecraft:firework_rocket".to_string()),
                ),
                ("Count".to_string(), Tag::Byte(1)),
            ])
        };
        if stack.as_compound().is_none() {
            stack = Tag::Compound(Vec::new());
        }
        stack.set(
            "id",
            Tag::String("minecraft:firework_rocket".to_string()),
        );
        stack.set("Count", Tag::Byte(1));
        let mut tag = match stack.get("tag") {
            Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
            _ => Tag::Compound(Vec::new()),
        };
        let fireworks_meta = ItemMeta {
            fireworks: Some(fireworks.clone()),
            ..Default::default()
        };
        let encoded = fireworks_meta.to_nbt();
        if let Some(fw_tag) = encoded.get("Fireworks") {
            tag.set("Fireworks", fw_tag.clone());
        } else {
            tag.remove("Fireworks");
        }
        if tag.as_compound().is_some_and(|entries| !entries.is_empty()) {
            stack.set("tag", tag);
        } else {
            stack.remove("tag");
        }
        nbt.set("FireworksItem", stack);
    } else if raw.and_then(|r| r.get("FireworksItem")).is_none() {
        nbt.remove("FireworksItem");
    }
    nbt
}

/// Convertit une entité Java `minecraft:firework_rocket` en
/// [`crate::entity::mob::projectile::Projectile`]. `FireworksItem` fournit
/// `fireworks` (`Item.tag.Fireworks`) ; `Owner` (UUID) et l'attache à une
/// entité ne sont pas modélisés côté moteur (écart documenté).
pub fn firework_rocket_from_java(
    entity: &crate::world::java::JavaEntity,
    rng: &mut u32,
) -> Option<crate::entity::mob::projectile::Projectile> {
    use crate::entity::mob::projectile::Projectile;
    use crate::minecraft_data::ItemMeta;
    if entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id) != "firework_rocket" {
        return None;
    }
    let fireworks = entity
        .raw
        .get("FireworksItem")
        .filter(|stack| stack.as_compound().is_some())
        .filter(|stack| {
            stack
                .get("id")
                .and_then(Tag::as_str)
                .is_some_and(|id| !id.contains("air"))
        })
        .and_then(|stack| {
            let tag = stack.get("tag").unwrap_or(stack);
            ItemMeta::from_nbt(tag).fireworks
        });
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    let mut projectile = Projectile::firework_placed(position, position, fireworks, rng);
    projectile.velocity = motion_from_nbt(&entity.raw);
    let (yaw, pitch) = rotation_from_nbt(&entity.raw);
    projectile.yaw = yaw;
    projectile.pitch = pitch;
    projectile.age = entity.raw.get("Life").and_then(nbt_int).unwrap_or(0);
    // `readAdditionalSaveData` : `getInt("LifeTime")` (0 si absent), sans
    // nouveau tirage aléatoire.
    projectile.lifetime = entity.raw.get("LifeTime").and_then(nbt_int).unwrap_or(0);
    projectile.shot_at_angle = entity
        .raw
        .get("ShotAtAngle")
        .and_then(nbt_bool)
        .unwrap_or(false);
    projectile.prev_position = projectile.position;
    projectile.prev_yaw = projectile.yaw;
    projectile.prev_pitch = projectile.pitch;
    Some(projectile)
}

/// NBT Java de crocs d'Evoker (`EvokerFangs.addAdditionalSaveData`) :
/// `Warmup` et `Owner` (UUID, préservé du brut s'il existe) + champs
/// d'entité. Le moteur ne stocke pas l'UUID du propriétaire.
pub fn evoker_fangs_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    projectile: &crate::entity::mob::projectile::Projectile,
) -> Tag {
    let mut nbt = entity_base(raw, "minecraft:evoker_fangs", uuid);
    nbt.set(
        "Pos",
        pos_tag(
            projectile.position.x,
            projectile.position.y,
            projectile.position.z,
        ),
    );
    nbt.set(
        "Motion",
        motion_tag(
            projectile.velocity.x,
            projectile.velocity.y,
            projectile.velocity.z,
        ),
    );
    nbt.set("Rotation", rotation_tag(projectile.yaw, projectile.pitch));
    nbt.set("Warmup", Tag::Int(projectile.warmup));
    nbt
}

/// Convertit une entité Java `minecraft:evoker_fangs` en
/// [`crate::entity::mob::projectile::Projectile`]. Le lacet Java (degrés) est
/// converti en radians pour `Projectile::evoker_fangs` ; `Owner` n'est pas
/// modélisé (écart documenté).
pub fn evoker_fangs_from_java(
    entity: &crate::world::java::JavaEntity,
    rng: &mut u32,
) -> Option<crate::entity::mob::projectile::Projectile> {
    use crate::entity::mob::projectile::Projectile;
    if entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id) != "evoker_fangs" {
        return None;
    }
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    let (yaw, pitch) = rotation_from_nbt(&entity.raw);
    let warmup = entity.raw.get("Warmup").and_then(nbt_int).unwrap_or(0);
    let mut projectile = Projectile::evoker_fangs(position, yaw.to_radians(), warmup, rng);
    projectile.velocity = motion_from_nbt(&entity.raw);
    projectile.pitch = pitch;
    projectile.prev_position = projectile.position;
    projectile.prev_yaw = projectile.yaw;
    projectile.prev_pitch = projectile.pitch;
    Some(projectile)
}

/// Nom Vanilla de particule d'un nuage (`ParticleTypes` 1.20.1).
fn cloud_particle_name(particle: crate::entity::boss::CloudParticle) -> &'static str {
    use crate::entity::boss::CloudParticle;
    match particle {
        CloudParticle::EntityEffect => "minecraft:entity_effect",
        CloudParticle::DragonBreath => "minecraft:dragon_breath",
    }
}

/// Compound `MobEffectInstance.save` d'un effet de nuage. `Id` est un Int
/// (registre `MobEffects` 1..33) en 1.20.1 ; un effet inconnu du registre
/// garde `id` sous la clé texte `id` (lecture tolérante du moteur).
///
/// `raw` est le compound d'effet d'origine correspondant : ses champs non
/// modélisés (`HiddenEffect`, `FactorCalculationData`, `ShowIcon`, clés de
/// mods) sont conservés ; les champs connus sont réécrits. `ShowIcon` n'ayant
/// pas de champ dédié dans `CloudEffect`, la valeur brute est préservée si
/// elle existe, sinon `visible` sert de repli (constructeurs Vanilla où
/// `showIcon == visible`).
fn cloud_effect_to_nbt(
    effect: &crate::entity::boss::CloudEffect,
    raw: Option<&Tag>,
) -> Tag {
    let mut compound = raw
        .and_then(Tag::as_compound)
        .map(|entries| Tag::Compound(entries.to_vec()))
        .unwrap_or_else(|| Tag::Compound(Vec::new()));
    if let Some(id) = mob_effect_id(&effect.id) {
        compound.set("Id", Tag::Int(id));
        compound.remove("id");
    } else {
        compound.set("id", Tag::String(effect.id.clone()));
    }
    compound.set(
        "Amplifier",
        Tag::Byte(effect.amplifier.clamp(-128, 127) as i8),
    );
    compound.set("Duration", Tag::Int(effect.duration));
    compound.set("Ambient", Tag::Byte(effect.ambient as i8));
    compound.set("ShowParticles", Tag::Byte(effect.visible as i8));
    let show_icon = raw
        .and_then(|r| r.get("ShowIcon"))
        .and_then(nbt_bool)
        .unwrap_or(effect.visible);
    compound.set("ShowIcon", Tag::Byte(show_icon as i8));
    compound
}

/// Vrai si un compound `Effects[i]` brut désigne le même effet que `effect`
/// (`Id` numérique, ou `id` texte pour un effet inconnu).
fn cloud_effect_raw_matches(candidate: &Tag, effect: &crate::entity::boss::CloudEffect) -> bool {
    if let Some(id) = mob_effect_id(&effect.id) {
        candidate.get("Id").and_then(nbt_int) == Some(id)
    } else {
        candidate
            .get("id")
            .and_then(Tag::as_str)
            .is_some_and(|id| id == effect.id)
    }
}

/// Retrouve le compound d'effet brut correspondant (même `Id` numérique, ou
/// même `id` texte pour un effet inconnu ; repli sur l'index si le brut ne
/// porte pas d'identifiant).
fn matching_raw_cloud_effect<'a>(
    raw_effects: Option<&'a [Tag]>,
    effect: &crate::entity::boss::CloudEffect,
    index: usize,
) -> Option<&'a Tag> {
    let list = raw_effects?;
    list.get(index)
        .filter(|candidate| cloud_effect_raw_matches(candidate, effect))
        .or_else(|| {
            list.iter()
                .find(|candidate| cloud_effect_raw_matches(candidate, effect))
        })
}

/// NBT Java d'un nuage d'effet (`AreaEffectCloud.addAdditionalSaveData`).
///
/// Tous les champs Vanilla sont écrits depuis l'état moteur : `Age`,
/// `Duration`, `WaitTime`, `ReapplicationDelay`, `DurationOnUse`,
/// `RadiusOnUse`, `RadiusPerTick`, `Radius`, `Particle`, `Color` (seulement
/// si `fixedColor`), `Potion` (si non vide) et `Effects` (effets ajoutés
/// uniquement ; la potion de base reste dans `Potion`, comme Vanilla).
///
/// Écarts documentés : `Owner` (UUID) n'est pas modélisé et reste dans le
/// compound brut ; les champs inconnus de chaque `Effects[i]` sont conservés.
pub fn area_effect_cloud_nbt(
    raw: Option<&Tag>,
    uuid: [i32; 4],
    cloud: &crate::entity::boss::AreaEffectCloud,
) -> Tag {
    use crate::entity::boss::CloudEffect;
    let mut nbt = entity_base(raw, "minecraft:area_effect_cloud", uuid);
    nbt.set(
        "Pos",
        pos_tag(cloud.position().x, cloud.position().y, cloud.position().z),
    );
    if nbt.get("Motion").is_none() {
        nbt.set("Motion", motion_tag(0.0, 0.0, 0.0));
    }
    if nbt.get("Rotation").is_none() {
        nbt.set("Rotation", rotation_tag(0.0, 0.0));
    }
    nbt.set("Age", Tag::Int(cloud.tick_count()));
    nbt.set("Duration", Tag::Int(cloud.duration()));
    nbt.set("WaitTime", Tag::Int(cloud.wait_time()));
    nbt.set("ReapplicationDelay", Tag::Int(cloud.reapplication_delay()));
    nbt.set("DurationOnUse", Tag::Int(cloud.duration_on_use()));
    nbt.set("RadiusOnUse", Tag::Float(cloud.radius_on_use()));
    nbt.set("RadiusPerTick", Tag::Float(cloud.radius_per_tick()));
    nbt.set("Radius", Tag::Float(cloud.radius()));
    nbt.set("Particle", Tag::String(cloud_particle_name(cloud.particle()).to_string()));
    if cloud.is_fixed_color() {
        nbt.set("Color", Tag::Int(cloud.color() as i32));
    } else {
        nbt.remove("Color");
    }
    if let Some(potion) = cloud.potion() {
        nbt.set("Potion", Tag::String(potion.to_string()));
    } else {
        nbt.remove("Potion");
    }
    let effects: Vec<CloudEffect> = cloud.effects().to_vec();
    let raw_effects: Vec<Tag> = raw
        .and_then(|r| r.get("Effects"))
        .and_then(Tag::as_list)
        .map(|list| list.to_vec())
        .unwrap_or_default();
    if effects.is_empty() && raw_effects.is_empty() {
        nbt.remove("Effects");
    } else {
        let mut used = vec![false; raw_effects.len()];
        let mut out_effects = Vec::new();
        for (index, effect) in effects.iter().enumerate() {
            let raw_index = if raw_effects
                .get(index)
                .is_some_and(|candidate| {
                    !used[index] && cloud_effect_raw_matches(candidate, effect)
                }) {
                Some(index)
            } else {
                raw_effects
                    .iter()
                    .enumerate()
                    .find(|(i, candidate)| {
                        !used[*i] && cloud_effect_raw_matches(candidate, effect)
                    })
                    .map(|(i, _)| i)
            };
            let raw_effect = match raw_index {
                Some(i) => {
                    used[i] = true;
                    Some(&raw_effects[i])
                }
                None => matching_raw_cloud_effect(
                    Some(&raw_effects),
                    effect,
                    index,
                ),
            };
            out_effects.push(cloud_effect_to_nbt(effect, raw_effect));
        }
        // Entrées `Effects` non modélisées (effet inconnu du registre, entrée
        // invalide…) : conservées telles quelles, jamais perdues à l'export.
        for (index, raw_effect) in raw_effects.iter().enumerate() {
            if !used[index] {
                out_effects.push(raw_effect.clone());
            }
        }
        if out_effects.is_empty() {
            nbt.remove("Effects");
        } else {
            nbt.set(
                "Effects",
                Tag::List {
                    elem_type: 10,
                    items: out_effects,
                },
            );
        }
    }
    nbt
}

/// Convertit une entité Java `minecraft:area_effect_cloud` en
/// [`crate::entity::boss::AreaEffectCloud`].
///
/// `Age` (`tickCount`), `Duration`, `WaitTime`, `ReapplicationDelay`,
/// `DurationOnUse`, `Radius`/`RadiusOnUse`/`RadiusPerTick`, `Particle`,
/// `Color` (`fixedColor`), `Potion` (potion de base, `mapDuration(d / 4)`
/// appliqué au tick) et `Effects` (effets ajoutés) sont relus fidèlement.
/// Écart documenté : `Owner` (UUID) n'est pas modélisé ; le RNG visuel
/// repart d'une graine fixe (aucun effet sur la simulation).
pub fn area_effect_cloud_from_java(
    entity: &crate::world::java::JavaEntity,
) -> Option<crate::entity::boss::AreaEffectCloud> {
    use crate::entity::boss::{
        AreaEffectCloud, CloudEffect, CloudParticle, CLOUD_DEFAULT_DURATION,
        CLOUD_DEFAULT_RADIUS, CLOUD_DEFAULT_WAIT_TIME,
    };
    if entity.id.strip_prefix("minecraft:").unwrap_or(&entity.id) != "area_effect_cloud" {
        return None;
    }
    let raw = &entity.raw;
    let position = cgmath::Vector3::new(entity.pos.x, entity.pos.y, entity.pos.z);
    let mut cloud = AreaEffectCloud::new(position, 1);
    cloud.set_tick_count(raw.get("Age").and_then(nbt_int).unwrap_or(0));
    cloud.set_duration(raw.get("Duration").and_then(nbt_int).unwrap_or(CLOUD_DEFAULT_DURATION));
    cloud.set_wait_time(raw.get("WaitTime").and_then(nbt_int).unwrap_or(CLOUD_DEFAULT_WAIT_TIME));
    cloud.set_reapplication_delay(
        raw.get("ReapplicationDelay")
            .and_then(nbt_int)
            .unwrap_or(crate::entity::boss::CLOUD_REAPPLICATION_DELAY),
    );
    cloud.set_duration_on_use(raw.get("DurationOnUse").and_then(nbt_int).unwrap_or(0));
    cloud.set_radius_on_use(raw.get("RadiusOnUse").and_then(tag_f32_value).unwrap_or(0.0));
    cloud.set_radius_per_tick(raw.get("RadiusPerTick").and_then(tag_f32_value).unwrap_or(0.0));
    cloud.set_radius(raw.get("Radius").and_then(tag_f32_value).unwrap_or(CLOUD_DEFAULT_RADIUS));
    cloud.set_particle(match raw.get("Particle").and_then(Tag::as_str) {
        Some("minecraft:dragon_breath") | Some("dragon_breath") => CloudParticle::DragonBreath,
        _ => CloudParticle::EntityEffect,
    });
    // Ordre de `readAdditionalSaveData` : `Color` (fixedColor) avant
    // `Potion` et `Effects`, pour ne pas écraser une couleur fixée.
    if let Some(color) = raw.get("Color").and_then(nbt_int) {
        cloud.set_fixed_color(color as u32);
    }
    if let Some(potion) = raw.get("Potion").and_then(Tag::as_str) {
        cloud.set_potion(Some(potion));
    }
    if let Some(items) = raw.get("Effects").and_then(Tag::as_list) {
        for item in items {
            // `MobEffectInstance.load` : `Id` (Int, 1..33) ; un `id` texte
            // (écrit par nos exports d'effets inconnus) est toléré.
            let effect_id = item
                .get("Id")
                .and_then(nbt_int)
                .or_else(|| {
                    item.get("id")
                        .and_then(Tag::as_str)
                        .and_then(mob_effect_id)
                });
            let Some(effect_id) = effect_id else { continue };
            let Some(name) = crate::minecraft_data::mob_effect_name(effect_id) else {
                continue;
            };
            let visible = item
                .get("ShowParticles")
                .and_then(nbt_bool)
                .unwrap_or(true);
            cloud.add_effect(CloudEffect {
                id: format!("minecraft:{name}"),
                amplifier: item.get("Amplifier").and_then(nbt_int).unwrap_or(0),
                duration: item.get("Duration").and_then(nbt_int).unwrap_or(0),
                ambient: item.get("Ambient").and_then(nbt_bool).unwrap_or(false),
                visible,
                instant: crate::minecraft_data::mob_effect_is_instant(effect_id),
                color: crate::minecraft_data::mob_effect_color(effect_id),
            });
        }
    }
    Some(cloud)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::Vector3;

    fn pos_list(x: f64, y: f64, z: f64) -> Tag {
        Tag::List {
            elem_type: 6,
            items: vec![Tag::Double(x), Tag::Double(y), Tag::Double(z)],
        }
    }

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    fn zombie() -> Mob {
        let mut rng = 0x1234_5678u32;
        Mob::new(MobKind::Zombie, Vector3::new(1.5, 70.0, -3.25), &mut rng)
    }

    /// 1. UUID v4 : version + variante forcées, forme `8-4-4-4-12`.
    #[test]
    fn uuid_from_parts_version_et_variante() {
        let uuid = uuid_from_parts(0x1122_3344, 0x5566_7788, 0x99AA_BBCC, 0xDDEE_FF00);
        let b = uuid[1] as u32;
        let c = uuid[2] as u32;
        // Version 4 dans le 3e groupe (nibble bits 12-15).
        assert_eq!((b >> 12) & 0xF, 0x4, "version v4");
        // Variante RFC 4122 dans le 4e groupe (bits 30-31 = 10).
        assert_eq!((c >> 30) & 0x3, 0b10, "variante RFC 4122");
        // Les autres bits sont conservés.
        assert_eq!(uuid[0] as u32, 0x1122_3344);
        assert_eq!(b & 0xFFFF_0FFF, 0x5566_0788);
        assert_eq!(c & 0x3FFF_FFFF, 0x19AA_BBCC);
        assert_eq!(uuid[3] as u32, 0xDDEE_FF00);

        let s = uuid_to_java_string(uuid);
        assert_eq!(s.len(), 36, "8-4-4-4-12 = 36 caractères");
        let dashes: Vec<usize> = s
            .char_indices()
            .filter(|(_, c)| *c == '-')
            .map(|(i, _)| i)
            .collect();
        assert_eq!(dashes, vec![8, 13, 18, 23], "tirets aux bonnes positions");
        let groups: Vec<&str> = s.split('-').collect();
        assert!(groups[2].starts_with('4'), "3e groupe = version 4");
        assert!(
            matches!(groups[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'),
            "4e groupe = variante 10xx : {}",
            groups[3]
        );
    }

    /// 2. Aller-retour du yaw à ±epsilon.
    #[test]
    fn yaw_round_trip() {
        for x in [-180.0f32, -37.5, 0.0, 12.34, 90.0, 359.0] {
            let back = engine_yaw_to_java(java_yaw_to_engine(x));
            assert!((back - x).abs() < 1e-4, "x={x} back={back}");
        }
        // Offset exact : moteur 90° (+Z) = Java 0° (sud).
        assert_eq!(engine_yaw_to_java(90.0), 0.0);
        assert_eq!(java_yaw_to_engine(0.0), 90.0);
    }

    /// 3. `item_stack_nbt` : `tag`/`Damage` préservés pour le même id, `Count`
    /// mis à jour ; compound neuf si l'id diffère.
    #[test]
    fn item_stack_preserve_ou_reinitialise() {
        assert!(data(), "données Prismarine requises");
        let stone = crate::minecraft_data::id_by_name("stone").expect("stone");
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:stone".to_string())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Damage".to_string(), Tag::Int(7))]),
            ),
        ]);
        let out = item_stack_nbt(stone, stone, 64, Some(&raw));
        // `tag` (donc `Damage`) préservé à l'identique, `Count` réécrit.
        assert_eq!(out.get("tag"), raw.get("tag"));
        assert_eq!(
            out.get("tag")
                .and_then(|t| t.get("Damage"))
                .and_then(Tag::as_i32),
            Some(7)
        );
        assert_eq!(out.get("Count").and_then(Tag::as_i8), Some(64));
        assert_eq!(out.get("id").and_then(Tag::as_str), Some("minecraft:stone"));

        // Id différent → compound neuf sans `tag`.
        let other = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:dirt".to_string())),
            ("Count".to_string(), Tag::Byte(3)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Damage".to_string(), Tag::Int(9))]),
            ),
        ]);
        let out = item_stack_nbt(stone, stone, 2, Some(&other));
        assert!(out.get("tag").is_none(), "id différent = tag abandonné");
        assert_eq!(out.get("Count").and_then(Tag::as_i8), Some(2));
        assert_eq!(out.get("id").and_then(Tag::as_str), Some("minecraft:stone"));

        // `Count` borné à 127.
        assert_eq!(
            item_stack_nbt(stone, stone, 999, None)
                .get("Count")
                .and_then(Tag::as_i8),
            Some(127)
        );
    }

    /// 4. `item_entity_nbt(None, …)` contient tous les champs attendus.
    #[test]
    fn item_entity_none_contient_les_champs() {
        assert!(data(), "données Prismarine requises");
        let mut rng = 0xABCD_EF01u32;
        let item = ItemEntity::spawn_item(1, 1, 3, 10, 70, 10, &mut rng);
        let uuid = uuid_from_parts(1, 2, 3, 4);
        let nbt = item_entity_nbt(None, uuid, &item);
        for key in [
            "id",
            "UUID",
            "Item",
            "Pos",
            "Motion",
            "Age",
            "PickupDelay",
            "Health",
            "OnGround",
            "Rotation",
        ] {
            assert!(nbt.get(key).is_some(), "champ manquant : {key}");
        }
        assert_eq!(nbt.get("id").and_then(Tag::as_str), Some("minecraft:item"));
        assert!(matches!(nbt.get("UUID"), Some(Tag::IntArray(v)) if v.len() == 4));
        // Pos.y = y moteur − 64.
        match nbt.get("Pos").and_then(|t| t.as_list()) {
            Some(items) => {
                assert_eq!(items[1], Tag::Double((item.position.y - 64.0) as f64));
                assert_eq!(items.len(), 3);
            }
            None => panic!("Pos absent"),
        }
        assert!(matches!(
            nbt.get("Item").and_then(|t| t.as_compound()),
            Some(_)
        ));
        assert!(matches!(nbt.get("Age"), Some(Tag::Short(_))));
        assert!(matches!(nbt.get("PickupDelay"), Some(Tag::Short(_))));
        assert!(matches!(nbt.get("Health"), Some(Tag::Short(5))));
    }

    /// `ItemEntity.health` est réécrit dans `Health` (Short) à l'export Java.
    #[test]
    fn item_entity_health_reecrit_en_short() {
        assert!(data(), "données Prismarine requises");
        let mut rng = 0xBEEFu32;
        let mut item = ItemEntity::spawn_item(1, 1, 3, 10, 70, 10, &mut rng);
        item.health = 3;
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert_eq!(nbt.get("Health"), Some(&Tag::Short(3)));
    }

    /// `ItemEntity.addAdditionalSaveData` : `Thrower` est écrit (UUID IntArray)
    /// pour un mob expéditeur doté d'un UUID Java, absent pour un joueur/drop
    /// naturel.
    #[test]
    fn item_entity_thrower_uuid_java() {
        assert!(data(), "données Prismarine requises");
        let mut rng = 0xCAFEu32;
        let mut item = ItemEntity::spawn_item(1, 1, 1, 0, 70, 0, &mut rng);
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert!(nbt.get("Thrower").is_none(), "drop naturel sans Thrower");
        item.owner = Some(crate::entity::ItemOwner::Mob {
            uid: 9,
            kind: crate::entity::registry::MobKind::Piglin,
            baby: false,
            java_uuid: Some([10, 20, 30, 40]),
        });
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert_eq!(nbt.get("Thrower"), Some(&Tag::IntArray(vec![10, 20, 30, 40])));
        item.owner = Some(crate::entity::ItemOwner::Player);
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert!(nbt.get("Thrower").is_none(), "joueur local sans UUID ici");
    }

    /// `ItemEntity.addAdditionalSaveData` : `Owner` porte `ItemEntity.target`
    /// (UUID IntArray), distinct de `Thrower` ; absent quand `target` est nul,
    /// et réécrit/retiré même si le NBT brut importé contenait un ancien `Owner`.
    #[test]
    fn item_entity_target_owner_uuid_java() {
        assert!(data(), "données Prismarine requises");
        let mut rng = 0xF00Du32;
        let mut item = ItemEntity::spawn_item(1, 1, 1, 0, 70, 0, &mut rng);
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert!(nbt.get("Owner").is_none(), "drop naturel sans Owner");
        item.target = Some([11, 22, 33, 44]);
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert_eq!(nbt.get("Owner"), Some(&Tag::IntArray(vec![11, 22, 33, 44])));
        assert!(nbt.get("Thrower").is_none(), "thrower reste distinct");
        item.owner = Some(crate::entity::ItemOwner::Mob {
            uid: 1,
            kind: crate::entity::registry::MobKind::Allay,
            baby: false,
            java_uuid: Some([5, 6, 7, 8]),
        });
        let nbt = item_entity_nbt(None, uuid_from_parts(1, 2, 3, 4), &item);
        assert_eq!(nbt.get("Owner"), Some(&Tag::IntArray(vec![11, 22, 33, 44])));
        assert_eq!(nbt.get("Thrower"), Some(&Tag::IntArray(vec![5, 6, 7, 8])));
        // NBT brut contenant un `Owner` périmé : réécrit quand target existe,
        // retiré quand target est remis à nul.
        let raw = Tag::Compound(vec![
            ("Owner".into(), Tag::IntArray(vec![99, 98, 97, 96])),
        ]);
        let nbt = item_entity_nbt(Some(&raw), uuid_from_parts(1, 2, 3, 4), &item);
        assert_eq!(nbt.get("Owner"), Some(&Tag::IntArray(vec![11, 22, 33, 44])));
        item.target = None;
        let nbt = item_entity_nbt(Some(&raw), uuid_from_parts(1, 2, 3, 4), &item);
        assert!(nbt.get("Owner").is_none(), "Owner périmé retiré");
        assert!(nbt.get("Thrower").is_some());
    }

    /// 5. `mob_entity_nbt` : équipement/`CustomName` byte-identiques, mais
    /// `Pos`/`Rotation`/`Age` réécrits.
    #[test]
    fn mob_entity_preserve_equipement_et_reecrit_position() {
        assert!(data(), "données Prismarine requises");
        let raw = Tag::Compound(vec![
            (
                "ArmorItems".to_string(),
                repeated_list(10, Tag::Compound(vec![]), 4),
            ),
            (
                "HandItems".to_string(),
                repeated_list(10, Tag::Compound(vec![]), 2),
            ),
            (
                "CustomName".to_string(),
                Tag::String("\"Gérard\"".to_string()),
            ),
            ("Brain".to_string(), Tag::Compound(vec![])),
            ("Pos".to_string(), pos_tag(0.0, 0.0, 0.0)),
            ("Rotation".to_string(), rotation_tag(0.0, 0.0)),
            ("Age".to_string(), Tag::Short(1234)),
        ]);
        let mut mob = zombie();
        mob.position = Vector3::new(10.0, 80.0, 20.0);
        mob.yaw = 180.0;
        mob.head_pitch = 25.0;
        mob.breed_cooldown = 6000;
        let uuid = uuid_from_parts(9, 8, 7, 6);
        let out = mob_entity_nbt(Some(&raw), uuid, &mob);

        // Champs préservés à l'identique.
        for key in ["ArmorItems", "HandItems", "CustomName", "Brain"] {
            assert_eq!(out.get(key), raw.get(key), "{key} doit être intact");
        }
        // Champs réécrits.
        assert_ne!(out.get("Pos"), raw.get("Pos"));
        assert_ne!(out.get("Rotation"), raw.get("Rotation"));
        assert_ne!(out.get("Age"), raw.get("Age"));
        assert_eq!(out.get("Age"), Some(&Tag::Int(6000)));
        assert_eq!(out.get("ForcedAge"), Some(&Tag::Int(0)));
        // Rotation Java = yaw − 90.
        match out.get("Rotation").and_then(|t| t.as_list()) {
            Some(items) => {
                assert_eq!(items[0], Tag::Float(90.0));
                assert_eq!(items[1], Tag::Float(25.0));
            }
            None => panic!("Rotation absente"),
        }
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:zombie")
        );

        // Bébé : Age négatif.
        let mut baby = zombie();
        baby.baby = true;
        baby.baby_age = 24_000;
        let out = mob_entity_nbt(None, uuid, &baby);
        assert_eq!(out.get("Age"), Some(&Tag::Int(-24_000)));
    }

    /// NBT communs `Entity`/`Mob` : `CustomName`, `CustomNameVisible`,
    /// `Silent`, `LeftHanded`, `NoAI` lus à l'import et réécrits à l'export.
    #[test]
    fn mob_entity_champs_communs_base_roundtrip() {
        assert!(data(), "données Prismarine requises");
        let raw = Tag::Compound(vec![
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Garde\"}".to_string()),
            ),
            ("CustomNameVisible".to_string(), Tag::Byte(1)),
            ("Silent".to_string(), Tag::Byte(1)),
            ("LeftHanded".to_string(), Tag::Byte(1)),
            ("NoAI".to_string(), Tag::Byte(1)),
            ("Glowing".to_string(), Tag::Byte(1)),
            ("Invulnerable".to_string(), Tag::Byte(1)),
        ]);
        let mut mob = zombie();
        apply_variant_nbt(&raw, &mut mob);
        assert_eq!(mob.custom_name.as_deref(), Some("Garde"));
        assert!(mob.custom_name_visible);
        assert!(mob.silent);
        assert!(mob.left_handed);
        assert!(mob.no_ai);
        assert!(mob.glowing);
        assert!(mob.invulnerable);
        assert!(!mob.hurt_kind(4.0, crate::entity::mob::DamageKind::Player));
        // Description : la main principale bascule à gauche.
        assert!(!mob.render_visuals().animation.main_arm_right);

        let out = mob_entity_nbt(Some(&raw), uuid_from_parts(1, 2, 3, 4), &mob);
        assert_eq!(out.get("CustomName"), raw.get("CustomName"));
        assert_eq!(out.get("CustomNameVisible"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("Silent"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("LeftHanded"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("NoAI"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("Glowing"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("Invulnerable"), Some(&Tag::Byte(1)));

        // Mob généré par défaut : `LeftHanded` toujours écrit, les drapeaux
        // optionnels absents.
        let fresh = zombie();
        let fresh_out = new_mob_nbt(uuid_from_parts(1, 2, 3, 4), &fresh);
        assert_eq!(fresh_out.get("LeftHanded"), Some(&Tag::Byte(0)));
        assert!(fresh_out.get("CustomName").is_none());
        assert!(fresh_out.get("Silent").is_none());
        assert!(fresh_out.get("NoAI").is_none());
        assert!(fresh_out.get("CustomNameVisible").is_none());
        assert!(fresh_out.get("Glowing").is_none());
        assert!(fresh_out.get("Invulnerable").is_none());

        // Nom modifié : écrit en composant JSON 1.20.
        let mut renamed = zombie();
        renamed.custom_name = Some("Chef".to_string());
        let renamed_out =
            mob_entity_nbt(Some(&raw), uuid_from_parts(1, 2, 3, 4), &renamed);
        assert_eq!(
            renamed_out.get("CustomName").and_then(Tag::as_str),
            Some("{\"text\":\"Chef\"}")
        );
    }

    /// `Vindicator` Johnny (`Johnny` NBT + nom) et `SpellTicks` de
    /// `SpellcasterIllager` (Evoker/Illusioner) : import et export Java.
    #[test]
    fn vindicator_johnny_et_spell_ticks_roundtrip() {
        assert!(data(), "données Prismarine requises");
        let raw = Tag::Compound(vec![
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Johnny\"}".to_string()),
            ),
            ("Johnny".to_string(), Tag::Byte(1)),
            ("SpellTicks".to_string(), Tag::Int(7)),
        ]);
        let mut vindicator = mob_of(MobKind::Vindicator);
        apply_variant_nbt(&raw, &mut vindicator);
        assert_eq!(vindicator.custom_name.as_deref(), Some("Johnny"));
        assert!(vindicator.is_johnny);
        let out = mob_entity_nbt(None, uuid_from_parts(9, 8, 7, 6), &vindicator);
        assert_eq!(out.get("Johnny"), Some(&Tag::Byte(1)));

        let mut illusioner = mob_of(MobKind::Illusioner);
        apply_variant_nbt(&raw, &mut illusioner);
        assert_eq!(
            illusioner.evoker.as_ref().map(|st| st.spell_ticks),
            Some(7)
        );
        let out = mob_entity_nbt(None, uuid_from_parts(9, 8, 7, 5), &illusioner);
        assert_eq!(out.get("SpellTicks"), Some(&Tag::Int(7)));
        // Vindicator n'est pas un SpellcasterIllager : pas de SpellTicks.
        let plain = mob_entity_nbt(None, uuid_from_parts(9, 8, 7, 4), &vindicator);
        assert!(plain.get("SpellTicks").is_none());
    }

    /// 6. `new_mob_nbt` : listes d'équipement vides + chances de drop.
    #[test]
    fn new_mob_nbt_equipement_et_drops() {
        let mob = zombie();
        let uuid = uuid_from_parts(1, 1, 1, 1);
        let nbt = new_mob_nbt(uuid, &mob);

        match nbt.get("ArmorItems") {
            Some(Tag::List { elem_type, items }) => {
                assert_eq!(*elem_type, 10);
                assert_eq!(items.len(), 4, "4 slots d'armure");
                assert!(items
                    .iter()
                    .all(|t| t.as_compound().is_some_and(|v| v.is_empty())));
            }
            other => panic!("ArmorItems = {other:?}"),
        }
        match nbt.get("HandItems") {
            Some(Tag::List { items, .. }) => assert_eq!(items.len(), 2, "2 mains"),
            other => panic!("HandItems = {other:?}"),
        }
        match nbt.get("ArmorDropChances") {
            Some(Tag::List { elem_type, items }) => {
                assert_eq!(*elem_type, 5);
                assert_eq!(items.len(), 4);
                assert!(items.iter().all(|t| *t == Tag::Float(0.085)));
            }
            other => panic!("ArmorDropChances = {other:?}"),
        }
        match nbt.get("HandDropChances") {
            Some(Tag::List { items, .. }) => {
                assert_eq!(items.len(), 2);
                assert!(items.iter().all(|t| *t == Tag::Float(0.085)));
            }
            other => panic!("HandDropChances = {other:?}"),
        }
        assert_eq!(nbt.get("PersistenceRequired"), Some(&Tag::Byte(0)));

        // Slime : `Size` présent.
        let mut rng = 7u32;
        let mut slime = Mob::new(MobKind::Slime, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        slime.size = 2;
        let nbt = new_mob_nbt(uuid, &slime);
        assert_eq!(nbt.get("Size"), Some(&Tag::Int(2)));
        assert_eq!(nbt.get("id").and_then(Tag::as_str), Some("minecraft:slime"));
    }

    /// Pile d'`ItemStack` Java minimale.
    fn java_stack(id: &str, count: i8, tag: Option<Tag>) -> Tag {
        let mut stack = Tag::Compound(vec![
            ("id".to_string(), Tag::String(format!("minecraft:{id}"))),
            ("Count".to_string(), Tag::Byte(count)),
        ]);
        if let Some(tag) = tag {
            stack.set("tag", tag);
        }
        stack
    }

    /// 6b. `apply_equipment_nbt` : 4 armures + 2 mains, métadonnées et chances
    /// lues, puis export sans perte ni duplication.
    #[test]
    fn equipement_java_parse_et_round_trip() {
        assert!(data(), "données Prismarine requises");
        let head_tag = Tag::Compound(vec![
            (
                "Enchantments".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        (
                            "id".to_string(),
                            Tag::String("minecraft:protection".to_string()),
                        ),
                        ("lvl".to_string(), Tag::Short(3)),
                    ])],
                },
            ),
            ("MyModData".to_string(), Tag::String("keep-me".to_string())),
        ]);
        let sword_tag = Tag::Compound(vec![
            ("Damage".to_string(), Tag::Int(12)),
            ("RepairCost".to_string(), Tag::Int(4)),
        ]);
        let raw = Tag::Compound(vec![
            (
                "ArmorItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        java_stack("iron_boots", 1, None),
                        Tag::Compound(vec![]),
                        java_stack("diamond_chestplate", 1, None),
                        java_stack("turtle_helmet", 1, Some(head_tag.clone())),
                    ],
                },
            ),
            (
                "HandItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        java_stack("diamond_sword", 1, Some(sword_tag)),
                        java_stack("shield", 1, None),
                    ],
                },
            ),
            (
                "ArmorDropChances".to_string(),
                Tag::List {
                    elem_type: 5,
                    items: vec![
                        Tag::Float(0.0),
                        Tag::Float(0.085),
                        Tag::Float(0.1),
                        Tag::Float(1.5),
                    ],
                },
            ),
            (
                "HandDropChances".to_string(),
                Tag::List {
                    elem_type: 5,
                    items: vec![Tag::Float(2.0), Tag::Float(0.05)],
                },
            ),
        ]);
        let mut mob = zombie();
        apply_equipment_nbt(&raw, &mut mob);
        assert!(mob.equipment.from_java);
        assert!(!mob.equipment.is_empty());
        // Ordre ArmorItems : pieds, jambes, torse, tête.
        assert_eq!(
            mob.equipment.feet.stack.id,
            crate::minecraft_data::item_id_by_name("iron_boots").unwrap() as u16
        );
        assert!(mob.equipment.legs.stack.is_empty());
        assert_eq!(
            mob.equipment.chest.stack.id,
            crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16
        );
        assert_eq!(mob.equipment.armor_drop_chances, [0.0, 0.085, 0.1, 1.5]);
        assert_eq!(mob.equipment.hand_drop_chances, [2.0, 0.05]);
        // Métadonnées typées (enchantement, dégâts) + NBT brut conservé.
        let head = mob.equipment.head.meta.as_ref().expect("meta casque");
        assert_eq!(head.level("protection"), 3);
        assert_eq!(
            mob.equipment.head.raw.as_ref().and_then(|s| s.get("tag")),
            Some(&head_tag)
        );
        let sword = mob.equipment.main_hand.meta.as_ref().expect("meta épée");
        assert_eq!(sword.damage, 12);
        assert_eq!(sword.repair_cost, 4);

        // Export : listes réécrites, aucun compound dupliqué/perdu.
        let uuid = uuid_from_parts(1, 2, 3, 4);
        let out = mob_entity_nbt(Some(&raw), uuid, &mob);
        assert_eq!(out.get("ArmorItems"), raw.get("ArmorItems"));
        assert_eq!(out.get("HandItems"), raw.get("HandItems"));
        assert_eq!(out.get("ArmorDropChances"), raw.get("ArmorDropChances"));
        assert_eq!(out.get("HandDropChances"), raw.get("HandDropChances"));
        for key in ["ArmorItems", "HandItems"] {
            match out.get(key).and_then(Tag::as_list) {
                Some(items) => assert!(items.len() <= 4, "{key} non dupliquée"),
                None => panic!("{key} absente à l'export"),
            }
        }
        assert_eq!(
            out.get("ArmorItems")
                .and_then(Tag::as_list)
                .and_then(|l| l.get(3))
                .and_then(|s| s.get("tag"))
                .and_then(|t| t.get("MyModData"))
                .and_then(Tag::as_str),
            Some("keep-me"),
            "clé inconnue du tag d'item préservée"
        );

        // Un second export est idempotent (pas d'accumulation de listes).
        let out2 = mob_entity_nbt(Some(&out), uuid, &mob);
        assert_eq!(out2.get("ArmorItems"), out.get("ArmorItems"));
        assert_eq!(out2.get("HandItems"), out.get("HandItems"));

        // Ré-import : mêmes piles et mêmes chances.
        let mut again = zombie();
        apply_equipment_nbt(&out, &mut again);
        assert_eq!(again.equipment, mob.equipment);
    }

    /// 6c. Un item Java inconnu (mod) n'est pas rendu mais reste intact à
    /// l'export ; aucun panic, l'équipement est considéré non vide.
    #[test]
    fn equipement_item_inconnu_preserve() {
        assert!(data(), "données Prismarine requises");
        let unknown = Tag::Compound(vec![
            ("id".to_string(), Tag::String("mod:jetpack".to_string())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Thrust".to_string(), Tag::Int(9))]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            (
                "ArmorItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![]),
                        Tag::Compound(vec![]),
                        unknown.clone(),
                        Tag::Compound(vec![]),
                    ],
                },
            ),
            (
                "HandItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![unknown.clone(), Tag::Compound(vec![])],
                },
            ),
        ]);
        let mut mob = zombie();
        apply_equipment_nbt(&raw, &mut mob);
        assert!(mob.equipment.chest.stack.is_empty());
        assert!(!mob.equipment.chest.is_empty(), "NBT inconnu conservé");
        assert_eq!(mob.equipment.chest.raw, Some(unknown.clone()));
        // Rendu : aucune pièce d'armure, aucun objet tenu, pas de panic.
        let visuals = mob.render_visuals();
        assert!(!visuals.equipment.has_armor());
        assert!(!visuals.equipment.has_items());

        let out = mob_entity_nbt(Some(&raw), uuid_from_parts(4, 3, 2, 1), &mob);
        let armor = out
            .get("ArmorItems")
            .and_then(Tag::as_list)
            .expect("ArmorItems");
        let hands = out
            .get("HandItems")
            .and_then(Tag::as_list)
            .expect("HandItems");
        assert_eq!(armor.get(2), Some(&unknown));
        assert_eq!(hands.first(), Some(&unknown));
        assert_eq!(armor.len(), 4);
        assert_eq!(hands.len(), 2);
    }

    /// 7. `equipment_drops` : chance garantie (> 1) largue la pile d'origine
    /// (`tag`/`Damage` préservés), chance nulle ne largue rien.
    #[test]
    fn equipment_drops_garantie_et_chance_nulle() {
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
        let empty = Tag::Compound(vec![]);
        // Main droite garantie (chance 2.0), off-hand chance 0.0.
        let raw = Tag::Compound(vec![
            (
                "HandItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![sword.clone(), empty.clone()],
                },
            ),
            (
                "HandDropChances".to_string(),
                Tag::List {
                    elem_type: 5,
                    items: vec![Tag::Float(2.0), Tag::Float(0.0)],
                },
            ),
            ("ArmorItems".to_string(), repeated_list(10, empty, 4)),
        ]);
        let mut rng = 0x1234u32;
        // `recently_hit = false` suffit : la chance > 1 garantit le drop.
        let out = equipment_drops(&raw, &mut rng, false);
        assert_eq!(out.len(), 1, "un seul slot garanti");
        assert_eq!(out[0], sword, "pile d'origine byte-identique (tag/Damage)");
        // Le tag est bien conservé.
        assert_eq!(
            out[0]
                .get("tag")
                .and_then(|t| t.get("Damage"))
                .and_then(Tag::as_i32),
            Some(7)
        );
    }

    /// 8. `equipment_drops` : la malédiction de disparition bloque le drop,
    /// et sans « coup récent » une chance normale ne largue rien.
    #[test]
    fn equipment_drops_malediction_et_non_recent() {
        let cursed = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:netherite_helmet".to_string()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![(
                    "Enchantments".to_string(),
                    Tag::List {
                        elem_type: 10,
                        items: vec![Tag::Compound(vec![(
                            "id".to_string(),
                            Tag::String("minecraft:vanishing_curse".to_string()),
                        )])],
                    },
                )]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            (
                "ArmorItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![]),
                        Tag::Compound(vec![]),
                        Tag::Compound(vec![]),
                        cursed,
                    ],
                },
            ),
            (
                "ArmorDropChances".to_string(),
                repeated_list(5, Tag::Float(2.0), 4),
            ),
        ]);
        let mut rng = 0x99u32;
        assert!(
            equipment_drops(&raw, &mut rng, true).is_empty(),
            "vanishing curse : jamais largué"
        );

        // Chance normale sans coup récent : condition `(recently_hit || flag)`.
        let normal = Tag::Compound(vec![
            (
                "ArmorItems".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        Tag::Compound(vec![]),
                        Tag::Compound(vec![]),
                        Tag::Compound(vec![]),
                        Tag::Compound(vec![(
                            "id".to_string(),
                            Tag::String("minecraft:golden_helmet".to_string()),
                        )]),
                    ],
                },
            ),
            (
                "ArmorDropChances".to_string(),
                repeated_list(5, Tag::Float(0.085), 4),
            ),
        ]);
        assert!(equipment_drops(&normal, &mut rng, false).is_empty());
        // Avec coup récent et chance 1.0 (< 1 toujours vrai) : largué.
        let raw_chance_un = {
            let mut t = normal.clone();
            t.set("ArmorDropChances", repeated_list(5, Tag::Float(1.0), 4));
            t
        };
        assert_eq!(equipment_drops(&raw_chance_un, &mut rng, true).len(), 1);
    }

    /// 9. `new_mob_uuid` : v4 valide et distincte à chaque appel.
    #[test]
    fn new_mob_uuid_est_v4() {
        let mut rng = 42u32;
        let a = new_mob_uuid(&mut rng);
        let b = new_mob_uuid(&mut rng);
        assert_ne!(a, b, "deux tirages distincts");
        for uuid in [a, b] {
            assert_eq!((uuid[1] as u32 >> 12) & 0xF, 0x4, "version 4");
            assert_eq!((uuid[2] as u32 >> 30) & 0x3, 0b10, "variante RFC 4122");
        }
    }

    /// Aller-retour Java d'un villageois : `VillagerData` (`type`, `profession`,
    /// `level`) + `Xp`, position/UUID/Health, champs inconnus (`Brain`,
    /// `CustomOffer`, clé custom) préservés ; `Offers` relu et réécrit.
    #[test]
    fn villageois_round_trip_villager_data() {
        assert!(data(), "données Prismarine requises");
        let uuid = uuid_from_parts(1, 2, 3, 4);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:villager".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    (
                        "type".to_string(),
                        Tag::String("minecraft:taiga".to_string()),
                    ),
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:librarian".to_string()),
                    ),
                    ("level".to_string(), Tag::Int(4)),
                    ("CustomKey".to_string(), Tag::String("gardée".to_string())),
                ]),
            ),
            ("Xp".to_string(), Tag::Int(321)),
            ("FoodLevel".to_string(), Tag::Byte(9)),
            ("Health".to_string(), Tag::Float(17.0)),
            ("Brain".to_string(), Tag::Compound(vec![])),
            (
                "Offers".to_string(),
                compound(&[(
                    "Recipes",
                    Tag::List {
                        elem_type: 10,
                        items: vec![compound(&[
                            ("buy", stack("minecraft:emerald")),
                            ("sell", stack("minecraft:emerald")),
                            ("buyB", Tag::Compound(vec![])),
                            ("uses", Tag::Int(2)),
                            ("maxUses", Tag::Int(12)),
                            ("rewardExp", Tag::Byte(1)),
                            ("xp", Tag::Int(5)),
                            ("priceMultiplier", Tag::Float(0.05)),
                            ("specialPrice", Tag::Int(0)),
                            ("demand", Tag::Int(0)),
                            ("CustomOffer", Tag::String("gardé".to_string())),
                        ])],
                    },
                )]),
            ),
        ]);
        let mut rng = 0x5678u32;
        let mut mob = Mob::new(MobKind::Villager, Vector3::new(12.5, 70.0, -3.5), &mut rng);
        mob.villager = Some(crate::entity::villager::state_from_java(
            &raw,
            mob.position,
            &mut rng,
        ));
        mob.health = 17.0;
        mob.yaw = 135.0;
        let out = mob_entity_nbt(Some(&raw), uuid, &mob);

        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:villager")
        );
        assert_eq!(out.get("Health"), Some(&Tag::Float(17.0)));
        assert_eq!(out.get("UUID"), Some(&Tag::IntArray(uuid.to_vec())));
        assert!(out.get("Pos").is_some(), "Pos réécrit");
        assert!(out.get("Motion").is_some(), "Motion présent");
        assert!(out.get("Rotation").is_some(), "Rotation présente");

        let data_tag = out.get("VillagerData").expect("VillagerData");
        assert_eq!(
            data_tag.get("type").and_then(Tag::as_str),
            Some("minecraft:taiga")
        );
        assert_eq!(
            data_tag.get("profession").and_then(Tag::as_str),
            Some("minecraft:librarian"),
            "profession réécrite avec namespace"
        );
        assert_eq!(data_tag.get("level").and_then(Tag::as_i32), Some(4));
        assert_eq!(
            data_tag.get("CustomKey").and_then(Tag::as_str),
            Some("gardée"),
            "clé inconnue de VillagerData préservée"
        );
        assert_eq!(out.get("Xp").and_then(Tag::as_i32), Some(321));
        assert_eq!(out.get("FoodLevel"), Some(&Tag::Byte(9)));
        assert_eq!(out.get("Brain"), raw.get("Brain"), "Brain intact");
        assert_eq!(out.get("Offers"), raw.get("Offers"), "Offers brut intact");

        // Import : l'état moteur relit type/profession/niveau/XP.
        let parsed = crate::world::java::parse_entity(&out).expect("JavaEntity");
        assert_eq!(parsed.id, "minecraft:villager");
        let state = crate::entity::villager::state_from_java(
            &parsed.raw,
            cgmath::Vector3::new(parsed.pos.x, parsed.pos.y, parsed.pos.z),
            &mut rng,
        );
        assert_eq!(
            state.profession(),
            crate::minecraft_data::Profession::Librarian
        );
        assert_eq!(state.level(), 4);
        assert_eq!(state.xp(), 321);
        assert_eq!(state.food_level, 9, "FoodLevel Java relu");
        assert_eq!(state.villager_type, "taiga");
        assert_eq!(state.offers.len(), 1, "offre Java relue, pas régénérée");
        assert_eq!(state.uses, vec![2], "uses Java relus");
        assert!(matches!(state.offer_raw.as_slice(), [Some(_)]));
        // `uses` et `specialPrice` réécrits à l'export, champ inconnu préservé.
        let recipes = out
            .get("Offers")
            .and_then(|o| o.get("Recipes"))
            .and_then(Tag::as_list)
            .expect("Offers.Recipes exporté");
        assert_eq!(recipes[0].get("uses").and_then(Tag::as_i32), Some(2));
        assert_eq!(
            recipes[0].get("specialPrice").and_then(Tag::as_i32),
            Some(0)
        );
        assert_eq!(
            recipes[0].get("CustomOffer").and_then(Tag::as_str),
            Some("gardé"),
            "champ d'offre inconnu préservé"
        );
    }

    /// Villageois : `AbstractVillager`/`InventoryCarrier` — l'inventaire de
    /// 8 slots (`Inventory`) est relu dans `VillagerState` puis réécrit à
    /// l'export ; une pile inchangée garde son compound brut (enchantements,
    /// `Damage`, `CustomModelData`), une pile éditée voit sa durabilité mise à
    /// jour sans perdre son tag.
    #[test]
    fn villageois_inventaire_export_aller_retour() {
        assert!(data(), "données Prismarine requises");
        let uuid = uuid_from_parts(4, 3, 2, 1);
        let sword_tag = Tag::Compound(vec![
            (
                "Enchantments".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        (
                            "id".to_string(),
                            Tag::String("minecraft:sharpness".to_string()),
                        ),
                        ("lvl".to_string(), Tag::Short(4)),
                    ])],
                },
            ),
            ("Damage".to_string(), Tag::Int(12)),
            ("CustomModelData".to_string(), Tag::Int(7)),
        ]);
        let sword = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:diamond_sword".into())),
            ("Count".to_string(), Tag::Byte(1)),
            ("tag".to_string(), sword_tag.clone()),
        ]);
        let bread = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:bread".into())),
            ("Count".to_string(), Tag::Byte(5)),
        ]);
        let inventory = Tag::List {
            elem_type: 10,
            items: vec![sword.clone(), bread.clone()],
        };
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:villager".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    ("type".to_string(), Tag::String("minecraft:plains".into())),
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:librarian".into()),
                    ),
                    ("level".to_string(), Tag::Int(2)),
                ]),
            ),
            ("Inventory".to_string(), inventory.clone()),
            ("KeepMe".to_string(), Tag::String("gardé".into())),
        ]);
        let mut rng = 9u32;
        let mut mob = Mob::new(MobKind::Villager, Vector3::new(4.5, 70.0, 1.5), &mut rng);
        let state = crate::entity::villager::state_from_java(
            &raw,
            mob.position,
            &mut rng,
        );
        assert_eq!(state.inventory.len(), 8);
        let sword_slot = state
            .inventory
            .iter()
            .position(|slot| slot.item && slot.damage == 12)
            .expect("épée endommagée relue");
        let bread_slot = state
            .inventory
            .iter()
            .position(|slot| {
                !slot.is_empty()
                    && slot.count == 5
                    && slot != &state.inventory[sword_slot]
            })
            .expect("pain relu");
        mob.villager = Some(state);

        let out = mob_entity_nbt(Some(&raw), uuid, &mob);
        assert_eq!(
            out.get("Inventory"),
            Some(&inventory),
            "inventaire inchangé : compounds bruts réémis à l'identique"
        );
        assert_eq!(out.get("KeepMe").and_then(Tag::as_str), Some("gardé"));

        // Le runtime modifie une pile : le bread devient de l'émeraude, l'épée
        // s'use ; l'épée garde enchantements/CustomModelData et voit son
        // `Damage` réécrit.
        let state = mob.villager.as_mut().unwrap();
        state.inventory[bread_slot] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("emerald").unwrap(),
            2,
        );
        state.inventory[sword_slot].damage = 3;
        let out = mob_entity_nbt(Some(&raw), uuid, &mob);
        let items = out
            .get("Inventory")
            .and_then(Tag::as_list)
            .expect("Inventory exporté");
        assert_eq!(items.len(), 2, "seuls les slots non vides");
        assert!(items.iter().all(|item| item.get("Slot").is_none()));
        let exported_sword = items
            .iter()
            .find(|item| item.get("id").and_then(Tag::as_str) == Some("minecraft:diamond_sword"))
            .expect("épée");
        let tag = exported_sword.get("tag").expect("tag conservé");
        assert_eq!(tag.get("Damage"), Some(&Tag::Int(3)), "durabilité mise à jour");
        assert_eq!(
            tag.get("CustomModelData"),
            Some(&Tag::Int(7)),
            "champ inconnu conservé"
        );
        assert_eq!(
            tag.get("Enchantments").and_then(Tag::as_list).map(<[Tag]>::len),
            Some(1),
            "enchantement conservé"
        );
        let exported_emerald = items
            .iter()
            .find(|item| item.get("id").and_then(Tag::as_str) == Some("minecraft:emerald"))
            .expect("émeraude");
        assert_eq!(exported_emerald.get("Count"), Some(&Tag::Byte(2)));
        assert!(exported_emerald.get("tag").is_none());

        // Nouveau villageois sans inventaire : `Inventory` vide Vanilla.
        let fresh = Mob::new(MobKind::Villager, Vector3::new(0.0, 70.0, 0.0), &mut rng);
        let fresh_out = mob_entity_nbt(None, uuid, &fresh);
        assert_eq!(
            fresh_out
                .get("Inventory")
                .and_then(Tag::as_list)
                .map(<[Tag]>::len),
            Some(0)
        );
    }

    /// `Allay` (`InventoryCarrier`, `SimpleContainer(1)`) : `Inventory`,
    /// `DuplicationCooldown` et `CanDuplicate` relus puis réécrits ;
    /// enchantements/Damage/champs inconnus de la pile préservés.
    #[test]
    fn allay_inventaire_duplication_aller_retour() {
        assert!(data(), "données Prismarine requises");
        let uuid = uuid_from_parts(5, 4, 3, 2);
        let sword = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:diamond_sword".into())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    ("Damage".to_string(), Tag::Int(4)),
                    ("CustomModelData".to_string(), Tag::Int(5)),
                ]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:allay".into())),
            (
                "Inventory".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![sword.clone()],
                },
            ),
            ("DuplicationCooldown".to_string(), Tag::Long(55)),
            ("CanDuplicate".to_string(), Tag::Byte(0)),
            ("KeepMe".to_string(), Tag::Int(1)),
        ]);
        let mut rng = 13u32;
        let mut allay = Mob::new(MobKind::Allay, Vector3::new(2.5, 70.0, 3.5), &mut rng);
        apply_variant_nbt(&raw, &mut allay);
        let state = allay.allay.as_ref().expect("AllayState");
        let carried = state.inventory.expect("Inventory relu");
        assert_eq!(carried.count, 1);
        assert_eq!(carried.damage, 4);
        assert_eq!(state.duplication_cooldown, 55);
        assert!(!state.can_duplicate);

        let out = mob_entity_nbt(Some(&raw), uuid, &allay);
        assert_eq!(
            out.get("Inventory").and_then(Tag::as_list).map(|l| l.to_vec()),
            Some(vec![sword.clone()]),
            "pile inchangée : compound brut exact"
        );
        assert_eq!(out.get("DuplicationCooldown"), Some(&Tag::Long(55)));
        assert_eq!(out.get("CanDuplicate").and_then(Tag::as_i8), Some(0));
        assert_eq!(out.get("KeepMe"), Some(&Tag::Int(1)));

        // Le runtime troque la pile et remet la duplication à zéro.
        let state = allay.allay.as_mut().unwrap();
        state.inventory = Some(crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("emerald").unwrap(),
            2,
        ));
        state.duplication_cooldown = 0;
        state.can_duplicate = true;
        let out = mob_entity_nbt(Some(&raw), uuid, &allay);
        let items = out.get("Inventory").and_then(Tag::as_list).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].get("id").and_then(Tag::as_str),
            Some("minecraft:emerald")
        );
        assert_eq!(items[0].get("Count"), Some(&Tag::Byte(2)));
        assert!(items[0].get("tag").is_none());
        assert_eq!(out.get("DuplicationCooldown"), Some(&Tag::Long(0)));
        assert_eq!(out.get("CanDuplicate").and_then(Tag::as_i8), Some(1));

        // Allay neuf : `Inventory` vide, défauts Vanilla.
        let fresh = Mob::new(MobKind::Allay, Vector3::new(0.0, 70.0, 0.0), &mut rng);
        let fresh_out = mob_entity_nbt(None, uuid, &fresh);
        assert_eq!(
            fresh_out
                .get("Inventory")
                .and_then(Tag::as_list)
                .map(<[Tag]>::len),
            Some(0)
        );
        assert_eq!(fresh_out.get("DuplicationCooldown"), Some(&Tag::Long(0)));
        assert_eq!(fresh_out.get("CanDuplicate").and_then(Tag::as_i8), Some(1));
    }

    /// Piglin (`InventoryCarrier`, `SimpleContainer(8)`) : l'inventaire
    /// (`Inventory`) est relu dans `AiState.piglin_inventory` puis réécrit à
    /// l'export, en conservant le compound brut des piles inchangées.
    #[test]
    fn piglin_inventaire_aller_retour() {
        assert!(data(), "données Prismarine requises");
        let uuid = uuid_from_parts(6, 5, 4, 3);
        let sword = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:diamond_sword".into())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    ("Damage".to_string(), Tag::Int(2)),
                    ("CustomModelData".to_string(), Tag::Int(8)),
                ]),
            ),
        ]);
        let gold = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:gold_ingot".into())),
            ("Count".to_string(), Tag::Byte(3)),
        ]);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:piglin".into())),
            (
                "Inventory".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![sword.clone(), gold.clone()],
                },
            ),
            ("KeepMe".to_string(), Tag::String("ok".into())),
        ]);
        let mut rng = 17u32;
        let mut piglin = Mob::new(MobKind::Piglin, Vector3::new(1.5, 70.0, 2.5), &mut rng);
        apply_variant_nbt(&raw, &mut piglin);
        assert_eq!(piglin.ai.piglin_inventory.len(), 8);
        assert_eq!(piglin.ai.piglin_inventory[0].count, 1);
        assert_eq!(piglin.ai.piglin_inventory[0].damage, 2);
        assert_eq!(piglin.ai.piglin_inventory[1].count, 3);

        let out = mob_entity_nbt(Some(&raw), uuid, &piglin);
        assert_eq!(
            out.get("Inventory").and_then(Tag::as_list).map(|l| l.to_vec()),
            Some(vec![sword.clone(), gold.clone()]),
            "piles inchangées : compounds bruts exacts"
        );
        assert_eq!(out.get("KeepMe").and_then(Tag::as_str), Some("ok"));

        // Le runtime consomme le lingot ; l'export reflète l'état moteur.
        piglin.ai.piglin_inventory[1] = crate::inventory::ItemStack::EMPTY;
        let out = mob_entity_nbt(Some(&raw), uuid, &piglin);
        assert_eq!(
            out.get("Inventory").and_then(Tag::as_list).map(|l| l.len()),
            Some(1)
        );
    }

    /// Aller-retour Java d'un villageois zombie : `VillagerData`, `Xp`,
    /// `ConversionTime`/`ConversionPlayer`, `Offers`/`Gossips` et
    /// `ActiveEffects` (faiblesse) ; la fin de conversion transfère tout au
    /// villageois et supprime les clés de conversion à l'export.
    #[test]
    fn villageois_zombie_conversion_round_trip() {
        assert!(data(), "données Prismarine requises");
        let uuid = uuid_from_parts(9, 8, 7, 6);
        let starter = uuid_from_parts(1, 1, 2, 2);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:zombie_villager".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "VillagerData".to_string(),
                Tag::Compound(vec![
                    (
                        "type".to_string(),
                        Tag::String("minecraft:taiga".to_string()),
                    ),
                    (
                        "profession".to_string(),
                        Tag::String("minecraft:librarian".to_string()),
                    ),
                    ("level".to_string(), Tag::Int(3)),
                ]),
            ),
            ("Xp".to_string(), Tag::Int(88)),
            ("ConversionTime".to_string(), Tag::Int(120)),
            (
                "ConversionPlayer".to_string(),
                Tag::IntArray(starter.to_vec()),
            ),
            (
                "Gossips".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Target".to_string(), Tag::IntArray(starter.to_vec())),
                        (
                            "Type".to_string(),
                            Tag::String("major_positive".to_string()),
                        ),
                        ("Value".to_string(), Tag::Int(3)),
                    ])],
                },
            ),
            (
                "Offers".to_string(),
                Tag::Compound(vec![(
                    "Recipes".to_string(),
                    Tag::List {
                        elem_type: 10,
                        items: vec![Tag::Compound(vec![])],
                    },
                )]),
            ),
            (
                "ActiveEffects".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Id".to_string(), Tag::Byte(18)),
                        ("Amplifier".to_string(), Tag::Byte(0)),
                        ("Duration".to_string(), Tag::Int(600)),
                        ("ShowParticles".to_string(), Tag::Byte(1)),
                    ])],
                },
            ),
        ]);

        let mut mob = mob_of(MobKind::ZombieVillager);
        apply_variant_nbt(&raw, &mut mob);
        assert!(mob.is_converting());
        assert!(mob.has_effect("minecraft:weakness"));
        let conversion = mob.zombie_conversion.as_ref().unwrap();
        assert_eq!(conversion.villager_type, "taiga");
        assert_eq!(conversion.profession, crate::minecraft_data::Profession::Librarian);
        assert_eq!(conversion.level, 3);
        assert_eq!(conversion.villager_xp, 88);
        assert_eq!(conversion.conversion_starter, Some(starter));

        // Export avant fin : conversion et effets réécrits, Offers/Gossips
        // préservés.
        let out = mob_entity_nbt(Some(&raw), uuid, &mob);
        assert_eq!(out.get("ConversionTime").and_then(Tag::as_i32), Some(120));
        assert_eq!(
            out.get("ConversionPlayer"),
            Some(&Tag::IntArray(starter.to_vec()))
        );
        assert_eq!(out.get("Offers"), raw.get("Offers"));
        assert_eq!(out.get("Gossips"), raw.get("Gossips"));
        assert_eq!(
            out.get("VillagerData")
                .and_then(|d| d.get("profession"))
                .and_then(Tag::as_str),
            Some("minecraft:librarian")
        );
        let effects = out.get("ActiveEffects").and_then(Tag::as_list).unwrap();
        assert_eq!(
            effects[0].get("Id").and_then(Tag::as_i32),
            Some(18),
            "faiblesse écrite avec l'Id numérique Int 1.20.1"
        );

        // Fin de conversion : villageois, clés de conversion retirées, nausée
        // écrite, potin de guérison transféré.
        assert!(mob.finish_zombie_villager_conversion());
        let after = mob_entity_nbt(Some(&out), uuid, &mob);
        assert_eq!(after.get("id").and_then(Tag::as_str), Some("minecraft:villager"));
        assert!(after.get("ConversionTime").is_none());
        assert!(after.get("ConversionPlayer").is_none());
        assert_eq!(after.get("Xp").and_then(Tag::as_i32), Some(88));
        let effects = after.get("ActiveEffects").and_then(Tag::as_list).unwrap();
        assert_eq!(effects[0].get("Id").and_then(Tag::as_i32), Some(9), "nausée");
        let gossips = after.get("Gossips").and_then(Tag::as_list).unwrap();
        assert!(gossips.iter().any(|tag| {
            tag.get("Type").and_then(Tag::as_str) == Some("major_positive")
                && tag.get("Value").and_then(Tag::as_i32) == Some(23)
        }));
        // `ZombieVillager.finishConversion` transfère `tradeOffers` : l'offre du
        // zombie est relue par le villageois final (défauts Vanilla écrits).
        let recipes = after
            .get("Offers")
            .and_then(|o| o.get("Recipes"))
            .and_then(Tag::as_list)
            .expect("Offers transféré au villageois");
        assert_eq!(recipes.len(), 1);
        assert_eq!(recipes[0].get("maxUses").and_then(Tag::as_i32), Some(4));
        assert_eq!(recipes[0].get("xp").and_then(Tag::as_i32), Some(1));
        assert_eq!(recipes[0].get("uses").and_then(Tag::as_i32), Some(0));
    }

    /// Aller-retour Java d'un dragon / wither : id Vanilla, UUID, Health,
    /// Pos/Motion/Rotation, tags de phase inconnus conservés. L'export
    /// n'ajoute ni XP ni table de butin (pas de duplication).
    #[test]
    fn boss_round_trip_phase_preservee() {
        assert!(data(), "données Prismarine requises");
        for (kind, id, phase_key, phase_val) in [
            (
                MobKind::EnderDragon,
                "minecraft:ender_dragon",
                "DragonPhase",
                Tag::Int(5),
            ),
            (
                MobKind::Wither,
                "minecraft:wither",
                "Invul",
                Tag::Short(120),
            ),
        ] {
            let uuid = uuid_from_parts(7, 8, 9, 10);
            let raw = Tag::Compound(vec![
                ("id".to_string(), Tag::String(id.to_string())),
                ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
                ("Pos".to_string(), pos_tag(0.0, 70.0, 0.0)),
                ("Health".to_string(), Tag::Float(123.0)),
                ("Motion".to_string(), motion_tag(0.1, -0.2, 0.3)),
                ("Rotation".to_string(), rotation_tag(45.0, -10.0)),
                (phase_key.to_string(), phase_val.clone()),
                (
                    "CustomPhaseData".to_string(),
                    Tag::Compound(vec![("Ticks".to_string(), Tag::Int(77))]),
                ),
            ]);
            let mut rng = 0x99u32;
            let mut mob = Mob::new(kind, Vector3::new(0.0, 70.0, 0.0), &mut rng);
            mob.health = 123.0;
            mob.yaw = 135.0;
            let out = mob_entity_nbt(Some(&raw), uuid, &mob);

            assert_eq!(out.get("id").and_then(Tag::as_str), Some(id));
            assert_eq!(out.get("UUID"), Some(&Tag::IntArray(uuid.to_vec())));
            assert_eq!(out.get("Health"), Some(&Tag::Float(123.0)));
            assert_eq!(out.get("Pos"), raw.get("Pos"));
            assert!(
                out.get("Motion").is_some(),
                "Motion réécrit depuis le runtime"
            );
            assert!(out.get("Rotation").is_some());
            assert_eq!(
                out.get(phase_key),
                raw.get(phase_key),
                "{phase_key} préservé"
            );
            assert_eq!(
                out.get("CustomPhaseData"),
                raw.get("CustomPhaseData"),
                "données de phase inconnues préservées"
            );
            // Aucun champ d'XP/butin ajouté par l'export.
            for forbidden in ["Xp", "DeathLootTable", "DeathLootTableSeed", "Offers"] {
                assert!(
                    out.get(forbidden).is_none(),
                    "{forbidden} ne doit pas être inventé"
                );
            }
            let parsed = crate::world::java::parse_entity(&out).expect("JavaEntity boss");
            assert_eq!(parsed.id, id);
            assert_eq!(parsed.health, Some(123.0));
        }

        // Templates générés : UUID et tags de phase initiaux.
        let mut rng = 3u32;
        for (kind, marker) in [
            (MobKind::EnderDragon, "DragonPhase"),
            (MobKind::Wither, "Invul"),
        ] {
            let mut mob = Mob::new(kind, Vector3::new(0.0, 70.0, 0.0), &mut rng);
            let uuid = uuid_from_parts(4, 5, 6, 7);
            mob.health = kind.max_health();
            let nbt = new_mob_nbt(uuid, &mob);
            assert_eq!(nbt.get("UUID"), Some(&Tag::IntArray(uuid.to_vec())));
            assert_eq!(nbt.get("id").and_then(Tag::as_str), Some(kind.name()));
            assert!(nbt.get(marker).is_some(), "template {marker}");
            assert!(nbt.get("Health").is_some());
        }
    }

    /// Aller-retour d'une entité item enchantée : `ItemMeta` (enchantements,
    /// nom, dégâts, trim) écrit dans `Item.tag` via `write_to_nbt`, champs
    /// inconnus de l'item préservés, et métadonnées restaurées à l'import.
    #[test]
    fn item_entity_round_trip_meta() {
        assert!(data(), "données Prismarine requises");
        let uuid = uuid_from_parts(11, 12, 13, 14);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:item".to_string())),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_tag(0.0, 70.0, 0.0)),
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
                            (
                                "display".to_string(),
                                Tag::Compound(vec![(
                                    "Name".to_string(),
                                    Tag::String("\"Excalibur\"".to_string()),
                                )]),
                            ),
                            ("Damage".to_string(), Tag::Int(12)),
                            (
                                "Trim".to_string(),
                                Tag::Compound(vec![
                                    (
                                        "pattern".to_string(),
                                        Tag::String("minecraft:sentry".to_string()),
                                    ),
                                    (
                                        "material".to_string(),
                                        Tag::String("minecraft:gold".to_string()),
                                    ),
                                ]),
                            ),
                            (
                                "ModUnknown".to_string(),
                                Tag::String("à garder".to_string()),
                            ),
                        ]),
                    ),
                ]),
            ),
        ]);
        let parsed = crate::world::java::parse_entity(&raw).expect("JavaEntity item");
        let meta = parsed.item_meta.clone().expect("ItemMeta importée");
        assert_eq!(meta.level("sharpness"), 5);
        assert_eq!(meta.custom_name.as_deref(), Some("Excalibur"));
        assert_eq!(meta.damage, 12);
        assert_eq!(
            meta.trim.as_ref().map(|t| t.pattern.as_str()),
            Some("minecraft:sentry")
        );

        let mut rng = 0xABCDu32;
        let sword_id = crate::minecraft_data::item_id_by_name("diamond_sword")
            .and_then(|id| u16::try_from(id).ok())
            .expect("diamond_sword");
        let mut item = ItemEntity::spawn_item(sword_id, 0, 1, 0, 0, 0, &mut rng);
        item.java_uuid = Some(uuid);
        item.meta = Some(meta.clone());
        let out = item_entity_nbt(Some(&raw), uuid, &item);
        let stack = out.get("Item").expect("Item");
        assert_eq!(
            stack.get("id").and_then(Tag::as_str),
            Some("minecraft:diamond_sword")
        );
        let tag = stack.get("tag").expect("tag");
        assert_eq!(
            tag.get("ModUnknown").and_then(Tag::as_str),
            Some("à garder"),
            "champ inconnu préservé"
        );
        assert_eq!(tag.get("Damage").and_then(Tag::as_i32), Some(12));
        assert!(tag.get("Enchantments").is_some());
        assert!(tag.get("Trim").is_some());

        // Ré-import : mêmes métadonnées.
        let again = crate::world::java::parse_entity(&out).expect("ré-import");
        assert_eq!(again.item_meta.as_ref(), Some(&meta));
    }

    // ── Variantes Vanilla (NBT ↔ MobVariantData) ─────────────────────────────

    fn mob_of(kind: MobKind) -> Mob {
        let mut rng = 0x2468_ACE0u32;
        Mob::new(kind, Vector3::new(1.5, 70.0, -3.25), &mut rng)
    }

    fn compound(entries: &[(&str, Tag)]) -> Tag {
        Tag::Compound(
            entries
                .iter()
                .map(|(key, value)| (key.to_string(), value.clone()))
                .collect(),
        )
    }

    fn stack(id: &str) -> Tag {
        compound(&[("id", Tag::String(id.to_string())), ("Count", Tag::Byte(1))])
    }

    /// Chat (`variant` String ou index, `CollarColor`) : aller-retour NBT sans
    /// perdre les clés inconnues.
    #[test]
    fn nbt_animaux_equide_renard_tortue_etat_animation() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        // Cheval : `EatingHaystack`.
        let mut horse = mob_of(MobKind::Horse);
        apply_variant_nbt(&compound(&[("EatingHaystack", Tag::Byte(1))]), &mut horse);
        assert!(horse.horse_anim.as_ref().unwrap().eating);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &horse);
        assert_eq!(out.get("EatingHaystack").and_then(Tag::as_i8), Some(1));

        // Renard : `Sitting` + `Crouching` (en plus de `Sleeping`).
        let mut fox = mob_of(MobKind::Fox);
        apply_variant_nbt(
            &compound(&[
                ("Sitting", Tag::Byte(1)),
                ("Crouching", Tag::Byte(1)),
                ("Sleeping", Tag::Byte(1)),
            ]),
            &mut fox,
        );
        assert!(fox.sitting && fox.in_sitting_pose);
        assert!(fox.fox_anim.as_ref().unwrap().crouching);
        assert_eq!(fox.variants.fox_sleeping, Some(true));
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &fox);
        assert_eq!(out.get("Sitting").and_then(Tag::as_i8), Some(1));
        assert_eq!(out.get("Crouching").and_then(Tag::as_i8), Some(1));
        assert_eq!(out.get("Sleeping").and_then(Tag::as_i8), Some(1));

        // Tortue : `HasEgg`.
        let mut turtle = mob_of(MobKind::Turtle);
        apply_variant_nbt(&compound(&[("HasEgg", Tag::Byte(1))]), &mut turtle);
        assert!(turtle.turtle.as_ref().unwrap().has_egg);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &turtle);
        assert_eq!(out.get("HasEgg").and_then(Tag::as_i8), Some(1));
    }

    #[test]
    fn variante_chat_parse_et_round_trip() {
        let mut cat = mob_of(MobKind::Cat);
        let raw = compound(&[
            ("variant", Tag::String("minecraft:jellie".to_string())),
            ("CollarColor", Tag::Byte(12)),
            ("ModUnknown", Tag::String("à garder".to_string())),
        ]);
        apply_variant_nbt(&raw, &mut cat);
        assert_eq!(cat.variants.cat, Some(CatVariant::Jellie));
        assert_eq!(cat.variants.cat_collar, Some(SheepColor::Brown));

        let out = mob_entity_nbt(Some(&raw), [1, 2, 3, 4], &cat);
        assert_eq!(
            out.get("variant").and_then(Tag::as_str),
            Some("minecraft:jellie")
        );
        assert_eq!(out.get("CollarColor").and_then(Tag::as_i8), Some(12));
        assert_eq!(
            out.get("ModUnknown").and_then(Tag::as_str),
            Some("à garder"),
            "clé inconnue préservée"
        );

        // Ré-import idempotent.
        let mut again = mob_of(MobKind::Cat);
        apply_variant_nbt(&out, &mut again);
        assert_eq!(again.variants, cat.variants);

        // Ancienne forme numérique (`variant` Int 3 = siamois).
        let legacy = compound(&[("variant", Tag::Int(3))]);
        let mut old_cat = mob_of(MobKind::Cat);
        apply_variant_nbt(&legacy, &mut old_cat);
        assert_eq!(old_cat.variants.cat, Some(CatVariant::Siamese));
    }

    /// Mouton, loup, cheval : couleurs, tonte, marques et armure.
    #[test]
    fn variantes_mouton_loup_cheval() {
        let mut sheep = mob_of(MobKind::Sheep);
        apply_variant_nbt(
            &compound(&[("Sheared", Tag::Byte(1)), ("Color", Tag::Byte(14))]),
            &mut sheep,
        );
        assert_eq!(sheep.variants.sheep_sheared, Some(true));
        assert_eq!(sheep.variants.sheep_color, Some(SheepColor::Red));
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &sheep);
        assert_eq!(out.get("Sheared").and_then(Tag::as_i8), Some(1));
        assert_eq!(out.get("Color").and_then(Tag::as_i8), Some(14));

        let mut wolf = mob_of(MobKind::Wolf);
        apply_variant_nbt(&compound(&[("CollarColor", Tag::Byte(9))]), &mut wolf);
        assert_eq!(wolf.variants.wolf_collar, Some(SheepColor::Cyan));

        // `Variant` empaqueté : couleur 4 (noir) | marques 3 (white dots) << 8.
        let mut horse = mob_of(MobKind::Horse);
        let raw = compound(&[
            ("Variant", Tag::Int(4 | 3 << 8)),
            ("ArmorItem", stack("minecraft:diamond_horse_armor")),
        ]);
        apply_variant_nbt(&raw, &mut horse);
        assert_eq!(horse.variants.horse_color, Some(HorseColor::Black));
        assert_eq!(horse.variants.horse_marking, Some(HorseMarking::WhiteDots));
        assert_eq!(horse.variants.horse_armor, Some(HorseArmor::Diamond));
        let out = mob_entity_nbt(Some(&raw), [1, 2, 3, 4], &horse);
        assert_eq!(out.get("Variant").and_then(Tag::as_i32), Some(4 | 3 << 8));
        assert_eq!(
            out.get("ArmorItem")
                .and_then(|s| s.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:diamond_horse_armor")
        );
    }

    /// Perroquet, axolotl, poisson tropical, lapin, renard, lama, mooshroom et
    /// villageois : clés numériques/chaînes et valeurs par défaut Vanilla.
    #[test]
    fn variantes_numeriques_et_templates() {
        let mut parrot = mob_of(MobKind::Parrot);
        apply_variant_nbt(&compound(&[("Variant", Tag::Int(4))]), &mut parrot);
        assert_eq!(parrot.variants.parrot, Some(ParrotVariant::Gray));

        let mut axolotl = mob_of(MobKind::Axolotl);
        apply_variant_nbt(&compound(&[("Variant", Tag::Int(3))]), &mut axolotl);
        assert_eq!(axolotl.variants.axolotl, Some(AxolotlVariant::Cyan));

        // Poisson tropical : motif `spotty` (id 5, base large) + couleurs
        // bleue (11) et rouge (14).
        let fish = TropicalFishVariant {
            shape: TropicalFishShape::Large,
            pattern: TropicalFishPattern::Spotty,
            base_color: SheepColor::Blue,
            pattern_color: SheepColor::Red,
        };
        let packed = tropical_fish_packed(&fish);
        let mut tropical = mob_of(MobKind::TropicalFish);
        apply_variant_nbt(&compound(&[("Variant", Tag::Int(packed))]), &mut tropical);
        assert_eq!(tropical.variants.tropical_fish, Some(fish));
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &tropical);
        assert_eq!(out.get("Variant").and_then(Tag::as_i32), Some(packed));

        let mut rabbit = mob_of(MobKind::Rabbit);
        apply_variant_nbt(
            &compound(&[("RabbitType", Tag::Int(99)), ("MoreCarrotTicks", Tag::Int(40))]),
            &mut rabbit,
        );
        assert_eq!(rabbit.variants.rabbit, Some(RabbitVariant::Killer));
        assert_eq!(rabbit.more_carrot_ticks, 40);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &rabbit);
        assert_eq!(out.get("RabbitType").and_then(Tag::as_i32), Some(99));
        assert_eq!(out.get("MoreCarrotTicks").and_then(Tag::as_i32), Some(40));

        let mut fox = mob_of(MobKind::Fox);
        apply_variant_nbt(
            &compound(&[
                ("Type", Tag::String("snow".to_string())),
                ("Sleeping", Tag::Byte(1)),
            ]),
            &mut fox,
        );
        assert_eq!(fox.variants.fox, Some(FoxVariant::Snow));
        assert_eq!(fox.variants.fox_sleeping, Some(true));

        let mut llama = mob_of(MobKind::Llama);
        apply_variant_nbt(
            &compound(&[
                ("Variant", Tag::Int(3)),
                ("DecorItem", stack("minecraft:red_carpet")),
            ]),
            &mut llama,
        );
        assert_eq!(llama.variants.llama_color, Some(LlamaColor::Gray));
        assert_eq!(
            llama.variants.llama_decor,
            Some(LlamaDecor::Carpet(SheepColor::Red))
        );
        assert_eq!(llama.variants.llama_trader, Some(false));

        let mut trader = mob_of(MobKind::TraderLlama);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &trader);
        assert_eq!(
            out.get("DecorItem")
                .and_then(|s| s.get("id"))
                .and_then(Tag::as_str)
                .map(|id| id.contains("trader")),
            Some(true),
            "template lama marchand : décor trader"
        );
        apply_variant_nbt(&out, &mut trader);
        assert_eq!(trader.variants.llama_decor, Some(LlamaDecor::Trader));
        assert_eq!(trader.variants.llama_trader, Some(true));

        let mut mooshroom = mob_of(MobKind::Mooshroom);
        let moo_raw = compound(&[
            ("Type", Tag::String("brown".to_string())),
            ("EffectId", Tag::Int(16)),
            ("EffectDuration", Tag::Int(100)),
        ]);
        apply_variant_nbt(&moo_raw, &mut mooshroom);
        assert_eq!(mooshroom.variants.mooshroom, Some(MooshroomVariant::Brown));
        assert_eq!(mooshroom.variants.mooshroom_effect_id, Some(16));
        assert_eq!(mooshroom.variants.mooshroom_effect_duration, 100);
        let out = mob_entity_nbt(Some(&moo_raw), [1, 2, 3, 4], &mooshroom);
        assert_eq!(out.get("EffectId").and_then(Tag::as_i32), Some(16));
        assert_eq!(out.get("EffectDuration").and_then(Tag::as_i32), Some(100));
        // Effet vidé (bol) : les deux clés sont retirées à l'export.
        mooshroom.variants.mooshroom_effect_id = None;
        mooshroom.variants.mooshroom_effect_duration = 0;
        let out = mob_entity_nbt(Some(&moo_raw), [1, 2, 3, 4], &mooshroom);
        assert!(out.get("EffectId").is_none());
        assert!(out.get("EffectDuration").is_none());
        // Id d'effet inconnu : `MobEffect.byId` null, ignoré.
        let mut invalid = mob_of(MobKind::Mooshroom);
        apply_variant_nbt(
            &compound(&[("EffectId", Tag::Int(999))]),
            &mut invalid,
        );
        assert_eq!(invalid.variants.mooshroom_effect_id, None);

        // Panda : `MainGene`/`HiddenGene` relus et réécrits.
        let mut panda = mob_of(MobKind::Panda);
        apply_variant_nbt(
            &compound(&[
                ("MainGene", Tag::String("brown".to_string())),
                ("HiddenGene", Tag::String("weak".to_string())),
            ]),
            &mut panda,
        );
        assert_eq!(panda.variants.panda_main_gene, Some(PandaGene::Brown));
        assert_eq!(panda.variants.panda_hidden_gene, Some(PandaGene::Weak));
        assert_eq!(panda.panda_variant(), PandaGene::Normal, "récessif non exprimé");
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &panda);
        assert_eq!(out.get("MainGene").and_then(Tag::as_str), Some("brown"));
        assert_eq!(out.get("HiddenGene").and_then(Tag::as_str), Some("weak"));

        // Chèvre : `IsScreamingGoat`.
        let mut goat = mob_of(MobKind::Goat);
        apply_variant_nbt(
            &compound(&[("IsScreamingGoat", Tag::Byte(1))]),
            &mut goat,
        );
        assert!(goat.goat.as_ref().is_some_and(|g| g.screaming));
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &goat);
        assert_eq!(out.get("IsScreamingGoat").and_then(Tag::as_i8), Some(1));

        // Villageois : `VillagerData` typé, prioritaire à l'export.
        let mut villager = mob_of(MobKind::Villager);
        apply_variant_nbt(
            &compound(&[(
                "VillagerData",
                compound(&[
                    ("type", Tag::String("minecraft:desert".to_string())),
                    ("profession", Tag::String("minecraft:librarian".to_string())),
                    ("level", Tag::Int(5)),
                ]),
            )]),
            &mut villager,
        );
        assert_eq!(villager.variants.villager_type, Some(VillagerType::Desert));
        assert_eq!(
            villager.variants.villager_profession,
            Some(VillagerProfession::Librarian)
        );
        assert_eq!(
            villager.variants.villager_level,
            Some(VillagerLevel::Master)
        );
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &villager);
        let data = out.get("VillagerData").expect("VillagerData");
        assert_eq!(
            data.get("type").and_then(Tag::as_str),
            Some("minecraft:desert")
        );
        assert_eq!(
            data.get("profession").and_then(Tag::as_str),
            Some("minecraft:librarian")
        );
        assert_eq!(data.get("level").and_then(Tag::as_i32), Some(5));
    }

    /// Variantes inconnues : aucun panic, champ laissé vide et NBT brut
    /// (y compris la valeur inconnue) préservé à l'export.
    #[test]
    fn variante_inconnue_sans_panic_et_preservee() {
        let mut cat = mob_of(MobKind::Cat);
        let raw = compound(&[
            (
                "variant",
                Tag::String("minecraft:robe_inexistante".to_string()),
            ),
            ("CollarColor", Tag::Byte(99)),
        ]);
        apply_variant_nbt(&raw, &mut cat);
        assert_eq!(cat.variants.cat, None);
        assert_eq!(cat.variants.cat_collar, None);
        let out = mob_entity_nbt(Some(&raw), [1, 2, 3, 4], &cat);
        assert_eq!(
            out.get("variant").and_then(Tag::as_str),
            Some("minecraft:robe_inexistante"),
            "valeur inconnue non réécrite"
        );
        assert_eq!(out.get("CollarColor").and_then(Tag::as_i8), Some(99));

        let mut horse = mob_of(MobKind::Horse);
        apply_variant_nbt(&compound(&[("Variant", Tag::Int(i32::MAX))]), &mut horse);
        assert_eq!(horse.variants.horse_color, None);
        assert_eq!(horse.variants.horse_marking, None);

        let mut rabbit = mob_of(MobKind::Rabbit);
        apply_variant_nbt(&compound(&[("RabbitType", Tag::Int(12345))]), &mut rabbit);
        assert_eq!(rabbit.variants.rabbit, None);

        // Poisson tropical : entier arbitraire → valeurs par défaut, sans panic.
        let mut tropical = mob_of(MobKind::TropicalFish);
        apply_variant_nbt(&compound(&[("Variant", Tag::Int(-1))]), &mut tropical);
        assert!(tropical.variants.tropical_fish.is_some());

        // Mouton avec un id de couleur hors bornes.
        let mut sheep = mob_of(MobKind::Sheep);
        apply_variant_nbt(&compound(&[("Color", Tag::Byte(-1))]), &mut sheep);
        assert_eq!(sheep.variants.sheep_color, None);
    }

    /// `EntityTag` d'une pile : surtype d'œuf (`id`), champs communs du mob
    /// (`CustomName`, `NoAI`, `Age`, `Health`, `NoGravity`, `PersistenceRequired`)
    /// et champs d'armor stand (drapeaux, pose, équipement, `DisabledSlots`).
    #[test]
    fn entity_tag_sur_oeuf_et_armor_stand() {
        data();
        let tag = compound(&[
            ("id", Tag::String("minecraft:sheep".to_string())),
            ("CustomName", Tag::String("{\"text\":\"Mouton\"}".to_string())),
            ("NoAI", Tag::Byte(1)),
            ("NoGravity", Tag::Byte(1)),
            ("PersistenceRequired", Tag::Byte(1)),
            ("Age", Tag::Int(-5)),
            ("Health", Tag::Float(4.0)),
        ]);
        assert_eq!(
            entity_tag_mob_kind(MobKind::Pig, Some(&tag)),
            MobKind::Sheep
        );
        assert_eq!(
            entity_tag_mob_kind(MobKind::Pig, Some(&compound(&[("id", Tag::String("minecraft:inconnu".to_string()))]))),
            MobKind::Pig
        );
        assert_eq!(entity_tag_mob_kind(MobKind::Pig, None), MobKind::Pig);

        let mut mob = mob_of(MobKind::Sheep);
        apply_entity_tag_to_mob(&tag, &mut mob);
        assert_eq!(mob.custom_name.as_deref(), Some("Mouton"));
        assert!(mob.no_ai && mob.no_gravity && mob.persistence_required);
        assert!(mob.baby);
        assert_eq!(mob.baby_age, 5);
        assert!((mob.health - 4.0).abs() < 1e-6);

        // Armor stand : pose de tête, bras visibles, nom, slot désactivé.
        let stand_tag = compound(&[
            ("CustomName", Tag::String("{\"text\":\"Sentinelle\"}".to_string())),
            ("ShowArms", Tag::Byte(1)),
            ("NoBasePlate", Tag::Byte(1)),
            ("Invisible", Tag::Byte(0)),
            ("DisabledSlots", Tag::Int(48)),
            (
                "Pose",
                compound(&[("Head", Tag::List {
                    elem_type: 5,
                    items: vec![Tag::Float(10.0), Tag::Float(20.0), Tag::Float(30.0)],
                })]),
            ),
            (
                "HandItems",
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        compound(&[
                            ("id", Tag::String("minecraft:diamond_sword".to_string())),
                            ("Count", Tag::Byte(1)),
                        ]),
                        Tag::Compound(Vec::new()),
                    ],
                },
            ),
        ]);
        let mut stand = crate::entity::armor_stand::ArmorStand::new(
            cgmath::Vector3::new(0.0, 64.0, 0.0),
            90.0,
            Some([1, 2, 3, 4]),
        );
        apply_armor_stand_entity_tag(&stand_tag, &mut stand);
        assert_eq!(stand.custom_name.as_deref(), Some("Sentinelle"));
        assert!(stand.show_arms && stand.no_base_plate && !stand.invisible);
        assert_eq!(stand.disabled_slots, 48);
        assert_eq!(
            stand.pose(crate::entity::armor_stand::PosePart::Head),
            crate::entity::armor_stand::Rotations::new(10.0, 20.0, 30.0)
        );
        assert!(!stand.equipment.main_hand.stack.is_empty());
        assert_eq!(stand.yaw, 90.0, "lacet de pose conservé");
    }

    /// Templates de mobs générés (`new_mob_nbt`, aucun `raw`) : clés Vanilla
    /// par défaut pour que Java reconnaisse la variante.
    #[test]
    fn templates_generes_ecrivent_les_variantes() {
        let cat = mob_of(MobKind::Cat);
        let nbt = new_mob_nbt([1, 2, 3, 4], &cat);
        assert_eq!(
            nbt.get("variant").and_then(Tag::as_str),
            Some("minecraft:black"),
            "robe par défaut Vanilla (`Cat.defineSynchedData`)"
        );
        assert_eq!(nbt.get("CollarColor").and_then(Tag::as_i8), Some(14));

        let sheep = mob_of(MobKind::Sheep);
        let nbt = new_mob_nbt([1, 2, 3, 4], &sheep);
        assert_eq!(nbt.get("Sheared").and_then(Tag::as_i8), Some(0));
        assert_eq!(nbt.get("Color").and_then(Tag::as_i8), Some(0));

        let horse = mob_of(MobKind::Horse);
        let nbt = new_mob_nbt([1, 2, 3, 4], &horse);
        assert_eq!(nbt.get("Variant").and_then(Tag::as_i32), Some(0));
        assert!(nbt.get("ArmorItem").is_none(), "cheval généré sans armure");

        let fox = mob_of(MobKind::Fox);
        let nbt = new_mob_nbt([1, 2, 3, 4], &fox);
        assert_eq!(nbt.get("Type").and_then(Tag::as_str), Some("red"));
        assert_eq!(nbt.get("Sleeping").and_then(Tag::as_i8), Some(0));

        let mooshroom = mob_of(MobKind::Mooshroom);
        assert_eq!(
            new_mob_nbt([1, 2, 3, 4], &mooshroom)
                .get("Type")
                .and_then(Tag::as_str),
            Some("red")
        );

        let parrot = mob_of(MobKind::Parrot);
        assert_eq!(
            new_mob_nbt([1, 2, 3, 4], &parrot)
                .get("Variant")
                .and_then(Tag::as_i32),
            Some(0)
        );

        // Un cheval importé sans donnée typée ne voit pas ses clés réécrites.
        let raw = compound(&[("Variant", Tag::Int(513))]);
        let out = mob_entity_nbt(Some(&raw), [1, 2, 3, 4], &horse);
        assert_eq!(out.get("Variant").and_then(Tag::as_i32), Some(513));
    }

    /// Cadre d'objet : NBT aller-retour (`Pos`, `Tile*`, `Facing`, `Item`,
    /// `ItemRotation`, UUID) et conservation de l'item.
    #[test]
    fn cadre_item_nbt_aller_retour() {
        use crate::entity::decoration::{Decoration, ItemFrame};
        use crate::world::chunk::Face;
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let uuid = [11, 22, 33, 44];
        let mut frame = ItemFrame::new([4, 70, -3], Face::West, true, Some(uuid));
        frame.rotation = 5;
        frame.item = crate::inventory::ItemStack {
            id: crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16,
            count: 1,
            item: true,
            ..Default::default()
        };
        let decoration = Decoration::Frame(frame.clone());
        let nbt = decoration_nbt(None, uuid, &decoration);
        assert_eq!(nbt.get("TileX").and_then(Tag::as_i32), Some(4));
        assert_eq!(nbt.get("TileY").and_then(Tag::as_i32), Some(6), "Y Java = 70−64");
        assert_eq!(nbt.get("Facing").and_then(Tag::as_i8), Some(4), "WEST");
        assert_eq!(nbt.get("ItemRotation").and_then(Tag::as_i8), Some(5));

        let entity = crate::world::java::JavaEntity {
            id: "minecraft:glow_item_frame".to_string(),
            pos: cgmath::Point3::new(4.5, 70.5, -3.5),
            health: None,
            item: None,
            item_meta: None,
            uuid: Some(uuid),
            raw: nbt,
        };
        let back = decoration_from_java(&entity).expect("cadre relu");
        let Decoration::Frame(back) = back else {
            panic!("type relu");
        };
        assert_eq!(back.tile, frame.tile);
        assert_eq!(back.direction, frame.direction);
        assert_eq!(back.rotation, frame.rotation);
        assert_eq!(back.item, frame.item);
        assert_eq!(back.glow, frame.glow);
        assert_eq!(back.uuid, frame.uuid);
        assert!(back.item_raw.is_some(), "compound Item préservé");
    }

    /// Tableau : variante + direction + UUID aller-retour, dimensions
    /// retrouvées depuis la table Vanilla.
    #[test]
    fn tableau_nbt_aller_retour() {
        use crate::entity::decoration::{Decoration, Painting};
        use crate::world::chunk::Face;
        let uuid = [91, 92, 93, 94];
        let painting = Painting::new(
            [0, 64, 0],
            Face::North,
            "donkey_kong",
            Some(uuid),
        )
        .unwrap();
        let decoration = Decoration::Painting(painting.clone());
        let nbt = decoration_nbt(None, uuid, &decoration);
        assert_eq!(nbt.get("Facing").and_then(Tag::as_i8), Some(2), "NORTH");
        assert_eq!(
            nbt.get("variant").and_then(Tag::as_str),
            Some("minecraft:donkey_kong")
        );
        let entity = crate::world::java::JavaEntity {
            id: "minecraft:painting".to_string(),
            pos: cgmath::Point3::new(0.5, 64.5, 0.03125),
            health: None,
            item: None,
            item_meta: None,
            uuid: Some(uuid),
            raw: nbt,
        };
        let back = decoration_from_java(&entity).expect("tableau relu");
        assert_eq!(back, decoration);
    }

    /// Armor stand : flags, poses non par défaut, équipement et aller-retour.
    #[test]
    fn armor_stand_nbt_round_trip() {
        use crate::entity::armor_stand::{ArmorStand, EquipSlot, PosePart, Rotations};
        assert!(data(), "données Prismarine requises");
        let uuid = [1, 2, 3, 4];
        let mut stand = ArmorStand::new(Vector3::new(4.5, 70.0, -2.5), 135.0, Some(uuid));
        stand.small = true;
        stand.show_arms = true;
        stand.no_base_plate = true;
        stand.invisible = true;
        stand.disabled_slots = (1 << 8) | (1 << 20);
        stand.set_pose(PosePart::Head, Rotations::new(10.0, 20.0, 30.0));
        stand.set_pose(PosePart::LeftArm, Rotations::new(0.0, 0.0, 0.0));
        stand.custom_name = Some("Sentinelle".to_string());
        let helmet = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_u16("iron_helmet").unwrap(),
            1,
        );
        let mut helmet_meta = crate::minecraft_data::ItemMeta::new();
        assert!(helmet_meta.add("protection", 4));
        helmet_meta.trim = Some(crate::minecraft_data::ArmorTrim {
            pattern: "minecraft:coast".into(),
            material: "minecraft:gold".into(),
        });
        stand.set_equipped_item(
            EquipSlot::Head,
            crate::entity::mob::EquippedItem {
                stack: helmet,
                meta: Some(helmet_meta.clone()),
                raw: None,
                drop_chance: 0.085,
            },
        );
        stand.set_item(
            EquipSlot::MainHand,
            crate::inventory::ItemStack::new_item(
                crate::minecraft_data::item_id_u16("stick").unwrap(),
                1,
            ),
        );
        let nbt = armor_stand_nbt(None, uuid, &stand);
        assert_eq!(nbt.get("id").and_then(Tag::as_str), Some("minecraft:armor_stand"));
        assert_eq!(
            nbt.get("CustomName")
                .and_then(Tag::as_str)
                .map(crate::minecraft_data::component_plain_text)
                .as_deref(),
            Some("Sentinelle")
        );
        assert_eq!(nbt.get("Small").and_then(Tag::as_i8), Some(1));
        assert_eq!(nbt.get("ShowArms").and_then(Tag::as_i8), Some(1));
        assert_eq!(nbt.get("NoBasePlate").and_then(Tag::as_i8), Some(1));
        assert_eq!(nbt.get("Invisible").and_then(Tag::as_i8), Some(1));
        assert_eq!(nbt.get("DisabledSlots").and_then(Tag::as_i32), Some(stand.disabled_slots));
        assert_eq!(
            nbt.get("ArmorItems").and_then(Tag::as_list).map(<[Tag]>::len),
            Some(4)
        );
        assert_eq!(
            nbt.get("HandItems").and_then(Tag::as_list).map(<[Tag]>::len),
            Some(2)
        );
        // Seules les poses non par défaut sont écrites.
        let pose = nbt.get("Pose").and_then(|t| t.as_compound()).unwrap();
        assert!(pose.iter().any(|(k, _)| k == "Head"));
        assert!(!pose.iter().any(|(k, _)| k == "Body"));
        assert!(pose.iter().any(|(k, _)| k == "LeftArm"));

        let entity = crate::world::java::JavaEntity {
            id: "minecraft:armor_stand".to_string(),
            pos: cgmath::Point3::new(4.5, 70.0, -2.5),
            health: Some(20.0),
            item: None,
            item_meta: None,
            uuid: Some(uuid),
            raw: nbt,
        };
        let back = armor_stand_from_java(&entity).expect("armor stand relu");
        assert!((back.yaw - 135.0).abs() < 1e-4, "yaw {}", back.yaw);
        assert!(back.small && back.show_arms && back.no_base_plate && back.invisible);
        assert_eq!(back.disabled_slots, stand.disabled_slots);
        assert_eq!(back.pose(PosePart::Head), Rotations::new(10.0, 20.0, 30.0));
        assert_eq!(back.pose(PosePart::Body), crate::entity::armor_stand::DEFAULT_BODY_POSE);
        assert_eq!(back.item(EquipSlot::Head).stack, helmet);
        assert_eq!(back.item(EquipSlot::Head).meta.as_ref(), Some(&helmet_meta));
        assert!(back.has_item_in_slot(EquipSlot::MainHand));
        assert_eq!(back.custom_name.as_deref(), Some("Sentinelle"));
    }

    /// Cheval-squelette : `SkeletonTrap` et `SkeletonTrapTime` sont lus puis
    /// réécrits par `mob_entity_nbt` (NBT `SkeletonHorse.addAdditionalSaveData`).
    #[test]
    fn skeleton_horse_trap_nbt_roundtrip() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 9u32;
        let mut horse = Mob::new(
            MobKind::SkeletonHorse,
            Vector3::new(1.0, 64.0, 2.0),
            &mut rng,
        );
        horse.skeleton_trap = true;
        horse.skeleton_trap_time = 321;
        let out = mob_entity_nbt(None, [4, 3, 2, 1], &horse);
        assert_eq!(out.get("SkeletonTrap").and_then(Tag::as_i8), Some(1));
        assert_eq!(out.get("SkeletonTrapTime").and_then(Tag::as_i32), Some(321));
        let mut back = Mob::new(
            MobKind::SkeletonHorse,
            Vector3::new(0.0, 64.0, 0.0),
            &mut rng,
        );
        apply_variant_nbt(&out, &mut back);
        assert!(back.skeleton_trap);
        assert_eq!(back.skeleton_trap_time, 321);
    }

    /// Cheval : `Tame`/`Owner`/`SaddleItem`/`ArmorItem`/`ChestedHorse`/
    /// `Items` sont lus puis réécrits par `mob_entity_nbt`.
    #[test]
    fn horse_nbt_roundtrip_equipment_and_chest() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 3u32;
        let saddle = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:saddle".to_string())),
            ("Count".to_string(), Tag::Byte(1)),
        ]);
        let armor = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_horse_armor".to_string()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
        ]);
        let attr = |name: &str, base: f64| {
            Tag::Compound(vec![
                ("Name".to_string(), Tag::String(name.to_string())),
                ("Base".to_string(), Tag::Double(base)),
            ])
        };
        let horse_raw = Tag::Compound(vec![
            ("Tame".to_string(), Tag::Byte(1)),
            ("Owner".to_string(), Tag::IntArray(vec![10, 20, 30, 40])),
            ("SaddleItem".to_string(), saddle.clone()),
            ("ArmorItem".to_string(), armor),
            (
                "Attributes".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        attr("minecraft:generic.max_health", 24.0),
                        attr("minecraft:generic.movement_speed", 0.2814),
                        attr("minecraft:horse.jump_strength", 0.7351),
                    ],
                },
            ),
        ]);
        let mut horse = Mob::new(MobKind::Horse, Vector3::new(2.0, 64.0, 3.0), &mut rng);
        apply_variant_nbt(&horse_raw, &mut horse);
        assert!(horse.horse_tamed);
        assert_eq!(horse.horse_owner, Some([10, 20, 30, 40]));
        assert!(horse.horse_saddled);
        assert_eq!(horse.variants.horse_armor, Some(HorseArmor::Diamond));
        assert!((horse.horse_max_health - 24.0).abs() < 1e-6);
        assert!((horse.horse_movement_speed - 0.2814).abs() < 1e-6);
        assert!((horse.horse_jump_strength - 0.7351).abs() < 1e-6);

        let out = mob_entity_nbt(None, [1, 2, 3, 4], &horse);
        assert_eq!(
            out.get("Attributes").and_then(Tag::as_list).map(<[Tag]>::len),
            Some(3),
            "trois attributs de cheval"
        );
        assert_eq!(out.get("Tame").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            out.get("Owner"),
            Some(&Tag::IntArray(vec![10, 20, 30, 40]))
        );
        assert!(out.get("SaddleItem").is_some());
        assert!(out.get("ArmorItem").is_some());

        let mut again = Mob::new(MobKind::Horse, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        apply_variant_nbt(&out, &mut again);
        assert_eq!(again.horse_owner, horse.horse_owner);
        assert!(again.horse_saddled);
        assert_eq!(again.variants.horse_armor, Some(HorseArmor::Diamond));
        assert!((again.horse_max_health - 24.0).abs() < 1e-6);
        assert!((again.horse_movement_speed - 0.2814).abs() < 1e-6);
        assert!((again.horse_jump_strength - 0.7351).abs() < 1e-6);

        // Âne : `ChestedHorse` + `Items` (slots Java 2..16).
        let stone = Tag::Compound(vec![
            ("Slot".to_string(), Tag::Byte(2)),
            ("id".to_string(), Tag::String("minecraft:stone".to_string())),
            ("Count".to_string(), Tag::Byte(12)),
        ]);
        let donkey_raw = Tag::Compound(vec![
            ("Tame".to_string(), Tag::Byte(1)),
            ("ChestedHorse".to_string(), Tag::Byte(1)),
            ("SaddleItem".to_string(), saddle),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![stone],
                },
            ),
        ]);
        let mut donkey = Mob::new(MobKind::Donkey, Vector3::new(4.0, 64.0, 3.0), &mut rng);
        apply_variant_nbt(&donkey_raw, &mut donkey);
        assert!(donkey.horse_chest);
        assert_eq!(donkey.horse_storage[0].count, 12);
        let out = mob_entity_nbt(None, [5, 6, 7, 8], &donkey);
        assert_eq!(out.get("ChestedHorse").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            out.get("Items").and_then(Tag::as_list).map(<[Tag]>::len),
            Some(1),
            "un seul slot non vide"
        );
        let mut donkey2 = Mob::new(MobKind::Donkey, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        apply_variant_nbt(&out, &mut donkey2);
        assert!(donkey2.horse_chest);
        assert_eq!(donkey2.horse_storage[0].count, 12);
    }

    /// Bateau-coffre : `Type`, `Items` (avec `tag` complet) et position sont
    /// importés puis réécrits sans perdre les enchantements/durabilité de la
    /// pile inchangée.
    #[test]
    fn bateau_coffre_items_et_tag_aller_retour() {
        assert!(data(), "données Prismarine requises");
        let uuid = [1, 2, 3, 4];
        let enchant = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:sharpness".into())),
            ("lvl".to_string(), Tag::Short(3)),
        ]);
        let sword_tag = Tag::Compound(vec![
            (
                "Enchantments".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![enchant.clone()],
                },
            ),
            ("Damage".to_string(), Tag::Int(7)),
            ("CustomModelData".to_string(), Tag::Int(42)),
        ]);
        let sword = Tag::Compound(vec![
            ("Slot".to_string(), Tag::Byte(0)),
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            ("tag".to_string(), sword_tag.clone()),
        ]);
        let raw = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:chest_boat".into())),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![
                        Tag::Double(1.5),
                        Tag::Double(2.0),
                        Tag::Double(-3.5),
                    ],
                },
            ),
            ("Type".to_string(), Tag::String("oak".into())),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![sword.clone()],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("entité bateau");
        let mut boat = boat_from_java(&entity).expect("bateau moteur");
        assert!(boat.chest);
        assert_eq!(boat.kind, crate::world::vehicle::BoatKind::Oak);
        assert_eq!(boat.inventory[0].count, 1);
        // Le joueur ajoute une pile dans un autre slot.
        boat.inventory[2] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("diamond").unwrap() as u16,
            3,
        );
        boat.position.x += 2.0;
        boat.velocity = Vector3::new(0.1, -0.2, 0.3);
        let out = boat_entity_nbt(Some(&raw), uuid, &boat);
        assert_eq!(out.get("Type").and_then(Tag::as_str), Some("oak"));
        let pos = out.get("Pos").and_then(Tag::as_list).unwrap();
        assert_eq!(pos[0], Tag::Double(3.5));
        let items = out.get("Items").and_then(Tag::as_list).unwrap();
        assert_eq!(items.len(), 2, "deux piles non vides");
        assert_eq!(
            items[0].get("tag"),
            Some(&sword_tag),
            "tag complet de la pile inchangée préservé"
        );
        assert_eq!(items[0].get("Slot"), Some(&Tag::Byte(0)));
        assert_eq!(
            items[1].get("id").and_then(Tag::as_str),
            Some("minecraft:diamond")
        );
        assert_eq!(items[1].get("Slot"), Some(&Tag::Byte(2)));
        assert_eq!(items[1].get("Count"), Some(&Tag::Byte(3)));
    }

    /// `ItemMeta` de véhicule : l'import Java peuple `inventory_meta`/
    /// `inventory_raw` ; une métadonnée éditée (nom, dégâts, enchantement) est
    /// réécrite à l'export en conservant les champs inconnus du compound brut.
    #[test]
    fn bateau_meta_editee_et_raw_preserve() {
        assert!(data(), "données Prismarine requises");
        let uuid = [21, 22, 23, 24];
        let raw_stack = Tag::Compound(vec![
            ("Slot".to_string(), Tag::Byte(0)),
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    ("Damage".to_string(), Tag::Int(4)),
                    ("CustomModelData".to_string(), Tag::Int(77)),
                ]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chest_boat".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(1.5, 6.0, 2.5)),
            ("Type".to_string(), Tag::String("oak".into())),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![raw_stack],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity bateau");
        let mut boat = boat_from_java(&entity).expect("bateau");
        assert_eq!(boat.inventory[0].damage, 4);
        assert_eq!(boat.inventory_meta.len(), 27);
        assert_eq!(boat.inventory_raw.len(), 27);
        let meta = boat.inventory_meta[0].as_ref().expect("ItemMeta");
        assert_eq!(meta.damage, 4);
        assert!(boat.inventory_raw[0].is_some());

        // Édition runtime : nom + durabilité + enchantement, champ inconnu
        // `CustomModelData` conservé.
        let meta = boat.inventory_meta[0].as_mut().unwrap();
        meta.custom_name = Some("Tranchant".into());
        meta.damage = 9;
        assert!(meta.add("sharpness", 3));
        boat.inventory[0].damage = 9;
        let out = boat_entity_nbt(Some(&raw), uuid, &boat);
        let items = out.get("Items").and_then(Tag::as_list).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        let tag = item.get("tag").expect("tag");
        assert_eq!(tag.get("Damage"), Some(&Tag::Int(9)));
        assert_eq!(tag.get("CustomModelData"), Some(&Tag::Int(77)));
        let display = tag.get("display").expect("display.Name");
        assert!(display
            .get("Name")
            .and_then(Tag::as_str)
            .is_some_and(|name| name.contains("Tranchant")));
        let enchants = tag.get("Enchantments").and_then(Tag::as_list).unwrap();
        assert_eq!(enchants.len(), 1);
        assert_eq!(enchants[0].get("lvl"), Some(&Tag::Short(3)));
        assert_eq!(item.get("Damage"), Some(&Tag::Int(9)));
    }

    /// Wagonnet-conteneur : `Items` réécrits ; wagonnet de TNT : `TNTFuse`
    /// Int (-1 quand désamorcé).
    #[test]
    fn wagonnet_items_et_tntfuse_aller_retour() {
        assert!(data(), "données Prismarine requises");
        let uuid = [9, 8, 7, 6];
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chest_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![
                        Tag::Double(0.5),
                        Tag::Double(10.0),
                        Tag::Double(0.5),
                    ],
                },
            ),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Slot".to_string(), Tag::Byte(4)),
                        ("id".to_string(), Tag::String("minecraft:emerald".into())),
                        ("Count".to_string(), Tag::Byte(5)),
                        (
                            "tag".to_string(),
                            Tag::Compound(vec![("Damage".to_string(), Tag::Int(2))]),
                        ),
                    ])],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("entité wagonnet");
        let mut cart = minecart_from_java(&entity).expect("wagonnet moteur");
        assert_eq!(cart.kind, crate::world::vehicle::MinecartKind::Chest);
        assert_eq!(cart.inventory[4].count, 5);
        cart.inventory[0] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("stone").unwrap() as u16,
            1,
        );
        let out = minecart_entity_nbt(Some(&raw), uuid, &cart);
        let items = out.get("Items").and_then(Tag::as_list).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|item| {
            item.get("Slot") == Some(&Tag::Byte(4))
                && item.get("tag").and_then(|t| t.get("Damage")) == Some(&Tag::Int(2))
        }), "tag de la pile inchangée préservé");

        let tnt_raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:tnt_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(0.0), Tag::Double(0.0), Tag::Double(0.0)],
                },
            ),
            ("TNTFuse".to_string(), Tag::Int(40)),
        ]);
        let tnt_entity = crate::world::java::parse_entity(&tnt_raw).expect("tnt");
        let mut tnt = minecart_from_java(&tnt_entity).expect("wagonnet TNT");
        assert_eq!(tnt.fuse, Some(40));
        tnt.fuse = None;
        let tnt_out = minecart_entity_nbt(Some(&tnt_raw), uuid, &tnt);
        assert_eq!(tnt_out.get("TNTFuse"), Some(&Tag::Int(-1)));

        // Le wagonnet-fourneau Vanilla n'écrit pas `Items` : ses 3 slots
        // moteur ne doivent pas produire un faux inventaire Java.
        let furnace_raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:furnace_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(0.0), Tag::Double(0.0), Tag::Double(0.0)],
                },
            ),
            ("PushX".to_string(), Tag::Double(0.5)),
            ("Fuel".to_string(), Tag::Short(12)),
        ]);
        let furnace_entity =
            crate::world::java::parse_entity(&furnace_raw).expect("fourneau");
        let mut furnace = minecart_from_java(&furnace_entity).expect("wagonnet fourneau");
        furnace.inventory[0] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("coal").unwrap() as u16,
            1,
        );
        let furnace_out = minecart_entity_nbt(Some(&furnace_raw), uuid, &furnace);
        assert!(furnace_out.get("Items").is_none());
        assert_eq!(
            furnace_out.get("PushX"),
            Some(&Tag::Double(0.5)),
            "champ non modélisé préservé"
        );
    }

    /// Wagonnets générateur et bloc de commande : NBT Java
    /// (`BaseSpawner.save` / `BaseCommandBlock.save`) importé et réexporté,
    /// champs inconnus préservés.
    #[test]
    fn wagonnet_spawner_et_command_block_nbt_aller_retour() {
        assert!(data(), "données Prismarine requises");
        use crate::entity::registry::MobKind;
        let uuid = [5, 6, 7, 8];
        let spawner_raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:spawner_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(0.5), Tag::Double(0.0), Tag::Double(0.5)],
                },
            ),
            ("Delay".to_string(), Tag::Short(111)),
            ("MinSpawnDelay".to_string(), Tag::Short(200)),
            ("MaxSpawnDelay".to_string(), Tag::Short(800)),
            ("SpawnRange".to_string(), Tag::Short(4)),
            ("CustomTag".to_string(), Tag::String("gardé".into())),
            (
                "SpawnData".to_string(),
                Tag::Compound(vec![(
                    "entity".to_string(),
                    Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:zombie".into()),
                    )]),
                )]),
            ),
            (
                "SpawnPotentials".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        (
                            "data".to_string(),
                            Tag::Compound(vec![(
                                "entity".to_string(),
                                Tag::Compound(vec![(
                                    "id".to_string(),
                                    Tag::String("minecraft:skeleton".into()),
                                )]),
                            )]),
                        ),
                        ("weight".to_string(), Tag::Int(3)),
                    ])],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&spawner_raw).expect("spawner_minecart");
        let mut cart = minecart_from_java(&entity).expect("wagonnet générateur");
        let st = cart.spawner.as_ref().unwrap();
        assert_eq!(st.spawn_delay, 111);
        assert_eq!(st.entity, Some(MobKind::Zombie));
        assert_eq!(st.potentials.len(), 1);
        assert_eq!(st.potentials[0].entity, Some(MobKind::Skeleton));
        assert_eq!(st.potentials[0].weight, 3);
        cart.spawner.as_mut().unwrap().spawn_delay = 222;
        let out = minecart_entity_nbt(Some(&spawner_raw), uuid, &cart);
        assert_eq!(out.get("Delay"), Some(&Tag::Short(222)));
        assert_eq!(
            out.get("CustomTag").and_then(Tag::as_str),
            Some("gardé"),
            "champ inconnu conservé"
        );
        let re_entity = crate::world::java::parse_entity(&out).expect("réexport");
        let re = minecart_from_java(&re_entity).unwrap();
        assert_eq!(re.spawner.as_ref().unwrap().spawn_delay, 222);

        let cmd_raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:command_block_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(1.0), Tag::Double(0.0), Tag::Double(1.0)],
                },
            ),
            ("Command".to_string(), Tag::String("say wagon".into())),
            ("SuccessCount".to_string(), Tag::Int(4)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Wagon\"}".into()),
            ),
            ("TrackOutput".to_string(), Tag::Byte(1)),
            (
                "LastOutput".to_string(),
                Tag::String("{\"text\":\"wagon\"}".into()),
            ),
            ("UpdateLastExecution".to_string(), Tag::Byte(1)),
            ("LastExecution".to_string(), Tag::Long(42)),
        ]);
        let cmd_entity = crate::world::java::parse_entity(&cmd_raw).expect("command_minecart");
        let mut cmd_cart = minecart_from_java(&cmd_entity).expect("wagonnet commande");
        let data = cmd_cart.command_block.as_ref().unwrap();
        assert_eq!(data.command, "say wagon");
        assert_eq!(data.success_count, 4);
        assert_eq!(data.custom_name.as_deref(), Some("Wagon"));
        assert_eq!(data.last_output.as_deref(), Some("wagon"));
        assert_eq!(data.last_execution, 42);
        assert!(data.track_output);
        cmd_cart.command_block.as_mut().unwrap().success_count = 9;
        let cmd_out = minecart_entity_nbt(Some(&cmd_raw), uuid, &cmd_cart);
        assert_eq!(cmd_out.get("SuccessCount"), Some(&Tag::Int(9)));
        assert_eq!(cmd_out.get("LastExecution"), Some(&Tag::Long(42)));
        assert_eq!(
            cmd_out.get("Command").and_then(Tag::as_str),
            Some("say wagon")
        );
    }

    /// Wagonnet de butin (`MinecartChest` de mineshaft) : `LootTable` +
    /// `LootTableSeed` écrits à l'export (`ContainerEntity.addChestVehicleSaveData`),
    /// `Items` omis tant que la table est en attente, relus par
    /// `minecart_from_java` (inventaire vidé) ; seed nul omis.
    #[test]
    fn wagonnet_loot_table_et_seed_aller_retour() {
        assert!(data(), "données Prismarine requises");
        let uuid = [1, 2, 3, 4];
        let mut cart = crate::world::vehicle::Minecart::new(
            crate::world::vehicle::MinecartKind::Chest,
            cgmath::Vector3::new(10.5, 66.5, 12.5),
        );
        cart.loot_table = Some("chests/abandoned_mineshaft".to_string());
        cart.loot_table_seed = 0x1122_3344_5566_7788;
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:chest_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            (
                "Pos".to_string(),
                Tag::List {
                    elem_type: 6,
                    items: vec![Tag::Double(10.5), Tag::Double(2.5), Tag::Double(12.5)],
                },
            ),
        ]);
        let out = minecart_entity_nbt(Some(&raw), uuid, &cart);
        assert_eq!(
            out.get("LootTable").and_then(Tag::as_str),
            Some("minecraft:chests/abandoned_mineshaft")
        );
        assert_eq!(
            out.get("LootTableSeed").and_then(Tag::as_i64),
            Some(0x1122_3344_5566_7788)
        );
        assert!(
            out.get("Items").is_none(),
            "ContainerEntity : LootTable présent ⇒ pas d'Items"
        );
        let entity = crate::world::java::parse_entity(&out).expect("entité wagonnet");
        let back = minecart_from_java(&entity).expect("wagonnet moteur");
        assert_eq!(
            back.loot_table.as_deref(),
            Some("chests/abandoned_mineshaft")
        );
        assert_eq!(back.loot_table_seed, 0x1122_3344_5566_7788);
        assert!(back.inventory.iter().all(|s| s.is_empty()));

        // Seed 0 : `LootTableSeed` n'est pas écrit (Vanilla).
        cart.loot_table_seed = 0;
        let out0 = minecart_entity_nbt(Some(&raw), uuid, &cart);
        assert!(out0.get("LootTableSeed").is_none());
        assert_eq!(
            out0.get("LootTable").and_then(Tag::as_str),
            Some("minecraft:chests/abandoned_mineshaft")
        );
        // Sans table : `Items` réécrits et `LootTable` retiré.
        cart.loot_table = None;
        cart.inventory[0] = crate::inventory::ItemStack::new_item(
            crate::minecraft_data::item_id_by_name("gold_ingot").unwrap() as u16,
            2,
        );
        let out_plain = minecart_entity_nbt(Some(&raw), uuid, &cart);
        assert!(out_plain.get("LootTable").is_none());
        assert!(out_plain.get("LootTableSeed").is_none());
        assert!(out_plain.get("Items").is_some(), "inventaire exporté");
    }

    /// Slots cheval : `SaddleItem`, `ArmorItem` et `Items` 2..16 conservent le
    /// compound brut (enchantements/durabilité) ; une armure retirée est
    /// supprimée.
    #[test]
    fn cheval_slots_conservent_le_tag_et_retirent_armure() {
        assert!(data(), "données Prismarine requises");
        let mut rng = 7u32;
        let saddle = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:saddle".into())),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("CustomModelData".to_string(), Tag::Int(9))]),
            ),
        ]);
        let armor = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_horse_armor".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Damage".to_string(), Tag::Int(4))]),
            ),
        ]);
        let stored = Tag::Compound(vec![
            ("Slot".to_string(), Tag::Byte(2)),
            (
                "id".to_string(),
                Tag::String("minecraft:diamond_sword".into()),
            ),
            ("Count".to_string(), Tag::Byte(1)),
            (
                "tag".to_string(),
                Tag::Compound(vec![
                    ("Damage".to_string(), Tag::Int(11)),
                    (
                        "Enchantments".to_string(),
                        Tag::List {
                            elem_type: 10,
                            items: vec![Tag::Compound(vec![
                                (
                                    "id".to_string(),
                                    Tag::String("minecraft:unbreaking".into()),
                                ),
                                ("lvl".to_string(), Tag::Short(2)),
                            ])],
                        },
                    ),
                ]),
            ),
        ]);
        let raw = Tag::Compound(vec![
            ("Tame".to_string(), Tag::Byte(1)),
            ("SaddleItem".to_string(), saddle.clone()),
            ("ArmorItem".to_string(), armor.clone()),
            ("ChestedHorse".to_string(), Tag::Byte(1)),
            (
                "Items".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![stored.clone()],
                },
            ),
        ]);
        let mut horse = Mob::new(MobKind::Horse, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        apply_variant_nbt(&raw, &mut horse);
        assert!(horse.horse_saddled);
        assert_eq!(horse.variants.horse_armor, Some(HorseArmor::Diamond));
        let out = mob_entity_nbt(Some(&raw), [3, 3, 3, 3], &horse);
        assert_eq!(out.get("SaddleItem"), Some(&saddle));
        assert_eq!(out.get("ArmorItem"), Some(&armor));
        let items = out.get("Items").and_then(Tag::as_list).unwrap();
        assert_eq!(items, &[stored]);

        horse.variants.horse_armor = None;
        let out = mob_entity_nbt(Some(&raw), [3, 3, 3, 3], &horse);
        assert!(out.get("ArmorItem").is_none(), "armure retirée");
    }

    /// Cadre vidé : `Item`/`ItemRotation`/`ItemDropChance` ne doivent pas
    /// survivre dans le NBT exporté.
    #[test]
    fn cadre_vide_retire_les_cles_item() {
        assert!(data(), "données Prismarine requises");
        use crate::entity::decoration::{Decoration, ItemFrame};
        use crate::world::chunk::Face;
        let uuid = [4, 5, 6, 7];
        let frame = ItemFrame::new([0, 64, 0], Face::North, false, Some(uuid));
        let raw = Tag::Compound(vec![
            (
                "Item".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:stone".into())),
                    ("Count".to_string(), Tag::Byte(1)),
                ]),
            ),
            ("ItemRotation".to_string(), Tag::Byte(4)),
            ("ItemDropChance".to_string(), Tag::Float(1.0)),
        ]);
        let out = decoration_nbt(Some(&raw), uuid, &Decoration::Frame(frame));
        assert!(out.get("Item").is_none());
        assert!(out.get("ItemRotation").is_none());
        assert!(out.get("ItemDropChance").is_none());
    }

    /// Apprivoisement / amour / âge : `Owner`/`Sitting`/`Trusting`/`Temper`,
    /// `Age`/`ForcedAge`/`InLove`/`LoveCause` (Int Vanilla) aller-retour.
    #[test]
    fn etat_reproduction_et_apprivoisement_nbt() {
        assert!(data(), "données Prismarine requises");
        let owner = [10, 20, 30, 40];
        let cause = [1, -2, 3, -4];
        let raw = compound(&[
            ("Owner", Tag::IntArray(owner.to_vec())),
            ("Sitting", Tag::Byte(1)),
            ("CollarColor", Tag::Byte(9)),
            ("Age", Tag::Int(-24_000)),
            ("ForcedAge", Tag::Int(2_400)),
            ("InLove", Tag::Int(0)),
            ("LoveCause", Tag::IntArray(cause.to_vec())),
        ]);
        let mut wolf = mob_of(MobKind::Wolf);
        apply_variant_nbt(&raw, &mut wolf);
        assert!(wolf.tame);
        assert_eq!(wolf.owner, Some(owner));
        assert!(wolf.sitting);
        assert!(wolf.baby);
        assert_eq!(wolf.baby_age, 24_000);
        assert_eq!(wolf.forced_age, 2_400);
        assert_eq!(wolf.love_cause, Some(cause));
        assert_eq!(wolf.variants.wolf_collar, Some(SheepColor::Cyan));
        wolf.in_love = 600;
        let out = mob_entity_nbt(Some(&raw), [4, 3, 2, 1], &wolf);
        assert_eq!(out.get("Age"), Some(&Tag::Int(-24_000)));
        assert_eq!(out.get("ForcedAge"), Some(&Tag::Int(2_400)));
        assert_eq!(out.get("InLove"), Some(&Tag::Int(600)));
        assert_eq!(
            out.get("LoveCause"),
            Some(&Tag::IntArray(cause.to_vec()))
        );
        assert_eq!(
            out.get("Owner"),
            Some(&Tag::IntArray(owner.to_vec()))
        );
        assert_eq!(out.get("Sitting").and_then(Tag::as_i8), Some(1));
        assert_eq!(out.get("CollarColor").and_then(Tag::as_i8), Some(9));
        let mut again = mob_of(MobKind::Wolf);
        apply_variant_nbt(&out, &mut again);
        assert!(again.tame && again.sitting && again.baby);
        assert_eq!(again.owner, Some(owner));
        assert_eq!(again.in_love, 600);
        assert_eq!(again.love_cause, Some(cause));
        assert_eq!(again.forced_age, 2_400);
        assert_eq!(again.baby_age, 24_000);

        // Ancien Owner en chaîne UUID (OldUsersConverter).
        let mut legacy = mob_of(MobKind::Cat);
        apply_variant_nbt(
            &compound(&[("Owner", Tag::String("0a141e28-323c-4650-5a64-6e78829cad00".into()))]),
            &mut legacy,
        );
        assert!(legacy.tame);
        assert_eq!(legacy.owner, Some([0x0a14_1e28, 0x323c_4650, 0x5a64_6e78, 0x829c_ad00u32 as i32]));

        // Ocelot : Trusting.
        let mut ocelot = mob_of(MobKind::Ocelot);
        apply_variant_nbt(&compound(&[("Trusting", Tag::Byte(1))]), &mut ocelot);
        assert!(ocelot.trusting);
        let nbt = mob_entity_nbt(None, [1, 2, 3, 4], &ocelot);
        assert_eq!(nbt.get("Trusting").and_then(Tag::as_i8), Some(1));
        let mut ocelot2 = mob_of(MobKind::Ocelot);
        apply_variant_nbt(&nbt, &mut ocelot2);
        assert!(ocelot2.trusting);

        // Cheval : Temper.
        let mut horse = mob_of(MobKind::Horse);
        apply_variant_nbt(
            &compound(&[
                ("Tame", Tag::Byte(1)),
                ("Owner", Tag::IntArray(owner.to_vec())),
                ("Temper", Tag::Int(42)),
            ]),
            &mut horse,
        );
        assert!(horse.horse_tamed);
        assert_eq!(horse.horse_owner, Some(owner));
        assert_eq!(horse.horse_temper, 42);
        let nbt = mob_entity_nbt(None, [5, 6, 7, 8], &horse);
        assert_eq!(nbt.get("Temper"), Some(&Tag::Int(42)));
        assert_eq!(nbt.get("Tame").and_then(Tag::as_i8), Some(1));
        assert_eq!(
            nbt.get("Owner"),
            Some(&Tag::IntArray(owner.to_vec()))
        );
        let mut horse2 = mob_of(MobKind::Horse);
        apply_variant_nbt(&nbt, &mut horse2);
        assert_eq!(horse2.horse_temper, 42);
        assert_eq!(horse2.horse_owner, Some(owner));
    }

    /// Cristal de l'End : `Pos`, `BeamTarget` (optionnel), `ShowBottom` et
    /// UUID relus puis réécrits à l'identique (`EndCrystal.java`) ; défauts
    /// Vanilla sans `BeamTarget`/`ShowBottom` ; `BeamTarget` retiré à l'export
    /// quand il est nul.
    #[test]
    fn end_crystal_nbt_import_export_round_trip() {
        let uuid = uuid_from_parts(1, 2, 3, 4);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:end_crystal".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_tag(10.5, 100.0, -4.5)),
            (
                "BeamTarget".to_string(),
                Tag::Compound(vec![
                    ("X".to_string(), Tag::Int(3)),
                    ("Y".to_string(), Tag::Int(80)),
                    ("Z".to_string(), Tag::Int(-2)),
                ]),
            ),
            ("ShowBottom".to_string(), Tag::Byte(0)),
            (
                "CustomName".to_string(),
                Tag::String("{\"text\":\"Cristal\"}".to_string()),
            ),
        ]);
        let entity =
            crate::world::java::parse_entity(&raw).expect("JavaEntity cristal");
        let crystal = end_crystal_from_java(&entity).expect("EndCrystal");
        assert!((crystal.position.x - 10.5).abs() < 1e-4);
        assert!((crystal.position.y - 100.0).abs() < 1e-4, "y moteur");
        assert!((crystal.position.z + 4.5).abs() < 1e-4);
        assert!(crystal.alive);
        assert_eq!(
            crystal.beam_target,
            Some([3, 144, -2]),
            "BeamTarget converti en y moteur (+64)"
        );
        assert!(!crystal.show_bottom);
        assert_eq!(crystal.time, 0);
        assert!(!crystal.invulnerable && !crystal.removed);

        let out = end_crystal_nbt(Some(&raw), uuid, &crystal);
        assert_eq!(
            out, raw,
            "aller-retour NBT identique (Pos/BeamTarget/ShowBottom/UUID, champs inconnus préservés)"
        );
        let again_entity =
            crate::world::java::parse_entity(&out).expect("ré-import");
        let again = end_crystal_from_java(&again_entity).expect("cristal relu");
        assert_eq!(again, crystal);

        // Sans `BeamTarget`/`ShowBottom` : défauts Vanilla (`None`, `true`).
        let no_beam = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:end_crystal".to_string()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_tag(0.5, 77.0, 0.5)),
        ]);
        let entity =
            crate::world::java::parse_entity(&no_beam).expect("cristal minimal");
        let mut crystal = end_crystal_from_java(&entity).expect("cristal minimal");
        assert_eq!(crystal.beam_target, None);
        assert!(crystal.show_bottom, "show_bottom par défaut true");
        crystal.beam_target = Some([1, 70, 2]);
        let exported = end_crystal_nbt(Some(&no_beam), uuid, &crystal);
        assert_eq!(
            exported.get("BeamTarget"),
            Some(&Tag::Compound(vec![
                ("X".to_string(), Tag::Int(1)),
                ("Y".to_string(), Tag::Int(6)),
                ("Z".to_string(), Tag::Int(2)),
            ]))
        );
        assert_eq!(exported.get("ShowBottom"), Some(&Tag::Byte(1)));
        // Retour à `None` : la clé disparaît (Vanilla n'écrit BeamTarget que
        // non nul).
        crystal.beam_target = None;
        let exported = end_crystal_nbt(Some(&exported), uuid, &crystal);
        assert!(exported.get("BeamTarget").is_none());

        // `BeamTarget` non compound ignoré (Vanilla : `contains("BeamTarget", 10)`).
        let bad_beam = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:end_crystal".to_string()),
            ),
            ("Pos".to_string(), pos_tag(0.5, 77.0, 0.5)),
            ("BeamTarget".to_string(), Tag::Int(5)),
        ]);
        let bad = crate::world::java::parse_entity(&bad_beam).unwrap();
        assert_eq!(end_crystal_from_java(&bad).unwrap().beam_target, None);

        // Autre id : ignoré.
        let stand = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:armor_stand".to_string()),
            ),
            ("Pos".to_string(), pos_tag(0.0, 64.0, 0.0)),
        ]);
        assert!(
            end_crystal_from_java(&crate::world::java::parse_entity(&stand).unwrap())
                .is_none()
        );

        // Export d'un cristal neuf (sans brut) : champs Vanilla requis.
        let fresh = crate::entity::boss::EndCrystal::new(Vector3::new(2.5, 80.0, -1.5));
        let nbt = end_crystal_nbt(None, uuid, &fresh);
        assert_eq!(
            nbt.get("id").and_then(Tag::as_str),
            Some("minecraft:end_crystal")
        );
        assert_eq!(nbt.get("UUID"), Some(&Tag::IntArray(uuid.to_vec())));
        assert_eq!(nbt.get("ShowBottom"), Some(&Tag::Byte(1)));
        assert!(nbt.get("BeamTarget").is_none());
        let pos = nbt.get("Pos").and_then(Tag::as_list).expect("Pos");
        assert_eq!(pos[1], Tag::Double(16.0), "y Java = 80 − 64");
    }
    /// Bloc tombant : `BlockState` compound, `Time`, `HurtEntities`,
    /// `FallHurt*`, `CancelDrop`, champs inconnus préservés ; lecture de
    /// `BlockState` (et repli `sand` si absent/air).
    #[test]
    fn falling_block_nbt_aller_retour() {
        assert!(data(), "données Prismarine requises");
        use crate::entity::falling_block::FallingBlock;
        let uuid = [41, 42, 43, 44];
        let oak_stairs = crate::minecraft_data::id_by_name("oak_stairs").expect("oak_stairs");
        let state = crate::world::block::state_with(
            oak_stairs,
            &[("facing", "east"), ("half", "top")],
        )
        .expect("état stairs");
        let mut falling = FallingBlock::from_state(state, Vector3::new(3.5, 80.0, -1.5));
        falling.velocity = Vector3::new(0.125, -0.5, 0.25);
        falling.age = 17;
        falling.fall_distance = 2.5;
        falling.hurts_entities = true;
        falling.fall_damage_per_distance = 0.5;
        falling.fall_damage_max = 60;
        falling.cancel_drop = true;

        let raw = Tag::Compound(vec![
            ("KeepMe".to_string(), Tag::String("ok".into())),
            (
                "TileEntityData".to_string(),
                Tag::Compound(vec![("Custom".to_string(), Tag::Int(9))]),
            ),
        ]);
        let out = falling_block_nbt(Some(&raw), uuid, &falling);
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:falling_block")
        );
        assert_eq!(out.get("Time"), Some(&Tag::Int(17)));
        assert_eq!(out.get("DropItem"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("HurtEntities"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("FallHurtAmount"), Some(&Tag::Float(0.5)));
        assert_eq!(out.get("FallHurtMax"), Some(&Tag::Int(60)));
        assert_eq!(out.get("CancelDrop"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("KeepMe").and_then(Tag::as_str), Some("ok"));
        assert_eq!(
            out.get("TileEntityData")
                .and_then(|t| t.get("Custom"))
                .and_then(Tag::as_i32),
            Some(9)
        );
        let block_state = out.get("BlockState").and_then(Tag::as_compound).expect("BlockState");
        assert_eq!(
            block_state
                .iter()
                .find(|(k, _)| k == "Name")
                .and_then(|(_, v)| v.as_str()),
            Some("minecraft:oak_stairs")
        );
        let props = block_state
            .iter()
            .find(|(k, _)| k == "Properties")
            .and_then(|(_, v)| v.as_compound())
            .expect("Properties");
        assert_eq!(
            props
                .iter()
                .find(|(k, _)| k == "facing")
                .and_then(|(_, v)| v.as_str()),
            Some("east")
        );

        let entity = crate::world::java::parse_entity(&out).expect("JavaEntity falling");
        let back = falling_block_from_java(&entity).expect("FallingBlock");
        assert_eq!(back.block_state, state);
        assert_eq!(back.block_id, crate::world::block::block_of_state(state));
        assert_eq!(back.age, 17);
        assert_eq!(back.fall_distance, 2.5);
        assert!(back.hurts_entities);
        assert_eq!(back.fall_damage_per_distance, 0.5);
        assert_eq!(back.fall_damage_max, 60);
        assert!(back.cancel_drop);
        assert!((back.position.x - 3.5).abs() < 1e-4);
        assert!((back.position.y - 80.0).abs() < 1e-4);
        assert!((back.velocity.y + 0.5).abs() < 1e-4);

        // Sans `BlockState` : repli `minecraft:sand` (readAdditionalSaveData).
        let minimal = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:falling_block".into()),
            ),
            ("Pos".to_string(), pos_list(0.5, 70.0, 0.5)),
        ]);
        let entity = crate::world::java::parse_entity(&minimal).unwrap();
        let back = falling_block_from_java(&entity).expect("falling minimal");
        let sand = crate::minecraft_data::id_by_name("sand").unwrap();
        assert_eq!(
            crate::world::block::block_of_state(back.block_state),
            sand
        );
        // Un anvil sans `HurtEntities` blesse (BlockTags.ANVIL).
        let anvil_state = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("anvil").expect("anvil"),
        );
        let anvil = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:falling_block".into()),
            ),
            ("Pos".to_string(), pos_list(0.5, 70.0, 0.5)),
            (
                "BlockState".to_string(),
                block_state_to_nbt(anvil_state, 0),
            ),
        ]);
        let entity = crate::world::java::parse_entity(&anvil).unwrap();
        assert!(falling_block_from_java(&entity).unwrap().hurts_entities);
    }

    /// Orbe d'expérience : `Health`/`Age`/`Value` Short et `Count` Int,
    /// aller-retour de `Value`/`Age`/`Pos`/`Motion`.
    #[test]
    fn experience_orb_nbt_aller_retour() {
        assert!(data(), "données Prismarine requises");
        use crate::entity::xp_orb::XpOrb;
        let uuid = [51, 52, 53, 54];
        let mut orb = XpOrb::new(7, Vector3::new(1.5, 70.0, -2.5));
        orb.age = 123;
        orb.velocity = Vector3::new(-0.1, 0.2, 0.3);
        orb.health = 3;
        orb.count = 4;
        let raw = Tag::Compound(vec![(
            "UnknownKeep".to_string(),
            Tag::String("ok".into()),
        )]);
        let out = experience_orb_nbt(Some(&raw), uuid, &orb);
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:experience_orb")
        );
        assert_eq!(out.get("Health"), Some(&Tag::Short(3)));
        assert_eq!(out.get("Age"), Some(&Tag::Short(123)));
        assert_eq!(out.get("Value"), Some(&Tag::Short(7)));
        assert_eq!(out.get("Count"), Some(&Tag::Int(4)));
        assert_eq!(out.get("UnknownKeep").and_then(Tag::as_str), Some("ok"));
        let pos = out.get("Pos").and_then(Tag::as_list).unwrap();
        assert_eq!(pos[1], Tag::Double(6.0), "y Java = 70 − 64");

        let entity = crate::world::java::parse_entity(&out).expect("JavaEntity orb");
        let back = experience_orb_from_java(&entity).expect("XpOrb");
        assert_eq!(back.value, 7);
        assert_eq!(back.age, 123);
        assert_eq!(back.health, 3);
        assert_eq!(back.count, 4);
        assert!((back.position.x - 1.5).abs() < 1e-4);
        assert!((back.position.y - 70.0).abs() < 1e-4);
        assert!((back.velocity.z - 0.3).abs() < 1e-4);
    }

    /// `MinecartFurnace` : `PushX`/`PushZ`/`Fuel` modélisés (`MinecartFurnace.java`),
    /// défauts Vanilla pour un wagonnet neuf, aller-retour NBT ; `Passengers`
    /// brut conservé.
    #[test]
    fn minecart_furnace_et_passagers_preserves() {
        let uuid = [1, 2, 3, 4];
        let mut cart = crate::world::vehicle::Minecart::new(
            crate::world::vehicle::MinecartKind::Furnace,
            Vector3::new(1.0, 70.0, 2.0),
        );
        let fresh = minecart_entity_nbt(None, uuid, &cart);
        assert_eq!(fresh.get("PushX"), Some(&Tag::Double(0.0)));
        assert_eq!(fresh.get("PushZ"), Some(&Tag::Double(0.0)));
        assert_eq!(fresh.get("Fuel"), Some(&Tag::Short(0)));

        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:furnace_minecart".into()),
            ),
            ("UUID".to_string(), Tag::IntArray(uuid.to_vec())),
            ("Pos".to_string(), pos_list(1.0, 6.0, 2.0)),
            ("PushX".to_string(), Tag::Double(0.75)),
            ("PushZ".to_string(), Tag::Double(-0.25)),
            ("Fuel".to_string(), Tag::Short(12)),
            (
                "Passengers".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:skeleton".into()),
                    )])],
                },
            ),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity furnace cart");
        cart = minecart_from_java(&entity).expect("wagonnet fourneau");
        assert_eq!(cart.push_x, 0.75);
        assert_eq!(cart.push_z, -0.25);
        assert_eq!(cart.fuel, 12);
        let kept = minecart_entity_nbt(Some(&raw), uuid, &cart);
        assert_eq!(kept.get("PushX"), Some(&Tag::Double(0.75)));
        assert_eq!(kept.get("PushZ"), Some(&Tag::Double(-0.25)));
        assert_eq!(kept.get("Fuel"), Some(&Tag::Short(12)));
        assert_eq!(kept.get("Passengers"), raw.get("Passengers"));

        // Le runtime a consommé le carburant / modifié la poussée : les
        // champs sont réécrits fidèlement, `Passengers` reste intact.
        cart.fuel = 0;
        cart.push_x = 0.0;
        cart.push_z = 1.5;
        let updated = minecart_entity_nbt(Some(&raw), uuid, &cart);
        assert_eq!(updated.get("PushX"), Some(&Tag::Double(0.0)));
        assert_eq!(updated.get("PushZ"), Some(&Tag::Double(1.5)));
        assert_eq!(updated.get("Fuel"), Some(&Tag::Short(0)));
        assert_eq!(updated.get("Passengers"), raw.get("Passengers"));
    }

    /// Œil de l'Ender : `Item` brut préservé, position/mouvement/rotation
    /// relus.
    #[test]
    fn eye_of_ender_nbt_aller_retour() {
        let uuid = [61, 62, 63, 64];
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:eye_of_ender".into()),
            ),
            ("Pos".to_string(), pos_list(5.5, 6.0, -1.5)),
            (
                "Item".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:ender_eye".into())),
                    ("Count".to_string(), Tag::Byte(1)),
                ]),
            ),
            ("Owner".to_string(), Tag::IntArray(vec![7, 8, 9, 10])),
            ("KeepMe".to_string(), Tag::Int(3)),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity eye");
        let mut rng = 7u32;
        let mut projectile = eye_of_ender_from_java(&entity, &mut rng).expect("EyeOfEnder");
        assert_eq!(projectile.kind, crate::entity::mob::projectile::ProjectileKind::EyeOfEnder);
        assert!((projectile.position.x - 5.5).abs() < 1e-4);
        assert!((projectile.position.y - 70.0).abs() < 1e-4);
        assert_eq!(projectile.life, 0);
        projectile.velocity = Vector3::new(0.2, -0.1, 0.3);
        projectile.yaw = 33.0;
        projectile.pitch = -12.0;
        let out = eye_of_ender_nbt(Some(&raw), uuid, &projectile);
        assert_eq!(out.get("Item"), raw.get("Item"));
        assert_eq!(out.get("Owner"), raw.get("Owner"), "Owner brut conservé");
        assert_eq!(out.get("KeepMe"), raw.get("KeepMe"));
        assert_eq!(out.get("KeepMe"), Some(&Tag::Int(3)));
        let rot = out.get("Rotation").and_then(Tag::as_list).unwrap();
        assert_eq!(rot[0], Tag::Float(33.0));
        assert_eq!(rot[1], Tag::Float(-12.0));
        let motion = out.get("Motion").and_then(Tag::as_list).unwrap();
        assert!(matches!(motion[2], Tag::Double(v) if (v - 0.3).abs() < 1e-6));
    }

    /// Fusée de feu d'artifice : `Life`/`LifeTime`/`ShotAtAngle` et
    /// `FireworksItem` avec `tag.Fireworks` (`ItemMeta`), aller-retour.
    #[test]
    fn firework_rocket_nbt_aller_retour() {
        assert!(data(), "données Prismarine requises");
        use crate::entity::mob::projectile::Projectile;
        use crate::minecraft_data::{Fireworks, ItemMeta};
        let uuid = [71, 72, 73, 74];
        let fireworks = Fireworks::new(2, Vec::new());
        let mut rng = 13u32;
        let mut projectile = Projectile::firework_placed(
            Vector3::new(2.5, 70.0, -3.5),
            Vector3::new(2.5, 70.0, -3.5),
            Some(fireworks.clone()),
            &mut rng,
        );
        projectile.age = 9;
        projectile.lifetime = 55;
        projectile.shot_at_angle = true;
        projectile.velocity = Vector3::new(0.05, 0.4, -0.05);
        projectile.yaw = 12.0;
        projectile.pitch = 20.0;

        let raw = Tag::Compound(vec![(
            "KeepMe".to_string(),
            Tag::String("ok".into()),
        )]);
        let out = firework_rocket_nbt(Some(&raw), uuid, &projectile);
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:firework_rocket")
        );
        assert_eq!(out.get("Life"), Some(&Tag::Int(9)));
        assert_eq!(out.get("LifeTime"), Some(&Tag::Int(55)));
        assert_eq!(out.get("ShotAtAngle"), Some(&Tag::Byte(1)));
        assert_eq!(out.get("KeepMe").and_then(Tag::as_str), Some("ok"));
        let stack = out.get("FireworksItem").expect("FireworksItem");
        assert_eq!(
            stack.get("id").and_then(Tag::as_str),
            Some("minecraft:firework_rocket")
        );
        assert_eq!(stack.get("Count"), Some(&Tag::Byte(1)));
        let tag = stack.get("tag").expect("tag");
        let fw_tag = tag.get("Fireworks").expect("Fireworks");
        assert_eq!(fw_tag.get("Flight"), Some(&Tag::Byte(2)));
        let meta = ItemMeta::from_nbt(tag);
        assert_eq!(meta.fireworks, Some(fireworks.clone()));

        let entity = crate::world::java::parse_entity(&out).expect("JavaEntity fusée");
        let back = firework_rocket_from_java(&entity, &mut rng).expect("FireworkRocket");
        assert_eq!(back.kind, crate::entity::mob::projectile::ProjectileKind::FireworkRocket);
        assert_eq!(back.age, 9);
        assert_eq!(back.lifetime, 55);
        assert!(back.shot_at_angle);
        assert_eq!(back.fireworks, Some(fireworks));
        assert!((back.position.x - 2.5).abs() < 1e-4);
        assert!((back.position.y - 70.0).abs() < 1e-4);
        assert!((back.velocity.y - 0.4).abs() < 1e-4);
        assert!((back.yaw - 12.0).abs() < 1e-4);
        assert!((back.pitch - 20.0).abs() < 1e-4);
    }

    /// Crocs d'Evoker : `Warmup` et `Owner` brut conservé, lacet converti
    /// degrés ↔ radians.
    #[test]
    fn evoker_fangs_nbt_aller_retour() {
        let uuid = [81, 82, 83, 84];
        let mut rng = 21u32;
        let mut fang = crate::entity::mob::projectile::Projectile::evoker_fangs(
            Vector3::new(8.5, 70.0, 8.5),
            std::f32::consts::FRAC_PI_2,
            14,
            &mut rng,
        );
        assert!((fang.yaw - 90.0).abs() < 1e-3);
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:evoker_fangs".into()),
            ),
            ("Owner".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
            ("KeepMe".to_string(), Tag::Byte(1)),
        ]);
        let out = evoker_fangs_nbt(Some(&raw), uuid, &fang);
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:evoker_fangs")
        );
        assert_eq!(out.get("Warmup"), Some(&Tag::Int(14)));
        assert_eq!(out.get("Owner"), raw.get("Owner"));
        assert_eq!(out.get("KeepMe"), raw.get("KeepMe"));
        let rot = out.get("Rotation").and_then(Tag::as_list).unwrap();
        assert_eq!(rot[0], Tag::Float(90.0));

        let entity = crate::world::java::parse_entity(&out).expect("JavaEntity fangs");
        let back = evoker_fangs_from_java(&entity, &mut rng).expect("EvokerFangs");
        assert_eq!(back.kind, crate::entity::mob::projectile::ProjectileKind::EvokerFangs);
        assert_eq!(back.warmup, 14);
        assert!((back.yaw - 90.0).abs() < 1e-3);
        fang.warmup = 0;
        let _ = fang;
    }

    /// Nuage d'effet : `Age`/`Duration`/`WaitTime`/rayons/particule/`Effects`
    /// et couleur fixée, aller-retour des champs modélisés.
    #[test]
    fn area_effect_cloud_nbt_aller_retour() {
        use crate::entity::boss::{AreaEffectCloud, CloudEffect, CloudParticle};
        let uuid = [91, 92, 93, 94];
        let mut cloud = AreaEffectCloud::new(Vector3::new(4.5, 70.0, -2.5), 3);
        cloud.set_duration(420);
        cloud.set_wait_time(15);
        cloud.set_duration_on_use(-5);
        cloud.set_radius_on_use(-0.5);
        cloud.set_radius_per_tick(0.01);
        cloud.set_radius(5.0);
        cloud.set_particle(CloudParticle::DragonBreath);
        cloud.add_effect(CloudEffect {
            id: "minecraft:instant_damage".to_string(),
            amplifier: 1,
            duration: 1,
            ambient: false,
            visible: true,
            instant: true,
            color: crate::minecraft_data::mob_effect_color(7),
        });
        cloud.set_fixed_color(0x11_2233);

        let raw = Tag::Compound(vec![(
            "KeepMe".to_string(),
            Tag::String("ok".into()),
        )]);
        let out = area_effect_cloud_nbt(Some(&raw), uuid, &cloud);
        assert_eq!(
            out.get("id").and_then(Tag::as_str),
            Some("minecraft:area_effect_cloud")
        );
        assert_eq!(out.get("Duration"), Some(&Tag::Int(420)));
        assert_eq!(out.get("WaitTime"), Some(&Tag::Int(15)));
        assert_eq!(out.get("DurationOnUse"), Some(&Tag::Int(-5)));
        assert_eq!(out.get("RadiusOnUse"), Some(&Tag::Float(-0.5)));
        assert_eq!(out.get("RadiusPerTick"), Some(&Tag::Float(0.01)));
        assert_eq!(out.get("Radius"), Some(&Tag::Float(5.0)));
        assert_eq!(
            out.get("Particle").and_then(Tag::as_str),
            Some("minecraft:dragon_breath")
        );
        assert_eq!(out.get("Color"), Some(&Tag::Int(0x11_2233)));
        assert_eq!(out.get("KeepMe").and_then(Tag::as_str), Some("ok"));
        let effects = out.get("Effects").and_then(Tag::as_list).expect("Effects");
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].get("Id"), Some(&Tag::Int(7)));
        assert_eq!(effects[0].get("Amplifier"), Some(&Tag::Byte(1)));
        assert_eq!(effects[0].get("Duration"), Some(&Tag::Int(1)));
        assert_eq!(effects[0].get("ShowParticles"), Some(&Tag::Byte(1)));

        let entity = crate::world::java::parse_entity(&out).expect("JavaEntity cloud");
        let back = area_effect_cloud_from_java(&entity).expect("AreaEffectCloud");
        assert_eq!(back.duration(), 420);
        assert_eq!(back.wait_time(), 15);
        assert_eq!(back.duration_on_use(), -5);
        assert!((back.radius_on_use() + 0.5).abs() < 1e-4);
        assert!((back.radius_per_tick() - 0.01).abs() < 1e-4);
        assert!((back.radius() - 5.0).abs() < 1e-4);
        assert_eq!(back.particle(), CloudParticle::DragonBreath);
        assert_eq!(back.color(), 0x11_2233);
        assert_eq!(back.effects().len(), 1);
        assert_eq!(back.effects()[0].id, "minecraft:instant_damage");
        assert_eq!(back.effects()[0].amplifier, 1);
        assert!(back.effects()[0].instant);
        assert!((back.position().x - 4.5).abs() < 1e-4);
        assert!((back.position().y - 70.0).abs() < 1e-4);
    }

    /// Nuage d'effet : champs non modélisés (`Age`, `ReapplicationDelay`,
    /// `Potion`, `Owner`, `ShowIcon`, `HiddenEffect`, `FactorCalculationData`,
    /// clés inconnues des `Effects`) préservés du NBT brut ; `Age` suit le
    /// runtime dès qu'il a tické.
    #[test]
    fn area_effect_cloud_preserve_champs_bruts_et_effets() {
        use crate::entity::boss::AreaEffectCloud;
        let uuid = [101, 102, 103, 104];
        let raw = Tag::Compound(vec![
            (
                "id".to_string(),
                Tag::String("minecraft:area_effect_cloud".into()),
            ),
            ("Pos".to_string(), pos_list(2.0, 5.0, 3.0)),
            ("Age".to_string(), Tag::Int(40)),
            ("Duration".to_string(), Tag::Int(200)),
            ("WaitTime".to_string(), Tag::Int(10)),
            ("ReapplicationDelay".to_string(), Tag::Int(7)),
            ("DurationOnUse".to_string(), Tag::Int(0)),
            ("Radius".to_string(), Tag::Float(3.0)),
            ("RadiusPerTick".to_string(), Tag::Float(-0.005)),
            ("RadiusOnUse".to_string(), Tag::Float(0.0)),
            ("Particle".to_string(), Tag::String("minecraft:entity_effect".into())),
            (
                "Potion".to_string(),
                Tag::String("minecraft:strong_harming".into()),
            ),
            ("Owner".to_string(), Tag::IntArray(vec![9, 8, 7, 6])),
            ("Color".to_string(), Tag::Int(0x33_4455)),
            (
                "Effects".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![
                        ("Id".to_string(), Tag::Int(7)),
                        ("Amplifier".to_string(), Tag::Byte(1)),
                        ("Duration".to_string(), Tag::Int(1)),
                        ("Ambient".to_string(), Tag::Byte(0)),
                        ("ShowParticles".to_string(), Tag::Byte(0)),
                        ("ShowIcon".to_string(), Tag::Byte(0)),
                        (
                            "HiddenEffect".to_string(),
                            Tag::Compound(vec![("Id".to_string(), Tag::Int(7))]),
                        ),
                        (
                            "FactorCalculationData".to_string(),
                            Tag::Compound(vec![("factor".to_string(), Tag::Int(2))]),
                        ),
                        ("ModData".to_string(), Tag::String("keep".into())),
                    ]),
                    // Effet inconnu du registre : ignoré côté runtime mais
                    // conservé brut à l'export (aucune perte de NBT moddé).
                    Tag::Compound(vec![
                        ("Id".to_string(), Tag::Int(999)),
                        ("Amplifier".to_string(), Tag::Byte(2)),
                        ("ModEffect".to_string(), Tag::String("garde".into())),
                    ]),
                ],
                },
            ),
            ("UnknownCloud".to_string(), Tag::String("ok".into())),
        ]);
        let entity = crate::world::java::parse_entity(&raw).expect("JavaEntity");
        let mut cloud = area_effect_cloud_from_java(&entity).expect("AreaEffectCloud");
        assert_eq!(cloud.tick_count(), 40, "Age restauré");
        assert_eq!(cloud.reapplication_delay(), 7, "ReapplicationDelay restauré");
        assert_eq!(cloud.potion(), Some("minecraft:strong_harming"));
        assert!(cloud.is_fixed_color());
        assert_eq!(cloud.effects().len(), 1);
        assert!(!cloud.effects()[0].visible, "ShowParticles=0 lu");

        let out = area_effect_cloud_nbt(Some(&raw), uuid, &cloud);
        assert_eq!(out.get("Age"), Some(&Tag::Int(40)), "Age brut préservé");
        assert_eq!(
            out.get("ReapplicationDelay"),
            Some(&Tag::Int(7)),
            "ReapplicationDelay brut préservé"
        );
        assert_eq!(
            out.get("Potion").and_then(Tag::as_str),
            Some("minecraft:strong_harming")
        );
        assert_eq!(out.get("Owner"), raw.get("Owner"));
        assert_eq!(out.get("Color"), Some(&Tag::Int(0x33_4455)));
        assert_eq!(
            out.get("UnknownCloud").and_then(Tag::as_str),
            Some("ok")
        );
        let effects = out.get("Effects").and_then(Tag::as_list).expect("Effects");
        assert_eq!(effects.len(), 2, "effet connu + entrée inconnue préservée");
        let effect = &effects[0];
        assert_eq!(effect.get("Id"), Some(&Tag::Int(7)));
        assert_eq!(effect.get("Amplifier"), Some(&Tag::Byte(1)));
        assert_eq!(effect.get("ShowParticles"), Some(&Tag::Byte(0)));
        assert_eq!(effect.get("ShowIcon"), Some(&Tag::Byte(0)), "ShowIcon brut");
        assert_eq!(
            effect.get("ModData").and_then(Tag::as_str),
            Some("keep")
        );
        assert!(effect.get("HiddenEffect").is_some());
        assert_eq!(
            effect
                .get("FactorCalculationData")
                .and_then(|t| t.get("factor"))
                .and_then(Tag::as_i32),
            Some(2)
        );
        assert_eq!(
            effects[1].get("Id"),
            Some(&Tag::Int(999)),
            "effet inconnu conservé tel quel"
        );
        assert_eq!(
            effects[1].get("ModEffect").and_then(Tag::as_str),
            Some("garde")
        );

        // Le runtime a tické : `Age` reflète `tickCount` (40 restauré + 1).
        cloud.set_wait_time(100);
        assert!(cloud.tick(&[]).is_some(), "nuage en attente");
        assert_eq!(cloud.tick_count(), 41);
        let out = area_effect_cloud_nbt(Some(&raw), uuid, &cloud);
        assert_eq!(out.get("Age"), Some(&Tag::Int(41)));
        assert_eq!(
            out.get("ReapplicationDelay"),
            Some(&Tag::Int(7)),
            "ReapplicationDelay du runtime réécrit"
        );
    }

    /// Potion de base (`Potion`) et effets ajoutés (`Effects`) séparés :
    /// export NBT fidèle, relecture et durée divisée par 4 au tick du nuage.
    #[test]
    fn area_effect_cloud_potion_de_base_et_effets_separes() {
        use crate::entity::boss::{AreaEffectCloud, CloudEffect, CloudTarget};
        let uuid = [201, 202, 203, 204];
        let mut cloud = AreaEffectCloud::new(Vector3::new(1.0, 65.0, 2.0), 5);
        cloud.set_potion(Some("swiftness"));
        cloud.add_effect(CloudEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 1,
            duration: 200,
            ambient: false,
            visible: true,
            instant: false,
            color: crate::minecraft_data::mob_effect_color(19),
        });
        let out = area_effect_cloud_nbt(None, uuid, &cloud);
        assert_eq!(
            out.get("Potion").and_then(Tag::as_str),
            Some("minecraft:swiftness")
        );
        let effects = out.get("Effects").and_then(Tag::as_list).expect("Effects");
        assert_eq!(effects.len(), 1, "seul l'effet ajouté, pas la potion de base");
        assert_eq!(effects[0].get("Id"), Some(&Tag::Int(19)));
        assert_eq!(effects[0].get("Duration"), Some(&Tag::Int(200)));
        assert!(out.get("Color").is_none(), "couleur non fixée : pas de tag Color");

        let entity = crate::world::java::parse_entity(&out).expect("JavaEntity cloud");
        let mut back = area_effect_cloud_from_java(&entity).expect("AreaEffectCloud");
        assert_eq!(back.potion(), Some("minecraft:swiftness"));
        assert_eq!(back.effects().len(), 1);
        assert_eq!(back.effects()[0].id, "minecraft:poison");
        assert_eq!(back.color(), cloud.color());

        back.set_wait_time(0);
        let target = CloudTarget {
            id: 1,
            position: Vector3::new(1.0, 65.0, 2.0),
            affected_by_potions: true,
        };
        let mut hits = Vec::new();
        for _ in 0..5 {
            hits.extend(back.tick(&[target]).expect("nuage actif"));
        }
        let speed = hits
            .iter()
            .find(|hit| hit.effect.id == "minecraft:speed")
            .expect("effet de la potion de base");
        assert_eq!(speed.effect.duration, 900, "3600 / 4");
        let poison = hits
            .iter()
            .find(|hit| hit.effect.id == "minecraft:poison")
            .expect("effet ajouté");
        assert_eq!(poison.effect.duration, 200);
        assert_eq!(poison.effect.amplifier, 1);
    }

    /// `DropItem=false` d'un bloc tombant et `Passengers` d'un bateau sont
    /// conservés bruts ; `Owner` d'une fusée de feu d'artifice aussi.
    #[test]
    fn champs_bruts_bloc_tombant_bateau_et_fusee() {
        use crate::entity::falling_block::FallingBlock;
        let uuid = [111, 112, 113, 114];
        let mut falling = FallingBlock::new(
            crate::minecraft_data::id_by_name("sand").expect("sand"),
            Vector3::new(1.0, 70.0, 2.0),
        );
        falling.age = 5;
        let raw = Tag::Compound(vec![
            ("DropItem".to_string(), Tag::Byte(0)),
            (
                "Passengers".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("minecraft:zombie".into()),
                    )])],
                },
            ),
        ]);
        let out = falling_block_nbt(Some(&raw), uuid, &falling);
        assert_eq!(out.get("DropItem"), Some(&Tag::Byte(0)));
        assert_eq!(out.get("Passengers"), raw.get("Passengers"));

        let mut boat = crate::world::vehicle::Boat::new(
            crate::world::vehicle::BoatKind::Oak,
            Vector3::new(1.0, 70.0, 2.0),
        );
        boat.yaw = 45.0;
        let raw = Tag::Compound(vec![(
            "Passengers".to_string(),
            Tag::List {
                elem_type: 10,
                items: vec![Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:skeleton".into())),
                    (
                        "UUID".to_string(),
                        Tag::IntArray(vec![1, 2, 3, 4]),
                    ),
                ])],
            },
        )]);
        let out = boat_entity_nbt(Some(&raw), uuid, &boat);
        assert_eq!(out.get("Passengers"), raw.get("Passengers"));

        let mut rng = 3u32;
        let projectile = crate::entity::mob::projectile::Projectile::firework_placed(
            Vector3::new(2.0, 70.0, 3.0),
            Vector3::new(2.0, 70.0, 3.0),
            None,
            &mut rng,
        );
        let raw = Tag::Compound(vec![
            ("Owner".to_string(), Tag::IntArray(vec![5, 6, 7, 8])),
            ("KeepMe".to_string(), Tag::String("ok".into())),
        ]);
        let out = firework_rocket_nbt(Some(&raw), uuid, &projectile);
        assert_eq!(out.get("Owner"), raw.get("Owner"));
        assert_eq!(out.get("KeepMe").and_then(Tag::as_str), Some("ok"));
    }


    /// Lama : `Strength` (défaut 1 si absent), stockage `3 × force` et
    /// `Items` (slots Java 2..2+3×force) relus et réécrits.
    #[test]
    fn llama_strength_stockage_java_roundtrip() {
        data();
        let mut llama = mob_of(MobKind::Llama);
        llama.horse_chest = true;
        let raw = compound(&[
            ("Strength", Tag::Int(4)),
            ("ChestedHorse", Tag::Byte(1)),
            ("Variant", Tag::Int(2)),
            (
                "Items",
                Tag::List {
                    elem_type: 10,
                    items: vec![
                        {
                            let mut t = compound(&[("Slot", Tag::Byte(2))]);
                            t.set("id", Tag::String("minecraft:stone".to_string()));
                            t.set("Count", Tag::Byte(7));
                            t
                        },
                        {
                            let mut t = compound(&[("Slot", Tag::Byte(13))]);
                            t.set("id", Tag::String("minecraft:dirt".to_string()));
                            t.set("Count", Tag::Byte(3));
                            t
                        },
                        {
                            // Hors du stockage d'un lama de force 4 (slot 14).
                            let mut t = compound(&[("Slot", Tag::Byte(14))]);
                            t.set("id", Tag::String("minecraft:oak_planks".to_string()));
                            t.set("Count", Tag::Byte(1));
                            t
                        },
                    ],
                },
            ),
        ]);
        apply_variant_nbt(&raw, &mut llama);
        assert_eq!(llama.llama_strength(), 4);
        assert_eq!(llama.horse_storage.len(), 12);
        let stone = crate::minecraft_data::item_id_u16("stone").unwrap();
        let dirt = crate::minecraft_data::item_id_u16("dirt").unwrap();
        assert_eq!(llama.horse_storage[0].id, stone);
        assert_eq!(llama.horse_storage[0].count, 7);
        assert_eq!(llama.horse_storage[11].id, dirt);
        assert_eq!(llama.horse_storage[11].count, 3);

        let out = mob_entity_nbt(None, [1, 2, 3, 4], &llama);
        assert_eq!(out.get("Strength").and_then(Tag::as_i32), Some(4));
        let slots: Vec<i32> = out
            .get("Items")
            .and_then(Tag::as_list)
            .unwrap()
            .iter()
            .filter_map(|e| e.get("Slot").and_then(nbt_int))
            .collect();
        assert_eq!(slots, vec![2, 13]);

        // Sans `Strength` : `setStrength(0)` → borné à 1, stockage 3.
        let mut bare = mob_of(MobKind::Llama);
        apply_variant_nbt(&compound(&[("ChestedHorse", Tag::Byte(1))]), &mut bare);
        assert_eq!(bare.llama_strength(), 1);
        assert_eq!(bare.horse_storage.len(), 3);
    }

    /// Chameau (`AbstractHorse` + `Camel.readAdditionalSaveData`) : `Tame`,
    /// `SaddleItem`, `Attributes`, `LastPoseTick` relus/écrits.
    #[test]
    fn camel_saddle_attributs_et_last_pose_tick_java_roundtrip() {
        data();
        let saddle = compound(&[
            ("id", Tag::String("minecraft:saddle".to_string())),
            ("Count", Tag::Byte(1)),
        ]);
        let attrs = Tag::List {
            elem_type: 10,
            items: vec![
                compound(&[
                    ("Name", Tag::String("minecraft:generic.movement_speed".to_string())),
                    ("Base", Tag::Double(0.09)),
                ]),
                compound(&[
                    ("Name", Tag::String("minecraft:horse.jump_strength".to_string())),
                    ("Base", Tag::Double(0.42)),
                ]),
            ],
        };
        let raw = compound(&[
            ("Tame", Tag::Byte(1)),
            ("SaddleItem", saddle),
            ("LastPoseTick", Tag::Long(-42)),
            ("Attributes", attrs),
        ]);
        let mut camel = mob_of(MobKind::Camel);
        apply_variant_nbt(&raw, &mut camel);
        assert!(camel.horse_tamed);
        assert!(camel.horse_saddled);
        assert!((camel.horse_movement_speed - 0.09).abs() < 1e-6);
        assert!((camel.horse_jump_strength - 0.42).abs() < 1e-6);
        let st = camel.camel.as_ref().unwrap();
        assert_eq!(st.last_pose_change_tick, -42);
        assert!(st.is_sitting());

        let out = mob_entity_nbt(None, [1, 2, 3, 4], &camel);
        assert_eq!(out.get("LastPoseTick"), Some(&Tag::Long(-42)));
        assert_eq!(out.get("Tame").and_then(nbt_bool), Some(true));
        assert!(out.get("SaddleItem").is_some());
        let attrs = out.get("Attributes").and_then(Tag::as_list).unwrap();
        assert!(attrs.iter().any(|e| {
            e.get("Name").and_then(Tag::as_str) == Some("minecraft:generic.movement_speed")
                && matches!(e.get("Base"), Some(Tag::Double(v)) if (*v - 0.09).abs() < 1e-6)
        }));
    }

    /// Grenouille : `variant` lu/écrit ; têtard : `Age` lu/écrit (pas de
    /// bascule bébé `AgeableMob`).
    #[test]
    fn frog_variant_et_tadpole_age_java_roundtrip() {
        data();
        let mut frog = mob_of(MobKind::Frog);
        apply_variant_nbt(&compound(&[("variant", Tag::String("minecraft:cold".into()))]), &mut frog);
        assert_eq!(
            frog.frog.as_ref().unwrap().variant,
            crate::entity::drops::FrogVariant::Cold
        );
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &frog);
        assert_eq!(out.get("variant").and_then(Tag::as_str), Some("minecraft:cold"));

        let mut tadpole = mob_of(MobKind::Tadpole);
        apply_variant_nbt(&compound(&[("Age", Tag::Int(12345))]), &mut tadpole);
        assert_eq!(tadpole.tadpole_age, 12345);
        assert!(!tadpole.baby);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &tadpole);
        assert_eq!(out.get("Age").and_then(Tag::as_i32), Some(12345));
    }


    /// `Dolphin` : `TreasurePosX/Y/Z`, `GotFish` et `Moistness` lus/écrits en
    /// NBT Java (`Dolphin.addAdditionalSaveData`).
    #[test]
    fn dauphin_moistness_gotfish_et_tresor_java_roundtrip() {
        data();
        let mut dolphin = mob_of(MobKind::Dolphin);
        apply_variant_nbt(
            &compound(&[
                ("TreasurePosX", Tag::Int(120)),
                ("TreasurePosY", Tag::Int(63)),
                ("TreasurePosZ", Tag::Int(-45)),
                ("GotFish", Tag::Byte(1)),
                ("Moistness", Tag::Int(1234)),
            ]),
            &mut dolphin,
        );
        {
            let st = dolphin.dolphin.as_ref().unwrap();
            assert_eq!(st.treasure_pos, [120, 63, -45]);
            assert!(st.got_fish);
            assert_eq!(st.moistness_level, 1234);
        }
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &dolphin);
        assert_eq!(out.get("TreasurePosX").and_then(Tag::as_i32), Some(120));
        assert_eq!(out.get("TreasurePosY").and_then(Tag::as_i32), Some(63));
        assert_eq!(out.get("TreasurePosZ").and_then(Tag::as_i32), Some(-45));
        assert_eq!(out.get("GotFish").and_then(nbt_bool), Some(true));
        assert_eq!(out.get("Moistness").and_then(Tag::as_i32), Some(1234));
    }

    /// `FromBucket` (AbstractFish/Axolotl/Tadpole) et `HuntingCooldown` de
    /// l'axolotl sont relus et réécrits en NBT Java.
    #[test]
    fn from_bucket_et_hunting_cooldown_java_roundtrip() {
        data();
        let mut fish = mob_of(MobKind::TropicalFish);
        apply_variant_nbt(&compound(&[("FromBucket", Tag::Byte(1))]), &mut fish);
        assert!(fish.from_bucket);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &fish);
        assert_eq!(out.get("FromBucket").and_then(nbt_bool), Some(true));
        let mut fresh = mob_of(MobKind::Cod);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &fresh);
        assert_eq!(out.get("FromBucket").and_then(nbt_bool), Some(false));
        fresh.from_bucket = true;
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &fresh);
        assert_eq!(out.get("FromBucket").and_then(nbt_bool), Some(true));

        let mut axo = mob_of(MobKind::Axolotl);
        apply_variant_nbt(
            &compound(&[
                ("FromBucket", Tag::Byte(1)),
                ("HuntingCooldown", Tag::Long(321)),
            ]),
            &mut axo,
        );
        assert!(axo.from_bucket);
        assert_eq!(axo.axolotl.as_ref().unwrap().hunting_cooldown, 321);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &axo);
        assert_eq!(out.get("FromBucket").and_then(nbt_bool), Some(true));
        assert_eq!(out.get("HuntingCooldown").and_then(Tag::as_i64), Some(321));

        let tadpole = mob_of(MobKind::Tadpole);
        assert!(tadpole.from_bucket, "têtard : fromBucket toujours vrai");
    }

    /// `Entity.fallDistance` : lu du NBT Java (`FallDistance`), réécrit à
    /// l'export depuis l'état runtime.
    #[test]
    fn fall_distance_java_import_export() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut cow = mob_of(MobKind::Cow);
        apply_variant_nbt(&compound(&[("FallDistance", Tag::Float(7.25))]), &mut cow);
        assert_eq!(cow.fall_distance, 7.25);
        cow.fall_distance = 3.5;
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &cow);
        assert_eq!(out.get("FallDistance"), Some(&Tag::Float(3.5)));
        let old = mob_entity_nbt(None, [1, 2, 3, 4], &mob_of(MobKind::Cow));
        assert_eq!(old.get("FallDistance"), Some(&Tag::Float(0.0)));
    }

    /// `Entity.TicksFrozen` : lu à l'import (`setTicksFrozen`), écrit à
    /// l'export seulement s'il est > 0 (`Entity.saveWithoutId`), et retiré
    /// quand le mob dégèle.
    #[test]
    fn ticks_frozen_java_import_export() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut cow = mob_of(MobKind::Cow);
        apply_variant_nbt(
            &compound(&[("TicksFrozen", Tag::Int(55))]),
            &mut cow,
        );
        assert_eq!(cow.ticks_frozen, 55);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &cow);
        assert_eq!(out.get("TicksFrozen"), Some(&Tag::Int(55)));
        // Valeur négative ou > 140 bornée comme le compteur de gel moteur.
        let mut dirty = mob_of(MobKind::Cow);
        apply_variant_nbt(
            &compound(&[("TicksFrozen", Tag::Int(999))]),
            &mut dirty,
        );
        assert_eq!(dirty.ticks_frozen, crate::entity::breath::TICKS_REQUIRED_TO_FREEZE);
        // Dégel : la clé n'est plus exportée (absent → setTicksFrozen(0)).
        cow.ticks_frozen = 0;
        let thawed = mob_entity_nbt(Some(&out), [1, 2, 3, 4], &cow);
        assert!(thawed.get("TicksFrozen").is_none());
        let mut back = mob_of(MobKind::Cow);
        apply_variant_nbt(&thawed, &mut back);
        assert_eq!(back.ticks_frozen, 0);
    }

    /// `Entity.Air` (Short) : lu à l'import, écrit en Short à l'export ; les
    /// maxima d'espèce (300, 6000 axolotl, 4800 dauphin) servent de défaut.
    #[test]
    fn air_supply_java_import_export() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        assert_eq!(mob_of(MobKind::Cow).air_supply, 300);
        assert_eq!(mob_of(MobKind::Axolotl).air_supply, 6000);
        assert_eq!(mob_of(MobKind::Dolphin).air_supply, 4800);
        let mut cow = mob_of(MobKind::Cow);
        apply_variant_nbt(&compound(&[("Air", Tag::Short(123))]), &mut cow);
        assert_eq!(cow.air_supply, 123);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &cow);
        assert_eq!(out.get("Air"), Some(&Tag::Short(123)));
        cow.air_supply = -12;
        let out = mob_entity_nbt(Some(&out), [1, 2, 3, 4], &cow);
        assert_eq!(out.get("Air"), Some(&Tag::Short(-12)));
        let mut back = mob_of(MobKind::Cow);
        apply_variant_nbt(&out, &mut back);
        assert_eq!(back.air_supply, -12);
        // NBT sans clé Air : maximum de l'espèce conservé.
        let mut dolphin = mob_of(MobKind::Dolphin);
        apply_variant_nbt(&compound(&[]), &mut dolphin);
        assert_eq!(dolphin.air_supply, 4800);
    }
    /// Shulker NBT Java : `AttachFace`/`Peek`/`Color` (byte 16 = incolore)
    /// relus à l'import et réécrits à l'export, armure couverte synchronisée.
    #[test]
    fn shulker_java_import_export_champs() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut shulker = mob_of(MobKind::Shulker);
        apply_variant_nbt(
            &compound(&[
                ("AttachFace", Tag::Byte(1)), // UP
                ("Peek", Tag::Byte(40)),
                ("Color", Tag::Byte(11)), // BLUE
            ]),
            &mut shulker,
        );
        let st = shulker.shulker.as_ref().unwrap();
        assert_eq!(st.attach_face, Face::Up);
        assert_eq!(st.raw_peek, 40);
        assert_eq!(
            st.color,
            Some(crate::render::entity::variants::SheepColor::Blue)
        );
        assert_eq!(shulker.armor_defense(), (0.0, 0.0), "ouvert : pas de bonus");

        let out = mob_entity_nbt(None, [1, 2, 3, 4], &shulker);
        assert_eq!(out.get("AttachFace").and_then(nbt_int), Some(1));
        assert_eq!(out.get("Peek").and_then(nbt_int), Some(40));
        assert_eq!(out.get("Color").and_then(nbt_int), Some(11));

        // Sans couleur : Color = 16 (incolore), fermé → +20 armure.
        let closed = mob_of(MobKind::Shulker);
        let out = mob_entity_nbt(None, [1, 2, 3, 4], &closed);
        assert_eq!(out.get("AttachFace").and_then(nbt_int), Some(0));
        assert_eq!(out.get("Peek").and_then(nbt_int), Some(0));
        assert_eq!(out.get("Color").and_then(nbt_int), Some(16));
        assert_eq!(closed.armor_defense(), (20.0, 0.0));
    }
}
