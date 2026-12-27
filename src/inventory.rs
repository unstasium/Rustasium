// inventory.rs - Système d'inventaire Minecraft vanilla
//
// Hotbar  : 9 slots (indices 0..=8)  → affiché en bas de l'écran
// Inventaire principal : 27 slots (indices 9..=35)
// Armure  : 4 slots  (indices 36..=39, ordre `Inventory.java` :
//           36 = pieds (FEET), 37 = jambes (LEGS), 38 = torse (CHEST),
//           39 = tête (HEAD) — `armor[i]` indexé par `EquipmentSlot.getIndex`)
// Off-hand : 1 slot  (indice 40)
//
// Un ItemStack = (block_id: u16, count: u8, item: bool, damage: u16). count == 0 → slot vide.
//
// Écarts documentés :
// - `SwordItem.getDestroySpeed` (SwordItem.java l.38-44) : le tag
//   `BlockTags.SWORD_EFFICIENT` (1,5) est recopié localement de
//   `VanillaBlockTagsProvider` 1.20.1 ([`sword_efficient_block`]) car
//   `minecraft_data` ne l'expose pas — [`Inventory::held_destroy_speed`] ;
// - `Inventory.hurtArmor` (Inventory.java l.489-506) avec `DamageSource` :
//   le tag `DamageTypeTags.IS_FIRE` est porté par la variante explicite
//   [`Inventory::hurt_armor_typed`] / [`Inventory::hurt_armor_unbreaking_typed`]
//   (les pièces netherite `Item.isFireResistant` ne s'usent pas au feu) et
//   `Player.hurtHelmet` (`HELMET_SLOT_ONLY`, dégâts `DAMAGES_HELMET`,
//   `LivingEntity.hurt` l.1093-1096) par [`Inventory::hurt_helmet`] ; les
//   variantes sans type (`hurt_armor`) gardent le comportement « aucun tag » ;
// - persistance : les piles des **block entities** conservent durabilité et
//   métadonnées via `saves.rs::SavedStack` (`damage`, `meta`), réalignées sur
//   `ItemStack.damage` à l'aller-retour sauvegarde/export Java.

use crate::entity::effect::{dig_speed_multiplier, ActiveEffects};
use crate::entity::enchant_effects::{
    efficiency_mining_speed, epf_for, level_of, mining_speed_underwater, unbreaking_damage_for,
    DamageType, MENDING_DURABILITY_PER_XP,
};
use crate::minecraft_data::ItemMeta;
use crate::world::chunk::{
    BLOCK_AIR, BLOCK_COAL_ORE, BLOCK_COBBLESTONE, BLOCK_CRAFTING_TABLE, BLOCK_DIAMOND_ORE,
    BLOCK_DIRT, BLOCK_FURNACE, BLOCK_GLASS, BLOCK_GRASS_BLOCK, BLOCK_OAK_LEAVES, BLOCK_OAK_LOG,
    BLOCK_OAK_PLANKS, BLOCK_OAK_SLAB, BLOCK_OAK_STAIRS, BLOCK_SAND, BLOCK_STONE,
};

/// Taille max d'un stack (la plupart des blocs = 64)
pub const MAX_STACK: u8 = 64;

/// Un stack d'items dans un slot
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    pub id: u16,
    pub count: u8,
    /// `true` si `id` est un **id d'item** (`items.json`) et non un id de bloc.
    /// Les items purs (lingots, charbon, nourriture…) produits par la fonte
    /// (`container::furnace`) gardent leur identité d'item : nom
    /// (`item.minecraft.*`) et texture (`textures/item/*.png`) exacts, et ils
    /// ne peuvent pas être posés comme des blocs (`held_block_id` → air).
    /// Les drops du monde et `/give` restent des stacks de **bloc** (bloc
    /// visuel équivalent, cf. `app::gameplay::item_render_block`).
    pub item: bool,
    /// Points de dégâts (durabilité entamée) — `ItemStack.getDamageValue`
    /// (`ItemStack.java` l.289, tag « Damage »). 0 pour les blocs/items non
    /// endommageables ; l'item **casse** quand il atteint `max_damage`
    /// (`ItemStack.hurt` : `l >= getMaxDamage()`), cf. [`ItemStack::hurt`].
    ///
    /// **Persistance** : les piles de l'inventaire joueur suivent la sauvegarde
    /// de session ; les piles **stockées dans les block entities** (coffre,
    /// fourneau…) conservent `damage` et `ItemMeta` via
    /// `saves.rs::SavedStack` (`damage`/`meta`) et la table latérale.
    pub damage: u16,
}

impl ItemStack {
    pub const EMPTY: Self = Self {
        id: BLOCK_AIR,
        count: 0,
        item: false,
        damage: 0,
    };

    /// Pile d'un **bloc** (id de bloc, icône du registre de rendu).
    pub fn new(id: u16, count: u8) -> Self {
        Self {
            id,
            count,
            item: false,
            damage: 0,
        }
    }

    /// Pile d'un **item pur** (id `items.json`) : icône `textures/item/<nom>.png`
    /// et nom `item.minecraft.<nom>`.
    pub fn new_item(id: u16, count: u8) -> Self {
        Self {
            id,
            count,
            item: true,
            damage: 0,
        }
    }

    pub fn is_empty(self) -> bool {
        self.id == BLOCK_AIR || self.count == 0
    }

    /// Même item (bloc **ou** item pur) — équivalent `ItemStack.isSameItem`.
    /// (La durabilité n'est pas comparée, comme `isSameItem` qui ignore le tag.)
    pub fn same_kind(self, other: Self) -> bool {
        self.id == other.id && self.item == other.item
    }

    /// `ItemStack.isDamageableItem` (l.276) : item dont `getMaxDamage() > 0`
    /// (outils, armures — tables de [`tool_info`]/[`armor_info`]).
    pub fn is_damageable(self) -> bool {
        !self.is_empty() && self.item && item_max_damage(self) > 0
    }

    /// `ItemStack.isDamaged` (l.285) : endommageable et `damage > 0`.
    pub fn is_damaged(self) -> bool {
        self.is_damageable() && self.damage > 0
    }

    /// `ItemStack.getMaxDamage` (l.297) : `Item.getMaxDamage` (durabilité du
    /// tier/du matériau) ; 0 si l'item n'est pas endommageable.
    pub fn max_damage(self) -> u16 {
        item_max_damage(self)
    }

    /// Largeur de la barre de durabilité — `Item.getBarWidth` :
    /// `round(13 − damage × 13 / maxDamage)`.
    pub fn bar_width(self) -> i32 {
        let max = self.max_damage() as f32;
        if max <= 0.0 {
            return 0;
        }
        (13.0 - self.damage as f32 * 13.0 / max).round() as i32
    }

    /// Couleur de la barre — `Item.getBarColor` :
    /// `hsvToRgb(ratio/3, 1, 1)` avec `ratio = (max − damage)/max`
    /// (rouge → vert).
    pub fn bar_color(self) -> [f32; 4] {
        let max = self.max_damage() as f32;
        let ratio = if max <= 0.0 {
            1.0
        } else {
            ((max - self.damage as f32) / max).max(0.0)
        };
        let (r, g, b) = hsv_to_rgb(ratio / 3.0, 1.0, 1.0);
        [r, g, b, 1.0]
    }

    /// `ItemStack.hurt` (l.301-329) **sans son tag** : prédicat de casse
    /// `damage + amount >= maxDamage` (`l >= getMaxDamage()`) pour une pile
    /// endommageable (`isDamageableItem`). L'usure est écrite sur la pile par
    /// [`Inventory::damage_slot`] (comme `setDamageValue`) et l'appelant retire
    /// la pile cassée (`hurtAndBreak` → `shrink(1)`), cf.
    /// [`Inventory::damage_held`]. Solidité et `Unbreakable` sont portés par
    /// [`ItemStack::hurt_with`] : la pile seule ne porte pas son tag
    /// (`ItemMeta`, table latérale [`Inventory::metas`]).
    ///
    /// Variante sans métadonnée (Solidité/`Unbreakable` non vus) : le chemin
    /// fidèle de la pêche est `FishingState::catch_with_rod_meta` →
    /// [`ItemStack::hurt_with`].
    pub fn hurt(self, amount: u16) -> bool {
        self.is_damageable() && self.damage as u32 + amount as u32 >= self.max_damage() as u32
    }

    /// `ItemStack.hurt` (l.301-329) complet : applique `amount` points d'usure
    /// avec le tag de la pile (`meta` = `ItemStack.getTag`, table latérale
    /// [`Inventory::metas`]) :
    ///
    /// - `Unbreakable` (`ItemStack.isDamageableItem` l.276-283) : aucune usure ;
    /// - **Solidité** : `DigDurabilityEnchantment.shouldIgnoreDurabilityDrop`
    ///   (`DigDurabilityEnchantment.java` l.29-35) — chaque point s'applique
    ///   avec probabilité `1/(niveau + 1)` (`nextInt(niveau + 1) == 0`) pour les
    ///   outils/armes, et `0,6 + 0,4/(niveau + 1)` pour les **pièces d'armure**
    ///   (`ArmorItem`, dérivées par [`armor_info`]) : 60 % garantis par
    ///   `nextFloat() < 0.6`, sinon tirage normal ;
    /// - si **aucun** point ne s'applique, `hurt` retourne avant
    ///   `setDamageValue` : la pile reste intacte et le retour est `false` ;
    /// - sinon les points retenus sont écrits (`setDamageValue`) et le retour
    ///   est `damage >= maxDamage`.
    pub fn hurt_with(&mut self, amount: u16, meta: Option<&ItemMeta>, rng: &mut u32) -> bool {
        if !self.is_damageable() || meta.is_some_and(|m| m.unbreakable) {
            return false;
        }
        if amount > 0 {
            let level = meta.map_or(0, |m| level_of(m, "unbreaking"));
            let armor = armor_info(*self).is_some();
            let applied = unbreaking_damage_for(amount as u32, level, armor, rng) as u16;
            if applied == 0 {
                return false;
            }
            self.damage = self.damage.saturating_add(applied);
        }
        self.damage >= self.max_damage()
    }

    /// Taille de pile Vanilla de cette pile (`Item.getMaxStackSize`) : 1 pour
    /// les outils/armures, 16 pour les œufs/panneaux/seaux, 64 pour les blocs
    /// et matériaux. Données : `items.json`/`blocks.json` (`minecraft_data`).
    pub fn max_stack(self) -> u8 {
        if self.is_empty() {
            return MAX_STACK;
        }
        if self.item {
            crate::minecraft_data::item_max_stack(self.id)
        } else {
            let size = crate::minecraft_data::stack_size(self.id);
            if size == 0 {
                MAX_STACK
            } else {
                (size.min(MAX_STACK as u32)) as u8
            }
        }
    }
}

/// `Mth.hsvToRgb` (Mth.java) : h, s, v ∈ [0,1] → (r, g, b) ∈ [0,1].
fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let i = ((h * 6.0) as i32).rem_euclid(6);
    let f = h * 6.0 - (h * 6.0).floor();
    let f1 = v * (1.0 - s);
    let f2 = v * (1.0 - f * s);
    let f3 = v * (1.0 - (1.0 - f) * s);
    match i {
        0 => (v, f3, f1),
        1 => (f2, v, f1),
        2 => (f1, v, f3),
        3 => (f1, f2, v),
        4 => (f3, f1, v),
        _ => (v, f1, f2),
    }
}

// ─────────────────────────── Outils (`Tiers.java`) ───────────────────────────

/// Type d'outil — préfixe du nom d'item (`wooden_pickaxe`…) et tag de blocs
/// `mineable/<tag>` (Prismarine `material`) que l'outil accélère.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Pickaxe,
    Axe,
    Shovel,
    Hoe,
    /// `SwordItem` : n'accélère que la toile d'araignée (15) et
    /// `SWORD_EFFICIENT` (1,5) — les deux sont portés localement
    /// ([`sword_efficient_block`]).
    Sword,
}

impl ToolKind {
    /// Tag `mineable/*` accéléré par l'outil (`DiggerItem.blocks`) ; `None`
    /// pour l'épée (`SwordItem.getDestroySpeed`, cas particuliers).
    pub fn material_tag(self) -> Option<&'static str> {
        match self {
            ToolKind::Pickaxe => Some("mineable/pickaxe"),
            ToolKind::Axe => Some("mineable/axe"),
            ToolKind::Shovel => Some("mineable/shovel"),
            ToolKind::Hoe => Some("mineable/hoe"),
            ToolKind::Sword => None,
        }
    }

    /// Suffixe de nom (`minecraft:iron_pickaxe` → `_pickaxe`).
    fn suffix(self) -> &'static str {
        match self {
            ToolKind::Pickaxe => "_pickaxe",
            ToolKind::Axe => "_axe",
            ToolKind::Shovel => "_shovel",
            ToolKind::Hoe => "_hoe",
            ToolKind::Sword => "_sword",
        }
    }
}

/// Données d'un outil (tier + valeurs dérivées) — `TieredItem`/`Tiers.java`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolInfo {
    pub kind: ToolKind,
    /// Niveau du tier (`Tier.getLevel` : bois 0, pierre 1, fer 2, diamant 3,
    /// netherite 4 ; l'or reste 0).
    pub tier: u8,
    /// Vitesse de minage (`Tier.getSpeed` : 2/4/6/8/12/9).
    pub speed: f32,
    /// Dégâts d'attaque **totaux** (`Player.ATTACK_DAMAGE` de base 1,0 +
    /// modificateur de l'item, `DiggerItem`/`SwordItem`).
    pub attack_damage: f32,
    /// Vitesse d'attaque **totale** (`getAttributeValue(ATTACK_SPEED)` :
    /// base joueur 4,0 + modificateur `ADDITION` de l'item).
    pub attack_speed: f32,
    /// Durabilité (`Tier.getUses` : 59/131/250/1561/32/2031).
    pub uses: u16,
}

/// `Attributes.ATTACK_SPEED` de base du joueur (`Player.createAttributes`) :
/// 4,0 attaques/s sans modificateur d'item.
pub const BASE_ATTACK_SPEED: f32 = 4.0;

/// Niveau de tier par préfixe de matériau (`Tiers.java`) :
/// `(préfixe, level, speed, damage_bonus, uses)`.
const TIERS: &[(&str, u8, f32, f32, u16)] = &[
    ("wooden", 0, 2.0, 0.0, 59),
    ("stone", 1, 4.0, 1.0, 131),
    ("iron", 2, 6.0, 2.0, 250),
    ("diamond", 3, 8.0, 3.0, 1561),
    ("golden", 0, 12.0, 0.0, 32),
    ("netherite", 4, 9.0, 4.0, 2031),
];

/// Données d'outil d'une pile (`TieredItem` : nom `<matériau>_<type>`) —
/// `None` pour les blocs/items non-outils.
pub fn tool_info(stack: ItemStack) -> Option<ToolInfo> {
    if stack.is_empty() || !stack.item {
        return None;
    }
    let name = crate::minecraft_data::item_name_by_id(stack.id as u32)?;
    let (kind, mat) = [
        (ToolKind::Pickaxe, "wooden_pickaxe"),
        (ToolKind::Axe, "wooden_axe"),
        (ToolKind::Shovel, "wooden_shovel"),
        (ToolKind::Hoe, "wooden_hoe"),
        (ToolKind::Sword, "wooden_sword"),
    ]
    .into_iter()
    .find_map(|(kind, proto)| name.strip_suffix(kind.suffix()).map(|mat| (kind, mat)))?;
    let (_, tier, speed, bonus, uses) = TIERS.iter().find(|(p, ..)| *p == mat)?;
    Some(ToolInfo {
        kind,
        tier: *tier,
        speed: *speed,
        attack_damage: base_attack_damage(kind, mat) + bonus,
        attack_speed: base_attack_speed(kind, mat),
        uses: *uses,
    })
}

/// Vitesse d'attaque d'un outil — `Items.java` l.798-827 : modificateur
/// `ADDITION` de `SwordItem`/`DiggerItem` ajouté à la base joueur 4,0.
fn base_attack_speed(kind: ToolKind, material: &str) -> f32 {
    match kind {
        // `new SwordItem(Tiers.X, 3, -2.4F)` → 4,0 − 2,4.
        ToolKind::Sword => 1.6,
        // `new ShovelItem(Tiers.X, 1.5F, -3.0F)` → 4,0 − 3,0.
        ToolKind::Shovel => 1.0,
        // `new PickaxeItem(Tiers.X, 1, -2.8F)` → 4,0 − 2,8.
        ToolKind::Pickaxe => 1.2,
        // `new AxeItem(...)` : bois/pierre −3,2, fer −3,1, or/diamant/
        // netherite −3,0.
        ToolKind::Axe => match material {
            "wooden" | "stone" => 0.8,
            "iron" => 0.9,
            _ => 1.0,
        },
        // `new HoeItem(...)` : bois −3,0, pierre −2,0, or −3,0, fer −1,0,
        // diamant/netherite 0,0.
        ToolKind::Hoe => match material {
            "wooden" | "golden" => 1.0,
            "stone" => 2.0,
            "iron" => 3.0,
            _ => 4.0,
        },
    }
}

/// Dégâts de base par (type, matériau) **avant** bonus de tier — arguments des
/// constructeurs `Items.java` (`new SwordItem(tier, dmg, speed)`,
/// `new AxeItem(tier, dmg, speed)`…) ; les dégâts finaux de `Player.attack`
/// ajoutent la base `ATTACK_DAMAGE = 1,0` du joueur (`Player.createAttributes`).
fn base_attack_damage(kind: ToolKind, material: &str) -> f32 {
    let axe = |wood: f32, stone: f32, iron: f32, gold: f32, diamond: f32, netherite: f32| {
        match material {
            "wooden" => wood,
            "stone" => stone,
            "iron" => iron,
            "golden" => gold,
            "diamond" => diamond,
            _ => netherite,
        }
    };
    match kind {
        // `SwordItem(Tiers.X, 3, -2.4F)`.
        ToolKind::Sword => 3.0,
        // `AxeItem(Tiers.X, d, -3.2F)` : bois 6, pierre 7, fer 6, or 6,
        // diamant 5, netherite 5 (`Items.java` l.801-826).
        ToolKind::Axe => axe(6.0, 7.0, 6.0, 6.0, 5.0, 5.0),
        // `PickaxeItem(Tiers.X, 1, -2.8F)`.
        ToolKind::Pickaxe => 1.0,
        // `ShovelItem(Tiers.X, 1.5F, -3.0F)`.
        ToolKind::Shovel => 1.5,
        // `HoeItem` : 0, pierre −1, fer −2, or 0, diamant −3, netherite −4.
        ToolKind::Hoe => axe(0.0, -1.0, -2.0, 0.0, -3.0, -4.0),
    }
}

// ───────────────────────── Armures (`ArmorMaterials.java`) ───────────────────

/// Données d'une pièce d'armure (`ArmorItem`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmorInfo {
    /// Index d'équipement `EquipmentSlot.getIndex` : 0 = pieds, 1 = jambes,
    /// 2 = torse, 3 = tête → slot d'inventaire `36 + slot`.
    pub slot: usize,
    /// Points d'armure (`ArmorMaterial.getDefenseForType`).
    pub defense: i32,
    /// Robustesse (`getToughness` : 2,0 diamant, 3,0 netherite, 0 sinon).
    pub toughness: f32,
    /// Durabilité (`getDurabilityForType` = base(type) × multiplicateur).
    pub uses: u16,
    /// Résistance au recul du matériau (`ArmorMaterials.getKnockbackResistance` :
    /// 0,1 pour la netherite, 0 sinon) — ajoutée en `ADDITION` par pièce.
    pub knockback_resistance: f32,
}

/// Matériaux d'armure `(préfixe, multiplicateur, toughness, défense
/// pieds/jambes/torse/tête, résistance au recul)` — `ArmorMaterials.java`
/// (`NETHERITE` : `3.0F`, `0.1F`).
const ARMOR_MATERIALS: &[(&str, u16, f32, [i32; 4], f32)] = &[
    ("leather", 5, 0.0, [1, 2, 3, 1], 0.0),
    ("chainmail", 15, 0.0, [1, 4, 5, 2], 0.0),
    ("iron", 15, 0.0, [2, 5, 6, 2], 0.0),
    ("golden", 7, 0.0, [1, 3, 5, 2], 0.0),
    ("diamond", 33, 2.0, [3, 6, 8, 3], 0.0),
    ("turtle", 25, 0.0, [2, 5, 6, 2], 0.0),
    ("netherite", 37, 3.0, [3, 6, 8, 3], 0.1),
];

/// Base de durabilité par type (`ArmorMaterials.HEALTH_FUNCTION_FOR_TYPE` :
/// bottes 13, jambes 15, torse 16, casque 11).
const ARMOR_DURABILITY_BASE: [u16; 4] = [13, 15, 16, 11];

/// Données d'armure d'une pile : nom `<matériau>_helmet|chestplate|leggings|boots`
/// (`ArmorItem`, `ArmorMaterials.java`). La tortue n'a qu'un casque.
pub fn armor_info(stack: ItemStack) -> Option<ArmorInfo> {
    if stack.is_empty() || !stack.item {
        return None;
    }
    let name = crate::minecraft_data::item_name_by_id(stack.id as u32)?;
    let (slot, suffix) = [
        (0usize, "_boots"),
        (1, "_leggings"),
        (2, "_chestplate"),
        (3, "_helmet"),
    ]
    .into_iter()
    .find(|(_, s)| name.ends_with(s))?;
    let mat = name.strip_suffix(suffix)?;
    let (_, mult, toughness, defenses, knockback_resistance) =
        ARMOR_MATERIALS.iter().find(|(p, ..)| *p == mat)?;
    Some(ArmorInfo {
        slot,
        defense: defenses[slot],
        toughness: *toughness,
        uses: ARMOR_DURABILITY_BASE[slot] * mult,
        knockback_resistance: *knockback_resistance,
    })
}

/// Slot d'inventaire visé par `Equipable.swapWithEquipmentSlot` au clic droit
/// (`ArmorItem.use`, `ElytraItem.use`) : pièce d'armure classique ou élytre
/// (torse). `None` pour les blocs équipables (citrouille sculptée, têtes), que
/// le clic droit ne fait pas basculer dans `use()` en 1.20.1.
pub fn equip_swap_slot(stack: ItemStack) -> Option<usize> {
    if let Some(info) = armor_info(stack) {
        return Some(Inventory::armor_slot(info.slot));
    }
    if stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32) == Some("elytra")
    {
        return Some(Inventory::armor_slot(2));
    }
    None
}

/// Son d'équipement (`Equipable.getEquipSound` : `SoundEvents.ARMOR_EQUIP_*`)
/// pour un nom technique d'item/bloc. Partagé par le joueur
/// (`equip_held_armor`) et les distributeurs (`ArmorItem.DISPENSE_ITEM_BEHAVIOR`).
pub fn equip_sound_for_name(name: &str) -> &'static str {
    if name == "elytra" {
        return "item.armor.equip_elytra";
    }
    if name == "turtle_helmet" {
        return "item.armor.equip_turtle";
    }
    if name.starts_with("leather_") {
        "item.armor.equip_leather"
    } else if name.starts_with("chainmail_") {
        "item.armor.equip_chain"
    } else if name.starts_with("iron_") {
        "item.armor.equip_iron"
    } else if name.starts_with("golden_") {
        "item.armor.equip_gold"
    } else if name.starts_with("diamond_") {
        "item.armor.equip_diamond"
    } else if name.starts_with("netherite_") {
        "item.armor.equip_netherite"
    } else {
        // `Equipable.getEquipSound()` par défaut : crânes/têtes, citrouille
        // sculptée, bouclier (`SoundEvents.ARMOR_EQUIP_GENERIC`).
        "item.armor.equip_generic"
    }
}

/// Son d'équipement d'une pile (item pur ou pile de bloc).
pub fn equip_sound_for_stack(stack: ItemStack) -> &'static str {
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
    } else {
        crate::minecraft_data::block_name(stack.id)
    };
    equip_sound_for_name(name)
}

/// Slot d'équipement (index armure : 0 pieds … 3 tête) accepté par
/// `Mob.getEquipmentSlotForItem` : pièces d'armure classiques, citrouille
/// sculptée / têtes de mobs (tête) et élytres (torse). `None` pour le reste.
/// Utilisé par `InventoryMenu` (`mayPlace` des slots d'armure et équipement
/// automatique au shift-clic).
pub fn armor_slot_index_for(stack: ItemStack) -> Option<usize> {
    if let Some(a) = armor_info(stack) {
        return Some(a.slot);
    }
    if stack.is_empty() {
        return None;
    }
    // Les têtes/citrouille peuvent être des piles de **bloc** (drops du monde).
    let name = if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)?
    } else {
        crate::minecraft_data::block_name(stack.id)
    };
    if name == "carved_pumpkin" || name.ends_with("_head") || name.ends_with("_skull") {
        Some(3)
    } else if name == "elytra" {
        Some(2)
    } else {
        None
    }
}

/// Durabilité maximale d'une pile : outils (`Tiers.getUses`), armures
/// (`ArmorMaterials.getDurabilityForType`), 0 sinon (`Item.getMaxDamage`).
pub fn item_max_damage(stack: ItemStack) -> u16 {
    if stack.item {
        match crate::minecraft_data::item_name_by_id(stack.id as u32) {
            // `Items.SHIELD = new ShieldItem((new Item.Properties()).durability(336))`
            // (`Items.java`), absent de `tool_info`/`armor_info`.
            Some("shield") => return crate::entity::health::SHIELD_MAX_DAMAGE,
            // `Items.CROSSBOW` : `.stacksTo(1).durability(465)`.
            Some("crossbow") => return 465,
            // `Items.BOW = new BowItem((new Item.Properties()).durability(384))`.
            Some("bow") => return 384,
            // `Items.FISHING_ROD = new FishingRodItem((new Item.Properties())
            //   .durability(64))` (`FishingRodItem` surcharge
            //   `getEnchantmentValue` mais pas la durabilité).
            Some("fishing_rod") => return 64,
            // `Items.FLINT_AND_STEEL` : `.durability(64)` (Items.java:779).
            Some("flint_and_steel") => return 64,
            // `Items.TRIDENT` : `.durability(250)`.
            Some("trident") => return 250,
            // `Items.SHEARS` : `.durability(238)` (`Items.java`).
            Some("shears") => return 238,
            // `Items.ELYTRA` : `.durability(432)` (`Items.java` l.756) ; absent
            // de `armor_info` (l'élytre n'est pas une `ArmorItem`).
            Some("elytra") => return crate::entity::health::ELYTRA_MAX_DAMAGE,
            // `Items.BRUSH = new BrushItem((new Item.Properties()).durability(64))`.
            Some("brush") => return 64,
            // `Items.CARROT_ON_A_STICK = new FoodOnAStickItem<>(...durability(25)...)`
            // (`Items.java:754`) et `WARPED_FUNGUS_ON_A_STICK` `.durability(100)`
            // (`Items.java:755`).
            Some("carrot_on_a_stick") => return 25,
            Some("warped_fungus_on_a_stick") => return 100,
            _ => {}
        }
    }
    if let Some(t) = tool_info(stack) {
        return t.uses;
    }
    if let Some(a) = armor_info(stack) {
        return a.uses;
    }
    0
}

/// Pile **réelle** produite par le ramassage d'une entité d'item au sol
/// (`ItemEntity.playerTouch`) : un item pur (charbon, diamant, graines…)
/// devient une pile d'item (`item: true`, icône `textures/item/*.png`), un bloc
/// posable devient une pile de bloc (posable). `count` est borné à `u8` ; la
/// répartition en plusieurs piles est faite par l'appelant
/// ([`Inventory::add_stack_remainder`]).
///
/// Câblage attendu (hors périmètre de ce lot) : `app/gameplay.rs`,
/// `update_items`, remplace `inv.add_items(it.block_id, it.count)` par
/// `inv.add_stack(pickup_stack(it.item_id, it.block_id, it.count))`.
pub fn pickup_stack(item_id: u16, block_id: u16, count: u32) -> ItemStack {
    let count = count.min(u8::MAX as u32) as u8;
    if count == 0 {
        return ItemStack::EMPTY;
    }
    if let Some(block) = crate::minecraft_data::item_block_item_of(item_id) {
        ItemStack::new(block, count)
    } else if crate::minecraft_data::item_info(item_id).is_some() {
        // Items purs **et** `ItemNameBlockItem` (graines, poudre de redstone,
        // nether wart…) gardent leur identité d'item (icône/nom) ; la pose les
        // convertit en bloc via `item_block_of`.
        ItemStack::new_item(item_id, count)
    } else if block_id != BLOCK_AIR {
        ItemStack::new(block_id, count)
    } else {
        ItemStack::EMPTY
    }
}

impl Default for ItemStack {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Nombre de slots de la hotbar
pub const HOTBAR_SIZE: usize = 9;
/// Nombre de slots du sac principal
pub const INVENTORY_MAIN_SIZE: usize = 27;
/// Slot off-hand (`Inventory.SLOT_OFFHAND` = 40).
pub const OFFHAND_SLOT: usize = 40;
/// Total de slots (hotbar + sac + armure + off-hand)
pub const INVENTORY_TOTAL: usize = HOTBAR_SIZE + INVENTORY_MAIN_SIZE + 4 + 1;

/// Inventaire complet du joueur (41 slots, layout vanilla)
#[derive(Debug, Clone)]
pub struct Inventory {
    /// Tous les slots : [hotbar 0..9] [main 9..36] [armure 36..40] [off-hand 40]
    pub slots: [ItemStack; INVENTORY_TOTAL],
    /// Métadonnées d'item (enchantements, nom, trim, dégâts NBT) **hors** de
    /// `ItemStack` : une table latérale par slot, pour que `ItemStack` reste
    /// `Copy` et utilisé partout sans changement de disposition. `None` = pas
    /// de métadonnée (les champs NBT inconnus restent dans le `tag` Java brut).
    metas: [Option<ItemMeta>; INVENTORY_TOTAL],
    /// Slot sélectionné dans la hotbar (0..=8)
    pub hotbar_selected: usize,
    /// Inventaire ouvert ?
    pub open: bool,
}

impl Default for Inventory {
    fn default() -> Self {
        // **Inventaire vide** comme Vanilla : le joueur commence sans rien
        // (l'ancien hotbar de debug — 15 stacks de 64 — a été retiré).
        Self {
            slots: [ItemStack::EMPTY; INVENTORY_TOTAL],
            metas: std::array::from_fn(|_| None),
            hotbar_selected: 0,
            open: false,
        }
    }
}

impl Inventory {
    pub fn new() -> Self {
        Self::default()
    }

    // ── Métadonnées latérales (`ItemMeta`, NBT d'item) ──────────────────────

    /// Métadonnées du slot (enchantements, nom, trim, dégâts NBT).
    pub fn meta(&self, slot: usize) -> Option<&ItemMeta> {
        self.metas.get(slot).and_then(Option::as_ref)
    }

    /// Métadonnées du slot, clonées (commodité pour les exporteurs).
    pub fn meta_cloned(&self, slot: usize) -> Option<ItemMeta> {
        self.meta(slot).cloned()
    }

    /// Écrit les métadonnées d'un slot. `None` efface la table latérale.
    ///
    /// Les dégâts subis (`ItemMeta.damage`) sont **recopiés** dans
    /// `ItemStack.damage`, qui reste la source de vérité pour le rendu de la
    /// barre de durabilité (les deux vues restent synchronisées).
    pub fn set_meta(&mut self, slot: usize, meta: Option<ItemMeta>) {
        if slot >= INVENTORY_TOTAL {
            return;
        }
        if let Some(meta) = &meta {
            if let Some(stack) = self.slots.get_mut(slot) {
                stack.damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
            }
        }
        self.metas[slot] = meta;
    }

    /// Retire et retourne les métadonnées d'un slot.
    pub fn take_meta(&mut self, slot: usize) -> Option<ItemMeta> {
        self.metas.get_mut(slot).and_then(Option::take)
    }

    /// Métadonnées de l'item en main (slot sélectionné de la hotbar).
    pub fn held_meta(&self) -> Option<&ItemMeta> {
        self.meta(self.hotbar_selected)
    }

    /// Échange les métadonnées de deux slots (équipement, hotbar, transferts).
    pub fn swap_slot_meta(&mut self, a: usize, b: usize) {
        if a < INVENTORY_TOTAL && b < INVENTORY_TOTAL && a != b {
            self.metas.swap(a, b);
            // Les dégâts suivent leur pile : on recale le miroir des deux slots.
            for slot in [a, b] {
                if let Some(meta) = &self.metas[slot] {
                    self.slots[slot].damage = meta.damage.clamp(0, u16::MAX as i32) as u16;
                }
            }
        }
    }

    /// Ajoute une pile en conservant ses métadonnées. Les piles empilables sans
    /// identité NBT (blocs, matériaux) passent par [`Inventory::add_stack`] ;
    /// un item à métadonnées (outil enchanté, armure nommée, pile de taille 1)
    /// rejoint un slot **vide** pour ne pas mélanger deux NBT différents.
    pub fn add_stack_with_meta(&mut self, stack: ItemStack, meta: Option<ItemMeta>) -> bool {
        self.add_stack_with_meta_remainder(stack, meta).is_empty()
    }

    /// Comme [`Inventory::add_stack_with_meta`], mais retourne l'**excédent**
    /// non ajouté (pile vide si tout est passé). Utilisé au ramassage d'une
    /// `ItemEntity` Java : la pile **et son NBT** (`meta`) restent ensemble, et
    /// un excédent conserve ses métadonnées sur l'entité au sol.
    pub fn add_stack_with_meta_remainder(
        &mut self,
        stack: ItemStack,
        meta: Option<ItemMeta>,
    ) -> ItemStack {
        let Some(meta) = meta else {
            return self.add_stack_remainder(stack);
        };
        if stack.is_empty() {
            return ItemStack::EMPTY;
        }
        let needs_own_slot = stack.max_stack() <= 1 || !meta.is_empty();
        if !needs_own_slot {
            return self.add_stack_remainder(stack);
        }
        let max = stack.max_stack().max(1);
        let mut remaining = stack.count;
        // Empiler uniquement sur une pile dont le NBT est **identique** : deux
        // piles de même item mais d'enchantement/nom différent ne fusionnent pas.
        if !meta.is_empty() {
            for i in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
                let s = &mut self.slots[i];
                if s.same_kind(stack) && self.metas[i].as_ref() == Some(&meta) && s.count < max {
                    let moved = (max - s.count).min(remaining);
                    s.count += moved;
                    remaining -= moved;
                    if remaining == 0 {
                        return ItemStack::EMPTY;
                    }
                }
            }
        }
        for i in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
            if remaining == 0 {
                break;
            }
            if self.slots[i].is_empty() {
                let moved = remaining.min(max);
                self.slots[i] = ItemStack {
                    count: moved,
                    // Miroir des dégâts NBT (`set_meta` fait de même pour un
                    // slot déjà rempli).
                    damage: meta.damage.clamp(0, u16::MAX as i32) as u16,
                    ..stack
                };
                self.metas[i] = Some(meta.clone());
                remaining -= moved;
            }
        }
        ItemStack {
            count: remaining,
            ..stack
        }
    }

    // ── Hotbar ──────────────────────────────────────────────────────────────

    /// Slot sélectionné dans la hotbar (0-indexed)
    pub fn selected_slot(&self) -> usize {
        self.hotbar_selected
    }

    /// Stack dans le slot sélectionné de la hotbar
    pub fn selected_stack(&self) -> ItemStack {
        self.slots[self.hotbar_selected]
    }

    /// Bloc ID tenu en main (0 = air si vide). Un item pur (lingot…) n'est
    /// pas posable : `BLOCK_AIR`, comme une main vide.
    pub fn held_block_id(&self) -> u16 {
        let stack = self.selected_stack();
        if stack.is_empty() || stack.item {
            BLOCK_AIR
        } else {
            stack.id
        }
    }

    /// Id d'**item pur** dont l'icône `textures/item/*.png` doit être rendue en
    /// main (épée, outil, nourriture, lingot…), ou `None` pour une main vide ou
    /// un bloc (rendu en cube).
    ///
    /// Équivalent de `ItemStack.getItem()` + `ItemRenderer` : un item qui a un
    /// bloc homonyme (`item_block_of`) reste un cube ; les autres utilisent le
    /// modèle plat « item/generated ».
    ///
    /// **Hook d'intégration** (`app/frame.rs`, après `renderer.set_hand`) :
    /// `renderer.set_hand_item(self.inventory.held_item_icon().unwrap_or(0), hand_visible, light, foil);`
    pub fn held_item_icon(&self) -> Option<u16> {
        let stack = self.selected_stack();
        if stack.is_empty() || !stack.item {
            return None;
        }
        // Un `ItemNameBlockItem` (graines, redstone…) est un item plat : sa
        // texture `textures/item/*.png` est rendue en main.
        crate::minecraft_data::item_has_icon_texture(stack.id).then_some(stack.id)
    }

    /// Défile la hotbar vers la droite (+1) ou la gauche (-1), avec wrap-around
    pub fn scroll(&mut self, delta: f32) {
        // delta > 0 → scroll bas → avance vers droite (comme Minecraft)
        if delta > 0.0 {
            self.hotbar_selected = (self.hotbar_selected + 1) % HOTBAR_SIZE;
        } else if delta < 0.0 {
            self.hotbar_selected = (self.hotbar_selected + HOTBAR_SIZE - 1) % HOTBAR_SIZE;
        }
    }

    /// Sélectionne directement un slot 0..=8 (touche 1-9)
    pub fn select_slot(&mut self, index: usize) {
        if index < HOTBAR_SIZE {
            self.hotbar_selected = index;
        }
    }

    // ── Ouverture ────────────────────────────────────────────────────────────

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    // ── Modification ─────────────────────────────────────────────────────────

    /// Consomme 1 item dans le slot en main (placement de bloc en survie).
    /// Retourne true si un item a été consommé (slot non vide).
    pub fn consume_held(&mut self) -> bool {
        let stack = &mut self.slots[self.hotbar_selected];
        if stack.is_empty() {
            return false;
        }
        stack.count -= 1;
        if stack.count == 0 {
            *stack = ItemStack::EMPTY;
            self.metas[self.hotbar_selected] = None;
        }
        true
    }

    /// Ajoute un item dans le premier slot disponible de la hotbar, puis du sac.
    /// Retourne true si l'item a pu être ajouté.
    pub fn add_item(&mut self, id: u16) -> bool {
        self.add_stack(ItemStack::new(id, 1))
    }

    /// Ajoute `count` exemplaires de `id` (empilement puis slots vides).
    /// Retourne le nombre réellement ajouté (peut être < count si l'inventaire est plein).
    /// Taille de pile respectée (`Item.getMaxStackSize`) — un bloc à pile 1
    /// (lit) occupe un slot par exemplaire.
    pub fn add_items(&mut self, id: u16, count: u32) -> u32 {
        let mut remaining = count;
        let max = ItemStack::new(id, 1).max_stack();
        // 1. Empiler sur les stacks existants du même id (blocs uniquement :
        //    un item pur de même id numérique ne doit pas absorber un bloc).
        for i in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
            if remaining == 0 {
                break;
            }
            let s = &mut self.slots[i];
            if s.id == id && !s.item && s.count < max {
                let space = (max - s.count) as u32;
                let moved = space.min(remaining);
                s.count += moved as u8;
                remaining -= moved;
            }
        }
        // 2. Remplir les slots vides
        for i in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
            if remaining == 0 {
                break;
            }
            if self.slots[i].is_empty() {
                let moved = remaining.min(max as u32);
                self.slots[i] = ItemStack::new(id, moved as u8);
                remaining -= moved;
            }
        }
        count - remaining
    }

    /// Ajoute une pile en préservant son identité bloc/item pur : empilement sur
    /// les stacks identiques (id **et** nature), puis slots vides.
    /// Retourne true si toute la pile a été ajoutée.
    pub fn add_stack(&mut self, stack: ItemStack) -> bool {
        self.add_stack_remainder(stack).is_empty()
    }

    /// Comme [`Inventory::add_stack`], mais retourne l'**excédent** non ajouté
    /// (pile vide si tout est passé) — utilisé par le craft répété du livre
    /// pour lâcher le surplus (`ServerPlaceRecipe` : inventaire plein → drop).
    /// Chaque pile garde **sa** taille maximale Vanilla (outil 1, œuf 16, bloc 64).
    pub fn add_stack_remainder(&mut self, stack: ItemStack) -> ItemStack {
        if stack.is_empty() {
            return ItemStack::EMPTY;
        }
        let max = stack.max_stack();
        let mut remaining = stack.count;
        for i in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
            if remaining == 0 {
                break;
            }
            let s = &mut self.slots[i];
            let s_max = s.max_stack().max(1);
            if s.same_kind(stack) && s.count < s_max {
                let space = (s_max - s.count) as u32;
                let moved = space.min(remaining as u32);
                s.count += moved as u8;
                remaining -= moved as u8;
            }
        }
        for i in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
            if remaining == 0 {
                break;
            }
            if self.slots[i].is_empty() {
                let moved = (remaining as u32).min(max as u32);
                self.slots[i] = ItemStack {
                    id: stack.id,
                    count: moved as u8,
                    item: stack.item,
                    damage: stack.damage,
                };
                remaining -= moved as u8;
            }
        }
        ItemStack {
            count: remaining,
            ..stack
        }
    }

    /// Slot hotbar[i] (accès direct)
    pub fn hotbar_slot(&self, i: usize) -> ItemStack {
        self.slots[i.min(HOTBAR_SIZE - 1)]
    }

    // ── Armure (`ArmorItem`, `Inventory.hurtArmor`) ──────────────────────────

    /// Slot d'inventaire de l'index d'équipement (`EquipmentSlot.getIndex` :
    /// 0 = pieds … 3 = tête) : `36 + index` (`Inventory.java` : `armor[0]`
    /// occupe le slot 36, `armor[3]` le slot 39).
    pub fn armor_slot(index: usize) -> usize {
        36 + index.min(3)
    }

    /// Points d'armure du joueur — `LivingEntity.getArmorValue` (l.1527) :
    /// `floor` de la somme des `defense` des pièces équipées (attribut ARMOR,
    /// base 0).
    pub fn armor_points(&self) -> i32 {
        self.armor_infos().iter().map(|a| a.defense).sum()
    }

    /// Robustesse totale (`Attributes.ARMOR_TOUGHNESS`, somme des pièces).
    pub fn armor_toughness(&self) -> f32 {
        self.armor_infos().iter().map(|a| a.toughness).sum()
    }

    /// EPF (`EnchantmentHelper.getDamageProtection`) d'une famille de dégâts :
    /// somme des protections des quatre pièces équipées, chaque pièce lue dans
    /// sa métadonnée latérale (`ItemMeta`). 0 sans enchantement.
    pub fn armor_epf(&self, damage_type: DamageType) -> i32 {
        (0..4)
            .filter_map(|i| self.meta(Self::armor_slot(i)))
            .map(|meta| epf_for(meta, damage_type))
            .sum()
    }

    /// `Attributes.KNOCKBACK_RESISTANCE` du joueur : somme des modificateurs
    /// `ADDITION` des pièces d'armure (`ArmorItem` : `0.1` par pièce en
    /// netherite, cf. `ArmorMaterials.NETHERITE`), bornée à `[0, 1]`.
    pub fn armor_knockback_resistance(&self) -> f32 {
        self.armor_infos()
            .iter()
            .map(|a| a.knockback_resistance)
            .sum::<f32>()
            .clamp(0.0, 1.0)
    }

    /// `EnchantmentHelper.getEnchantmentLevel(ench, LivingEntity)` : niveau
    /// **maximal** sur les quatre pièces d'armure équipées (et non la somme).
    pub fn armor_max_enchant_level(&self, id: &str) -> i32 {
        (0..4)
            .map(|i| self.armor_enchant_level(i, id))
            .max()
            .unwrap_or(0)
    }

    /// EPF des cinq familles, indexé par [`DamageType::index`] — contexte
    /// compact recopié dans `PlayerHealth` pour les dégâts de mobs/projectiles
    /// (appliqués hors de ce module).
    pub fn armor_epf_all(&self) -> [i32; 6] {
        DamageType::ALL.map(|damage_type| self.armor_epf(damage_type))
    }

    /// Niveau d'un enchantement sur la pièce d'armure `index` (0 = pieds,
    /// 3 = tête), 0 si la pièce ou la métadonnée est absente.
    pub fn armor_enchant_level(&self, index: usize, id: &str) -> i32 {
        self.meta(Self::armor_slot(index))
            .map_or(0, |meta| level_of(meta, id))
    }

    /// Niveau d'un enchantement de l'item tenu (0 si aucune métadonnée).
    pub fn held_enchant_level(&self, id: &str) -> i32 {
        self.held_meta().map_or(0, |meta| level_of(meta, id))
    }

    fn armor_infos(&self) -> Vec<ArmorInfo> {
        (0..4)
            .filter_map(|i| armor_info(self.slots[Self::armor_slot(i)]))
            .collect()
    }

    /// `Inventory.hurtArmor` (l.489-506) : chaque pièce équipée prend
    /// `max(1, raw/4)` points de dégâts (`hurtAndBreak`) ; une pièce qui casse
    /// est retirée (le créatif/spectateur n'use pas : `instabuild` vérifié par
    /// l'appelant). Seuls les `ArmorItem` s'usent (l.498 :
    /// `item instanceof ArmorItem`) — l'élytre du torse, qui n'en est pas un,
    /// est ignorée.
    ///
    /// Variante sans type de dégâts (aucun tag `IS_FIRE`) ; pour le tag feu,
    /// voir [`Inventory::hurt_armor_typed`] / [`Inventory::hurt_armor_unbreaking_typed`].
    pub fn hurt_armor(&mut self, raw_damage: f32) {
        self.hurt_armor_typed(raw_damage, false);
    }

    /// `Inventory.hurtArmor(DamageSource, amount, ALL_ARMOR_SLOTS)` : variante
    /// avec le tag `DamageTypeTags.IS_FIRE` (l.498). Quand `is_fire`, une
    /// pièce dont `Item.isFireResistant` est vrai (les pièces netherite) n'est
    /// pas usée.
    pub fn hurt_armor_typed(&mut self, raw_damage: f32, is_fire: bool) {
        let amount = crate::entity::health::armor_durability_damage(raw_damage);
        if amount == 0 {
            return;
        }
        for i in 0..4 {
            let slot = Self::armor_slot(i);
            if self.armor_piece_in(slot) && !(is_fire && self.armor_is_fire_resistant(slot)) {
                self.damage_slot(slot, amount);
            }
        }
    }

    /// Vrai si le slot contient une pièce d'armure (`ArmorItem`, [`armor_info`])
    /// — `Inventory.hurtArmor` l.498.
    fn armor_piece_in(&self, slot: usize) -> bool {
        self.slots.get(slot).copied().is_some_and(|s| armor_info(s).is_some())
    }

    /// `Item.isFireResistant` d'une pièce d'armure : `Items.java` marque
    /// `.fireResistant()` sur les pièces netherite (`netherite_*`).
    fn armor_is_fire_resistant(&self, slot: usize) -> bool {
        let Some(stack) = self.slots.get(slot).copied() else {
            return false;
        };
        stack.item
            && crate::minecraft_data::item_name_by_id(stack.id as u32)
                .is_some_and(|name| name.starts_with("netherite_"))
    }

    /// Comme [`Inventory::hurt_armor`], mais chaque pièce passe ses points
    /// d'usure par la règle **Solidité** (`ItemStack.hurt` :
    /// `unbreaking_damage_for(..., armor = true, rng)`, règle armure de
    /// `DigDurabilityEnchantment.shouldIgnoreDurabilityDrop`). Sans
    /// enchantement, le résultat est identique à [`Inventory::hurt_armor`].
    pub fn hurt_armor_unbreaking(&mut self, raw_damage: f32, rng: &mut u32) {
        self.hurt_armor_unbreaking_typed(raw_damage, false, rng);
    }

    /// Variante [`Inventory::hurt_armor_unbreaking`] avec le tag
    /// `DamageTypeTags.IS_FIRE` (l.498 : les pièces netherite ignifugées ne
    /// s'usent pas au feu).
    pub fn hurt_armor_unbreaking_typed(
        &mut self,
        raw_damage: f32,
        is_fire: bool,
        rng: &mut u32,
    ) {
        let amount = crate::entity::health::armor_durability_damage(raw_damage);
        if amount == 0 {
            return;
        }
        for i in 0..4 {
            let slot = Self::armor_slot(i);
            if self.armor_piece_in(slot) && !(is_fire && self.armor_is_fire_resistant(slot)) {
                self.damage_slot_unbreaking(slot, amount, rng);
            }
        }
    }

    /// `Player.hurtHelmet` → `Inventory.hurtArmor(source, amount,
    /// HELMET_SLOT_ONLY)` (`Inventory.java` l.489-506, `LivingEntity.hurt`
    /// l.1093-1096) : seules une pièce de tête (`ArmorItem`, slot 39) est usée,
    /// avec `max(1, raw/4)` points et les mêmes exceptions (`IS_FIRE` +
    /// `Item.isFireResistant`, `Unbreakable`, Solidité).
    ///
    /// Retourne `true` si un point d'usure a été appliqué (usage interne/tests).
    pub fn hurt_helmet(&mut self, raw_damage: f32, is_fire: bool, rng: &mut u32) -> bool {
        let amount = crate::entity::health::armor_durability_damage(raw_damage);
        if amount == 0 {
            return false;
        }
        let slot = Self::armor_slot(3);
        if !self.armor_piece_in(slot) || (is_fire && self.armor_is_fire_resistant(slot)) {
            return false;
        }
        let before = self.slots[slot].damage;
        self.damage_slot_unbreaking(slot, amount, rng);
        self.slots[slot].damage > before
    }

    // ── Outils tenus (minage / attaque) ─────────────────────────────────────

    /// Dégâts d'attaque de l'item en main — `Player.attack` :
    /// `getAttributeValue(ATTACK_DAMAGE)` = 1,0 de base + modificateur de
    /// l'item (`SwordItem`/`DiggerItem`, main seule).
    pub fn held_attack_damage(&self) -> f32 {
        1.0 + tool_info(self.selected_stack())
            .map(|t| t.attack_damage)
            .unwrap_or(0.0)
    }

    /// Vitesse d'attaque de l'item en main — `Player.getCurrentItemAttackStrengthDelay` :
    /// `getAttributeValue(ATTACK_SPEED)` = base joueur 4,0 + modificateur
    /// `ADDITION` de `SwordItem`/`DiggerItem` (main seule).
    pub fn held_attack_speed(&self) -> f32 {
        tool_info(self.selected_stack())
            .map(|t| t.attack_speed)
            .unwrap_or(BASE_ATTACK_SPEED)
    }

    /// Vitesse de destruction de l'item en main pour un bloc —
    /// `Player.getDestroySpeed` (l.663-699) : `ItemStack.getDestroySpeed`
    /// (outil : `speed` du tier si le bloc est dans son tag, sinon 1,0 ; épée :
    /// toile d'araignée 15,0, `SWORD_EFFICIENT` 1,5), **Efficacité**
    /// (`niveau² + 1` si vitesse > 1),
    /// multiplicateur **Haste / Conduit Power / Mining Fatigue**
    /// (`MobEffectUtil.hasDigSpeed` + table `DIG_SLOWDOWN`, l.673-691,
    /// [`crate::entity::effect::dig_speed_multiplier`]), puis `/5` les **yeux
    /// dans l'eau** sauf **Aqua Affinité**, et `/5` hors du sol. Le palier
    /// `hasCorrectToolForDrops` (/30 vs /100) est appliqué par
    /// [`crate::app::gameplay::mining_progress_per_tick_speed`]
    /// (`BlockState.getDestroyProgress`).
    pub fn held_destroy_speed(
        &self,
        block: u16,
        eye_in_water: bool,
        on_ground: bool,
        effects: &ActiveEffects,
    ) -> f32 {
        let stack = self.selected_stack();
        let mut f = match tool_info(stack) {
            Some(t) => match t.kind.material_tag() {
                Some(tag) if block_has_material(block, tag) => t.speed,
                Some(_) => 1.0,
                // `SwordItem.getDestroySpeed` : toile d'araignée (matériau
                // Prismarine « coweb ») 15,0 ; `BlockTags.SWORD_EFFICIENT`
                // 1,5 ; sinon 1,0.
                None => {
                    if crate::minecraft_data::material(block) == "coweb" {
                        15.0
                    } else if sword_efficient_block(block) {
                        1.5
                    } else {
                        1.0
                    }
                }
            },
            None => 1.0,
        };
        // `EnchantmentHelper.getBlockEfficiency` (outil tenu) : le bonus ne
        // s'applique que si la vitesse de base dépasse 1,0.
        let efficiency = self.held_enchant_level("efficiency");
        f = efficiency_mining_speed(f, efficiency);
        // `MobEffectUtil.hasDigSpeed` (Haste/Conduit Power) puis les facteurs
        // `DIG_SLOWDOWN` (l.673-691).
        f *= dig_speed_multiplier(effects);
        if eye_in_water {
            // `!EnchantmentHelper.hasAquaAffinity(this)` → /5.
            f = mining_speed_underwater(f, self.held_enchant_level("aqua_affinity"));
        }
        if !on_ground {
            f /= 5.0;
        }
        f
    }

    /// `hasCorrectToolForDrops` (`Player.getDestroySpeed` / facteur /30 vs
    /// /100) : vrai si le bloc n'exige pas d'outil
    /// (`!requiresCorrectToolForDrops`) ou si l'outil tenu est correct
    /// (`DiggerItem.isCorrectToolForDrops` : tag `mineable/*` + niveau de tier
    /// suffisant pour `NEEDS_{STONE,IRON,DIAMOND}_TOOL`).
    pub fn held_correct_tool(&self, block: u16) -> bool {
        if !crate::minecraft_data::block_by_id(block).is_some_and(|b| b.requires_tool()) {
            return true;
        }
        let Some(t) = tool_info(self.selected_stack()) else {
            return false;
        };
        // `SwordItem.isCorrectToolForDrops` : seule la toile d'araignée.
        let Some(tag) = t.kind.material_tag() else {
            return crate::minecraft_data::material(block) == "coweb";
        };
        if !block_has_material(block, tag) {
            return false;
        }
        t.tier >= needs_tool_tier(crate::minecraft_data::block_name(block))
    }

    // ── Durabilité (`ItemStack.hurtAndBreak`) ───────────────────────────────

    /// Niveau de Solidité du slot (`metas[slot]`), 0 sans métadonnée.
    pub fn slot_enchant_level(&self, slot: usize, id: &str) -> i32 {
        self.metas
            .get(slot)
            .and_then(Option::as_ref)
            .map_or(0, |meta| level_of(meta, id))
    }

    /// `ItemStack.hurtAndBreak` avec **Solidité** : les points d'usure passent
    /// d'abord par `unbreaking_damage_for` (`nextInt(niveau + 1) == 0` ; règle
    /// armure pour les `ArmorItem` de la pile, comme
    /// `DigDurabilityEnchantment.shouldIgnoreDurabilityDrop`). Sans
    /// enchantement, strictement identique à [`Inventory::damage_slot`].
    pub fn damage_slot_unbreaking(&mut self, slot: usize, amount: u16, rng: &mut u32) -> bool {
        let level = self.slot_enchant_level(slot, "unbreaking");
        // `shouldIgnoreDurabilityDrop` : `item instanceof ArmorItem` — la
        // clé est l'**item**, pas le slot (l'élytre suit la règle outil).
        let armor = self.armor_piece_in(slot);
        let actual = unbreaking_damage_for(amount as u32, level, armor, rng) as u16;
        self.damage_slot(slot, actual)
    }

    /// Variante Solidité de [`Inventory::damage_held`].
    pub fn damage_held_unbreaking(&mut self, amount: u16, rng: &mut u32) -> bool {
        self.damage_slot_unbreaking(self.hotbar_selected, amount, rng)
    }

    /// `ExperienceOrb.repairPlayerItems(player, value)` (1.20.1) : répare les
    /// items endommagés portant **Mending** choisis **au hasard** parmi les
    /// six emplacements d'équipement (`EquipmentSlot.values()` : main
    /// principale, main secondaire, pieds, jambes, torse, tête), avec
    /// `EnchantmentHelper.getRandomItemWith(MENDING, player, ItemStack::isDamaged)`.
    ///
    /// Chaque itération répare `min(value × 2, damage)` points (2 durabilité
    /// par XP d'**orbe**, `value` = valeur de l'orbe, pas le reste, fidèle à
    /// `repairPlayerItems` qui lit `this.value`), puis calcule
    /// `j = remaining − réparé / 2` ; si `j > 0`, recommence avec `j`, sinon
    /// renvoie `0`. Sans item endommagé, renvoie `remaining` (XP à créditer au
    /// joueur). `rng` est avancé d'un `nextInt(nombre de candidats)` par
    /// itération.
    pub fn repair_mending_items(&mut self, value: i32, rng: &mut u32) -> i32 {
        let mut remaining = value;
        if remaining <= 0 {
            return remaining;
        }
        // `EquipmentSlot.values()` : main principale (slot sélectionné),
        // main secondaire, pieds, jambes, torse, tête.
        let selected = self.hotbar_selected;
        let candidates_slots = [
            selected,
            OFFHAND_SLOT,
            Self::armor_slot(0),
            Self::armor_slot(1),
            Self::armor_slot(2),
            Self::armor_slot(3),
        ];
        for _ in 0..64 {
            let candidates: Vec<usize> = candidates_slots
                .iter()
                .copied()
                .filter(|&slot| {
                    let level = self.slot_enchant_level(slot, "mending");
                    let damaged = self
                        .slots
                        .get(slot)
                        .is_some_and(|stack| stack.damage > 0 && !stack.is_empty());
                    level > 0 && damaged
                })
                .collect();
            if candidates.is_empty() {
                return remaining;
            }
            let pick = crate::entity::rand_int(rng, candidates.len() as u32) as usize;
            let slot = candidates[pick];
            let damage = self.slots[slot].damage as i32;
            let repair = value
                .saturating_mul(MENDING_DURABILITY_PER_XP)
                .min(damage);
            let stack = &mut self.slots[slot];
            stack.damage = (damage - repair).max(0) as u16;
            if let Some(meta) = &mut self.metas[slot] {
                meta.damage = stack.damage as i32;
            }
            let leftover = remaining - repair / 2;
            if leftover <= 0 {
                return 0;
            }
            remaining = leftover;
        }
        remaining
    }

    /// `ItemStack.hurtAndBreak` sur un slot : ajoute les points de dégâts et,
    /// si l'item casse, retire la pile (`shrink(1)` + `setDamageValue(0)`).
    /// Retourne vrai si l'item a cassé. Les piles non endommageables
    /// (blocs, items purs) et les piles `Unbreakable`
    /// (`ItemStack.isDamageableItem` l.276-283) sont intactes ; le créatif
    /// (`instabuild`) est filtré par l'appelant.
    pub fn damage_slot(&mut self, slot: usize, amount: u16) -> bool {
        let Some(s) = self.slots.get_mut(slot) else {
            return false;
        };
        if !s.is_damageable()
            || amount == 0
            || self
                .metas
                .get(slot)
                .and_then(Option::as_ref)
                .is_some_and(|meta| meta.unbreakable)
        {
            return false;
        }
        s.damage = s.damage.saturating_add(amount);
        let broken = s.damage >= s.max_damage();
        if broken {
            *s = ItemStack::EMPTY;
        }
        // La table latérale suit les dégâts (`ItemMeta.damage`) ; une pile
        // cassée emporte ses enchantements avec elle (`hurtAndBreak`).
        if broken {
            self.metas[slot] = None;
        } else if let Some(meta) = &mut self.metas[slot] {
            meta.damage = s.damage as i32;
        }
        broken
    }

    /// `hurtAndBreak` sur l'item en main (slot sélectionné de la hotbar).
    pub fn damage_held(&mut self, amount: u16) -> bool {
        self.damage_slot(self.hotbar_selected, amount)
    }

    /// Touche `key.swapOffhand` en jeu (`ServerPlayerEntity` :
    /// `SWAP_ITEM_WITH_OFFHAND`) : échange l'item de la hotbar sélectionnée
    /// avec l'off-hand (slot 40), métadonnées comprises. Retourne `true` si un
    /// des deux slots contenait un item (Vanilla envoie l'action même si les
    /// deux sont vides, sans effet visible).
    pub fn swap_with_offhand(&mut self) -> bool {
        let slot = self.hotbar_selected;
        if slot >= HOTBAR_SIZE || slot == OFFHAND_SLOT {
            return false;
        }
        if self.slots[slot].is_empty() && self.slots[OFFHAND_SLOT].is_empty() {
            return false;
        }
        self.slots.swap(slot, OFFHAND_SLOT);
        self.swap_slot_meta(slot, OFFHAND_SLOT);
        true
    }

    /// `Equipable.swapWithEquipmentSlot` (`ArmorItem.use`, `ElytraItem.use`) :
    /// échange l'item en main avec la pièce du slot d'armure correspondant
    /// (casque/torse/jambes/pieds, élytre au torse) ; si le slot est vide,
    /// l'item y passe et la main se vide. Retourne vrai si l'échange a eu lieu
    /// (faux si la pièce portée est identique à celle en main,
    /// `ItemStack.matches`, ou porte la malédiction du lien
    /// `EnchantmentHelper.hasBindingCurse`).
    ///
    /// Le son d'équipement (`SoundEvents.ARMOR_EQUIP_*` / `ARMOR_EQUIP_ELYTRA`)
    /// est joué par l'appelant (`app::gameplay`, `LivingEntity.onEquipItem`),
    /// via [`equip_sound_for_stack`].
    ///
    /// La résistance au recul d'armure (`Attributes.KNOCKBACK_RESISTANCE`,
    /// 0,1 par pièce netherite) est lue par
    /// [`Inventory::armor_knockback_resistance`] et appliquée au recul du
    /// joueur (`LivingEntity.knockback`).
    pub fn equip_held_armor(&mut self) -> bool {
        let stack = self.selected_stack();
        let Some(slot) = equip_swap_slot(stack) else {
            return false;
        };
        let worn = self.slots[slot];
        // `EnchantmentHelper.hasBindingCurse(itemstack1)`.
        if self
            .meta(slot)
            .is_some_and(|m| m.level("binding_curse") > 0)
        {
            return false;
        }
        // `!ItemStack.matches(itemstack, itemstack1)` : même item, même
        // compte et même durabilité → rien à faire.
        if !worn.is_empty()
            && worn.same_kind(stack)
            && worn.count == stack.count
            && worn.damage == stack.damage
        {
            return false;
        }
        self.slots[slot] = stack;
        self.slots[self.hotbar_selected] = if worn.is_empty() {
            ItemStack::EMPTY
        } else {
            worn
        };
        self.swap_slot_meta(slot, self.hotbar_selected);
        true
    }

    /// Noms des blocs pour la hotbar (depuis les données officielles)
    pub fn block_display_name(id: u16) -> &'static str {
        if id == BLOCK_AIR {
            ""
        } else {
            crate::minecraft_data::display_name(id)
        }
    }

    // ── Persistance native (`player.json`) ──────────────────────────────────

    /// Capture les 41 slots, leurs métadonnées (`ItemMeta`) et le slot
    /// sélectionné dans la forme persistée. Le curseur d'une fenêtre ouverte
    /// est ajouté par l'appelant (`App::save_world`).
    pub fn to_saved(&self) -> crate::saves::SavedInventory {
        let mut slots = Vec::with_capacity(INVENTORY_TOTAL);
        for slot in 0..INVENTORY_TOTAL {
            let stack = self.slots[slot];
            if stack.is_empty() {
                slots.push(None);
            } else {
                let meta = self.metas[slot].as_ref();
                slots.push(Some(crate::saves::SavedVehicleStack::from_stack_with_meta(
                    stack, meta, None,
                )));
            }
        }
        crate::saves::SavedInventory {
            slots,
            selected_slot: self.hotbar_selected.min(HOTBAR_SIZE - 1),
            cursor: None,
        }
    }

    /// Restaure slots, métadonnées et slot sélectionné depuis `player.json`
    /// (part d'un inventaire vide).
    pub fn restore_from_saved(&mut self, saved: &crate::saves::SavedInventory) {
        *self = Self::default();
        for (slot, entry) in saved.slots.iter().enumerate().take(INVENTORY_TOTAL) {
            let Some(entry) = entry else { continue };
            if entry.count == 0 {
                continue;
            }
            let stack = entry.clone().to_stack();
            if stack.is_empty() {
                continue;
            }
            self.slots[slot] = stack;
            if let Some(meta) = entry.to_meta() {
                if !meta.is_empty() {
                    self.set_meta(slot, Some(meta));
                }
            }
        }
        self.hotbar_selected = saved.selected_slot.min(HOTBAR_SIZE - 1);
    }
}

/// `BlockTags.SWORD_EFFICIENT` 1.20.1 (`VanillaBlockTagsProvider` l.148 :
/// `#leaves`, `#saplings`, `#small_flowers`, `#crops` + liste explicite).
/// `minecraft_data` n'expose pas les tags de blocs Vanilla : table locale.
fn sword_efficient_block(block: u16) -> bool {
    let name = crate::minecraft_data::block_name(block);
    const LEAVES: &[&str] = &[
        "jungle_leaves",
        "oak_leaves",
        "spruce_leaves",
        "dark_oak_leaves",
        "acacia_leaves",
        "birch_leaves",
        "azalea_leaves",
        "flowering_azalea_leaves",
        "mangrove_leaves",
        "cherry_leaves",
    ];
    const SAPLINGS: &[&str] = &[
        "oak_sapling",
        "spruce_sapling",
        "birch_sapling",
        "jungle_sapling",
        "acacia_sapling",
        "dark_oak_sapling",
        "azalea",
        "flowering_azalea",
        "mangrove_propagule",
        "cherry_sapling",
    ];
    const SMALL_FLOWERS: &[&str] = &[
        "dandelion",
        "poppy",
        "blue_orchid",
        "allium",
        "azure_bluet",
        "red_tulip",
        "orange_tulip",
        "white_tulip",
        "pink_tulip",
        "oxeye_daisy",
        "cornflower",
        "lily_of_the_valley",
        "wither_rose",
        "torchflower",
    ];
    const CROPS: &[&str] = &[
        "beetroots",
        "carrots",
        "potatoes",
        "wheat",
        "melon_stem",
        "pumpkin_stem",
        "torchflower_crop",
        "pitcher_crop",
    ];
    const EXPLICIT: &[&str] = &[
        "grass",
        "fern",
        "dead_bush",
        "vine",
        "glow_lichen",
        "sunflower",
        "lilac",
        "rose_bush",
        "peony",
        "tall_grass",
        "large_fern",
        "hanging_roots",
        "pitcher_plant",
        "brown_mushroom",
        "red_mushroom",
        "sugar_cane",
        "pumpkin",
        "carved_pumpkin",
        "jack_o_lantern",
        "melon",
        "attached_pumpkin_stem",
        "attached_melon_stem",
        "lily_pad",
        "cocoa",
        "sweet_berry_bush",
        "cave_vines",
        "cave_vines_plant",
        "spore_blossom",
        "moss_carpet",
        "pink_petals",
        "big_dripleaf",
        "big_dripleaf_stem",
        "small_dripleaf",
        "nether_wart",
        "warped_fungus",
        "warped_roots",
        "nether_sprouts",
        "crimson_fungus",
        "weeping_vines",
        "weeping_vines_plant",
        "twisting_vines",
        "twisting_vines_plant",
        "crimson_roots",
        "chorus_plant",
        "chorus_flower",
    ];
    LEAVES.contains(&name)
        || SAPLINGS.contains(&name)
        || SMALL_FLOWERS.contains(&name)
        || CROPS.contains(&name)
        || EXPLICIT.contains(&name)
}

/// Le matériau Prismarine d'un bloc contient-il le tag `mineable/*` de
/// l'outil ? (`blocks.json` : `"material": "plant;mineable/axe"` → plusieurs
/// tags séparés par `;`, comme `BlockTags.MINEABLE_WITH_*`.)
fn block_has_material(block: u16, tag: &str) -> bool {
    crate::minecraft_data::material(block)
        .split(';')
        .any(|m| m == tag)
}

/// Niveau de tier minimal d'une pioche pour récolter le bloc —
/// `BlockTags.NEEDS_{STONE,IRON,DIAMOND}_TOOL` (data pack Vanilla 1.20.1,
/// consommés par `DiggerItem.isCorrectToolForDrops` l.44-51 ; tags non exposés
/// par `minecraft_data`). 0 = aucun besoin (pierre, cobblestone…).
fn needs_tool_tier(block_name: &str) -> u8 {
    const NEEDS_DIAMOND: &[&str] = &[
        "obsidian",
        "crying_obsidian",
        "netherite_block",
        "respawn_anchor",
        "ancient_debris",
    ];
    const NEEDS_IRON: &[&str] = &[
        "diamond_block",
        "diamond_ore",
        "deepslate_diamond_ore",
        "emerald_ore",
        "deepslate_emerald_ore",
        "emerald_block",
        "gold_block",
        "raw_gold_block",
        "gold_ore",
        "deepslate_gold_ore",
        "redstone_ore",
        "deepslate_redstone_ore",
    ];
    const NEEDS_STONE: &[&str] = &[
        "iron_block",
        "raw_iron_block",
        "iron_ore",
        "deepslate_iron_ore",
        "lapis_block",
        "lapis_ore",
        "deepslate_lapis_ore",
        "copper_block",
        "raw_copper_block",
        "copper_ore",
        "deepslate_copper_ore",
        "cut_copper_slab",
        "cut_copper_stairs",
        "cut_copper",
        "weathered_copper",
        "weathered_cut_copper_slab",
        "weathered_cut_copper_stairs",
        "weathered_cut_copper",
        "oxidized_copper",
        "oxidized_cut_copper_slab",
        "oxidized_cut_copper_stairs",
        "oxidized_cut_copper",
        "exposed_copper",
        "exposed_cut_copper_slab",
        "exposed_cut_copper_stairs",
        "exposed_cut_copper",
        "waxed_copper_block",
        "waxed_cut_copper_slab",
        "waxed_cut_copper_stairs",
        "waxed_cut_copper",
        "waxed_weathered_copper",
        "waxed_weathered_cut_copper_slab",
        "waxed_weathered_cut_copper_stairs",
        "waxed_weathered_cut_copper",
        "waxed_exposed_copper",
        "waxed_exposed_cut_copper_slab",
        "waxed_exposed_cut_copper_stairs",
        "waxed_exposed_cut_copper",
        "waxed_oxidized_copper",
        "waxed_oxidized_cut_copper_slab",
        "waxed_oxidized_cut_copper_stairs",
        "waxed_oxidized_cut_copper",
        "lightning_rod",
    ];
    if NEEDS_DIAMOND.contains(&block_name) {
        3
    } else if NEEDS_IRON.contains(&block_name) {
        2
    } else if NEEDS_STONE.contains(&block_name) {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::effect::{
        ActiveEffect, CONDUIT_POWER_EFFECT, HASTE_EFFECT, MINING_FATIGUE_EFFECT,
    };

    /// `MobEffectInstance` minimal pour les tests d'effets de statut.
    fn effect(id: &str, amplifier: i32) -> ActiveEffect {
        ActiveEffect {
            id: id.to_string(),
            amplifier,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        }
    }

    #[test]
    fn consume_held_decrements_then_empties_slot() {
        let mut inv = Inventory::new();
        inv.slots[0] = ItemStack::new(BLOCK_GRASS_BLOCK, 64);
        // Slot 0 (sélectionné) = 64 blocs d'herbe.
        assert_eq!(inv.selected_stack().count, 64);
        for expected in (1..=63u8).rev() {
            assert!(inv.consume_held());
            assert_eq!(inv.selected_stack().count, expected);
            assert_eq!(inv.selected_stack().id, BLOCK_GRASS_BLOCK);
        }
        // Dernier item : le slot devient vide.
        assert!(inv.consume_held());
        assert!(inv.selected_stack().is_empty());
        assert_eq!(inv.selected_stack().id, BLOCK_AIR);
        // Slot vide : plus rien à consommer.
        assert!(!inv.consume_held());
        assert!(inv.selected_stack().is_empty());
    }

    #[test]
    fn consume_held_only_touches_selected_slot() {
        let mut inv = Inventory::new();
        inv.slots[3] = ItemStack::new(BLOCK_OAK_PLANKS, 64);
        inv.slots[0] = ItemStack::new(BLOCK_GRASS_BLOCK, 64);
        inv.slots[1] = ItemStack::new(BLOCK_GRASS_BLOCK, 64);
        inv.select_slot(3); // oak_planks, 64
        assert_eq!(inv.selected_stack().id, BLOCK_OAK_PLANKS);
        assert!(inv.consume_held());
        assert_eq!(inv.hotbar_slot(3).count, 63);
        // Les autres slots sont intacts.
        assert_eq!(inv.hotbar_slot(0).count, 64);
        assert_eq!(inv.hotbar_slot(1).count, 64);
    }

    /// Une pile d'**item pur** (fonte) garde son identité : elle ne fusionne pas
    /// avec un bloc de même id numérique, et n'est pas posable.
    #[test]
    fn add_stack_preserves_item_identity() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let ingot = ItemStack::new_item(770, 3); // iron_ingot (items.json)
        assert!(inv.add_stack(ingot));
        assert_eq!(inv.slots[0], ingot);
        assert!(inv.slots[0].item);

        // `add_items` (drops, `/give`) reste un chemin de **bloc**.
        assert_eq!(inv.add_items(770, 1), 1);
        assert_eq!(inv.slots[0], ingot, "pas de fusion item pur + bloc");
        assert_eq!(inv.slots[1].id, 770);
        assert!(!inv.slots[1].item);

        // Empilement sur une pile d'items purs identique.
        assert!(inv.add_stack(ItemStack::new_item(770, 5)));
        assert_eq!(inv.slots[0].count, 8);

        // Un item pur n'est pas posable : main vide pour le placement.
        inv.select_slot(0);
        assert_eq!(inv.held_block_id(), BLOCK_AIR);
        inv.select_slot(1);
        assert_eq!(inv.held_block_id(), 770, "un bloc reste posable");
    }

    /// `held_item_icon` : items purs (épée, outil, nourriture) → id d'icône ;
    /// blocs et main vide → `None` (le bloc garde son cube).
    #[test]
    fn held_item_icon_for_pure_items_only() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let sword = crate::minecraft_data::item_id_by_name("wooden_sword").unwrap() as u16;
        inv.slots[0] = ItemStack::new_item(sword, 1);
        inv.select_slot(0);
        assert_eq!(inv.held_item_icon(), Some(sword));
        assert_eq!(
            inv.held_block_id(),
            BLOCK_AIR,
            "un item pur n'est pas posable"
        );

        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        inv.slots[0] = ItemStack::new(stone, 1);
        assert_eq!(inv.held_item_icon(), None, "un bloc reste un cube");

        inv.slots[0] = ItemStack::EMPTY;
        assert_eq!(inv.held_item_icon(), None, "main vide");
    }

    /// `add_stack` remplit les piles existantes puis les slots vides, et signale
    /// un inventaire plein.
    #[test]
    fn add_stack_fills_then_reports_full() {
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        inv.slots[0] = ItemStack::new(BLOCK_STONE, 60);
        assert!(inv.add_stack(ItemStack::new(BLOCK_STONE, 10)));
        assert_eq!(inv.slots[0].count, 64);
        assert_eq!(inv.slots[1].count, 6, "le reste dans le slot vide suivant");

        // Inventaire plein : échec signalé.
        for s in inv.slots.iter_mut() {
            *s = ItemStack::new(BLOCK_DIRT, MAX_STACK);
        }
        assert!(!inv.add_stack(ItemStack::new(BLOCK_STONE, 1)));
    }

    // ───────────────── Registre d'items : piles et ramassage ────────────────

    #[test]
    fn max_stack_uses_registry_sizes() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let item = |name: &str| crate::minecraft_data::item_id_by_name(name).unwrap() as u16;
        assert_eq!(ItemStack::new_item(item("diamond_sword"), 1).max_stack(), 1);
        assert_eq!(ItemStack::new_item(item("shield"), 1).max_stack(), 1);
        // `Items.SHIELD` : `durability(336)` (hors outils/armures).
        assert_eq!(
            ItemStack::new_item(item("shield"), 1).max_damage(),
            crate::entity::health::SHIELD_MAX_DAMAGE
        );
        assert_eq!(ItemStack::new_item(item("egg"), 1).max_stack(), 16);
        assert_eq!(ItemStack::new_item(item("oak_sign"), 1).max_stack(), 16);
        assert_eq!(ItemStack::new_item(item("diamond"), 1).max_stack(), 64);
        assert_eq!(ItemStack::new(BLOCK_STONE, 1).max_stack(), 64);
        // Un bloc à pile 1 (lit) occupe un slot par exemplaire (Vanilla).
        let bed = crate::minecraft_data::id_by_name("red_bed").unwrap();
        assert_eq!(ItemStack::new(bed, 1).max_stack(), 1);
        assert_eq!(ItemStack::EMPTY.max_stack(), MAX_STACK, "repli 64");
    }

    #[test]
    fn add_stack_respects_item_max_stack() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        for s in inv.slots.iter_mut() {
            *s = ItemStack::EMPTY;
        }
        let egg = crate::minecraft_data::item_id_by_name("egg").unwrap() as u16;
        // 20 œufs (pile 16) → 16 + 4 dans deux slots.
        assert!(inv.add_stack(ItemStack::new_item(egg, 20)));
        assert_eq!(inv.slots[0].count, 16);
        assert_eq!(inv.slots[1].count, 4);
        // Empilement d'un 17e : le slot plein est sauté.
        assert!(inv.add_stack(ItemStack::new_item(egg, 17)));
        assert_eq!(inv.slots[0].count, 16);
        assert_eq!(inv.slots[1].count, 16);
        assert_eq!(inv.slots[2].count, 5);
    }

    /// Ramassage d'un drop : le charbon d'un minerai devient un **item pur**,
    /// une pierre reste un bloc posable.
    #[test]
    fn pickup_stack_keeps_item_identity() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let coal = crate::minecraft_data::item_id_by_name("coal").unwrap() as u16;
        let coal_block = crate::minecraft_data::id_by_name("coal_block").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let stone_item = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;

        let picked = pickup_stack(coal, coal_block, 2);
        assert_eq!(picked, ItemStack::new_item(coal, 2));
        assert!(picked.item, "un item pur garde son identité");
        assert_eq!(picked.max_stack(), 64);
        assert_eq!(
            picked.max_stack(),
            crate::minecraft_data::item_max_stack(coal)
        );

        let picked = pickup_stack(stone_item, stone, 3);
        assert_eq!(picked, ItemStack::new(stone, 3));
        assert!(!picked.item, "un bloc posable reste une pile de bloc");

        // Entité sans registre (id d'item inconnu) : repli sur le bloc visuel.
        assert_eq!(pickup_stack(60_000, stone, 1), ItemStack::new(stone, 1));
        assert!(pickup_stack(60_000, 0, 1).is_empty());
        assert!(pickup_stack(coal, coal_block, 0).is_empty());
    }

    /// Le ramassage réel (drop de charbon → item) : l'entité porte l'id d'item,
    /// la pile ajoutée est l'item pur, et les recettes qui l'utilisent
    /// s'ajoutent depuis l'API `minecraft_data`.
    #[test]
    fn coal_drop_from_ore_is_an_item() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let coal_ore = crate::minecraft_data::id_by_name("coal_ore").unwrap();
        let entry = crate::minecraft_data::drops(coal_ore)
            .iter()
            .find(|d| d.item == "coal")
            .expect("coal_ore → coal");
        let item_id = crate::minecraft_data::item_id_u16(&entry.item).unwrap();
        assert_eq!(
            crate::minecraft_data::item_registry_name(item_id),
            Some("coal")
        );
        let block_id = crate::app::item_render_block("coal");
        let stack = pickup_stack(item_id, block_id, entry.min.max(1));
        assert!(stack.item);
        assert_eq!(stack.id, item_id);
        assert_eq!(crate::ui::container::stack_display_name(stack), "Coal");
    }

    // ── Outils / armures : données Vanilla (`Tiers.java`, `ArmorMaterials.java`) ──

    fn item(name: &str) -> u16 {
        crate::minecraft_data::item_id_by_name(name).unwrap_or_else(|| panic!("item {name}")) as u16
    }

    fn tool(name: &str) -> ToolInfo {
        tool_info(ItemStack::new_item(item(name), 1)).unwrap_or_else(|| panic!("outil {name}"))
    }

    /// Données d'outils : type, tier, vitesse (`Tier.getSpeed`), durabilité
    /// (`getUses`) et dégâts de base **hors** base joueur (1,0) —
    /// `Items.java` l.798-827.
    #[test]
    fn donnees_outils_vanilla() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let w = tool("wooden_pickaxe");
        assert_eq!(
            (w.kind, w.tier, w.speed, w.uses),
            (ToolKind::Pickaxe, 0, 2.0, 59)
        );
        assert_eq!(w.attack_damage, 1.0);
        let d = tool("diamond_sword");
        assert_eq!(
            (d.kind, d.tier, d.speed, d.uses),
            (ToolKind::Sword, 3, 8.0, 1561)
        );
        assert_eq!(d.attack_damage, 6.0, "3 + bonus de tier 3");
        assert_eq!(tool("netherite_axe").attack_damage, 9.0);
        assert_eq!(tool("stone_axe").attack_damage, 8.0);
        assert_eq!(tool("golden_shovel").attack_damage, 1.5);
        assert_eq!(tool("iron_hoe").attack_damage, 0.0, "−2 + 2");
        assert_eq!(tool("golden_hoe").uses, 32);
        // `ATTACK_SPEED` = base joueur 4,0 + modificateur `Items.java`
        // (épée −2,4 ; pelle −3,0 ; pioche −2,8 ; hache −3,2/−3,1/−3,0 ;
        // houe −3,0/−2,0/−1,0/0,0).
        assert_eq!(tool("diamond_sword").attack_speed, 1.6);
        assert_eq!(tool("wooden_shovel").attack_speed, 1.0);
        assert_eq!(tool("wooden_pickaxe").attack_speed, 1.2);
        assert_eq!(tool("wooden_axe").attack_speed, 0.8);
        assert_eq!(tool("iron_axe").attack_speed, 0.9);
        assert_eq!(tool("diamond_axe").attack_speed, 1.0);
        assert_eq!(tool("stone_hoe").attack_speed, 2.0);
        assert_eq!(tool("iron_hoe").attack_speed, 3.0);
        assert_eq!(tool("netherite_hoe").attack_speed, 4.0);
        // Un bloc n'est pas un outil ; `held_attack_damage` ajoute la base 1,0.
        assert!(tool_info(ItemStack::new(BLOCK_STONE, 1)).is_none());
        let mut inv = Inventory::new();
        inv.slots[0] = ItemStack::new_item(item("diamond_sword"), 1);
        assert_eq!(inv.held_attack_damage(), 7.0, "1,0 + 6,0");
        assert_eq!(inv.held_attack_speed(), 1.6, "base 4,0 − 2,4");
        inv.slots[0] = ItemStack::EMPTY;
        assert_eq!(inv.held_attack_speed(), BASE_ATTACK_SPEED, "main nue");
    }

    /// Données d'armures : slot (0 = pieds … 3 = tête), défense, robustesse et
    /// durabilité (`ArmorMaterials.getDurabilityForType`) ; somme d'armure.
    #[test]
    fn donnees_armures_vanilla() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let armor = |name: &str| armor_info(ItemStack::new_item(item(name), 1)).unwrap();
        let h = armor("diamond_helmet");
        assert_eq!(
            (h.slot, h.defense, h.toughness, h.uses),
            (3, 3, 2.0, 363),
            "11 × 33"
        );
        let c = armor("diamond_chestplate");
        assert_eq!((c.slot, c.defense, c.uses), (2, 8, 528), "16 × 33");
        let l = armor("netherite_leggings");
        assert_eq!(
            (l.slot, l.defense, l.toughness, l.uses),
            (1, 6, 3.0, 555),
            "15 × 37"
        );
        let b = armor("leather_boots");
        assert_eq!((b.slot, b.defense, b.uses), (0, 1, 65), "13 × 5");
        assert_eq!(armor("turtle_helmet").defense, 2);
        assert_eq!(armor("chainmail_chestplate").defense, 5);
        assert!(armor_info(ItemStack::new(BLOCK_STONE, 1)).is_none());

        let mut inv = Inventory::new();
        for (slot, name) in [
            (36, "diamond_boots"),
            (37, "diamond_leggings"),
            (38, "diamond_chestplate"),
            (39, "diamond_helmet"),
        ] {
            inv.slots[slot] = ItemStack::new_item(item(name), 1);
        }
        assert_eq!(inv.armor_points(), 20, "3+6+8+3");
        assert_eq!(inv.armor_toughness(), 8.0, "2 × 4 pièces diamant");
    }

    /// `ItemStack.hurt` : la pile casse quand `damage >= maxDamage` ; la
    /// barre (`getBarWidth`/`getBarColor`) suit la durabilité restante.
    #[test]
    fn durabilite_casse_a_max_damage() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let sword = ItemStack::new_item(item("diamond_sword"), 1);
        assert_eq!(sword.max_damage(), 1561);
        assert!(sword.is_damageable() && !sword.is_damaged());
        assert!(!sword.hurt(1560), "1560 points : intact");
        assert!(sword.hurt(1561), "casse à maxDamage");
        // Un bloc n'est pas endommageable : `hurt` sans effet.
        assert!(!ItemStack::new(BLOCK_STONE, 1).hurt(1));
        assert_eq!(ItemStack::new(BLOCK_STONE, 1).max_damage(), 0);
        // `Items.ELYTRA` : durabilité 432, usée par `updateFallFlying`.
        let elytra = ItemStack::new_item(item("elytra"), 1);
        assert_eq!(elytra.max_damage(), 432);
        assert!(!elytra.hurt(431), "431 points : encore en vol");
        assert!(elytra.hurt(432), "casse à 432");

        // Barre : pleine à 0 dégât, vide à maxDamage, rouge à l'agonie.
        let neuf = ItemStack::new_item(item("iron_pickaxe"), 1);
        assert_eq!(neuf.bar_width(), 13);
        assert_eq!(
            ItemStack {
                damage: 1561,
                ..sword
            }
            .bar_width(),
            0,
            "cassée"
        );
        let use_pile = ItemStack {
            damage: 125,
            ..neuf
        };
        assert_eq!(
            use_pile.bar_width(),
            (13.0f32 - 125.0 * 13.0 / 250.0).round() as i32
        );
        // À mi-usure la teinte est jaune (ratio 0,5), rouge à l'agonie.
        assert!(
            (use_pile.bar_color()[0] - use_pile.bar_color()[1]).abs() < 1e-3,
            "jaune"
        );
        let agonie = ItemStack {
            damage: 200,
            ..neuf
        };
        assert!(
            agonie.bar_color()[0] > agonie.bar_color()[1],
            "rouge dominant"
        );
        assert!(neuf.bar_color()[1] > neuf.bar_color()[0], "vert à neuf");
    }

    /// `Inventory.damage_slot`/`damage_held` : la pile cassée est retirée ;
    /// `equip_held_armor` échange la main et le slot d'armure.
    #[test]
    fn usure_et_equipement() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        inv.select_slot(0);
        inv.slots[0] = ItemStack::new_item(item("wooden_pickaxe"), 1);
        assert!(!inv.damage_held(58));
        assert_eq!(inv.slots[0].damage, 58);
        assert!(inv.damage_held(1), "59e point : casse");
        assert!(inv.slots[0].is_empty());

        // Armure : la main se vide dans un slot vide, puis échange.
        inv.slots[0] = ItemStack::new_item(item("iron_helmet"), 1);
        assert!(inv.equip_held_armor());
        assert_eq!(inv.slots[Inventory::armor_slot(3)].id, item("iron_helmet"));
        assert!(inv.slots[0].is_empty());
        inv.slots[0] = ItemStack::new_item(item("diamond_helmet"), 1);
        assert!(inv.equip_held_armor());
        assert_eq!(inv.slots[39].id, item("diamond_helmet"));
        assert_eq!(inv.slots[0].id, item("iron_helmet"), "échange");
        // Même pièce en main et portée : rien (`ItemStack.matches`).
        inv.slots[0] = ItemStack::new_item(item("diamond_helmet"), 1);
        assert!(!inv.equip_held_armor());
        assert_eq!(inv.slots[39].id, item("diamond_helmet"));
        // Un bloc n'est pas équipable.
        inv.slots[0] = ItemStack::new(BLOCK_STONE, 1);
        assert!(!inv.equip_held_armor());

        // Élytre (`ElytraItem.use` → `swapWithEquipmentSlot`) : torse, slot 38.
        inv.slots[0] = ItemStack::new_item(item("elytra"), 1);
        inv.slots[Inventory::armor_slot(2)] = ItemStack::EMPTY;
        inv.set_meta(Inventory::armor_slot(2), None);
        assert!(inv.equip_held_armor());
        assert_eq!(inv.slots[Inventory::armor_slot(2)].id, item("elytra"));
        assert!(inv.slots[0].is_empty());
        // Même élytre : aucun échange.
        inv.slots[0] = ItemStack::new_item(item("elytra"), 1);
        assert!(!inv.equip_held_armor());
        // Malédiction du lien sur la pièce portée : échange refusé.
        let mut curse = ItemMeta::new();
        assert!(curse.add("binding_curse", 1));
        inv.set_meta(Inventory::armor_slot(2), Some(curse));
        inv.slots[0] = ItemStack::new_item(item("netherite_chestplate"), 1);
        assert!(!inv.equip_held_armor(), "binding curse bloque l'échange");
        assert_eq!(inv.slots[0].id, item("netherite_chestplate"));
        assert_eq!(inv.slots[Inventory::armor_slot(2)].id, item("elytra"));

        // Sons d'équipement (`Equipable.getEquipSound`).
        assert_eq!(equip_sound_for_name("diamond_helmet"), "item.armor.equip_diamond");
        assert_eq!(equip_sound_for_name("chainmail_boots"), "item.armor.equip_chain");
        assert_eq!(equip_sound_for_name("golden_leggings"), "item.armor.equip_gold");
        assert_eq!(equip_sound_for_name("leather_chestplate"), "item.armor.equip_leather");
        assert_eq!(equip_sound_for_name("iron_helmet"), "item.armor.equip_iron");
        assert_eq!(equip_sound_for_name("netherite_boots"), "item.armor.equip_netherite");
        assert_eq!(equip_sound_for_name("turtle_helmet"), "item.armor.equip_turtle");
        assert_eq!(equip_sound_for_name("elytra"), "item.armor.equip_elytra");
        assert_eq!(equip_sound_for_name("carved_pumpkin"), "item.armor.equip_generic");

        // `hurt_armor` : chaque pièce prend `max(1, brut/4)`.
        inv.slots[39] = ItemStack::new_item(item("diamond_helmet"), 1);
        inv.hurt_armor(10.0);
        assert_eq!(inv.slots[39].damage, 2);
        inv.hurt_armor(0.0);
        assert_eq!(inv.slots[39].damage, 2, "brut nul : rien");
    }

    /// `ItemStack` reste `Copy` : les métadonnées vivent dans une table latérale
    /// de l'inventaire, avec miroir des dégâts et transfert à l'équipement.
    #[test]
    fn itemstack_reste_copy_et_meta_laterale() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<ItemStack>();

        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        let sword = ItemStack::new_item(item("diamond_sword"), 1);
        inv.slots[0] = sword;
        inv.select_slot(0);

        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        assert!(meta.add("unbreaking", 3));
        meta.custom_name = Some("Excalibur".to_string());
        meta.damage = 12;
        inv.set_meta(0, Some(meta.clone()));
        assert_eq!(inv.meta(0), Some(&meta));
        assert_eq!(inv.slots[0].damage, 12, "dégâts NBT recopiés sur la pile");
        assert_eq!(inv.held_meta().unwrap().level("sharpness"), 5);

        // Les dégâts subis restent synchronisés avec `ItemMeta.damage`.
        assert!(!inv.damage_held(5));
        assert_eq!(inv.meta(0).unwrap().damage, 17);
        assert_eq!(inv.slots[0].damage, 17);

        // Échange avec le slot d'armure : le NBT suit la pile.
        inv.slots[1] = ItemStack::new_item(item("diamond_helmet"), 1);
        let mut helmet_meta = ItemMeta::new();
        assert!(helmet_meta.add("protection", 4));
        inv.set_meta(1, Some(helmet_meta.clone()));
        inv.select_slot(1);
        assert!(inv.equip_held_armor());
        assert!(
            inv.meta(1).is_none(),
            "la main se vide et n'emporte pas le NBT du casque"
        );
        assert_eq!(
            inv.meta(Inventory::armor_slot(3)).unwrap(),
            &helmet_meta,
            "le casque emporte son NBT"
        );
        assert_eq!(inv.meta(0).unwrap().level("sharpness"), 5);

        // Swap explicite puis retrait.
        inv.swap_slot_meta(0, 1);
        assert!(inv.meta(0).is_none());
        assert_eq!(inv.meta(1).unwrap().level("sharpness"), 5);
        let taken = inv.take_meta(1).expect("métadonnées retirées");
        assert_eq!(taken.level("sharpness"), 5);
        assert!(inv.meta(1).is_none());

        // Une pile cassée perd ses enchantements.
        inv.slots[2] = ItemStack::new_item(item("wooden_pickaxe"), 1);
        inv.set_meta(2, Some(meta));
        assert!(inv.damage_slot(2, 59));
        assert!(inv.slots[2].is_empty());
        assert!(inv.meta(2).is_none());
    }

    /// Ramassage d'une pile NBT : la pile **et** ses métadonnées sont ajoutées ;
    /// deux NBT différents ne partagent jamais un slot, et l'excédent retourné
    /// garde le compte (le NBT reste côté entité au sol).
    #[test]
    fn add_stack_with_meta_remainder_preserve_le_nbt() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        let sword = ItemStack::new_item(item("diamond_sword"), 1);
        let mut first = ItemMeta::new();
        first.custom_name = Some("Aiguille".to_string());
        first.damage = 3;
        let left = inv.add_stack_with_meta_remainder(sword, Some(first.clone()));
        assert!(left.is_empty());
        let mut second = ItemMeta::new();
        second.custom_name = Some("Excalibur".to_string());
        let left = inv.add_stack_with_meta_remainder(sword, Some(second.clone()));
        assert!(left.is_empty());
        let slot_a = inv
            .slots
            .iter()
            .position(|s| s.id == sword.id)
            .expect("première épée");
        let slot_b = inv
            .slots
            .iter()
            .rposition(|s| s.id == sword.id)
            .expect("seconde épée");
        assert_ne!(slot_a, slot_b, "deux NBT distincts, deux slots");
        assert_eq!(inv.meta(slot_a), Some(&first));
        assert_eq!(inv.meta(slot_b), Some(&second));
        assert_eq!(inv.slots[slot_a].damage, 3, "dégâts recopiés");

        // Une pile NBT ne fusionne jamais dans une pile sans NBT.
        let plain_slot = inv
            .slots
            .iter()
            .position(|s| s.is_empty())
            .expect("slot libre");
        inv.slots[plain_slot] = ItemStack::new_item(item("cobblestone"), 64);
        let mut named = ItemMeta::new();
        named.custom_name = Some("Pierres du temple".to_string());
        let left = inv.add_stack_with_meta_remainder(
            ItemStack::new_item(item("cobblestone"), 2),
            Some(named.clone()),
        );
        assert!(left.is_empty());
        assert!(inv.meta(plain_slot).is_none(), "pile simple intacte");
        let named_slot = inv
            .slots
            .iter()
            .enumerate()
            .find(|(slot, s)| *slot != plain_slot && s.id == item("cobblestone"))
            .map(|(slot, _)| slot)
            .expect("seconde pile de cobblestone");
        assert_eq!(inv.meta(named_slot), Some(&named));
        assert_eq!(inv.slots[named_slot].count, 2);

        // Inventaire plein : l'excédent est rendu avec son compte.
        for slot in 0..HOTBAR_SIZE + INVENTORY_MAIN_SIZE {
            inv.slots[slot] = ItemStack::new_item(item("stone"), 64);
            inv.set_meta(slot, None);
        }
        let left = inv.add_stack_with_meta_remainder(
            ItemStack::new_item(item("diamond_sword"), 1),
            Some(second),
        );
        assert_eq!(left.count, 1);
        assert_eq!(left.id, item("diamond_sword"));
    }

    // ── Enchantements appliqués (EPF, Efficacité, Solidité, Mending) ────────

    #[test]
    fn armure_lit_les_epf_des_metadonnees() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        let mut helmet = ItemMeta::new();
        assert!(helmet.add("protection", 4));
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("diamond_helmet"), 1);
        inv.set_meta(Inventory::armor_slot(3), Some(helmet));
        let mut boots = ItemMeta::new();
        assert!(boots.add("feather_falling", 4));
        assert!(boots.add("fire_protection", 2));
        inv.slots[Inventory::armor_slot(0)] = ItemStack::new_item(item("diamond_boots"), 1);
        inv.set_meta(Inventory::armor_slot(0), Some(boots));

        assert_eq!(inv.armor_epf(DamageType::Generic), 4);
        assert_eq!(inv.armor_epf(DamageType::Fire), 4 + 4);
        // Protection s'ajoute à toutes les familles : 4 + Chute IV (12).
        assert_eq!(inv.armor_epf(DamageType::Fall), 16);
        assert_eq!(inv.armor_epf(DamageType::Projectile), 4);
        assert_eq!(inv.armor_epf_all(), [4, 8, 16, 4, 4, 4]);
        assert_eq!(inv.armor_enchant_level(3, "protection"), 4);
        assert_eq!(inv.armor_enchant_level(2, "protection"), 0);
    }

    #[test]
    fn efficacite_et_aqua_affinite_sur_l_outil_tenu() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let none = ActiveEffects::default();
        let mut inv = Inventory::new();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        inv.slots[0] = ItemStack::new_item(item("diamond_pickaxe"), 1);
        inv.select_slot(0);
        // Sans enchantement : vitesse du tier (8), /5 sous l'eau.
        assert_eq!(inv.held_destroy_speed(stone, false, true, &none), 8.0);
        assert_eq!(inv.held_destroy_speed(stone, true, true, &none), 8.0 / 5.0);

        let mut meta = ItemMeta::new();
        assert!(meta.add("efficiency", 5));
        inv.set_meta(0, Some(meta));
        assert_eq!(inv.held_destroy_speed(stone, false, true, &none), 34.0, "8 + 26");
        // Aqua Affinité : plus de division par 5 ; hors sol : /5.
        let mut meta = ItemMeta::new();
        assert!(meta.add("efficiency", 5));
        assert!(meta.add("aqua_affinity", 1));
        inv.set_meta(0, Some(meta));
        assert_eq!(inv.held_destroy_speed(stone, true, true, &none), 34.0);
        assert_eq!(inv.held_destroy_speed(stone, false, false, &none), 34.0 / 5.0);
        assert_eq!(inv.held_enchant_level("efficiency"), 5);
        assert_eq!(inv.held_enchant_level("aqua_affinity"), 1);
    }

    /// `Player.getDestroySpeed` (l.673-691) : Haste / Conduit Power
    /// (`MobEffectUtil.hasDigSpeed` : `1 + 0,2 × (amplificateur max + 1)`) et
    /// Mining Fatigue (facteurs `0,3 / 0,09 / 0,0027 / 8,1×10⁻⁴`) modulent la
    /// vitesse de minage, avant les paliers eau / hors sol.
    #[test]
    fn haste_fatigue_conduit_sur_la_vitesse_de_minage() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        let mut inv = Inventory::new();
        inv.slots[0] = ItemStack::new_item(item("diamond_pickaxe"), 1);
        inv.select_slot(0);
        let speed = |inv: &Inventory, effects: &ActiveEffects| {
            inv.held_destroy_speed(stone, false, true, effects)
        };

        // Sans effet : vitesse du tier (8,0).
        let none = ActiveEffects::default();
        assert_eq!(speed(&inv, &none), 8.0);

        // Haste : `1 + 0,2 × (niveau + 1)` — I 1,2, II 1,4, III 1,6.
        for (amplifier, multiplier) in [(0, 1.2f32), (1, 1.4), (2, 1.6)] {
            let mut haste = ActiveEffects::default();
            haste.add(effect(HASTE_EFFECT, amplifier));
            assert!(
                (speed(&inv, &haste) - 8.0 * multiplier).abs() < 1e-4,
                "Haste amp {amplifier}"
            );
        }
        // Conduit Power partage le même maximum d'amplificateur.
        let mut conduit = ActiveEffects::default();
        conduit.add(effect(CONDUIT_POWER_EFFECT, 1));
        assert!((speed(&inv, &conduit) - 8.0 * 1.4).abs() < 1e-4);
        let mut both = ActiveEffects::default();
        both.add(effect(HASTE_EFFECT, 0));
        both.add(effect(CONDUIT_POWER_EFFECT, 2));
        assert!(
            (speed(&inv, &both) - 8.0 * 1.6).abs() < 1e-4,
            "max(Haste I, Conduit III)"
        );

        // Mining Fatigue : 0,3 / 0,09 / 0,0027 / 8,1×10⁻⁴ (amplificateur ≥ 3).
        for (amplifier, multiplier) in [
            (0, 0.3f32),
            (1, 0.09),
            (2, 0.0027),
            (3, 8.1e-4),
            (7, 8.1e-4),
        ] {
            let mut fatigue = ActiveEffects::default();
            fatigue.add(effect(MINING_FATIGUE_EFFECT, amplifier));
            let s = speed(&inv, &fatigue);
            assert!((s - 8.0 * multiplier).abs() < 1e-6, "Fatigue amp {amplifier}");
            assert!(s > 0.0 && s <= 8.0, "vitesse bornée : {s}");
        }
        // Haste II + Fatigue I : 8 × 1,4 × 0,09.
        let mut mix = ActiveEffects::default();
        mix.add(effect(HASTE_EFFECT, 1));
        mix.add(effect(MINING_FATIGUE_EFFECT, 0));
        assert!((speed(&inv, &mix) - 8.0 * 1.4 * 0.3).abs() < 1e-5);

        // L'ordre Java : multiplicateur d'effets **avant** les paliers eau /
        // hors sol (les multiplications commutent, la valeur est identique).
        let mut haste = ActiveEffects::default();
        haste.add(effect(HASTE_EFFECT, 0));
        assert!((inv.held_destroy_speed(stone, true, false, &haste) - 8.0 * 1.2 / 25.0).abs() < 1e-5);
    }

    #[test]
    fn solidite_reduit_l_usure_des_outils_et_armures() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        inv.slots[0] = ItemStack::new_item(item("diamond_pickaxe"), 1);
        let mut meta = ItemMeta::new();
        assert!(meta.add("unbreaking", 3));
        inv.set_meta(0, Some(meta));

        // Outil III : 25 % des points s'appliquent (durée de vie ×4).
        let mut rng = 0x1234_5678u32;
        let mut applied = 0;
        for _ in 0..2000 {
            inv.slots[0].damage = 0;
            let _ = inv.damage_slot_unbreaking(0, 1, &mut rng);
            applied += inv.slots[0].damage as u32;
        }
        assert!((450..=550).contains(&applied), "usure outil {applied}");

        // Armure III : ~70 % (60 % garantis + 40 % / 4).
        let mut inv = Inventory::new();
        let slot = Inventory::armor_slot(3);
        inv.slots[slot] = ItemStack::new_item(item("diamond_helmet"), 1);
        let mut meta = ItemMeta::new();
        assert!(meta.add("unbreaking", 3));
        inv.set_meta(slot, Some(meta));
        let mut applied = 0;
        for _ in 0..1000 {
            inv.slots[slot].damage = 0;
            inv.hurt_armor_unbreaking(4.0, &mut rng);
            applied += inv.slots[slot].damage as u32;
        }
        assert!((620..=780).contains(&applied), "usure armure {applied}");

        // Sans Solidité : usure intégrale (repli inchangé).
        inv.set_meta(slot, None);
        inv.slots[slot].damage = 0;
        inv.hurt_armor_unbreaking(4.0, &mut rng);
        assert_eq!(inv.slots[slot].damage, 1);
    }

    /// `DigDurabilityEnchantment.shouldIgnoreDurabilityDrop` (l.29-35) :
    /// probabilité `1/(niveau + 1)` d'appliquer chaque point d'usure pour les
    /// outils/armes, et `0,6 + 0,4/(niveau + 1)` pour les pièces d'armure
    /// (`ArmorItem`). Tirages **déterministes** (graine fixe) sur 20 000 jets.
    #[test]
    fn solidite_probabilites_outils_et_armures() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        const DRAWS: u32 = 20_000;
        // Outils/armes : `nextInt(niveau + 1) == 0` applique le point.
        for (level, expected) in [(1, 0.5), (2, 1.0 / 3.0), (3, 0.25)] {
            let mut rng = 0x1020_3040u32 ^ level as u32;
            let mut applied = 0u32;
            for _ in 0..DRAWS {
                applied += unbreaking_damage_for(1, level, false, &mut rng);
            }
            let rate = applied as f64 / f64::from(DRAWS);
            assert!(
                (rate - expected).abs() < 0.015,
                "outil niveau {level} : {rate} (attendu {expected})"
            );
        }
        // Pièces d'armure : 60 % garantis (`nextFloat() < 0.6`), sinon tirage.
        for (level, expected) in [(1, 0.8), (2, 0.6 + 0.4 / 3.0), (3, 0.7)] {
            let mut rng = 0x5566_7788u32 ^ level as u32;
            let mut applied = 0u32;
            for _ in 0..DRAWS {
                applied += unbreaking_damage_for(1, level, true, &mut rng);
            }
            let rate = applied as f64 / f64::from(DRAWS);
            assert!(
                (rate - expected).abs() < 0.015,
                "armure niveau {level} : {rate} (attendu {expected})"
            );
        }
        // Sans Solidité : `hurt` ne roule rien, tout s'applique.
        let mut rng = 1u32;
        assert_eq!(unbreaking_damage_for(17, 0, false, &mut rng), 17);
        assert_eq!(unbreaking_damage_for(0, 3, false, &mut rng), 0);
    }

    /// `ItemStack.hurt` (l.301-329) : `Unbreakable` n'use jamais, Solidité
    /// réduit l'usure (points tous ignorés → `false` **avant**
    /// `setDamageValue`), la pile casse à `maxDamage`, et la règle armure est
    /// celle des `ArmorItem` (dérivée de [`armor_info`], pas du slot).
    #[test]
    fn hurt_with_solidite_unbreakable_et_casse() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut rng = 0x0BAD_C0DEu32;

        // Solidité III sur une pioche en diamant : ~25 % des points s'appliquent.
        let mut pickaxe = ItemStack::new_item(item("diamond_pickaxe"), 1);
        let mut meta = ItemMeta::new();
        assert!(meta.add("unbreaking", 3));
        let (mut applied, mut ignored) = (0u32, 0u32);
        for _ in 0..2000 {
            pickaxe.damage = 0;
            assert!(!pickaxe.hurt_with(1, Some(&meta), &mut rng), "1 < 1561");
            if pickaxe.damage > 0 {
                applied += 1;
                assert_eq!(pickaxe.damage, 1);
            } else {
                ignored += 1;
            }
        }
        let rate = f64::from(applied) / 2000.0;
        assert!((rate - 0.25).abs() < 0.05, "taux appliqué {rate}");
        assert!(applied > 0 && ignored > 0, "jets des deux côtés");

        // `Unbreakable` (`isDamageableItem` l.276-283) : aucune usure.
        let mut unbreakable = ItemMeta::new();
        unbreakable.unbreakable = true;
        pickaxe.damage = 0;
        assert!(!pickaxe.hurt_with(2031, Some(&unbreakable), &mut rng));
        assert_eq!(pickaxe.damage, 0);

        // Sans tag : usure pleine, casse à `maxDamage` (1561 = `Tier.getUses`).
        let mut sword = ItemStack::new_item(item("diamond_sword"), 1);
        assert!(!sword.hurt_with(1560, None, &mut rng), "1560 points : intact");
        assert!(sword.hurt_with(1, None, &mut rng), "casse à 1561");
        assert_eq!(sword.damage, 1561);

        // Règle armure (`ArmorItem`, même en slot de main) : ~70 % au niveau III.
        let mut helmet = ItemStack::new_item(item("diamond_helmet"), 1);
        let mut armor_meta = ItemMeta::new();
        assert!(armor_meta.add("unbreaking", 3));
        let mut applied = 0u32;
        for _ in 0..2000 {
            helmet.damage = 0;
            let _ = helmet.hurt_with(1, Some(&armor_meta), &mut rng);
            applied += helmet.damage as u32;
        }
        let rate = f64::from(applied) / 2000.0;
        assert!((rate - 0.7).abs() < 0.05, "armure III : {rate}");

        // Une élytre n'est pas une `ArmorItem` : règle outil (~25 % au niveau III).
        let mut elytra = ItemStack::new_item(item("elytra"), 1);
        let mut applied = 0u32;
        for _ in 0..2000 {
            elytra.damage = 0;
            let _ = elytra.hurt_with(1, Some(&armor_meta), &mut rng);
            applied += elytra.damage as u32;
        }
        let rate = f64::from(applied) / 2000.0;
        assert!((rate - 0.25).abs() < 0.05, "élytre III : {rate}");
    }

    /// `Inventory.hurtArmor` (l.498) : seuls les `ArmorItem` des slots
    /// d'armure s'usent — l'élytre (torse) et les têtes (citrouille sculptée)
    /// sont ignorées.
    #[test]
    fn hurt_armor_ne_use_que_les_armor_item() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        inv.slots[Inventory::armor_slot(2)] = ItemStack::new_item(item("elytra"), 1);
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("diamond_helmet"), 1);
        inv.hurt_armor(10.0);
        assert_eq!(
            inv.slots[Inventory::armor_slot(2)].damage,
            0,
            "l'élytre n'est pas une ArmorItem"
        );
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2, "max(1, 10/4)");
        // `Unbreakable` : `hurtAndBreak` est sans effet. Le NBT recopie son
        // champ `Damage` sur la pile (`set_meta` ↔ `setDamageValue`), donc le
        // meta porte les 2 points déjà accumulés.
        let mut meta = ItemMeta::new();
        meta.unbreakable = true;
        meta.damage = 2;
        inv.set_meta(Inventory::armor_slot(3), Some(meta));
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2);
        inv.hurt_armor(10.0);
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2, "Unbreakable");
    }

    /// `SwordItem.getDestroySpeed` : `SWORD_EFFICIENT` local 1,5 (feuilles,
    /// cultures, liste explicite), toile d'araignée 15,0, sinon 1,0.
    #[test]
    fn epee_sword_efficient_et_toile() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let none = ActiveEffects::default();
        let mut inv = Inventory::new();
        inv.slots[0] = ItemStack::new_item(item("diamond_sword"), 1);
        inv.select_slot(0);
        let block = |n: &str| crate::minecraft_data::id_by_name(n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!(inv.held_destroy_speed(block("oak_leaves"), false, true, &none), 1.5);
        assert_eq!(inv.held_destroy_speed(block("melon"), false, true, &none), 1.5);
        assert_eq!(inv.held_destroy_speed(block("wheat"), false, true, &none), 1.5);
        assert_eq!(inv.held_destroy_speed(block("torchflower"), false, true, &none), 1.5);
        assert_eq!(inv.held_destroy_speed(block("chorus_flower"), false, true, &none), 1.5);
        assert_eq!(inv.held_destroy_speed(block("cobweb"), false, true, &none), 15.0);
        assert_eq!(inv.held_destroy_speed(block("stone"), false, true, &none), 1.0);
        // Efficacité : bonus seulement si vitesse de base > 1,0.
        let mut meta = ItemMeta::new();
        assert!(meta.add("efficiency", 1));
        inv.set_meta(0, Some(meta));
        assert_eq!(inv.held_destroy_speed(block("oak_leaves"), false, true, &none), 3.5);
        assert_eq!(inv.held_destroy_speed(block("stone"), false, true, &none), 1.0);
    }

    /// `Inventory.hurtArmor` avec `IS_FIRE` : les pièces netherite
    /// (`Item.isFireResistant`) ne s'usent pas au feu, les autres si.
    #[test]
    fn hurt_armor_feu_et_netherite() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        inv.slots[Inventory::armor_slot(2)] = ItemStack::new_item(item("diamond_chestplate"), 1);
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("netherite_helmet"), 1);
        inv.hurt_armor_typed(10.0, true);
        assert_eq!(inv.slots[Inventory::armor_slot(2)].damage, 2, "diamant usé au feu");
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 0, "netherite ignifugée");
        // Hors feu : la netherite s'use comme les autres.
        inv.hurt_armor_typed(10.0, false);
        assert_eq!(inv.slots[Inventory::armor_slot(2)].damage, 4);
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2);
        // Variante Solidité : même filtre feu.
        let mut rng = 0x1234_5678u32;
        inv.hurt_armor_unbreaking_typed(10.0, true, &mut rng);
        assert_eq!(inv.slots[Inventory::armor_slot(2)].damage, 6);
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2);
    }

    /// `Player.hurtHelmet` (`HELMET_SLOT_ONLY`) : seul le casque (slot 39)
    /// s'use, avec le même filtre `IS_FIRE`/netherite et `max(1, brut/4)`.
    #[test]
    fn hurt_helmet_slot_unique_et_feu() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        let mut rng = 0xCAFE_BABEu32;
        inv.slots[Inventory::armor_slot(0)] = ItemStack::new_item(item("diamond_boots"), 1);
        inv.slots[Inventory::armor_slot(2)] = ItemStack::new_item(item("diamond_chestplate"), 1);
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("diamond_helmet"), 1);
        assert!(inv.hurt_helmet(10.0, false, &mut rng));
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2);
        assert_eq!(inv.slots[Inventory::armor_slot(2)].damage, 0);
        assert_eq!(inv.slots[Inventory::armor_slot(0)].damage, 0);
        // Feu : casque netherite épargné, casque diamant usé.
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("netherite_helmet"), 1);
        assert!(!inv.hurt_helmet(10.0, true, &mut rng));
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 0);
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("diamond_helmet"), 1);
        assert!(inv.hurt_helmet(10.0, true, &mut rng));
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 2);
        // Slot tête non-ArmorItem (citrouille) : rien.
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("carved_pumpkin"), 1);
        assert!(!inv.hurt_helmet(10.0, false, &mut rng));
        assert_eq!(inv.slots[Inventory::armor_slot(3)].damage, 0);
    }

    /// Armure netherite : 0,1 de résistance au recul par pièce (somme bornée
    /// à 1) ; `armor_max_enchant_level` prend le maximum des pièces (comme
    /// `EnchantmentHelper.getEnchantmentLevel` sur `LivingEntity`).
    #[test]
    fn resistance_recul_netherite_et_max_enchantement() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        assert_eq!(inv.armor_knockback_resistance(), 0.0);
        inv.slots[Inventory::armor_slot(0)] = ItemStack::new_item(item("diamond_boots"), 1);
        assert_eq!(inv.armor_knockback_resistance(), 0.0);
        inv.slots[Inventory::armor_slot(2)] =
            ItemStack::new_item(item("netherite_chestplate"), 1);
        assert!((inv.armor_knockback_resistance() - 0.1).abs() < 1e-6);
        inv.slots[Inventory::armor_slot(0)] = ItemStack::new_item(item("netherite_boots"), 1);
        inv.slots[Inventory::armor_slot(1)] = ItemStack::new_item(item("netherite_leggings"), 1);
        inv.slots[Inventory::armor_slot(3)] = ItemStack::new_item(item("netherite_helmet"), 1);
        assert!((inv.armor_knockback_resistance() - 0.4).abs() < 1e-6);

        let mut low = ItemMeta::new();
        assert!(low.add("blast_protection", 2));
        inv.set_meta(Inventory::armor_slot(3), Some(low));
        let mut high = ItemMeta::new();
        assert!(high.add("blast_protection", 4));
        inv.set_meta(Inventory::armor_slot(2), Some(high));
        assert_eq!(inv.armor_max_enchant_level("blast_protection"), 4);
        assert_eq!(inv.armor_enchant_level(2, "blast_protection"), 4);
        assert_eq!(inv.armor_enchant_level(3, "blast_protection"), 2);
        assert_eq!(inv.armor_max_enchant_level("protection"), 0);
    }

    #[test]
    fn mending_consomme_de_l_xp_et_repare_deux_points_par_xp() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        inv.slots[0] = ItemStack::new_item(item("diamond_pickaxe"), 1);
        let mut meta = ItemMeta::new();
        assert!(meta.add("mending", 1));
        meta.damage = 10;
        inv.set_meta(0, Some(meta));
        assert_eq!(inv.slots[0].damage, 10);
        let mut rng = 1u32;

        // 3 XP d'orbe → 6 durabilité (2/XP), reliquat 3 − 3 = 0.
        assert_eq!(inv.repair_mending_items(3, &mut rng), 0);
        assert_eq!(inv.slots[0].damage, 4);
        // 1 XP d'orbe : répare min(2, 4) = 2, coût 1 → 0 restant.
        assert_eq!(inv.repair_mending_items(1, &mut rng), 0);
        assert_eq!(inv.slots[0].damage, 2);
        // 5 XP pour 2 dégâts : répare 2 (coût 1), reliquat 5 − 1 = 4 crédité.
        assert_eq!(inv.repair_mending_items(5, &mut rng), 4);
        assert_eq!(inv.slots[0].damage, 0);
        // Item sans Mending : toute l'XP est rendue.
        inv.set_meta(0, None);
        assert_eq!(inv.repair_mending_items(10, &mut rng), 10);
    }

    /// Sélection aléatoire parmi les emplacements (main/secondaire/armure) et
    /// quirk Vanilla : la durabilité réparée est bornée par `value × 2` de
    /// l'orbe (pas par le reliquat) ; un item à 1 dégât coûte 0 XP
    /// (`1 / 2 = 0`).
    #[test]
    fn mending_choisit_au_hasard_et_suit_le_quirk_du_java() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut inv = Inventory::new();
        for slot in [0usize, Inventory::armor_slot(3)] {
            inv.slots[slot] = ItemStack::new_item(item("diamond_helmet"), 1);
            let mut meta = ItemMeta::new();
            assert!(meta.add("mending", 1));
            meta.damage = 20;
            inv.set_meta(slot, Some(meta));
        }
        let mut rng = 0x1234_5678u32;
        let mut repaired = [0i32; 2];
        for _ in 0..20 {
            inv.slots[0].damage = 20;
            inv.slots[Inventory::armor_slot(3)].damage = 20;
            let mut m0 = ItemMeta::new();
            assert!(m0.add("mending", 1));
            m0.damage = 20;
            inv.set_meta(0, Some(m0));
            let mut m3 = ItemMeta::new();
            assert!(m3.add("mending", 1));
            m3.damage = 20;
            inv.set_meta(Inventory::armor_slot(3), Some(m3));
            inv.repair_mending_items(2, &mut rng);
            if inv.slots[0].damage < 20 {
                repaired[0] += 1;
            }
            if inv.slots[Inventory::armor_slot(3)].damage < 20 {
                repaired[1] += 1;
            }
        }
        assert!(repaired[0] > 0 && repaired[1] > 0, "les deux emplacements sont tirés : {repaired:?}");

        // Reliquat : value=10, deux items endommagés de 20 et 1.
        // 1er tirage (déterministe avec rng=0) répare le premier ; le quirk
        // `min(value×2, damage)` et le coût `repair/2` sont vérifiés séparément.
        let mut inv2 = Inventory::new();
        inv2.slots[0] = ItemStack::new_item(item("diamond_pickaxe"), 1);
        let mut meta = ItemMeta::new();
        assert!(meta.add("mending", 1));
        meta.damage = 20;
        inv2.set_meta(0, Some(meta));
        let mut r2 = 0u32;
        assert_eq!(inv2.repair_mending_items(10, &mut r2), 0);
        assert_eq!(inv2.slots[0].damage, 0, "value×2 = 20");
    }
}
