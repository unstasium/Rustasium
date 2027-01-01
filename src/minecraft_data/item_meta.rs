// minecraft_data/item_meta.rs - Métadonnées d'item (enchantements, nom, dégâts,
// réparation, trim, incassable) indépendantes de l'inventaire.
//
// Ce module est **pur** : aucune dépendance à l'inventaire, au monde, à l'UI ou
// au rendu. Il fournit le modèle et les conversions NBT 1.20.1, afin qu'un futur
// `ItemStack` puisse porter un `ItemMeta` et rendre persistants :
//   - les enchantements (silk touch, fortune, table, enclume) ;
//   - les noms personnalisés et le lore (`display.Lore`) ;
//   - les dégâts et le coût de réparation (pénalité de travail antérieur) ;
//   - les armures trimmées (`Trim`) ;
//   - l'incassable (`Unbreakable`) ;
//   - les feux d'artifice (`Fireworks` d'une fusée, `Explosion` d'une étoile).
//
// Forme NBT 1.20.1 (tags posés directement sur le compound de l'item) :
//   Enchantments: [{id:"minecraft:sharpness", lvl:5s}, …]
//   display: {Name:'{"text":"…"}'}      (ancienne forme, 1.20.1)
//   custom_name: '{"text":"…"}'         (nouvelle forme, acceptée en lecture)
//   Damage: 42
//   RepairCost: 3
//   Trim: {pattern:"minecraft:coast", material:"minecraft:gold"}
//   Unbreakable: 1b
//   BlockEntityTag: {id:"minecraft:banner", Patterns:[{Pattern:"cre", Color:14}, …]}
//   BlockEntityTag.Bees (ruche/nid, `copy_nbt`) + BlockStateTag.honey_level
//   (`copy_state`) : aller-retour du butin Silk Touch.
//       (bannière : `BannerBlockEntity.TAG_PATTERNS` ; hashname + `DyeColor.id`)
//   BlockEntityTag: {id:"minecraft:banner", Base:14, Patterns:[…]}
//       (bouclier décoré : `ShieldItem.TAG_BASE_COLOR` + motifs de la bannière)
//   BlockEntityTag: {sherds:["minecraft:brick", "minecraft:heart_pottery_sherd", …]}
//       (pot décoré : `DecoratedPotBlockEntity.Decorations.save` ; ordre back, left, right, front)
//
// Les identifiants d'enchantement sont stockés sous forme **courte**
// (`sharpness`, sans namespace), comme le registre [`super::enchant`]. La
// lecture retire `minecraft:`, l'écriture le rajoute.
//
// Préservation des tags inconnus : `from_nbt` ignore les champs qu'il ne connaît
// pas, et [`ItemMeta::to_nbt_preserving`] / [`ItemMeta::write_to_nbt`] réécrivent
// les champs connus **dans** un compound existant sans toucher au reste.

use mc_anvil::nbt::Tag;

use super::enchant::{can_enchant, max_level};

/// Un enchantement appliqué, avec son niveau.
///
/// `id` est canonique et **sans namespace** (`sharpness`) ; utilisez
/// [`EnchantmentInstance::new`] pour normaliser un identifiant éventuellement
/// préfixé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnchantmentInstance {
    pub id: String,
    pub level: i32,
}

impl EnchantmentInstance {
    /// Crée une instance en normalisant `id` (`minecraft:sharpness` ->
    /// `sharpness`).
    pub fn new(id: &str, level: i32) -> Self {
        Self {
            id: normalize(id).to_string(),
            level,
        }
    }
}

/// Projectile chargé dans une arbalète (`CrossbowItem.ChargedProjectiles`).
///
/// Forme NBT 1.20.1 : une `List` de compounds `{id:"minecraft:arrow",
/// Count:1b, …}` (`ItemStack.save`). Le moteur conserve l'identité, le
/// compteur, le tag `Fireworks` d'une fusée chargée et les tags
/// `Potion`/`CustomPotionEffects`/`CustomPotionColor` d'une flèche trempée ;
/// les autres sous-tags (enchantements de flèche) ne sont pas modélisés.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargedProjectile {
    /// Identifiant d'item avec namespace (`minecraft:arrow`).
    pub id: String,
    pub count: u32,
    /// `Fireworks` porté par la pile chargée (fusée d'arbalète) : copié de
    /// `ItemStack.tag.Fireworks` (`CrossbowItem` conserve la pile entière).
    pub fireworks: Option<Fireworks>,
    /// `Potion` d'une flèche trempée chargée (`ItemStack.tag.Potion`).
    pub potion: Option<String>,
    /// `CustomPotionEffects` de la flèche trempée chargée.
    pub custom_potion_effects: Vec<PotionEffectInstance>,
    /// `CustomPotionColor` de la flèche trempée chargée.
    pub custom_potion_color: Option<i32>,
}

impl ChargedProjectile {
    pub fn new(id: &str, count: u32) -> Self {
        Self {
            id: id.to_string(),
            count,
            fireworks: None,
            potion: None,
            custom_potion_effects: Vec::new(),
            custom_potion_color: None,
        }
    }

    /// Pile chargée avec son tag `Fireworks` (fusée).
    pub fn with_fireworks(id: &str, count: u32, fireworks: Option<Fireworks>) -> Self {
        Self {
            id: id.to_string(),
            count,
            fireworks,
            potion: None,
            custom_potion_effects: Vec::new(),
            custom_potion_color: None,
        }
    }

    /// Pile de flèche trempée chargée : le tag `Potion` de la flèche est
    /// conservé (`CrossbowItem` copie la pile entière).
    pub fn with_potion(
        id: &str,
        count: u32,
        potion: Option<String>,
        custom_potion_effects: Vec<PotionEffectInstance>,
        custom_potion_color: Option<i32>,
    ) -> Self {
        Self {
            id: id.to_string(),
            count,
            fireworks: None,
            potion,
            custom_potion_effects,
            custom_potion_color,
        }
    }
}

/// Une ornementation d'armure (`smithing_trim`).
///
/// Les chaînes sont conservées telles quelles (namespace compris) pour que
/// l'aller-retour NBT soit exact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmorTrim {
    pub pattern: String,
    pub material: String,
}

/// Un motif de bannière posé sur l'item (`BannerBlockEntity` :
/// `Patterns[i] = {Pattern: <hashname>, Color: <DyeColor id>}`).
///
/// `pattern` est le **hashname court** de `BannerPattern` (`b`, `cre`…) et non
/// l'identifiant de registre (`base`, `creeper`) : c'est ce que Java écrit dans
/// `BlockEntityTag.Patterns` et ce que `BannerPattern.byHash` relit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BannerPatternInstance {
    pub pattern: String,
    /// `DyeColor.getId()` (0 = blanc … 15 = noir).
    pub color: u8,
}

impl BannerPatternInstance {
    pub fn new(pattern: &str, color: u8) -> Self {
        Self {
            pattern: pattern.to_string(),
            color,
        }
    }
}

/// Forme d'une explosion de feu d'artifice
/// (`FireworkRocketItem.Shape`, 1.20.1).
///
/// La valeur NBT `Type` est un octet lu via `Shape.byId` :
/// `ByIdMap.continuous(..., OutOfBoundsStrategy.ZERO)` — toute valeur hors
/// `0..=4` retombe sur [`FireworkShape::SmallBall`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FireworkShape {
    SmallBall,
    LargeBall,
    Star,
    Creeper,
    Burst,
}

impl FireworkShape {
    /// `FireworkRocketItem.Shape.byId` (hors bornes → `SMALL_BALL`).
    pub fn by_id(id: i32) -> Self {
        match id {
            1 => Self::LargeBall,
            2 => Self::Star,
            3 => Self::Creeper,
            4 => Self::Burst,
            _ => Self::SmallBall,
        }
    }

    /// `Shape.getId()`.
    pub fn id(self) -> i32 {
        match self {
            Self::SmallBall => 0,
            Self::LargeBall => 1,
            Self::Star => 2,
            Self::Creeper => 3,
            Self::Burst => 4,
        }
    }

    /// `Shape.getName()` (clé de traduction `item.minecraft.firework_star.shape.*`).
    pub fn name(self) -> &'static str {
        match self {
            Self::SmallBall => "small_ball",
            Self::LargeBall => "large_ball",
            Self::Star => "star",
            Self::Creeper => "creeper",
            Self::Burst => "burst",
        }
    }

    /// Toutes les formes, dans l'ordre des identifiants Vanilla.
    pub const ALL: [Self; 5] = [
        Self::SmallBall,
        Self::LargeBall,
        Self::Star,
        Self::Creeper,
        Self::Burst,
    ];
}

/// Une explosion de feu d'artifice (`FireworkExplosion`, 1.20.1).
///
/// Forme NBT sur une **étoile** (`FireworkStarItem` : tag `Explosion`) et dans
/// chaque entrée de `Fireworks.Explosions` d'une **fusée** :
/// `{Type: byte, Colors: [int], FadeColors: [int], Trail: byte, Flicker: byte}`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FireworkExplosion {
    /// `Type` brut (octet) : conservé tel quel pour un aller-retour exact ;
    /// l'interprétation passe par [`FireworkExplosion::shape`].
    pub shape: u8,
    /// `Colors` (`DyeColor.getFireworkColor`, RGB 24 bits).
    pub colors: Vec<i32>,
    /// `FadeColors` (`FireworkStarFadeRecipe`).
    pub fade_colors: Vec<i32>,
    /// `Trail` (poussière de traînée).
    pub trail: bool,
    /// `Flicker` (scintillement).
    pub flicker: bool,
}

impl FireworkExplosion {
    pub fn new(
        shape: FireworkShape,
        colors: Vec<i32>,
        fade_colors: Vec<i32>,
        trail: bool,
        flicker: bool,
    ) -> Self {
        Self {
            shape: shape.id() as u8,
            colors,
            fade_colors,
            trail,
            flicker,
        }
    }

    /// `FireworkRocketItem.Shape.byId(getByte("Type"))`.
    pub fn shape(&self) -> FireworkShape {
        FireworkShape::by_id(self.shape as i32)
    }

    /// Une étoile sans `Colors` retombe sur le noir de `DyeColor.BLACK`
    /// (`getFireworkColor` = 1973019), comme `FireworkParticles.Starter`.
    pub fn colors_or_black(&self) -> Vec<i32> {
        if self.colors.is_empty() {
            vec![1973019]
        } else {
            self.colors.clone()
        }
    }
}

/// Tag `Fireworks` d'une fusée (`{Flight: byte, Explosions: [compound]}`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fireworks {
    /// `Flight` : durée `10 × (1 + Flight) + rand(6) + rand(7)`.
    pub flight: i8,
    pub explosions: Vec<FireworkExplosion>,
}

impl Fireworks {
    pub fn new(flight: i8, explosions: Vec<FireworkExplosion>) -> Self {
        Self {
            flight,
            explosions,
        }
    }

    /// `FireworkRocketEntity.hasExplosion` : liste non vide.
    pub fn has_explosion(&self) -> bool {
        !self.explosions.is_empty()
    }
}

// ── Potions (`PotionUtils` / `MobEffectInstance`, 1.20.1) ───────────────────

/// Une instance d'effet de potion (`MobEffectInstance`), dans sa forme NBT.
///
/// `effect_id` est l'identifiant **numérique** du registre `MobEffect`
/// (`MobEffects.register(1, "speed", …)`) : c'est ce que `Id` contient dans
/// `CustomPotionEffects` (`MobEffectInstance.save`, l.253-257).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PotionEffectInstance {
    /// `MobEffect` id (1 = speed, 6 = instant_health, 7 = instant_damage…).
    pub effect_id: i32,
    /// Amplificateur (`0` = niveau I).
    pub amplifier: i32,
    /// Durée en ticks (`1` pour un effet instantané).
    pub duration: i32,
    pub ambient: bool,
    /// `MobEffectInstance.isVisible` (`ShowParticles`, défaut vrai).
    pub show_particles: bool,
    /// `showIcon` (`ShowIcon`, défaut = `showParticles`).
    pub show_icon: bool,
}

impl PotionEffectInstance {
    /// `MobEffectInstance` vanilla d'un effet connu.
    pub fn new(
        effect_id: i32,
        duration: i32,
        amplifier: i32,
        ambient: bool,
        show_particles: bool,
    ) -> Self {
        Self {
            effect_id,
            amplifier,
            duration,
            ambient,
            show_particles,
            show_icon: show_particles,
        }
    }

    /// Nom d'effet court (`speed`, `instant_damage`…).
    pub fn name(&self) -> Option<&'static str> {
        mob_effect_name(self.effect_id)
    }

    /// Effet instantané (`MobEffect.isInstantenous`).
    pub fn is_instant(&self) -> bool {
        mob_effect_is_instant(self.effect_id)
    }

    /// Couleur de l'effet (`MobEffect.getColor`).
    pub fn color(&self) -> u32 {
        mob_effect_color(self.effect_id)
    }
}

/// Entrée `Effects` d'un ragoût suspect (`SuspiciousStewItem` : liste de
/// `{EffectId:int, EffectDuration:int}` ; durée par défaut 160 ticks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StewEffect {
    /// `MobEffect` id numérique (`MobEffect.getId`).
    pub effect_id: i32,
    /// `EffectDuration` en ticks (défaut 160 si absent du NBT).
    pub duration: i32,
}

/// Nom de registre court d'un `MobEffect` (`MobEffects.java`, ids 1..33).
pub fn mob_effect_name(id: i32) -> Option<&'static str> {
    Some(match id {
        1 => "speed",
        2 => "slowness",
        3 => "haste",
        4 => "mining_fatigue",
        5 => "strength",
        6 => "instant_health",
        7 => "instant_damage",
        8 => "jump_boost",
        9 => "nausea",
        10 => "regeneration",
        11 => "resistance",
        12 => "fire_resistance",
        13 => "water_breathing",
        14 => "invisibility",
        15 => "blindness",
        16 => "night_vision",
        17 => "hunger",
        18 => "weakness",
        19 => "poison",
        20 => "wither",
        21 => "health_boost",
        22 => "absorption",
        23 => "saturation",
        24 => "glowing",
        25 => "levitation",
        26 => "luck",
        27 => "unluck",
        28 => "slow_falling",
        29 => "conduit_power",
        30 => "dolphins_grace",
        31 => "bad_omen",
        32 => "hero_of_the_village",
        33 => "darkness",
        _ => return None,
    })
}

/// Identifiant numérique d'un effet (`MobEffect.getId`), namespace toléré.
pub fn mob_effect_id(name: &str) -> Option<i32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    (1..=33).find(|id| mob_effect_name(*id) == Some(name))
}

/// `MobEffect.getColor` (constantes de `MobEffects.java`).
pub fn mob_effect_color(id: i32) -> u32 {
    match id {
        1 => 3_402_751,
        2 => 9_154_528,
        3 => 14_270_531,
        4 => 4_866_583,
        5 => 16_762_624,
        6 | 23 => 16_262_179,
        7 => 11_101_546,
        8 => 16_646_020,
        9 => 5_578_058,
        10 => 13_458_603,
        11 => 9_520_880,
        12 => 16_750_848,
        13 => 10_017_472,
        14 => 16_185_078,
        15 => 2_039_587,
        16 => 12_779_366,
        17 => 5_797_459,
        18 => 4_738_376,
        19 => 8_889_187,
        20 => 7_561_558,
        21 => 16_284_963,
        22 => 2_445_989,
        24 => 9_740_385,
        25 => 13_565_951,
        26 => 5_882_118,
        27 => 12_624_973,
        28 => 15_978_425,
        29 => 1_950_417,
        30 => 8_954_814,
        31 => 745_784,
        32 => 4_521_796,
        33 => 2_696_993,
        _ => 0,
    }
}

/// `MobEffect.isInstantenous` (HEAL 6, HARM 7, SATURATION 23 seulement :
/// `InstantenousMobEffect` dans `MobEffects.java`).
pub fn mob_effect_is_instant(id: i32) -> bool {
    matches!(id, 6 | 7 | 23)
}

/// `PotionUtils.EMPTY_COLOR` (aucune potion / potion inconnue).
pub const EMPTY_POTION_COLOR: i32 = 16_253_176;
/// `PotionUtils.getColor` d'une liste d'effets vide.
pub const NO_EFFECT_POTION_COLOR: i32 = 3_694_022;

/// `PotionUtils.getColor(Collection<MobEffectInstance>)` (l.87-117).
pub fn potion_effects_color(effects: &[PotionEffectInstance]) -> i32 {
    let visible: Vec<&PotionEffectInstance> =
        effects.iter().filter(|e| e.show_particles).collect();
    if visible.is_empty() {
        return if effects.is_empty() {
            NO_EFFECT_POTION_COLOR
        } else {
            0
        };
    }
    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;
    let mut weight = 0i32;
    for effect in visible {
        let l = effect.amplifier + 1;
        let k = effect.color();
        r += (l * ((k >> 16) & 255) as i32) as f32 / 255.0;
        g += (l * ((k >> 8) & 255) as i32) as f32 / 255.0;
        b += (l * (k & 255) as i32) as f32 / 255.0;
        weight += l;
    }
    if weight == 0 {
        return 0;
    }
    let r = (r / weight as f32 * 255.0) as i32;
    let g = (g / weight as f32 * 255.0) as i32;
    let b = (b / weight as f32 * 255.0) as i32;
    (r << 16) | (g << 8) | b
}

/// Potions du registre (`Potions.java`) : (nom, `(effect_id, duration,
/// amplifier)`). Les potions de base sans effet sont présentes avec une liste
/// vide (`water`, `mundane`, `thick`, `awkward`).
pub fn potion_base_effects(name: &str) -> Option<Vec<PotionEffectInstance>> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let effect = |id: i32, duration: i32, amplifier: i32| {
        PotionEffectInstance::new(id, duration, amplifier, false, true)
    };
    let one = |id: i32, duration: i32, amplifier: i32| Some(vec![effect(id, duration, amplifier)]);
    let two = |a: (i32, i32, i32), b: (i32, i32, i32)| {
        Some(vec![effect(a.0, a.1, a.2), effect(b.0, b.1, b.2)])
    };
    let empty = || Some(Vec::new());
    match name {
        "empty" => empty(),
        "water" | "mundane" | "thick" | "awkward" => empty(),
        "night_vision" => one(16, 3600, 0),
        "long_night_vision" => one(16, 9600, 0),
        "invisibility" => one(14, 3600, 0),
        "long_invisibility" => one(14, 9600, 0),
        "leaping" => one(8, 3600, 0),
        "long_leaping" => one(8, 9600, 0),
        "strong_leaping" => one(8, 1800, 1),
        "fire_resistance" => one(12, 3600, 0),
        "long_fire_resistance" => one(12, 9600, 0),
        "swiftness" => one(1, 3600, 0),
        "long_swiftness" => one(1, 9600, 0),
        "strong_swiftness" => one(1, 1800, 1),
        "slowness" => one(2, 1800, 0),
        "long_slowness" => one(2, 4800, 0),
        "strong_slowness" => one(2, 400, 3),
        "turtle_master" => two((2, 400, 3), (11, 400, 2)),
        "long_turtle_master" => two((2, 800, 3), (11, 800, 2)),
        "strong_turtle_master" => two((2, 400, 5), (11, 400, 3)),
        "water_breathing" => one(13, 3600, 0),
        "long_water_breathing" => one(13, 9600, 0),
        "healing" => one(6, 1, 0),
        "strong_healing" => one(6, 1, 1),
        "harming" => one(7, 1, 0),
        "strong_harming" => one(7, 1, 1),
        "poison" => one(19, 900, 0),
        "long_poison" => one(19, 1800, 0),
        "strong_poison" => one(19, 432, 1),
        "regeneration" => one(10, 900, 0),
        "long_regeneration" => one(10, 1800, 0),
        "strong_regeneration" => one(10, 450, 1),
        "strength" => one(5, 3600, 0),
        "long_strength" => one(5, 9600, 0),
        "strong_strength" => one(5, 1800, 1),
        "weakness" => one(18, 1800, 0),
        "long_weakness" => one(18, 4800, 0),
        "luck" => one(26, 6000, 0),
        "slow_falling" => one(28, 1800, 0),
        "long_slow_falling" => one(28, 4800, 0),
        _ => None,
    }
}

/// `PotionUtils.getPotion(...) == Potions.EMPTY` : tag absent ou nom inconnu.
pub fn potion_is_empty(name: Option<&str>) -> bool {
    match name {
        None => true,
        Some(name) => {
            let name = name.strip_prefix("minecraft:").unwrap_or(name);
            name == "empty" || potion_base_effects(name).is_none()
        }
    }
}

/// `MobEffect.applyInstantenousEffect` (l.79-96) : dégâts et soin calculés pour
/// un effet instantané, en tenant compte de l'inversion mort-vivant.
///
/// `scale` est `d1` (`1 − sqrt(dist)/4`) pour une potion jetable ou `0.5`
/// pour un nuage. Rend `(dégâts, soin)` — un seul des deux est non nul.
pub fn instant_effect_values(
    effect_name: &str,
    amplifier: i32,
    scale: f64,
    inverted_heal_and_harm: bool,
) -> (f32, f32) {
    let name = effect_name
        .strip_prefix("minecraft:")
        .unwrap_or(effect_name);
    let amplifier = amplifier.max(0).min(30);
    let amount = |base: i64, scale: f64| -> f32 {
        ((scale * (base << amplifier) as f64 + 0.5) as i64)
            .clamp(0, i32::MAX as i64) as f32
    };
    match name {
        "instant_health" => {
            if inverted_heal_and_harm {
                (amount(6, scale), 0.0)
            } else {
                (0.0, amount(4, scale))
            }
        }
        "instant_damage" => {
            if inverted_heal_and_harm {
                (0.0, amount(4, scale))
            } else {
                (amount(6, scale), 0.0)
            }
        }
        _ => (0.0, 0.0),
    }
}

/// Pile stockée dans `BlockEntityTag.Items` d'une boîte de shulker
/// (`ContainerHelper.saveAllItems` / `ItemStack.save`).
///
/// Forme Vanilla 1.20.1 d'une entrée : `{Slot: byte, id: "minecraft:…",
/// Count: byte, tag: {…}}`. Le `tag` imbriqué est modélisé par un `ItemMeta`
/// (récursif : une boîte de shulker peut contenir une autre boîte de shulker,
/// même si `ShulkerBoxSlot.mayPlace` interdit la pose en jeu) ; `raw_tag`
/// conserve le compound brut encodé en hexadécimal pour les champs inconnus.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlockEntityItem {
    /// `Slot` (0..26 pour une boîte de shulker).
    pub slot: i32,
    /// Identifiant Java complet (`minecraft:stone`, `minecraft:diamond_sword`).
    pub id: String,
    pub count: u8,
    /// `Damage` de la pile (miroir de `meta.damage`).
    pub damage: i32,
    /// `tag` imbriqué décodé (champs connus).
    pub meta: Option<Box<ItemMeta>>,
    /// Compound `tag` brut complet encodé en hexadécimal (champs inconnus).
    pub raw_tag: Option<String>,
}

/// Données d'un seau de mob (`Bucketable.saveToBucketTag` / `loadFromBucketTag`).
///
/// Champs Vanilla 1.20.1 portés au tag racine de la pile :
///   `Health` (Float), `Age` (Int, axolotl/têtard), `Variant` (Int, axolotl),
///   `BucketVariantTag` (Int, poisson tropical), `HuntingCooldown` (Long,
///   axolotl), et les drapeaux communs de `Bucketable.saveDefaultDataToBucketTag`
///   (`NoAI`, `Silent`, `NoGravity`, `Glowing`, `Invulnerable`, booléens écrits
///   seulement s'ils sont vrais). Le nom personnalisé passe par
///   `ItemStack.setHoverName` → `ItemMeta::custom_name` (`display.Name`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BucketTag {
    /// `Health` (PV du mob au moment de la capture ; absent = PV par défaut).
    pub health: Option<f32>,
    /// `Age` (`AgeableMob.getAge()` pour l'axolotl, `Tadpole.age` pour le têtard).
    pub age: Option<i32>,
    /// `Variant` (`Axolotl.Variant.getId()`, 0..=4).
    pub variant: Option<i32>,
    /// `BucketVariantTag` (`TropicalFish.getPackedVariant()`).
    pub bucket_variant_tag: Option<i32>,
    /// `HuntingCooldown` (ticks restants de `HAS_HUNTING_COOLDOWN` de l'axolotl).
    pub hunting_cooldown: Option<i64>,
    /// `NoAI` (écrit seulement si vrai à la capture).
    pub no_ai: Option<bool>,
    /// `Silent`.
    pub silent: Option<bool>,
    /// `NoGravity`.
    pub no_gravity: Option<bool>,
    /// `Glowing`.
    pub glowing: Option<bool>,
    /// `Invulnerable`.
    pub invulnerable: Option<bool>,
}

impl Eq for BucketTag {}

impl BucketTag {
    pub fn is_empty(&self) -> bool {
        self.health.is_none()
            && self.age.is_none()
            && self.variant.is_none()
            && self.bucket_variant_tag.is_none()
            && self.hunting_cooldown.is_none()
            && self.no_ai.is_none()
            && self.silent.is_none()
            && self.no_gravity.is_none()
            && self.glowing.is_none()
            && self.invulnerable.is_none()
    }
}

/// Métadonnées complètes d'un item (hors compteur de pile et id d'item).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ItemMeta {
    pub enchantments: Vec<EnchantmentInstance>,
    pub custom_name: Option<String>,
    /// `display.Lore` (`ItemStack.TAG_LORE`) : lignes de lore en texte brut
    /// (styles/couleurs des composants JSON résolus en texte à la lecture,
    /// comme `custom_name`). Affichées en violet foncé dans l'infobulle.
    pub lore: Vec<String>,
    /// `display.color` (`DyeableLeatherItem.TAG_COLOR`) d'une armure en cuir.
    /// `None` = pas de teinte explicite ; `DyeableLeatherItem.getColor`
    /// retombe alors sur `DEFAULT_LEATHER_COLOR` (10511680 = 0xA06540).
    pub display_color: Option<i32>,
    /// Dégâts accumulés (0 = neuf). `Damage` en NBT.
    pub damage: i32,
    /// Pénalité de travail antérieur (`RepairCost` en NBT).
    pub repair_cost: i32,
    pub trim: Option<ArmorTrim>,
    pub unbreakable: bool,
    /// `HideFlags` (`ItemStack.TAG_HIDE_FLAGS`) : masque des sections
    /// d'infobulle masquées (`ItemStack.TooltipPart.getMask()`, 1 << ordinal).
    /// `0` = rien de masqué. La bannière funeste masque `ADDITIONAL` (32).
    pub hide_flags: i32,
    /// `MapItem.getMapId` : `tag.map` d'une carte remplie.
    pub map_id: Option<i32>,
    /// `MapItem.MAP_SCALE_TAG` (`map_scale_direction`) : zoom à la prise de
    /// la table de cartographie / `onCraftedBy`.
    pub map_scale_direction: i32,
    /// `MapItem.MAP_LOCK_TAG` (`map_to_lock`) : verrouillage.
    pub map_to_lock: bool,
    /// `BlockEntityTag.Patterns` d'une bannière (couches, sans la base : la
    /// couleur de base vient du bloc/item). Vide = bannière unie.
    pub patterns: Vec<BannerPatternInstance>,
    /// `BlockEntityTag.Base` (`DyeColor.getId()`) d'un **bouclier décoré**
    /// (`ShieldDecorationRecipe`). `None` sur une bannière (la base vient du
    /// bloc) et sur un bouclier uni ; `ShieldItem.getColor` retombe sur blanc.
    pub shield_base: Option<u8>,
    /// `CrossbowItem.isCharged` (`Charged` en NBT, Byte).
    pub charged: bool,
    /// `CrossbowItem.getChargedProjectiles` (`ChargedProjectiles`, liste de
    /// piles). Vide tant que l'arbalète n'est pas chargée.
    pub charged_projectiles: Vec<ChargedProjectile>,
    /// `Fireworks` d'une **fusée de feu d'artifice** (`FireworkRocketItem`) :
    /// `{Flight, Explosions}`.
    pub fireworks: Option<Fireworks>,
    /// `Explosion` d'une **étoile de feu d'artifice** (`FireworkStarItem`).
    pub firework_explosion: Option<FireworkExplosion>,
    /// `Potion` (`PotionUtils.TAG_POTION`) : identifiant court de registre
    /// (`water`, `swiftness`, `long_swiftness`…). `None` = tag absent.
    pub potion: Option<String>,
    /// `CustomPotionEffects` (`PotionUtils.TAG_CUSTOM_POTION_EFFECTS`) :
    /// liste de `MobEffectInstance` sauvegardées.
    pub custom_potion_effects: Vec<PotionEffectInstance>,
    /// `CustomPotionColor` (`PotionUtils.TAG_CUSTOM_POTION_COLOR`), RGB 24 bits.
    pub custom_potion_color: Option<i32>,
    /// `Effects` d'un ragoût suspect (`SuspiciousStewItem.EFFECTS_TAG`).
    pub stew_effects: Vec<StewEffect>,
    /// `pages` d'un livre écrit ou modifiable (`WrittenBookItem.TAG_PAGES`
    /// / `WritableBookItem`) : liste de chaînes NBT. Pour un `written_book`,
    /// chaque page est un composant texte JSON 1.20.1 (converti en texte brut
    /// à l'affichage par le bureau de lecture) ; pour un `writable_book`, le
    /// texte brut est conservé tel quel.
    pub book_pages: Vec<String>,
    /// `title` d'un livre écrit (`WrittenBookItem.TAG_TITLE`).
    pub book_title: Option<String>,
    /// `author` d'un livre écrit (`WrittenBookItem.TAG_AUTHOR`).
    pub book_author: Option<String>,
    /// `generation` d'un livre écrit (`WrittenBookItem.TAG_GENERATION`, 0 par
    /// défaut : `Original`, `1` copie, `2` copie de copie, `3` usé).
    pub book_generation: i32,
    /// `resolved` d'un livre écrit (`WrittenBookItem.TAG_RESOLVED`) : pages
    /// déjà résolues par `resolveBookComponents`.
    pub book_resolved: bool,
    /// `BlockEntityTag.Items` d'une boîte de shulker (27 slots max) : contenu
    /// porté par l'item lorsqu'elle est cassée/posée
    /// (`ShulkerBoxBlockEntity.saveToItem` / `BlockItem.updateCustomBlockEntityTag`).
    pub block_entity_items: Vec<BlockEntityItem>,
    /// `BlockEntityTag.RecordItem` d'un juke-box (`ItemStack.save` sans
    /// `Slot`) : disque chargé dans l'item, relu par
    /// `JukeboxBlock.setPlacedBy` / `JukeboxBlockEntity.load` à la pose.
    pub block_entity_record: Option<BlockEntityItem>,
    /// `BlockEntityTag.Book` d'un bureau de lecture (`LecternBlockEntity.save`
    /// écrit `Book` = pile complète `{id, Count, tag}`) : relu à la pose par
    /// `LecternBlock.getStateForPlacement` (has_book) et
    /// `BlockItem.updateCustomBlockEntityTag` → `LecternBlockEntity.load`.
    pub block_entity_book: Option<BlockEntityItem>,
    /// `BundleItem.TAG_ITEMS` (`Items` **à la racine** du tag d'un sac) :
    /// piles rangées dans un `bundle`, dans l'ordre de la liste Vanilla
    /// (l'insertion place la pile en tête, `add(0, …)`). Chaque entrée réutilise
    /// [`BlockEntityItem`] (le champ `slot` vaut 0 et n'est pas écrit : un sac
    /// n'a pas de `Slot`). `ItemMeta::write_to_nbt` / `from_nbt` sérialisent et
    /// relisent cette liste, y compris les métadonnées imbriquées.
    pub bundle_items: Vec<BlockEntityItem>,
    /// `SkullOwner` d'une tête de joueur, en NBT hexadécimal (compound
    /// `GameProfile` à la racine de l'item, lu par
    /// `PlayerHeadBlock.setPlacedBy`). `None` = pas de profil.
    pub skull_owner_nbt: Option<String>,
    /// `BlockEntityTag.note_block_sound` d'un crâne/tête (identifiant de son
    /// personnalisé de bloc de note).
    pub note_block_sound: Option<String>,
    /// `BlockEntityTag.sherds` d'un **pot décoré**
    /// (`DecoratedPotBlockEntity.Decorations.save` / `load`) : quatre
    /// identifiants d'item avec namespace, dans l'ordre du record
    /// `back, left, right, front` (`minecraft:brick` pour une face nue).
    /// `None` = champ absent (pot neuf sans NBT de block entity).
    pub sherds: Option<[String; 4]>,
    /// `BlockEntityTag.Lock` (`BaseContainerBlockEntity.Lock`, `LockCode`) :
    /// clé de cadenas transportée par l'item d'une boîte de shulker
    /// (`ShulkerBoxBlockEntity.saveToItem` → `saveWithoutMetadata`). `None`
    /// = pas de verrou (ou clé vide, `LockCode.NO_LOCK`).
    pub lock: Option<String>,
    /// Tag d'un seau de mob (`Bucketable.saveToBucketTag`) : PV, âge,
    /// variantes et cooldown de chasse de l'axolotl.
    pub bucket_tag: Option<BucketTag>,
    /// `instrument` d'une corne de chèvre (`InstrumentItem.TAG_INSTRUMENT`,
    /// 1.20.1) : identifiant de registre conservé tel quel
    /// (`minecraft:ponder_goat_horn`, cf. `InstrumentItem.setSoundVariantId`).
    /// `None` = tag absent : la corne résout le premier instrument du tag
    /// `GOAT_HORNS` (`ponder_goat_horn`).
    pub instrument: Option<String>,
    /// `CompassItem.TAG_LODESTONE_POS` (`LodestonePos`, compound `{X,Y,Z}`) :
    /// position **moteur** (y = y_java + 64) de la magnétite visée. `None` =
    /// boussole ordinaire (ou magnétite retirée par `inventoryTick`).
    pub lodestone_pos: Option<[i32; 3]>,
    /// `CompassItem.TAG_LODESTONE_DIMENSION` (`LodestoneDimension`, chaîne
    /// ResourceKey : `"minecraft:overworld"`…).
    pub lodestone_dimension: Option<String>,
    /// `CompassItem.TAG_LODESTONE_TRACKED` (`LodestoneTracked`, Byte) :
    /// `Some(false)` désactive la vérification de présence de la magnétite ;
    /// `None` (absent) = valeur Vanilla par défaut (`true`).
    pub lodestone_tracked: Option<bool>,
    /// `EntityTag.variant` d'un item `painting` (`HangingEntityItem` +
    /// `Painting.storeVariant`/`loadVariant`) : nom court (`kebab`,
    /// `donkey_kong`…). `None` = pas d'`EntityTag` (pose aléatoire).
    pub painting_variant: Option<String>,
    /// Compound `EntityTag` brut (hexadécimal) d'une pile : œuf de spawn
    /// (`SpawnEggItem.getType`/`EntityType.updateCustomEntityTag`), armor
    /// stand (`ArmorStandItem` → `createDefaultStackConfig`), etc. `None` =
    /// `EntityTag` absent, ou réduit au seul `variant` d'un tableau (porté par
    /// [`ItemMeta::painting_variant`]). Les sous-champs inconnus sont
    /// préservés tels quels à l'export NBT et à la pose.
    pub entity_tag_nbt: Option<String>,
    /// `BlockEntityTag.Bees` d'une ruche/nid d'abeilles (`copy_nbt` du butin
    /// `blocks/beehive`/`blocks/bee_nest` + `BeehiveBlockEntity.saveAdditional`) :
    /// liste NBT `Bees` encodée en hexadécimal (mêmes compounds que
    /// l'export Java). `None` = aucune abeille transportée.
    pub beehive_bees_nbt: Option<String>,
    /// `BlockStateTag.honey_level` d'une ruche/nid (`copy_state` du butin) :
    /// niveau 0..=5 restauré à la pose (`BlockItem.updateBlockStateFromTag`).
    pub beehive_honey_level: Option<u8>,
    /// `BlockStateTag.level` d'un item `light` (`LightBlock.setLightOnStack`) :
    /// niveau 0..=14 (le niveau 15 par défaut n'écrit pas de tag, comme
    /// Vanilla). `None` = niveau par défaut du bloc (`15`).
    pub block_state_level: Option<u8>,
    /// `DebugProperty` d'une baguette de débogage (`DebugStickItem`) :
    /// couples `(identifiant de bloc avec namespace, propriété sélectionnée)`,
    /// dans l'ordre d'insertion du compound NBT.
    pub debug_properties: Vec<(String, String)>,
}

impl Eq for ItemMeta {}

impl ItemMeta {
    /// Métadonnées vides (item neuf, sans enchantement ni nom).
    pub fn new() -> Self {
        Self::default()
    }

    /// Vrai si aucune métadonnée n'est présente (tout est à sa valeur par
    /// défaut).
    pub fn is_empty(&self) -> bool {
        self.enchantments.is_empty()
            && self.custom_name.is_none()
            && self.lore.is_empty()
            && self.display_color.is_none()
            && self.damage == 0
            && self.repair_cost == 0
            && self.trim.is_none()
            && !self.unbreakable
            && self.hide_flags == 0
            && self.map_id.is_none()
            && self.map_scale_direction == 0
            && !self.map_to_lock
            && self.patterns.is_empty()
            && self.shield_base.is_none()
            && !self.charged
            && self.charged_projectiles.is_empty()
            && self.fireworks.is_none()
            && self.firework_explosion.is_none()
            && self.potion.is_none()
            && self.custom_potion_effects.is_empty()
            && self.custom_potion_color.is_none()
            && self.stew_effects.is_empty()
            && self.book_pages.is_empty()
            && self.book_title.is_none()
            && self.book_author.is_none()
            && self.book_generation == 0
            && !self.book_resolved
            && self.block_entity_items.is_empty()
            && self.block_entity_record.is_none()
            && self.block_entity_book.is_none()
            && self.bundle_items.is_empty()
            && self.skull_owner_nbt.is_none()
            && self.note_block_sound.is_none()
            && self.sherds.is_none()
            && self.lock.is_none()
            && self.bucket_tag.is_none()
            && self.instrument.is_none()
            && self.lodestone_pos.is_none()
            && self.lodestone_dimension.is_none()
            && self.lodestone_tracked.is_none()
            && self.painting_variant.is_none()
            && self.entity_tag_nbt.is_none()
            && self.beehive_bees_nbt.is_none()
            && self.beehive_honey_level.is_none()
            && self.block_state_level.filter(|level| *level < 15).is_none()
            && self.debug_properties.is_empty()
    }

    /// Propriété sélectionnée d'une baguette de débogage pour `block_key`
    /// (nom court ou `minecraft:<nom>`, comme la clé `BuiltInRegistries.BLOCK`).
    pub fn debug_property(&self, block_key: &str) -> Option<&str> {
        let key = with_namespace(block_key);
        self.debug_properties
            .iter()
            .find(|(b, _)| *b == key)
            .map(|(_, p)| p.as_str())
    }

    /// Écrit la propriété sélectionnée de la baguette de débogage pour
    /// `block_key` (`compoundtag.putString(s, s2)` dans
    /// `DebugStickItem.handleInteraction`) ; la première entrée correspondante
    /// est mise à jour, sinon une entrée est ajoutée en fin de liste.
    pub fn set_debug_property(&mut self, block_key: &str, property_name: &str) {
        let key = with_namespace(block_key);
        if let Some((_, prop)) = self.debug_properties.iter_mut().find(|(b, _)| *b == key) {
            *prop = property_name.to_string();
        } else {
            self.debug_properties
                .push((key, property_name.to_string()));
        }
    }

    /// Décode le compound `EntityTag` brut de la pile (`None` si absent ou
    /// illisible). Utilisé à la pose d'un œuf de spawn ou d'un armor stand.
    pub fn entity_tag(&self) -> Option<Tag> {
        self.entity_tag_nbt
            .as_deref()
            .and_then(hex_to_tag)
            .filter(|tag| matches!(tag, Tag::Compound(_)))
    }

    /// Fixe le compound `EntityTag` brut (hexadécimal), en ignorant un tag non
    /// compound.
    pub fn set_entity_tag(&mut self, tag: &Tag) {
        if matches!(tag, Tag::Compound(_)) {
            self.entity_tag_nbt = Some(tag_to_hex(tag));
        }
    }

    /// `CompassItem.isLodestoneCompass` : `LodestoneDimension` ou
    /// `LodestonePos` présent.
    pub fn is_lodestone_compass(&self) -> bool {
        self.lodestone_pos.is_some() || self.lodestone_dimension.is_some()
    }

    /// `CompassItem.addLodestoneTags` : écrit la position (moteur), la
    /// dimension et `LodestoneTracked = true`.
    pub fn set_lodestone(&mut self, pos: [i32; 3], dimension: impl Into<String>) {
        self.lodestone_pos = Some(pos);
        self.lodestone_dimension = Some(dimension.into());
        self.lodestone_tracked = Some(true);
    }

    /// `PotionUtils.getMobEffects(stack)` : effets de la potion de base puis
    /// `CustomPotionEffects`, dans cet ordre (`getAllEffects`, l.42-47).
    pub fn potion_effects(&self) -> Vec<PotionEffectInstance> {
        let mut effects = self
            .potion
            .as_deref()
            .and_then(potion_base_effects)
            .unwrap_or_default();
        effects.extend(self.custom_potion_effects.iter().cloned());
        effects
    }

    /// `PotionUtils.getColor(ItemStack)` (l.74-81).
    pub fn potion_color(&self) -> i32 {
        if let Some(color) = self.custom_potion_color {
            return color;
        }
        if potion_is_empty(self.potion.as_deref()) {
            EMPTY_POTION_COLOR
        } else {
            potion_effects_color(&self.potion_effects())
        }
    }

    /// `ItemStack.tag.getAllKeys().size()` : nombre de tags NBT de premier
    /// niveau que ce modèle écrirait (`ItemStack.hasTag` = count > 0).
    ///
    /// Limite documentée : les tags inconnus d'une pile importée ne sont pas
    /// conservés par `ItemMeta`, donc absents du compte.
    pub fn nbt_tag_count(&self) -> usize {
        self.to_nbt()
            .as_compound()
            .map_or(0, |compound| compound.len())
    }

    /// Vrai si l'arbalète est chargée **et** porte au moins un projectile
    /// (`CrossbowItem.isCharged` + liste non vide).
    pub fn crossbow_charged(&self) -> bool {
        self.charged && !self.charged_projectiles.is_empty()
    }

    /// `CrossbowItem.addChargedProjectile` : ajoute une pile à la liste.
    pub fn add_charged_projectile(&mut self, id: &str, count: u32) {
        self.add_charged_projectile_with_fireworks(id, count, None);
    }

    /// Variante conservant le tag `Fireworks` d'une fusée chargée (la pile
    /// complète est copiée par `CrossbowItem.loadProjectile`).
    pub fn add_charged_projectile_with_fireworks(
        &mut self,
        id: &str,
        count: u32,
        fireworks: Option<Fireworks>,
    ) {
        if count > 0 {
            self.charged_projectiles.push(ChargedProjectile::with_fireworks(
                id, count, fireworks,
            ));
        }
    }

    /// `CrossbowItem.clearChargedProjectiles` : vide la liste (le booléen
    /// `Charged` est mis à `false` par l'appelant, comme `setCharged`).
    pub fn clear_charged_projectiles(&mut self) {
        self.charged_projectiles.clear();
        self.charged = false;
    }

    /// Nombre de motifs (`BannerBlockEntity.getPatternCount`, plafonné à 6
    /// par le métier à tisser mais relu tel quel).
    pub fn pattern_count(&self) -> usize {
        self.patterns.len()
    }

    /// Métadonnées portant l'id d'une carte (`MapItem.storeMapData`).
    pub fn with_map_id(map_id: i32) -> Self {
        Self {
            map_id: Some(map_id),
            ..Default::default()
        }
    }

    /// Instance d'enchantement par identifiant (`sharpness` ou
    /// `minecraft:sharpness`).
    pub fn enchantment(&self, id: &str) -> Option<&EnchantmentInstance> {
        let id = normalize(id);
        self.enchantments.iter().find(|e| normalize(&e.id) == id)
    }

    /// Niveau d'un enchantement ; `0` s'il est absent.
    pub fn level(&self, id: &str) -> i32 {
        self.enchantment(id).map_or(0, |e| e.level)
    }

    /// Vrai si `id` peut être appliqué au niveau `level` sur cet item.
    ///
    /// Règles :
    ///   - niveau >= 1 ;
    ///   - niveau <= `max_level` si l'enchantement est connu (un enchantement
    ///     inconnu — datapack/mod — est accepté sans plafond) ;
    ///   - aucun enchantement déjà présent n'est exclusif avec `id`.
    ///
    /// La compatibilité avec le **type** d'item n'est pas vérifiée ici : voir
    /// [`can_enchant`] / [`ItemMeta::combine_for`].
    pub fn can_apply(&self, id: &str, level: i32) -> bool {
        let id = normalize(id);
        if id.is_empty() || level < 1 {
            return false;
        }
        let max = max_level(id);
        if max > 0 && level > max {
            return false;
        }
        !self.enchantments.iter().any(|e| conflicts(&e.id, id))
    }

    /// Ajoute ou remplace un enchantement.
    ///
    /// Retourne `false` (et ne modifie rien) si [`ItemMeta::can_apply`] refuse
    /// la combinaison.
    pub fn add(&mut self, id: &str, level: i32) -> bool {
        if !self.can_apply(id, level) {
            return false;
        }
        let id = normalize(id).to_string();
        if let Some(slot) = self.enchantments.iter_mut().find(|e| e.id == id) {
            slot.level = level;
        } else {
            self.enchantments.push(EnchantmentInstance { id, level });
        }
        true
    }

    /// Retire un enchantement et le retourne s'il était présent.
    pub fn remove(&mut self, id: &str) -> Option<EnchantmentInstance> {
        let id = normalize(id);
        let pos = self
            .enchantments
            .iter()
            .position(|e| normalize(&e.id) == id)?;
        Some(self.enchantments.remove(pos))
    }

    /// Coût de réparation résultant de la fusion avec `other` :
    /// `2 * max(repair_cost) + 1` (règle Vanilla
    /// `AnvilMenu.calculateIncreasedRepairCost`).
    pub fn combined_repair_cost(&self, other: &Self) -> i32 {
        self.repair_cost
            .max(other.repair_cost)
            .saturating_mul(2)
            .saturating_add(1)
    }

    /// Fusion « enclume » avec `other` (sans contrainte de type d'item).
    ///
    /// Les enchantements de `other` sont appliqués à `self` :
    ///   - même enchantement et mêmes niveaux -> +1, plafonné à `max_level` ;
    ///   - niveaux différents -> le plus haut gagne ;
    ///   - enchantement exclusif avec un enchantement déjà présent -> ignoré ;
    ///   - nouvel enchantement -> ajouté tel quel.
    ///
    /// Le nom de `other` remplace celui de `self` s'il est présent ; le trim et
    /// l'incassable de `other` sont également repris. Les dégâts restent ceux de
    /// `self` (la réparation par matériau n'est pas modélisée). Le
    /// `repair_cost` du résultat suit [`ItemMeta::combined_repair_cost`].
    pub fn combine(&self, other: &Self) -> Self {
        self.combine_inner(other, None)
    }

    /// Comme [`ItemMeta::combine`], en ignorant en plus les enchantements que
    /// l'item `item_name` ne peut pas recevoir (`can_enchant`).
    pub fn combine_for(&self, other: &Self, item_name: &str) -> Self {
        self.combine_inner(other, Some(item_name))
    }

    fn combine_inner(&self, other: &Self, item_name: Option<&str>) -> Self {
        let mut out = self.clone();
        out.repair_cost = self.combined_repair_cost(other);

        for inc in &other.enchantments {
            let id = normalize(&inc.id);
            let inc_level = inc.level.max(1);
            if let Some(item) = item_name {
                if !can_enchant(item, id) {
                    continue;
                }
            }
            if out.enchantments.iter().any(|e| conflicts(&e.id, id)) {
                continue;
            }
            let max = max_level(id);
            match out.enchantments.iter_mut().find(|e| normalize(&e.id) == id) {
                Some(slot) => {
                    slot.level = if slot.level == inc_level {
                        if max > 0 {
                            (slot.level.saturating_add(1)).min(max)
                        } else {
                            slot.level
                        }
                    } else {
                        slot.level.max(inc_level)
                    };
                }
                None => out.enchantments.push(EnchantmentInstance {
                    id: id.to_string(),
                    level: inc_level,
                }),
            }
        }

        if other.custom_name.is_some() {
            out.custom_name = other.custom_name.clone();
        }
        if !other.lore.is_empty() {
            out.lore = other.lore.clone();
        }
        if other.display_color.is_some() {
            out.display_color = other.display_color;
        }
        if other.trim.is_some() {
            out.trim = other.trim.clone();
        }
        out.unbreakable |= other.unbreakable;
        if other.map_id.is_some() {
            out.map_id = other.map_id;
        }
        if other.map_scale_direction != 0 {
            out.map_scale_direction = other.map_scale_direction;
        }
        out.map_to_lock |= other.map_to_lock;
        out
    }

    /// Écrit les champs connus dans un nouveau compound NBT (les champs vides
    /// sont omis).
    pub fn to_nbt(&self) -> Tag {
        let mut tag = Tag::Compound(Vec::new());
        self.write_to_nbt(&mut tag);
        tag
    }

    /// Variante de [`ItemMeta::to_nbt`] pour un item dont le nom court est
    /// connu : un livre enchanté sérialise ses enchantements dans
    /// `StoredEnchantments` (`EnchantedBookItem`), les autres items dans
    /// `Enchantments`.
    pub fn to_nbt_for_item(&self, item_name: &str) -> Tag {
        let mut tag = Tag::Compound(Vec::new());
        self.write_to_nbt_for_item(&mut tag, item_name);
        tag
    }

    /// Écrit les champs connus **dans** `tag`, en conservant tous les champs
    /// inconnus déjà présents (y compris les sous-champs inconnus de `display`
    /// et `Trim`). Les champs connus devenus vides sont retirés.
    ///
    /// Le choix `Enchantments` / `StoredEnchantments` suit la clé déjà
    /// présente dans `tag` (un livre importé reste un livre) ; sinon
    /// `Enchantments`. Voir [`ItemMeta::write_to_nbt_for_item`] quand le type
    /// d'item est connu.
    pub fn write_to_nbt(&self, tag: &mut Tag) {
        let stored = tag.get("StoredEnchantments").is_some()
            && tag.get("Enchantments").is_none();
        self.write_to_nbt_inner(tag, stored, false);
    }

    /// Écrit les champs connus dans `tag` en imposant la clé d'enchantement
    /// (`StoredEnchantments` pour un livre enchanté, `Enchantments` sinon),
    /// comme `ItemStack.save` via `EnchantedBookItem`.
    pub fn write_to_nbt_for_item(&self, tag: &mut Tag, item_name: &str) {
        let short = normalize(item_name);
        let stored = short == "enchanted_book";
        self.write_to_nbt_inner(tag, stored, short == "bundle");
    }

    /// `BundleItem.getWeight`/`getContentWeight` : poids total des piles
    /// rangées dans le sac (64 = sac plein). Sert aussi au remplissage de la
    /// barre d'icône et de l'infobulle.
    pub fn bundle_content_weight(&self) -> i32 {
        crate::container::bundle::content_weight(self)
    }

    /// Une ruche/nid porte-t-elle au moins une abeille dans `Bees` ?
    /// (`BundleItem.getWeight` : une ruche habitée pèse 64.)
    pub fn beehive_has_bees(&self) -> bool {
        self.beehive_bees_nbt
            .as_deref()
            .and_then(hex_to_tag)
            .is_some_and(|tag| match tag {
                Tag::List { items, .. } => !items.is_empty(),
                _ => false,
            })
    }

    fn write_to_nbt_inner(&self, tag: &mut Tag, stored: bool, is_bundle: bool) {
        if !matches!(tag, Tag::Compound(_)) {
            *tag = Tag::Compound(Vec::new());
        }

        let key = if stored { "StoredEnchantments" } else { "Enchantments" };
        let other = if stored { "Enchantments" } else { "StoredEnchantments" };
        if self.enchantments.is_empty() {
            tag.remove("Enchantments");
            tag.remove("StoredEnchantments");
        } else {
            tag.remove(other);
            let items = self
                .enchantments
                .iter()
                .map(|e| {
                    let mut c = Tag::Compound(Vec::new());
                    c.set("id", Tag::String(with_namespace(&e.id)));
                    // 1.20.1 sérialise `lvl` en short.
                    c.set(
                        "lvl",
                        Tag::Short(e.level.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
                    );
                    c
                })
                .collect();
            tag.set(
                key,
                Tag::List {
                    elem_type: 10, // compound
                    items,
                },
            );
        }

        let mut display = match tag.get("display") {
            Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
            _ => Tag::Compound(Vec::new()),
        };
        match &self.custom_name {
            Some(name) => display.set("Name", Tag::String(name_json(name))),
            None => {
                display.remove("Name");
            }
        }
        if self.lore.is_empty() {
            display.remove("Lore");
        } else {
            let items = self
                .lore
                .iter()
                .map(|line| Tag::String(name_json(line)))
                .collect();
            display.set(
                "Lore",
                Tag::List {
                    elem_type: 8,
                    items,
                },
            );
        }
        match self.display_color {
            Some(color) => display.set("color", Tag::Int(color)),
            None => {
                display.remove("color");
            }
        }
        if matches!(&display, Tag::Compound(v) if v.is_empty()) {
            tag.remove("display");
        } else {
            tag.set("display", display);
        }

        if self.damage == 0 {
            tag.remove("Damage");
        } else {
            tag.set("Damage", Tag::Int(self.damage));
        }
        if self.repair_cost == 0 {
            tag.remove("RepairCost");
        } else {
            tag.set("RepairCost", Tag::Int(self.repair_cost));
        }

        match &self.trim {
            Some(trim) => {
                let mut c = match tag.get("Trim") {
                    Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
                    _ => Tag::Compound(Vec::new()),
                };
                c.set("pattern", Tag::String(trim.pattern.clone()));
                c.set("material", Tag::String(trim.material.clone()));
                tag.set("Trim", c);
            }
            None => {
                tag.remove("Trim");
            }
        }

        if self.unbreakable {
            tag.set("Unbreakable", Tag::Byte(1));
        } else {
            tag.remove("Unbreakable");
        }

        if self.hide_flags == 0 {
            tag.remove("HideFlags");
        } else {
            tag.set("HideFlags", Tag::Int(self.hide_flags));
        }

        match self.map_id {
            Some(id) => tag.set("map", Tag::Int(id)),
            None => {
                tag.remove("map");
            }
        }
        if self.map_scale_direction == 0 {
            tag.remove("map_scale_direction");
        } else {
            tag.set("map_scale_direction", Tag::Int(self.map_scale_direction));
        }
        if self.map_to_lock {
            tag.set("map_to_lock", Tag::Byte(1));
        } else {
            tag.remove("map_to_lock");
        }

        // `CrossbowItem` : `Charged` (booléen NBT) et la liste de piles
        // chargées, dans l'ordre de chargement (index 0 = tir principal).
        if self.charged {
            tag.set("Charged", Tag::Byte(1));
        } else {
            tag.remove("Charged");
        }
        if self.charged_projectiles.is_empty() {
            tag.remove("ChargedProjectiles");
        } else {
            let items = self
                .charged_projectiles
                .iter()
                .map(|p| {
                    let mut c = Tag::Compound(Vec::new());
                    c.set("id", Tag::String(p.id.clone()));
                    // `ItemStack.save` écrit `Count` en Byte quand il tient.
                    if p.count <= i8::MAX as u32 {
                        c.set("Count", Tag::Byte(p.count as i8));
                    } else {
                        c.set("Count", Tag::Int(p.count.min(i32::MAX as u32) as i32));
                    }
                    // `CrossbowItem` copie la pile entière : les tags
                    // `Fireworks` / `Potion` / `CustomPotionEffects` /
                    // `CustomPotionColor` de la pile chargée sont conservés.
                    let mut item_tag = Tag::Compound(Vec::new());
                    if let Some(fw) = &p.fireworks {
                        item_tag.set("Fireworks", fireworks_to_nbt(fw));
                    }
                    if let Some(name) = &p.potion {
                        item_tag.set(
                            "Potion",
                            Tag::String(format!("minecraft:{}", normalize(name))),
                        );
                    }
                    if !p.custom_potion_effects.is_empty() {
                        item_tag.set(
                            "CustomPotionEffects",
                            Tag::List {
                                elem_type: 10,
                                items: p
                                    .custom_potion_effects
                                    .iter()
                                    .map(potion_effect_to_nbt)
                                    .collect(),
                            },
                        );
                    }
                    if let Some(color) = p.custom_potion_color {
                        item_tag.set("CustomPotionColor", Tag::Int(color));
                    }
                    if item_tag.as_compound().is_some_and(|c| !c.is_empty()) {
                        c.set("tag", item_tag);
                    }
                    c
                })
                .collect();
            tag.set(
                "ChargedProjectiles",
                Tag::List {
                    elem_type: 10, // compound
                    items,
                },
            );
        }

        // `Fireworks` (fusée) et `Explosion` (étoile) : compounds directs sur
        // le tag de la pile (`FireworkRocketItem` / `FireworkStarItem`).
        match &self.fireworks {
            Some(fw) => tag.set("Fireworks", fireworks_to_nbt(fw)),
            None => {
                tag.remove("Fireworks");
            }
        }
        match &self.firework_explosion {
            Some(explosion) => tag.set("Explosion", firework_explosion_to_nbt(explosion)),
            None => {
                tag.remove("Explosion");
            }
        }

        // Potions : `Potion` (clé de registre), `CustomPotionEffects`
        // (`MobEffectInstance.save`) et `CustomPotionColor`.
        match &self.potion {
            Some(name) => tag.set(
                "Potion",
                Tag::String(format!("minecraft:{}", normalize(name))),
            ),
            None => {
                tag.remove("Potion");
            }
        }
        if self.custom_potion_effects.is_empty() {
            tag.remove("CustomPotionEffects");
        } else {
            let items = self
                .custom_potion_effects
                .iter()
                .map(potion_effect_to_nbt)
                .collect();
            tag.set(
                "CustomPotionEffects",
                Tag::List {
                    elem_type: 10,
                    items,
                },
            );
        }
        match self.custom_potion_color {
            Some(color) => tag.set("CustomPotionColor", Tag::Int(color)),
            None => {
                tag.remove("CustomPotionColor");
            }
        }
        // Ragoût suspect : `Effects` = liste de `{EffectId, EffectDuration}`.
        if self.stew_effects.is_empty() {
            tag.remove("Effects");
        } else {
            let items = self
                .stew_effects
                .iter()
                .map(|effect| {
                    let mut c = Tag::Compound(Vec::new());
                    c.set("EffectId", Tag::Int(effect.effect_id));
                    c.set("EffectDuration", Tag::Int(effect.duration));
                    c
                })
                .collect();
            tag.set(
                "Effects",
                Tag::List {
                    elem_type: 10,
                    items,
                },
            );
        }

        // Corne de chèvre : `InstrumentItem.TAG_INSTRUMENT` (chaîne simple).
        match &self.instrument {
            Some(id) => tag.set("instrument", Tag::String(id.clone())),
            None => {
                tag.remove("instrument");
            }
        }

        // Boussole magnétisée (`CompassItem`) : `LodestonePos` en coordonnées
        // **Java** (y_monde = y_moteur − 64), `LodestoneDimension` et
        // `LodestoneTracked` (Byte). Ce sont des tags de premier niveau.
        match self.lodestone_pos {
            Some([x, y, z]) => {
                let mut pos = Tag::Compound(Vec::new());
                pos.set("X", Tag::Int(x));
                pos.set("Y", Tag::Int(y - 64));
                pos.set("Z", Tag::Int(z));
                tag.set("LodestonePos", pos);
            }
            None => {
                tag.remove("LodestonePos");
            }
        }
        match &self.lodestone_dimension {
            Some(dim) => tag.set("LodestoneDimension", Tag::String(dim.clone())),
            None => {
                tag.remove("LodestoneDimension");
            }
        }
        match self.lodestone_tracked {
            Some(tracked) => tag.set("LodestoneTracked", Tag::Byte(tracked as i8)),
            None => {
                tag.remove("LodestoneTracked");
            }
        }

        // Livres (`WrittenBookItem` / `WritableBookItem`) : `pages` est une
        // liste de chaînes (`ListTag` de type 8), `title` et `author` des
        // chaînes NBT de premier niveau.
        if self.book_pages.is_empty()
            && self.book_title.is_none()
            && self.book_author.is_none()
            && self.book_generation == 0
            && !self.book_resolved
        {
            tag.remove("pages");
        } else {
            // Un livre écrit sans page garde sa liste `pages` vide : la clé
            // doit exister pour `WrittenBookItem.makeSureTagIsValid`.
            tag.set(
                "pages",
                Tag::List {
                    elem_type: 8,
                    items: self
                        .book_pages
                        .iter()
                        .map(|page| Tag::String(page.clone()))
                        .collect(),
                },
            );
        }
        match &self.book_title {
            Some(title) => tag.set("title", Tag::String(title.clone())),
            None => {
                tag.remove("title");
            }
        }
        match &self.book_author {
            Some(author) => tag.set("author", Tag::String(author.clone())),
            None => {
                tag.remove("author");
            }
        }
        if self.book_generation == 0 {
            tag.remove("generation");
        } else {
            tag.set("generation", Tag::Int(self.book_generation));
        }
        if self.book_resolved {
            tag.set("resolved", Tag::Byte(1));
        } else {
            tag.remove("resolved");
        }

        // `SkullOwner` d'une tête de joueur : compound GameProfile à la racine
        // de l'item (relu par `PlayerHeadBlock.setPlacedBy`).
        match self.skull_owner_nbt.as_deref().and_then(hex_to_tag) {
            Some(owner @ Tag::Compound(_)) => tag.set("SkullOwner", owner),
            _ => {
                tag.remove("SkullOwner");
            }
        }

        // `BannerBlockEntity` / `ShieldItem` : `Patterns` et `Base` vivent
        // dans le compound `BlockEntityTag` (`BlockItem.getBlockEntityData`).
        // `ShulkerBoxBlockEntity.saveToItem` y écrit aussi `Items`. On ne
        // touche pas aux autres sous-champs inconnus.
        let existing_bet = match tag.get("BlockEntityTag") {
            Some(Tag::Compound(v)) => Some(v.clone()),
            _ => None,
        };
        let has_patterns_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "Patterns"));
        let has_base_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "Base"));
        let has_items_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "Items"));
        let has_record_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "RecordItem"));
        let has_book_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "Book"));
        let has_note_sound_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "note_block_sound"));
        let has_sherds_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "sherds"));
        let has_bees_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "Bees"));
        let has_lock_field = existing_bet
            .as_ref()
            .is_some_and(|v| v.iter().any(|(k, _)| k == "Lock"));
        let has_banner = !self.patterns.is_empty() || self.shield_base.is_some();
        let has_container_items = !self.block_entity_items.is_empty();
        let has_record = self.block_entity_record.is_some();
        let has_book = self.block_entity_book.is_some();
        let has_note_sound = self.note_block_sound.is_some();
        let has_sherds = self.sherds.is_some();
        let has_bees = self.beehive_bees_nbt.is_some();
        let has_lock = self.lock.is_some();
        let banner_removed = !has_banner && (has_patterns_field || has_base_field);
        let items_removed = !has_container_items && has_items_field;
        let record_removed = !has_record && has_record_field;
        let book_removed = !has_book && has_book_field;
        let note_sound_removed = !has_note_sound && has_note_sound_field;
        let sherds_removed = !has_sherds && has_sherds_field;
        let bees_removed = !has_bees && has_bees_field;
        let lock_removed = !has_lock && has_lock_field;
        if has_banner
            || has_container_items
            || has_record
            || has_book
            || has_note_sound
            || has_sherds
            || has_bees
            || has_lock
            || banner_removed
            || items_removed
            || record_removed
            || book_removed
            || note_sound_removed
            || sherds_removed
            || bees_removed
            || lock_removed
        {
            let mut bet = Tag::Compound(existing_bet.unwrap_or_default());
            if has_note_sound {
                if let Some(sound) = &self.note_block_sound {
                    bet.set("note_block_sound", Tag::String(sound.clone()));
                }
            } else if note_sound_removed {
                bet.remove("note_block_sound");
            }
            if has_banner {
                // `BlockItem.setBlockEntityData` -> `BlockEntity.addEntityType`.
                bet.set("id", Tag::String("minecraft:banner".to_string()));
                if self.patterns.is_empty() {
                    bet.remove("Patterns");
                } else {
                    let items = self
                        .patterns
                        .iter()
                        .map(|p| {
                            let mut c = Tag::Compound(Vec::new());
                            c.set("Pattern", Tag::String(p.pattern.clone()));
                            c.set("Color", Tag::Int(p.color as i32));
                            c
                        })
                        .collect();
                    bet.set(
                        "Patterns",
                        Tag::List {
                            elem_type: 10, // compound
                            items,
                        },
                    );
                }
                // `ShieldDecorationRecipe` : `Base` = couleur de la bannière.
                if let Some(base) = self.shield_base {
                    bet.set("Base", Tag::Int(base as i32));
                } else {
                    bet.remove("Base");
                }
            } else if banner_removed {
                bet.remove("Patterns");
                bet.remove("Base");
            }
            if has_container_items {
                // `BlockEntity.addEntityType` pose l'id du type de block entity.
                if !has_banner {
                    bet.set("id", Tag::String("minecraft:shulker_box".to_string()));
                }
                let items = self
                    .block_entity_items
                    .iter()
                    .map(|item| {
                        let mut c = Tag::Compound(Vec::new());
                        c.set("Slot", Tag::Byte(item.slot.clamp(0, 127) as i8));
                        c.set("id", Tag::String(item.id.clone()));
                        c.set("Count", Tag::Byte(item.count.min(127) as i8));
                        if item.damage != 0 {
                            c.set("Damage", Tag::Int(item.damage));
                        }
                        let mut nested = item
                            .raw_tag
                            .as_deref()
                            .and_then(hex_to_tag)
                            .unwrap_or(Tag::Compound(Vec::new()));
                        if !matches!(&nested, Tag::Compound(_)) {
                            nested = Tag::Compound(Vec::new());
                        }
                        if let Some(meta) = &item.meta {
                            let short = item.id.strip_prefix("minecraft:").unwrap_or(&item.id);
                            meta.write_to_nbt_for_item(&mut nested, short);
                        }
                        if matches!(&nested, Tag::Compound(v) if !v.is_empty()) {
                            c.set("tag", nested);
                        }
                        c
                    })
                    .collect();
                bet.set(
                    "Items",
                    Tag::List {
                        elem_type: 10,
                        items,
                    },
                );
            } else if items_removed {
                bet.remove("Items");
            }
            if has_record {
                if !has_banner && !has_container_items {
                    bet.set("id", Tag::String("minecraft:jukebox".to_string()));
                }
                if let Some(item) = &self.block_entity_record {
                    let mut c = Tag::Compound(Vec::new());
                    c.set("id", Tag::String(item.id.clone()));
                    c.set("Count", Tag::Byte(item.count.min(127) as i8));
                    if item.damage != 0 {
                        c.set("Damage", Tag::Int(item.damage));
                    }
                    let mut nested = item
                        .raw_tag
                        .as_deref()
                        .and_then(hex_to_tag)
                        .unwrap_or(Tag::Compound(Vec::new()));
                    if !matches!(&nested, Tag::Compound(_)) {
                        nested = Tag::Compound(Vec::new());
                    }
                    if let Some(meta) = &item.meta {
                        let short = item.id.strip_prefix("minecraft:").unwrap_or(&item.id);
                        meta.write_to_nbt_for_item(&mut nested, short);
                    }
                    if matches!(&nested, Tag::Compound(v) if !v.is_empty()) {
                        c.set("tag", nested);
                    }
                    bet.set("RecordItem", c);
                }
            } else if record_removed {
                bet.remove("RecordItem");
                // Retire aussi l'id de block entity ajouté pour le seul
                // `RecordItem`, s'il ne reste aucun autre champ.
                if let Tag::Compound(entries) = &bet {
                    let only_id = entries.iter().all(|(k, _)| k == "id")
                        && entries
                            .iter()
                            .find(|(k, _)| k == "id")
                            .and_then(|(_, v)| v.as_str())
                            == Some("minecraft:jukebox");
                    if only_id {
                        bet.remove("id");
                    }
                }
            }
            // `BeehiveBlockEntity.writeBees` : liste `Bees` des occupants.
            if has_bees {
                if let Some(list) = self
                    .beehive_bees_nbt
                    .as_deref()
                    .and_then(hex_to_tag)
                {
                    bet.set("Bees", list);
                }
            } else if bees_removed {
                bet.remove("Bees");
            }
            // `LockCode.addToTag` : `Lock` String écrit seulement si non vide.
            if has_lock {
                if !has_banner && !has_container_items && !has_record {
                    bet.set("id", Tag::String("minecraft:shulker_box".to_string()));
                }
                if let Some(lock) = &self.lock {
                    bet.set("Lock", Tag::String(lock.clone()));
                }
            } else if lock_removed {
                bet.remove("Lock");
                if !has_banner && !has_container_items && !has_record {
                    if let Tag::Compound(entries) = &bet {
                        let only_id = entries.iter().all(|(k, _)| k == "id")
                            && entries
                                .iter()
                                .find(|(k, _)| k == "id")
                                .and_then(|(_, v)| v.as_str())
                                == Some("minecraft:shulker_box");
                        if only_id {
                            bet.remove("id");
                        }
                    }
                }
            }
            // `DecoratedPotBlockEntity.Decorations.save` : liste de 4 chaînes
            // (`back`, `left`, `right`, `front`) toujours écrite quand le champ
            // est porté par la pile (loot `copy_nbt` du pot décoré).
            if has_book {
                if let Some(item) = &self.block_entity_book {
                    let mut c = Tag::Compound(Vec::new());
                    c.set("id", Tag::String(item.id.clone()));
                    c.set("Count", Tag::Byte(item.count.min(127) as i8));
                    if item.damage != 0 {
                        c.set("Damage", Tag::Int(item.damage));
                    }
                    let mut nested = item
                        .raw_tag
                        .as_deref()
                        .and_then(hex_to_tag)
                        .unwrap_or(Tag::Compound(Vec::new()));
                    if !matches!(&nested, Tag::Compound(_)) {
                        nested = Tag::Compound(Vec::new());
                    }
                    if let Some(meta) = &item.meta {
                        let short = item.id.strip_prefix("minecraft:").unwrap_or(&item.id);
                        meta.write_to_nbt_for_item(&mut nested, short);
                    }
                    if matches!(&nested, Tag::Compound(v) if !v.is_empty()) {
                        c.set("tag", nested);
                    }
                    bet.set("Book", c);
                }
            } else if book_removed {
                bet.remove("Book");
            }
            if has_sherds {
                if let Some(sherds) = &self.sherds {
                    let items = sherds
                        .iter()
                        .map(|sherd| Tag::String(with_namespace(sherd)))
                        .collect();
                    bet.set(
                        "sherds",
                        Tag::List {
                            elem_type: 8, // String
                            items,
                        },
                    );
                }
            } else if sherds_removed {
                bet.remove("sherds");
            }
            if matches!(&bet, Tag::Compound(v) if v.is_empty()) {
                tag.remove("BlockEntityTag");
            } else {
                tag.set("BlockEntityTag", bet);
            }
        }

        // Seaux de mob (`Bucketable.saveToBucketTag`) : champs à la racine de
        // la pile. On ne touche aux clés existantes que si un `BucketTag` est
        // porté, pour préserver les tags inconnus d'un item quelconque.
        if let Some(bucket) = &self.bucket_tag {
            match bucket.health {
                Some(h) => tag.set("Health", Tag::Float(h)),
                None => {
                    tag.remove("Health");
                }
            }
            match bucket.age {
                Some(a) => tag.set("Age", Tag::Int(a)),
                None => {
                    tag.remove("Age");
                }
            }
            match bucket.variant {
                Some(v) => tag.set("Variant", Tag::Int(v)),
                None => {
                    tag.remove("Variant");
                }
            }
            match bucket.bucket_variant_tag {
                Some(v) => tag.set("BucketVariantTag", Tag::Int(v)),
                None => {
                    tag.remove("BucketVariantTag");
                }
            }
            match bucket.hunting_cooldown {
                Some(c) => tag.set("HuntingCooldown", Tag::Long(c)),
                None => {
                    tag.remove("HuntingCooldown");
                }
            }
            for (key, value) in [
                ("NoAI", bucket.no_ai),
                ("Silent", bucket.silent),
                ("NoGravity", bucket.no_gravity),
                ("Glowing", bucket.glowing),
                ("Invulnerable", bucket.invulnerable),
            ] {
                match value {
                    Some(flag) => tag.set(key, Tag::Byte(flag as i8)),
                    None => {
                        tag.remove(key);
                    }
                }
            }
        }

        // `EntityTag` brut (œuf de spawn, armor stand…) : réécrit tel quel
        // quand la pile en porte (hors `variant` seul d'un tableau), avant
        // l'éventuelle mise à jour de `variant` ci-dessous.
        if let Some(raw) = self.entity_tag_nbt.as_deref().and_then(hex_to_tag) {
            if matches!(raw, Tag::Compound(_)) {
                tag.set("EntityTag", raw);
            }
        }

        // `Painting.storeVariant` : `EntityTag.variant` (`minecraft:<nom>`),
        // en préservant les autres sous-champs d'`EntityTag` d'une pile
        // importée (`facing`, etc.).
        if let Some(variant) = &self.painting_variant {
            let mut entity_tag = match tag.get("EntityTag") {
                Some(Tag::Compound(v)) => v.clone(),
                _ => Vec::new(),
            };
            let full = with_namespace(variant);
            let full = if full.starts_with("minecraft:") {
                full
            } else {
                format!("minecraft:{full}")
            };
            let mut entity = Tag::Compound(entity_tag);
            entity.set("variant", Tag::String(full));
            tag.set("EntityTag", entity);
        }

        // `LightBlock.setLightOnStack` : `BlockStateTag.level` en chaîne,
        // seulement pour un niveau différent de 15 ; `copy_state` d'une
        // ruche écrit `BlockStateTag.honey_level` (chaîne 0..5).
        let light_level = self.block_state_level.filter(|level| *level < 15);
        if light_level.is_some() || self.beehive_honey_level.is_some() {
            let state_tag = match tag.get("BlockStateTag") {
                Some(Tag::Compound(v)) => v.clone(),
                _ => Vec::new(),
            };
            let mut state = Tag::Compound(state_tag);
            if let Some(level) = light_level {
                state.set("level", Tag::String(level.to_string()));
            }
            if let Some(level) = self.beehive_honey_level {
                state.set("honey_level", Tag::String(level.min(5).to_string()));
            }
            tag.set("BlockStateTag", state);
        }

        // `BundleItem` : `Items` (ListTag de compounds `{id, Count, [tag]}`)
        // à la **racine** du tag, sans `Slot`. L'ordre est celui de la liste
        // Vanilla (le dernier ajout en tête). `removeTagKey("Items")` quand le
        // sac est vide ; on ne touche jamais une liste `Items` à `Slot` d'un
        // autre item.
        let existing_top_items = matches!(tag.get("Items"), Some(Tag::List { .. }));
        let stale_bundle_items = existing_top_items
            && match tag.get("Items") {
                Some(Tag::List { items, .. }) => items.iter().all(|item| {
                    item.as_compound()
                        .is_some_and(|c| c.iter().all(|(k, _)| k != "Slot"))
                }),
                _ => false,
            };
        if self.bundle_items.is_empty() {
            if is_bundle || stale_bundle_items {
                tag.remove("Items");
            }
        } else {
            let items = self
                .bundle_items
                .iter()
                .map(|item| {
                    let mut c = Tag::Compound(Vec::new());
                    c.set("id", Tag::String(item.id.clone()));
                    c.set("Count", Tag::Byte(item.count.min(127) as i8));
                    if item.damage != 0 {
                        c.set("Damage", Tag::Int(item.damage));
                    }
                    let mut nested = item
                        .raw_tag
                        .as_deref()
                        .and_then(hex_to_tag)
                        .unwrap_or(Tag::Compound(Vec::new()));
                    if !matches!(&nested, Tag::Compound(_)) {
                        nested = Tag::Compound(Vec::new());
                    }
                    if let Some(meta) = &item.meta {
                        let short = item.id.strip_prefix("minecraft:").unwrap_or(&item.id);
                        meta.write_to_nbt_for_item(&mut nested, short);
                    }
                    if matches!(&nested, Tag::Compound(v) if !v.is_empty()) {
                        c.set("tag", nested);
                    }
                    c
                })
                .collect();
            tag.set(
                "Items",
                Tag::List {
                    elem_type: 10, // compound
                    items,
                },
            );
        }

        // `DebugStickItem` : `DebugProperty` (compound bloc → propriété).
        if self.debug_properties.is_empty() {
            tag.remove("DebugProperty");
        } else {
            let entries = self
                .debug_properties
                .iter()
                .map(|(block, prop)| {
                    (
                        with_namespace(block),
                        Tag::String(prop.clone()),
                    )
                })
                .collect();
            tag.set("DebugProperty", Tag::Compound(entries));
        }
    }

    /// Variante de [`ItemMeta::to_nbt`] qui part d'un compound existant et
    /// préserve ses champs inconnus.
    pub fn to_nbt_preserving(&self, base: &Tag) -> Tag {
        let mut tag = base.clone();
        self.write_to_nbt(&mut tag);
        tag
    }

    /// Lit les métadonnées d'un compound NBT.
    ///
    /// Tolérant : un tag non-compound, un champ du mauvais type ou une entrée
    /// d'enchantement incomplète est ignoré (valeurs par défaut). Les
    /// enchantements inconnus du registre sont conservés tels quels.
    pub fn from_nbt(tag: &Tag) -> Self {
        let mut meta = Self::default();
        if tag.as_compound().is_none() {
            return meta;
        }

        // `BundleItem.TAG_ITEMS` : `Items` à la racine du tag (liste de
        // `{id, Count, [tag]}` sans `Slot`). Une entrée illisible ou sans `id`
        // est ignorée ; l'ordre de la liste est conservé tel quel.
        if let Some(Tag::List { items, .. }) = tag.get("Items") {
            for item in items {
                let Some(c) = item.as_compound() else {
                    continue;
                };
                let Some(id) = c
                    .iter()
                    .find(|(k, _)| k == "id")
                    .and_then(|(_, v)| v.as_str())
                    .filter(|id| !id.is_empty())
                else {
                    continue;
                };
                let count = c
                    .iter()
                    .find(|(k, _)| k == "Count")
                    .and_then(|(_, v)| tag_i32(v))
                    .unwrap_or(1)
                    .clamp(0, 127) as u8;
                if count == 0 {
                    continue;
                }
                let damage = c
                    .iter()
                    .find(|(k, _)| k == "Damage")
                    .and_then(|(_, v)| tag_i32(v))
                    .unwrap_or(0);
                let nested = c.iter().find(|(k, _)| k == "tag").map(|(_, v)| v);
                let nested_meta = nested
                    .map(|nested| ItemMeta::from_nbt(nested))
                    .filter(|m| !m.is_empty());
                let raw_tag = nested.map(tag_to_hex);
                meta.bundle_items.push(BlockEntityItem {
                    slot: 0,
                    id: id.to_string(),
                    count,
                    damage: if damage != 0 {
                        damage
                    } else {
                        nested_meta.as_ref().map_or(0, |m| m.damage)
                    },
                    meta: nested_meta.map(Box::new),
                    raw_tag,
                });
            }
        }

        // `Enchantments` (items) et `StoredEnchantments` (livres enchantés)
        // alimentent la même liste unifiée ; un livre importé de Java conserve
        // ainsi ses enchantements côté moteur.
        for key in ["Enchantments", "StoredEnchantments"] {
            let Some(Tag::List { items, .. }) = tag.get(key) else {
                continue;
            };
            for item in items {
                let Some(c) = item.as_compound() else {
                    continue;
                };
                let Some(id) = c
                    .iter()
                    .find(|(k, _)| k == "id")
                    .and_then(|(_, v)| v.as_str())
                else {
                    continue;
                };
                let id = normalize(id);
                if id.is_empty() {
                    continue;
                }
                let level = c
                    .iter()
                    .find(|(k, _)| k == "lvl" || k == "level")
                    .and_then(|(_, v)| tag_i32(v))
                    .unwrap_or(0);
                if level < 1 {
                    continue;
                }
                if let Some(slot) = meta
                    .enchantments
                    .iter_mut()
                    .find(|e| normalize(&e.id) == id)
                {
                    slot.level = slot.level.max(level);
                } else {
                    meta.enchantments.push(EnchantmentInstance {
                        id: id.to_string(),
                        level,
                    });
                }
            }
        }

        // 1.20.1 : display.Name ; 1.20.5+ : custom_name.
        meta.custom_name = tag
            .get("display")
            .and_then(|d| d.get("Name"))
            .and_then(|n| n.as_str())
            .map(parse_name)
            .or_else(|| {
                tag.get("custom_name")
                    .and_then(|n| n.as_str())
                    .map(parse_name)
            });

        // `ItemStack.TAG_LORE` : `display.Lore` liste de composants JSON.
        if let Some(Tag::List { items, .. }) =
            tag.get("display").and_then(|d| d.get("Lore"))
        {
            for item in items {
                if let Some(raw) = item.as_str() {
                    meta.lore.push(parse_name(raw));
                }
            }
        }

        // `DyeableLeatherItem.getColor` : `display.color` (entier).
        meta.display_color = tag
            .get("display")
            .and_then(|d| d.get("color"))
            .and_then(tag_i32);

        meta.damage = tag.get("Damage").and_then(tag_i32).unwrap_or(0);
        meta.repair_cost = tag.get("RepairCost").and_then(tag_i32).unwrap_or(0);

        if let Some(Tag::Compound(trim)) = tag.get("Trim") {
            let pattern = trim
                .iter()
                .find(|(k, _)| k == "pattern")
                .and_then(|(_, v)| v.as_str());
            let material = trim
                .iter()
                .find(|(k, _)| k == "material")
                .and_then(|(_, v)| v.as_str());
            if let (Some(pattern), Some(material)) = (pattern, material) {
                meta.trim = Some(ArmorTrim {
                    pattern: pattern.to_string(),
                    material: material.to_string(),
                });
            }
        }

        meta.unbreakable = tag
            .get("Unbreakable")
            .and_then(tag_i32)
            .is_some_and(|v| v != 0);

        meta.hide_flags = tag.get("HideFlags").and_then(tag_i32).unwrap_or(0);

        meta.map_id = tag.get("map").and_then(tag_i32);
        meta.map_scale_direction = tag.get("map_scale_direction").and_then(tag_i32).unwrap_or(0);
        meta.map_to_lock = tag
            .get("map_to_lock")
            .and_then(tag_i32)
            .is_some_and(|v| v != 0);

        // `CrossbowItem.isCharged` / `getChargedProjectiles` : `Charged` est un
        // booléen NBT (Byte) ; la liste peut contenir des piles incomplètes,
        // ignorées comme `ItemStack.of` renvoie une pile vide.
        meta.charged = tag
            .get("Charged")
            .and_then(tag_i32)
            .is_some_and(|v| v != 0);
        if let Some(Tag::List { items, .. }) = tag.get("ChargedProjectiles") {
            for item in items {
                let Some(c) = item.as_compound() else {
                    continue;
                };
                let Some(id) = c
                    .iter()
                    .find(|(k, _)| k == "id")
                    .and_then(|(_, v)| v.as_str())
                else {
                    continue;
                };
                let count = c
                    .iter()
                    .find(|(k, _)| k == "Count")
                    .and_then(|(_, v)| tag_i32(v))
                    .unwrap_or(1)
                    .max(0) as u32;
                if count == 0 {
                    continue;
                }
                let tag = c.iter().find(|(k, _)| k == "tag").map(|(_, v)| v);
                let fireworks = tag
                    .and_then(|t| t.get("Fireworks"))
                    .and_then(fireworks_from_nbt);
                let potion = tag
                    .and_then(|t| t.get("Potion"))
                    .and_then(|v| v.as_str())
                    .map(|s| normalize(s).to_string())
                    .filter(|s| !s.is_empty());
                let mut custom_potion_effects = Vec::new();
                if let Some(Tag::List { items, .. }) =
                    tag.and_then(|t| t.get("CustomPotionEffects"))
                {
                    for item in items {
                        if let Some(effect) = potion_effect_from_nbt(item) {
                            custom_potion_effects.push(effect);
                        }
                    }
                }
                let custom_potion_color = tag
                    .and_then(|t| t.get("CustomPotionColor"))
                    .and_then(tag_i32);
                let mut charged = ChargedProjectile::with_potion(
                    id,
                    count,
                    potion,
                    custom_potion_effects,
                    custom_potion_color,
                );
                charged.fireworks = fireworks;
                meta.charged_projectiles.push(charged);
            }
        }

        // Potions : `PotionUtils.getPotion` lit la chaîne `Potion` ; un nom
        // inconnu retombe sur `Potions.EMPTY` (on conserve tout de même le nom
        // brut pour l'aller-retour NBT).
        meta.potion = tag
            .get("Potion")
            .and_then(|v| v.as_str())
            .map(|s| normalize(s).to_string())
            .filter(|s| !s.is_empty());
        if let Some(Tag::List { items, .. }) = tag.get("CustomPotionEffects") {
            for item in items {
                if let Some(effect) = potion_effect_from_nbt(item) {
                    meta.custom_potion_effects.push(effect);
                }
            }
        }
        meta.custom_potion_color = tag.get("CustomPotionColor").and_then(tag_i32);

        // `SuspiciousStewItem.listPotionEffects` : `Effects` en liste de
        // compounds (`EffectId`, `EffectDuration` défaut 160) ; les effets
        // inconnus du registre sont ignorés (`MobEffect.byId == null`).
        if let Some(Tag::List { items, .. }) = tag.get("Effects") {
            for item in items {
                let Some(c) = item.as_compound() else {
                    continue;
                };
                let Some(effect_id) = c
                    .iter()
                    .find(|(k, _)| k == "EffectId")
                    .and_then(|(_, v)| tag_i32(v))
                else {
                    continue;
                };
                if mob_effect_name(effect_id).is_none() {
                    continue;
                }
                let duration = c
                    .iter()
                    .find(|(k, _)| k == "EffectDuration")
                    .and_then(|(_, v)| tag_i32(v))
                    .unwrap_or(160);
                meta.stew_effects.push(StewEffect {
                    effect_id,
                    duration,
                });
            }
        }

        meta.instrument = tag
            .get("instrument")
            .and_then(|t| t.as_str())
            .map(str::to_string);

        // Boussole magnétisée : `LodestonePos` relu en coordonnées moteur
        // (`Y + 64`), `LodestoneDimension` et `LodestoneTracked` (Byte).
        meta.lodestone_pos = tag.get("LodestonePos").and_then(|p| {
            let c = p.as_compound()?;
            let get = |k: &str| {
                c.iter()
                    .find(|(name, _)| name == k)
                    .and_then(|(_, v)| tag_i32(v))
            };
            Some([get("X")?, get("Y")?.saturating_add(64), get("Z")?])
        });
        meta.lodestone_dimension = tag
            .get("LodestoneDimension")
            .and_then(|t| t.as_str())
            .map(str::to_string);
        meta.lodestone_tracked = tag
            .get("LodestoneTracked")
            .and_then(tag_i32)
            .map(|v| v != 0);

        // Variantes d'objets créatifs : `EntityTag.variant` (tableau) et
        // `BlockStateTag.level` (bloc de lumière, chaîne ou entier).
        meta.painting_variant = tag
            .get("EntityTag")
            .and_then(|entity| entity.get("variant"))
            .and_then(|v| v.as_str())
            .map(|name| normalize(name).to_string())
            .filter(|name| !name.is_empty());
        // `EntityTag` brut : conservé dès qu'il porte autre chose que le
        // seul `variant` d'un tableau (œuf de spawn, armor stand…).
        meta.entity_tag_nbt = match tag.get("EntityTag") {
            Some(entity @ Tag::Compound(entries))
                if entries.iter().any(|(key, _)| key != "variant") =>
            {
                Some(tag_to_hex(entity))
            }
            _ => None,
        };
        meta.block_state_level = tag
            .get("BlockStateTag")
            .and_then(|state| state.get("level"))
            .and_then(|value| {
                value
                    .as_str()
                    .and_then(|s| s.parse::<u8>().ok())
                    .or_else(|| tag_i32(value).and_then(|v| u8::try_from(v).ok()))
            })
            .filter(|level| *level < 15);
        meta.beehive_honey_level = tag
            .get("BlockStateTag")
            .and_then(|state| state.get("honey_level"))
            .and_then(|value| {
                value
                    .as_str()
                    .and_then(|s| s.parse::<u8>().ok())
                    .or_else(|| tag_i32(value).and_then(|v| u8::try_from(v).ok()))
            })
            .filter(|level| *level <= 5);
        if let Some(Tag::Compound(entries)) = tag.get("DebugProperty") {
            for (block, value) in entries {
                if let Some(prop) = value.as_str() {
                    if !prop.is_empty() {
                        meta.set_debug_property(block, prop);
                    }
                }
            }
        }

        // Livres : `pages` (`getList("pages", 8)`) ; les entrées non-texte
        // retombent sur une chaîne vide comme `ListTag.getString`.
        if let Some(Tag::List { items, .. }) = tag.get("pages") {
            for item in items {
                meta.book_pages
                    .push(item.as_str().unwrap_or("").to_string());
            }
        }
        meta.book_title = tag
            .get("title")
            .and_then(|t| t.as_str())
            .map(str::to_string);
        meta.book_author = tag
            .get("author")
            .and_then(|t| t.as_str())
            .map(str::to_string);
        meta.book_generation = tag.get("generation").and_then(tag_i32).unwrap_or(0);
        meta.book_resolved = tag.get("resolved").and_then(tag_i32).is_some_and(|v| v != 0);

        meta.fireworks = tag.get("Fireworks").and_then(fireworks_from_nbt);
        meta.firework_explosion = tag
            .get("Explosion")
            .and_then(firework_explosion_from_nbt);
        meta.skull_owner_nbt = tag.get("SkullOwner").map(tag_to_hex);

        // `BannerBlockEntity.getItemPatterns` : `BlockEntityTag.Patterns` en
        // liste de compounds (`contains("Patterns", 9)`). Les entrées sans
        // `Pattern` exploitable sont ignorées, comme `BannerPattern.byHash`
        // rend `null` pour un hashname inconnu (mais on conserve le hashname
        // brut pour l'aller-retour).
        if let Some(Tag::Compound(bet)) = tag.get("BlockEntityTag") {
            let patterns = bet
                .iter()
                .find(|(k, _)| k == "Patterns")
                .map(|(_, v)| v);
            if let Some(Tag::List { items, .. }) = patterns {
                for item in items {
                    let Some(c) = item.as_compound() else {
                        continue;
                    };
                    let Some(pattern) = c
                        .iter()
                        .find(|(k, _)| k == "Pattern")
                        .and_then(|(_, v)| v.as_str())
                    else {
                        continue;
                    };
                    if pattern.is_empty() {
                        continue;
                    }
                    let color = c
                        .iter()
                        .find(|(k, _)| k == "Color")
                        .and_then(|(_, v)| tag_i32(v))
                        .map(dye_by_id)
                        .unwrap_or(0);
                    meta.patterns
                        .push(BannerPatternInstance::new(pattern, color));
                }
            }
            // `PlayerHeadBlock` / `loot_table player_head` : le son de tête
            // (`note_block_sound`) vit dans `BlockEntityTag`.
            meta.note_block_sound = bet
                .iter()
                .find(|(k, _)| k == "note_block_sound")
                .and_then(|(_, v)| v.as_str())
                .map(str::to_string);
            // `ShieldItem.getColor` : `BlockEntityTag.Base` (`DyeColor.byId`,
            // identifiant inconnu → blanc ; absent = blanc, mais on conserve
            // l'absence pour distinguer un bouclier uni d'un bouclier décoré
            // blanc).
            meta.shield_base = bet
                .iter()
                .find(|(k, _)| k == "Base")
                .and_then(|(_, v)| tag_i32(v))
                .map(dye_by_id);
            // `DecoratedPotBlockEntity.Decorations.load` : `sherds` est une
            // liste de chaînes (ordre back, left, right, front) ; une face
            // manquante ou vide retombe sur `Items.BRICK` (`itemFromTag`).
            if let Some(Tag::List { items, .. }) =
                bet.iter().find(|(k, _)| k == "sherds").map(|(_, v)| v)
            {
                let sherd = |i: usize| -> String {
                    items
                        .get(i)
                        .and_then(|t| t.as_str())
                        .filter(|s| !s.is_empty())
                        .map(with_namespace)
                        .unwrap_or_else(|| "minecraft:brick".to_string())
                };
                meta.sherds = Some([sherd(0), sherd(1), sherd(2), sherd(3)]);
            }
            // `BaseContainerBlockEntity.Lock` : clé `Lock` (String) dans
            // `BlockEntityTag` (`LockCode.fromTag` : clé vide = NO_LOCK).
            meta.lock = bet
                .iter()
                .find(|(k, _)| k == "Lock")
                .and_then(|(_, v)| v.as_str())
                .filter(|key| !key.is_empty())
                .map(str::to_string);
            // `BlockEntityTag.Bees` : occupants d'une ruche/nid d'abeilles
            // (`BeehiveBlockEntity.load` via `copy_nbt`).
            meta.beehive_bees_nbt = bet
                .iter()
                .find(|(k, _)| k == "Bees")
                .map(|(_, v)| tag_to_hex(v));
            // `BlockEntityTag.Items` : contenu d'une boîte de shulker
            // (`ContainerHelper.loadAllItems`).
            if let Some(Tag::List { items, .. }) =
                bet.iter().find(|(k, _)| k == "Items").map(|(_, v)| v)
            {
                for item in items {
                    let Some(c) = item.as_compound() else {
                        continue;
                    };
                    let Some(id) = c
                        .iter()
                        .find(|(k, _)| k == "id")
                        .and_then(|(_, v)| v.as_str())
                        .filter(|id| !id.is_empty())
                    else {
                        continue;
                    };
                    let slot = c
                        .iter()
                        .find(|(k, _)| k == "Slot")
                        .and_then(|(_, v)| tag_i32(v))
                        .unwrap_or(0)
                        .max(0);
                    let count = c
                        .iter()
                        .find(|(k, _)| k == "Count")
                        .and_then(|(_, v)| tag_i32(v))
                        .unwrap_or(1)
                        .clamp(0, 127) as u8;
                    if count == 0 {
                        continue;
                    }
                    let damage = c
                        .iter()
                        .find(|(k, _)| k == "Damage")
                        .and_then(|(_, v)| tag_i32(v))
                        .unwrap_or(0);
                    let nested = c.iter().find(|(k, _)| k == "tag").map(|(_, v)| v);
                    let nested_meta = nested
                        .map(|tag| ItemMeta::from_nbt(tag))
                        .filter(|m| !m.is_empty());
                    let raw_tag = nested.map(tag_to_hex);
                    meta.block_entity_items.push(BlockEntityItem {
                        slot,
                        id: id.to_string(),
                        count,
                        damage: if damage != 0 {
                            damage
                        } else {
                            nested_meta
                                .as_ref()
                                .map_or(0, |m| m.damage)
                        },
                        meta: nested_meta.map(Box::new),
                        raw_tag,
                    });
                }
            }
            // `BlockEntityTag.Book` : livre rangé dans un bureau de lecture
            // (`LecternBlockEntity.saveAdditional` : `ItemStack.save`).
            if let Some(book) = bet
                .iter()
                .find(|(k, _)| k == "Book")
                .map(|(_, v)| v)
                .and_then(Tag::as_compound)
            {
                let id = book
                    .iter()
                    .find(|(k, _)| k == "id")
                    .and_then(|(_, v)| v.as_str())
                    .filter(|id| !id.is_empty());
                if let Some(id) = id {
                    let count = book
                        .iter()
                        .find(|(k, _)| k == "Count")
                        .and_then(|(_, v)| tag_i32(v))
                        .unwrap_or(1)
                        .clamp(0, 127) as u8;
                    if count > 0 {
                        let damage = book
                            .iter()
                            .find(|(k, _)| k == "Damage")
                            .and_then(|(_, v)| tag_i32(v))
                            .unwrap_or(0);
                        let nested = book.iter().find(|(k, _)| k == "tag").map(|(_, v)| v);
                        let nested_meta = nested
                            .map(|tag| ItemMeta::from_nbt(tag))
                            .filter(|m| !m.is_empty());
                        let raw_tag = nested.map(tag_to_hex);
                        meta.block_entity_book = Some(BlockEntityItem {
                            slot: 0,
                            id: with_namespace(id),
                            count,
                            damage: if damage != 0 {
                                damage
                            } else {
                                nested_meta.as_ref().map_or(0, |m| m.damage)
                            },
                            meta: nested_meta.map(Box::new),
                            raw_tag,
                        });
                    }
                }
            }
            // `BlockEntityTag.RecordItem` : disque chargé dans un juke-box
            // (`ItemStack.save` : compound `{id, Count, [Damage], [tag]}`).
            if let Some(record) = bet
                .iter()
                .find(|(k, _)| k == "RecordItem")
                .map(|(_, v)| v)
                .and_then(Tag::as_compound)
            {
                let id = record
                    .iter()
                    .find(|(k, _)| k == "id")
                    .and_then(|(_, v)| v.as_str())
                    .filter(|id| !id.is_empty());
                if let Some(id) = id {
                    let count = record
                        .iter()
                        .find(|(k, _)| k == "Count")
                        .and_then(|(_, v)| tag_i32(v))
                        .unwrap_or(1)
                        .clamp(0, 127) as u8;
                    if count > 0 {
                        let damage = record
                            .iter()
                            .find(|(k, _)| k == "Damage")
                            .and_then(|(_, v)| tag_i32(v))
                            .unwrap_or(0);
                        let nested = record.iter().find(|(k, _)| k == "tag").map(|(_, v)| v);
                        let nested_meta = nested
                            .map(|tag| ItemMeta::from_nbt(tag))
                            .filter(|m| !m.is_empty());
                        let raw_tag = nested.map(tag_to_hex);
                        meta.block_entity_record = Some(BlockEntityItem {
                            slot: 0,
                            id: id.to_string(),
                            count,
                            damage: if damage != 0 {
                                damage
                            } else {
                                nested_meta.as_ref().map_or(0, |m| m.damage)
                            },
                            meta: nested_meta.map(Box::new),
                            raw_tag,
                        });
                    }
                }
            }
        }

        // Seau de mob (`Bucketable` / `Axolotl` / `Tadpole` / `TropicalFish`) :
        // les champs ne sont lus que si au moins une clé connue est présente.
        let bucket_health = tag.get("Health").and_then(|t| match t {
            Tag::Float(v) => Some(*v),
            Tag::Double(v) => Some(*v as f32),
            _ => None,
        });
        let bucket_age = tag.get("Age").and_then(tag_i32);
        let bucket_variant = tag.get("Variant").and_then(tag_i32);
        let bucket_variant_tag = tag.get("BucketVariantTag").and_then(tag_i32);
        let bucket_hunting = tag.get("HuntingCooldown").and_then(|t| match t {
            Tag::Long(v) => Some(*v),
            Tag::Int(v) => Some(*v as i64),
            _ => None,
        });
        let bucket_flag = |key: &str| -> Option<bool> {
            tag.get(key).and_then(|t| match t {
                Tag::Byte(v) => Some(*v != 0),
                _ => None,
            })
        };
        let bucket_no_ai = bucket_flag("NoAI");
        let bucket_silent = bucket_flag("Silent");
        let bucket_no_gravity = bucket_flag("NoGravity");
        let bucket_glowing = bucket_flag("Glowing");
        let bucket_invulnerable = bucket_flag("Invulnerable");
        if bucket_health.is_some()
            || bucket_age.is_some()
            || bucket_variant.is_some()
            || bucket_variant_tag.is_some()
            || bucket_hunting.is_some()
            || bucket_no_ai.is_some()
            || bucket_silent.is_some()
            || bucket_no_gravity.is_some()
            || bucket_glowing.is_some()
            || bucket_invulnerable.is_some()
        {
            meta.bucket_tag = Some(BucketTag {
                health: bucket_health,
                age: bucket_age,
                variant: bucket_variant,
                bucket_variant_tag,
                hunting_cooldown: bucket_hunting,
                no_ai: bucket_no_ai,
                silent: bucket_silent,
                no_gravity: bucket_no_gravity,
                glowing: bucket_glowing,
                invulnerable: bucket_invulnerable,
            });
        }

        meta
    }
}

/// `MobEffectInstance.save` (l.253-269) : `Id` en int (Vanilla `putInt`),
/// `Amplifier` en byte, `Duration` en int et les trois booléens.
fn potion_effect_to_nbt(effect: &PotionEffectInstance) -> Tag {
    let mut c = Tag::Compound(Vec::new());
    c.set("Id", Tag::Int(effect.effect_id));
    c.set(
        "Amplifier",
        Tag::Byte(effect.amplifier.clamp(i8::MIN as i32, i8::MAX as i32) as i8),
    );
    c.set("Duration", Tag::Int(effect.duration));
    c.set("Ambient", Tag::Byte(effect.ambient as i8));
    c.set("ShowParticles", Tag::Byte(effect.show_particles as i8));
    c.set("ShowIcon", Tag::Byte(effect.show_icon as i8));
    c
}

/// `MobEffectInstance.load` (l.279-309) : `Id` inconnu → `None` (l'entrée est
/// ignorée par `PotionUtils.getCustomEffects`). `ShowParticles`/`ShowIcon`
/// absents valent vrai, `ShowIcon` hérite de `ShowParticles`.
fn potion_effect_from_nbt(tag: &Tag) -> Option<PotionEffectInstance> {
    let c = tag.as_compound()?;
    let field = |name: &str| c.iter().find(|(k, _)| k == name).map(|(_, v)| v);
    let effect_id = field("Id").and_then(tag_i32)?;
    mob_effect_name(effect_id)?;
    let amplifier = field("Amplifier").and_then(tag_i32).unwrap_or(0);
    let duration = field("Duration").and_then(tag_i32).unwrap_or(0);
    let ambient = field("Ambient").and_then(tag_i32).is_some_and(|v| v != 0);
    let show_particles = field("ShowParticles")
        .and_then(tag_i32)
        .map_or(true, |v| v != 0);
    let show_icon = field("ShowIcon")
        .and_then(tag_i32)
        .map_or(show_particles, |v| v != 0);
    Some(PotionEffectInstance {
        effect_id,
        amplifier,
        duration,
        ambient,
        show_particles,
        show_icon,
    })
}

/// Sérialise une explosion de feu d'artifice (`FireworkStarRecipe` :
/// `Colors` toujours écrit, `Type` toujours, `Trail`/`Flicker` seulement vrais,
/// `FadeColors` seulement par `FireworkStarFadeRecipe`).
fn firework_explosion_to_nbt(explosion: &FireworkExplosion) -> Tag {
    let mut c = Tag::Compound(Vec::new());
    c.set("Type", Tag::Byte(explosion.shape as i8));
    c.set("Colors", Tag::IntArray(explosion.colors.clone()));
    if !explosion.fade_colors.is_empty() {
        c.set("FadeColors", Tag::IntArray(explosion.fade_colors.clone()));
    }
    if explosion.trail {
        c.set("Trail", Tag::Byte(1));
    }
    if explosion.flicker {
        c.set("Flicker", Tag::Byte(1));
    }
    c
}

/// Relit une explosion de feu d'artifice ; `None` si le tag n'est pas un
/// compound.
fn firework_explosion_from_nbt(tag: &Tag) -> Option<FireworkExplosion> {
    let compound = tag.as_compound()?;
    let mut explosion = FireworkExplosion::default();
    for (key, value) in compound {
        match key.as_str() {
            "Type" => {
                if let Some(v) = tag_i32(value) {
                    explosion.shape = (v as i64 & 0xff) as u8;
                }
            }
            "Colors" => {
                if let Tag::IntArray(colors) = value {
                    explosion.colors = colors.clone();
                }
            }
            "FadeColors" => {
                if let Tag::IntArray(colors) = value {
                    explosion.fade_colors = colors.clone();
                }
            }
            "Trail" => {
                explosion.trail = tag_i32(value).is_some_and(|v| v != 0);
            }
            "Flicker" => {
                explosion.flicker = tag_i32(value).is_some_and(|v| v != 0);
            }
            _ => {}
        }
    }
    Some(explosion)
}

/// Sérialise le tag `Fireworks` (`FireworkRocketRecipe` : `Flight` toujours,
/// `Explosions` seulement si la liste est non vide).
fn fireworks_to_nbt(fireworks: &Fireworks) -> Tag {
    let mut c = Tag::Compound(Vec::new());
    c.set("Flight", Tag::Byte(fireworks.flight));
    if !fireworks.explosions.is_empty() {
        c.set(
            "Explosions",
            Tag::List {
                elem_type: 10, // compound
                items: fireworks
                    .explosions
                    .iter()
                    .map(firework_explosion_to_nbt)
                    .collect(),
            },
        );
    }
    c
}

/// Relit le tag `Fireworks` ; `None` si le tag n'est pas un compound.
fn fireworks_from_nbt(tag: &Tag) -> Option<Fireworks> {
    let compound = tag.as_compound()?;
    let mut fireworks = Fireworks::default();
    for (key, value) in compound {
        match key.as_str() {
            "Flight" => {
                if let Some(v) = tag_i32(value) {
                    fireworks.flight = (v as i64 & 0xff) as u8 as i8;
                }
            }
            "Explosions" => {
                if let Tag::List { items, .. } = value {
                    for item in items {
                        if let Some(explosion) = firework_explosion_from_nbt(item) {
                            fireworks.explosions.push(explosion);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some(fireworks)
}

/// `DyeColor.byId` (`ByIdMap.continuous` en `OutOfBoundsStrategy.ZERO`) :
/// un identifiant hors `0..=15` retombe sur blanc.
fn dye_by_id(id: i32) -> u8 {
    if (0..=15).contains(&id) {
        id as u8
    } else {
        0
    }
}

// ─────────────────────────── Exclusivités Vanilla ───────────────────────────

/// Groupes d'enchantements mutuellement exclusifs (1.20.1).
const CONFLICT_GROUPS: &[&[&str]] = &[
    &[
        "protection",
        "fire_protection",
        "blast_protection",
        "projectile_protection",
    ],
    &["sharpness", "smite", "bane_of_arthropods"],
    &["silk_touch", "fortune"],
    &["depth_strider", "frost_walker"],
    &["loyalty", "riptide"],
    &["infinity", "mending"],
];

/// Vrai si deux enchantements (hors même id) sont exclusifs.
fn conflicts(a: &str, b: &str) -> bool {
    let a = normalize(a);
    let b = normalize(b);
    if a == b {
        return false;
    }
    CONFLICT_GROUPS
        .iter()
        .any(|group| group.contains(&a) && group.contains(&b))
}

// ─────────────────────────────── Helpers ────────────────────────────────────

/// Retire le namespace `minecraft:` (les namespaces de mod sont conservés).
fn normalize(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Ajoute `minecraft:` si l'identifiant n'a pas déjà un namespace.
fn with_namespace(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

/// Lit un entier NBT quel que soit son type numérique (Byte/Short/Int/Long).
fn tag_i32(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(*v as i32),
        Tag::Short(v) => Some(*v as i32),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

/// Sérialise un nom en composant texte JSON 1.20 (`{"text":"…"}`).
fn name_json(name: &str) -> String {
    serde_json::json!({ "text": name }).to_string()
}

/// Composant texte JSON 1.20 d'un nom (`Component.Serializer.toJson`),
/// utilisé pour `CustomName` des block entities.
pub fn component_json_text(name: &str) -> String {
    name_json(name)
}

/// Texte brut d'un composant JSON 1.20 (`Component.getString`) ou chaîne
/// simple ; une chaîne non JSON est retournée telle quelle.
pub fn component_plain_text(raw: &str) -> String {
    parse_name(raw)
}

/// Encode des octets en hexadécimal minuscule.
fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Décode une chaîne hexadécimale (`None` si invalide).
fn hex_to_bytes(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Some(out)
}

/// Sérialise un compound NBT en hexadécimal (champs inconnus des piles de
/// `BlockEntityTag.Items`).
pub fn tag_to_hex(tag: &Tag) -> String {
    let bytes = mc_anvil::nbt::write(&mc_anvil::nbt::Root::new(tag.clone()));
    bytes_to_hex(&bytes)
}

/// Relit un compound NBT encodé par [`tag_to_hex`].
pub fn hex_to_tag(hex: &str) -> Option<Tag> {
    let bytes = hex_to_bytes(hex)?;
    mc_anvil::nbt::parse(&bytes).ok().map(|root| root.tag)
}

/// Extrait le texte d'un composant JSON (`{"text":"…"}`, chaîne simple, ou
/// `extra`). En cas de JSON invalide, retourne la chaîne brute.
fn parse_name(raw: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_string();
    };
    match value {
        serde_json::Value::String(s) => s,
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(text)) = map.get("text") {
                return text.clone();
            }
            if let Some(serde_json::Value::Array(extra)) = map.get("extra") {
                let joined: String = extra
                    .iter()
                    .filter_map(|part| match part {
                        serde_json::Value::String(s) => Some(s.as_str()),
                        serde_json::Value::Object(m) => m.get("text").and_then(|t| t.as_str()),
                        _ => None,
                    })
                    .collect();
                if !joined.is_empty() {
                    return joined;
                }
            }
            raw.to_string()
        }
        _ => raw.to_string(),
    }
}

// ──────────────────────────────── Tests ─────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn meta_with(enchantments: &[(&str, i32)]) -> ItemMeta {
        let mut meta = ItemMeta::new();
        for (id, level) in enchantments {
            assert!(meta.add(id, *level), "{id} {level} devrait être applicable");
        }
        meta
    }

    fn enchant_id(tag: &Tag, index: usize) -> Option<&str> {
        tag.get("Enchantments")
            .and_then(|l| l.as_list())
            .and_then(|items| items.get(index))
            .and_then(|c| c.get("id"))
            .and_then(|id| id.as_str())
    }

    #[test]
    fn aller_retour_nbt_complet() {
        let meta = ItemMeta {
            enchantments: vec![
                EnchantmentInstance::new("sharpness", 5),
                EnchantmentInstance::new("mending", 1),
            ],
            custom_name: Some("Lame \"Épée\"".to_string()),
            damage: 42,
            repair_cost: 3,
            trim: Some(ArmorTrim {
                pattern: "minecraft:coast".to_string(),
                material: "minecraft:gold".to_string(),
            }),
            unbreakable: true,
            map_id: Some(7),
            map_scale_direction: 1,
            map_to_lock: true,
            patterns: vec![
                BannerPatternInstance::new("cre", 14),
                BannerPatternInstance::new("bo", 1),
            ],
            ..ItemMeta::default()
        };

        let nbt = meta.to_nbt();
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Les champs NBT sont bien ceux de 1.20.1.
        assert_eq!(enchant_id(&nbt, 0), Some("minecraft:sharpness"));
        assert_eq!(
            nbt.get("Enchantments")
                .and_then(|l| l.as_list())
                .and_then(|i| i.first())
                .and_then(|c| c.get("lvl")),
            Some(&Tag::Short(5))
        );
        assert_eq!(nbt.get("Damage"), Some(&Tag::Int(42)));
        assert_eq!(nbt.get("RepairCost"), Some(&Tag::Int(3)));
        assert_eq!(nbt.get("Unbreakable"), Some(&Tag::Byte(1)));
        assert_eq!(
            nbt.get("Trim")
                .and_then(|t| t.get("pattern"))
                .and_then(|p| p.as_str()),
            Some("minecraft:coast")
        );
    }

    #[test]
    fn pot_decore_sherds_nbt_aller_retour() {
        // `DecoratedPotBlockEntity.Decorations.save` : `BlockEntityTag.sherds`
        // = liste de 4 chaînes namespacées (back, left, right, front).
        let sherds = [
            "minecraft:heart_pottery_sherd".to_string(),
            "minecraft:brick".to_string(),
            "minecraft:skull_pottery_sherd".to_string(),
            "minecraft:brick".to_string(),
        ];
        let meta = ItemMeta {
            sherds: Some(sherds.clone()),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        let bet = nbt
            .get("BlockEntityTag")
            .and_then(Tag::as_compound)
            .expect("BlockEntityTag");
        let list = bet
            .iter()
            .find(|(k, _)| k == "sherds")
            .map(|(_, v)| v)
            .and_then(Tag::as_list)
            .expect("sherds");
        assert_eq!(list.len(), 4);
        assert_eq!(
            list.iter()
                .map(|t| t.as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "minecraft:heart_pottery_sherd",
                "minecraft:brick",
                "minecraft:skull_pottery_sherd",
                "minecraft:brick"
            ]
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Sans namespace dans le champ : `with_namespace` rétablit
        // `minecraft:` à l'écriture.
        let short = ItemMeta {
            sherds: Some([
                "angler_pottery_sherd".to_string(),
                "brick".to_string(),
                "brick".to_string(),
                "brick".to_string(),
            ]),
            ..ItemMeta::default()
        };
        let short_nbt = short.to_nbt();
        let read = ItemMeta::from_nbt(&short_nbt);
        assert_eq!(
            read.sherds,
            Some([
                "minecraft:angler_pottery_sherd".to_string(),
                "minecraft:brick".to_string(),
                "minecraft:brick".to_string(),
                "minecraft:brick".to_string(),
            ])
        );

        // Liste courte ou entrée vide : les faces absentes retombent sur brick
        // (`Decorations.itemFromTag`).
        let mut java = Tag::Compound(Vec::new());
        let mut bet = Tag::Compound(Vec::new());
        bet.set(
            "sherds",
            Tag::List {
                elem_type: 8,
                items: vec![
                    Tag::String("minecraft:prize_pottery_sherd".to_string()),
                    Tag::String(String::new()),
                ],
            },
        );
        bet.set("unknown", Tag::Int(3));
        java.set("BlockEntityTag", bet);
        let parsed = ItemMeta::from_nbt(&java);
        assert_eq!(
            parsed.sherds,
            Some([
                "minecraft:prize_pottery_sherd".to_string(),
                "minecraft:brick".to_string(),
                "minecraft:brick".to_string(),
                "minecraft:brick".to_string(),
            ])
        );

        // Effacer `sherds` retire la clé sans toucher au reste du compound.
        let cleared = ItemMeta::default().to_nbt_preserving(&parsed.to_nbt_preserving(&java));
        assert!(cleared.get("BlockEntityTag").and_then(|b| b.get("sherds")).is_none());
        assert_eq!(
            cleared
                .get("BlockEntityTag")
                .and_then(|b| b.get("unknown"))
                .and_then(Tag::as_i32),
            Some(3)
        );
    }

    #[test]
    fn nbt_vide_est_minimal() {
        let meta = ItemMeta::new();
        assert!(meta.is_empty());
        let nbt = meta.to_nbt();
        assert_eq!(nbt, Tag::Compound(Vec::new()));
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
    }

    #[test]
    fn hide_flags_banniere_funeste_est_lu_et_ecrit() {
        let meta = ItemMeta {
            hide_flags: 32, // ItemStack.TooltipPart.ADDITIONAL
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        assert_eq!(nbt.get("HideFlags"), Some(&Tag::Int(32)));
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Absent → 0, et l'écriture d'un zéro retire le tag.
        let cleared = ItemMeta {
            hide_flags: 0,
            ..ItemMeta::default()
        };
        assert!(cleared.is_empty());
        assert!(cleared.to_nbt().get("HideFlags").is_none());
        assert_eq!(ItemMeta::from_nbt(&Tag::Compound(Vec::new())).hide_flags, 0);
    }

    #[test]
    fn bouclier_decore_base_et_patterns_aller_retour() {
        let meta = ItemMeta {
            patterns: vec![BannerPatternInstance::new("cre", 15)],
            shield_base: Some(14),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        let bet = match nbt.get("BlockEntityTag") {
            Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
            _ => panic!("BlockEntityTag"),
        };
        assert_eq!(bet.get("Base"), Some(&Tag::Int(14)));
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Bouclier décoré sans motif (bannière unie) : `Base` suffit à créer
        // le `BlockEntityTag` et l'id de block entity.
        let plain_decorated = ItemMeta {
            shield_base: Some(0),
            ..ItemMeta::default()
        };
        let nbt = plain_decorated.to_nbt();
        let bet = nbt.get("BlockEntityTag").and_then(Tag::as_compound);
        assert_eq!(
            bet.and_then(|v| v.iter().find(|(k, _)| k == "id"))
                .and_then(|(_, t)| t.as_str()),
            Some("minecraft:banner")
        );
        assert_eq!(
            bet.and_then(|v| v.iter().find(|(k, _)| k == "Base"))
                .map(|(_, t)| t),
            Some(&Tag::Int(0))
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), plain_decorated);

        // Effacer les motifs et la base retire le `BlockEntityTag`.
        let cleared = ItemMeta { shield_base: None, ..plain_decorated };
        assert!(cleared.to_nbt().get("BlockEntityTag").is_none());
    }

    #[test]
    fn motifs_banniere_format_java_et_lecture_block_entity_tag() {
        let meta = ItemMeta {
            patterns: vec![
                BannerPatternInstance::new("cre", 14),
                BannerPatternInstance::new("bo", 1),
            ],
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        // `BlockEntityTag` : id de block entity + liste « Patterns » (type 9,
        // éléments compound 10), `Pattern` = hashname, `Color` = int.
        let bet = match nbt.get("BlockEntityTag") {
            Some(Tag::Compound(v)) => Tag::Compound(v.clone()),
            _ => panic!("BlockEntityTag"),
        };
        assert_eq!(
            bet.get("id").and_then(|t| t.as_str()),
            Some("minecraft:banner")
        );
        let list = bet
            .get("Patterns")
            .and_then(|t| t.as_list())
            .expect("Patterns");
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0].get("Pattern").and_then(|t| t.as_str()),
            Some("cre")
        );
        assert_eq!(list[0].get("Color"), Some(&Tag::Int(14)));
        assert_eq!(
            list[1].get("Pattern").and_then(|t| t.as_str()),
            Some("bo")
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Lecture d'un compound écrit par Java (ordre des champs libre).
        let mut java = Tag::Compound(Vec::new());
        let mut b = Tag::Compound(Vec::new());
        b.set("id", Tag::String("minecraft:banner".to_string()));
        b.set(
            "Patterns",
            Tag::List {
                elem_type: 10,
                items: vec![{
                    let mut c = Tag::Compound(Vec::new());
                    c.set("Color", Tag::Int(15));
                    c.set("Pattern", Tag::String("sku".to_string()));
                    c
                }],
            },
        );
        java.set("BlockEntityTag", b);
        let read = ItemMeta::from_nbt(&java);
        assert_eq!(read.patterns, vec![BannerPatternInstance::new("sku", 15)]);

        // Une bannière unie retire `Patterns` sans effacer le reste du
        // compound `BlockEntityTag`.
        let mut base = java.clone();
        if let Some(Tag::Compound(fields)) = base.get("BlockEntityTag").cloned() {
            let mut bet = Tag::Compound(fields);
            bet.set("Foo", Tag::Int(2));
            base.set("BlockEntityTag", bet);
        }
        let plain = ItemMeta::default().to_nbt_preserving(&base);
        let bet = plain
            .get("BlockEntityTag")
            .and_then(|t| t.as_compound())
            .expect("BlockEntityTag conservé");
        assert!(!bet.iter().any(|(k, _)| k == "Patterns"));
        assert_eq!(
            bet.iter()
                .find(|(k, _)| k == "Foo")
                .map(|(_, v)| v.clone()),
            Some(Tag::Int(2))
        );
    }

    #[test]
    fn tags_inconnus_preserves() {
        let mut base = Tag::Compound(Vec::new());
        base.set("Foo", Tag::Int(7));
        base.set("CustomModelData", Tag::Int(1234));
        let mut display = Tag::Compound(Vec::new());
        display.set("Name", Tag::String("{\"text\":\"Ancien\"}".to_string()));
        display.set("custom_display_field", Tag::Int(99));
        base.set("display", display);
        let mut trim = Tag::Compound(Vec::new());
        trim.set("pattern", Tag::String("minecraft:coast".to_string()));
        trim.set("material", Tag::String("minecraft:gold".to_string()));
        trim.set("custom_trim_field", Tag::Byte(2));
        base.set("Trim", trim);

        let meta = ItemMeta {
            custom_name: Some("Nouveau".to_string()),
            trim: Some(ArmorTrim {
                pattern: "minecraft:coast".to_string(),
                material: "minecraft:gold".to_string(),
            }),
            ..ItemMeta::default()
        };
        let out = meta.to_nbt_preserving(&base);

        assert_eq!(out.get("Foo"), Some(&Tag::Int(7)));
        assert_eq!(out.get("CustomModelData"), Some(&Tag::Int(1234)));
        // Le nom est remplacé, les sous-champs inconnus de display restent.
        assert!(out
            .get("display")
            .and_then(|d| d.get("Name"))
            .and_then(|n| n.as_str())
            .is_some_and(|n| n.contains("Nouveau")));
        assert_eq!(
            out.get("display").and_then(|d| d.get("custom_display_field")).and_then(tag_i32),
            Some(99)
        );
        // Sous-champ inconnu de Trim conservé.
        assert_eq!(
            out.get("Trim").and_then(|t| t.get("custom_trim_field")),
            Some(&Tag::Byte(2))
        );
    }

    #[test]
    fn merge_meme_niveau_plus_un_plafonne() {
        let a = meta_with(&[("sharpness", 2)]);
        let b = meta_with(&[("sharpness", 2)]);
        assert_eq!(a.combine(&b).level("sharpness"), 3);

        let a = meta_with(&[("sharpness", 4)]);
        let b = meta_with(&[("sharpness", 4)]);
        assert_eq!(a.combine(&b).level("sharpness"), 5);

        // Déjà au maximum : le plafond tient.
        let a = meta_with(&[("sharpness", 5)]);
        let b = meta_with(&[("sharpness", 5)]);
        assert_eq!(a.combine(&b).level("sharpness"), 5);
    }

    #[test]
    fn merge_niveaux_differents_garde_le_plus_haut() {
        let a = meta_with(&[("sharpness", 2)]);
        let b = meta_with(&[("sharpness", 4)]);
        assert_eq!(a.combine(&b).level("sharpness"), 4);
        assert_eq!(b.combine(&a).level("sharpness"), 4);
    }

    #[test]
    fn merge_ajoute_les_nouveaux_et_ignore_les_incompatibles() {
        let a = meta_with(&[("silk_touch", 1)]);
        let b = meta_with(&[("fortune", 3), ("unbreaking", 3)]);
        let out = a.combine(&b);
        assert_eq!(out.level("silk_touch"), 1);
        assert_eq!(
            out.level("fortune"),
            0,
            "fortune est exclusive avec silk_touch"
        );
        assert_eq!(out.level("unbreaking"), 3);

        let a = meta_with(&[("protection", 4)]);
        let b = meta_with(&[("fire_protection", 4)]);
        assert_eq!(a.combine(&b).level("fire_protection"), 0);
    }

    #[test]
    fn merge_borne_par_le_type_d_item() {
        let pick = ItemMeta::new();
        let sword_enchants = meta_with(&[("sharpness", 3), ("efficiency", 2)]);
        let out = pick.combine_for(&sword_enchants, "diamond_pickaxe");
        assert_eq!(out.level("sharpness"), 0);
        assert_eq!(out.level("efficiency"), 2);

        let out = pick.combine_for(&sword_enchants, "diamond_sword");
        assert_eq!(out.level("sharpness"), 3);
        assert_eq!(out.level("efficiency"), 0);
    }

    #[test]
    fn penalite_de_travail_anterieur() {
        let mut a = meta_with(&[("sharpness", 3)]);
        a.repair_cost = 2;
        let mut b = meta_with(&[("unbreaking", 2)]);
        b.repair_cost = 3;
        assert_eq!(a.combined_repair_cost(&b), 7);
        assert_eq!(a.combine(&b).repair_cost, 7);

        // Deux items neufs -> 1 (2 * 0 + 1), comme Vanilla.
        let fresh = ItemMeta::new();
        assert_eq!(fresh.combined_repair_cost(&fresh), 1);
        assert_eq!(fresh.combine(&fresh).repair_cost, 1);
    }

    #[test]
    fn nom_json_et_echappement() {
        let meta = ItemMeta {
            custom_name: Some("Lame \"Épée\" \\ test".to_string()),
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        let raw = nbt
            .get("display")
            .and_then(|d| d.get("Name"))
            .and_then(|n| n.as_str())
            .expect("display.Name");
        let value: serde_json::Value = serde_json::from_str(raw).expect("JSON valide");
        assert_eq!(value["text"], "Lame \"Épée\" \\ test");
        assert_eq!(ItemMeta::from_nbt(&nbt).custom_name, meta.custom_name);

        // custom_name (1.20.5+) accepté en lecture.
        let mut newer = Tag::Compound(Vec::new());
        newer.set(
            "custom_name",
            Tag::String("{\"text\":\"Moderne\"}".to_string()),
        );
        assert_eq!(
            ItemMeta::from_nbt(&newer).custom_name.as_deref(),
            Some("Moderne")
        );
    }

    #[test]
    fn trim_aller_retour() {
        let meta = ItemMeta {
            trim: Some(ArmorTrim {
                pattern: "minecraft:rib".to_string(),
                material: "minecraft:amethyst".to_string(),
            }),
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Trim incomplet -> ignoré.
        let mut incomplete = Tag::Compound(Vec::new());
        let mut trim = Tag::Compound(Vec::new());
        trim.set("pattern", Tag::String("minecraft:rib".to_string()));
        incomplete.set("Trim", trim);
        assert_eq!(ItemMeta::from_nbt(&incomplete).trim, None);
    }

    #[test]
    fn nbt_invalide_est_tolere() {
        // Tag racine non-compound.
        assert_eq!(ItemMeta::from_nbt(&Tag::Int(5)), ItemMeta::default());
        assert_eq!(ItemMeta::from_nbt(&Tag::End), ItemMeta::default());

        // Types incorrects partout.
        let mut bad = Tag::Compound(Vec::new());
        bad.set("Enchantments", Tag::String("pas une liste".to_string()));
        bad.set("Damage", Tag::String("beaucoup".to_string()));
        bad.set(
            "RepairCost",
            Tag::List {
                elem_type: 0,
                items: vec![],
            },
        );
        bad.set("display", Tag::Int(1));
        bad.set("Trim", Tag::String("non".to_string()));
        bad.set("Unbreakable", Tag::String("oui".to_string()));
        assert_eq!(ItemMeta::from_nbt(&bad), ItemMeta::default());

        // Entrées d'enchantement incomplètes ou invalides : ignorées.
        let mut list = Tag::Compound(Vec::new());
        list.set(
            "Enchantments",
            Tag::List {
                elem_type: 10,
                items: vec![
                    Tag::Compound(vec![("lvl".to_string(), Tag::Short(3))]), // pas d'id
                    Tag::Compound(vec![("id".to_string(), Tag::String("fortune".into()))]), // pas de lvl
                    Tag::Compound(vec![
                        ("id".to_string(), Tag::String("sharpness".into())),
                        ("lvl".to_string(), Tag::Short(0)),
                    ]), // niveau nul
                    Tag::String("pas un compound".into()),
                    Tag::Compound(vec![
                        ("id".to_string(), Tag::String("minecraft:unbreaking".into())),
                        ("lvl".to_string(), Tag::Int(2)),
                    ]),
                ],
            },
        );
        let meta = ItemMeta::from_nbt(&list);
        assert_eq!(
            meta.enchantments,
            vec![EnchantmentInstance::new("unbreaking", 2)]
        );
    }

    #[test]
    fn add_remove_level_et_can_apply() {
        let mut meta = ItemMeta::new();
        assert!(meta.add("sharpness", 5));
        assert_eq!(meta.level("sharpness"), 5);
        assert_eq!(meta.level("minecraft:sharpness"), 5);
        assert_eq!(meta.level("inconnu"), 0);
        assert!(meta.remove("minecraft:sharpness").is_some());
        assert_eq!(meta.level("sharpness"), 0);
        assert!(meta.remove("sharpness").is_none());

        assert!(!meta.can_apply("sharpness", 0));
        assert!(!meta.can_apply("sharpness", 6));
        assert!(meta.can_apply("sharpness", 5));
        assert!(meta.can_apply("fortune", 3));

        // Exclusivité.
        assert!(meta.add("silk_touch", 1));
        assert!(!meta.can_apply("fortune", 3));
        assert!(!meta.add("fortune", 3));
        assert_eq!(meta.level("fortune"), 0);
    }

    #[test]
    fn enchantement_inconnu_preserve_dans_nbt_et_merge() {
        let mut custom = Tag::Compound(Vec::new());
        custom.set(
            "Enchantments",
            Tag::List {
                elem_type: 10,
                items: vec![Tag::Compound(vec![
                    ("id".to_string(), Tag::String("mymod:beam".into())),
                    ("lvl".to_string(), Tag::Short(4)),
                ])],
            },
        );
        let meta = ItemMeta::from_nbt(&custom);
        assert_eq!(meta.level("mymod:beam"), 4);
        // Namespace non-minecraft conservé à l'écriture.
        assert_eq!(enchant_id(&meta.to_nbt(), 0), Some("mymod:beam"));

        // Fusion : niveaux égaux -> pas de dépassement faute de max_level connu.
        let merged = meta.combine(&meta);
        assert_eq!(merged.level("mymod:beam"), 4);
    }

    #[test]
    fn unbreakable_lecture_tolerante() {
        let mut tag = Tag::Compound(Vec::new());
        tag.set("Unbreakable", Tag::Int(1));
        assert!(ItemMeta::from_nbt(&tag).unbreakable);
        tag.set("Unbreakable", Tag::Byte(0));
        assert!(!ItemMeta::from_nbt(&tag).unbreakable);
    }

    #[test]
    fn write_to_nbt_sur_tag_non_compound() {
        let meta = ItemMeta {
            damage: 3,
            ..ItemMeta::default()
        };
        let mut tag = Tag::Int(9);
        meta.write_to_nbt(&mut tag);
        assert_eq!(tag.get("Damage"), Some(&Tag::Int(3)));
    }

    /// Arbalète chargée : `Charged` (Byte) + `ChargedProjectiles`
    /// (`List<compound>` `id`/`Count`), aller-retour NBT exact
    /// (`CrossbowItem.setCharged` / `addChargedProjectile`).
    #[test]
    fn arbalete_chargee_aller_retour_nbt() {
        let meta = ItemMeta {
            charged: true,
            charged_projectiles: vec![
                ChargedProjectile::new("minecraft:arrow", 1),
                ChargedProjectile::new("minecraft:spectral_arrow", 1),
                ChargedProjectile::new("minecraft:firework_rocket", 1),
            ],
            ..ItemMeta::default()
        };
        assert!(meta.crossbow_charged());
        assert!(!meta.is_empty());
        let tag = meta.to_nbt();
        assert_eq!(tag.get("Charged"), Some(&Tag::Byte(1)));
        let Some(Tag::List { elem_type, items }) = tag.get("ChargedProjectiles") else {
            panic!("ChargedProjectiles absent");
        };
        assert_eq!(*elem_type, 10);
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[0].get("id").and_then(Tag::as_str),
            Some("minecraft:arrow")
        );
        assert_eq!(items[0].get("Count"), Some(&Tag::Byte(1)));

        let relu = ItemMeta::from_nbt(&tag);
        assert_eq!(relu, meta);
    }

    /// `DyeableLeatherItem.TAG_COLOR` : `display.color` (int) est lu et écrit
    /// sans perdre les autres champs de `display`.
    #[test]
    fn couleur_cuir_display() {
        let mut display = Tag::Compound(Vec::new());
        display.set("color", Tag::Int(0x123456));
        display.set("Name", Tag::String("{\"text\":\"Cuir\"}".to_string()));
        let mut tag = Tag::Compound(Vec::new());
        tag.set("display", display);

        let meta = ItemMeta::from_nbt(&tag);
        assert_eq!(meta.display_color, Some(0x123456));
        assert_eq!(meta.custom_name.as_deref(), Some("Cuir"));

        let written = meta.to_nbt();
        assert_eq!(
            written.get("display").and_then(|d| d.get("color")).and_then(tag_i32),
            Some(0x123456)
        );
        assert!(written
            .get("display")
            .and_then(|d| d.get("Name"))
            .is_some());

        let cleared = ItemMeta {
            display_color: None,
            ..meta
        };
        let written = cleared.to_nbt();
        assert!(written.get("display").and_then(|d| d.get("color")).is_none());
        assert!(written.get("display").is_some(), "Name conservé");
    }

    /// `Charged` faux/absent et liste vide ne polluent pas le NBT ; une pile
    /// de projectile sans `Count` vaut 1 (`ItemStack` par défaut).
    #[test]
    fn arbalete_nbt_tolerant() {
        let mut tag = Tag::Compound(Vec::new());
        tag.set("Charged", Tag::Byte(0));
        tag.set(
            "ChargedProjectiles",
            Tag::List {
                elem_type: 10,
                items: vec![Tag::Compound(vec![(
                    "id".to_string(),
                    Tag::String("minecraft:arrow".into()),
                )])],
            },
        );
        let meta = ItemMeta::from_nbt(&tag);
        assert!(!meta.charged);
        assert!(!meta.crossbow_charged());
        assert_eq!(meta.charged_projectiles.len(), 1);
        assert_eq!(meta.charged_projectiles[0].count, 1);

        let empty = ItemMeta::default();
        let written = empty.to_nbt();
        assert!(written.get("Charged").is_none());
        assert!(written.get("ChargedProjectiles").is_none());
    }

    /// `Fireworks` d'une fusée : aller-retour NBT exact (`Flight`, `Explosions`
    /// `Type`/`Colors`/`FadeColors`/`Trail`/`Flicker`).
    #[test]
    fn fusee_fireworks_aller_retour_nbt() {
        let fireworks = Fireworks::new(
            2,
            vec![
                FireworkExplosion::new(
                    FireworkShape::Star,
                    vec![0xFF0000, 0x00FF00],
                    vec![0x0000FF],
                    true,
                    false,
                ),
                FireworkExplosion::new(FireworkShape::Creeper, vec![], vec![], false, true),
            ],
        );
        let meta = ItemMeta {
            fireworks: Some(fireworks.clone()),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        let fw = nbt.get("Fireworks").and_then(Tag::as_compound).expect("Fireworks");
        assert_eq!(
            fw.iter().find(|(k, _)| k == "Flight").map(|(_, v)| v),
            Some(&Tag::Byte(2))
        );
        let list = nbt
            .get("Fireworks")
            .and_then(|t| t.get("Explosions"))
            .and_then(|t| t.as_list())
            .expect("Explosions");
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0].get("Type"),
            Some(&Tag::Byte(FireworkShape::Star.id() as i8))
        );
        assert_eq!(
            list[0].get("Colors"),
            Some(&Tag::IntArray(vec![0xFF0000, 0x00FF00]))
        );
        assert_eq!(
            list[0].get("FadeColors"),
            Some(&Tag::IntArray(vec![0x0000FF]))
        );
        assert_eq!(list[0].get("Trail"), Some(&Tag::Byte(1)));
        assert!(list[0].get("Flicker").is_none());
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
    }

    /// Étoile : tag `Explosion` direct, `Colors` toujours écrit (même vide),
    /// `Type` par défaut 0 et `Shape.byId` hors bornes → `SMALL_BALL`.
    #[test]
    fn etoile_firework_explosion_aller_retour() {
        let explosion = FireworkExplosion::new(FireworkShape::Burst, vec![], vec![], false, true);
        let meta = ItemMeta {
            firework_explosion: Some(explosion),
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        let e = nbt.get("Explosion").and_then(Tag::as_compound).expect("Explosion");
        assert_eq!(
            e.iter().find(|(k, _)| k == "Colors").map(|(_, v)| v),
            Some(&Tag::IntArray(vec![]))
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Compound Java minimal (Type absent → 0).
        let mut java = Tag::Compound(Vec::new());
        java.set("Type", Tag::Byte(99));
        java.set("Colors", Tag::IntArray(vec![0x123456]));
        let read = firework_explosion_from_nbt(&java).expect("compound minimal");
        assert_eq!(read.shape(), FireworkShape::SmallBall, "hors bornes → 0");
        assert_eq!(read.colors, vec![0x123456]);
        assert_eq!(FireworkExplosion::default().colors_or_black(), vec![1973019]);

        // Tag `Explosion` imbriqué (forme réelle de l'étoile).
        let mut nested = Tag::Compound(Vec::new());
        nested.set("Explosion", java);
        let read = ItemMeta::from_nbt(&nested)
            .firework_explosion
            .expect("Explosion imbriqué");
        assert_eq!(read.shape(), FireworkShape::SmallBall);
        assert_eq!(read.colors, vec![0x123456]);
    }

    /// Une fusée chargée conserve son tag `Fireworks` dans
    /// `ChargedProjectiles[i].tag.Fireworks` (`CrossbowItem` copie la pile).
    #[test]
    fn arbalete_fusee_chargee_conserve_fireworks() {
        let fireworks = Fireworks::new(1, vec![FireworkExplosion::new(
            FireworkShape::LargeBall,
            vec![0xFFFFFF],
            vec![],
            false,
            false,
        )]);
        let meta = ItemMeta {
            charged: true,
            charged_projectiles: vec![ChargedProjectile::with_fireworks(
                "minecraft:firework_rocket",
                1,
                Some(fireworks.clone()),
            )],
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        let entry = nbt
            .get("ChargedProjectiles")
            .and_then(Tag::as_list)
            .and_then(|l| l.first())
            .expect("entrée");
        assert_eq!(
            entry
                .get("tag")
                .and_then(|t| t.get("Fireworks"))
                .and_then(Tag::as_compound)
                .and_then(|c| c.iter().find(|(k, _)| k == "Flight"))
                .map(|(_, v)| v),
            Some(&Tag::Byte(1))
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
    }

    /// Une flèche trempée chargée conserve ses tags `Potion`,
    /// `CustomPotionEffects` et `CustomPotionColor` dans
    /// `ChargedProjectiles[i].tag`.
    #[test]
    fn arbalete_fleche_trempee_chargee_conserve_potion() {
        let meta = ItemMeta {
            charged: true,
            charged_projectiles: vec![ChargedProjectile::with_potion(
                "minecraft:tipped_arrow",
                1,
                Some("strong_swiftness".to_string()),
                vec![PotionEffectInstance::new(24, 120, 0, false, true)],
                Some(0x112233),
            )],
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
    }

    /// Potion : `Potion`, `CustomPotionEffects` et `CustomPotionColor`
    /// (aller-retour NBT et formule de `PotionUtils.getColor`).
    #[test]
    fn potion_nbt_et_couleur() {
        let meta = ItemMeta {
            potion: Some("strong_swiftness".to_string()),
            custom_potion_effects: vec![
                PotionEffectInstance::new(19, 200, 1, false, true),
                PotionEffectInstance::new(7, 1, 0, false, false),
            ],
            custom_potion_color: Some(0x12_34_56),
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        assert_eq!(
            nbt.get("Potion").and_then(|v| v.as_str()),
            Some("minecraft:strong_swiftness")
        );
        assert_eq!(
            nbt.get("CustomPotionColor").and_then(tag_i32),
            Some(0x12_34_56)
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Sans couleur personnalisée : moyenne pondérée des effets visibles
        // (`speed` II) et des effets custom (`poison` II visible, `harming` non
        // visible ignoré).
        let meta = ItemMeta {
            potion: Some("strong_swiftness".to_string()),
            custom_potion_effects: vec![
                PotionEffectInstance::new(19, 200, 1, false, true),
                PotionEffectInstance::new(7, 1, 0, false, false),
            ],
            custom_potion_color: None,
            ..ItemMeta::default()
        };
        let expected = potion_effects_color(&[
            PotionEffectInstance::new(1, 1800, 1, false, true),
            PotionEffectInstance::new(19, 200, 1, false, true),
        ]);
        assert_eq!(meta.potion_color(), expected);
        // Potion vide / inconnue : couleur `EMPTY_COLOR`.
        let empty = ItemMeta {

            potion: None,
            ..ItemMeta::default()
        };
        assert_eq!(empty.potion_color(), EMPTY_POTION_COLOR);
        // Eau : potion connue sans effet -> couleur « aucun effet ».
        let water = ItemMeta {
            potion: Some("water".to_string()),
            ..ItemMeta::default()
        };
        assert_eq!(water.potion_color(), NO_EFFECT_POTION_COLOR);

        // Effet instantané inversé mort-vivant : soin -> dégâts.
        assert_eq!(instant_effect_values("instant_health", 0, 1.0, true), (6.0, 0.0));
        assert_eq!(
            instant_effect_values("instant_damage", 1, 1.0, true),
            (0.0, 8.0)
        );
        assert_eq!(
            instant_effect_values("instant_damage", 0, 0.5, false),
            (3.0, 0.0)
        );
    }

    /// Livres écrits / modifiables : `pages`, `title` et `author` NBT
    /// 1.20.1 (liste de chaînes, chaînes de premier niveau), écriture,
    /// relecture, retrait quand vides et préservation des champs inconnus.
    #[test]
    fn livre_pages_titre_auteur_nbt_aller_retour() {
        let meta = ItemMeta {
            book_pages: vec![
                "{\"text\":\"Page une\",\"color\":\"red\"}".to_string(),
                "{\"text\":\"Page deux\"}".to_string(),
            ],
            book_title: Some("Mon carnet".to_string()),
            book_author: Some("Steve".to_string()),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        assert_eq!(
            nbt.get("pages").and_then(Tag::as_list).map(|l| l.len()),
            Some(2)
        );
        assert_eq!(
            nbt.get("title").and_then(Tag::as_str),
            Some("Mon carnet")
        );
        assert_eq!(nbt.get("author").and_then(Tag::as_str), Some("Steve"));
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
        assert_eq!(meta.nbt_tag_count(), 3);

        // Écriture dans un compound existant : les champs inconnus restent.
        let mut base = Tag::Compound(Vec::new());
        base.set("Lore", Tag::String("gardé".into()));
        let merged = meta.to_nbt_preserving(&base);
        assert_eq!(merged.get("Lore").and_then(Tag::as_str), Some("gardé"));

        // Champs effacés : les trois clés disparaissent du compound.
        let cleared = ItemMeta::default();
        let mut tag = nbt.clone();
        cleared.write_to_nbt(&mut tag);
        assert!(tag.get("pages").is_none());
        assert!(tag.get("title").is_none());
        assert!(tag.get("author").is_none());
        assert_eq!(ItemMeta::from_nbt(&tag), cleared);

        // Lecture d'un NBT Java minimal (pages seules, livre modifiable).
        let mut writable = Tag::Compound(Vec::new());
        writable.set(
            "pages",
            Tag::List {
                elem_type: 8,
                items: vec![Tag::String("bonjour".into())],
            },
        );
        let read = ItemMeta::from_nbt(&writable);
        assert_eq!(read.book_pages, vec!["bonjour".to_string()]);
        assert_eq!(read.book_title, None);
        assert_eq!(read.book_author, None);
        assert!(!read.is_empty());
    }

    /// Ragoût suspect : `Effects` (`EffectId`, `EffectDuration`), durée par
    /// défaut 160 si absente, effets inconnus ignorés.
    #[test]
    fn ragoût_suspect_effects_nbt_aller_retour() {
        let meta = ItemMeta {
            stew_effects: vec![
                StewEffect {
                    effect_id: 16,
                    duration: 100,
                },
                StewEffect {
                    effect_id: 23,
                    duration: 7,
                },
            ],
            ..ItemMeta::default()
        };
        let nbt = meta.to_nbt();
        let effects = nbt
            .get("Effects")
            .and_then(Tag::as_list)
            .expect("liste Effects");
        assert_eq!(effects.len(), 2);
        assert_eq!(effects[0].get("EffectId").and_then(tag_i32), Some(16));
        assert_eq!(
            effects[0].get("EffectDuration").and_then(tag_i32),
            Some(100)
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);
        assert!(!meta.is_empty());

        // Durée absente → 160 ; effet inconnu (999) ignoré.
        let mut entry = Tag::Compound(Vec::new());
        entry.set("EffectId", Tag::Int(19));
        let mut unknown = Tag::Compound(Vec::new());
        unknown.set("EffectId", Tag::Int(999));
        let mut tag = Tag::Compound(Vec::new());
        tag.set(
            "Effects",
            Tag::List {
                elem_type: 10,
                items: vec![entry, unknown],
            },
        );
        let parsed = ItemMeta::from_nbt(&tag);
        assert_eq!(
            parsed.stew_effects,
            vec![StewEffect {
                effect_id: 19,
                duration: 160,
            }]
        );
    }

    /// Crâne : `SkullOwner` (compound GameProfile) et
    /// `BlockEntityTag.note_block_sound` survivent au NBT d'item ; les autres
    /// sous-champs de `BlockEntityTag` restent intacts.
    #[test]
    fn skull_owner_et_note_block_sound_nbt() {
        let owner = Tag::Compound(vec![
            ("Name".to_string(), Tag::String("Steve".to_string())),
            ("Id".to_string(), Tag::IntArray(vec![1, 2, 3, 4])),
        ]);
        let meta = ItemMeta {
            skull_owner_nbt: Some(tag_to_hex(&owner)),
            note_block_sound: Some("minecraft:entity.piglin.ambient".to_string()),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        assert_eq!(nbt.get("SkullOwner"), Some(&owner));
        assert_eq!(
            nbt.get("BlockEntityTag")
                .and_then(|b| b.get("note_block_sound"))
                .and_then(Tag::as_str),
            Some("minecraft:entity.piglin.ambient")
        );
        assert_eq!(ItemMeta::from_nbt(&nbt), meta);

        // Lecture d'un compound Java : `BlockEntityTag` d'un autre type ne
        // perd ni son `id` ni ses champs inconnus à la réécriture.
        let mut java = Tag::Compound(Vec::new());
        java.set("SkullOwner", owner.clone());
        let mut bet = Tag::Compound(Vec::new());
        bet.set("id", Tag::String("minecraft:player_head".into()));
        bet.set("note_block_sound", Tag::String("minecraft:block.note_block.harp".into()));
        bet.set("unknown", Tag::Int(7));
        java.set("BlockEntityTag", bet);
        let read = ItemMeta::from_nbt(&java);
        assert_eq!(read.skull_owner_nbt.as_deref(), meta.skull_owner_nbt.as_deref());
        assert_eq!(
            read.note_block_sound.as_deref(),
            Some("minecraft:block.note_block.harp")
        );
        let preserved = read.to_nbt_preserving(&java);
        assert_eq!(
            preserved
                .get("BlockEntityTag")
                .and_then(|b| b.get("unknown"))
                .and_then(Tag::as_i32),
            Some(7)
        );

        // Effacement : les deux clés disparaissent sans toucher au reste.
        let mut cleared_tag = preserved.clone();
        ItemMeta::default().write_to_nbt(&mut cleared_tag);
        assert!(cleared_tag.get("SkullOwner").is_none());
        assert!(cleared_tag
            .get("BlockEntityTag")
            .and_then(|b| b.get("note_block_sound"))
            .is_none());
        assert_eq!(
            cleared_tag
                .get("BlockEntityTag")
                .and_then(|b| b.get("id"))
                .and_then(Tag::as_str),
            Some("minecraft:player_head")
        );
    }

    /// Seau de mob : `Health`/`Age`/`Variant`/`BucketVariantTag`/
    /// `HuntingCooldown` relus et réécrits à la racine de la pile.
    #[test]
    fn filet_seau_de_mob_bucket_tag_roundtrip() {
        let meta = ItemMeta {
            bucket_tag: Some(BucketTag {
                health: Some(2.5),
                age: Some(-1200),
                variant: Some(3),
                bucket_variant_tag: Some(0x0810_0201),
                hunting_cooldown: Some(400),
                no_ai: Some(true),
                silent: Some(true),
                no_gravity: Some(true),
                glowing: Some(true),
                invulnerable: Some(true),
            }),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let tag = meta.to_nbt();
        assert_eq!(tag.get("Health"), Some(&Tag::Float(2.5)));
        assert_eq!(tag.get("Age"), Some(&Tag::Int(-1200)));
        assert_eq!(tag.get("Variant"), Some(&Tag::Int(3)));
        assert_eq!(tag.get("BucketVariantTag"), Some(&Tag::Int(0x0810_0201)));
        assert_eq!(tag.get("HuntingCooldown"), Some(&Tag::Long(400)));
        assert_eq!(tag.get("NoAI"), Some(&Tag::Byte(1)));
        assert_eq!(tag.get("Silent"), Some(&Tag::Byte(1)));
        assert_eq!(tag.get("NoGravity"), Some(&Tag::Byte(1)));
        assert_eq!(tag.get("Glowing"), Some(&Tag::Byte(1)));
        assert_eq!(tag.get("Invulnerable"), Some(&Tag::Byte(1)));
        assert_eq!(ItemMeta::from_nbt(&tag), meta);

        // Un item quelconque sans `BucketTag` ne perd pas ses clés inconnues.
        let mut custom = Tag::Compound(Vec::new());
        custom.set("Variant", Tag::Int(42));
        let none = ItemMeta::default();
        let preserved = none.to_nbt_preserving(&custom);
        assert_eq!(preserved.get("Variant"), Some(&Tag::Int(42)));
        // Lecture : `Variant` seul est interprété comme un `BucketTag`
        // (comportement tolérant, comme les autres champs connus).
        assert_eq!(
            ItemMeta::from_nbt(&custom).bucket_tag,
            Some(BucketTag {
                variant: Some(42),
                ..BucketTag::default()
            })
        );
    }

    /// Livre écrit : `generation` et `resolved` NBT (aller-retour, absence si
    /// valeurs par défaut).
    #[test]
    fn livre_generation_et_resolved_nbt() {
        let mut meta = ItemMeta {
            book_pages: vec![r#"{"text":"page"}"#.to_string()],
            book_title: Some("Titre".to_string()),
            book_author: Some("Alice".to_string()),
            book_generation: 2,
            book_resolved: true,
            ..ItemMeta::default()
        };
        let tag = meta.to_nbt();
        assert_eq!(tag.get("generation"), Some(&Tag::Int(2)));
        assert_eq!(tag.get("resolved"), Some(&Tag::Byte(1)));
        assert_eq!(ItemMeta::from_nbt(&tag), meta);

        meta.book_generation = 0;
        meta.book_resolved = false;
        let tag = meta.to_nbt();
        assert!(tag.get("generation").is_none());
        assert!(tag.get("resolved").is_none());
        assert_eq!(ItemMeta::from_nbt(&tag), meta);
    }

    /// Corne de chèvre : `instrument` (chaîne NBT de premier niveau) relu et
    /// réécrit à l'identique, sans toucher aux champs inconnus.
    #[test]
    fn corne_instrument_nbt_aller_retour() {
        let meta = ItemMeta {
            instrument: Some("minecraft:call_goat_horn".to_string()),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let tag = meta.to_nbt();
        assert_eq!(
            tag.get("instrument"),
            Some(&Tag::String("minecraft:call_goat_horn".to_string()))
        );
        assert_eq!(ItemMeta::from_nbt(&tag), meta);
        assert_eq!(meta.nbt_tag_count(), 1);

        // Corne sans tag : `instrument` absent.
        assert!(ItemMeta::default().to_nbt().get("instrument").is_none());
        assert!(ItemMeta::default().is_empty());
        // Valeur non-chaîne : ignorée.
        let mut wrong = Tag::Compound(Vec::new());
        wrong.set("instrument", Tag::Int(7));
        assert_eq!(ItemMeta::from_nbt(&wrong).instrument, None);
        // Effacer retire la clé, préserve le reste.
        let mut base = Tag::Compound(Vec::new());
        base.set("instrument", Tag::String("minecraft:sing_goat_horn".into()));
        base.set("Inconnu", Tag::Int(42));
        let cleared = ItemMeta::default().to_nbt_preserving(&base);
        assert!(cleared.get("instrument").is_none());
        assert_eq!(cleared.get("Inconnu"), Some(&Tag::Int(42)));
    }

    /// Boussole magnétisée : `CompassItem.addLodestoneTags` écrit
    /// `LodestonePos` (coordonnées Java, y − 64), `LodestoneDimension` et
    /// `LodestoneTracked` ; la relecture remet `y` en coordonnées moteur.
    #[test]
    fn boussole_magnetisee_lodestone_nbt_aller_retour() {
        let mut meta = ItemMeta::default();
        assert!(meta.is_empty());
        assert!(!meta.is_lodestone_compass());
        meta.set_lodestone([4, 100, -7], "minecraft:overworld");
        assert!(meta.is_lodestone_compass());
        assert_eq!(meta.nbt_tag_count(), 3);
        let tag = meta.to_nbt();
        let pos = tag
            .get("LodestonePos")
            .and_then(|p| p.as_compound())
            .expect("LodestonePos");
        let get = |k: &str| {
            pos.iter()
                .find(|(n, _)| n == k)
                .and_then(|(_, v)| v.as_i32())
        };
        assert_eq!((get("X"), get("Y"), get("Z")), (Some(4), Some(36), Some(-7)));
        assert_eq!(
            tag.get("LodestoneDimension"),
            Some(&Tag::String("minecraft:overworld".into()))
        );
        assert_eq!(tag.get("LodestoneTracked"), Some(&Tag::Byte(1)));
        assert_eq!(ItemMeta::from_nbt(&tag), meta);

        // Effacer `LodestonePos` retire la clé sans toucher aux deux autres,
        // et `is_lodestone_compass` reste vrai (comme `CompassItem`).
        let mut cleared_meta = meta.clone();
        cleared_meta.lodestone_pos = None;
        assert!(cleared_meta.is_lodestone_compass());
        let cleared = cleared_meta.to_nbt_preserving(&tag);
        assert!(cleared.get("LodestonePos").is_none());
        assert!(cleared.get("LodestoneDimension").is_some());
        assert!(cleared.get("LodestoneTracked").is_some());

        // `LodestoneTracked = false` relu comme `Some(false)`.
        let mut untracked = meta.clone();
        untracked.lodestone_tracked = Some(false);
        let tag = untracked.to_nbt();
        assert_eq!(tag.get("LodestoneTracked"), Some(&Tag::Byte(0)));
        assert_eq!(ItemMeta::from_nbt(&tag).lodestone_tracked, Some(false));
    }
    #[test]
    fn entity_tag_brut_roundtrip_et_pose() {
        // `EntityTag` d'un œuf de spawn : tout le compound est conservé.
        let mut entity = Tag::Compound(Vec::new());
        entity.set("id", Tag::String("minecraft:pig".to_string()));
        entity.set("CustomName", Tag::String("{\"text\":\"Babe\"}".to_string()));
        entity.set("NoAI", Tag::Byte(1));
        let mut meta = ItemMeta::default();
        assert!(meta.is_empty());
        meta.set_entity_tag(&entity);
        assert!(!meta.is_empty());
        assert_eq!(meta.entity_tag().and_then(|t| t.get("id").and_then(Tag::as_str).map(str::to_string)).as_deref(), Some("minecraft:pig"));
        let tag = meta.to_nbt();
        let back = ItemMeta::from_nbt(&tag);
        assert_eq!(back, meta);
        assert_eq!(
            back.entity_tag().and_then(|t| t.get("NoAI").and_then(Tag::as_i8)),
            Some(1)
        );
        // Un `EntityTag` limité au `variant` d'un tableau reste porté par
        // `painting_variant` (pas de compound brut dupliqué).
        let painting = ItemMeta {
            painting_variant: Some("kebab".to_string()),
            ..Default::default()
        };
        let back_painting = ItemMeta::from_nbt(&painting.to_nbt());
        assert_eq!(back_painting, painting);
        assert!(back_painting.entity_tag_nbt.is_none());
    }

    #[test]
    fn variantes_peinture_et_lumiere_nbt_et_preservation() {
        let meta = ItemMeta {
            painting_variant: Some("donkey_kong".to_string()),
            block_state_level: Some(7),
            ..Default::default()
        };
        let tag = meta.to_nbt();
        assert_eq!(
            tag.get("EntityTag")
                .and_then(|entity| entity.get("variant"))
                .and_then(Tag::as_str),
            Some("minecraft:donkey_kong")
        );
        assert_eq!(
            tag.get("BlockStateTag")
                .and_then(|state| state.get("level"))
                .and_then(Tag::as_str),
            Some("7")
        );
        let back = ItemMeta::from_nbt(&tag);
        assert_eq!(back.painting_variant.as_deref(), Some("donkey_kong"));
        assert_eq!(back.block_state_level, Some(7));
        assert_eq!(back, meta);

        // Les sous-champs inconnus d'EntityTag sont préservés.
        let mut base = Tag::Compound(Vec::new());
        let mut entity = Tag::Compound(Vec::new());
        entity.set("facing", Tag::Byte(2));
        base.set("EntityTag", entity);
        let merged = meta.to_nbt_preserving(&base);
        assert_eq!(
            merged
                .get("EntityTag")
                .and_then(|entity| entity.get("facing"))
                .and_then(Tag::as_i8),
            Some(2)
        );
        assert_eq!(
            merged
                .get("EntityTag")
                .and_then(|entity| entity.get("variant"))
                .and_then(Tag::as_str),
            Some("minecraft:donkey_kong")
        );

        // Le niveau 15 par défaut n'écrit pas de tag et ne rend pas la pile
        // « non vide ».
        let level15 = ItemMeta {
            block_state_level: Some(15),
            ..Default::default()
        };
        assert!(level15.is_empty());
        assert!(level15.to_nbt().get("BlockStateTag").is_none());
        let parsed15 = ItemMeta::from_nbt(&{
            let mut t = Tag::Compound(Vec::new());
            let mut bst = Tag::Compound(Vec::new());
            bst.set("level", Tag::String("15".to_string()));
            t.set("BlockStateTag", bst);
            t
        });
        assert_eq!(parsed15.block_state_level, None);
    }

    #[test]
    fn livre_enchanté_stored_enchantments_lu_ecrit_et_preserve() {
        let mut book_tag = Tag::Compound(Vec::new());
        book_tag.set(
            "StoredEnchantments",
            Tag::List {
                elem_type: 10,
                items: vec![Tag::Compound(vec![
                    ("id".to_string(), Tag::String("minecraft:sharpness".into())),
                    ("lvl".to_string(), Tag::Short(2)),
                ])],
            },
        );
        let meta = ItemMeta::from_nbt(&book_tag);
        assert_eq!(meta.level("sharpness"), 2);
        // `write_to_nbt` conserve la clé `StoredEnchantments` d'origine.
        let kept = meta.to_nbt_preserving(&book_tag);
        assert!(kept.get("StoredEnchantments").is_some());
        assert!(kept.get("Enchantments").is_none());
        assert_eq!(
            ItemMeta::from_nbt(&kept).level("sharpness"),
            2,
            "aller-retour livre"
        );
        // `write_to_nbt_for_item` force la clé selon le type d'item.
        let as_item = meta.to_nbt_for_item("diamond_sword");
        assert!(as_item.get("Enchantments").is_some());
        assert!(as_item.get("StoredEnchantments").is_none());
        let as_book = meta.to_nbt_for_item("enchanted_book");
        assert!(as_book.get("StoredEnchantments").is_some());
        assert!(as_book.get("Enchantments").is_none());
        // Vider les enchantements retire les deux clés.
        let mut empty = meta.clone();
        empty.enchantments.clear();
        let cleared = empty.to_nbt_preserving(&book_tag);
        assert!(cleared.get("StoredEnchantments").is_none());
        assert!(cleared.get("Enchantments").is_none());
    }

    #[test]
    fn debug_property_baguette_ecrite_lue_et_preservee() {
        let mut meta = ItemMeta::new();
        meta.set_debug_property("oak_stairs", "facing");
        // Même clé (avec ou sans namespace) : mise à jour sans doublon.
        meta.set_debug_property("minecraft:oak_stairs", "half");
        assert_eq!(meta.debug_property("oak_stairs"), Some("half"));
        assert_eq!(meta.debug_property("minecraft:oak_stairs"), Some("half"));
        assert_eq!(meta.debug_properties.len(), 1);
        meta.set_debug_property("minecraft:rail", "shape");

        let tag = meta.to_nbt();
        let debug = tag
            .get("DebugProperty")
            .and_then(Tag::as_compound)
            .expect("DebugProperty compound");
        assert_eq!(
            debug
                .iter()
                .find(|(k, _)| k == "minecraft:oak_stairs")
                .and_then(|(_, v)| v.as_str()),
            Some("half")
        );
        assert_eq!(
            debug
                .iter()
                .find(|(k, _)| k == "minecraft:rail")
                .and_then(|(_, v)| v.as_str()),
            Some("shape")
        );
        let back = ItemMeta::from_nbt(&tag);
        assert_eq!(back, meta);

        meta.debug_properties.clear();
        assert!(meta.is_empty());
        let cleared = meta.to_nbt_preserving(&tag);
        assert!(cleared.get("DebugProperty").is_none());
    }
    #[test]
    fn livre_de_bureau_block_entity_tag_aller_retour() {
        let book_meta = ItemMeta {
            book_pages: vec!["{\"text\":\"Bonjour\"}".to_string()],
            book_title: Some("Journal".to_string()),
            book_author: Some("Alex".to_string()),
            book_resolved: true,
            ..ItemMeta::default()
        };
        let meta = ItemMeta {
            block_entity_book: Some(BlockEntityItem {
                slot: 0,
                id: "minecraft:written_book".to_string(),
                count: 1,
                damage: 0,
                meta: Some(Box::new(book_meta)),
                raw_tag: None,
            }),
            ..ItemMeta::default()
        };
        assert!(!meta.is_empty());
        let nbt = meta.to_nbt();
        let book = nbt
            .get("BlockEntityTag")
            .and_then(Tag::as_compound)
            .and_then(|bet| bet.iter().find(|(k, _)| k == "Book").map(|(_, v)| v))
            .and_then(Tag::as_compound)
            .expect("BlockEntityTag.Book");
        assert_eq!(
            book.iter().find(|(k, _)| k == "id").and_then(|(_, v)| v.as_str()),
            Some("minecraft:written_book")
        );
        let back = ItemMeta::from_nbt(&nbt);
        let parsed = back.block_entity_book.as_ref().unwrap();
        assert_eq!(parsed.id, "minecraft:written_book");
        assert_eq!(parsed.count, 1);
        assert_eq!(parsed.meta.as_ref().unwrap().book_pages, vec!["{\"text\":\"Bonjour\"}"]);
        assert_eq!(
            parsed.meta.as_ref().unwrap().book_title.as_deref(),
            Some("Journal")
        );
        assert_eq!(parsed.meta.as_ref().unwrap().book_author.as_deref(), Some("Alex"));
        assert!(parsed.meta.as_ref().unwrap().book_resolved);
        // Un livre retiré efface la clé Book.
        let cleared = ItemMeta::default().to_nbt_preserving(&nbt);
        assert!(cleared
            .get("BlockEntityTag")
            .and_then(Tag::as_compound)
            .is_none_or(|bet| bet.iter().all(|(k, _)| k != "Book")));
    }


    /// Lore (`display.Lore`) : lecture des composants JSON, écriture en
    /// liste de chaînes JSON, fusion en enclume et comptage de métadonnées.
    #[test]
    fn lore_nbt_aller_retour_et_fusion() {
        let mut nbt = Tag::Compound(Vec::new());
        let mut display = Tag::Compound(Vec::new());
        display.set(
            "Lore",
            Tag::List {
                elem_type: 8,
                items: vec![
                    Tag::String("{\"text\":\"Ligne une\"}".to_string()),
                    Tag::String("\"Ligne deux\"".to_string()),
                ],
            },
        );
        nbt.set("display", display);
        let meta = ItemMeta::from_nbt(&nbt);
        assert_eq!(meta.lore, vec!["Ligne une".to_string(), "Ligne deux".to_string()]);
        assert!(!meta.is_empty());

        let written = meta.to_nbt();
        let lore = written
            .get("display")
            .and_then(|d| d.get("Lore"))
            .and_then(|l| match l {
                Tag::List { items, .. } => Some(items),
                _ => None,
            })
            .expect("Lore écrit");
        assert_eq!(lore.len(), 2);
        assert!(lore[0].as_str().is_some_and(|s| s.contains("Ligne une")));
        let round = ItemMeta::from_nbt(&written);
        assert_eq!(round, meta);

        // Fusion « enclume » : le lore de l'apport remplace s'il est non vide.
        let base = ItemMeta {
            lore: vec!["ancien".to_string()],
            ..ItemMeta::default()
        };
        let other = ItemMeta {
            lore: vec!["nouveau".to_string()],
            ..ItemMeta::default()
        };
        assert_eq!(base.combine(&other).lore, vec!["nouveau".to_string()]);
        assert_eq!(base.combine(&ItemMeta::default()).lore, vec!["ancien".to_string()]);
    }
}
