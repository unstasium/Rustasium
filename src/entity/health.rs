// entity/health.rs — État de survie du joueur : PV, invulnérabilité, faim.
//
// Le moteur n'avait aucune vie joueur en P5a (`/kill` passe directement par
// l'écran de mort `death.rs`). Ce module fournit le type partagé
// [`PlayerHealth`], stocké dans un champ `App` par l'appelant (main.rs), puis
// branché sur les dégâts renvoyés par `App::update_mobs` :
//
// ```ignore
// // main.rs (champ App) :
// player_health: entity::PlayerHealth,
//
// // app/frame.rs, dans la boucle à tick fixe (après `update_physics`) :
// if let Some(dmg) = self.update_mobs() {
//     self.player_health.apply_damage(dmg);
// }
// // Faim + régénération Vanilla (`FoodData.tick`) :
// self.player_health.tick_survival(difficulty, natural_regen, can_starve);
// if self.player_health.is_dead() && !self.dead {
//     self.dead = true;            // écran de mort existant (`death.rs`)
//     // … (mêmes effets que `/kill`)
// }
// ```
//
// Et sur le respawn (`App::respawn_player`) : `self.player_health.reset()`.
//
// Règles (Vanilla `LivingEntity.hurt` + `FoodData.java` / `Player.java`) :
//   - PV max 20 (10 cœurs) ;
//   - invulnérabilité de `HURT_INVULNERABILITY_TICKS` (10) ticks après un
//     coup : les dégâts suivants pendant la fenêtre sont ignorés (la consigne
//     P5b fixe 10 ticks ; Vanilla `invulnerableTime` en pose 20) ;
//   - **aucune régénération autonome** : la régénération naturelle passe
//     désormais par [`FoodData`] (`tick_survival` → `FoodData.tick`) — régén
//     rapide si saturation > 0 et faim ≥ 20 (1 PV / 10 ticks), lente si faim
//     ≥ 18 (1 PV / 80 ticks), famine si faim ≤ 0 (1 dégât / 80 ticks), règle
//     `naturalRegeneration` respectée par l'appelant ;
//   - mort à PV ≤ 0 (`is_dead`), pas de valeurs négatives.
//
// [`FoodData`]: crate::entity::hunger::FoodData

use crate::entity::breath::Breath;
use crate::entity::effect::{ActiveEffect, ActiveEffects};
use crate::entity::enchant_effects::{final_damage, DamageType};
use crate::entity::hunger::{
    Difficulty, FoodData, FoodProperties, FoodTickOutcome, ItemUse, EXHAUSTION_DAMAGE,
    PEACEFUL_HEAL_INTERVAL,
};

/// Points de vie maximaux du joueur (`Player.MAX_HEALTH`).
pub const PLAYER_MAX_HEALTH: f32 = 20.0;
/// Invulnérabilité après un coup (ticks) — consigne P5b (Vanilla : 20).
pub const HURT_INVULNERABILITY_TICKS: i32 = 10;

// ── Exhaustion par source de dégâts (`DamageTypes.java`, 2e argument de
// `new DamageType(nom, foodExhaustion, …)`) ──────────────────────────────────
/// `in_fire` (DamageTypes.java l.55 : 0,1).
pub const EXHAUSTION_IN_FIRE: f32 = 0.1;
/// `on_fire` (l.57 : 0,0).
pub const EXHAUSTION_ON_FIRE: f32 = 0.0;
/// `lava` (l.58 : 0,1).
pub const EXHAUSTION_LAVA: f32 = 0.1;
/// `drown` (l.62 : 0,0).
pub const EXHAUSTION_DROWN: f32 = 0.0;
/// `cactus` (l.64 : 0,1).
pub const EXHAUSTION_CACTUS: f32 = 0.1;
/// `fall` (l.65 : 0,0).
pub const EXHAUSTION_FALL: f32 = 0.0;
/// `out_of_world` (l.67 : 0,0).
pub const EXHAUSTION_OUT_OF_WORLD: f32 = 0.0;

// ── Feu (`Entity.remainingFireTicks` / `Player.getFireImmuneTicks`) ──────────
/// `Player.getFireImmuneTicks` (Player.java l.417) : 20 (contre 1 par défaut).
/// Le compteur est initialisé à `-getFireImmuneTicks()` (`Entity.java` l.188)
/// et remis à cette valeur à l'extinction.
pub const FIRE_IMMUNE_TICKS: i32 = 20;
/// `Entity.baseTick` (l.449) : dégât `on_fire` quand `remainingFireTicks % 20 == 0`.
pub const ON_FIRE_DAMAGE_INTERVAL: i32 = 20;
/// Dégâts de `on_fire` (`hurt(damageSources().onFire(), 1.0F)`).
pub const ON_FIRE_DAMAGE: f32 = 1.0;
/// `BaseFireBlock.entityInside` : brûlure d'un bloc de feu (in_fire).
pub const IN_FIRE_DAMAGE: f32 = 1.0;
/// `Entity.lavaHurt` : 4,0 dégâts `lava` + `setSecondsOnFire(15)` (15 s = 300 ticks).
pub const LAVA_DAMAGE: f32 = 4.0;
pub const LAVA_FIRE_SECONDS: i32 = 15;
/// `BaseFireBlock.entityInside` : `setSecondsOnFire(8)` à la 1re brûlure.
pub const FIRE_BLOCK_SECONDS: i32 = 8;
/// `CactusBlock.entityInside` : 1,0 dégât `cactus`.
pub const CACTUS_DAMAGE: f32 = 1.0;
/// `MagmaBlock.stepOn` : 1,0 dégât `hot_floor`.
pub const MAGMA_DAMAGE: f32 = 1.0;
/// `hot_floor` (`DamageTypes.java` : 0,1 d'exhaustion).
pub const EXHAUSTION_HOT_FLOOR: f32 = 0.1;
/// `SweetBerryBushBlock.HURT_SPEED_THRESHOLD` (l.30) : déplacement
/// horizontal minimal par tick (0,003) pour être piqué par un buisson mûr.
pub const SWEET_BERRY_BUSH_HURT_SPEED_THRESHOLD: f32 = 0.003;
/// `SweetBerryBushBlock.entityInside` : 1,0 dégât `sweet_berry_bush`.
pub const SWEET_BERRY_BUSH_DAMAGE: f32 = 1.0;
/// `sweet_berry_bush` (`DamageTypes.java` l.73 : 0,1 d'exhaustion).
pub const EXHAUSTION_SWEET_BERRY_BUSH: f32 = 0.1;
/// `LivingEntity.baseTick` (l.342-343) : 1,0 dégât `in_wall`.
pub const IN_WALL_DAMAGE: f32 = 1.0;
/// `LivingEntity.pushEntities` (l.2639) : 6,0 dégâts `cramming`.
pub const CRAMMING_DAMAGE: f32 = 6.0;
/// `LivingEntity.pushEntities` : un tirage sur 4 (`random.nextInt(4) == 0`).
pub const CRAMMING_CHANCE_DENOMINATOR: u32 = 4;
/// `LivingEntity.onBelowWorld` (`getY() < minBuildHeight − 64`) : 4,0 dégâts
/// `out_of_world` — source `BYPASSES_ARMOR` (et `BYPASSES_INVULNERABILITY`).
pub const OUT_OF_WORLD_DAMAGE: f32 = 4.0;
/// Marge sous `minBuildHeight` du vide (`Entity.checkBelowWorld` : −64).
pub const VOID_DEPTH: i32 = 64;

// ── Effets de statut (1.20.1) ────────────────────────────────────────────────
/// Identifiants de registre des effets qui touchent la survie.
pub const POISON_EFFECT: &str = "minecraft:poison";
pub const WITHER_EFFECT: &str = "minecraft:wither";
pub const REGENERATION_EFFECT: &str = "minecraft:regeneration";
pub const WATER_BREATHING_EFFECT: &str = "minecraft:water_breathing";
/// `minecraft:conduit_power` : confère aussi la respiration aquatique
/// (`MobEffectUtil.hasWaterBreathing`).
pub const CONDUIT_POWER_EFFECT: &str = "minecraft:conduit_power";
pub const FIRE_RESISTANCE_EFFECT: &str = "minecraft:fire_resistance";
pub const ABSORPTION_EFFECT: &str = "minecraft:absorption";

// ── Totem d'immortalité (`LivingEntity.checkTotemDeathProtection`) ──────────
//
// `LivingEntity.java` l.1216-1220 : PV remis à 1, tous les effets dissipés,
// puis Régénération II 900 ticks, Absorption II 100 ticks et Résistance au feu
// 800 ticks. `AbsoptionMobEffect.addAttributeModifiers` ajoute
// `4 × (amplificateur + 1)` points d'absorption, soit 8 pour le niveau II.
pub const TOTEM_HEALTH: f32 = 1.0;
pub const TOTEM_REGENERATION_DURATION: i32 = 900;
pub const TOTEM_REGENERATION_AMPLIFIER: i32 = 1;
pub const TOTEM_ABSORPTION_DURATION: i32 = 100;
pub const TOTEM_ABSORPTION_AMPLIFIER: i32 = 1;
pub const TOTEM_FIRE_RESISTANCE_DURATION: i32 = 800;
pub const TOTEM_FIRE_RESISTANCE_AMPLIFIER: i32 = 0;

/// `AbsoptionMobEffect` : points d'absorption d'un niveau (`4 × (amp + 1)`).
pub fn absorption_health(amplifier: i32) -> f32 {
    4.0 * (amplifier.max(0) + 1) as f32
}

// ── Bouclier (`ShieldItem` / `LivingEntity.isBlocking`) ─────────────────────
/// `ShieldItem.EFFECTIVE_BLOCK_DELAY` : le blocage n'est effectif qu'après
/// 5 ticks d'utilisation (`LivingEntity.isBlocking`, l.3001-3008).
pub const SHIELD_EFFECTIVE_BLOCK_DELAY: i32 = 5;
/// `ShieldItem.MINIMUM_DURABILITY_DAMAGE` : sous 3 dégâts, aucune durabilité
/// n'est retirée (`Player.hurtCurrentlyUsedShield`, l.857-869).
pub const SHIELD_MINIMUM_DURABILITY_DAMAGE: f32 = 3.0;
/// `Player.disableShield` : cooldown de 100 ticks (`ItemCooldowns`).
pub const SHIELD_DISABLE_COOLDOWN: i32 = 100;
/// `Items.SHIELD` : `durability(336)`.
pub const SHIELD_MAX_DAMAGE: u16 = 336;
/// `Items.ELYTRA` : `durability(432)` (`Items.java` l.756).
pub const ELYTRA_MAX_DAMAGE: u16 = 432;

/// `ElytraItem.isFlyEnabled` (l.18) : `damage < maxDamage − 1`. La dernière
/// unité de durabilité ne permet donc plus de planer (Vanilla réserve le
/// point qui ferait casser l'item en vol).
pub fn elytra_is_fly_enabled(damage: u16) -> bool {
    damage < ELYTRA_MAX_DAMAGE - 1
}

impl PlayerHealth {
    /// `Player.getUseItem().is(Items.SHIELD)` : l'item en cours d'utilisation
    /// est un bouclier (main principale, cf. `App::try_use_item`).
    pub fn is_using_shield(&self) -> bool {
        self.use_item.is_some_and(|u| {
            u.is_item && crate::minecraft_data::item_name_by_id(u.item_id as u32) == Some("shield")
        })
    }

    /// `LivingEntity.isBlocking` (l.3001-3008) : bouclier utilisé depuis au
    /// moins `SHIELD_EFFECTIVE_BLOCK_DELAY` ticks
    /// (`getUseDuration - useItemRemaining >= 5`).
    pub fn is_blocking(&self) -> bool {
        self.use_item.is_some_and(|u| {
            u.is_item
                && crate::minecraft_data::item_name_by_id(u.item_id as u32) == Some("shield")
                && u.duration - u.remaining >= SHIELD_EFFECTIVE_BLOCK_DELAY
        })
    }

    /// `LivingEntity.isDamageSourceBlocked` (l.1245-1264) : source non
    /// `BYPASSES_SHIELD`, joueur en blocage, et source dans l'hémisphère avant.
    ///
    /// Java calcule `vec31 = source.vectorTo(position).normalize()`, met
    /// `y = 0` **sans renormaliser**, puis exige `vec31.dot(view) < 0`. Le
    /// vecteur `view` est `getViewVector(1.0F)` (3D, tangage compris). Une
    /// source exactement à 90° du regard (`dot == 0`) n'est donc **pas**
    /// bloquée.
    pub fn is_damage_source_blocked(
        &self,
        source_position: [f32; 3],
        entity_position: [f32; 3],
        view: [f32; 3],
        bypasses_shield: bool,
    ) -> bool {
        if bypasses_shield || !self.is_blocking() {
            return false;
        }
        let mut dx = entity_position[0] - source_position[0];
        let mut dy = entity_position[1] - source_position[1];
        let mut dz = entity_position[2] - source_position[2];
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if len <= 1.0e-6 {
            return false;
        }
        dx /= len;
        dy /= len;
        dz /= len;
        // `new Vec3(vec31.x, 0.0, vec31.z)` : y retiré, pas de renormalisation.
        let _ = dy;
        dx * view[0] + dz * view[2] < 0.0
    }

    /// `Player.hurtCurrentlyUsedShield` : `1 + floor(damage)` points de
    /// durabilité, uniquement si `damage >= 3.0`. Retourne 0 sinon.
    pub fn shield_durability_loss(damage: f32) -> u16 {
        if damage >= SHIELD_MINIMUM_DURABILITY_DAMAGE {
            1 + damage.floor() as u16
        } else {
            0
        }
    }
}

/// Effets appliqués par le totem, dans l'ordre Vanilla
/// (`LivingEntity.checkTotemDeathProtection`, l.1218-1220).
pub fn totem_effects() -> [ActiveEffect; 3] {
    let effect = |id: &str, duration: i32, amplifier: i32| ActiveEffect {
        id: id.to_string(),
        amplifier,
        duration,
        ambient: false,
        show_particles: true,
        show_icon: true,
    };
    [
        effect(
            REGENERATION_EFFECT,
            TOTEM_REGENERATION_DURATION,
            TOTEM_REGENERATION_AMPLIFIER,
        ),
        effect(
            ABSORPTION_EFFECT,
            TOTEM_ABSORPTION_DURATION,
            TOTEM_ABSORPTION_AMPLIFIER,
        ),
        effect(
            FIRE_RESISTANCE_EFFECT,
            TOTEM_FIRE_RESISTANCE_DURATION,
            TOTEM_FIRE_RESISTANCE_AMPLIFIER,
        ),
    ]
}

/// Intervalle de base de Poison (`MobEffectPoison.isDurationEffectTick` : 25).
pub const POISON_BASE_INTERVAL: i32 = 25;
/// Intervalle de base de Wither (`MobEffectWither.isDurationEffectTick` : 40).
pub const WITHER_BASE_INTERVAL: i32 = 40;
/// Intervalle de base de Régénération
/// (`MobEffectRegeneration.isDurationEffectTick` : 50).
pub const REGENERATION_BASE_INTERVAL: i32 = 50;
/// Dégâts/soin d'un déclenchement d'effet (1 demi-cœur, `1.0F`).
pub const EFFECT_DAMAGE: f32 = 1.0;

/// `isDurationEffectTick` : `base >> amplifier`. Un résultat `0` signifie
/// « à chaque tick » (Vanilla : `i > 0 ? duration % i == 0 : true`).
pub fn effect_interval(base: i32, amplifier: i32) -> i32 {
    let amplifier = amplifier.max(0);
    // Un décalage ≥ 31 déborde en Rust ; `base >> 31` vaut déjà 0 pour 25/40/50.
    if amplifier >= i32::BITS as i32 - 1 {
        0
    } else {
        base >> amplifier
    }
}

/// Intervalle de Poison : `25 >> amplifier`.
pub fn poison_interval(amplifier: i32) -> i32 {
    effect_interval(POISON_BASE_INTERVAL, amplifier)
}

/// Intervalle de Wither : `40 >> amplifier`.
pub fn wither_interval(amplifier: i32) -> i32 {
    effect_interval(WITHER_BASE_INTERVAL, amplifier)
}

/// Intervalle de Régénération : `50 >> amplifier`.
pub fn regeneration_interval(amplifier: i32) -> i32 {
    effect_interval(REGENERATION_BASE_INTERVAL, amplifier)
}

/// `MobEffectUtil.hasWaterBreathing` : Water Breathing **ou** Conduit Power.
pub fn has_water_breathing(effects: &ActiveEffects) -> bool {
    effects.get(WATER_BREATHING_EFFECT).is_some() || effects.get(CONDUIT_POWER_EFFECT).is_some()
}

/// `LivingEntity.isInvulnerableTo` : Fire Resistance annule les dégâts
/// portant le tag `DamageTypeTags.IS_FIRE` (`in_fire`, `on_fire`, `lava`,
/// `hot_floor`).
pub fn has_fire_resistance(effects: &ActiveEffects) -> bool {
    effects.get(FIRE_RESISTANCE_EFFECT).is_some()
}

/// Compteurs d'intervalle des effets à déclenchement périodique (Poison,
/// Wither, Régénération).
///
/// Vanilla teste `duration % (base >> amplifier) == 0` sur la durée restante de
/// l'instance ; le moteur ne conserve pas cette durée dans un compteur par
/// effet, donc un compteur local avance d'un tick tant que l'effet est actif
/// (et retombe à 0 dès qu'il disparaît). Le premier déclenchement arrive donc
/// après un intervalle complet, ce qui est déterministe et testable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectTimers {
    poison: i32,
    wither: i32,
    regeneration: i32,
}

impl EffectTimers {
    /// Compteurs à zéro.
    pub fn new() -> Self {
        Self::default()
    }

    /// Avance un compteur et indique si l'effet doit se déclencher ce tick.
    /// `None` (effet absent) remet le compteur à zéro.
    fn advance(counter: &mut i32, amplifier: Option<i32>, base: i32) -> bool {
        let Some(amplifier) = amplifier else {
            *counter = 0;
            return false;
        };
        let interval = effect_interval(base, amplifier);
        *counter = counter.saturating_add(1);
        if interval == 0 || *counter >= interval {
            *counter = 0;
            true
        } else {
            false
        }
    }
}

/// État de survie du joueur : PV + invulnérabilité + faim + consommation.
///
/// La **faim** (`FoodData.java`) est embarquée ici : `App` ne détient qu'un
/// seul champ de survie (`player_health`), donc PV et faim restent solidaires
/// (respawn, mort, tests de l'app). La consommation en cours
/// (`LivingEntity.useItem`) est pilotée par `app/gameplay.rs`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerHealth {
    /// Points de vie restants (0 = mort).
    pub health: f32,
    /// `Attributes.MAX_HEALTH` : 20 + `4 × (amp + 1)` avec Health Boost.
    pub max_health: f32,
    /// Valeur de **base** de l'attribut `MAX_HEALTH` (20 par défaut ; modifiée
    /// par `/attribute` ou le NBT `Attributes`), avant le bonus de Health
    /// Boost (`4 × (amp + 1)`).
    pub max_health_base: f32,
    /// Multiplicateur de Résistance (`MobEffectDamageResistance`,
    /// `LivingEntity.getDamageAfterMagicAbsorb`) appliqué aux dégâts.
    pub resistance_multiplier: f32,
    /// Ticks d'invulnérabilité restants (dégâts ignorés).
    pub invulnerable: i32,
    /// Faim, saturation et exhaustion (`FoodData.java`, port exact).
    pub food: FoodData,
    /// Consommation en cours (`LivingEntity.useItem`), `None` sinon.
    pub use_item: Option<ItemUse>,
    /// `ItemCooldowns` du bouclier (`Player.disableShield`, 100 ticks) : le
    /// clic droit ne peut pas relancer le blocage tant qu'il est actif.
    pub shield_cooldown: i32,
    /// `ItemCooldowns` génériques (perle de l'Ender, fruit du chorus : 20
    /// ticks) : `(id d'item, ticks restants)`, 4 emplacements suffisent aux
    /// objets à cooldown Vanilla.
    pub item_cooldowns: [(u16, i32); 4],
    /// Air/bulles (`Entity.getAirSupply`, 300 au départ) + drapeau des yeux
    /// dans l'eau pour le HUD (`entity::breath`).
    pub breath: Breath,
    /// `Entity.remainingFireTicks` : ticks de feu restants ; négatif = éteint
    /// (remis à `-FIRE_IMMUNE_TICKS` = -20, cf. `Entity.baseTick`).
    pub fire_ticks: i32,
    /// Compteurs d'intervalle Poison / Wither / Régénération.
    pub effect_timers: EffectTimers,
    /// `LivingEntity.absorptionAmount` : points d'absorption restants
    /// (`AbsoptionMobEffect` : `4 × (amplificateur + 1)`). Ils encaissent les
    /// dégâts **avant** les PV (`LivingEntity.actuallyHurt`, l.1588-1602).
    pub absorption: f32,
    /// Amplificateur d'Absorption dont le modificateur a déjà été appliqué
    /// (`AbsoptionMobEffect.add/removeAttributeModifiers`). `None` = aucun
    /// modificateur en cours ; un rafraîchissement du même niveau ne recharge
    /// pas les points consommés.
    absorption_effect_amplifier: Option<i32>,
    /// Dernière touche appliquée porte-t-elle `BYPASSES_INVULNERABILITY`
    /// (`fell_out_of_world`, `generic_kill` du `/kill`) ? Ces dégâts ignorent
    /// le totem (`LivingEntity.checkTotemDeathProtection`, l.1195).
    pub last_damage_bypasses_invulnerability: bool,
    /// Points d'armure du dernier tick (`Inventory.armor_points`), contexte
    /// pour les dégâts appliqués hors de `app/gameplay` (mobs, projectiles).
    pub armor_points: f32,
    /// Robustesse du dernier tick (`Inventory.armor_toughness`).
    pub armor_toughness: f32,
    /// EPF par famille de dégâts, indexé par [`DamageType::index`] — recopié
    /// depuis les métadonnées des pièces d'armure à chaque tick.
    pub protection_epf: [i32; 6],
    /// Niveau total de Protection contre le feu (`ProtectionEnchantment
    /// .getFireAfterDampener`) lu sur l'armure : réduit la durée
    /// d'embrasement de `15 % × niveau` (`setSecondsOnFire`).
    pub fire_protection_level: i32,
    /// Compteur monotone de coups **effectivement encaissés** (incrémenté par
    /// `apply_damage_inner`). Permet à la caméra (`PlayerPhysics::sync_hurt`)
    /// de déclencher `LivingEntity.hurtTime` au bon tick.
    pub hurt_events: u64,
    /// Dernière source de dégâts **effectivement encaissés** (`CombatTracker`
    /// côté joueur local, miroir de la dernière `CombatEntry`).
    /// Transitoire, comme Vanilla.
    pub last_damage_source: crate::entity::damage_source::DamageSource,
    /// `CombatTracker` complet (liste des `CombatEntry`, `getMostSignificantFall`,
    /// messages `death.fell.*`).
    pub combat_tracker: crate::entity::damage_source::CombatTracker,
    /// `FallLocation.getCurrentFallLocation(mob)` courant, mis à jour par
    /// `app::gameplay::update_environment` à partir du dernier bloc grimpable
    /// (`lastClimbablePos`) ou de l'eau.
    pub combat_fall_location: Option<&'static str>,
    /// `Entity.fallDistance` courant capturé pour les `CombatEntry`.
    pub combat_fall_distance: f32,
    /// Dégâts réellement encaissés (`f1` de `actuallyHurt`) de la dernière
    /// touche appliquée, consommés par `record_damage_source`.
    pub last_damage_amount: f32,
    /// `LivingEntity.DATA_ARROW_COUNT_ID` : flèches plantées visibles
    /// (`ArrowLayer`, `StuckInBodyLayer`). Transitoire comme Vanilla (non
    /// persisté dans `player.json`/NBT) ; incrémenté par `AbstractArrow`
    /// quand une flèche (hors Trident) touche sans percer.
    pub arrow_count: i32,
    /// `LivingEntity.removeArrowTime` : compte à rebours avant de retirer une
    /// flèche plantée (`20 × (30 − arrow_count)` ticks, `LivingEntity.tick`).
    pub remove_arrow_time: i32,
    /// `LivingEntity.DATA_STINGER_COUNT_ID` : dards d'abeille plantés
    /// (`BeeStingerLayer`), incrémenté par `Bee.doHurtTarget`.
    pub stinger_count: i32,
    /// `LivingEntity.removeStingerTime` : compte à rebours avant de retirer un
    /// dard (`20 × (30 − stinger_count)` ticks, `LivingEntity.tick`).
    pub remove_stinger_time: i32,
}

impl Default for PlayerHealth {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerHealth {
    /// Joueur neuf : 20 PV, faim 20 / saturation 5, air plein, aucun état.
    pub fn new() -> Self {
        Self {
            health: PLAYER_MAX_HEALTH,
            max_health: PLAYER_MAX_HEALTH,
            max_health_base: PLAYER_MAX_HEALTH,
            resistance_multiplier: 1.0,
            invulnerable: 0,
            food: FoodData::new(),
            use_item: None,
            shield_cooldown: 0,
            item_cooldowns: [(0, 0); 4],
            breath: Breath::new(),
            fire_ticks: -FIRE_IMMUNE_TICKS,
            effect_timers: EffectTimers::new(),
            absorption: 0.0,
            absorption_effect_amplifier: None,
            last_damage_bypasses_invulnerability: false,
            armor_points: 0.0,
            armor_toughness: 0.0,
            protection_epf: [0; 6],
            fire_protection_level: 0,
            hurt_events: 0,
            last_damage_source: crate::entity::damage_source::DamageSource::default(),
            combat_tracker: crate::entity::damage_source::CombatTracker::new(),
            combat_fall_location: None,
            combat_fall_distance: 0.0,
            last_damage_amount: 0.0,
            arrow_count: 0,
            remove_arrow_time: 0,
            stinger_count: 0,
            remove_stinger_time: 0,
        }
    }

    /// Met à jour la localisation et la distance de chute capturées par le
    /// prochain `CombatTracker.recordDamage` (`FallLocation` +
    /// `mob.fallDistance`), appelé une fois par tick avec l'état du joueur.
    pub fn set_combat_fall_state(&mut self, fall_location: Option<&'static str>, fall_distance: f32) {
        self.combat_fall_location = fall_location;
        self.combat_fall_distance = fall_distance.max(0.0);
    }

    /// Enregistre la source d'un coup effectivement appliqué (équivalent
    /// `CombatTracker.recordDamage` avec les dégâts réellement encaissés).
    pub fn record_damage_source(
        &mut self,
        source: crate::entity::damage_source::DamageSource,
    ) {
        let fall_location = source.fall_location.or(self.combat_fall_location);
        let fall_distance = if source.fall_distance > 0.0 {
            source.fall_distance
        } else {
            self.combat_fall_distance
        };
        self.last_damage_source = source;
        let alive = !self.is_dead();
        self.combat_tracker.record_damage_with_status(
            source,
            self.last_damage_amount,
            fall_location,
            fall_distance,
            alive,
        );
        self.last_damage_amount = 0.0;
    }

    /// `LivingEntity.baseTick` : `getCombatTracker().recheckStatus()` toutes
    /// les 20 ticks (`tickCount % 20 == 0`), avec l'horloge de jeu courante.
    /// Purge le journal de combat après 100 ticks sans dégâts (300 en combat)
    /// ou dès que le joueur est mort (`!isAlive`).
    pub fn tick_combat_tracker(&mut self, tick_count: i32) {
        self.combat_tracker.set_tick_count(tick_count);
        if tick_count % 20 == 0 {
            self.combat_tracker.recheck_status(!self.is_dead());
        }
    }

    /// Variante de [`Self::apply_damage`] qui n'enregistre la source que si
    /// les dégâts ont réellement été appliqués (invulnérabilité/i-frames).
    pub fn apply_damage_sourced(
        &mut self,
        amount: f32,
        source: crate::entity::damage_source::DamageSource,
    ) -> bool {
        let applied = self.apply_damage(amount);
        if applied {
            self.record_damage_source(source);
        }
        applied
    }

    /// Recopie le contexte d'armure du tick (`Inventory`) : points, robustesse
    /// et EPF des six familles. Appelé par `app::gameplay::update_environment`
    /// avant les dégâts, pour que les coups de mobs/projectiles (appliqués par
    /// `app/frame.rs` via [`Self::apply_damage`]) bénéficient de l'armure et
    /// des protections.
    pub fn set_armor_context(&mut self, points: f32, toughness: f32, epf: [i32; 6]) {
        self.armor_points = points.max(0.0);
        self.armor_toughness = toughness.max(0.0);
        self.protection_epf = epf;
    }

    /// `LivingEntity.getMaxHealth` : PV maximaux courants (Health Boost).
    pub fn max_health(&self) -> f32 {
        self.max_health.max(1.0)
    }

    /// Met à jour la base de `MAX_HEALTH` (attribut joueur) sans toucher aux
    /// PV courants ; le maximum effectif est recalculé par
    /// [`Self::tick_effects`] / `App::sync_player_max_health`.
    pub fn set_max_health_base(&mut self, base: f32) {
        self.max_health_base = base;
    }

    /// Met à jour `Attributes.MAX_HEALTH` (Health Boost) et borne les PV
    /// courants (`HealthBoostMobEffect.removeAttributeModifiers` : si les PV
    /// dépassent le nouveau maximum, ils sont ramenés au maximum).
    pub fn set_max_health(&mut self, max_health: f32) {
        self.max_health = max_health.max(1.0);
        if self.health > self.max_health {
            self.health = self.max_health;
        }
    }

    /// Multiplicateur de dégâts de l'effet Résistance.
    pub fn set_resistance_multiplier(&mut self, multiplier: f32) {
        self.resistance_multiplier = multiplier.clamp(0.0, 1.0);
    }

    /// EPF stocké pour une famille de dégâts.
    pub fn epf(&self, damage_type: DamageType) -> i32 {
        self.protection_epf[damage_type.index()]
    }

    /// Niveau total de Protection au feu de l'armure (contexte du tick).
    pub fn set_fire_protection_level(&mut self, level: i32) {
        self.fire_protection_level = level.max(0);
    }

    /// `ItemCooldowns.isOnCooldown` : ticks restants pour l'item `item_id`.
    pub fn item_cooldown(&self, item_id: u16) -> i32 {
        if item_id == 0 {
            return 0;
        }
        self.item_cooldowns
            .iter()
            .find(|(id, ticks)| *id == item_id && *ticks > 0)
            .map_or(0, |(_, ticks)| *ticks)
    }

    /// `ItemCooldowns.addCooldown(item, ticks)`.
    pub fn add_item_cooldown(&mut self, item_id: u16, ticks: i32) {
        if item_id == 0 || ticks <= 0 {
            return;
        }
        if let Some(entry) = self
            .item_cooldowns
            .iter_mut()
            .find(|(id, _)| *id == item_id || *id == 0)
        {
            *entry = (item_id, ticks);
            return;
        }
        // Table pleine : remplace l'entrée au temps restant le plus court.
        let idx = self
            .item_cooldowns
            .iter()
            .enumerate()
            .min_by_key(|(_, (_, remaining))| *remaining)
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.item_cooldowns[idx] = (item_id, ticks);
    }

    /// `ItemCooldowns.tick` : décrémente les cooldowns et libère les entrées
    /// échues.
    pub fn tick_item_cooldowns(&mut self) {
        for entry in &mut self.item_cooldowns {
            if entry.1 > 0 {
                entry.1 -= 1;
                if entry.1 == 0 {
                    *entry = (0, 0);
                }
            }
        }
    }

    /// Test : cooldown actif pour `item_id`.
    pub fn is_item_on_cooldown(&self, item_id: u16) -> bool {
        self.item_cooldown(item_id) > 0
    }

    /// Applique des dégâts (ignorés si invulnérable, mort ou nuls/négatifs).
    /// Retourne vrai si les dégâts ont été appliqués.
    ///
    /// Le contexte d'armure du dernier tick ([`Self::set_armor_context`]) est
    /// appliqué : formule Vanilla armure/toughness puis EPF « Protection »
    /// générique. C'est le chemin des coups de mobs et projectiles
    /// (`app/frame.rs`), qui ne connaissent pas l'inventaire.
    ///
    /// Comme `Player.actuallyHurt` (l.896), des dégâts appliqués ajoutent
    /// l'exhaustion de la source (`DamageTypes.MOB_ATTACK` : 0,1).
    pub fn apply_damage(&mut self, amount: f32) -> bool {
        let reduced = self.damage_after_context(amount, DamageType::Generic);
        self.apply_damage_inner(reduced, EXHAUSTION_DAMAGE)
    }

    /// Dégâts d'une famille précise avec le contexte d'armure stocké
    /// (environnement typé : feu, chute, explosion, projectile).
    pub fn apply_damage_typed(
        &mut self,
        amount: f32,
        damage_type: DamageType,
        exhaustion: f32,
    ) -> bool {
        let reduced = self.damage_after_context(amount, damage_type);
        self.apply_damage_inner(reduced, exhaustion)
    }

    fn damage_after_context(&self, amount: f32, damage_type: DamageType) -> f32 {
        let epf = self.epf(damage_type);
        if self.armor_points > 0.0 || epf > 0 {
            final_damage(amount, self.armor_points, self.armor_toughness, epf)
        } else {
            // Aucun contexte : comportement historique (pas d'armure connue).
            amount
        }
    }

    /// Dégâts de **famine** (`DamageSource.starve`, `DamageTypes.java` l.63 :
    /// exhaustion 0.0 — pas d'auto-entretien de la faim).
    pub fn apply_starvation(&mut self, amount: f32) -> bool {
        let applied = self.apply_damage_inner(amount, 0.0);
        if applied {
            self.record_damage_source(crate::entity::damage_source::DamageSource::new(
                crate::entity::damage_source::DamageCause::Starve,
            ));
        }
        applied
    }

    /// Dégâts **avec armure** : `LivingEntity.getDamageAfterArmorAbsorb`
    /// (l.1543) → `CombatRules.getDamageAfterAbsorb(damage, armure, toughness)`
    /// puis `apply_damage_inner` (exhaustion de la source).
    ///
    /// L'appelant applique ensuite la **durabilité** d'armure si la touche est
    /// passée (`Inventory.hurtArmor`, cf. [`armor_durability_damage`]) — comme
    /// `actuallyHurt` qui n'est atteint que si `hurt` n'est pas bloqué.
    pub fn apply_damage_armored(
        &mut self,
        amount: f32,
        exhaustion: f32,
        armor_points: f32,
        armor_toughness: f32,
    ) -> bool {
        let epf = self.epf(DamageType::Generic);
        self.apply_damage_armored_epf(amount, exhaustion, armor_points, armor_toughness, epf)
    }

    /// Dégâts avec armure **et** EPF explicite : `final_damage`
    /// (armure/toughness puis absorption magique `EPF / 25`, plafond 20).
    /// `epf = 0` reproduit exactement l'ancienne formule d'armure seule.
    pub fn apply_damage_armored_epf(
        &mut self,
        amount: f32,
        exhaustion: f32,
        armor_points: f32,
        armor_toughness: f32,
        epf: i32,
    ) -> bool {
        self.apply_damage_armored_epf_res(
            amount,
            exhaustion,
            armor_points,
            armor_toughness,
            epf,
            false,
        )
    }

    /// Variante avec `bypasses_resistance` (`DamageTypeTags.BYPASSES_RESISTANCE`,
    /// ex. `out_of_world`).
    pub fn apply_damage_armored_epf_res(
        &mut self,
        amount: f32,
        exhaustion: f32,
        armor_points: f32,
        armor_toughness: f32,
        epf: i32,
        bypasses_resistance: bool,
    ) -> bool {
        let reduced = final_damage(amount, armor_points, armor_toughness, epf);
        self.apply_damage_inner_res(reduced, exhaustion, !bypasses_resistance)
    }

    fn apply_damage_inner(&mut self, amount: f32, exhaustion: f32) -> bool {
        self.apply_damage_inner_res(amount, exhaustion, true)
    }

    fn apply_damage_inner_res(
        &mut self,
        amount: f32,
        exhaustion: f32,
        apply_resistance: bool,
    ) -> bool {
        let amount = if apply_resistance {
            amount * self.resistance_multiplier
        } else {
            amount
        };
        self.last_damage_amount = 0.0;
        if amount <= 0.0 || self.is_dead() || self.invulnerable > 0 {
            return false;
        }
        // `LivingEntity.actuallyHurt` (l.1588-1602) : l'absorption encaisse
        // d'abord, le reste touche les PV.
        let remaining = self.absorb_damage(amount);
        self.health = (self.health - remaining).max(0.0);
        self.invulnerable = HURT_INVULNERABILITY_TICKS;
        self.last_damage_bypasses_invulnerability = false;
        self.hurt_events = self.hurt_events.wrapping_add(1);
        self.food.add_exhaustion(exhaustion);
        self.last_damage_amount = remaining;
        true
    }

    /// `actuallyHurt` : `f1 = max(dégâts − absorption, 0)` puis l'absorption
    /// est réduite du montant encaissé (jamais négative). Retourne `f1`.
    fn absorb_damage(&mut self, amount: f32) -> f32 {
        let remaining = (amount - self.absorption).max(0.0);
        self.set_absorption(self.absorption - (amount - remaining));
        remaining
    }

    /// `LivingEntity.setAbsorptionAmount` : borné à 0.
    pub fn set_absorption(&mut self, amount: f32) {
        self.absorption = amount.max(0.0);
    }

    /// `LivingEntity.getAbsorptionAmount`.
    pub fn absorption_amount(&self) -> f32 {
        self.absorption
    }

    /// `AbsoptionMobEffect.addAttributeModifiers` /
    /// `removeAttributeModifiers` (LivingEntity.onEffectAdded/Updated/Removed) :
    /// applique au montant courant les transitions de l'effet Absorption.
    /// Un changement de niveau retire d'abord l'ancien montant (borné à 0),
    /// puis ajoute le nouveau ; un simple rafraîchissement ne fait rien.
    pub fn sync_absorption_effect(&mut self, effects: &ActiveEffects) {
        let current = effects
            .get(ABSORPTION_EFFECT)
            .map(|effect| effect.amplifier);
        if current == self.absorption_effect_amplifier {
            return;
        }
        if let Some(old) = self.absorption_effect_amplifier {
            self.set_absorption(self.absorption - absorption_health(old));
        }
        if let Some(new) = current {
            self.set_absorption(self.absorption + absorption_health(new));
        }
        self.absorption_effect_amplifier = current;
    }

    /// Marque la dernière touche comme `BYPASSES_INVULNERABILITY`
    /// (`fell_out_of_world`, `generic_kill`).
    pub fn set_damage_bypasses_invulnerability(&mut self, bypasses: bool) {
        self.last_damage_bypasses_invulnerability = bypasses;
    }

    /// `DamageSource.is(DamageTypeTags.BYPASSES_INVULNERABILITY)` pour la
    /// dernière touche : le totem ne protège pas de ces dégâts.
    pub fn damage_bypasses_invulnerability(&self) -> bool {
        self.last_damage_bypasses_invulnerability
    }

    /// `LivingEntity.checkTotemDeathProtection` : relève à 1 PV et vide l'état
    /// de mort. Les effets sont appliqués par l'appelant
    /// (`totem_effects` + `ActiveEffects`), la consommation du totem aussi.
    pub fn apply_totem(&mut self) {
        self.health = TOTEM_HEALTH;
        self.invulnerable = self.invulnerable.max(HURT_INVULNERABILITY_TICKS);
    }

    // ── Feu (`Entity.remainingFireTicks`) ────────────────────────────────────

    /// `Entity.isOnFire` (l.2089) : `remainingFireTicks > 0`.
    pub fn is_on_fire(&self) -> bool {
        self.fire_ticks > 0
    }

    /// `Entity.setSecondsOnFire` (l.524) : `ticks = secondes × 20`, réduits
    /// par `ProtectionEnchantment.getFireAfterDampener` (`− floor(ticks ×
    /// niveau × 0,15)`), seulement s'ils rallongent la brûlure en cours.
    pub fn set_seconds_on_fire(&mut self, seconds: i32) {
        let mut ticks = seconds * 20;
        let level = self.fire_protection_level;
        if level > 0 {
            ticks -= (ticks as f32 * level as f32 * 0.15_f32).floor() as i32;
        }
        if self.fire_ticks < ticks {
            self.fire_ticks = ticks;
        }
    }

    /// `BaseFireBlock.entityInside` (l.111-116) : +1 tick de feu ; si le
    /// compteur atteint 0 (`setRemainingFireTicks(+1) == 0`), 8 s de brûlure.
    pub fn ignite_from_fire_block(&mut self) {
        self.fire_ticks += 1;
        if self.fire_ticks == 0 {
            self.set_seconds_on_fire(FIRE_BLOCK_SECONDS);
        }
    }

    /// Extinction (`Entity.baseTick` : eau/pluie/neige poudreuse → compteur à
    /// `-getFireImmuneTicks()`).
    pub fn extinguish_fire(&mut self) {
        self.fire_ticks = -FIRE_IMMUNE_TICKS;
    }

    /// Un tick de feu — branche `remainingFireTicks > 0` d'`Entity.baseTick`
    /// (l.442-455) puis fin de tick (l.713-725) :
    ///   · `on_fire` 1,0 dégât quand `fire_ticks % 20 == 0` (sauf dans la
    ///     lave, `!isInLava`) ;
    ///   · `fire_ticks -= 1` ;
    ///   · **fin de tick** : hors d'un bloc FEU/LAVE dans l'AABB, un compteur
    ///     ≤ 0 reste à `-FIRE_IMMUNE_TICKS` ; dans l'eau, la pluie, une
    ///     colonne de bulles ou la neige poudreuse (`isInWaterRainOrBubble ||
    ///     isInPowderSnow`), extinction (le dégât `on_fire` du tick est
    ///     appliqué **avant**, comme Vanilla).
    ///
    /// `in_water_rain_or_powder_snow` correspond à
    /// `Entity.isInWaterRainOrBubble() || Entity.isInPowderSnow` :
    /// `LivingEntity.baseTick` l.390(`extinguishFire`) et `Entity.baseTick`
    /// l.724 (`setRemainingFireTicks(-fireImmuneTicks)`).
    ///
    /// Retourne les dégâts `on_fire` éventuels (l'appelant les applique avec
    /// l'exhaustion `EXHAUSTION_ON_FIRE`).
    pub fn tick_fire(
        &mut self,
        in_fire_or_lava: bool,
        in_water_rain_or_powder_snow: bool,
        in_lava: bool,
    ) -> Option<f32> {
        let mut damage = None;
        if self.fire_ticks > 0 {
            if self.fire_ticks % ON_FIRE_DAMAGE_INTERVAL == 0 && !in_lava {
                damage = Some(ON_FIRE_DAMAGE);
            }
            self.fire_ticks -= 1;
        }
        // `if (…noneMatch(FIRE|LAVA)) { if (remainingFireTicks <= 0) setRemainingFireTicks(-fireImmuneTicks); }`
        if !in_fire_or_lava && self.fire_ticks <= 0 {
            self.fire_ticks = -FIRE_IMMUNE_TICKS;
        }
        // `if (isOnFire() && (isInPowderSnow || isInWaterRainOrBubble))` → extinction.
        if self.is_on_fire() && in_water_rain_or_powder_snow {
            self.extinguish_fire();
        }
        damage
    }

    /// Un tick d'invulnérabilité **seul** (sans faim) — utilisé par les tests
    /// de l'app (`app/mod.rs`) ; le jeu passe par [`Self::tick_survival`].
    pub fn tick(&mut self) {
        if self.invulnerable > 0 {
            self.invulnerable -= 1;
        }
        // `LivingEntity.tick` (l. 2208-2239) : retrait progressif des flèches
        // et dards plantés (`20 × (30 − count)` ticks avant le prochain).
        if self.arrow_count > 0 {
            if self.remove_arrow_time <= 0 {
                self.remove_arrow_time = 20 * (30 - self.arrow_count);
            }
            self.remove_arrow_time -= 1;
            if self.remove_arrow_time <= 0 {
                self.arrow_count -= 1;
            }
        }
        if self.stinger_count > 0 {
            if self.remove_stinger_time <= 0 {
                self.remove_stinger_time = 20 * (30 - self.stinger_count);
            }
            self.remove_stinger_time -= 1;
            if self.remove_stinger_time <= 0 {
                self.stinger_count -= 1;
            }
        }
    }

    /// Un tick de survie Vanilla : invulnérabilité, `Player.aiStep` Peaceful
    /// (soin +1 PV / 20 ticks si blessé, faim +1 / 10 ticks) puis
    /// `FoodData.tick` (effet de l'exhaustion, régénération rapide/lente,
    /// famine).
    ///
    /// - `difficulty` : difficulté du monde (`App.worlds.difficulty`) ;
    /// - `natural_regeneration` : règle de jeu `naturalRegeneration` ;
    /// - `can_starve` : faux pour les modes invulnérables (créatif/spectateur,
    ///   `Player.isInvulnerableTo`) — la faim tombe à 0 sans blesser.
    pub fn tick_survival(
        &mut self,
        difficulty: Difficulty,
        natural_regeneration: bool,
        can_starve: bool,
    ) {
        self.tick();
        // `Player.aiStep` (Player.java l.479-487) en Peaceful, sous la garde
        // `difficulty == PEACEFUL && RULE_NATURAL_REGENERATION` :
        //   · santé (l.480-481) : `getHealth() < getMaxHealth() &&
        //     tickCount % 20 == 0` → `heal(1.0F)` ;
        //   · faim (l.484-485) : `needsFood() && tickCount % 10 == 0` →
        //     `setFoodLevel(+1)`, sans saturation (`FoodData::tick_peaceful`).
        // Les deux précèdent `FoodData.tick`, comme `Player.tick` (l.236 puis
        // l.244) ; `tickCount` = [`Breath::tick_count`] (incrémenté par
        // `App::update_environment` avant ce tick).
        if difficulty == Difficulty::Peaceful
            && natural_regeneration
            && self.health > 0.0
            && self.health < self.max_health()
            && self.breath.tick_count() % PEACEFUL_HEAL_INTERVAL == 0
        {
            self.heal(1.0);
        }
        self.food.tick_peaceful(
            difficulty,
            natural_regeneration,
            self.breath.tick_count(),
        );
        let outcome = self.food.tick(
            self.is_hurt(),
            difficulty,
            natural_regeneration,
            self.health,
        );
        match outcome {
            FoodTickOutcome::None => {}
            FoodTickOutcome::Heal(amount) => self.heal(amount),
            FoodTickOutcome::Starve => {
                if can_starve {
                    self.apply_starvation(1.0);
                }
            }
        }
    }

    /// **Un tick des effets de statut** (Vanilla `LivingEntity.tickEffects`) :
    /// Poison, Wither, Régénération. Appelé une fois par tick de jeu, avant
    /// `ActiveEffects::tick` (`app/frame.rs`).
    ///
    /// - **Poison** : `1` dégât tous les `25 >> amplifier` ticks, jamais sous
    ///   1 PV (`MobEffectPoison.applyEffectTick` : `getHealth() > 1.0F`) ;
    /// - **Wither** : `1` dégât tous les `40 >> amplifier` ticks, peut tuer
    ///   (`MobEffectWither.applyEffectTick`) ;
    /// - **Régénération** : `1` PV soigné tous les `50 >> amplifier` ticks,
    ///   quel que soit le niveau de faim (`MobEffectRegeneration`).
    ///
    /// Les dégâts d'effet sont de type `magic`/`wither` (exhaustion 0,0) et
    /// respectent l'invulnérabilité partagée (`LivingEntity.hurt`).
    pub fn tick_effects(&mut self, effects: &ActiveEffects) {
        // Attributs d'effets : Health Boost (`MAX_HEALTH`) et Résistance
        // (`getDamageAfterMagicAbsorb`), recalculés chaque tick.
        self.set_max_health(
            self.max_health_base + crate::entity::effect::health_boost_bonus(effects),
        );
        self.set_resistance_multiplier(
            crate::entity::effect::resistance_damage_multiplier(effects),
        );
        // `MobEffect.applyEffectTick` (HUNGER) : exhaustion par tick.
        let hunger_exhaustion = crate::entity::effect::hunger_exhaustion_per_tick(effects);
        if hunger_exhaustion > 0.0 {
            self.food.add_exhaustion(hunger_exhaustion);
        }
        // `AbsoptionMobEffect.removeAttributeModifiers` : sans l'effet, plus
        // d'absorption (les dégâts déjà encaissés ne sont pas rendus).
        if effects.get(ABSORPTION_EFFECT).is_none() {
            self.set_absorption(0.0);
            self.absorption_effect_amplifier = None;
        }
        let poison = effects.get(POISON_EFFECT).map(|e| e.amplifier);
        if EffectTimers::advance(&mut self.effect_timers.poison, poison, POISON_BASE_INTERVAL) {
            // `MobEffectPoison` : ne touche que si PV > 1 ; on borne aussi le
            // dégât pour garantir « jamais sous 1 PV ».
            let damage = EFFECT_DAMAGE.min((self.health - 1.0).max(0.0));
            if damage > 0.0 {
                // `MobEffectPoison` : `damageSources().magic()`.
                self.apply_effect_damage(
                    damage,
                    crate::entity::damage_source::DamageCause::Magic,
                );
            }
        }

        let wither = effects.get(WITHER_EFFECT).map(|e| e.amplifier);
        if EffectTimers::advance(&mut self.effect_timers.wither, wither, WITHER_BASE_INTERVAL) {
            // `MobEffectWither` : `damageSources().wither()`.
            self.apply_effect_damage(
                EFFECT_DAMAGE,
                crate::entity::damage_source::DamageCause::Wither,
            );
        }

        let regeneration = effects.get(REGENERATION_EFFECT).map(|e| e.amplifier);
        let regenerate = EffectTimers::advance(
            &mut self.effect_timers.regeneration,
            regeneration,
            REGENERATION_BASE_INTERVAL,
        );
        // `MobEffectRegeneration.applyEffectTick` : jamais sur un mort (sinon
        // une régénération du même tick ressusciterait après Wither).
        if regenerate && !self.is_dead() {
            self.heal(EFFECT_DAMAGE);
        }
    }

    /// Dégât d'effet (`magic`/`wither` : exhaustion 0,0) : mêmes gardes que
    /// `apply_damage_inner` (mort/invulnérabilité) mais sans exhaustion.
    fn apply_effect_damage(
        &mut self,
        amount: f32,
        cause: crate::entity::damage_source::DamageCause,
    ) -> bool {
        let amount = amount * self.resistance_multiplier;
        if amount <= 0.0 || self.is_dead() || self.invulnerable > 0 {
            return false;
        }
        let remaining = self.absorb_damage(amount);
        self.health = (self.health - remaining).max(0.0);
        self.invulnerable = HURT_INVULNERABILITY_TICKS;
        self.last_damage_bypasses_invulnerability = false;
        self.last_damage_amount = remaining;
        self.record_damage_source(crate::entity::damage_source::DamageSource::new(cause));
        true
    }

    /// `Player.isHurt` : vivant et blessé (condition de la régénération).
    pub fn is_hurt(&self) -> bool {
        self.health > 0.0 && self.health < self.max_health()
    }

    /// Mange un aliment (`Player.eat` → `FoodData.eat`) : nutrition et
    /// saturation (`Foods.java`).
    pub fn eat(&mut self, props: &FoodProperties) {
        self.food.eat(props.nutrition, props.saturation_modifier);
    }

    /// Soigne immédiatement (borné au max) — régénération `FoodData`, potions.
    pub fn heal(&mut self, amount: f32) {
        if amount > 0.0 {
            self.health = (self.health + amount).min(self.max_health());
        }
    }

    /// Tue le joueur (`/kill`, chute future) : PV à zéro ; l'appelant ouvre
    /// l'écran de mort (`App::check_player_death`).
    pub fn kill(&mut self) {
        self.health = 0.0;
        // `LivingEntity.kill` → `genericKill`, tag `BYPASSES_INVULNERABILITY`.
        self.last_damage_bypasses_invulnerability = true;
    }

    /// Joueur mort (PV ≤ 0) : l'appelant ouvre l'écran de mort.
    pub fn is_dead(&self) -> bool {
        self.health <= 0.0
    }

    /// Respawn : PV pleins, faim 20/saturation 5, air plein, état vierge
    /// (`App::respawn_player`).
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Capture l'état de survie pour `player.json`.
    pub fn to_saved(&self) -> crate::saves::SavedPlayerHealth {
        crate::saves::SavedPlayerHealth {
            health: self.health,
            absorption: self.absorption,
            invulnerable: self.invulnerable,
            absorption_effect_amplifier: self.absorption_effect_amplifier,
            fire_ticks: self.fire_ticks,
            shield_cooldown: self.shield_cooldown,
            item_cooldowns: self.item_cooldowns.to_vec(),
            breath_air: self.breath.air(),
            breath_ticks_frozen: self.breath.ticks_frozen(),
            breath_tick_count: self.breath.tick_count(),
            use_item: self.use_item.map(|use_item| crate::saves::SavedItemUse {
                item_id: use_item.item_id,
                is_item: use_item.is_item,
                remaining: use_item.remaining,
                duration: use_item.duration,
            }),
            effect_timers: crate::saves::SavedEffectTimers {
                poison: self.effect_timers.poison,
                wither: self.effect_timers.wither,
                regeneration: self.effect_timers.regeneration,
            },
        }
    }

    /// Restaure l'état de survie depuis `player.json`, après les effets
    /// (`max_health` / `resistance` / absorption dérivés des effets actifs).
    /// L'usage d'item en cours, les compteurs d'effets périodiques et le
    /// `tickCount` de `Breath` sont restaurés (`serde(default)` pour les
    /// anciens fichiers).
    pub fn restore_from_saved(
        &mut self,
        saved: &crate::saves::SavedPlayerHealth,
        effects: &ActiveEffects,
    ) {
        *self = Self::new();
        self.set_max_health(
            self.max_health_base + crate::entity::effect::health_boost_bonus(effects),
        );
        self.set_resistance_multiplier(
            crate::entity::effect::resistance_damage_multiplier(effects),
        );
        self.health = if saved.health.is_finite() {
            saved.health.clamp(0.0, self.max_health())
        } else {
            self.max_health()
        };
        self.absorption = if saved.absorption.is_finite() {
            saved.absorption.max(0.0)
        } else {
            0.0
        };
        self.absorption_effect_amplifier = saved.absorption_effect_amplifier.or_else(|| {
            effects
                .get(ABSORPTION_EFFECT)
                .map(|effect| effect.amplifier)
        });
        self.invulnerable = saved.invulnerable.max(0);
        self.fire_ticks = saved.fire_ticks;
        self.shield_cooldown = saved.shield_cooldown.max(0);
        for (slot, &(id, ticks)) in self
            .item_cooldowns
            .iter_mut()
            .zip(saved.item_cooldowns.iter())
            .take(4)
        {
            *slot = (id, ticks.max(0));
        }
        self.breath
            .set_air(saved.breath_air.clamp(0, crate::entity::breath::MAX_AIR_SUPPLY));
        self.breath.set_ticks_frozen(saved.breath_ticks_frozen);
        self.breath.set_tick_count(saved.breath_tick_count);
        self.use_item = saved.use_item.map(|u| ItemUse {
            item_id: u.item_id,
            is_item: u.is_item,
            remaining: u.remaining.max(0),
            duration: u.duration.max(0),
        });
        self.effect_timers = EffectTimers {
            poison: saved.effect_timers.poison.max(0),
            wither: saved.effect_timers.wither.max(0),
            regeneration: saved.effect_timers.regeneration.max(0),
        };
    }
}

/// `CombatRules.getDamageAfterAbsorb` (CombatRules.java l.14-17) :
///   `f = 2 + toughness/4` ; `r = clamp(armure − damage/f, armure × 0,2, 20)` ;
///   `damage × (1 − r/25)` (la borne basse `MIN_ARMOR_RATIO` garantit au moins
///   20 % de l'armure).
pub fn get_damage_after_absorb(damage: f32, armor: f32, toughness: f32) -> f32 {
    let f = 2.0 + toughness / 4.0;
    let lo = armor * 0.2;
    let hi = 20.0f32;
    let raw = armor - damage / f;
    let f1 = raw.min(hi).max(lo.min(hi));
    damage * (1.0 - f1 / 25.0)
}

/// Durabilité retirée à **chaque** pièce d'armure par une touche
/// (`Inventory.hurtArmor` : `amount /= 4`, minimum 1, troncature du cast).
pub fn armor_durability_damage(raw_damage: f32) -> u16 {
    if raw_damage <= 0.0 {
        return 0;
    }
    ((raw_damage / 4.0).max(1.0)) as u16
}

/// `LivingEntity.calculateFallDamage` (l.1497) :
/// `ceil((distance − 3 − jump_boost) × mult)` (`jump_boost` = niveau de
/// `MobEffects.JUMP`, `amplifier + 1`, 0 sans effet). `mult` vient du bloc
/// d'atterrissage (`Block.fallOn` : 1,0 par défaut, `HayBlock` 0,2,
/// `BedBlock` 0,5). 0 sous le seuil.
pub fn fall_damage_with_jump_boost(distance: f32, multiplier: f32, jump_boost: f32) -> i32 {
    let raw = (distance - 3.0 - jump_boost) * multiplier;
    if raw <= 0.0 {
        0
    } else {
        raw.ceil() as i32
    }
}

/// Variante sans boost de saut (`fall_damage_with_jump_boost(.., 0.0)`).
pub fn fall_damage(distance: f32, multiplier: f32) -> i32 {
    fall_damage_with_jump_boost(distance, multiplier, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les dégâts s'appliquent puis l'invulnérabilité bloque les suivants
    /// pendant 10 ticks.
    #[test]
    fn invulnerabilite_de_10_ticks() {
        let mut h = PlayerHealth::new();
        assert!(h.apply_damage(3.0));
        assert_eq!(h.health, 17.0);
        assert_eq!(h.invulnerable, HURT_INVULNERABILITY_TICKS);
        // Pendant la fenêtre : ignorés.
        for _ in 0..HURT_INVULNERABILITY_TICKS {
            assert!(!h.apply_damage(5.0));
            h.tick();
        }
        assert_eq!(h.health, 17.0);
        // Fenêtre écoulée : le coup suivant s'applique.
        assert_eq!(h.invulnerable, 0);
        assert!(h.apply_damage(5.0));
        assert_eq!(h.health, 12.0);
    }

    /// `PlayerHealth::tick` **ne régénère plus** : la régénération Vanilla
    /// passe par `FoodData` (`tick_survival`).
    #[test]
    fn pas_de_regeneration_autonome() {
        let mut h = PlayerHealth::new();
        h.apply_damage(4.0);
        for _ in 0..400 {
            h.tick();
        }
        assert_eq!(h.health, 16.0, "aucun soin sans FoodData.tick");
    }

    /// Régénération **rapide** par `FoodData` : faim 20 + saturation > 0 →
    /// 1 PV / 10 ticks (`min(saturation, 6) / 6`).
    #[test]
    fn regeneration_rapide_par_fooddata() {
        let mut h = PlayerHealth::new();
        h.apply_damage(4.0); // sat 5 - 0.1 (exhaustion des dégâts)
        assert_eq!(h.health, 16.0);
        for _ in 0..9 {
            h.tick_survival(Difficulty::Normal, true, true);
        }
        assert_eq!(h.health, 16.0, "10e tick pas encore atteint");
        h.tick_survival(Difficulty::Normal, true, true);
        let attendu = 16.0 + 5.0 / 6.0; // min(4.9 ; 6)/6
        assert!(
            (h.health - attendu).abs() < 1e-4,
            "PV = {} (attendu {attendu})",
            h.health
        );
        assert!(h.food.exhaustion_level() > 4.0, "coût de régén");
    }

    /// Régénération **lente** : faim ≥ 18, saturation 0 → 1 PV / 80 ticks,
    /// coupée par `naturalRegeneration=false`.
    #[test]
    fn regeneration_lente_et_gamerule() {
        let mut h = PlayerHealth::new();
        h.apply_damage(4.0);
        h.food.set_food_level(18);
        h.food.set_saturation(0.0);
        for _ in 0..79 {
            h.tick_survival(Difficulty::Normal, true, true);
        }
        assert_eq!(h.health, 16.0);
        h.tick_survival(Difficulty::Normal, true, true);
        assert_eq!(h.health, 17.0);
        // Règle éteinte : plus aucune régénération.
        h.food.set_exhaustion(0.0);
        for _ in 0..200 {
            h.tick_survival(Difficulty::Normal, false, true);
        }
        assert_eq!(h.health, 17.0, "naturalRegeneration=false");
    }

    /// `Player.aiStep` l.480-481 : en Peaceful + `naturalRegeneration`,
    /// `heal(1.0F)` tous les 20 ticks (`tickCount % 20 == 0`) tant que
    /// `health < max_health` ; coupé en Normal ou sans la règle, et sans
    /// effet à PV pleins.
    #[test]
    fn soin_peaceful_tous_les_20_ticks() {
        let mut h = PlayerHealth::new();
        h.apply_damage(5.0);
        // Faim 17 et saturation nulle : `FoodData.tick` ne soigne pas dans
        // cette fenêtre courte (timer lent 80 ticks), seul l'est `aiStep`.
        h.food.set_food_level(17);
        h.food.set_saturation(0.0);
        h.food.set_exhaustion(0.0);
        for _ in 0..19 {
            h.breath.tick_freezing(false, false);
            h.tick_survival(Difficulty::Peaceful, true, true);
        }
        assert_eq!(h.health, 15.0, "pas de soin avant le 20e tick");
        h.breath.tick_freezing(false, false);
        h.tick_survival(Difficulty::Peaceful, true, true);
        assert_eq!(h.health, 16.0, "heal(1.0F) au tickCount 20");
        // Tick suivant : pas de second soin.
        h.breath.tick_freezing(false, false);
        h.tick_survival(Difficulty::Peaceful, true, true);
        assert_eq!(h.health, 16.0);
        // Règle éteinte : aucun soin même aux multiples de 20.
        let mut off = PlayerHealth::new();
        off.apply_damage(5.0);
        off.food.set_food_level(17);
        off.food.set_saturation(0.0);
        off.food.set_exhaustion(0.0);
        for _ in 0..40 {
            off.breath.tick_freezing(false, false);
            off.tick_survival(Difficulty::Peaceful, false, true);
        }
        assert_eq!(off.health, 15.0, "naturalRegeneration=false");
        // Hors Peaceful (Normal) : le bloc `aiStep` est inactif.
        let mut normal = PlayerHealth::new();
        normal.apply_damage(5.0);
        normal.food.set_food_level(0);
        normal.food.set_saturation(0.0);
        normal.food.set_exhaustion(0.0);
        for _ in 0..20 {
            normal.breath.tick_freezing(false, false);
            normal.tick_survival(Difficulty::Normal, true, true);
        }
        assert_eq!(normal.health, 15.0, "pas de soin Peaceful en Normal");
        // PV pleins : borné à max_health.
        let mut full = PlayerHealth::new();
        full.food.set_food_level(17);
        for _ in 0..25 {
            full.breath.tick_freezing(false, false);
            full.tick_survival(Difficulty::Peaceful, true, true);
        }
        assert_eq!(full.health, PLAYER_MAX_HEALTH);
    }

    /// Famine : faim ≤ 0 → 1 dégât / 80 ticks (`FoodData`), PV > 10 en Normal.
    #[test]
    fn famine_par_fooddata() {
        let mut h = PlayerHealth::new();
        h.food.set_food_level(0);
        h.food.set_saturation(0.0);
        for _ in 0..79 {
            h.tick_survival(Difficulty::Normal, true, true);
        }
        assert_eq!(h.health, 20.0);
        h.tick_survival(Difficulty::Normal, true, true);
        assert_eq!(h.health, 19.0, "1 dégât de famine");
        assert_eq!(h.invulnerable, HURT_INVULNERABILITY_TICKS);
        // Créatif/spectateur : `can_starve=false` → faim à 0 sans dégât.
        let mut c = PlayerHealth::new();
        c.food.set_food_level(0);
        c.food.set_saturation(0.0);
        for _ in 0..160 {
            c.tick_survival(Difficulty::Normal, true, false);
        }
        assert_eq!(c.health, 20.0, "invulnérable à la famine");
    }

    /// Des dégâts appliqués ajoutent 0,1 d'exhaustion ; les dégâts bloqués par
    /// l'invulnérabilité n'ajoutent rien (`Player.actuallyHurt` l.896).
    #[test]
    fn degats_ajoutent_exhaustion() {
        let mut h = PlayerHealth::new();
        assert!(h.apply_damage(3.0));
        assert!((h.food.exhaustion_level() - EXHAUSTION_DAMAGE).abs() < 1e-6);
        assert!(!h.apply_damage(3.0), "invulnérable");
        assert!((h.food.exhaustion_level() - EXHAUSTION_DAMAGE).abs() < 1e-6);
        // Famine : exhaustion 0 (`DamageTypes.STARVE`).
        let mut s = PlayerHealth::new();
        s.invulnerable = 0;
        assert!(s.apply_starvation(1.0));
        assert!(s.food.exhaustion_level().abs() < 1e-6);
    }

    /// `LivingEntity.baseTick` : le tracker de combat est piloté toutes les
    /// 20 ticks (horloge `mob.tickCount`) et purgé après 100 ticks sans
    /// dégâts (300 en combat) ; la mort purge immédiatement.
    #[test]
    fn tick_combat_tracker_purge_le_journal() {
        use crate::entity::damage_source::{DamageCause, DamageSource};
        let mut h = PlayerHealth::new();
        h.apply_damage(1.0);
        h.record_damage_source(DamageSource::new(DamageCause::Mob).with_attacker("Zombie"));
        assert_eq!(h.combat_tracker.entries.len(), 1);
        assert!(h.combat_tracker.is_in_combat());
        // Tick 20 (cadence de recheck) : combat actif, seuil 300.
        h.tick_combat_tracker(20);
        assert_eq!(h.combat_tracker.entries.len(), 1);
        h.tick_combat_tracker(300);
        assert_eq!(h.combat_tracker.entries.len(), 1);
        h.tick_combat_tracker(320);
        assert!(h.combat_tracker.entries.is_empty(), "purge après 300 ticks");
        assert!(!h.combat_tracker.is_in_combat());

        // Hors combat : nouvelle touche sans auteur, purge à 100 ticks.
        h.invulnerable = 0;
        h.apply_damage(1.0);
        h.record_damage_source(DamageSource::new(DamageCause::Fall));
        assert!(!h.combat_tracker.is_in_combat());
        h.tick_combat_tracker(340);
        assert_eq!(h.combat_tracker.entries.len(), 1);
        h.tick_combat_tracker(460);
        assert!(h.combat_tracker.entries.is_empty());

        // Mort : `!isAlive()` purge au prochain recheck.
        h.invulnerable = 0;
        h.kill();
        h.tick_combat_tracker(480);
        assert!(h.combat_tracker.entries.is_empty());
    }

    /// Manger applique nutrition + saturation (`Player.eat`).
    #[test]
    fn eat_applique_nutrition_et_saturation() {
        let mut h = PlayerHealth::new();
        h.food.set_food_level(10);
        h.food.set_saturation(0.0);
        let props = crate::entity::hunger::food_properties("cooked_beef").unwrap();
        h.eat(&props);
        assert_eq!(h.food.food_level(), 18, "10 + 8");
        assert!(
            (h.food.saturation_level() - 12.8).abs() < 1e-6,
            "8 * 0.8 * 2"
        );
    }

    /// Mort à PV ≤ 0 et remise à zéro du respawn (faim comprise).
    #[test]
    fn mort_et_respawn() {
        let mut h = PlayerHealth::new();
        for _ in 0..20 {
            h.apply_damage(2.0);
            h.tick();
            for _ in 0..HURT_INVULNERABILITY_TICKS {
                h.tick();
            }
        }
        assert!(h.is_dead(), "PV = {}", h.health);
        assert_eq!(h.health, 0.0, "jamais négatif");
        assert!(!h.apply_damage(1.0), "un mort ne prend plus de dégâts");
        // Faim entamée : le respawn repart à 20 / 5.
        h.food.set_food_level(3);
        h.food.set_saturation(0.0);
        h.use_item = Some(ItemUse {
            item_id: 1,
            is_item: true,
            remaining: 10,
            duration: 32,
        });
        h.reset();
        assert_eq!(h.health, PLAYER_MAX_HEALTH);
        assert!(!h.is_dead());
        assert_eq!(h.invulnerable, 0);
        assert_eq!(h.food.food_level(), 20);
        assert!((h.food.saturation_level() - 5.0).abs() < 1e-6);
        assert!(h.use_item.is_none());
    }

    /// Dégâts nuls ou négatifs ignorés.
    #[test]
    fn degats_invalides_ignores() {
        let mut h = PlayerHealth::new();
        assert!(!h.apply_damage(0.0));
        assert!(!h.apply_damage(-3.0));
        assert_eq!(h.health, PLAYER_MAX_HEALTH);
        assert!(h.food.exhaustion_level().abs() < 1e-6);
    }

    /// `/kill` : PV à zéro, l'écran de mort suit (`is_dead`) ; un mort ne
    /// reprend plus de dégâts.
    #[test]
    fn kill_met_les_pv_a_zero() {
        let mut h = PlayerHealth::new();
        h.kill();
        assert!(h.is_dead());
        assert_eq!(h.health, 0.0);
        assert!(!h.apply_damage(1.0));
    }

    // ── Armure (`CombatRules.getDamageAfterAbsorb`) ─────────────────────────

    /// Formule exacte : set diamant complet (20, 8) → 10 bruts = 3,0 ; set de
    /// fer (15, 0) → 6,0 ; armure 20 sans robustesse → 4,0 ; borne basse
    /// `MIN_ARMOR_RATIO` (armure × 0,2) ; borne haute 20 ; sans armure intact.
    #[test]
    fn absorption_armure_formule_vanilla() {
        assert!((get_damage_after_absorb(10.0, 20.0, 8.0) - 3.0).abs() < 1e-4);
        assert!((get_damage_after_absorb(10.0, 15.0, 0.0) - 6.0).abs() < 1e-4);
        assert!((get_damage_after_absorb(10.0, 20.0, 0.0) - 4.0).abs() < 1e-4);
        // 100 bruts, armure 20, toughness 0 : `armor − damage/f` négatif →
        // borne basse 20 × 0,2 = 4 → 100 × (1 − 4/25) = 84.
        assert!((get_damage_after_absorb(100.0, 20.0, 0.0) - 84.0).abs() < 1e-4);
        // Sans armure : dégâts intacts.
        assert!((get_damage_after_absorb(5.0, 0.0, 0.0) - 5.0).abs() < 1e-4);
        // Dégâts faibles : la robustesse aide (10, 20, 8) → 3,0 (cf. supra).
        assert!(get_damage_after_absorb(2.0, 20.0, 8.0) < 2.0);
    }

    /// `apply_damage_armored` réduit puis applique ; l'invulnérabilité bloque.
    #[test]
    fn degats_avec_armure_appliques() {
        let mut h = PlayerHealth::new();
        assert!(h.apply_damage_armored(10.0, EXHAUSTION_CACTUS, 20.0, 8.0));
        assert!((h.health - 17.0).abs() < 1e-4, "10 → 3,0");
        assert!((h.food.exhaustion_level() - EXHAUSTION_CACTUS).abs() < 1e-6);
        assert!(
            !h.apply_damage_armored(10.0, 0.0, 20.0, 8.0),
            "invulnérable"
        );
    }

    /// `Inventory.hurtArmor` : `max(1, brut/4)` tronqué (1 → 1, 10 → 2,
    /// 4 → 1), 0 pour un brut nul.
    #[test]
    fn durabilite_armure_par_touche() {
        assert_eq!(armor_durability_damage(0.0), 0);
        assert_eq!(armor_durability_damage(1.0), 1);
        assert_eq!(armor_durability_damage(3.0), 1);
        assert_eq!(armor_durability_damage(4.0), 1);
        assert_eq!(armor_durability_damage(10.0), 2);
        assert_eq!(armor_durability_damage(20.0), 5);
    }

    /// `calculateFallDamage` : 3 blocs → 0, 4 → 1, 5 → 2 ; multiplicateurs de
    /// `Block.fallOn` (foin ×0,2, lit ×0,5).
    #[test]
    fn degats_de_chute_3_4_5() {
        assert_eq!(fall_damage(3.0, 1.0), 0);
        assert_eq!(fall_damage(4.0, 1.0), 1);
        assert_eq!(fall_damage(5.0, 1.0), 2);
        assert_eq!(fall_damage(2.9, 1.0), 0);
        // Foin : 10 blocs → ceil(7 × 0,2) = 2 ; lit → ceil(3,5) = 4.
        assert_eq!(fall_damage(10.0, 0.2), 2);
        assert_eq!(fall_damage(10.0, 0.5), 4);
        // `MobEffects.JUMP` (amplifier + 1) : Jump Boost I soustrait 1,
        // 10 blocs → ceil(10 − 3 − 1) = 6, 4 blocs → 0 ; II → 5.
        assert_eq!(fall_damage_with_jump_boost(10.0, 1.0, 1.0), 6);
        assert_eq!(fall_damage_with_jump_boost(4.0, 1.0, 1.0), 0);
        assert_eq!(fall_damage_with_jump_boost(10.0, 1.0, 2.0), 5);
        assert_eq!(fall_damage_with_jump_boost(10.0, 2.0, 1.0), 12);
    }

    // ── Feu (`Entity.remainingFireTicks`) ───────────────────────────────────

    /// `setSecondsOnFire(15)` = 300 ticks ; `on_fire` 1,0 **toutes les
    /// 20 ticks** (`fire_ticks % 20 == 0`), décrément 1/tick.
    #[test]
    fn feu_1_degar_toutes_les_20_ticks() {
        let mut h = PlayerHealth::new();
        assert!(!h.is_on_fire());
        h.set_seconds_on_fire(15);
        assert_eq!(h.fire_ticks, 300);
        // 100 ticks hors feu/lave : 5 dégâts (300, 280, 260, 240, 220).
        let mut hits = 0;
        for _ in 0..100 {
            if h.tick_fire(false, false, false).is_some() {
                hits += 1;
            }
        }
        assert_eq!(hits, 5, "1 dégât / 20 ticks");
        assert_eq!(h.fire_ticks, 200);
        // `setSecondsOnFire` ne raccourcit jamais (`remainingFireTicks < i`).
        h.set_seconds_on_fire(5);
        assert_eq!(h.fire_ticks, 200);
    }

    /// Dans la lave, pas de dégât `on_fire` (`!isInLava`) ; l'eau éteint
    /// (`isOnFire && isInWaterRainOrBubble` → -20) **après** le dégât du tick ;
    /// un compteur ≤ 0 reste à -20 hors d'un bloc FEU/LAVE (`Entity.baseTick`).
    #[test]
    fn feu_eteint_par_eau_et_pas_de_on_fire_dans_la_lave() {
        let mut h = PlayerHealth::new();
        h.set_seconds_on_fire(15);
        for _ in 0..20 {
            // Dans la lave : le compteur décrémente mais ne blesse pas.
            assert!(
                h.tick_fire(true, false, true).is_none(),
                "lave : pas de on_fire"
            );
        }
        assert_eq!(h.fire_ticks, 280);
        // Eau : le dégât `on_fire` du tick (280 % 20 == 0) s'applique **puis**
        // le feu s'éteint (fin de tick Vanilla).
        assert_eq!(h.tick_fire(false, true, false), Some(ON_FIRE_DAMAGE));
        assert!(!h.is_on_fire());
        assert_eq!(h.fire_ticks, -FIRE_IMMUNE_TICKS);
        // Hors FEU/LAVE, le compteur négatif se stabilise à -20.
        for _ in 0..50 {
            assert!(h.tick_fire(false, false, false).is_none());
        }
        assert_eq!(h.fire_ticks, -FIRE_IMMUNE_TICKS);
    }

    /// `BaseFireBlock.entityInside` : +1 tick par contact ; au passage par 0,
    /// `setSecondsOnFire(8)` (160 ticks).
    #[test]
    fn bloc_de_feu_allume_apres_20_contacts() {
        let mut h = PlayerHealth::new();
        assert_eq!(h.fire_ticks, -FIRE_IMMUNE_TICKS);
        for i in 0..20 {
            h.ignite_from_fire_block();
            if i < 19 {
                assert!(!h.is_on_fire(), "pas encore allumé au contact {i}");
            }
        }
        assert!(h.is_on_fire(), "allumé au 20e contact");
        assert_eq!(h.fire_ticks, 160, "8 s");
    }

    // ── Effets de statut (Poison / Wither / Régénération) ───────────────────

    fn effects_with(id: &str, amplifier: i32) -> ActiveEffects {
        let mut effects = ActiveEffects::default();
        effects.add(crate::entity::effect::ActiveEffect {
            id: id.to_string(),
            amplifier,
            duration: -1,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        effects
    }

    /// `isDurationEffectTick` : `base >> amplifier` (25 / 40 / 50), 0 = chaque
    /// tick ; les amplificateurs extrêmes ne provoquent pas de dépassement de
    /// décalage.
    #[test]
    fn intervalles_vanilla_des_effets() {
        assert_eq!(poison_interval(0), 25);
        assert_eq!(poison_interval(1), 12);
        assert_eq!(poison_interval(2), 6);
        assert_eq!(poison_interval(3), 3);
        assert_eq!(poison_interval(4), 1);
        assert_eq!(poison_interval(5), 0, "25 >> 5 = 0 → chaque tick");

        assert_eq!(wither_interval(0), 40);
        assert_eq!(wither_interval(1), 20);
        assert_eq!(wither_interval(3), 5);
        assert_eq!(wither_interval(6), 0);

        assert_eq!(regeneration_interval(0), 50);
        assert_eq!(regeneration_interval(1), 25);
        assert_eq!(regeneration_interval(2), 12);
        assert_eq!(regeneration_interval(6), 0);

        // Pas de panique sur un amplificateur importé démesuré.
        assert_eq!(poison_interval(1000), 0);
        assert_eq!(
            poison_interval(-3),
            25,
            "amplificateur négatif traité comme 0"
        );
    }

    /// Poison : 1 dégât au 25e tick (amplificateur 0), puis toutes les 25
    /// ticks ; **jamais sous 1 PV** (`MobEffectPoison`).
    #[test]
    fn poison_1_degar_toutes_les_25_ticks_sans_tuer() {
        let effects = effects_with(POISON_EFFECT, 0);
        let mut h = PlayerHealth::new();

        for _ in 0..24 {
            h.tick();
            h.tick_effects(&effects);
        }
        assert_eq!(h.health, 20.0, "24 ticks : rien");

        h.tick();
        h.tick_effects(&effects);
        assert_eq!(h.health, 19.0, "25e tick : 1 dégât");

        // 25 ticks plus tard : nouveau dégât.
        for _ in 0..25 {
            h.tick();
            h.tick_effects(&effects);
        }
        assert_eq!(h.health, 18.0);

        // Assez de ticks pour vider 20 PV : le poison s'arrête à 1 PV.
        for _ in 0..(25 * 30) {
            h.tick();
            h.tick_effects(&effects);
        }
        assert_eq!(h.health, 1.0, "Poison ne tue pas");
        assert!(!h.is_dead());
    }

    /// Amplificateur : Poison II agit toutes les 12 ticks (`25 >> 1`).
    #[test]
    fn poison_amplifie_accelere_le_rythme() {
        let effects = effects_with(POISON_EFFECT, 1);
        let mut h = PlayerHealth::new();
        for _ in 0..11 {
            h.tick();
            h.tick_effects(&effects);
        }
        assert_eq!(h.health, 20.0);
        h.tick();
        h.tick_effects(&effects);
        assert_eq!(h.health, 19.0, "12e tick à l'amplificateur 1");
    }

    /// Wither : 1 dégât tous les 40 ticks à l'amplificateur 0 et **peut tuer**
    /// (contrairement au Poison).
    #[test]
    fn wither_peut_tuer() {
        let effects = effects_with(WITHER_EFFECT, 0);
        let mut h = PlayerHealth::new();
        h.health = 2.0;

        for _ in 0..39 {
            h.tick();
            h.tick_effects(&effects);
        }
        assert_eq!(h.health, 2.0, "39 ticks : rien");
        h.tick();
        h.tick_effects(&effects);
        assert_eq!(h.health, 1.0, "40e tick : 1 dégât");

        for _ in 0..40 {
            h.tick();
            h.tick_effects(&effects);
        }
        assert!(h.is_dead(), "Wither peut tuer");
        assert_eq!(h.health, 0.0);
    }

    /// Régénération : 1 PV / 50 ticks à l'amplificateur 0, **quel que soit**
    /// le niveau de faim (`MobEffectRegeneration`), sans dépasser 20.
    #[test]
    fn regeneration_soigne_sans_faim() {
        let effects = effects_with(REGENERATION_EFFECT, 0);
        let mut h = PlayerHealth::new();
        h.apply_damage(5.0); // 15 PV (et 10 ticks d'invulnérabilité)
        h.food.set_food_level(0);
        h.food.set_saturation(0.0);

        for _ in 0..49 {
            h.tick();
            h.tick_effects(&effects);
        }
        assert_eq!(h.health, 15.0, "49 ticks : rien");
        h.tick();
        h.tick_effects(&effects);
        assert_eq!(h.health, 16.0, "50e tick : +1 PV malgré la faim à 0");

        // Amplificateur 2 : toutes les 12 ticks (`50 >> 2`).
        let fast = effects_with(REGENERATION_EFFECT, 2);
        let mut g = PlayerHealth::new();
        g.apply_damage(5.0);
        for _ in 0..12 {
            g.tick();
            g.tick_effects(&fast);
        }
        assert_eq!(g.health, 16.0);

        // Ne dépasse jamais le maximum.
        let mut full = PlayerHealth::new();
        full.tick_effects(&effects);
        for _ in 0..100 {
            full.tick();
            full.tick_effects(&effects);
        }
        assert_eq!(full.health, PLAYER_MAX_HEALTH);
    }

    /// `MobEffectRegeneration` ne soigne pas un mort (pas de résurrection si
    /// Wither et Régénération se déclenchent le même tick).
    #[test]
    fn regeneration_ne_ressuscite_pas_un_mort() {
        let effects = effects_with(REGENERATION_EFFECT, 0);
        let mut h = PlayerHealth::new();
        h.health = 0.0;
        h.effect_timers.regeneration = REGENERATION_BASE_INTERVAL - 1;
        h.tick_effects(&effects);
        assert!(h.is_dead());
        assert_eq!(h.health, 0.0);
    }

    /// Sans effet, les compteurs retombent à zéro (un effet réappliqué repart
    /// pour un intervalle complet).
    #[test]
    fn compteurs_remis_a_zero_sans_effet() {
        let poison = effects_with(POISON_EFFECT, 0);
        let none = ActiveEffects::default();
        let mut h = PlayerHealth::new();
        for _ in 0..20 {
            h.tick_effects(&poison);
        }
        h.tick_effects(&none);
        assert_eq!(h.effect_timers.poison, 0);
        for _ in 0..24 {
            h.tick();
            h.tick_effects(&poison);
        }
        assert_eq!(h.health, 20.0, "l'intervalle repart de zéro");
        h.tick();
        h.tick_effects(&poison);
        assert_eq!(h.health, 19.0);
    }

    /// Water Breathing/Conduit Power et Fire Resistance se lisent directement
    /// dans `ActiveEffects` (helpers de l'environnement).
    #[test]
    fn helpers_water_breathing_et_fire_resistance() {
        assert!(!has_water_breathing(&ActiveEffects::default()));
        assert!(has_water_breathing(&effects_with(
            WATER_BREATHING_EFFECT,
            0
        )));
        assert!(has_water_breathing(&effects_with(CONDUIT_POWER_EFFECT, 0)));
        assert!(!has_fire_resistance(&ActiveEffects::default()));
        assert!(has_fire_resistance(&effects_with(
            FIRE_RESISTANCE_EFFECT,
            0
        )));
    }

    /// Le respawn remet l'air plein et éteint le feu (`PlayerHealth::new`).
    #[test]
    fn respawn_remet_air_et_feu() {
        let mut h = PlayerHealth::new();
        h.set_seconds_on_fire(15);
        h.breath.set_air(-5);
        h.reset();
        assert!(!h.is_on_fire());
        assert_eq!(h.fire_ticks, -FIRE_IMMUNE_TICKS);
        assert_eq!(h.breath.air(), crate::entity::breath::MAX_AIR_SUPPLY);
    }

    // ── Protections enchantées (EPF) ────────────────────────────────────────

    /// Protection IV sur quatre pièces = 16 EPF → 64 % de réduction, après
    /// l'armure (`final_damage`) : 10 bruts, armure 20/toughness 8 → 3,0 puis
    /// ×0,36 = 1,08.
    #[test]
    fn protection_epf_reduit_les_degats() {
        let mut h = PlayerHealth::new();
        assert!(h.apply_damage_armored_epf(10.0, 0.0, 20.0, 8.0, 16));
        assert!(
            (h.health - (PLAYER_MAX_HEALTH - 1.08)).abs() < 1e-4,
            "PV = {} (attendu 1,08 de dégâts)",
            h.health
        );
        // Sans EPF : formule d'armure seule (repli historique).
        let mut plain = PlayerHealth::new();
        assert!(plain.apply_damage_armored_epf(10.0, 0.0, 20.0, 8.0, 0));
        assert!((plain.health - 17.0).abs() < 1e-4);
    }

    /// Le contexte recopié depuis l'inventaire est lu par `apply_damage`
    /// (chemin des mobs/projectiles de `app/frame.rs`) : Protection générique
    /// et armure s'appliquent sans paramètre supplémentaire.
    #[test]
    fn contexte_armure_applique_aux_degats_de_mob() {
        let mut h = PlayerHealth::new();
        h.set_armor_context(20.0, 8.0, [16, 0, 0, 0, 0, 0]);
        assert!(h.apply_damage(10.0));
        assert!((h.health - (PLAYER_MAX_HEALTH - 1.08)).abs() < 1e-4);
        assert_eq!(h.epf(DamageType::Generic), 16);
        assert_eq!(h.epf(DamageType::Fire), 0);
    }

    /// Chaque famille ne consomme que son EPF : une chute utilise Chute
    /// amortie, pas Feu ; un contexte nul conserve l'ancien comportement.
    #[test]
    fn epf_par_type_de_degats() {
        let mut fall = PlayerHealth::new();
        fall.set_armor_context(0.0, 0.0, [0, 0, 12, 0, 0, 0]);
        assert!(fall.apply_damage_typed(20.0, DamageType::Fall, 0.0));
        assert!(
            (fall.health - (PLAYER_MAX_HEALTH - 20.0 * 13.0 / 25.0)).abs() < 1e-4,
            "Chute amortie IV : 48 % de réduction"
        );

        let mut fire = PlayerHealth::new();
        fire.set_armor_context(0.0, 0.0, [4, 8, 0, 0, 0, 4]);
        assert!(fire.apply_damage_typed(10.0, DamageType::Fire, 0.0));
        assert!((fire.health - (PLAYER_MAX_HEALTH - 10.0 * 17.0 / 25.0)).abs() < 1e-4);

        let mut none = PlayerHealth::new();
        assert!(none.apply_damage_typed(5.0, DamageType::Projectile, 0.0));
        assert!((none.health - 15.0).abs() < 1e-4);
    }

    // ── Totem d'immortalité + absorption ────────────────────────────────────

    /// `LivingEntity.checkTotemDeathProtection` : PV remis à 1 et effets
    /// exacts (Régénération II 900, Absorption II 100, Résistance au feu 800).
    #[test]
    fn totem_releve_a_un_pv_et_effets_exacts() {
        let mut h = PlayerHealth::new();
        h.apply_damage(30.0);
        assert!(h.is_dead());
        h.apply_totem();
        assert!(!h.is_dead());
        assert_eq!(h.health, TOTEM_HEALTH);

        let effects = totem_effects();
        assert_eq!(effects.len(), 3);
        assert_eq!(effects[0].id, REGENERATION_EFFECT);
        assert_eq!(effects[0].duration, 900, "45 s");
        assert_eq!(effects[0].amplifier, 1, "niveau II");
        assert_eq!(effects[1].id, ABSORPTION_EFFECT);
        assert_eq!(effects[1].duration, 100, "5 s");
        assert_eq!(effects[1].amplifier, 1, "niveau II");
        assert_eq!(effects[2].id, FIRE_RESISTANCE_EFFECT);
        assert_eq!(effects[2].duration, 800, "40 s");
        assert_eq!(effects[2].amplifier, 0, "niveau I");
        // `AbsoptionMobEffect` : 4 × (1 + 1) = 8 points d'absorption.
        assert_eq!(absorption_health(1), 8.0);
    }

    /// `actuallyHurt` : l'absorption encaisse avant les PV ; le surplus touche
    /// la vie et l'absorption tombe à 0 sans devenir négative.
    #[test]
    fn absorption_encaisse_avant_les_pv() {
        let mut h = PlayerHealth::new();
        h.set_absorption(8.0);
        assert!(h.apply_damage(3.0));
        assert_eq!(h.health, PLAYER_MAX_HEALTH, "3 dégâts absorbés");
        assert_eq!(h.absorption_amount(), 5.0);

        // Invulnérabilité : aucun dégât, absorption intacte.
        assert!(!h.apply_damage(2.0));
        assert_eq!(h.absorption_amount(), 5.0);
        h.tick();
        for _ in 0..HURT_INVULNERABILITY_TICKS {
            h.tick();
        }

        // 10 dégâts : 5 absorbés, 5 aux PV.
        assert!(h.apply_damage(10.0));
        assert_eq!(h.absorption_amount(), 0.0);
        assert_eq!(h.health, 15.0);
    }

    /// `AbsoptionMobEffect` : ajout (+4 × (niveau+1)), dégâts prélevés sur
    /// l'absorption avant les PV, rafraîchissement sans recharge, montée de
    /// niveau (retire l'ancien puis ajoute le nouveau), retrait à zéro.
    #[test]
    fn absorption_effet_ajout_consommation_et_retrait() {
        let mut h = PlayerHealth::new();
        let mut effects = ActiveEffects::default();
        let absorption = |amplifier, duration| ActiveEffect {
            id: ABSORPTION_EFFECT.to_string(),
            amplifier,
            duration,
            ambient: false,
            show_particles: true,
            show_icon: true,
        };
        effects.add(absorption(0, 100));
        h.sync_absorption_effect(&effects);
        assert_eq!(h.absorption_amount(), 4.0);
        assert!(h.apply_damage(1.5));
        assert_eq!(h.health, 20.0, "l'absorption encaisse avant les PV");
        assert!((h.absorption_amount() - 2.5).abs() < 1e-5);
        // Rafraîchissement même niveau : aucun point rendu.
        effects.add(absorption(0, 200));
        h.sync_absorption_effect(&effects);
        assert!((h.absorption_amount() - 2.5).abs() < 1e-5);
        // Niveau supérieur : retire 4 (2,5 → 0) puis ajoute 8.
        effects.add(absorption(1, 50));
        h.sync_absorption_effect(&effects);
        assert_eq!(h.absorption_amount(), 8.0);
        h.invulnerable = 0;
        assert!(h.apply_damage(10.0));
        assert_eq!(h.absorption_amount(), 0.0);
        assert_eq!(h.health, 18.0, "8 absorbés, 2 aux PV");
        // Retrait : rien à retirer, reste à 0.
        effects.remove(ABSORPTION_EFFECT);
        h.sync_absorption_effect(&effects);
        assert_eq!(h.absorption_amount(), 0.0);
    }

    /// Sans effet d'absorption, `tick_effects` remet l'absorption à zéro
    /// (`AbsoptionMobEffect.removeAttributeModifiers`) ; l'effet présent la
    /// conserve.
    #[test]
    fn absorption_suit_la_duree_de_l_effet() {
        let mut h = PlayerHealth::new();
        h.set_absorption(8.0);
        let with = effects_with(ABSORPTION_EFFECT, 1);
        h.tick_effects(&with);
        assert_eq!(h.absorption_amount(), 8.0, "effet actif : conservée");
        h.tick_effects(&ActiveEffects::default());
        assert_eq!(h.absorption_amount(), 0.0, "effet absent : dissipée");
    }

    // ── Bouclier (`ShieldItem` / `LivingEntity.isBlocking`) ────────────────

    /// Bouclier en cours d'utilisation avec `remaining` ticks restants.
    fn shield_use(remaining: i32) -> ItemUse {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = crate::minecraft_data::item_id_by_name("shield").unwrap() as u16;
        ItemUse {
            item_id: id,
            is_item: true,
            remaining,
            duration: 72000,
        }
    }

    /// `isBlocking` exige 5 ticks écoulés (`duration - remaining >= 5`).
    #[test]
    fn blocage_effectif_apres_5_ticks() {
        let mut h = PlayerHealth::new();
        h.use_item = Some(shield_use(72000));
        assert!(h.is_using_shield());
        assert!(!h.is_blocking(), "tick 0 : pas encore de blocage");
        h.use_item = Some(shield_use(72000 - 4));
        assert!(!h.is_blocking(), "4 ticks : pas encore");
        h.use_item = Some(shield_use(72000 - SHIELD_EFFECTIVE_BLOCK_DELAY));
        assert!(h.is_blocking(), "5 ticks : blocage effectif");
        // Un autre item (arc) ne bloque pas.
        h.use_item = Some(ItemUse {
            item_id: 0,
            is_item: true,
            remaining: 0,
            duration: 72000,
        });
        assert!(!h.is_blocking());
    }

    /// Cône Java : source devant (dot < 0) bloquée, derrière non, et
    /// exactement à 90° non bloquée (`dot == 0`).
    #[test]
    fn cone_du_bouclier_avant_arriere_et_90_degres() {
        let mut h = PlayerHealth::new();
        h.use_item = Some(shield_use(72000 - SHIELD_EFFECTIVE_BLOCK_DELAY));
        let player = [0.0, 64.0, 0.0];
        let view = [0.0, 0.0, 1.0]; // regard +Z
        assert!(h.is_damage_source_blocked([0.0, 64.0, 3.0], player, view, false), "devant");
        assert!(!h.is_damage_source_blocked([0.0, 64.0, -3.0], player, view, false), "derrière");
        assert!(!h.is_damage_source_blocked([3.0, 64.0, 0.0], player, view, false), "90° exact");
        // Diagonale avant (45°) bloquée.
        assert!(h.is_damage_source_blocked([2.0, 64.0, 2.0], player, view, false), "45° avant");
        // Le tag `BYPASSES_SHIELD` ignore le blocage.
        assert!(!h.is_damage_source_blocked([0.0, 64.0, 3.0], player, view, true));
    }

    /// Sans blocage actif, aucune source n'est bloquée (non-régression).
    #[test]
    fn sans_bouclier_aucun_blocage() {
        let h = PlayerHealth::new();
        assert!(!h.is_blocking());
        assert!(!h.is_damage_source_blocked(
            [0.0, 64.0, 3.0],
            [0.0, 64.0, 0.0],
            [0.0, 0.0, 1.0],
            false
        ));
    }

    /// `hurtCurrentlyUsedShield` : `1 + floor(damage)` si `damage >= 3`.
    #[test]
    fn durabilite_bouclier_vanilla() {
        assert_eq!(PlayerHealth::shield_durability_loss(0.0), 0);
        assert_eq!(PlayerHealth::shield_durability_loss(2.99), 0);
        assert_eq!(PlayerHealth::shield_durability_loss(3.0), 4);
        assert_eq!(PlayerHealth::shield_durability_loss(7.9), 8);
        assert_eq!(SHIELD_MAX_DAMAGE, 336);
    }

    /// `ElytraItem.isFlyEnabled` : 432 de durabilité, le point 431 (avant
    /// rupture) désactive le vol.
    #[test]
    fn durabilite_elytre_vanilla() {
        assert_eq!(ELYTRA_MAX_DAMAGE, 432);
        assert!(elytra_is_fly_enabled(0));
        assert!(elytra_is_fly_enabled(430));
        assert!(!elytra_is_fly_enabled(431));
        assert!(!elytra_is_fly_enabled(432));
    }

    /// Résistance (`getDamageAfterMagicAbsorb`), Health Boost (`MAX_HEALTH`)
    /// et Hunger (`exhaustion` par tick) : attributs recalculés par
    /// `tick_effects`.
    #[test]
    fn effets_resistance_health_boost_et_hunger() {
        let mut h = PlayerHealth::new();
        h.set_resistance_multiplier(0.6);
        assert!(h.apply_damage(5.0));
        assert!(
            (h.health - (PLAYER_MAX_HEALTH - 3.0)).abs() < 1e-4,
            "5 × 0,6 = 3 dégâts : {}",
            h.health
        );
        // Bypass Résistance (out_of_world) : dégâts pleins.
        let mut h = PlayerHealth::new();
        h.set_resistance_multiplier(0.6);
        assert!(h.apply_damage_armored_epf_res(5.0, 0.0, 0.0, 0.0, 0, true));
        assert!((h.health - (PLAYER_MAX_HEALTH - 5.0)).abs() < 1e-4);

        let mut h = PlayerHealth::new();
        h.health = 10.0;
        h.set_max_health(PLAYER_MAX_HEALTH + 8.0);
        h.heal(20.0);
        assert_eq!(h.health, 28.0, "Health Boost II : 28 PV max");
        h.set_max_health(PLAYER_MAX_HEALTH);
        assert_eq!(h.health, PLAYER_MAX_HEALTH, "retrait borne aux PV max");

        let mut effects = ActiveEffects::default();
        effects.add(ActiveEffect {
            id: crate::entity::effect::HUNGER_EFFECT.to_string(),
            amplifier: 1,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        let mut h = PlayerHealth::new();
        h.tick_effects(&effects);
        assert!(
            (h.food.exhaustion_level() - 0.01).abs() < 1e-6,
            "Hunger II : 0,005 × 2"
        );
    }

    /// Protection au feu (`ProtectionEnchantment.getFireAfterDampener`) :
    /// la durée d'embrasement est réduite de 15 % par niveau.
    #[test]
    fn protection_au_feu_reduit_l_embrasement() {
        let mut h = PlayerHealth::new();
        h.set_fire_protection_level(1);
        h.set_seconds_on_fire(5);
        assert_eq!(h.fire_ticks, 85, "100 − floor(100 × 1 × 0,15)");
        h.set_fire_protection_level(4);
        h.fire_ticks = 0;
        h.set_seconds_on_fire(15);
        assert_eq!(h.fire_ticks, 120, "300 − floor(300 × 4 × 0,15)");
        // Une brûlure plus courte ne remplace pas une plus longue (max).
        h.set_fire_protection_level(0);
        h.set_seconds_on_fire(5);
        assert_eq!(h.fire_ticks, 120);
    }

    /// Persistance de la survie : `to_saved`/`restore_from_saved` conservent
    /// PV, absorption, invulnérabilité, feu, cooldowns, air/gel ; les
    /// attributs d'effets (Health Boost/Résistance) sont recalculés.
    #[test]
    fn saved_health_roundtrip() {
        let mut h = PlayerHealth::new();
        h.health = 13.5;
        h.set_absorption(4.5);
        h.invulnerable = 7;
        h.fire_ticks = 33;
        h.shield_cooldown = 12;
        h.add_item_cooldown(10, 15);
        h.breath.set_air(120);
        h.breath.set_ticks_frozen(9);
        h.breath.set_tick_count(4321);
        h.use_item = Some(ItemUse {
            item_id: 10,
            is_item: true,
            remaining: 17,
            duration: 32,
        });
        h.effect_timers.poison = 5;
        h.effect_timers.wither = 6;
        h.effect_timers.regeneration = 7;
        let saved = h.to_saved();
        let mut effects = ActiveEffects::default();
        effects.add(ActiveEffect {
            id: crate::entity::effect::HEALTH_BOOST_EFFECT.to_string(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        let mut restored = PlayerHealth::new();
        restored.restore_from_saved(&saved, &effects);
        assert_eq!(restored.max_health(), PLAYER_MAX_HEALTH + 4.0);
        assert_eq!(restored.health, 13.5);
        assert_eq!(restored.absorption_amount(), 4.5);
        assert_eq!(restored.invulnerable, 7);
        assert_eq!(restored.fire_ticks, 33);
        assert_eq!(restored.shield_cooldown, 12);
        assert_eq!(restored.item_cooldown(10), 15);
        assert_eq!(restored.breath.air(), 120);
        assert_eq!(restored.breath.ticks_frozen(), 9);
        assert_eq!(restored.breath.tick_count(), 4321);
        assert_eq!(restored.use_item, h.use_item);
        assert_eq!(restored.effect_timers, h.effect_timers);
    }
    /// `LivingEntity.tick` (l. 2208-2239) : retrait progressif des flèches et
    /// des dards plantés (`20 × (30 − count)` ticks par retrait).
    #[test]
    fn fleches_et_dards_plantes_decrivent_en_vanilla() {
        let mut h = PlayerHealth::new();
        assert_eq!(h.arrow_count, 0);
        assert_eq!(h.stinger_count, 0);
        h.arrow_count = 2;
        // Premier tick : removeArrowTime = 20 × (30 − 2) = 560, puis −1.
        h.tick();
        assert_eq!(h.arrow_count, 2);
        assert_eq!(h.remove_arrow_time, 559);
        // 558 ticks plus tard : encore 2 (temps restant 1 après le tick 559).
        for _ in 0..558 {
            h.tick();
        }
        assert_eq!(h.arrow_count, 2);
        assert_eq!(h.remove_arrow_time, 1);
        h.tick();
        assert_eq!(h.arrow_count, 1, "un retrait à l'échéance");
        // Nouveau délai pour la dernière flèche : 20 × (30 − 1) = 580 ticks.
        h.tick();
        assert_eq!(h.remove_arrow_time, 579);
        for _ in 0..579 {
            h.tick();
        }
        assert_eq!(h.arrow_count, 0, "dernière flèche retirée");
        assert_eq!(h.remove_arrow_time, 0);

        h.stinger_count = 1;
        h.tick();
        assert_eq!(h.stinger_count, 1);
        assert_eq!(h.remove_stinger_time, 579);
        for _ in 0..579 {
            h.tick();
        }
        assert_eq!(h.stinger_count, 0);

        // Non persisté : reset/restauration repartent de zéro.
        h.arrow_count = 3;
        h.reset();
        assert_eq!(h.arrow_count, 0);
        assert_eq!(h.remove_arrow_time, 0);
        assert_eq!(h.stinger_count, 0);
    }

}
