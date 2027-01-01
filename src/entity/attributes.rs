// entity/attributes.rs — Attributs d'entité et modificateurs
// (`net.minecraft.world.entity.ai.attributes`, Minecraft 1.20.1).
//
// Portage fidèle de :
//   · `Attributes.java` : les 13 attributs du registre 1.20.1 (`generic.*`,
//     `zombie.spawn_reinforcements`, `horse.jump_strength`), bornes et
//     valeurs par défaut (`RangedAttribute`), clés de traduction ;
//   · `AttributeModifier.java` : UUID, nom, montant, opération
//     (`ADDITION` 0, `MULTIPLY_BASE` 1, `MULTIPLY_TOTAL` 2) ;
//   · `AttributeInstance.java` : base, modificateurs permanents et
//     transitoires confondus dans la même liste (le moteur n'a pas de
//     synchronisation réseau), calcul exact
//     `((base + Σ addition) × (1 + Σ multiply_base)) × Π(1 + multiply_total)`
//     puis `sanitizeValue` (bornage `[min, max]`), sérialisation NBT
//     (`Name`, `Base`, `Modifiers: [{Name, Amount, Operation, UUID}]`) ;
//   · `AttributeMap.java` : instances créées à la demande à partir du
//     fournisseur par défaut de l'espèce (`AttributeSupplier`), chargement
//     NBT filtré sur les attributs possédés, sauvegarde des seules instances
//     créées (modifiées/lues depuis le NBT) ; `removePermanentModifier` ne
//     retire que les modificateurs permanents (tous le sont ici).
//
// Écarts documentés :
//   · les modificateurs transitoires d'équipement/effets ne passent pas par
//     cette carte : le moteur applique déjà armure, Force/Faiblesse,
//     Vitesse/Lenteur et Health Boost par ses chemins dédiés (les valeurs
//     effectives exposées par `/attribute get` les incluent) ;
//   · les tirages de bonus à l'apparition (`Zombie.finalizeSpawn` :
//     résistance au recul aléatoire, bonus de portée/santé du chef) et les
//     modificateurs dynamiques d'espèce (armure de cheval, Slime/Taille,
//     lapin tueur) ne sont pas matérialisés dans cette carte : leurs valeurs
//     de base par défaut sont recalculées par `Mob` ; le Shulker couvert
//     porte, lui, le modificateur permanent `Covered armor bonus` (+20) dans
//     la carte et `Mob::armor_defense` additionne attribut `ARMOR` et pièces ;
//   · la mise à jour de la base par défaut lorsqu'un état d'espèce change
//     après une modification explicite par `/attribute` (ex. loup apprivoisé,
//     Slime redimensionné) ne réécrit pas une instance déjà créée : écart
//     documenté, sans invention ;
//   · côté joueur, `ATTACK_DAMAGE` et `ATTACK_SPEED` sont consommés (mêlée,
//     véhicules, recharge/HUD : `App::player_attack_damage` /
//     `player_attack_speed`), `MAX_HEALTH`/`MOVEMENT_SPEED`/`ARMOR`/
//     `ARMOR_TOUGHNESS` via les chemins existants ; `LUCK` est lu par
//     `App::player_luck()` (base + `/attribute` + effets Luck/Unluck) et
//     consommé par la pêche, les conteneurs à butin, le brossage et le butin
//     d'avancement (`LootContext::with_luck`).

use std::collections::BTreeMap;

use mc_anvil::nbt::Tag;

use crate::entity::registry::MobKind;
use crate::entity::registry::MobCategory;

/// Attribut du registre 1.20.1 (`Attributes.java`, ordre de déclaration).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Attribute {
    MaxHealth,
    FollowRange,
    KnockbackResistance,
    MovementSpeed,
    FlyingSpeed,
    AttackDamage,
    AttackKnockback,
    AttackSpeed,
    Armor,
    ArmorToughness,
    Luck,
    SpawnReinforcements,
    JumpStrength,
}

impl Attribute {
    /// Les 13 attributs, dans l'ordre de `Attributes.java`.
    pub const ALL: [Attribute; 13] = [
        Attribute::MaxHealth,
        Attribute::FollowRange,
        Attribute::KnockbackResistance,
        Attribute::MovementSpeed,
        Attribute::FlyingSpeed,
        Attribute::AttackDamage,
        Attribute::AttackKnockback,
        Attribute::AttackSpeed,
        Attribute::Armor,
        Attribute::ArmorToughness,
        Attribute::Luck,
        Attribute::SpawnReinforcements,
        Attribute::JumpStrength,
    ];

    /// Identifiant de registre complet (`minecraft:generic.max_health`).
    pub fn id(self) -> &'static str {
        match self {
            Attribute::MaxHealth => "minecraft:generic.max_health",
            Attribute::FollowRange => "minecraft:generic.follow_range",
            Attribute::KnockbackResistance => "minecraft:generic.knockback_resistance",
            Attribute::MovementSpeed => "minecraft:generic.movement_speed",
            Attribute::FlyingSpeed => "minecraft:generic.flying_speed",
            Attribute::AttackDamage => "minecraft:generic.attack_damage",
            Attribute::AttackKnockback => "minecraft:generic.attack_knockback",
            Attribute::AttackSpeed => "minecraft:generic.attack_speed",
            Attribute::Armor => "minecraft:generic.armor",
            Attribute::ArmorToughness => "minecraft:generic.armor_toughness",
            Attribute::Luck => "minecraft:generic.luck",
            Attribute::SpawnReinforcements => "minecraft:zombie.spawn_reinforcements",
            Attribute::JumpStrength => "minecraft:horse.jump_strength",
        }
    }

    /// `ResourceLocation.tryParse` : identifiant complet ou court
    /// (`generic.max_health` → namespace `minecraft`).
    pub fn from_id(raw: &str) -> Option<Self> {
        let (namespace, path) = raw.split_once(':').unwrap_or(("minecraft", raw));
        if namespace != "minecraft" {
            return None;
        }
        // `zombie.spawn_reinforcements` n'est pas sous `generic.` ; on compare
        // directement le chemin aux identifiants déclarés.
        Self::ALL.into_iter().find(|a| {
            let full = a.id();
            full.strip_prefix("minecraft:").unwrap_or(full) == path
        })
    }

    /// Clé de traduction (`attribute.name.*`).
    pub fn translation_key(self) -> &'static str {
        match self {
            Attribute::MaxHealth => "attribute.name.generic.max_health",
            Attribute::FollowRange => "attribute.name.generic.follow_range",
            Attribute::KnockbackResistance => "attribute.name.generic.knockback_resistance",
            Attribute::MovementSpeed => "attribute.name.generic.movement_speed",
            Attribute::FlyingSpeed => "attribute.name.generic.flying_speed",
            Attribute::AttackDamage => "attribute.name.generic.attack_damage",
            Attribute::AttackKnockback => "attribute.name.generic.attack_knockback",
            Attribute::AttackSpeed => "attribute.name.generic.attack_speed",
            Attribute::Armor => "attribute.name.generic.armor",
            Attribute::ArmorToughness => "attribute.name.generic.armor_toughness",
            Attribute::Luck => "attribute.name.generic.luck",
            Attribute::SpawnReinforcements => "attribute.name.zombie.spawn_reinforcements",
            Attribute::JumpStrength => "attribute.name.horse.jump_strength",
        }
    }

    /// Nom affiché (`attribute.name.*` de `en_us.json`, repli en dur).
    pub fn display_name(self) -> String {
        let key = self.translation_key();
        let translated = crate::minecraft_data::lang(key);
        if translated.is_empty() {
            self.english_name().to_string()
        } else {
            translated.to_string()
        }
    }

    /// Repli anglais (`en_us.json` 1.20.1).
    pub fn english_name(self) -> &'static str {
        match self {
            Attribute::MaxHealth => "Max Health",
            Attribute::FollowRange => "Mob Follow Range",
            Attribute::KnockbackResistance => "Knockback Resistance",
            Attribute::MovementSpeed => "Speed",
            Attribute::FlyingSpeed => "Flying Speed",
            Attribute::AttackDamage => "Attack Damage",
            Attribute::AttackKnockback => "Attack Knockback",
            Attribute::AttackSpeed => "Attack Speed",
            Attribute::Armor => "Armor",
            Attribute::ArmorToughness => "Armor Toughness",
            Attribute::Luck => "Luck",
            Attribute::SpawnReinforcements => "Zombie Reinforcements",
            Attribute::JumpStrength => "Horse Jump Strength",
        }
    }

    /// `RangedAttribute` 1.20.1 : `(défaut, min, max)`.
    pub fn default_min_max(self) -> (f64, f64, f64) {
        match self {
            Attribute::MaxHealth => (20.0, 1.0, 1024.0),
            Attribute::FollowRange => (32.0, 0.0, 2048.0),
            Attribute::KnockbackResistance => (0.0, 0.0, 1.0),
            Attribute::MovementSpeed => (0.7, 0.0, 1024.0),
            Attribute::FlyingSpeed => (0.4, 0.0, 1024.0),
            Attribute::AttackDamage => (2.0, 0.0, 2048.0),
            Attribute::AttackKnockback => (0.0, 0.0, 5.0),
            Attribute::AttackSpeed => (4.0, 0.0, 1024.0),
            Attribute::Armor => (0.0, 0.0, 30.0),
            Attribute::ArmorToughness => (0.0, 0.0, 20.0),
            Attribute::Luck => (0.0, -1024.0, 1024.0),
            Attribute::SpawnReinforcements => (0.0, 0.0, 1.0),
            Attribute::JumpStrength => (0.7, 0.0, 2.0),
        }
    }

    pub fn default_value(self) -> f64 {
        self.default_min_max().0
    }

    pub fn min_value(self) -> f64 {
        self.default_min_max().1
    }

    pub fn max_value(self) -> f64 {
        self.default_min_max().2
    }

    /// `RangedAttribute.sanitizeValue` : `Mth.clamp(value, min, max)` sans
    /// panique sur NaN (comparaisons Java : NaN reste NaN).
    pub fn sanitize(self, value: f64) -> f64 {
        let (_, min, max) = self.default_min_max();
        if value < min {
            min
        } else if value > max {
            max
        } else {
            value
        }
    }

    /// L'attribut est-il synchronisé client (`setSyncable(true)` dans
    /// `Attributes.java`) ? Conservé pour parité de registre.
    pub fn is_syncable(self) -> bool {
        matches!(
            self,
            Attribute::MaxHealth
                | Attribute::MovementSpeed
                | Attribute::FlyingSpeed
                | Attribute::AttackSpeed
                | Attribute::Armor
                | Attribute::ArmorToughness
                | Attribute::Luck
                | Attribute::JumpStrength
        )
    }
}

/// `AttributeModifier.Operation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Addition,
    MultiplyBase,
    MultiplyTotal,
}

impl Operation {
    /// `Operation.toValue` (NBT `Operation`).
    pub fn to_value(self) -> i32 {
        match self {
            Operation::Addition => 0,
            Operation::MultiplyBase => 1,
            Operation::MultiplyTotal => 2,
        }
    }

    /// `Operation.fromValue`.
    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Operation::Addition),
            1 => Some(Operation::MultiplyBase),
            2 => Some(Operation::MultiplyTotal),
            _ => None,
        }
    }

    /// Nom de commande (`AttributeCommand` littéraux `add`/`multiply_base`/
    /// `multiply`).
    pub fn command_name(self) -> &'static str {
        match self {
            Operation::Addition => "add",
            Operation::MultiplyBase => "multiply_base",
            Operation::MultiplyTotal => "multiply",
        }
    }
}

/// `AttributeModifier` (1.20.1) : UUID, nom, montant, opération.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    pub uuid: [i32; 4],
    pub name: String,
    pub amount: f64,
    pub operation: Operation,
}

impl AttributeModifier {
    pub fn new(uuid: [i32; 4], name: impl Into<String>, amount: f64, operation: Operation) -> Self {
        Self {
            uuid,
            name: name.into(),
            amount,
            operation,
        }
    }

    /// `AttributeModifier.save` : `Name` String, `Amount` Double, `Operation`
    /// Int, `UUID` IntArray.
    pub fn to_nbt(&self) -> Tag {
        Tag::Compound(vec![
            ("Name".to_string(), Tag::String(self.name.clone())),
            ("Amount".to_string(), Tag::Double(self.amount)),
            (
                "Operation".to_string(),
                Tag::Int(self.operation.to_value()),
            ),
            ("UUID".to_string(), Tag::IntArray(self.uuid.to_vec())),
        ])
    }

    /// `AttributeModifier.load` : `None` si l'UUID, l'opération ou un champ
    /// essentiel manque (Vanilla journalise et ignore).
    pub fn from_nbt(tag: &Tag) -> Option<Self> {
        let uuid = match tag.get("UUID") {
            Some(Tag::IntArray(v)) if v.len() == 4 => [v[0], v[1], v[2], v[3]],
            Some(Tag::String(s)) => parse_uuid(s)?,
            _ => return None,
        };
        let operation = Operation::from_value(tag.get("Operation")?.as_i32()?)?;
        let name = match tag.get("Name") {
            Some(Tag::String(s)) => s.clone(),
            _ => String::new(),
        };
        let amount = match tag.get("Amount")? {
            Tag::Double(v) => *v,
            Tag::Float(v) => *v as f64,
            t => t.as_i32()? as f64,
        };
        Some(Self {
            uuid,
            name,
            amount,
            operation,
        })
    }
}

/// `AttributeInstance` : valeur de base + modificateurs.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeInstance {
    pub attribute: Attribute,
    pub base: f64,
    pub modifiers: Vec<AttributeModifier>,
    /// Modificateurs permanents (`addPermanentModifier`) ; tous les
    /// modificateurs de cette carte sont permanents (pas de synchro réseau).
    permanent: Vec<[i32; 4]>,
}

impl AttributeInstance {
    pub fn new(attribute: Attribute) -> Self {
        Self {
            attribute,
            base: attribute.default_value(),
            modifiers: Vec::new(),
            permanent: Vec::new(),
        }
    }

    pub fn with_base(attribute: Attribute, base: f64) -> Self {
        Self {
            attribute,
            base,
            modifiers: Vec::new(),
            permanent: Vec::new(),
        }
    }

    /// `AttributeInstance.setBaseValue` : la base est stockée telle quelle
    /// (le bornage `sanitizeValue` n'a lieu qu'au calcul de `getValue`).
    pub fn set_base(&mut self, value: f64) {
        self.base = value;
    }

    pub fn has_modifier(&self, uuid: [i32; 4]) -> bool {
        self.modifiers.iter().any(|m| m.uuid == uuid)
    }

    pub fn modifier(&self, uuid: [i32; 4]) -> Option<&AttributeModifier> {
        self.modifiers.iter().find(|m| m.uuid == uuid)
    }

    /// `AttributeInstance.addPermanentModifier` : panique impossible via la
    /// commande (vérification `has_modifier` avant) ; renvoie faux si
    /// l'UUID existe déjà.
    pub fn add_permanent_modifier(&mut self, modifier: AttributeModifier) -> bool {
        if self.has_modifier(modifier.uuid) {
            return false;
        }
        self.permanent.push(modifier.uuid);
        self.modifiers.push(modifier);
        true
    }

    /// `AttributeInstance.removePermanentModifier` : vrai si le
    /// modificateur existait et était permanent.
    pub fn remove_permanent_modifier(&mut self, uuid: [i32; 4]) -> bool {
        let Some(pos) = self.permanent.iter().position(|u| *u == uuid) else {
            return false;
        };
        self.permanent.remove(pos);
        self.modifiers.retain(|m| m.uuid != uuid);
        true
    }

    /// `AttributeInstance.getValue` : `calculateValue` puis `sanitizeValue`.
    pub fn value(&self) -> f64 {
        let mut d0 = self.base;
        for m in &self.modifiers {
            if m.operation == Operation::Addition {
                d0 += m.amount;
            }
        }
        let mut d1 = d0;
        for m in &self.modifiers {
            if m.operation == Operation::MultiplyBase {
                d1 += d0 * m.amount;
            }
        }
        for m in &self.modifiers {
            if m.operation == Operation::MultiplyTotal {
                d1 *= 1.0 + m.amount;
            }
        }
        self.attribute.sanitize(d1)
    }

    /// `AttributeInstance.save`.
    pub fn to_nbt(&self) -> Tag {
        let mut entries = vec![
            ("Name".to_string(), Tag::String(self.attribute.id().into())),
            ("Base".to_string(), Tag::Double(self.base)),
        ];
        if !self.permanent.is_empty() {
            let mut list = Vec::new();
            for uuid in &self.permanent {
                if let Some(m) = self.modifier(*uuid) {
                    list.push(m.to_nbt());
                }
            }
            entries.push((
                "Modifiers".to_string(),
                Tag::List {
                    elem_type: 10,
                    items: list,
                },
            ));
        }
        Tag::Compound(entries)
    }

    /// `AttributeInstance.load` : remplace la base et ajoute les modificateurs
    /// valides comme permanents (sans effacer d'éventuels modificateurs
    /// existants, comme Vanilla).
    pub fn load_nbt(&mut self, tag: &Tag) {
        if let Some(base) = tag.get("Base").and_then(|t| match t {
            Tag::Double(v) => Some(*v),
            Tag::Float(v) => Some(*v as f64),
            t => t.as_i32().map(|v| v as f64),
        }) {
            self.base = base;
        }
        if let Some(list) = tag.get("Modifiers").and_then(Tag::as_list) {
            for entry in list {
                let Some(m) = AttributeModifier::from_nbt(entry) else {
                    continue;
                };
                if self.has_modifier(m.uuid) {
                    continue;
                }
                let uuid = m.uuid;
                self.modifiers.push(m);
                self.permanent.push(uuid);
            }
        }
    }
}

/// `AttributeMap` : instances créées à la demande (les défauts d'espèce
/// restent dans `AttributeSupplier` côté Vanilla ; ici chaque appel
/// `instance_or_default` reçoit la base par défaut calculée par l'appelant).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttributeMap {
    pub instances: BTreeMap<Attribute, AttributeInstance>,
}

impl AttributeMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    pub fn has_instance(&self, attr: Attribute) -> bool {
        self.instances.contains_key(&attr)
    }

    /// Instance existante ou création avec `default_base`.
    pub fn instance_or_insert(&mut self, attr: Attribute, default_base: f64) -> &mut AttributeInstance {
        self.instances
            .entry(attr)
            .or_insert_with(|| AttributeInstance::with_base(attr, default_base))
    }

    /// `AttributeMap.getValue` / `getBaseValue` : instance créée sinon défaut.
    pub fn value_or(&self, attr: Attribute, default_base: f64) -> f64 {
        match self.instances.get(&attr) {
            Some(inst) => inst.value(),
            None => attr.sanitize(default_base),
        }
    }

    pub fn base_or(&self, attr: Attribute, default_base: f64) -> f64 {
        match self.instances.get(&attr) {
            Some(inst) => inst.base,
            None => default_base,
        }
    }

    pub fn has_modifier(&self, attr: Attribute, uuid: [i32; 4]) -> bool {
        self.instances
            .get(&attr)
            .is_some_and(|inst| inst.has_modifier(uuid))
    }

    pub fn modifier_value(&self, attr: Attribute, uuid: [i32; 4]) -> Option<f64> {
        self.instances
            .get(&attr)
            .and_then(|inst| inst.modifier(uuid))
            .map(|m| m.amount)
    }

    /// `AttributeInstance.setBaseValue` via `getInstance` (crée l'instance avec
    /// la base par défaut avant de poser la nouvelle base).
    pub fn set_base(&mut self, attr: Attribute, default_base: f64, value: f64) {
        self.instance_or_insert(attr, default_base).set_base(value);
    }

    pub fn add_permanent_modifier(
        &mut self,
        attr: Attribute,
        default_base: f64,
        modifier: AttributeModifier,
    ) -> bool {
        self.instance_or_insert(attr, default_base)
            .add_permanent_modifier(modifier)
    }

    pub fn remove_permanent_modifier(&mut self, attr: Attribute, uuid: [i32; 4]) -> bool {
        match self.instances.get_mut(&attr) {
            Some(inst) => inst.remove_permanent_modifier(uuid),
            None => false,
        }
    }

    /// `AttributeMap.save` : liste Triée (BTreeMap) de `AttributeInstance.save`.
    pub fn to_nbt(&self) -> Tag {
        Tag::List {
            elem_type: 10,
            items: self.instances.values().map(AttributeInstance::to_nbt).collect(),
        }
    }

    /// `AttributeMap.load` filtré par `allowed` (`getInstance != null`, c.-à-d.
    /// attribut fourni par l'espèce). Les attributs inconnus ou non possédés
    /// sont ignorés comme dans Vanilla.
    pub fn load_nbt_filtered<F: Fn(Attribute) -> bool>(&mut self, tag: &Tag, allowed: F) {
        let Some(list) = tag.as_list() else {
            return;
        };
        for entry in list {
            let Some(name) = entry.get("Name").and_then(Tag::as_str) else {
                continue;
            };
            let Some(attr) = Attribute::from_id(name) else {
                continue;
            };
            if !allowed(attr) {
                continue;
            }
            let inst = self.instances.entry(attr).or_insert_with(|| AttributeInstance::new(attr));
            inst.load_nbt(entry);
        }
    }
}

/// Parse un UUID texte (`UuidArgument` : `UUID.fromString`). Accepte les
/// groupes plus courts que la longueur canonique comme Java (chaque groupe
/// est lu en hexadécimal et décalé dans les 128 bits).
pub fn parse_uuid(raw: &str) -> Option<[i32; 4]> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 36 {
        return None;
    }
    if !s.chars().all(|c| c == '-' || c.is_ascii_hexdigit()) {
        return None;
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return None;
    }
    let limits = [8usize, 4, 4, 4, 12];
    let mut vals = [0u64; 5];
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() || part.len() > limits[i] {
            return None;
        }
        vals[i] = u64::from_str_radix(part, 16).ok()?;
    }
    let msb = ((vals[0] << 32) | (vals[1] << 16) | vals[2]) as u128;
    let lsb = ((vals[3] as u128) << 48) | (vals[4] as u128);
    let full: u128 = (msb << 64) | lsb;
    Some([
        (full >> 96) as i32,
        (full >> 64) as i32,
        (full >> 32) as i32,
        full as i32,
    ])
}

/// UUID formaté (`8-4-4-4-12`) depuis les 4 `i32` NBT.
pub fn format_uuid(uuid: [i32; 4]) -> String {
    let [a, b, c, d] = uuid.map(|v| v as u32);
    format!(
        "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
        b >> 16,
        b & 0xffff,
        c >> 16,
        c & 0xffff,
    )
}

/// L'attribut d'une espèce est-il fourni par défaut
/// (`DefaultAttributes.getSupplier(EntityType)` : `HasAttributes` + fournisseur
/// de la classe) ?
pub fn mob_has_default_attribute(kind: MobKind, attr: Attribute) -> bool {
    match attr {
        // `LivingEntity.createLivingAttributes` + `Mob.createMobAttributes`.
        Attribute::MaxHealth
        | Attribute::KnockbackResistance
        | Attribute::MovementSpeed
        | Attribute::Armor
        | Attribute::ArmorToughness
        | Attribute::FollowRange
        | Attribute::AttackKnockback => true,
        // `Monster.createMonsterAttributes` ou ajout explicite dans
        // `createAttributes` des espèces non-Monster.
        // `Monster.createMonsterAttributes` ; `DefaultAttributes` utilise
        // aussi ce fournisseur pour Slime, MagmaCube et Phantom.
        Attribute::AttackDamage => {
            mob_is_monster_class(kind)
                || matches!(
                    kind,
                    MobKind::Slime
                        | MobKind::MagmaCube
                        | MobKind::Phantom
                        | MobKind::Bee
                        | MobKind::Cat
                        | MobKind::Dolphin
                        | MobKind::Fox
                        | MobKind::IronGolem
                        | MobKind::Ocelot
                        | MobKind::Panda
                        | MobKind::PolarBear
                        | MobKind::Wolf
                        | MobKind::Allay
                        | MobKind::Axolotl
                        | MobKind::Frog
                        | MobKind::Goat
                )
        }
        Attribute::FlyingSpeed => matches!(
            kind,
            MobKind::Bee | MobKind::Parrot | MobKind::Allay | MobKind::Wither
        ),
        // `Zombie.createAttributes` + variantes héritées ; ZombifiedPiglin
        // reprend `Zombie.createAttributes`.
        Attribute::SpawnReinforcements => matches!(
            kind,
            MobKind::Zombie
                | MobKind::Husk
                | MobKind::Drowned
                | MobKind::ZombieVillager
                | MobKind::ZombifiedPiglin
        ),
        // `AbstractHorse.createAttributes` (`JUMP_STRENGTH`), Camel.
        Attribute::JumpStrength => is_horse_family(kind) || kind == MobKind::Camel,
        // Player-only.
        Attribute::AttackSpeed | Attribute::Luck => false,
    }
}

/// `Monster` Java (hors Slime/MagmaCube/Ghast/Shulker/Phantom/EnderDragon).
pub fn mob_is_monster_class(kind: MobKind) -> bool {
    kind.category() == MobCategory::Monster
        && !matches!(
            kind,
            MobKind::Slime
                | MobKind::MagmaCube
                | MobKind::Ghast
                | MobKind::Shulker
                | MobKind::Phantom
                | MobKind::EnderDragon
        )
}

/// Équidés/chameau dont `AbstractHorse` fournit `JUMP_STRENGTH`.
pub fn is_horse_family(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Horse
            | MobKind::Donkey
            | MobKind::Mule
            | MobKind::SkeletonHorse
            | MobKind::ZombieHorse
            | MobKind::Llama
            | MobKind::TraderLlama
    )
}

/// Base `ATTACK_DAMAGE` de `createAttributes` (hors états dynamiques bébé /
/// taille, traités par `Mob`).
pub fn mob_attack_damage_default(kind: MobKind) -> Option<f64> {
    if !mob_has_default_attribute(kind, Attribute::AttackDamage) {
        return None;
    }
    Some(match kind {
        MobKind::Blaze => 6.0,
        MobKind::ElderGuardian => 8.0,
        MobKind::Enderman => 7.0,
        MobKind::Endermite => 2.0,
        MobKind::Giant => 50.0,
        MobKind::Guardian => 6.0,
        MobKind::Pillager => 5.0,
        MobKind::Ravager => 12.0,
        MobKind::Silverfish => 1.0,
        MobKind::Vex => 4.0,
        MobKind::Vindicator => 5.0,
        MobKind::Zoglin => 6.0,
        MobKind::Zombie => 3.0,
        MobKind::Husk | MobKind::Drowned | MobKind::ZombieVillager => 3.0,
        MobKind::ZombifiedPiglin => 5.0,
        MobKind::Warden => 30.0,
        MobKind::Hoglin => 6.0,
        MobKind::Piglin => 5.0,
        MobKind::PiglinBrute => 7.0,
        // `WitherSkeleton` : setBaseValue(4.0) dans `finalizeSpawn` (l. 79).
        MobKind::WitherSkeleton => 4.0,
        // Défauts de `createAttributes` avant `setSize` (valeurs dynamiques
        // recalculées par `Mob::default_attribute_value`).
        MobKind::Slime | MobKind::MagmaCube => 2.0,
        MobKind::Phantom => 6.0,
        MobKind::Bee | MobKind::Fox | MobKind::Wolf | MobKind::Allay | MobKind::Axolotl
        | MobKind::Goat => 2.0,
        MobKind::Cat | MobKind::Dolphin | MobKind::Ocelot => 3.0,
        MobKind::IronGolem => 15.0,
        MobKind::Panda | MobKind::PolarBear => 6.0,
        MobKind::Frog => 10.0,
        // `Monster.createMonsterAttributes` : ATTACK_DAMAGE par défaut 2.0.
        _ => 2.0,
    })
}

/// `ATTACK_KNOCKBACK` par défaut (`Mob.createMobAttributes` 0.0 ; Hoglin,
/// Zoglin 1.0 ; Ravager, Warden 1.5).
pub fn mob_attack_knockback_default(kind: MobKind) -> f64 {
    match kind {
        MobKind::Hoglin | MobKind::Zoglin => 1.0,
        MobKind::Ravager | MobKind::Warden => 1.5,
        _ => 0.0,
    }
}

/// `KNOCKBACK_RESISTANCE` par défaut (0.0 ; IronGolem 1.0, Hoglin/Zoglin 0.6,
/// Ravager 0.75, Warden 1.0).
pub fn mob_knockback_resistance_default(kind: MobKind) -> f64 {
    match kind {
        MobKind::IronGolem | MobKind::Warden => 1.0,
        MobKind::Hoglin | MobKind::Zoglin => 0.6,
        MobKind::Ravager => 0.75,
        _ => 0.0,
    }
}

/// `ARMOR` de base Défaut (0.0 ; Zombie et variantes 2.0, Wither 4.0 ;
/// MagmaCube 3 × taille et lapin tueur 8.0 sont calculés par `Mob`).
pub fn mob_armor_default(kind: MobKind) -> f64 {
    match kind {
        MobKind::Zombie
        | MobKind::Husk
        | MobKind::Drowned
        | MobKind::ZombieVillager
        | MobKind::ZombifiedPiglin => 2.0,
        MobKind::Wither => 4.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn registre_ids_bornes_et_noms() {
        assert_eq!(Attribute::ALL.len(), 13);
        for attr in Attribute::ALL {
            assert_eq!(Attribute::from_id(attr.id()), Some(attr));
            let short = attr.id().strip_prefix("minecraft:").unwrap();
            assert_eq!(Attribute::from_id(short), Some(attr));
            let (default, min, max) = attr.default_min_max();
            assert!(min <= default && default <= max);
            assert!(!attr.display_name().is_empty());
        }
        assert_eq!(Attribute::from_id("generic.max_health_extra"), None);
        assert_eq!(Attribute::from_id("example:generic.max_health"), None);
        assert_eq!(Attribute::MaxHealth.english_name(), "Max Health");
        assert_eq!(Attribute::JumpStrength.id(), "minecraft:horse.jump_strength");
    }

    #[test]
    fn calcul_des_modificateurs_fidele_a_attribute_instance() {
        let mut inst = AttributeInstance::with_base(Attribute::MovementSpeed, 0.1);
        // ADDITION, MULTIPLY_BASE (sur base+addition), MULTIPLY_TOTAL.
        let u1 = [1, 0, 0, 0];
        let u2 = [2, 0, 0, 0];
        let u3 = [3, 0, 0, 0];
        assert!(inst.add_permanent_modifier(AttributeModifier::new(
            u1,
            "add",
            0.05,
            Operation::Addition
        )));
        assert!(!inst.add_permanent_modifier(AttributeModifier::new(
            u1,
            "dup",
            1.0,
            Operation::Addition
        )));
        assert!(inst.add_permanent_modifier(AttributeModifier::new(
            u2,
            "mult_base",
            0.5,
            Operation::MultiplyBase
        )));
        assert!(inst.add_permanent_modifier(AttributeModifier::new(
            u3,
            "mult_total",
            0.2,
            Operation::MultiplyTotal
        )));
        // ((0.1 + 0.05) * 1.5) * 1.2 = 0.27
        approx(inst.value(), 0.27);
        assert!(inst.remove_permanent_modifier(u2));
        approx(inst.value(), 0.18);
        assert!(!inst.remove_permanent_modifier(u2));
    }

    #[test]
    fn base_bornee_au_calcul_uniquement() {
        let mut inst = AttributeInstance::with_base(Attribute::Armor, 0.0);
        inst.set_base(100.0);
        assert_eq!(inst.base, 100.0);
        assert_eq!(inst.value(), 30.0);
        inst.set_base(-5.0);
        assert_eq!(inst.value(), 0.0);
    }

    #[test]
    fn nbt_aller_retour_instance_et_filtrage() {
        let mut map = AttributeMap::new();
        map.set_base(Attribute::MaxHealth, 20.0, 40.0);
        let uuid = parse_uuid("dd12be42-52a9-4a91-a8a1-11c01849e498").unwrap();
        assert!(map.add_permanent_modifier(
            Attribute::MaxHealth,
            20.0,
            AttributeModifier::new(uuid, "bonus", 0.5, Operation::MultiplyTotal)
        ));
        let tag = map.to_nbt();
        let mut back = AttributeMap::new();
        back.load_nbt_filtered(&tag, |a| a == Attribute::MaxHealth || a == Attribute::Luck);
        // Luck n'était pas dans le NBT ; seule MaxHealth est restaurée.
        assert!(back.has_instance(Attribute::MaxHealth));
        assert!(!back.has_instance(Attribute::Luck));
        assert_eq!(back.base_or(Attribute::MaxHealth, 20.0), 40.0);
        approx(back.value_or(Attribute::MaxHealth, 20.0), 60.0);
        assert!(back.has_modifier(Attribute::MaxHealth, uuid));
        approx(
            back.modifier_value(Attribute::MaxHealth, uuid).unwrap(),
            0.5,
        );

        // Attribut non autorisé (espèce sans Luck) ignoré.
        let mut restricted = AttributeMap::new();
        restricted.load_nbt_filtered(&tag, |_| false);
        assert!(restricted.is_empty());
    }

    #[test]
    fn uuid_parse_et_format() {
        let uuid = parse_uuid("dd12be42-52a9-4a91-a8a1-11c01849e498").unwrap();
        assert_eq!(
            format_uuid(uuid),
            "dd12be42-52a9-4a91-a8a1-11c01849e498"
        );
        assert_eq!(parse_uuid("pas-un-uuid"), None);
        assert_eq!(parse_uuid("dd12be42-52a9-4a91-a8a1"), None);
        // Groupes plus courts acceptés comme Java.
        assert!(parse_uuid("1-2-3-4-5").is_some());
    }

    #[test]
    fn attributs_par_espece_selon_attributes_java() {
        assert!(mob_has_default_attribute(MobKind::Zombie, Attribute::SpawnReinforcements));
        assert!(!mob_has_default_attribute(MobKind::Cow, Attribute::SpawnReinforcements));
        assert!(mob_has_default_attribute(MobKind::Bee, Attribute::FlyingSpeed));
        assert!(!mob_has_default_attribute(MobKind::Bat, Attribute::FlyingSpeed));
        assert!(mob_has_default_attribute(MobKind::Horse, Attribute::JumpStrength));
        assert!(!mob_has_default_attribute(MobKind::Zombie, Attribute::JumpStrength));
        assert!(mob_has_default_attribute(MobKind::Guardian, Attribute::AttackDamage));
        assert!(!mob_has_default_attribute(MobKind::Shulker, Attribute::AttackDamage));
        assert_eq!(mob_attack_damage_default(MobKind::Zombie), Some(3.0));
        assert_eq!(mob_attack_damage_default(MobKind::Warden), Some(30.0));
        assert_eq!(mob_attack_damage_default(MobKind::IronGolem), Some(15.0));
        assert_eq!(mob_attack_damage_default(MobKind::Cow), None);
        assert_eq!(mob_knockback_resistance_default(MobKind::Ravager), 0.75);
        assert_eq!(mob_armor_default(MobKind::Zombie), 2.0);
        assert_eq!(mob_armor_default(MobKind::Wither), 4.0);
    }
}
