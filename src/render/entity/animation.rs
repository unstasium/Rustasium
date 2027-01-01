// render/entity/animation.rs - État d'animation au-delà de la marche.
//
// `AnimParams` ne porte que la marche et la tête. `EntityAnimationState`
// expose les autres états Vanilla (attaque, dégâts, mort, assis, endormi,
// mange, utilise un objet, nage, élytre, gonflement du creeper, ouverture du
// shulker, colère, âge, ticks d'animations keyframées, poses de bras…).
//
// Ces états ne sont **pas** appliqués par une couche générique : chaque
// famille les porte dans son propre module, avec ses formules et son ordre
// d'application (`// MCP: XxxModel.setupAnim`). `part_pose_ext` ne fait que
// dispatcher vers la famille, puis appliquer les proportions bébé. Les champs
// dont la donnée source dépend de la simulation (ticks, compteurs, cibles) sont
// fournis par l'appelant ; aucun état n'est inventé par le rendu.
//
// Alimentation : `Mob::render_visuals` / `render_visuals_at` remplissent les
// états disponibles depuis la simulation (équipement/armes, illagers/piglins,
// Enderman, gardien, ravager, golem de fer, hoglin/zoglin, warden, chameau,
// grenouille, sniffer, allay, abeille, chauve-souris, shulker, phantom, vex,
// axolotl, sorcière, chèvre, état d'eau/sol/monture/agressivité, renard,
// lapin, calmar, tortue, ours polaire, équidés/chameau…).
// Écarts restants documentés (aucune invention) :
//   - les coups des mobs alimentent `attack_ticks` via `Mob::melee_attack_damage`
//     (`swing()` + `update_swing_time`), mais les attaques scriptées qui ne
//     passent pas par ce point (tir, souffle, tongue de grenouille) ne
//     déclenchent pas de swing, comme Vanilla ;
//   - `fox_*` : compteurs/interpolation et buts portés (`FaceplantGoal`,
//     `StalkPreyGoal`, `FoxPounceGoal`, `SleepGoal`, `SeekShelterGoal`,
//     `FoxEatBerriesGoal`, `PerchAndSearchGoal`) ; `fox_leg_motion_pos`
//     avance par tick (0.67) au lieu de chaque frame cliente ; le saut
//     (`xRot` de `FoxPounceGoal.tick`) n'est pas interpolé séparément ;
//   - `turtle_laying_egg` est alimenté par `TurtleLayEggGoal` porté
//     (`TurtleState`, buts `TurtleLayEgg/GoToWater/GoHome/Travel`) ; les
//     particules `levelEvent(2001)` de `Turtle.aiStep` sont émises via
//     `MobParticleKind::BlockBreak` ;
//     `polar_bear_standing_scale` est alimenté mais la hitbox dynamique
//     `getDimensions` n'est pas mise à l'échelle ; les animations
//     d'`AbstractHorse` sont alimentées même en monte (le repas d'herbe est
//     coupé) ;
//   - `axolotl_rotation_values` (mémoire `LerpingModel` par entité) est
//     désormais conservée dans `Mob::axolotl_render_values` et mise à jour à
//     chaque frame rendue (`app/frame.rs` → `axolotl_save_rotation_values`) ;
//     `guardian_eye_*` suit la cible d'attaque si elle existe, sinon la
//     caméra joueur (`App` passe `player.eye_position()` à
//     `Mob::update_guardian_eye_for_camera`), avec le facteur `cos(xRot)` de
//     `calculateViewVector` ; `parrot_party` (jukebox proche) et
//     `parrot_on_shoulder` (couche joueur `ParrotOnShoulderLayer`) sont
//     alimentés par `Mob`/l'app ;
//   - `main_arm_right` est alimenté par `Mob::left_handed` (NBT
//     `LeftHanded` importé/exporté et tirage 5 % de `Mob.finalizeSpawn`).
use super::model::PartPose;
use super::models::{self, AnimParams};
use super::{animate, EntityRenderData, ModelKind};

/// État d'animation optionnel d'une entité (tous les champs ont un défaut).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityAnimationState {
    /// Fraction de tick courante (`partialTick`) : sert aux `prepareMobModel`
    /// qui soustraient/ajoutent `partialTick` (ravager, golem de fer…).
    pub partial_tick: f32,
    /// Progression du coup (`LivingEntity.attackAnim`, 0 = repos, 1 = fin).
    pub attack_ticks: f32,
    /// Flash/oscillation de dégâts (`hurtTime / 10`, 0 = pas de dégâts).
    pub hurt_time: f32,
    /// Progression de la mort (`deathTime / 20`, 0 = vivant).
    pub death_time: f32,
    /// `LivingEntityRenderer.getOverlayCoords` : `hurtTime > 0 || deathTime > 0`
    /// sur les **entiers** du tick, indépendamment du `partialTick` (la teinte
    /// rouge reste active pendant toute la dernière frame où `hurtTime` vaut
    /// encore 1, même si la fraction interpolée retombe à 0). Distinct de
    /// `hurt_time`/`death_time` qui servent aux animations.
    pub damage_overlay: bool,
    /// Assis (`isSitting` : loup, chat, perroquet, renard…).
    pub sitting: bool,
    /// Endormi (`isSleeping` : renard, chat).
    pub sleeping: bool,
    /// Mange (`isEating` : mouton, vache, villageois, panda…).
    pub eating: bool,
    /// Utilise l'objet en main (`isUsingItem` : arc, potion, bouclier).
    pub using_item: bool,
    /// Gonflement du creeper (`Creeper.getSwelling`, 0..1).
    pub creeper_swell: f32,
    /// Creeper chargé par la foudre (`Creeper.isPowered`) : couche
    /// `CreeperPowerLayer` (`creeper_armor.png`, EnergySwirl).
    pub creeper_powered: bool,
    /// `WitherBoss.isPowered()` (`health <= maxHealth / 2`) : couche
    /// `WitherArmorLayer` (`wither_armor.png`, EnergySwirl).
    pub wither_powered: bool,
    /// `WitherBoss.getInvulnerableTicks()` : clignotement
    /// `wither_invulnerable.png` et croissance à l'apparition.
    pub wither_invulnerable_ticks: i32,
    /// Ouverture du shulker (`getClientPeekAmount`, 0..1).
    pub shulker_peek: f32,
    /// Nage (`isVisuallySwimming`/`isInWater`).
    pub swimming: bool,
    /// Plane en élytre (`isFallFlying`).
    pub elytra_flying: bool,
    /// Colère persistante (`NeutralMob.isAngry`, `angerTime > 0`).
    pub angry: bool,
    /// Ticks restants de l'animation de repas (`Sheep.eatAnimationTick`,
    /// alimenté par `EatBlockGoal.eatAnimationTick`).
    pub eat_animation_ticks: f32,
    /// `LivingEntity.getDeltaMovement()` (blocs/tick) : orientation des ailes
    /// d'élytre (`ElytraModel.setupAnim` : `1 − (−ŷ)^1.5`), nage du dauphin,
    /// vol stationnaire de l'abeille.
    pub delta_movement: [f32; 3],
    /// `tickCount` (balancement d'ailes, clignements).
    pub age_in_ticks: f32,
    /// `WalkAnimationState.position(partialTick)` **non modulo** : position
    /// brute de marche Vanilla (radians/ticks cumulés, `Mob::limb_swing`
    /// interpolée). Contrairement à `AnimParams::limb_swing` (phase 0..1 =
    /// `position × 0.6662 / 2π mod 1`), ce champ conserve le nombre de cycles,
    /// nécessaire aux modèles qui utilisent `limbSwing` brut sans `×0.6662`
    /// (`animateWalk` keyframé de Camel/Sniffer/Frog, `triangleWave` de
    /// l'IronGolem, `cos(age·20° + limbSwing)` d'Allay, `cos(limbSwing×5)` de
    /// Turtle).
    pub limb_swing_raw: f32,
    /// `Entity.isPassenger()` (monture : bras/jambes repliés).
    pub riding: bool,
    /// `AgeableMob.isBaby()` / `Zombie.isBaby()`… ; dans
    /// `animation::part_pose_ext`, forcé à vrai si `EntityRenderData::scale`
    /// porte le facteur d'âge bébé 0.5 (source d'âge déjà portée par le rendu).
    pub is_baby: bool,
    /// `Entity.isCrouching()` (ocelot, renard, élytre).
    pub crouching: bool,
    /// `Entity.isSprinting()` (état 2 d'ocelot).
    pub sprinting: bool,
    /// `Entity.isInWater()` (poissons, têtard, tortue) ou
    /// `isInWaterOrBubble()` pour la grenouille.
    pub in_water: bool,
    /// `Entity.onGround()` (abeille posée, tortue terrestre).
    pub on_ground: bool,
    /// `LivingEntity.isAggressive()` (zombie, drowned, villageois zombie).
    pub aggressive: bool,
    /// `EndermanModel.carrying` (`EnderMan.isCarrying()`).
    pub carrying: bool,
    /// `EndermanModel.creepy` (`EnderMan.isCreepy()`).
    pub creepy: bool,
    /// `Mth.lerp(partialTick, oSquish, squish)` du slime/magma cube (0..1).
    pub squish: f32,
    /// `Goat.hasLeftHorn()` (vrai par défaut, cf. `Mob.readAdditionalSaveData`).
    pub has_left_horn: bool,
    /// `Goat.hasRightHorn()` (vrai par défaut).
    pub has_right_horn: bool,
    /// `Goat.lowerHeadTick` (ticks de charge restants) : `getRammingXHeadRot()`
    /// = `ticks / 20 × 30°`.
    pub goat_lower_head_ticks: f32,
    /// `Panda.getSitAmount(partialTick)` (0..1).
    pub panda_sit_amount: f32,
    /// `Panda.getLieOnBackAmount(partialTick)` (0..1).
    pub panda_lie_on_back_amount: f32,
    /// `Panda.getRollAmount(partialTick)` (0..1 ; 0 pour un bébé).
    pub panda_roll_amount: f32,
    /// `Panda.getUnhappyCounter()` (`> 0` = humeur maussade).
    pub panda_unhappy_counter: f32,
    /// `Panda.isSneezing()`.
    pub panda_sneezing: bool,
    /// `Panda.getSneezeCounter()`.
    pub panda_sneeze_counter: f32,
    /// `Panda.isScared()`.
    pub panda_scared: bool,
    /// `Panda.rollCounter` (entier, 0 hors roulade) pour
    /// `PandaRenderer.setupRotations`.
    pub panda_roll_counter: i32,
    /// `Cat.getLieDownAmount(partialTick)` (0..1).
    pub cat_lie_down_amount: f32,
    /// `Cat.getLieDownAmountTail(partialTick)` (0..1).
    pub cat_lie_down_amount_tail: f32,
    /// `Cat.getRelaxStateOneAmount(partialTick)` (0..1).
    pub cat_relax_state_one_amount: f32,
    /// `Guardian.getSpikesAnimation(partialTick)`.
    pub guardian_spikes_animation: f32,
    /// `Guardian.getTailAnimation(partialTick)`.
    pub guardian_tail_animation: f32,
    /// `GuardianModel.setupAnim` : `eye.x` (unités modèle, calculé en amont
    /// à partir de la cible/caméra : `sqrt(|dot|) × 2 × signe(dot)`).
    pub guardian_eye_x: f32,
    /// `GuardianModel.setupAnim` : `eye.y` (0 = cible au-dessus, 1 sinon).
    pub guardian_eye_y: f32,
    /// `Ravager.getAttackTick()` (ticks, `prepareMobModel` soustrait
    /// `partial_tick`).
    pub ravager_attack_tick: f32,
    /// `Ravager.getStunnedTick()`.
    pub ravager_stunned_tick: f32,
    /// `Ravager.getRoarTick()`.
    pub ravager_roar_tick: f32,
    /// Valeur persistante de `RavagerModel.neck.xRot` avant `prepareMobModel`
    /// (0 au repos ; `0.21991149` après un étourdissement). Java relit ce champ
    /// avant de le réécrire (`f3 = f2·sin(neck.xRot)` / `f6 = −sin(neck.xRot)`).
    pub ravager_neck_x_rot: f32,
    /// Valeur persistante de `RavagerModel.neck.x` (branche d'attaque : Java
    /// ne la réécrit pas ; elle vaut `sin(stunned/40·10)·3` après un stun).
    pub ravager_neck_x: f32,
    /// `AbstractIllager.getArmPose()`.
    pub illager_arm_pose: IllagerArmPose,
    /// `IllusionerRenderer` réaffiche le chapeau (`hat.visible = true`) ; le
    /// constructeur d'`IllagerModel` le masque par défaut.
    pub illager_hat_visible: bool,
    /// Main principale non vide (`!getMainHandItem().isEmpty()`) : branche
    /// `swingWeaponDown` vs `animateZombieArms` d'`IllagerModel`.
    pub has_main_hand_item: bool,
    /// `PiglinArmPose` (`Piglin.getArmPose()`).
    pub piglin_arm_pose: PiglinArmPose,
    /// `LivingEntity.getMainArm() == HumanoidArm.RIGHT`.
    pub main_arm_right: bool,
    /// `LivingEntity.getTicksUsingItem()`.
    pub use_item_ticks: f32,
    /// `CrossbowItem.getChargeDuration(getUseItem())` (ticks).
    pub use_item_duration: f32,
    /// `Allay.getHoldingItemAnimationProgress(partialTick)` (0..1).
    pub holding_item_animation: f32,
    /// `Allay.isDancing()`.
    pub allay_dancing: bool,
    /// `Allay.isSpinning()`.
    pub allay_spinning: bool,
    /// `Allay.getSpinningProgress(partialTick)` (0..1).
    pub allay_spinning_progress: f32,
    /// `Bee.hasStung()` (`stinger.visible = !hasStung()`).
    pub has_stung: bool,
    /// `Bee.getRollAmount(partialTick)` (0..1).
    pub roll_amount: f32,
    /// `Bat.isResting()` (pose suspendue tête en bas).
    pub bat_resting: bool,
    /// `Phantom.getUniqueFlapTickOffset()` (`random.nextInt(20)`).
    pub phantom_flap_tick_offset: f32,
    /// `Pufferfish.getPuffState()` (0 = petit, 1 = moyen, 2 = gonflé) :
    /// sélectionne `PufferfishSmallModel`/`PufferfishMidModel`/`PufferfishBigModel`
    /// (défaut 2 pour préserver le modèle historique big des appels sans état).
    pub puffer_puff_state: i32,
    /// `SquidRenderer.getBob(entity, partialTick)` :
    /// `Mth.lerp(partialTick, oldTentacleAngle, tentacleAngle)` (radians,
    /// 0..π/4) — passé à `SquidModel.setupAnim` comme `ageInTicks`.
    pub squid_tentacle_angle: f32,
    /// `ChickenRenderer.getBob(entity, partialTick)` :
    /// `(sin(lerp(oFlap, flap)) + 1) × lerp(oFlapSpeed, flapSpeed)` (radians,
    /// 0..2) — passé à `ChickenModel.setupAnim` comme `ageInTicks` (rotation
    /// des ailes, nulle au repos au sol).
    pub chicken_bob: f32,
    /// `Fox.getHeadRollAngle(partialTick)` (radians).
    pub fox_head_roll_angle: f32,
    /// `Fox.getCrouchAmount(partialTick)` (unités modèle).
    pub fox_crouch_amount: f32,
    /// `Fox.isFaceplanted()`.
    pub fox_faceplanted: bool,
    /// `FoxModel.legMotionPos` (accumulé `+= 0.67` par frame de faceplant).
    pub fox_leg_motion_pos: f32,
    /// `Rabbit.getJumpCompletion(partialTick)` (0..1).
    pub rabbit_jump_completion: f32,
    /// `AbstractHorse.getStandAnim(partialTick)` (0..1).
    pub horse_stand_animation: f32,
    /// `AbstractHorse.getEatAnim(partialTick)` (0..1).
    pub horse_eat_animation: f32,
    /// `AbstractHorse.getMouthAnim(partialTick)` (0..1).
    pub horse_mouth_animation: f32,
    /// `AbstractHorse.tailCounter != 0`.
    pub horse_tail_counter: bool,
    /// `AbstractHorse.isSaddled()` / `Pig.isSaddled()` / `Strider.isSaddled()`.
    pub saddled: bool,
    /// `Strider.isSuffocating()` : texture froide et `isShaking` du renderer.
    pub strider_suffocating: bool,
    /// `LivingEntityRenderer.isShaking` : `Entity.isFullyFrozen()`, plus
    /// `ZombieVillager.isConverting()` pour le zombie-villageois. Fait
    /// trembler le corps (`cos(tickCount × 3,25) × π × 0,4` degrés de lacet).
    pub shaking: bool,
    /// `Entity.isVehicle()` (porteur de passager).
    pub vehicle: bool,
    /// `AbstractChestedHorse.hasChest()` / `Llama.hasChest()`.
    pub has_chest: bool,
    /// `IronGolem.getAttackAnimationTick()`.
    pub iron_golem_attack_tick: f32,
    /// `IronGolem.getOfferFlowerTick()`.
    pub iron_golem_offer_flower_tick: f32,
    /// `IronGolem.getCrackiness().ordinal()` (même encodage que
    /// `entity::mob::iron_golem_crackiness` : 0 = HIGH, 1 = MEDIUM,
    /// 2 = LOW, 3 = NONE). Choisit la couche `IronGolemCrackinessLayer`.
    pub iron_golem_crackiness: u8,
    /// `HoglinBase.getAttackAnimationRemainingTicks()` (ticks).
    pub hoglin_attack_ticks: f32,
    /// `Villager` : compteur « malheureux » (`AbstractVillager.getUnhappyCounter`)
    /// > 0 → tête penchée (`zRot = 0.3·sin(0.45·age)`, `xRot = 0.4`).
    pub villager_unhappy_counter: f32,
    /// `PolarBear.getStandingAnimationScale(partialTick)` : `[0, 1]`.
    pub polar_bear_standing_scale: f32,
    /// `Turtle.isLayingEgg()`.
    pub turtle_laying_egg: bool,
    /// `Turtle.hasEgg()`.
    pub turtle_has_egg: bool,
    /// `0.01F * (Witch.getId() % 10)` : vitesse du tremblement du nez.
    pub witch_nose_tick_factor: f32,
    /// `WitherBoss.getHeadYRot(i) - yBodyRot` (degrés) pour [droite, gauche].
    pub wither_head_yaw: [f32; 2],
    /// `WitherBoss.getHeadXRot(i)` (degrés) pour [droite, gauche].
    pub wither_head_pitch: [f32; 2],
    /// `LivingEntity.getSwimAmount(partialTick)` (0..1).
    pub swim_amount: f32,
    /// `HumanoidModel.rightArmPose`.
    pub right_arm_pose: HumanoidArmPose,
    /// `HumanoidModel.leftArmPose`.
    pub left_arm_pose: HumanoidArmPose,
    /// `getUsedItemHand() == InteractionHand.MAIN_HAND` (si `using_item`).
    pub use_item_in_main_hand: bool,
    /// Visibilité tête/chapeau (`ZombieVillagerModel.hatVisible`) : vrai par
    /// défaut, mis à faux par `VillagerProfessionLayer` pour les métiers sans
    /// chapeau.
    pub hat_visible: bool,
    /// Arc en main principale (`SkeletonModel.prepareMobModel` :
    /// `ArmPose.BOW_AND_ARROW` si agressif).
    pub main_hand_bow: bool,
    /// Objet en main secondaire non vide (`!getOffhandItem().isEmpty()`,
    /// `VexModel.setArmsCharging`).
    pub has_offhand_item: bool,
    /// `Vex.isCharging()`.
    pub vex_charging: bool,
    /// `Parrot.isFlying()`.
    pub parrot_flying: bool,
    /// `Parrot.isPartyParrot()`.
    pub parrot_party: bool,
    /// Rendu sur l'épaule du joueur (`ParrotModel.State.ON_SHOULDER`).
    pub parrot_on_shoulder: bool,
    /// `Camel.getJumpCooldown()` (ticks).
    pub camel_jump_cooldown: f32,
    /// `Camel.sitAnimationState` : `Some(ticks)` si démarré.
    pub camel_sit_ticks: Option<f32>,
    /// `Camel.sitPoseAnimationState`.
    pub camel_sit_pose_ticks: Option<f32>,
    /// `Camel.sitUpAnimationState`.
    pub camel_standup_ticks: Option<f32>,
    /// `Camel.idleAnimationState`.
    pub camel_idle_ticks: Option<f32>,
    /// `Camel.dashAnimationState`.
    pub camel_dash_ticks: Option<f32>,
    /// `Frog.jumpAnimationState`.
    pub frog_jump_ticks: Option<f32>,
    /// `Frog.croakAnimationState`.
    pub frog_croak_ticks: Option<f32>,
    /// `Frog.tongueAnimationState`.
    pub frog_tongue_ticks: Option<f32>,
    /// `Frog.swimIdleAnimationState`.
    pub frog_idle_water_ticks: Option<f32>,
    /// `Sniffer.isSearching()` (choisit `SNIFFER_SNIFF_SEARCH`).
    pub sniffer_searching: bool,
    /// `Sniffer.diggingAnimationState` (`SNIFFER_DIG`).
    pub sniffer_digging_ticks: Option<f32>,
    /// `Sniffer.sniffingAnimationState` (`SNIFFER_LONGSNIFF`).
    pub sniffer_sniffing_ticks: Option<f32>,
    /// `Sniffer.risingAnimationState` (`SNIFFER_STAND_UP`).
    pub sniffer_rising_ticks: Option<f32>,
    /// `Sniffer.feelingHappyAnimationState` (`SNIFFER_HAPPY`).
    pub sniffer_happy_ticks: Option<f32>,
    /// `Sniffer.scentingAnimationState` (`SNIFFER_SNIFFSNIFF`).
    pub sniffer_scenting_ticks: Option<f32>,
    /// Pose d'état du Warden (`Pose.EMERGING/DIGGING/ROARING/SNIFFING`) ou
    /// état FIGHT (`SonicBoom`). `Standing` = aucune animation keyframée.
    pub warden_pose: WardenRenderPose,
    /// Ticks écoulés dans la pose courante : `AnimationState` est démarré au
    /// changement de pose et `accumulatedTime` (ms) vaut `ticks × 50`.
    pub warden_pose_ticks: f32,
    /// Ticks écoulés depuis l'événement d'attaque (`doHurtTarget` → event 4) :
    /// `WARDEN_ATTACK` dure 0.3333 s et reste ensuite sur sa dernière pose.
    pub warden_attack_ticks: f32,
    /// `Warden.getTendrilAnimation(partialTick)` normalisé 0..1
    /// (`tendrilAnimation / 10`).
    pub warden_tendril_animation: f32,
    /// `Warden.getHeartAnimation(partialTick)` normalisé 0..1
    /// (`heartAnimation / 10`, couche émissive du cœur).
    pub warden_heart_animation: f32,
    /// `Axolotl.isPlayingDead()`.
    pub axolotl_playing_dead: bool,
    /// `Axolotl.getXRot() != xRotO || getYRot() != yRotO` (rotation changée
    /// depuis le tick précédent) : complète `limb_swing_amount > 1e-5` pour
    /// le `flag` d'`AxolotlModel.setupAnim`.
    pub axolotl_turning: bool,
    /// `LerpingModel.getModelRotationValues()` au tick précédent (`None` =
    /// map vide, première frame). Miroir des rotations sauvegardées par
    /// `AxolotlModel.saveAnimationValues` (ordre des 10 parties).
    pub axolotl_rotation_values: Option<AxolotlRotationValues>,
}

/// Rotations persistantes des 10 parties d'`AxolotlModel` (mémorisées par
/// entité côté Java via `LerpingModel.getModelRotationValues`). Chaque entrée
/// est `[xRot, yRot, zRot]` en radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AxolotlRotationValues {
    pub body: [f32; 3],
    pub head: [f32; 3],
    pub right_hind_leg: [f32; 3],
    pub left_hind_leg: [f32; 3],
    pub right_front_leg: [f32; 3],
    pub left_front_leg: [f32; 3],
    pub tail: [f32; 3],
    pub top_gills: [f32; 3],
    pub left_gills: [f32; 3],
    pub right_gills: [f32; 3],
}

impl Default for EntityAnimationState {
    fn default() -> Self {
        Self {
            partial_tick: 0.0,
            attack_ticks: 0.0,
            hurt_time: 0.0,
            death_time: 0.0,
            damage_overlay: false,
            sitting: false,
            sleeping: false,
            eating: false,
            using_item: false,
            creeper_swell: 0.0,
            creeper_powered: false,
            wither_powered: false,
            wither_invulnerable_ticks: 0,
            shulker_peek: 0.0,
            swimming: false,
            elytra_flying: false,
            angry: false,
            eat_animation_ticks: 0.0,
            delta_movement: [0.0; 3],
            age_in_ticks: 0.0,
            limb_swing_raw: 0.0,
            riding: false,
            is_baby: false,
            crouching: false,
            sprinting: false,
            in_water: false,
            on_ground: false,
            aggressive: false,
            carrying: false,
            creepy: false,
            squish: 0.0,
            // `Goat` est cornu par défaut (`DATA_HAS_LEFT/RIGHT_HORN = true`).
            has_left_horn: true,
            has_right_horn: true,
            goat_lower_head_ticks: 0.0,
            panda_sit_amount: 0.0,
            panda_lie_on_back_amount: 0.0,
            panda_roll_amount: 0.0,
            panda_unhappy_counter: 0.0,
            panda_sneezing: false,
            panda_sneeze_counter: 0.0,
            panda_scared: false,
            panda_roll_counter: 0,
            cat_lie_down_amount: 0.0,
            cat_lie_down_amount_tail: 0.0,
            cat_relax_state_one_amount: 0.0,
            guardian_spikes_animation: 0.0,
            guardian_tail_animation: 0.0,
            guardian_eye_x: 0.0,
            guardian_eye_y: 0.0,
            ravager_attack_tick: 0.0,
            ravager_stunned_tick: 0.0,
            ravager_roar_tick: 0.0,
            ravager_neck_x_rot: 0.0,
            ravager_neck_x: 0.0,
            illager_arm_pose: IllagerArmPose::Crossed,
            illager_hat_visible: false,
            has_main_hand_item: false,
            piglin_arm_pose: PiglinArmPose::Default,
            main_arm_right: true,
            use_item_ticks: 0.0,
            use_item_duration: 0.0,
            holding_item_animation: 0.0,
            allay_dancing: false,
            allay_spinning: false,
            allay_spinning_progress: 0.0,
            has_stung: false,
            roll_amount: 0.0,
            bat_resting: false,
            phantom_flap_tick_offset: 0.0,
            puffer_puff_state: 2,
            squid_tentacle_angle: 0.0,
            chicken_bob: 0.0,
            fox_head_roll_angle: 0.0,
            fox_crouch_amount: 0.0,
            fox_faceplanted: false,
            fox_leg_motion_pos: 0.0,
            rabbit_jump_completion: 0.0,
            horse_stand_animation: 0.0,
            horse_eat_animation: 0.0,
            horse_mouth_animation: 0.0,
            horse_tail_counter: false,
            saddled: false,
            strider_suffocating: false,
            shaking: false,
            vehicle: false,
            has_chest: false,
            iron_golem_attack_tick: 0.0,
            iron_golem_offer_flower_tick: 0.0,
            iron_golem_crackiness: 3,
            hoglin_attack_ticks: 0.0,
            polar_bear_standing_scale: 0.0,
            villager_unhappy_counter: 0.0,
            turtle_laying_egg: false,
            turtle_has_egg: false,
            witch_nose_tick_factor: 0.0,
            wither_head_yaw: [0.0; 2],
            wither_head_pitch: [0.0; 2],
            swim_amount: 0.0,
            right_arm_pose: HumanoidArmPose::Empty,
            left_arm_pose: HumanoidArmPose::Empty,
            use_item_in_main_hand: true,
            hat_visible: true,
            main_hand_bow: false,
            has_offhand_item: false,
            vex_charging: false,
            parrot_flying: false,
            parrot_party: false,
            parrot_on_shoulder: false,
            camel_jump_cooldown: 0.0,
            camel_sit_ticks: None,
            camel_sit_pose_ticks: None,
            camel_standup_ticks: None,
            camel_idle_ticks: None,
            camel_dash_ticks: None,
            frog_jump_ticks: None,
            frog_croak_ticks: None,
            frog_tongue_ticks: None,
            frog_idle_water_ticks: None,
            sniffer_searching: false,
            sniffer_digging_ticks: None,
            sniffer_sniffing_ticks: None,
            sniffer_rising_ticks: None,
            sniffer_happy_ticks: None,
            sniffer_scenting_ticks: None,
            warden_pose: WardenRenderPose::Standing,
            warden_pose_ticks: 0.0,
            warden_attack_ticks: 0.0,
            warden_tendril_animation: 0.0,
            warden_heart_animation: 0.0,
            axolotl_playing_dead: false,
            axolotl_turning: false,
            axolotl_rotation_values: None,
        }
    }
}


/// État de rendu de l'Ender Dragon (`EnderDragonRenderer.DragonModel`) :
/// échantillons `getLatencyPos(0..=23, partialTick)` (`[yRot, y]`), les 6
/// `getHeadPartYOffset` (`i = 0..=4` pour le cou puis `i = 6` pour la tête) et
/// `Mth.lerp(partialTick, oFlapTime, flapTime)`.
///
/// Stocké en `Box` dans `EntityVisualData` : seuls les dragons le portent et
/// `EntityVisualData` reste de petite taille (pile des tests/App).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragonRenderState {
    pub latency: [[f32; 2]; 24],
    pub head_y_offsets: [f32; 6],
    pub flap: f32,
    /// `EnderDragon.dragonDeathTime` (entier, ticks depuis le début de
    /// `tickDeath` ; 0 = pas en mort). Pilote `EnderDragonRenderer.render` :
    /// passes `dragon_exploding.png` (alpha `dragonDeathTime / 200`) et
    /// `DECAL` à la place du corps, puis `RenderType.lightning()`.
    pub death_time: i32,
    /// `EnderDragonRenderer.render` : `flag = dragon.hurtTime > 0` (entier)
    /// pour `OverlayTexture.pack(0.0F, flag)` du corps/decal ; distinct de
    /// `damage_overlay` qui inclut aussi `deathTime > 0`.
    pub hurt_overlay: bool,
    /// `partialTick` de la frame (`f5 = (dragonDeathTime + partialTick) / 200`
    /// des rayons de mort).
    pub partial_tick: f32,
}

impl Default for DragonRenderState {
    fn default() -> Self {
        Self {
            latency: [[0.0; 2]; 24],
            head_y_offsets: [0.0; 6],
            flap: 0.0,
            death_time: 0,
            hurt_overlay: false,
            partial_tick: 0.0,
        }
    }
}

/// `HumanoidModel.ArmPose` (1.20.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanoidArmPose {
    #[default]
    Empty,
    Item,
    Block,
    BowAndArrow,
    ThrowSpear,
    CrossbowCharge,
    CrossbowHold,
    Spyglass,
    TootHorn,
    Brush,
}

impl HumanoidArmPose {
    /// `ArmPose.isTwoHanded()`.
    pub fn is_two_handed(self) -> bool {
        matches!(
            self,
            HumanoidArmPose::BowAndArrow
                | HumanoidArmPose::CrossbowCharge
                | HumanoidArmPose::CrossbowHold
        )
    }
}

/// `PiglinArmPose` (1.20.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PiglinArmPose {
    AttackingWithMeleeWeapon,
    CrossbowHold,
    CrossbowCharge,
    AdmiringItem,
    Dancing,
    #[default]
    Default,
}

/// `AbstractIllager.IllagerArmPose` (1.20.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IllagerArmPose {
    Attacking,
    Spellcasting,
    BowAndArrow,
    CrossbowHold,
    CrossbowCharge,
    #[default]
    Crossed,
    Celebrating,
}

/// Pose de rendu du Warden (`WardenModel.setupAnim` choisit l'animation
/// `WARDEN_*` correspondante).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WardenRenderPose {
    #[default]
    Standing,
    Emerging,
    Digging,
    Roaring,
    Sniffing,
    SonicBoom,
}

impl EntityAnimationState {
    /// Aucun état actif (chemin identique aux rotations historiques).
    pub fn is_idle(&self) -> bool {
        self.attack_ticks <= 0.0
            && self.hurt_time <= 0.0
            && self.death_time <= 0.0
            && !self.damage_overlay
            && !self.sitting
            && !self.sleeping
            && !self.eating
            && !self.using_item
            && self.creeper_swell <= 0.0
            && self.shulker_peek <= 0.0
            && !self.swimming
            && !self.elytra_flying
            && !self.angry
            && self.eat_animation_ticks <= 0.0
            && !self.riding
            && !self.shaking
            && !self.is_baby
            && !self.crouching
            && !self.sprinting
            && !self.in_water
            && !self.on_ground
            && !self.aggressive
            && !self.carrying
            && !self.creepy
            && self.squish <= 0.0
            && self.goat_lower_head_ticks <= 0.0
            && self.panda_sit_amount <= 0.0
            && self.panda_lie_on_back_amount <= 0.0
            && self.panda_roll_amount <= 0.0
            && self.panda_unhappy_counter <= 0.0
            && !self.panda_sneezing
            && self.panda_sneeze_counter <= 0.0
            && !self.panda_scared
            && self.panda_roll_counter == 0
            && self.cat_lie_down_amount <= 0.0
            && self.cat_lie_down_amount_tail <= 0.0
            && self.cat_relax_state_one_amount <= 0.0
            && self.guardian_spikes_animation == 0.0
            && self.guardian_tail_animation == 0.0
            && self.guardian_eye_x == 0.0
            && self.guardian_eye_y == 0.0
            && self.ravager_attack_tick <= 0.0
            && self.ravager_stunned_tick <= 0.0
            && self.ravager_roar_tick <= 0.0
            && self.ravager_neck_x_rot == 0.0
            && self.ravager_neck_x == 0.0
            && self.illager_arm_pose == IllagerArmPose::Crossed
            && !self.illager_hat_visible
            && !self.has_main_hand_item
            && self.use_item_ticks <= 0.0
            && self.holding_item_animation <= 0.0
            && !self.allay_dancing
            && !self.allay_spinning
            && self.allay_spinning_progress <= 0.0
            && !self.has_stung
            && self.roll_amount <= 0.0
            && !self.bat_resting
            && self.phantom_flap_tick_offset == 0.0
            && self.squid_tentacle_angle == 0.0
            && self.fox_head_roll_angle == 0.0
            && self.fox_crouch_amount == 0.0
            && !self.fox_faceplanted
            && self.fox_leg_motion_pos == 0.0
            && self.rabbit_jump_completion == 0.0
            && self.horse_stand_animation <= 0.0
            && self.horse_eat_animation <= 0.0
            && self.horse_mouth_animation <= 0.0
            && !self.horse_tail_counter
            && !self.saddled
            && !self.vehicle
            && !self.has_chest
            && self.iron_golem_attack_tick <= 0.0
            && self.iron_golem_offer_flower_tick <= 0.0
            && self.iron_golem_crackiness == 3
            && self.hoglin_attack_ticks <= 0.0
            && self.polar_bear_standing_scale <= 0.0
            && self.villager_unhappy_counter <= 0.0
            && !self.turtle_laying_egg
            && !self.turtle_has_egg
            && self.witch_nose_tick_factor == 0.0
            && self.wither_head_yaw == [0.0; 2]
            && self.wither_head_pitch == [0.0; 2]
            && !self.wither_powered
            && self.wither_invulnerable_ticks == 0
            && self.swim_amount <= 0.0
            && self.right_arm_pose == HumanoidArmPose::Empty
            && self.left_arm_pose == HumanoidArmPose::Empty
            && !self.using_item
            && self.hat_visible
            && !self.main_hand_bow
            && !self.has_offhand_item
            && !self.vex_charging
            && self.piglin_arm_pose == PiglinArmPose::Default
            && !self.parrot_flying
            && !self.parrot_party
            && !self.parrot_on_shoulder
            && self.camel_jump_cooldown <= 0.0
            && self.camel_sit_ticks.is_none()
            && self.camel_sit_pose_ticks.is_none()
            && self.camel_standup_ticks.is_none()
            && self.camel_idle_ticks.is_none()
            && self.camel_dash_ticks.is_none()
            && self.frog_jump_ticks.is_none()
            && self.frog_croak_ticks.is_none()
            && self.frog_tongue_ticks.is_none()
            && self.frog_idle_water_ticks.is_none()
            && !self.sniffer_searching
            && self.sniffer_digging_ticks.is_none()
            && self.sniffer_sniffing_ticks.is_none()
            && self.sniffer_rising_ticks.is_none()
            && self.sniffer_happy_ticks.is_none()
            && self.sniffer_scenting_ticks.is_none()
            && self.warden_pose == WardenRenderPose::Standing
            && self.warden_pose_ticks <= 0.0
            && self.warden_attack_ticks <= 0.0
            && self.warden_tendril_animation <= 0.0
            && !self.axolotl_playing_dead
            && !self.axolotl_turning
            && self.axolotl_rotation_values.is_none()
    }
}

// ── Lecteur de keyframes (`AnimationChannel`/`KeyframeAnimations`) ─────────
//
// MCP: `net.minecraft.client.animation.KeyframeAnimations.animate`. Les
// valeurs des keyframes sont stockées **telles qu'écrites** dans
// `WardenAnimation` (degrés pour `degreeVec`, unités `posVec` non signées) et
// converties par le lecteur, comme `degreeVec`/`posVec` :
//   · `Rotation` : degrés → radians ;
//   · `Position` : `posVec(x, y, z) = (x, −y, z)` (axe Y du modèle vers le
//     bas) ;
//   · `Scale`    : `scaleVec(x, y, z) = (x−1, y−1, z−1)` (`offsetScale`).
//
// Le timestamp se lit en **secondes** (Java : `accumulatedTime / 1000`) et
// l'interpolation utilisée est celle de la keyframe de **fin** de segment, avec
// les deux keyframes voisines pour Catmull-Rom.

/// Interpolation d'une keyframe (`AnimationChannel.Interpolations`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    CatmullRom,
}

/// Cible d'un canal (`AnimationChannel.Targets`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelTarget {
    Rotation,
    Position,
    Scale,
}

/// Une keyframe (`Keyframe(timestamp, target, interpolation)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    /// Timestamp en secondes.
    pub time: f32,
    /// Valeur brute Java (`degreeVec`/`posVec`/`scaleVec` avant conversion).
    pub value: [f32; 3],
    pub interpolation: Interpolation,
}

/// Un canal d'animation d'un os (`AnimationChannel`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationChannel {
    pub bone: &'static str,
    pub target: ChannelTarget,
    pub keyframes: &'static [Keyframe],
}

/// Une animation keyframée (`AnimationDefinition`, non bouclante).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationDef {
    /// Durée en secondes (`AnimationDefinition.lengthInSeconds`).
    pub length: f32,
    pub channels: &'static [AnimationChannel],
}

/// Décalages cumulés d'un os à un instant donné.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoneOffset {
    /// Ajout de rotation en radians (`ModelPart.offsetRotation`).
    pub rotation: [f32; 3],
    /// Ajout de position en unités modèle, Y vers le bas (`offsetPos`).
    pub position: [f32; 3],
    /// Ajout d'échelle (`ModelPart.offsetScale`, `scaleVec` déjà −1).
    pub scale: [f32; 3],
}

/// `Mth.catmullrom(delta, p0, p1, p2, p3)` (Mth.java:506-508).
fn catmullrom(delta: f32, p0: f32, p1: f32, p2: f32, p3: f32) -> f32 {
    0.5 * (2.0 * p1
        + (p2 - p0) * delta
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * delta * delta
        + (3.0 * p1 - p0 - 3.0 * p2 + p3) * delta * delta * delta)
}

/// `Mth.lerp(delta, start, end)`.
fn lerp(delta: f32, start: f32, end: f32) -> f32 {
    start + delta * (end - start)
}

/// Conversion d'une valeur de keyframe vers l'espace `ModelPart`, exactement
/// `KeyframeAnimations.degreeVec`/`posVec`/`scaleVec`.
fn keyframe_value(value: [f32; 3], target: ChannelTarget) -> [f32; 3] {
    match target {
        ChannelTarget::Rotation => value.map(f32::to_radians),
        ChannelTarget::Position => [value[0], -value[1], value[2]],
        ChannelTarget::Scale => [value[0] - 1.0, value[1] - 1.0, value[2] - 1.0],
    }
}

/// Échantillonne un canal à `seconds`, comme `KeyframeAnimations.animate` :
/// recherche binaire de la première keyframe `f <= timestamp`, segment
/// `[i, i+1]`, interpolation de la keyframe de fin.
pub fn sample_channel(channel: &AnimationChannel, seconds: f32) -> [f32; 3] {
    let keyframes = channel.keyframes;
    if keyframes.is_empty() {
        return [0.0; 3];
    }
    // `Mth.binarySearch` : premier index où `f <= timestamp`.
    let found = keyframes.partition_point(|k| !(seconds <= k.time));
    let i = found.saturating_sub(1).min(keyframes.len() - 1);
    let j = (i + 1).min(keyframes.len() - 1);
    let first = keyframes[i];
    let second = keyframes[j];
    let delta = if j != i {
        ((seconds - first.time) / (second.time - first.time)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (a, b) = (
        keyframe_value(first.value, channel.target),
        keyframe_value(second.value, channel.target),
    );
    match second.interpolation {
        Interpolation::Linear => [
            lerp(delta, a[0], b[0]),
            lerp(delta, a[1], b[1]),
            lerp(delta, a[2], b[2]),
        ],
        Interpolation::CatmullRom => {
            let before = keyframes[i.saturating_sub(1)];
            let after = keyframes[(j + 1).min(keyframes.len() - 1)];
            let p0 = keyframe_value(before.value, channel.target);
            let p3 = keyframe_value(after.value, channel.target);
            [
                catmullrom(delta, p0[0], a[0], b[0], p3[0]),
                catmullrom(delta, p0[1], a[1], b[1], p3[1]),
                catmullrom(delta, p0[2], a[2], b[2], p3[2]),
            ]
        }
    }
}

/// Décalages cumulés d'un os à `seconds` dans `animation` (les canaux d'un même
/// os s'additionnent, comme `offsetRotation`/`offsetPos` appliqués en boucle).
pub fn sample_bone(animation: &AnimationDef, bone: &str, seconds: f32) -> BoneOffset {
    let mut out = BoneOffset::default();
    for channel in animation.channels.iter().filter(|c| c.bone == bone) {
        let value = sample_channel(channel, seconds);
        match channel.target {
            ChannelTarget::Rotation => {
                for i in 0..3 {
                    out.rotation[i] += value[i];
                }
            }
            ChannelTarget::Position => {
                for i in 0..3 {
                    out.position[i] += value[i];
                }
            }
            ChannelTarget::Scale => {
                for i in 0..3 {
                    out.scale[i] += value[i];
                }
            }
        }
    }
    out
}

/// Pose étendue d'une partie : rotations du `setupAnim` de la famille (état
/// compris) + proportions bébé.
///
/// Chaque famille porte ses états dans son propre module (`// MCP:
/// XxxModel.setupAnim`) ; les familles sans état supplémentaire gardent
/// exactement `animate::part_rotation`. Aucune table de deltas commune n'est
/// utilisée.
pub fn part_pose_ext(
    data: &EntityRenderData,
    state: &EntityAnimationState,
    name: &str,
    base: [f32; 3],
) -> PartPose {
    let p = AnimParams::from(data);
    // `EntityRenderData::scale == 0.5` porte l'âge « bébé » (les échelles
    // d'espèce adultes — slime, géant — ne sont pas des bébés) : les modèles
    // qui lisent `isBaby()` le retrouvent via `is_baby`.
    let mut state = *state;
    if super::baby::is_baby(data.scale) {
        state.is_baby = true;
    }
    let state = &state;
    let mut pose = match data.model {
        ModelKind::Axolotl => models::axolotl::part_pose_ext(name, base, &p, state),
        ModelKind::Chicken => models::chicken::part_pose_ext(name, base, &p, state),
        ModelKind::Sheep => models::sheep::part_pose_ext(name, base, &p, state),
        ModelKind::Wolf => models::wolf::part_pose_ext(name, base, &p, state),
        ModelKind::Creeper => models::creeper::part_pose_ext(name, base, &p, state),
        ModelKind::Shulker => models::shulker::part_pose_ext(name, base, &p, state),
        ModelKind::Warden => models::warden::part_pose_ext(name, base, &p, state),
        ModelKind::Zombie | ModelKind::Husk => models::zombie::part_pose_ext(name, base, &p, state),
        ModelKind::Drowned => models::drowned::part_pose_ext(name, base, &p, state),
        ModelKind::ZombieVillager => {
            models::zombie_villager::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Skeleton | ModelKind::Stray | ModelKind::WitherSkeleton => {
            models::skeleton::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Piglin | ModelKind::PiglinBrute => {
            models::piglin::part_pose_ext(name, base, &p, state)
        }
        ModelKind::ZombifiedPiglin => {
            models::piglin::part_pose_ext_with_kind(name, base, &p, state, true)
        }
        ModelKind::Goat => models::goat::part_pose_ext(name, base, &p, state),
        ModelKind::Panda => models::panda::part_pose_ext(name, base, &p, state),
        ModelKind::Cat => models::cat::part_pose_ext(name, base, &p, state),
        ModelKind::Ocelot => models::ocelot::part_pose_ext(name, base, &p, state),
        ModelKind::MagmaCube => models::lava_slime::part_pose_ext(name, base, &p, state),
        ModelKind::Enderman => models::enderman::part_pose_ext(name, base, &p, state),
        ModelKind::Guardian | ModelKind::ElderGuardian => {
            models::guardian::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Ravager => models::ravager::part_pose_ext(name, base, &p, state),
        ModelKind::Illusioner
        | ModelKind::Evoker
        | ModelKind::Vindicator
        | ModelKind::Pillager => models::illager::part_pose_ext(name, base, &p, state),
        ModelKind::Ghast => models::ghast::part_pose_ext(name, base, &p, state),
        ModelKind::Bat => models::bat::part_pose_ext(name, base, &p, state),
        ModelKind::Bee => models::bee::part_pose_ext(name, base, &p, state),
        ModelKind::Blaze => models::blaze::part_pose_ext(name, base, &p, state),
        ModelKind::Allay => models::allay::part_pose_ext(name, base, &p, state),
        ModelKind::Phantom => models::phantom::part_pose_ext(name, base, &p, state),
        ModelKind::Pufferfish => {
            models::pufferfish_big::part_pose_ext_state(name, base, &p, state)
        }
        ModelKind::Cod => models::cod::part_pose_ext(name, base, &p, state),
        ModelKind::Salmon => models::salmon::part_pose_ext(name, base, &p, state),
        ModelKind::Tadpole => models::tadpole::part_pose_ext(name, base, &p, state),
        ModelKind::TropicalFish => {
            models::tropical_fish_a::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Dolphin => models::dolphin::part_pose_ext(name, base, &p, state),
        ModelKind::Squid | ModelKind::GlowSquid => {
            models::squid::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Endermite => models::endermite::part_pose_ext(name, base, &p, state),
        ModelKind::Silverfish => models::silverfish::part_pose_ext(name, base, &p, state),
        ModelKind::SnowGolem => models::snow_golem::part_pose_ext(name, base, &p, state),
        ModelKind::Witch => models::witch::part_pose_ext(name, base, &p, state),
        ModelKind::Wither => models::wither_boss::part_pose_ext(name, base, &p, state),
        ModelKind::Fox => models::fox::part_pose_ext(name, base, &p, state),
        ModelKind::Rabbit => models::rabbit::part_pose_ext(name, base, &p, state),
        ModelKind::Parrot => models::parrot::part_pose_ext(name, base, &p, state),
        ModelKind::Turtle => models::turtle::part_pose_ext(name, base, &p, state),
        ModelKind::IronGolem => models::iron_golem::part_pose_ext(name, base, &p, state),
        ModelKind::Hoglin | ModelKind::Zoglin => {
            models::hoglin::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Llama => models::llama::part_pose_ext(name, base, &p, state),
        ModelKind::Donkey | ModelKind::Mule => {
            models::chested_horse::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Horse | ModelKind::SkeletonHorse | ModelKind::ZombieHorse => {
            models::horse::part_pose_ext(name, base, &p, state)
        }
        ModelKind::Camel => models::camel::part_pose_ext(name, base, &p, state),
        ModelKind::Frog => models::frog::part_pose_ext(name, base, &p, state),
        ModelKind::Sniffer => models::sniffer::part_pose_ext(name, base, &p, state),
        ModelKind::PolarBear => models::polar_bear::part_pose_ext(name, base, &p, state),
        ModelKind::Strider => models::strider::part_pose_ext(name, base, &p, state),
        ModelKind::Vex => models::vex::part_pose_ext(name, base, &p, state),
        ModelKind::Villager | ModelKind::WanderingTrader => {
            models::villager::part_pose_ext(name, base, &p, state)
        }
        _ => PartPose::rotation_only(animate::part_rotation(data, name, base)),
    };

    // Proportions bébé (`AgeableListModel`/`AgeableHierarchicalModel` et
    // `renderToBuffer` explicites) : `S(cible) · T(offset)` dans l'espace du
    // modèle Java, appliqués tels quels (aucune échelle globale 0.5 côté
    // `LivingEntityRenderer` pour ces modèles).
    super::baby::apply(data.model, name, state.is_baby, &mut pose);
    pose
}

/// Closure de pose étendue prête pour `ModelPart::render_posed_extended`.
pub fn pose_ext<'a>(
    data: &'a EntityRenderData,
    state: &'a EntityAnimationState,
) -> impl Fn(&str, [f32; 3]) -> PartPose + 'a {
    move |name, base| part_pose_ext(data, state, name, base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::ModelKind;

    fn data(kind: ModelKind) -> EntityRenderData {
        EntityRenderData {
            renderer_scale: [1.0; 3],
            model: kind,
            position: [0.0; 3],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        }
    }

    /// État par défaut : aucune modification par rapport aux rotations
    /// historiques (`animate::part_rotation`).
    #[test]
    fn etat_par_defaut_identique_a_animate() {
        let state = EntityAnimationState::default();
        assert!(state.is_idle());
        let d = EntityRenderData {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 40.0,
            head_pitch: -12.0,
            ..data(ModelKind::Zombie)
        };
        for name in ["head", "body", "right_arm", "left_leg"] {
            let base = [0.1, 0.2, 0.3];
            let expected = animate::part_rotation(&d, name, base);
            let pose = part_pose_ext(&d, &state, name, base);
            assert_eq!(pose.rotation, expected, "{name}");
            assert_eq!(pose.offset, [0.0; 3]);
            assert_eq!(pose.scale, [1.0; 3]);
        }
    }

    /// États non applicables à l'humanoïde zombie (les familles concernées
    /// portent leurs propres formules) : aucune rotation générique inventée.
    #[test]
    fn etats_sans_effet_sur_une_famille_sans_etat() {
        // Famille non dispatchée vers un module dédié (vache) : les états
        // propres aux autres familles n'ont aucun effet générique inventé.
        let d = data(ModelKind::Cow);
        let state = EntityAnimationState {
            attack_ticks: 0.5,
            hurt_time: 0.5,
            death_time: 0.5,
            sitting: true,
            sleeping: true,
            eating: true,
            using_item: true,
            creeper_swell: 0.5,
            shulker_peek: 0.75,
            swimming: true,
            elytra_flying: true,
            angry: true,
            eat_animation_ticks: 20.0,
            illager_arm_pose: IllagerArmPose::BowAndArrow,
            piglin_arm_pose: PiglinArmPose::Dancing,
            vex_charging: true,
            ..EntityAnimationState::default()
        };
        for name in ["head", "body", "right_arm", "left_leg"] {
            let base = [0.1, 0.2, 0.3];
            let expected = animate::part_rotation(&d, name, base);
            assert_eq!(
                part_pose_ext(&d, &state, name, base).rotation,
                expected,
                "{name}"
            );
        }
    }

    /// Intégration : le gonflement du creeper traverse `entity_layers_ext` et
    /// agrandit la géométrie autour des pieds (échelle racine).
    #[test]
    fn gonflement_creeper_traverse_les_couches() {
        use crate::render::entity::{entity_layers_ext, EntityVisualData};

        let d = data(ModelKind::Creeper);
        let closed = entity_layers_ext(&d, &EntityVisualData::default());
        let open_visuals = EntityVisualData {
            animation: EntityAnimationState {
                creeper_swell: 1.0,
                ..EntityAnimationState::default()
            },
            ..EntityVisualData::default()
        };
        let open = entity_layers_ext(&d, &open_visuals);
        let bbox = |vertices: &[crate::render::entity::EntityVertex]| {
            vertices.iter().fold(
                ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
                |(mut min, mut max), v| {
                    for i in 0..3 {
                        min[i] = min[i].min(v.position[i]);
                        max[i] = max[i].max(v.position[i]);
                    }
                    (min, max)
                },
            )
        };
        let (cmin, cmax) = bbox(&closed[0].vertices);
        let (omin, omax) = bbox(&open[0].vertices);
        assert!(omax[0] - omin[0] > cmax[0] - cmin[0], "largeur accrue");
        assert!(omax[1] > cmax[1], "sommet plus haut");
        assert!((omin[1] - cmin[1]).abs() < 1e-5, "pieds fixes");
    }

    /// Bébé humanoïde exactement comme `HumanoidModel` (`AgeableListModel`) :
    /// tête `S(1.5/2 = 0.75)` · `T(0, 16/16, 0)`, corps/bras/chapeau
    /// `S(0.5)` · `T(0, 24/16, 0)` ; aucune échelle globale 0.5 n'est
    /// sous-entendue. Adulte : identité.
    #[test]
    fn proportions_bebe_dans_la_pose() {
        let adult = data(ModelKind::Zombie);
        let baby = EntityRenderData {
            scale: 0.5,
            ..adult
        };
        let state = EntityAnimationState::default();
        let head = part_pose_ext(&baby, &state, "head", [0.0; 3]);
        let body = part_pose_ext(&baby, &state, "body", [0.0; 3]);
        let arm = part_pose_ext(&baby, &state, "right_arm", [0.0; 3]);
        let hat = part_pose_ext(&baby, &state, "hat", [0.0; 3]);
        assert_eq!(head.pre_scale, [0.75; 3]);
        assert_eq!(head.pre_offset, [0.0, 16.0, 0.0]);
        assert_eq!(body.pre_scale, [0.5; 3]);
        assert_eq!(body.pre_offset, [0.0, 24.0, 0.0]);
        assert_eq!(arm.pre_scale, [0.5; 3]);
        assert_eq!(hat.pre_scale, [0.5; 3]);
        assert_eq!(hat.pre_offset, [0.0, 24.0, 0.0]);
        // Adulte : aucune transformation bébé.
        assert_eq!(
            part_pose_ext(&adult, &state, "head", [0.0; 3]),
            PartPose::IDENTITY
        );
    }

    /// Interpolation : `LINEAR` interpole le segment, `CATMULLROM` utilise les
    /// keyframes voisines (formule `Mth.catmullrom`), comme
    /// `KeyframeAnimations.animate`.
    #[test]
    fn lecteur_de_keyframes_interpolation() {
        static LINEAIRE: [Keyframe; 2] = [
            Keyframe {
                time: 0.0,
                value: [0.0, 0.0, 0.0],
                interpolation: Interpolation::CatmullRom,
            },
            Keyframe {
                time: 1.0,
                value: [10.0, 0.0, 0.0],
                interpolation: Interpolation::Linear,
            },
        ];
        let lineaire = AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &LINEAIRE,
        };
        // Mi-segment : 5° (lerp), 0.25 : 2.5°.
        assert!(
            (sample_channel(&lineaire, 0.5)[0] - 5.0f32.to_radians()).abs() < 1e-6
        );
        assert!(
            (sample_channel(&lineaire, 0.25)[0] - 2.5f32.to_radians()).abs() < 1e-6
        );

        // Catmull-Rom avec p0=0, p1=10, p2=0, p3=10 à delta 0.5 → 5.
        static CATMULL: [Keyframe; 4] = [
            Keyframe {
                time: 0.0,
                value: [0.0, 0.0, 0.0],
                interpolation: Interpolation::CatmullRom,
            },
            Keyframe {
                time: 1.0,
                value: [10.0, 0.0, 0.0],
                interpolation: Interpolation::CatmullRom,
            },
            Keyframe {
                time: 2.0,
                value: [0.0, 0.0, 0.0],
                interpolation: Interpolation::CatmullRom,
            },
            Keyframe {
                time: 3.0,
                value: [10.0, 0.0, 0.0],
                interpolation: Interpolation::CatmullRom,
            },
        ];
        let catmull = AnimationChannel {
            bone: "body",
            target: ChannelTarget::Rotation,
            keyframes: &CATMULL,
        };
        assert!(
            (sample_channel(&catmull, 1.5)[0] - 5.0f32.to_radians()).abs() < 1e-5,
            "catmull = {}",
            sample_channel(&catmull, 1.5)[0].to_degrees()
        );

        // `posVec` renverse Y, `scaleVec` retire 1.
        static POSITION: [Keyframe; 2] = [
            Keyframe {
                time: 0.0,
                value: [1.0, 2.0, 3.0],
                interpolation: Interpolation::CatmullRom,
            },
            Keyframe {
                time: 1.0,
                value: [1.0, 2.0, 3.0],
                interpolation: Interpolation::Linear,
            },
        ];
        let position = AnimationChannel {
            bone: "body",
            target: ChannelTarget::Position,
            keyframes: &POSITION,
        };
        assert_eq!(sample_channel(&position, 0.5), [1.0, -2.0, 3.0]);
        static SCALE: [Keyframe; 2] = [
            Keyframe {
                time: 0.0,
                value: [2.0, 3.0, 4.0],
                interpolation: Interpolation::CatmullRom,
            },
            Keyframe {
                time: 1.0,
                value: [2.0, 3.0, 4.0],
                interpolation: Interpolation::Linear,
            },
        ];
        let scale = AnimationChannel {
            bone: "body",
            target: ChannelTarget::Scale,
            keyframes: &SCALE,
        };
        assert_eq!(sample_channel(&scale, 0.5), [1.0, 2.0, 3.0]);
    }
}
