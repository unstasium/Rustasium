// entity/damage_source.rs — Source de dégâts et message de mort du joueur
// (portage fidèle de `DamageSource.getLocalizedDeathMessage` /
// `DamageTypes` / `CombatTracker.getDeathMessage`, Minecraft Java 1.20.1).
//
// Ce module est **pur** : il ne touche ni au monde ni à l'UI. Il décrit la
// dernière source de dégâts subie par le joueur local (`DamageCause` +
// auteur / arme renommée / crédit de mise à mort / distance de chute) et
// construit le message de mort exactement comme Vanilla :
//
//   · `DamageTypes.java` : chaque type de dégâts a un `msgId` (`inFire`,
//     `cactus`, `fall`, `mob`, `player`, `explosion`, `explosion.player`…)
//     qui forme la clé `death.attack.<msgId>` ;
//   · `DamageSource.getLocalizedDeathMessage` :
//       - sans entité auteur ni directe : `death.attack.<msgId>`
//         (`%1$s` = victime) ou `death.attack.<msgId>.player`
//         (`%1$s`, `%2$s` = crédit de mise à mort) si un crédit existe ;
//       - avec entité : `death.attack.<msgId>.item` (`%1$s`, `%2$s`, `%3$s`)
//         **uniquement si l'arme tenue a un nom personnalisé**
//         (`ItemStack.hasCustomHoverName()` — un objet non renommé n'ajoute
//         pas de suffixe `.item`, comportement Vanilla surprenant mais exact),
//         sinon `death.attack.<msgId>` (`%1$s`, `%2$s`).
//   · `CombatTracker.getDeathMessage` : pour le type `fall`
//     (`DeathMessageType.FALL_VARIANTS`), une chute significative
//     (`fallDistance > 5.0`) utilise `death.fell.accident.<fallLocation>`
//     (`generic`, `ladder`, `vines`, `weeping_vines`, `twisting_vines`,
//     `scaffolding`, `other_climbable`, `water`) au lieu de `death.attack.fall`.
//   · `DeathMessageType.INTENTIONAL_GAME_DESIGN` (`bad_respawn_point`) :
//     `death.attack.badRespawnPoint.message` avec `[Intentional Game Design]`.
//
//   · `CombatTracker` complet (`recordDamage`, `getMostSignificantFall`,
//     `getFallMessage`) : liste des `CombatEntry` (source, dégâts, localisation
//     et distance de chute), messages `death.fell.accident.*`,
//     `death.fell.assist` / `.item`, `death.fell.finish` / `.item`,
//     `death.fell.killer`, sélection de la chute la plus significative
//     (`IS_FALL` = `fall`/`stalagmite`, `ALWAYS_MOST_SIGNIFICANT_FALL` =
//     `out_of_world`).
//   · `FallLocation` (`blockToFallLocation` / `getCurrentFallLocation`) :
//     la physique du joueur mémorise `lastClimbablePos` (bloc grimpable aux
//     pieds, effacé à l'atterrissage comme `LivingEntity.checkFallDamage`) et
//     la localisation est capturée à chaque touche (`ladder`, `vines`,
//     `weeping_vines`, `twisting_vines`, `scaffolding`, `other_climbable`,
//     `water`, sinon `generic` pour une chute significative).
//
// Écarts documentés :
//   · les composants stylés (`Component.withStyle`, hover event
//     `death.attack.message_too_long`, lien cliquable de
//     `bad_respawn_point`) ne sont pas modélisés : le message est du texte
//     brut dans le chat ;
//   · `CombatTracker.recheckStatus` est piloté par l'horloge de jeu de l'app
//     (`PlayerHealth::tick_combat_tracker` via `level_render_ticks`, cadence
//     Vanilla de 20 ticks, purge à 100 ticks hors combat et 300 en combat) ;
//     `onEnterCombat`/`onLeaveCombat` ne font qu'armer/terminer l'état local
//     (mono-joueur, aucun paquet réseau à émettre). Les entrées restent
//     transitoires (non sauvegardées) et sont aussi remises à zéro au
//     respawn/chargement (`PlayerHealth::reset`).
//
// Persistance : transitoire comme Vanilla (`CombatTracker` n'est pas sauvé),
// porté par `PlayerHealth::combat_tracker` (et `last_damage_source` conservé
// comme miroir de la dernière entrée).

/// `DamageEffects` (1.20.1, `DamageEffects.java`) : effet sonore d'une
/// blessure (`Player.getHurtSound` → `damageSource.type().effects().sound()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageEffects {
    Hurt,
    Thorns,
    Drowning,
    Burning,
    Poking,
    Freezing,
}

impl DamageEffects {
    /// `DamageEffects.getSerializedName`.
    pub const fn id(self) -> &'static str {
        match self {
            DamageEffects::Hurt => "hurt",
            DamageEffects::Thorns => "thorns",
            DamageEffects::Drowning => "drowning",
            DamageEffects::Burning => "burning",
            DamageEffects::Poking => "poking",
            DamageEffects::Freezing => "freezing",
        }
    }
}

/// `FallLocation` (1.20.1) : identifiants des messages
/// `death.fell.accident.<id>`.
pub const FALL_LOCATION_GENERIC: &str = "generic";

/// `FallLocation.blockToFallLocation(BlockState)` : classe un bloc grimpable
/// par son nom de registre (ordre exact de `FallLocation.java`).
pub fn block_to_fall_location(name: &str) -> &'static str {
    if name == "ladder" || name.ends_with("_trapdoor") {
        "ladder"
    } else if name == "vine" {
        "vines"
    } else if name == "weeping_vines" || name == "weeping_vines_plant" {
        "weeping_vines"
    } else if name == "twisting_vines" || name == "twisting_vines_plant" {
        "twisting_vines"
    } else if name == "scaffolding" {
        "scaffolding"
    } else {
        "other_climbable"
    }
}

/// `FallLocation.getCurrentFallLocation(LivingEntity)` : localisation d'après
/// le dernier bloc grimpable (`lastClimbablePos`), sinon `water` si le joueur
/// est dans l'eau, sinon `None`.
pub fn current_fall_location(
    last_climbable_block: Option<&str>,
    in_water: bool,
) -> Option<&'static str> {
    if let Some(name) = last_climbable_block {
        Some(block_to_fall_location(name))
    } else if in_water {
        Some("water")
    } else {
        None
    }
}

/// `CombatEntry` (1.20.1) : une touche enregistrée avec la distance de chute
/// et la localisation de chute au moment de l'enregistrement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombatEntry {
    pub source: DamageSource,
    pub damage: f32,
    pub fall_location: Option<&'static str>,
    pub fall_distance: f32,
}

/// `CombatTracker.RESET_DAMAGE_STATUS_TIME` : purge des entrées après 100
/// ticks sans nouveaux dégâts hors combat.
pub const RESET_DAMAGE_STATUS_TIME: i32 = 100;
/// `CombatTracker.RESET_COMBAT_STATUS_TIME` : purge après 300 ticks sans
/// dégâts pendant un combat.
pub const RESET_COMBAT_STATUS_TIME: i32 = 300;

/// `CombatTracker` (1.20.1) : journal des touches subies par le joueur local.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CombatTracker {
    pub entries: Vec<CombatEntry>,
    /// `mob.tickCount` courant (horloge de jeu pilotée par l'app).
    tick_count: i32,
    last_damage_time: i32,
    combat_start_time: i32,
    combat_end_time: i32,
    in_combat: bool,
    taking_damage: bool,
}

impl CombatTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Horloge `mob.tickCount` du tracker (transitoire, comme Vanilla).
    pub fn tick_count(&self) -> i32 {
        self.tick_count
    }

    pub fn set_tick_count(&mut self, tick: i32) {
        self.tick_count = tick;
    }

    pub fn is_in_combat(&self) -> bool {
        self.in_combat
    }

    pub fn is_taking_damage(&self) -> bool {
        self.taking_damage
    }

    /// `CombatTracker.getCombatDuration` : durée du combat courant ou du
    /// dernier combat terminé.
    pub fn get_combat_duration(&self) -> i32 {
        if self.in_combat {
            self.tick_count - self.combat_start_time
        } else {
            self.combat_end_time - self.combat_start_time
        }
    }

    /// `CombatTracker.recheckStatus` : si des dégâts ont été pris et que
    /// l'entité est morte ou que le délai (`100` hors combat, `300` en
    /// combat) est dépassé, vide le journal et sort du combat. Retourne vrai
    /// si un combat actif vient de se terminer (`onLeaveCombat`).
    pub fn recheck_status(&mut self, alive: bool) -> bool {
        let limit = if self.in_combat {
            RESET_COMBAT_STATUS_TIME
        } else {
            RESET_DAMAGE_STATUS_TIME
        };
        if self.taking_damage
            && (!alive || self.tick_count - self.last_damage_time > limit)
        {
            let was_in_combat = self.in_combat;
            self.taking_damage = false;
            self.in_combat = false;
            self.combat_end_time = self.tick_count;
            self.entries.clear();
            return was_in_combat;
        }
        false
    }

    /// `CombatTracker.recordDamage` : `recheckStatus` puis ajout d'une entrée
    /// (avec la localisation et la distance de chute fournies par l'appelant,
    /// équivalentes de `FallLocation.getCurrentFallLocation(mob)` et
    /// `mob.fallDistance`). `alive` = `mob.isAlive()` : l'entrée en combat
    /// n'a lieu que si l'entité est vivante et que la source a un auteur
    /// (`shouldEnterCombat` : `getEntity() instanceof LivingEntity`).
    pub fn record_damage_with_status(
        &mut self,
        source: DamageSource,
        damage: f32,
        fall_location: Option<&'static str>,
        fall_distance: f32,
        alive: bool,
    ) {
        self.recheck_status(alive);
        self.entries.push(CombatEntry {
            source,
            damage,
            fall_location,
            fall_distance,
        });
        self.last_damage_time = self.tick_count;
        self.taking_damage = true;
        if !self.in_combat && alive && source.attacker.is_some() {
            self.in_combat = true;
            self.combat_start_time = self.tick_count;
            self.combat_end_time = self.tick_count;
        }
    }

    /// Variante historique (entité vivante, horloge courante du tracker).
    pub fn record_damage(
        &mut self,
        source: DamageSource,
        damage: f32,
        fall_location: Option<&'static str>,
        fall_distance: f32,
    ) {
        self.record_damage_with_status(source, damage, fall_location, fall_distance, true);
    }

    /// `CombatTracker.getMostSignificantFall`.
    pub fn get_most_significant_fall(&self) -> Option<CombatEntry> {
        let mut fall_source_entry: Option<CombatEntry> = None;
        let mut fall_location_entry: Option<CombatEntry> = None;
        let mut best_fall_distance = 0.0f32;
        let mut best_fall_location_damage = 0.0f32;
        for (i, entry) in self.entries.iter().enumerate() {
            let previous = if i > 0 { Some(self.entries[i - 1]) } else { None };
            let source = entry.source;
            let always = source.cause == DamageCause::OutOfWorld;
            let is_fall = matches!(source.cause, DamageCause::Fall | DamageCause::Stalagmite);
            let f2 = if always { f32::MAX } else { entry.fall_distance };
            if (is_fall || always)
                && f2 > 0.0
                && (fall_source_entry.is_none() || f2 > best_fall_distance)
            {
                fall_source_entry = Some(if i > 0 {
                    previous.unwrap_or(*entry)
                } else {
                    *entry
                });
                best_fall_distance = f2;
            }
            if entry.fall_location.is_some()
                && (fall_location_entry.is_none() || entry.damage > best_fall_location_damage)
            {
                fall_location_entry = Some(*entry);
                best_fall_location_damage = entry.damage;
            }
        }
        if best_fall_distance > 5.0 && fall_source_entry.is_some() {
            fall_source_entry
        } else if best_fall_location_damage > 5.0 {
            fall_location_entry
        } else {
            None
        }
    }

    /// `CombatTracker.getMessageForAssistedFall` : `%1$s` = victime,
    /// `%2$s` = nom de l'entité créditée, `%3$s` = arme renommée éventuelle
    /// (main de l'entité, uniquement si `hasCustomHoverName`).
    fn assisted_fall_message(
        entry: CombatEntry,
        attacker_name: Option<&FixedName>,
        attacker_weapon: Option<&FixedName>,
        assist_keys: (&str, &str),
        victim: &str,
    ) -> String {
        let Some(attacker) = attacker_name else {
            return format_fallback("death.fell.killer", &[victim], victim);
        };
        if let Some(weapon) = attacker_weapon {
            let template = crate::minecraft_data::lang(assist_keys.0);
            if template.is_empty() {
                return format_fallback(assist_keys.0, &[victim, attacker.as_str(), weapon.as_str()], victim);
            }
            format_translation(
                template,
                &[victim, attacker.as_str(), weapon.as_str()],
            )
        } else {
            let template = crate::minecraft_data::lang(assist_keys.1);
            if template.is_empty() {
                return format_fallback(assist_keys.1, &[victim, attacker.as_str()], victim);
            }
            format_translation(template, &[victim, attacker.as_str()])
        }
    }

    /// `CombatTracker.getFallMessage(entry, killerEntity)` : `killer_source` est
    /// la source de la dernière touche (dernier `CombatEntry`), dont
    /// `getEntity()` est passé comme `p_289561_` par `getDeathMessage`.
    pub fn get_fall_message(&self, entry: CombatEntry, killer_source: DamageSource, victim: &str) -> String {
        let source = entry.source;
        let is_fall = matches!(source.cause, DamageCause::Fall | DamageCause::Stalagmite);
        let always = source.cause == DamageCause::OutOfWorld;
        if is_fall || always {
            let location = entry.fall_location.unwrap_or(FALL_LOCATION_GENERIC);
            let key = format!("death.fell.accident.{location}");
            let template = crate::minecraft_data::lang(&key);
            if template.is_empty() {
                return format_fallback(&key, &[victim], victim);
            }
            return format_translation(template, &[victim]);
        }
        let killer_name = killer_source.attacker;
        let fall_attacker = source.attacker;
        let fall_weapon = source.custom_weapon;
        if fall_attacker.is_some() && fall_attacker != killer_name {
            return Self::assisted_fall_message(
                entry,
                fall_attacker.as_ref(),
                fall_weapon.as_ref(),
                ("death.fell.assist.item", "death.fell.assist"),
                victim,
            );
        }
        if killer_name.is_some() {
            return Self::assisted_fall_message(
                entry,
                killer_name.as_ref(),
                killer_source.custom_weapon.as_ref(),
                ("death.fell.finish.item", "death.fell.finish"),
                victim,
            );
        }
        let template = crate::minecraft_data::lang("death.fell.killer");
        if template.is_empty() {
            return format_fallback("death.fell.killer", &[victim], victim);
        }
        format_translation(template, &[victim])
    }

    /// `CombatTracker.getDeathMessage`.
    pub fn get_death_message(&self, victim: &str) -> String {
        let Some(last) = self.entries.last() else {
            let template = crate::minecraft_data::lang("death.attack.generic");
            if template.is_empty() {
                return format!("{victim} died");
            }
            return format_translation(template, &[victim]);
        };
        let last_source = last.source;
        if last_source.cause == DamageCause::Fall {
            if let Some(fall_entry) = self.get_most_significant_fall() {
                return self.get_fall_message(fall_entry, last_source, victim);
            }
        }
        last_source.localized_death_message(victim)
    }
}

/// Repli local pour les clés de chute (ressources de langue absentes).
fn format_fallback(key: &str, args: &[&str], victim: &str) -> String {
    match key {
        "death.fell.killer" => format!("{victim} was doomed to fall"),
        "death.fell.assist" => format!(
            "{victim} was doomed to fall by {}",
            args.get(1).copied().unwrap_or("")
        ),
        "death.fell.assist.item" => format!(
            "{victim} was doomed to fall by {} using {}",
            args.get(1).copied().unwrap_or(""),
            args.get(2).copied().unwrap_or("")
        ),
        "death.fell.finish" => format!(
            "{victim} fell too far and was finished by {}",
            args.get(1).copied().unwrap_or("")
        ),
        "death.fell.finish.item" => format!(
            "{victim} fell too far and was finished by {} using {}",
            args.get(1).copied().unwrap_or(""),
            args.get(2).copied().unwrap_or("")
        ),
        "death.fell.accident.ladder" => format!("{victim} fell off a ladder"),
        "death.fell.accident.vines" => format!("{victim} fell off some vines"),
        "death.fell.accident.weeping_vines" => {
            format!("{victim} fell off some weeping vines")
        }
        "death.fell.accident.twisting_vines" => {
            format!("{victim} fell off some twisting vines")
        }
        "death.fell.accident.scaffolding" => format!("{victim} fell off scaffolding"),
        "death.fell.accident.other_climbable" => format!("{victim} fell while climbing"),
        "death.fell.accident.water" => format!("{victim} fell out of the water"),
        _ => format!("{victim} fell from a high place"),
    }
}

/// Type de dégâts Vanilla (`DamageTypes`), limité aux `msgId` utiles au
/// joueur local.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DamageCause {
    #[default]
    Generic,
    InFire,
    OnFire,
    Lava,
    HotFloor,
    InWall,
    Cramming,
    Drown,
    Starve,
    Cactus,
    Fall,
    FlyIntoWall,
    OutOfWorld,
    Magic,
    Wither,
    DragonBreath,
    DryOut,
    SweetBerryBush,
    Freeze,
    Stalagmite,
    FallingBlock,
    Anvil,
    FallingStalactite,
    Sting,
    Mob,
    Player,
    Arrow,
    Trident,
    Fireworks,
    Fireball,
    WitherSkull,
    Thrown,
    IndirectMagic,
    Thorns,
    Explosion,
    PlayerExplosion,
    SonicBoom,
    BadRespawnPoint,
    OutsideBorder,
    LightningBolt,
    GenericKill,
}

impl DamageCause {
    /// `DamageType` enregistré par `DamageTypes.bootstrap` → `msgId`.
    pub const fn msg_id(self) -> &'static str {
        match self {
            DamageCause::Generic => "generic",
            DamageCause::InFire => "inFire",
            DamageCause::OnFire => "onFire",
            DamageCause::Lava => "lava",
            DamageCause::HotFloor => "hotFloor",
            DamageCause::InWall => "inWall",
            DamageCause::Cramming => "cramming",
            DamageCause::Drown => "drown",
            DamageCause::Starve => "starve",
            DamageCause::Cactus => "cactus",
            DamageCause::Fall => "fall",
            DamageCause::FlyIntoWall => "flyIntoWall",
            DamageCause::OutOfWorld => "outOfWorld",
            DamageCause::Magic => "magic",
            DamageCause::Wither => "wither",
            DamageCause::DragonBreath => "dragonBreath",
            DamageCause::DryOut => "dryout",
            DamageCause::SweetBerryBush => "sweetBerryBush",
            DamageCause::Freeze => "freeze",
            DamageCause::Stalagmite => "stalagmite",
            DamageCause::FallingBlock => "fallingBlock",
            DamageCause::Anvil => "anvil",
            DamageCause::FallingStalactite => "fallingStalactite",
            DamageCause::Sting => "sting",
            DamageCause::Mob => "mob",
            DamageCause::Player => "player",
            DamageCause::Arrow => "arrow",
            DamageCause::Trident => "trident",
            DamageCause::Fireworks => "fireworks",
            DamageCause::Fireball => "fireball",
            DamageCause::WitherSkull => "witherSkull",
            DamageCause::Thrown => "thrown",
            DamageCause::IndirectMagic => "indirectMagic",
            DamageCause::Thorns => "thorns",
            DamageCause::Explosion => "explosion",
            // Enregistré avec le `msgId` `"explosion.player"` dans
            // `DamageTypes.bootstrap` (clé `death.attack.explosion.player`).
            DamageCause::PlayerExplosion => "explosion.player",
            DamageCause::SonicBoom => "sonic_boom",
            DamageCause::BadRespawnPoint => "badRespawnPoint",
            DamageCause::OutsideBorder => "outsideBorder",
            DamageCause::LightningBolt => "lightningBolt",
            DamageCause::GenericKill => "genericKill",
        }
    }

    /// `DamageTypes.bootstrap` : `DamageType.effects` (`DamageEffects`).
    /// Les types sans effet explicite retombent sur `DamageEffects.HURT`
    /// (`DamageType` constructeur par défaut).
    pub const fn effects(self) -> DamageEffects {
        match self {
            DamageCause::InFire
            | DamageCause::OnFire
            | DamageCause::Lava
            | DamageCause::HotFloor
            | DamageCause::Fireball => DamageEffects::Burning,
            DamageCause::Drown => DamageEffects::Drowning,
            DamageCause::SweetBerryBush => DamageEffects::Poking,
            DamageCause::Freeze => DamageEffects::Freezing,
            DamageCause::Thorns => DamageEffects::Thorns,
            _ => DamageEffects::Hurt,
        }
    }

    /// Correspondance depuis l'identifiant Vanilla court
    /// (`minecraft:in_fire` → `inFire`) utilisé par `/damage` et le NBT.
    pub fn from_vanilla_id(id: &str) -> Option<Self> {
        let short = id.strip_prefix("minecraft:").unwrap_or(id);
        Some(match short {
            "generic" => DamageCause::Generic,
            "in_fire" => DamageCause::InFire,
            "on_fire" | "unattributed_fireball" => DamageCause::OnFire,
            "lava" => DamageCause::Lava,
            "hot_floor" => DamageCause::HotFloor,
            "in_wall" => DamageCause::InWall,
            "cramming" => DamageCause::Cramming,
            "drown" => DamageCause::Drown,
            "starve" => DamageCause::Starve,
            "cactus" => DamageCause::Cactus,
            "fall" => DamageCause::Fall,
            "fly_into_wall" => DamageCause::FlyIntoWall,
            "out_of_world" => DamageCause::OutOfWorld,
            "magic" => DamageCause::Magic,
            "wither" => DamageCause::Wither,
            "dragon_breath" => DamageCause::DragonBreath,
            "dry_out" => DamageCause::DryOut,
            "sweet_berry_bush" => DamageCause::SweetBerryBush,
            "freeze" => DamageCause::Freeze,
            "stalagmite" => DamageCause::Stalagmite,
            "falling_block" => DamageCause::FallingBlock,
            "falling_anvil" => DamageCause::Anvil,
            "falling_stalactite" => DamageCause::FallingStalactite,
            "sting" => DamageCause::Sting,
            "mob_attack" | "mob_attack_no_aggro" | "mob_projectile" => DamageCause::Mob,
            "player_attack" => DamageCause::Player,
            "arrow" => DamageCause::Arrow,
            "trident" => DamageCause::Trident,
            "fireworks" => DamageCause::Fireworks,
            "fireball" => DamageCause::Fireball,
            "wither_skull" => DamageCause::WitherSkull,
            "thrown" => DamageCause::Thrown,
            "indirect_magic" => DamageCause::IndirectMagic,
            "thorns" => DamageCause::Thorns,
            "explosion" => DamageCause::Explosion,
            "player_explosion" => DamageCause::PlayerExplosion,
            "sonic_boom" => DamageCause::SonicBoom,
            "bad_respawn_point" => DamageCause::BadRespawnPoint,
            "outside_border" => DamageCause::OutsideBorder,
            "lightning_bolt" => DamageCause::LightningBolt,
            "generic_kill" => DamageCause::GenericKill,
            _ => return None,
        })
    }
}

/// Capacité maximale (octets UTF-8) d'un nom dans [`DamageSource`] : garde
/// `PlayerHealth` `Copy` (aucune allocation ni `Drop`). Un nom plus long est
/// tronqué à une frontière de caractère (écart documenté, les noms de joueur
/// Vanilla font au plus 16 caractères).
pub const MAX_DAMAGE_NAME_BYTES: usize = 64;

/// Chaîne courte inline `Copy` pour les noms affichés d'un [`DamageSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedName {
    len: u8,
    bytes: [u8; MAX_DAMAGE_NAME_BYTES],
}

impl FixedName {
    pub fn new(s: &str) -> Self {
        let mut bytes = [0u8; MAX_DAMAGE_NAME_BYTES];
        let mut len = 0usize;
        for ch in s.chars() {
            let n = ch.len_utf8();
            if len + n > MAX_DAMAGE_NAME_BYTES {
                break;
            }
            let mut buf = [0u8; 4];
            let encoded = ch.encode_utf8(&mut buf);
            bytes[len..len + n].copy_from_slice(encoded.as_bytes());
            len += n;
        }
        Self {
            len: len as u8,
            bytes,
        }
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

impl From<&str> for FixedName {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for FixedName {
    fn from(s: String) -> Self {
        Self::new(&s)
    }
}

/// Source de la dernière touche subie (équivalent du dernier `CombatEntry`
/// de `CombatTracker` + `DamageSource`). `Copy` (noms inline [`FixedName`])
/// pour rester un champ de `PlayerHealth` `Copy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DamageSource {
    /// Type de dégâts (`DamageSources`).
    pub cause: DamageCause,
    /// Nom affiché de l'entité auteur/directe (`getEntity()` ou
    /// `getDirectEntity()`), `None` si aucun.
    pub attacker: Option<FixedName>,
    /// Nom personnalisé de l'arme en main de l'auteur
    /// (`ItemStack.hasCustomHoverName()`), `None` sinon.
    pub custom_weapon: Option<FixedName>,
    /// Crédit de mise à mort (`getKillCredit()`) quand aucune entité n'est
    /// directement responsable (ex. joueur qui a poussé la victime dans le
    /// vide / fait tomber de haut).
    pub kill_credit: Option<FixedName>,
    /// `CombatEntry.fallDistance` : distance de chute accumulée avant le coup
    /// (sert aux variantes `death.fell.accident.*` quand > 5,0).
    pub fall_distance: f32,
    /// `DamageSource.fallLocation` (`FallLocation.id`).
    pub fall_location: Option<&'static str>,
}

impl Default for DamageSource {
    fn default() -> Self {
        Self {
            cause: DamageCause::Generic,
            attacker: None,
            custom_weapon: None,
            kill_credit: None,
            fall_distance: 0.0,
            fall_location: None,
        }
    }
}

impl DamageSource {
    pub fn new(cause: DamageCause) -> Self {
        Self {
            cause,
            ..Self::default()
        }
    }

    pub fn with_attacker(mut self, name: impl Into<FixedName>) -> Self {
        self.attacker = Some(name.into());
        self
    }

    pub fn with_custom_weapon(mut self, name: Option<String>) -> Self {
        self.custom_weapon = name.map(|n| FixedName::new(&n));
        self
    }

    pub fn with_kill_credit(mut self, name: impl Into<FixedName>) -> Self {
        self.kill_credit = Some(name.into());
        self
    }

    pub fn with_fall_distance(mut self, distance: f32) -> Self {
        self.fall_distance = distance;
        self
    }

    pub fn with_fall_location(mut self, location: &'static str) -> Self {
        self.fall_location = Some(location);
        self
    }

    /// `DamageSource.getLocalizedDeathMessage(LivingEntity)` — construit le
    /// message selon la clé, l'auteur et la présence d'une arme renommée.
    pub fn localized_death_message(&self, victim: &str) -> String {
        let base = format!("death.attack.{}", self.cause.msg_id());

        // `DeathMessageType.INTENTIONAL_GAME_DESIGN` (`bad_respawn_point`).
        if self.cause == DamageCause::BadRespawnPoint {
            let link_key = format!("{base}.link");
            let link = crate::minecraft_data::lang(&link_key);
            let link = if link.is_empty() {
                "Intentional Game Design"
            } else {
                link
            };
            return self.message_or_fallback(
                &format!("{base}.message"),
                &[victim, &format!("[{link}]")],
                victim,
            );
        }

        // `DeathMessageType.FALL_VARIANTS` : chute significative (> 5 blocs).
        if self.cause == DamageCause::Fall && self.fall_distance > 5.0 {
            let location = self.fall_location.unwrap_or("generic");
            let key = format!("death.fell.accident.{location}");
            return self.message_or_fallback(&key, &[victim], victim);
        }

        if self.attacker.is_none() {
            if let Some(credit) = self.kill_credit {
                let key = format!("{base}.player");
                return self.message_or_fallback(&key, &[victim, credit.as_str()], victim);
            }
            return self.message_or_fallback(&base, &[victim], victim);
        }

        let attacker = self.attacker.as_ref().map(|n| n.as_str()).unwrap_or("");
        if let Some(weapon) = self.custom_weapon {
            let key = format!("{base}.item");
            return self.message_or_fallback(
                &key,
                &[victim, attacker, weapon.as_str()],
                victim,
            );
        }
        self.message_or_fallback(&base, &[victim, attacker], victim)
    }

    fn message_or_fallback(&self, key: &str, args: &[&str], victim: &str) -> String {
        let template = crate::minecraft_data::lang(key);
        if template.is_empty() {
            return fallback_death_message(self, victim);
        }
        format_translation(template, args)
    }
}

/// Remplace `%1$s`, `%2$s`, `%3$s`, `%s` (séquentiel) et `%%` dans un gabarit
/// de traduction Vanilla.
pub fn format_translation(template: &str, args: &[&str]) -> String {
    let bytes = template.as_bytes();
    let mut out = String::with_capacity(template.len() + 16);
    let mut i = 0;
    let mut sequential = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'%' {
                out.push('%');
                i += 2;
                continue;
            }
            if bytes[i + 1] == b's' {
                if let Some(arg) = args.get(sequential) {
                    out.push_str(arg);
                }
                sequential += 1;
                i += 2;
                continue;
            }
            // `%N$s` (indexé 1-based).
            let mut j = i + 1;
            let mut index = 0usize;
            let mut digits = 0;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                index = index
                    .saturating_mul(10)
                    .saturating_add((bytes[j] - b'0') as usize);
                digits += 1;
                j += 1;
            }
            if digits > 0
                && j + 1 < bytes.len()
                && bytes[j] == b'$'
                && bytes[j + 1] == b's'
            {
                if index >= 1 {
                    if let Some(arg) = args.get(index - 1) {
                        out.push_str(arg);
                    }
                }
                i = j + 2;
                continue;
            }
        }
        // Copie le caractère UTF-8 complet.
        let ch = template[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Repli si les ressources de langue ne sont pas chargées (même esprit que
/// l'ancien message `%1$s died`).
fn fallback_death_message(source: &DamageSource, victim: &str) -> String {
    match (
        source.attacker.as_ref().map(|n| n.as_str()),
        source.custom_weapon.as_ref().map(|n| n.as_str()),
    ) {
        (Some(attacker), Some(weapon)) => {
            format!("{victim} was slain by {attacker} using {weapon}")
        }
        (Some(attacker), None) => format!("{victim} was slain by {attacker}"),
        _ => format!("{victim} died"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
    }

    #[test]
    fn msg_ids_vanilla_exacts() {
        data();
        assert_eq!(DamageCause::InFire.msg_id(), "inFire");
        assert_eq!(DamageCause::Lava.msg_id(), "lava");
        assert_eq!(DamageCause::Fall.msg_id(), "fall");
        assert_eq!(DamageCause::DryOut.msg_id(), "dryout");
        assert_eq!(DamageCause::PlayerExplosion.msg_id(), "explosion.player");
        assert_eq!(DamageCause::LightningBolt.msg_id(), "lightningBolt");
        assert_eq!(DamageCause::GenericKill.msg_id(), "genericKill");
        // Correspondances depuis les identifiants Vanilla.
        assert_eq!(DamageCause::from_vanilla_id("minecraft:in_fire"), Some(DamageCause::InFire));
        assert_eq!(DamageCause::from_vanilla_id("mob_attack"), Some(DamageCause::Mob));
        assert_eq!(DamageCause::from_vanilla_id("player_explosion"), Some(DamageCause::PlayerExplosion));
        assert_eq!(DamageCause::from_vanilla_id("nope"), None);
    }

    #[test]
    fn formatage_placeholders_indexes_et_sequentiels() {
        data();
        assert_eq!(
            format_translation("%1$s was shot by %2$s", &["Steve", "Skeleton"]),
            "Steve was shot by Skeleton"
        );
        assert_eq!(
            format_translation("%1$s was slain by %2$s using %3$s", &["A", "B", "Sword"]),
            "A was slain by B using Sword"
        );
        assert_eq!(format_translation("%s et %s %%", &["x", "y"]), "x et y %");
        assert_eq!(format_translation("100%% %2$s", &["a", "b"]), "100% b");
    }

    #[test]
    fn messages_sans_attaque_suivent_damage_source() {
        data();
        let generic = DamageSource::new(DamageCause::Generic);
        assert_eq!(generic.localized_death_message("Player"), "Player died");

        let drown = DamageSource::new(DamageCause::Drown);
        assert_eq!(drown.localized_death_message("Player"), "Player drowned");

        // Crédit de mise à mort sans entité directe → suffixe `.player`.
        let fall = DamageSource::new(DamageCause::Fall).with_kill_credit("Zombie");
        assert_eq!(
            fall.localized_death_message("Player"),
            "Player hit the ground too hard whilst trying to escape Zombie"
        );

        // Chute significative (> 5) → variante `death.fell.accident.*`.
        let fall_big = DamageSource::new(DamageCause::Fall)
            .with_fall_distance(12.5)
            .with_fall_location("generic");
        assert_eq!(
            fall_big.localized_death_message("Player"),
            "Player fell from a high place"
        );
        let fall_ladder = DamageSource::new(DamageCause::Fall)
            .with_fall_distance(6.0)
            .with_fall_location("ladder");
        assert_eq!(
            fall_ladder.localized_death_message("Player"),
            "Player fell off a ladder"
        );
        // Chute ≤ 5 garde `death.attack.fall`.
        let fall_small = DamageSource::new(DamageCause::Fall).with_fall_distance(5.0);
        assert_eq!(
            fall_small.localized_death_message("Player"),
            "Player hit the ground too hard"
        );
    }

    #[test]
    fn messages_avec_auteur_et_arme_renommee() {
        data();
        let mob = DamageSource::new(DamageCause::Mob).with_attacker("Zombie");
        assert_eq!(mob.localized_death_message("Player"), "Player was slain by Zombie");

        // Une arme NON renommée n'ajoute pas `.item` (comportement Vanilla).
        let plain = DamageSource::new(DamageCause::Player)
            .with_attacker("Alex")
            .with_custom_weapon(None);
        assert_eq!(plain.localized_death_message("Player"), "Player was slain by Alex");

        // Une arme renommée ajoute ` using <nom>`.
        let renamed = DamageSource::new(DamageCause::Arrow)
            .with_attacker("Alex")
            .with_custom_weapon(Some("Longbow".to_string()));
        assert_eq!(
            renamed.localized_death_message("Player"),
            "Player was shot by Alex using Longbow"
        );

        let tnt = DamageSource::new(DamageCause::PlayerExplosion).with_attacker("Zombie");
        assert_eq!(
            tnt.localized_death_message("Player"),
            "Player was blown up by Zombie"
        );
        // Explosion sans propriétaire identifiable : `death.attack.explosion`
        // (une seule place `%1$s`, le texte ignore l'entité directe).
        let unowned = DamageSource::new(DamageCause::Explosion).with_attacker("TNT");
        assert_eq!(unowned.localized_death_message("Player"), "Player blew up");

        let respawn = DamageSource::new(DamageCause::BadRespawnPoint).with_attacker("Alex");
        assert_eq!(
            respawn.localized_death_message("Player"),
            "Player was killed by [Intentional Game Design]"
        );
    }

    #[test]
    fn fall_location_classes_vanilla() {
        assert_eq!(block_to_fall_location("ladder"), "ladder");
        assert_eq!(block_to_fall_location("oak_trapdoor"), "ladder");
        assert_eq!(block_to_fall_location("vine"), "vines");
        assert_eq!(block_to_fall_location("weeping_vines"), "weeping_vines");
        assert_eq!(block_to_fall_location("weeping_vines_plant"), "weeping_vines");
        assert_eq!(block_to_fall_location("twisting_vines"), "twisting_vines");
        assert_eq!(block_to_fall_location("twisting_vines_plant"), "twisting_vines");
        assert_eq!(block_to_fall_location("scaffolding"), "scaffolding");
        assert_eq!(block_to_fall_location("cave_vines"), "other_climbable");
        assert_eq!(block_to_fall_location("cave_vines_plant"), "other_climbable");
        assert_eq!(current_fall_location(None, false), None);
        assert_eq!(current_fall_location(None, true), Some("water"));
        // Le bloc grimpable l'emporte sur l'eau (repli de getCurrentFallLocation).
        assert_eq!(current_fall_location(Some("ladder"), true), Some("ladder"));
        assert_eq!(
            current_fall_location(Some("oak_trapdoor"), false),
            Some("ladder")
        );
    }

    #[test]
    fn combat_tracker_chute_accident_et_assist_depuis_entrees() {
        data();
        use crate::entity::damage_source::DamageCause;
        let mut tracker = CombatTracker::new();
        assert_eq!(tracker.get_death_message("Player"), "Player died");

        // Chute directe significative (> 5) : accident localisé.
        tracker.record_damage(
            DamageSource::new(DamageCause::Fall).with_fall_distance(9.0),
            6.0,
            Some("ladder"),
            9.0,
        );
        assert_eq!(
            tracker.get_death_message("Player"),
            "Player fell off a ladder"
        );

        // Chute après un coup de zombie : l'entrée précédente (le coup) est
        // retenue comme chute la plus significative → `death.fell.assist`.
        let mut assist = CombatTracker::new();
        let hit = DamageSource::new(DamageCause::Mob).with_attacker("Zombie");
        assist.record_damage(hit, 2.0, None, 0.0);
        assist.record_damage(
            DamageSource::new(DamageCause::Fall).with_fall_distance(8.0),
            20.0,
            None,
            8.0,
        );
        assert_eq!(
            assist.get_death_message("Player"),
            "Player was doomed to fall by Zombie"
        );

        // Arme renommée sur l'entrée de chute (assist.item).
        let mut assist_item = CombatTracker::new();
        assist_item.record_damage(
            DamageSource::new(DamageCause::Mob)
                .with_attacker("Zombie")
                .with_custom_weapon(Some("Iron Sword".to_string())),
            2.0,
            None,
            0.0,
        );
        assist_item.record_damage(
            DamageSource::new(DamageCause::Fall).with_fall_distance(8.0),
            20.0,
            None,
            8.0,
        );
        assert_eq!(
            assist_item.get_death_message("Player"),
            "Player was doomed to fall by Zombie using Iron Sword"
        );

        // Même attaquant sur le coup final : `death.fell.finish` (+ item).
        let mut finish = CombatTracker::new();
        finish.record_damage(
            DamageSource::new(DamageCause::Mob).with_attacker("Alex"),
            2.0,
            None,
            0.0,
        );
        finish.record_damage(
            DamageSource::new(DamageCause::Fall)
                .with_attacker("Alex")
                .with_custom_weapon(Some("Bow".to_string()))
                .with_fall_distance(8.0),
            20.0,
            None,
            8.0,
        );
        assert_eq!(
            finish.get_death_message("Player"),
            "Player fell too far and was finished by Alex using Bow"
        );

        // Aucune entité identifiable : `death.fell.killer`.
        let mut killer = CombatTracker::new();
        killer.record_damage(
            DamageSource::new(DamageCause::Mob),
            2.0,
            None,
            0.0,
        );
        killer.record_damage(
            DamageSource::new(DamageCause::Fall).with_fall_distance(8.0),
            20.0,
            None,
            8.0,
        );
        assert_eq!(killer.get_death_message("Player"), "Player was doomed to fall");

        // Chute ≤ 5 : pas de variante fell, le type FALL_VARIANTS retombe sur
        // `death.attack.fall`.
        let mut small = CombatTracker::new();
        small.record_damage(
            DamageSource::new(DamageCause::Fall).with_fall_distance(5.0),
            2.0,
            None,
            5.0,
        );
        assert_eq!(small.get_death_message("Player"), "Player hit the ground too hard");
    }

    #[test]
    fn combat_tracker_stalagmite_et_chute_hors_monde() {
        data();
        let mut stalagmite = CombatTracker::new();
        stalagmite.record_damage(
            DamageSource::new(DamageCause::Stalagmite).with_fall_distance(7.0),
            10.0,
            Some("vines"),
            7.0,
        );
        // Le type `stalagmite` n'a pas FALL_VARIANTS : message localisé normal.
        assert!(stalagmite.get_death_message("Player").contains("stalagmite"));

        // `out_of_world` est ALWAYS_MOST_SIGNIFICANT_FALL : même sans
        // FALL_VARIANTS sur la dernière source, `getMostSignificantFall` le
        // retient (valeur f2 = MAX).
        let mut void_tracker = CombatTracker::new();
        void_tracker.record_damage(
            DamageSource::new(DamageCause::OutOfWorld),
            4.0,
            Some("generic"),
            0.0,
        );
        void_tracker.record_damage(
            DamageSource::new(DamageCause::Generic).with_attacker("Zombie"),
            1.0,
            None,
            0.0,
        );
        let fall = void_tracker
            .get_most_significant_fall()
            .expect("out_of_world significatif");
        assert_eq!(fall.source.cause, DamageCause::OutOfWorld);
    }

    #[test]
    fn combat_tracker_recheck_status_purge_et_combat() {
        data();
        use crate::entity::damage_source::DamageCause;
        // Combat avec auteur : seuil 300 ticks, retour au calme signalé.
        let mut tracker = CombatTracker::new();
        tracker.set_tick_count(0);
        tracker.record_damage_with_status(
            DamageSource::new(DamageCause::Mob).with_attacker("Zombie"),
            1.0,
            None,
            0.0,
            true,
        );
        assert!(tracker.is_in_combat());
        assert!(tracker.is_taking_damage());
        assert_eq!(tracker.entries.len(), 1);
        assert_eq!(tracker.get_combat_duration(), 0);
        tracker.set_tick_count(300);
        assert!(!tracker.recheck_status(true), "300 n'est pas > 300");
        assert_eq!(tracker.entries.len(), 1);
        tracker.set_tick_count(301);
        assert!(tracker.recheck_status(true), "fin du combat");
        assert!(!tracker.is_in_combat());
        assert!(!tracker.is_taking_damage());
        assert!(tracker.entries.is_empty());
        assert_eq!(tracker.get_combat_duration(), 301);

        // Hors combat (source sans auteur) : seuil 100 ticks.
        let mut calm = CombatTracker::new();
        calm.set_tick_count(10);
        calm.record_damage_with_status(
            DamageSource::new(DamageCause::Fall),
            1.0,
            None,
            0.0,
            true,
        );
        assert!(!calm.is_in_combat());
        calm.set_tick_count(110);
        assert!(!calm.recheck_status(true), "100 n'est pas > 100");
        assert_eq!(calm.entries.len(), 1);
        calm.set_tick_count(111);
        assert!(!calm.recheck_status(true), "retour au calme hors combat");
        assert!(calm.entries.is_empty());

        // Mort (`alive = false`) : purge immédiate, quel que soit le délai.
        let mut dead = CombatTracker::new();
        dead.set_tick_count(5);
        dead.record_damage_with_status(
            DamageSource::new(DamageCause::Mob).with_attacker("Zombie"),
            2.0,
            None,
            0.0,
            true,
        );
        assert!(dead.recheck_status(false));
        assert!(dead.entries.is_empty());
        assert!(!dead.is_in_combat());

        // `recordDamage` appelle `recheckStatus` avant d'empiler : une entrée
        // périmée est purgée puis remplacée par la nouvelle.
        let mut stale = CombatTracker::new();
        stale.set_tick_count(0);
        stale.record_damage_with_status(
            DamageSource::new(DamageCause::Fall),
            1.0,
            None,
            0.0,
            true,
        );
        stale.set_tick_count(500);
        stale.record_damage_with_status(
            DamageSource::new(DamageCause::Mob).with_attacker("Skeleton"),
            3.0,
            None,
            0.0,
            true,
        );
        assert_eq!(stale.entries.len(), 1, "ancienne entrée purgée");
        assert!(stale.entries[0].source.attacker.is_some());
        assert!(stale.is_in_combat());
    }

    #[test]
    fn from_vanilla_id_couvre_les_types_du_damage_command() {
        data();
        for id in [
            "in_fire",
            "lightning_bolt",
            "on_fire",
            "lava",
            "hot_floor",
            "in_wall",
            "cramming",
            "drown",
            "starve",
            "cactus",
            "fall",
            "fly_into_wall",
            "out_of_world",
            "generic",
            "magic",
            "wither",
            "dragon_breath",
            "dry_out",
            "sweet_berry_bush",
            "freeze",
            "stalagmite",
            "falling_block",
            "falling_anvil",
            "falling_stalactite",
            "sting",
            "mob_attack",
            "mob_attack_no_aggro",
            "player_attack",
            "arrow",
            "trident",
            "mob_projectile",
            "fireworks",
            "fireball",
            "unattributed_fireball",
            "wither_skull",
            "thrown",
            "indirect_magic",
            "thorns",
            "explosion",
            "player_explosion",
            "sonic_boom",
            "bad_respawn_point",
            "outside_border",
            "generic_kill",
        ] {
            assert!(
                DamageCause::from_vanilla_id(id).is_some(),
                "type /damage non résolu : {id}"
            );
        }
    }

    #[test]
    fn effets_de_degats_vanilla_1_20_1() {
        use super::DamageCause;
        use super::DamageEffects;
        // `DamageTypes.bootstrap` : seuls ces types portent un effet explicite.
        for cause in [
            DamageCause::InFire,
            DamageCause::OnFire,
            DamageCause::Lava,
            DamageCause::HotFloor,
            DamageCause::Fireball,
        ] {
            assert_eq!(cause.effects(), DamageEffects::Burning, "{cause:?}");
        }
        assert_eq!(
            DamageCause::Drown.effects(),
            DamageEffects::Drowning
        );
        assert_eq!(
            DamageCause::SweetBerryBush.effects(),
            DamageEffects::Poking
        );
        assert_eq!(DamageCause::Freeze.effects(), DamageEffects::Freezing);
        assert_eq!(DamageCause::Thorns.effects(), DamageEffects::Thorns);
        for cause in [
            DamageCause::Generic,
            DamageCause::InWall,
            DamageCause::Cramming,
            DamageCause::Starve,
            DamageCause::Cactus,
            DamageCause::Fall,
            DamageCause::FlyIntoWall,
            DamageCause::OutOfWorld,
            DamageCause::Magic,
            DamageCause::Wither,
            DamageCause::DragonBreath,
            DamageCause::DryOut,
            DamageCause::Stalagmite,
            DamageCause::FallingBlock,
            DamageCause::Anvil,
            DamageCause::FallingStalactite,
            DamageCause::Sting,
            DamageCause::Mob,
            DamageCause::Player,
            DamageCause::Arrow,
            DamageCause::Trident,
            DamageCause::Fireworks,
            DamageCause::WitherSkull,
            DamageCause::Thrown,
            DamageCause::IndirectMagic,
            DamageCause::Explosion,
            DamageCause::PlayerExplosion,
            DamageCause::SonicBoom,
            DamageCause::BadRespawnPoint,
            DamageCause::OutsideBorder,
            DamageCause::LightningBolt,
            DamageCause::GenericKill,
        ] {
            assert_eq!(cause.effects(), DamageEffects::Hurt, "{cause:?}");
        }
        assert_eq!(DamageEffects::Thorns.id(), "thorns");
        assert_eq!(DamageEffects::Drowning.id(), "drowning");
        assert_eq!(DamageEffects::Hurt.id(), "hurt");
    }
}
