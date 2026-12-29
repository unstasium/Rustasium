// trades.rs - Métiers de villageois et échanges (fondations pures)
//
// Ce module est volontairement **sans dépendance UI ni IA** : il ne fait que
// décrire les professions, les offres d'échange et la progression de niveau.
// L'intégration (écran de commerce, POI, comportement des entités) se fait
// ailleurs, en consommant [`trades_for`] / [`VillagerData`].
//
// ## Table d'échanges (Vanilla 1.20.1)
//
// Les tables sont la copie fidèle de
// `net/minecraft/world/entity/npc/VillagerTrades.java` (1.20.1) :
//   - `TRADES` par profession et niveau 1..5, avec **tous** les
//     `ItemListing` (y compris les variantes conditionnelles) ;
//   - `WANDERING_TRADER_TRADES` niveaux 1 et 2 ;
//   - les paramètres `maxUses`, `villagerXp` et `priceMultiplier` proviennent
//     de chaque constructeur Java (4ᵉ/5ᵉ/6ᵉ argument, `0.05F` ou `0.2F`) ;
//   - `addOffersFromItemListings` : **2 offres tirées sans remise** dans la
//     liste du niveau (toutes si la liste en contient moins de 2). Le
//     villageois accumule ainsi 2 offres par niveau (10 au niveau 5) ;
//   - le marchand errant tire 5 offres du niveau 1 puis 1 offre du niveau 2.
//
// Les choix sont déterministes pour une graine donnée (`seed`), au moyen d'un
// `splitmix64` local : la suite consommée suit l'ordre des niveaux, donc les
// offres des niveaux inférieurs restent stables quand le villageois monte.
//
// ## Métadonnées NBT des piles de troc
//
// `TradeOffer::sell_tag` ([`TradeSellTag`]) porte les métadonnées que
// `ItemListing.getOffer` pose sur la pile vendue :
//   - `SuspiciousStewForEmerald` → `SuspiciousStewItem.saveMobEffect` :
//     `Effects: [{EffectId: int, EffectDuration: int}]` (1.20.1) ; les six
//     listings du fermier niveau 4 diffèrent par leur effet/durée
//     (night_vision 100, jump_boost 160, weakness 140, blindness 120,
//     poison 280, saturation 7) ;
//   - `DyedArmorForEmeralds` → `DyeableLeatherItem.dyeArmor` : pour les quatre
//     pièces `DyeableArmorItem` (casque, plastron, jambières, bottes en cuir),
//     une à trois teintures tirées (`nextInt(16)`, `nextFloat() > 0.7`,
//     `nextFloat() > 0.8`) donnent `display.color` ; `leather_horse_armor`
//     (`DyeableHorseArmorItem`, pas `DyeableArmorItem`) n'est pas teint et ne
//     consomme aucun tirage ;
//   - `EnchantedItemForEmeralds` → `EnchantmentHelper.enchantItem(rng, stack,
//     i, false)` : enchantements réels du registre (`minecraft_data::enchant`,
//     découvrables non trésor applicables à l'item, `minCost`/`maxCost`,
//     tirage pondéré par la rareté, compatibilités) posés dans
//     `Enchantments` ; prix `min(base + i, 64)` avec `i = 5 + nextInt(15)` ;
//   - `EnchantBookForEmeralds` → un enchantement **tradeable** réel, niveau
//     `1..=max`, prix `2 + nextInt(5 + 10*i) + 3*i` (×2 trésor) borné à 64,
//     posé dans `StoredEnchantments` (`EnchantedBookItem.createForEnchantment`) ;
//   - `TippedArrowForItemsAndEmeralds` → potion tirée parmi les potions
//     brassables à effets (`PotionBrewing.isBrewablePotion` +
//     `!getEffects().isEmpty()`) et `Potion: "minecraft:<nom>"` posé sur la
//     flèche (`PotionUtils.setPotion`) ;
//   - `TreasureMapForEmeralds` → `MapItem.create` + `addTargetDecoration` +
//     `setHoverName` : destination/décoration (`monument`/`mansion`) portées
//     par [`TreasureMapKind`] et [`TradeSellTag::TreasureMap`] ; une fois une
//     cible connue (`TradeOffer::with_treasure_target`), `sell_tag_nbt()` et
//     `merchant_offer_to_nbt` écrivent `map`, `Decorations` et
//     `display.{Name,MapColor}` via [`treasure_map_tag`] ; le côté
//     `MapItemSavedData` relit ces `Decorations` via [`apply_map_decorations`]
//     (`tickCarriedBy`, l.193-211). La cible est résolue au moment de
//     l'échange par `world::map::create_treasure_map` (`app::containers`).
//
// `ItemMeta` ne modélise qu'une liste `Enchantments` : pour un livre enchanté,
// `sell_meta()` expose les enchantements pour l'affichage/l'inventaire, mais
// `sell_tag_nbt()` écrit fidèlement `StoredEnchantments` ; un livre importé
// depuis Java est relu depuis `StoredEnchantments`.
//
// `merchant_offer_to_nbt` écrit ces tags dans `sell.tag` ; les compounds
// importés restent conservés bruts (`MerchantOfferEntry.raw` / `offer_raw`) et
// `merchant_offer_from_nbt` relit les métadonnées connues (ragoût, teinture,
// enchantements, potion, carte) dans `sell_tag`.
//
// ## Écarts restants
//
//   - `EnchantedItemForEmeralds` : la liste d'enchantements est stockée dans un
//     tableau `Copy` de 8 entrées (Vanilla en produit au plus 4 pour ces
//     offres ; au-delà, troncature documentée) ;
//   - `TippedArrowForItemsAndEmeralds` : l'ordre de `Registry.stream()` Java
//     n'est pas déterministe ; le tirage suit l'ordre canonique de
//     `Potions.java` (`TIPPED_ARROW_POTIONS`), même ensemble de potions ;
//   - `TreasureMapForEmeralds` : si aucune structure n'existe autour de
//     l'origine, l'offre reste une carte sans cible (Vanilla n'émettrait pas
//     l'offre) ; `renderBiomePreviewMap` est porté avec le tag
//     `water_on_map_outlines` réel ;
//   - `ItemStack` n'a pas de champ `tag` : les tags bruts hors métadonnées
//     connues (clés inconnues, enchantements/potions hors registre) d'une offre
//     importée restent portés par `MerchantOfferEntry.raw`/`offer_raw` et
//     réécrits tels quels, pas inspectables depuis `TradeOffer` seul.
//
// Vérification 1.20.1 : les nombres de listings des 13 métiers × 5 niveaux
// sont identiques à `VillagerTrades.java` (test
// `vanilla_1_20_1_listing_counts_per_level`) ; `maxUses`, `xp`,
// `priceMultiplier` (0.05/0.2), `rewardExp`, `specialPrice` et `demand` sont
// portés par `TradeOffer` (`cost_a_count` = `getCostA`, `update_demand`,
// `add_special_price`, `reset_special_price`).
//
// Les item ids sont résolus via le registre `minecraft_data` (items.json).
// `trades_for` suppose donc que `minecraft_data::init()` a été appelé. Si un
// nom est introuvable, la pile est vide (`ItemStack::EMPTY`) plutôt que de
// faire paniquer le jeu ; l'offre est alors ignorée.

use crate::inventory::ItemStack;
use crate::minecraft_data::{all_enchantments, can_enchant, ItemMeta, StewEffect};
use crate::world::map::MapDecorationType;
use mc_anvil::nbt::Tag;

/// Niveau maximal d'un villageois (`VillagerData.MAX_VILLAGER_LEVEL`).
pub const MAX_LEVEL: u8 = 5;

/// Métier de villageois (`VillagerProfession`). `None` correspond à
/// `VillagerProfession.NONE` (villageois sans métier, qui peut en acquérir un
/// via un bloc de travail) ; `Nitwit` ne travaille pas et n'a aucun échange.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Profession {
    None,
    Armorer,
    Butcher,
    Cartographer,
    Cleric,
    Farmer,
    Fisherman,
    Fletcher,
    Leatherworker,
    Librarian,
    Mason,
    Nitwit,
    Shepherd,
    Toolsmith,
    Weaponsmith,
}

impl Profession {
    /// Toutes les professions, dans l'ordre de l'énumération.
    pub const ALL: [Profession; 15] = [
        Profession::None,
        Profession::Armorer,
        Profession::Butcher,
        Profession::Cartographer,
        Profession::Cleric,
        Profession::Farmer,
        Profession::Fisherman,
        Profession::Fletcher,
        Profession::Leatherworker,
        Profession::Librarian,
        Profession::Mason,
        Profession::Nitwit,
        Profession::Shepherd,
        Profession::Toolsmith,
        Profession::Weaponsmith,
    ];

    /// Identifiant Vanilla (`minecraft:farmer` → `"farmer"`).
    pub fn id(self) -> &'static str {
        match self {
            Profession::None => "none",
            Profession::Armorer => "armorer",
            Profession::Butcher => "butcher",
            Profession::Cartographer => "cartographer",
            Profession::Cleric => "cleric",
            Profession::Farmer => "farmer",
            Profession::Fisherman => "fisherman",
            Profession::Fletcher => "fletcher",
            Profession::Leatherworker => "leatherworker",
            Profession::Librarian => "librarian",
            Profession::Mason => "mason",
            Profession::Nitwit => "nitwit",
            Profession::Shepherd => "shepherd",
            Profession::Toolsmith => "toolsmith",
            Profession::Weaponsmith => "weaponsmith",
        }
    }

    /// Inverse de [`Profession::id`].
    pub fn from_id(id: &str) -> Option<Self> {
        Profession::ALL.into_iter().find(|p| p.id() == id)
    }

    /// `true` pour les professions qui peuvent avoir des échanges.
    pub fn has_trades(self) -> bool {
        !matches!(self, Profession::None | Profession::Nitwit)
    }
}

/// Destination d'une carte au trésor de cartographe
/// (`VillagerTrades.TreasureMapForEmeralds`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreasureMapKind {
    /// `StructureTags.ON_OCEAN_EXPLORER_MAPS`, `filled_map.monument`,
    /// `MapDecoration.Type.MONUMENT`.
    OceanExplorer,
    /// `StructureTags.ON_WOODLAND_EXPLORER_MAPS`, `filled_map.mansion`,
    /// `MapDecoration.Type.MANSION`.
    WoodlandExplorer,
}

impl TreasureMapKind {
    /// `TagKey<Structure>` de destination (`StructureTags`).
    pub fn destination_tag(self) -> &'static str {
        match self {
            Self::OceanExplorer => "minecraft:on_ocean_explorer_maps",
            Self::WoodlandExplorer => "minecraft:on_woodland_explorer_maps",
        }
    }

    /// Clé de traduction du nom de carte (`displayName` du listing).
    pub fn display_name(self) -> &'static str {
        match self {
            Self::OceanExplorer => "filled_map.monument",
            Self::WoodlandExplorer => "filled_map.mansion",
        }
    }

    /// `MapDecoration.Type` cible (`MONUMENT` / `MANSION`).
    pub fn decoration(self) -> MapDecorationType {
        match self {
            Self::OceanExplorer => MapDecorationType::Monument,
            Self::WoodlandExplorer => MapDecorationType::Mansion,
        }
    }

    /// `MapDecoration.Type.hasMapColor` / `getMapColor` (3830373 / 5393476).
    pub fn map_color(self) -> Option<i32> {
        self.decoration().map_color()
    }
}

/// Nombre maximal d'enchantements portés par une offre `EnchantedItemForEmeralds`
/// (borne du stockage `Copy` ; Vanilla en produit au plus 4 en pratique).
pub const MAX_TRADE_ENCHANTMENTS: usize = 8;

/// Un enchantement d'une offre de villageois, stocké par index du registre
/// [`crate::minecraft_data::all_enchantments`] pour rester `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TradeEnchantment {
    /// Index dans le registre d'enchantements (ordre de `all_enchantments`).
    pub index: u8,
    /// Niveau appliqué (`EnchantmentInstance.level`).
    pub level: u8,
}

impl TradeEnchantment {
    /// Construit l'entrée depuis un identifiant (`sharpness` ou
    /// `minecraft:sharpness`) et un niveau ; `None` si inconnu ou niveau nul.
    pub fn from_id(id: &str, level: i32) -> Option<Self> {
        if !(1..=u8::MAX as i32).contains(&level) {
            return None;
        }
        let short = id.strip_prefix("minecraft:").unwrap_or(id);
        let index = all_enchantments().iter().position(|e| e.name == short)?;
        Some(Self {
            index: u8::try_from(index).ok()?,
            level: level as u8,
        })
    }

    /// Identifiant court de l'enchantement (`sharpness`).
    pub fn id(self) -> Option<&'static str> {
        all_enchantments()
            .get(usize::from(self.index))
            .map(|e| e.name.as_str())
    }

    /// Niveau de l'enchantement.
    pub fn level(self) -> i32 {
        i32::from(self.level)
    }

    /// Convertit en `EnchantmentInstance` pour `ItemMeta`.
    pub fn to_instance(self) -> Option<crate::minecraft_data::EnchantmentInstance> {
        Some(crate::minecraft_data::EnchantmentInstance::new(
            self.id()?,
            self.level(),
        ))
    }
}

/// Potions Vanilla du registre (`Potions.java`), noms courts.
pub const VANILLA_POTIONS: [&str; 43] = [
    "empty",
    "water",
    "mundane",
    "thick",
    "awkward",
    "night_vision",
    "long_night_vision",
    "invisibility",
    "long_invisibility",
    "leaping",
    "long_leaping",
    "strong_leaping",
    "fire_resistance",
    "long_fire_resistance",
    "swiftness",
    "long_swiftness",
    "strong_swiftness",
    "slowness",
    "long_slowness",
    "strong_slowness",
    "turtle_master",
    "long_turtle_master",
    "strong_turtle_master",
    "water_breathing",
    "long_water_breathing",
    "healing",
    "strong_healing",
    "harming",
    "strong_harming",
    "poison",
    "long_poison",
    "strong_poison",
    "regeneration",
    "long_regeneration",
    "strong_regeneration",
    "strength",
    "long_strength",
    "strong_strength",
    "weakness",
    "long_weakness",
    "luck",
    "slow_falling",
    "long_slow_falling",
];

/// Potions éligibles à `TippedArrowForItemsAndEmeralds` :
/// `!getEffects().isEmpty() && PotionBrewing.isBrewablePotion(potion)`
/// (cibles de `POTION_MIXES` avec effets ; `luck` n'a aucun mix, les potions
/// de base n'ont pas d'effet). Ordre du registre `Potions.java` (l'ordre de
/// `Registry.stream()` Java n'est pas déterminé par le codec).
pub const TIPPED_ARROW_POTIONS: [&str; 37] = [
    "night_vision",
    "long_night_vision",
    "invisibility",
    "long_invisibility",
    "leaping",
    "long_leaping",
    "strong_leaping",
    "fire_resistance",
    "long_fire_resistance",
    "swiftness",
    "long_swiftness",
    "strong_swiftness",
    "slowness",
    "long_slowness",
    "strong_slowness",
    "turtle_master",
    "long_turtle_master",
    "strong_turtle_master",
    "water_breathing",
    "long_water_breathing",
    "healing",
    "strong_healing",
    "harming",
    "strong_harming",
    "poison",
    "long_poison",
    "strong_poison",
    "regeneration",
    "long_regeneration",
    "strong_regeneration",
    "strength",
    "long_strength",
    "strong_strength",
    "weakness",
    "long_weakness",
    "slow_falling",
    "long_slow_falling",
];

/// Résout un nom de potion Vanilla vers sa chaîne statique (`minecraft:`
/// ignoré).
pub fn vanilla_potion_name(name: &str) -> Option<&'static str> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    VANILLA_POTIONS.iter().copied().find(|p| *p == short)
}

/// Métadonnées NBT générées par `VillagerTrades.ItemListing.getOffer` sur la
/// pile vendue (`TradeOffer::sell_tag`). Le variant est `Copy` pour préserver
/// `TradeOffer: Copy` ; les méthodes le convertissent en NBT/`ItemMeta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TradeSellTag {
    /// Pile sans tag généré.
    #[default]
    None,
    /// `SuspiciousStewItem.saveMobEffect` : `Effects` = un compound
    /// `{EffectId: int, EffectDuration: int}`.
    SuspiciousStew {
        /// `MobEffect.getId` (`MobEffects.java`, 1..33).
        effect_id: i32,
        /// `EffectDuration` en ticks.
        duration: i32,
    },
    /// `DyeableLeatherItem.dyeArmor` : `display.color` (RGB 24 bits).
    DyedArmor {
        color: i32,
    },
    /// `EnchantedItemForEmeralds` : `EnchantmentHelper.enchantItem` pose les
    /// enchantements dans `Enchantments` sur l'item vendu.
    Enchantments {
        entries: [TradeEnchantment; MAX_TRADE_ENCHANTMENTS],
        len: u8,
    },
    /// `EnchantBookForEmeralds` :
    /// `EnchantedBookItem.createForEnchantment` pose un unique enchantement
    /// dans `StoredEnchantments`.
    EnchantedBook {
        enchantment: TradeEnchantment,
    },
    /// `TippedArrowForItemsAndEmeralds` : `PotionUtils.setPotion(..., potion)`
    /// pose `Potion: "minecraft:<nom>"` sur la flèche vendue.
    TippedArrow {
        potion: &'static str,
    },
    /// `TreasureMapForEmeralds` : destination/décoration, et `map_id` +
    /// position cible une fois `with_treasure_target` appelé (la recherche de
    /// structure n'existe pas dans ce module pur).
    TreasureMap {
        kind: TreasureMapKind,
        map_id: Option<i32>,
        target_x: Option<i32>,
        target_z: Option<i32>,
    },
}

/// Compound `{id: "minecraft:<nom>", lvl: short}` d'un enchantement
/// (`EnchantmentHelper.storeEnchantment`, 1.20.1).
fn enchantment_compound(id: &str, level: i32) -> Tag {
    let full = if id.starts_with("minecraft:") {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    };
    Tag::Compound(vec![
        ("id".to_string(), Tag::String(full)),
        (
            "lvl".to_string(),
            Tag::Short(level.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
        ),
    ])
}

/// `MapItemSavedData.addTargetDecoration(ItemStack, BlockPos, "+", Type)` :
/// ajoute `{type: byte, id: "+", x: double, z: double, rot: 180.0}` à
/// `Decorations` dans le compound `tag` de la pile, et si la décoration a une
/// `MapColor` (`MANSION`/`MONUMENT`) écrit `display.MapColor`.
pub fn add_target_decoration(
    item_tag: &mut Tag,
    decoration: MapDecorationType,
    target_x: i32,
    target_z: i32,
) {
    if !matches!(item_tag, Tag::Compound(_)) {
        *item_tag = Tag::Compound(Vec::new());
    }
    let mut entries = match item_tag.get("Decorations") {
        Some(Tag::List { items, .. }) => items.clone(),
        _ => Vec::new(),
    };
    entries.push(Tag::Compound(vec![
        ("type".to_string(), Tag::Byte(decoration.icon() as i8)),
        ("id".to_string(), Tag::String("+".to_string())),
        ("x".to_string(), Tag::Double(f64::from(target_x))),
        ("z".to_string(), Tag::Double(f64::from(target_z))),
        ("rot".to_string(), Tag::Double(180.0)),
    ]));
    item_tag.set(
        "Decorations",
        Tag::List {
            elem_type: 10,
            items: entries,
        },
    );
    if let Some(color) = decoration.map_color() {
        let mut display = match item_tag.get("display") {
            Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
            _ => Tag::Compound(Vec::new()),
        };
        display.set("MapColor", Tag::Int(color));
        item_tag.set("display", display);
    }
}

/// Compound `tag` d'une pile `filled_map` de `TreasureMapForEmeralds` :
/// `MapItem.create(level, x, z, 2, true, true)` pose `map: int`, puis
/// `addTargetDecoration(itemstack, blockpos, "+", destinationType)` ajoute
/// `Decorations`/`display.MapColor`, et `setHoverName(translatable(displayName))`
/// pose `display.Name` (`{"translate":"filled_map.monument"}`…).
pub fn treasure_map_tag(
    kind: TreasureMapKind,
    map_id: i32,
    target_x: i32,
    target_z: i32,
) -> Tag {
    let mut tag = Tag::Compound(Vec::new());
    tag.set("map", Tag::Int(map_id));
    add_target_decoration(&mut tag, kind.decoration(), target_x, target_z);
    let mut display = match tag.get("display") {
        Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
        _ => Tag::Compound(Vec::new()),
    };
    let name = serde_json::json!({ "translate": kind.display_name() }).to_string();
    display.set("Name", Tag::String(name));
    tag.set("display", display);
    tag
}

/// `MapItemSavedData.tickCarriedBy` (l.193-211) : applique les `Decorations`
/// du tag d'une carte au `MapItemSavedData` du registre, uniquement pour les
/// ids encore absents (`!this.decorations.containsKey(id)`). Chaque entrée
/// porte `type` (icône `MapDecoration.Type.byIcon`), `id`, `x`, `z`, `rot`.
pub fn apply_map_decorations(
    data: &mut crate::world::map::MapItemSavedData,
    item_tag: &Tag,
) {
    let Some(decorations) = item_tag.get("Decorations").and_then(Tag::as_list) else {
        return;
    };
    for decoration in decorations {
        let Some(c) = decoration.as_compound() else {
            continue;
        };
        let field = |name: &str| c.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        let id = field("id").and_then(Tag::as_str).unwrap_or("");
        if data.decorations.contains_key(id) {
            continue;
        }
        let icon = match field("type") {
            Some(Tag::Byte(v)) => *v,
            _ => 0,
        };
        let kind = MapDecorationType::by_icon(icon);
        let number = |name: &str| -> Option<f64> {
            match field(name)? {
                Tag::Byte(v) => Some(f64::from(*v)),
                Tag::Short(v) => Some(f64::from(*v)),
                Tag::Int(v) => Some(f64::from(*v)),
                Tag::Long(v) => Some(*v as f64),
                Tag::Float(v) => Some(f64::from(*v)),
                Tag::Double(v) => Some(*v),
                _ => None,
            }
        };
        // `CompoundTag.getDouble` retourne 0.0 si absent ou non numérique.
        let x = number("x").unwrap_or(0.0);
        let z = number("z").unwrap_or(0.0);
        let rot = number("rot").unwrap_or(0.0);
        data.add_decoration(kind, id, x, z, rot);
    }
}

/// Une offre d'échange d'un villageois.
///
/// Reproduit `MerchantOffer` :
///   - `buy` / `buy2` : coûts de base A et B (`baseCostA`, `costB`) ;
///   - `sell` : résultat (`result`) ;
///   - `max_uses`, `xp`, `price_multiplier` : paramètres du listing ;
///   - `special_price` : `specialPriceDiff` (remise de réputation, négative) ;
///   - `demand` : `demand`, recalculée au restock (`updateDemand`) ;
///   - `reward_exp` : `rewardExp` (toujours vrai pour les tables Vanilla) ;
///   - `sell_tag` : métadonnées NBT générées sur la pile vendue (ragoût,
///     teinture, carte au trésor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TradeOffer {
    pub buy: ItemStack,
    pub buy2: Option<ItemStack>,
    pub sell: ItemStack,
    pub max_uses: u32,
    pub xp: u32,
    pub price_multiplier: f32,
    pub special_price: i32,
    pub demand: i32,
    pub reward_exp: bool,
    pub sell_tag: TradeSellTag,
}

impl TradeOffer {
    /// Offre construite depuis ses piles et ses paramètres Vanilla.
    pub fn new(
        buy: ItemStack,
        buy2: Option<ItemStack>,
        sell: ItemStack,
        max_uses: u32,
        xp: u32,
        price_multiplier: f32,
    ) -> Self {
        Self {
            buy,
            buy2,
            sell,
            max_uses,
            xp,
            price_multiplier,
            special_price: 0,
            demand: 0,
            reward_exp: true,
            sell_tag: TradeSellTag::None,
        }
    }

    /// Fixe les enchantements d'une offre (`EnchantedItemForEmeralds`) depuis
    /// des couples `(id, niveau)` du registre ; retourne `false` si un
    /// enchantement est inconnu ou dépasse [`MAX_TRADE_ENCHANTMENTS`].
    pub fn with_enchantments(mut self, list: &[(&str, i32)]) -> Self {
        if list.is_empty() || list.len() > MAX_TRADE_ENCHANTMENTS {
            return self;
        }
        let mut entries = [TradeEnchantment::default(); MAX_TRADE_ENCHANTMENTS];
        for (index, (id, level)) in list.iter().enumerate() {
            let Some(enchantment) = TradeEnchantment::from_id(id, *level) else {
                return self;
            };
            entries[index] = enchantment;
        }
        self.sell_tag = TradeSellTag::Enchantments {
            entries,
            len: list.len() as u8,
        };
        self
    }

    /// Fixe l'unique enchantement d'un livre (`EnchantBookForEmeralds`).
    pub fn with_enchanted_book(mut self, id: &str, level: i32) -> Self {
        if let Some(enchantment) = TradeEnchantment::from_id(id, level) {
            self.sell_tag = TradeSellTag::EnchantedBook { enchantment };
        }
        self
    }

    /// Fixe la potion d'une flèche teintée (`TippedArrowForItemsAndEmeralds`).
    pub fn with_tipped_arrow(mut self, potion: &str) -> Self {
        if let Some(potion) = vanilla_potion_name(potion) {
            self.sell_tag = TradeSellTag::TippedArrow { potion };
        }
        self
    }

    /// `ItemMeta` portée par `sell_tag` pour ce qu'`ItemMeta` modélise
    /// (ragoût : `stew_effects` ; armure teinte : `display_color` ; carte :
    /// `map_id` seul — `Decorations`/nom traduit passent par
    /// [`TradeOffer::sell_tag_nbt`]).
    pub fn sell_meta(&self) -> Option<ItemMeta> {
        match self.sell_tag {
            TradeSellTag::None => None,
            TradeSellTag::SuspiciousStew {
                effect_id,
                duration,
            } => Some(ItemMeta {
                stew_effects: vec![StewEffect {
                    effect_id,
                    duration,
                }],
                ..ItemMeta::default()
            }),
            TradeSellTag::DyedArmor { color } => Some(ItemMeta {
                display_color: Some(color),
                ..ItemMeta::default()
            }),
            TradeSellTag::Enchantments { entries, len } => {
                let enchantments = entries
                    .iter()
                    .take(usize::from(len).min(MAX_TRADE_ENCHANTMENTS))
                    .filter_map(|e| e.to_instance())
                    .collect();
                Some(ItemMeta {
                    enchantments,
                    ..ItemMeta::default()
                })
            }
            TradeSellTag::EnchantedBook { enchantment } => Some(ItemMeta {
                enchantments: enchantment.to_instance().into_iter().collect(),
                ..ItemMeta::default()
            }),
            TradeSellTag::TippedArrow { potion } => Some(ItemMeta {
                potion: Some(potion.to_string()),
                ..ItemMeta::default()
            }),
            TradeSellTag::TreasureMap { kind, map_id, .. } => map_id.map(|id| {
                let mut meta = ItemMeta::with_map_id(id);
                let name = crate::minecraft_data::lang(kind.display_name());
                meta.custom_name = Some(if name.is_empty() {
                    match kind {
                        TreasureMapKind::OceanExplorer => "Ocean Explorer Map".to_string(),
                        TreasureMapKind::WoodlandExplorer => "Woodland Explorer Map".to_string(),
                    }
                } else {
                    name.to_string()
                });
                meta
            }),
        }
    }

    /// Compound `tag` de la pile vendue (celui que `ItemStack.save` écrit sous
    /// `tag`) : `Effects` du ragoût, `display.color` de l'armure teinte, ou
    /// `map`/`Decorations`/`display` de la carte au trésor (si une cible et un
    /// `map_id` ont été fixés). `None` si aucune métadonnée générée.
    pub fn sell_tag_nbt(&self) -> Option<Tag> {
        match self.sell_tag {
            TradeSellTag::None => None,
            TradeSellTag::SuspiciousStew { .. }
            | TradeSellTag::DyedArmor { .. }
            | TradeSellTag::Enchantments { .. }
            | TradeSellTag::TippedArrow { .. } => self.sell_meta().map(|meta| meta.to_nbt()),
            TradeSellTag::EnchantedBook { enchantment } => {
                let id = enchantment.id()?;
                let mut tag = Tag::Compound(Vec::new());
                tag.set(
                    "StoredEnchantments",
                    Tag::List {
                        elem_type: 10,
                        items: vec![enchantment_compound(id, enchantment.level())],
                    },
                );
                Some(tag)
            }
            TradeSellTag::TreasureMap {
                kind,
                map_id: Some(map_id),
                target_x: Some(target_x),
                target_z: Some(target_z),
            } => Some(treasure_map_tag(kind, map_id, target_x, target_z)),
            TradeSellTag::TreasureMap { .. } => None,
        }
    }

    /// Fixe le `map_id` et la position de structure cible d'une carte au
    /// trésor (`MapItem.create` + `findNearestMapStructure` côté monde).
    /// Sans effet sur les autres offres ; retourne `true` si la cible a été
    /// posée.
    pub fn set_treasure_target(&mut self, map_id: i32, target_x: i32, target_z: i32) -> bool {
        if let TradeSellTag::TreasureMap { kind, .. } = self.sell_tag {
            self.sell_tag = TradeSellTag::TreasureMap {
                kind,
                map_id: Some(map_id),
                target_x: Some(target_x),
                target_z: Some(target_z),
            };
            true
        } else {
            false
        }
    }

    /// Variante chaînable de [`TradeOffer::set_treasure_target`].
    pub fn with_treasure_target(
        mut self,
        map_id: i32,
        target_x: i32,
        target_z: i32,
    ) -> Self {
        self.set_treasure_target(map_id, target_x, target_z);
        self
    }

    /// Coût A effectif (`MerchantOffer.getCostA`) :
    /// `clamp(base + floor(base * demand * priceMultiplier) + specialPrice,
    /// 1, maxStackSize)`.
    pub fn cost_a_count(&self) -> u8 {
        if self.buy.is_empty() {
            return 0;
        }
        let base = self.buy.count as i32;
        let demand_term = ((base as f32 * self.demand as f32) * self.price_multiplier)
            .floor()
            .max(0.0) as i32;
        let raw = base + demand_term + self.special_price;
        raw.clamp(1, self.buy.max_stack().max(1) as i32) as u8
    }

    /// Alias historique de [`TradeOffer::cost_a_count`].
    pub fn modified_buy_count(&self) -> u8 {
        self.cost_a_count()
    }

    /// Coût B (`MerchantOffer.getCostB`), jamais modifié par le prix.
    pub fn cost_b(&self) -> Option<ItemStack> {
        self.buy2
    }

    /// `MerchantOffer.updateDemand` avec le compteur d'utilisations externe
    /// (le `uses` vit dans `VillagerState`, pas dans l'offre).
    pub fn update_demand(&mut self, uses: u32) {
        let uses = uses as i32;
        let max = self.max_uses as i32;
        self.demand = self.demand + uses - (max - uses);
    }

    /// `MerchantOffer.addToSpecialPriceDiff`.
    pub fn add_special_price(&mut self, diff: i32) {
        self.special_price += diff;
    }

    /// `MerchantOffer.resetSpecialPriceDiff`.
    pub fn reset_special_price(&mut self) {
        self.special_price = 0;
    }
}

// ─────────────────────────── NBT (`MerchantOffers`) ──────────────────────────
//
// Format 1.20.1 (`MerchantOffer.createTag` / `MerchantOffers.createTag`) :
//
//   Offers: {
//     Recipes: [
//       {
//         buy: {id:"minecraft:emerald", Count:3b, tag:{…}},
//         sell: {id:"minecraft:enchanted_book", Count:1b, tag:{…}},
//         buyB: {…} | {},
//         uses: int, maxUses: int, rewardExp: byte,
//         xp: int, priceMultiplier: float,
//         specialPrice: int, demand: int
//       }, …
//     ]
//   }
//
// Le moteur ne modélise pas les tags d'item ni les champs futurs d'une offre :
// [`parse_merchant_offers`] conserve le compound d'origine par offre et
// [`merchant_offers_to_nbt`] ne réécrit que les champs connus, afin qu'un
// aller-retour conserve `tag`, `Damage` et toute clé inconnue.

/// Valeur entière d'un tag NBT, comme `CompoundTag.getInt` (tout type numérique).
fn nbt_int(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(*v as i32),
        Tag::Short(v) => Some(*v as i32),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

/// `ItemStack.of(CompoundTag)` : identifiant + `Count` + durabilité.
///
/// Le tag complet de la pile n'est pas porté par [`ItemStack`] (pas de champ
/// `tag`) : il reste conservé brut dans l'offre (`offer_raw`) et réécrit tel
/// quel à l'export. Seuls `Damage` (dans `tag` ou à la racine) et `Count` sont
/// remontés dans la pile moteur ; [`item_stack_meta_from_nbt`] expose le
/// `ItemMeta` du compound `tag` et [`item_stack_to_nbt_with_meta`] sait le
/// réécrire.
pub fn item_stack_from_nbt(tag: &Tag) -> ItemStack {
    let Some(entries) = tag.as_compound() else {
        return ItemStack::EMPTY;
    };
    if entries.is_empty() {
        return ItemStack::EMPTY;
    }
    let Some(id) = tag.get("id").and_then(Tag::as_str) else {
        return ItemStack::EMPTY;
    };
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    // `ItemStack.of` lit `Count` en Byte ; absent = 0 (`new ItemStack(item, 0)`).
    let count = tag.get("Count").and_then(nbt_int).unwrap_or(0);
    if count <= 0 {
        return ItemStack::EMPTY;
    }
    let Some(item_id) = crate::minecraft_data::item_id_u16(id) else {
        return ItemStack::EMPTY;
    };
    let mut stack = ItemStack::new_item(item_id, count.min(127) as u8);
    stack.damage = tag
        .get("tag")
        .and_then(|t| t.get("Damage"))
        .and_then(nbt_int)
        .or_else(|| tag.get("Damage").and_then(nbt_int))
        .unwrap_or(0)
        .clamp(0, u16::MAX as i32) as u16;
    stack
}

/// Nom Java (`minecraft:…`) d'une pile moteur, pour `ItemStack.save`.
fn item_java_name(stack: &ItemStack) -> Option<String> {
    let name = crate::minecraft_data::item_name_by_id(stack.id as u32)?;
    Some(if name.starts_with("minecraft:") {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    })
}

/// `ItemStack.save` : réutilise le compound `raw` s'il désigne le même item
/// (tag, enchantements, `Damage`, clés inconnues), et ne réécrit que `id`/
/// `Count`. Une pile vide produit un compound vide, comme Vanilla.
pub fn item_stack_to_nbt(stack: &ItemStack, raw: Option<&Tag>) -> Tag {
    if stack.is_empty() {
        // Item inconnu du registre : la pile moteur est vide mais le compound
        // d'origine (id inconnu, tag) est réémis tel quel pour ne rien perdre.
        return match raw {
            Some(t) if t.as_compound().is_some_and(|e| !e.is_empty()) => t.clone(),
            _ => Tag::Compound(Vec::new()),
        };
    }
    let Some(id) = item_java_name(stack) else {
        return raw
            .filter(|t| t.as_compound().is_some())
            .cloned()
            .unwrap_or_else(|| Tag::Compound(Vec::new()));
    };
    let same_item = raw
        .and_then(|t| t.get("id"))
        .and_then(Tag::as_str)
        .is_some_and(|old| old == id);
    let mut out = match raw {
        Some(t) if same_item && t.as_compound().is_some() => t.clone(),
        _ => Tag::Compound(Vec::new()),
    };
    out.set("id", Tag::String(id));
    out.set("Count", Tag::Byte(stack.count.min(127) as i8));
    // Une pile moteur endommagée sans `Damage` dans le tag d'origine le reçoit
    // (1.20.1 : `ItemStack.save` écrit `Damage` dans le tag).
    let has_damage = out.get("tag").and_then(|t| t.get("Damage")).is_some()
        || out.get("Damage").is_some();
    if stack.damage != 0 && !has_damage {
        let mut item_tag = match out.get("tag") {
            Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
            _ => Tag::Compound(Vec::new()),
        };
        item_tag.set("Damage", Tag::Int(stack.damage as i32));
        out.set("tag", item_tag);
    }
    out
}

/// `ItemMeta` du compound `tag` d'une pile `ItemStack.save` (champ `tag`),
/// `None` si absent ou non-compound.
pub fn item_stack_meta_from_nbt(tag: &Tag) -> Option<ItemMeta> {
    let item_tag = tag.get("tag")?;
    if item_tag.as_compound().is_none() {
        return None;
    }
    Some(ItemMeta::from_nbt(item_tag))
}

/// `ItemStack.save` d'une pile avec métadonnées (`ItemMeta`, prioritaire sur
/// les champs connus du tag brut) et compound brut préservé pour le reste.
/// `meta` vide retire les champs connus devenus vides, comme
/// `ItemMeta::write_to_nbt`.
pub fn item_stack_to_nbt_with_meta(
    stack: &ItemStack,
    meta: Option<&ItemMeta>,
    raw: Option<&Tag>,
) -> Tag {
    let mut out = item_stack_to_nbt(stack, raw);
    if let Some(meta) = meta {
        if stack.is_empty() {
            return out;
        }
        let mut item_tag = match out.get("tag") {
            Some(Tag::Compound(entries)) => Tag::Compound(entries.clone()),
            _ => Tag::Compound(Vec::new()),
        };
        let short = item_java_name(stack)
            .map(|id| id.strip_prefix("minecraft:").unwrap_or(&id).to_string())
            .unwrap_or_default();
        // `AnvilMenu`/livres : un livre enchanté écrit `StoredEnchantments`.
        meta.write_to_nbt_for_item(&mut item_tag, &short);
        if matches!(&item_tag, Tag::Compound(v) if v.is_empty()) {
            out.remove("tag");
        } else {
            out.set("tag", item_tag);
        }
    }
    out
}

/// Relit les métadonnées connues du `tag` d'une pile vendue (`sell` d'une
/// recette `MerchantOffer`) : ragoût (`Effects`), armure en cuir teinte
/// (`display.color`), carte au trésor (`map` + `Decorations` cible +).
fn trade_sell_tag_from_nbt(sell: &Tag) -> TradeSellTag {
    let Some(id) = sell.get("id").and_then(Tag::as_str) else {
        return TradeSellTag::None;
    };
    let short = id.strip_prefix("minecraft:").unwrap_or(id);
    let Some(item_tag) = sell.get("tag").filter(|t| t.as_compound().is_some()) else {
        return TradeSellTag::None;
    };
    match short {
        "suspicious_stew" => {
            let meta = ItemMeta::from_nbt(item_tag);
            if meta.stew_effects.len() == 1 {
                let effect = meta.stew_effects[0].clone();
                TradeSellTag::SuspiciousStew {
                    effect_id: effect.effect_id,
                    duration: effect.duration,
                }
            } else {
                TradeSellTag::None
            }
        }
        "leather_helmet" | "leather_chestplate" | "leather_leggings" | "leather_boots" => {
            match ItemMeta::from_nbt(item_tag).display_color {
                Some(color) => TradeSellTag::DyedArmor { color },
                None => parse_enchantments_sell_tag(item_tag).unwrap_or(TradeSellTag::None),
            }
        }
        "filled_map" => parse_treasure_map_sell_tag(item_tag),
        "enchanted_book" => parse_stored_enchantment_sell_tag(item_tag).unwrap_or(TradeSellTag::None),
        "tipped_arrow" => item_tag
            .get("Potion")
            .and_then(Tag::as_str)
            .and_then(vanilla_potion_name)
            .map(|potion| TradeSellTag::TippedArrow { potion })
            .unwrap_or(TradeSellTag::None),
        _ => parse_enchantments_sell_tag(item_tag).unwrap_or(TradeSellTag::None),
    }
}

/// Relit une liste d'enchantements (`Enchantments` ou `StoredEnchantments`).
fn parse_enchantment_list(list: &Tag) -> Option<Vec<TradeEnchantment>> {
    let items = list.as_list()?;
    let mut out = Vec::new();
    for item in items {
        let c = item.as_compound()?;
        let field = |name: &str| c.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        let id = field("id").and_then(Tag::as_str)?;
        let level = field("lvl")
            .or_else(|| field("level"))
            .and_then(nbt_int)
            .unwrap_or(0);
        let enchantment = TradeEnchantment::from_id(id, level)?;
        out.push(enchantment);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Enchantements d'un item (`Enchantments`), dans la limite du stockage
/// `Copy` de [`TradeSellTag::Enchantments`].
fn parse_enchantments_sell_tag(item_tag: &Tag) -> Option<TradeSellTag> {
    let list = item_tag.get("Enchantments")?;
    let parsed = parse_enchantment_list(list)?;
    let mut entries = [TradeEnchantment::default(); MAX_TRADE_ENCHANTMENTS];
    let mut len = 0usize;
    for enchantment in parsed.into_iter().take(MAX_TRADE_ENCHANTMENTS) {
        entries[len] = enchantment;
        len += 1;
    }
    Some(TradeSellTag::Enchantments {
        entries,
        len: len as u8,
    })
}

/// Unique `StoredEnchantments` d'un livre enchanté.
fn parse_stored_enchantment_sell_tag(item_tag: &Tag) -> Option<TradeSellTag> {
    let list = item_tag
        .get("StoredEnchantments")
        .or_else(|| item_tag.get("Enchantments"))?;
    let parsed = parse_enchantment_list(list)?;
    if parsed.len() != 1 {
        return None;
    }
    Some(TradeSellTag::EnchantedBook {
        enchantment: parsed[0],
    })
}

/// Relit `map`, `Decorations` (`id: "+"`) et la cible de la carte au trésor.
fn parse_treasure_map_sell_tag(item_tag: &Tag) -> TradeSellTag {
    let Some(map_id) = item_tag.get("map").and_then(nbt_int) else {
        return TradeSellTag::None;
    };
    let Some(decorations) = item_tag.get("Decorations").and_then(Tag::as_list) else {
        return TradeSellTag::None;
    };
    let Some(entry) = decorations.iter().find_map(|decoration| {
        let c = decoration.as_compound()?;
        let id = c
            .iter()
            .find(|(k, _)| k == "id")
            .and_then(|(_, v)| v.as_str())?;
        (id == "+").then_some(c)
    }) else {
        return TradeSellTag::None;
    };
    let icon = entry
        .iter()
        .find(|(k, _)| k == "type")
        .and_then(|(_, v)| nbt_int(v))
        .unwrap_or(0) as i8;
    let kind = match MapDecorationType::by_icon(icon) {
        MapDecorationType::Mansion => TreasureMapKind::WoodlandExplorer,
        MapDecorationType::Monument => TreasureMapKind::OceanExplorer,
        _ => return TradeSellTag::None,
    };
    let x = entry
        .iter()
        .find(|(k, _)| k == "x")
        .and_then(|(_, v)| match v {
            Tag::Double(v) => Some(*v),
            Tag::Float(v) => Some(f64::from(*v)),
            _ => None,
        });
    let z = entry
        .iter()
        .find(|(k, _)| k == "z")
        .and_then(|(_, v)| match v {
            Tag::Double(v) => Some(*v),
            Tag::Float(v) => Some(f64::from(*v)),
            _ => None,
        });
    let (Some(x), Some(z)) = (x, z) else {
        return TradeSellTag::None;
    };
    TradeSellTag::TreasureMap {
        kind,
        map_id: Some(map_id),
        target_x: Some(x as i32),
        target_z: Some(z as i32),
    }
}

/// Une offre relue depuis `Offers.Recipes`, avec son compteur `uses` et son
/// compound d'origine (préservé pour l'export).
#[derive(Debug, Clone, PartialEq)]
pub struct MerchantOfferEntry {
    pub offer: TradeOffer,
    pub uses: u32,
    pub raw: Tag,
}

/// `new MerchantOffer(CompoundTag)` : lit une recette, avec les valeurs par
/// défaut exactes de Vanilla (maxUses 4, rewardExp vrai, xp 1,
/// priceMultiplier 0,0 quand absents).
pub fn merchant_offer_from_nbt(tag: &Tag) -> TradeOffer {
    let buy = tag
        .get("buy")
        .map(item_stack_from_nbt)
        .unwrap_or(ItemStack::EMPTY);
    let buy2 = tag
        .get("buyB")
        .map(item_stack_from_nbt)
        .filter(|s| !s.is_empty());
    let sell = tag
        .get("sell")
        .map(item_stack_from_nbt)
        .unwrap_or(ItemStack::EMPTY);
    let sell_tag = tag
        .get("sell")
        .map(trade_sell_tag_from_nbt)
        .unwrap_or(TradeSellTag::None);
    TradeOffer {
        buy,
        buy2,
        sell,
        sell_tag,
        // `maxUses` n'est lu que si la clé existe (`contains`), sinon 4.
        max_uses: tag
            .get("maxUses")
            .and_then(nbt_int)
            .map_or(4, |v| v.max(0) as u32),
        // `contains("xp", 3)` : seul un `Int` est lu, sinon la valeur par
        // défaut du champ Java (1) l'emporte.
        xp: match tag.get("xp") {
            Some(Tag::Int(v)) => (*v).max(0) as u32,
            _ => 1,
        },
        // `contains("priceMultiplier", 5)` : seul un `Float` est lu.
        price_multiplier: match tag.get("priceMultiplier") {
            Some(Tag::Float(v)) => *v,
            _ => 0.0,
        },
        special_price: tag.get("specialPrice").and_then(nbt_int).unwrap_or(0),
        demand: tag.get("demand").and_then(nbt_int).unwrap_or(0),
        // `contains("rewardExp", 1)` : seul un `Byte` est lu.
        reward_exp: match tag.get("rewardExp") {
            Some(Tag::Byte(v)) => *v != 0,
            _ => true,
        },
    }
}

/// `MerchantOffers(CompoundTag)` : relit `Offers.Recipes` (liste de compounds).
/// Une liste absente ou d'un autre type donne un vecteur vide.
pub fn parse_merchant_offers(tag: &Tag) -> Vec<MerchantOfferEntry> {
    let recipes = tag
        .get("Recipes")
        .and_then(Tag::as_list)
        .or_else(|| tag.as_list())
        .unwrap_or(&[]);
    recipes
        .iter()
        .filter(|recipe| recipe.as_compound().is_some())
        .map(|recipe| MerchantOfferEntry {
            offer: merchant_offer_from_nbt(recipe),
            uses: recipe
                .get("uses")
                .and_then(nbt_int)
                .map_or(0, |v| v.max(0) as u32),
            raw: recipe.clone(),
        })
        .collect()
}

/// `MerchantOffer.createTag` : repart du compound d'origine (`raw`) et ne
/// réécrit que les champs connus, en préservant les tags d'item et les clés
/// inconnues. Pour une offre générée sans compound d'origine, les
/// métadonnées de `sell_tag` sont écrites dans `sell.tag` (ragoût, teinture,
/// carte au trésor avec cible).
pub fn merchant_offer_to_nbt(offer: &TradeOffer, uses: u32, raw: Option<&Tag>) -> Tag {
    let mut out = match raw {
        Some(t) if t.as_compound().is_some() => t.clone(),
        _ => Tag::Compound(Vec::new()),
    };
    let buy_raw = raw.and_then(|t| t.get("buy"));
    let sell_raw = raw.and_then(|t| t.get("sell"));
    let buy2_raw = raw.and_then(|t| t.get("buyB"));
    out.set("buy", item_stack_to_nbt(&offer.buy, buy_raw));
    let mut sell = item_stack_to_nbt(&offer.sell, sell_raw);
    if !offer.sell.is_empty()
        && sell.get("tag").and_then(Tag::as_compound).is_none()
    {
        if let Some(tag) = offer.sell_tag_nbt() {
            sell.set("tag", tag);
        }
    }
    out.set("sell", sell);
    out.set(
        "buyB",
        offer
            .buy2
            .map(|buy2| item_stack_to_nbt(&buy2, buy2_raw))
            .unwrap_or_else(|| Tag::Compound(Vec::new())),
    );
    out.set("uses", Tag::Int(uses.min(i32::MAX as u32) as i32));
    out.set("maxUses", Tag::Int(offer.max_uses.min(i32::MAX as u32) as i32));
    out.set("rewardExp", Tag::Byte(offer.reward_exp as i8));
    out.set("xp", Tag::Int(offer.xp.min(i32::MAX as u32) as i32));
    out.set("priceMultiplier", Tag::Float(offer.price_multiplier));
    out.set("specialPrice", Tag::Int(offer.special_price));
    out.set("demand", Tag::Int(offer.demand));
    out
}

/// `MerchantOffers.createTag` : construit `Offers.Recipes` à partir des offres
/// moteur, de leurs `uses` et de leurs compounds d'origine (index alignés).
pub fn merchant_offers_to_nbt(
    offers: &[TradeOffer],
    uses: &[u32],
    raws: &[Option<Tag>],
) -> Tag {
    let items = offers
        .iter()
        .enumerate()
        .map(|(index, offer)| {
            merchant_offer_to_nbt(
                offer,
                uses.get(index).copied().unwrap_or(0),
                raws.get(index).and_then(Option::as_ref),
            )
        })
        .collect();
    Tag::Compound(vec![(
        "Recipes".to_string(),
        Tag::List {
            elem_type: 10,
            items,
        },
    )])
}

/// Données de progression d'un villageois.
///
/// `xp` est l'expérience **cumulée** (comme `VillagerData` + `villagerXp`) et
/// non l'expérience restante dans le niveau courant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VillagerData {
    pub profession: Profession,
    pub level: u8,
    pub xp: u32,
}

impl VillagerData {
    pub fn new(profession: Profession) -> Self {
        Self {
            profession,
            level: 1,
            xp: 0,
        }
    }

    /// Seuil d'XP cumulée pour passer du niveau `level` au suivant.
    /// `None` au niveau maximal (ou au-delà).
    pub fn xp_to_next_level(level: u8) -> Option<u32> {
        match level {
            1 => Some(10),
            2 => Some(70),
            3 => Some(150),
            4 => Some(250),
            _ => None,
        }
    }

    /// `true` si le villageois a assez d'XP et n'est pas déjà au niveau max.
    pub fn can_level_up(&self) -> bool {
        Self::xp_to_next_level(self.level)
            .map(|threshold| self.xp >= threshold)
            .unwrap_or(false)
    }

    /// Monte d'un niveau si possible. Retourne `true` si le niveau a changé.
    /// L'XP cumulative n'est pas consommée (les seuils restent des totaux).
    pub fn level_up(&mut self) -> bool {
        if !self.can_level_up() {
            return false;
        }
        self.level = (self.level + 1).min(MAX_LEVEL);
        true
    }

    /// Offres du niveau courant, avec le même contrat que [`trades_for`].
    pub fn offers(&self, seed: u64) -> Vec<TradeOffer> {
        trades_for(self.profession, self.level, seed)
    }
}

// ─────────────────────────── Listings Vanilla ────────────────────────────────

/// Un `VillagerTrades.ItemListing` statique. Les constructeurs Java sont
/// reproduits par les variantes ; `Fixed` couvre `EmeraldForItems`,
/// `ItemsForEmeralds` et `ItemsAndEmeraldsToItems`.
#[derive(Debug, Clone, Copy)]
enum Listing {
    Fixed {
        buy: (&'static str, u8),
        buy2: Option<(&'static str, u8)>,
        sell: (&'static str, u8),
        uses: u32,
        xp: u32,
        multiplier: f32,
    },
    /// `SuspiciousStewForEmerald(effect, duration, xp)`.
    Stew {
        effect_id: i32,
        duration: i32,
        xp: u32,
    },
    /// `DyedArmorForEmeralds(item, value, maxUses, xp)`.
    DyedArmor {
        item: &'static str,
        value: u8,
        uses: u32,
        xp: u32,
    },
    /// `TreasureMapForEmeralds(cost, destination, name, type, maxUses, xp)`.
    TreasureMap {
        cost: u8,
        kind: TreasureMapKind,
        uses: u32,
        xp: u32,
    },
    EnchantedItem {
        item: &'static str,
        base_cost: u8,
        uses: u32,
        xp: u32,
        multiplier: f32,
    },
    EnchantedBook {
        xp: u32,
    },
    TippedArrow {
        from: &'static str,
        from_count: u8,
        to: &'static str,
        to_count: u8,
        emerald_cost: u8,
        uses: u32,
        xp: u32,
    },
    VillagerTypeBoat {
        cost: u8,
        uses: u32,
        xp: u32,
    },
}

/// `EmeraldForItems(item, cost, maxUses, xp)`.
const fn ef(item: &'static str, cost: u8, uses: u32, xp: u32) -> Listing {
    Listing::Fixed {
        buy: (item, cost),
        buy2: None,
        sell: ("emerald", 1),
        uses,
        xp,
        multiplier: 0.05,
    }
}

/// `ItemsForEmeralds(item, cost, number, xp)` (constructeur à 4 arguments :
/// `maxUses = 12`).
const fn ife(item: &'static str, cost: u8, number: u8, xp: u32) -> Listing {
    ife_full(item, cost, number, 12, xp, 0.05)
}

/// `ItemsForEmeralds(item, cost, number, maxUses, xp)` (5 arguments,
/// `priceMultiplier = 0.05`).
const fn ife5(item: &'static str, cost: u8, number: u8, uses: u32, xp: u32) -> Listing {
    ife_full(item, cost, number, uses, xp, 0.05)
}

/// `ItemsForEmeralds(ItemStack, cost, number, maxUses, xp, priceMultiplier)`.
const fn ife_full(
    item: &'static str,
    cost: u8,
    number: u8,
    uses: u32,
    xp: u32,
    multiplier: f32,
) -> Listing {
    Listing::Fixed {
        buy: ("emerald", cost),
        buy2: None,
        sell: (item, number),
        uses,
        xp,
        multiplier,
    }
}

/// `ItemsAndEmeraldsToItems(from, fromCount, emeraldCost, to, toCount,
/// maxUses, xp)`.
const fn iae(
    from: &'static str,
    from_count: u8,
    emerald_cost: u8,
    to: &'static str,
    to_count: u8,
    uses: u32,
    xp: u32,
) -> Listing {
    Listing::Fixed {
        buy: ("emerald", emerald_cost),
        buy2: Some((from, from_count)),
        sell: (to, to_count),
        uses,
        xp,
        multiplier: 0.05,
    }
}

/// `SuspiciousStewForEmerald(effect, duration, xp)` : `SuspiciousStewItem.saveMobEffect`
/// écrit `Effects: [{EffectId, EffectDuration}]` sur le ragoût vendu.
const fn stew(effect_id: i32, duration: i32, xp: u32) -> Listing {
    Listing::Stew {
        effect_id,
        duration,
        xp,
    }
}

/// `TreasureMapForEmeralds(cost, destination, name, type, maxUses, xp)` :
/// acheteur donne des émeraudes **et** une boussole, reçoit une carte avec sa
/// destination/décoration ; la cible monde est fournie via
/// `TradeOffer::with_treasure_target`.
const fn treasure_map(cost: u8, kind: TreasureMapKind, uses: u32, xp: u32) -> Listing {
    Listing::TreasureMap {
        cost,
        kind,
        uses,
        xp,
    }
}

/// `DyedArmorForEmeralds(item, value, maxUses, xp)` (`priceMultiplier 0.2F`) :
/// les pièces `DyeableArmorItem` reçoivent une à trois teintures tirées.
const fn dyed(item: &'static str, value: u8, uses: u32, xp: u32) -> Listing {
    Listing::DyedArmor {
        item,
        value,
        uses,
        xp,
    }
}

/// `EnchantedItemForEmeralds(item, baseCost, maxUses, xp, priceMultiplier)`.
const fn enchanted_item(
    item: &'static str,
    base_cost: u8,
    uses: u32,
    xp: u32,
    multiplier: f32,
) -> Listing {
    Listing::EnchantedItem {
        item,
        base_cost,
        uses,
        xp,
        multiplier,
    }
}

/// `EnchantBookForEmeralds(xp)`.
const fn enchanted_book(xp: u32) -> Listing {
    Listing::EnchantedBook { xp }
}

/// `TippedArrowForItemsAndEmeralds(from, fromCount, to, toCount, emeraldCost,
/// maxUses, xp)`.
const fn tipped(
    from: &'static str,
    from_count: u8,
    to: &'static str,
    to_count: u8,
    emerald_cost: u8,
    uses: u32,
    xp: u32,
) -> Listing {
    Listing::TippedArrow {
        from,
        from_count,
        to,
        to_count,
        emerald_cost,
        uses,
        xp,
    }
}

/// `EmeraldsForVillagerTypeItem(cost, maxUses, xp, map)`.
const fn vboat(cost: u8, uses: u32, xp: u32) -> Listing {
    Listing::VillagerTypeBoat { cost, uses, xp }
}

// ─────────────────────────── Tables Vanilla ──────────────────────────────────

/// Table `VillagerTrades.TRADES` (1.20.1), par profession et niveau.
fn table(profession: Profession, level: u8) -> Vec<Listing> {
    use Profession::*;
    match (profession, level) {
        // ── FARMER ───────────────────────────────────────────────────────────
        (Farmer, 1) => vec![
            ef("wheat", 20, 16, 2),
            ef("potato", 26, 16, 2),
            ef("carrot", 22, 16, 2),
            ef("beetroot", 15, 16, 2),
            ife5("bread", 1, 6, 16, 1),
        ],
        (Farmer, 2) => vec![
            ef("pumpkin", 6, 12, 10),
            ife("pumpkin_pie", 1, 4, 5),
            ife5("apple", 1, 4, 16, 5),
        ],
        (Farmer, 3) => vec![ife("cookie", 3, 18, 10), ef("melon", 4, 12, 20)],
        (Farmer, 4) => vec![
            ife("cake", 1, 1, 15),
            // `SuspiciousStewForEmerald(effect, duration, xp)` : ordre Vanilla.
            stew(16, 100, 15), // night_vision
            stew(8, 160, 15), // jump_boost
            stew(18, 140, 15), // weakness
            stew(15, 120, 15), // blindness
            stew(19, 280, 15), // poison
            stew(23, 7, 15), // saturation
        ],
        (Farmer, 5) => vec![
            ife("golden_carrot", 3, 3, 30),
            ife("glistering_melon_slice", 4, 3, 30),
        ],

        // ── FISHERMAN ────────────────────────────────────────────────────────
        (Fisherman, 1) => vec![
            ef("string", 20, 16, 2),
            ef("coal", 10, 16, 2),
            iae("cod", 6, 1, "cooked_cod", 6, 16, 1),
            ife5("cod_bucket", 3, 1, 16, 1),
        ],
        (Fisherman, 2) => vec![
            ef("cod", 15, 16, 10),
            iae("salmon", 6, 1, "cooked_salmon", 6, 16, 5),
            ife("campfire", 2, 1, 5),
        ],
        (Fisherman, 3) => vec![
            ef("salmon", 13, 16, 20),
            enchanted_item("fishing_rod", 3, 3, 10, 0.2),
        ],
        (Fisherman, 4) => vec![ef("tropical_fish", 6, 12, 30)],
        (Fisherman, 5) => vec![ef("pufferfish", 4, 12, 30), vboat(1, 12, 30)],

        // ── SHEPHERD ─────────────────────────────────────────────────────────
        (Shepherd, 1) => vec![
            ef("white_wool", 18, 16, 2),
            ef("brown_wool", 18, 16, 2),
            ef("black_wool", 18, 16, 2),
            ef("gray_wool", 18, 16, 2),
            ife5("shears", 2, 1, 12, 1),
        ],
        (Shepherd, 2) => vec![
            ef("white_dye", 12, 16, 10),
            ef("gray_dye", 12, 16, 10),
            ef("black_dye", 12, 16, 10),
            ef("light_blue_dye", 12, 16, 10),
            ef("lime_dye", 12, 16, 10),
            ife5("white_wool", 1, 1, 16, 5),
            ife5("orange_wool", 1, 1, 16, 5),
            ife5("magenta_wool", 1, 1, 16, 5),
            ife5("light_blue_wool", 1, 1, 16, 5),
            ife5("yellow_wool", 1, 1, 16, 5),
            ife5("lime_wool", 1, 1, 16, 5),
            ife5("pink_wool", 1, 1, 16, 5),
            ife5("gray_wool", 1, 1, 16, 5),
            ife5("light_gray_wool", 1, 1, 16, 5),
            ife5("cyan_wool", 1, 1, 16, 5),
            ife5("purple_wool", 1, 1, 16, 5),
            ife5("blue_wool", 1, 1, 16, 5),
            ife5("brown_wool", 1, 1, 16, 5),
            ife5("green_wool", 1, 1, 16, 5),
            ife5("red_wool", 1, 1, 16, 5),
            ife5("black_wool", 1, 1, 16, 5),
            ife5("white_carpet", 1, 4, 16, 5),
            ife5("orange_carpet", 1, 4, 16, 5),
            ife5("magenta_carpet", 1, 4, 16, 5),
            ife5("light_blue_carpet", 1, 4, 16, 5),
            ife5("yellow_carpet", 1, 4, 16, 5),
            ife5("lime_carpet", 1, 4, 16, 5),
            ife5("pink_carpet", 1, 4, 16, 5),
            ife5("gray_carpet", 1, 4, 16, 5),
            ife5("light_gray_carpet", 1, 4, 16, 5),
            ife5("cyan_carpet", 1, 4, 16, 5),
            ife5("purple_carpet", 1, 4, 16, 5),
            ife5("blue_carpet", 1, 4, 16, 5),
            ife5("brown_carpet", 1, 4, 16, 5),
            ife5("green_carpet", 1, 4, 16, 5),
            ife5("red_carpet", 1, 4, 16, 5),
            ife5("black_carpet", 1, 4, 16, 5),
        ],
        (Shepherd, 3) => vec![
            ef("yellow_dye", 12, 16, 20),
            ef("light_gray_dye", 12, 16, 20),
            ef("orange_dye", 12, 16, 20),
            ef("red_dye", 12, 16, 20),
            ef("pink_dye", 12, 16, 20),
            ife5("white_bed", 3, 1, 12, 10),
            ife5("yellow_bed", 3, 1, 12, 10),
            ife5("red_bed", 3, 1, 12, 10),
            ife5("black_bed", 3, 1, 12, 10),
            ife5("blue_bed", 3, 1, 12, 10),
            ife5("brown_bed", 3, 1, 12, 10),
            ife5("cyan_bed", 3, 1, 12, 10),
            ife5("gray_bed", 3, 1, 12, 10),
            ife5("green_bed", 3, 1, 12, 10),
            ife5("light_blue_bed", 3, 1, 12, 10),
            ife5("light_gray_bed", 3, 1, 12, 10),
            ife5("lime_bed", 3, 1, 12, 10),
            ife5("magenta_bed", 3, 1, 12, 10),
            ife5("orange_bed", 3, 1, 12, 10),
            ife5("pink_bed", 3, 1, 12, 10),
            ife5("purple_bed", 3, 1, 12, 10),
        ],
        (Shepherd, 4) => vec![
            ef("brown_dye", 12, 16, 30),
            ef("purple_dye", 12, 16, 30),
            ef("blue_dye", 12, 16, 30),
            ef("green_dye", 12, 16, 30),
            ef("magenta_dye", 12, 16, 30),
            ef("cyan_dye", 12, 16, 30),
            ife5("white_banner", 3, 1, 12, 15),
            ife5("blue_banner", 3, 1, 12, 15),
            ife5("light_blue_banner", 3, 1, 12, 15),
            ife5("red_banner", 3, 1, 12, 15),
            ife5("pink_banner", 3, 1, 12, 15),
            ife5("green_banner", 3, 1, 12, 15),
            ife5("lime_banner", 3, 1, 12, 15),
            ife5("gray_banner", 3, 1, 12, 15),
            ife5("black_banner", 3, 1, 12, 15),
            ife5("purple_banner", 3, 1, 12, 15),
            ife5("magenta_banner", 3, 1, 12, 15),
            ife5("cyan_banner", 3, 1, 12, 15),
            ife5("brown_banner", 3, 1, 12, 15),
            ife5("yellow_banner", 3, 1, 12, 15),
            ife5("orange_banner", 3, 1, 12, 15),
            ife5("light_gray_banner", 3, 1, 12, 15),
        ],
        (Shepherd, 5) => vec![ife5("painting", 2, 3, 12, 30)],

        // ── FLETCHER ─────────────────────────────────────────────────────────
        (Fletcher, 1) => vec![
            ef("stick", 32, 16, 2),
            ife5("arrow", 1, 16, 12, 1),
            iae("gravel", 10, 1, "flint", 10, 12, 1),
        ],
        (Fletcher, 2) => vec![ef("flint", 26, 12, 10), ife5("bow", 2, 1, 12, 5)],
        (Fletcher, 3) => vec![
            ef("string", 14, 16, 20),
            ife5("crossbow", 3, 1, 12, 10),
        ],
        (Fletcher, 4) => vec![
            ef("feather", 24, 16, 30),
            enchanted_item("bow", 2, 3, 15, 0.05),
        ],
        (Fletcher, 5) => vec![
            ef("tripwire_hook", 8, 12, 30),
            enchanted_item("crossbow", 3, 3, 15, 0.05),
            tipped("arrow", 5, "tipped_arrow", 5, 2, 12, 30),
        ],

        // ── LIBRARIAN ────────────────────────────────────────────────────────
        (Librarian, 1) => vec![
            ef("paper", 24, 16, 2),
            enchanted_book(1),
            ife5("bookshelf", 9, 1, 12, 1),
        ],
        (Librarian, 2) => vec![
            ef("book", 4, 12, 10),
            enchanted_book(5),
            ife5("lantern", 1, 1, 12, 5),
        ],
        (Librarian, 3) => vec![
            ef("ink_sac", 5, 12, 20),
            enchanted_book(10),
            ife5("glass", 1, 4, 12, 10),
        ],
        (Librarian, 4) => vec![
            ef("writable_book", 2, 12, 30),
            enchanted_book(15),
            ife5("clock", 5, 1, 12, 15),
            ife5("compass", 4, 1, 12, 15),
        ],
        (Librarian, 5) => vec![ife5("name_tag", 20, 1, 12, 30)],

        // ── CARTOGRAPHER ─────────────────────────────────────────────────────
        (Cartographer, 1) => vec![ef("paper", 24, 16, 2), ife("map", 7, 1, 1)],
        (Cartographer, 2) => vec![
            ef("glass_pane", 11, 16, 10),
            // TreasureMapForEmeralds(13, ON_OCEAN_EXPLORER_MAPS, "filled_map.monument", MONUMENT, 12, 5)
            treasure_map(13, TreasureMapKind::OceanExplorer, 12, 5),
        ],
        (Cartographer, 3) => vec![
            ef("compass", 1, 12, 20),
            // TreasureMapForEmeralds(14, ON_WOODLAND_EXPLORER_MAPS, "filled_map.mansion", MANSION, 12, 10)
            treasure_map(14, TreasureMapKind::WoodlandExplorer, 12, 10),
        ],
        (Cartographer, 4) => vec![
            ife5("item_frame", 7, 1, 12, 15),
            ife5("white_banner", 3, 1, 12, 15),
            ife5("blue_banner", 3, 1, 12, 15),
            ife5("light_blue_banner", 3, 1, 12, 15),
            ife5("red_banner", 3, 1, 12, 15),
            ife5("pink_banner", 3, 1, 12, 15),
            ife5("green_banner", 3, 1, 12, 15),
            ife5("lime_banner", 3, 1, 12, 15),
            ife5("gray_banner", 3, 1, 12, 15),
            ife5("black_banner", 3, 1, 12, 15),
            ife5("purple_banner", 3, 1, 12, 15),
            ife5("magenta_banner", 3, 1, 12, 15),
            ife5("cyan_banner", 3, 1, 12, 15),
            ife5("brown_banner", 3, 1, 12, 15),
            ife5("yellow_banner", 3, 1, 12, 15),
            ife5("orange_banner", 3, 1, 12, 15),
            ife5("light_gray_banner", 3, 1, 12, 15),
        ],
        (Cartographer, 5) => vec![ife5("globe_banner_pattern", 8, 1, 12, 30)],

        // ── CLERIC ───────────────────────────────────────────────────────────
        (Cleric, 1) => vec![ef("rotten_flesh", 32, 16, 2), ife5("redstone", 1, 2, 12, 1)],
        (Cleric, 2) => vec![
            ef("gold_ingot", 3, 12, 10),
            ife5("lapis_lazuli", 1, 1, 12, 5),
        ],
        (Cleric, 3) => vec![
            ef("rabbit_foot", 2, 12, 20),
            ife5("glowstone", 4, 1, 12, 10),
        ],
        (Cleric, 4) => vec![
            ef("scute", 4, 12, 30),
            ef("glass_bottle", 9, 12, 30),
            ife5("ender_pearl", 5, 1, 12, 15),
        ],
        (Cleric, 5) => vec![
            ef("nether_wart", 22, 12, 30),
            ife5("experience_bottle", 3, 1, 12, 30),
        ],

        // ── ARMORER ──────────────────────────────────────────────────────────
        (Armorer, 1) => vec![
            ef("coal", 15, 16, 2),
            ife_full("iron_leggings", 7, 1, 12, 1, 0.2),
            ife_full("iron_boots", 4, 1, 12, 1, 0.2),
            ife_full("iron_helmet", 5, 1, 12, 1, 0.2),
            ife_full("iron_chestplate", 9, 1, 12, 1, 0.2),
        ],
        (Armorer, 2) => vec![
            ef("iron_ingot", 4, 12, 10),
            ife_full("bell", 36, 1, 12, 5, 0.2),
            ife_full("chainmail_boots", 1, 1, 12, 5, 0.2),
            ife_full("chainmail_leggings", 3, 1, 12, 5, 0.2),
        ],
        (Armorer, 3) => vec![
            ef("lava_bucket", 1, 12, 20),
            ef("diamond", 1, 12, 20),
            ife_full("chainmail_helmet", 1, 1, 12, 10, 0.2),
            ife_full("chainmail_chestplate", 4, 1, 12, 10, 0.2),
            ife_full("shield", 5, 1, 12, 10, 0.2),
        ],
        (Armorer, 4) => vec![
            enchanted_item("diamond_leggings", 14, 3, 15, 0.2),
            enchanted_item("diamond_boots", 8, 3, 15, 0.2),
        ],
        (Armorer, 5) => vec![
            enchanted_item("diamond_helmet", 8, 3, 30, 0.2),
            enchanted_item("diamond_chestplate", 16, 3, 30, 0.2),
        ],

        // ── WEAPONSMITH ──────────────────────────────────────────────────────
        (Weaponsmith, 1) => vec![
            ef("coal", 15, 16, 2),
            ife_full("iron_axe", 3, 1, 12, 1, 0.2),
            enchanted_item("iron_sword", 2, 3, 1, 0.05),
        ],
        (Weaponsmith, 2) => vec![
            ef("iron_ingot", 4, 12, 10),
            ife_full("bell", 36, 1, 12, 5, 0.2),
        ],
        (Weaponsmith, 3) => vec![ef("flint", 24, 12, 20)],
        (Weaponsmith, 4) => vec![
            ef("diamond", 1, 12, 30),
            enchanted_item("diamond_axe", 12, 3, 15, 0.2),
        ],
        (Weaponsmith, 5) => vec![enchanted_item("diamond_sword", 8, 3, 30, 0.2)],

        // ── TOOLSMITH ────────────────────────────────────────────────────────
        (Toolsmith, 1) => vec![
            ef("coal", 15, 16, 2),
            ife_full("stone_axe", 1, 1, 12, 1, 0.2),
            ife_full("stone_shovel", 1, 1, 12, 1, 0.2),
            ife_full("stone_pickaxe", 1, 1, 12, 1, 0.2),
            ife_full("stone_hoe", 1, 1, 12, 1, 0.2),
        ],
        (Toolsmith, 2) => vec![
            ef("iron_ingot", 4, 12, 10),
            ife_full("bell", 36, 1, 12, 5, 0.2),
        ],
        (Toolsmith, 3) => vec![
            ef("flint", 30, 12, 20),
            enchanted_item("iron_axe", 1, 3, 10, 0.2),
            enchanted_item("iron_shovel", 2, 3, 10, 0.2),
            enchanted_item("iron_pickaxe", 3, 3, 10, 0.2),
            ife_full("diamond_hoe", 4, 1, 3, 10, 0.2),
        ],
        (Toolsmith, 4) => vec![
            ef("diamond", 1, 12, 30),
            enchanted_item("diamond_axe", 12, 3, 15, 0.2),
            enchanted_item("diamond_shovel", 5, 3, 15, 0.2),
        ],
        (Toolsmith, 5) => vec![enchanted_item("diamond_pickaxe", 13, 3, 30, 0.2)],

        // ── BUTCHER ──────────────────────────────────────────────────────────
        (Butcher, 1) => vec![
            ef("chicken", 14, 16, 2),
            ef("porkchop", 7, 16, 2),
            ef("rabbit", 4, 16, 2),
            ife5("rabbit_stew", 1, 1, 12, 1),
        ],
        (Butcher, 2) => vec![
            ef("coal", 15, 16, 2),
            ife5("cooked_porkchop", 1, 5, 16, 5),
            ife5("cooked_chicken", 1, 8, 16, 5),
        ],
        (Butcher, 3) => vec![ef("mutton", 7, 16, 20), ef("beef", 10, 16, 20)],
        (Butcher, 4) => vec![ef("dried_kelp_block", 10, 12, 30)],
        (Butcher, 5) => vec![ef("sweet_berries", 10, 12, 30)],

        // ── LEATHERWORKER ────────────────────────────────────────────────────
        (Leatherworker, 1) => vec![
            ef("leather", 6, 16, 2),
            dyed("leather_leggings", 3, 12, 1),
            dyed("leather_chestplate", 7, 12, 1),
        ],
        (Leatherworker, 2) => vec![
            ef("flint", 26, 12, 10),
            dyed("leather_helmet", 5, 12, 5),
            dyed("leather_boots", 4, 12, 5),
        ],
        (Leatherworker, 3) => vec![
            ef("rabbit_hide", 9, 12, 20),
            dyed("leather_chestplate", 7, 12, 1),
        ],
        (Leatherworker, 4) => vec![
            ef("scute", 4, 12, 30),
            dyed("leather_horse_armor", 6, 12, 15),
        ],
        (Leatherworker, 5) => vec![
            ife_full("saddle", 6, 1, 12, 30, 0.2),
            dyed("leather_helmet", 5, 12, 30),
        ],

        // ── MASON ────────────────────────────────────────────────────────────
        (Mason, 1) => vec![ef("clay_ball", 10, 16, 2), ife5("brick", 1, 10, 16, 1)],
        (Mason, 2) => vec![
            ef("stone", 20, 16, 10),
            ife5("chiseled_stone_bricks", 1, 4, 16, 5),
        ],
        (Mason, 3) => vec![
            ef("granite", 16, 16, 20),
            ef("andesite", 16, 16, 20),
            ef("diorite", 16, 16, 20),
            ife5("dripstone_block", 1, 4, 16, 10),
            ife5("polished_andesite", 1, 4, 16, 10),
            ife5("polished_diorite", 1, 4, 16, 10),
            ife5("polished_granite", 1, 4, 16, 10),
        ],
        (Mason, 4) => vec![
            ef("quartz", 12, 12, 30),
            ife5("orange_terracotta", 1, 1, 12, 15),
            ife5("white_terracotta", 1, 1, 12, 15),
            ife5("blue_terracotta", 1, 1, 12, 15),
            ife5("light_blue_terracotta", 1, 1, 12, 15),
            ife5("gray_terracotta", 1, 1, 12, 15),
            ife5("light_gray_terracotta", 1, 1, 12, 15),
            ife5("black_terracotta", 1, 1, 12, 15),
            ife5("red_terracotta", 1, 1, 12, 15),
            ife5("pink_terracotta", 1, 1, 12, 15),
            ife5("magenta_terracotta", 1, 1, 12, 15),
            ife5("lime_terracotta", 1, 1, 12, 15),
            ife5("green_terracotta", 1, 1, 12, 15),
            ife5("cyan_terracotta", 1, 1, 12, 15),
            ife5("purple_terracotta", 1, 1, 12, 15),
            ife5("yellow_terracotta", 1, 1, 12, 15),
            ife5("brown_terracotta", 1, 1, 12, 15),
            ife5("orange_glazed_terracotta", 1, 1, 12, 15),
            ife5("white_glazed_terracotta", 1, 1, 12, 15),
            ife5("blue_glazed_terracotta", 1, 1, 12, 15),
            ife5("light_blue_glazed_terracotta", 1, 1, 12, 15),
            ife5("gray_glazed_terracotta", 1, 1, 12, 15),
            ife5("light_gray_glazed_terracotta", 1, 1, 12, 15),
            ife5("black_glazed_terracotta", 1, 1, 12, 15),
            ife5("red_glazed_terracotta", 1, 1, 12, 15),
            ife5("pink_glazed_terracotta", 1, 1, 12, 15),
            ife5("magenta_glazed_terracotta", 1, 1, 12, 15),
            ife5("lime_glazed_terracotta", 1, 1, 12, 15),
            ife5("green_glazed_terracotta", 1, 1, 12, 15),
            ife5("cyan_glazed_terracotta", 1, 1, 12, 15),
            ife5("purple_glazed_terracotta", 1, 1, 12, 15),
            ife5("yellow_glazed_terracotta", 1, 1, 12, 15),
            ife5("brown_glazed_terracotta", 1, 1, 12, 15),
        ],
        (Mason, 5) => vec![
            ife5("quartz_pillar", 1, 1, 12, 30),
            ife5("quartz_block", 1, 1, 12, 30),
        ],

        // ── NONE / NITWIT ───────────────────────────────────────────────────
        (None, _) | (Nitwit, _) => vec![],

        _ => vec![],
    }
}

/// `VillagerTrades.WANDERING_TRADER_TRADES` niveau 1.
fn wandering_table_1() -> Vec<Listing> {
    vec![
        ife5("sea_pickle", 2, 1, 5, 1),
        ife5("slime_ball", 4, 1, 5, 1),
        ife5("glowstone", 2, 1, 5, 1),
        ife5("nautilus_shell", 5, 1, 5, 1),
        ife5("fern", 1, 1, 12, 1),
        ife5("sugar_cane", 1, 1, 8, 1),
        ife5("pumpkin", 1, 1, 4, 1),
        ife5("kelp", 3, 1, 12, 1),
        ife5("cactus", 3, 1, 8, 1),
        ife5("dandelion", 1, 1, 12, 1),
        ife5("poppy", 1, 1, 12, 1),
        ife5("blue_orchid", 1, 1, 8, 1),
        ife5("allium", 1, 1, 12, 1),
        ife5("azure_bluet", 1, 1, 12, 1),
        ife5("red_tulip", 1, 1, 12, 1),
        ife5("orange_tulip", 1, 1, 12, 1),
        ife5("white_tulip", 1, 1, 12, 1),
        ife5("pink_tulip", 1, 1, 12, 1),
        ife5("oxeye_daisy", 1, 1, 12, 1),
        ife5("cornflower", 1, 1, 12, 1),
        ife5("lily_of_the_valley", 1, 1, 7, 1),
        ife5("wheat_seeds", 1, 1, 12, 1),
        ife5("beetroot_seeds", 1, 1, 12, 1),
        ife5("pumpkin_seeds", 1, 1, 12, 1),
        ife5("melon_seeds", 1, 1, 12, 1),
        ife5("acacia_sapling", 5, 1, 8, 1),
        ife5("birch_sapling", 5, 1, 8, 1),
        ife5("dark_oak_sapling", 5, 1, 8, 1),
        ife5("jungle_sapling", 5, 1, 8, 1),
        ife5("oak_sapling", 5, 1, 8, 1),
        ife5("spruce_sapling", 5, 1, 8, 1),
        ife5("cherry_sapling", 5, 1, 8, 1),
        ife5("mangrove_propagule", 5, 1, 8, 1),
        ife5("red_dye", 1, 3, 12, 1),
        ife5("white_dye", 1, 3, 12, 1),
        ife5("blue_dye", 1, 3, 12, 1),
        ife5("pink_dye", 1, 3, 12, 1),
        ife5("black_dye", 1, 3, 12, 1),
        ife5("green_dye", 1, 3, 12, 1),
        ife5("light_gray_dye", 1, 3, 12, 1),
        ife5("magenta_dye", 1, 3, 12, 1),
        ife5("yellow_dye", 1, 3, 12, 1),
        ife5("gray_dye", 1, 3, 12, 1),
        ife5("purple_dye", 1, 3, 12, 1),
        ife5("light_blue_dye", 1, 3, 12, 1),
        ife5("lime_dye", 1, 3, 12, 1),
        ife5("orange_dye", 1, 3, 12, 1),
        ife5("brown_dye", 1, 3, 12, 1),
        ife5("cyan_dye", 1, 3, 12, 1),
        ife5("brain_coral_block", 3, 1, 8, 1),
        ife5("bubble_coral_block", 3, 1, 8, 1),
        ife5("fire_coral_block", 3, 1, 8, 1),
        ife5("horn_coral_block", 3, 1, 8, 1),
        ife5("tube_coral_block", 3, 1, 8, 1),
        ife5("vine", 1, 1, 12, 1),
        ife5("brown_mushroom", 1, 1, 12, 1),
        ife5("red_mushroom", 1, 1, 12, 1),
        ife5("lily_pad", 1, 2, 5, 1),
        ife5("small_dripleaf", 1, 2, 5, 1),
        ife5("sand", 1, 8, 8, 1),
        ife5("red_sand", 1, 4, 6, 1),
        ife5("pointed_dripstone", 1, 2, 5, 1),
        ife5("rooted_dirt", 1, 2, 5, 1),
        ife5("moss_block", 1, 2, 5, 1),
    ]
}

/// `VillagerTrades.WANDERING_TRADER_TRADES` niveau 2.
fn wandering_table_2() -> Vec<Listing> {
    vec![
        ife5("tropical_fish_bucket", 5, 1, 4, 1),
        ife5("pufferfish_bucket", 5, 1, 4, 1),
        ife5("packed_ice", 3, 1, 6, 1),
        ife5("blue_ice", 6, 1, 6, 1),
        ife5("gunpowder", 1, 1, 8, 1),
        ife5("podzol", 3, 3, 6, 1),
    ]
}

// ─────────────────────────── Génération déterministe ─────────────────────────

/// PRNG déterministe local (`splitmix64`), sans état global.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `nextInt(bound)` de Java, borné positif.
    fn next_bounded(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }

    fn next_i32(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        self.next_bounded(bound as usize) as i32
    }

    /// `RandomSource.nextFloat` : 24 bits / 2^24 dans `[0, 1)`.
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as u32) as f32 / 16_777_216.0
    }
}

/// `DyeColor` 1.20.1 : couleur `textureDiffuse` (`0xRRGGBB`), index = `getId()`.
const DYE_COLOR_RGB: [i32; 16] = [
    16_383_998, 16_351_261, 13_061_821, 3_847_130, 16_701_501, 8_439_583, 15_961_002,
    4_673_362, 10_329_495, 1_481_884, 8_991_416, 3_949_738, 8_606_770, 6_192_150,
    11_546_150, 1_908_001,
];

/// `DyeColor.getTextureDiffuseColors` (`[r, g, b]` 0..1).
fn dye_texture_diffuse(color: u8) -> [f32; 3] {
    // `DyeColor.byId` : hors `0..=15` retombe sur blanc (`ByIdMap` ZERO).
    let rgb = DYE_COLOR_RGB.get(usize::from(color)).copied().unwrap_or(DYE_COLOR_RGB[0]);
    [
        ((rgb >> 16) & 255) as f32 / 255.0,
        ((rgb >> 8) & 255) as f32 / 255.0,
        (rgb & 255) as f32 / 255.0,
    ]
}

/// `DyeableLeatherItem.dyeArmor(stack neuf, dyes)` : mélange les couleurs
/// diffuses des teintures (la pile neuve n'a pas de couleur de base).
fn dye_armor_color(dyes: &[u8]) -> i32 {
    let mut aint = [0i32; 3];
    let mut i = 0i32;
    let mut j = 0i32;
    for &color in dyes {
        let afloat = dye_texture_diffuse(color);
        let i2 = (afloat[0] * 255.0) as i32;
        let l = (afloat[1] * 255.0) as i32;
        let i1 = (afloat[2] * 255.0) as i32;
        i += i2.max(l).max(i1);
        aint[0] += i2;
        aint[1] += l;
        aint[2] += i1;
        j += 1;
    }
    if j == 0 {
        return 0;
    }
    let mut j1 = aint[0] / j;
    let mut k1 = aint[1] / j;
    let mut l1 = aint[2] / j;
    let f3 = i as f32 / j as f32;
    let f4 = j1.max(k1).max(l1) as f32;
    if f4 > 0.0 {
        j1 = (j1 as f32 * f3 / f4) as i32;
        k1 = (k1 as f32 * f3 / f4) as i32;
        l1 = (l1 as f32 * f3 / f4) as i32;
    }
    let j2 = (j1 << 8) + k1;
    (j2 << 8) + l1
}

/// `this.item instanceof DyeableArmorItem` dans `DyedArmorForEmeralds` : les
/// quatre pièces d'armure en cuir (pas `leather_horse_armor`, qui est un
/// `DyeableHorseArmorItem`).
fn is_dyeable_armor_item(item: &str) -> bool {
    matches!(
        item,
        "leather_helmet" | "leather_chestplate" | "leather_leggings" | "leather_boots"
    )
}

/// Constructeur de pile depuis un nom d'item du registre. Une résolution
/// manquante donne une pile vide (le registre doit être initialisé).
fn stack(name: &str, count: u8) -> ItemStack {
    match crate::minecraft_data::item_id_u16(name) {
        Some(id) => ItemStack::new_item(id, count),
        None => ItemStack::EMPTY,
    }
}

/// Graine propre à une profession (les tirages de deux métiers ne se
/// chevauchent pas).
fn profession_seed(seed: u64, profession: Profession) -> u64 {
    seed ^ (profession as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(0xD1B5_4A32_D192_ED03)
}

/// Bateau `EmeraldsForVillagerTypeItem` selon `VillagerData.type`.
fn boat_for_type(villager_type: &str) -> &'static str {
    match villager_type {
        "taiga" | "snowy" => "spruce_boat",
        "desert" | "jungle" => "jungle_boat",
        "savanna" => "acacia_boat",
        "swamp" => "dark_oak_boat",
        _ => "oak_boat",
    }
}

/// `Item.getEnchantmentValue()` (1.20.1) pour les items vendus enchantés :
/// outils/épées par palier (`Tiers`), armures par matériau
/// (`ArmorMaterials`), canne à pêche et armes à projectile valent 1, le reste
/// 0 (non enchantable).
fn item_enchantment_value(name: &str) -> i32 {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if matches!(name, "book" | "enchanted_book" | "fishing_rod" | "bow" | "crossbow") {
        return 1;
    }
    let armor = name.ends_with("_helmet")
        || name.ends_with("_chestplate")
        || name.ends_with("_leggings")
        || name.ends_with("_boots");
    if armor {
        return match name.split('_').next().unwrap_or("") {
            "leather" => 15,
            "chainmail" => 12,
            "iron" => 9,
            "golden" => 25,
            "diamond" => 10,
            "turtle" => 9,
            "netherite" => 15,
            _ => 0,
        };
    }
    let tool = name.ends_with("_sword")
        || name.ends_with("_pickaxe")
        || name.ends_with("_axe")
        || name.ends_with("_shovel")
        || name.ends_with("_hoe");
    if tool {
        return match name.split('_').next().unwrap_or("") {
            "wooden" => 15,
            "stone" => 5,
            "iron" => 14,
            "diamond" => 10,
            "golden" => 22,
            "netherite" => 15,
            _ => 0,
        };
    }
    0
}

/// `EnchantmentHelper.getAvailableEnchantmentResults(level, stack, false)` :
/// enchantements découvrables non trésor applicables à l'item, chacun avec le
/// plus haut niveau dont `[getMinCost, getMaxCost]` encadre `level`.
fn available_enchantment_results(level: i32, item: &str) -> Vec<TradeEnchantment> {
    let mut out = Vec::new();
    for e in all_enchantments() {
        if e.is_treasure || !e.discoverable || !can_enchant(item, &e.name) {
            continue;
        }
        for lvl in (1..=e.max_level).rev() {
            let min = super::enchant::min_cost(&e.name, lvl);
            let max = super::enchant::max_cost(&e.name, lvl);
            if level >= min && level <= max {
                if let Some(inst) = TradeEnchantment::from_id(&e.name, lvl) {
                    out.push(inst);
                }
                break;
            }
        }
    }
    out
}

/// `WeightedRandom.getRandomItem` pondéré par `Enchantment.getWeight` (rareté).
fn pick_weighted_enchantment(
    list: &[TradeEnchantment],
    rng: &mut Rng,
) -> Option<TradeEnchantment> {
    if list.is_empty() {
        return None;
    }
    let weight = |e: &TradeEnchantment| -> i32 {
        e.id()
            .and_then(super::enchant::enchantment)
            .map(|en| en.weight.max(1))
            .unwrap_or(1)
    };
    let total: i32 = list.iter().map(weight).sum();
    if total <= 0 {
        return None;
    }
    let mut pick = rng.next_i32(total);
    for inst in list {
        pick -= weight(inst);
        if pick < 0 {
            return Some(*inst);
        }
    }
    list.last().copied()
}

/// `EnchantmentHelper.enchantItem(rng, new ItemStack(item), level, false)` :
/// renvoie la liste d'enchantements tirés (sans appliquer à une pile).
fn enchant_item_for_trade(item: &str, level: i32, rng: &mut Rng) -> Vec<TradeEnchantment> {
    let value = item_enchantment_value(item);
    if value <= 0 {
        return Vec::new();
    }
    let mut level = level
        + 1
        + rng.next_i32(value / 4 + 1)
        + rng.next_i32(value / 4 + 1);
    let f = (rng.next_f32() + rng.next_f32() - 1.0) * 0.15;
    level = ((level as f32 + level as f32 * f).round() as i32).max(1);
    let mut available = available_enchantment_results(level, item);
    let mut chosen: Vec<TradeEnchantment> = Vec::new();
    if let Some(inst) = pick_weighted_enchantment(&available, rng) {
        chosen.push(inst);
    }
    if !chosen.is_empty() {
        while rng.next_i32(50) <= level {
            if let Some(last) = chosen.last().copied() {
                let last_id = last.id().unwrap_or("");
                available.retain(|e| {
                    e.id().is_some_and(|id| {
                        id != last_id && super::enchant::are_compatible(id, last_id)
                    })
                });
            }
            if available.is_empty() {
                break;
            }
            if let Some(inst) = pick_weighted_enchantment(&available, rng) {
                chosen.push(inst);
            }
            level /= 2;
        }
    }
    chosen
}

/// `EnchantBookForEmeralds.getOffer` : enchantement **tradeable** tiré du
/// registre, niveau `getMinLevel()..=getMaxLevel()` (1..=max), puis prix
/// `2 + nextInt(5 + 10*i) + 3*i` (×2 si trésor), borné à 64.
fn roll_enchanted_book(rng: &mut Rng) -> Option<(TradeEnchantment, u8)> {
    let tradeable: Vec<_> = all_enchantments()
        .iter()
        .filter(|e| e.tradeable)
        .collect();
    if tradeable.is_empty() {
        return None;
    }
    let ench = tradeable[rng.next_bounded(tradeable.len())];
    let level = 1 + rng.next_i32(ench.max_level.max(1));
    let enchantment = TradeEnchantment::from_id(&ench.name, level)?;
    let mut price = 2 + rng.next_i32(5 + level * 10) + 3 * level;
    if ench.is_treasure {
        price *= 2;
    }
    if price > 64 {
        price = 64;
    }
    Some((enchantment, price.max(1) as u8))
}

/// `EnchantedItemForEmeralds` : `i = 5 + nextInt(15)`, item enchanté par
/// `EnchantmentHelper.enchantItem(..., i, false)` et prix `min(base + i, 64)`.
fn apply_enchanted_item_offer(
    offer: &mut TradeOffer,
    items: &[TradeEnchantment],
) {
    if items.is_empty() {
        return;
    }
    let mut entries = [TradeEnchantment::default(); MAX_TRADE_ENCHANTMENTS];
    let mut len = 0usize;
    for item in items.iter().take(MAX_TRADE_ENCHANTMENTS) {
        entries[len] = *item;
        len += 1;
    }
    offer.sell_tag = TradeSellTag::Enchantments {
        entries,
        len: len as u8,
    };
}

/// Instancie un listing en offre concrète (`ItemListing.getOffer`).
fn make_offer(listing: &Listing, rng: &mut Rng, villager_type: &str) -> Option<TradeOffer> {
    let mut offer = match *listing {
        Listing::Fixed {
            buy,
            buy2,
            sell,
            uses,
            xp,
            multiplier,
        } => TradeOffer::new(
            stack(buy.0, buy.1),
            buy2.map(|(n, c)| stack(n, c)),
            stack(sell.0, sell.1),
            uses,
            xp,
            multiplier,
        ),
        Listing::Stew {
            effect_id,
            duration,
            xp,
        } => {
            // `SuspiciousStewForEmerald.getOffer` : ragoût + `saveMobEffect`.
            let mut offer = TradeOffer::new(
                stack("emerald", 1),
                None,
                stack("suspicious_stew", 1),
                12,
                xp,
                0.05,
            );
            offer.sell_tag = TradeSellTag::SuspiciousStew {
                effect_id,
                duration,
            };
            offer
        }
        Listing::DyedArmor {
            item,
            value,
            uses,
            xp,
        } => {
            // `DyedArmorForEmeralds.getOffer` : une à trois teintures tirées
            // pour les `DyeableArmorItem`, aucune pour le reste.
            let mut offer = TradeOffer::new(
                stack("emerald", value),
                None,
                stack(item, 1),
                uses,
                xp,
                0.2,
            );
            if is_dyeable_armor_item(item) {
                let mut dyes = vec![rng.next_i32(16) as u8];
                if rng.next_f32() > 0.7 {
                    dyes.push(rng.next_i32(16) as u8);
                }
                if rng.next_f32() > 0.8 {
                    dyes.push(rng.next_i32(16) as u8);
                }
                offer.sell_tag = TradeSellTag::DyedArmor {
                    color: dye_armor_color(&dyes),
                };
            }
            offer
        }
        Listing::TreasureMap {
            cost,
            kind,
            uses,
            xp,
        } => {
            let mut offer = TradeOffer::new(
                stack("emerald", cost),
                Some(stack("compass", 1)),
                stack("filled_map", 1),
                uses,
                xp,
                0.2,
            );
            offer.sell_tag = TradeSellTag::TreasureMap {
                kind,
                map_id: None,
                target_x: None,
                target_z: None,
            };
            offer
        }
        Listing::EnchantedItem {
            item,
            base_cost,
            uses,
            xp,
            multiplier,
        } => {
            let i = 5 + rng.next_i32(15);
            let enchantments = enchant_item_for_trade(item, i, rng);
            let cost = (base_cost as i32 + i).min(64).max(1) as u8;
            let mut offer = TradeOffer::new(
                stack("emerald", cost),
                None,
                stack(item, 1),
                uses,
                xp,
                multiplier,
            );
            apply_enchanted_item_offer(&mut offer, &enchantments);
            offer
        }
        Listing::EnchantedBook { xp } => {
            let (enchantment, cost) = roll_enchanted_book(rng)?;
            let mut offer = TradeOffer::new(
                stack("emerald", cost),
                Some(stack("book", 1)),
                stack("enchanted_book", 1),
                12,
                xp,
                0.2,
            );
            offer.sell_tag = TradeSellTag::EnchantedBook { enchantment };
            offer
        }
        Listing::TippedArrow {
            from,
            from_count,
            to,
            to_count,
            emerald_cost,
            uses,
            xp,
        } => {
            let potion =
                TIPPED_ARROW_POTIONS[rng.next_bounded(TIPPED_ARROW_POTIONS.len())];
            let mut offer = TradeOffer::new(
                stack("emerald", emerald_cost),
                Some(stack(from, from_count)),
                stack(to, to_count),
                uses,
                xp,
                0.05,
            );
            offer.sell_tag = TradeSellTag::TippedArrow { potion };
            offer
        }
        Listing::VillagerTypeBoat { cost, uses, xp } => TradeOffer::new(
            stack("emerald", cost),
            None,
            stack(boat_for_type(villager_type), 1),
            uses,
            xp,
            0.05,
        ),
    };
    if offer.buy.is_empty() || offer.sell.is_empty() {
        return None;
    }
    if let Some(buy2) = offer.buy2 {
        if buy2.is_empty() {
            return None;
        }
    }
    Some(offer)
}

/// `AbstractVillager.addOffersFromItemListings(offers, listings, count)` :
/// tirage **sans remise** de `count` listings (tous si la liste est plus
/// courte), chacun converti en offre.
fn add_offers_from_listings(
    out: &mut Vec<TradeOffer>,
    listings: &[Listing],
    count: usize,
    rng: &mut Rng,
    villager_type: &str,
) {
    let n = listings.len();
    if n == 0 {
        return;
    }
    if n > count {
        let mut chosen: Vec<usize> = Vec::with_capacity(count);
        while chosen.len() < count {
            let index = rng.next_bounded(n);
            if !chosen.contains(&index) {
                chosen.push(index);
            }
        }
        for index in chosen {
            if let Some(offer) = make_offer(&listings[index], rng, villager_type) {
                out.push(offer);
            }
        }
    } else {
        for listing in listings {
            if let Some(offer) = make_offer(listing, rng, villager_type) {
                out.push(offer);
            }
        }
    }
}

/// Offres d'un villageois pour `level` (normalisé dans `1..=5`) et `seed`,
/// avec le type de village (plaines par défaut).
///
/// Comme `Villager.updateTrades`, chaque niveau ajoute 2 offres (ou toutes
/// celles du niveau si la table en contient moins) aux offres précédentes.
/// `None`, `Nitwit` et un niveau hors table retournent un vecteur vide.
pub fn trades_for_type(
    profession: Profession,
    level: u8,
    seed: u64,
    villager_type: &str,
) -> Vec<TradeOffer> {
    if !profession.has_trades() {
        return Vec::new();
    }
    let level = level.clamp(1, MAX_LEVEL);
    let mut rng = Rng::new(profession_seed(seed, profession));
    let mut offers = Vec::new();
    for current in 1..=level {
        add_offers_from_listings(
            &mut offers,
            &table(profession, current),
            2,
            &mut rng,
            villager_type,
        );
    }
    offers
}

/// Offres **ajoutées** par le niveau `level` seul (`Villager.updateTrades` :
/// `addOffersFromItemListings` sur la table du niveau courant). La suite RNG
/// est identique à [`trades_for_type`], donc l'accumulation des niveaux
/// précédents est exactement le préfixe renvoyé par cette dernière.
pub fn trades_added_at_level(
    profession: Profession,
    level: u8,
    seed: u64,
    villager_type: &str,
) -> Vec<TradeOffer> {
    if !profession.has_trades() {
        return Vec::new();
    }
    let level = level.clamp(1, MAX_LEVEL);
    let mut rng = Rng::new(profession_seed(seed, profession));
    let mut offers = Vec::new();
    for current in 1..=level {
        let before = offers.len();
        add_offers_from_listings(
            &mut offers,
            &table(profession, current),
            2,
            &mut rng,
            villager_type,
        );
        if current == level {
            return offers.split_off(before);
        }
    }
    Vec::new()
}

/// [`trades_for_type`] pour un villageois de type `plains`.
pub fn trades_for(profession: Profession, level: u8, seed: u64) -> Vec<TradeOffer> {
    trades_for_type(profession, level, seed, "plains")
}

/// Offres d'un marchand errant (`WanderingTrader.updateTrades`) : 5 listings
/// du niveau 1 puis 1 listing tiré du niveau 2. `level` est ignoré (le
/// marchand errant n'a pas de progression).
pub fn wandering_trader_trades(seed: u64) -> Vec<TradeOffer> {
    let mut rng = Rng::new(seed ^ 0x5741_4E44_4552_494E);
    let mut offers = Vec::new();
    add_offers_from_listings(&mut offers, &wandering_table_1(), 5, &mut rng, "plains");
    let level2 = wandering_table_2();
    if !level2.is_empty() {
        let index = rng.next_bounded(level2.len());
        if let Some(offer) = make_offer(&level2[index], &mut rng, "plains") {
            offers.push(offer);
        }
    }
    offers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(
            crate::minecraft_data::init(),
            "données Prismarine requises pour résoudre les item ids"
        );
    }

    fn item(name: &str) -> u16 {
        crate::minecraft_data::item_id_u16(name).expect("item Vanilla présent")
    }

    fn stack_of(name: &str, count: u8) -> ItemStack {
        ItemStack::new_item(item(name), count)
    }

    fn short_i32(tag: Option<&Tag>) -> Option<i32> {
        match tag {
            Some(Tag::Short(v)) => Some(i32::from(*v)),
            Some(Tag::Int(v)) => Some(*v),
            _ => None,
        }
    }

    #[test]
    fn professions_are_complete_and_roundtrip() {
        assert_eq!(Profession::ALL.len(), 15);
        for p in Profession::ALL {
            assert_eq!(Profession::from_id(p.id()), Some(p), "{}", p.id());
        }
        assert_eq!(Profession::from_id("inconnu"), None);
        assert_eq!(Profession::from_id("none"), Some(Profession::None));
        assert!(!Profession::Nitwit.has_trades());
        assert!(!Profession::None.has_trades());
        assert!(Profession::Farmer.has_trades());
    }

    /// Nombre d'offres cumulées au niveau 5 (2 par niveau, ou moins quand la
    /// table Vanilla ne contient qu'un listing).
    fn expected_total(profession: Profession) -> usize {
        (1..=MAX_LEVEL)
            .map(|level| table(profession, level).len().min(2))
            .sum()
    }

    /// Vérification exhaustive des **nombres de listings** de
    /// `VillagerTrades.TRADES` (1.20.1) par métier et par niveau (comptage
    /// direct des `new VillagerTrades.<Type>` dans la source Java).
    #[test]
    fn vanilla_1_20_1_listing_counts_per_level() {
        data();
        let expected: [(&str, [usize; 5]); 13] = [
            ("farmer", [5, 3, 2, 7, 2]),
            ("fisherman", [4, 3, 2, 1, 2]),
            ("shepherd", [5, 37, 21, 22, 1]),
            ("fletcher", [3, 2, 2, 2, 3]),
            ("librarian", [3, 3, 3, 4, 1]),
            ("cartographer", [2, 2, 2, 17, 1]),
            ("cleric", [2, 2, 2, 3, 2]),
            ("armorer", [5, 4, 5, 2, 2]),
            ("weaponsmith", [3, 2, 1, 2, 1]),
            ("toolsmith", [5, 2, 5, 3, 1]),
            ("butcher", [4, 3, 2, 1, 1]),
            ("leatherworker", [3, 3, 2, 2, 2]),
            ("mason", [2, 2, 7, 33, 2]),
        ];
        for (name, counts) in expected {
            let p = Profession::from_id(name).expect(name);
            for (level, count) in (1..=MAX_LEVEL as u8).zip(counts) {
                assert_eq!(
                    table(p, level).len(),
                    count,
                    "{name} niveau {level}"
                );
            }
        }
        assert!(table(Profession::Nitwit, 1).is_empty());
        assert!(table(Profession::None, 1).is_empty());
    }

    #[test]
    fn tables_are_populated_and_complete() {
        data();
        // Toutes les professions Vanilla (hors Nitwit) ont des listings 1..5.
        for p in Profession::ALL {
            for level in 1..=MAX_LEVEL {
                let listings = table(p, level);
                if !p.has_trades() {
                    assert!(listings.is_empty(), "{} niveau {level}", p.id());
                } else {
                    assert!(!listings.is_empty(), "{} niveau {level}", p.id());
                }
            }
            let offers = trades_for(p, MAX_LEVEL, 42);
            if !p.has_trades() {
                assert!(offers.is_empty());
            } else {
                assert_eq!(
                    offers.len(),
                    expected_total(p),
                    "{} : total d'offres au niveau 5",
                    p.id()
                );
                assert!(offers.len() >= 8 && offers.len() <= 10);
            }
        }
    }

    #[test]
    fn every_generated_offer_resolves_and_has_vanilla_parameters() {
        data();
        for p in Profession::ALL {
            for level in 1..=MAX_LEVEL {
                for o in trades_for(p, level, 1234) {
                    assert!(!o.buy.is_empty(), "{} achat vide", p.id());
                    assert!(!o.sell.is_empty(), "{} vente vide", p.id());
                    assert!(o.buy.count > 0 && o.sell.count > 0);
                    if let Some(b2) = o.buy2 {
                        assert!(!b2.is_empty());
                    }
                    assert!(o.max_uses > 0);
                    assert!(o.xp > 0, "{} xp nul", p.id());
                    assert!(o.reward_exp);
                    assert_eq!(o.demand, 0);
                    assert_eq!(o.special_price, 0);
                    assert!(
                        o.price_multiplier == 0.05 || o.price_multiplier == 0.2,
                        "{} multiplicateur {}",
                        p.id(),
                        o.price_multiplier
                    );
                }
            }
        }
    }

    /// Les niveaux inférieurs restent identiques quand on monte (accumulation).
    #[test]
    fn levels_accumulate_without_changing_lower_offers() {
        data();
        for p in Profession::ALL {
            let mut previous = trades_for(p, 1, 77);
            for level in 2..=MAX_LEVEL {
                let current = trades_for(p, level, 77);
                assert_eq!(&current[..previous.len()], previous.as_slice());
                assert_eq!(
                    current.len() - previous.len(),
                    table(p, level).len().min(2)
                );
                previous = current;
            }
        }
    }

    /// Niveau 1 du fermier : exactement 2 des 5 listings Vanilla, sans doublon.
    #[test]
    fn farmer_level_1_is_two_distinct_vanilla_listings() {
        data();
        let offers = trades_for(Profession::Farmer, 1, 0xDEAD_BEEF);
        assert_eq!(offers.len(), 2);
        let known = [
            (stack_of("wheat", 20), stack_of("emerald", 1), 16, 2),
            (stack_of("potato", 26), stack_of("emerald", 1), 16, 2),
            (stack_of("carrot", 22), stack_of("emerald", 1), 16, 2),
            (stack_of("beetroot", 15), stack_of("emerald", 1), 16, 2),
            (stack_of("emerald", 1), stack_of("bread", 6), 16, 1),
        ];
        for o in &offers {
            assert!(
                known.iter().any(|(buy, sell, uses, xp)| o.buy == *buy
                    && o.sell == *sell
                    && o.max_uses == *uses
                    && o.xp == *xp),
                "offre fermier inconnue : {:?}",
                o
            );
        }
        assert_ne!(offers[0].buy, offers[1].buy);
        // Une autre graine peut choisir d'autres listings.
        let other = trades_for(Profession::Farmer, 1, 0xDEAD_BEF0);
        assert_eq!(other.len(), 2);
    }

    #[test]
    fn special_listing_variants_are_present() {
        // Farmer 4 : six ragoûts distincts ; Fletcher 5 : flèches teintées ;
        // Librarian 1 : livre enchanté ; Fisherman 5 : bateau par type ;
        // Cartographer 2/3 : cartes au trésor (monument / manoir).
        let has = |listings: &[Listing], test: fn(&Listing) -> bool| listings.iter().any(test);
        let stews: Vec<_> = table(Profession::Farmer, 4)
            .into_iter()
            .filter_map(|l| match l {
                Listing::Stew {
                    effect_id,
                    duration,
                    xp,
                } => Some((effect_id, duration, xp)),
                _ => None,
            })
            .collect();
        assert_eq!(
            stews,
            vec![
                (16, 100, 15),
                (8, 160, 15),
                (18, 140, 15),
                (15, 120, 15),
                (19, 280, 15),
                (23, 7, 15),
            ]
        );
        assert!(has(&table(Profession::Fletcher, 5), |l| matches!(
            l,
            Listing::TippedArrow { .. }
        )));
        assert!(has(&table(Profession::Librarian, 1), |l| matches!(
            l,
            Listing::EnchantedBook { .. }
        )));
        assert!(has(&table(Profession::Fisherman, 5), |l| matches!(
            l,
            Listing::VillagerTypeBoat { .. }
        )));
        assert!(has(&table(Profession::Cartographer, 2), |l| matches!(
            l,
            Listing::TreasureMap {
                cost: 13,
                kind: TreasureMapKind::OceanExplorer,
                uses: 12,
                xp: 5,
            }
        )));
        assert!(has(&table(Profession::Cartographer, 3), |l| matches!(
            l,
            Listing::TreasureMap {
                cost: 14,
                kind: TreasureMapKind::WoodlandExplorer,
                uses: 12,
                xp: 10,
            }
        )));
        assert!(has(&table(Profession::Leatherworker, 1), |l| matches!(
            l,
            Listing::DyedArmor {
                item: "leather_leggings" | "leather_chestplate",
                ..
            }
        )));
    }

    #[test]
    fn villager_type_selects_the_boat() {
        data();
        let desert = trades_for_type(Profession::Fisherman, 5, 5, "desert");
        assert!(desert.iter().any(|o| o.sell == stack_of("jungle_boat", 1)));
        let plains = trades_for_type(Profession::Fisherman, 5, 5, "plains");
        assert!(plains.iter().any(|o| o.sell == stack_of("oak_boat", 1)));
    }

    #[test]
    fn wandering_trader_has_five_plus_one_offers() {
        data();
        for seed in [0u64, 1, 42, 0xDEAD_BEEF] {
            let offers = wandering_trader_trades(seed);
            assert_eq!(offers.len(), 6, "seed {seed}");
            for o in &offers {
                assert!(!o.buy.is_empty() && !o.sell.is_empty());
                assert_eq!(o.price_multiplier, 0.05);
                assert_eq!(o.xp, 1);
            }
        }
        // Déterministe.
        assert_eq!(wandering_trader_trades(7), wandering_trader_trades(7));
    }

    #[test]
    fn offers_are_deterministic() {
        data();
        for p in Profession::ALL {
            for level in 1..=MAX_LEVEL {
                let a = trades_for(p, level, 0xDEAD_BEEF);
                let b = trades_for(p, level, 0xDEAD_BEEF);
                assert_eq!(a, b, "{} niveau {}", p.id(), level);
            }
        }
        assert_eq!(
            trades_for(Profession::Farmer, 0, 7),
            trades_for(Profession::Farmer, 1, 7)
        );
        assert_eq!(
            trades_for(Profession::Farmer, 99, 7),
            trades_for(Profession::Farmer, 5, 7)
        );
        // Deux graines différentes produisent des sélections différentes.
        assert_ne!(
            trades_for(Profession::Farmer, 5, 1),
            trades_for(Profession::Farmer, 5, 2)
        );
    }

    #[test]
    fn merchant_offer_cost_matches_get_cost_a() {
        data();
        let mut o = TradeOffer::new(
            stack_of("wheat", 20),
            None,
            stack_of("emerald", 1),
            16,
            2,
            0.05,
        );
        assert_eq!(o.cost_a_count(), 20);
        o.special_price = -2;
        assert_eq!(o.cost_a_count(), 18);
        // floor(20 * 3 * 0.05) = 3.
        o.special_price = 0;
        o.demand = 3;
        assert_eq!(o.cost_a_count(), 23);
        // Borne basse à 1.
        o.special_price = -100;
        assert_eq!(o.cost_a_count(), 1);
    }

    #[test]
    fn demand_updates_like_vanilla() {
        data();
        let mut o = TradeOffer::new(
            stack_of("paper", 24),
            None,
            stack_of("emerald", 1),
            12,
            2,
            0.05,
        );
        // demand + uses - (maxUses - uses) = 0 + 3 - (12-3) = -6.
        o.update_demand(3);
        assert_eq!(o.demand, -6);
        o.update_demand(12);
        assert_eq!(o.demand, 6);
    }

    /// `Offers.Recipes` : aller-retour complet (item taggué, `uses`, `demand`,
    /// `specialPrice`), champs inconnus préservés.
    #[test]
    fn merchant_offers_nbt_aller_retour_complet() {
        data();
        let recipe = Tag::Compound(vec![
            (
                "buy".to_string(),
                Tag::Compound(vec![
                    (
                        "id".to_string(),
                        Tag::String("minecraft:emerald".to_string()),
                    ),
                    ("Count".to_string(), Tag::Byte(3)),
                    (
                        "tag".to_string(),
                        Tag::Compound(vec![
                            ("Damage".to_string(), Tag::Int(2)),
                            (
                                "CustomBuy".to_string(),
                                Tag::String("gardé".to_string()),
                            ),
                        ]),
                    ),
                ]),
            ),
            (
                "sell".to_string(),
                Tag::Compound(vec![
                    (
                        "id".to_string(),
                        Tag::String("minecraft:enchanted_book".to_string()),
                    ),
                    ("Count".to_string(), Tag::Byte(1)),
                    (
                        "tag".to_string(),
                        Tag::Compound(vec![(
                            "Enchantments".to_string(),
                            Tag::List {
                                elem_type: 10,
                                items: vec![Tag::Compound(vec![
                                    (
                                        "id".to_string(),
                                        Tag::String("minecraft:mending".to_string()),
                                    ),
                                    ("lvl".to_string(), Tag::Short(1)),
                                ])],
                            },
                        )]),
                    ),
                ]),
            ),
            (
                "buyB".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:book".to_string())),
                    ("Count".to_string(), Tag::Byte(1)),
                ]),
            ),
            ("uses".to_string(), Tag::Int(2)),
            ("maxUses".to_string(), Tag::Int(12)),
            ("rewardExp".to_string(), Tag::Byte(0)),
            ("xp".to_string(), Tag::Int(5)),
            ("priceMultiplier".to_string(), Tag::Float(0.05)),
            ("specialPrice".to_string(), Tag::Int(-3)),
            ("demand".to_string(), Tag::Int(7)),
            (
                "FutureField".to_string(),
                Tag::String("inconnu".to_string()),
            ),
        ]);
        let offers = Tag::Compound(vec![(
            "Recipes".to_string(),
            Tag::List {
                elem_type: 10,
                items: vec![recipe],
            },
        )]);
        let parsed = parse_merchant_offers(&offers);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].uses, 2);
        let offer = &parsed[0].offer;
        let mut expected_buy = stack_of("emerald", 3);
        expected_buy.damage = 2;
        assert_eq!(offer.buy, expected_buy);
        assert_eq!(offer.sell, stack_of("enchanted_book", 1));
        assert_eq!(offer.buy2, Some(stack_of("book", 1)));
        assert_eq!(offer.max_uses, 12);
        assert_eq!(offer.xp, 5);
        assert!(!offer.reward_exp);
        assert!((offer.price_multiplier - 0.05).abs() < 1.0e-9);
        assert_eq!(offer.special_price, -3);
        assert_eq!(offer.demand, 7);
        assert_eq!(offer.buy.damage, 2);

        let out = merchant_offers_to_nbt(&[parsed[0].offer], &[parsed[0].uses], &[Some(parsed[0].raw.clone())]);
        let recipe = out.get("Recipes").and_then(Tag::as_list).unwrap()[0].clone();
        assert_eq!(recipe.get("uses").and_then(Tag::as_i32), Some(2));
        assert_eq!(recipe.get("maxUses").and_then(Tag::as_i32), Some(12));
        assert_eq!(recipe.get("specialPrice").and_then(Tag::as_i32), Some(-3));
        assert_eq!(recipe.get("demand").and_then(Tag::as_i32), Some(7));
        assert_eq!(recipe.get("rewardExp").and_then(Tag::as_i8), Some(0));
        assert!((recipe.get("priceMultiplier").and_then(|t| match t {
            Tag::Float(v) => Some(*v),
            _ => None,
        }).unwrap() - 0.05).abs() < 1.0e-9);
        assert_eq!(
            recipe.get("FutureField").and_then(Tag::as_str),
            Some("inconnu"),
            "champ de recette inconnu préservé"
        );
        let buy_tag = recipe
            .get("buy")
            .and_then(|t| t.get("tag"))
            .unwrap();
        assert_eq!(
            buy_tag.get("CustomBuy").and_then(Tag::as_str),
            Some("gardé"),
            "tag d'item inconnu préservé"
        );
        assert_eq!(buy_tag.get("Damage").and_then(Tag::as_i32), Some(2));
        assert_eq!(
            recipe
                .get("sell")
                .and_then(|t| t.get("tag"))
                .and_then(|t| t.get("Enchantments"))
                .and_then(Tag::as_list)
                .map(|l| l.len()),
            Some(1),
            "enchantements préservés"
        );
        // Relecture identique et sortie déterministe.
        assert_eq!(parse_merchant_offers(&out), parsed);
        let again = merchant_offers_to_nbt(
            &[parsed[0].offer],
            &[parsed[0].uses],
            &[Some(parsed[0].raw.clone())],
        );
        assert_eq!(again, out);
    }

    /// Valeurs par défaut exactes de `new MerchantOffer(CompoundTag)`.
    #[test]
    fn merchant_offer_defaults_match_vanilla() {
        let tag = Tag::Compound(vec![]);
        let offer = merchant_offer_from_nbt(&tag);
        assert!(offer.buy.is_empty() && offer.sell.is_empty());
        assert_eq!(offer.buy2, None);
        assert_eq!(offer.max_uses, 4);
        assert_eq!(offer.xp, 1);
        assert_eq!(offer.price_multiplier, 0.0);
        assert_eq!(offer.special_price, 0);
        assert_eq!(offer.demand, 0);
        assert!(offer.reward_exp);
    }

    /// `trades_added_at_level` est exactement le suffixe de `trades_for_type`.
    #[test]
    fn level_up_offers_are_the_cumulative_suffix() {
        data();
        for p in Profession::ALL {
            let mut accumulated = Vec::new();
            for level in 1..=MAX_LEVEL {
                let added = trades_added_at_level(p, level, 42, "plains");
                accumulated.extend(added.iter().copied());
                assert_eq!(
                    accumulated,
                    trades_for_type(p, level, 42, "plains"),
                    "{} niveau {level}",
                    p.id()
                );
                assert_eq!(
                    added,
                    trades_added_at_level(p, level, 42, "plains"),
                    "déterminisme {} niveau {level}",
                    p.id()
                );
            }
        }
    }

    #[test]
    fn villager_level_up_uses_cumulative_thresholds() {
        let mut v = VillagerData::new(Profession::Librarian);
        assert_eq!(v.level, 1);
        assert!(!v.can_level_up());
        assert!(!v.level_up());

        v.xp = 9;
        assert!(!v.can_level_up());
        v.xp = 10;
        assert!(v.can_level_up());
        assert!(v.level_up());
        assert_eq!(v.level, 2);
        assert_eq!(v.xp, 10);

        v.xp = 70;
        assert!(v.level_up());
        assert_eq!(v.level, 3);
        v.xp = 150;
        assert!(v.level_up());
        v.xp = 250;
        assert!(v.level_up());
        assert_eq!(v.level, MAX_LEVEL);
        assert!(!v.can_level_up());
        assert!(!v.level_up());
        assert_eq!(VillagerData::xp_to_next_level(MAX_LEVEL), None);
    }

    /// Ragoût suspect : les six listings du fermier 4 portent l'effet et la
    /// durée Vanilla dans `sell_tag`, `sell_meta` et le NBT `Effects` 1.20.1
    /// (`{EffectId: int, EffectDuration: int}`), exporté dans `sell.tag`.
    #[test]
    fn suspicious_stew_effets_et_nbt() {
        data();
        let expected = [
            (16, 100), // night_vision
            (8, 160),  // jump_boost
            (18, 140), // weakness
            (15, 120), // blindness
            (19, 280), // poison
            (23, 7),   // saturation
        ];
        let listings: Vec<Listing> = table(Profession::Farmer, 4)
            .into_iter()
            .filter(|l| matches!(l, Listing::Stew { .. }))
            .collect();
        assert_eq!(listings.len(), 6);

        for (index, listing) in listings.iter().enumerate() {
            let Listing::Stew {
                effect_id,
                duration,
                xp,
            } = *listing
            else {
                unreachable!()
            };
            assert_eq!((effect_id, duration), expected[index]);
            assert_eq!(xp, 15);

            let mut rng = Rng::new(11);
            let offer = make_offer(listing, &mut rng, "plains").expect("offre ragoût");
            assert_eq!(offer.buy, stack_of("emerald", 1));
            assert_eq!(offer.buy2, None);
            assert_eq!(offer.sell, stack_of("suspicious_stew", 1));
            assert_eq!(offer.max_uses, 12);
            assert_eq!(offer.xp, 15);
            assert_eq!(offer.price_multiplier, 0.05);
            assert_eq!(
                offer.sell_tag,
                TradeSellTag::SuspiciousStew {
                    effect_id,
                    duration
                }
            );

            let meta = offer.sell_meta().expect("ItemMeta du ragoût");
            assert_eq!(
                meta.stew_effects,
                vec![StewEffect {
                    effect_id,
                    duration
                }]
            );
            let tag = offer.sell_tag_nbt().expect("tag NBT du ragoût");
            let effects = tag
                .get("Effects")
                .and_then(Tag::as_list)
                .expect("liste Effects");
            assert_eq!(effects.len(), 1);
            assert_eq!(
                effects[0].get("EffectId").and_then(Tag::as_i32),
                Some(effect_id)
            );
            assert_eq!(
                effects[0].get("EffectDuration").and_then(Tag::as_i32),
                Some(duration)
            );
            assert_eq!(ItemMeta::from_nbt(&tag), meta);

            let recipe = merchant_offer_to_nbt(&offer, 0, None);
            let sell = recipe.get("sell").expect("sell");
            assert_eq!(
                sell.get("id").and_then(Tag::as_str),
                Some("minecraft:suspicious_stew")
            );
            assert_eq!(
                sell.get("tag")
                    .and_then(|t| t.get("Effects"))
                    .and_then(Tag::as_list)
                    .map(|items| items.len()),
                Some(1),
                "sell.tag.Effects écrit par MerchantOffer.createTag"
            );
            let parsed = merchant_offer_from_nbt(&recipe);
            assert_eq!(parsed.sell_tag, offer.sell_tag);
            assert_eq!(parsed.sell, offer.sell);
        }

        // Les offres du niveau 4 issues de `trades_for` portent bien l'effet.
        for offer in trades_for(Profession::Farmer, 4, 0x1234) {
            if offer.sell == stack_of("suspicious_stew", 1) {
                assert!(matches!(
                    offer.sell_tag,
                    TradeSellTag::SuspiciousStew { .. }
                ));
            }
        }
    }

    /// Teinture d'armure : formule exacte de `DyeableLeatherItem.dyeArmor`
    /// (couleurs diffuses `DyeColor`, conversions float→int), tirages RNG de
    /// `DyedArmorForEmeralds` (`nextInt(16)`, `nextFloat() > 0.7`,
    /// `nextFloat() > 0.8`) et cheval (non teint, sans tirage).
    #[test]
    fn dyed_armor_couleurs_et_tirage() {
        data();
        assert_eq!(dye_armor_color(&[0]), 16_383_998);
        assert_eq!(dye_armor_color(&[14]), 11_546_150);
        assert_eq!(dye_armor_color(&[15]), 1_908_001);
        assert_eq!(dye_armor_color(&[14, 4]), 0xD78331);
        assert_eq!(dye_armor_color(&[0, 15, 11]), 0x707598);
        assert_eq!(dye_armor_color(&[1, 2, 3]), 0xDEA9BF);

        let listing = Listing::DyedArmor {
            item: "leather_helmet",
            value: 5,
            uses: 12,
            xp: 5,
        };
        let mut rng = Rng::new(42);
        let offer = make_offer(&listing, &mut rng, "plains").expect("offre armure");
        let mut reference = Rng::new(42);
        let mut dyes = vec![reference.next_i32(16) as u8];
        if reference.next_f32() > 0.7 {
            dyes.push(reference.next_i32(16) as u8);
        }
        if reference.next_f32() > 0.8 {
            dyes.push(reference.next_i32(16) as u8);
        }
        let expected_color = dye_armor_color(&dyes);
        assert_eq!(
            rng.next_u64(),
            reference.next_u64(),
            "ordre des tirages DyedArmorForEmeralds"
        );
        assert_eq!(offer.buy, stack_of("emerald", 5));
        assert_eq!(offer.buy2, None);
        assert_eq!(offer.sell, stack_of("leather_helmet", 1));
        assert_eq!(offer.max_uses, 12);
        assert_eq!(offer.xp, 5);
        assert_eq!(offer.price_multiplier, 0.2);
        assert_eq!(
            offer.sell_tag,
            TradeSellTag::DyedArmor {
                color: expected_color
            }
        );

        let meta = offer.sell_meta().expect("ItemMeta teinté");
        assert_eq!(meta.display_color, Some(expected_color));
        let tag = offer.sell_tag_nbt().expect("tag teinté");
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("color"))
                .and_then(Tag::as_i32),
            Some(expected_color)
        );
        assert_eq!(ItemMeta::from_nbt(&tag), meta);
        let recipe = merchant_offer_to_nbt(&offer, 0, None);
        assert_eq!(
            recipe
                .get("sell")
                .and_then(|s| s.get("tag"))
                .and_then(|t| t.get("display"))
                .and_then(|d| d.get("color"))
                .and_then(Tag::as_i32),
            Some(expected_color)
        );
        assert_eq!(merchant_offer_from_nbt(&recipe).sell_tag, offer.sell_tag);

        // `DyeableHorseArmorItem` n'est pas un `DyeableArmorItem` : pas de
        // teinture et aucun tirage consommé.
        let horse = Listing::DyedArmor {
            item: "leather_horse_armor",
            value: 6,
            uses: 12,
            xp: 15,
        };
        let mut rng_a = Rng::new(7);
        let mut rng_b = Rng::new(7);
        let horse_offer = make_offer(&horse, &mut rng_a, "plains").expect("offre cheval");
        assert_eq!(horse_offer.sell_tag, TradeSellTag::None);
        assert_eq!(horse_offer.sell_meta(), None);
        assert_eq!(horse_offer.sell_tag_nbt(), None);
        assert_eq!(
            rng_a.next_u64(),
            rng_b.next_u64(),
            "aucun tirage pour leather_horse_armor"
        );

        // Toutes les pieces de cuir vendues par le marchand portent une teinte.
        for offer in trades_for(Profession::Leatherworker, 5, 99) {
            let name = crate::minecraft_data::item_name_by_id(offer.sell.id as u32).unwrap_or("");
            if is_dyeable_armor_item(name) {
                assert!(
                    matches!(offer.sell_tag, TradeSellTag::DyedArmor { .. }),
                    "{name} doit être teint"
                );
            }
        }
    }

    /// Carte au trésor : destination/décoration Vanilla, `Decorations` +
    /// `display.Name`/`MapColor` via `treasure_map_tag`, export NBT et
    /// relecture. La recherche de structure monde reste hors module pur.
    #[test]
    fn treasure_map_destination_decorations_et_nbt() {
        data();
        assert_eq!(
            TreasureMapKind::OceanExplorer.destination_tag(),
            "minecraft:on_ocean_explorer_maps"
        );
        assert_eq!(
            TreasureMapKind::WoodlandExplorer.destination_tag(),
            "minecraft:on_woodland_explorer_maps"
        );
        assert_eq!(
            TreasureMapKind::OceanExplorer.display_name(),
            "filled_map.monument"
        );
        assert_eq!(
            TreasureMapKind::WoodlandExplorer.display_name(),
            "filled_map.mansion"
        );
        assert_eq!(
            TreasureMapKind::OceanExplorer.decoration(),
            MapDecorationType::Monument
        );
        assert_eq!(
            TreasureMapKind::WoodlandExplorer.decoration(),
            MapDecorationType::Mansion
        );
        assert_eq!(TreasureMapKind::OceanExplorer.map_color(), Some(3_830_373));
        assert_eq!(
            TreasureMapKind::WoodlandExplorer.map_color(),
            Some(5_393_476)
        );

        let ocean_listing = table(Profession::Cartographer, 2)
            .into_iter()
            .find(|l| {
                matches!(
                    l,
                    Listing::TreasureMap {
                        kind: TreasureMapKind::OceanExplorer,
                        ..
                    }
                )
            })
            .expect("listing océan");
        let mut rng = Rng::new(3);
        let offer = make_offer(&ocean_listing, &mut rng, "plains").expect("offre carte");
        assert_eq!(offer.buy, stack_of("emerald", 13));
        assert_eq!(offer.buy2, Some(stack_of("compass", 1)));
        assert_eq!(offer.sell, stack_of("filled_map", 1));
        assert_eq!(offer.max_uses, 12);
        assert_eq!(offer.xp, 5);
        assert_eq!(offer.price_multiplier, 0.2);
        assert_eq!(
            offer.sell_tag,
            TradeSellTag::TreasureMap {
                kind: TreasureMapKind::OceanExplorer,
                map_id: None,
                target_x: None,
                target_z: None,
            }
        );
        // Sans cible monde, pas de tag `map`/`Decorations`.
        assert_eq!(offer.sell_tag_nbt(), None);
        assert_eq!(offer.sell_meta(), None);

        let mut targeted = offer;
        assert!(targeted.set_treasure_target(7, 1234, -567));
        let tag = targeted.sell_tag_nbt().expect("tag carte");
        assert_eq!(tag.get("map").and_then(Tag::as_i32), Some(7));
        let decorations = tag
            .get("Decorations")
            .and_then(Tag::as_list)
            .expect("Decorations");
        assert_eq!(decorations.len(), 1);
        assert_eq!(decorations[0].get("type").and_then(Tag::as_i8), Some(9));
        assert_eq!(
            decorations[0].get("id").and_then(Tag::as_str),
            Some("+")
        );
        assert!(matches!(
            decorations[0].get("x"),
            Some(Tag::Double(v)) if *v == 1234.0
        ));
        assert!(matches!(
            decorations[0].get("z"),
            Some(Tag::Double(v)) if *v == -567.0
        ));
        assert!(matches!(
            decorations[0].get("rot"),
            Some(Tag::Double(v)) if *v == 180.0
        ));
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("MapColor"))
                .and_then(Tag::as_i32),
            Some(3_830_373)
        );
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("Name"))
                .and_then(Tag::as_str),
            Some("{\"translate\":\"filled_map.monument\"}")
        );
        assert_eq!(targeted.sell_meta().unwrap().map_id, Some(7));

        let recipe = merchant_offer_to_nbt(&targeted, 0, None);
        assert_eq!(
            recipe.get("sell").and_then(|s| s.get("tag")),
            Some(&tag),
            "le tag carte est écrit dans sell.tag"
        );
        let parsed = merchant_offer_from_nbt(&recipe);
        assert_eq!(parsed.sell_tag, targeted.sell_tag);
        assert_eq!(parsed, targeted);
        let offers = merchant_offers_to_nbt(&[targeted], &[1], &[None]);
        let reparsed = parse_merchant_offers(&offers);
        assert_eq!(reparsed.len(), 1);
        assert_eq!(reparsed[0].offer, targeted);
        assert_eq!(reparsed[0].uses, 1);

        // Carte de manoir (cartographe 3).
        let woodland_listing = table(Profession::Cartographer, 3)
            .into_iter()
            .find(|l| {
                matches!(
                    l,
                    Listing::TreasureMap {
                        kind: TreasureMapKind::WoodlandExplorer,
                        ..
                    }
                )
            })
            .expect("listing manoir");
        let woodland = make_offer(&woodland_listing, &mut Rng::new(3), "plains")
            .expect("offre manoir")
            .with_treasure_target(12, -90, 300);
        assert_eq!(woodland.buy, stack_of("emerald", 14));
        assert_eq!(woodland.xp, 10);
        let tag = woodland.sell_tag_nbt().expect("tag manoir");
        let decoration = &tag.get("Decorations").and_then(Tag::as_list).unwrap()[0];
        assert_eq!(decoration.get("type").and_then(Tag::as_i8), Some(8));
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("MapColor"))
                .and_then(Tag::as_i32),
            Some(5_393_476)
        );
        assert_eq!(
            tag.get("display")
                .and_then(|d| d.get("Name"))
                .and_then(Tag::as_str),
            Some("{\"translate\":\"filled_map.mansion\"}")
        );
        assert_eq!(
            merchant_offer_from_nbt(&merchant_offer_to_nbt(&woodland, 0, None)).sell_tag,
            woodland.sell_tag
        );

        // `MapItemSavedData.tickCarriedBy` lit `Decorations` du tag d'item et
        // ajoute la décoration au `MapItemSavedData` (si l'id est absent).
        let mut data = crate::world::map::MapItemSavedData::create_fresh(
            1234.0,
            -567.0,
            2,
            true,
            true,
            crate::world::dimension_key::DimensionKey::OVERWORLD,
        );
        apply_map_decorations(&mut data, &targeted.sell_tag_nbt().unwrap());
        let decoration = data.decorations.get("+").expect("décoration +");
        assert_eq!(decoration.kind, MapDecorationType::Monument);
        assert_eq!((decoration.x, decoration.y, decoration.rot), (9, -123, 8));
        // Déjà présente : `containsKey(id)` empêche tout doublon.
        data.decorations
            .get_mut("+")
            .unwrap()
            .name = Some("modifié".to_string());
        apply_map_decorations(&mut data, &targeted.sell_tag_nbt().unwrap());
        assert_eq!(
            data.decorations.get("+").unwrap().name.as_deref(),
            Some("modifié")
        );

        // `add_target_decoration` ajoute à une liste existante, préserve
        // `display` et n'ajoute `MapColor` que si la décoration en a une.
        let mut existing = Tag::Compound(vec![
            (
                "Decorations".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: vec![Tag::Compound(vec![(
                        "id".to_string(),
                        Tag::String("ancien".to_string()),
                    )])],
                },
            ),
            (
                "display".to_string(),
                Tag::Compound(vec![(
                    "Name".to_string(),
                    Tag::String("garde".to_string()),
                )]),
            ),
        ]);
        add_target_decoration(&mut existing, MapDecorationType::Monument, 5, 6);
        let list = existing
            .get("Decorations")
            .and_then(Tag::as_list)
            .unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(
            existing
                .get("display")
                .and_then(|d| d.get("Name"))
                .and_then(Tag::as_str),
            Some("garde")
        );
        assert_eq!(
            existing
                .get("display")
                .and_then(|d| d.get("MapColor"))
                .and_then(Tag::as_i32),
            Some(3_830_373)
        );
        let mut no_color = Tag::Compound(Vec::new());
        add_target_decoration(&mut no_color, MapDecorationType::TargetX, 1, 2);
        assert!(no_color.get("display").is_none());
        assert_eq!(
            no_color
                .get("Decorations")
                .and_then(Tag::as_list)
                .map(|items| items.len()),
            Some(1)
        );
    }

    /// Tags NBT arbitraires d'une pile : `item_stack_meta_from_nbt` /
    /// `item_stack_to_nbt_with_meta` ; un tag brut importé reste préservé à
    /// l'export d'une offre (clés inconnues comprises).
    #[test]
    fn tags_nbt_des_piles_et_export_offre() {
        data();
        let mut meta = ItemMeta::default();
        meta.custom_name = Some("Carte nommée".to_string());
        let raw_item = Tag::Compound(vec![
            ("id".to_string(), Tag::String("minecraft:paper".to_string())),
            ("Count".to_string(), Tag::Byte(2)),
            (
                "tag".to_string(),
                Tag::Compound(vec![("Inconnu".to_string(), Tag::Int(5))]),
            ),
        ]);
        let written = item_stack_to_nbt_with_meta(
            &stack_of("paper", 2),
            Some(&meta),
            Some(&raw_item),
        );
        assert_eq!(
            written
                .get("tag")
                .and_then(|t| t.get("Inconnu"))
                .and_then(Tag::as_i32),
            Some(5),
            "clé inconnue préservée"
        );
        assert!(written
            .get("tag")
            .and_then(|t| t.get("display"))
            .and_then(|d| d.get("Name"))
            .and_then(Tag::as_str)
            .is_some_and(|n| n.contains("Carte nommée")));
        let parsed_meta = item_stack_meta_from_nbt(&written).expect("ItemMeta relu");
        assert_eq!(parsed_meta.custom_name.as_deref(), Some("Carte nommée"));

        // Offre importée : tag brut avec clé inconnue toujours réémis.
        let recipe = Tag::Compound(vec![
            (
                "buy".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:emerald".to_string())),
                    ("Count".to_string(), Tag::Byte(1)),
                ]),
            ),
            (
                "sell".to_string(),
                Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:diamond".to_string())),
                    ("Count".to_string(), Tag::Byte(1)),
                    (
                        "tag".to_string(),
                        Tag::Compound(vec![("CléInconnue".to_string(), Tag::String("x".to_string()))]),
                    ),
                ]),
            ),
        ]);
        let offer = merchant_offer_from_nbt(&recipe);
        let exported = merchant_offer_to_nbt(&offer, 3, Some(&recipe));
        assert_eq!(
            exported
                .get("sell")
                .and_then(|s| s.get("tag"))
                .and_then(|t| t.get("CléInconnue"))
                .and_then(Tag::as_str),
            Some("x")
        );
        assert_eq!(exported.get("uses").and_then(Tag::as_i32), Some(3));
    }

    /// `EnchantedItemForEmeralds` : enchantements réels du registre (niveau,
    /// applicabilité, compatibilité), prix `min(base + i, 64)`, NBT
    /// `Enchantments` relisible et aller-retour d'offre.
    #[test]
    fn enchanted_item_offres_reelles() {
        data();
        let listing = table(Profession::Fisherman, 3)
            .into_iter()
            .find(|l| matches!(l, Listing::EnchantedItem { .. }))
            .expect("EnchantedItemForEmeralds");
        let Listing::EnchantedItem {
            item,
            base_cost,
            uses,
            xp,
            multiplier,
        } = listing
        else {
            unreachable!()
        };
        let mut seen_enchants = std::collections::BTreeSet::new();
        for seed in 1u64..=24 {
            let mut rng = Rng::new(seed);
            let offer = make_offer(&listing, &mut rng, "plains").expect("offre");
            assert_eq!(offer.sell, stack_of(item, 1));
            assert_eq!(offer.max_uses, uses);
            assert_eq!(offer.xp, xp);
            assert_eq!(offer.price_multiplier, multiplier);
            let price = offer.buy.count as i32;
            assert!(
                price >= base_cost as i32 + 5 && price <= (base_cost as i32 + 19).min(64),
                "prix {price} hors [base+5, min(base+19, 64)]"
            );
            let TradeSellTag::Enchantments { entries, len } = offer.sell_tag else {
                panic!("enchantements attendus");
            };
            assert!(len > 0, "item enchanté");
            let mut ids = std::collections::BTreeSet::new();
            for e in &entries[..len as usize] {
                let id = e.id().expect("enchantement du registre");
                assert!(ids.insert(id), "pas de doublon {id}");
                assert!(
                    crate::minecraft_data::can_enchant(item, id),
                    "{id} inapplicable à {item}"
                );
                assert!(e.level() >= 1 && e.level() <= crate::minecraft_data::max_level(id));
                seen_enchants.insert(id);
            }
            // Compatibilité mutuelle (`EnchantmentHelper.selectEnchantment`).
            for (i, a) in entries[..len as usize].iter().enumerate() {
                for b in entries[..len as usize].iter().skip(i + 1) {
                    let (a, b) = (a.id().unwrap(), b.id().unwrap());
                    assert!(
                        super::super::enchant::are_compatible(a, b),
                        "{a} et {b} exclusifs"
                    );
                }
            }
            let meta = offer.sell_meta().expect("ItemMeta enchanté");
            assert_eq!(meta.enchantments.len(), len as usize);
            assert_eq!(meta.enchantments[0].id, entries[0].id().unwrap());
            assert_eq!(meta.enchantments[0].level, entries[0].level());
            let tag = offer.sell_tag_nbt().expect("tag Enchantments");
            let list = tag.get("Enchantments").and_then(Tag::as_list).expect("liste");
            assert_eq!(list.len(), len as usize);
            assert_eq!(
                list[0].get("id").and_then(Tag::as_str),
                Some(format!("minecraft:{}", entries[0].id().unwrap()).as_str())
            );
            assert_eq!(short_i32(list[0].get("lvl")), Some(entries[0].level()));
            let recipe = merchant_offer_to_nbt(&offer, 0, None);
            let parsed = merchant_offer_from_nbt(&recipe);
            assert_eq!(parsed.sell_tag, offer.sell_tag);
            assert_eq!(parsed.sell, offer.sell);
        }
        assert!(
            seen_enchants.len() > 1,
            "plusieurs enchantements tirés selon les graines"
        );
        // Toutes les offres générées des métiers restent cohérentes.
        for p in [
            Profession::Fisherman,
            Profession::Fletcher,
            Profession::Armorer,
            Profession::Weaponsmith,
            Profession::Toolsmith,
        ] {
            for offer in trades_for(p, MAX_LEVEL, 0xABCDEF) {
                if let TradeSellTag::Enchantments { entries, len } = offer.sell_tag {
                    assert!(len > 0);
                    for e in &entries[..len as usize] {
                        assert!(e.id().is_some());
                    }
                }
            }
        }
    }

    /// `EnchantBookForEmeralds` : un enchantement **tradeable** réel, niveau
    /// `1..=max`, prix Vanilla (×2 trésor, plafond 64), NBT
    /// `StoredEnchantments` et aller-retour d'offre.
    #[test]
    fn enchanted_book_offre_reelle_et_nbt() {
        data();
        let listing = table(Profession::Librarian, 2)
            .into_iter()
            .find(|l| matches!(l, Listing::EnchantedBook { .. }))
            .expect("EnchantBookForEmeralds");
        let mut seen_treasure = false;
        let mut seen_normal = false;
        for seed in 1u64..=80 {
            let mut rng = Rng::new(seed * 17 + 3);
            let offer = make_offer(&listing, &mut rng, "plains").expect("offre livre");
            assert_eq!(offer.buy2, Some(stack_of("book", 1)));
            assert_eq!(offer.sell, stack_of("enchanted_book", 1));
            assert_eq!(offer.max_uses, 12);
            assert_eq!(offer.xp, 5);
            assert_eq!(offer.price_multiplier, 0.2);
            assert!((1..=64).contains(&offer.buy.count));
            let TradeSellTag::EnchantedBook { enchantment } = offer.sell_tag else {
                panic!("EnchantedBook attendu");
            };
            let id = enchantment.id().expect("id registre");
            let ench = super::super::enchant::enchantment(id).unwrap();
            assert!(ench.tradeable, "{id} non tradeable");
            assert!(enchantment.level() >= 1 && enchantment.level() <= ench.max_level);
            if ench.is_treasure {
                seen_treasure = true;
            } else {
                seen_normal = true;
            }
            let meta = offer.sell_meta().expect("ItemMeta livre");
            assert_eq!(meta.enchantments.len(), 1);
            assert_eq!(meta.enchantments[0].id, id);
            assert_eq!(meta.enchantments[0].level, enchantment.level());
            let tag = offer.sell_tag_nbt().expect("tag StoredEnchantments");
            let list = tag
                .get("StoredEnchantments")
                .and_then(Tag::as_list)
                .expect("StoredEnchantments");
            assert_eq!(list.len(), 1);
            assert_eq!(
                list[0].get("id").and_then(Tag::as_str),
                Some(format!("minecraft:{id}").as_str())
            );
            assert_eq!(
                short_i32(list[0].get("lvl")),
                Some(enchantment.level())
            );
            let recipe = merchant_offer_to_nbt(&offer, 0, None);
            assert_eq!(
                recipe
                    .get("sell")
                    .and_then(|s| s.get("tag"))
                    .and_then(|t| t.get("StoredEnchantments"))
                    .and_then(Tag::as_list)
                    .map(|l| l.len()),
                Some(1),
                "sell.tag.StoredEnchantments écrit"
            );
            let parsed = merchant_offer_from_nbt(&recipe);
            assert_eq!(parsed.sell_tag, offer.sell_tag);
            assert_eq!(parsed, offer);
        }
        assert!(seen_normal, "enchantements normaux échantillonnés");
        assert!(seen_treasure, "enchantements trésor (×2) échantillonnés");
    }

    /// `TippedArrowForItemsAndEmeralds` : une flèche teintée avec une potion
    /// brassable à effets (jamais eau/base/luck), tag `Potion` + `ItemMeta`.
    #[test]
    fn tipped_arrow_potion_reelle() {
        data();
        let listing = table(Profession::Fletcher, 5)
            .into_iter()
            .find(|l| matches!(l, Listing::TippedArrow { .. }))
            .expect("TippedArrowForItemsAndEmeralds");
        let mut seen = std::collections::BTreeSet::new();
        for seed in 1u64..=60 {
            let mut rng = Rng::new(seed);
            let offer = make_offer(&listing, &mut rng, "plains").expect("offre flèches");
            assert_eq!(offer.buy, stack_of("emerald", 2));
            assert_eq!(offer.buy2, Some(stack_of("arrow", 5)));
            assert_eq!(offer.sell, stack_of("tipped_arrow", 5));
            assert_eq!(offer.max_uses, 12);
            assert_eq!(offer.xp, 30);
            assert_eq!(offer.price_multiplier, 0.05);
            let TradeSellTag::TippedArrow { potion } = offer.sell_tag else {
                panic!("TippedArrow attendu");
            };
            assert!(TIPPED_ARROW_POTIONS.contains(&potion));
            assert!(
                !matches!(
                    potion,
                    "water" | "mundane" | "thick" | "awkward" | "luck" | "empty"
                ),
                "potion non éligible {potion}"
            );
            assert!(
                !crate::minecraft_data::potion_base_effects(potion)
                    .unwrap_or_default()
                    .is_empty()
            );
            seen.insert(potion);
            let meta = offer.sell_meta().expect("ItemMeta flèche");
            assert_eq!(meta.potion.as_deref(), Some(potion));
            let tag = offer.sell_tag_nbt().expect("tag Potion");
            assert_eq!(
                tag.get("Potion").and_then(Tag::as_str),
                Some(format!("minecraft:{potion}").as_str())
            );
            let recipe = merchant_offer_to_nbt(&offer, 0, None);
            let parsed = merchant_offer_from_nbt(&recipe);
            assert_eq!(parsed.sell_tag, offer.sell_tag);
            assert_eq!(parsed, offer);
        }
        assert!(seen.len() >= 3, "plusieurs potions tirées : {:?}", seen);
        assert_eq!(TIPPED_ARROW_POTIONS.len(), 37);
        assert!(vanilla_potion_name("minecraft:luck") == Some("luck"));
        assert!(vanilla_potion_name("inconnue").is_none());
    }

    /// Cartographe : carte au trésor avec cible résolue (`map_id` + cible),
    /// `sell_meta` porte `map_id` et le nom traduit, `Decorations` NBT.
    #[test]
    fn treasure_map_cible_et_affichage() {
        data();
        let offer = trades_for(Profession::Cartographer, 3, 7)
            .into_iter()
            .find(|o| matches!(o.sell_tag, TradeSellTag::TreasureMap { .. }))
            .unwrap_or_else(|| {
                make_offer(
                    &table(Profession::Cartographer, 3)
                        .into_iter()
                        .find(|l| matches!(l, Listing::TreasureMap { .. }))
                        .unwrap(),
                    &mut Rng::new(1),
                    "plains",
                )
                .unwrap()
            });
        let targeted = offer.with_treasure_target(5, 100, -200);
        let meta = targeted.sell_meta().expect("ItemMeta carte ciblée");
        assert_eq!(meta.map_id, Some(5));
        assert!(meta.custom_name.is_some());
        assert_eq!(
            targeted.sell_tag_nbt().and_then(|t| t.get("map").and_then(Tag::as_i32)),
            Some(5)
        );
        let parsed = merchant_offer_from_nbt(&merchant_offer_to_nbt(&targeted, 0, None));
        assert_eq!(parsed.sell_tag, targeted.sell_tag);
    }
}
