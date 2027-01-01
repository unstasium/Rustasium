// entity/ai/mod.rs — IA des mobs 1.20.1 : socle GoalSelector (V0) + buts Vanilla par espèce + `targetSelector` (V1).
//
// Source de vérité : `mcp_reborn/src/main/java/net/minecraft/world/entity/`
// (Minecraft Java 1.20.1) : `ai/goal/{Goal,WrappedGoal,GoalSelector}.java`,
// `Mob.java` (`serverAiStep` l. 717-747, `tick`/`updateControlFlags`
// l. 329-347, `registerGoals`) et les classes `*Entity.java`.
//
// ── Socle V0 (`ai::goal`, `ai::selector`) ────────────────────────────────────
//   - `GoalFlags` : `MOVE=1`, `LOOK=2`, `JUMP=4`, `TARGET=8` (`Goal.Flag`,
//     ordre ordinal conservé par `iter()`) ;
//   - `GoalMeta` : `flags()`, `is_interruptable()` (défaut `true`),
//     `requires_update_every_tick()` (défaut `false`), implémentés pour `Goal`
//     selon les classes Java (cf. `impl GoalMeta for Goal`) ;
//   - `WrappedGoal` : `priority`, `is_running`, `start`/`stop` idempotents,
//     `can_be_replaced_by(other) = self.isInterruptable() && other.priority <
//     self.priority` (**priorité strictement inférieure**) ;
//   - `GoalSelector` : `available: Vec<WrappedGoal>` en **ordre d'insertion**
//     (jamais trié par priorité), `locked: [Option<usize>; 4]` (un but actif
//     verrouille chacun de ses drapeaux : exclusivité par flag, remplacement
//     stop/start dans le même goalUpdate), `disabled_flags` (`disableControlFlag`
//     / `enableControlFlag` / `setControlFlag`) ; `tick()` = goalCleanup
//     (`canContinueToUse` faux ou drapeau désactivé → `stop()`) + purge des
//     verrous inactifs + goalUpdate (parcours en ordre d'insertion :
//     drapeaux autorisés, `canBeReplacedBy` vrai pour tous les drapeaux,
//     `canUse()` vrai → `stop()` des verrouilleurs, pose des verrous, `start()`)
//     + `tickRunningGoals(true)` ; `tickRunningGoals(all=false)` ne tick que
//     les buts actifs `requiresUpdateEveryTick` ;
//   - `adjusted_tick_delay` : `d` si `requiresUpdateEveryTick`, sinon
//     `reduced_tick_delay(d) = ceil(d/2)` (`Mth.positiveCeilDiv`) ;
//   - cadence Vanilla (`Mob.serverAiStep`, Mob.java:721-738) :
//     `i = tick_monde + entity_id` (`World.ticks.now() + Mob::entity_id`) ;
//     si `i % 2 != 0 && age_ticks > 1`, `tickRunningGoals(false)` sur les deux
//     sélecteurs (`goalSelector` + `targetSelector`), sinon `tick()` complet ;
//     `updateControlFlags` tous les 5 ticks (`Mob.tick`) ;
//   - `AiState::target_selector: GoalSelector<TargetGoal>` (V1, sous-module
//     `targeting`) : buts de ciblage Vanilla (`TargetGoal`,
//     `NearestAttackableTargetGoal`, `HurtByTargetGoal`,
//     `ResetUniversalAngerTargetGoal`, `NonTameRandomTargetGoal`,
//     `OwnerHurtByTargetGoal`, `OwnerHurtTargetGoal`,
//     `DefendVillageTargetGoal`) alimentés par `tables::target_goals_for`
//     (priorités/ordre Vanilla), tickés avant le `goal_selector` à la même
//     cadence `serverAiStep` ; cible active dans `AiState::target`
//     (`EntityId` stable : `EntityId::PLAYER` ou `EntityId::mob(uid)`),
//     `EntityView` capturé par tick (`entity_view`) et cache `Sensing` par
//     tick. Les passes `assign_*` existantes restent en compatibilité (golem
//     de fer/neige, Brains) ;
//   - `AiState::active` reste un miroir de compatibilité : but actif de plus
//     petite priorité parmi les buts actifs du `goal_selector` (à égalité le
//     premier inséré), ou choix manuel des Brains hors sélecteur.
//
// Écarts documentés du socle : `Mob::entity_id` est alloué par le compteur
// global `Entity.ENTITY_COUNTER` (`entity::next_entity_id`, modifiable pour
// les tests) ; le moteur ne suit ni les
// passagers `Mob` génériques ni les véhicules `Boat` d'un mob, donc
// `updateControlFlags` ne coupe MOVE/LOOK/JUMP/TARGET que pour le Ravager
// (`ravager_rider` non raider) ; les drapeaux d'un but sont statiques
// (`GoalMeta`) au lieu d'un `EnumSet` modifiable après construction ; les buts
// `SlimeJump` (fusion de 4 buts) et `Swim` (fusion de `FishSwimGoal`/Squid)
// portent des drapeaux/fréquences de tick documentés dans `impl GoalMeta`.
//
// ── Table des buts par espèce (`goals_for`, sous-module `tables`) ───────────
// Pour chaque mob du registre (79), la liste de buts de `registerGoals()`
// (classe `*Entity.java`) est portée avec les **priorités Vanilla** de
// `GoalSelector.addGoal` (plus petit = plus prioritaire) et l'**ordre
// d'insertion** de la table (significatif pour les ex æquo de priorité, ex.
// Parrot Panic/Float 0, PolarBear Melee/Panic 1, Drowned Ranged/Melee 2) :
// `AiState::new` alimente `GoalSelector::from_iter` dans cet ordre.
//
// Buts portés (classes réelles de `world/entity/ai/goal` + classes internes) :
//
//   | `Goal`              | Classe Vanilla                                   |
//   |---------------------|--------------------------------------------------|
//   | `Float`             | `FloatGoal.java:520`                             |
//   | `Stare`             | `EnderMan.EndermanFreezeWhenLookedAt` (EnderMan.java:383) |
//   | `MeleeAttack`       | `MeleeAttackGoal.java` / `ZombieAttackGoal` / `Spider.SpiderAttackGoal` |
//   | `Breed`             | `BreedGoal.java:766`                             |
//   | `Tempt`             | `TemptGoal.java:665` (blé — seul item du moteur, cf. `breeding`) |
//   | `Panic`             | `PanicGoal.java:158`                             |
//   | `Avoid`             | `AvoidEntityGoal.java:271` (cible **joueur** uniquement) |
//   | `Swell`             | `SwellGoal.java:19`                              |
//   | `RangedAttack`      | `RangedAttackGoal.java:10` (golem de neige, noyé, lama) |
//   | `ShulkerAttack`     | `Shulker.ShulkerAttackGoal` (Shulker.java:532-582) |
//   | `ShulkerPeek`       | `Shulker.ShulkerPeekGoal` (Shulker.java:661-684) |
//   | `GuardianAttack`    | `Guardian.GuardianAttackGoal` (Guardian.java:338-412) |
//   | `EatBlock`          | `EatBlockGoal.java:63` (mouton)                  |
//   | `Leap`              | `LeapAtTargetGoal.java:553`                      |
//   | `SlimeJump`         | `Slime.Slime{Float,Attack,RandomDirection,KeepOnJumping}Goal` |
//   | `FollowParent`      | `FollowParentGoal.java:332`                      |
//   | `FollowFlockLeader` | `FollowFlockLeaderGoal.java` (bancs de poissons) |
//   | `Swim`              | `AbstractFish.FishSwimGoal` / `RandomSwimmingGoal` / `Squid.SquidRandomMovementGoal` |
//   | `Wander`            | `RandomStrollGoal.java:452` / `WaterAvoidingRandomStrollGoal.java:394` |
//   | `FlyingWander`      | `WaterAvoidingRandomFlyingGoal.java:10` / `Parrot.ParrotWanderGoal` / `Bee.BeeWanderGoal` |
//   | `RandomLookAround`  | `RandomLookAroundGoal.java:605`                  |
//   | `LookAtPlayer`      | `LookAtPlayerGoal.java:862`                      |
//   | `TakeBlock`         | `EnderMan.EndermanTakeBlockGoal` (EnderMan.java:544) |
//   | `LeaveBlock`        | `EnderMan.EndermanLeaveBlockGoal` (EnderMan.java:412) |
//   | `SitWhenOrderedToGoal` | `SitWhenOrderedToGoal.java` (loup, chat, perroquet) |
//   | `FollowOwner`       | `FollowOwnerGoal.java` (loup 1.0/10/2, chat 1.0/10/5, perroquet vol 1.0/5/1) |
//   | `FollowMob`         | `FollowMobGoal.java` (perroquet 1.0/3/7, premier mob d'une autre classe) |
//   | `Beg`               | `BegGoal.java` (loup, 8 blocs, `FOOD_WOLF` ou os apprivoisé) |
//   | `SilverfishWakeFriends` | `Silverfish.SilverfishWakeUpFriendsGoal` (Silverfish.java:179) |
//   | `SilverfishMerge`   | `Silverfish.SilverfishMergeWithStoneGoal` (Silverfish.java:125) |
//   | `RandomStand`       | `RandomStandGoal.java` (équidés) |
//
// Mais il y a des classes non portables (voir aussi les commentaires par mob
// dans `tables.rs`) :
//   - **projectiles** : le crachat de lama (`RangedAttackGoal` 3, `Llama.spit`
//     + `didSpit`), les flèches de shulker (`ShulkerAttackGoal` 4, projectile
//     à `d² < 400`), le pic du shulker (`ShulkerPeekGoal` 7), le rayon du
//     gardien (`GuardianAttackGoal` 4, faisceau 80/60 ticks), les boules de
//     feu (blaze, ghast), les potions de sorcière, les boules de neige du
//     golem de neige et le trident du noyé sont portés dans
//     `entity::mob`/`entity::projectile` (`Mob::ranged_goal_tick`,
//     `Mob::tick_shulker_attack`, `Mob::tick_guardian`, tickés par les buts
//     du sélecteur), comme l'arc du squelette/stray (`RangedBowAttackGoal`)
//     et l'arbalète du piglin/pillager
//     (`CrossbowAttack`/`RangedCrossbowAttackGoal`,
//     `Mob::crossbow_attack_tick`, encore hors sélecteur) ;
//   - **Brain** (`XxxAi.makeBrain`) : les Brains **portés** ont un tick dédié
//     hors sélecteur de buts (`Mob::tick_warden`, `tick_zoglin`,
//     `tick_hoglin`, `tick_piglin_brute`, `tick_allay`, `tick_axolotl`,
//     `tick_camel`, `tick_frog`, `tick_goat`, `tick_sniffer`, `piglin_tick`/
//     `piglin_activity_tick`, et les contextes inter-entités
//     `ai::assign_brain_contexts`/`assign_piglin_context`/`assign_allay_context`)
//     — le Brain n'a ni priorités numériques ni `GoalSelector`, leur table ne
//     garde que le strict nécessaire moteur (`Float` = port de `Swim.java`,
//     `Breed` = port de `AnimalMakeLove.java`) documenté par mob. Les Brains
//     encore **non portés** (villageois, dragon) gardent une table minimale ou
//     vide ; les écarts détaillés de tous les Brains (V3 comprise : vol Allay,
//     `Goal`/mémoire des six espèces, tâches hors périmètre) sont dans
//     `tables.rs` ;
//   - **vol** : porté par la physique de `mob.rs` — `noGravity` conditionnel
//     (`FlyingMoveControl`) + `FlyingMoveControl` générique (perroquet `10,
//     false`, abeille `20, true`, wither `10, false`), `FlyingMob.travel` sans
//     gravité (Ghast, Phantom), `GhastMoveControl`, `PhantomMoveControl`,
//     `VexMoveControl` (`noPhysics`, `noGravity`) et `Bat.customServerAiStep`
//     (`Mob::tick_bat`) ; `FlyingPathNavigation` (ligne de vol libre ou
//     chemin 3D `FlyNodeEvaluator` : 26 voisins, `BlockPathTypes`/malus,
//     `pathfinding.rs`) et `HoverRandomPos`/`AirAndWaterRandomPos`/
//     `LandRandomPos` dans `ai/behaviors.rs`. `EnderDragon` reste dans
//     `entity/boss.rs` ;
//   - **inter-entités** (V1) : le ciblage (`targetSelector`, `EntityView`)
//     et `AvoidEntityGoal` généralisé (`behaviors::avoid_specs`) sont portés ;
//     portés : projectiles vers cible mob (`arrow_from_mob_at`/
//     `trident_from_mob_at`/`crossbow_arrow_from_mob_at`, crachat de lama
//     `llama_spit_from_mob_at`, projectile de shulker guidé par
//     `shulker_target_uid`, boules de neige `snowball_from_mob_at`) ;
//     restent hors périmètre : `ShulkerDefenseAttackGoal` (équipes, jamais
//     ciblé) ; les cibles conditionnelles du lapin tueur (`setVariant(EVIL)`)
//     sont portées par `goals_for_rabbit`/`target_goals_for_rabbit` ;
//     `VindicatorJohnnyAttackGoal` est porté via `NearestSpec::johnny_only`
//     (`Mob::is_johnny`, nom « Johnny ») et la sorcière via
//     `TargetGoalKind::HealableRaider` (`NearestHealableRaiderTargetGoal`,
//     prédicat `RaidHealable` sur `mob.raid_active`) + `WitchNotDrinking`
//     (boisson et cooldown de soin) ;
//   - **villages** : `MoveThroughVillageGoal` (zombie, `Goal::MoveThroughVillage`)
//     et `StrollThroughVillageGoal` / `FoxStrollThroughVillageGoal`
//     (`Goal::StrollThroughVillage`) sont portés ; les raids sont portés par
//     `Goal::PathfindToRaid` (`PathfindToRaidGoal`, recrutement relayé par
//     l'app), `Goal::LongDistancePatrol`
//     (`PatrollingMonster.LongDistancePatrolGoal`, cibles de compagnons
//     relayées par l'app) et `Goal::RaiderMoveThroughVillage`
//     (`Raider.RaiderMoveThroughVillageGoal`) et
//     `Goal::GolemRandomStroll` (`GolemRandomStrollInVillageGoal`) ;
//     restent absents du sélecteur de buts : `LandOnOwnersShoulderGoal` du
//     perroquet (porté hors sélecteur par `entity::shoulder`/app), lit,
//     commerce générique, jardinage,
//     œufs de tortue ; le transport de blocs de l'enderman
//     (`TakeBlock`/`LeaveBlock`) est porté par `entity/mob.rs` ;
//     la caravane de lamas est portée par
//     `Goal::LlamaFollowCaravan` ; `RestrictSunGoal`/`FleeSunGoal` (squelette) et
//     `StriderGoToLavaGoal`/`StriderPathNavigation` (lave) sont portés ;
//     **marchand errant** : table `WANDERING_TRADER` complète (UseItem
//     invisibilité/lait, TradeWithPlayer, Avoid/Panic, LookAtTradingPlayer,
//     WanderToPosition, MoveTowardsRestriction, Wander, Interact, LookAtMob) et
//     restriction `Mob::restrict_to` appliquée par `pick_wander_target` et
//     `MoveTowardsRestriction` ;
//     les portes sont portées dans `mob.rs` (casse zombie en hard, ouverture
//     villageois/vindicator/piglin) ;
//   - **regard** : `LookAtPlayerGoal<Player>` cible le joueur ; le second
//     `LookAtPlayerGoal<Mob>` (illagers, Vex, Ravager, marchand errant) est
//     porté par `Goal::LookAtMob` (portée 8, 15 pour le Pillager, probabilité
//     0.02, `forNonCombat` avec ligne de vue) ; la variante d'une sous-classe
//     précise (`LookAtPlayerGoal<Strider>` 9) reste non portée ; les portées par mob sont portées
//     (`look_at_player_range`), la probabilité par tick de sélecteur est
//     celle de Java (`look_at_player_probability` : 0.02 par défaut, 1.0 pour
//     pillager/evoker/vindicator/vex/illusioner) et `onlyHorizontal` (shulker,
//     `look_at_player_only_horizontal`) vise le lacet sans tangage ; le
//     `ShulkerLookControl` (lacet projeté sur l'axe de la face d'attache) ne
//     reste pas modélisé (regard tête standard borné à 30°/tick) ;
//
// `goals_for(kind)` renvoie `&'static [GoalSpec]` (but + priorité Vanilla) —
// l'esquisse `&[Goal]` ne portait pas les priorités par mob (un même but a des
// priorités différentes selon l'espèce : `Wander` 5 pour la vache, 7 pour le
// zombie). `AiState::new` construit ses deux `GoalSelector` depuis cette table
// dans l'ordre d'insertion.
//
// Aide au câblage : [`assign_parents`] remplit `ai.parent_pos`
// (`FollowParentGoal`) selon le même schéma que `breeding::assign_mates`
// (appelée avant les ticks) — le branchement dans `app/mobs.rs` n'est pas
// fait par cette étape (fichier hors périmètre).

pub mod behaviors;
pub mod entity_view;
pub mod goal;
pub mod selector;
mod tables;
pub mod targeting;

pub use entity_view::{EntityId, EntitySnapshot, EntityView};
pub use goal::{
    adjusted_tick_delay, reduced_tick_delay, GoalFlags, GoalMeta, WrappedGoal,
};
pub use selector::{GoalRuntime, GoalSelector};
pub use targeting::{
    Sensing, TargetAlert, TargetClass, TargetGoal, TargetGoalKind, TargetGoalSpec,
    TargetGoalState, TargetPredicate, TargetingConditions,
};

/// Table `targetSelector` du mob (ordre d'insertion Vanilla, cf. `tables.rs`).
pub fn target_goals_for(kind: MobKind) -> &'static [TargetGoalSpec] {
    tables::target_goals_for(kind)
}

/// Table `targetSelector` du renard selon sa variante (`Fox.setTargetGoals`).
pub fn target_goals_for_fox(snow: bool) -> &'static [TargetGoalSpec] {
    tables::target_goals_for_fox(snow)
}

/// `goals_for` d'un lapin selon sa variante (`Rabbit.setVariant(EVIL)`).
pub fn goals_for_rabbit(killer: bool) -> &'static [GoalSpec] {
    tables::goals_for_rabbit(killer)
}

/// `target_goals_for` d'un lapin selon sa variante (`Rabbit.setVariant(EVIL)`).
pub fn target_goals_for_rabbit(killer: bool) -> &'static [TargetGoalSpec] {
    tables::target_goals_for_rabbit(killer)
}

/// Applique les alertes inter-mobs émises par le `targetSelector` pendant la
/// boucle des ticks (`HurtByTargetGoal.alertOthers`, `ResetUniversalAngerTargetGoal`) :
/// `SetTarget` → `other.setTarget(victime)` (si l'autre n'a toujours pas de
/// cible), `StopBeingAngry` → `NeutralMob.stopBeingAngry()`. Appelée par
/// `app::mobs::update_mobs` après la boucle (et par les tests).
pub fn apply_target_alerts(mobs: &mut [Mob]) {
    let mut alerts: Vec<(EntityId, TargetAlert)> = Vec::new();
    for mob in mobs.iter_mut() {
        if !mob.ai.pending_target_alerts.is_empty() {
            alerts.append(&mut mob.ai.pending_target_alerts);
        }
    }
    for (dest, alert) in alerts {
        let Some(index) = mobs
            .iter()
            .position(|m| EntityId::mob(m.uid) == dest)
        else {
            continue;
        };
        if !mobs[index].is_alive() {
            continue;
        }
        match alert {
            TargetAlert::SetTarget(target_id) => {
                if mobs[index].ai.target.is_some() {
                    continue;
                }
                let valid = target_id.is_player()
                    || mobs.iter().any(|m| {
                        EntityId::mob(m.uid) == target_id && m.is_alive()
                    });
                if valid {
                    mobs[index].ai.target = Some(target_id);
                }
            }
            TargetAlert::HoldGroundShout { target, aggressive } => {
                let valid = target.is_player()
                    || mobs
                        .iter()
                        .any(|m| EntityId::mob(m.uid) == target && m.is_alive());
                if valid {
                    mobs[index].ai.target = Some(target);
                    if aggressive {
                        mobs[index].ai.aggressive = true;
                    }
                }
            }
            TargetAlert::StopBeingAngry => mobs[index].stop_being_angry(),
        }
    }
}

use cgmath::{InnerSpace, Vector3};

use crate::entity::mob::{
    is_enemy_kind, is_raider_kind, is_zombified_kind, BrainBroadcast, BrainTarget,
    IronGolemTarget, Mob,
};
use crate::entity::rand_int;
use crate::entity::registry::MobKind;
use crate::render::entity::variants::SheepColor;

pub use behaviors::{
    avoid_range, avoid_speeds, breed_speed, follow_parent_speed, follow_range, head_rot_speed,
    look_at_player_only_horizontal, look_at_player_probability, look_at_player_range,
    max_head_yaw, panic_speed, tempt_speed,
};

/// Buts d'IA portés depuis `net.minecraft.world.entity.ai.goal` (1.20.1).
/// Plus la **priorité** Vanilla est petite, plus le but est prioritaire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// Vanilla `FloatGoal` : nage vers la surface (`FloatGoal.java:520`).
    Float,
    /// Vanilla `ClimbOnTopOfPowderSnowGoal` (`ClimbOnTopOfPowderSnowGoal.java`,
    /// 1.20.1) : un mob du tag `#powder_snow_walkable_mobs` (lapin, endermite,
    /// silverfish, renard) qui était ou est dans la poudreuse et dont le bloc
    /// au-dessus est de la poudreuse ou n'a aucune collision saute
    /// (`JumpControl.jump`, drapeau JUMP), à chaque tick.
    ClimbOnTopOfPowderSnow,
    /// Vanilla `EnderMan.EndermanFreezeWhenLookedAt` (`EnderMan.java:383`) :
    /// l'enderman se fige tant que le joueur le regarde (≤ 16 blocs).
    Stare,
    /// Vanilla `MeleeAttackGoal` (et variantes `ZombieAttackGoal`,
    /// `Spider.SpiderAttackGoal`) : poursuite + attaque au contact.
    MeleeAttack,
    /// Vanilla `BreedGoal` (`BreedGoal.java:766`).
    Breed,
    /// Vanilla `TemptGoal` (`TemptGoal.java:665`) : suit le joueur au blé.
    Tempt,
    /// Vanilla `PanicGoal` (`PanicGoal.java:158`) : fuite après blessure.
    Panic,
    /// Vanilla `AvoidEntityGoal<Player>` (`AvoidEntityGoal.java:271`) —
    /// cible joueur uniquement (cf. doc de module).
    Avoid,
    /// Vanilla `SwellGoal` (`SwellGoal.java:19`) + mèche du creeper.
    Swell,
    /// Vanilla `Pufferfish.PufferfishPuffGoal` (`Pufferfish.java:184`) :
    /// entité « effrayante » à ≤ 2 blocs → gonflement (`start`:
    /// `inflateCounter = 1`, `deflateTimer = 0`; `stop`: `inflateCounter = 0`).
    Pufferfish,
    /// Vanilla `RangedAttackGoal` (`RangedAttackGoal.java:10`, construit par
    /// `SnowGolem` 1/20/10, `DrownedTridentAttackGoal` 2/40/10 et
    /// `Llama`/`TraderLlama` 3/40/20) : poursuite jusqu'à `attackRadius`, arrêt
    /// si `seeTime >= 5`, tir à `attackTime == 0` avec ligne de vue — porté par
    /// `Mob::ranged_goal_tick`.
    RangedAttack,
    /// Vanilla `Shulker.ShulkerAttackGoal` (`Shulker.java:532-582`) : pic 100,
    /// `attackTime` 20 puis cadence `20 + rand(10)×10`, projectile de shulker
    /// à `d² < 400`, abandon à `d² ≥ 400` — porté par `Mob::tick_shulker`.
    ShulkerAttack,
    /// Vanilla `Shulker.ShulkerPeekGoal` (`Shulker.java:661-684`) : sans cible,
    /// `nextInt(reducedTickDelay(40)) == 0`, pic 30 pendant
    /// `adjustedTickDelay(20×(1+rand(3)))` — porté par `Mob::tick_shulker`.
    ShulkerPeek,
    /// Vanilla `Guardian.GuardianAttackGoal` (`Guardian.java:338-412`) :
    /// charge 10 ticks (`attackTime = -10`), faisceau pendant
    /// `getAttackDuration` (80 gardien / 60 ancien), dégâts `indirectMagic`
    /// + `mobAttack` — porté par `Mob::tick_guardian`.
    GuardianAttack,
    /// Vanilla `EatBlockGoal` (`EatBlockGoal.java:63`) : le mouton broute.
    EatBlock,
    /// Vanilla `LeapAtTargetGoal` (`LeapAtTargetGoal.java:553`).
    Leap,
    /// Vanilla `Slime.SlimeFloatGoal` + `SlimeAttackGoal` +
    /// `SlimeRandomDirectionGoal` + `SlimeKeepOnJumpingGoal` (Slime.java:379-505)
    /// fusionnés : saut périodique, direction aléatoire ou vers la cible.
    SlimeJump,
    /// Vanilla `FollowParentGoal` (`FollowParentGoal.java:332`) — cible
    /// `ai.parent_pos`, remplie par [`assign_parents`].
    FollowParent,
    /// Vanilla `FollowFlockLeaderGoal` (`FollowFlockLeaderGoal.java`) des
    /// poissons à banc (Cod/Salmon/TropicalFish, `AbstractSchoolingFish`,
    /// priorité 5) : suit le leader assigné par [`assign_fish_schools`]
    /// (même espèce, à ≤ 11 blocs, `navigation.moveTo(leader, 1.0)` recalculé
    /// tous les `adjustedTickDelay(10)` = 5 ticks). Aucun drapeau Java.
    FollowFlockLeader,
    /// Vanilla `AbstractFish.FishSwimGoal` (`AbstractFish.java:186`),
    /// `RandomSwimmingGoal`, `Squid.SquidRandomMovementGoal`
    /// (`Squid.java:271`) : nage aléatoire en eau.
    Swim,
    /// Vanilla `RandomStrollGoal` (`RandomStrollGoal.java:452`) et
    /// `WaterAvoidingRandomStrollGoal` (`WaterAvoidingRandomStrollGoal.java:394`).
    Wander,
    /// Vanilla `WaterAvoidingRandomFlyingGoal` (`WaterAvoidingRandomFlyingGoal.java:10`),
    /// `Parrot.ParrotWanderGoal` (`Parrot.java:407`) et
    /// `Bee.BeeWanderGoal` (`Bee.java:1180`) : errance 3D des mobs volants
    /// (`FlyingPathNavigation` + `FlyingMoveControl`, `HoverRandomPos` /
    /// `AirAndWaterRandomPos`, `speedModifier = 1.0`). Drapeau MOVE, sans
    /// `requiresUpdateEveryTick`.
    FlyingWander,
    /// Vanilla `RandomLookAroundGoal` (`RandomLookAroundGoal.java:605`).
    RandomLookAround,
    /// Vanilla `LookAtPlayerGoal` (`LookAtPlayerGoal.java:862`).
    LookAtPlayer,
    /// Vanilla second `LookAtPlayerGoal(this, Mob.class, ...)`
    /// (`LookAtPlayerGoal.java`, Illagers/Vex/Ravager/marchand errant
    /// priorité 10) : regarde le mob vivant le plus proche (hors soi) dans la
    /// boîte gonflée `(portée, 3, portée)`, `TargetingConditions.forNonCombat()
    /// .range(portée)` (ligne de vue comprise), probabilité par défaut 0.02
    /// (`look_at_mob_range` : 15 pour le Pillager, 8 sinon), `getEyeY()` de la
    /// cible, drapeau LOOK, sans `requiresUpdateEveryTick`.
    LookAtMob,
    /// Vanilla `UseItemGoal` du marchand errant (`WanderingTrader.java:63-65`)
    /// pour la potion d'invisibilité : `isNight() && !isInvisible()`. Aucun
    /// drapeau (comme `UseItemGoal`), `stop` joue `disappeared`.
    UseInvisibility,
    /// Vanilla `UseItemGoal` du marchand errant pour le seau de lait :
    /// `isDay() && isInvisible()`. Aucun drapeau, `stop` joue `reappeared`.
    UseMilk,
    /// Vanilla `TradeWithPlayerGoal` (`TradeWithPlayerGoal.java:14`) : le
    /// marchand reste immobile au sol tant que le joueur commerce à ≤ 4 blocs,
    /// drapeaux JUMP|MOVE, `stop` remet `trading=false`.
    TradeWithPlayer,
    /// Vanilla `LookAtTradingPlayerGoal` : regarde le joueur qui commerce
    /// (portée 8, drapeau LOOK, contourne le tirage de probabilité).
    LookAtTradingPlayer,
    /// Vanilla `WanderingTrader.WanderToPositionGoal`
    /// (`WanderingTrader.java:221-257`) : rejoint `WanderTarget` à ≤ 2 blocs
    /// (vitesse 0.35), en marchant d'abord de 10 blocs vers la cible si elle
    /// est à plus de 10 blocs, drapeau MOVE.
    WanderToPosition,
    /// Vanilla `MoveTowardsRestrictionGoal` (`MoveTowardsRestrictionGoal.java`)
    /// : hors de la zone de restriction (`restrictTo`), choisit une position
    /// par `DefaultRandomPos.getPosTowards(16, 7, centre, π/2)` et y marche
    /// à la vitesse 0.35, drapeau MOVE.
    MoveTowardsRestriction,
    /// Vanilla `InteractGoal` (`InteractGoal.java`, marchand errant priorité 9) :
    /// `LookAtPlayerGoal<Player>(3.0F, 1.0F)` avec drapeaux LOOK|MOVE.
    Interact,
    /// Vanilla `EnderMan.EndermanTakeBlockGoal` (`EnderMan.java:544-579`) :
    /// ramasse un bloc `ENDERMAN_HOLDABLE` et le porte (`carriedBlock`).
    TakeBlock,
    /// Vanilla `EnderMan.EndermanLeaveBlockGoal` (`EnderMan.java:412-454`) :
    /// repose le bloc porté sur un sol valide.
    LeaveBlock,
    /// Vanilla `SitWhenOrderedToGoal` (`SitWhenOrderedToGoal.java`) :
    /// maintient la pose assise d'un animal apprivoisé (`orderedToSit`),
    /// sauf dans l'eau, en l'air ou si le propriétaire est proche et blessé.
    SitWhenOrderedToGoal,
    /// Vanilla `FollowOwnerGoal` (`FollowOwnerGoal.java`) : suit le joueur
    /// propriétaire (loup 1.0/10/2, chat 1.0/10/5, perroquet volant
    /// 1.0/5/1) et se téléporte au propriétaire au-delà de 12 blocs.
    FollowOwner,
    /// Vanilla `FollowMobGoal` (`FollowMobGoal.java`, perroquet priorité 3,
    /// 1.0/3/7) : suit le premier mob d'une autre classe (ici tout mob hors
    /// perroquet, non invisible, vivant) à ≤ 7 blocs, s'arrête à 3 blocs et
    /// recalcule le chemin toutes les `adjustedTickDelay(10)` = 5 ticks.
    FollowMob,
    /// Vanilla `LlamaFollowCaravanGoal` (`LlamaFollowCaravanGoal.java`,
    /// 1.20.1, priorité 2 des lamas et lamas de marchand, vitesse 2.1) :
    /// un lama non attaché rejoint la tête de caravane la plus proche
    /// (`inCaravan() && !hasCaravanTail()`) ou, à défaut, un lama attaché
    /// (`isLeashed() && !hasCaravanTail()`) dans la boîte gonflée
    /// `(9, 4, 9)`, à condition que la chaîne de têtes remonte à une laisse
    /// (`firstIsLeashed`, profondeur 8). Il suit ensuite sa tête à
    /// `max(distance − 2, 0)` blocs ; au-delà de 26 blocs il accélère
    /// (×1.2 jusqu'à 3.0) puis abandonne si la distance persiste. Drapeau
    /// MOVE, sans `requiresUpdateEveryTick`.
    LlamaFollowCaravan,
    /// Vanilla `MoveThroughVillageGoal` (`MoveThroughVillageGoal.java`,
    /// 1.20.1, zombie/husk/zombie-villageois priorité 6 : vitesse 1.0,
    /// `onlyAtNight = true`, `distanceToPoi = 4`, `canDealWithDoors` =
    /// `canBreakDoors`) : la nuit dans un village (`isCloseToVillage(6)`),
    /// choisit un POI de village occupé non visité via
    /// `LandRandomPos(15, 7)` scoré `-distSqr(poi, mob)`, marche jusqu'à
    /// `bbWidth + 4` blocs et mémorise le POI visité (15 derniers) pour ne
    /// pas le reprendre. Écart : `canDealWithDoors` ne recalcule pas le
    /// chemin autour des portes (l'A* moteur les considère bloquantes) ;
    /// `isVehicle`/navigation terrestre supposés vrais.
    MoveThroughVillage,
    /// Vanilla `StrollThroughVillageGoal` + `Fox.FoxStrollThroughVillageGoal`
    /// (`Fox.java:176`, priorité 9 : intervalle 200 réduit = 100,
    /// `onlyAtNight`) : la nuit près d'un village (`isCloseToVillage(6)`),
    /// choisit par `LandRandomPos(15, 7)` la position dont la section est la
    /// moins éloignée du centre de village (`-sectionsToVillage`), puis
    /// marche vers un point situé 10 blocs au-delà d'un point à 40 % du
    /// chemin vers la cible, sur la hauteur `MOTION_BLOCKING_NO_LEAVES`,
    /// sinon erre 16×16 autour de lui (Vitesse 1.0) ; pour le renard, exige
    /// `canFoxMove` (ni endormi, ni assis, ni en défense, sans cible) et
    /// `Fox.clearStates()` au démarrage. Écart : `isVehicle` non modélisé.
    StrollThroughVillage,
    /// Vanilla `PathfindToRaidGoal` (`PathfindToRaidGoal.java`, priorité 3
    /// des `Raider` : pillager, vindicator, évocateur, illusionniste) :
    /// sans cible ni monture, dans un raid actif et hors village, recrute
    /// les raiders proches toutes les 20 ticks et se déplace vers le centre
    /// du raid par `DefaultRandomPos.getPosTowards(15, 4, centre, π/2)` à
    /// vitesse 1.0. Drapeau MOVE.
    PathfindToRaid,
    /// Vanilla `Raider.RaiderMoveThroughVillageGoal`
    /// (`Raider.java:411-497`, priorité 4 des `Raider`, vitesse 1.05,
    /// `distanceToPoi = 1`) : dans un raid actif sans cible, choisit un POI
    /// `HOME` non visité à ≤ 48 blocs, marche vers lui, puis vers une
    /// position aléatoire (`getPosTowards 16,7` puis `8,7` sur π/10/π/2)
    /// lorsqu'il l'atteint ; mémorise les POI visités (3 derniers).
    /// Drapeau MOVE.
    RaiderMoveThroughVillage,
    /// Vanilla `Raider.HoldGroundAttackGoal` (`Raider.java:278-341`,
    /// 1.20.1) : pillager priorité 2, vindicateur priorité 3. Membre d'une
    /// patrouille (hors raid, cible présente, non agressif, dernier attaquant
    /// non joueur) : arrête la navigation, crie la cible aux raiders à ≤ 8
    /// blocs ; à plus de 10 blocs de la cible, la regarde (`setLookAt(30,
    /// 30)`) et joue son ambiance 1/50 ; à ≤ 10 blocs, devient agressif (et
    /// à l'arrêt crie aussi `setAggressive(true)`). Drapeaux MOVE|LOOK,
    /// `requiresUpdateEveryTick`.
    HoldGroundAttack,
    /// Vanilla `Raider.ObtainRaidLeaderBannerGoal` (`Raider.java:343-373`,
    /// priorité 1 de tous les `Raider`) : dans un raid actif non terminé, si
    /// aucun chef vivant n'existe et que la tête ne porte pas déjà la bannière
    /// funeste, marche vers l'`ItemEntity` bannière (AABB `(16, 8, 16)`, vitesse
    /// ×1,15) et la ramasse à ≤ 1,414 bloc (`pickUpItem` : équipe la tête,
    /// drop l'ancienne tête selon sa chance, devient chef). Drapeau MOVE.
    ObtainRaidLeaderBanner,
    /// Vanilla `Raider.RaiderCelebration` (`Raider.java:375-412`, priorité 5
    /// de tous les `Raider`) : raid en défaite (`isLoss`), vivant, sans cible
    /// → `isCelebrating = true` ; joue le son de célébration de l'espèce
    /// (`nextInt(adjustedTickDelay(100))` = 1/50 par tick non silencieux) et
    /// saute (`nextInt(adjustedTickDelay(50))` = 1/25) s'il n'est pas
    /// passager. Drapeau MOVE.
    RaiderCelebration,
    /// Vanilla `GolemRandomStrollInVillageGoal` (`GolemRandomStrollInVillageGoal.java`,
    /// priorité 4 du golem de fer, vitesse 0.6, intervalle 240 réduit = 120,
    /// `checkNoActionTime = false`) : `getPosition` tire deux `nextFloat` ;
    /// `< 0.3` → `LandRandomPos.getPos(10, 7)` ; sinon, selon `f < 0.7`,
    /// essaie d'abord un villageois consentant (`wantsToSpawnGolem`, AABB
    /// gonflée 32, tirage uniforme) puis un POI occupé dans une section de
    /// village (`SectionPos.cube ±2`, `sectionsToVillage == 0`, centre ±8,
    /// `Occupancy.IS_OCCUPIED`), ou l'inverse ; repli `LandRandomPos(10, 7)`.
    /// Drapeau MOVE, sans `requiresUpdateEveryTick`.
    GolemRandomStroll,
    /// Vanilla `PatrollingMonster.LongDistancePatrolGoal`
    /// (`PatrollingMonster.java:133-206`, priorité 4 de tous les
    /// `PatrollingMonster` : pillager, vindicator, evoker, illusioner, witch,
    /// ravager ; vitesses 0,7 et 0,595 pour le chef). Patrouille en cours, sans
    /// cible ni monture, cible de patrouille définie et cooldown écoulé
    /// (`gameTime >= cooldownUntil`) : quand la navigation est terminée, sans
    /// compagnon (`canJoinPatrol`, AABB gonflée 16) → `patrolling = false` ;
    /// chef à ≤ 10 blocs de sa cible → `findPatrolTarget()` (nouveau point
    /// ±500) ; sinon vise un point tourné à 90° × 0,4 vers la cible puis 10
    /// blocs plus loin, sur la hauteur `MOTION_BLOCKING_NO_LEAVES` ; le chef
    /// recopie ce point à ses compagnons ; échec de navigation → point
    /// aléatoire ±8 sur la hauteur et cooldown 200 ticks. Drapeau MOVE.
    LongDistancePatrol,
    /// Vanilla `MoveTowardsTargetGoal` (`MoveTowardsTargetGoal.java`,
    /// golem de fer priorité 2, vitesse 0.9, portée 32) : cible vivante à
    /// ≤ 32 blocs, choisit `DefaultRandomPos.getPosTowards(16, 7,
    /// cible.position(), π/2)` et marche vers elle. Drapeau MOVE.
    MoveTowardsTarget,
    /// Vanilla `MoveBackToVillageGoal` (`MoveBackToVillageGoal.java`,
    /// golem de fer priorité 2, vitesse 0.6, intervalle 10) : hors village,
    /// retourne vers la section de village la plus proche (±2 sections) par
    /// `DefaultRandomPos.getPosTowards(10, 7, centre_section, π/2)`.
    /// Drapeau MOVE.
    MoveBackToVillage,
    /// Vanilla `BegGoal` (`BegGoal.java`) : le loup regarde le joueur qui tient
    /// de la nourriture (ou un os s'il est apprivoisé) dans 8 blocs.
    Beg,
    /// Vanilla `Panda.PandaSitGoal` (`Panda.java` 1.20.1) : le panda adulte
    /// s'assoit pour manger un bambou/gâteau tenu ou à proximité.
    PandaSit,
    /// Vanilla `Panda.PandaLieOnBackGoal` : panda paresseux allongé sur le dos.
    PandaLieOnBack,
    /// Vanilla `Panda.PandaSneezeGoal` : un panda bébé éternue.
    PandaSneeze,
    /// Vanilla `Panda.PandaRollGoal` : roulade (bébé ou variante joueuse).
    PandaRoll,
    /// Vanilla `Cat.CatRelaxOnOwnerGoal` (`Cat.java` 1.20.1) : le chat
    /// apprivoisé rejoint son propriétaire endormi et se couche sur le lit
    /// voisin (cadeau du matin possible).
    CatRelaxOnOwner,
    /// Vanilla `CatLieOnBedGoal` (`MoveToBlockGoal`) : chat apprivoisé
    /// allongé sur un lit libre.
    CatLieOnBed,
    /// Vanilla `CatSitOnBlockGoal` (`MoveToBlockGoal`) : chat apprivoisé
    /// assis sur un coffre/ fourneau allumé / pied de lit.
    CatSitOnBlock,
    /// Vanilla `OcelotAttackGoal` : poursuite et morsure (chat : lapins/
    /// tortues ; ocelot : poules/tortues).
    OcelotAttack,
    /// Vanilla `Turtle.TurtleLayEggGoal` (`Turtle.java:423-462`,
    /// `MoveToBlockGoal` 1.0/16) : tortue porteuse d'un œuf rejoint son sable
    /// natal, pond un bloc `turtle_egg` (1..=4) puis retombe en love 600 ticks.
    TurtleLayEgg,
    /// Vanilla `Turtle.TurtleGoToWaterGoal` (`Turtle.java:388-420`,
    /// `MoveToBlockGoal` 1.0/2.0 bébé, portée 24) : rejoint l'eau.
    TurtleGoToWater,
    /// Vanilla `Turtle.TurtleGoHomeGoal` (`Turtle.java:336-386`) : retourne
    /// sur son lieu de naissance (`HomePos`).
    TurtleGoHome,
    /// Vanilla `Turtle.TurtleTravelGoal` (`Turtle.java:590-...`) : exploration
    /// aquatique jusqu'à `TravelPos` aléatoire.
    TurtleTravel,
    /// Vanilla `RestrictSunGoal` (`RestrictSunGoal.java`) : squelette sans
    /// casque le jour → `GroundPathNavigation.setAvoidSun(true)`.
    RestrictSun,
    /// Vanilla `FleeSunGoal` (`FleeSunGoal.java`, vitesse 1.0) : squelette en
    /// feu à ciel ouvert sans casque → cherche un abri (`getHidePos`, 10
    /// essais ±10/±3/±10, ciel non visible et `getWalkTargetValue < 0`).
    FleeSun,
    /// Vanilla `Strider.StriderGoToLavaGoal` (`Strider.java:454-481`,
    /// `MoveToBlockGoal` 1.0, portée 8, verticale 2) : hors lave, cherche la
    /// lave la plus proche surmontée d'un espace franchissable ; recalcul
    /// toutes les 20 ticks (`tryTicks % 20 == 0`).
    StriderGoToLava,
    /// Vanilla `Silverfish.SilverfishWakeUpFriendsGoal` (`Silverfish.java:179`)
    /// : après une blessure (10 ticks `adjustedTickDelay(20)`, cadence des
    /// buts non `requiresUpdateEveryTick`), parcourt la boîte ±10×±5×±10
    /// autour de l'argenté et casse/convertit les blocs infestés, en
    /// s'arrêtant aléatoirement sur `nextBoolean()`.
    SilverfishWakeFriends,
    /// Vanilla `Silverfish.SilverfishMergeWithStoneGoal`
    /// (`Silverfish.java:125`, `RandomStrollGoal` 1.0, intervalle 10) : sans
    /// cible et navigation terminée, tente 1/`reducedTickDelay(10)` de
    /// fusionner dans un bloc hôte compatible adjacent (sous `mobGriefing`),
    /// sinon erre aléatoirement.
    SilverfishMerge,
    /// Vanilla `RandomStandGoal` (`RandomStandGoal.java`) : les équidés
    /// (`canPerformRearing()`) se cabrent aléatoirement au repos (compteur
    /// `nextStand` initialisé à `-getAmbientStandInterval()`, tirage
    /// `nextInt(1000) < nextStand`, puis `nextInt(10) == 0` si mobile) et
    /// jouent leur son d'ambiance (`getAmbientStandSound`).
    RandomStand,
    /// Vanilla `Fox.FaceplantGoal` (Fox.java:734-755) : faceplant dans la
    /// neige (état `faceplanted`) pendant `adjustedTickDelay(40)` = 20 ticks,
    /// drapeaux LOOK|JUMP|MOVE.
    FoxFaceplant,
    /// Vanilla `Fox.StalkPreyGoal` (Fox.java:1188-1243) : approche discrète
    /// d'une proie (`STALKABLE_PREY` : poule/lapin) à plus de 6 blocs, puis
    /// accroupi/intéressé dès 6 blocs, MOVE|LOOK.
    FoxStalkPrey,
    /// Vanilla `Fox.FoxPounceGoal` (Fox.java:1014-1094) : saut sur la cible
    /// quand le renard est complètement accroupi et le chemin dégagé
    /// (`Fox.isPathClear`), drapeaux MOVE|JUMP (`JumpGoal`), non
    /// interruptible.
    FoxPounce,
    /// Vanilla `Fox.SleepGoal` (Fox.java:1129-1186) : dort de jour dans un
    /// abri (`hasShelter`) sans entité alertable, compte à rebours
    /// `reducedTickDelay(140)` = 70 ticks, MOVE|LOOK|JUMP.
    FoxSleep,
    /// Vanilla `Fox.SeekShelterGoal` (Fox.java:1096-1127) : abri contre
    /// l'orage ou le soleil de jour (`FleeSunGoal` avec intervalle
    /// `reducedTickDelay(100)` = 50 ticks), MOVE.
    FoxSeekShelter,
    /// Vanilla `Fox.FoxEatBerriesGoal` (Fox.java:921-1012) :
    /// `MoveToBlockGoal` (1.2, portée 12, verticale 1, distance acceptée 2,
    /// recalcul `tryTicks % 100 == 0`) : cueille les baies sucrées mûres
    /// (`age >= 2`, repasse à 1) ou les baies lumineuses des lianes
    /// (`CaveVines.use`), MOVE|JUMP, chaque tick.
    FoxEatBerries,
    /// Vanilla `Fox.PerchAndSearchGoal` (Fox.java:1042-1094) : s'assoit et
    /// observe pendant 2..4 directions (`adjustedTickDelay(80 + rand(20))`),
    /// MOVE|LOOK, rares conditions (`nextFloat() < 0.02`, aucun menaçant).
    FoxPerchAndSearch,
    /// Vanilla `Fox.FoxSearchForItemsGoal` (Fox.java:1141-1179) : main vide,
    /// sans cible ni dernier attaquant, `canMove()`, tirage
    /// `nextInt(reducedTickDelay(10)) == 0` (1/5) et item autorisé
    /// (`!hasPickUpDelay && isAlive`) à ≤ 8 blocs → marche vers le premier
    /// item à 1,2× vitesse. Drapeau MOVE, sans `requiresUpdateEveryTick`.
    FoxSearchForItems,
    /// Vanilla `Zombie.ZombieAttackTurtleEggGoal` (`Zombie.java:513-527`),
    /// sous-classe de `RemoveBlockGoal` (elle-même `MoveToBlockGoal` 1.0,
    /// portée 24, verticale 3, distance acceptée 1,14) : sous `mobGriefing`,
    /// les zombies (Zombie, Husk, ZombieVillager, Drowned, ZombifiedPiglin)
    /// cherchent un œuf de tortue surmonté de deux blocs d'air, marchent
    /// jusqu'à lui, sautent (`yd = ±0,3`) et le détruisent après 60 ticks
    /// avec les sons `entity.zombie.destroy_egg` (0,5) et
    /// `entity.turtle.egg_break` (0,7) et les particules ITEM/POOF.
    /// Drapeaux MOVE|JUMP, `requiresUpdateEveryTick` (MoveToBlockGoal).
    RemoveTurtleEgg,
    /// Vanilla `Rabbit.RaidGardenGoal` (`Rabbit.java:515-580`, sous-classe de
    /// `MoveToBlockGoal` 0.7, portée 16, verticale 1, vitesse 0.7) : sous
    /// `mobGriefing`, un lapin qui veut plus de carottes
    /// (`moreCarrotTicks <= 0`) cherche une parcelle de `farmland` surmontée
    /// d'une culture `carrots` mûre (`age=7`), s'y rend, puis mange la
    /// carotte (âge −1 avec `levelEvent 2001`, ou retrait + butin à l'âge 0)
    /// et pose `moreCarrotTicks = 40`. Drapeaux MOVE|JUMP,
    /// `requiresUpdateEveryTick`. Écart fidèle au bytecode 1.20.1 documenté
    /// dans `mob.rs` : `isValidTarget` efface la cible dès `canRaid=true`,
    /// donc le but s'arrête au tick suivant s'il n'est pas déjà à portée
    /// (comportement exact de la source décompilée).
    RaidGarden,
}

/// Drapeaux de contrôle, interruptibilité et `requiresUpdateEveryTick` de
/// chaque but porté, tels que déclarés par les constructeurs/surcharges Java
/// (`Goal.setFlags`, `Goal.isInterruptable`, `Goal.requiresUpdateEveryTick`).
///
/// `SlimeJump` fusionne quatre buts Vanilla (`SlimeFloatGoal` JUMP|MOVE,
/// `SlimeAttackGoal` LOOK, `SlimeRandomDirectionGoal` LOOK,
/// `SlimeKeepOnJumpingGoal` JUMP|MOVE) → union MOVE|LOOK|JUMP et tick par
/// tick (la fusion absorbe `SlimeMoveControl.tick`). `Swim` fusionne
/// `RandomSwimmingGoal` (MOVE) et `SquidRandomMovementGoal` (aucun drapeau
/// Java) → MOVE documenté. `FollowParentGoal` et
/// `EnderMan{Take,Leave}BlockGoal` ne posent **aucun** drapeau en Java
/// (`EnumSet.noneOf`) : conservé tel quel.
impl GoalMeta for Goal {
    fn flags(&self) -> GoalFlags {
        match self {
            Goal::Float => GoalFlags::JUMP,                 // FloatGoal.java:12
            Goal::ClimbOnTopOfPowderSnow => GoalFlags::JUMP, // ClimbOnTopOfPowderSnowGoal:20
            Goal::Stare => GoalFlags::JUMP | GoalFlags::MOVE, // EnderMan.java:390
            Goal::MeleeAttack => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::Breed => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::Tempt => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::Panic => GoalFlags::MOVE,
            Goal::Avoid => GoalFlags::MOVE,
            Goal::Swell => GoalFlags::MOVE,
            Goal::Pufferfish => GoalFlags::NONE,
            Goal::RangedAttack => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::ShulkerAttack => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::ShulkerPeek => GoalFlags::NONE,
            Goal::GuardianAttack => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::EatBlock => GoalFlags::MOVE | GoalFlags::LOOK | GoalFlags::JUMP,
            Goal::Leap => GoalFlags::JUMP | GoalFlags::MOVE,
            Goal::SlimeJump => GoalFlags::MOVE | GoalFlags::LOOK | GoalFlags::JUMP,
            Goal::FollowParent | Goal::FollowFlockLeader => GoalFlags::NONE,
            Goal::Swim => GoalFlags::MOVE,
            Goal::Wander => GoalFlags::MOVE,
            Goal::FlyingWander => GoalFlags::MOVE, // RandomStrollGoal.setFlags(MOVE)
            Goal::RandomLookAround => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::LookAtPlayer | Goal::LookAtMob | Goal::LookAtTradingPlayer => {
                GoalFlags::LOOK
            }
            Goal::UseInvisibility | Goal::UseMilk => GoalFlags::NONE,
            Goal::TradeWithPlayer => GoalFlags::JUMP | GoalFlags::MOVE,
            Goal::WanderToPosition | Goal::MoveTowardsRestriction => GoalFlags::MOVE,
            Goal::Interact => GoalFlags::LOOK | GoalFlags::MOVE,
            Goal::TakeBlock | Goal::LeaveBlock => GoalFlags::NONE,
            Goal::SitWhenOrderedToGoal => GoalFlags::JUMP | GoalFlags::MOVE,
            Goal::FollowOwner => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::FollowMob => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::LlamaFollowCaravan => GoalFlags::MOVE,
            Goal::MoveThroughVillage
            | Goal::StrollThroughVillage
            | Goal::PathfindToRaid
            | Goal::LongDistancePatrol
            | Goal::RaiderMoveThroughVillage
            | Goal::ObtainRaidLeaderBanner
            | Goal::RaiderCelebration
            | Goal::MoveTowardsTarget
            | Goal::MoveBackToVillage
            | Goal::GolemRandomStroll => GoalFlags::MOVE,
            Goal::HoldGroundAttack => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::Beg => GoalFlags::LOOK,
            Goal::PandaSit => GoalFlags::MOVE,
            Goal::PandaLieOnBack | Goal::PandaSneeze => GoalFlags::NONE,
            Goal::PandaRoll => GoalFlags::MOVE | GoalFlags::LOOK | GoalFlags::JUMP,
            Goal::CatRelaxOnOwner => GoalFlags::NONE,
            Goal::CatLieOnBed | Goal::CatSitOnBlock => GoalFlags::MOVE | GoalFlags::JUMP,
            Goal::OcelotAttack => GoalFlags::MOVE | GoalFlags::LOOK,
            // `MoveToBlockGoal` (TurtleLayEgg, TurtleGoToWater) : MOVE|JUMP ;
            // `TurtleGoHomeGoal`/`TurtleTravelGoal` ne posent aucun drapeau.
            Goal::TurtleLayEgg | Goal::TurtleGoToWater => {
                GoalFlags::MOVE | GoalFlags::JUMP
            }
            Goal::TurtleGoHome | Goal::TurtleTravel => GoalFlags::NONE,
            // `RestrictSunGoal` ne pose aucun drapeau ; `FleeSunGoal` MOVE ;
            // `StriderGoToLavaGoal` hérite de `MoveToBlockGoal` (MOVE|JUMP).
            Goal::RestrictSun => GoalFlags::NONE,
            Goal::FleeSun => GoalFlags::MOVE,
            Goal::StriderGoToLava => GoalFlags::MOVE | GoalFlags::JUMP,
            // `SilverfishWakeUpFriendsGoal` ne pose aucun drapeau ; la fusion
            // hérite de `RandomStrollGoal` (MOVE) ; `RandomStandGoal` aucun.
            Goal::SilverfishWakeFriends | Goal::RandomStand => GoalFlags::NONE,
            Goal::SilverfishMerge => GoalFlags::MOVE,
            // Fox.java : drapeaux des classes internes (`JumpGoal` = MOVE|JUMP,
            // `MoveToBlockGoal` = MOVE|JUMP, etc.).
            Goal::FoxFaceplant => GoalFlags::LOOK | GoalFlags::JUMP | GoalFlags::MOVE,
            Goal::FoxStalkPrey => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::FoxPounce => GoalFlags::MOVE | GoalFlags::JUMP,
            Goal::FoxSleep => GoalFlags::MOVE | GoalFlags::LOOK | GoalFlags::JUMP,
            Goal::FoxSeekShelter => GoalFlags::MOVE,
            Goal::FoxEatBerries => GoalFlags::MOVE | GoalFlags::JUMP,
            Goal::FoxPerchAndSearch => GoalFlags::MOVE | GoalFlags::LOOK,
            Goal::FoxSearchForItems => GoalFlags::MOVE,
            // `MoveToBlockGoal` constructeur : MOVE|JUMP.
            Goal::RemoveTurtleEgg | Goal::RaidGarden => {
                GoalFlags::MOVE | GoalFlags::JUMP
            }
        }
    }

    fn is_interruptable(&self) -> bool {
        // `PandaRollGoal.isInterruptable()` (Panda.java:697-699) : false ;
        // `FoxPounceGoal.isInterruptable()` (Fox.java:1039-1042) : false.
        !matches!(self, Goal::PandaRoll | Goal::FoxPounce)
    }

    fn requires_update_every_tick(&self) -> bool {
        // FloatGoal.java:20, MeleeAttackGoal.java:86, SwellGoal.java:32,
        // RandomLookAroundGoal.java:32, RangedAttackGoal.java:62 ;
        // SlimeJump fusionne aussi `SlimeMoveControl.tick` (chaque tick).
        matches!(
            self,
            Goal::Float
                | Goal::ClimbOnTopOfPowderSnow
                | Goal::MeleeAttack
                | Goal::Swell
                | Goal::RandomLookAround
                | Goal::RangedAttack
                | Goal::ShulkerAttack
                | Goal::GuardianAttack
                | Goal::HoldGroundAttack
                | Goal::SlimeJump
                | Goal::OcelotAttack
                | Goal::CatLieOnBed
                | Goal::CatSitOnBlock
                | Goal::TurtleLayEgg
                | Goal::TurtleGoToWater
                | Goal::StriderGoToLava
                // `RandomStandGoal.requiresUpdateEveryTick()` = true.
                | Goal::RandomStand
                // `MoveToBlockGoal.requiresUpdateEveryTick()` = true.
                | Goal::FoxEatBerries
                | Goal::RemoveTurtleEgg
                | Goal::RaidGarden
        )
    }
}

/// Entrée de la table [`goals_for`] : but + priorité Vanilla
/// (`GoalSelector.addGoal(priorité, but)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoalSpec {
    pub priority: i32,
    pub goal: Goal,
}

/// Sucre syntaxique des tables : `g(0, Goal::Float)`.
const fn g(priority: i32, goal: Goal) -> GoalSpec {
    GoalSpec { priority, goal }
}

/// Liste des buts portables du mob en ordre d'insertion Vanilla
/// (`registerGoals()`) ; cf. `tables.rs` : chaque arm cite la classe Java
/// (fichier + ligne) et documente les buts non portables. L'ordre de la table
/// est significatif (ex æquo de priorité dans `GoalSelector::goalUpdate`).
pub fn goals_for(kind: MobKind) -> &'static [GoalSpec] {
    tables::goals_for(kind)
}

/// Remplit le contexte des Evokers avant les ticks :
///   - `nearby_vex` : Vex à ≤ 16 blocs (`EvokerSummonSpellGoal.canUse`
///     compte les Vex dans `getBoundingBox().inflate(16.0)`, Evoker.java:226) ;
///   - `wololo_target` : mouton **bleu** à ≤ 16×4×16, tiré au hasard avec le
///     PRNG de l'Evoker (`EvokerWololoSpellGoal.canUse`, l. 267-287). La cible
///     courante est conservée tant qu'elle reste valide (pas de scintillement
///     d'un tick de contexte à l'autre).
///
/// Appelée par `app::mobs::update_mobs` après `assign_parents`.
pub fn assign_evoker_context(mobs: &mut [Mob]) {
    // Sortie rapide : sans Evoker, aucun état n'est modifié (évite le snapshot
    // alloué et la passe O(n) à chaque tick des fermes sans évocateur).
    if !mobs.iter().any(|m| m.kind == MobKind::Evoker) {
        return;
    }
    let snapshot: Vec<(MobKind, Vector3<f32>, Option<SheepColor>)> = mobs
        .iter()
        .map(|m| (m.kind, m.position, m.variants.sheep_color))
        .collect();
    for (i, mob) in mobs.iter_mut().enumerate() {
        if mob.kind != MobKind::Evoker {
            continue;
        }
        let Some(mut st) = mob.evoker else { continue };
        // Vex proches (distance euclidienne ≤ 16, approximation de l'AABB).
        st.nearby_vex = snapshot
            .iter()
            .enumerate()
            .filter(|(j, (kind, pos, _))| {
                *j != i
                    && *kind == MobKind::Vex
                    && (*pos - mob.position).magnitude2() <= EVOKER_SUMMON_RANGE * EVOKER_SUMMON_RANGE
            })
            .count() as i32;
        // Cible WOLOLO : mouton bleu dans 16×4×16 autour de l'Evoker.
        let valid = |pos: Vector3<f32>| {
            (pos.x - mob.position.x).abs() <= 16.0
                && (pos.y - mob.position.y).abs() <= 4.0
                && (pos.z - mob.position.z).abs() <= 16.0
        };
        let keep = st.wololo_target.filter(|index| {
            snapshot.get(*index).is_some_and(|(kind, pos, color)| {
                *kind == MobKind::Sheep
                    && *color == Some(SheepColor::Blue)
                    && valid(*pos)
            })
        });
        st.wololo_target = keep.or_else(|| {
            let candidates: Vec<usize> = snapshot
                .iter()
                .enumerate()
                .filter(|(_, (kind, pos, color))| {
                    *kind == MobKind::Sheep
                        && *color == Some(SheepColor::Blue)
                        && valid(*pos)
                })
                .map(|(j, _)| j)
                .collect();
            if candidates.is_empty() {
                None
            } else {
                let pick = rand_int(&mut mob.rng, candidates.len() as u32) as usize;
                Some(candidates[pick.min(candidates.len() - 1)])
            }
        });
        mob.evoker = Some(st);
    }
}

/// Constante de portée du comptage de Vex (`EvokerSummonSpellGoal`, l. 220).
const EVOKER_SUMMON_RANGE: f32 = 16.0;

/// Ciblage monstre du golem de fer — `NearestAttackableTargetGoal<Mob>`
/// (`IronGolem.registerGoals`, l. 76-78) : `Mob.class`, intervalle aléatoire 5,
/// prédicat `instanceof Enemy && !(instanceof Creeper)`, portée
/// `FOLLOW_RANGE` 16 et zone de recherche gonflée de `(16, 4, 16)`.
///
/// Un golem en colère (`remainingPersistentAngerTime > 0`) vise le **joueur**
/// (but `MeleeAttack`), pas un monstre : sa cible monstre est effacée. La
/// cible courante est conservée tant qu'elle est vivante et à portée (comme
/// `NearestAttackableTargetGoal.canContinueToUse`), sinon la plus proche est
/// choisie. Le tick d'un mob ne voit pas les autres entités : cette passe est
/// appelée par `app::mobs::update_mobs` avant la boucle, comme
/// [`assign_evoker_context`].
pub fn assign_iron_golem_targets(mobs: &mut [Mob]) {
    // Sans golem de fer, rien n'est modifié : ni snapshot ni double boucle.
    if !mobs.iter().any(|m| m.kind == MobKind::IronGolem) {
        return;
    }
    let snapshot: Vec<(
        MobKind,
        Vector3<f32>,
        f32,
        f32,
        Vector3<f32>,
        bool,
        bool,
        f32,
    )> = mobs
        .iter()
        .map(|m| {
            (
                m.kind,
                m.position,
                m.width(),
                m.eye_position().y - m.position.y,
                m.velocity,
                m.on_ground,
                m.is_alive(),
                m.knockback_resistance(),
            )
        })
        .collect();
    for (i, mob) in mobs.iter_mut().enumerate() {
        if mob.kind != MobKind::IronGolem {
            continue;
        }
        if !mob.is_alive() || mob.ai.anger_ticks > 0 {
            mob.ai.iron_golem_target = None;
            continue;
        }
        let in_range = |pos: Vector3<f32>| {
            (pos.x - mob.position.x).abs() <= crate::entity::mob::IRON_GOLEM_TARGET_RANGE
                && (pos.z - mob.position.z).abs() <= crate::entity::mob::IRON_GOLEM_TARGET_RANGE
                && (pos.y - mob.position.y).abs() <= crate::entity::mob::IRON_GOLEM_TARGET_RANGE_Y
        };
        let keep = mob.ai.iron_golem_target.and_then(|current| {
            let (kind, pos, ..) = *snapshot.get(current.index)?;
            (is_enemy_kind(kind) && in_range(pos)).then_some(current.index)
        });
        let index = keep.or_else(|| {
            // `randomInterval` 5 (IronGolem.java:77) : Vanilla re-tire avec une
            // probabilité 1/5 par tick ; le moteur scanne une fois tous les
            // 5 ticks (déterministe, écart documenté).
            if mob.age_ticks.rem_euclid(crate::entity::mob::IRON_GOLEM_TARGET_INTERVAL) != 0 {
                return None;
            }
            let mut best: Option<(usize, f32)> = None;
            for (j, (kind, pos, ..)) in snapshot.iter().enumerate() {
                if j == i || !is_enemy_kind(*kind) || !in_range(*pos) {
                    continue;
                }
                let d2 = (*pos - mob.position).magnitude2();
                if best.map_or(true, |(_, bd)| d2 < bd) {
                    best = Some((j, d2));
                }
            }
            best.map(|(j, _)| j)
        });
        mob.ai.iron_golem_target = index.map(|j| {
            let (_, pos, width, eye_height, velocity, on_ground, _, resistance) =
                snapshot[j];
            IronGolemTarget {
                index: j,
                position: pos,
                width,
                eye_height,
                velocity,
                on_ground,
                knockback_resistance: resistance,
            }
        });
    }
}

/// Ciblage monstre du **golem de neige** — `NearestAttackableTargetGoal<Mob>`
/// (`SnowGolem.registerGoals`, l. 57-59) : `Mob.class`, `randomInterval` 10,
/// `mustSee = true`, `mustReachAnywhere = false`, prédicat
/// `instanceof Enemy` (tout `MobCategory::Monster` du registre), portée
/// `FOLLOW_RANGE` 16 et zone de recherche gonflée de `(16, 4, 16)` (comme
/// `assign_iron_golem_targets`). Le golem de neige ne cible **pas** le joueur
/// (écart du modèle mono-joueur : la cible est un autre mob, index dans la
/// slice `mobs` ; la boule de neige produite hérite de `owner_index` pour
/// pouvoir toucher les mobs dans `entity::projectile`).
///
/// Conserve la cible courante tant qu'elle est vivante, dans la boîte et
/// visible (`hasLineOfSight`), sinon choisit la plus proche au scan suivant
/// (tous les 10 ticks, approximation déterministe du `randomInterval`).
pub fn assign_snow_golem_targets(mobs: &mut [Mob], world: &crate::world::world::World) {
    // Sans golem de neige, rien n'est modifié (aucun `self_index` ni cible).
    if !mobs.iter().any(|m| m.kind == MobKind::SnowGolem) {
        return;
    }
    let snapshot: Vec<(
        MobKind,
        Vector3<f32>,
        f32,
        f32,
        Vector3<f32>,
        bool,
        bool,
        f32,
    )> = mobs
        .iter()
        .map(|m| {
            (
                m.kind,
                m.position,
                m.width(),
                m.eye_position().y - m.position.y,
                m.velocity,
                m.on_ground,
                m.is_alive(),
                m.knockback_resistance(),
            )
        })
        .collect();
    for (i, mob) in mobs.iter_mut().enumerate() {
        if mob.kind != MobKind::SnowGolem {
            continue;
        }
        mob.ai.self_index = Some(i);
        if !mob.is_alive() {
            mob.ai.snow_golem_target = None;
            continue;
        }
        let range = crate::entity::mob::SNOW_GOLEM_TARGET_RANGE;
        let in_box = |pos: Vector3<f32>| {
            (pos.x - mob.position.x).abs() <= range
                && (pos.z - mob.position.z).abs() <= range
                && (pos.y - mob.position.y).abs()
                    <= crate::entity::mob::SNOW_GOLEM_TARGET_RANGE_Y
        };
        let visible = |j: usize| {
            let (_, pos, _, eye_height, ..) = snapshot[j];
            crate::entity::ai::behaviors::has_line_of_sight(
                world,
                mob.eye_position(),
                Vector3::new(pos.x, pos.y + eye_height, pos.z),
            )
        };
        let keep = mob.ai.snow_golem_target.and_then(|current| {
            let (kind, pos, ..) = *snapshot.get(current.index)?;
            (current.index != i
                && crate::entity::mob::is_enemy_instance(kind)
                && snapshot[current.index].6
                && in_box(pos)
                && visible(current.index))
            .then_some(current.index)
        });
        let index = keep.or_else(|| {
            if mob
                .age_ticks
                .rem_euclid(crate::entity::mob::SNOW_GOLEM_TARGET_INTERVAL)
                != 0
            {
                return None;
            }
            let mut best: Option<(usize, f32)> = None;
            for (j, (kind, pos, ..)) in snapshot.iter().enumerate() {
                if j == i
                    || !snapshot[j].6
                    || !crate::entity::mob::is_enemy_instance(*kind)
                    || !in_box(*pos)
                    || !visible(j)
                {
                    continue;
                }
                let d2 = (*pos - mob.position).magnitude2();
                if best.map_or(true, |(_, bd)| d2 < bd) {
                    best = Some((j, d2));
                }
            }
            best.map(|(j, _)| j)
        });
        mob.ai.snow_golem_target = index.map(|j| {
            let (_, pos, width, eye_height, velocity, on_ground, _, resistance) =
                snapshot[j];
            IronGolemTarget {
                index: j,
                position: pos,
                width,
                eye_height,
                velocity,
                on_ground,
                knockback_resistance: resistance,
            }
        });
    }
}

/// Remplit le contexte des piglins avant les ticks : le Brain Vanilla voit
/// les autres entités par ses senseurs, pas le tick d'un mob du moteur.
/// Portée de `PiglinSpecificSensor` (PiglinSpecificSensor.java:34-104) :
///   - `NEAREST_VISIBLE_HUNTABLE_HOGLIN` : hoglin adulte vivant, visible,
///     à ≤ `FOLLOW_RANGE` 16 (l. 55-59, 95) ;
///   - `NEAREST_VISIBLE_BABY_HOGLIN` (l. 53-54, 96) ;
///   - `NEAREST_VISIBLE_ZOMBIFIED` (l. 78-79, 97) ;
///   - `NEAREST_VISIBLE_ADULT_PIGLINS`/`VISIBLE_ADULT_PIGLIN_COUNT` (piglins
///     et brutes adultes, l. 61-68, 101-102) et `NEARBY_ADULT_PIGLINS`
///     (sans ligne de vue, l. 86-92, 100) ;
///   - `VISIBLE_ADULT_HOGLIN_COUNT` (l. 54-56, 103).
///
/// Met aussi à jour la cible de chasse courante (`RememberIfHoglinWasKilled`
/// quand elle meurt) et le lien de monture (`Ravager.updateControlFlags`).
pub fn assign_piglin_context(mobs: &mut [Mob], world: &crate::world::world::World) {
    #[derive(Clone, Copy)]
    struct Snap {
        kind: MobKind,
        position: Vector3<f32>,
        width: f32,
        height: f32,
        velocity: Vector3<f32>,
        on_ground: bool,
        baby: bool,
        alive: bool,
        panicked: bool,
        cannot_be_hunted: bool,
        knockback_resistance: f32,
    }
    let snapshot: Vec<Snap> = mobs
        .iter()
        .map(|m| Snap {
            kind: m.kind,
            position: m.position,
            width: m.width(),
            height: m.height(),
            velocity: m.velocity,
            on_ground: m.on_ground,
            baby: m.baby,
            alive: m.is_alive(),
            panicked: m.ai.panic_ticks > 0,
            cannot_be_hunted: m.hoglin.as_ref().is_some_and(|h| h.cannot_be_hunted),
            knockback_resistance: m.knockback_resistance(),
        })
        .collect();
    let range = follow_range(MobKind::Piglin);
    let range_sq = range * range;
    let visible = |from: Vector3<f32>, j: usize| -> bool {
        let s = snapshot[j];
        if !s.alive {
            return false;
        }
        let d = s.position - from;
        if d.magnitude2() > range_sq {
            return false;
        }
        let eye = Vector3::new(
            s.position.x,
            s.position.y + s.height * 0.85,
            s.position.z,
        );
        behaviors::has_line_of_sight(
            world,
            Vector3::new(
                from.x,
                from.y + crate::entity::mob::PIGLIN_EYE_HEIGHT,
                from.z,
            ),
            eye,
        )
    };
    for i in 0..mobs.len() {
        let mob = &mobs[i];
        if mob.kind != MobKind::Piglin {
            continue;
        }
        let pos = mob.position;
        let mut nearest_hoglin: Option<(usize, f32)> = None;
        let mut nearest_baby_hoglin: Option<(usize, f32)> = None;
        let mut nearest_zombified: Option<(usize, f32)> = None;
        let mut visible_adults: Vec<usize> = Vec::new();
        let mut nearby_adults: Vec<usize> = Vec::new();
        let mut adult_hoglin_count = 0;
        for j in 0..snapshot.len() {
            if i == j || !snapshot[j].alive {
                continue;
            }
            let s = snapshot[j];
            let d2 = (s.position - pos).magnitude2();
            if is_zombified_kind(s.kind) && visible(pos, j) {
                if nearest_zombified.map_or(true, |(_, bd)| d2 < bd) {
                    nearest_zombified = Some((j, d2));
                }
            }
            if s.kind == MobKind::Hoglin {
                if s.baby {
                    if visible(pos, j) && nearest_baby_hoglin.map_or(true, |(_, bd)| d2 < bd) {
                        nearest_baby_hoglin = Some((j, d2));
                    }
                } else if visible(pos, j) {
                    adult_hoglin_count += 1;
                    if !s.cannot_be_hunted && nearest_hoglin.map_or(true, |(_, bd)| d2 < bd) {
                        nearest_hoglin = Some((j, d2));
                    }
                }
            }
            if matches!(s.kind, MobKind::Piglin | MobKind::PiglinBrute) && !s.baby {
                let near = (s.position - pos).magnitude2() <= range_sq;
                if near {
                    nearby_adults.push(j);
                }
                if visible(pos, j) {
                    visible_adults.push(j);
                }
            }
        }
        let target = |j: usize| -> crate::entity::mob::PiglinTarget {
            let s = snapshot[j];
            crate::entity::mob::PiglinTarget {
                index: j,
                position: s.position,
                width: s.width,
                velocity: s.velocity,
                on_ground: s.on_ground,
                knockback_resistance: s.knockback_resistance,
            }
        };
        let mob = &mut mobs[i];
        mob.ai.piglin_nearest_huntable_hoglin = nearest_hoglin.map(|(j, _)| target(j));
        mob.ai.piglin_nearest_baby_hoglin = nearest_baby_hoglin.map(|(j, _)| target(j));
        mob.ai.piglin_nearest_zombified = nearest_zombified.map(|(j, _)| target(j));
        mob.ai.piglin_visible_adult_piglin_count = visible_adults.len() as i32;
        mob.ai.piglin_visible_adult_piglins = visible_adults;
        mob.ai.piglin_nearby_adult_piglins = nearby_adults;
        mob.ai.piglin_visible_adult_hoglin_count = adult_hoglin_count;
        // Cible de chasse courante : rafraîchie même hors ligne de vue
        // (`ANGRY_AT` persiste) ; sa mort pose `HUNTED_RECENTLY`.
        if let Some(current) = mob.ai.piglin_hunt_target {
            let j = current.index;
            if snapshot.get(j).is_some_and(|s| s.alive && s.kind == MobKind::Hoglin) {
                mob.ai.piglin_hunt_target = Some(target(j));
            } else {
                mob.ai.piglin_hunt_target = None;
                mob.ai.piglin_hunt_killed = true;
            }
        }
        // Cible de fuite : met à jour sa position, ou la retire si morte /
        // remplacée (`wantsToStopFleeing`).
        if let Some(current) = mob.ai.piglin_avoid_target {
            let j = current.index;
            if snapshot
                .get(j)
                .is_some_and(|s| s.alive && is_zombified_kind(s.kind))
            {
                mob.ai.piglin_avoid_target = Some(target(j));
            } else {
                mob.ai.piglin_avoid_target = None;
                mob.ai.piglin_avoid_ticks = 0;
            }
        }
        // Monture de bébé : la cible doit rester un bébé hoglin vivant.
        if let Some(current) = mob.ai.piglin_ride_target {
            let j = current.index;
            if snapshot
                .get(j)
                .is_some_and(|s| {
                    s.alive && s.kind == MobKind::Hoglin && s.baby && !s.panicked
                })
            {
                mob.ai.piglin_ride_target = Some(target(j));
            } else {
                mob.ai.piglin_ride_target = None;
                mob.ai.piglin_ride_ticks = 0;
                if mob.ai.riding == Some(j) {
                    mob.stop_riding();
                }
            }
        }
    }
    // `Ravager.updateControlFlags` : premier passager (index) et catégorie.
    for mob in mobs.iter_mut() {
        if mob.kind == MobKind::Ravager {
            mob.ai.ravager_rider = None;
            mob.ai.ravager_rider_is_raider = false;
        }
    }
    for i in 0..mobs.len() {
        let Some(v) = mobs[i].ai.riding else { continue };
        if v >= mobs.len() || v == i || !mobs[v].is_alive() {
            mobs[i].stop_riding();
            continue;
        }
        // `DismountOrSkipMounting`/`wantsToStopRiding` : un bébé piglin
        // descend si sa monture a été blessée récemment (`HURT_BY` 100 ticks)
        // ou n'est plus un bébé (la cible est validée plus haut).
        if mobs[i].kind == MobKind::Piglin
            && mobs[v].ai.panic_ticks > 0
            && mobs[i].ai.riding.is_some()
        {
            mobs[i].stop_riding();
            continue;
        }
        if mobs[v].kind == MobKind::Ravager && mobs[v].ai.ravager_rider.is_none() {
            mobs[v].ai.ravager_rider = Some(i);
            mobs[v].ai.ravager_rider_is_raider = is_raider_kind(mobs[i].kind);
        }
    }
}
/// Contexte inter-entités des **Brains de combat** (1.20.1) avant les ticks :
/// remplace les senseurs (`NearestLivingEntitySensor`, `PlayerSensor`,
/// `HoglinSpecificSensor`, `PiglinBruteSpecificSensor`) que le tick d'un mob
/// ne peut pas exécuter (il ne voit pas les autres entités).
///
/// Traite :
///   - `Zoglin` : `NEAREST_VISIBLE_LIVING_ENTITIES` filtré par `isTargetable`
///     (vivant attaquable hors Zoglin/Creeper/Ghast, ≤ 16 blocs, ligne de vue
///     œil → œil) et rafraîchissement de `ATTACK_TARGET` ;
///   - `Hoglin` : `HoglinSpecificSensor` (`NEAREST_VISIBLE_ADULT_PIGLIN`,
///     `VISIBLE_ADULT_PIGLIN_COUNT`, `VISIBLE_ADULT_HOGLINS`,
///     `VISIBLE_ADULT_HOGLIN_COUNT`, `NEAREST_VISIBLE_ADULT`,
///     `NEAREST_REPELLENT` toutes les 20 ticks) et ripostes/retraites
///     différées ;
///   - `PiglinBrute` : `NEAREST_VISIBLE_NEMESIS` (Wither squelette / Wither),
///     paire visible ≤ 8 (`InteractWith`), riposte `ANGRY_AT` différée ;
///   - diffusions (`BrainBroadcast`) émises au tick précédent :
///     `HoglinAi.broadcastAttackTarget`/`broadcastRetreat` et
///     `PiglinAi.broadcastAngerTarget`.
///
/// Les cibles « joueur » restent des booléens + timers dans les états (le
/// joueur n'est pas dans `mobs`) ; `tick_ctx` lit `Option<&PlayerPhysics>`.
/// Écart documenté : la visibilité filtre par sphère de rayon 16 autour des
/// positions (approximation de l'AABB gonflée de `NearestLivingEntitySensor`).
/// La résistance au recul des cibles mobs est capturée (`knockback_resistance`)
/// et appliquée aux coups et poussées des hoglins/zoglins.
pub fn assign_brain_contexts(mobs: &mut [Mob], world: &crate::world::world::World) {
    use crate::entity::mob::{
        BRAIN_SENSOR_RANGE, HOGLIN_RETREAT_MIN, HOGLIN_RETREAT_SAMPLE,
        PIGLIN_BRUTE_ANGER_DURATION,
    };

    #[derive(Clone, Copy)]
    struct Snap {
        kind: MobKind,
        position: Vector3<f32>,
        width: f32,
        eye_height: f32,
        eye: Vector3<f32>,
        velocity: Vector3<f32>,
        on_ground: bool,
        baby: bool,
        alive: bool,
        size: i32,
        in_water: bool,
        knockback_resistance: f32,
    }
    let snapshot: Vec<Snap> = mobs
        .iter()
        .map(|m| {
            let eye = m.eye_position();
            let x = m.position.x.floor() as i32;
            let z = m.position.z.floor() as i32;
            let feet = world.get_block_world(x, m.position.y.floor() as i32, z);
            let mid = world.get_block_world(
                x,
                (m.position.y + m.height() * 0.5).floor() as i32,
                z,
            );
            Snap {
                kind: m.kind,
                position: m.position,
                width: m.width(),
                eye_height: eye.y - m.position.y,
                eye,
                velocity: m.velocity,
                on_ground: m.on_ground,
                baby: m.baby,
                alive: m.is_alive(),
                size: m.size,
                in_water: feet == crate::world::chunk::BLOCK_WATER
                    || mid == crate::world::chunk::BLOCK_WATER,
                knockback_resistance: m.knockback_resistance(),
            }
        })
        .collect();
    let target_of = |j: usize| -> BrainTarget {
        let s = snapshot[j];
        BrainTarget {
            index: j,
            kind: s.kind,
            position: s.position,
            width: s.width,
            eye_height: s.eye_height,
            velocity: s.velocity,
            on_ground: s.on_ground,
            baby: s.baby,
            knockback_resistance: s.knockback_resistance,
        }
    };
    // `Sensor.isEntityTargetable` (non-combat, portée 16) : vivant, ≤ 16
    // blocs, ligne de vue œil du mob → œil de la cible.
    let visible_between = |i: usize, j: usize| -> bool {
        if i == j || !snapshot[j].alive {
            return false;
        }
        let d = snapshot[j].position - snapshot[i].position;
        if d.magnitude2() > BRAIN_SENSOR_RANGE * BRAIN_SENSOR_RANGE {
            return false;
        }
        behaviors::has_line_of_sight(world, snapshot[i].eye, snapshot[j].eye)
    };

    // ── Diffusions émises au tick précédent ────────────────────────────────
    let mut broadcasts = Vec::new();
    for i in 0..mobs.len() {
        if !mobs[i].ai.brain_broadcasts.is_empty() {
            for b in mobs[i].ai.brain_broadcasts.drain(..) {
                broadcasts.push((i, b));
            }
        }
    }
    for (source, broadcast) in broadcasts {
        match broadcast {
            BrainBroadcast::HoglinAttackPlayer { position }
            | BrainBroadcast::HoglinAttackMob { position, .. } => {
                let target_mob = match broadcast {
                    BrainBroadcast::HoglinAttackMob { index, .. } => {
                        if index < snapshot.len() && snapshot[index].alive {
                            Some(index)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let is_player = matches!(broadcast, BrainBroadcast::HoglinAttackPlayer { .. });
                for j in 0..mobs.len() {
                    if j == source
                        || snapshot[j].kind != MobKind::Hoglin
                        || snapshot[j].baby
                        || !snapshot[j].alive
                    {
                        continue;
                    }
                    if !visible_between(source, j) {
                        continue;
                    }
                    let new_d2 = (position - snapshot[j].position).magnitude2();
                    let current_d2 = {
                        let Some(hs) = mobs[j].hoglin.as_ref() else {
                            continue;
                        };
                        if hs.pacified_ticks > 0 {
                            continue;
                        }
                        hs.target_mob
                            .map(|t| (t.position - snapshot[j].position).magnitude2())
                            .or_else(|| {
                                if hs.target_player {
                                    Some(new_d2)
                                } else {
                                    None
                                }
                            })
                    };
                    if current_d2.map_or(true, |c| new_d2 <= c) {
                        if let Some(hs) = mobs[j].hoglin.as_mut() {
                            if is_player {
                                hs.target_player = true;
                                hs.target_mob = None;
                            } else if let Some(idx) = target_mob {
                                hs.target_mob = Some(target_of(idx));
                                hs.target_player = false;
                            }
                            hs.unreachable_ticks = 0;
                        }
                    }
                }
            }
            BrainBroadcast::HoglinRetreatMob { index, position } => {
                if index >= snapshot.len() || !snapshot[index].alive {
                    continue;
                }
                for j in 0..mobs.len() {
                    if j == source
                        || snapshot[j].kind != MobKind::Hoglin
                        || snapshot[j].baby
                        || !snapshot[j].alive
                    {
                        continue;
                    }
                    if !visible_between(source, j) {
                        continue;
                    }
                    let recv_pos = snapshot[j].position;
                    let mut chosen_index = index;
                    let mut chosen_d2 = (position - recv_pos).magnitude2();
                    if let Some(hs) = mobs[j].hoglin.as_ref() {
                        if let Some(t) = hs.avoid_mob {
                            let d2 = (t.position - recv_pos).magnitude2();
                            if d2 < chosen_d2 {
                                chosen_d2 = d2;
                                chosen_index = t.index;
                            }
                        }
                        if let Some(t) = hs.target_mob {
                            let d2 = (t.position - recv_pos).magnitude2();
                            if d2 < chosen_d2 {
                                chosen_index = t.index;
                            }
                        }
                    }
                    let mut rng = mobs[j].rng;
                    let ticks = HOGLIN_RETREAT_MIN
                        + crate::entity::rand_int(&mut rng, HOGLIN_RETREAT_SAMPLE) as i32;
                    mobs[j].rng = rng;
                    mobs[j].ai.walk_target = None;
                    mobs[j].ai.nav.stop();
                    if let Some(hs) = mobs[j].hoglin.as_mut() {
                        hs.avoid_mob = (chosen_index < snapshot.len())
                            .then(|| target_of(chosen_index));
                        hs.avoid_player = false;
                        hs.avoid_ticks = ticks;
                        hs.target_mob = None;
                        hs.target_player = false;
                        hs.unreachable_ticks = 0;
                        hs.walk_mult = 0.0;
                    }
                }
            }
            BrainBroadcast::PiglinAngerPlayer { position }
            | BrainBroadcast::PiglinAngerMob { position, .. } => {
                let is_player = matches!(broadcast, BrainBroadcast::PiglinAngerPlayer { .. });
                let target_index = match broadcast {
                    BrainBroadcast::PiglinAngerMob { index, .. }
                        if index < snapshot.len() && snapshot[index].alive =>
                    {
                        Some(index)
                    }
                    BrainBroadcast::PiglinAngerMob { .. } => None,
                    _ => None,
                };
                for j in 0..mobs.len() {
                    if j == source || !snapshot[j].alive || snapshot[j].baby {
                        continue;
                    }
                    let kind = snapshot[j].kind;
                    if !matches!(kind, MobKind::Piglin | MobKind::PiglinBrute) {
                        continue;
                    }
                    if (snapshot[j].position - snapshot[source].position).magnitude2()
                        > BRAIN_SENSOR_RANGE * BRAIN_SENSOR_RANGE
                    {
                        continue;
                    }
                    let new_d2 = (position - snapshot[j].position).magnitude2();
                    if kind == MobKind::Piglin {
                        if !is_player {
                            // Cible mob : seul le hoglin est modélisé pour un
                            // piglin (chasse) ; un hoglin ne peut être ciblé
                            // que par un piglin qui peut chasser.
                            let Some(idx) = target_index else { continue };
                            if snapshot[idx].kind != MobKind::Hoglin
                                || snapshot[idx].baby
                                || mobs[j].ai.piglin_cannot_hunt
                                || mobs[idx].hoglin.as_ref().is_some_and(|h| h.cannot_be_hunted)
                            {
                                continue;
                            }
                            let current_d2 = if mobs[j].ai.piglin_angry {
                                Some(0.0)
                            } else {
                                mobs[j]
                                    .ai
                                    .piglin_hunt_target
                                    .map(|t| (t.position - snapshot[j].position).magnitude2())
                            };
                            if current_d2.map_or(true, |c| new_d2 <= c) {
                                let s = snapshot[idx];
                                mobs[j].ai.piglin_hunt_target =
                                    Some(crate::entity::mob::PiglinTarget {
                                        index: idx,
                                        position: s.position,
                                        width: s.width,
                                        velocity: s.velocity,
                                        on_ground: s.on_ground,
                                        knockback_resistance: s.knockback_resistance,
                                    });
                                mobs[j].ai.piglin_angry = false;
                            }
                        } else {
                            let current_d2 = if mobs[j].ai.piglin_angry {
                                Some(new_d2)
                            } else {
                                mobs[j]
                                    .ai
                                    .piglin_hunt_target
                                    .map(|t| (t.position - snapshot[j].position).magnitude2())
                            };
                            if current_d2.map_or(true, |c| new_d2 <= c) {
                                mobs[j].ai.piglin_angry = true;
                                mobs[j].ai.anger_ticks = crate::entity::mob::PIGLIN_ANGER_DURATION;
                                mobs[j].ai.piglin_hunt_target = None;
                            }
                        }
                    } else if let Some(st) = mobs[j].piglin_brute.as_mut() {
                        if !is_player {
                            let Some(idx) = target_index else { continue };
                            // `canHunt()` est faux pour un PiglinBrute : un
                            // hoglin ne lui est pas attribué par la diffusion.
                            if snapshot[idx].kind == MobKind::Hoglin {
                                continue;
                            }
                            let current_d2 = if st.angry_player_ticks > 0 {
                                Some(0.0)
                            } else {
                                st.angry_mob
                                    .map(|t| (t.position - snapshot[j].position).magnitude2())
                            };
                            if current_d2.map_or(true, |c| new_d2 <= c) {
                                st.angry_mob = Some(target_of(idx));
                                st.angry_mob_ticks = PIGLIN_BRUTE_ANGER_DURATION;
                                st.angry_player_ticks = 0;
                            }
                        } else {
                            let current_d2 = if st.angry_player_ticks > 0 {
                                Some(new_d2)
                            } else {
                                st.angry_mob
                                    .map(|t| (t.position - snapshot[j].position).magnitude2())
                            };
                            if current_d2.map_or(true, |c| new_d2 <= c) {
                                st.angry_player_ticks = PIGLIN_BRUTE_ANGER_DURATION;
                                st.angry_mob = None;
                                st.angry_mob_ticks = 0;
                            }
                        }
                    }
                }
            }
        }
    }

    // ── Senseurs et cibles par mob ─────────────────────────────────────────
    for i in 0..mobs.len() {
        match snapshot[i].kind {
            MobKind::Zoglin => {
                let Some(mut st) = mobs[i].zoglin.take() else {
                    continue;
                };
                // Riposte sur blessure par un mob (`Zoglin.hurt`).
                if let Some(att) = st.pending_retaliate_mob.take() {
                    if att < snapshot.len() && snapshot[att].alive {
                        let current_d2 = st
                            .target_mob
                            .map(|t| (t.position - snapshot[i].position).magnitude2());
                        let new_d2 =
                            (snapshot[att].position - snapshot[i].position).magnitude2();
                        if current_d2.map_or(true, |c| new_d2 <= c + 16.0) {
                            st.target_mob = Some(target_of(att));
                            st.target_mob_ticks =
                                crate::entity::mob::ZOGLIN_ATTACK_TARGET_EXPIRY;
                            st.target_player = false;
                            st.target_player_ticks = 0;
                            st.unreachable_ticks = 0;
                        }
                    }
                }
                if let Some(t) = st.target_mob {
                    let valid = t.index < snapshot.len()
                        && snapshot[t.index].alive
                        && !matches!(
                            snapshot[t.index].kind,
                            MobKind::Zoglin | MobKind::Creeper
                        );
                    if valid {
                        st.target_mob = Some(target_of(t.index));
                    } else {
                        st.target_mob = None;
                        st.target_mob_ticks = 0;
                    }
                }
                // `NEAREST_VISIBLE_LIVING_ENTITIES.findClosest(isTargetable)`.
                let mut nearest: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i || !snapshot[j].alive {
                        continue;
                    }
                    if matches!(
                        snapshot[j].kind,
                        MobKind::Zoglin | MobKind::Creeper | MobKind::Ghast
                    ) {
                        continue;
                    }
                    if !visible_between(i, j) {
                        continue;
                    }
                    let d2 = (snapshot[j].position - snapshot[i].position).magnitude2();
                    if nearest.map_or(true, |(_, bd)| d2 < bd) {
                        nearest = Some((j, d2));
                    }
                }
                st.nearest_target = nearest.map(|(j, _)| target_of(j));
                mobs[i].zoglin = Some(st);
            }
            MobKind::Hoglin => {
                let Some(mut st) = mobs[i].hoglin.take() else {
                    continue;
                };
                // `HoglinSpecificSensor` : `NEAREST_REPELLENT` toutes les 20
                // ticks (`Sensor.DEFAULT_SCAN_RATE`).
                if st.repellent_scan <= 0 {
                    st.repellent = crate::entity::mob::find_nearest_hoglin_repellent(
                        world,
                        snapshot[i].position,
                    );
                    st.repellent_scan = 20;
                } else {
                    st.repellent_scan -= 1;
                }
                // Bébé blessé par un mob : retraite immédiate.
                if let Some(att) = st.pending_retreat_mob.take() {
                    if snapshot.get(att).is_some_and(|s| s.alive) {
                        let mut rng = mobs[i].rng;
                        let ticks = HOGLIN_RETREAT_MIN
                            + crate::entity::rand_int(&mut rng, HOGLIN_RETREAT_SAMPLE) as i32;
                        mobs[i].rng = rng;
                        st.avoid_mob = Some(target_of(att));
                        st.avoid_player = false;
                        st.avoid_ticks = ticks;
                        st.target_mob = None;
                        st.target_player = false;
                        st.unreachable_ticks = 0;
                        st.walk_mult = 0.0;
                        mobs[i].ai.walk_target = None;
                        mobs[i].ai.nav.stop();
                    }
                }
                // Adulte blessé par un mob : `maybeRetaliate`.
                if let Some(att) = st.pending_retaliate_mob.take() {
                    if let Some(s) = snapshot.get(att).filter(|s| s.alive) {
                        let has_avoid = st.avoid_mob.is_some() || st.avoid_player;
                        let skip_avoid_piglin = has_avoid && s.kind == MobKind::Piglin;
                        if !skip_avoid_piglin
                            && !matches!(s.kind, MobKind::Hoglin | MobKind::Ghast)
                            && visible_between(i, att)
                        {
                            let new_d2 = (s.position - snapshot[i].position).magnitude2();
                            let current_d2 = st
                                .target_mob
                                .map(|t| (t.position - snapshot[i].position).magnitude2());
                            if current_d2.map_or(true, |c| new_d2 <= c + 16.0) {
                                st.target_mob = Some(target_of(att));
                                st.target_player = false;
                                st.unreachable_ticks = 0;
                                mobs[i].ai.brain_broadcasts.push(
                                    BrainBroadcast::HoglinAttackMob {
                                        index: att,
                                        position: s.position,
                                    },
                                );
                            }
                        }
                    }
                }
                // `HoglinSpecificSensor` : piglins/hoglins adultes visibles.
                let mut adult_piglins = 0;
                let mut nearest_piglin: Option<(usize, f32)> = None;
                let mut adult_hoglins = 0;
                let mut visible_hoglins = Vec::new();
                let mut nearest_adult_hoglin: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i || !snapshot[j].alive || snapshot[j].baby {
                        continue;
                    }
                    if !visible_between(i, j) {
                        continue;
                    }
                    let d2 = (snapshot[j].position - snapshot[i].position).magnitude2();
                    match snapshot[j].kind {
                        MobKind::Piglin => {
                            adult_piglins += 1;
                            if nearest_piglin.map_or(true, |(_, bd)| d2 < bd) {
                                nearest_piglin = Some((j, d2));
                            }
                        }
                        MobKind::Hoglin => {
                            adult_hoglins += 1;
                            visible_hoglins.push(j);
                            if nearest_adult_hoglin.map_or(true, |(_, bd)| d2 < bd) {
                                nearest_adult_hoglin = Some((j, d2));
                            }
                        }
                        _ => {}
                    }
                }
                st.visible_adult_piglin_count = adult_piglins;
                st.visible_adult_hoglin_count = adult_hoglins;
                st.nearest_visible_adult_piglin = nearest_piglin.map(|(j, _)| target_of(j));
                st.visible_adult_hoglins = visible_hoglins;
                st.nearest_visible_adult = nearest_adult_hoglin.map(|(j, _)| target_of(j));
                // Rafraîchit les cibles mobs existantes.
                if let Some(t) = st.target_mob {
                    if t.index < snapshot.len()
                        && snapshot[t.index].alive
                        && snapshot[t.index].kind != MobKind::Ghast
                    {
                        st.target_mob = Some(target_of(t.index));
                    } else {
                        st.target_mob = None;
                        st.unreachable_ticks = 0;
                    }
                }
                if let Some(t) = st.avoid_mob {
                    if t.index < snapshot.len() && snapshot[t.index].alive {
                        st.avoid_mob = Some(target_of(t.index));
                    } else {
                        st.avoid_mob = None;
                        st.avoid_ticks = 0;
                        st.avoid_player = false;
                    }
                }
                mobs[i].hoglin = Some(st);
            }
            MobKind::PiglinBrute => {
                let Some(mut st) = mobs[i].piglin_brute.take() else {
                    continue;
                };
                // `wasHurtBy` → `maybeRetaliate` (mob) : les AbstractPiglin
                // sont ignorés (`!(entity instanceof AbstractPiglin)`).
                if let Some(att) = st.pending_anger_mob.take() {
                    if let Some(s) = snapshot.get(att).filter(|s| s.alive) {
                        if !matches!(s.kind, MobKind::Piglin | MobKind::PiglinBrute | MobKind::Ghast)
                        {
                            let d2 = (s.position - snapshot[i].position).magnitude2();
                            if d2 <= BRAIN_SENSOR_RANGE * BRAIN_SENSOR_RANGE {
                                st.angry_mob = Some(target_of(att));
                                st.angry_mob_ticks =
                                    crate::entity::mob::PIGLIN_BRUTE_ANGER_DURATION;
                                st.angry_player_ticks = 0;
                                mobs[i].ai.brain_broadcasts.push(
                                    BrainBroadcast::PiglinAngerMob {
                                        index: att,
                                        position: s.position,
                                    },
                                );
                            }
                        }
                    }
                }
                if let Some(t) = st.target_mob {
                    if t.index < snapshot.len() && snapshot[t.index].alive {
                        st.target_mob = Some(target_of(t.index));
                    } else {
                        st.target_mob = None;
                        st.unreachable_ticks = 0;
                    }
                }
                if let Some(t) = st.angry_mob {
                    if t.index < snapshot.len()
                        && snapshot[t.index].alive
                        && snapshot[t.index].kind != MobKind::Ghast
                    {
                        st.angry_mob = Some(target_of(t.index));
                    } else {
                        st.angry_mob = None;
                        st.angry_mob_ticks = 0;
                    }
                }
                // `PiglinBruteSpecificSensor` + `InteractWith`.
                let mut nemesis: Option<(usize, f32)> = None;
                let mut peer: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i || !snapshot[j].alive {
                        continue;
                    }
                    let kind = snapshot[j].kind;
                    if matches!(kind, MobKind::Wither | MobKind::WitherSkeleton)
                        && visible_between(i, j)
                    {
                        let d2 = (snapshot[j].position - snapshot[i].position).magnitude2();
                        if nemesis.map_or(true, |(_, bd)| d2 < bd) {
                            nemesis = Some((j, d2));
                        }
                    }
                    if matches!(kind, MobKind::Piglin | MobKind::PiglinBrute)
                        && !snapshot[j].baby
                        && visible_between(i, j)
                    {
                        let d2 = (snapshot[j].position - snapshot[i].position).magnitude2();
                        if d2 <= 8.0 * 8.0 && peer.map_or(true, |(_, bd)| d2 < bd) {
                            peer = Some((j, d2));
                        }
                    }
                }
                st.nemesis = nemesis.map(|(j, _)| target_of(j));
                st.interact_peer = peer.map(|(j, _)| target_of(j));
                mobs[i].piglin_brute = Some(st);
            }
            MobKind::Axolotl => {
                let Some(mut st) = mobs[i].axolotl.take() else {
                    continue;
                };
                let is_hostile = |kind: MobKind| {
                    matches!(kind, MobKind::Drowned | MobKind::Guardian | MobKind::ElderGuardian)
                };
                let is_hunt = |kind: MobKind| {
                    matches!(
                        kind,
                        MobKind::Cod
                            | MobKind::Salmon
                            | MobKind::TropicalFish
                            | MobKind::Pufferfish
                            | MobKind::Squid
                            | MobKind::GlowSquid
                            | MobKind::Tadpole
                    )
                };
                // `NEAREST_ATTACKABLE` (`AxolotlAttackablesSensor`, 8 blocs,
                // cible dans l'eau, ligne de vue, `HAS_HUNTING_COOLDOWN` pour
                // les proies de chasse).
                let mut nearest: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i || !snapshot[j].alive || !snapshot[j].in_water {
                        continue;
                    }
                    let s = snapshot[j];
                    let d2 = (s.position - snapshot[i].position).magnitude2();
                    if d2 > crate::entity::mob::AXOLOTL_TARGET_RANGE
                        * crate::entity::mob::AXOLOTL_TARGET_RANGE
                    {
                        continue;
                    }
                    let ok = is_hostile(s.kind)
                        || (is_hunt(s.kind) && st.hunting_cooldown == 0);
                    if !ok {
                        continue;
                    }
                    if !behaviors::has_line_of_sight(world, snapshot[i].eye, s.eye) {
                        continue;
                    }
                    if nearest.map_or(true, |(_, bd)| d2 < bd) {
                        nearest = Some((j, d2));
                    }
                }
                st.nearest_attackable = nearest.map(|(j, _)| target_of(j));
                // `NEAREST_VISIBLE_ADULT` (AdultSensor : même espèce adulte).
                let mut adult: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i
                        || snapshot[j].kind != MobKind::Axolotl
                        || snapshot[j].baby
                        || !visible_between(i, j)
                    {
                        continue;
                    }
                    let d2 = (snapshot[j].position - snapshot[i].position).magnitude2();
                    if adult.map_or(true, |(_, bd)| d2 < bd) {
                        adult = Some((j, d2));
                    }
                }
                st.nearest_adult = adult.map(|(j, _)| target_of(j));
                // `StopAttackingIfTargetInvalid` : la cible mob reste tant
                // qu'elle est vivante et attaquable.
                if let Some(t) = st.attack_mob {
                    let idx = t.index;
                    let ok = snapshot.get(idx).is_some_and(|s| {
                        s.alive
                            && s.in_water
                            && (is_hostile(s.kind)
                                || (is_hunt(s.kind) && st.hunting_cooldown == 0))
                    });
                    if ok {
                        st.attack_mob = Some(target_of(idx));
                    } else {
                        st.attack_mob = None;
                        st.unreachable_ticks = 0;
                    }
                }
                mobs[i].axolotl = Some(st);
            }
            MobKind::Goat => {
                let Some(mut st) = mobs[i].goat.take() else {
                    continue;
                };
                // `NEAREST_VISIBLE_LIVING_ENTITIES` filtré par
                // `RAM_TARGET_CONDITIONS` (hors chèvres, ≤ 16, ligne de vue).
                let mut nearest: Option<(usize, f32)> = None;
                let mut adult: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i || !snapshot[j].alive || !visible_between(i, j) {
                        continue;
                    }
                    let s = snapshot[j];
                    let d2 = (s.position - snapshot[i].position).magnitude2();
                    if s.kind != MobKind::Goat
                        && nearest.map_or(true, |(_, bd)| d2 < bd)
                    {
                        nearest = Some((j, d2));
                    }
                    if s.kind == MobKind::Goat
                        && !s.baby
                        && adult.map_or(true, |(_, bd)| d2 < bd)
                    {
                        adult = Some((j, d2));
                    }
                }
                st.nearest_visible_mob = nearest.map(|(j, _)| target_of(j));
                st.nearest_adult = adult.map(|(j, _)| target_of(j));
                if let Some(t) = st.ram_entity_mob {
                    if snapshot.get(t.index).is_some_and(|s| s.alive) {
                        st.ram_entity_mob = Some(target_of(t.index));
                    } else {
                        st.ram_entity_mob = None;
                    }
                }
                if let Some(t) = st.ram_candidate_mob {
                    if snapshot.get(t.index).is_some_and(|s| s.alive) {
                        st.ram_candidate_mob = Some(target_of(t.index));
                    } else {
                        st.ram_candidate_mob = None;
                    }
                }
                mobs[i].goat = Some(st);
            }
            MobKind::Camel => {
                let Some(mut st) = mobs[i].camel.take() else {
                    continue;
                };
                let mut adult: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i
                        || snapshot[j].kind != MobKind::Camel
                        || snapshot[j].baby
                        || !visible_between(i, j)
                    {
                        continue;
                    }
                    let d2 = (snapshot[j].position - snapshot[i].position).magnitude2();
                    if adult.map_or(true, |(_, bd)| d2 < bd) {
                        adult = Some((j, d2));
                    }
                }
                st.nearest_adult = adult.map(|(j, _)| target_of(j));
                mobs[i].camel = Some(st);
            }
            MobKind::Frog => {
                let Some(mut st) = mobs[i].frog.take() else {
                    continue;
                };
                // `FrogAttackablesSensor` : `Frog.canEat` (slime/magma cube
                // taille 1), ≤ 10 blocs, cible non inatteignable, ligne de vue.
                let mut nearest: Option<(usize, f32)> = None;
                for j in 0..snapshot.len() {
                    if j == i || !snapshot[j].alive {
                        continue;
                    }
                    let s = snapshot[j];
                    let edible = matches!(s.kind, MobKind::Slime | MobKind::MagmaCube)
                        && s.size == 1;
                    if !edible {
                        continue;
                    }
                    let d = s.position - snapshot[i].position;
                    let d2 = d.magnitude2();
                    if d2 > 100.0 {
                        continue;
                    }
                    if st
                        .unreachable
                        .iter()
                        .any(|(idx, exp)| *idx == j && *exp > 0)
                    {
                        continue;
                    }
                    if !behaviors::has_line_of_sight(world, snapshot[i].eye, s.eye) {
                        continue;
                    }
                    if nearest.map_or(true, |(_, bd)| d2 < bd) {
                        nearest = Some((j, d2));
                    }
                }
                st.nearest_attackable = nearest.map(|(j, _)| target_of(j));
                if let Some(t) = st.attack_mob {
                    let still_edible = snapshot.get(t.index).is_some_and(|s| {
                        s.alive
                            && matches!(s.kind, MobKind::Slime | MobKind::MagmaCube)
                            && s.size == 1
                    });
                    if still_edible {
                        st.attack_mob = Some(target_of(t.index));
                    } else {
                        st.attack_mob = None;
                    }
                }
                mobs[i].frog = Some(st);
            }
            _ => {}
        }
    }
}

/// Contexte inter-entités des **Brains V3** : Allay uniquement.
///
/// Remplace les senseurs que le tick d'un mob ne peut pas exécuter :
///   - `NearestItemSensor` (`NEAREST_VISIBLE_WANTED_ITEM` : items dans
///     l'AABB gonflée de (32, 16, 32), triés par distance, filtre
///     `Allay.wantsToPickUp` puis `closerThan(32)` + ligne de vue) ;
///   - `VibrationUser` + `JukeboxListener` : événements `NoteBlockPlay`
///     (rayon 16) et `JukeboxPlay`/`JukeboxStopPlay` (rayon 10) lus dans
///     `World::vibration_log` (curseur `AllayState::event_seq`) et
///     `World::pending_note_blocks`.
///
/// Appelée par `app::mobs::update_mobs` avant les ticks (et par les tests).
/// Contexte alimentaire du panda pour `PandaSitGoal` : `nearby_food_6` (un
/// `ItemEntity` bambou/gâteau sans délai de ramassage dont l'AABB coupe celle
/// du panda gonflée de 6) et `nearby_food_8` (premier dans la boîte gonflée
/// de 8, dans l'ordre de `getEntitiesOfClass`). Appelée par
/// `app::mobs::update_mobs` avant les ticks.
/// Contexte de `FoxSearchForItemsGoal` : position du premier `ItemEntity`
/// autorisé (`!hasPickUpDelay && isAlive`, `Fox.ALLOWED_ITEMS`) dont l'AABB
/// coupe celle du renard gonflée de 8 blocs, dans l'ordre de la liste ; `None`
/// sinon. Appelée par `app::mobs::update_mobs` avant les ticks.
/// Contexte du dauphin avant les ticks : `PlayWithItemsGoal` (premier
/// `ItemEntity` de `ALLOWED_ITEMS` — en vie, sans délai de ramassage,
/// `isInWater` — dont l'AABB coupe celle du dauphin gonflée de 8 blocs) et
/// `FollowBoatGoal` (contexte bateau du joueur conduisant, voir
/// `DolphinBoatContext`). Appelée par `app::mobs::update_mobs` après le
/// ramassage `Mob.aiStep` et avant la boucle des ticks.
pub fn assign_dolphin_context(
    mobs: &mut [Mob],
    items: &[crate::entity::ItemEntity],
    boat: Option<crate::entity::mob::DolphinBoatContext>,
) {
    for mob in mobs.iter_mut() {
        if mob.kind != MobKind::Dolphin {
            continue;
        }
        let aabb = mob.aabb();
        let Some(st) = mob.dolphin.as_mut() else {
            continue;
        };
        st.play_item = None;
        st.boat_context = boat;
        if items.is_empty() {
            continue;
        }
        for item in items {
            if item.count == 0 || item.pickup_delay > 0 || !item.touching_water {
                continue;
            }
            let ia = item.aabb();
            if ia.min.x <= aabb.max.x + 8.0
                && ia.max.x >= aabb.min.x - 8.0
                && ia.min.y <= aabb.max.y + 8.0
                && ia.max.y >= aabb.min.y - 8.0
                && ia.min.z <= aabb.max.z + 8.0
                && ia.max.z >= aabb.min.z - 8.0
            {
                st.play_item = Some(item.position);
                break;
            }
        }
    }
}

pub fn assign_fox_context(mobs: &mut [Mob], items: &[crate::entity::ItemEntity]) {
    for mob in mobs.iter_mut() {
        if mob.kind != MobKind::Fox {
            continue;
        }
        mob.ai.fox_search_item = None;
        if items.is_empty() {
            continue;
        }
        let aabb = mob.aabb();
        for item in items {
            if item.count == 0 || item.pickup_delay > 0 {
                continue;
            }
            let ia = item.aabb();
            if ia.min.x <= aabb.max.x + 8.0
                && ia.max.x >= aabb.min.x - 8.0
                && ia.min.y <= aabb.max.y + 8.0
                && ia.max.y >= aabb.min.y - 8.0
                && ia.min.z <= aabb.max.z + 8.0
                && ia.max.z >= aabb.min.z - 8.0
            {
                mob.ai.fox_search_item = Some(item.position);
                break;
            }
        }
    }
}

pub fn assign_panda_context(mobs: &mut [Mob], items: &[crate::entity::ItemEntity]) {
    for mob in mobs.iter_mut() {
        if mob.kind != MobKind::Panda {
            continue;
        }
        let aabb = mob.aabb();
        let Some(st) = mob.panda.as_mut() else { continue };
        st.nearby_food_6 = false;
        st.nearby_food_8 = None;
        if items.is_empty() {
            continue;
        }
        for item in items {
            if item.count == 0 || item.pickup_delay > 0 {
                continue;
            }
            let stack = crate::inventory::pickup_stack(item.item_id, item.block_id, item.count);
            if stack.is_empty() {
                continue;
            }
            let name = if stack.item {
                crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
            } else {
                crate::minecraft_data::block_name(stack.id)
            };
            if name != "bamboo" && name != "cake" {
                continue;
            }
            let ia = item.aabb();
            let intersects = |r: f32| {
                ia.min.x <= aabb.max.x + r
                    && ia.max.x >= aabb.min.x - r
                    && ia.min.y <= aabb.max.y + r
                    && ia.max.y >= aabb.min.y - r
                    && ia.min.z <= aabb.max.z + r
                    && ia.max.z >= aabb.min.z - r
            };
            if intersects(6.0) {
                st.nearby_food_6 = true;
            }
            if st.nearby_food_8.is_none() && intersects(8.0) {
                // `PandaSitGoal.start` navigue vers `ItemEntity` (centre).
                st.nearby_food_8 = Some(item.position);
            }
        }
    }
}

pub fn assign_allay_context(
    mobs: &mut [Mob],
    items: &[crate::entity::ItemEntity],
    world: &crate::world::world::World,
) {
    use crate::world::game_event::GameEvent;

    for i in 0..mobs.len() {
        if mobs[i].kind != MobKind::Allay {
            continue;
        }
        let Some(mut st) = mobs[i].allay.take() else {
            continue;
        };
        // ── VibrationSystem/Allay.VibrationUser + JukeboxListener ──────────
        let pos = mobs[i].position;
        let center = Vector3::new(pos.x, pos.y + mobs[i].height() * 0.5, pos.z);
        let in_range = |src: [f64; 3], radius: f32| -> bool {
            let d = Vector3::new(src[0] as f32, src[1] as f32, src[2] as f32) - center;
            d.magnitude2() <= radius * radius
        };
        let mut new_events: Vec<(u64, GameEvent, [f64; 3])> = Vec::new();
        for entry in &world.vibration_log {
            if entry.0 > st.event_seq {
                new_events.push(*entry);
            }
        }
        st.event_seq = world.next_vibration_seq.max(st.event_seq);
        for (_, event, src) in new_events {
            match event {
                GameEvent::JukeboxPlay => {
                    if in_range(src, crate::entity::mob::ALLAY_JUKEBOX_RADIUS) {
                        let bpos = [
                            src[0].floor() as i32,
                            src[1].floor() as i32,
                            src[2].floor() as i32,
                        ];
                        if !st.dancing {
                            st.jukebox_pos = Some(bpos);
                            st.dancing = true;
                        }
                    }
                }
                GameEvent::JukeboxStopPlay => {
                    let bpos = [
                        src[0].floor() as i32,
                        src[1].floor() as i32,
                        src[2].floor() as i32,
                    ];
                    if st.jukebox_pos == Some(bpos) || st.jukebox_pos.is_none() {
                        st.jukebox_pos = None;
                        st.dancing = false;
                    }
                }
                GameEvent::NoteBlockPlay => {
                    if in_range(src, crate::entity::mob::BRAIN_SENSOR_RANGE) {
                        let bpos = [
                            src[0].floor() as i32,
                            src[1].floor() as i32,
                            src[2].floor() as i32,
                        ];
                        match st.liked_noteblock_pos {
                            None => {
                                st.liked_noteblock_pos = Some(bpos);
                                st.liked_noteblock_cooldown =
                                    crate::entity::mob::ALLAY_NOTEBLOCK_COOLDOWN;
                            }
                            Some(p) if p == bpos => {
                                st.liked_noteblock_cooldown =
                                    crate::entity::mob::ALLAY_NOTEBLOCK_COOLDOWN;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        for (bpos, _, _) in &world.pending_note_blocks {
            let arr = [bpos.0, bpos.1, bpos.2];
            let src = [bpos.0 as f64 + 0.5, bpos.1 as f64, bpos.2 as f64 + 0.5];
            if in_range(src, crate::entity::mob::BRAIN_SENSOR_RANGE) {
                match st.liked_noteblock_pos {
                    None => {
                        st.liked_noteblock_pos = Some(arr);
                        st.liked_noteblock_cooldown =
                            crate::entity::mob::ALLAY_NOTEBLOCK_COOLDOWN;
                    }
                    Some(p) if p == arr => {
                        st.liked_noteblock_cooldown =
                            crate::entity::mob::ALLAY_NOTEBLOCK_COOLDOWN;
                    }
                    _ => {}
                }
            }
        }
        // ── NearestItemSensor ──────────────────────────────────────────────
        // Remet l'état pour que `allay_wants_to_pickup` lise l'inventaire.
        mobs[i].allay = Some(st);
        let eye = mobs[i].eye_position();
        let width = mobs[i].width();
        let height = mobs[i].height();
        let mut best: Option<(usize, f32, Vector3<f32>)> = None;
        for (j, item) in items.iter().enumerate() {
            if item.item_id == 0 || item.count == 0 {
                continue;
            }
            let d = item.position - pos;
            if d.x.abs() > 32.0 + width * 0.5
                || d.z.abs() > 32.0 + width * 0.5
                || d.y.abs() > 16.0 + height
            {
                continue;
            }
            let count = item.count.min(u8::MAX as u32) as u8;
            let stack = crate::inventory::ItemStack::new_item(item.item_id, count);
            if !mobs[i].allay_wants_to_pickup_with_meta(&stack, item.meta.as_ref()) {
                continue;
            }
            if d.magnitude() >= crate::entity::mob::ALLAY_WANTED_ITEM_RANGE {
                continue;
            }
            let item_center = item.position
                + Vector3::new(
                    0.0,
                    crate::entity::ITEM_HEIGHT * 0.5,
                    0.0,
                );
            if !behaviors::has_line_of_sight(world, eye, item_center) {
                continue;
            }
            let d2 = d.magnitude2();
            if best.map_or(true, |(_, bd, _)| d2 < bd) {
                best = Some((j, d2, item.position));
            }
        }
        if let Some(st) = mobs[i].allay.as_mut() {
            st.wanted_item = best.map(|(_, _, p)| p);
        }
    }
}

/// Remplit `ai.parent_pos` (`FollowParentGoal`, `FollowParentGoal.java:332`) :
/// pour chaque bébé, l'adulte **de même espèce** le plus proche dans la boîte
/// 8×4×8 (`canUse`, l. 336), retenu si la distance² > 9 (« ne pas suivre si
/// plus proche que 3 blocs », l. 352). Le suivi s'arrête au-delà de 16 blocs
/// (`canContinueToUse` : d² < 256, l. 368).
///
/// Même schéma que `breeding::assign_mates` : à appeler avant les ticks des
/// mobs. Non branché dans `app/mobs.rs` par cette étape (hors périmètre) ; les
/// tests l'exercent directement.
pub fn assign_parents(mobs: &mut [Mob]) {
    // Efface d'abord le suivi des adultes (comportement historique) ; s'il n'y
    // a aucun bébé, aucune autre écriture n'a lieu : ni snapshot ni O(n²).
    let mut any_baby = false;
    for mob in mobs.iter_mut() {
        if !mob.baby {
            mob.ai.parent_pos = None;
        } else {
            any_baby = true;
        }
    }
    if !any_baby {
        return;
    }
    let snapshot: Vec<(MobKind, Vector3<f32>, bool)> =
        mobs.iter().map(|m| (m.kind, m.position, m.baby)).collect();
    for (i, mob) in mobs.iter_mut().enumerate() {
        if !mob.baby {
            continue;
        }
        let mut best: Option<(f32, Vector3<f32>)> = None;
        for (j, (kind, pos, baby)) in snapshot.iter().enumerate() {
            if i == j || *baby || *kind != mob.kind {
                continue;
            }
            let d = *pos - mob.position;
            if d.x.abs() > 8.0 || d.y.abs() > 4.0 || d.z.abs() > 8.0 {
                continue;
            }
            let d2 = d.magnitude2();
            if d2 < 9.0 {
                continue;
            }
            if best.map_or(true, |(bd, _)| d2 < bd) {
                best = Some((d2, *pos));
            }
        }
        mob.ai.parent_pos = best.map(|(_, p)| p);
    }
}

/// `AbstractSchoolingFish` : banc de poissons (Cod/Salmon/TropicalFish) —
/// même schéma que [`assign_parents`], appelé avant les ticks des mobs par
/// l'app (`app::mobs::update_mobs`). Porte la formation `FollowFlockLeaderGoal.canUse`
/// (`nextStartTick` = `reducedTickDelay(200 + nextInt(200) % 20)`, recherche
/// des congénères de **même classe** dans l'AABB gonflée `(8, 8, 8)`,
/// leader préféré `canBeFollowed` sinon soi-même, ajout des non-suiveurs
/// limité à `getMaxSchoolSize()` : 5 pour le saumon, 4 sinon) et entretient
/// `fish_school_size` (nombre de suiveurs vivants + 1) ainsi que les liens
/// `fish_leader`. Les maillons morts ou d'une autre espèce sont rompus.
pub fn assign_fish_schools(mobs: &mut [Mob]) {
    use crate::entity::ai::entity_view::aabb_intersects;
    use crate::entity::mob::is_schooling_fish;
    use crate::entity::rand_int;
    use cgmath::Point3;

    let n = mobs.len();
    let mut schooling = vec![false; n];
    let mut any = false;
    for (i, m) in mobs.iter().enumerate() {
        if is_schooling_fish(m.kind) {
            schooling[i] = true;
            any = true;
        }
    }
    if !any {
        return;
    }
    // Snapshot immuable (uid, espèce, boîte, vivant) et table uid → indice.
    let mut uid_index: Vec<(u64, usize)> = Vec::new();
    let mut boxes: Vec<Option<crate::physics::collision::Aabb>> = Vec::with_capacity(n);
    let mut alive: Vec<bool> = Vec::with_capacity(n);
    let mut kinds: Vec<MobKind> = Vec::with_capacity(n);
    for (i, m) in mobs.iter().enumerate() {
        uid_index.push((m.uid, i));
        kinds.push(m.kind);
        alive.push(m.is_alive() && !m.discarded);
        boxes.push(Some(m.aabb()));
    }
    let find_index = |uid: u64| -> Option<usize> {
        uid_index.iter().find(|(u, _)| *u == uid).map(|(_, i)| *i)
    };
    // 1) Valide les liens de suivi (leader vivant, même espèce, pas soi-même).
    let mut follower = vec![false; n];
    for i in 0..n {
        if !schooling[i] {
            continue;
        }
        if let Some(leader_id) = mobs[i].ai.fish_leader {
            let ok = find_index(leader_id.0).is_some_and(|li| {
                li != i && schooling[li] && alive[li] && kinds[li] == kinds[i]
            });
            if ok {
                follower[i] = true;
            } else {
                mobs[i].ai.fish_leader = None;
            }
        }
    }
    // 2) Recalcule `school_size` de chaque poisson à partir des liens valides.
    for i in 0..n {
        if schooling[i] {
            mobs[i].ai.fish_school_size = 1;
        }
    }
    for i in 0..n {
        if follower[i] {
            if let Some(lid) = mobs[i].ai.fish_leader {
                if let Some(li) = find_index(lid.0) {
                    mobs[li].ai.fish_school_size =
                        mobs[li].ai.fish_school_size.saturating_add(1);
                }
            }
        }
    }
    // 3) Formation : un poisson sans suiveurs et non suiveur décompte son
    //    minuteur ; à zéro il fonde/choisit un banc dans sa boîte gonflée de 8.
    for i in 0..n {
        if !schooling[i] || !alive[i] || follower[i] {
            continue;
        }
        if mobs[i].ai.fish_school_size > 1 {
            continue;
        }
        if mobs[i].ai.fish_next_start_tick > 0 {
            mobs[i].ai.fish_next_start_tick -= 1;
            continue;
        }
        let roll = rand_int(&mut mobs[i].rng, 200) as i32;
        mobs[i].ai.fish_next_start_tick = reduced_tick_delay(200 + roll % 20);
        let kmax = |idx: usize| -> i32 {
            if kinds[idx] == MobKind::Salmon { 5 } else { 4 }
        };
        // Liste `getEntitiesOfClass(getClass(), bbox.inflate(8,8,8))`.
        let b = boxes[i].expect("boîte");
        let query = crate::physics::collision::Aabb {
            min: Point3::new(b.min.x - 8.0, b.min.y - 8.0, b.min.z - 8.0),
            max: Point3::new(b.max.x + 8.0, b.max.y + 8.0, b.max.z + 8.0),
        };
        let mut list: Vec<usize> = Vec::new();
        for j in 0..n {
            if !schooling[j] || !alive[j] || kinds[j] != kinds[i] {
                continue;
            }
            let Some(bj) = boxes[j] else { continue };
            if !aabb_intersects(&query, &bj) {
                continue;
            }
            let can_be_followed = mobs[j].ai.fish_school_size > 1
                && mobs[j].ai.fish_school_size < kmax(j);
            if can_be_followed || !follower[j] {
                list.push(j);
            }
        }
        // `DataFixUtils.orElse(list.filter(canBeFollowed).findAny(), this)`.
        let leader_idx = list
            .iter()
            .copied()
            .find(|&j| {
                mobs[j].ai.fish_school_size > 1 && mobs[j].ai.fish_school_size < kmax(j)
            })
            .unwrap_or(i);
        let leader_uid = mobs[leader_idx].uid;
        let room = (kmax(leader_idx) - mobs[leader_idx].ai.fish_school_size).max(0) as usize;
        let mut added = 0usize;
        let mut new_followers: Vec<usize> = Vec::new();
        for &j in &list {
            if added >= room {
                break;
            }
            if j == leader_idx || follower[j] {
                continue;
            }
            mobs[j].ai.fish_leader = Some(crate::entity::ai::EntityId::mob(leader_uid));
            new_followers.push(j);
            added += 1;
        }
        for j in new_followers {
            follower[j] = true;
            mobs[leader_idx].ai.fish_school_size =
                mobs[leader_idx].ai.fish_school_size.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn priorities(kind: MobKind) -> Vec<(i32, Goal)> {
        goals_for(kind)
            .iter()
            .map(|s| (s.priority, s.goal))
            .collect()
    }

    /// Les 79 mobs ont une table triée par priorité, sans doublon de but.
    #[test]
    fn tables_couvrent_les_79_mobs() {
        for kind in MobKind::ALL {
            let table = goals_for(kind);
            assert!(
                table.windows(2).all(|w| w[0].priority <= w[1].priority),
                "{kind:?} : table non triée par priorité"
            );
            let mut goals: Vec<Goal> = table.iter().map(|s| s.goal).collect();
            let n = goals.len();
            goals.dedup();
            assert_eq!(goals.len(), n, "{kind:?} : but dupliqué");
        }
    }

    /// Drapeaux de contrôle, interruptibilité et `requiresUpdateEveryTick`
    /// des buts portés, tels que déclarés par les classes Java.
    #[test]
    fn flags_et_requires_every_tick_vanilla() {
        use crate::entity::ai::{GoalFlags, GoalMeta};
        let cases: &[(Goal, GoalFlags, bool)] = &[
            (Goal::Float, GoalFlags::JUMP, true), // FloatGoal.java:12,20
            (Goal::Stare, GoalFlags::JUMP | GoalFlags::MOVE, false), // EnderMan.java:390
            (Goal::MeleeAttack, GoalFlags::MOVE | GoalFlags::LOOK, true),
            (Goal::Breed, GoalFlags::MOVE | GoalFlags::LOOK, false),
            (Goal::Tempt, GoalFlags::MOVE | GoalFlags::LOOK, false),
            (Goal::Panic, GoalFlags::MOVE, false),
            (Goal::Avoid, GoalFlags::MOVE, false),
            (Goal::Swell, GoalFlags::MOVE, true), // SwellGoal.java:21,32
            (Goal::RangedAttack, GoalFlags::MOVE | GoalFlags::LOOK, true),
            (Goal::ShulkerAttack, GoalFlags::MOVE | GoalFlags::LOOK, true),
            (Goal::ShulkerPeek, GoalFlags::NONE, false),
            (Goal::GuardianAttack, GoalFlags::MOVE | GoalFlags::LOOK, true),
            (
                Goal::EatBlock,
                GoalFlags::MOVE | GoalFlags::LOOK | GoalFlags::JUMP,
                false,
            ),
            (Goal::Leap, GoalFlags::JUMP | GoalFlags::MOVE, false),
            (
                Goal::SlimeJump,
                GoalFlags::MOVE | GoalFlags::LOOK | GoalFlags::JUMP,
                true,
            ),
            (Goal::FollowParent, GoalFlags::NONE, false), // aucun setFlags Java
            (Goal::FollowFlockLeader, GoalFlags::NONE, false), // aucun setFlags Java
            (Goal::Swim, GoalFlags::MOVE, false),
            (Goal::Wander, GoalFlags::MOVE, false),
            (Goal::FlyingWander, GoalFlags::MOVE, false),
            (Goal::RandomLookAround, GoalFlags::MOVE | GoalFlags::LOOK, true),
            (Goal::LookAtPlayer, GoalFlags::LOOK, false),
            (Goal::LookAtMob, GoalFlags::LOOK, false),
            (Goal::UseInvisibility, GoalFlags::NONE, false),
            (Goal::UseMilk, GoalFlags::NONE, false),
            (Goal::TradeWithPlayer, GoalFlags::JUMP | GoalFlags::MOVE, false),
            (Goal::LookAtTradingPlayer, GoalFlags::LOOK, false),
            (Goal::WanderToPosition, GoalFlags::MOVE, false),
            (Goal::MoveTowardsRestriction, GoalFlags::MOVE, false),
            (Goal::Interact, GoalFlags::LOOK | GoalFlags::MOVE, false),
            (Goal::TakeBlock, GoalFlags::NONE, false), // aucun setFlags Java
            (Goal::LeaveBlock, GoalFlags::NONE, false), // aucun setFlags Java
            (
                Goal::SitWhenOrderedToGoal,
                GoalFlags::JUMP | GoalFlags::MOVE,
                false,
            ),
            (Goal::FollowOwner, GoalFlags::MOVE | GoalFlags::LOOK, false),
            (Goal::FollowMob, GoalFlags::MOVE | GoalFlags::LOOK, false),
            (Goal::LlamaFollowCaravan, GoalFlags::MOVE, false),
            (Goal::MoveThroughVillage, GoalFlags::MOVE, false),
            (Goal::StrollThroughVillage, GoalFlags::MOVE, false),
            (Goal::PathfindToRaid, GoalFlags::MOVE, false),
            (Goal::LongDistancePatrol, GoalFlags::MOVE, false),
            (Goal::RaiderMoveThroughVillage, GoalFlags::MOVE, false),
            (Goal::MoveTowardsTarget, GoalFlags::MOVE, false),
            (Goal::MoveBackToVillage, GoalFlags::MOVE, false),
            (Goal::GolemRandomStroll, GoalFlags::MOVE, false),
            (Goal::HoldGroundAttack, GoalFlags::MOVE | GoalFlags::LOOK, true),
            (Goal::ObtainRaidLeaderBanner, GoalFlags::MOVE, false),
            (Goal::RaiderCelebration, GoalFlags::MOVE, false),
            (Goal::Beg, GoalFlags::LOOK, false),
            (Goal::RemoveTurtleEgg, GoalFlags::MOVE | GoalFlags::JUMP, true),
            (Goal::RaidGarden, GoalFlags::MOVE | GoalFlags::JUMP, true),
        ];
        for (goal, flags, every_tick) in cases {
            assert_eq!(goal.flags(), *flags, "flags de {goal:?}");
            assert_eq!(
                goal.requires_update_every_tick(),
                *every_tick,
                "requiresUpdateEveryTick de {goal:?}"
            );
            assert!(goal.is_interruptable(), "{goal:?} reste interruptible");
        }
    }

    /// Ordre d'insertion des tables aligné sur `registerGoals()` pour les
    /// partages de priorité (Parrot 0/0, PolarBear 1/1).
    #[test]
    fn ordre_insertion_des_ex_aequo_vanilla() {
        let parrot = priorities(MobKind::Parrot);
        assert_eq!(
            parrot,
            vec![
                (0, Goal::Panic),
                (0, Goal::Float),
                (1, Goal::LookAtPlayer),
                (2, Goal::SitWhenOrderedToGoal),
                (2, Goal::FollowOwner),
                (2, Goal::FlyingWander),
                (3, Goal::FollowMob),
            ]
        );
        let bear = priorities(MobKind::PolarBear);
        assert_eq!(
            &bear[..3],
            &[(0, Goal::Float), (1, Goal::MeleeAttack), (1, Goal::Panic)]
        );
    }

    /// Priorités Vanilla ponctuelles (cf. tables.rs pour les citations).
    #[test]
    fn priorites_vanilla_par_mob() {
        // Cow.java:39-52.
        assert_eq!(
            priorities(MobKind::Cow),
            vec![
                (0, Goal::Float),
                (1, Goal::Panic),
                (2, Goal::Breed),
                (3, Goal::Tempt),
                (4, Goal::FollowParent),
                (5, Goal::Wander),
                (6, Goal::LookAtPlayer),
                (7, Goal::RandomLookAround),
            ]
        );
        // Zombie.java:96-112 (ZombieAttackTurtleEggGoal 4, ZombieAttackGoal 2,
        // MoveThroughVillage 6, WaterAvoidingRandomStroll 7) ;
        // ZombifiedPiglin hérite du but 4 mais n'a pas le but 6.
        assert_eq!(
            priorities(MobKind::Zombie),
            vec![
                (2, Goal::MeleeAttack),
                (4, Goal::RemoveTurtleEgg),
                (6, Goal::MoveThroughVillage),
                (7, Goal::Wander),
                (8, Goal::LookAtPlayer),
                (8, Goal::RandomLookAround),
            ]
        );
        assert_eq!(
            priorities(MobKind::Husk),
            priorities(MobKind::Zombie),
            "Husk hérite de Zombie"
        );
        assert!(
            !priorities(MobKind::ZombifiedPiglin).contains(&(6, Goal::MoveThroughVillage))
        );
        assert!(
            priorities(MobKind::ZombifiedPiglin).contains(&(4, Goal::RemoveTurtleEgg)),
            "ZombifiedPiglin hérite de Zombie.registerGoals (but 4)"
        );
        assert!(
            priorities(MobKind::Drowned).contains(&(4, Goal::RemoveTurtleEgg)),
            "Drowned hérite de Zombie.registerGoals (but 4)"
        );
        assert_eq!(Goal::RemoveTurtleEgg.flags(), GoalFlags::MOVE | GoalFlags::JUMP);
        assert!(Goal::RemoveTurtleEgg.requires_update_every_tick());
        // Rabbit.java:93-105 : RaidGardenGoal 5 (MoveToBlockGoal 0.7/16).
        assert!(priorities(MobKind::Rabbit).contains(&(5, Goal::RaidGarden)));
        assert_eq!(Goal::RaidGarden.flags(), GoalFlags::MOVE | GoalFlags::JUMP);
        assert!(Goal::RaidGarden.requires_update_every_tick());
        // Fox.java:176 : FoxStrollThroughVillageGoal 9.
        assert!(priorities(MobKind::Fox).contains(&(9, Goal::StrollThroughVillage)));
        // Creeper.java:58-71 : SwellGoal priorité 2, MeleeAttackGoal priorité 4.
        let creeper = priorities(MobKind::Creeper);
        assert!(creeper.contains(&(2, Goal::Swell)));
        assert!(creeper.contains(&(4, Goal::MeleeAttack)));
        // EnderMan.java:93-104 : EndermanFreezeWhenLookedAt priorité 1.
        let enderman = priorities(MobKind::Enderman);
        assert!(enderman.contains(&(1, Goal::Stare)));
        assert!(enderman.contains(&(2, Goal::MeleeAttack)));
        assert!(enderman.contains(&(10, Goal::LeaveBlock)));
        assert!(enderman.contains(&(11, Goal::TakeBlock)));
        // PiglinAi (Brain) projeté : combat/errance/regards.
        let piglin = priorities(MobKind::Piglin);
        assert!(piglin.contains(&(1, Goal::MeleeAttack)));
        assert!(piglin.contains(&(5, Goal::Wander)));
        // Sheep.java:109-123 : EatBlockGoal priorité 5.
        assert!(priorities(MobKind::Sheep).contains(&(5, Goal::EatBlock)));
        // Slime.java:60-70 : les 4 buts de slime fusionnés (priorité 1).
        assert_eq!(priorities(MobKind::Slime), vec![(1, Goal::SlimeJump)]);
        assert_eq!(priorities(MobKind::MagmaCube), vec![(1, Goal::SlimeJump)]);
        // Squid.java:51-54 : SquidRandomMovementGoal 0 + SquidFleeGoal 1
        // (porté par Avoid).
        assert_eq!(
            priorities(MobKind::Squid),
            vec![(0, Goal::Swim), (1, Goal::Avoid)]
        );
        // Ocelot.java:92-105 : AvoidEntityGoal<Player> priorité 4.
        assert!(priorities(MobKind::Ocelot).contains(&(4, Goal::Avoid)));
        // AbstractSkeleton.java:68-79 : le squelette n'a PAS de mêlée (arc non
        // portable) — cf. `reassessWeaponGoal` (l. 153-176).
        assert!(!priorities(MobKind::Skeleton).contains(&(4, Goal::MeleeAttack)));
        assert!(!priorities(MobKind::Stray).contains(&(4, Goal::MeleeAttack)));
        // WitherSkeleton.java:80 : réévalué avec une épée de pierre → mêlée 4.
        assert!(priorities(MobKind::WitherSkeleton).contains(&(4, Goal::MeleeAttack)));
        assert_eq!(priorities(MobKind::Giant), vec![]);
        // SnowGolem.java:52-60 : RangedAttackGoal 1 (boules de neige).
        assert_eq!(
            priorities(MobKind::SnowGolem),
            vec![
                (1, Goal::RangedAttack),
                (2, Goal::Wander),
                (3, Goal::LookAtPlayer),
                (4, Goal::RandomLookAround),
            ]
        );
        // Drowned.java:70-83 : TridentAttackGoal 2 + DrownedAttackGoal 2.
        assert!(priorities(MobKind::Drowned).contains(&(2, Goal::RangedAttack)));
        assert!(priorities(MobKind::Drowned).contains(&(2, Goal::MeleeAttack)));
        // Llama.java:117-136 / TraderLlama.java:51-55 :
        // LlamaFollowCaravanGoal 2, RangedAttackGoal 3.
        assert_eq!(
            priorities(MobKind::Llama),
            vec![
                (0, Goal::Float),
                (2, Goal::LlamaFollowCaravan),
                (3, Goal::RangedAttack),
                (3, Goal::Panic),
                (4, Goal::Breed),
                (5, Goal::Tempt),
                (6, Goal::FollowParent),
                (7, Goal::Wander),
                (8, Goal::LookAtPlayer),
                (9, Goal::RandomLookAround),
            ]
        );
        assert!(priorities(MobKind::TraderLlama).contains(&(2, Goal::LlamaFollowCaravan)));
        assert!(priorities(MobKind::TraderLlama).contains(&(3, Goal::RangedAttack)));
        // Shulker.java:91-99 : ShulkerAttackGoal 4 + ShulkerPeekGoal 7.
        assert_eq!(
            priorities(MobKind::Shulker),
            vec![
                (1, Goal::LookAtPlayer),
                (4, Goal::ShulkerAttack),
                (7, Goal::ShulkerPeek),
                (8, Goal::RandomLookAround),
            ]
        );
        // Guardian.java:74-86 : GuardianAttackGoal 4.
        assert!(priorities(MobKind::Guardian).contains(&(4, Goal::GuardianAttack)));
        assert!(priorities(MobKind::ElderGuardian).contains(&(4, Goal::GuardianAttack)));
        // Giant : aucune IA en 1.20.1 (Giant.java:12-13, pas de registerGoals).
        assert!(goals_for(MobKind::Giant).is_empty());
        // Bat : aucun but (vol aléatoire dans `customServerAiStep`, Bat.java:117).
        assert!(goals_for(MobKind::Bat).is_empty());
        // Brain : table minimale moteur (Swim/BreedBehavior) ou vide.
        assert!(priorities(MobKind::Villager).is_empty());
        assert_eq!(priorities(MobKind::Warden), vec![(0, Goal::Float)]);
        // Vague vol : `FlyingWander` (WaterAvoidingRandomFlyingGoal /
        // ParrotWanderGoal / BeeWanderGoal) ; bat et phantom sans goal
        // sélectionneur (automates dédiés) ; cibles d'abeille (HurtBy 1,
        // Nearest joueur en colère 2, ResetUniversalAnger 3).
        assert_eq!(
            priorities(MobKind::Parrot),
            vec![
                (0, Goal::Panic),
                (0, Goal::Float),
                (1, Goal::LookAtPlayer),
                (2, Goal::SitWhenOrderedToGoal),
                (2, Goal::FollowOwner),
                (2, Goal::FlyingWander),
                (3, Goal::FollowMob),
            ]
        );
        assert!(priorities(MobKind::Bee).contains(&(8, Goal::FlyingWander)));
        assert_eq!(
            priorities(MobKind::Wither),
            vec![
                (5, Goal::FlyingWander),
                (6, Goal::LookAtPlayer),
                (7, Goal::RandomLookAround),
            ]
        );
        assert_eq!(
            priorities(MobKind::Vex),
            vec![
                (0, Goal::Float),
                (9, Goal::LookAtPlayer),
                (10, Goal::LookAtMob),
            ]
        );
        assert!(priorities(MobKind::Bat).is_empty());
        assert!(priorities(MobKind::Phantom).is_empty());
        let bee_targets = target_goals_for(MobKind::Bee);
        assert_eq!(
            bee_targets.iter().map(|s| s.priority).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        let camel = priorities(MobKind::Camel);
        assert!(camel.contains(&(0, Goal::Float)));
        assert!(camel.contains(&(1, Goal::Breed)));
        // Brains de combat portés hors GoalSelector (`tick_*` dédié) : les
        // tables restent le strict nécessaire moteur Vanilla.
        assert!(priorities(MobKind::Zoglin).is_empty());
        assert!(priorities(MobKind::PiglinBrute).is_empty());
        assert_eq!(priorities(MobKind::Hoglin), vec![(0, Goal::Breed)]);
    }

    /// `assign_fox_context` : premier item autorisé (sans pickup delay) dans
    /// l'AABB du renard gonflée de 8 blocs ; ignore les items en délai, hors
    /// portée et les autres espèces.
    #[test]
    fn assign_fox_context_choisit_le_premier_item_autorise() {
        let mut rng = 9u32;
        let mut fox = Mob::new(MobKind::Fox, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let cow = Mob::new(MobKind::Cow, Vector3::new(9.5, 300.0, 8.5), &mut rng);
        let mut delayed = crate::entity::ItemEntity::spawn_item(1, 0, 1, 9, 300, 9, &mut rng);
        delayed.pickup_delay = 10;
        let far = crate::entity::ItemEntity::spawn_item(2, 0, 1, 30, 300, 8, &mut rng);
        let mut near = crate::entity::ItemEntity::spawn_item(3, 0, 1, 12, 300, 8, &mut rng);
        near.pickup_delay = 0;
        let mut mobs = vec![fox, cow];
        assign_fox_context(&mut mobs, &[delayed.clone(), far, near.clone()]);
        assert_eq!(mobs[0].ai.fox_search_item, Some(near.position));
        assert_eq!(mobs[1].ai.fox_search_item, None, "seul le renard");
        // Plus aucun item dans la boîte (8 blocs) : None.
        let far2 = crate::entity::ItemEntity::spawn_item(4, 0, 1, 40, 300, 8, &mut rng);
        assign_fox_context(&mut mobs, &[delayed, far2]);
        assert_eq!(mobs[0].ai.fox_search_item, None);
    }

    /// `assign_dolphin_context` : `PlayWithItemsGoal` ne retient qu'un item
    /// vivant, sans délai de ramassage et dans l'eau (`ALLOWED_ITEMS`) dans
    /// l'AABB gonflée de 8 blocs ; le contexte bateau n'est posé que sur le
    /// dauphin.
    #[test]
    fn assign_dolphin_context_filtre_items_eau_et_bateau() {
        let mut rng = 21u32;
        let dolphin = Mob::new(MobKind::Dolphin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let cow = Mob::new(MobKind::Cow, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let mut delayed =
            crate::entity::ItemEntity::spawn_item(1, 0, 1, 9, 300, 9, &mut rng);
        delayed.pickup_delay = 10;
        delayed.touching_water = true;
        let mut dry = crate::entity::ItemEntity::spawn_item(2, 0, 1, 10, 300, 9, &mut rng);
        dry.pickup_delay = 0;
        dry.touching_water = false;
        let mut far = crate::entity::ItemEntity::spawn_item(3, 0, 1, 30, 300, 9, &mut rng);
        far.pickup_delay = 0;
        far.touching_water = true;
        let mut near = crate::entity::ItemEntity::spawn_item(4, 0, 1, 12, 300, 8, &mut rng);
        near.pickup_delay = 0;
        near.touching_water = true;

        let ctx = crate::entity::mob::DolphinBoatContext {
            boat_position: Vector3::new(10.0, 300.0, 8.0),
            player_position: Vector3::new(10.0, 300.0, 8.0),
            player_yaw: 0.0,
        };
        let mut mobs = vec![dolphin, cow];
        assign_dolphin_context(
            &mut mobs,
            &[delayed.clone(), dry, far, near.clone()],
            Some(ctx),
        );
        let st = mobs[0].dolphin.as_ref().unwrap();
        assert_eq!(st.play_item, Some(near.position));
        assert_eq!(st.boat_context, Some(ctx));
        let cow_st = mobs[1].dolphin.as_ref();
        assert!(cow_st.is_none(), "le bœuf n'a pas d'état dauphin");
        // Plus aucun item valide : `play_item` reste None mais le bateau suit.
        assign_dolphin_context(&mut mobs, &[delayed], None);
        let st = mobs[0].dolphin.as_ref().unwrap();
        assert_eq!(st.play_item, None);
        assert_eq!(st.boat_context, None);
    }

    /// `assign_parents` : le bébé suit l'adulte de même espèce le plus proche
    /// (pas les autres espèces, pas les bébés), et rien à moins de 3 blocs.
    #[test]
    fn assign_parents_choisit_l_adulte_le_plus_proche() {
        let mut rng = 7u32;
        let mut mobs = vec![
            Mob::new_baby(MobKind::Cow, Vector3::new(0.5, 300.0, 0.5), &mut rng),
            Mob::new(MobKind::Pig, Vector3::new(2.5, 300.0, 0.5), &mut rng), // autre espèce
            Mob::new(MobKind::Cow, Vector3::new(5.5, 300.0, 0.5), &mut rng), // adulte
            Mob::new(MobKind::Cow, Vector3::new(3.5, 300.0, 0.5), &mut rng), // adulte + proche
            Mob::new_baby(MobKind::Cow, Vector3::new(3.0, 300.0, 0.5), &mut rng), // bébé ignoré
        ];
        assign_parents(&mut mobs);
        assert_eq!(mobs[0].ai.parent_pos, Some(Vector3::new(3.5, 300.0, 0.5)));
        assert_eq!(mobs[1].ai.parent_pos, None, "espèce différente");
        assert_eq!(mobs[4].ai.parent_pos, None, "trop proche (< 3 blocs)");

        // Adulte : pas de parent ; bébé seul : aucun parent.
        assert_eq!(mobs[2].ai.parent_pos, None);
        assert_eq!(mobs[3].ai.parent_pos, None);
        let mut alone = vec![Mob::new_baby(
            MobKind::Cow,
            Vector3::new(0.5, 300.0, 0.5),
            &mut rng,
        )];
        assign_parents(&mut alone);
        assert_eq!(alone[0].ai.parent_pos, None);
    }

    /// `AbstractSchoolingFish` / `FollowFlockLeaderGoal` : un poisson sans
    /// banc fonde un banc avec ses congénères de même espèce dans la boîte
    /// gonflée de 8 (jamais une autre espèce), plafonné à `getMaxSchoolSize`
    /// (4 pour la morue, 5 pour le saumon), et un banc existant adopte un
    /// nouveau venu tant qu'il reste de la place.
    #[test]
    fn assign_fish_schools_forme_et_complete_les_bancs() {
        use crate::entity::ai::entity_view::snapshot_mob;
        let mut rng = 7u32;
        let mut cod_a = Mob::new(MobKind::Cod, Vector3::new(0.5, 300.0, 0.5), &mut rng);
        let mut cod_b = Mob::new(MobKind::Cod, Vector3::new(1.5, 300.0, 0.5), &mut rng);
        let mut cod_far = Mob::new(MobKind::Cod, Vector3::new(30.5, 300.0, 0.5), &mut rng);
        let mut salmon = Mob::new(MobKind::Salmon, Vector3::new(1.0, 300.0, 0.5), &mut rng);
        let mut puffer =
            Mob::new(MobKind::Pufferfish, Vector3::new(1.0, 300.0, 1.0), &mut rng);
        cod_a.ai.fish_next_start_tick = 0;
        cod_far.ai.fish_next_start_tick = 10;
        salmon.ai.fish_next_start_tick = 10;
        puffer.ai.fish_next_start_tick = 10;
        cod_b.ai.fish_next_start_tick = 50;
        let mut mobs = vec![cod_a, cod_b, cod_far, salmon, puffer];
        assign_fish_schools(&mut mobs);
        // cod_a fonde le banc : cod_b le rejoint (même espèce dans la boîte).
        assert_eq!(mobs[0].ai.fish_school_size, 2);
        assert_eq!(mobs[1].ai.fish_leader, Some(EntityId::mob(mobs[0].uid)));
        assert_eq!(mobs[0].ai.fish_leader, None);
        assert!(
            (100..=109).contains(&mobs[0].ai.fish_next_start_tick),
            "minuteur = reducedTickDelay(200 + rand(200)%20) : {}",
            mobs[0].ai.fish_next_start_tick
        );
        // Poisson hors de portée : son propre minuteur décrémente seulement.
        assert_eq!(mobs[2].ai.fish_leader, None);
        assert_eq!(mobs[2].ai.fish_next_start_tick, 9);
        assert_eq!(mobs[3].ai.fish_leader, None, "espèce différente");
        assert_eq!(mobs[3].ai.fish_next_start_tick, 9);
        assert_eq!(mobs[4].ai.fish_leader, None, "poisson-globe sans banc");
        assert_eq!(mobs[4].ai.fish_next_start_tick, 10);
        assert!(mobs[0].fish_can_be_followed());
        assert!(!mobs[1].fish_can_be_followed());

        let view = EntityView::new(
            mobs.iter()
                .enumerate()
                .map(|(i, m)| snapshot_mob(m, Some(i), None))
                .collect(),
            2,
        );
        assert!(mobs[1].fish_is_follower(&view));
        assert!(mobs[1].fish_in_range_of_leader(&view));
        assert!(!mobs[0].fish_is_follower(&view));

        // Un nouveau venu à portée est adopté par le banc existant
        // (`canBeFollowed` prioritaire sur soi-même) : 2 → 3.
        let mut cod_new = Mob::new(MobKind::Cod, Vector3::new(2.5, 300.0, 0.5), &mut rng);
        cod_new.ai.fish_next_start_tick = 0;
        mobs.push(cod_new);
        let new_uid = mobs[5].uid;
        assign_fish_schools(&mut mobs);
        assert_eq!(mobs[0].ai.fish_school_size, 3);
        assert_eq!(mobs[5].ai.fish_leader, Some(EntityId::mob(mobs[0].uid)));
        let _ = new_uid;

        // Lien vers un leader mort ou disparu : rompu.
        mobs[5].ai.fish_leader = Some(EntityId::mob(999_999));
        assign_fish_schools(&mut mobs);
        assert_eq!(mobs[5].ai.fish_leader, None);

        // Plafond du saumon (5) : un banc de 5 saumons (chef + 4) est plein.
        let mut s: Vec<_> = (0..5)
            .map(|i| {
                let mut m = Mob::new(
                    MobKind::Salmon,
                    Vector3::new(i as f32, 300.0, 0.0),
                    &mut rng,
                );
                m.ai.fish_next_start_tick = if i == 0 { 0 } else { 10 };
                m
            })
            .collect();
        assign_fish_schools(&mut s);
        assert_eq!(s[0].ai.fish_school_size, 5);
        assert!(!s[0].fish_can_be_followed(), "banc plein à 5");
        assert!(s[1..].iter().all(|m| m.ai.fish_leader == Some(EntityId::mob(s[0].uid))));
    }

    /// `PatrollingMonster.LongDistancePatrolGoal` : priorité 4 héritée par
    /// tous les raiders (pillager, vindicator, evoker, illusioner, witch,
    /// ravager), drapeau MOVE seul, pas de `requiresUpdateEveryTick`.
    #[test]
    fn patrouille_longue_distance_priorite_et_drapeaux() {
        for kind in [
            MobKind::Pillager,
            MobKind::Vindicator,
            MobKind::Evoker,
            MobKind::Illusioner,
            MobKind::Witch,
            MobKind::Ravager,
        ] {
            let ps = priorities(kind);
            let idx = ps
                .iter()
                .position(|&(p, g)| p == 4 && g == Goal::LongDistancePatrol)
                .unwrap_or_else(|| panic!("{kind:?} sans LongDistancePatrol 4 : {ps:?}"));
            // `PatrollingMonster.registerGoals` (super) ajoute le but avant
            // `Raider.RaiderMoveThroughVillageGoal` de même priorité 4.
            let v_idx = ps
                .iter()
                .position(|&(p, g)| p == 4 && g == Goal::RaiderMoveThroughVillage)
                .expect("RaiderMoveThroughVillage 4");
            assert!(idx < v_idx, "{kind:?} : LongDistancePatrol avant RaiderMove");
        }
        assert_eq!(Goal::LongDistancePatrol.flags(), GoalFlags::MOVE);
        assert!(!Goal::LongDistancePatrol.requires_update_every_tick());
        assert!(Goal::LongDistancePatrol.is_interruptable());
    }
}
