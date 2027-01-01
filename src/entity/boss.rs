// entity/boss.rs — Mécaniques **pures** des boss (Ender Dragon, Wither).
//
// Ce module ne dépend ni du rendu, ni de l'App, ni de `World` : il ne fait
// qu'avancer un modèle de boss tick par tick et remplir un `Vec<BossEvent>`.
// L'intégration (App) lit ces événements pour créer les projectiles, les
// explosions, les sons, les orbes d'XP, l'étoile du Nether (Wither) et l'œuf
// du dragon (Ender Dragon).
//
// ── Portage Vanilla 1.20.1 ────────────────────────────────────────────────────
// Ender Dragon :
//   · `EnderDragon.java` : PV 200, XP 12000 (première mise à mort) / 500
//     (suivantes), hitbox globale 16 × 8, dégâts de collision (tête/cou 10,
//     ailes 5) ;
//   · `hurt` : seuls un `Player` ou `#minecraft:is_explosion`
//     (`ALWAYS_HURTS_ENDER_DRAGONS`) réduisent les PV ; `onHurt` annule les
//     flèches directes uniquement dans les phases `AbstractDragonSittingPhase`
//     (`SittingFlaming`, `SittingScanning`, `SittingAttacking`) ;
//     `Landing` n'est pas assise, `Hovering.isSitting() == true` ;
//   · `DragonPhase` (`EnderDragonPhase`) : les 11 phases Vanilla avec leurs
//     ids exacts (`HoldingPattern=0, StrafePlayer=1, LandingApproach=2,
//     Landing=3, Takeoff=4, SittingFlaming=5, SittingScanning=6,
//     SittingAttacking=7, ChargingPlayer=8, Dying=9, Hovering=10`), `id()`,
//     `from_id()` (`getById`), `name()`, `is_sitting()`, `fly_speed()`
//     (`getFlySpeed`), `turn_speed_for()` (`getTurnSpeed`), `on_hurt()`,
//     `begin`/`end` appelés par `set_phase` ;
//   · transitions : `HoldingPattern` → `LandingApproach` (`nextInt(crystals +
//     3) == 0`) ou `StrafePlayer` (cible), `LandingApproach` → `Landing` →
//     `SittingScanning` ↔ `SittingAttacking` (41 ticks) ↔ `SittingFlaming`
//     (200 ticks, 1 nuage au tick 10, `flameCount` 4 cycles) → `Takeoff` /
//     `ChargingPlayer` (`scanningTime` > 25 / >= 100), `ChargingPlayer` →
//     `HoldingPattern` (`timeSinceCharge` > 10), `Takeoff` → `HoldingPattern`
//     (> 10 blocs du podium), `Hovering` (id 10, cible = position) ;
//   · vol : branche serveur de `EnderDragon.aiStep` (cible `getFlyTargetLocation`,
//     clamp vertical par `getFlySpeed`, virage `yRotA * getTurnSpeed`,
//     `moveRelative(0.06 …)` puis amortissement `(d5, 0.91, d5)` et ×0.8 si
//     `inWall`) ; re-dispatch de `doServerTick` de la nouvelle phase quand une
//     phase change pendant le tick ;
//   · graphe de nœuds `EnderDragon` : 24 nœuds autour du podium,
//     `findClosestNode`, A* `findPath` (`nodeAdjacency`, `reconstructPath`) ;
//   · `DragonStrafePlayerPhase` : charge 5 ticks, alignement < 10°, tir de
//     `DragonFireball` (origine devant la tête, direction normalisée,
//     puissance `AbstractHurtingProjectile` = 0.1), retour `HoldingPattern` ;
//   · `DragonChargePlayerPhase` : vitesse 3.0, récupération
//     `timeSinceCharge` > 10 ; `DragonHoverPhase` : vitesse 1.0 ;
//     `DragonLandingPhase` : vitesse 1.5, vitesse de virage dédiée ;
//   · durées : souffle 200 ticks, 4 cycles (tick 10 de chaque cycle), charge de
//     boule de feu 5 ticks, mort 200 ticks (`tickDeath` : orbes d'XP
//     fractionnés `floor(i × 0.08)` aux ticks 155..200 par 5 puis
//     `floor(i × 0.2)` au tick 200) ; décisions de `HoldingPattern`
//     (`crystalsAlive` = cristaux des piliers uniquement) et charge
//     `40 + rand(20)` côté Wither ;
//   · `EndDragonFight` : `scanState`, `findOrCreateDragon` (dragon recréé si
//     `dragonUUID == null` ou après 1200 ticks sans le voir), `tryRespawn`
//     par intersection AABB des 4 côtés du portail (tous les cristaux par
//     côté), `respawnDragon` (conversion du motif de portail en `end_stone`
//     puis podium inactif), `updateCrystalCount` par `getTopBoundingBox()`
//     des piliers, `setDragonKilled` (podium actif, passerelle, œuf sur
//     `getHeightmapPos(MOTION_BLOCKING)` calculé par l'App), `dragonEvent`
//     (`ServerBossEvent` rose `PROGRESS`, musique + brouillard) exposé via
//     [`BossBarState`] et les constantes `DRAGON_BOSS_BAR_*` ;
//   · `EndCrystal` : `time` initialisé dans `[0, 100000)`, feu posé au bloc
//     du cristal si le combat existe et que le bloc est de l'air (`tick`,
//     côté App) ;
//   · `EnderDragon.checkWalls` (côté App) : `mobGriefing` casse les blocs non
//     `dragon_immune` et non `dragon_transparent` (`levelEvent 2008` côté
//     client) ; les blocs `dragon_immune` restent et marquent `inWall` ;
//   · `AreaEffectCloud` (nuages d'effet, section dédiée plus bas) :
//     `DragonFireball.onHit` (rayon 3, 600 ticks, rayon final 7, HARM II) et
//     `DragonSittingFlamingPhase` (rayon 5, 200 ticks, `waitTime` 20, HARM I) ;
//     rayon, durée, `waitTime`, couleur et réapplication sont ceux de la
//     référence.
//
// Wither (`WitherBoss.java`) :
//   · PV 300, armure 4, XP 50, Nether Star à la mort, invulnérabilité de
//     naissance (220 ticks, `INVULNERABLE_TICKS`), explosion de naissance 7.0 ;
//   · soin de 10 PV tous les 10 ticks pendant l'invulnérabilité, puis 1 PV
//     toutes les 20 ticks ; crânes normaux/bleus (8 dégâts, Wither II 10 s en
//     difficulté normale) ; cooldown de tir 40 + rand(20) ;
//   · à ≤ 50 % des PV : « armure » Vanilla (`isPowered`) — les flèches ne
//     blessent plus, les crânes bleus sont tirés. Vanilla n'a pas d'enum de
//     phases : `WitherPhase` est une simplification locale.
//
// ── Écarts documentés (restants) ─────────────────────────────────────────────
//   · Aucun accès direct au monde depuis ce module : `checkWalls`, la pose du
//     feu sous les cristaux, la hauteur `MOTION_BLOCKING` de l'œuf, la
//     conversion `ClearExitPortal` et `scanState` sont appliqués par `App`
//     (`app/mobs.rs`) à partir des événements et de l'état de `DragonFight`.
//   · Phases (`D9`) : les 11 phases Vanilla, leurs transitions et leurs effets
//     serveur sont portés (enum `DragonPhase`, graphe de nœuds A*, vol de
//     `aiStep`, tir de boule de feu, souffle, scan, `onHurt` par phase).
//     Restent hors du modèle pur, sans monde :
//     - `getNearestPlayer(TargetingConditions)` : une seule cible fournie par
//       `BossContext.target` (l'App choisit le joueur le plus proche) ; la
//       ligne de vue (`hasLineOfSight`) est supposée dégagée ;
//     - `getHeightmapPos` / `Level` pour les nœuds et le podium : la hauteur
//       du podium est approximée par `perch.y` (niveau de la mer = 0) ; les
//       collisions horizontale/verticale sont toujours fausses (le dragon
//       Vanilla est `noPhysics`) ; `inWall` reste fourni par `checkWalls` ;
//     - `doClientTick` est émulé dans le même tick : particules `DRAGON_BREATH`
//       de `Landing` (8/tick) et `SittingFlaming` (8×6 aux ticks pairs < 10),
//       `onFlap` (`isFlapping` sur `oFlapTime`/`flapTime` → `DragonFlap`) et
//       rugissement d'ambiance aléatoire (`growlTime = 100`, `200 + rand(200)`)
//       hors phases assises ; le rugissement de `SittingAttacking` est
//       représenté par un `BossEvent::Sound` (`DragonGrowl`) par tick ;
//     - `DragonSittingFlamingPhase.end()` détruit son nuage : émis en
//       `BossEvent::DismissBreathCloud`, l'App retire du registre les nuages
//       marqués `breath_cloud` (`dismiss_dragon_breath_clouds`) ; les nuages de
//       `DragonFireball.onHit` restent intacts ;
//     - `DragonDeathPhase` : la phase `Dying` suit `doServerTick` (cible
//       bas-centre du podium fournie par `BossContext::podium`, repli `perch` ;
//       santé = 1 si distance² dans `[100, 22500]`, sinon 0) et le vol
//       `aiStep` vers cette cible (`fly_speed` 3.0) ; les collisions
//       horizontale/verticale sont supposées fausses (dragon `noPhysics`),
//       et `doClientTick` (`EXPLOSION_EMITTER` tous les 10 ticks de phase) est
//       couvert par l'émetteur de `tickDeath` 180..200 (pas de doublon) ;
//     - `DragonHoldingPatternPhase.onCrystalDestroyed` est déclenché par
//       `on_crystal_destroyed` ou par la baisse du nombre de cristaux vivants
//       observée au tick (`tick_crystal_loss`) ;
//     - `EnderDragon` créé par `new` démarre en `HoldingPattern` (comme
//       `EndDragonFight.createNewDragon`) ; un dragon sans combat Vanilla
//       resterait en `Hovering` (id 10, `set_phase(DragonPhase::Hovering)`).
//   · `ServerBossEvent` (`D10`) : l'état complet de la barre du dragon
//     (`BossBarState` : nom `entity.minecraft.ender_dragon`, couleur rose,
//     overlay `PROGRESS`, `darken_screen` = false, `play_boss_music` = true,
//     `create_world_fog` = true, `visible`, `progress`) et les constantes
//     `DRAGON_BOSS_BAR_*` sont exposés par `EnderDragon::boss_bar_state` /
//     `DragonFight::dragon_boss_bar` et consommés par `app::frame`
//     (`collect_hud_boss_bars`) ; le suivi `updatePlayers` sur 20 ticks
//     (ensemble persistant de joueurs dans 192 blocs de
//     `(origin.x, 128+origin.y, origin.z)`) reste à la charge de l'App
//     (`DragonFight` ne stocke pas la liste des joueurs).
//   · `respawnDragon` (`D3`) : `ClearExitPortal` convertit le motif du podium
//     localisé (le monde Vanilla scanne les chunks `-8..8` pour tous les
//     motifs) ; l'explosion des cristaux de respawn utilise
//     `ExplodeCrystal` (interaction BLOCK) au lieu de `NONE`.
//   · `scanState` (`D5`) : `hasActiveExitPortal()` est approché par un scan du
//     volume du podium (pas des chunks `-8..8`) ; le podium worldgen actif est
//     normalisé inactif sur un monde neuf, la preuve de mise à mort restant
//     l'œuf ou une passerelle (œuf + passerelle toujours posés par le combat
//     actuel). Pas de recherche de motif `exitPortalPattern` multi-positions.
//   · `checkWalls` (`D7`) : `levelEvent 2008` (particule cliente `EXPLOSION`)
//     n'est pas mis en file (pas de bus de level events) ; les tags sont
//     résolus par nom depuis les listes officielles 1.20.1.
//   · Cristaux : `time` est initialisé de façon déterministe depuis la graine
//     du combat (au lieu du RNG par entité) ; le feu utilise
//     `world::block::place_fire_at` (mêmes règles `BaseFireBlock.getState`
//     avec vérification de survie).
//   · `tickDeath` : `ParticleTypes.EXPLOSION_EMITTER` est émis via
//     `BossEvent::Particle` à chaque tick 180..=200 (décalages aléatoires
//     `(rand−0.5)×8`, `(rand−0.5)×4`, `(rand−0.5)×8`, `y+2`) et le dragon
//     monte de 0,1 bloc/tick (`move(SELF, (0, 0.1, 0))`) ; les tirages
//     visuels utilisent un flux `fx_rng` distinct pour ne pas décaler les
//     décisions de phase ; hors combat de l'End, `xp_reward` est fixé à 500
//     par l'App (Vanilla `dragonFight == null`).
//   · Wither : le compteur `destroy_blocks_ticks` (Vanilla `destroyBlocksTick
//     = 20`) émet désormais `BossEvent::DestroyBlocks { center }` à zéro
//     (`WitherBoss.customServerAiStep`) ; l'App applique la destruction 3×3×4
//     autour du centre sous `mobGriefing`, le tag `wither_immune` et le son
//     `entity.wither.break_block`. Les crânes du Wither (`BossEvent::
//     SpawnProjectile`) suivent `AbstractHurtingProjectile` côté App
//     (`app::mobs`) et explosent rayon 1.0 sur impact (`WitherSkull.onHit`,
//     destruction sous `mobGriefing`, résistance plafonnée 0.8 pour le crâne
//     bleu hors `wither_immune`) ; ce module reste sans monde.

use cgmath::{InnerSpace, Point3, Vector3};

use crate::physics::Aabb;

// ─────────────────────────────────────────────────────────────────────────────
// Constantes Vanilla
// ─────────────────────────────────────────────────────────────────────────────

/// `EnderDragon.createAttributes` : `MAX_HEALTH = 200`.
pub const DRAGON_MAX_HEALTH: f32 = 200.0;
/// `EntityType.ENDER_DRAGON` : largeur 16.
pub const DRAGON_WIDTH: f32 = 16.0;
/// `EntityType.ENDER_DRAGON` : hauteur 8.
pub const DRAGON_HEIGHT: f32 = 8.0;
/// Récompense d'XP de la première mise à mort (`EnderDragon.tickDeath`).
pub const DRAGON_XP: i32 = 12000;
/// `EnderDragon.tickDeath` : `i = 12000` si `!hasPreviouslyKilledDragon()`.
pub const DRAGON_FIRST_KILL_XP: i32 = DRAGON_XP;
/// `EnderDragon.tickDeath` : `i = 500` pour les dragons suivants.
pub const DRAGON_RESPAWN_XP: i32 = 500;
/// `EnderDragon.tickDeath` : disparition à 200 ticks.
pub const DRAGON_DEATH_TICKS: i32 = 200;
/// `DragonSittingFlamingPhase.FLAME_DURATION` : 200 ticks par cycle de souffle.
pub const DRAGON_FLAME_DURATION: i32 = 200;
/// Alias historique de [`DRAGON_FLAME_DURATION`].
pub const DRAGON_BREATH_TICKS: i32 = DRAGON_FLAME_DURATION;
/// Tick du nuage dans un cycle (`DragonSittingFlamingPhase` : `flameTicks == 10`).
pub const DRAGON_FLAME_WARMUP_TIME: i32 = 10;
/// Alias historique de [`DRAGON_FLAME_WARMUP_TIME`].
pub const DRAGON_BREATH_FIRST_TICK: i32 = DRAGON_FLAME_WARMUP_TIME;
/// `DragonSittingFlamingPhase.SITTING_FLAME_ATTACKS_COUNT` : 4 cycles de
/// souffle avant `Takeoff` (`flameCount >= 4`).
pub const DRAGON_FLAME_ATTACKS_COUNT: i32 = 4;
/// Alias historique de [`DRAGON_FLAME_ATTACKS_COUNT`].
pub const DRAGON_BREATH_CLOUDS: i32 = DRAGON_FLAME_ATTACKS_COUNT;
/// `DragonStrafePlayerPhase.FIREBALL_CHARGE_AMOUNT` : 5 ticks.
pub const DRAGON_FIREBALL_CHARGE: i32 = 5;
/// `AbstractHurtingProjectile` : `power = direction / |direction| * 0.1`
/// (`DragonFireball` tire avec `xPower/yPower/zPower` à 0.1).
pub const DRAGON_FIREBALL_POWER: f32 = 0.1;
/// `DragonSittingAttackingPhase.ROAR_DURATION` : 40 ticks (41 ticks de phase,
/// `attackingTicks++ >= 40`).
pub const DRAGON_ATTACKING_TICKS: i32 = 40;
/// `DragonChargePlayerPhase.CHARGE_RECOVERY_TIME` : 10 ticks.
pub const DRAGON_CHARGE_RECOVERY_TIME: i32 = 10;
/// `DragonSittingScanningPhase.SITTING_SCANNING_IDLE_TICKS` : 100 ticks.
pub const DRAGON_SCANNING_IDLE_TICKS: i32 = 100;
/// `DragonSittingScanningPhase.SITTING_ATTACK_VIEW_RANGE` : 20 blocs
/// (`scanTargeting`).
pub const DRAGON_SCANNING_ATTACK_RANGE: f32 = 20.0;
/// `DragonSittingScanningPhase.SITTING_ATTACK_Y_VIEW_RANGE` : 10 blocs.
pub const DRAGON_SCANNING_ATTACK_Y_RANGE: f32 = 10.0;
/// `DragonSittingScanningPhase.SITTING_CHARGE_VIEW_RANGE` : 150 blocs.
pub const DRAGON_SCANNING_CHARGE_RANGE: f32 = 150.0;
/// `DragonSittingScanningPhase` : durée de rotation avant `SittingAttacking`
/// (`scanningTime > 25`).
pub const DRAGON_SCANNING_ATTACK_TICKS: i32 = 25;
/// `AbstractDragonPhaseInstance.getFlySpeed` : 0.6.
pub const DRAGON_DEFAULT_FLY_SPEED: f32 = 0.6;
/// `DragonHoverPhase.getFlySpeed` : 1.0.
pub const DRAGON_HOVER_FLY_SPEED: f32 = 1.0;
/// `DragonLandingPhase.getFlySpeed` : 1.5.
pub const DRAGON_LANDING_FLY_SPEED: f32 = 1.5;
/// `DragonChargePlayerPhase.getFlySpeed` : 3.0.
pub const DRAGON_CHARGE_FLY_SPEED: f32 = 3.0;
/// `DragonDeathPhase.getFlySpeed` : 3.0.
pub const DRAGON_DYING_FLY_SPEED: f32 = 3.0;
/// `AbstractDragonPhaseInstance.getTurnSpeed` : facteur `0.7`.
pub const DRAGON_TURN_SPEED_FACTOR: f32 = 0.7;
/// `DragonTakeoffPhase` : retour `HoldingPattern` au-delà de 10 blocs du
/// podium (`!blockpos.closerToCenterThan(position, 10.0)`).
pub const DRAGON_TAKEOFF_DISTANCE: f32 = 10.0;
/// `EnderDragon.nodes` : nombre de nœuds du graphe de vol.
pub const DRAGON_NODE_COUNT: usize = 24;
/// `EnderDragon.findClosestNode` / `findPath` : nœuds internes commençant à
/// l'index 12 quand il n'y a pas de combat ou plus de cristal (`crystalsAlive == 0`).
pub const DRAGON_NODE_INNER_START: usize = 12;
/// `EnderDragon.findClosestNode` : niveau de la mer de l'End (`the_end`).
pub const DRAGON_END_SEA_LEVEL: i32 = 0;
/// `EnderDragon.nodeAdjacency` (24 masques de bits, référence 1.20.1).
pub const DRAGON_NODE_ADJACENCY: [u32; DRAGON_NODE_COUNT] = [
    6146, 8197, 8202, 16404, 32808, 32848, 65696, 131392, 131712, 263424, 526848, 525313,
    1581057, 3166214, 2138120, 6373424, 4358208, 12910976, 9044480, 9706496, 15216640, 13688832,
    11763712, 8257536,
];
/// `EndDragonFight.dragonEvent` : composant de nom (`Component.translatable`).
pub const DRAGON_BOSS_BAR_NAME: &str = "entity.minecraft.ender_dragon";
/// `EndDragonFight.dragonEvent` : `BossBarColor.PINK`.
pub const DRAGON_BOSS_BAR_COLOR: BossBarColor = BossBarColor::Pink;
/// `EndDragonFight.dragonEvent` : `BossBarOverlay.PROGRESS`.
pub const DRAGON_BOSS_BAR_OVERLAY: BossBarOverlay = BossBarOverlay::Progress;
/// `WitherBoss.bossEvent` : nom (`this.getDisplayName()`, clé de traduction
/// `entity.minecraft.wither`).
pub const WITHER_BOSS_BAR_NAME: &str = "entity.minecraft.wither";
/// `WitherBoss.bossEvent` : `BossBarColor.PURPLE`.
pub const WITHER_BOSS_BAR_COLOR: BossBarColor = BossBarColor::Purple;
/// `WitherBoss.bossEvent` : `BossBarOverlay.PROGRESS`.
pub const WITHER_BOSS_BAR_OVERLAY: BossBarOverlay = BossBarOverlay::Progress;
/// `BossEvent.darkenScreen` : valeur par défaut (`false`, jamais modifiée).
pub const DRAGON_BOSS_BAR_DARKEN_SCREEN: bool = false;
/// `EndDragonFight.dragonEvent` : `.setPlayBossMusic(true)`.
pub const DRAGON_BOSS_BAR_PLAY_BOSS_MUSIC: bool = true;
/// `EndDragonFight.dragonEvent` : `.setCreateWorldFog(true)`.
pub const DRAGON_BOSS_BAR_CREATE_WORLD_FOG: bool = true;
/// `EndDragonFight.validPlayer` : rayon de 192 blocs autour de
/// `(origin.x, 128 + origin.y, origin.z)`.
pub const DRAGON_BOSS_BAR_PLAYER_RANGE: f64 = 192.0;
/// `EndDragonFight.tick` : `updatePlayers()` toutes les 20 ticks.
pub const DRAGON_BOSS_BAR_PLAYER_SCAN_INTERVAL: i32 = 20;
/// `EndDragonFight.checkCrystals` : rayon de recherche du cristal le plus proche.
pub const DRAGON_CRYSTAL_RADIUS: f32 = 32.0;
/// `EnderDragon.checkCrystals` : soin tous les 10 ticks.
pub const DRAGON_CRYSTAL_HEAL_INTERVAL: i32 = 10;
/// Soin par tick de cristal (`setHealth(getHealth() + 1.0F)`).
pub const DRAGON_CRYSTAL_HEAL_AMOUNT: f32 = 1.0;
/// `EndDragonFight.MAX_TICKS_BEFORE_DRAGON_RESPAWN` : dragon recréé si absent.
pub const DRAGON_RESPAWN_TIMEOUT: i32 = 1200;
/// `EndDragonFight.TIME_BETWEEN_CRYSTAL_SCANS` : scan des cristaux.
pub const CRYSTAL_SCAN_INTERVAL: i32 = 100;
/// `EndDragonFight.TIME_BETWEEN_PLAYER_SCANS`.
pub const PLAYER_SCAN_INTERVAL: i32 = 20;
/// `EndDragonFight.GATEWAY_COUNT`.
pub const GATEWAY_COUNT: usize = 20;
/// `EndDragonFight.GATEWAY_DISTANCE`.
pub const GATEWAY_DISTANCE: f64 = 96.0;
/// `EndDragonFight.DRAGON_SPAWN_Y` (relatif à l'origine du combat).
pub const DRAGON_SPAWN_Y: i32 = 128;
/// `EndCrystal` : `EntityType.END_CRYSTAL` (`sized(2.0F, 2.0F)`).
pub const END_CRYSTAL_WIDTH: f32 = 2.0;
pub const END_CRYSTAL_HEIGHT: f32 = 2.0;
/// `EndCrystal.hurt` : explosion de puissance 6 (`ExplosionInteraction.BLOCK`).
pub const END_CRYSTAL_EXPLOSION_POWER: f32 = 6.0;
/// `EnderDragon.hurt` via `onCrystalDestroyed` : 10 dégâts à la tête.
pub const DRAGON_CRYSTAL_DESTROY_DAMAGE: f32 = 10.0;
/// `DragonRespawnAnimation.PREPARING_TO_SUMMON_PILLARS` : 100 ticks.
pub const RESPAWN_PREPARING_TICKS: i32 = 100;
/// `DragonRespawnAnimation.SUMMONING_PILLARS` : un pilier tous les 40 ticks.
pub const RESPAWN_PILLAR_INTERVAL: i32 = 40;
/// `DragonRespawnAnimation.SUMMONING_DRAGON` : 100 ticks.
pub const RESPAWN_SUMMON_TICKS: i32 = 100;
/// `EndDragonFight.setDragonKilled` : repli de hauteur de l'œuf au-dessus du
/// podium (Vanilla : `getHeightmapPos(MOTION_BLOCKING, podium)`, recalculé par
/// l'App ; vaut `origin_y + 4` sur le podium standard).
pub const DRAGON_EGG_HEIGHT: i32 = 4;
/// `EnderDragon.hurt` : tête = dégâts pleins.
pub const DRAGON_HEAD_DAMAGE: f32 = 10.0;
/// `EnderDragon.knockBack` : dégâts d'aile (toutes les 2 ticks minimum).
pub const DRAGON_WING_DAMAGE: f32 = 5.0;
/// Fraction de PV infligée en position assise avant de repartir.
pub const DRAGON_SITTING_DAMAGE_FRACTION: f32 = 0.25;
/// Anti-spam des dégâts de collision.
pub const DRAGON_COLLISION_COOLDOWN: i32 = 10;
/// Point de vol par défaut (centre de l'île de l'End).
pub const DRAGON_PORTAL_POSITION: [f32; 3] = [0.0, 100.0, 0.0];
/// Point d'atterrissage par défaut (sous le centre de vol).
pub const DRAGON_PERCH_POSITION: [f32; 3] = [0.0, 80.0, 0.0];

/// `WitherBoss.createAttributes` : `MAX_HEALTH = 300`.
pub const WITHER_MAX_HEALTH: f32 = 300.0;
/// `EntityType.WITHER` : largeur 0.9.
pub const WITHER_WIDTH: f32 = 0.9;
/// `EntityType.WITHER` : hauteur 3.5.
pub const WITHER_HEIGHT: f32 = 3.5;
/// `WitherBoss.INVULNERABLE_TICKS` (Vanilla : 220).
pub const WITHER_INVULNERABLE_TICKS: i32 = 220;
/// `customServerAiStep` : explosion de naissance de puissance 7.
pub const WITHER_SPAWN_EXPLOSION_POWER: f32 = 7.0;
/// `xpReward = 50`.
pub const WITHER_XP: i32 = 50;
/// `Attributes.ARMOR = 4`.
pub const WITHER_ARMOR: f32 = 4.0;
/// `WitherSkull.onHitEntity` : 8 dégâts.
pub const WITHER_SKULL_DAMAGE: f32 = 8.0;
/// `WitherBoss.RangedAttackGoal` : intervalle 40 ticks
/// (`new RangedAttackGoal(this, 1.0D, 40, 20.0F)`).
pub const WITHER_SKULL_COOLDOWN: i32 = 40;
/// `customServerAiStep` : soin de 1 PV toutes les 20 ticks.
pub const WITHER_HEAL_INTERVAL: i32 = 20;
/// `isPowered` : `health <= maxHealth / 2`.
pub const WITHER_ARMOR_HEALTH: f32 = WITHER_MAX_HEALTH / 2.0;
/// `destroyBlocksTick = 20` après un coup (le monde n'est pas muté ici).
pub const WITHER_DESTROY_BLOCKS_TICKS: i32 = 20;
/// Durée de l'effet Wither infligé par un crâne en difficulté normale :
/// 10 s (`WitherSkull.onHitEntity` : `20 * 10`).
pub const WITHER_DECAY_TICKS: i32 = 200;
/// Durée en difficulté **hard** (`WitherSkull.onHitEntity` : `20 * 40`).
pub const WITHER_DECAY_HARD_TICKS: i32 = 800;
/// Amplificateur de l'effet Wither (`new MobEffectInstance(WITHER, …, 1)`).
pub const WITHER_DECAY_AMPLIFIER: i32 = 1;
/// Vitesse de vol (blocs/tick).
pub const WITHER_FLY_SPEED: f32 = 0.2;
/// Rayon de poursuite (`TargetingConditions.range(20)`).
pub const WITHER_TARGET_RANGE: f32 = 20.0;
/// Portée maximale de tir (projectile) — `RangedAttackGoal` 20,0
/// (`new RangedAttackGoal(this, 1.0D, 40, 20.0F)`).
pub const WITHER_ATTACK_RANGE: f32 = 20.0;
/// Distance de confort de la phase `Flee`.
pub const WITHER_FLEE_DISTANCE: f32 = 12.0;

// ─────────────────────────────────────────────────────────────────────────────
// Types publics partagés
// ─────────────────────────────────────────────────────────────────────────────

/// Phase de l'Ender Dragon (`EnderDragonPhase`, 1.20.1).
///
/// L'ordre des variantes est l'ordre de création Vanilla : `id()` est
/// l'identifiant exact de `EnderDragonPhase.getId()` (0..=10).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DragonPhase {
    /// `HOLDING_PATTERN` (0) : tourne autour du podium en suivant le graphe.
    HoldingPattern = 0,
    /// `STRAFE_PLAYER` (1) : passe sur le joueur et tire une boule de feu.
    StrafePlayer = 1,
    /// `LANDING_APPROACH` (2) : approche du podium avant d'atterrir.
    LandingApproach = 2,
    /// `LANDING` (3) : descente vers le podium.
    Landing = 3,
    /// `TAKEOFF` (4) : remontée après le souffle / le scan.
    Takeoff = 4,
    /// `SITTING_FLAMING` (5) : souffle (nuage au tick 10, 200 ticks).
    SittingFlaming = 5,
    /// `SITTING_SCANNING` (6) : rotation de la tête vers le joueur.
    SittingScanning = 6,
    /// `SITTING_ATTACKING` (7) : rugissement avant le souffle.
    SittingAttacking = 7,
    /// `CHARGING_PLAYER` (8) : ruée vers le joueur (vitesse 3.0).
    ChargingPlayer = 8,
    /// `DYING` (9) : animation de mort (200 ticks).
    Dying = 9,
    /// `HOVERING` (10) : vol stationnaire sur place.
    Hovering = 10,
}

impl DragonPhase {
    /// Toutes les phases dans l'ordre des ids Vanilla.
    pub const ALL: [DragonPhase; 11] = [
        DragonPhase::HoldingPattern,
        DragonPhase::StrafePlayer,
        DragonPhase::LandingApproach,
        DragonPhase::Landing,
        DragonPhase::Takeoff,
        DragonPhase::SittingFlaming,
        DragonPhase::SittingScanning,
        DragonPhase::SittingAttacking,
        DragonPhase::ChargingPlayer,
        DragonPhase::Dying,
        DragonPhase::Hovering,
    ];

    // Alias de compatibilité avec l'ancien modèle condensé (API publique,
    // sauvegardes et `app::mobs`). Ils se résolvent vers la phase Vanilla
    // correspondante et restent utilisables en motif.
    #[allow(non_upper_case_globals)]
    pub const Hover: DragonPhase = DragonPhase::HoldingPattern;
    #[allow(non_upper_case_globals)]
    pub const Strafe: DragonPhase = DragonPhase::StrafePlayer;
    #[allow(non_upper_case_globals)]
    pub const FlyToPortal: DragonPhase = DragonPhase::LandingApproach;
    #[allow(non_upper_case_globals)]
    pub const BreathAttack: DragonPhase = DragonPhase::SittingFlaming;
    #[allow(non_upper_case_globals)]
    pub const Die: DragonPhase = DragonPhase::Dying;

    /// `EnderDragonPhase.getCount()`.
    pub fn count() -> usize {
        DragonPhase::ALL.len()
    }

    /// `EnderDragonPhase.getId()`.
    pub fn id(self) -> u8 {
        self as u8
    }

    /// `EnderDragonPhase.getById(int)` : hors bornes → `HOLDING_PATTERN`.
    pub fn from_id(id: u8) -> DragonPhase {
        DragonPhase::ALL
            .get(id as usize)
            .copied()
            .unwrap_or(DragonPhase::HoldingPattern)
    }

    /// Nom Vanilla (`EnderDragonPhase.toString()` : `HoldingPattern`, …,
    /// `Hover` pour `HOVERING`).
    pub fn name(self) -> &'static str {
        match self {
            DragonPhase::HoldingPattern => "HoldingPattern",
            DragonPhase::StrafePlayer => "StrafePlayer",
            DragonPhase::LandingApproach => "LandingApproach",
            DragonPhase::Landing => "Landing",
            DragonPhase::Takeoff => "Takeoff",
            DragonPhase::SittingFlaming => "SittingFlaming",
            DragonPhase::SittingScanning => "SittingScanning",
            DragonPhase::SittingAttacking => "SittingAttacking",
            DragonPhase::ChargingPlayer => "ChargingPlayer",
            DragonPhase::Dying => "Dying",
            DragonPhase::Hovering => "Hover",
        }
    }

    /// `DragonPhaseInstance.isSitting()` : `AbstractDragonSittingPhase`
    /// (`SittingFlaming`, `SittingScanning`, `SittingAttacking`) **et**
    /// `DragonHoverPhase.isSitting()` (`Hovering`). `Landing` n'est pas assise.
    pub fn is_sitting(self) -> bool {
        matches!(
            self,
            DragonPhase::SittingFlaming
                | DragonPhase::SittingScanning
                | DragonPhase::SittingAttacking
                | DragonPhase::Hovering
        )
    }

    /// `AbstractDragonSittingPhase.onHurt` : seules les sous-classes assises
    /// annulent les flèches directes (`Hovering` hérite d'`AbstractDragonPhaseInstance`).
    pub fn cancels_arrow_damage(self) -> bool {
        matches!(
            self,
            DragonPhase::SittingFlaming
                | DragonPhase::SittingScanning
                | DragonPhase::SittingAttacking
        )
    }

    /// Phase de mort (les dégâts sont ignorés).
    pub fn is_dying(self) -> bool {
        self == DragonPhase::Dying
    }

    /// `DragonPhaseInstance.getFlySpeed()`.
    pub fn fly_speed(self) -> f32 {
        match self {
            DragonPhase::Hovering => DRAGON_HOVER_FLY_SPEED,
            DragonPhase::Landing => DRAGON_LANDING_FLY_SPEED,
            DragonPhase::ChargingPlayer => DRAGON_CHARGE_FLY_SPEED,
            DragonPhase::Dying => DRAGON_DYING_FLY_SPEED,
            _ => DRAGON_DEFAULT_FLY_SPEED,
        }
    }

    /// `DragonPhaseInstance.getTurnSpeed()`.
    ///
    /// `horizontal_distance` est `deltaMovement.horizontalDistance()`. Défaut :
    /// `0.7 / min(h + 1, 40) / (h + 1)` ; `DragonLandingPhase` :
    /// `min(h + 1, 40) / (h + 1)`.
    pub fn turn_speed_for(self, horizontal_distance: f32) -> f32 {
        let f = horizontal_distance + 1.0;
        let f1 = f.min(40.0);
        match self {
            DragonPhase::Landing => f1 / f,
            _ => DRAGON_TURN_SPEED_FACTOR / f1 / f,
        }
    }

    /// `DragonPhaseInstance.onHurt(source, amount)` : flèche directe annulée
    /// dans les phases `AbstractDragonSittingPhase` (l'effet de bord
    /// `setSecondsOnFire(1)` sur la flèche n'est pas modélisé ici).
    pub fn on_hurt(self, source: DragonHurtSource, amount: f32) -> f32 {
        if self.cancels_arrow_damage()
            && matches!(source, DragonHurtSource::Arrow | DragonHurtSource::PlayerArrow)
        {
            0.0
        } else {
            amount
        }
    }
}

/// Phase du Wither (simplification locale, Vanilla n'a pas d'enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WitherPhase {
    /// Poursuite du joueur (≤ 20 blocs).
    Chase,
    /// Vol erratique autour du point d'apparition, sans cible proche.
    Hover,
    /// Phase d'armure (≤ 50 % PV) : recul + crânes bleus.
    Flee,
}

impl WitherPhase {
    /// Identifiant stable.
    pub fn id(self) -> u8 {
        match self {
            WitherPhase::Chase => 0,
            WitherPhase::Hover => 1,
            WitherPhase::Flee => 2,
        }
    }

    /// Nom lisible.
    pub fn name(self) -> &'static str {
        match self {
            WitherPhase::Chase => "Chase",
            WitherPhase::Hover => "Hover",
            WitherPhase::Flee => "Flee",
        }
    }
}

/// Phase d'un boss quelconque (événement `PhaseChanged`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossPhase {
    Dragon(DragonPhase),
    Wither(WitherPhase),
}

/// `BossEvent.BossBarColor` (couleur de la barre de boss).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossBarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

impl BossBarColor {
    /// `BossBarColor.getName()`.
    pub fn name(self) -> &'static str {
        match self {
            BossBarColor::Pink => "pink",
            BossBarColor::Blue => "blue",
            BossBarColor::Red => "red",
            BossBarColor::Green => "green",
            BossBarColor::Yellow => "yellow",
            BossBarColor::Purple => "purple",
            BossBarColor::White => "white",
        }
    }

    /// `BossBarColor.byName` : nom inconnu → `WHITE`.
    pub fn by_name(name: &str) -> Self {
        match name {
            "pink" => BossBarColor::Pink,
            "blue" => BossBarColor::Blue,
            "red" => BossBarColor::Red,
            "green" => BossBarColor::Green,
            "yellow" => BossBarColor::Yellow,
            "purple" => BossBarColor::Purple,
            _ => BossBarColor::White,
        }
    }

    /// `BossBarColor.ordinal()` (ligne dans `textures/gui/bars.png`).
    pub fn ordinal(self) -> u8 {
        match self {
            BossBarColor::Pink => 0,
            BossBarColor::Blue => 1,
            BossBarColor::Red => 2,
            BossBarColor::Green => 3,
            BossBarColor::Yellow => 4,
            BossBarColor::Purple => 5,
            BossBarColor::White => 6,
        }
    }

    /// `BossBarColor.getFormatting()` (`ChatFormatting` de la couleur).
    pub fn formatting(self) -> &'static str {
        match self {
            BossBarColor::Pink => "red",
            BossBarColor::Blue => "blue",
            BossBarColor::Red => "dark_red",
            BossBarColor::Green => "green",
            BossBarColor::Yellow => "yellow",
            BossBarColor::Purple => "dark_blue",
            BossBarColor::White => "white",
        }
    }

    /// Toutes les couleurs dans l'ordre des `ordinal()` Vanilla.
    pub const ALL: [BossBarColor; 7] = [
        BossBarColor::Pink,
        BossBarColor::Blue,
        BossBarColor::Red,
        BossBarColor::Green,
        BossBarColor::Yellow,
        BossBarColor::Purple,
        BossBarColor::White,
    ];
}

/// `BossEvent.BossBarOverlay` (motif de la barre).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossBarOverlay {
    Progress,
    Notched6,
    Notched10,
    Notched12,
    Notched20,
}

impl BossBarOverlay {
    /// `BossBarOverlay.getName()`.
    pub fn name(self) -> &'static str {
        match self {
            BossBarOverlay::Progress => "progress",
            BossBarOverlay::Notched6 => "notched_6",
            BossBarOverlay::Notched10 => "notched_10",
            BossBarOverlay::Notched12 => "notched_12",
            BossBarOverlay::Notched20 => "notched_20",
        }
    }

    /// `BossBarOverlay.byName` : nom inconnu → `PROGRESS`.
    pub fn by_name(name: &str) -> Self {
        match name {
            "notched_6" => BossBarOverlay::Notched6,
            "notched_10" => BossBarOverlay::Notched10,
            "notched_12" => BossBarOverlay::Notched12,
            "notched_20" => BossBarOverlay::Notched20,
            _ => BossBarOverlay::Progress,
        }
    }

    /// `BossBarOverlay.ordinal()`.
    pub fn ordinal(self) -> u8 {
        match self {
            BossBarOverlay::Progress => 0,
            BossBarOverlay::Notched6 => 1,
            BossBarOverlay::Notched10 => 2,
            BossBarOverlay::Notched12 => 3,
            BossBarOverlay::Notched20 => 4,
        }
    }

    /// Nombre de segments du motif (`None` pour `PROGRESS` sans découpes).
    pub fn notches(self) -> Option<u8> {
        match self {
            BossBarOverlay::Progress => None,
            BossBarOverlay::Notched6 => Some(6),
            BossBarOverlay::Notched10 => Some(10),
            BossBarOverlay::Notched12 => Some(12),
            BossBarOverlay::Notched20 => Some(20),
        }
    }

    /// Tous les styles dans l'ordre des `ordinal()` Vanilla.
    pub const ALL: [BossBarOverlay; 5] = [
        BossBarOverlay::Progress,
        BossBarOverlay::Notched6,
        BossBarOverlay::Notched10,
        BossBarOverlay::Notched12,
        BossBarOverlay::Notched20,
    ];
}

/// État complet d'un `ServerBossEvent` (`BossEvent.java` / `EndDragonFight.dragonEvent`).
///
/// Exposé pour que l'App/HUD rende la barre du dragon sans dupliquer les
/// constantes Vanilla : rose, overlay `PROGRESS`, `darken_screen = false`,
/// musique de boss et brouillard de monde actifs.
#[derive(Debug, Clone, PartialEq)]
pub struct BossBarState {
    pub name: String,
    pub progress: f32,
    pub color: BossBarColor,
    pub overlay: BossBarOverlay,
    pub darken_screen: bool,
    pub play_boss_music: bool,
    pub create_world_fog: bool,
    pub visible: bool,
}

impl BossBarState {
    /// `EndDragonFight.dragonEvent` : `new ServerBossEvent(
    /// Component.translatable("entity.minecraft.ender_dragon"),
    /// BossBarColor.PINK, BossBarOverlay.PROGRESS)
    /// .setPlayBossMusic(true).setCreateWorldFog(true)`.
    pub fn ender_dragon(progress: f32, visible: bool) -> Self {
        Self {
            name: DRAGON_BOSS_BAR_NAME.to_string(),
            progress,
            color: DRAGON_BOSS_BAR_COLOR,
            overlay: DRAGON_BOSS_BAR_OVERLAY,
            darken_screen: DRAGON_BOSS_BAR_DARKEN_SCREEN,
            play_boss_music: DRAGON_BOSS_BAR_PLAY_BOSS_MUSIC,
            create_world_fog: DRAGON_BOSS_BAR_CREATE_WORLD_FOG,
            visible,
        }
    }

    /// `WitherBoss.bossEvent` : violet, `PROGRESS`, `setDarkenScreen(true)`
    /// (`darken_screen` vrai ; pas de musique ni de brouillard de monde).
    pub fn wither(progress: f32, visible: bool) -> Self {
        Self {
            name: WITHER_BOSS_BAR_NAME.to_string(),
            progress,
            color: WITHER_BOSS_BAR_COLOR,
            overlay: WITHER_BOSS_BAR_OVERLAY,
            darken_screen: true,
            play_boss_music: false,
            create_world_fog: false,
            visible,
        }
    }

    /// `EndDragonFight.validPlayer` : joueur à moins de 192 blocs de
    /// `(origin.x, 128 + origin.y, origin.z)`.
    pub fn player_in_range(origin: [i32; 3], player_position: Vector3<f32>) -> bool {
        let cx = origin[0] as f32;
        let cy = (origin[1] + DRAGON_SPAWN_Y) as f32;
        let cz = origin[2] as f32;
        let dx = player_position.x - cx;
        let dy = player_position.y - cy;
        let dz = player_position.z - cz;
        (dx * dx + dy * dy + dz * dz) as f64 <= DRAGON_BOSS_BAR_PLAYER_RANGE.powi(2)
    }
}

/// Projectile demandé par un boss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossProjectile {
    /// `DragonFireball` (splash 4 blocs, dégâts de souffle).
    DragonFireball,
    /// `WitherSkull` normal.
    WitherSkull,
    /// `WitherSkull` dangereux (`setDangerous(true)`).
    BlueWitherSkull,
}

impl BossProjectile {
    /// Dégâts directs à l'impact (Vanilla : 8 pour les crânes). La boule de
    /// feu du dragon ne blesse pas directement : `DragonFireball.onHit` crée
    /// l'`AreaEffectCloud` de souffle porté par [`dragon_fireball_cloud`]
    /// (HARM II, rayon 3, 600 ticks).
    pub fn damage(self) -> f32 {
        match self {
            BossProjectile::DragonFireball => 0.0,
            BossProjectile::WitherSkull | BossProjectile::BlueWitherSkull => WITHER_SKULL_DAMAGE,
        }
    }

    /// `WitherSkull.isDangerous` (crâne bleu).
    pub fn is_blue(self) -> bool {
        self == BossProjectile::BlueWitherSkull
    }

    /// Durée de l'effet Wither infligé (0 pour une boule de feu).
    pub fn wither_ticks(self) -> i32 {
        match self {
            BossProjectile::DragonFireball => 0,
            BossProjectile::WitherSkull | BossProjectile::BlueWitherSkull => WITHER_DECAY_TICKS,
        }
    }
}

/// Son demandé (l'App choisit l'échantillon ; aucun chemin audio ici).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossSound {
    DragonGrowl,
    DragonFlap,
    DragonFireball,
    DragonBreath,
    DragonDeath,
    WitherAmbient,
    WitherShoot,
    WitherSpawn,
    WitherDeath,
}

/// Objet lâché à la mort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossItem {
    /// `Items.NETHER_STAR` (`WitherBoss.dropCustomDeathLoot`).
    NetherStar,
    /// `Blocks.DRAGON_EGG` (`EnderDragon` : l'œuf apparaît à la mort).
    ///
    /// Dans l'End, `EndDragonFight.setDragonKilled` le pose en **bloc** sur le
    /// podium (`PlaceDragonEgg`) ; hors combat de l'End (dragon invoqué dans
    /// une autre dimension), le moteur le dépose en **item** au lieu du bloc
    /// Vanilla.
    DragonEgg,
}

/// Particule demandée par un boss (`EnderDragon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BossParticleKind {
    /// `ParticleTypes.DRAGON_BREATH` (`DragonLandingPhase`/`SittingFlaming`).
    DragonBreath,
    /// `ParticleTypes.EXPLOSION` (`HugeExplosionParticle`).
    Explosion,
    /// `ParticleTypes.EXPLOSION_EMITTER` (`HugeExplosionSeedParticle`).
    ExplosionEmitter,
}

/// Événements produits par [`EnderDragon::tick`] / [`Wither::tick`].
///
/// Tout est **copiable** et sans référence : l'App peut les collecter pendant
/// le tick puis les traiter après (pas de mutation du monde dans ce module).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BossEvent {
    /// La phase a changé pendant ce tick.
    PhaseChanged { phase: BossPhase },
    /// Créer un projectile (origine + direction déjà normalisée).
    SpawnProjectile {
        projectile: BossProjectile,
        origin: Vector3<f32>,
        direction: Vector3<f32>,
    },
    /// Explosion (naissance du Wither).
    Explosion { position: Vector3<f32>, power: f32 },
    /// Particule cliente (`EnderDragon.doClientTick` / `tickDeath`).
    Particle {
        particle: BossParticleKind,
        position: Vector3<f32>,
        velocity: Vector3<f32>,
    },
    /// Nuage de souffle du dragon (`AreaEffectCloud` de `DRAGON_BREATH`).
    BreathAttack {
        origin: Vector3<f32>,
        direction: Vector3<f32>,
    },
    /// `DragonSittingFlamingPhase.end()` : le nuage de souffle créé par la
    /// phase est détruit (`discard`) dès qu'elle se termine (y compris en
    /// passant à `Takeoff` ou `SittingScanning`).
    DismissBreathCloud,
    /// Dégâts de collision du dragon sur une cible (AABB joueur).
    CollisionDamage {
        target: Vector3<f32>,
        amount: f32,
        knockback: Vector3<f32>,
    },
    /// Soin (cristal de l'End ou régénération du Wither).
    Heal { amount: f32 },
    /// Jouer un son à une position.
    Sound {
        sound: BossSound,
        position: Vector3<f32>,
    },
    /// Lâcher un objet.
    DropItem {
        item: BossItem,
        position: Vector3<f32>,
    },
    /// Mort terminée : créditer `xp` (les orbes sont créés par l'App).
    /// Pour le dragon, `xp` vaut 0 : les points sont émis au fil des ticks
    /// par les événements [`BossEvent::Experience`] (`tickDeath`).
    Die { xp: i32 },
    /// Gain d'XP fractionné (`EnderDragon.tickDeath` : orbes intermédiaires
    /// `floor(i × 0.08)` toutes les 5 ticks après 150 ticks et `floor(i × 0.2)`
    /// au tick 200, sous `doMobLoot`).
    Experience { amount: i32 },
    /// `WitherBoss.customServerAiStep` : `destroyBlocksTick` vient d'atteindre
    /// zéro ; le monde doit détruire les blocs du volume 3×3×4
    /// (`x/z ∈ centre ± 1`, `y ∈ centre ..= centre+3`) hors `wither_immune`,
    /// sous `mobGriefing`. `center` est la position des pieds du Wither.
    DestroyBlocks { center: Vector3<f32> },
}

/// Source de dégâts reçue par l'Ender Dragon (`EnderDragon.hurt`).
///
/// Vanilla ne retient les dégâts que si `source.getEntity() instanceof Player`
/// ou si la source porte le tag `DamageTypeTags.ALWAYS_HURTS_ENDER_DRAGONS`
/// (`#minecraft:is_explosion`). Les phases assises (`AbstractDragonSittingPhase`)
/// annulent en plus les dégâts directs de flèche (`AbstractArrow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DragonHurtSource {
    /// Attaque d'un joueur (mêlée).
    Player,
    /// Projectile tiré par un joueur (`getEntity()` est le joueur,
    /// `getDirectEntity()` est une `AbstractArrow`).
    PlayerArrow,
    /// Explosion (`#minecraft:is_explosion`, tag `ALWAYS_HURTS_ENDER_DRAGONS`).
    Explosion,
    /// Flèche d'un tireur non-joueur (`getDirectEntity()` AbstractArrow).
    Arrow,
    /// Toute autre source (mob, environnement) : ignorée par `hurt`.
    Other,
}

/// Cible de boss : position des pieds + position des yeux.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BossTarget {
    pub position: Vector3<f32>,
    pub eye_position: Vector3<f32>,
}

impl BossTarget {
    /// Cible avec les yeux à 1.62 bloc (joueur debout).
    pub fn new(position: Vector3<f32>) -> Self {
        Self {
            position,
            eye_position: position + Vector3::new(0.0, 1.62, 0.0),
        }
    }

    /// Cible avec une hauteur d'yeux explicite.
    pub fn with_eye_height(position: Vector3<f32>, eye_height: f32) -> Self {
        Self {
            position,
            eye_position: position + Vector3::new(0.0, eye_height, 0.0),
        }
    }
}

/// Cristal de l'End tel que fourni par l'App (aucun lien avec le monde).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BossCrystal {
    pub position: Vector3<f32>,
    pub alive: bool,
}

impl BossCrystal {
    pub fn new(position: Vector3<f32>, alive: bool) -> Self {
        Self { position, alive }
    }
}

/// Contexte d'un tick : cible visible et cristaux de l'End vivants.
///
/// Le module ne sélectionne pas la cible lui-même (pas de `Level`/`World`) ;
/// l'App passe la cible retenue (joueur le plus proche, etc.).
#[derive(Debug, Clone, Copy)]
pub struct BossContext<'a> {
    /// Cible courante (aucune si le joueur est mort / hors portée).
    pub target: Option<BossTarget>,
    /// Cristaux de l'End (liste vide si hors dimension / détruits).
    pub crystals: &'a [BossCrystal],
    /// `EndDragonFight.getCrystalsAlive()` : cristaux **des piliers** comptés
    /// par le combat (`updateCrystalCount`). Si `None`, le modèle retombe sur
    /// le nombre de cristaux vivants de `crystals` (API pure / tests).
    pub arena_crystals: Option<i32>,
    /// Position **exacte** de la cible de `DragonDeathPhase` :
    /// `Vec3.atBottomCenterOf(getHeightmapPos(MOTION_BLOCKING, podium))`,
    /// calculée par l'App depuis le monde (`motion_blocking_heightmap_y`).
    /// `None` (modèle pur/tests) retombe sur `EnderDragon::perch`.
    pub podium: Option<Vector3<f32>>,
}

impl<'a> Default for BossContext<'a> {
    fn default() -> Self {
        Self {
            target: None,
            crystals: &[],
            arena_crystals: None,
            podium: None,
        }
    }
}

impl<'a> BossContext<'a> {
    /// Contexte sans cible ni cristal.
    pub fn new() -> Self {
        Self::default()
    }

    /// Contexte avec une cible.
    pub fn with_target(target: BossTarget) -> Self {
        Self {
            target: Some(target),
            crystals: &[],
            arena_crystals: None,
            podium: None,
        }
    }

    /// Contexte avec cible et cristaux.
    pub fn with_crystals(target: Option<BossTarget>, crystals: &'a [BossCrystal]) -> Self {
        Self {
            target,
            crystals,
            arena_crystals: None,
            podium: None,
        }
    }
}

/// État du soin par cristal (exposé pour le HUD / debug).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CrystalHealing {
    /// Un cristal vivant est-il à portée ?
    pub active: bool,
    /// Position du cristal retenu.
    pub source: Option<Vector3<f32>>,
    /// PV cumulés rendus par les cristaux.
    pub healed: f32,
    /// Ticks écoulés depuis le dernier soin.
    pub ticks_since_heal: i32,
}

// ─────────────────────────────────────────────────────────────────────────────
// PRNG déterministe (xorshift32, même famille que `entity::rand01`)
// ─────────────────────────────────────────────────────────────────────────────

/// PRNG local déterministe : deux boss créés avec la même graine et tiqués
/// avec le même contexte produisent exactement les mêmes événements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BossRng {
    state: u32,
}

impl BossRng {
    /// Graine 0 forcée à 1 (xorshift ne doit jamais rester bloqué à 0).
    pub fn new(seed: u32) -> Self {
        Self {
            state: if seed == 0 { 1 } else { seed },
        }
    }

    /// Prochain entier xorshift32.
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    /// Flottant dans `[0, 1)` (24 bits, comme `nextFloat`).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }

    /// Entier dans `[0, n)` ; `n == 0` renvoie 0.
    pub fn next_int(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.next_u32() % n
        }
    }

    /// Flottant dans `[min, max)`.
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_f32() * (max - min)
    }

    /// État interne (persistance exacte du flux de particules/décisions).
    pub fn state(&self) -> u32 {
        self.state
    }

    /// Reconstruit depuis l'état interne (0 forcé à 1, comme `new`).
    pub fn from_state(state: u32) -> Self {
        Self::new(state)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Aides géométriques
// ─────────────────────────────────────────────────────────────────────────────

/// `Vec3.yRot(angle)` : rotation autour de l'axe Y.
fn rotate_y(v: Vector3<f32>, angle: f32) -> Vector3<f32> {
    let (s, c) = angle.sin_cos();
    Vector3::new(v.x * c + v.z * s, v.y, v.z * c - v.x * s)
}

/// Tirage gaussien (Box-Muller) sur le flux visuel du dragon. Vanilla utilise
/// `RandomSource.nextGaussian` ; la distribution est identique, la séquence
/// reste propre au flux visuel local.
fn fx_gaussian(rng: &mut BossRng) -> f32 {
    let u1 = rng.next_f32().max(1.0e-7);
    let u2 = rng.next_f32();
    (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
}

fn distance_sq(a: Vector3<f32>, b: Vector3<f32>) -> f32 {
    let d = a - b;
    d.x * d.x + d.y * d.y + d.z * d.z
}

fn distance(a: Vector3<f32>, b: Vector3<f32>) -> f32 {
    distance_sq(a, b).sqrt()
}

fn horizontal_distance(a: Vector3<f32>, b: Vector3<f32>) -> f32 {
    let dx = a.x - b.x;
    let dz = a.z - b.z;
    (dx * dx + dz * dz).sqrt()
}

fn direction_to(from: Vector3<f32>, to: Vector3<f32>) -> Vector3<f32> {
    let d = to - from;
    if d.magnitude2() > 1e-12 {
        d.normalize()
    } else {
        Vector3::new(0.0, 0.0, -1.0)
    }
}

/// Élargit une AABB de `dx, dy, dz` dans chaque direction.
fn inflate(aabb: &Aabb, dx: f32, dy: f32, dz: f32) -> Aabb {
    Aabb {
        min: Point3::new(aabb.min.x - dx, aabb.min.y - dy, aabb.min.z - dz),
        max: Point3::new(aabb.max.x + dx, aabb.max.y + dy, aabb.max.z + dz),
    }
}

fn aabb_contains(aabb: &Aabb, p: Vector3<f32>) -> bool {
    p.x >= aabb.min.x
        && p.x <= aabb.max.x
        && p.y >= aabb.min.y
        && p.y <= aabb.max.y
        && p.z >= aabb.min.z
        && p.z <= aabb.max.z
}

/// Cinématique de vol pure : rapproche `position` de `target` à `speed`
/// blocs/tick, en orientant `yaw` (0 = -Z, comme Vanilla).
fn steer(
    position: &mut Vector3<f32>,
    velocity: &mut Vector3<f32>,
    yaw: &mut f32,
    target: Vector3<f32>,
    speed: f32,
) {
    let delta = target - *position;
    let dist = delta.magnitude();
    if dist <= 1e-4 {
        *velocity = *velocity * 0.5;
        return;
    }
    let desired = delta / dist * speed.min(dist);
    *velocity += (desired - *velocity) * 0.25;
    if velocity.magnitude() > speed {
        *velocity = velocity.normalize() * speed;
    }
    *position += *velocity;
    let horiz = Vector3::new(velocity.x, 0.0, velocity.z);
    if horiz.magnitude() > 1e-4 {
        *yaw = velocity.x.atan2(-velocity.z).to_degrees();
    }
}

/// `CombatRules.getDamageAfterAbsorb` : `damage * (1 - g / 25)`, avec
/// `g = clamp(armor - damage / (2 + toughness / 4), armor * 0.2, 20)`.
fn damage_after_armor(damage: f32, armor: f32, toughness: f32) -> f32 {
    if damage <= 0.0 {
        return 0.0;
    }
    let f = 2.0 + toughness / 4.0;
    let g = (armor - damage / f).clamp(armor * 0.2, 20.0);
    damage * (1.0 - g / 25.0)
}

/// `Mth.wrapDegrees(float)` : ramène un angle dans `[-180, 180)`.
fn wrap_degrees(degrees: f32) -> f32 {
    let mut f = degrees % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// `Mth.wrapDegrees(double)` pour `getLatencyPos`.
fn wrap_degrees_f64(degrees: f64) -> f64 {
    let mut f = degrees % 360.0;
    if f >= 180.0 {
        f -= 360.0;
    }
    if f < -180.0 {
        f += 360.0;
    }
    f
}

/// Échantillons de rendu du dragon (`EnderDragonRenderer.DragonModel`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragonRenderSamples {
    /// `Mth.lerp(partialTick, oFlapTime, flapTime)`.
    pub flap: f32,
    /// `[yRot, y]` de `getLatencyPos(0..=23, partialTick)`.
    pub latency: [[f32; 2]; 24],
    /// `getHeadPartYOffset` pour `i = 0..=4` (cou) puis `i = 6` (tête).
    pub head_y_offsets: [f32; 6],
}

/// `WitherBoss.rotlerp` (`Mth.wrapDegrees` puis borne `±max_delta`).
fn rot_lerp(from: f32, to: f32, max_delta: f32) -> f32 {
    let delta = wrap_degrees(to - from).clamp(-max_delta, max_delta);
    from + delta
}

/// `Vec3.normalize()` : vecteur nul si la norme est `< 1.0E-4`.
fn normalize_or_zero(v: Vector3<f32>) -> Vector3<f32> {
    let len = v.magnitude();
    if len < 1.0e-4 {
        Vector3::new(0.0, 0.0, 0.0)
    } else {
        v / len
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Graphe de vol de l'Ender Dragon (`EnderDragon.nodes` / `findPath`)
// ─────────────────────────────────────────────────────────────────────────────

/// Nœud entier du graphe de vol (`net.minecraft.world.level.pathfinder.Node`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DragonNode {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl DragonNode {
    fn distance_to(self, other: DragonNode) -> f32 {
        let dx = (other.x - self.x) as f32;
        let dy = (other.y - self.y) as f32;
        let dz = (other.z - self.z) as f32;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    fn distance_to_xyz_sq(self, x: i32, y: i32, z: i32) -> f32 {
        let dx = (x - self.x) as f32;
        let dy = (y - self.y) as f32;
        let dz = (z - self.z) as f32;
        dx * dx + dy * dy + dz * dz
    }
}

/// Chemin reconstruit (`net.minecraft.world.level.pathfinder.Path`) : liste de
/// nœuds et index du prochain nœud (`advance`/`isDone`/`getNextNodePos`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DragonPath {
    nodes: Vec<DragonNode>,
    next_node_index: usize,
}

impl DragonPath {
    fn new(nodes: Vec<DragonNode>) -> Self {
        Self {
            nodes,
            next_node_index: 0,
        }
    }

    /// Nœuds du chemin (du départ à la cible incluse).
    pub fn nodes(&self) -> &[DragonNode] {
        &self.nodes
    }

    /// `Path.getNodeCount()`.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// `Path.getNextNodeIndex()`.
    pub fn next_node_index(&self) -> usize {
        self.next_node_index
    }

    /// `Path.advance()`.
    pub fn advance(&mut self) {
        self.next_node_index += 1;
    }

    /// `Path.isDone()`.
    pub fn is_done(&self) -> bool {
        self.next_node_index >= self.nodes.len()
    }

    /// `Path.getNextNodePos()` (`None` si le chemin est terminé).
    pub fn next_node_pos(&self) -> Option<DragonNode> {
        self.nodes.get(self.next_node_index).copied()
    }
}

/// `BinaryHeap` de `net.minecraft.world.level.pathfinder.BinaryHeap`
/// (tas binaire min indexé par `f` avec `changeCost`).
struct DragonNodeHeap {
    heap: Vec<usize>,
    heap_idx: [i32; 25],
}

impl DragonNodeHeap {
    fn new() -> Self {
        Self {
            heap: Vec::with_capacity(24),
            heap_idx: [-1; 25],
        }
    }

    fn clear(&mut self) {
        self.heap.clear();
        self.heap_idx = [-1; 25];
    }

    fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }

    fn insert(&mut self, node: usize, f: &[f32; 25]) {
        debug_assert!(self.heap_idx[node] < 0);
        self.heap.push(node);
        let idx = self.heap.len() - 1;
        self.heap_idx[node] = idx as i32;
        self.up_heap(idx, f);
    }

    fn pop(&mut self, f: &[f32; 25]) -> Option<usize> {
        if self.heap.is_empty() {
            return None;
        }
        let node = self.heap[0];
        let last = self.heap.pop().expect("heap non vide");
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.heap_idx[last] = 0;
            self.down_heap(0, f);
        }
        self.heap_idx[node] = -1;
        Some(node)
    }

    fn change_cost(&mut self, node: usize, decreased: bool, f: &[f32; 25]) {
        let idx = self.heap_idx[node];
        if idx < 0 {
            return;
        }
        if decreased {
            self.up_heap(idx as usize, f);
        } else {
            self.down_heap(idx as usize, f);
        }
    }

    fn up_heap(&mut self, mut i: usize, f: &[f32; 25]) {
        let node = self.heap[i];
        let node_f = f[node];
        while i > 0 {
            let parent_idx = (i - 1) >> 1;
            let parent = self.heap[parent_idx];
            if !(node_f < f[parent]) {
                break;
            }
            self.heap[i] = parent;
            self.heap_idx[parent] = i as i32;
            i = parent_idx;
        }
        self.heap[i] = node;
        self.heap_idx[node] = i as i32;
    }

    fn down_heap(&mut self, mut i: usize, f: &[f32; 25]) {
        let node = self.heap[i];
        let node_f = f[node];
        let len = self.heap.len();
        loop {
            let left = 1 + (i << 1);
            if left >= len {
                break;
            }
            let right = left + 1;
            let (child, child_f) = if right >= len {
                (left, f[self.heap[left]])
            } else {
                let fl = f[self.heap[left]];
                let fr = f[self.heap[right]];
                if fl < fr {
                    (left, fl)
                } else {
                    (right, fr)
                }
            };
            if !(child_f < node_f) {
                break;
            }
            let child_node = self.heap[child];
            self.heap[i] = child_node;
            self.heap_idx[child_node] = i as i32;
            i = child;
        }
        self.heap[i] = node;
        self.heap_idx[node] = i as i32;
    }
}

/// Construit les 24 nœuds de `EnderDragon.findClosestNode()`.
///
/// La hauteur du podium (`getHeightmapPos(MOTION_BLOCKING_NO_LEAVES,
/// EndPodiumFeature.getLocation(fightOrigin))`) est approximée par
/// `perch.y` (pas de `World` dans ce module).
fn dragon_build_nodes(perch: Vector3<f32>) -> [DragonNode; DRAGON_NODE_COUNT] {
    let heightmap = perch.y.floor() as i32;
    let mut nodes = [DragonNode { x: 0, y: 0, z: 0 }; DRAGON_NODE_COUNT];
    for (i, slot) in nodes.iter_mut().enumerate() {
        let (x, z, j) = if i < 12 {
            let angle = 2.0f32 * (-std::f32::consts::PI + 0.261_799_4f32 * i as f32);
            (
                (60.0f32 * angle.cos()).floor() as i32,
                (60.0f32 * angle.sin()).floor() as i32,
                5,
            )
        } else if i < 20 {
            let n = (i - 12) as f32;
            let angle = 2.0f32 * (-std::f32::consts::PI + (std::f32::consts::PI / 8.0f32) * n);
            (
                (40.0f32 * angle.cos()).floor() as i32,
                (40.0f32 * angle.sin()).floor() as i32,
                15,
            )
        } else {
            let n = (i - 20) as f32;
            let angle = 2.0f32 * (-std::f32::consts::PI + (std::f32::consts::PI / 4.0f32) * n);
            (
                (20.0f32 * angle.cos()).floor() as i32,
                (20.0f32 * angle.sin()).floor() as i32,
                5,
            )
        };
        let y = (DRAGON_END_SEA_LEVEL + 10).max(heightmap + j);
        *slot = DragonNode { x, y, z };
    }
    nodes
}

/// `EnderDragon.findClosestNode(double, double, double)`.
fn dragon_find_closest_node_at(
    nodes: &[DragonNode; DRAGON_NODE_COUNT],
    x: f32,
    y: f32,
    z: f32,
    arena_crystals: Option<i32>,
) -> usize {
    let mut f = 10000.0f32;
    let mut best = 0usize;
    let bx = x.floor() as i32;
    let by = y.floor() as i32;
    let bz = z.floor() as i32;
    let start = if arena_crystals.is_none() || arena_crystals == Some(0) {
        DRAGON_NODE_INNER_START
    } else {
        0
    };
    for (k, node) in nodes.iter().enumerate().skip(start) {
        let f1 = node.distance_to_xyz_sq(bx, by, bz);
        if f1 < f {
            f = f1;
            best = k;
        }
    }
    best
}

/// `EnderDragon.findPath(int, int, Node)` (A* sur `nodeAdjacency`).
///
/// `extra_target` correspond au `p_31107_` Vanilla (nœud de cible hors graphe
/// ajouté en fin de chemin : cible de strafe ou podium de `LandingApproach`).
fn dragon_find_path(
    nodes: &[DragonNode; DRAGON_NODE_COUNT],
    from: usize,
    to: usize,
    extra_target: Option<[i32; 3]>,
    arena_crystals: Option<i32>,
) -> Option<DragonPath> {
    if from >= DRAGON_NODE_COUNT || to >= DRAGON_NODE_COUNT {
        return None;
    }
    let mut xs = [0i32; 25];
    let mut ys = [0i32; 25];
    let mut zs = [0i32; 25];
    for (i, node) in nodes.iter().enumerate() {
        xs[i] = node.x;
        ys[i] = node.y;
        zs[i] = node.z;
    }
    let extra_idx = extra_target.map(|pos| {
        xs[24] = pos[0];
        ys[24] = pos[1];
        zs[24] = pos[2];
        24usize
    });
    let dist = |a: usize, b: usize| -> f32 {
        let dx = (xs[b] - xs[a]) as f32;
        let dy = (ys[b] - ys[a]) as f32;
        let dz = (zs[b] - zs[a]) as f32;
        (dx * dx + dy * dy + dz * dz).sqrt()
    };

    let start = from;
    let goal = to;
    let mut g = [0.0f32; 25];
    let mut h = [0.0f32; 25];
    let mut f = [0.0f32; 25];
    let mut came_from: [Option<usize>; 25] = [None; 25];
    let mut closed = [false; 25];
    let mut in_open = [false; 25];
    let mut heap = DragonNodeHeap::new();

    g[start] = 0.0;
    h[start] = dist(start, goal);
    f[start] = h[start];
    heap.insert(start, &f);
    in_open[start] = true;
    let mut best = start;

    let min_neighbor = if arena_crystals.is_none() || arena_crystals == Some(0) {
        DRAGON_NODE_INNER_START
    } else {
        0
    };

    let reconstruct = |end: usize, came_from: &[Option<usize>; 25]| -> DragonPath {
        let mut list: Vec<DragonNode> = Vec::new();
        list.push(DragonNode {
            x: xs[end],
            y: ys[end],
            z: zs[end],
        });
        let mut node = end;
        while let Some(prev) = came_from[node] {
            node = prev;
            list.push(DragonNode {
                x: xs[node],
                y: ys[node],
                z: zs[node],
            });
        }
        list.reverse();
        DragonPath::new(list)
    };

    while !heap.is_empty() {
        let node2 = heap.pop(&f).expect("tas non vide");
        if node2 == goal {
            if let Some(extra) = extra_idx {
                came_from[extra] = Some(goal);
                return Some(reconstruct(extra, &came_from));
            }
            return Some(reconstruct(goal, &came_from));
        }
        if dist(node2, goal) < dist(best, goal) {
            best = node2;
        }
        closed[node2] = true;
        let k = node2;
        for i1 in min_neighbor..DRAGON_NODE_COUNT {
            if (DRAGON_NODE_ADJACENCY[k] & (1u32 << i1)) == 0 {
                continue;
            }
            let node3 = i1;
            if closed[node3] {
                continue;
            }
            let cost = g[node2] + dist(node2, node3);
            if !in_open[node3] || cost < g[node3] {
                came_from[node3] = Some(node2);
                g[node3] = cost;
                h[node3] = dist(node3, goal);
                if in_open[node3] {
                    let old_f = f[node3];
                    f[node3] = g[node3] + h[node3];
                    heap.change_cost(node3, f[node3] < old_f, &f);
                } else {
                    f[node3] = g[node3] + h[node3];
                    heap.insert(node3, &f);
                    in_open[node3] = true;
                }
            }
        }
    }

    if best == start {
        return None;
    }
    if let Some(extra) = extra_idx {
        came_from[extra] = Some(best);
        return Some(reconstruct(extra, &came_from));
    }
    Some(reconstruct(best, &came_from))
}

// ─────────────────────────────────────────────────────────────────────────────
// Ender Dragon
// ─────────────────────────────────────────────────────────────────────────────

/// Partie touchable du dragon (`EnderDragonPart`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DragonPart {
    Head,
    Neck,
    Body,
    Tail,
    WingLeft,
    WingRight,
}

impl DragonPart {
    /// Toutes les parties, dans l'ordre de priorité de `hit_part`.
    pub const ALL: [DragonPart; 6] = [
        DragonPart::Head,
        DragonPart::Body,
        DragonPart::WingLeft,
        DragonPart::WingRight,
        DragonPart::Neck,
        DragonPart::Tail,
    ];

    /// Nom Vanilla (`EnderDragonPart` name).
    pub fn name(self) -> &'static str {
        match self {
            DragonPart::Head => "head",
            DragonPart::Neck => "neck",
            DragonPart::Body => "body",
            DragonPart::Tail => "tail",
            DragonPart::WingLeft => "wing",
            DragonPart::WingRight => "wing",
        }
    }
}

/// Ender Dragon pur, piloté par ses phases.
#[derive(Debug, Clone, PartialEq)]
pub struct EnderDragon {
    position: Vector3<f32>,
    velocity: Vector3<f32>,
    /// Lacet en degrés (0 = -Z, sens du cap Vanilla du dragon).
    yaw: f32,
    /// `EnderDragon.yRotA` : vitesse angulaire lissée (vol et scan assis).
    y_rot_a: f32,
    health: f32,
    phase: DragonPhase,
    /// Dernière phase publiée par `PhaseChanged` (les changements effectués
    /// par `damage` hors tick sont ainsi notifiés au tick suivant).
    notified_phase: DragonPhase,
    /// Ticks écoulés dans la phase courante (remis à 0 à chaque transition).
    phase_ticks: i32,
    rng: BossRng,
    target: Option<BossTarget>,
    /// `dragonFight.getCrystalsAlive()` du dernier `BossContext` (`None` = pas
    /// de combat). Utilisé par `findClosestNode` / `findPath` et les décisions.
    arena_crystals: Option<i32>,
    // ── HoldingPattern ──
    holding_path: Option<DragonPath>,
    holding_target: Option<Vector3<f32>>,
    holding_clockwise: bool,
    // ── StrafePlayer ──
    fireball_charge: i32,
    strafe_path: Option<DragonPath>,
    strafe_target_location: Option<Vector3<f32>>,
    strafe_attack_target: Option<BossTarget>,
    strafe_clockwise: bool,
    // ── LandingApproach ──
    landing_approach_path: Option<DragonPath>,
    landing_approach_target: Option<Vector3<f32>>,
    // ── Landing ──
    landing_target: Option<Vector3<f32>>,
    // ── Takeoff ──
    takeoff_first_tick: bool,
    takeoff_path: Option<DragonPath>,
    takeoff_target: Option<Vector3<f32>>,
    // ── SittingFlaming ──
    flame_ticks: i32,
    flame_count: i32,
    // ── SittingScanning ──
    scanning_time: i32,
    // ── SittingAttacking ──
    attacking_ticks: i32,
    // ── ChargingPlayer ──
    charge_target_location: Option<Vector3<f32>>,
    charge_time_since_charge: i32,
    // ── Hovering ──
    hover_target_location: Option<Vector3<f32>>,
    // ── Dying ──
    death_ticks: i32,
    dead: bool,
    death_event_emitted: bool,
    /// `EnderDragon.flapTime` / `oFlapTime` (animation des ailes, sons).
    flap_time: f32,
    o_flap_time: f32,
    /// `EnderDragon.positions[64][3]` : historique `[yRot, y]` (la colonne z
    /// reste 0 comme dans Java, où elle n'est jamais écrite ni lue par le
    /// modèle). Rempli par `getLatencyPos` pour cou/queue/tête.
    positions: [[f32; 2]; 64],
    /// `EnderDragon.posPointer` (`-1` avant le premier tick).
    pos_pointer: i32,
    /// Dernier podium fourni par `BossContext::podium` (utilisé par
    /// `getHeadPartYOffset` des phases `Landing`/`Takeoff`, qui mesure la
    /// distance du dragon au podium `MOTION_BLOCKING_NO_LEAVES`).
    podium: Option<Vector3<f32>>,
    /// `EnderDragon.growlTime` : compte à rebours du rugissement d'ambiance.
    growl_time: i32,
    /// Compteur client de `SittingFlamingPhase.flameTicks`.
    client_flame_ticks: i32,
    /// Flux RNG visuel distinct (particules/sons client) pour ne pas décaler
    /// les décisions de phase déterministes du flux principal.
    fx_rng: BossRng,
    /// `tickDeath` : 12000 à la première mise à mort, 500 ensuite
    /// (`EndDragonFight.hasPreviouslyKilledDragon`).
    xp_reward: i32,
    portal: Vector3<f32>,
    perch: Vector3<f32>,
    crystals: CrystalHealing,
    sitting_damage: f32,
    collision_cooldown: i32,
    last_crystal_count: usize,
    /// `EnderDragon.inWall` : `checkWalls` a rencontré un bloc bloquant
    /// (non `dragon_transparent` non cassé).
    in_wall: bool,
    /// `DragonDeathPhase.targetLocation` : cible de vol de la phase `Dying`
    /// (bas-centre du podium, `getHeightmapPos(MOTION_BLOCKING)`).
    death_target: Option<Vector3<f32>>,
    /// Un nuage de souffle a été demandé par la phase `SittingFlaming`
    /// courante (son `end()` doit le détruire).
    breath_cloud_active: bool,
    /// `DragonSittingFlamingPhase.end()` a mis le nuage en attente de
    /// destruction (émis en `DismissBreathCloud` dans le tick courant ou le
    /// suivant si `set_phase` est appelé hors tick).
    pending_breath_dismiss: bool,
}

impl EnderDragon {
    /// Crée un dragon à `position` (pieds). `seed` rend le comportement
    /// entièrement déterministe.
    ///
    /// La phase initiale est `HoldingPattern` (comme
    /// `EndDragonFight.createNewDragon`) ; un dragon sans combat Vanilla reste
    /// en `Hovering` (`set_phase(DragonPhase::Hovering)`).
    pub fn new(position: Vector3<f32>, seed: u32) -> Self {
        let [px, py, pz] = DRAGON_PORTAL_POSITION;
        let [hx, hy, hz] = DRAGON_PERCH_POSITION;
        Self {
            position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            y_rot_a: 0.0,
            health: DRAGON_MAX_HEALTH,
            phase: DragonPhase::HoldingPattern,
            notified_phase: DragonPhase::HoldingPattern,
            phase_ticks: 0,
            rng: BossRng::new(seed),
            target: None,
            arena_crystals: None,
            holding_path: None,
            holding_target: None,
            holding_clockwise: false,
            fireball_charge: 0,
            strafe_path: None,
            strafe_target_location: None,
            strafe_attack_target: None,
            strafe_clockwise: false,
            landing_approach_path: None,
            landing_approach_target: None,
            landing_target: None,
            takeoff_first_tick: true,
            takeoff_path: None,
            takeoff_target: None,
            flame_ticks: 0,
            flame_count: 0,
            scanning_time: 0,
            attacking_ticks: 0,
            charge_target_location: None,
            charge_time_since_charge: 0,
            hover_target_location: None,
            death_ticks: 0,
            dead: false,
            death_event_emitted: false,
            flap_time: 0.0,
            o_flap_time: 0.0,
            positions: [[0.0; 2]; 64],
            pos_pointer: -1,
            podium: None,
            growl_time: 100,
            client_flame_ticks: 0,
            fx_rng: BossRng::new(seed ^ 0x9E37_79B9),
            xp_reward: DRAGON_XP,
            portal: Vector3::new(px, py, pz),
            perch: Vector3::new(hx, hy, hz),
            crystals: CrystalHealing::default(),
            sitting_damage: 0.0,
            collision_cooldown: 0,
            last_crystal_count: 0,
            in_wall: false,
            death_target: None,
            breath_cloud_active: false,
            pending_breath_dismiss: false,
        }
    }

    /// Change le centre de vol (portail) et le perchoir (atterrissage).
    pub fn with_targets(mut self, portal: Vector3<f32>, perch: Vector3<f32>) -> Self {
        self.portal = portal;
        self.perch = perch;
        self
    }

    /// Centre de vol (portail de l'End).
    pub fn portal(&self) -> Vector3<f32> {
        self.portal
    }

    /// Perchoir d'atterrissage.
    pub fn perch(&self) -> Vector3<f32> {
        self.perch
    }

    pub fn set_portal(&mut self, portal: Vector3<f32>) {
        self.portal = portal;
    }

    pub fn set_perch(&mut self, perch: Vector3<f32>) {
        self.perch = perch;
    }

    /// PV courants (`getHealth`).
    pub fn health(&self) -> f32 {
        self.health
    }

    /// PV maximaux (`getMaxHealth`, toujours 200).
    pub fn max_health(&self) -> f32 {
        DRAGON_MAX_HEALTH
    }

    /// Force les PV (sauvegarde / debug) sans déclencher la phase de mort.
    pub fn set_health(&mut self, health: f32) {
        self.health = health.clamp(0.0, DRAGON_MAX_HEALTH);
    }

    /// XP de la mort (`EndDragonFight` : 12000 la première fois, 500 ensuite).
    pub fn xp_reward(&self) -> i32 {
        self.xp_reward
    }

    /// Fixe l'XP de mort (le combat l'ajuste pour les dragons suivants).
    pub fn set_xp_reward(&mut self, xp: i32) {
        self.xp_reward = xp.max(0);
    }

    /// Phase courante.
    pub fn phase(&self) -> DragonPhase {
        self.phase
    }

    /// Ticks passés dans la phase courante.
    pub fn phase_ticks(&self) -> i32 {
        self.phase_ticks
    }

    /// Position (pieds).
    pub fn position(&self) -> Vector3<f32> {
        self.position
    }

    /// Vitesse en blocs/tick.
    pub fn velocity(&self) -> Vector3<f32> {
        self.velocity
    }

    /// Lacet en degrés.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// `EnderDragon.flapTime` (phase du battement d'ailes).
    pub fn flap_time(&self) -> f32 {
        self.flap_time
    }

    /// `EnderDragon.oFlapTime` (phase du tick précédent).
    pub fn o_flap_time(&self) -> f32 {
        self.o_flap_time
    }

    /// `EnderDragon.isFlapping()` : `cos(oFlap·2π) <= −0,3 && cos(flap·2π) >= −0,3`.
    pub fn is_flapping(&self) -> bool {
        let f = (self.flap_time * std::f32::consts::TAU).cos();
        let f1 = (self.o_flap_time * std::f32::consts::TAU).cos();
        f1 <= -0.3 && f >= -0.3
    }

    /// `EnderDragon.yRotA` (vitesse angulaire lissée).
    pub fn y_rot_a(&self) -> f32 {
        self.y_rot_a
    }

    /// `EnderDragon.getLatencyPos(index, partialTick)` (1.20.1) : renvoie
    /// `[yRot, y]` interpolés entre `positions[posPointer−index]` et
    /// `positions[posPointer−index−1]` (bouclage `& 63`, `yRot` ramené dans
    /// `[−180, 180)`), avec `partialTick` forcé à 0 quand le dragon est mort
    /// (`isDeadOrDying() = getHealth() <= 0`).
    pub fn get_latency_pos(&self, offset: i32, partial_tick: f32) -> [f64; 2] {
        let mut a = if self.health <= 0.0 {
            0.0f64
        } else {
            partial_tick as f64
        };
        // `EnderDragon.getLatencyPos` : `p_31103_ = 1.0F - p_31103_`.
        a = 1.0 - a;
        let i = ((self.pos_pointer - offset) & 63) as usize;
        let j = ((self.pos_pointer - offset - 1) & 63) as usize;
        let d0 = self.positions[i][0] as f64;
        let d1 = wrap_degrees_f64(self.positions[j][0] as f64 - d0);
        let yaw = d0 + d1 * a;
        let y0 = self.positions[i][1] as f64;
        let dy = self.positions[j][1] as f64 - y0;
        [yaw, y0 + dy * a]
    }

    /// `EnderDragon.getHeadPartYOffset(offset, adouble, adouble1)` :
    /// - phases `Landing`/`Takeoff` : `offset / max(distance(podium)/4, 1)` ;
    /// - phase assise : `offset` ;
    /// - `offset == 6` (tête) en vol : `0` ;
    /// - sinon : `adouble1[1] − adouble[1]` (écart vertical de latency).
    ///
    /// Écart documenté : le podium est le `Vec3` `BossContext::podium`
    /// (bas-centre `origin.y`), là où Java mesure `BlockPos.distToCenterSqr`
    /// avec `y + 0.5` ; l'écart maximal est de 0,5 bloc sur `d1`.
    pub fn head_part_y_offset(&self, offset: i32, adouble: [f64; 2], adouble1: [f64; 2]) -> f32 {
        let d0 = if !matches!(self.phase, DragonPhase::Landing | DragonPhase::Takeoff) {
            if self.phase.is_sitting() {
                offset as f64
            } else if offset == 6 {
                0.0
            } else {
                adouble1[1] - adouble[1]
            }
        } else {
            let podium = self.podium.unwrap_or(self.perch);
            let dx = podium.x as f64 - self.position.x as f64;
            let dy = podium.y as f64 - self.position.y as f64;
            let dz = podium.z as f64 - self.position.z as f64;
            let d1 = ((dx * dx + dy * dy + dz * dz).sqrt() / 4.0).max(1.0);
            offset as f64 / d1
        };
        d0 as f32
    }

    /// Échantillons d'animation consommés par `EnderDragonRenderer` :
    /// `flap = Mth.lerp(partialTick, oFlapTime, flapTime)`, les 24
    /// `getLatencyPos` utiles (offsets 0..=23) et les 6 `getHeadPartYOffset`
    /// (`i = 0..=4` pour le cou, `i = 6` pour la tête).
    pub fn render_samples(&self, partial_tick: f32) -> DragonRenderSamples {
        let a = partial_tick;
        let flap = self.o_flap_time + (self.flap_time - self.o_flap_time) * a;
        let mut latency = [[0.0f32; 2]; 24];
        let mut full = [[0.0f64; 2]; 24];
        for (offset, slot) in full.iter_mut().enumerate() {
            let p = self.get_latency_pos(offset as i32, a);
            *slot = p;
            latency[offset] = [p[0] as f32, p[1] as f32];
        }
        let adouble = full[6];
        let mut head_y_offsets = [0.0f32; 6];
        for i in 0..5 {
            head_y_offsets[i] = self.head_part_y_offset(i as i32, adouble, full[5 - i]);
        }
        head_y_offsets[5] = self.head_part_y_offset(6, adouble, full[0]);
        DragonRenderSamples {
            flap,
            latency,
            head_y_offsets,
        }
    }

    /// `EnderDragon.dragonDeathTime` (entier, ticks depuis `tickDeath` ; 0
    /// hors de la mort). Lu par `app::frame` pour `EnderDragonRenderer`.
    pub fn death_ticks(&self) -> i32 {
        self.death_ticks
    }

    /// Cible actuellement mémorisée (dernier contexte).
    pub fn target(&self) -> Option<BossTarget> {
        self.target
    }

    /// Point de vol visé par la phase courante (`getFlyTargetLocation`).
    pub fn flight_target(&self) -> Option<Vector3<f32>> {
        self.phase_fly_target(self.phase)
    }

    /// État du soin par cristal.
    pub fn crystal_healing(&self) -> CrystalHealing {
        self.crystals
    }

    /// Nombre de PV rendus par les cristaux depuis la création.
    pub fn crystal_healed_total(&self) -> f32 {
        self.crystals.healed
    }

    /// Ticks passés en `SittingScanning` (`scanningTime`).
    pub fn scanning_time(&self) -> i32 {
        self.scanning_time
    }

    /// Cycles de souffle effectués (`flameCount`, incrémenté par `begin` de
    /// `SittingFlaming`, remis à 0 par `Landing`).
    pub fn flame_count(&self) -> i32 {
        self.flame_count
    }

    /// Ticks écoulés dans le cycle `SittingFlaming` (`flameTicks`).
    pub fn flame_ticks(&self) -> i32 {
        self.flame_ticks
    }

    /// Ticks écoulés en `SittingAttacking` (`attackingTicks`).
    pub fn attacking_ticks(&self) -> i32 {
        self.attacking_ticks
    }

    /// Charge courante de la boule de feu (`fireballCharge`).
    pub fn fireball_charge(&self) -> i32 {
        self.fireball_charge
    }

    /// `DragonChargePlayerPhase.timeSinceCharge`.
    pub fn charge_time_since_charge(&self) -> i32 {
        self.charge_time_since_charge
    }

    /// Cible mémorisée par `StrafePlayer` (`attackTarget`).
    pub fn strafe_target(&self) -> Option<BossTarget> {
        self.strafe_attack_target
    }

    /// Dégâts assis accumulés (`sittingDamageReceived`).
    pub fn sitting_damage(&self) -> f32 {
        self.sitting_damage
    }

    /// `getDragonFight() != null` (le combat est connu via `BossContext`).
    pub fn has_dragon_fight(&self) -> bool {
        self.arena_crystals.is_some()
    }

    /// `getDragonFight().getCrystalsAlive()` mémorisé du dernier tick.
    pub fn arena_crystals(&self) -> Option<i32> {
        self.arena_crystals
    }

    /// Fixe `crystalsAlive` du combat (API pure / sauvegarde / tests).
    pub fn set_arena_crystals(&mut self, arena_crystals: Option<i32>) {
        self.arena_crystals = arena_crystals;
    }

    /// Le dragon est-il définitivement mort (animation terminée) ?
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// État `ServerBossEvent` de la barre du dragon (`EndDragonFight.dragonEvent`).
    pub fn boss_bar_state(&self, visible: bool) -> BossBarState {
        BossBarState::ender_dragon(self.health / DRAGON_MAX_HEALTH, visible)
    }

    /// Change de phase manuellement (debug, sauvegarde, intégration).
    ///
    /// Exécute `end()` de l'ancienne phase puis `begin()` de la nouvelle
    /// (`EnderDragonPhaseManager.setPhase`). Ne produit pas d'événement
    /// immédiat : le prochain `tick` émet `PhaseChanged` si la phase a
    /// effectivement changé.
    pub fn set_phase(&mut self, phase: DragonPhase) {
        if self.phase == phase {
            return;
        }
        self.end_phase(self.phase);
        self.phase = phase;
        self.phase_ticks = 0;
        self.begin_phase(phase);
    }

    /// `DragonPhaseInstance.end()` : seul `SittingFlaming` a un effet
    /// (`flame.discard()` + `flame = null`). Le nuage vit dans le registre
    /// thread-local de l'App : `end()` marque la destruction, émise en
    /// [`BossEvent::DismissBreathCloud`] dès le tick courant.
    fn end_phase(&mut self, phase: DragonPhase) {
        if phase == DragonPhase::SittingFlaming && self.breath_cloud_active {
            self.breath_cloud_active = false;
            self.pending_breath_dismiss = true;
        }
    }

    /// Vide le marqueur de `SittingFlamingPhase.end()` en un événement.
    fn flush_pending_breath_dismiss(&mut self, events: &mut Vec<BossEvent>) {
        if self.pending_breath_dismiss {
            self.pending_breath_dismiss = false;
            events.push(BossEvent::DismissBreathCloud);
        }
    }

    /// `DragonPhaseInstance.begin()` de chaque phase.
    fn begin_phase(&mut self, phase: DragonPhase) {
        if phase == DragonPhase::SittingFlaming {
            self.client_flame_ticks = 0;
        }
        match phase {
            DragonPhase::HoldingPattern => {
                self.holding_path = None;
                self.holding_target = None;
            }
            DragonPhase::StrafePlayer => {
                self.fireball_charge = 0;
                self.strafe_target_location = None;
                self.strafe_path = None;
                self.strafe_attack_target = None;
            }
            DragonPhase::LandingApproach => {
                self.landing_approach_path = None;
                self.landing_approach_target = None;
            }
            DragonPhase::Landing => {
                self.landing_target = None;
            }
            DragonPhase::Takeoff => {
                self.takeoff_first_tick = true;
                self.takeoff_path = None;
                self.takeoff_target = None;
            }
            DragonPhase::SittingFlaming => {
                self.flame_ticks = 0;
                self.flame_count += 1;
                // `flame` est remis à null au `end()` précédent.
                self.breath_cloud_active = false;
            }
            DragonPhase::SittingScanning => {
                self.scanning_time = 0;
            }
            DragonPhase::SittingAttacking => {
                self.attacking_ticks = 0;
            }
            DragonPhase::ChargingPlayer => {
                self.charge_target_location = None;
                self.charge_time_since_charge = 0;
            }
            DragonPhase::Dying => {
                self.death_ticks = 0;
                self.death_event_emitted = false;
                self.death_target = None;
            }
            DragonPhase::Hovering => {
                self.hover_target_location = None;
            }
        }
    }

    /// `DragonPhaseInstance.getFlyTargetLocation()` de la phase courante.
    fn phase_fly_target(&self, phase: DragonPhase) -> Option<Vector3<f32>> {
        match phase {
            DragonPhase::HoldingPattern => self.holding_target,
            DragonPhase::StrafePlayer => self.strafe_target_location,
            DragonPhase::LandingApproach => self.landing_approach_target,
            DragonPhase::Landing => self.landing_target,
            DragonPhase::Takeoff => self.takeoff_target,
            DragonPhase::SittingFlaming
            | DragonPhase::SittingScanning
            | DragonPhase::SittingAttacking => None,
            DragonPhase::ChargingPlayer => self.charge_target_location,
            DragonPhase::Dying => self.death_target,
            DragonPhase::Hovering => self.hover_target_location,
        }
    }

    /// `DragonStrafePlayerPhase.setTarget(LivingEntity)` : mémorise la cible
    /// et construit le chemin de strafe (nœud du joueur en cible finale).
    pub fn set_strafe_target(&mut self, target: BossTarget) {
        self.strafe_attack_target = Some(target);
        let nodes = self.dragon_nodes();
        let i = dragon_find_closest_node_at(
            &nodes,
            self.position.x,
            self.position.y,
            self.position.z,
            self.arena_crystals,
        );
        let j = dragon_find_closest_node_at(
            &nodes,
            target.position.x,
            target.position.y,
            target.position.z,
            self.arena_crystals,
        );
        let k = target.position.x.floor() as i32;
        let l = target.position.z.floor() as i32;
        let d0 = k as f32 - self.position.x;
        let d1 = l as f32 - self.position.z;
        let d2 = (d0 * d0 + d1 * d1).sqrt();
        let d3 = (0.4f32 + d2 / 80.0 - 1.0).min(10.0);
        let i1 = (target.position.y + d3).floor() as i32;
        self.strafe_path =
            dragon_find_path(&nodes, i, j, Some([k, i1, l]), self.arena_crystals);
        if let Some(path) = self.strafe_path.as_mut() {
            path.advance();
        }
        if let Some(location) =
            navigate_to_next_path_node(&mut self.strafe_path, &mut self.rng)
        {
            self.strafe_target_location = Some(location);
        }
    }

    /// `DragonChargePlayerPhase.setTarget(Vec3)`.
    pub fn set_charge_target(&mut self, target: Vector3<f32>) {
        self.charge_target_location = Some(target);
    }

    /// Les 24 nœuds du graphe de vol (`EnderDragon.nodes`).
    pub fn dragon_nodes(&self) -> [DragonNode; DRAGON_NODE_COUNT] {
        dragon_build_nodes(self.perch)
    }

    /// `EnderDragon.findClosestNode()` (combat/cristaux du dernier contexte).
    pub fn find_closest_node(&self) -> usize {
        self.find_closest_node_at(self.position.x, self.position.y, self.position.z)
    }

    /// `EnderDragon.findClosestNode(double, double, double)`.
    pub fn find_closest_node_at(&self, x: f32, y: f32, z: f32) -> usize {
        let nodes = self.dragon_nodes();
        dragon_find_closest_node_at(&nodes, x, y, z, self.arena_crystals)
    }

    /// `EnderDragon.findPath(int, int, Node)` : A* sur les 24 nœuds, avec un
    /// nœud cible supplémentaire optionnel (`extra_target`).
    pub fn find_path(
        &self,
        from: usize,
        to: usize,
        extra_target: Option<[i32; 3]>,
    ) -> Option<DragonPath> {
        let nodes = self.dragon_nodes();
        dragon_find_path(&nodes, from, to, extra_target, self.arena_crystals)
    }

    /// AABB globale du dragon (`EntityType.ENDER_DRAGON` : 16 × 8).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            DRAGON_WIDTH,
            DRAGON_HEIGHT,
        )
    }

    /// Vecteur unitaire horizontal « avant » (lacet 0 = -Z).
    pub fn forward(&self) -> Vector3<f32> {
        let rad = self.yaw.to_radians();
        Vector3::new(rad.sin(), 0.0, -rad.cos())
    }

    /// Vecteur unitaire horizontal « droite ».
    pub fn right(&self) -> Vector3<f32> {
        let rad = self.yaw.to_radians();
        Vector3::new(rad.cos(), 0.0, rad.sin())
    }

    /// Centre d'une partie (utile pour les tests et le rendu simplifié).
    pub fn part_center(&self, part: DragonPart) -> Vector3<f32> {
        let f = self.forward();
        let r = self.right();
        match part {
            DragonPart::Head => self.position + f * 6.5 + Vector3::new(0.0, 1.5, 0.0),
            DragonPart::Neck => self.position + f * 5.5 + Vector3::new(0.0, 2.0, 0.0),
            DragonPart::Body => self.position + f * 0.5 + Vector3::new(0.0, 1.5, 0.0),
            DragonPart::Tail => self.position - f * 3.5 + Vector3::new(0.0, 1.25, 0.0),
            DragonPart::WingLeft => self.position + r * 4.5 + Vector3::new(0.0, 3.0, 0.0),
            DragonPart::WingRight => self.position - r * 4.5 + Vector3::new(0.0, 3.0, 0.0),
        }
    }

    /// AABB d'une partie (`EnderDragonPart` : tête 1×1, corps 5×3, ailes 4×2…).
    pub fn part_aabb(&self, part: DragonPart) -> Aabb {
        let c = self.part_center(part);
        let (w, h) = match part {
            DragonPart::Head => (1.0, 1.0),
            DragonPart::Neck => (3.0, 3.0),
            DragonPart::Body => (5.0, 3.0),
            DragonPart::Tail => (2.0, 2.0),
            DragonPart::WingLeft | DragonPart::WingRight => (4.0, 2.0),
        };
        Aabb::new(Point3::new(c.x, c.y - h * 0.5, c.z), w, h)
    }

    /// Toutes les hitboxes (ordre de `DragonPart::ALL`).
    pub fn hitboxes(&self) -> [(DragonPart, Aabb); 6] {
        [
            (DragonPart::Head, self.part_aabb(DragonPart::Head)),
            (DragonPart::Body, self.part_aabb(DragonPart::Body)),
            (DragonPart::WingLeft, self.part_aabb(DragonPart::WingLeft)),
            (DragonPart::WingRight, self.part_aabb(DragonPart::WingRight)),
            (DragonPart::Neck, self.part_aabb(DragonPart::Neck)),
            (DragonPart::Tail, self.part_aabb(DragonPart::Tail)),
        ]
    }

    /// Partie touchée par un point (priorité tête > corps > ailes > cou > queue).
    pub fn hit_part(&self, point: Vector3<f32>) -> Option<DragonPart> {
        DragonPart::ALL
            .iter()
            .copied()
            .find(|part| aabb_contains(&self.part_aabb(*part), point))
    }

    /// Partie touchée par une AABB (attaque de zone).
    pub fn hit_part_aabb(&self, other: &Aabb) -> Option<DragonPart> {
        DragonPart::ALL
            .iter()
            .copied()
            .find(|part| self.part_aabb(*part).intersects(other))
    }

    /// Position de la tête (origine des boules de feu / du souffle).
    pub fn head_position(&self) -> Vector3<f32> {
        self.part_center(DragonPart::Head)
    }

    /// `EnderDragon.inWall` : résultat du dernier `checkWalls`.
    pub fn in_wall(&self) -> bool {
        self.in_wall
    }

    /// Met à jour `inWall` (calculé par l'App avec `checkWalls`).
    pub fn set_in_wall(&mut self, in_wall: bool) {
        self.in_wall = in_wall;
    }

    /// Applique des dégâts au corps (API simple, comme `Entity.hurt`).
    pub fn damage(&mut self, amount: f32) -> bool {
        self.damage_part(DragonPart::Body, amount)
    }

    /// Applique des dégâts à une partie (source « joueur », API simple).
    ///
    /// Délègue à [`Self::hurt_part_with_source`] avec
    /// [`DragonHurtSource::Player`], ce qui correspond aux dégâts retenus par
    /// `EnderDragon.hurt` (`source.getEntity() instanceof Player`).
    pub fn damage_part(&mut self, part: DragonPart, amount: f32) -> bool {
        self.hurt_part_with_source(part, amount, DragonHurtSource::Player)
    }

    /// Applique des dégâts à une partie depuis une source typée.
    ///
    /// Vanilla (`EnderDragon.hurt`) :
    /// 1. phase `DYING` → aucun dégât ;
    /// 2. `phase.onHurt` : `AbstractDragonSittingPhase` annule une flèche
    ///    directe (`AbstractArrow`, l'effet de bord `setSecondsOnFire(1)` sur la
    ///    flèche n'est pas modélisé) ;
    /// 3. partie autre que la tête : `amount / 4 + min(amount, 1)` ;
    /// 4. `damage < 0.01` → retourne faux ;
    /// 5. seuls un `Player` ou le tag `ALWAYS_HURTS_ENDER_DRAGONS`
    ///    (`Explosion`) réduisent réellement les PV ; les autres sources
    ///    retournent vrai sans toucher aux PV.
    ///
    /// En position assise (`isSitting()` : `SittingFlaming`, `SittingScanning`,
    /// `SittingAttacking`, `Hovering`), les dégâts s'accumulent dans
    /// `sittingDamageReceived` et au-delà de 25 % des PV max le dragon repart
    /// (`TAKEOFF`). Un coup mortel hors position assise met la phase à
    /// `Dying` en laissant 1 PV pour l'animation.
    pub fn hurt_part_with_source(
        &mut self,
        part: DragonPart,
        amount: f32,
        source: DragonHurtSource,
    ) -> bool {
        if self.phase.is_dying() || self.dead {
            return false;
        }
        let mut damage = if amount > 0.0 { amount } else { 0.0 };
        // `DragonPhaseInstance.onHurt` : flèches directes annulées dans les
        // phases `AbstractDragonSittingPhase`.
        damage = self.phase.on_hurt(source, damage);
        if part != DragonPart::Head {
            damage = damage / 4.0 + damage.min(1.0);
        }
        if damage < 0.01 {
            return false;
        }

        let counts = matches!(
            source,
            DragonHurtSource::Player
                | DragonHurtSource::PlayerArrow
                | DragonHurtSource::Explosion
        );
        if counts {
            self.health -= damage;
            if self.phase.is_sitting() {
                // Vanilla ne passe pas en DYING depuis une phase assise :
                // le dragon est repoussé et repart. On borne à 1 PV.
                if self.health <= 0.0 {
                    self.health = 1.0;
                }
                self.sitting_damage += damage;
                if self.sitting_damage
                    > DRAGON_SITTING_DAMAGE_FRACTION * DRAGON_MAX_HEALTH
                {
                    self.sitting_damage = 0.0;
                    self.set_phase(DragonPhase::Takeoff);
                }
            } else if self.health <= 0.0 {
                self.health = 1.0;
                self.set_phase(DragonPhase::Dying);
            }
        }

        true
    }

    /// Réaction Vanilla `onCrystalDestroyed` : seule `HoldingPattern` réagit
    /// (`if (player != null && dragon.canAttack(player)) strafePlayer(player)`).
    /// Retourne vrai si la phase a changé.
    pub fn on_crystal_destroyed(&mut self, ctx: &BossContext) -> bool {
        if self.phase == DragonPhase::HoldingPattern {
            if let Some(target) = ctx.target {
                self.start_strafe(target);
                return true;
            }
        }
        false
    }

    /// `DragonHoldingPatternPhase.strafePlayer(player)`.
    fn start_strafe(&mut self, target: BossTarget) {
        self.set_phase(DragonPhase::StrafePlayer);
        self.set_strafe_target(target);
    }

    /// Un tick de serveur. Remplit les événements à appliquer par l'App.
    pub fn tick(&mut self, ctx: &BossContext) -> Vec<BossEvent> {
        let mut events = Vec::new();

        // Notifie les changements de phase faits hors tick (dégâts, API).
        self.report_phase(&mut events);

        // `LivingEntity.baseTick` puis `EnderDragon.aiStep` : quand la phase
        // `Dying` a déjà mis les PV à 0, `tickDeath` s'exécute et `aiStep`
        // prend la branche `isDeadOrDying()` (pas de `doServerTick`, pas de
        // vol). Si les PV sont encore à 1, `aiStep` exécute `doServerTick`
        // (bascule de santé selon la distance au podium) puis le vol vers
        // `DragonDeathPhase.getFlyTargetLocation()`.
        if self.phase == DragonPhase::Dying && self.health <= 0.0 {
            self.tick_death(&mut events);
            self.flush_pending_breath_dismiss(&mut events);
            self.report_phase(&mut events);
            return events;
        }

        self.tick_crystals(ctx, &mut events);
        self.tick_crystal_loss(ctx);

        if self.collision_cooldown > 0 {
            self.collision_cooldown -= 1;
        }

        self.arena_crystals = ctx.arena_crystals;
        self.target = ctx.target;
        // `EnderDragon.aiStep` : `setYRot(Mth.wrapDegrees(getYRot()))`.
        self.yaw = wrap_degrees(self.yaw);
        if ctx.podium.is_some() {
            self.podium = ctx.podium;
        }
        // `EnderDragon.aiStep` : historique `positions[posPointer] = [yRot, y]`
        // enregistré avant `doServerTick`/déplacement, avec remplissage initial
        // des 64 cases au premier tick. La branche morte ci-dessus n'y touche
        // pas (`isDeadOrDying()`).
        if self.pos_pointer < 0 {
            for slot in &mut self.positions {
                *slot = [self.yaw, self.position.y];
            }
        }
        let next = self.pos_pointer + 1;
        self.pos_pointer = if next == 64 { 0 } else { next };
        self.positions[self.pos_pointer as usize] = [self.yaw, self.position.y];
        self.phase_ticks += 1;

        // `doServerTick`, puis re-dispatch de la nouvelle phase si elle a
        // changé pendant le tick (comportement exact de `aiStep`).
        let phase_before = self.phase;
        self.tick_phase_server(ctx, &mut events);
        let fly_phase = if self.phase != phase_before {
            let new_phase = self.phase;
            self.tick_phase_server(ctx, &mut events);
            new_phase
        } else {
            self.phase
        };

        if let Some(target) = self.phase_fly_target(fly_phase) {
            let horizontal_speed =
                (self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z)
                    .sqrt();
            let fly_speed = fly_phase.fly_speed();
            let turn_speed = fly_phase.turn_speed_for(horizontal_speed);
            self.apply_phase_flight(target, fly_speed, turn_speed);
        }

        self.tick_collision(ctx, &mut events);
        self.tick_client_effects(&mut events);
        self.flush_pending_breath_dismiss(&mut events);
        self.report_phase(&mut events);
        events
    }

    /// Émulation du `doClientTick` et des sons/particules d'`aiStep` côté
    /// client (session locale unique) : rugissements, battement d'ailes et
    /// particules `DRAGON_BREATH` des phases `Landing`/`SittingFlaming`.
    fn tick_client_effects(&mut self, events: &mut Vec<BossEvent>) {
        // `EnderDragon.aiStep` : rugissement d'ambiance hors phases assises
        // (le rugissement de `SittingAttacking` vient de sa phase).
        if !self.phase.is_sitting() {
            self.growl_time -= 1;
            if self.growl_time < 0 {
                events.push(BossEvent::Sound {
                    sound: BossSound::DragonGrowl,
                    position: self.position,
                });
                self.growl_time = 200 + self.fx_rng.next_int(200) as i32;
            }
        }

        // `EnderDragon.aiStep` : `oFlapTime = flapTime` puis avance.
        self.o_flap_time = self.flap_time;
        let horizontal = (self.velocity.x * self.velocity.x
            + self.velocity.z * self.velocity.z)
            .sqrt();
        let mut f9 = 0.2 / (horizontal * 10.0 + 1.0);
        f9 *= 2.0_f32.powf(self.velocity.y);
        if self.phase.is_sitting() {
            self.flap_time += 0.1;
        } else if self.in_wall {
            self.flap_time += f9 * 0.5;
        } else {
            self.flap_time += f9;
        }
        if self.is_flapping() {
            events.push(BossEvent::Sound {
                sound: BossSound::DragonFlap,
                position: self.position,
            });
        }

        // `DragonLandingPhase.doClientTick` : 8 `DRAGON_BREATH` par tick.
        // `DragonSittingFlamingPhase.doClientTick` : 8×6 particules aux ticks
        // pairs `flameTicks < 10`.
        match self.phase {
            DragonPhase::Landing => {
                self.emit_dragon_breath_ring(events, 1, 1);
            }
            DragonPhase::SittingFlaming => {
                self.client_flame_ticks += 1;
                if self.client_flame_ticks % 2 == 0 && self.client_flame_ticks < 10 {
                    self.emit_dragon_breath_ring(events, 6, 0);
                }
            }
            _ => {}
        }
    }

    /// Anneau de 8 directions autour de la tête (`getHeadLookVector` tourné de
    /// `-π/4`, puis de `0.19634955` rad par itération) : `Landing` tire 1
    /// particule par direction (`DRAGON_BREATH` avec `-dir*0.08` et la vitesse
    /// du dragon), `SittingFlaming` en tire `inner` (6) par direction avec
    /// `x/z = -dir*0.08*j` et `y = -dir.y*0.6`.
    fn emit_dragon_breath_ring(
        &mut self,
        events: &mut Vec<BossEvent>,
        inner: usize,
        _mode: usize,
    ) {
        let mut dir = normalize_or_zero(self.head_look_vector());
        dir = rotate_y(dir, -std::f32::consts::FRAC_PI_4);
        let head = self.head_position();
        let velocity = self.velocity;
        for _ in 0..8 {
            let p = Vector3::new(
                head.x + fx_gaussian(&mut self.fx_rng) / 2.0,
                head.y + fx_gaussian(&mut self.fx_rng) / 2.0,
                head.z + fx_gaussian(&mut self.fx_rng) / 2.0,
            );
            if inner == 1 {
                events.push(BossEvent::Particle {
                    particle: BossParticleKind::DragonBreath,
                    position: p,
                    velocity: Vector3::new(
                        -dir.x * 0.08 + velocity.x,
                        -dir.y * 0.3 + velocity.y,
                        -dir.z * 0.08 + velocity.z,
                    ),
                });
            } else {
                for j in 0..inner {
                    let jf = j as f32;
                    events.push(BossEvent::Particle {
                        particle: BossParticleKind::DragonBreath,
                        position: p,
                        velocity: Vector3::new(
                            -dir.x * 0.08 * jf,
                            -dir.y * 0.6,
                            -dir.z * 0.08 * jf,
                        ),
                    });
                }
            }
            dir = rotate_y(dir, 0.196_349_55);
        }
    }

    /// Applique `doServerTick` de la phase courante.
    fn tick_phase_server(&mut self, ctx: &BossContext, events: &mut Vec<BossEvent>) {
        match self.phase {
            DragonPhase::HoldingPattern => self.tick_holding_pattern(ctx),
            DragonPhase::StrafePlayer => self.tick_strafe_player(ctx, events),
            DragonPhase::LandingApproach => self.tick_landing_approach(ctx),
            DragonPhase::Landing => self.tick_landing(),
            DragonPhase::Takeoff => self.tick_takeoff(),
            DragonPhase::SittingFlaming => self.tick_sitting_flaming(events),
            DragonPhase::SittingScanning => self.tick_sitting_scanning(ctx),
            DragonPhase::SittingAttacking => self.tick_sitting_attacking(events),
            DragonPhase::ChargingPlayer => self.tick_charging_player(),
            DragonPhase::Dying => self.tick_dying_phase(ctx),
            DragonPhase::Hovering => self.tick_hovering(),
        }
    }

    /// Émet `PhaseChanged` si la phase courante n'a pas encore été publiée.
    fn report_phase(&mut self, events: &mut Vec<BossEvent>) {
        if self.phase != self.notified_phase {
            self.notified_phase = self.phase;
            events.push(BossEvent::PhaseChanged {
                phase: BossPhase::Dragon(self.phase),
            });
        }
    }

    fn tick_crystals(&mut self, ctx: &BossContext, events: &mut Vec<BossEvent>) {
        let was_active = self.crystals.active;
        self.crystals.active = false;
        self.crystals.source = None;

        if self.health >= DRAGON_MAX_HEALTH {
            self.crystals.ticks_since_heal = 0;
            return;
        }

        let nearest = ctx
            .crystals
            .iter()
            .filter(|c| c.alive)
            .filter(|c| {
                distance_sq(c.position, self.position)
                    <= DRAGON_CRYSTAL_RADIUS * DRAGON_CRYSTAL_RADIUS
            })
            .min_by(|a, b| {
                distance_sq(a.position, self.position)
                    .partial_cmp(&distance_sq(b.position, self.position))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

        if let Some(crystal) = nearest {
            self.crystals.active = true;
            self.crystals.source = Some(crystal.position);
            if !was_active {
                self.crystals.ticks_since_heal = 0;
            }
            self.crystals.ticks_since_heal += 1;
            if self.crystals.ticks_since_heal >= DRAGON_CRYSTAL_HEAL_INTERVAL {
                self.crystals.ticks_since_heal = 0;
                let amount = DRAGON_CRYSTAL_HEAL_AMOUNT.min(DRAGON_MAX_HEALTH - self.health);
                if amount > 0.0 {
                    self.health += amount;
                    self.crystals.healed += amount;
                    events.push(BossEvent::Heal { amount });
                }
            }
        } else {
            self.crystals.ticks_since_heal = 0;
        }
    }

    fn tick_crystal_loss(&mut self, ctx: &BossContext) {
        let alive = ctx.crystals.iter().filter(|c| c.alive).count();
        if alive < self.last_crystal_count && self.phase == DragonPhase::HoldingPattern {
            if let Some(target) = ctx.target {
                self.start_strafe(target);
            }
        }
        self.last_crystal_count = alive;
    }

    /// `getCrystalsAlive()` effectif pour les décisions de `HoldingPattern`
    /// (`arena_crystals` du combat, sinon cristaux vivants du contexte).
    fn effective_crystals_alive(&self) -> i32 {
        self.arena_crystals
            .unwrap_or(self.last_crystal_count as i32)
            .max(0)
    }

    // ── HoldingPattern ───────────────────────────────────────────────────

    fn tick_holding_pattern(&mut self, ctx: &BossContext) {
        let d0 = match self.holding_target {
            None => 0.0,
            Some(target) => distance_sq(target, self.position),
        };
        if d0 < 100.0 || d0 > 22500.0 {
            self.holding_find_new_target(ctx);
        }
    }

    /// `DragonHoldingPatternPhase.findNewTarget()`.
    fn holding_find_new_target(&mut self, ctx: &BossContext) {
        let path_done = self
            .holding_path
            .as_ref()
            .map(|path| path.is_done())
            .unwrap_or(false);
        if path_done {
            let crystals_i = self.effective_crystals_alive();
            // `random.nextInt(crystalsAlive + 3) == 0` → atterrissage.
            if self.rng.next_int((crystals_i + 3) as u32) == 0 {
                self.set_phase(DragonPhase::LandingApproach);
                return;
            }
            if let Some(target) = ctx.target {
                // `d0 = blockpos.distToCenterSqr(player.position()) / 512.0`
                // (podium approximé par `perch`).
                let d0 = distance_sq(self.perch, target.position) / 512.0;
                let bound = ((d0 + 2.0) as i64).clamp(1, u32::MAX as i64) as u32;
                if self.rng.next_int(bound) == 0
                    || self.rng.next_int((crystals_i + 2) as u32) == 0
                {
                    self.start_strafe(target);
                    return;
                }
            }
        }

        if self
            .holding_path
            .as_ref()
            .map(|path| path.is_done())
            .unwrap_or(true)
        {
            let nodes = self.dragon_nodes();
            let j = dragon_find_closest_node_at(
                &nodes,
                self.position.x,
                self.position.y,
                self.position.z,
                self.arena_crystals,
            );
            let mut k = j as i32;
            if self.rng.next_int(8) == 0 {
                self.holding_clockwise = !self.holding_clockwise;
                k = j as i32 + 6;
            }
            if self.holding_clockwise {
                k += 1;
            } else {
                k -= 1;
            }
            // `if (dragonFight != null && getCrystalsAlive() >= 0)`
            if self.arena_crystals.is_some() {
                k %= 12;
                if k < 0 {
                    k += 12;
                }
            } else {
                k -= 12;
                k &= 7;
                k += 12;
            }
            self.holding_path =
                dragon_find_path(&nodes, j, k as usize, None, self.arena_crystals);
            if let Some(path) = self.holding_path.as_mut() {
                path.advance();
            }
        }

        if let Some(location) =
            navigate_to_next_path_node(&mut self.holding_path, &mut self.rng)
        {
            self.holding_target = Some(location);
        }
    }

    // ── StrafePlayer ─────────────────────────────────────────────────────

    fn tick_strafe_player(&mut self, _ctx: &BossContext, events: &mut Vec<BossEvent>) {
        let Some(attack_target) = self.strafe_attack_target else {
            // `DragonStrafePlayerPhase.doServerTick` : sans cible → holding.
            self.set_phase(DragonPhase::HoldingPattern);
            return;
        };

        if self
            .strafe_path
            .as_ref()
            .map(|path| path.is_done())
            .unwrap_or(false)
        {
            let d0 = attack_target.position.x;
            let d1 = attack_target.position.z;
            let d2 = d0 - self.position.x;
            let d3 = d1 - self.position.z;
            let d4 = (d2 * d2 + d3 * d3).sqrt();
            let d5 = (0.4f32 + d4 / 80.0 - 1.0).min(10.0);
            self.strafe_target_location =
                Some(Vector3::new(d0, attack_target.position.y + d5, d1));
        }

        let d12 = match self.strafe_target_location {
            None => 0.0,
            Some(target) => distance_sq(target, self.position),
        };
        if d12 < 100.0 || d12 > 22500.0 {
            self.strafe_find_new_target();
        }

        if distance_sq(attack_target.position, self.position) < 4096.0 {
            // `hasLineOfSight(attackTarget)` : vrai sans monde (écart documenté).
            self.fireball_charge += 1;
            let dx = attack_target.position.x - self.position.x;
            let dz = attack_target.position.z - self.position.z;
            let vec31 = normalize_or_zero(Vector3::new(dx, 0.0, dz));
            let yaw_rad = self.yaw.to_radians();
            let vec3 = normalize_or_zero(Vector3::new(yaw_rad.sin(), 0.0, -yaw_rad.cos()));
            let f1 = vec3.dot(vec31);
            let mut f = f1.acos().to_degrees();
            f += 0.5;
            if self.fireball_charge >= DRAGON_FIREBALL_CHARGE && f >= 0.0 && f < 10.0 {
                // `Vec3 vec32 = dragon.getViewVector(1.0F)` (xRot = 0) :
                // (-sin(yaw), 0, cos(yaw)) ; `head` est `EnderDragon.head`.
                let view = Vector3::new(-yaw_rad.sin(), 0.0, yaw_rad.cos());
                let head = self.head_position();
                // `d6 = head.x - view.x * 1.0`, `d7 = head.getY(0.5) + 0.5`,
                // `d8 = head.z - view.z * 1.0`. Notre `head_position()` place
                // le centre de la boîte de tête à +1.5 ; `head.getY(0.5)+0.5`
                // tombe à +1.0 au-dessus des pieds (approximation documentée).
                let origin = Vector3::new(head.x - view.x, head.y - 0.5, head.z - view.z);
                // `attackTarget.getY(0.5D)` : joueur 1.8 de haut → +0.9.
                let target_mid = Vector3::new(
                    attack_target.position.x,
                    attack_target.position.y + 0.9,
                    attack_target.position.z,
                );
                let direction = normalize_or_zero(target_mid - origin);
                events.push(BossEvent::SpawnProjectile {
                    projectile: BossProjectile::DragonFireball,
                    origin,
                    direction,
                });
                events.push(BossEvent::Sound {
                    sound: BossSound::DragonFireball,
                    position: self.position,
                });
                self.fireball_charge = 0;
                if let Some(path) = self.strafe_path.as_mut() {
                    while !path.is_done() {
                        path.advance();
                    }
                }
                self.set_phase(DragonPhase::HoldingPattern);
                return;
            }
        } else if self.fireball_charge > 0 {
            self.fireball_charge -= 1;
        }
    }

    /// `DragonStrafePlayerPhase.findNewTarget()`.
    fn strafe_find_new_target(&mut self) {
        if self
            .strafe_path
            .as_ref()
            .map(|path| path.is_done())
            .unwrap_or(true)
        {
            let nodes = self.dragon_nodes();
            let i = dragon_find_closest_node_at(
                &nodes,
                self.position.x,
                self.position.y,
                self.position.z,
                self.arena_crystals,
            );
            let mut j = i as i32;
            if self.rng.next_int(8) == 0 {
                self.strafe_clockwise = !self.strafe_clockwise;
                j = i as i32 + 6;
            }
            if self.strafe_clockwise {
                j += 1;
            } else {
                j -= 1;
            }
            if self.arena_crystals.is_some() && self.arena_crystals.unwrap_or(0) > 0 {
                j %= 12;
                if j < 0 {
                    j += 12;
                }
            } else {
                j -= 12;
                j &= 7;
                j += 12;
            }
            self.strafe_path =
                dragon_find_path(&nodes, i, j as usize, None, self.arena_crystals);
            if let Some(path) = self.strafe_path.as_mut() {
                path.advance();
            }
        }

        if let Some(location) =
            navigate_to_next_path_node(&mut self.strafe_path, &mut self.rng)
        {
            self.strafe_target_location = Some(location);
        }
    }

    // ── LandingApproach ──────────────────────────────────────────────────

    fn tick_landing_approach(&mut self, ctx: &BossContext) {
        let d0 = match self.landing_approach_target {
            None => 0.0,
            Some(target) => distance_sq(target, self.position),
        };
        if d0 < 100.0 || d0 > 22500.0 {
            self.landing_approach_find_new_target(ctx);
        }
    }

    /// `DragonLandingApproachPhase.findNewTarget()`.
    fn landing_approach_find_new_target(&mut self, ctx: &BossContext) {
        if self
            .landing_approach_path
            .as_ref()
            .map(|path| path.is_done())
            .unwrap_or(true)
        {
            let nodes = self.dragon_nodes();
            let i = dragon_find_closest_node_at(
                &nodes,
                self.position.x,
                self.position.y,
                self.position.z,
                self.arena_crystals,
            );
            let block_y = self.perch.y.floor() as i32;
            let j = if let Some(target) = ctx.target {
                // `vec3 = new Vec3(player.x, 0, player.z).normalize()`
                let vec3 =
                    normalize_or_zero(Vector3::new(target.position.x, 0.0, target.position.z));
                dragon_find_closest_node_at(
                    &nodes,
                    -vec3.x * 40.0,
                    105.0,
                    -vec3.z * 40.0,
                    self.arena_crystals,
                )
            } else {
                dragon_find_closest_node_at(
                    &nodes,
                    40.0,
                    block_y as f32,
                    0.0,
                    self.arena_crystals,
                )
            };
            let block_x = self.perch.x.floor() as i32;
            let block_z = self.perch.z.floor() as i32;
            self.landing_approach_path = dragon_find_path(
                &nodes,
                i,
                j,
                Some([block_x, block_y, block_z]),
                self.arena_crystals,
            );
            if let Some(path) = self.landing_approach_path.as_mut() {
                path.advance();
            }
        }

        if let Some(location) =
            navigate_to_next_path_node(&mut self.landing_approach_path, &mut self.rng)
        {
            self.landing_approach_target = Some(location);
        }
        if self
            .landing_approach_path
            .as_ref()
            .map(|path| path.is_done())
            .unwrap_or(false)
        {
            self.set_phase(DragonPhase::Landing);
        }
    }

    // ── Landing ──────────────────────────────────────────────────────────

    fn tick_landing(&mut self) {
        if self.landing_target.is_none() {
            // `Vec3.atBottomCenterOf(getHeightmapPos(MOTION_BLOCKING_NO_LEAVES,
            // podium))` : notre `perch` joue ce rôle.
            self.landing_target = Some(self.perch);
        }
        if let Some(target) = self.landing_target {
            if distance_sq(target, self.position) < 1.0 {
                // `getPhase(SITTING_FLAMING).resetFlameCount()`
                self.flame_count = 0;
                self.set_phase(DragonPhase::SittingScanning);
            }
        }
    }

    // ── Takeoff ──────────────────────────────────────────────────────────

    fn tick_takeoff(&mut self) {
        if !self.takeoff_first_tick && self.takeoff_path.is_some() {
            // `!blockpos.closerToCenterThan(position, 10.0)`
            if !(distance_sq(self.perch, self.position)
                < DRAGON_TAKEOFF_DISTANCE * DRAGON_TAKEOFF_DISTANCE)
            {
                self.set_phase(DragonPhase::HoldingPattern);
            }
        } else {
            self.takeoff_first_tick = false;
            self.takeoff_find_new_target();
        }
    }

    /// `DragonTakeoffPhase.findNewTarget()`.
    fn takeoff_find_new_target(&mut self) {
        let nodes = self.dragon_nodes();
        let i = dragon_find_closest_node_at(
            &nodes,
            self.position.x,
            self.position.y,
            self.position.z,
            self.arena_crystals,
        );
        let vec3 = self.head_look_vector();
        let j = dragon_find_closest_node_at(
            &nodes,
            -vec3.x * 40.0,
            105.0,
            -vec3.z * 40.0,
            self.arena_crystals,
        );
        let mut jj = j as i32;
        if self.arena_crystals.is_some() && self.arena_crystals.unwrap_or(0) > 0 {
            jj %= 12;
            if jj < 0 {
                jj += 12;
            }
        } else {
            jj -= 12;
            jj &= 7;
            jj += 12;
        }
        self.takeoff_path =
            dragon_find_path(&nodes, i, jj as usize, None, self.arena_crystals);
        self.takeoff_navigate_to_next_path_node();
    }

    /// `DragonTakeoffPhase.navigateToNextPathNode()` : avance deux fois.
    fn takeoff_navigate_to_next_path_node(&mut self) {
        let node = {
            let Some(path) = self.takeoff_path.as_mut() else {
                return;
            };
            path.advance();
            if path.is_done() {
                return;
            }
            let Some(node) = path.next_node_pos() else {
                return;
            };
            path.advance();
            node
        };
        let node_y = node.y as f32;
        let mut d0;
        loop {
            d0 = node_y + self.rng.next_f32() * 20.0;
            if d0 >= node_y {
                break;
            }
        }
        self.takeoff_target = Some(Vector3::new(node.x as f32, d0, node.z as f32));
    }

    /// `EnderDragon.getHeadLookVector(1.0F)` (xRot courant = 0).
    fn head_look_vector(&self) -> Vector3<f32> {
        let x_rot = if matches!(
            self.phase,
            DragonPhase::Landing | DragonPhase::Takeoff
        ) {
            let f = (distance_sq(self.perch, self.position).sqrt() / 4.0).max(1.0);
            let f1 = 6.0 / f;
            -f1 * 1.5 * 5.0
        } else if self.phase.is_sitting() {
            -45.0
        } else {
            0.0
        };
        let x = x_rot.to_radians();
        let yaw = -self.yaw.to_radians();
        // `Entity.calculateViewVector(xRot, yRot)`.
        Vector3::new(yaw.sin() * x.cos(), -x.sin(), yaw.cos() * x.cos())
    }

    // ── Dying ────────────────────────────────────────────────────────────

    /// `DragonDeathPhase.doServerTick()` : au premier tick de la phase, cible
    /// = bas-centre du podium (`Vec3.atBottomCenterOf(getHeightmapPos(
    /// MOTION_BLOCKING, EndPodiumFeature.getLocation(fightOrigin)))`, fourni
    /// par `BossContext::podium`, repli `perch`) ; puis santé = 1 si la
    /// distance² au podium est dans `[100, 22500]` sans collision
    /// horizontale/verticale (le dragon du moteur est `noPhysics` : les deux
    /// collisions sont supposées fausses, écart documenté), sinon 0.
    fn tick_dying_phase(&mut self, ctx: &BossContext) {
        if self.death_target.is_none() {
            let target = ctx.podium.unwrap_or(self.perch);
            self.death_target = Some(target);
        }
        let d0 = distance_sq(self.death_target.unwrap(), self.position);
        if !(d0 < 100.0) && !(d0 > 22500.0) {
            self.health = 1.0;
        } else {
            self.health = 0.0;
        }
    }

    // ── Sitting phases ───────────────────────────────────────────────────

    /// `DragonSittingFlamingPhase.doServerTick()`.
    fn tick_sitting_flaming(&mut self, events: &mut Vec<BossEvent>) {
        self.flame_ticks += 1;
        if self.flame_ticks >= DRAGON_FLAME_DURATION {
            if self.flame_count >= DRAGON_FLAME_ATTACKS_COUNT {
                self.set_phase(DragonPhase::Takeoff);
            } else {
                self.set_phase(DragonPhase::SittingScanning);
            }
        } else if self.flame_ticks == DRAGON_FLAME_WARMUP_TIME {
            let head = self.head_position();
            let direction = normalize_or_zero(Vector3::new(
                head.x - self.position.x,
                0.0,
                head.z - self.position.z,
            ));
            // L'App crée le nuage `dragon_breath_cloud` (rayon 5, durée 200,
            // waitTime 20, HARM I) à partir de l'événement.
            self.breath_cloud_active = true;
            events.push(BossEvent::BreathAttack {
                origin: head,
                direction,
            });
        }
    }

    /// `DragonSittingScanningPhase.doServerTick()`.
    fn tick_sitting_scanning(&mut self, ctx: &BossContext) {
        self.scanning_time += 1;
        let scan_target = ctx.target.filter(|target| {
            distance_sq(target.position, self.position)
                <= DRAGON_SCANNING_ATTACK_RANGE * DRAGON_SCANNING_ATTACK_RANGE
                && (target.position.y - self.position.y).abs() <= DRAGON_SCANNING_ATTACK_Y_RANGE
        });
        if let Some(target) = scan_target {
            if self.scanning_time > DRAGON_SCANNING_ATTACK_TICKS {
                self.set_phase(DragonPhase::SittingAttacking);
            } else {
                let dx = target.position.x - self.position.x;
                let dz = target.position.z - self.position.z;
                let vec3 = normalize_or_zero(Vector3::new(dx, 0.0, dz));
                let yaw_rad = self.yaw.to_radians();
                let vec31 =
                    normalize_or_zero(Vector3::new(yaw_rad.sin(), 0.0, -yaw_rad.cos()));
                let f = vec31.dot(vec3);
                let f1 = f.acos().to_degrees() + 0.5;
                if f1 < 0.0 || f1 > 10.0 {
                    let head = self.head_position();
                    let d0 = target.position.x - head.x;
                    let d1 = target.position.z - head.z;
                    let d2 = wrap_degrees(180.0 - d0.atan2(d1).to_degrees() - self.yaw)
                        .clamp(-100.0, 100.0);
                    self.y_rot_a *= 0.8;
                    let mut f2 = (d0 * d0 + d1 * d1).sqrt() + 1.0;
                    let f3 = f2;
                    if f2 > 40.0 {
                        f2 = 40.0;
                    }
                    self.y_rot_a += d2 * (DRAGON_TURN_SPEED_FACTOR / f2 / f3);
                    self.yaw += self.y_rot_a;
                }
            }
        } else if self.scanning_time >= DRAGON_SCANNING_IDLE_TICKS {
            let charge_target = ctx.target.filter(|target| {
                distance_sq(target.position, self.position)
                    <= DRAGON_SCANNING_CHARGE_RANGE * DRAGON_SCANNING_CHARGE_RANGE
            });
            self.set_phase(DragonPhase::Takeoff);
            if let Some(target) = charge_target {
                self.set_phase(DragonPhase::ChargingPlayer);
                self.charge_target_location = Some(target.position);
            }
        }
    }

    /// `DragonSittingAttackingPhase.doServerTick()` (+ `doClientTick` : rugissement).
    fn tick_sitting_attacking(&mut self, events: &mut Vec<BossEvent>) {
        events.push(BossEvent::Sound {
            sound: BossSound::DragonGrowl,
            position: self.position,
        });
        let old = self.attacking_ticks;
        self.attacking_ticks += 1;
        if old >= DRAGON_ATTACKING_TICKS {
            self.set_phase(DragonPhase::SittingFlaming);
        }
    }

    // ── ChargingPlayer ───────────────────────────────────────────────────

    /// `DragonChargePlayerPhase.doServerTick()`.
    fn tick_charging_player(&mut self) {
        let Some(target) = self.charge_target_location else {
            self.set_phase(DragonPhase::HoldingPattern);
            return;
        };
        if self.charge_time_since_charge > 0 {
            let old = self.charge_time_since_charge;
            self.charge_time_since_charge += 1;
            if old >= DRAGON_CHARGE_RECOVERY_TIME {
                self.set_phase(DragonPhase::HoldingPattern);
                return;
            }
        }
        let d0 = distance_sq(target, self.position);
        if d0 < 100.0 || d0 > 22500.0 {
            self.charge_time_since_charge += 1;
        }
    }

    // ── Hovering ─────────────────────────────────────────────────────────

    /// `DragonHoverPhase.doServerTick()`.
    fn tick_hovering(&mut self) {
        if self.hover_target_location.is_none() {
            self.hover_target_location = Some(self.position);
        }
    }

    // ── Vol (`EnderDragon.aiStep`, branche serveur) ──────────────────────

    /// Mouvement vers `getFlyTargetLocation()` avec `getFlySpeed()` et
    /// `getTurnSpeed()` (portage de `EnderDragon.aiStep`).
    fn apply_phase_flight(&mut self, target: Vector3<f32>, fly_speed: f32, turn_speed: f32) {
        let d7 = target.x - self.position.x;
        let d8 = target.y - self.position.y;
        let d9 = target.z - self.position.z;
        let d3 = d7 * d7 + d8 * d8 + d9 * d9;
        let f4 = fly_speed;
        let d4 = (d7 * d7 + d9 * d9).sqrt();
        let d8_adj = if d4 > 0.0 {
            (d8 / d4).clamp(-f4, f4)
        } else {
            d8
        };

        self.velocity.y += d8_adj * 0.01;
        self.yaw = wrap_degrees(self.yaw);
        let vec31 = normalize_or_zero(target - self.position);
        let yaw_rad = self.yaw.to_radians();
        let vec32 = normalize_or_zero(Vector3::new(
            yaw_rad.sin(),
            self.velocity.y,
            -yaw_rad.cos(),
        ));
        let f5 = ((vec32.dot(vec31) + 0.5) / 1.5).max(0.0);
        if d7.abs() > 1.0e-5 || d9.abs() > 1.0e-5 {
            let f6 = wrap_degrees(180.0 - d7.atan2(d9).to_degrees() - self.yaw)
                .clamp(-50.0, 50.0);
            self.y_rot_a *= 0.8;
            self.y_rot_a += f6 * turn_speed;
            self.yaw += self.y_rot_a * 0.1;
        }

        let f19 = 2.0 / (d3 + 1.0);
        let amount = 0.06 * (f5 * f19 + (1.0 - f19));
        // `moveRelative(amount, new Vec3(0, 0, -1))` : rotation par le yaw.
        let (sin_yaw, cos_yaw) = (yaw_rad.sin(), yaw_rad.cos());
        self.velocity.x += amount * sin_yaw;
        self.velocity.z -= amount * cos_yaw;
        if self.in_wall {
            self.position += self.velocity * 0.8;
        } else {
            self.position += self.velocity;
        }

        let vec33 = normalize_or_zero(self.velocity);
        let d5 = 0.8 + 0.15 * (vec33.dot(vec32) + 1.0) / 2.0;
        self.velocity.x *= d5;
        self.velocity.y *= 0.91;
        self.velocity.z *= d5;
    }

    fn tick_collision(&mut self, ctx: &BossContext, events: &mut Vec<BossEvent>) {
        if self.collision_cooldown > 0 || self.phase.is_sitting() {
            return;
        }
        let Some(target) = ctx.target else {
            return;
        };

        let target_box = Aabb::new(
            Point3::new(target.position.x, target.position.y, target.position.z),
            0.6,
            1.8,
        );
        let head = inflate(&self.part_aabb(DragonPart::Head), 1.0, 1.0, 1.0);

        let (amount, part) = if head.intersects(&target_box) {
            (DRAGON_HEAD_DAMAGE, DragonPart::Head)
        } else {
            let wing_left = inflate(&self.part_aabb(DragonPart::WingLeft), 4.0, 2.0, 4.0)
                .offset(Vector3::new(0.0, -2.0, 0.0));
            let wing_right = inflate(&self.part_aabb(DragonPart::WingRight), 4.0, 2.0, 4.0)
                .offset(Vector3::new(0.0, -2.0, 0.0));
            if wing_left.intersects(&target_box) || wing_right.intersects(&target_box) {
                (DRAGON_WING_DAMAGE, DragonPart::WingLeft)
            } else {
                return;
            }
        };

        let center = self.part_center(DragonPart::Body);
        let dx = target.position.x - center.x;
        let dz = target.position.z - center.z;
        let len = (dx * dx + dz * dz).sqrt().max(0.1);
        let knockback = Vector3::new(dx / len * 4.0, 0.2, dz / len * 4.0);

        events.push(BossEvent::CollisionDamage {
            target: target.position,
            amount,
            knockback,
        });
        events.push(BossEvent::Sound {
            sound: BossSound::DragonGrowl,
            position: self.position,
        });
        let _ = part;
        self.collision_cooldown = DRAGON_COLLISION_COOLDOWN;
    }

    fn tick_death(&mut self, events: &mut Vec<BossEvent>) {
        self.death_ticks += 1;
        self.o_flap_time = self.flap_time;
        self.velocity = Vector3::new(0.0, 0.0, 0.0);

        if self.death_ticks == 1 {
            events.push(BossEvent::Sound {
                sound: BossSound::DragonDeath,
                position: self.position,
            });
        }
        // `EnderDragon.tickDeath` : `levelEvent 1028` (mort) puis, de 180 à
        // 200 inclus, un `EXPLOSION_EMITTER` par tick avec décalages
        // `(rand−0.5)×8`, `(rand−0.5)×4`, `(rand−0.5)×8` et `y + 2`.
        if (180..=200).contains(&self.death_ticks) {
            let f = (self.fx_rng.next_f32() - 0.5) * 8.0;
            let f1 = (self.fx_rng.next_f32() - 0.5) * 4.0;
            let f2 = (self.fx_rng.next_f32() - 0.5) * 8.0;
            events.push(BossEvent::Particle {
                particle: BossParticleKind::ExplosionEmitter,
                position: self.position + Vector3::new(f, 2.0 + f1, f2),
                velocity: Vector3::new(0.0, 0.0, 0.0),
            });
        }
        // `this.move(MoverType.SELF, new Vec3(0.0D, 0.1D, 0.0D))` (noPhysics).
        self.position.y += 0.1;
        // `tickDeath` : XP fractionné — tant que `deathTime > 150` et
        // `% 5 == 0`, `ExperienceOrb.award(floor(i × 0.08F))` (sous doMobLoot,
        // filtré par l'App).
        if self.death_ticks > 150 && self.death_ticks % 5 == 0 {
            let amount = ((self.xp_reward as f32) * 0.08).floor() as i32;
            if amount > 0 {
                events.push(BossEvent::Experience { amount });
            }
        }
        if self.death_ticks >= DRAGON_DEATH_TICKS && !self.death_event_emitted {
            self.death_event_emitted = true;
            self.dead = true;
            self.health = 0.0;
            // `deathTime == 200` : `ExperienceOrb.award(floor(i × 0.2F))`.
            let final_xp = ((self.xp_reward as f32) * 0.2).floor() as i32;
            if final_xp > 0 {
                events.push(BossEvent::Experience { amount: final_xp });
            }
            events.push(BossEvent::DropItem {
                item: BossItem::DragonEgg,
                position: self.position,
            });
            events.push(BossEvent::Die { xp: 0 });
            events.push(BossEvent::Sound {
                sound: BossSound::DragonDeath,
                position: self.position,
            });
        }
    }

    /// Déplacement historique simplifié (`steer`) conservé pour compatibilité ;
    /// les phases utilisent [`Self::apply_phase_flight`] (portage `aiStep`).
    pub fn fly_towards(&mut self, target: Vector3<f32>, speed: f32) {
        steer(
            &mut self.position,
            &mut self.velocity,
            &mut self.yaw,
            target,
            speed,
        );
    }
}

/// `DragonHoldingPatternPhase.navigateToNextPathNode` /
/// `DragonStrafePlayerPhase.navigateToNextPathNode` /
/// `DragonLandingApproachPhase.navigateToNextPathNode`.
///
/// Prend le prochain nœud, avance le chemin, puis tire
/// `node.y + random.nextFloat() * 20.0` (la boucle do/while Vanilla est
/// conservée).
fn navigate_to_next_path_node(
    path: &mut Option<DragonPath>,
    rng: &mut BossRng,
) -> Option<Vector3<f32>> {
    let node = {
        let p = path.as_mut()?;
        if p.is_done() {
            return None;
        }
        let node = p.next_node_pos()?;
        p.advance();
        node
    };
    let node_y = node.y as f32;
    let mut d2;
    loop {
        d2 = node_y + rng.next_f32() * 20.0;
        if d2 >= node_y {
            break;
        }
    }
    Some(Vector3::new(node.x as f32, d2, node.z as f32))
}

// ─────────────────────────────────────────────────────────────────────────────
// Cristaux de l'End et combat du dragon (`EndDragonFight`, 1.20.1)
// ─────────────────────────────────────────────────────────────────────────────

/// Cristal de l'End (`EndCrystal`), entité non vivante.
///
/// Vanilla : `EntityType.END_CRYSTAL` (2 × 2), `time` (animation), `BeamTarget`
/// et `ShowBottom` synchronisés. Le cristal est invulnérable aux dégâts infligés
/// par le dragon (`hurt`) et, sur les piliers, peut être protégé par
/// `crystal_invulnerable` (`SpikeConfiguration`).
#[derive(Debug, Clone, PartialEq)]
pub struct EndCrystal {
    pub position: Vector3<f32>,
    pub alive: bool,
    /// `BeamTarget` (block pos) ; `None` = pas de faisceau.
    pub beam_target: Option<[i32; 3]>,
    /// `ShowBottom` (base de bedrock visible) ; faux pour un cristal posé par
    /// le joueur (`EndCrystalItem`).
    pub show_bottom: bool,
    /// `EndCrystal.time` (ticks, animation de flottement et de faisceau).
    pub time: i32,
    /// `isInvulnerable()` (piliers configurés `crystal_invulnerable`).
    pub invulnerable: bool,
    /// `isRemoved()` (cristal consommé par la séquence de respawn).
    pub removed: bool,
}

impl EndCrystal {
    /// Cristal de pilier : base visible, **aucun** faisceau initial
    /// (`EndFeatures.END_SPIKE` : `crystal_beam_target` nul ; le faisceau vers
    /// le dragon est dessiné par `EnderDragonRenderer`).
    ///
    /// `time` est laissé à 0 : le constructeur Vanilla tire
    /// `random.nextInt(100000)` depuis le RNG de l'entité ; [`DragonFight::new`]
    /// initialise ce champ de façon déterministe dans `[0, 100000)`.
    pub fn new(position: Vector3<f32>) -> Self {
        Self {
            position,
            alive: true,
            beam_target: None,
            show_bottom: true,
            time: 0,
            invulnerable: false,
            removed: false,
        }
    }

    /// Cristal posé par le joueur (`EndCrystalItem.useOn`) : sans base, sans
    /// faisceau initial.
    pub fn placed(position: Vector3<f32>) -> Self {
        Self {
            position,
            alive: true,
            beam_target: None,
            show_bottom: false,
            time: 0,
            invulnerable: false,
            removed: false,
        }
    }

    /// Fixe `EndCrystal.time` (`random.nextInt(100000)` à la création).
    pub fn with_time(mut self, time: i32) -> Self {
        self.time = time;
        self
    }

    /// `EndCrystal.tick` : `++time`. Côté serveur, l'App pose en plus un feu
    /// au `blockPosition()` si le combat de l'End existe et que le bloc est de
    /// l'air (`BaseFireBlock.getState`).
    pub fn tick(&mut self) {
        if self.alive {
            self.time = self.time.wrapping_add(1);
        }
    }

    /// `Entity.blockPosition()` : bloc contenant les pieds du cristal.
    pub fn block_position(&self) -> [i32; 3] {
        [
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        ]
    }

    /// `EndCrystal.getBoundingBox()` (2 × 2 × 2, pieds à `position`).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            END_CRYSTAL_WIDTH,
            END_CRYSTAL_HEIGHT,
        )
    }

    /// `EndCrystal.hurt` :
    /// - un cristal invulnérable ou touché par le dragon ne meurt pas ;
    /// - sinon il est retiré et, hors dégâts d'explosion, explose (puissance 6).
    ///
    /// Retourne la puissance d'explosion à appliquer (`0.0` si dégâts
    /// d'explosion ou cristal protégé).
    pub fn hurt(&mut self, from_explosion: bool, by_dragon: bool) -> Option<f32> {
        if !self.alive || self.invulnerable || by_dragon {
            return None;
        }
        self.alive = false;
        self.removed = true;
        self.beam_target = None;
        if from_explosion {
            Some(0.0)
        } else {
            Some(END_CRYSTAL_EXPLOSION_POWER)
        }
    }

    /// `EndCrystal.kill` (consommation par la séquence de respawn).
    pub fn kill(&mut self) {
        self.alive = false;
        self.removed = true;
        self.beam_target = None;
    }
}

/// Pilier de l'End tel que le combat le voit (`SpikeFeature.EndSpike`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FightSpike {
    pub center_x: i32,
    pub center_z: i32,
    pub height: i32,
    pub radius: i32,
    pub guarded: bool,
}

impl FightSpike {
    pub fn new(center_x: i32, center_z: i32, height: i32, radius: i32, guarded: bool) -> Self {
        Self {
            center_x,
            center_z,
            height,
            radius,
            guarded,
        }
    }

    /// `SpikeFeature.EndSpike.getTopBoundingBox()` :
    /// `new AABB(centerX - radius, MIN_Y, centerZ - radius,
    /// centerX + radius, MAX_Y, centerZ + radius)`.
    pub fn top_bounding_box(&self) -> Aabb {
        let r = self.radius as f32;
        Aabb {
            min: Point3::new(
                self.center_x as f32 - r,
                -2032.0,
                self.center_z as f32 - r,
            ),
            max: Point3::new(
                self.center_x as f32 + r,
                2031.0,
                self.center_z as f32 + r,
            ),
        }
    }
}

/// Étapes de `DragonRespawnAnimation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DragonRespawnAnimation {
    Start,
    PreparingToSummonPillars,
    SummoningPillars,
    SummoningDragon,
    End,
}

impl DragonRespawnAnimation {
    /// Relit l'étape persistée (`SavedDragonFight::respawn_stage`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "START" | "Start" => Some(Self::Start),
            "PREPARING_TO_SUMMON_PILLARS" | "PreparingToSummonPillars" => {
                Some(Self::PreparingToSummonPillars)
            }
            "SUMMONING_PILLARS" | "SummoningPillars" => Some(Self::SummoningPillars),
            "SUMMONING_DRAGON" | "SummoningDragon" => Some(Self::SummoningDragon),
            "END" | "End" => Some(Self::End),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DragonRespawnAnimation::Start => "START",
            DragonRespawnAnimation::PreparingToSummonPillars => {
                "PREPARING_TO_SUMMON_PILLARS"
            }
            DragonRespawnAnimation::SummoningPillars => "SUMMONING_PILLARS",
            DragonRespawnAnimation::SummoningDragon => "SUMMONING_DRAGON",
            DragonRespawnAnimation::End => "END",
        }
    }
}

/// Effet de combat à appliquer par l'app (le module reste sans `World`).
#[derive(Debug, Clone, PartialEq)]
pub enum FightEvent {
    /// `levelEvent` (3000 = portail, 3001 = rugissement/renfort des piliers).
    LevelEvent { id: i32, position: [i32; 3] },
    /// `EndCrystal.setBeamTarget`.
    SetBeam { crystal: usize, target: Option<[i32; 3]> },
    /// Cristal détruit : explosion (puissance 6 hors explosion) et retrait.
    ExplodeCrystal {
        crystal: usize,
        position: [f32; 3],
        power: f32,
    },
    /// Pilier reconstruit par `SpikeFeature.END_SPIKE` (la zone est d'abord
    /// vidée par l'explosion de puissance 5 de `DragonRespawnAnimation`).
    RebuildSpike { spike: usize },
    /// `EndPodiumFeature.place` (`active` = portail de sortie allumé).
    SpawnExitPortal { active: bool },
    /// `respawnDragon` : conversion des blocs `bedrock`/`end_portal` du motif
    /// `exitPortalPattern` centré sur `position` en `end_stone` avant
    /// `spawnExitPortal(false)`.
    ClearExitPortal { position: [i32; 3] },
    /// `EndDragonFight.setDragonKilled` : œuf au sommet du podium
    /// (`getHeightmapPos(MOTION_BLOCKING, EndPodiumFeature.getLocation(origin))`,
    /// l'App recalcule la hauteur réelle ; `position` est la valeur de repli).
    PlaceDragonEgg { position: [i32; 3] },
    /// `EndDragonFight.spawnNewGateway` (`end_gateway_delayed`).
    SpawnGateway { position: [i32; 3] },
    /// `EndDragonFight.createNewDragon` (`findOrCreateDragon` : l'App adopte
    /// un dragon déjà présent dans l'arène s'il y en a un).
    SpawnDragon { position: [f32; 3] },
    /// `EndDragonFight.scanState` : dragon orphelin sans portail de sortie
    /// actif (`enderdragon.discard()`).
    DiscardDragon,
    /// Cristal détruit et le dragon doit subir 10 dégâts à la tête.
    DragonHurt { amount: f32 },
}

/// `EndDragonFight` : état du combat du dragon de l'End.
///
/// Gère les dix cristaux des piliers, le portail de sortie, l'œuf, les
/// passerelles et `DragonRespawnAnimation` (START → PREPARING → PILLARS →
/// DRAGON → END). Le module est pur : l'app applique `FightEvent` au monde.
#[derive(Debug, Clone, PartialEq)]
pub struct DragonFight {
    /// `EndDragonFight.origin` (centre de l'île, `BlockPos.ZERO` en Vanilla).
    pub origin: [i32; 3],
    /// `portalLocation` (`None` tant que le podium n'a pas été localisé).
    pub portal_location: Option<[i32; 3]>,
    /// Cristaux de l'End (piliers + cristaux de respawn posés par le joueur).
    pub crystals: Vec<EndCrystal>,
    /// Piliers de la graine (`SpikeFeature.getSpikesForLevel`).
    pub spikes: Vec<FightSpike>,
    /// `gateways` : indices restants, mélangés à la graine (`Util.shuffle`).
    pub gateways: Vec<i32>,
    /// `previouslyKilled` : au moins un dragon tué dans ce monde.
    pub previously_killed: bool,
    /// `dragonKilled` : le dragon courant est mort.
    pub dragon_killed: bool,
    /// Étape courante de `DragonRespawnAnimation` (`None` hors séquence).
    pub respawn_stage: Option<DragonRespawnAnimation>,
    /// `respawnTime` (remis à 0 à chaque changement d'étape).
    pub respawn_time: i32,
    /// Cristaux (indices) consommés par la séquence de respawn.
    pub respawn_crystals: Vec<usize>,
    /// `needsStateScanning` (`EndDragonFight.Data`) : état reconstruit par
    /// scan au chargement tant qu'il n'a pas été sauvegardé.
    pub needs_state_scanning: bool,
    /// `dragonUUID` (`EndDragonFight.Data`) : UUID Java du dragon courant.
    pub dragon_uuid: Option<[i32; 4]>,
    /// `crystalsAlive` (`updateCrystalCount`).
    pub crystals_alive: i32,
    /// `ticksSinceCrystalsScanned`.
    pub ticks_since_crystal_scan: i32,
    /// `ticksSinceDragonSeen`.
    pub ticks_since_dragon_seen: i32,
    /// Graine du niveau (passerelles déterministes).
    pub seed: i64,
}

impl DragonFight {
    /// Crée le combat : dix cristaux aux sommets des piliers, passerelles
    /// mélangées avec la graine du niveau (`Util.shuffle(RandomSource.create(seed))`).
    pub fn new(
        seed: i64,
        origin: [i32; 3],
        portal_location: [i32; 3],
        spikes: Vec<FightSpike>,
    ) -> Self {
        let mut crystal_rng = crate::world::gen::rng::LegacyRandomSource::new(seed);
        let crystals: Vec<EndCrystal> = spikes
            .iter()
            .map(|spike| {
                // `EndCrystal` : `time = random.nextInt(100000)`.
                let time = crystal_rng.next_int_bounded(100_000);
                EndCrystal::new(Vector3::new(
                    spike.center_x as f32 + 0.5,
                    (spike.height + 1) as f32,
                    spike.center_z as f32 + 0.5,
                ))
                .with_time(time)
            })
            .collect();
        let mut gateways: Vec<i32> = (0..GATEWAY_COUNT as i32).collect();
        // `Util.shuffle` : pour i de n à 2, k = nextInt(i), échange i-1/k.
        let mut rng = crate::world::gen::rng::LegacyRandomSource::new(seed);
        for i in (2..=gateways.len()).rev() {
            let k = rng.next_int_bounded(i as i32) as usize;
            gateways.swap(i - 1, k);
        }
        let crystals_alive = crystals.len() as i32;
        Self {
            origin,
            portal_location: Some(portal_location),
            crystals,
            spikes,
            gateways,
            previously_killed: false,
            dragon_killed: false,
            respawn_stage: None,
            respawn_time: 0,
            respawn_crystals: Vec::new(),
            needs_state_scanning: true,
            dragon_uuid: None,
            crystals_alive,
            ticks_since_crystal_scan: 0,
            ticks_since_dragon_seen: 0,
            seed,
        }
    }

    /// Cristaux vivants au format attendu par [`BossContext`].
    pub fn active_crystals(&self) -> Vec<BossCrystal> {
        self.crystals
            .iter()
            .filter(|c| c.alive)
            .map(|c| BossCrystal::new(c.position, true))
            .collect()
    }

    /// `EndDragonFight.updateCrystalCount` : compte les entités `EndCrystal`
    /// **dans la `getTopBoundingBox()` de chaque pilier** (intersection AABB),
    /// et non tous les cristaux vivants de la liste : un cristal posé par le
    /// joueur hors des colonnes de piliers ne fausse plus `crystalsAlive`.
    ///
    /// Les boîtes des dix piliers réels sont disjointes (centres à 42 blocs,
    /// rayon ≤ 5) : compter l'appartenance à au moins une boîte évite un
    /// double comptage sur des piliers synthétiques qui se chevaucheraient.
    pub fn update_crystal_count(&mut self) {
        self.ticks_since_crystal_scan = 0;
        let boxes: Vec<Aabb> = self
            .spikes
            .iter()
            .map(FightSpike::top_bounding_box)
            .collect();
        let mut alive = 0i32;
        for crystal in &self.crystals {
            if !crystal.alive {
                continue;
            }
            let bbox = crystal.aabb();
            if boxes.iter().any(|spike_box| bbox.intersects(spike_box)) {
                alive += 1;
            }
        }
        self.crystals_alive = alive;
    }

    /// `EndDragonFight.resetSpikeCrystals` : pour chaque pilier, les cristaux
    /// de sa boîte supérieure redeviennent vulnérables et perdent leur
    /// faisceau.
    fn reset_spike_crystals(&mut self) {
        for spike in &self.spikes {
            let bbox = spike.top_bounding_box();
            for crystal in &mut self.crystals {
                if crystal.alive && crystal.aabb().intersects(&bbox) {
                    crystal.invulnerable = false;
                    crystal.beam_target = None;
                }
            }
        }
    }

    /// Indice du cristal vivant le plus proche de `position`, comme
    /// `EnderDragon.nearestCrystal`.
    pub fn nearest_crystal(&self, position: Vector3<f32>) -> Option<usize> {
        self.crystals
            .iter()
            .enumerate()
            .filter(|(_, c)| c.alive)
            .min_by(|(_, a), (_, b)| {
                distance_sq(a.position, position)
                    .partial_cmp(&distance_sq(b.position, position))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
    }

    /// `EndDragonFight.onCrystalDestroyed` :
    /// - pendant un respawn, détruire un des cristaux de la séquence annule
    ///   tout et rallume le portail ;
    /// - sinon met à jour le compteur et prévient le dragon (10 dégâts à la
    ///   tête si c'était son cristal le plus proche).
    pub fn on_crystal_destroyed(
        &mut self,
        index: usize,
        from_explosion: bool,
        by_dragon: bool,
        dragon_position: Option<Vector3<f32>>,
    ) -> Vec<FightEvent> {
        let Some(crystal) = self.crystals.get(index) else {
            return Vec::new();
        };
        if !crystal.alive {
            return Vec::new();
        }
        let position = crystal.position;
        // `EnderDragon.nearestCrystal` : seul le cristal le plus proche du
        // **dragon** le blesse de 10 quand il est détruit.
        let was_nearest = dragon_position
            .map(|p| self.nearest_crystal(p) == Some(index))
            .unwrap_or(true);
        let Some(power) = self.crystals[index].hurt(from_explosion, by_dragon) else {
            return Vec::new();
        };
        self.update_crystal_count();
        let mut events = vec![FightEvent::ExplodeCrystal {
            crystal: index,
            position: [position.x, position.y, position.z],
            power,
        }];

        if self.respawn_stage.is_some() && self.respawn_crystals.contains(&index) {
            self.respawn_stage = None;
            self.respawn_time = 0;
            self.respawn_crystals.clear();
            // `resetSpikeCrystals()` puis `spawnExitPortal(true)`.
            self.reset_spike_crystals();
            events.push(FightEvent::SpawnExitPortal { active: true });
            return events;
        }

        if was_nearest {
            events.push(FightEvent::DragonHurt {
                amount: DRAGON_CRYSTAL_DESTROY_DAMAGE,
            });
        }
        events
    }

    /// Ajoute un cristal posé par le joueur (`EndCrystalItem`) et renvoie son
    /// indice.
    pub fn add_placed_crystal(&mut self, position: Vector3<f32>) -> usize {
        // `new EndCrystal(level, x, y, z)` : `time = random.nextInt(100000)`.
        let mut rng = crate::world::gen::rng::LegacyRandomSource::new(
            self.seed.wrapping_add(self.crystals.len() as i64),
        );
        let time = rng.next_int_bounded(100_000);
        self.crystals
            .push(EndCrystal::placed(position).with_time(time));
        self.update_crystal_count();
        self.crystals.len() - 1
    }

    /// `EndDragonFight.setDragonKilled` : portail actif, passerelle suivante et
    /// œuf à la première mise à mort (`position` = repli `origin_y + 4` ;
    /// l'App recalcule `getHeightmapPos(MOTION_BLOCKING, podium)`).
    pub fn set_dragon_killed(&mut self) -> Vec<FightEvent> {
        if self.dragon_killed {
            return Vec::new();
        }
        let first_kill = !self.previously_killed;
        self.dragon_killed = true;
        self.previously_killed = true;
        let mut events = vec![FightEvent::SpawnExitPortal { active: true }];
        if let Some(position) = self.spawn_new_gateway() {
            // `EndDragonFight.spawnNewGateway(BlockPos)` : `levelEvent(3000, pos, 0)`
            // (son `block.end_gateway.spawn` + `EXPLOSION_EMITTER`) avant la pose.
            events.push(FightEvent::LevelEvent {
                id: 3000,
                position,
            });
            events.push(FightEvent::SpawnGateway { position });
        }
        if first_kill {
            let origin = self.portal_location.unwrap_or(self.origin);
            events.push(FightEvent::PlaceDragonEgg {
                position: [
                    origin[0],
                    origin[1] + DRAGON_EGG_HEIGHT,
                    origin[2],
                ],
            });
        }
        events
    }

    /// `EndDragonFight.spawnNewGateway` : retire le dernier index de la liste
    /// (mélangée) et calcule `floor(96·cos/sin(2·(-π + 0.15707963267948966·i)))`.
    fn spawn_new_gateway(&mut self) -> Option<[i32; 3]> {
        let i = self.gateways.pop()? as f64;
        let angle = 2.0 * (-std::f64::consts::PI + 0.157_079_632_679_489_66 * i);
        let x = (GATEWAY_DISTANCE * angle.cos()).floor() as i32;
        let z = (GATEWAY_DISTANCE * angle.sin()).floor() as i32;
        Some([x, 75, z])
    }

    /// `EndDragonFight.tryRespawn` : si le dragon est mort et que chacun des
    /// quatre côtés du portail (`portal.above(1).relative(direction, 2)`,
    /// boîte 1×1×1) intersecte l'AABB d'au moins un cristal vivant, collecte
    /// **tous** les cristaux par côté et démarre `DragonRespawnAnimation`
    /// (`respawnDragon`).
    pub fn try_respawn(&mut self) -> Vec<FightEvent> {
        if !self.dragon_killed || self.respawn_stage.is_some() {
            return Vec::new();
        }
        let mut events = Vec::new();
        let portal = match self.portal_location {
            Some(portal) => portal,
            None => {
                // `blockpos == null` → `findExitPortal()` ; le module pur ne
                // peut pas chercher le motif : on pose le podium actif à
                // l'origine (comme `spawnExitPortal(true)`).
                let portal = self.origin;
                self.portal_location = Some(portal);
                events.push(FightEvent::SpawnExitPortal { active: true });
                portal
            }
        };
        // `BlockPos blockpos1 = blockpos.above(1)`.
        let base = [portal[0], portal[1] + 1, portal[2]];
        // `Direction.Plane.HORIZONTAL` : NORTH, EAST, SOUTH, WEST.
        let horizontal = [(0, -1), (1, 0), (0, 1), (-1, 0)];
        let mut indices = Vec::with_capacity(4);
        for (dx, dz) in horizontal {
            let (tx, ty, tz) = (base[0] + dx * 2, base[1], base[2] + dz * 2);
            // `new AABB(BlockPos)` : boîte [x, x+1] × [y, y+1] × [z, z+1].
            let side_box = Aabb {
                min: Point3::new(tx as f32, ty as f32, tz as f32),
                max: Point3::new(tx as f32 + 1.0, ty as f32 + 1.0, tz as f32 + 1.0),
            };
            let mut found = false;
            for (index, crystal) in self.crystals.iter().enumerate() {
                if crystal.alive && crystal.aabb().intersects(&side_box) {
                    indices.push(index);
                    found = true;
                }
            }
            if !found {
                return events;
            }
        }

        // `respawnDragon` : conversion du motif de portail en end_stone puis
        // podium remis à l'état inactif.
        self.respawn_stage = Some(DragonRespawnAnimation::Start);
        self.respawn_time = 0;
        self.respawn_crystals = indices;
        events.push(FightEvent::ClearExitPortal { position: portal });
        events.push(FightEvent::SpawnExitPortal { active: false });
        events
    }

    /// Un tick du combat (`EndDragonFight.tick` + `DragonRespawnAnimation`).
    pub fn tick(&mut self) -> Vec<FightEvent> {
        for crystal in &mut self.crystals {
            crystal.tick();
        }
        let mut events = Vec::new();
        let mut spawned_by_respawn = false;
        let time = self.respawn_time;
        if let Some(stage) = self.respawn_stage {
            match stage {
                DragonRespawnAnimation::Start => {
                    // `START` : faisceau sur `new BlockPos(0, 128, 0)` pour
                    // les cristaux de la séquence uniquement.
                    let indices = self.respawn_crystals.clone();
                    for index in indices {
                        if let Some(crystal) = self.crystals.get_mut(index) {
                            crystal.beam_target = Some([0, DRAGON_SPAWN_Y, 0]);
                        }
                    }
                    self.advance_respawn(
                        DragonRespawnAnimation::PreparingToSummonPillars,
                        &mut events,
                    );
                }
                DragonRespawnAnimation::PreparingToSummonPillars => {
                    if time < RESPAWN_PREPARING_TICKS {
                        if time == 0 || time == 50 || time == 51 || time == 52 || time >= 95 {
                            events.push(FightEvent::LevelEvent {
                                id: 3001,
                                position: [0, DRAGON_SPAWN_Y, 0],
                            });
                        }
                        self.respawn_time += 1;
                    } else {
                        self.advance_respawn(
                            DragonRespawnAnimation::SummoningPillars,
                            &mut events,
                        );
                    }
                }
                DragonRespawnAnimation::SummoningPillars => {
                    let start = time % RESPAWN_PILLAR_INTERVAL == 0;
                    let build =
                        time % RESPAWN_PILLAR_INTERVAL == RESPAWN_PILLAR_INTERVAL - 1;
                    let mut transitioned = false;
                    if start || build {
                        let index = (time / RESPAWN_PILLAR_INTERVAL) as usize;
                        if index < self.spikes.len() {
                            let spike = self.spikes[index];
                            if start {
                                let indices = self.respawn_crystals.clone();
                                for idx in indices {
                                    if let Some(crystal) = self.crystals.get_mut(idx) {
                                        crystal.beam_target = Some([
                                            spike.center_x,
                                            spike.height + 1,
                                            spike.center_z,
                                        ]);
                                    }
                                }
                            } else {
                                events.push(FightEvent::RebuildSpike { spike: index });
                            }
                        } else if start {
                            self.advance_respawn(
                                DragonRespawnAnimation::SummoningDragon,
                                &mut events,
                            );
                            transitioned = true;
                        }
                    }
                    if !transitioned {
                        self.respawn_time += 1;
                    }
                }
                DragonRespawnAnimation::SummoningDragon => {
                    if time >= RESPAWN_SUMMON_TICKS {
                        self.advance_respawn(DragonRespawnAnimation::End, &mut events);
                        spawned_by_respawn = true;
                        // `resetSpikeCrystals` puis faisceau retiré, explosion
                        // et retrait des cristaux de la séquence.
                        self.reset_spike_crystals();
                        let consumed = std::mem::take(&mut self.respawn_crystals);
                        for index in consumed {
                            if let Some(crystal) = self.crystals.get_mut(index) {
                                crystal.beam_target = None;
                                let position = crystal.position;
                                crystal.kill();
                                events.push(FightEvent::ExplodeCrystal {
                                    crystal: index,
                                    position: [position.x, position.y, position.z],
                                    power: END_CRYSTAL_EXPLOSION_POWER,
                                });
                            }
                        }
                        self.update_crystal_count();
                    } else {
                        if time == 0 {
                            let indices = self.respawn_crystals.clone();
                            for idx in indices {
                                if let Some(crystal) = self.crystals.get_mut(idx) {
                                    crystal.beam_target = Some([0, DRAGON_SPAWN_Y, 0]);
                                }
                            }
                        } else if time < 5 || time >= 80 {
                            events.push(FightEvent::LevelEvent {
                                id: 3001,
                                position: [0, DRAGON_SPAWN_Y, 0],
                            });
                        }
                        self.respawn_time += 1;
                    }
                }
                DragonRespawnAnimation::End => {
                    self.respawn_stage = None;
                    self.respawn_time = 0;
                }
            }
        }

        // `if (!dragonKilled)` : `findOrCreateDragon` si `dragonUUID == null`
        // ou `++ticksSinceDragonSeen >= 1200`, puis scan des cristaux (100 t).
        if !self.dragon_killed {
            if !spawned_by_respawn {
                let need_dragon = if self.dragon_uuid.is_none() {
                    true
                } else {
                    self.ticks_since_dragon_seen += 1;
                    self.ticks_since_dragon_seen >= DRAGON_RESPAWN_TIMEOUT
                };
                if need_dragon {
                    let origin = self.origin;
                    events.push(FightEvent::SpawnDragon {
                        position: [
                            origin[0] as f32,
                            (origin[1] + DRAGON_SPAWN_Y) as f32,
                            origin[2] as f32,
                        ],
                    });
                    self.ticks_since_dragon_seen = 0;
                }
            }
            self.ticks_since_crystal_scan += 1;
            if self.ticks_since_crystal_scan >= CRYSTAL_SCAN_INTERVAL {
                self.update_crystal_count();
            }
        }
        events
    }

    /// `setRespawnStage` : remet `respawnTime` à 0, et pour `END` recrée le
    /// dragon (`dragonKilled = false`).
    fn advance_respawn(
        &mut self,
        stage: DragonRespawnAnimation,
        events: &mut Vec<FightEvent>,
    ) {
        self.respawn_time = 0;
        if stage == DragonRespawnAnimation::End {
            self.respawn_stage = None;
            self.dragon_killed = false;
            self.ticks_since_dragon_seen = 0;
            let origin = self.origin;
            events.push(FightEvent::SpawnDragon {
                position: [
                    origin[0] as f32,
                    (origin[1] + DRAGON_SPAWN_Y) as f32,
                    origin[2] as f32,
                ],
            });
        } else {
            self.respawn_stage = Some(stage);
        }
    }

    /// Vrai si la séquence de respawn est en cours.
    pub fn is_respawning(&self) -> bool {
        self.respawn_stage.is_some()
    }

    /// `EndDragonFight.Data` minimal : `hasPreviouslyKilledDragon`.
    pub fn has_previously_killed_dragon(&self) -> bool {
        self.previously_killed
    }

    /// `EndDragonFight.scanState` (version sans `Level`).
    ///
    /// - `has_active_exit_portal` : `hasActiveExitPortal()` (présence d'un
    ///   `TheEndPortalBlockEntity` / bloc `end_portal` actif) ;
    /// - `has_dragon` : `level.getDragons()` non vide.
    ///
    /// Renvoie les événements à appliquer : `SpawnExitPortal { active: false }`
    /// si aucun portail n'est localisé (`findExitPortal() == null`), et
    /// `DiscardDragon` pour le dragon orphelin lorsqu'il existe un dragon mais
    /// aucun portail actif (`enderdragon.discard(); dragonUUID = null`).
    pub fn scan_state(
        &mut self,
        has_active_exit_portal: bool,
        has_dragon: bool,
    ) -> Vec<FightEvent> {
        let mut events = Vec::new();
        let flag = has_active_exit_portal;
        if flag {
            self.previously_killed = true;
        } else {
            self.previously_killed = false;
            // `if (this.findExitPortal() == null) this.spawnExitPortal(false);`
            // Le module pur ne connaît pas la hauteur du podium : il laisse
            // `portal_location` à `None` et l'App résout la position à partir
            // du générateur avant d'appliquer `SpawnExitPortal`.
            if self.portal_location.is_none() {
                events.push(FightEvent::SpawnExitPortal { active: false });
            }
        }

        if !has_dragon {
            self.dragon_killed = true;
        } else {
            self.dragon_killed = false;
            if !flag {
                // `dragonUUID = list.get(0).getUUID()` puis `discard()`,
                // `dragonUUID = null`.
                self.dragon_uuid = None;
                events.push(FightEvent::DiscardDragon);
            }
        }

        if !self.previously_killed && self.dragon_killed {
            self.dragon_killed = false;
        }
        self.needs_state_scanning = false;
        events
    }

    /// UUID du dragon courant (`EndDragonFight.setDragonUUID`).
    pub fn set_dragon_uuid(&mut self, uuid: Option<[i32; 4]>) {
        self.dragon_uuid = uuid;
    }

    /// UUID du dragon courant.
    pub fn get_dragon_uuid(&self) -> Option<[i32; 4]> {
        self.dragon_uuid
    }

    /// État `EndDragonFight.dragonEvent` (`ServerBossEvent` du dragon) :
    /// `setVisible(!dragonKilled)`, `setProgress(health / maxHealth)` par
    /// `updateDragon`, et `progress = 0.0` / invisible après
    /// `setDragonKilled`. Couleur rose, overlay `PROGRESS`, musique et
    /// brouillard de monde sont portés par [`BossBarState::ender_dragon`].
    pub fn dragon_boss_bar(&self, dragon_health: f32) -> BossBarState {
        let visible = !self.dragon_killed;
        let progress = if self.dragon_killed {
            0.0
        } else {
            (dragon_health / DRAGON_MAX_HEALTH).clamp(0.0, 1.0)
        };
        BossBarState::ender_dragon(progress, visible)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Wither
// ─────────────────────────────────────────────────────────────────────────────

/// Wither pur, avec invulnérabilité de naissance et phase d'armure.
#[derive(Debug, Clone, PartialEq)]
pub struct Wither {
    position: Vector3<f32>,
    velocity: Vector3<f32>,
    yaw: f32,
    health: f32,
    phase: WitherPhase,
    phase_ticks: i32,
    /// Nombre total de ticks (comme `Entity.tickCount`).
    age: i32,
    rng: BossRng,
    target: Option<BossTarget>,
    home: Vector3<f32>,
    orbit_angle: f32,
    invulnerable_ticks: i32,
    skull_cooldown: i32,
    /// Alternance des têtes latérales (1 / 2).
    head_index: usize,
    destroy_blocks_ticks: i32,
    dead: bool,
    death_event_emitted: bool,
    /// `WitherBoss.yRotHeads` / `xRotHeads` : lacet/tangage **absolus** des
    /// deux têtes latérales (convention Java : lacet 0 = +Z ; le lacet du
    /// corps Java vaut `self.yaw + 180°`).
    y_rot_heads: [f32; 2],
    x_rot_heads: [f32; 2],
    /// `WitherBoss.yRotOHeads` / `xRotOHeads` (tick précédent).
    y_rot_o_heads: [f32; 2],
    x_rot_o_heads: [f32; 2],
    /// `Mob.yHeadRot` / `getXRot` de la tête centrale (convention Java).
    center_head_yaw: f32,
    center_head_pitch: f32,
}

impl Wither {
    /// Crée un Wither avec `WITHER_INVULNERABLE_TICKS` (220) ticks
    /// d'invulnérabilité de naissance.
    pub fn new(position: Vector3<f32>, seed: u32) -> Self {
        Self {
            position,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            health: WITHER_MAX_HEALTH,
            phase: WitherPhase::Hover,
            phase_ticks: 0,
            age: 0,
            rng: BossRng::new(seed),
            target: None,
            home: position,
            orbit_angle: 0.0,
            invulnerable_ticks: WITHER_INVULNERABLE_TICKS,
            skull_cooldown: 0,
            head_index: 1,
            destroy_blocks_ticks: 0,
            dead: false,
            death_event_emitted: false,
            y_rot_heads: [180.0, 180.0],
            x_rot_heads: [0.0, 0.0],
            y_rot_o_heads: [180.0, 180.0],
            x_rot_o_heads: [0.0, 0.0],
            center_head_yaw: 180.0,
            center_head_pitch: 0.0,
        }
    }

    /// Point de ralliement de la phase `Hover`.
    pub fn set_home(&mut self, home: Vector3<f32>) {
        self.home = home;
    }

    /// PV courants.
    pub fn health(&self) -> f32 {
        self.health
    }

    /// PV maximaux (300).
    pub fn max_health(&self) -> f32 {
        WITHER_MAX_HEALTH
    }

    /// Force les PV (sauvegarde / debug). Remet `dead` à faux si > 0.
    pub fn set_health(&mut self, health: f32) {
        self.health = health.clamp(0.0, WITHER_MAX_HEALTH);
        if self.health > 0.0 {
            self.dead = false;
            self.death_event_emitted = false;
        }
    }

    /// Tue le wither immédiatement (intégration : PV du mob hôte à 0).
    /// Le prochain [`Wither::tick`] émet le butin, le son et l'XP (`Die`).
    pub fn force_death(&mut self) {
        if !self.dead {
            self.health = 0.0;
            self.dead = true;
            self.death_event_emitted = false;
        }
    }

    /// Phase courante.
    pub fn phase(&self) -> WitherPhase {
        self.phase
    }

    /// Ticks dans la phase courante.
    pub fn phase_ticks(&self) -> i32 {
        self.phase_ticks
    }

    /// Âge total (ticks).
    pub fn age(&self) -> i32 {
        self.age
    }

    /// Position (pieds).
    pub fn position(&self) -> Vector3<f32> {
        self.position
    }

    /// Vitesse en blocs/tick.
    pub fn velocity(&self) -> Vector3<f32> {
        self.velocity
    }

    /// Lacet en degrés (convention Vanilla décalée : 0 = −Z, 90 = +X).
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Lacet **relatif au corps** des deux têtes latérales
    /// (`getHeadYRot(i) - yBodyRot`, degrés, dans `[-180, 180)`), pour
    /// `WitherBossModel.setupAnim` (`prepareMobModel`).
    pub fn head_yaws(&self) -> [f32; 2] {
        let body = self.java_body_yaw();
        [
            wrap_degrees(self.y_rot_heads[0] - body),
            wrap_degrees(self.y_rot_heads[1] - body),
        ]
    }

    /// Tangage absolu des deux têtes latérales (`getHeadXRot(i)`, degrés).
    pub fn head_pitches(&self) -> [f32; 2] {
        self.x_rot_heads
    }

    /// Lacet absolu de la tête centrale (`Mob.yHeadRot`, convention Java).
    pub fn center_head_yaw(&self) -> f32 {
        self.center_head_yaw
    }

    /// Tangage de la tête centrale (`Mob.getXRot`, convention Java).
    pub fn center_head_pitch(&self) -> f32 {
        self.center_head_pitch
    }

    /// `Entity.yBodyRot` en convention Java : le lacet moteur vaut 0 = −Z et
    /// le lacet Java 0 = +Z, soit +180°.
    fn java_body_yaw(&self) -> f32 {
        self.yaw + 180.0
    }

    /// Cible mémorisée.
    pub fn target(&self) -> Option<BossTarget> {
        self.target
    }

    /// Ticks d'invulnérabilité restants (0 = vulnérable).
    pub fn invulnerable_ticks(&self) -> i32 {
        self.invulnerable_ticks
    }

    /// Force l'invulnérabilité (sauvegarde).
    pub fn set_invulnerable_ticks(&mut self, ticks: i32) {
        self.invulnerable_ticks = ticks.max(0);
    }

    /// Invulnérable (naissance ou `Hurt` immunisé).
    pub fn is_invulnerable(&self) -> bool {
        self.invulnerable_ticks > 0
    }

    /// `WitherBoss.isPowered` : armure à ≤ 50 % PV.
    pub fn is_armored(&self) -> bool {
        self.health <= WITHER_ARMOR_HEALTH
    }

    /// Alias Vanilla de `is_armored`.
    pub fn is_powered(&self) -> bool {
        self.is_armored()
    }

    /// Valeur d'armure Vanilla (4.0).
    pub fn armor(&self) -> f32 {
        WITHER_ARMOR
    }

    /// Compteur `destroyBlocksTick` (aucun bloc n'est cassé ici).
    pub fn destroy_blocks_ticks(&self) -> i32 {
        self.destroy_blocks_ticks
    }

    /// Le Wither est-il mort (événements de mort déjà émis) ?
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// Change de phase (debug / intégration).
    pub fn set_phase(&mut self, phase: WitherPhase) {
        if self.phase == phase {
            return;
        }
        self.phase = phase;
        self.phase_ticks = 0;
    }

    /// AABB (`EntityType.WITHER` : 0.9 × 3.5).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            WITHER_WIDTH,
            WITHER_HEIGHT,
        )
    }

    /// Position d'une tête : 0 = tête centrale, 1/2 = têtes latérales.
    pub fn head_position(&self, index: usize) -> Vector3<f32> {
        let body = self.java_body_yaw();
        match index % 3 {
            0 => self.position + Vector3::new(0.0, 3.0, 0.0),
            1 => {
                let rad = (body).to_radians();
                self.position
                    + Vector3::new(rad.cos() * 1.3, 2.2, rad.sin() * 1.3)
            }
            _ => {
                let rad = (body + 180.0).to_radians();
                self.position
                    + Vector3::new(rad.cos() * 1.3, 2.2, rad.sin() * 1.3)
            }
        }
    }

    /// Position des yeux (explosion de naissance).
    pub fn eye_position(&self) -> Vector3<f32> {
        self.position + Vector3::new(0.0, 2.2, 0.0)
    }

    /// Dégâts mêlée (API simple).
    pub fn damage(&mut self, amount: f32) -> bool {
        self.damage_with(amount, DamageKind::Melee)
    }

    /// Dégâts typés.
    ///
    /// - invulnérable → 0 ;
    /// - en phase d'armure, les projectiles (flèches) sont annulés, comme
    ///   `WitherBoss.hurt` (`isPowered` + `AbstractArrow`) ;
    /// - l'armure 4 réduit les dégâts via la formule Vanilla d'absorption.
    pub fn damage_with(&mut self, amount: f32, kind: DamageKind) -> bool {
        if amount <= 0.0 || self.dead || self.invulnerable_ticks > 0 {
            return false;
        }
        if self.is_armored() && kind == DamageKind::Projectile {
            return false;
        }

        let applied = damage_after_armor(amount, WITHER_ARMOR, 0.0);
        if applied <= 0.0 {
            return false;
        }
        self.health -= applied;
        if self.health <= 0.0 {
            self.health = 0.0;
            self.dead = true;
        }

        // Vanilla arme `destroyBlocksTick` même si notre monde ne casse rien.
        if self.destroy_blocks_ticks <= 0 {
            self.destroy_blocks_ticks = WITHER_DESTROY_BLOCKS_TICKS;
        }
        true
    }

    /// Un tick serveur.
    pub fn tick(&mut self, ctx: &BossContext) -> Vec<BossEvent> {
        let mut events = Vec::new();
        self.age += 1;

        if self.dead {
            if !self.death_event_emitted {
                self.death_event_emitted = true;
                events.push(BossEvent::DropItem {
                    item: BossItem::NetherStar,
                    position: self.position + Vector3::new(0.0, 1.5, 0.0),
                });
                events.push(BossEvent::Sound {
                    sound: BossSound::WitherDeath,
                    position: self.position,
                });
                events.push(BossEvent::Die { xp: WITHER_XP });
            }
            return events;
        }

        self.target = ctx.target;

        if self.invulnerable_ticks > 0 {
            self.tick_invulnerable(&mut events);
            self.tick_head_rotations(ctx);
            return events;
        }

        if self.destroy_blocks_ticks > 0 {
            self.destroy_blocks_ticks -= 1;
            // `WitherBoss.customServerAiStep` : à zéro, destruction des blocs
            // autour du Wither (sous `mobGriefing` et hors `wither_immune`,
            // appliqués par l'App qui possède le monde).
            if self.destroy_blocks_ticks == 0 {
                events.push(BossEvent::DestroyBlocks {
                    center: self.position,
                });
            }
        }
        if self.skull_cooldown > 0 {
            self.skull_cooldown -= 1;
        }

        // `customServerAiStep` : +1 PV toutes les 20 ticks.
        if self.age % WITHER_HEAL_INTERVAL == 0 && self.health < WITHER_MAX_HEALTH {
            let amount = 1.0f32.min(WITHER_MAX_HEALTH - self.health);
            self.health += amount;
            events.push(BossEvent::Heal { amount });
        }

        let before = self.phase;
        self.tick_phase_selection(ctx);
        self.phase_ticks += 1;

        match self.phase {
            WitherPhase::Chase => self.tick_chase(ctx, &mut events),
            WitherPhase::Hover => self.tick_hover(ctx),
            WitherPhase::Flee => self.tick_flee(ctx, &mut events),
        }

        if self.phase != before {
            events.push(BossEvent::PhaseChanged {
                phase: BossPhase::Wither(self.phase),
            });
        }
        self.tick_head_rotations(ctx);
        events
    }

    /// `WitherBoss.aiStep` : âge des têtes, puis têtes latérales vers la cible
    /// (ou le corps), tête centrale via le contrôle du regard
    /// (`RangedAttackGoal.getLookControl().setLookAt(target, 30, 30)` quand la
    /// cible est à portée d'attaque, retour au corps sinon).
    ///
    /// Écart documenté : les cibles alternatives indépendantes des têtes
    /// latérales (`getAlternativeTarget(1/2)` / `idleHeadUpdates`) ne sont pas
    /// modélisées ; les deux têtes latérales suivent la cible principale
    /// lorsqu'elle existe.
    fn tick_head_rotations(&mut self, ctx: &BossContext) {
        self.y_rot_o_heads = self.y_rot_heads;
        self.x_rot_o_heads = self.x_rot_heads;
        let body = self.java_body_yaw();
        for j in 0..2 {
            if let Some(target) = ctx.target {
                let index = j + 1;
                let hx = self.head_position(index);
                let dx = target.position.x - hx.x;
                let dy = target.position.y - hx.y;
                let dz = target.position.z - hx.z;
                let horiz = (dx * dx + dz * dz).sqrt();
                let yaw = dz.atan2(dx).to_degrees() - 90.0;
                let pitch = -(dy.atan2(horiz).to_degrees());
                self.y_rot_heads[j] = rot_lerp(self.y_rot_heads[j], yaw, 10.0);
                self.x_rot_heads[j] = rot_lerp(self.x_rot_heads[j], pitch, 40.0);
            } else {
                self.y_rot_heads[j] = rot_lerp(self.y_rot_heads[j], body, 10.0);
            }
        }
        // Tête centrale : `LookControl` (rotation max 30°/tick en regardant la
        // cible à portée d'attaque, retour au corps à 10°/tick, tangage remis
        // à zéro sans cible).
        let in_attack_range = ctx
            .target
            .is_some_and(|target| distance(target.position, self.position) <= WITHER_TARGET_RANGE);
        if in_attack_range {
            let target = ctx.target.unwrap();
            let dx = target.position.x - self.position.x;
            let dy = target.eye_position.y - self.eye_position().y;
            let dz = target.position.z - self.position.z;
            let horiz = (dx * dx + dz * dz).sqrt();
            let yaw = dz.atan2(dx).to_degrees() - 90.0;
            let pitch = -(dy.atan2(horiz).to_degrees());
            self.center_head_yaw = rot_lerp(self.center_head_yaw, yaw, 30.0);
            self.center_head_pitch = rot_lerp(self.center_head_pitch, pitch, 30.0);
        } else {
            self.center_head_yaw = rot_lerp(self.center_head_yaw, body, 10.0);
            self.center_head_pitch = 0.0;
        }
    }

    fn tick_invulnerable(&mut self, events: &mut Vec<BossEvent>) {
        self.phase_ticks += 1;
        self.invulnerable_ticks -= 1;

        // `customServerAiStep` : heal(10) tous les 10 ticks.
        if self.invulnerable_ticks % 10 == 0 && self.health < WITHER_MAX_HEALTH {
            let amount = 10.0f32.min(WITHER_MAX_HEALTH - self.health);
            self.health += amount;
            events.push(BossEvent::Heal { amount });
        }

        if self.invulnerable_ticks == 0 {
            events.push(BossEvent::Explosion {
                position: self.eye_position(),
                power: WITHER_SPAWN_EXPLOSION_POWER,
            });
            events.push(BossEvent::Sound {
                sound: BossSound::WitherSpawn,
                position: self.position,
            });
        }
    }

    fn tick_phase_selection(&mut self, ctx: &BossContext) {
        let desired = if self.is_armored() {
            WitherPhase::Flee
        } else if let Some(target) = ctx.target {
            if distance(target.position, self.position) <= WITHER_TARGET_RANGE {
                WitherPhase::Chase
            } else {
                WitherPhase::Hover
            }
        } else {
            WitherPhase::Hover
        };
        self.set_phase(desired);
    }

    fn tick_chase(&mut self, ctx: &BossContext, events: &mut Vec<BossEvent>) {
        let Some(target) = ctx.target else {
            self.set_phase(WitherPhase::Hover);
            return;
        };

        // Le Wither se maintient au-dessus de sa cible (Vanilla : +5 blocs).
        let aim = target.position + Vector3::new(0.0, 5.0, 0.0);
        self.fly_towards(aim, WITHER_FLY_SPEED);
        self.try_fire(target, false, events);
    }

    fn tick_hover(&mut self, ctx: &BossContext) {
        self.orbit_angle += 0.05;
        let orbit = self.home
            + Vector3::new(
                self.orbit_angle.cos() * 8.0,
                5.0 + (self.orbit_angle * 2.0).sin() * 2.0,
                self.orbit_angle.sin() * 8.0,
            );
        self.fly_towards(orbit, WITHER_FLY_SPEED);
        // En Hover la cible est lointaine : aucun tir (Vanilla : 20 blocs).
        let _ = ctx;
    }

    fn tick_flee(&mut self, ctx: &BossContext, events: &mut Vec<BossEvent>) {
        let Some(target) = ctx.target else {
            // Sans cible, la phase d'armure reste un vol de repli autour du home.
            self.tick_hover(ctx);
            return;
        };

        let away = Vector3::new(
            self.position.x - target.position.x,
            0.0,
            self.position.z - target.position.z,
        );
        let away = if away.magnitude2() > 1e-4 {
            away.normalize()
        } else {
            Vector3::new(1.0, 0.0, 0.0)
        };

        // Repli : s'éloigne de la cible, mais revient vers `home` s'il s'en
        // éloigne trop (garde-fou sans monde / sans pathfinding).
        let aim = if horizontal_distance(self.position, self.home) > 32.0 {
            self.home + Vector3::new(0.0, 8.0, 0.0)
        } else {
            self.position + away * WITHER_FLEE_DISTANCE + Vector3::new(0.0, 4.0, 0.0)
        };
        self.fly_towards(aim, WITHER_FLY_SPEED);
        self.try_fire(target, true, events);
    }

    fn try_fire(&mut self, target: BossTarget, blue: bool, events: &mut Vec<BossEvent>) {
        if self.skull_cooldown > 0 || distance(target.position, self.position) > WITHER_ATTACK_RANGE
        {
            return;
        }

        let origin = self.head_position(self.head_index);
        self.head_index = if self.head_index == 1 { 2 } else { 1 };
        let direction = direction_to(origin, target.eye_position);
        events.push(BossEvent::SpawnProjectile {
            projectile: if blue {
                BossProjectile::BlueWitherSkull
            } else {
                BossProjectile::WitherSkull
            },
            origin,
            direction,
        });
        events.push(BossEvent::Sound {
            sound: BossSound::WitherShoot,
            position: origin,
        });
        self.skull_cooldown = WITHER_SKULL_COOLDOWN + self.rng.next_int(20) as i32;
    }

    /// Déplacement vers un point à vitesse bornée.
    pub fn fly_towards(&mut self, target: Vector3<f32>, speed: f32) {
        steer(
            &mut self.position,
            &mut self.velocity,
            &mut self.yaw,
            target,
            speed,
        );
    }
}

/// Type de dégât reçu par le Wither (immunité aux flèches en phase d'armure).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DamageKind {
    Melee,
    Projectile,
    Explosion,
    Other,
}

// ─────────────────────────────────────────────────────────────────────────────
// Enveloppe polymorphe pour l'intégration
// ─────────────────────────────────────────────────────────────────────────────

/// Boss concret, pratique pour stocker dragons et withers dans une même liste.
#[derive(Debug, Clone, PartialEq)]
pub enum Boss {
    Dragon(EnderDragon),
    Wither(Wither),
}

impl From<EnderDragon> for Boss {
    fn from(value: EnderDragon) -> Self {
        Boss::Dragon(value)
    }
}

impl From<Wither> for Boss {
    fn from(value: Wither) -> Self {
        Boss::Wither(value)
    }
}

impl Boss {
    /// Tick polymorphe.
    pub fn tick(&mut self, ctx: &BossContext) -> Vec<BossEvent> {
        match self {
            Boss::Dragon(dragon) => dragon.tick(ctx),
            Boss::Wither(wither) => wither.tick(ctx),
        }
    }

    /// Dégâts mêlée (corps pour le dragon).
    pub fn damage(&mut self, amount: f32) -> bool {
        match self {
            Boss::Dragon(dragon) => dragon.damage(amount),
            Boss::Wither(wither) => wither.damage(amount),
        }
    }

    /// Dégâts localisés (tête du dragon ; corps du Wither).
    pub fn damage_part(&mut self, part: DragonPart, amount: f32) -> bool {
        match self {
            Boss::Dragon(dragon) => dragon.damage_part(part, amount),
            Boss::Wither(wither) => wither.damage(amount),
        }
    }

    /// AABB globale.
    pub fn aabb(&self) -> Aabb {
        match self {
            Boss::Dragon(dragon) => dragon.aabb(),
            Boss::Wither(wither) => wither.aabb(),
        }
    }

    /// Phase (variante dragon / wither).
    pub fn phase(&self) -> BossPhase {
        match self {
            Boss::Dragon(dragon) => BossPhase::Dragon(dragon.phase()),
            Boss::Wither(wither) => BossPhase::Wither(wither.phase()),
        }
    }

    /// PV courants.
    pub fn health(&self) -> f32 {
        match self {
            Boss::Dragon(dragon) => dragon.health(),
            Boss::Wither(wither) => wither.health(),
        }
    }

    /// Applique les PV du mob hôte (dégâts/soins) en déclenchant la mort si
    /// nécessaire. `set_health` seul ne suffit pas : le dragon doit passer en
    /// phase `Die` (200 ticks) et le wither doit armer son événement de mort.
    pub fn apply_host_health(&mut self, health: f32) {
        match self {
            Boss::Dragon(dragon) => {
                let dead = health <= 0.0;
                dragon.set_health(health);
                if dead && dragon.phase() != DragonPhase::Die {
                    dragon.set_phase(DragonPhase::Die);
                }
            }
            Boss::Wither(wither) => {
                let dead = health <= 0.0;
                wither.set_health(health);
                if dead {
                    wither.force_death();
                }
            }
        }
    }

    /// PV maximaux.
    pub fn max_health(&self) -> f32 {
        match self {
            Boss::Dragon(dragon) => dragon.max_health(),
            Boss::Wither(wither) => wither.max_health(),
        }
    }

    /// Position courante (pieds / centre de la coque du modèle).
    pub fn position(&self) -> Vector3<f32> {
        match self {
            Boss::Dragon(dragon) => dragon.position(),
            Boss::Wither(wither) => wither.position(),
        }
    }

    /// Vitesse courante (blocs/tick).
    pub fn velocity(&self) -> Vector3<f32> {
        match self {
            Boss::Dragon(dragon) => dragon.velocity(),
            Boss::Wither(wither) => wither.velocity(),
        }
    }

    /// Lacet courant (degrés, convention `entity::boss` : 0 = −Z, 90 = +X).
    pub fn yaw(&self) -> f32 {
        match self {
            Boss::Dragon(dragon) => dragon.yaw(),
            Boss::Wither(wither) => wither.yaw(),
        }
    }

    /// Mort définitive.
    pub fn is_dead(&self) -> bool {
        match self {
            Boss::Dragon(dragon) => dragon.is_dead(),
            Boss::Wither(wither) => wither.is_dead(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Nuages d'effet (`AreaEffectCloud.java`, 1.20.1)
// ─────────────────────────────────────────────────────────────────────────────
//
// Port fidèle de `net.minecraft.world.entity.AreaEffectCloud` :
//   · `DATA_RADIUS` initialisé à 3,0 et `setRadius` borné à [0, 32] ;
//   · durée 600 ticks, `waitTime` 20 ticks, réapplication toutes les 20 ticks
//     et application toutes les 5 ticks (`tickCount % 5 == 0`) ;
//   · `radiusPerTick` / `radiusOnUse` / `durationOnUse` (un rayon < 0,5 ou
//     une durée ≤ 0 dissout le nuage) ;
//   · `addEffect` recalcule `DATA_COLOR` par `PotionUtils.getColor`
//     (moyenne pondérée par `amplifier + 1` des effets visibles, l.87-117) ;
//   · `tick` serveur : victimes mémorisées 20 ticks, dégâts instantanés
//     `(int)(0.5 × (6 << amplifier) + 0.5)` via `applyInstantenousEffect`
//     (`MobEffect.applyInstantenousEffect`, l.79-92), effets normaux ajoutés ;
//   · `tick` client : `ceil(π r²)` particules par tick (2 en attente, avec
//     50 % de chance de ne rien émettre), position `sqrt(rand) × r`, couleur
//     `ENTITY_EFFECT` ou vitesse `DRAGON_BREATH` (l.152-197).
//
// Le nuage ne dépend pas du monde : l'App fournit les cibles d'un tick et
// consomme les `CloudEffectHit`. Les particules client sont mises en file
// (thread-local, comme le registre de `entity::projectile`) et drainées par
// `app::frame` au tick de rendu.
//
// Potion de base (`setPotion`/`getPotion`) : le nom est conservé (`Potion`
// NBT) et ses effets sont reconstruits au tick avec `mapDuration(d / 4)`
// (`AreaEffectCloud.tick`), séparés des effets `addEffect` (`Effects`).
// La couleur suit `updateColor` (`PotionUtils.getColor(getAllEffects)`),
// couleur « aucun effet » comprise.
//
// Persistance : les champs Vanilla (`Age`, `Duration`, `WaitTime`,
// `ReapplicationDelay`, `DurationOnUse`, `Radius*`, `Particle`, `Color` si
// fixée, `Potion`, `Effects`) sont sauvés dans `entities.json` natif et dans
// le NBT Java (`world::java_entity::area_effect_cloud_nbt`), avec en plus
// l'état du RNG visuel et le marqueur `breath_cloud` côté natif.
//
// Écarts documentés (aucune valeur inventée) :
//   · `Owner` (UUID du lanceur) n'est pas modélisé : `readAdditionalSaveData`
//     le conserve brut à l'export Java, mais `applyInstantenousEffect` ne
//     reçoit pas d'entité source ;
//   · `victims` (réapplication par cible) est transitoire et n'est pas
//     persisté, comme Vanilla ;
//   · `DragonSittingFlamingPhase.end()` détruit son nuage en quittant la
//     phase (`DismissBreathCloud` → `dismiss_dragon_breath_clouds`, marqueur
//     `breath_cloud` persisté côté natif ; le NBT Java n'a pas de champ
//     équivalent et un nuage importé n'est jamais marqué) ;
//   · `indirectMagic` n'a pas d'entité source au niveau `PlayerHealth` : les
//     dégâts sont appliqués comme magie directe (sans armure, avec EPF de
//     Protection).

/// `AreaEffectCloud.MAX_RADIUS`.
pub const CLOUD_MAX_RADIUS: f32 = 32.0;
/// `AreaEffectCloud.MINIMAL_RADIUS` (dissolution en dessous).
pub const CLOUD_MIN_RADIUS: f32 = 0.5;
/// `AreaEffectCloud.DEFAULT_RADIUS`.
pub const CLOUD_DEFAULT_RADIUS: f32 = 3.0;
/// `AreaEffectCloud.DEFAULT_WIDTH` (`radius × 2`).
pub const CLOUD_DEFAULT_WIDTH: f32 = 6.0;
/// `AreaEffectCloud.HEIGHT`.
pub const CLOUD_HEIGHT: f32 = 0.5;
/// `AreaEffectCloud.duration = 600`.
pub const CLOUD_DEFAULT_DURATION: i32 = 600;
/// `AreaEffectCloud.waitTime = 20`.
pub const CLOUD_DEFAULT_WAIT_TIME: i32 = 20;
/// `AreaEffectCloud.reapplicationDelay = 20`.
pub const CLOUD_REAPPLICATION_DELAY: i32 = 20;
/// `AreaEffectCloud.TIME_BETWEEN_APPLICATIONS = 5`.
pub const CLOUD_TIME_BETWEEN_APPLICATIONS: i32 = 5;
/// Couleur de `MobEffects.HARM` (`register(7, "instant_damage", … 11101546)`).
pub const HARM_EFFECT_COLOR: u32 = 11_101_546;
/// `DragonFireball.onHit` : rayon du nuage créé à l'impact.
pub const DRAGON_FIREBALL_CLOUD_RADIUS: f32 = 3.0;
/// `DragonFireball.onHit` : durée du nuage.
pub const DRAGON_FIREBALL_CLOUD_DURATION: i32 = 600;
/// `DragonFireball.onHit` : rayon final visé (7,0) → `(7 − rayon) / durée`.
pub const DRAGON_FIREBALL_CLOUD_FINAL_RADIUS: f32 = 7.0;
/// `DragonSittingFlamingPhase.doServerTick` : rayon du nuage de souffle.
pub const DRAGON_BREATH_CLOUD_RADIUS: f32 = 5.0;
/// `DragonSittingFlamingPhase.doServerTick` : durée du nuage de souffle.
pub const DRAGON_BREATH_CLOUD_DURATION: i32 = 200;

/// Type de particule du nuage (`DATA_PARTICLE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CloudParticle {
    /// `ParticleTypes.ENTITY_EFFECT` (défaut) : teintée par `DATA_COLOR`.
    EntityEffect,
    /// `ParticleTypes.DRAGON_BREATH`.
    DragonBreath,
}

/// Effet porté par un nuage (sous-ensemble de `MobEffectInstance`).
#[derive(Debug, Clone, PartialEq)]
pub struct CloudEffect {
    /// Identifiant de registre (`"minecraft:instant_damage"`).
    pub id: String,
    /// Amplificateur (0 = niveau I).
    pub amplifier: i32,
    /// Durée en ticks (1 pour un effet instantané, comme Vanilla).
    pub duration: i32,
    pub ambient: bool,
    /// `MobEffectInstance.isVisible` : participe à la couleur du nuage.
    pub visible: bool,
    /// `MobEffect.isInstantenous` : applique des dégâts au lieu d'un effet.
    pub instant: bool,
    /// `MobEffect.getColor` (utilisé par `PotionUtils.getColor`).
    pub color: u32,
}

impl CloudEffect {
    /// `new MobEffectInstance(MobEffects.HARM, 1, amplifier)` : effet
    /// instantané `instant_damage`, couleur 11101546.
    pub fn harm(amplifier: i32) -> Self {
        Self {
            id: "minecraft:instant_damage".to_string(),
            amplifier,
            duration: 1,
            ambient: false,
            visible: true,
            instant: true,
            color: HARM_EFFECT_COLOR,
        }
    }
}

/// Cible fournie au tick d'un nuage (joueur/mob).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudTarget {
    /// Identité stable (0 = joueur, sinon id de mob).
    pub id: u64,
    /// Position des pieds (`getX/getY/getZ`).
    pub position: Vector3<f32>,
    /// `LivingEntity.isAffectedByPotions` (faux en créatif/spectateur ici).
    pub affected_by_potions: bool,
}

/// Application d'un effet à une cible pendant un tick.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudEffectHit {
    pub target_id: u64,
    /// Effet appliqué (pour les effets instantanés, `instant_damage`).
    pub effect: CloudEffect,
    /// Dégâts calculés par `applyInstantenousEffect` (0 pour un effet normal).
    pub instant_damage: f32,
}

impl CloudEffectHit {
    /// Effet instantané ?
    pub fn is_instant(&self) -> bool {
        self.effect.instant
    }
}

/// Particule client à créer (consommée par `app::frame`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudParticleSpawn {
    pub particle: CloudParticle,
    pub position: Vector3<f32>,
    pub velocity: Vector3<f32>,
    /// Couleur packée `0xRRGGBB` (lue seulement par `EntityEffect`).
    pub color: u32,
}

/// Nuage d'effet (`AreaEffectCloud`).
#[derive(Debug, Clone)]
pub struct AreaEffectCloud {
    position: Vector3<f32>,
    radius: f32,
    radius_on_use: f32,
    radius_per_tick: f32,
    duration: i32,
    wait_time: i32,
    reapplication_delay: i32,
    duration_on_use: i32,
    tick_count: i32,
    color: u32,
    fixed_color: bool,
    particle: CloudParticle,
    waiting: bool,
    /// Potion de base (`Potion` Vanilla, ex. `minecraft:swiftness`) : ses
    /// effets sont ajoutés au tick avec `mapDuration(d / 4)` comme
    /// `AreaEffectCloud.tick`, sans être copiés dans `effects`.
    potion: Option<String>,
    /// Effets `addEffect` (personnalisés) uniquement.
    effects: Vec<CloudEffect>,
    /// `Map<Entity, Integer>` : id de cible → tick d'expiration.
    victims: Vec<(u64, i32)>,
    rng: BossRng,
    /// Nuage créé par `DragonSittingFlamingPhase` (détruit par son `end()`)
    /// — distinct des nuages de `DragonFireball.onHit` (durée 600, rayon 3).
    breath_cloud: bool,
}

impl AreaEffectCloud {
    /// `new AreaEffectCloud(level, x, y, z)` : rayon 3, durée 600, attente 20,
    /// particule `ENTITY_EFFECT`, couleur 0.
    pub fn new(position: Vector3<f32>, seed: u32) -> Self {
        Self {
            position,
            radius: CLOUD_DEFAULT_RADIUS,
            radius_on_use: 0.0,
            radius_per_tick: 0.0,
            duration: CLOUD_DEFAULT_DURATION,
            wait_time: CLOUD_DEFAULT_WAIT_TIME,
            reapplication_delay: CLOUD_REAPPLICATION_DELAY,
            duration_on_use: 0,
            tick_count: 0,
            color: 0,
            fixed_color: false,
            particle: CloudParticle::EntityEffect,
            waiting: false,
            potion: None,
            effects: Vec::new(),
            victims: Vec::new(),
            rng: BossRng::new(seed),
            breath_cloud: false,
        }
    }

    /// Position du centre (`getX/getY/getZ`).
    pub fn position(&self) -> Vector3<f32> {
        self.position
    }

    /// `setPos` (repositionnement de `DragonFireball.onHit`).
    pub fn set_position(&mut self, position: Vector3<f32>) {
        self.position = position;
    }

    /// `getRadius` (`DATA_RADIUS`).
    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// `setRadius` : `Mth.clamp(radius, 0, 32)` (côté serveur).
    pub fn set_radius(&mut self, radius: f32) {
        self.radius = radius.clamp(0.0, CLOUD_MAX_RADIUS);
    }

    /// `getRadiusOnUse` / `setRadiusOnUse`.
    pub fn radius_on_use(&self) -> f32 {
        self.radius_on_use
    }

    pub fn set_radius_on_use(&mut self, value: f32) {
        self.radius_on_use = value;
    }

    /// `getRadiusPerTick` / `setRadiusPerTick`.
    pub fn radius_per_tick(&self) -> f32 {
        self.radius_per_tick
    }

    pub fn set_radius_per_tick(&mut self, value: f32) {
        self.radius_per_tick = value;
    }

    /// `getDuration` / `setDuration` (ticks actifs, hors `waitTime`).
    pub fn duration(&self) -> i32 {
        self.duration
    }

    pub fn set_duration(&mut self, duration: i32) {
        self.duration = duration;
    }

    /// `getDurationOnUse` / `setDurationOnUse`.
    pub fn duration_on_use(&self) -> i32 {
        self.duration_on_use
    }

    pub fn set_duration_on_use(&mut self, value: i32) {
        self.duration_on_use = value;
    }

    /// `getWaitTime` / `setWaitTime`.
    pub fn wait_time(&self) -> i32 {
        self.wait_time
    }

    pub fn set_wait_time(&mut self, wait_time: i32) {
        self.wait_time = wait_time;
    }

    /// `getReapplicationDelay` / setter de persistance (champ NBT
    /// `ReapplicationDelay`).
    pub fn reapplication_delay(&self) -> i32 {
        self.reapplication_delay
    }

    pub fn set_reapplication_delay(&mut self, reapplication_delay: i32) {
        self.reapplication_delay = reapplication_delay;
    }

    /// `tickCount` (`Age` NBT) : lecture/restauration.
    pub fn set_tick_count(&mut self, tick_count: i32) {
        self.tick_count = tick_count;
    }

    /// État du RNG du flux visuel (persistance native).
    pub fn rng_state(&self) -> u32 {
        self.rng.state()
    }

    pub fn set_rng_state(&mut self, state: u32) {
        self.rng = BossRng::from_state(state);
    }

    /// Marqueur interne du nuage de souffle du dragon (persistance native).
    pub fn set_breath_cloud(&mut self, breath_cloud: bool) {
        self.breath_cloud = breath_cloud;
    }

    /// Âge en ticks (`tickCount`).
    pub fn tick_count(&self) -> i32 {
        self.tick_count
    }

    /// `getColor` (`DATA_COLOR`).
    pub fn color(&self) -> u32 {
        self.color
    }

    /// `fixedColor` : vrai si la couleur a été forcée (`Color` NBT).
    pub fn is_fixed_color(&self) -> bool {
        self.fixed_color
    }

    /// `setFixedColor` : fige la couleur, `addEffect` ne la recalcule plus.
    pub fn set_fixed_color(&mut self, color: u32) {
        self.fixed_color = true;
        self.color = color & 0x00FF_FFFF;
    }

    /// `getPotion` : nom canonique (`minecraft:swiftness`) ou `None` pour
    /// `Potions.EMPTY`.
    pub fn potion(&self) -> Option<&str> {
        self.potion.as_deref()
    }

    /// `setPotion` : enregistre la potion de base et recalcule la couleur
    /// (sauf couleur fixée). `None`/inconnue/vide = `Potions.EMPTY`.
    pub fn set_potion(&mut self, potion: Option<&str>) {
        self.potion = potion
            .filter(|name| !crate::minecraft_data::potion_is_empty(Some(name)))
            .map(|name| {
                let short = name.strip_prefix("minecraft:").unwrap_or(name);
                format!("minecraft:{short}")
            });
        if !self.fixed_color {
            self.update_color();
        }
    }

    /// Effets de la potion de base convertis en [`CloudEffect`] ; `quarter`
    /// applique `mapDuration(d / 4)` (`AreaEffectCloud.tick`, l.235-239).
    fn base_potion_effects(&self, quarter: bool) -> Vec<CloudEffect> {
        let Some(name) = self.potion.as_deref() else {
            return Vec::new();
        };
        crate::minecraft_data::potion_base_effects(name)
            .unwrap_or_default()
            .into_iter()
            .map(|effect| {
                let id_name = effect.name().unwrap_or("");
                CloudEffect {
                    id: format!("minecraft:{id_name}"),
                    amplifier: effect.amplifier,
                    duration: if quarter { effect.duration / 4 } else { effect.duration },
                    ambient: effect.ambient,
                    visible: effect.show_particles,
                    instant: effect.is_instant(),
                    color: crate::minecraft_data::mob_effect_color(effect.effect_id),
                }
            })
            .collect()
    }

    /// Vrai pour le nuage de `DragonSittingFlamingPhase` (rayon 5, durée 200,
    /// `HARM` I), qui est détruit par `DragonSittingFlamingPhase.end()`.
    pub fn is_breath_cloud(&self) -> bool {
        self.breath_cloud
    }

    /// `getParticle` / `setParticle`.
    pub fn particle(&self) -> CloudParticle {
        self.particle
    }

    pub fn set_particle(&mut self, particle: CloudParticle) {
        self.particle = particle;
    }

    /// `isWaiting` (`DATA_WAITING`).
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }

    /// `addEffect` : ajoute l'effet puis recalcule la couleur si elle n'est
    /// pas fixée (`updateColor`).
    pub fn add_effect(&mut self, effect: CloudEffect) {
        self.effects.push(effect);
        if !self.fixed_color {
            self.update_color();
        }
    }

    /// Effets ajoutés par `addEffect` (ordre d'insertion ; la potion de base
    /// est portée séparément par `potion`).
    pub fn effects(&self) -> &[CloudEffect] {
        &self.effects
    }

    /// `updateColor` (`PotionUtils.getColor(PotionUtils.getAllEffects(...))`) :
    /// moyenne pondérée `amplifier + 1` des effets **visibles** de la potion
    /// de base et des effets ajoutés ; 0 sans potion ni effet, couleur
    /// « aucun effet » (3694022) pour une potion sans effet.
    fn update_color(&mut self) {
        if self.potion.is_none() && self.effects.is_empty() {
            self.color = 0;
            return;
        }
        let mut all = self.base_potion_effects(false);
        all.extend(self.effects.iter().cloned());
        if all.is_empty() {
            self.color = crate::minecraft_data::NO_EFFECT_POTION_COLOR as u32;
        } else {
            self.color = potion_color(&all);
        }
    }

    /// `EntityDimensions.scalable(getRadius() * 2, 0.5F)`.
    pub fn width(&self) -> f32 {
        self.radius * 2.0
    }

    /// AABB horizontal du nuage (rayon × rayon, hauteur 0,5).
    pub fn aabb(&self) -> Aabb {
        let half = self.radius;
        Aabb {
            min: Point3::new(
                self.position.x - half,
                self.position.y - CLOUD_HEIGHT * 0.5,
                self.position.z - half,
            ),
            max: Point3::new(
                self.position.x + half,
                self.position.y + CLOUD_HEIGHT * 0.5,
                self.position.z + half,
            ),
        }
    }

    /// Un tick de `AreaEffectCloud.tick` (serveur + émission client).
    ///
    /// Retourne `None` quand le nuage est dissous (`discard`). Les particules
    /// du tick sont ajoutées à la file globale drainée par le rendu.
    pub fn tick(&mut self, targets: &[CloudTarget]) -> Option<Vec<CloudEffectHit>> {
        // `super.tick()` : `++tickCount`.
        self.tick_count += 1;
        let flag = self.waiting;

        if self.tick_count >= self.wait_time + self.duration {
            self.emit_client_particles(flag);
            return None;
        }

        let flag1 = self.tick_count < self.wait_time;
        if flag != flag1 {
            self.waiting = flag1;
        }

        // Particules client (le serveur intégré exécute les deux branches).
        self.emit_client_particles(self.waiting);

        if flag1 {
            return Some(Vec::new());
        }

        let mut f = self.radius;
        if self.radius_per_tick != 0.0 {
            f += self.radius_per_tick;
            if f < CLOUD_MIN_RADIUS {
                return None;
            }
            self.set_radius(f);
        }

        let mut hits = Vec::new();
        if self.tick_count % CLOUD_TIME_BETWEEN_APPLICATIONS == 0 {
            self.victims.retain(|(_, expiry)| self.tick_count < *expiry);
            let mut list = self.base_potion_effects(true);
            list.extend(self.effects.iter().cloned());
            if list.is_empty() {
                self.victims.clear();
            } else {
                for target in targets {
                    if self.victims.iter().any(|(id, _)| *id == target.id)
                        || !target.affected_by_potions
                    {
                        continue;
                    }
                    let dx = target.position.x - self.position.x;
                    let dz = target.position.z - self.position.z;
                    if dx * dx + dz * dz > f * f {
                        continue;
                    }

                    self.victims
                        .push((target.id, self.tick_count + self.reapplication_delay));

                    for effect in &list {
                        if effect.instant {
                            // `MobEffect.applyInstantenousEffect` avec d = 0.5 :
                            // `(int)(0.5 × (6 << amplifier) + 0.5)`. Le
                            // décalage est borné pour rester valide en i32
                            // (les amplificateurs utiles vont de 0 à 4).
                            let amplifier = effect.amplifier.clamp(0, 20);
                            let damage =
                                (0.5 * (6i32 << amplifier) as f32 + 0.5) as i32 as f32;
                            hits.push(CloudEffectHit {
                                target_id: target.id,
                                effect: effect.clone(),
                                instant_damage: damage.max(0.0),
                            });
                        } else {
                            hits.push(CloudEffectHit {
                                target_id: target.id,
                                effect: effect.clone(),
                                instant_damage: 0.0,
                            });
                        }
                    }

                    if self.radius_on_use != 0.0 {
                        f += self.radius_on_use;
                        if f < CLOUD_MIN_RADIUS {
                            return None;
                        }
                        self.set_radius(f);
                    }

                    if self.duration_on_use != 0 {
                        self.duration += self.duration_on_use;
                        if self.duration <= 0 {
                            return None;
                        }
                    }
                }
            }
        }

        Some(hits)
    }

    /// Branche **client** de `AreaEffectCloud.tick` (l.156-197) : émet les
    /// particules dans la file globale (plafonnée).
    fn emit_client_particles(&mut self, waiting: bool) {
        if waiting && self.rng.next_int(2) == 0 {
            return;
        }

        let (count, spread) = if waiting {
            (2, 0.2)
        } else {
            let r = self.radius;
            ((std::f32::consts::PI * r * r).ceil() as usize, r)
        };

        let mut out = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let angle = self.rng.next_f32() * std::f32::consts::TAU;
            let dist = self.rng.next_f32().sqrt() * spread;
            let position = Vector3::new(
                self.position.x + angle.cos() * dist,
                self.position.y,
                self.position.z + angle.sin() * dist,
            );
            let (velocity, color) = match self.particle {
                CloudParticle::EntityEffect => {
                    let k = if waiting && self.rng.next_int(2) == 0 {
                        0x00FF_FFFF
                    } else {
                        self.color
                    };
                    (
                        Vector3::new(
                            ((k >> 16) & 255) as f32 / 255.0,
                            ((k >> 8) & 255) as f32 / 255.0,
                            (k & 255) as f32 / 255.0,
                        ),
                        k,
                    )
                }
                CloudParticle::DragonBreath => {
                    if waiting {
                        (Vector3::new(0.0, 0.0, 0.0), 0)
                    } else {
                        (
                            Vector3::new(
                                (0.5 - self.rng.next_f32()) * 0.15,
                                0.01,
                                (0.5 - self.rng.next_f32()) * 0.15,
                            ),
                            0,
                        )
                    }
                }
            };
            out.push(CloudParticleSpawn {
                particle: self.particle,
                position,
                velocity,
                color,
            });
        }
        push_cloud_particles(out);
    }
}

/// `PotionUtils.getColor(Collection<MobEffectInstance>)` (l.87-117).
pub fn potion_color(effects: &[CloudEffect]) -> u32 {
    let mut f = 0.0f32;
    let mut f1 = 0.0f32;
    let mut f2 = 0.0f32;
    let mut j = 0i32;
    for effect in effects {
        if effect.visible {
            let k = effect.color;
            let l = effect.amplifier + 1;
            f += (l * ((k >> 16) & 255) as i32) as f32 / 255.0;
            f1 += (l * ((k >> 8) & 255) as i32) as f32 / 255.0;
            f2 += (l * (k & 255) as i32) as f32 / 255.0;
            j += l;
        }
    }
    if j == 0 {
        0
    } else {
        let r = (f / j as f32 * 255.0) as i32;
        let g = (f1 / j as f32 * 255.0) as i32;
        let b = (f2 / j as f32 * 255.0) as i32;
        (((r << 16) | (g << 8) | b) as u32) & 0x00FF_FFFF
    }
}

/// Nuage de `DragonFireball.onHit` : rayon 3, durée 600, rayon final 7
/// (`radiusPerTick = (7 − 3) / 600`), particule `DRAGON_BREATH`, `HARM` II.
pub fn dragon_fireball_cloud(position: Vector3<f32>, seed: u32) -> AreaEffectCloud {
    let mut cloud = AreaEffectCloud::new(position, seed);
    cloud.set_particle(CloudParticle::DragonBreath);
    cloud.set_radius(DRAGON_FIREBALL_CLOUD_RADIUS);
    cloud.set_duration(DRAGON_FIREBALL_CLOUD_DURATION);
    cloud.set_radius_per_tick(
        (DRAGON_FIREBALL_CLOUD_FINAL_RADIUS - cloud.radius())
            / DRAGON_FIREBALL_CLOUD_DURATION as f32,
    );
    cloud.add_effect(CloudEffect::harm(1));
    cloud
}

/// Nuage de `DragonSittingFlamingPhase` : rayon 5, durée 200, particule
/// `DRAGON_BREATH`, `HARM` I (amplificateur 0), `waitTime` par défaut 20
/// (`AreaEffectCloud` n'appelle pas `setWaitTime`).
pub fn dragon_breath_cloud(position: Vector3<f32>, seed: u32) -> AreaEffectCloud {
    let mut cloud = AreaEffectCloud::new(position, seed);
    cloud.set_particle(CloudParticle::DragonBreath);
    cloud.set_radius(DRAGON_BREATH_CLOUD_RADIUS);
    cloud.set_duration(DRAGON_BREATH_CLOUD_DURATION);
    cloud.add_effect(CloudEffect::harm(0));
    cloud.breath_cloud = true;
    cloud
}

// ── Registre de nuages (thread-local, même motif que `entity::projectile`) ──
//
// `main.rs` n'appartient pas à ce lot : les nuages vivent dans une file
// thread-local consommée par `app::mobs` (tick) et `app::frame` (particules).
// Ils sont détruits par `clear_area_effect_clouds` au changement de monde.

use std::cell::RefCell;

thread_local! {
    static CLOUDS: RefCell<Vec<AreaEffectCloud>> = const { RefCell::new(Vec::new()) };
    static CLOUD_PARTICLES: RefCell<Vec<CloudParticleSpawn>> =
        const { RefCell::new(Vec::new()) };
}

/// Accès en lecture au registre (rendu/diagnostic).
pub fn with_area_effect_clouds<R>(f: impl FnOnce(&[AreaEffectCloud]) -> R) -> R {
    CLOUDS.with(|clouds| f(&clouds.borrow()))
}

/// Accès en écriture au registre (spawn d'un nuage).
pub fn with_area_effect_clouds_mut<R>(f: impl FnOnce(&mut Vec<AreaEffectCloud>) -> R) -> R {
    CLOUDS.with(|clouds| f(&mut clouds.borrow_mut()))
}

/// Ajoute un nuage au registre (l'App en crée un par événement/impact).
pub fn push_area_effect_cloud(cloud: AreaEffectCloud) {
    with_area_effect_clouds_mut(|clouds| {
        if clouds.len() < 64 {
            clouds.push(cloud);
        }
    });
}

/// `DragonSittingFlamingPhase.end()` : retire du registre les nuages de
/// souffle du dragon (`discard`), sans toucher aux nuages de `DragonFireball`.
pub fn dismiss_dragon_breath_clouds() {
    with_area_effect_clouds_mut(|clouds| clouds.retain(|cloud| !cloud.is_breath_cloud()));
}

/// Vide le registre (changement de monde, tests).
pub fn clear_area_effect_clouds() {
    CLOUDS.with(|clouds| clouds.borrow_mut().clear());
    CLOUD_PARTICLES.with(|particles| particles.borrow_mut().clear());
}

/// Met en file les particules d'un tick client (plafond moteur).
fn push_cloud_particles(particles: Vec<CloudParticleSpawn>) {
    if particles.is_empty() {
        return;
    }
    CLOUD_PARTICLES.with(|queue| {
        let mut queue = queue.borrow_mut();
        let room = 4096usize.saturating_sub(queue.len());
        queue.extend(particles.into_iter().take(room));
    });
}

/// Vide et retourne les particules en attente (appelé par `app::frame`).
pub fn take_cloud_particles() -> Vec<CloudParticleSpawn> {
    CLOUD_PARTICLES.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

/// Avance tous les nuages d'un tick serveur et retourne les applications
/// d'effets (l'App applique les dégâts/effets aux cibles correspondantes).
pub fn tick_area_effect_clouds(targets: &[CloudTarget]) -> Vec<CloudEffectHit> {
    let mut hits = Vec::new();
    with_area_effect_clouds_mut(|clouds| {
        clouds.retain_mut(|cloud| match cloud.tick(targets) {
            Some(cloud_hits) => {
                hits.extend(cloud_hits);
                true
            }
            None => false,
        });
    });
    hits
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vector3<f32> {
        Vector3::new(x, y, z)
    }

    fn dragon() -> EnderDragon {
        EnderDragon::new(v(0.0, 100.0, 0.0), 0x1234_5678)
    }

    fn step(dragon: &mut EnderDragon, ctx: &BossContext, ticks: usize) -> Vec<BossEvent> {
        let mut events = Vec::new();
        for _ in 0..ticks {
            events.extend(dragon.tick(ctx));
        }
        events
    }

    // ── Ender Dragon ───────────────────────────────────────────────────────

    #[test]
    fn dragon_initial_state_and_dimensions() {
        let dragon = dragon();
        assert_eq!(dragon.health(), 200.0);
        assert_eq!(dragon.max_health(), 200.0);
        assert_eq!(dragon.phase(), DragonPhase::Hover);
        assert_eq!(dragon.phase_ticks(), 0);
        assert!(!dragon.is_dead());
        let aabb = dragon.aabb();
        assert!((aabb.max.x - aabb.min.x - 16.0).abs() < 1e-4);
        assert!((aabb.max.y - aabb.min.y - 8.0).abs() < 1e-4);
    }

    #[test]
    fn dragon_part_hitboxes_and_wing_damage() {
        let dragon = dragon();
        assert_eq!(
            dragon.hit_part(dragon.head_position()),
            Some(DragonPart::Head)
        );
        assert_eq!(
            dragon.hit_part(dragon.part_center(DragonPart::Body)),
            Some(DragonPart::Body)
        );
        assert_eq!(
            dragon.hit_part(dragon.part_center(DragonPart::WingLeft)),
            Some(DragonPart::WingLeft)
        );
        assert_eq!(dragon.hitboxes().len(), 6);
        assert!(dragon
            .hit_part(dragon.position() + v(0.0, 60.0, 0.0))
            .is_none());

        // Vanilla : la tête prend les dégâts pleins, les ailes/corps sont réduits.
        let mut head = dragon.clone();
        let mut wing = dragon.clone();
        assert!(head.damage_part(DragonPart::Head, 40.0));
        assert!(wing.damage_part(DragonPart::WingLeft, 40.0));
        assert!(head.health() < wing.health());
        // 40 / 4 + min(40, 1) = 11.
        assert!((dragon.health() - wing.health() - 11.0).abs() < 1e-4);
    }

    #[test]
    fn dragon_strafe_fires_fireball_then_returns_to_holding() {
        let mut dragon = dragon();
        dragon.set_phase(DragonPhase::StrafePlayer);
        let target = BossTarget::new(v(20.0, 100.0, 0.0));
        dragon.set_strafe_target(target);
        let ctx = BossContext::with_target(target);

        let mut fired = None;
        let mut sound = false;
        let mut before_fire = None;
        for tick in 1..=600 {
            let before = dragon.clone();
            let events = dragon.tick(&ctx);
            for event in &events {
                if matches!(
                    event,
                    BossEvent::Sound {
                        sound: BossSound::DragonFireball,
                        ..
                    }
                ) {
                    sound = true;
                }
                if let BossEvent::SpawnProjectile {
                    projectile,
                    origin,
                    direction,
                } = *event
                {
                    fired = Some((tick, projectile, origin, direction));
                    before_fire = Some(before.clone());
                }
            }
            if fired.is_some() {
                break;
            }
        }

        let (tick, projectile, origin, direction) = fired.expect("boule de feu attendue");
        assert_eq!(projectile, BossProjectile::DragonFireball);
        assert!(tick >= DRAGON_FIREBALL_CHARGE as usize, "charge >= 5 ticks");
        assert!(sound, "son de tir DragonFireball");
        assert!(origin.magnitude() > 0.0);
        assert!((direction.magnitude() - 1.0).abs() < 1e-3);

        // Position Vanilla (`DragonStrafePlayerPhase.doServerTick` l.62-76) :
        // `head - viewVector * 1.0`, `head.getY(0.5) + 0.5` ; notre
        // `head_position()` place la tête à +1.5, d'où `head.y - 0.5`.
        let before = before_fire.expect("état avant tir");
        let yaw = before.yaw().to_radians();
        let view = v(-yaw.sin(), 0.0, yaw.cos());
        let head = before.head_position();
        let expected_origin = v(head.x - view.x, head.y - 0.5, head.z - view.z);
        assert!(
            (origin - expected_origin).magnitude() < 1e-3,
            "origine {origin:?}, attendue {expected_origin:?}"
        );

        // Direction normalisée vers `attackTarget.getY(0.5)` (+0.9 pour un
        // joueur de 1,8 bloc) et puissance `AbstractHurtingProjectile` 0.1.
        let target_mid = v(target.position.x, target.position.y + 0.9, target.position.z);
        let expected_direction = (target_mid - origin).normalize();
        assert!(
            (direction - expected_direction).magnitude() < 1e-3,
            "direction {direction:?}, attendue {expected_direction:?}"
        );
        let velocity = direction * DRAGON_FIREBALL_POWER;
        assert!((velocity.magnitude() - 0.1).abs() < 1e-5);
        assert!((velocity - expected_direction * 0.1).magnitude() < 1e-4);

        assert_eq!(dragon.phase(), DragonPhase::HoldingPattern);
        assert_eq!(dragon.fireball_charge(), 0);

        // Hors de portée (distance² >= 4096) : charge nulle, aucun tir.
        let mut far = EnderDragon::new(v(0.0, 100.0, 0.0), 0x1234_5678);
        far.set_phase(DragonPhase::StrafePlayer);
        let far_target = BossTarget::new(v(0.0, 100.0, 100.0));
        far.set_strafe_target(far_target);
        let far_ctx = BossContext::with_target(far_target);
        for _ in 0..20 {
            let events = far.tick(&far_ctx);
            assert!(!events.iter().any(|e| matches!(
                e,
                BossEvent::SpawnProjectile {
                    projectile: BossProjectile::DragonFireball,
                    ..
                }
            )));
        }
        assert_eq!(far.fireball_charge(), 0);
    }

    #[test]
    fn dragon_landing_approach_lands_scans_takes_off_and_returns_to_holding() {
        let mut dragon = dragon();
        dragon.set_portal(v(0.0, 100.0, 0.0));
        dragon.set_perch(v(0.0, 100.0, 0.0));
        dragon.set_phase(DragonPhase::LandingApproach);
        let ctx = BossContext::default();

        let mut saw_landing = false;
        for _ in 0..3000 {
            dragon.tick(&ctx);
            if dragon.phase() == DragonPhase::Landing {
                saw_landing = true;
                break;
            }
        }
        assert!(
            saw_landing,
            "atterrissage attendu, phase = {:?}",
            dragon.phase()
        );

        let mut saw_scanning = false;
        for _ in 0..3000 {
            dragon.tick(&ctx);
            if dragon.phase() == DragonPhase::SittingScanning {
                saw_scanning = true;
                break;
            }
        }
        assert!(
            saw_scanning,
            "scan assis attendu, phase = {:?}",
            dragon.phase()
        );
        assert_eq!(dragon.flame_count(), 0, "Landing remet flameCount à 0");
        // Re-dispatch de la nouvelle phase dans le tick de transition :
        // `SittingScanning.doServerTick` a déjà été appelé une fois.
        assert_eq!(dragon.scanning_time(), 1);

        // Sans cible : `scanningTime >= 100` → Takeoff (tick 100).
        for _ in 0..98 {
            dragon.tick(&ctx);
            assert_eq!(dragon.phase(), DragonPhase::SittingScanning);
        }
        assert_eq!(dragon.scanning_time(), 99);
        dragon.tick(&ctx);
        assert_eq!(dragon.phase(), DragonPhase::Takeoff);

        // Décollage : retour à HoldingPattern une fois à plus de 10 blocs.
        let mut back = false;
        for _ in 0..3000 {
            dragon.tick(&ctx);
            if dragon.phase() == DragonPhase::HoldingPattern {
                back = true;
                break;
            }
        }
        assert!(
            back,
            "retour HoldingPattern attendu, phase = {:?}",
            dragon.phase()
        );
    }

    #[test]
    fn dragon_crystal_heals_one_per_ten_ticks() {
        let mut dragon = dragon();
        assert!(dragon.damage(50.0));
        let hp = dragon.health();
        assert!(hp < DRAGON_MAX_HEALTH);

        let crystal = BossCrystal::new(dragon.position(), true);
        let crystals = [crystal];
        let ctx = BossContext::with_crystals(None, &crystals);

        let events = step(&mut dragon, &ctx, 10);
        let healed: f32 = events
            .iter()
            .filter_map(|e| match e {
                BossEvent::Heal { amount } => Some(*amount),
                _ => None,
            })
            .sum();
        assert!(healed >= 1.0, "soin attendu, events = {events:?}");
        assert!((dragon.health() - hp - healed).abs() < 1e-4);
        assert!(dragon.crystal_healing().active);
        assert_eq!(dragon.crystal_healing().source, Some(crystal.position));
        assert!(dragon.crystal_healed_total() >= 1.0);
    }

    #[test]
    fn dragon_crystal_out_of_range_does_not_heal() {
        let mut dragon = dragon();
        assert!(dragon.damage(50.0));
        let hp = dragon.health();
        let crystal = BossCrystal::new(v(100.0, 100.0, 0.0), true);
        let crystals = [crystal];
        let ctx = BossContext::with_crystals(None, &crystals);
        let events = step(&mut dragon, &ctx, 30);
        assert!(!events.iter().any(|e| matches!(e, BossEvent::Heal { .. })));
        assert!((dragon.health() - hp).abs() < 1e-4);
        assert!(!dragon.crystal_healing().active);
    }

    #[test]
    fn dragon_client_effects_particules_et_sons() {
        // `DragonLandingPhase.doClientTick` : 8 `DRAGON_BREATH` par tick.
        let mut landing = dragon().with_targets(v(0.0, 100.0, 0.0), v(100.0, 100.0, 100.0));
        landing.set_phase(DragonPhase::Landing);
        landing.collision_cooldown = i32::MAX;
        let events = landing.tick(&BossContext::default());
        let breath: Vec<_> = events
            .iter()
            .filter(|e| matches!(
                e,
                BossEvent::Particle {
                    particle: BossParticleKind::DragonBreath,
                    ..
                }
            ))
            .collect();
        assert_eq!(breath.len(), 8, "8 particules DRAGON_BREATH par tick de Landing");
        assert_eq!(landing.phase(), DragonPhase::Landing);

        // `DragonSittingFlamingPhase.doClientTick` : 8×6 aux ticks pairs < 10.
        let mut flaming =
            dragon().with_targets(v(100.0, 100.0, 100.0), v(100.0, 100.0, 100.0));
        flaming.set_phase(DragonPhase::SittingFlaming);
        let mut counts = Vec::new();
        for _ in 0..4 {
            let events = flaming.tick(&BossContext::default());
            let n = events
                .iter()
                .filter(|e| matches!(
                    e,
                    BossEvent::Particle {
                        particle: BossParticleKind::DragonBreath,
                        ..
                    }
                ))
                .count();
            counts.push(n);
        }
        assert_eq!(counts, vec![0, 48, 0, 48]);

        // Rugissement d'ambiance : `growlTime` 100 → premier rugissement au
        // 101e tick hors phase assise (`Landing`), puis `200 + rand(200)`.
        let mut growler = dragon().with_targets(v(0.0, 100.0, 0.0), v(100.0, 100.0, 100.0));
        growler.set_phase(DragonPhase::Landing);
        growler.collision_cooldown = i32::MAX;
        let events = step(&mut growler, &BossContext::default(), 100);
        assert!(!events.iter().any(|e| matches!(
            e,
            BossEvent::Sound {
                sound: BossSound::DragonGrowl,
                ..
            }
        )));
        let events = growler.tick(&BossContext::default());
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::Sound {
                sound: BossSound::DragonGrowl,
                ..
            }
        )));

        // Battement : `flapTime` avance et `isFlapping` déclenche `DragonFlap`.
        let mut sitting = dragon();
        sitting.set_phase(DragonPhase::SittingScanning);
        let events = step(&mut sitting, &BossContext::default(), 8);
        assert!((sitting.flap_time() - 0.8).abs() < 1e-4, "{}", sitting.flap_time());
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::Sound {
                sound: BossSound::DragonFlap,
                ..
            }
        )));
    }

    #[test]
    fn dragon_death_animation_emits_xp_12000() {
        let mut dragon = dragon();
        assert!(dragon.damage(10_000.0));
        assert_eq!(dragon.phase(), DragonPhase::Die);
        assert_eq!(dragon.health(), 1.0);
        // Entre dans `tickDeath` : la branche `isDeadOrDying()` n'est prise
        // qu'avec des PV nuls (en jeu, `DragonDeathPhase` les met à 0 quand le
        // dragon atteint le podium, ou l'App les synchronise à 0).
        dragon.set_health(0.0);

        let ctx = BossContext::default();
        let events = step(&mut dragon, &ctx, DRAGON_DEATH_TICKS as usize);
        assert!(dragon.is_dead());
        assert_eq!(dragon.health(), 0.0);
        // `tickDeath` : 10 orbes `floor(12000 × 0.08) = 960` (ticks 155..200
        // par 5) + `floor(12000 × 0.2) = 2400` au tick 200 = 12000.
        let xp_parts: Vec<i32> = events
            .iter()
            .filter_map(|e| match e {
                BossEvent::Experience { amount } => Some(*amount),
                _ => None,
            })
            .collect();
        assert_eq!(xp_parts.len(), 11, "10 orbes intermédiaires + 1 final");
        assert!(xp_parts[..10].iter().all(|&a| a == 960));
        assert_eq!(xp_parts[10], 2400);
        assert_eq!(xp_parts.iter().sum::<i32>(), DRAGON_XP);
        // L'événement de fin reste émis une fois (xp portée par `Experience`).
        assert!(events
            .iter()
            .any(|e| matches!(e, BossEvent::Die { xp } if *xp == 0)));
        // L'œuf du dragon est déposé une seule fois à la mort.
        let eggs = events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    BossEvent::DropItem {
                        item: BossItem::DragonEgg,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(eggs, 1, "un seul œuf de dragon");
        // `tickDeath` : `move(SELF, (0, 0.1, 0))` à chaque tick (200 × 0.1).
        assert!((dragon.position().y - 120.0).abs() < 1e-2, "y={}", dragon.position().y);
        // `tickDeath` : `EXPLOSION_EMITTER` à chaque tick 180..=200 (21).
        let emitters = events
            .iter()
            .filter(|e| matches!(
                e,
                BossEvent::Particle {
                    particle: BossParticleKind::ExplosionEmitter,
                    ..
                }
            ))
            .count();
        assert_eq!(emitters, 21, "émetteurs de mort 180..=200");
        // Plus de dégâts une fois mort.
        assert!(!dragon.damage(10.0));
    }

    #[test]
    fn dragon_death_xp_500_split_for_respawn() {
        let mut dragon = dragon();
        dragon.set_xp_reward(DRAGON_RESPAWN_XP);
        assert!(dragon.damage(10_000.0));
        dragon.set_health(0.0);
        let events = step(&mut dragon, &BossContext::default(), DRAGON_DEATH_TICKS as usize);
        let xp_parts: Vec<i32> = events
            .iter()
            .filter_map(|e| match e {
                BossEvent::Experience { amount } => Some(*amount),
                _ => None,
            })
            .collect();
        // 10 × floor(500 × 0.08) + floor(500 × 0.2) = 400 + 100 = 500.
        assert_eq!(xp_parts.len(), 11);
        assert!(xp_parts[..10].iter().all(|&a| a == 40));
        assert_eq!(xp_parts[10], 100);
        assert_eq!(xp_parts.iter().sum::<i32>(), DRAGON_RESPAWN_XP);
    }

    /// `DragonDeathPhase.doServerTick` : santé 1 si la distance² au podium
    /// est dans `[100, 22500]` (le dragon vole vers le podium), sinon 0
    /// (la mort par `tickDeath` démarre) ; la cible vient de
    /// `BossContext::podium` (repli `perch`).
    #[test]
    fn dragon_dying_phase_podium_et_bascule_de_sante() {
        // Trop près (< 10 blocs) : santé 0 immédiatement, pas de vol long.
        let mut near = dragon().with_targets(v(0.0, 100.0, 0.0), v(0.0, 100.0, 0.0));
        assert!(near.damage(10_000.0));
        assert_eq!(near.phase(), DragonPhase::Dying);
        near.tick(&BossContext::default());
        assert_eq!(near.health(), 0.0, "d² = 0 < 100 → santé 0");

        // Trop loin (> 150 blocs) : santé 0 immédiatement.
        let mut far = dragon().with_targets(v(0.0, 300.0, 0.0), v(0.0, 300.0, 0.0));
        assert!(far.damage(10_000.0));
        far.tick(&BossContext::default());
        assert_eq!(far.health(), 0.0, "d² = 40 000 > 22 500 → santé 0");

        // Dans la fenêtre : santé 1, vol vers le podium (y descend), puis la
        // santé bascule à 0 à moins de 10 blocs et la mort commence.
        let mut flying = dragon().with_targets(v(0.0, 100.0, 0.0), v(0.0, 80.0, 0.0));
        assert!(flying.damage(10_000.0));
        let ctx = BossContext::default();
        flying.tick(&ctx);
        assert_eq!(flying.health(), 1.0, "d² = 400 ∈ [100, 22500]");
        assert!(flying.position().y < 100.0, "vole vers le podium");
        let mut switched = false;
        for _ in 0..400 {
            flying.tick(&ctx);
            if flying.health() == 0.0 {
                let d = distance_sq(flying.position(), v(0.0, 80.0, 0.0));
                assert!(d < 100.0 || d > 22500.0, "bascule hors fenêtre : d²={d}");
                switched = true;
                break;
            }
        }
        assert!(switched, "le dragon finit par basculer en santé 0");
        assert_eq!(flying.phase(), DragonPhase::Dying);
        // Le tick suivant entre dans `tickDeath` (mort à 200 ticks).
        let mut died = false;
        for _ in 0..(DRAGON_DEATH_TICKS + 20) {
            let events = flying.tick(&ctx);
            if events.iter().any(|e| matches!(e, BossEvent::Die { .. })) {
                died = true;
                break;
            }
        }
        assert!(died, "animation de mort terminée après la bascule");

        // `BossContext::podium` prime sur `perch`.
        let mut via_ctx = dragon().with_targets(v(0.0, 80.0, 0.0), v(0.0, 80.0, 0.0));
        assert!(via_ctx.damage(10_000.0));
        let target = v(0.0, 100.0, 0.0);
        let ctx_podium = BossContext {
            podium: Some(target),
            ..BossContext::default()
        };
        via_ctx.tick(&ctx_podium);
        assert_eq!(via_ctx.health(), 0.0, "podium (d²=0) prime sur perch");
    }

    #[test]
    fn dragon_hurt_sources_and_sitting_phases() {
        // `Landing` n'est pas une phase assise (`AbstractDragonSittingPhase`
        // ne couvre que SITTING_FLAMING/SCANNING/ATTACKING = `BreathAttack`).
        assert!(!DragonPhase::Landing.is_sitting());
        assert!(DragonPhase::BreathAttack.is_sitting());

        // Sources non-joueur/non-explosion : `hurt` retourne vrai mais ne
        // réduit pas les PV.
        let mut d = dragon();
        assert!(d.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Other));
        assert!(d.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Arrow));
        assert_eq!(d.health(), DRAGON_MAX_HEALTH);

        // Joueur, projectile de joueur et explosion blessent.
        assert!(d.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Explosion));
        assert_eq!(d.health(), DRAGON_MAX_HEALTH - 20.0);
        assert!(d.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Player));
        assert_eq!(d.health(), DRAGON_MAX_HEALTH - 40.0);
        assert!(d.hurt_part_with_source(DragonPart::Head, 10.0, DragonHurtSource::PlayerArrow));
        assert_eq!(d.health(), DRAGON_MAX_HEALTH - 50.0);

        // En phase assise : `onHurt` annule les flèches directes (dégâts 0),
        // une explosion ou un joueur au corps à corps blesse.
        let mut sitting = dragon();
        sitting.set_phase(DragonPhase::BreathAttack);
        assert!(!sitting.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Arrow));
        assert!(!sitting.hurt_part_with_source(
            DragonPart::Head,
            20.0,
            DragonHurtSource::PlayerArrow
        ));
        assert_eq!(sitting.health(), DRAGON_MAX_HEALTH);
        assert!(sitting.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Explosion));
        assert_eq!(sitting.health(), DRAGON_MAX_HEALTH - 20.0);

        // `Landing` n'accumule pas de dégâts assis : un coup létal passe en Die.
        let mut landing = dragon();
        landing.set_phase(DragonPhase::Landing);
        assert!(landing.hurt_part_with_source(
            DragonPart::Head,
            10_000.0,
            DragonHurtSource::Player
        ));
        assert_eq!(landing.phase(), DragonPhase::Die);
        assert_eq!(landing.health(), 1.0);
    }

    #[test]
    fn dragon_sitting_damage_forces_takeoff() {
        let mut dragon = dragon();
        dragon.set_phase(DragonPhase::BreathAttack);
        // 25 % de 200 = 50 PV. La tête prend les dégâts pleins.
        let mut events = Vec::new();
        for _ in 0..6 {
            assert!(dragon.damage_part(DragonPart::Head, 10.0));
            events.extend(dragon.tick(&BossContext::default()));
            if dragon.phase() != DragonPhase::BreathAttack {
                break;
            }
        }
        assert_eq!(dragon.phase(), DragonPhase::Takeoff);
        assert!(events
            .iter()
            .any(|e| matches!(e, BossEvent::PhaseChanged { .. })));
    }

    #[test]
    fn dragon_collision_damage_events() {
        let mut dragon = dragon();
        // Un premier tick stabilise le virage (le lacet suit la cible de vol) ;
        // on place ensuite la cible dans la tête, 6.5 blocs devant.
        dragon.tick(&BossContext::default());
        let head = dragon.head_position();
        let target = BossTarget::new(head - v(0.0, 1.0, 0.0));
        let ctx = BossContext::with_target(target);
        let events = dragon.tick(&ctx);
        let collision = events.iter().find_map(|e| match e {
            BossEvent::CollisionDamage {
                amount, knockback, ..
            } => Some((*amount, *knockback)),
            _ => None,
        });
        let (amount, knockback) = collision.expect("dégâts de collision attendus");
        assert_eq!(amount, DRAGON_HEAD_DAMAGE);
        assert!(knockback.x.abs() > 0.0 || knockback.z.abs() > 0.0);
    }

    #[test]
    fn dragon_crystal_destruction_triggers_strafe() {
        let mut dragon = dragon();
        let target = BossTarget::new(v(20.0, 100.0, 0.0));
        // Premier tick : 3 cristaux vivants (pas de perte).
        let alive = [
            BossCrystal::new(v(1.0, 100.0, 0.0), true),
            BossCrystal::new(v(2.0, 100.0, 0.0), true),
            BossCrystal::new(v(3.0, 100.0, 0.0), true),
        ];
        let ctx = BossContext::with_crystals(Some(target), &alive);
        dragon.tick(&ctx);
        assert_eq!(dragon.phase(), DragonPhase::Hover);

        // Un cristal détruit : la phase passe en Strafe.
        let partially = [
            BossCrystal::new(v(1.0, 100.0, 0.0), true),
            BossCrystal::new(v(2.0, 100.0, 0.0), false),
            BossCrystal::new(v(3.0, 100.0, 0.0), false),
        ];
        let ctx = BossContext::with_crystals(Some(target), &partially);
        let events = dragon.tick(&ctx);
        assert_eq!(dragon.phase(), DragonPhase::Strafe);
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::PhaseChanged {
                phase: BossPhase::Dragon(DragonPhase::Strafe)
            }
        )));

        // L'API explicite fonctionne aussi.
        let mut other = EnderDragon::new(v(0.0, 100.0, 0.0), 0x1234_5678);
        assert!(other.on_crystal_destroyed(&ctx));
        assert_eq!(other.phase(), DragonPhase::Strafe);
    }

    #[test]
    fn dragon_is_deterministic() {
        let mut a = dragon();
        let mut b = dragon();
        let target = BossTarget::new(v(12.0, 104.0, -9.0));
        let crystals = [BossCrystal::new(v(4.0, 100.0, 4.0), true)];
        let ctx = BossContext::with_crystals(Some(target), &crystals);

        let events_a = step(&mut a, &ctx, 300);
        let events_b = step(&mut b, &ctx, 300);

        assert_eq!(events_a, events_b);
        assert_eq!(a.position(), b.position());
        assert_eq!(a.velocity(), b.velocity());
        assert_eq!(a.phase(), b.phase());
        assert_eq!(a.health(), b.health());
    }

    #[test]
    fn dragon_hover_uses_arena_crystals_count() {
        // Graine dont le premier `nextInt(3)` vaut 0 mais `nextInt(5)` non nul.
        let mut seed = 1u32;
        loop {
            let mut rng = BossRng::new(seed);
            let a = rng.next_int(3);
            let b = rng.next_int(5);
            if a == 0 && b != 0 {
                break;
            }
            seed = seed.wrapping_add(1);
        }
        let crystals = [
            BossCrystal::new(v(1.0, 100.0, 0.0), true),
            BossCrystal::new(v(2.0, 100.0, 0.0), true),
            BossCrystal::new(v(3.0, 100.0, 0.0), true),
            BossCrystal::new(v(4.0, 100.0, 0.0), true),
            BossCrystal::new(v(5.0, 100.0, 0.0), true),
        ];
        // Chemin terminé : `findNewTarget` évalue `nextInt(crystalsAlive + 3)`.
        // Avec `crystalsAlive = 0` (piliers) : `nextInt(3) == 0` → LandingApproach.
        let mut a = EnderDragon::new(v(0.0, 100.0, 0.0), seed);
        a.holding_path = Some(DragonPath::new(Vec::new()));
        let ctx_a = BossContext {
            target: None,
            crystals: &crystals,
            arena_crystals: Some(0),
            podium: None,
        };
        // Avec `crystalsAlive = 2` : `nextInt(5) != 0` → pas d'atterrissage
        // (les 5 cristaux du contexte ne doivent pas être comptés).
        let mut b = EnderDragon::new(v(0.0, 100.0, 0.0), seed);
        b.holding_path = Some(DragonPath::new(Vec::new()));
        let ctx_b = BossContext {
            target: None,
            crystals: &crystals,
            arena_crystals: Some(2),
            podium: None,
        };
        a.tick(&ctx_a);
        b.tick(&ctx_b);
        assert_eq!(a.phase(), DragonPhase::LandingApproach);
        assert_eq!(b.phase(), DragonPhase::HoldingPattern);
        assert_eq!(a.arena_crystals(), Some(0));
        assert!(a.has_dragon_fight());
    }

    #[test]
    fn dragon_hover_eventually_chooses_a_phase() {
        let mut dragon = dragon();
        let target = BossTarget::new(v(30.0, 100.0, 0.0));
        let ctx = BossContext::with_target(target);
        let mut changed = false;
        for _ in 0..6000 {
            let events = dragon.tick(&ctx);
            if events
                .iter()
                .any(|e| matches!(e, BossEvent::PhaseChanged { .. }))
            {
                changed = true;
                break;
            }
        }
        assert!(changed, "aucune transition depuis Hover");
        assert!(matches!(
            dragon.phase(),
            DragonPhase::StrafePlayer | DragonPhase::LandingApproach
        ));
    }

    // ── D9 : phases distinctes, vitesses, scan, souffle, onHurt ───────────

    #[test]
    fn dragon_phase_ids_names_and_speeds_match_vanilla() {
        let expected = [
            (DragonPhase::HoldingPattern, 0, "HoldingPattern"),
            (DragonPhase::StrafePlayer, 1, "StrafePlayer"),
            (DragonPhase::LandingApproach, 2, "LandingApproach"),
            (DragonPhase::Landing, 3, "Landing"),
            (DragonPhase::Takeoff, 4, "Takeoff"),
            (DragonPhase::SittingFlaming, 5, "SittingFlaming"),
            (DragonPhase::SittingScanning, 6, "SittingScanning"),
            (DragonPhase::SittingAttacking, 7, "SittingAttacking"),
            (DragonPhase::ChargingPlayer, 8, "ChargingPlayer"),
            (DragonPhase::Dying, 9, "Dying"),
            (DragonPhase::Hovering, 10, "Hover"),
        ];
        assert_eq!(DragonPhase::count(), 11);
        for (phase, id, name) in expected {
            assert_eq!(phase.id(), id);
            assert_eq!(DragonPhase::from_id(id), phase);
            assert_eq!(phase.name(), name);
        }
        assert_eq!(DragonPhase::from_id(99), DragonPhase::HoldingPattern);

        // `getFlySpeed` : défaut 0.6, Hover 1.0, Landing 1.5, Charge/Death 3.0.
        assert_eq!(DragonPhase::HoldingPattern.fly_speed(), 0.6);
        assert_eq!(DragonPhase::StrafePlayer.fly_speed(), 0.6);
        assert_eq!(DragonPhase::LandingApproach.fly_speed(), 0.6);
        assert_eq!(DragonPhase::Landing.fly_speed(), 1.5);
        assert_eq!(DragonPhase::Takeoff.fly_speed(), 0.6);
        assert_eq!(DragonPhase::SittingFlaming.fly_speed(), 0.6);
        assert_eq!(DragonPhase::ChargingPlayer.fly_speed(), 3.0);
        assert_eq!(DragonPhase::Dying.fly_speed(), 3.0);
        assert_eq!(DragonPhase::Hovering.fly_speed(), 1.0);

        // `getTurnSpeed` : défaut `0.7 / min(h+1, 40) / (h+1)`, Landing
        // `min(h+1, 40) / (h+1)`.
        assert!((DragonPhase::HoldingPattern.turn_speed_for(0.0) - 0.7).abs() < 1e-6);
        assert!((DragonPhase::HoldingPattern.turn_speed_for(9.0) - 0.007).abs() < 1e-7);
        assert!(
            (DragonPhase::HoldingPattern.turn_speed_for(100.0) - 0.7 / 40.0 / 101.0).abs()
                < 1e-7
        );
        assert!((DragonPhase::Landing.turn_speed_for(0.0) - 1.0).abs() < 1e-6);
        assert!((DragonPhase::Landing.turn_speed_for(9.0) - 1.0).abs() < 1e-6);
        assert!(
            (DragonPhase::Landing.turn_speed_for(100.0) - 40.0 / 101.0).abs() < 1e-6
        );

        // `isSitting` : 3 phases assises + Hovering ; Landing non assise.
        for phase in DragonPhase::ALL {
            assert_eq!(
                phase.is_sitting(),
                matches!(
                    phase,
                    DragonPhase::SittingFlaming
                        | DragonPhase::SittingScanning
                        | DragonPhase::SittingAttacking
                        | DragonPhase::Hovering
                ),
                "{phase:?}"
            );
            assert_eq!(phase.is_dying(), phase == DragonPhase::Dying);
        }
    }

    #[test]
    fn dragon_phase_sequence_sitting_cycles_tick_by_tick() {
        let mut dragon = dragon();
        dragon.set_portal(v(0.0, 100.0, 0.0));
        dragon.set_perch(v(0.0, 100.0, 0.0));
        dragon.set_phase(DragonPhase::Landing);
        // Isole les rugissements de `SittingAttacking` des collisions de vol.
        dragon.collision_cooldown = i32::MAX;
        // Cible proche (≤ 20 blocs, |dy| ≤ 10) : scanningTime > 25 → Attacking.
        let target = BossTarget::new(v(1.0, 100.0, 0.0));
        let ctx = BossContext::with_target(target);

        let mut phases = Vec::new();
        let mut breath_ticks = Vec::new();
        let mut last_phase = dragon.phase();
        let mut growls = 0usize;
        for tick in 1..=1100 {
            let events = dragon.tick(&ctx);
            for event in &events {
                match event {
                    BossEvent::BreathAttack { .. } => breath_ticks.push(tick),
                    BossEvent::Sound {
                        sound: BossSound::DragonGrowl,
                        ..
                    } => growls += 1,
                    _ => {}
                }
            }
            if dragon.phase() != last_phase {
                phases.push((tick, dragon.phase()));
                last_phase = dragon.phase();
            }
        }

        // Séquence exacte : Landing → Scanning (tick 1, re-dispatch) →
        // Attacking (tick 26) → Flaming (tick 66) → … 4 cycles → Takeoff
        // (tick 1057, `flameCount >= 4`).
        assert_eq!(
            phases,
            vec![
                (1, DragonPhase::SittingScanning),
                (26, DragonPhase::SittingAttacking),
                (66, DragonPhase::SittingFlaming),
                (265, DragonPhase::SittingScanning),
                (290, DragonPhase::SittingAttacking),
                (330, DragonPhase::SittingFlaming),
                (529, DragonPhase::SittingScanning),
                (554, DragonPhase::SittingAttacking),
                (594, DragonPhase::SittingFlaming),
                (793, DragonPhase::SittingScanning),
                (818, DragonPhase::SittingAttacking),
                (858, DragonPhase::SittingFlaming),
                (1057, DragonPhase::Takeoff),
                // Décollage (vitesse 0.6) : > 10 blocs du podium → holding.
                (1078, DragonPhase::HoldingPattern),
            ]
        );
        assert_eq!(breath_ticks, vec![75, 339, 603, 867]);
        assert_eq!(dragon.flame_count(), 4);
        assert_eq!(growls, 4 * 41, "41 ticks de rugissement par Attacking");
        assert_eq!(dragon.phase(), DragonPhase::HoldingPattern);
    }

    #[test]
    fn dragon_scanning_time_transitions() {
        // Sans cible : `scanningTime >= 100` → Takeoff.
        let mut a = dragon();
        a.set_phase(DragonPhase::SittingScanning);
        let ctx = BossContext::default();
        for tick in 1..=99 {
            a.tick(&ctx);
            assert_eq!(a.phase(), DragonPhase::SittingScanning);
            assert_eq!(a.scanning_time(), tick);
        }
        a.tick(&ctx);
        assert_eq!(a.scanning_time(), 100);
        assert_eq!(a.phase(), DragonPhase::Takeoff);

        // Cible à ≤ 20 blocs et |dy| ≤ 10 : `scanningTime > 25` → Attacking.
        let mut b = dragon();
        b.set_phase(DragonPhase::SittingScanning);
        let near = BossContext::with_target(BossTarget::new(v(1.0, 100.0, 0.0)));
        for tick in 1..=25 {
            b.tick(&near);
            assert_eq!(b.phase(), DragonPhase::SittingScanning);
            assert_eq!(b.scanning_time(), tick);
        }
        let events = b.tick(&near);
        assert_eq!(b.scanning_time(), 26);
        assert_eq!(b.phase(), DragonPhase::SittingAttacking);
        assert_eq!(b.attacking_ticks(), 1);
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::Sound {
                sound: BossSound::DragonGrowl,
                ..
            }
        )));

        // Cible à ≤ 150 blocs mais hors portée de scan (20) : au tick 100
        // `Takeoff` puis `ChargingPlayer` avec la cible.
        let mut c = dragon();
        c.set_phase(DragonPhase::SittingScanning);
        let mid_target = BossTarget::new(v(30.0, 100.0, 0.0));
        let mid = BossContext::with_target(mid_target);
        let mut events = Vec::new();
        for _ in 0..100 {
            events.extend(c.tick(&mid));
        }
        assert_eq!(c.phase(), DragonPhase::ChargingPlayer);
        assert_eq!(c.charge_time_since_charge(), 0);
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::PhaseChanged {
                phase: BossPhase::Dragon(DragonPhase::ChargingPlayer)
            }
        )));

        // |dy| > 10 : pas de scan (rotation) mais charge possible à 150.
        let mut d = dragon();
        d.set_phase(DragonPhase::SittingScanning);
        let high = BossContext::with_target(BossTarget::new(v(1.0, 115.0, 0.0)));
        for _ in 0..99 {
            d.tick(&high);
            assert_eq!(d.phase(), DragonPhase::SittingScanning);
        }
        d.tick(&high);
        assert_eq!(d.phase(), DragonPhase::ChargingPlayer);
    }

    #[test]
    fn dragon_charging_player_recovery_and_fly_speed() {
        let base = dragon();
        // Sans cible : abandon → HoldingPattern.
        let mut abort = base.clone();
        abort.set_phase(DragonPhase::ChargingPlayer);
        abort.tick(&BossContext::default());
        assert_eq!(abort.phase(), DragonPhase::HoldingPattern);

        // Cible lointaine (entre 10 et 150 blocs) : `timeSinceCharge` reste 0.
        let mut dragon = base.clone();
        dragon.set_phase(DragonPhase::ChargingPlayer);
        dragon.set_charge_target(v(50.0, 100.0, 0.0));
        for _ in 0..5 {
            dragon.tick(&BossContext::default());
            assert_eq!(dragon.phase(), DragonPhase::ChargingPlayer);
        }
        assert_eq!(dragon.charge_time_since_charge(), 0);

        // Cible à moins de 10 blocs : `timeSinceCharge` s'incrémente (deux
        // fois par tick tant que le compteur est > 0 et < 10, comme le
        // post-incrément Java), puis retour HoldingPattern.
        let mut close = base.clone();
        close.set_phase(DragonPhase::ChargingPlayer);
        close.set_charge_target(v(5.0, 100.0, 0.0));
        let mut ticks = 0;
        while close.phase() == DragonPhase::ChargingPlayer && ticks < 30 {
            close.tick(&BossContext::default());
            ticks += 1;
        }
        assert_eq!(close.phase(), DragonPhase::HoldingPattern);
        assert!(ticks <= 11, "récupération en ≤ 11 ticks (obtenu {ticks})");
    }

    #[test]
    fn dragon_on_hurt_per_phase() {
        for phase in DragonPhase::ALL {
            let cancels = matches!(
                phase,
                DragonPhase::SittingFlaming
                    | DragonPhase::SittingScanning
                    | DragonPhase::SittingAttacking
            );
            assert_eq!(
                phase.on_hurt(DragonHurtSource::Arrow, 12.0),
                if cancels { 0.0 } else { 12.0 },
                "{phase:?} Arrow"
            );
            assert_eq!(
                phase.on_hurt(DragonHurtSource::PlayerArrow, 12.0),
                if cancels { 0.0 } else { 12.0 },
                "{phase:?} PlayerArrow"
            );
            assert_eq!(phase.on_hurt(DragonHurtSource::Player, 12.0), 12.0);
            assert_eq!(phase.on_hurt(DragonHurtSource::Explosion, 12.0), 12.0);
        }

        // `Hovering` est assise (accumulation dégâts assis) mais n'annule pas
        // les flèches : `hurt_part_with_source(Arrow)` laisse les PV intacts
        // (source non retenue) et retourne vrai.
        let mut hover = dragon();
        hover.set_phase(DragonPhase::Hovering);
        assert!(hover.hurt_part_with_source(DragonPart::Head, 20.0, DragonHurtSource::Arrow));
        assert_eq!(hover.health(), DRAGON_MAX_HEALTH);
        // Seuil strictement > 50 : 50 PV ne déclenchent pas Takeoff.
        assert!(hover.hurt_part_with_source(DragonPart::Head, 50.0, DragonHurtSource::Player));
        assert_eq!(hover.sitting_damage(), 50.0);
        assert_eq!(hover.phase(), DragonPhase::Hovering);
        assert!(hover.hurt_part_with_source(DragonPart::Head, 1.0, DragonHurtSource::Player));
        assert_eq!(hover.sitting_damage(), 0.0);
        assert_eq!(hover.phase(), DragonPhase::Takeoff);
        assert_eq!(hover.health(), DRAGON_MAX_HEALTH - 51.0);

        // `Dying` : dégâts ignorés.
        let mut dying = dragon();
        assert!(dying.hurt_part_with_source(
            DragonPart::Head,
            10_000.0,
            DragonHurtSource::Player
        ));
        assert_eq!(dying.phase(), DragonPhase::Dying);
        assert_eq!(dying.health(), 1.0);
        assert!(!dying.hurt_part_with_source(DragonPart::Head, 10.0, DragonHurtSource::Player));
        assert_eq!(dying.health(), 1.0);
    }

    #[test]
    fn dragon_node_graph_and_pathfinding() {
        let mut dragon = dragon();
        dragon.set_perch(v(0.0, 64.0, 0.0));
        let nodes = dragon.dragon_nodes();
        assert_eq!(nodes.len(), DRAGON_NODE_COUNT);
        // Anneaux : rayon 60 (0..12, y+5), 40 (12..20, y+15), 20 (20..24, y+5).
        for (i, node) in nodes.iter().enumerate() {
            let r = if i < 12 {
                60.0
            } else if i < 20 {
                40.0
            } else {
                20.0
            };
            let radius = ((node.x * node.x + node.z * node.z) as f32).sqrt();
            assert!((radius - r).abs() < 2.0, "nœud {i} : rayon {radius} != {r}");
            let expected_y = if (12..20).contains(&i) { 79 } else { 69 };
            assert_eq!(node.y, expected_y, "nœud {i}");
        }

        // `findClosestNode` : avec combat/cristaux > 0, anneau externe inclus ;
        // sans combat (ou 0 cristal), seuls les nœuds 12..23 sont candidats.
        let mut with_fight = dragon.clone();
        with_fight.set_arena_crystals(Some(1));
        with_fight.position = v(60.0, 70.0, 0.0);
        assert_eq!(with_fight.find_closest_node(), 0);
        let mut no_fight = dragon.clone();
        no_fight.set_arena_crystals(None);
        no_fight.position = v(60.0, 70.0, 0.0);
        assert_ne!(no_fight.find_closest_node(), 0);
        assert!(no_fight.find_closest_node() >= DRAGON_NODE_INNER_START);
        let mut zero_crystals = dragon.clone();
        zero_crystals.set_arena_crystals(Some(0));
        zero_crystals.position = v(60.0, 70.0, 0.0);
        assert!(zero_crystals.find_closest_node() >= DRAGON_NODE_INNER_START);

        // A* : chemin 0 → 12, avec nœud cible supplémentaire.
        let mut fight = dragon.clone();
        fight.set_arena_crystals(Some(10));
        let path = fight.find_path(0, 12, None).expect("chemin 0 → 12");
        assert_eq!(path.nodes().first().copied(), Some(nodes[0]));
        assert_eq!(path.nodes().last().copied(), Some(nodes[12]));
        assert!(!path.is_done());
        assert_eq!(path.next_node_pos(), path.nodes().get(0).copied());
        let mut advanced = path.clone();
        for _ in 0..path.node_count() {
            assert!(!advanced.is_done());
            advanced.advance();
        }
        assert!(advanced.is_done());
        assert_eq!(advanced.next_node_pos(), None);

        let extra = [5, 80, -7];
        let path = fight
            .find_path(0, 12, Some(extra))
            .expect("chemin avec cible");
        let last = path.nodes().last().copied().unwrap();
        assert_eq!((last.x, last.y, last.z), (extra[0], extra[1], extra[2]));

        // Sans combat/cristaux (None), les voisins < 12 sont interdits : le
        // chemin 0 → 1 s'arrête au meilleur nœud atteignable (pas de nœud 1).
        let partial = dragon.find_path(0, 1, None).expect("chemin partiel");
        assert_eq!(partial.nodes().first().copied(), Some(nodes[0]));
        assert!(partial.nodes().iter().all(|n| *n != nodes[1]));
        let direct = fight.find_path(0, 1, None).expect("chemin direct 0 → 1");
        assert_eq!(direct.nodes().last().copied(), Some(nodes[1]));
    }

    #[test]
    fn dragon_boss_bar_state_matches_server_boss_event() {
        let mut dragon = dragon();
        assert!(dragon.damage_part(DragonPart::Head, 50.0));
        let bar = dragon.boss_bar_state(true);
        assert_eq!(bar.name, "entity.minecraft.ender_dragon");
        assert_eq!(bar.color, BossBarColor::Pink);
        assert_eq!(bar.overlay, BossBarOverlay::Progress);
        assert!(!bar.darken_screen);
        assert!(bar.play_boss_music);
        assert!(bar.create_world_fog);
        assert!(bar.visible);
        assert!((bar.progress - 0.75).abs() < 1e-5);
        assert_eq!(BossBarColor::by_name("pink"), BossBarColor::Pink);
        assert_eq!(BossBarColor::by_name("inconnu"), BossBarColor::White);
        assert_eq!(BossBarOverlay::by_name("progress"), BossBarOverlay::Progress);
        assert_eq!(BossBarOverlay::by_name("x"), BossBarOverlay::Progress);

        let mut fight = fight();
        let live = fight.dragon_boss_bar(100.0);
        assert!(live.visible);
        assert!((live.progress - 0.5).abs() < 1e-5);
        assert_eq!(live.color, BossBarColor::Pink);
        let _ = fight.set_dragon_killed();
        let dead = fight.dragon_boss_bar(100.0);
        assert!(!dead.visible);
        assert_eq!(dead.progress, 0.0);
        assert!(!BossBarState::player_in_range([0, 0, 0], v(0.0, 328.0, 0.0)));
        assert!(BossBarState::player_in_range([0, 0, 0], v(190.0, 128.0, 0.0)));
    }

    // ── Wither ─────────────────────────────────────────────────────────────

    fn wither() -> Wither {
        Wither::new(v(0.0, 100.0, 0.0), 0x0BAD_F00D)
    }

    fn wither_ready() -> Wither {
        let mut wither = wither();
        wither.set_invulnerable_ticks(0);
        wither
    }

    fn step_wither(wither: &mut Wither, ctx: &BossContext, ticks: usize) -> Vec<BossEvent> {
        let mut events = Vec::new();
        for _ in 0..ticks {
            events.extend(wither.tick(ctx));
        }
        events
    }

    #[test]
    fn wither_spawn_is_invulnerable_and_explodes() {
        let mut wither = wither();
        assert_eq!(wither.health(), 300.0);
        assert_eq!(wither.max_health(), 300.0);
        assert!(wither.is_invulnerable());
        assert_eq!(wither.invulnerable_ticks(), WITHER_INVULNERABLE_TICKS);
        assert!(!wither.damage(50.0));
        assert_eq!(wither.health(), 300.0);

        let ctx = BossContext::default();
        let events = step_wither(&mut wither, &ctx, WITHER_INVULNERABLE_TICKS as usize);
        assert_eq!(wither.invulnerable_ticks(), 0);
        assert!(!wither.is_invulnerable());
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::Explosion { power, .. } if (*power - WITHER_SPAWN_EXPLOSION_POWER).abs() < 1e-4
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::Sound {
                sound: BossSound::WitherSpawn,
                ..
            }
        )));
    }

    #[test]
    fn wither_phase_transitions_and_normal_skull() {
        let mut wither = wither_ready();
        let target = BossTarget::new(v(10.0, 100.0, 0.0));
        let ctx = BossContext::with_target(target);

        let events = wither.tick(&ctx);
        assert_eq!(wither.phase(), WitherPhase::Chase);
        let skull = events.iter().find_map(|e| match e {
            BossEvent::SpawnProjectile {
                projectile,
                origin,
                direction,
            } => Some((*projectile, *origin, *direction)),
            _ => None,
        });
        let (projectile, origin, direction) = skull.expect("crâne attendu");
        assert_eq!(projectile, BossProjectile::WitherSkull);
        assert_eq!(projectile.damage(), WITHER_SKULL_DAMAGE);
        assert_eq!(projectile.wither_ticks(), WITHER_DECAY_TICKS);
        assert!((direction.magnitude() - 1.0).abs() < 1e-3);
        assert!(origin.y > wither.position().y);

        // Sans cible : retour en Hover.
        let far = BossContext::default();
        wither.tick(&far);
        assert_eq!(wither.phase(), WitherPhase::Hover);
    }

    #[test]
    fn wither_damage_arms_and_emits_destroy_blocks_after_20_ticks() {
        let mut wither = wither_ready();
        let ctx = BossContext::default();
        assert!(wither.damage(10.0));
        assert_eq!(wither.destroy_blocks_ticks, WITHER_DESTROY_BLOCKS_TICKS);
        let events = step_wither(&mut wither, &ctx, 19);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, BossEvent::DestroyBlocks { .. })),
            "pas de destruction avant 20 ticks"
        );
        let before = wither.position();
        let events = wither.tick(&ctx);
        assert!(
            events.iter().any(|e| matches!(
                e,
                BossEvent::DestroyBlocks { center } if (*center - before).magnitude() < 1e-4
            )),
            "destruction émise à destroyBlocksTick == 0"
        );
        // Un nouveau coup réarme le compteur.
        assert!(wither.damage(10.0));
        assert_eq!(wither.destroy_blocks_ticks, WITHER_DESTROY_BLOCKS_TICKS);
    }

    #[test]
    fn wither_half_health_enters_armor_phase_and_fires_blue_skulls() {
        let mut wither = wither_ready();
        wither.set_health(WITHER_ARMOR_HEALTH - 1.0);
        assert!(wither.is_armored());
        assert!(wither.is_powered());

        let target = BossTarget::new(v(10.0, 100.0, 0.0));
        let ctx = BossContext::with_target(target);
        let mut events = Vec::new();
        for _ in 0..90 {
            events.extend(wither.tick(&ctx));
            if wither.phase() == WitherPhase::Flee {
                if events.iter().any(|e| {
                    matches!(
                        e,
                        BossEvent::SpawnProjectile {
                            projectile: BossProjectile::BlueWitherSkull,
                            ..
                        }
                    )
                }) {
                    break;
                }
            }
        }
        assert_eq!(wither.phase(), WitherPhase::Flee);
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::SpawnProjectile {
                projectile: BossProjectile::BlueWitherSkull,
                ..
            }
        )));
    }

    #[test]
    fn wither_armor_reduces_damage_and_blocks_arrows_when_powered() {
        let mut wither = wither_ready();
        assert_eq!(wither.armor(), WITHER_ARMOR);
        assert!(wither.damage_with(20.0, DamageKind::Melee));
        let dealt = 300.0 - wither.health();
        assert!(dealt > 0.0 && dealt < 20.0, "dégâts après armure = {dealt}");

        let mut powered = wither_ready();
        powered.set_health(WITHER_ARMOR_HEALTH - 1.0);
        assert!(!powered.damage_with(20.0, DamageKind::Projectile));
        assert_eq!(powered.health(), WITHER_ARMOR_HEALTH - 1.0);
        assert!(powered.damage_with(20.0, DamageKind::Melee));
    }

    #[test]
    fn wither_death_drops_nether_star_and_50_xp_once() {
        let mut wither = wither_ready();
        wither.set_health(10.0);
        assert!(wither.damage(10_000.0));
        assert!(wither.is_dead());
        assert_eq!(wither.health(), 0.0);

        let ctx = BossContext::default();
        let events = wither.tick(&ctx);
        assert!(events.iter().any(|e| matches!(
            e,
            BossEvent::DropItem {
                item: BossItem::NetherStar,
                ..
            }
        )));
        assert!(events
            .iter()
            .any(|e| matches!(e, BossEvent::Die { xp } if *xp == WITHER_XP)));

        // Les événements de mort ne sont émis qu'une fois.
        let again = wither.tick(&ctx);
        assert!(again.is_empty());
    }

    #[test]
    fn wither_invulnerable_heals_ten_per_ten_ticks() {
        let mut wither = wither();
        wither.set_health(200.0);
        let ctx = BossContext::default();
        let events = step_wither(&mut wither, &ctx, 50);
        let healed: f32 = events
            .iter()
            .filter_map(|e| match e {
                BossEvent::Heal { amount } => Some(*amount),
                _ => None,
            })
            .sum();
        assert!(healed >= 40.0, "soins = {healed}");
        assert!(wither.health() > 200.0);
    }

    #[test]
    fn wither_destroy_blocks_tick_decrements_vers_zero() {
        let mut wither = wither_ready();
        assert_eq!(wither.destroy_blocks_ticks(), 0);
        assert!(wither.damage_with(10.0, DamageKind::Melee));
        assert_eq!(wither.destroy_blocks_ticks(), WITHER_DESTROY_BLOCKS_TICKS);
        // Le compteur décroît et émet `DestroyBlocks` en atteignant zéro
        // (`WitherBoss.customServerAiStep`).
        let ctx = BossContext::default();
        wither.tick(&ctx);
        assert_eq!(
            wither.destroy_blocks_ticks(),
            WITHER_DESTROY_BLOCKS_TICKS - 1
        );
        let events = step_wither(&mut wither, &ctx, WITHER_DESTROY_BLOCKS_TICKS as usize - 1);
        assert!(events
            .iter()
            .any(|e| matches!(e, BossEvent::DestroyBlocks { .. })));
        assert_eq!(wither.destroy_blocks_ticks(), 0);
    }

    #[test]
    fn wither_is_deterministic() {
        let mut a = wither_ready();
        let mut b = wither_ready();
        a.set_health(120.0);
        b.set_health(120.0);
        let target = BossTarget::new(v(8.0, 102.0, 3.0));
        let ctx = BossContext::with_target(target);

        let events_a = step_wither(&mut a, &ctx, 200);
        let events_b = step_wither(&mut b, &ctx, 200);

        assert_eq!(events_a, events_b);
        assert_eq!(a.position(), b.position());
        assert_eq!(a.velocity(), b.velocity());
        assert_eq!(a.phase(), b.phase());
        assert_eq!(a.health(), b.health());
    }

    #[test]
    fn boss_wrapper_delegates_pure_api() {
        let mut boss = Boss::Dragon(dragon());
        assert_eq!(boss.phase(), BossPhase::Dragon(DragonPhase::Hover));
        assert_eq!(boss.max_health(), 200.0);
        assert!(boss.damage(10.0));
        let _ = boss.tick(&BossContext::default());
        assert_eq!(boss.aabb().max.x - boss.aabb().min.x, 16.0);

        let mut boss = Boss::Wither(wither());
        assert_eq!(boss.phase(), BossPhase::Wither(WitherPhase::Hover));
        assert_eq!(boss.max_health(), 300.0);
        assert!(!boss.damage(10.0)); // invulnérable
        assert!(!boss.is_dead());
    }

    // ── Combat du dragon (cristaux, portail, œuf, respawn) ────────────────

    fn fight_spikes() -> Vec<FightSpike> {
        // Rayons réalistes (≤ 4, comme `2 + rand(10) / 3` Vanilla) : les
        // boîtes supérieures des piliers sont disjointes.
        (0..10)
            .map(|i| FightSpike::new(42 - i * 8, i * 7 - 30, 79 + i * 3, 2 + (i % 3), i == 1))
            .collect()
    }

    fn fight() -> DragonFight {
        DragonFight::new(0x1234_5678, [0, 0, 0], [0, 61, 0], fight_spikes())
    }

    #[test]
    fn end_crystal_hurt_explosion_and_invulnerability() {
        let mut crystal = EndCrystal::new(v(0.0, 80.0, 0.0));
        assert_eq!(crystal.aabb().max.x - crystal.aabb().min.x, 2.0);
        assert_eq!(crystal.beam_target, None, "pas de faisceau initial");
        assert_eq!(crystal.hurt(false, true), None, "le dragon ne casse pas");
        assert!(crystal.alive);
        crystal.invulnerable = true;
        assert_eq!(crystal.hurt(false, false), None, "pilier invulnérable");
        crystal.invulnerable = false;
        assert_eq!(crystal.hurt(false, false), Some(6.0), "explosion 6");
        assert!(!crystal.alive && crystal.removed);
        assert_eq!(crystal.hurt(false, false), None, "déjà détruit");

        let mut placed = EndCrystal::placed(v(0.0, 80.0, 0.0));
        assert!(!placed.show_bottom);
        assert_eq!(placed.beam_target, None);
        assert_eq!(placed.hurt(true, false), Some(0.0), "explosion externe");
    }

    #[test]
    fn fight_crystal_destruction_heals_damage_and_nearest() {
        let mut fight = fight();
        assert_eq!(fight.crystals.len(), 10);
        assert_eq!(fight.crystals_alive, 10);
        let nearest = fight.nearest_crystal(v(42.5, 80.5, -30.0)).unwrap();
        assert_eq!(nearest, 0);

        let events = fight.on_crystal_destroyed(0, false, false, Some(v(40.0, 82.0, -30.0)));
        assert_eq!(fight.crystals_alive, 9);
        assert!(events.iter().any(|event| matches!(
            event,
            FightEvent::ExplodeCrystal { power, .. } if (*power - 6.0).abs() < 1e-6
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            FightEvent::DragonHurt { amount } if (*amount - 10.0).abs() < 1e-6
        )));

        let events = fight.on_crystal_destroyed(9, false, false, Some(v(40.0, 82.0, -30.0)));
        assert!(!events
            .iter()
            .any(|event| matches!(event, FightEvent::DragonHurt { .. })));
    }

    #[test]
    fn fight_death_spawns_exit_portal_gateway_and_egg_once() {
        let mut fight = fight();
        let events = fight.set_dragon_killed();
        assert!(fight.dragon_killed && fight.previously_killed);
        assert!(events
            .iter()
            .any(|event| matches!(event, FightEvent::SpawnExitPortal { active: true })));
        let gateway = events
            .iter()
            .find_map(|event| match event {
                FightEvent::SpawnGateway { position } => Some(*position),
                _ => None,
            })
            .expect("passerelle à la première mort");
        assert!(
            events
                .iter()
                .any(|event| matches!(event, FightEvent::LevelEvent { id: 3000, position } if *position == gateway)),
            "`EndDragonFight.spawnNewGateway` émet levelEvent(3000) avant la pose"
        );
        let egg = events
            .iter()
            .find_map(|event| match event {
                FightEvent::PlaceDragonEgg { position } => Some(*position),
                _ => None,
            })
            .expect("œuf à la première mort");
        assert_eq!(egg, [0, 61 + DRAGON_EGG_HEIGHT, 0]);

        fight.dragon_killed = false;
        let events = fight.set_dragon_killed();
        assert!(!events
            .iter()
            .any(|event| matches!(event, FightEvent::PlaceDragonEgg { .. })));
        assert_eq!(fight.gateways.len(), GATEWAY_COUNT - 2);
    }

    #[test]
    fn fight_respawn_sequence_tick_by_tick() {
        let mut fight = fight();
        fight.set_dragon_killed();
        let portal = fight.portal_location.unwrap();
        for (dx, dz) in [(0, -2), (2, 0), (0, 2), (-2, 0)] {
            fight.add_placed_crystal(v(
                (portal[0] + dx) as f32 + 0.5,
                (portal[1] + 1) as f32,
                (portal[2] + dz) as f32 + 0.5,
            ));
        }
        let events = fight.try_respawn();
        assert_eq!(fight.respawn_stage, Some(DragonRespawnAnimation::Start));
        assert!(events
            .iter()
            .any(|event| matches!(event, FightEvent::SpawnExitPortal { active: false })));

        // START (1 tick) → PREPARING (respawnTime remis à 0).
        fight.tick();
        assert_eq!(
            fight.respawn_stage,
            Some(DragonRespawnAnimation::PreparingToSummonPillars)
        );
        assert_eq!(fight.respawn_time, 0);

        // PREPARING : time 0..99, la transition se fait au tick 100 (101 ticks).
        for _ in 0..=RESPAWN_PREPARING_TICKS {
            fight.tick();
        }
        assert_eq!(
            fight.respawn_stage,
            Some(DragonRespawnAnimation::SummoningPillars)
        );

        // SUMMONING_PILLARS : un pilier tous les 40 ticks, puis transition.
        let mut rebuilt = 0;
        for _ in 0..=(RESPAWN_PILLAR_INTERVAL as usize * fight.spikes.len()) {
            for event in fight.tick() {
                if matches!(event, FightEvent::RebuildSpike { .. }) {
                    rebuilt += 1;
                }
            }
            if fight.respawn_stage == Some(DragonRespawnAnimation::SummoningDragon) {
                break;
            }
        }
        assert_eq!(
            fight.respawn_stage,
            Some(DragonRespawnAnimation::SummoningDragon)
        );
        assert_eq!(rebuilt, 10);

        // SUMMONING_DRAGON : 100 ticks → END, dragon recréé, 4 cristaux consumés.
        let mut spawned = false;
        let mut exploded = 0;
        for _ in 0..(RESPAWN_SUMMON_TICKS + 2) {
            for event in fight.tick() {
                match event {
                    FightEvent::SpawnDragon { position } => {
                        assert_eq!(position, [0.0, 128.0, 0.0]);
                        spawned = true;
                    }
                    FightEvent::ExplodeCrystal { .. } => exploded += 1,
                    _ => {}
                }
            }
        }
        assert!(spawned, "dragon recréé à la fin");
        assert_eq!(exploded, 4, "les 4 cristaux de respawn explosent");
        assert_eq!(fight.respawn_stage, None);
        assert!(!fight.dragon_killed);
    }

    #[test]
    fn fight_try_respawn_uses_crystal_aabb_and_collects_all_per_side() {
        let mut f = fight();
        f.set_dragon_killed();
        let portal = f.portal_location.unwrap();
        assert_eq!(portal, [0, 61, 0]);
        // Cristaux hors grille `floor() == bloc cible`, mais dont l'AABB 2×2×2
        // intersecte la boîte 1×1×1 de chaque côté (`portal.above(1).relative(dir, 2)`).
        let north_a = f.add_placed_crystal(v(0.8, 61.5, -1.7));
        let north_b = f.add_placed_crystal(v(0.2, 61.2, -1.2));
        let east = f.add_placed_crystal(v(2.7, 61.3, 0.5));
        let south = f.add_placed_crystal(v(0.5, 61.4, 2.4));
        let west = f.add_placed_crystal(v(-1.6, 61.5, 0.5));
        let events = f.try_respawn();
        assert!(f.is_respawning(), "4 côtés couverts par AABB");
        assert!(matches!(
            events.first(),
            Some(FightEvent::ClearExitPortal { position }) if *position == portal
        ));
        assert!(matches!(
            events.get(1),
            Some(FightEvent::SpawnExitPortal { active: false })
        ));
        for index in [north_a, north_b, east, south, west] {
            assert!(
                f.respawn_crystals.contains(&index),
                "cristal {index} attendu dans la liste de respawn"
            );
        }
        assert_eq!(f.respawn_crystals.len(), 5);

        // Un seul côté manquant : aucun démarrage, aucun événement.
        let mut missing = fight();
        missing.set_dragon_killed();
        missing.add_placed_crystal(v(0.5, 61.5, -1.5));
        missing.add_placed_crystal(v(2.5, 61.5, 0.5));
        missing.add_placed_crystal(v(0.5, 61.5, 2.5));
        assert!(missing.try_respawn().is_empty());
        assert!(!missing.is_respawning());
    }

    #[test]
    fn fight_update_crystal_count_uses_spike_boxes() {
        let mut fight = fight();
        assert_eq!(fight.crystals_alive, 10);
        // Cristal posé par le joueur loin des piliers : non compté.
        fight.add_placed_crystal(v(100.0, 100.0, 100.0));
        assert_eq!(fight.crystals_alive, 10);
        fight.update_crystal_count();
        assert_eq!(fight.crystals_alive, 10);
        // Cristal posé dans la boîte supérieure d'un pilier (spike 0 : centre
        // (42, -30), rayon 2, hauteur 79) : compté par `getEntitiesOfClass`.
        fight.add_placed_crystal(v(42.5, 80.5, -30.0));
        assert_eq!(fight.crystals_alive, 11);
        // Destruction d'un cristal de pilier : 10 restants.
        fight.on_crystal_destroyed(0, false, false, None);
        assert_eq!(fight.crystals_alive, 10);
    }

    #[test]
    fn fight_dragon_recreated_after_timeout_when_missing() {
        let mut f = fight();
        f.dragon_killed = false;
        f.set_dragon_uuid(Some([1, 2, 3, 4]));
        // `findOrCreateDragon` : `dragonUUID != null` → `++ticksSinceDragonSeen`,
        // déclenchement à 1200.
        for _ in 0..(DRAGON_RESPAWN_TIMEOUT - 1) {
            let events = f.tick();
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, FightEvent::SpawnDragon { .. })),
                "aucun dragon avant 1200 ticks"
            );
        }
        assert_eq!(f.ticks_since_dragon_seen, DRAGON_RESPAWN_TIMEOUT - 1);
        let events = f.tick();
        let spawned = events.iter().any(|e| {
            matches!(e, FightEvent::SpawnDragon { position }
                if *position == [0.0, DRAGON_SPAWN_Y as f32, 0.0])
        });
        assert!(spawned, "dragon recréé au 1200e tick: {events:?}");
        assert_eq!(f.ticks_since_dragon_seen, 0);

        // `dragonUUID == null` : création immédiate (sans attendre 1200).
        let mut fresh = fight();
        fresh.dragon_killed = false;
        fresh.set_dragon_uuid(None);
        let events = fresh.tick();
        assert!(events
            .iter()
            .any(|e| matches!(e, FightEvent::SpawnDragon { .. })));

        // Dragon tué (`dragonKilled`) : jamais recréé par le timeout.
        let mut killed = fight();
        killed.set_dragon_killed();
        killed.set_dragon_uuid(Some([1, 2, 3, 4]));
        for _ in 0..(DRAGON_RESPAWN_TIMEOUT + 5) {
            let events = killed.tick();
            assert!(!events
                .iter()
                .any(|e| matches!(e, FightEvent::SpawnDragon { .. })));
        }
    }

    #[test]
    fn fight_scan_state_flags_and_orphan_discard() {
        // Monde neuf : pas de portail actif, pas de dragon → non tué.
        let mut f1 = fight();
        let events = f1.scan_state(false, false);
        assert!(!f1.previously_killed);
        assert!(!f1.dragon_killed);
        assert!(!f1.needs_state_scanning);
        assert!(!events
            .iter()
            .any(|e| matches!(e, FightEvent::DiscardDragon)));

        // Dragon orphelin sans portail actif : discard + dragonUUID = null.
        let mut f2 = fight();
        f2.set_dragon_uuid(Some([1, 2, 3, 4]));
        let events = f2.scan_state(false, true);
        assert!(!f2.previously_killed);
        assert!(!f2.dragon_killed);
        assert_eq!(f2.dragon_uuid, None);
        assert!(events
            .iter()
            .any(|e| matches!(e, FightEvent::DiscardDragon)));

        // Portail actif : mise à mort antérieure ; sans dragon → dragonKilled.
        let mut f3 = fight();
        let events = f3.scan_state(true, false);
        assert!(f3.previously_killed);
        assert!(f3.dragon_killed);
        assert!(events.is_empty());

        // Portail actif + dragon vivant : combat en cours.
        let mut f4 = fight();
        let events = f4.scan_state(true, true);
        assert!(f4.previously_killed);
        assert!(!f4.dragon_killed);
        assert!(!events
            .iter()
            .any(|e| matches!(e, FightEvent::DiscardDragon)));

        // Aucun portail localisé et rien d'actif → podium inactif à créer.
        let mut f5 = fight();
        f5.portal_location = None;
        let events = f5.scan_state(false, false);
        assert!(events
            .iter()
            .any(|e| matches!(e, FightEvent::SpawnExitPortal { active: false })));
        assert_eq!(f5.portal_location, None);
    }

    #[test]
    fn fight_crystal_time_is_seeded_and_ticks() {
        let mut f = fight();
        assert!(f.crystals.iter().all(|c| (0..100_000).contains(&c.time)));
        assert!(
            f.crystals.iter().any(|c| c.time != 0),
            "time initialisé dans [0, 100000)"
        );
        let same = fight();
        assert_eq!(
            f.crystals.iter().map(|c| c.time).collect::<Vec<_>>(),
            same.crystals.iter().map(|c| c.time).collect::<Vec<_>>(),
            "initialisation déterministe"
        );
        let before = f.crystals[0].time;
        let _ = f.tick();
        assert_eq!(f.crystals[0].time, before.wrapping_add(1));
        let placed = f.add_placed_crystal(v(1.5, 64.0, 1.5));
        assert!((0..100_000).contains(&f.crystals[placed].time));
    }

    #[test]
    fn fight_respawn_requires_four_crystals_and_aborts() {
        let mut fight = fight();
        fight.set_dragon_killed();
        let portal = fight.portal_location.unwrap();
        for (dx, dz) in [(0, -2), (2, 0), (0, 2)] {
            fight.add_placed_crystal(v(
                (portal[0] + dx) as f32 + 0.5,
                (portal[1] + 1) as f32,
                (portal[2] + dz) as f32 + 0.5,
            ));
        }
        assert!(fight.try_respawn().is_empty(), "3 cristaux : rien");
        assert_eq!(fight.respawn_stage, None);

        let index = fight.add_placed_crystal(v(
            (portal[0] - 2) as f32 + 0.5,
            (portal[1] + 1) as f32,
            portal[2] as f32 + 0.5,
        ));
        assert!(!fight.try_respawn().is_empty());
        assert!(fight.is_respawning());

        let events = fight.on_crystal_destroyed(index, false, false, None);
        assert_eq!(fight.respawn_stage, None);
        assert!(events
            .iter()
            .any(|event| matches!(event, FightEvent::SpawnExitPortal { active: true })));
    }

    #[test]
    fn fight_is_deterministic() {
        let mut a = fight();
        let mut b = fight();
        a.set_dragon_killed();
        b.set_dragon_killed();
        let start = a.portal_location.unwrap();
        for (dx, dz) in [(0, -2), (2, 0), (0, 2), (-2, 0)] {
            let pos = v(
                (start[0] + dx) as f32 + 0.5,
                (start[1] + 1) as f32,
                (start[2] + dz) as f32 + 0.5,
            );
            a.add_placed_crystal(pos);
            b.add_placed_crystal(pos);
        }
        a.try_respawn();
        b.try_respawn();
        for _ in 0..(1 + RESPAWN_PREPARING_TICKS + 402 + RESPAWN_SUMMON_TICKS) {
            assert_eq!(a.tick(), b.tick());
        }
        assert_eq!(a.crystals, b.crystals);
        assert_eq!(a.gateways, b.gateways);
    }

    // ── AreaEffectCloud ───────────────────────────────────────────────────

    fn cloud_target(id: u64, x: f32, z: f32) -> CloudTarget {
        CloudTarget {
            id,
            position: v(x, 64.0, z),
            affected_by_potions: true,
        }
    }

    #[test]
    fn cloud_radius_is_clamped_and_dimensions_follow_it() {
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 1);
        assert_eq!(cloud.radius(), CLOUD_DEFAULT_RADIUS);
        assert_eq!(cloud.duration(), CLOUD_DEFAULT_DURATION);
        assert_eq!(cloud.wait_time(), CLOUD_DEFAULT_WAIT_TIME);
        assert_eq!(cloud.particle(), CloudParticle::EntityEffect);
        assert_eq!(cloud.color(), 0);
        assert!(!cloud.is_waiting());

        cloud.set_radius(-3.0);
        assert_eq!(cloud.radius(), 0.0);
        cloud.set_radius(100.0);
        assert_eq!(cloud.radius(), CLOUD_MAX_RADIUS);
        assert!((cloud.width() - 64.0).abs() < 1e-4, "2 × rayon");
        assert!((cloud.aabb().max.x - cloud.aabb().min.x - 64.0).abs() < 1e-4);

        let aabb = cloud.aabb();
        assert!((aabb.max.y - aabb.min.y - CLOUD_HEIGHT).abs() < 1e-4);
    }

    #[test]
    fn cloud_waits_then_hits_every_twenty_ticks_with_harm_damage() {
        clear_area_effect_clouds();
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 7);
        cloud.set_wait_time(20);
        cloud.set_duration(100);
        cloud.add_effect(CloudEffect::harm(0));
        let targets = [cloud_target(0, 0.0, 0.0)];

        let mut hit_ticks = Vec::new();
        for tick in 1..=100 {
            let hits = cloud.tick(&targets).expect("nuage encore vivant");
            if !hits.is_empty() {
                hit_ticks.push(tick);
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].target_id, 0);
                assert_eq!(hits[0].instant_damage, 3.0, "HARM I avec d=0.5");
                assert!(hits[0].is_instant());
            }
        }
        // `waitTime` = 20 puis `tickCount % 5 == 0`, réapplication 20 ticks.
        assert_eq!(hit_ticks, vec![20, 40, 60, 80, 100]);
        for _ in 0..19 {
            let _ = cloud.tick(&targets);
        }
        assert!(cloud.tick(&targets).is_none(), "waitTime + duration écoulés");
    }

    #[test]
    fn cloud_ignores_targets_outside_radius_and_immunes() {
        clear_area_effect_clouds();
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 3);
        cloud.set_radius(3.0);
        cloud.set_wait_time(0);
        cloud.add_effect(CloudEffect::harm(0));

        let outside = [cloud_target(0, 3.01, 0.0)];
        for _ in 0..5 {
            assert!(cloud.tick(&outside).unwrap().is_empty(), "hors rayon");
        }

        let immune = [CloudTarget {
            affected_by_potions: false,
            ..cloud_target(0, 0.0, 0.0)
        }];
        for _ in 0..5 {
            assert!(cloud.tick(&immune).unwrap().is_empty(), "non affectable");
        }

        let inside = [cloud_target(1, 2.99, 0.0)];
        let mut hits = Vec::new();
        for _ in 0..5 {
            hits.extend(cloud.tick(&inside).unwrap());
        }
        assert_eq!(hits.len(), 1, "une application à 5 ticks");
        assert_eq!(hits[0].target_id, 1);
    }

    #[test]
    fn cloud_radius_per_tick_and_radius_on_use() {
        clear_area_effect_clouds();
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 9);
        cloud.set_wait_time(0);
        cloud.set_radius(1.0);
        cloud.set_radius_per_tick(0.1);
        cloud.set_duration(1000);
        let targets: [CloudTarget; 0] = [];
        for _ in 0..10 {
            cloud.tick(&targets).unwrap();
        }
        assert!((cloud.radius() - 2.0).abs() < 1e-5, "1 + 10 × 0,1");

        // `radiusOnUse` s'applique à chaque cible touchée.
        let mut shrinks = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 10);
        shrinks.set_wait_time(0);
        shrinks.set_radius(3.0);
        shrinks.set_radius_on_use(-0.1);
        shrinks.add_effect(CloudEffect::harm(0));
        for _ in 0..5 {
            shrinks.tick(&[cloud_target(0, 0.0, 0.0)]).unwrap();
        }
        assert!((shrinks.radius() - 2.9).abs() < 1e-5);

        // Rayon < 0,5 : `discard()`.
        let mut dying = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 11);
        dying.set_wait_time(0);
        dying.set_radius(0.6);
        dying.set_radius_per_tick(-0.2);
        let mut alive = true;
        for _ in 0..10 {
            if dying.tick(&targets).is_none() {
                alive = false;
                break;
            }
        }
        assert!(!alive, "rayon sous 0,5 → dissolution");
    }

    #[test]
    fn cloud_duration_on_use_can_dissolve_it() {
        clear_area_effect_clouds();
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 12);
        cloud.set_wait_time(0);
        cloud.set_duration(5);
        cloud.set_duration_on_use(-5);
        cloud.add_effect(CloudEffect::harm(0));
        let targets = [cloud_target(0, 0.0, 0.0)];
        let mut alive = true;
        for _ in 0..20 {
            if cloud.tick(&targets).is_none() {
                alive = false;
                break;
            }
        }
        assert!(!alive, "durée ≤ 0 → dissolution");
    }

    #[test]
    fn cloud_color_matches_potion_utils_formula() {
        clear_area_effect_clouds();
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 13);
        cloud.add_effect(CloudEffect::harm(0));
        assert_eq!(cloud.color(), HARM_EFFECT_COLOR, "couleur HARM exacte");

        // Deux effets visibles : moyenne pondérée par amplificateur + 1.
        let mut weighted = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 14);
        weighted.add_effect(CloudEffect {
            id: "minecraft:test_a".to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            visible: true,
            instant: false,
            color: 0x10_20_30,
        });
        weighted.add_effect(CloudEffect {
            id: "minecraft:test_b".to_string(),
            amplifier: 1,
            duration: 100,
            ambient: false,
            visible: true,
            instant: false,
            color: 0x20_40_60,
        });
        // (1×R1 + 2×R2)/3 : (16 + 64)/3 = 26, (32 + 128)/3 = 53, (48+192)/3 = 80.
        assert_eq!(weighted.color(), (26 << 16) | (53 << 8) | 80);

        // Effet invisible : `PotionUtils.getColor` retourne 0.
        let mut invisible = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 15);
        invisible.add_effect(CloudEffect {
            id: "minecraft:hidden".to_string(),
            amplifier: 0,
            duration: 100,
            ambient: false,
            visible: false,
            instant: false,
            color: 0xFF_00_00,
        });
        assert_eq!(invisible.color(), 0);

        // Couleur fixée : `addEffect` ne la change plus.
        let mut fixed = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 16);
        fixed.set_fixed_color(0x12_34_56);
        fixed.add_effect(CloudEffect::harm(0));
        assert_eq!(fixed.color(), 0x12_34_56);
    }

    #[test]
    fn cloud_potion_de_base_et_couleur_aucun_effet() {
        clear_area_effect_clouds();
        let mut cloud = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 31);
        assert_eq!(cloud.potion(), None);
        assert!(!cloud.is_fixed_color());

        cloud.set_potion(Some("swiftness"));
        assert_eq!(cloud.potion(), Some("minecraft:swiftness"));
        assert!(cloud.effects().is_empty());
        assert_eq!(cloud.color(), crate::minecraft_data::mob_effect_color(1));
        assert_eq!(
            cloud.color(),
            crate::minecraft_data::potion_effects_color(
                &crate::minecraft_data::potion_base_effects("swiftness").unwrap()
            ) as u32
        );

        // Potion sans effet : couleur « aucun effet » de PotionUtils.getColor.
        let mut water = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 32);
        water.set_potion(Some("water"));
        assert_eq!(water.potion(), Some("minecraft:water"));
        assert_eq!(
            water.color(),
            crate::minecraft_data::NO_EFFECT_POTION_COLOR as u32
        );

        // Potion vide/inconnue : Potions.EMPTY, couleur 0.
        let mut empty = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 33);
        empty.set_potion(Some("empty"));
        assert_eq!(empty.potion(), None);
        assert_eq!(empty.color(), 0);
        empty.set_potion(Some("inconnue"));
        assert_eq!(empty.potion(), None);

        // Couleur fixée : setPotion ne la recalcule pas.
        let mut fixed = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 34);
        fixed.set_fixed_color(0x12_34_56);
        fixed.set_potion(Some("swiftness"));
        assert_eq!(fixed.color(), 0x12_34_56);
        assert!(fixed.is_fixed_color());

        // Tick : effets de base (durée / 4) puis effets ajoutés.
        let mut ticking = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 35);
        ticking.set_wait_time(0);
        ticking.set_potion(Some("swiftness"));
        ticking.add_effect(CloudEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 1,
            duration: 200,
            ambient: false,
            visible: true,
            instant: false,
            color: crate::minecraft_data::mob_effect_color(19),
        });
        let targets = [cloud_target(0, 0.0, 0.0)];
        let mut hits = Vec::new();
        for _ in 0..5 {
            hits.extend(ticking.tick(&targets).expect("nuage actif"));
        }
        assert_eq!(hits.len(), 2);
        let speed = hits.iter().find(|h| h.effect.id == "minecraft:speed").unwrap();
        assert_eq!(speed.effect.duration, 900, "3600 / 4");
        let poison = hits.iter().find(|h| h.effect.id == "minecraft:poison").unwrap();
        assert_eq!(poison.effect.duration, 200);
    }

    #[test]
    fn dragon_fireball_cloud_constants_and_harm_ii() {
        clear_area_effect_clouds();
        let mut cloud = dragon_fireball_cloud(v(10.0, 80.0, -2.0), 17);
        assert_eq!(cloud.radius(), DRAGON_FIREBALL_CLOUD_RADIUS);
        assert_eq!(cloud.duration(), DRAGON_FIREBALL_CLOUD_DURATION);
        assert_eq!(cloud.wait_time(), CLOUD_DEFAULT_WAIT_TIME);
        assert_eq!(cloud.particle(), CloudParticle::DragonBreath);
        assert_eq!(cloud.color(), HARM_EFFECT_COLOR);
        assert_eq!(cloud.effects().len(), 1);
        assert_eq!(cloud.effects()[0].amplifier, 1);
        assert_eq!(cloud.effects()[0].duration, 1);
        let expected = (7.0 - 3.0) / 600.0;
        assert!((cloud.radius_per_tick() - expected).abs() < 1e-7);

        let targets = [CloudTarget {
            position: v(10.0, 80.0, -2.0),
            ..cloud_target(0, 10.0, -2.0)
        }];
        let mut hit = None;
        for tick in 1..=20 {
            let hits = cloud.tick(&targets).unwrap();
            if !hits.is_empty() {
                hit = Some((tick, hits));
            }
        }
        let (tick, hits) = hit.expect("premier impact");
        assert_eq!(tick, 20, "waitTime Vanilla");
        assert_eq!(hits[0].instant_damage, 6.0, "HARM II : 6 << 1 × 0,5");
    }

    #[test]
    fn dragon_breath_cloud_constants_and_harm_i() {
        clear_area_effect_clouds();
        let mut cloud = dragon_breath_cloud(v(0.0, 70.0, 0.0), 18);
        assert_eq!(cloud.radius(), DRAGON_BREATH_CLOUD_RADIUS);
        assert_eq!(cloud.duration(), DRAGON_BREATH_CLOUD_DURATION);
        // `DragonSittingFlamingPhase` ne modifie pas `waitTime` : défaut 20.
        assert_eq!(cloud.wait_time(), CLOUD_DEFAULT_WAIT_TIME);
        assert_eq!(cloud.particle(), CloudParticle::DragonBreath);
        assert_eq!(cloud.effects()[0].amplifier, 0);

        let targets = [cloud_target(0, 0.0, 0.0)];
        for _ in 0..19 {
            assert!(cloud.tick(&targets).unwrap().is_empty());
        }
        // Tick 20 : `waitTime` écoulé et `tickCount % 5 == 0` → application.
        let hits = cloud.tick(&targets).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].instant_damage, 3.0);
    }

    /// `DragonSittingFlamingPhase.end()` : le nuage de souffle est détruit en
    /// quittant la phase (`DismissBreathCloud`), sans toucher au nuage d'une
    /// boule de feu ; aucun événement si la phase n'a pas atteint le tick 10.
    #[test]
    fn sitting_flaming_end_dismisses_only_breath_cloud() {
        clear_area_effect_clouds();
        // Sans nuage créé (ticks < 10) : pas de Dismiss.
        let mut early = dragon();
        early.set_phase(DragonPhase::SittingFlaming);
        let ctx = BossContext::default();
        for _ in 0..5 {
            early.tick(&ctx);
        }
        early.set_phase(DragonPhase::SittingScanning);
        let events = early.tick(&ctx);
        assert!(!events
            .iter()
            .any(|e| matches!(e, BossEvent::DismissBreathCloud)));

        // Jusqu'au tick 10 : BreathAttack émis, le nuage marqué breath_cloud.
        let mut dragon = dragon();
        dragon.set_phase(DragonPhase::SittingFlaming);
        let mut breath = 0usize;
        for _ in 0..10 {
            let events = dragon.tick(&ctx);
            if events.iter().any(|e| matches!(e, BossEvent::DismissBreathCloud)) {
                panic!("pas de dismiss avant la fin de la phase");
            }
            breath += events
                .iter()
                .filter(|e| matches!(e, BossEvent::BreathAttack { .. }))
                .count();
        }
        assert_eq!(breath, 1, "un BreathAttack au tick 10");
        push_area_effect_cloud(dragon_breath_cloud(v(0.0, 70.0, 0.0), 1));
        push_area_effect_cloud(dragon_fireball_cloud(v(50.0, 70.0, 0.0), 2));
        assert!(with_area_effect_clouds(|c| c[0].is_breath_cloud()));
        assert!(!with_area_effect_clouds(|c| c[1].is_breath_cloud()));

        // Sortie de phase : end() émet DismissBreathCloud au tick suivant,
        // l'App appelle dismiss_dragon_breath_clouds → seul le nuage de boule
        // de feu survit.
        dragon.set_phase(DragonPhase::SittingScanning);
        let events = dragon.tick(&ctx);
        assert!(events
            .iter()
            .any(|e| matches!(e, BossEvent::DismissBreathCloud)));
        dismiss_dragon_breath_clouds();
        assert_eq!(with_area_effect_clouds(|c| c.len()), 1);
        assert!(!with_area_effect_clouds(|c| c[0].is_breath_cloud()));
        clear_area_effect_clouds();
    }

    #[test]
    fn cloud_client_particles_match_java_count_and_are_deterministic() {
        clear_area_effect_clouds();
        let mut a = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 0xABC_DEF);
        let mut b = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 0xABC_DEF);
        a.set_wait_time(0);
        b.set_wait_time(0);
        a.set_radius(3.0);
        b.set_radius(3.0);
        let targets: [CloudTarget; 0] = [];
        a.tick(&targets).unwrap();
        let pa = take_cloud_particles();
        b.tick(&targets).unwrap();
        let pb = take_cloud_particles();
        assert_eq!(pa, pb, "même graine → mêmes particules");
        // `i = ceil(π × 3²) = 29`.
        assert_eq!(pa.len(), 29);
        for p in &pa {
            assert_eq!(p.particle, CloudParticle::EntityEffect);
            assert!((p.position.y - 64.0).abs() < 1e-6);
            // `ENTITY_EFFECT` : couleur passée en vitesse (Vanilla l.181-185).
            assert!(p.velocity.x <= 1.0 && p.velocity.y <= 1.0 && p.velocity.z <= 1.0);
        }

        // En attente : au plus 2 particules, parfois 0.
        let mut waiting = AreaEffectCloud::new(v(0.0, 64.0, 0.0), 0xABC_DEF);
        assert!(waiting.is_waiting() || waiting.tick_count() == 0);
        let mut counts = Vec::new();
        // `waitTime` par défaut = 20 : les ticks 1..19 sont en attente.
        for _ in 0..19 {
            waiting.tick(&targets).unwrap();
            counts.push(take_cloud_particles().len());
        }
        assert!(counts.iter().all(|n| *n <= 2), "2 en attente : {counts:?}");
        assert!(counts.iter().any(|n| *n == 0), "50 % de sauts : {counts:?}");
        assert!(counts.iter().any(|n| *n == 2), "émissions de 2 : {counts:?}");

        // `DRAGON_BREATH` : aucune teinte, vitesse nulle pendant l'attente.
        let mut breath = dragon_breath_cloud(v(0.0, 64.0, 0.0), 5);
        breath.set_wait_time(100);
        breath.tick(&targets).unwrap();
        let particles = take_cloud_particles();
        for p in &particles {
            assert_eq!(p.particle, CloudParticle::DragonBreath);
            assert_eq!(p.velocity, Vector3::new(0.0, 0.0, 0.0));
            assert_eq!(p.color, 0);
        }
    }

    #[test]
    fn wither_heads_track_target_and_return_to_body() {
        let mut wither = wither();
        let target = BossTarget::new(v(10.0, 100.0, 0.0));
        let ctx = BossContext::with_target(target);
        // Invulnérable : position et lacet du corps restent fixes, seules les
        // rotations de tête évoluent (comme `WitherBoss.aiStep`).
        let before = wither.head_yaws();
        assert_eq!(before, [0.0, 0.0], "têtes alignées sur le corps au repos");
        wither.tick(&ctx);
        let after = wither.head_yaws();
        assert!(after[0] > 0.0 && after[0] <= 10.0 + 1e-3, "lacet tête 1 = {}", after[0]);
        assert!(after[1] > 0.0 && after[1] <= 10.0 + 1e-3, "lacet tête 2 = {}", after[1]);
        assert!(
            wither.head_pitches()[0] > 0.0,
            "tangage vers la cible sous la tête : {:?}",
            wither.head_pitches()
        );
        assert!(
            (wither.center_head_yaw() - 210.0).abs() < 1e-3,
            "tête centrale : 30°/tick vers -90° (270°) depuis 180° : {}",
            wither.center_head_yaw()
        );

        // Sans cible : les têtes latérales reviennent au corps à 10°/tick et
        // la tête centrale remet son tangage à zéro.
        let idle = BossContext::default();
        for _ in 0..40 {
            wither.tick(&idle);
        }
        let rest = wither.head_yaws();
        assert!(rest[0].abs() < 1e-3 && rest[1].abs() < 1e-3, "retour au corps : {rest:?}");
        assert_eq!(wither.center_head_pitch(), 0.0);
        let rel_center = wrap_degrees(wither.center_head_yaw() - wither.java_body_yaw());
        assert!(rel_center.abs() < 1e-3, "tête centrale revenue au corps : {rel_center}");
    }

    #[test]
    fn cloud_registry_ticks_and_discards() {
        clear_area_effect_clouds();
        let targets = [cloud_target(0, 0.0, 0.0)];
        let mut short = dragon_breath_cloud(v(0.0, 64.0, 0.0), 21);
        short.set_duration(3);
        short.set_wait_time(0);
        push_area_effect_cloud(short);
        push_area_effect_cloud(dragon_fireball_cloud(v(100.0, 64.0, 0.0), 22));

        assert_eq!(with_area_effect_clouds(|c| c.len()), 2);
        tick_area_effect_clouds(&targets);
        tick_area_effect_clouds(&targets);
        tick_area_effect_clouds(&targets);
        assert_eq!(
            with_area_effect_clouds(|c| c.len()),
            1,
            "le nuage court est dissous, l'autre survit"
        );
        clear_area_effect_clouds();
        assert_eq!(with_area_effect_clouds(|c| c.len()), 0);
    }

    /// `EnderDragon.getLatencyPos` : wrap du yaw, interpolation
    /// `1 − partialTick`, bouclage `& 63`, gel de `partialTick` à la mort.
    #[test]
    fn dragon_latency_pos_et_wrap() {
        let mut d = EnderDragon::new(v(0.0, 64.0, 0.0), 7);
        d.positions[10] = [10.0, 120.0];
        d.positions[9] = [30.0, 130.0];
        d.pos_pointer = 10;
        // offset 0, partial 0,5 : entre positions[10] et positions[9].
        let p = d.get_latency_pos(0, 0.5);
        assert!((p[0] - 20.0).abs() < 1e-4, "yaw = {}", p[0]);
        assert!((p[1] - 125.0).abs() < 1e-4, "y = {}", p[1]);
        // partialTick = 1 → positions[10].
        let p1 = d.get_latency_pos(0, 1.0);
        assert!((p1[0] - 10.0).abs() < 1e-4);
        assert!((p1[1] - 120.0).abs() < 1e-4);
        // Wrap : yaw 350 → -10 (même direction, pas de saut de 360°).
        d.positions[10] = [350.0, 120.0];
        d.positions[9] = [-10.0, 130.0];
        let pw = d.get_latency_pos(0, 0.5);
        assert!((pw[0] - 350.0).abs() < 1e-4 || (pw[0] + 10.0).abs() < 1e-4, "yaw = {}", pw[0]);
        // partialTick = 0 → positions[9] (−10°, équivalent à 350° après wrap).
        let p0 = d.get_latency_pos(0, 0.0);
        assert!(
            (p0[0] - 350.0).abs() < 1e-4 || (p0[0] + 10.0).abs() < 1e-4,
            "yaw = {}",
            p0[0]
        );
        d.positions[10] = [10.0, 120.0];
        d.positions[9] = [30.0, 130.0];
        // Bouclage : offset 100 → (10 - 100) & 63 = 38.
        d.positions[38] = [42.0, 70.0];
        d.positions[37] = [42.0, 70.0];
        assert!((d.get_latency_pos(100, 0.25)[0] - 42.0).abs() < 1e-4);
        // Mort (PV ≤ 0) : `partialTick` forcé à 0 → `1 - 0 = 1` interpole
        // vers `positions[j]` (positions[9] : y = 130).
        d.health = 0.0;
        let dead = d.get_latency_pos(0, 1.0);
        assert!((dead[1] - 130.0).abs() < 1e-4, "y = {}", dead[1]);
    }

    /// `EnderDragon.getHeadPartYOffset` : vol (différence latency), assise
    /// (`offset`), tête en vol (`0`), `Landing`/`Takeoff` (distance podium).
    #[test]
    fn dragon_head_part_y_offset_par_phase() {
        let mut d = EnderDragon::new(v(0.0, 64.0, 0.0), 3);
        d.phase = DragonPhase::HoldingPattern;
        assert_eq!(d.head_part_y_offset(2, [0.0, 64.0], [0.0, 67.0]), 3.0);
        assert_eq!(d.head_part_y_offset(6, [0.0, 64.0], [0.0, 67.0]), 0.0);
        d.phase = DragonPhase::SittingFlaming;
        assert_eq!(d.head_part_y_offset(4, [0.0, 64.0], [0.0, 67.0]), 4.0);
        d.phase = DragonPhase::Landing;
        d.podium = Some(v(16.0, 64.0, 0.0));
        // Distance 16 → d1 = max(4, 1) = 4 → offset 6 → 1,5.
        let f = d.head_part_y_offset(6, [0.0, 64.0], [0.0, 67.0]);
        assert!((f - 1.5).abs() < 1e-4, "offset = {}", f);
        // Distance nulle → d1 = 1 → offset 6 → 6.
        d.podium = Some(v(0.0, 64.0, 0.0));
        assert!((d.head_part_y_offset(6, [0.0; 2], [0.0; 2]) - 6.0).abs() < 1e-4);
    }

    /// Les échantillons de rendu suivent l'historique enregistré au tick et
    /// `Mth.lerp(partial, oFlapTime, flapTime)`.
    #[test]
    fn dragon_render_samples_suivent_le_tick() {
        let mut d = EnderDragon::new(v(0.0, 64.0, 0.0), 11);
        d.flap_time = 0.4;
        d.o_flap_time = 0.2;
        let s = d.render_samples(0.5);
        assert!((s.flap - 0.3).abs() < 1e-5, "flap = {}", s.flap);
        // Au moins un tick : posPointer avance et l'historique est rempli.
        let _ = d.tick(&BossContext::default());
        assert!(d.pos_pointer >= 0);
        let s2 = d.render_samples(0.0);
        assert_eq!(s2.latency.len(), 24);
        assert_eq!(s2.head_y_offsets.len(), 6);
        assert!(s2.latency.iter().all(|p| p[1].is_finite() && p[0].is_finite()));
    }
}
