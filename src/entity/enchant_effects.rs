// entity/enchant_effects.rs — Effets **purs** des enchantements de combat et
// d'utilité (Vanilla Java 1.20.1).
//
// Ce module ne touche ni au monde, ni au rendu, ni à l'UI, ni à la sauvegarde :
// il ne fait que traduire les formules de `EnchantmentHelper`, `CombatRules`,
// `Player.getDigSpeed`, `ItemStack.hurt`, `ThornsEnchantment`, etc. L'appelant
// fournit soit un [`ItemMeta`] (les enchantements d'un item), soit une simple
// tranche `&[(String, i32)]` / `&[(&str, i32)]` via le trait
// [`EnchantSource`].
//
// Conventions :
//   - les identifiants sont courts (`sharpness`, sans `minecraft:`) mais le
//     namespace est accepté en entrée ;
//   - les niveaux négatifs sont traités comme 0 ;
//   - les formules déterministes sont séparées des jets aléatoires, qui
//     prennent un PRNG xorshift `&mut u32` (cf. `entity::rand01`/`rand_int`) ;
//     aucun appel à `rand` n'est fait ici.
//
// ── Points de branchement ───────────────────────────────────────────────────
//   - `entity/mob.rs::Mob::hurt` / `app::mobs` : dégâts finaux avec
//     [`final_damage`] (armure + toughness + EPF), [`knockback_strength`],
//     [`fire_aspect_ticks`] ; **Épines** : [`thorns_post_hurt`] est le port
//     exact de `EnchantmentHelper.doPostHurtEffects` + `ThornsEnchantment`
//     (tirage de la pièce d'armure, jet de chance, dégâts, `hurtAndBreak(2)`).
//     Câblé dans `app/gameplay.rs` (`attack_mob_with_item`,
//     `player_thorns_retaliate`, `apply_mob_thorns_to_player`), `app/mobs.rs`
//     (mêlée mob↔mob, projectiles directs flèche/trident/boule de feu/
//     projectile de shulker contre le joueur, crâne du Wither et collision du
//     dragon) et `entity/projectile.rs` (flèches/tridents/boules de feu/
//     projectiles de shulker sur mob). `DamageEffects.THORNS`
//     (`enchant.thorns.hit`) est joué par `play_player_hurt_sound` à partir de
//     la source enregistrée. Écarts documentés restants :
//     les déclenchements par d'autres attaques spéciales hors
//     mêlée/projectiles directs/collision du dragon (Slime, loup/abeille…)
//     restent à vérifier ; plusieurs ripostes dans le même
//     `doPostHurtEffects` suivent l'invulnérabilité simple de `PlayerHealth`
//     (la comparaison `amount > lastHurt` de `LivingEntity.hurt` n'est pas
//     rejouée) ;
//   - `entity/drops.rs` : [`looting_bonus`], [`looting_roll`],
//     [`looting_chance`], [`fortune_ore_multiplier`], [`silk_touch`] ;
//   - `inventory`/`UserAction` d'usure : [`unbreaking_damage`] (outils),
//     [`unbreaking_damage_for`] (`armor = true` pour l'armure),
//     [`mending_repair`] ;
//   - `player`/`physics` : [`efficiency_mining_speed`],
//     [`mining_speed_underwater`], [`respiration_air_keep_chance`],
//     [`depth_strider_efficiency`], [`frost_walker_radius`],
//     [`soul_speed_multiplier`], [`swift_sneak_speed`] ;
//   - `projectile`/`bow` : [`power_damage`], [`punch_knockback`],
//     [`flame_ticks`], [`infinity_saves_arrow`].
//
// Références 1.20.1 :
//   - `CombatRules.getDamageAfterAbsorb(damage, armor, toughness)` ;
//   - `LivingEntity.getDamageAfterMagicAbsorb` (EPF plafonné à 20, /25) ;
//   - `ProtectionEnchantment.getDamageProtection` (protection 1, feu/blast/
//     projectile 2, chute 3 EPF par niveau) ;
//   - `EnchantmentHelper.getDamageBonus` (tranchant, châtiment, fléau) ;
//   - `AbstractArrow.setEnchantmentEffectsFromEntity` (puissance, punch,
//     flamme) ;
//   - `LootingEnchantFunction` / `OreDrops` (butin, fortune) ;
//   - `ItemStack.hurt` (solidité), `Player.getDigSpeed` (efficacité, aqua
//     affinité), `LivingEntity.decreaseAirSupply` (respiration).

use super::{rand01, rand_int};
use crate::minecraft_data::ItemMeta;

// ───────────────────────────── Sources d'enchantements ──────────────────────

/// Accès uniforme au niveau d'un enchantement.
///
/// Implémenté pour [`ItemMeta`], pour les tranches de paires
/// `[(String, i32)]` / `[(&str, i32)]` et pour `Vec<(String, i32)>`.
pub trait EnchantSource {
    /// Niveau de `id` (0 si absent ; namespace `minecraft:` toléré).
    fn enchant_level(&self, id: &str) -> i32;
}

impl EnchantSource for ItemMeta {
    fn enchant_level(&self, id: &str) -> i32 {
        self.level(id).max(0)
    }
}

impl EnchantSource for [(String, i32)] {
    fn enchant_level(&self, id: &str) -> i32 {
        let id = short_id(id);
        self.iter()
            .find(|(name, _)| short_id(name) == id)
            .map_or(0, |(_, level)| (*level).max(0))
    }
}

impl EnchantSource for Vec<(String, i32)> {
    fn enchant_level(&self, id: &str) -> i32 {
        self.as_slice().enchant_level(id)
    }
}

impl EnchantSource for [(&str, i32)] {
    fn enchant_level(&self, id: &str) -> i32 {
        let id = short_id(id);
        self.iter()
            .find(|(name, _)| short_id(name) == id)
            .map_or(0, |(_, level)| (*level).max(0))
    }
}

impl<T: EnchantSource + ?Sized> EnchantSource for &T {
    fn enchant_level(&self, id: &str) -> i32 {
        (**self).enchant_level(id)
    }
}

/// Retire le namespace `minecraft:` (les autres namespaces sont conservés).
fn short_id(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// Niveau de `id` dans `src` (sucre pour [`EnchantSource::enchant_level`]).
pub fn level_of<S: EnchantSource + ?Sized>(src: &S, id: &str) -> i32 {
    src.enchant_level(id)
}

// ──────────────────────────── Protection / armure ───────────────────────────

/// Plafond Vanilla de l'EPF total (`LivingEntity.getDamageAfterMagicAbsorb`).
pub const EPF_CAP: i32 = 20;
/// Diviseur Vanilla : réduction = EPF / 25.
pub const EPF_DIVISOR: f32 = 25.0;
/// Plafond des points d'armure dans `CombatRules.getDamageAfterAbsorb`.
pub const ARMOR_CAP: f32 = 20.0;

/// Famille de protection (les quatre enchantements d'armure + chute).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectionKind {
    Protection,
    Fire,
    Blast,
    Projectile,
    FeatherFalling,
}

/// Type de dégâts, pour choisir les protections qui s'appliquent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageType {
    /// Dégâts généraux (mêlée, magie, chute…) : seule « Protection » s'ajoute.
    Generic,
    Fire,
    Fall,
    Explosion,
    Projectile,
    /// Gel (`DamageTypes.FREEZE`, `LivingEntity.aiStep` dans la poudreuse) :
    /// ni bypass d'armure ni d'enchantements, seule Protection s'ajoute.
    Freeze,
}

impl DamageType {
    /// Toutes les familles, dans l'ordre des indices de [`Self::index`].
    pub const ALL: [DamageType; 6] = [
        DamageType::Generic,
        DamageType::Fire,
        DamageType::Fall,
        DamageType::Explosion,
        DamageType::Projectile,
        DamageType::Freeze,
    ];

    /// Indice stable (tableaux `[i32; 6]` de l'app : contexte d'armure).
    pub const fn index(self) -> usize {
        match self {
            DamageType::Generic => 0,
            DamageType::Fire => 1,
            DamageType::Fall => 2,
            DamageType::Explosion => 3,
            DamageType::Projectile => 4,
            DamageType::Freeze => 5,
        }
    }
}

/// EPF fourni par **une** pièce pour `kind` au niveau `level`.
///
/// Valeurs 1.20.1 : protection 1/niveau, feu 2, blast 2, projectile 2,
/// chute 3. (Ex. Protection IV = 4 EPF, Feu IV = 8, Chute IV = 12.)
pub fn protection_epf(kind: ProtectionKind, level: i32) -> i32 {
    let level = level.max(0);
    match kind {
        ProtectionKind::Protection => level,
        ProtectionKind::Fire => level * 2,
        ProtectionKind::Blast => level * 2,
        ProtectionKind::Projectile => level * 2,
        ProtectionKind::FeatherFalling => level * 3,
    }
}

/// EPF total d'une pièce pour un type de dégâts donné.
///
/// « Protection » s'applique à toutes les sources ; feu/blast/projectile
/// uniquement à leur type ; chute uniquement aux dégâts de chute.
pub fn epf_for<S: EnchantSource + ?Sized>(src: &S, damage_type: DamageType) -> i32 {
    let mut epf = protection_epf(ProtectionKind::Protection, level_of(src, "protection"));
    epf += match damage_type {
        DamageType::Generic => 0,
        DamageType::Fire => protection_epf(ProtectionKind::Fire, level_of(src, "fire_protection")),
        DamageType::Fall => protection_epf(
            ProtectionKind::FeatherFalling,
            level_of(src, "feather_falling"),
        ),
        DamageType::Explosion => {
            protection_epf(ProtectionKind::Blast, level_of(src, "blast_protection"))
        }
        DamageType::Projectile => protection_epf(
            ProtectionKind::Projectile,
            level_of(src, "projectile_protection"),
        ),
        DamageType::Freeze => 0,
    };
    epf
}

/// Somme des EPF de plusieurs pièces (chaque pièce est lue séparément, comme
/// `EnchantmentHelper.getDamageProtection(Iterable<ItemStack>, …)`).
///
/// Le plafond n'est **pas** appliqué ici : voir [`capped_epf`] /
/// [`epf_damage_multiplier`].
pub fn total_epf<S: EnchantSource>(pieces: &[S], damage_type: DamageType) -> i32 {
    pieces.iter().map(|piece| epf_for(piece, damage_type)).sum()
}

/// Plafonne un EPF total à `[0, 20]`.
pub fn capped_epf(epf: i32) -> i32 {
    epf.clamp(0, EPF_CAP)
}

/// Fraction de dégâts **restants** après absorption magique (EPF / 25,
/// plafonné à 1). `epf = 16` -> 0.36 ; `epf >= 20` -> 0.2 (réduction max 80 %).
pub fn epf_damage_multiplier(epf: i32) -> f32 {
    (1.0 - capped_epf(epf) as f32 / EPF_DIVISOR).clamp(0.2, 1.0)
}

/// Fraction de réduction due aux enchantements de protection (0..=0.8).
pub fn epf_reduction(epf: i32) -> f32 {
    1.0 - epf_damage_multiplier(epf)
}

/// Applique l'absorption magique (EPF) à des dégâts déjà réduits par l'armure.
pub fn apply_epf(damage: f32, epf: i32) -> f32 {
    damage * epf_damage_multiplier(epf)
}

/// `ProtectionEnchantment.getExplosionKnockbackAfterDampener` : réduit le
/// recul d'explosion de `clamp(1 − niveau × 0,15, 0, 1)` si Protection contre
/// les explosions > 0. Le niveau est celui de
/// `EnchantmentHelper.getEnchantmentLevel` (maximum sur l'équipement).
pub fn explosion_knockback_after_dampener(knockback: f32, blast_protection_level: i32) -> f32 {
    if blast_protection_level > 0 {
        knockback * (1.0 - blast_protection_level as f32 * 0.15).clamp(0.0, 1.0)
    } else {
        knockback
    }
}

/// `CombatRules.getDamageAfterAbsorb(damage, armor, toughness)`.
///
/// `f = 2 + toughness / 4` ; `absorbed = clamp(armor - damage / f,
/// armor * 0.2, 20)` ; dégâts *= `1 - absorbed / 25`.
pub fn damage_after_armor(damage: f32, armor: f32, toughness: f32) -> f32 {
    if damage <= 0.0 {
        return damage;
    }
    let f = 2.0 + toughness / 4.0;
    let min = (armor * 0.2).min(ARMOR_CAP);
    let absorbed = (armor - damage / f).clamp(min, ARMOR_CAP);
    damage * (1.0 - absorbed / EPF_DIVISOR)
}

/// Dégâts finaux Vanilla : armure/toughness d'abord, puis EPF.
///
/// C'est l'ordre de `LivingEntity.actuallyHurt`
/// (`getDamageAfterArmorAbsorb` puis `getDamageAfterMagicAbsorb`).
pub fn final_damage(damage: f32, armor: f32, toughness: f32, epf: i32) -> f32 {
    apply_epf(damage_after_armor(damage, armor, toughness), epf)
}

/// EPF de « Chute amortie » seul (3 par niveau, plafonné à 20 au total).
pub fn feather_falling_epf(level: i32) -> i32 {
    protection_epf(ProtectionKind::FeatherFalling, level)
}

/// Dégâts de chute après EPF de Chute amortie uniquement.
///
/// (L'armure s'applique aussi aux chutes en Vanilla : utilisez
/// [`final_damage`] si vous avez les points d'armure.)
pub fn fall_damage_after_feather_falling(fall_damage: f32, level: i32) -> f32 {
    apply_epf(fall_damage, feather_falling_epf(level))
}

// ──────────────────────────────── Mêlée ─────────────────────────────────────

/// Type de cible pour les bonus de dégâts (mapping à faire depuis
/// `entity::registry::MobKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Normal,
    Undead,
    Arthropod,
    /// Créature aquatique (Impaling 1.20.1, trident uniquement).
    Aquatic,
}

/// Tranchant : `1 + (niveau - 1) * 0.5` (niveau V = +3.0).
pub fn sharpness_bonus(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        1.0 + (level - 1) as f32 * 0.5
    }
}

/// Châtiment : `2.5 * niveau` contre les morts-vivants (V = +12.5).
pub fn smite_bonus(level: i32) -> f32 {
    level.max(0) as f32 * 2.5
}

/// Fléau des arthropodes : `2.5 * niveau` (V = +12.5).
pub fn bane_of_arthropods_bonus(level: i32) -> f32 {
    level.max(0) as f32 * 2.5
}

/// Impaling 1.20.1 : `2.5 * niveau` contre les créatures aquatiques.
pub fn impaling_bonus(level: i32) -> f32 {
    level.max(0) as f32 * 2.5
}

/// Bonus de dégâts de mêlée de l'arme (`EnchantmentHelper.getDamageBonus`).
///
/// Tranchant s'applique toujours ; châtiment/fléau/impaling selon la cible.
pub fn attack_damage_bonus<S: EnchantSource + ?Sized>(src: &S, target: TargetKind) -> f32 {
    let mut bonus = sharpness_bonus(level_of(src, "sharpness"));
    bonus += match target {
        TargetKind::Undead => smite_bonus(level_of(src, "smite")),
        TargetKind::Arthropod => bane_of_arthropods_bonus(level_of(src, "bane_of_arthropods")),
        TargetKind::Aquatic => impaling_bonus(level_of(src, "impaling")),
        TargetKind::Normal => 0.0,
    };
    bonus
}

/// Dégâts de mêlée finaux avant armure : `base + bonus`.
pub fn melee_damage<S: EnchantSource + ?Sized>(
    base_damage: f32,
    src: &S,
    target: TargetKind,
) -> f32 {
    base_damage + attack_damage_bonus(src, target)
}

// ──────────────────────────────── Distance ──────────────────────────────────

/// Dégâts de base d'une flèche (`AbstractArrow.getBaseDamage`).
pub const ARROW_BASE_DAMAGE: f32 = 2.0;

/// Puissance : dégâts plats ajoutés à la flèche
/// (`niveau * 0.5 + 0.5`, soit +3.0 au niveau V).
pub fn power_bonus(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        level as f32 * 0.5 + 0.5
    }
}

/// Dégâts d'une flèche avec Puissance (`base + bonus`).
pub fn power_damage(base_damage: f32, level: i32) -> f32 {
    base_damage + power_bonus(level)
}

/// Multiplicateur de dégâts de Puissance par rapport à une flèche nue
/// (wiki : `1 + 0.25 * (niveau + 1)`), soit ×2.5 au niveau V.
pub fn power_multiplier(level: i32) -> f32 {
    if level <= 0 {
        1.0
    } else {
        1.0 + 0.25 * (level as f32 + 1.0)
    }
}

/// Punch : norme horizontale du recul ajouté à la flèche
/// (`AbstractArrow.onHitEntity` l. 339-345 : `niveau * 0.6 * d0`).
pub fn punch_knockback(level: i32) -> f32 {
    level.max(0) as f32 * 0.6
}

/// Flamme : durée d'embrasement **de la cible** touchée en ticks
/// (`AbstractArrow.onHitEntity` : `entity.setSecondsOnFire(5)`).
pub fn flame_ticks(level: i32) -> i32 {
    if level > 0 {
        100
    } else {
        0
    }
}

/// Flamme : durée d'embrasement de la **flèche** en ticks
/// (`BowItem.releaseUsing` : `abstractarrow.setSecondsOnFire(100)`, soit
/// `100 × 20 = 2000` ticks pour rester enflammée tout son vol).
pub fn flame_arrow_fire_ticks(level: i32) -> i32 {
    if level > 0 {
        100 * 20
    } else {
        0
    }
}

/// Flamme : durée d'embrasement de la cible en secondes (5 s dès le niveau 1).
pub fn flame_seconds(level: i32) -> i32 {
    flame_ticks(level) / 20
}

/// Infini : vrai si l'enchantement est présent.
pub fn infinity_active(level: i32) -> bool {
    level > 0
}

/// Infini : la flèche n'est pas consommée si elle est **normale**
/// (`arrow_is_normal`) ; les flèches à effet (spectrales, potion) sont
/// toujours consommées.
pub fn infinity_saves_arrow(level: i32, arrow_is_normal: bool) -> bool {
    level > 0 && arrow_is_normal
}

// ──────────────────────────────── Butin ─────────────────────────────────────

/// Butin : bonus maximal de butin commun (`+1 par niveau`).
pub fn looting_bonus(level: i32) -> i32 {
    level.max(0)
}

/// Butin : bonus ajouté au butin commun par `LootingEnchantFunction`
/// (`count = uniform(0, 1)` dans les tables d'entités Vanilla) :
/// `round(niveau × prochainFloat())`. Sans Looting, aucun tirage n'est
/// consommé et le bonus vaut 0.
pub fn looting_roll(rng: &mut u32, level: i32) -> i32 {
    if level <= 0 {
        return 0;
    }
    ((level as f32) * rand01(rng)).round() as i32
}

/// Butin : compte final d'un drop commun (`base + tirage`).
pub fn looting_drop_count(base: u32, level: i32, rng: &mut u32) -> u32 {
    base.saturating_add(looting_roll(rng, level) as u32)
}

/// Butin : chance d'un drop rare avec multiplicateur explicite
/// (`RandomChanceWithLootingCondition` : `chance + niveau × multiplicateur`,
/// plafonnée à 1 ; multiplicateur 0,01 par défaut dans les tables Vanilla,
/// 0,0625 pour l'écaille de shulker par exemple).
pub fn looting_chance_multiplier(base: f32, level: i32, multiplier: f32) -> f32 {
    (base + multiplier.max(0.0) * level.max(0) as f32).min(1.0)
}

/// Butin : chance d'un drop rare, `base + 1 % par niveau`, plafonnée à 1.
pub fn looting_chance(base: f32, level: i32) -> f32 {
    looting_chance_multiplier(base, level, 0.01)
}

/// Fortune : multiplicateur **maximal** d'un minerai (`1 + niveau`).
pub fn fortune_max_multiplier(level: i32) -> u32 {
    1 + level.max(0) as u32
}

/// Fortune : multiplicateur `ore_drops` Vanilla.
///
/// `i = nextInt(niveau + 2) - 1`, borné à 0, puis `multiplicateur = i + 1` :
/// soit 1, 1, 2, …, niveau + 1. Sans Fortune, toujours 1.
pub fn fortune_ore_multiplier(level: i32, rng: &mut u32) -> u32 {
    if level <= 0 {
        return 1;
    }
    let roll = rand_int(rng, (level + 2) as u32);
    roll.max(1)
}

/// Fortune : compte d'un minerai (`base * multiplicateur`).
pub fn fortune_ore_count(base: u32, level: i32, rng: &mut u32) -> u32 {
    base.saturating_mul(fortune_ore_multiplier(level, rng))
}

/// Fortune : bonus uniforme `0..=niveau` (type `uniform_bonus_count`).
pub fn fortune_uniform_bonus(level: i32, rng: &mut u32) -> u32 {
    rand_int(rng, level.max(0) as u32 + 1)
}

/// Toucher de soie : vrai dès le niveau 1.
pub fn silk_touch(level: i32) -> bool {
    level > 0
}

// ─────────────────────────────── Durabilité ─────────────────────────────────

/// Solidité : chance qu'un point d'usure soit **appliqué**
/// (`1 / (niveau + 1)` ; 25 % au niveau III, durée de vie ×4).
pub fn unbreaking_durability_chance(level: i32) -> f32 {
    if level <= 0 {
        1.0
    } else {
        1.0 / (level as f32 + 1.0)
    }
}

/// Solidité : chance qu'un point d'usure soit **ignoré**
/// (`niveau / (niveau + 1)` ; 75 % au niveau III).
pub fn unbreaking_ignore_chance(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        level as f32 / (level as f32 + 1.0)
    }
}

/// Solidité **armure** : chance qu'un point d'usure soit appliqué
/// (`0.6 + 0.4 / (niveau + 1)` ; 80 %, 73,3 %, 70 % aux niveaux I–III).
///
/// L'armure a une règle distincte des outils : 60 % de chances garanties de
/// perdre de la durabilité, plus 40 % soumis au tirage normal
/// (`ItemStack`/`EnchantmentHelper` 1.20.1).
pub fn unbreaking_armor_durability_chance(level: i32) -> f32 {
    if level <= 0 {
        1.0
    } else {
        0.6 + 0.4 / (level as f32 + 1.0)
    }
}

/// Solidité **armure** : chance qu'un point d'usure soit ignoré
/// (`1 - (0.6 + 0.4/(niveau+1))` ; 20 %, 26,7 %, 30 % aux niveaux I–III).
pub fn unbreaking_armor_ignore_chance(level: i32) -> f32 {
    1.0 - unbreaking_armor_durability_chance(level)
}

/// Solidité : usure réelle après jets, comme `ItemStack.hurt`
/// (`nextInt(niveau + 1) == 0` applique le point).
pub fn unbreaking_damage(damage: u32, level: i32, rng: &mut u32) -> u32 {
    unbreaking_damage_for(damage, level, false, rng)
}

/// Solidité : usure réelle, avec la règle armure si `armor` est vrai.
pub fn unbreaking_damage_for(damage: u32, level: i32, armor: bool, rng: &mut u32) -> u32 {
    if level <= 0 || damage == 0 {
        return damage;
    }
    let mut lost = 0;
    for _ in 0..damage {
        // Armure : 60 % de dégâts garantis ; sinon tirage normal.
        if armor && rand01(rng) < 0.6 {
            lost += 1;
        } else if rand_int(rng, (level + 1) as u32) == 0 {
            lost += 1;
        }
    }
    lost
}

/// Mending : durabilité réparée par point d'XP (Vanilla : 2).
pub const MENDING_DURABILITY_PER_XP: i32 = 2;

/// Mending : durabilité réparée (`xp * 2`), 0 sans l'enchantement.
pub fn mending_repair(xp: i32, level: i32) -> i32 {
    if level <= 0 || xp <= 0 {
        0
    } else {
        xp.saturating_mul(MENDING_DURABILITY_PER_XP)
    }
}

/// Mending : vrai si l'item peut absorber de la réparation.
pub fn mending_applies(level: i32, damage: i32) -> bool {
    level > 0 && damage > 0
}

// ─────────────────────────── Minage / déplacement ───────────────────────────

/// Efficacité : bonus de vitesse `niveau² + 1` (V = +26), 0 au niveau 0.
pub fn efficiency_bonus(level: i32) -> i32 {
    if level <= 0 {
        0
    } else {
        level * level + 1
    }
}

/// Efficacité : vitesse de minage (`Player.getDigSpeed`).
///
/// Le bonus ne s'applique que si la vitesse de base dépasse 1.0 (outil
/// adapté, pas la main nue). Ex. pioche en diamant (8) + Efficacité V = 34.
pub fn efficiency_mining_speed(base_speed: f32, level: i32) -> f32 {
    if level > 0 && base_speed > 1.0 {
        base_speed + efficiency_bonus(level) as f32
    } else {
        base_speed
    }
}

/// Aqua Affinité : vrai si présente.
pub fn aqua_affinity(level: i32) -> bool {
    level > 0
}

/// Vitesse de minage sous l'eau : division par 5 sans Aqua Affinité.
pub fn mining_speed_underwater(base_speed: f32, aqua_affinity_level: i32) -> f32 {
    if aqua_affinity_level > 0 {
        base_speed
    } else {
        base_speed / 5.0
    }
}

/// Respiration : probabilité que l'air **ne diminue pas** à un tick
/// (`1 - 1/(niveau + 1)` = `niveau/(niveau + 1)` ; 75 % au niveau III).
pub fn respiration_air_keep_chance(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        1.0 - 1.0 / (level as f32 + 1.0)
    }
}

/// Respiration : durée de respiration attendue en ticks
/// (`base * (niveau + 1)` ; +15 s par niveau pour 300 ticks de base).
pub fn respiration_expected_breath_ticks(base_air: i32, level: i32) -> i32 {
    base_air.max(0).saturating_mul(level.max(0) + 1)
}

/// Respiration : air après un tick (`LivingEntity.decreaseAirSupply`).
///
/// L'air ne baisse que sur un tirage `1 / (niveau + 1)` ; il est conservé
/// avec la probabilité `niveau / (niveau + 1)` (75 % au niveau III).
pub fn respiration_tick(air: i32, level: i32, rng: &mut u32) -> i32 {
    if level <= 0 {
        return air - 1;
    }
    if rand_int(rng, (level + 1) as u32) == 0 {
        air - 1
    } else {
        air
    }
}

/// Depth Strider : efficacité de déplacement aquatique (`niveau / 3`,
/// plafonnée à 1 ; III = déplacement terrestre).
pub fn depth_strider_efficiency(level: i32) -> f32 {
    (level.max(0) as f32 / 3.0).clamp(0.0, 1.0)
}

/// Frost Walker : rayon de glace givrée (`min(16, 2 + niveau)`), 0 sans.
pub fn frost_walker_radius(level: i32) -> i32 {
    if level <= 0 {
        0
    } else {
        (2 + level).min(16)
    }
}

/// Frost Walker : actif seulement au sol et avec l'enchantement.
pub fn frost_walker_active(level: i32, on_ground: bool) -> bool {
    level > 0 && on_ground
}

/// Soul Speed : multiplicateur de vitesse sur sable/terre des âmes.
///
/// `1.3 + 0.105 * niveau` (I = 1.405, II = 1.51, III = 1.615) ; 1.0 sans.
pub fn soul_speed_multiplier(level: i32) -> f32 {
    if level <= 0 {
        1.0
    } else {
        1.3 + 0.105 * level as f32
    }
}

/// Soul Speed : chance d'user la botte par bloc d'âme parcouru (4 %).
pub const SOUL_SPEED_DURABILITY_CHANCE: f32 = 0.04;

/// Swift Sneak : vitesse de déplacement accroupi (`0.3 + 0.15 * niveau`,
/// III = 0.75, soit 75 % de la marche).
pub const BASE_SNEAK_SPEED: f32 = 0.3;

/// Swift Sneak : vitesse d'accroupissement résultante.
pub fn swift_sneak_speed(level: i32) -> f32 {
    (BASE_SNEAK_SPEED + 0.15 * level.max(0) as f32).clamp(0.0, 1.0)
}

// ──────────────────────────────── Épines ────────────────────────────────────

/// Épines : chance par niveau (`ThornsEnchantment.CHANCE_PER_LEVEL` = 0,15).
pub const THORNS_CHANCE_PER_LEVEL: f32 = 0.15;

/// Épines : chance de riposte (`0.15 * niveau`, plafonnée à 1).
pub fn thorns_chance(level: i32) -> f32 {
    (THORNS_CHANCE_PER_LEVEL * level.max(0) as f32).clamp(0.0, 1.0)
}

/// Épines : dégâts renvoyés (`1..=4`, ou `niveau - 10` au-delà de 10).
pub fn thorns_damage(level: i32, rng: &mut u32) -> i32 {
    if level <= 0 {
        0
    } else if level > 10 {
        level - 10
    } else {
        1 + rand_int(rng, 4) as i32
    }
}

/// Épines : jet de riposte (vrai si l'attaquant est touché).
pub fn thorns_trigger(level: i32, rng: &mut u32) -> bool {
    level > 0 && rand01(rng) < thorns_chance(level)
}

/// Résultat d'un déclenchement d'Épines (`ThornsEnchantment.doPostHurt`) :
/// dégâts à infliger à l'attaquant et emplacement d'armure (0 = pieds,
/// 1 = jambes, 2 = torse, 3 = tête) choisi par `getRandomItemWith` pour subir
/// `hurtAndBreak(2, hurtEntity)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThornsProc {
    /// Index d'armure `0..=3` (`pieds, jambes, torse, tête`) de l'item choisi
    /// par `EnchantmentHelper.getRandomItemWith(THORNS, hurt)` ; `None` si
    /// l'entité blessée ne porte aucune pièce d'armure avec Épines.
    pub armor_slot: Option<usize>,
    /// Dégâts renvoyés (`getDamage(level, random)`).
    pub damage: i32,
}

/// Joue `EnchantmentHelper.doPostHurtEffects(hurt, attacker)` pour les
/// enchantements **Épines** de l'entité blessée.
///
/// `hand_levels` = niveaux d'Épines des mains `[principale, secondaire]` et
/// `armor_levels` = niveaux des quatre pièces `[pieds, jambes, torse, tête]`
/// (ordre `getAllSlots()` de Vanilla : mains puis armure `ArmorItems`).
///
/// Pour chaque emplacement portant Épines (dans l'ordre de `getAllSlots()`),
/// `ThornsEnchantment.doPostHurt` :
///   1. tire d'abord l'item d'armure ciblé par `getRandomItemWith(THORNS,
///      hurt)` (`nextInt(nombre)` parmi les pièces d'armure portant Épines,
///      ordre `feet, legs, chest, head` — même tirage même quand le jet de
///      chance échoue, comme Java) ;
///   2. teste `shouldHit(level, random)` (`nextFloat() < 0,15 × niveau`) ;
///   3. en cas de succès, tire `getDamage(level, random)` (`1..=4`, ou
///      `niveau − 10` au-delà de 10) et renvoie un [`ThornsProc`].
///
/// Les niveaux `<= 0` sont ignorés sans tirage. Chaque déclenchement réussi
/// laisse `hurtAndBreak(2)` sur l'item choisi (même pièce à chaque fois) et
/// `attacker.hurt(damageSources().thorns(hurt), dégâts)`.
pub fn thorns_post_hurt(
    hand_levels: [i32; 2],
    armor_levels: [i32; 4],
    rng: &mut u32,
) -> Vec<ThornsProc> {
    let mut out = Vec::new();
    let mut candidates = [0usize; 4];
    let mut candidate_count = 0usize;
    for (i, &level) in armor_levels.iter().enumerate() {
        if level > 0 {
            candidates[candidate_count] = i;
            candidate_count += 1;
        }
    }
    for level in hand_levels.into_iter().chain(armor_levels) {
        if level <= 0 {
            continue;
        }
        let armor_slot = if candidate_count == 0 {
            None
        } else {
            let pick = rand_int(rng, candidate_count as u32) as usize;
            Some(candidates[pick])
        };
        if thorns_trigger(level, rng) {
            out.push(ThornsProc {
                armor_slot,
                damage: thorns_damage(level, rng),
            });
        }
    }
    out
}

// ──────────────────────────── Recul / embrasement ───────────────────────────

/// Knockback : force de recul ajoutée en mêlée (`niveau * 0.5`).
pub fn knockback_strength(level: i32) -> f32 {
    level.max(0) as f32 * 0.5
}

/// Fire Aspect : durée d'embrasement en ticks (`80 * niveau`, 4 s/niveau).
pub fn fire_aspect_ticks(level: i32) -> i32 {
    level.max(0) * 80
}

/// Fire Aspect : durée d'embrasement en secondes (`4 * niveau`).
pub fn fire_aspect_seconds(level: i32) -> i32 {
    level.max(0) * 4
}

// ───────────────────────────── Sweeping Edge ────────────────────────────────

/// Balayage : ratio de dégâts de balayage (`niveau / (niveau + 1)`), 0 sans.
pub fn sweeping_ratio(level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        level as f32 / (level as f32 + 1.0)
    }
}

/// Balayage : dégâts de balayage (`1 + ratio * dégâts d'attaque`).
pub fn sweeping_damage(attack_damage: f32, level: i32) -> f32 {
    if level <= 0 {
        0.0
    } else {
        1.0 + sweeping_ratio(level) * attack_damage
    }
}

// ────────────────────────────────── Tests ───────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    fn meta_with(enchantments: &[(&str, i32)]) -> ItemMeta {
        let mut meta = ItemMeta::new();
        for (id, level) in enchantments {
            assert!(meta.add(id, *level), "{id} {level} refusé");
        }
        meta
    }

    fn pairs(enchantments: &[(&str, i32)]) -> Vec<(String, i32)> {
        enchantments
            .iter()
            .map(|(id, level)| ((*id).to_string(), *level))
            .collect()
    }

    // ── Protection / armure ────────────────────────────────────────────────

    #[test]
    fn epf_par_famille_valeurs_vanilla() {
        // Protection IV = 4 EPF (1 par niveau).
        assert_eq!(protection_epf(ProtectionKind::Protection, 4), 4);
        assert_eq!(protection_epf(ProtectionKind::Protection, 1), 1);
        // Feu / blast / projectile = 2 EPF par niveau.
        assert_eq!(protection_epf(ProtectionKind::Fire, 4), 8);
        assert_eq!(protection_epf(ProtectionKind::Blast, 4), 8);
        assert_eq!(protection_epf(ProtectionKind::Projectile, 4), 8);
        // Chute amortie = 3 EPF par niveau (IV = 12).
        assert_eq!(protection_epf(ProtectionKind::FeatherFalling, 4), 12);
        // Niveaux nuls/négatifs.
        for kind in [
            ProtectionKind::Protection,
            ProtectionKind::Fire,
            ProtectionKind::Blast,
            ProtectionKind::Projectile,
            ProtectionKind::FeatherFalling,
        ] {
            assert_eq!(protection_epf(kind, 0), 0);
            assert_eq!(protection_epf(kind, -3), 0);
        }
    }

    #[test]
    fn epf_plafond_20_et_reduction() {
        // 4 pièces Protection IV = 16 EPF -> 64 % de réduction.
        let pieces = [
            meta_with(&[("protection", 4)]),
            meta_with(&[("protection", 4)]),
            meta_with(&[("protection", 4)]),
            meta_with(&[("protection", 4)]),
        ];
        assert_eq!(total_epf(&pieces, DamageType::Generic), 16);
        approx(epf_reduction(16), 0.64);
        approx(apply_epf(10.0, 16), 3.6);

        // 4 pièces Feu IV = 32 EPF -> plafonné à 20 -> 80 %.
        let pieces = [
            meta_with(&[("fire_protection", 4)]),
            meta_with(&[("fire_protection", 4)]),
            meta_with(&[("fire_protection", 4)]),
            meta_with(&[("fire_protection", 4)]),
        ];
        let epf = total_epf(&pieces, DamageType::Fire);
        assert_eq!(epf, 32);
        assert_eq!(capped_epf(epf), 20);
        approx(epf_reduction(epf), 0.8);
        // Plafond 20 : même au-delà, il reste 20 % des dégâts.
        approx(apply_epf(10.0, 25), 2.0);
        approx(apply_epf(10.0, 40), 2.0);
    }

    #[test]
    fn protection_ne_s_applique_qu_a_son_type() {
        let meta = meta_with(&[("fire_protection", 4), ("feather_falling", 4)]);
        assert_eq!(epf_for(&meta, DamageType::Fire), 8);
        assert_eq!(epf_for(&meta, DamageType::Fall), 12);
        assert_eq!(epf_for(&meta, DamageType::Explosion), 0);
        assert_eq!(epf_for(&meta, DamageType::Projectile), 0);
        assert_eq!(epf_for(&meta, DamageType::Generic), 0);

        // Combinaison normalement exclusive, mais possible par commande :
        // les paires contournent les règles de `ItemMeta::add`.
        let both = pairs(&[("protection", 4), ("fire_protection", 4)]);
        assert_eq!(epf_for(&both, DamageType::Fire), 12);
    }

    #[test]
    fn armure_et_toughness_formule_vanilla() {
        // f = 2 + 8/4 = 4 ; absorbé = clamp(20 - 10/4, 4, 20) = 17.5.
        approx(damage_after_armor(10.0, 20.0, 8.0), 3.0);
        // Sans toughness : absorbé = clamp(20 - 5, 4, 20) = 15.
        approx(damage_after_armor(10.0, 20.0, 0.0), 4.0);
        // Netherite complète : 20 armure, 12 toughness.
        // f = 5 ; absorbé = 20 - 2 = 18 -> 10 * 0.28 = 2.8.
        approx(damage_after_armor(10.0, 20.0, 12.0), 2.8);
        // Armure nulle : aucun changement.
        approx(damage_after_armor(10.0, 0.0, 0.0), 10.0);
        // Le minimum armor*0.2 s'applique aux gros coups.
        approx(
            damage_after_armor(100.0, 20.0, 0.0),
            100.0 * (1.0 - 4.0 / 25.0),
        );
    }

    #[test]
    fn degats_finaux_armure_puis_epf() {
        // 10 -> armure 3.0 -> EPF 16 (×0.36) = 1.08.
        approx(final_damage(10.0, 20.0, 8.0, 16), 1.08);
        approx(final_damage(10.0, 20.0, 8.0, 0), 3.0);
    }

    #[test]
    fn chute_amortie() {
        assert_eq!(feather_falling_epf(4), 12);
        // 12 EPF -> 48 % de réduction.
        approx(
            fall_damage_after_feather_falling(20.0, 4),
            20.0 * (1.0 - 12.0 / 25.0),
        );
        approx(fall_damage_after_feather_falling(20.0, 0), 20.0);
    }

    // ── Mêlée ──────────────────────────────────────────────────────────────

    #[test]
    fn tranchant_chatiment_fleau_valeurs_exactes() {
        assert_eq!(sharpness_bonus(1), 1.0);
        assert_eq!(sharpness_bonus(5), 3.0);
        assert_eq!(sharpness_bonus(0), 0.0);
        assert_eq!(smite_bonus(5), 12.5);
        assert_eq!(bane_of_arthropods_bonus(5), 12.5);
        assert_eq!(impaling_bonus(5), 12.5);

        let sword = meta_with(&[("sharpness", 5)]);
        approx(attack_damage_bonus(&sword, TargetKind::Normal), 3.0);
        approx(melee_damage(7.0, &sword, TargetKind::Normal), 10.0);

        let smite = meta_with(&[("smite", 5)]);
        approx(attack_damage_bonus(&smite, TargetKind::Undead), 12.5);
        approx(attack_damage_bonus(&smite, TargetKind::Normal), 0.0);
    }

    #[test]
    fn sweeping_edge() {
        approx(sweeping_ratio(3), 0.75);
        approx(sweeping_damage(8.0, 3), 1.0 + 0.75 * 8.0);
        assert_eq!(sweeping_damage(8.0, 0), 0.0);
    }

    // ── Distance ───────────────────────────────────────────────────────────

    #[test]
    fn puissance_punch_flamme_infini() {
        // +3.0 dégâts au niveau V : 2.0 -> 5.0 (×2.5).
        approx(power_bonus(5), 3.0);
        approx(power_damage(ARROW_BASE_DAMAGE, 5), 5.0);
        approx(power_multiplier(5), 2.5);
        approx(power_multiplier(1), 1.5);
        approx(power_damage(ARROW_BASE_DAMAGE, 1), 3.0);
        assert_eq!(power_bonus(0), 0.0);
        approx(power_multiplier(0), 1.0);

        approx(punch_knockback(2), 1.2);
        approx(punch_knockback(1), 0.6);
        assert_eq!(punch_knockback(0), 0.0);

        assert_eq!(flame_ticks(1), 100);
        assert_eq!(flame_arrow_fire_ticks(1), 2000);
        assert_eq!(flame_arrow_fire_ticks(0), 0);
        assert_eq!(flame_seconds(2), 5);
        assert_eq!(flame_ticks(0), 0);

        assert!(infinity_active(1));
        assert!(!infinity_active(0));
        assert!(infinity_saves_arrow(1, true));
        assert!(!infinity_saves_arrow(1, false)); // flèche à effet
        assert!(!infinity_saves_arrow(0, true));
    }

    // ── Butin ──────────────────────────────────────────────────────────────

    #[test]
    fn butin_max_et_chance() {
        assert_eq!(looting_bonus(3), 3);
        assert_eq!(looting_bonus(0), 0);
        // Drop rare de squelette wither : 2,5 % + 1 %/niveau.
        approx(looting_chance(0.025, 3), 0.055);
        approx(looting_chance(0.5, 3), 0.53);
        approx(looting_chance(0.99, 5), 1.0);
        approx(looting_chance_multiplier(0.5, 3, 0.0625), 0.6875);
        approx(looting_chance_multiplier(0.1, 3, 0.03), 0.19);

        let mut rng = 0x1234_5678u32;
        let mut max = 0;
        for _ in 0..2000 {
            let roll = looting_roll(&mut rng, 3);
            assert!((0..=3).contains(&roll));
            max = max.max(roll);
        }
        assert_eq!(max, 3, "le bonus doit atteindre +3");
        // Sans niveau, aucun tirage consommé.
        let mut untouched = 42u32;
        assert_eq!(looting_roll(&mut untouched, 0), 0);
        assert_eq!(untouched, 42);
        // LootingEnchantFunction : round(niveau × uniform(0,1)). Pour le
        // niveau III, les bornes 0 et 3 sont moins probables (~1/6) que 1 et 2
        // (~1/3) — contrairement à un nextInt(4) uniforme.
        let mut rng = 0xCAFE_BABEu32;
        let mut counts = [0u32; 4];
        const N: u32 = 12_000;
        for _ in 0..N {
            counts[looting_roll(&mut rng, 3) as usize] += 1;
        }
        assert!(counts[0] > 1500 && counts[0] < 2500, "{counts:?}");
        assert!(counts[1] > 3300 && counts[1] < 4700, "{counts:?}");
        assert!(counts[2] > 3300 && counts[2] < 4700, "{counts:?}");
        assert!(counts[3] > 1500 && counts[3] < 2500, "{counts:?}");
        let count = looting_drop_count(2, 3, &mut rng);
        assert!((2..=5).contains(&count), "butin {count} hors plage");
    }

    #[test]
    fn fortune_minerais_valeurs_et_bornes() {
        assert_eq!(fortune_max_multiplier(3), 4);
        assert_eq!(fortune_max_multiplier(0), 1);
        let mut rng = 0xDEAD_BEEFu32;
        let mut seen = [false; 5];
        for _ in 0..4000 {
            let m = fortune_ore_multiplier(3, &mut rng);
            assert!((1..=4).contains(&m), "{m}");
            seen[m as usize] = true;
        }
        // Les multiplicateurs 1 (deux tirages) à 4 sortent tous.
        assert!(seen[1] && seen[2] && seen[3] && seen[4]);
        // Sans Fortune : déterministe, toujours 1.
        for _ in 0..100 {
            assert_eq!(fortune_ore_multiplier(0, &mut rng), 1);
        }
        let base = 2;
        assert!((2..=8).contains(&fortune_ore_count(base, 3, &mut rng)));
        assert!((0..=3).contains(&fortune_uniform_bonus(3, &mut rng)));
    }

    #[test]
    fn toucher_de_soie() {
        assert!(silk_touch(1));
        assert!(silk_touch(2));
        assert!(!silk_touch(0));
    }

    // ── Durabilité ─────────────────────────────────────────────────────────

    #[test]
    fn solidite_formule_vanilla() {
        // III : 75 % d'ignorer, 25 % d'appliquer (durée de vie ×4).
        approx(unbreaking_ignore_chance(3), 0.75);
        approx(unbreaking_durability_chance(3), 0.25);
        approx(unbreaking_ignore_chance(0), 0.0);
        approx(unbreaking_durability_chance(0), 1.0);
        approx(unbreaking_ignore_chance(1), 0.5);

        // 10 000 points d'usure au niveau III -> ~2 500 perdus.
        let mut rng = 0xCAFE_F00Du32;
        let lost = unbreaking_damage(10_000, 3, &mut rng);
        assert!(
            (2400..=2600).contains(&lost),
            "usure {lost} hors de la plage attendue"
        );
        // Sans Solidité : tout passe.
        assert_eq!(unbreaking_damage(37, 0, &mut rng), 37);

        // Armure : règle distincte (60 % + 40 %/(niveau+1)).
        approx(unbreaking_armor_durability_chance(1), 0.8);
        approx(unbreaking_armor_durability_chance(2), 0.6 + 0.4 / 3.0);
        approx(unbreaking_armor_durability_chance(3), 0.7);
        approx(unbreaking_armor_ignore_chance(3), 0.3);
        approx(unbreaking_armor_durability_chance(0), 1.0);

        let mut rng = 0x1234_ABCDu32;
        // Armure III : ~70 % d'usure appliquée (30 % ignorée).
        let lost_armor = unbreaking_damage_for(10_000, 3, true, &mut rng);
        assert!(
            (6900..=7100).contains(&lost_armor),
            "usure armure {lost_armor} hors de la plage attendue"
        );
    }

    #[test]
    fn amortissement_recul_explosion() {
        approx(explosion_knockback_after_dampener(1.0, 0), 1.0);
        approx(explosion_knockback_after_dampener(1.0, 1), 0.85);
        approx(explosion_knockback_after_dampener(2.0, 4), 2.0 * 0.4);
        // Niveau extrême : clamp à 0 (jamais négatif).
        approx(explosion_knockback_after_dampener(1.0, 10), 0.0);
    }

    #[test]
    fn mending_reparation() {
        assert_eq!(mending_repair(5, 1), 10);
        assert_eq!(mending_repair(1, 3), 2);
        assert_eq!(mending_repair(5, 0), 0);
        assert_eq!(mending_repair(0, 1), 0);
        assert!(mending_applies(1, 3));
        assert!(!mending_applies(1, 0));
        assert!(!mending_applies(0, 3));
    }

    // ── Minage / respiration / déplacement ─────────────────────────────────

    #[test]
    fn efficacite_et_aqua_affinite() {
        assert_eq!(efficiency_bonus(5), 26);
        assert_eq!(efficiency_bonus(0), 0);
        approx(efficiency_mining_speed(8.0, 5), 34.0); // pioche diamant
        approx(efficiency_mining_speed(1.0, 5), 1.0); // main nue : pas de bonus
        approx(efficiency_mining_speed(8.0, 0), 8.0);

        assert!(aqua_affinity(1));
        assert!(!aqua_affinity(0));
        approx(mining_speed_underwater(8.0, 0), 1.6);
        approx(mining_speed_underwater(8.0, 1), 8.0);
    }

    #[test]
    fn respiration_values() {
        // III : 75 % de chance de ne pas perdre d'air.
        approx(respiration_air_keep_chance(3), 0.75);
        approx(respiration_air_keep_chance(1), 0.5);
        approx(respiration_air_keep_chance(0), 0.0);
        // 300 ticks (15 s) de base -> 1200 ticks (60 s) au niveau III.
        assert_eq!(respiration_expected_breath_ticks(300, 3), 1200);
        assert_eq!(respiration_expected_breath_ticks(300, 1), 600);

        let mut rng = 0x0BAD_5EEDu32;
        let mut kept = 0;
        for _ in 0..10_000 {
            if respiration_tick(300, 3, &mut rng) == 300 {
                kept += 1;
            }
        }
        assert!((7300..=7700).contains(&kept), "gardes {kept} hors plage");
        // Sans respiration : toujours -1.
        assert_eq!(respiration_tick(300, 0, &mut rng), 299);
    }

    #[test]
    fn depth_strider_frost_walker_soul_speed_swift_sneak() {
        approx(depth_strider_efficiency(1), 1.0 / 3.0);
        approx(depth_strider_efficiency(2), 2.0 / 3.0);
        approx(depth_strider_efficiency(3), 1.0);
        approx(depth_strider_efficiency(9), 1.0);

        assert_eq!(frost_walker_radius(2), 4);
        assert_eq!(frost_walker_radius(0), 0);
        assert!(frost_walker_active(2, true));
        assert!(!frost_walker_active(2, false));
        assert!(!frost_walker_active(0, true));

        approx(soul_speed_multiplier(0), 1.0);
        approx(soul_speed_multiplier(1), 1.405);
        approx(soul_speed_multiplier(3), 1.615);
        approx(SOUL_SPEED_DURABILITY_CHANCE, 0.04);

        approx(swift_sneak_speed(0), 0.3);
        approx(swift_sneak_speed(3), 0.75);
        approx(swift_sneak_speed(1), 0.45);
    }

    // ── Épines / recul / feu ───────────────────────────────────────────────

    #[test]
    fn thorns_values() {
        approx(thorns_chance(3), 0.45);
        approx(thorns_chance(0), 0.0);
        let mut rng = 0x5EED_1234u32;
        for _ in 0..2000 {
            let d = thorns_damage(3, &mut rng);
            assert!((1..=4).contains(&d));
        }
        assert_eq!(thorns_damage(0, &mut rng), 0);
        assert_eq!(thorns_damage(12, &mut rng), 2);
        // Le jet de riposte suit la chance (45 % au niveau III).
        let hits = (0..10_000).filter(|_| thorns_trigger(3, &mut rng)).count();
        assert!((4300..=4700).contains(&hits), "ripostes {hits} hors plage");
    }

    #[test]
    fn thorns_post_hurt_aucun_tirage_sans_epines() {
        let mut rng = 0x1234_5678u32;
        let before = rng;
        assert!(thorns_post_hurt([0, 0], [0, 0, 0, 0], &mut rng).is_empty());
        assert_eq!(rng, before, "aucun tirage sans Épines");
    }

    #[test]
    fn thorns_post_hurt_choisit_une_piece_et_applique_le_jet() {
        // Une seule pièce : `rand_int(1)` consomme un tirage, puis le jet de
        // chance et éventuellement les dégâts. On reproduit la séquence
        // attendue avec les mêmes primitives pour vérifier l'ordre exact.
        let armor = [0, 0, 3, 0];
        let mut seed_hit = None;
        for candidate in 1..10_000u32 {
            let mut r = candidate;
            if !thorns_post_hurt([0, 0], armor, &mut r).is_empty() {
                seed_hit = Some(candidate);
                break;
            }
        }
        let seed = seed_hit.expect("au moins un déclenchement");
        let mut expected_rng = seed;
        let _pick = rand_int(&mut expected_rng, 1);
        let mut expected = Vec::new();
        if thorns_trigger(3, &mut expected_rng) {
            expected.push(ThornsProc {
                armor_slot: Some(2),
                damage: thorns_damage(3, &mut expected_rng),
            });
        }
        let mut rng = seed;
        let got = thorns_post_hurt([0, 0], armor, &mut rng);
        assert_eq!(got, expected);
        assert_eq!(rng, expected_rng);
    }

    #[test]
    fn thorns_post_hurt_plusieurs_pieces_et_mains() {
        // Deux pièces d'armure avec Épines : la pièce tirée est toujours dans
        // l'ensemble {0, 2}, et les deux emplacements sont visités dans
        // l'ordre pieds/torse (chacun fait son propre jet).
        let mut rng = 0xDEAD_BEEFu32;
        let mut seen_zero = false;
        let mut seen_two = false;
        let mut procs_total = 0usize;
        for _ in 0..4000 {
            let procs = thorns_post_hurt([0, 0], [3, 0, 3, 0], &mut rng);
            for proc in procs {
                procs_total += 1;
                match proc.armor_slot {
                    Some(0) => seen_zero = true,
                    Some(2) => seen_two = true,
                    other => panic!("pièce inattendue : {other:?}"),
                }
                assert!((1..=4).contains(&proc.damage));
            }
        }
        assert!(seen_zero && seen_two, "les deux pièces doivent être tirées");
        // Deux jets à 45 % par appel, sur 4000 appels.
        assert!((3200..=4000).contains(&procs_total), "déclenchements {procs_total}");
        // Épines uniquement sur la main principale : aucune pièce d'armure
        // n'est ciblée (`getRandomItemWith` vide) mais la riposte peut partir.
        let mut hand_hit = None;
        for candidate in 1..10_000u32 {
            let mut r = candidate;
            let procs = thorns_post_hurt([3, 0], [0, 0, 0, 0], &mut r);
            if !procs.is_empty() {
                hand_hit = Some((procs, r));
                break;
            }
        }
        let (procs, _) = hand_hit.expect("Épines en main déclenche");
        assert_eq!(procs[0].armor_slot, None);
        // Niveau > 10 : dégâts fixes sans tirage supplémentaire.
        let mut seed_12 = None;
        for candidate in 1..10_000u32 {
            let mut r = candidate;
            if !thorns_post_hurt([0, 0], [12, 0, 0, 0], &mut r).is_empty() {
                seed_12 = Some(candidate);
                break;
            }
        }
        let mut rng = seed_12.expect("niveau 12 : au moins un déclenchement");
        let mut expected_rng = rng;
        let _pick = rand_int(&mut expected_rng, 1);
        assert!(thorns_trigger(12, &mut expected_rng));
        let procs = thorns_post_hurt([0, 0], [12, 0, 0, 0], &mut rng);
        assert_eq!(rng, expected_rng, "niveau > 10 : pas de tirage de dégâts");
        assert_eq!(procs.first().map(|p| p.damage), Some(2));
    }

    #[test]
    fn knockback_et_fire_aspect() {
        approx(knockback_strength(2), 1.0);
        approx(knockback_strength(1), 0.5);
        assert_eq!(knockback_strength(0), 0.0);
        assert_eq!(fire_aspect_ticks(2), 160);
        assert_eq!(fire_aspect_seconds(2), 8);
        assert_eq!(fire_aspect_ticks(0), 0);
    }

    // ── Sources d'entrée ───────────────────────────────────────────────────

    #[test]
    fn item_meta_et_paires_donnent_les_memes_resultats() {
        let meta = meta_with(&[
            ("sharpness", 5),
            ("protection", 4),
            ("unbreaking", 3),
            ("efficiency", 5),
        ]);
        let vec_pairs = pairs(&[
            ("sharpness", 5),
            ("protection", 4),
            ("unbreaking", 3),
            ("efficiency", 5),
        ]);
        let array_pairs = [
            ("minecraft:sharpness", 5),
            ("protection", 4),
            ("unbreaking", 3),
            ("efficiency", 5),
        ];

        fn verifie_source<S: EnchantSource + ?Sized>(src: &S) {
            assert_eq!(level_of(src, "sharpness"), 5);
            assert_eq!(level_of(src, "minecraft:sharpness"), 5);
            assert_eq!(level_of(src, "protection"), 4);
            assert_eq!(level_of(src, "inconnu"), 0);
            assert_eq!(sharpness_bonus(level_of(src, "sharpness")), 3.0);
            assert_eq!(efficiency_bonus(level_of(src, "efficiency")), 26);
        }
        verifie_source(&meta);
        verifie_source(&vec_pairs);
        verifie_source(&array_pairs[..]);

        assert_eq!(epf_for(&meta, DamageType::Generic), 4);
        assert_eq!(
            epf_for(&vec_pairs, DamageType::Generic),
            epf_for(&meta, DamageType::Generic)
        );
    }

    #[test]
    fn epf_somme_par_piece() {
        // Cas typique : casque Protection IV, plastron Feu IV, jambières
        // Protection IV, bottes Chute IV.
        let helmet = meta_with(&[("protection", 4)]);
        let chest = meta_with(&[("fire_protection", 4)]);
        let legs = meta_with(&[("protection", 4)]);
        let boots = meta_with(&[("feather_falling", 4)]);
        let pieces = [helmet, chest, legs, boots];

        assert_eq!(total_epf(&pieces, DamageType::Generic), 8);
        assert_eq!(total_epf(&pieces, DamageType::Fire), 16);
        assert_eq!(total_epf(&pieces, DamageType::Fall), 20);
        assert_eq!(capped_epf(total_epf(&pieces, DamageType::Fall)), 20);
    }
}
