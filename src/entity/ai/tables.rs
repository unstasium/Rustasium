// entity/ai/tables.rs — `goals_for(kind)` : buts portables de `registerGoals()`
// (Minecraft Java 1.20.1, `mcp_reborn/src/main/java/net/minecraft`).
//
// Chaque arm cite la classe Java et la ligne de `registerGoals()` ; les buts
// Vanilla **non portables** sont listés en commentaire avec leur priorité et
// la raison (cf. doc de `entity::ai` : projectiles, Brain, vol, systèmes de
// village/raid/dressage, sélecteurs de cible inter-entités). Les priorités
// sont celles de `GoalSelector.addGoal`. **L'ordre de chaque table est
// l'ordre d'insertion** dans le `GoalSelector` (`Vec<WrappedGoal>` en ordre
// d'insertion, significatif pour les ex æquo de priorité : Parrot Panic 0
// avant Float 0, PolarBear Melee 1 avant Panic 1, Drowned RangedAttack 2
// avant MeleeAttack 2…) ; pour les autres entrées l'ordre suit aussi
// `registerGoals()`. Les drapeaux (`Goal.Flag`), `isInterruptable` et
// `requiresUpdateEveryTick` de chaque but sont dans `impl GoalMeta for Goal`
// (`ai/mod.rs`).
//
// Brain : `registerGoals()` est vide pour les mobs à Brain (`Camel.java:122`,
// `AllayAi`, `WardenAi`…) ; leur table ne garde que le strict nécessaire
// moteur — `Float` (port de `Swim.java:8-12`) et/ou `Breed` (port de
// `AnimalMakeLove.java:12`) — avec des priorités moteur documentées. Les
// Brains V3 Allay, Axolotl, Camel, Frog, Goat et Sniffer sont portés hors
// `GoalSelector` par des ticks dédiés (`Mob::tick_*`) + contextes
// (`ai::assign_brain_contexts`, `ai::assign_allay_context`) ; les commentaires
// de leurs constantes ci-dessous détaillent portage et écarts restants.

use super::targeting::{
    tg, HurtBySpec, NearestExtra, NearestSpec, ResetAngerSpec, TargetClass, TargetGoalKind,
    TargetGoalSpec, TargetPredicate,
};
use super::{g, Goal, GoalSpec};
use crate::entity::registry::MobKind;

// ── Listes partagées (priorités Vanilla) ─────────────────────────────────────

/// Cow.java:39-52 — aussi Mooshroom (MushroomCow extends Cow) et Chicken
/// (Chicken.java:54-68 : mêmes priorités 0-7).
const GRAZER: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(4, Goal::FollowParent),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(7, Goal::RandomLookAround),
];

/// Pig.java:60-74 (pas de but en priorité 2).
const PIG: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::Panic),
    g(3, Goal::Breed),
    g(4, Goal::Tempt),
    g(5, Goal::FollowParent),
    g(6, Goal::Wander),
    g(7, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// Sheep.java:109-123 (EatBlockGoal priorité 5).
const SHEEP: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(4, Goal::FollowParent),
    g(5, Goal::EatBlock),
    g(6, Goal::Wander),
    g(7, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// AbstractHorse.java:146-166 + addBehaviourGoals (l. 161-164) : Horse,
/// Donkey, Mule. `RandomStandGoal` 9 (cabrage, `canPerformRearing()` vrai
/// pour ces espèces et les chevaux morts) est porté par `Goal::RandomStand`.
/// `RunAroundLikeCrazyGoal` 1 (monture sauvage) est porté côté app
/// (`app::mobs::tick_vehicles` : tirage 1/50, domptage/éjection/makeMad) ;
/// son déplacement de panique n'est pas simulé (écart documenté).
const HORSE: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(4, Goal::FollowParent),
    g(6, Goal::Wander),
    g(7, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
    g(9, Goal::RandomStand),
];

/// SkeletonHorse.java:39-40 / ZombieHorse.java:57-58 : `addBehaviourGoals`
/// vide → pas de Float ni Tempt (chevaux morts, cf. AbstractHorse.java:146) ;
/// `registerGoals` d'`AbstractHorse` s'applique (dont `RandomStandGoal` 9).
const DEAD_HORSE: &[GoalSpec] = &[
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(4, Goal::FollowParent),
    g(6, Goal::Wander),
    g(7, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
    g(9, Goal::RandomStand),
];

/// Llama.java:117-136. Non portable : RunAroundLikeCrazyGoal 1 (ruade
/// appliquée hors sélecteur par `app::mobs::tick_vehicles` ; déplacement de
/// panique non simulé). `LlamaFollowCaravanGoal` 2 est porté par
/// `Goal::LlamaFollowCaravan` (vitesse 2.1). `RangedAttackGoal(1.25, 40, 20.0F)` priorité 3
/// porte le crachat (`Goal::RangedAttack` → `Mob::ranged_goal_tick` →
/// `Projectile::llama_spit_from_mob_at`, `didSpit` remis par
/// `LlamaHurtByTargetGoal` porté par `HurtByTargetGoal`). Les sélecteurs de
/// cible (`LlamaHurtByTargetGoal` 1, `LlamaAttackWolfGoal` 2, loup non
/// apprivoisé) sont dans `T_LLAMA`.
const LLAMA: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(2, Goal::LlamaFollowCaravan),
    g(3, Goal::RangedAttack),
    g(3, Goal::Panic),
    g(4, Goal::Breed),
    g(5, Goal::Tempt),
    g(6, Goal::FollowParent),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(9, Goal::RandomLookAround),
];

/// TraderLlama.java:51-55 : super (Llama) + PanicGoal(2.0) priorité 1 — les
/// deux PanicGoal Vanilla (1 et 3) fusionnent en un seul but moteur ;
/// `RangedAttackGoal` 3 hérité de Llama est conservé. Sélecteurs de cible :
/// `T_TRADER_LLAMA` = `T_LLAMA` + `TraderLlamaDefendWanderingTraderGoal`
/// (priorité 1, ajouté après `LlamaHurtByTargetGoal`).
const TRADER_LLAMA: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::Panic),
    g(2, Goal::LlamaFollowCaravan),
    g(3, Goal::RangedAttack),
    g(4, Goal::Breed),
    g(5, Goal::Tempt),
    g(6, Goal::FollowParent),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(9, Goal::RandomLookAround),
];

/// Cat.java:100-119 : tous les buts de `registerGoals()` + le
/// `CatAvoidEntityGoal` 4 ajouté par `reassessTameGoals` quand le chat n'est
/// pas apprivoisé (ordre d'insertion : Tempt 4 puis Avoid 4, évités si
/// apprivoisé). `CatRelaxOnOwnerGoal` 3, `CatLieOnBedGoal` 5,
/// `CatSitOnBlockGoal` 7 et `OcelotAttackGoal` 9 sont portés ; sélecteurs de
/// cible : `T_CAT` (lapins/tortues).
const CAT: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(1, Goal::Panic),
    g(2, Goal::SitWhenOrderedToGoal),
    g(3, Goal::CatRelaxOnOwner),
    g(4, Goal::Tempt),
    g(4, Goal::Avoid),
    g(5, Goal::CatLieOnBed),
    g(6, Goal::FollowOwner),
    g(7, Goal::CatSitOnBlock),
    g(8, Goal::Leap),
    g(9, Goal::OcelotAttack),
    g(10, Goal::Breed),
    g(11, Goal::Wander),
    g(12, Goal::LookAtPlayer),
];

/// Ocelot.java:92-105 : `AvoidEntityGoal<Player>` 4 (évité si confiant),
/// `OcelotAttackGoal` 8 (poules/tortues via `T_OCELOT`), tous portés.
const OCELOT: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(3, Goal::Tempt),
    g(4, Goal::Avoid),
    g(7, Goal::Leap),
    g(8, Goal::OcelotAttack),
    g(9, Goal::Breed),
    g(10, Goal::Wander),
    g(11, Goal::LookAtPlayer),
];

/// Rabbit.java:93-105. `ClimbOnTopOfPowderSnowGoal` 1 est porté et
/// `RaidGardenGoal` 5 est porté par `Goal::RaidGarden` (MoveToBlockGoal
/// 0.7/16, cultures `carrots` mûres).
/// Non portables : RabbitAvoidEntityGoal<Wolf/Monster> 4 (inter-entités).
const RABBIT: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(1, Goal::ClimbOnTopOfPowderSnow),
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(4, Goal::Avoid),
    g(5, Goal::RaidGarden),
    g(6, Goal::Wander),
    g(11, Goal::LookAtPlayer),
];

/// Lapin tueur (`Rabbit.setVariant(EVIL)`, Rabbit.java:345-347) : les buts de
/// `registerGoals()` plus `EvilRabbitAttackGoal` 4 (`MeleeAttackGoal` vitesse
/// 1.4, portée `4.0 + largeur cible`), ajouté après les buts existants
/// (même priorité 4 que `Avoid`, inséré après lui).
const RABBIT_KILLER: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(1, Goal::ClimbOnTopOfPowderSnow),
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(4, Goal::Avoid),
    g(5, Goal::RaidGarden),
    g(6, Goal::Wander),
    g(11, Goal::LookAtPlayer),
    g(4, Goal::MeleeAttack),
];

/// Turtle.java:179-194. `TurtleLayEggGoal` 1, `TurtleGoToWaterGoal` 3,
/// `TurtleGoHomeGoal` 4 et `TurtleTravelGoal` 7 portés (état `TurtleState`).
const TURTLE: &[GoalSpec] = &[
    g(0, Goal::Panic),
    g(1, Goal::Breed),
    g(1, Goal::TurtleLayEgg),
    g(2, Goal::Tempt),
    g(3, Goal::TurtleGoToWater),
    g(4, Goal::TurtleGoHome),
    g(7, Goal::TurtleTravel),
    g(8, Goal::LookAtPlayer),
    g(9, Goal::Wander),
];

/// Strider.java:149-164. `StriderGoToLavaGoal` 4 (MoveToBlock 1.0/8/2,
/// `StriderPathNavigation` accepte la lave) est porté ; `LookAtPlayerGoal
/// <Strider>` 9 est porté par `Goal::LookAtMob` (filtre `Strider.class`,
/// portée 8, probabilité 0.02).
const STRIDER: &[GoalSpec] = &[
    g(1, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(4, Goal::StriderGoToLava),
    g(5, Goal::FollowParent),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
    g(9, Goal::LookAtMob),
];

/// Wolf.java:99-120. `SitWhenOrderedToGoal` 2, `FollowOwnerGoal` 6
/// (1.0/10/2) et `BegGoal` 9 (8 blocs, `FOOD_WOLF` ou os si apprivoisé)
/// sont portés ; `Avoid` 3 porte `AvoidEntityGoal<Llama>` (lama à ≤ 24,
/// loup non apprivoisé), `MeleeAttack` n'agit qu'en colère (gate moteur) ;
/// les sélecteurs de cible sont dans `T_WOLF`.
const WOLF: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(1, Goal::Panic),
    g(2, Goal::SitWhenOrderedToGoal),
    g(3, Goal::Avoid),
    g(4, Goal::Leap),
    g(5, Goal::MeleeAttack),
    g(6, Goal::FollowOwner),
    g(7, Goal::Breed),
    g(8, Goal::Wander),
    g(9, Goal::Beg),
    g(10, Goal::LookAtPlayer),
    g(10, Goal::RandomLookAround),
];

/// PolarBear.java:77-90. Non portables : sélecteurs de cible (renards,
/// joueur en colère) — `MeleeAttack` n'agit qu'en colère (gate moteur).
/// Ordre d'insertion Java conservé pour le partage de priorité 1 :
/// `PolarBearMeleeAttackGoal` (l. 80) avant `PolarBearPanicGoal` (l. 81).
const POLAR_BEAR: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::MeleeAttack),
    g(1, Goal::Panic),
    g(4, Goal::FollowParent),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(7, Goal::RandomLookAround),
];

/// Panda.java:257-275. Tous les buts sont portés : `PandaSitGoal` 7,
/// `PandaLieOnBackGoal` 8, `PandaSneezeGoal` 8, `PandaRollGoal` 12 (variante
/// `PandaLookAtPlayerGoal` via `LookAtPlayer`), `PandaAvoidGoal` joueur +
/// monstre 6 (`Avoid`), `PandaAttackGoal` via `MeleeAttack` (garde
/// `canPerformAction`), `PandaPanicGoal` (`Panic` sur feu/gel) et
/// `PandaBreedGoal` (bambou + compteur `unhappy` dans `Breed`). Les gènes,
/// attributs (faible 10 PV, paresseux 0,07) et la texture par variante sont
/// portés dans `entity::mob`.
const PANDA: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(2, Goal::Panic),
    g(2, Goal::Breed),
    g(3, Goal::MeleeAttack),
    g(4, Goal::Tempt),
    g(6, Goal::Avoid),
    g(7, Goal::PandaSit),
    g(8, Goal::PandaLieOnBack),
    g(8, Goal::PandaSneeze),
    g(9, Goal::LookAtPlayer),
    g(10, Goal::RandomLookAround),
    g(12, Goal::PandaRoll),
    g(13, Goal::FollowParent),
    g(14, Goal::Wander),
];

/// Fox.java:148-183 : table portée (priorités Vanilla, ordre d'insertion).
/// `ClimbOnTopOfPowderSnowGoal` 0 (escalade de la poudreuse) est porté.
/// `FoxStrollThroughVillageGoal` 9 (`StrollThroughVillageGoal`) est porté
/// par `Goal::StrollThroughVillage` (intervalle 200 réduit, nuit, village,
/// `LandRandomPos(15, 7)` scoré par `-sectionsToVillage`, `canFoxMove`).
/// `FoxSearchForItemsGoal` 11 est porté par `Goal::FoxSearchForItems`
/// (position du premier item autorisé à ≤ 8 blocs fournie par
/// `ai::assign_fox_context` avant les ticks). Le ramassage au contact reste
/// `app::mobs::fox_pickup_items`. Les sélecteurs de cible sont dans
/// [`super::target_goals_for_fox`].
const FOX: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(0, Goal::ClimbOnTopOfPowderSnow),
    g(1, Goal::FoxFaceplant),
    g(2, Goal::Panic),
    g(3, Goal::Breed),
    g(4, Goal::Avoid),
    g(5, Goal::FoxStalkPrey),
    g(6, Goal::FoxPounce),
    g(6, Goal::FoxSeekShelter),
    g(7, Goal::MeleeAttack),
    g(7, Goal::FoxSleep),
    g(8, Goal::FollowParent),
    g(9, Goal::StrollThroughVillage),
    g(10, Goal::FoxEatBerries),
    g(10, Goal::Leap),
    g(11, Goal::Wander),
    g(11, Goal::FoxSearchForItems),
    g(12, Goal::LookAtPlayer),
    g(13, Goal::FoxPerchAndSearch),
];

/// Bee.java:160-177. `BeeAttackGoal` 0 (colère), `BeeEnterHiveGoal` 1,
/// `BeePollinateGoal` 4, `BeeLocateHiveGoal` 5 / `BeeGoToHiveGoal` 5 /
/// `BeeGoToKnownFlowerGoal` 6, `BeeGrowCropGoal` 7 et `BeeWanderGoal` 8 (vol
/// via `FlyingMoveControl(20, true)`) sont portés par l'automate dédié
/// `Mob::tick_bee` (hors sélecteur) ; la table garde les buts génériques
/// (`Breed` 2, `Tempt` 3, `FollowParent` 5, `Float` 9) et `FlyingWander` 8
/// comme miroir de `BeeWanderGoal`.
const BEE: &[GoalSpec] = &[
    g(2, Goal::Breed),
    g(3, Goal::Tempt),
    g(5, Goal::FollowParent),
    g(8, Goal::FlyingWander),
    g(9, Goal::Float),
];

/// Parrot.java:150-165. `ParrotWanderGoal` 2 (dérive de
/// `WaterAvoidingRandomFlyingGoal`, `getTreePos()` prioritaire,
/// `FlyingMoveControl(10, false)`) est porté par `FlyingWander` ;
/// `SitWhenOrderedToGoal` 2 et `FollowOwnerGoal` 2 (volant, 1.0/5/1) sont
/// portés ; `FollowMobGoal` 3 (1.0/3/7, inter-entités) est porté par
/// `Goal::FollowMob` ; `LandOnOwnersShoulderGoal` 3 reste porté hors
/// sélecteur par `entity::shoulder`/`app` (même règle de grâce).
/// Ordre d'insertion Java conservé pour la priorité 0 :
/// `PanicGoal` (l. 151) avant `FloatGoal` (l. 152) ; pour la priorité 2 :
/// Sit, FollowOwner puis ParrotWander.
const PARROT: &[GoalSpec] = &[
    g(0, Goal::Panic),
    g(0, Goal::Float),
    g(1, Goal::LookAtPlayer),
    g(2, Goal::SitWhenOrderedToGoal),
    g(2, Goal::FollowOwner),
    g(2, Goal::FlyingWander),
    g(3, Goal::FollowMob),
];

/// IronGolem.java:67-83. `MoveTowardsTargetGoal` 2 et `MoveBackToVillageGoal` 2
/// sont portés par `Goal::MoveTowardsTarget` et `Goal::MoveBackToVillage` ;
/// `GolemRandomStrollInVillageGoal` 4 est porté par `Goal::GolemRandomStroll` ;
/// `OfferFlower` 5 est porté par `Mob::tick_offer_flower` (appelée par l'app
/// avant les ticks, avec les positions des villageois). Sélecteurs de cible
/// (`DefendVillageTargetGoal`, `HurtByTargetGoal`,
/// `NearestAttackableTargetGoal`) — le ciblage monstre du golem est rempli par
/// `ai::assign_iron_golem_targets` et `MeleeAttack` n'agit sur le joueur qu'en
/// colère (`IronGolem.canAttackType`).
const IRON_GOLEM: &[GoalSpec] = &[
    g(1, Goal::MeleeAttack),
    g(2, Goal::MoveTowardsTarget),
    g(2, Goal::MoveBackToVillage),
    g(4, Goal::GolemRandomStroll),
    g(7, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// SnowGolem.java:52-60. `RangedAttackGoal(1.25D, 20, 10.0F)` priorité 1 est
/// porté par `Goal::RangedAttack` + `Mob::ranged_goal_tick` (boules de neige
/// `Projectile::snowball_from_mob`) ; le sélecteur de cible
/// `NearestAttackableTargetGoal<Mob>` (Enemy, intervalle 10, mustSee, portée
/// 16) est porté par `ai::assign_snow_golem_targets` (cible monstre, pas le
/// joueur — modèle mono-joueur). `Wander` 2 porte
/// `WaterAvoidingRandomStrollGoal`, `LookAtPlayer` 3 et `RandomLookAround` 4.
/// `SnowGolem.aiStep` (fonte en biome `#snow_golem_melts`, pose de neige
/// `mobGriefing`) et pitch du son de tir `0.4 / (rand×0.4+0.8)` sont portés
/// par `Mob::tick_ctx` (`snow_golem_ai_step`) et `ranged_goal_tick`.
const SNOW_GOLEM: &[GoalSpec] = &[
    g(1, Goal::RangedAttack),
    g(2, Goal::Wander),
    g(3, Goal::LookAtPlayer),
    g(4, Goal::RandomLookAround),
];

/// Witch.java:57-... `RangedAttackGoal` 2 (potions) est porté par
/// `Mob::tick_witch` ; la boisson (`aiStep`) s'applique aussi hors sélecteur.
/// `NearestHealableRaiderTargetGoal` 2 et
/// `NearestAttackableWitchTargetGoal<Player>` 3 sont portés par le
/// `targetSelector` (`T_WITCH`) ; la sorcière lance soin/régénération à un
/// raider blessé de son raid puis efface sa cible (`Witch.performRangedAttack`
/// branche `target instanceof Raider`).
const WITCH: &[GoalSpec] = &[
    g(1, Goal::ObtainRaidLeaderBanner),
    g(1, Goal::Float),
    g(2, Goal::Wander),
    g(3, Goal::PathfindToRaid),
    g(3, Goal::LookAtPlayer),
    g(3, Goal::RandomLookAround),
    g(4, Goal::LongDistancePatrol),
    g(4, Goal::RaiderMoveThroughVillage),
    g(5, Goal::RaiderCelebration),
];

/// Ravager.java:65-... `MeleeAttack` 4 porte l'attaque 12 / recul 1.5 ;
/// l'étourdissement et le rugissement (`aiStep`/`roar`) sont avancés par
/// `Mob::tick_ravager`. Le passager (`getControllingPassenger`) est porté par
/// `AiState::ravager_rider`/`Mob::ravager_ai_enabled` (`updateControlFlags`) ;
/// le pilier tire à l'arbalète via `Mob::tick_rider`. `HoldGroundAttackGoal`
/// n'est pas enregistré par le Ravager en 1.20.1 (seuls Pillager et
/// Vindicator l'ajoutent). Les buts de base `Raider` `ObtainRaidLeaderBanner`
/// 1 et `RaiderCelebration` 5 sont portés (ordre d'insertion : Raider avant
/// Ravager pour la priorité 5).
/// `LookAtPlayerGoal<Mob>` 10 est porté par `Goal::LookAtMob`.
const RAVAGER: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::ObtainRaidLeaderBanner),
    g(3, Goal::PathfindToRaid),
    g(4, Goal::LongDistancePatrol),
    g(4, Goal::RaiderMoveThroughVillage),
    g(4, Goal::MeleeAttack),
    g(5, Goal::RaiderCelebration),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(10, Goal::LookAtMob),
];

/// Vindicator.java:61-... `VindicatorBreakDoorGoal` 1 et `RaiderOpenDoorGoal`
/// 2 portés par la casse/ouverture de porte de `MeleeAttack` (hard) ;
/// `HoldGroundAttackGoal` 3 (base `Raider`, avant `MeleeAttack` 4) ;
/// `PathfindToRaid` 3 et `RaiderMoveThroughVillage` 4 (base `Raider`) ;
/// `VindicatorJohnnyAttackGoal` 4 est dans le `targetSelector`.
/// `LookAtPlayerGoal<Mob>` 10 est porté par `Goal::LookAtMob`. Les buts de
/// base `Raider` `ObtainRaidLeaderBanner` 1 et `RaiderCelebration` 5 sont
/// portés (ajoutés par `Raider.registerGoals` avant les buts du Vindicator).
const VINDICATOR: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::ObtainRaidLeaderBanner),
    g(3, Goal::PathfindToRaid),
    g(3, Goal::HoldGroundAttack),
    g(4, Goal::LongDistancePatrol),
    g(4, Goal::RaiderMoveThroughVillage),
    g(4, Goal::MeleeAttack),
    g(5, Goal::RaiderCelebration),
    g(8, Goal::Wander),
    g(9, Goal::LookAtPlayer),
    g(10, Goal::LookAtMob),
];

/// Pillager.java:65-... `HoldGroundAttackGoal` 2 (`Raider.HoldGroundAttack`,
/// cri 8 blocs, rayon hostile 10), `RangedCrossbowAttackGoal` 3 porté par
/// `Mob::crossbow_attack_tick` (armement 25, pause 20..39, tir 1.6) ;
/// `PathfindToRaid` 3 et `RaiderMoveThroughVillage` 4 (base `Raider`).
/// `LookAtPlayerGoal<Mob>` 10 (portée 15, probabilité 0.02) est porté par
/// `Goal::LookAtMob`. Les buts de base `PatrollingMonster`/`Raider`
/// `LongDistancePatrol` 4, `ObtainRaidLeaderBanner` 1 et `RaiderCelebration`
/// 5 sont portés.
const PILLAGER: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::ObtainRaidLeaderBanner),
    g(2, Goal::HoldGroundAttack),
    g(3, Goal::PathfindToRaid),
    g(4, Goal::LongDistancePatrol),
    g(4, Goal::RaiderMoveThroughVillage),
    g(5, Goal::RaiderCelebration),
    g(8, Goal::Wander),
    g(9, Goal::LookAtPlayer),
    g(10, Goal::LookAtMob),
];

/// Evoker.java:50-66. Les sorts (`EvokerAttackSpellGoal` 5,
/// `EvokerSummonSpellGoal` 4, `EvokerWololoSpellGoal` 6 et
/// `EvokerCastingSpellGoal` 1) sont portés par l'automate dédié
/// `Mob::tick_evoker` (durées et cooldowns Vanilla) ; `Avoid` 2, `Wander` 8 et
/// `LookAtPlayer` 9 restent dans le sélecteur générique ; `LookAtMob` 10
/// porte `LookAtPlayerGoal<Mob>`. Buts de base `Raider`
/// (`ObtainRaidLeaderBanner` 1, `RaiderCelebration` 5) portés.
const EVOKER: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::ObtainRaidLeaderBanner),
    g(2, Goal::Avoid),
    g(3, Goal::PathfindToRaid),
    g(4, Goal::LongDistancePatrol),
    g(4, Goal::RaiderMoveThroughVillage),
    g(5, Goal::RaiderCelebration),
    g(8, Goal::Wander),
    g(9, Goal::LookAtPlayer),
    g(10, Goal::LookAtMob),
];

/// Illusioner.java:61-78. Les sorts (`SpellcasterCastingSpellGoal` 1,
/// `IllusionerMirrorSpellGoal` 4, `IllusionerBlindnessSpellGoal` 5) et
/// `RangedBowAttackGoal` 6 (arc) sont portés par l'automate dédié
/// `Mob::tick_illusioner`/`Mob::ranged_attack_tick` ; `Float` 0, `Wander` 8 et
/// `LookAtPlayer` 9 et `LookAtMob` 10 (`LookAtPlayerGoal<Mob>`) restent dans
/// le sélecteur générique ; `PathfindToRaid` 3,
/// `RaiderMoveThroughVillage` 4, `ObtainRaidLeaderBanner` 1 et
/// `RaiderCelebration` 5 (base `Raider`).
const ILLUSIONER: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::ObtainRaidLeaderBanner),
    g(3, Goal::PathfindToRaid),
    g(4, Goal::LongDistancePatrol),
    g(4, Goal::RaiderMoveThroughVillage),
    g(5, Goal::RaiderCelebration),
    g(8, Goal::Wander),
    g(9, Goal::LookAtPlayer),
    g(10, Goal::LookAtMob),
];

/// Shulker.java:91-99. `ShulkerAttackGoal` 4 (pic 100, projectile de shulker,
/// `attackTime = 20 + rand(10)×10`, abandon à `d² ≥ 400`) est porté par
/// `Goal::ShulkerAttack` → `Mob::tick_shulker` ; `ShulkerPeekGoal` 7 (pic 30,
/// `20×(1+rand(3))` ticks) par `Goal::ShulkerPeek`. Sélecteurs de cible :
/// `T_SHULKER` (`HurtByTargetGoal` 1, `ShulkerNearestAttackGoal` 2 ;
/// `ShulkerDefenseAttackGoal` 3 exige une équipe, jamais ciblé).
const SHULKER: &[GoalSpec] = &[
    g(1, Goal::LookAtPlayer),
    g(4, Goal::ShulkerAttack),
    g(7, Goal::ShulkerPeek),
    g(8, Goal::RandomLookAround),
];

/// Ghast.java:45-52. `RandomFloatAroundGoal` 5 (`GhastMoveControl` +
/// `FlyingMob.travel`, hors sélecteur dans `Mob::tick_ghast`) et
/// `GhastShootFireballGoal` 7 (boule de feu, `Mob::tick_ghast`) sont portés
/// par l'automate dédié ; `LookAtPlayer` 7 est la représentation moteur de
/// `GhastLookGoal` (regard LOOK, lacet vers la cible ou la vitesse, appliqué
/// par `tick_ghast`/`update_head`).
const GHAST: &[GoalSpec] = &[g(7, Goal::LookAtPlayer)];

/// Blaze.java:42-53. `BlazeAttackGoal` 4 (boules de feu, `Mob::tick_blaze`)
/// est porté hors sélecteur ; `MoveTowardsRestrictionGoal` 5 est porté
/// (`Goal::MoveTowardsRestriction`, vitesse 1.0 — sans restriction posée,
/// inerte comme Vanilla).
const BLAZE: &[GoalSpec] = &[
    g(5, Goal::MoveTowardsRestriction),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// Guardian.java:74-86 (aussi ElderGuardian). `GuardianAttackGoal` 4 (pour
/// suivre la cible, faisceau 80/60 ticks, `indirectMagic` + `mobAttack`) est
/// porté par `Goal::GuardianAttack` → `Mob::tick_guardian` ;
/// `MoveTowardsRestrictionGoal` 5 (vitesse 1.0 ; l'ElderGuardian pose sa
/// restriction 16 blocs dans `customServerAiStep`) et
/// `LookAtPlayerGoal<Guardian>` 8 (portée 12, probabilité 0.01, filtre
/// `Guardian.class` via `Goal::LookAtMob`) sont portés ; sélecteur de cible
/// `T_GUARDIAN` (`GuardianAttackSelector` Player|Squid|Axolotl à `d² > 9`).
/// La navigation aquatique 3D (`WaterBoundPathNavigation` /
/// `SwimNodeEvaluator`) est portée par `pathfinding::find_swim_path`.
const GUARDIAN: &[GoalSpec] = &[
    g(4, Goal::GuardianAttack),
    g(5, Goal::MoveTowardsRestriction),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::LookAtMob),
    g(9, Goal::RandomLookAround),
];

/// WitherBoss.java:92-104. `WaterAvoidingRandomFlyingGoal` 5 (vol,
/// `FlyingMoveControl(10, false)` + `FlyingPathNavigation`) est porté par
/// `FlyingWander` ; non portables dans `Mob::tick` : WitherDoNothingGoal 0
/// (invulnérabilité de naissance, gérée par `entity::boss`), RangedAttackGoal
/// 2 (crânes, `app::mobs`/`entity::boss`).
const WITHER: &[GoalSpec] = &[
    g(5, Goal::FlyingWander),
    g(6, Goal::LookAtPlayer),
    g(7, Goal::RandomLookAround),
];

/// Vex.java:89-... `VexChargeAttackGoal` 4 et `VexRandomMoveGoal` 8 (vol sans
/// collision `noPhysics`, `setNoGravity(true)`, `VexMoveControl`, durée de vie
/// limitée) sont portés par l'automate dédié `Mob::tick_vex` (hors sélecteur) ;
/// `Float` 0 et `LookAtPlayer` 9 restent en table ; le ciblage
/// `VexCopyOwnerTargetGoal` 2 est dans `T_VEX` (`Vex::owner` = uid de
/// l'Évocateur). `LookAtPlayerGoal<Mob>` 10 est porté par `Goal::LookAtMob`.
const VEX: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(9, Goal::LookAtPlayer),
    g(10, Goal::LookAtMob),
];

/// WanderingTrader.java:57-80 `registerGoals()` complet : `FloatGoal` 0,
/// deux `UseItemGoal` 0 (potion d'invisibilité la nuit / seau de lait le
/// jour), `TradeWithPlayerGoal` 1, `AvoidEntityGoal` (zombie 8, évocateur/
/// illusioner 12, vindicateur/vex 8, pillager 15, zoglin 10 — vitesses
/// 0.5/0.5, via `behaviors::avoid_specs`), `PanicGoal` 1 (0.5),
/// `LookAtTradingPlayerGoal` 1, `WanderToPositionGoal` 2 (2.0, 0.35),
/// `MoveTowardsRestrictionGoal` 4 (0.35), `WaterAvoidingRandomStrollGoal` 8
/// (0.35), `InteractGoal` 9 (joueur, 3.0, 1.0) et `LookAtPlayerGoal<Mob>` 10.
/// `DespawnDelay` (48000 au spawn naturel) et le spawner
/// (`world::wandering_trader`, `WanderingTraderSpawner`) sont portés.
/// `Avoid` 1 porte les `AvoidEntityGoal` (l. 66-72, via
/// `behaviors::avoid_specs`).
const WANDERING_TRADER: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(0, Goal::UseInvisibility),
    g(0, Goal::UseMilk),
    g(1, Goal::TradeWithPlayer),
    g(1, Goal::Avoid),
    g(1, Goal::Panic),
    g(1, Goal::LookAtTradingPlayer),
    g(2, Goal::WanderToPosition),
    g(4, Goal::MoveTowardsRestriction),
    g(8, Goal::Wander),
    g(9, Goal::Interact),
    g(10, Goal::LookAtMob),
];

/// Squid.java:51-54 (aussi GlowSquid, extends Squid) : `SquidRandomMovement`
/// 0 et `SquidFleeGoal` 1. Le tick dédié (`Mob::tick_squid_dedicated`) porte
/// les deux buts et le jet exact (vecteur `3/20` atténué, bulle tous les 10
/// ticks, portée d² < 100 après blessure dans l'eau) ; la table garde les
/// entrées `Swim`/`Avoid` pour les tests de priorités Vanilla.
const SQUID: &[GoalSpec] = &[g(0, Goal::Swim), g(1, Goal::Avoid)];

/// Dolphin.java:146-163. Les objectifs prioritaires 0/1/2/5
/// (`BreathAirGoal`, `TryFindWaterGoal`, `DolphinSwimToTreasureGoal`,
/// `DolphinSwimWithPlayerGoal`, `DolphinJumpGoal`) sont portés par le tick
/// dédié du dauphin (`Mob::dolphin_pre_tick`/`dolphin_post_tick`, hors
/// sélecteur comme les autres machines d'espèce) ; `MeleeAttackGoal` 6 est
/// dans la table. `PlayWithItemsGoal` 8 et `FollowBoatGoal` 8 sont portés par
/// le tick dédié du dauphin avec contexte app (`assign_dolphin_context` :
/// items `ItemEntity` et bateau du joueur local), `AvoidEntityGoal<Guardian>`
/// 9 n'est pas porté (pas de spécification d'évitement aquatique).
/// `HurtByTargetGoal(this, Guardian.class)` reste dans `T_DOLPHIN`.
const DOLPHIN: &[GoalSpec] = &[
    g(4, Goal::Swim),
    g(4, Goal::RandomLookAround),
    g(5, Goal::LookAtPlayer),
    g(6, Goal::MeleeAttack),
];

/// AbstractFish.java:85-90 (Cod, Salmon, TropicalFish, Tadpole).
/// `Tadpole` (AbstractFish direct) n'a pas `FollowFlockLeaderGoal`.
const FISH: &[GoalSpec] = &[g(0, Goal::Panic), g(2, Goal::Avoid), g(4, Goal::Swim)];

/// AbstractSchoolingFish.java:24 : Cod, Salmon, TropicalFish ajoutent
/// `FollowFlockLeaderGoal` en priorité 5 (`canRandomSwim = !isFollower`).
const SCHOOLING_FISH: &[GoalSpec] = &[
    g(0, Goal::Panic),
    g(2, Goal::Avoid),
    g(4, Goal::Swim),
    g(5, Goal::FollowFlockLeader),
];

/// Pufferfish.java:85-88 : buts d'`AbstractFish` + `PufferfishPuffGoal`
/// priorité 1 (`registerGoals` : super puis addGoal(1)).
const PUFFERFISH: &[GoalSpec] = &[
    g(0, Goal::Panic),
    g(1, Goal::Pufferfish),
    g(2, Goal::Avoid),
    g(4, Goal::Swim),
];

/// AbstractSkeleton.java:68-79 : Skeleton et Stray. `RestrictSunGoal` 2 et
/// `FleeSunGoal` 3 (vitesse 1.0) sont portés ; `Avoid` 3 porte
/// `AvoidEntityGoal<Wolf>` (portée 6). `RangedBowAttackGoal` 4 est porté hors
/// sélecteur (`Mob::ranged_attack_tick`) : le squelette garde ses distances et
/// tire (`reassessWeaponGoal` l. 153-176), pas de mêlée.
const SKELETON: &[GoalSpec] = &[
    g(2, Goal::RestrictSun),
    g(3, Goal::FleeSun),
    g(3, Goal::Avoid),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(6, Goal::RandomLookAround),
];

/// WitherSkeleton.java:36-40 + AbstractSkeleton.java:68-79 : épée de pierre
/// (`populateDefaultEquipmentSlots`, l. 80) → MeleeAttackGoal 4 porté ;
/// `Avoid` 3 hérité d'`AbstractSkeleton` (`AvoidEntityGoal<Wolf>`).
const WITHER_SKELETON: &[GoalSpec] = &[
    g(2, Goal::RestrictSun),
    g(3, Goal::FleeSun),
    g(3, Goal::Avoid),
    g(4, Goal::MeleeAttack),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(6, Goal::RandomLookAround),
];

/// Zombie.java:96-112 (+ `addBehaviourGoals` l. 103-112) : Zombie, Husk,
/// ZombieVillager et ZombifiedPiglin (ZombifiedPiglin.java:71-78 ; Drowned a
/// sa propre table `DROWNED`).
/// `BreakDoorGoal` (hard) est porté par `MeleeAttack` (casse de la porte qui
/// bloque le chemin). `MoveThroughVillageGoal` 6 est porté par
/// `Goal::MoveThroughVillage` (vitesse 1.0, nuit seulement, distance 4,
/// POI de village occupés non visités) et `Goal::RemoveTurtleEgg`
/// (`ZombieAttackTurtleEggGoal` 4, `RemoveBlockGoal` 1.0/24/3).
/// `MeleeAttack` du ZombifiedPiglin n'agit qu'en colère (neutre, gate
/// moteur) ; ZombifiedPiglin surcharge `addBehaviourGoals` sans
/// MoveThroughVillageGoal → table dédiée `ZOMBIFIED_PIGLIN` (il conserve le
/// but 4 hérité de `Zombie.registerGoals`).
const ZOMBIE: &[GoalSpec] = &[
    g(2, Goal::MeleeAttack),
    g(4, Goal::RemoveTurtleEgg),
    g(6, Goal::MoveThroughVillage),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// ZombifiedPiglin.java:71-78 (`addBehaviourGoals` : `ZombieAttackGoal` 2,
/// `WaterAvoidingRandomStrollGoal` 7 ; pas de MoveThroughVillage ; le but
/// `ZombieAttackTurtleEggGoal` 4 et les regards 8 viennent de
/// `Zombie.registerGoals`, hérité).
const ZOMBIFIED_PIGLIN: &[GoalSpec] = &[
    g(2, Goal::MeleeAttack),
    g(4, Goal::RemoveTurtleEgg),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// Drowned.java:70-83 remplace les buts de Zombie : `DrownedGoToWaterGoal` 1,
/// `DrownedTridentAttackGoal` 2 (`RangedAttackGoal(1.0, 40, 10.0F)`,
/// conditionné à un trident en main), `DrownedAttackGoal` 2 (mêlée
/// `ZombieAttackGoal`), `DrownedGoToBeachGoal` 5, `DrownedSwimUpGoal` 6,
/// `RandomStrollGoal` 7. Cohabitation Vanilla : `RangedAttack` et
/// `MeleeAttack` partagent priorité 2 et les mêmes drapeaux (MOVE|LOOK) ;
/// `RangedAttack` est inséré avant dans l'ordre d'insertion et verrouille donc
/// MOVE|LOOK le premier tant qu'une cible est acquise et le trident en main
/// (sinon `MeleeAttack` poursuit/frappe) ; le tir est porté par
/// `Projectile::trident_from_mob` via `Mob::ranged_goal_tick` (tick du but
/// `RangedAttack`). Non portables : navigation
/// aquatique (`DrownedMoveControl`, `WaterBoundPathNavigation`,
/// `DrownedGoToWater/GoToBeach/SwimUp`), `okTarget` (jour/eau), animation
/// `startUsingItem`/`setAggressive`, hauteur aléatoire du son de tir ;
/// `RangedAttackGoal` tire dès qu'une cible est acquise (portée de ciblage
/// `FOLLOW_RANGE` 35) et `attackRadius` 10 ne borne que l'arrêt de
/// navigation (`seeTime >= 5`).
const DROWNED: &[GoalSpec] = &[
    g(2, Goal::RangedAttack),
    g(2, Goal::MeleeAttack),
    g(4, Goal::RemoveTurtleEgg),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// Spider.java:53-63 (aussi CaveSpider, extends Spider) ; la **grimpe** est
/// portée dans la physique (`Spider.java:79-82`, `LivingEntity.java:2149-2151`).
/// Non portables : sélecteurs de cible (golems), perte de cible à la lumière.
const SPIDER: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(3, Goal::Leap),
    g(4, Goal::MeleeAttack),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(6, Goal::RandomLookAround),
];

/// Creeper.java:58-71. `Avoid` 3 porte les `AvoidEntityGoal<Ocelot>` et
/// `<Cat>` (portée 6, via `behaviors::avoid_specs`).
const CREEPER: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(2, Goal::Swell),
    g(3, Goal::Avoid),
    g(4, Goal::MeleeAttack),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(6, Goal::RandomLookAround),
];

/// EnderMan.java:93-104. `EndermanLeaveBlockGoal` 10 et
/// `EndermanTakeBlockGoal` 11 portent le transport de bloc (`carriedBlock`,
/// l. 412-579) sous réserve de `mobGriefing` (le moteur n'a pas de règles
/// dans `Mob::tick`, documenté). La téléportation au soleil
/// (`customServerAiStep` l. 233-242), la téléportation aléatoire (32 blocs,
/// `teleport()` l. 249-258), la fuite à l'eau/aux dégâts (l. 333-357) et
/// l'aggro au regard (`EndermanLookForPlayerGoal` l. 452-535) sont portés
/// dans le tick/`Stare` ; la ligne de vue complète (`hasLineOfSight`) est
/// portée par `behaviors::has_line_of_sight`.
const ENDERMAN: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::Stare),
    g(2, Goal::MeleeAttack),
    g(7, Goal::Wander),
    g(8, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
    g(10, Goal::LeaveBlock),
    g(11, Goal::TakeBlock),
];

/// Endermite.java:40-49. `ClimbOnTopOfPowderSnowGoal` 1 est porté ;
/// non portables : sélecteurs de cible.
const ENDERMITE: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(1, Goal::ClimbOnTopOfPowderSnow),
    g(2, Goal::MeleeAttack),
    g(3, Goal::Wander),
    g(7, Goal::LookAtPlayer),
    g(8, Goal::RandomLookAround),
];

/// Silverfish.java:44-53. `SilverfishWakeUpFriendsGoal` 3 (réveil des blocs
/// infestés voisins après blessure, `Mob::hurt_kind_sourced` notifie le
/// compteur) et `SilverfishMergeWithStoneGoal` 5 (`RandomStrollGoal` 1.0,
/// intervalle 10, fusion dans un hôte compatible sous `mobGriefing`) sont
/// portés ; `ClimbOnTopOfPowderSnowGoal` 1 est porté (comme pour les autres
/// mobs du tag) et les sélecteurs de cible sont dans `T_SILVERFISH`.
const SILVERFISH: &[GoalSpec] = &[
    g(1, Goal::Float),
    g(1, Goal::ClimbOnTopOfPowderSnow),
    g(3, Goal::SilverfishWakeFriends),
    g(4, Goal::MeleeAttack),
    g(5, Goal::SilverfishMerge),
];

/// Slime.java:60-70 : `SlimeFloatGoal` 1 + `SlimeAttackGoal` 2 +
/// `SlimeRandomDirectionGoal` 3 + `SlimeKeepOnJumpingGoal` 5 fusionnés en
/// `SlimeJump` (union des drapeaux MOVE|LOOK|JUMP et tick par tick, la fusion
/// absorbe `SlimeMoveControl.tick`). Aussi MagmaCube (extends Slime).
/// Non portables : sélecteurs de cible (golems).
const SLIME: &[GoalSpec] = &[g(1, Goal::SlimeJump)];

// ── Mobs à Brain : table minimale moteur (cf. doc de module) ────────────────

/// AllayAi.java:62 : `new Swim(0.8F)` (Brain CORE) → `Float` moteur. Le Brain
/// complet est porté par `Mob::tick_allay` + `ai::assign_allay_context` +
/// `app::mobs` (hors `GoalSelector`) : vol `FlyingMoveControl(20, true)` /
/// `FlyingPathNavigation`, `AnimalPanic(2.5)`, collecte d'items
/// (`NearestItemSensor` 32×16×32, `GoToWantedItem` 1.75), dépôt
/// (`GoAndGiveItemsToTarget` 2.25, jet 1 item dans 3 blocs, cooldown 60,
/// `entity.allay.item_thrown`), `StayCloseToTarget` (4/16/2.25), `RunOne`
/// RandomStroll.fly / regard / `DoNothing(30, 60)`, danse juke-box (rayon
/// 10), `hearNoteblock` (cooldown 600, rayon 16), soin 1 PV/10 ticks,
/// duplication améthyste (cooldown 6000, `CanDuplicate`) et interaction
/// joueur (`entity.allay.item_given`/`item_taken`, immunité du joueur aimé).
/// Écarts : pas de `GameEvent`/vibration du Warden pour Allay (journal
/// `vibration_log` lu par curseur), pas de drop d'équipement/inventaire à la
/// mort, pas de NBT `Inventory`/`DuplicationCooldown`/`CanDuplicate`, les
/// potions ne sont pas comparées dans `allayConsidersItemEqual`, taille de
/// pile approchée (64/16/1), `LIKED_PLAYER` réduit au joueur local.
const ALLAY: &[GoalSpec] = &[g(0, Goal::Float)];

/// AxolotlAi.java:74 : `AnimalMakeLove(AXOLOTL, 0.2F)` ; Brain porté par
/// `Mob::tick_axolotl` + `ai::assign_brain_contexts` (hors `GoalSelector`) :
/// IDLE (`FollowTemptation` 0.5 eau / 0.15 terre, `BabyFollowAdult` 5..16
/// 0.6/0.15, `StartAttacking` sur `NEAREST_ATTACKABLE` — drowned/gardien/
/// elder-gardien et proies `AXOLOTL_HUNT_TARGETS` poissons/calmars/têtards
/// dans l'eau à ≤ 8 blocs sans `HAS_HUNTING_COOLDOWN`, `TryFindWater(6,0.15)`,
/// `RandomStroll.swim(0.5)`/`stroll(0.15)`/`SetWalkTargetFromLookTarget`),
/// FIGHT (`MeleeAttack(20)` dégâts 2, portée 1.5+2×largeur cible, son
/// `entity.axolotl.attack`, `HAS_HUNTING_COOLDOWN` 2400 à la sortie),
/// PLAY_DEAD (`Axolotl.hurt` 1/3 si PV etc → `PLAY_DEAD_TICKS` 200, eau
/// requise, `ValidatePlayDead`, Régénération 200, contrôles de regard/move
/// gelés). Écarts : `onStopAttacking` (Régénération au joueur tueur) non
/// modélisé, nage 3D approchée (A* horizontal + correction verticale),
/// `PlayDead` hors bulle (seule l'eau est testée), `LIKED`/bucket/SpawnGroup
/// non portés, `HAS_HUNTING_COOLDOWN` appliqué via le contexte de tick.
/// `Float`/`Breed` restent pour compatibilité de table.
const AXOLOTL: &[GoalSpec] = &[g(0, Goal::Float), g(1, Goal::Breed)];

/// CamelAi.java:64 `Swim(0.8F)`, :68 `AnimalMakeLove(CAMEL, 1.0F)` — le
/// `registerGoals()` de Camel.java:122 est **vide**. Brain porté par
/// `Mob::tick_camel` + `ai::assign_brain_contexts` : CORE `Swim(0.8)` (via
/// `Float`), `CamelPanic(4.0)` (standUpInstantly), IDLE AnimalMakeLove 1.0,
/// FollowTemptation 2.5 (cactus), BabyFollowAdult 5..16 2.5 (gardé par
/// `!refuseToMove`), RandomLookAround (150..250, 30°), RunOne stroll 2.0 /
/// SetWalkTargetFromLookTarget(2.0,3) / `RandomSitting(20)`
/// (`minimalPoseTicks` 400, assis/debout, `entity.camel.sit`/`stand`),
/// `DoNothing(30,60)`, pose `LAST_POSE_CHANGE_TICK` (transition 40/52 ticks,
/// `refuseToMove` gèle le déplacement), `dashCooldown` 55 / `dashing` /
/// `entity.camel.dash_ready` et `actuallyHurt` → standUpInstantly. La monte
/// joueur/dash est pilotée par `app::mobs::tick_vehicles` (`CamelState`,
/// `execute_camel_dash`, `ridden_speed_for`, `camel_body_anchor_y_offset`).
/// Écarts : second siège (deux passagers) non représenté par `VehicleRef`,
/// `onLeashDistance` et `CamelMoveControl` 2 blocs de haut non modélisés ;
/// horloge de pose interne.
const CAMEL: &[GoalSpec] = &[g(0, Goal::Float), g(1, Goal::Breed)];

/// FrogAi.java:82 `AnimalMakeLove(FROG, 1.0F)` ; Brain porté par
/// `Mob::tick_frog` + `ai::assign_brain_contexts` : IDLE (AnimalMakeLove 1.0,
/// FollowTemptation 1.25 slime_ball, StartAttacking `NEAREST_ATTACKABLE`
/// slime/magma cube taille 1 à ≤ 10, TryFindLand(6,1.0),
/// RandomStroll/regard/`Croak` 60 ticks/onGround), SWIM (tempt, attaque,
/// TryFindLand(8,1.5), RandomStroll.swim 0.75/stroll 1.0/regard), LAY_SPAWN
/// (`IS_PREGNANT`, TryFindLandNearWater(8,1.0), TryLaySpawnOnWaterNearLand
/// `frogspawn`), LONG_JUMP (`LongJumpToRandomPos` 100..140, 2×4, 1.5 +
/// `LongJumpToPreferredBlock` nénuphar/dripleaf 50 %, `LongJumpMidJump` son
/// `entity.frog.step` vol 2), TONGUE (`ShootTongue` : langue 100 ticks,
/// traction 0.75 à < 1.75, capture 6, eat 10 ticks, dégâts 10, sons tongue/
/// eat vol 2, cibles inatteignables 5×100 ticks). La variante biome
/// froid/tempéré/chaud est choisie par `spawn::frog_variant_at_world`
/// (`Frog.finalizeSpawn`), la ponte (`IS_PREGNANT`) est posée par
/// `resolve_breeding` (plus de bébé direct) et l'éclosion du `frogspawn` en
/// têtards est portée par `world::block::frogspawn` ; le tongue tue via
/// `Mob::hurt_from_frog` (froglight selon la variante). Écarts : `Frog.canEat`
/// limité à Slime/MagmaCube du registre (taille 1), nage 3D/physique de
/// `SmoothSwimmingMoveControl` approchée, `onGround`/lave via monde.
const FROG: &[GoalSpec] = &[g(0, Goal::Float), g(1, Goal::Breed)];

/// GoatAi.java:76 `Swim(0.8F)`, :80 `AnimalMakeLove(GOAT, 1.0F)` ; Brain
/// porté par `Mob::tick_goat` + `ai::assign_brain_contexts` : IDLE
/// AnimalMakeLove 1.0, FollowTemptation 1.25 (blé), BabyFollowAdult 5..16
/// 1.25, RunOne stroll 1.0/look/`DoNothing(30,60)`, `AnimalPanic(2.0)`,
/// LONG_JUMP (`LongJumpToRandomPos` 600..1200, 5×5, 1.5, `LongJumpMidJump` son
/// `entity.goat.step` vol 2, cooldown moitié en échec), RAM
/// (`PrepareRamNearestTarget` : cible combat hors chèvre ≤ 16, ligne droite
/// 4..7 blocs walkable/reachable, préparation 20 ticks tête baissée, timeout
/// 160, échec cooldown 600/100 hurlante ; `RamTarget` : vitesse 3.0, impact
/// AABB, dégâts 2/1, recul
/// `clamp(getSpeed×1.65,0.2,3)+0.25×effets × (2.5/1.0)`,
/// `entity.goat.ram_impact`, casse de corne sur bois/logs + drop
/// `goat_horn`/son horn_break, cooldown 600..6000 ou 100..300 hurlante,
/// `LongJump`/`Ram` cooldowns initiaux `finalizeSpawn`, 2 % hurlante,
/// 10 % corne manquante). Écarts : `snaps_goat_horn` approché par suffixe de
/// nom (`_log/_wood/_stem/_hyphae/_mushroom_stem`), cible AABB limitée à la
/// cible courante (pas tous les `getNearbyEntities` du tick), bouclier
/// (`damageSourceBlocked`) non modélisé côté mob, créations `ITEM` de corne
/// par file différée, sons hurlants portés, monture/`isScreamingGoat` NBT non
/// exportés.
const GOAT: &[GoalSpec] = &[g(0, Goal::Float), g(1, Goal::Breed)];

/// HoglinAi.java:73 `AnimalMakeLove(HOGLIN, 0.6F)` ; pas de `Swim` dans le
/// Brain (les hoglins paniquent dans l'eau). Le Brain complet est porté par
/// `Mob::tick_hoglin` + `ai::assign_brain_contexts` (hors `GoalSelector`) :
/// FIGHT (joueur visible ≤ 16, `MeleeAttack` 40/15, `HurtAndThrowTarget`
/// 3..8 / 0.5 bébé, recul `throwTarget`, diffusion `broadcastAttackTarget`),
/// AVOID (`piglinsOutnumberHoglins` ; retraite 1.3 vers cible à l'opposé,
/// 100..400 ticks, diffusion `broadcastRetreat`), IDLE (`AnimalMakeLove` 0.6,
/// `NEAREST_REPELLENT` `#minecraft:hoglin_repellents` + `PACIFIED` 200,
/// `SetWalkTargetAwayFrom` répulsif 1.0 / piglin 0.4, `BabyFollowAdult` 0.6,
/// `RunOne` errance 0.4), `wasHurtBy` bébé/adulte et conversion Zoglin en
/// 300 ticks hors Nether. Écarts documentés : `KNOCKBACK_RESISTANCE` 0.6
/// (victime) non modélisée, `getWalkTargetValue` (crimson_nylium), `mobInteract`
/// (`setPersistenceRequired`), sélecteur `AVOID_TARGET` joueur d'un mob évité
/// par un bébé blessé (porté via booléen), `broadcast*` appliqué au tick
/// suivant (file `BrainBroadcast`), `AnimalMakeLove` ne verrouille pas le
/// regard des deux partenaires. La table garde `Breed` (priorité moteur 0)
/// pour compatibilité ; `tick_hoglin` exécute l'amour lui-même.
const HOGLIN: &[GoalSpec] = &[g(0, Goal::Breed)];

/// PiglinAi (Brain) : sous-ensemble moteur des activités Vanilla. Le Brain
/// n'a pas de priorités numériques ; on projette les activités utiles sur le
/// sélecteur : combat (`StartAttacking`/`MeleeAttack`, adultes seulement),
/// errance (`RandomStroll`), regards (`SetEntityLookTarget`) et `Float`.
/// Non portés dans cette table : ramassage d'or et troc (mémoires avancées par
/// `Mob::piglin_tick`), colère (mémoire `ANGRY_AT`), chasse au hoglin,
/// monture de bébé, portes, danse de célébration
/// (`Mob::piglin_start_celebration`), admiration et retraite sont portés par
/// `Mob::piglin_tick`/`piglin_activity_tick`/`crossbow_attack_tick` hors
/// sélecteur (le Brain n'a pas de priorités numériques). Écarts restants :
/// pas de `InteractWith` social général, cibles autres que joueur/hoglin
/// non modélisées, `Piglin` `broadcastAngerTarget` limité à la chasse.
const PIGLIN: &[GoalSpec] = &[
    g(0, Goal::Float),
    g(1, Goal::MeleeAttack),
    g(5, Goal::Wander),
    g(6, Goal::LookAtPlayer),
    g(7, Goal::RandomLookAround),
];

/// PiglinBruteAi (Brain, pas de `registerGoals`) : Brain porté par
/// `Mob::tick_piglin_brute` + `ai::assign_brain_contexts` hors `GoalSelector` :
/// CORE (regard, déplacement, `InteractWithDoor`, `StopBeingAngryIfTargetDead`
/// via expiration `ANGRY_AT`), IDLE (errance 0.6, `InteractWith` pair visible
/// ≤ 8, `HOME` approximé par retour/vagabondage autour du point de spawn,
/// regards/`SetLookAndInteract` joueur), FIGHT (`ANGRY_AT` 600 ticks sans
/// ligne de vue ≤ 16, joueur visible ≤ 12, `NEAREST_VISIBLE_NEMESIS`
/// Wither/Wither squelette, `MeleeAttack(20)` 13 dégâts = 7 + hache en or,
/// `StopAttackingIfTargetInvalid`), riposte `wasHurtBy` (AbstractPiglin
/// ignoré) + `broadcastAngerTarget` aux adultes proches (tick suivant),
/// équipement hache en or et conversion ZombifiedPiglin 300 ticks hors
/// Nether. Écarts : `PiglinAi` ramassage d'objets (hache en or), POI
/// `StrollAroundPoi`/`StrollToPoi` exacts (timer 80/180 ticks), enchantements
/// de hache (`EnchantmentHelper`), diffusion vers les piglins pour les cibles
/// autres que joueur/hoglin non modélisée.
const PIGLIN_BRUTE: &[GoalSpec] = &[];

/// SnifferAi.java:76 `Swim(0.8F)`, :93 `AnimalMakeLove(SNIFFER, 1.0F)` ;
/// Brain porté par `Mob::tick_sniffer` : CORE `Swim(0.8)` (via `Float`),
/// `AnimalPanic(2.0)` avec `resetSniffing`, `MoveToTargetSink`, IDLE
/// AnimalMakeLove 1.0 / FollowTemptation 1.25 (torchflower_seeds, close 2.5
/// bébé / 3.5 adulte) / `FeelingHappy(40,100)` / RunOne
/// SetWalkTargetFromLookTarget / `Scenting(40,80)` / `Sniffing(40,80,
/// calculateDigPosition 5 tirages LandRandomPos 10+2i×3)` / regard joueur /
/// `RandomStroll(1.0)` / `DoNothing(5,20)`, SNIFF `Searching` (600 ticks,
/// `SNIFFER_SNIFFING_TARGET`, WALK_TARGET), DIG `Digging(160,180)` (son
/// `entity.sniffer.digging_stop` via RISING) + `FinishedDigging(40)` (explored
/// 20 positions, `SNIFFER_HAPPY`, `SNIFF_COOLDOWN` 9600), graines
/// `gameplay/sniffer_digging` (torchflower_seeds/pitcher_pod) lâchées à +120
/// ticks au bloc de tête + son `entity.sniffer.drop_seed`, sons scenting/
/// sniffing/happy, canSniff/canDig (tag 8 blocs dirt/grass/podzol/coarse/
/// rooted/moss/mud/muddy_mangrove). Écarts : bloc creusé conservé dans
/// `dig_pos` (bloc sous la tête au départ, repli cible) pour rester stable
/// hors géométrie exacte, `Sniffer.spawnChildFromBreeding` œuf non modélisé
/// (resolve_breeding crée un bébé), baby grow 48000 existe ; particules
/// BLOCK/SHAKE et `entity.sniffer.searching` client non émis côté serveur,
/// `canMate` limité aux états IDLING/SCENTING/FEELING_HAPPY non vérifié sur
/// le partenaire.
const SNIFFER: &[GoalSpec] = &[g(0, Goal::Float), g(1, Goal::Breed)];

/// Villager.makeBrain (VillagerAi) : métiers, POI, sommeil, commerce non
/// portés — aucun `registerGoals()`.
const VILLAGER: &[GoalSpec] = &[];

/// WardenAi.java:91 `Swim(0.8F)` → `Float` moteur. Le Brain complet est porté
/// par `Mob::tick_warden` (`WardenState`) + `assign_brain_contexts` pour les
/// vibrations ; activités EMERGE → DIG → ROAR → FIGHT → INVESTIGATE → SNIFF →
/// IDLE, colère `AngerManagement` (35/10/80+20, décroissance 1/20 ticks),
/// rugissement 84 ticks (son au tick 25), sonic boom 60 ticks (tir au tick 34,
/// 10 dégâts, recul 2.5/0.5, cooldown 40/200), mêlée 30 dégâts / recul 1.5 /
/// cooldown 18, reniflement 84 ticks (senseur 24 blocs), creusage 100 ticks,
/// `TOUCH_COOLDOWN` 20 sur contact, Darkness toutes les 120 ticks. Écarts :
/// ciblage limité au joueur (`NEAREST_ATTACKABLE` autres mobs non modélisé),
/// pas de `ForceUnmount`, pas de re-cooldown `DIG_COOLDOWN` permanent quand
/// le Warden est persistant, pas de temps de trajet des vibrations, pas de
/// particules/animations `WARDEN_DIGGING`/`SONIC_BOOM` côté serveur au-delà
/// des sons, `hurt` par projectile sans entité tireuse (récent projectile
/// seulement).
const WARDEN: &[GoalSpec] = &[g(0, Goal::Float)];

/// Zoglin (Brain, `Zoglin.java:74-...`, pas de `registerGoals`) : Brain porté
/// par `Mob::tick_zoglin` + `ai::assign_brain_contexts` hors `GoalSelector` :
/// CORE regard/déplacement, IDLE (`StartAttacking` sur toute entité vivante
/// attaquable hors Zoglin/Creeper/Ghast ≤ 16 avec ligne de vue, `RunOne`
/// errance 0.4 / regard joueur 8 / DoNothing 30-60), FIGHT
/// (`SetWalkTargetFromAttackTargetIfTargetOutOfReach` 1.0, `MeleeAttack(40)`
/// adulte / `(15)` bébé, `StopAttackingIfTargetInvalid` + timeout 200,
/// dégâts 6/2+rand(6) = 3..8 adulte / 0.5 bébé, recul `throwTarget` 1.0,
/// animation 10, sons `angry`/`attack`), `hurt` → `setAttackTarget` 200
/// ticks, `IsBaby` NBT, immunité au feu. Écarts : `KNOCKBACK_RESISTANCE`
/// 0.6 non modélisée, `blockedByShield` (`throwTarget` sur le bloqueur) non
/// porté, `EnchantmentHelper` ignoré, diffusion/sélecteur d'entités limité
/// aux mobs du registre + joueur (`pending_mob_attack` pour les mobs).
const ZOGLIN: &[GoalSpec] = &[];

/// Aucun but : Giant.java:12-13 n'a **aucune IA** en 1.20.1 ; Bat.java n'a pas
/// de `registerGoals()` (vol aléatoire/repos dans `customServerAiStep`, porté
/// par `Mob::tick_bat`) ; Phantom.java:66-71 enregistre trois buts de vol
/// (`PhantomAttackStrategyGoal` 1, `PhantomSweepAttackGoal` 2,
/// `PhantomCircleAroundAnchorGoal` 3) portés par l'automate dédié
/// `Mob::tick_phantom` et son `targetSelector` (`PhantomAttackPlayerTargetGoal`
/// 1, scan 30 ticks) par le même tick ; EnderDragon pilote ses phases dans
/// `entity::boss` (pas de `registerGoals`).
const NO_GOALS: &[GoalSpec] = &[];

/// Table des buts portables du mob en ordre d'insertion (priorités Vanilla,
/// cf. constantes) ; consomme `GoalSelector.from_iter` tel quel.
pub fn goals_for(kind: MobKind) -> &'static [GoalSpec] {
    match kind {
        MobKind::Allay => ALLAY,
        MobKind::Axolotl => AXOLOTL,
        MobKind::Bat => NO_GOALS,
        MobKind::Bee => BEE,
        MobKind::Blaze => BLAZE,
        MobKind::Camel => CAMEL,
        MobKind::Cat => CAT,
        MobKind::CaveSpider => SPIDER,
        MobKind::Chicken => GRAZER,
        MobKind::Cod => SCHOOLING_FISH,
        MobKind::Cow => GRAZER,
        MobKind::Creeper => CREEPER,
        MobKind::Dolphin => DOLPHIN,
        MobKind::Donkey => HORSE,
        MobKind::Drowned => DROWNED,
        MobKind::ElderGuardian => GUARDIAN,
        MobKind::EnderDragon => NO_GOALS,
        MobKind::Enderman => ENDERMAN,
        MobKind::Endermite => ENDERMITE,
        MobKind::Evoker => EVOKER,
        MobKind::Fox => FOX,
        MobKind::Frog => FROG,
        MobKind::Ghast => GHAST,
        MobKind::Giant => NO_GOALS,
        MobKind::GlowSquid => SQUID,
        MobKind::Goat => GOAT,
        MobKind::Guardian => GUARDIAN,
        MobKind::Hoglin => HOGLIN,
        MobKind::Horse => HORSE,
        MobKind::Husk => ZOMBIE,
        MobKind::Illusioner => ILLUSIONER,
        MobKind::IronGolem => IRON_GOLEM,
        MobKind::Llama => LLAMA,
        MobKind::MagmaCube => SLIME,
        MobKind::Mooshroom => GRAZER,
        MobKind::Mule => HORSE,
        MobKind::Ocelot => OCELOT,
        MobKind::Panda => PANDA,
        MobKind::Parrot => PARROT,
        MobKind::Phantom => NO_GOALS,
        MobKind::Pig => PIG,
        MobKind::Piglin => PIGLIN,
        MobKind::PiglinBrute => PIGLIN_BRUTE,
        MobKind::Pillager => PILLAGER,
        MobKind::PolarBear => POLAR_BEAR,
        MobKind::Pufferfish => PUFFERFISH,
        MobKind::Rabbit => RABBIT,
        MobKind::Ravager => RAVAGER,
        MobKind::Salmon => SCHOOLING_FISH,
        MobKind::Sheep => SHEEP,
        MobKind::Shulker => SHULKER,
        MobKind::Silverfish => SILVERFISH,
        MobKind::Skeleton => SKELETON,
        MobKind::SkeletonHorse => DEAD_HORSE,
        MobKind::Slime => SLIME,
        MobKind::Sniffer => SNIFFER,
        MobKind::SnowGolem => SNOW_GOLEM,
        MobKind::Spider => SPIDER,
        MobKind::Squid => SQUID,
        MobKind::Stray => SKELETON,
        MobKind::Strider => STRIDER,
        MobKind::Tadpole => FISH,
        MobKind::TraderLlama => TRADER_LLAMA,
        MobKind::TropicalFish => SCHOOLING_FISH,
        MobKind::Turtle => TURTLE,
        MobKind::Vex => VEX,
        MobKind::Villager => VILLAGER,
        MobKind::Vindicator => VINDICATOR,
        MobKind::WanderingTrader => WANDERING_TRADER,
        MobKind::Warden => WARDEN,
        MobKind::Witch => WITCH,
        MobKind::Wither => WITHER,
        MobKind::WitherSkeleton => WITHER_SKELETON,
        MobKind::Wolf => WOLF,
        MobKind::Zoglin => ZOGLIN,
        MobKind::Zombie => ZOMBIE,
        MobKind::ZombieHorse => DEAD_HORSE,
        MobKind::ZombieVillager => ZOMBIE,
        MobKind::ZombifiedPiglin => ZOMBIFIED_PIGLIN,
    }
}

// ── Tables du `targetSelector` (`registerGoals()` → `targetSelector.addGoal`) ──
//
// Priorités et classes reprises des `registerGoals()` Java (1.20.1) ; les
// `NearestAttackableTargetGoal` ont `randomInterval = reducedTickDelay(10) = 5`
// par défaut (sauf mention `interval(n)` déjà réduit : 5 → 3, 20 → 10,
// 16 → 8). `unseen(300)` = raiders (`Evoker`, `Illusioner`). Les buts de
// ciblage encore non portés sont documentés dans `targeting.rs` et dans le
// commentaire de la table du mob (Rabbit tueur, TraderLlama, Wither,
// Brains).

const NO_CLASSES: &[TargetClass] = &[];
const RAIDER_CLASSES: &[TargetClass] = &[TargetClass::Raider];
const ZOMBIFIED_PIGLIN_CLASSES: &[TargetClass] = &[TargetClass::ZombifiedPiglin];
const DROWNED_CLASSES: &[TargetClass] = &[TargetClass::Drowned];
const GUARDIAN_CLASSES: &[TargetClass] = &[TargetClass::Guardian];
const SHULKER_CLASSES: &[TargetClass] = &[TargetClass::Shulker];

const fn hurt_plain() -> HurtBySpec {
    HurtBySpec::new(NO_CLASSES)
}

const fn hurt_alert() -> HurtBySpec {
    HurtBySpec::new(NO_CLASSES).alert()
}

const fn hurt_ignore_raiders_alert() -> HurtBySpec {
    HurtBySpec::new(RAIDER_CLASSES).alert()
}

const fn nearest_player(must_see: bool) -> NearestSpec {
    NearestSpec::new(TargetClass::Player).must_see(must_see)
}

/// AbstractSkeleton.java:75-78 (Skeleton, Stray) :
///   1 HurtByTargetGoal, 2 Nearest<Player>(true), 3 Nearest<IronGolem>(true),
///   3 Nearest<Turtle>(10, true, BABY_ON_LAND).
const T_SKELETON: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_plain())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .must_see(true)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
];

/// WitherSkeleton.java:36-40 : `super.registerGoals()` + 3 Nearest<AbstractPiglin>(true).
const T_WITHER_SKELETON: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_plain())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .must_see(true)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractPiglin).must_see(true),
        ),
    ),
];

/// Zombie.java:107-111 (Zombie, Husk, ZombieVillager) :
///   1 HurtByTargetGoal.setAlertOthers(ZombifiedPiglin.class),
///   2 Nearest<Player>(true), 3 Nearest<AbstractVillager>(false),
///   3 Nearest<IronGolem>(true), 5 Nearest<Turtle>(10, true, BABY_ON_LAND).
/// Nota : `setAlertOthers(ZombifiedPiglin.class)` renseigne `toIgnoreAlert`
/// (Vanilla : les ZombifiedPiglins ne sont **pas** alertés par ce but ; ils le
/// sont par leur propre `alertOthers()`).
const T_ZOMBIE: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::HurtBy(
            HurtBySpec::new(NO_CLASSES).alert_ignoring(ZOMBIFIED_PIGLIN_CLASSES),
        ),
    ),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager).must_see(false),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
    tg(
        5,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .must_see(true)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
];

/// ZombifiedPiglin.java:74-76 :
///   1 HurtByTargetGoal.setAlertOthers(), 2 Nearest<Player>(10, true, isAngryAt),
///   3 ResetUniversalAngerTargetGoal(true).
const T_ZOMBIFIED_PIGLIN: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_alert())),
    tg(
        2,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::AngryAtPlayer),
        ),
    ),
    tg(
        3,
        TargetGoalKind::ResetUniversalAnger(ResetAngerSpec {
            alert_others_of_same_type: true,
        }),
    ),
];

/// Drowned.java:77-82 :
///   1 HurtByTargetGoal(this, Drowned.class).setAlertOthers(ZombifiedPiglin.class),
///   2 Nearest<Player>(10, true, okTarget), 3 Nearest<AbstractVillager>(false),
///   3 Nearest<IronGolem>(true), 3 Nearest<Axolotl>(true, false),
///   5 Nearest<Turtle>(10, true, BABY_ON_LAND).
const T_DROWNED: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::HurtBy(
            HurtBySpec::new(DROWNED_CLASSES).alert_ignoring(ZOMBIFIED_PIGLIN_CLASSES),
        ),
    ),
    tg(
        2,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::DrownedOkTarget),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager).must_see(false),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Axolotl).must_see(true),
        ),
    ),
    tg(
        5,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .must_see(true)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
];

/// Creeper.java:67-68 : 1 Nearest<Player>(true), 2 HurtByTargetGoal.
const T_CREEPER: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::Nearest(nearest_player(true))),
    tg(2, TargetGoalKind::HurtBy(hurt_plain())),
];

/// Blaze.java:48-49 : 1 HurtByTargetGoal.setAlertOthers(), 2 Nearest<Player>(true).
const T_BLAZE: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_alert())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
];

/// Endermite.java:47-48 : 1 HurtBy.setAlertOthers(), 2 Nearest<Player>(true).
const T_ENDERMITE: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_alert())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
];

/// Silverfish.java:51-52 : 1 HurtBy.setAlertOthers(), 2 Nearest<Player>(true).
const T_SILVERFISH: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_alert())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
];

/// Vex.java:96-98 : 1 HurtByTargetGoal(this, Raider.class).setAlertOthers(),
/// 2 VexCopyOwnerTargetGoal (propriétaire = Evocateur, `Vex::owner`),
/// 3 Nearest<Player>(true).
const T_VEX: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_ignore_raiders_alert())),
    tg(2, TargetGoalKind::VexCopyOwnerTarget),
    tg(3, TargetGoalKind::Nearest(nearest_player(true))),
];

/// EnderMan.java:102-105 :
///   1 EndermanLookForPlayerGoal(this, isAngryAt),
///   2 HurtByTargetGoal, 3 Nearest<Endermite>(true, false),
///   4 ResetUniversalAngerTargetGoal(false).
const T_ENDERMAN: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::Nearest(
            // `EndermanLookForPlayerGoal.canUse` ne passe pas par
            // `super.canUse` : pas de `randomInterval` (recherche à chaque
            // tick complet), délai de regard porté par `AiState::stare_ticks`.
            nearest_player(false)
                .interval(0)
                .predicate(TargetPredicate::EndermanLook)
                .extra(NearestExtra::EndermanLook),
        ),
    ),
    tg(2, TargetGoalKind::HurtBy(hurt_plain())),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Endermite).must_see(true),
        ),
    ),
    tg(
        4,
        TargetGoalKind::ResetUniversalAnger(ResetAngerSpec {
            alert_others_of_same_type: false,
        }),
    ),
];

/// Spider.java:60-62 (aussi CaveSpider) :
///   1 HurtByTargetGoal, 2 SpiderTargetGoal<Player>, 3 SpiderTargetGoal<IronGolem>
///   (les deux exigent `getLightLevelDependentMagicValue() < 0.5`).
const T_SPIDER: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_plain())),
    tg(
        2,
        TargetGoalKind::Nearest(
            nearest_player(true).extra(NearestExtra::SpiderDark),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem)
                .must_see(true)
                .extra(NearestExtra::SpiderDark),
        ),
    ),
];

/// Slime.java:65-68 (aussi MagmaCube) :
///   1 Nearest<Player>(10, true, |y| ≤ 4), 3 Nearest<IronGolem>(true).
const T_SLIME: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::VerticalFour),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
];

/// Ghast.java:49-51 : 1 Nearest<Player>(10, true, |y| ≤ 4).
const T_GHAST: &[TargetGoalSpec] = &[tg(
    1,
    TargetGoalKind::Nearest(
        nearest_player(true).predicate(TargetPredicate::VerticalFour),
    ),
)];

/// Guardian.java:85 (aussi ElderGuardian) :
///   1 Nearest<LivingEntity>(10, true, GuardianAttackSelector).
const T_GUARDIAN: &[TargetGoalSpec] = &[tg(
    1,
    TargetGoalKind::Nearest(
        NearestSpec::new(TargetClass::LivingEntity)
            .must_see(true)
            .predicate(TargetPredicate::GuardianAttack),
    ),
)];

/// Shulker.java:96-98 :
///   1 HurtByTargetGoal(this, Shulker.class).setAlertOthers(),
///   2 ShulkerNearestAttackGoal (Player, true, difficulté ≠ Peaceful),
///   3 ShulkerDefenseAttackGoal (LivingEntity, 10, true, Enemy, équipe requise
///     → jamais en l'absence d'équipes, documenté).
const T_SHULKER: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::HurtBy(HurtBySpec::new(SHULKER_CLASSES).alert()),
    ),
    tg(
        2,
        TargetGoalKind::Nearest(
            nearest_player(true).extra(NearestExtra::ShulkerNearest),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::LivingEntity)
                .must_see(true)
                .predicate(TargetPredicate::Enemy)
                .extra(NearestExtra::ShulkerDefense),
        ),
    ),
];

/// Dolphin.java:159 : 1 HurtByTargetGoal(this, Guardian.class).setAlertOthers().
const T_DOLPHIN: &[TargetGoalSpec] = &[tg(
    1,
    TargetGoalKind::HurtBy(HurtBySpec::new(GUARDIAN_CLASSES).alert()),
)];

/// AbstractSkeleton/AbstractIllager/PatrollingMonster + Pillager.java:73-76 :
///   1 HurtByTargetGoal(this, Raider.class).setAlertOthers(),
///   2 Nearest<Player>(true), 3 Nearest<AbstractVillager>(false),
///   3 Nearest<IronGolem>(true).
const T_PILLAGER: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_ignore_raiders_alert())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager).must_see(false),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
];

/// Vindicator.java:68-71 : 1 HurtBy(Raider).alert, 2 Nearest<Player>(true),
/// 3 Nearest<AbstractVillager>(true) / Nearest<IronGolem>(true),
/// 4 `VindicatorJohnnyAttackGoal` (`Nearest<LivingEntity>(0, true, true,
/// LivingEntity::attackable)` actif seulement si `isJohnny`).
const T_VINDICATOR: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_ignore_raiders_alert())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager).must_see(true),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::LivingEntity)
                .interval(0)
                .must_see(true)
                .must_reach(true)
                .johnny_only(),
        ),
    ),
];

/// Evoker.java:61-64 : 1 HurtBy(Raider).alert,
///   2 Nearest<Player>(true).setUnseenMemoryTicks(300),
///   3 Nearest<AbstractVillager>(false).setUnseenMemoryTicks(300),
///   3 Nearest<IronGolem>(false).
const T_EVOKER: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_ignore_raiders_alert())),
    tg(
        2,
        TargetGoalKind::Nearest(nearest_player(true).unseen(300)),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager)
                .must_see(false)
                .unseen(300),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(false),
        ),
    ),
];

/// Illusioner.java:71-74 : mêmes buts qu'Evoker, tous à `unseen(300)` ensuite.
const T_ILLUSIONER: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_ignore_raiders_alert())),
    tg(
        2,
        TargetGoalKind::Nearest(nearest_player(true).unseen(300)),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager)
                .must_see(false)
                .unseen(300),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem)
                .must_see(false)
                .unseen(300),
        ),
    ),
];

/// Ravager.java:72-77 :
///   2 HurtByTargetGoal(this, Raider.class).setAlertOthers(),
///   3 Nearest<Player>(true), 4 Nearest<AbstractVillager>(true, !isBaby),
///   4 Nearest<IronGolem>(true).
const T_RAVAGER: &[TargetGoalSpec] = &[
    tg(2, TargetGoalKind::HurtBy(hurt_ignore_raiders_alert())),
    tg(3, TargetGoalKind::Nearest(nearest_player(true))),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractVillager)
                .must_see(true)
                .predicate(TargetPredicate::NotBaby),
        ),
    ),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::IronGolem).must_see(true),
        ),
    ),
];

/// Witch.java:68-70 : 1 HurtByTargetGoal(this, Raider.class) (sans alerte),
///   2 NearestHealableRaiderTargetGoal<Raider>(Raider.class, true, predicate
///     `p != null && hasActiveRaid() && p.getType() != WITCH`) — `mustSee`
///     vrai, `randomInterval` 500 (`reducedTickDelay` 250) mais surchargé par
///     un simple `nextBoolean` tant que le cooldown est nul ; le cooldown de
///     200 ticks réduits (100) bloque ensuite le but et le ciblage joueur ;
///   3 NearestAttackableWitchTargetGoal<Player>(10, true, false, null) :
///     `canAttack` vrai seulement hors boisson ET hors cooldown du soin.
const T_WITCH: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::HurtBy(HurtBySpec::new(RAIDER_CLASSES)),
    ),
    tg(
        2,
        TargetGoalKind::HealableRaider(
            NearestSpec::new(TargetClass::Raider)
                .must_see(true)
                .interval(0)
                .predicate(TargetPredicate::RaidHealable),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            nearest_player(true).extra(NearestExtra::WitchNotDrinking),
        ),
    ),
];

/// IronGolem.java:75-81 :
///   1 DefendVillageTargetGoal, 2 HurtByTargetGoal,
///   3 Nearest<Player>(10, true, isAngryAt),
///   3 Nearest<Mob>(5, false, Enemy && !Creeper),
///   4 ResetUniversalAngerTargetGoal(false).
const T_IRON_GOLEM: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::DefendVillage),
    tg(2, TargetGoalKind::HurtBy(hurt_plain())),
    tg(
        3,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::AngryAtPlayer),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Mob)
                .interval(3) // reducedTickDelay(5)
                .predicate(TargetPredicate::IronGolemFoe),
        ),
    ),
    tg(
        4,
        TargetGoalKind::ResetUniversalAnger(ResetAngerSpec {
            alert_others_of_same_type: false,
        }),
    ),
];

/// SnowGolem.java:57-59 :
///   1 Nearest<Mob>(10, true, Enemy) — cible les monstres, pas le joueur.
const T_SNOW_GOLEM: &[TargetGoalSpec] = &[tg(
    1,
    TargetGoalKind::Nearest(
        NearestSpec::new(TargetClass::Mob)
            .must_see(true)
            .predicate(TargetPredicate::Enemy),
    ),
)];

/// Cat.java:115-116 :
///   1 NonTameRandomTargetGoal<Rabbit>(false, null),
///   1 NonTameRandomTargetGoal<Turtle>(false, BABY_ON_LAND).
const T_CAT: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Rabbit).non_tame(true),
        ),
    ),
    tg(
        1,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .non_tame(true)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
];

/// Ocelot.java:101-102 :
///   1 Nearest<Chicken>(false), 1 Nearest<Turtle>(10, false, BABY_ON_LAND).
const T_OCELOT: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::Nearest(NearestSpec::new(TargetClass::Chicken)),
    ),
    tg(
        1,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
];

/// Wolf.java:112-119 :
///   1 OwnerHurtByTargetGoal, 2 OwnerHurtTargetGoal,
///   3 HurtByTargetGoal.setAlertOthers(),
///   4 Nearest<Player>(10, true, isAngryAt),
///   5 NonTameRandomTargetGoal<Animal>(false, PREY_SELECTOR),
///   6 NonTameRandomTargetGoal<Turtle>(false, BABY_ON_LAND),
///   7 Nearest<AbstractSkeleton>(false), 8 ResetUniversalAngerTargetGoal(true).
const T_WOLF: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::OwnerHurtBy),
    tg(2, TargetGoalKind::OwnerHurtTarget),
    tg(3, TargetGoalKind::HurtBy(hurt_alert())),
    tg(
        4,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::AngryAtPlayer),
        ),
    ),
    tg(
        5,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Animal)
                .non_tame(true)
                .predicate(TargetPredicate::WolfPrey),
        ),
    ),
    tg(
        6,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle)
                .non_tame(true)
                .predicate(TargetPredicate::BabyOnLand),
        ),
    ),
    tg(
        7,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractSkeleton).must_see(false),
        ),
    ),
    tg(
        8,
        TargetGoalKind::ResetUniversalAnger(ResetAngerSpec {
            alert_others_of_same_type: true,
        }),
    ),
];

/// PolarBear.java:86-91 :
///   1 PolarBearHurtByTargetGoal (bébé : alerte les adultes puis s'arrête),
///   2 PolarBearAttackPlayersGoal (Player, 20, true, true, suivi ×0.5, adulte
///     + bébé ours polaire à ≤ (8,4,8)),
///   3 Nearest<Player>(10, true, isAngryAt),
///   4 Nearest<Fox>(10, true, true),
///   5 ResetUniversalAngerTargetGoal(false).
const T_POLAR_BEAR: &[TargetGoalSpec] = &[
    tg(
        1,
        TargetGoalKind::HurtBy(HurtBySpec {
            ignore_damage: NO_CLASSES,
            alert_others: true,
            ignore_alert: NO_CLASSES,
            baby_alerts_only: true,
        }),
    ),
    tg(
        2,
        TargetGoalKind::Nearest(
            nearest_player(true)
                .interval(10) // reducedTickDelay(20)
                .must_reach(true)
                .follow_factor(0.5)
                .extra(NearestExtra::PolarBearAttackPlayers),
        ),
    ),
    tg(
        3,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::AngryAtPlayer),
        ),
    ),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Fox)
                .must_see(true)
                .must_reach(true),
        ),
    ),
    tg(
        5,
        TargetGoalKind::ResetUniversalAnger(ResetAngerSpec {
            alert_others_of_same_type: false,
        }),
    ),
];

/// Panda.java:274 : 1 PandaHurtByTargetGoal.setAlertOthers(new Class[0]).
const T_PANDA: &[TargetGoalSpec] = &[tg(1, TargetGoalKind::HurtBy(hurt_alert()))];

/// Llama.java:129-130 :
///   1 LlamaHurtByTargetGoal, 2 LlamaAttackWolfGoal (Wolf, 16, false, true,
///     !isTame ; suivi ×0.25 → portée 40 × 0.25 = 10). Le crachat vise le
///     joueur en riposte ou le loup non apprivoisé (`Projectile::
///     llama_spit_from_mob_at`, `owner_index` du lama) ; `didSpit` remet la
///     riposte à zéro.
const T_LLAMA: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_plain())),
    tg(
        2,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Wolf)
                .interval(8) // reducedTickDelay(16)
                .must_see(false)
                .must_reach(true)
                .follow_factor(0.25)
                .predicate(TargetPredicate::UntamedWolf),
        ),
    ),
];

/// TraderLlama.java:53 : `super.registerGoals()` (les deux buts de `T_LLAMA`)
/// puis `targetSelector.addGoal(1, new TraderLlamaDefendWanderingTraderGoal)`
/// (même priorité 1, inséré après `LlamaHurtByTargetGoal`).
const T_TRADER_LLAMA: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_plain())),
    tg(1, TargetGoalKind::DefendWanderingTrader),
    tg(
        2,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Wolf)
                .interval(8)
                .must_see(false)
                .must_reach(true)
                .follow_factor(0.25)
                .predicate(TargetPredicate::UntamedWolf),
        ),
    ),
];

/// Fox.java:183 + 316-330 : `DefendTrustedTargetGoal` 3 (vivant, confiance),
/// puis cibles de proie selon la variante — rouge : `land` (Animal, poule ou
/// lapin, intervalle 10 → 5) et tortueau 4, poissons d'école 6 (intervalle
/// 20 → 10) ; neige : poissons 4 puis terre/tortue 6.
const T_FOX_RED: &[TargetGoalSpec] = &[
    tg(3, TargetGoalKind::DefendTrusted),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Animal).predicate(TargetPredicate::FoxLandPrey),
        ),
    ),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle).predicate(TargetPredicate::BabyOnLand),
        ),
    ),
    tg(
        6,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractFish)
                .interval(10)
                .predicate(TargetPredicate::SchoolingFish),
        ),
    ),
];

const T_FOX_SNOW: &[TargetGoalSpec] = &[
    tg(3, TargetGoalKind::DefendTrusted),
    tg(
        4,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::AbstractFish)
                .interval(10)
                .predicate(TargetPredicate::SchoolingFish),
        ),
    ),
    tg(
        6,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Animal).predicate(TargetPredicate::FoxLandPrey),
        ),
    ),
    tg(
        6,
        TargetGoalKind::Nearest(
            NearestSpec::new(TargetClass::Turtle).predicate(TargetPredicate::BabyOnLand),
        ),
    ),
];

/// Table `targetSelector` du renard selon sa variante
/// (`Fox.setTargetGoals`, Fox.java:316-330).
pub fn target_goals_for_fox(snow: bool) -> &'static [TargetGoalSpec] {
    if snow {
        T_FOX_SNOW
    } else {
        T_FOX_RED
    }
}

/// Rabbit.java:348-350 : buts ajoutés uniquement pour la variante tueuse
/// (`setVariant(EVIL)`), dans l'ordre d'insertion Vanilla :
///   1 `HurtByTargetGoal.setAlertOthers()` ;
///   2 `NearestAttackableTargetGoal<Player>(true)` (mustSee) ;
///   2 `NearestAttackableTargetGoal<Wolf>(true)` (mustSee).
const T_RABBIT_KILLER: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_alert())),
    tg(2, TargetGoalKind::Nearest(nearest_player(true))),
    tg(2, TargetGoalKind::Nearest(
        NearestSpec::new(TargetClass::Wolf).must_see(true),
    )),
];

/// Rabbit.java:348-350 : aucun but de ciblage hors variante tueuse.
const T_RABBIT: &[TargetGoalSpec] = &[];

/// Bee.java:176-178 :
///   1 `BeeHurtByOtherGoal` (`HurtByTargetGoal.setAlertOthers()`, riposte
///     ignorée si l'abeille n'est plus en colère) ;
///   2 `BeeBecomeAngryTargetGoal` (Player, intervalle 10 → 5, `mustSee`,
///     prédicat `isAngryAt` — porté par `TargetPredicate::AngryAtPlayer`) ;
///   3 `ResetUniversalAngerTargetGoal<>(true)`.
/// Table miroir : le tick de l'abeille (`Mob::tick_bee`) gère sa colère et sa
/// cible avant le sélecteur générique.
const T_BEE: &[TargetGoalSpec] = &[
    tg(1, TargetGoalKind::HurtBy(hurt_alert())),
    tg(
        2,
        TargetGoalKind::Nearest(
            nearest_player(true).predicate(TargetPredicate::AngryAtPlayer),
        ),
    ),
    tg(
        3,
        TargetGoalKind::ResetUniversalAnger(ResetAngerSpec {
            alert_others_of_same_type: true,
        }),
    ),
];

/// Aucun but de ciblage (Brain, boss à tick dédié, passifs, Wither, Bat et
/// Phantom dont les scans/ciblages sont portés par `tick_phantom`/`tick_bat`).
const T_EMPTY: &[TargetGoalSpec] = &[];

/// `goals_for` d'un lapin selon sa variante (`setVariant(EVIL)` ajoute
/// `EvilRabbitAttackGoal` 4).
pub fn goals_for_rabbit(killer: bool) -> &'static [GoalSpec] {
    if killer {
        RABBIT_KILLER
    } else {
        RABBIT
    }
}

/// `target_goals_for` d'un lapin selon sa variante (`setVariant(EVIL)` ajoute
/// riposte + cibles joueur/loup).
pub fn target_goals_for_rabbit(killer: bool) -> &'static [TargetGoalSpec] {
    if killer {
        T_RABBIT_KILLER
    } else {
        T_RABBIT
    }
}

/// Table `targetSelector` du mob en ordre d'insertion Vanilla.
pub fn target_goals_for(kind: MobKind) -> &'static [TargetGoalSpec] {
    match kind {
        MobKind::Blaze => T_BLAZE,
        MobKind::Cat => T_CAT,
        MobKind::CaveSpider => T_SPIDER,
        MobKind::Creeper => T_CREEPER,
        MobKind::Dolphin => T_DOLPHIN,
        MobKind::Drowned => T_DROWNED,
        MobKind::ElderGuardian => T_GUARDIAN,
        MobKind::Enderman => T_ENDERMAN,
        MobKind::Endermite => T_ENDERMITE,
        MobKind::Evoker => T_EVOKER,
        MobKind::Fox => T_FOX_RED,
        MobKind::Ghast => T_GHAST,
        MobKind::Guardian => T_GUARDIAN,
        MobKind::Husk => T_ZOMBIE,
        MobKind::Illusioner => T_ILLUSIONER,
        MobKind::IronGolem => T_IRON_GOLEM,
        MobKind::Llama => T_LLAMA,
        MobKind::TraderLlama => T_TRADER_LLAMA,
        MobKind::MagmaCube => T_SLIME,
        MobKind::Ocelot => T_OCELOT,
        MobKind::Panda => T_PANDA,
        MobKind::Pillager => T_PILLAGER,
        MobKind::PolarBear => T_POLAR_BEAR,
        MobKind::Rabbit => T_RABBIT,
        MobKind::Ravager => T_RAVAGER,
        MobKind::Shulker => T_SHULKER,
        MobKind::Silverfish => T_SILVERFISH,
        MobKind::Skeleton => T_SKELETON,
        MobKind::Slime => T_SLIME,
        MobKind::SnowGolem => T_SNOW_GOLEM,
        MobKind::Spider => T_SPIDER,
        MobKind::Stray => T_SKELETON,
        MobKind::Vex => T_VEX,
        MobKind::Vindicator => T_VINDICATOR,
        MobKind::Witch => T_WITCH,
        MobKind::WitherSkeleton => T_WITHER_SKELETON,
        MobKind::Wolf => T_WOLF,
        MobKind::Zombie => T_ZOMBIE,
        MobKind::ZombieVillager => T_ZOMBIE,
        MobKind::ZombifiedPiglin => T_ZOMBIFIED_PIGLIN,
        MobKind::Bee => T_BEE,
        _ => T_EMPTY,
    }
}
