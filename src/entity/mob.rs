// entity/mob.rs — Mobs vivants (P5a/P5b/P5d) : physique Vanilla-like + IA à buts.
//
// Physique (1 tick = 1/20 s) :
//   - gravité 0.08, drag vertical 0.98, vitesse terminale -3.92 (constantes de
//     `crate::physics`, identiques au joueur) ;
//   - balayage de collision réutilisé (`physics::collision::sweep_movement`)
//     avec l'AABB du mob (dimensions du registre × échelle) : Y puis axe
//     horizontal dominant, pas automatique de `STEP_HEIGHT` (0.6) au sol ;
//   - frottement du sol (0.6 × 0.91 = 0.546) quand la vitesse voulue est
//     nulle, frottement d'air 0.91 ; dans l'eau, poussée +0.04/tick (Vanilla
//     `FloatGoal` / `jumpInLiquid`), traînée 0.8 et gravité immergée 0.005 ;
//   - saut demandé par le chemin (`AiState::jump` → `LivingEntity.jumpFromGround`,
//     vitesse 0.42) : franchit les marches d'un bloc (P5b) ;
//   - **araignée** : grimpe aux murs (`Spider.tick`, Spider.java:79-82 pose
//     `climbing = horizontalCollision` ; `LivingEntity.java:2149-2151` remonte
//     de 0.2/tick, `handleOnClimbable` l. 2172-2185 borne l'horizontal à 0.15) ;
//   - **poisson hors de l'eau** : sursaut de 0.4 avec dérive ±0.05
//     (`AbstractFish.aiStep`, AbstractFish.java:27-36) ;
//   - **slime/magma cube** : taille (1/2/4) → dimensions × `0.255·taille`
//     (`Slime.getDimensions`, Slime.java:200-202), vitesse `0.2 + 0.1·taille`
//     et dégâts = taille (setSize, l. 1784-1791 ; +2 magma, MagmaCube.java:82-84) ;
//   - **vol** : `Entity.noGravity` (`Mob::no_gravity`), `FlyingMoveControl`
//     (FlyingMoveControl.java) pour le perroquet `(10, false)`, l'abeille
//     `(20, true)` et le wither `(10, false)` : `noGravity(true)` en MOVE_TO,
//     `f1 = speedModifier × (onGround ? MOVEMENT_SPEED : FLYING_SPEED)`,
//     `yya = ±f1`, `zza = f1`, gravité conditionnelle dans
//     `apply_flying_control_physics` ; `FlyingMob.travel` (Ghast, Phantom)
//     sans gravité, friction 0.91 sur les 3 axes ; `GhastMoveControl`
//     (impulsion 0.1 + `canReach`), `PhantomMoveControl` (approche 0.2),
//     `VexMoveControl` (`noPhysics`, `noGravity`), `Bat.customServerAiStep`
//     + `Bat.tick` (repos/vol) ; `FlyingPathNavigation` simplifiée (ligne de
//     vol libre) et `HoverRandomPos`/`AirAndWaterRandomPos`/`LandRandomPos`
//     dans `ai::behaviors`.
//
// IA (V0) : les buts de chaque espèce sont la table `entity::ai::goals_for`
// (liste de `registerGoals()` 1.20.1, priorités Vanilla, buts non portables
// documentés). `AiState::goal_selector: GoalSelector<Goal>` est un portage
// fidèle de `GoalSelector` : buts en **ordre d'insertion**, verrouillage par
// drapeaux `MOVE/LOOK/JUMP/TARGET` (plusieurs buts actifs simultanés si leurs
// drapeaux sont disjoints, préemption si priorité strictement inférieure et
// but verrouilleur interruptible), `disabled_flags` via `update_control_flags`
// tous les 5 ticks, `tick()` complet **un tick sur deux** selon la parité
// `World.ticks.now() + Mob::entity_id` et `tickRunningGoals(false)` aux ticks
// intermédiaires (seuls les buts `requiresUpdateEveryTick` tickent), compteurs
// de buts à `Goal.adjustedTickDelay` (`reducedTickDelay = ceil(d/2)` sinon).
// V1 : `AiState::target_selector: GoalSelector<TargetGoal>` porte les buts de
// ciblage Vanilla (`TargetingConditions`, `Sensing`, `EntityView` par tick,
// `NearestAttackableTargetGoal`, `HurtByTargetGoal`,
// `ResetUniversalAngerTargetGoal`, `NonTameRandomTargetGoal`,
// `OwnerHurtByTargetGoal`/`OwnerHurtTargetGoal`, `DefendVillageTargetGoal`).
// La cible active est `AiState::target: Option<EntityId>` (identifiant stable
// joueur/mob) ; `MeleeAttack`, `RangedAttack` (golem de neige), `Swell`,
// `Leap` et `SlimeJump` l'utilisent pour les cibles mobs, le chemin
// historique joueur restant en compatibilité pour les tests/`RangedBow`/
// `Crossbow`/`Drowned` (projectiles limités à `PlayerPhysics`). `AiState::active`
// reste le miroir du but actif le plus prioritaire (ou des Brains hors
// sélecteur) utilisé par le regard/physique/rendu. Buts portés :
// `Float`, `Stare` (enderman fixé par le regard), `MeleeAttack`, `Breed`,
// `Tempt`, `Panic`, `Avoid` (joueur), `Swell` (creeper), `RangedAttack`
// (golem de neige/noyé/lama), `ShulkerAttack`, `ShulkerPeek`,
// `GuardianAttack`, `EatBlock` (mouton), `Leap`, `SlimeJump`,
// `FollowParent`, `Swim`, `Wander` (RandomStroll/WaterAvoiding),
// `FlyingWander` (WaterAvoidingRandomFlyingGoal/ParrotWanderGoal/BeeWanderGoal),
// `RandomLookAround`, `LookAtPlayer`, `TakeBlock`/`LeaveBlock` (enderman).
//
// Écarts documentés de ce portage : `Mob::entity_id` (pas de compteur global
// d'IDs, 0 par défaut) ; `update_control_flags` ne connaît que le cavalier de
// Ravager (pas de passager `Mob`/bateau générique) ; `Float` garde sa poussée
// d'eau constante dans `apply_physics` (tirage 0,8 de `FloatGoal.tick` non
// porté) ; `Panic` ne modélise pas l'incendie/le gel ; `Avoid` ne modélise
// pas `canScare` ; `Wander`/`Swim` gardent la garde `on_ground`/pause et
// l'absence de `noActionTime` ; `LookAtPlayer` ne modélise pas `onlyHorizontal` ;
// `RangedBowAttackGoal`/`RangedCrossbowAttackGoal` restent hors sélecteur
// (ils écrasent les intentions de mouvement des buts génériques quand ils
// tirent) et ne tirent que sur le joueur (une cible mob suspend le tir) ; les
// `Brain` gardent leur tick dédié ; `OwnerHurtTargetGoal` lit la mémoire
// miroir `AiState::owner_last_hurt_mob` (non alimentée par l'app : le joueur
// n'a pas d'`AiState`, écart documenté) et `OwnerHurtByTargetGoal` lit
// `owner_last_hurt_by` (alimentée par `app/mobs.rs` après un coup au joueur) ;
// `AiState::target_rng` est un flux PRNG dédié au `targetSelector` (écart
// documenté dans `targeting.rs`) ; **lama** : les sons ne consultent pas
// `isSilent`, `TraderLlamaDefendWanderingTraderGoal` et la caravane restent
// non portés, `LlamaAttackWolfGoal` utilise le `targetSelector` et
// `llama_spit_from_mob_at` (le projectile de mob peut toucher les loups grâce
// à `owner_index`) ; **shulker** : la téléportation/duplication de `hurt` est
// différée au tick suivant avec le monde, l'AABB/poussée de
// `onPeekAmountChange`, le `ShulkerLookControl`, la couleur et les
// `GameEvent.CONTAINER_OPEN/CLOSE/TELEPORT` ne sont pas modélisés,
// `ShulkerDefenseAttackGoal` exige une équipe (jamais), une cible mob (riposte
// non joueur) ne produit pas de projectile (`shulker_bullet_from_mob` prend un
// `PlayerPhysics`), et `setTarget(null)` sur `d² ≥ 400` est stocké par
// `AiState::target` (l'immunité aux flèches fermé est portée par
// `Mob::hurt_from_arrow`) ; **gardien** : les deux `hurt` du rayon
// (`indirectMagic` puis `mobAttack`) tombent dans le même tick et la règle
// d'i-frames de `LivingEntity.hurt` les réduit à `max(f, ATTACK_DAMAGE)` =
// le `mobAttack` (6/8) rendu via `Mob::tick` ; le split armure/magie et les
// types de dégâts ne sont pas distingués, une cible monstre (Squid/Axolotl)
// reçoit un unique `MobAttack` (net 6/8) faute de slice `mobs`, le son
// `entity.guardian.attack` est un one-shot pitch 0.7 au lieu de la boucle
// cliente `GuardianAttackSoundInstance`, `ElderGuardian.customServerAiStep`
// passe par un drapeau consommé par l'app (filtre Survie/Aventure + rayon
// 50 + rafraîchissement `endsWithin(1199)`), le regard garde la limite
// 30°/tick et le corps ne recopie pas `yHeadRot` ; **araignée des
// cavernes** : le Poison est posé pour le joueur avant la résolution du
// bouclier (même ordre que la piqûre d'abeille, le bouclier est traité après
// la boucle) ; **golem de neige** : `gameEvent(BLOCK_PLACE)` non émis, les
// tags de biomes/blocs `snow_golem_melts` et `snow_layer_can*` sont les
// listes 1.20.1 du datapack, la fonte utilise le canal de dégâts générique
// (Résistance au feu vérifiée explicitement) ; **DragonFireball** :
// `app::mobs::tick_bosses` reconstruit sa vitesse Vanilla depuis l'âge
// (`BossProjectileRuntime` n'a pas de champ vélocité), l'inertie aquatique
// 0.8 n'est pas modélisée et le recentrage du nuage ne teste que le joueur ;
// **vol** : `FlyingPathNavigation` ne porte pas le `FlyNodeEvaluator` 3D (cible
// + `speedModifier` + ligne de vol libre, `pathfinding.rs`) ; friction de bloc
// constante 0.6 (pas de friction par bloc) ; branche eau/lave de
// `apply_flying_control_physics` simplifiée ; `FloatGoal` garde la poussée
// 0.04 sans tirage 0.8 ; `Ghast`/`Phantom` `checkFallDamage` vide (le moteur
// n'inflige pas de dégâts de chute aux mobs) ; `Bat` ne consulte pas
// `isSilent` et émet `entity.bat.takeoff` au lieu de `levelEvent(1025)` ;
// `Wither` poursuit le joueur du contexte (proxy de `getAlternativeTarget(0)`),
// les crânes restent dans `entity::boss`/`app::mobs` ; `Vex` `noPhysics`
// ignoré par le déplacement direct (`apply_vex_flight`) ; `Phantom` ignore
// chats/spectateurs et le tri par Y ; `Parrot` `getTreePos` reconnaît les
// feuilles/bois par nom de bloc.
//
// Comportements signature (valeurs citées) :
//   - **creeper** : mèche 30 ticks = 1.5 s (`maxSwell`, Creeper.java:50),
//     explosion de rayon 3 (l. 51, 224-232) dès que la cible est à ≤ 3 blocs
//     (`SwellGoal.canUse`, SwellGoal.java:21) ; dégâts par la formule
//     d'`Explosion.java:186-198` (visibilité = 1, pas d'occlusion ni de
//     destruction de blocs — documenté) ;
//   - **enderman** : téléportation aléatoire ±32 blocs
//     (`EnderMan.teleport`, EnderMan.java:249-258 + `LivingEntity.randomTeleport`,
//     l. 3030-3070), aggro après 5 ticks de regard (l. 485-489), téléportation
//     de fuite à < 4 blocs fixé et rapprochement de 16 blocs tous les 30 ticks
//     (l. 509-528), fuite à l'eau/au soleil/aux dégâts (l. 233-247, 333-357) ;
//     regard **et ligne de vue** (`hasLineOfSight`, l. 210) sont nécessaires à
//     l'aggro/au figeage (`ai::behaviors::has_line_of_sight`) ; bloc porté
//     (`carriedBlock`, l. 324-331, 412-579), son de regard 400 ticks ;
//   - **piglin** : troc 1 lingot d'or → 120 ticks d'admiration → table
//     `gameplay/piglin_bartering` (`PiglinAi.mobInteract`/`stopHoldingOffHandItem`,
//     PiglinAi.java:267-342, 444-455), colère 600 ticks (`setAngerTarget`,
//     l. 589-602) désactivée par une armure en or (`isWearingGold`, l. 550-559),
//     bébés non combattants (`Piglin.java:228-242`), danse de victoire 300 ticks
//     à 10 % (`wantsToDance`, l. 344-350) ; sons d'activité (`l. 513-535`) ;
//     chasse au hoglin (`StartHuntingHoglin`, `TIME_BETWEEN_HUNTS` 30..120 s,
//     mêlée 5 / cooldown 20), retraite devant un zombifié (`avoidZombified`,
//     6 blocs, `AVOID_TARGET` 5..7 s), arbalète (`CrossbowAttack` : charge 25,
//     pause 20..39, tir 1.6), portes (`InteractWithDoor`), inventaire 8 slots
//     (`SimpleContainer(8)`), équipement de spawn (50 % arbalète, 10 % par
//     pièce d'or), zombification 300 ticks hors Nether, monture de bébé sur
//     bébé hoglin (`Mount`) et fuite des `PIGLIN_REPELLENTS` (feu des âmes) ;
//   - **pillager sur Ravager** : `Raid.spawnGroup` fait `startRiding` sur le
//     Ravager (`getPassengersRidingOffset` 2.1) ; le pilier tire à l'arbalète
//     (`RangedCrossbowAttackGoal`) et le Ravager garde son IA de raider
//     (`updateControlFlags`) ;
//   - **slime/magma cube** : saut tous les `rand(20)+10` ticks (Slime.java:149-151,
//     /3 en attaque l. 458-463, ×4 magma l. 60-62), 0.42 de vitesse verticale
//     (+`0.1·taille` magma, l. 64-68), direction aléatoire toutes les 40-100
//     ticks (l. 477-505) ou vers la cible (l. 337-379), contact
//     `d² < (0.6·taille)²` (l. 209-233) ;
//   - **araignée** : grimpe (ci-dessus) ; `SpiderAttackGoal` = `MeleeAttack` ;
//   - **squelette/stray** : `RangedBowAttackGoal` (arc, garde ses distances et
//     tire) — porté via `entity::projectile` (flèches), encore hors
//     `GoalSelector` (`ranged_attack_tick`) : priorité 4 Vanilla, au-dessus de
//     `Wander` (5) et `LookAtPlayer` (6) ; quand il tire, il remplace
//     l'intention de mouvement des buts génériques sélectionnés ; pas de
//     mêlée (`reassessWeaponGoal`, AbstractSkeleton.java:153-176) et pas de
//     tir sans ligne de vue (`NearestAttackableTargetGoal.mustSee`) ;
//   - **golem de neige** : `RangedAttackGoal(1.25, 20, 10.0F)` priorité 1
//     (`SnowGolem.java:53`) porté par `Goal::RangedAttack` +
//     `Mob::ranged_goal_tick` → boule de neige `Projectile::snowball_from_mob`
//     (vitesse 1.6, inaccuracy 12, 3 dégâts sur un blaze, son pitch
//     `0.4 / (rand × 0.4 + 0.8)`). Cible les monstres (`instanceof Enemy`,
//     ≤ 16 blocs, ligne de vue) via `ai::assign_snow_golem_targets`, **pas**
//     le joueur — modèle mono-joueur documenté (boules de neige des golems
//     autorisées à toucher les autres mobs grâce à `owner_index`) ;
//     `SnowGolem.aiStep` (`snow_golem_ai_step`) : fonte `onFire` 1 dégât/tick
//     dans `#minecraft:snow_golem_melts`, traînée de 4 couches de neige aux
//     coins ±0,25 si `mobGriefing` ;
//   - **noyé** : équipement de spawn (`Drowned.populateDefaultEquipmentSlots`
//     l. 141-151 : nextFloat > 0.9 → trident 10/16 ou canne à pêche ;
//     `finalizeSpawn` l. 87-90 : 3 % nautile en main secondaire, drop garanti)
//     et trident `Projectile::trident_from_mob` (vitesse 1.6, inaccuracy
//     `14 − 4 × difficulté`, 8 dégâts fixes) tiré par `ranged_goal_tick`
//     (`RangedAttackGoal(1.0, 40, 10.0F)` conditionné à un trident en main,
//     cohabitation priorité 2 avec la mêlée `ZombieAttackGoal`), son
//     `entity.drowned.shoot` pitch `1.0 / (rand × 0.4 + 0.8)` ;
//   - **lama** : `RangedAttackGoal(1.25, 40, 20.0F)` priorité 3 (table
//     `LLAMA`/`TRADER_LLAMA`) → `Projectile::llama_spit_from_mob_at` (1,5
//     vitesse, inaccuracy 10), son `entity.llama.spit` pitch
//     `1 + (rand − rand) × 0.2`, `LlamaState::did_spit` remis à faux par
//     `LlamaHurtByTargetGoal.canContinueToUse` (le lama relâche sa cible) ;
//     `LlamaAttackWolfGoal` (loup non apprivoisé, portée 40 × 0.25 = 10) et
//     `LlamaHurtByTargetGoal` (joueur) via `targetSelector` (`T_LLAMA`) ;
//   - **shulker** : `ShulkerAttackGoal` 4 (pic 100, `attackTime = 20`, tir
//     `20 + rand(10) × 10` ticks à `d² < 400` → `shulker_bullet_from_mob`
//     axe de la face d'attache, son `entity.shulker.shoot` volume 2,0 pitch
//     `(rand − rand) × 0.2 + 1`, `setTarget(null)` à `d² ≥ 400`, Peaceful
//     interdit), `ShulkerPeekGoal` 7 (pic 30, `20 × (1 + rand(3))` ticks
//     réduits), `Peek`/`AttachFace`/`shulker_can_stay_at` (portée ±8 blocs,
//     son `entity.shulker.teleport`), `Shulker.hurt` sous 50 % PV → 1/4
//     téléportation, blessure par `ShulkerBullet` → téléportation + clone
//     si ouvert ; physique annulée (`getDeltaMovement = ZERO`) ;
//   - **gardien / gardien ancien** : `GuardianAttackGoal` 4 (`attackTime =
//     -10`, cible active + son `entity.guardian.attack` à 0, durée 80/60,
//     `indirectMagic` 1,0 (+2 Hard, +2 ancien) puis `mobAttack` 6,0/8,0,
//     cible effacée après le tir), `GuardianAttackSelector` (Player | Squid |
//     Axolotl à `d² > 9`), `GuardianState` (`attack_time`, `active_target`,
//     `client_attack_time`) rendu par le faisceau (`app/frame.rs` →
//     `build_projectile_geometry_with_beams`) ; `ElderGuardian` :
//     `(tickCount + id) % 1200 == 0` → `DIG_SLOWDOWN` 6000 ticks amp 2 aux
//     joueurs ≤ 50 blocs (Survie/Aventure) ;
//   - **araignée des cavernes** : `CaveSpider.doHurtTarget` → Poison 7 s
//     (Normal) / 15 s (Hard), 0 en Easy/Paisible (amplificateur 0), côté
//     joueur via `pending_player_poison_ticks` et côté mob via
//     `MobAttack.poison_ticks` ;
//   - **DragonFireball** : `app::mobs::tick_bosses` applique la physique
//     `AbstractHurlingProjectile` (`power = 0.1`, inertie 0.95, v₀ = 0) et
//     `onHit` → `AreaEffectCloud` (`dragon_fireball_cloud`, rayon 3, 600
//     ticks, HARM II) ;
//   - **mêlée** : attaque au contact (cooldown 20 ticks) + recul
//     `LivingEntity.knockback(0.4)` transmis à l'app par
//     [`Mob::take_pending_knockback`] ;
//   - **portes** : sans chemin, les zombies (hard) cassent la porte qui bloque
//     (`BreakDoorGoal`, 240 ticks) et les villageois/vindicators l'ouvrent
//     (`OpenDoorGoal`) — le pathfinding considère toute porte fermée comme
//     bloquante et une porte ouverte comme franchissable ;
//   - **calmar** : `SquidFleeGoal` (priorité 1) fuit le joueur **dans l'eau**
//     (cible aquatique, vitesse ×3) ;
//   - **mouton** : broute l'herbe (`EatBlockGoal.java:63-129`, 1/1000 par tick,
//     1/50 bébé ; herbe → terre ; le garde `mobGriefing` n'est pas consulté,
//     `Mob::tick` n'a pas accès aux règles — documenté) ;
//   - **poule** : `FloatGoal` priorité 0 (Chicken.java:208) — flotte ;
//   - **poisson** : nage aléatoire en eau (`FishSwimGoal` = `RandomSwimmingGoal`,
//     AbstractFish.java:186-197), cible d'eau à ≤ 10 blocs ±7.
//
// **Pathfinding (P5b)** : `MeleeAttack`, `Wander`, `Tempt`, `Breed`, `Panic`,
// `Avoid`, `FollowParent` et `Swim` suivent un chemin A* (`entity::pathfinding`)
// vers leur cible ; si aucun chemin n'est disponible (budget épuisé, cible
// enfermée, recalcul en cooldown), ils retombent sur la **poursuite directe**
// P5a (`steer_directly`). Les chemins sont recalculés au plus une fois par
// 10 ticks, ou dès que la cible a bougé de plus de 2 blocs ; un mob bloqué
// abandonne son chemin après 40 ticks.
//
// La tête suit le joueur chaque tick quand un but de regard est actif (et à
// l'arrêt, comme le `LookControl` Vanilla), la direction de marche sinon, ou
// la direction tirée par `RandomLookAroundGoal` ; rotation bornée à 30°/tick
// (borne élargie documentée : Vanilla tourne à ~10°/tick, 30°/tick reste
// lisible à 20 Hz).
//
// `Mob::tick` retourne les **dégâts à infliger au joueur** (`Option<f32>`) —
// mêlée (2-3), explosion du creeper (formule Vanilla), contact du slime
// (taille) — que `app::mobs::update_mobs` somme.
//
// Signature étendue par rapport à l'esquisse P5a (`tick(&mut self, world)` ) :
// la cible joueur (`Option<&PlayerPhysics>`) est nécessaire à `LookAtPlayer`,
// `MeleeAttack`, `Stare`, `Swell`, `Avoid`, `Leap`, `SlimeJump` et au tir ;
// `tick_ctx` transporte en plus le **blé en main** (`holding_wheat`, TemptGoal)
// et la **difficulté** (inaccuracy de la flèche, AbstractSkeleton.java:181)
// sans casser `tick` (qui prend la difficulté Normal par défaut).
// Les projectiles produits par le tir sont consommés par l'app via
// [`Mob::take_pending_projectile`] (`app/mobs.rs`).

use cgmath::{InnerSpace, Point3, Vector3};
use mc_anvil::nbt::Tag;

use crate::entity::effect::{ActiveEffect, ActiveEffects};
use crate::inventory::ItemStack;
use crate::minecraft_data::ItemMeta;
use crate::physics::collision::sweep_movement;
use crate::physics::collision::{block_collision_boxes_for_state, block_collision_boxes_for_state_at};
use crate::physics::{self, Aabb, PlayerPhysics, EPSILON};
use crate::render::entity::variants::{
    AxolotlVariant, CatVariant, FoxVariant, HorseArmor, HorseColor, HorseMarking, LlamaColor,
    LlamaDecor, ParrotVariant, RabbitVariant, SheepColor, TropicalFishVariant, VillagerLevel,
    VillagerProfession, VillagerType,
};
use crate::render::entity::{EntityRenderData, EntityVisualData};
use crate::world::chunk::{
    Face, BLOCK_AIR, BLOCK_DIRT, BLOCK_GRASS_BLOCK, BLOCK_GRASS_PLANT, BLOCK_LAVA, BLOCK_WATER,
};
use crate::world::world::World;

pub use super::ai::Goal;
use super::ai::entity_view::{EntityId, EntitySnapshot, EntityView};
use super::ai::targeting::{
    self, HurtBySpec, NearestExtra, NearestSpec, TargetClass, TargetGoal, TargetGoalKind,
    TargetGoalState, TargetPredicate, TargetingAccess, TargetingConditions,
};
use super::ai::{
    self, behaviors, GoalFlags, GoalMeta, GoalRuntime, GoalSelector, Sensing, TargetAlert,
};
use super::breeding;
use super::pathfinding::{Node, PathNavigation};
use super::registry::MobKind;
use super::{rand01, rand_int};

// `entity/projectile.rs` est déclaré **ici** (`#[path]`) car `entity/mod.rs`
// est hors périmètre d'écriture de ce lot (un seul écrivain par fichier) :
// à déplacer en `pub mod projectile;` dans `entity/mod.rs` quand il sera libre
// (le chemin public devient alors `entity::projectile`).
#[path = "projectile.rs"]
pub mod projectile;
use projectile::Projectile;

/// Distance de poursuite par défaut du `MeleeAttackGoal` (blocs) —
/// `Mob.createMobAttributes` `FOLLOW_RANGE` 16 (Mob.java:1072) ; les mobs qui
/// l'écrasent passent par `ai::follow_range` (enderman 64, zombie 35…).
pub const MELEE_FOLLOW_RANGE: f32 = 16.0;
/// Distance par défaut du `LookAtPlayerGoal` (blocs) — 8.0 Vanilla ; les
/// portées par mob passent par `ai::look_at_player_range` (vache 6, renard 24…).
pub const LOOK_AT_PLAYER_RANGE: f32 = 8.0;
/// Cooldown entre deux attaques (ticks) — Vanilla `MeleeAttackGoal.attackInterval`
/// = 20 (MeleeAttackGoal.java:21).
pub const ATTACK_COOLDOWN_TICKS: i32 = 20;
/// Bornes des dégâts au contact (Vanilla : 2-3 en difficulté normale).
pub const ATTACK_DAMAGE_MIN: f32 = 2.0;
pub const ATTACK_DAMAGE_MAX: f32 = 3.0;
/// Multiplicateur de vitesse du `TemptGoal` par défaut (Vanilla 1.25) ; les
/// valeurs par mob passent par `ai::tempt_speed`.
pub const TEMPT_SPEED_MULTIPLIER: f32 = 1.25;
/// Rotation maximale de la tête par tick (degrés) — cf. doc de module.
const HEAD_TURN_PER_TICK: f32 = 30.0;
/// Poussée de nage vers la surface (Vanilla `jumpInLiquid`).
const WATER_UP_PUSH: f32 = 0.04;
const WATER_DRAG: f32 = 0.8;
const WATER_GRAVITY: f32 = 0.08 / 16.0;
/// Frictions horizontales (`LivingEntity.travel`) : sol = friction bloc × 0.91.
const GROUND_FRICTION: f32 = 0.6 * 0.91;
const AIR_FRICTION: f32 = 0.91;
/// Friction de bloc par défaut (`Blocks.STONE.getFriction()` = 0.6) ; le
/// moteur n'a pas de friction par bloc (écart documenté dans
/// `apply_flying_control_physics`).
const DEFAULT_BLOCK_FRICTION: f32 = 0.6;
/// `MoveControl.MIN_SPEED_SQR` = `2.5000003E-7F` (MoveControl.java:15) :
/// seuil de distance² en dessous duquel `FlyingMoveControl` annule `yya/zza`.
const MOVE_CONTROL_MIN_SPEED_SQR: f32 = 2.5000003e-7;
/// Gravité `LivingEntity.travel` (d0 = 0.08, LivingEntity.java:1977).
const LIVING_GRAVITY: f32 = 0.08;
/// Portée horizontale d'errance (`RandomStrollGoal` : ±10 blocs,
/// `RandomStrollGoal.java:481`).
const WANDER_RANGE: f32 = 10.0;
/// Distance minimale d'une cible d'errance (blocs).
const WANDER_MIN: f32 = 4.0;
/// Pause après une errance (ticks) — Vanilla se ré-évalue seul.
const WANDER_PAUSE_MIN: i32 = 20;
const WANDER_PAUSE_SPAN: i32 = 40;
/// Délai maximal pour atteindre une cible d'errance (ticks).
const WANDER_TIMEOUT_TICKS: i32 = 200;
/// Essais de cible atteignable (A*) avant pause (Vanilla `DefaultRandomPos`
/// essaie 10 positions ; 8 suffisent avec le budget A*).
const WANDER_TARGET_TRIES: u32 = 8;
/// Rayon d'attaque : AABB du mob gonflée (Vanilla `MeleeAttackGoal`).
const ATTACK_INFLATE: f32 = 0.5;
/// Fenêtre `lastHurtByMob` (ticks) — `PanicGoal.shouldPanic` réagit tant que
/// le mob a un « dernier attaquant » (`LivingEntity.java:419` : 100 ticks).
pub const PANIC_TICKS: i32 = 100;
/// Colère persistante (`NeutralMob.startPersistentAngerTimer`) : 20-39 s,
/// soit 400-780 ticks (`TimeUtil.rangeOfSeconds(20, 39)`, EnderMan.java:82).
const ANGER_MIN_TICKS: i32 = 400;
const ANGER_SPAN_TICKS: u32 = 380;

// ── Golem de fer — `IronGolem.java` ────────────────────────────────────────
/// `IronGolem.PERSISTENT_ANGER_TIME` : `TimeUtil.rangeOfSeconds(20, 39)` →
/// `UniformInt.sample` = `nextInt(780 − 400 + 1) + 400` (IronGolem.java:53-54).
pub const IRON_GOLEM_ANGER_MIN_TICKS: i32 = 400;
pub const IRON_GOLEM_ANGER_SAMPLE: u32 = 381;
/// `IronGolem.createAttributes` : `ATTACK_DAMAGE` 15 (IronGolem.java:89-95).
pub const IRON_GOLEM_ATTACK_DAMAGE: f32 = 15.0;
/// `IronGolem.IRON_INGOT_HEAL_AMOUNT` = 25 (IronGolem.java:52).
pub const IRON_GOLEM_HEAL_AMOUNT: f32 = 25.0;
/// `IronGolem.doHurtTarget` : `attackAnimationTick = 10` (l. 166).
pub const IRON_GOLEM_ATTACK_ANIMATION_TICKS: i32 = 10;
/// `OfferFlowerGoal.OFFER_TICKS` = 400 (OfferFlowerGoal.java:9), posé via
/// l'événement d'entité 11 (`IronGolem.java:213-217`).
pub const IRON_GOLEM_OFFER_FLOWER_TICKS: i32 = 400;
/// `OfferFlowerGoal.canUse` : `getRandom().nextInt(8000) == 0`
/// (OfferFlowerGoal.java:21).
pub const IRON_GOLEM_OFFER_FLOWER_ODDS: u32 = 8000;
/// `OfferFlowerGoal.OFFER_TARGER_CONTEXT` : portée 6, AABB gonflée de
/// `(6, 2, 6)` (OfferFlowerGoal.java:9, 23-28).
pub const IRON_GOLEM_OFFER_RANGE: f32 = 6.0;
pub const IRON_GOLEM_OFFER_RANGE_Y: f32 = 2.0;
/// `NearestAttackableTargetGoal<Mob>` du golem : `FOLLOW_RANGE` 16 et zone de
/// recherche gonflée de `(16, 4, 16)` (NearestAttackableTargetGoal.java:57-59).
pub const IRON_GOLEM_TARGET_RANGE: f32 = 16.0;
pub const IRON_GOLEM_TARGET_RANGE_Y: f32 = 4.0;
/// `NearestAttackableTargetGoal` cible le monstre toutes les 5 ticks
/// (`randomInterval` 5, IronGolem.java:77).
pub const IRON_GOLEM_TARGET_INTERVAL: i32 = 5;

// ── Golem de neige — `SnowGolem.java` ──────────────────────────────────────
/// `SnowGolem.getStandingEyeHeight` (l. 127-129) : `EYE_HEIGHT = 1.7`.
pub const SNOW_GOLEM_EYE_HEIGHT: f32 = 1.7;
/// `SnowGolem.registerGoals` (l. 53) : `new RangedAttackGoal(this, 1.25D, 20, 10.0F)`.
pub const SNOW_GOLEM_RANGED_SPEED: f32 = 1.25;
pub const SNOW_GOLEM_ATTACK_INTERVAL: i32 = 20;
pub const SNOW_GOLEM_ATTACK_RADIUS: f32 = 10.0;
/// `NearestAttackableTargetGoal<Mob>` du golem (l. 57-59) : `randomInterval`
/// 10, `mustSee = true`, portée `FOLLOW_RANGE` 16, boîte ±(16, 4, 16).
pub const SNOW_GOLEM_TARGET_RANGE: f32 = 16.0;
pub const SNOW_GOLEM_TARGET_RANGE_Y: f32 = 4.0;
pub const SNOW_GOLEM_TARGET_INTERVAL: i32 = 10;

// ── Noyé — `Drowned.java` ──────────────────────────────────────────────────
/// `Drowned.addBehaviourGoals` (l. 72) :
/// `new DrownedTridentAttackGoal(this, 1.0D, 40, 10.0F)`.
pub const DROWNED_RANGED_SPEED: f32 = 1.0;
pub const DROWNED_ATTACK_INTERVAL: i32 = 40;
pub const DROWNED_ATTACK_RADIUS: f32 = 10.0;
/// `Drowned.NAUTILUS_SHELL_CHANCE` = 0.03 (l. 56, 87).
pub const DROWNED_NAUTILUS_SHELL_CHANCE: f32 = 0.03;
/// `Drowned.populateDefaultEquipmentSlots` (l. 142) : `nextFloat() > 0.9`.
pub const DROWNED_EQUIPMENT_CHANCE: f32 = 0.9;
/// `Drowned.populateDefaultEquipmentSlots` (l. 143-144) : `nextInt(16) < 10`.
pub const DROWNED_TRIDENT_CHANCE: i32 = 10;

// ── Lama — `Llama.java` / `TraderLlama.java` ───────────────────────────────
/// `Llama.registerGoals` (l. 121) :
/// `new RangedAttackGoal(this, 1.25D, 40, 20.0F)`.
pub const LLAMA_RANGED_SPEED: f32 = 1.25;
pub const LLAMA_ATTACK_INTERVAL: i32 = 40;
pub const LLAMA_ATTACK_RADIUS: f32 = 20.0;
/// `Llama.getFollowRange` (`createAttributes`, l. 131) : 40.
pub const LLAMA_FOLLOW_RANGE: f32 = 40.0;

// ── Shulker — `Shulker.java` ───────────────────────────────────────────────
/// `ShulkerAttackGoal.tick` (l. 561) : tir quand `distanceToSqr < 400`.
pub const SHULKER_ATTACK_RANGE_SQ: f32 = 400.0;
/// `ShulkerAttackGoal.start` (l. 547) : `attackTime = 20`.
pub const SHULKER_ATTACK_START_TICKS: i32 = 20;
/// `ShulkerAttackGoal.tick` (l. 563) : `20 + rand(10) × 20 / 2`.
pub const SHULKER_ATTACK_COOLDOWN_BASE: i32 = 20;
pub const SHULKER_ATTACK_COOLDOWN_RAND: i32 = 10;
/// `Shulker.setRawPeekAmount(100/30/0)` : pic maximal et pic de `PeekGoal`.
pub const SHULKER_PEEK_OPEN: i32 = 100;
pub const SHULKER_PEEK_IDLE: i32 = 30;
/// `ShulkerPeekGoal.canUse` : `reducedTickDelay(40)` = 20.
pub const SHULKER_PEEK_CAN_USE_DELAY: i32 = 20;
/// `ShulkerShoot` (`ShulkerAttackGoal.tick`, l. 565) : volume 2.0.
pub const SHULKER_SHOOT_VOLUME: f32 = 2.0;

// ── Gardien — `Guardian.java` / `ElderGuardian.java` ───────────────────────
/// `Guardian.getAttackDuration` (l. 118-120) : 80.
pub const GUARDIAN_ATTACK_DURATION: i32 = 80;
/// `ElderGuardian.getAttackDuration` (l. 39-41) : 60.
pub const ELDER_GUARDIAN_ATTACK_DURATION: i32 = 60;
/// `Guardian.createAttributes` (l. 88) : `ATTACK_DAMAGE` 6.
pub const GUARDIAN_ATTACK_DAMAGE: f32 = 6.0;
/// `ElderGuardian.createAttributes` (l. 36) : `ATTACK_DAMAGE` 8.
pub const ELDER_GUARDIAN_ATTACK_DAMAGE: f32 = 8.0;
/// `GuardianAttackGoal.start` (l. 359) : `attackTime = -10`.
pub const GUARDIAN_ATTACK_START_TICKS: i32 = -10;
/// `GuardianAttackSelector` (l. 404) : `distanceToSqr > 9`.
pub const GUARDIAN_ATTACK_MIN_RANGE_SQ: f32 = 9.0;
/// `GuardianAttackGoal.tick` (l. 381-395) : `indirectMagic` `1.0F`
/// (`+ 2` en Hard, `+ 2` pour l'ancien).
pub const GUARDIAN_INDIRECT_MAGIC_BASE: f32 = 1.0;
pub const GUARDIAN_INDIRECT_MAGIC_HARD_BONUS: f32 = 2.0;
pub const GUARDIAN_INDIRECT_MAGIC_ELDER_BONUS: f32 = 2.0;
/// `ElderGuardian.customServerAiStep` (l. 6?-67) : toutes les 1200 ticks,
/// `DIG_SLOWDOWN` amplificateur 2, durée 6000, rayon 50.
pub const ELDER_GUARDIAN_EFFECT_INTERVAL: i32 = 1200;
pub const ELDER_GUARDIAN_EFFECT_RADIUS: f32 = 50.0;
pub const ELDER_GUARDIAN_EFFECT_DURATION: i32 = 6000;
pub const ELDER_GUARDIAN_EFFECT_AMPLIFIER: i32 = 2;
pub const ELDER_GUARDIAN_EFFECT_REFRESH: i32 = 1200;

// ── Araignée des cavernes — `CaveSpider.java` ──────────────────────────────
/// `CaveSpider.doHurtTarget` (l. 34-43) : Poison 7 s (Normal) / 15 s (Hard).
pub const CAVE_SPIDER_POISON_SECONDS_NORMAL: i32 = 7;
pub const CAVE_SPIDER_POISON_SECONDS_HARD: i32 = 15;

// ── Golem de neige — fonte et traînée (`SnowGolem.aiStep`) ─────────────────
/// `SnowGolem.aiStep` (l. 84-116) : fonte `onFire` 1,0 / tick dans les biomes
/// du tag `#minecraft:snow_golem_melts`.
pub const SNOW_GOLEM_MELT_DAMAGE: f32 = 1.0;
/// `SnowGolem.aiStep` : 4 tentatives de pose de neige aux coins ±0,25.
pub const SNOW_GOLEM_SNOW_TRAIL_OFFSET: f32 = 0.25;
/// `#minecraft:snow_golem_melts` (1.20.1, `BiomeTagsProvider.java:88`,
/// `minecraft_data_json/worldgen/tags/worldgen/biome/snow_golem_melts.json`).
pub const SNOW_GOLEM_MELTS_BIOMES: [&str; 12] = [
    "minecraft:badlands",
    "minecraft:basalt_deltas",
    "minecraft:crimson_forest",
    "minecraft:desert",
    "minecraft:eroded_badlands",
    "minecraft:nether_wastes",
    "minecraft:savanna",
    "minecraft:savanna_plateau",
    "minecraft:soul_sand_valley",
    "minecraft:warped_forest",
    "minecraft:windswept_savanna",
    "minecraft:wooded_badlands",
];
/// Écarts restants côté shulker : l'AABB/poussée de `onPeekAmountChange` et
/// les `GameEvent.CONTAINER_OPEN/CLOSE/TELEPORT` ne sont pas modélisés ; la
/// téléportation/duplication de `hurt` est différée d'un tick (le `hurt` n'a
/// pas accès au monde) ; le clonage ne copie pas la couleur (non portée par
/// `Mob`). L'immunité aux flèches fermé est portée par `Mob::hurt_from_arrow`.
/// `IronGolem.Crackiness` : fractions 1.0/0.75/0.5/0.25 (l. 300-330) ; le son
/// `entity.iron_golem.damage` est joué quand la classe change (`hurt`, l. 191).
pub const IRON_GOLEM_CRACK_STEPS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
/// `LivingEntity.hurtDuration` / `hurtTime` : 10 ticks (`LivingEntity.java:1090`,
/// `handleDamageEvent` l. 1524). Durée du flash rouge de dégâts.
pub const HURT_DURATION: i32 = 10;
/// `LivingEntity.tickDeath` : retrait à `deathTime >= 20` (LivingEntity.java:540).
pub const DEATH_TICKS: i32 = 20;
/// Mèche du creeper : `maxSwell` = 30 ticks = 1.5 s (Creeper.java:50).
pub const CREEPER_MAX_SWELL: i32 = 30;
/// Rayon de l'explosion du creeper (blocs) — `explosionRadius` (Creeper.java:51).
pub const CREEPER_EXPLOSION_RADIUS: f32 = 3.0;
/// Distance d'allumage de la mèche : cible à moins de 3 blocs (`d² < 9`,
/// SwellGoal.java:21).
const CREEPER_ENGAGE_SQ: f32 = 9.0;
/// Distance de désamorçage : cible à plus de 7 blocs (`d² > 49`,
/// SwellGoal.java:40).
const CREEPER_DISENGAGE_SQ: f32 = 49.0;

// ── Phantom — `Phantom.java` ───────────────────────────────────────────────
/// `Phantom.FLAP_DEGREES_PER_TICK` = 7.448451 (Phantom.java:44).
pub const PHANTOM_FLAP_DEGREES_PER_TICK: f32 = 7.448451;
/// `Phantom.TICKS_PER_FLAP` = `ceil(24.166098)` = 25 (Phantom.java:45).
pub const PHANTOM_TICKS_PER_FLAP: i32 = 25;
/// `PhantomAttackPlayerTargetGoal.attackTargeting` : portée 64
/// (Phantom.java:214).
pub const PHANTOM_TARGET_RANGE: f32 = 64.0;
/// `PhantomAttackPlayerTargetGoal` : `reducedTickDelay(60)` = 30 ticks entre
/// deux scans (Phantom.java:222).
pub const PHANTOM_SCAN_INTERVAL: i32 = 30;
/// `PhantomAttackStrategyGoal` : `reducedTickDelay(10)` = 5 ticks avant le
/// premier swoop (Phantom.java:254).
pub const PHANTOM_FIRST_SWEEP_TICKS: i32 = 5;
/// `PhantomSweepAttackGoal` : le son de morsure est l'événement de niveau 1039
/// (Phantom.java:482) ; la recherche de chat est espacée de 20 ticks
/// (Phantom.java:425).
pub const PHANTOM_CAT_SEARCH_TICKS: i32 = 20;
/// `Phantom.getDimensions` : largeur `0.9 + 0.2 × taille`
/// (Phantom.java:197-202).
pub const PHANTOM_WIDTH_PER_SIZE: f32 = 0.2;
/// `Phantom.updatePhantomSizeInfo` : `ATTACK_DAMAGE = 6 + taille`
/// (Phantom.java:84).
pub const PHANTOM_ATTACK_DAMAGE_BASE: f32 = 6.0;
/// `Phantom` brûle au soleil : `setSecondsOnFire(8)` = 160 ticks
/// (`Entity.setSecondsOnFire`, Entity.java:524 ; `Phantom.aiStep`, l. 131-133).
pub const PHANTOM_SUN_FIRE_TICKS: i32 = 160;
/// `Mob.isSunBurnTick` : `random.nextFloat() * 30 < (f - 0.4) * 2`
/// (Mob.java:1404-1415), avec `f = 1.0` en plein ciel de jour.
pub const SUN_BURN_SCALE: f32 = 30.0;
/// `Phantom.PhantomCircleAroundAnchorGoal` (Phantom.java:296-355).
pub const PHANTOM_CIRCLE_DISTANCE_MIN: f32 = 5.0;
pub const PHANTOM_CIRCLE_DISTANCE_SPAN: f32 = 10.0;
pub const PHANTOM_CIRCLE_HEIGHT_MIN: f32 = -4.0;
pub const PHANTOM_CIRCLE_HEIGHT_SPAN: f32 = 9.0;
pub const PHANTOM_CIRCLE_STEP_DEGREES: f32 = 15.0;
/// `PhantomMoveTargetGoal.touchingTarget` : `distanceToSqr < 4.0`
/// (Phantom.java:419-421).
pub const PHANTOM_TOUCHING_SQ: f32 = 4.0;

// ── Abeille — `Bee.java` ───────────────────────────────────────────────────
/// `Bee.FLAP_DEGREES_PER_TICK` = 120.32113 (Bee.java:92).
pub const BEE_FLAP_DEGREES_PER_TICK: f32 = 120.32113;
/// `Bee.TICKS_PER_FLAP` = `ceil(1.4959966)` = 2 (Bee.java:93).
pub const BEE_TICKS_PER_FLAP: i32 = 2;
/// `Bee.STING_DEATH_COUNTDOWN` = 1200 ticks (Bee.java:99).
pub const BEE_STING_DEATH_COUNTDOWN: i32 = 1200;
/// `Bee.TICKS_BEFORE_GOING_TO_KNOWN_FLOWER` = 2400 (Bee.java:100).
pub const BEE_TICKS_BEFORE_KNOWN_FLOWER: i32 = 2400;
/// `Bee.TICKS_WITHOUT_NECTAR_BEFORE_GOING_HOME` = 3600 (Bee.java:101).
pub const BEE_TICKS_WITHOUT_NECTAR: i32 = 3600;
/// `Bee.MIN_ATTACK_DIST` = 4 (Bee.java:102).
pub const BEE_MIN_ATTACK_DIST_SQ: f32 = 4.0;
/// `Bee.MAX_CROPS_GROWABLE` = 10 (Bee.java:103).
pub const BEE_MAX_CROPS_GROWN: i32 = 10;
/// `Bee.POISON_SECONDS_NORMAL` = 10, `POISON_SECONDS_HARD` = 18
/// (Bee.java:104-105) : `i * 20` ticks de Poison (Bee.java:226-233).
pub const BEE_POISON_SECONDS_NORMAL: i32 = 10;
pub const BEE_POISON_SECONDS_HARD: i32 = 18;
/// `Bee.TOO_FAR_DISTANCE` = 32 (Bee.java:106).
pub const BEE_TOO_FAR_DISTANCE: f32 = 32.0;
/// `Bee.HIVE_CLOSE_ENOUGH_DISTANCE` = 2 (Bee.java:107).
pub const BEE_HIVE_CLOSE_DISTANCE: f32 = 2.0;
/// `Bee.PATHFIND_TO_HIVE_WHEN_CLOSER_THAN` = 16 (Bee.java:108).
pub const BEE_HIVE_NAV_DISTANCE: f32 = 16.0;
/// `Bee.HIVE_SEARCH_DISTANCE` = 20 (Bee.java:109).
pub const BEE_HIVE_SEARCH_DISTANCE: f64 = 20.0;
/// `Bee.COOLDOWN_BEFORE_LOCATING_NEW_HIVE` = 200 (Bee.java:126).
pub const BEE_HIVE_COOLDOWN: i32 = 200;
/// `Bee.COOLDOWN_BEFORE_LOCATING_NEW_FLOWER` = 200 (Bee.java:128) et
/// `nextInt(20, 60)` au départ (Bee.java:129).
pub const BEE_FLOWER_COOLDOWN: i32 = 200;
/// `BeePollinateGoal` : durée minimale de pollinisation réussie 400 ticks,
/// butin maximum 600, son tous les 60 ticks réussis (Bee.java:997-1024).
pub const BEE_POLLINATE_MIN_TICKS: i32 = 400;
pub const BEE_POLLINATE_MAX_TICKS: i32 = 600;
pub const BEE_POLLINATE_SOUND_INTERVAL: i32 = 60;
/// `BeePollinateGoal.findNearestBlock(..., 5.0D)` (Bee.java:1155-1157).
pub const BEE_FLOWER_SEARCH: i32 = 5;
/// `BeeGrowCropGoal.GROW_CHANCE` = 30 (Bee.java:871).
pub const BEE_GROW_CHANCE: i32 = 30;
/// `BeehiveBlockEntity.MIN_TICKS_BEFORE_REENTERING_HIVE` = 400
/// (BeehiveBlockEntity.java:39).
pub const BEE_REENTER_HIVE_COOLDOWN: i32 = 400;
/// `BeehiveBlockEntity.MAX_OCCUPANTS` = 3 (BeehiveBlockEntity.java:38).
pub const BEEHIVE_MAX_OCCUPANTS: usize = 3;
/// `BeehiveBlockEntity.MIN_OCCUPATION_TICKS_NECTAR` = 2400 et
/// `_NECTARLESS` = 600 (BeehiveBlockEntity.java:40-41).
pub const BEEHIVE_MIN_OCCUPATION_NECTAR: i32 = 2400;
pub const BEEHIVE_MIN_OCCUPATION_NECTARLESS: i32 = 600;
/// `BeehiveBlock.MAX_HONEY_LEVELS` = 5 (BeehiveBlock.java:58).
pub const BEEHIVE_MAX_HONEY: u8 = 5;
/// `BeehiveBlock.angerNearbyBees` : AABB `inflate(8, 6, 8)`
/// (BeehiveBlock.java:89-91).
pub const BEEHIVE_ANGER_RADIUS_XZ: f32 = 8.0;
pub const BEEHIVE_ANGER_RADIUS_Y: f32 = 6.0;

/// Phase d'attaque du Phantom (`Phantom.AttackPhase`, Phantom.java:208-211).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhantomPhase {
    Circle,
    Swoop,
}

/// État serveur de la chauve-souris (`Bat.java`) : repos et cible de vol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatState {
    /// `Bat.isResting()` (`DATA_ID_FLAGS & 1`, Bat.java:61, 100-107).
    pub resting: bool,
    /// `Bat.targetPosition` (Bat.java:66) : bloc visé en vol (coordonnées
    /// monde du coin inférieur, `BlockPos` Vanilla).
    pub target_position: Option<Vector3<f32>>,
}

impl Default for BatState {
    fn default() -> Self {
        // `Bat` constructeur l. 73-75 : côté serveur `setResting(true)`.
        Self {
            resting: true,
            target_position: None,
        }
    }
}

/// `FlyingMoveControl` (FlyingMoveControl.java) : contrôle de déplacement
/// aérien des mobs qui ne sont pas des `FlyingMob` (perroquet `(10, false)`,
/// abeille `(20, true)`, wither `(10, false)`). Les champs `move_to`,
/// `wanted`, `speed_modifier`, `yya`, `zza` et `speed` reprennent les champs
/// de `MoveControl` + `FlyingMoveControl`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyingMoveControl {
    /// `FlyingMoveControl.maxTurn` : 10 pour le perroquet et le wither,
    /// 20 pour l'abeille.
    pub max_turn: i32,
    /// `FlyingMoveControl.hoversInPlace` : maintien en vol à l'arrêt. `true`
    /// pour l'abeille, `false` pour le perroquet et le wither (qui retombent
    /// quand ils n'ont plus de destination).
    pub hovers_in_place: bool,
    /// `MoveControl.operation == Operation.MOVE_TO`.
    pub move_to: bool,
    /// `MoveControl.wantedX/Y/Z` (`setWantedPosition`).
    pub wanted: Vector3<f32>,
    /// `MoveControl.speedModifier` (multiplicateur de vitesse des buts, p.ex.
    /// 1.0 pour `RandomStrollGoal`, 1.25 pour `PanicGoal`).
    pub speed_modifier: f32,
    /// `Mob.yya` posé par `FlyingMoveControl.tick` (`±f1` selon `dy`).
    pub yya: f32,
    /// `Mob.zza` posé par `Mob.setSpeed(f1)` (vitesse avant, `f1`).
    pub zza: f32,
    /// Dernière vitesse calculée `f1 = speedModifier × (onGround ?
    /// MOVEMENT_SPEED : FLYING_SPEED)` (FlyingMoveControl.java:29-33).
    pub speed: f32,
}

impl FlyingMoveControl {
    pub const fn new(max_turn: i32, hovers_in_place: bool) -> Self {
        Self {
            max_turn,
            hovers_in_place,
            move_to: false,
            wanted: Vector3::new(0.0, 0.0, 0.0),
            speed_modifier: 1.0,
            yya: 0.0,
            zza: 0.0,
            speed: 0.0,
        }
    }

    /// `MoveControl.hasWanted()` : `operation == MOVE_TO`.
    pub fn has_wanted(&self) -> bool {
        self.move_to
    }

    /// `MoveControl.setWantedPosition(x, y, z, speedModifier)`.
    pub fn set_wanted_position(&mut self, x: f32, y: f32, z: f32, speed_modifier: f32) {
        self.wanted = Vector3::new(x, y, z);
        self.speed_modifier = speed_modifier;
        self.move_to = true;
    }
}

/// État serveur du Phantom (`Phantom.java`) : ancre de vol, cible de
/// déplacement, phase d'attaque et paramètres du cercle.
#[derive(Clone, Debug)]
pub struct PhantomState {
    /// `ID_SIZE` (0..=64, Phantom.java:78-80).
    pub size: i32,
    /// `anchorPoint` (BlockPos, Phantom.java:48) — centre du cercle.
    pub anchor: Vector3<f32>,
    /// `moveTargetPoint` (Phantom.java:47).
    pub move_target: Vector3<f32>,
    /// `attackPhase` (Phantom.java:49).
    pub phase: PhantomPhase,
    /// `Phantom.getTarget() != null` (joueur à portée de scan).
    pub has_target: bool,
    /// `PhantomAttackStrategyGoal.nextSweepTick` (Phantom.java:246).
    pub next_sweep_ticks: i32,
    /// `PhantomAttackPlayerTargetGoal.nextScanTick` (Phantom.java:215).
    pub scan_ticks: i32,
    /// `PhantomCircleAroundAnchorGoal` (Phantom.java:297-300).
    pub circle_angle: f32,
    pub circle_distance: f32,
    pub circle_height: f32,
    pub clockwise: f32,
    /// `PhantomSweepAttackGoal.catSearchTick`/`isScaredOfCat`
    /// (Phantom.java:426-427).
    pub cat_search_tick: i32,
    pub scared_of_cat: bool,
    /// `PhantomMoveControl.speed` (Phantom.java:367) : 0.1 → 1.8.
    pub speed: f32,
    /// Ticks de feu restants (`Entity.remainingFireTicks`) : le Phantom brûle
    /// au soleil (`Phantom.aiStep`, Phantom.java:131-133).
    pub fire_ticks: i32,
    /// Sons du tick (`entity.phantom.swoop`, `entity.phantom.flap`).
    pub pending_sounds: Vec<(&'static str, f32)>,
}

impl PhantomState {
    pub fn new(position: Vector3<f32>, rng: &mut u32) -> Self {
        // `Phantom.finalizeSpawn` : `anchorPoint = blockPosition().above(5)`,
        // `setPhantomSize(0)` (Phantom.java:142-146).
        let anchor = Vector3::new(position.x, position.y + 5.0, position.z);
        let mut state = Self {
            size: 0,
            anchor,
            move_target: anchor,
            phase: PhantomPhase::Circle,
            has_target: false,
            next_sweep_ticks: 0,
            scan_ticks: PHANTOM_SCAN_INTERVAL,
            circle_angle: 0.0,
            circle_distance: PHANTOM_CIRCLE_DISTANCE_MIN,
            circle_height: PHANTOM_CIRCLE_HEIGHT_MIN,
            clockwise: 1.0,
            cat_search_tick: 0,
            scared_of_cat: false,
            speed: 0.1,
            fire_ticks: 0,
            pending_sounds: Vec::new(),
        };
        state.start_circle(rng);
        state
    }

    /// `PhantomCircleAroundAnchorGoal.start` (Phantom.java:306-311).
    pub fn start_circle(&mut self, rng: &mut u32) {
        self.circle_distance = PHANTOM_CIRCLE_DISTANCE_MIN + rand01(rng) * PHANTOM_CIRCLE_DISTANCE_SPAN;
        self.circle_height = PHANTOM_CIRCLE_HEIGHT_MIN + rand01(rng) * PHANTOM_CIRCLE_HEIGHT_SPAN;
        self.clockwise = if rand01(rng) < 0.5 { -1.0 } else { 1.0 };
        self.select_next_point();
    }

    /// `PhantomCircleAroundAnchorGoal.selectNext` (Phantom.java:347-354).
    pub fn select_next_point(&mut self) {
        self.circle_angle += self.clockwise * PHANTOM_CIRCLE_STEP_DEGREES.to_radians();
        self.move_target = Vector3::new(
            self.anchor.x + self.circle_distance * self.circle_angle.cos(),
            self.anchor.y - 4.0 + self.circle_height,
            self.anchor.z + self.circle_distance * self.circle_angle.sin(),
        );
    }

    /// `Phantom.getPhantomSize` (Phantom.java:87-89).
    pub fn dimension_factor(&self) -> f32 {
        let base = MobKind::Phantom.width();
        (base + PHANTOM_WIDTH_PER_SIZE * self.size as f32) / base
    }

    /// `Phantom.updatePhantomSizeInfo` : dégâts `6 + taille`
    /// (Phantom.java:84).
    pub fn attack_damage(&self) -> f32 {
        PHANTOM_ATTACK_DAMAGE_BASE + self.size as f32
    }
}

/// État serveur de l'abeille (`Bee.java`) : nectar, ruche/fleur mémorisées,
/// pollinisation, piqûre et compteurs de retour.
#[derive(Clone, Debug)]
pub struct BeeState {
    /// `FLAG_HAS_NECTAR` (Bee.java:98, 480-490).
    pub has_nectar: bool,
    /// `FLAG_HAS_STUNG` (Bee.java:97, 492-498).
    pub has_stung: bool,
    /// `ticksWithoutNectarSinceExitingHive` (Bee.java:123).
    pub ticks_without_nectar: i32,
    /// `stayOutOfHiveCountdown` (Bee.java:124).
    pub stay_out_of_hive: i32,
    /// `numCropsGrownSincePollination` (Bee.java:125).
    pub crops_grown: i32,
    /// `savedFlowerPos` (Bee.java:131).
    pub saved_flower_pos: Option<(i32, i32, i32)>,
    /// `hivePos` (Bee.java:133).
    pub hive_pos: Option<(i32, i32, i32)>,
    /// `remainingCooldownBeforeLocatingNewHive` (Bee.java:127).
    pub cooldown_hive: i32,
    /// `remainingCooldownBeforeLocatingNewFlower` (Bee.java:129).
    pub cooldown_flower: i32,
    /// `BeePollinateGoal.pollinating` (Bee.java:1020).
    pub pollinating: bool,
    /// `pollinatingTicks` (Bee.java:1023).
    pub pollinating_ticks: i32,
    /// `successfulPollinatingTicks` (Bee.java:1018).
    pub successful_pollinating_ticks: i32,
    /// `lastSoundPlayedTick` (Bee.java:1019).
    pub last_pollinate_sound_tick: i32,
    /// `hoverPos` (Bee.java:1022).
    pub hover_pos: Option<Vector3<f32>>,
    /// `timeSinceSting` (Bee.java:122).
    pub time_since_sting: i32,
    /// `underWaterTicks` (Bee.java:137) : noyade après 20 ticks.
    pub under_water_ticks: i32,
    /// `rollAmount`/`rollAmountO` (Bee.java:120-121).
    pub roll: f32,
    pub roll_old: f32,
    /// Ruche atteinte pendant ce tick : l'app retire l'abeille et l'ajoute à
    /// la ruche (`BeeEnterHiveGoal.start`, Bee.java:701-707).
    pub entered_hive: Option<(i32, i32, i32)>,
    /// Cible d'errance (`BeeWanderGoal`, Bee.java:1180-1216).
    pub wander_target: Option<Vector3<f32>>,
    /// Sons du tick (`entity.bee.pollinate`, `entity.bee.sting`).
    pub pending_sounds: Vec<(&'static str, f32)>,
    /// Une piqûre a eu lieu ce tick (Poison à appliquer au joueur par l'app,
    /// `Bee.doHurtTarget`, Bee.java:219-242).
    pub stung_this_tick: bool,
}

impl BeeState {
    pub fn new(rng: &mut u32) -> Self {
        Self {
            has_nectar: false,
            has_stung: false,
            ticks_without_nectar: 0,
            stay_out_of_hive: 0,
            crops_grown: 0,
            saved_flower_pos: None,
            hive_pos: None,
            cooldown_hive: 0,
            // `Mth.nextInt(random, 20, 60)` (Bee.java:129).
            cooldown_flower: 20 + rand_int(rng, 40) as i32,
            pollinating: false,
            pollinating_ticks: 0,
            successful_pollinating_ticks: 0,
            last_pollinate_sound_tick: 0,
            hover_pos: None,
            time_since_sting: 0,
            under_water_ticks: 0,
            roll: 0.0,
            roll_old: 0.0,
            entered_hive: None,
            wander_target: None,
            pending_sounds: Vec::new(),
            stung_this_tick: false,
        }
    }

    /// `Bee.isTiredOfLookingForNectar` (Bee.java:309-311).
    pub fn tired_of_nectar(&self) -> bool {
        self.ticks_without_nectar > BEE_TICKS_WITHOUT_NECTAR
    }
}

/// `NbtUtils.writeBlockPos` : compound `{X, Y, Z}`.
fn block_pos_tag(pos: (i32, i32, i32)) -> Tag {
    Tag::Compound(vec![
        ("X".to_string(), Tag::Int(pos.0)),
        ("Y".to_string(), Tag::Int(pos.1)),
        ("Z".to_string(), Tag::Int(pos.2)),
    ])
}

/// `NbtUtils.readBlockPos` : compound `{X, Y, Z}` (absent → `None`).
fn read_block_pos_tag(tag: Option<&Tag>) -> Option<(i32, i32, i32)> {
    let tag = tag?;
    Some((
        tag.get("X").and_then(|t| t.as_i32())?,
        tag.get("Y").and_then(|t| t.as_i32())?,
        tag.get("Z").and_then(|t| t.as_i32())?,
    ))
}

/// `BlockTags.FLOWERS` (1.20.1), approché par les blocs présents au registre.
pub fn is_flower_block(id: u16) -> bool {
    let name = crate::minecraft_data::block_name(id);
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        name,
        "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "wither_rose"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "torchflower"
            | "flowering_azalea"
            | "flowering_azalea_leaves"
            | "mangrove_propagule"
            | "cherry_leaves"
            | "pink_petals"
            | "spore_blossom"
    )
}

/// Recherche de fleur de `BeePollinateGoal.findNearestBlock` (Bee.java:1155-1177) :
/// spirale autour de l'abeille, rayon `5`, y de `-1` à `+3`.
fn find_nearby_flower(world: &World, position: Vector3<f32>, rng: &mut u32) -> Option<(i32, i32, i32)> {
    let bx = position.x.floor() as i32;
    let by = position.y.floor() as i32;
    let bz = position.z.floor() as i32;
    // Ordre de Vanilla : i (y) puis j (rayon) puis k/l (x/z), en spirale.
    for i in 0..=BEE_FLOWER_SEARCH {
        let y = by + i - 1;
        for j in 0..BEE_FLOWER_SEARCH {
            for k in -j..=j {
                for l in -j..=j {
                    let x = bx + k;
                    let z = bz + l;
                    if is_flower_block(world.get_block_world(x, y, z)) {
                        // `BeePollinateGoal.findNearbyFlower` retourne le
                        // premier bloc de la spirale ; l'aléa n'intervient
                        // qu'en cas d'égalité de distance (non représentable
                        // ici). `rng` reste consommé pour déterminisme.
                        let _ = rand01(rng);
                        return Some((x, y, z));
                    }
                }
            }
        }
    }
    None
}


/// Distance horizontale et verticale (blocs) d'une abeille à une position de
/// bloc (`BlockPos.closerThan` approx. par la distance euclidienne).
fn bee_pos_distance(position: Vector3<f32>, pos: (i32, i32, i32)) -> f32 {
    let d = Vector3::new(
        position.x - (pos.0 as f32 + 0.5),
        position.y - (pos.1 as f32 + 0.5),
        position.z - (pos.2 as f32 + 0.5),
    );
    d.magnitude()
}

/// Errance de l'abeille (`BeeWanderGoal`, Bee.java:1180-1216) : `findPos`
/// (`HoverRandomPos` 8/7/π⁄2/3/1 puis `AirAndWaterRandomPos` 8/4/-2) vers la
/// ruche si elle est valide et à plus de 22 blocs, sinon dans l'axe du regard.
/// La cible est conservée jusqu'à son atteinte (< 1.5 bloc) ou re-tirée
/// 1/10 tick (approximation de `canUse`/`start`).
fn bee_wander_target_update(
    position: Vector3<f32>,
    yaw: f32,
    hive_pos: Option<(i32, i32, i32)>,
    bee: &mut BeeState,
    world: &World,
    rng: &mut u32,
) -> Option<Vector3<f32>> {
    let reached = bee
        .wander_target
        .map(|t| (position - t).magnitude() < 1.5)
        .unwrap_or(true);
    if reached || rand_int(rng, 10) == 0 {
        let hive_dir = hive_pos.and_then(|h| {
            let center = Vector3::new(h.0 as f32 + 0.5, h.1 as f32 + 0.5, h.2 as f32 + 0.5);
            let d = center - position;
            (d.magnitude() > 22.0).then_some(d)
        });
        bee.wander_target =
            behaviors::bee_wander_target(world, position, yaw, hive_dir, rng);
    }
    bee.wander_target
}
/// `EatBlockGoal` : `eatAnimationTick = adjustedTickDelay(40)` ; le but ne
/// demande pas de tick par tick → `reducedTickDelay(40)` = 20 ticks **de
/// but**, soit 40 ticks de monde à la cadence Vanilla 1 tick de sélecteur / 2
/// ticks de monde (Goal.java:45-51, EatBlockGoal.java:63, 89).
const EAT_ANIMATION_TICKS: i32 = 20;
// Tick de consommation : `adjustedTickDelay(4)` = 2 (EatBlockGoal.java:108),
// calculé via `Goal::EatBlock.requires_update_every_tick()` dans `run_eat`.
/// Aggro au regard : `aggroTime` 5 ticks (`adjustedTickDelay(5)`,
/// EnderMan.java:486).
const ENDERMAN_AGGRO_TICKS: i32 = 5;
/// Distance de figeage/aggro au regard : `d² > 256` refuse (16 blocs,
/// EnderMan.java:396).
const ENDERMAN_STARE_RANGE_SQ: f32 = 256.0;
/// Téléportation de fuite quand le joueur fixe l'enderman à moins de 4 blocs
/// (`d² < 16`, EnderMan.java:518).
const ENDERMAN_CLOSE_TELEPORT_SQ: f32 = 16.0;
/// Délai de re-téléportation vers la cible : 30 ticks de monde
/// (`adjustedTickDelay(30)`, EnderMan.java:524 ; le tick du but n'exige pas
/// de tick par tick → 15 ticks de sélecteur à cadence 1/2).
const ENDERMAN_TELEPORT_TICKS: i32 = 30;
/// `EnderMan.DELAY_BETWEEN_CREEPY_STARE_SOUND` = 400 ticks (EnderMan.java:75).
pub const ENDERMAN_STARE_SOUND_INTERVAL: i32 = 400;
/// `EnderMan.MIN_DEAGGRESSION_TIME` = 600 ticks (EnderMan.java:76) : délai
/// minimal entre le ciblage et la téléportation au soleil.
pub const ENDERMAN_MIN_DEAGGRESSION_TIME: i32 = 600;
/// `EnderMan.customServerAiStep` : `random.nextFloat() * 30 < (f - 0.4) * 2`
/// (EnderMan.java:240).
const ENDERMAN_SUN_TELEPORT_SCALE: f32 = 30.0;
/// `EnderMan.hurt` : 64 tentatives de `teleport()` sur dégât de projectile
/// (EnderMan.java:348-352).
const ENDERMAN_PROJECTILE_TELEPORT_TRIES: u8 = 64;
/// `EnderMan.EndermanTakeBlockGoal` : 1 chance sur `reducedTickDelay(20)` = 10
/// par tick (EnderMan.java:557).
const ENDERMAN_TAKE_BLOCK_DELAY: u32 = 10;
/// `EnderMan.EndermanLeaveBlockGoal` : 1 chance sur `reducedTickDelay(2000)`
/// = 1000 par tick (EnderMan.java:425).
const ENDERMAN_LEAVE_BLOCK_DELAY: u32 = 1000;

// ── Piglin — `PiglinAi.java` ────────────────────────────────────────────────
/// `PiglinAi.PLAYER_ANGER_RANGE` = 16 blocs (PiglinAi.java:80).
pub const PIGLIN_PLAYER_ANGER_RANGE: f32 = 16.0;
/// `PiglinAi.ANGER_DURATION` = 600 ticks (PiglinAi.java:81).
pub const PIGLIN_ANGER_DURATION: i32 = 600;
/// `PiglinAi.ADMIRE_DURATION` = 120 ticks (PiglinAi.java:82).
pub const PIGLIN_ADMIRE_DURATION: i32 = 120;
/// `PiglinAi.HIT_BY_PLAYER_MEMORY_TIMEOUT` = 400 ticks (PiglinAi.java:89) :
/// `ADMIRING_DISABLED`.
pub const PIGLIN_ADMIRING_DISABLED_TICKS: i32 = 400;
/// `PiglinAi.CELEBRATION_TIME` = 300 ticks (PiglinAi.java:86).
pub const PIGLIN_CELEBRATION_TIME: i32 = 300;
/// `PiglinAi.PROBABILITY_OF_CELEBRATION_DANCE` = 0.1 (PiglinAi.java:105).
pub const PIGLIN_DANCE_CHANCE: f32 = 0.1;
/// `PiglinAi.BARTERING_ITEM` = `Items.GOLD_INGOT` (PiglinAi.java:79).
pub const PIGLIN_BARTERING_ITEM: &str = "gold_ingot";
/// `Piglin.PROBABILITY_OF_SPAWNING_AS_BABY` = 0.2 (Piglin.java:70).
pub const PIGLIN_BABY_SPAWN_CHANCE: f32 = 0.2;
/// `Piglin.CHANCE_OF_WEARING_EACH_ARMOUR_ITEM` = 0.1 (Piglin.java:68).
pub const PIGLIN_ARMOR_CHANCE: f32 = 0.1;
/// Table de troc Vanilla (`BuiltInLootTables.PIGLIN_BARTERING`,
/// `minecraft_data_json/loot_tables/gameplay/piglin_bartering.json`).
pub const PIGLIN_BARTERING_TABLE: &str = "gameplay/piglin_bartering";
/// `Piglin.ATTACK_DAMAGE` = 5 (Piglin.java:66) ; `PiglinAi.MELEE_ATTACK_COOLDOWN`
/// = 20 ticks (PiglinAi.java:94).
pub const PIGLIN_ATTACK_DAMAGE: f32 = 5.0;
pub const PIGLIN_MELEE_ATTACK_COOLDOWN: i32 = 20;
/// `PiglinAi.TIME_BETWEEN_HUNTS` = `TimeUtil.rangeOfSeconds(30, 120)`
/// (PiglinAi.java:87) : `HUNTED_RECENTLY` dure 600..=2400 ticks.
pub const PIGLIN_HUNT_COOLDOWN_MIN: i32 = 600;
pub const PIGLIN_HUNT_COOLDOWN_SAMPLE: i32 = 1801;
/// `PiglinAi.AVOID_ZOMBIFIED_DURATION` = 5..7 s (PiglinAi.java:103) et
/// `RETREAT_DURATION` = 5..20 s (PiglinAi.java:93).
pub const PIGLIN_AVOID_ZOMBIFIED_MIN: i32 = 100;
pub const PIGLIN_AVOID_ZOMBIFIED_SAMPLE: i32 = 41;
pub const PIGLIN_RETREAT_MIN: i32 = 100;
pub const PIGLIN_RETREAT_SAMPLE: i32 = 301;
/// `PiglinAi.DESIRED_DISTANCE_FROM_ZOMBIFIED` = 6 blocs (PiglinAi.java:102),
/// `DESIRED_DISTANCE_FROM_ENTITY_WHEN_AVOIDING` = 12 (l. 96) ; la fuite cible
/// `LandRandomPos.getPosAway(..., 16, 7, ...)` (`SetWalkTargetAwayFrom`,
/// l. 45) et `SPEED_MULTIPLIER_WHEN_RETREATING` = 1.0 (l. 107).
pub const PIGLIN_ZOMBIFIED_DISTANCE: f32 = 6.0;
pub const PIGLIN_AVOID_DISTANCE: f32 = 12.0;
pub const PIGLIN_AVOID_RANGE: f32 = 16.0;
pub const PIGLIN_AVOID_VERTICAL: i32 = 7;
/// `PiglinAi.babySometimesRideBabyHoglin` : `RIDE_START_INTERVAL` = 10..40 s
/// (l. 91) et `RIDE_DURATION` = 10..30 s (l. 92) ; `MAX_WALK_DISTANCE_TO_START_RIDING`
/// = 8 (l. 90), `Mount.create(0.8F)` (l. 162).
pub const PIGLIN_RIDE_START_MIN: i32 = 200;
pub const PIGLIN_RIDE_START_SAMPLE: i32 = 601;
pub const PIGLIN_RIDE_DURATION_MIN: i32 = 200;
pub const PIGLIN_RIDE_DURATION_SAMPLE: i32 = 401;
pub const PIGLIN_RIDE_DISTANCE: f32 = 8.0;
pub const PIGLIN_RIDE_SPEED: f32 = 0.8;
/// `PiglinAi.ATE_RECENTLY` = `EAT_COOLDOWN` 200 ticks (PiglinAi.java:95).
pub const PIGLIN_EAT_COOLDOWN: i32 = 200;
/// `Piglin.InventoryCarrier` : `SimpleContainer(8)` (Piglin.java:73).
pub const PIGLIN_INVENTORY_SIZE: usize = 8;
/// `CrossbowAttack` : `CrossbowItem.getChargeDuration` = 25 ticks sans Quick
/// Charge (CrossbowItem.java:314-317), puis `attackDelay = 20 + nextInt(20)`
/// (CrossbowAttack.java:66). `CrossbowItem.DEFAULT_RANGE` = 8 (l. 42) et
/// `BackUpIfTooClose.create(5, 0.75F)` (PiglinAi.java:144).
pub const PIGLIN_CROSSBOW_CHARGE_TICKS: i32 = 25;
pub const PIGLIN_CROSSBOW_DELAY_MIN: i32 = 20;
pub const PIGLIN_CROSSBOW_DELAY_SAMPLE: i32 = 20;
pub const PIGLIN_CROSSBOW_RANGE: f32 = 8.0;
pub const PIGLIN_BACKUP_DISTANCE: f32 = 5.0;
pub const PIGLIN_BACKUP_SPEED: f32 = 0.75;
/// `PiglinAi.REPELLENT_DETECTION_RANGE_HORIZONTAL` = 8 et
/// `..._VERTICAL` = 4 (PiglinAi.java:77-78) ; `avoidRepellent` fuit dès 8
/// blocs (`SetWalkTargetAwayFrom.pos(..., 1.0F, 8, false)`, l. 180).
pub const PIGLIN_REPELLENT_RANGE_H: i32 = 8;
pub const PIGLIN_REPELLENT_RANGE_V: i32 = 4;
/// `AbstractPiglin.CONVERSION_TIME` = 300 ticks (AbstractPiglin.java:27) ;
/// `PIGLIN_EYE_HEIGHT` = 1.79 (l. 28).
pub const PIGLIN_CONVERSION_TIME: i32 = 300;
pub const PIGLIN_EYE_HEIGHT: f32 = 1.79;

// ── Brain de combat : Zoglin, Hoglin, PiglinBrute (1.20.1) ──────────────────
// Sources : `monster/Zoglin.java`, `monster/hoglin/{Hoglin,HoglinAi,HoglinBase}.java`,
// `monster/piglin/{PiglinBrute,PiglinBruteAi}.java`, et les comportements
// `ai/behavior/{MeleeAttack,StartAttacking,StopAttackingIfTargetInvalid,...}`.

/// `Zoglin.createAttributes` : damage 6, knockback 1.0, vitesse 0.3
/// (la vitesse est déjà dans le registre : 0.3).
pub const ZOGLIN_ATTACK_DAMAGE: f32 = 6.0;
/// `Zoglin.setBaby(true)` : `BABY_ATTACK_DAMAGE` = 0.5.
pub const ZOGLIN_BABY_ATTACK_DAMAGE: f32 = 0.5;
/// `Zoglin.ATTACK_KNOCKBACK` = 1.0.
pub const ZOGLIN_ATTACK_KNOCKBACK: f32 = 1.0;
/// `Zoglin.ATTACK_INTERVAL` = 40 (`MeleeAttack.create(40)` adulte).
pub const ZOGLIN_ATTACK_INTERVAL: i32 = 40;
/// `Zoglin.BABY_ATTACK_INTERVAL` = 15 (`MeleeAttack.create(15)` bébé).
pub const ZOGLIN_BABY_ATTACK_INTERVAL: i32 = 15;
/// `Zoglin.ATTACK_DURATION` = 200 : `setAttackTarget` sur blessure crée une
/// mémoire `ATTACK_TARGET` expirant à 200 ticks.
pub const ZOGLIN_ATTACK_TARGET_EXPIRY: i32 = 200;
/// `HoglinBase.ATTACK_ANIMATION_DURATION` = 10 (animation d'attaque).
pub const HOGLIN_ATTACK_ANIMATION_TICKS: i32 = 10;
/// `Hoglin.createAttributes` : ATTACK_DAMAGE 6, ATTACK_KNOCKBACK 1.0,
/// KNOCKBACK_RESISTANCE 0.6 (vitesse 0.3 dans le registre).
pub const HOGLIN_ATTACK_DAMAGE: f32 = 6.0;
/// `Hoglin.BABY_ATTACK_DAMAGE` = 0.5 (`ageBoundaryReached`).
pub const HOGLIN_BABY_ATTACK_DAMAGE: f32 = 0.5;
/// `Hoglin.ATTACK_KNOCKBACK` = 1.0.
pub const HOGLIN_ATTACK_KNOCKBACK: f32 = 1.0;
/// `HoglinAi.ATTACK_INTERVAL` = 40 / `BABY_ATTACK_INTERVAL` = 15.
pub const HOGLIN_ATTACK_INTERVAL: i32 = 40;
pub const HOGLIN_BABY_ATTACK_INTERVAL: i32 = 15;
/// `Hoglin.CONVERSION_TIME` = 300 ticks hors Nether (`piglinSafe`).
pub const HOGLIN_CONVERSION_TIME: i32 = 300;
/// `HoglinAi.REPELLENT_DETECTION_RANGE_HORIZONTAL` = 8 et
/// `..._VERTICAL` = 4 (recherche de `#minecraft:hoglin_repellents`).
pub const HOGLIN_REPELLENT_RANGE_H: i32 = 8;
pub const HOGLIN_REPELLENT_RANGE_V: i32 = 4;
/// `HoglinAi.REPELLENT_PACIFY_TIME` = 200 ticks (`BecomePassiveIfMemoryPresent`).
pub const HOGLIN_PACIFIED_TICKS: i32 = 200;
/// `HoglinAi.RETREAT_DURATION` = `TimeUtil.rangeOfSeconds(5, 20)` :
/// `nextInt(400 - 100 + 1) + 100`.
pub const HOGLIN_RETREAT_MIN: i32 = 100;
pub const HOGLIN_RETREAT_SAMPLE: u32 = 301;
/// `HoglinAi.DESIRED_DISTANCE_FROM_PIGLIN_WHEN_IDLING` = 8,
/// `..._WHEN_RETREATING` = 15 ; vitesses 0.4 (idle), 1.0 (repellent),
/// 1.3 (retraite), 0.6 (amour / suivi adulte).
pub const HOGLIN_PIGLIN_IDLE_DISTANCE: f32 = 8.0;
pub const HOGLIN_RETREAT_DISTANCE: f32 = 15.0;
/// `HoglinAi.ADULT_FOLLOW_RANGE` = `UniformInt.of(5, 16)`.
pub const HOGLIN_BABY_FOLLOW_MIN: f32 = 5.0;
pub const HOGLIN_BABY_FOLLOW_MAX: f32 = 16.0;
/// `HoglinAi` : rayon de la cible joueur `Sensor.isEntityAttackable` (16).
pub const HOGLIN_TARGET_RANGE: f32 = 16.0;
/// `PiglinBrute.createAttributes` : `ATTACK_DAMAGE` 7 (l. 45) +
/// `DiggerItem` de la hache en or (`AxeItem(Tiers.GOLD, 6.0F, ...)` →
/// modificateur `ADDITION` 6.0, `Items.java:811`, `DiggerItem.java:29`).
pub const PIGLIN_BRUTE_BASE_ATTACK_DAMAGE: f32 = 7.0;
pub const PIGLIN_BRUTE_GOLDEN_AXE_DAMAGE: f32 = 6.0;
/// Dégâts de la hache en or sur un PiglinBrute équipé par défaut (7 + 6).
pub const PIGLIN_BRUTE_ATTACK_DAMAGE: f32 = 13.0;
/// `PiglinBruteAi.MELEE_ATTACK_COOLDOWN` = 20.
pub const PIGLIN_BRUTE_MELEE_ATTACK_COOLDOWN: i32 = 20;
/// `PiglinBruteAi.TARGETING_RANGE` = 12.0 (joueur ciblé dans 12 blocs).
pub const PIGLIN_BRUTE_TARGET_RANGE: f32 = 12.0;
/// `PiglinAi` / `Sensor.isEntityAttackable...` : portée de combat 16.
pub const PIGLIN_BRUTE_ATTACK_RANGE: f32 = 16.0;
/// `PiglinBruteAi.ANGER_DURATION` = 600 ticks.
pub const PIGLIN_BRUTE_ANGER_DURATION: i32 = 600;
/// `PiglinBruteAi.MAX_LOOK_DIST` = 8, `INTERACTION_RANGE` = 8,
/// `HOME_CLOSE_ENOUGH_DISTANCE` = 2, `HOME_STROLL_AROUND_DISTANCE` = 5.
pub const PIGLIN_BRUTE_LOOK_RANGE: f32 = 8.0;
pub const PIGLIN_BRUTE_INTERACTION_RANGE: f32 = 8.0;
pub const PIGLIN_BRUTE_HOME_CLOSE: f32 = 2.0;
pub const PIGLIN_BRUTE_HOME_AROUND: f32 = 5.0;
/// `Sensor` par défaut : rayon XZ/Y des entités vivantes proches (16).
pub const BRAIN_SENSOR_RANGE: f32 = 16.0;
/// `StopAttackingIfTargetInvalid.TIMEOUT_TO_GET_WITHIN_ATTACK_RANGE` = 200.
pub const BRAIN_UNREACHABLE_TIMEOUT: i32 = 200;

/// Provenance d'un coup, pour les réactions `EnderMan.hurt`
/// (EnderMan.java:333-357) : le joueur (pas de fuite), un projectile
/// (64 tentatives), l'eau/l'étouffement (9 chances sur 10), le reste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageKind {
    Player,
    Projectile,
    /// Coup d'une autre créature (golem, mob…) : déclenche la riposte des
    /// espèces neutres, contrairement aux dégâts d'environnement.
    Mob,
    Water,
    /// Éclair (`DamageTypes.LIGHTNING_BOLT`, tag `minecraft:is_lightning`).
    Lightning,
    Generic,
}

/// Espèces neutres dont la colère persistante (`NeutralMob`) ne doit être
/// déclenchée que par une **attaque** (joueur, projectile, créature), jamais
/// par les dégâts d'environnement (feu, soleil, eau, chute…). Sans cela, un
/// zombifié qui brûle au soleil ou un enderman dans l'eau attaquait le joueur
/// sans provocation.
fn neutral_combat_kind(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Enderman
            | MobKind::ZombifiedPiglin
            | MobKind::Wolf
            | MobKind::PolarBear
            | MobKind::Panda
            | MobKind::Bee
    )
}
/// Grimpe (araignée) : vitesse verticale 0.2 (`LivingEntity.java:2150`) et
/// borne horizontale 0.15 (`handleOnClimbable`, l. 2173-2175).
const CLIMB_VELOCITY: f32 = 0.2;
const CLIMB_HORIZONTAL_MAX: f32 = 0.15;
/// Poisson hors de l'eau : sursaut 0.4 + dérive ±0.05 (AbstractFish.java:29).
const FISH_FLOP_VELOCITY: f32 = 0.4;
/// `RandomLookAroundGoal.canUse` : 2 % par tick de sélecteur (tick complet,
/// soit 1 % par tick de monde à cadence 1/2, RandomLookAroundGoal.java:606).
const RANDOM_LOOK_PROBABILITY: f32 = 0.02;
/// PanicGoal : cible aléatoire à 5 blocs ±4 (`DefaultRandomPos.getPos(mob, 5, 4)`,
/// PanicGoal.java:181).
const PANIC_RANGE: f32 = 5.0;
const PANIC_VERTICAL: i32 = 4;
/// AvoidEntityGoal : cible à l'opposé à 16 blocs ±7
/// (`DefaultRandomPos.getPosAway(mob, 16, 7, …)`, AvoidEntityGoal.java:278).
const AVOID_RANGE: f32 = 16.0;
const AVOID_VERTICAL: i32 = 7;
/// Recul de mêlée (`LivingEntity.knockback(0.4, …)`, LivingEntity.java:1191) :
/// force horizontale 0.4, composante verticale 0.4 si la cible est au sol.
const MELEE_KNOCKBACK: f32 = 0.4;
/// Durée de casse d'une porte par un zombie en difficulté **hard** :
/// `BreakDoorGoal.getDoorBreakTime()` = 240 ticks (BreakDoorGoal.java).
pub const DOOR_BREAK_TICKS: i32 = 240;
/// Distance de recherche d'une porte devant le mob (blocs) : le mob bloqué
/// contre la porte échantillonne son axe de marche jusqu'à ~1.6 bloc.
const DOOR_REACH: f32 = 1.6;
/// Portée d'ouverture de porte (villageois/vindicator) : le bloc adjacent.
const DOOR_OPEN_REACH: f32 = 1.4;
/// Nage : cible d'eau à ≤ 10 blocs ±7, ~10 essais
/// (`BehaviorUtils.getRandomSwimmablePos(mob, 10, 7)`).
const SWIM_RANGE: f32 = 10.0;
const SWIM_MIN: f32 = 1.0;
const SWIM_VERTICAL: i32 = 7;
const SWIM_TARGET_TRIES: u32 = 10;
/// Délai maximal pour atteindre une cible de nage (ticks).
const SWIM_TIMEOUT_TICKS: i32 = 200;

// ── Tir à l'arc (squelette/stray) — `AbstractSkeleton.java:50` ──────────────

/// Multiplicateur de vitesse du `RangedBowAttackGoal`
/// (`new RangedBowAttackGoal<>(this, 1.0D, 20, 15.0F)`, AbstractSkeleton.java:50).
pub const RANGED_BOW_SPEED: f32 = 1.0;
/// Intervalle minimal entre deux tirs (ticks) hors difficulté **hard** :
/// `reassessWeaponGoal` pose 40 (20 en hard), AbstractSkeleton.java:159-166.
pub const RANGED_BOW_INTERVAL: i32 = 40;
/// Portée de tir (blocs) : `attackRadius` 15.0 (AbstractSkeleton.java:50) —
/// en deçà la navigation s'arrête (`RangedBowAttackGoal.java:81`).
pub const RANGED_BOW_RADIUS: f32 = 15.0;
/// Ticks de vision continue avant d'arrêter la navigation : `seeTime >= 20`
/// (`RangedBowAttackGoal.java:81`).
pub const RANGED_BOW_SEE_TICKS: i32 = 20;
/// Ticks d'armement avant le tir : `getTicksUsingItem() >= 20`
/// (`RangedBowAttackGoal.java:124-127`), puissance `BowItem.getPowerForTime(20)` = 1.0.
pub const RANGED_BOW_CHARGE_TICKS: i32 = 20;
/// Recul latéral (`MoveControl.strafe`, RangedBowAttackGoal.java:101-118) :
/// `speedModifier` 0.25 (MoveControl.java:58) et entrée ±0.5.
const RANGED_STRAFE_SPEED: f32 = 0.25;
const RANGED_STRAFE_INPUT: f32 = 0.5;
/// Re-choix du sens de strafe : `strafingTime >= 20`, 30 % de bascule
/// (`RangedBowAttackGoal.java:89-99`).
const RANGED_STRAFE_TICKS: i32 = 20;
const RANGED_STRAFE_FLIP: f32 = 0.3;

// ── Blaze / Ghast : boules de feu (`Blaze.java`, `Ghast.java`) ─────────────

/// `Blaze.createAttributes` `ATTACK_DAMAGE` (Blaze.java:57) : 6.
pub const BLAZE_ATTACK_DAMAGE: f32 = 6.0;
/// `BlazeAttackGoal` : portée de mêlée `distanceToSqr < 4.0` (l. 132) et
/// déviation des tirs `triangle(mean, 2.297 × d4)` (l. 172).
pub const BLAZE_MELEE_RANGE_SQ: f32 = 4.0;
pub const BLAZE_FIREBALL_DEVIATION: f32 = 2.297;
/// `LargeFireball` du Ghast : `explosionPower` 1 (`Ghast` constructeur l. 48),
/// charge 20 ticks (avertissement à 10), recharge 40 ticks (`chargeTime = -40`).
pub const GHAST_EXPLOSION_POWER: i32 = 1;
pub const GHAST_CHARGE_TICKS: i32 = 20;
pub const GHAST_WARN_TICKS: i32 = 10;
pub const GHAST_CHARGE_COOLDOWN: i32 = 40;
/// `GhastShootFireballGoal` : portée 64 blocs (`distanceToSqr < 4096`) et
/// cible à ±4 blocs en Y (`NearestAttackableTargetGoal` predicate l. 56).
pub const GHAST_FIREBALL_RANGE_SQ: f32 = 4096.0;
pub const GHAST_TARGET_Y_RANGE: f32 = 4.0;

/// Difficulté Vanilla par défaut de `Mob::tick` (2 = Normal) : les tests et
/// `breeding.rs` qui n'ont pas de difficulté passent par là ; l'app transmet
/// `App.worlds.difficulty` à `tick_ctx`.
pub const DEFAULT_DIFFICULTY: i32 = 2;

// ── Illagers : Evoker / Vex / Witch / Ravager ──────────────────────────────
//
// `SpellcasterIllager.java:149-206` (durées communes), `Evoker.java:135-327`,
// `Vex.java`, `Witch.java` et `Ravager.java` (1.20.1). Les sorts de l'Evoker
// tournent dans un automate dédié (`Mob::tick_evoker`, hors `GoalSelector`) :
// il fusionne le `SpellcasterUseSpellGoal` (armement) et le
// `SpellcasterCastingSpellGoal` (immobilisation + regard) — cf. doc de
// `entity::ai`.

/// `SpellcasterUseSpellGoal.getCastWarmupTime` (SpellcasterIllager.java:194).
pub const SPELL_WARMUP_TICKS: i32 = 20;
/// `Evoker.EvokerAttackSpellGoal` : `getCastingTime` 40, intervalle 100
/// (Evoker.java:135-141).
pub const EVOKER_FANGS_CAST_TICKS: i32 = 40;
pub const EVOKER_FANGS_INTERVAL: i32 = 100;
/// `Evoker.EvokerSummonSpellGoal` : 100 ticks de sort, 340 d'intervalle
/// (Evoker.java:231-236) ; 3 Vex (l. 242), vie `20 × (30 + rand(90))` (l. 250).
pub const EVOKER_SUMMON_CAST_TICKS: i32 = 100;
pub const EVOKER_SUMMON_INTERVAL: i32 = 340;
pub const EVOKER_SUMMON_COUNT: i32 = 3;
pub const EVOKER_SUMMON_RANGE: f32 = 16.0;
/// `Evoker.EvokerWololoSpellGoal` : armement 40, sort 60, intervalle 140
/// (Evoker.java:308-318) ; mouton bleu à ≤ 16×4×16 (l. 267/281).
pub const EVOKER_WOLOLO_WARMUP: i32 = 40;
pub const EVOKER_WOLOLO_CAST_TICKS: i32 = 60;
pub const EVOKER_WOLOLO_INTERVAL: i32 = 140;
/// `EvokerFangs.dealDamageTo` : 6 dégâts magiques (EvokerFangs.java:116-122).
pub const EVOKER_FANGS_DAMAGE: f32 = 6.0;
/// `SpellcasterIllager.IllagerSpell` : identifiants 1..3 et couleurs
/// (SpellcasterIllager.java:99-104).
pub const SPELL_SUMMON_VEX: u8 = 1;
pub const SPELL_FANGS: u8 = 2;
pub const SPELL_WOLOLO: u8 = 3;

/// `Vex.createAttributes` : ATTACK_DAMAGE 4 (Vex.java:102) ; PV 14.
pub const VEX_ATTACK_DAMAGE: f32 = 4.0;
/// `Vex.tick` : `hasLimitedLife` → 1 dégât de famine toutes les 20 ticks
/// (Vex.java:82-85) ; `setLimitedLife(20 × (30 + rand(90)))` (Evoker.java:250).
pub const VEX_STARVE_PERIOD: i32 = 20;
pub const VEX_LIFE_MIN_TICKS: i32 = 20 * 30;
pub const VEX_LIFE_RAND_TICKS: i32 = 20 * 90;
/// `Vex.VexChargeAttackGoal` : `nextInt(reducedTickDelay(7))` (l. 223) =
/// `nextInt(4)` (`reducedTickDelay(7) = ceil(7/2) = 4`) et portée de charge
/// `distanceToSqr > 4` (`< 9` pour la mise à jour du cap).
pub const VEX_CHARGE_DELAY: u32 = 4;
pub const VEX_CHARGE_MIN_SQ: f32 = 4.0;
pub const VEX_CHARGE_UPDATE_SQ: f32 = 9.0;
/// `Vex.VexMoveControl` (Vex.java:301) : `Δv = direction × speedModifier ×
/// 0.05` par tick (speedModifier 1.0 en charge `start` l. 236, 0.25 en
/// errance `VexRandomMoveGoal.tick` l. 340), traînée 0.91 (`LivingEntity.travel`
/// sans gravité, `noGravity = true` posé par `Vex.tick` l. 82).
pub const VEX_FLY_ACCEL: f32 = 0.05;
pub const VEX_RANDOM_FLY_SPEED_MODIFIER: f32 = 0.25;
pub const VEX_RANDOM_FLY_ACCEL: f32 = VEX_RANDOM_FLY_SPEED_MODIFIER * VEX_FLY_ACCEL;
pub const VEX_FLY_DRAG: f32 = 0.91;

/// `Witch.java:64` : `new RangedAttackGoal(this, 1.0, 60, 10.0F)` ;
/// potion bue en 32 ticks (`PotionItem.getUseDuration` = 32) ; pénalité de
/// vitesse −0.25 (Witch.java:46-47) ; `WITCH_THROW` 0.75 de vitesse / 8°.
pub const WITCH_ATTACK_INTERVAL: i32 = 60;
pub const WITCH_ATTACK_RADIUS: f32 = 10.0;
pub const WITCH_DRINK_TICKS: i32 = 32;
pub const WITCH_DRINKING_SPEED: f32 = -0.25;
pub const WITCH_POTION_SPEED: f32 = 0.75;
pub const WITCH_POTION_INACCURACY: f32 = 8.0;
/// `Witch.aiStep` : probabilités de boire (l. 129-137) — eau 15 %, feu 15 %,
/// soin 5 %, rapidité 50 % si cible > 11 blocs (`121.0`).
pub const WITCH_DRINK_CHANCE: f32 = 0.15;
pub const WITCH_HEAL_CHANCE: f32 = 0.05;
pub const WITCH_SWIFT_CHANCE: f32 = 0.5;
pub const WITCH_SWIFT_RANGE_SQ: f32 = 121.0;

/// `Ravager.java:46-56` : vitesses de base/attaque lissées par `lerp(0.1)`
/// (l. 137-139), attaque 10 ticks, étourdi 40, rugissement 20 (déclenché à
/// `roarTick == 10`, l. 159-177), dégâts 12 et recul 1.5 (l. 90).
pub const RAVAGER_BASE_SPEED: f32 = 0.3;
pub const RAVAGER_ATTACK_SPEED: f32 = 0.35;
pub const RAVAGER_SPEED_LERP: f32 = 0.1;
pub const RAVAGER_ATTACK_TICKS: i32 = 10;
pub const RAVAGER_STUN_TICKS: i32 = 40;
pub const RAVAGER_ROAR_TICKS: i32 = 20;
pub const RAVAGER_ROAR_RADIUS: f32 = 4.0;
pub const RAVAGER_ROAR_DAMAGE: f32 = 6.0;
pub const RAVAGER_ATTACK_DAMAGE: f32 = 12.0;
pub const RAVAGER_ATTACK_KNOCKBACK: f32 = 1.5;

/// Résultat de `Ravager.blockedByShield` (Ravager.java:200-214).
#[derive(Clone, Debug, PartialEq)]
pub enum RavagerBlocked {
    /// 50 % : `stunnedTick = 40` + son `RAVAGER_STUNNED`.
    Stunned,
    /// Sinon `strongKnockback(blocker)` : vitesse absolue à appliquer.
    Knockback(Vector3<f32>),
    /// Rugissement en cours : aucun effet (`if roarTick == 0`).
    None,
}


/// + cible wololo). `nearby_vex` est rempli avant les ticks par
/// `ai::assign_evoker_context` (comptage `EvokerSummonSpellGoal.canUse`,
/// Evoker.java:226-227).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct EvokerState {
    /// `SpellcasterIllager.spellCastingTickCount` (l. 21).
    pub spell_ticks: i32,
    /// `IllagerSpell.id` courant (0 = NONE).
    pub current_spell: u8,
    /// `SpellcasterUseSpellGoal.attackWarmupDelay`.
    pub warmup: i32,
    /// `nextAttackTickCount` de chaque but (ticks `tickCount`).
    pub next_fangs: i32,
    pub next_summon: i32,
    pub next_wololo: i32,
    /// Nombre de Vex à ≤ 16 blocs (comptage Vanilla l. 226).
    pub nearby_vex: i32,
    /// Index du mouton bleu ciblé (`Evoker.wololoTarget`), choisi par
    /// `ai::assign_evoker_context`.
    pub wololo_target: Option<usize>,
}

/// État du Vex : origine liée, durée de vie limitée, charge.
#[derive(Clone, Debug, PartialEq)]
pub struct VexState {
    /// `Vex.boundOrigin` (BlockPos).
    pub bound_origin: Option<Vector3<f32>>,
    /// `limitedLifeTicks` ; `hasLimitedLife` = `limited_life`.
    pub life_ticks: i32,
    pub limited_life: bool,
    /// `Vex.isCharging()` (`DATA_FLAGS_ID` bit 1).
    pub charging: bool,
    /// `MoveControl` : position voulue (`None` = errance).
    pub wanted: Option<Vector3<f32>>,
    /// `MoveControl.speedModifier` du `VexMoveControl` : 1.0 pour la charge
    /// (`VexChargeAttackGoal.start`), 0.25 pour l'errance
    /// (`VexRandomMoveGoal.tick`) — l'accélération vaut
    /// `speedModifier × 0.05` (Vex.java:301).
    pub wanted_speed_modifier: f32,
}

impl Default for VexState {
    fn default() -> Self {
        Self {
            bound_origin: None,
            life_ticks: 0,
            limited_life: false,
            charging: false,
            wanted: None,
            wanted_speed_modifier: 1.0,
        }
    }
}

/// État de la sorcière : boisson + `RangedAttackGoal`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct WitchState {
    pub drinking: bool,
    pub using_time: i32,
    pub attack_time: i32,
    pub see_time: i32,
    /// Potion bue (`Items.POTION` simulée) : effet appliqué à la fin des 32 ticks.
    pub drunk_potion: Option<&'static str>,
}

/// État du Ravager : attaque, étourdissement, rugissement et vitesse lissée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RavagerState {
    pub attack_ticks: i32,
    pub stun_ticks: i32,
    pub roar_ticks: i32,
    pub speed: f32,
}

impl Default for RavagerState {
    fn default() -> Self {
        Self {
            attack_ticks: 0,
            stun_ticks: 0,
            roar_ticks: 0,
            speed: RAVAGER_BASE_SPEED,
        }
    }
}

/// `Ravager.getPassengersRidingOffset()` = 2.1 (Ravager.java:116).
pub const RAVAGER_PASSENGERS_RIDING_OFFSET: f32 = 2.1;

/// Cible mobile d'un comportement de piglin (hoglin chassé, zombifié fui,
/// monture de bébé). Miroir d'`IronGolemTarget` : l'index désigne
/// `App::mobs` et est rafraîchi par `entity::ai::assign_piglin_context` avant
/// chaque tick (le tick d'un mob ne voit pas les autres entités).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PiglinTarget {
    pub index: usize,
    pub position: Vector3<f32>,
    pub width: f32,
    pub velocity: Vector3<f32>,
    pub on_ground: bool,
}

/// `CrossbowAttack.CrossbowState` / `RangedCrossbowAttackGoal.CrossbowState`
/// (1.20.1) : armement en 25 ticks, pause 20..39, tir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossbowState {
    Uncharged,
    Charging,
    Charged,
    ReadyToAttack,
}

impl Default for CrossbowState {
    fn default() -> Self {
        Self::Uncharged
    }
}

/// État du `CrossbowAttack` (piglin) et du `RangedCrossbowAttackGoal`
/// (pillager). `charge_ticks` = `getTicksUsingItem`, `delay` = `attackDelay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CrossbowAttackState {
    pub state: CrossbowState,
    pub charge_ticks: i32,
    pub delay: i32,
}

/// État serveur de l'`IronGolem` (`IronGolem.java`) : `None` pour les autres
/// espèces.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IronGolemState {
    /// `IronGolem.attackAnimationTick` (l. 49) : 10 ticks posés par
    /// `doHurtTarget` (`getAttackAnimationTick`, l. 207).
    pub attack_animation_ticks: i32,
    /// `IronGolem.offerFlowerTick` (l. 50) : 400 ticks d'offrande
    /// (`offerFlower`, l. 209-218 ; `getOfferFlowerTick`, l. 232).
    pub offer_flower_ticks: i32,
    /// `IronGolem.DATA_FLAGS_ID & 1` (`isPlayerCreated`, l. 234-247) : un
    /// golem construit par un joueur n'attaque jamais les joueurs.
    pub player_created: bool,
}

/// Cible monstre d'un golem de fer (équivalent `Mob.getTarget()` pour
/// `NearestAttackableTargetGoal<Mob>`, IronGolem.java:76-78). Remplie par
/// [`crate::entity::ai::assign_iron_golem_targets`] avant les ticks (le tick
/// d'un mob ne voit pas les autres entités) ; `index` désigne `App::mobs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IronGolemTarget {
    pub index: usize,
    pub position: Vector3<f32>,
    pub width: f32,
    /// `LivingEntity.getEyeHeight()` de la victime (`LookControl`).
    pub eye_height: f32,
    /// Vitesse et contact au sol de la victime (recul `LivingEntity.knockback`).
    pub velocity: Vector3<f32>,
    pub on_ground: bool,
}

/// Coup de mêlée d'un mob sur une **autre** créature (`doHurtTarget`) :
/// dégâts, recul et index de la victime, appliqués par l'app après la boucle
/// des ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobAttack {
    pub target: usize,
    pub damage: f32,
    /// Vitesse absolue à poser sur la victime (`LivingEntity.knockback(0.4)`
    /// puis la poussée verticale `0.4 × (1 − résistance)` du golem).
    pub knockback: Vector3<f32>,
    /// Durée du Poison infligé à la victime (`CaveSpider.doHurtTarget` :
    /// 140 ticks Normal / 300 Hard ; 0 pour les autres attaques).
    pub poison_ticks: i32,
}

/// Cible « LivingEntity » d'un Brain (`ATTACK_TARGET`, `AVOID_TARGET`,
/// `NEAREST_VISIBLE_NEMESIS`, …) désignant un **autre mob** du registre.
/// Rafraîchie chaque tick par [`crate::entity::ai::assign_brain_contexts`]
/// avant la boucle des ticks : le tick d'un mob ne voit pas les autres
/// entités (`index` désigne `App::mobs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrainTarget {
    pub index: usize,
    pub kind: MobKind,
    pub position: Vector3<f32>,
    pub width: f32,
    /// `LivingEntity.getEyeHeight()` (regard / ligne de vue).
    pub eye_height: f32,
    pub velocity: Vector3<f32>,
    pub on_ground: bool,
    pub baby: bool,
}

/// Diffusion d'un événement Brain d'un mob vers ses congénères (le tick d'un
/// mob ne voit pas les autres entités) : mise en file par le tick, appliquée
/// au début de [`crate::entity::ai::assign_brain_contexts`] du tick suivant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BrainBroadcast {
    /// `HoglinAi.broadcastAttackTarget` : cible joueur (position au moment du
    /// coup) à poser sur les hoglins adultes visibles.
    HoglinAttackPlayer { position: Vector3<f32> },
    /// `HoglinAi.broadcastAttackTarget` sur un mob (`index`).
    HoglinAttackMob { index: usize, position: Vector3<f32> },
    /// `HoglinAi.broadcastRetreat` : piglin à fuir (index).
    HoglinRetreatMob { index: usize, position: Vector3<f32> },
    /// `PiglinAi.broadcastAngerTarget` joueur (position au moment du coup) :
    /// `ANGRY_AT` 600 ticks sur les adultes piglins/brutes proches.
    PiglinAngerPlayer { position: Vector3<f32> },
    /// `PiglinAi.broadcastAngerTarget` sur un mob (`index`).
    PiglinAngerMob { index: usize, position: Vector3<f32> },
}

/// État Brain du `Zoglin` (`Zoglin.java` : `makeBrain`, `hurt`,
/// `updateActivity`) — `None` pour les autres espèces.
#[derive(Clone, Debug, Default)]
pub struct ZoglinState {
    /// `ATTACK_TARGET` sur un autre mob (sensor `NEAREST_VISIBLE_LIVING_ENTITIES`).
    pub target_mob: Option<BrainTarget>,
    /// `ATTACK_TARGET` sur le joueur.
    pub target_player: bool,
    /// Expiration de la cible joueur : `> 0` décompte (`setAttackTarget` par
    /// blessure = 200 ticks), `-1` = cible acquise par `StartAttacking` (sans
    /// expiration), `0` = pas de cible joueur.
    pub target_player_ticks: i32,
    /// `NEAREST_VISIBLE_LIVING_ENTITIES` filtré par `isTargetable` (mob le
    /// plus proche, hors Zoglin/Creeper/Ghast, ≤ 16 blocs, ligne de vue).
    pub nearest_target: Option<BrainTarget>,
    /// Ticks restants de `attackAnimationRemainingTicks` (`doHurtTarget` : 10).
    pub attack_animation: i32,
    /// Activité FIGHT (mémoire `ATTACK_TARGET` présente) : sert à jouer
    /// `entity.zoglin.angry` à la transition IDLE → FIGHT.
    pub aggressive: bool,
    /// Ticks consécutifs sans chemin vers la cible (approximation de
    /// `CANT_REACH_WALK_TARGET_SINCE` ; 200 → cible abandonnée).
    pub unreachable_ticks: i32,
    /// Coup porté par un autre mob (`Zoglin.hurt` → `setAttackTarget`) :
    /// index résolu par `assign_brain_contexts` au tick suivant.
    pub pending_retaliate_mob: Option<usize>,
    /// Expiration de la cible mob : `> 0` décompte (200 après riposte sur
    /// blessure), `-1` = cible acquise par `StartAttacking` (sans expiration),
    /// `0` = aucune cible mob.
    pub target_mob_ticks: i32,
}

/// État Brain du `Hoglin` (`Hoglin.java`, `HoglinAi.java`) — `None` pour les
/// autres espèces.
#[derive(Clone, Debug, Default)]
pub struct HoglinState {
    /// `ATTACK_TARGET` sur un mob.
    pub target_mob: Option<BrainTarget>,
    /// `ATTACK_TARGET` sur le joueur.
    pub target_player: bool,
    /// `AVOID_TARGET` sur un mob.
    pub avoid_mob: Option<BrainTarget>,
    /// `AVOID_TARGET` sur le joueur.
    pub avoid_player: bool,
    /// Expiration de `AVOID_TARGET` (100..=400, `RETREAT_DURATION`).
    pub avoid_ticks: i32,
    /// `PACIFIED` (`REPELLENT_PACIFY_TIME` 200 ticks).
    pub pacified_ticks: i32,
    /// `NEAREST_REPELLENT` (`#minecraft:hoglin_repellents`, bloc le plus
    /// proche à ±(8, 4, 8)).
    pub repellent: Option<Vector3<f32>>,
    /// Compte à rebours du senseur (`Sensor` cadence 20 ticks).
    pub repellent_scan: i32,
    /// `VISIBLE_ADULT_PIGLIN_COUNT` (piglins adultes visibles, ≤ 16 + LOS).
    pub visible_adult_piglin_count: i32,
    /// `VISIBLE_ADULT_HOGLIN_COUNT` (hoglins adultes visibles, hors soi).
    pub visible_adult_hoglin_count: i32,
    /// `NEAREST_VISIBLE_ADULT_PIGLIN` (premier piglin adulte visible).
    pub nearest_visible_adult_piglin: Option<BrainTarget>,
    /// `NEAREST_VISIBLE_ADULT_HOGLINS` (index des hoglins adultes visibles).
    pub visible_adult_hoglins: Vec<usize>,
    /// `NEAREST_VISIBLE_ADULT` pour `BabyFollowAdult` (hoglin adulte visible
    /// le plus proche).
    pub nearest_visible_adult: Option<BrainTarget>,
    /// Animation d'attaque restante (`attackAnimationRemainingTicks` : 10).
    pub attack_animation: i32,
    /// Activité précédente pour le son (`HoglinAi.updateActivity`) :
    /// 0 = IDLE, 1 = AVOID, 2 = FIGHT.
    pub activity: u8,
    /// Ticks consécutifs sans chemin vers la cible (200 → abandon).
    pub unreachable_ticks: i32,
    /// `TimeInOverworld` (`Hoglin.customServerAiStep`) : conversion en Zoglin
    /// après 300 ticks hors dimension piglin-safe.
    pub converting_time: i32,
    /// `IsImmuneToZombification` (NBT).
    pub immune_to_zombification: bool,
    /// `CannotBeHunted` (NBT `Hoglin.addAdditionalSaveData`) : exclut le
    /// hoglin de `NEAREST_VISIBLE_HUNTABLE_HOGLIN` des piglins.
    pub cannot_be_hunted: bool,
    /// `wasHurtBy` : riposte joueur différée au tick (position du joueur
    /// requise pour la portée/ligne de vue et la diffusion).
    pub pending_retaliate_player: bool,
    /// `wasHurtBy` d'un mob (index) : résolu par `assign_brain_contexts`.
    pub pending_retaliate_mob: Option<usize>,
    /// Bébé blessé par un mob : `retreatFromNearestTarget` (index).
    pub pending_retreat_mob: Option<usize>,
    /// `pending_retreat_player` (bébé blessé par le joueur).
    pub pending_retreat_player: bool,
    /// Multiplicateur de vitesse du `walk_target` courant (0.4 errance,
    /// 0.6 suivi d'adulte, 1.0 fuite d'un répulsif, 1.3 retraite).
    pub walk_mult: f32,
}

/// État Brain du `PiglinBrute` (`PiglinBrute.java`, `PiglinBruteAi.java`) —
/// `None` pour les autres espèces.
#[derive(Clone, Debug, Default)]
pub struct PiglinBruteState {
    /// `ATTACK_TARGET` sur un mob (`ANGRY_AT` ou `NEAREST_VISIBLE_NEMESIS`).
    pub target_mob: Option<BrainTarget>,
    /// `ATTACK_TARGET` sur le joueur.
    pub target_player: bool,
    /// `ANGRY_AT` sur le joueur : expire après 600 ticks.
    pub angry_player_ticks: i32,
    /// `ANGRY_AT` sur un mob : cible rafraîchie + expiration 600 ticks.
    pub angry_mob: Option<BrainTarget>,
    pub angry_mob_ticks: i32,
    /// `NEAREST_VISIBLE_NEMESIS` (Wither squelette / Wither visible ≤ 16).
    pub nemesis: Option<BrainTarget>,
    /// `HOME` (`PiglinBruteAi.initMemories` : `blockPosition()` au spawn).
    pub home: Option<Vector3<f32>>,
    /// Pair piglin/brute adulte visible ≤ 8 (`InteractWith` + regards).
    pub interact_peer: Option<BrainTarget>,
    /// Activité FIGHT (mémoire `ATTACK_TARGET`) pour la transition sonore
    /// `entity.piglin_brute.angry`.
    pub aggressive: bool,
    /// Ticks consécutifs sans chemin vers la cible (200 → abandon).
    pub unreachable_ticks: i32,
    /// Coup d'un mob (`wasHurtBy` → `maybeRetaliate`) à résoudre par
    /// `assign_brain_contexts`.
    pub pending_anger_mob: Option<usize>,
    /// Coup du joueur à résoudre au tick (portée 16 sans ligne de vue).
    pub pending_anger_player: bool,
    /// Multiplicateur de vitesse du `walk_target` courant (0.6 IDLE).
    pub walk_mult: f32,
}

/// Invocation en attente (Vex d'Evoker), créée par `Mob::tick_evoker` et
/// matérialisée par `app::mobs::update_mobs` (emprunt de `self.mobs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SummonSpawn {
    pub kind: MobKind,
    pub position: Vector3<f32>,
    pub life_ticks: i32,
}

/// Particule à émettre par l'app (EntityEffect teinté, fumée du Ravager,
/// sorcellerie de la Witch) — `SpellcasterIllager.tick` l. 76-90,
/// `Witch.handleEntityEvent(15)` l. 165-174, `Ravager.roar` l. 226-233.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobParticleKind {
    /// `ParticleTypes.ENTITY_EFFECT` avec la couleur du sort.
    EntityEffect,
    /// `ParticleTypes.POOF` (rugissement du Ravager).
    Poof,
    /// `ParticleTypes.WITCH` (0.5, 0.0, 0.5), Witch.java:168.
    Witch,
}

/// Une particule différée du tick (position + éventuelle couleur RGB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobParticle {
    pub kind: MobParticleKind,
    pub position: Vector3<f32>,
    pub color: u32,
}

/// Fangs en attente de création (l'entité vit dans `projectile`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FangSpawn {
    pub position: Vector3<f32>,
    /// Lacet Vanilla en radians (`EvokerFangs` constructeur l. 36).
    pub yaw: f32,
    pub warmup: i32,
}

/// État du `RangedBowAttackGoal` (squelette/stray, AbstractSkeleton.java:50) —
/// champs du but Vanilla (`attackTime`, `seeTime`, `strafingTime`,
/// `strafingClockwise`, `strafingBackwards`) plus le temps d'armement
/// (`getTicksUsingItem`) et l'engagement courant.
#[derive(Clone, Debug)]
pub struct RangedAttackState {
    /// Ticks avant l'armement suivant (`attackTime`, −1 = repos).
    pub attack_time: i32,
    /// Ticks de vision continue (`seeTime`).
    pub see_time: i32,
    /// Temps de strafe (`strafingTime`, −1 = approche).
    pub strafing_time: i32,
    pub strafing_clockwise: bool,
    pub strafing_backwards: bool,
    /// Ticks d'armement écoulés (`getTicksUsingItem`).
    pub charge_ticks: i32,
    /// Arc armé (`isUsingItem`).
    pub charging: bool,
    /// Une cible est acquise ce tick (le but moteur est suspendu).
    pub engaged: bool,
    /// Cible du `LookControl.setLookAt(target, 30, 30)` de `RangedAttackGoal`.
    pub look_target: Option<Vector3<f32>>,
}

impl Default for RangedAttackState {
    fn default() -> Self {
        Self {
            attack_time: -1,
            see_time: 0,
            strafing_time: -1,
            strafing_clockwise: false,
            strafing_backwards: false,
            charge_ticks: 0,
            charging: false,
            engaged: false,
            look_target: None,
        }
    }
}

/// État `Llama.didSpit` (`Llama.java:79`, remis à faux par
/// `LlamaHurtByTargetGoal.canContinueToUse`, l. 478-488).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LlamaState {
    pub did_spit: bool,
}

/// État serveur du `Shulker` (`ATTACH_FACE`, `PEEK`, `ShulkerAttackGoal` /
/// `ShulkerPeekGoal` et opérations de `hurt`). `None` pour les autres espèces.
#[derive(Clone, Debug, PartialEq)]
pub struct ShulkerState {
    /// `Shulker.DATA_ATTACH_FACE_ID` (`Direction`, défaut `DOWN`).
    pub attach_face: crate::world::chunk::Face,
    /// `Shulker.DATA_PEEK_ID` (0..=100, `getRawPeekAmount`).
    pub raw_peek: i32,
    /// `Shulker.currentPeekAmount` / `currentPeekAmountO` (animation lissée
    /// de 0,05 par tick vers `raw_peek × 0,01`).
    pub current_peek: f32,
    pub current_peek_old: f32,
    /// `ShulkerAttackGoal.attackTime`.
    pub attack_time: i32,
    /// `ShulkerPeekGoal.peekTime`.
    pub peek_time: i32,
    /// Cible de `LookControl.setLookAt(target, 180, 180)`.
    pub look_target: Option<Vector3<f32>>,
    /// `teleportSomewhere()` demandé par `Shulker.hurt` (l. 404) : traité au
    /// tick suivant avec le monde (écart d'un tick documenté).
    pub pending_teleport: bool,
    /// `hitByShulkerBullet()` demandé par `Shulker.hurt` (l. 408) : traité au
    /// tick suivant avec le monde.
    pub pending_hit_by_bullet: bool,
    /// Clone à faire apparaître (`hitByShulkerBullet`, l. 425) — consommé
    /// par `app::mobs::update_mobs`.
    pub pending_clone: Option<Vector3<f32>>,
}

impl Default for ShulkerState {
    fn default() -> Self {
        Self {
            attach_face: crate::world::chunk::Face::Down,
            raw_peek: 0,
            current_peek: 0.0,
            current_peek_old: 0.0,
            attack_time: 0,
            peek_time: 0,
            look_target: None,
            pending_teleport: false,
            pending_hit_by_bullet: false,
            pending_clone: None,
        }
    }
}

/// État serveur du `Guardian` / `ElderGuardian` (`GuardianAttackGoal`,
/// `clientSideAttackTime` du rendu et cible du faisceau). `None` pour les
/// autres espèces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardianState {
    /// `GuardianAttackGoal.attackTime` (−10 au `start`, +1/tick).
    pub attack_time: i32,
    /// `DATA_ID_ATTACK_TARGET` : cible active du faisceau (`None` = 0).
    pub active_target: Option<EntityId>,
    /// `Guardian.clientSideAttackTime` (ticks de rendu du faisceau, 0..durée).
    pub client_attack_time: i32,
    /// Cible du `LookControl.setLookAt(target, 90, 90)` (œil visé).
    pub look_target: Option<Vector3<f32>>,
}

impl Default for GuardianState {
    fn default() -> Self {
        Self {
            attack_time: GUARDIAN_ATTACK_START_TICKS,
            active_target: None,
            client_attack_time: 0,
            look_target: None,
        }
    }
}

/// Son de mob à jouer par l'app avec volume/pitch Vanilla (`playSound`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobSoundEvent {
    pub name: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

/// État d'IA d'un mob : sélecteurs Vanilla (`goalSelector` + `targetSelector`)
/// et données d'exécution des buts.
#[derive(Clone, Debug)]
pub struct AiState {
    /// `Mob.goalSelector` : buts de `registerGoals()` en ordre d'insertion
    /// (priorité + drapeaux Vanilla, cf. `GoalSelector`).
    pub goal_selector: GoalSelector<Goal>,
    /// `Mob.targetSelector` : buts de ciblage Vanilla (`TargetGoal`,
    /// `NearestAttackableTargetGoal`, `HurtByTargetGoal`, …), tickés avant le
    /// `goal_selector` à la cadence `serverAiStep`.
    pub target_selector: GoalSelector<TargetGoal>,
    /// `Mob.target` : cible active (`EntityId` stable du joueur ou d'un mob).
    /// Renseignée par les buts du `target_selector` (`start`/`canContinueToUse`)
    /// et remise à `None` par leur `stop`.
    pub target: Option<EntityId>,
    /// `Mob.getSensing()` : cache de ligne de vue par tick.
    pub sensing: Sensing,
    /// `LivingEntity.lastHurtByMob` + `lastHurtByMobTimestamp` (horodatage
    /// `age_ticks`) : source de `HurtByTargetGoal` et `ResetUniversalAngerTargetGoal`.
    pub last_hurt_by_mob: Option<EntityId>,
    pub last_hurt_by_mob_timestamp: i32,
    /// `LivingEntity.lastHurtMob` + `lastHurtMobTimestamp`.
    pub last_hurt_mob: Option<EntityId>,
    pub last_hurt_mob_timestamp: i32,
    /// Mémoire du propriétaire (joueur) miroitée par animal apprivoisé :
    /// dernier mob ayant blessé le propriétaire (`OwnerHurtByTargetGoal`) et
    /// dernière cible blessée par lui (`OwnerHurtTargetGoal`).
    pub owner_last_hurt_by: Option<(EntityId, i32)>,
    pub owner_last_hurt_mob: Option<(EntityId, i32)>,
    /// Événements inter-mobs produits par le `target_selector` ce tick
    /// (alertes `HurtByTargetGoal`, `ResetUniversalAngerTargetGoal`), drainés
    /// par `ai::apply_target_alerts` après la boucle des ticks.
    pub pending_target_alerts: Vec<(EntityId, TargetAlert)>,
    /// Règle `universalAnger` (défaut Vanilla `false`), alimentée par l'app.
    pub universal_anger: bool,
    /// Flux PRNG dédié au `targetSelector` (`nextInt(randomInterval)` des
    /// `NearestAttackableTargetGoal`). Écart documenté : Vanilla tire sur
    /// `mob.getRandom()` ; ce flux séparé évite de décaler le flux historique
    /// du mob (comportements/tests existants dépendants du RNG).
    pub target_rng: u32,
    /// Menace courante d'`AvoidEntityGoal` (position) et vitesses choisies.
    pub avoid_threat: Option<Vector3<f32>>,
    pub avoid_speeds: Option<(f32, f32)>,
    /// But actif le plus prioritaire (miroir de compatibilité : plus petit
    /// `priority` parmi les buts actifs du `goal_selector`, à égalité le
    /// premier en ordre d'insertion ; les Brains hors sélecteur le posent
    /// manuellement).
    pub active: Option<Goal>,
    /// Cible courante de marche (horizontale, à la hauteur du mob) — partagée
    /// par `Wander`, `Panic`, `Avoid` et `Swim` (mutuellement exclusifs via
    /// le drapeau `MOVE`).
    pub walk_target: Option<Vector3<f32>>,
    /// Ticks restants avant d'abandonner la cible de marche (anti-blocage).
    pub walk_timeout: i32,
    /// Pause restante avant de reprendre une errance (ticks).
    pub wander_pause: i32,
    /// Cooldown d'attaque restant (ticks).
    pub attack_cooldown: i32,
    /// `LookAtPlayerGoal.lookTime` (compteur `adjustedTickDelay(40+rand(40))`).
    pub look_at_time: i32,
    /// `TemptGoal.calmDown` (`reducedTickDelay(100)` à l'arrêt).
    pub tempt_calm_down: i32,
    /// `BreedGoal.loveTime` (compteur de tick du but, `adjustedTickDelay(60)`).
    pub breed_love_time: i32,
    /// `FollowParentGoal.timeToRecalcPath` (`adjustedTickDelay(10)`).
    pub follow_parent_recalc: i32,
    /// `MeleeAttackGoal.lastCanUseCheck` (horloge de jeu : `age_ticks`,
    /// délai de 20 ticks entre deux `canUse` successifs).
    pub melee_last_can_use: i64,
    /// Vitesse horizontale voulue pour ce tick (blocs/tick), posée par le but.
    pub desired: Vector3<f32>,
    /// Saut demandé par le chemin pour ce tick (Vanilla `jumpFromGround`).
    pub jump: bool,
    /// Position du partenaire de reproduction (`BreedGoal`, P5c) — remplie par
    /// `entity::breeding::assign_mates` avant les ticks.
    pub mate_pos: Option<Vector3<f32>>,
    /// Suivi de chemin A* (P5b).
    pub nav: PathNavigation,
    /// Ticks restants de « dernier mob qui m'a blessé » — `PanicGoal`
    /// (`LivingEntity.java:419` : 100 ticks), posé par `Mob::hurt`.
    pub panic_ticks: i32,
    /// Ticks de colère persistante (`NeutralMob`, EnderMan.java:82) — posés par
    /// `Mob::hurt` ; les mêlées conditionnelles (enderman, zombified piglin,
    /// loup, golem, ours, panda) en dépendent.
    pub anger_ticks: i32,
    /// Position du parent (`FollowParentGoal`) — remplie par
    /// `entity::ai::assign_parents` avant les ticks.
    pub parent_pos: Option<Vector3<f32>>,
    /// Ticks restants de l'animation de repas (`EatBlockGoal`).
    pub eat_ticks: i32,
    /// Mèche du creeper (`Creeper.swell`, 0..=30).
    pub swell: i32,
    /// Direction de la mèche (`SwellGoal.tick` : ±1).
    pub swell_dir: i32,
    /// Compte à rebours de saut du slime (`Slime.SlimeMoveControl.jumpDelay`).
    pub jump_delay: i32,
    /// Direction choisie par `SlimeRandomDirectionGoal` (degrés).
    pub slime_yaw: f32,
    /// Compte à rebours avant nouvelle direction aléatoire du slime (ticks).
    pub slime_dir_timer: i32,
    /// Ticks écoulés depuis la dernière téléportation vers la cible (enderman).
    pub teleport_ticks: i32,
    /// Ticks consécutifs de regard du joueur (aggro enderman).
    pub stare_ticks: i32,
    /// Direction relative du `RandomLookAroundGoal` (unitaire, horizontale).
    pub look_dir: Vector3<f32>,
    /// Ticks restants du `RandomLookAroundGoal`.
    pub look_ticks: i32,
    /// État du tir (`RangedBowAttackGoal`, squelette/stray).
    pub ranged: RangedAttackState,
    /// `Blaze.BlazeAttackGoal` : `attackStep` (0..=4), `attackTime`,
    /// `lastSeen` et drapeau `charged` (`DATA_FLAGS_ID & 1`).
    pub blaze_step: i32,
    pub blaze_attack_time: i32,
    pub blaze_last_seen: i32,
    pub blaze_charged: bool,
    /// `Ghast.GhastShootFireballGoal.chargeTime` (−40..=20).
    pub ghast_charge: i32,
    /// `Ghast.RandomFloatAroundGoal` + `GhastMoveControl.floatDuration`.
    pub ghast_wander: Option<Vector3<f32>>,
    pub ghast_move_delay: i32,
    /// Projectile produit ce tick (flèche tirée) — consommé par l'app via
    /// [`Mob::take_pending_projectile`].
    pub pending_projectile: Option<Projectile>,
    /// Recul à appliquer au joueur ce tick (`LivingEntity.knockback(0.4)`,
    /// mêlée) — consommé par `app/mobs.rs` via
    /// [`Mob::take_pending_knockback`].
    pub pending_knockback: Option<Vector3<f32>>,
    /// Casse de porte en cours (`BreakDoorGoal`, zombie/vindicator en hard) :
    /// position de la porte et ticks écoulés (0..`DOOR_BREAK_TICKS`).
    pub door_break_pos: Option<(i32, i32, i32)>,
    pub door_break_ticks: i32,
    /// `Zombie.canBreakDoors` (NBT `CanBreakDoors`, Zombie.java) : capacité
    /// initiale par espèce, réécrite par [`Mob::apply_goal_nbt`].
    pub can_break_doors: bool,
    /// Bloc porté par l'enderman (`EnderMan.DATA_CARRY_STATE`,
    /// EnderMan.java:77) : id de bloc (`defaultBlockState`) ou `None`.
    pub carried_block: Option<u16>,
    /// Tick de ciblage de l'enderman (`EnderMan.targetChangeTime`, l. 81) :
    /// 0 sans cible, sinon `tickCount` du ciblage.
    pub enderman_target_tick: i32,
    /// Tentatives de téléportation restantes ce tick (`EnderMan.hurt` :
    /// 1 pour les dégâts génériques/eau, 64 pour un projectile).
    pub enderman_teleport_tries: u8,
    /// Une téléportation a réussi ce tick : son `entity.enderman.teleport`
    /// et ses particules `PORTAL` sont émis par l'app.
    pub enderman_teleported: bool,
    /// Dernier tick du son `entity.enderman.stare` (`lastStareSound`,
    /// EnderMan.java:80) ; `i32::MIN` = jamais joué.
    pub enderman_last_stare_sound: i32,
    /// `Piglin.DATA_IS_DANCING` (Piglin.java:61) : danse de célébration.
    pub piglin_dancing: bool,
    /// Ticks de célébration restants (`PiglinAi.CELEBRATION_TIME`).
    pub piglin_celebration_ticks: i32,
    /// Ticks restants d'admiration d'un lingot d'or
    /// (`MemoryModuleType.ADMIRING_ITEM`, 120 ticks).
    pub piglin_admiring_ticks: i32,
    /// Ticks restants de `ADMIRING_DISABLED` après un coup du joueur (400).
    pub piglin_admiring_disabled: i32,
    /// Colère dirigée vers le joueur (`MemoryModuleType.ANGRY_AT`, 600).
    pub piglin_angry: bool,
    /// Objet tenu en main secondaire (`Piglin.holdInOffHand`) : id d'item.
    pub piglin_offhand: Option<u16>,
    /// Le lingot d'or admiré vient d'être rangé : la réponse de troc est
    /// tirée et lâchée ce tick (`PiglinAi.stopHoldingOffHandItem`).
    pub piglin_barter_pending: bool,
    /// Items de troc à faire apparaître (rempli par [`Mob::piglin_tick`]).
    pub pending_barter_drops: Vec<ItemStack>,
    /// Le joueur porte une armure en or ce tick (`PiglinAi.isWearingGold`,
    /// PiglinAi.java:550-559) : alimenté par l'app, lu par le ciblage.
    pub piglin_player_wearing_gold: bool,
    /// Le joueur tient un item `PIGLIN_LOVED` en main ce tick
    /// (`PiglinAi.isPlayerHoldingLovedItem`, l. 737-739) : son `entity.piglin.jealous`.
    pub piglin_player_holding_loved: bool,
    /// `HUNTED_RECENTLY` (PiglinAi.java:87, 684-686) : ticks restants avant
    /// de pouvoir relancer une chasse (600..=2400).
    pub piglin_hunted_recently: i32,
    /// `ATE_RECENTLY` (PiglinAi.java:95, 688-690) : 200 ticks.
    pub piglin_ate_recently: i32,
    /// `Piglin.cannotHunt` (`CannotHunt`, Piglin.java:74, 244-250).
    pub piglin_cannot_hunt: bool,
    /// `AbstractPiglin.isImmuneToZombification` (NBT `IsImmuneToZombification`).
    pub piglin_immune_to_zombification: bool,
    /// `AbstractPiglin.timeInOverworld` (l. 29, 84-97) : conversion à 300.
    pub piglin_time_in_overworld: i32,
    /// `Piglin.inventory` (`SimpleContainer(8)`, Piglin.java:73).
    pub piglin_inventory: Vec<ItemStack>,
    /// Cible de chasse (`ATTACK_TARGET` sur un hoglin, `StartHuntingHoglin`),
    /// rafraîchie par `assign_piglin_context`.
    pub piglin_hunt_target: Option<PiglinTarget>,
    /// Le hoglin chassé est mort depuis le dernier contexte : applique
    /// `RememberIfHoglinWasKilled` (HUNTED_RECENTLY) et la célébration.
    pub piglin_hunt_killed: bool,
    /// `NEAREST_VISIBLE_HUNTABLE_HOGLIN` (PiglinSpecificSensor.java:57, 95).
    pub piglin_nearest_huntable_hoglin: Option<PiglinTarget>,
    /// `NEAREST_VISIBLE_BABY_HOGLIN` (l. 53-54, 96) : monture des bébés.
    pub piglin_nearest_baby_hoglin: Option<PiglinTarget>,
    /// `NEAREST_VISIBLE_ZOMBIFIED` (l. 78-79, 97) : source de `AVOID_TARGET`.
    pub piglin_nearest_zombified: Option<PiglinTarget>,
    /// `AVOID_TARGET` : zombifié fui (5..7 s) ou hoglin qui surclasse.
    pub piglin_avoid_target: Option<PiglinTarget>,
    /// Durée restante de `AVOID_TARGET` (`AVOID_ZOMBIFIED_DURATION`, 100..140).
    pub piglin_avoid_ticks: i32,
    /// `VISIBLE_ADULT_PIGLIN_COUNT` (PiglinSpecificSensor.java:102) : compte
    /// des piglins/brutes adultes visibles (condition de `StartHuntingHoglin`).
    pub piglin_visible_adult_piglin_count: i32,
    /// `NEARBY_ADULT_PIGLINS` (l. 100) pour `broadcastAngerTarget` : index des
    /// adultes à ≤ 16 blocs (sans exigence de ligne de vue).
    pub piglin_nearby_adult_piglins: Vec<usize>,
    /// `NEAREST_VISIBLE_ADULT_PIGLINS` (l. 101) : index des adultes visibles
    /// (receveurs de `HUNTED_RECENTLY` au lancement d'une chasse).
    pub piglin_visible_adult_piglins: Vec<usize>,
    /// `VISIBLE_ADULT_HOGLIN_COUNT` (l. 103) : hoglins adultes visibles.
    pub piglin_visible_adult_hoglin_count: i32,
    /// `NEAREST_REPELLENT` (`PiglinSpecificSensor.findNearestRepellent`,
    /// l. 106-110) : bloc de feu des âmes à ≤ (8, 4, 8).
    pub piglin_nearest_repellent: Option<Vector3<f32>>,
    /// Compte à rebours du scan de répulsifs (senseur Vanilla : tous les
    /// 20 ticks, `Sensor.DEFAULT_SCAN_RATE`).
    pub piglin_repellent_scan: i32,
    /// Chasse lancée ce tick : l'app applique `broadcastAngerTarget` aux
    /// adultes proches (le tick d'un mob ne voit pas les autres).
    pub piglin_hunt_broadcast: Option<PiglinTarget>,
    /// `RIDE_TARGET` (monture de bébé, PiglinAi.java:161-165) : hoglin bébé.
    pub piglin_ride_target: Option<PiglinTarget>,
    /// Durée restante de `RIDE_TARGET` (200..600 ticks).
    pub piglin_ride_ticks: i32,
    /// Ticks avant le prochain tirage `RIDE_START_INTERVAL` (200..800).
    pub piglin_ride_check: i32,
    /// Le mob est passager d'un autre mob (`Entity.vehicle`) : index dans
    /// `App::mobs`. Le tick générique est suspendu, la position est synchronisée
    /// par l'app (pilier du pillager sur le Ravager et du bébé piglin sur le
    /// bébé hoglin).
    pub riding: Option<usize>,
    /// `CrossbowAttack`/`RangedCrossbowAttackGoal` : armement/tir.
    pub crossbow: CrossbowAttackState,
    /// Ticks de vision continue du `RangedCrossbowAttackGoal` (pillager).
    pub crossbow_see_time: i32,
    /// Cible acquise (`NearestAttackableTargetGoal.mustSee` / `Sensor` de
    /// piglin) : une fois acquise, la cible persiste hors ligne de vue.
    pub crossbow_acquired: bool,
    /// Délai avant le prochain recalcul de chemin du pillager (`updatePathDelay`,
    /// `PATHFINDING_DELAY_RANGE` 20..40).
    pub crossbow_path_delay: i32,
    /// `RandomStrollGoal.trigger()` (`forceTrigger = true`) : prochaine
    /// `canUse` d'errance sans tirage aléatoire (arrêt de `GuardianAttackGoal`).
    pub wander_force_trigger: bool,
    /// `Ravager` contrôlé par son premier passager : index du cavalier, pour
    /// `updateControlFlags` (les buts restent actifs si le cavalier est un
    /// raider, cf. Ravager.java:75-82).
    pub ravager_rider: Option<usize>,
    /// Le cavalier est dans `EntityTypeTags.RAIDERS` (pillager, vindicator,
    /// évocateur, illusionniste, sorcière, ravager).
    pub ravager_rider_is_raider: bool,
    /// Cible monstre du golem de fer (`NearestAttackableTargetGoal<Mob>`) —
    /// remplie par [`ai::assign_iron_golem_targets`] avant les ticks.
    pub iron_golem_target: Option<IronGolemTarget>,
    /// Cible monstre du golem de neige (`NearestAttackableTargetGoal<Mob>`,
    /// `instanceof Enemy`) — remplie par [`ai::assign_snow_golem_targets`].
    pub snow_golem_target: Option<IronGolemTarget>,
    /// Index du mob dans la slice `mobs` (renseigné par
    /// [`ai::assign_snow_golem_targets`] pour les golems de neige) : les
    /// boules de neige du golem excluent le tireur et peuvent toucher les
    /// autres mobs (`Projectile::owner_index`).
    pub self_index: Option<usize>,
    /// Coup porté à une autre créature ce tick (`IronGolem.doHurtTarget`) —
    /// consommé par `app/mobs.rs` via [`Mob::take_pending_mob_attack`].
    pub pending_mob_attack: Option<MobAttack>,
    /// Diffusions inter-mobs à appliquer au prochain `assign_brain_contexts`
    /// (hoglins, brutes) : le tick d'un mob ne voit pas les autres entités.
    pub brain_broadcasts: Vec<BrainBroadcast>,
}

impl AiState {
    /// Construit le sélecteur du mob depuis la table Vanilla
    /// `entity::ai::goals_for` (liste de `registerGoals()`, 1.20.1).
    pub fn new(kind: MobKind) -> Self {
        Self {
            goal_selector: GoalSelector::from_iter(
                ai::goals_for(kind)
                    .iter()
                    .map(|spec| (spec.priority, spec.goal)),
            ),
            target_selector: GoalSelector::from_iter(
                ai::target_goals_for(kind)
                    .iter()
                    .map(|spec| (spec.priority, TargetGoal::new(spec.kind))),
            ),
            target: None,
            sensing: Sensing::new(),
            last_hurt_by_mob: None,
            last_hurt_by_mob_timestamp: 0,
            last_hurt_mob: None,
            last_hurt_mob_timestamp: 0,
            owner_last_hurt_by: None,
            owner_last_hurt_mob: None,
            pending_target_alerts: Vec::new(),
            universal_anger: false,
            target_rng: 0x9E37_79B9,
            avoid_threat: None,
            avoid_speeds: None,
            active: None,
            walk_target: None,
            walk_timeout: 0,
            wander_pause: 0,
            attack_cooldown: 0,
            look_at_time: 0,
            tempt_calm_down: 0,
            breed_love_time: 0,
            follow_parent_recalc: 0,
            melee_last_can_use: i64::MIN,
            desired: Vector3::new(0.0, 0.0, 0.0),
            jump: false,
            mate_pos: None,
            nav: PathNavigation::new(),
            panic_ticks: 0,
            anger_ticks: 0,
            parent_pos: None,
            eat_ticks: 0,
            swell: 0,
            swell_dir: 0,
            jump_delay: 0,
            slime_yaw: 0.0,
            slime_dir_timer: 0,
            teleport_ticks: 0,
            stare_ticks: 0,
            look_dir: Vector3::new(1.0, 0.0, 0.0),
            look_ticks: 0,
            ranged: RangedAttackState::default(),
            blaze_step: 0,
            blaze_attack_time: 0,
            blaze_last_seen: 0,
            blaze_charged: false,
            ghast_charge: 0,
            ghast_wander: None,
            ghast_move_delay: 0,
            pending_projectile: None,
            pending_knockback: None,
            door_break_pos: None,
            door_break_ticks: 0,
            can_break_doors: matches!(
                kind,
                MobKind::Zombie
                    | MobKind::Husk
                    | MobKind::ZombieVillager
                    | MobKind::ZombifiedPiglin
                    | MobKind::Vindicator
            ),
            carried_block: None,
            enderman_target_tick: 0,
            enderman_teleport_tries: 0,
            enderman_teleported: false,
            enderman_last_stare_sound: i32::MIN,
            piglin_dancing: false,
            piglin_celebration_ticks: 0,
            piglin_admiring_ticks: 0,
            piglin_admiring_disabled: 0,
            piglin_angry: false,
            piglin_offhand: None,
            piglin_barter_pending: false,
            pending_barter_drops: Vec::new(),
            piglin_player_wearing_gold: false,
            piglin_player_holding_loved: false,
            piglin_hunted_recently: 0,
            piglin_ate_recently: 0,
            piglin_cannot_hunt: false,
            piglin_immune_to_zombification: false,
            piglin_time_in_overworld: 0,
            piglin_inventory: vec![ItemStack::EMPTY; PIGLIN_INVENTORY_SIZE],
            piglin_hunt_target: None,
            piglin_hunt_killed: false,
            piglin_nearest_huntable_hoglin: None,
            piglin_nearest_baby_hoglin: None,
            piglin_nearest_zombified: None,
            piglin_avoid_target: None,
            piglin_avoid_ticks: 0,
            piglin_visible_adult_piglin_count: 0,
            piglin_nearby_adult_piglins: Vec::new(),
            piglin_visible_adult_piglins: Vec::new(),
            piglin_visible_adult_hoglin_count: 0,
            piglin_nearest_repellent: None,
            piglin_repellent_scan: 0,
            piglin_hunt_broadcast: None,
            piglin_ride_target: None,
            piglin_ride_ticks: 0,
            piglin_ride_check: 0,
            riding: None,
            crossbow: CrossbowAttackState::default(),
            crossbow_see_time: 0,
            crossbow_acquired: false,
            crossbow_path_delay: 0,
            ravager_rider: None,
            ravager_rider_is_raider: false,
            wander_force_trigger: false,
            iron_golem_target: None,
            snow_golem_target: None,
            self_index: None,
            pending_mob_attack: None,
            brain_broadcasts: Vec::new(),
        }
    }

    /// Reconstruit le sélecteur pour une nouvelle espèce (`finishConversion` :
    /// nouveau `GoalSelector` d'une entité convertie).
    pub fn rebuild_goals_for(&mut self, kind: MobKind) {
        self.goal_selector = GoalSelector::from_iter(
            ai::goals_for(kind)
                .iter()
                .map(|spec| (spec.priority, spec.goal)),
        );
        self.target_selector = GoalSelector::from_iter(
            ai::target_goals_for(kind)
                .iter()
                .map(|spec| (spec.priority, TargetGoal::new(spec.kind))),
        );
        self.target = None;
        self.sensing = Sensing::new();
        self.pending_target_alerts.clear();
        self.active = None;
    }

    /// Retire tous les buts (tests de physique pure).
    pub fn clear_goals(&mut self) {
        self.goal_selector.remove_all_goals(|_| true);
        self.target_selector.remove_all_goals(|_| true);
        self.target = None;
        self.active = None;
    }

    /// Le mob a-t-il ce but de déplacement dans sa table ?
    pub fn has_goal(&self, goal: Goal) -> bool {
        self.goal_selector
            .available
            .iter()
            .any(|wrapped| *wrapped.get_goal() == goal)
    }

    /// Le mob a-t-il un but de ciblage de ce type dans son `targetSelector` ?
    pub fn has_target_goal(&self, predicate: impl Fn(&TargetGoalKind) -> bool) -> bool {
        self.target_selector
            .available
            .iter()
            .any(|wrapped| predicate(&wrapped.get_goal().kind))
    }

    /// Ce but est-il actif (sélecteur, ou choix manuel d'un Brain hors
    /// sélecteur via `active`) ?
    pub fn goal_is_active(&self, goal: Goal) -> bool {
        self.goal_selector.is_running_goal(&goal) || self.active == Some(goal)
    }
}

/// Variante de vache champignon (`MushroomCow.MushroomType`, 1.20.1).
///
/// `render::entity::variants` ne définit pas encore de variante mooshroom :
/// la donnée est portée par [`MobVariantData::mooshroom`] et le rendu garde la
/// texture de famille (`ModelKind::Mooshroom`) tant qu'aucune couche n'existe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MooshroomVariant {
    #[default]
    Red,
    Brown,
}

impl MooshroomVariant {
    /// `getSerializedName()` Vanilla (`red`/`brown`).
    pub fn name(self) -> &'static str {
        match self {
            MooshroomVariant::Red => "red",
            MooshroomVariant::Brown => "brown",
        }
    }

    /// Depuis la valeur NBT `Type` (nom court ou complet), inconnu → `Red`.
    pub fn from_name(name: &str) -> Self {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "brown" => MooshroomVariant::Brown,
            _ => MooshroomVariant::Red,
        }
    }
}

/// Données de variante Vanilla portées par un [`Mob`] (toutes optionnelles :
/// `Default` = aucune variante connue, donc texture historique de la famille).
///
/// Les valeurs sont remplies par l'import NBT
/// (`world::java_entity::apply_variant_nbt`) ou par le gameplay ; elles sont
/// relues par [`Mob::render_visuals`] pour construire
/// `render::entity::variants::EntityVisualData`. Les variantes que le module de
/// rendu ne sait pas encore représenter (collier de chat/loup, mooshroom)
/// restent exposées ici : les données sont prêtes pour la couche suivante.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MobVariantData {
    /// Robe de chat (`CatVariant`, 10 valeurs, NBT `variant`).
    pub cat: Option<CatVariant>,
    /// Collier de chat (`CollarColor`, `DyeColor` 0..15) — non représenté
    /// dans `EntityVariant` (la couche `cat_collar.png` existe côté rendu).
    pub cat_collar: Option<SheepColor>,
    /// Couleur de base du cheval (`Variant` & 255).
    pub horse_color: Option<HorseColor>,
    /// Marques du cheval (`Variant` >> 8 & 255).
    pub horse_marking: Option<HorseMarking>,
    /// Armure de cheval (`ArmorItem`, `ArmorItems[2]`).
    pub horse_armor: Option<HorseArmor>,
    /// Couleur de laine du mouton (`Color`, `DyeColor`).
    pub sheep_color: Option<SheepColor>,
    /// Mouton tondu (`Sheared`).
    pub sheep_sheared: Option<bool>,
    /// Perroquet (`Variant` int 0..4).
    pub parrot: Option<ParrotVariant>,
    /// Type biome du villageois (`VillagerData.type`), prime sur le biome
    /// inféré de [`Mob::villager`].
    pub villager_type: Option<VillagerType>,
    /// Profession (`VillagerData.profession`), prime sur `VillagerState`.
    pub villager_profession: Option<VillagerProfession>,
    /// Niveau (`VillagerData.level`), prime sur `VillagerState`.
    pub villager_level: Option<VillagerLevel>,
    /// Axolotl (`Variant` int 0..4).
    pub axolotl: Option<AxolotlVariant>,
    /// Poisson tropical (`Variant` empaqueté : motif | couleurs).
    pub tropical_fish: Option<TropicalFishVariant>,
    /// Renard rouge/neige (`Type` `red`/`snow`).
    pub fox: Option<FoxVariant>,
    /// Renard endormi (`Sleeping`).
    pub fox_sleeping: Option<bool>,
    /// Lapin (`RabbitType` int ; 99 = tueur).
    pub rabbit: Option<RabbitVariant>,
    /// Couleur de lama (`Variant` int 0..3).
    pub llama_color: Option<LlamaColor>,
    /// Décor de lama (`DecorItem` : tapis teinté).
    pub llama_decor: Option<LlamaDecor>,
    /// Lama marchand (`TraderLlama.isTraderLlama` ou fabriqué depuis `Type`).
    pub llama_trader: Option<bool>,
    /// Collier de loup (`CollarColor`) — non représenté dans `EntityVariant`.
    pub wolf_collar: Option<SheepColor>,
    /// Vache champignon (`Type` `red`/`brown`) — non représenté au rendu.
    pub mooshroom: Option<MooshroomVariant>,
    /// Golem de neige : citrouille sur la tête (`SnowGolem.Pumpkin`, booléen
    /// NBT). `None` = valeur par défaut de l'espèce (`true`) ; `Some(false)` =
    /// citrouille tondue (cisailles / distributeur).
    pub snow_golem_pumpkin: Option<bool>,
}

/// Chance de drop d'équipement Vanilla par défaut
/// (`Mob.DEFAULT_EQUIPMENT_DROP_CHANCE` = 0.085F, `Mob.java:117`).
pub const DEFAULT_EQUIPMENT_DROP_CHANCE: f32 = 0.085;

/// Un emplacement d'équipement d'un mob : pile moteur, métadonnées typées et
/// compound `ItemStack` Java d'origine.
///
/// `raw` est conservé pour que l'export réécrive uniquement `id`/`Count`
/// (et les champs de [`ItemMeta`]) sans perdre les clés inconnues de l'item
/// (`Trim`, `display.Lore`, `StoredEnchantments`, attributs de mods…).
#[derive(Clone, Debug, PartialEq)]
pub struct EquippedItem {
    /// Pile moteur (`ItemStack::EMPTY` pour un slot vide).
    pub stack: ItemStack,
    /// Vue typée du `tag` Java ; `None` si la pile n'a aucune métadonnée
    /// connue. Le NBT brut reste la source de vérité.
    pub meta: Option<ItemMeta>,
    /// Compound `ItemStack` Java d'origine (`{id, Count, tag, …}`), y compris
    /// pour un item inconnu du registre moteur.
    pub raw: Option<Tag>,
    /// `ArmorDropChances`/`HandDropChances` du slot (Vanilla 0.085).
    pub drop_chance: f32,
}

impl Default for EquippedItem {
    fn default() -> Self {
        Self {
            stack: ItemStack::EMPTY,
            meta: None,
            raw: None,
            drop_chance: DEFAULT_EQUIPMENT_DROP_CHANCE,
        }
    }
}

impl EquippedItem {
    /// Slot vide : aucune pile **et** aucun NBT d'origine. Un item Java
    /// inconnu du registre est conservé via `raw` et n'est donc pas « vide »
    /// (il sera réémis à l'identique à l'export, mais n'est pas rendu).
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty() && self.raw.is_none()
    }

    /// Id d'item moteur (`0` si inconnu/vide) — commodité pour le rendu.
    pub fn item_id(&self) -> u16 {
        if self.stack.is_empty() {
            0
        } else if self.stack.item {
            self.stack.id
        } else {
            crate::minecraft_data::item_for_block(self.stack.id).unwrap_or(0)
        }
    }
}

/// Équipement complet d'un mob (Vanilla `Mob.armorItems`/`handItems`).
///
/// Ordre Vanilla des listes NBT : `ArmorItems` = pieds, jambes, torse, tête ;
/// `HandItems` = main principale puis main secondaire. Tous les emplacements
/// sont vides par défaut (un mob généré est nu, cf. `new_mob_nbt`).
#[derive(Clone, Debug, PartialEq)]
pub struct EquippedItems {
    pub feet: EquippedItem,
    pub legs: EquippedItem,
    pub chest: EquippedItem,
    pub head: EquippedItem,
    pub main_hand: EquippedItem,
    pub off_hand: EquippedItem,
    /// Chances de drop des 4 slots d'armure (`ArmorDropChances`).
    pub armor_drop_chances: [f32; 4],
    /// Chances de drop des 2 mains (`HandDropChances`).
    pub hand_drop_chances: [f32; 2],
    /// Vrai dès que l'équipement a été lu depuis du NBT Java
    /// (`apply_equipment_nbt`). L'export ne réécrit les listes que dans ce cas
    /// (ou pour un mob généré) afin de préserver un `raw` importé non chargé.
    pub from_java: bool,
}

impl Default for EquippedItems {
    fn default() -> Self {
        Self {
            feet: EquippedItem::default(),
            legs: EquippedItem::default(),
            chest: EquippedItem::default(),
            head: EquippedItem::default(),
            main_hand: EquippedItem::default(),
            off_hand: EquippedItem::default(),
            armor_drop_chances: [DEFAULT_EQUIPMENT_DROP_CHANCE; 4],
            hand_drop_chances: [DEFAULT_EQUIPMENT_DROP_CHANCE; 2],
            from_java: false,
        }
    }
}

impl EquippedItems {
    /// Slots d'armure dans l'ordre Vanilla `ArmorItems`
    /// (pieds → tête).
    pub fn armor_slots(&self) -> [&EquippedItem; 4] {
        [&self.feet, &self.legs, &self.chest, &self.head]
    }

    /// Slots tenus dans l'ordre Vanilla `HandItems` (main → secondaire).
    pub fn hand_slots(&self) -> [&EquippedItem; 2] {
        [&self.main_hand, &self.off_hand]
    }

    /// Vrai si aucune armure ni objet tenu (les items inconnus comptent comme
    /// non vides : leur NBT est préservé même s'ils ne sont pas rendus).
    pub fn is_empty(&self) -> bool {
        self.armor_slots()
            .into_iter()
            .chain(self.hand_slots())
            .all(EquippedItem::is_empty)
    }

    /// Équipement de rendu (armures reconnues + objets tenus).
    pub fn render_equipment(&self) -> crate::render::entity::EntityEquipment {
        let armor = [
            (Some(self.feet.stack), self.feet.meta.as_ref()),
            (Some(self.legs.stack), self.legs.meta.as_ref()),
            (Some(self.chest.stack), self.chest.meta.as_ref()),
            (Some(self.head.stack), self.head.meta.as_ref()),
        ];
        let hands = [Some(self.main_hand.stack), Some(self.off_hand.stack)];
        let mut equipment =
            crate::render::entity::EntityEquipment::from_stacks_with_meta(armor, hands);
        // Reflet des objets tenus (`ItemInHandLayer` → `RenderType.glint`).
        for (held, equipped) in [
            (&mut equipment.main_hand, &self.main_hand),
            (&mut equipment.off_hand, &self.off_hand),
        ] {
            let name = crate::minecraft_data::item_name_by_id(held.item_id as u32);
            held.foil = crate::render::entity::glint::is_foil(name, equipped.meta.as_ref());
        }
        equipment
    }
}

// ── Warden (1.20.1) ─────────────────────────────────────────────────────────
// Port de `monster/warden/Warden.java`, `WardenAi.java`, `AngerLevel.java`,
// `AngerManagement.java` et des comportements `ai/behavior/warden/*`.
//
// Le moteur n'a pas de `Brain` : le Warden est piloté par une machine à états
// dédiée (`tick_warden`) qui reproduit les activités EMERGE → DIG / ROAR /
// FIGHT / INVESTIGATE / SNIFF / IDLE dans **cet ordre de priorité**.
//
// Écarts documentés :
//   · un seul suspect possible (le joueur) : `AngerManagement` est réduit à un
//     compteur `anger` (max 150) au lieu de la carte UUID → colère ;
//   · le journal de vibrations (`World::vibration_log`) ne porte pas l'entité
//     source : une vibration proche du joueur est attribuée au joueur, sinon
//     elle ne fait que fixer `disturbance` (pas de colère) ;
//   · l'effet `DARKNESS` est appliqué par l'app (`applyDarknessAround` :
//     rayon 20, toutes les 120 ticks) ; le `getId()` Vanilla n'existe pas,
//     la phase vaut donc `tickCount % 120` (un seul Warden réel) ;
//   · les animations (émergence, rugissement, reniflement, sonic boom) sont
//     **exposées** en ticks (`pose_ticks`, `*_animation`) mais le modèle de
//     rendu ne consomme que marche/regard (`models/warden.rs`).

/// Pose/activité du Warden (`Pose.EMERGING/DIGGING/ROARING/SNIFFING` + sonic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WardenPose {
    Standing,
    Emerging,
    Digging,
    Roaring,
    Sniffing,
    SonicBoom,
}

impl WardenPose {
    /// Pose extérieure (`isDiggingOrEmerging`) : hauteur 1.0, invulnérable,
    /// ne peut pas être poussé.
    pub fn is_digging_or_emerging(self) -> bool {
        matches!(self, WardenPose::Digging | WardenPose::Emerging)
    }
}

/// `WardenAi.DIGGING_DURATION` = `Mth.ceil(100.0F)`.
pub const WARDEN_DIGGING_DURATION: i32 = 100;
/// `WardenAi.EMERGE_DURATION` = `Mth.ceil(133.59999F)`.
pub const WARDEN_EMERGE_DURATION: i32 = 134;
/// `WardenAi.ROAR_DURATION` = `Mth.ceil(84.0F)`.
pub const WARDEN_ROAR_DURATION: i32 = 84;
/// `WardenAi.SNIFFING_DURATION` = `Mth.ceil(83.2F)`.
pub const WARDEN_SNIFFING_DURATION: i32 = 84;
/// `WardenAi.DIGGING_COOLDOWN`.
pub const WARDEN_DIGGING_COOLDOWN: i32 = 1200;
/// `Roar.TICKS_BEFORE_PLAYING_ROAR_SOUND`.
pub const WARDEN_ROAR_SOUND_DELAY: i32 = 25;
/// `Roar.ROAR_ANGER_INCREASE`.
pub const WARDEN_ROAR_ANGER_INCREASE: i32 = 20;
/// `SonicBoom.DURATION` = `Mth.ceil(60.0F)`.
pub const WARDEN_SONIC_BOOM_DURATION: i32 = 60;
/// `SonicBoom.COOLDOWN`.
pub const WARDEN_SONIC_BOOM_COOLDOWN: i32 = 40;
/// `SonicBoom.TICKS_BEFORE_PLAYING_SOUND` = `Mth.ceil(34.0D)`.
pub const WARDEN_SONIC_BOOM_SOUND_DELAY: i32 = 34;
/// `SonicBoom.DISTANCE_XZ`.
pub const WARDEN_SONIC_BOOM_DISTANCE_XZ: f32 = 15.0;
/// `SonicBoom.DISTANCE_Y`.
pub const WARDEN_SONIC_BOOM_DISTANCE_Y: f32 = 20.0;
/// `SonicBoom` : dégâts `10.0F`.
pub const WARDEN_SONIC_BOOM_DAMAGE: f32 = 10.0;
/// `SonicBoom.KNOCKBACK_HORIZONTAL`.
pub const WARDEN_SONIC_BOOM_KNOCKBACK_XZ: f32 = 2.5;
/// `SonicBoom.KNOCKBACK_VERTICAL`.
pub const WARDEN_SONIC_BOOM_KNOCKBACK_Y: f32 = 0.5;
/// `WardenAi.MELEE_ATTACK_COOLDOWN`.
pub const WARDEN_MELEE_ATTACK_COOLDOWN: i32 = 18;
/// `Warden.ATTACK_DAMAGE`.
pub const WARDEN_ATTACK_DAMAGE: f32 = 30.0;
/// `Warden.ATTACK_KNOCKBACK`.
pub const WARDEN_ATTACK_KNOCKBACK: f32 = 1.5;
/// `Warden.VIBRATION_COOLDOWN_TICKS`.
pub const WARDEN_VIBRATION_COOLDOWN: i32 = 40;
/// `AngerManagement.MAX_ANGER`.
pub const WARDEN_MAX_ANGER: i32 = 150;
/// `Warden.DEFAULT_ANGER`.
pub const WARDEN_DEFAULT_ANGER: i32 = 35;
/// `Warden.ON_HURT_ANGER_BOOST`.
pub const WARDEN_ON_HURT_ANGER_BOOST: i32 = 20;
/// `Warden.PROJECTILE_ANGER`.
pub const WARDEN_PROJECTILE_ANGER: i32 = 10;
/// `Warden.RECENT_PROJECTILE_TICK_THRESHOLD`.
pub const WARDEN_RECENT_PROJECTILE_TICKS: i32 = 100;
/// `AngerLevel.ANGRY.getMinimumAnger()`.
pub const WARDEN_ANGER_ANGRY: i32 = 80;
/// `AngerLevel.AGITATED.getMinimumAnger()`.
pub const WARDEN_ANGER_AGITATED: i32 = 40;
/// `Sniffing.ANGER_FROM_SNIFFING_MAX_DISTANCE_XZ`.
pub const WARDEN_SNIFF_ANGER_DISTANCE_XZ: f32 = 6.0;
/// `Sniffing.ANGER_FROM_SNIFFING_MAX_DISTANCE_Y`.
pub const WARDEN_SNIFF_ANGER_DISTANCE_Y: f32 = 20.0;

/// Niveau de colère (`AngerLevel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WardenAngerLevel {
    Calm,
    Agitated,
    Angry,
}

impl WardenAngerLevel {
    /// `AngerLevel.byAnger` (seuils 80 puis 40).
    pub fn by_anger(anger: i32) -> Self {
        if anger >= WARDEN_ANGER_ANGRY {
            WardenAngerLevel::Angry
        } else if anger >= WARDEN_ANGER_AGITATED {
            WardenAngerLevel::Agitated
        } else {
            WardenAngerLevel::Calm
        }
    }

    pub fn is_angry(self) -> bool {
        self == WardenAngerLevel::Angry
    }

    /// `AngerLevel.getAmbientSound`.
    pub fn ambient_sound(self) -> &'static str {
        match self {
            WardenAngerLevel::Calm => "entity.warden.ambient",
            WardenAngerLevel::Agitated => "entity.warden.agitated",
            WardenAngerLevel::Angry => "entity.warden.angry",
        }
    }

    /// `AngerLevel.getListeningSound`.
    pub fn listening_sound(self) -> &'static str {
        match self {
            WardenAngerLevel::Calm => "entity.warden.listening",
            WardenAngerLevel::Agitated | WardenAngerLevel::Angry => {
                "entity.warden.listening_angry"
            }
        }
    }
}

/// Son spatialisé demandé par le Warden ce tick (`entity.warden.*`), drainé
/// par `app/mobs.rs` (le moteur audio n'a pas de volume/pitch par entité).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WardenSound {
    pub name: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

/// État serveur du Warden (mémoire du `Brain` + `VibrationSystem.Data`).
#[derive(Clone, Debug)]
pub struct WardenState {
    /// Colère envers le joueur (`AngerManagement`, 0..=150).
    pub anger: i32,
    /// Horloge `customServerAiStep` : `angerManagement.tick` tous les 20 ticks.
    pub anger_tick: i32,
    pub pose: WardenPose,
    /// Ticks écoulés dans la pose courante (`AnimationState` accumulé).
    pub pose_ticks: i32,
    /// `DIG_COOLDOWN` restant (1200 après un combat / le spawn).
    pub dig_cooldown: i32,
    /// `SNIFF_COOLDOWN` restant (100..=200 après un reniflement).
    pub sniff_cooldown: i32,
    /// `VIBRATION_COOLDOWN` restant (40 après une vibration reçue).
    pub vibration_cooldown: i32,
    /// `TOUCH_COOLDOWN` restant (20 après un contact avec une entité,
    /// `Warden.doPush`).
    pub touch_cooldown: i32,
    /// `RECENT_PROJECTILE` restant (100 ticks).
    pub recent_projectile: i32,
    /// `ROAR_SOUND_DELAY` restant (25 avant le rugissement).
    pub roar_sound_delay: i32,
    /// `ROAR_SOUND_COOLDOWN` restant.
    pub roar_sound_cooldown: i32,
    /// `SONIC_BOOM_COOLDOWN` restant (40/200).
    pub sonic_cooldown: i32,
    /// `SONIC_BOOM_SOUND_DELAY` restant (34 avant le tir).
    pub sonic_sound_delay: i32,
    /// `SONIC_BOOM_SOUND_COOLDOWN` restant.
    pub sonic_sound_cooldown: i32,
    /// Un tir vient d'être effectué dans cette pose.
    pub sonic_fired: bool,
    /// `ATTACK_TARGET` (le joueur) acquis — `None` = aucune cible.
    pub attack_target: bool,
    /// `ROAR_TARGET` (rugissement en attente/actif).
    pub roar_target: bool,
    /// `DISTURBANCE_LOCATION` + expiration (`100` ticks).
    pub disturbance: Option<[i32; 3]>,
    pub disturbance_ticks: i32,
    /// Animation d'attaque restante (événement 4).
    pub attack_animation: i32,
    /// Animation de tentacules restante (événement 61).
    pub tendril_animation: i32,
    /// Animation de cœur restante (`heartAnimation`).
    pub heart_animation: i32,
    /// Dernière séquence de vibration traitée.
    pub last_vibration_seq: u64,
    /// `Warden.applyDarknessAround` demandé ce tick (l'app applique l'effet
    /// au joueur, qu'elle seule possède).
    pub pending_darkness: bool,
    /// Sons `entity.warden.*` à jouer ce tick.
    pub pending_sounds: Vec<WardenSound>,
}

impl WardenState {
    pub fn new() -> Self {
        Self {
            anger: 0,
            anger_tick: 0,
            pose: WardenPose::Standing,
            pose_ticks: 0,
            dig_cooldown: WARDEN_DIGGING_COOLDOWN,
            sniff_cooldown: 0,
            vibration_cooldown: 0,
            touch_cooldown: 0,
            recent_projectile: 0,
            roar_sound_delay: 0,
            roar_sound_cooldown: 0,
            sonic_cooldown: 0,
            sonic_sound_delay: 0,
            sonic_sound_cooldown: 0,
            sonic_fired: false,
            attack_target: false,
            roar_target: false,
            disturbance: None,
            disturbance_ticks: 0,
            attack_animation: 0,
            tendril_animation: 0,
            heart_animation: 0,
            last_vibration_seq: 0,
            pending_darkness: false,
            pending_sounds: Vec::new(),
        }
    }

    pub fn anger_level(&self) -> WardenAngerLevel {
        WardenAngerLevel::by_anger(self.anger)
    }

    /// `AngerManagement.increaseAnger` (plafond 150) + `WardenAi.setDigCooldown`.
    /// `play_listening` correspond au booléen de `increaseAngerAt`.
    pub fn increase_anger(&mut self, amount: i32, play_listening: bool) {
        self.anger = (self.anger + amount).clamp(0, WARDEN_MAX_ANGER);
        self.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
        // `Warden.playListeningSound` : son du niveau **après** l'augmentation,
        // jamais pendant ROARING.
        if play_listening && !self.roar_target && self.pose != WardenPose::Roaring {
            self.push_sound(self.anger_level().listening_sound(), 10.0);
        }
    }

    pub fn push_sound(&mut self, name: &'static str, volume: f32) {
        self.pending_sounds.push(WardenSound {
            name,
            volume,
            pitch: 1.0,
        });
    }

    /// `Warden.getHeartBeatDelay` : `40 − floor(clamp(anger/80,0,1) × 30)`.
    pub fn heartbeat_delay(&self) -> i32 {
        let f = (self.anger as f32 / WARDEN_ANGER_ANGRY as f32).clamp(0.0, 1.0);
        40 - (f * 30.0).floor() as i32
    }

    /// Pose haute de 1 bloc tant que le Warden creuse/émerge
    /// (`Warden.getDimensions`).
    pub fn is_short(&self) -> bool {
        self.pose.is_digging_or_emerging()
    }
}

impl Default for WardenState {
    fn default() -> Self {
        Self::new()
    }
}

/// Un mob vivant (monstre ou créature) : physique + IA.
#[derive(Clone, Debug)]
pub struct Mob {
    pub kind: MobKind,
    /// Centre de la base de l'AABB (position Vanilla de l'entité).
    pub position: Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au début du tick précédent
    /// (`ClientLevel.tickNonPassenger` → `setOldPosAndRot`), lue par
    /// `Entity.getPosition(partialTick)`.
    pub prev_position: Vector3<f32>,
    /// Vélocité en blocs/tick.
    pub velocity: Vector3<f32>,
    /// Rotation du corps en degrés (0 = +X, 90 = +Z).
    pub yaw: f32,
    /// `Entity.yRotO` : lacet au début du tick précédent.
    pub prev_yaw: f32,
    /// Rotation de la tête en degrés (suit le joueur / la marche).
    pub head_yaw: f32,
    /// `LivingEntity.yHeadRotO` : lacet de tête au tick précédent.
    pub prev_head_yaw: f32,
    /// Inclinaison de la tête en degrés (positif = regarde en bas).
    pub head_pitch: f32,
    /// `Entity.xRotO` : tangage de tête au tick précédent.
    pub prev_head_pitch: f32,
    /// Points de vie restants.
    pub health: f32,
    /// `LivingEntity.hurtTime` : ticks de coup restants (0 = intact). Posé à
    /// [`HURT_DURATION`] par le point unique de dégâts [`Mob::hurt`] et
    /// décrémenté à chaque tick (`LivingEntity.baseTick`, l. 394-396).
    pub hurt_time: i32,
    /// `LivingEntity.deathTime` : ticks écoulés depuis la mort (0..=`DEATH_TICKS`).
    /// Incrémenté par [`Mob::tick_death`] (`LivingEntity.tickDeath`, l. 538-543) ;
    /// le mob n'est retiré qu'à `death_time >= 20`.
    pub death_time: i32,
    /// Butin/XP/statistiques déjà crédités pour ce cadavre : empêche un double
    /// drop pendant les 20 ticks d'animation de mort (`LivingEntity.die`).
    pub death_loot_dropped: bool,
    /// `Entity.remainingFireTicks` : ticks de feu restants (0 = éteint).
    /// Une flèche Flamme embrase la cible de 5 s = 100 ticks ; 1 dégât
    /// `on_fire` tous les 20 ticks (`Entity.baseTick`).
    pub fire_ticks: i32,
    pub on_ground: bool,
    /// `Entity.horizontalCollision` : le dernier `move` a été bloqué
    /// horizontalement (Phantom : demi-tour + `speed = 0.1`, Phantom.java:372-375 ;
    /// `PhantomSweepAttackGoal` : retour en CIRCLE, l. 485).
    pub horizontal_collision: bool,
    /// `Entity.noGravity` (`isNoGravity`/`setNoGravity`, Entity.java:1098-1102) :
    /// la gravité de `LivingEntity.travel` est ignorée (`!isNoGravity()` →
    /// soustraction de 0.08 et `× 0.98` vertical). Piloté par
    /// `FlyingMoveControl` (`setNoGravity(true)` en MOVE_TO, remis à faux en
    /// WAIT seulement si `!hoversInPlace`) et forcé à vrai par le Vex.
    pub no_gravity: bool,
    /// Jour côté monde (`Level.isDay`, 0..12000 sur 24000) : alimenté par
    /// l'app avant `tick_ctx` pour la téléportation au soleil de l'enderman
    /// (`EnderMan.customServerAiStep`, EnderMan.java:238).
    pub world_daytime: bool,
    /// Règle `mobGriefing` (`GameRules.RULE_MOBGRIEFING`) : conditionne le
    /// ramassage/repose de bloc de l'enderman (EnderMan.java:422, 554).
    pub mob_griefing: bool,
    /// `Level.isRaining()` côté monde : conditionne le retour à la ruche
    /// (`Bee.wantsToEnterHive`, Bee.java:313-320) et la combustion au soleil.
    pub world_raining: bool,
    pub ai: AiState,
    /// Position de l'animation de marche (`WalkAnimationState.position`).
    pub limb_swing: f32,
    /// `WalkAnimationState.positionO` : phase au tick précédent.
    pub prev_limb_swing: f32,
    /// Vitesse de l'animation de marche (`WalkAnimationState.speed`).
    pub limb_swing_amount: f32,
    /// `WalkAnimationState.speedO` : amplitude au tick précédent.
    pub prev_limb_swing_amount: f32,
    pub age_ticks: i32,
    /// `Entity.getId()` pour la parité de cadence du `Mob.serverAiStep`
    /// (`(tick du monde + id) % 2`, Mob.java:721-728). Le moteur n'a pas de
    /// compteur global d'IDs d'entités : 0 par défaut (écart documenté) ;
    /// l'app ou les tests peuvent poser une autre valeur.
    pub entity_id: i32,
    /// Identifiant stable de ciblage (`EntityId::mob(uid)`), distinct de
    /// `entity_id` (parité de cadence, 0 par défaut) : alloué globalement à la
    /// construction par `entity::ai::entity_view::next_mob_uid()`.
    pub uid: u64,
    /// PRNG propre à l'entité (errance, dégâts 2-3, re-sélection) — champ
    /// ajouté à l'esquisse P5a pour rendre l'IA déterministe en test.
    pub rng: u32,
    /// Bébé (P5c) : échelle 0.5, AABB réduite, pas de reproduction.
    pub baby: bool,
    /// Ticks restants avant l'âge adulte (0 = adulte).
    pub baby_age: i32,
    /// Ticks de « love mode » restants (Vanilla `Animal.inLove`).
    pub in_love: i32,
    /// Ticks avant de pouvoir se reproduire (`Animal.setAge(6000)`).
    pub breed_cooldown: i32,
    /// Joueur ayant déclenché le love mode (`Animal.loveCause`, NBT
    /// `LoveCause`, UUID IntArray). Conservé même après `resetLove()` (Vanilla
    /// ne vide que `inLove`), remplacé au prochain `setInLove`.
    pub love_cause: Option<[i32; 4]>,
    /// Age forcé accumulé par le nourrissage d'un bébé
    /// (`AgeableMob.forcedAge`, NBT `ForcedAge`).
    pub forced_age: i32,
    /// `TamableAnimal.isTame()` (loup, chat, perroquet ; NBT `Owner`).
    pub tame: bool,
    /// `TamableAnimal.getOwnerUUID()` (NBT `Owner`, UUID IntArray).
    pub owner: Option<[i32; 4]>,
    /// `TamableAnimal.isOrderedToSit()` / `isInSittingPose()` (NBT `Sitting`).
    pub sitting: bool,
    /// `Ocelot.isTrusting()` (NBT `Trusting`). Un ocelot apprivoisé par
    /// confiance peut ensuite entrer en love.
    pub trusting: bool,
    /// `AbstractHorse.getTemper()` (NBT `Temper`, 0..=100 ; 30 pour le lama).
    pub horse_temper: i32,
    /// Taille du slime/magma cube (`Slime.getSize` : 1, 2 ou 4 au spawn,
    /// 1..=127). 4 par défaut (le plus grand ; PV du registre 16 = 4²) ; 1 pour
    /// les autres mobs. Les dimensions valent `0.255 × taille` × celles du
    /// registre (`Slime.getDimensions`, Slime.java:200-202).
    pub size: i32,
    /// UUID Java d'origine (`UUID` IntArray) pour les mobs importés ; permet
    /// de réécrire le bon NBT à l'export. `None` pour un mob natif.
    pub java_uuid: Option<[i32; 4]>,
    /// État villageois (métier, offres, réservations POI, mémoire d'IA) ;
    /// `None` pour toutes les autres espèces (cf. `entity::villager`).
    pub villager: Option<super::villager::VillagerState>,
    /// Guérison d'un villageois zombie (`ZombieVillager`) : timer, lanceur,
    /// potins/offres/XP et `VillagerData` transférés au villageois final.
    /// `None` pour toutes les autres espèces.
    pub zombie_conversion: Option<super::villager::ZombieVillagerConversion>,
    /// Effets de statut actifs (`LivingEntity.activeEffects`). Seuls les
    /// villageois zombies en ont besoin ici (faiblesse / force / nausée), mais
    /// le champ est générique et tické pour tous les mobs.
    pub effects: ActiveEffects,
    /// `LivingEntity.absorptionAmount` : points d'absorption restants
    /// (`AbsoptionMobEffect` : `4 × (amplificateur + 1)`), encaissés avant
    /// les PV par [`Mob::hurt_kind`].
    pub absorption: f32,
    /// Amplificateur d'Absorption dont le modificateur est déjà appliqué
    /// (`add/removeAttributeModifiers`), `None` sans effet.
    absorption_effect_amplifier: Option<i32>,
    /// Le tick courant a terminé une guérison : l'app joue
    /// `entity.zombie_villager.converted` (événement de niveau 1027 Vanilla).
    pub pending_villager_converted: bool,
    /// Boss runtime associé (`WorldsUi::bosses`), pour les dragons/withers.
    /// `None` pour tout autre mob et pour un boss pas encore attaché.
    pub boss_id: Option<u32>,
    /// Membre d'une vague de raid : survit à la purge `doMobSpawning=false`.
    pub raid: bool,
    /// Chef de patrouille / capitaine de raid (`PatrollingMonster.patrolLeader`,
    /// `Raider.isPatrolLeader`) : porte la bannière funeste en tête.
    pub patrol_leader: bool,
    /// Le dernier coup porté à ce mob vient du joueur (`Raider.die` exige
    /// `DamageSource.getEntity() instanceof Player` pour appliquer Bad Omen).
    pub hurt_by_player: bool,
    /// Dernière provenance de dégâts effectivement appliquée
    /// (`DamageSource` simplifié) — lue par le contexte de butin (éclair →
    /// bol de la tortue).
    pub last_damage_kind: DamageKind,
    /// Dernière entité tueuse identifiée (`DamageSource.getEntity()` simplifié)
    /// pour les conditions `entity_properties killer` (disques de creeper,
    /// creeper chargé, froglight).
    pub last_attacker_kind: Option<MobKind>,
    /// Variante de la grenouille tueuse si `last_attacker_kind == Frog`.
    pub last_frog_variant: Option<crate::entity::drops::FrogVariant>,
    /// Le dernier attaquant était un creeper chargé (`Creeper.isPowered()`).
    pub last_attacker_charged_creeper: bool,
    /// Variantes Vanilla (robe, couleurs, décor…) — `Default` = aucune
    /// information, le rendu garde la texture de famille.
    pub variants: MobVariantData,
    /// Équipement porté/tenu (`ArmorItems`/`HandItems` Java), vide par défaut.
    pub equipment: EquippedItems,
    /// État serveur du Warden (`Warden.java`/`WardenAi.java`) : `None` pour
    /// toutes les autres espèces.
    pub warden: Option<WardenState>,
    /// État Brain du Zoglin (`Zoglin.java`) : `None` pour les autres espèces.
    pub zoglin: Option<ZoglinState>,
    /// État Brain du Hoglin (`Hoglin.java`/`HoglinAi.java`) : `None` pour les
    /// autres espèces.
    pub hoglin: Option<HoglinState>,
    /// État Brain du PiglinBrute (`PiglinBruteAi.java`) : `None` pour les
    /// autres espèces.
    pub piglin_brute: Option<PiglinBruteState>,
    /// État serveur du Phantom (`Phantom.java`) : `None` pour les autres.
    pub phantom: Option<PhantomState>,
    /// État serveur de l'abeille (`Bee.java`) : `None` pour les autres.
    pub bee: Option<BeeState>,
    /// État serveur de la chauve-souris (`Bat.java`) : `None` pour les autres.
    pub bat: Option<BatState>,
    /// `FlyingMoveControl` pour perroquet (`10, false`), abeille (`20, true`)
    /// et wither (`10, false`) ; configuration par défaut inutilisée pour les
    /// autres espèces (`FlyingMoveControl.java`, constructeurs des mobs).
    pub flying_control: FlyingMoveControl,
    /// `FlyingPathNavigation` simplifiée (cible + `speedModifier`, cf.
    /// `pathfinding.rs`) pour les buts volants (perroquet, wither).
    pub fly_nav: super::pathfinding::FlyingPathNavigation,
    /// `Creeper.DATA_IS_POWERED` (Creeper.java:46, 181-183) : foudre.
    pub powered: bool,
    /// `Creeper.explosionRadius` (Creeper.java:51, 103, 114-116).
    pub explosion_radius: f32,
    /// Sons à jouer par l'app ce tick (`entity.creeper.primed`,
    /// `entity.phantom.swoop`, `entity.bee.pollinate`…).
    pub pending_mob_sounds: Vec<(&'static str, f32)>,
    /// Le Warden a terminé son activité DIGGING : `Digging.stop` fait
    /// `remove(DISCARDED)` (aucun butin/XP, pas d'animation de mort). L'app
    /// retire le mob après le tick (`app/mobs.rs`).
    pub discarded: bool,
    /// Support de la laisse (`Mob.leashHolder`, 1.20.1) : joueur ou nœud de
    /// clôture (`entity::leash`). `None` = mob non attaché.
    pub leash: Option<super::leash::LeashHolder>,
    /// Laisse lâchée pendant le tick (rupture `> 10` ou mort du support),
    /// consommée par `app::mobs` qui fait apparaître l'item `lead`.
    pub pending_lead_drop: bool,
    /// Attribut `MAX_HEALTH` de base (`AbstractHorse.createAttributes` /
    /// `Horse.randomizeAttributes`, `Horse.java:43-47`).
    pub horse_max_health: f32,
    /// Attribut `MOVEMENT_SPEED` de base (`generateSpeed`,
    /// `AbstractHorse.java:981-983`).
    pub horse_movement_speed: f32,
    /// Attribut `JUMP_STRENGTH` de base (`generateJumpStrength`,
    /// `AbstractHorse.java:977-979`).
    pub horse_jump_strength: f32,
    /// `AbstractHorse.isTamed()` (NBT `Tame`, `AbstractHorse.java:806`).
    pub horse_tamed: bool,
    /// `AbstractHorse.getOwnerUUID()` (NBT `Owner`, UUID IntArray).
    pub horse_owner: Option<[i32; 4]>,
    /// `AbstractHorse.isSaddled()` (`Inventory` slot 0).
    pub horse_saddled: bool,
    /// `AbstractChestedHorse.hasChest()` : débloque les 15 slots de stockage.
    pub horse_chest: bool,
    /// Coffre de cheval (`AbstractHorse.inventory`, 15 slots) : selle et
    /// armure sont portées par [`MobVariantData::horse_armor`] et
    /// [`Self::horse_saddled`].
    pub horse_storage: Vec<ItemStack>,
    /// `AbstractHorse.playerJumpPendingScale` (0 = aucun saut en attente).
    pub horse_jump_pending: f32,
    /// `AbstractHorse.isJumping` (saut du cavalier exécuté, réinitialisé au
    /// contact du sol).
    pub horse_jumping: bool,
    /// État `SpellcasterIllager` de l'Evoker (`None` pour les autres espèces).
    pub evoker: Option<EvokerState>,
    /// État du Vex (`None` pour les autres espèces).
    pub vex: Option<VexState>,
    /// État de la Witch (`None` pour les autres espèces).
    pub witch: Option<WitchState>,
    /// État du Ravager (`None` pour les autres espèces).
    pub ravager: Option<RavagerState>,
    /// État du golem de fer (`None` pour les autres espèces).
    pub iron_golem: Option<IronGolemState>,
    /// État du lama (`Llama.didSpit`) — `None` pour les autres espèces.
    pub llama: Option<LlamaState>,
    /// État du shulker (`Peek`/`AttachFace`/`ShulkerAttackGoal`) — `None`
    /// pour les autres espèces.
    pub shulker: Option<ShulkerState>,
    /// État du gardien (`GuardianAttackGoal`/faisceau) — `None` pour les
    /// autres espèces.
    pub guardian: Option<GuardianState>,
    /// Vex invoqués ce tick (consommés par `app::mobs::update_mobs`).
    pub pending_summons: Vec<SummonSpawn>,
    /// Crocs invoqués ce tick (consommés par l'app → `entity::projectile`).
    pub pending_fangs: Vec<FangSpawn>,
    /// Sons à jouer ce tick par l'app (`entity.*`, volume 1, pitch 1).
    pub pending_sounds: Vec<&'static str>,
    /// Sons à jouer ce tick avec volume/pitch explicites
    /// (`playSound(name, source, vol, pitch)` Vanilla : lama, shulker,
    /// golem de neige, noyé, sorcière, gardien).
    pub pending_sound_events: Vec<MobSoundEvent>,
    /// Poison de morsure d'araignée des cavernes à appliquer au joueur ce
    /// tick (`CaveSpider.doHurtTarget`, durée en ticks) — consommé par
    /// `app::mobs::update_mobs`.
    pub pending_player_poison_ticks: i32,
    /// `ElderGuardian.customServerAiStep` : effet `DIG_SLOWDOWN` à appliquer
    /// au joueur (survie/aventure, ≤ 50 blocs) — consommé par l'app.
    pub pending_elder_guardian_curse: bool,
    /// Particules à émettre ce tick par l'app.
    pub pending_particles: Vec<MobParticle>,
    /// Mouton bleu à teindre en rouge (`wololoTarget`) : index dans `self.mobs`.
    pub pending_wololo_target: Option<usize>,
    /// `Entity.stuckSpeedMultiplier` : facteur `makeStuckInBlock` posé par
    /// `SweetBerryBushBlock`/`PowderSnowBlock.entityInside` (scan des blocs
    /// traversés en fin de `move`) et consommé au déplacement du tick suivant.
    pub stuck_speed_multiplier: Vector3<f32>,
    /// `Entity.isInPowderSnow` : vrai si l'AABB intersecte de la poudreuse au
    /// dernier `checkInsideBlocks` (remis à faux au début du tick suivant).
    pub in_powder_snow: bool,
    /// Blocs de poudreuse traversés à détruire ce tick (`PowderSnowBlock.
    /// entityInside` : entité en feu + `mobGriefing` + `mayInteract`), drainés
    /// par `app::mobs::update_mobs` (écriture monde + son/particules).
    pub pending_powder_snow_breaks: Vec<(i32, i32, i32)>,
}

// ── Attributs Vanilla d'`AbstractHorse` ─────────────────────────────────────
/// `AbstractHorse.MIN_MOVEMENT_SPEED` : `generateSpeed(0, 0, 0)` = 0.1125.
pub const MIN_HORSE_MOVEMENT_SPEED: f32 = 0.1125;
/// `AbstractHorse.MAX_MOVEMENT_SPEED` : `generateSpeed(1, 1, 1)` = 0.3375.
pub const MAX_HORSE_MOVEMENT_SPEED: f32 = 0.3375;
/// `AbstractHorse.MIN_JUMP_STRENGTH` = 0.4.
pub const MIN_HORSE_JUMP_STRENGTH: f32 = 0.4;
/// `AbstractHorse.MAX_JUMP_STRENGTH` = 1.0.
pub const MAX_HORSE_JUMP_STRENGTH: f32 = 1.0;
/// `generateSpeed` (`AbstractHorse.java:981-983`) :
/// `(0.45 + 0.3·r1 + 0.3·r2 + 0.3·r3) × 0.25`.
pub fn generate_horse_speed(r1: f32, r2: f32, r3: f32) -> f32 {
    ((0.45 + r1 * 0.3 + r2 * 0.3 + r3 * 0.3) * 0.25)
        .clamp(MIN_HORSE_MOVEMENT_SPEED, MAX_HORSE_MOVEMENT_SPEED)
}

/// `generateJumpStrength` (`AbstractHorse.java:977-979`) :
/// `0.4 + 0.2·r1 + 0.2·r2 + 0.2·r3`.
pub fn generate_horse_jump_strength(r1: f32, r2: f32, r3: f32) -> f32 {
    (0.4 + r1 * 0.2 + r2 * 0.2 + r3 * 0.2)
        .clamp(MIN_HORSE_JUMP_STRENGTH, MAX_HORSE_JUMP_STRENGTH)
}

/// `AbstractHorse.generateMaxHealth` (`AbstractHorse.java:973-975`) :
/// `15 + nextInt(8) + nextInt(9)` → 15..30.
pub fn generate_horse_max_health(r1: u32, r2: u32) -> f32 {
    15.0 + r1 as f32 + r2 as f32
}

/// Attributs de naissance d'un équidé (`finalizeSpawn` →
/// `randomizeAttributes`). Seul `Horse` tire vitesse/jump/santé ; les autres
/// prennent les valeurs de `createAttributes` (`0.175`/`0.5` pour les espèces
/// à coffre, `0.2`/jump aléatoire pour les chevaux squelettes/zombies).
pub fn horse_spawn_attributes(kind: MobKind, rng: &mut u32) -> (f32, f32, f32) {
    use crate::entity::{rand01, rand_int};
    match kind {
        MobKind::Horse => {
            let max_health =
                generate_horse_max_health(rand_int(rng, 8), rand_int(rng, 9));
            let speed =
                generate_horse_speed(rand01(rng), rand01(rng), rand01(rng));
            let jump =
                generate_horse_jump_strength(rand01(rng), rand01(rng), rand01(rng));
            (max_health, speed, jump)
        }
        MobKind::Donkey | MobKind::Mule | MobKind::Llama | MobKind::TraderLlama => {
            (kind.max_health(), 0.175, 0.5)
        }
        MobKind::SkeletonHorse | MobKind::ZombieHorse => {
            let jump = generate_horse_jump_strength(rand01(rng), rand01(rng), rand01(rng));
            (15.0, 0.2, jump)
        }
        _ => (kind.max_health(), 0.0, 0.0),
    }
}

/// `AbstractHorse.createOffspringAttribute` (`AbstractHorse.java:869-890`) :
/// moyenne des parents + mutation `±0.15·(max−min)`, symétrique aux bornes.
pub fn create_offspring_attribute(
    parent_a: f32,
    parent_b: f32,
    min: f32,
    max: f32,
    r1: f32,
    r2: f32,
    r3: f32,
) -> f32 {
    let a = parent_a.clamp(min, max);
    let b = parent_b.clamp(min, max);
    let d0 = 0.15 * (max - min);
    let d1 = (a - b).abs() + d0 * 2.0;
    let d2 = (a + b) / 2.0;
    let d3 = (r1 + r2 + r3) / 3.0 - 0.5;
    let d4 = d2 + d1 * d3;
    if d4 > max {
        max - (d4 - max)
    } else if d4 < min {
        min + (min - d4)
    } else {
        d4
    }
}

/// Hérite les trois attributs d'un équidé (`setOffspringAttributes`).
pub fn inherit_horse_attributes(
    max_a: f32,
    speed_a: f32,
    jump_a: f32,
    max_b: f32,
    speed_b: f32,
    jump_b: f32,
    rng: &mut u32,
) -> (f32, f32, f32) {
    use crate::entity::rand01;
    let max = create_offspring_attribute(
        max_a,
        max_b,
        15.0,
        30.0,
        rand01(rng),
        rand01(rng),
        rand01(rng),
    );
    let speed = create_offspring_attribute(
        speed_a,
        speed_b,
        MIN_HORSE_MOVEMENT_SPEED,
        MAX_HORSE_MOVEMENT_SPEED,
        rand01(rng),
        rand01(rng),
        rand01(rng),
    );
    let jump = create_offspring_attribute(
        jump_a,
        jump_b,
        MIN_HORSE_JUMP_STRENGTH,
        MAX_HORSE_JUMP_STRENGTH,
        rand01(rng),
        rand01(rng),
        rand01(rng),
    );
    (max, speed, jump)
}

/// `BlockTags.ENDERMAN_HOLDABLE` (1.20.1) approché par le registre moteur :
/// les blocs naturels que l'enderman peut porter. Les blocs absents du
/// registre (boue, fleurs exotiques…) sont ignorés — écart documenté.
pub fn is_enderman_holdable(block: u16) -> bool {
    let name = crate::minecraft_data::block_name(block);
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        name,
        "grass_block"
            | "dirt"
            | "coarse_dirt"
            | "podzol"
            | "sand"
            | "red_sand"
            | "gravel"
            | "clay"
            | "stone"
            | "granite"
            | "diorite"
            | "andesite"
            | "deepslate"
            | "tuff"
            | "moss_block"
            | "mushroom_stem"
            | "brown_mushroom_block"
            | "red_mushroom_block"
            | "pumpkin"
            | "carved_pumpkin"
            | "melon"
            | "cactus"
            | "bamboo"
            | "sugar_cane"
            | "netherrack"
            | "crimson_nylium"
            | "warped_nylium"
            | "crimson_fungus"
            | "warped_fungus"
    )
}

/// `IronGolem.Crackiness.byFraction` (l. 316-329) : niveau de fissuration
/// 0 = HIGH (< 0.25), 1 = MEDIUM, 2 = LOW, 3 = NONE (≥ 0.75). Comparaison
/// d'égalité uniquement (l'énumération Vanilla n'est pas exposée au rendu ici).
fn iron_golem_crackiness(health: f32, max_health: f32) -> u8 {
    if max_health <= 0.0 {
        return 3;
    }
    let fraction = health / max_health;
    for (index, step) in IRON_GOLEM_CRACK_STEPS.iter().enumerate() {
        if fraction < *step {
            return index as u8;
        }
    }
    3
}

/// `IronGolem.doHurtTarget` (l. 169-171) : `f = ATTACK_DAMAGE` ; si
/// `(int)f > 0`, `f1 = f / 2 + random.nextInt((int)f)`. Avec 15 → 7.5 + 0..14.
fn iron_golem_attack_damage(rng: &mut u32) -> f32 {
    IRON_GOLEM_ATTACK_DAMAGE / 2.0
        + rand_int(rng, IRON_GOLEM_ATTACK_DAMAGE as u32) as f32
}

/// `doHurtTarget` (l. 176-181) : `0.4 × (1 − knockbackResistance)`. Le joueur
/// et les mobs du moteur ont une résistance nulle (le golem ne l'applique pas
/// à sa propre `KNOCKBACK_RESISTANCE` 1.0, qui concerne les coups reçus).
const KNOCKBACK_VERTICAL_BOOST: f32 = 0.4;

/// `Enemy` (`net.minecraft.world.entity.monster.Enemy`) : tous les monstres du
/// registre sauf le creeper, que le golem de fer exclut explicitement
/// (`IronGolem.java:76-78` : `instanceof Enemy && !(instanceof Creeper)`).
pub fn is_enemy_kind(kind: MobKind) -> bool {
    kind.category() == crate::entity::registry::MobCategory::Monster
        && kind != MobKind::Creeper
}

/// Prédicat `instanceof Enemy` complet (golem de neige, `SnowGolem.java:57-59`
/// — creeper inclus, contrairement au golem de fer).
pub fn is_enemy_instance(kind: MobKind) -> bool {
    kind.category() == crate::entity::registry::MobCategory::Monster
}

/// `GuardianAttackGoal.tick` (l. 381-393) : montant `indirectMagic`
/// `1.0F` + 2 en Hard + 2 pour l'ancien.
pub fn guardian_indirect_magic_damage(elder: bool, difficulty: i32) -> f32 {
    let mut f = GUARDIAN_INDIRECT_MAGIC_BASE;
    if difficulty == 3 {
        f += GUARDIAN_INDIRECT_MAGIC_HARD_BONUS;
    }
    if elder {
        f += GUARDIAN_INDIRECT_MAGIC_ELDER_BONUS;
    }
    f
}

/// `Attributes.ATTACK_DAMAGE` du gardien : 6 (Guardian.java:88) / 8
/// (ElderGuardian.java:36).
pub fn guardian_mob_attack_damage(elder: bool) -> f32 {
    if elder {
        ELDER_GUARDIAN_ATTACK_DAMAGE
    } else {
        GUARDIAN_ATTACK_DAMAGE
    }
}

/// `CaveSpider.doHurtTarget` (l. 34-43) : Poison 7 s Normal, 15 s Hard,
/// 0 en Facile/Paisible (durée en ticks, amplificateur 0).
pub fn cave_spider_poison_ticks(difficulty: i32) -> i32 {
    match difficulty {
        2 => CAVE_SPIDER_POISON_SECONDS_NORMAL * 20,
        3 => CAVE_SPIDER_POISON_SECONDS_HARD * 20,
        _ => 0,
    }
}

/// `Direction.getOpposite()` pour les faces moteur.
fn face_opposite(face: Face) -> Face {
    match face {
        Face::Down => Face::Up,
        Face::Up => Face::Down,
        Face::North => Face::South,
        Face::South => Face::North,
        Face::West => Face::East,
        Face::East => Face::West,
    }
}

/// `Direction.Axis` d'une face (`Shulker.getAttachFace().getAxis()`).
fn shulker_face_axis(face: Face) -> projectile::DirectionAxis {
    match face {
        Face::East | Face::West => projectile::DirectionAxis::X,
        Face::Up | Face::Down => projectile::DirectionAxis::Y,
        Face::North | Face::South => projectile::DirectionAxis::Z,
    }
}

/// `Shulker.isPositionBlocked` (l. 326-333) : non aérien, sauf un piston en
/// mouvement sur la position courante du shulker (`own`).
fn shulker_position_blocked(
    world: &World,
    pos: (i32, i32, i32),
    own: (i32, i32, i32),
) -> bool {
    let state = world.get_state_world(pos.0, pos.1, pos.2);
    if crate::world::block::is_air_state(state) {
        return false;
    }
    let name = crate::minecraft_data::block_name(
        crate::world::block::block_of_state(state),
    );
    !(name == "moving_piston" && pos == own)
}

/// `Level.loadedAndEntityCanStandOnFace` (Shulker.canStayAt) : chunk chargé
/// et face `face` pleine de la forme de collision du bloc.
fn shulker_loaded_can_stand_on_face(
    world: &World,
    support: (i32, i32, i32),
    face: Face,
) -> bool {
    let cx = support.0.div_euclid(16);
    let cz = support.2.div_euclid(16);
    if world.get_chunk(cx, cz).is_none() {
        return false;
    }
    let boxes =
        crate::physics::collision::block_collision_boxes_for_state_at(
            world, support.0, support.1, support.2,
        );
    crate::world::block_model::is_face_full(boxes, face)
}

/// `Shulker.getProgressAabb(direction, f)` (l. 246-248) : cube de bloc étiré
/// de `f` le long de `direction` et dégonflé de `1e-6`.
fn shulker_progress_aabb(direction: Face, f: f32, pos: (i32, i32, i32)) -> Aabb {
    let mut min = [pos.0 as f32, pos.1 as f32, pos.2 as f32];
    let mut max = [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0];
    match direction {
        Face::East => max[0] += f,
        Face::West => min[0] -= f,
        Face::Up => max[1] += f,
        Face::Down => min[1] -= f,
        Face::South => max[2] += f,
        Face::North => min[2] -= f,
    }
    let eps = 1.0e-6;
    Aabb {
        min: Point3::new(min[0] + eps, min[1] + eps, min[2] + eps),
        max: Point3::new(max[0] - eps, max[1] - eps, max[2] - eps),
    }
}

/// `Level.noCollision(entity, aabb)` : aucune boîte de collision de bloc
/// n'intersecte l'AABB (mêmes bornes que la collision du joueur).
fn shulker_aabb_collides(world: &World, aabb: &Aabb) -> bool {
    let eps = 1.0e-6;
    let min_x = (aabb.min.x - eps).floor() as i32;
    let max_x = (aabb.max.x + eps).floor() as i32;
    let min_y = (aabb.min.y - eps).floor() as i32;
    let max_y = (aabb.max.y + eps).floor() as i32;
    let min_z = (aabb.min.z - eps).floor() as i32;
    let max_z = (aabb.max.z + eps).floor() as i32;
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            for z in min_z..=max_z {
                for b in crate::physics::collision::block_collision_boxes_for_state_at(
                    world, x, y, z,
                ) {
                    let block_aabb = Aabb {
                        min: Point3::new(
                            x as f32 + b[0],
                            y as f32 + b[1],
                            z as f32 + b[2],
                        ),
                        max: Point3::new(
                            x as f32 + b[3],
                            y as f32 + b[4],
                            z as f32 + b[5],
                        ),
                    };
                    if aabb.intersects(&block_aabb) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// `SnowLayerBlock.canSurvive` (SnowLayerBlock.java:72-81) : tags
/// `snow_layer_cannot_survive_on` (ice, packed_ice, barrier) et
/// `snow_layer_can_survive_on` (honey_block, soul_sand, mud), sinon face
/// supérieure pleine du bloc dessous ou neige `layers=8`.
fn snow_layer_can_survive(world: &World, x: i32, y: i32, z: i32) -> bool {
    let below_state = world.get_state_world(x, y - 1, z);
    let below_name = crate::minecraft_data::block_name(
        crate::world::block::block_of_state(below_state),
    );
    if matches!(below_name, "ice" | "packed_ice" | "barrier") {
        return false;
    }
    if matches!(below_name, "honey_block" | "soul_sand" | "mud") {
        return true;
    }
    let boxes = crate::physics::collision::block_collision_boxes_for_state_at(
        world,
        x,
        y - 1,
        z,
    );
    crate::world::block_model::is_face_full(boxes, Face::Up)
        || (below_name == "snow"
            && crate::world::block::property(below_state, "layers") == Some("8"))
}

/// `ArmorMaterials.GOLD` : nom d'item d'armure en or (`ArmorItem.getMaterial`,
/// PiglinAi.java:550-559).
pub fn is_gold_armor_name(item_name: &str) -> bool {
    let name = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
    matches!(
        name,
        "golden_helmet" | "golden_chestplate" | "golden_leggings" | "golden_boots"
    )
}

/// `PiglinSpecificSensor.findNearestRepellent` (l. 106-110) :
/// `BlockPos.findClosestMatch(blockPosition(), 8, 4, isValidRepellent)`.
/// Le campfire des âmes doit être allumé (`CampfireBlock.isLitCampfire`).
fn find_nearest_piglin_repellent(world: &World, position: Vector3<f32>) -> Option<Vector3<f32>> {
    let bx = position.x.floor() as i32;
    let by = position.y.floor() as i32;
    let bz = position.z.floor() as i32;
    let mut best: Option<(f32, Vector3<f32>)> = None;
    for x in (bx - PIGLIN_REPELLENT_RANGE_H)..=(bx + PIGLIN_REPELLENT_RANGE_H) {
        for y in (by - PIGLIN_REPELLENT_RANGE_V)..=(by + PIGLIN_REPELLENT_RANGE_V) {
            for z in (bz - PIGLIN_REPELLENT_RANGE_H)..=(bz + PIGLIN_REPELLENT_RANGE_H) {
                let state = world.get_state_world(x, y, z);
                let name = crate::minecraft_data::block_name(crate::world::block::block_of_state(
                    state,
                ));
                if !is_piglin_repellent_block(name) {
                    continue;
                }
                if name.ends_with("soul_campfire")
                    && crate::world::block::property(state, "lit") != Some("true")
                {
                    continue;
                }
                let pos = Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
                let d2 = (pos - position).magnitude2();
                if best.map_or(true, |(bd, _)| d2 < bd) {
                    best = Some((d2, pos));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Tag `BlockTags.HOGLIN_REPELLENTS` (`VanillaBlockTagsProvider.java:103`) :
/// `warped_fungus`, `potted_warped_fungus`, `nether_portal`, `respawn_anchor`.
pub fn is_hoglin_repellent_block(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        name,
        "warped_fungus" | "potted_warped_fungus" | "nether_portal" | "respawn_anchor"
    )
}

/// `HoglinSpecificSensor.findNearestRepellent` (l. 52-56) :
/// `BlockPos.findClosestMatch(blockPosition(), 8, 4, #hoglin_repellents)`.
/// Position de recherche = centre bas du bloc (`Vec3::atBottomCenterOf`).
pub(crate) fn find_nearest_hoglin_repellent(
    world: &World,
    position: Vector3<f32>,
) -> Option<Vector3<f32>> {
    let bx = position.x.floor() as i32;
    let by = position.y.floor() as i32;
    let bz = position.z.floor() as i32;
    let mut best: Option<(f32, Vector3<f32>)> = None;
    for x in (bx - HOGLIN_REPELLENT_RANGE_H)..=(bx + HOGLIN_REPELLENT_RANGE_H) {
        for y in (by - HOGLIN_REPELLENT_RANGE_V)..=(by + HOGLIN_REPELLENT_RANGE_V) {
            for z in (bz - HOGLIN_REPELLENT_RANGE_H)..=(bz + HOGLIN_REPELLENT_RANGE_H) {
                let state = world.get_state_world(x, y, z);
                let name = crate::minecraft_data::block_name(crate::world::block::block_of_state(
                    state,
                ));
                if !is_hoglin_repellent_block(name) {
                    continue;
                }
                let pos = Vector3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5);
                let d2 = (pos - position).magnitude2();
                if best.map_or(true, |(bd, _)| d2 < bd) {
                    best = Some((d2, pos));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Pile d'item par nom (`items.json`), pour l'équipement de spawn et les
/// récompenses d'IA. `None` si l'item n'est pas dans les données.
fn item_stack_by_name(name: &str, count: u8) -> Option<ItemStack> {
    crate::minecraft_data::item_id_by_name(name)
        .and_then(|id| u16::try_from(id).ok())
        .map(|id| ItemStack::new_item(id, count))
}

/// `PiglinAi.isZombified` (PiglinAi.java:757-759) : `ZOMBIFIED_PIGLIN` ou
/// `ZOGLIN`.
pub fn is_zombified_kind(kind: MobKind) -> bool {
    matches!(kind, MobKind::ZombifiedPiglin | MobKind::Zoglin)
}

/// `EntityTypeTags.RAIDERS` (1.20.1) : illagers, sorcière et ravager. Sert à
/// `Ravager.updateControlFlags` (Ravager.java:75-82).
pub fn is_raider_kind(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Pillager
            | MobKind::Vindicator
            | MobKind::Evoker
            | MobKind::Illusioner
            | MobKind::Witch
            | MobKind::Ravager
    )
}

/// Emplacements d'équipement Vanilla (`EquipmentSlot`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EquipmentSlot {
    MainHand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
}

/// Nom d'item d'une pile (sans préfixe `minecraft:`), ou `""` pour un bloc
/// sans item homonyme.
fn stack_item_name(stack: &ItemStack) -> &'static str {
    if stack.is_empty() || !stack.item {
        return "";
    }
    crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("")
}

fn is_crossbow_name(name: &str) -> bool {
    name == "crossbow"
}

fn is_sword_name(name: &str) -> bool {
    name.ends_with("_sword")
}

fn is_armor_name(name: &str) -> bool {
    name.ends_with("_helmet")
        || name.ends_with("_chestplate")
        || name.ends_with("_leggings")
        || name.ends_with("_boots")
}

/// `EquipmentSlot.Type`/`getEquipmentSlotForItem` simplifié : armure → slot,
/// arme/outil/arbalète/bouclier → main, le reste → aucun.
fn equipment_slot_for_item(name: &str) -> Option<EquipmentSlot> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if name.ends_with("_helmet") || name == "turtle_helmet" || name == "carved_pumpkin" {
        Some(EquipmentSlot::Head)
    } else if name.ends_with("_chestplate") || name == "elytra" {
        Some(EquipmentSlot::Chest)
    } else if name.ends_with("_leggings") {
        Some(EquipmentSlot::Legs)
    } else if name.ends_with("_boots") {
        Some(EquipmentSlot::Feet)
    } else if name.ends_with("_sword")
        || name.ends_with("_axe")
        || name.ends_with("_pickaxe")
        || name.ends_with("_shovel")
        || name.ends_with("_hoe")
        || matches!(name, "bow" | "crossbow" | "trident" | "shield")
    {
        Some(EquipmentSlot::MainHand)
    } else {
        // `Mob.getEquipmentSlotForItem` renvoie MAINHAND par défaut.
        Some(EquipmentSlot::MainHand)
    }
}

/// `SwordItem.getDamage` (1.20.1) : bois 4, pierre 5, fer 6, or 4, diamant 7,
/// netherite 8.
fn sword_damage(name: &str) -> i32 {
    match name {
        "wooden_sword" | "golden_sword" => 4,
        "stone_sword" => 5,
        "iron_sword" => 6,
        "diamond_sword" => 7,
        "netherite_sword" => 8,
        _ => 0,
    }
}

/// `ArmorItem.getDefense` (1.20.1) : bottes, jambières, plastron, casque.
fn armor_defense(name: &str) -> i32 {
    match name {
        "leather_boots" => 1,
        "leather_leggings" => 2,
        "leather_chestplate" => 3,
        "leather_helmet" => 1,
        "chainmail_boots" => 1,
        "chainmail_leggings" => 4,
        "chainmail_chestplate" => 5,
        "chainmail_helmet" => 2,
        "iron_boots" => 2,
        "iron_leggings" => 5,
        "iron_chestplate" => 6,
        "iron_helmet" => 2,
        "golden_boots" => 1,
        "golden_leggings" => 3,
        "golden_chestplate" => 5,
        "golden_helmet" => 2,
        "diamond_boots" => 3,
        "diamond_leggings" => 6,
        "diamond_chestplate" => 8,
        "diamond_helmet" => 3,
        "netherite_boots" => 3,
        "netherite_leggings" => 6,
        "netherite_chestplate" => 8,
        "netherite_helmet" => 3,
        "turtle_helmet" => 2,
        _ => 0,
    }
}

/// `PiglinAi.isBarterCurrency` (PiglinAi.java:717-719) : un lingot d'or.
pub fn is_barter_currency(stack: &ItemStack) -> bool {
    stack.count > 0
        && stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32)
            .is_some_and(|name| name == PIGLIN_BARTERING_ITEM)
}

/// `ItemTags.PIGLIN_LOVED` (`minecraft_data_json/vanilla/item_tags.json`) :
/// or sous toutes ses formes, cloche, horloge, carotte dorée, pommes dorées,
/// armure/outils/arme en or, minerais d'or et or brut.
pub fn is_piglin_loved_name(item_name: &str) -> bool {
    let name = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
    matches!(
        name,
        "gold_ore"
            | "nether_gold_ore"
            | "deepslate_gold_ore"
            | "gold_block"
            | "gilded_blackstone"
            | "light_weighted_pressure_plate"
            | "gold_ingot"
            | "bell"
            | "clock"
            | "golden_carrot"
            | "glistering_melon_slice"
            | "golden_apple"
            | "enchanted_golden_apple"
            | "golden_helmet"
            | "golden_chestplate"
            | "golden_leggings"
            | "golden_boots"
            | "golden_horse_armor"
            | "golden_sword"
            | "golden_pickaxe"
            | "golden_shovel"
            | "golden_axe"
            | "golden_hoe"
            | "raw_gold"
            | "raw_gold_block"
    )
}

/// `PiglinAi.isLovedItem` (PiglinAi.java:375-377) : `ItemTags.PIGLIN_LOVED`.
pub fn is_piglin_loved_item(stack: &ItemStack) -> bool {
    stack.count > 0
        && stack.item
        && crate::minecraft_data::item_name_by_id(stack.id as u32)
            .is_some_and(is_piglin_loved_name)
}

/// `ItemTags.PIGLIN_FOOD` = porc cru/cuit (`PiglinAi.isFood`, l. 721-723).
pub fn is_piglin_food_name(item_name: &str) -> bool {
    let name = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
    matches!(name, "porkchop" | "cooked_porkchop")
}

/// `ItemTags.PIGLIN_REPELLENTS` = torche/lanterne/feu de camp des âmes
/// (`PiglinAi.wantsToPickup`, l. 355-356).
pub fn is_piglin_repellent_item_name(item_name: &str) -> bool {
    let name = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
    matches!(name, "soul_torch" | "soul_lantern" | "soul_campfire")
}

/// `ItemTags.IGNORED_BY_PIGLIN_BABIES` = `leather` (l. 353-354).
pub fn is_ignored_by_piglin_babies(item_name: &str) -> bool {
    item_name.strip_prefix("minecraft:").unwrap_or(item_name) == "leather"
}

/// Tag `BlockTags.PIGLIN_REPELLENTS` (VanillaBlockTagsProvider.java:101) :
/// `soul_fire`, `soul_torch`, `soul_lantern`, `soul_wall_torch`, `soul_campfire`
/// (allumé — `PiglinSpecificSensor.isValidRepellent`, l. 112-116).
pub fn is_piglin_repellent_block(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        name,
        "soul_fire" | "soul_torch" | "soul_lantern" | "soul_wall_torch" | "soul_campfire"
    )
}

/// `EntityType.fireImmune()` (1.20.1) : types de mobs immunisés au feu
/// (`EntityType.java` : Blaze, EnderDragon, Ghast, MagmaCube, Shulker,
/// Strider, Vex, Warden, Wither, WitherSkeleton, Zoglin, ZombifiedPiglin).
pub fn mob_fire_immune(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Blaze
            | MobKind::EnderDragon
            | MobKind::Ghast
            | MobKind::MagmaCube
            | MobKind::Shulker
            | MobKind::Strider
            | MobKind::Vex
            | MobKind::Warden
            | MobKind::Wither
            | MobKind::WitherSkeleton
            | MobKind::Zoglin
            | MobKind::ZombifiedPiglin
    )
}

/// `LivingEntity.getMobType()` (1.20.1) simplifié pour
/// `EnchantmentHelper.getDamageBonus` : Châtiment (`UNDEAD`), Fléau des
/// arthropodes (`ARTHROPOD`), Impaling (`WATER`), sinon `UNDEFINED`.
pub fn mob_target_kind(kind: MobKind) -> crate::entity::enchant_effects::TargetKind {
    use crate::entity::enchant_effects::TargetKind;
    if projectile::is_undead_kind(kind) {
        TargetKind::Undead
    } else if matches!(
        kind,
        MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Endermite | MobKind::Bee
    ) {
        TargetKind::Arthropod
    } else if projectile::is_aquatic_kind(kind) {
        TargetKind::Aquatic
    } else {
        TargetKind::Normal
    }
}

/// Mobs sensibles au soleil (`Zombie.isSunSensitive` / `AbstractSkeleton` :
/// Zombie, Drowned, ZombieVillager, ZombifiedPiglin, Skeleton, Stray,
/// WitherSkeleton ; Husk override `isSunSensitive() == false`). Phantom a sa
/// propre combustion (`tick_phantom`).
pub fn sun_sensitive_kind(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Zombie
            | MobKind::Drowned
            | MobKind::ZombieVillager
            | MobKind::ZombifiedPiglin
            | MobKind::Skeleton
            | MobKind::Stray
            | MobKind::WitherSkeleton
    )
}

/// Espèces à inventaire de cheval (`AbstractHorse` : selle + armure + coffre
/// optionnel). Les lamas partagent `AbstractChestedHorse` (15 slots).
pub fn is_horse_like(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Horse
            | MobKind::SkeletonHorse
            | MobKind::ZombieHorse
            | MobKind::Donkey
            | MobKind::Mule
            | MobKind::Llama
            | MobKind::TraderLlama
    )
}

/// `LivingEntity.onClimbable` simplifié au bloc aux pieds : `#minecraft:climbable`
/// (échelle, lianes, échafaudage) ou poudreuse comme dans le prédicat moteur
/// existant (`mob_pushable_by_player`) ; une entité accrochée n'est pas
/// poussable (`LivingEntity.isPushable`).
pub fn on_climbable_block(world: &World, x: f32, y: f32, z: f32) -> bool {
    let name = crate::minecraft_data::block_name(world.get_block_world(
        x.floor() as i32,
        y.floor() as i32,
        z.floor() as i32,
    ));
    name.ends_with("ladder")
        || name.contains("vines")
        || name == "vine"
        || name == "scaffolding"
        || name == "powder_snow"
}

/// `LivingEntity.pushEntities` : tirage `nextInt(4) == 0` **seulement** si
/// `max_cramming > 0` et `list.size() > i - 1` (`maxEntityCramming` = 24 par
/// défaut → au moins 24 entités poussables), puis dégâts si le nombre de
/// non-passagers `j > i - 1`. `rng` n'est avancé que dans le premier cas
/// (court-circuit Java).
pub fn cramming_due(
    max_cramming: i64,
    pushable_total: usize,
    pushable_non_passengers: usize,
    rng: &mut u32,
) -> bool {
    if max_cramming <= 0 || pushable_total as i64 <= max_cramming - 1 {
        return false;
    }
    if rand_int(rng, crate::entity::health::CRAMMING_CHANCE_DENOMINATOR) != 0 {
        return false;
    }
    pushable_non_passengers as i64 > max_cramming - 1
}

/// Indique si `index` porte des passagers (`isVehicle` : un autre mob assis
/// dessus ou le joueur qui le monte) — pour `AbstractHorse.isPushable`.
pub fn mob_has_passengers(
    mobs: &[Mob],
    index: usize,
    player: Option<&PlayerPhysics>,
) -> bool {
    if player.is_some_and(|p| p.riding == Some(crate::world::vehicle::VehicleRef::Horse(index))) {
        return true;
    }
    mobs.iter().any(|m| m.ai.riding == Some(index))
}

/// Compte les entités poussables dans l'AABB du mob `source_index`
/// (`Level.getEntities(this, getBoundingBox(), EntitySelector.pushableBy(this))`
/// et `LivingEntity.isPushable`) parmi `mobs` (hors source) et le joueur.
/// Renvoie `(total, non_passagers)` : `total` inclut les passagers, le second
/// compte exclut `isPassenger()` (`ai.riding.is_some()` / `player.riding`).
pub fn count_cramming_neighbors(
    mobs: &[Mob],
    source_index: usize,
    world: &World,
    player: Option<&PlayerPhysics>,
    player_alive: bool,
    player_spectator: bool,
) -> (usize, usize) {
    let Some(source_aabb) = mobs.get(source_index).map(|m| m.aabb()) else {
        return (0, 0);
    };
    let mut total = 0usize;
    let mut non_passengers = 0usize;
    for (j, m) in mobs.iter().enumerate() {
        if j == source_index {
            continue;
        }
        if !m.aabb().intersects(&source_aabb) {
            continue;
        }
        let has_passengers = mob_has_passengers(mobs, j, player);
        if !m.is_pushable(world, has_passengers) {
            continue;
        }
        total += 1;
        if m.ai.riding.is_none() {
            non_passengers += 1;
        }
    }
    if let Some(p) = player {
        if player_alive
            && !player_spectator
            && p.aabb().intersects(&source_aabb)
            && !on_climbable_block(world, p.position.x, p.position.y, p.position.z)
        {
            total += 1;
            if p.riding.is_none() {
                non_passengers += 1;
            }
        }
    }
    (total, non_passengers)
}

/// Runtime `GoalRuntime<Goal>` du tick d'un mob : relie `GoalSelector` aux
/// méthodes `goal_*` de `Mob` (contexte monde/joueur/blé/difficulté et
/// accumulateur de dégâts du tick).
struct MobGoalRuntime<'a> {
    mob: &'a mut Mob,
    world: &'a mut World,
    player: Option<&'a PlayerPhysics>,
    holding_wheat: bool,
    in_water: bool,
    difficulty: i32,
    view: &'a EntityView,
    damage: Option<f32>,
}

/// Accès `TargetingConditions::test` pour un mob vivant : cache `Sensing` du
/// mob, prédicats dépendants de l'état vivant (`AngryAtPlayer`,
/// `EndermanLook`, `DrownedOkTarget`).
struct MobTargetAccess<'a> {
    sensing: &'a mut Sensing,
    world: &'a World,
    difficulty: i32,
    is_day: bool,
    angry_at_player: bool,
    enderman_look: bool,
}

impl TargetingAccess for MobTargetAccess<'_> {
    fn difficulty(&self) -> i32 {
        self.difficulty
    }

    fn has_line_of_sight(
        &mut self,
        attacker: &EntitySnapshot,
        target: &EntitySnapshot,
    ) -> bool {
        let id = target.id;
        let from = attacker.eye_position();
        let to = target.eye_position();
        let world = self.world;
        self.sensing
            .has_line_of_sight(id, || behaviors::has_line_of_sight(world, from, to))
    }

    fn selector_matches(
        &mut self,
        predicate: TargetPredicate,
        attacker: Option<&EntitySnapshot>,
        target: &EntitySnapshot,
    ) -> bool {
        if let Some(v) = targeting::static_predicate_matches(predicate, attacker, target) {
            return v;
        }
        match predicate {
            TargetPredicate::AngryAtPlayer => target.is_player() && self.angry_at_player,
            TargetPredicate::DrownedOkTarget => !self.is_day || target.in_water,
            TargetPredicate::EndermanLook => target.is_player() && self.enderman_look,
            TargetPredicate::RaidHealable => false,
            _ => false,
        }
    }
}

impl GoalRuntime<TargetGoal> for MobGoalRuntime<'_> {
    fn can_use(&mut self, goal: &mut TargetGoal) -> bool {
        let MobGoalRuntime {
            mob,
            world,
            player,
            view,
            difficulty,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.target_goal_can_use(goal, world_read, *player, *view, *difficulty)
    }

    fn can_continue_to_use(&mut self, goal: &mut TargetGoal) -> bool {
        let MobGoalRuntime {
            mob,
            world,
            player,
            view,
            difficulty,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.target_goal_can_continue(goal, world_read, *player, *view, *difficulty)
    }

    fn start(&mut self, goal: &mut TargetGoal) {
        let MobGoalRuntime {
            mob,
            world,
            player,
            view,
            difficulty,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.target_goal_start(goal, world_read, *player, *view, *difficulty);
    }

    fn stop(&mut self, goal: &mut TargetGoal) {
        self.mob.target_goal_stop(goal);
    }

    fn tick(&mut self, goal: &mut TargetGoal) {
        let MobGoalRuntime {
            mob,
            world,
            player,
            view,
            difficulty,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.target_goal_tick(goal, world_read, *player, *view, *difficulty);
    }
}

impl GoalRuntime<Goal> for MobGoalRuntime<'_> {
    fn can_use(&mut self, goal: &mut Goal) -> bool {
        let MobGoalRuntime {
            mob,
            world,
            player,
            holding_wheat,
            in_water,
            view,
            difficulty,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.goal_can_use(
            world_read,
            *goal,
            *in_water,
            *player,
            *holding_wheat,
            *view,
            *difficulty,
        )
    }

    fn can_continue_to_use(&mut self, goal: &mut Goal) -> bool {
        let MobGoalRuntime {
            mob,
            world,
            player,
            holding_wheat,
            in_water,
            view,
            difficulty,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.goal_can_continue(
            world_read,
            *goal,
            *in_water,
            *player,
            *holding_wheat,
            *view,
            *difficulty,
        )
    }

    fn start(&mut self, goal: &mut Goal) {
        let MobGoalRuntime {
            mob,
            world,
            player,
            in_water,
            view,
            ..
        } = self;
        let world_read: &World = &**world;
        mob.goal_start(world_read, *goal, *player, *in_water, *view);
    }

    fn stop(&mut self, goal: &mut Goal) {
        self.mob.goal_stop(*goal);
    }

    fn tick(&mut self, goal: &mut Goal) {
        let MobGoalRuntime {
            mob,
            world,
            player,
            holding_wheat,
            in_water,
            difficulty,
            view,
            damage,
            ..
        } = self;
        let world_mut: &mut World = &mut **world;
        let goal_damage = mob.goal_tick(
            world_mut,
            *goal,
            *player,
            *holding_wheat,
            *in_water,
            *difficulty,
            *view,
        );
        if let Some(d) = goal_damage {
            *damage = Some((*damage).unwrap_or(0.0) + d);
        }
    }
}

/// AABB centrée sur `pos` de demi-dimensions `(dx, dy, dz)` — équivalent de
/// `AABB.unitCubeFromLowerCorner(pos).inflate(dx, 10, dz)`/`getBoundingBox()
/// .inflate(...)` utilisés par `HurtByTargetGoal.alertOthers` et
/// `ResetUniversalAngerTargetGoal`.
fn position_centered_aabb(
    pos: Vector3<f32>,
    dx: f32,
    dy: f32,
    dz: f32,
) -> crate::physics::collision::Aabb {
    crate::physics::collision::Aabb {
        min: Point3::new(pos.x - dx, pos.y - dy, pos.z - dz),
        max: Point3::new(pos.x + dx, pos.y + dy, pos.z + dz),
    }
}

/// `TamableAnimal` (loup, chat, perroquet) : propriétaire unique = joueur.
fn is_tamable_kind(kind: MobKind) -> bool {
    matches!(kind, MobKind::Wolf | MobKind::Cat | MobKind::Parrot)
}

impl Mob {
    /// Snapshot de ce mob (pour `TargetingConditions`, même si la vue fournie
    /// ne le contient pas).
    fn target_self_snapshot(&self, world: &World, view: &EntityView) -> EntitySnapshot {
        let id = EntityId::mob(self.uid);
        view.find(id).cloned().unwrap_or_else(|| {
            super::ai::entity_view::snapshot_mob(self, None, Some(world))
        })
    }

    /// `TargetGoal.getFollowDistance()` = `FOLLOW_RANGE × facteur` (0.5 pour
    /// `PolarBearAttackPlayersGoal`, 0.25 pour `LlamaAttackWolfGoal`).
    fn target_follow_distance(&self, follow_factor: f32) -> f64 {
        ai::follow_range(self.kind) as f64 * follow_factor as f64
    }

    /// `NearestAttackableTargetGoal.targetConditions` :
    /// `TargetingConditions.forCombat().range(getFollowDistance()).selector(pred)`.
    fn target_conditions_for(&self, spec: &NearestSpec) -> TargetingConditions {
        TargetingConditions::for_combat()
            .range(self.target_follow_distance(spec.follow_factor))
            .selector(Some(spec.predicate))
    }

    /// `NeutralMob.isAngryAt(joueur)` approximé par la colère persistante
    /// (`AiState::anger_ticks > 0`) ; une abeille déjà piquée n'est plus en
    /// colère (`Bee.isAngry() && !hasStung()`).
    fn live_angry_at_player(&self) -> bool {
        match self.kind {
            MobKind::Bee => self.ai.anger_ticks > 0 && !self.has_stung(),
            _ => self.ai.anger_ticks > 0,
        }
    }

    /// Teste `conditions` sur `target` avec l'accesseur de ciblage du mob.
    fn target_conditions_test(
        &mut self,
        conditions: &TargetingConditions,
        target: &EntitySnapshot,
        world: &World,
        _player: Option<&PlayerPhysics>,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        let attacker = self.target_self_snapshot(world, view);
        let is_day = self.world_daytime;
        let angry_at_player = self.live_angry_at_player();
        let enderman_look = self.kind == MobKind::Enderman
            && (self.ai.stare_ticks >= ENDERMAN_AGGRO_TICKS || self.ai.anger_ticks > 0);
        let mut access = MobTargetAccess {
            sensing: &mut self.ai.sensing,
            world,
            difficulty,
            is_day,
            angry_at_player,
            enderman_look,
        };
        conditions.test(&mut access, Some(&attacker), target)
    }

    /// `Sensing.hasLineOfSight` pour la cible (cache par tick).
    fn target_has_line_of_sight(
        &mut self,
        target: &EntitySnapshot,
        world: &World,
    ) -> bool {
        let id = target.id;
        let from = self.eye_position();
        let to = target.eye_position();
        self.ai
            .sensing
            .has_line_of_sight(id, || behaviors::has_line_of_sight(world, from, to))
    }

    /// `NearestAttackableTargetGoal.findTarget` : entité de la classe la plus
    /// proche dans `getTargetSearchArea(follow)` = AABB `inflate(range, 4.0,
    /// range)` (ou joueur le plus proche sans AABB pour `Player.class`),
    /// testée par `targetConditions`.
    fn target_find_nearest(
        &mut self,
        spec: &NearestSpec,
        world: &World,
        player: Option<&PlayerPhysics>,
        view: &EntityView,
        difficulty: i32,
    ) -> Option<EntityId> {
        let self_id = EntityId::mob(self.uid);
        let self_snap = self.target_self_snapshot(world, view);
        let follow = self.target_follow_distance(spec.follow_factor) as f32;
        let search_area = self_snap.inflated_aabb(follow, 4.0, follow);
        let conditions = self.target_conditions_for(spec);
        let mut best: Option<(EntityId, f32)> = None;
        for cand in view.entities() {
            if cand.id == self_id || !cand.can_be_seen_by_anyone() {
                continue;
            }
            if !spec.class.matches(cand.kind) {
                continue;
            }
            if spec.class != TargetClass::Player
                && !super::ai::entity_view::aabb_intersects(&search_area, &cand.aabb())
            {
                continue;
            }
            if !self.target_conditions_test(
                &conditions, cand, world, player, view, difficulty,
            ) {
                continue;
            }
            let d2 = (cand.position - self.position).magnitude2();
            if best.map_or(true, |(_, bd)| d2 < bd) {
                best = Some((cand.id, d2));
            }
        }
        best.map(|(id, _)| id)
    }

    /// Lumière dépendante normalisée 0..1 (`getLightLevelDependentMagicValue`,
    /// approximation `max(ciel, bloc) / 15` du moteur).
    fn light_level_magic(&self, world: &World) -> f32 {
        let x = self.position.x.floor() as i32;
        let y = self.position.y.floor() as i32;
        let z = self.position.z.floor() as i32;
        let light = world.get_light_world(x, y, z);
        let sky = (light >> 4) as f32 / 15.0;
        let block = (light & 0x0F) as f32 / 15.0;
        sky.max(block)
    }

    /// Conditions supplémentaires des sous-classes de
    /// `NearestAttackableTargetGoal`.
    fn nearest_extra_allows(
        &self,
        spec: &NearestSpec,
        world: &World,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        match spec.extra {
            NearestExtra::None => true,
            NearestExtra::EndermanLook => self.kind == MobKind::Enderman,
            NearestExtra::PolarBearAttackPlayers => {
                if self.baby {
                    return false;
                }
                let self_snap = super::ai::entity_view::snapshot_mob(self, None, Some(world));
                let search = self_snap.inflated_aabb(8.0, 4.0, 8.0);
                let self_id = EntityId::mob(self.uid);
                view.entities().iter().any(|e| {
                    e.id != self_id
                        && e.alive
                        && e.kind == Some(MobKind::PolarBear)
                        && e.baby
                        && super::ai::entity_view::aabb_intersects(&search, &e.aabb())
                })
            }
            NearestExtra::SpiderDark => self.light_level_magic(world) < 0.5,
            NearestExtra::ShulkerNearest => difficulty != 0,
            NearestExtra::ShulkerDefense => false,
            NearestExtra::WitchNotDrinking => {
                !self.witch.as_ref().is_some_and(|w| w.drinking)
            }
            NearestExtra::KillerRabbit => {
                self.variants.rabbit == Some(RabbitVariant::Killer)
            }
        }
    }

    /// `TargetGoal.start` : remet à zéro le cache d'atteinte et les ticks
    /// sans ligne de vue.
    fn target_goal_base_start(&self, goal: &mut TargetGoal) {
        goal.state.reach_cache = 0;
        goal.state.reach_cache_time = 0;
        goal.state.unseen_ticks = 0;
    }

    /// `HurtByTargetGoal.alertOthers()` : alerte les mobs de la même classe
    /// dans `inflate(FOLLOW_RANGE, 10, FOLLOW_RANGE)` autour de la position,
    /// sans cible et non alliés à la victime ; `toIgnoreAlert` filtre les
    /// classes à ignorer (`ZombifiedPiglin` pour les zombies).
    fn hurt_by_alert_others(
        &mut self,
        spec: &HurtBySpec,
        victim: Option<EntityId>,
        view: &EntityView,
        world: &World,
    ) {
        let Some(victim_id) = victim else { return };
        let victim_snap = view.find(victim_id);
        let self_id = EntityId::mob(self.uid);
        let self_snap = self.target_self_snapshot(world, view);
        let follow = ai::follow_range(self.kind);
        let search = position_centered_aabb(self.position, follow, 10.0, follow);
        for other in view.entities() {
            if other.id == self_id || !other.alive {
                continue;
            }
            let Some(other_kind) = other.kind else { continue };
            if !targeting::kind_is_instance_of(self.kind, other_kind) {
                continue;
            }
            if !super::ai::entity_view::aabb_intersects(&search, &other.aabb()) {
                continue;
            }
            if !targeting::no_creative_or_spectator(other) {
                continue;
            }
            if other.target.is_some() {
                continue;
            }
            if is_tamable_kind(self.kind)
                && is_tamable_kind(other_kind)
                && self.tame != other.tame
            {
                continue;
            }
            if let Some(v) = victim_snap {
                if targeting::is_allied_to(other, v) {
                    continue;
                }
            }
            if spec.ignore_alert.iter().any(|c| c.matches(Some(other_kind))) {
                continue;
            }
            if spec.baby_alerts_only && other.baby {
                continue;
            }
            let _ = &self_snap;
            self.ai
                .pending_target_alerts
                .push((other.id, TargetAlert::SetTarget(victim_id)));
        }
    }

    /// `NeutralMob.stopBeingAngry()` : efface la colère, la cible, et
    /// `lastHurtByMob` (horodatage remis au tick courant).
    pub(crate) fn stop_being_angry(&mut self) {
        self.ai.last_hurt_by_mob = None;
        self.ai.last_hurt_by_mob_timestamp = self.age_ticks;
        self.ai.anger_ticks = 0;
        self.ai.piglin_angry = false;
        self.ai.target = None;
    }

    /// `Goal.canUse` d'un but du `targetSelector`.
    fn target_goal_can_use(
        &mut self,
        goal: &mut TargetGoal,
        world: &World,
        player: Option<&PlayerPhysics>,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        match goal.kind {
            TargetGoalKind::Nearest(spec) => {
                // Conditions des sous-classes (`NonTameRandomTargetGoal` vérifie
                // `!isTame()` avant `super.canUse` ; `SpiderTargetGoal`,
                // `PolarBearAttackPlayersGoal`, `ShulkerNearestAttackGoal`,
                // `NearestAttackableWitchTargetGoal` aussi) : avant le tirage
                // `nextInt(randomInterval)` comme `super.canUse()` en Java.
                if spec.non_tame && self.tame {
                    return false;
                }
                if !self.nearest_extra_allows(&spec, world, view, difficulty) {
                    return false;
                }
                if spec.random_interval > 0
                    && rand_int(&mut self.ai.target_rng, spec.random_interval as u32) != 0
                {
                    return false;
                }
                let found = self.target_find_nearest(&spec, world, player, view, difficulty);
                goal.state.target = found;
                found.is_some()
            }
            TargetGoalKind::HurtBy(spec) => {
                let timestamp = self.ai.last_hurt_by_mob_timestamp;
                let Some(target_id) = self.ai.last_hurt_by_mob else {
                    return false;
                };
                if timestamp == goal.state.timestamp {
                    return false;
                }
                // `HurtByTargetGoal.canUse` : `RULE_UNIVERSAL_ANGER` désactive
                // la riposte automatique contre le joueur.
                if target_id.is_player() && self.ai.universal_anger {
                    return false;
                }
                let Some(target) = view.find(target_id).cloned() else {
                    return false;
                };
                for class in spec.ignore_damage {
                    if class.matches(target.kind) {
                        return false;
                    }
                }
                let conditions = TargetingConditions::for_combat()
                    .ignore_line_of_sight()
                    .ignore_invisibility_testing();
                self.target_conditions_test(
                    &conditions, &target, world, player, view, difficulty,
                )
            }
            TargetGoalKind::ResetUniversalAnger(_) => {
                self.ai.universal_anger
                    && self.ai.last_hurt_by_mob == Some(EntityId::PLAYER)
                    && self.ai.last_hurt_by_mob_timestamp
                        > goal.state.last_hurt_by_player_timestamp
            }
            TargetGoalKind::OwnerHurtBy | TargetGoalKind::OwnerHurtTarget => {
                // `TamableAnimal.isTame() && !isOrderedToSit()`
                if !(self.tame && !self.sitting) {
                    return false;
                }
                let memory = if matches!(goal.kind, TargetGoalKind::OwnerHurtBy) {
                    self.ai.owner_last_hurt_by
                } else {
                    self.ai.owner_last_hurt_mob
                };
                let Some((target_id, timestamp)) = memory else {
                    return false;
                };
                if timestamp == goal.state.timestamp {
                    return false;
                }
                let Some(target) = view.find(target_id).cloned() else {
                    return false;
                };
                let conditions = TargetingConditions::default_combat();
                if !self.target_conditions_test(
                    &conditions, &target, world, player, view, difficulty,
                ) {
                    return false;
                }
                let self_snap = self.target_self_snapshot(world, view);
                targeting::wants_to_attack(&self_snap, &target)
            }
            TargetGoalKind::DefendVillage => {
                if self.kind != MobKind::IronGolem {
                    return false;
                }
                let Some(player_snap) = view.player().cloned() else {
                    return false;
                };
                let self_snap = self.target_self_snapshot(world, view);
                let search = self_snap.inflated_aabb(10.0, 8.0, 10.0);
                // `getPlayers(attackTargeting, golem, aabb)` : point (pieds)
                // du joueur dans l'AABB + conditions (portée 64).
                let inside = player_snap.position.x >= search.min.x
                    && player_snap.position.x <= search.max.x
                    && player_snap.position.y >= search.min.y
                    && player_snap.position.y <= search.max.y
                    && player_snap.position.z >= search.min.z
                    && player_snap.position.z <= search.max.z;
                if !inside {
                    return false;
                }
                let conditions = TargetingConditions::for_combat().range(64.0);
                if !self.target_conditions_test(
                    &conditions,
                    &player_snap,
                    world,
                    player,
                    view,
                    difficulty,
                ) {
                    return false;
                }
                let mut potential = false;
                for e in view.entities() {
                    if e.kind != Some(MobKind::Villager) || !e.alive {
                        continue;
                    }
                    if !super::ai::entity_view::aabb_intersects(&search, &e.aabb()) {
                        continue;
                    }
                    if !self.target_conditions_test(
                        &conditions, e, world, player, view, difficulty,
                    ) {
                        continue;
                    }
                    if e.player_reputation.unwrap_or(0) <= -100 {
                        potential = true;
                        break;
                    }
                }
                if !potential {
                    return false;
                }
                // `!(potentialTarget instanceof Player) || !isSpectator() &&
                // !isCreative()` : la cible joueur du snapshot est déjà
                // « targetable » (spectateur exclu ; créatif ciblable, écart
                // documenté dans `entity_view.rs`).
                goal.state.target = Some(EntityId::PLAYER);
                true
            }
        }
    }

    /// `TargetGoal.canContinueToUse` commun (portée `FOLLOW_RANGE`,
    /// `mustSee` + `unseenMemoryTicks` réduit, `setTarget`).
    fn target_goal_base_continue(
        &mut self,
        goal: &mut TargetGoal,
        must_see: bool,
        follow_distance: f64,
        world: &World,
        player: Option<&PlayerPhysics>,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        let living_id = match self.ai.target {
            Some(id) => Some(id),
            None => match goal.kind {
                TargetGoalKind::HurtBy(_) => goal.state.target,
                _ => None,
            },
        };
        let Some(living_id) = living_id else {
            return false;
        };
        let Some(target) = view.find(living_id).cloned() else {
            return false;
        };
        // `mob.canAttack(livingentity)` (`LivingEntity.canAttack` + surcharges).
        let self_snap = self.target_self_snapshot(world, view);
        if !targeting::can_attack(&self_snap, &target, difficulty) {
            return false;
        }
        let d2 = (target.position - self.position).magnitude2() as f64;
        if d2 > follow_distance * follow_distance {
            return false;
        }
        if must_see {
            if self.target_has_line_of_sight(&target, world) {
                goal.state.unseen_ticks = 0;
            } else {
                goal.state.unseen_ticks += 1;
                if goal.state.unseen_ticks
                    > ai::reduced_tick_delay(goal.state.unseen_memory_ticks)
                {
                    return false;
                }
            }
        }
        let _ = player;
        self.ai.target = Some(living_id);
        true
    }

    /// `Goal.canContinueToUse` d'un but du `targetSelector`.
    fn target_goal_can_continue(
        &mut self,
        goal: &mut TargetGoal,
        world: &World,
        player: Option<&PlayerPhysics>,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        match goal.kind {
            TargetGoalKind::Nearest(spec) => {
                if spec.non_tame {
                    // `NonTameRandomTargetGoal.canContinueToUse` :
                    // `targetConditions.test(mob, target)`.
                    let Some(target_id) = goal.state.target else {
                        return false;
                    };
                    let Some(target) = view.find(target_id).cloned() else {
                        return false;
                    };
                    let conditions = self.target_conditions_for(&spec);
                    return self.target_conditions_test(
                        &conditions, &target, world, player, view, difficulty,
                    );
                }
                let follow = self.target_follow_distance(spec.follow_factor);
                self.target_goal_base_continue(
                    goal, spec.must_see, follow, world, player, view, difficulty,
                )
            }
            TargetGoalKind::HurtBy(_) => {
                // `Llama.LlamaHurtByTargetGoal.canContinueToUse`
                // (Llama.java:478-488) : après un crachat, `didSpit` est remis
                // à faux et le but s'arrête (la cible est effacée par
                // `stop`).
                if matches!(self.kind, MobKind::Llama | MobKind::TraderLlama)
                    && self.llama.as_ref().is_some_and(|l| l.did_spit)
                {
                    if let Some(l) = self.llama.as_mut() {
                        l.did_spit = false;
                    }
                    return false;
                }
                let follow = ai::follow_range(self.kind) as f64;
                self.target_goal_base_continue(
                    goal, true, follow, world, player, view, difficulty,
                )
            }
            TargetGoalKind::OwnerHurtBy | TargetGoalKind::OwnerHurtTarget => {
                let follow = ai::follow_range(self.kind) as f64;
                self.target_goal_base_continue(
                    goal, false, follow, world, player, view, difficulty,
                )
            }
            TargetGoalKind::DefendVillage => {
                let follow = ai::follow_range(self.kind) as f64;
                self.target_goal_base_continue(
                    goal, false, follow, world, player, view, difficulty,
                )
            }
            // `ResetUniversalAngerTargetGoal` étend `Goal` : `canContinueToUse`
            // = `canUse`.
            TargetGoalKind::ResetUniversalAnger(_) => {
                self.target_goal_can_use(goal, world, player, view, difficulty)
            }
        }
    }

    /// `Goal.start` d'un but du `targetSelector`.
    fn target_goal_start(
        &mut self,
        goal: &mut TargetGoal,
        world: &World,
        _player: Option<&PlayerPhysics>,
        view: &EntityView,
        _difficulty: i32,
    ) {
        match goal.kind {
            TargetGoalKind::Nearest(_) => {
                if let Some(id) = goal.state.target {
                    self.ai.target = Some(id);
                }
                self.target_goal_base_start(goal);
            }
            TargetGoalKind::HurtBy(spec) => {
                let victim = self.ai.last_hurt_by_mob;
                // `mob.setTarget(getLastHurtByMob())`, `targetMob = getTarget()`.
                self.ai.target = victim;
                goal.state.target = victim;
                goal.state.timestamp = self.ai.last_hurt_by_mob_timestamp;
                goal.state.unseen_memory_ticks = 300;
                self.target_goal_base_start(goal);
                if spec.baby_alerts_only {
                    // `PolarBearHurtByTargetGoal.start` : un bébé alerte les
                    // adultes puis s'arrête (`stop()`).
                    if self.baby {
                        self.hurt_by_alert_others(&spec, victim, view, world);
                        self.target_goal_stop(goal);
                    }
                } else if spec.alert_others {
                    self.hurt_by_alert_others(&spec, victim, view, world);
                }
            }
            TargetGoalKind::OwnerHurtBy | TargetGoalKind::OwnerHurtTarget => {
                let memory = if matches!(goal.kind, TargetGoalKind::OwnerHurtBy) {
                    self.ai.owner_last_hurt_by
                } else {
                    self.ai.owner_last_hurt_mob
                };
                if let Some((id, timestamp)) = memory {
                    self.ai.target = Some(id);
                    goal.state.target = Some(id);
                    goal.state.timestamp = timestamp;
                }
                self.target_goal_base_start(goal);
            }
            TargetGoalKind::DefendVillage => {
                if let Some(id) = goal.state.target {
                    self.ai.target = Some(id);
                }
                self.target_goal_base_start(goal);
            }
            TargetGoalKind::ResetUniversalAnger(spec) => {
                goal.state.last_hurt_by_player_timestamp =
                    self.ai.last_hurt_by_mob_timestamp;
                self.stop_being_angry();
                if spec.alert_others_of_same_type {
                    let self_id = EntityId::mob(self.uid);
                    let follow = ai::follow_range(self.kind);
                    let search = position_centered_aabb(self.position, follow, 10.0, follow);
                    for other in view.entities() {
                        if other.id == self_id || !other.alive {
                            continue;
                        }
                        let Some(other_kind) = other.kind else { continue };
                        if !targeting::kind_is_instance_of(self.kind, other_kind) {
                            continue;
                        }
                        if !super::ai::entity_view::aabb_intersects(&search, &other.aabb()) {
                            continue;
                        }
                        if !targeting::no_creative_or_spectator(other) {
                            continue;
                        }
                        self.ai
                            .pending_target_alerts
                            .push((other.id, TargetAlert::StopBeingAngry));
                    }
                }
            }
        }
    }

    /// `Goal.stop` d'un but du `targetSelector` (`setTarget(null)` +
    /// `targetMob = null`).
    fn target_goal_stop(&mut self, goal: &mut TargetGoal) {
        if matches!(goal.kind, TargetGoalKind::ResetUniversalAnger(_)) {
            return;
        }
        self.ai.target = None;
        goal.state.target = None;
    }

    /// `Goal.tick` d'un but du `targetSelector` (aucun des buts de ciblage
    /// portés n'a de tick propre ; le regard/téléportation de l'enderman sont
    /// dans `run_stare`/`run_melee`).
    fn target_goal_tick(
        &mut self,
        _goal: &mut TargetGoal,
        _world: &World,
        _player: Option<&PlayerPhysics>,
        _view: &EntityView,
        _difficulty: i32,
    ) {
    }

    /// Crée un mob à `position` (pieds), yaw aléatoire.
    pub fn new(kind: MobKind, position: Vector3<f32>, rng: &mut u32) -> Self {
        Self::with_age(kind, position, false, rng)
    }

    /// Crée un bébé (P5c) : échelle 0.5 jusqu'à `baby_grow_ticks(kind)`.
    pub fn new_baby(kind: MobKind, position: Vector3<f32>, rng: &mut u32) -> Self {
        Self::with_age(kind, position, true, rng)
    }

    /// `AgeableMob.getAge()` : négatif pour un bébé (`-baby_age`), positif
    /// pour le cooldown de reproduction d'un adulte, 0 sinon.
    pub fn get_age(&self) -> i32 {
        if self.baby {
            -self.baby_age.max(1)
        } else {
            self.breed_cooldown.max(0)
        }
    }

    /// `AgeableMob.setAge(age)` : met à jour bébé/âge et cooldown. Le passage
    /// de part et d'autre de 0 bascule `baby` (dimensions/rendu dérivés).
    pub fn set_age(&mut self, age: i32) {
        if age < 0 {
            self.baby = true;
            self.baby_age = (-age).max(1);
            self.breed_cooldown = 0;
        } else {
            self.baby = false;
            self.baby_age = 0;
            self.breed_cooldown = age;
        }
    }

    /// `AgeableMob.setBaby(baby)` = `setAge(baby ? -24000 : 0)` (ici
    /// `-baby_grow_ticks(kind)` pour que le sniffer reste à −48000).
    pub fn set_baby(&mut self, baby: bool) {
        self.set_age(if baby {
            -breeding::baby_grow_ticks(self.kind)
        } else {
            0
        });
    }

    /// `AgeableMob.ageUp(seconds, with_forced_age)` (AgeableMob.java:61-81,
    /// vérifié sur la bytecode 1.20.1) : avance l'âge de `seconds × 20` ticks
    /// sans dépasser 0 ; `with_forced_age` accumule le delta dans
    /// `forced_age` et, si l'âge atteint 0, applique `forced_age` comme âge
    /// adulte (comportement Vanilla, ex. cooldown après nourrissage).
    pub fn age_up(&mut self, seconds: i32, with_forced_age: bool) {
        let old_age = self.get_age();
        let mut new_age = old_age + seconds * 20;
        if new_age > 0 {
            new_age = 0;
        }
        let delta = new_age - old_age;
        self.set_age(new_age);
        if with_forced_age {
            self.forced_age += delta;
        }
        if self.get_age() == 0 {
            let forced = self.forced_age;
            self.set_age(forced);
        }
    }

    fn with_age(kind: MobKind, position: Vector3<f32>, baby: bool, rng: &mut u32) -> Self {
        let yaw = rand01(rng) * 360.0;
        let seed = ((rand01(rng) * (u32::MAX as f64) as f32) as u32) | 1;
        // `Slime.finalizeSpawn` (Slime.java:294-302) tire 1, 2 ou 4 ; défaut 4
        // (PV du registre 16 = 4², vitesse 0.6 = 0.2 + 0.1×4).
        let size = if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
            4
        } else {
            1
        };
        // `AbstractHorse.finalizeSpawn` → `randomizeAttributes` : le tirage a
        // lieu APRÈS le yaw et la graine (ordre du RNG d'entité préservé).
        let (horse_max_health, horse_movement_speed, horse_jump_strength) =
            horse_spawn_attributes(kind, rng);
        let health = if is_horse_like(kind) {
            horse_max_health
        } else {
            kind.max_health()
        };
        let phantom = if kind == MobKind::Phantom {
            Some(PhantomState::new(position, rng))
        } else {
            None
        };
        let bee = if kind == MobKind::Bee {
            Some(BeeState::new(rng))
        } else {
            None
        };
        let bat = if kind == MobKind::Bat {
            Some(BatState::default())
        } else {
            None
        };
        let flying_control = match kind {
            // Constructeurs Vanilla : `FlyingMoveControl(this, maxTurn, hovers)`.
            MobKind::Parrot => FlyingMoveControl::new(10, false), // Parrot.java:130
            MobKind::Bee => FlyingMoveControl::new(20, true),     // Bee.java:140
            MobKind::Wither => FlyingMoveControl::new(10, false), // WitherBoss.java:86
            _ => FlyingMoveControl::new(10, false),
        };
        let mut mob = Self {
            kind,
            position,
            prev_position: position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            yaw,
            prev_yaw: yaw,
            head_yaw: yaw,
            prev_head_yaw: yaw,
            head_pitch: 0.0,
            prev_head_pitch: 0.0,
            health,
            hurt_time: 0,
            death_time: 0,
            death_loot_dropped: false,
            fire_ticks: 0,
            on_ground: false,
            horizontal_collision: false,
            no_gravity: false,
            world_daytime: true,
            mob_griefing: true,
            world_raining: false,
            ai: AiState::new(kind),
            limb_swing: 0.0,
            prev_limb_swing: 0.0,
            limb_swing_amount: 0.0,
            prev_limb_swing_amount: 0.0,
            age_ticks: 0,
            entity_id: 0,
            uid: super::ai::entity_view::next_mob_uid(),
            rng: seed,
            baby,
            baby_age: if baby { breeding::baby_grow_ticks(kind) } else { 0 },
            in_love: 0,
            breed_cooldown: 0,
            love_cause: None,
            forced_age: 0,
            tame: false,
            owner: None,
            sitting: false,
            trusting: false,
            horse_temper: 0,
            size,
            java_uuid: None,
            villager: None,
            zombie_conversion: if kind == MobKind::ZombieVillager {
                Some(super::villager::ZombieVillagerConversion::new_random(rng))
            } else {
                None
            },
            effects: ActiveEffects::default(),
            absorption: 0.0,
            absorption_effect_amplifier: None,
            pending_villager_converted: false,
            boss_id: None,
            raid: false,
            patrol_leader: false,
            hurt_by_player: false,
            last_damage_kind: DamageKind::Generic,
            last_attacker_kind: None,
            last_frog_variant: None,
            last_attacker_charged_creeper: false,
            variants: MobVariantData::default(),
            equipment: EquippedItems::default(),
            warden: if kind == MobKind::Warden {
                Some(WardenState::new())
            } else {
                None
            },
            zoglin: (kind == MobKind::Zoglin).then(ZoglinState::default),
            hoglin: (kind == MobKind::Hoglin).then(HoglinState::default),
            piglin_brute: (kind == MobKind::PiglinBrute).then(|| PiglinBruteState {
                home: Some(Vector3::new(
                    position.x.floor() + 0.5,
                    position.y,
                    position.z.floor() + 0.5,
                )),
                ..Default::default()
            }),
            phantom,
            bee,
            bat,
            flying_control,
            fly_nav: super::pathfinding::FlyingPathNavigation::new(),
            powered: false,
            explosion_radius: CREEPER_EXPLOSION_RADIUS,
            pending_mob_sounds: Vec::new(),
            discarded: false,
            leash: None,
            pending_lead_drop: false,
            horse_max_health,
            horse_movement_speed,
            horse_jump_strength,
            horse_tamed: false,
            horse_owner: None,
            horse_saddled: false,
            horse_chest: false,
            horse_storage: if is_horse_like(kind) {
                vec![ItemStack::EMPTY; crate::world::vehicle::HORSE_STORAGE_SLOTS]
            } else {
                Vec::new()
            },
            horse_jump_pending: 0.0,
            horse_jumping: false,
            evoker: (kind == MobKind::Evoker).then(EvokerState::default),
            vex: (kind == MobKind::Vex).then(VexState::default),
            witch: (kind == MobKind::Witch).then(WitchState::default),
            ravager: (kind == MobKind::Ravager).then(RavagerState::default),
            iron_golem: (kind == MobKind::IronGolem).then(IronGolemState::default),
            llama: matches!(kind, MobKind::Llama | MobKind::TraderLlama)
                .then(LlamaState::default),
            shulker: (kind == MobKind::Shulker).then(ShulkerState::default),
            guardian: matches!(kind, MobKind::Guardian | MobKind::ElderGuardian)
                .then(GuardianState::default),
            pending_summons: Vec::new(),
            pending_fangs: Vec::new(),
            pending_sounds: Vec::new(),
            pending_sound_events: Vec::new(),
            pending_player_poison_ticks: 0,
            pending_elder_guardian_curse: false,
            pending_particles: Vec::new(),
            pending_wololo_target: None,
            stuck_speed_multiplier: Vector3::new(0.0, 0.0, 0.0),
            in_powder_snow: false,
            pending_powder_snow_breaks: Vec::new(),
        };
        mob.ai.target_rng = seed.wrapping_mul(0x9E37_79B9).max(1);
        mob.apply_spawn_equipment(rng);
        mob
    }

    /// Équipement tiré par `finalizeSpawn` (1.20.1) :
    ///   - `Piglin.createSpawnWeapon` : 50 % arbalète, sinon épée en or
    ///     (Piglin.java:270-272) pour un adulte ;
    ///   - `PiglinAi.initMemories` : `HUNTED_RECENTLY` = 30..120 s
    ///     (PiglinAi.java:128-131) ;
    ///   - `Piglin.populateDefaultEquipmentSlots` : 10 % par pièce d'armure en
    ///     or (Piglin.java:178-193, `CHANCE_OF_WEARING_EACH_ARMOUR_ITEM`) ;
    ///   - `Pillager.populateDefaultEquipmentSlots` : arbalète systématique
    ///     (Pillager.java:149-151) ;
    ///   - `Drowned.populateDefaultEquipmentSlots` (Drowned.java:141-151) :
    ///     `nextFloat() > 0.9` → `nextInt(16) < 10` trident, sinon canne à
    ///     pêche ; `Drowned.finalizeSpawn` (l. 87-90) : 3 % de nautile en main
    ///     secondaire, avec `setGuaranteedDrop(OFFHAND)` (chance 2.0).
    ///
    /// Le tirage « 20 % bébé » de `Piglin.finalizeSpawn` n'est pas fait ici :
    /// `Mob::new_baby` reste le point d'entrée explicite du bébé (comme pour
    /// les autres espèces).
    fn apply_spawn_equipment(&mut self, rng: &mut u32) {
        match self.kind {
            MobKind::Piglin => {
                if !self.baby {
                    let crossbow = rand01(rng) < 0.5;
                    let name = if crossbow { "crossbow" } else { "golden_sword" };
                    if let Some(stack) = item_stack_by_name(name, 1) {
                        self.equipment.main_hand.stack = stack;
                    }
                }
                self.ai.piglin_hunted_recently = PIGLIN_HUNT_COOLDOWN_MIN
                    + rand_int(rng, PIGLIN_HUNT_COOLDOWN_SAMPLE as u32) as i32;
                if !self.baby {
                    for (item, slot) in [
                        ("golden_helmet", 0usize),
                        ("golden_chestplate", 1),
                        ("golden_leggings", 2),
                        ("golden_boots", 3),
                    ] {
                        if rand01(rng) < PIGLIN_ARMOR_CHANCE {
                            if let Some(stack) = item_stack_by_name(item, 1) {
                                match slot {
                                    0 => self.equipment.head.stack = stack,
                                    1 => self.equipment.chest.stack = stack,
                                    2 => self.equipment.legs.stack = stack,
                                    _ => self.equipment.feet.stack = stack,
                                }
                            }
                        }
                    }
                }
            }
            MobKind::Pillager => {
                if let Some(stack) = item_stack_by_name("crossbow", 1) {
                    self.equipment.main_hand.stack = stack;
                    // `Pillager.enchantSpawnedWeapon` (Pillager.java:153-165) :
                    // 1 chance sur 300 de Piercing I.
                    if rand_int(rng, 300) == 0 {
                        let mut meta = ItemMeta::new();
                        meta.enchantments.push(
                            crate::minecraft_data::EnchantmentInstance::new("piercing", 1),
                        );
                        self.equipment.main_hand.meta = Some(meta);
                    }
                }
            }
            MobKind::PiglinBrute => {
                // `PiglinBrute.populateDefaultEquipmentSlots` (l. 55-57) :
                // hache en or systématique en main principale.
                if let Some(stack) = item_stack_by_name("golden_axe", 1) {
                    self.equipment.main_hand.stack = stack;
                }
            }
            MobKind::Drowned => {
                // `Drowned.populateDefaultEquipmentSlots` (Drowned.java:141-151).
                if rand01(rng) > DROWNED_EQUIPMENT_CHANCE {
                    let i = rand_int(rng, 16) as i32;
                    let name = if i < DROWNED_TRIDENT_CHANCE {
                        "trident"
                    } else {
                        "fishing_rod"
                    };
                    if let Some(stack) = item_stack_by_name(name, 1) {
                        self.equipment.main_hand.stack = stack;
                    }
                }
                // `Drowned.finalizeSpawn` (l. 87-90) : main secondaire vide
                // et `nextFloat() < 0.03` → nautile + drop garanti.
                if self.equipment.off_hand.is_empty()
                    && rand01(rng) < DROWNED_NAUTILUS_SHELL_CHANCE
                {
                    if let Some(stack) = item_stack_by_name("nautilus_shell", 1) {
                        self.equipment.off_hand.stack = stack;
                        self.set_guaranteed_drop(EquipmentSlot::OffHand);
                    }
                }
            }
            _ => {}
        }
    }

    /// `Mob.setGuaranteedDrop(EquipmentSlot)` (Mob.java:587-595) : chance de
    /// drop 2.0 sur le slot (toujours lâché à la mort si `doMobLoot`).
    /// Met à jour la chance du slot et le tableau `ArmorDropChances`/
    /// `HandDropChances` exporté en NBT.
    fn set_guaranteed_drop(&mut self, slot: EquipmentSlot) {
        match slot {
            EquipmentSlot::MainHand => {
                self.equipment.hand_drop_chances[0] = 2.0;
                self.equipment.main_hand.drop_chance = 2.0;
            }
            EquipmentSlot::OffHand => {
                self.equipment.hand_drop_chances[1] = 2.0;
                self.equipment.off_hand.drop_chance = 2.0;
            }
            EquipmentSlot::Feet => {
                self.equipment.armor_drop_chances[0] = 2.0;
                self.equipment.feet.drop_chance = 2.0;
            }
            EquipmentSlot::Legs => {
                self.equipment.armor_drop_chances[1] = 2.0;
                self.equipment.legs.drop_chance = 2.0;
            }
            EquipmentSlot::Chest => {
                self.equipment.armor_drop_chances[2] = 2.0;
                self.equipment.chest.drop_chance = 2.0;
            }
            EquipmentSlot::Head => {
                self.equipment.armor_drop_chances[3] = 2.0;
                self.equipment.head.drop_chance = 2.0;
            }
        }
    }

    /// `AbstractHorse.isSaddleable()` : vivant, adulte et **apprivoisé**
    /// (`AbstractHorse.java:233-235`).
    pub fn is_horse_saddleable(&self) -> bool {
        is_horse_like(self.kind) && !self.baby && self.health > 0.0 && self.horse_tamed
    }

    /// `AbstractChestedHorse.canHaveChest()` (âne/mule/lama) : le cheval
    /// ordinaire n'accepte pas de coffre.
    pub fn can_have_horse_chest(&self) -> bool {
        matches!(
            self.kind,
            MobKind::Donkey | MobKind::Mule | MobKind::Llama | MobKind::TraderLlama
        ) && !self.baby
    }

    /// `AbstractHorse.getPassengersRidingOffset()` : hauteur × 0.75 ; les
    /// espèces à coffre reculent de 0.25 (`AbstractChestedHorse.java:56-58`).
    pub fn horse_riding_offset(&self) -> f32 {
        let base = self.height() * 0.75;
        if matches!(
            self.kind,
            MobKind::Donkey | MobKind::Mule | MobKind::Llama | MobKind::TraderLlama
        ) {
            base - 0.25
        } else if self.kind == MobKind::SkeletonHorse {
            base - 0.1875
        } else {
            base
        }
    }

    /// Applique un saut de cavalier (`AbstractHorse.executeRidersJump`).
    /// `forward` est la composante avant de `getRiddenInput` (> 0 = avance).
    pub fn execute_horse_jump(&mut self, scale: f32, forward: f32) {
        let d0 = self
            .horse_jump_strength()
            .min(crate::world::vehicle::HORSE_JUMP_STRENGTH * 2.0)
            * scale;
        self.velocity.y = d0;
        if forward > 0.0 {
            let rad = self.head_yaw.to_radians();
            self.velocity.x += rad.cos() * 0.4 * scale;
            self.velocity.z += rad.sin() * 0.4 * scale;
        }
        self.horse_jumping = true;
    }

    /// `AbstractHorse.getCustomJump()` : attribut `JUMP_STRENGTH`. Le moteur
    /// garde la valeur de base (voir écart documenté sur `horse_jump_strength`).
    pub fn horse_jump_strength(&self) -> f32 {
        self.horse_jump_strength
    }

    /// `AbstractHorse.getRiddenSpeed()` : attribut `MOVEMENT_SPEED`.
    pub fn horse_ridden_speed(&self) -> f32 {
        self.horse_movement_speed
    }

    /// `LivingEntity.travel` monté, avec la **vitesse d'attribut du cheval**
    /// (`getRiddenSpeed` → `MOVEMENT_SPEED`) au lieu de la constante générique
    /// (`LivingEntity.java:2144-2155`, `2188-2193`).
    pub fn horse_travel_ridden(
        &mut self,
        input: Vector3<f32>,
        on_ground: bool,
        block_friction: f32,
    ) {
        let len2 = input.x * input.x + input.y * input.y + input.z * input.z;
        if len2 >= 1.0e-7 {
            let v = if len2 > 1.0 {
                input / len2.sqrt()
            } else {
                input
            };
            let speed = if on_ground {
                self.horse_movement_speed * 0.216
                    / (block_friction * block_friction * block_friction)
            } else {
                self.horse_movement_speed * 0.1
            };
            let rad = self.yaw.to_radians();
            let (sin, cos) = (rad.sin(), rad.cos());
            let x = v.x * sin + v.z * cos;
            let z = v.z * sin - v.x * cos;
            self.velocity.x += x * speed;
            self.velocity.z += z * speed;
        }
        let f3 = if on_ground {
            block_friction * 0.91
        } else {
            0.91
        };
        self.velocity.x *= f3;
        self.velocity.z *= f3;
        self.velocity.y = (self.velocity.y - crate::world::vehicle::GRAVITY) * 0.98;
    }

    /// Échelle de l'entité : 0.5 bébé, × `0.255·taille` pour les slimes
    /// (`Slime.getDimensions`, Slime.java:200-202).
    pub fn scale(&self) -> f32 {
        let baby = if self.baby { 0.5 } else { 1.0 };
        baby * self.species_scale()
    }

    /// Échelle d'espèce : 1.0 sauf slime/magma cube (`0.255 × taille`).
    pub fn species_scale(&self) -> f32 {
        if self.is_slime() {
            behaviors::slime_scale(self.size)
        } else {
            1.0
        }
    }

    /// Slime ou magma cube (physique de saut, taille).
    pub fn is_slime(&self) -> bool {
        matches!(self.kind, MobKind::Slime | MobKind::MagmaCube)
    }

    /// `Slime.setSize(size, resetHealth)` (Slime.java:1784-1791) : borne la
    /// taille à `1..=127`, met à jour les PV max (`size²`, dérivés dans
    /// [`Mob::max_health`]) et remplit les PV si `reset_health`.
    pub fn set_slime_size(&mut self, size: i32, reset_health: bool) {
        if !self.is_slime() {
            return;
        }
        let size = size.clamp(1, 127);
        self.size = size;
        if reset_health {
            self.health = (size * size) as f32;
        }
    }

    /// Poisson (flop hors de l'eau, nage) — `AbstractFish` 1.20.1.
    fn is_fish(&self) -> bool {
        matches!(
            self.kind,
            MobKind::Cod
                | MobKind::Salmon
                | MobKind::TropicalFish
                | MobKind::Pufferfish
                | MobKind::Tadpole
        )
    }

    /// Mob dont les cibles de fuite/nage doivent rester **dans l'eau**
    /// (`AbstractFish`, `SquidFleeGoal`). Utilisé par `Panic`/`Avoid`.
    fn is_aquatic(&self) -> bool {
        self.is_fish()
            || matches!(
                self.kind,
                MobKind::Squid
                    | MobKind::GlowSquid
                    | MobKind::Dolphin
                    | MobKind::Guardian
                    | MobKind::ElderGuardian
                    | MobKind::Axolotl
            )
    }

    /// Grimpeur (araignée) — `Spider.onClimbable` (Spider.java:106-107).
    fn can_climb(&self) -> bool {
        matches!(self.kind, MobKind::Spider | MobKind::CaveSpider)
    }

    /// AABB du mob à sa position courante (dimensions du registre × échelle).
    pub fn aabb(&self) -> Aabb {
        let s = self.scale();
        let f = self.phantom_dimension_factor();
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            self.kind.width() * s * f,
            self.kind.height() * s * f,
        )
    }

    /// Facteur de `Phantom.getDimensions` (`(width + 0.2 × taille) / width`,
    /// Phantom.java:197-202) ; 1 pour les autres espèces.
    fn phantom_dimension_factor(&self) -> f32 {
        self.phantom
            .as_ref()
            .map(PhantomState::dimension_factor)
            .unwrap_or(1.0)
    }

    /// Largeur effective (échelle incluse) — pathfinding.
    pub fn width(&self) -> f32 {
        self.kind.width() * self.scale() * self.phantom_dimension_factor()
    }

    /// Hauteur effective (échelle incluse) — pathfinding. Le Warden qui émerge
    /// ou creuse est haut de 1 bloc (`Warden.getDimensions`).
    pub fn height(&self) -> f32 {
        if self.warden.as_ref().is_some_and(WardenState::is_short) {
            1.0
        } else {
            self.kind.height() * self.scale() * self.phantom_dimension_factor()
        }
    }

    /// Position des yeux (pour le regard) : 85 % de la hauteur ; le Phantom
    /// utilise `getStandingEyeHeight = height × 0.35` (Phantom.java:91-93).
    pub fn eye_position(&self) -> Vector3<f32> {
        let eye = if self.kind == MobKind::Phantom {
            self.height() * 0.35
        } else if self.kind == MobKind::Piglin {
            // `Piglin.getStandingEyeHeight` (Piglin.java:219-222) :
            // `AbstractPiglin.PIGLIN_EYE_HEIGHT` 1.79 − 0.82 pour un bébé.
            if self.baby {
                PIGLIN_EYE_HEIGHT - 0.82
            } else {
                PIGLIN_EYE_HEIGHT
            }
        } else if self.kind == MobKind::SnowGolem {
            // `SnowGolem.getStandingEyeHeight` (l. 127-129) : 1.7.
            SNOW_GOLEM_EYE_HEIGHT
        } else if matches!(self.kind, MobKind::Guardian | MobKind::ElderGuardian) {
            // `Guardian.getStandingEyeHeight` (l. 175-177) : `height × 0.5`.
            self.height() * 0.5
        } else if self.kind == MobKind::PiglinBrute {
            PIGLIN_EYE_HEIGHT
        } else {
            self.height() * 0.85
        };
        Vector3::new(self.position.x, self.position.y + eye, self.position.z)
    }

    /// `Entity.getLeashOffset()` (1.20.1) : point d'attache de la corde sur le
    /// mob, `(0, eyeHeight, bbWidth × 0.4)` avec les surcharges Vanilla des
    /// espèces courantes (`Pig`/`Wolf`/`Rabbit` 0.6·eye, `Ocelot`/`Parrot`
    /// 0.5·eye, `Fox` 0.55·eye, `SnowGolem` 0.75·eye, `Bee` 0.5·eye et
    /// 0.2·width, `Allay` 0.6·eye et 0.1·width, `IronGolem` 0.875·eye,
    /// `Llama`/`TraderLlama` 0.75·eye et 0.5·width). Le Camel (ancre animée)
    /// garde l'offset générique (écart documenté).
    pub fn leash_offset(&self) -> Vector3<f32> {
        let eye = self.height() * 0.85;
        let width = self.width();
        let (y, z) = match self.kind {
            MobKind::Pig | MobKind::Wolf | MobKind::Rabbit | MobKind::Strider => {
                (eye * 0.6, width * 0.4)
            }
            MobKind::Ocelot | MobKind::Parrot => (eye * 0.5, width * 0.4),
            MobKind::Fox => (eye * 0.55, width * 0.4),
            MobKind::SnowGolem => (eye * 0.75, width * 0.4),
            MobKind::Bee => (eye * 0.5, width * 0.2),
            MobKind::Allay => (eye * 0.6, width * 0.1),
            MobKind::IronGolem => (eye * 0.875, width * 0.4),
            MobKind::Llama | MobKind::TraderLlama => (eye * 0.75, width * 0.5),
            _ => (eye, width * 0.4),
        };
        Vector3::new(0.0, y, z)
    }

    /// Point d'attache de la corde en coordonnées monde : offset local tourné
    /// par le lacet du corps (`MobRenderer.renderLeash`, l. 52-58).
    pub fn leash_attached_position(&self) -> Vector3<f32> {
        let o = self.leash_offset();
        let (s, c) = self.yaw.to_radians().sin_cos();
        Vector3::new(
            self.position.x + c * o.z,
            self.position.y + o.y,
            self.position.z + s * o.z,
        )
    }

    /// `Mob.canBeLeashed` : `!isLeashed() && !(this instanceof Enemy)`.
    pub fn can_be_leashed(&self) -> bool {
        super::leash::can_be_leashed(self.kind.category(), self.leash.is_some())
    }

    /// `Mob.setLeashedTo(entity, true)` : attache et coupe la conduite.
    pub fn set_leashed_to(&mut self, holder: super::leash::LeashHolder) {
        self.leash = Some(holder);
        self.pending_lead_drop = false;
    }

    /// `Mob.dropLeash(notify, dropItem)` — `drop_item` fait apparaître l'item
    /// via [`Mob::take_pending_lead_drop`]. `notify` n'a pas d'équivalent
    /// réseau en solo (écart documenté).
    pub fn drop_leash(&mut self, drop_item: bool) {
        if self.leash.take().is_some() && drop_item {
            self.pending_lead_drop = true;
        }
    }

    /// Laisse lâchée ce tick, à transformer en item `lead` par l'app.
    pub fn take_pending_lead_drop(&mut self) -> bool {
        std::mem::take(&mut self.pending_lead_drop)
    }

    /// Tick serveur de la laisse (`PathfinderMob.tickLeash`) : rupture à
    /// `distance > 10`, tirage à `distance > 6`, sinon rien. `player` est la
    /// position des pieds du joueur pour un support [`LeashHolder::Player`].
    fn tick_leash(&mut self, player_pos: Option<Vector3<f32>>) {
        let Some(anchor) = self
            .leash
            .as_ref()
            .and_then(|holder| holder.anchor(player_pos))
        else {
            return;
        };
        let delta = anchor - self.position;
        let distance = delta.magnitude();
        match super::leash::tick_distance(distance, delta) {
            super::leash::LeashTick::Break => self.drop_leash(true),
            super::leash::LeashTick::Pull(accel) => self.velocity += accel,
            super::leash::LeashTick::Stay => {}
        }
    }

    /// `Mob.readAdditionalSaveData` / `restoreLeashFromSave` : `Leash` UUID
    /// (joueur importé) ou `X`/`Y`/`Z` (nœud, Y Java → moteur).
    pub fn apply_leash_nbt(&mut self, raw: &Tag) {
        self.leash = raw.get("Leash").and_then(super::leash::read_nbt);
        self.pending_lead_drop = false;
    }

    /// Écrit `Leash` dans le NBT d'export (retire la clé si non persistable).
    pub fn write_leash_nbt(&self, nbt: &mut Tag) {
        super::leash::write_nbt(nbt, self.leash.as_ref());
    }

    /// Vrai si le mob est dans l'eau (pieds ou mi-hauteur) — test simple.
    pub fn in_water(&self, world: &World) -> bool {
        let x = self.position.x.floor() as i32;
        let z = self.position.z.floor() as i32;
        let feet = world.get_block_world(x, self.position.y.floor() as i32, z);
        let mid =
            world.get_block_world(x, (self.position.y + self.height() * 0.5).floor() as i32, z);
        feet == BLOCK_WATER || mid == BLOCK_WATER
    }

    /// Vrai si le mob est dans la lave (pieds ou mi-hauteur) — utilisé par
    /// `Entity.baseTick` pour ne pas appliquer `on_fire` dans la lave.
    fn in_lava(&self, world: &World) -> bool {
        let x = self.position.x.floor() as i32;
        let z = self.position.z.floor() as i32;
        let feet = world.get_block_world(x, self.position.y.floor() as i32, z);
        let mid =
            world.get_block_world(x, (self.position.y + self.height() * 0.5).floor() as i32, z);
        feet == BLOCK_LAVA || mid == BLOCK_LAVA
    }

    /// Le mob est-il mort (PV ≤ 0) ? Le cadavre reste `DEATH_TICKS` ticks dans
    /// le monde (animation de mort) et n'est retiré qu'à
    /// `death_time >= DEATH_TICKS` par `App::update_mobs` ; butin/XP sont
    /// crédités une seule fois, dès le premier tick mort
    /// (`death_loot_dropped`, comme `LivingEntity.die`).
    pub fn is_dead(&self) -> bool {
        self.health <= 0.0
    }

    /// `LivingEntity.isAlive()` : vivant (PV > 0). Les cadavres en animation
    /// de mort ne le sont plus.
    pub fn is_alive(&self) -> bool {
        !self.is_dead()
    }

    /// Blocs de poudreuse à détruire (`PowderSnowBlock.entityInside`), à
    /// consommer par l'app après le tick (écriture `World` + son/particules).
    pub fn take_powder_snow_breaks(&mut self) -> Vec<(i32, i32, i32)> {
        std::mem::take(&mut self.pending_powder_snow_breaks)
    }

    /// `Entity.isInPowderSnow` du dernier tick (`checkInsideBlocks`).
    pub fn is_in_powder_snow(&self) -> bool {
        self.in_powder_snow
    }

    /// `LivingEntity.isPushable` pour un mob : vivant, non spectateur (aucun
    /// mob ne l'est), non accroché à un bloc grimpable, et exclusions
    /// Vanilla : `Bat.isPushable() == false`, `Warden` pas poussable en
    /// creusant/émergeant, `AbstractHorse.isPushable() == !isVehicle()`.
    pub fn is_pushable(&self, world: &World, has_passengers: bool) -> bool {
        if !self.is_alive() || self.discarded || self.kind == MobKind::Bat {
            return false;
        }
        if self.kind == MobKind::Warden
            && self
                .warden
                .as_ref()
                .is_some_and(|w| w.pose.is_digging_or_emerging())
        {
            return false;
        }
        if is_horse_like(self.kind) && has_passengers {
            return false;
        }
        !on_climbable_block(
            world,
            self.position.x,
            self.position.y,
            self.position.z,
        )
    }

    /// `LivingEntity.pushEntities` (l.2626-2643) pour ce mob : comptage des
    /// entités poussables dans son AABB (autres mobs + joueur) et application
    /// éventuelle des 6,0 dégâts `cramming` (`BYPASSES_ARMOR`, vanilla
    /// `i > 0 && list.size() > i - 1 && nextInt(4) == 0 && j > i - 1`).
    pub fn apply_cramming(
        &mut self,
        max_cramming: i64,
        pushable_total: usize,
        pushable_non_passengers: usize,
    ) -> bool {
        if self.is_dead() {
            return false;
        }
        let mut rng = self.rng;
        let due = cramming_due(
            max_cramming,
            pushable_total,
            pushable_non_passengers,
            &mut rng,
        );
        self.rng = rng;
        if due {
            self.hurt_kind(
                crate::entity::health::CRAMMING_DAMAGE,
                DamageKind::Generic,
            );
        }
        due
    }

    /// `Entity.fireImmune()` : le type de mob ignore le feu.
    pub fn is_fire_immune(&self) -> bool {
        mob_fire_immune(self.kind)
    }

    /// `Entity.isOnFire()` : `remainingFireTicks > 0` et non immunisé au feu.
    pub fn is_on_fire(&self) -> bool {
        self.fire_ticks > 0 && !self.is_fire_immune()
    }

    /// `Entity.setSecondsOnFire(secondes)` : `secondes × 20` ticks, seulement
    /// si cela rallonge la brûlure en cours (`remainingFireTicks < i`).
    pub fn set_seconds_on_fire(&mut self, seconds: i32) {
        let ticks = seconds * 20;
        if self.fire_ticks < ticks {
            self.fire_ticks = ticks;
        }
    }

    /// `Entity.clearFire()` : retire la brûlure.
    pub fn extinguish_fire(&mut self) {
        self.fire_ticks = 0;
    }

    /// `Entity.isInRain` : `Level.isRainingAt(blockPosition())` ou
    /// `isRainingAt(BlockPos.containing(x, bb.maxY, z))` — pluie active
    /// (`world_raining`, poussé par l'app depuis `App.weather`), ciel ouvert et
    /// précipitation `RAIN` du biome (la neige/les biomes secs ne comptent pas).
    pub fn is_in_rain(&self, world: &World) -> bool {
        if !self.world_raining {
            return false;
        }
        let x = self.position.x.floor() as i32;
        let z = self.position.z.floor() as i32;
        let y = self.position.y.floor() as i32;
        let top = (self.position.y + self.height()).floor() as i32;
        crate::world::block::environment::is_raining_at_with(world, (x, y, z), true)
            || crate::world::block::environment::is_raining_at_with(world, (x, top, z), true)
    }

    /// `Entity.baseTick` (l. 442-455) + `LivingEntity.baseTick` (l. 335-337,
    /// 388-390) : les mobs immunisés au feu éteignent immédiatement ; sinon
    /// 1 dégât `on_fire` tous les 20 ticks (hors lave), décrément d'un tick,
    /// puis extinction dans l'eau ou la pluie. La Résistance au feu annule
    /// les dégâts (`LivingEntity.isInvulnerableTo`, tag `IS_FIRE`) mais pas
    /// la brûlure.
    fn tick_fire(&mut self, world: &World) {
        if self.is_fire_immune() {
            self.fire_ticks = 0;
            return;
        }
        if self.fire_ticks > 0 {
            if self.fire_ticks % 20 == 0
                && !self.in_lava(world)
                && !self.has_effect("minecraft:fire_resistance")
            {
                self.hurt_kind(1.0, DamageKind::Generic);
            }
            self.fire_ticks -= 1;
        }
        let raining = self.is_in_rain(world);
        if self.fire_ticks > 0 && (self.in_water(world) || raining) {
            self.extinguish_fire();
        }
        // `Entity.baseTick` → `lavaHurt` : 4,0 dégâts `lava` et 15 s de feu
        // (immunisés au feu exclus, Résistance au feu annule les dégâts).
        if self.in_lava(world) {
            self.set_seconds_on_fire(15);
            if !self.has_effect("minecraft:fire_resistance") {
                self.hurt_kind(4.0, DamageKind::Generic);
            }
        }
        // `BaseFireBlock.entityInside` : +1 tick de feu (8 s au passage par 0),
        // puis dégâts `in_fire` (1,0 pour `fire`, 2,0 pour `soul_fire`).
        if let Some(damage) = self.fire_block_damage(world) {
            if self.fire_ticks <= 0 {
                self.set_seconds_on_fire(8);
            } else {
                self.fire_ticks += 1;
            }
            if !self.has_effect("minecraft:fire_resistance") {
                self.hurt_kind(damage, DamageKind::Generic);
            }
        }
        // `CampfireBlock.entityInside` (CampfireBlock.java:84-90) : 1,0/2,0
        // dégâts `in_fire` dans un feu de camp **allumé**, sans allumer l'entité
        // (pas de `setRemainingFireTicks`) ; `isInvulnerableTo` (source
        // `IS_FIRE`) protège les mobs immunisés au feu et
        // `EnchantmentHelper.hasFrostWalker` les bottes Frost Walker.
        if let Some(damage) = self.campfire_burn_damage(world) {
            if !self.is_fire_immune() && !self.has_effect("minecraft:fire_resistance") {
                self.hurt_kind(damage, DamageKind::Generic);
            }
        }
    }

    /// Dégâts du bloc de feu traversé (`BaseFireBlock.fireDamage` : 1,0 pour
    /// `fire`, 2,0 pour `soul_fire`), `None` hors d'un bloc de feu.
    fn fire_block_damage(&self, world: &World) -> Option<f32> {
        let x = self.position.x.floor() as i32;
        let z = self.position.z.floor() as i32;
        for y in [
            self.position.y.floor() as i32,
            (self.position.y + self.height() * 0.5).floor() as i32,
        ] {
            let block = world.get_block_world(x, y, z);
            if crate::world::block::fire::is_fire(block) {
                return Some(1.0);
            }
            if block != BLOCK_AIR && crate::minecraft_data::block_name(block) == "soul_fire" {
                return Some(2.0);
            }
        }
        None
    }

    /// `CampfireBlock.entityInside` (CampfireBlock.java:84-90) : dégâts
    /// `in_fire` d'un feu de camp **allumé** dont une cellule de l'AABB est
    /// traversée (`Entity.checkInsideBlocks`), `None` sinon. Les entités non
    /// vivantes et les bottes **Frost Walker**
    /// (`EnchantmentHelper.hasFrostWalker`) sont exemptées.
    fn campfire_burn_damage(&self, world: &World) -> Option<f32> {
        let frost_walker = self
            .equipment
            .feet
            .meta
            .as_ref()
            .is_some_and(|meta| meta.level("frost_walker") > 0);
        let aabb = self.aabb();
        let x0 = (aabb.min.x as f64 + 1.0e-7).floor() as i32;
        let y0 = (aabb.min.y as f64 + 1.0e-7).floor() as i32;
        let z0 = (aabb.min.z as f64 + 1.0e-7).floor() as i32;
        let x1 = (aabb.max.x as f64 - 1.0e-7).floor() as i32;
        let y1 = (aabb.max.y as f64 - 1.0e-7).floor() as i32;
        let z1 = (aabb.max.z as f64 - 1.0e-7).floor() as i32;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    if let Some(damage) = crate::world::block_entity::campfire::entity_inside_burn(
                        world.get_state_world(x, y, z),
                        true,
                        frost_walker,
                    ) {
                        return Some(damage);
                    }
                }
            }
        }
        None
    }

    /// `Mob.isSunBurnTick` (Mob.java:1404-1415) + `Zombie.aiStep` /
    /// `AbstractSkeleton.aiStep` : de jour, sans pluie, ciel visible et hors
    /// de l'eau, ~4 %/tick (`random × 30 < (1 − 0,4) × 2`). Un casque porté
    /// bloque l'embrasement et s'use de `rand(2)` par tick (casse à 0) ;
    /// sinon `setSecondsOnFire(8)`.
    fn tick_sun_burn(&mut self, world: &World) {
        if !sun_sensitive_kind(self.kind) || self.is_fire_immune() {
            return;
        }
        if !self.world_daytime || self.world_raining || self.in_water(world) {
            return;
        }
        let x = self.position.x.floor() as i32;
        let z = self.position.z.floor() as i32;
        let eye_y = self.eye_position().y.floor() as i32;
        if !crate::entity::spawn::sky_visible_at(world, x, eye_y, z) {
            return;
        }
        if rand01(&mut self.rng) * SUN_BURN_SCALE >= 0.6 * 2.0 {
            return;
        }
        let mut burn = true;
        if !self.equipment.head.is_empty() {
            if self.equipment.head.stack.is_damageable() {
                let max = self.equipment.head.stack.max_damage();
                let amount = rand_int(&mut self.rng, 2) as u16;
                self.equipment.head.stack.damage =
                    self.equipment.head.stack.damage.saturating_add(amount);
                if self.equipment.head.stack.damage >= max {
                    self.equipment.head.stack = ItemStack::EMPTY;
                    self.equipment.head.meta = None;
                    self.equipment.head.raw = None;
                }
            }
            burn = false;
        }
        if burn {
            self.set_seconds_on_fire(8);
        }
    }

    /// `LivingEntity.getMaxHealth()` : `MAX_HEALTH` de `createAttributes`
    /// (les chevaux tirent leur propre valeur à la naissance) + Health Boost
    /// (`+4 × niveau`, `HealthBoostMobEffect`).
    pub fn max_health(&self) -> f32 {
        let base = if self.kind == MobKind::Wolf && self.tame {
            // `Wolf.setTame(true)` : `MAX_HEALTH` de base 20 (8 sinon).
            20.0
        } else if is_horse_like(self.kind) {
            self.horse_max_health
        } else if self.is_slime() {
            // `Slime.setSize` : `MAX_HEALTH` de base = taille² (4² = 16 par défaut).
            let size = self.size.clamp(1, 127);
            (size * size) as f32
        } else {
            self.kind.max_health()
        };
        base + crate::entity::effect::health_boost_bonus(&self.effects)
    }

    /// `Entity.canBeAffected` (`LivingEntity.canBeAffected` l.929-938) : un
    /// mort-vivant (`MobType.UNDEAD`) ignore Régénération et Poison.
    pub fn can_be_affected(&self, effect_id: &str) -> bool {
        !(projectile::is_undead_kind(self.kind)
            && matches!(effect_id, "minecraft:regeneration" | "minecraft:poison"))
    }

    /// Tick des effets de statut des mobs (`LivingEntity.tickEffects`) :
    /// Poison (`1` / `25 >> ampl`, PV > 1, morts-vivants insensibles), Wither
    /// (`1` / `40 >> ampl`, létal), Régénération (`1` / `50 >> ampl`, +1 PV,
    /// morts-vivants insensibles). Appelé avant `ActiveEffects::tick` (durée
    /// restante encore intacte, comme `MobEffectInstance.tick`).
    fn tick_mob_effects(&mut self) {
        fn due(duration: i32, amplifier: i32, base: i32, age: i32) -> bool {
            let interval = base >> amplifier.clamp(0, 31);
            if interval <= 0 {
                return true;
            }
            let remaining = if duration == -1 { age } else { duration };
            remaining % interval == 0
        }
        let undead = projectile::is_undead_kind(self.kind);
        let poison = self
            .effects
            .get("minecraft:poison")
            .map(|e| (e.duration, e.amplifier));
        if let Some((duration, amplifier)) = poison {
            if !undead
                && self.health > 1.0
                && due(duration, amplifier, 25, self.age_ticks)
            {
                self.hurt_kind(1.0, DamageKind::Generic);
            }
        }
        let wither = self
            .effects
            .get("minecraft:wither")
            .map(|e| (e.duration, e.amplifier));
        if let Some((duration, amplifier)) = wither {
            if !self.is_dead() && due(duration, amplifier, 40, self.age_ticks) {
                self.hurt_kind(1.0, DamageKind::Generic);
            }
        }
        let regeneration = self
            .effects
            .get("minecraft:regeneration")
            .map(|e| (e.duration, e.amplifier));
        if let Some((duration, amplifier)) = regeneration {
            if !undead && !self.is_dead() && due(duration, amplifier, 50, self.age_ticks) {
                self.heal(1.0);
            }
        }
    }

    /// `LivingEntity.heal(amount)` : soigne en bornant à `getMaxHealth()`.
    pub fn heal(&mut self, amount: f32) {
        if amount > 0.0 {
            self.health = (self.health + amount).min(self.max_health());
        }
    }

    /// `IronGolem.isPlayerCreated()` (`DATA_FLAGS_ID & 1`, l. 234-237).
    pub fn is_player_created(&self) -> bool {
        self.iron_golem
            .map(|golem| golem.player_created)
            .unwrap_or(false)
    }

    /// `IronGolem.setPlayerCreated` (l. 239-247).
    pub fn set_player_created(&mut self, created: bool) {
        if let Some(golem) = self.iron_golem.as_mut() {
            golem.player_created = created;
        }
    }

    /// `IronGolem.getAttackAnimationTick` (l. 207-209).
    pub fn iron_golem_attack_animation_tick(&self) -> i32 {
        self.iron_golem
            .map(|golem| golem.attack_animation_ticks)
            .unwrap_or(0)
    }

    /// `IronGolem.getOfferFlowerTick` (l. 232).
    pub fn iron_golem_offer_flower_tick(&self) -> i32 {
        self.iron_golem
            .map(|golem| golem.offer_flower_ticks)
            .unwrap_or(0)
    }

    /// `IronGolem.offerFlower` (l. 209-218) : événement d'entité 11/34.
    pub fn offer_flower(&mut self, offering: bool) {
        if let Some(golem) = self.iron_golem.as_mut() {
            golem.offer_flower_ticks = if offering {
                IRON_GOLEM_OFFER_FLOWER_TICKS
            } else {
                0
            };
        }
    }

    /// `OfferFlowerGoal` (priorité 5) : pendant le jour, 1 chance sur 8000 par
    /// tick d'offrir une fleur au villageois le plus proche dans
    /// `(6, 2, 6)` blocs (OfferFlowerGoal.java:19-28). Le tick d'un mob ne
    /// voit pas les autres entités : l'app fournit les positions des
    /// villageois avant la boucle ([`Mob::tick_offer_flower`]).
    pub fn tick_offer_flower(&mut self, villagers: &[Vector3<f32>], day: bool) {
        let Some(golem) = self.iron_golem else {
            return;
        };
        if golem.offer_flower_ticks > 0 || !day || self.is_dead() {
            return;
        }
        if rand_int(&mut self.rng, IRON_GOLEM_OFFER_FLOWER_ODDS) != 0 {
            return;
        }
        let near = villagers.iter().any(|v| {
            (v.x - self.position.x).abs() <= IRON_GOLEM_OFFER_RANGE
                && (v.z - self.position.z).abs() <= IRON_GOLEM_OFFER_RANGE
                && (v.y - self.position.y).abs() <= IRON_GOLEM_OFFER_RANGE_Y
        });
        if near {
            // `OfferFlowerGoal.start` → `golem.offerFlower(true)`.
            self.offer_flower(true);
        }
    }

    /// `IronGolem.offerFlower(false)` quand la cible disparaît
    /// (`OfferFlowerGoal.stop`, l. 42-46).
    pub fn stop_offering_flower(&mut self) {
        self.offer_flower(false);
    }

    /// Coup porté à une autre créature ce tick (`IronGolem.doHurtTarget`) —
    /// consommé par l'app après la boucle des ticks.
    pub fn take_pending_mob_attack(&mut self) -> Option<MobAttack> {
        self.ai.pending_mob_attack.take()
    }

    /// `LivingEntity.tickDeath` (LivingEntity.java:538-543) : le compteur monte
    /// d'un tick ; le retrait (`remove(KILLED)`) est fait par l'app à 20.
    pub fn tick_death(&mut self) {
        self.death_time += 1;
    }

    /// Inflige des dégâts (point de branchement pour une attaque joueur) ;
    /// vrai si les dégâts ont été appliqués.
    ///
    /// Pose aussi les timers Vanilla : `lastHurtByMob` (100 ticks,
    /// `LivingEntity.java:419`) pour `PanicGoal`, et la colère persistante
    /// (`NeutralMob.startPersistentAngerTimer`, 20-39 s, EnderMan.java:82)
    /// pour les mêlées conditionnelles.
    pub fn hurt(&mut self, amount: f32) -> bool {
        self.hurt_kind(amount, DamageKind::Generic)
    }

    /// [`Mob::hurt`] avec la provenance Vanilla du coup. L'enderman réagit
    /// selon `EnderMan.hurt` (EnderMan.java:333-357) : le joueur ne le fait
    /// pas fuir, un projectile déclenche jusqu'à 64 `teleport()`, l'eau et
    /// les autres sources 9 fois sur 10 (`random.nextInt(10) != 0`).
    pub fn hurt_kind(&mut self, amount: f32, kind: DamageKind) -> bool {
        self.hurt_kind_sourced(amount, kind, None, None, false)
    }

    /// Cœur de [`Mob::hurt_kind`] : mémorise aussi l'entité tueuse identifiée
    /// (`DamageSource.getEntity()`) et sa variante/état pour le butin.
    fn hurt_kind_sourced(
        &mut self,
        amount: f32,
        kind: DamageKind,
        attacker: Option<MobKind>,
        frog_variant: Option<crate::entity::drops::FrogVariant>,
        charged_creeper: bool,
    ) -> bool {
        if amount <= 0.0 || self.is_dead() {
            return false;
        }
        // `Warden.isInvulnerableTo` : invulnérable pendant `DIGGING`/`EMERGING`
        // (aucune source du moteur n'a `BYPASSES_INVULNERABILITY`).
        if self
            .warden
            .as_ref()
            .is_some_and(|w| w.pose.is_digging_or_emerging())
        {
            return false;
        }
        // `Bat.hurt` (Bat.java:173-182) : côté serveur, un coup réveille la
        // chauve-souris (`setResting(false)`) avant `super.hurt`.
        if self.kind == MobKind::Bat && self.is_resting() {
            self.set_resting(false);
        }
        // `Animal.hurt` (Animal.java:71-78) : `this.inLove = 0` avant
        // `super.hurt` (tout coup non invulnérable annule le love mode).
        self.in_love = 0;
        // `LivingEntity.getDamageAfterMagicAbsorb` : Résistance réduit les
        // dégâts de `5 % × (amp + 1)`.
        let amount = amount * crate::entity::effect::resistance_damage_multiplier(&self.effects);
        if amount <= 0.0 {
            return false;
        }
        // `LivingEntity.actuallyHurt` : l'absorption encaisse avant les PV.
        let absorbed = self.absorption.min(amount);
        self.absorption -= absorbed;
        let amount = amount - absorbed;
        // `IronGolem.hurt` (l. 187-198) : compare la « fissuration » avant et
        // après le coup et joue `entity.iron_golem.damage` si elle a changé.
        let golem_crack_before = self
            .iron_golem
            .map(|_| iron_golem_crackiness(self.health, self.max_health()));
        self.health -= amount;
        // `LivingEntity.hurt` : remplace `lastDamageSource` (source + entité
        // causante) pour les conditions de butin évaluées à la mort.
        self.last_damage_kind = kind;
        self.last_attacker_kind = attacker;
        self.last_frog_variant = frog_variant;
        self.last_attacker_charged_creeper = charged_creeper;
        if let (Some(before), Some(_)) = (golem_crack_before, self.iron_golem) {
            if iron_golem_crackiness(self.health, self.max_health()) != before {
                self.pending_sounds.push("entity.iron_golem.damage");
            }
        }
        // `LivingEntity.hurt` (l. 1088-1091) : `hurtDuration = 10 ;
        // hurtTime = hurtDuration` à chaque coup appliqué. Le moteur n'a pas
        // d'`invulnerableTime` pour les mobs : chaque coup réel relance le
        // flash (écart documenté).
        self.hurt_time = HURT_DURATION;
        self.ai.panic_ticks = PANIC_TICKS;
        // `Warden.hurt` : `increaseAngerAt(entity, ANGRY + 20, false)` puis,
        // sans cible, `setAttackTarget` si le coup est direct (le joueur).
        if let Some(w) = self.warden.as_mut() {
            w.increase_anger(WARDEN_ANGER_ANGRY + WARDEN_ON_HURT_ANGER_BOOST, false);
            if kind == DamageKind::Player {
                // `Warden.hurt` : `if (brain.getMemory(ATTACK_TARGET).isEmpty())`
                // → `setAttackTarget` (efface `ROAR_TARGET`, `SonicBoom` cooldown
                // 200) ; une cible déjà présente n'est ni remplacée ni son
                // cooldown réinitialisé.
                if !w.attack_target {
                    w.roar_target = false;
                    w.attack_target = true;
                    w.sonic_cooldown = 200;
                }
            } else if kind == DamageKind::Projectile {
                // Proxy du `RECENT_PROJECTILE` Vanilla (100 ticks), posé à la
                // réception de la vibration du projectile.
                w.recent_projectile = WARDEN_RECENT_PROJECTILE_TICKS;
            }
        }
        let attacker_damage = matches!(
            kind,
            DamageKind::Player | DamageKind::Projectile | DamageKind::Mob
        );
        if self.kind == MobKind::IronGolem {
            // `IronGolem.startPersistentAngerTimer` (l. 145-147) :
            // `PERSISTENT_ANGER_TIME.sample(random)` = 400..=780.
            self.ai.anger_ticks = IRON_GOLEM_ANGER_MIN_TICKS
                + rand_int(&mut self.rng, IRON_GOLEM_ANGER_SAMPLE) as i32;
        } else if neutral_combat_kind(self.kind) && !attacker_damage {
            // Dégâts environnementaux (feu, soleil, eau, chute) : pas de
            // `HurtByTargetGoal`/`NeutralMob` sans entité attaquante.
        } else if self.ai.anger_ticks <= 0 {
            self.ai.anger_ticks =
                ANGER_MIN_TICKS + rand_int(&mut self.rng, ANGER_SPAN_TICKS) as i32;
        }
        if self.kind == MobKind::Enderman {
            match kind {
                DamageKind::Player => {}
                DamageKind::Projectile => {
                    self.ai.enderman_teleport_tries = ENDERMAN_PROJECTILE_TELEPORT_TRIES;
                }
                DamageKind::Water | DamageKind::Generic | DamageKind::Lightning | DamageKind::Mob => {
                    if rand_int(&mut self.rng, 10) != 0 {
                        self.ai.enderman_teleport_tries = 1;
                    }
                }
            }
        }
        // `Piglin.hurt` → `PiglinAi.wasHurtBy` : un coup du joueur désactive
        // l'admiration 400 ticks (PiglinAi.java:471-473) et annule la danse.
        if self.kind == MobKind::Piglin && kind == DamageKind::Player {
            self.ai.piglin_admiring_disabled = PIGLIN_ADMIRING_DISABLED_TICKS;
            self.ai.piglin_admiring_ticks = 0;
            self.ai.piglin_dancing = false;
            self.ai.piglin_celebration_ticks = 0;
            // `stopHoldingOffHandItem(this, false)` : l'item est équipé ou
            // rangé, pas perdu (`PiglinAi.wasHurtBy`, l. 461-466).
            self.piglin_stop_holding_offhand(false);
            // `PiglinAi.maybeRetaliate` → `setAngerTarget` (600 ticks).
            self.ai.piglin_angry = true;
            self.ai.anger_ticks = PIGLIN_ANGER_DURATION;
            self.ai.piglin_hunt_target = None;
        }
        // Réactions Brain des mobs de combat (`hurt` Vanilla) :
        //   - Zoglin.hurt → setAttackTarget(joueur/attaquant, expiration 200) ;
        //   - Hoglin.hurt → HoglinAi.wasHurtBy (bébé : retraite ; adulte :
        //     riposte différée au tick suivant, PACIFIED effacé) ;
        //   - PiglinBrute.hurt → PiglinBruteAi.wasHurtBy → maybeRetaliate
        //     (`ANGRY_AT` 600 ticks, résolu au tick suivant).
        if kind == DamageKind::Player {
            match self.kind {
                MobKind::Zoglin => {
                    if let Some(st) = self.zoglin.as_mut() {
                        st.target_player = true;
                        st.target_player_ticks = ZOGLIN_ATTACK_TARGET_EXPIRY;
                        st.target_mob = None;
                        st.target_mob_ticks = 0;
                        st.unreachable_ticks = 0;
                    }
                }
                MobKind::Hoglin => {
                    if let Some(st) = self.hoglin.as_mut() {
                        st.pacified_ticks = 0;
                        if self.baby {
                            st.pending_retreat_player = true;
                        } else {
                            st.pending_retaliate_player = true;
                        }
                    }
                }
                MobKind::PiglinBrute => {
                    if let Some(st) = self.piglin_brute.as_mut() {
                        st.pending_anger_player = true;
                    }
                }
                _ => {}
            }
        }
        // `Shulker.hurt` (l. 402-404) : sous 50 % de PV, 1 chance sur 4 de
        // `teleportSomewhere()` — différé au tick suivant (le `hurt` n'a pas
        // accès au monde), écart documenté.
        if self.kind == MobKind::Shulker
            && self.health < self.max_health() * 0.5
            && rand_int(&mut self.rng, 4) == 0
        {
            if let Some(st) = self.shulker.as_mut() {
                st.pending_teleport = true;
            }
        }
        true
    }

    /// Dégâts infligés par le joueur : mémorise le crédit de mise à mort
    /// (`LivingEntity.getLastHurtByPlayer` / `DamageSource.getEntity()`),
    /// utilisé par `Raider.die` pour appliquer Bad Omen au capitaine.
    pub fn hurt_from_player(&mut self, amount: f32) -> bool {
        self.hurt_by_player = true;
        let applied =
            self.hurt_kind_sourced(amount, DamageKind::Player, None, None, false);
        if applied {
            // `LivingEntity.hurt` : `setLastHurtByMob(Player)`.
            self.ai.last_hurt_by_mob = Some(EntityId::PLAYER);
            self.ai.last_hurt_by_mob_timestamp = self.age_ticks;
        }
        applied
    }

    /// Coup porté par une autre créature identifiée (`DamageSource.getEntity()`
    /// → `killer` de butin).
    pub fn hurt_from_mob(&mut self, amount: f32, attacker: MobKind) -> bool {
        self.hurt_kind_sourced(amount, DamageKind::Mob, Some(attacker), None, false)
    }

    /// Dégâts infligés par une grenouille (avec sa variante) : source des
    /// froglights du magma cube et des slimeballs de slime.
    pub fn hurt_from_frog(
        &mut self,
        amount: f32,
        variant: crate::entity::drops::FrogVariant,
    ) -> bool {
        self.hurt_kind_sourced(
            amount,
            DamageKind::Mob,
            Some(MobKind::Frog),
            Some(variant),
            false,
        )
    }

    /// Dégâts infligés par un creeper chargé : tête de creeper
    /// (`Creeper.dropCustomDeathLoot`).
    pub fn hurt_from_charged_creeper(&mut self, amount: f32) -> bool {
        self.hurt_kind_sourced(
            amount,
            DamageKind::Mob,
            Some(MobKind::Creeper),
            None,
            true,
        )
    }

    /// Dégâts d'un projectile (flèche, trident, boule de neige) : l'enderman
    /// tente 64 téléportations (`EnderMan.hurt`, EnderMan.java:348-352).
    pub fn hurt_from_projectile(&mut self, amount: f32) -> bool {
        self.hurt_kind_sourced(amount, DamageKind::Projectile, None, None, false)
    }

    /// Dégâts d'une flèche/`AbstractArrow` (flèche, flèche spectrale, trident) :
    /// `Shulker.hurt` (l. 396-400) renvoie faux sur un shulker fermé
    /// (`isClosed()`, `getRawPeekAmount() == 0`) quand l'entité directe est un
    /// `AbstractArrow` ; sinon blessure projectile ordinaire.
    pub fn hurt_from_arrow(&mut self, amount: f32) -> bool {
        if self.kind == MobKind::Shulker && self.is_shulker_closed() {
            return false;
        }
        self.hurt_from_projectile(amount)
    }

    /// Dégâts d'un projectile de shulker (`ShulkerBullet`) : même blessure
    /// qu'un projectile, mais `Shulker.hurt` (l. 405-410) déclenche
    /// `hitByShulkerBullet()` (téléportation + duplication) si le shulker
    /// n'a pas choisi la téléportation aléatoire « sous 50 % PV ».
    pub fn hurt_from_shulker_bullet(&mut self, amount: f32) -> bool {
        let applied = self.hurt_kind_sourced(
            amount,
            DamageKind::Projectile,
            Some(MobKind::Shulker),
            None,
            false,
        );
        if applied && self.kind == MobKind::Shulker {
            if let Some(st) = self.shulker.as_mut() {
                if !st.pending_teleport {
                    st.pending_hit_by_bullet = true;
                }
            }
        }
        applied
    }

    /// Dégâts d'un projectile d'un mob identifié (flèche de squelette/stray) :
    /// le tueur (`killer`) reste le tireur pour les conditions de butin.
    pub fn hurt_from_mob_projectile(&mut self, amount: f32, shooter: MobKind) -> bool {
        self.hurt_kind_sourced(amount, DamageKind::Projectile, Some(shooter), None, false)
    }

    /// Dégâts infligés par un **autre mob** (`index` dans `App::mobs`) :
    /// transmet l'attaquant (espèce pour le butin, index pour les réactions
    /// Brain `HurtBy`, riposte des Zoglins/Hoglins/PiglinBrutes,
    /// `HURT_BY_ENTITY`).
    pub fn hurt_from_mob_index(
        &mut self,
        amount: f32,
        attacker_kind: MobKind,
        attacker: usize,
    ) -> bool {
        self.hurt_from_mob_index_inner(amount, attacker_kind, attacker, None)
    }

    /// [`Mob::hurt_from_mob_index`] avec l'identifiant stable de l'attaquant
    /// (`TargetingConditions`/`HurtByTargetGoal` : `lastHurtByMob`).
    pub fn hurt_from_mob_entity(
        &mut self,
        amount: f32,
        attacker_kind: MobKind,
        attacker: usize,
        attacker_id: EntityId,
    ) -> bool {
        self.hurt_from_mob_index_inner(amount, attacker_kind, attacker, Some(attacker_id))
    }

    fn hurt_from_mob_index_inner(
        &mut self,
        amount: f32,
        attacker_kind: MobKind,
        attacker: usize,
        attacker_id: Option<EntityId>,
    ) -> bool {
        let applied =
            self.hurt_kind_sourced(amount, DamageKind::Mob, Some(attacker_kind), None, false);
        if applied {
            if let Some(id) = attacker_id {
                self.ai.last_hurt_by_mob = Some(id);
                self.ai.last_hurt_by_mob_timestamp = self.age_ticks;
            }
            match self.kind {
                MobKind::Zoglin => {
                    if let Some(st) = self.zoglin.as_mut() {
                        st.pending_retaliate_mob = Some(attacker);
                    }
                }
                MobKind::Hoglin => {
                    if let Some(st) = self.hoglin.as_mut() {
                        st.pacified_ticks = 0;
                        if self.baby {
                            st.pending_retreat_mob = Some(attacker);
                        } else {
                            st.pending_retaliate_mob = Some(attacker);
                        }
                    }
                }
                MobKind::PiglinBrute => {
                    if let Some(st) = self.piglin_brute.as_mut() {
                        st.pending_anger_mob = Some(attacker);
                    }
                }
                _ => {}
            }
        }
        applied
    }

    /// `PatrollingMonster.setPatrolLeader` : marque le chef (bannière funeste).
    pub fn set_patrol_leader(&mut self, leader: bool) {
        self.patrol_leader = leader;
    }

    /// `PatrollingMonster.isPatrolLeader` / `Raider.isPatrolLeader`.
    pub fn is_patrol_leader(&self) -> bool {
        self.patrol_leader
    }

    /// `PatrollingMonster.canBeLeader` : pillagers et vindicators forment les
    /// patrouilles ; les autres illagers ne sont chefs que via un raid.
    pub fn can_be_patrol_leader(&self) -> bool {
        matches!(self.kind, MobKind::Pillager | MobKind::Vindicator)
    }

    /// `LivingEntity.hasEffect(MobEffect)` : l'effet est-il actif ?
    pub fn has_effect(&self, id: &str) -> bool {
        self.effects.get(id).is_some()
    }

    /// `LivingEntity.absorptionAmount` (points restants).
    pub fn absorption_amount(&self) -> f32 {
        self.absorption
    }

    /// Applique les transitions du modificateur d'`AbsoptionMobEffect` :
    /// l'ancien état est `absorption_effect_amplifier`, le courant est relu
    /// dans `effects`. Un simple rafraîchissement ne recharge pas les points.
    fn sync_absorption_modifier(&mut self) {
        let new = self
            .effects
            .get(crate::entity::health::ABSORPTION_EFFECT)
            .map(|effect| effect.amplifier);
        let old = self.absorption_effect_amplifier;
        if old == new {
            return;
        }
        if let Some(amplifier) = old {
            self.absorption = (self.absorption
                - crate::entity::health::absorption_health(amplifier))
            .max(0.0);
        }
        if let Some(amplifier) = new {
            self.absorption += crate::entity::health::absorption_health(amplifier);
        }
        self.absorption_effect_amplifier = new;
    }

    /// `LivingEntity.addEffect(MobEffectInstance)`.
    pub fn add_effect(&mut self, effect: ActiveEffect) {
        if !self.can_be_affected(&effect.id) {
            return;
        }
        self.effects.add(effect);
        self.sync_absorption_modifier();
    }

    /// `LivingEntity.removeEffect(MobEffect)`.
    pub fn remove_effect(&mut self, id: &str) -> bool {
        let removed = self.effects.remove(id);
        if removed {
            self.sync_absorption_modifier();
        }
        removed
    }

    /// `ZombieVillager.isConverting()`.
    pub fn is_converting(&self) -> bool {
        self.zombie_conversion
            .as_ref()
            .is_some_and(|conversion| conversion.is_converting())
    }

    /// `ZombieVillager.startConverting(UUID, int)` : retire la faiblesse,
    /// applique `DAMAGE_BOOST` (durée = timer, amplificateur
    /// `min(difficultyId − 1, 0)`) et marque l'entité comme en conversion.
    /// Retourne vrai si le mob est bien un villageois zombie.
    pub fn start_converting(
        &mut self,
        starter: Option<[i32; 4]>,
        duration: i32,
        difficulty_id: i32,
    ) -> bool {
        if self.kind != MobKind::ZombieVillager {
            return false;
        }
        let Some(conversion) = self.zombie_conversion.as_mut() else {
            return false;
        };
        conversion.start(starter, duration);
        self.effects.remove("minecraft:weakness");
        self.effects.add(ActiveEffect {
            id: "minecraft:strength".to_string(),
            amplifier: (difficulty_id - 1).min(0),
            duration,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        true
    }

    /// Tick de conversion (`ZombieVillager.tick`) : progression `1..=15` par
    /// tick, fin quand le timer atteint 0. Retourne vrai si la conversion vient
    /// de se terminer.
    pub fn tick_zombie_villager_conversion(&mut self, world: &mut World) -> bool {
        if !self.is_converting() {
            return false;
        }
        let progress = self
            .zombie_conversion
            .as_mut()
            .map(|conversion| {
                conversion.conversion_progress(world, self.position, &mut self.rng)
            })
            .unwrap_or(0);
        let finished = if let Some(conversion) = self.zombie_conversion.as_mut() {
            conversion.conversion_time -= progress;
            conversion.conversion_time <= 0
        } else {
            false
        };
        if finished {
            self.finish_zombie_villager_conversion();
        }
        finished
    }

    /// `ZombieVillager.finishConversion` : devient un `Villager` avec la même
    /// `VillagerData` (type/profession/niveau), les potins, l'XP et l'événement
    /// de réputation `ZOMBIE_VILLAGER_CURED` pour le joueur guérisseur.
    ///
    /// Écart documenté : l'équipement n'est pas transféré (Vanilla ne le copie
    /// pas ; les objets à chance de drop > 1 sont lâchés, les objets maudits
    /// vont dans l'inventaire du villageois, non modélisé ici).
    pub fn finish_zombie_villager_conversion(&mut self) -> bool {
        if self.kind != MobKind::ZombieVillager {
            return false;
        }
        let Some(conversion) = self.zombie_conversion.take() else {
            return false;
        };
        let mut rng = self.rng;
        let seed = super::villager::mix_seed(&mut rng);
        self.rng = rng;
        let mut villager = super::villager::VillagerState::from_conversion(
            conversion.profession,
            &conversion.villager_type,
            conversion.level,
            conversion.villager_xp,
            conversion.gossips.as_ref(),
            conversion.conversion_starter,
            seed,
        );
        // `ZombieVillager.finishConversion` transfère `tradeOffers` au
        // villageois final (`Villager.readAdditionalSaveData` côté NBT).
        if let Some(offers) = conversion.trade_offers.as_ref() {
            villager.load_offers_nbt(offers);
        }
        // `finalizeSpawn(..., CONVERSION, ...)` : type par biome déjà porté par
        // `VillagerData` ; on garde la valeur transmise par le zombie.
        villager.anchor = self.position;
        // `convertTo` crée une entité neuve : santé pleine, aucun effet hérité.
        self.kind = MobKind::Villager;
        self.health = self.kind.max_health();
        self.villager = Some(villager);
        self.effects = ActiveEffects::default();
        self.sync_absorption_modifier();
        // `villager.addEffect(new MobEffectInstance(MobEffects.CONFUSION, 200, 0))`.
        self.effects.add(ActiveEffect {
            id: "minecraft:nausea".to_string(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        self.pending_villager_converted = true;
        true
    }

    /// Consomme l'événement de conversion terminée (`LevelEvent` 1027).
    pub fn take_pending_villager_converted(&mut self) -> bool {
        std::mem::take(&mut self.pending_villager_converted)
    }

    /// Un tick (1/20 s) : sélection du but, exécution, physique, regard.
    /// Retourne les dégâts à infliger au joueur (cf. doc de module).
    ///
    /// Difficulté Vanilla **Normal** (`DEFAULT_DIFFICULTY`) : `breeding.rs` et
    /// les tests passent par cette entrée ; l'app utilise [`Mob::tick_ctx`].
    pub fn tick(&mut self, world: &mut World, player: Option<&PlayerPhysics>) -> Option<f32> {
        self.tick_ctx(world, player, false, DEFAULT_DIFFICULTY)
    }

    /// Variante avec **blé en main** (`holding_wheat`, `TemptGoal`) et
    /// **difficulté du monde** (`difficulty`, id Vanilla 0..3 — inaccuracy de
    /// la flèche du squelette `14 − 4 × difficulté`, AbstractSkeleton.java:181) :
    /// c'est cette entrée qu'utilise `App::update_mobs`.
    pub fn tick_ctx(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        holding_wheat: bool,
        difficulty: i32,
    ) -> Option<f32> {
        self.tick_ctx_with_view(world, player, holding_wheat, difficulty, None)
    }

    /// Variante de [`Mob::tick_ctx`] avec un snapshot d'entités du tick
    /// (`EntityView`, construit par `app::mobs::update_mobs`) : le
    /// `targetSelector` y lit les autres mobs et le joueur. Sans snapshot
    /// (`None`), une vue locale réduite au joueur + ce mob est construite
    /// (tests et mobs isolés).
    pub fn tick_ctx_with_view(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        holding_wheat: bool,
        difficulty: i32,
        view: Option<&EntityView>,
    ) -> Option<f32> {
        self.age_ticks += 1;
        // `LivingEntity.baseTick` : oubli de `lastHurtByMob` après 100 ticks
        // (`tickCount - lastHurtByMobTimestamp > 100`).
        if self.ai.last_hurt_by_mob.is_some()
            && self.age_ticks - self.ai.last_hurt_by_mob_timestamp > 100
        {
            self.ai.last_hurt_by_mob = None;
            self.ai.last_hurt_by_mob_timestamp = self.age_ticks;
        }
        // `Entity.baseTick` : `wasInPowderSnow = isInPowderSnow; isInPowderSnow = false`
        // (remis à vrai par `checkInsideBlocks` dans `move` ce tick).
        self.in_powder_snow = false;
        // `LivingEntity.baseTick` (l. 394-396) : `if (hurtTime > 0) --hurtTime`.
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        // `LivingEntity.baseTick` (l. 402-404) : `if (isDeadOrDying() &&
        // level.shouldTickDeath(this)) tickDeath();`. Le cadavre ne joue plus
        // l'IA ni la physique : ses membres restent figés pendant l'animation.
        if self.is_dead() {
            self.tick_death();
            return None;
        }
        // `Entity.baseTick` + `LivingEntity.baseTick` : brûlure (`on_fire`
        // 1 dégât / 20 ticks, extinction eau/pluie, immunité au feu), lave et
        // blocs de feu.
        self.tick_fire(world);
        // `Zombie.aiStep` / `AbstractSkeleton.aiStep` : combustion au soleil.
        self.tick_sun_burn(world);
        // `LivingEntity.tickEffects` : Poison / Wither / Régénération, puis
        // durée −1/tick et retrait à 0 ; Health Boost expiré borne les PV.
        self.tick_mob_effects();
        self.effects.tick();
        self.sync_absorption_modifier();
        if self.health > self.max_health() {
            self.health = self.max_health();
        }
        // `IronGolem.aiStep` (l. 100-113) : décrément des animations d'attaque
        // et d'offrande de fleur. `aiStep` tourne aussi sur un cadavre ? Non :
        // `isDeadOrDying` est sorti plus haut, comme `LivingEntity.tick`.
        if let Some(golem) = self.iron_golem.as_mut() {
            if golem.attack_animation_ticks > 0 {
                golem.attack_animation_ticks -= 1;
            }
            if golem.offer_flower_ticks > 0 {
                golem.offer_flower_ticks -= 1;
            }
        }
        // `PiglinAi.updateActivity` : mémoires de troc/danse (le Brain Vanilla
        // les avance dans `customServerAiStep`).
        self.piglin_tick(world);
        // `EnderMan.customServerAiStep` (EnderMan.java:237-247) : le soleil
        // efface la cible et déclenche `teleport()`.
        self.enderman_sun_teleport_tick(world);
        // `LivingEntity.aiStep` (LivingEntity.java:2579-2581) : un mob
        // `isSensitiveToWater` (l'enderman) subit 1 dégât d'eau par tick.
        let in_water = self.in_water(world);
        if self.kind == MobKind::Enderman && in_water {
            self.hurt_kind(1.0, DamageKind::Water);
        }
        // `EnderMan.hurt` différé : les `teleport()` tentés par le coup.
        if self.ai.enderman_teleport_tries > 0 {
            let tries = std::mem::take(&mut self.ai.enderman_teleport_tries);
            self.enderman_teleport(world, tries);
        }
        // `ZombieVillager.tick` : la progression de guérison avance avant l'IA.
        if self.kind == MobKind::ZombieVillager {
            self.tick_zombie_villager_conversion(world);
        }
        if self.ai.attack_cooldown > 0 {
            self.ai.attack_cooldown -= 1;
        }
        if self.ai.wander_pause > 0 {
            self.ai.wander_pause -= 1;
        }
        if self.ai.panic_ticks > 0 {
            self.ai.panic_ticks -= 1;
        }
        if self.ai.anger_ticks > 0 {
            self.ai.anger_ticks -= 1;
            if self.ai.anger_ticks == 0 {
                // `NeutralMob.stopBeingAngry`/`updatePersistentAnger` : le
                // piglin redevient neutre envers le joueur.
                self.ai.piglin_angry = false;
            }
        }
        // `AgeableMob.aiStep` (AgeableMob.java:127-136) : serveur, un bébé
        // vieillit de +1/tick (−age → 0) ; un adulte en cooldown décrémente
        // de 1/tick.
        if self.baby {
            self.baby_age -= 1;
            if self.baby_age <= 0 {
                self.baby_age = 0;
                self.baby = false;
            }
        } else if self.breed_cooldown > 0 {
            self.breed_cooldown -= 1;
        }
        // `Animal.aiStep` (Animal.java:53-69) : `inLove` est remis à 0 tant
        // que `getAge() != 0` (bébé ou cooldown) ; sinon il décrémente.
        if self.get_age() != 0 {
            self.in_love = 0;
        } else if self.in_love > 0 {
            self.in_love -= 1;
        }

        // Aggro au regard de l'enderman : `EndermanLookForPlayerGoal` compte
        // `aggroTime` = 5 ticks de regard avant de cibler (EnderMan.java:485-489).
        if self.kind == MobKind::Enderman {
            let stared = player
                .map(|p| self.is_looking_at_me(world, p))
                .unwrap_or(false);
            if stared {
                self.ai.stare_ticks += 1;
            } else {
                self.ai.stare_ticks = 0;
            }
            // `EnderMan.setTarget` (EnderMan.java:112-126) : `targetChangeTime`
            // est le tick du ciblage, remis à 0 quand la cible disparaît.
            if self.is_creepy() {
                if self.ai.enderman_target_tick == 0 {
                    self.ai.enderman_target_tick = self.age_ticks;
                }
            } else {
                self.ai.enderman_target_tick = 0;
            }
        }

        let in_water = self.in_water(world);
        // `PathfinderMob.tickLeash` : rupture / tirage avant les buts.
        self.tick_leash(player.map(|p| Vector3::new(p.position.x, p.position.y, p.position.z)));
        // `Mob.tick` (Mob.java:332-336) : `updateControlFlags` tous les 5
        // ticks (`tickCount % 5 == 0`).
        if self.age_ticks % 5 == 0 {
            self.update_control_flags();
        }
        // `ElderGuardian.customServerAiStep` (ElderGuardian.java:60-68) :
        // `(tickCount + getId()) % 1200 == 0` → `DIG_SLOWDOWN` 6000 ticks
        // amplificateur 2 aux joueurs à ≤ 50 blocs (l'app filtre survie/
        // aventure et applique l'effet, seule détentrice de `PlayerHealth`).
        if self.kind == MobKind::ElderGuardian
            && self
                .age_ticks
                .wrapping_add(self.entity_id)
                .rem_euclid(ELDER_GUARDIAN_EFFECT_INTERVAL)
                == 0
        {
            if let Some(p) = player {
                let dx = p.position.x - self.position.x;
                let dy = p.position.y - self.position.y;
                let dz = p.position.z - self.position.z;
                if dx * dx + dy * dy + dz * dz
                    < ELDER_GUARDIAN_EFFECT_RADIUS * ELDER_GUARDIAN_EFFECT_RADIUS
                {
                    self.pending_elder_guardian_curse = true;
                }
            }
        }
        // `Shulker.tick` (l. 184-197) + blessures différées (téléportation,
        // duplication) : état serveur avant les buts.
        if self.kind == MobKind::Shulker {
            self.shulker_tick_state(world, view);
        }
        // Wither : `WitherBoss.aiStep` commence par amortir la vitesse
        // (`× (1, 0.6, 1)`) puis accélère vers la cible (montée 0.3 si sous la
        // cible, rapprochement horizontal 0.3 au-delà de 3 blocs,
        // WitherBoss.java:141-165) avant `super.aiStep()` (buts + moveControl).
        if self.kind == MobKind::Wither {
            self.tick_wither_ai_step(player);
        }
        // Chauve-souris : `customServerAiStep` + `Bat.tick` (repos/prise de
        // vol, trajectoire aléatoire vers `targetPosition`, gravité).
        if self.kind == MobKind::Bat {
            self.tick_bat(world, player);
            self.apply_bat_physics(world, in_water);
            self.update_head(player);
            return None;
        }
        // Phantom : `FlyingMob` dédié (`Phantom.java`), hors sélecteur
        // générique : `PhantomMoveControl` approche la cible par
        // `deltaMovement += (voulu - deltaMovement) × 0.2`, puis
        // `FlyingMob.travel` (friction 0.91, sans gravité).
        if self.kind == MobKind::Phantom {
            let damage = self.tick_phantom(world, player);
            self.apply_flying_mob_travel(world, in_water);
            self.update_head(player);
            return damage;
        }
        // Abeille : ruche/pollinisation/colère (`Bee.java`), vol dédié via
        // `FlyingMoveControl(20, true)` (`hoversInPlace = true`).
        if self.kind == MobKind::Bee {
            let damage = self.tick_bee(world, player, difficulty);
            self.tick_flying_navigation(world);
            self.tick_flying_move_control();
            self.apply_flying_control_physics(world, in_water);
            self.update_head(player);
            return damage;
        }
        // Vex : vol sans gravité (`Vex.tick` : `noPhysics`, `setNoGravity`),
        // charge et durée de vie limitée (`Vex.java`). `noPhysics` est porté
        // par un déplacement direct (pas de balayage de collision).
        if self.kind == MobKind::Vex {
            let damage = self.tick_vex(world, player);
            self.apply_vex_flight();
            self.update_head(player);
            return damage;
        }
        // Ghast : `FlyingMob` dédié : `GhastMoveControl` ajoute des impulsions
        // de 0.1 toutes les 2..6 ticks (après `canReach`), puis
        // `FlyingMob.travel` (friction 0.91, sans gravité), errance
        // `RandomFloatAroundGoal` et tir chargé `GhastShootFireballGoal`.
        if self.kind == MobKind::Ghast {
            let damage = self.tick_ghast(world, player);
            self.apply_flying_mob_travel(world, in_water);
            self.update_head(player);
            return damage;
        }
        // Warden : `Brain` dédié (`WardenAi`), hors sélecteur de buts générique.
        if self.kind == MobKind::Warden {
            let damage = self.tick_warden(world, player);
            // `WardenAi.initCoreActivity` : `new Swim(0.8F)` — dans l'eau, la
            // poussée `Float` moteur s'applique (le Brain n'a pas de
            // GoalSelector mais porte bien le comportement Swim).
            if in_water && !self.discarded {
                self.ai.active = Some(Goal::Float);
            }
            self.apply_physics(world, in_water);
            self.update_head(player);
            return damage;
        }
        // Zoglin, Hoglin, PiglinBrute : Brain dédié hors `GoalSelector`
        // (`Zoglin.java`, `HoglinAi.java`, `PiglinBruteAi.java`). Le contexte
        // inter-entités (senseurs) est préparé par `ai::assign_brain_contexts`.
        if self.kind == MobKind::Zoglin {
            let damage = self.tick_zoglin(world, player);
            self.apply_physics(world, in_water);
            self.update_head(player);
            return damage;
        }
        if self.kind == MobKind::Hoglin {
            let damage = self.tick_hoglin(world, player);
            self.apply_physics(world, in_water);
            self.update_head(player);
            return damage;
        }
        if self.kind == MobKind::PiglinBrute {
            let damage = self.tick_piglin_brute(world, player);
            self.apply_physics(world, in_water);
            self.update_head(player);
            return damage;
        }
        // Illagers à compétences : l'automate dédié gère les sorts/attaques
        // (`SpellcasterIllager`, `Witch`, `Ravager`) puis, hors incantation,
        // délègue le déplacement au sélecteur générique.
        let mut special_ai = false;
        let mut special_freeze = false;
        let mut special_damage = None;
        match self.kind {
            MobKind::Evoker => {
                special_ai = self.tick_evoker(world, player);
                special_freeze = special_ai;
            }
            MobKind::Witch => {
                special_ai = self.tick_witch(world, player);
                special_freeze = self.witch.map(|w| w.drinking).unwrap_or(false);
            }
            MobKind::Ravager => {
                special_damage = self.tick_ravager(world, player);
                special_freeze = self.ravager_is_immobile();
                special_ai = special_freeze;
            }
            MobKind::Blaze => {
                let (engaged, damage) = self.tick_blaze(world, player);
                special_ai = engaged;
                special_damage = damage;
            }
            _ => {}
        }
        if special_ai {
            if special_freeze {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.ai.jump = false;
                self.ai.nav.stop();
            }
            self.apply_physics(world, in_water);
            self.update_head(player);
            return special_damage;
        }
        // Activités prioritaires du Brain de piglin (retraite, chasse au
        // hoglin, monture de bébé, fuite du feu des âmes) : elles remplacent
        // le sélecteur de buts ce tick.
        if self.kind == MobKind::Piglin
            && self.piglin_activity_tick(world, player, difficulty)
        {
            self.apply_physics(world, in_water);
            self.update_head(player);
            return None;
        }
        // `Ravager.updateControlFlags` (Ravager.java:75-82) : un passager
        // `Mob` hors `RAIDERS` coupe MOVE/JUMP/LOOK/TARGET. Le Ravager reste
        // immobile (le tick d'état — rugissement/étourdissement — a déjà eu
        // lieu dans `tick_ravager`).
        if self.kind == MobKind::Ravager && !self.ravager_ai_enabled() {
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
            self.ai.nav.stop();
            self.apply_physics(world, in_water);
            self.update_head(player);
            return None;
        }
        // `SitWhenOrderedToGoal` : un animal apprivoisé et assis (loup, chat,
        // perroquet) reste immobile et ne sélectionne aucun but de déplacement.
        let seated = self.sitting && self.tame
            && matches!(self.kind, MobKind::Wolf | MobKind::Cat | MobKind::Parrot);
        let mut damage = if seated {
            self.ai.goal_selector.reset_running_flags();
            self.ai.target_selector.reset_running_flags();
            self.ai.active = None;
            self.ai.walk_target = None;
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
            self.ai.nav.stop();
            self.fly_nav.stop();
            self.flying_control.move_to = false;
            None
        } else {
            // `Mob.serverAiStep` : cadence 1 tick/2 selon la parité
            // `(tick du monde + entity_id)`, `goalSelector` + `targetSelector`
            // puis `tickRunningGoals(true)` (tick des buts actifs).
            self.tick_goal_selectors(
                world,
                in_water,
                player,
                holding_wheat,
                difficulty,
                view,
            )
        };
        // `Creeper.tick` (Creeper.java:132-140) : hors `SwellGoal`, la mèche
        // redescend de 1/tick (`swell += swellDir`, dir = -1).
        if self.kind == MobKind::Creeper && !self.ai.goal_is_active(Goal::Swell) {
            self.ai.swell = (self.ai.swell - 1).max(0);
            self.ai.swell_dir = -1;
        }
        // `RangedBowAttackGoal` / `RangedCrossbowAttackGoal` : encore portés
        // hors sélecteur (suspendent les buts génériques le temps du tir) ;
        // les buts migrés (dont `RangedAttackGoal`, `MeleeAttackGoal`,
        // `SwellGoal`, `SlimeJump`) ont déjà été tickés par le sélecteur.
        if self.villager.is_some() {
            // IA villageoise (métiers, POI, sommeil, commerce) : elle remplace
            // le sélecteur de buts générique (la table Vanilla de `Villager`
            // est un `Brain`, sans `registerGoals`). `run_brain` pose
            // `desired`/`yaw` ; physique et regard restent inchangés.
            super::villager::run_brain(self, world, player);
            damage = None;
        } else if self.ranged_attack_tick(world, player, difficulty) {
            damage = None;
        } else if matches!(self.kind, MobKind::Piglin | MobKind::Pillager)
            && self.crossbow_attack_tick(world, player, difficulty, false)
        {
            damage = None;
        }
        // `Shulker.getDeltaMovement()` vaut `Vec3.ZERO` et `setDeltaMovement`
        // est un no-op (Shulker.java:281-287) : pas de physique/gravité, la
        // position reste au centre du bloc de rattachement.
        if self.kind == MobKind::Shulker {
            self.velocity = Vector3::new(0.0, 0.0, 0.0);
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.update_head(player);
            return damage;
        }
        // Mobs à `FlyingMoveControl` (perroquet, wither ; l'abeille est
        // traitée plus haut) : `FlyingPathNavigation.tick` (cible +
        // speedModifier) → `FlyingMoveControl.tick` → `LivingEntity.travel`
        // avec gravité conditionnelle (`isNoGravity`).
        if self.has_flying_move_control() {
            self.tick_flying_navigation(world);
            self.tick_flying_move_control();
            self.apply_flying_control_physics(world, in_water);
            if self.kind == MobKind::Parrot {
                // `Parrot.aiStep` → `calculateFlapping` (amortit la chute).
                self.parrot_fall_drag();
            }
        } else {
            self.apply_physics(world, in_water);
        }
        // `SnowGolem.aiStep` (l. 84-116) : fonte en biome chaud + traînée de
        // neige (`mobGriefing`) après le déplacement du tick.
        if self.kind == MobKind::SnowGolem {
            self.snow_golem_ai_step(world);
        }
        self.update_head(player);
        damage
    }

    /// Projectile tiré pendant le tick courant (flèche de squelette/stray),
    /// à faire apparaître par l'app (`projectile::spawn_projectile`).
    pub fn take_pending_projectile(&mut self) -> Option<Projectile> {
        self.ai.pending_projectile.take()
    }

    /// Invocations d'Evoker du tick (Vex) — `EvokerSummonSpellGoal`.
    pub fn take_pending_summons(&mut self) -> Vec<SummonSpawn> {
        std::mem::take(&mut self.pending_summons)
    }

    /// Crocs d'Evoker du tick — `EvokerAttackSpellGoal`.
    pub fn take_pending_fangs(&mut self) -> Vec<FangSpawn> {
        std::mem::take(&mut self.pending_fangs)
    }

    /// Sons `entity.*` du tick (sorts, charge du Vex, potions, Ravager) —
    /// vue historique en noms seuls ; inclut les événements avec pitch/volume.
    pub fn take_pending_sounds(&mut self) -> Vec<&'static str> {
        let mut out = std::mem::take(&mut self.pending_sounds);
        out.extend(
            std::mem::take(&mut self.pending_sound_events)
                .into_iter()
                .map(|event| event.name),
        );
        out
    }

    /// Particules du tick (sorts, sorcière, rugissement).
    pub fn take_pending_particles(&mut self) -> Vec<MobParticle> {
        std::mem::take(&mut self.pending_particles)
    }

    /// Mouton bleu transformé par WOLOLO ce tick (index `self.mobs`).
    pub fn take_pending_wololo_target(&mut self) -> Option<usize> {
        self.pending_wololo_target.take()
    }

    /// Recul de mêlée du tick courant (vitesse absolue à appliquer au joueur),
    /// consommé par `app/mobs.rs` après `tick_ctx`.
    pub fn take_pending_knockback(&mut self) -> Option<Vector3<f32>> {
        self.ai.pending_knockback.take()
    }

    /// Sons du tick à jouer par l'app (`entity.phantom.swoop`,
    /// `entity.bee.pollinate`, `entity.creeper.primed`…).
    pub fn take_pending_mob_sounds(&mut self) -> Vec<(&'static str, f32)> {
        std::mem::take(&mut self.pending_mob_sounds)
    }

    /// Tous les sons du tick avec volume/pitch (file historique
    /// `pending_sounds` → volume 1 / pitch 1, plus les événements sonores
    /// détaillés). Consommé par `app::mobs::update_mobs`.
    pub fn take_sound_events(&mut self) -> Vec<MobSoundEvent> {
        let mut out: Vec<MobSoundEvent> = std::mem::take(&mut self.pending_sounds)
            .into_iter()
            .map(|name| MobSoundEvent {
                name,
                volume: 1.0,
                pitch: 1.0,
            })
            .collect();
        out.extend(std::mem::take(&mut self.pending_sound_events));
        out
    }

    /// Pousse un son avec volume/pitch Vanilla (`Level.playSound`).
    pub(crate) fn push_sound_event(&mut self, name: &'static str, volume: f32, pitch: f32) {
        self.pending_sound_events.push(MobSoundEvent {
            name,
            volume,
            pitch,
        });
    }

    /// Poison d'araignée des cavernes à appliquer au joueur (ticks), consommé
    /// par l'app.
    pub fn take_pending_player_poison_ticks(&mut self) -> Option<i32> {
        let ticks = std::mem::take(&mut self.pending_player_poison_ticks);
        (ticks > 0).then_some(ticks)
    }

    /// `ElderGuardian.customServerAiStep` : le joueur est dans le rayon de 50
    /// blocs au tick d'effet, l'app applique `DIG_SLOWDOWN` (survie/aventure).
    pub fn take_pending_elder_guardian_curse(&mut self) -> bool {
        std::mem::take(&mut self.pending_elder_guardian_curse)
    }

    /// Clone de shulker demandé par `hitByShulkerBullet` (position d'origine),
    /// à faire apparaître par l'app.
    pub fn take_pending_shulker_clone(&mut self) -> Option<Vector3<f32>> {
        self.shulker
            .as_mut()
            .and_then(|state| state.pending_clone.take())
    }

    /// `Creeper.thunderHit` (Creeper.java:197-200) : la foudre charge le
    /// creeper (`DATA_IS_POWERED = true`).
    pub fn thunder_hit(&mut self) {
        if self.kind == MobKind::Creeper {
            self.powered = true;
        }
    }

    /// `Creeper.isPowered` (Creeper.java:181-183).
    pub fn is_powered(&self) -> bool {
        self.kind == MobKind::Creeper && self.powered
    }

    /// `Creeper.setPowered` (champ synchronisé `DATA_IS_POWERED`).
    pub fn set_powered(&mut self, powered: bool) {
        if self.kind == MobKind::Creeper {
            self.powered = powered;
        }
    }

    /// Rayon d'explosion effectif (`explosionRadius × (isPowered ? 2 : 1)`,
    /// `Creeper.explodeCreeper`, Creeper.java:224-232).
    pub fn creeper_explosion_radius(&self) -> f32 {
        self.explosion_radius * if self.is_powered() { 2.0 } else { 1.0 }
    }

    /// `Phantom.getPhantomSize`/`setPhantomSize` (Phantom.java:78-89).
    pub fn phantom_size(&self) -> i32 {
        self.phantom.as_ref().map(|p| p.size).unwrap_or(0)
    }

    pub fn set_phantom_size(&mut self, size: i32) {
        if let Some(p) = self.phantom.as_mut() {
            p.size = size.clamp(0, 64);
        }
    }

    /// Phase d'attaque du Phantom (tests/app).
    pub fn phantom_phase(&self) -> Option<PhantomPhase> {
        self.phantom.as_ref().map(|p| p.phase)
    }

    /// `Bee.hasNectar`/`setHasNectar` (Bee.java:480-490).
    pub fn has_nectar(&self) -> bool {
        self.bee.as_ref().is_some_and(|b| b.has_nectar)
    }

    pub fn set_has_nectar(&mut self, value: bool) {
        if let Some(b) = self.bee.as_mut() {
            if value {
                b.ticks_without_nectar = 0;
            }
            b.has_nectar = value;
        }
    }

    /// `Bee.hasStung` (Bee.java:492-498).
    pub fn has_stung(&self) -> bool {
        self.bee.as_ref().is_some_and(|b| b.has_stung)
    }

    /// `Bee.getHivePos`/`setHivePos` (Bee.java:417-421) : coordonnées de la
    /// ruche mémorisée.
    pub fn hive_pos(&self) -> Option<(i32, i32, i32)> {
        self.bee.as_ref().and_then(|b| b.hive_pos)
    }

    pub fn set_hive_pos(&mut self, pos: Option<(i32, i32, i32)>) {
        if let Some(b) = self.bee.as_mut() {
            b.hive_pos = pos;
        }
    }

    /// Ruche atteinte ce tick (`BeeEnterHiveGoal.start`), consommée par l'app.
    pub fn take_entered_hive(&mut self) -> Option<(i32, i32, i32)> {
        self.bee.as_mut().and_then(|b| b.entered_hive.take())
    }

    /// Ticks de Poison infligés par une piqûre selon la difficulté
    /// (`Bee.doHurtTarget` : 10 s Normal, 18 s Hard, 0 sinon).
    pub fn bee_poison_ticks(&self, difficulty: i32) -> i32 {
        match difficulty {
            2 => BEE_POISON_SECONDS_NORMAL * 20,
            3 => BEE_POISON_SECONDS_HARD * 20,
            _ => 0,
        }
    }

    /// Une piqûre d'abeille a eu lieu ce tick (`Bee.doHurtTarget`), à
    /// convertir en effet Poison par l'app.
    pub fn take_bee_sting(&mut self) -> bool {
        match self.bee.as_mut() {
            Some(b) => std::mem::take(&mut b.stung_this_tick),
            None => false,
        }
    }

    /// `Bat.customServerAiStep` (Bat.java:117-165) : repos (conducteur de
    /// redstone au-dessus, joueur à ≤ 4 blocs, réveil sinon), choix de
    /// `targetPosition` aléatoire (`±7`, `-2..+3`, re-tirage 1/30 ou à moins
    /// de 2 blocs du centre), pilotage `deltaMovement` vers
    /// `(signum(dx)×0.5, signum(dy)×0.7, signum(dz)×0.5)` par pas de 0.1,
    /// lacet aligné sur la vitesse et `zza = 0.5`, retour au repos
    /// `nextInt(100) == 0` sous un plafond conducteur.
    fn tick_bat(&mut self, world: &World, player: Option<&PlayerPhysics>) {
        let Some(mut bat) = self.bat.take() else {
            return;
        };
        let bx = self.position.x.floor() as i32;
        let by = self.position.y.floor() as i32;
        let bz = self.position.z.floor() as i32;
        let above_state = world.get_state_world(bx, by + 1, bz);
        let above_conductor =
            crate::world::block_entity::ender_chest::is_redstone_conductor(above_state);
        if bat.resting {
            if above_conductor {
                // `random.nextInt(200) == 0`.
                if rand_int(&mut self.rng, 200) == 0 {
                    self.head_yaw = rand_int(&mut self.rng, 360) as f32;
                }
                // `BAT_RESTING_TARGETING` : `forNonCombat().range(4.0)`.
                let near_player = player
                    .map(|p| self.distance_sq_to_player(p) <= 4.0 * 4.0)
                    .unwrap_or(false);
                if near_player {
                    bat.resting = false;
                    self.pending_sounds.push("entity.bat.takeoff");
                }
            } else {
                bat.resting = false;
                self.pending_sounds.push("entity.bat.takeoff");
            }
        } else {
            // Rejet d'une cible occupée ou sous la hauteur minimale.
            if let Some(t) = bat.target_position {
                let tx = t.x.floor() as i32;
                let ty = t.y.floor() as i32;
                let tz = t.z.floor() as i32;
                if world.get_block_world(tx, ty, tz) != BLOCK_AIR
                    || ty <= world.dimension.min_y()
                {
                    bat.target_position = None;
                }
            }
            let need_new = if bat.target_position.is_none() {
                true
            } else if rand_int(&mut self.rng, 30) == 0 {
                true
            } else {
                let t = bat.target_position.unwrap();
                let center = Vector3::new(
                    t.x.floor() + 0.5,
                    t.y.floor() + 0.5,
                    t.z.floor() + 0.5,
                );
                (self.position - center).magnitude2() < 4.0
            };
            if need_new {
                // `BlockPos.containing(x + nextInt(7) - nextInt(7),
                // y + nextInt(6) - 2, z + nextInt(7) - nextInt(7))` : cinq
                // tirages dans cet ordre (x1, x2, y, z1, z2).
                let dx = rand_int(&mut self.rng, 7) as i32 - rand_int(&mut self.rng, 7) as i32;
                let dy = rand_int(&mut self.rng, 6) as i32 - 2;
                let dz = rand_int(&mut self.rng, 7) as i32 - rand_int(&mut self.rng, 7) as i32;
                let tx = (self.position.x + dx as f32).floor() as i32;
                let ty = (self.position.y + dy as f32).floor() as i32;
                let tz = (self.position.z + dz as f32).floor() as i32;
                bat.target_position = Some(Vector3::new(tx as f32, ty as f32, tz as f32));
            }
            if let Some(t) = bat.target_position {
                let d2 = t.x.floor() + 0.5 - self.position.x;
                let d0 = t.y.floor() + 0.1 - self.position.y;
                let d1 = t.z.floor() + 0.5 - self.position.z;
                let v = self.velocity;
                let nv = Vector3::new(
                    v.x + (d2.signum() * 0.5 - v.x) * 0.1,
                    v.y + (d0.signum() * 0.7 - v.y) * 0.1,
                    v.z + (d1.signum() * 0.5 - v.z) * 0.1,
                );
                self.velocity = nv;
                // `Bat.setYRot(getYRot() + wrapDegrees(f - getYRot()))` :
                // rotation instantanée vers la vitesse (`f` en convention
                // Vanilla = atan2(z, x) − 90° ; en convention moteur
                // `yaw_between` = atan2(z, x)).
                let target_yaw = nv.z.atan2(nv.x).to_degrees();
                self.yaw = (self.yaw + wrap_degrees_180(target_yaw - self.yaw)).rem_euclid(360.0);
                self.flying_control.zza = 0.5;
                if rand_int(&mut self.rng, 100) == 0 && above_conductor {
                    bat.resting = true;
                }
            }
        }
        self.bat = Some(bat);
    }

    /// Physique de la chauve-souris : `LivingEntity.travel` (gravité 0.08,
    /// freinage `× 0.98` vertical, friction horizontale 0.91 / 0.546 au sol,
    /// entrée `zza = 0.5` posée par `customServerAiStep` accélérée de 0.02 en
    /// l'air), puis `Bat.tick` (Bat.java:114-128) : au repos vitesse nulle et
    /// accrochage `y = floor(y) + 1 − hauteur` ; en vol `vy × 0.6`.
    fn apply_bat_physics(&mut self, world: &World, in_water: bool) {
        if in_water {
            if self.ai.goal_is_active(Goal::Float) {
                self.velocity.y += WATER_UP_PUSH;
            }
            let input = Vector3::new(0.0, 0.0, self.flying_control.zza * 0.98);
            self.move_relative_input(0.02, input);
            let moved = self.move_and_collide(world);
            self.velocity.x *= 0.8;
            self.velocity.z *= 0.8;
            self.velocity.y = (self.velocity.y - WATER_GRAVITY) * 0.8;
            self.update_walk_animation(moved);
        } else {
            let on_ground = self.on_ground;
            let input = Vector3::new(0.0, 0.0, self.flying_control.zza * 0.98);
            self.flying_control.zza = 0.0;
            let input_scale = if on_ground { 0.0 } else { 0.02 };
            self.move_relative_input(input_scale, input);
            let moved = self.move_and_collide(world);
            let mut vy = self.velocity.y;
            if !self.no_gravity {
                vy -= LIVING_GRAVITY;
            }
            self.velocity.x *= 0.91;
            self.velocity.z *= 0.91;
            self.velocity.y = vy * 0.98;
            self.update_walk_animation(moved);
        }
        // `Bat.tick` : accrochage au repos / amortissement vertical en vol.
        if self.is_resting() {
            self.velocity = Vector3::new(0.0, 0.0, 0.0);
            self.position.y = self.position.y.floor() + 1.0 - self.height();
        } else {
            self.velocity.y *= 0.6;
        }
    }

    /// `WitherBoss.aiStep` (WitherBoss.java:141-165) avant `super.aiStep()` :
    /// amortit `vy × 0.6`, monte vers la cible (`d0 = max(0, d0) + 0.3 −
    /// d0 × 0.6` si sous la cible ou non boosté à moins de 5 blocs au-dessus),
    /// se rapproche horizontalement à 0.3 au-delà de 3 blocs, et aligne le
    /// lacet sur la vitesse si `horizontalDistanceSqr > 0.05`.
    /// La cible est le joueur du contexte (proxy de `getAlternativeTarget(0)`,
    /// les entités n'étant pas résolues par id ici — écart documenté).
    fn tick_wither_ai_step(&mut self, player: Option<&PlayerPhysics>) {
        let mut v = self.velocity;
        v.y *= 0.6;
        if let Some(p) = player {
            let powered = self.health <= self.max_health() / 2.0;
            let ty = p.position.y;
            let mut d0 = v.y;
            if self.position.y < ty || (!powered && self.position.y < ty + 5.0) {
                d0 = d0.max(0.0);
                d0 += 0.3 - d0 * 0.6;
            }
            v.y = d0;
            let dx = p.position.x - self.position.x;
            let dz = p.position.z - self.position.z;
            if dx * dx + dz * dz > 9.0 {
                let len = (dx * dx + dz * dz).sqrt();
                let nx = dx / len;
                let nz = dz / len;
                v.x += nx * 0.3 - v.x * 0.6;
                v.z += nz * 0.3 - v.z * 0.6;
            }
        }
        self.velocity = v;
        if v.x * v.x + v.z * v.z > 0.05 {
            self.yaw = v.z.atan2(v.x).to_degrees().rem_euclid(360.0);
        }
    }

    /// Vol du Vex (`noPhysics`) : la vitesse voulue est appliquée **sans**
    /// collision de bloc ni gravité ; `Vex.move` ne fait que traverser le
    /// monde (`Vex.java:72-75`). L'animation de marche suit le déplacement.
    fn apply_vex_flight(&mut self) {
        let moved = self.ai.desired;
        self.position += moved;
        self.velocity = moved;
        self.update_walk_animation(moved);
    }

    /// Tick du Phantom (`Phantom.java`) : ciblage (`PhantomAttackPlayerTargetGoal`,
    /// l. 213-243), stratégie CIRCLE → SWOOP (`PhantomAttackStrategyGoal`,
    /// l. 245-283), vol en cercle (`PhantomCircleAroundAnchorGoal`, l. 296-355),
    /// attaque en piqué (`PhantomSweepAttackGoal`, l. 424-490) et combustion au
    /// soleil (`Phantom.aiStep`, l. 130-136).
    fn tick_phantom(&mut self, world: &World, player: Option<&PlayerPhysics>) -> Option<f32> {
        let Some(mut st) = self.phantom.take() else {
            return None;
        };
        let mut damage = None;

        // `Phantom.tick` (l. 111-128) : battement d'ailes toutes les
        // `TICKS_PER_FLAP` = 25 ticks, volume 0.95.
        if self.age_ticks.rem_euclid(PHANTOM_TICKS_PER_FLAP) == 0 {
            st.pending_sounds.push(("entity.phantom.flap", 0.95));
        }
        // `Entity.baseTick` : le feu inflige 1 dégât tous les 20 ticks
        // (`setSecondsOnFire(8)` = 160 ticks, Phantom.java:131-133).
        if st.fire_ticks > 0 {
            if st.fire_ticks % 20 == 0 {
                self.hurt(1.0);
            }
            st.fire_ticks -= 1;
        }
        // `Mob.isSunBurnTick` (Mob.java:1404-1415) : de jour, ciel visible,
        // `f = 1` → `random.nextFloat() * 30 < (1 − 0.4) * 2`.
        if self.world_daytime
            && !self.world_raining
            && crate::entity::spawn::sky_visible_at(
                world,
                self.position.x.floor() as i32,
                self.eye_position().y.floor() as i32,
                self.position.z.floor() as i32,
            )
            && rand01(&mut self.rng) * SUN_BURN_SCALE < 0.6 * 2.0
        {
            st.fire_ticks = PHANTOM_SUN_FIRE_TICKS;
        }

        // `PhantomAttackPlayerTargetGoal` : un scan toutes les 30 ticks, portée
        // 64 (Phantom.java:214-235).
        st.scan_ticks -= 1;
        let had_target = st.has_target;
        if st.scan_ticks <= 0 {
            st.scan_ticks = PHANTOM_SCAN_INTERVAL;
            st.has_target = player
                .map(|p| self.distance_sq_to_player(p) <= PHANTOM_TARGET_RANGE * PHANTOM_TARGET_RANGE)
                .unwrap_or(false);
        }
        if st.has_target && player.is_none() {
            st.has_target = false;
        }
        if st.has_target && !had_target {
            // `PhantomAttackStrategyGoal.start` (Phantom.java:253-257).
            st.phase = PhantomPhase::Circle;
            st.next_sweep_ticks = PHANTOM_FIRST_SWEEP_TICKS;
            if let Some(p) = player {
                st.anchor = Vector3::new(
                    p.position.x.floor(),
                    p.position.y + 20.0 + rand_int(&mut self.rng, 20) as f32,
                    p.position.z.floor(),
                );
            }
        }

        if st.has_target {
            if let Some(p) = player {
                match st.phase {
                    PhantomPhase::Circle => {
                        // `PhantomAttackStrategyGoal.tick` (Phantom.java:263-274).
                        st.next_sweep_ticks -= 1;
                        if st.next_sweep_ticks <= 0 {
                            st.phase = PhantomPhase::Swoop;
                            st.anchor = Vector3::new(
                                p.position.x.floor(),
                                p.position.y + 20.0 + rand_int(&mut self.rng, 20) as f32,
                                p.position.z.floor(),
                            );
                            // `adjustedTickDelay((8 + rand(4)) * 20)` = moitié.
                            st.next_sweep_ticks =
                                (((8 + rand_int(&mut self.rng, 4)) * 20) / 2) as i32;
                            st.pending_sounds.push((
                                "entity.phantom.swoop",
                                10.0,
                            ));
                        }
                    }
                    PhantomPhase::Swoop => {
                        // `PhantomSweepAttackGoal.tick` (Phantom.java:474-489).
                        st.move_target =
                            Vector3::new(p.position.x, p.position.y + 0.5, p.position.z);
                        let a = self.aabb();
                        let b = p.aabb();
                        let intersects = a.min.x - 0.2 < b.max.x
                            && a.max.x + 0.2 > b.min.x
                            && a.min.y - 0.2 < b.max.y
                            && a.max.y + 0.2 > b.min.y
                            && a.min.z - 0.2 < b.max.z
                            && a.max.z + 0.2 > b.min.z;
                        if intersects {
                            damage = Some(st.attack_damage());
                            st.phase = PhantomPhase::Circle;
                            // `levelEvent(1039)` = `entity.phantom.bite`
                            // (Phantom.java:481-483).
                            st.pending_sounds.push(("entity.phantom.bite", 1.0));
                        } else if self.hurt_time > 0 || self.horizontal_collision {
                            // `PhantomSweepAttackGoal.tick` (l. 485-487) :
                            // `horizontalCollision || hurtTime > 0` → CIRCLE.
                            st.phase = PhantomPhase::Circle;
                        }
                    }
                }
            }
        }

        // `PhantomCircleAroundAnchorGoal.canUse` : sans cible **ou** en phase
        // CIRCLE (Phantom.java:302-304). Le but de piqué suspend le cercle.
        if !st.has_target || st.phase == PhantomPhase::Circle {
            // `PhantomCircleAroundAnchorGoal.tick` (Phantom.java:313-345).
            if rand_int(&mut self.rng, 175) == 0 {
                st.circle_height =
                    PHANTOM_CIRCLE_HEIGHT_MIN + rand01(&mut self.rng) * PHANTOM_CIRCLE_HEIGHT_SPAN;
            }
            if rand_int(&mut self.rng, 125) == 0 {
                st.circle_distance += 1.0;
                if st.circle_distance > 15.0 {
                    st.circle_distance = PHANTOM_CIRCLE_DISTANCE_MIN;
                    st.clockwise = -st.clockwise;
                }
            }
            if rand_int(&mut self.rng, 225) == 0 {
                st.circle_angle = rand01(&mut self.rng) * 2.0 * std::f32::consts::PI;
                st.select_next_point();
            }
            let d = st.move_target - self.position;
            if d.magnitude2() < PHANTOM_TOUCHING_SQ {
                st.select_next_point();
            }
            let below = world.get_block_world(
                self.position.x.floor() as i32,
                self.position.y.floor() as i32 - 1,
                self.position.z.floor() as i32,
            );
            if st.move_target.y < self.position.y && below != BLOCK_AIR {
                st.circle_height = st.circle_height.max(1.0);
                st.select_next_point();
            }
            let above = world.get_block_world(
                self.position.x.floor() as i32,
                self.position.y.floor() as i32 + self.height().ceil() as i32,
                self.position.z.floor() as i32,
            );
            if st.move_target.y > self.position.y && above != BLOCK_AIR {
                st.circle_height = st.circle_height.min(-1.0);
                st.select_next_point();
            }
        }

        // `PhantomMoveControl.tick` (Phantom.java:373-409).
        self.phantom_move_control_tick(&mut st);
        self.ai.desired = self.velocity;

        self.phantom = Some(st);
        damage
    }

    /// `PhantomMoveControl.tick` (Phantom.java:373-409) :
    ///   - collision horizontale au tick précédent → lacet + 180°,
    ///     `speed = 0.1` ;
    ///   - direction aplatie de `|dy × 0.7| / d3`, lacet approché à 4°/tick
    ///     vers `atan2(dz, dx)` (convention moteur) ;
    ///   - `speed` : aligné (< 3°) → approche de 1.8 par
    ///     `0.005 × (1.8 / speed)` ; sinon approche de 0.2 par 0.025 ;
    ///   - vitesse voulue `(speed·cos(yaw)·|dx/d5|, speed·sin(pitch)·|dy/d5|,
    ///     speed·sin(yaw)·|dz/d5|)` puis
    ///     `deltaMovement += (voulu − deltaMovement) × 0.2` (accélération et
    ///     amortissement) ; le `FlyingMob.travel` du tick applique ensuite la
    ///     friction 0.91 et le déplacement.
    fn phantom_move_control_tick(&mut self, st: &mut PhantomState) {
        if self.horizontal_collision {
            self.yaw = (self.yaw + 180.0).rem_euclid(360.0);
            st.speed = 0.1;
        }
        let d0_raw = st.move_target.x - self.position.x;
        let d1 = st.move_target.y - self.position.y;
        let d2_raw = st.move_target.z - self.position.z;
        let d3_raw = (d0_raw * d0_raw + d2_raw * d2_raw).sqrt();
        if d3_raw.abs() <= 1.0e-5 {
            return;
        }
        let d4 = 1.0 - (d1 * 0.7).abs() / d3_raw;
        let d0 = d0_raw * d4;
        let d2 = d2_raw * d4;
        let d3 = (d0 * d0 + d2 * d2).sqrt();
        let d5 = (d0 * d0 + d2 * d2 + d1 * d1).sqrt();
        let old_yaw = self.yaw;
        let target_yaw = d2.atan2(d0).to_degrees().rem_euclid(360.0);
        self.yaw = approach_angle(self.yaw, target_yaw, 4.0);
        let diff = wrap_degrees_180(self.yaw - old_yaw).abs();
        if diff < 3.0 {
            st.speed = approach_linear(st.speed, 1.8, 0.005 * (1.8 / st.speed.max(1.0e-4)));
        } else {
            st.speed = approach_linear(st.speed, 0.2, 0.025);
        }
        let f4 = d1.atan2(d3).to_degrees();
        self.head_pitch = f4;
        let yaw_rad = self.yaw.to_radians();
        let vx = st.speed * yaw_rad.cos() * (d0 / d5.max(1.0e-6)).abs();
        let vz = st.speed * yaw_rad.sin() * (d2 / d5.max(1.0e-6)).abs();
        let vy = st.speed * f4.to_radians().sin() * (d1 / d5.max(1.0e-6)).abs();
        let wanted = Vector3::new(vx, vy, vz);
        self.velocity = self.velocity + (wanted - self.velocity) * 0.2;
    }

    /// Tick de l'abeille (`Bee.java`) : ruche (`BeeLocateHiveGoal` /
    /// `BeeGoToHiveGoal` / `BeeEnterHiveGoal`), pollinisation
    /// (`BeePollinateGoal`), croissance des cultures (`BeeGrowCropGoal`),
    /// errance (`BeeWanderGoal`), piqûre et mort (`Bee.doHurtTarget` /
    /// `Bee.customServerAiStep`).
    fn tick_bee(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
    ) -> Option<f32> {
        let Some(mut bee) = self.bee.take() else {
            return None;
        };
        let mut damage = None;

        // `Bee.aiStep` (Bee.java:445-467) : décréments des cooldowns.
        if bee.stay_out_of_hive > 0 {
            bee.stay_out_of_hive -= 1;
        }
        if bee.cooldown_hive > 0 {
            bee.cooldown_hive -= 1;
        }
        if bee.cooldown_flower > 0 {
            bee.cooldown_flower -= 1;
        }
        // `Bee.customServerAiStep` (Bee.java:340-367) : noyade et piqûre.
        let in_water = self.in_water(world);
        if in_water {
            bee.under_water_ticks += 1;
        } else {
            bee.under_water_ticks = 0;
        }
        if bee.under_water_ticks > 20 {
            self.hurt(1.0);
        }
        if bee.has_stung {
            bee.time_since_sting += 1;
            let bound = (BEE_STING_DEATH_COUNTDOWN - bee.time_since_sting).clamp(1, BEE_STING_DEATH_COUNTDOWN);
            if bee.time_since_sting % 5 == 0 && rand_int(&mut self.rng, bound as u32) == 0 {
                let hp = self.health;
                self.hurt(hp);
            }
        }
        if !bee.has_nectar {
            bee.ticks_without_nectar += 1;
        }
        // `Bee.updateRollAmount` (Bee.java:330-338) : roulade en colère.
        bee.roll_old = bee.roll;
        let angry_roll = self.ai.anger_ticks > 0
            && !bee.has_stung
            && player
                .map(|p| self.distance_sq_to_player(p) < BEE_MIN_ATTACK_DIST_SQ)
                .unwrap_or(false);
        if angry_roll {
            bee.roll = (bee.roll + 0.2).min(1.0);
        } else {
            bee.roll = (bee.roll - 0.24).max(0.0);
        }

        let bee_pos = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );

        // `Bee.updatePersistentAnger` / cible : une abeille en colère pique le
        // joueur à moins de 4 blocs (`BeeAttackGoal`, Bee.java:641-653).
        if self.ai.anger_ticks > 0 && !bee.has_stung {
            if let Some(p) = player {
                if self.distance_sq_to_player(p) < BEE_MIN_ATTACK_DIST_SQ {
                    // `Bee.doHurtTarget` (Bee.java:219-242) : dégâts 2, Poison
                    // 10 s (Normal) / 18 s (Hard), piqûre consommée.
                    damage = Some(2.0);
                    bee.has_stung = true;
                    bee.stung_this_tick = true;
                    bee.pending_sounds.push(("entity.bee.sting", 1.0));
                    // Le venin est porté par l'app (PlayerHealth) : la durée
                    // exacte est exposée via `bee_poison_ticks`.
                    let _ = difficulty;
                    self.ai.anger_ticks = 0;
                }
            }
        }

        // `Bee.tick` : particules/point de nectar gérées par le rendu (pas de
        // particules d'entité dans le moteur de mobs).
        let _ = bee_pos;

        // `Bee.isHiveValid` : toutes les 20 ticks, la ruche mémorisée doit
        // exister dans le monde (`Bee.java:462-478`). Une ruche détruite
        // déclenche `BeehiveBlock.angerNearbyBees` (l. 88-101) : les abeilles
        // proches ciblent le joueur.
        if self.age_ticks % 20 == 0 {
            if let Some(pos) = bee.hive_pos {
                let block = world.get_block_world(pos.0, pos.1, pos.2);
                let name = crate::minecraft_data::block_name(block);
                let valid = (name == "beehive" || name == "bee_nest" || name == "minecraft:beehive" || name == "minecraft:bee_nest")
                    && bee_pos_distance(self.position, pos) <= BEE_TOO_FAR_DISTANCE;
                if !valid {
                    bee.hive_pos = None;
                    if let Some(p) = player {
                        let d = Vector3::new(
                            self.position.x - (pos.0 as f32 + 0.5),
                            self.position.y - (pos.1 as f32 + 0.5),
                            self.position.z - (pos.2 as f32 + 0.5),
                        );
                        if d.x.abs() <= BEEHIVE_ANGER_RADIUS_XZ
                            && d.y.abs() <= BEEHIVE_ANGER_RADIUS_Y
                            && d.z.abs() <= BEEHIVE_ANGER_RADIUS_XZ
                        {
                            self.ai.anger_ticks = ANGER_MIN_TICKS
                                + rand_int(&mut self.rng, ANGER_SPAN_TICKS) as i32;
                            let _ = p;
                        }
                    }
                }
            }
        }

        // `Bee.wantsToEnterHive` (Bee.java:313-320) : repos, pluie, nuit, nectar.
        let wants_home = bee.stay_out_of_hive <= 0
            && !bee.pollinating
            && !bee.has_stung
            && self.ai.anger_ticks == 0
            && (bee.tired_of_nectar() || !self.world_daytime || self.world_raining || bee.has_nectar);

        // Localisation d'une ruche (`BeeLocateHiveGoal`, Bee.java:943-978) :
        // POI `Beehive`/`BeeNest` à ≤ 20 blocs, avec de la place.
        if bee.cooldown_hive == 0 && bee.hive_pos.is_none() && wants_home {
            bee.cooldown_hive = BEE_HIVE_COOLDOWN;
            let from = crate::world::gen::feature::Pos::new(bee_pos.0, bee_pos.1, bee_pos.2);
            let mut best: Option<((i32, i32, i32), i64)> = None;
            for record in world.pois.iter() {
                if !matches!(
                    record.kind,
                    crate::world::poi::PoiType::Beehive | crate::world::poi::PoiType::BeeNest
                ) {
                    continue;
                }
                let d2 = record.distance_sq(from);
                if (d2 as f64).sqrt() > BEE_HIVE_SEARCH_DISTANCE {
                    continue;
                }
                if crate::world::block_entity::beehive::is_full(record.pos) {
                    continue;
                }
                if best.map_or(true, |(_, bd)| d2 < bd) {
                    best = Some(((record.pos.x, record.pos.y, record.pos.z), d2));
                }
            }
            bee.hive_pos = best.map(|(p, _)| p);
        }

        // `BeeEnterHiveGoal` (Bee.java:680-708) : ruche à ≤ 2 blocs et non
        // pleine → l'abeille entre (retirée par l'app, stockée dans la ruche).
        if let Some(hive) = bee.hive_pos {
            let dist = bee_pos_distance(self.position, hive);
            if wants_home && dist <= BEE_HIVE_CLOSE_DISTANCE {
                if !crate::world::block_entity::beehive::is_full(
                    crate::world::gen::feature::Pos::new(hive.0, hive.1, hive.2),
                ) {
                    bee.entered_hive = Some(hive);
                    bee.pending_sounds.push(("block.beehive.enter", 1.0));
                } else {
                    bee.hive_pos = None;
                }
            }
        }

        // `Bee.GotoHive` / `GoToKnownFlower` / `BeePollinateGoal` : choix de la
        // cible de vol. `FlyingMoveControl` (20, true) consomme cette cible au
        // tick de physique : `speedModifier` suit les constructeurs/buts
        // Vanilla (attaque 1.4, navigation 1.0, pollinisation 0.35).
        let mut flight_wanted: Option<(Vector3<f32>, f32)> = None;
        if bee.entered_hive.is_none() {
            if self.ai.anger_ticks > 0 && !bee.has_stung {
                // `BeeAttackGoal` (Bee.java:641-653) : poursuite à vitesse
                // ×1.4 tant que la colère dure et que l'aiguillon est intact.
                if let Some(p) = player {
                    let target = Vector3::new(p.position.x, p.position.y, p.position.z);
                    flight_wanted = Some((target, 1.4));
                }
            } else if wants_home {
                if let Some(hive) = bee.hive_pos {
                    let target = Vector3::new(
                        hive.0 as f32 + 0.5,
                        hive.1 as f32 + 0.5,
                        hive.2 as f32 + 0.5,
                    );
                    flight_wanted = Some((target, 1.0));
                }
            } else if bee.has_nectar && bee.crops_grown < BEE_MAX_CROPS_GROWN {
                // `BeeGrowCropGoal` (Bee.java:870-924) : 1 chance sur
                // `reducedTickDelay(30)` = 15 par tick ; fait pousser les
                // cultures sous l'abeille. Le registre moteur n'expose pas les
                // âges de cultures : seule la consommation du compteur est
                // portée (écart documenté).
                if rand_int(&mut self.rng, (BEE_GROW_CHANCE / 2) as u32) == 0 {
                    bee.crops_grown += 1;
                }
                if let Some(t) = bee_wander_target_update(
                    self.position,
                    self.yaw,
                    bee.hive_pos,
                    &mut bee,
                    world,
                    &mut self.rng,
                ) {
                    flight_wanted = Some((t, 1.0));
                }
            } else if bee.pollinating {
                // `BeePollinateGoal.canBeeContinueToUse` (Bee.java:1050-1065) :
                // au-delà de 400 ticks réussis, 20 % de chance par tick de
                // s'arrêter ; `stop` pose alors le nectar (l. 1087-1095).
                if bee.successful_pollinating_ticks > BEE_POLLINATE_MIN_TICKS
                    && rand01(&mut self.rng) < 0.2
                {
                    bee.has_nectar = true;
                    bee.pollinating = false;
                    bee.cooldown_flower = BEE_FLOWER_COOLDOWN;
                } else {
                    // `BeePollinateGoal.tick` (Bee.java:1101-1145) :
                    // `setWantedPosition(hoverPos, 0.35F)`.
                    bee.pollinating_ticks += 1;
                if bee.pollinating_ticks > BEE_POLLINATE_MAX_TICKS {
                    bee.saved_flower_pos = None;
                    bee.pollinating = false;
                } else if let Some(flower) = bee.saved_flower_pos {
                    let hover = Vector3::new(
                        flower.0 as f32 + 0.5,
                        flower.1 as f32 + 0.5 + 0.6,
                        flower.2 as f32 + 0.5,
                    );
                    let d = hover - self.position;
                    if d.magnitude() > 1.0 {
                        bee.hover_pos = Some(hover);
                        flight_wanted = Some((hover, 0.35));
                    } else {
                        if bee.hover_pos.is_none() {
                            bee.hover_pos = Some(hover);
                        }
                        let arrived = bee
                            .hover_pos
                            .map(|h| (self.position - h).magnitude() <= 0.1)
                            .unwrap_or(false);
                        if arrived && rand_int(&mut self.rng, 25) == 0 {
                            let off = (rand01(&mut self.rng) * 2.0 - 1.0) * 0.33333334;
                            bee.hover_pos = Some(Vector3::new(hover.x + off, hover.y, hover.z + off));
                        }
                        flight_wanted =
                            Some((bee.hover_pos.unwrap_or(hover), 0.35));
                        bee.successful_pollinating_ticks += 1;
                        if rand01(&mut self.rng) < 0.05
                            && bee.successful_pollinating_ticks
                                > bee.last_pollinate_sound_tick + BEE_POLLINATE_SOUND_INTERVAL
                        {
                            bee.last_pollinate_sound_tick = bee.successful_pollinating_ticks;
                            bee.pending_sounds.push(("entity.bee.pollinate", 1.0));
                        }
                    }
                } else {
                    bee.pollinating = false;
                }
                }
            } else if bee.ticks_without_nectar > BEE_TICKS_BEFORE_KNOWN_FLOWER {
                // `BeeGoToKnownFlowerGoal` (Bee.java:823-868) : rejoint la
                // fleur mémorisée, sinon en cherche une.
                let target = bee.saved_flower_pos.map(|f| {
                    Vector3::new(f.0 as f32 + 0.5, f.1 as f32 + 0.5, f.2 as f32 + 0.5)
                });
                match target {
                    Some(t) if (self.position - t).magnitude() > 2.0 => {
                        flight_wanted = Some((t, 1.0));
                    }
                    _ => {
                        bee.saved_flower_pos =
                            find_nearby_flower(world, self.position, &mut self.rng);
                        if let Some(f) = bee.saved_flower_pos {
                            let t = Vector3::new(f.0 as f32 + 0.5, f.1 as f32 + 0.5, f.2 as f32 + 0.5);
                            flight_wanted = Some((t, 1.0));
                        } else if let Some(t) = bee_wander_target_update(
                            self.position,
                            self.yaw,
                            bee.hive_pos,
                            &mut bee,
                            world,
                            &mut self.rng,
                        ) {
                            flight_wanted = Some((t, 1.0));
                        }
                    }
                }
            } else {
                // `BeePollinateGoal.canUse` (Bee.java:1030-1048) : sans nectar,
                // sans pluie, cooldown écoulé → fleur à ≤ 5 blocs.
                if !bee.has_nectar && bee.cooldown_flower == 0 && !bee.pollinating {
                    if let Some(flower) = find_nearby_flower(world, self.position, &mut self.rng) {
                        bee.saved_flower_pos = Some(flower);
                        bee.pollinating = true;
                        bee.pollinating_ticks = 0;
                        bee.successful_pollinating_ticks = 0;
                        bee.last_pollinate_sound_tick = 0;
                        bee.ticks_without_nectar = 0;
                    } else {
                        bee.cooldown_flower = 20 + rand_int(&mut self.rng, 40) as i32;
                    }
                } else if bee.pollinating
                    && bee.successful_pollinating_ticks >= BEE_POLLINATE_MIN_TICKS
                {
                    // `BeePollinateGoal.stop` : `hasPollinatedLongEnough` →
                    // `setHasNectar(true)` (Bee.java:1087-1095).
                    bee.has_nectar = true;
                    bee.pollinating = false;
                    bee.cooldown_flower = BEE_FLOWER_COOLDOWN;
                } else if bee.pollinating {
                    // Poursuit la pollinisation (gérée ci-dessus au tick
                    // suivant au plus tard) : reste sur place.
                } else if let Some(t) = bee_wander_target_update(
                    self.position,
                    self.yaw,
                    bee.hive_pos,
                    &mut bee,
                    world,
                    &mut self.rng,
                ) {
                    flight_wanted = Some((t, 1.0));
                }
            }
        }

        // `MoveControl.setWantedPosition` : une destination active passe le
        // `FlyingMoveControl` en MOVE_TO (`setNoGravity(true)` au tick suivant).
        if let Some((target, speed_modifier)) = flight_wanted {
            self.flying_control
                .set_wanted_position(target.x, target.y, target.z, speed_modifier);
        }

        self.bee = Some(bee);
        damage
    }

    /// `Warden.finalizeSpawn` avec `MobSpawnType.TRIGGERED` (hurleur sculk) :
    /// pose `EMERGING`, `IS_EMERGING` 134 ticks, agitation + émergence jouées.
    /// Les autres apparitions (`/summon`, œuf) restent debout.
    pub fn begin_warden_emerging(&mut self) {
        if let Some(w) = self.warden.as_mut() {
            w.pose = WardenPose::Emerging;
            w.pose_ticks = 0;
            w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
            w.push_sound("entity.warden.agitated", 5.0);
            w.push_sound("entity.warden.emerge", 5.0);
        }
    }

    /// État Warden (lecture).
    pub fn warden_state(&self) -> Option<&WardenState> {
        self.warden.as_ref()
    }

    /// État Warden (écriture, tests/outils).
    pub fn warden_state_mut(&mut self) -> Option<&mut WardenState> {
        self.warden.as_mut()
    }

    /// Sons `entity.warden.*` accumulés ce tick, à jouer par l'app.
    pub fn take_warden_sounds(&mut self) -> Vec<WardenSound> {
        match self.warden.as_mut() {
            Some(w) => std::mem::take(&mut w.pending_sounds),
            None => Vec::new(),
        }
    }

    /// `Warden.applyDarknessAround` demandé ce tick (`(tickCount + getId()) %
    /// 120 == 0`, joueur à moins de 20 blocs) : l'app ajoute l'effet Darkness
    /// au joueur. Vanilla utilise l'identifiant d'entité pour désynchroniser
    /// les Wardens ; le moteur n'en porte pas, `getId()` vaut donc 0 (écart
    /// documenté, sans effet à un seul Warden).
    pub fn take_pending_warden_darkness(&mut self) -> bool {
        match self.warden.as_mut() {
            Some(w) => std::mem::take(&mut w.pending_darkness),
            None => false,
        }
    }

    /// Le Warden a fini de creuser (`remove(DISCARDED)`), à retirer par l'app.
    pub fn is_discarded(&self) -> bool {
        self.discarded
    }

    /// Distance horizontale / verticale au joueur (patron de `SonicBoom` et
    /// `Sniffing` : `closerThan(target, xz, y)`).
    fn warden_distances(&self, p: &PlayerPhysics) -> (f32, f32) {
        let dx = p.position.x - self.position.x;
        let dz = p.position.z - self.position.z;
        ((dx * dx + dz * dz).sqrt(), (p.position.y - self.position.y).abs())
    }

    /// Tick du `Brain` Warden (`WardenAi`). Priorité des activités :
    /// EMERGE → DIG → ROAR → FIGHT → INVESTIGATE → SNIFF → IDLE.
    fn tick_warden(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
    ) -> Option<f32> {
        let Some(mut w) = self.warden.take() else {
            return None;
        };

        // ── Timers (`MemoryModuleType.*_COOLDOWN`) ─────────────────────────
        for timer in [
            &mut w.dig_cooldown,
            &mut w.sniff_cooldown,
            &mut w.vibration_cooldown,
            &mut w.touch_cooldown,
            &mut w.recent_projectile,
            &mut w.roar_sound_delay,
            &mut w.roar_sound_cooldown,
            &mut w.sonic_cooldown,
            &mut w.sonic_sound_delay,
            &mut w.sonic_sound_cooldown,
            &mut w.attack_animation,
            &mut w.tendril_animation,
            &mut w.heart_animation,
        ] {
            if *timer > 0 {
                *timer -= 1;
            }
        }
        if w.disturbance_ticks > 0 {
            w.disturbance_ticks -= 1;
            if w.disturbance_ticks == 0 {
                w.disturbance = None;
            }
        }
        // `Warden.customServerAiStep` : `if ((tickCount + getId()) % 120 == 0)
        // applyDarknessAround(serverLevel, position(), this, 20)`. Le moteur
        // n'a pas d'identifiant d'entité (`getId()` = 0) ; l'effet lui-même
        // est appliqué par l'app, seule détentrice des effets du joueur.
        if self.age_ticks % crate::entity::effect::WARDEN_DARKNESS_INTERVAL == 0 {
            if let Some(p) = player {
                let dx = p.position.x - self.position.x;
                let dy = p.position.y - self.position.y;
                let dz = p.position.z - self.position.z;
                if dx * dx + dy * dy + dz * dz
                    < crate::entity::effect::WARDEN_DARKNESS_RADIUS
                        * crate::entity::effect::WARDEN_DARKNESS_RADIUS
                {
                    w.pending_darkness = true;
                }
            }
        }
        // `AngerManagement.tick` toutes les 20 ticks (`tickCount % 20`).
        w.anger_tick += 1;
        if w.anger_tick >= 20 {
            w.anger_tick = 0;
            if player.is_none() {
                // `canTargetEntity` faux : le suspect est retiré.
                w.anger = 0;
            } else if w.anger > 1 {
                w.anger -= 1;
            } else {
                w.anger = 0;
            }
        }

        // `Warden.tick` client : battement audible, délai dépendant de la
        // colère (`getHeartBeatDelay`).
        let delay = w.heartbeat_delay().max(1);
        if self.age_ticks % delay == 0 {
            w.heart_animation = 10;
            w.push_sound("entity.warden.heartbeat", 5.0);
        }

        // ── VibrationSystem.User (rayon 16, œil) ───────────────────────────
        // Le curseur avance même quand le Warden ne peut pas écouter
        // (émergence/creusage/cooldown) : les vibrations de cette fenêtre sont
        // perdues comme dans `canReceiveVibration` (faux).
        let start_seq = w.last_vibration_seq;
        let next_seq = world.next_vibration_seq;
        w.last_vibration_seq = next_seq;
        if !w.pose.is_digging_or_emerging() && w.vibration_cooldown == 0 {
            let eye = self.eye_position();
            let events: Vec<(u64, crate::world::game_event::GameEvent, [f64; 3])> = world
                .vibration_log
                .iter()
                .filter(|(seq, _, _)| *seq >= start_seq)
                .cloned()
                .collect();
            for (_, event, pos) in events {
                let dx = pos[0] as f32 - eye.x;
                let dy = pos[1] as f32 - eye.y;
                let dz = pos[2] as f32 - eye.z;
                if dx * dx + dy * dy + dz * dz > 16.0 * 16.0 {
                    continue;
                }
                // `onReceiveVibration` : tendrils + son, puis colère/disturbance.
                w.vibration_cooldown = WARDEN_VIBRATION_COOLDOWN;
                w.tendril_animation = 10;
                w.push_sound("entity.warden.tendril_clicks", 5.0);
                let source_is_player = player
                    .map(|p| {
                        let px = pos[0] as f32 - p.position.x;
                        let py = pos[1] as f32 - p.position.y;
                        let pz = pos[2] as f32 - p.position.z;
                        px * px + py * py + pz * pz <= 2.25
                    })
                    .unwrap_or(false);
                if source_is_player {
                    w.increase_anger(WARDEN_DEFAULT_ANGER, true);
                    w.recent_projectile = 0;
                } else if w.recent_projectile > 0 {
                    w.increase_anger(WARDEN_DEFAULT_ANGER, true);
                } else {
                    w.increase_anger(WARDEN_PROJECTILE_ANGER, true);
                }
                if !w.anger_level().is_angry() && !w.attack_target {
                    // `WardenAi.setDisturbanceLocation` : mémorise pendant 100.
                    w.disturbance = Some([
                        pos[0].floor() as i32,
                        pos[1].floor() as i32,
                        pos[2].floor() as i32,
                    ]);
                    w.disturbance_ticks = 100;
                    w.sniff_cooldown = 100;
                    self.ai.walk_target = None;
                }
                let _ = event;
                break;
            }
        }
        // `Warden.doPush` : un joueur qui bouscule le Warden déclenche
        // `TOUCH_COOLDOWN` (20), `increaseAngerAt(35)` puis
        // `setDisturbanceLocation(player.blockPosition())`.
        if w.touch_cooldown == 0 && !w.pose.is_digging_or_emerging() {
            if let Some(p) = player {
                let a = self.aabb();
                let b = p.aabb();
                let intersects = a.min.x < b.max.x
                    && a.max.x > b.min.x
                    && a.min.y < b.max.y
                    && a.max.y > b.min.y
                    && a.min.z < b.max.z
                    && a.max.z > b.min.z;
                if intersects {
                    w.touch_cooldown = 20;
                    w.increase_anger(WARDEN_DEFAULT_ANGER, true);
                    if !w.anger_level().is_angry() && !w.attack_target {
                        w.disturbance = Some([
                            p.position.x.floor() as i32,
                            p.position.y.floor() as i32,
                            p.position.z.floor() as i32,
                        ]);
                        w.disturbance_ticks = 100;
                        w.sniff_cooldown = 100;
                        w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
                        self.ai.walk_target = None;
                    }
                }
            }
        }

        let mut damage: Option<f32> = None;
        let mut started = false; // une activité a pris la main ce tick

        // ── Activité courante ──────────────────────────────────────────────
        match w.pose {
            WardenPose::Emerging => {
                w.pose_ticks += 1;
                if w.pose_ticks >= WARDEN_EMERGE_DURATION {
                    w.pose = WardenPose::Standing;
                    w.pose_ticks = 0;
                    w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
                }
                started = true;
            }
            WardenPose::Digging => {
                w.pose_ticks += 1;
                if w.pose_ticks >= WARDEN_DIGGING_DURATION {
                    // `Digging.stop` : `remove(DISCARDED)`.
                    self.discarded = true;
                }
                started = true;
            }
            WardenPose::Roaring => {
                w.pose_ticks += 1;
                if w.pose_ticks == WARDEN_ROAR_SOUND_DELAY {
                    w.push_sound("entity.warden.roar", 3.0);
                    w.roar_sound_cooldown = WARDEN_ROAR_DURATION - WARDEN_ROAR_SOUND_DELAY;
                }
                if w.pose_ticks >= WARDEN_ROAR_DURATION {
                    w.pose = WardenPose::Standing;
                    w.pose_ticks = 0;
                    // `Roar.stop` : `setAttackTarget(ROAR_TARGET)`.
                    w.attack_target = player.is_some();
                    w.roar_target = false;
                    w.sonic_cooldown = 200;
                    w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
                }
                started = true;
            }
            WardenPose::Sniffing => {
                w.pose_ticks += 1;
                if w.pose_ticks >= WARDEN_SNIFFING_DURATION {
                    w.pose = WardenPose::Standing;
                    w.pose_ticks = 0;
                    // `Sniffing.stop` : colère si la cible est proche, puis
                    // disturbance si aucune n'existe.
                    if let Some(p) = player {
                        let (xz, y) = self.warden_distances(p);
                        if xz <= WARDEN_SNIFF_ANGER_DISTANCE_XZ
                            && y <= WARDEN_SNIFF_ANGER_DISTANCE_Y
                        {
                            w.increase_anger(WARDEN_DEFAULT_ANGER, true);
                        }
                        if w.disturbance.is_none() {
                            w.disturbance = Some([
                                p.position.x.floor() as i32,
                                p.position.y.floor() as i32,
                                p.position.z.floor() as i32,
                            ]);
                            w.disturbance_ticks = 100;
                            self.ai.walk_target = None;
                        }
                    }
                }
                started = true;
            }
            WardenPose::SonicBoom => {
                w.pose_ticks += 1;
                // `SonicBoom.tick` : le tir part quand `SONIC_BOOM_SOUND_DELAY`
                // est écoulé (34 ticks), si la cible est toujours en portée.
                if !w.sonic_fired && w.pose_ticks >= WARDEN_SONIC_BOOM_SOUND_DELAY {
                    w.sonic_fired = true;
                    if let Some(p) = player {
                        let (xz, y) = self.warden_distances(p);
                        if xz <= WARDEN_SONIC_BOOM_DISTANCE_XZ
                            && y <= WARDEN_SONIC_BOOM_DISTANCE_Y
                        {
                            w.push_sound("entity.warden.sonic_boom", 3.0);
                            // Direction œil (1.6 au-dessus des pieds) → yeux.
                            let from = Vector3::new(
                                self.position.x,
                                self.position.y + 1.6,
                                self.position.z,
                            );
                            let to = Vector3::new(
                                p.position.x,
                                p.position.y + physics::PLAYER_EYE_HEIGHT,
                                p.position.z,
                            );
                            let dir = (to - from).normalize();
                            self.ai.pending_knockback = Some(Vector3::new(
                                p.velocity.x + dir.x * WARDEN_SONIC_BOOM_KNOCKBACK_XZ,
                                p.velocity.y + dir.y * WARDEN_SONIC_BOOM_KNOCKBACK_Y,
                                p.velocity.z + dir.z * WARDEN_SONIC_BOOM_KNOCKBACK_XZ,
                            ));
                            damage = Some(WARDEN_SONIC_BOOM_DAMAGE);
                        }
                    }
                }
                if w.pose_ticks >= WARDEN_SONIC_BOOM_DURATION {
                    w.pose = WardenPose::Standing;
                    w.pose_ticks = 0;
                    // `SonicBoom.stop` : `setCooldown(40)`.
                    w.sonic_cooldown = WARDEN_SONIC_BOOM_COOLDOWN;
                }
                started = true;
            }
            WardenPose::Standing => {}
        }

        if !started && !self.discarded {
            // `Warden.updateActivity` (priorité EMERGE→DIG→ROAR→FIGHT→
            // INVESTIGATE→SNIFF→IDLE) appliquée à l'état courant.
            let targetable = player.is_some();
            // `StopAttackingIfTargetInvalid` : cible abandonnée si le joueur
            // n'est plus ciblable **ou** si la colère est retombée sous ANGRY
            // (`onTargetInvalid` → `setDigCooldown`).
            if w.attack_target && (!targetable || !w.anger_level().is_angry()) {
                w.attack_target = false;
                w.roar_target = false;
                w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
                self.ai.nav.stop();
            }
            if !targetable {
                w.roar_target = false;
            }

            // ROAR : `SetRoarTarget` quand `getEntityAngryAt()` existe.
            if targetable && !w.attack_target && w.anger_level().is_angry() {
                // IDLE/INVESTIGATE/SNIFF → SetRoarTarget → activité ROAR.
                w.roar_target = true;
            }

            if w.roar_target && !w.attack_target && targetable {
                w.pose = WardenPose::Roaring;
                w.pose_ticks = 0;
                w.roar_sound_delay = WARDEN_ROAR_SOUND_DELAY;
                self.ai.walk_target = None;
                self.ai.nav.stop();
                if let Some(p) = player {
                    self.yaw = yaw_between(
                        self.position,
                        Vector3::new(p.position.x, p.position.y, p.position.z),
                    );
                }
                // `Roar.start` : `increaseAngerAt(target, 20, false)`.
                w.increase_anger(WARDEN_ROAR_ANGER_INCREASE, false);
                self.ai.active = Some(Goal::LookAtPlayer);
            } else if w.attack_target && targetable {
                // FIGHT : SonicBoom (priorité dans l'activité) puis MeleeAttack.
                let p = player.unwrap();
                let (xz, y) = self.warden_distances(p);
                self.ai.active = Some(Goal::LookAtPlayer);
                if w.sonic_cooldown == 0
                    && xz <= WARDEN_SONIC_BOOM_DISTANCE_XZ
                    && y <= WARDEN_SONIC_BOOM_DISTANCE_Y
                {
                    w.pose = WardenPose::SonicBoom;
                    w.pose_ticks = 0;
                    w.sonic_fired = false;
                    w.sonic_sound_delay = WARDEN_SONIC_BOOM_SOUND_DELAY;
                    w.push_sound("entity.warden.sonic_charge", 3.0);
                    self.ai.walk_target = None;
                    self.ai.nav.stop();
                } else if self.brain_in_melee_range(
                    Vector3::new(p.position.x, p.position.y, p.position.z),
                    physics::PLAYER_WIDTH,
                )
                    && w.attack_animation <= 0
                    && behaviors::has_line_of_sight(
                        world,
                        self.eye_position(),
                        Vector3::new(
                            p.eye_position().x,
                            p.eye_position().y,
                            p.eye_position().z,
                        ),
                    )
                {
                    // `Warden.doHurtTarget` : coup 30, impact 10, animation 4,
                    // `SonicBoom.setCooldown(40)` ; `MeleeAttack` 18 ticks.
                    w.attack_animation = WARDEN_MELEE_ATTACK_COOLDOWN;
                    w.push_sound("entity.warden.attack_impact", 10.0);
                    w.sonic_cooldown = WARDEN_SONIC_BOOM_COOLDOWN;
                    self.yaw = yaw_between(
                        self.position,
                        Vector3::new(p.position.x, p.position.y, p.position.z),
                    );
                    self.ai.pending_knockback = Some(projectile::knockback_velocity(
                        p.velocity,
                        p.on_ground,
                        WARDEN_ATTACK_KNOCKBACK,
                        self.position.x - p.position.x,
                        self.position.z - p.position.z,
                    ));
                    damage = Some(WARDEN_ATTACK_DAMAGE);
                } else {
                    let speed = self.kind.speed() * 1.2;
                    let target =
                        Vector3::new(p.position.x, p.position.y, p.position.z);
                    if !self.follow_target(world, target, speed) {
                        self.steer_directly(target, speed);
                    }
                }
            } else if let Some(disturbance) = w.disturbance {
                // INVESTIGATE : `GoToTargetLocation(DISTURBANCE_LOCATION, 2, 0.7)`.
                let target = Vector3::new(
                    disturbance[0] as f32 + 0.5,
                    disturbance[1] as f32,
                    disturbance[2] as f32 + 0.5,
                );
                let dx = target.x - self.position.x;
                let dz = target.z - self.position.z;
                self.ai.active = Some(Goal::Wander);
                if dx * dx + dz * dz <= 4.0 {
                    // `GoToTargetLocation` ne fait qu'arrêter la marche dans le
                    // rayon 2 ; la mémoire `DISTURBANCE_LOCATION` reste jusqu'à
                    // son expiration (100 ticks) et l'activité INVESTIGATE dure.
                    self.ai.nav.stop();
                    self.ai.walk_target = None;
                } else {
                    let speed = self.kind.speed() * 0.7;
                    if !self.follow_target(world, target, speed) {
                        self.steer_directly(target, speed);
                    }
                }
            } else if targetable
                && w.sniff_cooldown == 0
                && w.disturbance.is_none()
                // `TryToSniff` : `NEAREST_ATTACKABLE` présent — senseur
                // `WardenEntitySensor` de rayon 24 (sans ligne de vue) ;
                // `canTargetEntity` filtré sur le joueur ciblable.
                && player.map(|p| self.distance_sq_to_player(p) <= 24.0 * 24.0).unwrap_or(false)
            {
                // SNIFF : `TryToSniff` pose `SNIFF_COOLDOWN` 100..200 au départ.
                w.pose = WardenPose::Sniffing;
                w.pose_ticks = 0;
                w.sniff_cooldown = 100 + rand_int(&mut self.rng, 101) as i32;
                w.push_sound("entity.warden.sniff", 5.0);
                self.ai.walk_target = None;
                self.ai.nav.stop();
            } else if w.dig_cooldown == 0
                && w.disturbance.is_none()
                && !w.anger_level().is_angry()
                && !w.attack_target
                && !w.roar_target
                && self.ai.walk_target.is_none()
                && (self.on_ground || self.in_water(world) || self.in_lava(world))
            {
                if self.on_ground {
                    // DIG : `Digging.start` (pose 100 ticks puis DISCARDED).
                    w.pose = WardenPose::Digging;
                    w.pose_ticks = 0;
                    w.push_sound("entity.warden.dig", 5.0);
                    self.ai.walk_target = None;
                    self.ai.nav.stop();
                } else {
                    // `Digging.start` hors sol : `playSound(AGITATED)` puis
                    // `stop` → `remove(DISCARDED)`.
                    w.push_sound("entity.warden.agitated", 5.0);
                    self.discarded = true;
                }
            } else {
                // IDLE : `RandomStroll.stroll(0.5)` ou `DoNothing`.
                self.ai.active = Some(Goal::Wander);
                self.warden_wander(world);
            }
        }

        // Ambiance (`Mob.baseTick` / `Warden.getAmbientSound`) : pas pendant
        // un rugissement, un creusage ou une émergence.
        if !matches!(
            w.pose,
            WardenPose::Roaring | WardenPose::Digging | WardenPose::Emerging
        ) && rand01(&mut self.rng) < 1.0 / 120.0
        {
            let sound = w.anger_level().ambient_sound();
            w.push_sound(sound, 4.0);
        }

        self.warden = Some(w);
        damage
    }

    /// Errance du Warden (`RandomStroll.stroll(0.5)`) : vitesse × 0.5 et pause
    /// `DoNothing` 30-60 ticks quand aucune cible n'est atteignable.
    fn warden_wander(&mut self, world: &World) {
        if self.ai.wander_pause > 0 {
            return;
        }
        if self.ai.walk_target.is_none() {
            match self.pick_wander_target(world) {
                Some(t) => {
                    self.ai.walk_target = Some(t);
                    self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                }
                None => {
                    self.ai.wander_pause = WANDER_PAUSE_MIN;
                    return;
                }
            }
        }
        let target = match self.ai.walk_target {
            Some(t) => t,
            None => return,
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            self.ai.walk_target = None;
            self.ai.wander_pause = WANDER_PAUSE_MIN;
            self.ai.nav.stop();
            return;
        }
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 0.36 {
            self.ai.walk_target = None;
            self.ai.nav.stop();
            self.ai.wander_pause =
                WANDER_PAUSE_MIN + rand_int(&mut self.rng, WANDER_PAUSE_SPAN as u32) as i32;
            return;
        }
        let speed = self.kind.speed() * 0.5;
        if !self.follow_target(world, target, speed) {
            self.steer_directly(target, speed);
        }
    }

    // ── Brain de combat : Zoglin, Hoglin, PiglinBrute ───────────────────────

    fn brain_target_eye(t: &BrainTarget) -> Vector3<f32> {
        Vector3::new(t.position.x, t.position.y + t.eye_height, t.position.z)
    }

    /// `Mob.isWithinMeleeAttackRange` (Mob.java:1352-1359) : la cible est à
    /// portée si `d² ≤ (2 × largeur)² + largeur_cible` (positions des pieds).
    fn brain_in_melee_range(&self, target_pos: Vector3<f32>, target_width: f32) -> bool {
        let range = self.width() * 2.0;
        let reach_sq = range * range + target_width;
        (target_pos - self.position).magnitude2() <= reach_sq
    }

    /// `Sensor.isEntityTargetable`/`isEntityAttackable` pour un joueur :
    /// distance 3D ≤ 16 et ligne de vue œil → œil (`Sensing.hasLineOfSight`).
    fn brain_can_see_player(&self, world: &World, p: &PlayerPhysics) -> bool {
        if self.distance_sq_to_player(p) > BRAIN_SENSOR_RANGE * BRAIN_SENSOR_RANGE {
            return false;
        }
        let pe = p.eye_position();
        behaviors::has_line_of_sight(
            world,
            self.eye_position(),
            Vector3::new(pe.x, pe.y, pe.z),
        )
    }

    /// Même test pour une cible mob (`BrainTarget`).
    fn brain_can_see_mob(&self, world: &World, t: &BrainTarget) -> bool {
        (t.position - self.position).magnitude2() <= BRAIN_SENSOR_RANGE * BRAIN_SENSOR_RANGE
            && behaviors::has_line_of_sight(world, self.eye_position(), Self::brain_target_eye(t))
    }

    /// `SetWalkTargetFromAttackTargetIfTargetOutOfReach` + `MoveToTargetSink` :
    /// suit `target` par A* (repli direct), ouvre une porte si le mob en est
    /// capable. Retourne vrai si un chemin A* a été trouvé (pour
    /// `CANT_REACH_WALK_TARGET_SINCE`).
    fn brain_toward(&mut self, world: &mut World, target: Vector3<f32>, speed: f32) -> bool {
        if self.follow_target(&*world, target, speed) {
            return true;
        }
        if self.can_open_doors() {
            self.try_open_door(world, target);
        }
        self.steer_directly(target, speed);
        false
    }

    /// `MoveToTargetSink` : suit le `walk_target` courant à
    /// `speed_mult × MOVEMENT_SPEED` (timeout 200, arrivée < 0.6, pause de
    /// 20-60 ticks). Retourne faux si aucune cible n'était suivie ou si elle
    /// vient d'être terminée/abandonnée.
    fn brain_walk_target_step(&mut self, world: &mut World, speed_mult: f32) -> bool {
        let Some(target) = self.ai.walk_target else {
            return false;
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            self.ai.walk_target = None;
            self.ai.wander_pause = WANDER_PAUSE_MIN;
            self.ai.nav.stop();
            return false;
        }
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 0.36 {
            self.ai.walk_target = None;
            self.ai.nav.stop();
            self.ai.wander_pause =
                WANDER_PAUSE_MIN + rand_int(&mut self.rng, WANDER_PAUSE_SPAN as u32) as i32;
            return false;
        }
        let speed = self.movement_speed() * speed_mult;
        if !self.follow_target(&*world, target, speed) {
            if self.can_open_doors() {
                self.try_open_door(world, target);
            }
            self.steer_directly(target, speed);
        }
        true
    }

    /// `RunOne` d'activité IDLE (Zoglin, Hoglin, PiglinBrute) : `RandomStroll`
    /// (poids 2, `LandRandomPos.getPos(mob, 10, 7)`), `SetWalkTargetFromLookTarget`
    /// (poids 2 : marche vers le joueur visible à ≤ 8 blocs), `DoNothing(30, 60)`
    /// (poids 1). Le `RunOne` Vanilla re-tire à chaque tick sans `WALK_TARGET` ;
    /// le moteur n'exécute qu'un comportement à la fois (sélection pondérée).
    fn brain_idle_step(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        speed_mult: f32,
        allow_look_target: bool,
        range: f32,
        vertical: i32,
    ) {
        if self.ai.wander_pause > 0 {
            return;
        }
        if self.ai.walk_target.is_none() {
            let pick = rand_int(&mut self.rng, 5);
            if pick == 4 {
                self.ai.wander_pause =
                    WANDER_PAUSE_MIN + rand_int(&mut self.rng, WANDER_PAUSE_SPAN as u32) as i32;
                return;
            }
            if allow_look_target && pick >= 2 {
                let look = player.and_then(|p| {
                    if self.distance_sq_to_player(p) <= 8.0 * 8.0
                        && self.brain_can_see_player(&*world, p)
                    {
                        Some(Vector3::new(p.position.x, p.position.y, p.position.z))
                    } else {
                        None
                    }
                });
                if let Some(t) = look {
                    self.ai.walk_target = Some(t);
                    self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                }
            }
            if self.ai.walk_target.is_none() {
                match behaviors::pick_random_target(
                    &*world,
                    self.position,
                    self.width(),
                    self.height(),
                    &mut self.rng,
                    range,
                    4.0,
                    vertical,
                    WANDER_TARGET_TRIES,
                    false,
                ) {
                    Some(t) => {
                        self.ai.walk_target = Some(t);
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                    }
                    None => {
                        self.ai.wander_pause = WANDER_PAUSE_MIN;
                        return;
                    }
                }
            }
        }
        self.brain_walk_target_step(world, speed_mult);
    }

    /// `HoglinBase.hurtAndThrowTarget` : dégâts = `f1/2 + randInt((int)f1)` pour
    /// un adulte (3..8), `f1` tel quel pour un bébé (0.5).
    fn hoglin_roll_attack_damage(&mut self, adult_damage: f32, baby_damage: f32) -> f32 {
        if self.baby {
            return baby_damage;
        }
        if adult_damage as i32 > 0 {
            adult_damage / 2.0
                + rand_int(&mut self.rng, adult_damage as u32) as f32
        } else {
            adult_damage
        }
    }

    /// `HoglinBase.throwTarget` (l. 26-39) : poussée aléatoire
    /// `(normalize(dx,dz) × d5).yRot(randInt(21)−10)` + vertical
    /// `d2 × rand × 0.5`, avec `d2 = ATTACK_KNOCKBACK − résistance` (1.0 ici :
    /// la résistance au recul des victimes mobs n'est pas modélisée).
    fn hoglin_throw_push(&mut self, target_pos: Vector3<f32>) -> Option<Vector3<f32>> {
        let attack_knockback = 1.0f32;
        let dx = target_pos.x - self.position.x;
        let dz = target_pos.z - self.position.z;
        let len = (dx * dx + dz * dz).sqrt();
        if len < 1.0e-4 {
            return None;
        }
        let f = rand_int(&mut self.rng, 21) as f32 - 10.0;
        let d5 = attack_knockback * (rand01(&mut self.rng) * 0.5 + 0.2);
        let nx = dx / len * d5;
        let nz = dz / len * d5;
        let (sin, cos) = f.to_radians().sin_cos();
        let rx = nx * cos + nz * sin;
        let rz = nz * cos - nx * sin;
        let d6 = attack_knockback * rand01(&mut self.rng) * 0.5;
        Some(Vector3::new(rx, d6, rz))
    }

    /// `HoglinAi.piglinsOutnumberHoglins` : `visible_adult_piglin_count >
    /// visible_adult_hoglin_count + 1` (le +1 compte le hoglin lui-même,
    /// absent du senseur `NEAREST_VISIBLE_LIVING_ENTITIES`).
    fn hoglin_piglins_outnumber_state(st: &HoglinState) -> bool {
        st.visible_adult_piglin_count > st.visible_adult_hoglin_count + 1
    }

    /// Tick du `Brain` Zoglin (`Zoglin.java`). Activités : FIGHT
    /// (`SetWalkTargetFromAttackTargetIfTargetOutOfReach(1.0)` + `MeleeAttack`
    /// 40/15 + `StopAttackingIfTargetInvalid`) ou IDLE (`StartAttacking`,
    /// `RunOne` errance 0.4). Cibles : toute entité vivante attaquable hors
    /// Zoglin/Creeper/Ghast à ≤ 16 blocs avec ligne de vue (`isTargetable`).
    fn tick_zoglin(&mut self, world: &mut World, player: Option<&PlayerPhysics>) -> Option<f32> {
        let Some(mut st) = self.zoglin.take() else {
            return None;
        };
        if st.attack_animation > 0 {
            st.attack_animation -= 1;
        }
        if st.target_player && st.target_player_ticks > 0 {
            st.target_player_ticks -= 1;
            if st.target_player_ticks == 0 {
                st.target_player = false;
                st.target_mob = None;
                st.target_mob_ticks = 0;
            }
        }
        if st.target_mob.is_some() && st.target_mob_ticks > 0 {
            st.target_mob_ticks -= 1;
            if st.target_mob_ticks == 0 {
                st.target_mob = None;
            }
        }
        if st.target_player && player.is_none() {
            st.target_player = false;
            st.target_player_ticks = 0;
        }
        if st.target_player {
            st.target_mob = None;
            st.target_mob_ticks = 0;
        }
        // StartAttacking : `NEAREST_VISIBLE_LIVING_ENTITIES.findClosest`.
        if !st.target_player && st.target_mob.is_none() {
            let p_visible = player.filter(|p| self.brain_can_see_player(world, p));
            let choose_player = match (p_visible, st.nearest_target) {
                (Some(p), Some(t)) => {
                    self.distance_sq_to_player(p) <= (t.position - self.position).magnitude2()
                }
                (Some(_), None) => true,
                _ => false,
            };
            if choose_player {
                st.target_player = true;
                st.target_player_ticks = -1;
                st.target_mob_ticks = 0;
            } else if let Some(t) = st.nearest_target {
                st.target_mob = Some(t);
                st.target_mob_ticks = -1;
            }
        }
        let has_target = st.target_player || st.target_mob.is_some();
        if has_target && !st.aggressive {
            // `updateActivity` : transition IDLE → FIGHT → playAngrySound.
            self.pending_sounds.push("entity.zoglin.angry");
        }
        let was_aggressive = st.aggressive;
        st.aggressive = has_target;
        self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        self.ai.jump = false;
        if !has_target {
            if was_aggressive {
                self.ai.walk_target = None;
                self.ai.nav.stop();
            }
            self.ai.active = None;
            self.brain_idle_step(world, player, 0.4, true, WANDER_RANGE, 7);
            self.zoglin = Some(st);
            return None;
        }
        self.ai.active = Some(Goal::MeleeAttack);
        self.ai.walk_target = None;
        let target_is_player = st.target_player;
        let (target_pos, target_width, target_eye, target_vel, target_mob_index) =
            if target_is_player {
                let Some(p) = player else {
                    self.zoglin = Some(st);
                    return None;
                };
                let pe = p.eye_position();
                (
                    Vector3::new(p.position.x, p.position.y, p.position.z),
                    physics::PLAYER_WIDTH,
                    Vector3::new(pe.x, pe.y, pe.z),
                    p.velocity,
                    None,
                )
            } else if let Some(t) = st.target_mob {
                (
                    t.position,
                    t.width,
                    Self::brain_target_eye(&t),
                    t.velocity,
                    Some(t.index),
                )
            } else {
                self.zoglin = Some(st);
                return None;
            };
        let visible = behaviors::has_line_of_sight(world, self.eye_position(), target_eye);
        if self.brain_in_melee_range(target_pos, target_width) {
            self.ai.nav.stop();
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            if self.ai.attack_cooldown <= 0 && visible {
                let damage = if self.baby {
                    ZOGLIN_BABY_ATTACK_DAMAGE
                } else {
                    ZOGLIN_ATTACK_DAMAGE / 2.0
                        + rand_int(&mut self.rng, ZOGLIN_ATTACK_DAMAGE as u32) as f32
                };
                let push = if self.baby {
                    None
                } else {
                    self.hoglin_throw_push(target_pos)
                };
                st.attack_animation = HOGLIN_ATTACK_ANIMATION_TICKS;
                self.pending_sounds.push("entity.zoglin.attack");
                self.ai.attack_cooldown = if self.baby {
                    ZOGLIN_BABY_ATTACK_INTERVAL
                } else {
                    ZOGLIN_ATTACK_INTERVAL
                };
                st.unreachable_ticks = 0;
                if target_is_player {
                    if let (Some(k), Some(p)) = (push, player) {
                        self.ai.pending_knockback = Some(p.velocity + k);
                    }
                    self.zoglin = Some(st);
                    return Some(damage);
                } else if let Some(index) = target_mob_index {
                    let knockback = match push {
                        Some(k) => target_vel + k,
                        None => target_vel,
                    };
                    self.ai.pending_mob_attack = Some(MobAttack {
                        target: index,
                        damage,
                        knockback,
                        poison_ticks: 0,
                    });
                }
            }
        } else {
            let speed = self.movement_speed();
            if self.brain_toward(world, target_pos, speed) {
                st.unreachable_ticks = 0;
            } else {
                st.unreachable_ticks += 1;
            }
            if st.unreachable_ticks >= BRAIN_UNREACHABLE_TIMEOUT {
                st.target_mob = None;
                st.target_mob_ticks = 0;
                st.target_player = false;
                st.target_player_ticks = 0;
                st.aggressive = false;
                st.unreachable_ticks = 0;
                self.ai.walk_target = None;
                self.ai.nav.stop();
            }
        }
        self.zoglin = Some(st);
        None
    }

    /// Tick du `Brain` Hoglin (`Hoglin.java`, `HoglinAi.java`) : activités
    /// FIGHT > AVOID > IDLE, `BecomePassiveIfMemoryPresent(NEAREST_REPELLENT,
    /// 200)` (IDLE/FIGHT), `AnimalMakeLove(0.6)` (IDLE/FIGHT), `StartAttacking`
    /// joueur, `SetWalkTargetAwayFrom` (répulsif 1.0 / piglin 0.4 /
    /// `AVOID_TARGET` 1.3), `BabyFollowAdult(0.6)`, `MeleeAttack` 40/15 +
    /// `HoglinBase.hurtAndThrowTarget` + `onHitTarget` (retraite ou diffusion)
    /// et conversion Zoglin en 300 ticks hors Nether.
    fn tick_hoglin(&mut self, world: &mut World, player: Option<&PlayerPhysics>) -> Option<f32> {
        let Some(mut st) = self.hoglin.take() else {
            return None;
        };
        if st.attack_animation > 0 {
            st.attack_animation -= 1;
        }
        if st.pacified_ticks > 0 {
            st.pacified_ticks -= 1;
        }
        if st.avoid_ticks > 0 {
            st.avoid_ticks -= 1;
            if st.avoid_ticks == 0 {
                st.avoid_mob = None;
                st.avoid_player = false;
            }
        }
        // `Hoglin.customServerAiStep` : conversion en Zoglin hors dimension
        // piglin-safe après 300 ticks (`CONVERSION_TIME`).
        let piglin_safe = world.dimension == crate::world::gen::dimension::Dimension::Nether;
        if !piglin_safe && !st.immune_to_zombification {
            st.converting_time += 1;
            if st.converting_time > HOGLIN_CONVERSION_TIME {
                self.finish_hoglin_conversion();
                return None;
            }
        } else {
            st.converting_time = 0;
        }
        // `wasHurtBy` différé (la blessure n'a pas la position du joueur).
        if st.pending_retreat_player {
            st.pending_retreat_player = false;
            if self.baby {
                // Bébé blessé : `retreatFromNearestTarget(baby, attacker)`.
                st.avoid_player = true;
                st.avoid_mob = None;
                st.avoid_ticks =
                    HOGLIN_RETREAT_MIN + rand_int(&mut self.rng, HOGLIN_RETREAT_SAMPLE) as i32;
                st.target_mob = None;
                st.target_player = false;
                st.unreachable_ticks = 0;
                self.ai.walk_target = None;
                self.ai.nav.stop();
                st.walk_mult = 0.0;
            }
        }
        st.pending_retreat_mob = None; // consommé par assign_brain_contexts
        if st.pending_retaliate_player {
            st.pending_retaliate_player = false;
            if !self.baby {
                if let Some(p) = player {
                    let has_avoid = st.avoid_mob.is_some() || st.avoid_player;
                    if !has_avoid {
                        let ppos = Vector3::new(p.position.x, p.position.y, p.position.z);
                        let pd2 = (ppos - self.position).magnitude2();
                        let pe = p.eye_position();
                        let attackable = pd2 <= HOGLIN_TARGET_RANGE * HOGLIN_TARGET_RANGE
                            && behaviors::has_line_of_sight(
                                world,
                                self.eye_position(),
                                Vector3::new(pe.x, pe.y, pe.z),
                            );
                        let current = st
                            .target_mob
                            .map(|t| (t.position - self.position).magnitude2())
                            .or_else(|| if st.target_player { Some(pd2) } else { None });
                        let not_much_further = current.map_or(true, |cd| pd2 <= cd + 16.0);
                        if attackable && not_much_further {
                            st.target_player = true;
                            st.target_mob = None;
                            st.unreachable_ticks = 0;
                            self.ai.walk_target = None;
                            self.ai.nav.stop();
                            st.walk_mult = 0.0;
                            self.ai.brain_broadcasts.push(BrainBroadcast::HoglinAttackPlayer {
                                position: ppos,
                            });
                        }
                    }
                }
            }
        }
        // `BecomePassiveIfMemoryPresent(NEAREST_REPELLENT, 200)` (IDLE et FIGHT).
        if st.repellent.is_some() && st.pacified_ticks == 0 {
            st.pacified_ticks = HOGLIN_PACIFIED_TICKS;
            st.target_mob = None;
            st.target_player = false;
            st.unreachable_ticks = 0;
        }
        if st.target_player && player.is_none() {
            st.target_player = false;
            st.target_mob = None;
        }
        // `AnimalMakeLove(HOGLIN, 0.6F)` présent en IDLE et FIGHT :
        // `EraseMemoryIf(isBreeding, ATTACK_TARGET)` et `findNearestValidAttackTarget`
        // renvoie vide tant que BREED_TARGET est présent.
        let breeding = !self.baby && self.in_love > 0 && self.ai.mate_pos.is_some();
        if breeding {
            st.target_mob = None;
            st.target_player = false;
            st.unreachable_ticks = 0;
        }
        let mut has_target = st.target_mob.is_some() || st.target_player;
        let mut has_avoid = st.avoid_mob.is_some() || st.avoid_player;
        // `StartAttacking` (IDLE) : joueur visible/attaquable ≤ 16.
        if !has_target && !has_avoid && !breeding && st.pacified_ticks == 0 {
            if player
                .filter(|p| self.brain_can_see_player(world, p))
                .is_some()
            {
                st.target_player = true;
                st.unreachable_ticks = 0;
                has_target = true;
            }
        }
        // `EraseMemoryIf(wantsToStopFleeing, AVOID_TARGET)` : adulte et les
        // piglins ne sont plus majoritaires.
        if has_avoid && !self.baby && !Self::hoglin_piglins_outnumber_state(&st) {
            st.avoid_mob = None;
            st.avoid_player = false;
            st.avoid_ticks = 0;
            has_avoid = false;
            self.ai.walk_target = None;
            self.ai.nav.stop();
            st.walk_mult = 0.0;
        }
        // `updateActivity` : FIGHT > AVOID > IDLE + son de transition.
        let new_activity = if has_target {
            2u8
        } else if has_avoid {
            1
        } else {
            0
        };
        if new_activity != st.activity {
            let sound = if new_activity != 1 && st.converting_time == 0 {
                if new_activity == 2 {
                    "entity.hoglin.angry"
                } else if st.repellent.is_some() {
                    "entity.hoglin.retreat"
                } else {
                    "entity.hoglin.ambient"
                }
            } else {
                "entity.hoglin.retreat"
            };
            self.pending_sounds.push(sound);
            st.activity = new_activity;
        }
        self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        self.ai.jump = false;
        if has_target {
            self.ai.active = Some(Goal::MeleeAttack);
            self.ai.walk_target = None;
            st.walk_mult = 0.0;
            let target_is_player = st.target_player;
            let (target_pos, target_width, target_eye, target_vel, target_mob_index, target_kind) =
                if target_is_player {
                    let Some(p) = player else {
                        self.hoglin = Some(st);
                        return None;
                    };
                    let pe = p.eye_position();
                    (
                        Vector3::new(p.position.x, p.position.y, p.position.z),
                        physics::PLAYER_WIDTH,
                        Vector3::new(pe.x, pe.y, pe.z),
                        p.velocity,
                        None,
                        None,
                    )
                } else if let Some(t) = st.target_mob {
                    (
                        t.position,
                        t.width,
                        Self::brain_target_eye(&t),
                        t.velocity,
                        Some(t.index),
                        Some(t.kind),
                    )
                } else {
                    self.hoglin = Some(st);
                    return None;
                };
            let visible = behaviors::has_line_of_sight(world, self.eye_position(), target_eye);
            if self.brain_in_melee_range(target_pos, target_width) {
                self.ai.nav.stop();
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                if self.ai.attack_cooldown <= 0 && visible {
                    // `Hoglin.doHurtTarget` : `onHitTarget` AVANT
                    // `HurtAndThrowTarget` (l'échantillonnage de retraite
                    // précède les jets de dégâts/recul).
                    if !self.baby {
                        let victim_is_piglin = target_kind == Some(MobKind::Piglin);
                        if victim_is_piglin && Self::hoglin_piglins_outnumber_state(&st) {
                            if let Some(t) = st.target_mob {
                                // setAvoidTarget(self, piglin) + broadcastRetreat
                                st.avoid_mob = Some(t);
                                st.avoid_player = false;
                                st.avoid_ticks = HOGLIN_RETREAT_MIN
                                    + rand_int(&mut self.rng, HOGLIN_RETREAT_SAMPLE) as i32;
                                st.target_mob = None;
                                st.target_player = false;
                                st.unreachable_ticks = 0;
                                self.ai.walk_target = None;
                                self.ai.nav.stop();
                                st.walk_mult = 0.0;
                                self.ai.brain_broadcasts.push(
                                    BrainBroadcast::HoglinRetreatMob {
                                        index: t.index,
                                        position: t.position,
                                    },
                                );
                            }
                        } else if target_is_player {
                            // broadcastAttackTarget(hoglin, joueur)
                            self.ai.brain_broadcasts.push(BrainBroadcast::HoglinAttackPlayer {
                                position: target_pos,
                            });
                        } else if let Some(index) = target_mob_index {
                            self.ai.brain_broadcasts.push(BrainBroadcast::HoglinAttackMob {
                                index,
                                position: target_pos,
                            });
                        }
                    }
                    let damage = self.hoglin_roll_attack_damage(
                        HOGLIN_ATTACK_DAMAGE,
                        HOGLIN_BABY_ATTACK_DAMAGE,
                    );
                    let push = if self.baby {
                        None
                    } else {
                        self.hoglin_throw_push(target_pos)
                    };
                    st.attack_animation = HOGLIN_ATTACK_ANIMATION_TICKS;
                    self.pending_sounds.push("entity.hoglin.attack");
                    self.ai.attack_cooldown = if self.baby {
                        HOGLIN_BABY_ATTACK_INTERVAL
                    } else {
                        HOGLIN_ATTACK_INTERVAL
                    };
                    st.unreachable_ticks = 0;
                    if target_is_player {
                        if let (Some(k), Some(p)) = (push, player) {
                            self.ai.pending_knockback = Some(p.velocity + k);
                        }
                        self.hoglin = Some(st);
                        return Some(damage);
                    } else if let Some(index) = target_mob_index {
                        let knockback = match push {
                            Some(k) => target_vel + k,
                            None => target_vel,
                        };
                        self.ai.pending_mob_attack = Some(MobAttack {
                            target: index,
                            damage,
                            knockback,
                            poison_ticks: 0,
                        });
                    }
                }
            } else {
                let speed = self.movement_speed();
                if self.brain_toward(world, target_pos, speed) {
                    st.unreachable_ticks = 0;
                } else {
                    st.unreachable_ticks += 1;
                }
                if st.unreachable_ticks >= BRAIN_UNREACHABLE_TIMEOUT {
                    st.target_mob = None;
                    st.target_player = false;
                    st.unreachable_ticks = 0;
                    self.ai.walk_target = None;
                    self.ai.nav.stop();
                }
            }
            self.hoglin = Some(st);
            return None;
        }
        if has_avoid {
            self.ai.active = Some(Goal::Avoid);
            let avoid_pos = if let Some(t) = st.avoid_mob {
                Some(t.position)
            } else if st.avoid_player {
                player.map(|p| Vector3::new(p.position.x, p.position.y, p.position.z))
            } else {
                None
            };
            let Some(avoid_pos) = avoid_pos else {
                self.hoglin = Some(st);
                return None;
            };
            if self.ai.walk_target.is_none() {
                let dist2 = (avoid_pos - self.position).magnitude2();
                let mut set = false;
                if dist2 < HOGLIN_RETREAT_DISTANCE * HOGLIN_RETREAT_DISTANCE {
                    if let Some(t) = behaviors::pick_random_target_away(
                        &*world,
                        self.position,
                        avoid_pos,
                        self.width(),
                        self.height(),
                        &mut self.rng,
                        16.0,
                        7,
                        10,
                        false,
                    ) {
                        self.ai.walk_target = Some(t);
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                        self.ai.wander_pause = 0;
                        st.walk_mult = 1.3;
                        set = true;
                    }
                }
                if !set {
                    self.brain_idle_step(world, player, 0.4, true, WANDER_RANGE, 7);
                    st.walk_mult = if self.ai.walk_target.is_some() { 0.4 } else { 0.0 };
                    self.hoglin = Some(st);
                    return None;
                }
            }
            let mult = if st.walk_mult > 0.0 { st.walk_mult } else { 0.4 };
            self.brain_walk_target_step(world, mult);
            if self.ai.walk_target.is_none() {
                st.walk_mult = 0.0;
            }
            self.hoglin = Some(st);
            return None;
        }
        if breeding {
            self.ai.active = Some(Goal::Breed);
            self.ai.walk_target = None;
            st.walk_mult = 0.0;
            self.run_breed(world);
            self.hoglin = Some(st);
            return None;
        }
        // ── IDLE ────────────────────────────────────────────────────────────
        self.ai.active = None;
        // `SetWalkTargetAwayFrom.pos(NEAREST_REPELLENT, 1.0F, 8, true)`.
        if let Some(rep) = st.repellent {
            let rep_vec = rep - self.position;
            if rep_vec.magnitude2() < 8.0 * 8.0 {
                let keep = self.ai.walk_target.map_or(false, |t| {
                    let tv =
                        Vector3::new(t.x - self.position.x, 0.0, t.z - self.position.z);
                    let rv = Vector3::new(rep_vec.x, 0.0, rep_vec.z);
                    tv.dot(rv) < 0.0
                });
                if !keep {
                    self.ai.walk_target = behaviors::pick_random_target_away(
                        &*world,
                        self.position,
                        rep,
                        self.width(),
                        self.height(),
                        &mut self.rng,
                        16.0,
                        7,
                        10,
                        false,
                    );
                    if self.ai.walk_target.is_some() {
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                        self.ai.wander_pause = 0;
                    }
                    st.walk_mult = 1.0;
                } else if st.walk_mult <= 0.0 {
                    st.walk_mult = 1.0;
                }
                if self.ai.walk_target.is_some() {
                    let mult = st.walk_mult;
                    self.brain_walk_target_step(world, mult);
                    if self.ai.walk_target.is_none() {
                        st.walk_mult = 0.0;
                    }
                    self.hoglin = Some(st);
                    return None;
                }
            }
        }
        // Adulte : `SetWalkTargetAwayFrom.entity(NEAREST_VISIBLE_ADULT_PIGLIN,
        // 0.4F, 8, false)`.
        if !self.baby && self.ai.walk_target.is_none() {
            if let Some(piglin) = st.nearest_visible_adult_piglin {
                let d2 = (piglin.position - self.position).magnitude2();
                if d2 < HOGLIN_PIGLIN_IDLE_DISTANCE * HOGLIN_PIGLIN_IDLE_DISTANCE {
                    if let Some(t) = behaviors::pick_random_target_away(
                        &*world,
                        self.position,
                        piglin.position,
                        self.width(),
                        self.height(),
                        &mut self.rng,
                        16.0,
                        7,
                        10,
                        false,
                    ) {
                        self.ai.walk_target = Some(t);
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                        self.ai.wander_pause = 0;
                        st.walk_mult = 0.4;
                        self.brain_walk_target_step(world, 0.4);
                        if self.ai.walk_target.is_none() {
                            st.walk_mult = 0.0;
                        }
                        self.hoglin = Some(st);
                        return None;
                    }
                }
            }
        }
        // Bébé : `BabyFollowAdult(5..16, 0.6F)`.
        if self.baby && self.ai.walk_target.is_none() {
            if let Some(adult) = st.nearest_visible_adult {
                let d2 = (adult.position - self.position).magnitude2();
                if d2 >= HOGLIN_BABY_FOLLOW_MIN * HOGLIN_BABY_FOLLOW_MIN
                    && d2 < (HOGLIN_BABY_FOLLOW_MAX + 1.0) * (HOGLIN_BABY_FOLLOW_MAX + 1.0)
                {
                    self.ai.walk_target = Some(adult.position);
                    self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                    self.ai.wander_pause = 0;
                    st.walk_mult = 0.6;
                    self.brain_walk_target_step(world, 0.6);
                    if self.ai.walk_target.is_none() {
                        st.walk_mult = 0.0;
                    }
                    self.hoglin = Some(st);
                    return None;
                }
            }
        }
        // `RunOne` IDLE : RandomStroll(0.4) / look target / DoNothing.
        if self.ai.walk_target.is_some() {
            let mult = if st.walk_mult > 0.0 { st.walk_mult } else { 0.4 };
            self.brain_walk_target_step(world, mult);
            if self.ai.walk_target.is_none() {
                st.walk_mult = 0.0;
            }
        } else {
            self.brain_idle_step(world, player, 0.4, true, WANDER_RANGE, 7);
            st.walk_mult = if self.ai.walk_target.is_some() { 0.4 } else { 0.0 };
        }
        self.hoglin = Some(st);
        None
    }

    /// `Hoglin.finishConversion` (l. 215-221) : devient un Zoglin, reçoit
    /// `MobEffects.CONFUSION` 200 ticks ; son `hoglins` remplacé par l'état
    /// Zoglin.
    fn finish_hoglin_conversion(&mut self) {
        self.pending_sounds
            .push("entity.hoglin.converted_to_zombified");
        self.kind = MobKind::Zoglin;
        self.hoglin = None;
        self.zoglin = Some(ZoglinState::default());
        self.ai.rebuild_goals_for(MobKind::Zoglin);
        self.ai.walk_target = None;
        self.ai.attack_cooldown = 0;
        self.ai.nav.stop();
        // `convertTo(ZOGLIN)` crée une entité neuve : le bébé Hoglin devient
        // un Zoglin adulte (Zoglin ne lit pas `Age`).
        self.baby = false;
        self.baby_age = 0;
        self.health = self.health.min(self.max_health());
        self.effects.add(ActiveEffect {
            id: "minecraft:nausea".to_string(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
    }

    /// `PiglinBrute` : `ATTACK_DAMAGE` de base 7 + modificateur de la hache en
    /// or (`+6`, `DiggerItem`), soit 13 avec l'équipement de spawn.
    fn piglin_brute_main_hand_damage(&self) -> f32 {
        let name = if self.equipment.main_hand.stack.item {
            crate::minecraft_data::item_name_by_id(self.equipment.main_hand.stack.id as u32)
                .unwrap_or("")
        } else {
            ""
        };
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let bonus = if name == "golden_axe" {
            PIGLIN_BRUTE_GOLDEN_AXE_DAMAGE
        } else {
            0.0
        };
        PIGLIN_BRUTE_BASE_ATTACK_DAMAGE + bonus
    }

    /// Tick du `Brain` PiglinBrute (`PiglinBruteAi.java`) :
    /// `findNearestValidAttackTarget` (`ANGRY_AT` sans ligne de vue ≤ 16,
    /// joueur visible ≤ 12, `NEAREST_VISIBLE_NEMESIS` Wither squelette/Wither),
    /// FIGHT (`SetWalkTargetFromAttackTargetIfTargetOutOfReach(1.0)`,
    /// `MeleeAttack(20)` dégâts 13 hache en or, `InteractWithDoor`), IDLE
    /// (errance 0.6, `InteractWith` pair, `HOME`), colère 600 ticks et
    /// conversion ZombifiedPiglin en 300 ticks hors Nether.
    fn tick_piglin_brute(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
    ) -> Option<f32> {
        let Some(mut st) = self.piglin_brute.take() else {
            return None;
        };
        if st.angry_player_ticks > 0 {
            st.angry_player_ticks -= 1;
        }
        if st.angry_mob_ticks > 0 {
            st.angry_mob_ticks -= 1;
            if st.angry_mob_ticks == 0 {
                st.angry_mob = None;
            }
        }
        // `AbstractPiglin.customServerAiStep` : conversion en ZombifiedPiglin
        // après 300 ticks hors dimension piglin-safe (`isImmuneToZombification`
        // = `IsImmuneToZombification` NBT).
        let piglin_safe = world.dimension == crate::world::gen::dimension::Dimension::Nether;
        if !piglin_safe && !self.ai.piglin_immune_to_zombification {
            self.ai.piglin_time_in_overworld += 1;
            if self.ai.piglin_time_in_overworld > PIGLIN_CONVERSION_TIME {
                self.finish_piglin_brute_conversion();
                return None;
            }
        } else {
            self.ai.piglin_time_in_overworld = 0;
        }
        // `PiglinBruteAi.wasHurtBy` → `PiglinAi.maybeRetaliate` (joueur) :
        // `Sensor.isEntityAttackableIgnoringLineOfSight` = portée 16, sans
        // ligne de vue ; `setAngerTarget` pose `ANGRY_AT` 600 ticks et
        // `broadcastAngerTarget` prévient les adultes proches.
        if st.pending_anger_player {
            st.pending_anger_player = false;
            if let Some(p) = player {
                if self.distance_sq_to_player(p)
                    <= PIGLIN_BRUTE_ATTACK_RANGE * PIGLIN_BRUTE_ATTACK_RANGE
                {
                    st.angry_player_ticks = PIGLIN_BRUTE_ANGER_DURATION;
                    st.angry_mob = None;
                    st.angry_mob_ticks = 0;
                    self.ai.brain_broadcasts.push(BrainBroadcast::PiglinAngerPlayer {
                        position: Vector3::new(p.position.x, p.position.y, p.position.z),
                    });
                }
            }
        }
        enum BruteTarget {
            Player,
            Mob(BrainTarget),
        }
        let mut candidate: Option<BruteTarget> = None;
        // 1. `ANGRY_AT` : cible vivante à ≤ 16 blocs, ligne de vue ignorée.
        if st.angry_player_ticks > 0 {
            if player
                .filter(|p| {
                    self.distance_sq_to_player(p)
                        <= PIGLIN_BRUTE_ATTACK_RANGE * PIGLIN_BRUTE_ATTACK_RANGE
                })
                .is_some()
            {
                candidate = Some(BruteTarget::Player);
            }
        }
        if candidate.is_none() && st.angry_mob_ticks > 0 {
            if let Some(t) = st.angry_mob.filter(|t| {
                t.kind != MobKind::Ghast
                    && (t.position - self.position).magnitude2()
                        <= PIGLIN_BRUTE_ATTACK_RANGE * PIGLIN_BRUTE_ATTACK_RANGE
            }) {
                candidate = Some(BruteTarget::Mob(t));
            }
        }
        // 2. `NEAREST_VISIBLE_ATTACKABLE_PLAYER` filtré à 12 blocs.
        if candidate.is_none() {
            if let Some(p) = player.filter(|p| {
                self.distance_sq_to_player(p)
                    < PIGLIN_BRUTE_TARGET_RANGE * PIGLIN_BRUTE_TARGET_RANGE
                    && self.brain_can_see_player(world, p)
            }) {
                let _ = p;
                candidate = Some(BruteTarget::Player);
            }
        }
        // 3. `NEAREST_VISIBLE_NEMESIS` (Wither squelette / Wither).
        if candidate.is_none() {
            if let Some(t) = st.nemesis {
                candidate = Some(BruteTarget::Mob(t));
            }
        }
        // `StopAttackingIfTargetInvalid` : la cible courante doit rester
        // égale à `findNearestValidAttackTarget`.
        let current_mob_index = st.target_mob.map(|t| t.index);
        let has_current = st.target_player || current_mob_index.is_some();
        let current_valid = if has_current {
            match &candidate {
                Some(BruteTarget::Player) => st.target_player && player.is_some(),
                Some(BruteTarget::Mob(t)) => {
                    !st.target_player && current_mob_index == Some(t.index)
                }
                None => false,
            }
        } else {
            false
        };
        if has_current && !current_valid {
            st.target_player = false;
            st.target_mob = None;
            st.unreachable_ticks = 0;
        }
        let mut has_target = st.target_player || st.target_mob.is_some();
        if !has_target {
            match candidate {
                Some(BruteTarget::Player) => {
                    st.target_player = true;
                    st.target_mob = None;
                    st.unreachable_ticks = 0;
                    has_target = true;
                }
                Some(BruteTarget::Mob(t)) => {
                    st.target_mob = Some(t);
                    st.target_player = false;
                    st.unreachable_ticks = 0;
                    has_target = true;
                }
                None => {}
            }
        }
        if has_target && !st.aggressive {
            // `updateActivity` : changement d'activité → `playActivitySound`
            // (FIGHT → `entity.piglin_brute.angry`).
            self.pending_sounds.push("entity.piglin_brute.angry");
        }
        let was_aggressive = st.aggressive;
        st.aggressive = has_target;
        self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        self.ai.jump = false;
        if has_target {
            self.ai.active = Some(Goal::MeleeAttack);
            self.ai.walk_target = None;
            let target_is_player = st.target_player;
            let (target_pos, target_width, target_eye, target_vel, target_mob_index) =
                if target_is_player {
                    let Some(p) = player else {
                        self.piglin_brute = Some(st);
                        return None;
                    };
                    let pe = p.eye_position();
                    (
                        Vector3::new(p.position.x, p.position.y, p.position.z),
                        physics::PLAYER_WIDTH,
                        Vector3::new(pe.x, pe.y, pe.z),
                        p.velocity,
                        None,
                    )
                } else if let Some(t) = st.target_mob {
                    (
                        t.position,
                        t.width,
                        Self::brain_target_eye(&t),
                        t.velocity,
                        Some(t.index),
                    )
                } else {
                    self.piglin_brute = Some(st);
                    return None;
                };
            let visible = behaviors::has_line_of_sight(world, self.eye_position(), target_eye);
            if self.brain_in_melee_range(target_pos, target_width) {
                self.ai.nav.stop();
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                if self.ai.attack_cooldown <= 0 && visible {
                    let damage =
                        self.modified_attack_damage(self.piglin_brute_main_hand_damage());
                    self.ai.attack_cooldown = PIGLIN_BRUTE_MELEE_ATTACK_COOLDOWN;
                    st.unreachable_ticks = 0;
                    if target_is_player {
                        // `Mob.doHurtTarget` : `ATTACK_KNOCKBACK` = 0 pour le
                        // PiglinBrute (pas de recul imprimé, la hache en or
                        // d'app ne porte pas Knockback).
                        self.piglin_brute = Some(st);
                        return Some(damage);
                    } else if let Some(index) = target_mob_index {
                        self.ai.pending_mob_attack = Some(MobAttack {
                            target: index,
                            damage,
                            knockback: target_vel,
                            poison_ticks: 0,
                        });
                    }
                }
            } else {
                let speed = self.movement_speed();
                if self.brain_toward(world, target_pos, speed) {
                    st.unreachable_ticks = 0;
                } else {
                    st.unreachable_ticks += 1;
                }
                if st.unreachable_ticks >= BRAIN_UNREACHABLE_TIMEOUT {
                    st.target_mob = None;
                    st.target_player = false;
                    st.unreachable_ticks = 0;
                    self.ai.walk_target = None;
                    self.ai.nav.stop();
                }
            }
            self.piglin_brute = Some(st);
            return None;
        }
        // ── IDLE ────────────────────────────────────────────────────────────
        if was_aggressive {
            self.ai.walk_target = None;
            self.ai.nav.stop();
            st.walk_mult = 0.0;
        }
        self.ai.active = None;
        if self.ai.wander_pause > 0 {
            self.piglin_brute = Some(st);
            return None;
        }
        if self.ai.walk_target.is_none() {
            let pick = rand_int(&mut self.rng, 7);
            if pick == 6 {
                self.ai.wander_pause =
                    WANDER_PAUSE_MIN + rand_int(&mut self.rng, WANDER_PAUSE_SPAN as u32) as i32;
                self.piglin_brute = Some(st);
                return None;
            }
            let mut target: Option<Vector3<f32>> = None;
            if pick < 2 {
                // `StrollToPoi(HOME, 0.6F, 2, 100)` : rentre vers HOME.
                if let Some(home) = st.home {
                    let d2 = (home - self.position).magnitude2();
                    if d2 > PIGLIN_BRUTE_HOME_AROUND * PIGLIN_BRUTE_HOME_AROUND {
                        target = Some(home);
                    }
                }
            } else if pick < 4 {
                // `InteractWith(PIGLIN/PIGLIN_BRUTE, 8, 0.6F, 2)` : rejoint un
                // pair visible à ≤ 8 blocs (s'arrête à ~2 blocs).
                if let Some(peer) = st.interact_peer {
                    let d2 = (peer.position - self.position).magnitude2();
                    if d2 > 4.0 && self.brain_can_see_mob(&*world, &peer) {
                        target = Some(peer.position);
                    }
                }
            }
            if target.is_none() {
                target = behaviors::pick_random_target(
                    &*world,
                    self.position,
                    self.width(),
                    self.height(),
                    &mut self.rng,
                    WANDER_RANGE,
                    4.0,
                    7,
                    WANDER_TARGET_TRIES,
                    false,
                );
            }
            match target {
                Some(t) => {
                    self.ai.walk_target = Some(t);
                    self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                    st.walk_mult = 0.6;
                }
                None => {
                    self.ai.wander_pause = WANDER_PAUSE_MIN;
                    self.piglin_brute = Some(st);
                    return None;
                }
            }
        }
        if self.ai.walk_target.is_some() {
            let mult = if st.walk_mult > 0.0 {
                st.walk_mult
            } else {
                0.6
            };
            self.brain_walk_target_step(world, mult);
            if self.ai.walk_target.is_none() {
                st.walk_mult = 0.0;
            }
        } else {
            self.brain_idle_step(world, player, 0.6, true, WANDER_RANGE, 7);
            st.walk_mult = if self.ai.walk_target.is_some() {
                0.6
            } else {
                0.0
            };
        }
        self.piglin_brute = Some(st);
        None
    }

    /// `AbstractPiglin.finishConversion` + `PiglinBrute.playConvertedSound` :
    /// devient `ZombifiedPiglin`, nausée 200 ticks, son
    /// `entity.piglin_brute.converted_to_zombified`.
    fn finish_piglin_brute_conversion(&mut self) {
        self.pending_sounds
            .push("entity.piglin_brute.converted_to_zombified");
        self.kind = MobKind::ZombifiedPiglin;
        self.piglin_brute = None;
        self.ai.piglin_time_in_overworld = 0;
        self.ai.piglin_immune_to_zombification = false;
        self.ai.rebuild_goals_for(MobKind::ZombifiedPiglin);
        self.ai.walk_target = None;
        self.ai.attack_cooldown = 0;
        self.ai.can_break_doors = true;
        self.ai.anger_ticks = 0;
        self.ai.piglin_angry = false;
        self.ai.nav.stop();
        self.health = self.health.min(self.max_health());
        self.effects.add(ActiveEffect {
            id: "minecraft:nausea".to_string(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
    }

    // ── Enderman ────────────────────────────────────────────────────────────

    /// `EnderMan.isCreepy` (EnderMan.java:367-369) : l'enderman a une cible.
    /// Le moteur n'a pas de champ `target` unique ; l'état « creepy » Vanilla
    /// (`DATA_CREEPY` posé par `setTarget`, l. 112-126) correspond au regard
    /// aggro (5 ticks, l. 485-489) ou à la colère persistante.
    pub fn is_creepy(&self) -> bool {
        self.kind == MobKind::Enderman
            && (self.ai.stare_ticks >= ENDERMAN_AGGRO_TICKS || self.ai.anger_ticks > 0)
    }

    /// `NeutralMob.getPersistentAngerEndTime` : temps de jeu (ticks) auquel la
    /// colère expire. `game_time` est fourni par l'app (horloge du monde).
    pub fn persistent_anger_end_time(&self, game_time: i64) -> i64 {
        game_time + self.ai.anger_ticks as i64
    }

    /// `EnderMan.getCarriedBlock` (EnderMan.java:328-331).
    pub fn carried_block(&self) -> Option<u16> {
        self.ai.carried_block
    }

    /// `EnderMan.setCarriedBlock` (EnderMan.java:324-326).
    pub fn set_carried_block(&mut self, block: Option<u16>) {
        self.ai.carried_block = block.filter(|id| *id != BLOCK_AIR);
    }

    /// `EnderMan.requiresCustomPersistence` (EnderMan.java:379-381) : un
    /// enderman qui porte un bloc ne se désépawn pas.
    pub fn requires_custom_persistence(&self) -> bool {
        (self.kind == MobKind::Enderman && self.ai.carried_block.is_some())
            || self.java_uuid.is_some()
    }

    /// `EnderMan.setTarget(null)` (EnderMan.java:112-126) puis
    /// `customServerAiStep` (l. 238-243) : la téléportation au soleil efface
    /// la cible et la colère. Utilisé par [`Mob::enderman_sun_teleport_tick`].
    fn enderman_clear_target(&mut self) {
        self.ai.stare_ticks = 0;
        self.ai.anger_ticks = 0;
        self.ai.enderman_target_tick = 0;
    }

    /// `EnderMan.customServerAiStep` (EnderMan.java:237-247) : le jour, après
    /// `MIN_DEAGGRESSION_TIME` (600 ticks) sans nouvelle cible, si la lumière
    /// du ciel dépasse 0.5 et que `random.nextFloat() * 30 < (f - 0.4) * 2`,
    /// l'enderman perd sa cible et se téléporte. `f` est approché par la
    /// lumière du ciel (`skylight / 15`) ; `canSeeSky` exige un ciel dégagé.
    fn enderman_sun_teleport_tick(&mut self, world: &World) {
        if self.kind != MobKind::Enderman || !self.world_daytime {
            return;
        }
        if self.age_ticks < self.ai.enderman_target_tick + ENDERMAN_MIN_DEAGGRESSION_TIME {
            return;
        }
        let (x, y, z) = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        // `getLightLevelDependentMagicValue` : ciel plein → 1.0.
        let sky = (world.get_light_world(x, y, z) >> 4) as f32 / 15.0;
        if sky <= 0.5 {
            return;
        }
        if rand01(&mut self.rng) * ENDERMAN_SUN_TELEPORT_SCALE < (sky - 0.4) * 2.0 {
            self.enderman_clear_target();
            self.enderman_teleport(world, 1);
        }
    }

    /// `EnderMan.teleport()` (EnderMan.java:249-258) : destination aléatoire
    /// à ±32 blocs (X/Z et Y), jusqu'à `tries` tentatives (1 aléatoire,
    /// 64 pour un projectile — l. 348-352).
    fn enderman_teleport(&mut self, world: &World, tries: u8) -> bool {
        for _ in 0..tries {
            if let Some(dest) = behaviors::random_teleport_destination(
                world,
                self.position,
                self.width(),
                self.height(),
                &mut self.rng,
            ) {
                self.position = dest;
                self.ai.nav.stop();
                self.ai.enderman_teleported = true;
                return true;
            }
        }
        false
    }

    /// Événement de téléportation du tick (`entity.enderman.teleport` +
    /// particules `PORTAL`, EnderMan.java:285-288).
    pub fn take_enderman_teleported(&mut self) -> bool {
        std::mem::take(&mut self.ai.enderman_teleported)
    }

    /// Événement `entity.enderman.stare` (`EnderMan.playStareSound`, l.
    /// 158-166) : au plus une fois par 400 ticks, quand le regard aggro se
    /// pose ou que `DATA_CREEPY` est synchronisé.
    pub fn take_enderman_stare_sound(&mut self) -> bool {
        if self.kind != MobKind::Enderman || !self.is_creepy() {
            return false;
        }
        if self.age_ticks >= self.ai.enderman_last_stare_sound + ENDERMAN_STARE_SOUND_INTERVAL {
            self.ai.enderman_last_stare_sound = self.age_ticks;
            true
        } else {
            false
        }
    }

    /// `EnderMan.EndermanTakeBlockGoal` (EnderMan.java:544-579) : si aucun
    /// bloc n'est porté, 1 chance sur 10 par tick de ramasser un bloc
    /// `ENDERMAN_HOLDABLE` dans un rayon 4×3×4 et sans obstacle. La liste
    /// Vanilla `BlockTags.ENDERMAN_HOLDABLE` est approchée par les blocs
    /// naturels du registre moteur (herbe, terre, sable, gravier, argile,
    /// pierre, mousse, champignon, citrouille, cactus, tige de bambou…) —
    /// écart documenté : les variantes exotiques (boue, fleurs) sont absentes.
    fn enderman_take_block_can_use(&mut self) -> bool {
        // `EndermanTakeBlockGoal.canUse` (EnderMan.java:551-558) :
        // `nextInt(reducedTickDelay(20)) == 0` = 1/10 par tick de sélecteur.
        if self.kind != MobKind::Enderman
            || self.ai.carried_block.is_some()
            || !self.mob_griefing
        {
            return false;
        }
        rand_int(&mut self.rng, ENDERMAN_TAKE_BLOCK_DELAY) == 0
    }

    fn enderman_take_block_action(&mut self, world: &mut World) {
        let ox = self.position.x.floor() as i32;
        let oz = self.position.z.floor() as i32;
        let x = (self.position.x - 2.0 + rand01(&mut self.rng) * 4.0).floor() as i32;
        let y = (self.position.y + rand01(&mut self.rng) * 3.0).floor() as i32;
        let z = (self.position.z - 2.0 + rand01(&mut self.rng) * 4.0).floor() as i32;
        let state = world.get_state_world(x, y, z);
        let block = crate::world::block::block_of_state(state);
        if !is_enderman_holdable(block) {
            return;
        }
        // `level.clip` : le bloc doit être le premier longeant le segment
        // œil→centre ; approché par une ligne de vue dégagée
        // (`behaviors::has_line_of_sight`).
        let from = Vector3::new(
            ox as f32 + 0.5,
            self.position.y + self.height() * 0.85,
            oz as f32 + 0.5,
        );
        let to = Vector3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        if !behaviors::has_line_of_sight(world, from, to) {
            return;
        }
        world.set_block_world(x, y, z, BLOCK_AIR);
        self.ai.carried_block = Some(block);
    }

    /// `EnderMan.EndermanLeaveBlockGoal` (EnderMan.java:412-454) : si un bloc
    /// est porté, 1 chance sur 1000 par tick de le reposer dans un rayon
    /// 2×2×2, sur un sol plein non-air qui n'est pas de la bedrock.
    fn enderman_leave_block_can_use(&mut self) -> bool {
        // `EndermanLeaveBlockGoal.canUse` (EnderMan.java:419-426) :
        // `nextInt(reducedTickDelay(2000)) == 0` = 1/1000 par tick de sélecteur.
        if self.kind != MobKind::Enderman
            || self.ai.carried_block.is_none()
            || !self.mob_griefing
        {
            return false;
        }
        rand_int(&mut self.rng, ENDERMAN_LEAVE_BLOCK_DELAY) == 0
    }

    fn enderman_leave_block_action(&mut self, world: &mut World) {
        let x = (self.position.x - 1.0 + rand01(&mut self.rng) * 2.0).floor() as i32;
        let y = (self.position.y + rand01(&mut self.rng) * 2.0).floor() as i32;
        let z = (self.position.z - 1.0 + rand01(&mut self.rng) * 2.0).floor() as i32;
        let below = world.get_state_world(x, y - 1, z);
        let below_block = crate::world::block::block_of_state(below);
        let target = world.get_state_world(x, y, z);
        if crate::world::block::block_of_state(target) != BLOCK_AIR
            || below_block == BLOCK_AIR
            || crate::minecraft_data::block_name(below_block) == "minecraft:bedrock"
        {
            return;
        }
        // `BlockState.canSurvive` non modélisé : un bloc plein suffit.
        if crate::minecraft_data::collision_boxes(below_block)
            .map_or(true, |boxes| boxes.is_empty())
        {
            return;
        }
        let carried = self.ai.carried_block.take().unwrap_or(BLOCK_AIR);
        let state = crate::world::block::default_state(carried);
        world.set_state_world(x, y, z, state);
    }

    // ── Piglin ──────────────────────────────────────────────────────────────

    /// `PiglinAi.isWearingGold` (PiglinAi.java:550-559) : au moins une pièce
    /// d'armure en or. Équivalent de `isWearingSafeArmor` pour 1.20.1.
    pub fn is_wearing_gold(&self) -> bool {
        self.equipment.armor_slots().iter().any(|slot| {
            let name = crate::minecraft_data::item_name_by_id(slot.item_id() as u32)
                .unwrap_or("");
            is_gold_armor_name(name)
        })
    }

    /// `PiglinAi.isWearingSafeArmor` (nom de la consigne) : une armure en or
    /// rend le joueur non ciblable par les piglins non en colère.
    pub fn is_wearing_safe_armor(&self) -> bool {
        self.is_wearing_gold()
    }

    /// `PiglinAi.findNearestValidAttackTarget` (PiglinAi.java:403-428) :
    /// un joueur en armure d'or n'est pas une cible spontanée ; une colère
    /// existante (`ANGRY_AT`) passe outre. Les bébés n'attaquent pas. Une
    /// retraite devant un zombifié (`AVOID_TARGET`, `EraseMemoryIf`) et la
    /// position de passager suspendent le combat.
    pub fn piglin_can_target_player(&self) -> bool {
        self.kind == MobKind::Piglin
            && !self.baby
            && self.ai.riding.is_none()
            && self.ai.piglin_avoid_target.is_none()
            && (self.ai.piglin_angry
                || self.ai.anger_ticks > 0
                || !self.ai.piglin_player_wearing_gold)
    }

    /// `PiglinAi.canAdmire` (PiglinAi.java:457-459) : adulte, pas déjà en
    /// admiration, pas désactivé, et l'item est `BARTERING_ITEM`.
    pub fn piglin_can_admire(&self, item: &ItemStack) -> bool {
        self.kind == MobKind::Piglin
            && !self.baby
            && self.ai.piglin_admiring_disabled <= 0
            && self.ai.piglin_admiring_ticks <= 0
            && self.ai.piglin_offhand.is_none()
            && is_barter_currency(item)
    }

    /// `PiglinAi.mobInteract` (PiglinAi.java:444-455) puis
    /// `PiglinAi.stopHoldingOffHandItem` (l. 267-294) : le joueur tend un
    /// lingot d'or, le piglin l'admire 120 ticks, puis lâche la réponse de
    /// troc de `PIGLIN_BARTERING`. Retourne vrai si l'interaction a consommé
    /// un lingot (la pile fournie est décrémentée).
    pub fn piglin_interact(&mut self, held: &mut ItemStack) -> bool {
        if !self.piglin_can_admire(held) {
            return false;
        }
        if held.count == 0 {
            return false;
        }
        held.count -= 1;
        self.ai.piglin_offhand = Some(held.id);
        self.ai.piglin_admiring_ticks = PIGLIN_ADMIRE_DURATION;
        true
    }

    /// `PiglinAi.wasHurtBy` (PiglinAi.java:461-494), branche adulte : riposte
    /// (`maybeRetaliate`). Le joueur est ciblé 600 ticks s'il est à ≤ 16
    /// blocs ; l'armure en or n'empêche pas la riposte (contrairement au
    /// ciblage spontané).
    pub fn piglin_retaliate(&mut self, player_pos: Vector3<f32>) {
        if self.kind != MobKind::Piglin || self.baby {
            return;
        }
        if (player_pos - self.position).magnitude2()
            <= PIGLIN_PLAYER_ANGER_RANGE * PIGLIN_PLAYER_ANGER_RANGE
        {
            self.ai.piglin_angry = true;
            self.ai.anger_ticks = PIGLIN_ANGER_DURATION;
            // `setAngerTarget` remplace `ANGRY_AT` : la chasse au hoglin
            // (`ATTACK_TARGET`/`ANGRY_AT` sur le hoglin) s'arrête.
            self.ai.piglin_hunt_target = None;
        }
    }

    /// `PiglinAi.setAngerTarget` (PiglinAi.java:589-602) : pose `ANGRY_AT`
    /// pour 600 ticks et efface `ADMIRING_ITEM`/la danse. Un joueur en armure
    /// d'or n'est **pas** ciblé spontanément, mais reste ciblable s'il frappe.
    pub fn piglin_anger_at_player(&mut self) {
        if self.kind != MobKind::Piglin {
            return;
        }
        self.ai.piglin_angry = true;
        self.ai.anger_ticks = PIGLIN_ANGER_DURATION;
        self.ai.piglin_admiring_ticks = 0;
        self.ai.piglin_dancing = false;
        self.ai.piglin_celebration_ticks = 0;
        self.ai.piglin_hunt_target = None;
    }

    /// `PiglinAi.wantsToDance` (PiglinAi.java:344-350) : 10 % de chance de
    /// danser après la mort d'un hoglin, déterministe sur `game_time`.
    pub fn piglin_wants_to_dance(game_time: i64) -> bool {
        let mut seed = (game_time as u64 ^ (game_time as u64 >> 32)) as u32 | 1;
        rand01(&mut seed) < PIGLIN_DANCE_CHANCE
    }

    /// `PiglinAi.StartCelebratingIfTargetDead` : danse 300 ticks si la cible
    /// meurt et que `wantsToDance` est vrai ; joue `entity.piglin.celebrate`.
    pub fn piglin_start_celebration(&mut self, game_time: i64) -> bool {
        if self.kind != MobKind::Piglin || self.baby {
            return false;
        }
        if !Self::piglin_wants_to_dance(game_time) {
            return false;
        }
        self.ai.piglin_dancing = true;
        self.ai.piglin_celebration_ticks = PIGLIN_CELEBRATION_TIME;
        true
    }

    /// Tick des mémoires de piglin (`PiglinAi` : `ADMIRING_ITEM` 120 ticks puis
    /// `stopHoldingOffHandItem` → `getBarterResponseItems`, `HUNTED_RECENTLY`,
    /// `ATE_RECENTLY`, `AVOID_TARGET`/retraite devant un zombifié,
    /// zombification en 300 ticks hors dimension piglin-safe et repérage des
    /// blocs `PIGLIN_REPELLENTS`). Remplit [`AiState::pending_barter_drops`] ;
    /// l'app fait apparaître les items.
    fn piglin_tick(&mut self, world: &World) {
        if self.kind != MobKind::Piglin {
            return;
        }
        if self.ai.piglin_admiring_disabled > 0 {
            self.ai.piglin_admiring_disabled -= 1;
        }
        if self.ai.piglin_celebration_ticks > 0 {
            self.ai.piglin_celebration_ticks -= 1;
            if self.ai.piglin_celebration_ticks == 0 {
                self.ai.piglin_dancing = false;
            }
        }
        if self.ai.piglin_hunted_recently > 0 {
            self.ai.piglin_hunted_recently -= 1;
        }
        if self.ai.piglin_ate_recently > 0 {
            self.ai.piglin_ate_recently -= 1;
        }
        if self.ai.piglin_admiring_ticks > 0 {
            self.ai.piglin_admiring_ticks -= 1;
            if self.ai.piglin_admiring_ticks == 0 && self.ai.piglin_offhand.is_some() {
                // `stopHoldingOffHandItem(this, true)` : l'item est bien la
                // monnaie de troc → `throwItems(getBarterResponseItems)`,
                // sinon il est équipé ou rangé (PiglinAi.java:267-294).
                self.piglin_stop_holding_offhand(true);
            }
        }
        if self.ai.piglin_barter_pending {
            self.ai.piglin_barter_pending = false;
            let mut rng = self.rng;
            let drops = crate::minecraft_data::loot::roll(PIGLIN_BARTERING_TABLE, &mut rng);
            self.rng = rng;
            self.ai.pending_barter_drops.extend(drops);
        }
        // `PiglinAi.rememberIfHoglinWasKilled` : le hoglin chassé est mort
        // (constaté par `assign_piglin_context`, qui voit les autres entités).
        if self.ai.piglin_hunt_killed {
            self.ai.piglin_hunt_killed = false;
            self.ai.piglin_hunt_target = None;
            self.ai.piglin_hunted_recently = PIGLIN_HUNT_COOLDOWN_MIN
                + rand_int(&mut self.rng, PIGLIN_HUNT_COOLDOWN_SAMPLE as u32) as i32;
            // `StartCelebratingIfTargetDead` (300 ticks), 10 % pour un hoglin
            // (`wantsToDance`, PiglinAi.java:344-350). L'horloge du monde n'est
            // pas exposée au tick : `age_ticks` sert de graine déterministe.
            if self.piglin_start_celebration(self.age_ticks as i64) {
                self.pending_sounds.push("entity.piglin.celebrate");
            }
        }
        // `avoidZombified()` (PiglinAi.java:187-189) : `NEAREST_VISIBLE_ZOMBIFIED`
        // → `AVOID_TARGET` 5..7 s dès 6 blocs.
        let mut avoid_just_set = false;
        if let Some(z) = self.ai.piglin_nearest_zombified {
            let d2 = (z.position - self.position).magnitude2();
            if d2 <= PIGLIN_ZOMBIFIED_DISTANCE * PIGLIN_ZOMBIFIED_DISTANCE {
                let fresh = self.ai.piglin_avoid_target.map(|t| t.index) != Some(z.index);
                if fresh || self.ai.piglin_avoid_ticks <= 0 {
                    self.ai.piglin_avoid_target = Some(z);
                    self.ai.piglin_avoid_ticks = PIGLIN_AVOID_ZOMBIFIED_MIN
                        + rand_int(&mut self.rng, PIGLIN_AVOID_ZOMBIFIED_SAMPLE as u32) as i32;
                    avoid_just_set = true;
                    // `EraseMemoryIf(isNearZombified, ATTACK_TARGET)` (l. 144).
                    self.ai.piglin_hunt_target = None;
                    self.ai.piglin_angry = false;
                    self.ai.anger_ticks = 0;
                    self.ai.walk_target = None;
                    self.ai.nav.stop();
                    self.pending_sounds.push("entity.piglin.retreat");
                }
            }
        }
        if self.ai.piglin_avoid_ticks > 0 && !avoid_just_set {
            self.ai.piglin_avoid_ticks -= 1;
            if self.ai.piglin_avoid_ticks == 0 {
                self.ai.piglin_avoid_target = None;
            }
        }
        // `wantsToStopFleeing` (l. 649-664) : pour un zombifié, la fuite
        // s'arrête dès qu'il n'est plus le `NEAREST_VISIBLE_ZOMBIFIED`.
        if let Some(avoid) = self.ai.piglin_avoid_target {
            let still_nearest = self
                .ai
                .piglin_nearest_zombified
                .map(|z| z.index == avoid.index)
                .unwrap_or(false);
            if !still_nearest {
                self.ai.piglin_avoid_target = None;
                self.ai.piglin_avoid_ticks = 0;
            }
        }
        // `NEAREST_REPELLENT` (`PiglinSpecificSensor`, l. 106-116), senseur
        // tous les 20 ticks (`Sensor.DEFAULT_SCAN_RATE`).
        if self.ai.piglin_repellent_scan <= 0 {
            self.ai.piglin_nearest_repellent = find_nearest_piglin_repellent(world, self.position);
            self.ai.piglin_repellent_scan = 20;
        } else {
            self.ai.piglin_repellent_scan -= 1;
        }
        // `babySometimesRideBabyHoglin()` (l. 566-571) : tirage
        // `RIDE_START_INTERVAL` (10..40 s) tant que bébé sans monture.
        if self.baby && self.ai.riding.is_none() {
            if self.ai.piglin_ride_ticks > 0 {
                self.ai.piglin_ride_ticks -= 1;
                if self.ai.piglin_ride_ticks == 0 {
                    self.ai.piglin_ride_target = None;
                }
            } else if self.ai.piglin_ride_target.is_none() {
                if self.ai.piglin_ride_check > 0 {
                    self.ai.piglin_ride_check -= 1;
                }
                if self.ai.piglin_ride_check <= 0 {
                    self.ai.piglin_ride_check = PIGLIN_RIDE_START_MIN
                        + rand_int(&mut self.rng, PIGLIN_RIDE_START_SAMPLE as u32) as i32;
                    if let Some(hoglin) = self.ai.piglin_nearest_baby_hoglin {
                        self.ai.piglin_ride_target = Some(hoglin);
                        self.ai.piglin_ride_ticks = PIGLIN_RIDE_DURATION_MIN
                            + rand_int(&mut self.rng, PIGLIN_RIDE_DURATION_SAMPLE as u32) as i32;
                    }
                }
            }
        }
        // `AbstractPiglin.customServerAiStep` (l. 84-97) : 300 ticks hors
        // dimension piglin-safe (`dimensionType().piglinSafe()`), puis
        // `finishConversion` → ZombifiedPiglin + nausée 200 ticks.
        let piglin_safe = world.dimension == crate::world::gen::dimension::Dimension::Nether;
        if !piglin_safe && !self.ai.piglin_immune_to_zombification {
            self.ai.piglin_time_in_overworld += 1;
            if self.ai.piglin_time_in_overworld > PIGLIN_CONVERSION_TIME {
                self.finish_piglin_conversion();
            }
        } else {
            self.ai.piglin_time_in_overworld = 0;
        }
    }

    /// `AbstractPiglin.finishConversion` (l. 103-109) + `Piglin.finishConversion`
    /// (Piglin.java:264-268) : annule l'admiration, lâche la main secondaire et
    /// l'inventaire, remplace l'espèce par `ZombifiedPiglin` et applique
    /// `MobEffects.CONFUSION` 200 ticks. Les items lâchés passent par
    /// [`AiState::pending_barter_drops`] (ramassés par l'app).
    fn finish_piglin_conversion(&mut self) {
        self.pending_sounds
            .push("entity.piglin.converted_to_zombified");
        self.ai.piglin_admiring_ticks = 0;
        self.ai.piglin_barter_pending = false;
        self.ai.piglin_dancing = false;
        self.ai.piglin_celebration_ticks = 0;
        if let Some(id) = self.ai.piglin_offhand.take() {
            self.ai.pending_barter_drops.push(ItemStack::new_item(id, 1));
        }
        for stack in self.ai.piglin_inventory.drain(..) {
            if !stack.is_empty() {
                self.ai.pending_barter_drops.push(stack);
            }
        }
        self.ai.piglin_inventory = vec![ItemStack::EMPTY; PIGLIN_INVENTORY_SIZE];
        self.ai.piglin_time_in_overworld = 0;
        self.ai.piglin_hunt_target = None;
        self.ai.piglin_avoid_target = None;
        self.ai.piglin_ride_target = None;
        self.ai.piglin_hunt_broadcast = None;
        self.kind = MobKind::ZombifiedPiglin;
        self.ai.rebuild_goals_for(MobKind::ZombifiedPiglin);
        self.ai.can_break_doors = true;
        self.ai.anger_ticks = 0;
        self.health = self.max_health();
        self.effects.add(ActiveEffect {
            id: "minecraft:nausea".to_string(),
            amplifier: 0,
            duration: 200,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
    }

    /// Items de troc à faire apparaître ce tick (consommé par `app/mobs.rs`).
    pub fn take_pending_barter_drops(&mut self) -> Vec<ItemStack> {
        std::mem::take(&mut self.ai.pending_barter_drops)
    }

    /// Activités du Brain de piglin hors sélecteur de buts, dans l'ordre
    /// d'`updateActivity` (PiglinAi.java:191-210) : `AVOID` (zombifié) >
    /// chasse (IDLE) > monture de bébé (RIDE) > évitement du feu des âmes
    /// (IDLE). Retourne vrai si le déplacement du tick est pris en charge.
    ///
    /// Le Brain Vanilla fait tourner ces activités **en parallèle** du
    /// sélecteur ; le moteur n'exécute qu'un comportement moteur à la fois,
    /// d'où cette priorité explicite (documentée).
    fn piglin_activity_tick(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
    ) -> bool {
        if self.kind != MobKind::Piglin {
            return false;
        }
        // Une activité de Brain (fuite/chasse/monture) n'est pas un tir :
        // la tête suit le déplacement, pas le joueur (`update_head`).
        self.ai.ranged.engaged = false;
        // `AVOID` (initRetreatActivity, l. 157-159) : fuite à vitesse 1.0,
        // cible à l'opposé à 16±7 dès 12 blocs.
        if let Some(avoid) = self.ai.piglin_avoid_target {
            self.stop_crossbow();
            self.ai.crossbow_acquired = false;
            self.run_piglin_avoid(world, avoid.position);
            return true;
        }
        // `FIGHT` (joueur ciblable dans `FOLLOW_RANGE`) est prioritaire sur
        // l'activité IDLE qui porte la chasse (`updateActivity`, l. 194).
        let player_fight = player.is_some_and(|p| {
            self.piglin_can_target_player()
                && self.distance_sq_to_player(p)
                    <= ai::follow_range(MobKind::Piglin) * ai::follow_range(MobKind::Piglin)
        });
        // `StartHuntingHoglin` : lancement depuis IDLE, puis poursuite/mêlée.
        if self.ai.piglin_hunt_target.is_none()
            && !self.baby
            && !self.ai.piglin_cannot_hunt
            && self.ai.piglin_hunted_recently == 0
            && !self.ai.piglin_angry
            && !player_fight
            && self.ai.piglin_visible_adult_piglin_count == 0
        {
            if let Some(hoglin) = self.ai.piglin_nearest_huntable_hoglin {
                self.ai.piglin_hunt_target = Some(hoglin);
                self.ai.piglin_hunted_recently = PIGLIN_HUNT_COOLDOWN_MIN
                    + rand_int(&mut self.rng, PIGLIN_HUNT_COOLDOWN_SAMPLE as u32) as i32;
                self.ai.piglin_hunt_broadcast = Some(hoglin);
                self.ai.walk_target = None;
                self.ai.nav.stop();
                self.pending_sounds.push("entity.piglin.angry");
            }
        }
        if let Some(target) = self.ai.piglin_hunt_target {
            if !player_fight {
                self.stop_crossbow();
                self.ai.crossbow_acquired = false;
                self.run_piglin_hunt(world, target, difficulty);
                return true;
            }
            // `FIGHT` (joueur) passe avant l'activité IDLE de chasse
            // (`updateActivity`, l. 194) : le sélecteur générique prend la
            // main, la chasse reprendra à la fin du combat.
        }
        // `RIDE` (initRideHoglinActivity, l. 161-165) : `Mount.create(0.8F)`.
        if let Some(target) = self.ai.piglin_ride_target {
            if self.ai.riding.is_none() {
                self.stop_crossbow();
                self.ai.crossbow_acquired = false;
                self.run_piglin_ride(world, target);
                return true;
            }
        }
        // `avoidRepellent()` (l. 179-181) : `NEAREST_REPELLENT` à ≤ 8 blocs.
        if let Some(repellent) = self.ai.piglin_nearest_repellent {
            let d2 = (repellent - self.position).magnitude2();
            if d2 <= 64.0 && !player_fight && !self.ai.piglin_angry {
                self.stop_crossbow();
                self.ai.crossbow_acquired = false;
                self.run_piglin_avoid(world, repellent);
                return true;
            }
        }
        false
    }

    /// `SetWalkTargetAwayFrom.entity(..., 1.0F, 12, true)` : cible aléatoire à
    /// l'opposé (16±7, 10 essais), vitesse 1.0, ouverture de porte si le
    /// chemin est bloqué (`InteractWithDoor`).
    fn run_piglin_avoid(&mut self, world: &mut World, threat: Vector3<f32>) {
        if self.ai.walk_target.is_none() {
            let aquatic = self.is_aquatic();
            let target = (0..10).find_map(|_| {
                behaviors::pick_random_target_away(
                    world,
                    self.position,
                    threat,
                    self.width(),
                    self.height(),
                    &mut self.rng,
                    PIGLIN_AVOID_RANGE,
                    PIGLIN_AVOID_VERTICAL,
                    1,
                    aquatic,
                )
            });
            let Some(target) = target else { return };
            self.ai.walk_target = Some(target);
            self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
        }
        let Some(target) = self.ai.walk_target else {
            return;
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            self.ai.walk_target = None;
            self.ai.nav.stop();
            return;
        }
        let speed = self.movement_speed();
        if !self.follow_target(world, target, speed) {
            if self.can_open_doors() {
                self.try_open_door(world, target);
            }
            self.steer_directly(target, speed);
        }
    }

    /// `StartHuntingHoglin` (l. 9-31) : `setAngerTarget(hoglin)` puis mêlée
    /// `MeleeAttack.create(20)` (dégâts 5, recul 0.4). La cible est suivie par
    /// `assign_piglin_context` ; sa mort pose `HUNTED_RECENTLY`.
    fn run_piglin_hunt(&mut self, world: &mut World, target: PiglinTarget, _difficulty: i32) {
        let delta = target.position - self.position;
        self.yaw = yaw_between(self.position, target.position);
        let range = self.width() * 2.0;
        let reach_sq = range * range + target.width;
        if delta.magnitude2() <= reach_sq {
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
            self.ai.nav.stop();
            if self.ai.attack_cooldown <= 0 {
                self.ai.attack_cooldown = PIGLIN_MELEE_ATTACK_COOLDOWN;
                let knockback = projectile::knockback_velocity(
                    target.velocity,
                    target.on_ground,
                    MELEE_KNOCKBACK,
                    self.position.x - target.position.x,
                    self.position.z - target.position.z,
                );
                self.ai.pending_mob_attack = Some(MobAttack {
                    target: target.index,
                    damage: self.modified_attack_damage(PIGLIN_ATTACK_DAMAGE),
                    knockback,
                    poison_ticks: 0,
                });
            }
            return;
        }
        let speed = self.movement_speed();
        if !self.follow_target(world, target.position, speed) {
            if self.can_open_doors() {
                self.try_open_door(world, target.position);
            }
            self.steer_directly(target.position, speed);
        }
    }

    /// `Mount` (Mount.java:13-35) : rejoint le bébé hoglin à 0.8 puis monte à
    /// moins d'1 bloc (`startRiding`).
    fn run_piglin_ride(&mut self, world: &mut World, target: PiglinTarget) {
        let d2 = (target.position - self.position).magnitude2();
        if d2 <= 1.0 {
            self.ai.riding = Some(target.index);
            self.ai.walk_target = None;
            self.ai.nav.stop();
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
            return;
        }
        let speed = self.movement_speed() * PIGLIN_RIDE_SPEED;
        if !self.follow_target(world, target.position, speed) {
            if self.can_open_doors() {
                self.try_open_door(world, target.position);
            }
            self.steer_directly(target.position, speed);
        }
    }

    /// Tick d'un passager (cavalier de Ravager, bébé piglin sur un hoglin) :
    /// mémoires de piglin et tir à l'arbalète, sans IA de déplacement ni
    /// physique (la position est synchronisée par l'app sur le véhicule).
    pub fn tick_rider(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
    ) -> Option<f32> {
        self.age_ticks += 1;
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        if self.is_dead() {
            self.tick_death();
            return None;
        }
        self.tick_fire(world);
        self.tick_sun_burn(world);
        self.tick_mob_effects();
        self.effects.tick();
        self.sync_absorption_modifier();
        if self.health > self.max_health() {
            self.health = self.max_health();
        }
        self.piglin_tick(world);
        // `DismountOrSkipMounting.create(8, PiglinAi::wantsToStopRiding)` : le
        // bébé descend quand la monture grandit, meurt ou est blessée.
        if self.kind == MobKind::Piglin && self.ai.riding.is_some() {
            if self.ai.piglin_ride_ticks > 0 {
                self.ai.piglin_ride_ticks -= 1;
            }
            let stop = self.ai.piglin_ride_ticks <= 0
                || self.ai.piglin_ride_target.is_none()
                || self.ai.piglin_avoid_target.is_some()
                || self.ai.panic_ticks > 0;
            if stop {
                self.stop_riding();
            }
        }
        // Cavalier : arbalète uniquement (RangedCrossbowAttackGoal), le
        // Ravager garde son IA (`updateControlFlags` vrai pour un raider).
        if self.kind == MobKind::Pillager || self.holds_crossbow() {
            self.crossbow_attack_tick(world, player, difficulty, true);
        }
        self.update_head(player);
        None
    }

    /// `Entity.stopRiding` : détache le passager.
    pub fn stop_riding(&mut self) {
        self.ai.riding = None;
        self.ai.piglin_ride_ticks = 0;
        self.ai.piglin_ride_target = None;
        self.ai.nav.stop();
    }

    /// `Ravager.updateControlFlags` (Ravager.java:75-82) : les buts restent
    /// actifs tant que le premier passager est un raider (`RAIDERS`), sinon
    /// (`Mob` non-raider) ils sont coupés. Retourne vrai si l'IA du Ravager
    /// doit tourner ce tick.
    pub fn ravager_ai_enabled(&self) -> bool {
        match self.ai.ravager_rider {
            None => true,
            Some(index) => self.ai.ravager_rider_is_raider,
        }
    }

    /// Position du passager sur son véhicule :
    /// `vehicle.position + getPassengersRidingOffset + getMyRidingOffset`
    /// (Entity.java:1844). `vehicle` est l'index résolu par l'app.
    pub fn riding_position_on(vehicle_pos: Vector3<f32>, vehicle: &Mob, rider: &Mob) -> Vector3<f32> {
        let base = if vehicle.kind == MobKind::Ravager {
            RAVAGER_PASSENGERS_RIDING_OFFSET
        } else if vehicle.kind == MobKind::Hoglin {
            vehicle.height() - if vehicle.baby { 0.2 } else { 0.15 }
        } else {
            vehicle.height() * 0.75
        };
        // `AbstractPiglin.getMyRidingOffset` (l. 74-76) : -0.05 bébé,
        // -0.45 adulte ; les autres passagers (pillager) ont 0.
        let my = if rider.kind == MobKind::Piglin {
            if rider.baby { -0.05 } else { -0.45 }
        } else {
            0.0
        };
        Vector3::new(vehicle_pos.x, vehicle_pos.y + base + my, vehicle_pos.z)
    }

    /// Synchronise la position des passagers de mobs (`Entity.positionRider`,
    /// Entity.java:1841-1846) : `vehicle.position + getPassengersRidingOffset +
    /// getMyRidingOffset`. Un véhicule mort détache le passager. Fonction
    /// associée (pas de `&self`) pour être appelée avant/après la boucle des
    /// ticks dans `app::mobs`.
    pub fn sync_mob_riders(mobs: &mut [Mob]) {
        for i in 0..mobs.len() {
            let Some(v) = mobs[i].ai.riding else { continue };
            if !mobs[i].is_alive() || v >= mobs.len() || v == i {
                mobs[i].stop_riding();
                continue;
            }
            let (alive, vehicle_pos, vehicle_vel, vehicle_ground, rider_pos) = {
                let vehicle = &mobs[v];
                (
                    vehicle.is_alive(),
                    vehicle.position,
                    vehicle.velocity,
                    vehicle.on_ground,
                    Mob::riding_position_on(vehicle.position, vehicle, &mobs[i]),
                )
            };
            if !alive {
                mobs[i].stop_riding();
                mobs[i].position = vehicle_pos;
                mobs[i].velocity = Vector3::new(0.0, 0.0, 0.0);
                continue;
            }
            mobs[i].position = rider_pos;
            mobs[i].velocity = vehicle_vel;
            mobs[i].on_ground = vehicle_ground;
        }
    }

    /// Vrai si le mob tient une arbalète en main (`PiglinAi.hasCrossbow`,
    /// l. 705-707 ; `RangedCrossbowAttackGoal.isHoldingCrossbow`).
    pub fn holds_crossbow(&self) -> bool {
        let name = if self.equipment.main_hand.stack.item {
            crate::minecraft_data::item_name_by_id(self.equipment.main_hand.stack.id as u32)
                .unwrap_or("")
        } else {
            ""
        };
        name.strip_prefix("minecraft:").unwrap_or(name) == "crossbow"
    }

    /// Vrai si le mob tient un trident en main
    /// (`DrownedTridentAttackGoal.canUse` : `getMainHandItem().is(Items.TRIDENT)`).
    pub fn holds_trident(&self) -> bool {
        let name = if self.equipment.main_hand.stack.item {
            crate::minecraft_data::item_name_by_id(self.equipment.main_hand.stack.id as u32)
                .unwrap_or("")
        } else {
            ""
        };
        name.strip_prefix("minecraft:").unwrap_or(name) == "trident"
    }

    /// Remise à zéro de l'état arbalète (`CrossbowAttack.stop`,
    /// CrossbowAttack.java:53-60 : `setChargingCrossbow(false)` et
    /// `CrossbowItem.setCharged(false)`).
    fn stop_crossbow(&mut self) {
        self.ai.crossbow = CrossbowAttackState::default();
        self.ai.crossbow_see_time = 0;
        self.ai.ranged.engaged = false;
    }

    /// `CrossbowAttack` (piglin, CrossbowAttack.java:23-91) et
    /// `RangedCrossbowAttackGoal` (pillager, RangedCrossbowAttackGoal.java:49-140).
    ///
    /// Armement 25 ticks (`CrossbowItem.getChargeDuration`), pause
    /// `20 + nextInt(20)` puis tir à 1.6 de vitesse avec l'imprécision
    /// `14 − 4 × difficulté` (`CrossbowAttackMob.shootCrossbowProjectile`).
    /// Les monstres ont des flèches infinies (`Monster.getProjectile` renvoie
    /// `new ItemStack(Items.ARROW)` par défaut, Monster.java:120-128).
    ///
    /// `mounted` : le passager ne se déplace pas (position portée par le
    /// véhicule) mais tire.
    fn crossbow_attack_tick(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
        mounted: bool,
    ) -> bool {
        let valid_kind = matches!(self.kind, MobKind::Piglin | MobKind::Pillager);
        if !valid_kind || !self.holds_crossbow() {
            self.stop_crossbow();
            self.ai.crossbow_acquired = false;
            return false;
        }
        if self.kind == MobKind::Piglin
            && (!self.piglin_can_target_player() || self.ai.piglin_avoid_target.is_some())
        {
            self.stop_crossbow();
            self.ai.crossbow_acquired = false;
            return false;
        }
        // Écart documenté : les projectiles d'arbalète du moteur ne visent
        // qu'une cible `PlayerPhysics` (cf. `entity::projectile`) ; une cible
        // mob désignée par le `targetSelector` suspend l'arbalète.
        if self.ai.target.is_some_and(|id| !id.is_player()) {
            self.stop_crossbow();
            self.ai.crossbow_acquired = false;
            return false;
        }
        let Some(p) = player else {
            self.stop_crossbow();
            self.ai.crossbow_acquired = false;
            return false;
        };
        let target = Vector3::new(p.position.x, p.position.y, p.position.z);
        let d2 = self.distance_sq_to_player(p);
        let follow = ai::follow_range(self.kind);
        if d2 > follow * follow {
            self.stop_crossbow();
            self.ai.crossbow_acquired = false;
            return false;
        }
        let from_eye = self.eye_position();
        let to_eye = Vector3::new(
            p.position.x,
            p.position.y + physics::PLAYER_EYE_HEIGHT,
            p.position.z,
        );
        let visible = behaviors::has_line_of_sight(world, from_eye, to_eye);
        let radius_sq = PIGLIN_CROSSBOW_RANGE * PIGLIN_CROSSBOW_RANGE;
        // `NearestAttackableTargetGoal.mustSee` / `PiglinSpecificSensor` :
        // l'acquisition initiale exige la ligne de vue ; une cible déjà
        // acquise persiste (poursuite jusqu'à `StopAttackingIfTargetInvalid`).
        if !visible && !self.ai.crossbow_acquired {
            self.stop_crossbow();
            return false;
        }
        if visible {
            self.ai.crossbow_acquired = true;
        }
        // `LookControl.setLookAt(target, 30, 30)` : la tête suit la cible
        // pendant l'armement (`update_head` lit `ranged.engaged`).
        self.ai.ranged.engaged = true;

        if self.kind == MobKind::Pillager {
            // `seeTime` (l. 55-69) : +1 si vue, −1 sinon, remis à 0 au
            // changement d'état de visibilité.
            let was = self.ai.crossbow_see_time > 0;
            if visible != was {
                self.ai.crossbow_see_time = 0;
            }
            if visible {
                self.ai.crossbow_see_time += 1;
            } else {
                self.ai.crossbow_see_time -= 1;
            }
            let far = d2 > radius_sq || self.ai.crossbow_see_time < 5;
            if far && self.ai.crossbow.delay == 0 {
                if !mounted {
                    self.ai.crossbow_path_delay -= 1;
                    if self.ai.crossbow_path_delay <= 0 {
                        let speed = if self.ai.crossbow.state == CrossbowState::Uncharged {
                            self.movement_speed()
                        } else {
                            self.movement_speed() * 0.5
                        };
                        if !self.follow_target(world, target, speed) {
                            if self.can_open_doors() {
                                self.try_open_door(world, target);
                            }
                            self.steer_directly(target, speed);
                        }
                        self.ai.crossbow_path_delay =
                            20 + rand_int(&mut self.rng, 21) as i32;
                    }
                }
            } else {
                self.ai.crossbow_path_delay = 0;
                if !mounted {
                    self.ai.nav.stop();
                    self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                }
            }
        } else {
            // `CrossbowAttack.checkExtraStartConditions` : ligne de vue et
            // cible à ≤ 8 blocs (`isWithinAttackRange(..., 0)`).
            if !visible || d2 > radius_sq {
                self.stop_crossbow();
                if !mounted {
                    let speed = self.movement_speed();
                    if !self.follow_target(world, target, speed) {
                        if self.can_open_doors() {
                            self.try_open_door(world, target);
                        }
                        self.steer_directly(target, speed);
                    }
                }
                return true;
            }
            // `SetWalkTargetFromAttackTargetIfTargetOutOfReach(1.0)` : avance
            // tant que la cible n'est pas à ≤ 7 blocs (`buffer` 1).
            if !mounted {
                if d2 > (PIGLIN_CROSSBOW_RANGE - 1.0) * (PIGLIN_CROSSBOW_RANGE - 1.0) {
                    let speed = self.movement_speed();
                    if !self.follow_target(world, target, speed) {
                        if self.can_open_doors() {
                            self.try_open_door(world, target);
                        }
                        self.steer_directly(target, speed);
                    }
                } else {
                    self.ai.nav.stop();
                    self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                }
                // `BackUpIfTooClose.create(5, 0.75F)` : recule si < 5 blocs.
                if d2 < PIGLIN_BACKUP_DISTANCE * PIGLIN_BACKUP_DISTANCE {
                    let dir = Vector3::new(
                        self.position.x - target.x,
                        0.0,
                        self.position.z - target.z,
                    );
                    if dir.magnitude2() > 1.0e-6 {
                        let dir = dir.normalize();
                        let speed = self.movement_speed() * PIGLIN_BACKUP_SPEED;
                        self.ai.desired = Vector3::new(dir.x * speed, 0.0, dir.z * speed);
                        self.ai.nav.stop();
                    }
                }
            }
        }

        // Machine à états (`crossbowAttack`, CrossbowAttack.java:62-88).
        self.yaw = yaw_between(self.position, target);
        match self.ai.crossbow.state {
            CrossbowState::Uncharged => {
                self.ai.crossbow.state = CrossbowState::Charging;
                self.ai.crossbow.charge_ticks = 0;
            }
            CrossbowState::Charging => {
                self.ai.crossbow.charge_ticks += 1;
                let ticks = self.ai.crossbow.charge_ticks;
                if ticks == 5 {
                    // `onUseTick` (CrossbowItem.java:284-307) : son de début à
                    // 20 % de la charge (`volume 0.5`).
                    self.pending_mob_sounds.push(("item.crossbow.loading_start", 0.5));
                } else if ticks == 13 {
                    self.pending_mob_sounds.push(("item.crossbow.loading_middle", 0.5));
                }
                if ticks >= PIGLIN_CROSSBOW_CHARGE_TICKS {
                    self.ai.crossbow.state = CrossbowState::Charged;
                    self.ai.crossbow.delay = PIGLIN_CROSSBOW_DELAY_MIN
                        + rand_int(&mut self.rng, PIGLIN_CROSSBOW_DELAY_SAMPLE as u32) as i32;
                    self.pending_sounds.push("item.crossbow.loading_end");
                }
            }
            CrossbowState::Charged => {
                self.ai.crossbow.delay -= 1;
                if self.ai.crossbow.delay <= 0 {
                    self.ai.crossbow.state = CrossbowState::ReadyToAttack;
                }
            }
            CrossbowState::ReadyToAttack => {
                if visible {
                    let mut rng = self.rng;
                    let arrow = Projectile::crossbow_arrow_from_mob(self, p, difficulty, &mut rng);
                    self.rng = rng;
                    self.ai.pending_projectile = Some(arrow);
                    self.pending_sounds.push("item.crossbow.shoot");
                    self.ai.crossbow = CrossbowAttackState::default();
                    self.ai.crossbow_see_time = 0;
                }
            }
        }
        true
    }

    /// `PiglinAi.stopHoldingOffHandItem` (PiglinAi.java:267-294) : un adulte
    /// rend la monnaie de troc (`barter=true`), équipe ou range le reste ; un
    /// bébé équipe ou échange sa main. L'ancien item part dans les drops
    /// différés (équivalent `spawnAtLocation`/`throwItems`).
    fn piglin_stop_holding_offhand(&mut self, barter: bool) {
        let Some(id) = self.ai.piglin_offhand.take() else { return };
        let mut stack = ItemStack::new_item(id, 1);
        let currency = is_barter_currency(&stack);
        if self.baby {
            if !self.piglin_equip_item(&mut stack) {
                let main = self.equipment.main_hand.stack;
                if is_piglin_loved_item(&main) {
                    let remainder = self.piglin_add_to_inventory(main);
                    if !remainder.is_empty() {
                        self.ai.pending_barter_drops.push(remainder);
                    }
                } else if !main.is_empty() {
                    self.ai.pending_barter_drops.push(main);
                }
                self.equipment.main_hand.stack = stack;
            }
            return;
        }
        if currency {
            // `stopHoldingOffHandItem(this, false)` sur une monnaie de troc :
            // ni jetée (barter=false) ni équipée (`!flag` faux) — l'item est
            // simplement retiré (PiglinAi.java:270-279).
            if barter {
                self.ai.piglin_barter_pending = true;
            }
            return;
        }
        if !self.piglin_equip_item(&mut stack) {
            let remainder = self.piglin_add_to_inventory(stack);
            if !remainder.is_empty() {
                self.ai.pending_barter_drops.push(remainder);
            }
        }
    }

    /// `PiglinAi.wantsToPickup` (PiglinAi.java:352-373) : bébés ignorent le
    /// cuir, jamais les `PIGLIN_REPELLENTS`, l'or seulement si la main
    /// secondaire est libre, la nourriture si `ATE_RECENTLY` est absent, les
    /// objets aimés s'ils tiennent dans l'inventaire, le reste s'il améliore
    /// l'équipement. `Piglin.wantsToPickUp` ajoute `mobGriefing` et
    /// `canPickUpLoot` (Piglin.java:347-349).
    pub fn piglin_wants_to_pickup(&self, stack: &ItemStack) -> bool {
        if self.kind != MobKind::Piglin || stack.count == 0 || !self.mob_griefing {
            return false;
        }
        let name = stack_item_name(stack);
        if self.baby && is_ignored_by_piglin_babies(name) {
            return false;
        }
        if is_piglin_repellent_item_name(name) {
            return false;
        }
        if self.ai.piglin_admiring_disabled > 0
            && (self.ai.piglin_angry || self.ai.piglin_hunt_target.is_some())
        {
            return false;
        }
        let can_add = self.piglin_can_add_to_inventory(stack);
        if is_barter_currency(stack) {
            return !self.piglin_offhand_holds_loved();
        }
        if name.strip_prefix("minecraft:").unwrap_or(name) == "gold_nugget" {
            return can_add;
        }
        if is_piglin_food_name(name) {
            return self.ai.piglin_ate_recently == 0 && can_add;
        }
        if !is_piglin_loved_item(stack) {
            return self.piglin_can_replace_current_item(stack);
        }
        !self.piglin_offhand_holds_loved() && can_add
    }

    /// Vrai si la main secondaire tient un item `PIGLIN_LOVED`.
    fn piglin_offhand_holds_loved(&self) -> bool {
        self.ai
            .piglin_offhand
            .and_then(|id| crate::minecraft_data::item_name_by_id(id as u32))
            .is_some_and(is_piglin_loved_name)
    }

    /// `PiglinAi.pickUpItem` (PiglinAi.java:221-245) : un lingot d'or prend
    /// toute la pile, les autres items un seul exemplaire. L'or va en main
    /// secondaire (admiration 120 ticks), la nourriture est mangée
    /// (`ATE_RECENTLY` 200), le reste est équipé ou rangé dans les 8 slots ;
    /// le surplus est lâché (`putInInventory` → `throwItemsTowardRandomPos`).
    /// Retourne vrai si l'item a été pris (`stack.count` décrémenté).
    pub fn piglin_pick_up_item(&mut self, stack: &mut ItemStack) -> bool {
        if !self.piglin_wants_to_pickup(stack) {
            return false;
        }
        let name = stack_item_name(stack).to_string();
        let take = if name.strip_prefix("minecraft:").unwrap_or(&name) == "gold_nugget" {
            stack.count
        } else {
            1
        };
        if take == 0 {
            return false;
        }
        let picked = ItemStack {
            count: take,
            ..*stack
        };
        stack.count -= take;
        if is_piglin_loved_item(&picked) {
            if let Some(old) = self.ai.piglin_offhand.take() {
                self.ai.pending_barter_drops.push(ItemStack::new_item(old, 1));
            }
            self.ai.piglin_offhand = Some(picked.id);
            self.ai.piglin_admiring_ticks = PIGLIN_ADMIRE_DURATION;
            return true;
        }
        if is_piglin_food_name(&name) && self.ai.piglin_ate_recently == 0 {
            self.ai.piglin_ate_recently = PIGLIN_EAT_COOLDOWN;
            return true;
        }
        let mut picked = picked;
        if self.piglin_equip_item(&mut picked) {
            return true;
        }
        let remainder = self.piglin_add_to_inventory(picked);
        if !remainder.is_empty() {
            self.ai.pending_barter_drops.push(remainder);
        }
        true
    }

    /// `SimpleContainer.canAddItem` (8 slots, piles de 64).
    fn piglin_can_add_to_inventory(&self, stack: &ItemStack) -> bool {
        let max = stack.max_stack().max(1);
        self.ai.piglin_inventory.iter().any(|slot| {
            slot.is_empty()
                || (slot.same_kind(*stack) && slot.count < max)
        })
    }

    /// `SimpleContainer.addItem` : empile puis remplit les slots vides ;
    /// retourne le reliquat (jamais rangé).
    fn piglin_add_to_inventory(&mut self, mut stack: ItemStack) -> ItemStack {
        let max = stack.max_stack().max(1);
        for slot in self.ai.piglin_inventory.iter_mut() {
            if stack.is_empty() {
                break;
            }
            if slot.is_empty() {
                let moved = stack.count.min(max);
                *slot = ItemStack {
                    count: moved,
                    ..stack
                };
                stack.count -= moved;
            } else if slot.same_kind(stack) && slot.count < max {
                let moved = (max - slot.count).min(stack.count);
                slot.count += moved;
                stack.count -= moved;
            }
        }
        stack
    }

    /// `Piglin.canReplaceCurrentItem` (Piglin.java:351-371) : l'or et
    /// l'arbalète priment, un adulte ne remplace pas son arbalète par une
    /// arme de mêlée, puis comparaison de l'emplacement (`Mob.canReplaceCurrentItem`).
    pub fn piglin_can_replace_current_item(&self, stack: &ItemStack) -> bool {
        let new_name = stack_item_name(stack);
        let Some(slot) = equipment_slot_for_item(new_name) else {
            return false;
        };
        let old = self.equipment_slot(slot);
        if old.is_empty() {
            return true;
        }
        let old_name = stack_item_name(&old);
        let new_priority = is_piglin_loved_name(new_name) || is_crossbow_name(new_name);
        let old_priority = is_piglin_loved_name(old_name) || is_crossbow_name(old_name);
        if new_priority && !old_priority {
            return true;
        }
        if !new_priority && old_priority {
            return false;
        }
        if !self.baby
            && !is_crossbow_name(new_name)
            && is_crossbow_name(old_name)
        {
            return false;
        }
        if is_sword_name(new_name) {
            return sword_damage(new_name) > sword_damage(old_name);
        }
        if is_armor_name(new_name) {
            return armor_defense(new_name) > armor_defense(old_name);
        }
        false
    }

    /// `Mob.equipItemIfPossible` (Mob.java:551-579) : tente l'emplacement
    /// naturel puis la main pour une armure non remplaçable ; la pile est
    /// consommée (un seul exemplaire pour l'armure). L'ancien objet part dans
    /// les drops différés du tick.
    fn piglin_equip_item(&mut self, stack: &mut ItemStack) -> bool {
        let name = stack_item_name(stack);
        let Some(slot) = equipment_slot_for_item(name) else {
            return false;
        };
        let mut target = slot;
        let mut replace = self.equipment_slot(slot).is_empty()
            || self.piglin_can_replace_current_item(stack);
        if !replace && is_armor_name(name) {
            target = EquipmentSlot::MainHand;
            replace = self.equipment_slot(target).is_empty();
        }
        if !replace {
            return false;
        }
        let old = self.equipment_slot(target);
        if !old.is_empty() {
            self.ai.pending_barter_drops.push(old);
        }
        let taken = if is_armor_name(name) && stack.count > 1 {
            stack.count -= 1;
            ItemStack {
                count: 1,
                ..*stack
            }
        } else {
            let all = *stack;
            stack.count = 0;
            all
        };
        self.set_equipment_slot(target, taken);
        true
    }

    fn equipment_slot(&self, slot: EquipmentSlot) -> ItemStack {
        match slot {
            EquipmentSlot::MainHand => self.equipment.main_hand.stack,
            EquipmentSlot::OffHand => self.equipment.off_hand.stack,
            EquipmentSlot::Feet => self.equipment.feet.stack,
            EquipmentSlot::Legs => self.equipment.legs.stack,
            EquipmentSlot::Chest => self.equipment.chest.stack,
            EquipmentSlot::Head => self.equipment.head.stack,
        }
    }

    fn set_equipment_slot(&mut self, slot: EquipmentSlot, stack: ItemStack) {
        match slot {
            EquipmentSlot::MainHand => self.equipment.main_hand.stack = stack,
            EquipmentSlot::OffHand => self.equipment.off_hand.stack = stack,
            EquipmentSlot::Feet => self.equipment.feet.stack = stack,
            EquipmentSlot::Legs => self.equipment.legs.stack = stack,
            EquipmentSlot::Chest => self.equipment.chest.stack = stack,
            EquipmentSlot::Head => self.equipment.head.stack = stack,
        }
    }

    /// `Piglin.dropCustomDeathLoot` (Piglin.java:108-120) : `inventory`
    /// (`removeAllItems`) et main secondaire (`cancelAdmiring` via
    /// `finishConversion` seulement ; la mort ne lâche pas la main secondaire ?
    /// `dropCustomDeathLoot` ne l'inclut pas, mais `LivingEntity.dropEquipment`
    /// lâche les mains selon les chances). On retourne l'inventaire et la main
    /// secondaire pour que l'app les fasse tomber en items.
    pub fn take_piglin_death_drops(&mut self) -> Vec<ItemStack> {
        if self.kind != MobKind::Piglin {
            return Vec::new();
        }
        let mut out: Vec<ItemStack> = self
            .ai
            .piglin_inventory
            .drain(..)
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(id) = self.ai.piglin_offhand.take() {
            out.push(ItemStack::new_item(id, 1));
        }
        out
    }

    /// `PiglinAi.getSoundForCurrentActivity` (PiglinAi.java:513-535) : son
    /// de l'activité courante, ou `None` pour l'ambiance générique.
    pub fn piglin_activity_sound(&self) -> Option<&'static str> {
        if self.kind != MobKind::Piglin {
            return None;
        }
        // `PiglinAi.getSoundForActivity` (PiglinAi.java:519-535), dans l'ordre.
        if self.ai.anger_ticks > 0 || self.ai.piglin_angry {
            return Some("entity.piglin.angry");
        }
        if self.ai.piglin_time_in_overworld > 0 {
            return Some("entity.piglin.retreat");
        }
        if let Some(avoid) = self.ai.piglin_avoid_target {
            if (avoid.position - self.position).magnitude2()
                <= PIGLIN_AVOID_DISTANCE * PIGLIN_AVOID_DISTANCE
            {
                return Some("entity.piglin.retreat");
            }
        }
        if self.ai.piglin_admiring_ticks > 0 {
            return Some("entity.piglin.admiring_item");
        }
        if self.ai.piglin_dancing || self.ai.piglin_celebration_ticks > 0 {
            return Some("entity.piglin.celebrate");
        }
        if self.ai.piglin_player_holding_loved {
            return Some("entity.piglin.jealous");
        }
        if self.ai.piglin_nearest_repellent.is_some() {
            return Some("entity.piglin.retreat");
        }
        None
    }

    /// Écrit les **timers d'IA persistants Vanilla** dans un compound NBT :
    /// `AngerTime` (`NeutralMob.addAdditionalSaveData`, colère restante) et, pour
    /// le creeper, `Fuse` + `ignited` (`Creeper.addAdditionalSaveData`). Ces
    /// clés sont supprimées quand le timer est à zéro pour ne pas ressusciter un
    /// état périmé au rechargement.
    ///
    /// Les compteurs propres au moteur (`attack_cooldown`, `panic_ticks`,
    /// `stare_ticks`) ne sont pas exportés : Vanilla ne les sauvegarde pas non
    /// plus (le cooldown d'attaque est recalculé depuis `attackStrengthTicker`).
    pub fn write_goal_nbt(&self, nbt: &mut Tag) {
        // `Entity.addAdditionalSaveData` (Entity.java:1606-1608) : `NoGravity`
        // n'est écrit que s'il est vrai.
        if self.no_gravity {
            nbt.set("NoGravity", Tag::Byte(1));
        } else {
            nbt.remove("NoGravity");
        }
        // `Bat.addAdditionalSaveData` (Bat.java:189-192) : `BatFlags`.
        if let Some(bat) = self.bat.as_ref() {
            nbt.set("BatFlags", Tag::Byte(if bat.resting { 1 } else { 0 }));
        }
        if self.ai.anger_ticks > 0 {
            nbt.set("AngerTime", Tag::Int(self.ai.anger_ticks));
        } else {
            nbt.remove("AngerTime");
        }
        // `IronGolem.addAdditionalSaveData` (l. 132-136) : `PlayerCreated`
        // toujours écrit (`putBoolean` → octet).
        if self.kind == MobKind::IronGolem {
            nbt.set("PlayerCreated", Tag::Byte(self.is_player_created() as i8));
        }
        if self.kind == MobKind::Creeper {
            if self.ai.swell > 0 {
                nbt.set("Fuse", Tag::Short(self.ai.swell as i16));
                nbt.set("ignited", Tag::Byte((self.ai.swell_dir > 0) as i8));
            } else {
                nbt.remove("Fuse");
                nbt.remove("ignited");
            }
            // `Creeper.addAdditionalSaveData` (Creeper.java:96-105) :
            // `powered` n'est écrit que s'il est vrai ; `ExplosionRadius`
            // toujours.
            if self.powered {
                nbt.set("powered", Tag::Byte(1));
            } else {
                nbt.remove("powered");
            }
            nbt.set("ExplosionRadius", Tag::Byte(self.explosion_radius as i8));
        }
        // `Phantom.addAdditionalSaveData` (Phantom.java:157-163).
        if let Some(p) = self.phantom.as_ref() {
            nbt.set("AX", Tag::Int(p.anchor.x.floor() as i32));
            nbt.set("AY", Tag::Int(p.anchor.y.floor() as i32));
            nbt.set("AZ", Tag::Int(p.anchor.z.floor() as i32));
            nbt.set("Size", Tag::Int(p.size));
        }
        // `Bee.addAdditionalSaveData` (Bee.java:181-197) + colère persistante.
        if let Some(b) = self.bee.as_ref() {
            if let Some(hive) = b.hive_pos {
                nbt.set("HivePos", block_pos_tag(hive));
            } else {
                nbt.remove("HivePos");
            }
            if let Some(flower) = b.saved_flower_pos {
                nbt.set("FlowerPos", block_pos_tag(flower));
            } else {
                nbt.remove("FlowerPos");
            }
            nbt.set("HasNectar", Tag::Byte(b.has_nectar as i8));
            nbt.set("HasStung", Tag::Byte(b.has_stung as i8));
            nbt.set("TicksSincePollination", Tag::Int(b.ticks_without_nectar));
            nbt.set("CannotEnterHiveTicks", Tag::Int(b.stay_out_of_hive));
            nbt.set("CropsGrownSincePollination", Tag::Int(b.crops_grown));
        }
        if matches!(
            self.kind,
            MobKind::Zombie | MobKind::Husk | MobKind::ZombieVillager | MobKind::ZombifiedPiglin
        ) {
            nbt.set("CanBreakDoors", Tag::Byte(self.ai.can_break_doors as i8));
        }
        // `EnderMan.addAdditionalSaveData` (EnderMan.java:176-184) :
        // `carriedBlockState` (compound `Name`+`Properties`).
        if self.kind == MobKind::Enderman {
            if let Some(block) = self.ai.carried_block {
                let name = crate::minecraft_data::block_name(block);
                let name = if name.starts_with("minecraft:") {
                    name.to_string()
                } else {
                    format!("minecraft:{name}")
                };
                nbt.set(
                    "carriedBlockState",
                    Tag::Compound(vec![("Name".to_string(), Tag::String(name))]),
                );
            } else {
                nbt.remove("carriedBlockState");
            }
        }
        // `Zoglin.addAdditionalSaveData` (l. 213-220) : `IsBaby`.
        if self.kind == MobKind::Zoglin {
            if self.baby {
                nbt.set("IsBaby", Tag::Byte(1));
            } else {
                nbt.remove("IsBaby");
            }
        }
        // `Hoglin.addAdditionalSaveData` (l. 238-247) :
        // `IsImmuneToZombification`, `TimeInOverworld`, `CannotBeHunted`.
        if let Some(h) = self.hoglin.as_ref() {
            nbt.set("TimeInOverworld", Tag::Int(h.converting_time));
            if h.immune_to_zombification {
                nbt.set("IsImmuneToZombification", Tag::Byte(1));
            } else {
                nbt.remove("IsImmuneToZombification");
            }
            if h.cannot_be_hunted {
                nbt.set("CannotBeHunted", Tag::Byte(1));
            } else {
                nbt.remove("CannotBeHunted");
            }
        }
        // `Piglin.addAdditionalSaveData` (Piglin.java:83-94).
        if self.kind == MobKind::Piglin {
            if self.baby {
                nbt.set("IsBaby", Tag::Byte(1));
            } else {
                nbt.remove("IsBaby");
            }
            if self.ai.piglin_cannot_hunt {
                nbt.set("CannotHunt", Tag::Byte(1));
            } else {
                nbt.remove("CannotHunt");
            }
        }
        // `AbstractPiglin.addAdditionalSaveData` (l. 65-72) : commun à Piglin
        // et PiglinBrute.
        if matches!(self.kind, MobKind::Piglin | MobKind::PiglinBrute) {
            nbt.set(
                "TimeInOverworld",
                Tag::Int(self.ai.piglin_time_in_overworld),
            );
            if self.ai.piglin_immune_to_zombification {
                nbt.set("IsImmuneToZombification", Tag::Byte(1));
            } else {
                nbt.remove("IsImmuneToZombification");
            }
        }
    }

    /// Relit les timers écrits par [`Mob::write_goal_nbt`] (import Java ou mob
    /// natif d'un monde Java). `AngerTime` est borné à la fenêtre Vanilla
    /// (20-39 s) : un monde Java stocke un **temps absolu** qui peut dépasser
    /// largement cette fenêtre ; une valeur hors bornes est considérée comme un
    /// timer déjà expiré (0) plutôt que de rendre le mob agressif 39 s.
    pub fn apply_goal_nbt(&mut self, raw: &Tag) {
        // `Entity.readAdditionalSaveData` (Entity.java:1704).
        self.no_gravity = raw
            .get("NoGravity")
            .and_then(|t| t.as_i8())
            .map(|v| v != 0)
            .unwrap_or(false);
        // `Bat.readAdditionalSaveData` (Bat.java:183-186) : `BatFlags`.
        if let Some(bat) = self.bat.as_mut() {
            if let Some(flags) = raw.get("BatFlags").and_then(|t| t.as_i8()) {
                bat.resting = (flags & 1) != 0;
            }
        }
        if let Some(anger) = raw
            .get("AngerTime")
            .and_then(|t| t.as_i32().or_else(|| t.as_i16().map(i32::from)))
        {
            let max = ANGER_MIN_TICKS + ANGER_SPAN_TICKS as i32;
            self.ai.anger_ticks = if (1..=max).contains(&anger) { anger } else { 0 };
        }
        // `IronGolem.readAdditionalSaveData` (l. 138-142).
        if self.kind == MobKind::IronGolem {
            let created = raw
                .get("PlayerCreated")
                .and_then(|t| t.as_i8())
                .map(|v| v != 0)
                .unwrap_or(false);
            self.set_player_created(created);
        }
        if self.kind == MobKind::Creeper {
            if let Some(fuse) = raw.get("Fuse").and_then(|t| t.as_i16()) {
                self.ai.swell = (fuse as i32).clamp(0, CREEPER_MAX_SWELL);
                self.ai.swell_dir = if raw.get("ignited").and_then(|t| t.as_i8()).unwrap_or(0) != 0
                {
                    1
                } else {
                    -1
                };
            }
            // `Creeper.readAdditionalSaveData` (Creeper.java:107-122).
            self.powered = raw.get("powered").and_then(|t| t.as_i8()).unwrap_or(0) != 0;
            if let Some(radius) = raw
                .get("ExplosionRadius")
                .and_then(|t| t.as_i8().map(i32::from).or_else(|| t.as_i32()))
            {
                self.explosion_radius = (radius as f32).max(0.0);
            }
        }
        // `Phantom.readAdditionalSaveData` (Phantom.java:148-155).
        if let Some(p) = self.phantom.as_mut() {
            if raw.get("AX").is_some() {
                let x = raw.get("AX").and_then(|t| t.as_i32()).unwrap_or(0);
                let y = raw.get("AY").and_then(|t| t.as_i32()).unwrap_or(0);
                let z = raw.get("AZ").and_then(|t| t.as_i32()).unwrap_or(0);
                p.anchor = Vector3::new(x as f32, y as f32, z as f32);
                p.move_target = p.anchor;
            }
            if let Some(size) = raw.get("Size").and_then(|t| t.as_i32()) {
                p.size = size.clamp(0, 64);
            }
        }
        // `Bee.readAdditionalSaveData` (Bee.java:199-217).
        if let Some(b) = self.bee.as_mut() {
            b.hive_pos = read_block_pos_tag(raw.get("HivePos"));
            b.saved_flower_pos = read_block_pos_tag(raw.get("FlowerPos"));
            b.has_nectar = raw.get("HasNectar").and_then(|t| t.as_i8()).unwrap_or(0) != 0;
            b.has_stung = raw.get("HasStung").and_then(|t| t.as_i8()).unwrap_or(0) != 0;
            if let Some(v) = raw.get("TicksSincePollination").and_then(|t| t.as_i32()) {
                b.ticks_without_nectar = v.max(0);
            }
            if let Some(v) = raw.get("CannotEnterHiveTicks").and_then(|t| t.as_i32()) {
                b.stay_out_of_hive = v.max(0);
            }
            if let Some(v) = raw
                .get("CropsGrownSincePollination")
                .and_then(|t| t.as_i32())
            {
                b.crops_grown = v.max(0);
            }
        }
        if matches!(
            self.kind,
            MobKind::Zombie | MobKind::Husk | MobKind::ZombieVillager | MobKind::ZombifiedPiglin
        ) {
            if let Some(can_break) = raw.get("CanBreakDoors").and_then(|t| t.as_i8()) {
                self.ai.can_break_doors = can_break != 0;
            }
        }
        // `EnderMan.readAdditionalSaveData` (EnderMan.java:186-198).
        if self.kind == MobKind::Enderman {
            self.ai.carried_block = raw
                .get("carriedBlockState")
                .and_then(|t| t.get("Name"))
                .and_then(|t| t.as_str())
                .and_then(|name| {
                    crate::minecraft_data::id_by_name(
                        name.strip_prefix("minecraft:").unwrap_or(name),
                    )
                })
                .filter(|id| *id != BLOCK_AIR);
        }
        // `Zoglin.readAdditionalSaveData` (l. 222-227).
        if self.kind == MobKind::Zoglin {
            if let Some(is_baby) = raw.get("IsBaby").and_then(|t| t.as_i8()) {
                self.baby = is_baby != 0;
            }
        }
        // `Hoglin.readAdditionalSaveData` (l. 249-257).
        if let Some(h) = self.hoglin.as_mut() {
            h.immune_to_zombification = raw
                .get("IsImmuneToZombification")
                .and_then(|t| t.as_i8())
                .map(|v| v != 0)
                .unwrap_or(false);
            h.converting_time = raw
                .get("TimeInOverworld")
                .and_then(|t| t.as_i32())
                .unwrap_or(0)
                .max(0);
            h.cannot_be_hunted = raw
                .get("CannotBeHunted")
                .and_then(|t| t.as_i8())
                .map(|v| v != 0)
                .unwrap_or(false);
        }
        // `Piglin.readAdditionalSaveData` (Piglin.java:96-101).
        if self.kind == MobKind::Piglin {
            if let Some(is_baby) = raw.get("IsBaby").and_then(|t| t.as_i8()) {
                self.baby = is_baby != 0;
            }
            self.ai.piglin_cannot_hunt = raw
                .get("CannotHunt")
                .and_then(|t| t.as_i8())
                .map(|v| v != 0)
                .unwrap_or(false);
        }
        // `AbstractPiglin.readAdditionalSaveData` (l. 76-82).
        if matches!(self.kind, MobKind::Piglin | MobKind::PiglinBrute) {
            self.ai.piglin_time_in_overworld = raw
                .get("TimeInOverworld")
                .and_then(|t| t.as_i32())
                .unwrap_or(0)
                .max(0);
            self.ai.piglin_immune_to_zombification = raw
                .get("IsImmuneToZombification")
                .and_then(|t| t.as_i8())
                .map(|v| v != 0)
                .unwrap_or(false);
        }
    }

    /// Le mob tire-t-il à distance (`RangedAttackMob`) ?
    fn is_ranged_attacker(&self) -> bool {
        matches!(self.kind, MobKind::Skeleton | MobKind::Stray)
    }

    // ── Evoker (`Evoker.java` / `SpellcasterIllager.java`) ──────────────────

    /// Couleur du sort (`IllagerSpell.spellColor`, SpellcasterIllager.java:99-104).
    fn spell_color(spell: u8) -> (f32, f32, f32) {
        match spell {
            SPELL_SUMMON_VEX => (0.7, 0.7, 0.8),
            SPELL_FANGS => (0.4, 0.3, 0.35),
            SPELL_WOLOLO => (0.7, 0.5, 0.2),
            _ => (0.0, 0.0, 0.0),
        }
    }

    fn spell_color_packed(spell: u8) -> u32 {
        let (r, g, b) = Self::spell_color(spell);
        ((r * 255.0) as u32) << 16 | ((g * 255.0) as u32) << 8 | (b * 255.0) as u32
    }

    /// Automate de l'Evoker. Retourne `true` quand le mob est **immobilisé**
    /// ce tick (incantation en cours ou armement) : l'appelant saute le
    /// sélecteur générique.
    ///
    /// `SpellcasterIllager.customServerAiStep` (l. 68-74) décrémente
    /// `spellCastingTickCount` ; le `UseSpellGoal` (l. 171-190) arme puis
    /// exécute le sort. Le moteur ne pouvant faire tourner deux buts, tout est
    /// fait ici dans l'ordre Vanilla : armement → exécution → fin du compteur.
    fn tick_evoker(&mut self, world: &World, player: Option<&PlayerPhysics>) -> bool {
        let Some(mut st) = self.evoker else {
            return false;
        };
        // `customServerAiStep` : --spellCastingTickCount.
        if st.spell_ticks > 0 {
            st.spell_ticks -= 1;
        }
        let mut casting = st.spell_ticks > 0;
        // `SpellcasterUseSpellGoal.tick` (l. 183-189) : --attackWarmupDelay puis
        // `performSpellCasting()` à 0, son de sort (`getCastingSoundEvent`).
        if st.warmup > 0 {
            st.warmup -= 1;
            if st.warmup == 0 {
                let target = player.filter(|p| {
                    self.distance_to_player(p) <= ai::follow_range(self.kind)
                });
                match st.current_spell {
                    SPELL_FANGS => {
                        if let Some(p) = target {
                            self.perform_fangs_spell(world, p);
                            self.pending_sounds.push("entity.evoker.cast_spell");
                        }
                    }
                    SPELL_SUMMON_VEX => {
                        if target.is_some() {
                            self.perform_summon_spell();
                            self.pending_sounds.push("entity.evoker.cast_spell");
                        }
                    }
                    SPELL_WOLOLO => {
                        if let Some(sheep) = st.wololo_target {
                            self.pending_wololo_target = Some(sheep);
                            self.pending_sounds.push("entity.evoker.cast_spell");
                        }
                    }
                    _ => {}
                }
            }
        }
        casting |= st.warmup > 0;
        // `EvokerCastingSpellGoal` (priorité 1) : immobilise et regarde la
        // cible. Particules `ENTITY_EFFECT` aux deux épaules (l. 76-90).
        if casting {
            if rand01(&mut self.rng) < 1.0 {
                let rad = self.yaw.to_radians()
                    + (self.age_ticks as f32 * 0.6662).cos() * 0.25;
                let (c, s) = (rad.cos() * 0.6, rad.sin() * 0.6);
                let color = Self::spell_color_packed(st.current_spell);
                for dx in [-c, c] {
                    self.pending_particles.push(MobParticle {
                        kind: MobParticleKind::EntityEffect,
                        position: Vector3::new(
                            self.position.x + dx,
                            self.position.y + 1.8,
                            self.position.z + if dx < 0.0 { -s } else { s },
                        ),
                        color,
                    });
                }
            }
            self.evoker = Some(st);
            return true;
        }
        // Hors incantation : choisir un sort dans l'ordre des priorités
        // Vanilla (summon 4 > fangs 5 > wololo 6). `AvoidEntityGoal<Player>`
        // (priorité 2) garde la main si le joueur est à ≤ 8 blocs.
        let target_alive = player
            .map(|p| {
                self.distance_to_player(p) <= ai::follow_range(self.kind)
                    && self.distance_to_player(p) > ai::avoid_range(self.kind)
            })
            .unwrap_or(false);
        if target_alive {
            // `EvokerSummonSpellGoal.canUse` : `random.nextInt(8) + 1 > vexCount`.
            if self.age_ticks >= st.next_summon
                && rand_int(&mut self.rng, 8) as i32 + 1 > st.nearby_vex
            {
                st.current_spell = SPELL_SUMMON_VEX;
                st.warmup = SPELL_WARMUP_TICKS - 1;
                st.spell_ticks = EVOKER_SUMMON_CAST_TICKS - 1;
                st.next_summon = self.age_ticks + EVOKER_SUMMON_INTERVAL;
                self.pending_sounds.push("entity.evoker.prepare_summon");
                self.evoker = Some(st);
                return true;
            }
            // `EvokerAttackSpellGoal`.
            if self.age_ticks >= st.next_fangs {
                st.current_spell = SPELL_FANGS;
                st.warmup = SPELL_WARMUP_TICKS - 1;
                st.spell_ticks = EVOKER_FANGS_CAST_TICKS - 1;
                st.next_fangs = self.age_ticks + EVOKER_FANGS_INTERVAL;
                self.pending_sounds.push("entity.evoker.prepare_attack");
                self.evoker = Some(st);
                return true;
            }
        } else if self.mob_griefing
            && self.age_ticks >= st.next_wololo
            && st.wololo_target.is_some()
        {
            // `EvokerWololoSpellGoal` (priorité 6).
            st.current_spell = SPELL_WOLOLO;
            st.warmup = EVOKER_WOLOLO_WARMUP - 1;
            st.spell_ticks = EVOKER_WOLOLO_CAST_TICKS - 1;
            st.next_wololo = self.age_ticks + EVOKER_WOLOLO_INTERVAL;
            self.pending_sounds.push("entity.evoker.prepare_wololo");
            self.evoker = Some(st);
            return true;
        }
        self.evoker = Some(st);
        false
    }

    /// `EvokerAttackSpellGoal.performSpellCasting` (Evoker.java:144-197) :
    /// ligne de 16 crocs si la cible est loin, couronnes de 5+8 crocs à moins
    /// de 3 blocs (`distanceToSqr < 9`). Chaque croc cherche le sol solide
    /// sous `max(y)` (`createSpellEntity`, l. 169-197).
    fn perform_fangs_spell(&mut self, world: &World, target: &PlayerPhysics) {
        let tx = target.position.x;
        let tz = target.position.z;
        let d0 = target.position.y.min(self.position.y);
        let d1 = target.position.y.max(self.position.y) + 1.0;
        let f = (tz - self.position.z).atan2(tx - self.position.x);
        if self.distance_sq_to_player(target) < 9.0 {
            for i in 0..5 {
                let f1 = f + i as f32 * std::f32::consts::PI * 0.4;
                self.push_fang(
                    world,
                    self.position.x + f1.cos() * 1.5,
                    self.position.z + f1.sin() * 1.5,
                    d0,
                    d1,
                    f1,
                    0,
                );
            }
            for k in 0..8 {
                let f2 = f + k as f32 * std::f32::consts::PI * 2.0 / 8.0 + 1.256_637_1;
                self.push_fang(
                    world,
                    self.position.x + f2.cos() * 2.5,
                    self.position.z + f2.sin() * 2.5,
                    d0,
                    d1,
                    f2,
                    3,
                );
            }
        } else {
            for l in 0..16 {
                let d2 = 1.25 * (l + 1) as f32;
                let warmup = l;
                self.push_fang(
                    world,
                    self.position.x + f.cos() * d2,
                    self.position.z + f.sin() * d2,
                    d0,
                    d1,
                    f,
                    warmup,
                );
            }
        }
    }

    /// `Evoker.createSpellEntity` : cherche le premier bloc solide sous
    /// `floor(max(y))` ; ajoute la hauteur de sa forme si le bloc au-dessus
    /// n'est pas vide. Aucun croc si aucun sol jusqu'à `floor(min(y)) - 1`.
    #[allow(clippy::too_many_arguments)]
    fn push_fang(
        &mut self,
        world: &World,
        x: f32,
        z: f32,
        y_min: f32,
        y_max: f32,
        yaw: f32,
        warmup: i32,
    ) {
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        let mut by = y_max.floor() as i32;
        let stop = y_min.floor() as i32 - 1;
        while by >= stop {
            let below = world.get_state_world(bx, by - 1, bz);
            if !block_collision_boxes_for_state(below).is_empty() {
                let mut extra = 0.0f32;
                let here = world.get_state_world(bx, by, bz);
                let boxes = block_collision_boxes_for_state(here);
                if !boxes.is_empty() {
                    extra = boxes
                        .iter()
                        .map(|b| b[4])
                        .fold(0.0f32, f32::max);
                }
                self.pending_fangs.push(FangSpawn {
                    position: Vector3::new(x, by as f32 + extra, z),
                    yaw,
                    warmup,
                });
                return;
            }
            by -= 1;
        }
    }

    /// `EvokerSummonSpellGoal.performSpellCasting` (Evoker.java:239-255) :
    /// 3 Vex à `(-2..=2, +1, -2..=2)`, vie `20 × (30 + rand(90))`.
    fn perform_summon_spell(&mut self) {
        for _ in 0..EVOKER_SUMMON_COUNT {
            let dx = rand_int(&mut self.rng, 5) as i32 - 2;
            let dz = rand_int(&mut self.rng, 5) as i32 - 2;
            let life = 20 * (30 + rand_int(&mut self.rng, 90) as i32);
            self.pending_summons.push(SummonSpawn {
                kind: MobKind::Vex,
                position: Vector3::new(
                    self.position.x.floor() + dx as f32 + 0.5,
                    self.position.y.floor() + 1.0,
                    self.position.z.floor() + dz as f32 + 0.5,
                ),
                life_ticks: life,
            });
        }
    }

    // ── Vex (`Vex.java`) ───────────────────────────────────────────────────

    /// Tick du Vex : `Vex.tick` (`setNoGravity(true)`, famine 1 dégât / 20
    /// ticks), charge vers la cible (`VexChargeAttackGoal`) et errance autour
    /// de `boundOrigin` (`VexRandomMoveGoal`, 3 essais de bloc vide).
    /// `VexMoveControl` : accélération `speedModifier × 0.05` vers la position
    /// voulue, `× 0.5` au contact, yaw aligné sur la vitesse ou la cible.
    /// Retourne les dégâts infligés au joueur ce tick (4).
    fn tick_vex(&mut self, world: &World, player: Option<&PlayerPhysics>) -> Option<f32> {
        let Some(mut st) = self.vex.take() else {
            return None;
        };
        // `Vex.tick` (Vex.java:77-86) : `setNoGravity(true)` après `super.tick`.
        self.no_gravity = true;
        // `Vex.tick` (l. 82-85) : famine périodique.
        if st.limited_life {
            st.life_ticks -= 1;
            if st.life_ticks <= 0 {
                st.life_ticks = VEX_STARVE_PERIOD;
                self.hurt(1.0);
            }
        }
        let target = player.map(|p| {
            (
                Vector3::new(p.position.x, p.position.y, p.position.z),
                Vector3::new(
                    p.position.x,
                    p.position.y + crate::physics::PLAYER_EYE_HEIGHT,
                    p.position.z,
                ),
            )
        });
        let mut damage = None;
        // `VexChargeAttackGoal.canUse` (l. 221-227) : cible à `d² > 4`, pas de
        // destination voulue, 1 chance sur `reducedTickDelay(7)` = 4.
        if let Some((target, eye)) = target {
            let d2 = (target - self.position).magnitude2();
            if !st.charging
                && st.wanted.is_none()
                && d2 > VEX_CHARGE_MIN_SQ
                && rand_int(&mut self.rng, VEX_CHARGE_DELAY) == 0
            {
                st.charging = true;
                st.wanted = Some(eye);
                st.wanted_speed_modifier = 1.0;
                self.pending_sounds.push("entity.vex.charge");
            }
            // `tick` (l. 253-268) : contact → coup, sinon cap sur les yeux à
            // moins de 3 blocs (`d² < 9`).
            if st.charging {
                let pa = player.unwrap();
                if self.aabb().intersects(&pa.aabb()) {
                    st.charging = false;
                    self.ai.pending_knockback = Some(projectile::knockback_velocity(
                        pa.velocity,
                        pa.on_ground,
                        MELEE_KNOCKBACK,
                        self.position.x - pa.position.x,
                        self.position.z - pa.position.z,
                    ));
                    damage = Some(VEX_ATTACK_DAMAGE);
                } else if d2 < VEX_CHARGE_UPDATE_SQ {
                    st.wanted = Some(eye);
                    st.wanted_speed_modifier = 1.0;
                }
            }
        } else if st.charging {
            st.charging = false;
        }
        // `VexRandomMoveGoal` (Vex.java:318-349) : `canUse` = pas de
        // destination voulue et `nextInt(reducedTickDelay(7)) == 0` ; `tick`
        // essaie 3 positions autour de l'origine liée (±7, ±5, ±7) et retient
        // la première vide avec `speedModifier = 0.25`.
        if st.wanted.is_none() && rand_int(&mut self.rng, VEX_CHARGE_DELAY) == 0 {
            let origin = st.bound_origin.unwrap_or(self.position);
            let ox0 = origin.x.floor() as i32;
            let oy0 = origin.y.floor() as i32;
            let oz0 = origin.z.floor() as i32;
            for _ in 0..3 {
                let ox = rand_int(&mut self.rng, 15) as i32 - 7;
                let oy = rand_int(&mut self.rng, 11) as i32 - 5;
                let oz = rand_int(&mut self.rng, 15) as i32 - 7;
                let bx = ox0 + ox;
                let by = oy0 + oy;
                let bz = oz0 + oz;
                if world.get_block_world(bx, by, bz) == BLOCK_AIR {
                    st.wanted = Some(Vector3::new(
                        bx as f32 + 0.5,
                        by as f32 + 0.5,
                        bz as f32 + 0.5,
                    ));
                    st.wanted_speed_modifier = VEX_RANDOM_FLY_SPEED_MODIFIER;
                    break;
                }
            }
        }
        // `VexMoveControl.tick` (Vex.java:293-315) : accélération
        // `speedModifier × 0.05` vers la position voulue ; au contact
        // (`d < taille moyenne de l'AABB = (2×largeur + hauteur) / 3`),
        // `operation = WAIT` et vitesse × 0.5 ; traînée 0.91 horizontale /
        // 0.98 verticale (`LivingEntity.travel`, sans gravité). Le résultat est
        // appliqué par `apply_vex_flight` (noPhysics) via `ai.desired`.
        let mut v = Vector3::new(
            self.velocity.x * VEX_FLY_DRAG,
            self.velocity.y * 0.98,
            self.velocity.z * VEX_FLY_DRAG,
        );
        if let Some(wanted) = st.wanted {
            let delta = wanted - self.position;
            let d = delta.magnitude();
            let size = (self.width() * 2.0 + self.height()) / 3.0;
            if d < size {
                st.wanted = None;
                v *= 0.5;
            } else if d > 1.0e-4 {
                let accel = st.wanted_speed_modifier * VEX_FLY_ACCEL;
                v += delta / d * accel;
                if target.is_none() {
                    // `VexMoveControl` sans cible : yaw sur la vitesse
                    // (convention moteur = atan2(z, x)).
                    self.yaw = v.z.atan2(v.x).to_degrees().rem_euclid(360.0);
                }
            }
        }
        self.ai.desired = v;
        if let Some((target, _)) = target {
            // `VexMoveControl` avec cible : yaw vers la cible.
            self.yaw = yaw_between(self.position, target);
        }
        self.vex = Some(st);
        damage
    }

    /// `Ravager.blockedByShield` (Ravager.java:200-214) : appelé quand un
    /// bouclier annule son coup. 50 % → étourdi 40 ticks (+ son), sinon
    /// `strongKnockback` du bloqueur. `hurtMarked` est à la charge de l'app.
    pub fn ravager_blocked_by_shield(&mut self, player_pos: Vector3<f32>) -> RavagerBlocked {
        let Some(mut st) = self.ravager else {
            return RavagerBlocked::None;
        };
        if st.roar_ticks != 0 {
            self.ravager = Some(st);
            return RavagerBlocked::None;
        }
        if rand01(&mut self.rng) < 0.5 {
            st.stun_ticks = RAVAGER_STUN_TICKS;
            self.pending_sounds.push("entity.ravager.stunned");
            self.ravager = Some(st);
            RavagerBlocked::Stunned
        } else {
            self.ravager = Some(st);
            let dx = player_pos.x - self.position.x;
            let dz = player_pos.z - self.position.z;
            let d2 = (dx * dx + dz * dz).max(0.001);
            RavagerBlocked::Knockback(Vector3::new(dx / d2 * 4.0, 0.2, dz / d2 * 4.0))
        }
    }



    /// `Blaze.BlazeAttackGoal.tick` (Blaze.java:113-185) : cadence en deux
    /// temps (60 ticks d'armement, 4 salves espacées de 6 ticks, repos 100),
    /// mêlée à moins de 2 blocs, poursuite tant que la cible est visible ou
    /// depuis moins de 5 ticks. Retourne `(engagé, dégâts de mêlée)` ; non
    /// engagé laisse le sélecteur générique (errance/regard) s'exécuter.
    fn tick_blaze(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
    ) -> (bool, Option<f32>) {
        let Some(p) = player else {
            self.stop_blaze();
            return (false, None);
        };
        let follow = ai::follow_range(self.kind);
        let d2 = self.distance_sq_to_player(p);
        if d2 > follow * follow {
            self.stop_blaze();
            return (false, None);
        }
        let target = Vector3::new(p.position.x, p.position.y, p.position.z);
        let los = behaviors::has_line_of_sight(
            world,
            self.eye_position(),
            Vector3::new(
                p.position.x,
                p.position.y + crate::physics::PLAYER_EYE_HEIGHT,
                p.position.z,
            ),
        );
        if los {
            self.ai.blaze_last_seen = 0;
        } else {
            self.ai.blaze_last_seen += 1;
        }
        self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        self.ai.jump = false;
        self.ai.blaze_attack_time -= 1;
        self.ai.ranged.engaged = true;
        let mut melee = None;
        if d2 < BLAZE_MELEE_RANGE_SQ {
            if los {
                self.yaw = yaw_between(self.position, target);
                if self.ai.blaze_attack_time <= 0 {
                    self.ai.blaze_attack_time = 20;
                    let knockback = projectile::knockback_velocity(
                        p.velocity,
                        p.on_ground,
                        0.4,
                        self.position.x - p.position.x,
                        self.position.z - p.position.z,
                    );
                    self.ai.pending_knockback = Some(knockback);
                    melee = Some(self.modified_attack_damage(BLAZE_ATTACK_DAMAGE));
                }
                let speed = self.movement_speed();
                if !self.follow_target(world, target, speed) {
                    self.steer_directly(target, speed);
                }
            }
            return (true, melee);
        }
        if d2 < follow * follow && los {
            self.ai.nav.stop();
            if self.ai.blaze_attack_time <= 0 {
                self.ai.blaze_step += 1;
                if self.ai.blaze_step == 1 {
                    self.ai.blaze_attack_time = 60;
                    self.ai.blaze_charged = true;
                } else if self.ai.blaze_step <= 4 {
                    self.ai.blaze_attack_time = 6;
                } else {
                    self.ai.blaze_attack_time = 100;
                    self.ai.blaze_step = 0;
                    self.ai.blaze_charged = false;
                }
                if self.ai.blaze_step > 1 {
                    let dx = p.position.x - self.position.x;
                    let dy = (p.position.y + p.player_height() * 0.5)
                        - (self.position.y + self.height() * 0.5);
                    let dz = p.position.z - self.position.z;
                    let spread = d2.sqrt().sqrt() * 0.5;
                    let mut rng = self.rng;
                    let tx = projectile::triangle(
                        &mut rng,
                        dx,
                        BLAZE_FIREBALL_DEVIATION * spread,
                    );
                    let tz = projectile::triangle(
                        &mut rng,
                        dz,
                        BLAZE_FIREBALL_DEVIATION * spread,
                    );
                    let mut fireball = Projectile::small_fireball_from_mob(
                        self.position,
                        tx,
                        dy,
                        tz,
                        &mut rng,
                    );
                    let start = Vector3::new(
                        self.position.x,
                        self.position.y + self.height() * 0.5 + 0.5,
                        self.position.z,
                    );
                    fireball.position = start;
                    fireball.prev_position = start;
                    self.rng = rng;
                    self.ai.pending_projectile = Some(fireball);
                    self.pending_sounds.push("entity.blaze.shoot");
                }
            }
            self.yaw = yaw_between(self.position, target);
        } else if self.ai.blaze_last_seen < 5 {
            let speed = self.movement_speed();
            if !self.follow_target(world, target, speed) {
                self.steer_directly(target, speed);
            }
        } else {
            self.ai.nav.stop();
        }
        (true, melee)
    }

    fn stop_blaze(&mut self) {
        self.ai.blaze_step = 0;
        self.ai.blaze_attack_time = 0;
        self.ai.blaze_last_seen = 0;
        self.ai.blaze_charged = false;
        self.ai.ranged.engaged = false;
    }

    /// Tick du Ghast (`Ghast.java`) : `RandomFloatAroundGoal` (cible ±16,
    /// re-tirée si à moins de 1 bloc ou au-delà de 60), `GhastMoveControl`
    /// (toutes les `floatDuration` 2..6 ticks : impulsion `0.1` vers la cible
    /// si `canReach`, sinon `WAIT`), `GhastLookGoal` (lacet vers la cible à
    /// `d² < 4096`, sinon aligné sur la vitesse) et `GhastShootFireballGoal`
    /// (charge 20 ticks, avertissement à 10, tir `LargeFireball` à 4 blocs
    /// devant, recharge 40 ticks). La vitesse est modifiée directement
    /// (`deltaMovement`) puis `FlyingMob.travel` applique la friction 0.91.
    fn tick_ghast(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
    ) -> Option<f32> {
        let target_player = player.filter(|p| {
            (p.position.y - self.position.y).abs() <= GHAST_TARGET_Y_RANGE
                && self.distance_to_player(p) <= ai::follow_range(self.kind)
        });
        // `RandomFloatAroundGoal.canUse` : pas de destination, arrivée < 1 ou
        // destination > 60 blocs.
        let need_new = match self.ai.ghast_wander {
            None => true,
            Some(w) => {
                let d2 = (w - self.position).magnitude2();
                d2 < 1.0 || d2 > 3600.0
            }
        };
        if need_new {
            let off = |rng: &mut u32| (rand01(rng) * 2.0 - 1.0) * 16.0;
            self.ai.ghast_wander = Some(Vector3::new(
                self.position.x + off(&mut self.rng),
                self.position.y + off(&mut self.rng),
                self.position.z + off(&mut self.rng),
            ));
        }
        // `GhastMoveControl.tick` (Ghast.java:184-200). `floatDuration-- <= 0`
        // puis `floatDuration += nextInt(5) + 2` (même ordre de décrément que
        // Java : 0 initial → 1..5 après le premier tick).
        self.ai.ghast_move_delay -= 1;
        if self.ai.ghast_move_delay <= 0 {
            self.ai.ghast_move_delay += 2 + rand_int(&mut self.rng, 5) as i32;
            if let Some(w) = self.ai.ghast_wander {
                let delta = w - self.position;
                let dist = delta.magnitude();
                let dir = if dist > 1.0e-4 {
                    delta / dist
                } else {
                    Vector3::new(0.0, 0.0, 0.0)
                };
                if super::pathfinding::can_reach_direction(
                    world,
                    &self.aabb(),
                    dir,
                    dist.ceil() as i32,
                ) {
                    self.velocity += dir * 0.1;
                } else {
                    // `operation = WAIT` : nouvelle cible au prochain tick.
                    self.ai.ghast_wander = None;
                }
            }
        }
        let mut charge = self.ai.ghast_charge;
        if let Some(p) = target_player {
            let d2 = self.distance_sq_to_player(p);
            let target = Vector3::new(p.position.x, p.position.y, p.position.z);
            let has_los = behaviors::has_line_of_sight(
                world,
                self.eye_position(),
                Vector3::new(
                    p.position.x,
                    p.position.y + crate::physics::PLAYER_EYE_HEIGHT,
                    p.position.z,
                ),
            );
            if d2 < GHAST_FIREBALL_RANGE_SQ && has_los {
                charge += 1;
                if charge == GHAST_WARN_TICKS {
                    self.pending_sounds.push("entity.ghast.warn");
                }
                if charge == GHAST_CHARGE_TICKS {
                    let dx = p.position.x - self.position.x;
                    let dz = p.position.z - self.position.z;
                    let len = (dx * dx + dz * dz).sqrt();
                    let (vx, vz) = if len > 1e-6 {
                        (dx / len, dz / len)
                    } else {
                        (1.0, 0.0)
                    };
                    let half = self.height() * 0.5 + 0.5;
                    let tx = p.position.x - (self.position.x + vx * 4.0);
                    let ty = (p.position.y + p.player_height() * 0.5)
                        - (self.position.y + half);
                    let tz = p.position.z - (self.position.z + vz * 4.0);
                    let mut rng = self.rng;
                    let mut fireball = Projectile::large_fireball_from_mob(
                        self.position,
                        tx,
                        ty,
                        tz,
                        GHAST_EXPLOSION_POWER,
                        &mut rng,
                    );
                    let start = Vector3::new(
                        self.position.x + vx * 4.0,
                        self.position.y + half,
                        self.position.z + vz * 4.0,
                    );
                    fireball.position = start;
                    fireball.prev_position = start;
                    self.rng = rng;
                    self.ai.pending_projectile = Some(fireball);
                    self.pending_sounds.push("entity.ghast.shoot");
                    charge = -GHAST_CHARGE_COOLDOWN;
                }
            } else if charge > 0 {
                charge -= 1;
            }
            self.ai.ranged.engaged = true;
            if (target - self.position).magnitude2() < GHAST_FIREBALL_RANGE_SQ {
                self.yaw = yaw_between(self.position, target);
            }
        } else {
            self.ai.ghast_charge = 0;
            charge = 0;
            self.ai.ranged.engaged = false;
            // `GhastLookGoal` sans cible : lacet aligné sur la vitesse.
            let v = self.velocity;
            self.yaw = v.z.atan2(v.x).to_degrees().rem_euclid(360.0);
        }
        self.ai.ghast_charge = charge;
        self.ai.desired = self.velocity;
        None
    }

    /// Tick de la Witch : boisson (`Witch.aiStep` l. 102-159) puis
    /// `RangedAttackGoal` 60 ticks / 10 blocs (l. 64). Retourne `true` quand
    /// l'automate prend la main (boisson ou tir), sinon le sélecteur générique
    /// fait errancer la sorcière.
    fn tick_witch(&mut self, world: &World, player: Option<&PlayerPhysics>) -> bool {
        // `Witch.aiStep` (l. 153-155) : `nextFloat() < 7.5E-4` déclenche
        // l'événement 15 → 10 + rand(35) particules `WITCH` autour du haut de
        // l'AABB (`handleEntityEvent`, l. 165-174). `nextGaussian` est
        // approché par une loi uniforme ±0.13 (documenté).
        if rand01(&mut self.rng) < 7.5e-4 {
            let count = 10 + rand_int(&mut self.rng, 35);
            let max_y = self.position.y + self.height() + 0.5;
            for _ in 0..count {
                let offset = |rng: &mut u32| (rand01(rng) * 2.0 - 1.0) * 0.13;
                self.pending_particles.push(MobParticle {
                    kind: MobParticleKind::Witch,
                    position: Vector3::new(
                        self.position.x + offset(&mut self.rng),
                        max_y + offset(&mut self.rng),
                        self.position.z + offset(&mut self.rng),
                    ),
                    color: 0x80_00_80,
                });
            }
        }
        let Some(mut st) = self.witch else { return false };
        // `aiStep` : `usingTime--` puis application des effets à 0.
        if st.drinking {
            st.using_time -= 1;
            if st.using_time < 0 {
                st.drinking = false;
                if let Some(name) = st.drunk_potion.take() {
                    self.apply_drunk_potion(name);
                }
            }
            self.witch = Some(st);
            return true;
        }
        // Choix de la potion à boire (15 % / 15 % / 5 % / 50 %).
        let eye_in_water = world
            .get_block_world(
                self.position.x.floor() as i32,
                (self.position.y + 1.6).floor() as i32,
                self.position.z.floor() as i32,
            )
            == BLOCK_WATER;
        let target = player.filter(|p| self.distance_to_player(p) <= WITCH_ATTACK_RADIUS);
        let mut potion = None;
        if rand01(&mut self.rng) < WITCH_DRINK_CHANCE
            && eye_in_water
            && !self.has_effect("minecraft:water_breathing")
        {
            potion = Some("water_breathing");
        } else if rand01(&mut self.rng) < WITCH_DRINK_CHANCE
            && !self.has_effect("minecraft:fire_resistance")
        {
            // `isOnFire() || lastDamageSource.is(IS_FIRE)` : le moteur n'a pas
            // d'état de feu ; le tirage reste celui de Vanilla (documenté).
        } else if rand01(&mut self.rng) < WITCH_HEAL_CHANCE
            && self.health < self.kind.max_health()
        {
            potion = Some("healing");
        } else if rand01(&mut self.rng) < WITCH_SWIFT_CHANCE {
            if let Some(p) = target {
                if !self.has_effect("minecraft:speed")
                    && self.distance_sq_to_player(p) > WITCH_SWIFT_RANGE_SQ
                {
                    potion = Some("swiftness");
                }
            }
        }
        if let Some(name) = potion {
            st.drinking = true;
            st.using_time = WITCH_DRINK_TICKS;
            st.drunk_potion = Some(name);
            self.pending_sounds.push("entity.witch.drink");
            self.witch = Some(st);
            return true;
        }
        // `RangedAttackGoal.tick` (l. 66-93).
        let Some(p) = target else {
            self.ai.ranged.engaged = false;
            self.witch = Some(st);
            return false;
        };
        let target_pos = Vector3::new(p.position.x, p.position.y, p.position.z);
        let d2 = self.distance_sq_to_player(p);
        let los = behaviors::has_line_of_sight(
            world,
            self.eye_position(),
            Vector3::new(
                p.position.x,
                p.position.y + crate::physics::PLAYER_EYE_HEIGHT,
                p.position.z,
            ),
        );
        if los {
            st.see_time += 1;
        } else {
            st.see_time = 0;
        }
        if d2 <= WITCH_ATTACK_RADIUS * WITCH_ATTACK_RADIUS && st.see_time >= 5 {
            self.ai.nav.stop();
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
        } else {
            let speed = self.kind.speed();
            if !self.follow_target(world, target_pos, speed) {
                self.steer_directly(target_pos, speed);
            }
        }
        st.attack_time -= 1;
        if st.attack_time == 0 {
            if los {
                let f = d2.sqrt() / WITCH_ATTACK_RADIUS;
                self.perform_witch_attack(p, f);
                st.attack_time = WITCH_ATTACK_INTERVAL;
            }
        } else if st.attack_time < 0 {
            let f = (d2.sqrt() / WITCH_ATTACK_RADIUS).clamp(0.1, 1.0);
            st.attack_time =
                (f * (WITCH_ATTACK_INTERVAL - WITCH_ATTACK_INTERVAL) as f32
                    + WITCH_ATTACK_INTERVAL as f32)
                    .floor() as i32;
        }
        self.ai.ranged.engaged = true;
        self.witch = Some(st);
        true
    }

    /// `Witch.performRangedAttack` (Witch.java:189-223) : potion de dégâts par
    /// défaut, lenteur au-delà de 8 blocs sans lenteur, poison si PV ≥ 8 sans
    /// poison, faiblesse à ≤ 3 blocs (25 %). Ciblage joueur uniquement (le
    /// moteur n'a pas d'identité de raider).
    fn perform_witch_attack(&mut self, target: &PlayerPhysics, _power: f32) {
        let d0 = target.position.x + target.velocity.x - self.position.x;
        let d2 = target.position.z + target.velocity.z - self.position.z;
        let d3 = (d0 * d0 + d2 * d2).sqrt();
        // Effets et PV du joueur vivent dans `PlayerHealth`/`WorldsUi`, hors de
        // `Mob::tick_ctx` : les gardes `hasEffect(POISON/SLOW…)` et
        // `getHealth() >= 8` de Vanilla sont donc supposées fausses/vraies.
        let potion = if d3 >= 8.0 {
            "slowness"
        } else if d3 <= 3.0 && rand01(&mut self.rng) < 0.25 {
            "weakness"
        } else {
            "poison"
        };
        let dx = target.position.x + target.velocity.x - self.position.x;
        let dy = target.position.y + crate::physics::PLAYER_EYE_HEIGHT
            - 1.1
            - self.position.y;
        let dz = target.position.z + target.velocity.z - self.position.z;
        let d3 = (dx * dx + dz * dz).sqrt();
        let eye = self.eye_position();
        let contents = projectile::PotionContents {
            potion: potion.to_string(),
            custom_effects: Vec::new(),
            custom_color: None,
            lingering: false,
        };
        let mut rng = self.rng;
        let p = Projectile::potion_from_mob(
            Point3::new(eye.x, eye.y, eye.z),
            contents,
            dx,
            dy + d3 * 0.2,
            dz,
            WITCH_POTION_SPEED,
            WITCH_POTION_INACCURACY,
            &mut rng,
        );
        // `Witch.performRangedAttack` (l. 218) :
        // `playSound(WITCH_THROW, 1.0F, 0.8F + random.nextFloat() * 0.4F)`.
        let pitch = 0.8 + rand01(&mut rng) * 0.4;
        self.rng = rng;
        self.ai.pending_projectile = Some(p);
        self.push_sound_event("entity.witch.throw", 1.0, pitch);
    }

    /// `Witch.aiStep` (l. 114-125) : applique les effets de la potion bue.
    fn apply_drunk_potion(&mut self, name: &str) {
        if let Some(effects) = crate::minecraft_data::potion_base_effects(name) {
            for e in effects {
                if let Some(short) = crate::minecraft_data::mob_effect_name(e.effect_id) {
                    if e.effect_id == 6 {
                        // `MobEffect.applyInstantenousEffect` : soin `4 << amp`.
                        let max = self.kind.max_health();
                        self.health = (self.health + (4 << e.amplifier) as f32).min(max);
                    } else if e.effect_id == 7 {
                        self.hurt((6 << e.amplifier) as f32);
                    } else {
                        self.add_effect(ActiveEffect {
                            id: format!("minecraft:{short}"),
                            amplifier: e.amplifier,
                            duration: e.duration,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        });
                    }
                }
            }
        }
    }

    // ── Ravager (`Ravager.java`) ───────────────────────────────────────────

    fn ravager_is_immobile(&self) -> bool {
        self.ravager
            .map(|r| r.attack_ticks > 0 || r.stun_ticks > 0 || r.roar_ticks > 0)
            .unwrap_or(false)
    }

    /// Tick d'état du Ravager (`Ravager.aiStep` l. 131-180) : vitesse lissée
    /// vers 0.35 (cible) / 0.3, rugissement 20 ticks (dégâts à 10), attaque
    /// 10 ticks, étourdissement 40 puis rugissement (`RAVAGER_STUNNED`).
    /// Retourne les dégâts de zone du rugissement (6).
    fn tick_ravager(&mut self, _world: &World, player: Option<&PlayerPhysics>) -> Option<f32> {
        let Some(mut st) = self.ravager else { return None };
        let mut damage = None;
        if !self.is_dead() {
            let target_speed = if player.is_some() {
                RAVAGER_ATTACK_SPEED
            } else {
                RAVAGER_BASE_SPEED
            };
            st.speed = st.speed
                + (target_speed - st.speed) * RAVAGER_SPEED_LERP;
            if st.roar_ticks > 0 {
                st.roar_ticks -= 1;
                if st.roar_ticks == 10 {
                    damage = self.ravager_roar(player);
                }
            }
            if st.attack_ticks > 0 {
                st.attack_ticks -= 1;
            }
            if st.stun_ticks > 0 {
                st.stun_ticks -= 1;
                // `stunEffect` (l. 182-190) : 1 particule sur 6.
                if rand_int(&mut self.rng, 6) == 0 {
                    let rad = self.yaw.to_radians();
                    self.pending_particles.push(MobParticle {
                        kind: MobParticleKind::EntityEffect,
                        position: Vector3::new(
                            self.position.x - self.width() * rad.sin()
                                + (rand01(&mut self.rng) * 0.6 - 0.3),
                            self.position.y + self.height() - 0.3,
                            self.position.z + self.width() * rad.cos()
                                + (rand01(&mut self.rng) * 0.6 - 0.3),
                        ),
                        color: 0x7F_83_92,
                    });
                }
                if st.stun_ticks == 0 {
                    self.pending_sounds.push("entity.ravager.roar");
                    st.roar_ticks = RAVAGER_ROAR_TICKS;
                }
            }
        }
        self.ravager = Some(st);
        damage
    }

    /// `Ravager.roar` (l. 216-238) : 6 dégâts et `strongKnockback` à ≤ 4 blocs,
    /// 40 particules `POOF`. Le joueur est la seule entité ciblable du moteur.
    fn ravager_roar(&mut self, player: Option<&PlayerPhysics>) -> Option<f32> {
        let mut damage = None;
        if let Some(p) = player {
            if !self.is_dead() {
                let delta = Vector3::new(
                    p.position.x - self.position.x,
                    0.0,
                    p.position.z - self.position.z,
                );
                if delta.magnitude() <= RAVAGER_ROAR_RADIUS {
                    let d2 = delta.magnitude2().max(0.001);
                    let push = Vector3::new(delta.x / d2 * 4.0, 0.2, delta.z / d2 * 4.0);
                    self.ai.pending_knockback = Some(p.velocity + push);
                    damage = Some(RAVAGER_ROAR_DAMAGE);
                }
            }
        }
        let center = Vector3::new(
            self.position.x,
            self.position.y + self.height() * 0.5,
            self.position.z,
        );
        for _ in 0..40 {
            let v = Vector3::new(
                (rand01(&mut self.rng) * 2.0 - 1.0) * 0.2,
                (rand01(&mut self.rng) * 2.0 - 1.0) * 0.2,
                (rand01(&mut self.rng) * 2.0 - 1.0) * 0.2,
            );
            self.pending_particles.push(MobParticle {
                kind: MobParticleKind::Poof,
                position: center + v,
                color: 0,
            });
        }
        damage
    }

    /// `RangedBowAttackGoal.tick` (RangedBowAttackGoal.java:65-136) —
    /// squelette/stray (`AbstractSkeleton.java:50` : vitesse 1.0, intervalle 40
    /// hors hard, portée 15). Retourne vrai si le tir a pris la main ce tick
    /// (le but moteur est suspendu).
    ///
    /// `canUse` : cible vivante dans la portée de poursuite (`FOLLOW_RANGE` 16,
    /// sélecteur `NearestAttackableTargetGoal`, AbstractSkeleton.java:76) **et**
    /// ligne de vue dégagée (`hasLineOfSight`, [`behaviors::has_line_of_sight`]) ;
    /// le flag de vision Vanilla est ainsi porté, pas supposé vrai.
    /// Strafe : `MoveControl.strafe(forwards, right)` (l. 108) converti en
    /// vitesse voulue moteur (0.25 × vitesse du mob, entrées ±0.5).
    fn ranged_attack_tick(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
    ) -> bool {
        if !self.is_ranged_attacker() {
            return false;
        }
        // Écart documenté : `Projectile::arrow_from_mob` n'accepte qu'une cible
        // `PlayerPhysics` (fichier hors périmètre) ; une cible mob désignée
        // par le `targetSelector` suspend l'arc.
        if self.ai.target.is_some_and(|id| !id.is_player()) {
            self.stop_ranged_attack();
            return false;
        }
        let Some(p) = player else {
            self.stop_ranged_attack();
            return false;
        };
        let target = Vector3::new(p.position.x, p.position.y, p.position.z);
        let d2 = self.distance_sq_to_player(p);
        let follow = ai::follow_range(self.kind);
        if d2 > follow * follow {
            self.stop_ranged_attack();
            return false;
        }
        // `NearestAttackableTargetGoal.mustSee` : pas de cible derrière un mur.
        // Le `RangedBowAttackGoal` Vanilla exige une cible visible ; le portage
        // coupe l'engagement sans ligne de vue (au lieu de tirer à travers les
        // blocs) — vérifié par `squelette_ne_tire_pas_a_travers_un_mur`.
        let from_eye = self.eye_position();
        let to_eye = Vector3::new(
            p.position.x,
            p.position.y + physics::PLAYER_EYE_HEIGHT,
            p.position.z,
        );
        if !behaviors::has_line_of_sight(world, from_eye, to_eye) {
            self.stop_ranged_attack();
            return false;
        }
        // But actif : le tir pose ses propres intentions de mouvement.
        self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        self.ai.jump = false;
        self.ai.ranged.engaged = true;
        // `flag` (ligne de vue) toujours vrai → `++seeTime` (l. 69-79).
        self.ai.ranged.see_time += 1;

        let radius_sq = RANGED_BOW_RADIUS * RANGED_BOW_RADIUS;
        if d2 <= radius_sq && self.ai.ranged.see_time >= RANGED_BOW_SEE_TICKS {
            // À portée et vue stable : la navigation s'arrête, strafe (l. 81-83).
            self.ai.nav.stop();
            self.ai.ranged.strafing_time += 1;
        } else {
            let speed = self.kind.speed() * RANGED_BOW_SPEED;
            if !self.follow_target(world, target, speed) {
                self.steer_directly(target, speed);
            }
            self.ai.ranged.strafing_time = -1;
        }

        // Re-choix du sens (l. 89-99) : 30 % de bascule à chaque période.
        if self.ai.ranged.strafing_time >= RANGED_STRAFE_TICKS {
            if rand01(&mut self.rng) < RANGED_STRAFE_FLIP {
                self.ai.ranged.strafing_clockwise = !self.ai.ranged.strafing_clockwise;
            }
            if rand01(&mut self.rng) < RANGED_STRAFE_FLIP {
                self.ai.ranged.strafing_backwards = !self.ai.ranged.strafing_backwards;
            }
            self.ai.ranged.strafing_time = 0;
        }
        if self.ai.ranged.strafing_time > -1 {
            // Garde les distances (l. 101-107) : trop loin → avance (pas de
            // recul), trop près (< 0.25 r², soit ~7.5 blocs) → recule.
            if d2 > radius_sq * 0.75 {
                self.ai.ranged.strafing_backwards = false;
            } else if d2 < radius_sq * 0.25 {
                self.ai.ranged.strafing_backwards = true;
            }
            // `lookAt(target, 30, 30)` : le corps suit la cible (l. 115).
            self.yaw = yaw_between(self.position, target);
            let forwards = if self.ai.ranged.strafing_backwards {
                -RANGED_STRAFE_INPUT
            } else {
                RANGED_STRAFE_INPUT
            };
            let right = if self.ai.ranged.strafing_clockwise {
                RANGED_STRAFE_INPUT
            } else {
                -RANGED_STRAFE_INPUT
            };
            // `MoveControl.strafe` + `Entity.getInputVector` : entrée locale
            // (droite, avant) tournée par le yaw moteur (0 = +X).
            let yaw_rad = self.yaw.to_radians();
            let speed = self.kind.speed() * RANGED_STRAFE_SPEED;
            self.ai.desired = Vector3::new(
                (right * yaw_rad.sin() + forwards * yaw_rad.cos()) * speed,
                0.0,
                (forwards * yaw_rad.sin() - right * yaw_rad.cos()) * speed,
            );
        }

        // Armement / tir (l. 120-133) : `startUsingItem`, 20 ticks puis
        // `performRangedAttack(target, getPowerForTime(20) = 1.0)` et
        // `attackTime = attackIntervalMin` (40 hors hard).
        if self.ai.ranged.charging {
            self.ai.ranged.charge_ticks += 1;
            if self.ai.ranged.charge_ticks >= RANGED_BOW_CHARGE_TICKS {
                self.ai.ranged.charging = false;
                self.ai.ranged.charge_ticks = 0;
                self.ai.ranged.attack_time = RANGED_BOW_INTERVAL;
                // `performRangedAttack` : l'état du PRNG est copié (le tireur
                // est emprunté en lecture par `arrow_from_mob`).
                let mut rng = self.rng;
                let arrow = Projectile::arrow_from_mob(self, p, difficulty, &mut rng);
                self.rng = rng;
                self.ai.pending_projectile = Some(arrow);
            }
        } else {
            self.ai.ranged.attack_time -= 1;
            if self.ai.ranged.attack_time <= 0 {
                self.ai.ranged.charging = true;
                self.ai.ranged.charge_ticks = 0;
            }
        }
        true
    }

    /// `RangedBowAttackGoal.stop` (l. 53-59) : cible perdue → compteurs remis à
    /// zéro (`seeTime = 0`, `attackTime = -1`, `stopUsingItem`).
    fn stop_ranged_attack(&mut self) {
        self.ai.ranged.engaged = false;
        self.ai.ranged.see_time = 0;
        self.ai.ranged.attack_time = -1;
        self.ai.ranged.charging = false;
        self.ai.ranged.charge_ticks = 0;
        self.ai.ranged.strafing_time = -1;
        self.ai.ranged.look_target = None;
    }

    /// `RangedAttackGoal.tick` (l. 91-93) : `attackTime` initial du premier
    /// tick = `floor(lerp(sqrt(d0) / attackRadius, intervalMin, intervalMax))`.
    fn ranged_initial_attack_time(
        distance: f32,
        radius: f32,
        interval_min: i32,
        interval_max: i32,
    ) -> i32 {
        (interval_min as f32
            + (distance / radius) * (interval_max - interval_min) as f32)
            .floor() as i32
    }

    /// `RangedAttackGoal.tick` (l. 87-90) : intervalle après un tir =
    /// `floor(clamp(sqrt(d0) / attackRadius, 0.1, 1.0) × (max − min) + min)`.
    fn ranged_cycle_attack_time(
        distance: f32,
        radius: f32,
        interval_min: i32,
        interval_max: i32,
    ) -> i32 {
        let f = (distance / radius).clamp(0.1, 1.0);
        (f * (interval_max - interval_min) as f32 + interval_min as f32).floor() as i32
    }

    /// `RangedAttackGoal.tick` (RangedAttackGoal.java:66-94) générique pour
    /// les mobs portés :
    ///   - **golem de neige** (`SnowGolem.java:53` : `(1.25, 20, 10.0F)`) →
    ///     `Projectile::snowball_from_mob_at` sur la cible monstre
    ///     (`ai.snow_golem_target`, `Enemy` le plus proche visible) ;
    ///   - **noyé** (`Drowned.java:72` : `DrownedTridentAttackGoal`, `(1.0, 40,
    ///     10.0F)` conditionné à un trident en main) →
    ///     `Projectile::trident_from_mob` sur le joueur ;
    ///   - **lama** (`Llama.java:121` : `RangedAttackGoal(1.25, 40, 20.0F)`) →
    ///     `Projectile::llama_spit_from_mob_at` sur la cible `ai.target`
    ///     (joueur en riposte ou loup non apprivoisé `LlamaAttackWolfGoal`),
    ///     son `entity.llama.spit` pitch `1 + (rand − rand) × 0.2`, `didSpit`.
    ///
    /// `seeTime` suit la ligne de vue (`hasLineOfSight`), la navigation
    /// s'arrête dès `d² ≤ radius² && seeTime >= 5`, sinon poursuite à
    /// `speedModifier`. À `--attackTime == 0` : tir **seulement** avec ligne de
    /// vue, sinon le tir est perdu (comme Vanilla : `attackTime` reste à 0 et
    /// le tick suivant reprend la branche `attackTime < 0`) ; le délai
    /// suivant suit `clamp(distance/radius, 0.1, 1)`. Le regard cible est
    /// appliqué par `update_head` (`LookControl.setLookAt(target, 30, 30)`).
    ///
    /// Retourne vrai si le tir suspend le but moteur ce tick.
    fn ranged_goal_tick(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
        view: &EntityView,
    ) -> bool {
        let (
            speed_mod,
            interval_min,
            interval_max,
            radius,
            target_pos,
            target_eye_y,
            target_height,
        ) = match self.kind {
            MobKind::SnowGolem => {
                // Cible active du `targetSelector` (mob), sinon champ de
                // compatibilité `snow_golem_target` (passe `assign_*`).
                if let Some(t) = self
                    .ai
                    .target
                    .and_then(|id| view.find(id))
                    .filter(|t| t.alive && !t.is_player())
                {
                    (
                        SNOW_GOLEM_RANGED_SPEED,
                        SNOW_GOLEM_ATTACK_INTERVAL,
                        SNOW_GOLEM_ATTACK_INTERVAL,
                        SNOW_GOLEM_ATTACK_RADIUS,
                        t.position,
                        t.eye_position().y,
                        t.height,
                    )
                } else {
                    let Some(t) = self.ai.snow_golem_target else {
                        self.stop_ranged_attack();
                        return false;
                    };
                    (
                        SNOW_GOLEM_RANGED_SPEED,
                        SNOW_GOLEM_ATTACK_INTERVAL,
                        SNOW_GOLEM_ATTACK_INTERVAL,
                        SNOW_GOLEM_ATTACK_RADIUS,
                        t.position,
                        t.position.y + t.eye_height,
                        t.eye_height,
                    )
                }
            }
            MobKind::Drowned => {
                let armed = self.holds_trident();
                if !armed {
                    self.stop_ranged_attack();
                    return false;
                }
                // Écart documenté : `Projectile::trident_from_mob` n'accepte
                // qu'une cible `PlayerPhysics` ; une cible mob est laissée à
                // la mêlée.
                if self.ai.target.is_some_and(|id| !id.is_player()) {
                    self.stop_ranged_attack();
                    return false;
                }
                let Some(p) = player else {
                    self.stop_ranged_attack();
                    return false;
                };
                if self.distance_to_player(p) > ai::follow_range(self.kind) {
                    self.stop_ranged_attack();
                    return false;
                }
                let pos = Vector3::new(p.position.x, p.position.y, p.position.z);
                (
                    DROWNED_RANGED_SPEED,
                    DROWNED_ATTACK_INTERVAL,
                    DROWNED_ATTACK_INTERVAL,
                    DROWNED_ATTACK_RADIUS,
                    pos,
                    pos.y + p.eye_height(),
                    p.player_height(),
                )
            }
            MobKind::Llama | MobKind::TraderLlama => {
                // `RangedAttackGoal.canUse` : cible vivante (`ai.target`).
                let Some(t) = self
                    .ai
                    .target
                    .and_then(|id| view.find(id))
                    .filter(|t| t.alive)
                else {
                    self.stop_ranged_attack();
                    return false;
                };
                if self.ai.target.is_some_and(|id| id.is_player())
                    && player.is_none()
                {
                    self.stop_ranged_attack();
                    return false;
                }
                (
                    LLAMA_RANGED_SPEED,
                    LLAMA_ATTACK_INTERVAL,
                    LLAMA_ATTACK_INTERVAL,
                    LLAMA_ATTACK_RADIUS,
                    t.position,
                    t.eye_position().y,
                    t.height,
                )
            }
            _ => return false,
        };
        let target_eye = Vector3::new(target_pos.x, target_eye_y, target_pos.z);
        self.ai.ranged.look_target = Some(target_eye);
        let d2 = (target_pos - self.position).magnitude2();
        let los = behaviors::has_line_of_sight(world, self.eye_position(), target_eye);
        let mut see_time = self.ai.ranged.see_time;
        if los {
            see_time += 1;
        } else {
            see_time = 0;
        }
        self.ai.ranged.see_time = see_time;
        if d2 <= radius * radius && see_time >= 5 {
            self.ai.nav.stop();
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
        } else {
            let speed = self.kind.speed() * speed_mod;
            if !self.follow_target(world, target_pos, speed) {
                self.steer_directly(target_pos, speed);
            }
        }
        // `lookAt(target, 30, 30)` : la cible est regardée par `update_head`
        // (`ai.ranged.engaged`) ; le lacet du corps suit la marche.
        let mut attack_time = self.ai.ranged.attack_time - 1;
        if attack_time == 0 {
            if los {
                let distance = d2.sqrt();
                let mut fired = match self.kind {
                    MobKind::SnowGolem => {
                        let mut rng = self.rng;
                        let r1 = rand01(&mut rng);
                        let pitch = 0.4 / (r1 * 0.4 + 0.8);
                        let p = Projectile::snowball_from_mob_at(
                            self,
                            target_pos,
                            target_eye_y - target_pos.y,
                            &mut rng,
                        );
                        self.rng = rng;
                        self.push_sound_event("entity.snow_golem.shoot", 1.0, pitch);
                        p
                    }
                    MobKind::Drowned => {
                        let p_target = player.expect("cible joueur requise pour le noyé");
                        let mut rng = self.rng;
                        let r1 = rand01(&mut rng);
                        let pitch = 1.0 / (r1 * 0.4 + 0.8);
                        let p = Projectile::trident_from_mob(self, p_target, difficulty, &mut rng);
                        self.rng = rng;
                        self.push_sound_event("entity.drowned.shoot", 1.0, pitch);
                        p
                    }
                    MobKind::Llama | MobKind::TraderLlama => {
                        let mut rng = self.rng;
                        let mut p = Projectile::llama_spit_from_mob_at(
                            self,
                            target_pos,
                            target_height,
                            &mut rng,
                        );
                        // `Llama.spit` : `1.0F + (rand − rand) × 0.2F`.
                        let r1 = rand01(&mut rng);
                        let r2 = rand01(&mut rng);
                        let pitch = 1.0 + (r1 - r2) * 0.2;
                        self.rng = rng;
                        p.owner_index = view
                            .entities()
                            .iter()
                            .find(|e| e.id == EntityId::mob(self.uid))
                            .and_then(|e| e.index);
                        self.push_sound_event("entity.llama.spit", 1.0, pitch);
                        if let Some(llama) = self.llama.as_mut() {
                            llama.did_spit = true;
                        }
                        p
                    }
                    _ => unreachable!(),
                };
                if self.kind == MobKind::SnowGolem {
                    fired.owner_index = self.ai.self_index;
                }
                self.ai.pending_projectile = Some(fired);
                attack_time =
                    Self::ranged_cycle_attack_time(distance, radius, interval_min, interval_max);
            }
            // Sans ligne de vue : tir perdu, `attackTime` reste à 0.
        } else if attack_time < 0 {
            let distance = d2.sqrt();
            attack_time =
                Self::ranged_initial_attack_time(distance, radius, interval_min, interval_max);
        }
        self.ai.ranged.attack_time = attack_time;
        self.ai.ranged.engaged = true;
        true
    }

    // ── Shulker (`Shulker.java`) ────────────────────────────────────────────

    /// `Shulker.isClosed()` : `getRawPeekAmount() == 0`.
    pub fn is_shulker_closed(&self) -> bool {
        self.shulker.as_ref().is_some_and(|s| s.raw_peek == 0)
    }

    /// `Shulker.setRawPeekAmount(int)` (l. 460-476) : met à jour le pic brut
    /// et joue `entity.shulker.open` (valeur ≠ 0) ou `entity.shulker.close`
    /// (valeur 0), volume 1, pitch 1.
    fn set_shulker_raw_peek(&mut self, amount: i32) {
        let Some(st) = self.shulker.as_mut() else {
            return;
        };
        st.raw_peek = amount.clamp(0, 100);
        if amount == 0 {
            self.pending_sounds.push("entity.shulker.close");
        } else {
            self.pending_sounds.push("entity.shulker.open");
        }
    }

    /// Tick d'état du shulker (`Shulker.tick` l. 184-197 + `Shulker.hurt`
    /// différé : téléportation/duplication). Appelé avant les sélecteurs.
    fn shulker_tick_state(&mut self, world: &World, view: Option<&EntityView>) {
        if self.kind != MobKind::Shulker || self.is_dead() {
            return;
        }
        let (pending_teleport, pending_bullet) = self
            .shulker
            .as_ref()
            .map(|s| (s.pending_teleport, s.pending_hit_by_bullet))
            .unwrap_or((false, false));
        if let Some(st) = self.shulker.as_mut() {
            st.pending_teleport = false;
            st.pending_hit_by_bullet = false;
        }
        if pending_teleport {
            let _ = self.shulker_teleport_somewhere(world);
        } else if pending_bullet {
            self.shulker_hit_by_bullet(world, view);
        }
        // `Shulker.tick` (l. 184-197) : ancrage (`canStayAt`) puis
        // `findNewAttachment()` (face adjacente ou téléportation).
        let bp = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        let face = self
            .shulker
            .as_ref()
            .map(|s| s.attach_face)
            .unwrap_or(Face::Down);
        if !self.shulker_can_stay_at_pos(world, bp, face) {
            if let Some(new_face) = self.shulker_find_attachable_surface(world, bp) {
                if let Some(st) = self.shulker.as_mut() {
                    st.attach_face = new_face;
                }
            } else {
                let _ = self.shulker_teleport_somewhere(world);
            }
        }
        // `Shulker.updatePeekAmount` (l. 219-235) : animation lissée ±0,05
        // vers `rawPeekAmount × 0,01`.
        if let Some(st) = self.shulker.as_mut() {
            st.current_peek_old = st.current_peek;
            let target = st.raw_peek as f32 * 0.01;
            if st.current_peek > target {
                st.current_peek = (st.current_peek - 0.05).max(target).min(1.0);
            } else if st.current_peek < target {
                st.current_peek = (st.current_peek + 0.05).min(target).max(0.0);
            }
        }
    }

    /// `ShulkerAttackGoal.tick` (Shulker.java:556-576) : décrémente
    /// `attackTime`, vise la cible (`lookAt(180,180)`) ; à `d² < 400` et
    /// `attackTime <= 0` tire un projectile de shulker et remet
    /// `attackTime = 20 + rand(10) × 20 / 2` ; à `d² ≥ 400` efface la cible.
    /// Seule la cible joueur porte un projectile (`shulker_bullet_from_mob`).
    fn tick_shulker_attack(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
        view: &EntityView,
    ) -> Option<f32> {
        if difficulty == 0 {
            return None;
        }
        let Some(target_id) = self.ai.target else {
            return None;
        };
        if let Some(st) = self.shulker.as_mut() {
            st.attack_time -= 1;
        }
        let Some(target) = view.find(target_id).cloned() else {
            return None;
        };
        if let Some(st) = self.shulker.as_mut() {
            st.look_target = Some(target.eye_position());
        }
        let d2 = (target.position - self.position).magnitude2();
        if d2 < SHULKER_ATTACK_RANGE_SQ {
            let fire = self
                .shulker
                .as_ref()
                .is_some_and(|st| st.attack_time <= 0);
            if fire {
                let next = SHULKER_ATTACK_COOLDOWN_BASE
                    + rand_int(&mut self.rng, SHULKER_ATTACK_COOLDOWN_RAND as u32) as i32
                        * 20
                        / 2;
                if let Some(st) = self.shulker.as_mut() {
                    st.attack_time = next;
                }
                if target.is_player() {
                    if let Some(p) = player {
                        let face = self
                            .shulker
                            .as_ref()
                            .map(|st| st.attach_face)
                            .unwrap_or(Face::Down);
                        let axis = shulker_face_axis(face);
                        let mut rng = self.rng;
                        let proj = projectile::Projectile::shulker_bullet_from_mob(
                            world, self, p, axis, &mut rng,
                        );
                        // `ShulkerAttackGoal.tick` (l. 565) :
                        // `playSound(SHULKER_SHOOT, 2.0F, (rand−rand)×0.2+1)`.
                        let r1 = rand01(&mut rng);
                        let r2 = rand01(&mut rng);
                        let pitch = (r1 - r2) * 0.2 + 1.0;
                        self.rng = rng;
                        self.push_sound_event(
                            "entity.shulker.shoot",
                            SHULKER_SHOOT_VOLUME,
                            pitch,
                        );
                        self.ai.pending_projectile = Some(proj);
                    }
                }
            }
        } else {
            // `Shulker.this.setTarget((LivingEntity)null)`.
            self.ai.target = None;
        }
        None
    }

    /// `Shulker.canStayAt(blockPos, face)` (l. 313-323) : position non
    /// bloquée, support plein sur la face opposée, pas de collision pour
    /// l'AABB `getProgressAabb(opposite, 1.0)`.
    fn shulker_can_stay_at(&self, world: &World) -> bool {
        let bp = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        let face = self
            .shulker
            .as_ref()
            .map(|s| s.attach_face)
            .unwrap_or(Face::Down);
        self.shulker_can_stay_at_pos(world, bp, face)
    }

    fn shulker_can_stay_at_pos(
        &self,
        world: &World,
        pos: (i32, i32, i32),
        face: Face,
    ) -> bool {
        let own = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        if shulker_position_blocked(world, pos, own) {
            return false;
        }
        let opposite = face_opposite(face);
        let n = face.normal();
        let support = (pos.0 + n.0, pos.1 + n.1, pos.2 + n.2);
        if !shulker_loaded_can_stand_on_face(world, support, opposite) {
            return false;
        }
        let aabb = shulker_progress_aabb(opposite, 1.0, pos);
        !shulker_aabb_collides(world, &aabb)
    }

    /// `Shulker.findAttachableSurface` (l. 302-311) : `Direction.values()`
    /// (DOWN, UP, NORTH, SOUTH, WEST, EAST) où `canStayAt` est vrai.
    fn shulker_find_attachable_surface(
        &self,
        world: &World,
        pos: (i32, i32, i32),
    ) -> Option<Face> {
        [
            Face::Down,
            Face::Up,
            Face::North,
            Face::South,
            Face::West,
            Face::East,
        ]
        .into_iter()
        .find(|face| self.shulker_can_stay_at_pos(world, pos, *face))
    }

    /// `Shulker.teleportSomewhere` (l. 349-380) : 5 candidats dans ±8 blocs
    /// (vide, au-dessus du `minBuildHeight`, sans collision, support
    /// adjacent), son `entity.shulker.teleport`, position centrée, pic 0,
    /// cible effacée. Écart : la bordure du monde n'est pas vérifiée (le
    /// moteur n'a pas de bordure Vanilla équivalente dans ce contexte).
    fn shulker_teleport_somewhere(&mut self, world: &World) -> bool {
        if self.is_dead() {
            return false;
        }
        let origin = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        for _ in 0..5 {
            let candidate = (
                origin.0 + rand_int(&mut self.rng, 17) as i32 - 8,
                origin.1 + rand_int(&mut self.rng, 17) as i32 - 8,
                origin.2 + rand_int(&mut self.rng, 17) as i32 - 8,
            );
            if world.dimension.to_vanilla_y(candidate.1) <= world.dimension.min_y() {
                continue;
            }
            if !crate::world::block::is_air_state(
                world.get_state_world(candidate.0, candidate.1, candidate.2),
            ) {
                continue;
            }
            let cube = Aabb {
                min: Point3::new(
                    candidate.0 as f32 + 1.0e-6,
                    candidate.1 as f32 + 1.0e-6,
                    candidate.2 as f32 + 1.0e-6,
                ),
                max: Point3::new(
                    candidate.0 as f32 + 1.0 - 1.0e-6,
                    candidate.1 as f32 + 1.0 - 1.0e-6,
                    candidate.2 as f32 + 1.0 - 1.0e-6,
                ),
            };
            if shulker_aabb_collides(world, &cube) {
                continue;
            }
            let Some(face) = self.shulker_find_attachable_surface(world, candidate) else {
                continue;
            };
            if let Some(st) = self.shulker.as_mut() {
                st.attach_face = face;
                st.raw_peek = 0;
                st.current_peek = 0.0;
                st.current_peek_old = 0.0;
                st.look_target = None;
            }
            self.ai.riding = None;
            self.push_sound_event("entity.shulker.teleport", 1.0, 1.0);
            self.position = Vector3::new(
                candidate.0 as f32 + 0.5,
                candidate.1 as f32,
                candidate.2 as f32 + 0.5,
            );
            self.ai.target = None;
            return true;
        }
        false
    }

    /// `Shulker.hitByShulkerBullet` (l. 417-431) : si le shulker est ouvert et
    /// se téléporte, compte les shulkers vivants dans l'AABB gonflée de 8
    /// blocs ; `f = (i − 1) / 5` ; si `rand >= f`, un clone naît à l'ancienne
    /// position (`pending_clone` consommé par l'app).
    fn shulker_hit_by_bullet(&mut self, world: &World, view: Option<&EntityView>) {
        if self.is_shulker_closed() {
            return;
        }
        let old_pos = self.position;
        if !self.shulker_teleport_somewhere(world) {
            return;
        }
        let self_id = EntityId::mob(self.uid);
        let width = self.width();
        let height = self.height();
        let min = Vector3::new(old_pos.x - width * 0.5 - 8.0, old_pos.y - 8.0, old_pos.z - width * 0.5 - 8.0);
        let max = Vector3::new(
            old_pos.x + width * 0.5 + 8.0,
            old_pos.y + height + 8.0,
            old_pos.z + width * 0.5 + 8.0,
        );
        let inside = |p: Vector3<f32>| {
            p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y && p.z >= min.z && p.z <= max.z
        };
        let mut count = match view {
            Some(v) => v
                .entities()
                .iter()
                .filter(|e| {
                    e.id != self_id
                        && e.alive
                        && e.kind == Some(MobKind::Shulker)
                        && inside(e.position)
                })
                .count(),
            None => 0,
        };
        // L'entité téléportée reste comptée si sa nouvelle position tombe
        // encore dans l'ancienne boîte (getEntities inclut `this`).
        if inside(self.position) {
            count += 1;
        }
        let f = (count as f32 - 1.0) / 5.0;
        if !(rand01(&mut self.rng) < f) {
            if let Some(st) = self.shulker.as_mut() {
                st.pending_clone = Some(old_pos);
            }
        }
    }

    // ── Gardien (`Guardian.java` / `ElderGuardian.java`) ────────────────────

    /// `Guardian.getAttackDuration()` : 80 gardien, 60 ancien.
    pub fn guardian_attack_duration(&self) -> i32 {
        if self.kind == MobKind::ElderGuardian {
            ELDER_GUARDIAN_ATTACK_DURATION
        } else {
            GUARDIAN_ATTACK_DURATION
        }
    }

    /// `GuardianAttackGoal.tick` (Guardian.java:375-411) : navigation
    /// arrêtée, regard sur la cible, perte de cible sans ligne de vue,
    /// `++attackTime`, cible active + son à 0, dégâts à la durée.
    fn tick_guardian(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
        view: &EntityView,
    ) -> Option<f32> {
        let Some(mut st) = self.guardian else {
            return None;
        };
        let Some(target_id) = self.ai.target else {
            self.guardian = Some(st);
            return None;
        };
        let Some(target) = view.find(target_id).cloned() else {
            self.guardian = Some(st);
            return None;
        };
        self.ai.nav.stop();
        st.look_target = Some(target.eye_position());
        if !behaviors::has_line_of_sight(
            world,
            self.eye_position(),
            target.eye_position(),
        ) {
            self.ai.target = None;
            self.guardian = Some(st);
            return None;
        }
        st.attack_time += 1;
        let duration = self.guardian_attack_duration();
        let mut damage = None;
        if st.attack_time == 0 {
            // `setActiveAttackTarget(id)` + `broadcastEntityEvent(21)`.
            st.active_target = Some(target_id);
            st.client_attack_time = 0;
            // `GuardianAttackSoundInstance` (boucle cliente volume/pitch
            // dynamiques) : le moteur émet un son ponctuel à l'événement 21
            // avec le pitch initial 0.7 (`PITCH_MIN`), volume 1.0.
            self.push_sound_event("entity.guardian.attack", 1.0, 0.7);
        } else if st.attack_time >= duration {
            let elder = self.kind == MobKind::ElderGuardian;
            let indirect = guardian_indirect_magic_damage(elder, difficulty);
            let mob_attack = guardian_mob_attack_damage(elder);
            if target.is_player() {
                if let Some(p) = player {
                    self.ai.pending_knockback = Some(projectile::knockback_velocity(
                        p.velocity,
                        p.on_ground,
                        0.4,
                        self.position.x - p.position.x,
                        self.position.z - p.position.z,
                    ));
                }
                // Les deux appels `hurt(indirectMagic, f)` puis
                // `hurt(mobAttack, ATTACK_DAMAGE)` ont lieu dans le même
                // tick : `LivingEntity.hurt` (invulnerableTime > 10) ne
                // laisse passer que `max(f, ATTACK_DAMAGE)` = ATTACK_DAMAGE
                // (6/8 > 1/3/3/5). Le canal `Mob::tick -> f32` ne porte
                // qu'un montant, on retourne donc le net Vanilla.
                damage = Some(indirect.max(mob_attack));
            } else if let Some(index) = target.index {
                // Cible monstre (Squid/Axolotl) : un seul coup `mobAttack`
                // (net Vanilla sans armure) via `pending_mob_attack`, appliqué
                // par l'app après la boucle.
                let knockback = projectile::knockback_velocity(
                    target.velocity,
                    target.on_ground,
                    0.4,
                    self.position.x - target.position.x,
                    self.position.z - target.position.z,
                );
                self.ai.pending_mob_attack = Some(MobAttack {
                    target: index,
                    damage: mob_attack,
                    knockback,
                    poison_ticks: 0,
                });
            }
            st.active_target = Some(target_id);
            st.client_attack_time = duration;
            self.ai.target = None;
            // `setTarget(null)` : le but s'arrête au prochain cleanup.
            self.guardian = Some(st);
            return damage;
        }
        if st.active_target.is_some() && st.attack_time > 0 {
            st.client_attack_time = st.attack_time.min(duration);
        }
        self.guardian = Some(st);
        damage
    }

    // ── Golem de neige — `SnowGolem.aiStep` ─────────────────────────────────

    /// `SnowGolem.aiStep` (l. 84-116), côté serveur :
    ///   - biome `#minecraft:snow_golem_melts` → `hurt(onFire, 1.0F)` ;
    ///   - `mobGriefing` → 4 tentatives de poser la couche de neige par
    ///     défaut sur un bloc d'air aux coins ±0,25 (`canSurvive` :
    ///     `SNOW_LAYER_CANNOT_SURVIVE_ON`/`CAN_SURVIVE_ON` puis face pleine
    ///     supérieure ou neige `layers=8`).
    fn snow_golem_ai_step(&mut self, world: &mut World) {
        if self.kind != MobKind::SnowGolem || !self.is_alive() {
            return;
        }
        let x = self.position.x.floor() as i32;
        let y = self.position.y.floor() as i32;
        let z = self.position.z.floor() as i32;
        if let Some(biome) =
            crate::world::block::environment::biome_at(world, (x, y, z))
        {
            if SNOW_GOLEM_MELTS_BIOMES.contains(&biome.key)
                && !self.has_effect(crate::entity::health::FIRE_RESISTANCE_EFFECT)
            {
                // `hurt(damageSources().onFire(), 1.0F)` : la Résistance au feu
                // annule les dégâts (`LivingEntity.hurt`, source IS_FIRE).
                self.hurt_kind(SNOW_GOLEM_MELT_DAMAGE, DamageKind::Generic);
            }
        }
        if !self.mob_griefing || !self.is_alive() {
            return;
        }
        let Some(snow) = crate::minecraft_data::id_by_name("snow") else {
            return;
        };
        let snow_state = crate::world::block::default_state(snow);
        for i in 0..4 {
            let ox = ((i % 2) * 2 - 1) as f32 * SNOW_GOLEM_SNOW_TRAIL_OFFSET;
            let oz = ((i / 2 % 2) * 2 - 1) as f32 * SNOW_GOLEM_SNOW_TRAIL_OFFSET;
            let tx = (self.position.x + ox).floor() as i32;
            let ty = self.position.y.floor() as i32;
            let tz = (self.position.z + oz).floor() as i32;
            if !crate::world::block::is_air_state(world.get_state_world(tx, ty, tz)) {
                continue;
            }
            if snow_layer_can_survive(world, tx, ty, tz) {
                world.set_state_world(tx, ty, tz, snow_state);
            }
        }
    }

    /// `Mob.updateControlFlags` (Mob.java:341-347), appelé tous les 5 ticks
    /// (`Mob.tick` : `if (tickCount % 5 == 0) updateControlFlags()`).
    ///
    /// `flag = !(getControllingPassenger() instanceof Mob)` →
    /// `MOVE`/`LOOK` activés/désactivés ; `JUMP = flag && !(getVehicle()
    /// instanceof Boat)`. `Ravager.updateControlFlags` (Ravager.java:80-87)
    /// garde l'IA quand le premier passager est un raider et coupe aussi
    /// `TARGET`.
    ///
    /// Écarts documentés : le moteur ne suit ni le premier passager `Mob`
    /// générique ni un éventuel véhicule `Boat` d'un mob ; seul le cavalier
    /// du Ravager est connu (`AiState::ravager_rider`), donc `flag1` vaut
    /// toujours vrai et `flag` est vrai sauf Ravager non-raider.
    fn update_control_flags(&mut self) {
        let flag = !(self.kind == MobKind::Ravager && !self.ravager_ai_enabled());
        let flag1 = true;
        self.ai
            .goal_selector
            .set_control_flag(GoalFlags::MOVE, flag);
        self.ai
            .goal_selector
            .set_control_flag(GoalFlags::JUMP, flag && flag1);
        self.ai
            .goal_selector
            .set_control_flag(GoalFlags::LOOK, flag);
        if self.kind == MobKind::Ravager {
            self.ai
                .goal_selector
                .set_control_flag(GoalFlags::TARGET, flag);
        }
    }

    /// Met à jour le miroir de compatibilité `AiState::active` : but actif
    /// de plus petite priorité (à égalité, premier en ordre d'insertion).
    fn refresh_active_goal(&mut self) {
        let mut best: Option<(i32, Goal)> = None;
        for wrapped in self.ai.goal_selector.available.iter() {
            if !wrapped.is_running() {
                continue;
            }
            let priority = wrapped.get_priority();
            if best.map_or(true, |(best_priority, _)| priority < best_priority) {
                best = Some((priority, *wrapped.get_goal()));
            }
        }
        self.ai.active = best.map(|(_, goal)| goal);
    }

    /// `Mob.serverAiStep` (Mob.java:717-747) :
    /// `i = tick du monde + getId()` ; si `i % 2 != 0 && tickCount > 1`,
    /// seuls les buts `requiresUpdateEveryTick` sont tickés
    /// (`tickRunningGoals(false)`) sur les deux sélecteurs ; sinon `tick()`
    /// complet (cleanup + goalUpdate + tickRunningGoals(true)).
    ///
    /// Écarts documentés : le tick du monde est `World.ticks.now()` (horloge
    /// du planificateur de ticks) et l'identifiant d'entité est
    /// `Mob::entity_id` (0 par défaut, le moteur n'ayant pas de compteur
    /// global d'IDs). Retourne les dégâts infligés par les buts ce tick.
    fn tick_goal_selectors(
        &mut self,
        world: &mut World,
        in_water: bool,
        player: Option<&PlayerPhysics>,
        holding_wheat: bool,
        difficulty: i32,
        view: Option<&EntityView>,
    ) -> Option<f32> {
        // `Mob.serverAiStep` : `sensing.tick()` (vide le cache de ligne de vue)
        // à chaque tick, avant les sélecteurs.
        self.ai.sensing.tick();
        let local_view;
        let view: &EntityView = match view {
            Some(v) => v,
            None => {
                local_view = EntityView::single_mob(
                    self,
                    player,
                    Some(&*world),
                    difficulty,
                );
                &local_view
            }
        };
        let i = (world.ticks.now() as i64).wrapping_add(self.entity_id as i64);
        let full_tick = !(i.rem_euclid(2) != 0 && self.age_ticks > 1);
        if full_tick {
            // Intention de mouvement des buts remise à zéro à chaque tick
            // complet (les buts actifs la reposent dans `goal_tick`) ; aux
            // ticks intermédiaires, elle est conservée pour que les buts non
            // `requiresUpdateEveryTick` continuent d'avancer (le
            // `PathNavigation` Vanilla est tické chaque tick).
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
        }
        let mut goal_selector = std::mem::take(&mut self.ai.goal_selector);
        let mut target_selector = std::mem::take(&mut self.ai.target_selector);
        let mut damage = None;
        {
            let mut rt = MobGoalRuntime {
                mob: self,
                world,
                player,
                holding_wheat,
                in_water,
                difficulty,
                view,
                damage: None,
            };
            if full_tick {
                target_selector.tick(&mut rt);
                goal_selector.tick(&mut rt);
            } else {
                target_selector.tick_running_goals(false, &mut rt);
                goal_selector.tick_running_goals(false, &mut rt);
            }
            damage = rt.damage;
        }
        self.ai.goal_selector = goal_selector;
        self.ai.target_selector = target_selector;
        self.refresh_active_goal();
        damage
    }

    /// `EatBlockGoal.canUse` (EatBlockGoal.java:75-86) : herbe haute aux pieds
    /// (`Blocks.GRASS` = `BLOCK_GRASS_PLANT` du moteur) ou bloc d'herbe dessous.
    fn eat_block_ready(&self, world: &World) -> bool {
        let x = self.position.x.floor() as i32;
        let y = self.position.y.floor() as i32;
        let z = self.position.z.floor() as i32;
        world.get_block_world(x, y, z) == BLOCK_GRASS_PLANT
            || world.get_block_world(x, y - 1, z) == BLOCK_GRASS_BLOCK
    }

    /// Condition commune de `TemptGoal.canUse` (hors décompte `calmDown`).
    fn tempt_usable(&self, player: Option<&PlayerPhysics>, holding_wheat: bool) -> bool {
        self.kind.is_breedable()
            && holding_wheat
            && player
                .map(|p| self.distance_to_player(p) <= breeding::TEMPT_RANGE)
                .unwrap_or(false)
    }

    /// Snapshot de la cible active (`AiState::target`).
    fn active_target_snapshot(&self, view: &EntityView) -> Option<EntitySnapshot> {
        self.ai.target.and_then(|id| view.find(id).cloned())
    }

    /// Position de la cible active (`AiState::target`), sinon du joueur.
    fn current_target_snapshot(
        &self,
        view: &EntityView,
        player: Option<&PlayerPhysics>,
    ) -> Option<EntitySnapshot> {
        if let Some(t) = self.active_target_snapshot(view) {
            return Some(t);
        }
        if let Some(p) = player {
            if let Some(s) = view.player() {
                return Some(s.clone());
            }
            return Some(super::ai::entity_view::snapshot_player(p));
        }
        None
    }

    /// Condition commune de `SwellGoal.canUse` (SwellGoal.java:19-22) : mèche
    /// déjà allumée ou cible à moins de 3 blocs.
    fn swell_usable(&self, player: Option<&PlayerPhysics>, view: &EntityView) -> bool {
        if self.kind != MobKind::Creeper {
            return false;
        }
        if self.ai.swell_dir > 0 {
            return true;
        }
        let d2 = match self.current_target_snapshot(view, player) {
            Some(t) => (t.position - self.position).magnitude2(),
            None => return false,
        };
        d2 < CREEPER_ENGAGE_SQ
    }

    /// `Goal.canUse` : condition d'activation du but (appelée par
    /// `GoalSelector.tick` au goalUpdate, en ordre d'insertion).
    fn goal_can_use(
        &mut self,
        world: &World,
        goal: Goal,
        in_water: bool,
        player: Option<&PlayerPhysics>,
        holding_wheat: bool,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        match goal {
            // `FloatGoal.canUse` : `isInWater && fluidHeight > jumpThreshold
            // || isInLava` (le seuil est approché par `in_water`).
            Goal::Float => in_water || self.in_lava(world),
            Goal::Stare => {
                // `EndermanFreezeWhenLookedAt.canUse` (EnderMan.java:393-400) :
                // cible joueur à ≤ 256 (d²) qui regarde l'enderman.
                self.kind == MobKind::Enderman
                    && player
                        .map(|p| {
                            self.distance_sq_to_player(p) <= ENDERMAN_STARE_RANGE_SQ
                                && self.is_looking_at_me(world, p)
                        })
                        .unwrap_or(false)
            }
            Goal::MeleeAttack => {
                // `MeleeAttackGoal.canUse` (l. 33-48) : au plus un test toutes
                // les 20 ticks (`gameTime`) ; horloge par entité (`age_ticks`)
                // ici, le monde de test n'avançant pas son horloge.
                let now = self.age_ticks as i64;
                if now.saturating_sub(self.ai.melee_last_can_use) < 20 {
                    return false;
                }
                self.ai.melee_last_can_use = now;
                self.melee_goal_usable_view(player, Some(view))
            }
            Goal::Breed => {
                // `BreedGoal.canUse` (BreedGoal.java:33-40) : en love + libre
                // partenaire (pré-calculé par `breeding::assign_mates`).
                self.kind.is_breedable()
                    && !self.baby
                    && self.in_love > 0
                    && self.ai.mate_pos.is_some()
            }
            Goal::Tempt => {
                // `TemptGoal.canUse` (TemptGoal.java:40-48) : `calmDown`.
                if self.ai.tempt_calm_down > 0 {
                    self.ai.tempt_calm_down -= 1;
                    return false;
                }
                self.tempt_usable(player, holding_wheat)
            }
            Goal::Panic => {
                // `PanicGoal.canUse` (PanicGoal.java:47-66) : `shouldPanic`
                // puis `findRandomPosition` (DefaultRandomPos.getPos 5,4).
                if self.ai.panic_ticks <= 0 {
                    return false;
                }
                let aquatic = self.is_aquatic();
                let target = if self.has_flying_move_control() {
                    // `DefaultRandomPos` sur `FlyingPathNavigation` :
                    // destination stable (sol solide dessous) à ±5/±4, vol libre.
                    behaviors::land_random_pos(
                        world,
                        self.kind,
                        self.position,
                        &mut self.rng,
                        PANIC_RANGE as i32,
                        PANIC_VERTICAL,
                    )
                } else {
                    behaviors::pick_random_target(
                        world,
                        self.position,
                        self.width(),
                        self.height(),
                        &mut self.rng,
                        PANIC_RANGE,
                        1.0,
                        PANIC_VERTICAL,
                        WANDER_TARGET_TRIES,
                        aquatic,
                    )
                };
                match target {
                    Some(target) => {
                        self.ai.walk_target = Some(target);
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                        true
                    }
                    None => false,
                }
            }
            Goal::Avoid => {
                // `AvoidEntityGoal.canUse` (AvoidEntityGoal.java:271-291) :
                // cible de la classe paramétrée (joueur ou autre mob, cf.
                // `behaviors::avoid_specs`) dans `maxDist`, visible, cible à
                // l'opposé (16,7) plus loin que le mob, chemin atteignable
                // (A* dans `pick_random_target_away`).
                if self.kind == MobKind::Squid || self.kind == MobKind::GlowSquid {
                    // `SquidFleeGoal` (Squid.java:51-54) : joueur dans l'eau,
                    // fuite aquatique vitesse ×3.
                    let Some(p) = player else { return false };
                    if self.distance_to_player(p) > ai::avoid_range(self.kind) {
                        return false;
                    }
                    let threat_pos =
                        Vector3::new(p.position.x, p.position.y, p.position.z);
                    let speeds = ai::avoid_speeds(self.kind);
                    match behaviors::pick_random_target_away(
                        world,
                        self.position,
                        threat_pos,
                        self.width(),
                        self.height(),
                        &mut self.rng,
                        AVOID_RANGE,
                        AVOID_VERTICAL,
                        WANDER_TARGET_TRIES,
                        true,
                    ) {
                        Some(target) => {
                            self.ai.walk_target = Some(target);
                            self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                            self.ai.avoid_threat = Some(threat_pos);
                            self.ai.avoid_speeds = Some(speeds);
                            true
                        }
                        None => false,
                    }
                } else {
                    // Conditions des sous-classes d'`AvoidEntityGoal` :
                    // lapin tueur (`variant != EVIL`), ocelot apprivoisé
                    // (`!isTrusting`), loup non apprivoisé.
                    if (self.kind == MobKind::Rabbit
                        && self.variants.rabbit == Some(RabbitVariant::Killer))
                        || (self.kind == MobKind::Ocelot && self.trusting)
                        || (self.kind == MobKind::Wolf && self.tame)
                    {
                        return false;
                    }
                    let aquatic = self.is_aquatic();
                    let specs = behaviors::avoid_specs(self.kind);
                    'specs: for spec in specs {
                        let conditions = TargetingConditions::for_combat()
                            .range(spec.range as f64)
                            .selector(Some(spec.predicate));
                        let self_id = EntityId::mob(self.uid);
                        let self_snap =
                            self.target_self_snapshot(world, view);
                        let search = self_snap.inflated_aabb(spec.range, 3.0, spec.range);
                        let mut best: Option<(EntitySnapshot, f32)> = None;
                        for cand in view.entities() {
                            if cand.id == self_id || !cand.alive {
                                continue;
                            }
                            if !spec.class.matches(cand.kind) {
                                continue;
                            }
                            if spec.class != TargetClass::Player
                                && !super::ai::entity_view::aabb_intersects(
                                    &search,
                                    &cand.aabb(),
                                )
                            {
                                continue;
                            }
                            if !self.target_conditions_test(
                                &conditions,
                                cand,
                                world,
                                player,
                                view,
                                view.difficulty,
                            ) {
                                continue;
                            }
                            let d2 = (cand.position - self.position).magnitude2();
                            if best.as_ref().map_or(true, |(_, bd)| d2 < *bd) {
                                best = Some((cand.clone(), d2));
                            }
                        }
                        let Some((threat_entity, _)) = best else { continue };
                        let threat = threat_entity.position;
                        match behaviors::pick_random_target_away(
                            world,
                            self.position,
                            threat,
                            self.width(),
                            self.height(),
                            &mut self.rng,
                            AVOID_RANGE,
                            AVOID_VERTICAL,
                            WANDER_TARGET_TRIES,
                            aquatic,
                        ) {
                            Some(target) => {
                                self.ai.walk_target = Some(target);
                                self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                                self.ai.avoid_threat = Some(threat);
                                self.ai.avoid_speeds =
                                    Some(behaviors::avoid_speeds_for(self.kind, *spec));
                                return true;
                            }
                            None => continue 'specs,
                        }
                    }
                    false
                }
            }
            Goal::Swell => self.swell_usable(player, view),
            Goal::RangedAttack => match self.kind {
                // `SnowGolem` : `RangedAttackGoal.canUse` exige une cible
                // vivante (`NearestAttackableTargetGoal<Mob>` : `ai.target`
                // ou compat `snow_golem_target`).
                MobKind::SnowGolem => {
                    self.ai.snow_golem_target.is_some()
                        || self
                            .ai
                            .target
                            .and_then(|id| view.find(id))
                            .is_some_and(|t| t.alive && !t.is_player())
                }
                // `DrownedTridentAttackGoal.canUse` : cible vivante et trident
                // en main ; ciblage joueur dans `FOLLOW_RANGE` (35).
                MobKind::Drowned => {
                    let armed = self.holds_trident();
                    let in_range = player
                        .map(|p| self.distance_to_player(p) <= ai::follow_range(self.kind))
                        .unwrap_or(false);
                    armed && in_range
                }
                // `Llama` : `RangedAttackGoal.canUse` = cible vivante
                // (`ai.target` : joueur en riposte ou loup non apprivoisé via
                // `LlamaAttackWolfGoal`).
                MobKind::Llama | MobKind::TraderLlama => self
                    .ai
                    .target
                    .and_then(|id| view.find(id))
                    .is_some_and(|t| t.alive),
                _ => false,
            },
            Goal::ShulkerAttack => {
                // `ShulkerAttackGoal.canUse` (l. 540-547) : cible vivante et
                // difficulté ≠ Peaceful.
                difficulty != 0
                    && self
                        .ai
                        .target
                        .and_then(|id| view.find(id))
                        .is_some_and(|t| t.alive)
            }
            Goal::ShulkerPeek => {
                // `ShulkerPeekGoal.canUse` (l. 663-665) : sans cible,
                // `nextInt(reducedTickDelay(40)) == 0`, ancré au support.
                self.ai.target.is_none()
                    && rand_int(
                        &mut self.rng,
                        ai::reduced_tick_delay(40).max(1) as u32,
                    ) == 0
                    && self.shulker_can_stay_at(world)
            }
            Goal::GuardianAttack => self
                .ai
                .target
                .and_then(|id| view.find(id))
                .is_some_and(|t| t.alive),
            Goal::EatBlock => {
                // `EatBlockGoal.canUse` (EatBlockGoal.java:75-86) :
                // `nextInt(isBaby ? 50 : 1000) == 0` puis herbe/grass_block.
                if rand_int(&mut self.rng, if self.baby { 50 } else { 1000 }) != 0 {
                    return false;
                }
                self.eat_block_ready(world)
            }
            Goal::Leap => {
                // `LeapAtTargetGoal.canUse` (LeapAtTargetGoal.java:553-573) :
                // cible à 2-4 blocs, au sol, 1 chance sur `reducedTickDelay(5)`
                // = 3 ; `canContinueToUse` : continue tant qu'en l'air (l. 575).
                if !self.on_ground {
                    return false;
                }
                let Some(t) = self.current_target_snapshot(view, player) else {
                    return false;
                };
                let d2 = (t.position - self.position).magnitude2();
                if !(4.0..=16.0).contains(&d2) {
                    return false;
                }
                rand_int(
                    &mut self.rng,
                    ai::reduced_tick_delay(5).max(1) as u32,
                ) == 0
            }
            Goal::SlimeJump => self.is_slime(),
            Goal::FollowParent => {
                // `FollowParentGoal.canUse` (FollowParentGoal.java:43-60) :
                // bébé, parent (pré-assigné) à ≥ 3 blocs (d² ≥ 9) dans la
                // boîte 8×4×8.
                self.baby
                    && self
                        .ai
                        .parent_pos
                        .map(|p| (p - self.position).magnitude2() >= 9.0)
                        .unwrap_or(false)
            }
            Goal::Swim => {
                // `RandomSwimmingGoal.canUse` (RandomStrollGoal.java:40-55 +
                // AbstractFish.FishSwimGoal) : dans l'eau, tirage
                // `nextInt(reducedTickDelay(interval)) == 0` puis position
                // d'eau atteignable (10 blocs ±7).
                if !in_water {
                    return false;
                }
                let interval = behaviors::swim_interval(self.kind);
                if rand_int(
                    &mut self.rng,
                    ai::reduced_tick_delay(interval).max(1) as u32,
                ) != 0
                {
                    return false;
                }
                match behaviors::pick_random_target(
                    world,
                    self.position,
                    self.width(),
                    self.height(),
                    &mut self.rng,
                    SWIM_RANGE,
                    SWIM_MIN,
                    SWIM_VERTICAL,
                    SWIM_TARGET_TRIES,
                    true,
                ) {
                    Some(target) => {
                        self.ai.walk_target = Some(target);
                        self.ai.walk_timeout = SWIM_TIMEOUT_TICKS;
                        true
                    }
                    None => false,
                }
            }
            Goal::Wander => {
                // `RandomStrollGoal.canUse` (RandomStrollGoal.java:40-55) :
                // tirage `nextInt(reducedTickDelay(120)) == 0` (= 60) puis
                // `DefaultRandomPos.getPos(mob, 10, 7)`. Le portage garde le
                // garde `on_ground`/pause et `noActionTime` n'est pas modélisé.
                // `forceTrigger` (`trigger()`, GuardianAttackGoal.stop) saute
                // le tirage aléatoire.
                let forced = std::mem::take(&mut self.ai.wander_force_trigger);
                if !self.on_ground || self.ai.wander_pause > 0 {
                    return false;
                }
                if !forced
                    && rand_int(
                        &mut self.rng,
                        ai::reduced_tick_delay(120).max(1) as u32,
                    ) != 0
                {
                    return false;
                }
                match self.pick_wander_target(world) {
                    Some(target) => {
                        self.ai.walk_target = Some(target);
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                        true
                    }
                    None => {
                        self.ai.wander_pause = WANDER_PAUSE_MIN;
                        false
                    }
                }
            }
            Goal::FlyingWander => {
                // `WaterAvoidingRandomFlyingGoal` / `ParrotWanderGoal` /
                // `BeeWanderGoal` : tirage `nextInt(reducedTickDelay(120))`
                // (= 60 ; 10 pour Bee), cible 3D par
                // `HoverRandomPos`/`AirAndWaterRandomPos` (ou arbre/land).
                let forced = std::mem::take(&mut self.ai.wander_force_trigger);
                let interval = if self.kind == MobKind::Bee {
                    10
                } else {
                    ai::reduced_tick_delay(120).max(1) as u32
                };
                if !forced && rand_int(&mut self.rng, interval) != 0 {
                    return false;
                }
                let target = match self.kind {
                    MobKind::Parrot => behaviors::parrot_wander_target(
                        world,
                        self.kind,
                        self.position,
                        in_water,
                        self.yaw,
                        &mut self.rng,
                    ),
                    MobKind::Wither => behaviors::water_avoiding_random_flying_target(
                        world,
                        self.kind,
                        self.position,
                        in_water,
                        self.yaw,
                        &mut self.rng,
                    ),
                    _ => {
                        let hive_dir = self.bee.as_ref().and_then(|b| b.hive_pos).and_then(|h| {
                            let d = Vector3::new(
                                h.0 as f32 + 0.5 - self.position.x,
                                h.1 as f32 + 0.5 - self.position.y,
                                h.2 as f32 + 0.5 - self.position.z,
                            );
                            (d.magnitude() > 22.0).then_some(d)
                        });
                        behaviors::bee_wander_target(
                            world,
                            self.position,
                            self.yaw,
                            hive_dir,
                            &mut self.rng,
                        )
                    }
                };
                match target {
                    Some(target) => {
                        self.ai.walk_target = Some(target);
                        self.ai.walk_timeout = WANDER_TIMEOUT_TICKS;
                        true
                    }
                    None => {
                        self.ai.wander_pause = WANDER_PAUSE_MIN;
                        false
                    }
                }
            }
            Goal::RandomLookAround => {
                // `RandomLookAroundGoal.canUse` (l. 606) : `nextFloat() < 0.02`.
                rand01(&mut self.rng) < RANDOM_LOOK_PROBABILITY
            }
            Goal::LookAtPlayer => {
                // `LookAtPlayerGoal.canUse` (l. 55-78) :
                // `nextFloat() >= probability` → false, puis joueur le plus
                // proche dans `lookDistance` (seule cible du moteur).
                if rand01(&mut self.rng) >= ai::look_at_player_probability(self.kind) {
                    return false;
                }
                player
                    .map(|p| {
                        self.distance_to_player(p) <= ai::look_at_player_range(self.kind)
                    })
                    .unwrap_or(false)
            }
            Goal::TakeBlock => self.enderman_take_block_can_use(),
            Goal::LeaveBlock => self.enderman_leave_block_can_use(),
        }
    }

    /// `Goal.canContinueToUse` : condition de maintien (appelée par le
    /// cleanup de `GoalSelector.tick` pour chaque but actif).
    ///
    /// Les buts Java qui ne surchargent pas `canContinueToUse` retombent sur
    /// `canUse()` : c'est le cas de `Float`, `Stare`, `Swell`, `SlimeJump` et
    /// des buts enderman Take/Leave (dont le tirage aléatoire est donc rejoué
    /// au cleanup, conformément à `Goal.java:9-11`).
    fn goal_can_continue(
        &mut self,
        world: &World,
        goal: Goal,
        in_water: bool,
        player: Option<&PlayerPhysics>,
        holding_wheat: bool,
        view: &EntityView,
        difficulty: i32,
    ) -> bool {
        match goal {
            Goal::Float => in_water || self.in_lava(world),
            Goal::Stare => {
                self.kind == MobKind::Enderman
                    && player
                        .map(|p| {
                            self.distance_sq_to_player(p) <= ENDERMAN_STARE_RANGE_SQ
                                && self.is_looking_at_me(world, p)
                        })
                        .unwrap_or(false)
            }
            Goal::MeleeAttack => self.melee_goal_usable_view(player, Some(view)),
            Goal::Breed => {
                self.ai.mate_pos.is_some()
                    && self.in_love > 0
                    && self.ai.breed_love_time < 60
            }
            Goal::Tempt => self.tempt_usable(player, holding_wheat),
            Goal::Panic => self.ai.walk_target.is_some() && self.ai.walk_timeout > 0,
            Goal::Avoid => self.ai.walk_target.is_some() && self.ai.walk_timeout > 0,
            Goal::Swell => self.swell_usable(player, view),
            Goal::RangedAttack => match self.kind {
                MobKind::SnowGolem => {
                    self.ai.snow_golem_target.is_some()
                        || self
                            .ai
                            .target
                            .and_then(|id| view.find(id))
                            .is_some_and(|t| t.alive && !t.is_player())
                }
                MobKind::Drowned => {
                    self.holds_trident()
                        && player
                            .map(|p| {
                                self.distance_to_player(p) <= ai::follow_range(self.kind)
                            })
                            .unwrap_or(false)
                }
                // `RangedAttackGoal.canContinueToUse` : `canUse() || target
                // vivant && navigation non terminée` ; dans le second terme
                // la cible doit encore être vivante → même condition que
                // `canUse`.
                MobKind::Llama | MobKind::TraderLlama => self
                    .ai
                    .target
                    .and_then(|id| view.find(id))
                    .is_some_and(|t| t.alive),
                _ => false,
            },
            Goal::ShulkerAttack => {
                // `ShulkerAttackGoal` ne surcharge pas `canContinueToUse` →
                // `Goal.canContinueToUse` = `canUse`.
                difficulty != 0
                    && self
                        .ai
                        .target
                        .and_then(|id| view.find(id))
                        .is_some_and(|t| t.alive)
            }
            Goal::ShulkerPeek => {
                // `ShulkerPeekGoal.canContinueToUse` (l. 667-669).
                self.ai.target.is_none()
                    && self.shulker.as_ref().is_some_and(|s| s.peek_time > 0)
            }
            Goal::GuardianAttack => {
                // `GuardianAttackGoal.canContinueToUse` (l. 349-351) :
                // `super.canContinueToUse()` (= canUse) && (elder || cible
                // vivante && d² > 9).
                let Some(t) = self
                    .ai
                    .target
                    .and_then(|id| view.find(id))
                    .filter(|t| t.alive)
                else {
                    return false;
                };
                self.kind == MobKind::ElderGuardian
                    || (t.position - self.position).magnitude2()
                        > GUARDIAN_ATTACK_MIN_RANGE_SQ
            }
            Goal::EatBlock => self.ai.eat_ticks > 0,
            Goal::Leap => !self.on_ground,
            Goal::SlimeJump => self.is_slime(),
            Goal::FollowParent => {
                self.baby
                    && self
                        .ai
                        .parent_pos
                        .map(|p| {
                            let d2 = (p - self.position).magnitude2();
                            d2 >= 9.0 && d2 <= 256.0
                        })
                        .unwrap_or(false)
            }
            Goal::Swim => {
                in_water && self.ai.walk_target.is_some() && self.ai.walk_timeout > 0
            }
            Goal::Wander => {
                self.on_ground
                    && self.ai.walk_target.is_some()
                    && self.ai.walk_timeout > 0
            }
            Goal::FlyingWander => {
                self.ai.walk_target.is_some() && self.ai.walk_timeout > 0
            }
            Goal::RandomLookAround => self.ai.look_ticks >= 0,
            Goal::LookAtPlayer => {
                player
                    .map(|p| {
                        self.distance_sq_to_player(p)
                            <= ai::look_at_player_range(self.kind).powi(2)
                    })
                    .unwrap_or(false)
                    && self.ai.look_at_time > 0
            }
            Goal::TakeBlock => self.enderman_take_block_can_use(),
            Goal::LeaveBlock => self.enderman_leave_block_can_use(),
        }
    }

    /// `Goal.start` : initialisation du but (appelé par `WrappedGoal.start`
    /// quand il passe actif).
    fn goal_start(
        &mut self,
        _world: &World,
        goal: Goal,
        player: Option<&PlayerPhysics>,
        _in_water: bool,
        view: &EntityView,
    ) {
        match goal {
            Goal::Stare => {
                // `EndermanFreezeWhenLookedAt.start` : navigation.stop().
                self.ai.nav.stop();
            }
            Goal::MeleeAttack => {
                // `MeleeAttackGoal.start` : `ticksUntilNextAttack = 0` (le
                // chemin est recalculé par `follow_target` au tick).
                self.ai.attack_cooldown = 0;
            }
            Goal::Swell => {
                // `SwellGoal.start` : navigation.stop(), cible mémorisée
                // (ici le joueur est relu du contexte du tick).
                self.ai.nav.stop();
            }
            Goal::EatBlock => {
                // `EatBlockGoal.start` (l. 88-92) :
                // `eatAnimationTick = adjustedTickDelay(40)` = 20 ;
                // `broadcastEntityEvent(10)` (non émis par le moteur).
                self.ai.eat_ticks =
                    ai::adjusted_tick_delay(Goal::EatBlock.requires_update_every_tick(), 40);
                self.ai.nav.stop();
            }
            Goal::Leap => {
                // `LeapAtTargetGoal.start` (l. 579-587) : impulsion vers la
                // cible + `yd` vertical (`ai::behaviors::leap_velocity`).
                self.run_leap(player, view);
            }
            Goal::FollowParent => {
                // `FollowParentGoal.start` (l. 62-64).
                self.ai.follow_parent_recalc = 0;
            }
            Goal::RandomLookAround => {
                // `RandomLookAroundGoal.start` (l. 613-618) : direction
                // aléatoire (`cos`, `sin` d'un angle 0..2π) et
                // `lookTime = 20 + nextInt(20)`.
                let ang = rand01(&mut self.rng) * std::f32::consts::TAU;
                self.ai.look_dir = Vector3::new(ang.cos(), 0.0, ang.sin());
                self.ai.look_ticks = 20 + rand_int(&mut self.rng, 20) as i32;
            }
            Goal::LookAtPlayer => {
                // `LookAtPlayerGoal.start` (l. 88-90) :
                // `adjustedTickDelay(40 + nextInt(40))` (requires false →
                // `reducedTickDelay`).
                self.ai.look_at_time = ai::adjusted_tick_delay(
                    Goal::LookAtPlayer.requires_update_every_tick(),
                    40 + rand_int(&mut self.rng, 40) as i32,
                );
            }
            Goal::ShulkerAttack => {
                // `ShulkerAttackGoal.start` (l. 547-550) : `attackTime = 20`,
                // `setRawPeekAmount(100)`.
                if let Some(st) = self.shulker.as_mut() {
                    st.attack_time = SHULKER_ATTACK_START_TICKS;
                }
                self.set_shulker_raw_peek(SHULKER_PEEK_OPEN);
            }
            Goal::ShulkerPeek => {
                // `ShulkerPeekGoal.start` (l. 671-674) :
                // `peekTime = adjustedTickDelay(20 × (1 + rand(3)))`,
                // `setRawPeekAmount(30)`.
                let delay = 20 * (1 + rand_int(&mut self.rng, 3) as i32);
                let peek_time = ai::adjusted_tick_delay(
                    Goal::ShulkerPeek.requires_update_every_tick(),
                    delay,
                );
                if let Some(st) = self.shulker.as_mut() {
                    st.peek_time = peek_time;
                }
                self.set_shulker_raw_peek(SHULKER_PEEK_IDLE);
            }
            Goal::GuardianAttack => {
                // `GuardianAttackGoal.start` (l. 357-366) : `attackTime = -10`,
                // navigation.stop(), `setLookAt(target, 90, 90)`,
                // `hasImpulse = true`.
                if let Some(st) = self.guardian.as_mut() {
                    st.attack_time = GUARDIAN_ATTACK_START_TICKS;
                    st.active_target = None;
                    st.client_attack_time = 0;
                    st.look_target = self
                        .ai
                        .target
                        .and_then(|id| view.find(id))
                        .map(EntitySnapshot::eye_position);
                }
                self.ai.nav.stop();
            }
            _ => {}
        }
    }

    /// `Goal.stop` : remise à l'état initial (appelé par `WrappedGoal.stop`).
    fn goal_stop(&mut self, goal: Goal) {
        match goal {
            Goal::MeleeAttack => {
                // `MeleeAttackGoal.stop` : navigation.stop() (la cible du
                // moteur est le joueur ; pas de champ cible à effacer).
                self.ai.nav.stop();
            }
            Goal::Breed => {
                // `BreedGoal.stop` (l. 50-53) : partner = null, loveTime = 0.
                self.ai.breed_love_time = 0;
                self.ai.nav.stop();
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            }
            Goal::Tempt => {
                // `TemptGoal.stop` (l. 81-86) : player = null,
                // navigation.stop(), `calmDown = reducedTickDelay(100)`.
                self.ai.tempt_calm_down = ai::reduced_tick_delay(100);
                self.ai.nav.stop();
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            }
            Goal::Panic | Goal::Avoid | Goal::Swim | Goal::Wander | Goal::FlyingWander => {
                self.ai.walk_target = None;
                self.ai.walk_timeout = 0;
                self.ai.avoid_threat = None;
                self.ai.avoid_speeds = None;
                self.ai.nav.stop();
                self.fly_nav.stop();
                self.flying_control.move_to = false;
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            }
            Goal::Swell => {}
            Goal::RangedAttack => {
                // `RangedAttackGoal.stop` (l. 53-59) : cible nulle, seeTime 0,
                // attackTime -1.
                self.stop_ranged_attack();
                self.ai.nav.stop();
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            }
            Goal::EatBlock => {
                // `EatBlockGoal.stop` (l. 94-96) : eatAnimationTick = 0.
                self.ai.eat_ticks = 0;
            }
            Goal::FollowParent => {
                self.ai.follow_parent_recalc = 0;
                self.ai.nav.stop();
            }
            Goal::LookAtPlayer => {
                // `LookAtPlayerGoal.stop` (l. 92-94) : lookAt = null.
                self.ai.look_at_time = 0;
            }
            Goal::ShulkerAttack => {
                // `ShulkerAttackGoal.stop` (l. 551-553) :
                // `setRawPeekAmount(0)`.
                if let Some(st) = self.shulker.as_mut() {
                    st.look_target = None;
                }
                self.set_shulker_raw_peek(0);
            }
            Goal::ShulkerPeek => {
                // `ShulkerPeekGoal.stop` (l. 675-679) : retour au repos si
                // toujours sans cible.
                if self.ai.target.is_none() {
                    self.set_shulker_raw_peek(0);
                }
            }
            Goal::GuardianAttack => {
                // `GuardianAttackGoal.stop` (l. 368-373) :
                // `setActiveAttackTarget(0)`, `setTarget(null)`,
                // `randomStrollGoal.trigger()`.
                if let Some(st) = self.guardian.as_mut() {
                    st.active_target = None;
                    st.client_attack_time = 0;
                    st.look_target = None;
                    st.attack_time = GUARDIAN_ATTACK_START_TICKS;
                }
                self.ai.target = None;
                self.ai.wander_force_trigger = true;
                self.ai.nav.stop();
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            }
            _ => {}
        }
    }

    /// `Goal.tick` : exécution du but, au rythme décidé par `GoalSelector`
    /// (chaque tick si `requiresUpdateEveryTick`, sinon aux ticks complets).
    fn goal_tick(
        &mut self,
        world: &mut World,
        goal: Goal,
        player: Option<&PlayerPhysics>,
        _holding_wheat: bool,
        in_water: bool,
        difficulty: i32,
        view: &EntityView,
    ) -> Option<f32> {
        match goal {
            // La poussée verticale de `FloatGoal` est appliquée par
            // `apply_physics` (écart documenté : tirage 0.8 non porté).
            Goal::Float => None,
            Goal::Stare => self.run_stare(world, player),
            Goal::MeleeAttack => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_melee(world, player, difficulty, view)
            }
            Goal::Breed => {
                // `BreedGoal.tick` (l. 55-63) : regarde le partenaire,
                // `navigation.moveTo(partner, speed)`, `++loveTime`, puis
                // `breed()` si `loveTime >= adjustedTickDelay(60)` et
                // distance² < 9. La naissance reste résolue par l'app
                // (`breeding::resolve_breeding`).
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.ai.breed_love_time += 1;
                self.run_breed(world);
                if self.ai.breed_love_time
                    >= ai::adjusted_tick_delay(
                        Goal::Breed.requires_update_every_tick(),
                        60,
                    )
                    && self
                        .ai
                        .mate_pos
                        .map(|m| (m - self.position).magnitude2() < 9.0)
                        .unwrap_or(false)
                {
                    // `spawnChildFromBreeding` : cf. `breeding::resolve_breeding`.
                }
                None
            }
            Goal::Tempt => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_tempt(world, player);
                None
            }
            Goal::Panic => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_panic(world);
                None
            }
            Goal::Avoid => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_avoid(world, player);
                None
            }
            Goal::Swell => self.run_swell(player, view),
            Goal::RangedAttack => {
                let _ = self.ranged_goal_tick(world, player, difficulty, view);
                None
            }
            Goal::ShulkerAttack => {
                let _ = self.tick_shulker_attack(world, player, difficulty, view);
                None
            }
            Goal::ShulkerPeek => {
                // `ShulkerPeekGoal.tick` (l. 681-683) : `--peekTime`.
                if let Some(st) = self.shulker.as_mut() {
                    st.peek_time -= 1;
                }
                None
            }
            Goal::GuardianAttack => self.tick_guardian(world, player, difficulty, view),
            Goal::EatBlock => {
                self.run_eat(world);
                None
            }
            // `LeapAtTargetGoal` n'a pas de `tick` : tout est dans `start`.
            Goal::Leap => None,
            Goal::SlimeJump => self.run_slime_jump(in_water, player, view),
            Goal::FollowParent => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_follow_parent(world);
                None
            }
            Goal::Swim => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_swim(world);
                None
            }
            Goal::Wander => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_wander(world);
                None
            }
            Goal::FlyingWander => {
                self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
                self.run_wander(world);
                None
            }
            Goal::RandomLookAround => {
                // `RandomLookAroundGoal.tick` (l. 622-628) : `--lookTime` ;
                // le regard `(x + relX, eyeY, z + relZ)` est appliqué par
                // `update_head` (`Goal::RandomLookAround` actif).
                self.ai.look_ticks -= 1;
                None
            }
            Goal::LookAtPlayer => {
                // `LookAtPlayerGoal.tick` (l. 96-104) : regarde `lookAt` et
                // `--lookTime` (le regard est appliqué par `update_head`).
                if player.is_some() {
                    self.ai.look_at_time -= 1;
                }
                None
            }
            Goal::TakeBlock => {
                self.enderman_take_block_action(world);
                None
            }
            Goal::LeaveBlock => {
                self.enderman_leave_block_action(world);
                None
            }
        }
    }

    /// Portage moteur des sélecteurs de cible (`NearestAttackableTargetGoal`,
    /// `HurtByTargetGoal`) : le joueur est ciblé dans `FOLLOW_RANGE`
    /// (Mob.java:1072, surcharges `ai::follow_range`) ; les mobs neutres ne
    /// ripostent qu'en colère (`NeutralMob`) et l'enderman n'aggro qu'après
    /// 5 ticks de regard (`EnderManLookForPlayerGoal`, EnderMan.java:485-489).
    fn melee_goal_usable(&self, player: Option<&PlayerPhysics>) -> bool {
        self.melee_goal_usable_view(player, None)
    }

    /// `MeleeAttackGoal.canUse`/`canContinueToUse` : la cible est
    /// `Mob.getTarget()` (`AiState::target`) quand le `targetSelector` a
    /// désigné un **mob** ; pour le joueur, le chemin historique (colère /
    /// regard / `FOLLOW_RANGE`) reste appliqué en compatibilité.
    fn melee_goal_usable_view(
        &self,
        player: Option<&PlayerPhysics>,
        view: Option<&EntityView>,
    ) -> bool {
        // Cible mob désignée par le `targetSelector` (`NearestAttackableTargetGoal`,
        // `HurtByTargetGoal`, alertes) : le golem de fer comme les autres.
        if let Some(id) = self.ai.target {
            if !id.is_player() {
                return match view {
                    Some(v) => v.find(id).is_some_and(|t| {
                        t.alive
                            && (t.position - self.position).magnitude2()
                                <= ai::follow_range(self.kind).powi(2)
                    }),
                    // Sans vue (tests isolés), la cible mob du sélecteur est
                    // maintenue par ses buts (`canContinueToUse`).
                    None => true,
                };
            }
        }
        // `NearestAttackableTargetGoal<Mob>` (priorité 3) : le golem poursuit la
        // créature hostile désignée même sans joueur à portée
        // (`IronGolem.java:76-78`), champ de compatibilité `iron_golem_target`.
        if self.kind == MobKind::IronGolem && self.ai.iron_golem_target.is_some() {
            return true;
        }
        let Some(p) = player else { return false };
        if self.distance_to_player(p) > ai::follow_range(self.kind) {
            return false;
        }
        match self.kind {
            MobKind::Enderman => {
                self.ai.stare_ticks >= ENDERMAN_AGGRO_TICKS || self.ai.anger_ticks > 0
            }
            MobKind::ZombifiedPiglin => self.ai.anger_ticks > 0,
            MobKind::Piglin => self.piglin_can_target_player(),
            // `IronGolem.canAttackType` (l. 124-130) : un golem construit par
            // un joueur ne l'attaque jamais (`isPlayerCreated`).
            MobKind::IronGolem => self.ai.anger_ticks > 0 && !self.is_player_created(),
            MobKind::Wolf | MobKind::PolarBear | MobKind::Panda => self.ai.anger_ticks > 0,
            _ => true,
        }
    }

    /// `MeleeAttackGoal` sur une cible **mob** (`Mob.getTarget()` désigné par
    /// le `targetSelector`) : poursuite et coup au contact, dégâts/recul via
    /// `pending_mob_attack` (appliqués par l'app après la boucle).
    fn run_melee_mob(
        &mut self,
        world: &mut World,
        target: &EntitySnapshot,
        difficulty: i32,
    ) {
        let target_pos = target.position;
        let delta = target_pos - self.position;
        self.yaw = yaw_between(self.position, target_pos);
        let range = self.width() * 2.0;
        let reach_sq = range * range + target.width;
        if delta.magnitude2() <= reach_sq {
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
            self.ai.nav.stop();
            if behaviors::has_line_of_sight(
                world,
                self.eye_position(),
                target.eye_position(),
            ) && self.ai.attack_cooldown <= 0
            {
                self.ai.attack_cooldown = ai::adjusted_tick_delay(
                    Goal::MeleeAttack.requires_update_every_tick(),
                    ATTACK_COOLDOWN_TICKS,
                );
                let ravager = self.kind == MobKind::Ravager;
                let golem = self.kind == MobKind::IronGolem;
                if ravager {
                    if let Some(st) = self.ravager.as_mut() {
                        st.attack_ticks = RAVAGER_ATTACK_TICKS;
                    }
                    self.pending_sounds.push("entity.ravager.attack");
                }
                if golem {
                    if let Some(st) = self.iron_golem.as_mut() {
                        st.attack_animation_ticks = IRON_GOLEM_ATTACK_ANIMATION_TICKS;
                    }
                    self.pending_sounds.push("entity.iron_golem.attack");
                }
                let strength = if ravager {
                    RAVAGER_ATTACK_KNOCKBACK
                } else {
                    MELEE_KNOCKBACK
                };
                let mut knockback = projectile::knockback_velocity(
                    target.velocity,
                    target.on_ground,
                    strength,
                    self.position.x - target.position.x,
                    self.position.z - target.position.z,
                );
                if golem {
                    knockback.y += KNOCKBACK_VERTICAL_BOOST;
                }
                let raw = if golem {
                    iron_golem_attack_damage(&mut self.rng)
                } else if ravager {
                    RAVAGER_ATTACK_DAMAGE
                } else if self.kind == MobKind::Piglin {
                    5.0
                } else {
                    ATTACK_DAMAGE_MIN
                        + rand01(&mut self.rng) * (ATTACK_DAMAGE_MAX - ATTACK_DAMAGE_MIN)
                };
                let damage = self.modified_attack_damage(raw);
                // `LivingEntity.doHurtTarget` : `setLastHurtMob(target)`.
                self.ai.last_hurt_mob = Some(target.id);
                self.ai.last_hurt_mob_timestamp = self.age_ticks;
                // `CaveSpider.doHurtTarget` : poison sur la cible mob blessée.
                let poison_ticks = if self.kind == MobKind::CaveSpider {
                    cave_spider_poison_ticks(difficulty)
                } else {
                    0
                };
                self.ai.pending_mob_attack = Some(MobAttack {
                    target: target.index.unwrap_or(0),
                    damage,
                    knockback,
                    poison_ticks,
                });
                let _ = difficulty;
            }
            return;
        }
        let speed = self.movement_speed();
        if !self.follow_target(&*world, target_pos, speed) {
            let breaking = self.can_break_doors()
                && difficulty >= 3
                && self.try_break_door(world, target_pos, difficulty);
            if !breaking && self.can_open_doors() {
                self.try_open_door(world, target_pos);
            }
            self.steer_directly(target_pos, speed);
        }
    }

    /// `EndermanFreezeWhenLookedAt` (EnderMan.java:383-402) : le joueur fixe
    /// l'enderman → il se fige (navigation arrêtée, regard vers le joueur,
    /// `update_head`) ; s'il est déjà aggro (5 ticks de regard ou colère),
    /// `EndermanLookForPlayerGoal.tick` (l. 509-528) greffe la téléportation.
    fn run_stare(&mut self, world: &World, player: Option<&PlayerPhysics>) -> Option<f32> {
        if let Some(p) = player {
            if self.ai.stare_ticks >= ENDERMAN_AGGRO_TICKS || self.ai.anger_ticks > 0 {
                let target = Vector3::new(p.position.x, p.position.y, p.position.z);
                self.enderman_teleport_tick(world, p, target);
            }
        }
        None
    }

    /// `MOVEMENT_SPEED` effectif : `EnderMan.setTarget` ajoute le modificateur
    /// `SPEED_MODIFIER_ATTACKING` (+0.15, EnderMan.java:74) tant qu'il a une
    /// cible. Les autres espèces gardent `MobKind::speed`.
    pub fn movement_speed(&self) -> f32 {
        let base = if self.is_slime() {
            // `Slime.setSize` : `MOVEMENT_SPEED = 0.2 + 0.1 × taille`.
            behaviors::slime_speed(self.size.clamp(1, 127))
        } else if self.kind == MobKind::Enderman && self.is_creepy() {
            self.kind.speed() + 0.15
        } else if self.kind == MobKind::Witch
            && self.witch.map(|w| w.drinking).unwrap_or(false)
        {
            // `SPEED_MODIFIER_DRINKING` : −0.25 additif (Witch.java:46-47) sur
            // une vitesse de base 0.25 → 0.
            (self.kind.speed() + WITCH_DRINKING_SPEED).max(0.0)
        } else if self.kind == MobKind::Ravager {
            self.ravager
                .map(|r| r.speed)
                .unwrap_or(RAVAGER_BASE_SPEED)
        } else {
            self.kind.speed()
        };
        // Effets Speed / Slowness (`MobEffectMovementSpeed` : +20 % / −15 %
        // par niveau sur `MOVEMENT_SPEED`).
        base * crate::physics::player::movement_multiplier(&self.effects)
    }

    /// Dégâts de mêlée avec Force/Faiblesse (`ATTACK_DAMAGE`, `ADDITION` :
    /// `+3 × niveau` / `−4 × niveau`), bornés à 0.
    pub fn modified_attack_damage(&self, base: f32) -> f32 {
        (base + crate::entity::effect::attack_damage_modifier(&self.effects)).max(0.0)
    }

    /// `MeleeAttackGoal` : poursuite dans `FOLLOW_RANGE` (chemin A* autour des
    /// obstacles, poursuite directe en repli), attaque au contact avec cooldown
    /// de 20 ticks (dégâts 2-3) et recul `LivingEntity.knockback(0.4)`. Sans
    /// chemin, les portes s'ouvrent (villageois/vindicator) ou se cassent
    /// (zombies/vindicator en difficulté hard) avant la poursuite directe.
    /// L'enderman y greffe sa téléportation (`EndermanLookForPlayerGoal.tick`,
    /// EnderMan.java:509-528).
    fn run_melee(
        &mut self,
        world: &mut World,
        player: Option<&PlayerPhysics>,
        difficulty: i32,
        view: &EntityView,
    ) -> Option<f32> {
        // Cible mob désignée par le `targetSelector` (`ai.target`) : poursuite
        // et attaque inter-mobs.
        if let Some(id) = self.ai.target {
            if !id.is_player() {
                if let Some(target) = view.find(id).cloned() {
                    self.run_melee_mob(world, &target, difficulty);
                    return None;
                }
            }
        }
        // Golem de fer : une cible monstre (priorité 3 Vanilla) prend le pas
        // sur le joueur ; sinon la mêlée joueur reste conditionnée à la colère
        // (`melee_goal_usable`).
        if self.kind == MobKind::IronGolem {
            if let Some(target) = self.ai.iron_golem_target {
                self.run_iron_golem_melee(world, target);
                return None;
            }
        }
        let Some(p) = player else { return None };
        let target = Vector3::new(p.position.x, p.position.y, p.position.z);
        if self.kind == MobKind::Enderman
            && (self.ai.stare_ticks >= ENDERMAN_AGGRO_TICKS || self.ai.anger_ticks > 0)
        {
            self.enderman_teleport_tick(world, p, target);
        }
        if self.within_attack_reach(p) {
            // `MeleeAttackGoal.canPerformAttack` : `hasLineOfSight(target)` —
            // pas de coup à travers une porte ou un mur.
            let pe = p.eye_position();
            if behaviors::has_line_of_sight(
                world,
                self.eye_position(),
                Vector3::new(pe.x, pe.y, pe.z),
            ) {
                self.yaw = yaw_between(self.position, target);
                if self.ai.attack_cooldown <= 0 {
                    self.ai.attack_cooldown = ai::adjusted_tick_delay(
                        Goal::MeleeAttack.requires_update_every_tick(),
                        ATTACK_COOLDOWN_TICKS,
                    );
                    let ravager = self.kind == MobKind::Ravager;
                    let golem = self.kind == MobKind::IronGolem;
                    if ravager {
                        // `Ravager.doHurtTarget` : `attackTick = 10` + son
                        // (l. 270-275), dégâts 12, recul 1.5.
                        if let Some(st) = self.ravager.as_mut() {
                            st.attack_ticks = RAVAGER_ATTACK_TICKS;
                        }
                        self.pending_sounds.push("entity.ravager.attack");
                    }
                    if golem {
                        // `IronGolem.doHurtTarget` : animation 10 ticks +
                        // `entity.iron_golem.attack` (l. 166-185).
                        if let Some(st) = self.iron_golem.as_mut() {
                            st.attack_animation_ticks = IRON_GOLEM_ATTACK_ANIMATION_TICKS;
                        }
                        self.pending_sounds.push("entity.iron_golem.attack");
                    }
                    // `LivingEntity.hurt` → `knockback(0.4, dx, dz)` : vitesse
                    // absolue (demi-vitesse actuelle + impulsion), appliquée par
                    // l'app après la boucle des mobs.
                    let strength = if ravager {
                        RAVAGER_ATTACK_KNOCKBACK
                    } else {
                        MELEE_KNOCKBACK
                    };
                    let mut knockback = projectile::knockback_velocity(
                        p.velocity,
                        p.on_ground,
                        strength,
                        self.position.x - p.position.x,
                        self.position.z - p.position.z,
                    );
                    if golem {
                        // `doHurtTarget` ajoute `0.4 × (1 − knockbackResistance)`
                        // en vertical après le recul (l. 176-181) ; le joueur a
                        // `KNOCKBACK_RESISTANCE` 0.
                        knockback.y += KNOCKBACK_VERTICAL_BOOST;
                    }
                    self.ai.pending_knockback = Some(knockback);
                    let dmg = if golem {
                        iron_golem_attack_damage(&mut self.rng)
                    } else if ravager {
                        RAVAGER_ATTACK_DAMAGE
                    } else if self.kind == MobKind::Piglin {
                        // `Piglin.ATTACK_DAMAGE` = 5 (Piglin.java:66).
                        5.0
                    } else {
                        ATTACK_DAMAGE_MIN
                            + rand01(&mut self.rng) * (ATTACK_DAMAGE_MAX - ATTACK_DAMAGE_MIN)
                    };
                    let damage = self.modified_attack_damage(dmg);
                    // `CaveSpider.doHurtTarget` (CaveSpider.java:30-49) :
                    // Poison 7 s (Normal) / 15 s (Hard), aucun en Easy.
                    if self.kind == MobKind::CaveSpider && damage > 0.0 {
                        let poison = cave_spider_poison_ticks(difficulty);
                        if poison > 0 {
                            self.pending_player_poison_ticks = poison;
                        }
                    }
                    return Some(damage);
                }
                return None;
            }
        }
        let speed = self.movement_speed();
        // `follow_target` emprunte `world` en lecture ; le chemin échoue
        // derrière une porte fermée → ouverture/casse avant le repli direct.
        if !self.follow_target(&*world, target, speed) {
            // Vanilla : le vindicator a **les deux** buts (BreakDoorGoal 1,
            // RaiderOpenDoorGoal 2). En hard il casse la porte, sinon il
            // l'ouvre ; le zombie n'a que la casse (hard) et le villageois
            // que l'ouverture.
            let breaking = self.can_break_doors()
                && difficulty >= 3
                && self.try_break_door(world, target, difficulty);
            if !breaking && self.can_open_doors() {
                self.try_open_door(world, target);
            }
            self.steer_directly(target, speed);
        }
        None
    }

    /// `MeleeAttackGoal` du golem sur sa cible monstre (`Mob.getTarget()`,
    /// IronGolem.java:76-78) : poursuite à `speedModifier` 1.0 et coup à
    /// `getMeleeAttackRangeSqr` = `(2 × largeur)² + largeur de la cible`
    /// (Mob.java:1352-1359, MeleeAttackGoal.java:135). Le coup passe par
    /// `IronGolem.doHurtTarget` (dégâts 7.5..21.5, recul + poussée verticale).
    fn run_iron_golem_melee(&mut self, world: &World, target: IronGolemTarget) {
        let delta = target.position - self.position;
        self.yaw = yaw_between(self.position, target.position);
        let range = self.width() * 2.0;
        let reach_sq = range * range + target.width;
        if delta.magnitude2() <= reach_sq {
            self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
            self.ai.jump = false;
            self.ai.nav.stop();
            if self.ai.attack_cooldown <= 0 {
                self.ai.attack_cooldown = ai::adjusted_tick_delay(
                    Goal::MeleeAttack.requires_update_every_tick(),
                    ATTACK_COOLDOWN_TICKS,
                );
                if let Some(st) = self.iron_golem.as_mut() {
                    st.attack_animation_ticks = IRON_GOLEM_ATTACK_ANIMATION_TICKS;
                }
                self.pending_sounds.push("entity.iron_golem.attack");
                let raw_damage = iron_golem_attack_damage(&mut self.rng);
                let damage = self.modified_attack_damage(raw_damage);
                let mut knockback = projectile::knockback_velocity(
                    target.velocity,
                    target.on_ground,
                    MELEE_KNOCKBACK,
                    self.position.x - target.position.x,
                    self.position.z - target.position.z,
                );
                knockback.y += KNOCKBACK_VERTICAL_BOOST;
                self.ai.pending_mob_attack = Some(MobAttack {
                    target: target.index,
                    damage,
                    knockback,
                    poison_ticks: 0,
                });
            }
            return;
        }
        let speed = self.movement_speed();
        if !self.follow_target(world, target.position, speed) {
            self.steer_directly(target.position, speed);
        }
    }

    /// Portes cassables : `Zombie.canBreakDoors` (zombie, husk, villageois
    /// zombie, piglin zombifié) et `VindicatorBreakDoorGoal`, en difficulté
    /// **hard** (`BreakDoorGoal.canUse` exige `Difficulty.HARD`).
    fn can_break_doors(&self) -> bool {
        self.ai.can_break_doors
    }

    /// Portes ouvrables : `VillagerOpenDoorGoal`/`RaiderOpenDoorGoal`
    /// (`Villager`, `Vindicator`) et `InteractWithDoor` du Brain de piglin
    /// (`PiglinAi.initCoreActivity`, PiglinAi.java:133-134) qui s'applique à
    /// `AbstractPiglin` (`applyOpenDoorsAbility`, AbstractPiglin.java:39-44).
    /// Pillager ne l'a pas en 1.20.1.
    fn can_open_doors(&self) -> bool {
        matches!(
            self.kind,
            MobKind::Villager | MobKind::Vindicator | MobKind::Piglin | MobKind::PiglinBrute
        )
    }

    /// Cellule **inférieure** d'une porte **en bois** devant le mob, dans l'axe
    /// de `target`, à moins de `reach` blocs. `None` si aucune porte (le fer
    /// n'est ni cassable ni ouvrable par l'IA, `BlockTags.WOODEN_DOORS`).
    fn front_door_cell(
        &self,
        world: &World,
        target: Vector3<f32>,
        reach: f32,
    ) -> Option<(i32, i32, i32)> {
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 1.0e-6 {
            return None;
        }
        let dir = d.normalize();
        let feet_y = self.position.y.floor() as i32;
        let mut dist = 0.4;
        while dist <= reach {
            let x = (self.position.x + dir.x * dist).floor() as i32;
            let z = (self.position.z + dir.z * dist).floor() as i32;
            for y in [feet_y, feet_y + 1] {
                let state = world.get_state_world(x, y, z);
                if !crate::world::block::is_wooden_door(crate::world::block::block_of_state(state))
                {
                    continue;
                }
                let lower_y = match crate::world::block::property(state, "half") {
                    Some("lower") => y,
                    Some("upper") => y - 1,
                    _ => y,
                };
                return Some((x, lower_y, z));
            }
            dist += 0.2;
        }
        None
    }

    /// `BreakDoorGoal.tick` : +1 tick de casse par tick sur la même porte,
    /// destruction à `DOOR_BREAK_TICKS` (240, hard). La progression repart de
    /// zéro si la porte visée change ou disparaît. Vrai si une porte en bois
    /// est effectivement visée ce tick (l'appelant peut alors ne pas ouvrir).
    fn try_break_door(&mut self, world: &mut World, target: Vector3<f32>, difficulty: i32) -> bool {
        if difficulty < 3 {
            self.ai.door_break_pos = None;
            self.ai.door_break_ticks = 0;
            return false;
        }
        let Some(cell) = self.front_door_cell(world, target, DOOR_REACH) else {
            self.ai.door_break_pos = None;
            self.ai.door_break_ticks = 0;
            return false;
        };
        if self.ai.door_break_pos == Some(cell) {
            self.ai.door_break_ticks += 1;
        } else {
            self.ai.door_break_pos = Some(cell);
            self.ai.door_break_ticks = 1;
        }
        if self.ai.door_break_ticks >= DOOR_BREAK_TICKS {
            self.break_door(world, cell);
            self.ai.door_break_pos = None;
            self.ai.door_break_ticks = 0;
        }
        true
    }

    /// Retire les deux moitiés de la porte cassée et invalide le chemin.
    fn break_door(&mut self, world: &mut World, (x, y, z): (i32, i32, i32)) {
        for dy in 0..=1 {
            let state = world.get_state_world(x, y + dy, z);
            if crate::world::block::is_wooden_door(crate::world::block::block_of_state(state)) {
                world.set_block_world(x, y + dy, z, BLOCK_AIR);
            }
        }
        self.ai.nav.stop();
    }

    /// `RaiderOpenDoorGoal`/`OpenDoorGoal` : ouvre les deux moitiés d'une porte
    /// fermée devant `target`. Le moteur ne la referme pas (limite documentée).
    pub(crate) fn try_open_door(&mut self, world: &mut World, target: Vector3<f32>) -> bool {
        if !self.can_open_doors() {
            return false;
        }
        let Some((x, y, z)) = self.front_door_cell(world, target, DOOR_OPEN_REACH) else {
            return false;
        };
        let state = world.get_state_world(x, y, z);
        if crate::world::block::property(state, "open") == Some("true") {
            return false;
        }
        for dy in 0..=1 {
            let state = world.get_state_world(x, y + dy, z);
            if !crate::world::block::is_wooden_door(crate::world::block::block_of_state(state)) {
                continue;
            }
            if let Some(open) = crate::world::block::state_with_over(state, &[("open", "true")]) {
                world.set_state_world(x, y + dy, z, open);
            }
        }
        self.ai.nav.stop();
        true
    }

    /// Téléportation de l'enderman — `EndermanLookForPlayerGoal.tick`
    /// (EnderMan.java:509-528) :
    ///   - joueur fixant l'enderman à `d² < 16` → `teleport()` aléatoire
    ///     ±32 blocs (l. 249-258) ;
    ///   - cible à `d² > 256` → `teleportTowards()` de 16 blocs tous les
    ///     30 ticks (`adjustedTickDelay(30)`, l. 524).
    fn enderman_teleport_tick(&mut self, world: &World, p: &PlayerPhysics, target: Vector3<f32>) {
        let d2 = self.distance_sq_to_player(p);
        if self.is_looking_at_me(world, p) && d2 < ENDERMAN_CLOSE_TELEPORT_SQ {
            if let Some(dest) = behaviors::random_teleport_destination(
                world,
                self.position,
                self.width(),
                self.height(),
                &mut self.rng,
            ) {
                self.position = dest;
                self.ai.nav.stop();
            }
            self.ai.teleport_ticks = 0;
        } else if d2 > ENDERMAN_STARE_RANGE_SQ {
            self.ai.teleport_ticks += 1;
            let teleport_delay = ai::adjusted_tick_delay(
                Goal::Stare.requires_update_every_tick(),
                ENDERMAN_TELEPORT_TICKS,
            );
            if self.ai.teleport_ticks >= teleport_delay {
                self.ai.teleport_ticks = 0;
                if let Some(dest) = behaviors::teleport_towards_destination(
                    world,
                    self.position,
                    target,
                    self.width(),
                    self.height(),
                    &mut self.rng,
                ) {
                    self.position = dest;
                    self.ai.nav.stop();
                }
            }
        } else {
            self.ai.teleport_ticks = 0;
        }
    }

    /// `BreedGoal` (P5c) : rejoint le partenaire assigné (chemin A*), s'arrête
    /// à `BREED_RANGE` (la naissance est résolue par `App::update_mobs`).
    fn run_breed(&mut self, world: &World) {
        let Some(mate) = self.ai.mate_pos else { return };
        let d = Vector3::new(mate.x - self.position.x, 0.0, mate.z - self.position.z);
        if d.magnitude2() < breeding::BREED_RANGE * breeding::BREED_RANGE {
            return;
        }
        let speed = self.kind.speed() * ai::breed_speed(self.kind);
        if !self.follow_target(world, mate, speed) {
            self.steer_directly(mate, speed);
        }
    }

    /// `TemptGoal` (P5c) : suit le joueur qui tient du blé (vitesse ×
    /// `ai::tempt_speed`, Vanilla 0.6-1.4), s'arrête à `TEMPT_STOP` blocs
    /// (Vanilla 2.5).
    fn run_tempt(&mut self, world: &World, player: Option<&PlayerPhysics>) {
        let Some(p) = player else { return };
        let target = Vector3::new(p.position.x, p.position.y, p.position.z);
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < breeding::TEMPT_STOP * breeding::TEMPT_STOP {
            return;
        }
        let speed = self.kind.speed() * ai::tempt_speed(self.kind);
        if !self.follow_target(world, target, speed) {
            self.steer_directly(target, speed);
        }
    }

    /// `PanicGoal` (PanicGoal.java:158-207) : fuit vers une position aléatoire
    /// à ≤ 5 blocs ±4 (jusqu'à 100 ticks après la blessure,
    /// `LivingEntity.java:419`), vitesse × `ai::panic_speed` ; l'incendie et
    /// la recherche d'eau (`lookForWater`, l. 210-215) ne sont pas modélisés.
    fn run_panic(&mut self, world: &World) {
        let Some(target) = self.ai.walk_target else {
            return;
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            self.fly_nav.stop();
            return;
        }
        if self.has_flying_move_control() {
            if (target - self.position).magnitude2() < 0.36 {
                // `canContinueToUse` : navigation terminée (l. 205-207).
                self.ai.walk_target = None;
                self.ai.walk_timeout = 0;
                self.fly_nav.stop();
                return;
            }
            // `PanicGoal.start` : `navigation.moveTo(pos, speedModifier)`.
            let speed_modifier = ai::panic_speed(self.kind);
            self.fly_nav.move_to(target, speed_modifier);
            return;
        }
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 0.36 {
            // `canContinueToUse` : navigation terminée (l. 205-207).
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            return;
        }
        let speed = self.kind.speed() * ai::panic_speed(self.kind);
        if !self.follow_target(world, target, speed) {
            self.steer_directly(target, speed);
        }
    }

    /// `AvoidEntityGoal<Player>` (AvoidEntityGoal.java:271-309) : cible à
    /// l'opposé du joueur (16 blocs ±7), vitesse marche/sprint selon la
    /// distance (< 7 blocs → sprint, l. 302-308). Seule la cible **joueur**
    /// est portée (les esquives d'autres mobs demandent la liste des entités).
    fn run_avoid(&mut self, world: &World, player: Option<&PlayerPhysics>) {
        let Some(target) = self.ai.walk_target else {
            return;
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            return;
        }
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 0.36 {
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            return;
        }
        let threat = self.ai.avoid_threat.or_else(|| {
            player.map(|p| Vector3::new(p.position.x, p.position.y, p.position.z))
        });
        let (walk, sprint) = self.ai.avoid_speeds.unwrap_or_else(|| ai::avoid_speeds(self.kind));
        let mult = match threat {
            Some(t) => {
                let d2 = (t - self.position).magnitude2();
                if d2 < 49.0 {
                    sprint
                } else {
                    walk
                }
            }
            None => walk,
        };
        let speed = self.kind.speed() * mult;
        if !self.follow_target(world, target, speed) {
            self.steer_directly(target, speed);
        }
    }

    /// `SwellGoal` (SwellGoal.java:19-47) + `Creeper.tick`
    /// (Creeper.java:124-148) : la mèche monte de +1/tick tant que la cible
    /// est à ≤ 7 blocs (la ligne de vue n'est pas modélisée), redescend sinon ;
    /// à `maxSwell` (30 ticks = 1.5 s) le creeper explose
    /// (`explodeCreeper`, l. 224-232) : il meurt et le joueur subit les dégâts
    /// d'`Explosion.java:186-198` dans le rayon 3 (visibilité = 1, pas de
    /// destruction de blocs — documenté).
    fn run_swell(
        &mut self,
        player: Option<&PlayerPhysics>,
        view: &EntityView,
    ) -> Option<f32> {
        if self.is_dead() {
            return None; // explosion déjà déclenchée (le creeper est retiré par l'app)
        }
        let target_in_range = self
            .current_target_snapshot(view, player)
            .map(|t| (t.position - self.position).magnitude2() <= CREEPER_DISENGAGE_SQ)
            .unwrap_or(false);
        self.ai.swell_dir = if target_in_range { 1 } else { -1 };
        // `Creeper.tick` (Creeper.java:132-135) : `swell == 0` et direction
        // positive → `CREEPER_PRIMED` (volume 1.0, pitch 0.5).
        if self.ai.swell == 0 && self.ai.swell_dir > 0 {
            self.pending_mob_sounds.push(("entity.creeper.primed", 1.0));
        }
        self.ai.swell = (self.ai.swell + self.ai.swell_dir).clamp(0, CREEPER_MAX_SWELL);
        if self.ai.swell >= CREEPER_MAX_SWELL {
            self.health = 0.0;
            // `Creeper.explodeCreeper` (Creeper.java:224-232) fait `discard()`
            // immédiatement : pas de bascule de mort, le retrait a lieu au
            // prochain `update_mobs` (`death_time` déjà à 20). Le rayon vaut
            // `explosionRadius × (isPowered ? 2 : 1)` (l. 226-228).
            self.death_time = DEATH_TICKS;
            let radius = self.creeper_explosion_radius();
            return player.map(|p| behaviors::explosion_damage(self.position, p, radius));
        }
        None
    }

    /// `EatBlockGoal.tick` (EatBlockGoal.java:106-129) : décompte de
    /// l'animation (20 ticks de but = 40 ticks de monde à cadence 1/2, l.
    /// 63/89) ; à `adjustedTickDelay(4)` = 2 (l. 108), herbe haute aux pieds
    /// détruite, sinon bloc d'herbe dessous → terre
    /// (l. 110-125). Le garde `mobGriefing` (l. 111/119) n'est pas consulté
    /// (`Mob::tick` n'avait pas accès aux règles lors du portage initial) et
    /// `mob.ate()` (repousse de laine) n'est pas porté — documentés.
    fn run_eat(&mut self, world: &mut World) {
        self.ai.eat_ticks = (self.ai.eat_ticks - 1).max(0);
        let eat_at_tick = ai::adjusted_tick_delay(Goal::EatBlock.requires_update_every_tick(), 4);
        if self.ai.eat_ticks != eat_at_tick {
            return;
        }
        let x = self.position.x.floor() as i32;
        let y = self.position.y.floor() as i32;
        let z = self.position.z.floor() as i32;
        if world.get_block_world(x, y, z) == BLOCK_GRASS_PLANT {
            world.set_block_world(x, y, z, BLOCK_AIR);
        } else if world.get_block_world(x, y - 1, z) == BLOCK_GRASS_BLOCK {
            world.set_block_world(x, y - 1, z, BLOCK_DIRT);
        }
    }

    /// `LeapAtTargetGoal.start` (LeapAtTargetGoal.java:579-587) : élan de
    /// `0.4` vers la cible (× 0.2 de la vitesse courante) + `yd` vertical
    /// (0.3 chat/ocelot, 0.4 autres — `ai::leap_velocity`).
    fn run_leap(&mut self, player: Option<&PlayerPhysics>, view: &EntityView) {
        let Some(t) = self.current_target_snapshot(view, player) else {
            return;
        };
        let target = t.position;
        let mut dir = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if dir.magnitude2() > 1.0e-7 {
            dir = dir.normalize() * 0.4 + Vector3::new(self.velocity.x, 0.0, self.velocity.z) * 0.2;
        }
        self.velocity.x = dir.x;
        self.velocity.z = dir.z;
        self.velocity.y = ai::behaviors::leap_velocity(self.kind);
        self.on_ground = false;
    }

    /// Slime/magma cube : `SlimeMoveControl.tick` (Slime.java:429-475) +
    /// `Slime.getJumpDelay` (l. 149-151) — saut tous les `rand(20)+10` ticks
    /// (÷3 en attaque l. 458-463, ×4 magma l. 60-62) à `getJumpPower` 0.42
    /// (+`0.1·taille` magma, l. 64-68) ; direction vers la cible
    /// (`SlimeAttackGoal`, l. 337-379) ou aléatoire toutes les 40-100 ticks
    /// (`SlimeRandomDirectionGoal`, l. 477-505) ; dans l'eau,
    /// `SlimeFloatGoal` (l. 379-417) : 80 % de saut, vitesse ×1.2. Dégâts de
    /// contact : `dealDamage` (l. 209-233), `d² < (0.6·taille)²`, dégâts =
    /// `ATTACK_DAMAGE` = taille (+2 magma, MagmaCube.java:82-84).
    fn run_slime_jump(
        &mut self,
        in_water: bool,
        player: Option<&PlayerPhysics>,
        view: &EntityView,
    ) -> Option<f32> {
        self.ai.desired = Vector3::new(0.0, 0.0, 0.0);
        let magma = self.kind == MobKind::MagmaCube;
        let speed = behaviors::slime_speed(self.size);
        let target_snapshot = self.current_target_snapshot(view, player);
        let target = target_snapshot.as_ref().map(|t| t.position);
        let follow = ai::follow_range(self.kind);
        let attacking = target
            .map(|t| (t - self.position).magnitude2() <= follow * follow)
            .unwrap_or(false);
        let dir = if attacking {
            let t = target.unwrap();
            let d = Vector3::new(t.x - self.position.x, 0.0, t.z - self.position.z);
            if d.magnitude2() > 1.0e-6 {
                d.normalize()
            } else {
                Vector3::new(0.0, 0.0, 0.0)
            }
        } else {
            if self.ai.slime_dir_timer <= 0 {
                self.ai.slime_dir_timer = 40 + rand_int(&mut self.rng, 60) as i32;
                self.ai.slime_yaw = rand01(&mut self.rng) * 360.0;
            }
            let rad = self.ai.slime_yaw.to_radians();
            Vector3::new(rad.cos(), 0.0, rad.sin())
        };
        if self.ai.slime_dir_timer > 0 {
            self.ai.slime_dir_timer -= 1;
        }

        if in_water {
            // `SlimeFloatGoal.tick` (l. 399-409).
            if rand01(&mut self.rng) < 0.8 {
                self.velocity.y = behaviors::slime_jump_power(magma, self.size);
            }
            self.ai.desired = dir * (1.2 * speed);
        } else if self.on_ground {
            if self.ai.jump_delay <= 0 {
                self.ai.jump_delay = behaviors::slime_jump_delay(&mut self.rng, magma, attacking);
                self.velocity.y = behaviors::slime_jump_power(magma, self.size);
                self.on_ground = false;
                self.ai.desired = dir * speed;
            } else {
                // En attente du saut : `zza = 0` (l. 464-468).
                self.ai.jump_delay -= 1;
            }
        } else {
            self.ai.desired = dir * speed;
        }

        if attacking && self.ai.attack_cooldown <= 0 {
            let t = target.unwrap();
            let d2 = (t - self.position).magnitude2();
            let reach = 0.6 * self.size as f32;
            if d2 < reach * reach {
                self.ai.attack_cooldown = ai::adjusted_tick_delay(
                    Goal::SlimeJump.requires_update_every_tick(),
                    ATTACK_COOLDOWN_TICKS,
                );
                let damage = self
                    .modified_attack_damage(behaviors::slime_attack_damage(magma, self.size));
                if let Some(snap) = target_snapshot.as_ref() {
                    if !snap.is_player() {
                        let knockback = projectile::knockback_velocity(
                            snap.velocity,
                            snap.on_ground,
                            MELEE_KNOCKBACK,
                            self.position.x - snap.position.x,
                            self.position.z - snap.position.z,
                        );
                        self.ai.last_hurt_mob = Some(snap.id);
                        self.ai.last_hurt_mob_timestamp = self.age_ticks;
                        self.ai.pending_mob_attack = Some(MobAttack {
                            target: snap.index.unwrap_or(0),
                            damage,
                            knockback,
                            poison_ticks: 0,
                        });
                        return None;
                    }
                }
                return Some(damage);
            }
        }
        None
    }

    /// `FollowParentGoal.tick` (FollowParentGoal.java:380-385) : rejoint
    /// `ai.parent_pos` (rempli par `entity::ai::assign_parents`) à
    /// `ai::follow_parent_speed`, s'arrête à moins de 3 blocs (l. 368).
    fn run_follow_parent(&mut self, world: &World) {
        // `FollowParentGoal.tick` (l. 70-75) : `if (--timeToRecalcPath <= 0)
        // timeToRecalcPath = adjustedTickDelay(10);`. Écart : le
        // `PathNavigation` du moteur n'a pas de tick séparé, `follow_target`
        // est donc appelé à chaque tick du but pour suivre le chemin.
        self.ai.follow_parent_recalc -= 1;
        if self.ai.follow_parent_recalc <= 0 {
            self.ai.follow_parent_recalc = ai::adjusted_tick_delay(
                Goal::FollowParent.requires_update_every_tick(),
                10,
            );
        }
        let Some(parent) = self.ai.parent_pos else {
            return;
        };
        let d = Vector3::new(parent.x - self.position.x, 0.0, parent.z - self.position.z);
        if d.magnitude2() < 9.0 {
            return;
        }
        let speed = self.kind.speed() * ai::follow_parent_speed(self.kind);
        if !self.follow_target(world, parent, speed) {
            self.steer_directly(parent, speed);
        }
    }

    /// Nage : `AbstractFish.FishSwimGoal` (`RandomSwimmingGoal(1.0, 40)`,
    /// AbstractFish.java:186-197), `RandomSwimmingGoal` (dauphin, l. 294) et
    /// `Squid.SquidRandomMovementGoal` (Squid.java:271-294) : cible d'eau
    /// aléatoire à ≤ 10 blocs ±7, re-choisie toutes les `ai::swim_interval`
    /// ticks ; vitesse `ai::swim_speed`.
    fn run_swim(&mut self, world: &World) {
        let Some(target) = self.ai.walk_target else {
            return;
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            // `RandomStrollGoal.canContinueToUse` : navigation terminée
            // (ici timeout anti-blocage).
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            return;
        }
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 0.36 {
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            return;
        }
        let speed = behaviors::swim_speed(self.kind);
        if !self.follow_target(world, target, speed) {
            self.steer_directly(target, speed);
        }
    }

    /// `WaterAvoidingRandomStrollGoal` / `RandomStrollGoal` simplifiés : cible
    /// aléatoire à ±10 blocs **atteignable par A*** (jusqu'à
    /// `WANDER_TARGET_TRIES` essais), marche à 75 % de la vitesse (Vanilla
    /// varie de 0.4 à 1.0 selon le mob — écart documenté), pause de 1-3 s à
    /// l'arrivée. Un délai de 200 ticks abandonne une cible inaccessible.
    fn run_wander(&mut self, world: &World) {
        let Some(target) = self.ai.walk_target else {
            return;
        };
        self.ai.walk_timeout -= 1;
        if self.ai.walk_timeout <= 0 {
            // Cible inaccessible (mur, falaise) : abandon + pause.
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.wander_pause = WANDER_PAUSE_MIN;
            self.ai.nav.stop();
            self.fly_nav.stop();
            return;
        }
        if self.has_flying_move_control() {
            // Vol : `FlyingPathNavigation.moveTo(x, y, z, 1.0)` (le tick de
            // navigation pose `FlyingMoveControl.setWantedPosition`).
            if (target - self.position).magnitude2() < 0.36 {
                self.ai.walk_target = None;
                self.ai.walk_timeout = 0;
                self.fly_nav.stop();
                self.ai.wander_pause =
                    WANDER_PAUSE_MIN + rand_int(&mut self.rng, WANDER_PAUSE_SPAN as u32) as i32;
                return;
            }
            self.fly_nav.move_to(target, 1.0);
            return;
        }
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() < 0.36 {
            // Arrivé (< 0.6 bloc) : pause puis nouvelle cible.
            self.ai.walk_target = None;
            self.ai.walk_timeout = 0;
            self.ai.nav.stop();
            self.ai.wander_pause =
                WANDER_PAUSE_MIN + rand_int(&mut self.rng, WANDER_PAUSE_SPAN as u32) as i32;
            return;
        }
        let speed = self.kind.speed() * 0.75;
        if !self.follow_target(world, target, speed) {
            self.steer_directly(target, speed);
        }
    }

    /// Choisit une cible d'errance **atteignable** : quelques essais hors de
    /// l'eau, validés par une recherche A* (un trou > 4 blocs ou un mur sans
    /// passage est rejeté).
    fn pick_wander_target(&mut self, world: &World) -> Option<Vector3<f32>> {
        behaviors::pick_random_target(
            world,
            self.position,
            self.width(),
            self.height(),
            &mut self.rng,
            WANDER_RANGE,
            WANDER_MIN,
            0,
            WANDER_TARGET_TRIES,
            false,
        )
    }

    /// Suit le chemin A* vers `target` (recalculé par `PathNavigation`) ; pose
    /// la vitesse voulue et le saut. Faux si aucun chemin actif (repli direct).
    pub(crate) fn follow_target(
        &mut self,
        world: &World,
        target: Vector3<f32>,
        speed: f32,
    ) -> bool {
        let goal = Node::from_pos(target);
        if !self
            .ai
            .nav
            .ensure_path(world, self.width(), self.height(), self.position, goal)
        {
            return false;
        }
        let (desired, jump) =
            self.ai
                .nav
                .follow(self.position, self.on_ground, speed, self.width());
        self.ai.jump = jump;
        if desired.magnitude2() > 1.0e-6 {
            self.ai.desired = desired;
            self.yaw = yaw_between(self.position, self.position + desired);
        }
        true
    }

    /// Poursuite directe P5a (sans chemin) : cap et vitesse vers la cible.
    pub(crate) fn steer_directly(&mut self, target: Vector3<f32>, speed: f32) {
        let d = Vector3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
        if d.magnitude2() > 1.0e-6 {
            let dir = d.normalize();
            self.ai.desired = Vector3::new(dir.x * speed, 0.0, dir.z * speed);
            self.yaw = yaw_between(self.position, target);
        }
    }

    /// Vrai si le joueur est au contact (AABB du mob gonflée de 0.5, tolérance
    /// verticale de 1 bloc) — `MeleeAttackGoal.canPerformAttack`.
    fn within_attack_reach(&self, p: &PlayerPhysics) -> bool {
        let a = self.aabb();
        let b = p.aabb();
        a.min.x - ATTACK_INFLATE < b.max.x
            && a.max.x + ATTACK_INFLATE > b.min.x
            && a.min.z - ATTACK_INFLATE < b.max.z
            && a.max.z + ATTACK_INFLATE > b.min.z
            && a.min.y - 1.0 < b.max.y
            && a.max.y + 1.0 > b.min.y
    }

    fn distance_to_player(&self, p: &PlayerPhysics) -> f32 {
        let d = Vector3::new(
            p.position.x - self.position.x,
            p.position.y - self.position.y,
            p.position.z - self.position.z,
        );
        d.magnitude()
    }

    fn distance_sq_to_player(&self, p: &PlayerPhysics) -> f32 {
        let d = Vector3::new(
            p.position.x - self.position.x,
            p.position.y - self.position.y,
            p.position.z - self.position.z,
        );
        d.magnitude2()
    }

    /// Le joueur regarde-t-il les yeux du mob ? — `EnderMan.isLookingAtMe`
    /// (EnderMan.java:200-210), cf. `ai::behaviors::is_looking_at` (regard +
    /// ligne de vue).
    fn is_looking_at_me(&self, world: &World, p: &PlayerPhysics) -> bool {
        behaviors::is_looking_at(world, self.eye_position(), p)
    }

    /// `Attributes.FLYING_SPEED` effectif (blocs/tick) : `MobKind::flying_speed`
    /// (défaut 0.4 ; Bee/Wither 0.6 ; Parrot 0.4). Lu par `FlyingMoveControl`
    /// tant que le mob n'est pas au sol (`FlyingMoveControl.java:29-33`).
    pub fn flying_speed(&self) -> f32 {
        self.kind.flying_speed()
    }

    /// `Entity.isNoGravity()` (Entity.java:1098-1100).
    pub fn is_no_gravity(&self) -> bool {
        self.no_gravity
    }

    /// `Entity.setNoGravity(boolean)` (Entity.java:1102-1104).
    pub fn set_no_gravity(&mut self, no_gravity: bool) {
        self.no_gravity = no_gravity;
    }

    /// Espèces pilotées par le `FlyingMoveControl` générique (perroquet
    /// `(10,false)`, abeille `(20,true)`, wither `(10,false)`). Le Ghast, le
    /// Phantom et le Vex ont leur propre contrôle (`GhastMoveControl`,
    /// `PhantomMoveControl`, `VexMoveControl`), la chauve-souris vole par
    /// `customServerAiStep`.
    pub fn has_flying_move_control(&self) -> bool {
        matches!(self.kind, MobKind::Parrot | MobKind::Bee | MobKind::Wither)
    }

    /// Sous-classe Vanilla `FlyingMob` (Ghast, Phantom) : `travel` surchargé
    /// sans gravité, friction 0.91 et `checkFallDamage` vide.
    pub fn is_flying_mob(&self) -> bool {
        matches!(self.kind, MobKind::Ghast | MobKind::Phantom)
    }

    /// `Bat.isResting()` (Bat.java:100-102) ; faux pour les autres espèces.
    pub fn is_resting(&self) -> bool {
        self.bat.map(|b| b.resting).unwrap_or(false)
    }

    /// `Bat.setResting(boolean)` (Bat.java:104-112).
    pub fn set_resting(&mut self, resting: bool) {
        if let Some(b) = self.bat.as_mut() {
            b.resting = resting;
        }
    }

    /// `FlyingMoveControl.setWantedPosition` (via `MoveControl.java:26-34`).
    pub fn set_flight_wanted(&mut self, target: Vector3<f32>, speed_modifier: f32) {
        self.flying_control
            .set_wanted_position(target.x, target.y, target.z, speed_modifier);
    }

    /// `FlyingMoveControl.tick` (FlyingMoveControl.java:16-51) : consomme
    /// `MOVE_TO` → `WAIT`, pose `noGravity(true)`, oriente le lacet (rotlerp
    /// 90°), calcule `f1 = speedModifier × (onGround ? MOVEMENT_SPEED :
    /// FLYING_SPEED)`, `setSpeed(f1)` (`zza = f1`), tangage borné `maxTurn` et
    /// `yya = ±f1`; en `WAIT`, `hoversInPlace == false` remet `noGravity` à
    /// faux et `yya = zza = 0`.
    fn tick_flying_move_control(&mut self) {
        if self.flying_control.move_to {
            self.flying_control.move_to = false;
            self.no_gravity = true;
            let d0 = self.flying_control.wanted.x - self.position.x;
            let d1 = self.flying_control.wanted.y - self.position.y;
            let d2 = self.flying_control.wanted.z - self.position.z;
            let d3 = d0 * d0 + d1 * d1 + d2 * d2;
            if d3 < MOVE_CONTROL_MIN_SPEED_SQR {
                self.flying_control.yya = 0.0;
                self.flying_control.zza = 0.0;
                return;
            }
            let target_yaw = d2.atan2(d0).to_degrees().rem_euclid(360.0);
            self.yaw = mth_rotlerp(self.yaw, target_yaw, 90.0);
            let f1 = if self.on_ground {
                self.flying_control.speed_modifier * self.movement_speed()
            } else {
                self.flying_control.speed_modifier * self.flying_speed()
            };
            self.flying_control.speed = f1;
            // `Mob.setSpeed(f1)` : `super.setSpeed(f1)` + `setZza(f1)`.
            self.flying_control.zza = f1;
            let d4 = (d0 * d0 + d2 * d2).sqrt();
            if d1.abs() > 1.0e-5 || d4.abs() > 1.0e-5 {
                let target_pitch = -(d1.atan2(d4).to_degrees());
                self.head_pitch = mth_rotlerp(
                    self.head_pitch,
                    target_pitch,
                    self.flying_control.max_turn as f32,
                );
                self.flying_control.yya = if d1 > 0.0 { f1 } else { -f1 };
            }
        } else {
            if !self.flying_control.hovers_in_place {
                self.no_gravity = false;
            }
            self.flying_control.yya = 0.0;
            self.flying_control.zza = 0.0;
        }
    }

    /// `FlyingPathNavigation.tick` simplifiée : pousse la cible de `fly_nav`
    /// dans `FlyingMoveControl.setWantedPosition` (`FlyPathNavigation` →
    /// `MoveControl`, FlyingPathNavigation.java:53-77).
    fn tick_flying_navigation(&mut self, world: &World) {
        let aabb = self.aabb();
        if let Some((target, speed_modifier)) = self.fly_nav.tick(world, &aabb, self.position) {
            self.flying_control.set_wanted_position(
                target.x,
                target.y,
                target.z,
                speed_modifier,
            );
        }
    }

    /// `Entity.moveRelative(amount, input)` (Entity.java:1308-1323) en
    /// convention de lacet moteur (`yaw_between` : 0 = +X, 90 = +Z).
    fn move_relative_input(&mut self, amount: f32, input: Vector3<f32>) {
        let len2 = input.x * input.x + input.y * input.y + input.z * input.z;
        if len2 < 1.0e-7 {
            return;
        }
        let v = if len2 > 1.0 {
            input / len2.sqrt()
        } else {
            input
        };
        let v = v * amount;
        let rad = self.yaw.to_radians();
        let (sin, cos) = rad.sin_cos();
        // `getInputVector` Vanilla avec yRot = yaw_moteur − 90°.
        self.velocity.x += v.x * sin + v.z * cos;
        self.velocity.y += v.y;
        self.velocity.z += v.z * sin - v.x * cos;
    }

    /// Animation de marche (`LivingEntity.calculateEntityAnimation`).
    fn update_walk_animation(&mut self, moved: Vector3<f32>) {
        let horiz = (moved.x * moved.x + moved.z * moved.z).sqrt();
        let target = (horiz * 4.0).min(1.0);
        self.limb_swing_amount += (target - self.limb_swing_amount) * 0.4;
        self.limb_swing += self.limb_swing_amount;
    }

    /// `LivingEntity.travel` pour les espèces à `FlyingMoveControl`
    /// (perroquet, abeille, wither) : gravité conditionnelle `!isNoGravity`
    /// (soustraction 0.08, `× 0.98` vertical), friction horizontale `× 0.91`
    /// en l'air / `× friction × 0.91` au sol, entrée `yya`/`zza` accélérée par
    /// `moveRelative` (0.02 en l'air ; `speed × 0.216 / friction³` au sol),
    /// puis déplacement par le balayage moteur.
    ///
    /// Écarts documentés : friction de bloc constante 0.6 (le moteur n'a pas
    /// de friction par bloc), Lévitation/Vision nocturne non modélisées, branche
    /// eau/lave simplifiée (traînée 0.8 / 0.5, gravité immergée 0.005, poussée
    /// `FloatGoal` 0.04).
    fn apply_flying_control_physics(&mut self, world: &World, in_water: bool) {
        if in_water {
            if self.ai.goal_is_active(Goal::Float) {
                self.velocity.y += WATER_UP_PUSH;
            }
            let input = Vector3::new(
                0.0,
                self.flying_control.yya,
                self.flying_control.zza * 0.98,
            );
            self.move_relative_input(0.02, input);
            let moved = self.move_and_collide(world);
            self.velocity.x *= 0.8;
            self.velocity.z *= 0.8;
            self.velocity.y *= 0.8;
            if !self.no_gravity {
                self.velocity.y -= WATER_GRAVITY;
            }
            self.update_walk_animation(moved);
            return;
        }
        if self.in_lava(world) {
            let input = Vector3::new(
                0.0,
                self.flying_control.yya,
                self.flying_control.zza * 0.98,
            );
            self.move_relative_input(0.02, input);
            let moved = self.move_and_collide(world);
            self.velocity.x *= 0.5;
            self.velocity.z *= 0.5;
            self.velocity.y = (self.velocity.y - WATER_GRAVITY) * 0.8;
            self.update_walk_animation(moved);
            return;
        }
        let block_friction = DEFAULT_BLOCK_FRICTION;
        let on_ground = self.on_ground;
        let input = Vector3::new(
            0.0,
            self.flying_control.yya,
            self.flying_control.zza * 0.98,
        );
        let input_scale = if on_ground {
            // `LivingEntity.getFrictionInfluencedSpeed` : `speed × 0.216 / f³`
            // avec `speed = flying_control.speed` posé par `Mob.setSpeed(f1)`.
            self.flying_control.speed * (0.21600002 / (block_friction * block_friction * block_friction))
        } else {
            // `getFlyingSpeed()` : 0.02 (hors cavalier joueur).
            0.02
        };
        self.move_relative_input(input_scale, input);
        let moved = self.move_and_collide(world);
        let f3 = if on_ground {
            block_friction * 0.91
        } else {
            0.91
        };
        let mut d2 = self.velocity.y;
        if !self.no_gravity {
            d2 -= LIVING_GRAVITY;
        }
        self.velocity.x *= f3;
        self.velocity.z *= f3;
        self.velocity.y = d2 * 0.98;
        self.update_walk_animation(moved);
    }

    /// `FlyingMob.travel` (FlyingMob.java:15-39) pour Ghast et Phantom :
    /// aucune gravité (la vitesse verticale vient de `GhastMoveControl` /
    /// `PhantomMoveControl`), eau → `moveRelative(0.02)` + `× 0.8`, lave →
    /// `× 0.5`, sinon `moveRelative(0.02 en l'air / 0.1×f1 au sol)`, `move`,
    /// puis `× 0.91` (ou `friction × 0.91` au sol) sur les **trois** axes.
    /// `checkFallDamage` est vide (FlyingMob.java:11-12) : aucune chute
    /// n'inflige de dégâts (le moteur n'a pas de dégâts de chute pour les
    /// mobs ; écart documenté).
    fn apply_flying_mob_travel(&mut self, world: &World, in_water: bool) {
        let input = Vector3::new(
            0.0,
            self.flying_control.yya,
            self.flying_control.zza * 0.98,
        );
        if in_water {
            self.move_relative_input(0.02, input);
            let moved = self.move_and_collide(world);
            self.velocity *= 0.8;
            self.update_walk_animation(moved);
        } else if self.in_lava(world) {
            self.move_relative_input(0.02, input);
            let moved = self.move_and_collide(world);
            self.velocity *= 0.5;
            self.update_walk_animation(moved);
        } else {
            let mut f = 0.91f32;
            if self.on_ground {
                f = DEFAULT_BLOCK_FRICTION * 0.91;
            }
            let f1 = 0.16277137f32 / (f * f * f);
            let mut f_drag = 0.91f32;
            if self.on_ground {
                f_drag = DEFAULT_BLOCK_FRICTION * 0.91;
            }
            self.move_relative_input(if self.on_ground { 0.1 * f1 } else { 0.02 }, input);
            let moved = self.move_and_collide(world);
            self.velocity *= f_drag;
            self.update_walk_animation(moved);
        }
    }

    /// `Parrot.calculateFlapping` (Parrot.java:200-222, fin de `aiStep`) :
    /// hors du sol et en descente, la vitesse verticale est amortie `× 0.6`.
    fn parrot_fall_drag(&mut self) {
        if !self.on_ground && self.velocity.y < 0.0 {
            self.velocity.y *= 0.6;
        }
    }

    /// Physique d'un tick : vitesse horizontale voulue (ou freinage), gravité /
    /// flottabilité, saut demandé par le chemin, déplacement avec balayage +
    /// pas automatique, animation.
    fn apply_physics(&mut self, world: &World, in_water: bool) {
        // `FloatGoal` : poussée vers la surface dans l'eau.
        if in_water && self.ai.goal_is_active(Goal::Float) {
            self.velocity.y += WATER_UP_PUSH;
        }

        let desired = self.ai.desired;
        if desired.x != 0.0 || desired.z != 0.0 {
            self.velocity.x = desired.x;
            self.velocity.z = desired.z;
        } else {
            let f = if self.on_ground {
                GROUND_FRICTION
            } else {
                AIR_FRICTION
            };
            self.velocity.x *= f;
            self.velocity.z *= f;
            if self.velocity.x.abs() < physics::MIN_MOVEMENT_DISTANCE {
                self.velocity.x = 0.0;
            }
            if self.velocity.z.abs() < physics::MIN_MOVEMENT_DISTANCE {
                self.velocity.z = 0.0;
            }
        }

        if in_water {
            self.velocity.y = (self.velocity.y - WATER_GRAVITY) * WATER_DRAG;
        } else {
            self.velocity.y = (self.velocity.y - physics::GRAVITY) * physics::VERTICAL_DRAG;
            if self.velocity.y < physics::TERMINAL_VELOCITY {
                self.velocity.y = physics::TERMINAL_VELOCITY;
            }
        }

        // Poisson hors de l'eau : `AbstractFish.aiStep` (AbstractFish.java:27-36)
        // fait sursauter le poisson au sol (vy +0.4, dérive ±0.05).
        if !in_water && self.on_ground && self.is_fish() {
            self.velocity.y = FISH_FLOP_VELOCITY;
            self.velocity.x += (rand01(&mut self.rng) * 2.0 - 1.0) * 0.05;
            self.velocity.z += (rand01(&mut self.rng) * 2.0 - 1.0) * 0.05;
            self.on_ground = false;
        }

        // Saut demandé par le chemin (`LivingEntity.jumpFromGround`) : appliqué
        // **avant le déplacement** pour conserver l'apex Vanilla (~1.25 bloc),
        // après la gravité du tick comme `LivingEntity.travel`.
        if self.ai.jump && self.on_ground && !in_water {
            // `LivingEntity.getJumpPower` : +0,1 × niveau avec Jump Boost.
            self.velocity.y = crate::physics::player::jump_velocity(
                &self.effects,
                physics::JUMP_VELOCITY,
                1.0,
            );
            self.on_ground = false;
        }
        self.ai.jump = false;

        let moved = self.move_and_collide(world);

        // Animation de marche Vanilla (`WalkAnimationState.update(f, 0.4)`,
        // f = distance horizontale × 4 bornée à 1).
        let horiz = (moved.x * moved.x + moved.z * moved.z).sqrt();
        let target = (horiz * 4.0).min(1.0);
        self.limb_swing_amount += (target - self.limb_swing_amount) * 0.4;
        self.limb_swing += self.limb_swing_amount;
    }

    /// Déplacement + résolution de collisions : balayage Vanilla
    /// (`sweep_movement`), puis pas automatique de 0.6 au sol si bloqué ;
    /// grimpe d'araignée si bloquée horizontalement (`Spider.java:79-82`,
    /// `LivingEntity.java:2149-2151`). L'AABB ne traverse jamais le sol
    /// (balayage Y).
    fn move_and_collide(&mut self, world: &World) -> Vector3<f32> {
        // `Entity.move` : si `stuckSpeedMultiplier.lengthSqr() > 1e-7`, le
        // déplacement est multiplié par le facteur (buisson à baies 0,8/0,75/
        // 0,8, poudreuse 0,9/1,5/0,9) puis la vitesse est remise à zéro.
        let mut delta = self.velocity;
        if crate::world::block::environment::consume_stuck_speed(
            &mut delta,
            &mut self.stuck_speed_multiplier,
        ) {
            self.velocity = Vector3::new(0.0, 0.0, 0.0);
        }
        let aabb = self.aabb();
        let disp = sweep_movement(world, &aabb, delta);

        let blocked_x = (delta.x - disp.x).abs() > EPSILON;
        let blocked_z = (delta.z - disp.z).abs() > EPSILON;
        self.horizontal_collision = blocked_x || blocked_z;
        let mut total = disp;
        let mut stepped = false;
        if self.on_ground && (blocked_x || blocked_z) {
            if let Some(step) = self.try_step_up(world) {
                total = step;
                stepped = true;
            }
        }

        self.position += total;

        let falling = delta.y < 0.0;
        self.on_ground = falling && total.y > delta.y + EPSILON;

        if (total.x - delta.x).abs() > EPSILON {
            self.velocity.x = 0.0;
        }
        if (total.z - delta.z).abs() > EPSILON {
            self.velocity.z = 0.0;
        }
        if delta.y < 0.0 && (total.y - delta.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }
        if delta.y > 0.0 && (total.y - delta.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }

        // Grimpe : collision horizontale → `onClimbable` (araignée), vitesse
        // verticale 0.2 pour le tick suivant et borne horizontale 0.15
        // (`LivingEntity.java:2149-2151`, `handleOnClimbable` l. 2172-2185).
        // Appliqué après la résolution (Vanilla le fait après `move`).
        if self.can_climb() && (blocked_x || blocked_z) && !stepped {
            self.velocity.y = CLIMB_VELOCITY;
            self.velocity.x = self
                .velocity
                .x
                .clamp(-CLIMB_HORIZONTAL_MAX, CLIMB_HORIZONTAL_MAX);
            self.velocity.z = self
                .velocity
                .z
                .clamp(-CLIMB_HORIZONTAL_MAX, CLIMB_HORIZONTAL_MAX);
        }
        // `Entity.move` → `tryCheckInsideBlocks` : blocs traversés.
        self.refresh_inside_blocks(world);
        total
    }

    /// `Entity.checkInsideBlocks` pour un mob : parcourt les cellules
    /// intersectées par l'AABB (bornes Vanilla ±1e-7) et appelle l'équivalent
    /// de `SweetBerryBushBlock.entityInside` (facteur 0,8/0,75/0,8 sauf
    /// renard/abeille) et `PowderSnowBlock.entityInside` (facteur 0,9/1,5/0,9
    /// si le bloc aux pieds est de la poudreuse ; `isInPowderSnow = true` ;
    /// destruction si en feu + `mobGriefing` ; extinction du feu). Le dernier
    /// `makeStuckInBlock` rencontré (ordre x, y, z) écrase le précédent.
    fn refresh_inside_blocks(&mut self, world: &World) {
        let aabb = self.aabb();
        let feet = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        let is_fox_or_bee = matches!(self.kind, MobKind::Fox | MobKind::Bee);
        let feet_is_powder_snow = crate::minecraft_data::block_name(
            world.get_block_world(feet.0, feet.1, feet.2),
        ) == "powder_snow";
        let x0 = (aabb.min.x as f64 + 1.0e-7).floor() as i32;
        let y0 = (aabb.min.y as f64 + 1.0e-7).floor() as i32;
        let z0 = (aabb.min.z as f64 + 1.0e-7).floor() as i32;
        let x1 = (aabb.max.x as f64 - 1.0e-7).floor() as i32;
        let y1 = (aabb.max.y as f64 - 1.0e-7).floor() as i32;
        let z1 = (aabb.max.z as f64 - 1.0e-7).floor() as i32;
        let mut stuck = None;
        let mut in_powder = false;
        let mut breaks = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let state = world.get_state_world(x, y, z);
                    let name = crate::minecraft_data::block_name(
                        crate::world::block::block_of_state(state),
                    );
                    if let Some(factor) =
                        crate::world::block::environment::stuck_multiplier_for_state(
                            state,
                            true,
                            is_fox_or_bee,
                            feet_is_powder_snow,
                        )
                    {
                        stuck = Some(factor);
                    }
                    if name == "powder_snow" {
                        in_powder = true;
                        if crate::world::block::environment::powder_snow_breaks_on_fire(
                            self.is_on_fire(),
                            false,
                            self.mob_griefing,
                            true,
                        ) {
                            breaks.push((x, y, z));
                        }
                    }
                }
            }
        }
        self.stuck_speed_multiplier =
            stuck.unwrap_or_else(|| Vector3::new(0.0, 0.0, 0.0));
        self.in_powder_snow = in_powder;
        self.pending_powder_snow_breaks = breaks;
        // `Entity.move` : `if (isOnFire() && isInPowderSnow) setRemainingFireTicks(-fireImmuneTicks)`
        // (les mobs n'ont pas de `getFireImmuneTicks` > 1 : extinction à 0).
        if in_powder && self.is_on_fire() {
            self.extinguish_fire();
        }
    }

    /// `Entity.maxUpStep` : 1.0 pour le golem de fer (`IronGolem` constructeur
    /// `setMaxUpStep(1.0F)`, l. 62-65), `STEP_HEIGHT` 0.6 sinon.
    fn max_up_step(&self) -> f32 {
        if self.kind == MobKind::IronGolem {
            1.0
        } else {
            physics::STEP_HEIGHT
        }
    }

    /// Pas automatique simplifié (Vanilla `Entity.collide` / `maxUpStep`) :
    /// monte de `STEP_HEIGHT`, avance horizontalement, redescend. Retenu
    /// seulement si le gain horizontal dépasse le déplacement bloqué.
    fn try_step_up(&self, world: &World) -> Option<Vector3<f32>> {
        let aabb = self.aabb();
        let step = self.max_up_step();
        let up = sweep_movement(world, &aabb, Vector3::new(0.0, step, 0.0));
        if up.y < step - EPSILON {
            return None; // plafond trop bas
        }
        let raised = aabb.offset(up);
        let fwd = sweep_movement(
            world,
            &raised,
            Vector3::new(self.velocity.x, 0.0, self.velocity.z),
        );
        let gain = fwd.x * fwd.x + fwd.z * fwd.z;
        let normal = self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z;
        if gain <= normal + 1.0e-6 {
            return None; // pas de gain : inutile de monter
        }
        let down = sweep_movement(world, &raised.offset(fwd), Vector3::new(0.0, -up.y, 0.0));
        Some(up + fwd + down)
    }

    /// Regard : joueur si un but de regard est actif (ou à l'arrêt à portée),
    /// direction du `RandomLookAroundGoal`, sinon direction de marche.
    /// Rotation bornée par tick.
    fn update_head(&mut self, player: Option<&PlayerPhysics>) {
        // Le tir (`RangedBowAttackGoal`, `RangedAttackGoal`,
        // `LookControl.setLookAt`) vise la cible en priorité
        // (`RangedBowAttackGoal.java:81/117`, `RangedAttackGoal.java:81`).
        let look_at_player =
            ((self.ai.ranged.engaged && self.ai.snow_golem_target.is_none()) && player.is_some())
            || (self.kind == MobKind::Evoker
                && self
                    .evoker
                    .map(|e| e.spell_ticks > 0 || e.warmup > 0)
                    .unwrap_or(false)
                && player.is_some())
            || ((self.ai.goal_is_active(Goal::MeleeAttack)
                || self.ai.goal_is_active(Goal::LookAtPlayer)
                || self.ai.goal_is_active(Goal::Stare))
                && player.is_some())
            || (self.ai.active.is_none()
                && player
                    .map(|p| self.distance_to_player(p) <= ai::look_at_player_range(self.kind))
                    .unwrap_or(false));

        let (target_yaw, target_pitch) = if let Some(t) = self
            .ai
            .snow_golem_target
            .filter(|_| self.ai.ranged.engaged)
        {
            // `RangedAttackGoal.tick` : `LookControl.setLookAt(target, 30, 30)`.
            let eye = self.eye_position();
            let target_eye = Vector3::new(t.position.x, t.position.y + t.eye_height, t.position.z);
            (yaw_between(eye, target_eye), pitch_between(eye, target_eye))
        } else if let Some(target_eye) = self
            .ai
            .ranged
            .look_target
            .filter(|_| self.ai.ranged.engaged)
        {
            // `RangedAttackGoal.tick` : `LookControl.setLookAt(target, 30, 30)`
            // (cible joueur ou monstre : lama, golem de neige via le
            // `targetSelector`).
            let eye = self.eye_position();
            (yaw_between(eye, target_eye), pitch_between(eye, target_eye))
        } else if let Some(target_eye) = self
            .shulker
            .as_ref()
            .and_then(|st| st.look_target)
            .filter(|_| self.ai.goal_is_active(Goal::ShulkerAttack))
        {
            // `ShulkerAttackGoal.tick` : `lookAt(target, 180, 180)` (le
            // `ShulkerLookControl` Vanilla projette le lacet sur l'axe de la
            // face d'attache ; le cap moteur garde le regard tête standard,
            // écart documenté).
            let eye = self.eye_position();
            (yaw_between(eye, target_eye), pitch_between(eye, target_eye))
        } else if let Some(target_eye) = self
            .guardian
            .as_ref()
            .and_then(|st| st.look_target)
            .filter(|_| self.ai.goal_is_active(Goal::GuardianAttack))
        {
            // `GuardianAttackGoal.tick` : `lookAt(target, 90, 90)`.
            let eye = self.eye_position();
            (yaw_between(eye, target_eye), pitch_between(eye, target_eye))
        } else if let Some(t) = self
            .ai
            .iron_golem_target
            .filter(|_| self.ai.goal_is_active(Goal::MeleeAttack))
        {
            // `MeleeAttackGoal.tick` : `LookControl.setLookAt(target, 30, 30)`.
            let eye = self.eye_position();
            let target_eye = Vector3::new(t.position.x, t.position.y + t.eye_height, t.position.z);
            (yaw_between(eye, target_eye), pitch_between(eye, target_eye))
        } else if look_at_player {
            let p = player.unwrap();
            let eye = self.eye_position();
            let pe = Vector3::new(
                p.position.x,
                p.position.y + physics::PLAYER_EYE_HEIGHT,
                p.position.z,
            );
            (yaw_between(eye, pe), pitch_between(eye, pe))
        } else if self.ai.goal_is_active(Goal::RandomLookAround) {
            // `RandomLookAroundGoal.tick` (RandomLookAroundGoal.java:624-627) :
            // regarde `(x + relX, œil, z + relZ)`.
            let eye = self.eye_position();
            let target = Vector3::new(
                self.position.x + self.ai.look_dir.x,
                eye.y,
                self.position.z + self.ai.look_dir.z,
            );
            (yaw_between(eye, target), 0.0)
        } else if self.ai.desired.magnitude2() > 1.0e-6 {
            (self.yaw, 0.0)
        } else {
            (self.head_yaw, self.head_pitch)
        };

        self.head_yaw = approach_angle(self.head_yaw, target_yaw, HEAD_TURN_PER_TICK);
        self.head_pitch = approach_linear(self.head_pitch, target_pitch, HEAD_TURN_PER_TICK);
    }

    /// `ClientLevel.tickNonPassenger` → `Entity.setOldPosAndRot` +
    /// `LivingEntity.tick` (l. 426-429) : mémorise la pose de rendu avant le
    /// tick. À appeler une fois par tick, avant toute IA/déplacement.
    pub fn begin_render_tick(&mut self) {
        self.prev_position = self.position;
        self.prev_yaw = self.yaw;
        self.prev_head_yaw = self.head_yaw;
        self.prev_head_pitch = self.head_pitch;
        self.prev_limb_swing = self.limb_swing;
        self.prev_limb_swing_amount = self.limb_swing_amount;
    }

    /// `Entity.getPosition(partialTick)` + `Mth.rotLerp` de
    /// `LivingEntityRenderer` pour un mob. La position est celle des pieds ;
    /// les rotations restent dans les conventions de [`Mob::render_data`].
    pub fn render_data_at(&self, partial: f32) -> EntityRenderData {
        let mut data = self.render_data();
        let a = partial.clamp(0.0, 1.0);
        let p = crate::render::models::lerp_render_position(
            [self.prev_position.x, self.prev_position.y, self.prev_position.z],
            [self.position.x, self.position.y, self.position.z],
            a,
        );
        data.position = p;
        let body = crate::render::models::lerp_render_yaw(self.prev_yaw, self.yaw, a);
        let head =
            crate::render::models::lerp_render_yaw(self.prev_head_yaw, self.head_yaw, a);
        data.yaw = (body - 90.0).rem_euclid(360.0);
        data.head_yaw = wrap_degrees_180(head - body);
        data.head_pitch =
            self.prev_head_pitch + (self.head_pitch - self.prev_head_pitch) * a;
        // `WalkAnimationState.position(partialTick)` : `position − speed ×
        // (1 − partialTick)`, puis conversion Vanilla
        // (`cos(position × 0.6662)`) de `render_data`.
        let swing =
            self.prev_limb_swing + (self.limb_swing - self.prev_limb_swing) * a;
        data.limb_swing = (swing * 0.6662 / std::f32::consts::TAU).rem_euclid(1.0);
        data.limb_swing_amount = if self.is_dead() {
            0.0
        } else {
            (self.prev_limb_swing_amount
                + (self.limb_swing_amount - self.prev_limb_swing_amount) * a)
                .clamp(0.0, 1.0)
        };
        data
    }

    /// Variante interpolée de [`Mob::render_visuals`] : `tickCount +
    /// partialTick`, `hurtTime − partialTick` et `deathTime + partialTick`
    /// suivent `EntityRenderDispatcher` / `LivingEntityRenderer`.
    pub fn render_visuals_at(&self, partial: f32) -> EntityVisualData {
        let mut visual = self.render_visuals();
        let a = partial.clamp(0.0, 1.0);
        visual.animation.age_in_ticks = self.age_ticks.max(0) as f32 + a;
        visual.animation.hurt_time = if HURT_DURATION > 0 {
            ((self.hurt_time as f32 - a) / HURT_DURATION as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        visual.animation.death_time =
            ((self.death_time as f32 + a) / DEATH_TICKS as f32).clamp(0.0, 1.0);
        visual
    }

    /// Données de pose pour le rendu (`render::entity`), position = pieds.
    ///
    /// Conversions de conventions vers l'interface gelée de `render/entity` :
    ///   - `yaw` : convention Vanilla (0 = +Z, 90 = −X) alors que le moteur
    ///     utilise 0 = +X, 90 = +Z → `yaw − 90°` ;
    ///   - `head_yaw` : **relatif au corps** (le modèle l'écrête à ±90°),
    ///     différence la plus courte entre tête et corps ;
    ///   - `limb_swing` : phase 0..1 d'un cycle complet ; Vanilla utilise
    ///     `cos(position × 0.6662)`, d'où `position × 0.6662 / 2π` modulo 1 ;
    ///   - `scale` : 1.0 adulte, 0.5 bébé (P5c) × `0.255·taille` slime
    ///     (`Slime.getDimensions`, Slime.java:200-202).
    pub fn render_data(&self) -> EntityRenderData {
        EntityRenderData {
            model: self.kind.model(),
            position: [self.position.x, self.position.y, self.position.z],
            yaw: (self.yaw - 90.0).rem_euclid(360.0),
            head_yaw: wrap_degrees_180(self.head_yaw - self.yaw),
            head_pitch: self.head_pitch,
            limb_swing: (self.limb_swing * 0.6662 / std::f32::consts::TAU).rem_euclid(1.0),
            // `LivingEntityRenderer.render` (l. 105-115) : l'amplitude de marche
            // n'est calculée que `if (!isPassenger() && isAlive())` ; un cadavre
            // garde donc les membres au repos (gel pendant la mort).
            limb_swing_amount: if self.is_dead() {
                0.0
            } else {
                self.limb_swing_amount.clamp(0.0, 1.0)
            },
            scale: self.scale() * self.phantom_dimension_factor(),
        }
    }

    /// Données visuelles **étendues** (variante, équipement, animation) pour
    /// le chemin `render::entity::entity_layers_ext`/`animation::pose_ext`.
    ///
    /// Les variantes Vanilla portées par [`Mob::variants`] (import NBT ou
    /// gameplay) sont traduites en `EntityVariant` :
    ///   - **chat, cheval, mouton, perroquet, axolotl, poisson tropical,
    ///     renard, lapin, lama** : robe/couleur/décor ;
    ///   - **villageois** : type, profession et niveau, avec priorité aux
    ///     champs de [`MobVariantData`] puis à [`Mob::villager`] ;
    ///   - **animation** : âge, gonflement du creeper (`ai.swell`), repas
    ///     (`ai.eat_ticks`), tir à l'arc (`ai.ranged.charging`), nage (`Swim`),
    ///     sommeil villageois/renard ;
    ///   - **équipement** : `ArmorItems`/`HandItems` portés par
    ///     [`Mob::equipment`] → armures reconnues + objets tenus.
    ///
    /// Sans donnée de variante (`MobVariantData::default()`), la variante reste
    /// `None` : la géométrie/texture est identique à [`Mob::render_data`] seule.
    /// Les variantes non représentables au rendu (collier de chat/loup,
    /// mooshroom) restent dans [`Mob::variants`] (voir le rapport de lot).
    pub fn render_visuals(&self) -> EntityVisualData {
        use crate::render::entity::variants::VillagerVariant;
        use crate::render::entity::EntityVariant;

        let v = &self.variants;

        let mut animation = crate::render::entity::EntityAnimationState::default();
        animation.age_in_ticks = self.age_ticks.max(0) as f32;
        // Flash de dégâts et bascule de mort (`LivingEntity.hurtTime` /
        // `deathTime`) : 0 = aucun effet, donc aucun changement pour un mob
        // intact.
        animation.hurt_time = self.hurt_time as f32 / HURT_DURATION as f32;
        animation.death_time = self.death_time as f32 / DEATH_TICKS as f32;
        animation.eating = self.ai.eat_ticks > 0;
        // `Sheep.eatAnimationTick` : le but porte le compte à rebours exact
        // (`EatBlockGoal.eatAnimationTick`), utilisé par
        // `getHeadEatPositionScale`/`getHeadEatAngleScale`.
        animation.eat_animation_ticks = self.ai.eat_ticks as f32;
        // `NeutralMob.isAngry()` : `angerTime > 0`.
        animation.angry = self.ai.anger_ticks > 0;
        animation.swimming = self.ai.goal_is_active(Goal::Swim);
        animation.using_item = self.ai.ranged.charging;
        animation.sleeping = self.villager.as_ref().is_some_and(|v| v.sleeping)
            || (self.kind == MobKind::Fox && v.fox_sleeping == Some(true));
        animation.creeper_swell = if self.kind == MobKind::Creeper {
            (self.ai.swell as f32 / CREEPER_MAX_SWELL as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        animation.creeper_powered = self.is_powered();

        // Priorité au villageois : `VillagerState` est la source historique,
        // les champs de variante (import NBT) la surchargent.
        let variant = if self.villager.is_some()
            || v.villager_type.is_some()
            || v.villager_profession.is_some()
            || v.villager_level.is_some()
        {
            let profession = v
                .villager_profession
                .or_else(|| {
                    self.villager
                        .as_ref()
                        .map(|s| villager_profession(s.profession().id()))
                })
                .unwrap_or(VillagerProfession::None);
            let kind = v
                .villager_type
                .or_else(|| {
                    self.villager
                        .as_ref()
                        .map(|s| villager_type(s.biome.as_deref()))
                })
                .unwrap_or(VillagerType::Plains);
            let level = v
                .villager_level
                .or_else(|| {
                    self.villager
                        .as_ref()
                        .map(|s| VillagerLevel::from_level(s.level()))
                })
                .unwrap_or_default();
            EntityVariant::Villager(VillagerVariant {
                kind,
                profession,
                level,
            })
        } else if self.kind == MobKind::Mooshroom && v.mooshroom.is_some() {
            EntityVariant::Mooshroom(v.mooshroom.unwrap_or_default())
        } else if self.kind == MobKind::Wolf && (self.tame || v.wolf_collar.is_some()) {
            // Un loup apprivoisé a la texture `wolf_tame` et un collier
            // (couleur par défaut rouge, `Wolf.defineSynchedData`).
            let collar = v.wolf_collar.or_else(|| {
                self.tame
                    .then_some(crate::render::entity::variants::SheepColor::Red)
            });
            EntityVariant::Wolf { collar }
        } else if self.kind == MobKind::Cat && (self.tame || v.cat.is_some() || v.cat_collar.is_some()) {
            let collar = v.cat_collar.or_else(|| {
                self.tame
                    .then_some(crate::render::entity::variants::SheepColor::Red)
            });
            EntityVariant::Cat {
                variant: v.cat.unwrap_or_default(),
                collar,
            }
        } else if matches!(
            self.kind,
            MobKind::Horse | MobKind::SkeletonHorse | MobKind::ZombieHorse
        ) && (v.horse_color.is_some()
            || v.horse_marking.is_some()
            || v.horse_armor.is_some())
        {
            EntityVariant::Horse {
                color: v.horse_color.unwrap_or_default(),
                marking: v.horse_marking.unwrap_or_default(),
                armor: v.horse_armor,
            }
        } else if self.kind == MobKind::Sheep {
            // Un mouton a **toujours** une robe et une toison en Vanilla
            // (`Sheep.getColor` défaut blanc, `isSheared` défaut faux) : sans
            // donnée NBT, la variante blanche non tondue est rendue (couche
            // `sheep_fur`), au lieu de la peau nue de `sheep.png`.
            EntityVariant::Sheep {
                color: v.sheep_color.unwrap_or_default(),
                sheared: v.sheep_sheared.unwrap_or(false),
            }
        } else if self.kind == MobKind::Parrot && v.parrot.is_some() {
            EntityVariant::Parrot(v.parrot.unwrap_or_default())
        } else if self.kind == MobKind::Axolotl && v.axolotl.is_some() {
            EntityVariant::Axolotl(v.axolotl.unwrap_or_default())
        } else if self.kind == MobKind::TropicalFish && v.tropical_fish.is_some() {
            EntityVariant::TropicalFish(v.tropical_fish.unwrap_or_default())
        } else if self.kind == MobKind::Fox && (v.fox.is_some() || v.fox_sleeping.is_some()) {
            EntityVariant::Fox(v.fox.unwrap_or_default())
        } else if self.kind == MobKind::Rabbit && v.rabbit.is_some() {
            EntityVariant::Rabbit(v.rabbit.unwrap_or_default())
        } else if matches!(self.kind, MobKind::Llama | MobKind::TraderLlama)
            && (v.llama_color.is_some() || v.llama_decor.is_some() || v.llama_trader.is_some())
        {
            let decor = v.llama_decor.unwrap_or_else(|| {
                if v.llama_trader == Some(true) || self.kind == MobKind::TraderLlama {
                    LlamaDecor::Trader
                } else {
                    LlamaDecor::None
                }
            });
            EntityVariant::Llama {
                color: v.llama_color.unwrap_or_default(),
                decor,
            }
        } else {
            EntityVariant::None
        };

        EntityVisualData {
            variant,
            equipment: self.equipment.render_equipment(),
            animation,
            light: None,
        }
    }
}

/// `Profession` (`minecraft_data`) → [`VillagerProfession`] de rendu.
pub(crate) fn villager_profession(id: &str) -> crate::render::entity::variants::VillagerProfession {
    use crate::render::entity::variants::VillagerProfession;
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    match id {
        "armorer" => VillagerProfession::Armorer,
        "butcher" => VillagerProfession::Butcher,
        "cartographer" => VillagerProfession::Cartographer,
        "cleric" => VillagerProfession::Cleric,
        "farmer" => VillagerProfession::Farmer,
        "fisherman" => VillagerProfession::Fisherman,
        "fletcher" => VillagerProfession::Fletcher,
        "leatherworker" => VillagerProfession::Leatherworker,
        "librarian" => VillagerProfession::Librarian,
        "mason" => VillagerProfession::Mason,
        "nitwit" => VillagerProfession::Nitwit,
        "shepherd" => VillagerProfession::Shepherd,
        "toolsmith" => VillagerProfession::Toolsmith,
        "weaponsmith" => VillagerProfession::Weaponsmith,
        _ => VillagerProfession::None,
    }
}

/// Biome d'origine (`VillagerState.biome`, id ou nom court) → type de
/// villageois Vanilla. Inconnu → `Plains` (défaut Vanilla).
fn villager_type(biome: Option<&str>) -> crate::render::entity::variants::VillagerType {
    use crate::render::entity::variants::VillagerType;
    let biome = biome.unwrap_or("");
    if biome.contains("desert") {
        VillagerType::Desert
    } else if biome.contains("jungle") {
        VillagerType::Jungle
    } else if biome.contains("savanna") {
        VillagerType::Savanna
    } else if biome.contains("snow") || biome.contains("frozen") {
        VillagerType::Snow
    } else if biome.contains("swamp") {
        VillagerType::Swamp
    } else if biome.contains("taiga") {
        VillagerType::Taiga
    } else {
        VillagerType::Plains
    }
}

/// Yaw (degrés, convention moteur : 0 = +X, 90 = +Z) de `from` vers `to`.
pub fn yaw_between(from: Vector3<f32>, to: Vector3<f32>) -> f32 {
    (to.z - from.z)
        .atan2(to.x - from.x)
        .to_degrees()
        .rem_euclid(360.0)
}

/// Pitch (degrés, positif = vers le bas) de `from` vers `to`.
pub fn pitch_between(from: Vector3<f32>, to: Vector3<f32>) -> f32 {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let dz = to.z - from.z;
    let horiz = (dx * dx + dz * dz).sqrt();
    (-dy).atan2(horiz).to_degrees()
}

/// `Mth.rotLerp` borne utilisé par `MoveControl.rotlerp` (MoveControl.java:118-136) :
/// fait tourner `current` vers `target` d'au plus `max_delta`, résultat dans
/// `[0, 360)` (angle en convention moteur).
fn mth_rotlerp(current: f32, target: f32, max_delta: f32) -> f32 {
    let mut f = wrap_degrees_180(target - current);
    if f > max_delta {
        f = max_delta;
    }
    if f < -max_delta {
        f = -max_delta;
    }
    let mut f1 = current + f;
    if f1 < 0.0 {
        f1 += 360.0;
    } else if f1 > 360.0 {
        f1 -= 360.0;
    }
    f1
}

/// Rapproche un angle de `target` d'au plus `max_step` degrés (chemin court).
/// `Mth.wrapDegrees` : la différence de 180° exacte est ramenée à −180°
/// (`approachDegrees` / `approach_angle` alignés
/// `PhantomMoveControl` et `LookControl`).
fn approach_angle(current: f32, target: f32, max_step: f32) -> f32 {
    let delta = wrap_degrees_180(target - current);
    (current + delta.clamp(-max_step, max_step)).rem_euclid(360.0)
}

/// Rapproche une valeur linéaire de `target` d'au plus `max_step`.
fn approach_linear(current: f32, target: f32, max_step: f32) -> f32 {
    current + (target - current).clamp(-max_step, max_step)
}

/// Différence d'angle la plus courte, dans ]−180, 180].
fn wrap_degrees_180(deg: f32) -> f32 {
    ((deg + 180.0).rem_euclid(360.0)) - 180.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::breeding;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_OAK_DOOR, BLOCK_STONE};

    /// Sol de pierre à y=299 sur 32×32 (4 chunks), au-dessus du terrain généré.
    fn flat_world() -> World {
        let mut world = World::with_seed(21);
        for cx in 0..=1 {
            for cz in 0..=1 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..32 {
            for z in 0..32 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
                world.set_block_world(x, 300, z, BLOCK_AIR);
                world.set_block_world(x, 301, z, BLOCK_AIR);
            }
        }
        world
    }

    /// Monde **vide** avec une dalle de pierre à y=299 sur 64×64 : les
    /// téléportations de l'enderman (±32 blocs) restent dans une zone connue.
    fn teleport_world() -> World {
        let mut world = World::new();
        for cx in 0..=3 {
            for cz in 0..=3 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..64 {
            for z in 0..64 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn player_at(x: f32, y: f32, z: f32) -> PlayerPhysics {
        PlayerPhysics::new(Point3::new(x, y, z))
    }

    fn spawn_mob(kind: MobKind, x: f32, y: f32, z: f32) -> Mob {
        let mut rng = 0x1234_5678u32;
        Mob::new(kind, Vector3::new(x, y, z), &mut rng)
    }

    /// AABB + chute : le mob tombe et s'arrête sur le sol sans le traverser.
    #[test]
    fn tombe_et_s_arrete_sur_le_sol() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zombie, 16.5, 305.0, 16.5);
        mob.ai.clear_goals(); // physique pure (pas d'IA)
        assert_eq!(mob.kind.height(), 1.95);
        for _ in 0..60 {
            mob.tick(&mut world, None);
        }
        assert!(mob.on_ground, "le mob doit atterrir");
        assert!(
            (mob.position.y - 300.0).abs() < 1e-3,
            "y={}",
            mob.position.y
        );
        assert!(
            mob.velocity.y > -0.2,
            "vitesse stabilisée : {}",
            mob.velocity.y
        );
        // L'AABB repose exactement sur le sol (min.y = 300, pas en dessous).
        assert!(mob.aabb().min.y >= 300.0 - 1e-3);
    }

    /// `Wander` : la position change sur N ticks et le mob reste dans le monde.
    #[test]
    fn wander_change_de_position_et_reste_dans_le_monde() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Cow, 16.5, 300.0, 16.5);
        let start = mob.position;
        for _ in 0..300 {
            mob.tick(&mut world, None);
        }
        let moved = (mob.position.x - start.x).abs() + (mob.position.z - start.z).abs();
        assert!(moved > 1.0, "le mob doit errer : déplacement={moved}");
        assert!(
            mob.position.y.is_finite() && mob.position.y >= 0.0,
            "y={}",
            mob.position.y
        );
        assert!(mob.position.x.abs() < 10_000.0 && mob.position.z.abs() < 10_000.0);
    }

    /// `LookAtPlayer` : la tête pointe vers le joueur à moins de 8 blocs.
    #[test]
    fn look_at_player_tourne_la_tete_vers_le_joueur() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Cow, 0.5, 300.0, 0.5);
        let player = player_at(3.5, 300.0, 0.5); // à l'est : yaw 0
        // `LookAtPlayerGoal.canUse` tire `nextFloat() < 0.02` (défaut) par
        // tick de sélecteur : on itère jusqu'à l'activation (≈ 50 ticks en
        // moyenne) puis on vérifie le regard tant que le but tourne.
        let mut aimed = None;
        for _ in 0..1200 {
            mob.tick(&mut world, Some(&player));
            if mob.ai.goal_selector.is_running_goal(&Goal::LookAtPlayer) {
                let diff = (mob.head_yaw - 0.0).rem_euclid(360.0);
                let diff = if diff > 180.0 { 360.0 - diff } else { diff };
                if diff < 2.0 {
                    aimed = Some(diff);
                    break;
                }
            }
        }
        assert!(
            aimed.is_some(),
            "LookAtPlayer doit finir par activer le regard (head_yaw={})",
            mob.head_yaw
        );

        // Joueur au sud (z+) : yaw ≈ 90.
        let mut mob2 = spawn_mob(MobKind::Pig, 0.5, 300.0, 0.5);
        let player2 = player_at(0.5, 300.0, 4.0);
        let mut aimed = None;
        for _ in 0..1200 {
            mob2.tick(&mut world, Some(&player2));
            if mob2.ai.goal_selector.is_running_goal(&Goal::LookAtPlayer) {
                let diff = (mob2.head_yaw - 90.0).rem_euclid(360.0);
                let diff = if diff > 180.0 { 360.0 - diff } else { diff };
                if diff < 2.0 {
                    aimed = Some(diff);
                    break;
                }
            }
        }
        assert!(
            aimed.is_some(),
            "LookAtPlayer doit finir par activer le regard (head_yaw={})",
            mob2.head_yaw
        );
    }

    /// `MeleeAttack` : le zombie poursuit puis attaque au contact (dégâts 2-3,
    /// cooldown 20 ticks). `Mob::tick` **retourne** les dégâts, c'est le point
    /// de branchement testé ici.
    #[test]
    fn melee_attaque_au_contact_avec_cooldown() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        let player = player_at(9.6, 300.0, 8.5);

        let mut hits: Vec<(i32, f32)> = Vec::new();
        for tick in 0..70 {
            if let Some(dmg) = mob.tick(&mut world, Some(&player)) {
                hits.push((tick, dmg));
            }
        }
        assert!(
            hits.len() >= 3,
            "le zombie doit attaquer plusieurs fois : {hits:?}"
        );
        assert!(
            hits.iter().all(|(_, d)| (*d >= 2.0) && (*d <= 3.0)),
            "dégâts 2-3 attendus : {hits:?}"
        );
        for w in hits.windows(2) {
            assert!(
                w[1].0 - w[0].0 >= ATTACK_COOLDOWN_TICKS,
                "cooldown 20 ticks non respecté : {hits:?}"
            );
        }
    }

    /// `MeleeAttack` : poursuite d'un joueur à 10 blocs (la distance diminue).
    #[test]
    fn melee_poursuit_le_joueur() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zombie, 4.5, 300.0, 8.5);
        let player = player_at(14.5, 300.0, 8.5);
        let d0 = mob.distance_to_player(&player);
        for _ in 0..30 {
            mob.tick(&mut world, Some(&player));
        }
        let d1 = mob.distance_to_player(&player);
        assert!(d1 < d0 - 3.0, "le zombie doit se rapprocher : {d0} → {d1}");
    }

    /// **Poursuite réelle (P5b)** : le zombie atteint le joueur derrière un mur
    /// en contournant l'obstacle (chemin A*), là où la poursuite directe P5a
    /// restait bloquée.
    #[test]
    fn zombie_atteint_le_joueur_derriere_un_obstacle() {
        let mut world = flat_world();
        // Mur plein de 3 blocs de haut, de z=0 à z=8, à x=10.
        for y in 300..=302 {
            for z in 0..=8 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let mut mob = spawn_mob(MobKind::Zombie, 5.5, 300.0, 4.5);
        let player = player_at(14.5, 300.0, 4.5);
        let mut reached = false;
        let mut max_z = mob.position.z;
        for _ in 0..400 {
            mob.tick(&mut world, Some(&player));
            max_z = max_z.max(mob.position.z);
            if mob.distance_to_player(&player) < 2.5 {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "le zombie doit atteindre le joueur : d={}",
            mob.distance_to_player(&player)
        );
        // Il a bien contourné le mur par le sud (z > 8).
        assert!(
            max_z > 8.5,
            "le contournement doit passer par z > 8 : max_z={max_z}"
        );
    }

    /// Saut (P5b) : le chemin franchit une marche d'un bloc en sautant.
    #[test]
    fn saut_franchit_une_marche_d_un_bloc() {
        let mut world = flat_world();
        // Mur d'un bloc de haut à x=10 (toute la largeur).
        for z in 0..32 {
            world.set_block_world(10, 300, z, BLOCK_STONE);
        }
        let mut mob = spawn_mob(MobKind::Zombie, 5.5, 300.0, 4.5);
        let player = player_at(14.5, 300.0, 4.5);
        let mut max_y = 300.0f32;
        for _ in 0..300 {
            mob.tick(&mut world, Some(&player));
            max_y = max_y.max(mob.position.y);
        }
        assert!(
            max_y > 300.5,
            "le mob doit sauter par-dessus la marche : max_y={max_y}"
        );
        assert!(
            mob.distance_to_player(&player) < 2.5,
            "il doit atteindre le joueur : d={}",
            mob.distance_to_player(&player)
        );
    }

    /// Créature : pas d'attaque (le contact ne renvoie jamais de dégâts).
    #[test]
    fn creature_n_attaque_pas() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Pig, 8.5, 300.0, 8.5);
        let player = player_at(9.0, 300.0, 8.5);
        for _ in 0..40 {
            assert_eq!(mob.tick(&mut world, Some(&player)), None);
        }
    }

    /// `Float` : dans l'eau, le mob remonte vers la surface (la poule a
    /// `FloatGoal` priorité 0, Chicken.java:208).
    #[test]
    fn float_remonte_a_la_surface() {
        let mut world = flat_world();
        for y in 300..=306 {
            world.set_block_world(8, y, 8, BLOCK_WATER);
        }
        let mut mob = spawn_mob(MobKind::Cow, 8.5, 300.0, 8.5);
        let y0 = mob.position.y;
        for _ in 0..40 {
            mob.tick(&mut world, None);
        }
        assert!(
            mob.position.y > y0 + 2.0,
            "le mob doit remonter : {} → {}",
            y0,
            mob.position.y
        );
        assert!(mob.ai.has_goal(Goal::Float));

        // Poule : même but, même poussée.
        let mut chicken = spawn_mob(MobKind::Chicken, 8.5, 300.0, 8.5);
        for _ in 0..40 {
            chicken.tick(&mut world, None);
        }
        assert!(
            chicken.position.y > 302.0,
            "la poule flotte : {}",
            chicken.position.y
        );
    }

    /// Le sélecteur respecte les priorités (Float < MeleeAttack < Wander <
    /// LookAtPlayer) et le verrouillage par drapeaux : avec le vrai
    /// `GoalSelector`, `Wander` (MOVE, 5) et `LookAtPlayer` (LOOK, 6) peuvent
    /// coexister ; le miroir `active` désigne alors le plus prioritaire
    /// (`Wander`). Les buts à probabilité Vanilla (Wander 1/60 par tick de
    /// sélecteur, LookAtPlayer 0.02) ne sont plus forçables par un champ
    /// `rescan_in` (supprimé).
    #[test]
    fn selecteur_de_buts_par_priorite() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        let player = player_at(9.0, 300.0, 8.5);
        for _ in 0..5 {
            mob.tick(&mut world, Some(&player));
        }
        // Joueur proche d'un monstre : MeleeAttack (2) l'emporte sur Wander (7)
        // et verrouille MOVE|LOOK.
        assert_eq!(mob.ai.active, Some(Goal::MeleeAttack));
        assert!(mob.ai.goal_selector.locked[GoalFlags::MOVE.index()].is_some());

        // Créature au sol proche du joueur : itère jusqu'à ce que Wander (5)
        // démarre (tirage Vanilla `nextInt(reducedTickDelay(120)) == 0`).
        let mut cow = spawn_mob(MobKind::Cow, 8.5, 300.0, 8.5);
        cow.on_ground = true;
        let mut wandered = false;
        for _ in 0..1500 {
            cow.tick(&mut world, Some(&player));
            if cow.ai.goal_selector.is_running_goal(&Goal::Wander) {
                wandered = true;
                // Wander (5) passe avant LookAtPlayer (6) dans le miroir
                // `active`, même si les deux tournent (drapeaux MOVE vs LOOK).
                assert_eq!(cow.ai.active, Some(Goal::Wander));
                break;
            }
        }
        assert!(wandered, "Wander doit finir par démarrer à la cadence Vanilla");
    }

    /// `TemptGoal` (P5c) : la vache suit le joueur qui tient du blé
    /// (`tick_ctx`), et s'arrête à ~2.5 blocs.
    #[test]
    fn tempt_suit_le_joueur_au_ble() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Cow, 2.5, 300.0, 8.5);
        let player = player_at(11.5, 300.0, 8.5);
        // Sans blé : la vache n'est pas tentée (Wander/LookAtPlayer).
        for _ in 0..5 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
        }
        assert_ne!(mob.ai.active, Some(Goal::Tempt));
        // Avec blé : le goalUpdate du prochain tick complet teste Tempt
        // (priorité 3) qui l'emporte sur Wander (5) / LookAtPlayer (6) — plus
        // de champ `rescan_in` (invention Rust supprimée).
        mob.tick_ctx(&mut world, Some(&player), true, 2);
        assert_eq!(mob.ai.active, Some(Goal::Tempt));
        let d0 = mob.distance_to_player(&player);
        for _ in 0..60 {
            mob.tick_ctx(&mut world, Some(&player), true, 2);
        }
        assert_eq!(mob.ai.active, Some(Goal::Tempt));
        let d1 = mob.distance_to_player(&player);
        assert!(d1 < d0 - 3.0, "la vache doit se rapprocher : {d0} → {d1}");
        // Elle finit par s'arrêter près du joueur.
        for _ in 0..200 {
            mob.tick_ctx(&mut world, Some(&player), true, 2);
        }
        let d2 = mob.distance_to_player(&player);
        assert!(d2 < 4.0, "elle s'arrête près du joueur : {d2}");
    }

    /// `BreedGoal` (P5c) : deux adultes en love se rapprochent (chemin A*).
    #[test]
    fn breed_rapproche_les_partenaires() {
        let mut world = flat_world();
        let mut rng = 42u32;
        let mut mobs = vec![
            Mob::new(MobKind::Sheep, Vector3::new(4.5, 300.0, 4.5), &mut rng),
            Mob::new(MobKind::Sheep, Vector3::new(9.5, 300.0, 4.5), &mut rng),
        ];
        assert!(breeding::feed_mob(&mut mobs[0]) && breeding::feed_mob(&mut mobs[1]));
        breeding::assign_mates(&mut mobs);
        assert_eq!(mobs[0].ai.active, None);
        for _ in 0..60 {
            for m in mobs.iter_mut() {
                m.tick_ctx(&mut world, None, false, 2);
            }
            breeding::assign_mates(&mut mobs);
        }
        assert_eq!(
            mobs[0].ai.active,
            Some(Goal::Breed),
            "le but Breed doit être actif"
        );
        let d = (mobs[1].position - mobs[0].position).magnitude();
        assert!(d < 3.0, "les partenaires se rapprochent : {d}");
    }

    /// `Wander` (P5b) : les cibles choisies sont atteignables (chemin A*).
    #[test]
    fn wander_choisit_des_cibles_atteignables() {
        let mut world = flat_world();
        // Enferme le mob dans un anneau de pierre 5×5 (seul le centre est libre) :
        // aucune cible d'errance extérieure n'est atteignable → pauses.
        for x in 14..=18 {
            for z in 14..=18 {
                if (x, z) != (16, 16) {
                    for y in 300..=301 {
                        world.set_block_world(x, y, z, BLOCK_STONE);
                    }
                }
            }
        }
        let mut mob = spawn_mob(MobKind::Cow, 16.5, 300.0, 16.5);
        for _ in 0..120 {
            mob.tick(&mut world, None);
        }
        assert!(
            mob.ai.walk_target.is_none(),
            "cible extérieure rejetée (enfermé)"
        );
        assert!(mob.ai.wander_pause > 0 || mob.ai.active != Some(Goal::Wander));

        // Hors de la boîte : une cible atteignable est trouvée.
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Cow, 16.5, 300.0, 16.5);
        let mut found = false;
        for _ in 0..300 {
            mob.tick(&mut world, None);
            if mob.ai.walk_target.is_some() {
                found = true;
                break;
            }
        }
        assert!(found, "une cible d'errance atteignable doit être trouvée");
    }

    /// Bébé (P5c) : AABB et rendu à l'échelle 0.5, grandit après 60 s.
    #[test]
    fn bebe_echelle_et_croissance() {
        let mut world = flat_world();
        let mut rng = 5u32;
        let mut baby = Mob::new_baby(MobKind::Cow, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        assert!(baby.baby);
        assert_eq!(baby.scale(), 0.5);
        assert_eq!(baby.render_data().scale, 0.5);
        assert!((baby.aabb().max.y - baby.aabb().min.y - MobKind::Cow.height() * 0.5).abs() < 1e-4);
        assert!(baby.baby_age > 0);
        for _ in 0..breeding::BABY_GROW_TICKS {
            baby.tick(&mut world, None);
        }
        assert!(!baby.baby);
        assert_eq!(baby.scale(), 1.0);
    }

    /// Dégâts/mort : `hurt` réduit les PV, `is_dead` à 0 (butin géré par l'app)
    /// et pose les timers Vanilla (panique 100 ticks, colère 400-780).
    #[test]
    fn hurt_et_mort() {
        let mut mob = spawn_mob(MobKind::Chicken, 8.5, 300.0, 8.5);
        assert_eq!(mob.health, 4.0);
        assert!(mob.hurt(1.5));
        assert!((mob.health - 2.5).abs() < 1e-6);
        assert_eq!(mob.ai.panic_ticks, PANIC_TICKS, "lastHurtByMob 100 ticks");
        assert!(
            (ANGER_MIN_TICKS..ANGER_MIN_TICKS + ANGER_SPAN_TICKS as i32)
                .contains(&mob.ai.anger_ticks),
            "colère 20-39 s : {}",
            mob.ai.anger_ticks
        );
        assert!(mob.hurt(10.0));
        assert!(mob.is_dead());
        assert!(!mob.hurt(1.0), "un mort ne prend plus de dégâts");
    }

    /// `ZombifiedPiglin` neutre : n'attaque pas ; touché par le joueur, il
    /// devient en colère puis passe en `MeleeAttack` au prochain test éligible
    /// de `MeleeAttackGoal.canUse` (`lastCanUseCheck` 20 ticks, Vanilla).
    #[test]
    fn zombified_piglin_riposte_apres_coup() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::ZombifiedPiglin, 8.5, 300.0, 8.5);
        let player = player_at(10.0, 300.0, 8.5);
        for _ in 0..5 {
            let _ = mob.tick(&mut world, Some(&player));
        }
        assert_ne!(
            mob.ai.active,
            Some(Goal::MeleeAttack),
            "neutre : aucune agression sans provocation"
        );
        // Dégâts environnementaux (feu/soleil générique) : neutre reste neutre.
        assert!(mob.hurt_kind(1.0, DamageKind::Generic));
        assert_eq!(
            mob.ai.anger_ticks, 0,
            "feu/soleil : pas de colère sans attaquant"
        );
        assert!(mob.hurt_from_player(1.0), "le coup blesse le piglin zombie");
        assert!(mob.ai.anger_ticks > 0, "colère persistante déclenchée");
        assert_eq!(mob.hurt_time, HURT_DURATION);
        // `MeleeAttackGoal.canUse` vérifie sa cible au plus une fois toutes
        // les 20 ticks (`lastCanUseCheck`, l. 34-40) : la riposte Vanilla
        // arrive donc au prochain test éligible, dans les 20 ticks (le champ
        // Rust `rescan_in` qui forçait une riposte immédiate est supprimé).
        let mut riposte = false;
        for tick in 0..25 {
            mob.tick(&mut world, Some(&player));
            if tick == 0 {
                assert_eq!(mob.hurt_time, HURT_DURATION - 1, "hurtTime décroît");
            }
            if mob.ai.active == Some(Goal::MeleeAttack) {
                riposte = true;
                break;
            }
        }
        assert!(riposte, "riposte dans les 20 ticks (lastCanUseCheck Vanilla)");
    }

    /// **Timers de dégâts/mort (Vanilla)** : `hurtTime` vaut 10 au coup puis
    /// décroît 1/tick ; `deathTime` part de 0 à la mort et monte jusqu'à 20
    /// (`LivingEntity.baseTick`/`tickDeath`). Les membres sont figés ensuite.
    #[test]
    fn timers_hurt_time_et_death_time() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        // Isole le timer du tirage `isSunBurnTick` (le PRNG de l'entité est
        // désormais consommé par les buts du sélecteur à la cadence Vanilla).
        mob.world_daytime = false;
        assert_eq!(mob.hurt_time, 0);
        assert_eq!(mob.death_time, 0);

        assert!(mob.hurt(1.0));
        assert_eq!(mob.hurt_time, HURT_DURATION, "hurtDuration = 10");
        for expected in (0..HURT_DURATION).rev() {
            mob.tick(&mut world, None);
            assert_eq!(mob.hurt_time, expected, "décrément baseTick");
        }
        assert_eq!(mob.hurt_time, 0);

        assert!(mob.hurt(10_000.0));
        assert!(mob.is_dead());
        assert_eq!(mob.death_time, 0, "deathTime démarre au tick suivant");
        for expected in 1..=DEATH_TICKS {
            mob.tick(&mut world, None);
            assert_eq!(mob.death_time, expected, "tickDeath");
        }
        // `LivingEntityRenderer` : `limbSwingAmount` nul pour un cadavre
        // (`!isAlive()`), donc membres figés.
        assert_eq!(mob.render_data().limb_swing_amount, 0.0);
        assert_eq!(mob.render_visuals().animation.death_time, 1.0);
    }

    /// Conversions de conventions vers `render::entity` : yaw Vanilla
    /// (0 = +Z, 90 = −X), `head_yaw` relatif au corps, phase de marche 0..1.
    #[test]
    fn render_data_conventions_vanilla() {
        let mut mob = spawn_mob(MobKind::Cow, 8.5, 300.0, 8.5);
        mob.yaw = 90.0; // moteur : +Z → Vanilla 0
        mob.head_yaw = 90.0;
        mob.head_pitch = 12.0;
        mob.limb_swing = 9.4248; // ≈ 1.5 × 2π / 0.6662
        mob.limb_swing_amount = 0.5;
        let d = mob.render_data();
        assert!((d.yaw - 0.0).abs() < 1e-3, "yaw Vanilla = {}", d.yaw);
        assert!((d.head_yaw - 0.0).abs() < 1e-3, "tête alignée sur le corps");
        assert!((d.head_pitch - 12.0).abs() < 1e-4);
        assert!(
            (0.0..1.0).contains(&d.limb_swing),
            "phase = {}",
            d.limb_swing
        );
        assert!((d.limb_swing_amount - 0.5).abs() < 1e-4);
        assert_eq!(d.scale, 1.0);

        // Tête à +X moteur (0°) avec corps à +Z (90°) → relatif −90°.
        mob.head_yaw = 0.0;
        let d = mob.render_data();
        assert!((d.head_yaw + 90.0).abs() < 1e-3, "relatif = {}", d.head_yaw);
        // Corps à +X moteur (0°) → Vanilla 270 (est).
        mob.yaw = 0.0;
        let d = mob.render_data();
        assert!((d.yaw - 270.0).abs() < 1e-3, "yaw Vanilla = {}", d.yaw);
    }

    /// Visuels étendus : un mob fraîchement créé retourne exactement
    /// `EntityVisualData::default()` (donc l'ancienne géométrie) ; un
    /// villageois expose profession/niveau sans inventer d'équipement.
    #[test]
    fn render_visuals_defaults_and_villager_variant() {
        use crate::render::entity::variants::{VillagerLevel, VillagerProfession};
        use crate::render::entity::{EntityVariant, EntityVisualData};

        let mut rng = 11u32;
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        assert_eq!(zombie.render_visuals(), EntityVisualData::default());

        // Mouton naturel : robe blanche non tondue (couche de laine Vanilla),
        // même sans NBT `Color`/`Sheared`.
        let sheep = Mob::new(MobKind::Sheep, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        assert_eq!(
            sheep.render_visuals().variant,
            EntityVariant::Sheep {
                color: crate::render::entity::variants::SheepColor::White,
                sheared: false,
            }
        );

        let mut villager = Mob::new(MobKind::Villager, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        villager.villager = Some(crate::entity::villager::VillagerState::new(
            crate::minecraft_data::Profession::Librarian,
            7,
        ));
        let visuals = villager.render_visuals();
        match visuals.variant {
            EntityVariant::Villager(v) => {
                assert_eq!(v.profession, VillagerProfession::Librarian);
                assert_eq!(v.level, VillagerLevel::Novice);
            }
            other => panic!("variante villageois attendue, obtenue {other:?}"),
        }
        assert_eq!(
            visuals.equipment,
            crate::render::entity::EntityEquipment::default(),
            "Mob ne porte pas d'équipement : défaut conservé"
        );
    }

    /// Données de variante Vanilla → `EntityVariant` : chaque famille mappée
    /// sur sa texture, et les variantes non représentables (collier de
    /// chat/loup, mooshroom) restent exposées sans casser la géométrie.
    #[test]
    fn render_visuals_variantes_vanilla() {
        use crate::render::entity::variants::{
            AxolotlVariant, CatVariant, FoxVariant, HorseArmor, HorseColor, HorseMarking,
            LlamaColor, LlamaDecor, ParrotVariant, RabbitVariant, SheepColor, TropicalFishPattern,
            TropicalFishShape, TropicalFishVariant, VillagerLevel, VillagerProfession,
            VillagerType, VillagerVariant,
        };
        use crate::render::entity::EntityVariant;

        let mut rng = 21u32;
        let mut spawn = |kind| Mob::new(kind, Vector3::new(8.5, 300.0, 8.5), &mut rng);

        // Chat : robe + collier (collier non représenté dans `EntityVariant`).
        let mut cat = spawn(MobKind::Cat);
        assert_eq!(
            cat.render_visuals().variant,
            EntityVariant::None,
            "chat sans donnée → texture de famille"
        );
        cat.variants.cat = Some(CatVariant::Ragdoll);
        cat.variants.cat_collar = Some(SheepColor::Lime);
        let visuals = cat.render_visuals();
        assert_eq!(
            visuals.variant,
            EntityVariant::Cat {
                variant: CatVariant::Ragdoll,
                collar: Some(SheepColor::Lime),
            }
        );
        assert_eq!(
            visuals.variant.texture_path(),
            Some("minecraft/textures/entity/cat/ragdoll.png")
        );
        assert_eq!(cat.variants.cat_collar, Some(SheepColor::Lime));

        // Mouton : laine + tonte (overlay `sheep_fur`).
        let mut sheep = spawn(MobKind::Sheep);
        sheep.variants.sheep_color = Some(SheepColor::Blue);
        sheep.variants.sheep_sheared = Some(false);
        assert_eq!(
            sheep.render_visuals().variant,
            EntityVariant::Sheep {
                color: SheepColor::Blue,
                sheared: false,
            }
        );
        sheep.variants.sheep_sheared = Some(true);
        assert!(sheep.render_visuals().variant.overlay_path().is_none());

        // Cheval : couleur + marques + armure (deux overlays Vanilla).
        let mut horse = spawn(MobKind::Horse);
        horse.variants.horse_color = Some(HorseColor::Black);
        horse.variants.horse_marking = Some(HorseMarking::WhiteDots);
        horse.variants.horse_armor = Some(HorseArmor::Diamond);
        let visuals = horse.render_visuals();
        assert_eq!(
            visuals.variant,
            EntityVariant::Horse {
                color: HorseColor::Black,
                marking: HorseMarking::WhiteDots,
                armor: Some(HorseArmor::Diamond),
            }
        );
        assert_eq!(visuals.overlays(horse.kind.model()).len(), 2);

        // Perroquet / axolotl / poisson tropical.
        let mut parrot = spawn(MobKind::Parrot);
        parrot.variants.parrot = Some(ParrotVariant::Gray);
        assert_eq!(
            parrot.render_visuals().variant,
            EntityVariant::Parrot(ParrotVariant::Gray)
        );
        let mut axolotl = spawn(MobKind::Axolotl);
        axolotl.variants.axolotl = Some(AxolotlVariant::Cyan);
        assert_eq!(
            axolotl.render_visuals().variant,
            EntityVariant::Axolotl(AxolotlVariant::Cyan)
        );
        let fish = TropicalFishVariant {
            shape: TropicalFishShape::Large,
            pattern: TropicalFishPattern::Spotty,
            base_color: SheepColor::Blue,
            pattern_color: SheepColor::Red,
        };
        let mut tropical = spawn(MobKind::TropicalFish);
        tropical.variants.tropical_fish = Some(fish);
        assert_eq!(
            tropical.render_visuals().variant,
            EntityVariant::TropicalFish(fish)
        );

        // Renard : variante neige + sommeil (animation).
        let mut fox = spawn(MobKind::Fox);
        fox.variants.fox = Some(FoxVariant::Snow);
        fox.variants.fox_sleeping = Some(true);
        let visuals = fox.render_visuals();
        assert_eq!(visuals.variant, EntityVariant::Fox(FoxVariant::Snow));
        assert!(visuals.animation.sleeping, "renard endormi");

        // Lapin.
        let mut rabbit = spawn(MobKind::Rabbit);
        rabbit.variants.rabbit = Some(RabbitVariant::Killer);
        assert_eq!(
            rabbit.render_visuals().variant,
            EntityVariant::Rabbit(RabbitVariant::Killer)
        );

        // Lama : couleur + tapis, puis lama marchand.
        let mut llama = spawn(MobKind::Llama);
        llama.variants.llama_color = Some(LlamaColor::Gray);
        llama.variants.llama_decor = Some(LlamaDecor::Carpet(SheepColor::Red));
        assert_eq!(
            llama.render_visuals().variant,
            EntityVariant::Llama {
                color: LlamaColor::Gray,
                decor: LlamaDecor::Carpet(SheepColor::Red),
            }
        );
        let mut trader = spawn(MobKind::TraderLlama);
        trader.variants.llama_trader = Some(true);
        assert_eq!(
            trader.render_visuals().variant,
            EntityVariant::Llama {
                color: LlamaColor::Creamy,
                decor: LlamaDecor::Trader,
            }
        );

        // Villageois : les champs typés priment sur `VillagerState`.
        let mut villager = spawn(MobKind::Villager);
        villager.variants.villager_type = Some(VillagerType::Desert);
        villager.variants.villager_profession = Some(VillagerProfession::Librarian);
        villager.variants.villager_level = Some(VillagerLevel::Master);
        assert_eq!(
            villager.render_visuals().variant,
            EntityVariant::Villager(VillagerVariant {
                kind: VillagerType::Desert,
                profession: VillagerProfession::Librarian,
                level: VillagerLevel::Master,
            })
        );

        // Loup : collier + texture apprivoisée (`WolfCollarLayer`).
        let mut wolf = spawn(MobKind::Wolf);
        wolf.variants.wolf_collar = Some(SheepColor::Cyan);
        assert_eq!(wolf.variants.wolf_collar, Some(SheepColor::Cyan));
        assert!(matches!(
            wolf.render_visuals().variant,
            EntityVariant::Wolf {
                collar: Some(SheepColor::Cyan)
            }
        ));
        // Mooshroom : variante rouge/brune rendue.
        let mut mooshroom = spawn(MobKind::Mooshroom);
        mooshroom.variants.mooshroom = Some(MooshroomVariant::Brown);
        assert_eq!(
            mooshroom.render_visuals().variant,
            EntityVariant::Mooshroom(MooshroomVariant::Brown)
        );
        assert_eq!(mooshroom.variants.mooshroom, Some(MooshroomVariant::Brown));
    }

    // ── Comportements signature (P5d) ───────────────────────────────────────

    /// **Creeper** : mèche de 30 ticks (1.5 s, Creeper.java:50) déclenchée à
    /// ≤ 3 blocs (SwellGoal.java:21), explosion de rayon 3 aux dégâts
    /// d'`Explosion.java:186-198` ; le creeper meurt.
    #[test]
    fn creeper_meche_1_5s_et_explosion() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Creeper, 8.5, 300.0, 8.5);
        let player = player_at(10.0, 300.0, 8.5); // 1.5 bloc : dans le rayon 3
        let mut hits: Vec<(i32, f32)> = Vec::new();
        for tick in 0..40 {
            if let Some(dmg) = mob.tick(&mut world, Some(&player)) {
                hits.push((tick, dmg));
            }
        }
        assert_eq!(hits.len(), 1, "une seule explosion : {hits:?}");
        assert_eq!(hits[0].0, CREEPER_MAX_SWELL - 1, "mèche 30 ticks (1.5 s)");
        // Formule d'explosion : d = 1.5, d12 = 1.5/6 = 0.25, d10 = 0.75
        // → (0.75² + 0.75)/2 × 42 + 1 = 28.58 → 28.
        assert_eq!(hits[0].1, 28.0, "dégâts d'explosion Vanilla");
        assert!(mob.is_dead(), "le creeper meurt en explosant");
        assert_eq!(mob.ai.swell, CREEPER_MAX_SWELL);

        // Joueur en fuite : la mèche redescend de 1/tick (`Creeper.tick`,
        // l. 132-140 ; `SwellGoal.tick` : d² > 49 → direction -1) et
        // l'explosion n'a pas lieu.
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Creeper, 8.5, 300.0, 8.5);
        let close = player_at(10.0, 300.0, 8.5);
        for _ in 0..5 {
            mob.tick(&mut world, Some(&close));
        }
        assert_eq!(mob.ai.swell, 5, "5 ticks de mèche");
        let far = player_at(25.0, 300.0, 8.5);
        for _ in 0..10 {
            assert_eq!(mob.tick(&mut world, Some(&far)), None);
        }
        assert_eq!(mob.ai.swell, 0, "mèche désamorcée");
        assert!(!mob.is_dead());
    }

    /// **Enderman** : aggro au regard après 5 ticks (EnderMan.java:485-489) et
    /// téléportation aléatoire ±32 blocs quand le joueur le fixe de près
    /// (l. 509-528, 249-258).
    #[test]
    fn enderman_aggro_au_regard_et_teleportation() {
        let mut world = teleport_world();
        let mut mob = spawn_mob(MobKind::Enderman, 16.5, 300.0, 16.5);
        let mut player = player_at(14.5, 300.0, 16.5); // 2 blocs
                                                       // Le joueur regarde les yeux de l'enderman (2.9 de haut) : pitch négatif.
        let mob_eye = mob.eye_position();
        let pe = Vector3::new(
            player.position.x,
            player.position.y + physics::PLAYER_EYE_HEIGHT,
            player.position.z,
        );
        player.camera.yaw = 0.0; // +X
        player.camera.pitch = pitch_between(pe, mob_eye);
        assert!(
            mob.is_looking_at_me(&world, &player),
            "le regard doit toucher les yeux"
        );

        for _ in 0..2 {
            mob.tick(&mut world, Some(&player));
        }
        assert_eq!(mob.ai.stare_ticks, 2);
        assert!(
            !mob.melee_goal_usable(Some(&player)),
            "aggro après 5 ticks seulement"
        );
        for _ in 0..3 {
            mob.tick(&mut world, Some(&player));
        }
        assert_eq!(mob.ai.stare_ticks, ENDERMAN_AGGRO_TICKS);
        assert!(mob.melee_goal_usable(Some(&player)), "aggro acquis");

        // Fixé à < 4 blocs : il se téléporte (destination ±32, sol valide).
        let before = mob.position;
        let mut moved = false;
        for _ in 0..30 {
            mob.tick(&mut world, Some(&player));
            if (mob.position - before).magnitude() > 1.0 {
                moved = true;
                break;
            }
        }
        assert!(
            moved,
            "l'enderman doit se téléporter : {:?} → {:?}",
            before, mob.position
        );
        assert!(mob.position.x.is_finite() && mob.position.y >= 300.0);

        // Sans regard, pas d'aggro.
        let mut world = teleport_world();
        let mut calm = spawn_mob(MobKind::Enderman, 16.5, 300.0, 16.5);
        let away = player_at(14.5, 300.0, 16.5);
        for _ in 0..20 {
            calm.tick(&mut world, Some(&away)); // caméra yaw 0 → +X : le mob est derrière
        }
        assert_eq!(calm.ai.stare_ticks, 0);
        assert!(!calm.melee_goal_usable(Some(&away)));
        assert_ne!(calm.ai.active, Some(Goal::MeleeAttack));
    }

    /// **Slime** : saut périodique (`rand(20)+10` ticks, Slime.java:149-151),
    /// vitesse verticale 0.42, taille par défaut 4 (AABB × 1.02), dégâts de
    /// contact = taille (l. 209-233, 1786).
    #[test]
    fn slime_saute_periodiquement_et_taille() {
        // Île 64×64 (le slime parcourt jusqu'à ~30 blocs en 150 ticks à
        // 0.6 bloc/tick pendant les sauts) ; centre 32.5,32.5.
        let mut world = World::with_seed(21);
        for cx in 0..=3 {
            for cz in 0..=3 {
                world.get_or_create_chunk(cx, cz);
            }
        }
        for x in 0..64 {
            for z in 0..64 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
                world.set_block_world(x, 300, z, BLOCK_AIR);
                world.set_block_world(x, 301, z, BLOCK_AIR);
            }
        }
        let mut mob = spawn_mob(MobKind::Slime, 32.5, 300.0, 32.5);
        assert_eq!(mob.size, 4, "taille par défaut (PV du registre = 4²)");
        assert!((mob.aabb().max.y - mob.aabb().min.y - 2.04 * 1.02).abs() < 1e-3);
        assert!((mob.width() - 2.04 * 1.02).abs() < 1e-3);
        assert_eq!(behaviors::slime_speed(mob.size), 0.6);

        let mut jumps = 0;
        let mut prev_vy = 0.0f32;
        let mut last_jump_tick: Option<i32> = None;
        for tick in 0..150 {
            mob.tick(&mut world, None);
            if mob.velocity.y > 0.3 && prev_vy <= 0.3 {
                jumps += 1;
                if let Some(last) = last_jump_tick {
                    // `rand(20)+10` ticks de délai (Slime.java:149-151) + temps
                    // de vol (~10 ticks).
                    let gap = tick - last;
                    assert!(
                        (10..=50).contains(&gap),
                        "délai de saut hors bornes : {gap}"
                    );
                }
                last_jump_tick = Some(tick);
            }
            prev_vy = mob.velocity.y;
        }
        assert!(jumps >= 3, "sauts périodiques attendus : {jumps}");
        assert!(
            (mob.position.x - 32.5).abs() + (mob.position.z - 32.5).abs() > 0.5,
            "direction aléatoire : le slime doit bouger"
        );

        // Taille 2 : AABB × 0.51, vitesse 0.4.
        let mut small = spawn_mob(MobKind::Slime, 8.5, 300.0, 8.5);
        small.size = 2;
        assert!((small.aabb().max.y - small.aabb().min.y - 2.04 * 0.51).abs() < 1e-3);
        assert_eq!(behaviors::slime_speed(small.size), 0.4);

        // Contact : joueur à 1 bloc, dégâts = taille (+2 magma).
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::MagmaCube, 8.5, 300.0, 8.5);
        let player = player_at(9.5, 300.0, 8.5);
        let mut hits: Vec<f32> = Vec::new();
        for _ in 0..60 {
            if let Some(d) = mob.tick(&mut world, Some(&player)) {
                hits.push(d);
            }
        }
        assert!(!hits.is_empty(), "le magma cube blesse au contact");
        assert!(
            hits.iter().all(|d| (*d - 6.0).abs() < 1e-3),
            "taille +2 (MagmaCube.java:82-84) : {hits:?}"
        );
    }

    /// **Araignée** : grimpe un mur en collision horizontale
    /// (`Spider.java:79-82`, `LivingEntity.java:2149-2151`) ; la vache, non.
    #[test]
    fn araignee_grimpe_un_mur() {
        let mut world = flat_world();
        for y in 300..=303 {
            for z in 0..32 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let mut spider = spawn_mob(MobKind::Spider, 8.5, 300.0, 16.5);
        spider.ai.clear_goals(); // physique seule : poussée horizontale vers le mur
        let mut max_y = spider.position.y;
        for _ in 0..40 {
            spider.ai.desired = Vector3::new(0.1, 0.0, 0.0);
            spider.apply_physics(&world, false);
            max_y = max_y.max(spider.position.y);
        }
        assert!(max_y > 300.5, "l'araignée doit grimper : max_y={max_y}");

        // Témoin : une vache poussée contre le même mur ne grimpe pas.
        let mut cow = spawn_mob(MobKind::Cow, 8.5, 300.0, 16.5);
        cow.ai.clear_goals();
        let mut cow_max = cow.position.y;
        for _ in 0..40 {
            cow.ai.desired = Vector3::new(0.1, 0.0, 0.0);
            cow.apply_physics(&world, false);
            cow_max = cow_max.max(cow.position.y);
        }
        assert!(cow_max < 300.5, "la vache ne grimpe pas : {cow_max}");
    }

    /// **Mouton** : mange l'herbe (`EatBlockGoal.java:106-129`) — le bloc
    /// d'herbe sous ses pieds devient de la terre ; l'animation dure 20 ticks.
    #[test]
    fn mouton_mange_l_herbe() {
        let mut world = flat_world();
        world.set_block_world(8, 299, 8, BLOCK_GRASS_BLOCK);
        let mut mob = spawn_mob(MobKind::Sheep, 8.5, 300.0, 8.5);
        // `EatBlockGoal` n'exige pas de tick par tick : `start()` pose
        // `eatAnimationTick = adjustedTickDelay(40)` = 20 et le but n'est
        // tické qu'aux ticks complets du sélecteur (1 tick de but / 2 ticks
        // de monde, `Mob.serverAiStep`) — soit 40 ticks de monde en Vanilla.
        // On exerce directement les 20 ticks de but (le tirage 1/1000 de
        // `canUse` est testé séparément par le sélecteur).
        mob.goal_start(&world, Goal::EatBlock, None, false, &EntityView::default());
        assert_eq!(mob.ai.eat_ticks, EAT_ANIMATION_TICKS);
        for _ in 0..EAT_ANIMATION_TICKS {
            mob.goal_tick(&mut world, Goal::EatBlock, None, false, false, DEFAULT_DIFFICULTY, &EntityView::default());
        }
        assert_eq!(
            world.get_block_world(8, 299, 8),
            BLOCK_DIRT,
            "l'herbe mangée devient de la terre"
        );

        // Herbe haute aux pieds (`Blocks.GRASS` = BLOCK_GRASS_PLANT) : détruite.
        let mut world = flat_world();
        world.set_block_world(8, 300, 8, BLOCK_GRASS_PLANT);
        let mut mob = spawn_mob(MobKind::Sheep, 8.5, 300.0, 8.5);
        mob.goal_start(&world, Goal::EatBlock, None, false, &EntityView::default());
        assert_eq!(mob.ai.eat_ticks, EAT_ANIMATION_TICKS);
        for _ in 0..EAT_ANIMATION_TICKS {
            mob.goal_tick(&mut world, Goal::EatBlock, None, false, false, DEFAULT_DIFFICULTY, &EntityView::default());
        }
        assert_eq!(world.get_block_world(8, 300, 8), BLOCK_AIR);
    }

    /// **Squelette** : le tir (`RangedBowAttackGoal`, AbstractSkeleton.java:50)
    /// remplace la mêlée (`reassessWeaponGoal` l. 153-176) — le squelette tire
    /// des flèches (`take_pending_projectile`) sans jamais blesser au contact.
    #[test]
    fn squelette_tire_a_l_arc_pas_de_melee() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Skeleton, 8.5, 300.0, 8.5);
        assert!(
            !mob.ai.has_goal(Goal::MeleeAttack),
            "pas de MeleeAttackGoal pour le squelette"
        );
        let player = player_at(18.5, 300.0, 8.5); // 10 blocs
        let mut shots = 0;
        for _ in 0..40 {
            assert_eq!(mob.tick(&mut world, Some(&player)), None, "jamais de mêlée");
            if let Some(arrow) = mob.take_pending_projectile() {
                shots += 1;
                // `AbstractSkeleton.performRangedAttack` : vitesse 1.6 vers la
                // cible (inaccuracy 6 en difficulté normale → dispersion).
                assert!(
                    (arrow.velocity.magnitude() - 1.6).abs() < 0.2,
                    "vitesse 1.6 : {:?}",
                    arrow.velocity
                );
                assert!(arrow.velocity.x > 0.0, "tir vers la cible (+X)");
                assert_eq!(arrow.pickup, projectile::Pickup::Disallowed);
            }
        }
        assert!(shots >= 1, "le squelette doit tirer en 40 ticks");
        // La flèche visait la cible (vers +X).
        assert!(mob.ai.ranged.engaged);
    }

    /// **Cadence de tir** (`RangedBowAttackGoal.java:120-133`, difficulté
    /// normale) : 20 ticks d'armement + 40 ticks d'intervalle = un tir tous les
    /// 60 ticks ; le premier part au 21e tick.
    #[test]
    fn squelette_cadence_de_tir_60_ticks() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Skeleton, 8.5, 300.0, 8.5);
        let player = player_at(18.5, 300.0, 8.5); // 10 blocs : à portée (15)
        let mut fire_ticks: Vec<i32> = Vec::new();
        for tick in 1..=200 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
            if mob.take_pending_projectile().is_some() {
                fire_ticks.push(tick);
            }
        }
        assert_eq!(fire_ticks.len(), 3, "3 tirs en 200 ticks : {fire_ticks:?}");
        assert!(
            (19..=21).contains(&fire_ticks[0]),
            "premier tir après l'armement de 20 ticks : {fire_ticks:?}"
        );
        for w in fire_ticks.windows(2) {
            assert_eq!(w[1] - w[0], 60, "cadence 20 + 40 ticks : {fire_ticks:?}");
        }
    }

    /// **Recul si proche** (`RangedBowAttackGoal.java:101-108`) : une fois la
    /// vue stable (20 ticks) et la cible à moins de 0.25 × 15² ≈ 7.5 blocs, le
    /// squelette recule (`strafingBackwards`) au lieu d'avancer.
    #[test]
    fn squelette_recule_quand_la_cible_est_proche() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Skeleton, 16.5, 300.0, 16.5);
        let player = player_at(12.0, 300.0, 16.5); // 4.5 blocs < 7.5
                                                   // 20 ticks de vue puis strafe : le squelette doit s'éloigner.
        for _ in 0..25 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
        }
        assert!(mob.ai.ranged.strafing_backwards, "recul armé");
        assert!(mob.ai.ranged.strafing_time > -1, "strafe actif");
        let d0 = mob.distance_to_player(&player);
        for _ in 0..40 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
        }
        let d1 = mob.distance_to_player(&player);
        assert!(d1 > d0, "le squelette recule : {d0} → {d1}");
    }

    /// **Hors portée** (16 blocs de poursuite) : pas de tir, buts normaux.
    #[test]
    fn squelette_hors_portee_pas_de_tir() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Skeleton, 8.5, 300.0, 8.5);
        let player = player_at(30.5, 300.0, 8.5); // 22 blocs
        for _ in 0..60 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
            assert!(mob.take_pending_projectile().is_none());
        }
        assert!(!mob.ai.ranged.engaged);
        assert_eq!(mob.ai.ranged.attack_time, -1);
    }

    /// **Stray** : même `AbstractSkeleton` (AbstractSkeleton.java:68-79), même
    /// cadence que le squelette.
    #[test]
    fn stray_tire_comme_le_squelette() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Stray, 8.5, 300.0, 8.5);
        let player = player_at(18.5, 300.0, 8.5);
        let mut fire_ticks: Vec<i32> = Vec::new();
        for tick in 1..=100 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
            if mob.take_pending_projectile().is_some() {
                fire_ticks.push(tick);
            }
        }
        // Tirs aux ticks 21 et 81 (20 d'armement + 40 d'intervalle).
        assert_eq!(fire_ticks, vec![21, 81], "cadence du stray");
    }

    /// **Poisson** : nage en eau (`FishSwimGoal` = `RandomSwimmingGoal(1.0, 40)`,
    /// AbstractFish.java:186-197) — la position change et reste dans l'eau.
    #[test]
    fn poisson_nage_dans_l_eau() {
        let mut world = flat_world();
        for x in 4..20 {
            for z in 4..20 {
                // Fond solide sous la colonne d'eau (sinon le poisson coule
                // hors de l'eau une fois la dalle de `flat_world` remplacée).
                world.set_block_world(x, 298, z, BLOCK_STONE);
                for y in 299..=301 {
                    world.set_block_world(x, y, z, BLOCK_WATER);
                }
            }
        }
        let mut mob = spawn_mob(MobKind::Cod, 8.5, 300.0, 8.5);
        let start = mob.position;
        for _ in 0..200 {
            mob.tick(&mut world, None);
        }
        let moved = (mob.position.x - start.x).abs() + (mob.position.z - start.z).abs();
        assert!(moved > 1.0, "le poisson doit nager : déplacement={moved}");
        assert!(
            mob.in_water(&world),
            "il reste dans l'eau : {:?}",
            mob.position
        );
    }

    /// `PanicGoal` : un mob blessé fuit (PanicGoal.java:158-207) — la position
    /// s'éloigne du point d'attaque pendant la fenêtre de 100 ticks.
    #[test]
    fn panic_fuit_apres_une_blessure() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Cow, 16.5, 300.0, 16.5);
        let player = player_at(16.5, 300.0, 16.5); // au contact
        assert!(mob.hurt(1.0));
        let mut fled = 0.0f32;
        for _ in 0..60 {
            mob.tick(&mut world, Some(&player));
            fled = fled.max(mob.distance_to_player(&player));
        }
        assert!(fled > 3.0, "la vache paniquée doit fuir : {fled}");
    }

    /// `AvoidEntityGoal<Player>` : le poisson évite le joueur (rayon 8,
    /// AbstractFish.java:88) sans jamais l'attaquer.
    #[test]
    fn poisson_evite_le_joueur() {
        let mut world = flat_world();
        for x in 4..20 {
            for z in 4..20 {
                for y in 299..=301 {
                    world.set_block_world(x, y, z, BLOCK_WATER);
                }
            }
        }
        let mut mob = spawn_mob(MobKind::Cod, 8.5, 300.0, 8.5);
        let player = player_at(9.5, 300.0, 8.5);
        let d0 = mob.distance_to_player(&player);
        for _ in 0..80 {
            assert_eq!(
                mob.tick(&mut world, Some(&player)),
                None,
                "un poisson ne mord pas"
            );
        }
        let d1 = mob.distance_to_player(&player);
        assert!(d1 > d0, "le poisson doit s'éloigner : {d0} → {d1}");
    }

    /// `FollowParentGoal` : le bébé suit l'adulte assigné par
    /// `ai::assign_parents` (FollowParentGoal.java:332-385).
    #[test]
    fn bebe_suit_le_parent() {
        let mut world = flat_world();
        let mut rng = 17u32;
        let mut mobs = vec![
            Mob::new(MobKind::Cow, Vector3::new(16.5, 300.0, 16.5), &mut rng),
            Mob::new_baby(MobKind::Cow, Vector3::new(10.5, 300.0, 16.5), &mut rng),
        ];
        ai::assign_parents(&mut mobs);
        assert!(mobs[1].ai.parent_pos.is_some(), "parent assigné");
        let d0 = (mobs[0].position - mobs[1].position).magnitude();
        let mut min_d = d0;
        for _ in 0..120 {
            ai::assign_parents(&mut mobs);
            for m in mobs.iter_mut() {
                m.tick(&mut world, None);
            }
            min_d = min_d.min((mobs[0].position - mobs[1].position).magnitude());
        }
        // Le bébé rejoint le parent (< 3 blocs, FollowParentGoal.java:368) ;
        // `canContinueToUse` s'arrête dès d² < 9 et le but peut repartir
        // ensuite (sélecteur Vanilla à ticks complets).
        assert!(
            min_d < 4.0,
            "le bébé doit rejoindre le parent : min={min_d}"
        );
    }

    // ── Parité IA (ligne de vue, recul, portes, NBT, calmar) ────────────────

    /// Recul de mêlée (`LivingEntity.knockback(0.4)`) : l'attaque pose une
    /// vitesse à appliquer au joueur, dans l'axe mob → joueur.
    #[test]
    fn melee_pose_un_recul_vers_le_joueur() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        let player = player_at(9.6, 300.0, 8.5);
        let mut knockback = None;
        for _ in 0..10 {
            if mob.tick(&mut world, Some(&player)).is_some() {
                knockback = mob.take_pending_knockback();
                break;
            }
        }
        let kb = knockback.expect("le coup doit poser un recul");
        assert!(kb.x > 0.0, "recul vers +X (joueur à l'est) : {kb:?}");
        assert!(kb.x <= 0.4 + 1.0e-4, "impulsion 0.4 bornée : {kb:?}");
        // Le recul est consommé une seule fois.
        assert!(mob.take_pending_knockback().is_none());
    }

    /// Ligne de vue de mêlée (`MeleeAttackGoal.canPerformAttack`) : pas de coup
    /// à travers une porte fermée, même à portée d'AABB ; porte ouverte → coup.
    #[test]
    fn melee_ne_frappe_pas_a_travers_une_porte_fermee() {
        let mut world = flat_world();
        let lower = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "lower"), ("facing", "east"), ("open", "false")],
        )
        .unwrap();
        let upper = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "upper"), ("facing", "east"), ("open", "false")],
        )
        .unwrap();
        world.set_state_world(10, 300, 8, lower);
        world.set_state_world(10, 301, 8, upper);
        let mut mob = spawn_mob(MobKind::Zombie, 9.5, 300.0, 8.5);
        let player = player_at(10.5, 300.0, 8.5);
        assert!(mob.within_attack_reach(&player), "portée d'AABB");
        for _ in 0..10 {
            assert_eq!(
                mob.tick(&mut world, Some(&player)),
                None,
                "pas de coup à travers la porte"
            );
        }

        // Porte ouverte : la ligne de vue passe, le coup porte.
        let open = crate::world::block::state_with_over(lower, &[("open", "true")]).unwrap();
        let open_upper = crate::world::block::state_with_over(upper, &[("open", "true")]).unwrap();
        world.set_state_world(10, 300, 8, open);
        world.set_state_world(10, 301, 8, open_upper);
        let mut hit = false;
        for _ in 0..5 {
            if mob.tick(&mut world, Some(&player)).is_some() {
                hit = true;
                break;
            }
        }
        assert!(hit, "coup après ouverture de la porte");
    }

    /// Ligne de vue : un squelette ne tire pas à travers un mur ; le mur
    /// retiré, l'engagement reprend (`NearestAttackableTargetGoal.mustSee`).
    #[test]
    fn squelette_ne_tire_pas_a_travers_un_mur() {
        let mut world = flat_world();
        for y in 300..=301 {
            for z in 4..=12 {
                world.set_block_world(13, y, z, BLOCK_STONE);
            }
        }
        let mut mob = spawn_mob(MobKind::Skeleton, 8.5, 300.0, 8.5);
        let player = player_at(18.5, 300.0, 8.5);
        for _ in 0..60 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
            assert!(
                mob.take_pending_projectile().is_none(),
                "aucune flèche à travers le mur"
            );
        }
        assert!(!mob.ai.ranged.engaged, "pas d'engagement sans ligne de vue");

        // Mur retiré : le squelette voit la cible et arme (20 ticks).
        for y in 300..=301 {
            for z in 4..=12 {
                world.set_block_world(13, y, z, BLOCK_AIR);
            }
        }
        let mut shots = 0;
        for _ in 0..40 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
            if mob.take_pending_projectile().is_some() {
                shots += 1;
            }
        }
        assert!(shots >= 1, "tir après retour de la ligne de vue");
    }

    /// Porte fermée d'un mur : le zombie la casse en difficulté **hard** après
    /// `DOOR_BREAK_TICKS` (BreakDoorGoal) puis atteint le joueur.
    #[test]
    fn zombie_casse_la_porte_en_hard() {
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let lower = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "lower"), ("facing", "east")],
        )
        .unwrap();
        let upper = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "upper"), ("facing", "east")],
        )
        .unwrap();
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);

        let player = player_at(14.5, 300.0, 16.5);
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 16.5);
        let mut reached = false;
        for _ in 0..420 {
            mob.tick_ctx(&mut world, Some(&player), false, 3);
            if mob.distance_to_player(&player) < 2.5 {
                reached = true;
                break;
            }
        }
        assert_eq!(world.get_block_world(10, 300, 16), BLOCK_AIR, "porte basse");
        assert_eq!(world.get_block_world(10, 301, 16), BLOCK_AIR, "porte haute");
        assert!(
            reached,
            "le zombie passe la porte cassée : d={}",
            mob.distance_to_player(&player)
        );

        // Difficulté normale : pas de casse (BreakDoorGoal exige hard).
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);
        let mut normal = spawn_mob(MobKind::Zombie, 8.5, 300.0, 16.5);
        for _ in 0..300 {
            normal.tick_ctx(&mut world, Some(&player), false, 2);
        }
        assert_eq!(
            crate::world::block::block_of_state(world.get_state_world(10, 300, 16)),
            BLOCK_OAK_DOOR,
            "difficulté normale : porte intacte"
        );
    }

    /// `VillagerOpenDoorGoal` : le villageois ouvre la porte qui bloque sa
    /// cible (état `open=true` sur les deux moitiés).
    #[test]
    fn villageois_ouvre_la_porte() {
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let lower = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "lower"), ("facing", "east")],
        )
        .unwrap();
        let upper = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "upper"), ("facing", "east")],
        )
        .unwrap();
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);

        let mut rng = 3u32;
        let mut mob = crate::entity::villager::spawn_villager(
            crate::minecraft_data::Profession::Farmer,
            None,
            Vector3::new(8.5, 300.0, 16.5),
            &mut rng,
        );
        {
            let state = mob.villager.as_mut().unwrap();
            state.day_time = 6_000;
            state.move_goal = crate::entity::villager::VillagerMoveGoal::Random;
            state.target = Some(Vector3::new(14.5, 300.0, 16.5));
            state.target_ticks = 200;
        }
        for _ in 0..30 {
            mob.tick(&mut world, None);
        }
        assert_eq!(
            crate::world::block::property(world.get_state_world(10, 300, 16), "open"),
            Some("true"),
            "porte basse ouverte"
        );
        assert_eq!(
            crate::world::block::property(world.get_state_world(10, 301, 16), "open"),
            Some("true"),
            "porte haute ouverte"
        );
    }

    /// `RaiderOpenDoorGoal` : en difficulté normale (pas de casse hard), le
    /// vindicator ouvre la porte en bois ; en hard il la casse (but 1).
    #[test]
    fn vindicator_ouvre_en_normal_et_casse_en_hard() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let lower = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "lower"), ("facing", "east")],
        )
        .unwrap();
        let upper = crate::world::block::state_with(
            BLOCK_OAK_DOOR,
            &[("half", "upper"), ("facing", "east")],
        )
        .unwrap();
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);

        let player = player_at(14.5, 300.0, 16.5);
        let mut mob = spawn_mob(MobKind::Vindicator, 8.5, 300.0, 16.5);
        for _ in 0..40 {
            mob.tick_ctx(&mut world, Some(&player), false, 2);
        }
        assert_eq!(
            crate::world::block::property(world.get_state_world(10, 300, 16), "open"),
            Some("true"),
            "normal : ouverture (RaiderOpenDoorGoal)"
        );

        // Hard : BreakDoorGoal (priorité 1) casse la porte au lieu de l'ouvrir.
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);
        let mut mob = spawn_mob(MobKind::Vindicator, 8.5, 300.0, 16.5);
        for _ in 0..DOOR_BREAK_TICKS + 20 {
            mob.tick_ctx(&mut world, Some(&player), false, 3);
        }
        assert_eq!(
            world.get_block_world(10, 300, 16),
            BLOCK_AIR,
            "hard : porte cassée"
        );
        assert_eq!(world.get_block_world(10, 301, 16), BLOCK_AIR);
    }

    /// Une porte **en fer** n'est ni cassable ni ouvrable par l'IA
    /// (`BlockTags.WOODEN_DOORS`) : elle reste fermée même en hard.
    #[test]
    fn porte_en_fer_non_cassable_par_les_mobs() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let iron = crate::minecraft_data::id_by_name("iron_door").expect("iron_door");
        let mut world = flat_world();
        for z in 0..32 {
            for y in 300..=302 {
                world.set_block_world(10, y, z, BLOCK_STONE);
            }
        }
        let lower = crate::world::block::state_with(iron, &[("half", "lower"), ("facing", "east")])
            .unwrap();
        let upper = crate::world::block::state_with(iron, &[("half", "upper"), ("facing", "east")])
            .unwrap();
        world.set_state_world(10, 300, 16, lower);
        world.set_state_world(10, 301, 16, upper);

        let player = player_at(14.5, 300.0, 16.5);
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 16.5);
        for _ in 0..DOOR_BREAK_TICKS + 20 {
            mob.tick_ctx(&mut world, Some(&player), false, 3);
        }
        assert_eq!(
            crate::world::block::block_of_state(world.get_state_world(10, 300, 16)),
            iron,
            "porte en fer intacte"
        );
        assert_eq!(
            crate::world::block::property(world.get_state_world(10, 300, 16), "open"),
            Some("false"),
            "porte en fer fermée"
        );
    }

    /// NBT des timers d'IA : `AngerTime` et `Fuse`/`ignited` font un
    /// aller-retour, et sont retirés quand le timer est nul.
    #[test]
    fn nbt_des_goals_aller_retour() {
        let mut mob = spawn_mob(MobKind::Creeper, 8.5, 300.0, 8.5);
        mob.ai.anger_ticks = 123;
        mob.ai.swell = 12;
        mob.ai.swell_dir = 1;
        let mut nbt = Tag::Compound(Vec::new());
        mob.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("AngerTime").and_then(|t| t.as_i32()), Some(123));
        assert_eq!(nbt.get("Fuse").and_then(|t| t.as_i16()), Some(12));
        assert_eq!(nbt.get("ignited").and_then(|t| t.as_i8()), Some(1));

        let mut loaded = spawn_mob(MobKind::Creeper, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        assert_eq!(loaded.ai.anger_ticks, 123);
        assert_eq!(loaded.ai.swell, 12);
        assert_eq!(loaded.ai.swell_dir, 1);

        // Timers à zéro : les clés ne doivent pas rester.
        mob.ai.anger_ticks = 0;
        mob.ai.swell = 0;
        mob.write_goal_nbt(&mut nbt);
        assert!(nbt.get("AngerTime").is_none());
        assert!(nbt.get("Fuse").is_none());
        assert!(nbt.get("ignited").is_none());

        // `Zombie.CanBreakDoors` : capacité persistée.
        let mut zombie = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        assert!(zombie.ai.can_break_doors, "zombie : casse les portes");
        zombie.ai.can_break_doors = false;
        let mut z_nbt = Tag::Compound(Vec::new());
        zombie.write_goal_nbt(&mut z_nbt);
        assert_eq!(z_nbt.get("CanBreakDoors").and_then(|t| t.as_i8()), Some(0));
        let mut loaded = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        loaded.apply_goal_nbt(&z_nbt);
        assert!(!loaded.ai.can_break_doors);
    }

    /// Formules `generateSpeed` / `generateJumpStrength` / `generateMaxHealth`
    /// et bornes des attributs (`AbstractHorse.java:84-100, 973-983`).
    #[test]
    fn attributs_cheval_formules_et_bornes() {
        assert!((generate_horse_speed(0.0, 0.0, 0.0) - 0.1125).abs() < 1e-6);
        assert!((generate_horse_speed(1.0, 1.0, 1.0) - 0.3375).abs() < 1e-6);
        assert!((generate_horse_speed(0.5, 0.25, 0.75) - 0.225).abs() < 1e-6);
        assert!((generate_horse_jump_strength(0.0, 0.0, 0.0) - 0.4).abs() < 1e-6);
        assert!((generate_horse_jump_strength(1.0, 1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!((generate_horse_jump_strength(0.5, 0.25, 0.75) - 0.7).abs() < 1e-6);
        assert_eq!(generate_horse_max_health(0, 0), 15.0);
        assert_eq!(generate_horse_max_health(7, 8), 30.0);
    }

    /// Le tirage de naissance est déterministe pour une graine, dans les
    /// bornes, et les espèces à coffre ne tirent pas (`createAttributes`).
    #[test]
    fn attributs_cheval_tirage_deterministe() {
        let mut rng_a = 0x1234_5678u32;
        let mut rng_b = 0x1234_5678u32;
        let horse_a = Mob::new(
            MobKind::Horse,
            Vector3::new(0.0, 64.0, 0.0),
            &mut rng_a,
        );
        let horse_b = Mob::new(
            MobKind::Horse,
            Vector3::new(0.0, 64.0, 0.0),
            &mut rng_b,
        );
        assert_eq!(horse_a.horse_movement_speed, horse_b.horse_movement_speed);
        assert_eq!(horse_a.horse_jump_strength, horse_b.horse_jump_strength);
        assert_eq!(horse_a.horse_max_health, horse_b.horse_max_health);
        assert!(
            (0.1125..=0.3375).contains(&horse_a.horse_movement_speed),
            "vitesse {}",
            horse_a.horse_movement_speed
        );
        assert!(
            (0.4..=1.0).contains(&horse_a.horse_jump_strength),
            "saut {}",
            horse_a.horse_jump_strength
        );
        assert!(
            (15.0..=30.0).contains(&horse_a.horse_max_health),
            "santé {}",
            horse_a.horse_max_health
        );
        assert_eq!(horse_a.health, horse_a.horse_max_health);
        // Deux graines différentes doivent (statistiquement) diverger.
        let mut c = 0xDEAD_BEEFu32;
        let horse_c = Mob::new(
            MobKind::Horse,
            Vector3::new(0.0, 64.0, 0.0),
            &mut c,
        );
        assert!(
            (horse_a.horse_movement_speed - horse_c.horse_movement_speed).abs() > 1e-6
                || (horse_a.horse_jump_strength - horse_c.horse_jump_strength).abs() > 1e-6,
            "graines distinctes → attributs distincts"
        );

        // Âne : `createBaseChestedHorseAttributes` 0.175 / 0.5, sans tirage.
        let mut r1 = 42u32;
        let mut r2 = 42u32;
        let d1 = Mob::new(MobKind::Donkey, Vector3::new(0.0, 64.0, 0.0), &mut r1);
        let d2 = Mob::new(MobKind::Donkey, Vector3::new(0.0, 64.0, 0.0), &mut r2);
        assert_eq!(d1.horse_movement_speed, 0.175);
        assert_eq!(d1.horse_jump_strength, 0.5);
        assert_eq!(r1, r2, "aucun tirage d'attribut pour un âne");
    }

    /// `createOffspringAttribute` : moyenne ± mutation, symétrie aux bornes.
    #[test]
    fn attributs_heritage_mutation_et_bornes() {
        // Sans mutation (r = 0.5 partout) : moyenne exacte.
        let mid = create_offspring_attribute(0.2, 0.3, 0.1, 0.4, 0.5, 0.5, 0.5);
        assert!((mid - 0.25).abs() < 1e-6, "moyenne {mid}");
        // Mutation maximale vers le haut : d1 = |a−b| + 2·0.15·(max−min).
        let d0 = 0.15 * 0.3;
        let d1 = 0.1 + d0 * 2.0;
        let hi = create_offspring_attribute(0.2, 0.3, 0.1, 0.4, 1.0, 1.0, 1.0);
        assert!((hi - (0.25 + d1 * 0.5)).abs() < 1e-6, "haut {hi}");
        let lo = create_offspring_attribute(0.2, 0.3, 0.1, 0.4, 0.0, 0.0, 0.0);
        assert!((lo - (0.25 - d1 * 0.5)).abs() < 1e-6, "bas {lo}");

        let mut rng = 9u32;
        let (max, speed, jump) = inherit_horse_attributes(
            20.0, 0.2, 0.6, 26.0, 0.3, 0.8, &mut rng,
        );
        assert!((15.0..=30.0).contains(&max));
        assert!((MIN_HORSE_MOVEMENT_SPEED..=MAX_HORSE_MOVEMENT_SPEED).contains(&speed));
        assert!((MIN_HORSE_JUMP_STRENGTH..=MAX_HORSE_JUMP_STRENGTH).contains(&jump));
        // Déterminisme.
        let mut rng2 = 9u32;
        let again = inherit_horse_attributes(20.0, 0.2, 0.6, 26.0, 0.3, 0.8, &mut rng2);
        assert_eq!((max, speed, jump), again);
    }

    // ── Warden (`Warden.java`, `WardenAi.java`, `AngerLevel`) ──────────────

    fn spawn_warden(x: f32, y: f32, z: f32) -> Mob {
        let mut mob = spawn_mob(MobKind::Warden, x, y, z);
        mob.on_ground = true;
        mob
    }

    /// `Warden.customServerAiStep` : Darkness toutes les 120 ticks pour un
    /// joueur à moins de 20 blocs (`closerThan`).
    #[test]
    fn warden_darkness_toutes_les_120_ticks_et_rayon_20() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let near = player_at(16.5, 300.0, 34.0); // 17,5 blocs
        let far = player_at(16.5, 300.0, 38.0); // 21,5 blocs

        // tickCount passe de 119 à 120 : `(tickCount + 0) % 120 == 0`.
        mob.age_ticks = 119;
        mob.tick_ctx(&mut world, Some(&near), false, 2);
        assert!(mob.take_pending_warden_darkness());

        // Tick suivant : pas de nouvel envoi.
        mob.tick_ctx(&mut world, Some(&near), false, 2);
        assert!(!mob.take_pending_warden_darkness());

        // Prochain multiple de 120, joueur hors rayon.
        mob.age_ticks = 359;
        mob.tick_ctx(&mut world, Some(&far), false, 2);
        assert!(!mob.take_pending_warden_darkness());

        // Même tick, joueur dans le rayon.
        mob.age_ticks = 359;
        mob.tick_ctx(&mut world, Some(&near), false, 2);
        assert!(mob.take_pending_warden_darkness());
    }

    /// Émergence : 134 ticks (`Mth.ceil(133.59999F)`), sons agitation +
    /// émergence, puis `STANDING`. Invulnérable pendant la pose.
    #[test]
    fn warden_emergence_duree_et_invulnerabilite() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        mob.begin_warden_emerging();
        {
            let w = mob.warden_state().unwrap();
            assert_eq!(w.pose, WardenPose::Emerging);
            assert!(w.pending_sounds.iter().any(|s| s.name == "entity.warden.emerge"));
            assert!(w.pending_sounds.iter().any(|s| s.name == "entity.warden.agitated"));
            assert_eq!(w.dig_cooldown, WARDEN_DIGGING_COOLDOWN);
        }
        // `isInvulnerableTo` : aucun coup ne passe pendant l'émergence.
        assert!(!mob.hurt(50.0), "Warden émergent invulnérable");
        // Hauteur Vanilla `EntityDimensions.fixed(width, 1.0)`.
        assert!((mob.height() - 1.0).abs() < 1e-6);
        for _ in 0..WARDEN_EMERGE_DURATION - 1 {
            mob.tick(&mut world, None);
            assert_eq!(mob.warden_state().unwrap().pose, WardenPose::Emerging);
        }
        mob.tick(&mut world, None);
        let w = mob.warden_state().unwrap();
        assert_eq!(w.pose, WardenPose::Standing);
        assert_eq!(w.pose_ticks, 0);
        assert!((mob.height() - 2.9).abs() < 1e-6);
        assert_eq!(w.dig_cooldown, WARDEN_DIGGING_COOLDOWN);
    }

    /// `AngerLevel.byAnger` : seuils 40/80, plafond 150, décroissance de 1
    /// toutes les 20 ticks (`AngerManagement.tick`).
    #[test]
    fn warden_colere_seuils_plafond_et_decrue() {
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let w = mob.warden_state_mut().unwrap();
        for (anger, level) in [
            (0, WardenAngerLevel::Calm),
            (39, WardenAngerLevel::Calm),
            (40, WardenAngerLevel::Agitated),
            (79, WardenAngerLevel::Agitated),
            (80, WardenAngerLevel::Angry),
            (150, WardenAngerLevel::Angry),
        ] {
            w.anger = anger;
            assert_eq!(w.anger_level(), level, "colère {anger}");
        }
        w.increase_anger(1000, false);
        assert_eq!(w.anger, WARDEN_MAX_ANGER);
        assert_eq!(w.dig_cooldown, WARDEN_DIGGING_COOLDOWN);

        // Gel de l'activité dans EMERGING pour isoler la décroissance.
        w.pose = WardenPose::Emerging;
        w.anger = 100;
        let mut world = flat_world();
        let player = player_at(18.5, 300.0, 16.5);
        for _ in 0..20 {
            mob.tick(&mut world, Some(&player));
        }
        assert_eq!(mob.warden_state().unwrap().anger, 99);
        // Cible absente (`canTargetEntity` faux) → colère retirée.
        for _ in 0..20 {
            mob.tick(&mut world, None);
        }
        assert_eq!(mob.warden_state().unwrap().anger, 0);
    }

    /// Rugissement : `ROAR_DURATION` 84, son au tick 25, puis ciblage et
    /// cooldown sonic 200 (`Roar.start/stop`).
    #[test]
    fn warden_rugissement_son_et_ciblage() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let player = player_at(20.5, 300.0, 16.5);
        {
            let w = mob.warden_state_mut().unwrap();
            w.anger = WARDEN_ANGER_ANGRY;
            w.attack_target = false;
        }
        mob.tick(&mut world, Some(&player));
        {
            let w = mob.warden_state().unwrap();
            assert_eq!(w.pose, WardenPose::Roaring);
            assert!(w.roar_target);
            // `Roar.start` : `increaseAngerAt(target, 20, false)`.
            assert_eq!(w.anger, WARDEN_ANGER_ANGRY + WARDEN_ROAR_ANGER_INCREASE);
        }
        let mut heard_roar = false;
        for _ in 0..WARDEN_ROAR_DURATION {
            mob.tick(&mut world, Some(&player));
            if mob
                .take_warden_sounds()
                .iter()
                .any(|s| s.name == "entity.warden.roar")
            {
                heard_roar = true;
            }
        }
        assert!(heard_roar, "son `entity.warden.roar` au tick 25");
        let w = mob.warden_state().unwrap();
        assert_eq!(w.pose, WardenPose::Standing);
        assert!(w.attack_target, "Roar.stop → setAttackTarget");
        assert!(!w.roar_target);
        assert_eq!(w.sonic_cooldown, 200);
    }

    /// Sonic boom : 60 ticks, tir au tick 34, dégâts 10, recul 2.5/0.5,
    /// cooldown 40 à la fin (`SonicBoom`).
    #[test]
    fn warden_sonic_boom_degats_portee_et_recul() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let player = player_at(16.5, 300.0, 26.5); // 10 blocs en Z
        {
            let w = mob.warden_state_mut().unwrap();
            w.anger = 120;
            w.attack_target = true;
            w.sonic_cooldown = 0;
            w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
        }
        let mut total = 0.0f32;
        let mut fired_tick = None;
        for tick in 0..=WARDEN_SONIC_BOOM_DURATION {
            if let Some(dmg) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                total += dmg;
                if fired_tick.is_none() {
                    fired_tick = Some(tick);
                    let kb = mob.take_pending_knockback().expect("recul sonic");
                    assert!(
                        (kb.x.abs() + kb.z.abs() - WARDEN_SONIC_BOOM_KNOCKBACK_XZ).abs()
                            < 1e-4,
                        "recul horizontal 2.5 : {kb:?}"
                    );
                    // La composante verticale suit `dir.y × 0.5` (≈ 0 pour une
                    // cible à la même hauteur), pas 0.5 constant.
                    assert!(kb.y.abs() <= WARDEN_SONIC_BOOM_KNOCKBACK_Y + 1e-4);
                }
            }
        }
        assert!((total - WARDEN_SONIC_BOOM_DAMAGE).abs() < 1e-6, "10 dégâts");
        assert_eq!(fired_tick, Some(WARDEN_SONIC_BOOM_SOUND_DELAY));
        assert_eq!(
            mob.warden_state().unwrap().pose,
            WardenPose::Standing
        );
        assert_eq!(
            mob.warden_state().unwrap().sonic_cooldown,
            WARDEN_SONIC_BOOM_COOLDOWN
        );
        // Hors portée (XZ 15 / Y 20) : `checkExtraStartConditions` refuse.
        let far = player_at(16.5, 300.0, 36.0);
        mob.warden_state_mut().unwrap().sonic_cooldown = 0;
        for _ in 0..5 {
            mob.tick_ctx(&mut world, Some(&far), false, 2);
        }
        assert_ne!(
            mob.warden_state().unwrap().pose,
            WardenPose::SonicBoom,
            "cible à 19 blocs : pas de sonic boom"
        );
    }

    /// Creusage : 100 ticks puis `DISCARDED` (`Digging`), son `dig` au départ.
    #[test]
    fn warden_creusage_puis_retrait() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        {
            let w = mob.warden_state_mut().unwrap();
            w.anger = 0;
            w.dig_cooldown = 0;
        }
        mob.tick(&mut world, None);
        {
            let w = mob.warden_state().unwrap();
            assert_eq!(w.pose, WardenPose::Digging);
            assert!(w.pending_sounds.iter().any(|s| s.name == "entity.warden.dig"));
        }
        for _ in 0..WARDEN_DIGGING_DURATION - 1 {
            mob.tick(&mut world, None);
            assert!(!mob.is_discarded());
        }
        mob.tick(&mut world, None);
        assert!(mob.is_discarded(), "Digging.stop → remove(DISCARDED)");
    }

    /// Vibration perçue : rayon 16, tendrils + son, colère +35 pour une source
    /// au joueur, puis `VIBRATION_COOLDOWN` 40 (`VibrationUser`).
    #[test]
    fn warden_percoit_les_vibrations_et_s_enerve() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let player = player_at(19.5, 300.0, 16.5);
        crate::world::game_event::emit(
            &mut world,
            crate::world::game_event::GameEvent::Step,
            [player.position.x as f64, player.position.y as f64, player.position.z as f64],
            crate::world::game_event::GameEventContext::new(false, None),
        );
        mob.tick(&mut world, Some(&player));
        {
            let w = mob.warden_state().unwrap();
            assert_eq!(w.anger, WARDEN_DEFAULT_ANGER);
            assert_eq!(w.vibration_cooldown, WARDEN_VIBRATION_COOLDOWN);
            assert_eq!(w.tendril_animation, 10);
            assert!(w.pending_sounds.iter().any(|s| s.name == "entity.warden.tendril_clicks"));
            assert!(w.pending_sounds.iter().any(|s| s.name == "entity.warden.listening"));
        }
        // La même vibration n'est pas retraitée (curseur de séquence).
        mob.take_warden_sounds();
        mob.tick(&mut world, Some(&player));
        assert_eq!(mob.warden_state().unwrap().anger, WARDEN_DEFAULT_ANGER);
        // Hors du rayon 16 : aucune réaction.
        let mut far_world = flat_world();
        let mut far_mob = spawn_warden(16.5, 300.0, 16.5);
        crate::world::game_event::emit(
            &mut far_world,
            crate::world::game_event::GameEvent::Step,
            [0.5, 300.0, 0.5],
            crate::world::game_event::GameEventContext::new(false, None),
        );
        far_mob.tick(&mut far_world, Some(&player));
        assert_eq!(far_mob.warden_state().unwrap().anger, 0);
        assert_eq!(far_mob.warden_state().unwrap().vibration_cooldown, 0);
    }

    /// Même état initial + mêmes entrées ⇒ même colère/pose/timers
    /// (déterminisme de la machine à états).
    #[test]
    fn warden_deterministe() {
        let mut wa = flat_world();
        let mut wb = flat_world();
        let mut a = spawn_warden(16.5, 300.0, 16.5);
        let mut b = spawn_warden(16.5, 300.0, 16.5);
        let player = player_at(24.5, 300.0, 16.5);
        for m in [&mut a, &mut b] {
            let w = m.warden_state_mut().unwrap();
            w.anger = 120;
            w.attack_target = false;
            w.sonic_cooldown = 0;
        }
        for _ in 0..120 {
            a.tick_ctx(&mut wa, Some(&player), false, 2);
            b.tick_ctx(&mut wb, Some(&player), false, 2);
        }
        let (wa, wb) = (a.warden_state().unwrap(), b.warden_state().unwrap());
        assert_eq!(wa.anger, wb.anger);
        assert_eq!(wa.pose, wb.pose);
        assert_eq!(wa.pose_ticks, wb.pose_ticks);
        assert_eq!(wa.attack_target, wb.attack_target);
        assert_eq!(wa.sonic_cooldown, wb.sonic_cooldown);
        assert_eq!(wa.dig_cooldown, wb.dig_cooldown);
        assert_eq!(a.position, b.position);
    }

    /// `Warden.doPush` : un contact (joueur dans l'AABB) pose `TOUCH_COOLDOWN`
    /// 20, augmente la colère de 35 (`DEFAULT_ANGER`), crée une disturbance et
    /// arme `SNIFF_COOLDOWN` 100 une seule fois par cooldown.
    #[test]
    fn warden_toucher_augmente_colere_et_cree_une_disturbance() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let player = player_at(16.5, 300.0, 16.5);
        mob.tick(&mut world, Some(&player));
        {
            let w = mob.warden_state().unwrap();
            assert_eq!(w.anger, WARDEN_DEFAULT_ANGER);
            assert_eq!(w.touch_cooldown, 20);
            assert_eq!(w.sniff_cooldown, 100);
            assert_eq!(w.disturbance, Some([16, 300, 16]));
        }
        mob.tick(&mut world, Some(&player));
        let w = mob.warden_state().unwrap();
        assert_eq!(w.touch_cooldown, 19, "un seul contact par cooldown");
        assert_eq!(w.anger, WARDEN_DEFAULT_ANGER, "pas de double colère");
    }

    /// `Warden.hurt` : `+80` de colère ; `setAttackTarget` (cooldown sonic
    /// 200, `ROAR_TARGET` effacé) seulement si aucune `ATTACK_TARGET` n'existe.
    #[test]
    fn warden_blessure_et_cooldown_sonic_boom() {
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        {
            let w = mob.warden_state_mut().unwrap();
            w.attack_target = true;
            w.sonic_cooldown = 10;
        }
        assert!(mob.hurt_from_player(5.0));
        {
            let w = mob.warden_state().unwrap();
            assert_eq!(w.anger, WARDEN_ANGER_ANGRY + WARDEN_ON_HURT_ANGER_BOOST);
            assert_eq!(w.sonic_cooldown, 10, "cible déjà présente : pas de reset");
        }
        {
            let w = mob.warden_state_mut().unwrap();
            w.attack_target = false;
            w.sonic_cooldown = 5;
        }
        assert!(mob.hurt_from_player(5.0));
        let w = mob.warden_state().unwrap();
        assert_eq!(w.anger, WARDEN_MAX_ANGER);
        assert!(w.attack_target);
        assert_eq!(w.sonic_cooldown, 200);
    }

    /// `TryToSniff` : `NEAREST_ATTACKABLE` (WardenEntitySensor, rayon 24) ;
    /// `SNIFF_COOLDOWN` 100..200 posé au départ, son `sniff`, puis `SSniffing`
    /// dure 84 ticks.
    #[test]
    fn warden_renifle_dans_rayon_24() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        mob.warden_state_mut().unwrap().dig_cooldown = WARDEN_DIGGING_COOLDOWN;
        let player = player_at(16.5, 300.0, 36.5); // 20 blocs : <= 24
        mob.tick(&mut world, Some(&player));
        let w = mob.warden_state().unwrap();
        assert_eq!(w.pose, WardenPose::Sniffing);
        assert!(
            (100..=200).contains(&w.sniff_cooldown),
            "cooldown {}",
            w.sniff_cooldown
        );
        assert!(w.pending_sounds.iter().any(|s| s.name == "entity.warden.sniff"));

        let mut far_mob = spawn_warden(16.5, 300.0, 16.5);
        far_mob.warden_state_mut().unwrap().dig_cooldown = WARDEN_DIGGING_COOLDOWN;
        let far = player_at(16.5, 300.0, 41.5); // 25 blocs : hors senseur 24
        far_mob.tick(&mut world, Some(&far));
        assert_eq!(far_mob.warden_state().unwrap().pose, WardenPose::Standing);
        assert_eq!(far_mob.warden_state().unwrap().sniff_cooldown, 0);
    }

    /// `WardenAi.FIGHT` : `MeleeAttack(18)` — 30 dégâts, recul 1.5, animation
    /// 18 ; portée `Mob.isWithinMeleeAttackRange`.
    #[test]
    fn warden_melee_30_degats_et_recul() {
        let mut world = flat_world();
        let mut mob = spawn_warden(16.5, 300.0, 16.5);
        let player = player_at(18.0, 300.0, 16.5);
        {
            let w = mob.warden_state_mut().unwrap();
            w.anger = WARDEN_ANGER_ANGRY + 40;
            w.attack_target = true;
            w.sonic_cooldown = 100;
            w.dig_cooldown = WARDEN_DIGGING_COOLDOWN;
        }
        let dmg = mob
            .tick(&mut world, Some(&player))
            .expect("coup de mêlée du Warden");
        assert_eq!(dmg, WARDEN_ATTACK_DAMAGE);
        let kb = mob.take_pending_knockback().expect("recul 1.5");
        assert!(kb.x > 1.0, "recul vers +X (joueur à l'est) : {kb:?}");
        let w = mob.warden_state().unwrap();
        assert_eq!(w.attack_animation, WARDEN_MELEE_ATTACK_COOLDOWN);
        assert_eq!(w.sonic_cooldown, WARDEN_SONIC_BOOM_COOLDOWN);
    }

    // ── Zoglin, Hoglin, PiglinBrute (Brains de combat 1.20.1) ──────────────

    /// `Zoglin` : cible le joueur, frappe 3..8 (6/2 + rand(6)), cooldown 40,
    /// recul `HoglinBase.throwTarget` (0.2..0.7 horizontal, 0..0.5 vertical),
    /// sons `angry` (transition) puis `attack`, animation 10.
    #[test]
    fn zoglin_cible_et_frappe_le_joueur() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zoglin, 8.5, 300.0, 8.5);
        let player = player_at(10.0, 300.0, 8.5);
        let mut hits = Vec::new();
        let mut sounds = Vec::new();
        let mut first_kb = None;
        let mut anim_after_hit = None;
        for tick in 0..130 {
            if let Some(dmg) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                if hits.is_empty() {
                    first_kb = mob.take_pending_knockback();
                    anim_after_hit = Some(mob.zoglin.as_ref().unwrap().attack_animation);
                }
                hits.push((tick, dmg));
            }
            sounds.extend(mob.take_pending_sounds());
        }
        assert!(hits.len() >= 4, "attaques attendues : {hits:?}");
        for (_, dmg) in &hits {
            assert!(*dmg >= 3.0 && *dmg <= 8.0, "dégâts 3..8 : {dmg}");
        }
        for w in hits.windows(2) {
            assert!(w[1].0 - w[0].0 >= ZOGLIN_ATTACK_INTERVAL);
        }
        assert!(sounds.contains(&"entity.zoglin.angry"));
        assert!(sounds.contains(&"entity.zoglin.attack"));
        assert_eq!(anim_after_hit, Some(HOGLIN_ATTACK_ANIMATION_TICKS));
        let kb = first_kb.expect("recul de HoglinBase.throwTarget");
        assert!((0.2..=0.7 + 1e-4).contains(&(kb.x.hypot(kb.z))), "{kb:?}");
        assert!((0.0..=0.5 + 1e-4).contains(&kb.y), "{kb:?}");
        assert!(kb.x > 0.0, "poussée vers +X (joueur à l'est) : {kb:?}");
        let st = mob.zoglin.as_ref().unwrap();
        assert!(st.target_player);
        assert!(st.aggressive);
        let last_hit_tick = hits.last().unwrap().0;
        let ticks_since_hit = 129 - last_hit_tick;
        assert_eq!(
            mob.ai.attack_cooldown,
            ZOGLIN_ATTACK_INTERVAL - ticks_since_hit
        );
    }

    /// `Zoglin` bébé : `BABY_ATTACK_DAMAGE` 0.5, `BABY_ATTACK_INTERVAL` 15,
    /// aucun recul (`hurtAndThrowTarget` ne lance que les adultes).
    #[test]
    fn zoglin_bebe_degats_et_cooldown_reduits() {
        let mut world = flat_world();
        let mut rng = 7u32;
        let mut mob = Mob::new_baby(MobKind::Zoglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let player = player_at(10.0, 300.0, 8.5);
        let mut hits = Vec::new();
        for tick in 0..40 {
            if let Some(dmg) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                assert!(mob.take_pending_knockback().is_none(), "bébé sans recul");
                hits.push((tick, dmg));
            }
        }
        assert!(hits.len() >= 3, "{hits:?}");
        assert!(hits.iter().all(|(_, d)| (*d - 0.5).abs() < 1e-6));
        for w in hits.windows(2) {
            assert!(w[1].0 - w[0].0 >= ZOGLIN_BABY_ATTACK_INTERVAL);
        }
    }

    /// `Zoglin.isTargetable` : ignore Zoglin, Creeper et Ghast ; exige la
    /// ligne de vue et 16 blocs (`NearestVisibleLivingEntities`).
    #[test]
    fn zoglin_cible_les_vivants_hors_creeper_et_ligne_de_vue() {
        let mut world = flat_world();
        let mut rng = 3u32;
        let mut mobs = vec![
            Mob::new(MobKind::Zoglin, Vector3::new(8.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Creeper, Vector3::new(9.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Zoglin, Vector3::new(10.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Cow, Vector3::new(12.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Skeleton, Vector3::new(14.5, 300.0, 12.5), &mut rng),
        ];
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        let target = mobs[0]
            .zoglin
            .as_ref()
            .unwrap()
            .nearest_target
            .expect("vache ciblable");
        assert_eq!(target.index, 3);
        assert_eq!(target.kind, MobKind::Cow);

        // Mur plein entre le Zoglin et la vache : plus de ligne de vue.
        for y in 300..=302 {
            for z in 7..=9 {
                world.set_block_world(11, y, z, BLOCK_STONE);
            }
        }
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        let target = mobs[0]
            .zoglin
            .as_ref()
            .unwrap()
            .nearest_target
            .expect("le squelette reste visible");
        assert_eq!(target.index, 4, "la vache est masquée par le mur");
    }

    /// `Zoglin.hurt` : blessé par le joueur → `ATTACK_TARGET` joueur pendant
    /// 200 ticks (`setAttackTarget`), même hors de portée de ciblage normal.
    #[test]
    fn zoglin_riposte_et_expiration_200_ticks() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Zoglin, 8.5, 300.0, 8.5);
        let player = player_at(10.0, 300.0, 8.5);
        assert!(mob.hurt_from_player(1.0));
        {
            let st = mob.zoglin.as_ref().unwrap();
            assert!(st.target_player);
            assert_eq!(st.target_player_ticks, ZOGLIN_ATTACK_TARGET_EXPIRY);
        }
        // Le joueur s'éloigne (hors portée de StartAttacking) : la cible
        // blessure persiste puis expire après 200 ticks.
        let far = player_at(100.5, 300.0, 8.5);
        for _ in 0..ZOGLIN_ATTACK_TARGET_EXPIRY {
            mob.tick_ctx(&mut world, Some(&far), false, 2);
        }
        let st = mob.zoglin.as_ref().unwrap();
        assert!(!st.target_player, "ATTACK_TARGET expire à 200 ticks");
    }

    /// `HoglinAi` : cible le joueur visible ≤ 16, frappe 3..8, cooldown 40,
    /// recul `throwTarget`, sons `angry`/`attack`, sans conversion au Nether.
    #[test]
    fn hoglin_cible_et_frappe_le_joueur_au_nether() {
        let mut world = nether_world();
        let mut mob = spawn_mob(MobKind::Hoglin, 8.5, 300.0, 8.5);
        let player = player_at(10.0, 300.0, 8.5);
        let mut hits = Vec::new();
        let mut sounds = Vec::new();
        let mut first_kb = None;
        for tick in 0..130 {
            if let Some(dmg) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                if hits.is_empty() {
                    first_kb = mob.take_pending_knockback();
                }
                hits.push((tick, dmg));
            }
            sounds.extend(mob.take_pending_sounds());
        }
        assert!(hits.len() >= 4, "{hits:?}");
        for (_, dmg) in &hits {
            assert!(*dmg >= 3.0 && *dmg <= 8.0);
        }
        for w in hits.windows(2) {
            assert!(w[1].0 - w[0].0 >= HOGLIN_ATTACK_INTERVAL);
        }
        assert!(sounds.contains(&"entity.hoglin.angry"));
        assert!(sounds.contains(&"entity.hoglin.attack"));
        let kb = first_kb.expect("recul");
        assert!((0.2..=0.7 + 1e-4).contains(&kb.x.hypot(kb.z)));
        assert!(kb.x > 0.0);
    }

    /// `Hoglin` bébé : dégâts 0.5, cooldown 15, sans recul.
    #[test]
    fn hoglin_bebe_degats_et_cooldown_reduits() {
        let mut world = nether_world();
        let mut rng = 9u32;
        let mut mob = Mob::new_baby(MobKind::Hoglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let player = player_at(10.0, 300.0, 8.5);
        let mut hits = Vec::new();
        for tick in 0..40 {
            if let Some(dmg) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                assert!(mob.take_pending_knockback().is_none());
                hits.push((tick, dmg));
            }
        }
        assert!(hits.len() >= 3, "{hits:?}");
        assert!(hits.iter().all(|(_, d)| (*d - 0.5).abs() < 1e-6));
        for w in hits.windows(2) {
            assert!(w[1].0 - w[0].0 >= HOGLIN_BABY_ATTACK_INTERVAL);
        }
    }

    /// `#minecraft:hoglin_repellents` + `HoglinSpecificSensor` : bloc à ≤ (8, 4,
    /// 8) → `NEAREST_REPELLENT` ; `BecomePassiveIfMemoryPresent` pacifie 200
    /// ticks et `SetWalkTargetAwayFrom` éloigne le hoglin. Les blocs hors tag
    /// (fongus cramoisi, etc.) sont ignorés.
    #[test]
    fn hoglin_repulsif_pacifie_et_eloigne() {
        assert!(crate::minecraft_data::init(), "données requises");
        for name in [
            "warped_fungus",
            "potted_warped_fungus",
            "nether_portal",
            "respawn_anchor",
        ] {
            assert!(is_hoglin_repellent_block(name), "{name}");
        }
        assert!(!is_hoglin_repellent_block("crimson_fungus"));
        assert!(!is_hoglin_repellent_block("warped_nylium"));
        let fungus = crate::minecraft_data::id_by_name("warped_fungus").unwrap();
        let mut world = nether_world();
        world.set_block_world(5, 300, 8, fungus);
        let mut mob = spawn_mob(MobKind::Hoglin, 8.5, 300.0, 8.5);
        let player = player_at(12.5, 300.0, 8.5);
        let d0 = (mob.position - Vector3::new(5.5, 300.0, 8.5)).magnitude();
        let mut mobs = vec![mob];
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        assert!(mobs[0].hoglin.as_ref().unwrap().repellent.is_some());
        for _ in 0..30 {
            crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
            mobs[0].tick(&mut world, Some(&player));
        }
        let st = mobs[0].hoglin.as_ref().unwrap();
        assert!(st.pacified_ticks > 0, "PACIFIED 200 ticks");
        assert!(!st.target_player, "pacifié : pas de ciblage du joueur");
        let d1 = (mobs[0].position - Vector3::new(5.5, 300.0, 8.5)).magnitude();
        assert!(d1 > d0 + 0.05, "le hoglin s'éloigne du répulsif : {d0} → {d1}");
        mob = mobs.pop().unwrap();
        let _ = mob;
    }

    /// `Hoglin.customServerAiStep` : conversion en Zoglin après 300 ticks
    /// hors Nether (`piglinSafe`), son `converted_to_zombified` + nausée 200 ;
    /// aucune conversion au Nether ni si `IsImmuneToZombification`.
    #[test]
    fn hoglin_conversion_en_zoglin_hors_nether() {
        let mut world = flat_world();
        let mut hoglin = spawn_mob(MobKind::Hoglin, 8.5, 300.0, 8.5);
        hoglin.ai.wander_pause = 100_000;
        for _ in 0..HOGLIN_CONVERSION_TIME {
            hoglin.tick(&mut world, None);
        }
        assert_eq!(hoglin.kind, MobKind::Hoglin);
        hoglin.tick(&mut world, None);
        assert_eq!(hoglin.kind, MobKind::Zoglin);
        assert!(hoglin.zoglin.is_some());
        assert!(hoglin.hoglin.is_none());
        assert!(hoglin.has_effect("minecraft:nausea"));
        assert!(hoglin
            .pending_sounds
            .iter()
            .any(|s| *s == "entity.hoglin.converted_to_zombified"));

        // Immunisé : reste Hoglin.
        let mut immune = spawn_mob(MobKind::Hoglin, 8.5, 300.0, 8.5);
        immune.hoglin.as_mut().unwrap().immune_to_zombification = true;
        immune.ai.wander_pause = 100_000;
        for _ in 0..HOGLIN_CONVERSION_TIME + 5 {
            immune.tick(&mut world, None);
        }
        assert_eq!(immune.kind, MobKind::Hoglin);

        // Nether (`piglinSafe`) : reste Hoglin.
        let mut nether = nether_world();
        let mut in_nether = spawn_mob(MobKind::Hoglin, 8.5, 300.0, 8.5);
        in_nether.ai.wander_pause = 100_000;
        for _ in 0..HOGLIN_CONVERSION_TIME + 5 {
            in_nether.tick(&mut nether, None);
        }
        assert_eq!(in_nether.kind, MobKind::Hoglin);
    }

    /// `HoglinAi.onHitTarget` : un adulte qui frappe un piglin alors que les
    /// piglins sont majoritaires (`piglinsOutnumberHoglins`) passe en AVOID
    /// (retraite 100..400 ticks), frappe quand même, et diffuse la retraite.
    #[test]
    fn hoglin_retraite_si_les_piglins_sont_majoritaires() {
        let mut world = nether_world();
        let mut rng = 0x77u32;
        let mut hoglin = Mob::new(MobKind::Hoglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let piglin_a = Mob::new(MobKind::Piglin, Vector3::new(10.0, 300.0, 8.5), &mut rng);
        let piglin_b = Mob::new(MobKind::Piglin, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        let p = &piglin_a;
        let target = BrainTarget {
            index: 1,
            kind: MobKind::Piglin,
            position: p.position,
            width: p.width(),
            eye_height: p.eye_position().y - p.position.y,
            velocity: p.velocity,
            on_ground: p.on_ground,
            baby: p.baby,
        };
        hoglin.hoglin.as_mut().unwrap().target_mob = Some(target);
        let mut mobs = vec![hoglin, piglin_a, piglin_b];
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        assert_eq!(mobs[0].hoglin.as_ref().unwrap().visible_adult_piglin_count, 2);
        assert_eq!(mobs[0].hoglin.as_ref().unwrap().visible_adult_hoglin_count, 0);
        // Tick direct (sans joueur) : l'attaque est un coup inter-mobs.
        let _ = mobs[0].tick(&mut world, None);
        let pending = mobs[0]
            .take_pending_mob_attack()
            .expect("le hoglin frappe le piglin");
        assert_eq!(pending.target, 1);
        assert!((3.0..=8.0).contains(&pending.damage));
        let st = mobs[0].hoglin.as_ref().unwrap();
        assert_eq!(st.avoid_mob.map(|t| t.index), Some(1));
        assert!((HOGLIN_RETREAT_MIN..=HOGLIN_RETREAT_MIN + HOGLIN_RETREAT_SAMPLE as i32 - 1)
            .contains(&st.avoid_ticks));
        assert!(st.target_mob.is_none());
        assert!(st.avoid_mob.is_some());
        assert!(mobs[0].ai.brain_broadcasts.iter().any(|b| matches!(
            b,
            BrainBroadcast::HoglinRetreatMob { index: 1, .. }
        )));
    }

    /// `HoglinAi.wasHurtBy` bébé : retraite immédiate (AVOID_TARGET joueur,
    /// 100..400 ticks) et fuite ; `Piglin` attaquant un adulte ne déclenche
    /// pas de riposte pendant AVOID.
    #[test]
    fn hoglin_bebe_retraite_sur_blessure() {
        let mut world = nether_world();
        let mut rng = 11u32;
        let mut baby = Mob::new_baby(MobKind::Hoglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let player = player_at(10.0, 300.0, 8.5);
        assert!(baby.hurt_from_player(1.0));
        assert!(baby.hoglin.as_ref().unwrap().pending_retreat_player);
        let d0 = baby.distance_to_player(&player);
        for _ in 0..15 {
            baby.tick(&mut world, Some(&player));
        }
        let st = baby.hoglin.as_ref().unwrap();
        assert!(st.avoid_player);
        assert!(!st.target_player);
        assert!(
            (HOGLIN_RETREAT_MIN..=HOGLIN_RETREAT_MIN + HOGLIN_RETREAT_SAMPLE as i32 - 1)
                .contains(&st.avoid_ticks)
        );
        let d1 = baby.distance_to_player(&player);
        assert!(d1 > d0 + 0.1, "le bébé fuit : {d0} → {d1}");
    }

    /// `PiglinBrute` : équipement hache en or, cible le joueur visible à
    /// moins de 12 blocs, frappe 13 dégâts (7 + 6 hache), cooldown 20, pas de
    /// recul (`ATTACK_KNOCKBACK` 0), son `angry` à la transition FIGHT.
    #[test]
    fn piglin_brute_cible_et_frappe_le_joueur() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = nether_world();
        let mut mob = spawn_mob(MobKind::PiglinBrute, 8.5, 300.0, 8.5);
        let weapon = crate::minecraft_data::item_name_by_id(
            mob.equipment.main_hand.stack.id as u32,
        )
        .unwrap_or("");
        assert_eq!(weapon, "golden_axe");
        let player = player_at(9.6, 300.0, 8.5);
        let mut hits = Vec::new();
        let mut sounds = Vec::new();
        for tick in 0..70 {
            if let Some(dmg) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                assert!(mob.take_pending_knockback().is_none(), "pas de recul");
                hits.push((tick, dmg));
            }
            sounds.extend(mob.take_pending_sounds());
        }
        assert!(hits.len() >= 4, "{hits:?}");
        assert!(hits.iter().all(|(_, d)| (*d - PIGLIN_BRUTE_ATTACK_DAMAGE).abs() < 1e-6));
        for w in hits.windows(2) {
            assert!(w[1].0 - w[0].0 >= PIGLIN_BRUTE_MELEE_ATTACK_COOLDOWN);
        }
        assert!(sounds.contains(&"entity.piglin_brute.angry"));
        assert!(mob.piglin_brute.as_ref().unwrap().target_player);

        // Hors des 12 blocs (et sans nemesis) : pas de ciblage.
        let mut far = spawn_mob(MobKind::PiglinBrute, 8.5, 300.0, 8.5);
        let far_player = player_at(22.5, 300.0, 8.5); // 14 blocs
        for _ in 0..5 {
            assert!(far.tick_ctx(&mut world, Some(&far_player), false, 2).is_none());
        }
        assert!(!far.piglin_brute.as_ref().unwrap().target_player);
    }

    /// `PiglinBruteAi.wasHurtBy` : `ANGRY_AT` 600 ticks sur le joueur (portée
    /// 16 sans ligne de vue), diffusion `PiglinAngerPlayer` ; un mob
    /// `AbstractPiglin` est ignoré, un autre mob pose `ANGRY_AT` 600 ticks et
    /// diffuse aux brutes proches.
    #[test]
    fn piglin_brute_colere_riposte_et_diffusion() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::PiglinBrute, 8.5, 300.0, 8.5);
        let player = player_at(12.5, 300.0, 8.5);
        assert!(mob.hurt_from_player(1.0));
        assert!(mob.piglin_brute.as_ref().unwrap().pending_anger_player);
        mob.tick(&mut world, Some(&player));
        let st = mob.piglin_brute.as_ref().unwrap();
        assert_eq!(st.angry_player_ticks, PIGLIN_BRUTE_ANGER_DURATION);
        assert!(mob.ai.brain_broadcasts.iter().any(|b| matches!(
            b,
            BrainBroadcast::PiglinAngerPlayer { .. }
        )));

        let mut rng = 5u32;
        let mut mobs = vec![
            Mob::new(MobKind::PiglinBrute, Vector3::new(8.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Piglin, Vector3::new(10.0, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 11.0), &mut rng),
            Mob::new(MobKind::PiglinBrute, Vector3::new(10.0, 300.0, 9.5), &mut rng),
        ];
        assert!(
            mobs[0].hurt_from_mob_index(1.0, MobKind::Piglin, 1),
            "piglin attaquant"
        );
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        assert!(
            mobs[0].piglin_brute.as_ref().unwrap().angry_mob.is_none(),
            "AbstractPiglin ignoré"
        );
        assert!(
            mobs[0].hurt_from_mob_index(1.0, MobKind::Zombie, 2),
            "zombie attaquant"
        );
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        {
            let st = mobs[0].piglin_brute.as_ref().unwrap();
            assert_eq!(st.angry_mob.map(|t| t.index), Some(2));
            assert_eq!(st.angry_mob_ticks, PIGLIN_BRUTE_ANGER_DURATION);
        }
        assert!(mobs[0].ai.brain_broadcasts.iter().any(|b| matches!(
            b,
            BrainBroadcast::PiglinAngerMob { index: 2, .. }
        )));
        // Diffusion appliquée au tick suivant à la brute voisine.
        crate::entity::ai::assign_brain_contexts(&mut mobs, &world);
        let neighbor = mobs[3].piglin_brute.as_ref().unwrap();
        assert_eq!(neighbor.angry_mob.map(|t| t.index), Some(2));
        assert_eq!(neighbor.angry_mob_ticks, PIGLIN_BRUTE_ANGER_DURATION);
    }

    /// `AbstractPiglin.customServerAiStep` : conversion ZombifiedPiglin après
    /// 300 ticks hors Nether (`piglin_brute.converted_to_zombified`, nausée) ;
    /// pas de conversion au Nether.
    #[test]
    fn piglin_brute_conversion_hors_nether() {
        let mut world = flat_world();
        let mut brute = spawn_mob(MobKind::PiglinBrute, 8.5, 300.0, 8.5);
        brute.ai.wander_pause = 100_000;
        for _ in 0..PIGLIN_CONVERSION_TIME {
            brute.tick(&mut world, None);
        }
        assert_eq!(brute.kind, MobKind::PiglinBrute);
        brute.tick(&mut world, None);
        assert_eq!(brute.kind, MobKind::ZombifiedPiglin);
        assert!(brute.piglin_brute.is_none());
        assert!(brute.ai.can_break_doors);
        assert!(brute.has_effect("minecraft:nausea"));
        assert!(brute
            .pending_sounds
            .iter()
            .any(|s| *s == "entity.piglin_brute.converted_to_zombified"));
        assert!(brute.health <= MobKind::ZombifiedPiglin.max_health());

        let mut nether = nether_world();
        let mut in_nether = spawn_mob(MobKind::PiglinBrute, 8.5, 300.0, 8.5);
        in_nether.ai.wander_pause = 100_000;
        for _ in 0..PIGLIN_CONVERSION_TIME + 5 {
            in_nether.tick(&mut nether, None);
        }
        assert_eq!(in_nether.kind, MobKind::PiglinBrute);
    }

    /// NBT : `Zoglin.IsBaby`, `Hoglin.TimeInOverworld`/`IsImmuneToZombification`/
    /// `CannotBeHunted`, `AbstractPiglin.TimeInOverworld` pour `PiglinBrute`.
    /// `Zoglin` et `ZombifiedPiglin` sont immunisés au feu, pas Hoglin/Brute.
    #[test]
    fn nbt_et_immunites_des_brains_de_combat() {
        let mut rng = 21u32;
        let mut zoglin = Mob::new_baby(MobKind::Zoglin, Vector3::new(0.5, 300.0, 0.5), &mut rng);
        let mut nbt = Tag::Compound(Vec::new());
        zoglin.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("IsBaby").and_then(|t| t.as_i8()), Some(1));
        let mut loaded = spawn_mob(MobKind::Zoglin, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        assert!(loaded.baby);

        let mut hoglin = spawn_mob(MobKind::Hoglin, 0.5, 300.0, 0.5);
        {
            let h = hoglin.hoglin.as_mut().unwrap();
            h.immune_to_zombification = true;
            h.cannot_be_hunted = true;
            h.converting_time = 123;
        }
        let mut nbt = Tag::Compound(Vec::new());
        hoglin.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("TimeInOverworld").and_then(|t| t.as_i32()), Some(123));
        assert_eq!(nbt.get("IsImmuneToZombification").and_then(|t| t.as_i8()), Some(1));
        assert_eq!(nbt.get("CannotBeHunted").and_then(|t| t.as_i8()), Some(1));
        let mut loaded = spawn_mob(MobKind::Hoglin, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        let h = loaded.hoglin.as_ref().unwrap();
        assert!(h.immune_to_zombification && h.cannot_be_hunted);
        assert_eq!(h.converting_time, 123);

        let mut brute = spawn_mob(MobKind::PiglinBrute, 0.5, 300.0, 0.5);
        brute.ai.piglin_time_in_overworld = 42;
        brute.ai.piglin_immune_to_zombification = true;
        let mut nbt = Tag::Compound(Vec::new());
        brute.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("TimeInOverworld").and_then(|t| t.as_i32()), Some(42));
        assert_eq!(nbt.get("IsImmuneToZombification").and_then(|t| t.as_i8()), Some(1));
        let mut loaded = spawn_mob(MobKind::PiglinBrute, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        assert_eq!(loaded.ai.piglin_time_in_overworld, 42);
        assert!(loaded.ai.piglin_immune_to_zombification);
        assert!(mob_fire_immune(MobKind::Zoglin));
        assert!(!mob_fire_immune(MobKind::Hoglin));
        assert!(!mob_fire_immune(MobKind::PiglinBrute));
    }

    /// `SquidFleeGoal` (Squid.java:51-54) : le calmar fuit le joueur **dans
    /// l'eau** (cible aquatique, vitesse ×3).
    #[test]
    fn calmar_fuit_le_joueur_dans_l_eau() {
        let mut world = flat_world();
        for x in 4..28 {
            for z in 4..28 {
                for y in 299..=302 {
                    world.set_block_world(x, y, z, BLOCK_WATER);
                }
            }
        }
        let mut mob = spawn_mob(MobKind::Squid, 12.5, 300.0, 12.5);
        let player = player_at(13.5, 300.0, 12.5);
        let d0 = mob.distance_to_player(&player);
        for _ in 0..60 {
            mob.tick(&mut world, Some(&player));
        }
        let d1 = mob.distance_to_player(&player);
        assert!(d1 > d0 + 0.5, "le calmar doit fuir : {d0} → {d1}");
        assert!(mob.in_water(&world), "la fuite reste dans l'eau");
        assert!(
            mob.ai.goal_selector.available.iter().any(|wrapped| {
                wrapped.get_priority() == 1 && *wrapped.get_goal() == Goal::Avoid
            }),
            "SquidFleeGoal porté par Avoid priorité 1"
        );
    }

    // ── Enderman / Piglin (portage 1.20.1) ─────────────────────────────────

    /// `EnderMan.teleport` : la destination est bien à ±32 blocs et le son de
    /// téléportation est signalé (`take_enderman_teleported`).
    #[test]
    fn enderman_teleportation_aleatoire_et_son() {
        let mut world = teleport_world();
        let mut mob = spawn_mob(MobKind::Enderman, 32.5, 300.0, 32.5);
        let from = mob.position;
        // `EnderMan.hurt` sur projectile : 64 tentatives (l. 348-352).
        mob.ai.enderman_teleport_tries = ENDERMAN_PROJECTILE_TELEPORT_TRIES;
        mob.world_daytime = false; // isole la téléportation de dégâts
        mob.tick(&mut world, None);
        assert_ne!(mob.position, from, "l'enderman doit se téléporter");
        assert!(
            (mob.position.x - from.x).abs() <= 32.0
                && (mob.position.z - from.z).abs() <= 32.0
                && (mob.position.y - from.y).abs() <= 32.0,
            "destination hors bornes ±32 : {:?} → {:?}",
            from,
            mob.position
        );
        assert!(mob.take_enderman_teleported(), "son/particules signalés");
        assert!(!mob.take_enderman_teleported(), "événement consommé");
    }

    /// `EnderMan.hurt` : le joueur ne déclenche pas de fuite, un projectile
    /// oui (`random.nextInt(10) != 0` pour les autres sources).
    #[test]
    fn enderman_fuit_les_projectiles_mais_pas_le_joueur() {
        let mut mob = spawn_mob(MobKind::Enderman, 0.5, 300.0, 0.5);
        mob.hurt_from_player(2.0);
        assert_eq!(mob.ai.enderman_teleport_tries, 0, "coup du joueur");
        mob.hurt_from_projectile(2.0);
        assert_eq!(
            mob.ai.enderman_teleport_tries, ENDERMAN_PROJECTILE_TELEPORT_TRIES,
            "64 tentatives sur projectile"
        );
        mob.ai.enderman_teleport_tries = 0;
        // L'eau blesse 1 PV/tick et fuit 9 fois sur 10 ; on force le tirage
        // jusqu'à observer au moins une fuite (déterministe sur le RNG).
        let mut fled = false;
        for _ in 0..20 {
            mob.ai.enderman_teleport_tries = 0;
            mob.health = 40.0;
            mob.hurt_kind(1.0, DamageKind::Water);
            if mob.ai.enderman_teleport_tries > 0 {
                fled = true;
                break;
            }
        }
        assert!(fled, "les dégâts d'eau doivent provoquer une fuite");
    }

    /// `EnderMan.isCreepy`/`setTarget` : ciblage au regard = creepy, vitesse
    /// +0.15 (`SPEED_MODIFIER_ATTACKING`), colère persistante 20-39 s.
    #[test]
    fn enderman_colere_creepy_et_vitesse() {
        let mut mob = spawn_mob(MobKind::Enderman, 0.5, 300.0, 0.5);
        assert!(!mob.is_creepy());
        assert_eq!(mob.movement_speed(), 0.3);
        mob.ai.stare_ticks = ENDERMAN_AGGRO_TICKS;
        assert!(mob.is_creepy(), "5 ticks de regard = creepy");
        assert!((mob.movement_speed() - 0.45).abs() < 1e-6, "+0.15");
        // Attaque du joueur (`Player`) → colère persistante ; des dégâts
        // d'environnement (eau/générique) ne doivent pas colérer un Enderman.
        mob.hurt(1.0);
        assert_eq!(mob.ai.anger_ticks, 0, "dégâts génériques : pas de colère");
        mob.hurt_kind(1.0, DamageKind::Water);
        assert_eq!(mob.ai.anger_ticks, 0, "eau : pas de colère");
        mob.hurt_from_player(1.0);
        let anger = mob.ai.anger_ticks;
        assert!(
            (ANGER_MIN_TICKS..=ANGER_MIN_TICKS + ANGER_SPAN_TICKS as i32).contains(&anger),
            "colère 400-780 ticks : {anger}"
        );
        assert_eq!(mob.persistent_anger_end_time(1000), 1000 + anger as i64);
    }

    /// `carriedBlock` (NBT `carriedBlockState`) : écriture/lecture du bloc
    /// `Name`, et `requiresCustomPersistence` vrai quand un bloc est porté.
    #[test]
    fn enderman_transport_de_bloc_et_nbt() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut mob = spawn_mob(MobKind::Enderman, 0.5, 300.0, 0.5);
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        mob.set_carried_block(Some(stone));
        assert_eq!(mob.carried_block(), Some(stone));
        assert!(mob.requires_custom_persistence());
        let mut nbt = Tag::Compound(Vec::new());
        mob.write_goal_nbt(&mut nbt);
        let name = nbt
            .get("carriedBlockState")
            .and_then(|t| t.get("Name"))
            .and_then(|t| t.as_str())
            .expect("Name écrit");
        assert_eq!(name, "minecraft:stone");

        let mut relu = spawn_mob(MobKind::Enderman, 0.5, 300.0, 0.5);
        relu.apply_goal_nbt(&nbt);
        assert_eq!(relu.carried_block(), Some(stone));
        relu.set_carried_block(None);
        assert_eq!(relu.carried_block(), None);
        assert!(!relu.requires_custom_persistence());
    }

    /// `BlockTags.ENDERMAN_HOLDABLE` : herbe/terre/pierre/sable acceptés,
    /// verre/eau refusés (approximation documentée du registre).
    #[test]
    fn enderman_blocs_portables() {
        assert!(crate::minecraft_data::init(), "données requises");
        for name in ["grass_block", "dirt", "stone", "sand", "gravel"] {
            let id = crate::minecraft_data::id_by_name(name).unwrap();
            assert!(is_enderman_holdable(id), "{name} doit être portable");
        }
        let water = crate::world::chunk::BLOCK_WATER;
        assert!(!is_enderman_holdable(water));
    }

    /// `PiglinAi` : troc 1 lingot d'or → 120 ticks d'admiration →
    /// `getBarterResponseItems` (`gameplay/piglin_bartering`), déterministe.
    #[test]
    fn piglin_troc_table_et_determinisme() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let gold = crate::minecraft_data::item_id_by_name(PIGLIN_BARTERING_ITEM).unwrap() as u16;
        let mut make = |seed: u32| {
            let mut mob = spawn_mob(MobKind::Piglin, 16.5, 300.0, 16.5);
            mob.rng = seed;
            let mut held = ItemStack::new_item(gold, 2);
            assert!(mob.piglin_interact(&mut held), "troc accepté");
            assert_eq!(held.count, 1, "un lingot consommé");
            assert_eq!(mob.ai.piglin_admiring_ticks, PIGLIN_ADMIRE_DURATION);
            for _ in 0..PIGLIN_ADMIRE_DURATION {
                mob.tick(&mut world, None);
            }
            mob
        };
        let mut a = make(0xDEAD_BEEF);
        let drops_a = a.take_pending_barter_drops();
        assert!(!drops_a.is_empty(), "la table doit produire un item");
        assert!(a.take_pending_barter_drops().is_empty(), "consommé");
        let mut b = make(0xDEAD_BEEF);
        let drops_b = b.take_pending_barter_drops();
        assert_eq!(drops_a, drops_b, "même graine → même troc");

        // La table est exacte : noms et bornes de comptage Vanilla.
        let allowed = [
            "book", "iron_boots", "potion", "splash_potion", "iron_nugget",
            "ender_pearl", "string", "quartz", "obsidian", "crying_obsidian",
            "fire_charge", "leather", "soul_sand", "nether_brick",
            "spectral_arrow", "gravel", "blackstone",
        ];
        for stack in &drops_a {
            // Une entrée de la table dont le nom est aussi un bloc est
            // représentée par une pile de bloc (`item == false`) ; résoudre le
            // nom dans le registre correspondant.
            let full = if stack.item {
                crate::minecraft_data::item_name_by_id(stack.id as u32).unwrap_or("?")
            } else {
                crate::minecraft_data::block_name(stack.id)
            };
            let name = full.strip_prefix("minecraft:").unwrap_or(full);
            assert!(allowed.contains(&name), "item hors table : {name}");
            assert!(stack.count >= 1);
        }
    }

    /// `PiglinAi.isWearingGold`/`isWearingSafeArmor` : une pièce d'or suffit ;
    /// le ciblage spontané est désactivé, la riposte reste possible.
    #[test]
    fn piglin_armure_or_et_colere() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut piglin = spawn_mob(MobKind::Piglin, 0.5, 300.0, 0.5);
        let helmet = crate::minecraft_data::item_id_by_name("golden_helmet").unwrap() as u16;
        piglin.equipment.head.stack = ItemStack::new_item(helmet, 1);
        assert!(piglin.is_wearing_gold());
        assert!(piglin.is_wearing_safe_armor());

        piglin.ai.piglin_player_wearing_gold = true;
        assert!(!piglin.piglin_can_target_player(), "or = pas de ciblage");
        piglin.piglin_anger_at_player();
        assert!(piglin.ai.piglin_angry);
        assert_eq!(piglin.ai.anger_ticks, PIGLIN_ANGER_DURATION);
        assert!(piglin.piglin_can_target_player(), "la colère passe outre l'or");

        // Bébé : jamais ciblable/attaquant.
        let mut baby = Mob::new_baby(MobKind::Piglin, Vector3::new(0.5, 300.0, 0.5), &mut 3u32);
        baby.ai.piglin_player_wearing_gold = false;
        assert!(!baby.piglin_can_target_player(), "les bébés n'attaquent pas");
    }

    /// `PiglinAi.wantsToDance`/`StartCelebratingIfTargetDead` : 10 % déterminé
    /// par `game_time`, danse 300 ticks.
    #[test]
    fn piglin_danse_de_victoire() {
        let mut danced = false;
        for game_time in 0..200 {
            let mut piglin = spawn_mob(MobKind::Piglin, 0.5, 300.0, 0.5);
            if piglin.piglin_start_celebration(game_time) {
                assert!(piglin.ai.piglin_dancing);
                assert_eq!(piglin.ai.piglin_celebration_ticks, PIGLIN_CELEBRATION_TIME);
                assert_eq!(piglin.piglin_activity_sound(), Some("entity.piglin.celebrate"));
                danced = true;
                break;
            }
        }
        assert!(danced, "au moins une danse sur 200 horloges");
        // Déterminisme.
        assert_eq!(
            Mob::piglin_wants_to_dance(12345),
            Mob::piglin_wants_to_dance(12345)
        );
    }

    /// `Creeper.thunderHit`/`isPowered`/`explodeCreeper` : la foudre charge le
    /// creeper, le rayon (et donc les dégâts) double (`isPowered ? 2 : 1`,
    /// Creeper.java:197-232), et `powered`/`ExplosionRadius` font
    /// l'aller-retour NBT (l. 96-116).
    #[test]
    fn creeper_charge_rayon_double_et_nbt() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let player = player_at(15.0, 300.0, 8.5); // 6,5 blocs du creeper

        let mut normal = spawn_mob(MobKind::Creeper, 8.5, 300.0, 8.5);
        assert!(!normal.is_powered());
        assert_eq!(normal.creeper_explosion_radius(), 3.0);
        normal.ai.swell = CREEPER_MAX_SWELL - 1;
        let dmg_normal = normal
            .run_swell(Some(&player), &EntityView::default())
            .expect("explosion");
        assert!(normal.is_dead());

        let mut powered = spawn_mob(MobKind::Creeper, 8.5, 300.0, 8.5);
        powered.thunder_hit();
        assert!(powered.is_powered(), "thunderHit charge le creeper");
        assert_eq!(powered.creeper_explosion_radius(), 6.0);
        powered.ai.swell = CREEPER_MAX_SWELL - 1;
        let dmg_powered = powered
            .run_swell(Some(&player), &EntityView::default())
            .expect("explosion");
        assert!(
            dmg_powered > dmg_normal,
            "rayon chargé 6 > 3 : {dmg_powered} vs {dmg_normal}"
        );
        assert_eq!(dmg_normal, 0.0, "hors du rayon 3 × 2 à 6,5 blocs");

        // NBT : `powered` et `ExplosionRadius` (Creeper.java:96-116).
        let mut nbt = Tag::Compound(Vec::new());
        powered.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("powered").and_then(|t| t.as_i8()), Some(1));
        assert_eq!(nbt.get("ExplosionRadius").and_then(|t| t.as_i8()), Some(3));
        let mut loaded = spawn_mob(MobKind::Creeper, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        assert!(loaded.is_powered());
        assert_eq!(loaded.creeper_explosion_radius(), 6.0);
        // Rendu : couche `CreeperPowerLayer` présente.
        assert!(loaded.render_visuals().animation.creeper_powered);
        let layers = crate::render::entity::entity_layers_ext(
            &loaded.render_data(),
            &loaded.render_visuals(),
        );
        assert!(
            layers.iter().any(|l| l.texture_path.ends_with("creeper_armor.png")),
            "couche armure chargée"
        );
        let _ = &mut world;
    }

    /// `Phantom` : CIRCLE → SWOOP après 5 ticks (`reducedTickDelay(10)`),
    /// dégâts `6 + taille` (`Phantom.java:84`, 263-274), NBT `AX/AY/AZ/Size`.
    #[test]
    fn phantom_phases_et_taille() {
        let mut world = flat_world();
        let mut phantom = spawn_mob(MobKind::Phantom, 8.5, 300.0, 8.5);
        let mut st = phantom.phantom.take().unwrap();
        st.scan_ticks = 0;
        st.has_target = false;
        phantom.phantom = Some(st);
        let player = player_at(8.5, 300.0, 20.5);
        // Scan acquiert la cible (≤ 64 blocs) et démarre la stratégie.
        phantom.tick_phantom(&world, Some(&player));
        assert_eq!(phantom.phantom_phase(), Some(PhantomPhase::Circle));
        // 5 ticks de `PhantomAttackStrategyGoal.tick` → SWOOP.
        for _ in 0..PHANTOM_FIRST_SWEEP_TICKS {
            phantom.tick_phantom(&world, Some(&player));
        }
        assert_eq!(phantom.phantom_phase(), Some(PhantomPhase::Swoop));
        assert_eq!(phantom.phantom_size(), 0);
        assert_eq!(phantom.phantom.as_ref().unwrap().attack_damage(), 6.0);
        phantom.set_phantom_size(64);
        assert_eq!(phantom.phantom_size(), 64);
        assert_eq!(phantom.phantom.as_ref().unwrap().attack_damage(), 70.0);
        // Dimensions : `(0.9 + 0.2 × 64) / 0.9` (Phantom.java:197-202).
        assert!((phantom.width() - (0.9 + 0.2 * 64.0)).abs() < 1e-4);
        assert!(
            (phantom.render_data().scale - (0.9 + 0.2 * 64.0) / 0.9).abs() < 1e-4,
            "le rendu suit getDimensions"
        );

        let mut nbt = Tag::Compound(Vec::new());
        phantom.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("Size").and_then(|t| t.as_i32()), Some(64));
        assert!(nbt.get("AX").is_some() && nbt.get("AY").is_some() && nbt.get("AZ").is_some());
        let mut loaded = spawn_mob(MobKind::Phantom, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        assert_eq!(loaded.phantom_size(), 64);
        let _ = &mut world;
    }

    /// `Bee` : nectar/NBT, entrée dans une ruche à ≤ 2 blocs
    /// (`BeeEnterHiveGoal`, Bee.java:680-708), déterminisme du tirage initial.
    #[test]
    fn abeille_nectar_ruche_et_determinisme() {
        assert!(crate::minecraft_data::init(), "données requises");
        crate::world::block_entity::beehive::clear_all();
        let mut world = flat_world();
        let hive = (10, 301, 10);
        let beehive_id = crate::minecraft_data::id_by_name("beehive").expect("beehive");
        world.set_block_world(hive.0, hive.1, hive.2, beehive_id);
        world
            .pois
            .add(crate::world::gen::feature::Pos::new(hive.0, hive.1, hive.2), crate::world::poi::PoiType::Beehive, 3)
            .unwrap();
        let mut bee = spawn_mob(MobKind::Bee, 10.5, 301.0, 10.5);
        bee.set_has_nectar(true);
        bee.world_daytime = false; // nuit : `wantsToEnterHive`
        assert!(bee.has_nectar());
        bee.tick_bee(&world, None, 2);
        assert_eq!(bee.take_entered_hive(), Some(hive), "ruche à ≤ 2 blocs");

        // Ruche détruite (`BeehiveBlock.angerNearbyBees`, BeehiveBlock.java:88-101) :
        // l'abeille qui la mémorisait devient en colère si le joueur est proche.
        world.set_block_world(hive.0, hive.1, hive.2, crate::world::chunk::BLOCK_AIR);
        bee.age_ticks = 20;
        let player = player_at(12.5, 301.0, 10.5);
        bee.tick_bee(&world, Some(&player), 2);
        assert!(bee.ai.anger_ticks > 0, "ruche cassée → colère");
        assert!(bee.hive_pos().is_none(), "ruche oubliée");
        // Une fois le nectar livré, `dropOffNectar` le retire.
        bee.set_has_nectar(false);
        assert!(!bee.has_nectar());

        // NBT `Bee.addAdditionalSaveData` (Bee.java:181-217).
        bee.set_hive_pos(Some(hive));
        let mut nbt = Tag::Compound(Vec::new());
        bee.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("HasNectar").and_then(|t| t.as_i8()), Some(0));
        assert_eq!(nbt.get("HivePos").and_then(|t| t.get("X")).and_then(|t| t.as_i32()), Some(10));
        let mut loaded = spawn_mob(MobKind::Bee, 0.5, 300.0, 0.5);
        loaded.apply_goal_nbt(&nbt);
        assert_eq!(loaded.hive_pos(), Some(hive));

        // Déterminisme : même graine → même cooldown de fleur.
        let mut a = 0xABCD_1234u32;
        let mut b = a;
        let bee_a = Mob::new(MobKind::Bee, Vector3::new(0.5, 300.0, 0.5), &mut a);
        let bee_b = Mob::new(MobKind::Bee, Vector3::new(0.5, 300.0, 0.5), &mut b);
        assert_eq!(
            bee_a.bee.as_ref().unwrap().cooldown_flower,
            bee_b.bee.as_ref().unwrap().cooldown_flower
        );
        crate::world::block_entity::beehive::clear_all();
    }

    // ── Illagers : Evoker / Vex / Witch / Ravager ──────────────────────────

    /// `EvokerAttackSpellGoal` : armement 20 ticks puis 16 crocs (cible à
    /// plus de 3 blocs), échelonnés de 0 à 15 (`Evoker.java:159-165`).
    #[test]
    fn evoker_fangs_warmup_et_ligne_de_16_crocs() {
        let mut world = flat_world();
        let mut evoker = spawn_mob(MobKind::Evoker, 8.5, 300.0, 8.5);
        {
            let st = evoker.evoker.as_mut().unwrap();
            st.next_summon = i32::MAX / 2;
            st.next_wololo = i32::MAX / 2;
        }
        let player = player_at(8.5, 300.0, 20.5); // 12 blocs, > 8 (avoid)
        let mut waited = 0;
        while evoker.pending_fangs.is_empty() && waited < 40 {
            evoker.tick_ctx(&mut world, Some(&player), false, 2);
            waited += 1;
        }
        let fangs = evoker.take_pending_fangs();
        assert_eq!(fangs.len(), 16, "ligne de 16 crocs au-delà de 3 blocs");
        assert_eq!(waited, 20, "armement de 20 ticks (SpellcasterIllager)");
        assert_eq!(fangs[0].warmup, 0);
        assert_eq!(fangs[15].warmup, 15);
        // Tous posés sur le sol de pierre (y = 300) et dans l'axe du joueur.
        for f in &fangs {
            assert!((f.position.y - 300.0).abs() < 1e-3, "y={}", f.position.y);
            assert!((f.position.x - 8.5).abs() < 1e-3, "axe +Z");
        }
        // Cooldown Vanilla : `nextAttackTickCount = tickCount + 100` au départ
        // (premier tick à age 1), soit 101 (Evoker.java:140-141).
        let st = evoker.evoker.unwrap();
        assert_eq!(st.current_spell, SPELL_FANGS);
        assert_eq!(st.next_fangs, 101);
    }

    /// `EvokerSummonSpellGoal.performSpellCasting` : 3 Vex à ±2 blocs, +1 en
    /// hauteur, vie `20 × (30 + rand(90))` (Evoker.java:242-252).
    #[test]
    fn evoker_invoque_trois_vex() {
        let mut world = flat_world();
        let mut evoker = spawn_mob(MobKind::Evoker, 8.5, 300.0, 8.5);
        let initial_rng = evoker.rng;
        {
            let st = evoker.evoker.as_mut().unwrap();
            st.next_fangs = i32::MAX / 2;
            st.next_wololo = i32::MAX / 2;
        }
        let player = player_at(8.5, 300.0, 18.0);
        let mut waited = 0;
        while evoker.pending_summons.is_empty() && waited < 130 {
            evoker.tick_ctx(&mut world, Some(&player), false, 2);
            waited += 1;
        }
        let summons = evoker.take_pending_summons();
        assert_eq!(summons.len(), 3);
        assert_eq!(waited, 20, "getCastingTime 100, armement 20 (Evoker.java:231)");
        for s in &summons {
            assert_eq!(s.kind, MobKind::Vex);
            assert!((s.position.y - 301.0).abs() < 1e-3);
            assert!((s.position.x - 8.5).abs() <= 2.0 + 0.5);
            assert!((600..=2400).contains(&s.life_ticks), "{}", s.life_ticks);
        }
        // `nextAttackTickCount` = tickCount + 340 au départ (age 1) = 341.
        assert_eq!(evoker.evoker.unwrap().next_summon, 341);
        // Les 3 Vex ont été produits avec le même PRNG d'entité : positions
        // variées mais reproductibles.
        let mut again = spawn_mob(MobKind::Evoker, 8.5, 300.0, 8.5);
        again.rng = initial_rng;
        again.evoker.as_mut().unwrap().next_fangs = i32::MAX / 2;
        again.evoker.as_mut().unwrap().next_wololo = i32::MAX / 2;
        let mut w2 = 0;
        while again.pending_summons.is_empty() && w2 < 130 {
            again.tick_ctx(&mut world, Some(&player), false, 2);
            w2 += 1;
        }
        assert_eq!(again.take_pending_summons(), summons);
    }

    /// `EvokerWololoSpellGoal` : armement 40, mouton bleu à ≤ 16×4×16 →
    /// `pending_wololo_target` (`Evoker.java:266-327`).
    #[test]
    fn evoker_wololo_cible_le_mouton_bleu() {
        let mut world = flat_world();
        let mut evoker = spawn_mob(MobKind::Evoker, 8.5, 300.0, 8.5);
        let mut sheep = spawn_mob(MobKind::Sheep, 12.5, 300.0, 8.5);
        sheep.variants.sheep_color = Some(SheepColor::Blue);
        {
            let st = evoker.evoker.as_mut().unwrap();
            st.next_fangs = i32::MAX / 2;
            st.next_summon = i32::MAX / 2;
        }
        let mut mobs = vec![evoker, sheep];
        crate::entity::ai::assign_evoker_context(&mut mobs);
        assert_eq!(mobs[0].evoker.as_ref().unwrap().wololo_target, Some(1));
        let mut waited = 0;
        while mobs[0].pending_wololo_target.is_none() && waited < 60 {
            let (a, _b) = mobs.split_at_mut(1);
            a[0].tick_ctx(&mut world, None, false, 2);
            waited += 1;
        }
        assert_eq!(waited, 40, "getCastWarmupTime 40 (Evoker.java:308)");
        assert_eq!(mobs[0].take_pending_wololo_target(), Some(1));
    }

    /// `Vex.tick` : vie limitée → 1 dégât de famine toutes les 20 ticks
    /// (Vex.java:82-85).
    #[test]
    fn vex_famine_toutes_les_20_ticks() {
        let mut world = flat_world();
        let mut vex = spawn_mob(MobKind::Vex, 8.5, 300.0, 8.5);
        {
            let st = vex.vex.as_mut().unwrap();
            st.limited_life = true;
            st.life_ticks = 1;
        }
        let hp = vex.health;
        vex.tick(&mut world, None);
        assert_eq!(vex.health, hp - 1.0, "famine au premier tick");
        assert_eq!(vex.vex.as_ref().unwrap().life_ticks, 20);
        for _ in 0..19 {
            vex.tick(&mut world, None);
        }
        assert_eq!(vex.health, hp - 1.0, "pas de famine avant 20 ticks");
        vex.tick(&mut world, None);
        assert_eq!(vex.health, hp - 2.0, "deuxième famine après 20 ticks");
    }

    /// `Witch.performRangedAttack` : `RangedAttackGoal(1.0, 60, 10)` lance une
    /// potion (poison sous 8 blocs) toutes les 60 ticks (`Witch.java:64/189-223`).
    #[test]
    fn witch_lance_une_potion_toutes_les_60_ticks() {
        let mut world = flat_world();
        let mut witch = spawn_mob(MobKind::Witch, 8.5, 300.0, 8.5);
        let player = player_at(8.5, 300.0, 13.0); // 4.5 blocs, ligne de vue
        let mut thrown = None;
        for _ in 0..80 {
            witch.tick_ctx(&mut world, Some(&player), false, 2);
            if let Some(p) = witch.take_pending_projectile() {
                thrown = Some(p);
                break;
            }
        }
        let p = thrown.expect("une potion doit être lancée");
        assert_eq!(p.kind, projectile::ProjectileKind::Potion);
        assert_eq!(p.owner, projectile::ProjectileOwner::Mob);
        assert_eq!(p.potion.as_ref().unwrap().potion, "poison");
    }

    /// `Witch.aiStep` : la potion bue s'applique après 32 ticks (`PotionItem`
    /// use duration 32) — ici soin instantané (Witch.java:111-126).
    #[test]
    fn witch_boit_et_applique_le_soin() {
        let mut world = flat_world();
        let mut witch = spawn_mob(MobKind::Witch, 8.5, 300.0, 8.5);
        witch.health = 10.0;
        {
            let st = witch.witch.as_mut().unwrap();
            st.drinking = true;
            st.using_time = 0;
            st.drunk_potion = Some("healing");
        }
        // `usingTime-- <= 0` : le tick suivant applique l'effet.
        witch.tick(&mut world, None);
        assert_eq!(witch.health, 14.0, "healing I = 4 PV");
        assert!(!witch.witch.as_ref().unwrap().drinking);
    }

    /// `Ravager.aiStep` : fin d'étourdissement → rugissement 20 ticks, dégâts
    /// de zone 6 et `strongKnockback` à ≤ 4 blocs (Ravager.java:159-177, 216-245).
    #[test]
    fn ravager_rugit_apres_etourdissement() {
        let mut world = flat_world();
        let mut ravager = spawn_mob(MobKind::Ravager, 8.5, 300.0, 8.5);
        ravager.ravager.as_mut().unwrap().stun_ticks = 1;
        let player = player_at(10.5, 300.0, 8.5);
        let mut damage = None;
        for _ in 0..15 {
            if let Some(d) = ravager.tick_ctx(&mut world, Some(&player), false, 2) {
                damage = Some(d);
                break;
            }
        }
        assert_eq!(damage, Some(RAVAGER_ROAR_DAMAGE));
        assert!(ravager.take_pending_knockback().is_some(), "strongKnockback");
    }

    /// `IronGolem.doHurtTarget` (l. 164-185) : dégâts `15/2 + nextInt(15)` =
    /// 7.5..21.5, animation 10 ticks, son d'attaque et poussée verticale
    /// supplémentaire de 0.4 (le joueur n'a pas de résistance au recul).
    #[test]
    fn iron_golem_attaque_le_joueur_en_colere() {
        let mut world = flat_world();
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        let player = player_at(9.4, 300.0, 8.5);
        // `NeutralMob` : le golem n'attaque le joueur qu'en colère
        // (`isAngryAt`, `IronGolem.canAttackType`).
        golem.ai.anger_ticks = 400;
        let mut damage = None;
        for _ in 0..5 {
            if let Some(d) = golem.tick_ctx(&mut world, Some(&player), false, 2) {
                damage = Some(d);
                break;
            }
        }
        let damage = damage.expect("le golem en colère doit frapper");
        assert!(
            (7.5..=21.5).contains(&damage),
            "dégâts IronGolem.doHurtTarget : {damage}"
        );
        assert_eq!(
            golem.iron_golem_attack_animation_tick(),
            IRON_GOLEM_ATTACK_ANIMATION_TICKS,
            "attackAnimationTick = 10"
        );
        assert!(
            golem
                .take_pending_sounds()
                .contains(&"entity.iron_golem.attack"),
            "son entity.iron_golem.attack"
        );
        let kb = golem.take_pending_knockback().expect("recul");
        assert!(
            (kb.y - 0.4).abs() < 1.0e-5,
            "poussée verticale 0.4 (joueur hors sol) : {kb:?}"
        );
        assert!(kb.x > 0.0, "recul opposé au golem : {kb:?}");
    }

    /// Sans colère, un golem ne cible pas le joueur (`NearestAttackableTarget`
    /// n'utilise `isAngryAt` que pour le joueur, IronGolem.java:74-75).
    #[test]
    fn iron_golem_neutre_ignore_le_joueur() {
        let mut world = flat_world();
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        let player = player_at(9.4, 300.0, 8.5);
        for _ in 0..40 {
            assert!(
                golem.tick_ctx(&mut world, Some(&player), false, 2).is_none(),
                "aucun coup hors colère"
            );
        }
    }

    /// Un golem construit par un joueur ne l'attaque jamais
    /// (`IronGolem.canAttackType`, l. 124-130).
    #[test]
    fn iron_golem_construit_par_le_joueur_n_attaque_pas() {
        let mut world = flat_world();
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        golem.set_player_created(true);
        golem.ai.anger_ticks = 400;
        let player = player_at(9.4, 300.0, 8.5);
        for _ in 0..40 {
            assert!(golem
                .tick_ctx(&mut world, Some(&player), false, 2)
                .is_none());
        }
    }

    /// `IronGolem.hurt` : la colère dure 400..=780 ticks
    /// (`PERSISTENT_ANGER_TIME`, `UniformInt.sample`) et le changement de
    /// « fissuration » joue `entity.iron_golem.damage`.
    #[test]
    fn iron_golem_colere_et_fissuration() {
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        golem.hurt(10.0);
        assert!(
            (IRON_GOLEM_ANGER_MIN_TICKS
                ..IRON_GOLEM_ANGER_MIN_TICKS + IRON_GOLEM_ANGER_SAMPLE as i32)
                .contains(&golem.ai.anger_ticks),
            "colère 400..=780 : {}",
            golem.ai.anger_ticks
        );
        assert!(
            !golem.take_pending_sounds().contains(&"entity.iron_golem.damage"),
            "pas de changement de fissuration à 90 %"
        );
        // 100 → 20 PV = 0.2 < 0.25 : HIGH, le son de fissuration tombe.
        golem.health = 30.0;
        golem.hurt(15.0);
        assert!(
            golem
                .take_pending_sounds()
                .contains(&"entity.iron_golem.damage"),
            "HIGH crackiness → entity.iron_golem.damage"
        );
    }

    /// `IronGolem.doHurtTarget` : la formule reste dans 7.5..=21.5 et couvre
    /// bien les deux bornes avec le PRNG de l'entité.
    #[test]
    fn iron_golem_degats_borne_7_5_21_5() {
        let mut rng = 0xABCD_1234u32;
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        for _ in 0..2000 {
            let d = iron_golem_attack_damage(&mut rng);
            min = min.min(d);
            max = max.max(d);
        }
        assert_eq!(min, 7.5, "borne basse f/2");
        assert_eq!(max, 21.5, "borne haute f/2 + 14");
    }

    /// `NearestAttackableTargetGoal<Mob>` (IronGolem.java:76-78) : le monstre
    /// le plus proche (Enemy hors creeper) est ciblé ; la colère contre le
    /// joueur efface la cible monstre.
    #[test]
    fn iron_golem_cible_le_monstre_le_plus_proche() {
        let mut rng = 3u32;
        let mut golem = Mob::new(MobKind::IronGolem, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let mut zombie = Mob::new(MobKind::Zombie, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        let creeper = Mob::new(MobKind::Creeper, Vector3::new(9.5, 300.0, 8.5), &mut rng);
        let skeleton = Mob::new(MobKind::Skeleton, Vector3::new(20.0, 300.0, 8.5), &mut rng);
        // Hors de portée (± 16 blocs).
        let mut far = Mob::new(MobKind::Zombie, Vector3::new(40.0, 300.0, 8.5), &mut rng);
        far.health = far.max_health();
        zombie.health = zombie.max_health();
        let mut mobs = vec![golem, zombie, creeper, skeleton, far];
        crate::entity::ai::assign_iron_golem_targets(&mut mobs);
        let target = mobs[0].ai.iron_golem_target.expect("cible monstre");
        assert_eq!(target.index, 1, "le zombie à 3 blocs, pas le creeper à 1");
        // En colère : le joueur reprend la main (`isAngryAt`).
        mobs[0].ai.anger_ticks = 10;
        crate::entity::ai::assign_iron_golem_targets(&mut mobs);
        assert!(mobs[0].ai.iron_golem_target.is_none());
    }

    /// Coup sur un monstre : `pending_mob_attack` (dégâts + recul) est posé
    /// par le tick et l'animation/le son d'attaque suivent `doHurtTarget`.
    #[test]
    fn iron_golem_frappe_un_monstre() {
        let mut world = flat_world();
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        golem.ai.iron_golem_target = Some(IronGolemTarget {
            index: 0,
            position: Vector3::new(10.5, 300.0, 8.5),
            width: 0.6,
            eye_height: 1.65,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            on_ground: true,
        });
        let mut hit = None;
        for _ in 0..5 {
            golem.tick(&mut world, None);
            if let Some(h) = golem.take_pending_mob_attack() {
                hit = Some(h);
                break;
            }
        }
        let hit = hit.expect("le golem doit frapper sa cible monstre");
        assert_eq!(hit.target, 0);
        assert!((7.5..=21.5).contains(&hit.damage));
        assert!(
            (hit.knockback.y - 0.8).abs() < 1.0e-5,
            "cible au sol : min(0.4, 0.4) + 0.4 = 0.8 ({})",
            hit.knockback.y
        );
        assert_eq!(
            golem.iron_golem_attack_animation_tick(),
            IRON_GOLEM_ATTACK_ANIMATION_TICKS
        );
    }

    /// `OfferFlowerGoal` : tirage 1/8000 le jour, villageois à ≤ (6, 2, 6) →
    /// `offerFlowerTick` 400 (événement 11).
    #[test]
    fn iron_golem_offre_une_fleur() {
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        let villager = Vector3::new(10.5, 300.0, 8.5);
        let mut offered = false;
        for _ in 0..80_000 {
            golem.tick_offer_flower(&[villager], true);
            if golem.iron_golem_offer_flower_tick() > 0 {
                offered = true;
                break;
            }
            // `OfferFlowerGoal.start` dure 400 ticks : on remet à zéro pour
            // retrouver un nouveau tirage (comme `stop()`).
            golem.stop_offering_flower();
        }
        assert!(offered, "1/8000 par tick : l'offrande doit finir par tomber");
        assert_eq!(
            golem.iron_golem_offer_flower_tick(),
            IRON_GOLEM_OFFER_FLOWER_TICKS
        );
        // La nuit, jamais d'offrande (`level.isDay()`).
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        for _ in 0..80_000 {
            golem.tick_offer_flower(&[villager], false);
        }
        assert_eq!(golem.iron_golem_offer_flower_tick(), 0);
    }

    /// `IronGolem.mobInteract` : `heal(25)` borné, PV pleins → PASS.
    #[test]
    fn iron_golem_soin_lingot() {
        let mut golem = spawn_mob(MobKind::IronGolem, 8.5, 300.0, 8.5);
        golem.health = 50.0;
        golem.heal(IRON_GOLEM_HEAL_AMOUNT);
        assert_eq!(golem.health, 75.0);
        golem.heal(IRON_GOLEM_HEAL_AMOUNT);
        assert_eq!(golem.health, 100.0, "borné à MAX_HEALTH 100");
    }

    // ── Piglin : chasse au hoglin, retraite, arbalète, portes, inventaire ──

    fn nether_world() -> World {
        let mut world = flat_world();
        world.dimension = crate::world::gen::dimension::Dimension::Nether;
        world
    }

    /// `Piglin.finalizeSpawn`/`populateDefaultEquipmentSlots` : arme 50/50
    /// (arbalète/épée en or), `HUNTED_RECENTLY` 600..2400, armure 10 % ;
    /// `Pillager.populateDefaultEquipmentSlots` : arbalète systématique.
    #[test]
    fn piglin_et_pillager_equipement_de_spawn() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut saw_crossbow = false;
        let mut saw_sword = false;
        for seed in 0..64u32 {
            let mut rng = seed | 1;
            let piglin = Mob::new(MobKind::Piglin, Vector3::new(0.5, 300.0, 0.5), &mut rng);
            assert!(
                (PIGLIN_HUNT_COOLDOWN_MIN
                    ..PIGLIN_HUNT_COOLDOWN_MIN + PIGLIN_HUNT_COOLDOWN_SAMPLE)
                    .contains(&piglin.ai.piglin_hunted_recently),
                "HUNTED_RECENTLY 600..2400 : {}",
                piglin.ai.piglin_hunted_recently
            );
            let name = crate::minecraft_data::item_name_by_id(
                piglin.equipment.main_hand.stack.id as u32,
            )
            .unwrap_or("");
            match name {
                "crossbow" => saw_crossbow = true,
                "golden_sword" => saw_sword = true,
                other => panic!("arme de piglin inattendue : {other}"),
            }
        }
        assert!(saw_crossbow && saw_sword, "les deux armes 50/50");
        let mut rng = 7u32;
        let pillager = Mob::new(MobKind::Pillager, Vector3::new(0.5, 300.0, 0.5), &mut rng);
        assert!(pillager.holds_crossbow(), "pillager : arbalète systématique");
        let baby = Mob::new_baby(MobKind::Piglin, Vector3::new(0.5, 300.0, 0.5), &mut 3u32);
        assert!(!baby.holds_crossbow(), "un bébé ne reçoit pas d'arme");
    }

    /// `StartHuntingHoglin` (PiglinAi.java:9-31) : piglin adulte isolé
    /// (`VISIBLE_ADULT_PIGLIN_COUNT` 0) sans `HUNTED_RECENTLY` cible le hoglin
    /// adulte visible, pose `HUNTED_RECENTLY`, diffuse la chasse, puis frappe
    /// à 5 dégâts (cooldown 20). Un adulte visible bloque le lancement.
    #[test]
    fn piglin_chasse_le_hoglin() {
        let mut world = nether_world();
        let mut rng = 11u32;
        let mut piglin = Mob::new(MobKind::Piglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        piglin.ai.piglin_hunted_recently = 0;
        piglin.ai.piglin_cannot_hunt = false;
        let mut hoglin = Mob::new(MobKind::Hoglin, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        hoglin.health = hoglin.max_health();
        let mut mobs = vec![piglin, hoglin];
        crate::entity::ai::assign_piglin_context(&mut mobs, &world);
        assert_eq!(
            mobs[0].ai.piglin_nearest_huntable_hoglin.map(|t| t.index),
            Some(1)
        );
        let mut hit = None;
        for _ in 0..80 {
            mobs[0].tick_ctx(&mut world, None, false, 2);
            if let Some(attack) = mobs[0].take_pending_mob_attack() {
                hit = Some(attack);
                break;
            }
        }
        let hit = hit.expect("le piglin doit frapper le hoglin");
        assert_eq!(hit.target, 1);
        assert_eq!(hit.damage, PIGLIN_ATTACK_DAMAGE, "Piglin.ATTACK_DAMAGE 5");
        assert!(mobs[0].ai.piglin_hunt_broadcast.is_some() || hit.target == 1);
        assert!(
            mobs[0].pending_sounds.contains(&"entity.piglin.angry"),
            "FIGHT → entity.piglin.angry"
        );
        assert!(
            (PIGLIN_HUNT_COOLDOWN_MIN
                ..PIGLIN_HUNT_COOLDOWN_MIN + PIGLIN_HUNT_COOLDOWN_SAMPLE)
                .contains(&mobs[0].ai.piglin_hunted_recently),
            "dontKillAnyMoreHoglinsForAWhile"
        );

        // Un second adulte visible (même sans le voir depuis lui ? les deux se
        // voient) empêche `StartHuntingHoglin` (condition `isPresent` du
        // décomposé, mémoire effacée seulement si la liste est vide).
        let mut world = nether_world();
        let mut rng = 12u32;
        let mut a = Mob::new(MobKind::Piglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        a.ai.piglin_hunted_recently = 0;
        let mut b = Mob::new(MobKind::Piglin, Vector3::new(9.5, 300.0, 9.5), &mut rng);
        b.ai.piglin_hunted_recently = 9999;
        let mut hoglin = Mob::new(MobKind::Hoglin, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        hoglin.health = hoglin.max_health();
        let mut mobs = vec![a, b, hoglin];
        crate::entity::ai::assign_piglin_context(&mut mobs, &world);
        assert!(mobs[0].ai.piglin_visible_adult_piglin_count >= 1);
        for _ in 0..10 {
            mobs[0].tick_ctx(&mut world, None, false, 2);
        }
        assert!(
            mobs[0].ai.piglin_hunt_target.is_none(),
            "un adulte visible bloque le lancement de la chasse"
        );
    }

    /// `avoidZombified`/`initRetreatActivity` (PiglinAi.java:157-159, 187-189) :
    /// un zombifié à ≤ 6 blocs pose `AVOID_TARGET` 100..140, annule la chasse
    /// et la colère, joue `entity.piglin.retreat` et fait fuir le piglin.
    #[test]
    fn piglin_retraite_devant_un_zombifie() {
        let mut world = nether_world();
        let mut rng = 21u32;
        let mut piglin = Mob::new(MobKind::Piglin, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        piglin.ai.piglin_hunted_recently = 0;
        piglin.ai.piglin_hunt_target = Some(PiglinTarget {
            index: 1,
            position: Vector3::new(12.5, 300.0, 8.5),
            width: 1.4,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            on_ground: true,
        });
        let zombified = Mob::new(
            MobKind::ZombifiedPiglin,
            Vector3::new(11.5, 300.0, 8.5),
            &mut rng,
        );
        let mut mobs = vec![piglin, zombified];
        crate::entity::ai::assign_piglin_context(&mut mobs, &world);
        mobs[0].tick_ctx(&mut world, None, false, 2);
        assert!(mobs[0].ai.piglin_avoid_target.is_some(), "AVOID_TARGET");
        assert!(
            (PIGLIN_AVOID_ZOMBIFIED_MIN
                ..PIGLIN_AVOID_ZOMBIFIED_MIN + PIGLIN_AVOID_ZOMBIFIED_SAMPLE)
                .contains(&mobs[0].ai.piglin_avoid_ticks),
            "durée 5..7 s : {}",
            mobs[0].ai.piglin_avoid_ticks
        );
        assert!(mobs[0].ai.piglin_hunt_target.is_none(), "chasse annulée");
        assert!(!mobs[0].ai.piglin_angry, "colère annulée");
        assert!(
            mobs[0]
                .pending_sounds
                .contains(&"entity.piglin.retreat"),
            "son de retraite"
        );
        assert!(!mobs[0].piglin_can_target_player(), "pas de combat en fuite");
        let target = mobs[0].ai.walk_target.expect("cible de fuite");
        assert!(
            (target - mobs[1].position).magnitude2()
                > (mobs[0].position - mobs[1].position).magnitude2(),
            "cible de fuite plus loin du zombifié : {target:?}"
        );
        // Durée écoulée : la fuite s'arrête.
        mobs[0].ai.piglin_avoid_ticks = 1;
        mobs[1].ai.riding = None;
        mobs[0].tick_ctx(&mut world, None, false, 2);
        assert!(mobs[0].ai.piglin_avoid_target.is_none());
    }

    /// `CrossbowAttack` : armement 25 ticks, pause 20 + nextInt(20), tir à
    /// 1.6 avec `baseDamage` 2.0, sons d'armement/tir, et recul
    /// `BackUpIfTooClose(5, 0.75)` à moins de 5 blocs.
    #[test]
    fn piglin_arbalete_charge_tire_et_recul() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let player = player_at(14.5, 300.0, 8.5);
        let crossbow = crate::minecraft_data::item_id_by_name("crossbow").unwrap() as u16;
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        piglin.equipment.main_hand.stack = ItemStack::new_item(crossbow, 1);
        piglin.ai.piglin_hunted_recently = 9999;
        let mut sounds = Vec::new();
        let mut arrow = None;
        let mut shot_tick = None;
        for tick in 1..=90 {
            piglin.tick_ctx(&mut world, Some(&player), false, 2);
            sounds.extend(piglin.take_pending_sounds());
            sounds.extend(piglin.take_pending_mob_sounds().into_iter().map(|(n, _)| n));
            if arrow.is_none() {
                arrow = piglin.take_pending_projectile();
                if arrow.is_some() {
                    shot_tick = Some(tick);
                }
            }
        }
        let arrow = arrow.expect("l'arbalète doit tirer");
        let shot_tick = shot_tick.unwrap();
        assert!(
            (47..=66).contains(&shot_tick),
            "25 charge + 20..39 pause : tir au tick {shot_tick}"
        );
        assert_eq!(arrow.kind, projectile::ProjectileKind::Arrow);
        assert_eq!(arrow.owner, projectile::ProjectileOwner::Mob);
        assert_eq!(arrow.base_damage, projectile::ARROW_BASE_DAMAGE);
        let speed = arrow.velocity.magnitude();
        assert!(
            (1.2..=2.0).contains(&speed),
            "vitesse d'arbalète 1.6 (imprécision comprise) : {speed}"
        );
        for sound in [
            "item.crossbow.loading_start",
            "item.crossbow.loading_middle",
            "item.crossbow.loading_end",
            "item.crossbow.shoot",
        ] {
            assert!(sounds.contains(&sound), "son manquant : {sound}");
        }

        // `BackUpIfTooClose` : à 3 blocs, le piglin recule (x négatif).
        let mut close = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        close.equipment.main_hand.stack = ItemStack::new_item(crossbow, 1);
        close.ai.piglin_hunted_recently = 9999;
        let near_player = player_at(11.5, 300.0, 8.5);
        close.tick_ctx(&mut world, Some(&near_player), false, 2);
        assert!(
            close.ai.desired.x < 0.0,
            "recul à 0.75 depuis la cible : {:?}",
            close.ai.desired
        );

        // Déterminisme : même graine → même tick de tir.
        let mut shot_ticks = Vec::new();
        for _ in 0..2 {
            let mut p = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
            p.equipment.main_hand.stack = ItemStack::new_item(crossbow, 1);
            p.ai.piglin_hunted_recently = 9999;
            for tick in 1..=90 {
                p.tick_ctx(&mut world, Some(&player), false, 2);
                if p.take_pending_projectile().is_some() {
                    shot_ticks.push(tick);
                    break;
                }
            }
        }
        assert_eq!(shot_ticks[0], shot_ticks[1], "tirage déterministe");
    }

    /// `InteractWithDoor` (PiglinAi.java:133-134) : le piglin ouvre les deux
    /// moitiés d'une porte en bois ; les autres illagers (pillager) non.
    #[test]
    fn piglin_ouvre_les_portes() {
        let mut world = flat_world();
        let door = BLOCK_OAK_DOOR;
        world.set_block_world(9, 300, 8, door);
        world.set_block_world(9, 301, 8, door);
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        assert!(piglin.can_open_doors());
        let target = Vector3::new(11.5, 300.0, 8.5);
        assert!(piglin.try_open_door(&mut world, target));
        for y in [300, 301] {
            let state = world.get_state_world(9, y, 8);
            assert_eq!(
                crate::world::block::property(state, "open"),
                Some("true"),
                "porte ouverte en y={y}"
            );
        }
        let pillager = spawn_mob(MobKind::Pillager, 8.5, 300.0, 8.5);
        assert!(!pillager.can_open_doors(), "pillager : pas d'ouverture");
    }

    /// `PiglinAi.pickUpItem`/`wantsToPickup` : or → main secondaire + 120
    /// ticks d'admiration, nourriture → `ATE_RECENTLY` 200, cuir ignoré par
    /// les bébés, torche des âmes refusée, objet quelconque équipé si la main
    /// est libre, surplus de l'inventaire (8 slots) lâché.
    #[test]
    fn piglin_ramasse_et_inventaire_huit_slots() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        piglin.equipment.main_hand.stack = ItemStack::EMPTY;
        piglin.ai.piglin_inventory = vec![ItemStack::EMPTY; PIGLIN_INVENTORY_SIZE];
        let gold = crate::minecraft_data::item_id_by_name("gold_ingot").unwrap() as u16;
        let mut stack = ItemStack::new_item(gold, 2);
        assert!(piglin.piglin_pick_up_item(&mut stack));
        assert_eq!(stack.count, 1, "un lingot pris");
        assert_eq!(piglin.ai.piglin_offhand, Some(gold));
        assert_eq!(piglin.ai.piglin_admiring_ticks, PIGLIN_ADMIRE_DURATION);

        let pork = crate::minecraft_data::item_id_by_name("porkchop").unwrap() as u16;
        let mut stack = ItemStack::new_item(pork, 1);
        assert!(piglin.piglin_pick_up_item(&mut stack));
        assert_eq!(piglin.ai.piglin_ate_recently, PIGLIN_EAT_COOLDOWN);
        assert_eq!(stack.count, 0, "nourriture consommée");
        let mut stack = ItemStack::new_item(pork, 1);
        assert!(!piglin.piglin_pick_up_item(&mut stack), "ATE_RECENTLY");

        let torch = crate::minecraft_data::item_id_by_name("soul_torch").unwrap() as u16;
        let mut stack = ItemStack::new_item(torch, 1);
        assert!(!piglin.piglin_pick_up_item(&mut stack), "répulsif refusé");

        let leather = crate::minecraft_data::item_id_by_name("leather").unwrap() as u16;
        let mut baby = Mob::new_baby(MobKind::Piglin, Vector3::new(0.5, 300.0, 0.5), &mut 3u32);
        let mut stack = ItemStack::new_item(leather, 1);
        assert!(!baby.piglin_pick_up_item(&mut stack), "cuir ignoré bébé");

        let stone = crate::minecraft_data::item_id_by_name("stone").unwrap() as u16;
        let mut stack = ItemStack::new_item(stone, 3);
        assert!(piglin.piglin_pick_up_item(&mut stack));
        assert_eq!(
            crate::minecraft_data::item_name_by_id(
                piglin.equipment.main_hand.stack.id as u32
            ),
            Some("stone"),
            "main libre → équipe l'objet"
        );

        // Inventaire plein : l'or est quand même accepté (monnaie) puis le
        // reliquat part dans les drops différés.
        let dirt = crate::minecraft_data::item_id_by_name("dirt").unwrap() as u16;
        piglin.ai.piglin_offhand = None;
        piglin.ai.piglin_admiring_ticks = 0;
        piglin.ai.piglin_inventory = vec![ItemStack::new_item(dirt, 64); PIGLIN_INVENTORY_SIZE];
        assert!(!piglin.piglin_can_add_to_inventory(&ItemStack::new_item(dirt, 1)));
        let mut stack = ItemStack::new_item(gold, 1);
        assert!(piglin.piglin_wants_to_pickup(&stack));
        assert!(piglin.piglin_pick_up_item(&mut stack));
        assert_eq!(piglin.ai.piglin_offhand, Some(gold));
    }

    /// `PiglinAi.stopHoldingOffHandItem` (l. 267-294) : un item aimé non
    /// monétaire (épée en or) quitte la main secondaire vers l'équipement ou
    /// l'inventaire, sans lancer de troc.
    #[test]
    fn piglin_objet_aime_offhand_retourne_dans_l_inventaire() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = nether_world();
        let sword = crate::minecraft_data::item_id_by_name("golden_sword").unwrap() as u16;
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        piglin.equipment.main_hand.stack = ItemStack::EMPTY;
        piglin.ai.piglin_inventory = vec![ItemStack::EMPTY; PIGLIN_INVENTORY_SIZE];
        piglin.ai.piglin_offhand = Some(sword);
        piglin.ai.piglin_admiring_ticks = 1;
        piglin.piglin_tick(&world);
        assert!(!piglin.ai.piglin_barter_pending, "pas de troc");
        assert!(piglin.ai.piglin_offhand.is_none());
        assert!(
            crate::minecraft_data::item_name_by_id(
                piglin.equipment.main_hand.stack.id as u32
            ) == Some("golden_sword")
                || piglin
                    .ai
                    .piglin_inventory
                    .iter()
                    .any(|s| s.id == sword),
            "épée équipée ou rangée"
        );
        assert!(piglin.take_pending_barter_drops().is_empty(), "rien lâché");
    }

    /// `AbstractPiglin.customServerAiStep` : 300 ticks hors dimension
    /// piglin-safe → `ZombifiedPiglin` + `entity.piglin.converted_to_zombified`
    /// + nausée 200 ; l'inventaire et la main secondaire tombent. Immunité et
    /// Nether annulent la conversion.
    #[test]
    fn piglin_zombification_300_ticks() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        let gold = crate::minecraft_data::item_id_by_name("gold_ingot").unwrap() as u16;
        piglin.ai.piglin_offhand = Some(gold);
        piglin.ai.piglin_inventory[0] = ItemStack::new_item(gold, 3);
        for _ in 0..PIGLIN_CONVERSION_TIME {
            piglin.piglin_tick(&world);
        }
        assert_eq!(piglin.ai.piglin_time_in_overworld, PIGLIN_CONVERSION_TIME);
        assert_eq!(piglin.kind, MobKind::Piglin, "pas encore converti");
        piglin.piglin_tick(&world);
        assert_eq!(piglin.kind, MobKind::ZombifiedPiglin);
        assert!(
            piglin
                .pending_sounds
                .contains(&"entity.piglin.converted_to_zombified")
        );
        assert!(piglin.effects.get("minecraft:nausea").is_some());
        assert!(piglin.take_piglin_death_drops().is_empty(), "inventaire vidé");
        assert!(piglin.ai.piglin_offhand.is_none());

        // Nether : jamais de conversion.
        let nether = nether_world();
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        for _ in 0..1000 {
            piglin.piglin_tick(&nether);
        }
        assert_eq!(piglin.kind, MobKind::Piglin);
        // Immunité (NBT `IsImmuneToZombification`).
        let mut immune = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        immune.ai.piglin_immune_to_zombification = true;
        for _ in 0..1000 {
            immune.piglin_tick(&world);
        }
        assert_eq!(immune.kind, MobKind::Piglin);
    }

    /// `PiglinSpecificSensor`/`avoidRepellent` : une torche des âmes à ≤ 8
    /// blocs est mémorisée (`NEAREST_REPELLENT`), le piglin fuit à vitesse 1.0
    /// et `getSoundForActivity` renvoie `entity.piglin.retreat`. Un feu de
    /// camp des âmes éteint n'est pas un répulsif.
    #[test]
    fn piglin_evite_le_feu_des_ames() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = nether_world();
        let torch = crate::minecraft_data::id_by_name("soul_torch").unwrap();
        world.set_block_world(12, 300, 8, torch);
        let mut piglin = spawn_mob(MobKind::Piglin, 8.5, 300.0, 8.5);
        piglin.ai.piglin_hunted_recently = 9999;
        piglin.tick_ctx(&mut world, None, false, 2);
        assert!(piglin.ai.piglin_nearest_repellent.is_some());
        assert_eq!(
            piglin.piglin_activity_sound(),
            Some("entity.piglin.retreat")
        );
        let repellent = piglin.ai.piglin_nearest_repellent.unwrap();
        let target = piglin.ai.walk_target.expect("cible de fuite");
        assert!(
            (target - repellent).magnitude2() > (piglin.position - repellent).magnitude2(),
            "cible de fuite plus loin de la torche : {target:?}"
        );
        assert!(
            is_piglin_repellent_block("soul_campfire"),
            "le bloc est dans le tag"
        );
        assert!(
            is_piglin_repellent_item_name("soul_campfire"),
            "l'item soul_campfire est aussi dans le tag item"
        );
    }

    /// `Ravager.getPassengersRidingOffset` 2.1 et
    /// `AbstractPiglin.getMyRidingOffset` (−0.05 bébé / −0.45 adulte) :
    /// position du pilier sur le Ravager et du bébé piglin sur le hoglin.
    #[test]
    fn monture_ravager_et_bebe_hoglin_positions() {
        let mut rng = 4u32;
        let ravager = Mob::new(MobKind::Ravager, Vector3::new(1.5, 300.0, 1.5), &mut rng);
        let pillager = Mob::new(MobKind::Pillager, Vector3::new(1.5, 300.0, 1.5), &mut rng);
        let pos = Mob::riding_position_on(ravager.position, &ravager, &pillager);
        assert!((pos.y - 302.1).abs() < 1e-4, "2.1 au-dessus : {}", pos.y);
        let hoglin = Mob::new_baby(MobKind::Hoglin, Vector3::new(1.5, 300.0, 1.5), &mut rng);
        let baby = Mob::new_baby(MobKind::Piglin, Vector3::new(1.5, 300.0, 1.5), &mut rng);
        let expected = 300.0 + hoglin.height() - 0.2 - 0.05;
        let pos = Mob::riding_position_on(hoglin.position, &hoglin, &baby);
        assert!((pos.y - expected).abs() < 1e-4, "{pos:?} vs {expected}");
        assert!(is_raider_kind(MobKind::Pillager));
        assert!(is_raider_kind(MobKind::Vindicator));
        assert!(!is_raider_kind(MobKind::Zombie));
        let mut ravager = ravager;
        ravager.ai.ravager_rider = Some(1);
        ravager.ai.ravager_rider_is_raider = true;
        assert!(ravager.ravager_ai_enabled(), "cavalier raider : IA active");
        ravager.ai.ravager_rider_is_raider = false;
        assert!(!ravager.ravager_ai_enabled(), "cavalier non-raider : IA coupée");
    }

    /// `Ravager` monté : le pillager passager tire à l'arbalète (attaque
    /// montée) sans IA de déplacement ; le Ravager conserve son IA de raider.
    #[test]
    fn pillager_sur_ravager_tire_a_l_arbalete() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let player = player_at(14.5, 300.0, 8.5);
        let mut rng = 9u32;
        let ravager = Mob::new(MobKind::Ravager, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let mut pillager = Mob::new(MobKind::Pillager, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        assert!(pillager.holds_crossbow());
        pillager.ai.riding = Some(0);
        let mut mobs = vec![ravager, pillager];
        Mob::sync_mob_riders(&mut mobs);
        assert!((mobs[1].position.y - 302.1).abs() < 1e-4);
        let mut arrow = None;
        for _ in 0..90 {
            mobs[1].tick_rider(&mut world, Some(&player), 2);
            if arrow.is_none() {
                arrow = mobs[1].take_pending_projectile();
            }
        }
        assert!(arrow.is_some(), "tir monté");
        assert!(mobs[0].ravager_ai_enabled(), "IA du Ravager active");
        assert!(mobs[1].ai.riding.is_some(), "toujours passager");
    }

    /// `Mob.syncMobRiders` : le passager suit `vehicle.position + offset` ;
    /// un véhicule mort le détache.
    #[test]
    fn sync_des_passagers_sur_le_vehicule() {
        let mut rng = 5u32;
        let ravager = Mob::new(MobKind::Ravager, Vector3::new(4.5, 300.0, 4.5), &mut rng);
        let mut pillager = Mob::new(MobKind::Pillager, Vector3::new(0.5, 300.0, 0.5), &mut rng);
        pillager.ai.riding = Some(0);
        let mut mobs = vec![ravager, pillager];
        Mob::sync_mob_riders(&mut mobs);
        assert!((mobs[1].position.y - 302.1).abs() < 1e-4);
        assert!((mobs[1].position.x - 4.5).abs() < 1e-4);
        mobs[0].health = 0.0;
        Mob::sync_mob_riders(&mut mobs);
        assert!(mobs[1].ai.riding.is_none(), "véhicule mort → détaché");
    }

    /// Interpolation de rendu des mobs (`Entity.getPosition(partialTick)` +
    /// `Mth.rotLerp` de `LivingEntityRenderer`) : α 0 / 0,5 / 1, y compris
    /// les rotations relatives tête/corps.
    #[test]
    fn rendu_mob_interpole_position_et_rotations() {
        let mut rng = 11u32;
        let mut mob = Mob::new(MobKind::Cow, Vector3::new(10.0, 300.0, 20.0), &mut rng);
        mob.prev_position = Vector3::new(10.0, 300.0, 20.0);
        mob.position = Vector3::new(12.0, 304.0, 24.0);
        mob.prev_yaw = 350.0;
        mob.yaw = 10.0;
        mob.prev_head_yaw = 350.0;
        mob.head_yaw = 10.0;
        mob.prev_head_pitch = -20.0;
        mob.head_pitch = 20.0;
        mob.prev_limb_swing = 0.0;
        mob.limb_swing = 1.0;

        let d0 = mob.render_data_at(0.0);
        assert_eq!(d0.position, [10.0, 300.0, 20.0]);
        assert!((d0.yaw - 260.0).abs() < 1e-4, "350° − 90° (convention)");
        let d1 = mob.render_data_at(1.0);
        assert_eq!(d1.position, [12.0, 304.0, 24.0]);
        assert!((d1.yaw - 280.0).abs() < 1e-4, "10° − 90° (convention)");
        let dm = mob.render_data_at(0.5);
        assert!((dm.position[0] - 11.0).abs() < 1e-5);
        assert!((dm.position[1] - 302.0).abs() < 1e-5);
        assert!((dm.position[2] - 22.0).abs() < 1e-5);
        // 350° → 10° passe par 0° (chemin le plus court), pas par 180°.
        assert!((dm.head_pitch - 0.0).abs() < 1e-5);
        assert!(dm.head_yaw.abs() < 1e-4, "tête alignée en cours de rotation");
        assert_eq!(d0, mob.render_data_at(0.0), "déterminisme");
    }

    /// Téléportation : aucun balayage à travers le monde (seuil moteur de
    /// `setOldPosAndRot`), même si `prev_position` n'a pas été recalé.
    #[test]
    fn rendu_mob_teleportation_sans_balayage() {
        let mut rng = 13u32;
        let mut mob = Mob::new(MobKind::Cow, Vector3::new(0.0, 64.0, 0.0), &mut rng);
        mob.prev_position = Vector3::new(0.0, 64.0, 0.0);
        mob.position = Vector3::new(20_000.0, 80.0, -15_000.0);
        for partial in [0.0, 0.5, 1.0] {
            assert_eq!(
                mob.render_data_at(partial).position,
                [20_000.0, 80.0, -15_000.0]
            );
        }
    }

    /// Lave, blocs de feu et soleil (`Entity.lavaHurt`,
    /// `BaseFireBlock.entityInside`, `Mob.isSunBurnTick`) : dégâts,
    /// embrasement, immunités (`fireImmune`, `Husk`, casque).
    #[test]
    fn lave_feu_et_soleil_blessent_les_mobs() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();

        // Lave : 4 dégâts/tick et 15 s de feu ; Blaze immunisé.
        world.set_block_world(4, 300, 4, BLOCK_LAVA);
        let mut zombie = spawn_mob(MobKind::Zombie, 4.5, 300.0, 4.5);
        zombie.ai.clear_goals();
        let hp = zombie.health;
        zombie.tick(&mut world, None);
        assert_eq!(zombie.health, hp - 4.0, "lavaHurt : 4,0");
        assert_eq!(zombie.fire_ticks, 300, "setSecondsOnFire(15)");
        let mut blaze = spawn_mob(MobKind::Blaze, 4.5, 300.0, 4.5);
        let hp = blaze.health;
        blaze.tick(&mut world, None);
        assert_eq!(blaze.health, hp, "Blaze fireImmune : aucun dégât");
        assert_eq!(blaze.fire_ticks, 0);

        // Bloc de feu : 1 dégât/tick et embrasement 8 s (soul_fire : 2).
        let fire_id = crate::world::block::fire::fire_block();
        assert_ne!(fire_id, 0, "bloc fire");
        world.set_block_world(5, 300, 4, fire_id);
        let mut z = spawn_mob(MobKind::Zombie, 5.5, 300.0, 4.5);
        z.ai.clear_goals();
        let hp = z.health;
        z.tick(&mut world, None);
        assert_eq!(z.health, hp - 1.0, "in_fire 1,0");
        assert_eq!(z.fire_ticks, 160, "setSecondsOnFire(8)");
        let soul_id = crate::minecraft_data::id_by_name("soul_fire").unwrap_or(0);
        assert_ne!(soul_id, 0, "bloc soul_fire");
        world.set_block_world(6, 300, 4, soul_id as u16);
        let mut z = spawn_mob(MobKind::Zombie, 6.5, 300.0, 4.5);
        z.ai.clear_goals();
        let hp = z.health;
        z.tick(&mut world, None);
        assert_eq!(z.health, hp - 2.0, "soul_fire : 2,0");

        // Ciel dégagé au-dessus des zones de test du soleil.
        for y in 300..=335 {
            for x in 10..=16 {
                for zz in 10..=16 {
                    world.set_block_world(x, y, zz, BLOCK_AIR);
                }
            }
        }
        // Graine dont le premier rand01 déclenche le tirage (~4 %/tick).
        let mut seed = 1u32;
        loop {
            let mut s = seed;
            if rand01(&mut s) * SUN_BURN_SCALE < 0.6 * 2.0 {
                break;
            }
            seed = seed.wrapping_add(1);
        }
        let mut z = spawn_mob(MobKind::Zombie, 12.5, 300.0, 12.5);
        z.ai.clear_goals();
        z.rng = seed;
        z.tick(&mut world, None);
        assert!(z.is_on_fire(), "Zombie embrasé par le soleil");
        assert_eq!(z.fire_ticks, 160, "setSecondsOnFire(8)");

        // Husk : `isSunSensitive() == false`.
        let mut husk = spawn_mob(MobKind::Husk, 13.5, 300.0, 12.5);
        husk.ai.clear_goals();
        husk.rng = seed;
        husk.tick(&mut world, None);
        assert!(!husk.is_on_fire(), "Husk insensible au soleil");

        // Casque : bloque l'embrasement et s'use de rand(2).
        let helmet = crate::minecraft_data::item_id_by_name("leather_helmet").unwrap() as u16;
        let mut armored = spawn_mob(MobKind::Zombie, 14.5, 300.0, 12.5);
        armored.ai.clear_goals();
        armored.rng = seed;
        armored.equipment.head.stack = ItemStack::new_item(helmet, 1);
        armored.tick(&mut world, None);
        assert!(!armored.is_on_fire(), "casque : pas d'embrasement");
        assert!(armored.equipment.head.stack.damage <= 1, "usure rand(2)");
        assert!(!armored.equipment.head.stack.is_empty());
    }

    /// Effets de statut sur les mobs : Poison (1/25, PV > 1, morts-vivants
    /// immunisés), Wither (1/40, létal), Régénération (1/50), Speed/Slowness
    /// sur `movement_speed`, Force/Faiblesse sur les dégâts de mêlée,
    /// Résistance et Health Boost.
    #[test]
    fn effets_de_statut_sur_les_mobs() {
        let mut world = flat_world();
        // Poison : 2 dégâts sur 50 ticks (déclenche à 50 puis 25 restants).
        let mut cow = spawn_mob(MobKind::Cow, 8.5, 300.0, 8.5);
        cow.ai.clear_goals();
        cow.health = 10.0;
        cow.add_effect(ActiveEffect {
            id: "minecraft:poison".into(),
            amplifier: 0,
            duration: 50,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        cow.tick(&mut world, None);
        assert_eq!(cow.health, 9.0, "poison immédiat (50 % 25)");
        for _ in 0..24 {
            cow.tick(&mut world, None);
        }
        assert_eq!(cow.health, 9.0, "24 ticks sans nouveau tick de poison");
        cow.tick(&mut world, None);
        assert_eq!(cow.health, 8.0, "2e tick à 25 restants");
        // Poison ne tue pas : 1,5 PV → 0,5.
        let mut low = spawn_mob(MobKind::Cow, 9.5, 300.0, 8.5);
        low.ai.clear_goals();
        low.health = 1.5;
        low.add_effect(ActiveEffect {
            id: "minecraft:poison".into(),
            amplifier: 0,
            duration: 25,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        low.tick(&mut world, None);
        assert!(
            (low.health - 0.5).abs() < 1e-4,
            "poison ne tue pas : {}",
            low.health
        );
        // Morts-vivants : Poison/Régénération ignorés (`canBeAffected`).
        let mut zombie = spawn_mob(MobKind::Zombie, 10.5, 300.0, 8.5);
        zombie.add_effect(ActiveEffect {
            id: "minecraft:poison".into(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!(!zombie.has_effect("minecraft:poison"));

        // Wither : 1 dégât / 40 ticks.
        let mut wither_cow = spawn_mob(MobKind::Cow, 11.5, 300.0, 8.5);
        wither_cow.ai.clear_goals();
        wither_cow.health = 10.0;
        wither_cow.add_effect(ActiveEffect {
            id: "minecraft:wither".into(),
            amplifier: 0,
            duration: 40,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        for _ in 0..40 {
            wither_cow.tick(&mut world, None);
        }
        assert_eq!(wither_cow.health, 9.0, "wither : 1 dégât / 40 ticks");

        // Régénération : +1 PV / 50 ticks (max 10).
        let mut regen_cow = spawn_mob(MobKind::Cow, 12.5, 300.0, 8.5);
        regen_cow.ai.clear_goals();
        regen_cow.health = 5.0;
        regen_cow.add_effect(ActiveEffect {
            id: "minecraft:regeneration".into(),
            amplifier: 0,
            duration: 50,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        regen_cow.tick(&mut world, None);
        assert_eq!(regen_cow.health, 6.0, "régénération immédiate (50 % 50)");

        // Vitesse / Lenteur sur movement_speed (MULTIPLY_TOTAL +20 % / −15 %).
        let base = spawn_mob(MobKind::Cow, 13.5, 300.0, 8.5).movement_speed();
        let mut fast = spawn_mob(MobKind::Cow, 13.5, 300.0, 8.5);
        fast.add_effect(ActiveEffect {
            id: "minecraft:speed".into(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!((fast.movement_speed() - base * 1.2).abs() < 1e-5);
        let mut slow = spawn_mob(MobKind::Cow, 13.5, 300.0, 8.5);
        slow.add_effect(ActiveEffect {
            id: "minecraft:slowness".into(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!((slow.movement_speed() - base * 0.85).abs() < 1e-5);

        // Force / Faiblesse sur les dégâts de mêlée (`ATTACK_DAMAGE`).
        let mut strong = spawn_mob(MobKind::Cow, 13.5, 300.0, 8.5);
        strong.add_effect(ActiveEffect {
            id: "minecraft:strength".into(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!((strong.modified_attack_damage(2.0) - 5.0).abs() < 1e-5);
        let mut weak = spawn_mob(MobKind::Cow, 13.5, 300.0, 8.5);
        weak.add_effect(ActiveEffect {
            id: "minecraft:weakness".into(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(weak.modified_attack_damage(2.0), 0.0, "2 − 4 borné à 0");

        // Résistance I : −20 % (10 → 8 dégâts).
        let mut resistant = spawn_mob(MobKind::Cow, 14.5, 300.0, 8.5);
        resistant.ai.clear_goals();
        resistant.health = 10.0;
        resistant.add_effect(ActiveEffect {
            id: "minecraft:resistance".into(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!(resistant.hurt(10.0));
        assert!(
            (resistant.health - 2.0).abs() < 1e-4,
            "10 × 0,8 = 8 dégâts : {}",
            resistant.health
        );

        // Health Boost : +4 PV max, borné au retrait.
        let mut boosted = spawn_mob(MobKind::Cow, 15.5, 300.0, 8.5);
        boosted.ai.clear_goals();
        assert_eq!(boosted.max_health(), 10.0);
        boosted.add_effect(ActiveEffect {
            id: "minecraft:health_boost".into(),
            amplifier: 0,
            duration: 1,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert_eq!(boosted.max_health(), 14.0);
        boosted.heal(20.0);
        assert_eq!(boosted.health, 14.0);
        boosted.tick(&mut world, None);
        assert_eq!(boosted.max_health(), 10.0);
        assert_eq!(boosted.health, 10.0, "PV bornés au retrait");
    }

    /// `Blaze.BlazeAttackGoal` : armement 60 ticks puis salves de 4
    /// `SmallFireball` espacées de 6 ticks (premier tir au 61ᵉ tick).
    #[test]
    fn blaze_tire_des_petites_boules_de_feu() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let player = PlayerPhysics::new(Point3::new(6.5, 300.0, 8.5));
        let mut blaze = spawn_mob(MobKind::Blaze, 14.5, 300.0, 8.5);
        let mut charged = false;
        let mut fired = None;
        for tick in 1..=70 {
            blaze.tick_ctx(&mut world, Some(&player), false, 2);
            charged |= blaze.ai.blaze_charged;
            if let Some(p) = blaze.take_pending_projectile() {
                fired = Some((tick, p));
                break;
            }
        }
        assert!(charged, "drapeau `charged` posé après l'armement");
        let (tick, fireball) = fired.expect("SmallFireball après l'armement");
        assert_eq!(tick, 61, "60 ticks d'armement puis première salve");
        assert_eq!(fireball.kind, projectile::ProjectileKind::SmallFireball);
        assert_eq!(fireball.owner, projectile::ProjectileOwner::Mob);
        assert!(
            (fireball.fireball_power.magnitude() - 0.1).abs() < 1e-4,
            "power = direction × 0,1 : {:?}",
            fireball.fireball_power
        );
        let expected_y = 300.0 + blaze.height() * 0.5 + 0.5;
        assert!(
            (fireball.position.y - expected_y).abs() < 1e-4,
            "getY(0.5) + 0,5 : {}",
            fireball.position.y
        );
    }

    /// `GhastShootFireballGoal` : avertissement au 10ᵉ tick, `LargeFireball`
    /// (puissance 1) à 4 blocs devant au 20ᵉ, puis recharge de 40 ticks.
    #[test]
    fn ghast_charge_et_tire_une_grosse_boule_de_feu() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let player = PlayerPhysics::new(Point3::new(6.5, 300.0, 8.5));
        let mut ghast = spawn_mob(MobKind::Ghast, 14.5, 300.0, 8.5);
        let mut sounds = Vec::new();
        let mut fired = None;
        for tick in 1..=25 {
            ghast.tick_ctx(&mut world, Some(&player), false, 2);
            sounds.extend(ghast.take_pending_sounds());
            if let Some(p) = ghast.take_pending_projectile() {
                fired = Some((tick, p));
                break;
            }
        }
        assert_eq!(
            sounds,
            vec!["entity.ghast.warn", "entity.ghast.shoot"],
            "avertissement tick 10, tir tick 20"
        );
        let (tick, fireball) = fired.expect("LargeFireball au 20ᵉ tick");
        assert_eq!(tick, 20);
        assert_eq!(fireball.kind, projectile::ProjectileKind::Fireball);
        assert_eq!(fireball.owner, projectile::ProjectileOwner::Mob);
        assert_eq!(fireball.explosion_power, 1);
        assert_eq!(ghast.ai.ghast_charge, -40, "recharge 40 ticks");
        assert!(
            (fireball.fireball_power.magnitude() - 0.1).abs() < 1e-4
        );
        assert!(
            fireball.position.x < ghast.position.x,
            "tir vers le joueur (4 blocs devant) : {:?} vs {:?}",
            fireball.position,
            ghast.position
        );
        let expected_y = 300.0 + ghast.height() * 0.5 + 0.5;
        assert!(
            (fireball.position.y - expected_y).abs() < 0.5,
            "y = getY(0.5) + 0,5 (tolérance vol) : {}",
            fireball.position.y
        );
    }

    /// Absorption des mobs (`AbsoptionMobEffect`) : +4×(niveau+1), encaisse
    /// avant les PV, rafraîchissement sans recharge, montée de niveau,
    /// retrait/expiration à zéro.
    #[test]
    fn absorption_des_mobs() {
        let mut world = flat_world();
        let absorption = |amplifier, duration| ActiveEffect {
            id: crate::entity::health::ABSORPTION_EFFECT.into(),
            amplifier,
            duration,
            ambient: false,
            show_particles: true,
            show_icon: true,
        };
        let mut cow = spawn_mob(MobKind::Cow, 8.5, 300.0, 8.5);
        cow.ai.clear_goals();
        cow.health = 10.0;
        cow.add_effect(absorption(0, 100));
        assert_eq!(cow.absorption_amount(), 4.0);
        assert!(cow.hurt(5.0));
        assert_eq!(cow.absorption_amount(), 0.0);
        assert_eq!(cow.health, 9.0, "4 absorbés, 1 aux PV");
        // Rafraîchissement même niveau : aucun point rendu.
        cow.add_effect(absorption(0, 200));
        assert_eq!(cow.absorption_amount(), 0.0);
        // Niveau II : retire l'ancien (0) puis ajoute 8.
        cow.add_effect(absorption(1, 100));
        assert_eq!(cow.absorption_amount(), 8.0);
        cow.hurt(2.0);
        assert_eq!(cow.absorption_amount(), 6.0);
        assert_eq!(cow.health, 9.0);
        assert!(cow.remove_effect(crate::entity::health::ABSORPTION_EFFECT));
        assert_eq!(cow.absorption_amount(), 0.0);

        // Expiration par tick : l'absorption est retirée au même tick.
        let mut pig = spawn_mob(MobKind::Pig, 9.5, 300.0, 8.5);
        pig.ai.clear_goals();
        pig.add_effect(absorption(0, 1));
        assert_eq!(pig.absorption_amount(), 4.0);
        pig.tick(&mut world, None);
        assert_eq!(pig.absorption_amount(), 0.0);
        assert!(!pig.has_effect(crate::entity::health::ABSORPTION_EFFECT));
    }

    // ── Golem de neige (`SnowGolem.java`, `RangedAttackGoal.java`) ──────────

    /// `SnowGolem.registerGoals` : `RangedAttackGoal(1.25, 20, 10)` priorité 1
    /// + ciblage `NearestAttackableTargetGoal<Mob>` (`instanceof Enemy`,
    /// mustSee). Le golem vise le monstre `Enemy` le plus proche (creeper
    /// inclus), pas les créatures ni le joueur ; cadence de 20 ticks (premier
    /// tir au 21ᵉ tick), boule de neige non ramassable portant `owner_index`.
    #[test]
    fn snow_golem_cible_les_monstres_et_tire_toutes_les_20_ticks() {
        let mut world = flat_world();
        let mut rng = 0x1234_5678u32;
        let golem = Mob::new(MobKind::SnowGolem, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let creeper = Mob::new(MobKind::Creeper, Vector3::new(6.5, 300.0, 8.5), &mut rng);
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        let cow = Mob::new(MobKind::Cow, Vector3::new(5.5, 300.0, 8.5), &mut rng);
        let mut mobs = vec![golem, cow, creeper, zombie];
        crate::entity::ai::assign_snow_golem_targets(&mut mobs, &world);
        assert_eq!(mobs[0].ai.self_index, Some(0));
        assert_eq!(
            mobs[0].ai.snow_golem_target.map(|t| t.index),
            Some(2),
            "creeper (Enemy) à 2 blocs, pas la vache à 1 ni le zombie à 8"
        );
        assert!(
            (mobs[0].eye_position().y - mobs[0].position.y - 1.7).abs() < 1e-3,
            "eye height 1.7 : {}",
            mobs[0].eye_position().y - mobs[0].position.y
        );

        let mut fire_ticks = Vec::new();
        for tick in 1..=61 {
            let damage = mobs[0].tick_ctx(&mut world, None, false, 2);
            assert_eq!(damage, None, "le golem ne fait pas de mêlée");
            if let Some(p) = mobs[0].take_pending_projectile() {
                assert_eq!(p.kind, projectile::ProjectileKind::Snowball);
                assert_eq!(p.owner, projectile::ProjectileOwner::Mob);
                assert_eq!(p.pickup, projectile::Pickup::Disallowed);
                assert_eq!(p.owner_index, Some(0), "exclut le tireur, touche les mobs");
                assert!(p.velocity.x > 0.0, "tir vers le monstre (+X)");
                assert!(
                    (p.velocity.magnitude() - 1.6).abs() < 0.55,
                    "vitesse 1.6 (dispersion 12) : {:?}",
                    p.velocity
                );
                fire_ticks.push(tick);
            }
        }
        assert_eq!(
            fire_ticks,
            vec![21, 41, 61],
            "cadence 20 ticks, premier tir au 21ᵉ tick"
        );
        assert_eq!(mobs[0].ai.active, Some(Goal::RangedAttack));
        assert!(mobs[0].ai.ranged.engaged);
        let sounds = mobs[0].take_pending_sounds();
        assert_eq!(sounds.iter().filter(|s| **s == "entity.snow_golem.shoot").count(), 3);

        // `mustSee` : un mur entre le golem et le monstre empêche l'acquisition.
        let mut blocked = flat_world();
        for y in 300..=302 {
            blocked.set_block_world(5, y, 8, BLOCK_STONE);
            blocked.set_block_world(5, y, 9, BLOCK_STONE);
        }
        let mut rng = 5u32;
        let golem = Mob::new(MobKind::SnowGolem, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let mut mobs = vec![golem, zombie];
        crate::entity::ai::assign_snow_golem_targets(&mut mobs, &blocked);
        assert_eq!(
            mobs[0].ai.snow_golem_target, None,
            "mustSee : aucune cible derrière un mur"
        );
    }

    /// Le golem de neige ne cible **pas** le joueur (Vanilla :
    /// `NearestAttackableTargetGoal<Mob>` avec `instanceof Enemy`) : avec un
    /// joueur seul à portée, aucun tir. Sans ligne de vue au moment du tir,
    /// le tir est perdu (`RangedAttackGoal.tick` : `attackTime` reste 0 puis
    /// est réinitialisé au tick suivant par `attackTime < 0`).
    #[test]
    fn snow_golem_ignore_le_joueur_et_perd_le_tir_sans_ligne_de_vue() {
        let mut world = flat_world();
        let mut rng = 7u32;
        let mut golem = Mob::new(MobKind::SnowGolem, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = player_at(12.5, 300.0, 8.5);
        let mut mobs = vec![golem];
        crate::entity::ai::assign_snow_golem_targets(&mut mobs, &world);
        assert_eq!(mobs[0].ai.snow_golem_target, None);
        for _ in 0..40 {
            mobs[0].tick_ctx(&mut world, Some(&player), false, 2);
            assert!(mobs[0].take_pending_projectile().is_none(), "pas de cible joueur");
        }
        assert!(!mobs[0].ai.ranged.engaged);
        assert_ne!(mobs[0].ai.active, Some(Goal::RangedAttack));

        // Cible monstre acquise, puis mur posé juste avant le tir (tick 21).
        let mut world = flat_world();
        let mut rng = 9u32;
        let golem = Mob::new(MobKind::SnowGolem, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        let mut mobs = vec![golem, zombie];
        crate::entity::ai::assign_snow_golem_targets(&mut mobs, &world);
        assert!(mobs[0].ai.snow_golem_target.is_some());
        for _ in 0..20 {
            mobs[0].tick_ctx(&mut world, None, false, 2);
            assert!(mobs[0].take_pending_projectile().is_none());
        }
        assert_eq!(mobs[0].ai.ranged.attack_time, 1, "initial 20, décrémenté 19 fois");
        for y in 300..=302 {
            world.set_block_world(8, y, 8, BLOCK_STONE);
            world.set_block_world(8, y, 9, BLOCK_STONE);
        }
        mobs[0].tick_ctx(&mut world, None, false, 2);
        assert!(
            mobs[0].take_pending_projectile().is_none(),
            "attackTime == 0 sans LOS → tir perdu"
        );
        assert_eq!(mobs[0].ai.ranged.attack_time, 0);
        for y in 300..=302 {
            world.set_block_world(8, y, 8, BLOCK_AIR);
            world.set_block_world(8, y, 9, BLOCK_AIR);
        }
        mobs[0].tick_ctx(&mut world, None, false, 2);
        assert!(mobs[0].take_pending_projectile().is_none());
        assert_eq!(
            mobs[0].ai.ranged.attack_time, 20,
            "tick suivant : attackTime < 0 → floor(lerp(…, 20, 20)) = 20"
        );
    }

    /// Formules de `RangedAttackGoal.tick` (l. 87-93) avec des bornes
    /// distinctes : `attackTime` initial = `floor(lerp(d/r, min, max))` (non
    /// borné en haut) ; après tir = `floor(clamp(d/r, 0.1, 1) × (max − min) + min)`.
    #[test]
    fn ranged_attack_goal_intervalles_initiaux_et_cycle() {
        assert_eq!(Mob::ranged_initial_attack_time(0.0, 10.0, 10, 40), 10);
        assert_eq!(Mob::ranged_initial_attack_time(5.0, 10.0, 10, 40), 25);
        assert_eq!(Mob::ranged_initial_attack_time(15.0, 10.0, 10, 40), 55);
        assert_eq!(Mob::ranged_cycle_attack_time(0.0, 10.0, 10, 40), 13);
        assert_eq!(Mob::ranged_cycle_attack_time(5.0, 10.0, 10, 40), 25);
        assert_eq!(Mob::ranged_cycle_attack_time(15.0, 10.0, 10, 40), 40);
        // Cas portés (min == max) : 20 pour le golem, 40 pour le noyé.
        assert_eq!(Mob::ranged_initial_attack_time(8.0, 10.0, 20, 20), 20);
        assert_eq!(Mob::ranged_cycle_attack_time(3.0, 10.0, 20, 20), 20);
        assert_eq!(Mob::ranged_initial_attack_time(8.0, 10.0, 40, 40), 40);
        assert_eq!(Mob::ranged_cycle_attack_time(3.0, 10.0, 40, 40), 40);
    }

    // ── Noyé (`Drowned.java`) ───────────────────────────────────────────────

    /// `Drowned.populateDefaultEquipmentSlots` (l. 141-151) : 10 % de chance
    /// d'équipement, puis 10/16 trident sinon canne à pêche ;
    /// `Drowned.finalizeSpawn` (l. 87-90) : 3 % de nautile en main secondaire
    /// avec drop garanti (chance 2.0).
    #[test]
    fn noye_equipement_de_spawn() {
        assert!(crate::minecraft_data::init(), "données requises");
        let (mut tridents, mut rods, mut empty, mut shells) = (0u32, 0u32, 0u32, 0u32);
        for seed in 1..=4000u32 {
            let mut rng = seed.wrapping_mul(0x9E37_79B9) | 1;
            let mob = Mob::new(MobKind::Drowned, Vector3::new(0.5, 300.0, 0.5), &mut rng);
            let main = if mob.equipment.main_hand.stack.is_empty() {
                ""
            } else {
                crate::minecraft_data::item_name_by_id(
                    mob.equipment.main_hand.stack.id as u32,
                )
                .unwrap_or("")
            };
            match main {
                "trident" => tridents += 1,
                "fishing_rod" => rods += 1,
                "" => empty += 1,
                other => panic!("arme de noyé inattendue : {other}"),
            }
            if mob.equipment.main_hand.stack.is_empty() {
                assert_eq!(mob.equipment.hand_drop_chances[0], DEFAULT_EQUIPMENT_DROP_CHANCE);
            }
            let off = if mob.equipment.off_hand.stack.is_empty() {
                ""
            } else {
                crate::minecraft_data::item_name_by_id(
                    mob.equipment.off_hand.stack.id as u32,
                )
                .unwrap_or("")
            };
            if off == "nautilus_shell" {
                shells += 1;
                assert_eq!(mob.equipment.off_hand.drop_chance, 2.0, "setGuaranteedDrop");
                assert_eq!(mob.equipment.hand_drop_chances[1], 2.0);
            } else {
                assert_eq!(off, "");
                assert_eq!(mob.equipment.hand_drop_chances[1], DEFAULT_EQUIPMENT_DROP_CHANCE);
                assert_eq!(mob.equipment.off_hand.drop_chance, DEFAULT_EQUIPMENT_DROP_CHANCE);
            }
        }
        assert!(tridents > 100, "~6,25 % de tridents : {tridents}");
        assert!(rods > 40, "~3,75 % de cannes : {rods}");
        assert!(empty > 3000, "~90 % sans arme : {empty}");
        assert!(shells > 40, "~3 % de nautiles : {shells}");
    }

    /// `Drowned.addBehaviourGoals` : `DrownedTridentAttackGoal`
    /// (`RangedAttackGoal(1.0, 40, 10.0F)`, priorité 2, conditionné au trident
    /// en main) cohabite avec `DrownedAttackGoal` (`ZombieAttackGoal`,
    /// priorité 2). Avec trident : tir au 41ᵉ tick (cadence 40), jamais de
    /// mêlée même au contact ; sans trident (ou canne à pêche) : mêlée.
    #[test]
    fn noye_tire_au_trident_conditionne_et_melee_sinon() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Drowned, 8.5, 300.0, 8.5);
        mob.equipment.main_hand.stack = item_stack_by_name("trident", 1).unwrap();
        let player = player_at(10.5, 300.0, 8.5); // 2 blocs : aussi au contact de mêlée
        let mut fire_ticks = Vec::new();
        for tick in 1..=85 {
            let damage = mob.tick_ctx(&mut world, Some(&player), false, 2);
            assert_eq!(damage, None, "trident en main : pas de mêlée");
            if let Some(p) = mob.take_pending_projectile() {
                assert_eq!(p.kind, projectile::ProjectileKind::Trident);
                assert_eq!(p.owner, projectile::ProjectileOwner::Mob);
                assert_eq!(p.pickup, projectile::Pickup::Disallowed);
                assert_eq!(p.loyalty, 0);
                assert_eq!(p.impaling, 0);
                assert!(!p.channeling);
                assert!(p.velocity.x > 0.0, "trident vers le joueur (+X)");
                assert!(
                    (p.velocity.magnitude() - 1.6).abs() < 0.4,
                    "vitesse 1.6 (inaccuracy difficulté 2 = 6) : {:?}",
                    p.velocity
                );
                fire_ticks.push(tick);
            }
        }
        assert_eq!(fire_ticks, vec![41, 81], "cadence 40 ticks, premier tir au 41ᵉ");
        assert_eq!(mob.ai.active, Some(Goal::RangedAttack));
        assert!(mob.ai.ranged.engaged);
        assert!(mob.take_pending_sounds().contains(&"entity.drowned.shoot"));

        // Sans trident : la mêlée prend la main (2-3 dégâts au contact).
        let player = player_at(9.5, 300.0, 8.5); // 1 bloc : au contact
        mob.equipment.main_hand.stack = ItemStack::EMPTY;
        mob.equipment.main_hand.meta = None;
        mob.ai.ranged = RangedAttackState::default();
        let mut melee = None;
        for _ in 0..5 {
            if let Some(d) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                melee = Some(d);
                break;
            }
            assert!(mob.take_pending_projectile().is_none());
        }
        let dmg = melee.expect("mêlée sans trident");
        assert!((2.0..=3.0).contains(&dmg), "dégâts de mêlée 2-3 : {dmg}");
        assert_eq!(mob.ai.active, Some(Goal::MeleeAttack));
        assert!(!mob.ai.ranged.engaged);

        // Canne à pêche : pas un trident → également mêlée.
        mob.equipment.main_hand.stack = item_stack_by_name("fishing_rod", 1).unwrap();
        mob.ai.ranged = RangedAttackState::default();
        mob.ai.attack_cooldown = 0;
        let mut rod_melee = None;
        for _ in 0..5 {
            if let Some(d) = mob.tick_ctx(&mut world, Some(&player), false, 2) {
                rod_melee = Some(d);
                break;
            }
            assert!(mob.take_pending_projectile().is_none());
        }
        assert!(rod_melee.is_some(), "canne à pêche : mêlée");
    }

    // ── Socle GoalSelector V0 : cadence, flags, adjustedTickDelay ─────────

    /// Cadence `Mob.serverAiStep` (Mob.java:721-738) : un tick complet tous
    /// les 2 ticks selon la parité `(tick du monde + entity_id)`, et
    /// `tickRunningGoals(false)` aux ticks intermédiaires (seuls les buts
    /// `requiresUpdateEveryTick` tickent). Vérifie aussi que la parité est
    /// décalée par `entity_id`.
    #[test]
    fn cadence_1_tick_sur_2_parite_entity_id_et_requires_every_tick() {
        let mut world = flat_world();
        let mut rng = 0x1234_5678u32;
        // Deux vaches en panique (PanicGoal, MOVE, requiresUpdateEveryTick
        // = false) : seuls les ticks complets décrémentent `walk_timeout`.
        let mut slow = Mob::new(MobKind::Cow, Vector3::new(16.5, 300.0, 16.5), &mut rng);
        slow.ai.goal_selector.remove_all_goals(|g| *g != Goal::Panic);
        slow.ai.panic_ticks = PANIC_TICKS;
        slow.entity_id = 0;
        let mut other = Mob::new(MobKind::Cow, Vector3::new(16.5, 300.0, 16.5), &mut rng);
        other.ai.goal_selector.remove_all_goals(|g| *g != Goal::Panic);
        other.ai.panic_ticks = PANIC_TICKS;
        other.entity_id = 1;

        // Tick 1 (âge 1) : `tickCount > 1` est faux → tick complet pour les
        // deux, quel que soit l'id. Panic démarre et ticke dans le même tick.
        world.ticks.advance(); // now = 1
        slow.tick(&mut world, None);
        other.tick(&mut world, None);
        assert_eq!(slow.ai.active, Some(Goal::Panic));
        assert_eq!(other.ai.active, Some(Goal::Panic));
        let s1 = slow.ai.walk_timeout;
        let o1 = other.ai.walk_timeout;
        assert_eq!(s1, WANDER_TIMEOUT_TICKS - 1, "tick complet : Panic tické");

        // Tick 2 (now = 2) : id 0 → i = 2 pair (complet), id 1 → i = 3
        // impair et âge > 1 (partiel, Panic non requires → pas tické).
        world.ticks.advance(); // now = 2
        slow.tick(&mut world, None);
        other.tick(&mut world, None);
        assert_eq!(slow.ai.walk_timeout, s1 - 1, "id 0 : tick complet");
        assert_eq!(other.ai.walk_timeout, o1, "id 1 : tick partiel, Panic ignoré");

        // Tick 3 (now = 3) : parités inversées.
        world.ticks.advance(); // now = 3
        slow.tick(&mut world, None);
        other.tick(&mut world, None);
        assert_eq!(slow.ai.walk_timeout, s1 - 1, "id 0 : tick partiel");
        assert_eq!(other.ai.walk_timeout, o1 - 1, "id 1 : tick complet");

        // `SwellGoal` (requiresUpdateEveryTick = true) ticke aussi aux ticks
        // intermédiaires : mèche +1 chaque tick de monde.
        let mut cworld = flat_world();
        let mut creeper = spawn_mob(MobKind::Creeper, 8.5, 300.0, 8.5);
        creeper.ai.goal_selector.remove_all_goals(|g| *g != Goal::Swell);
        creeper.entity_id = 0;
        let player = player_at(10.0, 300.0, 8.5);
        cworld.ticks.advance(); // now = 1, âge = 1 → complet
        creeper.tick(&mut cworld, Some(&player));
        assert_eq!(creeper.ai.swell, 1, "Swell tické au tick de démarrage");
        cworld.ticks.advance(); // now = 2, pair → complet
        creeper.tick(&mut cworld, Some(&player));
        assert_eq!(creeper.ai.swell, 2);
        cworld.ticks.advance(); // now = 3, impair et âge 3 > 1 → partiel
        creeper.tick(&mut cworld, Some(&player));
        assert!(
            creeper.ai.goal_selector.is_running_goal(&Goal::Swell),
            "but toujours actif"
        );
        assert_eq!(
            creeper.ai.swell, 3,
            "tick partiel : Swell (requiresUpdateEveryTick) ticke quand même"
        );
    }

    /// `adjustedTickDelay` appliqué aux compteurs des buts (Goal.java:45-51) :
    /// EatBlock 40→20, LookAtPlayer 40+rand(40), RandomLookAround 20+rand(20),
    /// FollowParent 10→5, Breed 60→30.
    #[test]
    fn compteurs_adjusted_tick_delay_des_buts() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Sheep, 8.5, 300.0, 8.5);
        // `EatBlockGoal.start` : adustTickDelay(40) avec requires=false → 20.
        mob.goal_start(&world, Goal::EatBlock, None, false, &EntityView::default());
        assert_eq!(
            mob.ai.eat_ticks,
            ai::adjusted_tick_delay(
                Goal::EatBlock.requires_update_every_tick(),
                40
            )
        );
        assert_eq!(mob.ai.eat_ticks, 20);
        // `LookAtPlayerGoal.start` : adjustedTickDelay(40 + rand(40)) → 20..=40.
        for _ in 0..16 {
            mob.goal_start(&world, Goal::LookAtPlayer, None, false, &EntityView::default());
            assert!(
                (20..=40).contains(&mob.ai.look_at_time),
                "look_at_time={}",
                mob.ai.look_at_time
            );
            assert!(mob.ai.look_at_time <= ai::adjusted_tick_delay(false, 79));
        }
        // `RandomLookAroundGoal.start` : 20 + rand(20) et direction unitaire.
        for _ in 0..16 {
            mob.goal_start(&world, Goal::RandomLookAround, None, false, &EntityView::default());
            assert!((20..=39).contains(&mob.ai.look_ticks));
            assert!((mob.ai.look_dir.magnitude() - 1.0).abs() < 1e-4);
        }
        // `FollowParentGoal.tick` : timeToRecalcPath = adjustedTickDelay(10)=5.
        mob.ai.parent_pos = None;
        mob.goal_tick(
            &mut world,
            Goal::FollowParent,
            None,
            false,
            false,
            DEFAULT_DIFFICULTY,
            &EntityView::default(),
        );
        assert_eq!(mob.ai.follow_parent_recalc, ai::adjusted_tick_delay(false, 10));
        assert_eq!(mob.ai.follow_parent_recalc, 5);
        // `BreedGoal.tick` : loveTime avance par tick de but, seuil 30.
        mob.ai.mate_pos = Some(Vector3::new(9.5, 300.0, 8.5)); // < BREED_RANGE=3
        mob.in_love = 600;
        mob.baby = false;
        mob.ai.breed_love_time = 0;
        for _ in 0..29 {
            mob.goal_tick(&mut world, Goal::Breed, None, false, false, DEFAULT_DIFFICULTY, &EntityView::default());
        }
        assert_eq!(mob.ai.breed_love_time, 29);
        mob.goal_tick(&mut world, Goal::Breed, None, false, false, DEFAULT_DIFFICULTY, &EntityView::default());
        assert_eq!(
            mob.ai.breed_love_time,
            ai::adjusted_tick_delay(Goal::Breed.requires_update_every_tick(), 60)
        );
        assert_eq!(mob.ai.breed_love_time, 30);
    }

    /// `Mob.updateControlFlags` (Mob.java:341-347) : MOVE/LOOK désactivés
    /// pour un passager non-raider de Ravager (Ravager.java:80-87), JUMP =
    /// MOVE && pas bateau, TARGET pour Ravager ; réévalué tous les 5 ticks
    /// seulement.
    #[test]
    fn update_control_flags_tous_les_5_ticks() {
        let mut world = flat_world();
        let mut mob = spawn_mob(MobKind::Ravager, 8.5, 300.0, 8.5);
        mob.ai.ravager_rider = Some(1);
        mob.ai.ravager_rider_is_raider = false;
        mob.age_ticks = 4; // le tick passe à 5 → updateControlFlags
        mob.tick(&mut world, None);
        let disabled = mob.ai.goal_selector.disabled_flags;
        assert!(disabled.contains(ai::GoalFlags::MOVE));
        assert!(disabled.contains(ai::GoalFlags::LOOK));
        assert!(disabled.contains(ai::GoalFlags::JUMP));
        assert!(disabled.contains(ai::GoalFlags::TARGET));

        // Cavalier raider : drapeaux réactivés au multiple de 5 suivant.
        mob.ai.ravager_rider_is_raider = true;
        mob.age_ticks = 9; // → 10
        mob.tick(&mut world, None);
        assert_eq!(mob.ai.goal_selector.disabled_flags, ai::GoalFlags::NONE);

        // Hors multiple de 5, aucun changement (la désactivation posée reste).
        let mut cow = spawn_mob(MobKind::Cow, 8.5, 300.0, 8.5);
        cow.ai.goal_selector.disable_control_flag(ai::GoalFlags::MOVE);
        cow.age_ticks = 0; // le tick passe à 1
        cow.tick(&mut world, None);
        assert!(cow
            .ai
            .goal_selector
            .disabled_flags
            .contains(ai::GoalFlags::MOVE));
    }
    // ── V1 : `targetSelector` (`TargetingConditions` + buts de ciblage) ─────

    /// Graine dont le premier `rand_int(rng, 5)` vaut 0 (ou non nul).
    fn seed_intervalle5_zero(zero: bool) -> u32 {
        for s in 1..100_000u32 {
            let mut r = s;
            let v = crate::entity::rand_int(&mut r, 5);
            if (v == 0) == zero {
                return s;
            }
        }
        unreachable!("aucune graine trouvée")
    }

    fn view_capture(mobs: &[Mob], player: Option<&PlayerPhysics>, world: &World) -> EntityView {
        EntityView::capture(mobs, player, Some(world), DEFAULT_DIFFICULTY)
    }

    /// `TargetingConditions` + `NearestAttackableTargetGoal.findTarget` :
    /// entité de la classe la plus proche dans l'AABB
    /// `inflate(FOLLOW_RANGE, 4.0, FOLLOW_RANGE)`, et ligne de vue exigée à
    /// l'acquisition (`TargetingConditions` par défaut).
    #[test]
    fn nearest_attackable_cible_la_plus_proche_dans_l_aabb() {
        let mut world = flat_world();
        let mut rng = 77u32;
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let loin = Mob::new(MobKind::Villager, Vector3::new(20.5, 300.0, 8.5), &mut rng);
        let proche = Mob::new(MobKind::Villager, Vector3::new(14.5, 300.0, 8.5), &mut rng);
        let mut mobs = vec![zombie, loin, proche];
        let view = view_capture(&mobs, None, &world);
        let spec = NearestSpec::new(TargetClass::AbstractVillager).must_see(false);
        let found = mobs[0].target_find_nearest(&spec, &world, None, &view, DEFAULT_DIFFICULTY);
        assert_eq!(
            found,
            Some(EntityId::mob(mobs[2].uid)),
            "le villageois à 6 blocs, pas celui à 12"
        );
        // Hors `FOLLOW_RANGE` (35 pour le zombie) : ignoré.
        mobs[1].position = Vector3::new(46.5, 300.0, 8.5);
        mobs[2].position = Vector3::new(47.5, 300.0, 8.5);
        let view = view_capture(&mobs, None, &world);
        assert_eq!(
            mobs[0].target_find_nearest(&spec, &world, None, &view, DEFAULT_DIFFICULTY),
            None
        );
        // AABB verticale `inflate(range, 4.0, range)` : 6 blocs au-dessus.
        mobs[2].position = Vector3::new(14.5, 306.0, 8.5);
        let view = view_capture(&mobs, None, &world);
        assert_eq!(
            mobs[0].target_find_nearest(&spec, &world, None, &view, DEFAULT_DIFFICULTY),
            None
        );
        // Ligne de vue : un mur entre le zombie et le villageois bloque
        // l'acquisition (`mustSee` ne contrôle que la rétention).
        mobs[2].position = Vector3::new(14.5, 300.0, 8.5);
        for y in 300..=302 {
            for z in 0..16 {
                world.set_block_world(11, y, z, BLOCK_STONE);
            }
        }
        let view = view_capture(&mobs, None, &world);
        mobs[0].ai.sensing.tick();
        assert_eq!(
            mobs[0].target_find_nearest(&spec, &world, None, &view, DEFAULT_DIFFICULTY),
            None
        );
    }

    /// `NearestAttackableTargetGoal` : `randomInterval = reducedTickDelay(10)`
    /// = 5 (`nextInt(5) != 0` skip), acquisition du joueur, puis `FOLLOW_RANGE`
    /// et `stop()` → cible nulle.
    #[test]
    fn nearest_attackable_intervalle_reduced_10_et_stop() {
        assert_eq!(ai::reduced_tick_delay(10), 5);
        assert_eq!(ai::reduced_tick_delay(60), 30);
        assert_eq!(ai::reduced_tick_delay(300), 150);
        let mut world = flat_world();
        let player = player_at(10.5, 300.0, 8.5);
        // Graine où nextInt(5) != 0 : pas de cible ce tick.
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        mob.world_daytime = false;
        mob.ai.goal_selector.remove_all_goals(|_| true);
        mob.ai.target_rng = seed_intervalle5_zero(false);
        let view = view_capture(&[mob.clone()], Some(&player), &world);
        mob.tick_ctx_with_view(&mut world, Some(&player), false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mob.ai.target, None, "nextInt(5) != 0 → skip");
        // Graine où nextInt(5) == 0 : le joueur à 2 blocs est ciblé.
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        mob.world_daytime = false;
        mob.ai.goal_selector.remove_all_goals(|_| true);
        mob.ai.target_rng = seed_intervalle5_zero(true);
        let view = view_capture(&[mob.clone()], Some(&player), &world);
        mob.tick_ctx_with_view(&mut world, Some(&player), false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mob.ai.target, Some(EntityId::PLAYER));
        // Hors `FOLLOW_RANGE` (35) : le but en cours s'arrête → cible nulle.
        let loin = player_at(60.5, 300.0, 8.5);
        mob.ai.target_rng = seed_intervalle5_zero(false);
        let view = view_capture(&[mob.clone()], Some(&loin), &world);
        mob.tick_ctx_with_view(&mut world, Some(&loin), false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mob.ai.target, None, "stop() → setTarget(null)");
        // Cible à 40 > 35 : jamais acquise.
        let bon = player_at(48.5, 300.0, 8.5);
        mob.ai.target_rng = seed_intervalle5_zero(true);
        let view = view_capture(&[mob.clone()], Some(&bon), &world);
        mob.tick_ctx_with_view(&mut world, Some(&bon), false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mob.ai.target, None);
    }

    /// `TargetGoal.canContinueToUse` : `mustSee` et `unseenMemoryTicks`
    /// (60 → `reducedTickDelay` = 30 essais sans ligne de vue) ; raiders 300 →
    /// 150.
    #[test]
    fn must_see_unseen_memory_ticks_60_et_300() {
        let mut world = flat_world();
        let player = player_at(10.5, 300.0, 8.5);
        let mut mob = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        mob.world_daytime = false;
        mob.ai.goal_selector.remove_all_goals(|_| true);
        mob.ai.target_rng = seed_intervalle5_zero(true);
        let view = view_capture(&[mob.clone()], Some(&player), &world);
        mob.tick_ctx_with_view(&mut world, Some(&player), false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mob.ai.target, Some(EntityId::PLAYER));
        // Mur entre les yeux du zombie et du joueur : ligne de vue coupée.
        for y in 300..=302 {
            for z in 0..16 {
                world.set_block_world(9, y, z, BLOCK_STONE);
            }
        }
        let view = view_capture(&[mob.clone()], Some(&player), &world);
        let snap_player = view.player().unwrap().clone();
        mob.ai.sensing.tick();
        assert!(!mob.target_has_line_of_sight(&snap_player, &world));
        let mut stopped_at = None;
        for tick in 1..=80 {
            mob.ai.target_rng = seed_intervalle5_zero(false);
            let view = view_capture(&[mob.clone()], Some(&player), &world);
            mob.tick_ctx_with_view(
                &mut world,
                Some(&player),
                false,
                DEFAULT_DIFFICULTY,
                Some(&view),
            );
            if mob.ai.target.is_none() {
                stopped_at = Some(tick);
                break;
            }
        }
        // 30 checks `unseenTicks <= 30`, le 31e (> 30) fait échouer
        // `canContinueToUse` (ticks complets ici, horloge du monde à 0).
        assert_eq!(stopped_at, Some(31));
        // Évocateurs / illusionnistes : unseenMemoryTicks = 300 → 150 checks.
        let evoker = TargetGoal::new(
            ai::target_goals_for(MobKind::Evoker)
                .iter()
                .find(|s| matches!(s.kind, TargetGoalKind::Nearest(spec) if spec.class == TargetClass::Player))
                .map(|s| s.kind)
                .unwrap(),
        );
        assert_eq!(evoker.state.unseen_memory_ticks, 300);
        assert_eq!(ai::reduced_tick_delay(300), 150);
    }

    /// `HurtByTargetGoal` : horodatage `lastHurtByMobTimestamp` != timestamp,
    /// `RULE_UNIVERSAL_ANGER` coupe la riposte contre le joueur,
    /// `toIgnoreDamage` (Drowned), et `alertOthers` (AABB
    /// `inflate(FOLLOW_RANGE, 10, FOLLOW_RANGE)`, même classe, cible nulle,
    /// `toIgnoreAlert` : les ZombifiedPiglins ne sont pas alertés par les
    /// zombies).
    #[test]
    fn hurt_by_target_timestamp_ignore_et_alert_others() {
        let mut world = flat_world();
        let mut rng = 5u32;
        let mut a = Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let mut b = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        let mut c = Mob::new(
            MobKind::ZombifiedPiglin,
            Vector3::new(10.5, 300.0, 8.5),
            &mut rng,
        );
        a.world_daytime = false;
        b.world_daytime = false;
        c.world_daytime = false;
        for m in [&mut a, &mut b, &mut c] {
            m.ai.goal_selector.remove_all_goals(|_| true);
        }
        let player = player_at(10.5, 300.0, 12.5);
        a.age_ticks = 5;
        a.hurt_from_player(1.0);
        assert_eq!(a.ai.last_hurt_by_mob, Some(EntityId::PLAYER));
        assert_eq!(a.ai.last_hurt_by_mob_timestamp, 5);
        let mut mobs = vec![a, b, c];
        let view = view_capture(&mobs, Some(&player), &world);
        mobs[0].ai.target_rng = seed_intervalle5_zero(false);
        mobs[0].tick_ctx_with_view(
            &mut world,
            Some(&player),
            false,
            DEFAULT_DIFFICULTY,
            Some(&view),
        );
        assert_eq!(mobs[0].ai.target, Some(EntityId::PLAYER));
        let hurt_goal = mobs[0]
            .ai
            .target_selector
            .available
            .iter()
            .find(|w| matches!(w.get_goal().kind, TargetGoalKind::HurtBy(_)))
            .expect("HurtByTargetGoal dans la table du zombie");
        assert!(hurt_goal.is_running());
        assert_eq!(hurt_goal.get_goal().state.timestamp, 5);
        assert_eq!(hurt_goal.get_goal().state.unseen_memory_ticks, 300);
        let b_id = EntityId::mob(mobs[1].uid);
        let c_id = EntityId::mob(mobs[2].uid);
        assert!(mobs[0]
            .ai
            .pending_target_alerts
            .contains(&(b_id, TargetAlert::SetTarget(EntityId::PLAYER))));
        assert!(
            !mobs[0].ai.pending_target_alerts.iter().any(|(id, _)| *id == c_id),
            "toIgnoreAlert(ZombifiedPiglin)"
        );
        ai::apply_target_alerts(&mut mobs);
        assert_eq!(mobs[1].ai.target, Some(EntityId::PLAYER));
        assert_eq!(mobs[2].ai.target, None);

        // `toIgnoreDamage` : un noyé blessé par un noyé ne riposte pas.
        let mut rng = 9u32;
        let mut d1 = Mob::new(MobKind::Drowned, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let mut d2 = Mob::new(MobKind::Drowned, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        d1.world_daytime = false;
        d2.world_daytime = false;
        d1.ai.goal_selector.remove_all_goals(|_| true);
        d1.age_ticks = 5;
        let d2_id = EntityId::mob(d2.uid);
        assert!(d1.hurt_from_mob_entity(1.0, MobKind::Drowned, 1, d2_id));
        assert_eq!(d1.ai.last_hurt_by_mob, Some(d2_id));
        let mut mobs = vec![d1, d2];
        let view = view_capture(&mobs, None, &world);
        mobs[0].ai.target_rng = seed_intervalle5_zero(false);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        let hurt_running = mobs[0]
            .ai
            .target_selector
            .get_running_goals()
            .any(|w| matches!(w.get_goal().kind, TargetGoalKind::HurtBy(_)));
        assert!(!hurt_running, "Drowned ignore les dégâts des Drowned");

        // `RULE_UNIVERSAL_ANGER` : pas de HurtByTargetGoal contre le joueur.
        let mut z = spawn_mob(MobKind::Zombie, 8.5, 300.0, 8.5);
        z.world_daytime = false;
        z.ai.goal_selector.remove_all_goals(|_| true);
        z.ai.universal_anger = true;
        z.age_ticks = 5;
        z.hurt_from_player(1.0);
        let view = view_capture(&[z.clone()], Some(&player), &world);
        z.ai.target_rng = seed_intervalle5_zero(false);
        z.tick_ctx_with_view(&mut world, Some(&player), false, DEFAULT_DIFFICULTY, Some(&view));
        assert!(!z
            .ai
            .target_selector
            .get_running_goals()
            .any(|w| matches!(w.get_goal().kind, TargetGoalKind::HurtBy(_))));
    }

    /// `ResetUniversalAngerTargetGoal` : `RULE_UNIVERSAL_ANGER` +
    /// `wasHurtByPlayer` → `stopBeingAngry` du mob et alerte des mobs du même
    /// type à ≤ `FOLLOW_RANGE` (AABB `inflate(range, 10, range)`).
    #[test]
    fn reset_universal_anger_target_goal() {
        let mut world = flat_world();
        let mut rng = 11u32;
        let mut a = Mob::new(
            MobKind::ZombifiedPiglin,
            Vector3::new(8.5, 300.0, 8.5),
            &mut rng,
        );
        let mut b = Mob::new(
            MobKind::ZombifiedPiglin,
            Vector3::new(13.5, 300.0, 8.5),
            &mut rng,
        );
        a.world_daytime = false;
        b.world_daytime = false;
        a.ai.goal_selector.remove_all_goals(|_| true);
        a.ai.universal_anger = true;
        a.ai.anger_ticks = 100;
        b.ai.anger_ticks = 100;
        b.ai.target = Some(EntityId::PLAYER);
        a.age_ticks = 5;
        a.hurt_from_player(1.0);
        let mut mobs = vec![a, b];
        let b_id = EntityId::mob(mobs[1].uid);
        let player = player_at(10.5, 300.0, 8.5);
        let view = view_capture(&mobs, Some(&player), &world);
        mobs[0].ai.target_rng = seed_intervalle5_zero(false);
        mobs[0].tick_ctx_with_view(
            &mut world,
            Some(&player),
            false,
            DEFAULT_DIFFICULTY,
            Some(&view),
        );
        assert_eq!(mobs[0].ai.anger_ticks, 0, "stopBeingAngry");
        assert_eq!(mobs[0].ai.target, None);
        assert_eq!(mobs[0].ai.last_hurt_by_mob, None);
        assert!(mobs[0]
            .ai
            .pending_target_alerts
            .contains(&(b_id, TargetAlert::StopBeingAngry)));
        ai::apply_target_alerts(&mut mobs);
        assert_eq!(mobs[1].ai.anger_ticks, 0);
        assert_eq!(mobs[1].ai.target, None);
        // Sans la règle `universalAnger`, le but ne s'active pas.
        let mut c = spawn_mob(MobKind::ZombifiedPiglin, 8.5, 300.0, 8.5);
        c.world_daytime = false;
        c.ai.goal_selector.remove_all_goals(|_| true);
        c.age_ticks = 5;
        c.hurt_from_player(1.0);
        let before = c.ai.anger_ticks.max(1);
        c.ai.anger_ticks = before;
        let view = view_capture(&[c.clone()], Some(&player), &world);
        c.ai.target_rng = seed_intervalle5_zero(false);
        c.tick_ctx_with_view(&mut world, Some(&player), false, DEFAULT_DIFFICULTY, Some(&view));
        assert!(c.ai.anger_ticks > 0, "sans universalAnger : pas de reset");
    }

    /// `OwnerHurtByTargetGoal` / `OwnerHurtTargetGoal` : loup apprivoisé non
    /// assis, horodatage != timestamp du but, cible visible et attaquable
    /// (`wantsToAttack`), puis `stop` remet la cible à null.
    #[test]
    fn owner_hurt_by_et_owner_hurt_target() {
        let mut world = flat_world();
        let mut rng = 13u32;
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        let zombie_id = EntityId::mob(zombie.uid);
        let mut wolf = Mob::new(MobKind::Wolf, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        wolf.world_daytime = false;
        wolf.tame = true;
        wolf.sitting = false;
        wolf.ai.goal_selector.remove_all_goals(|_| true);
        wolf.ai.owner_last_hurt_by = Some((zombie_id, 7));
        let mut mobs = vec![wolf, zombie];
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mobs[0].ai.target, Some(zombie_id));

        // OwnerHurtTargetGoal.
        let mut rng = 17u32;
        let zombie2 = Mob::new(MobKind::Zombie, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        let zombie2_id = EntityId::mob(zombie2.uid);
        let mut wolf2 = Mob::new(MobKind::Wolf, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        wolf2.world_daytime = false;
        wolf2.tame = true;
        wolf2.sitting = false;
        wolf2.ai.goal_selector.remove_all_goals(|_| true);
        wolf2.ai.owner_last_hurt_mob = Some((zombie2_id, 9));
        let mut mobs = vec![wolf2, zombie2];
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mobs[0].ai.target, Some(zombie2_id));

        // Loup assis : aucun ciblage du propriétaire.
        let mut rng = 19u32;
        let zombie3 = Mob::new(MobKind::Zombie, Vector3::new(11.5, 300.0, 8.5), &mut rng);
        let zombie3_id = EntityId::mob(zombie3.uid);
        let mut dog = Mob::new(MobKind::Wolf, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        dog.world_daytime = false;
        dog.tame = true;
        dog.sitting = true;
        dog.ai.goal_selector.remove_all_goals(|_| true);
        dog.ai.owner_last_hurt_by = Some((zombie3_id, 7));
        let mut mobs = vec![dog, zombie3];
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mobs[0].ai.target, None, "loup assis");
    }

    /// `NonTameRandomTargetGoal` : un chat non apprivoisé cible le lapin le
    /// plus proche (intervalle 5), un chat apprivoisé non.
    #[test]
    fn non_tame_random_target_goal_chat() {
        let mut world = flat_world();
        let mut rng = 23u32;
        let rabbit = Mob::new(MobKind::Rabbit, Vector3::new(14.5, 300.0, 8.5), &mut rng);
        let rabbit_id = EntityId::mob(rabbit.uid);
        let mut cat = Mob::new(MobKind::Cat, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        cat.world_daytime = false;
        cat.ai.goal_selector.remove_all_goals(|_| true);
        cat.ai.target_rng = seed_intervalle5_zero(true);
        let mut mobs = vec![cat.clone(), rabbit.clone()];
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mobs[0].ai.target, Some(rabbit_id));
        // Apprivoisé : inactif.
        let mut tame_cat = cat;
        tame_cat.tame = true;
        tame_cat.ai.target = None;
        tame_cat.ai.target_rng = seed_intervalle5_zero(true);
        let mut mobs = vec![tame_cat, rabbit];
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        assert_eq!(mobs[0].ai.target, None);
    }

    /// `DefendVillageTargetGoal` : golem de fer, villageois à réputation
    /// ≤ -100 dans `inflate(10, 8, 10)`, joueur dans l'AABB et conditions
    /// (portée 64) → cible le joueur.
    #[test]
    fn defend_village_target_goal() {
        use crate::entity::ai::entity_view::{snapshot_mob, snapshot_player};
        let mut world = flat_world();
        let mut rng = 29u32;
        let player = player_at(10.5, 300.0, 8.5);
        let mut golem = Mob::new(MobKind::IronGolem, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        golem.world_daytime = false;
        golem.ai.goal_selector.remove_all_goals(|_| true);
        let villager = Mob::new(MobKind::Villager, Vector3::new(9.5, 300.0, 8.5), &mut rng);
        let mut villager_snap = snapshot_mob(&villager, Some(1), Some(&world));
        villager_snap.player_reputation = Some(-100);
        let player_snap = snapshot_player(&player);
        let golem_snap = snapshot_mob(&golem, None, Some(&world));
        let view = EntityView::new(
            vec![player_snap.clone(), golem_snap.clone(), villager_snap.clone()],
            DEFAULT_DIFFICULTY,
        );
        golem.tick_ctx_with_view(
            &mut world,
            Some(&player),
            false,
            DEFAULT_DIFFICULTY,
            Some(&view),
        );
        assert_eq!(golem.ai.target, Some(EntityId::PLAYER));
        // Réputation -50 : pas de cible.
        let mut neutral = villager_snap;
        neutral.player_reputation = Some(-50);
        let mut golem2 = Mob::new(MobKind::IronGolem, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        golem2.world_daytime = false;
        golem2.ai.goal_selector.remove_all_goals(|_| true);
        let view = EntityView::new(vec![player_snap, golem_snap, neutral], DEFAULT_DIFFICULTY);
        golem2.tick_ctx_with_view(
            &mut world,
            Some(&player),
            false,
            DEFAULT_DIFFICULTY,
            Some(&view),
        );
        assert_eq!(golem2.ai.target, None);
    }

    /// `AvoidEntityGoal` généralisé : le lapin évite un loup (cible mob,
    /// `AvoidEntityGoal<Wolf>` portée 10) en plus du joueur.
    #[test]
    fn avoid_entity_goal_generalise_evite_un_loup() {
        let mut world = flat_world();
        let mut rng = 31u32;
        let mut rabbit = Mob::new(MobKind::Rabbit, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let wolf = Mob::new(MobKind::Wolf, Vector3::new(16.5, 300.0, 8.5), &mut rng);
        rabbit.world_daytime = false;
        let mut mobs = vec![rabbit, wolf];
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, DEFAULT_DIFFICULTY, Some(&view));
        assert!(
            mobs[0].ai.walk_target.is_some(),
            "le lapin fuit le loup à 8 blocs (portée 10)"
        );
        assert!(mobs[0].ai.avoid_threat.is_some());
    }

    // ── Lama (`Llama.java` / `TraderLlama.java`) ────────────────────────────

    /// `Llama.RangedAttackGoal(1.25, 40, 20.0F)` priorité 3 +
    /// `LlamaHurtByTargetGoal` : le lama blessé par le joueur le prend pour
    /// cible, tire un `LlamaSpit` au 41ᵉ tick (cadence 40, premier tir après
    /// 40 ticks), joue `entity.llama.spit` pitch `1 + (rand−rand)×0.2`, pose
    /// `didSpit` ; le tick suivant, `LlamaHurtByTargetGoal.canContinueToUse`
    /// remet `didSpit` à faux et relâche la cible.
    #[test]
    fn llama_riposte_tire_un_crachat_puis_did_spit_relache_la_cible() {
        let mut world = flat_world();
        let player = player_at(12.5, 300.0, 8.5);
        let mut rng = 0x11AAu32;
        let mut llama =
            Mob::new(MobKind::Llama, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        llama.ai.last_hurt_by_mob = Some(EntityId::PLAYER);
        llama.ai.last_hurt_by_mob_timestamp = 1;
        let mut fired_ticks = Vec::new();
        let mut spit_pitch: Option<f32> = None;
        let mut saw_projectile = false;
        for tick in 1..=60 {
            llama.tick_ctx(&mut world, Some(&player), false, DEFAULT_DIFFICULTY);
            for sound in llama.take_sound_events() {
                if sound.name == "entity.llama.spit" {
                    assert_eq!(sound.volume, 1.0);
                    assert!(
                        (0.8..=1.2).contains(&sound.pitch),
                        "pitch 1+(rand−rand)×0.2 : {}",
                        sound.pitch
                    );
                    spit_pitch = Some(sound.pitch);
                }
            }
            if let Some(p) = llama.take_pending_projectile() {
                assert_eq!(p.kind, projectile::ProjectileKind::LlamaSpit);
                assert_eq!(p.owner, projectile::ProjectileOwner::Mob);
                assert_eq!(p.pickup, projectile::Pickup::Disallowed);
                assert!(p.velocity.x > 0.0, "tir vers le joueur à +X");
                assert!(
                    (1.0..=2.0).contains(&p.velocity.magnitude()),
                    "vitesse 1.5 (dispersion 10) : {:?}",
                    p.velocity
                );
                fired_ticks.push(tick);
                saw_projectile = true;
                assert_eq!(
                    llama.llama.as_ref().map(|l| l.did_spit),
                    Some(true),
                    "didSpit posé par spit()"
                );
            }
            if tick == 41 {
                assert_eq!(fired_ticks, vec![41], "tir unique au 41ᵉ tick");
                assert_eq!(llama.ai.active, Some(Goal::RangedAttack));
                assert_eq!(
                    llama.ai.ranged.attack_time, 40,
                    "cadence 40 ticks (min = max)"
                );
            }
            if tick == 42 {
                assert_eq!(
                    llama.ai.target, None,
                    "LlamaHurtByTargetGoal relâche la cible après le crachat"
                );
                assert_eq!(
                    llama.llama.as_ref().map(|l| l.did_spit),
                    Some(false),
                    "didSpit remis à faux par la riposte"
                );
                assert!(!llama.ai.goal_selector.is_running_goal(&Goal::RangedAttack));
                break;
            }
        }
        assert!(saw_projectile, "au moins un crachat");
        assert!(spit_pitch.is_some(), "son entity.llama.spit");
    }

    /// `Llama.LlamaAttackWolfGoal` : le `targetSelector` acquiert un loup non
    /// apprivoisé (T_LLAMA, follow 40 × 0.25 = 10 blocs), ignore un loup
    /// apprivoisé, et le lama lui crache dessus (projectile à `owner_index`
    /// du tireur, vitesse vers le loup).
    #[test]
    fn llama_cible_un_loup_non_apprivoise_et_lui_crache_dessus() {
        let mut world = flat_world();
        let mut rng = 0x22BBu32;
        let llama = Mob::new(MobKind::Llama, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let wolf = Mob::new(MobKind::Wolf, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let wolf_id = EntityId::mob(wolf.uid);
        let mut mobs = vec![llama, wolf];
        let mut projectile = None;
        for _ in 0..120 {
            let view = view_capture(&mobs, None, &world);
            mobs[0].tick_ctx_with_view(
                &mut world,
                None,
                false,
                DEFAULT_DIFFICULTY,
                Some(&view),
            );
            if let Some(p) = mobs[0].take_pending_projectile() {
                projectile = Some(p);
                break;
            }
        }
        assert_eq!(
            mobs[0].ai.target,
            Some(wolf_id),
            "le loup non apprivoisé le plus proche est ciblé"
        );
        let p = projectile.expect("crachat après acquisition de la cible");
        assert_eq!(p.kind, projectile::ProjectileKind::LlamaSpit);
        assert_eq!(p.owner_index, Some(0), "exclut le lama, peut toucher le loup");
        assert!(p.velocity.x > 0.0, "tir vers le loup à +X");
        // Loup apprivoisé : `UntamedWolf` l'exclut.
        let mut rng = 0x33CCu32;
        let llama = Mob::new(MobKind::Llama, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let mut wolf = Mob::new(MobKind::Wolf, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        wolf.tame = true;
        let mut mobs = vec![llama, wolf];
        for _ in 0..60 {
            let view = view_capture(&mobs, None, &world);
            mobs[0].tick_ctx_with_view(
                &mut world,
                None,
                false,
                DEFAULT_DIFFICULTY,
                Some(&view),
            );
        }
        assert_eq!(
            mobs[0].ai.target, None,
            "un loup apprivoisé n'est pas attaqué"
        );
    }

    // ── Shulker (`Shulker.java`) ────────────────────────────────────────────

    /// `ShulkerAttackGoal` : pic 100 au start, `attackTime` 20 puis cadence
    /// `20 + rand(10) × 10`, `lookAt`, projectile de shulker vers le joueur,
    /// son `entity.shulker.shoot` volume 2 / pitch `(rand−rand)×0.2+1`.
    #[test]
    fn shulker_attaque_le_joueur_tire_au_20e_tick_et_garde_sa_position() {
        let mut world = flat_world();
        let player = player_at(12.5, 300.0, 8.5);
        let mut rng = 0x44DDu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        // `LookAtPlayerGoal` priorité 1 (LOOK) bloquerait `ShulkerAttackGoal`
        // priorité 4 pendant sa durée : retiré pour un test déterministe de
        // la cadence (la table réelle le garde).
        shulker
            .ai
            .goal_selector
            .remove_all_goals(|g| *g == Goal::LookAtPlayer);
        shulker.ai.target = Some(EntityId::PLAYER);
        let start_pos = shulker.position;
        let mut sounds = Vec::new();
        let mut projectile = None;
        for tick in 1..=20 {
            shulker.tick_ctx(&mut world, Some(&player), false, DEFAULT_DIFFICULTY);
            sounds.extend(shulker.take_sound_events());
            if let Some(p) = shulker.take_pending_projectile() {
                assert_eq!(tick, 20, "tir au 20ᵉ tick (attackTime 20)");
                projectile = Some(p);
            }
            if tick == 1 {
                assert_eq!(
                    shulker.shulker.as_ref().unwrap().raw_peek,
                    100,
                    "setRawPeekAmount(100) au start"
                );
                assert_eq!(
                    shulker.shulker.as_ref().unwrap().attack_time,
                    19,
                    "attackTime 20 puis -- au tick"
                );
                assert!(sounds.iter().any(|s| s.name == "entity.shulker.open"));
            }
            if tick < 20 {
                assert!(shulker.take_pending_projectile().is_none());
            }
        }
        let p = projectile.expect("projectile de shulker");
        assert_eq!(p.kind, projectile::ProjectileKind::ShulkerBullet);
        assert_eq!(p.owner, projectile::ProjectileOwner::Mob);
        assert_eq!(p.pickup, projectile::Pickup::Disallowed);
        assert_eq!(p.position, Vector3::new(4.5, 300.5, 8.5));
        let shoot = sounds
            .iter()
            .find(|s| s.name == "entity.shulker.shoot")
            .expect("son entity.shulker.shoot");
        assert_eq!(shoot.volume, 2.0, "volume 2.0");
        assert!(
            (0.8..=1.2).contains(&shoot.pitch),
            "pitch (rand−rand)×0.2+1 : {}",
            shoot.pitch
        );
        let next = shulker.shulker.as_ref().unwrap().attack_time;
        assert!(
            (20..=110).contains(&next) && next % 10 == 0,
            "20 + rand(10)×20/2 : {next}"
        );
        assert_eq!(shulker.position, start_pos, "Shulker.getDeltaMovement = ZERO");
        assert!(
            shulker.shulker.as_ref().unwrap().look_target.is_some(),
            "lookAt cible"
        );
    }

    /// `d² ≥ 400` → `setTarget(null)` ; le but s'arrête au cleanup suivant et
    /// `ShulkerAttackGoal.stop` remet le pic à 0 (son `shulker.close`).
    /// En Peaceful (`difficulty == 0`), `canUse` est faux.
    #[test]
    fn shulker_abandonne_hors_portee_et_n_attaque_pas_en_paisible() {
        let mut world = flat_world();
        let mut rng = 0x55EEu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let far = player_at(29.5, 300.0, 8.5); // d² = 625 ≥ 400
        shulker.ai.target = Some(EntityId::PLAYER);
        shulker.tick_ctx(&mut world, Some(&far), false, DEFAULT_DIFFICULTY);
        assert_eq!(shulker.ai.target, None, "setTarget(null) si d² >= 400");
        assert!(shulker.take_pending_projectile().is_none());
        shulker.tick_ctx(&mut world, Some(&far), false, DEFAULT_DIFFICULTY);
        assert_eq!(shulker.shulker.as_ref().unwrap().raw_peek, 0);
        assert!(shulker
            .take_sound_events()
            .iter()
            .any(|s| s.name == "entity.shulker.close"));

        // Peaceful : cible présente mais aucun tir / but inactif.
        let mut rng = 0x66FFu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let near = player_at(12.5, 300.0, 8.5);
        shulker.ai.target = Some(EntityId::PLAYER);
        for _ in 0..25 {
            shulker.tick_ctx(&mut world, Some(&near), false, 0);
            assert!(shulker.take_pending_projectile().is_none());
        }
        assert!(!shulker
            .ai
            .goal_selector
            .is_running_goal(&Goal::ShulkerAttack));
        assert_eq!(shulker.shulker.as_ref().unwrap().raw_peek, 0);
    }

    /// `ShulkerPeekGoal` : sans cible, `nextInt(20) == 0` → pic 30 pendant
    /// `adjustedTickDelay(20×(1+rand(3)))` ticks puis retour au pic 0 et son
    /// `entity.shulker.close`.
    #[test]
    fn shulker_peek_goal_ouvre_a_30_puis_se_referme() {
        let mut world = flat_world();
        let mut rng = 0x77AAu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let mut saw_open_peek = false;
        let mut saw_open_sound = false;
        let mut saw_close_sound = false;
        for _ in 0..2000 {
            shulker.tick_ctx(&mut world, None, false, DEFAULT_DIFFICULTY);
            for s in shulker.take_sound_events() {
                if s.name == "entity.shulker.open" {
                    saw_open_sound = true;
                }
                if s.name == "entity.shulker.close" {
                    saw_close_sound = true;
                }
            }
            let peek = shulker.shulker.as_ref().unwrap().raw_peek;
            if peek == 30 {
                saw_open_peek = true;
            }
            if saw_open_peek && saw_close_sound {
                assert_eq!(peek, 0);
                break;
            }
        }
        assert!(saw_open_sound, "son entity.shulker.open");
        assert!(saw_open_peek, "pic 30");
        assert!(saw_close_sound, "son entity.shulker.close");
    }

    /// `Shulker.hurt` : projectile de shulker sur un shulker ouvert →
    /// `hitByShulkerBullet` : `teleportSomewhere` (son `entity.shulker.teleport`,
    /// pic remis à 0 via DATA_PEEK_ID brut) et clone à l'ancienne position
    /// (seul shulker → `f = (0−1)/5` → clone).
    #[test]
    fn shulker_blesse_par_bullet_se_teleporte_et_laisse_un_clone() {
        let mut world = flat_world();
        let mut found = false;
        for seed in 1..2000u32 {
            let mut rng = seed.wrapping_mul(0x9E37_79B9) | 1;
            let mut shulker = Mob::new(
                MobKind::Shulker,
                Vector3::new(8.5, 300.0, 8.5),
                &mut rng,
            );
            shulker.shulker.as_mut().unwrap().raw_peek = 100;
            shulker.ai.anger_ticks = 100; // pas de tirage de colère avant le rand(4)
            assert!(shulker.hurt_from_shulker_bullet(4.0));
            assert_eq!(shulker.health, 26.0);
            assert!(shulker.shulker.as_ref().unwrap().pending_hit_by_bullet);
            let old_pos = shulker.position;
            shulker.tick_ctx(&mut world, None, false, DEFAULT_DIFFICULTY);
            if shulker.position != old_pos {
                assert_eq!(
                    shulker.take_pending_shulker_clone(),
                    Some(old_pos),
                    "clone à l'ancienne position"
                );
                assert_eq!(
                    shulker.shulker.as_ref().unwrap().raw_peek, 0,
                    "pic remis à 0 par teleportSomewhere"
                );
                assert!(shulker
                    .take_sound_events()
                    .iter()
                    .any(|s| s.name == "entity.shulker.teleport"));
                found = true;
                break;
            }
        }
        assert!(found, "une graine doit teleporter le shulker dans le sol plat");
    }

    /// `Shulker.hurt` : sous 50 % de PV, `rand(4) == 0` → téléportation
    /// différée (`pending_teleport`), sans passer par la branche bullet.
    #[test]
    fn shulker_sous_la_moitie_des_pv_demande_une_teleportation() {
        let mut seed = 0u32;
        for s in 1..100_000u32 {
            let mut r = s;
            if rand_int(&mut r, 4) == 0 {
                seed = s;
                break;
            }
        }
        assert_ne!(seed, 0);
        let mut rng = 0x88BBu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        shulker.health = 10.0; // < 50 % de 30
        shulker.ai.anger_ticks = 100;
        shulker.rng = seed;
        assert!(shulker.hurt_from_projectile(1.0));
        assert_eq!(shulker.health, 9.0);
        assert!(
            shulker.shulker.as_ref().unwrap().pending_teleport,
            "rand(4) == 0 sous 50 % PV → teleportSomewhere"
        );
        // La blessure ordinaire ne pose pas la branche bullet.
        let mut rng2 = 0x99CCu32;
        let mut open =
            Mob::new(MobKind::Shulker, Vector3::new(8.5, 300.0, 8.5), &mut rng2);
        open.health = 20.0;
        open.shulker.as_mut().unwrap().raw_peek = 100;
        open.ai.anger_ticks = 100;
        assert!(open.hurt_from_projectile(1.0));
        assert!(!open.shulker.as_ref().unwrap().pending_teleport);
        assert!(!open.shulker.as_ref().unwrap().pending_hit_by_bullet);
    }

    /// `Shulker.hurt` (l. 396-400) : un shulker fermé (`rawPeek == 0`) ignore
    /// les flèches (`AbstractArrow`), un shulker ouvert les encaisse.
    #[test]
    fn shulker_ferme_ignore_les_fleches() {
        let mut rng = 0x99DDu32;
        let mut shulker =
            Mob::new(MobKind::Shulker, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        assert_eq!(shulker.shulker.as_ref().unwrap().raw_peek, 0);
        assert!(!shulker.hurt_from_arrow(5.0), "fermé : flèche ignorée");
        assert_eq!(shulker.health, 30.0);
        shulker.shulker.as_mut().unwrap().raw_peek = 30;
        assert!(shulker.hurt_from_arrow(5.0), "ouvert : flèche encaissée");
        assert_eq!(shulker.health, 25.0);
    }

    // ── Gardien / Gardien ancien (`Guardian.java`, `ElderGuardian.java`) ────

    /// Valeurs Vanilla des deux coups du rayon : `indirectMagic` 1,0
    /// (+2 Hard, +2 ancien) et `mobAttack` 6,0 / 8,0.
    #[test]
    fn gardien_valeurs_de_degats_vanilla() {
        assert_eq!(guardian_indirect_magic_damage(false, 1), 1.0);
        assert_eq!(guardian_indirect_magic_damage(false, 2), 1.0);
        assert_eq!(guardian_indirect_magic_damage(false, 3), 3.0);
        assert_eq!(guardian_indirect_magic_damage(true, 2), 3.0);
        assert_eq!(guardian_indirect_magic_damage(true, 3), 5.0);
        assert_eq!(guardian_mob_attack_damage(false), 6.0);
        assert_eq!(guardian_mob_attack_damage(true), 8.0);
    }

    /// `GuardianAttackGoal` (gardien normal, 80 ticks) : `attackTime = -10`
    /// au start → cible active + son `entity.guardian.attack` (pitch 0,7) au
    /// 10ᵉ tick, `clientSideAttackTime` monte 0..80, dégâts au 90ᵉ tick
    /// (net Vanilla 6,0), cible effacée ; le faisceau s'éteint au stop.
    #[test]
    fn gardien_rayon_duree_80_cible_active_et_degats() {
        let mut world = flat_world();
        let player = player_at(12.5, 300.0, 8.5);
        let mut rng = 0xAA11u32;
        let mut guardian =
            Mob::new(MobKind::Guardian, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        guardian.ai.target = Some(EntityId::PLAYER);
        let mut damage_ticks = Vec::new();
        let mut sound_pitch = None;
        for tick in 1..=92 {
            let dmg = guardian.tick_ctx(&mut world, Some(&player), false, 2);
            for s in guardian.take_sound_events() {
                if s.name == "entity.guardian.attack" {
                    assert_eq!(tick, 10, "event 21 au 10ᵉ tick (attackTime -10 → 0)");
                    sound_pitch = Some(s.pitch);
                }
            }
            if let Some(d) = dmg {
                damage_ticks.push((tick, d));
            }
            if tick == 10 {
                let st = guardian.guardian.as_ref().unwrap();
                assert_eq!(st.attack_time, 0);
                assert_eq!(st.active_target, Some(EntityId::PLAYER));
                assert_eq!(st.client_attack_time, 0);
            }
            if tick == 40 {
                assert_eq!(
                    guardian.guardian.as_ref().unwrap().client_attack_time,
                    30
                );
            }
            if tick == 90 {
                assert_eq!(
                    guardian.guardian.as_ref().unwrap().client_attack_time,
                    80
                );
                assert_eq!(guardian.ai.target, None, "setTarget(null) après le tir");
            }
            if tick == 91 {
                assert_eq!(
                    guardian.guardian.as_ref().unwrap().active_target, None,
                    "stop() efface la cible active du faisceau"
                );
            }
        }
        assert_eq!(damage_ticks, vec![(90, 6.0)], "net Vanilla 6,0 au 90ᵉ tick");
        assert_eq!(sound_pitch, Some(0.7));
        assert_eq!(guardian.guardian_attack_duration(), 80);
    }

    /// `ElderGuardian.getAttackDuration` = 60 ; cible à ≤ 3 blocs : un
    /// gardien normal s'arrête (`d² > 9` exigé en `canContinueToUse`), un
    /// ancien continue et frappe 8,0 (net Vanilla) ; `customServerAiStep` :
    /// `(tickCount + id) % 1200 == 0` → `DIG_SLOWDOWN` demandé à ≤ 50 blocs.
    #[test]
    fn gardien_ancien_duree_60_et_effet_du_cycle_1200() {
        let mut world = flat_world();
        let player = player_at(12.5, 300.0, 8.5);
        let mut rng = 0xBB22u32;
        let mut elder =
            Mob::new(MobKind::ElderGuardian, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        elder.ai.target = Some(EntityId::PLAYER);
        let mut damage_ticks = Vec::new();
        for tick in 1..=72 {
            let dmg = elder.tick_ctx(&mut world, Some(&player), false, 2);
            if let Some(d) = dmg {
                damage_ticks.push((tick, d));
            }
            if tick == 10 {
                assert_eq!(
                    elder.guardian.as_ref().unwrap().active_target,
                    Some(EntityId::PLAYER)
                );
            }
        }
        assert_eq!(elder.guardian_attack_duration(), 60);
        assert_eq!(damage_ticks, vec![(70, 8.0)], "durée 60 → 10 + 60 = 70");

        // Gardien normal à 2 blocs (d² = 4 ≤ 9) : canContinueToUse faux.
        let mut rng = 0xCC33u32;
        let mut guardian =
            Mob::new(MobKind::Guardian, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        let close = player_at(10.5, 300.0, 8.5); // d² = 4
        guardian.ai.target = Some(EntityId::PLAYER);
        for _ in 0..12 {
            guardian.tick_ctx(&mut world, Some(&close), false, 2);
        }
        assert!(
            !guardian
                .ai
                .goal_selector
                .is_running_goal(&Goal::GuardianAttack),
            "d² <= 9 : le gardien normal abandonne le rayon"
        );
        assert_eq!(guardian.guardian.as_ref().unwrap().active_target, None);
        // L'ancien ne tient pas compte de la distance (elder || …).
        let mut rng = 0xDD44u32;
        let mut elder2 =
            Mob::new(MobKind::ElderGuardian, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        elder2.ai.target = Some(EntityId::PLAYER);
        for _ in 0..12 {
            elder2.tick_ctx(&mut world, Some(&close), false, 2);
        }
        assert!(elder2
            .ai
            .goal_selector
            .is_running_goal(&Goal::GuardianAttack));
        assert_eq!(
            elder2.guardian.as_ref().unwrap().active_target,
            Some(EntityId::PLAYER)
        );

        // Effet du cycle 1200 : (tickCount + id) % 1200 == 0.
        let mut rng = 0xEE55u32;
        let mut elder_effect =
            Mob::new(MobKind::ElderGuardian, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        elder_effect.age_ticks = 1199;
        elder_effect.entity_id = 0;
        elder_effect.tick_ctx(&mut world, Some(&player), false, 2);
        assert!(
            elder_effect.take_pending_elder_guardian_curse(),
            "joueur à 8 blocs ≤ 50 au tick 1200"
        );
        // Hors rayon (60 blocs > 50).
        let far = player_at(64.5, 300.0, 8.5);
        elder_effect.age_ticks = 1199;
        elder_effect.tick_ctx(&mut world, Some(&far), false, 2);
        assert!(!elder_effect.take_pending_elder_guardian_curse());
        // Hors cycle : rien.
        elder_effect.age_ticks = 5;
        elder_effect.tick_ctx(&mut world, Some(&player), false, 2);
        assert!(!elder_effect.take_pending_elder_guardian_curse());
    }

    /// `GuardianAttackSelector` cible aussi un calmar/axolotl à `d² > 9` ; le
    /// rayon frappe la cible mob via `MobAttack` (net Vanilla 6,0, une seule
    /// passe faute de slice `mobs`).
    #[test]
    fn gardien_rayon_touche_un_calmar_cible_mob() {
        let mut world = flat_world();
        let mut rng = 0xEE66u32;
        let mut guardian =
            Mob::new(MobKind::Guardian, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let squid = Mob::new(MobKind::Squid, Vector3::new(9.5, 300.0, 8.5), &mut rng);
        let squid_id = EntityId::mob(squid.uid);
        let mut mobs = vec![guardian, squid];
        mobs[0].ai.target = Some(squid_id);
        let view = view_capture(&mobs, None, &world);
        for _ in 0..90 {
            mobs[0].tick_ctx_with_view(&mut world, None, false, 2, Some(&view));
        }
        let attack = mobs[0]
            .take_pending_mob_attack()
            .expect("coup du rayon sur le calmar");
        assert_eq!(attack.target, 1);
        assert_eq!(attack.damage, 6.0);
    }

    // ── Araignée des cavernes (`CaveSpider.java`) ───────────────────────────

    /// `CaveSpider.doHurtTarget` : Poison 7 s (Normal) / 15 s (Hard),
    /// amplificateur 0, aucun en Easy ; mêlée sur le joueur (pending) et sur
    /// une cible mob (`MobAttack.poison_ticks`).
    #[test]
    fn araignee_des_cavernes_empoisonne_selon_la_difficulte() {
        let mut world = flat_world();
        let player = player_at(8.5, 300.0, 8.5);
        for (difficulty, expected) in
            [(1, None), (2, Some(140)), (3, Some(300))]
        {
            let mut rng = 0x1010u32 + difficulty as u32;
            let mut spider = Mob::new(
                MobKind::CaveSpider,
                Vector3::new(7.7, 300.0, 8.5),
                &mut rng,
            );
            let dmg = spider.tick_ctx(&mut world, Some(&player), false, difficulty);
            assert!(dmg.unwrap_or(0.0) > 0.0, "coup de mêlée porté");
            assert_eq!(
                spider.take_pending_player_poison_ticks(),
                expected,
                "poison joueur difficulté {difficulty}"
            );
        }
        assert_eq!(cave_spider_poison_ticks(0), 0);
        assert_eq!(cave_spider_poison_ticks(1), 0);
        assert_eq!(cave_spider_poison_ticks(2), 140);
        assert_eq!(cave_spider_poison_ticks(3), 300);

        // Cible mob : `MobAttack.poison_ticks` renseigné.
        let mut rng = 0x2020u32;
        let spider = Mob::new(MobKind::CaveSpider, Vector3::new(6.5, 300.0, 8.5), &mut rng);
        let wolf = Mob::new(MobKind::Wolf, Vector3::new(7.3, 300.0, 8.5), &mut rng);
        let wolf_id = EntityId::mob(wolf.uid);
        let mut mobs = vec![spider, wolf];
        mobs[0].ai.target = Some(wolf_id);
        let view = view_capture(&mobs, None, &world);
        mobs[0].tick_ctx_with_view(&mut world, None, false, 2, Some(&view));
        let attack = mobs[0]
            .take_pending_mob_attack()
            .expect("coup sur le loup");
        assert_eq!(attack.poison_ticks, 140);
        assert_eq!(attack.target, 1);
    }

    // ── Golem de neige : fonte et traînée (`SnowGolem.aiStep`) ──────────────

    /// Biome `#snow_golem_melts` (Nether) : 1 dégât `onFire` par tick ;
    /// `mobGriefing` : 4 tentatives de couche de neige aux coins ±0,25 sur
    /// de l'air au-dessus d'une face pleine ; rien si `mobGriefing` est faux.
    #[test]
    fn golem_de_neige_fond_en_biome_chaud_et_pose_sa_trainee() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = World::with_seed_and_dimension(
            21,
            crate::world::gen::dimension::Dimension::Nether,
        );
        world.get_or_create_chunk(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                world.set_block_world(x, 100, z, BLOCK_STONE);
                world.set_block_world(x, 101, z, BLOCK_AIR);
                world.set_block_world(x, 102, z, BLOCK_AIR);
            }
        }
        let mut rng = 0x3030u32;
        let mut golem =
            Mob::new(MobKind::SnowGolem, Vector3::new(4.9, 101.0, 8.9), &mut rng);
        golem.ai.clear_goals();
        golem.mob_griefing = true;
        let hp = golem.health;
        golem.tick_ctx(&mut world, None, false, 2);
        assert_eq!(
            golem.health,
            hp - 1.0,
            "fonte SNOW_GOLEM_MELTS : 1 dégât par tick"
        );
        let snow = crate::minecraft_data::id_by_name("snow").unwrap();
        for (x, z) in [(4, 8), (5, 8), (4, 9), (5, 9)] {
            assert_eq!(
                world.get_block_world(x, 101, z),
                snow,
                "couche de neige posée en ({x},101,{z})"
            );
        }
    }

    /// `mobGriefing` faux : aucune neige posée.
    #[test]
    fn golem_de_neige_sans_mob_griefing_ne_pose_pas_de_neige() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut rng = 0x4040u32;
        let mut golem =
            Mob::new(MobKind::SnowGolem, Vector3::new(16.9, 300.0, 16.9), &mut rng);
        golem.ai.clear_goals();
        golem.mob_griefing = false;
        golem.world_daytime = false;
        for _ in 0..2 {
            golem.tick_ctx(&mut world, None, false, 2);
        }
        let snow = crate::minecraft_data::id_by_name("snow").unwrap();
        for x in 0..32 {
            for z in 0..32 {
                assert_ne!(
                    world.get_block_world(x, 300, z),
                    snow,
                    "aucune neige sans mobGriefing"
                );
            }
        }
    }

    // ── Vague IA V2 : le vol ───────────────────────────────────────────────

    /// `Attributes.FLYING_SPEED` par espèce : défaut 0.4 (`Attributes.java:11`,
    /// Bat/Ghast/Phantom/Vex non surchargés), Parrot 0.4 (Parrot.java:162),
    /// Bee 0.6 (Bee.java:526), Wither 0.6 (WitherBoss.java:462).
    #[test]
    fn vitesses_de_vol_vanilla_par_espece() {
        assert_eq!(MobKind::Bat.flying_speed(), 0.4);
        assert_eq!(MobKind::Parrot.flying_speed(), 0.4);
        assert_eq!(MobKind::Bee.flying_speed(), 0.6);
        assert_eq!(MobKind::Ghast.flying_speed(), 0.4);
        assert_eq!(MobKind::Phantom.flying_speed(), 0.4);
        assert_eq!(MobKind::Vex.flying_speed(), 0.4);
        assert_eq!(MobKind::Wither.flying_speed(), 0.6);
        let mut rng = 7u32;
        for kind in [
            MobKind::Bat,
            MobKind::Parrot,
            MobKind::Bee,
            MobKind::Ghast,
            MobKind::Phantom,
            MobKind::Vex,
            MobKind::Wither,
        ] {
            let mob = Mob::new(kind, Vector3::new(8.5, 305.0, 8.5), &mut rng);
            assert_eq!(mob.flying_speed(), kind.flying_speed(), "{kind:?}");
        }
        // Espèce terrestre : FlyingMoveControl non actif.
        let cow = Mob::new(MobKind::Cow, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        assert!(!cow.has_flying_move_control());
    }

    /// `FlyingMoveControl.tick` : `f1 = speedModifier × (onGround ?
    /// MOVEMENT_SPEED : FLYING_SPEED)` ; `MOVE_TO` pose `noGravity(true)` ;
    /// `hoversInPlace = true` (abeille) garde l'altitude à l'arrêt, `false`
    /// (perroquet, wither) retire `noGravity` et retombe.
    #[test]
    fn flying_move_control_vitesse_hover_et_chute() {
        let world = flat_world();
        let mut parrot = spawn_mob(MobKind::Parrot, 8.5, 305.0, 8.5);
        assert_eq!(parrot.flying_control.max_turn, 10);
        assert!(!parrot.flying_control.hovers_in_place);
        assert!(parrot.has_flying_move_control());
        let mut bee = spawn_mob(MobKind::Bee, 8.5, 305.0, 8.5);
        assert_eq!(bee.flying_control.max_turn, 20);
        assert!(bee.flying_control.hovers_in_place);
        let wither = spawn_mob(MobKind::Wither, 8.5, 305.0, 8.5);
        assert_eq!(wither.flying_control.max_turn, 10);
        assert!(!wither.flying_control.hovers_in_place);

        // En vol : 1.0 × FLYING_SPEED ; lacet vers +X (0° dans la convention
        // moteur), MOVE_TO consommé (WAIT) et noGravity(true).
        parrot.set_flight_wanted(Vector3::new(20.5, 305.0, 8.5), 1.0);
        parrot.yaw = 90.0;
        parrot.tick_flying_move_control();
        assert!(parrot.no_gravity, "setNoGravity(true) en MOVE_TO");
        assert!(!parrot.flying_control.move_to, "MOVE_TO → WAIT");
        assert_eq!(parrot.flying_control.speed, 0.4);
        assert_eq!(parrot.flying_control.zza, 0.4);
        assert!((parrot.yaw - 0.0).abs() < 1e-3, "rotlerp 90° vers +X : {}", parrot.yaw);

        bee.set_flight_wanted(Vector3::new(20.5, 305.0, 8.5), 1.0);
        bee.tick_flying_move_control();
        assert_eq!(bee.flying_control.speed, 0.6);
        assert!(bee.no_gravity);

        // Au sol : `speedModifier × MOVEMENT_SPEED`.
        let mut ground_bee = spawn_mob(MobKind::Bee, 8.5, 300.0, 8.5);
        ground_bee.on_ground = true;
        ground_bee.set_flight_wanted(Vector3::new(20.5, 300.0, 8.5), 1.25);
        ground_bee.tick_flying_move_control();
        assert!(
            (ground_bee.flying_control.speed - 1.25 * 0.3).abs() < 1e-6,
            "{}",
            ground_bee.flying_control.speed
        );

        // Abeille à l'arrêt (hoversInPlace = true) : altitude constante.
        bee.velocity = Vector3::new(0.0, 0.0, 0.0);
        bee.flying_control.move_to = false;
        let y0 = bee.position.y;
        for _ in 0..40 {
            bee.tick_flying_move_control();
            bee.apply_flying_control_physics(&world, false);
        }
        assert!(bee.no_gravity, "hoversInPlace ne remet pas noGravity à faux");
        assert!(
            (bee.position.y - y0).abs() < 1e-4,
            "altitude maintenue : {} vs {y0}",
            bee.position.y
        );
        assert_eq!(bee.velocity, Vector3::new(0.0, 0.0, 0.0));

        // Perroquet à l'arrêt (hoversInPlace = false) : gravité + amortissement
        // de chute `calculateFlapping` (`vy × 0.6`).
        let mut parrot_fall = spawn_mob(MobKind::Parrot, 8.5, 305.0, 8.5);
        let y0 = parrot_fall.position.y;
        for _ in 0..10 {
            parrot_fall.tick_flying_move_control();
            parrot_fall.apply_flying_control_physics(&world, false);
            parrot_fall.parrot_fall_drag();
        }
        assert!(!parrot_fall.no_gravity);
        assert!(
            parrot_fall.position.y < y0 - 0.5,
            "le perroquet retombe : {} vs {y0}",
            parrot_fall.position.y
        );

        // Wither en vol : 1.0 × 0.6.
        let mut wither = spawn_mob(MobKind::Wither, 8.5, 305.0, 8.5);
        wither.set_flight_wanted(Vector3::new(20.5, 305.0, 8.5), 1.0);
        wither.tick_flying_move_control();
        assert_eq!(wither.flying_control.speed, 0.6);
    }

    /// `FlyingMob.travel` (Ghast, Phantom) : aucune gravité, friction 0.91 sur
    /// les trois axes, aucun dégât de chute (`FlyingMob.checkFallDamage` vide).
    #[test]
    fn flying_mob_travel_sans_gravite_ni_degats_de_chute() {
        let world = flat_world();
        for kind in [MobKind::Ghast, MobKind::Phantom] {
            let mut mob = spawn_mob(kind, 16.5, 320.0, 16.5);
            assert!(mob.is_flying_mob());
            let hp = mob.health;
            mob.velocity = Vector3::new(0.0, -1.0, 0.0);
            mob.apply_flying_mob_travel(&world, false);
            // Déplacement avec la vitesse avant friction, puis scale 0.91.
            assert!(
                (mob.position.y - 319.0).abs() < 1e-3,
                "{kind:?} position y={}",
                mob.position.y
            );
            assert!(
                (mob.velocity.y + 0.91).abs() < 1e-5,
                "{kind:?} vy={} (pas de gravité 0.08)",
                mob.velocity.y
            );
            // Vitesse nulle : altitude strictement conservée.
            let mut stationary = spawn_mob(kind, 16.5, 320.0, 16.5);
            for _ in 0..40 {
                stationary.apply_flying_mob_travel(&world, false);
            }
            assert!(
                (stationary.position.y - 320.0).abs() < 1e-4,
                "{kind:?} chute en vol : {}",
                stationary.position.y
            );
            // Longue chute : aucun dégât.
            let mut falling = spawn_mob(kind, 16.5, 320.0, 16.5);
            for _ in 0..60 {
                falling.velocity.y = -0.5;
                falling.apply_flying_mob_travel(&world, false);
            }
            assert_eq!(falling.health, hp, "{kind:?} dégâts de chute");
        }
    }

    /// `PhantomMoveControl` (Phantom.java:373-409) : vitesse d'approche
    /// bornée par l'alignement du lacet, formule d'accélération/amortissement
    /// `v += (voulu - v) × 0.2`, `horizontalCollision` → demi-tour et
    /// `speed = 0.1`.
    #[test]
    fn phantom_move_control_acceleration_et_amortissement() {
        let mut phantom = spawn_mob(MobKind::Phantom, 8.5, 305.0, 8.5);
        let mut st = phantom.phantom.take().unwrap();
        phantom.yaw = 90.0; // perpendiculaire à la cible (+X) → désaligné
        st.speed = 0.1;
        st.move_target = Vector3::new(18.5, 305.0, 8.5);
        phantom.velocity = Vector3::new(0.0, 0.0, 0.0);
        phantom.phantom_move_control_tick(&mut st);
        assert!((phantom.yaw - 86.0).abs() < 1e-3, "yaw={}", phantom.yaw);
        assert!((st.speed - 0.125).abs() < 1e-4, "speed={}", st.speed);
        let before = phantom.velocity;
        assert!(before.magnitude() > 0.0 && before.magnitude() < st.speed);
        phantom.phantom_move_control_tick(&mut st);
        assert!(
            phantom.velocity.magnitude() > before.magnitude(),
            "accélération : {:?} → {:?}",
            before,
            phantom.velocity
        );

        // Amortissement : grande vitesse initiale ramenée vers la vitesse
        // voulue par `v + (voulu - v) * 0.2`.
        phantom.yaw = 0.0;
        phantom.velocity = Vector3::new(5.0, 0.0, 0.0);
        st.speed = 0.5;
        st.move_target = Vector3::new(
            phantom.position.x + 10.0,
            phantom.position.y,
            phantom.position.z,
        );
        phantom.phantom_move_control_tick(&mut st);
        let wanted_x = st.speed * phantom.yaw.to_radians().cos();
        let expected_x = 5.0 + (wanted_x - 5.0) * 0.2;
        assert!(
            (phantom.velocity.x - expected_x).abs() < 1e-4,
            "amortissement : {} vs {expected_x}",
            phantom.velocity.x
        );

        // Collision horizontale : demi-tour puis lacet approché à 4°/tick
        // de la cible, vitesse réinitialisée à 0.1 puis approchée de 0.2.
        phantom.horizontal_collision = true;
        st.speed = 1.5;
        phantom.yaw = 0.0;
        st.move_target = Vector3::new(18.5, 305.0, 8.5);
        phantom.phantom_move_control_tick(&mut st);
        assert!((phantom.yaw - 176.0).abs() < 1e-3, "yaw={}", phantom.yaw);
        assert!((st.speed - 0.125).abs() < 1e-4, "speed={}", st.speed);
    }

    /// `Bat` : repos accroché sous un plafond conducteur, réveil par le joueur
    /// à ≤ 4 blocs / plafond retiré / coup, vol vers `targetPosition` et NBT
    /// `BatFlags` (Bat.java:73-75, 100-165, 183-192).
    #[test]
    fn bat_repos_prise_de_vol_et_retour() {
        let mut world = flat_world();
        world.set_block_world(16, 303, 16, BLOCK_STONE);
        let mut bat = spawn_mob(MobKind::Bat, 16.5, 302.0, 16.5);
        assert!(bat.is_resting(), "repos initial côté serveur");
        bat.tick(&mut world, None);
        assert!(bat.is_resting(), "reste accrochée sous le plafond sans joueur");
        assert_eq!(bat.velocity, Vector3::new(0.0, 0.0, 0.0));
        let rest_y = 302.0f32.floor() + 1.0 - bat.height();
        assert!((bat.position.y - rest_y).abs() < 1e-4, "y={}", bat.position.y);

        // Prise de vol : joueur à ≤ 4 blocs (2 blocs ici).
        let player = player_at(18.5, 302.0, 16.5);
        bat.tick(&mut world, Some(&player));
        assert!(!bat.is_resting(), "réveillée par le joueur");
        // La cible est choisie au tick suivant (`customServerAiStep` branche vol).
        bat.tick(&mut world, Some(&player));
        assert!(bat.bat.and_then(|b| b.target_position).is_some());
        let start = bat.position;
        let mut moved = 0.0f32;
        for _ in 0..20 {
            bat.tick(&mut world, Some(&player));
            moved = moved.max((bat.position - start).magnitude());
        }
        assert!(moved > 0.05, "la chauve-souris doit voler : {moved}");
        assert_eq!(bat.health, 6.0);

        // Plafond retiré : réveil.
        world.set_block_world(16, 303, 16, BLOCK_AIR);
        let mut bat2 = spawn_mob(MobKind::Bat, 16.5, 302.0, 16.5);
        bat2.tick(&mut world, None);
        assert!(!bat2.is_resting(), "sans plafond conducteur : réveil");

        // Un coup la réveille (`Bat.hurt`).
        world.set_block_world(16, 303, 16, BLOCK_STONE);
        let mut bat3 = spawn_mob(MobKind::Bat, 16.5, 302.0, 16.5);
        bat3.hurt(1.0);
        assert!(!bat3.is_resting());

        // NBT `BatFlags` / `NoGravity`.
        let mut nbt = Tag::Compound(Vec::new());
        bat3.set_resting(true);
        bat3.write_goal_nbt(&mut nbt);
        assert_eq!(nbt.get("BatFlags").and_then(|t| t.as_i8()), Some(1));
        let mut loaded = spawn_mob(MobKind::Bat, 16.5, 302.0, 16.5);
        loaded.apply_goal_nbt(&nbt);
        assert!(loaded.is_resting());
    }

    /// `Vex` : `setNoGravity(true)`, amortissement sans gravité (× 0.98
    /// vertical, × 0.91 horizontal), accélération `speedModifier × 0.05`
    /// (0.25 × 0.05 en errance, 1.0 × 0.05 en charge) et taille d'arrêt
    /// moyenne de l'AABB (Vex.java:77-86, 293-315).
    #[test]
    fn vex_sans_gravite_acceleration_et_hover() {
        let world = flat_world();
        let mut vex = spawn_mob(MobKind::Vex, 8.5, 305.0, 8.5);
        {
            let st = vex.vex.as_mut().unwrap();
            st.limited_life = false;
            st.wanted = None;
        }
        // Graine dont `rand_int(4) != 0` : pas de `VexRandomMoveGoal` ce tick.
        let seed = (1..1000u32)
            .map(|i| i.wrapping_mul(0x9E37_79B9))
            .find(|s| {
                let mut r = *s;
                crate::entity::rand_int(&mut r, VEX_CHARGE_DELAY as u32) != 0
            })
            .unwrap();
        vex.rng = seed;
        vex.velocity = Vector3::new(0.0, 0.5, 0.0);
        vex.tick_vex(&world, None);
        assert!(vex.no_gravity, "noGravity(true) posé par Vex.tick");
        assert!(
            (vex.ai.desired.y - 0.5 * 0.98).abs() < 1e-5,
            "amortissement vertical 0.98 sans gravité : {}",
            vex.ai.desired.y
        );

        // Errance : `wanted_speed_modifier = 0.25` → Δv = 0.25 × 0.05.
        let mut vex = spawn_mob(MobKind::Vex, 8.5, 305.0, 8.5);
        {
            let st = vex.vex.as_mut().unwrap();
            st.limited_life = false;
            st.wanted = Some(Vector3::new(9.5, 305.0, 8.5));
            st.wanted_speed_modifier = VEX_RANDOM_FLY_SPEED_MODIFIER;
        }
        vex.rng = seed;
        vex.velocity = Vector3::new(0.0, 0.0, 0.0);
        vex.tick_vex(&world, None);
        assert!(
            (vex.ai.desired.x - VEX_RANDOM_FLY_ACCEL).abs() < 1e-5,
            "errance : {}",
            vex.ai.desired.x
        );

        // Charge : accélération 0.05.
        {
            let st = vex.vex.as_mut().unwrap();
            st.wanted = Some(Vector3::new(9.5, 305.0, 8.5));
            st.wanted_speed_modifier = 1.0;
        }
        vex.rng = seed;
        vex.velocity = Vector3::new(0.0, 0.0, 0.0);
        vex.tick_vex(&world, None);
        assert!(
            (vex.ai.desired.x - VEX_FLY_ACCEL).abs() < 1e-5,
            "charge : {}",
            vex.ai.desired.x
        );

        // À l'arrêt, vitesse nulle : l'altitude reste constante (pas de gravité).
        let mut hover = spawn_mob(MobKind::Vex, 8.5, 305.0, 8.5);
        hover.vex.as_mut().unwrap().limited_life = false;
        let y0 = hover.position.y;
        for _ in 0..30 {
            hover.rng = seed;
            hover.vex.as_mut().unwrap().wanted = None;
            hover.velocity = Vector3::new(0.0, 0.0, 0.0);
            let dmg = hover.tick_vex(&world, None);
            assert!(dmg.is_none());
            hover.apply_vex_flight();
        }
        assert!(hover.no_gravity);
        assert!((hover.position.y - y0).abs() < 1e-4, "altitude {}", hover.position.y);
    }

    /// Perroquet / Wither : vol effectif via `Mob::tick` (sélecteur +
    /// `FlyingWander`/`PanicGoal`) ; un perroquet en vol monte et se déplace,
    /// et sans destination le perroquet comme le wither retombent.
    #[test]
    fn perroquet_et_wither_vol_et_chute() {
        let mut world = flat_world();
        // Perroquet avec cible de vol manuelle via `FlyingPathNavigation`.
        let mut parrot = spawn_mob(MobKind::Parrot, 8.5, 305.0, 8.5);
        parrot.ai.clear_goals();
        parrot
            .fly_nav
            .move_to(Vector3::new(16.5, 308.0, 8.5), 1.0);
        for _ in 0..30 {
            parrot.tick(&mut world, None);
        }
        assert!(parrot.no_gravity, "MOVE_TO actif : noGravity(true)");
        assert!(
            parrot.position.x > 9.0 && parrot.position.y > 305.0,
            "vol vers (+8, +3) : {:?}",
            parrot.position
        );

        // Sans destination après arrêt du but : retombée (hoversInPlace false).
        parrot.fly_nav.stop();
        parrot.flying_control.move_to = false;
        parrot.velocity = Vector3::new(0.0, 0.0, 0.0);
        let y_before = parrot.position.y;
        for _ in 0..20 {
            parrot.tick(&mut world, None);
        }
        assert!(!parrot.no_gravity);
        assert!(
            parrot.position.y < y_before - 0.5,
            "le perroquet retombe : {} vs {y_before}",
            parrot.position.y
        );

        // Wither sans cible : gravité (hoversInPlace = false).
        let mut wither = spawn_mob(MobKind::Wither, 8.5, 305.0, 8.5);
        wither.ai.clear_goals();
        let y0 = wither.position.y;
        for _ in 0..20 {
            wither.tick(&mut world, None);
        }
        assert!(!wither.no_gravity);
        assert!(
            wither.position.y < y0 - 0.5,
            "le wither retombe sans destination : {} vs {y0}",
            wither.position.y
        );

        // Wither avec cible (joueur au-dessus) : `WitherBoss.aiStep` accélère
        // vers le haut et maintient la poursuite ; pas de gravité en vol.
        let mut wither = spawn_mob(MobKind::Wither, 8.5, 305.0, 8.5);
        wither.ai.clear_goals();
        let player = player_at(8.5, 315.0, 8.5);
        let mut max_y = wither.position.y;
        for _ in 0..20 {
            wither.tick(&mut world, Some(&player));
            max_y = max_y.max(wither.position.y);
        }
        assert!(max_y > 305.5, "le wither monte vers la cible : {max_y}");
    }

    /// Wither : `WitherBoss.aiStep` avant `super.aiStep()` — amortissement
    /// `vy × 0.6`, montée `0.3 - d0 × 0.6` sous la cible, approche horizontale
    /// `0.3` au-delà de 3 blocs, lacet sur la vitesse si `h² > 0.05`.
    #[test]
    fn wither_ai_step_poursuite_verticale_et_horizontale() {
        let mut wither = spawn_mob(MobKind::Wither, 8.5, 300.0, 8.5);
        let player = player_at(18.5, 310.0, 8.5);
        wither.velocity = Vector3::new(0.0, 0.2, 0.0);
        wither.tick_wither_ai_step(Some(&player));
        // d0 = 0.2*0.6 = 0.12 ; cible au-dessus → max(0,0.12) + 0.3 - 0.12*0.6.
        let expected_v = 0.12 + 0.3 - 0.12 * 0.6;
        assert!((wither.velocity.y - expected_v).abs() < 1e-5, "{}", wither.velocity.y);
        // dx = 10 > 3 : vx = 0 + 1*0.3 - 0 = 0.3 ; vy reste expected_v.
        assert!((wither.velocity.x - 0.3).abs() < 1e-5, "{}", wither.velocity.x);
        assert!(wither.velocity.x.powi(2) + wither.velocity.z.powi(2) > 0.05);
        assert!((wither.yaw - 0.0).abs() < 1e-3, "lacet vers +X : {}", wither.yaw);

        let bonus_ok = crate::entity::ai::goals_for(MobKind::Wither)
            .iter()
            .any(|s| s.priority == 5 && s.goal == Goal::FlyingWander);
        assert!(bonus_ok, "Wither : WaterAvoidingRandomFlyingGoal 5");
    }

}
