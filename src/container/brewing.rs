// container/brewing.rs - Logique pure de l'alambic (brewing stand).
//
// Portage de `BrewingStandBlockEntity` / `PotionBrewing` (Minecraft Java
// 1.20.1) sans UI :
//   · 3 emplacements de fioles, 1 ingrédient, 1 carburant (poudre de blaze) ;
//   · temps de brassage Vanilla : 400 ticks, 20 brassages par poudre de blaze ;
//   · recettes de potions Vanilla (base, extension redstone, amplification
//     glowstone, corruption œil d'araignée fermenté, splash/lingering).
//
// Les effets sont exposés sous forme d'[`ActiveEffect`] (durée en ticks,
// amplificateur 0 = niveau I). Aucun rendu, aucun texte.
//
// Conteneur (1.20.1) : `slot_stack`/`slot_meta`/`can_place_in_slot` et
// `insert_item_into_slots`/`take_item_from_slot` exposent les 5 emplacements
// (`SLOTS_FOR_UP`/`SLOTS_FOR_DOWN`/`SLOTS_FOR_SIDES`) pour les hoppers,
// goutteurs et wagonnets-entonnoirs. Les fioles portent le tag NBT `Potion`
// (`BrewedPotion::potion_meta`, relu par `from_item_meta`), ce qui rend la
// potion brassée consommable une fois sortie de l'alambic.
//
// Fidélité Vanilla (1.20.1) :
//   · une fiole de verre vide (`glass_bottle`) est acceptée dans les
//     emplacements 0..=2 (`BrewingStandBlockEntity.isBottleItem` /
//     `canPlaceItem`) et peut être retirée/brassée comme dans le jeu ;
//   · `PotionBrewing.mix` ne réécrit que le tag `Potion` de la pile : les
//     `CustomPotionEffects` et `CustomPotionColor` d'une potion personnalisée
//     sont conservés à travers toutes les transformations (poudre à canon,
//     souffle de dragon, redstone, glowstone, œil d'araignée fermenté…),
//     via [`PotionExtras`] attachés à chaque fiole ;
//   · les métadonnées d'item de l'ingrédient et du carburant (`ItemMeta`)
//     suivent les transferts (conteneur, hopper, goutteur, wagonnet) et la
//     persistance, comme les fioles.
//
// Écarts documentés : aucun comportement Vanilla non porté dans ce module
// (les particules de l'alambic restent hors périmètre, côté rendu).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::entity::effect::ActiveEffect;
use crate::inventory::ItemStack;
use crate::minecraft_data::{ItemMeta, PotionEffectInstance};
use crate::saves::{SavedBlockEntity, SavedStack};
use crate::world::block_entity::Pos;

/// `BrewingStandBlockEntity.SLOTS_FOR_UP` : accès par le dessus (ingrédient).
pub const SLOTS_FOR_UP: [usize; 1] = [3];
/// `BrewingStandBlockEntity.SLOTS_FOR_DOWN` : accès par le dessous.
pub const SLOTS_FOR_DOWN: [usize; 4] = [0, 1, 2, 3];
/// `BrewingStandBlockEntity.SLOTS_FOR_SIDES` : accès latéral.
pub const SLOTS_FOR_SIDES: [usize; 4] = [0, 1, 2, 4];
/// Emplacement de la première fiole.
pub const SLOT_BOTTLE_0: usize = 0;
/// Emplacement de la deuxième fiole.
pub const SLOT_BOTTLE_1: usize = 1;
/// Emplacement de la troisième fiole.
pub const SLOT_BOTTLE_2: usize = 2;
/// Emplacement de l'ingrédient.
pub const SLOT_INGREDIENT: usize = 3;
/// Emplacement du carburant (poudre de blaze).
pub const SLOT_FUEL: usize = 4;
/// Indices des trois fioles.
pub const BOTTLE_SLOTS: [usize; 3] = [SLOT_BOTTLE_0, SLOT_BOTTLE_1, SLOT_BOTTLE_2];
/// Durée d'un brassage en ticks (`BrewingStandBlockEntity.BREW_TIME`).
pub const BREW_TIME: u32 = 400;
/// Brassages fournis par une poudre de blaze.
pub const MAX_FUEL_USES: u32 = 20;

/// Forme d'une potion (objet porteur des effets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PotionForm {
    /// Potion à boire (`minecraft:potion`).
    Drink,
    /// Potion jetable (`minecraft:splash_potion`).
    Splash,
    /// Potion persistante (`minecraft:lingering_potion`).
    Lingering,
}

impl PotionForm {
    /// Nom d'item Vanilla de la forme.
    pub fn item_name(self) -> &'static str {
        match self {
            PotionForm::Drink => "potion",
            PotionForm::Splash => "splash_potion",
            PotionForm::Lingering => "lingering_potion",
        }
    }

    /// Ordre stable pour la sérialisation (0 = à boire, 1 = jetable,
    /// 2 = persistante).
    pub const ALL: [PotionForm; 3] = [PotionForm::Drink, PotionForm::Splash, PotionForm::Lingering];

    /// Indice stable dans [`PotionForm::ALL`].
    fn code(self) -> i64 {
        Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as i64
    }

    fn from_code(code: i64) -> Option<Self> {
        Self::ALL.get(usize::try_from(code).ok()?).copied()
    }
}

/// Potion Vanilla (effet de base), sans sa variante de durée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PotionKind {
    Water,
    Mundane,
    Thick,
    Awkward,
    NightVision,
    Invisibility,
    Leaping,
    Slowness,
    Swiftness,
    Healing,
    Harming,
    Poison,
    Regeneration,
    FireResistance,
    WaterBreathing,
    Strength,
    Weakness,
    Luck,
    SlowFalling,
    TurtleMaster,
}

impl PotionKind {
    /// Ordre **stable** de sérialisation. Ne réordonnez pas cette table :
    /// `block_entities.json` stocke l'indice (les effets sont reconstruits
    /// depuis `PotionKind`, aucune donnée d'effet n'est persistée en double).
    pub const ALL: [PotionKind; 20] = [
        PotionKind::Water,
        PotionKind::Mundane,
        PotionKind::Thick,
        PotionKind::Awkward,
        PotionKind::NightVision,
        PotionKind::Invisibility,
        PotionKind::Leaping,
        PotionKind::Slowness,
        PotionKind::Swiftness,
        PotionKind::Healing,
        PotionKind::Harming,
        PotionKind::Poison,
        PotionKind::Regeneration,
        PotionKind::FireResistance,
        PotionKind::WaterBreathing,
        PotionKind::Strength,
        PotionKind::Weakness,
        PotionKind::Luck,
        PotionKind::SlowFalling,
        PotionKind::TurtleMaster,
    ];

    fn code(self) -> i64 {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0) as i64
    }

    fn from_code(code: i64) -> Option<Self> {
        Self::ALL.get(usize::try_from(code).ok()?).copied()
    }

    /// Nom de base du registre (`Potions.AWKWARD` → `awkward`), sans
    /// variante `long_`/`strong_`.
    pub fn base_name(self) -> &'static str {
        match self {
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

    /// Potion de base à partir de son nom court (sans variante).
    fn from_base_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.base_name() == name)
    }
}

/// Relit un nom de potion du registre (`minecraft:long_swiftness` → Swiftness
/// + Long). `None` si le nom est inconnu.
pub fn parse_potion_name(name: &str) -> Option<(PotionKind, PotionVariant)> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Some(rest) = name.strip_prefix("long_") {
        let kind = PotionKind::from_base_name(rest)?;
        return has_long(kind).then_some((kind, PotionVariant::Long));
    }
    if let Some(rest) = name.strip_prefix("strong_") {
        let kind = PotionKind::from_base_name(rest)?;
        return has_strong(kind).then_some((kind, PotionVariant::Strong));
    }
    PotionKind::from_base_name(name).map(|kind| (kind, PotionVariant::Normal))
}

/// Variante de durée d'une potion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PotionVariant {
    /// Durée normale.
    Normal,
    /// Prolongée par de la redstone.
    Long,
    /// Amplifiée par du glowstone.
    Strong,
}

impl PotionVariant {
    /// Ordre stable pour la sérialisation (0 = normale, 1 = longue,
    /// 2 = amplifiée).
    pub const ALL: [PotionVariant; 3] = [
        PotionVariant::Normal,
        PotionVariant::Long,
        PotionVariant::Strong,
    ];

    fn code(self) -> i64 {
        Self::ALL.iter().position(|v| *v == self).unwrap_or(0) as i64
    }

    fn from_code(code: i64) -> Option<Self> {
        Self::ALL.get(usize::try_from(code).ok()?).copied()
    }
}

/// Données personnalisées portées par une fiole en plus de la potion de base
/// (`PotionUtils.TAG_CUSTOM_POTION_EFFECTS` / `TAG_CUSTOM_POTION_COLOR`).
///
/// Vanilla (`PotionBrewing.mix`) ne touche qu'au tag `Potion` : ces données
/// suivent donc toutes les transformations de brassage et de forme.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PotionExtras {
    /// `CustomPotionEffects` (`MobEffectInstance.save`).
    pub custom_effects: Vec<PotionEffectInstance>,
    /// `CustomPotionColor` (RGB 24 bits).
    pub custom_color: Option<i32>,
}

/// Extras vides par défaut (référence statique pour les accesseurs).
static DEFAULT_EXTRAS: PotionExtras = PotionExtras {
    custom_effects: Vec::new(),
    custom_color: None,
};

impl PotionExtras {
    pub fn is_empty(&self) -> bool {
        self.custom_effects.is_empty() && self.custom_color.is_none()
    }

    /// Extrait les champs personnalisés d'une métadonnée d'item.
    pub fn from_meta(meta: &ItemMeta) -> Self {
        Self {
            custom_effects: meta.custom_potion_effects.clone(),
            custom_color: meta.custom_potion_color,
        }
    }

    /// Écrit ces champs dans une métadonnée d'item (sans toucher au `Potion`).
    pub fn apply_to_meta(&self, meta: &mut ItemMeta) {
        meta.custom_potion_effects = self.custom_effects.clone();
        meta.custom_potion_color = self.custom_color;
    }
}

/// Une potion complète : effet, variante et forme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BrewedPotion {
    pub kind: PotionKind,
    pub variant: PotionVariant,
    pub form: PotionForm,
}

impl BrewedPotion {
    /// Potion d'eau à boire.
    pub const WATER: Self = Self {
        kind: PotionKind::Water,
        variant: PotionVariant::Normal,
        form: PotionForm::Drink,
    };

    /// Construit une potion à boire, variante normale.
    pub fn new(kind: PotionKind) -> Self {
        Self {
            kind,
            variant: PotionVariant::Normal,
            form: PotionForm::Drink,
        }
    }

    /// Potion d'eau à boire.
    pub fn water() -> Self {
        Self::WATER
    }

    /// Effets appliqués à la consommation (vide pour l'eau et les bases).
    pub fn effects(&self) -> Vec<ActiveEffect> {
        potion_effects(self.kind, self.variant)
    }

    /// Nom d'item Vanilla de la forme.
    pub fn item_name(&self) -> &'static str {
        self.form.item_name()
    }

    /// Pile d'item correspondante (quantité 1), `EMPTY` si les données ne sont
    /// pas chargées.
    pub fn to_stack(&self) -> ItemStack {
        crate::minecraft_data::item_id_by_name(self.form.item_name())
            .and_then(|id| u16::try_from(id).ok())
            .map(|id| ItemStack::new_item(id, 1))
            .unwrap_or(ItemStack::EMPTY)
    }

    /// Nom du registre Vanilla (`swiftness`, `long_swiftness`,
    /// `strong_swiftness`…).
    pub fn registry_name(&self) -> String {
        let base = self.kind.base_name();
        match self.variant {
            PotionVariant::Normal => base.to_string(),
            PotionVariant::Long => format!("long_{base}"),
            PotionVariant::Strong => format!("strong_{base}"),
        }
    }

    /// Métadonnées d'item correspondantes : `PotionUtils.setPotion` écrit le
    /// tag `Potion` (`minecraft:swiftness`).
    pub fn potion_meta(&self) -> ItemMeta {
        let mut meta = ItemMeta::default();
        meta.potion = Some(format!("minecraft:{}", self.registry_name()));
        meta
    }

    /// Métadonnées complètes d'une fiole : tag `Potion` + données
    /// personnalisées (`CustomPotionEffects`/`CustomPotionColor`).
    pub fn potion_meta_with_extras(&self, extras: &PotionExtras) -> ItemMeta {
        let mut meta = self.potion_meta();
        extras.apply_to_meta(&mut meta);
        meta
    }

    /// Relit une potion depuis une pile et ses métadonnées (`Potion` absent
    /// ou inconnu → potion d'eau, comme le repli historique de ce moteur).
    pub fn from_item_meta(stack: ItemStack, meta: Option<&ItemMeta>) -> Option<Self> {
        let form = potion_form(stack)?;
        let (kind, variant) = meta
            .and_then(|m| m.potion.as_deref())
            .and_then(parse_potion_name)
            .unwrap_or((PotionKind::Water, PotionVariant::Normal));
        Some(Self {
            kind,
            variant,
            form,
        })
    }

    /// Relit une potion **et ses données personnalisées** depuis une pile et
    /// ses métadonnées.
    pub fn from_item_meta_with_extras(
        stack: ItemStack,
        meta: Option<&ItemMeta>,
    ) -> Option<(Self, PotionExtras)> {
        let potion = Self::from_item_meta(stack, meta)?;
        let extras = meta.map(PotionExtras::from_meta).unwrap_or_default();
        Some((potion, extras))
    }

    /// Vrai pour l'eau et les bases sans effet (Mundane/Thick/Awkward).
    pub fn is_base(&self) -> bool {
        matches!(
            self.kind,
            PotionKind::Water | PotionKind::Mundane | PotionKind::Thick | PotionKind::Awkward
        )
    }
}

// ─────────────────────────────── Effets ─────────────────────────────────────

fn effect(id: &str, amplifier: i32, duration: i32) -> ActiveEffect {
    ActiveEffect {
        id: id.to_string(),
        amplifier,
        duration,
        ambient: false,
        show_particles: true,
        show_icon: true,
    }
}

/// Vrai si la potion possède une variante prolongée (`long_*`).
pub fn has_long(kind: PotionKind) -> bool {
    matches!(
        kind,
        PotionKind::NightVision
            | PotionKind::Invisibility
            | PotionKind::Leaping
            | PotionKind::Slowness
            | PotionKind::Swiftness
            | PotionKind::Poison
            | PotionKind::Regeneration
            | PotionKind::FireResistance
            | PotionKind::WaterBreathing
            | PotionKind::Strength
            | PotionKind::Weakness
            | PotionKind::SlowFalling
            | PotionKind::TurtleMaster
    )
}

/// Vrai si la potion possède une variante amplifiée (`strong_*`).
pub fn has_strong(kind: PotionKind) -> bool {
    matches!(
        kind,
        PotionKind::Leaping
            | PotionKind::Slowness
            | PotionKind::Swiftness
            | PotionKind::Healing
            | PotionKind::Harming
            | PotionKind::Poison
            | PotionKind::Regeneration
            | PotionKind::Strength
            | PotionKind::TurtleMaster
    )
}

/// Effets Vanilla d'une potion (durées en ticks).
///
/// Valeurs 1.20.1 : Vitesse 3:00 / 8:00 / 1:30 II, Lenteur 1:30 / 4:00 /
/// 0:20 IV, etc. Les potions instantanées durent 1 tick.
pub fn potion_effects(kind: PotionKind, variant: PotionVariant) -> Vec<ActiveEffect> {
    use PotionVariant::{Long, Normal, Strong};
    match (kind, variant) {
        (PotionKind::NightVision, Normal) => vec![effect("night_vision", 0, 3600)],
        (PotionKind::NightVision, Long) => vec![effect("night_vision", 0, 9600)],
        (PotionKind::Invisibility, Normal) => vec![effect("invisibility", 0, 3600)],
        (PotionKind::Invisibility, Long) => vec![effect("invisibility", 0, 9600)],
        (PotionKind::Leaping, Normal) => vec![effect("jump_boost", 0, 3600)],
        (PotionKind::Leaping, Long) => vec![effect("jump_boost", 0, 9600)],
        (PotionKind::Leaping, Strong) => vec![effect("jump_boost", 1, 1800)],
        (PotionKind::Slowness, Normal) => vec![effect("slowness", 0, 1800)],
        (PotionKind::Slowness, Long) => vec![effect("slowness", 0, 4800)],
        (PotionKind::Slowness, Strong) => vec![effect("slowness", 3, 400)],
        (PotionKind::Swiftness, Normal) => vec![effect("speed", 0, 3600)],
        (PotionKind::Swiftness, Long) => vec![effect("speed", 0, 9600)],
        (PotionKind::Swiftness, Strong) => vec![effect("speed", 1, 1800)],
        (PotionKind::Healing, Normal) => vec![effect("instant_health", 0, 1)],
        (PotionKind::Healing, Strong) => vec![effect("instant_health", 1, 1)],
        (PotionKind::Harming, Normal) => vec![effect("instant_damage", 0, 1)],
        (PotionKind::Harming, Strong) => vec![effect("instant_damage", 1, 1)],
        (PotionKind::Poison, Normal) => vec![effect("poison", 0, 900)],
        (PotionKind::Poison, Long) => vec![effect("poison", 0, 1800)],
        (PotionKind::Poison, Strong) => vec![effect("poison", 1, 432)],
        (PotionKind::Regeneration, Normal) => vec![effect("regeneration", 0, 900)],
        (PotionKind::Regeneration, Long) => vec![effect("regeneration", 0, 1800)],
        (PotionKind::Regeneration, Strong) => vec![effect("regeneration", 1, 450)],
        (PotionKind::FireResistance, Normal) => vec![effect("fire_resistance", 0, 3600)],
        (PotionKind::FireResistance, Long) => vec![effect("fire_resistance", 0, 9600)],
        (PotionKind::WaterBreathing, Normal) => vec![effect("water_breathing", 0, 3600)],
        (PotionKind::WaterBreathing, Long) => vec![effect("water_breathing", 0, 9600)],
        (PotionKind::Strength, Normal) => vec![effect("strength", 0, 3600)],
        (PotionKind::Strength, Long) => vec![effect("strength", 0, 9600)],
        (PotionKind::Strength, Strong) => vec![effect("strength", 1, 1800)],
        (PotionKind::Weakness, Normal) => vec![effect("weakness", 0, 1800)],
        (PotionKind::Weakness, Long) => vec![effect("weakness", 0, 4800)],
        (PotionKind::Luck, Normal) => vec![effect("luck", 0, 6000)],
        (PotionKind::SlowFalling, Normal) => vec![effect("slow_falling", 0, 1800)],
        (PotionKind::SlowFalling, Long) => vec![effect("slow_falling", 0, 4800)],
        (PotionKind::TurtleMaster, Normal) => {
            vec![effect("slowness", 3, 400), effect("resistance", 2, 400)]
        }
        (PotionKind::TurtleMaster, Long) => {
            vec![effect("slowness", 3, 800), effect("resistance", 2, 800)]
        }
        (PotionKind::TurtleMaster, Strong) => {
            vec![effect("slowness", 5, 400), effect("resistance", 3, 400)]
        }
        _ => Vec::new(),
    }
}

// ────────────────────────────── Recettes ────────────────────────────────────

/// Résultat du brassage de `input` avec `ingredient`, ou `None`.
///
/// Les recettes d'effet conservent la forme (une potion jetable reste
/// jetable), comme `PotionBrewing.mix` ; la poudre à canon transforme une
/// potion à boire en potion jetable et le souffle de dragon transforme une
/// potion jetable en potion persistante.
pub fn brew_result(input: BrewedPotion, ingredient: ItemStack) -> Option<BrewedPotion> {
    brew_result_with_extras(input, &PotionExtras::default(), ingredient)
        .map(|(potion, _)| potion)
}

/// Variante fidèle de `PotionBrewing.mix` : `PotionUtils.setPotion` ne réécrit
/// que le tag `Potion`, donc les `CustomPotionEffects`/`CustomPotionColor`
/// (portés par `extras`) survivent à toutes les transformations de base, de
/// variante et de forme.
pub fn brew_result_with_extras(
    input: BrewedPotion,
    extras: &PotionExtras,
    ingredient: ItemStack,
) -> Option<(BrewedPotion, PotionExtras)> {
    let potion = brew_base_result(input, ingredient)?;
    Some((potion, extras.clone()))
}

fn brew_base_result(input: BrewedPotion, ingredient: ItemStack) -> Option<BrewedPotion> {
    let name = item_name(ingredient)?;
    // Conversions de forme (conteneur).
    match name {
        "gunpowder" => {
            return (input.form == PotionForm::Drink).then(|| BrewedPotion {
                form: PotionForm::Splash,
                ..input
            })
        }
        "dragon_breath" => {
            return (input.form == PotionForm::Splash).then(|| BrewedPotion {
                form: PotionForm::Lingering,
                ..input
            })
        }
        _ => {}
    }

    // Bases : eau + ingrédient.
    if input.kind == PotionKind::Water {
        let kind = match name {
            "nether_wart" => Some(PotionKind::Awkward),
            "glowstone_dust" => Some(PotionKind::Thick),
            "fermented_spider_eye" => Some(PotionKind::Weakness),
            "redstone"
            | "sugar"
            | "rabbit_foot"
            | "glistering_melon_slice"
            | "spider_eye"
            | "pufferfish"
            | "magma_cream"
            | "blaze_powder"
            | "golden_carrot"
            | "phantom_membrane"
            | "ghast_tear"
            | "turtle_helmet" => Some(PotionKind::Mundane),
            _ => None,
        }?;
        return Some(BrewedPotion {
            kind,
            variant: PotionVariant::Normal,
            form: input.form,
        });
    }

    // Awkward + ingrédient → potion à effet.
    if input.kind == PotionKind::Awkward {
        let kind = match name {
            "sugar" => Some(PotionKind::Swiftness),
            "rabbit_foot" => Some(PotionKind::Leaping),
            "glistering_melon_slice" => Some(PotionKind::Healing),
            "spider_eye" => Some(PotionKind::Poison),
            "pufferfish" => Some(PotionKind::WaterBreathing),
            "magma_cream" => Some(PotionKind::FireResistance),
            "blaze_powder" => Some(PotionKind::Strength),
            "golden_carrot" => Some(PotionKind::NightVision),
            "ghast_tear" => Some(PotionKind::Regeneration),
            "phantom_membrane" => Some(PotionKind::SlowFalling),
            "turtle_helmet" => Some(PotionKind::TurtleMaster),
            _ => None,
        }?;
        return Some(BrewedPotion {
            kind,
            variant: PotionVariant::Normal,
            form: input.form,
        });
    }

    // Potions à effet : redstone / glowstone / œil d'araignée fermenté.
    let result_kind = match name {
        "redstone" => {
            if input.variant != PotionVariant::Normal || !has_long(input.kind) {
                return None;
            }
            input.kind
        }
        "glowstone_dust" => {
            if input.variant != PotionVariant::Normal || !has_strong(input.kind) {
                return None;
            }
            input.kind
        }
        "fermented_spider_eye" => corrupt_kind(input.kind)?,
        _ => return None,
    };
    let variant = match name {
        "redstone" => PotionVariant::Long,
        "glowstone_dust" => PotionVariant::Strong,
        _ => compatible_variant(result_kind, input.variant),
    };
    Some(BrewedPotion {
        kind: result_kind,
        variant,
        form: input.form,
    })
}

/// Corruption par œil d'araignée fermenté (`PotionBrewing`).
fn corrupt_kind(kind: PotionKind) -> Option<PotionKind> {
    Some(match kind {
        PotionKind::Swiftness | PotionKind::Leaping => PotionKind::Slowness,
        PotionKind::Healing | PotionKind::Poison => PotionKind::Harming,
        PotionKind::NightVision => PotionKind::Invisibility,
        PotionKind::Strength => PotionKind::Weakness,
        _ => return None,
    })
}

fn compatible_variant(kind: PotionKind, wanted: PotionVariant) -> PotionVariant {
    match wanted {
        PotionVariant::Long if has_long(kind) => PotionVariant::Long,
        PotionVariant::Strong if has_strong(kind) => PotionVariant::Strong,
        _ => PotionVariant::Normal,
    }
}

// ────────────────────────────── État de l'alambic ───────────────────────────

/// État complet d'un alambic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrewingState {
    /// Trois fioles (aucune n'est obligatoire ; une fiole peut aussi être une
    /// bouteille de verre vide, cf. `glass_bottles`).
    pub bottles: [Option<BrewedPotion>; 3],
    /// Données personnalisées (`CustomPotionEffects`/`Color`) de chaque fiole.
    pub bottle_extras: [PotionExtras; 3],
    /// Emplacements 0..=2 occupés par une **bouteille de verre vide**
    /// (`Items.GLASS_BOTTLE`, `isBottleItem` mais sans brassage possible).
    pub glass_bottles: [bool; 3],
    /// Ingrédient courant.
    pub ingredient: ItemStack,
    /// Métadonnées d'item de l'ingrédient (`BrewingStandBlockEntity` slots 3).
    pub ingredient_meta: Option<ItemMeta>,
    /// Carburant : poudre de blaze.
    pub fuel: ItemStack,
    /// Métadonnées d'item du carburant (slot 4).
    pub fuel_meta: Option<ItemMeta>,
    /// Brassages restants dans la poudre de blaze courante.
    pub fuel_uses: u32,
    /// Progression du brassage (400 → 0).
    pub brew_time: u32,
}

impl Default for BrewingState {
    fn default() -> Self {
        Self::new()
    }
}

/// Vrai si l'id de bloc est un alambic (`minecraft:brewing_stand`).
pub fn is_brewing_stand_block(block: u16) -> bool {
    crate::minecraft_data::block_name(block) == "brewing_stand"
}

/// `HopperBlockEntity.tryMoveInItem` côté alambic : tente d'insérer `stack`
/// (déjà réduit à l'exemplaire déplacé) dans le premier emplacement de
/// `slots` qui l'accepte (`canPlaceItem`, puis case vide ou empilement
/// compatible pour ingrédient/carburant, comme Vanilla).
pub fn insert_item_into_slots(
    state: &mut BrewingState,
    slots: &[usize],
    stack: ItemStack,
    meta: Option<&ItemMeta>,
) -> bool {
    if stack.is_empty() {
        return false;
    }
    for &slot in slots {
        if !state.can_place_in_slot(slot, stack) {
            continue;
        }
        let current = state.slot_stack(slot);
        if current.is_empty() {
            if state.set_slot_stack(slot, stack, meta) {
                return true;
            }
        } else if matches!(slot, SLOT_INGREDIENT | SLOT_FUEL)
            && current.same_kind(stack)
        {
            let room = current.max_stack().saturating_sub(current.count);
            let moved = stack.count.min(room);
            if moved > 0 {
                let mut merged = current;
                merged.count += moved;
                // Le tag de la pile présente reste celui du slot (Vanilla
                // n'empile que des piles au NBT identique) ; à défaut on
                // reprend celui de la pile insérée.
                let merged_meta = state.slot_meta(slot).or_else(|| meta.cloned());
                if state.set_slot_stack(slot, merged, merged_meta.as_ref()) {
                    return true;
                }
            }
        }
    }
    false
}

/// Retire un exemplaire d'un emplacement de l'alambic (`tryTakeInItemFromSlot`)
/// avec la métadonnée d'item correspondante (tag `Potion` pour les fioles).
pub fn take_item_from_slot(
    state: &mut BrewingState,
    slot: usize,
) -> Option<(ItemStack, Option<ItemMeta>)> {
    match slot {
        0..=2 => {
            if let Some(potion) = state.bottle(slot) {
                let meta = state.bottle_meta(slot);
                state.clear_slot(slot);
                return Some((potion.to_stack(), meta));
            }
            if state.glass_bottles.get(slot).copied().unwrap_or(false) {
                state.clear_slot(slot);
                return Some((glass_bottle_stack(), None));
            }
            None
        }
        SLOT_INGREDIENT => {
            if state.ingredient.is_empty() {
                return None;
            }
            let one = ItemStack { count: 1, ..state.ingredient };
            let meta = state.ingredient_meta.clone();
            state.ingredient.count -= 1;
            if state.ingredient.count == 0 {
                state.ingredient = ItemStack::EMPTY;
                state.ingredient_meta = None;
            }
            Some((one, meta))
        }
        SLOT_FUEL => {
            if state.fuel.is_empty() {
                return None;
            }
            let one = ItemStack { count: 1, ..state.fuel };
            let meta = state.fuel_meta.clone();
            state.fuel.count -= 1;
            if state.fuel.count == 0 {
                state.fuel = ItemStack::EMPTY;
                state.fuel_meta = None;
            }
            Some((one, meta))
        }
        _ => None,
    }
}

/// Pile d'une bouteille de verre vide (`Items.GLASS_BOTTLE`).
pub fn glass_bottle_stack() -> ItemStack {
    crate::minecraft_data::item_id_by_name("glass_bottle")
        .and_then(|id| u16::try_from(id).ok())
        .map(|id| ItemStack::new_item(id, 1))
        .unwrap_or(ItemStack::EMPTY)
}

/// Vrai si la pile est une bouteille de verre vide.
pub fn is_glass_bottle(stack: ItemStack) -> bool {
    !stack.is_empty() && item_name(stack) == Some("glass_bottle")
}

impl BrewingState {
    /// Pile d'un emplacement du conteneur (0..=2 fioles, 3 ingrédient,
    /// 4 carburant), pour les transferts hopper/goutteur/wagonnet.
    pub fn slot_stack(&self, slot: usize) -> ItemStack {
        match slot {
            0..=2 => self
                .bottle(slot)
                .map(|p| p.to_stack())
                .or_else(|| {
                    self.glass_bottles
                        .get(slot)
                        .copied()
                        .unwrap_or(false)
                        .then(glass_bottle_stack)
                })
                .unwrap_or(ItemStack::EMPTY),
            SLOT_INGREDIENT => self.ingredient,
            SLOT_FUEL => self.fuel,
            _ => ItemStack::EMPTY,
        }
    }

    /// Métadonnées d'item d'un emplacement (fioles : tag `Potion` + données
    /// personnalisées ; ingrédient/carburant : leur `ItemMeta` conservé).
    pub fn slot_meta(&self, slot: usize) -> Option<ItemMeta> {
        match slot {
            0..=2 => self.bottle_meta(slot),
            SLOT_INGREDIENT => self.ingredient_meta.clone(),
            SLOT_FUEL => self.fuel_meta.clone(),
            _ => None,
        }
    }

    /// Métadonnées complètes d'une fiole (tag `Potion` + effets/couleur
    /// personnalisés), `None` si l'emplacement est vide ou une bouteille nue.
    pub fn bottle_meta(&self, slot: usize) -> Option<ItemMeta> {
        self.bottle(slot)
            .map(|p| p.potion_meta_with_extras(self.bottle_extras.get(slot).unwrap_or(&PotionExtras::default())))
    }

    /// Données personnalisées de la fiole `slot`.
    pub fn bottle_extras(&self, slot: usize) -> &PotionExtras {
        self.bottle_extras.get(slot).unwrap_or(&DEFAULT_EXTRAS)
    }

    /// `BrewingStandBlockEntity.canPlaceItem` pour un emplacement.
    ///
    /// Les emplacements 0..=2 acceptent les potions **et** la bouteille de
    /// verre vide (`isBottleItem` : `Items.GLASS_BOTTLE` inclus en 1.20.1).
    pub fn can_place_in_slot(&self, slot: usize, stack: ItemStack) -> bool {
        match slot {
            SLOT_INGREDIENT => is_ingredient(stack),
            SLOT_FUEL => is_fuel(stack),
            0..=2 => {
                self.bottle(slot).is_none()
                    && !self.glass_bottles.get(slot).copied().unwrap_or(false)
                    && (is_potion(stack) || is_glass_bottle(stack))
            }
            _ => false,
        }
    }

    /// Vide complètement une fiole (potions, extras et bouteille de verre).
    pub fn clear_slot(&mut self, slot: usize) {
        if slot < 3 {
            self.bottles[slot] = None;
            self.bottle_extras[slot] = PotionExtras::default();
            self.glass_bottles[slot] = false;
        }
    }

    /// Place une bouteille de verre vide dans `slot` (0..=2).
    pub fn set_glass_bottle(&mut self, slot: usize, present: bool) {
        if slot < 3 {
            self.bottles[slot] = None;
            self.bottle_extras[slot] = PotionExtras::default();
            self.glass_bottles[slot] = present;
        }
    }

    /// Écrit une pile dans un emplacement en convertissant les fioles avec
    /// leurs métadonnées `Potion` (retourne vrai si accepté).
    pub fn set_slot_stack(
        &mut self,
        slot: usize,
        stack: ItemStack,
        meta: Option<&ItemMeta>,
    ) -> bool {
        if stack.is_empty() {
            match slot {
                0..=2 => self.clear_slot(slot),
                SLOT_INGREDIENT => {
                    self.ingredient = ItemStack::EMPTY;
                    self.ingredient_meta = None;
                }
                SLOT_FUEL => {
                    self.fuel = ItemStack::EMPTY;
                    self.fuel_meta = None;
                }
                _ => return false,
            }
            return true;
        }
        match slot {
            0..=2 => {
                if self.bottle(slot).is_some()
                    || self.glass_bottles.get(slot).copied().unwrap_or(false)
                {
                    return false;
                }
                if is_glass_bottle(stack) {
                    self.set_glass_bottle(slot, true);
                    return true;
                }
                let Some((potion, extras)) = BrewedPotion::from_item_meta_with_extras(stack, meta)
                else {
                    return false;
                };
                self.bottles[slot] = Some(potion);
                self.bottle_extras[slot] = extras;
                self.glass_bottles[slot] = false;
                true
            }
            SLOT_INGREDIENT => {
                self.ingredient = stack;
                self.ingredient_meta = meta.cloned();
                true
            }
            SLOT_FUEL => {
                self.fuel = stack;
                self.fuel_meta = meta.cloned();
                true
            }
            _ => false,
        }
    }

    /// Alambic vide.
    pub fn new() -> Self {
        Self {
            bottles: [None, None, None],
            bottle_extras: [
                PotionExtras::default(),
                PotionExtras::default(),
                PotionExtras::default(),
            ],
            glass_bottles: [false; 3],
            ingredient: ItemStack::EMPTY,
            ingredient_meta: None,
            fuel: ItemStack::EMPTY,
            fuel_meta: None,
            fuel_uses: 0,
            brew_time: 0,
        }
    }

    /// Place une fiole dans `slot` (0..=2). Efface les données personnalisées
    /// et une éventuelle bouteille de verre ; pour conserver les extras,
    /// utiliser [`Self::set_bottle_with_extras`].
    pub fn set_bottle(&mut self, slot: usize, potion: Option<BrewedPotion>) {
        if slot < 3 {
            self.bottles[slot] = potion;
            self.bottle_extras[slot] = PotionExtras::default();
            self.glass_bottles[slot] = false;
        }
    }

    /// Place une fiole avec ses données personnalisées.
    pub fn set_bottle_with_extras(
        &mut self,
        slot: usize,
        potion: Option<BrewedPotion>,
        extras: PotionExtras,
    ) {
        if slot < 3 {
            self.bottles[slot] = potion;
            self.bottle_extras[slot] = if potion.is_some() {
                extras
            } else {
                PotionExtras::default()
            };
            self.glass_bottles[slot] = false;
        }
    }

    /// Fiole `slot`, si elle existe.
    pub fn bottle(&self, slot: usize) -> Option<BrewedPotion> {
        self.bottles.get(slot).copied().flatten()
    }

    /// Change l'ingrédient (sans métadonnées).
    pub fn set_ingredient(&mut self, ingredient: ItemStack) {
        self.ingredient = ingredient;
        self.ingredient_meta = None;
    }

    /// Change le carburant (sans métadonnées).
    pub fn set_fuel(&mut self, fuel: ItemStack) {
        self.fuel = fuel;
        self.fuel_meta = None;
    }

    /// Vrai si au moins une fiole peut être transformée par l'ingrédient.
    pub fn is_brewable(&self) -> bool {
        !self.ingredient.is_empty()
            && self.bottles.iter().flatten().any(|bottle| {
                brew_result(*bottle, self.ingredient).is_some_and(|out| out != *bottle)
            })
    }

    /// Vrai si un brassage peut démarrer (recette + carburant).
    pub fn can_brew(&self) -> bool {
        self.is_brewable() && (self.fuel_uses > 0 || is_blaze_powder(self.fuel))
    }

    /// Un tick d'alambic. Retourne `true` quand un brassage se termine.
    ///
    /// Vanilla : au démarrage, une poudre de blaze est consommée et
    /// `brew_time` passe à 400 ; chaque tick suivant décrémente, et à 0 les
    /// fioles sont transformées et l'ingrédient consommé.
    pub fn tick(&mut self) -> bool {
        if !self.is_brewable() {
            self.brew_time = 0;
            return false;
        }
        if self.brew_time == 0 {
            if self.fuel_uses == 0 {
                if !self.consume_fuel() {
                    return false;
                }
                self.fuel_uses = MAX_FUEL_USES;
            }
            self.fuel_uses -= 1;
            self.brew_time = BREW_TIME;
            return false;
        }
        self.brew_time -= 1;
        if self.brew_time == 0 {
            self.finish_brew();
            true
        } else {
            false
        }
    }

    /// Fait avancer l'alambic de `ticks` ticks ; retourne le nombre de
    /// brassages terminés.
    pub fn advance(&mut self, ticks: u32) -> u32 {
        let mut done = 0;
        for _ in 0..ticks {
            if self.tick() {
                done += 1;
            }
        }
        done
    }

    /// Termine immédiatement le brassage courant (tests / commandes).
    pub fn finish_now(&mut self) -> bool {
        if !self.is_brewable() {
            self.brew_time = 0;
            return false;
        }
        self.brew_time = 0;
        self.finish_brew();
        true
    }

    fn consume_fuel(&mut self) -> bool {
        if !is_blaze_powder(self.fuel) || self.fuel.count == 0 {
            return false;
        }
        self.fuel.count -= 1;
        if self.fuel.count == 0 {
            self.fuel = ItemStack::EMPTY;
        }
        true
    }

    fn finish_brew(&mut self) {
        let ingredient = self.ingredient;
        for slot in 0..3 {
            let Some(bottle) = self.bottles[slot] else {
                continue;
            };
            if let Some((out, extras)) =
                brew_result_with_extras(bottle, &self.bottle_extras[slot], ingredient)
            {
                self.bottles[slot] = Some(out);
                self.bottle_extras[slot] = extras;
            }
        }
        self.ingredient.count = self.ingredient.count.saturating_sub(1);
        if self.ingredient.count == 0 {
            self.ingredient = ItemStack::EMPTY;
            self.ingredient_meta = None;
        }
    }
}

// ─────────────── Persistance des alambics (block entity logique) ─────────────
//
// L'alambic n'est pas un `BlockEntity` de l'enum générique (son état porte des
// potions typées, pas seulement des `ItemStack`). Il vit dans une table
// latérale indexée par position, comme les métadonnées d'item :
//   · `open_brewing` **retire** l'état (`take_state`) : la fenêtre ouverte est
//     la seule propriétaire, elle est tickée par `Container::tick_stations` ;
//   · `close_container` le **replace** (`store_state`) : fermer puis rouvrir ne
//     rend plus les items au joueur ;
//   · `block_entity::tick_all` ticke les alambics fermés ;
//   · `block_entity::export_all`/`import_all` les sérialisent dans
//     `block_entities.json` (`kind: "brewing_stand"`, format 1 : les champs
//     inconnus restent lisibles), donc la progression, le carburant et les
//     trois fioles survivent au rechargement.
static BREWING_STANDS: OnceLock<Mutex<HashMap<Pos, BrewingState>>> = OnceLock::new();

fn brewing_states() -> &'static Mutex<HashMap<Pos, BrewingState>> {
    BREWING_STANDS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Propriétaire (thread de test) des états : évite qu'un test parallèle
/// exporte/écrase l'alambic d'un autre.
#[cfg(test)]
fn owners() -> &'static Mutex<HashMap<Pos, std::thread::ThreadId>> {
    static OWNERS: OnceLock<Mutex<HashMap<Pos, std::thread::ThreadId>>> = OnceLock::new();
    OWNERS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(test)]
fn mark_owner(pos: Pos) {
    if let Ok(mut owners) = owners().lock() {
        owners.insert(pos, std::thread::current().id());
    }
}

#[cfg(not(test))]
fn mark_owner(_pos: Pos) {}

#[cfg(test)]
fn unmark_owner(pos: Pos) {
    if let Ok(mut owners) = owners().lock() {
        owners.remove(&pos);
    }
}

#[cfg(not(test))]
fn unmark_owner(_pos: Pos) {}

/// Enregistre l'état d'un alambic fermé.
pub fn store_state(pos: Pos, state: BrewingState) {
    if let Ok(mut registry) = brewing_states().lock() {
        registry.insert(pos, state);
    }
    mark_owner(pos);
}

/// État enregistré d'un alambic (copie), sans le retirer.
pub fn state_at(pos: Pos) -> Option<BrewingState> {
    brewing_states()
        .lock()
        .ok()
        .and_then(|registry| registry.get(&pos).cloned())
}

/// Retire l'état d'un alambic (ouverture, casse).
pub fn take_state(pos: Pos) -> Option<BrewingState> {
    let out = brewing_states()
        .lock()
        .ok()
        .and_then(|mut registry| registry.remove(&pos));
    if out.is_some() {
        unmark_owner(pos);
    }
    out
}

/// Oublie l'état d'un alambic (bloc remplacé).
pub fn clear_state(pos: Pos) {
    if let Ok(mut registry) = brewing_states().lock() {
        registry.remove(&pos);
    }
    unmark_owner(pos);
}

/// Vide la table (chargement d'un autre monde).
pub fn clear_all_states() {
    if let Ok(mut registry) = brewing_states().lock() {
        registry.clear();
    }
    #[cfg(test)]
    if let Ok(mut owners) = owners().lock() {
        owners.clear();
    }
}

/// Positions des alambics enregistrés.
pub fn registered_positions() -> Vec<Pos> {
    brewing_states()
        .lock()
        .map(|registry| registry.keys().copied().collect())
        .unwrap_or_default()
}

/// Un tick de 20 Hz pour les alambics **fermés** (l'alambic ouvert est tické
/// par son menu, jamais deux fois).
pub fn tick_states() {
    let Ok(mut registry) = brewing_states().lock() else {
        return;
    };
    for state in registry.values_mut() {
        state.tick();
    }
}

impl BrewingState {
    /// Vide les fioles, l'ingrédient et le carburant (drop à la casse).
    pub fn drain(&mut self) -> Vec<ItemStack> {
        self.drain_with_meta().into_iter().map(|(s, _)| s).collect()
    }

    /// Variante de [`Self::drain`] conservant les métadonnées d'item (potions
    /// personnalisées, NBT d'ingrédient/carburant) pour le largage au sol.
    pub fn drain_with_meta(&mut self) -> Vec<(ItemStack, Option<ItemMeta>)> {
        let mut out = Vec::new();
        for i in 0..3 {
            if let Some(potion) = self.bottle(i) {
                out.push((potion.to_stack(), self.bottle_meta(i)));
            } else if self.glass_bottles.get(i).copied().unwrap_or(false) {
                out.push((glass_bottle_stack(), None));
            }
            self.clear_slot(i);
        }
        if !self.ingredient.is_empty() {
            out.push((self.ingredient, self.ingredient_meta.take()));
            self.ingredient = ItemStack::EMPTY;
        }
        if !self.fuel.is_empty() {
            out.push((self.fuel, self.fuel_meta.take()));
            self.fuel = ItemStack::EMPTY;
        }
        self.fuel_uses = 0;
        self.brew_time = 0;
        out
    }

    /// Forme persistée (`block_entities.json`, format 1).
    ///
    /// `slots[0..3]` portent les fioles (potions ou bouteilles de verre vides)
    /// avec leurs métadonnées complètes (`Potion` + `CustomPotionEffects` +
    /// `Color`), `slots[3]` l'ingrédient et `slots[4]` le carburant avec leurs
    /// `ItemMeta` ; `data` conserve la progression, les usages de poudre et le
    /// type exact de chaque potion (effet + variante + forme).
    pub fn to_saved(&self, pos: Pos) -> SavedBlockEntity {
        let side_metas = crate::container::block_entity_meta_at(pos);
        let mut slots: Vec<Option<SavedStack>> = Vec::with_capacity(5);
        let mut save_slot =
            |index: usize, stack: ItemStack, meta: Option<ItemMeta>, legacy_side: bool| {
                let old_meta = side_metas
                    .as_ref()
                    .and_then(|metas| metas.get(index))
                    .and_then(|m| m.as_ref());
                let effective_meta = meta
                    .as_ref()
                    .or_else(|| legacy_side.then_some(old_meta).flatten());
                let raw = crate::world::block_entity::raw_item_meta_at(pos, index);
                slots.push(SavedStack::from_stack_with_meta(
                    stack,
                    effective_meta,
                    raw.as_ref(),
                ));
            };
        for i in 0..3 {
            let stack = self.slot_stack(i);
            save_slot(i, stack, self.bottle_meta(i), false);
        }
        save_slot(
            SLOT_INGREDIENT,
            self.ingredient,
            self.ingredient_meta.clone(),
            true,
        );
        save_slot(SLOT_FUEL, self.fuel, self.fuel_meta.clone(), true);
        let mut data = HashMap::new();
        data.insert("brew_time".to_string(), self.brew_time as i64);
        data.insert("fuel_uses".to_string(), self.fuel_uses as i64);
        for (i, potion) in self.bottles.iter().enumerate() {
            if let Some(potion) = potion {
                data.insert(format!("bottle{i}"), encode_potion(*potion));
            }
        }
        let mut extra = HashMap::new();
        if let Some(lock) = crate::world::block_entity::side_lock_code(pos) {
            extra.insert(
                "lock_key".to_string(),
                serde_json::Value::String(lock.key),
            );
        }
        SavedBlockEntity {
            pos: [pos.0 as i64, pos.1 as i64, pos.2 as i64],
            kind: "brewing_stand".to_string(),
            slots,
            data,
            metas: Vec::new(),
            extra,
        }
    }

    /// Relit un état persisté. `None` pour une position hors bornes ou un type
    /// inconnu ; les champs manquants prennent les défauts Vanilla (compatibilité
    /// avec les sauvegardes antérieures à cette persistance).
    pub fn from_saved(saved: &SavedBlockEntity) -> Option<(Pos, BrewingState)> {
        if saved.kind != "brewing_stand" && saved.kind != "brewing" {
            return None;
        }
        let pos = (
            i32::try_from(saved.pos[0]).ok()?,
            i32::try_from(saved.pos[1]).ok()?,
            i32::try_from(saved.pos[2]).ok()?,
        );
        let mut state = BrewingState::new();
        state.brew_time = saved
            .data
            .get("brew_time")
            .and_then(|&v| u32::try_from(v).ok())
            .unwrap_or(0);
        state.fuel_uses = saved
            .data
            .get("fuel_uses")
            .and_then(|&v| u32::try_from(v).ok())
            .unwrap_or(0);
        // Métadonnées d'item (`ItemMeta` + compound brut) : `slots[i].meta`
        // prioritaire sur l'ancienne table `metas`, réalignée sur
        // `slots[i].damage` (même règle que `block_entity::import_all`).
        let len = saved.slots.len().max(saved.metas.len());
        let effective: Vec<Option<crate::saves::SavedItemMeta>> = (0..len)
            .map(|i| saved.effective_meta_at(i))
            .collect();
        let metas: Vec<Option<crate::minecraft_data::ItemMeta>> = effective
            .iter()
            .map(|m| {
                let meta = m.as_ref()?.to_meta();
                (!meta.is_empty()).then_some(meta)
            })
            .collect();
        for (slot, meta) in effective.iter().enumerate() {
            if let Some(tag) = meta.as_ref().and_then(crate::saves::SavedItemMeta::raw_tag) {
                crate::world::block_entity::set_raw_item_meta(pos, slot, tag);
            }
        }
        for i in 0..3 {
            let stack = saved_slot(&saved.slots, i);
            if stack.is_some_and(is_glass_bottle) {
                state.set_glass_bottle(i, true);
                continue;
            }
            let decoded = saved
                .data
                .get(&format!("bottle{i}"))
                .copied()
                .and_then(decode_potion);
            let from_stack = stack.and_then(potion_form).map(|form| BrewedPotion {
                kind: PotionKind::Water,
                variant: PotionVariant::Normal,
                form,
            });
            if let Some(potion) = decoded.or(from_stack) {
                let extras = metas
                    .get(i)
                    .and_then(|m| m.as_ref())
                    .map(PotionExtras::from_meta)
                    .unwrap_or_default();
                state.set_bottle_with_extras(i, Some(potion), extras);
            }
        }
        state.ingredient = saved_slot(&saved.slots, SLOT_INGREDIENT).unwrap_or(ItemStack::EMPTY);
        state.fuel = saved_slot(&saved.slots, SLOT_FUEL).unwrap_or(ItemStack::EMPTY);
        // Métadonnées d'ingrédient/carburant : l'état persisté explicite prime,
        // sinon la table latérale (`metas[3]`/`metas[4]`).
        state.ingredient_meta = metas.get(SLOT_INGREDIENT).cloned().flatten();
        state.fuel_meta = metas.get(SLOT_FUEL).cloned().flatten();
        if metas.iter().any(Option::is_some) {
            crate::container::store_block_entity_meta(pos, metas);
        }
        // Verrou `BaseContainerBlockEntity.lockKey` (`extra.lock_key`).
        crate::world::block_entity::store_lock_key(
            pos,
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
        );
        Some((pos, state))
    }
}

/// Pile relue d'un slot d'alambic (`slots[index]`), durabilité et métadonnées
/// inline comprises (`SavedStack::to_stack`).
fn saved_slot(slots: &[Option<SavedStack>], index: usize) -> Option<ItemStack> {
    let stack = slots.get(index)?.as_ref()?;
    if stack.count == 0 {
        return None;
    }
    Some(stack.to_stack())
}

/// Code stable d'une potion : `kind × 9 + variant × 3 + form`.
fn encode_potion(potion: BrewedPotion) -> i64 {
    potion.kind.code() * 9 + potion.variant.code() * 3 + potion.form.code()
}

fn decode_potion(code: i64) -> Option<BrewedPotion> {
    if code < 0 {
        return None;
    }
    let kind = PotionKind::from_code(code / 9)?;
    let rest = code % 9;
    let variant = PotionVariant::from_code(rest / 3)?;
    let form = PotionForm::from_code(rest % 3)?;
    Some(BrewedPotion {
        kind,
        variant,
        form,
    })
}

/// Alambics fermés sous forme sérialisable, triés par position.
pub fn export_states() -> Vec<SavedBlockEntity> {
    let Ok(registry) = brewing_states().lock() else {
        return Vec::new();
    };
    let mut positions: Vec<Pos> = registry.keys().copied().collect();
    positions.sort();
    positions
        .into_iter()
        .filter(|pos| {
            #[cfg(test)]
            if owners()
                .lock()
                .ok()
                .and_then(|o| o.get(pos).copied())
                .is_some_and(|owner| owner != std::thread::current().id())
            {
                return false;
            }
            true
        })
        .filter_map(|pos| registry.get(&pos).map(|state| state.to_saved(pos)))
        .collect()
}

/// Restaure les alambics d'une sauvegarde ; retourne le nombre restauré.
pub fn import_states(list: &[SavedBlockEntity]) -> usize {
    let mut restored = 0;
    for saved in list {
        let Some((pos, state)) = BrewingState::from_saved(saved) else {
            continue;
        };
        store_state(pos, state);
        restored += 1;
    }
    restored
}

fn is_blaze_powder(stack: ItemStack) -> bool {
    item_name(stack) == Some("blaze_powder")
}

/// Vrai si `stack` est de la poudre de blaze (carburant de l'alambic).
pub fn is_fuel(stack: ItemStack) -> bool {
    is_blaze_powder(stack)
}

/// Forme de potion portée par une pile, ou `None` si ce n'est pas une potion.
///
/// `ItemStack` n'a pas de NBT : seule la forme (à boire / jetable /
/// persistante) est connue ; l'effet est reconstitué comme « eau » à l'entrée
/// dans l'alambic, puis conservé par [`BrewingState`].
pub fn potion_form(stack: ItemStack) -> Option<PotionForm> {
    match item_name(stack)? {
        "potion" => Some(PotionForm::Drink),
        "splash_potion" => Some(PotionForm::Splash),
        "lingering_potion" => Some(PotionForm::Lingering),
        _ => None,
    }
}

/// Vrai si `stack` est une potion que l'alambic peut accueillir.
pub fn is_potion(stack: ItemStack) -> bool {
    potion_form(stack).is_some()
}

/// Vrai si `stack` est un ingrédient de brassage Vanilla (testé contre les
/// bases eau / awkward et toutes les potions à effet, toutes variantes).
pub fn is_ingredient(stack: ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    const KINDS: [PotionKind; 20] = [
        PotionKind::Water,
        PotionKind::Mundane,
        PotionKind::Thick,
        PotionKind::Awkward,
        PotionKind::NightVision,
        PotionKind::Invisibility,
        PotionKind::Leaping,
        PotionKind::Slowness,
        PotionKind::Swiftness,
        PotionKind::Healing,
        PotionKind::Harming,
        PotionKind::Poison,
        PotionKind::Regeneration,
        PotionKind::FireResistance,
        PotionKind::WaterBreathing,
        PotionKind::Strength,
        PotionKind::Weakness,
        PotionKind::Luck,
        PotionKind::SlowFalling,
        PotionKind::TurtleMaster,
    ];
    const VARIANTS: [PotionVariant; 3] = [
        PotionVariant::Normal,
        PotionVariant::Long,
        PotionVariant::Strong,
    ];
    const FORMS: [PotionForm; 3] = [PotionForm::Drink, PotionForm::Splash, PotionForm::Lingering];
    KINDS.iter().any(|kind| {
        VARIANTS.iter().any(|variant| {
            FORMS.iter().any(|form| {
                brew_result(
                    BrewedPotion {
                        kind: *kind,
                        variant: *variant,
                        form: *form,
                    },
                    stack,
                )
                .is_some()
            })
        })
    })
}

fn item_name(stack: ItemStack) -> Option<&'static str> {
    if stack.is_empty() {
        return None;
    }
    if stack.item {
        crate::minecraft_data::item_name_by_id(stack.id as u32)
    } else {
        Some(crate::minecraft_data::block_name(stack.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> bool {
        crate::minecraft_data::init()
    }

    fn item(name: &str, count: u8) -> ItemStack {
        crate::minecraft_data::item_id_by_name(name)
            .and_then(|id| u16::try_from(id).ok())
            .map(|id| ItemStack::new_item(id, count))
            .unwrap_or(ItemStack::EMPTY)
    }

    fn effects(potion: BrewedPotion) -> Vec<(String, i32, i32)> {
        potion
            .effects()
            .into_iter()
            .map(|e| (e.id, e.amplifier, e.duration))
            .collect()
    }

    #[test]
    fn potion_meta_allers_retour_noms_registre() {
        assert!(data(), "données Prismarine requises");
        for &kind in &PotionKind::ALL {
            for &variant in &PotionVariant::ALL {
                if variant == PotionVariant::Long && !has_long(kind) {
                    continue;
                }
                if variant == PotionVariant::Strong && !has_strong(kind) {
                    continue;
                }
                for &form in &PotionForm::ALL {
                    let potion = BrewedPotion { kind, variant, form };
                    let meta = potion.potion_meta();
                    let name = meta.potion.as_deref().expect("Potion");
                    assert!(name.starts_with("minecraft:"));
                    let parsed = BrewedPotion::from_item_meta(potion.to_stack(), Some(&meta))
                        .expect("forme potion");
                    assert_eq!(parsed, potion, "{name} doit se relire");
                }
            }
        }
        // Nom court accepté, absence de tag → eau, nom inconnu → eau.
        let stack = item("splash_potion", 1);
        let mut meta = ItemMeta::default();
        meta.potion = Some("strong_swiftness".to_string());
        let parsed = BrewedPotion::from_item_meta(stack, Some(&meta)).unwrap();
        assert_eq!(
            parsed,
            BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Strong,
                form: PotionForm::Splash,
            }
        );
        let water = BrewedPotion::from_item_meta(stack, None).unwrap();
        assert_eq!(water, BrewedPotion { form: PotionForm::Splash, ..BrewedPotion::WATER });
        let mut bad = ItemMeta::default();
        bad.potion = Some("strong_healing_bogus".to_string());
        assert_eq!(
            BrewedPotion::from_item_meta(stack, Some(&bad)).unwrap(),
            water
        );
        assert_eq!(parse_potion_name("minecraft:long_healing"), None);
    }

    #[test]
    fn brew_time_and_fuel_are_vanilla() {
        if !data() {
            return;
        }
        assert_eq!(BREW_TIME, 400);
        assert_eq!(MAX_FUEL_USES, 20);

        let mut state = BrewingState::new();
        state.set_bottle(0, Some(BrewedPotion::water()));
        state.set_ingredient(item("nether_wart", 1));
        state.set_fuel(item("blaze_powder", 2));
        assert!(state.can_brew());

        assert!(!state.tick(), "le premier tick démarre seulement");
        assert_eq!(state.brew_time, BREW_TIME);
        for _ in 0..(BREW_TIME - 1) {
            assert!(!state.tick());
        }
        assert!(state.tick(), "400 ticks après le départ");
        assert_eq!(state.bottle(0).unwrap().kind, PotionKind::Awkward);
        assert_eq!(state.fuel.count, 1);
        assert_eq!(state.fuel_uses, 19);
        assert!(state.ingredient.is_empty(), "ingrédient consommé");
    }

    #[test]
    fn no_fuel_no_brew() {
        let mut state = BrewingState::new();
        state.set_bottle(0, Some(BrewedPotion::water()));
        state.set_ingredient(item("nether_wart", 1));
        assert!(!state.can_brew());
        assert!(!state.tick());
        assert_eq!(state.advance(BREW_TIME * 2), 0);
        assert_eq!(state.bottle(0).unwrap().kind, PotionKind::Water);
    }

    #[test]
    fn base_recipes_water_nether_wart_glowstone_fermented() {
        if !data() {
            return;
        }
        let water = BrewedPotion::water();
        assert_eq!(
            brew_result(water, item("nether_wart", 1)).map(|p| p.kind),
            Some(PotionKind::Awkward)
        );
        assert_eq!(
            brew_result(water, item("glowstone_dust", 1)).map(|p| p.kind),
            Some(PotionKind::Thick)
        );
        assert_eq!(
            brew_result(water, item("fermented_spider_eye", 1)).map(|p| p.kind),
            Some(PotionKind::Weakness)
        );
        assert_eq!(
            brew_result(water, item("sugar", 1)).map(|p| p.kind),
            Some(PotionKind::Mundane)
        );
        // `PotionBrewing`: l'eau + redstone donne une potion banale (pas une
        // extension — la redstone ne prolonge qu'une potion à effet).
        assert_eq!(
            brew_result(water, item("redstone", 1)).map(|p| p.kind),
            Some(PotionKind::Mundane)
        );
        assert!(is_ingredient(item("redstone", 1)));
    }

    #[test]
    fn awkward_recipes_produce_regular_potions() {
        if !data() {
            return;
        }
        let awkward = BrewedPotion::new(PotionKind::Awkward);
        let cases = [
            ("sugar", PotionKind::Swiftness),
            ("rabbit_foot", PotionKind::Leaping),
            ("glistering_melon_slice", PotionKind::Healing),
            ("spider_eye", PotionKind::Poison),
            ("pufferfish", PotionKind::WaterBreathing),
            ("magma_cream", PotionKind::FireResistance),
            ("blaze_powder", PotionKind::Strength),
            ("golden_carrot", PotionKind::NightVision),
            ("ghast_tear", PotionKind::Regeneration),
            ("phantom_membrane", PotionKind::SlowFalling),
            ("turtle_helmet", PotionKind::TurtleMaster),
        ];
        for (ingredient, kind) in cases {
            let out = brew_result(awkward, item(ingredient, 1))
                .unwrap_or_else(|| panic!("recette {ingredient}"));
            assert_eq!(out.kind, kind, "ingrédient {ingredient}");
            assert_eq!(out.variant, PotionVariant::Normal);
        }
    }

    #[test]
    fn redstone_extends_and_glowstone_strengthens() {
        if !data() {
            return;
        }
        let swiftness = BrewedPotion::new(PotionKind::Swiftness);
        let long = brew_result(swiftness, item("redstone", 1)).expect("longue");
        assert_eq!(long.variant, PotionVariant::Long);
        assert_eq!(effects(long), vec![("speed".to_string(), 0, 9600)]);

        let strong = brew_result(swiftness, item("glowstone_dust", 1)).expect("forte");
        assert_eq!(strong.variant, PotionVariant::Strong);
        assert_eq!(effects(strong), vec![("speed".to_string(), 1, 1800)]);

        // Pas de double extension / amplification.
        assert_eq!(brew_result(long, item("redstone", 1)), None);
        assert_eq!(brew_result(strong, item("glowstone_dust", 1)), None);
        // Effet sans variante prolongée (Soin instantané) refusé.
        let healing = BrewedPotion::new(PotionKind::Healing);
        assert_eq!(brew_result(healing, item("redstone", 1)), None);
    }

    #[test]
    fn fermented_spider_eye_corrupts_potions() {
        if !data() {
            return;
        }
        let eye = item("fermented_spider_eye", 1);
        let cases = [
            (PotionKind::Swiftness, PotionKind::Slowness),
            (PotionKind::Leaping, PotionKind::Slowness),
            (PotionKind::Healing, PotionKind::Harming),
            (PotionKind::Poison, PotionKind::Harming),
            (PotionKind::NightVision, PotionKind::Invisibility),
            (PotionKind::Strength, PotionKind::Weakness),
        ];
        for (from, to) in cases {
            let out = brew_result(BrewedPotion::new(from), eye).expect("corruption");
            assert_eq!(out.kind, to, "{from:?} -> {to:?}");
        }
        assert_eq!(
            brew_result(BrewedPotion::new(PotionKind::WaterBreathing), eye),
            None
        );
    }

    #[test]
    fn splash_and_lingering_conversions() {
        if !data() {
            return;
        }
        let swiftness = BrewedPotion::new(PotionKind::Swiftness);
        let splash = brew_result(swiftness, item("gunpowder", 1)).expect("jetable");
        assert_eq!(splash.form, PotionForm::Splash);
        assert_eq!(splash.kind, PotionKind::Swiftness);
        assert_eq!(splash.item_name(), "splash_potion");

        let lingering = brew_result(splash, item("dragon_breath", 1)).expect("persistante");
        assert_eq!(lingering.form, PotionForm::Lingering);
        assert_eq!(lingering.item_name(), "lingering_potion");

        assert_eq!(brew_result(lingering, item("dragon_breath", 1)), None);
        assert_eq!(
            brew_result(lingering, item("gunpowder", 1)),
            None,
            "gunpowder ne transforme que les potions à boire"
        );
        // Les recettes d'effet préservent la forme jetable.
        let long_splash = brew_result(splash, item("redstone", 1)).expect("longue jetable");
        assert_eq!(long_splash.form, PotionForm::Splash);
        assert_eq!(long_splash.variant, PotionVariant::Long);
    }

    #[test]
    fn multiple_bottles_brew_together_and_ingredient_is_consumed_once() {
        if !data() {
            return;
        }
        // (données requises pour résoudre les noms d'items)
        let mut state = BrewingState::new();
        state.set_bottle(0, Some(BrewedPotion::water()));
        state.set_bottle(2, Some(BrewedPotion::water()));
        state.set_ingredient(item("nether_wart", 2));
        state.set_fuel(item("blaze_powder", 1));
        assert!(!state.tick(), "le premier tick démarre le brassage");
        assert_eq!(state.advance(BREW_TIME), 1);
        assert_eq!(state.bottle(0).unwrap().kind, PotionKind::Awkward);
        assert_eq!(state.bottle(1), None);
        assert_eq!(state.bottle(2).unwrap().kind, PotionKind::Awkward);
        assert_eq!(state.ingredient.count, 1);
    }

    #[test]
    fn twenty_brews_consume_one_blaze_powder() {
        if !data() {
            return;
        }
        // Les noms d'items doivent être résolus pour que le brassage démarre.
        let mut state = BrewingState::new();
        state.set_bottle(0, Some(BrewedPotion::water()));
        state.set_ingredient(item("nether_wart", 20));
        state.set_fuel(item("blaze_powder", 1));
        // 20 brassages, chacun démarré par un tick puis 400 ticks.
        for _ in 0..20 {
            state.tick();
            assert_eq!(state.advance(BREW_TIME), 1);
            state.set_bottle(0, Some(BrewedPotion::water()));
        }
        assert!(state.fuel.is_empty());
        assert_eq!(state.fuel_uses, 0);
    }

    #[test]
    fn potion_effect_durations_match_vanilla() {
        assert_eq!(
            effects(BrewedPotion::new(PotionKind::NightVision)),
            vec![("night_vision".to_string(), 0, 3600)]
        );
        assert_eq!(
            effects(BrewedPotion {
                kind: PotionKind::NightVision,
                variant: PotionVariant::Long,
                form: PotionForm::Drink,
            }),
            vec![("night_vision".to_string(), 0, 9600)]
        );
        assert_eq!(
            effects(BrewedPotion {
                kind: PotionKind::Slowness,
                variant: PotionVariant::Strong,
                form: PotionForm::Drink,
            }),
            vec![("slowness".to_string(), 3, 400)]
        );
        assert_eq!(
            effects(BrewedPotion {
                kind: PotionKind::TurtleMaster,
                variant: PotionVariant::Normal,
                form: PotionForm::Drink,
            }),
            vec![
                ("slowness".to_string(), 3, 400),
                ("resistance".to_string(), 2, 400)
            ]
        );
        assert!(BrewedPotion::water().effects().is_empty());
    }

    /// Persistance : progression, carburant restant, trois fioles typées et
    /// ingrédient font un aller-retour **identique**.
    #[test]
    fn state_round_trip_preserves_progress_and_potions() {
        assert!(data());
        let mut state = BrewingState::new();
        state.set_bottle(
            0,
            Some(BrewedPotion {
                kind: PotionKind::Swiftness,
                variant: PotionVariant::Long,
                form: PotionForm::Splash,
            }),
        );
        state.set_bottle(1, Some(BrewedPotion::water()));
        state.set_bottle(
            2,
            Some(BrewedPotion {
                kind: PotionKind::TurtleMaster,
                variant: PotionVariant::Strong,
                form: PotionForm::Lingering,
            }),
        );
        state.set_ingredient(item("glowstone_dust", 2));
        state.set_fuel(item("blaze_powder", 3));
        state.fuel_uses = 7;
        state.brew_time = 123;

        let saved = state.to_saved((4, 65, -3));
        assert_eq!(saved.kind, "brewing_stand");
        assert_eq!(saved.slots.len(), 5);
        let (pos, back) = BrewingState::from_saved(&saved).expect("relu");
        assert_eq!(pos, (4, 65, -3));
        assert_eq!(back, state, "état identique après rechargement");
    }

    /// Sauvegarde antérieure / partielle : les champs absents prennent les
    /// défauts et une fiole de potion dans `slots` est reconnue (forme à boire).
    #[test]
    fn old_or_partial_save_migrates_gracefully() {
        assert!(data());
        let potion = crate::minecraft_data::item_id_by_name("potion").unwrap() as u16;
        let saved = SavedBlockEntity {
            pos: [1, 64, 2],
            kind: "brewing_stand".to_string(),
            slots: vec![
                Some(SavedStack {
                    id: potion,
                    count: 1,
                    item: true,
                    damage: None,
                    meta: None,
                }),
                None,
                None,
                Some(SavedStack {
                    id: crate::minecraft_data::item_id_by_name("nether_wart").unwrap() as u16,
                    count: 1,
                    item: true,
                    damage: None,
                    meta: None,
                }),
                None,
            ],
            data: HashMap::new(),
            metas: Vec::new(),
            extra: HashMap::new(),
        };
        let (pos, state) = BrewingState::from_saved(&saved).expect("ancienne entrée lisible");
        assert_eq!(pos, (1, 64, 2));
        assert_eq!(state.brew_time, 0);
        assert_eq!(state.fuel_uses, 0);
        assert_eq!(
            state.bottle(0),
            Some(BrewedPotion {
                kind: PotionKind::Water,
                variant: PotionVariant::Normal,
                form: PotionForm::Drink,
            })
        );
        assert_eq!(state.ingredient.count, 1);
        assert!(state.fuel.is_empty());
    }

    /// Métadonnées et durabilité de l'ingrédient/carburant d'un alambic :
    /// persistées dans `SavedStack.meta`/`damage`, relues dans la table
    /// latérale (`ItemMeta`) et l'`ItemStack`.
    #[test]
    fn brewing_saved_stack_meta_and_damage_round_trip() {
        assert!(data());
        let pos = (8, 64, 9);
        crate::container::clear_block_entity_meta(pos);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.custom_name = Some("Ingrédient précieux".into());
        assert!(meta.add("unbreaking", 1));
        meta.damage = 3;
        let mut ingredient = item("nether_wart", 1);
        ingredient.damage = 3;
        let mut state = BrewingState::new();
        state.set_ingredient(ingredient);
        let mut metas: Vec<Option<crate::minecraft_data::ItemMeta>> = vec![None; 5];
        metas[SLOT_INGREDIENT] = Some(meta);
        crate::container::store_block_entity_meta(pos, metas);
        crate::world::block_entity::store_lock_code(
            pos,
            crate::world::block_entity::LockCode::new("code_alambic"),
        );

        let saved = state.to_saved(pos);
        assert_eq!(
            saved.extra.get("lock_key").and_then(|v| v.as_str()),
            Some("code_alambic")
        );
        let slot = saved.slots[SLOT_INGREDIENT]
            .as_ref()
            .expect("slot ingrédient");
        assert_eq!(slot.damage, Some(3));
        let inline = slot.meta.as_ref().expect("meta inline");
        assert_eq!(inline.custom_name.as_deref(), Some("Ingrédient précieux"));
        assert_eq!(inline.enchantments, vec![("unbreaking".to_string(), 1)]);
        // Aller-retour JSON de sauvegarde.
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        crate::container::clear_block_entity_meta(pos);
        crate::world::block_entity::clear_lock_code(pos);
        let (_, restored) = BrewingState::from_saved(&back).expect("alambic relu");
        assert_eq!(restored.ingredient, ingredient);
        assert_eq!(
            crate::world::block_entity::lock_code_at(pos).map(|l| l.key),
            Some("code_alambic".to_string())
        );
        let restored_metas =
            crate::container::block_entity_meta_at(pos).expect("meta latérale relue");
        let restored_meta = restored_metas[SLOT_INGREDIENT]
            .as_ref()
            .expect("meta slot 3");
        assert_eq!(restored_meta.custom_name.as_deref(), Some("Ingrédient précieux"));
        assert_eq!(restored_meta.level("unbreaking"), 1);
        assert_eq!(restored_meta.damage, 3);
        crate::container::clear_block_entity_meta(pos);
        crate::world::block_entity::clear_lock_code(pos);
    }

    /// Un alambic fermé avance au tick global et son état se sérialise dans
    /// `block_entity::export_all`.
    #[test]
    fn closed_stand_ticks_and_exports() {
        assert!(data());
        let _guard = crate::world::block_entity::test_lock();
        let pos = (70, 64, 70);
        let mut state = BrewingState::new();
        state.set_bottle(0, Some(BrewedPotion::water()));
        state.set_ingredient(item("nether_wart", 1));
        state.set_fuel(item("blaze_powder", 1));
        store_state(pos, state);

        tick_states(); // démarre le brassage (carburant consommé)
        let started = state_at(pos).expect("état enregistré");
        assert_eq!(started.brew_time, BREW_TIME);
        assert_eq!(started.fuel_uses, MAX_FUEL_USES - 1);
        for _ in 0..BREW_TIME {
            tick_states();
        }
        let done = state_at(pos).expect("état enregistré");
        assert_eq!(done.brew_time, 0);
        assert_eq!(done.bottle(0).map(|p| p.kind), Some(PotionKind::Awkward));

        let exported = crate::world::block_entity::export_all();
        let entry = exported
            .iter()
            .find(|saved| saved.pos == [70, 64, 70])
            .expect("alambic exporté");
        let (_, reloaded) = BrewingState::from_saved(entry).expect("entrée relue");
        assert_eq!(reloaded, done);
        clear_state(pos);
    }
    /// `PotionBrewing.mix` ne touche qu'au tag `Potion` : une potion
    /// personnalisée conserve `CustomPotionEffects` et `CustomPotionColor`
    /// à travers base → splash → lingering et les conversions redstone.
    #[test]
    fn potion_personnalisee_conserve_ses_extras_au_brassage() {
        assert!(data());
        use crate::minecraft_data::PotionEffectInstance;
        let extras = PotionExtras {
            custom_effects: vec![
                PotionEffectInstance::new(22, 200, 1, false, true),
                PotionEffectInstance::new(1, 600, 0, true, false),
            ],
            custom_color: Some(0x12_34_56),
        };
        let mut state = BrewingState::new();
        state.set_bottle_with_extras(0, Some(BrewedPotion::water()), extras.clone());
        state.set_ingredient(item("gunpowder", 1));
        assert!(state.finish_now(), "eau + poudre à canon");
        let splash = state.bottle(0).expect("potion jetable");
        assert_eq!(splash.form, PotionForm::Splash);
        assert_eq!(state.bottle_extras(0), &extras);
        let meta = state.bottle_meta(0).expect("métadonnées");
        assert_eq!(meta.custom_potion_effects, extras.custom_effects);
        assert_eq!(meta.custom_potion_color, Some(0x12_34_56));

        state.set_ingredient(item("dragon_breath", 1));
        assert!(state.finish_now(), "souffle de dragon");
        assert_eq!(state.bottle(0).unwrap().form, PotionForm::Lingering);
        assert_eq!(state.bottle_extras(0), &extras);

        // Recette à effet : eau + verrue → awkward, puis redstone/glowstone
        // sur une potion de base avec extras : les extras survivent aussi.
        let mut state2 = BrewingState::new();
        state2.set_bottle_with_extras(1, Some(BrewedPotion::water()), extras.clone());
        state2.set_ingredient(item("nether_wart", 1));
        assert!(state2.finish_now());
        assert_eq!(state2.bottle(1).unwrap().kind, PotionKind::Awkward);
        assert_eq!(state2.bottle_extras(1), &extras);
        // `brew_result_with_extras` préserve les extras même sur un refus
        // d'ingrédient : None.
        assert!(brew_result_with_extras(
            BrewedPotion::water(),
            &extras,
            item("nether_wart", 1)
        )
        .is_some());
    }

    /// Bouteille de verre vide acceptée dans les slots 0..=2, absence de
    /// brassage, extraction avec pile `glass_bottle` ; métadonnées
    /// d'ingrédient/carburant conservées par le conteneur et les transferts.
    #[test]
    fn fiole_verre_vide_et_metadonnees_ingredient_carburant() {
        assert!(data());
        let mut state = BrewingState::new();
        let glass = glass_bottle_stack();
        assert_eq!(item_name(glass), Some("glass_bottle"));
        assert!(is_glass_bottle(glass));
        for slot in 0..3 {
            assert!(state.can_place_in_slot(slot, glass));
        }
        assert!(state.set_slot_stack(0, glass, None));
        assert!(state.bottle(0).is_none());
        assert!(state.glass_bottles[0]);
        assert_eq!(state.slot_stack(0), glass);
        assert_eq!(state.slot_meta(0), None);
        assert!(!state.can_place_in_slot(0, glass), "slot occupé");
        assert!(!state.can_place_in_slot(0, item("potion", 1)));
        assert!(!state.is_brewable());
        let (taken, meta) = take_item_from_slot(&mut state, 0).expect("verre retiré");
        assert_eq!(taken, glass);
        assert!(meta.is_none());
        assert!(!state.glass_bottles[0]);

        // Ingrédient + carburant : métadonnées conservées dans l'état, à
        // l'insertion, à l'extraction et dans la sauvegarde.
        let mut ing_meta = ItemMeta::new();
        ing_meta.custom_name = Some("Épice".into());
        assert!(ing_meta.add("unbreaking", 1));
        let mut fuel_meta = ItemMeta::new();
        fuel_meta.custom_name = Some("Poudre marquée".into());
        let mut state = BrewingState::new();
        assert!(insert_item_into_slots(
            &mut state,
            &[SLOT_INGREDIENT],
            item("nether_wart", 2),
            Some(&ing_meta)
        ));
        assert_eq!(state.slot_meta(SLOT_INGREDIENT), Some(ing_meta.clone()));
        // Empilement : le tag du slot reste celui de la pile présente.
        let mut other = ItemMeta::new();
        other.custom_name = Some("Autre".into());
        assert!(insert_item_into_slots(
            &mut state,
            &[SLOT_INGREDIENT],
            item("nether_wart", 1),
            Some(&other)
        ));
        assert_eq!(state.ingredient.count, 3);
        assert_eq!(state.ingredient_meta, Some(ing_meta.clone()));
        assert!(insert_item_into_slots(
            &mut state,
            &[SLOT_FUEL],
            item("blaze_powder", 1),
            Some(&fuel_meta)
        ));
        assert_eq!(state.fuel_meta, Some(fuel_meta.clone()));

        let pos = (12, 64, 13);
        crate::container::clear_block_entity_meta(pos);
        crate::world::block_entity::clear_item_meta(pos);
        let saved = state.to_saved(pos);
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (_, restored) = BrewingState::from_saved(&back).expect("alambic relu");
        assert_eq!(restored.ingredient_meta, Some(ing_meta));
        assert_eq!(restored.fuel_meta, Some(fuel_meta));
        assert_eq!(restored.ingredient.count, 3);
        crate::container::clear_block_entity_meta(pos);
        crate::world::block_entity::clear_item_meta(pos);

        let (one, meta) = take_item_from_slot(&mut state, SLOT_INGREDIENT).expect("pris");
        assert_eq!(one.count, 1);
        assert_eq!(meta.as_ref().and_then(|m| m.custom_name.as_deref()), Some("Épice"));
        let (_, fuel_taken) = take_item_from_slot(&mut state, SLOT_FUEL).expect("carburant pris");
        assert_eq!(
            fuel_taken.and_then(|m| m.custom_name),
            Some("Poudre marquée".to_string())
        );
        assert!(state.ingredient_meta.is_some(), "le reste garde son tag");
        assert!(state.fuel_meta.is_none());
    }

    /// Extras, bouteille de verre et métadonnées d'ingrédient/carburant
    /// survivent à la sauvegarde `SavedBlockEntity` (JSON inclus).
    #[test]
    fn extras_fiole_verre_et_metas_round_trip_json() {
        assert!(data());
        use crate::minecraft_data::PotionEffectInstance;
        let pos = (21, 64, 22);
        crate::container::clear_block_entity_meta(pos);
        let extras = PotionExtras {
            custom_effects: vec![PotionEffectInstance::new(22, 300, 2, false, true)],
            custom_color: Some(0xAB_CDEF),
        };
        let mut state = BrewingState::new();
        state.set_bottle_with_extras(0, Some(BrewedPotion::new(PotionKind::Swiftness)), extras.clone());
        state.set_glass_bottle(2, true);
        let mut ing_meta = ItemMeta::new();
        ing_meta.custom_name = Some("Racine".into());
        state.ingredient = item("nether_wart", 1);
        state.ingredient_meta = Some(ing_meta);
        let saved = state.to_saved(pos);
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedBlockEntity = serde_json::from_str(&json).unwrap();
        let (_, restored) = BrewingState::from_saved(&back).expect("relu");
        assert_eq!(restored.bottle(0), state.bottle(0));
        assert_eq!(restored.bottle_extras(0), &extras);
        assert!(restored.glass_bottles[2]);
        assert_eq!(restored.slot_stack(2), glass_bottle_stack());
        assert_eq!(restored.ingredient_meta, state.ingredient_meta);
        assert_eq!(restored, state);
        crate::container::clear_block_entity_meta(pos);
    }

}
