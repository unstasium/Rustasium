// entity/ai/targeting.rs — `TargetingConditions` + buts de ciblage Vanilla 1.20.1 (V1).
//
// Source de vérité :
//   - `mcp_reborn/src/main/java/net/minecraft/world/entity/ai/targeting/TargetingConditions.java`
//   - `mcp_reborn/src/main/java/net/minecraft/world/entity/ai/sensing/Sensing.java`
//   - `net/minecraft/world/entity/ai/goal/target/*.java` (décompilé
//     `output.jar` : `TargetGoal`, `NearestAttackableTargetGoal`,
//     `HurtByTargetGoal`, `ResetUniversalAngerTargetGoal`,
//     `NonTameRandomTargetGoal`, `OwnerHurtByTargetGoal`,
//     `OwnerHurtTargetGoal`, `DefendVillageTargetGoal`,
//     `NearestAttackableWitchTargetGoal`, `NearestHealableRaiderTargetGoal`) ;
//   - `LivingEntity.java` (`canAttack`, `canAttackType`, `isAlliedTo`,
//     `getVisibilityPercent`, `canBeSeenAsEnemy`, `getLastHurtByMob`…),
//     `Mob.java` (`getTarget`/`setTarget`, `getSensing`, `canAttackType`),
//     `TamableAnimal.java`, `AbstractIllager.java`, `Wolf.java`, etc.
//
// Portage :
//   - `TargetingConditions` : `isCombat` (`forCombat`/`forNonCombat`), `range`,
//     `checkLineOfSight`, `testInvisible`, `selector` ; `test(attacker, target)`
//     vérifie vivant, prédicat, `canAttack`/`canAttackType`/`isAlliedTo`,
//     portée `max(range × visibilité, 2.0)` au carré, ligne de vue paresseuse
//     via `Sensing` (cache par tick indexé par identifiant stable) ;
//   - `Sensing` : cache `seen`/`unseen` vidé par `tick()` (appelé dans
//     `serverAiStep`, avant les sélecteurs) ;
//   - buts de ciblage : `TargetGoal` (base : `mustSee`, `unseenMemoryTicks`
//     défaut 60 → `reducedTickDelay` = 30, raiders/furtifs 300 → 150 ;
//     `canContinueToUse` : `canAttack`, `distance² ≤ FOLLOW_RANGE²`,
//     `setTarget` ; `stop` → `setTarget(null)` ; `mustReach` est conservé
//     dans les spécifications mais, en 1.20.1, `NearestAttackableTargetGoal`
//     ne consulte pas `TargetGoal.canAttack` et `HurtByTargetGoal`/`Owner*`
//     passent `false` — comme la source décompilée, aucun but câblé ne
//     l'utilise),
//     `NearestAttackableTargetGoal` (`randomInterval = reducedTickDelay(10)`
//     → `nextInt(5) != 0` skip ; AABB `inflate(range, 4.0, range)` ; cible la
//     plus proche), `NonTameRandomTargetGoal`, `HurtByTargetGoal`
//     (`lastHurtByMobTimestamp` != timestamp, `RULE_UNIVERSAL_ANGER`,
//     `toIgnoreDamage`, `alertOthers` AABB `inflate(range, 10, range)` +
//     `NO_CREATIVE_OR_SPECTATOR`, même classe, `toIgnoreAlert`),
//     `ResetUniversalAngerTargetGoal` (`RULE_UNIVERSAL_ANGER`,
//     `wasHurtByPlayer`, `stopBeingAngry` + alerte des mêmes types),
//     `OwnerHurtByTargetGoal` / `OwnerHurtTargetGoal` (animal apprivoisé non
//     assis, `wantsToAttack`, horodatage du propriétaire),
//     `DefendVillageTargetGoal` (réputation villageois ≤ -100, portée 64,
//     AABB `inflate(10, 8, 10)`).
//
// Écarts documentés :
//   - `isWithinRestriction` (`Mob.canReach` de `TargetGoal`, rayon de
//     restriction −1 par défaut) : toujours vrai (pas de zone de restriction) ;
//   - `mustReach` (cache `reducedTickDelay(10 + rand(5))`, dernier nœud à
//     ≤ 1.5 blocs) : champ conservé par fidélité mais inutilisé, car aucun
//     but câblé n'appelle `TargetGoal.canAttack` avec `mustReach = true`
//     (en 1.20.1 `NearestAttackableTargetGoal` passe par
//     `Level.getNearestEntity`, pas par `canAttack(target, conditions)`) ;
//   - les `Team`/scoreboards et `MobType` ne sont pas modélisés :
//     `isAlliedTo` couvre les animaux apprivoisés (propriétaire = joueur) et
//     les illagers entre eux (`Pillager`/`Vindicator`/`Evoker`/`Illusioner`,
//     `isAlliedTo` Java sans équipe) ;
//   - `getVisibilityPercent` : 0.8 accroupi, 0.07 invisible (couverture
//     d'armure minimale 0.1) ; les têtes de mobs (`SKELETON_SKULL`…) ne sont
//     pas prises en compte ;
//   - `TargetingConditions::test` ne modélise pas l'invulnérabilité
//     (`LivingEntity.isInvulnerable`) ; le joueur spectateur est déjà absent
//     du snapshot et le créatif reste ciblable (cf. `entity_view.rs`) ;
//   - `NearestAttackableWitchTargetGoal` (sorcière : `canAttack` piloté par
//     la boisson ET le cooldown du but de soin) et
//     `NearestHealableRaiderTargetGoal` (`HealableRaider`, priorité 2 de la
//     sorcière) sont câblés ; le cooldown de 200 ticks réduits (100) vit dans
//     `TargetGoalState::cooldown` et est décrémenté par `Mob::tick_witch`
//     comme `Witch.aiStep` (`healRaidersGoal.decrementCooldown`), ce qui
//     bloque `NearestAttackableWitchTargetGoal` tant qu'il est > 0 ;
//   - `EndermanLookForPlayerGoal` : le délai `aggroTime` de 5 ticks après
//     début du regard est déjà porté par `AiState::stare_ticks` (compteur du
//     tick d'enderman) ; le but de ciblage utilise ce prédicat ;
//   - `VindicatorJohnnyAttackGoal` est porté par `NearestSpec::johnny_only`
//     (nom « Johnny », NBT `Johnny`) ; `LivingEntity::attackable` est vrai
//     pour tous les mobs du moteur (l'ArmorStand n'est pas un `EntitySnapshot`)
//     ; les cibles Fox (`DefendTrustedTargetGoal`, lapins/tortues/poissons
//     selon la variante) sont portées : la confiance ne modélise que le
//     joueur local (`fox_trusted`, `owner_last_hurt_by`), les UUID distants
//     restent en NBT ; `ShulkerDefenseAttackGoal` exige une équipe (jamais
//     ciblé ici) ;
//   - `OwnerHurtTargetGoal` lit `AiState::owner_last_hurt_mob` (mémoire du
//     propriétaire miroitée sur chaque animal apprivoisé par
//     `app/gameplay.rs` au coup de mêlée, faute d'identité du joueur dans
//     `PlayerPhysics`) ; `OwnerHurtByTargetGoal` lit `owner_last_hurt_by` ;
//   - le tirage `nextInt(randomInterval)` de `NearestAttackableTargetGoal`
//     utilise `AiState::target_rng`, flux dédié au `targetSelector` (Vanilla
//     partage `mob.getRandom()`) pour ne pas décaler le flux RNG historique
//     des mobs et des tests existants ; `ResetUniversalAngerTargetGoal` et
//     `HurtByTargetGoal.alertOthers` appliqués via `apply_target_alerts` après
//     la boucle des ticks (différé d'au plus un tick, comme les diffusions
//     Brain).

use std::collections::HashSet;

use cgmath::InnerSpace;

use crate::entity::registry::MobKind;
use crate::entity::ai::entity_view::{EntityId, EntitySnapshot};
use crate::entity::ai::goal::{GoalFlags, GoalMeta};

/// Cache de ligne de vue par tick — `Sensing.java` (1.20.1).
///
/// `seen` et `unseen` sont des ensembles d'IDs d'entités (`IntOpenHashSet`
/// Java) ; `tick()` les vide (`Mob.serverAiStep` avant les sélecteurs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sensing {
    seen: HashSet<EntityId>,
    unseen: HashSet<EntityId>,
}

impl Sensing {
    pub fn new() -> Self {
        Self::default()
    }

    /// `Sensing.tick()`.
    pub fn tick(&mut self) {
        self.seen.clear();
        self.unseen.clear();
    }

    /// `Sensing.hasLineOfSight(Entity)` : cache paresseux par entité ;
    /// `compute` n'est appelé qu'en cas de miss (même résultat mis en cache
    /// pour le reste du tick).
    pub fn has_line_of_sight<F: FnOnce() -> bool>(&mut self, id: EntityId, compute: F) -> bool {
        if self.seen.contains(&id) {
            return true;
        }
        if self.unseen.contains(&id) {
            return false;
        }
        let flag = compute();
        if flag {
            self.seen.insert(id);
        } else {
            self.unseen.insert(id);
        }
        flag
    }

    /// Entrée en cache : `Some(true)` vu, `Some(false)` pas vu, `None` miss.
    pub fn cached(&self, id: EntityId) -> Option<bool> {
        if self.seen.contains(&id) {
            Some(true)
        } else if self.unseen.contains(&id) {
            Some(false)
        } else {
            None
        }
    }
}

/// Prédicat `TargetingConditions.selector` (enum de prédicats Vanilla portés).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetPredicate {
    #[default]
    Any,
    /// `Turtle.BABY_ON_LAND_SELECTOR` : bébé et hors de l'eau.
    BabyOnLand,
    /// `NeutralMob::isAngryAt(joueur)` (colère persistante / regard enderman).
    AngryAtPlayer,
    /// `instanceof Enemy` (`is_enemy_instance` du registre).
    Enemy,
    /// `IronGolem` : `instanceof Enemy && !(instanceof Creeper)`.
    IronGolemFoe,
    /// `Slime` / `Ghast` : `|target.y − self.y| ≤ 4`.
    VerticalFour,
    /// `Drowned.okTarget` : nuit ou cible dans l'eau.
    DrownedOkTarget,
    /// `Guardian.GuardianAttackSelector` : (joueur | squid | axolotl) et d² > 9.
    GuardianAttack,
    /// `Ravager` villageois : `!target.isBaby()`.
    NotBaby,
    /// `Wolf.PREY_SELECTOR` : mouton, lapin ou renard.
    WolfPrey,
    /// `Llama.LlamaAttackWolfGoal` : loup non apprivoisé.
    UntamedWolf,
    /// `EnderMan.EndermanLookForPlayerGoal.isAngerInducing` : joueur qui
    /// regarde l'enderman ou en colère contre lui.
    EndermanLook,
    /// `Fox.landTargetGoal` : poule ou lapin.
    FoxLandPrey,
    /// `Fox.fishTargetGoal` : `AbstractSchoolingFish`.
    SchoolingFish,
    /// `Shulker.ShulkerDefenseAttackGoal` : `instanceof Enemy`.
    ShulkerDefense,
    /// `Witch.NearestHealableRaiderTargetGoal` :
    /// `hasActiveRaid && target != Witch` (cible de classe `Raider`).
    RaidHealable,
}

/// Classe de cible (équivalent des `Class<T>`/`EntityTypeTest` Java).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetClass {
    Player,
    LivingEntity,
    Mob,
    Animal,
    AbstractVillager,
    Villager,
    IronGolem,
    Turtle,
    AbstractSkeleton,
    Endermite,
    Chicken,
    Rabbit,
    Wolf,
    Fox,
    Axolotl,
    Raider,
    AbstractIllager,
    AbstractPiglin,
    Drowned,
    Guardian,
    Squid,
    Shulker,
    ZombifiedPiglin,
    Zombie,
    Monster,
    AbstractFish,
    AbstractSchoolingFish,
    Pillager,
    Evoker,
    Vindicator,
    Vex,
    Illusioner,
    Zoglin,
    Cat,
    Ocelot,
    Polarbear,
    Llama,
    Creeper,
    Spider,
    Skeleton,
}

impl TargetClass {
    /// `Class.isInstance` pour un `MobKind` ou le joueur (`None`).
    pub fn matches(self, kind: Option<MobKind>) -> bool {
        match (self, kind) {
            (TargetClass::Player, None) => true,
            (TargetClass::LivingEntity, _) => true,
            (TargetClass::Player, Some(_)) => false,
            (_, None) => false,
            (TargetClass::Mob, Some(_)) => true,
            (TargetClass::Animal, Some(k)) => is_animal(k),
            (TargetClass::AbstractVillager, Some(k)) => {
                matches!(k, MobKind::Villager | MobKind::WanderingTrader)
            }
            (TargetClass::Villager, Some(k)) => k == MobKind::Villager,
            (TargetClass::IronGolem, Some(k)) => k == MobKind::IronGolem,
            (TargetClass::Turtle, Some(k)) => k == MobKind::Turtle,
            (TargetClass::AbstractSkeleton, Some(k)) => {
                matches!(k, MobKind::Skeleton | MobKind::Stray | MobKind::WitherSkeleton)
            }
            (TargetClass::Skeleton, Some(k)) => k == MobKind::Skeleton,
            (TargetClass::Endermite, Some(k)) => k == MobKind::Endermite,
            (TargetClass::Chicken, Some(k)) => k == MobKind::Chicken,
            (TargetClass::Rabbit, Some(k)) => k == MobKind::Rabbit,
            (TargetClass::Wolf, Some(k)) => k == MobKind::Wolf,
            (TargetClass::Fox, Some(k)) => k == MobKind::Fox,
            (TargetClass::Axolotl, Some(k)) => k == MobKind::Axolotl,
            (TargetClass::Raider, Some(k)) => crate::entity::mob::is_raider_kind(k),
            (TargetClass::AbstractIllager, Some(k)) => {
                matches!(
                    k,
                    MobKind::Pillager
                        | MobKind::Vindicator
                        | MobKind::Evoker
                        | MobKind::Illusioner
                )
            }
            (TargetClass::AbstractPiglin, Some(k)) => {
                matches!(k, MobKind::Piglin | MobKind::PiglinBrute)
            }
            (TargetClass::Drowned, Some(k)) => k == MobKind::Drowned,
            (TargetClass::Guardian, Some(k)) => {
                matches!(k, MobKind::Guardian | MobKind::ElderGuardian)
            }
            (TargetClass::Squid, Some(k)) => matches!(k, MobKind::Squid | MobKind::GlowSquid),
            (TargetClass::Shulker, Some(k)) => k == MobKind::Shulker,
            (TargetClass::ZombifiedPiglin, Some(k)) => k == MobKind::ZombifiedPiglin,
            (TargetClass::Zombie, Some(k)) => kind_is_instance_of(MobKind::Zombie, k),
            (TargetClass::Monster, Some(k)) => is_monster_class(k),
            (TargetClass::AbstractFish, Some(k)) => is_abstract_fish(k),
            (TargetClass::AbstractSchoolingFish, Some(k)) => {
                matches!(k, MobKind::Cod | MobKind::Salmon | MobKind::TropicalFish)
            }
            (TargetClass::Pillager, Some(k)) => k == MobKind::Pillager,
            (TargetClass::Evoker, Some(k)) => k == MobKind::Evoker,
            (TargetClass::Vindicator, Some(k)) => k == MobKind::Vindicator,
            (TargetClass::Vex, Some(k)) => k == MobKind::Vex,
            (TargetClass::Illusioner, Some(k)) => k == MobKind::Illusioner,
            (TargetClass::Zoglin, Some(k)) => k == MobKind::Zoglin,
            (TargetClass::Cat, Some(k)) => k == MobKind::Cat,
            (TargetClass::Ocelot, Some(k)) => k == MobKind::Ocelot,
            (TargetClass::Polarbear, Some(k)) => k == MobKind::PolarBear,
            (TargetClass::Llama, Some(k)) => matches!(k, MobKind::Llama | MobKind::TraderLlama),
            (TargetClass::Creeper, Some(k)) => k == MobKind::Creeper,
            (TargetClass::Spider, Some(k)) => matches!(k, MobKind::Spider | MobKind::CaveSpider),
        }
    }
}

/// Hiérarchie Java simplifiée : `child` est-il une instance de la classe de
/// `parent` (`parent.getClass().isAssignableFrom(child.getClass())`) ?
pub fn kind_is_instance_of(parent: MobKind, child: MobKind) -> bool {
    if parent == child {
        return true;
    }
    match parent {
        MobKind::Zombie => matches!(
            child,
            MobKind::Husk | MobKind::Drowned | MobKind::ZombieVillager | MobKind::ZombifiedPiglin
        ),
        MobKind::Spider => child == MobKind::CaveSpider,
        MobKind::Llama => child == MobKind::TraderLlama,
        MobKind::Squid => child == MobKind::GlowSquid,
        MobKind::Guardian => child == MobKind::ElderGuardian,
        _ => false,
    }
}

/// `Animal` (Vanilla `net.minecraft.world.entity.animal.Animal`).
pub fn is_animal(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Axolotl
            | MobKind::Bee
            | MobKind::Camel
            | MobKind::Cat
            | MobKind::Chicken
            | MobKind::Cow
            | MobKind::Donkey
            | MobKind::Fox
            | MobKind::Frog
            | MobKind::Goat
            | MobKind::Hoglin
            | MobKind::Horse
            | MobKind::Llama
            | MobKind::Mooshroom
            | MobKind::Mule
            | MobKind::Ocelot
            | MobKind::Panda
            | MobKind::Parrot
            | MobKind::Pig
            | MobKind::PolarBear
            | MobKind::Rabbit
            | MobKind::Sheep
            | MobKind::SkeletonHorse
            | MobKind::Sniffer
            | MobKind::Strider
            | MobKind::TraderLlama
            | MobKind::Turtle
            | MobKind::Wolf
            | MobKind::ZombieHorse
    )
}

/// `AbstractFish` (poissons + têtard).
pub fn is_abstract_fish(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Cod
            | MobKind::Salmon
            | MobKind::TropicalFish
            | MobKind::Pufferfish
            | MobKind::Tadpole
    )
}

/// `Monster` Java (classe `Monster`, pas l'interface `Enemy`) : monstres du
/// registre hors `Slime`/`MagmaCube`/`Ghast`/`Shulker`/`Phantom`/`EnderDragon`
/// (qui implémentent `Enemy` sans hériter de `Monster`).
pub fn is_monster_class(kind: MobKind) -> bool {
    kind.category() == crate::entity::registry::MobCategory::Monster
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

/// `EntitySelector.NO_CREATIVE_OR_SPECTATOR` : en mono-joueur le joueur est
/// poursuivi même en créatif (targetable côté app) et le spectateur est omis.
#[inline]
pub fn no_creative_or_spectator(entity: &EntitySnapshot) -> bool {
    !entity.is_player() || entity.alive
}

/// `LivingEntity.getVisibilityPercent(Entity)` (1.20.1).
pub fn visibility_percent(target: &EntitySnapshot) -> f64 {
    let mut d0 = 1.0f64;
    if target.sneaking {
        d0 *= 0.8;
    }
    if target.invisible {
        // `getArmorCoverPercentage` minimal 0.1 × 0.7.
        d0 *= 0.7 * 0.1;
    }
    d0
}

/// `LivingEntity.canAttack` (+ surcharges `TamableAnimal`, `AbstractIllager`).
pub fn can_attack(
    attacker: &EntitySnapshot,
    target: &EntitySnapshot,
    difficulty: i32,
) -> bool {
    if target.is_player() && difficulty == 0 {
        // Difficulté Peaceful : aucun mob n'attaque le joueur.
        return false;
    }
    if !target.can_be_seen_as_enemy() {
        return false;
    }
    // `TamableAnimal.canAttack` : `isOwnedBy(target) ? false : super`.
    if attacker.tame && target.is_player() {
        return false;
    }
    // `AbstractIllager.canAttack` : jamais un villageois bébé.
    if let (Some(ak), Some(tk)) = (attacker.kind, target.kind) {
        if matches!(
            ak,
            MobKind::Pillager | MobKind::Vindicator | MobKind::Evoker | MobKind::Illusioner
        ) && matches!(tk, MobKind::Villager | MobKind::WanderingTrader)
            && target.baby
        {
            return false;
        }
    }
    true
}

/// `LivingEntity.canAttackType` (+ `Mob` base et `IronGolem`, `Phantom`).
pub fn can_attack_type(attacker: &EntitySnapshot, target: &EntitySnapshot) -> bool {
    let Some(ak) = attacker.kind else {
        return true;
    };
    if target.kind == Some(MobKind::Ghast) {
        // `Mob.canAttackType` : `type != EntityType.GHAST`.
        return false;
    }
    if ak == MobKind::IronGolem {
        if attacker.player_created && target.is_player() {
            return false;
        }
        if target.kind == Some(MobKind::Creeper) {
            return false;
        }
    }
    true
}

/// `Entity.isAlliedTo(Entity)` : équipes absentes ; couvre
/// `TamableAnimal.isAlliedTo` (propriétaire = joueur) et les surcharges des
/// illagers (`Pillager`/`Vindicator`/`Evoker`/`Illusioner` alliés entre eux).
pub fn is_allied_to(attacker: &EntitySnapshot, target: &EntitySnapshot) -> bool {
    if attacker.tame && target.is_player() {
        return true;
    }
    if let (Some(ak), Some(tk)) = (attacker.kind, target.kind) {
        let illager = |k: MobKind| {
            matches!(
                k,
                MobKind::Pillager | MobKind::Vindicator | MobKind::Evoker | MobKind::Illusioner
            )
        };
        if illager(ak) && illager(tk) {
            return true;
        }
    }
    false
}

/// `Wolf.wantsToAttack(target, owner)` (1.20.1) ; les autres `TamableAnimal`
/// retournent `true`.
pub fn wants_to_attack(attacker: &EntitySnapshot, target: &EntitySnapshot) -> bool {
    if attacker.kind != Some(MobKind::Wolf) {
        return true;
    }
    match target.kind {
        Some(MobKind::Creeper) | Some(MobKind::Ghast) => false,
        Some(MobKind::Wolf) => {
            // `return !wolf.isTame() || wolf.getOwner() != owner` : propriétaire
            // unique (joueur) → un loup apprivoisé est allié, un loup sauvage
            // est attaquable.
            !target.tame
        }
        Some(_) if target.horse_tamed => false,
        Some(_) => !target.tame,
        None => {
            // Cible joueur : `owner.canHarmPlayer(player)` — même joueur →
            // le propriétaire ne se frappe pas lui-même (le ciblage ne
            // produit jamais le joueur comme dernier blessé du joueur).
            true
        }
    }
}

/// `TargetingConditions.java` : conditions de sélection de cible.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetingConditions {
    is_combat: bool,
    range: f64,
    check_line_of_sight: bool,
    test_invisible: bool,
    selector: Option<TargetPredicate>,
}

impl TargetingConditions {
    fn new(is_combat: bool) -> Self {
        Self {
            is_combat,
            range: -1.0,
            check_line_of_sight: true,
            test_invisible: true,
            selector: None,
        }
    }

    /// `TargetingConditions.forCombat()`.
    pub fn for_combat() -> Self {
        Self::new(true)
    }

    /// `TargetingConditions.forNonCombat()`.
    pub fn for_non_combat() -> Self {
        Self::new(false)
    }

    /// `TargetingConditions.DEFAULT` (`forCombat()`).
    pub fn default_combat() -> Self {
        Self::for_combat()
    }

    /// `TargetingConditions.copy()`.
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// `TargetingConditions.range(double)`.
    pub fn range(mut self, range: f64) -> Self {
        self.range = range;
        self
    }

    /// `TargetingConditions.ignoreLineOfSight()`.
    pub fn ignore_line_of_sight(mut self) -> Self {
        self.check_line_of_sight = false;
        self
    }

    /// `TargetingConditions.ignoreInvisibilityTesting()`.
    pub fn ignore_invisibility_testing(mut self) -> Self {
        self.test_invisible = false;
        self
    }

    /// `TargetingConditions.selector(Predicate)`.
    pub fn selector(mut self, selector: Option<TargetPredicate>) -> Self {
        self.selector = selector;
        self
    }

    pub fn is_combat(&self) -> bool {
        self.is_combat
    }

    pub fn configured_range(&self) -> f64 {
        self.range
    }

    pub fn checks_line_of_sight(&self) -> bool {
        self.check_line_of_sight
    }

    pub fn tests_invisibility(&self) -> bool {
        self.test_invisible
    }

    pub fn selected_predicate(&self) -> Option<TargetPredicate> {
        self.selector
    }

    /// `TargetingConditions.test(LivingEntity attacker, LivingEntity target)`.
    ///
    /// `attacker == None` est le cas `level.getNearestPlayer(conditions, null)`
    /// (vérifie `canBeSeenAsEnemy` et difficulté ≠ Peaceful en combat).
    pub fn test(
        &self,
        access: &mut dyn TargetingAccess,
        attacker: Option<&EntitySnapshot>,
        target: &EntitySnapshot,
    ) -> bool {
        if let Some(a) = attacker {
            if a.id == target.id {
                return false;
            }
        }
        if !target.can_be_seen_by_anyone() {
            return false;
        }
        if let Some(pred) = self.selector {
            if !access.selector_matches(pred, attacker, target) {
                return false;
            }
        }
        match attacker {
            None => {
                if self.is_combat
                    && (!target.can_be_seen_as_enemy() || access.difficulty() == 0)
                {
                    return false;
                }
            }
            Some(a) => {
                if self.is_combat
                    && (!can_attack(a, target, access.difficulty())
                        || !can_attack_type(a, target)
                        || is_allied_to(a, target))
                {
                    return false;
                }
                if self.range > 0.0 {
                    let d0 = if self.test_invisible {
                        visibility_percent(target)
                    } else {
                        1.0
                    };
                    let d1 = (self.range * d0).max(2.0);
                    let d2 = (target.position - a.position).magnitude2() as f64;
                    if d2 > d1 * d1 {
                        return false;
                    }
                }
                if self.check_line_of_sight && a.kind.is_some() {
                    if !access.has_line_of_sight(a, target) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// Accès hôte de `TargetingConditions::test` (difficulté, `Sensing`, prédicats
/// dépendant de l'état vivant du mob attaquant).
pub trait TargetingAccess {
    fn difficulty(&self) -> i32 {
        2
    }

    fn has_line_of_sight(
        &mut self,
        attacker: &EntitySnapshot,
        target: &EntitySnapshot,
    ) -> bool;

    fn selector_matches(
        &mut self,
        predicate: TargetPredicate,
        attacker: Option<&EntitySnapshot>,
        target: &EntitySnapshot,
    ) -> bool;
}

/// Implémentation par défaut des prédicats purement basés sur les snapshots
/// (le reste est délégué à l'hôte : colère, regard, expiration, raids).
pub fn static_predicate_matches(
    predicate: TargetPredicate,
    attacker: Option<&EntitySnapshot>,
    target: &EntitySnapshot,
) -> Option<bool> {
    Some(match predicate {
        TargetPredicate::Any => true,
        TargetPredicate::BabyOnLand => target.baby && !target.in_water,
        TargetPredicate::Enemy => target
            .kind
            .is_some_and(crate::entity::mob::is_enemy_instance),
        TargetPredicate::IronGolemFoe => target.kind.is_some_and(|k| {
            crate::entity::mob::is_enemy_instance(k) && k != MobKind::Creeper
        }),
        TargetPredicate::VerticalFour => attacker.is_some_and(|a| {
            (target.position.y - a.position.y).abs() <= 4.0
        }),
        TargetPredicate::GuardianAttack => {
            let is_prey = target.is_player()
                || matches!(target.kind, Some(MobKind::Squid | MobKind::GlowSquid | MobKind::Axolotl));
            is_prey
                && attacker.is_some_and(|a| {
                    (target.position - a.position).magnitude2() > 9.0
                })
        }
        TargetPredicate::NotBaby => !target.baby,
        TargetPredicate::WolfPrey => matches!(
            target.kind,
            Some(MobKind::Sheep | MobKind::Rabbit | MobKind::Fox)
        ),
        TargetPredicate::UntamedWolf => {
            target.kind == Some(MobKind::Wolf) && !target.tame
        }
        TargetPredicate::FoxLandPrey => matches!(
            target.kind,
            Some(MobKind::Chicken | MobKind::Rabbit)
        ),
        TargetPredicate::SchoolingFish => matches!(
            target.kind,
            Some(MobKind::Cod | MobKind::Salmon | MobKind::TropicalFish)
        ),
        TargetPredicate::ShulkerDefense => target
            .kind
            .is_some_and(crate::entity::mob::is_enemy_instance),
        // Prédicats dépendant de l'état vivant du mob / du monde.
        TargetPredicate::AngryAtPlayer
        | TargetPredicate::DrownedOkTarget
        | TargetPredicate::EndermanLook
        | TargetPredicate::RaidHealable => return None,
    })
}

// ── Buts de ciblage ─────────────────────────────────────────────────────────

/// Paramètres supplémentaires de `NearestAttackableTargetGoal` (surcharges de
/// classes internes : Enderman, ours polaire, araignée, shulker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NearestExtra {
    None,
    /// `EnderMan.EndermanLookForPlayerGoal` (regard + colère).
    EndermanLook,
    /// `PolarBear.PolarBearAttackPlayersGoal` : adulte et bébé ours polaire à
    /// ≤ (8, 4, 8).
    PolarBearAttackPlayers,
    /// `Spider.SpiderTargetGoal` : lumière dépendante < 0.5.
    SpiderDark,
    /// `Shulker.ShulkerNearestAttackGoal` : difficulté ≠ Peaceful.
    ShulkerNearest,
    /// `Shulker.ShulkerDefenseAttackGoal` : équipe requise (absente → jamais).
    ShulkerDefense,
    /// `NearestAttackableWitchTargetGoal` : la sorcière n'attaque pas tant
    /// qu'elle boit (`setCanAttack(!isDrinking)`).
    WitchNotDrinking,
    /// `Rabbit` : cibles de lapin tueur (`setVariant(EVIL)` uniquement).
    KillerRabbit,
}

/// Spécification de `NearestAttackableTargetGoal` / `NonTameRandomTargetGoal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NearestSpec {
    pub class: TargetClass,
    /// `reducedTickDelay(randomInterval)` déjà réduit (10 → 5, 5 → 3, 20 → 10).
    /// 0 = aucune vérification aléatoire (`nextInt(0)` n'est pas appelé).
    pub random_interval: i32,
    pub must_see: bool,
    pub must_reach: bool,
    /// `unseenMemoryTicks` (60 par défaut, 300 pour les raiders/évocateurs).
    pub unseen_memory_ticks: i32,
    /// `getFollowDistance()` = `FOLLOW_RANGE × facteur` (1.0 par défaut,
    /// 0.5 pour `PolarBearAttackPlayersGoal`, 0.25 pour `LlamaAttackWolfGoal`).
    pub follow_factor: f32,
    pub predicate: TargetPredicate,
    /// `NonTameRandomTargetGoal` : inactif si apprivoisé (`isTame()`).
    pub non_tame: bool,
    /// `VindicatorJohnnyAttackGoal` : but actif seulement si le vindicator est
    /// « Johnny » (Vindicator.java:211-213).
    pub johnny_only: bool,
    pub extra: NearestExtra,
}

impl NearestSpec {
    pub const fn new(class: TargetClass) -> Self {
        Self {
            class,
            random_interval: 5,
            must_see: false,
            must_reach: false,
            unseen_memory_ticks: 60,
            follow_factor: 1.0,
            predicate: TargetPredicate::Any,
            non_tame: false,
            johnny_only: false,
            extra: NearestExtra::None,
        }
    }

    pub const fn interval(mut self, random_interval: i32) -> Self {
        self.random_interval = random_interval;
        self
    }

    pub const fn must_see(mut self, must_see: bool) -> Self {
        self.must_see = must_see;
        self
    }

    pub const fn must_reach(mut self, must_reach: bool) -> Self {
        self.must_reach = must_reach;
        self
    }

    pub const fn unseen(mut self, ticks: i32) -> Self {
        self.unseen_memory_ticks = ticks;
        self
    }

    pub const fn follow_factor(mut self, factor: f32) -> Self {
        self.follow_factor = factor;
        self
    }

    pub const fn predicate(mut self, predicate: TargetPredicate) -> Self {
        self.predicate = predicate;
        self
    }

    pub const fn non_tame(mut self, non_tame: bool) -> Self {
        self.non_tame = non_tame;
        self
    }

    pub const fn johnny_only(mut self) -> Self {
        self.johnny_only = true;
        self
    }

    pub const fn extra(mut self, extra: NearestExtra) -> Self {
        self.extra = extra;
        self
    }
}

/// Spécification de `HurtByTargetGoal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HurtBySpec {
    /// Classes dont les dégâts sont ignorés (`toIgnoreDamage`).
    pub ignore_damage: &'static [TargetClass],
    /// `setAlertOthers(...)`.
    pub alert_others: bool,
    /// Classes ignorées par l'alerte (`toIgnoreAlert`, vide = aucune).
    pub ignore_alert: &'static [TargetClass],
    /// `PolarBear.PolarBearHurtByTargetGoal` : un bébé alerte puis s'arrête ;
    /// seuls les adultes sont alertés.
    pub baby_alerts_only: bool,
}

impl HurtBySpec {
    pub const fn new(ignore_damage: &'static [TargetClass]) -> Self {
        Self {
            ignore_damage,
            alert_others: false,
            ignore_alert: &[],
            baby_alerts_only: false,
        }
    }

    pub const fn alert(mut self) -> Self {
        self.alert_others = true;
        self
    }

    pub const fn alert_ignoring(mut self, ignore_alert: &'static [TargetClass]) -> Self {
        self.alert_others = true;
        self.ignore_alert = ignore_alert;
        self
    }
}

/// Spécification de `ResetUniversalAngerTargetGoal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetAngerSpec {
    pub alert_others_of_same_type: bool,
}

/// Type de but de ciblage (partie statique, copiable dans les tables).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetGoalKind {
    Nearest(NearestSpec),
    /// `NearestHealableRaiderTargetGoal` (sorcière, `Witch.java:59-61`) :
    /// `canUse` exige `cooldown <= 0`, un tirage `nextBoolean`, un raid actif
    /// et une cible raider non-sorcière (`RaidHealable`) ; `start` arme le
    /// cooldown `reducedTickDelay(200)` et bloque le ciblage des joueurs.
    HealableRaider(NearestSpec),
    HurtBy(HurtBySpec),
    ResetUniversalAnger(ResetAngerSpec),
    OwnerHurtBy,
    OwnerHurtTarget,
    DefendVillage,
    /// `Fox.DefendTrustedTargetGoal` (Fox.java:685-732) : le renard défend un
    /// joueur de confiance (`Trusted` NBT) qui vient d'être blessé. Le moteur
    /// ne porte que le joueur local comme entité de confiance (`owner_last_hurt_by`
    /// miroir de `LivingEntity.lastHurtByMob` du joueur, alimenté par l'app).
    DefendTrusted,
    /// `Vex.VexCopyOwnerTargetGoal` (Vex.java:271-286) : le Vex recopie la
    /// cible de son propriétaire (`Vex.owner`, l'Évocateur qui l'a invoqué) si
    /// elle passe `TargetingConditions.forNonCombat().ignoreLineOfSight()
    /// .ignoreInvisibilityTesting()`. Priorité 2 du `targetSelector` de Vex.
    VexCopyOwnerTarget,
    /// `TraderLlama.TraderLlamaDefendWanderingTraderGoal` (TraderLlama.java:
    /// 112-145) : un lama marchand en laisse vers un `WanderingTrader` prend
    /// pour cible le dernier mob qui a blessé le marchand (`getLastHurtByMob`),
    /// si son horodatage a changé et que `TargetingConditions.DEFAULT` passe.
    DefendWanderingTrader,
}

/// État mutable d'un but de ciblage (champs Vanilla du but : `target`,
/// `reachCache`, `reachCacheTime`, `unseenTicks`, `timestamp`, …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TargetGoalState {
    /// `NearestAttackableTargetGoal.target` (`f_26050_`) ou `TargetGoal.target`
    /// (`f_26137_`, `targetMob`).
    pub target: Option<EntityId>,
    pub unseen_memory_ticks: i32,
    pub unseen_ticks: i32,
    /// `0 = EMPTY_REACH_CACHE`, `1 = CAN_REACH_CACHE`, `2 = CANT_REACH_CACHE`.
    pub reach_cache: i8,
    pub reach_cache_time: i32,
    /// `HurtByTargetGoal.timestamp` / `OwnerHurt*TargetGoal.timestamp`.
    pub timestamp: i32,
    /// `ResetUniversalAngerTargetGoal.lastHurtByPlayerTimestamp`.
    pub last_hurt_by_player_timestamp: i32,
    /// `NearestHealableRaiderTargetGoal.cooldown` (`f_26085_`, décrémenté par
    /// `Witch.aiStep` via `Mob::tick_witch`).
    pub cooldown: i32,
}

/// But de ciblage enregistré dans le `targetSelector`.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetGoal {
    pub kind: TargetGoalKind,
    pub state: TargetGoalState,
}

impl TargetGoal {
    pub fn new(kind: TargetGoalKind) -> Self {
        let unseen_memory_ticks = match kind {
            TargetGoalKind::Nearest(spec) | TargetGoalKind::HealableRaider(spec) => {
                spec.unseen_memory_ticks
            }
            TargetGoalKind::HurtBy(_) => 60,
            _ => 60,
        };
        Self {
            kind,
            state: TargetGoalState {
                unseen_memory_ticks,
                ..TargetGoalState::default()
            },
        }
    }

    pub fn spec_priority(&self) -> i32 {
        0
    }
}

impl GoalMeta for TargetGoal {
    fn flags(&self) -> GoalFlags {
        // Tous les buts de `goal/target` appellent `setFlags(EnumSet.of(TARGET))`
        // sauf `ResetUniversalAngerTargetGoal` (aucun drapeau).
        match self.kind {
            TargetGoalKind::ResetUniversalAnger(_) => GoalFlags::NONE,
            _ => GoalFlags::TARGET,
        }
    }

    fn is_interruptable(&self) -> bool {
        true
    }

    fn requires_update_every_tick(&self) -> bool {
        false
    }
}

/// Entrée d'une table `targetSelector` (`addGoal(priorité, but)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetGoalSpec {
    pub priority: i32,
    pub kind: TargetGoalKind,
}

/// Sucre syntaxique des tables : `tg(2, TargetGoalKind::...)`.
pub const fn tg(priority: i32, kind: TargetGoalKind) -> TargetGoalSpec {
    TargetGoalSpec { priority, kind }
}

/// Événements inter-mobs émis par les buts de ciblage (le tick d'un mob ne
/// voit pas les autres entités : l'app les applique après la boucle, comme
/// `BrainBroadcast`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetAlert {
    /// `HurtByTargetGoal.alertOther` → `other.setTarget(target)`.
    SetTarget(EntityId),
    /// `ResetUniversalAngerTargetGoal` → `((NeutralMob)other).stopBeingAngry()`.
    StopBeingAngry,
    /// `Raider.HoldGroundAttackGoal.start/stop` : `raider.setTarget(target)`
    /// (remplace la cible existante) et, à l'arrêt, `setAggressive(true)`.
    HoldGroundShout { target: EntityId, aggressive: bool },
}

/// Vérifie qu'un `EntitySnapshot` correspond à `class` (helper).
pub fn class_matches(class: TargetClass, snapshot: &EntitySnapshot) -> bool {
    class.matches(snapshot.kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::entity_view::EntitySnapshot;
    use crate::entity::registry::MobKind;
    use cgmath::Vector3;

    fn snap(id: u64, kind: Option<MobKind>, x: f32, y: f32, z: f32) -> EntitySnapshot {
        EntitySnapshot {
            id: EntityId(id),
            index: if kind.is_some() { Some((id - 1) as usize) } else { None },
            kind,
            position: Vector3::new(x, y, z),
            width: 0.6,
            height: 1.8,
            eye_height: 1.62,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            on_ground: true,
            alive: true,
            health: 20.0,
            max_health: 20.0,
            baby: false,
            in_water: false,
            tame: false,
            horse_tamed: false,
            sitting: false,
            sneaking: false,
            invisible: false,
            player_created: false,
            target: None,
            last_hurt_by_mob: None,
            last_hurt_by_mob_timestamp: 0,
            despawn_delay: 0,
            player_reputation: None,
            wants_golem: false,
            leashed: false,
            caravan_head: None,
            has_caravan_tail: false,
            knockback_resistance: 0.0,
            can_join_patrol: false,
        }
    }

    struct TestAccess {
        difficulty: i32,
        los: bool,
        los_calls: usize,
    }

    impl TargetingAccess for TestAccess {
        fn difficulty(&self) -> i32 {
            self.difficulty
        }
        fn has_line_of_sight(
            &mut self,
            _attacker: &EntitySnapshot,
            _target: &EntitySnapshot,
        ) -> bool {
            self.los_calls += 1;
            self.los
        }
        fn selector_matches(
            &mut self,
            predicate: TargetPredicate,
            attacker: Option<&EntitySnapshot>,
            target: &EntitySnapshot,
        ) -> bool {
            static_predicate_matches(predicate, attacker, target).unwrap_or(false)
        }
    }

    fn access(los: bool) -> TestAccess {
        TestAccess {
            difficulty: 2,
            los,
            los_calls: 0,
        }
    }

    /// `TargetingConditions.test` : cible vivante, portée, minimum 2.0 et
    /// visibilité d'une cible accroupie (×0.8).
    #[test]
    fn targeting_conditions_portee_et_visibilite() {
        let zombie = snap(1, Some(MobKind::Zombie), 0.0, 0.0, 0.0);
        let target = snap(2, Some(MobKind::Cow), 9.0, 0.0, 0.0);
        let cond = TargetingConditions::for_combat().range(10.0);
        let mut a = access(true);
        assert!(cond.test(&mut a, Some(&zombie), &target), "9 ≤ 10");
        // Cible accroupie : visibilité 0.8 → portée effective 8.
        let mut sneaking = target.clone();
        sneaking.sneaking = true;
        assert!(!cond.test(&mut a, Some(&zombie), &sneaking), "9 > 8");
        // `ignoreInvisibilityTesting` ignore la visibilité réduite.
        let cond2 = cond.copy().ignore_invisibility_testing();
        assert!(cond2.test(&mut a, Some(&zombie), &sneaking));
        // Minimum 2.0 même avec une portée de 1.
        let t1 = snap(2, Some(MobKind::Cow), 1.9, 0.0, 0.0);
        let t2 = snap(2, Some(MobKind::Cow), 2.1, 0.0, 0.0);
        let short = TargetingConditions::for_combat().range(1.0);
        assert!(short.test(&mut a, Some(&zombie), &t1));
        assert!(!short.test(&mut a, Some(&zombie), &t2));
    }

    /// Combat : UP, mort, même entité, alliés, `canAttackType` (Ghast,
    /// creeper/golem créé par joueur), difficulté Peaceful.
    #[test]
    fn targeting_conditions_combat_et_alliances() {
        let zombie = snap(1, Some(MobKind::Zombie), 0.0, 0.0, 0.0);
        let cow = snap(2, Some(MobKind::Cow), 3.0, 0.0, 0.0);
        let cond = TargetingConditions::for_combat().range(16.0);
        let mut a = access(true);
        assert!(cond.test(&mut a, Some(&zombie), &cow));
        // Même entité.
        assert!(!cond.test(&mut a, Some(&zombie), &zombie));
        // Cible morte.
        let mut dead = cow.clone();
        dead.alive = false;
        assert!(!cond.test(&mut a, Some(&zombie), &dead));
        // Ghast : `Mob.canAttackType` = false.
        let ghast = snap(3, Some(MobKind::Ghast), 3.0, 0.0, 0.0);
        assert!(!cond.test(&mut a, Some(&zombie), &ghast));
        // Loup apprivoisé : allié au joueur.
        let mut wolf = snap(3, Some(MobKind::Wolf), 3.0, 0.0, 0.0);
        wolf.tame = true;
        let player = snap(0, None, 3.0, 0.0, 0.0);
        assert!(!cond.test(&mut a, Some(&wolf), &player));
        // Golem de fer créé par un joueur / creeper.
        let mut golem = snap(4, Some(MobKind::IronGolem), 0.0, 0.0, 0.0);
        golem.player_created = true;
        assert!(!cond.test(&mut a, Some(&golem), &player));
        let creeper = snap(5, Some(MobKind::Creeper), 3.0, 0.0, 0.0);
        assert!(!cond.test(&mut a, Some(&golem), &creeper));
        // Difficulté Peaceful : le joueur n'est pas une cible de combat.
        let mut peaceful = access(true);
        peaceful.difficulty = 0;
        assert!(!cond.test(&mut peaceful, Some(&zombie), &player));
        assert!(!cond.test(&mut peaceful, None, &player));
        // Attaquant absent (`getNearestPlayer(conditions, null)`).
        assert!(cond.test(&mut a, None, &cow));
        let mut dead2 = cow.clone();
        dead2.alive = false;
        assert!(!cond.test(&mut a, None, &dead2));
    }

    /// Ligne de vue : `checkLineOfSight` par défaut (lazy via l'accesseur),
    /// `ignoreLineOfSight` la coupe, et l'accesseur n'est pas appelé hors
    /// ligne de vue.
    #[test]
    fn targeting_conditions_ligne_de_vue_et_ignore() {
        let zombie = snap(1, Some(MobKind::Zombie), 0.0, 0.0, 0.0);
        let cow = snap(2, Some(MobKind::Cow), 3.0, 0.0, 0.0);
        let cond = TargetingConditions::for_combat().range(16.0);
        let mut blocked = access(false);
        assert!(!cond.test(&mut blocked, Some(&zombie), &cow));
        assert_eq!(blocked.los_calls, 1);
        let ignore = cond.copy().ignore_line_of_sight();
        assert!(ignore.test(&mut blocked, Some(&zombie), &cow));
        assert_eq!(blocked.los_calls, 1, "pas de nouvel appel LOS");
        // Prédicat `BabyOnLand` (Turtle.BABY_ON_LAND_SELECTOR).
        let mut baby = cow.clone();
        baby.baby = true;
        let cond = cond.selector(Some(TargetPredicate::BabyOnLand));
        let mut open = access(true);
        assert!(cond.test(&mut open, Some(&zombie), &baby));
        assert!(!cond.test(&mut open, Some(&zombie), &cow));
        let mut wet = baby.clone();
        wet.in_water = true;
        assert!(!cond.test(&mut open, Some(&zombie), &wet));
    }

    /// `TargetingConditions::test` appelle la ligne de vue seulement si
    /// l'attaquant est un Mob, et `Sensing` met en cache par identifiant.
    #[test]
    fn sensing_cache_par_tick() {
        let mut sensing = Sensing::new();
        let id = EntityId::mob(42);
        let mut calls = 0;
        assert!(sensing.has_line_of_sight(id, || {
            calls += 1;
            true
        }));
        assert!(sensing.has_line_of_sight(id, || {
            calls += 1;
            false
        }));
        assert_eq!(calls, 1, "cache hit");
        assert_eq!(sensing.cached(id), Some(true));
        sensing.tick();
        assert_eq!(sensing.cached(id), None);
        assert!(!sensing.has_line_of_sight(id, || {
            calls += 1;
            false
        }));
        assert!(!sensing.has_line_of_sight(id, || {
            calls += 1;
            true
        }));
        assert_eq!(calls, 2);
        assert_eq!(sensing.cached(id), Some(false));
    }

    /// Classes de cible : hiérarchies Vanilla (Zombie, Raider, Animal,…).
    #[test]
    fn classes_de_cible_vanilla() {
        assert!(TargetClass::Player.matches(None));
        assert!(!TargetClass::Player.matches(Some(MobKind::Zombie)));
        assert!(TargetClass::Zombie.matches(Some(MobKind::Husk)));
        assert!(TargetClass::Zombie.matches(Some(MobKind::ZombifiedPiglin)));
        assert!(!TargetClass::Zombie.matches(Some(MobKind::Skeleton)));
        assert!(TargetClass::Raider.matches(Some(MobKind::Pillager)));
        assert!(TargetClass::Raider.matches(Some(MobKind::Ravager)));
        assert!(!TargetClass::Raider.matches(Some(MobKind::Zombie)));
        assert!(TargetClass::AbstractIllager.matches(Some(MobKind::Evoker)));
        assert!(!TargetClass::AbstractIllager.matches(Some(MobKind::Witch)));
        assert!(!TargetClass::AbstractIllager.matches(Some(MobKind::Ravager)));
        assert!(TargetClass::AbstractPiglin.matches(Some(MobKind::Piglin)));
        assert!(TargetClass::AbstractPiglin.matches(Some(MobKind::PiglinBrute)));
        assert!(!TargetClass::AbstractPiglin.matches(Some(MobKind::ZombifiedPiglin)));
        assert!(TargetClass::AbstractVillager.matches(Some(MobKind::WanderingTrader)));
        assert!(TargetClass::AbstractSkeleton.matches(Some(MobKind::WitherSkeleton)));
        assert!(TargetClass::Guardian.matches(Some(MobKind::ElderGuardian)));
        assert!(TargetClass::Animal.matches(Some(MobKind::Sheep)));
        assert!(TargetClass::Monster.matches(Some(MobKind::Zombie)));
        assert!(!TargetClass::Monster.matches(Some(MobKind::Slime)));
        // Alliances illagers (Pillager.isAlliedTo).
        let pillager = snap(1, Some(MobKind::Pillager), 0.0, 0.0, 0.0);
        let vindicator = snap(2, Some(MobKind::Vindicator), 1.0, 0.0, 0.0);
        let zombie = snap(3, Some(MobKind::Zombie), 1.0, 0.0, 0.0);
        assert!(is_allied_to(&pillager, &vindicator));
        assert!(!is_allied_to(&pillager, &zombie));
    }

    /// `Wolf.wantsToAttack` : `target instanceof AbstractHorse && isTamed()`
    /// → `false` (loup épargne cheval/âne/llama/chameau apprivoisés, attaque
    /// les sauvages).
    #[test]
    fn loup_epargne_les_equides_apprives() {
        let wolf = snap(1, Some(MobKind::Wolf), 0.0, 0.0, 0.0);
        let mut horse = snap(2, Some(MobKind::Horse), 2.0, 0.0, 0.0);
        assert!(wants_to_attack(&wolf, &horse), "cheval sauvage attaquable");
        horse.horse_tamed = true;
        assert!(!wants_to_attack(&wolf, &horse), "cheval apprivoisé épargné");
        let mut llama = snap(3, Some(MobKind::Llama), 2.0, 0.0, 0.0);
        llama.horse_tamed = true;
        assert!(!wants_to_attack(&wolf, &llama));
        let mut camel = snap(4, Some(MobKind::Camel), 2.0, 0.0, 0.0);
        camel.horse_tamed = true;
        assert!(!wants_to_attack(&wolf, &camel));
    }
}
