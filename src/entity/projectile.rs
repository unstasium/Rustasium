// entity/projectile.rs — Projectiles Vanilla 1.20.1 (P6 « projectiles »).
//
// Portage de `net.minecraft.world.entity.projectile` (Minecraft Java 1.20.1,
// `mcp_reborn/`) :
//   - `AbstractArrow` + `Arrow` + `SpectralArrow` : flèches (joueur,
//     squelette/stray, arbalète, distributeur) — gravité 0.05/tick **après**
//     la traînée 0.99 (AbstractArrow.java:224-239),
//     `onHitBlock` → flèche plantée (`inGround`, recul de 0.05 le long du
//     vecteur d'impact, `life` 1200 ticks puis `discard`, l. 391-406, 265-271),
//     `onHitEntity` → dégâts `ceil(vitesse × baseDamage)` (l. 287-288), recul
//     `LivingEntity.knockback(0.4)` + `push` de l'enchantement Punch (l. 339-345),
//     ramassage `playerTouch` 1 flèche (l. 476-495) ;
//   - **percement** (`AbstractArrow.getPierceLevel`, Piercing d'arbalète) :
//     `pierce_level` (défaut 0, niveau d'enchantement `piercing` clampé
//     0..=127 côté arbalète), boucle d'impact multi-entités dans le même tick
//     (`while (!isRemoved())` l. 165-201), `pierced_mobs`/`pierced_player`
//     (équivalent de `piercingIgnoreEntityIds`), arrêt et plantage au bloc
//     (reset critique/percement/entités percées, l. 391-406), `discard` quand
//     une entité supplémentaire est rencontrée après `pierce_level + 1`
//     entités déjà blessées (sans la blesser, l. 293-305), rebond si `hurt`
//     échoue, percement conservé en vol ; une flèche percante de mob continue
//     après avoir touché le joueur (une seule fois) ;
//   - **flèches trempées** (`Arrow.setEffectsFromItem`,
//     `Arrow.doPostHurtEffects`, `Arrow.getPickupItem`, `TippedArrowItem`) :
//     `Potion` + `CustomPotionEffects` + `CustomPotionColor` de la pile
//     (`ItemMeta`, `ChargedProjectile` d'arbalète), effets de potion de base
//     divisés par 8 (minimum 1, `TIPPED_ARROW_BASE_DURATION_DIVISOR`), effets
//     personnalisés à durée pleine, instantanés (`Harming`/`Healing`/
//     `Saturation`, inversion morts-vivants, `MobType.UNDEAD`), immunité
//     poison/régénération des morts-vivants (`LivingEntity.canBeAffected`),
//     NBT rendu au ramassage, décroissance des effets personnalisés après 600
//     ticks plantée, particules/couleur non rendues (voir écarts) ;
//   - **flèche spectrale** (`SpectralArrow`, `SpectralArrowItem`) : variante
//     `ProjectileKind::SpectralArrow` créée par `apply_arrow_item`, dégâts
//     normaux sans potion, effet `minecraft:glowing` 200 ticks sur la cible
//     (`SPECTRAL_ARROW_GLOWING_DURATION`), ramassage `spectral_arrow` ;
//   - `Projectile` : `shoot`/`shootFromRotation` avec dispersion
//     `random.triangle(0, 0.0172275 × inaccuracy)` (Projectile.java:116-124,
//     126-133) ;
//   - `ThrowableProjectile` + `Snowball`/`ThrownEgg`/`ThrownEnderpearl`/
//     `ThrownExperienceBottle` : œufs et boules de neige (gravité 0.03, traînée
//     0.99, eau 0.8, pas de plantage — retirés au premier impact), dégâts 0
//     (3 sur un blaze pour la neige, Snowball.java:53), recul 0.4 ; l'œuf pond
//     un poussin 1/8 (4 à 1/32, ThrownEgg.java:43-66) ; perle de l'Ender
//     (téléportation du lanceur, 5 dégâts de chute, 5 % Endermite) ; bouteille
//     d'expérience (gravité 0.07, orbes 3..=11) ; œil de l'Ender (vol guidé
//     vers le stronghold, 80 ticks, son de mort et butin 4/5) ; boule de neige
//     du golem (`SnowGolem.performRangedAttack`, l. 115-125) via
//     `Projectile::snowball_from_mob` : `shoot(dx, dy + d3×0.2, dz, 1.6, 12)` ;
//   - `ThrownTrident` : dégâts fixes 8 + Impaling (2,5 × niveau, `MobType.WATER`),
//     `dealtDamage`, recul/vélocité ×(−0.01, −0.1, −0.01), retour Loyalty
//     (`inGroundTime > 4`), eau 0.99, `getPickupItem` trident, Channeling ;
//     constructeurs joueur (`trident_from_player`) et noyé
//     (`trident_from_mob` : `Drowned.performRangedAttack` l. 239-248, vitesse
//     1.6, inaccuracy `14 − 4 × difficulté`, `Pickup::Disallowed`) ;
//   - `ThrownPotion` : potions jetables/persistantes (gravité 0.05, zone 4,
//     `applySplash` avec durée `(int)(d1 × durée + 0.5)`, instantanés inversés
//     sur les morts-vivants, eau qui blesse les sensibles et éteint les feux,
//     nuage `AreaEffectCloud` pour les persistantes).
//
// ── Câblage app (cf. `app::mobs::update_projectiles`) ────────────────────────
// Le registre des projectiles vit dans un **thread_local** de ce module : le
// champ `App::projectiles` devrait vivre dans `main.rs`, **hors périmètre
// d'écriture** de ce lot (un seul écrivain par fichier). L'API
// (`take_projectiles`/`put_projectiles`/`with_projectiles`) est prête pour un
// déplacement vers `App` dès que `main.rs` sera libre ; les tests vident le
// registre via [`clear_projectiles`].
//
// ── Non porté / écarts documentés (aucune invention) ────────────────────────
//   - **boules de feu** : `SmallFireball` du Blaze et `LargeFireball` du Ghast
//     sont portées (`AbstractHurtingProjectile`, impacts, feu au sol et
//     explosion) ; les crânes du Wither et la `DragonFireball` restent portés
//     hors de ce registre par le runtime de boss (`app::mobs`) et ne
//     déclenchent pas `ProjectileBlockHit` ; `FireworkRocket` sans explosion ne
//     publie pas `block_hit` (écart documenté) ;
//   - **crachat de lama** (`LlamaSpit`, `Llama.spit`) : gravité 0.06,
//     traînée 0.99, retiré si l'AABB est entièrement dans du non-aérien ou
//     dans l'eau/une colonne de bulles, `updateRotation`, impact entité 1.0
//     dégâts `mobProjectile` + recul 0.4 (sans retrait du projectile), impact
//     bloc → `discard` ; constructeurs `llama_spit_from_mob(shooter, target,
//     rng)` et `llama_spit_from_mob_at(shooter, target_position,
//     target_height, rng)` (décalage `(bbWidth+1)×0.5` selon `yBodyRot`,
//     `eyeY − 0.1`, `shoot(dx, getY(1/3) − y + horiz×0.2, dz, 1.5, 10.0)`) ;
//     déclencheur côté mob : `Llama.RangedAttackGoal(1.25, 40, 20.0F)`
//     (`Goal::RangedAttack` → `Mob::ranged_goal_tick`, son `entity.llama.spit`
//     pitch `1 + (rand − rand) × 0.2`, `didSpit` remis par la riposte) ;
//   - **projectile de shulker** (`ShulkerBullet`) : dimensions 0.3125,
//     guidage par segments (`targetDelta` ×1.025 borné ±1, `v += (delta −
//     v)×0.2`, `selectNextMoveDirection`, `flightSteps` 10..50, re-sélection
//     sur bloc adjacent plein/alignement), gravité de repli 0.04 sans cible,
//     `rotateTowardsMovement(0.5)`, 4.0 dégâts `mobProjectile` + Lévitation
//     200 ticks (si `hurt` réussit), impact bloc → son
//     `entity.shulker_bullet.hit` + destroy, destructible (`hurt` → son
//     `entity.shulker_bullet.hurt` + destroy), discard en Peaceful
//     (`check_despawn`) ; constructeurs `shulker_bullet_from_mob(world,
//     shooter, target, axis, rng)` et `shulker_bullet_from_mob_at(world,
//     shooter, target_position, target_height, axis, rng)` (cible mob suivie
//     par `shulker_target_uid`) ; déclencheur côté mob :
//     `ShulkerAttackGoal` (`Goal::ShulkerAttack` → `Mob::tick_shulker_attack`,
//     cadence 20 + rand(10) × 10, son `entity.shulker.shoot` volume 2.0 pitch
//     `(rand − rand) × 0.2 + 1`, `d² < 400`, abandon au-delà) ; un impact sur
//     un autre shulker passe par `Mob::hurt_from_shulker_bullet`
//     (`hitByShulkerBullet` : téléportation/duplication) ;
//   - **projectiles de mobs** : tous les déclencheurs sont câblés côté mob —
//     lama, shulker, golem de neige, noyé, sorcière, blaze, ghast, arbalète
//     (`RangedCrossbowAttackGoal` : pillager, piglin) ; le **rayon du
//     gardien** (`GuardianAttackGoal`) n'est pas un projectile : état
//     `GuardianState`, dégâts `Mob::tick_guardian`, faisceau rendu par
//     `render::entity::guardian_beam` via `app/frame.rs` ; les projectiles
//     **joueur** (arbalète chargée, trident, fusée) sont portés ici ; les
//     enchantements d'arc joueur (Power/Punch/Flame/Infinity), le **feu**
//     (`remainingFireTicks`, flèche Flamme → cible 5 s, extinction
//     eau/pluie), le choix de la flèche (`ItemTags.ARROWS`, NBT `Potion`
//     conservé) et le niveau `Piercing` de l'arbalète (`CrossbowItem.getArrow`
//     → `setPierceLevel((byte) niveau)`) sont câblés dans `app::gameplay` ;
//   - **crachat de lama — écarts** : les 7 particules `SPIT` de
//     `recreateFromPacket` sont émises au premier tick (`age == 0`) via la
//     file `ProjectileParticle` ; le jitter `±0,05` du constructeur
//     `ExplodeParticle` n'est pas ajouté ; `Projectile.onHitBlock` est publié
//     (`block_hit`) et dispatché par `world::projectile_hit` ; `isNoGravity`
//     n'a pas de champ dédié (toujours gravité) ;
//   - **shulker — écarts** : `finalTarget` est modélisé par le `player`
//     passé à `tick`, ou par `shulker_target_uid` (uid stable d'un mob ciblé,
//     résolu dans `mobs` à chaque tick ; cible morte/absente = `finalTarget ==
//     null`, d'où la gravité de repli) ;
//     particules `END_ROD` (chaque tick), `EXPLOSION` (impact bloc, 2) et
//     `CRIT` (`hurt`, 15) émises via `ProjectileParticle` (paquets client,
//     dispersions gaussiennes sur un flux visuel séparé `fx_rng`) ;
//     `checkInsideBlocks` (portails, feu, etc.) et
//     `doEnchantDamageEffects` non modélisés ; `destroy()` publie
//     `GameEvent.ENTITY_DAMAGE` via `take_shulker_destroyed` (émis par
//     `app::mobs::update_projectiles`) et `hurt` est câblé à l'attaque
//     joueur (`attack_shulker_bullets` → `App::attack_shulker_bullet_with_item`) ;
//     `canHitEntity` exclut `noPhysics` côté
//     Vanilla — sans objet pour le joueur/les mobs du moteur qui ne portent
//     pas ce drapeau (aucun projectile n'est ciblé) ; les sons d'impact sont
//     joués par l'app via `take_pending_sound` pitch 1.0 ;
//     `hurt()` est exposé pour un futur câblage attaque joueur→projectile ;
//   - `shotFromCrossbow` : flèches d'arbalète marquées (`shot_from_crossbow`,
//     remis à faux au plantage comme `onHitBlock` l. 404), son d'impact
//     `item.crossbow.hit` distinct et `killed_by_crossbow` déclenché par
//     l'app avec la liste cumulée `piercedAndKilledEntities` en percement ;
//     explosions `Fireworks` portées (NBT `Fireworks` : vol, durée
//     `10×(1+Flight)`, rayon/dégâts, particules et sons dans `app::mobs`) ;
//   - **flèches — écarts** :
//       · particules `CRIT` (flèche critique, 4/tick) et `BUBBLE` (dans
//         l'eau, 4/tick) émises via `ProjectileParticle` avec les vitesses
//         effectives des constructeurs Vanilla (`×0,5` pour `CritParticle`,
//         `×0,2` pour `BubbleParticle`) ; `SpectralArrow` `INSTANT_EFFECT`, le
//         jitter aléatoire des particules et la couleur rendue restent non
//         modélisés ; la couleur `PotionContents::color` reste exposée pour le
//         NBT/ramassage ;
//       · `pierced_mobs` mémorise des **index** de la slice `mobs` (le moteur
//         n'a pas d'ID d'entité stable) : si un mob meurt et que `App::mobs`
//         est compacté entre deux ticks, l'ignorance de percement peut viser
//         un autre index — écart de modèle, le nombre d'entités touchées et
//         l'ordre dans un même tick suivent Vanilla ;
//       · `TickOutcome::Hit` est unique par tick : l'app joue un seul son
//         `ArrowHit` et émet un seul `GameEvent::ProjectileLand` même si
//         plusieurs entités sont percées dans le même tick ;
//         `setArrowCount` (flèches plantées dans le modèle, `arrow_count` du
//         joueur et des mobs, décroissance `LivingEntity.tick`) est porté et
//         rendu par `ArrowLayer`/`StuckInBodyLayer` sur le joueur (comme
//         Vanilla : seul `PlayerRenderer` ajoute ces couches) ;
//         `piercedAndKilledEntities` (`killed_by_crossbow`) et le son
//         `item.crossbow.hit` sont portés (`shot_from_crossbow`,
//         `take_crossbow_kill_events`) ;
//       · effets instantanés (`instant_damage`/`instant_health`/`saturation`)
//         appliqués immédiatement à l'impact avec les montants de
//         `MobEffect.applyEffectTick` (Vanilla ajoute un `MobEffectInstance`
//         de durée 1 puis le tick au tick suivant) ; côté joueur,
//         `PlayerHealth.invulnerable` est un booléen simplifié, le montant
//         instantané est donc appliqué en ignorant l'i-frame posée par la
//         flèche elle-même (sinon il serait toujours annulé) ; le
//         `hiddenEffect` de `MobEffectInstance.update` reste simplifié par
//         `ActiveEffects::add` (`entity/effect.rs`) ;
//       · `Arrow.tick` : la décroissance à 600 ticks plantée efface
//         `Potion` + effets personnalisés seulement si `CustomPotionEffects`
//         est non vide (`!this.effects.isEmpty()` en 1.20.1), comme Vanilla ;
//         les projectiles vivants sont persistés dans `entities.json`
//         (`SavedProjectile`, champs Vanilla par espèce ; les files transitoires
//         de particules/impacts d'un tick ne le sont pas) ;
//       · **distributeur** (`world/block_entity/dispenser.rs`) :
//         `Behavior::Arrow` appelle `Projectile::apply_arrow_item(nom_item,
//         meta)` après `arrow_from_player` (`tipped_arrow`/`spectral_arrow`
//         et `ItemMeta` conservés, son de lancement et item consommé) ;
//       · **enderman** : la téléportation de fuite sur projectile est portée
//         (`hurt_kind_sourced` pose `enderman_teleport_tries` = 64 pour un
//         projectile, consommée par `Mob::tick_ctx` → `enderman_teleport`) ;
//       · **collision mob→mob** : comme Vanilla (`Projectile.canHitEntity`
//         n'exclut que le tireur et les entités déjà percées), un projectile
//         de mob touche le joueur **et** les autres mobs vivants (flèches,
//         trident, shulker, boule de neige, crachat de lama, boule de feu,
//         potion…) ; `owner_index` (posé par `update_mobs` sur tout projectile
//         de mob, et par les déclencheurs lama/golem) exclut le tireur ; sans
//         lui (constructeur direct), le mob parti de `owner_pos` est ignoré ;
//         l'index du tireur/des cibles est un index de slice, même écart de
//         compactage que `pierced_mobs` ;
//   - effets : statistiques `ITEM_PICKED_UP` (Vanilla ne les compte que pour
//     `ItemEntity`, pas pour les flèches — `Player.take`) ; les sons
//     `entity.arrow.shoot` (`BowShoot`) et `entity.arrow.hit` (`ArrowHit`)
//     sont portés et joués par l'app (`gameplay`/`mobs`).
//
// ── Rendu (non câblé, `render/**` hors périmètre) ────────────────────────────
// [`Projectile::render_data`] expose ce que `ArrowRenderer` consomme :
// `ArrowRenderer.java:24-66` dessine la hampe en **4 quads croisés** (rotations
// de 90° autour de X, l. 48-58) de 0.05625 bloc de section, plus 2 quads de
// tête, orientés par `yaw` (0 = +Z, `atan2(x, z)`) et `pitch`
// (`XRot = atan2(y, horizontale)`) et secoués par `shake_time` (l. 38-42). Les
// lancés utilisent `ThrownItemRenderer` (icône de l'item). À câbler par l'agent
// `render/entity` (`ModelKind` gelé).

use cgmath::{InnerSpace, Point3, Vector3};

use crate::entity::ai::entity_view::EntityId;
use crate::entity::effect::ActiveEffect;
use crate::entity::enchant_effects::{flame_arrow_fire_ticks, power_damage};
use crate::entity::mob::Mob;
use crate::entity::registry::MobKind;
use crate::entity::{rand01, rand_int};
use crate::minecraft_data::{
    instant_effect_values, mob_effect_color, potion_base_effects, potion_effects_color,
    potion_is_empty, FireworkExplosion, Fireworks, PotionEffectInstance,
};
use crate::world::chunk::Face;
use crate::physics::collision::{
    block_collision_boxes_for_state, block_collision_boxes_for_state_at,
};
use crate::physics::{Aabb, PlayerPhysics, PLAYER_EYE_HEIGHT};
use crate::world::chunk::BLOCK_WATER;
use crate::world::world::World;

// ── Constantes Vanilla ───────────────────────────────────────────────────────

/// Gravité des flèches (`AbstractArrow.tick` l. 238 : `y -= 0.05`).
pub const ARROW_GRAVITY: f32 = 0.05;
/// Traînée par tick des flèches (`AbstractArrow.tick` l. 224 : `f = 0.99`).
pub const ARROW_DRAG: f32 = 0.99;
/// Traînée dans l'eau des flèches (`AbstractArrow.getWaterInertia` l. 577).
pub const ARROW_WATER_INERTIA: f32 = 0.6;
/// Durée de vie d'une flèche plantée (`AbstractArrow.tickDespawn` l. 265-271).
pub const ARROW_LIFE_TICKS: i32 = 1200;
/// Dégâts de base d'une flèche (`ARROW_BASE_DAMAGE`, AbstractArrow.java:48).
pub const ARROW_BASE_DAMAGE: f32 = 2.0;
/// Dégâts d'un trident (`ThrownTrident.onHitEntity` : `float f = 8.0F`).
pub const TRIDENT_BASE_DAMAGE: f32 = 8.0;
/// Vitesse de lancer du trident (`TridentItem.SHOOT_POWER` = 2.5F).
pub const TRIDENT_SHOOT_POWER: f32 = 2.5;
/// Traînée dans l'eau du trident (`ThrownTrident.getWaterInertia` = 0.99F).
pub const TRIDENT_WATER_INERTIA: f32 = 0.99;
/// `ThrownTrident.tick` : retour Loyalty après `inGroundTime > 4`.
pub const TRIDENT_RETURN_AFTER_GROUND_TICKS: i32 = 4;
/// `Drowned.performRangedAttack` (Drowned.java:245) : vitesse 1.6.
pub const TRIDENT_MOB_SPEED: f32 = 1.6;
/// `SnowGolem.performRangedAttack` (SnowGolem.java:122) : vitesse 1.6.
pub const SNOWBALL_MOB_SPEED: f32 = 1.6;
/// `SnowGolem.performRangedAttack` (SnowGolem.java:122) : inaccuracy 12.0.
pub const SNOWBALL_MOB_INACCURACY: f32 = 12.0;
/// Secousse de l'impact (`AbstractArrow.onHitBlock` l. 400 : `shakeTime = 7`).
pub const ARROW_SHAKE_TICKS: i32 = 7;
/// `Arrow.EXPOSED_POTION_DECAY_TIME` (Arrow.java:13) : une flèche trempée
/// plantée pendant 600 ticks perd ses effets personnalisés.
pub const ARROW_EXPOSED_POTION_DECAY_TIME: i32 = 600;
/// `SpectralArrow.duration` par défaut (SpectralArrow.java:14) : durée de
/// l'effet Glowing (200 ticks = 10 s).
pub const SPECTRAL_ARROW_GLOWING_DURATION: i32 = 200;
/// `Arrow.doPostHurtEffects` (l.181-183) : durée des effets de base divisée
/// par 8 (`Math.max(mapDuration(d -> d / 8), 1)`).
pub const TIPPED_ARROW_BASE_DURATION_DIVISOR: i32 = 8;
/// Gravité des lancés (`ThrowableProjectile.getGravity` l. 92-94).
pub const THROWABLE_GRAVITY: f32 = 0.03;
/// Traînée des lancés (`ThrowableProjectile.tick` l. 80).
pub const THROWABLE_DRAG: f32 = 0.99;
/// Traînée dans l'eau des lancés (`ThrowableProjectile.tick` l. 78).
pub const THROWABLE_WATER_INERTIA: f32 = 0.8;
/// Dispersion de `Projectile.shoot` par point d'inaccuracy (l. 117).
pub const SHOOT_SPREAD: f32 = 0.0172275;

/// `LlamaSpit.tick` l. 43 : gravité verticale par tick (`f1 = 0.06F`).
pub const LLAMA_SPIT_GRAVITY: f32 = 0.06;
/// `LlamaSpit.tick` l. 42 : traînée par tick (`f = 0.99F`).
pub const LLAMA_SPIT_DRAG: f32 = 0.99;
/// `Llama.spit` l. 371 : vitesse de tir (`1.5F`).
pub const LLAMA_SPIT_SPEED: f32 = 1.5;
/// `Llama.spit` l. 371 : dispersion (`10.0F`).
pub const LLAMA_SPIT_INACCURACY: f32 = 10.0;
/// `LlamaSpit.onHitEntity` : dégâts `1.0F` (`mobProjectile`).
pub const LLAMA_SPIT_DAMAGE: f32 = 1.0;

/// `ShulkerBullet.SPEED` : module de la vitesse cible (0.15).
pub const SHULKER_BULLET_SPEED: f32 = 0.15;
/// `ShulkerBullet.tick` : croissance du `targetDelta` (`× 1.025`).
pub const SHULKER_BULLET_DELTA_GROWTH: f32 = 1.025;
/// `ShulkerBullet.tick` : réponse de la vélocité (`× 0.2`).
pub const SHULKER_BULLET_VELOCITY_RESPONSE: f32 = 0.2;
/// `ShulkerBullet.tick` : gravité de repli sans cible (`y -= 0.04`).
pub const SHULKER_BULLET_FALL_GRAVITY: f32 = 0.04;
/// `ShulkerBullet.onHitEntity` : dégâts `4.0F` (`mobProjectile`).
pub const SHULKER_BULLET_DAMAGE: f32 = 4.0;
/// `ShulkerBullet.onHitEntity` : `new MobEffectInstance(LEVITATION, 200)`.
pub const SHULKER_BULLET_LEVITATION_DURATION: i32 = 200;
/// `EntityType.SHULKER_BULLET` : dimensions 0.3125 × 0.3125.
pub const SHULKER_BULLET_WIDTH: f32 = 0.3125;
pub const SHULKER_BULLET_HEIGHT: f32 = 0.3125;

/// `ThrownPotion.SPLASH_RANGE` (rayon horizontal 4,0).
pub const SPLASH_RANGE: f32 = 4.0;
/// `ThrownPotion.SPLASH_RANGE_SQ` (`distanceToSqr < 16`).
pub const SPLASH_RANGE_SQ: f32 = 16.0;
/// `ThrownPotion.applySplash` : `(int)(d1 × durée + 0.5)`, ignoré si
/// `endsWithin(20)`.
pub const SPLASH_MIN_DURATION: i32 = 20;
/// Dégâts de l'eau sur une entité sensible (`applyWater` : `hurt(…, 1.0F)`).
pub const WATER_SPLASH_DAMAGE: f32 = 1.0;
/// `makeAreaOfEffectCloud` : rayon initial 3,0.
pub const LINGERING_RADIUS: f32 = 3.0;
/// `makeAreaOfEffectCloud` : `setRadiusOnUse(-0.5F)`.
pub const LINGERING_RADIUS_ON_USE: f32 = -0.5;
/// `makeAreaOfEffectCloud` : `setWaitTime(10)`.
pub const LINGERING_WAIT_TIME: i32 = 10;

/// `EvokerFangs` : `ATTACK_DURATION` 20, `LIFE_OFFSET` 2,
/// `ATTACK_TRIGGER_TICKS` 14, `lifeTicks` initial 22 et dégâts 6
/// (EvokerFangs.java:16-22, 112-122). L'impact a lieu à `warmup == -8`.
pub const EVOKER_FANGS_ATTACK_DURATION: i32 = 20;
pub const EVOKER_FANGS_LIFE_TICKS: i32 = 22;
pub const EVOKER_FANGS_TRIGGER_OFFSET: i32 = -8;
pub const EVOKER_FANGS_DAMAGE: f32 = 6.0;
pub const EVOKER_FANGS_YAW_DEGREES_PER_RAD: f32 = 180.0 / std::f32::consts::PI;

/// `FireworkRocketEntity` constructeur : `random.triangle(0.0, 0.002297)` par
/// axe horizontal et `0.05` vertical (l. 52).
pub const FIREWORK_LAUNCH_TRIANGLE: f32 = 0.002297;
pub const FIREWORK_LAUNCH_VY: f32 = 0.05;
/// `FireworkRocketEntity.dealExplosionDamage` : rayon `5.0` (l. 198/201).
pub const FIREWORK_EXPLOSION_RADIUS: f32 = 5.0;
/// Accélération verticale d'une fusée **posée** (`!isShotAtAngle`, l. 122-123).
pub const FIREWORK_RISE_ACCEL: f32 = 0.04;
/// Multiplicateur horizontal d'une fusée posée sans collision (l. 122).
pub const FIREWORK_RISE_DRAG: f32 = 1.15;

/// Dimensions (`EntityType.ARROW` : 0.5 × 0.5 ; `EntityType.SNOWBALL`/`EGG` :
/// 0.25 × 0.25).
pub const ARROW_WIDTH: f32 = 0.5;
pub const ARROW_HEIGHT: f32 = 0.5;
pub const THROWABLE_WIDTH: f32 = 0.25;
pub const THROWABLE_HEIGHT: f32 = 0.25;

/// Distance de désépawn hors portée (blocs) : les projectiles des chunks
/// déchargés sont retirés (même seuil que les mobs, `spawn::DESPAWN_DISTANCE`).
pub const PROJECTILE_DESPAWN_DISTANCE: f32 = crate::entity::spawn::DESPAWN_DISTANCE;

/// `AbstractArrow.onHitEntity` / `onHitBlock` (l.371, 398) :
/// `1.2F / (random.nextFloat() * 0.2F + 0.9F)`. Le tirage consomme le PRNG
/// fourni (dans l'app, `App::rng` au lieu du `RandomSource` propre à l'entité,
/// écart documenté : même distribution, même plage `[1.0909, 1.3333]`).
pub fn arrow_impact_pitch(rng: &mut u32) -> f32 {
    1.2 / (crate::entity::rand01(rng) * 0.2 + 0.9)
}

// ── Types ────────────────────────────────────────────────────────────────────

/// Espèce du projectile (dimensions, gravité, traînée, ramassage).
///
/// Les flèches (`Arrow`, `SpectralArrow`) suivent `AbstractArrow` et se
/// plantent ; les autres sont des `ThrowableProjectile` retirés au premier
/// impact. Le rendu de chaque espèce vit dans `render::entity::projectile`
/// (`ArrowRenderer`, `SpectralArrowRenderer`, `ThrownItemRenderer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectileKind {
    /// `EntityType.ARROW` (`Arrow.java`) — seule espèce ramassable.
    Arrow,
    /// `EntityType.TRIDENT` (`ThrownTrident.java`) : mêmes dimensions que la
    /// flèche, dégâts fixes 8, retour Loyalty, Channeling, inertie d'eau 0.99 et
    /// ramassage rendant **le trident** (`getPickupItem`).
    Trident,
    /// `EntityType.SPECTRAL_ARROW` (`SpectralArrow.java`) : mêmes dimensions
    /// et physique que la flèche, texture `spectral_arrow.png`.
    SpectralArrow,
    /// `EntityType.SNOWBALL` (`Snowball.java`).
    Snowball,
    /// `EntityType.EGG` (`ThrownEgg.java`).
    Egg,
    /// `EntityType.ENDER_PEARL` (`ThrownEnderpearl.java`) : événement
    /// d'impact publié pour l'app (téléportation, 5 dégâts de chute, 5 %
    /// Endermite) ; rendu `ThrownItemRenderer`.
    EnderPearl,
    /// `EntityType.POTION` (`ThrownPotion.java`) : potion jetable ou
    /// persistante, zone 4, eau, instantanés et nuage (`AreaEffectCloud`) —
    /// cf. [`PotionContents`] et [`PotionImpact`].
    Potion,
    /// `EntityType.EXPERIENCE_BOTTLE` (`ThrownExperienceBottle.java`) :
    /// gravité 0.07, événement d'impact publié pour l'app (orbes 3..=11,
    /// événement sonore 2002).
    ExperienceBottle,
    /// `EntityType.EYE_OF_ENDER` (`EyeOfEnder.java`) : vol guidé vers le
    /// stronghold (12 blocs dans sa direction, +8 vertical), sans collision,
    /// 80 ticks puis son de mort et œil relâché 4/5 du temps.
    EyeOfEnder,
    /// `EntityType.EVOKER_FANGS` (`EvokerFangs.java`) : entité statique à
    /// armement (0..=warmup), impact magique 6 puis retrait ; rendu par
    /// `render::entity::projectile` (`EvokerFangsRenderer` + `EvokerFangsModel`,
    /// animation des mâchoires et réduction `f1` en fin de vie).
    EvokerFangs,
    /// `EntityType.FIREBALL` (ghast) : `ThrownItemRenderer` d'échelle 3.0,
    /// icône `fire_charge`, plein bright (`EntityRenderers.java:123-125`).
    Fireball,
    /// `EntityType.SMALL_FIREBALL` (blaze) : `ThrownItemRenderer` d'échelle
    /// 0.75, icône `fire_charge` (`EntityRenderers.java:198-200`).
    SmallFireball,
    /// `EntityType.DRAGON_FIREBALL` (`DragonFireballRenderer.java`).
    DragonFireball,
    /// `EntityType.SHULKER_BULLET` (`ShulkerBulletRenderer.java`).
    ShulkerBullet,
    /// `EntityType.WITHER_SKULL` (`WitherSkullRenderer.java`, texture normale).
    WitherSkull,
    /// `WitherSkull.isDangerous()` : texture `wither_invulnerable.png`.
    WitherSkullDangerous,
    /// `EntityType.LLAMA_SPIT` (`LlamaSpitRenderer.java`).
    LlamaSpit,
    /// `EntityType.FIREWORK_ROCKET` (`FireworkRocketEntity`) : fusée posée au
    /// sol (`useOn`, `shotAtAngle = false`, élan +0.04/tick), tirée à
    /// l'arbalète (`shotAtAngle = true`) ou attachée à une élytre. Durée
    /// `10 × (1 + Flight) + rand(6) + rand(7)`, puis explosion
    /// `5 + 2 × Explosions.size()` (`Fireworks` de l'item, porté par
    /// [`Self::fireworks`]).
    FireworkRocket,
}

impl ProjectileKind {
    /// Vrai pour les flèches (`AbstractArrow` : plantage, dégâts, ramassage).
    pub fn is_arrow(self) -> bool {
        matches!(self, Self::Arrow | Self::SpectralArrow | Self::Trident)
    }

    /// Nom d'entité Vanilla (`EntityType.getKey().getPath()`), pour les
    /// instantanés d'advancement (`target_hit`) et le tag
    /// `#minecraft:impact_projectiles`.
    pub fn vanilla_name(self) -> &'static str {
        match self {
            Self::Arrow => "arrow",
            Self::Trident => "trident",
            Self::SpectralArrow => "spectral_arrow",
            Self::Snowball => "snowball",
            Self::Egg => "egg",
            Self::EnderPearl => "ender_pearl",
            Self::Potion => "potion",
            Self::ExperienceBottle => "experience_bottle",
            Self::EyeOfEnder => "eye_of_ender",
            Self::EvokerFangs => "evoker_fangs",
            Self::Fireball => "fireball",
            Self::SmallFireball => "small_fireball",
            Self::DragonFireball => "dragon_fireball",
            Self::ShulkerBullet => "shulker_bullet",
            Self::WitherSkull | Self::WitherSkullDangerous => "wither_skull",
            Self::LlamaSpit => "llama_spit",
            Self::FireworkRocket => "firework_rocket",
        }
    }

    /// `EntityTypeTags.IMPACT_PROJECTILES` (1.20.1) : `arrow`, `spectral_arrow`,
    /// `snowball`, `fireball`, `small_fireball`, `egg`, `trident`,
    /// `dragon_fireball`, `wither_skull`.
    pub fn is_impact_projectile(self) -> bool {
        matches!(
            self,
            Self::Arrow
                | Self::SpectralArrow
                | Self::Snowball
                | Self::Fireball
                | Self::SmallFireball
                | Self::Egg
                | Self::Trident
                | Self::DragonFireball
                | Self::WitherSkull
                | Self::WitherSkullDangerous
        )
    }

    pub fn width(self) -> f32 {
        if self == Self::EvokerFangs {
            0.5
        } else if self.is_arrow() {
            ARROW_WIDTH
        } else if matches!(self, Self::SmallFireball | Self::ShulkerBullet) {
            0.3125
        } else if matches!(self, Self::Fireball | Self::DragonFireball) {
            1.0
        } else {
            THROWABLE_WIDTH
        }
    }

    pub fn height(self) -> f32 {
        if self == Self::EvokerFangs {
            0.8
        } else if self.is_arrow() {
            ARROW_HEIGHT
        } else if matches!(self, Self::SmallFireball | Self::ShulkerBullet) {
            0.3125
        } else if matches!(self, Self::Fireball | Self::DragonFireball) {
            1.0
        } else {
            THROWABLE_HEIGHT
        }
    }

    /// Gravité par tick (`AbstractArrow` 0.05, `ThrowableProjectile` 0.03 ;
    /// `ThrownPotion` 0.05 ; `ThrownExperienceBottle` 0.07 ; `LlamaSpit` 0.06).
    /// `FireworkRocket` et `ShulkerBullet` (guidé, repli 0.04 dans
    /// `tick_shulker_bullet`) n'utilisent pas la gravité générique.
    pub fn gravity(self) -> f32 {
        if matches!(self, Self::FireworkRocket | Self::ShulkerBullet) {
            0.0
        } else if self == Self::Potion {
            // `ThrownPotion.getGravity()` = 0.05F (pas 0.03 des lancés).
            0.05
        } else if self == Self::ExperienceBottle {
            // `ThrownExperienceBottle.getGravity()` = 0.07F.
            0.07
        } else if self == Self::LlamaSpit {
            // `LlamaSpit.tick` l. 43 : `f1 = 0.06F` (pas 0.03 des lancés).
            LLAMA_SPIT_GRAVITY
        } else if self.is_arrow() {
            ARROW_GRAVITY
        } else {
            THROWABLE_GRAVITY
        }
    }

    /// Traînée par tick (0.99 pour toutes).
    pub fn drag(self) -> f32 {
        if self == Self::FireworkRocket {
            1.0
        } else if self == Self::LlamaSpit {
            LLAMA_SPIT_DRAG
        } else if self.is_arrow() {
            ARROW_DRAG
        } else {
            THROWABLE_DRAG
        }
    }

    /// Traînée dans l'eau (flèche 0.6, trident 0.99, lancés 0.8).
    pub fn water_inertia(self) -> f32 {
        if self == Self::Trident {
            TRIDENT_WATER_INERTIA
        } else if self.is_arrow() {
            ARROW_WATER_INERTIA
        } else {
            THROWABLE_WATER_INERTIA
        }
    }
}

/// Tireur du projectile (`Projectile.getOwner`) : décide qui peut être touché
/// et qui peut ramasser. Une flèche de joueur touche les mobs ; un projectile
/// de mob touche le joueur **et** les autres mobs (Vanilla
/// `Projectile.canHitEntity` n'exclut que le tireur, représenté par
/// `owner_index`/`owner_pos`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectileOwner {
    Player,
    Mob,
}

/// Axe cardinal (`Direction.Axis`) — paramètre et résultat de
/// `ShulkerBullet.selectNextMoveDirection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectionAxis {
    X,
    Y,
    Z,
}

/// Ramassage (`AbstractArrow.Pickup`, AbstractArrow.java:598-609) :
/// `setOwner` (l. 468-474) → ALLOWED pour un joueur survie, CREATIVE_ONLY pour
/// un joueur créatif (`Abilities.instabuild`), DISALLOWED pour les mobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pickup {
    Disallowed,
    Allowed,
    CreativeOnly,
}

/// Résultat d'un tick de projectile (côté app : ponte des œufs, statistiques).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickOutcome {
    /// Rien à signaler (vol ou flèche plantée).
    None,
    /// Impact ce tick (bloc ou entité) : flèche plantée, lancé retiré.
    Hit,
    /// Fin de vie en sol (`life` ≥ 1200) : retiré.
    Expired,
}

/// Particule de projectile prête à être injectée dans le `ParticleSystem`
/// (position/vitesse finales, sans jitter client).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectileParticleKind {
    /// `ParticleTypes.SPIT` (`SpitParticle`).
    Spit,
    /// `ParticleTypes.CRIT` (`CritParticle`).
    Crit,
    /// `ParticleTypes.BUBBLE` (`BubbleParticle`).
    Bubble,
    /// `ParticleTypes.END_ROD` (`EndRodParticle`).
    EndRod,
    /// `ParticleTypes.EXPLOSION` (`HugeExplosionParticle`).
    Explosion,
}

/// Particule émise par un projectile (file drainée par l'app).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileParticle {
    pub kind: ProjectileParticleKind,
    pub position: Vector3<f32>,
    pub velocity: Vector3<f32>,
}

/// Explosion d'une fusée (`FireworkRocketEntity.explode` /
/// `handleEntityEvent(17)`) publiée pour l'app : dégâts, particules et sons.
///
/// `strength` est `f = 5 + 2 × Explosions.size()` (0 sans explosion) ;
/// `motion` est le vecteur vitesse de la fusée au moment de l'explosion
/// (`Starter` : `xd/yd/zd`). `fireworks` est `None` quand la fusée n'a pas de
/// liste `Explosions` (l'événement 17 produit alors des `POOF`).
#[derive(Clone, Debug, PartialEq)]
pub struct FireworkExplosionEvent {
    pub center: Vector3<f32>,
    pub motion: Vector3<f32>,
    pub strength: f32,
    pub attached_to_player: bool,
    pub fireworks: Option<Fireworks>,
}

impl FireworkExplosionEvent {
    /// `hasExplosion` (`Explosions` non vide).
    pub fn has_explosion(&self) -> bool {
        self.fireworks
            .as_ref()
            .is_some_and(Fireworks::has_explosion)
    }

    /// `dealExplosionDamage` : `f × sqrt((5 − distance) / 5)` pour une entité
    /// visible dans le rayon de 5 blocs.
    pub fn damage_at(&self, distance: f32) -> f32 {
        if self.strength <= 0.0 || distance > FIREWORK_EXPLOSION_RADIUS {
            return 0.0;
        }
        self.strength
            * ((FIREWORK_EXPLOSION_RADIUS - distance) / FIREWORK_EXPLOSION_RADIUS).sqrt()
    }
}

/// Explosion d'une `LargeFireball` (`LargeFireball.onHit` : `level.explode` de
/// puissance `explosionPower`), consommée par l'app.
#[derive(Clone, Debug, PartialEq)]
pub struct FireballExplosionEvent {
    pub position: Vector3<f32>,
    pub power: i32,
    /// `Explosion.getIndirectSourceEntity()` : `Projectile.getOwner()` du
    /// lanceur (mob → `TntOwner::Mob(kind)`, joueur) pour propager la source
    /// aux TNT détruits (`TntBlock.wasExploded`).
    pub owner: Option<crate::world::block_entity::tnt::TntOwner>,
}

/// Fin de vie d'un œil de l'Ender (`EyeOfEnder.tick` quand `life > 80`).
#[derive(Clone, Debug, PartialEq)]
pub struct EyeOfEnderDeath {
    pub position: Vector3<f32>,
    /// `surviveAfterDeath` : 4 chances sur 5 (`nextInt(5) > 0`).
    pub survive: bool,
    /// Métadonnées de la pile d'origine (`setItem` : pile non vide si tag).
    pub meta: Option<crate::minecraft_data::ItemMeta>,
}

/// Contenu d'une potion portée par un item (`PotionUtils`, 1.20.1).
///
/// Le tag de la pile est lu par `ItemMeta` ; cette structure ne conserve que
/// ce que l'impact utilise : potion de base, effets personnalisés, couleur
/// forcée et forme persistante.
#[derive(Clone, Debug, PartialEq)]
pub struct PotionContents {
    /// Identifiant court (`water`, `swiftness`, `long_swiftness`…). Vide =
    /// `Potions.EMPTY`.
    pub potion: String,
    pub custom_effects: Vec<PotionEffectInstance>,
    pub custom_color: Option<i32>,
    /// `Items.LINGERING_POTION` (`ThrownPotion.isLingering`).
    pub lingering: bool,
}

impl PotionContents {
    /// `PotionUtils.getAllEffects(potion, customEffects)` (l.35-40).
    pub fn effects(&self) -> Vec<PotionEffectInstance> {
        let mut effects = potion_base_effects(&self.potion).unwrap_or_default();
        effects.extend(self.custom_effects.iter().cloned());
        effects
    }

    /// `potion == Potions.WATER && list.isEmpty()` (ThrownPotion l.66/88).
    pub fn is_water(&self) -> bool {
        self.potion == "water" && self.effects().is_empty()
    }

    /// `PotionUtils.getColor(ItemStack)` : `CustomPotionColor`, sinon
    /// `EMPTY_COLOR` pour une potion vide, sinon moyenne des effets.
    pub fn color(&self) -> u32 {
        if let Some(color) = self.custom_color {
            return (color as u32) & 0x00FF_FFFF;
        }
        if potion_is_empty(Some(&self.potion)) {
            return crate::minecraft_data::EMPTY_POTION_COLOR as u32;
        }
        potion_effects_color(&self.effects()) as u32 & 0x00FF_FFFF
    }

    /// `Potion.hasInstantEffects()` : la potion **de base** contient un effet
    /// instantané (choix de l'événement 2007, `ThrownPotion.onHit` l.99).
    pub fn has_instant_effects(&self) -> bool {
        potion_base_effects(&self.potion)
            .unwrap_or_default()
            .iter()
            .any(PotionEffectInstance::is_instant)
    }
}

/// Événement d'impact d'une potion, consommé par l'app : application au joueur,
/// extinction des feux et effets visuels/sonores.
#[derive(Clone, Debug, PartialEq)]
pub struct PotionImpact {
    /// Position de l'impact (`blockPosition()` pour l'événement de niveau).
    pub position: Vector3<f32>,
    /// Bloc touché et normale de la face (extinction des feux).
    pub block: Option<((i32, i32, i32), (i32, i32, i32))>,
    /// Couleur de `PotionUtils.getColor` (particules et événement 2002/2007).
    pub color: u32,
    /// `potion.hasInstantEffects()` (événement 2007).
    pub instant_event: bool,
    /// Potion d'eau sans effet.
    pub water: bool,
    /// Potion persistante : un `AreaEffectCloud` a été créé.
    pub lingering: bool,
    /// Effets normaux retenus pour le joueur (durée déjà réduite par `d1`).
    pub player_effects: Vec<PotionEffectInstance>,
    /// Dégâts instantanés (magie) au joueur.
    pub player_damage: f32,
    /// Soin instantané au joueur.
    pub player_heal: f32,
    /// `applyWater` : le joueur brûlait et est dans le rayon.
    pub player_extinguish: bool,
}

/// Effets d'impact d'une flèche (trempée ou spectrale) sur le joueur : les
/// mobs sont traités directement dans [`Projectile::on_hit_entity`], le
/// joueur via cet événement consommé par l'app après le tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArrowHitEffects {
    /// Effets à durée déjà mis à l'échelle (`/8` pour la potion de base,
    /// durée pleine pour `CustomPotionEffects`).
    pub effects: Vec<ActiveEffect>,
    /// Dégâts instantanés (`instant_damage`, magie).
    pub damage: f32,
    /// Soin instantané (`instant_health`).
    pub heal: f32,
    /// Niveau de Saturation instantanée (`amplifier + 1`), 0 si absent.
    pub saturation: i32,
}

/// Impact d'un projectile sur un bloc (`Projectile.onHitBlock`), rayonné à
/// l'application après le tick : `TntBlock.onProjectileHit`,
/// `CampfireBlock.onProjectileHit` et les autres `BlockBehaviour.onProjectileHit`
/// (`world::projectile_hit`) testent `projectile.isOnFire()`,
/// `projectile.mayInteract(level, blockPos)`, la position d'impact et les
/// attributs du projectile (`AbstractArrow`, `ThrownTrident` Channeling).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileBlockHit {
    /// `BlockHitResult.getBlockPos()`.
    pub pos: (i32, i32, i32),
    /// `BlockHitResult.getDirection().getNormal()`.
    pub normal: (i32, i32, i32),
    /// Face touchée (`BlockHitResult.getDirection()`).
    pub face: Face,
    /// Position exacte de l'impact (`BlockHitResult.getLocation()`).
    pub hit_point: [f32; 3],
    /// `Projectile.isOnFire()` au moment de l'impact.
    pub on_fire: bool,
    /// Vitesse (`getDeltaMovement().length()`) au moment de l'impact :
    /// `PointedDripstoneBlock.onProjectileHit` exige `> 0.6` pour un trident.
    pub speed: f32,
    /// Espèce du projectile (prédicats `instanceof AbstractArrow`/`ThrownTrident`,
    /// tag `#minecraft:impact_projectiles`).
    pub kind: ProjectileKind,
    /// `ThrownTrident.isChanneling()` (`LightningRodBlock.onProjectileHit`).
    pub channeling: bool,
}

/// Un projectile (flèche, œuf, boule de neige).
#[derive(Clone, Debug)]
pub struct Projectile {
    pub kind: ProjectileKind,
    pub owner: ProjectileOwner,
    pub pickup: Pickup,
    /// Centre de la base de l'AABB (position Vanilla de l'entité).
    pub position: Vector3<f32>,
    /// `Entity.xo/yo/zo` : position au tick précédent (rendu interpolé).
    pub prev_position: Vector3<f32>,
    /// Vélocité en blocs/tick.
    pub velocity: Vector3<f32>,
    /// Lacet Vanilla (0 = +Z, 90 = −X) — suit la vitesse (`updateRotation`).
    pub yaw: f32,
    /// `Entity.yRotO` : lacet au tick précédent.
    pub prev_yaw: f32,
    /// Tangage Vanilla `XRot` = `atan2(vitesse.y, horizontale)` (positif en
    /// montée) — suit la vitesse (`AbstractArrow.java:221`).
    pub pitch: f32,
    /// `Entity.xRotO` : tangage au tick précédent.
    pub prev_pitch: f32,
    /// Position du tireur au tir (recul `LivingEntity.knockback`).
    pub owner_pos: Vector3<f32>,
    /// Index du mob tireur dans la slice `mobs` (`Some` pour une boule de
    /// neige de golem de neige) : permet d'exclure le tireur et de toucher
    /// les autres mobs (`Projectile.canHitEntity`).
    pub owner_index: Option<usize>,
    /// Espèce du tireur quand `owner == ProjectileOwner::Mob` et qu'elle est
    /// connue (`EntityType` du `Mob` tireur) — pour transmettre le
    /// propriétaire lors d'un amorçage de TNT par projectile
    /// (`TntBlock.onProjectileHit` → `PrimedTnt.owner ∈ LivingEntity`).
    pub owner_kind: Option<MobKind>,
    /// Plantée (`AbstractArrow.inGround`).
    pub in_ground: bool,
    /// Ticks passés plantée (`inGroundTime`, l. 164).
    pub in_ground_time: i32,
    /// Secousse d'impact restante (`shakeTime`, l. 400).
    pub shake_time: i32,
    /// Ticks de vie en sol (`life`, l. 60/266) — 0 en vol.
    pub life: i32,
    /// Dégâts de base (`baseDamage`, défaut 2.0 ; `setEnchantmentEffectsFromEntity`).
    pub base_damage: f32,
    /// Niveau de recul Punch (`knockback`, défaut 0).
    pub knockback: i32,
    /// `Entity.remainingFireTicks` : ticks de feu restants (Flame →
    /// `setSecondsOnFire(100)` = 2000 ticks sur la flèche).
    pub fire_ticks: i32,
    /// `AbstractArrow.getPierceLevel` : nombre d'entités supplémentaires
    /// traversées (0 = s'arrête au premier impact ; arbalète : Piercing).
    pub pierce_level: i32,
    /// Entités déjà traversées (`piercingIgnoreEntityIds`, index dans `mobs`).
    /// Écart : Vanilla stocke des IDs d'entité stables, le moteur des index
    /// de la slice `mobs` (cf. en-tête).
    pierced_mobs: Vec<usize>,
    /// Équivalent de `piercingIgnoreEntityIds` pour la cible joueur unique :
    /// une flèche de mob avec `pierce_level > 0` ne touche le joueur qu'une
    /// fois et continue son vol (`AbstractArrow.onHitEntity` l. 372).
    pierced_player: bool,
    /// Flèche critique (arc tendu à fond, BowItem.java:41-43).
    pub crit: bool,
    /// Ticks écoulés (information ; la flèche ne désépawn pas en vol).
    pub age: i32,
    /// État du dernier bloc d'impact (`lastState`, l. 55) — la flèche retombe
    /// si ce bloc disparaît (`shouldFall`, l. 246-255).
    pub last_block_state: Option<u16>,
    /// PRNG propre au projectile (dispersion, critique, chute).
    pub rng: u32,
    /// `ThrownTrident.ID_LOYALTY` : niveau Loyalty (0 = pas de retour).
    pub loyalty: i32,
    /// Niveau Impaling (dégâts +2.5/niveau contre les créatures aquatiques).
    pub impaling: i32,
    /// `ThrownTrident.isChanneling` : éclair à l'impact pendant l'orage.
    pub channeling: bool,
    /// `ThrownTrident.dealtDamage` : plus d'impact d'entité, retour autorisé.
    pub dealt_damage: bool,
    /// `ThrownTrident.setNoPhysics(true)` : le retour traverse les blocs.
    pub no_physics: bool,
    /// Pile rendue au ramassage (`getPickupItem`) pour un trident.
    pub trident_item_id: u16,
    /// `clientSideReturnTridentTickCount` (compteur de retour, information).
    pub return_ticks: i32,
    /// `FireworkRocketEntity.lifetime` (fusée d'arbalète).
    pub lifetime: i32,
    /// `FireworkRocketEntity.DATA_ID_FIREWORKS_ITEM` : tag `Fireworks` de la
    /// pile (None = pile sans tag, `Flight` 0).
    pub fireworks: Option<Fireworks>,
    /// `DATA_SHOT_AT_ANGLE` : tirée par une arbalète (pas d'élan vertical).
    pub shot_at_angle: bool,
    /// `AbstractArrow.shotFromCrossbow` : flèche tirée par une arbalète
    /// (`CrossbowItem.getArrow`) — remise à faux au plantage dans un bloc,
    /// `AbstractArrow.onHitBlock` l. 404 ; sert au critère
    /// `killed_by_crossbow` et au son d'impact `item.crossbow.hit`.
    pub shot_from_crossbow: bool,
    /// `piercedAndKilledEntities` : index des mobs tués par cette flèche
    /// perceuse (cumulés jusqu'au plantage/rebond, `resetPiercedEntities`).
    crossbow_killed_mobs: Vec<usize>,
    /// Événements `KILLED_BY_CROSSBOW` en attente (index de mobs tués,
    /// instantané cumulé comme `piercedAndKilledEntities`).
    pending_crossbow_kill_events: Vec<Vec<usize>>,
    /// `isAttachedToEntity` : fusée d'élytre (suit le joueur, pas de rendu).
    pub attached_to_player: bool,
    /// Son de lancement dû ce tick (`life == 0`, `FIREWORK_ROCKET_LAUNCH`).
    pub launch_sound_due: bool,
    /// Explosion produite, à consommer par l'app.
    explosion: Option<FireworkExplosionEvent>,
    /// Contenu de potion (`ThrownPotion.getItem`), `None` pour les autres
    /// projectiles.
    pub potion: Option<PotionContents>,
    /// Flèche trempée (`Arrow.setEffectsFromItem`) : potion de base et effets
    /// personnalisés (`Some` même vide si la flèche vient d'un item
    /// `tipped_arrow`, pour le ramassage).
    pub arrow_potion: Option<PotionContents>,
    /// `SpectralArrow.duration` : durée de Glowing (200 ticks par défaut).
    pub spectral_duration: i32,
    /// Effets à appliquer au joueur au prochain tick (flèche trempée/spectrale).
    player_arrow_effects: Option<ArrowHitEffects>,
    /// Position d'impact d'une perle de l'Ender à traiter par l'app
    /// (téléportation du lanceur, dégâts de chute 5,0).
    ender_pearl_hit: Option<Vector3<f32>>,
    /// Position d'impact d'une bouteille d'expérience (orbes 3..=11).
    experience_bottle_hit: Option<Vector3<f32>>,
    /// Impact de potion produit, à consommer par l'app.
    potion_impact: Option<PotionImpact>,
    /// Impact bloc du tick (`Projectile.onHitBlock`), à consommer par l'app.
    block_hit: Option<ProjectileBlockHit>,
    /// `EvokerFangs.warmupDelayTicks` (décompte avant l'impact).
    pub warmup: i32,
    /// `EvokerFangs.sentSpikeEvent` (son + particules envoyés une fois).
    pub fang_spike_sent: bool,
    /// Son à jouer par l'app ce tick (`entity.evoker_fangs.attack`).
    pending_sound: Option<&'static str>,
    /// `EyeOfEnder.tx/ty/tz` : cible de visée (doubles Vanilla).
    pub eye_target: Vector3<f64>,
    /// `EyeOfEnder.surviveAfterDeath` : vrai 4 fois sur 5.
    eye_survive: bool,
    /// `EyeOfEnder.DATA_ITEM_STACK` (métadonnées de la pile si taguée).
    eye_item_meta: Option<crate::minecraft_data::ItemMeta>,
    /// Mort de l'œil de l'Ender, consommée par l'app.
    eye_death: Option<EyeOfEnderDeath>,
    /// `AbstractHurtingProjectile.xPower/yPower/zPower` : accélération
    /// constante par tick (`direction normalisée × 0.1`).
    pub fireball_power: Vector3<f32>,
    /// `LargeFireball.explosionPower` (1 pour le Ghast).
    pub explosion_power: i32,
    /// Explosion produite ce tick par une `LargeFireball`.
    fireball_explosion: Option<FireballExplosionEvent>,
    /// Bloc à enflammer ce tick (impact de `SmallFireball` sur un bloc) :
    /// `(bloc touché, normale de la face)`.
    fireball_block_fire: Option<((i32, i32, i32), (i32, i32, i32))>,
    /// `ShulkerBullet.currentMoveDirection` (face cardinale de vol, `None`
    /// quand la cible est à moins de 2 blocs ou que la re-sélection échoue).
    pub shulker_move_direction: Option<Face>,
    /// `ShulkerBullet.flightSteps` : ticks avant la prochaine re-sélection
    /// (`10 + nextInt(5) × 10`, soit 10..=50).
    pub flight_steps: i32,
    /// `ShulkerBullet.targetDeltaX/Y/Z` : vitesse cible du guidage par
    /// segments (module 0.15 après sélection, ×1.025 par tick, bornée ±1).
    pub target_delta: Vector3<f32>,
    /// `ShulkerBullet.finalTarget` quand la cible est un **mob** du moteur
    /// (uid stable de `Mob::uid`) ; `None` = cible joueur (le joueur unique
    /// n'a pas d'uid). Permet au projectile de suivre un mob comme Vanilla.
    pub shulker_target_uid: Option<u64>,
    /// `ShulkerBullet.destroy()` a émis `GameEvent.ENTITY_DAMAGE` (consommé
    /// une fois par l'app).
    shulker_destroyed: bool,
    /// Particules à injecter dans le `ParticleSystem` par l'app.
    pending_particles: Vec<ProjectileParticle>,
    /// Flux visuel séparé pour les dispersions gaussiennes des paquets
    /// (`ClientPacketListener.handleParticleEvent`) : ne touche jamais au
    /// PRNG de jeu `rng`.
    fx_rng: u32,
    removed: bool,
}

impl Projectile {
    fn new(kind: ProjectileKind, owner: ProjectileOwner, rng: &mut u32) -> Self {
        // Graine d'entité : dérivée du PRNG appelant (jamais 0).
        let seed = ((rand01(rng) * (u32::MAX as f64) as f32) as u32) | 1;
        Self {
            kind,
            owner,
            pickup: Pickup::Disallowed,
            position: Vector3::new(0.0, 0.0, 0.0),
            prev_position: Vector3::new(0.0, 0.0, 0.0),
            velocity: Vector3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            prev_yaw: 0.0,
            pitch: 0.0,
            prev_pitch: 0.0,
            owner_pos: Vector3::new(0.0, 0.0, 0.0),
            owner_index: None,
            owner_kind: None,
            in_ground: false,
            in_ground_time: 0,
            shake_time: 0,
            life: 0,
            base_damage: ARROW_BASE_DAMAGE,
            knockback: 0,
            fire_ticks: 0,
            pierce_level: 0,
            pierced_mobs: Vec::new(),
            pierced_player: false,
            crit: false,
            age: 0,
            last_block_state: None,
            rng: seed,
            loyalty: 0,
            impaling: 0,
            channeling: false,
            dealt_damage: false,
            no_physics: false,
            trident_item_id: 0,
            return_ticks: 0,
            lifetime: 0,
            fireworks: None,
            shot_at_angle: false,
            shot_from_crossbow: false,
            crossbow_killed_mobs: Vec::new(),
            pending_crossbow_kill_events: Vec::new(),
            attached_to_player: false,
            launch_sound_due: false,
            explosion: None,
            potion: None,
            arrow_potion: None,
            spectral_duration: SPECTRAL_ARROW_GLOWING_DURATION,
            player_arrow_effects: None,
            ender_pearl_hit: None,
            experience_bottle_hit: None,
            potion_impact: None,
            block_hit: None,
            warmup: 0,
            fang_spike_sent: false,
            pending_sound: None,
            eye_target: Vector3::new(0.0, 0.0, 0.0),
            eye_survive: false,
            eye_item_meta: None,
            eye_death: None,
            fireball_power: Vector3::new(0.0, 0.0, 0.0),
            explosion_power: 0,
            fireball_explosion: None,
            fireball_block_fire: None,
            shulker_move_direction: None,
            flight_steps: 0,
            target_delta: Vector3::new(0.0, 0.0, 0.0),
            shulker_target_uid: None,
            shulker_destroyed: false,
            pending_particles: Vec::new(),
            fx_rng: if seed == 0 { 0x9E37_79B9 } else { seed ^ 0x85EB_CA6B },
            removed: false,
        }
    }

    /// Drains les particules de projectile accumulées depuis le dernier appel.
    pub fn take_particles(&mut self) -> Vec<ProjectileParticle> {
        std::mem::take(&mut self.pending_particles)
    }

    fn push_particle(
        &mut self,
        kind: ProjectileParticleKind,
        position: Vector3<f32>,
        velocity: Vector3<f32>,
    ) {
        self.pending_particles.push(ProjectileParticle {
            kind,
            position,
            velocity,
        });
    }

    /// `ServerLevel.sendParticles` + `ClientPacketListener.handleParticleEvent` :
    /// `count == 0` → une particule à la position exacte avec la vitesse
    /// `maxSpeed × (xDist, yDist, zDist)` ; `count > 0` → pour chaque particule
    /// 3 gaussiennes d'offset puis 3 gaussiennes de vitesse. Ce sont les
    /// vitesses brutes du paquet (avant les facteurs propres aux constructeurs
    /// `CritParticle`/`BubbleParticle`).
    #[allow(clippy::too_many_arguments)]
    fn send_particle_packet(
        &mut self,
        kind: ProjectileParticleKind,
        x: f32,
        y: f32,
        z: f32,
        count: i32,
        x_dist: f32,
        y_dist: f32,
        z_dist: f32,
        max_speed: f32,
    ) {
        if count <= 0 {
            self.push_particle(
                kind,
                Vector3::new(x, y, z),
                Vector3::new(
                    max_speed * x_dist,
                    max_speed * y_dist,
                    max_speed * z_dist,
                ),
            );
            return;
        }
        for _ in 0..count {
            let dx = crate::entity::next_gaussian(&mut self.fx_rng) * x_dist;
            let dy = crate::entity::next_gaussian(&mut self.fx_rng) * y_dist;
            let dz = crate::entity::next_gaussian(&mut self.fx_rng) * z_dist;
            let vx = crate::entity::next_gaussian(&mut self.fx_rng) * max_speed;
            let vy = crate::entity::next_gaussian(&mut self.fx_rng) * max_speed;
            let vz = crate::entity::next_gaussian(&mut self.fx_rng) * max_speed;
            self.push_particle(
                kind,
                Vector3::new(x + dx, y + dy, z + dz),
                Vector3::new(vx, vy, vz),
            );
        }
    }

    // ── Constructeurs (Vanilla) ─────────────────────────────────────────────

    /// Flèche d'un joueur — `BowItem.releaseUsing` (BowItem.java:24-81) :
    /// position `getEyeY() - 0.1` (`AbstractArrow` l. 78-85),
    /// `shootFromRotation(player, pitch, yaw, 0, power × 3, 1.0)`, critique si
    /// `power == 1.0`, ramassage ALLOWED (CREATIVE_ONLY en créatif), puis la
    /// vélocité du tireur est héritée (`Projectile.shootFromRotation` l. 131-132).
    pub fn arrow_from_player(
        eye: Point3<f32>,
        dir: Vector3<f32>,
        power: f32,
        creative: bool,
        shooter_velocity: Vector3<f32>,
        shooter_on_ground: bool,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::Arrow, ProjectileOwner::Player, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.1, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y - PLAYER_EYE_HEIGHT, eye.z);
        p.pickup = if creative {
            Pickup::CreativeOnly
        } else {
            Pickup::Allowed
        };
        p.shoot_dir(dir, power * 3.0, 1.0, rng);
        if power >= 1.0 {
            p.crit = true; // BowItem.java:41-43 (`f == 1.0F`)
        }
        p.inherit_shooter_velocity(shooter_velocity, shooter_on_ground);
        p
    }

    /// Applique les enchantements de l'arc (`BowItem.releaseUsing`,
    /// BowItem.java:45-58) : Puissance (baseDamage += niveau × 0.5 + 0.5 si
    /// niveau > 0), Punch (`knockback = niveau`), Flamme (`setSecondsOnFire(100)`
    /// = 2000 ticks sur la flèche). Infini n'agit que sur la consommation et le
    /// ramassage (gérés par l'appelant).
    pub fn apply_bow_enchantments(
        &mut self,
        power_level: i32,
        punch_level: i32,
        flame_level: i32,
    ) {
        if power_level > 0 {
            self.base_damage = power_damage(self.base_damage, power_level);
        }
        if punch_level > 0 {
            self.knockback = punch_level;
        }
        let fire = flame_arrow_fire_ticks(flame_level);
        if self.fire_ticks < fire {
            self.fire_ticks = fire;
        }
    }

    /// `Entity.isOnFire` : ticks de feu restants > 0.
    pub fn is_on_fire(&self) -> bool {
        self.fire_ticks > 0
    }

    /// Applique la pile de flèche tirée (`ArrowItem.createArrow` /
    /// `SpectralArrowItem.createArrow` / `TippedArrowItem` :
    /// `Arrow.setEffectsFromItem`).
    ///
    /// `item_name` accepte le nom court (`arrow`, `tipped_arrow`,
    /// `spectral_arrow`) ou avec namespace (`minecraft:arrow`…). Point
    /// d'intégration prévu pour le distributeur (`dispenser.rs`), qui crée
    /// actuellement une flèche normale sans appeler cette méthode.
    pub fn apply_arrow_item(
        &mut self,
        item_name: &str,
        meta: Option<&crate::minecraft_data::ItemMeta>,
    ) {
        let item_name = item_name.strip_prefix("minecraft:").unwrap_or(item_name);
        match item_name {
            "spectral_arrow" => {
                self.kind = ProjectileKind::SpectralArrow;
                self.arrow_potion = None;
            }
            "tipped_arrow" => {
                self.kind = ProjectileKind::Arrow;
                let potion = meta.and_then(|m| m.potion.clone());
                let custom = meta
                    .map(|m| m.custom_potion_effects.clone())
                    .unwrap_or_default();
                let color = meta.and_then(|m| m.custom_potion_color);
                self.apply_tipped_arrow_contents(potion.as_deref(), &custom, color);
            }
            _ => {
                self.kind = ProjectileKind::Arrow;
                self.arrow_potion = None;
            }
        }
    }

    /// Variante directe (`ChargedProjectile` d'arbalète) : `Potion`,
    /// `CustomPotionEffects`, `CustomPotionColor` d'une flèche trempée.
    pub fn apply_tipped_arrow_contents(
        &mut self,
        potion: Option<&str>,
        custom_effects: &[PotionEffectInstance],
        custom_color: Option<i32>,
    ) {
        self.arrow_potion = Some(PotionContents {
            potion: potion.unwrap_or("").to_string(),
            custom_effects: custom_effects.to_vec(),
            custom_color,
            lingering: false,
        });
    }

    /// Effets d'impact d'une flèche trempée (`Arrow.doPostHurtEffects`) :
    /// potion de base avec durée `/8` (minimum 1), puis effets personnalisés
    /// à durée pleine.
    fn arrow_potion_effects(&self) -> Vec<PotionEffectInstance> {
        let Some(contents) = &self.arrow_potion else {
            return Vec::new();
        };
        let mut out: Vec<PotionEffectInstance> =
            potion_base_effects(&contents.potion).unwrap_or_default();
        for effect in &mut out {
            effect.duration = (effect.duration / TIPPED_ARROW_BASE_DURATION_DIVISOR).max(1);
        }
        out.extend(contents.custom_effects.iter().cloned());
        out
    }

    /// Effets de flèche en attente pour le joueur (consommés une fois par
    /// l'app après le tick).
    pub fn take_player_arrow_effects(&mut self) -> Option<ArrowHitEffects> {
        self.player_arrow_effects.take()
    }

    /// Impact d'une perle de l'Ender (consommé une fois par l'app).
    pub fn take_ender_pearl_hit(&mut self) -> Option<Vector3<f32>> {
        self.ender_pearl_hit.take()
    }

    /// Impact d'une bouteille d'expérience (consommé une fois par l'app).
    pub fn take_experience_bottle_hit(&mut self) -> Option<Vector3<f32>> {
        self.experience_bottle_hit.take()
    }

    /// Enregistre l'impact d'un lancé à effet (`ThrownEnderpearl.onHit`,
    /// `ThrownExperienceBottle.onHit`) à la position courante.
    fn record_throwable_hit(&mut self) {
        match self.kind {
            ProjectileKind::EnderPearl => self.ender_pearl_hit = Some(self.position),
            ProjectileKind::ExperienceBottle => {
                self.experience_bottle_hit = Some(self.position)
            }
            _ => {}
        }
    }

    /// `AbstractArrow.getPickupItem` / `Arrow.getPickupItem` /
    /// `SpectralArrow.getPickupItem` : item et NBT rendus au ramassage.
    /// `None` pour les projectiles non-flèches ou un trident.
    pub fn pickup_arrow_stack(
        &self,
    ) -> Option<(u16, Option<crate::minecraft_data::ItemMeta>)> {
        let id = |name: &str| -> Option<u16> {
            crate::minecraft_data::item_id_by_name(name).and_then(|id| u16::try_from(id).ok())
        };
        match self.kind {
            ProjectileKind::SpectralArrow => Some((id("spectral_arrow")?, None)),
            ProjectileKind::Arrow => {
                if let Some(contents) = &self.arrow_potion {
                    let empty_potion = potion_is_empty(Some(&contents.potion));
                    if !(empty_potion && contents.custom_effects.is_empty()) {
                        let mut meta = crate::minecraft_data::ItemMeta::default();
                        // `PotionUtils.setPotion(stack, Potions.EMPTY)` retire
                        // le tag `Potion` au lieu d'écrire un nom vide/inconnu.
                        meta.potion = if empty_potion {
                            None
                        } else {
                            Some(contents.potion.clone())
                        };
                        meta.custom_potion_effects = contents.custom_effects.clone();
                        meta.custom_potion_color = contents.custom_color;
                        return Some((id("tipped_arrow")?, Some(meta)));
                    }
                }
                Some((id("arrow")?, None))
            }
            _ => None,
        }
    }

    /// Trident lancé — `TridentItem.releaseUsing` (branche `j == 0`) :
    /// `new ThrownTrident(level, player, stack)`, `shootFromRotation(player,
    /// xRot, yRot, 0, 2.5, 1.0)`, ramassage CREATIVE_ONLY en créatif.
    ///
    /// `loyalty` / `impaling` / `channeling` viennent des enchantements du
    /// trident ; `item_id` est rendu au ramassage (`getPickupItem`).
    #[allow(clippy::too_many_arguments)]
    pub fn trident_from_player(
        eye: Point3<f32>,
        dir: Vector3<f32>,
        creative: bool,
        shooter_velocity: Vector3<f32>,
        shooter_on_ground: bool,
        loyalty: i32,
        impaling: i32,
        channeling: bool,
        item_id: u16,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::Trident, ProjectileOwner::Player, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.1, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y - PLAYER_EYE_HEIGHT, eye.z);
        p.pickup = if creative {
            Pickup::CreativeOnly
        } else {
            Pickup::Allowed
        };
        p.shoot_dir(dir, TRIDENT_SHOOT_POWER, 1.0, rng);
        p.inherit_shooter_velocity(shooter_velocity, shooter_on_ground);
        p.base_damage = TRIDENT_BASE_DAMAGE;
        p.loyalty = loyalty.max(0);
        p.impaling = impaling.max(0);
        p.channeling = channeling;
        p.trident_item_id = item_id;
        p
    }

    /// Trident lancé par un **noyé** — `Drowned.performRangedAttack`
    /// (Drowned.java:239-248) : `new ThrownTrident(level, this, trident)`
    /// (position `(x, eyeY − 0.1, z)`), `shoot(dx, target.getY(1/3) − y +
    /// horiz × 0.2, dz, 1.6, 14 − 4 × difficulté)`. Sans enchantement
    /// (`loyalty = 0`, `channeling = false`, `impaling = 0`), jamais ramassable
    /// (`Pickup::Disallowed`).
    pub fn trident_from_mob(
        shooter: &Mob,
        target: &PlayerPhysics,
        difficulty: i32,
        rng: &mut u32,
    ) -> Self {
        Self::trident_from_mob_at(
            shooter,
            Vector3::new(target.position.x, target.position.y, target.position.z),
            crate::physics::PLAYER_HEIGHT,
            difficulty,
            rng,
        )
    }

    /// Variante de [`Projectile::trident_from_mob`] pour une cible
    /// arbitraire (joueur ou mob ciblé par le `targetSelector`) :
    /// `Drowned.performRangedAttack` (Drowned.java:239-248) utilise
    /// `target.getY(1/3)` = `target_position.y + target_height / 3`.
    pub fn trident_from_mob_at(
        shooter: &Mob,
        target_position: Vector3<f32>,
        target_height: f32,
        difficulty: i32,
        rng: &mut u32,
    ) -> Self {
        let eye = shooter.eye_position();
        let mut p = Self::new(ProjectileKind::Trident, ProjectileOwner::Mob, rng);
        p.owner_kind = Some(shooter.kind);
        p.position = Vector3::new(shooter.position.x, eye.y - 0.1, shooter.position.z);
        p.owner_pos = shooter.position;
        p.pickup = Pickup::Disallowed;
        p.base_damage = TRIDENT_BASE_DAMAGE;
        p.loyalty = 0;
        p.impaling = 0;
        p.channeling = false;
        p.trident_item_id = crate::minecraft_data::item_id_u16("trident").unwrap_or(0);
        let target_y = target_position.y + target_height / 3.0;
        let dx = target_position.x - shooter.position.x;
        let dy = target_y - p.position.y;
        let dz = target_position.z - shooter.position.z;
        let horiz = (dx * dx + dz * dz).sqrt();
        p.shoot(
            dx,
            dy + horiz * 0.2,
            dz,
            TRIDENT_MOB_SPEED,
            mob_ranged_inaccuracy(difficulty),
            rng,
        );
        p
    }

    /// Flèche d'arbalète — `CrossbowItem.getArrow` + `shootProjectile` :
    /// position `eyeY − 0.1`, `shoot(dir, 3.15, 1.0)`, critique pour un joueur,
    /// ramassage CREATIVE_ONLY si le tir est latéral (Multishot ±10°) ou en
    /// créatif, ALLOWED pour la flèche centrale en survie.
    #[allow(clippy::too_many_arguments)]
    pub fn crossbow_arrow_from_player(
        eye: Point3<f32>,
        dir: Vector3<f32>,
        creative: bool,
        side_shot: bool,
        shooter_velocity: Vector3<f32>,
        shooter_on_ground: bool,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::Arrow, ProjectileOwner::Player, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.1, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y - PLAYER_EYE_HEIGHT, eye.z);
        p.pickup = if creative || side_shot {
            Pickup::CreativeOnly
        } else {
            Pickup::Allowed
        };
        p.shoot_dir(dir, 3.15, 1.0, rng);
        p.crit = true;
        p.shot_from_crossbow = true;
        p.inherit_shooter_velocity(shooter_velocity, shooter_on_ground);
        p
    }

    /// Fusée d'arbalète — `new FireworkRocketEntity(level, stack, owner, x,
    /// eyeY − 0.15, z, true)` puis `shoot(dir, 1.6, 1.0)` : `shotAtAngle`, donc
    /// aucun élan vertical propre, et durée de vie
    /// `10 × (1 + Flight) + nextInt(6) + nextInt(7)` (l. 46-53).
    pub fn firework_from_player(
        eye: Point3<f32>,
        dir: Vector3<f32>,
        fireworks: Option<Fireworks>,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::FireworkRocket, ProjectileOwner::Player, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.15, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y - PLAYER_EYE_HEIGHT, eye.z);
        p.pickup = Pickup::Disallowed;
        p.shoot_dir(dir, 1.6, 1.0, rng);
        p.shot_at_angle = true;
        p.lifetime = firework_lifetime(rng, fireworks.as_ref());
        p.fireworks = fireworks;
        p
    }

    /// Fusée **posée au sol** — `FireworkRocketItem.useOn` :
    /// `clickLocation + face × 0.15`, vélocité initiale
    /// `triangle(0, 0.002297) / 0.05 / triangle(0, 0.002297)`, `shotAtAngle`
    /// faux et durée de vie tirée au sort.
    pub fn firework_placed(
        position: Vector3<f32>,
        owner_pos: Vector3<f32>,
        fireworks: Option<Fireworks>,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::FireworkRocket, ProjectileOwner::Player, rng);
        p.position = position;
        p.owner_pos = owner_pos;
        p.pickup = Pickup::Disallowed;
        p.velocity = Vector3::new(
            triangle(rng, 0.0, FIREWORK_LAUNCH_TRIANGLE),
            FIREWORK_LAUNCH_VY,
            triangle(rng, 0.0, FIREWORK_LAUNCH_TRIANGLE),
        );
        p.set_rotation_from_velocity(p.velocity);
        p.lifetime = firework_lifetime(rng, fireworks.as_ref());
        p.fireworks = fireworks;
        p
    }

    /// Fusée attachée à une élytre — `new FireworkRocketEntity(level, stack,
    /// player)` : position du joueur, `DATA_ATTACHED_TO_TARGET` renseigné et
    /// même tirage de durée de vie.
    pub fn firework_attached(
        player: &PlayerPhysics,
        fireworks: Option<Fireworks>,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::FireworkRocket, ProjectileOwner::Player, rng);
        p.position = Vector3::new(player.position.x, player.position.y, player.position.z);
        p.owner_pos = p.position;
        p.pickup = Pickup::Disallowed;
        p.velocity = Vector3::new(
            triangle(rng, 0.0, FIREWORK_LAUNCH_TRIANGLE),
            FIREWORK_LAUNCH_VY,
            triangle(rng, 0.0, FIREWORK_LAUNCH_TRIANGLE),
        );
        p.lifetime = firework_lifetime(rng, fireworks.as_ref());
        p.fireworks = fireworks;
        p.attached_to_player = true;
        p
    }

    /// Flèche d'un squelette/stray — `AbstractSkeleton.performRangedAttack`
    /// (AbstractSkeleton.java:174-184) + `ProjectileUtil.getMobArrow` (l. 145-154)
    /// + `setEnchantmentEffectsFromEntity` (AbstractArrow.java:559-575, power 1.0) :
    /// cible = `target.getY(1/3)` (pieds + 1/3 de la hauteur du joueur),
    /// `shoot(dx, dy + d3 × 0.2, dz, 1.6, 14 − 4 × difficulté)`,
    /// `baseDamage = 2.0 + triangle(difficulté × 0.11, 0.57425)`.
    pub fn arrow_from_mob(
        shooter: &Mob,
        target: &PlayerPhysics,
        difficulty: i32,
        rng: &mut u32,
    ) -> Self {
        Self::arrow_from_mob_at(
            shooter,
            Vector3::new(target.position.x, target.position.y, target.position.z),
            crate::physics::PLAYER_HEIGHT,
            difficulty,
            rng,
        )
    }

    /// Variante de [`Projectile::arrow_from_mob`] pour une cible arbitraire
    /// (joueur ou mob désigné par le `targetSelector`) : `AbstractSkeleton.
    /// performRangedAttack` (AbstractSkeleton.java:174-184) vise
    /// `target.getY(1/3)` = `target_position.y + target_height / 3`.
    pub fn arrow_from_mob_at(
        shooter: &Mob,
        target_position: Vector3<f32>,
        target_height: f32,
        difficulty: i32,
        rng: &mut u32,
    ) -> Self {
        let eye = shooter.eye_position();
        let mut p = Self::new(ProjectileKind::Arrow, ProjectileOwner::Mob, rng);
        p.owner_kind = Some(shooter.kind);
        p.position = Vector3::new(shooter.position.x, eye.y - 0.1, shooter.position.z);
        p.owner_pos = shooter.position;
        p.pickup = Pickup::Disallowed;
        // `Stray.getArrow` (Stray.java:55-61) : `addEffect` Slow 600 ticks sur
        // la flèche (`CustomPotionEffects`, durée pleine). Réutilise le canal
        // `arrow_potion` : la potion de base est vide, l'effet est personnalisé.
        if shooter.kind == MobKind::Stray {
            p.arrow_potion = Some(PotionContents {
                potion: "empty".to_string(),
                custom_effects: vec![PotionEffectInstance::new(2, 600, 0, false, true)],
                custom_color: None,
                lingering: false,
            });
        }
        let target_y = target_position.y + target_height / 3.0;
        let dx = target_position.x - shooter.position.x;
        let dy = target_y - p.position.y;
        let dz = target_position.z - shooter.position.z;
        let horiz = (dx * dx + dz * dz).sqrt();
        p.shoot(
            dx,
            dy + horiz * 0.2,
            dz,
            1.6,
            mob_ranged_inaccuracy(difficulty),
            rng,
        );
        p.base_damage = 2.0 + triangle(rng, difficulty as f32 * 0.11, 0.57425);
        p
    }

    /// Flèche d'arbalète d'un **monstre** — `CrossbowAttackMob.performCrossbowAttack`
    /// (piglin/pillager) : `performShooting(..., 1.6F, 14 − 4 × difficulté)`,
    /// `shootCrossbowProjectile` avec `p_32327_` = 1.6. Contrairement à l'arc
    /// (`ProjectileUtil.getMobArrow` → `setEnchantmentEffectsFromEntity`), la
    /// flèche d'arbalète garde `baseDamage` 2.0 par défaut
    /// (`CrossbowItem.getArrow` ne l'ajuste pas) ; `Monster.getProjectile`
    /// fournit une flèche infinie (Monster.java:120-128).
    pub fn crossbow_arrow_from_mob(
        shooter: &Mob,
        target: &PlayerPhysics,
        difficulty: i32,
        rng: &mut u32,
    ) -> Self {
        Self::crossbow_arrow_from_mob_at(
            shooter,
            Vector3::new(target.position.x, target.position.y, target.position.z),
            crate::physics::PLAYER_HEIGHT,
            difficulty,
            rng,
        )
    }

    /// Variante de [`Projectile::crossbow_arrow_from_mob`] pour une cible
    /// arbitraire (mob désigné par le `targetSelector`) :
    /// `CrossbowAttackMob.shootCrossbowProjectile` (l.36-44) vise
    /// `target.getY(1/3)` = `target_position.y + target_height / 3`.
    pub fn crossbow_arrow_from_mob_at(
        shooter: &Mob,
        target_position: Vector3<f32>,
        target_height: f32,
        difficulty: i32,
        rng: &mut u32,
    ) -> Self {
        let eye = shooter.eye_position();
        let mut p = Self::new(ProjectileKind::Arrow, ProjectileOwner::Mob, rng);
        p.owner_kind = Some(shooter.kind);
        p.position = Vector3::new(shooter.position.x, eye.y - 0.1, shooter.position.z);
        p.owner_pos = shooter.position;
        p.pickup = Pickup::Disallowed;
        let target_y = target_position.y + target_height / 3.0;
        let dx = target_position.x - shooter.position.x;
        let dy = target_y - p.position.y;
        let dz = target_position.z - shooter.position.z;
        let horiz = (dx * dx + dz * dz).sqrt();
        p.shoot(
            dx,
            dy + horiz * 0.2,
            dz,
            1.6,
            mob_ranged_inaccuracy(difficulty),
            rng,
        );
        p.base_damage = ARROW_BASE_DAMAGE;
        p.shot_from_crossbow = true;
        p
    }

    /// Boule de neige d'un **golem de neige** — `SnowGolem.performRangedAttack`
    /// (SnowGolem.java:115-125) : `new Snowball(level, this)` (position
    /// `(x, eyeY − 0.1, z)`), `d0 = target.getEyeY() − 1.1`, `d2 = d0 − y`,
    /// `d4 = horiz × 0.2`, `shoot(dx, d2 + d4, dz, 1.6, 12.0)`, jamais
    /// ramassable.
    pub fn snowball_from_mob(shooter: &Mob, target: &PlayerPhysics, rng: &mut u32) -> Self {
        Self::snowball_from_mob_at(
            shooter,
            Vector3::new(target.position.x, target.position.y, target.position.z),
            target.eye_height(),
            rng,
        )
    }

    /// Variante de [`Projectile::snowball_from_mob`] pour une cible **mob**
    /// (`SnowGolem` cible `Enemy`, pas le joueur) : `target_eye_height` est
    /// `Entity.getEyeY() − position.y` de la cible.
    pub fn snowball_from_mob_at(
        shooter: &Mob,
        target_position: Vector3<f32>,
        target_eye_height: f32,
        rng: &mut u32,
    ) -> Self {
        let eye = shooter.eye_position();
        let mut p = Self::new(ProjectileKind::Snowball, ProjectileOwner::Mob, rng);
        p.owner_kind = Some(shooter.kind);
        p.position = Vector3::new(shooter.position.x, eye.y - 0.1, shooter.position.z);
        p.owner_pos = shooter.position;
        p.pickup = Pickup::Disallowed;
        let d0 = target_position.y + target_eye_height - 1.1;
        let d1 = target_position.x - shooter.position.x;
        let d2 = d0 - p.position.y;
        let d3 = target_position.z - shooter.position.z;
        let d4 = (d1 * d1 + d3 * d3).sqrt() * 0.2;
        p.shoot(
            d1,
            d2 + d4,
            d3,
            SNOWBALL_MOB_SPEED,
            SNOWBALL_MOB_INACCURACY,
            rng,
        );
        p
    }

    /// Crachat de lama — `new LlamaSpit(level, llama)` (LlamaSpit.java:23-28)
    /// + `Llama.spit` (Llama.java:365-378).
    ///
    /// Position de départ : `x − (bbWidth + 1) × 0.5 × sin(yBodyRot)`,
    /// `eyeY − 0.1`, `z + (bbWidth + 1) × 0.5 × cos(yBodyRot)`. `Mob::yaw`
    /// est en convention moteur (0 = +X, 90 = +Z) : `yBodyRot = yaw − 90°`.
    /// Puis `shoot(dx, target.getY(1/3) − y + horiz × 0.2, dz, 1.5, 10.0)`,
    /// jamais ramassable.
    pub fn llama_spit_from_mob(
        shooter: &Mob,
        target: &PlayerPhysics,
        rng: &mut u32,
    ) -> Self {
        Self::llama_spit_from_mob_at(
            shooter,
            Vector3::new(target.position.x, target.position.y, target.position.z),
            target.player_height(),
            rng,
        )
    }

    /// Variante de [`Projectile::llama_spit_from_mob`] pour une cible
    /// arbitraire (`EntitySnapshot` : joueur ou loup non apprivoisé visé par
    /// `LlamaAttackWolfGoal`) : `Llama.spit` utilise `target.getY(1/3)` =
    /// `position.y + height / 3`.
    pub fn llama_spit_from_mob_at(
        shooter: &Mob,
        target_position: Vector3<f32>,
        target_height: f32,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::LlamaSpit, ProjectileOwner::Mob, rng);
        p.owner_kind = Some(shooter.kind);
        let body_rot = (shooter.yaw - 90.0).to_radians();
        let half_extent = (shooter.width() + 1.0) * 0.5;
        p.position = Vector3::new(
            shooter.position.x - half_extent * body_rot.sin(),
            shooter.eye_position().y - 0.1,
            shooter.position.z + half_extent * body_rot.cos(),
        );
        p.owner_pos = shooter.position;
        p.pickup = Pickup::Disallowed;
        let target_y = target_position.y + target_height * (1.0 / 3.0);
        let dx = target_position.x - shooter.position.x;
        let dy = target_y - p.position.y;
        let dz = target_position.z - shooter.position.z;
        let horiz = (dx * dx + dz * dz).sqrt();
        p.shoot(
            dx,
            dy + horiz * 0.2,
            dz,
            LLAMA_SPIT_SPEED,
            LLAMA_SPIT_INACCURACY,
            rng,
        );
        p
    }

    /// Projectile de shulker — `ShulkerBullet(Level, LivingEntity owner,
    /// Entity target, Direction.Axis axis)` (ShulkerBullet.java:47-59) :
    /// centre du bloc du tireur (`blockPosition() + 0.5`), `finalTarget =
    /// target`, direction initiale `UP`, puis `selectNextMoveDirection(axis)`
    /// (qui interroge `world.isEmptyBlock`), `noPhysics = true`.
    ///
    /// La cible est le joueur (`PlayerPhysics`) : seul LivingEntity ciblable
    /// par les projectiles de mob dans ce moteur (cf. en-tête).
    pub fn shulker_bullet_from_mob(
        world: &World,
        shooter: &Mob,
        target: &PlayerPhysics,
        axis: DirectionAxis,
        rng: &mut u32,
    ) -> Self {
        Self::shulker_bullet_from_mob_at(
            world,
            shooter,
            Vector3::new(target.position.x, target.position.y, target.position.z),
            target.player_height(),
            axis,
            rng,
        )
    }

    /// Variante de [`Projectile::shulker_bullet_from_mob`] pour une cible
    /// arbitraire (joueur ou mob du `targetSelector`) :
    /// `new ShulkerBullet(level, owner, target, axis)`. Pour une cible mob,
    /// l'appelant renseigne ensuite `shulker_target_uid` (uid stable) pour
    /// que le guidage suive le mob tick après tick.
    pub fn shulker_bullet_from_mob_at(
        world: &World,
        shooter: &Mob,
        target_position: Vector3<f32>,
        target_height: f32,
        axis: DirectionAxis,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::ShulkerBullet, ProjectileOwner::Mob, rng);
        p.owner_kind = Some(shooter.kind);
        p.no_physics = true;
        p.pickup = Pickup::Disallowed;
        let bx = shooter.position.x.floor();
        let by = shooter.position.y.floor();
        let bz = shooter.position.z.floor();
        p.position = Vector3::new(bx + 0.5, by + 0.5, bz + 0.5);
        p.owner_pos = shooter.position;
        p.shulker_move_direction = Some(Face::Up);
        p.select_next_move_direction_at(
            world,
            Some((target_position, target_height)),
            Some(axis),
        );
        p
    }

    /// Lancé par le joueur : œuf/boule de neige (`1.5`), perle de l'Ender
    /// (`EnderpearlItem.use`, `1.5`), bouteille d'expérience
    /// (`ExperienceBottleItem.use`, `0.7`). Position `getEyeY() - 0.1`,
    /// dispersion 1.0, jamais ramassable.
    pub fn thrown(
        kind: ProjectileKind,
        eye: Point3<f32>,
        dir: Vector3<f32>,
        shooter_velocity: Vector3<f32>,
        shooter_on_ground: bool,
        rng: &mut u32,
    ) -> Self {
        debug_assert!(!kind.is_arrow());
        let mut p = Self::new(kind, ProjectileOwner::Player, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.1, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y - PLAYER_EYE_HEIGHT, eye.z);
        let speed = if kind == ProjectileKind::ExperienceBottle {
            0.7
        } else {
            1.5
        };
        p.shoot_dir(dir, speed, 1.0, rng);
        p.inherit_shooter_velocity(shooter_velocity, shooter_on_ground);
        p
    }

    /// Œil de l'Ender — `EnderEyeItem.use` + `EyeOfEnder.signalTo` :
    /// position `getY(0.5)` du joueur, cible du stronghold le plus proche.
    /// Si la distance horizontale dépasse 12 blocs, la cible est ramenée à
    /// 12 blocs dans sa direction et `ty = y + 8` ; sinon c'est la position
    /// exacte du stronghold. `surviveAfterDeath = nextInt(5) > 0`.
    pub fn eye_of_ender(
        position: Vector3<f32>,
        target: (i32, i32, i32),
        meta: Option<crate::minecraft_data::ItemMeta>,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::EyeOfEnder, ProjectileOwner::Player, rng);
        p.position = position;
        p.owner_pos = position;
        p.pickup = Pickup::Disallowed;
        p.eye_item_meta = meta.filter(|m| !m.is_empty());
        p.signal_to(target.0 as f64, target.1 as f64, target.2 as f64);
        p
    }

    /// `EyeOfEnder.signalTo` (l. 68-85).
    pub fn signal_to(&mut self, tx: f64, ty: f64, tz: f64) {
        let x = self.position.x as f64;
        let y = self.position.y as f64;
        let z = self.position.z as f64;
        let dx = tx - x;
        let dz = tz - z;
        let dist = (dx * dx + dz * dz).sqrt();
        if dist > 12.0 {
            self.eye_target = Vector3::new(x + dx / dist * 12.0, y + 8.0, z + dz / dist * 12.0);
        } else {
            self.eye_target = Vector3::new(tx, ty, tz);
        }
        self.life = 0;
        self.eye_survive = rand_int(&mut self.rng, 5) > 0;
    }

    /// Mort de l'œil de l'Ender produite ce tick (consommée par l'app).
    pub fn take_eye_death(&mut self) -> Option<EyeOfEnderDeath> {
        self.eye_death.take()
    }

    /// `AbstractHurtingProjectile` (constructeur `(type, owner, dx, dy, dz)`) :
    /// position initiale = pieds du tireur, `power = direction / |direction| × 0.1`,
    /// vélocité initiale nulle. Le tir `SmallFireball` du Blaze ou
    /// `LargeFireball` du Ghast remplace ensuite la position (`setPos`).
    fn hurting_projectile(
        kind: ProjectileKind,
        owner_pos: Vector3<f32>,
        dx: f32,
        dy: f32,
        dz: f32,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(kind, ProjectileOwner::Mob, rng);
        p.position = owner_pos;
        p.prev_position = owner_pos;
        p.owner_pos = owner_pos;
        p.pickup = Pickup::Disallowed;
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if len != 0.0 {
            p.fireball_power =
                Vector3::new(dx / len * 0.1, dy / len * 0.1, dz / len * 0.1);
        }
        p
    }

    /// `SmallFireball(level, blaze, dx, dy, dz)` (BlazeAttackGoal).
    pub fn small_fireball_from_mob(
        owner_pos: Vector3<f32>,
        dx: f32,
        dy: f32,
        dz: f32,
        rng: &mut u32,
    ) -> Self {
        Self::hurting_projectile(
            ProjectileKind::SmallFireball,
            owner_pos,
            dx,
            dy,
            dz,
            rng,
        )
    }

    /// `LargeFireball(level, ghast, dx, dy, dz, explosionPower)`.
    pub fn large_fireball_from_mob(
        owner_pos: Vector3<f32>,
        dx: f32,
        dy: f32,
        dz: f32,
        explosion_power: i32,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::hurting_projectile(
            ProjectileKind::Fireball,
            owner_pos,
            dx,
            dy,
            dz,
            rng,
        );
        p.explosion_power = explosion_power;
        p
    }

    /// Source indirecte d'une explosion de projectile (`Projectile.getOwner`).
    fn explosion_owner(&self) -> Option<crate::world::block_entity::tnt::TntOwner> {
        use crate::entity::mob::projectile::ProjectileOwner;
        match self.owner {
            ProjectileOwner::Player => {
                Some(crate::world::block_entity::tnt::TntOwner::Player)
            }
            ProjectileOwner::Mob => self
                .owner_kind
                .map(crate::world::block_entity::tnt::TntOwner::Mob),
        }
    }

    /// Explosion de `LargeFireball` produite ce tick (consommée par l'app).
    pub fn take_fireball_explosion(&mut self) -> Option<FireballExplosionEvent> {
        self.fireball_explosion.take()
    }

    /// Bloc que `SmallFireball` doit enflammer après un impact bloc.
    pub fn take_fireball_block_fire(
        &mut self,
    ) -> Option<((i32, i32, i32), (i32, i32, i32))> {
        self.fireball_block_fire.take()
    }

    /// Potion jetable ou persistante — `ThrowablePotionItem.use` :
    /// position `getEyeY() - 0.1`, `shootFromRotation(player, pitch, yaw, 0,
    /// 1.5, 1.0)`, gravité 0.05 propre à `ThrownPotion.getGravity` (et non
    /// 0.03 des autres lancés).
    pub fn potion(
        eye: Point3<f32>,
        dir: Vector3<f32>,
        contents: PotionContents,
        shooter_velocity: Vector3<f32>,
        shooter_on_ground: bool,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::Potion, ProjectileOwner::Player, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.1, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y - PLAYER_EYE_HEIGHT, eye.z);
        p.shoot_dir(dir, 1.5, 1.0, rng);
        p.inherit_shooter_velocity(shooter_velocity, shooter_on_ground);
        p.potion = Some(contents);
        p
    }

    /// Potion jetée par un mob — `Witch.performRangedAttack` (Witch.java:189-223) :
    /// `new ThrownPotion(level, this)` (yeux − 0.1), `shoot(dx, dy + d3 × 0.2,
    /// dz, 0.75, 8.0)`, jamais ramassable.
    #[allow(clippy::too_many_arguments)]
    pub fn potion_from_mob(
        eye: Point3<f32>,
        contents: PotionContents,
        dx: f32,
        dy: f32,
        dz: f32,
        speed: f32,
        inaccuracy: f32,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::Potion, ProjectileOwner::Mob, rng);
        p.position = Vector3::new(eye.x, eye.y - 0.1, eye.z);
        p.owner_pos = Vector3::new(eye.x, eye.y, eye.z);
        p.pickup = Pickup::Disallowed;
        p.shoot(dx, dy, dz, speed, inaccuracy, rng);
        p.potion = Some(contents);
        p
    }

    /// Crocs d'Evoker — `new EvokerFangs(level, x, y, z, yRot, warmup, owner)`
    /// (EvokerFangs.java:32-38) : position statique, lacet en degrés,
    /// `lifeTicks = 22`. L'impact (6 dégâts magiques) tombe 8 ticks après la
    /// fin de l'armement ; le croc disparaît 23 ticks après son apparition au
    /// sol (`tick`, l. 93-108).
    pub fn evoker_fangs(
        position: Vector3<f32>,
        yaw: f32,
        warmup: i32,
        rng: &mut u32,
    ) -> Self {
        let mut p = Self::new(ProjectileKind::EvokerFangs, ProjectileOwner::Mob, rng);
        p.position = position;
        p.owner_pos = position;
        p.yaw = yaw * EVOKER_FANGS_YAW_DEGREES_PER_RAD;
        p.pitch = 0.0;
        p.warmup = warmup;
        p.life = EVOKER_FANGS_LIFE_TICKS;
        p.pickup = Pickup::Disallowed;
        p
    }

    /// Son différé du projectile (crocs), consommé par l'app.
    pub fn take_pending_sound(&mut self) -> Option<&'static str> {
        self.pending_sound.take()
    }

    /// Événements `KILLED_BY_CROSSBOW` accumulés depuis le dernier appel :
    /// chaque entrée est la liste cumulée des index de mobs tués par la flèche
    /// (`piercedAndKilledEntities` pour une flèche perceuse, sinon la seule
    /// victime), comme `CriteriaTriggers.KILLED_BY_CROSSBOW.trigger`.
    pub fn take_crossbow_kill_events(&mut self) -> Vec<Vec<usize>> {
        std::mem::take(&mut self.pending_crossbow_kill_events)
    }

    /// `Projectile.shootFromRotation` (l. 131-132) : hérite de la vitesse du
    /// tireur (toujours horizontale, verticale seulement en l'air).
    fn inherit_shooter_velocity(&mut self, v: Vector3<f32>, on_ground: bool) {
        self.velocity.x += v.x;
        self.velocity.z += v.z;
        if !on_ground {
            self.velocity.y += v.y;
        }
    }

    /// `Projectile.shoot(dx, dy, dz, vitesse, inaccuracy)` (l. 116-124).
    fn shoot(&mut self, dx: f32, dy: f32, dz: f32, speed: f32, inaccuracy: f32, rng: &mut u32) {
        self.shoot_dir(Vector3::new(dx, dy, dz), speed, inaccuracy, rng);
    }

    /// Variante par **direction déjà calculée** (caméra moteur) : dispersion
    /// `triangle(0, 0.0172275 × inaccuracy)` par axe, puis rotation.
    fn shoot_dir(&mut self, dir: Vector3<f32>, speed: f32, inaccuracy: f32, rng: &mut u32) {
        let dev = SHOOT_SPREAD * inaccuracy;
        let v = (dir.normalize()
            + Vector3::new(
                triangle(rng, 0.0, dev),
                triangle(rng, 0.0, dev),
                triangle(rng, 0.0, dev),
            ))
            * speed;
        self.velocity = v;
        self.set_rotation_from_velocity(v);
    }

    /// `Projectile.shoot` : `setYRot(atan2(x, z))`, `setXRot(atan2(y, horiz))`.
    fn set_rotation_from_velocity(&mut self, v: Vector3<f32>) {
        let horiz = (v.x * v.x + v.z * v.z).sqrt();
        self.yaw = v.x.atan2(v.z).to_degrees();
        self.pitch = v.y.atan2(horiz).to_degrees();
    }

    // ── État ────────────────────────────────────────────────────────────────

    /// AABB de l'entité à sa position courante (dimensions par espèce).
    pub fn aabb(&self) -> Aabb {
        Aabb::new(
            Point3::new(self.position.x, self.position.y, self.position.z),
            self.kind.width(),
            self.kind.height(),
        )
    }

    /// Projectile retiré (`Entity.isRemoved` / `discard`).
    pub fn is_removed(&self) -> bool {
        self.removed
    }

    /// Flèche plantée prête au ramassage — `playerTouch` (l. 476-484) :
    /// `inGround || noPhysics` et `shakeTime <= 0`.
    pub fn can_be_picked_up(&self) -> bool {
        self.in_ground && self.shake_time <= 0
    }

    /// `tryPickup` (l. 486-495) : ALLOWED pour tous, CREATIVE_ONLY en créatif.
    pub fn is_pickup_allowed(&self, creative: bool) -> bool {
        match self.pickup {
            Pickup::Disallowed => false,
            Pickup::Allowed => true,
            Pickup::CreativeOnly => creative,
        }
    }

    /// Dégâts d'impact — `AbstractArrow.onHitEntity` (l. 287-309) :
    /// `ceil(clamp(vitesse × baseDamage, 0, i32::MAX))`, les critiques ajoutent
    /// `nextInt(i / 2 + 2)`.
    pub fn hit_damage(&mut self) -> f32 {
        let f = self.velocity.magnitude();
        let mut i = (f * self.base_damage).clamp(0.0, i32::MAX as f32).ceil() as i32;
        if self.crit {
            let j = rand_int(&mut self.rng, (i / 2 + 2) as u32) as i32;
            i = i.saturating_add(j);
        }
        i as f32
    }

    // ── Tick (serveur) ──────────────────────────────────────────────────────

    /// Un tick de projectile (1/20 s) — traduction de `AbstractArrow.tick`
    /// (l. 121-244) et `ThrowableProjectile.tick` (l. 41-90).
    ///
    /// `player` : cible joueur (None si spectateur) ; `mobs` : cibles des
    /// flèches du joueur (touchées directement, `hurt` + recul) ;
    /// `on_hit_player(dégâts, direction, en_feu)` applique les dégâts au joueur
    /// et renvoie vrai si `hurt` a réussi (faux → la flèche rebondit,
    /// l. 375-387). `en_feu` (Flamme) demande d'embraser la cible de 5 s.
    pub fn tick(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        mobs: &mut [Mob],
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) -> TickOutcome {
        if self.removed {
            return TickOutcome::None;
        }
        // `ClientLevel.tickNonPassenger` → `Entity.setOldPosAndRot` :
        // `xo/yo/zo`, `yRotO`, `xRotO` avant le tick.
        self.prev_position = self.position;
        self.prev_yaw = self.yaw;
        self.prev_pitch = self.pitch;
        // `Entity.baseTick` : `remainingFireTicks` décroît d'un tick ;
        // `AbstractArrow.tick` (l. 150-152) éteint la flèche dans l'eau/la
        // pluie (`clearFire`) ou la neige poudreuse.
        if self.fire_ticks > 0 {
            self.fire_ticks -= 1;
        }
        let block_pos = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        if self.in_water(world)
            || crate::world::block::environment::is_raining_at(world, block_pos)
        {
            self.fire_ticks = 0;
        }
        if self.kind == ProjectileKind::EyeOfEnder {
            return self.tick_eye_of_ender();
        }
        if matches!(
            self.kind,
            ProjectileKind::Fireball | ProjectileKind::SmallFireball
        ) {
            return self.tick_fireball(world, player, mobs, on_hit_player);
        }
        // `EvokerFangs.tick` (l. 76-108) : armement (position statique), impact
        // magique 6 à `warmup == -8`, son/événement 4, retrait à `life < 0`.
        if self.kind == ProjectileKind::EvokerFangs {
            self.warmup -= 1;
            if self.warmup >= 0 {
                return TickOutcome::None;
            }
            if self.warmup == EVOKER_FANGS_TRIGGER_OFFSET {
                if let Some(p) = player {
                    let a = self.aabb();
                    let b = p.aabb();
                    let hit = a.min.x - 0.2 < b.max.x
                        && a.max.x + 0.2 > b.min.x
                        && a.min.z - 0.2 < b.max.z
                        && a.max.z + 0.2 > b.min.z
                        && a.min.y < b.max.y
                        && a.max.y > b.min.y;
                    if hit {
                        on_hit_player(
                            EVOKER_FANGS_DAMAGE,
                            Vector3::new(0.0, 0.0, 0.0),
                            false,
                        );
                    }
                }
            }
            if !self.fang_spike_sent {
                self.fang_spike_sent = true;
                self.pending_sound = Some("entity.evoker_fangs.attack");
            }
            self.life -= 1;
            if self.life < 0 {
                self.removed = true;
                return TickOutcome::Expired;
            }
            return TickOutcome::None;
        }
        // `FireworkRocketEntity.tick` :
        //   · `shotAtAngle` (arbalète) : vol rectiligne, vélocité constante ;
        //   · fusée posée : `d2 = 1.15` horizontal et `+0.04` vertical
        //     (l. 121-124) ;
        //   · l'explosion est publiée en fin de vie (`explode`, l. 147-149).
        // La fusée attachée à une élytre est avancée par `tick_attached`, qui
        // doit modifier le joueur : elle ne passe pas ici.
        if self.kind == ProjectileKind::FireworkRocket {
            if self.attached_to_player {
                return TickOutcome::None;
            }
            if !self.shot_at_angle {
                self.velocity.x *= FIREWORK_RISE_DRAG;
                self.velocity.z *= FIREWORK_RISE_DRAG;
                self.velocity.y += FIREWORK_RISE_ACCEL;
            }
            // `Projectile.onHitBlock`/`onHitEntity` : une fusée qui a des
            // explosions éclate au contact d'un bloc ; tout impact d'entité
            // éclate (`onHitEntity`), même sans `Explosions`.
            let from = Point3::new(self.position.x, self.position.y, self.position.z);
            let to = Point3::new(
                from.x + self.velocity.x,
                from.y + self.velocity.y,
                from.z + self.velocity.z,
            );
            if !self.no_physics {
                if let Some((hit_pos, _, _, _)) = self.clip_blocks(world, from, to) {
                    if self.fireworks.as_ref().is_some_and(Fireworks::has_explosion) {
                        self.position = Vector3::new(hit_pos.x, hit_pos.y, hit_pos.z);
                        if self.age == 0 {
                            self.launch_sound_due = true;
                        }
                        self.start_firework_explosion();
                        return TickOutcome::Expired;
                    }
                }
            }
            if self.find_hit_entity(player, mobs, from, to).is_some() {
                if self.age == 0 {
                    self.launch_sound_due = true;
                }
                self.start_firework_explosion();
                return TickOutcome::Expired;
            }
            let v = self.velocity;
            self.position += v;
            self.update_rotation(v);
            if self.age == 0 {
                self.launch_sound_due = true;
            }
            self.age += 1;
            if self.age > self.lifetime {
                self.start_firework_explosion();
                return TickOutcome::Expired;
            }
            return TickOutcome::None;
        }
        if self.kind == ProjectileKind::LlamaSpit {
            return self.tick_llama_spit(world, player, mobs, on_hit_player);
        }
        if self.kind == ProjectileKind::ShulkerBullet {
            return self.tick_shulker_bullet(world, player, mobs, on_hit_player);
        }
        // `ThrownTrident.tick` : `if (inGroundTime > 4) dealtDamage = true;`
        if self.in_ground && self.in_ground_time > TRIDENT_RETURN_AFTER_GROUND_TICKS {
            self.dealt_damage = true;
        }
        // Retour Loyalty (`ThrownTrident.tick`) : le trident revient vers les
        // yeux du propriétaire, sans physique de bloc, et est rendu à
        // l'inventaire à portée (`tryPickup`).
        if self.kind == ProjectileKind::Trident
            && self.loyalty > 0
            && (self.dealt_damage || self.no_physics)
        {
            if let Some(p) = player {
                self.no_physics = true;
                self.in_ground = false;
                let eye = p.eye_position();
                let target = Vector3::new(eye.x, eye.y, eye.z);
                let delta = target - self.position;
                self.position.y += delta.y * 0.015 * self.loyalty as f32;
                self.return_ticks += 1;
                let speed = 0.05 * self.loyalty as f32;
                let dir = if delta.magnitude2() > 1.0e-8 {
                    delta.normalize()
                } else {
                    Vector3::new(0.0, 0.0, 0.0)
                };
                self.velocity = self.velocity * 0.95 + dir * speed;
                // `playerTouch` : l'entité à portée du propriétaire rend la
                // pile (`getPickupItem`).
                if delta.magnitude() < 1.0 {
                    queue_trident_return(
                        self.trident_item_id,
                        false,
                        self.loyalty,
                        self.impaling,
                        self.channeling,
                    );
                    self.removed = true;
                    return TickOutcome::Hit;
                }
            }
        }
        // `AbstractArrow.tick` l. 133-147 : la position dans une forme de
        // collision (bloc non aérien) plante la flèche.
        if !self.no_physics && !self.in_ground && self.inside_block(world) {
            self.in_ground = true;
        }
        if self.shake_time > 0 {
            self.shake_time -= 1;
        }
        if self.in_ground {
            // l. 157-164 : bloc disparu (`shouldFall`) → la flèche retombe ;
            // sinon décompte de vie (1200 ticks) et `inGroundTime`.
            let state = world.get_state_world(
                self.position.x.floor() as i32,
                self.position.y.floor() as i32,
                self.position.z.floor() as i32,
            );
            if self.last_block_state != Some(state) && self.should_fall(world) {
                self.start_falling();
            } else {
                self.life += 1;
                if self.life >= ARROW_LIFE_TICKS {
                    self.removed = true;
                    return TickOutcome::Expired;
                }
            }
            // Trident planté sans Loyalty : `playerTouch` le rend au joueur
            // (l'app applique la règle créatif de `Pickup`).
            if self.kind == ProjectileKind::Trident
                && self.loyalty == 0
                && self.shake_time <= 0
                && self.pickup != Pickup::Disallowed
            {
                if let Some(p) = player {
                    let d = p.position - self.position;
                    if d.x.abs() < 1.0 && d.z.abs() < 1.0 && d.y > -0.5 && d.y < 1.5 {
                        queue_trident_return(
                            self.trident_item_id,
                            self.pickup == Pickup::CreativeOnly,
                            self.loyalty,
                            self.impaling,
                            self.channeling,
                        );
                        self.removed = true;
                        return TickOutcome::None;
                    }
                }
            }
            self.in_ground_time += 1;
            // `Arrow.tick` (l.104-108) : une flèche trempée plantée pendant
            // 600 ticks perd son tag `Potion` et ses effets personnalisés.
            if self.kind == ProjectileKind::Arrow
                && self.in_ground_time != 0
                && self.in_ground_time >= ARROW_EXPOSED_POTION_DECAY_TIME
            {
                if let Some(contents) = &self.arrow_potion {
                    if !contents.custom_effects.is_empty() {
                        self.arrow_potion = None;
                    }
                }
            }
            return TickOutcome::None;
        }
        self.in_ground_time = 0;

        // l. 167-200 : clip blocs (`ClipContext.Block.COLLIDER`) puis boucle
        // d'entités de `AbstractArrow.tick` — chaque impact d'entité est traité
        // par `onHitEntity` (dégâts, recul, effets, percement) puis, tant que
        // `getPierceLevel() > 0`, on cherche l'entité suivante du même segment
        // en ignorant celles déjà traversées. Un impact d'entité supprime
        // l'impact de bloc de ce tick (`hitresult = null` l. 198-199) ; les
        // lancés (`ThrowableProjectile`) ont `pierce_level == 0` et sortent
        // donc de la boucle après le premier impact.
        let from = Point3::new(self.position.x, self.position.y, self.position.z);
        let to = Point3::new(
            from.x + self.velocity.x,
            from.y + self.velocity.y,
            from.z + self.velocity.z,
        );
        let block_hit = if self.no_physics {
            None
        } else {
            self.clip_blocks(world, from, to)
        };
        let segment_end = block_hit.map(|(pos, _, _, _)| pos).unwrap_or(to);
        let mut outcome = TickOutcome::None;
        let mut hit_entity = false;
        loop {
            let Some(hit) = self.find_hit_entity(player, mobs, from, segment_end) else {
                break;
            };
            hit_entity = true;
            outcome = self.on_hit_entity(hit, mobs, player, on_hit_player);
            if self.removed {
                return outcome;
            }
            if self.pierce_level <= 0 {
                break;
            }
        }
        if !hit_entity {
            if let Some((hit_pos, block_pos, state, face)) = block_hit {
                // `Projectile.onHitBlock` (l. 391-406) : signale l'impact bloc
                // à l'app (`TntBlock.onProjectileHit`/`CampfireBlock.onProjectileHit`)
                // avant la logique propre à la flèche/lancé.
                self.record_block_hit(hit_pos, block_pos, face);
                // `onHitBlock` : flèche plantée 0.05 devant la
                // face ; les lancés (`ThrowableProjectile`) sont retirés au
                // premier impact.
                if self.kind.is_arrow() {
                    self.on_hit_block(hit_pos, state);
                } else {
                    if self.kind == ProjectileKind::Potion {
                        let normal = face.normal();
                        self.potion_hit(
                            Some((block_pos, normal)),
                            None,
                            mobs,
                            player,
                        );
                    }
                    self.record_throwable_hit();
                    self.removed = true;
                    return TickOutcome::Hit;
                }
                outcome = TickOutcome::Hit;
            }
        }

        // l. 201-243 : particules `CRIT` (flèche critique) et `BUBBLE` (dans
        // l'eau) avant le déplacement, avec les vitesses effectives des
        // constructeurs (`CritParticle` ×0,5, `BubbleParticle` ×0,2).
        let v = self.velocity;
        if self.kind.is_arrow() {
            if self.crit {
                for i in 0..4 {
                    let t = i as f32 / 4.0;
                    let pos = self.position + v * t;
                    let vel = Vector3::new(-v.x, -v.y + 0.2, -v.z) * 0.5;
                    self.push_particle(ProjectileParticleKind::Crit, pos, vel);
                }
            }
            if self.in_water(world) {
                for _ in 0..4 {
                    let pos = self.position + v * 0.75;
                    let vel = v * 0.2;
                    self.push_particle(ProjectileParticleKind::Bubble, pos, vel);
                }
            }
        }
        self.position += v;
        self.update_rotation(v);
        let f = if self.in_water(world) {
            self.kind.water_inertia()
        } else {
            self.kind.drag()
        };
        self.velocity = v * f;
        self.velocity.y -= self.kind.gravity();
        self.age += 1;
        outcome
    }

    /// `AbstractHurtingProjectile.tick` (l. 64-101), `SmallFireball` et
    /// `LargeFireball` :
    ///   - `shouldBurn` : feu 1 s sur le projectile ;
    ///   - clip bloc puis entité (`getHitResultOnMoveVector`) ;
    ///   - `SmallFireball` : 5 dégâts + 5 s de feu à l'entité (feu restauré si
    ///     `hurt` échoue), feu au sol devant le bloc touché (si `mobGriefing`) ;
    ///   - `LargeFireball` : 6 dégâts à l'entité et explosion de puissance
    ///     `explosionPower` (1) au point d'impact, puis `discard` ;
    ///   - sinon déplacement avec la vélocité courante, rotation lissée,
    ///     `(v + power) × (0.8 dans l'eau, sinon 0.95)`.
    fn tick_fireball(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        mobs: &mut [Mob],
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) -> TickOutcome {
        self.fire_ticks = self.fire_ticks.max(20);
        let from = Point3::new(self.position.x, self.position.y, self.position.z);
        let to = Point3::new(
            from.x + self.velocity.x,
            from.y + self.velocity.y,
            from.z + self.velocity.z,
        );
        let block_hit = self.clip_blocks(world, from, to);
        let segment_end = block_hit.map(|(pos, _, _, _)| pos).unwrap_or(to);
        let entity_hit = self.find_hit_entity(player, mobs, from, segment_end);
        if let Some(hit) = entity_hit {
            let small = self.kind == ProjectileKind::SmallFireball;
            let damage = if small { 5.0 } else { 6.0 };
            match hit {
                EntityHit::Mob(i) => {
                    if small {
                        let previous_fire = mobs[i].fire_ticks;
                        mobs[i].set_seconds_on_fire(5);
                        let hurt_ok = mobs[i].hurt_from_projectile(damage);
                        if !hurt_ok {
                            mobs[i].fire_ticks = previous_fire;
                        } else {
                            // `SmallFireball.onHitEntity` : `doEnchantDamageEffects`
                            // (Épines de la victime) seulement si `hurt` réussit.
                            self.mob_thorns_after_projectile_hit(mobs, i);
                        }
                    } else {
                        // `LargeFireball.onHitEntity` appelle `doEnchantDamageEffects`
                        // sans conditionner à la réussite de `hurt`.
                        mobs[i].hurt_from_projectile(damage);
                        self.mob_thorns_after_projectile_hit(mobs, i);
                        self.fireball_explosion = Some(FireballExplosionEvent {
                            position: self.position,
                            power: self.explosion_power.max(1),
                            owner: self.explosion_owner(),
                        });
                    }
                }
                EntityHit::Player => {
                    let (dx, dz) = self.knockback_dir(self.position);
                    on_hit_player(damage, Vector3::new(dx, 0.0, dz), small);
                    if !small {
                        self.fireball_explosion = Some(FireballExplosionEvent {
                            position: self.position,
                            power: self.explosion_power.max(1),
                            owner: self.explosion_owner(),
                        });
                    }
                }
            }
            self.removed = true;
            return TickOutcome::Hit;
        }
        if let Some((hit_pos, block_pos, _state, face)) = block_hit {
            self.record_block_hit(hit_pos, block_pos, face);
            if self.kind == ProjectileKind::SmallFireball {
                self.fireball_block_fire = Some((block_pos, face.normal()));
            } else {
                self.fireball_explosion = Some(FireballExplosionEvent {
                    position: self.position,
                    power: self.explosion_power.max(1),
                    owner: self.explosion_owner(),
                });
            }
            self.removed = true;
            return TickOutcome::Hit;
        }
        let v = self.velocity;
        let d0 = self.position.x + v.x;
        let d1 = self.position.y + v.y;
        let d2 = self.position.z + v.z;
        self.update_rotation(v);
        let inertia = if self.in_water(world) { 0.8 } else { 0.95 };
        self.velocity = (v + self.fireball_power) * inertia;
        self.position = Vector3::new(d0, d1, d2);
        self.age += 1;
        TickOutcome::None
    }

    /// `EyeOfEnder.tick` (l. 97-160) : orientation lissée
    /// (`Projectile.lerpRotation`), pilotage vers `tx/ty/tz`
    /// (`d6 = lerp(0.0025, vitesse horizontale, distance)`, `*0.8` à moins
    /// d'un bloc, vertical `+ (j − vy) × 0.015`), déplacement avec la vitesse
    /// courante, puis mort à `life > 80` (son `entity.ender_eye.death`, œil
    /// relâché si `surviveAfterDeath`, sinon événement 2003). Aucune collision.
    fn tick_eye_of_ender(&mut self) -> TickOutcome {
        let v = self.velocity;
        let x = self.position.x as f64;
        let y = self.position.y as f64;
        let z = self.position.z as f64;
        let d0 = x + v.x as f64;
        let d1 = y + v.y as f64;
        let d2 = z + v.z as f64;
        let d3 = ((v.x as f64) * (v.x as f64) + (v.z as f64) * (v.z as f64)).sqrt();
        self.pitch =
            lerp_rotation(self.prev_pitch, (v.y as f64).atan2(d3).to_degrees() as f32);
        self.yaw = lerp_rotation(
            self.prev_yaw,
            (v.x as f64).atan2(v.z as f64).to_degrees() as f32,
        );
        let d4 = self.eye_target.x - d0;
        let d5 = self.eye_target.z - d2;
        let f = (d4 * d4 + d5 * d5).sqrt();
        let f1 = d5.atan2(d4);
        let mut d6 = d3 + (f - d3) * 0.0025;
        let mut d7 = v.y as f64;
        if f < 1.0 {
            d6 *= 0.8;
            d7 *= 0.8;
        }
        let j = if y < self.eye_target.y { 1.0 } else { -1.0 };
        self.velocity = Vector3::new(
            (f1.cos() * d6) as f32,
            (d7 + (j - d7) * 0.015) as f32,
            (f1.sin() * d6) as f32,
        );
        self.position = Vector3::new(d0 as f32, d1 as f32, d2 as f32);
        self.age += 1;
        self.life += 1;
        if self.life > 80 {
            self.eye_death = Some(EyeOfEnderDeath {
                position: self.position,
                survive: self.eye_survive,
                meta: self.eye_item_meta.clone(),
            });
            self.removed = true;
            return TickOutcome::Expired;
        }
        TickOutcome::None
    }

    /// `LlamaSpit.tick` (LlamaSpit.java:30-55) : clip bloc + entité sur le
    /// vecteur de déplacement (`ProjectileUtil.getHitResultOnMoveVector`),
    /// `onHit` (entité : 1.0 dégâts + recul 0.4 sans retrait ; bloc :
    /// `discard`), `updateRotation`, puis discard si **tous** les blocs de
    /// l'AABB sont non-aériens ou si le crachat est dans l'eau/une colonne de
    /// bulles ; sinon déplacement `p += v`, `v = v × 0.99 − (0, 0.06, 0)`.
    fn tick_llama_spit(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        mobs: &mut [Mob],
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) -> TickOutcome {
        // `LlamaSpit.recreateFromPacket` : 7 `SPIT` au point d'apparition,
        // vitesse `(xd × (0,4 + 0,1·i), yd, zd × (0,4 + 0,1·i))`.
        if self.age == 0 {
            let v = self.velocity;
            let pos = self.position;
            for i in 0..7 {
                let d3 = 0.4 + 0.1 * i as f32;
                self.push_particle(
                    ProjectileParticleKind::Spit,
                    pos,
                    Vector3::new(v.x * d3, v.y, v.z * d3),
                );
            }
        }
        let from = Point3::new(self.position.x, self.position.y, self.position.z);
        let to = Point3::new(
            from.x + self.velocity.x,
            from.y + self.velocity.y,
            from.z + self.velocity.z,
        );
        let block_hit = self.clip_blocks(world, from, to);
        let segment_end = block_hit.map(|(pos, _, _, _)| pos).unwrap_or(to);
        let entity_hit = self.find_hit_entity(player, mobs, from, segment_end);
        let mut outcome = TickOutcome::None;
        if let Some(hit) = entity_hit {
            self.llama_spit_hit_entity(hit, mobs, on_hit_player);
            outcome = TickOutcome::Hit;
        } else if let Some((hit_pos, block_pos, _state, face)) = block_hit {
            // `LlamaSpit.onHitBlock` : `super.onHitBlock` puis `discard`
            // côté serveur.
            self.record_block_hit(hit_pos, block_pos, face);
            self.removed = true;
            outcome = TickOutcome::Hit;
        }
        let v = self.velocity;
        let nx = self.position.x + v.x;
        let ny = self.position.y + v.y;
        let nz = self.position.z + v.z;
        self.update_rotation(v);
        if self.aabb_all_non_air(world) {
            self.removed = true;
        } else if self.is_in_water_or_bubble(world) {
            self.removed = true;
        } else {
            let mut nv = v * LLAMA_SPIT_DRAG;
            // `!this.isNoGravity()` : le moteur n'a pas de champ noGravity
            // pour les projectiles (toujours gravité).
            nv.y -= LLAMA_SPIT_GRAVITY;
            self.velocity = nv;
            self.position = Vector3::new(nx, ny, nz);
        }
        self.age += 1;
        outcome
    }

    /// `LlamaSpit.onHitEntity` : 1.0 dégât `mobProjectile` + recul 0.4 si le
    /// tireur est une LivingEntity (toujours vrai ici). Le projectile n'est
    /// **pas** retiré par un impact d'entité.
    fn llama_spit_hit_entity(
        &mut self,
        hit: EntityHit,
        mobs: &mut [Mob],
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) {
        match hit {
            EntityHit::Mob(i) => {
                let victim = Vector3::new(
                    mobs[i].position.x,
                    mobs[i].position.y,
                    mobs[i].position.z,
                );
                let (dx, dz) = self.knockback_dir(victim);
                if mobs[i].hurt_from_projectile(LLAMA_SPIT_DAMAGE) {
                    mobs[i].velocity = knockback_velocity_with_resistance(
                        mobs[i].velocity,
                        mobs[i].on_ground,
                        0.4,
                        mobs[i].knockback_resistance(),
                        dx,
                        dz,
                    );
                }
            }
            EntityHit::Player => {
                let pos = self.position;
                let (dx, dz) = self.knockback_dir(pos);
                let _ = on_hit_player(
                    LLAMA_SPIT_DAMAGE,
                    Vector3::new(dx, 0.0, dz),
                    false,
                );
            }
        }
    }

    /// `LlamaSpit.tick` : `level().getBlockStates(getBoundingBox())
    /// .noneMatch(isAir)` — vrai si **chaque** bloc intersecté par l'AABB
    /// (bornes `floor(min)..=floor(max)`, `BlockPos.betweenClosedStream`)
    /// est non-aérien.
    fn aabb_all_non_air(&self, world: &World) -> bool {
        let b = self.aabb();
        let x0 = b.min.x.floor() as i32;
        let x1 = b.max.x.floor() as i32;
        let y0 = b.min.y.floor() as i32;
        let y1 = b.max.y.floor() as i32;
        let z0 = b.min.z.floor() as i32;
        let z1 = b.max.z.floor() as i32;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    if crate::world::block::is_air_state(world.get_state_world(x, y, z)) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `Entity.isInWaterOrBubble` : bloc d'eau ou colonne de bulles à la
    /// position du projectile (même approximation que [`Self::in_water`]).
    fn is_in_water_or_bubble(&self, world: &World) -> bool {
        let block = world.get_block_world(
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        block == BLOCK_WATER
            || crate::minecraft_data::block_name(block) == "bubble_column"
    }

    /// `ShulkerBullet.checkDespawn` : `discard` en difficulté Peaceful
    /// (`World::difficulty == 0`). Appelé en tête de tick comme
    /// `ServerLevel.tickNonPassenger` (l. 327).
    pub fn check_despawn(&mut self, world: &World) {
        if world.difficulty == 0 {
            self.removed = true;
        }
    }

    /// `ShulkerBullet.hurt(DamageSource, float)` : projectile destructible —
    /// son `entity.shulker_bullet.hurt` (1.0, 1.0), 15 particules `CRIT`
    /// (paquet à dispersion 0,2) puis `destroy()`. Renvoie toujours vrai et
    /// ignore les dégâts (`p_37339_`). Câblé à l'attaque joueur via
    /// [`attack_shulker_bullets`].
    pub fn hurt(&mut self) -> bool {
        self.pending_sound = Some("entity.shulker_bullet.hurt");
        let pos = self.position;
        // `ShulkerBullet.hurt` : 15 `CRIT` (paquet : dispersion 0,2, vitesse 0).
        self.send_particle_packet(
            ProjectileParticleKind::Crit,
            pos.x,
            pos.y,
            pos.z,
            15,
            0.2,
            0.2,
            0.2,
            0.0,
        );
        self.shulker_destroy();
        true
    }

    /// `ShulkerBullet.destroy()` : `discard()` + `gameEvent(ENTITY_DAMAGE)`
    /// au centre du projectile (`ShulkerBullet.java:288-291`).
    fn shulker_destroy(&mut self) {
        self.removed = true;
        self.shulker_destroyed = true;
    }

    /// Le projectile de shulker vient d'être détruit par `destroy()` : vrai
    /// une fois, pour que l'app émette `GameEvent.ENTITY_DAMAGE`.
    pub fn take_shulker_destroyed(&mut self) -> bool {
        std::mem::take(&mut self.shulker_destroyed)
    }

    /// `ShulkerBullet.selectNextMoveDirection(Direction.Axis)` (l. 105-180).
    ///
    /// Cible le centre du corps (`getBbHeight() × 0.5` au-dessus des pieds)
    /// du joueur, ou le bloc sous le projectile si `target == None`. Si le
    /// centre du bloc cible est à plus de 2 blocs (`closerToCenterThan`),
    /// choisit une direction libre (hors axe courant) vers la cible, ou une
    /// direction aléatoire dégagée sur 5 essais ; sinon `None`. Met à jour
    /// `target_delta = normalisé(cible − pos) × 0.15` (ou zéro) et
    /// `flight_steps = 10 + nextInt(5) × 10`.
    pub fn select_next_move_direction(
        &mut self,
        world: &World,
        target: Option<&PlayerPhysics>,
        axis: Option<DirectionAxis>,
    ) {
        let target = target.map(|p| {
            (
                Vector3::new(p.position.x, p.position.y, p.position.z),
                p.player_height(),
            )
        });
        self.select_next_move_direction_at(world, target, axis);
    }

    /// Variante de [`Projectile::select_next_move_direction`] prenant la
    /// position et la hauteur d'une cible quelconque (joueur ou mob) :
    /// `d0 = height × 0.5` (Vanilla : `target.getY(0.5)`), `target_bp` centré
    /// sur la position puis `d1/d2/d3 = bp + 0.5` (avec `d2 += d0`).
    pub fn select_next_move_direction_at(
        &mut self,
        world: &World,
        target: Option<(Vector3<f32>, f32)>,
        axis: Option<DirectionAxis>,
    ) {
        let pos = self.position;
        let mut d0 = 0.5f64;
        let target_bp: (i32, i32, i32);
        let (mut d1, mut d2, mut d3): (f64, f64, f64);
        if let Some((tpos, theight)) = target {
            d0 = theight as f64 * 0.5;
            let tx = tpos.x as f64;
            let ty = tpos.y as f64 + d0;
            let tz = tpos.z as f64;
            target_bp = (tx.floor() as i32, ty.floor() as i32, tz.floor() as i32);
            d1 = target_bp.0 as f64 + 0.5;
            d2 = target_bp.1 as f64 + d0;
            d3 = target_bp.2 as f64 + 0.5;
        } else {
            let bp = block_pos(pos);
            target_bp = (bp.0, bp.1 - 1, bp.2);
            d1 = target_bp.0 as f64 + 0.5;
            d2 = target_bp.1 as f64 + d0;
            d3 = target_bp.2 as f64 + 0.5;
        }
        let cx = target_bp.0 as f64 + 0.5;
        let cy = target_bp.1 as f64 + 0.5;
        let cz = target_bp.2 as f64 + 0.5;
        let dist_sq = (pos.x as f64 - cx).powi(2)
            + (pos.y as f64 - cy).powi(2)
            + (pos.z as f64 - cz).powi(2);
        let mut direction: Option<Face> = None;
        if !(dist_sq < 4.0) {
            let bp1 = block_pos(pos);
            let mut list: Vec<Face> = Vec::new();
            if axis != Some(DirectionAxis::X) {
                if bp1.0 < target_bp.0
                    && is_empty_block(world, bp1.0 + 1, bp1.1, bp1.2)
                {
                    list.push(Face::East);
                } else if bp1.0 > target_bp.0
                    && is_empty_block(world, bp1.0 - 1, bp1.1, bp1.2)
                {
                    list.push(Face::West);
                }
            }
            if axis != Some(DirectionAxis::Y) {
                if bp1.1 < target_bp.1
                    && is_empty_block(world, bp1.0, bp1.1 + 1, bp1.2)
                {
                    list.push(Face::Up);
                } else if bp1.1 > target_bp.1
                    && is_empty_block(world, bp1.0, bp1.1 - 1, bp1.2)
                {
                    list.push(Face::Down);
                }
            }
            if axis != Some(DirectionAxis::Z) {
                if bp1.2 < target_bp.2
                    && is_empty_block(world, bp1.0, bp1.1, bp1.2 + 1)
                {
                    list.push(Face::South);
                } else if bp1.2 > target_bp.2
                    && is_empty_block(world, bp1.0, bp1.1, bp1.2 - 1)
                {
                    list.push(Face::North);
                }
            }
            // `Direction.getRandom(random)` est toujours tiré (même si la
            // liste n'est pas vide), comme Vanilla.
            let mut dir = face_from_vanilla_ordinal(rand_int(&mut self.rng, 6));
            if list.is_empty() {
                let mut i = 5;
                let mut n = dir.normal();
                while i > 0
                    && !is_empty_block(world, bp1.0 + n.0, bp1.1 + n.1, bp1.2 + n.2)
                {
                    dir = face_from_vanilla_ordinal(rand_int(&mut self.rng, 6));
                    n = dir.normal();
                    i -= 1;
                }
            } else {
                dir = list[rand_int(&mut self.rng, list.len() as u32) as usize];
            }
            direction = Some(dir);
            let n = dir.normal();
            d1 = pos.x as f64 + n.0 as f64;
            d2 = pos.y as f64 + n.1 as f64;
            d3 = pos.z as f64 + n.2 as f64;
        }
        self.shulker_move_direction = direction;
        let d6 = d1 - pos.x as f64;
        let d7 = d2 - pos.y as f64;
        let d4 = d3 - pos.z as f64;
        let d5 = (d6 * d6 + d7 * d7 + d4 * d4).sqrt();
        if d5 == 0.0 {
            self.target_delta = Vector3::new(0.0, 0.0, 0.0);
        } else {
            self.target_delta = Vector3::new(
                (d6 / d5 * SHULKER_BULLET_SPEED as f64) as f32,
                (d7 / d5 * SHULKER_BULLET_SPEED as f64) as f32,
                (d4 / d5 * SHULKER_BULLET_SPEED as f64) as f32,
            );
        }
        self.flight_steps = 10 + rand_int(&mut self.rng, 5) as i32 * 10;
    }

    /// `ShulkerBullet.tick` (ShulkerBullet.java:186-256).
    ///
    /// Côté serveur uniquement (le moteur n'a pas de tick client) : guidage
    /// vers `target_delta` (croissance ×1.025 bornée ±1, réponse ×0.2) ou
    /// gravité de repli 0.04 sans cible ; impact (`onHit` → `destroy` dans
    /// tous les cas) ; déplacement + `rotateTowardsMovement(0.5)` ; puis
    /// `flightSteps`/re-sélection sur bloc adjacent plein ou coordonnée
    /// alignée sur la cible.
    fn tick_shulker_bullet(
        &mut self,
        world: &World,
        player: Option<&PlayerPhysics>,
        mobs: &mut [Mob],
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) -> TickOutcome {
        self.check_despawn(world);
        if self.removed {
            return TickOutcome::None;
        }
        // `ShulkerBullet.finalTarget` : un mob ciblé est suivi par son uid
        // stable ; sans uid, la cible est le joueur (unique). Cible morte ou
        // absente → gravité de repli (`!isNoGravity()`), comme Vanilla.
        let target: Option<(Vector3<f32>, f32)> = if let Some(uid) = self.shulker_target_uid {
            mobs.iter()
                .find(|m| m.uid == uid && !m.is_dead())
                .map(|m| (m.position, m.height()))
        } else {
            player.map(|p| {
                (
                    Vector3::new(p.position.x, p.position.y, p.position.z),
                    p.player_height(),
                )
            })
        };
        if target.is_none() {
            // `finalTarget == null || !isAlive || spectator` : gravité de
            // repli (`!isNoGravity()`).
            self.velocity.y -= SHULKER_BULLET_FALL_GRAVITY;
        } else {
            self.target_delta = Vector3::new(
                (self.target_delta.x * SHULKER_BULLET_DELTA_GROWTH)
                    .clamp(-1.0, 1.0),
                (self.target_delta.y * SHULKER_BULLET_DELTA_GROWTH)
                    .clamp(-1.0, 1.0),
                (self.target_delta.z * SHULKER_BULLET_DELTA_GROWTH)
                    .clamp(-1.0, 1.0),
            );
            let v = self.velocity;
            self.velocity = v
                + Vector3::new(
                    (self.target_delta.x - v.x) * SHULKER_BULLET_VELOCITY_RESPONSE,
                    (self.target_delta.y - v.y) * SHULKER_BULLET_VELOCITY_RESPONSE,
                    (self.target_delta.z - v.z) * SHULKER_BULLET_VELOCITY_RESPONSE,
                );
        }
        // `ProjectileUtil.getHitResultOnMoveVector(this, this::canHitEntity)`.
        let from = Point3::new(self.position.x, self.position.y, self.position.z);
        let to = Point3::new(
            from.x + self.velocity.x,
            from.y + self.velocity.y,
            from.z + self.velocity.z,
        );
        let block_hit = self.clip_blocks(world, from, to);
        let segment_end = block_hit.map(|(pos, _, _, _)| pos).unwrap_or(to);
        let entity_hit = self.find_hit_entity(player, mobs, from, segment_end);
        let mut hit = false;
        if let Some(hit_entity) = entity_hit {
            self.shulker_hit_entity(hit_entity, mobs, on_hit_player);
            self.shulker_destroy();
            hit = true;
        } else if let Some((hit_pos, block_pos, _state, face)) = block_hit {
            // `ShulkerBullet.onHitBlock` : 2 particules `EXPLOSION`
            // (dispersion 0,2, vitesse 0) + son, puis `onHit` → `destroy()`.
            let pos = self.position;
            self.send_particle_packet(
                ProjectileParticleKind::Explosion,
                pos.x,
                pos.y,
                pos.z,
                2,
                0.2,
                0.2,
                0.2,
                0.0,
            );
            self.record_block_hit(hit_pos, block_pos, face);
            self.pending_sound = Some("entity.shulker_bullet.hit");
            self.shulker_destroy();
            hit = true;
        }
        // `checkInsideBlocks()` non modélisé (cf. en-tête).
        self.position += self.velocity;
        self.rotate_towards_movement(0.5);
        // `ShulkerBullet.tick` branche cliente : `END_ROD` à l'ancienne
        // position (`setPos` puis `getX() - vec31.x`, `+0.15` en Y).
        let old = self.position - self.velocity;
        self.push_particle(
            ProjectileParticleKind::EndRod,
            Vector3::new(old.x, old.y + 0.15, old.z),
            Vector3::new(0.0, 0.0, 0.0),
        );
        if let Some(target) = target {
            if self.flight_steps > 0 {
                self.flight_steps -= 1;
                if self.flight_steps == 0 {
                    let axis = self.shulker_move_direction.map(face_axis);
                    self.select_next_move_direction_at(world, Some(target), axis);
                }
            }
            if let Some(dir) = self.shulker_move_direction {
                let bp = block_pos(self.position);
                let axis = face_axis(dir);
                let n = dir.normal();
                if loaded_and_can_stand_on(
                    world,
                    bp.0 + n.0,
                    bp.1 + n.1,
                    bp.2 + n.2,
                ) {
                    self.select_next_move_direction_at(world, Some(target), Some(axis));
                } else {
                    let tbp = block_pos(Vector3::new(
                        target.0.x,
                        target.0.y,
                        target.0.z,
                    ));
                    let aligned = match axis {
                        DirectionAxis::X => bp.0 == tbp.0,
                        DirectionAxis::Y => bp.1 == tbp.1,
                        DirectionAxis::Z => bp.2 == tbp.2,
                    };
                    if aligned {
                        self.select_next_move_direction_at(world, Some(target), Some(axis));
                    }
                }
            }
        }
        self.age += 1;
        if hit {
            TickOutcome::Hit
        } else {
            TickOutcome::None
        }
    }

    /// `ShulkerBullet.onHitEntity` : 4.0 dégâts `mobProjectile` ; si `hurt`
    /// réussit, Lévitation 200 ticks (amplificateur 0, `ambient = false`,
    /// particules/icône visibles) — appliquée directement au mob ou publiée
    /// pour le joueur via [`ArrowHitEffects`] (même canal que Glowing). Le
    /// recul 0.4 est `LivingEntity.hurt` (appliqué si les dégâts passent).
    fn shulker_hit_entity(
        &mut self,
        hit: EntityHit,
        mobs: &mut [Mob],
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) {
        let levitation = || ActiveEffect {
            id: "minecraft:levitation".to_string(),
            amplifier: 0,
            duration: SHULKER_BULLET_LEVITATION_DURATION,
            ambient: false,
            show_particles: true,
            show_icon: true,
        };
        match hit {
            EntityHit::Mob(i) => {
                let victim = Vector3::new(
                    mobs[i].position.x,
                    mobs[i].position.y,
                    mobs[i].position.z,
                );
                let (dx, dz) = self.knockback_dir(victim);
                if self.owner == ProjectileOwner::Player {
                    mobs[i].mark_hurt_by_player();
                }
                if mobs[i].hurt_from_shulker_bullet(SHULKER_BULLET_DAMAGE) {
                    if self.owner == ProjectileOwner::Mob {
                        if let Some(oi) = self.owner_index {
                            if let Some(owner_uid) = mobs.get(oi).map(|m| m.uid) {
                                mobs[i].credit_mob_attacker(oi, EntityId::mob(owner_uid));
                            }
                        }
                    }
                    // `ShulkerBullet.onHitEntity` : `doEnchantDamageEffects`
                    // après un `hurt` réussi (Épines de la victime contre le
                    // shulker tireur).
                    self.mob_thorns_after_projectile_hit(mobs, i);
                    mobs[i].velocity = knockback_velocity_with_resistance(
                        mobs[i].velocity,
                        mobs[i].on_ground,
                        0.4,
                        mobs[i].knockback_resistance(),
                        dx,
                        dz,
                    );
                    mobs[i].add_effect(levitation());
                }
            }
            EntityHit::Player => {
                let pos = self.position;
                let (dx, dz) = self.knockback_dir(pos);
                if on_hit_player(
                    SHULKER_BULLET_DAMAGE,
                    Vector3::new(dx, 0.0, dz),
                    false,
                ) {
                    self.player_arrow_effects = Some(ArrowHitEffects {
                        effects: vec![levitation()],
                        ..ArrowHitEffects::default()
                    });
                }
            }
        }
    }

    /// `ProjectileUtil.rotateTowardsMovement(this, f)` (ProjectileUtil.java:
    /// 113-137) :
    /// `yRot = atan2(v.z, v.x) + 90°`, `xRot = atan2(horiz, v.y) − 90°`,
    /// ramène `xRotO`/`yRotO` à ±180° de la cible puis interpole de `f`.
    fn rotate_towards_movement(&mut self, factor: f32) {
        let v = self.velocity;
        if v.magnitude2() == 0.0 {
            return;
        }
        let d0 = (v.x * v.x + v.z * v.z).sqrt();
        let target_yaw = v.z.atan2(v.x).to_degrees() + 90.0;
        let target_pitch = d0.atan2(v.y).to_degrees() - 90.0;
        let mut prev_yaw = self.prev_yaw;
        while target_yaw - prev_yaw < -180.0 {
            prev_yaw -= 360.0;
        }
        while target_yaw - prev_yaw >= 180.0 {
            prev_yaw += 360.0;
        }
        let mut prev_pitch = self.prev_pitch;
        while target_pitch - prev_pitch < -180.0 {
            prev_pitch -= 360.0;
        }
        while target_pitch - prev_pitch >= 180.0 {
            prev_pitch += 360.0;
        }
        self.yaw = prev_yaw + (target_yaw - prev_yaw) * factor;
        self.pitch = prev_pitch + (target_pitch - prev_pitch) * factor;
    }

    /// `FireworkRocketEntity.tick`, branche `isAttachedToEntity` (l. 93-119) :
    /// en vol plané, le joueur est accéléré le long de son regard
    /// (`Δv = look × 0.1 + (look × 1.5 − v) × 0.5`), puis la fusée suit sa
    /// position et sa vitesse. Explose en fin de vie (dégâts au joueur porté
    /// par l'app via `take_firework_explosion`).
    pub fn tick_attached(&mut self, player: &mut PlayerPhysics) -> TickOutcome {
        if self.removed {
            return TickOutcome::None;
        }
        self.prev_position = self.position;
        self.prev_yaw = self.yaw;
        self.prev_pitch = self.pitch;
        if player.fall_flying {
            let look = player.camera.forward_vector();
            let v = player.velocity;
            player.velocity = Vector3::new(
                v.x + look.x * 0.1 + (look.x * 1.5 - v.x) * 0.5,
                v.y + look.y * 0.1 + (look.y * 1.5 - v.y) * 0.5,
                v.z + look.z * 0.1 + (look.z * 1.5 - v.z) * 0.5,
            );
        }
        // `getHandHoldingItemAngle` vaut ZERO hors vol plané ; en vol plané le
        // décalage de main n'est pas modélisé (écart documenté).
        self.position = Vector3::new(player.position.x, player.position.y, player.position.z);
        self.velocity = player.velocity;
        if self.age == 0 {
            self.launch_sound_due = true;
        }
        self.age += 1;
        if self.age > self.lifetime {
            self.start_firework_explosion();
            return TickOutcome::Expired;
        }
        TickOutcome::None
    }

    /// `FireworkRocketEntity.explode` (l. 153-158) + `dealExplosionDamage`
    /// (l. 184-222) : publie l'événement puis retire l'entité
    /// (`broadcastEntityEvent(17)` + `discard`).
    fn start_firework_explosion(&mut self) {
        let (strength, fireworks) = match &self.fireworks {
            Some(fw) if fw.has_explosion() => {
                (5.0 + (fw.explosions.len() as f32) * 2.0, Some(fw.clone()))
            }
            _ => (0.0, None),
        };
        self.explosion = Some(FireworkExplosionEvent {
            center: self.position,
            motion: self.velocity,
            strength,
            attached_to_player: self.attached_to_player,
            fireworks,
        });
        self.removed = true;
    }

    /// Explosion produite depuis le dernier tick (consommée une fois).
    pub fn take_firework_explosion(&mut self) -> Option<FireworkExplosionEvent> {
        self.explosion.take()
    }

    /// `FireworkRocketEntity.dealExplosionDamage`, force `f` : 0 sans
    /// `Explosions`, sinon `5 + 2 × len` (l. 185-191).
    pub fn firework_strength(&self) -> f32 {
        match &self.fireworks {
            Some(fw) if fw.has_explosion() => 5.0 + (fw.explosions.len() as f32) * 2.0,
            _ => 0.0,
        }
    }

    /// Son de lancement dû (`life == 0`, l. 138-140), consommé au passage.
    pub fn take_launch_sound(&mut self) -> bool {
        std::mem::take(&mut self.launch_sound_due)
    }

    /// `AbstractArrow.onHitBlock` (l. 391-406) : `delta = impact − position`,
    /// position reculée de 0.05 le long de l'impact, `inGround`, secousse 7,
    /// critique et percement annulés (`setPierceLevel(0)` +
    /// `resetPiercedEntities()`), `knockback` conservé.
    fn on_hit_block(&mut self, hit_pos: Point3<f32>, state: u16) {
        self.last_block_state = Some(state);
        let delta = Vector3::new(
            hit_pos.x - self.position.x,
            hit_pos.y - self.position.y,
            hit_pos.z - self.position.z,
        );
        let len = delta.magnitude();
        if len > 1.0e-6 {
            let back = delta / len * 0.05;
            self.position -= back;
        }
        self.velocity = delta;
        self.in_ground = true;
        self.shake_time = ARROW_SHAKE_TICKS;
        self.crit = false;
        // `AbstractArrow.onHitBlock` : `setPierceLevel(0)` et
        // `resetPiercedEntities()` (le recul Punch n'est pas réinitialisé).
        self.pierce_level = 0;
        self.pierced_mobs.clear();
        self.pierced_player = false;
        self.crossbow_killed_mobs.clear();
        self.shot_from_crossbow = false;
    }

    /// `EnchantmentHelper.doPostHurtEffects(victime, tireur)` pour **Épines**
    /// après qu'une flèche ou un trident a blessé un mob (uniquement si
    /// `hurt` a réussi, comme `AbstractArrow.onHitEntity` l. 334-337) :
    ///   · tireur `Mob` identifié (`owner_index`) → riposte `thorns(victime)`
    ///     sur le tireur via `hurt_from_mob_entity` ;
    ///   · tireur `Player` → la blessure au joueur (source `thorns`, entité
    ///     victime) est publiée dans [`take_pending_thorns_on_player`] car
    ///     `PlayerHealth` vit dans l'app ; la pièce d'armure tirée de la
    ///     victime subit `hurtAndBreak(2)` dans tous les cas.
    fn mob_thorns_after_projectile_hit(&mut self, mobs: &mut [Mob], victim: usize) {
        if !matches!(self.owner, ProjectileOwner::Player | ProjectileOwner::Mob) {
            return;
        }
        let procs = mobs[victim].thorns_post_hurt();
        if procs.is_empty() {
            return;
        }
        let victim_kind = mobs[victim].kind;
        let victim_uid = mobs[victim].uid;
        for proc in &procs {
            if proc.damage <= 0 {
                continue;
            }
            match (self.owner, self.owner_index) {
                (ProjectileOwner::Mob, Some(oi)) if oi != victim => {
                    if let Some(attacker) = mobs.get_mut(oi) {
                        attacker.hurt_from_mob_entity(
                            proc.damage as f32,
                            victim_kind,
                            victim,
                            EntityId::mob(victim_uid),
                        );
                    }
                }
                (ProjectileOwner::Player, _) => {
                    PENDING_THORNS_ON_PLAYER.with(|slot| {
                        slot.borrow_mut().push((proc.damage as f32, victim_kind))
                    });
                }
                _ => {}
            }
        }
        for proc in &procs {
            if let Some(armor_index) = proc.armor_slot {
                mobs[victim].damage_thorns_armor(armor_index);
            }
        }
    }

    /// `AbstractArrow.onHitEntity` (l. 284-389) : dégâts `hit_damage`, recul
    /// `LivingEntity.knockback(0.4)` depuis le tireur, `push` si `knockback > 0`,
    /// percement (entités ignorées via `pierced_mobs`/`pierced_player`,
    /// `discard` dès qu'une entité supplémentaire est rencontrée après
    /// `pierce_level + 1` entités blessées, `discard` sinon à `pierce_level ==
    /// 0`), effets de flèche trempée/spectrale (`doPostHurtEffects`). Si
    /// `hurt` échoue : rebond `×−0.1` (l. 375-387), sans effet de potion.
    fn on_hit_entity(
        &mut self,
        hit: EntityHit,
        mobs: &mut [Mob],
        player: Option<&PlayerPhysics>,
        on_hit_player: &mut dyn FnMut(f32, Vector3<f32>, bool) -> bool,
    ) -> TickOutcome {
        match hit {
            EntityHit::Mob(i) => {
                // `Raider.die` lit `DamageSource.getEntity() instanceof Player` :
                // une flèche/trident du joueur crédite la mise à mort.
                if self.owner == ProjectileOwner::Player {
                    mobs[i].mark_hurt_by_player();
                }
                if self.kind == ProjectileKind::Potion {
                    self.potion_hit(None, Some(EntityHit::Mob(i)), mobs, player);
                    self.removed = true;
                    return TickOutcome::Hit;
                }
                let victim =
                    Vector3::new(mobs[i].position.x, mobs[i].position.y, mobs[i].position.z);
                let (dx, dz) = self.knockback_dir(victim);
                // `ThrownTrident.onHitEntity` : dégâts fixes 8 + Impaling
                // (`getDamageBonus`, `2.5 × niveau` contre `MobType.WATER`),
                // `dealtDamage = true`, plus aucun impact ensuite, et éclair
                // Channeling si l'app confirme l'orage.
                if self.kind == ProjectileKind::Trident {
                    let mut damage = TRIDENT_BASE_DAMAGE;
                    if is_aquatic_kind(mobs[i].kind) {
                        damage += self.impaling as f32 * 2.5;
                    }
                    self.dealt_damage = true;
                    if self.channeling {
                        CHANNELING_STRIKES.with(|slot| {
                            slot.borrow_mut().push([
                                mobs[i].position.x,
                                mobs[i].position.y,
                                mobs[i].position.z,
                            ])
                        });
                    }
                    let blocked = mobs[i].kind == MobKind::Shulker && mobs[i].is_shulker_closed();
                    let hurt_ok = !blocked
                        && hurt_mob_by_projectile(
                            mobs,
                            i,
                            damage,
                            self.owner,
                            self.owner_kind,
                            self.owner_index,
                        );
                    if hurt_ok {
                        self.mob_thorns_after_projectile_hit(mobs, i);
                    }
                    let v = knockback_velocity_with_resistance(
                        mobs[i].velocity,
                        mobs[i].on_ground,
                        0.4,
                        mobs[i].knockback_resistance(),
                        dx,
                        dz,
                    );
                    mobs[i].velocity = v;
                    self.velocity = Vector3::new(
                        self.velocity.x * -0.01,
                        self.velocity.y * -0.1,
                        self.velocity.z * -0.01,
                    );
                    return TickOutcome::Hit;
                }
                if self.kind.is_arrow() {
                    // `AbstractArrow.onHitEntity` (l. 293-305) : avec
                    // PierceLevel > 0, la flèche ignore les entités déjà
                    // touchées et se retire quand `pierced.size() >=
                    // pierceLevel + 1` (avant d'infliger les dégâts). Le jet
                    // de critique (`hit_damage`) suit cette vérification,
                    // comme Vanilla (l. 289-311).
                    let piercing = self.pierce_level > 0;
                    if piercing {
                        if self.pierced_mobs.len() as i32 >= self.pierce_level + 1 {
                            self.removed = true;
                            return TickOutcome::Hit;
                        }
                        self.pierced_mobs.push(i);
                    }
                    let damage = self.hit_damage();
                    // `AbstractArrow.onHitEntity` (l. 317-327) : une flèche
                    // enflammée embrase la cible 5 s **avant** `hurt` (sauf
                    // enderman) ; si `hurt` échoue, `remainingFireTicks` est
                    // restauré (`int k = ...`). `setSecondsOnFire(5)` =
                    // 100 ticks, cumulé au maximum avec la brûlure en cours.
                    let ignite = self.is_on_fire() && mobs[i].kind != MobKind::Enderman;
                    let previous_fire = mobs[i].fire_ticks;
                    if ignite {
                        mobs[i].set_seconds_on_fire(5);
                    }
                    let blocked = mobs[i].kind == MobKind::Shulker && mobs[i].is_shulker_closed();
                    let hurt_ok = !blocked
                        && hurt_mob_by_projectile(
                            mobs,
                            i,
                            damage,
                            self.owner,
                            self.owner_kind,
                            self.owner_index,
                        );
                    if hurt_ok {
                        self.mob_thorns_after_projectile_hit(mobs, i);
                        let v = knockback_velocity_with_resistance(
                            mobs[i].velocity,
                            mobs[i].on_ground,
                            0.4,
                            mobs[i].knockback_resistance(),
                            dx,
                            dz,
                        );
                        mobs[i].velocity = v;
                        self.push_knockback(mobs, i);
                        // `Arrow.doPostHurtEffects` / `SpectralArrow` :
                        // effets de la flèche trempée ou Glowing 200 ticks.
                        if self.kind == ProjectileKind::SpectralArrow {
                            mobs[i].add_effect(ActiveEffect {
                                id: "minecraft:glowing".to_string(),
                                amplifier: 0,
                                duration: self.spectral_duration,
                                ambient: false,
                                show_particles: true,
                                show_icon: true,
                            });
                        } else if self.arrow_potion.is_some() {
                            let effects = self.arrow_potion_effects();
                            apply_arrow_effects_to_mob(&mut mobs[i], &effects);
                        }
                        // `AbstractArrow.onHitEntity` (l. 357-368) :
                        // - flèche perceuse : la victime morte entre dans
                        //   `piercedAndKilledEntities` ;
                        // - `shotFromCrossbow` du joueur : déclenche
                        //   `KILLED_BY_CROSSBOW` avec la liste cumulée
                        //   (`piercedAndKilledEntities`) ou la victime seule
                        //   sans percement.
                        if !mobs[i].is_alive() {
                            if piercing {
                                self.crossbow_killed_mobs.push(i);
                            }
                            if self.shot_from_crossbow
                                && self.owner == ProjectileOwner::Player
                            {
                                let victims = if piercing {
                                    self.crossbow_killed_mobs.clone()
                                } else {
                                    vec![i]
                                };
                                self.pending_crossbow_kill_events.push(victims);
                            }
                        }
                        if !piercing {
                            // `AbstractArrow.onHitEntity` (l. 334-337) :
                            // flèche/speciale sans PierceLevel → +1 flèche
                            // plantée (`LivingEntity.setArrowCount`).
                            mobs[i].arrow_count += 1;
                            self.removed = true;
                        }
                        TickOutcome::Hit
                    } else {
                        if ignite {
                            mobs[i].fire_ticks = previous_fire;
                        }
                        self.bounce();
                        TickOutcome::Hit
                    }
                } else {
                    // `Snowball.onHitEntity` (l. 50-55) : 0 dégât (3 sur un
                    // blaze) ; `ThrownEgg.onHitEntity` : 0 dégât. Le recul de
                    // `hurt` (0.4) s'applique quand même (LivingEntity.hurt
                    // renvoie vrai à 0 dégât, l. 1165/1182) — le moteur n'a pas
                    // de `hurt` à 0 dégât, il est appliqué directement.
                    let dmg = if self.kind == ProjectileKind::Snowball
                        && mobs[i].kind == MobKind::Blaze
                    {
                        3.0
                    } else {
                        0.0
                    };
                    if dmg > 0.0 {
                        hurt_mob_by_projectile(
                            mobs,
                            i,
                            dmg,
                            self.owner,
                            self.owner_kind,
                            self.owner_index,
                        );
                    }
                    let v = knockback_velocity_with_resistance(
                        mobs[i].velocity,
                        mobs[i].on_ground,
                        0.4,
                        mobs[i].knockback_resistance(),
                        dx,
                        dz,
                    );
                    mobs[i].velocity = v;
                    self.record_throwable_hit();
                    self.removed = true;
                    TickOutcome::Hit
                }
            }
            EntityHit::Player => {
                if self.kind == ProjectileKind::Potion {
                    self.potion_hit(None, Some(EntityHit::Player), mobs, player);
                    self.removed = true;
                    return TickOutcome::Hit;
                }
                let pos = self.position;
                let (dx, dz) = self.knockback_dir(pos);
                // `ThrownTrident.onHitEntity` (l. 107-151) : dégâts fixes 8
                // (`TRIDENT_BASE_DAMAGE`, pas `hit_damage` de `AbstractArrow`),
                // `dealtDamage = true`, vitesse ×(−0.01, −0.1, −0.01) même si
                // `hurt` échoue, jamais retiré à l'impact d'entité.
                if self.kind == ProjectileKind::Trident {
                    self.dealt_damage = true;
                    if self.channeling {
                        let at = player
                            .map(|p| [p.position.x, p.position.y, p.position.z])
                            .unwrap_or([pos.x, pos.y, pos.z]);
                        CHANNELING_STRIKES
                            .with(|slot| slot.borrow_mut().push(at));
                    }
                    let _applied =
                        on_hit_player(TRIDENT_BASE_DAMAGE, Vector3::new(dx, 0.0, dz), false);
                    self.velocity = Vector3::new(
                        self.velocity.x * -0.01,
                        self.velocity.y * -0.1,
                        self.velocity.z * -0.01,
                    );
                    return TickOutcome::Hit;
                }
                let is_arrow = self.kind.is_arrow();
                // `AbstractArrow.onHitEntity` (l. 293-305 / 372) : avec
                // PierceLevel > 0, l'ID du joueur rejoint les entités ignorées
                // (`pierced_player`) et la flèche continue son vol au lieu
                // d'être retirée ; une seule cible joueur existe dans le
                // moteur, elle n'est donc jamais retouchée.
                let piercing = is_arrow && self.pierce_level > 0;
                if piercing {
                    if self.pierced_player {
                        self.removed = true;
                        return TickOutcome::Hit;
                    }
                    self.pierced_player = true;
                }
                // Lancés : 0 dégât (`ThrownEgg.onHitEntity` / `Snowball.onHitEntity`)
                // mais recul ; `onHit` les retire **toujours** (Snowball.java:57-64).
                let damage = if is_arrow { self.hit_damage() } else { 0.0 };
                let on_fire = is_arrow && self.is_on_fire();
                let applied = on_hit_player(damage, Vector3::new(dx, 0.0, dz), on_fire);
                if !is_arrow {
                    self.record_throwable_hit();
                    self.removed = true;
                } else if applied {
                    // Effets de flèche trempée/spectrale pour le joueur : mis
                    // en file pour que l'app les applique avec `PlayerHealth`
                    // et `worlds.effects`.
                    if self.kind == ProjectileKind::SpectralArrow {
                        self.player_arrow_effects = Some(ArrowHitEffects {
                            effects: vec![ActiveEffect {
                                id: "minecraft:glowing".to_string(),
                                amplifier: 0,
                                duration: self.spectral_duration,
                                ambient: false,
                                show_particles: true,
                                show_icon: true,
                            }],
                            ..ArrowHitEffects::default()
                        });
                    } else if self.kind == ProjectileKind::Arrow
                        && self.arrow_potion.is_some()
                    {
                        let mut impact = ArrowHitEffects::default();
                        for effect in self.arrow_potion_effects() {
                            let Some(name) = effect.name() else {
                                continue;
                            };
                            if effect.is_instant() {
                                if name == "saturation" {
                                    impact.saturation = effect.amplifier.max(0) + 1;
                                    continue;
                                }
                                let (dmg, heal) = instant_effect_values(
                                    name,
                                    effect.amplifier,
                                    1.0,
                                    false,
                                );
                                impact.damage += dmg;
                                impact.heal += heal;
                            } else {
                                impact.effects.push(ActiveEffect {
                                    id: format!("minecraft:{name}"),
                                    amplifier: effect.amplifier,
                                    duration: effect.duration,
                                    ambient: effect.ambient,
                                    show_particles: effect.show_particles,
                                    show_icon: effect.show_icon,
                                });
                            }
                        }
                        self.player_arrow_effects = Some(impact);
                    }
                    if !piercing {
                        self.removed = true;
                    }
                } else {
                    self.bounce();
                }
                TickOutcome::Hit
            }
        }
    }

    /// `ThrownPotion.onHit` (l.82-103) : eau (`applyWater`, l.105-125) ou
    /// potion à effets (`applySplash`, l.127-163 / `makeAreaOfEffectCloud`,
    /// l.165-188).
    ///
    /// Les effets des mobs sont appliqués ici (le registre de mobs est
    /// disponible) ; ceux du joueur sont publiés dans [`PotionImpact`] car son
    /// état (`PlayerHealth`) vit dans l'app.
    fn potion_hit(
        &mut self,
        block: Option<((i32, i32, i32), (i32, i32, i32))>,
        direct: Option<EntityHit>,
        mobs: &mut [Mob],
        player: Option<&PlayerPhysics>,
    ) {
        let Some(contents) = self.potion.clone() else {
            return;
        };
        let origin = self.position;
        let effects = contents.effects();
        let water = contents.is_water();
        let mut impact = PotionImpact {
            position: origin,
            block,
            color: contents.color(),
            instant_event: contents.has_instant_effects(),
            water,
            lingering: false,
            player_effects: Vec::new(),
            player_damage: 0.0,
            player_heal: 0.0,
            player_extinguish: false,
        };

        if water {
            // `WATER_SENSITIVE_OR_ON_FIRE` puis `distanceToSqr < 16`.
            let area = splash_area(origin);
            for mob in mobs.iter_mut() {
                if mob.is_dead() || !area.intersects(&mob.aabb()) {
                    continue;
                }
                let d0 = (mob.position - origin).magnitude2();
                if d0 >= SPLASH_RANGE_SQ {
                    continue;
                }
                if is_water_sensitive_kind(mob.kind) {
                    mob.hurt_kind(
                        WATER_SPLASH_DAMAGE,
                        crate::entity::mob::DamageKind::Water,
                    );
                }
                // Les mobs du moteur n'ont pas d'état `remainingFireTicks` :
                // l'extinction ne concerne que le joueur (documenté).
            }
            if let Some(p) = player {
                if p.aabb().intersects(&area) {
                    let d0 = point_distance_sq(p.position, origin);
                    if d0 < SPLASH_RANGE_SQ {
                        impact.player_extinguish = true;
                    }
                }
            }
        } else if !effects.is_empty() {
            if contents.lingering {
                self.make_area_effect_cloud(&contents, &effects);
                impact.lingering = true;
            } else {
                let area = splash_area(origin);
                for (i, mob) in mobs.iter_mut().enumerate() {
                    if mob.is_dead() || !area.intersects(&mob.aabb()) {
                        continue;
                    }
                    let d0 = (mob.position - origin).magnitude2();
                    if d0 >= SPLASH_RANGE_SQ {
                        continue;
                    }
                    let d1 = if direct == Some(EntityHit::Mob(i)) {
                        1.0
                    } else {
                        1.0 - d0.sqrt() / SPLASH_RANGE
                    };
                    for effect in &effects {
                        apply_potion_effect_to_mob(mob, effect, d1);
                    }
                }
                if let Some(p) = player {
                    if p.aabb().intersects(&area) {
                        let d0 = point_distance_sq(p.position, origin);
                        if d0 < SPLASH_RANGE_SQ {
                            let d1 = if direct == Some(EntityHit::Player) {
                                1.0
                            } else {
                                1.0 - d0.sqrt() / SPLASH_RANGE
                            };
                            for effect in &effects {
                                apply_potion_effect_to_player(effect, d1, &mut impact);
                            }
                        }
                    }
                }
            }
        }

        self.potion_impact = Some(impact);
    }

    /// `ThrownPotion.makeAreaOfEffectCloud` (l.165-188) : rayon 3,
    /// `radiusOnUse = -0.5`, attente 10, `radiusPerTick = -rayon/durée`,
    /// potion de base (durée / 4) puis effets personnalisés, couleur forcée.
    fn make_area_effect_cloud(&mut self, contents: &PotionContents, _effects: &[PotionEffectInstance]) {
        use crate::entity::boss::{push_area_effect_cloud, AreaEffectCloud, CloudEffect};
        let seed = rand_int(&mut self.rng, u32::MAX - 1) + 1;
        let mut cloud = AreaEffectCloud::new(self.position, seed);
        cloud.set_radius(LINGERING_RADIUS);
        cloud.set_radius_on_use(LINGERING_RADIUS_ON_USE);
        cloud.set_wait_time(LINGERING_WAIT_TIME);
        cloud.set_radius_per_tick(-cloud.radius() / cloud.duration() as f32);
        // `setPotion(potion)` : la potion de base est portée par le nuage
        // (`mapDuration(d / 4)` appliqué à chaque application dans `tick`),
        // les effets personnalisés sont ajoutés tels quels.
        cloud.set_potion(Some(contents.potion.as_str()));
        for effect in &contents.custom_effects {
            let name = effect.name().unwrap_or("");
            cloud.add_effect(CloudEffect {
                id: format!("minecraft:{name}"),
                amplifier: effect.amplifier,
                duration: effect.duration,
                ambient: effect.ambient,
                visible: effect.show_particles,
                instant: effect.is_instant(),
                color: mob_effect_color(effect.effect_id),
            });
        }
        if let Some(color) = contents.custom_color {
            cloud.set_fixed_color((color as u32) & 0x00FF_FFFF);
        }
        push_area_effect_cloud(cloud);
    }

    /// Enregistre un impact bloc du tick (`Projectile.onHitBlock`) avec les
    /// attributs du projectile nécessaires aux hooks `onProjectileHit`.
    fn record_block_hit(&mut self, hit_pos: Point3<f32>, block_pos: (i32, i32, i32), face: Face) {
        self.block_hit = Some(ProjectileBlockHit {
            pos: block_pos,
            normal: face.normal(),
            face,
            hit_point: [hit_pos.x, hit_pos.y, hit_pos.z],
            on_fire: self.is_on_fire(),
            speed: self.velocity.magnitude(),
            kind: self.kind,
            channeling: self.channeling,
        });
    }

    /// Impact de potion produit depuis le dernier tick (consommé une fois).
    /// Impact bloc du tick (`Projectile.onHitBlock`) pour l'app
    /// (`TntBlock.onProjectileHit`, `CampfireBlock.onProjectileHit`, …).
    pub fn take_block_hit(&mut self) -> Option<ProjectileBlockHit> {
        self.block_hit.take()
    }

    pub fn take_potion_impact(&mut self) -> Option<PotionImpact> {
        self.potion_impact.take()
    }

    /// `push` additif de l'enchantement Punch (l. 339-345) : horizontal
    /// `knockback × 0.6` + 0.1 vertical, seulement si `knockback > 0`.
    fn push_knockback(&self, mobs: &mut [Mob], i: usize) {
        if self.knockback <= 0 {
            return;
        }
        let horiz = (self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z).sqrt();
        if horiz < 1.0e-6 {
            return;
        }
        let s = self.knockback as f32 * 0.6;
        mobs[i].velocity.x += self.velocity.x / horiz * s;
        mobs[i].velocity.z += self.velocity.z / horiz * s;
        mobs[i].velocity.y += 0.1;
    }

    /// Recul de `hurt` : direction du **tireur** vers la victime (l. 1137-1145).
    fn knockback_dir(&self, victim: Vector3<f32>) -> (f32, f32) {
        let (mut dx, mut dz) = (self.owner_pos.x - victim.x, self.owner_pos.z - victim.z);
        if dx * dx + dz * dz < 1.0e-4 {
            // Repli documenté (Vanilla randomise) : direction opposée à la vitesse.
            dx = -self.velocity.x;
            dz = -self.velocity.z;
            if dx * dx + dz * dz < 1.0e-4 {
                dx = 1.0;
            }
        }
        (dx, dz)
    }

    /// Rebond d'un impact refusé (`onHitEntity` l. 375-387) : `×−0.1`, demi-tour.
    fn bounce(&mut self) {
        self.velocity *= -0.1;
        self.yaw += 180.0;
        if self.velocity.magnitude2() < 1.0e-7 {
            self.removed = true;
        }
    }

    /// `startFalling` (l. 250-255) : la flèche plantée retombe si son bloc a
    /// disparu, vélocité amortie ×`rand(0..0.2)` par axe, `life` remis à 0.
    fn start_falling(&mut self) {
        self.in_ground = false;
        self.velocity = Vector3::new(
            self.velocity.x * rand01(&mut self.rng) * 0.2,
            self.velocity.y * rand01(&mut self.rng) * 0.2,
            self.velocity.z * rand01(&mut self.rng) * 0.2,
        );
        self.life = 0;
    }

    /// `AbstractArrow.shouldFall` (l. 246-248) : `Level.noCollision` de la
    /// boîte `AABB(pos, pos).inflate(0.06)`.
    fn should_fall(&self, world: &World) -> bool {
        let r = 0.06;
        let min = Point3::new(
            self.position.x - r,
            self.position.y - r,
            self.position.z - r,
        );
        let max = Point3::new(
            self.position.x + r,
            self.position.y + r,
            self.position.z + r,
        );
        for x in min.x.floor() as i32..=max.x.floor() as i32 {
            for y in min.y.floor() as i32..=max.y.floor() as i32 {
                for z in min.z.floor() as i32..=max.z.floor() as i32 {
                    for b in block_collision_boxes_for_state_at(world, x, y, z) {
                        let bmin = (x as f32 + b[0], y as f32 + b[1], z as f32 + b[2]);
                        let bmax = (x as f32 + b[3], y as f32 + b[4], z as f32 + b[5]);
                        if min.x < bmax.0
                            && max.x > bmin.0
                            && min.y < bmax.1
                            && max.y > bmin.1
                            && min.z < bmax.2
                            && max.z > bmin.2
                        {
                            return false; // une collision soutient la flèche
                        }
                    }
                }
            }
        }
        true
    }

    /// Position dans une forme de collision du bloc courant (l. 133-147,
    /// `AABB.contains` : bornes `[min, max[`).
    fn inside_block(&self, world: &World) -> bool {
        let x = self.position.x.floor() as i32;
        let y = self.position.y.floor() as i32;
        let z = self.position.z.floor() as i32;
        block_collision_boxes_for_state_at(world, x, y, z)
            .iter()
            .any(|b| {
                self.position.x >= x as f32 + b[0]
                    && self.position.x < x as f32 + b[3]
                    && self.position.y >= y as f32 + b[1]
                    && self.position.y < y as f32 + b[4]
                    && self.position.z >= z as f32 + b[2]
                    && self.position.z < z as f32 + b[5]
            })
    }

    /// `isInWater` (approché : bloc d'eau au centre, comme `ItemEntity`).
    fn in_water(&self, world: &World) -> bool {
        world.get_block_world(
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        ) == BLOCK_WATER
    }

    /// `Projectile.updateRotation` (l. 179-184) : la rotation suit la vitesse,
    /// lissée à 0.2 (`lerpRotation`).
    fn update_rotation(&mut self, v: Vector3<f32>) {
        let horiz = (v.x * v.x + v.z * v.z).sqrt();
        let target_yaw = v.x.atan2(v.z).to_degrees();
        let target_pitch = v.y.atan2(horiz).to_degrees();
        self.yaw = lerp_rotation(self.yaw, target_yaw);
        self.pitch = lerp_rotation(self.pitch, target_pitch);
    }

    /// `level.clip(from, to, ClipContext.Block.COLLIDER, Fluid.NONE)` : première
    /// forme de **collision** rencontrée. Le raycast du moteur inclut les
    /// contours d'interaction (torche, plaque…) : ils sont traversés comme en
    /// Vanilla (`COLLIDER` ignore les formes vides).
    fn clip_blocks(
        &self,
        world: &World,
        from: Point3<f32>,
        to: Point3<f32>,
    ) -> Option<(Point3<f32>, (i32, i32, i32), u16, Face)> {
        let delta = to - from;
        let dist = delta.magnitude();
        if dist < 1.0e-6 {
            return None;
        }
        let dir = delta / dist;
        let mut origin = from;
        let mut remaining = dist;
        for _ in 0..8 {
            let hit = crate::world::raycast::raycast(world, origin, dir, remaining)?;
            if !block_collision_boxes_for_state(hit.state).is_empty() {
                return Some((hit.hit_pos, hit.block_pos, hit.state, hit.face));
            }
            let step = hit.distance + 1.0e-3;
            remaining -= step;
            if remaining <= 0.0 {
                return None;
            }
            origin = Point3::new(
                origin.x + dir.x * step,
                origin.y + dir.y * step,
                origin.z + dir.z * step,
            );
        }
        None
    }

    /// `ProjectileUtil.getEntityHitResult` (l. 94-111) : candidats dans l'AABB
    /// du projectile élargie vers le déplacement et gonflée de 1.0, clip de
    /// chaque AABB **gonflé de 0.3** (`getPickRadius`), le plus proche gagne.
    fn find_hit_entity(
        &self,
        player: Option<&PlayerPhysics>,
        mobs: &[Mob],
        from: Point3<f32>,
        to: Point3<f32>,
    ) -> Option<EntityHit> {
        // `ThrownTrident.findHitEntity` : `dealtDamage ? null : super...`.
        if self.kind == ProjectileKind::Trident && self.dealt_damage {
            return None;
        }
        let aabb = self
            .aabb()
            .expand_towards(self.velocity.x, self.velocity.y, self.velocity.z);
        let search = Aabb {
            min: Point3::new(aabb.min.x - 1.0, aabb.min.y - 1.0, aabb.min.z - 1.0),
            max: Point3::new(aabb.max.x + 1.0, aabb.max.y + 1.0, aabb.max.z + 1.0),
        };
        let mut best: Option<(f32, EntityHit)> = None;
        match self.owner {
            ProjectileOwner::Player => {
                for (i, mob) in mobs.iter().enumerate() {
                    if mob.is_dead() || self.pierced_mobs.contains(&i) {
                        continue;
                    }
                    let eb = inflate(mob.aabb(), 0.3);
                    if !search.intersects(&eb) {
                        continue;
                    }
                    if let Some(t) = clip_segment(from, to, &eb) {
                        if best.as_ref().map_or(true, |(bt, _)| t < *bt) {
                            best = Some((t, EntityHit::Mob(i)));
                        }
                    }
                }
            }
            ProjectileOwner::Mob => {
                // `canHitEntity` + `piercingIgnoreEntityIds` : une flèche
                // percante de mob ignore le joueur après l'avoir touché une
                // fois (`pierced_player`).
                if !self.pierced_player {
                    if let Some(p) = player {
                        let eb = inflate(p.aabb(), 0.3);
                        if search.intersects(&eb) {
                            if let Some(t) = clip_segment(from, to, &eb) {
                                best = Some((t, EntityHit::Player));
                            }
                        }
                    }
                }
                // `Projectile.canHitEntity` : tous les mobs vivants sauf le
                // tireur (`owner_index` exact, sinon repli sur `owner_pos`)
                // et les entités déjà percées. Les impacts choisis remplacent
                // le joueur s'ils sont plus proches.
                for (i, mob) in mobs.iter().enumerate() {
                    if mob.is_dead() || self.pierced_mobs.contains(&i) {
                        continue;
                    }
                    if let Some(owner) = self.owner_index {
                        if i == owner {
                            continue;
                        }
                    } else if (mob.position - self.owner_pos).magnitude2() < 0.25 {
                        continue;
                    }
                    let eb = inflate(mob.aabb(), 0.3);
                    if !search.intersects(&eb) {
                        continue;
                    }
                    if let Some(t) = clip_segment(from, to, &eb) {
                        if best.as_ref().map_or(true, |(bt, _)| t < *bt) {
                            best = Some((t, EntityHit::Mob(i)));
                        }
                    }
                }
            }
        }
        best.map(|(_, hit)| hit)
    }

    // ── Rendu ───────────────────────────────────────────────────────────────

    /// Données de rendu (interface à câbler par `render/entity`, hors
    /// périmètre) — cf. doc de module pour la géométrie `ArrowRenderer`.
    pub fn render_data(&self) -> ProjectileRenderData {
        ProjectileRenderData {
            kind: self.kind,
            position: [self.position.x, self.position.y, self.position.z],
            yaw: self.yaw,
            pitch: self.pitch,
            shake_time: self.shake_time as f32,
            crit: self.crit,
            // `EvokerFangs.getAnimationProgress` : `clientSideAttackStarted`
            // n'est vrai qu'après l'événement 4 (`sentSpikeEvent`), et
            // `lifeTicks` ne décroît qu'à partir de là.
            fang_started: self.kind == ProjectileKind::EvokerFangs && self.fang_spike_sent,
            fang_life: self.life,
            // `shouldRender` faux pour une fusée attachée : l'âge négatif est
            // le marqueur interne consommé par `render/entity/projectile`
            // (aucun champ dédié, `ProjectileRenderData` reste compatible).
            age: if self.attached_to_player {
                -1.0
            } else {
                self.age as f32
            },
        }
    }
}

/// Carré de la distance entre la position du projectile et une position
/// d'entité (`PlayerPhysics.position` est un `Point3`).
fn point_distance_sq(point: Point3<f32>, origin: Vector3<f32>) -> f32 {
    let dx = point.x - origin.x;
    let dy = point.y - origin.y;
    let dz = point.z - origin.z;
    dx * dx + dy * dy + dz * dz
}

/// `ThrownPotion.applySplash` / `applyWater` : AABB gonflée `(4, 2, 4)`.
fn splash_area(origin: Vector3<f32>) -> Aabb {
    Aabb {
        min: Point3::new(
            origin.x - SPLASH_RANGE,
            origin.y - 2.0,
            origin.z - SPLASH_RANGE,
        ),
        max: Point3::new(
            origin.x + SPLASH_RANGE,
            origin.y + 2.0,
            origin.z + SPLASH_RANGE,
        ),
    }
}

/// `MobType.UNDEAD` (`LivingEntity.isInvertedHealAndHarm`) : Zombie et ses
/// sous-classes (Husk, Drowned, ZombieVillager, ZombifiedPiglin),
/// `AbstractSkeleton` (Skeleton, Stray, WitherSkeleton), Phantom, Zoglin,
/// chevaux squelette/zombie et le Wither.
pub fn is_undead_kind(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Zombie
            | MobKind::Husk
            | MobKind::Drowned
            | MobKind::ZombieVillager
            | MobKind::ZombifiedPiglin
            | MobKind::Skeleton
            | MobKind::Stray
            | MobKind::WitherSkeleton
            | MobKind::SkeletonHorse
            | MobKind::ZombieHorse
            | MobKind::Phantom
            | MobKind::Zoglin
            | MobKind::Wither
    )
}

/// `isSensitiveToWater` : Blaze, EnderMan, SnowGolem, Strider.
pub fn is_water_sensitive_kind(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Blaze | MobKind::Enderman | MobKind::SnowGolem | MobKind::Strider
    )
}

/// `Arrow.doPostHurtEffects` sur un mob / `SpectralArrow` : effets instantanés
/// appliqués directement (`applyInstantenousEffect`, d1 = 1.0, inversion
/// mort-vivant), effets à durée ajoutés à `Mob.effects` ; un mort-vivant
/// ignore Régénération et Poison (`LivingEntity.canBeAffected`).
fn apply_arrow_effects_to_mob(mob: &mut Mob, effects: &[PotionEffectInstance]) {
    for effect in effects {
        let Some(name) = effect.name() else {
            continue;
        };
        if effect.is_instant() {
            if name == "saturation" {
                continue; // `MobEffect.applyEffectTick` : joueur uniquement.
            }
            let (damage, heal) = instant_effect_values(
                name,
                effect.amplifier,
                1.0,
                is_undead_kind(mob.kind),
            );
            if damage > 0.0 {
                mob.hurt(damage);
            }
            if heal > 0.0 && !mob.is_dead() {
                mob.heal(heal);
            }
        } else {
            if is_undead_kind(mob.kind) && matches!(name, "regeneration" | "poison") {
                continue;
            }
            mob.add_effect(ActiveEffect {
                id: format!("minecraft:{name}"),
                amplifier: effect.amplifier,
                duration: effect.duration,
                ambient: effect.ambient,
                show_particles: effect.show_particles,
                show_icon: effect.show_icon,
            });
        }
    }
}

/// `ThrownPotion.applySplash` pour un mob : effet instantané
/// (`applyInstantenousEffect`, d1) ou `addEffect` d'une durée
/// `(int)(d1 × durée + 0.5)` si `> 20` ticks.
fn apply_potion_effect_to_mob(mob: &mut Mob, effect: &PotionEffectInstance, d1: f32) {
    if effect.is_instant() {
        let name = effect.name().unwrap_or("");
        let (damage, heal) =
            instant_effect_values(name, effect.amplifier, d1 as f64, is_undead_kind(mob.kind));
        if damage > 0.0 {
            mob.hurt(damage);
        }
        if heal > 0.0 && !mob.is_dead() {
            let max = if crate::entity::mob::is_horse_like(mob.kind) {
                mob.horse_max_health
            } else {
                mob.kind.max_health()
            };
            mob.health = (mob.health + heal).min(max);
        }
    } else {
        let duration = (d1 * effect.duration as f32 + 0.5) as i32;
        if duration > SPLASH_MIN_DURATION {
            mob.add_effect(ActiveEffect {
                id: format!(
                    "minecraft:{}",
                    effect.name().unwrap_or("")
                ),
                amplifier: effect.amplifier,
                duration,
                ambient: effect.ambient,
                show_particles: effect.show_particles,
                show_icon: effect.show_icon,
            });
        }
    }
}

/// Même règle pour le joueur, accumulée dans [`PotionImpact`].
fn apply_potion_effect_to_player(
    effect: &PotionEffectInstance,
    d1: f32,
    impact: &mut PotionImpact,
) {
    if effect.is_instant() {
        let name = effect.name().unwrap_or("");
        let (damage, heal) = instant_effect_values(name, effect.amplifier, d1 as f64, false);
        impact.player_damage += damage;
        impact.player_heal += heal;
    } else {
        let duration = (d1 * effect.duration as f32 + 0.5) as i32;
        if duration > SPLASH_MIN_DURATION {
            impact.player_effects.push(PotionEffectInstance {
                effect_id: effect.effect_id,
                amplifier: effect.amplifier,
                duration,
                ambient: effect.ambient,
                show_particles: effect.show_particles,
                show_icon: effect.show_icon,
            });
        }
    }
}

/// `MobType.WATER` (Impaling 1.20.1) : `WaterAnimal` (poissons, dauphin,
/// poulpe…), axolotl, tortue, gardien et grand gardien.
pub fn is_aquatic_kind(kind: MobKind) -> bool {
    matches!(
        kind,
        MobKind::Cod
            | MobKind::Salmon
            | MobKind::TropicalFish
            | MobKind::Pufferfish
            | MobKind::Tadpole
            | MobKind::Dolphin
            | MobKind::Squid
            | MobKind::GlowSquid
            | MobKind::Guardian
            | MobKind::ElderGuardian
            | MobKind::Axolotl
            | MobKind::Turtle
    )
}

/// Cible d'un impact d'entité.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntityHit {
    Mob(usize),
    Player,
}

/// Données de pose d'un projectile pour `render/entity` (hors périmètre).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileRenderData {
    pub kind: ProjectileKind,
    /// Pieds (base de l'AABB) — `ArrowRenderer` place le modèle au centre
    /// (`translate(-4, 0, 0)` après échelle 0.05625, ArrowRenderer.java:45-46).
    pub position: [f32; 3],
    /// Lacet Vanilla (0 = +Z) — `ArrowRenderer.java:26` (`− 90°` sur l'axe Y).
    pub yaw: f32,
    /// Tangage Vanilla `XRot` (positif en montée) — l. 27.
    pub pitch: f32,
    /// Secousse d'impact (`shakeTime - partialTick`, l. 38-42).
    pub shake_time: f32,
    /// Flèche critique (particules, AbstractArrow.java:205-209).
    pub crit: bool,
    /// `EvokerFangs.clientSideAttackStarted` : le croc ne se rend qu'après
    /// l'événement 4 (fin de l'armement).
    pub fang_started: bool,
    /// `EvokerFangs.lifeTicks` (22 au départ, décrémenté après l'armement).
    pub fang_life: i32,
    /// Ticks écoulés (`Entity.tickCount`) : phase des animations de rendu
    /// (`ShulkerBulletRenderer` : `tickCount + partialTick`). `-1.0` marque
    /// une fusée attachée à une élytre, que Vanilla ne rend pas.
    pub age: f32,
}

// ── Helpers purs (testables) ─────────────────────────────────────────────────

/// `FireworkRocketEntity` constructeur (l. 46-53) :
/// `i = 1 + Flight`, `lifetime = 10 × i + nextInt(6) + nextInt(7)`.
/// Une pile sans tag `Fireworks` a `Flight = 0` (`getByte` absent).
pub fn firework_lifetime(rng: &mut u32, fireworks: Option<&Fireworks>) -> i32 {
    let flight = fireworks.map_or(0, |fw| fw.flight as i32);
    let i = 1 + flight;
    10 * i + rand_int(rng, 6) as i32 + rand_int(rng, 7) as i32
}

/// `Drowned.performRangedAttack` / `AbstractSkeleton.performRangedAttack` :
/// inaccuracy `14 − 4 × difficulté` (id Vanilla 0..3 → 14, 10, 6, 2).
pub fn mob_ranged_inaccuracy(difficulty: i32) -> f32 {
    14.0 - difficulty as f32 * 4.0
}

/// `RandomSource.triangle(mean, deviation)` : `mean + (u₁ − u₂) × deviation`.
pub fn triangle(rng: &mut u32, mean: f32, deviation: f32) -> f32 {
    mean + (rand01(rng) - rand01(rng)) * deviation
}

/// `LivingEntity.knockback(strength, dx, dz)` (LivingEntity.java:1388-1396) :
/// `v/2 − normalisé(dx, dz) × strength` en horizontal, `min(0.4, v.y/2 + strength)`
/// au sol, `v.y` en l'air.
pub fn knockback_velocity(
    velocity: Vector3<f32>,
    on_ground: bool,
    strength: f32,
    dx: f32,
    dz: f32,
) -> Vector3<f32> {
    if strength <= 0.0 {
        return velocity;
    }
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1.0e-4 {
        return velocity;
    }
    let (ux, uz) = (dx / len, dz / len);
    Vector3::new(
        velocity.x / 2.0 - ux * strength,
        if on_ground {
            (velocity.y / 2.0 + strength).min(0.4)
        } else {
            velocity.y
        },
        velocity.z / 2.0 - uz * strength,
    )
}

/// `LivingEntity.knockback` (LivingEntity.java:1388-1390) avec résistance au
/// recul : `force *= clamp(1 − résistance, 0, 1)` avant la formule ; une force
/// réduite à 0 laisse la vitesse inchangée (branche `if (!(f <= 0.0D))`).
pub fn knockback_velocity_with_resistance(
    velocity: Vector3<f32>,
    on_ground: bool,
    strength: f32,
    resistance: f32,
    dx: f32,
    dz: f32,
) -> Vector3<f32> {
    let scale = (1.0 - resistance.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    knockback_velocity(velocity, on_ground, strength * scale, dx, dz)
}

/// `ThrownEgg.onHit` (ThrownEgg.java:43-66) : `nextInt(8) == 0` → 1 poussin,
/// `nextInt(32) == 0` → 4 poussins, sinon 0.
pub fn egg_hatch_count(rng: &mut u32) -> u32 {
    if rand_int(rng, 8) == 0 {
        if rand_int(rng, 32) == 0 {
            4
        } else {
            1
        }
    } else {
        0
    }
}

/// `Mth.lerp(0.2, prev, target)` après normalisation de l'écart dans
/// `]−180, 180]` (`Projectile.lerpRotation`, l. 186-196).
pub fn lerp_rotation(prev: f32, target: f32) -> f32 {
    let mut t = target;
    while t - prev < -180.0 {
        t += 360.0;
    }
    while t - prev >= 180.0 {
        t -= 360.0;
    }
    prev + (t - prev) * 0.2
}

/// `BlockPos.containing(Vec3)` : bloc sous une position.
fn block_pos(position: Vector3<f32>) -> (i32, i32, i32) {
    (
        position.x.floor() as i32,
        position.y.floor() as i32,
        position.z.floor() as i32,
    )
}

/// `Direction.values()` (ordre ordinal Vanilla) : DOWN, UP, NORTH, SOUTH,
/// WEST, EAST. `Face::normal()` correspond aux mêmes pas.
fn face_from_vanilla_ordinal(index: u32) -> Face {
    match index {
        0 => Face::Down,
        1 => Face::Up,
        2 => Face::North,
        3 => Face::South,
        4 => Face::West,
        _ => Face::East,
    }
}

/// `Direction.getAxis()`.
fn face_axis(face: Face) -> DirectionAxis {
    match face {
        Face::East | Face::West => DirectionAxis::X,
        Face::Up | Face::Down => DirectionAxis::Y,
        Face::North | Face::South => DirectionAxis::Z,
    }
}

/// `Level.isEmptyBlock(pos)` : état d'air (`air`/`cave_air`/`void_air`, ou
/// chunk non chargé = air dans le monde du moteur).
fn is_empty_block(world: &World, x: i32, y: i32, z: i32) -> bool {
    crate::world::block::is_air_state(world.get_state_world(x, y, z))
}

/// `Level.loadedAndEntityCanStandOn(pos, entity)` : chunk chargé et face
/// supérieure pleine de la forme de collision (`BlockState.entityCanStandOnFace`
/// → `Block.isFaceFull(getCollisionShape, UP)`).
fn loaded_and_can_stand_on(world: &World, x: i32, y: i32, z: i32) -> bool {
    let cx = x.div_euclid(16);
    let cz = z.div_euclid(16);
    if world.get_chunk(cx, cz).is_none() {
        return false;
    }
    let boxes = block_collision_boxes_for_state_at(world, x, y, z);
    crate::world::block_model::is_face_full(boxes, Face::Up)
}

/// AABB gonflée de `r` sur les 3 axes.
fn inflate(aabb: Aabb, r: f32) -> Aabb {
    Aabb {
        min: Point3::new(aabb.min.x - r, aabb.min.y - r, aabb.min.z - r),
        max: Point3::new(aabb.max.x + r, aabb.max.y + r, aabb.max.z + r),
    }
}

/// Clip d'un segment `[from, to]` contre une AABB (méthode des slabs,
/// `AABB.clip` Vanilla) : `t ∈ [0, 1]` de la première intersection.
fn clip_segment(from: Point3<f32>, to: Point3<f32>, b: &Aabb) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = 1.0f32;
    let o = [from.x, from.y, from.z];
    let d = [to.x - from.x, to.y - from.y, to.z - from.z];
    let lo = [b.min.x, b.min.y, b.min.z];
    let hi = [b.max.x, b.max.y, b.max.z];
    for axis in 0..3 {
        if d[axis].abs() < 1.0e-9 {
            if o[axis] < lo[axis] || o[axis] > hi[axis] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d[axis];
        let mut t1 = (lo[axis] - o[axis]) * inv;
        let mut t2 = (hi[axis] - o[axis]) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        tmin = tmin.max(t1);
        tmax = tmax.min(t2);
        if tmin > tmax {
            return None;
        }
    }
    Some(tmin)
}

// ── Persistance native (`entities.json`) ────────────────────────────────────

fn projectile_kind_save_name(kind: ProjectileKind) -> &'static str {
    match kind {
        ProjectileKind::Arrow => "arrow",
        ProjectileKind::Trident => "trident",
        ProjectileKind::SpectralArrow => "spectral_arrow",
        ProjectileKind::Snowball => "snowball",
        ProjectileKind::Egg => "egg",
        ProjectileKind::EnderPearl => "ender_pearl",
        ProjectileKind::Potion => "potion",
        ProjectileKind::ExperienceBottle => "experience_bottle",
        ProjectileKind::EyeOfEnder => "eye_of_ender",
        ProjectileKind::EvokerFangs => "evoker_fangs",
        ProjectileKind::Fireball => "fireball",
        ProjectileKind::SmallFireball => "small_fireball",
        ProjectileKind::DragonFireball => "dragon_fireball",
        ProjectileKind::ShulkerBullet => "shulker_bullet",
        ProjectileKind::WitherSkull => "wither_skull",
        ProjectileKind::WitherSkullDangerous => "wither_skull_dangerous",
        ProjectileKind::LlamaSpit => "llama_spit",
        ProjectileKind::FireworkRocket => "firework_rocket",
    }
}

fn projectile_kind_from_save_name(name: &str) -> Option<ProjectileKind> {
    Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
        "arrow" => ProjectileKind::Arrow,
        "trident" => ProjectileKind::Trident,
        "spectral_arrow" => ProjectileKind::SpectralArrow,
        "snowball" => ProjectileKind::Snowball,
        "egg" => ProjectileKind::Egg,
        "ender_pearl" => ProjectileKind::EnderPearl,
        "potion" => ProjectileKind::Potion,
        "experience_bottle" => ProjectileKind::ExperienceBottle,
        "eye_of_ender" => ProjectileKind::EyeOfEnder,
        "evoker_fangs" => ProjectileKind::EvokerFangs,
        "fireball" => ProjectileKind::Fireball,
        "small_fireball" => ProjectileKind::SmallFireball,
        "dragon_fireball" => ProjectileKind::DragonFireball,
        "shulker_bullet" => ProjectileKind::ShulkerBullet,
        "wither_skull" => ProjectileKind::WitherSkull,
        "wither_skull_dangerous" => ProjectileKind::WitherSkullDangerous,
        "llama_spit" => ProjectileKind::LlamaSpit,
        "firework_rocket" => ProjectileKind::FireworkRocket,
        _ => return None,
    })
}

fn face_save_name(face: Face) -> &'static str {
    match face {
        Face::North => "north",
        Face::South => "south",
        Face::West => "west",
        Face::East => "east",
        Face::Down => "down",
        Face::Up => "up",
    }
}

fn face_from_save_name(name: &str) -> Option<Face> {
    Some(match name {
        "north" => Face::North,
        "south" => Face::South,
        "west" => Face::West,
        "east" => Face::East,
        "down" => Face::Down,
        "up" => Face::Up,
        _ => return None,
    })
}

impl crate::saves::SavedProjectile {
    pub fn from_projectile(p: &Projectile) -> Self {
        Self {
            kind: projectile_kind_save_name(p.kind).to_string(),
            owner: match p.owner {
                ProjectileOwner::Player => "player".to_string(),
                ProjectileOwner::Mob => "mob".to_string(),
            },
            pickup: match p.pickup {
                Pickup::Disallowed => "disallowed".to_string(),
                Pickup::Allowed => "allowed".to_string(),
                Pickup::CreativeOnly => "creative_only".to_string(),
            },
            position: crate::saves::SavedVec3::from_vec(p.position),
            velocity: crate::saves::SavedVec3::from_vec(p.velocity),
            yaw: p.yaw,
            pitch: p.pitch,
            owner_pos: crate::saves::SavedVec3::from_vec(p.owner_pos),
            owner_index: p.owner_index,
            owner_kind: p.owner_kind.map(|k| k.name().to_string()),
            in_ground: p.in_ground,
            in_ground_time: p.in_ground_time,
            shake_time: p.shake_time,
            life: p.life,
            base_damage: p.base_damage,
            knockback: p.knockback,
            fire_ticks: p.fire_ticks,
            pierce_level: p.pierce_level,
            crit: p.crit,
            age: p.age,
            last_block_state: p.last_block_state,
            rng: p.rng,
            loyalty: p.loyalty,
            impaling: p.impaling,
            channeling: p.channeling,
            dealt_damage: p.dealt_damage,
            no_physics: p.no_physics,
            trident_item_id: p.trident_item_id,
            return_ticks: p.return_ticks,
            lifetime: p.lifetime,
            fireworks: p
                .fireworks
                .as_ref()
                .map(crate::saves::SavedFireworks::from_fireworks),
            shot_at_angle: p.shot_at_angle,
            shot_from_crossbow: p.shot_from_crossbow,
            attached_to_player: p.attached_to_player,
            potion: p
                .potion
                .as_ref()
                .map(crate::saves::SavedPotionContents::from_contents),
            arrow_potion: p
                .arrow_potion
                .as_ref()
                .map(crate::saves::SavedPotionContents::from_contents),
            spectral_duration: p.spectral_duration,
            warmup: p.warmup,
            fang_spike_sent: p.fang_spike_sent,
            eye_target_x: p.eye_target.x,
            eye_target_y: p.eye_target.y,
            eye_target_z: p.eye_target.z,
            eye_survive: p.eye_survive,
            eye_item_meta: p
                .eye_item_meta
                .as_ref()
                .map(crate::saves::SavedItemMeta::from_meta),
            fireball_power: crate::saves::SavedVec3::from_vec(p.fireball_power),
            explosion_power: p.explosion_power,
            shulker_move_direction: p.shulker_move_direction.map(face_save_name).map(str::to_string),
            flight_steps: p.flight_steps,
            target_delta: crate::saves::SavedVec3::from_vec(p.target_delta),
            shulker_target_uid: p.shulker_target_uid,
            fx_rng: p.fx_rng,
            extra: std::collections::HashMap::new(),
        }
    }

    pub fn to_projectile(&self) -> Option<Projectile> {
        let kind = projectile_kind_from_save_name(&self.kind)?;
        let owner = match self.owner.as_str() {
            "mob" => ProjectileOwner::Mob,
            _ => ProjectileOwner::Player,
        };
        let pickup = match self.pickup.as_str() {
            "allowed" => Pickup::Allowed,
            "creative_only" => Pickup::CreativeOnly,
            _ => Pickup::Disallowed,
        };
        let mut seed = if self.rng == 0 { 1 } else { self.rng };
        let mut p = Projectile::new(kind, owner, &mut seed);
        p.pickup = pickup;
        p.position = self.position.to_vec();
        p.prev_position = p.position;
        p.velocity = self.velocity.to_vec();
        p.yaw = self.yaw;
        p.prev_yaw = self.yaw;
        p.pitch = self.pitch;
        p.prev_pitch = self.pitch;
        p.owner_pos = self.owner_pos.to_vec();
        p.owner_index = self.owner_index;
        p.owner_kind = self.owner_kind.as_deref().and_then(MobKind::from_name);
        p.in_ground = self.in_ground;
        p.in_ground_time = self.in_ground_time;
        p.shake_time = self.shake_time;
        p.life = self.life;
        p.base_damage = self.base_damage;
        p.knockback = self.knockback;
        p.fire_ticks = self.fire_ticks;
        p.pierce_level = self.pierce_level;
        p.crit = self.crit;
        p.age = self.age;
        p.last_block_state = self.last_block_state;
        p.rng = if self.rng == 0 { 1 } else { self.rng };
        p.loyalty = self.loyalty;
        p.impaling = self.impaling;
        p.channeling = self.channeling;
        p.dealt_damage = self.dealt_damage;
        p.no_physics = self.no_physics;
        p.trident_item_id = self.trident_item_id;
        p.return_ticks = self.return_ticks;
        p.lifetime = self.lifetime;
        p.fireworks = self.fireworks.as_ref().map(crate::saves::SavedFireworks::to_fireworks);
        p.shot_at_angle = self.shot_at_angle;
        p.shot_from_crossbow = self.shot_from_crossbow;
        p.attached_to_player = self.attached_to_player;
        p.potion = self.potion.as_ref().map(crate::saves::SavedPotionContents::to_contents);
        p.arrow_potion = self
            .arrow_potion
            .as_ref()
            .map(crate::saves::SavedPotionContents::to_contents);
        p.spectral_duration = self.spectral_duration;
        p.warmup = self.warmup;
        p.fang_spike_sent = self.fang_spike_sent;
        p.eye_target = Vector3::new(self.eye_target_x, self.eye_target_y, self.eye_target_z);
        p.eye_survive = self.eye_survive;
        p.eye_item_meta = self.eye_item_meta.as_ref().map(|m| m.to_meta());
        p.fireball_power = self.fireball_power.to_vec();
        p.explosion_power = self.explosion_power;
        p.shulker_move_direction = self
            .shulker_move_direction
            .as_deref()
            .and_then(face_from_save_name);
        p.flight_steps = self.flight_steps;
        p.target_delta = self.target_delta.to_vec();
        p.shulker_target_uid = self.shulker_target_uid;
        p.fx_rng = if self.fx_rng == 0 { 0x9E37_79B9 } else { self.fx_rng };
        // Files transitoires : jamais persistées.
        p.pierced_mobs.clear();
        p.pierced_player = false;
        p.crossbow_killed_mobs.clear();
        p.pending_crossbow_kill_events.clear();
        p.launch_sound_due = false;
        p.explosion = None;
        p.player_arrow_effects = None;
        p.ender_pearl_hit = None;
        p.experience_bottle_hit = None;
        p.potion_impact = None;
        p.block_hit = None;
        p.pending_sound = None;
        p.eye_death = None;
        p.fireball_explosion = None;
        p.fireball_block_fire = None;
        p.shulker_destroyed = false;
        p.pending_particles.clear();
        p.removed = false;
        Some(p)
    }
}

// ── Registre (thread_local) ──────────────────────────────────────────────────

thread_local! {
    /// Projectiles vivants — cf. doc de module : à déplacer vers un champ
    /// `App::projectiles` quand `main.rs` sera hors de la zone des autres
    /// agents (`app::mobs::update_projectiles` prend/rend la liste à chaque
    /// tick, comme `std::mem::take(&mut self.mobs)`).
    static PROJECTILES: std::cell::RefCell<Vec<Projectile>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Tridents rendus au joueur ce tick (`ThrownTrident.tryPickup`) :
    /// `(item_id, créatif_requis, loyalty, impaling, channeling)`.
    static TRIDENT_RETURNS: std::cell::RefCell<Vec<(u16, bool, i32, i32, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Impacts Channeling à foudroyer (position de la victime), résolus par
    /// l'app qui seule connaît la météo (`isThundering`) et les éclairs.
    static CHANNELING_STRIKES: std::cell::RefCell<Vec<[f32; 3]>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Ripostes d'Épines de mobs blessés par un projectile **du joueur** :
    /// `(dégâts, espèce de la victime)`, appliquées au joueur par l'app
    /// (`App::apply_thorns_damage_to_player`) qui possède `PlayerHealth`.
    static PENDING_THORNS_ON_PLAYER: std::cell::RefCell<Vec<(f32, MobKind)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Tridents à rendre à l'inventaire :
/// `(item_id, créatif_requis, loyalty, impaling, channeling)`.
pub fn take_trident_returns() -> Vec<(u16, bool, i32, i32, bool)> {
    TRIDENT_RETURNS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Positions des victimes frappées par un trident Channeling.
pub fn take_channeling_strikes() -> Vec<[f32; 3]> {
    CHANNELING_STRIKES.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Ripostes d'Épines d'un mob blessé par un projectile du joueur, à appliquer
/// au joueur : `(dégâts, espèce du mob blessé)`.
pub fn take_pending_thorns_on_player() -> Vec<(f32, MobKind)> {
    PENDING_THORNS_ON_PLAYER.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

fn queue_trident_return(
    item_id: u16,
    requires_creative: bool,
    loyalty: i32,
    impaling: i32,
    channeling: bool,
) {
    TRIDENT_RETURNS.with(|slot| {
        slot.borrow_mut().push((
            item_id,
            requires_creative,
            loyalty,
            impaling,
            channeling,
        ))
    });
}

/// Accès mutable au registre (tests, rendu futur).
pub fn with_projectiles<R>(f: impl FnOnce(&mut Vec<Projectile>) -> R) -> R {
    PROJECTILES.with(|slot| f(&mut slot.borrow_mut()))
}

/// Vide le registre et les files différées (tests, changement de monde).
pub fn clear_projectiles() {
    PROJECTILES.with(|slot| slot.borrow_mut().clear());
    TRIDENT_RETURNS.with(|slot| slot.borrow_mut().clear());
    CHANNELING_STRIKES.with(|slot| slot.borrow_mut().clear());
    PENDING_THORNS_ON_PLAYER.with(|slot| slot.borrow_mut().clear());
}

/// Attaque joueur d'un projectile de shulker (`ShulkerBullet.hurt`,
/// `ShulkerBullet.java:302-310`) : `isPickable()` vrai, tout coup le détruit
/// (son `entity.shulker_bullet.hurt`, 15 particules `CRIT`, `destroy()`).
/// Parcourt le registre thread_local et frappe le projectile de shulker le
/// plus proche dans le rayon ; retourne vrai si un projectile a été touché.
pub fn attack_shulker_bullets(
    eye: Point3<f32>,
    dir: Vector3<f32>,
    reach: f32,
) -> bool {
    fn ray_aabb(
        eye: Point3<f32>,
        dir: Vector3<f32>,
        aabb: &crate::physics::collision::Aabb,
        max_dist: f32,
    ) -> Option<f32> {
        let mut tmin = 0.0f32;
        let mut tmax = max_dist;
        for axis in 0..3 {
            let (o, d) = match axis {
                0 => (eye.x, dir.x),
                1 => (eye.y, dir.y),
                _ => (eye.z, dir.z),
            };
            let (lo, hi) = match axis {
                0 => (aabb.min.x, aabb.max.x),
                1 => (aabb.min.y, aabb.max.y),
                _ => (aabb.min.z, aabb.max.z),
            };
            if d.abs() < 1e-6 {
                if o < lo || o > hi {
                    return None;
                }
            } else {
                let inv = 1.0 / d;
                let (mut t1, mut t2) = ((lo - o) * inv, (hi - o) * inv);
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return None;
                }
            }
        }
        Some(tmin)
    }
    PROJECTILES.with(|slot| {
        let mut list = slot.borrow_mut();
        let mut best: Option<(usize, f32)> = None;
        for (i, p) in list.iter().enumerate() {
            if p.removed || p.kind != ProjectileKind::ShulkerBullet {
                continue;
            }
            if let Some(t) = ray_aabb(eye, dir, &p.aabb(), reach) {
                if best.map_or(true, |(_, bt)| t < bt) {
                    best = Some((i, t));
                }
            }
        }
        let Some((i, _)) = best else {
            return false;
        };
        list[i].hurt()
    })
}

/// Ajoute un projectile (tir joueur/mob, `Level.addFreshEntity`).
pub fn spawn_projectile(p: Projectile) {
    PROJECTILES.with(|slot| slot.borrow_mut().push(p));
}

/// Retire la liste du registre (l'app la tick puis la rend).
pub fn take_projectiles() -> Vec<Projectile> {
    PROJECTILES.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// Rend la liste tickée au registre.
pub fn put_projectiles(list: Vec<Projectile>) {
    PROJECTILES.with(|slot| *slot.borrow_mut() = list);
}

/// Nombre de projectiles vivants (F3, tests).
pub fn projectile_count() -> usize {
    PROJECTILES.with(|slot| slot.borrow().len())
}

/// Applique des dégâts de projectile à un mob en conservant la source
/// (`DamageSource.getEntity()` = tireur mob identifié) : crédite
/// `lastHurtByMob` et les ripostes (zoglin/hoglin/piglin brute) comme
/// `LivingEntity.hurt` (l.1101-1105 `setLastHurtByMob`).
fn hurt_mob_by_projectile(
    mobs: &mut [Mob],
    index: usize,
    amount: f32,
    owner: ProjectileOwner,
    owner_kind: Option<MobKind>,
    owner_index: Option<usize>,
) -> bool {
    let shooter = if owner == ProjectileOwner::Mob {
        owner_kind.or_else(|| owner_index.and_then(|oi| mobs.get(oi).map(|m| m.kind)))
    } else {
        None
    };
    match shooter {
        Some(kind) => {
            let attacker_id =
                owner_index.and_then(|oi| mobs.get(oi).map(|m| EntityId::mob(m.uid)));
            match (owner_index, attacker_id) {
                (Some(oi), Some(id)) => {
                    mobs[index].hurt_from_mob_projectile_entity(amount, kind, oi, id)
                }
                _ => mobs[index].hurt_from_mob_projectile(amount, kind),
            }
        }
        None => mobs[index].hurt_from_projectile(amount),
    }
}

#[cfg(test)]
mod tests {

    /// `AbstractArrow` : pitch d'impact `1.2 / (rand × 0.2 + 0.9)` borné à
    /// `[1.2/1.1, 1.2/0.9]` (1.0909..1.3333), déterministe pour une graine.
    #[test]
    fn pitch_impact_fleche_formule_et_bornes() {
        for seed in 1..=200u32 {
            let mut r = seed;
            let p = super::arrow_impact_pitch(&mut r);
            assert!(r != seed, "consomme le PRNG");
            assert!(
                (1.2 / 1.1 - p).abs() < 1e-6 || p > 1.2 / 1.1,
                "borne basse : {p}"
            );
            assert!(
                (p - 1.2 / 0.9).abs() < 1e-6 || p < 1.2 / 0.9,
                "borne haute : {p}"
            );
            let mut r2 = seed;
            assert_eq!(p, super::arrow_impact_pitch(&mut r2));
        }
    }
    use super::*;
    use crate::physics::collision::Aabb;
    use crate::world::chunk::{BLOCK_AIR, BLOCK_STONE};
    use crate::world::world::World;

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

    /// Tick sans cible : le projectile ne touche rien d'autre que les blocs.
    fn tick(p: &mut Projectile, world: &World) -> TickOutcome {
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        p.tick(world, None, &mut [], &mut no_hit)
    }

    /// Flèche horizontale pleine charge (vitesse 3.0, sans dispersion) : la
    /// physique Vanilla (traînée 0.99, gravité 0.05) porte la flèche à ≈ 24
    /// blocs quand elle se plante dans le sol (9e tick) — valeur dérivée de
    /// `AbstractArrow.tick` l. 224-241.
    #[test]
    fn trajectoire_portee_vanilla() {
        let world = flat_world();
        let mut rng = 7u32;
        let mut p = Projectile::arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(3.0, 0.0, 0.0); // dispersion retirée
        let mut ticks = 0;
        while !p.in_ground && ticks < 100 {
            tick(&mut p, &world);
            ticks += 1;
        }
        assert!(p.in_ground, "la flèche doit se planter dans le sol");
        assert_eq!(ticks, 9, "chute de 1.42 bloc (œil − 0.1) en 9 ticks");
        // Simulation **indépendante** de la formule Vanilla (AbstractArrow.tick
        // l. 224-241) : p += v, puis v = 0.99 v − (0, 0.05, 0) ; arrêt au
        // croisement du plan du sol (y = 300, bloc à y = 299).
        let (mut sx, mut sy, mut vx, mut vy) = (2.5f32, 301.42f32, 3.0f32, 0.0f32);
        while sy > 300.0 {
            let (nx, ny) = (sx + vx, sy + vy);
            if ny <= 300.0 {
                sx += (nx - sx) * (sy - 300.0) / (sy - ny);
                break;
            }
            sx = nx;
            sy = ny;
            vx *= 0.99;
            vy = vy * 0.99 - 0.05;
        }
        let range = p.position.x - 2.5;
        let attendu = sx - 2.5;
        assert!(
            (range - attendu).abs() < 0.2,
            "portée {range} ≠ formule Vanilla {attendu}"
        );
        assert!(
            (23.0..24.0).contains(&range),
            "portée ≈ 23,5 blocs : {range}"
        );
        // Plantée : la vélocité résiduelle est celle de l'impact (reculée).
        assert!(p.velocity.y < 0.0);
    }

    /// Dégâts d'impact : `ceil(vitesse × baseDamage)` ; critique : + rand(0..i/2+1).
    #[test]
    fn degats_selon_vitesse() {
        let mut rng = 3u32;
        let mut p = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.base_damage = 2.0;
        assert_eq!(p.hit_damage(), 3.0, "ceil(1.5 × 2.0)");
        p.velocity = Vector3::new(3.0, 0.0, 0.0);
        assert_eq!(p.hit_damage(), 6.0, "ceil(3.0 × 2.0)");
        // Squelette : baseDamage = 2.0 + triangle(0.22, 0.57425) (difficulté 2).
        let mut p2 = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Mob, &mut rng);
        p2.velocity = Vector3::new(1.6, 0.0, 0.0);
        p2.base_damage = 2.0;
        assert_eq!(p2.hit_damage(), 4.0, "ceil(1.6 × 2.0)");
        // Critique : 6 + rand(0..=4).
        p.crit = true;
        p.rng = 1;
        let d = p.hit_damage();
        assert!((6.0..=10.0).contains(&d), "critique : {d}");
    }

    /// Flèche plantée : `life` monte à 1200 puis la flèche disparaît ; en vol,
    /// `life` reste à 0 (aucun désépawn en vol, AbstractArrow.java:265-271).
    #[test]
    fn fleche_se_plante_puis_despawn_a_1200_ticks() {
        let world = flat_world();
        let mut rng = 11u32;
        let mut p = Projectile::arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(3.0, 0.0, 0.0);
        let mut in_ground_at = None;
        for i in 0..40 {
            tick(&mut p, &world);
            if p.in_ground && in_ground_at.is_none() {
                in_ground_at = Some(i);
                assert_eq!(p.life, 0, "life = 0 tant que la flèche vole");
                assert_eq!(p.shake_time, ARROW_SHAKE_TICKS);
            }
        }
        assert!(in_ground_at.is_some());
        let start_life = p.life;
        assert!(start_life > 0, "la vie court une fois plantée");
        // 1200 ticks plantée → retirée (`tickDespawn`).
        let mut n = 0;
        while !p.is_removed() && n < 1300 {
            tick(&mut p, &world);
            n += 1;
        }
        assert!(p.is_removed(), "la flèche doit disparaître");
        assert!(n >= ARROW_LIFE_TICKS - start_life - 1 && n <= ARROW_LIFE_TICKS - start_life + 1);
    }

    /// Flèche du joueur → mob : `hurt` (dégâts de vitesse), recul 0.4 depuis le
    /// tireur, projectile retiré (pas de percement).
    #[test]
    fn fleche_touche_un_mob_recul_et_degats() {
        let world = flat_world();
        let mut rng = 5u32;
        let mut mob = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        let hp = mob.health;
        let mut p = Projectile::arrow_from_player(
            Point3::new(8.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.position.y = 300.6;
        p.crit = false; // pas de bonus aléatoire : ceil(1.5 × 2.0) exactement
        let mut mobs = vec![mob];
        let mut ticks = 0;
        while !p.is_removed() && ticks < 40 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            ticks += 1;
        }
        assert!(p.is_removed(), "la flèche se retire à l'impact");
        // 3 bruts ; Zombie `ARMOR` 2 → 3 × (1 − 0,5/25) = 2,94.
        assert!((mobs[0].health - (hp - 2.94)).abs() < 1e-4, "2,94 nets : {}", mobs[0].health);
        // Recul `LivingEntity.knockback(0.4)` : poussé **loin du tireur**
        // (à l'ouest, x = 8.5) → vers +X.
        assert!(mobs[0].velocity.x > 0.2, "recul : {:?}", mobs[0].velocity);
        // `AbstractArrow.onHitEntity` : +1 flèche plantée sans percement.
        assert_eq!(mobs[0].arrow_count, 1, "flèche plantée comptée");
    }

    fn graine_epines_projectile(armor: [i32; 4]) -> u32 {
        for candidate in 1..100_000u32 {
            let mut rng = candidate;
            if !crate::entity::enchant_effects::thorns_post_hurt([0, 0], armor, &mut rng)
                .is_empty()
            {
                return candidate;
            }
        }
        panic!("aucune graine ne déclenche Épines");
    }

    /// Flèche de mob → mob avec **Épines** : la victime riposte contre le
    /// tireur (`thorns(victime)`), et sa pièce d'armure tirée subit 2 points
    /// d'usure.
    #[test]
    fn fleche_de_mob_contre_epines_blesse_le_tireur() {
        clear_projectiles();
        let world = flat_world();
        let mut rng = 21u32;
        let mut shooter = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        shooter.health = 20.0;
        let mut victim = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        victim.health = 20.0;
        victim.ai.anger_ticks = 1000; // pas de tirage d'anger avant Épines
        let chest = crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        victim.equipment.chest.stack = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        victim.equipment.chest.meta = Some(meta);
        victim.rng = graine_epines_projectile([0, 0, 3, 0]);
        let player = PlayerPhysics::new(Point3::new(4.5, 300.0, 8.5));
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.owner_index = Some(0);
        p.position = Vector3::new(10.5, 300.6, 8.5);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        let mut mobs = vec![shooter, victim];
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        for _ in 0..40 {
            if p.is_removed() {
                break;
            }
            p.tick(&world, None, &mut mobs, &mut no_hit);
        }
        assert!(p.is_removed(), "flèche retirée à l'impact");
        assert!(mobs[1].health < 20.0, "victime blessée");
        assert!(
            mobs[0].health < 20.0,
            "tireur blessé par les Épines : {}",
            mobs[0].health
        );
        assert_eq!(mobs[1].equipment.chest.stack.damage, 2);
        assert!(take_pending_thorns_on_player().is_empty());
        clear_projectiles();
    }

    /// Boule de feu (Blaze) → mob avec **Épines** : `SmallFireball.onHitEntity`
    /// appelle `doEnchantDamageEffects` quand `hurt` réussit, la victime
    /// riposte donc contre le tireur (`thorns`) et son plastron s'use de 2.
    #[test]
    fn petite_boule_de_feu_contre_epines_blesse_le_tireur() {
        clear_projectiles();
        let world = flat_world();
        let mut rng = 29u32;
        let mut shooter = Mob::new(MobKind::Blaze, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        shooter.health = 20.0;
        let mut victim = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        victim.health = 100.0;
        victim.ai.anger_ticks = 1000;
        let chest = crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        victim.equipment.chest.stack = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        victim.equipment.chest.meta = Some(meta);
        victim.rng = graine_epines_projectile([0, 0, 3, 0]);
        let mut p = Projectile::small_fireball_from_mob(
            Vector3::new(4.5, 300.6, 8.5),
            1.0,
            0.0,
            0.0,
            &mut rng,
        );
        p.owner_index = Some(0);
        p.owner_kind = Some(MobKind::Blaze);
        p.fireball_power = Vector3::new(0.0, 0.0, 0.0);
        p.position = Vector3::new(11.6, 300.6, 8.5);
        p.velocity = Vector3::new(0.5, 0.0, 0.0);
        let mut mobs = vec![shooter, victim];
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        for _ in 0..20 {
            if p.is_removed() {
                break;
            }
            p.tick(&world, None, &mut mobs, &mut no_hit);
        }
        assert!(p.is_removed(), "boule de feu retirée à l'impact");
        assert!(mobs[1].health < 100.0, "victime blessée par la boule de feu");
        assert!(
            mobs[0].health < 20.0,
            "Blaze blessé par les Épines : {}",
            mobs[0].health
        );
        assert_eq!(mobs[1].equipment.chest.stack.damage, 2);
        clear_projectiles();
    }

    /// Flèche du joueur → mob avec **Épines** : la riposte destinée au joueur
    /// est publiée (`take_pending_thorns_on_player`) avec les dégâts et
    /// l'espèce de la victime, et l'armure du mob s'use de 2.
    #[test]
    fn fleche_du_joueur_contre_epines_publie_la_riposte() {
        clear_projectiles();
        let world = flat_world();
        let mut rng = 23u32;
        let mut mob = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        mob.health = 20.0;
        mob.ai.anger_ticks = 1000; // pas de tirage d'anger avant Épines
        let chest = crate::minecraft_data::item_id_by_name("diamond_chestplate").unwrap() as u16;
        mob.equipment.chest.stack = crate::inventory::ItemStack::new_item(chest, 1);
        let mut meta = crate::minecraft_data::ItemMeta::new();
        assert!(meta.add("thorns", 3));
        mob.equipment.chest.meta = Some(meta);
        mob.rng = graine_epines_projectile([0, 0, 3, 0]);
        let mut p = Projectile::arrow_from_player(
            Point3::new(8.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.position.y = 300.6;
        p.crit = false;
        let mut mobs = vec![mob];
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        for _ in 0..40 {
            if p.is_removed() {
                break;
            }
            p.tick(&world, None, &mut mobs, &mut no_hit);
        }
        assert!(p.is_removed());
        assert_eq!(mobs[0].equipment.chest.stack.damage, 2);
        let pending = take_pending_thorns_on_player();
        assert_eq!(pending.len(), 1, "une riposte publiée pour le joueur");
        let (damage, kind) = pending[0];
        assert!((1.0..=4.0).contains(&damage), "dégâts {:?}", damage);
        assert_eq!(kind, MobKind::Zombie);
        clear_projectiles();
    }

    /// Flèche de mob → joueur : le callback reçoit les dégâts et le recul ;
    /// refus (`hurt` faux) → rebond (vélocité ×−0.1), flèche conservée.
    #[test]
    fn fleche_de_mob_touche_le_joueur_et_rebondit_si_refus() {
        let world = flat_world();
        let mut rng = 9u32;
        let shooter = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        // Impact accepté.
        let mut hits: Vec<f32> = Vec::new();
        let mut accept = |dmg: f32, kb: Vector3<f32>, _on_fire: bool| {
            hits.push(dmg);
            assert!(kb.x < 0.0, "recul depuis le tireur (à l'ouest)");
            true
        };
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            p.tick(&world, Some(&player), &mut [], &mut accept);
            n += 1;
        }
        assert!(p.is_removed());
        assert_eq!(hits.len(), 1);
        assert!((hits[0] - 4.0).abs() < 1.0, "dégâts ≈ 4 : {}", hits[0]);

        // Impact refusé : rebond, flèche toujours là.
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        let mut refuse = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| false;
        let mut bounced = false;
        for _ in 0..40 {
            p.tick(&world, Some(&player), &mut [], &mut refuse);
            if p.velocity.x < 0.0 {
                bounced = true;
                break;
            }
        }
        assert!(bounced, "impact refusé → rebond");
        assert!(!p.is_removed(), "la flèche survit au rebond");
    }

    /// Flèche de mob → autre mob (`Projectile.canHitEntity` n'exclut que le
    /// tireur) : le mob tireur (index 0) traversé est ignoré, le mob cible
    /// (index 1) est blessé et la flèche se retire.
    #[test]
    fn fleche_de_mob_touche_un_autre_mob_et_ignore_le_tireur() {
        let world = flat_world();
        let mut rng = 17u32;
        let shooter = Mob::new(MobKind::Skeleton, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let mut tireur = shooter.clone();
        tireur.position = Vector3::new(6.5, 300.0, 8.5);
        let mut zombie = Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 8.5), &mut rng);
        zombie.health = 20.0;
        let player = PlayerPhysics::new(Point3::new(2.5, 300.0, 8.5));
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.owner_index = Some(0);
        p.position = Vector3::new(6.5, 300.6, 8.5);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        let mut mobs = vec![tireur, zombie];
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        let mut ticks = 0;
        while !p.is_removed() && ticks < 40 {
            p.tick(&world, None, &mut mobs, &mut no_hit);
            ticks += 1;
        }
        assert!(p.is_removed(), "la flèche se retire sur le mob cible");
        assert_eq!(mobs[0].health, 20.0, "le tireur (index 0) n'est pas touché");
        assert!(mobs[1].health < 20.0, "la cible mob est blessée : {}", mobs[1].health);
        assert!(mobs[1].velocity.x > 0.0, "recul loin du tireur : {:?}", mobs[1].velocity);
        assert_eq!(
            mobs[1].ai.last_hurt_by_mob,
            Some(EntityId::mob(mobs[0].uid)),
            "LivingEntity.hurt : setLastHurtByMob(tireur) pour une source mob"
        );
        assert!(
            mobs[1].ai.last_hurt_by_mob_timestamp == mobs[1].age_ticks,
            "horodatage lastHurtByMob au tick courant"
        );
    }

    /// Boule de feu magique de mob (`LargeFireball`) : touche un autre mob
    /// et publie l'explosion (auparavant limitée au joueur).
    #[test]
    fn boule_de_feu_de_mob_touche_un_autre_mob() {
        let world = flat_world();
        let mut rng = 23u32;
        let mut p = Projectile::large_fireball_from_mob(
            Vector3::new(2.5, 300.8, 8.5),
            1.0,
            0.0,
            0.0,
            1,
            &mut rng,
        );
        p.owner_index = Some(0);
        p.position = Vector3::new(7.5, 300.8, 8.5);
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        let tireur = Mob::new(MobKind::Ghast, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let tireur_hp = tireur.health;
        let mut zombie = Mob::new(MobKind::Zombie, Vector3::new(9.5, 300.0, 8.5), &mut rng);
        zombie.health = 20.0;
        let mut mobs = vec![tireur, zombie];
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        let mut outcome = TickOutcome::None;
        for _ in 0..20 {
            outcome = p.tick(&world, None, &mut mobs, &mut no_hit);
            if p.is_removed() {
                break;
            }
        }
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(p.is_removed());
        assert_eq!(mobs[0].health, tireur_hp, "tireur ignoré");
        assert!(mobs[1].health < 20.0, "cible mob blessée par la boule de feu");
        assert!(p.take_fireball_explosion().is_some(), "explosion publiée");
    }

    /// Boule de neige : retirée au premier impact (mur), dégâts 0.
    #[test]
    fn boule_de_neige_se_retire_au_mur() {
        let world = flat_world();
        let mut rng = 13u32;
        let mut p = Projectile::thrown(
            ProjectileKind::Snowball,
            Point3::new(2.5, 300.8, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        // Mur à x=6 (plein, toute hauteur utile).
        let mut world = world;
        for y in 300..=302 {
            world.set_block_world(6, y, 8, BLOCK_STONE);
        }
        let mut outcome = TickOutcome::None;
        for _ in 0..40 {
            outcome = tick(&mut p, &world);
            if p.is_removed() {
                break;
            }
        }
        assert_eq!(outcome, TickOutcome::Hit, "impact signalé (ponte des œufs)");
        assert!(p.is_removed(), "un lancé ne se plante pas");
        assert!(p.position.x < 6.0, "retiré avant le mur");
    }

    /// Œuf : 1/8 de ponte (1 poussin), 1/32 → 4 (ThrownEgg.java:46-50) —
    /// statistique déterministe sur 8000 tirages à graine fixe.
    #[test]
    fn oeuf_ponte_un_sur_huit() {
        let mut rng = 0x00C0_FFEEu32;
        let n = 8000u32;
        let mut hatched = 0u32;
        let mut four = 0u32;
        for _ in 0..n {
            let c = egg_hatch_count(&mut rng);
            if c > 0 {
                hatched += 1;
            }
            if c == 4 {
                four += 1;
            }
        }
        let rate = hatched as f32 / n as f32;
        assert!((rate - 0.125).abs() < 0.025, "1/8 de ponte : {rate}");
        assert!(four < hatched, "1/32 seulement donne 4 poussins");
    }

    /// `LivingEntity.knockback` : horizontal `v/2 − normalisé × 0.4`, vertical
    /// au sol `min(0.4, v.y/2 + 0.4)`.
    #[test]
    fn recul_vanilla_formule() {
        let v = knockback_velocity(Vector3::new(0.0, 0.0, 0.0), true, 0.4, 1.0, 0.0);
        assert!((v.x + 0.4).abs() < 1e-6, "poussé vers -X : {v:?}");
        assert!((v.y - 0.4).abs() < 1e-6);
        let air = knockback_velocity(Vector3::new(0.2, -0.1, 0.0), false, 0.4, 1.0, 0.0);
        assert!((air.x - (0.1 - 0.4)).abs() < 1e-6);
        assert!((air.y + 0.1).abs() < 1e-6, "en l'air : v.y inchangé");
        // Direction dégénérée : vitesse conservée.
        let same = knockback_velocity(Vector3::new(0.3, 0.0, 0.0), true, 0.4, 0.0, 0.0);
        assert_eq!(same, Vector3::new(0.3, 0.0, 0.0));
        // Résistance au recul : la force est multipliée par (1 − résistance) ;
        // à 1.0, la vitesse reste strictement inchangée (branche Vanilla).
        let resisted = knockback_velocity_with_resistance(
            Vector3::new(0.0, 0.0, 0.0),
            true,
            0.4,
            0.5,
            1.0,
            0.0,
        );
        assert!((resisted.x + 0.2).abs() < 1e-6, "x = {}", resisted.x);
        assert!((resisted.y - 0.2).abs() < 1e-6, "y = {}", resisted.y);
        let immune = knockback_velocity_with_resistance(
            Vector3::new(0.3, 0.0, 0.0),
            true,
            0.4,
            1.0,
            1.0,
            0.0,
        );
        assert_eq!(immune, Vector3::new(0.3, 0.0, 0.0));
        let clamped = knockback_velocity_with_resistance(
            Vector3::new(0.0, 0.0, 0.0),
            true,
            0.4,
            5.0,
            1.0,
            0.0,
        );
        assert_eq!(clamped, Vector3::new(0.0, 0.0, 0.0));
    }

    /// Registre thread_local : spawn/take/put/clear.
    #[test]
    fn registre_spawn_take_put() {
        clear_projectiles();
        let mut rng = 1u32;
        let p = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        spawn_projectile(p);
        assert_eq!(projectile_count(), 1);
        let list = take_projectiles();
        assert_eq!(list.len(), 1);
        assert_eq!(projectile_count(), 0);
        put_projectiles(list);
        assert_eq!(projectile_count(), 1);
        clear_projectiles();
        assert_eq!(projectile_count(), 0);
    }

    /// `ProjectileRenderData` : conventions Vanilla du rendu (0 = +Z).
    #[test]
    fn render_data_conventions() {
        let mut rng = 2u32;
        let mut p = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        p.velocity = Vector3::new(0.0, 0.0, 1.0); // +Z → yaw 0
        p.set_rotation_from_velocity(p.velocity);
        p.shake_time = 7;
        p.crit = true;
        let d = p.render_data();
        assert_eq!(d.kind, ProjectileKind::Arrow);
        assert!(d.yaw.abs() < 1e-3, "yaw = {}", d.yaw);
        assert!(d.pitch.abs() < 1e-3);
        assert_eq!(d.shake_time, 7.0);
        assert!(d.crit);
        // +X → yaw 90 ; montée → XRot positif, descente → négatif
        // (AbstractArrow.java:221 : atan2(v.y, horizontale)).
        p.set_rotation_from_velocity(Vector3::new(1.0, 1.0, 0.0));
        assert!((p.yaw - 90.0).abs() < 1e-3, "yaw = {}", p.yaw);
        assert!(
            (p.pitch - 45.0).abs() < 1e-3,
            "montée : pitch = {}",
            p.pitch
        );
        p.set_rotation_from_velocity(Vector3::new(1.0, -1.0, 0.0));
        assert!(p.pitch < 0.0, "descente : pitch = {}", p.pitch);
    }

    /// Une flèche plantée retombe si son bloc disparaît (`shouldFall`,
    /// AbstractArrow.java:246-255) — le `life` repart à 0.
    #[test]
    fn fleche_retombe_si_le_bloc_disparait() {
        let mut world = flat_world();
        let mut rng = 17u32;
        let mut p = Projectile::arrow_from_player(
            Point3::new(2.5, 300.5, 8.5),
            Vector3::new(0.0, -1.0, 0.0),
            0.5,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(0.0, -0.5, 0.0);
        for _ in 0..20 {
            tick(&mut p, &world);
            if p.in_ground {
                break;
            }
        }
        assert!(p.in_ground, "la flèche se plante dans le sol");
        for _ in 0..10 {
            tick(&mut p, &world);
        }
        assert!(p.life > 0);
        // Le bloc sous la flèche disparaît : elle retombe.
        world.set_block_world(2, 299, 8, BLOCK_AIR);
        let y0 = p.position.y;
        let mut fell = false;
        for _ in 0..40 {
            tick(&mut p, &world);
            if p.position.y < y0 - 0.1 {
                fell = true;
                break;
            }
        }
        assert!(fell, "la flèche doit retomber : y={}", p.position.y);
        assert!(!p.in_ground || p.position.y < y0, "état de chute");
    }

    // ── Trident (`ThrownTrident`) ──────────────────────────────────────────

    /// Trident : 8 dégâts fixes + Impaling (2.5 × niveau) sur une créature
    /// aquatique, Channeling met un impact en attente, et `dealtDamage` bloque
    /// les impacts suivants (`ThrownTrident.onHitEntity`).
    #[test]
    fn trident_touche_degats_impaling_et_channeling() {
        clear_projectiles();
        let world = flat_world();
        let mut rng = 31u32;
        let mut mob = Mob::new(MobKind::Guardian, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        let hp = mob.health;
        let mut p = Projectile::trident_from_player(
            Point3::new(8.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            0,
            2, // Impaling II → +5
            true,
            7,
            &mut rng,
        );
        p.position.y = 300.6;
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        let mut mobs = vec![mob];
        let mut ticks = 0;
        while !p.dealt_damage && ticks < 40 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            ticks += 1;
        }
        assert!(p.dealt_damage, "impact enregistré");
        assert_eq!(mobs[0].health, hp - 13.0, "8 + 2.5 × 2 (aquatique)");
        assert!(!p.is_removed(), "le trident ne se retire pas (retour Loyalty)");
        assert!(
            (p.velocity.x + 0.015).abs() < 1e-3,
            "vélocité ×−0.01 : {}",
            p.velocity.x
        );
        let strikes = take_channeling_strikes();
        assert_eq!(strikes.len(), 1, "un éclair Channeling en attente");
        assert!((strikes[0][0] - 12.5).abs() < 1.0);
        // `dealtDamage` : plus aucun impact d'entité.
        let hp2 = mobs[0].health;
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        p.tick(&world, None, &mut mobs, &mut no_hit);
        assert_eq!(mobs[0].health, hp2, "pas de second impact");
        clear_projectiles();
    }

    /// `ThrownTrident.tick` + Loyalty : le trident revient vers les yeux du
    /// joueur, traverse les blocs (`noPhysics`) et est rendu à portée de main.
    #[test]
    fn trident_loyalty_revient_et_est_rendu() {
        clear_projectiles();
        let world = flat_world();
        let mut rng = 41u32;
        let player = PlayerPhysics::new(Point3::new(0.5, 300.0, 0.5));
        let mut p = Projectile::trident_from_player(
            Point3::new(5.5, 301.5, 5.5),
            Vector3::new(1.0, 0.0, 0.0),
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            3,
            0,
            false,
            9,
            &mut rng,
        );
        p.position = Vector3::new(12.0, 300.6, 12.0);
        p.velocity = Vector3::new(0.2, 0.0, 0.2);
        p.dealt_damage = true;
        let mut ticks = 0;
        while !p.is_removed() && ticks < 200 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, Some(&player), &mut [], &mut no_hit);
            ticks += 1;
        }
        assert!(p.is_removed(), "le trident revient en {ticks} ticks");
        assert!(p.no_physics, "retour sans collision de bloc");
        let returns = take_trident_returns();
        assert_eq!(returns.len(), 1);
        assert_eq!(returns[0].0, 9, "pile de trident rendue");
        assert_eq!(returns[0].2, 3, "Loyalty conservé");
        clear_projectiles();
    }

    /// Sans Loyalty, un trident planté reste au sol et ne revient pas ; il est
    /// ramassé par `playerTouch` à portée (pile rendue, pas une flèche).
    #[test]
    fn trident_sans_loyalty_reste_au_sol_puis_ramasse() {
        clear_projectiles();
        let world = flat_world();
        let mut rng = 43u32;
        let player = PlayerPhysics::new(Point3::new(2.5, 300.5, 8.5));
        let mut p = Projectile::trident_from_player(
            Point3::new(2.5, 301.5, 8.5),
            Vector3::new(0.0, -1.0, 0.0),
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            0,
            0,
            false,
            11,
            &mut rng,
        );
        p.position = Vector3::new(2.5, 300.6, 8.5);
        p.velocity = Vector3::new(0.0, -0.5, 0.0);
        for _ in 0..20 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, Some(&player), &mut [], &mut no_hit);
            if p.in_ground {
                break;
            }
        }
        assert!(p.in_ground, "trident planté");
        for _ in 0..10 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, Some(&player), &mut [], &mut no_hit);
            if p.is_removed() {
                break;
            }
        }
        assert!(p.is_removed(), "ramassé à portée");
        let returns = take_trident_returns();
        assert_eq!(returns.len(), 1);
        assert_eq!(returns[0].0, 11);
        clear_projectiles();
    }

    /// Fusée d'arbalète (`FireworkRocketEntity`, `shotAtAngle`) : vol
    /// rectiligne sans gravité, retirée en fin de durée de vie.
    #[test]
    fn fusiere_arbalete_vol_rectiligne_et_duree_de_vie() {
        let world = flat_world();
        let mut rng = 47u32;
        let mut p = Projectile::firework_from_player(
            Point3::new(4.5, 301.5, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            None,
            &mut rng,
        );
        let vy = p.velocity.y;
        assert!(p.lifetime >= 10 && p.lifetime <= 22, "10 + 0..5 + 0..6");
        let mut ticks = 0;
        while !p.is_removed() && ticks < 40 {
            tick(&mut p, &world);
            ticks += 1;
        }
        assert!(p.is_removed(), "retirée après sa durée de vie");
        assert!(
            (p.velocity.y - vy).abs() < 1e-6,
            "shotAtAngle : aucune gravité ({vy} → {})",
            p.velocity.y
        );
    }

    /// Durée de vie `10 × (1 + Flight) + rand(6) + rand(7)` et explosion
    /// publiée : force `5 + 2 × Explosions.size()` (0 sans liste), couleurs et
    /// formes conservées.
    #[test]
    fn fusiere_fireworks_duree_explosion_et_degats() {
        use crate::minecraft_data::{FireworkExplosion, FireworkShape};
        let world = flat_world();
        let fireworks = Fireworks::new(
            2,
            vec![
                FireworkExplosion::new(FireworkShape::LargeBall, vec![0xFF0000], vec![], true, false),
                FireworkExplosion::new(FireworkShape::Star, vec![0x00FF00], vec![0x0000FF], false, true),
            ],
        );
        let mut rng = 7u32;
        let mut p = Projectile::firework_from_player(
            Point3::new(4.5, 301.5, 8.5),
            Vector3::new(0.0, 1.0, 0.0),
            Some(fireworks.clone()),
            &mut rng,
        );
        assert!(
            p.lifetime >= 30 && p.lifetime <= 42,
            "Flight 2 → 30 + 0..5 + 0..6, got {}",
            p.lifetime
        );
        assert_eq!(p.firework_strength(), 9.0);
        tick(&mut p, &world);
        assert!(p.take_launch_sound(), "son au premier tick");
        for _ in 0..80 {
            if p.is_removed() {
                break;
            }
            tick(&mut p, &world);
        }
        let ev = p.take_firework_explosion().expect("explosion publiée");
        assert_eq!(ev.strength, 9.0);
        assert_eq!(ev.fireworks.as_ref().unwrap().explosions, fireworks.explosions);
        assert!((ev.damage_at(0.0) - 9.0).abs() < 1e-5);
        assert!((ev.damage_at(2.5) - 9.0 * 0.5f32.sqrt()).abs() < 1e-4);
        assert_eq!(ev.damage_at(5.0), 0.0);
        assert_eq!(ev.damage_at(6.0), 0.0);
        assert!(p.take_firework_explosion().is_none(), "consommée une fois");
    }

    /// Sans `Explosions`, la fusée explose quand même (force 0) : l'app joue
    /// les `POOF` de `handleEntityEvent(17)` et n'inflige aucun dégât.
    #[test]
    fn fusiere_sans_explosions_force_nulle() {
        let world = flat_world();
        let mut rng = 11u32;
        let mut p = Projectile::firework_placed(
            Vector3::new(4.5, 300.5, 8.5),
            Vector3::new(4.5, 300.0, 8.5),
            Some(Fireworks::new(0, vec![])),
            &mut rng,
        );
        assert_eq!(p.firework_strength(), 0.0);
        let y0 = p.position.y;
        tick(&mut p, &world);
        assert!(p.position.y > y0, "fusée posée : +0.04 vertical");
        for _ in 0..40 {
            if p.is_removed() {
                break;
            }
            tick(&mut p, &world);
        }
        let ev = p.take_firework_explosion().expect("fin de vie");
        assert_eq!(ev.strength, 0.0);
        assert!(!ev.has_explosion());
    }

    /// Élytre : `tick_attached` accélère le joueur le long du regard et la
    /// fusée suit sa position (`FireworkRocketEntity.tick`, attache).
    #[test]
    fn fusiere_elytre_accelere_et_suit_le_joueur() {
        let mut rng = 3u32;
        let mut player = PlayerPhysics::new(Point3::new(0.0, 300.0, 0.0));
        player.fall_flying = true;
        // Regard +X par défaut (yaw 0), vitesse horizontale nulle.
        let mut p = Projectile::firework_attached(&player, None, &mut rng);
        assert!(p.attached_to_player);
        assert!(p.render_data().age < 0.0, "fusée attachée non rendue");
        p.tick_attached(&mut player);
        assert!(player.velocity.x > 0.8, "boost élytre : {}", player.velocity.x);
        assert_eq!(
            p.position,
            Vector3::new(player.position.x, player.position.y, player.position.z)
        );
        assert!(p.take_launch_sound());
    }

    // ── Potions jetables / persistantes ─────────────────────────────────────

    fn potion_at(potion: &str, lingering: bool, position: Vector3<f32>) -> Projectile {
        let mut rng = 5u32;
        let mut p = Projectile::potion(
            Point3::new(position.x, position.y + 1.52, position.z),
            Vector3::new(0.0, 0.0, 1.0),
            PotionContents {
                potion: potion.to_string(),
                custom_effects: Vec::new(),
                custom_color: None,
                lingering,
            },
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.position = position;
        p
    }

    fn entity(kind: MobKind, x: f32, health: f32) -> Mob {
        let mut rng = 9u32;
        let mut mob = Mob::new(kind, Vector3::new(x, 300.0, 0.0), &mut rng);
        mob.position = Vector3::new(x, 300.0, 0.0);
        mob.health = health;
        mob
    }

    /// Zone 4 blocs et durée `(int)(d1 × durée + 0.5)` (`applySplash`).
    #[test]
    fn potion_zone_et_duree_modifiee() {
        let mut rng = 7u32;
        let mut p = potion_at("swiftness", false, Vector3::new(0.0, 300.0, 0.0));
        let _ = &mut rng;
        let mut mobs = vec![
            entity(MobKind::Zombie, 0.0, 20.0),
            entity(MobKind::Cow, 2.5, 10.0),
            entity(MobKind::Pig, 4.1, 10.0),
        ];
        p.potion_hit(None, Some(EntityHit::Mob(0)), &mut mobs, None);
        let direct = mobs[0]
            .effects
            .get("minecraft:speed")
            .expect("effet direct");
        assert_eq!(direct.duration, 3600, "distance nulle : d1 = 1");
        let near = mobs[1]
            .effects
            .get("minecraft:speed")
            .expect("effet à 2,5 blocs");
        // d1 = 1 − 2,5/4 = 0,375 ; 0,375 × 3600 + 0,5 = 1350,5 → 1350.
        assert_eq!(near.duration, 1350);
        assert!(
            mobs[2].effects.get("minecraft:speed").is_none(),
            "à 4,1 blocs : hors rayon"
        );
    }

    /// Effets instantanés et inversion mort-vivant (`applyInstantenousEffect`).
    #[test]
    fn potion_instantanee_et_morts_vivants() {
        // Dégâts : Harming I sur vache (6) et zombie (soin 4).
        let mut p = potion_at("harming", false, Vector3::new(0.0, 300.0, 0.0));
        let mut mobs = vec![
            entity(MobKind::Cow, 0.0, 10.0),
            entity(MobKind::Zombie, 0.0, 10.0),
        ];
        p.potion_hit(None, Some(EntityHit::Mob(0)), &mut mobs, None);
        assert_eq!(mobs[0].health, 4.0, "6 dégâts (6 << 0)");
        assert_eq!(mobs[1].health, 14.0, "zombie : soin 4 (4 << 0)");

        // Soin : Healing I sur vache (soin 4) et zombie (dégâts 6).
        let mut p = potion_at("healing", false, Vector3::new(0.0, 300.0, 0.0));
        let mut mobs = vec![
            entity(MobKind::Cow, 0.0, 4.0),
            entity(MobKind::Zombie, 0.0, 10.0),
        ];
        p.potion_hit(None, Some(EntityHit::Mob(0)), &mut mobs, None);
        assert_eq!(mobs[0].health, 8.0, "soin 4 (4 << 0)");
        // 6 bruts ; Zombie `ARMOR` 2 → 6 × (1 − 0,4/25) = 5,904.
        assert!(
            (mobs[1].health - 4.096).abs() < 1e-4,
            "zombie : 5,904 nets ({})",
            mobs[1].health
        );
    }

    /// Eau (`applyWater`) : 1 dégât aux entités sensibles, pas les autres.
    #[test]
    fn potion_eau_blesse_les_sensibles() {
        let mut p = potion_at("water", false, Vector3::new(0.0, 300.0, 0.0));
        let mut mobs = vec![
            entity(MobKind::Blaze, 1.0, 20.0),
            entity(MobKind::Enderman, 2.0, 40.0),
            entity(MobKind::Cow, 1.0, 10.0),
        ];
        p.potion_hit(None, None, &mut mobs, None);
        assert_eq!(mobs[0].health, 19.0, "blaze sensible à l'eau");
        assert_eq!(mobs[1].health, 39.0, "enderman sensible à l'eau");
        assert_eq!(mobs[2].health, 10.0, "vache non sensible");
        let impact = p.take_potion_impact().expect("impact publié");
        assert!(impact.water);
        assert!(!impact.lingering);
    }

    /// Persistante : `AreaEffectCloud` rayon 3, durée 600, attente 10,
    /// `radiusPerTick = -3/600`, effets de base divisés par 4.
    #[test]
    fn potion_persistante_cree_un_nuage() {
        crate::entity::boss::clear_area_effect_clouds();
        let mut p = potion_at("swiftness", true, Vector3::new(0.0, 300.0, 0.0));
        p.potion_hit(None, None, &mut [], None);
        let impact = p.take_potion_impact().expect("impact publié");
        assert!(impact.lingering);
        crate::entity::boss::with_area_effect_clouds(|clouds| {
            assert_eq!(clouds.len(), 1);
            let cloud = &clouds[0];
            assert_eq!(cloud.radius(), 3.0);
            assert_eq!(cloud.duration(), 600);
            assert_eq!(cloud.wait_time(), 10);
            assert_eq!(cloud.radius_on_use(), -0.5);
            assert!((cloud.radius_per_tick() + 3.0 / 600.0).abs() < 1e-6);
            assert_eq!(cloud.potion(), Some("minecraft:swiftness"));
            assert!(cloud.effects().is_empty(), "pas de copie dans Effects");
            let mut probe = cloud.clone();
            probe.set_wait_time(0);
            let target = crate::entity::boss::CloudTarget {
                id: 0,
                position: cgmath::Vector3::new(0.0, 300.0, 0.0),
                affected_by_potions: true,
            };
            let mut hits = Vec::new();
            for _ in 0..5 {
                hits.extend(probe.tick(&[target]).expect("nuage actif"));
            }
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].effect.id, "minecraft:speed");
            assert_eq!(hits[0].effect.duration, 900, "3600 / 4");
        });
        crate::entity::boss::clear_area_effect_clouds();
    }

    /// `CustomPotionEffects` + `CustomPotionColor` : la couleur forcée
    /// l'emporte et les effets personnalisés suivent la même réduction de
    /// durée ; deux impacts identiques sont déterministes.
    #[test]
    fn potion_effets_personnalises_et_determinisme() {
        let contents = PotionContents {
            potion: String::new(),
            custom_effects: vec![PotionEffectInstance::new(19, 200, 1, false, true)],
            custom_color: Some(0xAB_CD_EF),
            lingering: false,
        };
        let mut impacts = Vec::new();
        for _ in 0..2 {
            let mut rng = 42u32;
            let mut p = Projectile::potion(
                Point3::new(0.0, 301.52, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                contents.clone(),
                Vector3::new(0.0, 0.0, 0.0),
                true,
                &mut rng,
            );
            p.position = Vector3::new(0.0, 300.0, 0.0);
            let mut mobs = vec![entity(MobKind::Cow, 2.0, 20.0)];
            p.potion_hit(None, None, &mut mobs, None);
            let effect = mobs[0].effects.get("minecraft:poison").expect("poison");
            assert_eq!(effect.amplifier, 1);
            // d1 = 1 − 2/4 = 0,5 ; 0,5 × 200 + 0,5 = 100,5 → 100.
            assert_eq!(effect.duration, 100);
            let impact = p.take_potion_impact().expect("impact");
            assert_eq!(impact.color, 0xAB_CD_EF);
            impacts.push(impact);
        }
        assert_eq!(impacts[0], impacts[1], "impact déterministe");
    }

    /// Le joueur reçoit les effets et les dégâts/soins instantanés sous forme
    /// d'événement (l'état `PlayerHealth` vit dans l'app).
    #[test]
    fn potion_impact_joueur() {
        let player = PlayerPhysics::new(Point3::new(0.0, 300.0, 0.0));
        let mut p = potion_at("strong_healing", false, Vector3::new(0.0, 300.0, 0.0));
        p.potion_hit(None, Some(EntityHit::Player), &mut [], Some(&player));
        let impact = p.take_potion_impact().expect("impact");
        // Healing II : 4 << 1 = 8 soin (d1 = 1).
        assert_eq!(impact.player_heal, 8.0);
        assert_eq!(impact.player_damage, 0.0);
        assert!(impact.player_effects.is_empty());

        let mut p = potion_at("swiftness", false, Vector3::new(0.0, 300.0, 0.0));
        p.potion_hit(None, Some(EntityHit::Player), &mut [], Some(&player));
        let impact = p.take_potion_impact().expect("impact");
        assert_eq!(impact.player_effects.len(), 1);
        assert_eq!(impact.player_effects[0].duration, 3600);
    }

    /// `EvokerFangs.tick` : armement, impact magique 6 à `warmup == -8`, son
    /// `entity.evoker_fangs.attack`, retrait après 22 ticks de vie.
    #[test]
    fn evoker_fangs_impact_et_son() {
        let world = flat_world();
        let player = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        let mut rng = 11u32;
        let mut fang =
            Projectile::evoker_fangs(Vector3::new(8.5, 300.0, 8.5), 0.0, 0, &mut rng);
        assert_eq!(fang.kind, ProjectileKind::EvokerFangs);
        assert_eq!(fang.owner, ProjectileOwner::Mob);
        let mut hits = Vec::new();
        for _ in 0..8 {
            fang.tick(&world, Some(&player), &mut [], &mut |dmg, _kb, _on_fire| {
                hits.push(dmg);
                true
            });
        }
        assert_eq!(hits, vec![EVOKER_FANGS_DAMAGE], "impact unique de 6");
        assert_eq!(fang.take_pending_sound(), Some("entity.evoker_fangs.attack"));
        // 22 ticks de vie après l'armement : retiré ensuite.
        let mut removed = false;
        for _ in 0..25 {
            let out = fang.tick(&world, Some(&player), &mut [], &mut |_, _, _| true);
            if out == TickOutcome::Expired {
                removed = true;
                break;
            }
        }
        assert!(removed && fang.is_removed());
    }

    /// Potion de mob : `Witch.performRangedAttack` crée un tir `ProjectileOwner::Mob`
    /// non ramassable, avec la direction `shoot(d0, d1 + d3 × 0.2, d2, 0.75, 8)`.
    #[test]
    fn potion_de_mob_jamais_ramassable() {
        let mut rng = 3u32;
        let contents = PotionContents {
            potion: "poison".to_string(),
            custom_effects: Vec::new(),
            custom_color: None,
            lingering: false,
        };
        let p = Projectile::potion_from_mob(
            Point3::new(8.5, 301.62, 8.5),
            contents,
            0.0,
            0.0,
            5.0,
            0.75,
            8.0,
            &mut rng,
        );
        assert_eq!(p.kind, ProjectileKind::Potion);
        assert_eq!(p.owner, ProjectileOwner::Mob);
        assert_eq!(p.pickup, Pickup::Disallowed);
        assert_eq!(p.potion.unwrap().potion, "poison");
        assert!((p.position.y - 301.52).abs() < 1e-3, "yeux − 0.1");
    }

    /// Enchantements d'arc sur la flèche (`BowItem.releaseUsing`) : Puissance
    /// (+n × 0,5 + 0,5), Punch (niveau → recul × 0,6), Flamme (2000 ticks).
    #[test]
    fn enchantements_d_arc_sur_la_fleche() {
        let mut rng = 17u32;
        let mut p = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        p.apply_bow_enchantments(5, 2, 1);
        assert_eq!(p.base_damage, 5.0, "2 + 5 × 0,5 + 0,5");
        assert_eq!(p.knockback, 2);
        assert_eq!(p.fire_ticks, 2000, "setSecondsOnFire(100)");
        assert!(p.is_on_fire());
        let mut plain = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        plain.apply_bow_enchantments(0, 0, 0);
        assert_eq!(plain.base_damage, ARROW_BASE_DAMAGE);
        assert_eq!(plain.knockback, 0);
        assert!(!plain.is_on_fire());
    }

    /// Flamme : la flèche enflammée embrase le mob 5 s (100 ticks) à l'impact ;
    /// l'embrasement inflige 1 dégât `on_fire` tous les 20 ticks (`Entity.baseTick`).
    #[test]
    fn fleche_flamme_embrase_le_mob_et_brule_par_ticks() {
        let mut world = flat_world();
        let mut rng = 19u32;
        let mut mob = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        mob.health = 20.0;
        // Isole la brûlure de la flèche de la combustion solaire.
        mob.world_daytime = false;
        let mut p = Projectile::arrow_from_player(
            Point3::new(8.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.position.y = 300.6;
        p.crit = false;
        p.apply_bow_enchantments(0, 0, 1);
        let mut mobs = vec![mob];
        let mut ticks = 0;
        while !p.is_removed() && ticks < 40 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            ticks += 1;
        }
        assert!(p.is_removed());
        assert_eq!(mobs[0].fire_ticks, 100, "5 s = 100 ticks");
        assert!(mobs[0].is_on_fire());
        let after_arrow = mobs[0].health;
        assert!(
            (after_arrow - (20.0 - 2.94)).abs() < 1e-4,
            "dégâts de la flèche (2,94 nets) : {after_arrow}"
        );
        for _ in 0..100 {
            mobs[0].tick(&mut world, None);
        }
        // La fenêtre d'invulnérabilité de 20 ticks du coup de flèche
        // recouvre le premier tick de brûlure (`fireTicks == 100` tombe le
        // même tick que l'impact) : 4 × 1 dégât `on_fire` restants, comme
        // dans `LivingEntity.hurt`.
        assert_eq!(mobs[0].health, after_arrow - 4.0, "4 × 1 dégât on_fire");
        assert_eq!(mobs[0].fire_ticks, 0);
        assert!(!mobs[0].is_on_fire());
    }

    /// `AbstractArrow.onHitEntity` : pas d'embrasement d'un enderman ; une
    /// créature immunisée au feu (Blaze) éteint la brûlure ; l'eau éteint la
    /// flèche (`AbstractArrow.tick`) et le mob (`LivingEntity.baseTick`).
    #[test]
    fn flamme_exclut_enderman_immunise_et_eteinte_par_l_eau() {
        let mut world = flat_world();
        let mut rng = 23u32;
        // Enderman : touché par la flèche mais jamais embrasé.
        let mut enderman = Mob::new(MobKind::Enderman, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        enderman.health = 40.0;
        let mut p = Projectile::arrow_from_player(
            Point3::new(8.5, 300.6, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.position = Vector3::new(8.5, 300.6, 8.5);
        p.crit = false;
        p.apply_bow_enchantments(0, 0, 1);
        let mut mobs = vec![enderman];
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            n += 1;
        }
        assert_eq!(mobs[0].fire_ticks, 0, "EnderMan exclu de l'embrasement");

        // Blaze immunisé au feu : `isOnFire` toujours faux, brûlure éteinte.
        let mut blaze = Mob::new(MobKind::Blaze, Vector3::new(4.5, 300.6, 4.5), &mut rng);
        blaze.set_seconds_on_fire(5);
        assert!(!blaze.is_on_fire());
        let hp = blaze.health;
        blaze.tick(&mut world, None);
        assert_eq!(blaze.fire_ticks, 0);
        assert_eq!(blaze.health, hp);

        // Eau : la flèche en vol s'éteint ; le mob dans l'eau aussi.
        world.set_block_world(5, 300, 8, BLOCK_WATER);
        let mut wet = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        wet.position = Vector3::new(5.5, 300.5, 8.5);
        wet.fire_ticks = 2000;
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        wet.tick(&world, None, &mut [], &mut no_hit);
        assert!(!wet.is_on_fire(), "flèche éteinte dans l'eau");
        world.set_block_world(6, 300, 8, BLOCK_WATER);
        let mut wet_mob = Mob::new(MobKind::Zombie, Vector3::new(6.5, 300.0, 8.5), &mut rng);
        wet_mob.set_seconds_on_fire(5);
        wet_mob.tick(&mut world, None);
        assert!(!wet_mob.is_on_fire(), "mob éteint dans l'eau");
    }

    /// Flamme côté joueur : le callback reçoit `on_fire = true` ; la flèche
    /// d'un mob enflammée transmet l'information.
    #[test]
    fn fleche_flamme_signale_l_embrasement_au_joueur() {
        let world = flat_world();
        let mut rng = 29u32;
        let shooter = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        p.apply_bow_enchantments(0, 0, 1);
        let mut seen_fire = None;
        let mut accept = |dmg: f32, _kb: Vector3<f32>, on_fire: bool| {
            seen_fire = Some((dmg, on_fire));
            true
        };
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            p.tick(&world, Some(&player), &mut [], &mut accept);
            n += 1;
        }
        let (dmg, on_fire) = seen_fire.expect("impact joueur");
        assert!(dmg > 0.0);
        assert!(on_fire, "la flèche enflammée signale on_fire");
    }

    /// Flèche spectrale (`SpectralArrow`) : Glowing 200 ticks sur un mob à
    /// l'impact, effet transmis au joueur, ramassage `spectral_arrow`.
    #[test]
    fn fleche_spectrale_glowing_et_ramassage() {
        let world = flat_world();
        let mut rng = 31u32;
        let mut mob = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        mob.health = 20.0;
        let mut p = Projectile::arrow_from_player(
            Point3::new(8.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.position.y = 300.6;
        p.crit = false;
        p.apply_arrow_item("spectral_arrow", None);
        assert_eq!(p.kind, ProjectileKind::SpectralArrow);
        let mut mobs = vec![mob];
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            n += 1;
        }
        let glowing = mobs[0].effects.get("minecraft:glowing").expect("glowing");
        assert_eq!((glowing.duration, glowing.amplifier), (200, 0));
        let (pickup_id, meta) = p.pickup_arrow_stack().expect("ramassage spectral");
        assert_eq!(
            pickup_id,
            crate::minecraft_data::item_id_by_name("spectral_arrow").unwrap() as u16
        );
        assert!(meta.is_none());

        // Impact joueur : l'effet Glowing est mis en file pour l'app.
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let shooter = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        p.apply_arrow_item("spectral_arrow", None);
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            p.tick(&world, Some(&player), &mut [], &mut |_, _, _| true);
            n += 1;
        }
        let fx = p.take_player_arrow_effects().expect("effets joueur");
        assert_eq!(fx.effects.len(), 1);
        assert_eq!(fx.effects[0].id, "minecraft:glowing");
        assert_eq!(fx.effects[0].duration, 200);
    }

    /// `Stray.getArrow` (Stray.java:55-61) : flèche de Stray portant
    /// `CustomPotionEffects` Slow 600 ticks (contre `/8` pour la potion de
    /// base) ; appliquée au joueur et aux mobs à l'impact.
    #[test]
    fn fleche_de_stray_applique_lenteur_600() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 47u32;
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let stray = Mob::new(MobKind::Stray, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let mut p = Projectile::arrow_from_mob(&stray, &player, 2, &mut rng);
        assert!(p.arrow_potion.is_some(), "effet Stray sur la flèche");
        let effects = p.arrow_potion_effects();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].name(), Some("slowness"));
        assert_eq!(effects[0].amplifier, 0);
        assert_eq!(effects[0].duration, 600, "durée pleine des effets personnalisés");
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            p.tick(&world, Some(&player), &mut [], &mut |_, _, _| true);
            n += 1;
        }
        let fx = p.take_player_arrow_effects().expect("effets joueur");
        assert_eq!(fx.effects.len(), 1);
        assert_eq!(fx.effects[0].id, "minecraft:slowness");
        assert_eq!(fx.effects[0].duration, 600);
        assert_eq!(fx.effects[0].amplifier, 0);

        // Une flèche de squelette ordinaire n'a pas d'effet.
        let skeleton = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let plain = Projectile::arrow_from_mob(&skeleton, &player, 2, &mut rng);
        assert!(plain.arrow_potion.is_none());

        // Impact sur un mob : Lenteur 600 ticks ajoutée à l'effet actif.
        let zombie = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        let mut mobs = vec![zombie];
        let mut p = Projectile::arrow_from_mob_at(
            &stray,
            Vector3::new(12.5, 300.0, 8.5),
            1.95,
            2,
            &mut rng,
        );
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            n += 1;
        }
        let slow = mobs[0].effects.get("minecraft:slowness").expect("Lenteur mob");
        assert_eq!((slow.duration, slow.amplifier), (600, 0));
    }

    /// Flèche trempée (`Arrow.setEffectsFromItem` / `doPostHurtEffects`) :
    /// effets de base `/8` (minimum 1), effets personnalisés pleins, NBT
    /// conservé au ramassage, potion instantanée pour le joueur, usure des
    /// effets personnalisés après 600 ticks plantée.
    #[test]
    fn fleche_trempee_effets_pickup_instant_et_expiration() {
        let mut world = flat_world();
        let mut rng = 37u32;
        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.potion = Some("swiftness".to_string());
        meta.custom_potion_effects
            .push(PotionEffectInstance::new(16, 200, 0, false, true));
        meta.custom_potion_color = Some(0xAA5511);

        let mut mob = Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng);
        mob.health = 20.0;
        let mut p = Projectile::arrow_from_player(
            Point3::new(8.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.position.y = 300.6;
        p.crit = false;
        p.apply_arrow_item("tipped_arrow", Some(&meta));
        let mut mobs = vec![mob];
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            n += 1;
        }
        let speed = mobs[0].effects.get("minecraft:speed").expect("speed");
        assert_eq!(speed.duration, 450, "3600 / 8");
        let night = mobs[0]
            .effects
            .get("minecraft:night_vision")
            .expect("effet personnalisé");
        assert_eq!(night.duration, 200, "durée pleine");
        let (pickup_id, pickup_meta) = p.pickup_arrow_stack().expect("tipped pickup");
        assert_eq!(
            pickup_id,
            crate::minecraft_data::item_id_by_name("tipped_arrow").unwrap() as u16
        );
        let pickup_meta = pickup_meta.expect("NBT Potion");
        assert_eq!(pickup_meta.potion.as_deref(), Some("swiftness"));
        assert_eq!(pickup_meta.custom_potion_effects.len(), 1);
        assert_eq!(pickup_meta.custom_potion_effects[0].duration, 200);
        assert_eq!(pickup_meta.custom_potion_color, Some(0xAA5511));

        // Potion instantanée : Dégâts 6 + Saturation niveau 2 pour le joueur.
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let shooter = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let mut harming = crate::minecraft_data::ItemMeta::new();
        harming.potion = Some("harming".to_string());
        harming.custom_potion_effects
            .push(PotionEffectInstance::new(23, 1, 1, false, true));
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        p.apply_arrow_item("tipped_arrow", Some(&harming));
        let mut n = 0;
        while !p.is_removed() && n < 40 {
            p.tick(&world, Some(&player), &mut [], &mut |_, _, _| true);
            n += 1;
        }
        let fx = p.take_player_arrow_effects().expect("impact joueur");
        assert_eq!(fx.damage, 6.0, "instant_damage I");
        assert_eq!(fx.saturation, 2, "amp 1 → niveau 2");
        assert!(fx.effects.is_empty());

        // Expiration après 600 ticks plantée (effets personnalisés présents).
        let mut planted = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        planted.position = Vector3::new(5.5, 300.0, 8.5);
        planted.in_ground = true;
        planted.in_ground_time = 599;
        planted.last_block_state = Some(world.get_state_world(5, 300, 8));
        planted.apply_tipped_arrow_contents(
            Some("swiftness"),
            &[PotionEffectInstance::new(16, 200, 0, false, true)],
            None,
        );
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        planted.tick(&world, None, &mut [], &mut no_hit);
        assert!(planted.arrow_potion.is_none(), "effets expirés à 600 ticks");
        let (id, meta) = planted.pickup_arrow_stack().unwrap();
        assert_eq!(
            id,
            crate::minecraft_data::item_id_by_name("arrow").unwrap() as u16
        );
        assert!(meta.is_none(), "redevient une flèche normale");
    }

    /// Percement (`AbstractArrow.getPierceLevel`) : avec PierceLevel 1, la
    /// flèche traverse 2 mobs et se retire sans blesser le 3e
    /// (`piercingIgnoreEntityIds.size() >= pierceLevel + 1`).
    #[test]
    fn fleche_percante_traverse_les_mobs_et_s_arrete() {
        let world = flat_world();
        let mut rng = 53u32;
        let mut mobs = vec![
            Mob::new(MobKind::Zombie, Vector3::new(6.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Zombie, Vector3::new(9.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Zombie, Vector3::new(12.5, 300.0, 8.5), &mut rng),
        ];
        for m in &mut mobs {
            m.health = 20.0;
        }
        let mut p = Projectile::arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.velocity = Vector3::new(2.0, 0.0, 0.0);
        p.position = Vector3::new(2.5, 300.6, 8.5);
        p.pierce_level = 1;
        let mut ticks = 0;
        while !p.is_removed() && ticks < 30 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            ticks += 1;
        }
        assert!(p.is_removed(), "retirée au 3e mob (pierce + 1)");
        assert!(mobs[0].health < 20.0, "1er mob traversé");
        assert!(mobs[1].health < 20.0, "2e mob traversé");
        assert_eq!(mobs[2].health, 20.0, "3e mob épargné");
        assert_eq!(mobs[0].arrow_count, 0, "percement : aucune flèche plantée");
        assert_eq!(mobs[1].arrow_count, 0);

        // Sans percement : arrêt au premier mob.
        let mut only = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(6.5, 300.0, 8.5),
            &mut rng,
        )];
        only[0].health = 20.0;
        let mut p2 = Projectile::arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p2.velocity = Vector3::new(2.0, 0.0, 0.0);
        p2.position = Vector3::new(2.5, 300.6, 8.5);
        let mut n = 0;
        while !p2.is_removed() && n < 10 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p2.tick(&world, None, &mut only, &mut no_hit);
            n += 1;
        }
        assert!(p2.is_removed());
        assert!(only[0].health < 20.0);
        assert_eq!(only[0].arrow_count, 1, "flèche sans percement plantée");
    }

    /// `KILLED_BY_CROSSBOW` (`AbstractArrow.onHitEntity` l. 357-368) :
    /// seule une flèche d'arbalète du joueur publie des événements, avec la
    /// liste cumulée `piercedAndKilledEntities` en percement ; le plantage
    /// dans un bloc remet `shotFromCrossbow` à faux (`onHitBlock` l. 404).
    #[test]
    fn fleche_d_arbalete_publie_les_victimes_tuees() {
        let world = flat_world();
        let mut rng = 131u32;
        let mut mobs = vec![
            Mob::new(MobKind::Zombie, Vector3::new(5.5, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Zombie, Vector3::new(8.5, 300.0, 8.5), &mut rng),
        ];
        for m in &mut mobs {
            m.health = 1.0;
        }
        let mut p = Projectile::crossbow_arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            false,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        assert!(p.shot_from_crossbow);
        p.position = Vector3::new(2.5, 300.6, 8.5);
        p.velocity = Vector3::new(2.0, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 10.0;
        p.pierce_level = 1;
        let mut events = Vec::new();
        for _ in 0..10 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, None, &mut mobs, &mut no_hit);
            events.extend(p.take_crossbow_kill_events());
            if p.is_removed() {
                break;
            }
        }
        assert_eq!(events, vec![vec![0usize], vec![0usize, 1usize]]);
        assert!(mobs[0].is_dead() && mobs[1].is_dead());

        // Flèche d'arc ordinaire : aucun événement d'arbalète.
        let mut rng = 133u32;
        let mut only = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(5.5, 300.0, 8.5),
            &mut rng,
        )];
        only[0].health = 1.0;
        let mut bow = Projectile::arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        assert!(!bow.shot_from_crossbow);
        bow.position = Vector3::new(2.5, 300.6, 8.5);
        bow.velocity = Vector3::new(2.0, 0.0, 0.0);
        bow.crit = false;
        bow.base_damage = 10.0;
        for _ in 0..5 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            bow.tick(&world, None, &mut only, &mut no_hit);
            assert!(bow.take_crossbow_kill_events().is_empty());
            if bow.is_removed() {
                break;
            }
        }
        assert!(only[0].is_dead(), "la flèche d'arc tue bien la cible");

        // Plantage dans un bloc : `shotFromCrossbow = false` et liste vidée.
        let mut rng = 135u32;
        let mut stuck = Projectile::crossbow_arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            false,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        stuck.position = Vector3::new(2.5, 300.6, 8.5);
        stuck.velocity = Vector3::new(2.0, -1.0, 0.0);
        stuck.pierce_level = 1;
        stuck.crossbow_killed_mobs.push(0);
        for _ in 0..10 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            stuck.tick(&world, None, &mut [], &mut no_hit);
            if stuck.in_ground {
                break;
            }
        }
        assert!(stuck.in_ground);
        assert!(!stuck.shot_from_crossbow);
        assert!(stuck.crossbow_killed_mobs.is_empty());
        assert!(stuck.take_crossbow_kill_events().is_empty());
    }

    /// Œil de l'Ender : cible à 12 blocs dans la direction du stronghold
    /// (`y + 8`) au-delà de 12 blocs, cible exacte en deçà ; vol sans
    /// collision, orientation lissée, mort à `life > 80` et événement de
    /// butin (`surviveAfterDeath`, pile d'origine).
    #[test]
    fn oeil_de_l_ender_ciblage_vol_et_mort() {
        let start = Vector3::new(2.0, 300.0, 2.0);
        let mut rng = 77u32;
        let far = Projectile::eye_of_ender(start, (200, 64, 2), None, &mut rng);
        assert_eq!(far.kind, ProjectileKind::EyeOfEnder);
        assert_eq!(far.owner, ProjectileOwner::Player);
        assert_eq!(far.pickup, Pickup::Disallowed);
        assert!((far.eye_target.x - 14.0).abs() < 1e-4, "12 blocs vers +x");
        assert!((far.eye_target.y - 308.0).abs() < 1e-4, "y + 8");
        assert!((far.eye_target.z - 2.0).abs() < 1e-4);
        let near = Projectile::eye_of_ender(start, (5, 64, 2), None, &mut rng);
        assert_eq!(near.eye_target, Vector3::new(5.0, 64.0, 2.0));

        let mut meta = crate::minecraft_data::ItemMeta::new();
        meta.custom_name = Some("Œil".to_string());
        let mut eye =
            Projectile::eye_of_ender(start, (200, 300, 2), Some(meta.clone()), &mut rng);
        let survive = eye.eye_survive;
        let world = flat_world();
        let mut expired = None;
        for n in 1..=100 {
            if tick(&mut eye, &world) == TickOutcome::Expired {
                expired = Some(n);
                break;
            }
        }
        assert_eq!(expired, Some(81), "life > 80 (1er tick → life = 1)");
        assert!(eye.is_removed());
        let death = eye.take_eye_death().expect("mort publiée");
        assert_eq!(death.survive, survive);
        assert_eq!(death.meta, Some(meta), "pile d'origine conservée");
        assert_eq!(death.position, eye.position);
        assert!(
            death.position.x > start.x + 0.5,
            "l'œil avance vers la cible : {:?}",
            death.position
        );
        assert!(
            death.position.y > start.y,
            "l'œil monte vers y + 8 : {:?}",
            death.position
        );
        assert!(eye.take_eye_death().is_none(), "événement consommé");
    }

    /// Boules de feu : `AbstractHurtingProjectile` (power = direction × 0,1,
    /// inertie 0,95 / 0,8 dans l'eau), `SmallFireball` 5 dégâts + 5 s de feu
    /// et feu au sol, `LargeFireball` 6 dégâts + explosion de puissance 1.
    #[test]
    fn boules_de_feu_physique_et_impacts() {
        let mut world = flat_world();
        // Physique : vélocité initiale nulle, accélération +0,1×0,95/tick.
        let mut rng = 31u32;
        let mut small = Projectile::small_fireball_from_mob(
            Vector3::new(2.5, 300.6, 8.5),
            1.0,
            0.0,
            0.0,
            &mut rng,
        );
        assert_eq!(small.kind, ProjectileKind::SmallFireball);
        assert_eq!(small.owner, ProjectileOwner::Mob);
        assert_eq!(small.pickup, Pickup::Disallowed);
        assert!((small.fireball_power.x - 0.1).abs() < 1e-6);
        assert_eq!(small.velocity, Vector3::new(0.0, 0.0, 0.0));
        let _ = tick(&mut small, &world);
        assert_eq!(small.position, Vector3::new(2.5, 300.6, 8.5));
        assert!((small.velocity.x - 0.095).abs() < 1e-5);
        let _ = tick(&mut small, &world);
        assert!((small.position.x - 2.595).abs() < 1e-4);
        assert!((small.velocity.x - 0.18525).abs() < 1e-4);

        // Eau : inertie 0,8.
        world.set_block_world(2, 300, 8, BLOCK_WATER);
        small.position = Vector3::new(2.5, 300.0, 8.5);
        small.velocity = Vector3::new(0.5, 0.0, 0.0);
        let _ = tick(&mut small, &world);
        assert!((small.velocity.x - (0.5 + 0.1) * 0.8).abs() < 1e-4);
        world.set_block_world(2, 300, 8, BLOCK_AIR);

        // Impact bloc : `SmallFireball` signale la case à enflammer.
        world.set_block_world(4, 300, 8, BLOCK_STONE);
        let mut rng = 37u32;
        let mut wall = Projectile::small_fireball_from_mob(
            Vector3::new(3.5, 300.6, 8.5),
            1.0,
            0.0,
            0.0,
            &mut rng,
        );
        wall.velocity = Vector3::new(2.0, 0.0, 0.0);
        let outcome = tick(&mut wall, &world);
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(wall.is_removed());
        assert_eq!(
            wall.take_fireball_block_fire(),
            Some(((4, 300, 8), (-1, 0, 0))),
            "bloc touché + normale Ouest"
        );
        world.set_block_world(4, 300, 8, BLOCK_AIR);

        // Impact joueur : 5 dégâts et embrasement pour `SmallFireball`.
        let player = PlayerPhysics::new(Point3::new(4.5, 300.0, 8.5));
        let mut rng = 41u32;
        let mut hit_player = Projectile::small_fireball_from_mob(
            Vector3::new(3.3, 300.6, 8.5),
            1.0,
            0.0,
            0.0,
            &mut rng,
        );
        hit_player.velocity = Vector3::new(2.0, 0.0, 0.0);
        let mut player_hit = None;
        let mut no_mobs: Vec<Mob> = Vec::new();
        let outcome = hit_player.tick(
            &world,
            Some(&player),
            &mut no_mobs,
            &mut |dmg, _kb, on_fire| {
                player_hit = Some((dmg, on_fire));
                true
            },
        );
        assert_eq!(outcome, TickOutcome::Hit);
        assert_eq!(player_hit, Some((5.0, true)));
        assert!(hit_player.is_removed());
        assert!(hit_player.take_fireball_explosion().is_none());

        // Impact bloc : `LargeFireball` publie l'explosion (puissance 1).
        world.set_block_world(4, 301, 8, BLOCK_STONE);
        let mut rng = 43u32;
        let mut large = Projectile::large_fireball_from_mob(
            Vector3::new(3.5, 301.6, 8.5),
            1.0,
            0.0,
            0.0,
            1,
            &mut rng,
        );
        assert_eq!(large.kind, ProjectileKind::Fireball);
        assert_eq!(large.explosion_power, 1);
        large.owner_kind = Some(crate::entity::registry::MobKind::Ghast);
        large.velocity = Vector3::new(2.0, 0.0, 0.0);
        let outcome = tick(&mut large, &world);
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(large.is_removed());
        let explosion = large.take_fireball_explosion().expect("explosion");
        assert_eq!(explosion.power, 1);
        assert_eq!(
            explosion.owner,
            Some(crate::world::block_entity::tnt::TntOwner::Mob(
                crate::entity::registry::MobKind::Ghast
            )),
            "Projectile.getOwner → source indirecte de l'explosion"
        );
        assert!((explosion.position.x - 3.5).abs() < 1e-4);
        assert!(large.take_fireball_block_fire().is_none());
    }

    // ── Percement, flèches trempées et spectrales (1.20.1) ─────────────────

    /// Tick une flèche jusqu'à son retrait (impact), au plus 40 ticks.
    fn tick_jusqu_impact(p: &mut Projectile, world: &World, mobs: &mut [Mob]) {
        let mut no_hit = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| true;
        for _ in 0..40 {
            p.tick(world, None, &mut *mobs, &mut no_hit);
            if p.is_removed() {
                break;
            }
        }
    }

    /// Flèche de joueur sans critique (3 dégâts : vitesse 1,5 × base 2)
    /// touchant le premier mob de `mobs` (placé en `x + 4`) ; `potion` et
    /// `custom_effects` reproduisent `Arrow.setEffectsFromItem`.
    fn fleche_trempee_sur_premier_mob(
        world: &World,
        mobs: &mut [Mob],
        potion: Option<&str>,
        custom_effects: &[PotionEffectInstance],
    ) -> Projectile {
        let mut rng = 89u32;
        let (tx, ty, tz) = (mobs[0].position.x, mobs[0].position.y, mobs[0].position.z);
        let mut p = Projectile::arrow_from_player(
            Point3::new(tx - 4.0, ty + 1.6, tz),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.position = Vector3::new(tx - 4.0, ty + 0.6, tz);
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        p.apply_tipped_arrow_contents(potion, custom_effects, None);
        tick_jusqu_impact(&mut p, world, mobs);
        p
    }

    /// `AbstractArrow.getPierceLevel` + boucle de tick : pour `pierce_level`
    /// = 1, 2 et 3, la flèche blesse `pierce_level + 1` entités puis, en
    /// rencontrant l'entité suivante dans le **même tick**, est retirée sans
    /// la blesser (`piercingIgnoreEntityIds.size() >= pierceLevel + 1`,
    /// AbstractArrow.java:293-305). Les entités sont serrées dans un seul
    /// segment de tick (boucle `while (!isRemoved())` de Vanilla) ; une
    /// flèche normale blesse la première entité et se retire.
    #[test]
    fn fleche_percante_nombres_et_meme_tick() {
        let world = flat_world();
        for level in 1..=3i32 {
            let mut rng = 60u32 + level as u32;
            let count = (level + 2) as usize; // level + 1 blessées + 1 épargnée
            let mut mobs: Vec<Mob> = (0..count)
                .map(|i| {
                    let x = 2.8 + i as f32 * 0.5;
                    Mob::new(MobKind::Zombie, Vector3::new(x, 300.0, 8.5), &mut rng)
                })
                .collect();
            for m in &mut mobs {
                m.health = 20.0;
            }
            let mut p = Projectile::arrow_from_player(
                Point3::new(1.5, 301.52, 8.5),
                Vector3::new(1.0, 0.0, 0.0),
                1.0,
                false,
                Vector3::new(0.0, 0.0, 0.0),
                true,
                &mut rng,
            );
            p.position = Vector3::new(1.5, 300.6, 8.5);
            p.velocity = Vector3::new(5.0, 0.0, 0.0);
            p.crit = false;
            p.base_damage = 2.0;
            p.pierce_level = level;
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            let outcome = p.tick(&world, None, &mut mobs, &mut no_hit);
            assert_eq!(outcome, TickOutcome::Hit);
            assert!(p.is_removed(), "level {level} : retirée sur l'entité en trop");
            let limite = (level + 1) as usize;
            for (i, m) in mobs.iter().enumerate().take(limite) {
                // 10 bruts ; Zombie `ARMOR` 2 → 9,84 nets.
                assert!(
                    (m.health - 10.16).abs() < 1e-4,
                    "level {level} : entité {i} blessée une seule fois (9,84 nets : {})",
                    m.health
                );
            }
            assert_eq!(
                mobs[limite].health, 20.0,
                "level {level} : l'entité au-delà de pierce+1 est épargnée"
            );
        }

        // Flèche normale (`pierce_level == 0`) : 1 impact puis discard, même
        // avec une seconde entité dans le même segment.
        let mut rng = 67u32;
        let mut mobs = vec![
            Mob::new(MobKind::Zombie, Vector3::new(2.8, 300.0, 8.5), &mut rng),
            Mob::new(MobKind::Zombie, Vector3::new(3.3, 300.0, 8.5), &mut rng),
        ];
        for m in &mut mobs {
            m.health = 20.0;
        }
        let mut p = Projectile::arrow_from_player(
            Point3::new(1.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.position = Vector3::new(1.5, 300.6, 8.5);
        p.velocity = Vector3::new(5.0, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        p.tick(&world, None, &mut mobs, &mut no_hit);
        assert!(p.is_removed());
        // 10 bruts ; Zombie `ARMOR` 2 → 9,84 nets.
        assert!((mobs[0].health - 10.16).abs() < 1e-4, "{}", mobs[0].health);
        assert_eq!(mobs[1].health, 20.0, "sans percement, 2e entité intacte");
    }

    /// Une flèche percante ne retouche jamais une entité déjà traversée et
    /// continue son vol après l'impact.
    #[test]
    fn fleche_percante_ne_retouche_pas_et_continue() {
        let world = flat_world();
        let mut rng = 71u32;
        let mut mobs = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(4.0, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 20.0;
        let mut p = Projectile::arrow_from_player(
            Point3::new(1.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.position = Vector3::new(1.5, 300.6, 8.5);
        p.velocity = Vector3::new(4.0, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        p.pierce_level = 2;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let out = p.tick(&world, None, &mut mobs, &mut no_hit);
        assert_eq!(out, TickOutcome::Hit);
        assert!(!p.is_removed(), "perce : la flèche continue en vol");
        assert!(!p.in_ground);
        assert!((mobs[0].health - 12.128).abs() < 1e-4, "8 bruts → 7,872 nets ({})", mobs[0].health);
        assert_eq!(p.pierced_mobs, vec![0]);
        assert!(p.position.x > 5.0, "la flèche a dépassé sa cible");
        // Tick suivant : la même entité est ignorée (`canHitEntity`), pas de
        // second impact.
        p.tick(&world, None, &mut mobs, &mut no_hit);
        assert!((mobs[0].health - 12.128).abs() < 1e-4, "pas de re-touche");
        assert!(!p.is_removed());
    }

    /// `AbstractArrow.onHitBlock` : la flèche (même percante) se plante au
    /// premier bloc, remet `pierce_level` à 0 et vide les entités percées ;
    /// le recul Punch est conservé (Vanilla), le critique annulé, et une
    /// entité derrière le mur n'est pas touchée.
    #[test]
    fn fleche_percante_s_arrete_au_bloc_et_se_plante() {
        let mut world = flat_world();
        for y in 300..=302 {
            world.set_block_world(6, y, 8, BLOCK_STONE);
        }
        let mut rng = 73u32;
        let mut mobs = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(8.0, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 20.0;
        let mut p = Projectile::arrow_from_player(
            Point3::new(2.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.position = Vector3::new(2.5, 300.6, 8.5);
        p.velocity = Vector3::new(5.0, 0.0, 0.0);
        p.crit = true;
        p.knockback = 2;
        p.pierce_level = 3;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let out = p.tick(&world, None, &mut mobs, &mut no_hit);
        assert_eq!(out, TickOutcome::Hit);
        assert!(p.in_ground, "plantée dans le mur");
        assert!(!p.is_removed(), "une flèche plantée reste au sol");
        assert_eq!(p.pierce_level, 0, "onHitBlock remet le percement à 0");
        assert!(p.pierced_mobs.is_empty());
        assert!(!p.pierced_player);
        assert!(!p.crit, "critique annulée");
        assert_eq!(p.shake_time, ARROW_SHAKE_TICKS);
        assert_eq!(p.knockback, 2, "Punch conservé par onHitBlock (Vanilla)");
        assert!(
            p.position.x < 6.0,
            "recul de 0,05 devant la face : {}",
            p.position.x
        );
        assert_eq!(mobs[0].health, 20.0, "entité derrière le mur épargnée");
        // Tick suivant : reste plantée, la vie court.
        p.tick(&world, None, &mut mobs, &mut no_hit);
        assert!(p.in_ground && !p.is_removed());
        assert!(p.life >= 1);
        assert_eq!(mobs[0].health, 20.0);
    }

    /// Flèche percante d'un mob : le joueur n'est touché qu'une fois
    /// (`pierced_player`), la flèche continue son vol au lieu d'être retirée.
    #[test]
    fn fleche_percante_de_mob_ne_touche_le_joueur_qu_une_fois() {
        let world = flat_world();
        let mut rng = 79u32;
        let shooter = Mob::new(MobKind::Skeleton, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut p = Projectile::arrow_from_mob(&shooter, &player, 2, &mut rng);
        p.position = Vector3::new(8.0, 300.6, 8.5);
        p.velocity = Vector3::new(1.6, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        p.pierce_level = 1;
        let mut hits = 0;
        let mut accept = |_dmg: f32, _kb: Vector3<f32>, _on_fire: bool| {
            hits += 1;
            true
        };
        for _ in 0..4 {
            p.tick(&world, Some(&player), &mut [], &mut accept);
        }
        assert_eq!(hits, 1, "une flèche percante de mob ne retouche pas le joueur");
        assert!(!p.is_removed(), "elle poursuit son vol après le joueur");
        assert!(p.pierced_player);
    }

    /// Flèche trempée (`Arrow.doPostHurtEffects`) : effets de base divisés par
    /// 8 (minimum 1) avec amplificateur conservé, effets personnalisés à
    /// durée pleine ; Harming/Healing instantanés avec inversion mort-vivant.
    #[test]
    fn fleche_trempee_durees_amplificateurs_instant_et_morts_vivants() {
        let world = flat_world();
        let mut rng = 97u32;
        // Poison fort (432 ticks, amp 1) : 432 / 8 = 54 ticks, amp 1 conservé ;
        // effet personnalisé (régénération amp 1, 200 ticks) : durée pleine.
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 20.0;
        let custom = [PotionEffectInstance::new(10, 200, 1, false, true)];
        let p = fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("strong_poison"), &custom);
        assert!(p.is_removed());
        let poison = mobs[0].effects.get("minecraft:poison").expect("poison");
        assert_eq!((poison.duration, poison.amplifier), (54, 1));
        let regen = mobs[0]
            .effects
            .get("minecraft:regeneration")
            .expect("régénération personnalisée");
        assert_eq!((regen.duration, regen.amplifier), (200, 1));
        assert_eq!(mobs[0].health, 17.0, "3 dégâts de flèche (1,5 × 2)");

        // Poison I : 900 / 8 = 112 ticks, amplificateur 0.
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("poison"), &[]);
        let poison = mobs[0].effects.get("minecraft:poison").expect("poison");
        assert_eq!((poison.duration, poison.amplifier), (112, 0));

        // Harming I : 6 dégâts bruts magiques la même fenêtre que les 3 de
        // la flèche (`LivingEntity.hurt` : seule la différence 6 − 3 = 3
        // s'ajoute), soit 10 → 10 − 3 − 3 = 4.
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 10.0;
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("harming"), &[]);
        assert_eq!(mobs[0].health, 4.0, "Harming I : différence 3 dans la fenêtre");

        // Strong harming (amp 1) : 12 bruts → différence 12 − 3 = 9 ajoutée
        // aux 3 de la flèche (20 → 20 − 12 = 8).
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 20.0;
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("strong_harming"), &[]);
        assert_eq!(mobs[0].health, 8.0, "Strong harming : 9 de différence");

        // Healing I sur vache : soin +4 mais plafonne aux 10 PV max (10 − 3 + 4 → 10).
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 10.0;
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("healing"), &[]);
        assert_eq!(mobs[0].health, 10.0, "Healing I plafonné aux PV max");
    }

    /// Immunités et fusion des effets : un mort-vivant ignore Poison et
    /// Régénération (`LivingEntity.canBeAffected`) et subit l'inversion de
    /// Harming/Healing ; un effet existant plus fort n'est pas écrasé.
    #[test]
    fn fleche_trempee_immunite_et_fusion_effets() {
        let world = flat_world();
        let mut rng = 101u32;
        // Mort-vivant : Poison (base + custom) et Régénération custom ignorés.
        let mut mobs = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 10.0;
        let custom = [
            PotionEffectInstance::new(19, 200, 0, false, true), // poison
            PotionEffectInstance::new(10, 200, 0, false, true), // regen
        ];
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("poison"), &custom);
        assert!(mobs[0].effects.get("minecraft:poison").is_none());
        assert!(mobs[0].effects.get("minecraft:regeneration").is_none());
        assert!((mobs[0].health - 7.06).abs() < 1e-4, "3 bruts → 2,94 nets ({})", mobs[0].health);

        // Harming sur zombie : inversion → soin 4 (pas 6).
        let mut mobs = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 10.0;
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("harming"), &[]);
        // 3 bruts → 2,94 nets ; puis soin inversé 4 (pas d'armure sur le soin).
        assert!((mobs[0].health - 11.06).abs() < 1e-4, "10 − 2,94 + 4 ({})", mobs[0].health);

        // Healing sur zombie : inversion → 6 bruts dans la fenêtre de la
        // flèche (différence 3) : 10 → 10 − 3 − 3 = 4.
        let mut mobs = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].health = 10.0;
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("healing"), &[]);
        // 3 bruts → 2,94 nets, puis différence 3 bruts → 2,94 nets.
        assert!(
            (mobs[0].health - 4.12).abs() < 1e-4,
            "10 − 2,94 − 2,94 (différence inversée) ({})",
            mobs[0].health
        );

        // Effet existant plus fort et plus long : non écrasé par l'effet de
        // base plus faible de la flèche (`ActiveEffects::add`).
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].add_effect(ActiveEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 1,
            duration: 500,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("poison"), &[]);
        let poison = mobs[0].effects.get("minecraft:poison").expect("poison");
        assert_eq!(
            (poison.duration, poison.amplifier),
            (500, 1),
            "effet existant plus fort conservé"
        );

        // Même amplificateur, durée existante plus courte : rafraîchie.
        let mut mobs = vec![Mob::new(
            MobKind::Cow,
            Vector3::new(12.5, 300.0, 8.5),
            &mut rng,
        )];
        mobs[0].add_effect(ActiveEffect {
            id: "minecraft:poison".to_string(),
            amplifier: 0,
            duration: 50,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        fleche_trempee_sur_premier_mob(&world, &mut mobs, Some("poison"), &[]);
        let poison = mobs[0].effects.get("minecraft:poison").expect("poison");
        assert_eq!((poison.duration, poison.amplifier), (112, 0));
    }

    /// Flèche spectrale percante (`SpectralArrow` + `Piercing`) : Glowing 200
    /// ticks appliqué à chaque cible traversée ; la cible au-delà de
    /// `pierce_level + 1` est épargnée ; le nom d'item avec namespace est
    /// accepté par `apply_arrow_item`.
    #[test]
    fn fleche_spectrale_percante_applique_glowing_a_chaque_cible() {
        let world = flat_world();
        let mut rng = 103u32;
        let mut mobs: Vec<Mob> = (0..3)
            .map(|i| {
                let x = 2.8 + i as f32 * 0.5;
                Mob::new(MobKind::Zombie, Vector3::new(x, 300.0, 8.5), &mut rng)
            })
            .collect();
        for m in &mut mobs {
            m.health = 20.0;
        }
        let mut p = Projectile::arrow_from_player(
            Point3::new(1.5, 301.52, 8.5),
            Vector3::new(1.0, 0.0, 0.0),
            1.0,
            false,
            Vector3::new(0.0, 0.0, 0.0),
            true,
            &mut rng,
        );
        p.position = Vector3::new(1.5, 300.6, 8.5);
        p.velocity = Vector3::new(5.0, 0.0, 0.0);
        p.crit = false;
        p.base_damage = 2.0;
        p.pierce_level = 1;
        p.apply_arrow_item("minecraft:spectral_arrow", None);
        assert_eq!(p.kind, ProjectileKind::SpectralArrow);
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        p.tick(&world, None, &mut mobs, &mut no_hit);
        assert!(p.is_removed(), "3e cible : percement level 1 épuisé");
        for i in 0..2 {
            let glowing = mobs[i]
                .effects
                .get("minecraft:glowing")
                .expect("glowing");
            assert_eq!((glowing.duration, glowing.amplifier), (200, 0));
            assert!((mobs[i].health - 10.16).abs() < 1e-4, "10 bruts → 9,84 nets ({})", mobs[i].health);
        }
        assert!(mobs[2].effects.get("minecraft:glowing").is_none());
        assert_eq!(mobs[2].health, 20.0);
    }

    /// `ShulkerBullet.hurt` / `destroy` : attaque joueur (rayon), destruction
    /// avec son + 15 `CRIT` et marqueur `GameEvent.ENTITY_DAMAGE`.
    #[test]
    fn projectile_shulker_detruit_par_attaque_et_signal_entity_damage() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut rng = 201u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(2.5, 300.0, 10.5));
        let mut bullet = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        bullet.position = Vector3::new(2.5, 300.6, 10.5);
        assert!(!bullet.take_shulker_destroyed());
        clear_projectiles();
        spawn_projectile(bullet);
        // Rayon dans le vide : rien touché.
        assert!(!attack_shulker_bullets(
            Point3::new(-2.0, 300.6, 10.5),
            Vector3::new(1.0, 0.0, 0.0),
            3.0
        ));
        // Rayon vers le projectile : détruit, son et particules en attente.
        assert!(attack_shulker_bullets(
            Point3::new(2.5, 300.6, 10.5),
            Vector3::new(0.0, 0.0, -1.0),
            3.0
        ));
        with_projectiles(|list| {
            assert_eq!(list.len(), 1);
            assert!(list[0].is_removed());
            assert!(list[0].take_shulker_destroyed());
            assert!(!list[0].take_shulker_destroyed(), "signal unique");
            assert_eq!(list[0].take_pending_sound(), Some("entity.shulker_bullet.hurt"));
            let particles = list[0].take_particles();
            assert_eq!(particles.len(), 15);
            assert!(particles
                .iter()
                .all(|p| p.kind == ProjectileParticleKind::Crit));
        });
        clear_projectiles();

        // Impact bloc : `onHit` → `destroy()` signale aussi ENTITY_DAMAGE.
        world.set_block_world(4, 300, 8, BLOCK_STONE);
        let mut rng = 203u32;
        let mut hit = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        hit.position = Vector3::new(3.2, 300.9, 8.5);
        hit.velocity = Vector3::new(2.0, 0.0, 0.0);
        hit.shulker_move_direction = None;
        hit.flight_steps = 1000;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        hit.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert!(hit.is_removed());
        assert!(hit.take_shulker_destroyed(), "impact bloc → destroy → ENTITY_DAMAGE");
    }

    // ── Boule de neige du golem de neige (`SnowGolem.performRangedAttack`) ──

    /// `SnowGolem.performRangedAttack` (l. 115-125) : position
    /// `(x, eyeY − 0.1, z)` (yeux du golem à 1.7), direction
    /// `(dx, target.getEyeY() − 1.1 − y + horiz×0.2, dz)`, vitesse 1.6,
    /// inaccuracy 12, `Pickup::Disallowed`.
    #[test]
    fn boule_de_neige_du_golem_formule_vitesse_et_inaccuracy() {
        let mut rng = 3u32;
        let shooter = Mob::new(MobKind::SnowGolem, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut sum = Vector3::new(0.0f32, 0.0, 0.0);
        let mut samples = 0u32;
        let mut max_dev = 0.0f32;
        for seed in 1..=800u32 {
            let mut r = seed.wrapping_mul(0x9E37_79B9) | 1;
            let p = Projectile::snowball_from_mob(&shooter, &player, &mut r);
            assert_eq!(p.kind, ProjectileKind::Snowball);
            assert_eq!(p.owner, ProjectileOwner::Mob);
            assert_eq!(p.pickup, Pickup::Disallowed);
            assert!((p.position.x - 4.5).abs() < 1e-5);
            assert!(
                (p.position.y - (300.0 + 1.7 - 0.1)).abs() < 1e-4,
                "eyeY 1.7 − 0.1 : {}",
                p.position.y
            );
            assert!((p.position.z - 8.5).abs() < 1e-5);
            sum += p.velocity;
            samples += 1;
            max_dev = max_dev.max((p.velocity.x - 1.6 * 8.0 / (64.0f32 + 0.52 * 0.52).sqrt()).abs());
        }
        let avg = sum / samples as f32;
        // Cible : eyeY 1.62 → d0 = 300 + 1.62 − 1.1 = 300.52 ;
        // d2 = 300.52 − 301.6 = −1.08 ; d4 = 8 × 0.2 = 1.6 → dy = 0.52.
        let expected = Vector3::new(8.0, 0.52, 0.0).normalize() * 1.6;
        assert!((avg.x - expected.x).abs() < 0.03, "dx moyen : {avg:?}");
        assert!((avg.y - expected.y).abs() < 0.03, "dy moyen : {avg:?}");
        assert!(avg.z.abs() < 0.03, "dz moyen : {avg:?}");
        assert!(
            (avg.magnitude() - 1.6).abs() < 0.03,
            "vitesse 1.6 : {avg:?}"
        );
        // Inaccuracy 12 → triangle(0, 0.0172275×12) : dispersion réelle.
        let dev = SHOOT_SPREAD * 12.0;
        assert!(
            max_dev > dev * 0.5 * 1.6,
            "dispersion inaccuracy 12 attendue : {max_dev}"
        );
        assert!(
            max_dev <= dev * 1.6 + 0.02,
            "dispersion bornée par triangle : {max_dev}"
        );
    }

    /// Boule de neige : gravité 0.03, traînée 0.99 (eau 0.8) ; impact joueur
    /// = 0 dégât + recul 0.4 ; impact blaze = 3,0 dégâts ; impact zombie =
    /// 0 dégât + recul ; retrait au premier impact (`Snowball.onHit`).
    #[test]
    fn boule_de_neige_physique_impact_joueur_blaze_et_zombie() {
        let world = flat_world();
        let mut rng = 13u32;
        let shooter = Mob::new(MobKind::SnowGolem, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));

        // Physique en vol : p += v, puis v = v×0.99 − (0, 0.03, 0).
        let mut p = Projectile::snowball_from_mob(&shooter, &player, &mut rng);
        p.position = Vector3::new(4.5, 301.6, 8.5);
        p.velocity = Vector3::new(1.5, 0.2, 0.0);
        let before = p.position;
        let v = p.velocity;
        let out = tick(&mut p, &world);
        assert_eq!(out, TickOutcome::None);
        assert!((p.position.x - (before.x + v.x)).abs() < 1e-5);
        assert!((p.position.y - (before.y + v.y)).abs() < 1e-5);
        assert!((p.velocity.x - v.x * 0.99).abs() < 1e-5);
        assert!((p.velocity.y - (v.y * 0.99 - 0.03)).abs() < 1e-5);
        assert!(
            (ProjectileKind::Snowball.gravity() - 0.03).abs() < 1e-6,
            "gravité 0.03"
        );
        assert!(
            (ProjectileKind::Snowball.water_inertia() - 0.8).abs() < 1e-6,
            "eau 0.8"
        );

        // Impact joueur : 0 dégât, recul de 0.4 (callback app) et retrait.
        let mut p = Projectile::snowball_from_mob(&shooter, &player, &mut rng);
        p.position = Vector3::new(10.5, 300.9, 8.5);
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        let mut player_hits: Vec<(f32, Vector3<f32>, bool)> = Vec::new();
        let mut outcome = TickOutcome::None;
        for _ in 0..20 {
            outcome = p.tick(&world, Some(&player), &mut [], &mut |dmg, kb, fire| {
                player_hits.push((dmg, kb, fire));
                true
            });
            if p.is_removed() {
                break;
            }
        }
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(p.is_removed(), "retirée au premier impact");
        assert_eq!(player_hits.len(), 1);
        assert_eq!(player_hits[0].0, 0.0, "0 dégât sur le joueur");
        assert!(!player_hits[0].2);
        assert!(player_hits[0].1.x < 0.0, "direction vers le tireur");
        let kb = knockback_velocity(
            Vector3::new(0.0, 0.0, 0.0),
            true,
            0.4,
            player_hits[0].1.x,
            player_hits[0].1.z,
        );
        assert!((kb.x - 0.4).abs() < 1e-4, "recul 0.4 : {kb:?}");

        // Impact blaze : 3,0 dégâts (boule de golem, `owner_index` renseigné).
        let mut blaze = Mob::new(MobKind::Blaze, Vector3::new(14.5, 300.0, 8.5), &mut rng);
        let hp = blaze.health;
        let mut mobs = vec![blaze];
        let mut p = Projectile::snowball_from_mob(&shooter, &player, &mut rng);
        p.position = Vector3::new(10.5, 300.9, 8.5);
        p.velocity = Vector3::new(1.5, 0.0, 0.0); // owner_index None : repli par owner_pos
        let mut outcome = TickOutcome::None;
        for _ in 0..20 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            outcome = p.tick(&world, None, &mut mobs, &mut no_hit);
            if p.is_removed() {
                break;
            }
        }
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(p.is_removed());
        assert_eq!(mobs[0].health, hp - 3.0, "3,0 dégâts sur un blaze");
        assert!(mobs[0].velocity.x > 0.3, "recul loin du tireur : {:?}", mobs[0].velocity);

        // Impact zombie : 0 dégât, recul 0.4, retirée.
        let mut zombie = Mob::new(MobKind::Zombie, Vector3::new(14.5, 300.0, 8.5), &mut rng);
        zombie.health = 20.0;
        let mut mobs = vec![zombie];
        let mut p = Projectile::snowball_from_mob(&shooter, &player, &mut rng);
        p.position = Vector3::new(10.5, 300.9, 8.5);
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        for _ in 0..20 {
            p.tick(&world, None, &mut mobs, &mut no_hit);
            if p.is_removed() {
                break;
            }
        }
        assert!(p.is_removed());
        assert_eq!(mobs[0].health, 20.0, "0 dégât sur un zombie");
        assert!(mobs[0].velocity.x > 0.3, "recul 0.4 sur le zombie");

        // L'index du tireur est exclu de la collision (`canHitEntity`).
        let mut mobs = vec![Mob::new(
            MobKind::Blaze,
            Vector3::new(14.5, 300.0, 8.5),
            &mut rng,
        )];
        let hp = mobs[0].health;
        let mut p = Projectile::snowball_from_mob(&shooter, &player, &mut rng);
        p.position = Vector3::new(10.5, 300.9, 8.5);
        p.velocity = Vector3::new(1.5, 0.0, 0.0);
        p.owner_index = Some(0);
        for _ in 0..10 {
            p.tick(&world, None, &mut mobs, &mut no_hit);
        }
        assert_eq!(mobs[0].health, hp, "le mob tireur (index 0) n'est pas touché");
    }

    // ── Trident du noyé (`Drowned.performRangedAttack`) ────────────────────

    /// `Drowned.performRangedAttack` (l. 239-248) : `shoot(dx, target.getY(1/3)
    /// − y + horiz×0.2, dz, 1.6, 14 − 4 × difficulté)`, sans enchantement,
    /// `Pickup::Disallowed`.
    #[test]
    fn trident_du_noye_formule_vitesse_et_inaccuracy() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut rng = 31u32;
        let shooter = Mob::new(MobKind::Drowned, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        assert_eq!(mob_ranged_inaccuracy(0), 14.0);
        assert_eq!(mob_ranged_inaccuracy(1), 10.0, "easy");
        assert_eq!(mob_ranged_inaccuracy(2), 6.0, "normal");
        assert_eq!(mob_ranged_inaccuracy(3), 2.0, "hard");
        let expected_y = 300.0 + 1.95 * 0.85 - 0.1;
        let mut sum = Vector3::new(0.0f32, 0.0, 0.0);
        let mut n = 0u32;
        for seed in 1..=600u32 {
            let mut r = seed.wrapping_mul(0x9E37_79B9) | 1;
            let p = Projectile::trident_from_mob(&shooter, &player, 2, &mut r);
            assert_eq!(p.kind, ProjectileKind::Trident);
            assert_eq!(p.owner, ProjectileOwner::Mob);
            assert_eq!(p.pickup, Pickup::Disallowed);
            assert_eq!(p.loyalty, 0);
            assert_eq!(p.impaling, 0);
            assert!(!p.channeling);
            assert_eq!(p.base_damage, TRIDENT_BASE_DAMAGE);
            assert_eq!(
                p.trident_item_id,
                crate::minecraft_data::item_id_u16("trident").unwrap()
            );
            assert!((p.position.y - expected_y).abs() < 1e-3, "eyeY − 0.1");
            sum += p.velocity;
            n += 1;
        }
        let avg = sum / n as f32;
        // target.getY(1/3) = 300 + 1.8/3 = 300.6 ; dy = 300.6 − 301.5575 +
        // 8 × 0.2 = 0.6425.
        let expected = Vector3::new(8.0, 0.6425, 0.0).normalize() * 1.6;
        assert!((avg.x - expected.x).abs() < 0.03, "dx moyen : {avg:?}");
        assert!((avg.y - expected.y).abs() < 0.03, "dy moyen : {avg:?}");
        assert!(avg.z.abs() < 0.03, "dz moyen : {avg:?}");
        assert!((avg.magnitude() - 1.6).abs() < 0.03, "vitesse 1.6 : {avg:?}");

        // Dispersion : hard (inaccuracy 2) ≪ easy (inaccuracy 10), rapport
        // quadratique théorique 25 (variance du triangle ∝ deviation²).
        let unit = Vector3::new(8.0, 0.6425, 0.0).normalize();
        let variance = |difficulty: i32| -> f32 {
            let mut acc = 0.0f32;
            let n = 1500u32;
            for seed in 1..=n {
                let mut r = seed.wrapping_mul(0x85EB_CA6B) | 1;
                let p = Projectile::trident_from_mob(&shooter, &player, difficulty, &mut r);
                let noise = p.velocity / 1.6 - unit;
                acc += noise.magnitude2();
            }
            acc / n as f32
        };
        let easy = variance(1);
        let hard = variance(3);
        assert!(
            easy > hard * 8.0,
            "inaccuracy 10 vs 2 : variance easy {easy} vs hard {hard}"
        );
        assert!(hard > 0.0, "dispersion hard non nulle");
    }

    /// `ThrownTrident.onHitEntity` sur le joueur : dégâts fixes 8,0 (pas
    /// `ceil(vitesse × baseDamage)`), `dealtDamage = true`, vitesse
    /// ×(−0.01, −0.1, −0.01) même si le coup échoue, jamais retiré à
    /// l'impact ; pickup refusé.
    #[test]
    fn trident_du_noye_touche_le_joueur_degats_fixes_et_dealt_damage() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 33u32;
        let shooter = Mob::new(MobKind::Drowned, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut p = Projectile::trident_from_mob(&shooter, &player, 2, &mut rng);
        p.position = Vector3::new(11.0, 300.9, 8.5);
        p.velocity = Vector3::new(1.6, 0.5, 0.0);
        let v0 = p.velocity;
        let mut hits: Vec<f32> = Vec::new();
        let out = p.tick(&world, Some(&player), &mut [], &mut |dmg, _kb, _fire| {
            hits.push(dmg);
            true
        });
        assert_eq!(out, TickOutcome::Hit);
        assert_eq!(hits, vec![8.0], "dégâts fixes 8,0 malgré la vitesse");
        assert!(p.dealt_damage, "dealtDamage posé");
        assert!(!p.is_removed(), "pas de retrait (ThrownTrident)");
        // `onHitEntity` multiplie la vitesse par (−0.01, −0.1, −0.01), puis
        // le tick se termine par le déplacement/traînée 0.99 et gravité 0.05.
        let expected = Vector3::new(
            v0.x * -0.01 * 0.99,
            v0.y * -0.1 * 0.99 - 0.05,
            v0.z * -0.01 * 0.99,
        );
        assert!(
            (p.velocity - expected).magnitude() < 1e-4,
            "vitesse post-impact ×(−0.01, −0.1, −0.01) puis traînée/gravité : {:?} vs {:?}",
            p.velocity,
            expected
        );
        assert!(!p.is_pickup_allowed(true), "pickup refusé même en créatif");
        assert!(!p.is_pickup_allowed(false));
        // `dealtDamage` : `findHitEntity` renvoie null, plus aucun impact.
        for _ in 0..10 {
            p.tick(&world, Some(&player), &mut [], &mut |dmg, _kb, _fire| {
                hits.push(dmg);
                true
            });
        }
        assert_eq!(hits.len(), 1, "un seul impact malgré dealtDamage");

        // Même si `hurt` échoue (invulnérable/bouclier) : dealtDamage et
        // vitesse multipliée, pas de rebond `×−0.1`.
        let mut p = Projectile::trident_from_mob(&shooter, &player, 2, &mut rng);
        p.position = Vector3::new(11.0, 300.9, 8.5);
        p.velocity = Vector3::new(1.6, 0.5, 0.0);
        let v0 = p.velocity;
        let mut refused = 0;
        p.tick(&world, Some(&player), &mut [], &mut |_d, _k, _f| {
            refused += 1;
            false
        });
        assert_eq!(refused, 1);
        assert!(p.dealt_damage);
        assert!(
            (p.velocity.x - v0.x * -0.01 * 0.99).abs() < 1e-4,
            "pas de rebond : {:?}",
            p.velocity
        );
    }

    /// Trident du noyé planté sans Loyalty : reste planté (pickup refusé,
    /// aucun retour), `dealtDamage` après 5 ticks dans le sol, puis despawn
    /// après 1200 ticks (`AbstractArrow.tickDespawn`).
    #[test]
    fn trident_du_noye_plante_despawn_1200_ticks() {
        assert!(crate::minecraft_data::init(), "données requises");
        let _ = take_trident_returns();
        let world = flat_world();
        let mut rng = 37u32;
        let shooter = Mob::new(MobKind::Drowned, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut p = Projectile::trident_from_mob(&shooter, &player, 2, &mut rng);
        p.position = Vector3::new(5.5, 300.6, 8.5);
        p.velocity = Vector3::new(0.0, -0.5, 0.0);
        for _ in 0..20 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, Some(&player), &mut [], &mut no_hit);
            if p.in_ground {
                break;
            }
        }
        assert!(p.in_ground, "trident planté au sol");
        for _ in 0..8 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, Some(&player), &mut [], &mut no_hit);
        }
        assert!(
            p.dealt_damage,
            "inGroundTime > 4 → dealtDamage vrai (ThrownTrident.tick)"
        );
        assert!(!p.is_removed(), "toujours planté avant 1200 ticks");
        assert!(
            take_trident_returns().is_empty(),
            "pickup Disallowed : jamais rendu au joueur"
        );
        let start_life = p.life;
        assert!(start_life > 0, "life court une fois planté");
        let mut n = 0;
        while !p.is_removed() && n < 1300 {
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            p.tick(&world, Some(&player), &mut [], &mut no_hit);
            n += 1;
        }
        assert!(p.is_removed(), "despawn après 1200 ticks planté");
        assert!(
            n >= ARROW_LIFE_TICKS - start_life - 1 && n <= ARROW_LIFE_TICKS - start_life + 1,
            "durée de vie restante ≈ 1200 − {start_life} : {n}"
        );
    }

    // ── Crachat de lama (`LlamaSpit`, `Llama.spit`) ─────────────────────────

    /// `LlamaSpit.tick` : gravité 0.06 (et non 0.03), traînée 0.99, dimensions
    /// 0.25 (`EntityType.LLAMA_SPIT`) ; constructeur `Llama.spit` : décalage
    /// de spawn selon `yBodyRot`, `eyeY − 0.1`, `shoot(..., 1.5, 10.0)`.
    #[test]
    fn llama_spit_gravite_dimensions_et_offset_de_spawn() {
        assert!(crate::minecraft_data::init(), "données requises");
        assert_eq!(ProjectileKind::LlamaSpit.gravity(), 0.06);
        assert_eq!(ProjectileKind::LlamaSpit.drag(), 0.99);
        assert_eq!(ProjectileKind::LlamaSpit.width(), 0.25);
        assert_eq!(ProjectileKind::LlamaSpit.height(), 0.25);
        assert_ne!(
            ProjectileKind::LlamaSpit.gravity(),
            ProjectileKind::Snowball.gravity(),
            "0.06 et non 0.03 des lancés"
        );

        let world = flat_world();
        let mut rng = 51u32;
        let mut llama = Mob::new(MobKind::Llama, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        // `Mob::yaw` moteur 0 = +X, 90 = +Z ; yaw 90 → yBodyRot 0 (Vanilla).
        llama.yaw = 90.0;
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let half = (llama.width() + 1.0) * 0.5;
        let eye_y = llama.eye_position().y;
        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        assert_eq!(p.kind, ProjectileKind::LlamaSpit);
        assert_eq!(p.owner, ProjectileOwner::Mob);
        assert_eq!(p.pickup, Pickup::Disallowed);
        assert!((p.position.x - 4.5).abs() < 1e-5, "yBodyRot 0 : x inchangé");
        assert!(
            (p.position.z - (8.5 + half)).abs() < 1e-5,
            "décalage +Z : {} vs {}",
            p.position.z,
            8.5 + half
        );
        assert!((p.position.y - (eye_y - 0.1)).abs() < 1e-5, "eyeY − 0.1");
        // La dispersion `triangle(0, 0.0172275 × 10)` s'ajoute au vecteur
        // normalisé avant `× 1.5` : le module varie autour de 1.5.
        assert!(
            (1.0..=2.0).contains(&p.velocity.magnitude()),
            "vitesse proche de 1.5 : {:?}",
            p.velocity
        );

        // yaw moteur 0 (+X) → yBodyRot −90° → sin = −1 : x + half, z inchangé.
        llama.yaw = 0.0;
        let p2 = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        assert!(
            (p2.position.x - (4.5 + half)).abs() < 1e-5,
            "décalage +X : {} vs {}",
            p2.position.x,
            4.5 + half
        );
        assert!((p2.position.z - 8.5).abs() < 1e-5);

        // Direction moyenne de `shoot(dx, getY(1/3) − y + horiz×0.2, dz, 1.5, 10)`.
        llama.yaw = 90.0;
        let target_y = 300.0f32 + crate::physics::PLAYER_HEIGHT / 3.0;
        let dx: f32 = 12.5 - 4.5;
        let dy: f32 = target_y - (eye_y - 0.1);
        let dz: f32 = 8.5 - 8.5;
        let horiz = (dx * dx + dz * dz).sqrt();
        let expected = Vector3::new(dx, dy + horiz * 0.2, dz).normalize() * 1.5;
        let mut sum = Vector3::new(0.0f32, 0.0, 0.0);
        for seed in 1..=400u32 {
            let mut r = seed.wrapping_mul(0x9E37_79B9) | 1;
            let q = Projectile::llama_spit_from_mob(&llama, &player, &mut r);
            sum += q.velocity;
        }
        let avg = sum / 400.0;
        assert!(
            (avg - expected).magnitude() < 0.05,
            "direction moyenne {:?} vs {expected:?}",
            avg
        );
        assert!(
            (avg.magnitude() - 1.5).abs() < 0.03,
            "module moyen 1.5 : {:?}",
            avg.magnitude()
        );

        // Physique en vol : `p += v`, `v = v×0.99 − (0, 0.06, 0)`.
        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        p.position = Vector3::new(2.5, 301.5, 8.5);
        p.velocity = Vector3::new(1.0, 0.2, 0.0);
        let v = p.velocity;
        let out = tick(&mut p, &world);
        assert_eq!(out, TickOutcome::None);
        assert!((p.position.x - 3.5).abs() < 1e-5, "p += v.x");
        assert!((p.position.y - 301.7).abs() < 1e-4, "p += v.y");
        assert!((p.velocity.x - v.x * 0.99).abs() < 1e-6);
        assert!(
            (p.velocity.y - (v.y * 0.99 - 0.06)).abs() < 1e-6,
            "gravité 0.06 : {:?}",
            p.velocity
        );
    }

    /// `LlamaSpit.tick` : discard si **tous** les blocs de l'AABB sont
    /// non-aériens ou dans l'eau ; un AABB à cheval sur un bloc plein et de
    /// l'air survit.
    #[test]
    fn llama_spit_discard_bloc_plein_eau_et_bord() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 53u32;
        let mut llama = Mob::new(MobKind::Llama, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        llama.yaw = 90.0;
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));

        // Eau : `isInWaterOrBubble` / AABB non aérienne → discard sans bouger.
        let mut world = world;
        world.set_block_world(2, 300, 8, BLOCK_WATER);
        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        p.position = Vector3::new(2.5, 300.5, 8.5);
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        let before = p.position;
        let outcome = tick(&mut p, &world);
        assert!(p.is_removed(), "discard dans l'eau");
        assert_eq!(outcome, TickOutcome::None);
        assert_eq!(p.position, before, "pas de déplacement après discard");
        assert_eq!(p.velocity, Vector3::new(1.0, 0.0, 0.0));
        world.set_block_world(2, 300, 8, BLOCK_AIR);

        // Bloc plein : AABB (0.25) entièrement dans le bloc de pierre.
        let mut world2 = flat_world();
        world2.set_block_world(2, 300, 8, BLOCK_STONE);
        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        p.position = Vector3::new(2.5, 300.5, 8.5);
        p.velocity = Vector3::new(0.0, 1.0, 0.0);
        // (le clip part du centre du bloc : un impact éventuel retire aussi)
        let _ = tick(&mut p, &world2);
        assert!(p.is_removed(), "discard dans un bloc plein");

        // AABB à cheval sur un bloc plein (x=1) et de l'air (x=2) : survit.
        let mut world3 = flat_world();
        world3.set_block_world(1, 300, 8, BLOCK_STONE);
        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        p.position = Vector3::new(2.0, 300.5, 8.5);
        p.velocity = Vector3::new(0.5, 0.0, 0.0);
        let outcome = tick(&mut p, &world3);
        assert_eq!(outcome, TickOutcome::None);
        assert!(
            !p.is_removed(),
            "un bloc d'air dans l'AABB empêche le discard"
        );
        assert!(p.position.x > 2.0, "déplacement effectué");
        assert!(world3.get_block_world(1, 300, 8) == BLOCK_STONE);
        let _ = world.get_block_world(0, 0, 0);
    }

    /// `LlamaSpit.onHitEntity` : 1.0 dégât + recul 0.4 (callback joueur),
    /// **sans** retrait du projectile ; `onHitBlock` : `discard`.
    #[test]
    fn llama_spit_impact_entite_1_degat_et_bloc_discard() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut rng = 55u32;
        let llama = Mob::new(MobKind::Llama, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(4.5, 300.0, 8.5));

        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        p.owner_pos = Vector3::new(2.0, 300.0, 8.5);
        p.position = Vector3::new(3.8, 300.8, 8.5);
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        let mut hits: Vec<(f32, Vector3<f32>, bool)> = Vec::new();
        let outcome = p.tick(&world, Some(&player), &mut [], &mut |dmg, kb, fire| {
            hits.push((dmg, kb, fire));
            true
        });
        assert_eq!(outcome, TickOutcome::Hit);
        assert_eq!(hits.len(), 1, "un seul impact ce tick");
        assert_eq!(hits[0].0, 1.0, "1.0 dégât mobProjectile");
        assert!(!hits[0].2, "pas de feu");
        assert!(
            hits[0].1.x < 0.0,
            "direction victime → tireur (tireur à l'ouest)"
        );
        assert!(
            !p.is_removed(),
            "LlamaSpit.onHitEntity ne retire pas le projectile"
        );
        assert!((p.velocity.x - 0.99).abs() < 1e-5);
        assert!((p.velocity.y + 0.06).abs() < 1e-5);

        // Impact bloc : `onHitBlock` → discard (serveur).
        world.set_block_world(4, 300, 8, BLOCK_STONE);
        let mut p = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        p.position = Vector3::new(3.2, 300.8, 8.5);
        p.velocity = Vector3::new(2.0, 0.0, 0.0);
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let outcome = p.tick(&world, None, &mut [], &mut no_hit);
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(p.is_removed(), "discard au contact d'un bloc");
        assert!(p.take_pending_sound().is_none(), "aucun son propre");
    }

    /// `LlamaSpit` d'un lama (`ProjectileOwner::Mob`, `owner_index`) sur un
    /// **loup** (`LlamaAttackWolfGoal`) : 1,0 dégât + recul 0.4, le projectile
    /// n'est pas retiré ; le tireur (`owner_index`) est ignoré.
    #[test]
    fn llama_spit_touche_un_loup_et_ignore_le_tireur() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 57u32;
        let llama = Mob::new(MobKind::Llama, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let mut wolf = Mob::new(MobKind::Wolf, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        wolf.health = 8.0;
        // Tireur en index 0 (exclu) : un projectile qui le traverse ne le
        // touche pas ; le loup en index 1 est touché.
        let mut p = Projectile::llama_spit_from_mob_at(
            &llama,
            Vector3::new(4.5, 300.0, 8.5),
            0.85,
            &mut rng,
        );
        p.owner_index = Some(0);
        p.position = Vector3::new(4.0, 300.8, 8.5);
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        let mut mobs = vec![llama, wolf];
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let outcome = p.tick(&world, None, &mut mobs, &mut no_hit);
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(!p.is_removed(), "LlamaSpit.onHitEntity ne retire pas");
        assert_eq!(mobs[1].health, 7.0, "1,0 dégât mobProjectile sur le loup");
        assert!(mobs[1].velocity.x > 0.0, "recul 0.4 loin du lama");
        // Le loup mort n'est plus touché ; le projectile touche encore.
        mobs[1].health = 0.0;
        p.position = Vector3::new(3.0, 300.8, 8.5);
        let _ = p.tick(&world, None, &mut mobs, &mut no_hit);
        assert!(!p.is_removed());
    }

    // ── Projectile de shulker (`ShulkerBullet`) ─────────────────────────────

    /// Dimensions 0.3125 (`EntityType.SHULKER_BULLET`), constructeur : centre
    /// du bloc du tireur, `noPhysics`, `selectNextMoveDirection(axis)` —
    /// direction libre vers la cible, `target_delta` 0.15, `flightSteps`
    /// `10 + rand(5)×10` ∈ {10,20,30,40,50} ; cible proche (< 2 blocs) →
    /// direction `None` et `target_delta` vers le centre du corps.
    #[test]
    fn shulker_bullet_construction_direction_et_flight_steps() {
        assert!(crate::minecraft_data::init(), "données requises");
        assert_eq!(ProjectileKind::ShulkerBullet.width(), 0.3125);
        assert_eq!(ProjectileKind::ShulkerBullet.height(), 0.3125);
        let world = flat_world();
        let mut rng = 61u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(4.2, 300.2, 8.7), &mut rng);
        let player = PlayerPhysics::new(Point3::new(4.5, 300.0, 13.5));
        let mut seen = std::collections::BTreeSet::new();
        for seed in 1..=200u32 {
            let mut r = seed.wrapping_mul(0x9E37_79B9) | 1;
            let p = Projectile::shulker_bullet_from_mob(
                &world,
                &shooter,
                &player,
                DirectionAxis::X,
                &mut r,
            );
            assert_eq!(p.kind, ProjectileKind::ShulkerBullet);
            assert_eq!(p.owner, ProjectileOwner::Mob);
            assert_eq!(p.pickup, Pickup::Disallowed);
            assert!(p.no_physics, "ShulkerBullet.noPhysics = true");
            assert_eq!(p.position, Vector3::new(4.5, 300.5, 8.5));
            assert_eq!(
                p.shulker_move_direction,
                Some(Face::South),
                "axe X exclu, cible plus au sud → direction libre Sud"
            );
            assert!(
                (p.target_delta - Vector3::new(0.0, 0.0, 0.15)).magnitude() < 1e-5,
                "targetDelta = normalisé × 0.15 : {:?}",
                p.target_delta
            );
            assert!(
                (10..=50).contains(&p.flight_steps) && p.flight_steps % 10 == 0,
                "flightSteps 10..50 par pas de 10 : {}",
                p.flight_steps
            );
            seen.insert(p.flight_steps);
        }
        assert!(seen.len() >= 2, "flightSteps variés sur 200 graines : {seen:?}");

        // Cible à moins de 2 blocs du centre de son bloc : pas de direction,
        // `target_delta` pointe vers `blockpos.y + bbHeight×0.5`.
        let close = PlayerPhysics::new(Point3::new(4.5, 300.0, 8.5));
        let mut r = 63u32;
        let p = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &close,
            DirectionAxis::Y,
            &mut r,
        );
        assert_eq!(p.shulker_move_direction, None);
        assert!(
            (p.target_delta - Vector3::new(0.0, 0.15, 0.0)).magnitude() < 1e-5,
            "vers y + 0.9 (1.8 × 0.5) : {:?}",
            p.target_delta
        );
    }

    /// Guidage par segments : `target_delta × 1.025` borné ±1, vitesse
    /// `v += (delta − v) × 0.2` (asymptote 1.0), et gravité de repli
    /// `y −= 0.04` sans cible.
    #[test]
    fn shulker_bullet_guidage_asymptotique_et_gravite_sans_cible() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 71u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(4.5, 310.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(20.5, 300.0, 20.5));
        let mut p = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        p.position = Vector3::new(2.5, 320.5, 2.5);
        p.velocity = Vector3::new(0.0, 0.0, 0.0);
        p.target_delta = Vector3::new(0.1, 0.0, 0.0);
        p.shulker_move_direction = None;
        p.flight_steps = 100_000;
        let mut exp_delta = Vector3::new(0.1f32, 0.0, 0.0);
        let mut exp_v = Vector3::new(0.0f32, 0.0, 0.0);
        for tick_i in 0..300 {
            exp_delta = Vector3::new(
                (exp_delta.x * SHULKER_BULLET_DELTA_GROWTH).clamp(-1.0, 1.0),
                (exp_delta.y * SHULKER_BULLET_DELTA_GROWTH).clamp(-1.0, 1.0),
                (exp_delta.z * SHULKER_BULLET_DELTA_GROWTH).clamp(-1.0, 1.0),
            );
            exp_v += (exp_delta - exp_v) * SHULKER_BULLET_VELOCITY_RESPONSE;
            let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
            let out = p.tick(&world, Some(&player), &mut [], &mut no_hit);
            assert_eq!(out, TickOutcome::None);
            assert!(
                (p.target_delta - exp_delta).magnitude() < 1e-4,
                "tick {tick_i} : targetDelta {:?} vs {exp_delta:?}",
                p.target_delta
            );
            assert!(
                (p.velocity - exp_v).magnitude() < 2e-3,
                "tick {tick_i} : vitesse {:?} vs {exp_v:?}",
                p.velocity
            );
            assert!(
                p.target_delta.x <= 1.0 && p.target_delta.x >= -1.0,
                "clamp ±1"
            );
        }
        assert!((p.target_delta.x - 1.0).abs() < 1e-4, "delta saturé à 1");
        assert!(
            (p.velocity.x - 1.0).abs() < 0.01,
            "vitesse asymptotique {:?}",
            p.velocity
        );

        // Sans cible : gravité de repli `y −= 0.04`.
        let mut rng = 73u32;
        let mut q = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        q.position = Vector3::new(2.5, 320.5, 2.5);
        q.velocity = Vector3::new(0.0, 0.0, 0.0);
        q.shulker_move_direction = None;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let out = q.tick(&world, None, &mut [], &mut no_hit);
        assert_eq!(out, TickOutcome::None);
        assert!((q.velocity.y + SHULKER_BULLET_FALL_GRAVITY).abs() < 1e-6);
        assert!(
            (q.position.y - (320.5 - SHULKER_BULLET_FALL_GRAVITY)).abs() < 1e-4,
            "déplacement avec la vitesse de chute"
        );
    }

    /// `flightSteps` décrémenté puis re-sélection à 0 ; re-sélection immédiate
    /// si le bloc adjacent dans la direction courante est plein.
    #[test]
    fn shulker_bullet_reselection_flight_steps_et_bloc_adjacent() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut rng = 75u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(20.5, 300.0, 20.5));
        let mut p = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        p.shulker_move_direction = None;
        p.flight_steps = 1;
        p.position = Vector3::new(2.5, 320.5, 2.5);
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        p.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert!(
            (10..=50).contains(&p.flight_steps) && p.flight_steps % 10 == 0,
            "re-sélection à flightSteps == 0 : {}",
            p.flight_steps
        );
        // Décrément simple quand rien ne déclenche de re-sélection.
        let before = p.flight_steps;
        p.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert!(
            p.flight_steps == before - 1 || (10..=50).contains(&p.flight_steps),
            "décrément ou re-sélection"
        );

        // Bloc plein immédiatement à l'est : `loadedAndEntityCanStandOn` →
        // re-sélection même avec flightSteps élevé.
        let mut rng = 77u32;
        let mut q = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        q.position = Vector3::new(2.5, 300.5, 8.5);
        q.velocity = Vector3::new(0.0, 0.0, 0.0);
        q.shulker_move_direction = Some(Face::East);
        q.flight_steps = 100;
        world.set_block_world(3, 300, 8, BLOCK_STONE);
        q.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert!(
            (10..=50).contains(&q.flight_steps),
            "re-sélection sur bloc plein adjacent : {}",
            q.flight_steps
        );
        world.set_block_world(3, 300, 8, BLOCK_AIR);
    }

    /// `ShulkerBullet.onHitEntity` : 4.0 dégâts + Lévitation 200 ticks si
    /// `hurt` réussit ; `onHit` → `destroy()` (retrait) dans tous les cas ;
    /// impact refusé (bouclier/invulnérabilité) → aucune Lévitation.
    #[test]
    fn shulker_bullet_4_degats_levitation_et_destruction() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 81u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        let mut p = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        p.position = Vector3::new(7.0, 300.9, 8.5);
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        p.target_delta = Vector3::new(1.0, 0.0, 0.0);
        p.shulker_move_direction = None;
        p.flight_steps = 1000;
        let mut hits: Vec<(f32, Vector3<f32>, bool)> = Vec::new();
        let outcome = p.tick(&world, Some(&player), &mut [], &mut |dmg, kb, fire| {
            hits.push((dmg, kb, fire));
            true
        });
        assert_eq!(outcome, TickOutcome::Hit);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 4.0, "4.0 dégâts mobProjectile");
        assert!(!hits[0].2);
        assert!(hits[0].1.x < 0.0, "direction du recul depuis le tireur");
        assert!(p.is_removed(), "onHit → destroy() retire le projectile");
        let impact = p.take_player_arrow_effects().expect("Lévitation joueur");
        assert_eq!(impact.effects.len(), 1);
        let eff = &impact.effects[0];
        assert_eq!(eff.id, "minecraft:levitation");
        assert_eq!(eff.amplifier, 0);
        assert_eq!(eff.duration, 200);
        assert!(!eff.ambient);
        assert!(eff.show_particles);
        assert!(eff.show_icon);
        assert_eq!(impact.damage, 0.0);
        assert_eq!(impact.heal, 0.0);
        assert!(p.take_player_arrow_effects().is_none(), "consommé une fois");

        // Impact refusé : destroy() quand même, pas de Lévitation.
        let mut rng = 83u32;
        let mut q = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        q.position = Vector3::new(7.0, 300.9, 8.5);
        q.velocity = Vector3::new(1.0, 0.0, 0.0);
        q.target_delta = Vector3::new(1.0, 0.0, 0.0);
        q.shulker_move_direction = None;
        q.flight_steps = 1000;
        let mut refused = 0;
        let outcome = q.tick(&world, Some(&player), &mut [], &mut |_d, _k, _f| {
            refused += 1;
            false
        });
        assert_eq!(outcome, TickOutcome::Hit);
        assert_eq!(refused, 1);
        assert!(q.is_removed());
        assert!(
            q.take_player_arrow_effects().is_none(),
            "pas de Lévitation si hurt échoue"
        );
    }

    /// `ShulkerBullet.onHitEntity` sur un **mob** (propriétaire joueur forcé
    /// pour exercer la branche) : 4.0 dégâts, Lévitation 200 ticks ajoutée à
    /// `Mob.effects` et recul 0.4.
    #[test]
    fn shulker_bullet_touche_un_mob_4_degats_levitation_200() {
        assert!(crate::minecraft_data::init(), "données requises");
        let world = flat_world();
        let mut rng = 85u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        let mut p = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        p.owner = ProjectileOwner::Player;
        p.owner_pos = Vector3::new(2.5, 300.0, 8.5);
        p.position = Vector3::new(7.0, 300.9, 8.5);
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        p.target_delta = Vector3::new(1.0, 0.0, 0.0);
        p.shulker_move_direction = None;
        p.flight_steps = 1000;
        let mut mobs = vec![Mob::new(
            MobKind::Zombie,
            Vector3::new(8.5, 300.0, 8.5),
            &mut rng,
        )];
        let hp = mobs[0].health;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let outcome = p.tick(&world, None, &mut mobs, &mut no_hit);
        assert_eq!(outcome, TickOutcome::Hit);
        // 4,0 dégâts de base ; Zombie `ARMOR` 2 → 4 × (1 − 0,4/25) = 3,936.
        assert!((mobs[0].health - (hp - 3.936)).abs() < 1e-4, "3,936 nets : {}", mobs[0].health);
        let eff = mobs[0]
            .effects
            .get("minecraft:levitation")
            .expect("Lévitation sur le mob");
        assert_eq!(eff.duration, 200);
        assert_eq!(eff.amplifier, 0);
        assert!(!eff.ambient);
        assert!(eff.show_particles && eff.show_icon);
        assert!(mobs[0].velocity.x > 0.2, "recul loin du tireur");
        assert!(p.is_removed());
    }

    /// Impact bloc : son `entity.shulker_bullet.hit` + destroy ; destructible
    /// (`hurt` → son `entity.shulker_bullet.hurt`, retrait, retourne vrai) ;
    /// `checkDespawn` : discard en Peaceful.
    #[test]
    fn shulker_bullet_impact_bloc_destructible_et_peaceful() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut rng = 87u32;
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(2.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(20.5, 300.0, 20.5));
        world.set_block_world(4, 300, 8, BLOCK_STONE);
        let mut p = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        p.position = Vector3::new(3.2, 300.9, 8.5);
        p.velocity = Vector3::new(2.0, 0.0, 0.0);
        p.shulker_move_direction = None;
        p.flight_steps = 1000;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        let outcome = p.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert_eq!(outcome, TickOutcome::Hit);
        assert!(p.is_removed(), "impact bloc → destroy");
        assert_eq!(
            p.take_pending_sound(),
            Some("entity.shulker_bullet.hit"),
            "son d'impact bloc"
        );
        assert!(p.take_player_arrow_effects().is_none());
        world.set_block_world(4, 300, 8, BLOCK_AIR);

        // Destructible : `hurt` joue le son, retire, retourne vrai.
        let mut rng = 89u32;
        let mut q = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        assert!(q.hurt(), "ShulkerBullet.hurt retourne toujours vrai");
        assert!(q.is_removed());
        assert_eq!(
            q.take_pending_sound(),
            Some("entity.shulker_bullet.hurt"),
            "son de destruction"
        );

        // Peaceful : discard au tick (et via check_despawn).
        let mut rng = 91u32;
        let mut r = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        world.difficulty = 0;
        let outcome = r.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert!(r.is_removed(), "discard en Peaceful");
        assert_eq!(outcome, TickOutcome::None);
        world.difficulty = 2;

        let mut rng = 93u32;
        let mut s = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &player,
            DirectionAxis::X,
            &mut rng,
        );
        world.difficulty = 0;
        s.check_despawn(&world);
        assert!(s.is_removed());
        world.difficulty = 2;
    }

    /// Particules `SPIT` (7 au premier tick du crachat de lama),
    /// `END_ROD`/`EXPLOSION`/`CRIT` du projectile de shulker et
    /// `CRIT`/`BUBBLE` des flèches (vitesses effectives des constructeurs).
    #[test]
    fn particules_des_projectiles_spit_end_rod_explosion_crit_bubble() {
        assert!(crate::minecraft_data::init(), "données requises");
        let mut world = flat_world();
        let mut rng = 101u32;
        // ── LlamaSpit : 7 `SPIT` au tick 0 ─────────────────────────────────
        let llama = Mob::new(MobKind::Llama, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let player = PlayerPhysics::new(Point3::new(12.5, 300.0, 8.5));
        let mut spit = Projectile::llama_spit_from_mob(&llama, &player, &mut rng);
        let v = spit.velocity;
        let pos = spit.position;
        let mut no_hit = |_d: f32, _k: Vector3<f32>, _f: bool| true;
        spit.tick(&world, Some(&player), &mut [], &mut no_hit);
        let parts = spit.take_particles();
        assert_eq!(parts.len(), 7, "7 particules SPIT à l'apparition");
        for (i, p) in parts.iter().enumerate() {
            assert_eq!(p.kind, ProjectileParticleKind::Spit);
            assert_eq!(p.position, pos);
            let d3 = 0.4 + 0.1 * i as f32;
            assert!((p.velocity.x - v.x * d3).abs() < 1e-5);
            assert!((p.velocity.y - v.y).abs() < 1e-5);
            assert!((p.velocity.z - v.z * d3).abs() < 1e-5);
        }
        // Tick 1 : plus de burst.
        spit.tick(&world, Some(&player), &mut [], &mut no_hit);
        assert!(spit.take_particles().is_empty());

        // ── ShulkerBullet : END_ROD chaque tick, EXPLOSION au bloc, CRIT au hurt
        let shooter = Mob::new(MobKind::Shulker, Vector3::new(4.5, 300.0, 8.5), &mut rng);
        let far = PlayerPhysics::new(Point3::new(40.5, 300.0, 40.5));
        let mut bullet =
            Projectile::shulker_bullet_from_mob(&world, &shooter, &far, DirectionAxis::X, &mut rng);
        bullet.position = Vector3::new(12.5, 320.5, 12.5);
        bullet.velocity = Vector3::new(0.1, 0.0, 0.0);
        bullet.target_delta = Vector3::new(0.1, 0.0, 0.0);
        bullet.shulker_move_direction = None;
        bullet.flight_steps = 1000;
        bullet.tick(&world, Some(&far), &mut [], &mut no_hit);
        let parts = bullet.take_particles();
        let rod: Vec<_> = parts
            .iter()
            .filter(|p| p.kind == ProjectileParticleKind::EndRod)
            .collect();
        assert_eq!(rod.len(), 1);
        assert!((rod[0].position.x - 12.5).abs() < 1e-5, "ancienne position");
        assert!((rod[0].position.y - 320.65).abs() < 1e-5, "+0,15 en Y");
        assert_eq!(rod[0].velocity, Vector3::new(0.0, 0.0, 0.0));

        // Bloc adjacent à l'est → impact bloc : 2 EXPLOSION (+ END_ROD).
        world.set_block_world(13, 320, 12, BLOCK_STONE);
        let mut bullet2 = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &far,
            DirectionAxis::X,
            &mut rng,
        );
        bullet2.position = Vector3::new(12.5, 320.5, 12.5);
        bullet2.velocity = Vector3::new(0.5, 0.0, 0.0);
        bullet2.target_delta = Vector3::new(0.5, 0.0, 0.0);
        bullet2.shulker_move_direction = None;
        bullet2.flight_steps = 1000;
        bullet2.tick(&world, Some(&far), &mut [], &mut no_hit);
        let parts = bullet2.take_particles();
        assert_eq!(
            parts
                .iter()
                .filter(|p| p.kind == ProjectileParticleKind::Explosion)
                .count(),
            2,
            "2 EXPLOSION à l'impact bloc"
        );
        world.set_block_world(13, 320, 12, BLOCK_AIR);

        let mut bullet3 = Projectile::shulker_bullet_from_mob(
            &world,
            &shooter,
            &far,
            DirectionAxis::X,
            &mut rng,
        );
        bullet3.position = Vector3::new(30.5, 320.5, 12.5);
        assert!(bullet3.hurt());
        let crits: Vec<_> = bullet3
            .take_particles()
            .into_iter()
            .filter(|p| p.kind == ProjectileParticleKind::Crit)
            .collect();
        assert_eq!(crits.len(), 15, "15 CRIT à la destruction");

        // ── Flèche critique dans l'eau : 4 CRIT + 4 BUBBLE ─────────────────
        let mut arrow = Projectile::new(ProjectileKind::Arrow, ProjectileOwner::Player, &mut rng);
        arrow.position = Vector3::new(20.5, 320.5, 20.5);
        arrow.velocity = Vector3::new(0.8, 0.0, 0.0);
        arrow.crit = true;
        world.set_block_world(20, 320, 20, BLOCK_WATER);
        world.set_block_world(21, 320, 20, BLOCK_WATER);
        let v = arrow.velocity;
        let pos = arrow.position;
        arrow.tick(&world, Some(&player), &mut [], &mut no_hit);
        let parts = arrow.take_particles();
        let crits: Vec<_> = parts
            .iter()
            .filter(|p| p.kind == ProjectileParticleKind::Crit)
            .collect();
        assert_eq!(crits.len(), 4);
        for (i, p) in crits.iter().enumerate() {
            let t = i as f32 / 4.0;
            assert!((p.position.x - (pos.x + v.x * t)).abs() < 1e-5);
            assert!((p.velocity.x + v.x * 0.5).abs() < 1e-5, "vitesse CRIT ×0,5");
            assert!((p.velocity.y - (-v.y + 0.2) * 0.5).abs() < 1e-5);
        }
        let bubbles: Vec<_> = parts
            .iter()
            .filter(|p| p.kind == ProjectileParticleKind::Bubble)
            .collect();
        assert_eq!(bubbles.len(), 4, "4 BUBBLE dans l'eau");
        for b in bubbles {
            assert!((b.position.x - (pos.x + v.x * 0.75)).abs() < 1e-5);
            assert!((b.velocity.x - v.x * 0.2).abs() < 1e-5, "vitesse BUBBLE ×0,2");
        }
    }
}
