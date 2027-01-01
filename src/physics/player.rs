// physics/player.rs - Caméra et état physique du joueur (gravité, mouvement, saut)
use super::collision::{
    block_collision_boxes, check_aabb_collision, maybe_back_off_from_edge_height,
    resolve_collision_ctx_height,
    Aabb, EntityCollisionContext,
};
use super::{
    EPSILON, GRAVITY, JUMP_VELOCITY, MIN_MOVEMENT_DISTANCE, PLAYER_EYE_HEIGHT,
    PLAYER_EYE_HEIGHT_CROUCHING, PLAYER_EYE_HEIGHT_SWIMMING, PLAYER_HEIGHT,
    PLAYER_HEIGHT_CROUCHING, PLAYER_HEIGHT_SWIMMING, PLAYER_WIDTH, TERMINAL_VELOCITY, VERTICAL_DRAG,
};
use crate::entity::effect::ActiveEffects;
use crate::world::chunk::{Face, BLOCK_AIR};
use crate::world::fluid::{fluid_of_state_or_waterlogged, FluidKind};
use crate::world::vehicle::VehicleRef;
use crate::world::world::World;
use cgmath::{InnerSpace, Matrix4, Point3, Rad, Vector3};

// ── Physique horizontale Vanilla (LivingEntity.travel, 1.20.1) ──────────────
/// Vitesse de déplacement de base (attribut MOVEMENT_SPEED).
const BASE_MOVEMENT_SPEED: f32 = 0.1;
/// Accélération en l'air (`Player.getFlyingSpeed` : 0.02, 0.026 en sprint).
const AIR_MOVEMENT_SPEED: f32 = 0.02;
/// Multiplicateur Vanilla : sprint ×1.3 (attribut). L'accroupi vaut
/// `0.3 + 0.15 × Swift Sneak` (`Input.tick` / `EnchantmentHelper.getSneakingSpeedBonus`).
const SPRINT_MULTIPLIER: f32 = 1.3;
/// Facteur d'accélération Vanilla au sol : `0.16277136 = (0.6 × 0.91)³`,
/// utilisé dans `speed × 0.16277136 / f³` avec `f = friction × 0.91`.
const ACCELERATION_FACTOR: f32 = 0.16277136;
/// `Input.tick` : les impulsions clavier sont réduites de 2 %.
const INPUT_SCALE: f32 = 0.98;
/// Eau (`LivingEntity.travel`) : traînée horizontale 0.8 (0.9 en sprint),
/// traînée verticale 0.8, gravité immergée 0.08/16, saut additif +0.04.
const WATER_DRAG: f32 = 0.8;
const WATER_SPRINT_DRAG: f32 = 0.9;
/// Depth Strider : cible de la traînée horizontale dans l'eau (Java
/// `f4 += (0.54600006F - f4) * f6 / 3.0F`).
const WATER_DEPTH_STRIDER_DRAG: f32 = 0.546_000_06;
const WATER_JUMP: f32 = 0.04;
const WATER_GRAVITY: f32 = GRAVITY / 16.0; // 0.005
const WATER_SNAP: f32 = 0.003;

// ── Vol (créatif / spectateur) — Vanilla `PlayerAbilities`/`Player.travel` ───
/// Vitesse de vol (`PlayerAbilities.getFlyingSpeed()` : 0.05, 0.1 en sprint).
const FLYING_SPEED: f32 = 0.05;
const FLYING_SPRINT_SPEED: f32 = 0.1;
/// Impulsion verticale de vol (`Player.aiStep` : `flyingSpeed × 3` par tick) :
/// saut maintenu = monter, accroupi = descendre.
const FLYING_VERTICAL_IMPULSE: f32 = FLYING_SPEED * 3.0; // 0.15
/// Amortissement vertical en vol (`Player.travel` : `d0 × 0.6` par tick) — la
/// gravité du tick est ainsi annulée et le vol stationnaire stabilisé.
const FLYING_VERTICAL_DRAG: f32 = 0.6;
/// Amortissement horizontal en l'air (`LivingEntity.travel` : 0.91) ; au sol
/// la physique normale garde 0.546 (friction × 0.91), dans l'eau 0.8 / 0.9.
const AIR_FRICTION: f32 = 0.91;

// ── Vol plané (élytre) — `LivingEntity.travel`, branche `isFallFlying` ──────
/// `vec3.multiply(0.99F, 0.98F, 0.99F)` à la fin de la branche.
const FALL_FLYING_DRAG_XZ: f32 = 0.99;
const FALL_FLYING_DRAG_Y: f32 = 0.98;
/// `d0 * (-1.0 + d5 * 0.75)` : portance verticale (0,75).
const FALL_FLYING_LIFT: f32 = 0.75;
/// `d6 = vec3.y * -0.1 * d5` : conversion de la chute en poussée avant.
const FALL_FLYING_FORWARD_FROM_FALL: f32 = 0.1;
/// `d10 = d3 * (-sin(f)) * 0.04` : piqué (pitch < 0) qui accélère.
const FALL_FLYING_DIVE_ACCEL: f32 = 0.04;
/// `d10 * 3.2` : composante verticale du piqué.
const FALL_FLYING_DIVE_LIFT: f32 = 3.2;
/// `(look.x / d1 * d3 - velocity.x) * 0.1` : alignement horizontal du regard.
const FALL_FLYING_HEADING_STEER: f32 = 0.1;

// ── Effets de statut (1.20.1) ────────────────────────────────────────────────
/// Identifiants de registre des effets qui influencent la physique.
pub const SPEED_EFFECT: &str = "minecraft:speed";
pub const SLOWNESS_EFFECT: &str = "minecraft:slowness";
pub const JUMP_BOOST_EFFECT: &str = "minecraft:jump_boost";

/// Modificateur d'attribut `MOVEMENT_SPEED` de Speed (`MobEffectMovementSpeed` :
/// `+0,2 × niveau`, opération `MULTIPLY_TOTAL`).
const SPEED_PER_LEVEL: f32 = 0.2;
/// Modificateur de Slowness (`-0,15 × niveau`, `MULTIPLY_TOTAL`).
const SLOWNESS_PER_LEVEL: f32 = 0.15;
/// `LivingEntity.getJumpBoostPower` : `+0,1 × niveau`.
const JUMP_BOOST_PER_LEVEL: f32 = 0.1;

/// Multiplicateur de vitesse de déplacement des effets **Speed** / **Slowness**
/// (Vanilla `MobEffectMovementSpeed`, 1.20.1).
///
/// Chaque niveau ajoute un modificateur `MULTIPLY_TOTAL` à l'attribut
/// `MOVEMENT_SPEED` : Speed `+20 %` par niveau, Slowness `−15 %` par niveau
/// (borné à 0 : une vitesse négative n'a pas de sens). Les deux effets se
/// composent multiplicativement s'ils sont présents ensemble.
///
/// Vanilla applique l'attribut `MOVEMENT_SPEED` à l'accélération **au sol**
/// (`LivingEntity.getFrictionInfluencedSpeed` → `getSpeed()`) ; en l'air
/// `Player.getFlyingSpeed` est une constante (0.02 / 0.026 en sprint). Le
/// moteur applique le multiplicateur aux deux branches de marche/sprint pour
/// que l'effet reste lisible en l'air ; le **vol créatif/spectateur** n'est
/// jamais affecté (`PlayerAbilities.getFlyingSpeed`, comme Vanilla).
pub fn movement_multiplier(effects: &ActiveEffects) -> f32 {
    let mut multiplier = 1.0f32;
    if let Some(effect) = effects.get(SPEED_EFFECT) {
        multiplier *= 1.0 + SPEED_PER_LEVEL * (effect.amplifier.max(0) + 1) as f32;
    }
    if let Some(effect) = effects.get(SLOWNESS_EFFECT) {
        let factor = 1.0 - SLOWNESS_PER_LEVEL * (effect.amplifier.max(0) + 1) as f32;
        multiplier *= factor.max(0.0);
    }
    multiplier
}

/// `LivingEntity.getJumpBoostPower` : `0.1 × (amplifier + 1)` (0 sans effet).
pub fn jump_boost_power(effects: &ActiveEffects) -> f32 {
    effects.get(JUMP_BOOST_EFFECT).map_or(0.0, |effect| {
        JUMP_BOOST_PER_LEVEL * (effect.amplifier.max(0) + 1) as f32
    })
}

/// Durée du coup en ticks (`LivingEntity.getCurrentSwingDuration` : 6 hors
/// effets de hâte ; rendu lissé sur cette fenêtre).
pub const SWING_DURATION_TICKS: i32 = 6;

// ── Bobbing caméra (`Player.bob` / `Entity.walkDist`) — 1.20.1 ──────────────
/// `Entity.move` : `walkDist += horizontalDistance × 0,6`.
pub const WALK_DIST_SCALE: f32 = 0.6;
/// `Player.aiStep` : pas maximal du bobbing (`min(0.1, distance horizontale)`).
pub const BOB_MAX_STEP: f32 = 0.1;
/// `Player.aiStep` : lissage `bob += (f − bob) × 0,4`.
pub const BOB_SMOOTHING: f32 = 0.4;
/// `Entity.baseTick` / `LivingEntity.hurt` : durée du coup en ticks.
pub const HURT_DURATION_TICKS: i32 = 10;
/// `GameRenderer.bobHurt` : amplitude du tilt de dégâts (`14° × options`).
pub const HURT_TILT_MAX_DEGREES: f32 = 14.0;

/// `Player.getWalkingSpeed()` (`Abilities.walkingSpeed`) : 0,1 par défaut.
pub const PLAYER_WALKING_SPEED: f32 = 0.1;
/// `LivingEntity.SPEED_MODIFIER_SPRINTING` (`MULTIPLY_TOTAL` +0,3) : l'attribut
/// `MOVEMENT_SPEED` vaut `0,1 × 1,3` en sprint.
pub const SPRINT_ATTRIBUTE_BONUS: f32 = 1.3;
/// `AbstractClientPlayer.getFieldOfViewModifier` : vol ×1,1.
pub const FLYING_FOV_MULTIPLIER: f32 = 1.1;
/// `GameRenderer.getFov` : facteur des fluides (eau/lave).
pub const FLUID_FOV_MULTIPLIER: f32 = 0.857_142_87;
/// Vitesse de rattrapage du corps vers le lacet caméra (par tick) : ~0,2 s
/// pour 95 % de l'écart, assez lent pour que la tête mène le virage.
const BODY_YAW_FOLLOW: f32 = 0.3;
/// Lissage du drapeau « en l'air » (par tick).
const AIRBORNE_FOLLOW: f32 = 0.30;

/// Ramène un angle en degrés dans `[-180, 180)`.
fn wrap_deg(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

/// Progression 0..1 du coup à partir des ticks restants (6 → 0).
fn swing_progress(ticks: i32) -> f32 {
    (SWING_DURATION_TICKS - ticks.clamp(0, SWING_DURATION_TICKS)) as f32
        / SWING_DURATION_TICKS as f32
}

/// `LivingEntity.getJumpPower` : `base × blockJumpFactor + jumpBoostPower`.
///
/// `base` est l'impulsion Vanilla 0,42 (`JUMP_VELOCITY`) et `block_jump_factor`
/// le facteur du bloc sous les pieds (`Block.getJumpFactor` : 0,5 sur le miel,
/// 1,0 partout ailleurs ; `PlayerPhysics::tick` applique le facteur du bloc).
pub fn jump_velocity(effects: &ActiveEffects, base: f32, block_jump_factor: f32) -> f32 {
    base * block_jump_factor + jump_boost_power(effects)
}

/// Configuration de la caméra (sensibilité, FOV, inversion Y)
/// `sensitivity` est en **degrés par pixel** (yaw/pitch sont stockés en degrés).
/// Repère : Minecraft 100% ≈ 0.077°/px ; confortable ≈ 0.15°/px.
#[derive(Debug, Clone, Copy)]
pub struct CameraSettings {
    pub sensitivity: f32,
    pub fov_base: f32,         // FOV de base en degrés
    pub fov_sprint_boost: f32, // Boost FOV en sprint
    /// `options.invertMouse` : inverse l'axe vertical de la souris.
    pub invert_y: bool,
}

impl Default for CameraSettings {
    fn default() -> Self {
        Self {
            sensitivity: 0.15, // degrés par pixel
            fov_base: 70.0,
            fov_sprint_boost: 15.0,
            invert_y: false,
        }
    }
}

/// Caméra avec lissage de la souris
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub target_yaw: f32,
    pub target_pitch: f32,
    pub settings: CameraSettings,
}

impl Camera {
    pub fn new(settings: CameraSettings) -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            target_yaw: 0.0,
            target_pitch: 0.0,
            settings,
        }
    }

    /// Applique le delta de la souris (sans lissage, comme Minecraft)
    /// sensitivity est en degrés/pixel (yaw/pitch sont en degrés)
    /// Souris vers le bas (dy>0) -> pitch augmente -> on regarde vers le bas ;
    /// `settings.invert_y` (`options.invertMouse`) inverse cet axe.
    pub fn apply_mouse_delta(&mut self, dx: f64, dy: f64) {
        let dy = if self.settings.invert_y { -dy } else { dy };
        self.yaw += dx as f32 * self.settings.sensitivity;
        self.pitch += dy as f32 * self.settings.sensitivity;
        self.pitch = self.pitch.clamp(-89.0, 89.0);
        self.yaw = self.yaw.rem_euclid(360.0);
        // Synchroniser target pour compatibilité
        self.target_yaw = self.yaw;
        self.target_pitch = self.pitch;
    }

    /// Met à jour la caméra (plus de lissage)
    pub fn update(&mut self, _dt: f32) {
        // Rien : on applique directement dans apply_mouse_delta
    }

    /// Calcule le FOV actuel selon l'état de sprint
    pub fn current_fov(&self, sprinting: bool) -> f32 {
        let boost = if sprinting {
            self.settings.fov_sprint_boost
        } else {
            0.0
        };
        self.settings.fov_base + boost
    }

    /// Retourne le vecteur direction avant
    pub fn forward_vector(&self) -> Vector3<f32> {
        let yaw_rad = self.yaw.to_radians();
        let pitch_rad = self.pitch.to_radians();
        Vector3::new(
            yaw_rad.cos() * pitch_rad.cos(),
            -pitch_rad.sin(),
            yaw_rad.sin() * pitch_rad.cos(),
        )
        .normalize()
    }
}

/// Composantes du `PoseStack` de `GameRenderer.bobView` (1.20.1) :
/// translation puis rotations Z puis X, dans cet ordre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkBob {
    /// `translate(sin(f1·π)·f2·0,5, −|cos(f1·π)·f2|, 0)`.
    pub translate: Vector3<f32>,
    /// `rotateDegrees(Z, sin(f1·π)·f2·3)`.
    pub rotate_z: f32,
    /// `rotateDegrees(X, |cos(f1·π − 0,2)·f2|·5)`.
    pub rotate_x: f32,
}

/// `GameRenderer.bobView` (sans la garde `options.bobView`) : phase
/// `f1 = −(walkDist + (walkDist − walkDistO)·partialTick)`, amplitude
/// `f2 = lerp(partialTick, oBob, bob)`.
pub fn walk_bob(
    walk_dist: f32,
    prev_walk_dist: f32,
    bob: f32,
    prev_bob: f32,
    partial: f32,
) -> WalkBob {
    let partial = partial.clamp(0.0, 1.0);
    let delta = walk_dist - prev_walk_dist;
    let phase = -(walk_dist + delta * partial);
    let amplitude = prev_bob + (bob - prev_bob) * partial;
    let angle = phase * std::f32::consts::PI;
    let sin = angle.sin();
    let cos = angle.cos();
    WalkBob {
        translate: Vector3::new(sin * amplitude * 0.5, -(cos * amplitude).abs(), 0.0),
        rotate_z: sin * amplitude * 3.0,
        rotate_x: ((angle - 0.2).cos() * amplitude).abs() * 5.0,
    }
}

// ── Warp de projection « nausée / portail » (`LocalPlayer`) ─────────────────
/// `LocalPlayer.handleNetherPortalClient` : montée tant que le joueur est
/// dans un portail (`f = 0,0125`).
pub const SPINNING_PORTAL_RISE: f32 = 0.0125;
/// Nausée (`MobEffects.CONFUSION`) encore active au-delà de 60 ticks
/// (`f = 0,006666667`, valeur littérale du Java).
pub const SPINNING_CONFUSION_RISE: f32 = 0.006666_667;
/// Décroissance dès que la source disparaît (`f = −0,05`).
pub const SPINNING_DECAY: f32 = -0.05;
/// `MobEffectInstance.endsWithin(60)` : la nausée cesse de monter.
pub const SPINNING_CONFUSION_END_WITHIN: i32 = 60;

/// `LocalPlayer.handleNetherPortalClient` : avance
/// `spinningEffectIntensity` de `f` puis la borne à [0, 1].
///
/// - dans un portail : `f = 0,0125` ;
/// - sinon nausée présente et **non** `endsWithin(60)` : `f = 0,006666667` ;
/// - sinon si l'intensité est déjà > 0 : `f = −0,05` ;
/// - sinon : `f = 0`.
pub fn next_spinning_effect_intensity(
    current: f32,
    inside_portal: bool,
    confusion_duration: Option<i32>,
) -> f32 {
    let confusion_active = confusion_duration
        .is_some_and(|duration| duration == -1 || duration > SPINNING_CONFUSION_END_WITHIN);
    let f = if inside_portal {
        SPINNING_PORTAL_RISE
    } else if confusion_active {
        SPINNING_CONFUSION_RISE
    } else if current > 0.0 {
        SPINNING_DECAY
    } else {
        0.0
    };
    (current + f).clamp(0.0, 1.0)
}

/// Paramètres du warp `GameRenderer.renderLevel` (bloc `if (f1 > 0)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinningWarp {
    /// Angle de la double rotation autour de l'axe (0, √2/2, √2/2).
    pub angle_deg: f32,
    /// Facteur d'échelle X (`1 / f2`) appliqué entre les deux rotations.
    pub scale_x: f32,
}

/// `GameRenderer.renderLevel` : composantes du warp de projection.
///
/// `f1` est l'intensité interpolée **déjà multipliée** par
/// `screenEffectScale²` ; `None` quand elle est nulle (aucune transformation).
/// `i` vaut 7 avec nausée, 20 sinon ; `f2 = 5/(f1²+5) − f1×0,04`, puis `f2²`.
pub fn spinning_warp(
    intensity: f32,
    partial: f32,
    tick: i32,
    has_confusion: bool,
) -> Option<SpinningWarp> {
    if intensity <= 0.0 || !intensity.is_finite() {
        return None;
    }
    let i = if has_confusion { 7.0f32 } else { 20.0f32 };
    let mut f2 = 5.0 / (intensity * intensity + 5.0) - intensity * 0.04;
    f2 *= f2;
    let phase = tick as f32 + partial;
    Some(SpinningWarp {
        angle_deg: phase * i,
        scale_x: 1.0 / f2,
    })
}

/// Matrice du warp : `R(+angle) × S(1/f2, 1, 1) × R(−angle)`, l'axe de
/// rotation étant `(0, √2/2, √2/2)` (`GameRenderer.renderLevel`).
pub fn spinning_warp_matrix(warp: &SpinningWarp) -> Matrix4<f32> {
    let axis = Vector3::new(
        0.0,
        std::f32::consts::SQRT_2 / 2.0,
        std::f32::consts::SQRT_2 / 2.0,
    );
    let angle = Rad(warp.angle_deg.to_radians());
    Matrix4::from_axis_angle(axis, angle)
        * Matrix4::from_nonuniform_scale(warp.scale_x, 1.0, 1.0)
        * Matrix4::from_axis_angle(axis, -angle)
}

/// Tilt Z de `GameRenderer.bobHurt` (branche vivante), en degrés.
///
/// `f = (hurtTime − partialTick) / hurtDuration`, puis
/// `sin(f⁴·π)`, rotation `Z(−f·14·damageTiltStrength)` (le joueur a
/// `getHurtDir() = 0`, donc les rotations Y s'annulent).
pub fn hurt_tilt_degrees(
    hurt_time: i32,
    hurt_duration: i32,
    hurt_dir: f32,
    partial: f32,
    damage_tilt_strength: f32,
) -> Option<f32> {
    // Les rotations Y `−hurtDir` puis `+hurtDir` s'annulent : le joueur a
    // toujours `getHurtDir() == 0`, on conserve le paramètre pour la fidélité.
    let _ = hurt_dir;
    let mut f = hurt_time as f32 - partial;
    if f < 0.0 || hurt_duration <= 0 {
        return None;
    }
    f /= hurt_duration as f32;
    let f = (f * f * f * f * std::f32::consts::PI).sin();
    Some(-f * HURT_TILT_MAX_DEGREES * damage_tilt_strength)
}

/// Rotation Z de `GameRenderer.bobHurt` quand le joueur est mort :
/// `40 − 8000 / (min(deathTime + partialTick, 20) + 200)` degrés.
pub fn death_tilt_degrees(death_time: i32, partial: f32) -> Option<f32> {
    if death_time <= 0 {
        return None;
    }
    let f = (death_time as f32 + partial).min(20.0);
    Some(40.0 - 8000.0 / (f + 200.0))
}

/// `AbstractClientPlayer.getFieldOfViewModifier` (1.20.1), `fovEffectScale`
/// inclus (`Mth.lerp(fovEffectScale, 1, f)`).
///
/// - vol (`Abilities.flying`) : ×1,1 ;
/// - attribut `MOVEMENT_SPEED` (sprint ×1,3, Speed/Slowness) rapporté à
///   `walkingSpeed` (0,1) : `(attribut / walkingSpeed + 1) / 2` ; 1 si
///   `walkingSpeed == 0` ou valeur non finie ;
/// - arc bandé : `f1 = ticks/20`, écrêté à 1 puis au carré si < 1,
///   `× (1 − f1²·0,15)` ;
/// - lunette (spyglass, 1ʳᵉ personne) : retourne directement 0,1.
pub fn field_of_view_modifier(
    flying: bool,
    movement_speed: f32,
    walking_speed: f32,
    bow_pull_ticks: Option<i32>,
    scoping: bool,
    fov_effect_scale: f32,
) -> f32 {
    let mut f = 1.0f32;
    if flying {
        f *= FLYING_FOV_MULTIPLIER;
    }
    f *= (movement_speed / walking_speed + 1.0) / 2.0;
    if walking_speed == 0.0 || !f.is_finite() {
        f = 1.0;
    }
    if let Some(ticks) = bow_pull_ticks {
        let mut f1 = ticks as f32 / 20.0;
        if f1 > 1.0 {
            f1 = 1.0;
        } else {
            f1 *= f1;
        }
        f *= 1.0 - f1 * 0.15;
    } else if scoping {
        return 0.1;
    }
    // `Mth.lerp(fovEffectScale, 1, f)`.
    1.0 + (f - 1.0) * fov_effect_scale
}

/// `GameRenderer.tickFov` : `fov += (target − fov) × 0,5`, borné à [0,1 ; 1,5].
pub fn smoothed_fov(current: f32, target: f32) -> f32 {
    let mut f = current + (target - current) * 0.5;
    f = f.min(1.5);
    f.max(0.1)
}

/// `GameRenderer.getFov` : base × `lerp(partialTick, oldFov, fov)`, puis
/// division de mort et facteur eau/lave (`fovEffectScale`).
pub fn get_fov_degrees(
    base_fov: f64,
    old_fov: f32,
    fov: f32,
    partial: f32,
    dead_or_dying: bool,
    death_time: i32,
    fluid_fov_scale: Option<f32>,
) -> f64 {
    let partial = partial.clamp(0.0, 1.0);
    let mut d0 = base_fov * (old_fov + (fov - old_fov) * partial) as f64;
    if dead_or_dying {
        let f = (death_time as f32 + partial).min(20.0);
        d0 /= ((1.0 - 500.0 / (f + 500.0)) * 2.0 + 1.0) as f64;
    }
    if let Some(scale) = fluid_fov_scale {
        d0 *= (1.0 + (FLUID_FOV_MULTIPLIER - 1.0) * scale) as f64;
    }
    d0
}

/// Origine d'un déclenchement de son/événement de pas (`Entity.move`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepSoundCue {
    /// Son `Block(Step)` d'un bloc (`Un muffled`/normal ou étouffé :
    /// `volume_scale` 1/3 et `pitch_scale` 0,8 pour `playMuffledStepSound`).
    Block {
        block_id: u16,
        volume_scale: f32,
        pitch_scale: f32,
    },
    /// Nage (`Entity.waterSwimSound`) : volume `f1` déjà calculé depuis la
    /// vitesse (`0.35 × min(1, |v| pondéré)`), pitch aléatoire dans la plage
    /// `SoundEvent::Swim`.
    Swim { volume_scale: f32 },
    /// Tintement d'améthyste (`Entity.playAmethystStepSound`) : intensité
    /// courante (`crystalSoundIntensity`), pitch tiré côté audio.
    AmethystChime { intensity: f32 },
}

/// Événement de jeu émis par un pas (`GameEvent.STEP` ou `SWIM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepGameEvent {
    Step,
    Swim,
}

/// Un déclenchement de pas produit par `Entity.move` (consommé par l'app).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepTrigger {
    /// Jusqu'à trois sons (pas normal, combinaison = 2, nage = 1 + étouffé).
    pub sounds: [Option<StepSoundCue>; 3],
    /// Nombre de sons valides en tête de `sounds`.
    pub sound_count: u8,
    /// Événement de jeu éventuel (`GameEvent.STEP`/`SWIM`).
    pub event: Option<StepGameEvent>,
    /// État affecté du contexte (`GameEvent.Context.of(entity, state)`).
    pub event_state: Option<u16>,
    /// Position source de l'événement (centre de l'entité après le pas).
    pub position: [f64; 3],
}

impl StepTrigger {
    pub fn empty(position: [f64; 3]) -> Self {
        Self {
            sounds: [None; 3],
            sound_count: 0,
            event: None,
            event_state: None,
            position,
        }
    }

    fn push_sound(&mut self, cue: StepSoundCue) {
        let i = self.sound_count as usize;
        if i < self.sounds.len() {
            self.sounds[i] = Some(cue);
            self.sound_count += 1;
        }
    }

    /// Sons valides dans l'ordre.
    pub fn sound_cues(&self) -> impl Iterator<Item = StepSoundCue> + '_ {
        self.sounds[..self.sound_count as usize]
            .iter()
            .filter_map(|c| *c)
    }
}

/// `Entity.isStateClimbable` pour le joueur : tag `#climbable` + poudreuse.
fn step_state_climbable_direct(state: u16) -> bool {
    if state == 0 {
        return false;
    }
    let name =
        crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    matches!(
        name,
        "ladder"
            | "vine"
            | "scaffolding"
            | "weeping_vines"
            | "weeping_vines_plant"
            | "twisting_vines"
            | "twisting_vines_plant"
            | "cave_vines"
            | "cave_vines_plant"
            | "powder_snow"
    )
}

/// `BlockTags.INSIDE_STEP_SOUND_BLOCKS` (1.20.1).
fn step_state_inside_direct(state: u16) -> bool {
    if state == 0 {
        return false;
    }
    let name =
        crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    matches!(
        name,
        "powder_snow"
            | "sculk_vein"
            | "glow_lichen"
            | "lily_pad"
            | "small_amethyst_bud"
            | "pink_petals"
    )
}

/// `BlockTags.COMBINATION_STEP_SOUND_BLOCKS` (1.20.1) : `#wool_carpets` +
/// `moss_carpet`, `snow`, `nether_sprouts`, `warped_roots`, `crimson_roots`.
fn step_state_combination_direct(state: u16) -> bool {
    if state == 0 {
        return false;
    }
    let name =
        crate::minecraft_data::block_name(crate::world::block::block_of_state(state));
    name.ends_with("_carpet")
        || matches!(
            name,
            "snow" | "nether_sprouts" | "warped_roots" | "crimson_roots"
        )
}

/// `BlockTags.CRYSTAL_SOUND_BLOCKS` (1.20.1).
fn step_state_crystal_direct(state: u16) -> bool {
    if state == 0 {
        return false;
    }
    matches!(
        crate::minecraft_data::block_name(crate::world::block::block_of_state(state)),
        "amethyst_block" | "budding_amethyst"
    )
}

/// Drapeaux de pas/climbabilité précalculés par état (`step_state_*` : 4
/// classifications `block_name` + `matches!` par appel dans le tick de
/// déplacement du joueur, appelées à chaque bloc traversé).
const STEP_FLAG_CLIMBABLE: u8 = 1 << 0;
const STEP_FLAG_INSIDE: u8 = 1 << 1;
const STEP_FLAG_COMBINATION: u8 = 1 << 2;
const STEP_FLAG_CRYSTAL: u8 = 1 << 3;

static STEP_STATE_FLAGS: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

#[inline]
fn step_state_flags(state: u16) -> u8 {
    if let Some(table) = STEP_STATE_FLAGS.get() {
        if let Some(&flags) = table.get(state as usize) {
            return flags;
        }
    }
    let count = crate::world::block::state_count();
    if count == 0 {
        let mut flags = 0u8;
        if step_state_climbable_direct(state) {
            flags |= STEP_FLAG_CLIMBABLE;
        }
        if step_state_inside_direct(state) {
            flags |= STEP_FLAG_INSIDE;
        }
        if step_state_combination_direct(state) {
            flags |= STEP_FLAG_COMBINATION;
        }
        if step_state_crystal_direct(state) {
            flags |= STEP_FLAG_CRYSTAL;
        }
        return flags;
    }
    let table = STEP_STATE_FLAGS.get_or_init(|| {
        (0..count as u16)
            .map(|s| {
                let mut flags = 0u8;
                if step_state_climbable_direct(s) {
                    flags |= STEP_FLAG_CLIMBABLE;
                }
                if step_state_inside_direct(s) {
                    flags |= STEP_FLAG_INSIDE;
                }
                if step_state_combination_direct(s) {
                    flags |= STEP_FLAG_COMBINATION;
                }
                if step_state_crystal_direct(s) {
                    flags |= STEP_FLAG_CRYSTAL;
                }
                flags
            })
            .collect()
    });
    let mut flags = 0u8;
    if step_state_climbable_direct(state) {
        flags |= STEP_FLAG_CLIMBABLE;
    }
    if step_state_inside_direct(state) {
        flags |= STEP_FLAG_INSIDE;
    }
    if step_state_combination_direct(state) {
        flags |= STEP_FLAG_COMBINATION;
    }
    if step_state_crystal_direct(state) {
        flags |= STEP_FLAG_CRYSTAL;
    }
    flags
}

#[inline]
fn step_state_climbable(state: u16) -> bool {
    step_state_flags(state) & STEP_FLAG_CLIMBABLE != 0
}

#[inline]
fn step_state_inside(state: u16) -> bool {
    step_state_flags(state) & STEP_FLAG_INSIDE != 0
}

#[inline]
fn step_state_combination(state: u16) -> bool {
    step_state_flags(state) & STEP_FLAG_COMBINATION != 0
}

#[inline]
fn step_state_crystal(state: u16) -> bool {
    step_state_flags(state) & STEP_FLAG_CRYSTAL != 0
}

/// Table dense `bloc → bool` : `Entity.onClimbable()` (échelle, lianes,
/// échafaudage). `on_climbable` est consulté à chaque saut du joueur ; sans
/// table il refaisait `block_name` + `ends_with`/`contains` par appel.
static BLOCK_CLIMBABLE: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();

fn block_climbable_direct(block: u16) -> bool {
    let name = crate::minecraft_data::block_name(block);
    name.ends_with("ladder")
        || name.contains("vines")
        || name == "vine"
        || name == "scaffolding"
}

#[inline]
fn block_climbable(block: u16) -> bool {
    if let Some(table) = BLOCK_CLIMBABLE.get() {
        if let Some(&v) = table.get(block as usize) {
            return v;
        }
    }
    let count = crate::minecraft_data::block_count();
    if count == 0 {
        return block_climbable_direct(block);
    }
    let table = BLOCK_CLIMBABLE.get_or_init(|| {
        (0..count as u16)
            .map(block_climbable_direct)
            .collect()
    });
    table.get(block as usize).copied().unwrap_or_else(|| block_climbable_direct(block))
}

/// Pose du joueur (`net.minecraft.world.entity.Pose`, 1.20.1).
///
/// `Player.POSES` : `STANDING` 0,6×1,8, `CROUCHING` 0,6×1,5,
/// `SWIMMING`/`FALL_FLYING`/`SPIN_ATTACK` 0,6×0,6. `Player.updatePlayerPose`
/// la recalcule à chaque tick : la pose préférée (vol plané, nage, riptide,
/// accroupi, debout) est remplacée par `CROUCHING` puis `SWIMMING` si elle ne
/// tient pas dans l'espace disponible — c'est ce qui permet de **ramper**
/// (nage visuelle forcée) dans un couloir de 1 bloc, même hors de l'eau.
///
/// Écart documenté : `Pose.SLEEPING` n'est pas posée par la physique (le
/// sommeil est géré par `App::sleep`, qui fige le joueur sans tick de pose).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerPose {
    #[default]
    Standing,
    Crouching,
    Swimming,
    FallFlying,
    SpinAttack,
}

impl PlayerPose {
    /// Hauteur d'AABB (`Player.POSES`).
    #[inline]
    pub fn height(self) -> f32 {
        match self {
            PlayerPose::Standing => PLAYER_HEIGHT,
            PlayerPose::Crouching => PLAYER_HEIGHT_CROUCHING,
            PlayerPose::Swimming | PlayerPose::FallFlying | PlayerPose::SpinAttack => {
                PLAYER_HEIGHT_SWIMMING
            }
        }
    }

    /// `Player.getStandingEyeHeight(Pose, EntityDimensions)`.
    #[inline]
    pub fn eye_height(self) -> f32 {
        match self {
            PlayerPose::Standing => PLAYER_EYE_HEIGHT,
            PlayerPose::Crouching => PLAYER_EYE_HEIGHT_CROUCHING,
            PlayerPose::Swimming | PlayerPose::FallFlying | PlayerPose::SpinAttack => {
                PLAYER_EYE_HEIGHT_SWIMMING
            }
        }
    }

    /// `Entity.hasPose(Pose.SWIMMING)`.
    #[inline]
    pub fn is_swimming_pose(self) -> bool {
        matches!(self, PlayerPose::Swimming)
    }

    /// `Entity.hasPose(Pose.CROUCHING)` (`isCrouching`).
    #[inline]
    pub fn is_crouching(self) -> bool {
        matches!(self, PlayerPose::Crouching)
    }
}

/// État physique du joueur
#[derive(Debug, Clone, Copy)]
pub struct PlayerPhysics {    /// Position des pieds (bas de l'AABB) — position du dernier tick
    pub position: Point3<f32>,
    /// Position des pieds au tick précédent (pour l'interpolation de rendu)
    pub prev_position: Point3<f32>,
    /// `Entity.yRotO` : lacet de la caméra au début du tick, interpolé par
    /// `getViewYRot(partialTick)` / `Camera.setup`.
    pub prev_yaw: f32,
    /// `Entity.xRotO` : tangage de la caméra au début du tick
    /// (`getViewXRot(partialTick)`).
    pub prev_pitch: f32,
    /// Vélocité actuelle (blocs/tick)
    pub velocity: Vector3<f32>,
    /// Au sol ?
    pub on_ground: bool,
    /// En sprint ?
    pub sprinting: bool,
    /// Accroupi ?
    pub sneaking: bool,
    /// Nage (Vanilla `Entity.isSwimming` : sprint + sous l'eau) ?
    pub swimming: bool,
    /// Pose courante (`Player.updatePlayerPose` en fin de tick). Choisit la
    /// hauteur/eye-height et le visuel de nage (ramper = pose `Swimming`).
    pub pose: PlayerPose,
    /// `Player.isAutoSpinAttack()` (riptide) : renseigné par l'app avant le
    /// tick (`app::gameplay::riptide_spin_active`), prioritaire sur accroupi.
    pub auto_spin_attack: bool,
    /// `LivingEntity.swimAmount` : 0 = debout, 1 = nage visuelle. Monte et
    /// descend de 0,09 par tick (`LivingEntity.updateSwimAmount`, l.2854).
    pub swim_amount: f32,
    /// `LivingEntity.swimAmountO` : valeur au tick précédent, pour
    /// `getSwimAmount(partialTick)` (`Mth.lerp`).
    pub prev_swim_amount: f32,
    /// `Entity.isInWater` (pieds **ou** yeux dans l'eau). Lu par
    /// `PlayerRenderer.setupRotations` (`f3 = isInWater() ? -90 - xRot : -90`).
    pub in_water: bool,
    /// `Entity.isEyeInFluid(FluidTags.WATER)` : lu par
    /// `LocalPlayer.waterVisionTime` et `getWaterVision` (Conduit Power).
    pub eye_in_water: bool,
    /// En vol (Vanilla `Abilities.flying`) : créatif (double-tap saut) et
    /// spectateur (permanent). Voir `tick_flying` / `tick_spectator`.
    pub flying: bool,
    /// Caméra du joueur
    pub camera: Camera,
    /// `Entity.fallDistance` (l.179) : distance de chute accumulée depuis le
    /// dernier contact. Accumulée sur les déplacements descendants
    /// (`Entity.checkFallDamage` : `fallDistance -= dy`), **remise à zéro**
    /// par l'eau (l.1208), l'échelle (`handleOnClimbable` l.2172) et
    /// l'atterrissage — les dégâts (`ceil((distance − 3) × mult)`) sont
    /// appliqués par `app::gameplay::update_environment`.
    pub fall_distance: f32,
    /// `LivingEntity.lastClimbablePos` (l.220) : dernière position d'un bloc
    /// grimpable occupée par les pieds, utilisée par
    /// `FallLocation.getCurrentFallLocation` pour les messages de mort ; non
    /// persisté, effacé à l'atterrissage (`LivingEntity.checkFallDamage`).
    pub last_climbable_pos: Option<(i32, i32, i32)>,
    /// `LivingEntity.isFallFlying()` (`getSharedFlag(7)`) : vol en élytre.
    pub fall_flying: bool,
    /// `LivingEntity.fallFlyTicks` (l.218) : ticks consécutifs de vol plané,
    /// remis à zéro dès que le drapeau retombe.
    pub fall_fly_ticks: i32,
    /// `Entity.flyDist` (l.178) : distance de déplacement ×0,6 accumulée par
    /// `Entity.move`. Champ Vanilla distinct de `fallFlyTicks` ; il n'est pas
    /// propre à l'élytre (les poules/perroquets l'utilisent pour battre des
    /// ailes) et n'est pas persisté en NBT.
    pub fly_dist: f32,
    /// `ElytraItem.isFlyEnabled` sur la pièce de **torse** : condition
    /// d'entretien du drapeau dans `LivingEntity.updateFallFlying` et de
    /// `Player.tryToStartFallFlying`. Renseigné par `app::gameplay` avant le
    /// tick (la physique ne lit pas l'inventaire).
    pub elytra_fly_enabled: bool,
    /// `PowderSnowBlock.canEntityWalkOnPowderSnow` pour le joueur : bottes en
    /// cuir aux pieds (`EquipmentSlot.FEET`), renseigné par `app::gameplay`
    /// avant le tick, comme `elytra_fly_enabled`.
    pub wear_leather_boots: bool,
    /// Niveau de Depth Strider des bottes (`EnchantmentHelper.getDepthStrider`,
    /// borné à 3 dans `LivingEntity.travel`), renseigné par `app::gameplay`
    /// avant le tick (la physique ne lit pas l'inventaire).
    pub depth_strider: i32,
    /// Niveau de Swift Sneak des jambières (`EnchantmentHelper.
    /// getSneakingSpeedBonus` : `0.15 × niveau` ajouté au facteur accroupi
    /// `0.3`), renseigné par `app::gameplay` avant le tick.
    pub swift_sneak: i32,
    /// Niveau de Soul Speed des bottes (`EnchantmentHelper.getEnchantmentLevel`),
    /// renseigné par `app::gameplay` avant le tick.
    pub soul_speed: i32,
    /// `Attributes.KNOCKBACK_RESISTANCE` du joueur (`LivingEntity.knockback` :
    /// `force *= 1 − résistance`) : somme des pièces netherite (0,1 chacune),
    /// renseignée par `app::gameplay` avant le tick.
    pub knockback_resistance: f32,
    /// Sortie du tick : `tryAddSoulSpeed` actif (bloc d'âme sous les pieds,
    /// niveau > 0, ni vol ni vol plané, bloc des pieds non aérien). Lu par
    /// `app::gameplay` pour l'usure des bottes (4 %) et les particules/son.
    pub soul_speed_active: bool,
    /// `MobEffects.LEVITATION` actif : interdit démarrage et entretien du vol
    /// (`Player.tryToStartFallFlying`, `LivingEntity.updateFallFlying`).
    pub levitation: bool,
    /// Niveau (`amplifier + 1`) de Lévitation, 0 si absent : poussée verticale
    /// `0.05 × niveau` dans `LivingEntity.travel`.
    pub levitation_level: i32,
    /// `MobEffects.SLOW_FALLING` actif : `d0 = 0.01` (au lieu de 0.08) dans la
    /// branche de vol et la gravité au sol/air.
    pub slow_falling: bool,
    /// `MobEffects.DOLPHINS_GRACE` actif : traînée horizontale dans l'eau
    /// fixée à `0.96` (`LivingEntity.travel`).
    pub dolphins_grace: bool,
    /// Sortie du tick : `hurtAndBreak(1)` de l'élytre dû à
    /// `updateFallFlying` (`i % 10 == 0 && (i / 10) % 2 == 0`, soit 1 point
    /// tous les 20 ticks = 1 par seconde). Consommé par `app::gameplay`.
    pub elytra_wear: bool,
    /// Sortie du tick : `true` au tick où `LivingEntity.updateFallFlying`
    /// émet `GameEvent.ELYTRA_GLIDE` (`i = fallFlyTicks + 1`, `i % 10 == 0`).
    /// Consommé par `app::gameplay` pour émettre la vibration.
    pub elytra_glide_event: bool,
    /// Sortie du tick : dégâts `flyIntoWall` calculés par la branche de vol
    /// (`(d3 − d11) × 10 − 3`, si > 0 et collision horizontale). Consommé par
    /// `app::gameplay`.
    pub fly_into_wall_damage: f32,
    /// `LocalPlayer.aiStep` : une utilisation d'item en cours
    /// (`isUsingItem()`, bouclier/arc/nourriture…) réduit les impulsions
    /// d'entrée à 20 % (`input.leftImpulse *= 0.2F`).
    pub using_item: bool,
    /// `Player.takeXpDelay` : délai de 2 ticks entre deux ramassages d'orbe
    /// (`ExperienceOrb.playerTouch` le pose à 2, `Player.tick` le décrémente).
    pub take_xp_delay: i32,
    /// Multiplicateur Speed/Slowness du tick (`movement_multiplier`), appliqué
    /// à la marche/sprint — 1,0 sans effet. Rempli par `update_physics`.
    pub movement_multiplier: f32,
    /// Impulsion de saut du tick (`jump_velocity`), 0,42 sans Jump Boost.
    pub jump_power: f32,
    /// Lacet du **corps** lissé (degrés, convention Rust 0 = +X) : la tête
    /// rattrape la caméra, le corps suit avec un léger retard (pas de snap).
    pub body_yaw: f32,
    /// Lacet du corps au tick précédent (interpolation de rendu).
    pub prev_body_yaw: f32,
    /// Lissage 0..1 du saut/chute (`airborne`) et sa valeur précédente.
    pub airborne: f32,
    pub prev_airborne: f32,
    /// Ticks restants du coup (`LivingEntity.attackAnim`), 0 = repos.
    pub swing_ticks: i32,
    /// Ticks de coup au tick précédent (interpolation de rendu).
    pub prev_swing_ticks: i32,
    /// `LocalPlayer.xBob` : pitch lissé (`+= (getXRot − xBob) × 0,5`), décalage
    /// de rotation de la main en 1ʳᵉ personne (`renderHandsWithItems`).
    pub x_bob: f32,
    /// `LocalPlayer.xBobO` (tick précédent, interpolation de rendu).
    pub prev_x_bob: f32,
    /// `LocalPlayer.yBob` : lacet caméra lissé (même formule).
    pub y_bob: f32,
    /// `LocalPlayer.yBobO`.
    pub prev_y_bob: f32,
    /// `Player.attackStrengthTicker` : ticks écoulés depuis le dernier coup.
    /// Incrémenté à chaque tick, remis à zéro par `reset_attack_strength_ticker`
    /// (`Player.attack`, coup dans le vide, fin de minage).
    pub attack_strength_ticker: i32,
    /// `Entity.walkDist` : distance horizontale parcourue ×0,6 (`Entity.move`),
    /// base de la phase du bobbing caméra (`GameRenderer.bobView`).
    pub walk_dist: f32,
    /// `Entity.walkDistO` : valeur au tick précédent (`Entity.baseTick`).
    pub prev_walk_dist: f32,
    /// `Player.bob` : amplitude lissée du bobbing caméra (0..0,1).
    pub bob: f32,
    /// `Player.oBob` : valeur au tick précédent (`Player.aiStep`).
    pub prev_bob: f32,
    /// `Camera.eyeHeight` (1.20.1) : hauteur des yeux **lissée** par
    /// `Camera.tick()` (`eyeHeight += (entity.getEyeHeight() − eyeHeight) × 0,5`).
    /// La caméra ne lit pas directement `Pose.eye_height` : un accroupissement
    /// ou une nage ferait sauter la vue de 0,35 bloc en un tick.
    pub camera_eye_height: f32,
    /// `Camera.eyeHeightOld` : valeur au tick précédent, interpolée avec
    /// `Camera.eyeHeight` par `Camera.setup(partialTick)`.
    pub prev_camera_eye_height: f32,
    /// `LocalPlayer.spinningEffectIntensity` : intensité du warp nausée /
    /// portail, 0 = aucun effet (`handleNetherPortalClient`).
    pub spinning_effect_intensity: f32,
    /// `LocalPlayer.oSpinningEffectIntensity` : valeur du tick précédent,
    /// interpolée au rendu (`Mth.lerp(partialTick, o, courant)`).
    pub o_spinning_effect_intensity: f32,
    /// Compteur `GameRenderer.tick` (incrémenté à chaque tick client), phase
    /// du warp de projection.
    pub render_tick: i32,
    /// `LivingEntity.hurtTime` : ticks de coup restants (0 = intact).
    pub hurt_time: i32,
    /// `LivingEntity.hurtDuration` : durée du coup (10 ticks).
    pub hurt_duration: i32,
    /// `LivingEntity.getHurtDir` : direction du coup (toujours 0 pour le
    /// joueur, `LivingEntity.getHurtDir` n'étant pas surchargé).
    pub hurt_dir: f32,
    /// Dernier compteur `PlayerHealth.hurt_events` consommé par
    /// [`PlayerPhysics::sync_hurt`] (évite de rejouer le tilt).
    pub last_hurt_event: u64,
    /// `Gui.lastHealth` : PV entiers du dernier tick (`renderPlayerHealth`).
    pub hud_last_health: i32,
    /// `Gui.displayHealth` : PV affichés, figés pendant 1 s après un coup.
    pub hud_display_health: i32,
    /// `Gui.healthBlinkTime` : tick de fin du clignotement des cœurs.
    pub hud_health_blink_time: i64,
    /// `Gui.lastHealthTime` : tick du dernier changement de PV affiché.
    pub hud_last_health_tick: i64,
    /// `Gui` initialise `lastHealthTime = 0` mais compare `Util.getMillis()`
    /// (époque Unix) : le premier rendu force donc `displayHealth = health`.
    pub hud_health_init: bool,
    /// Monture courante (`Player.getVehicle`, id local) : `None` = à pied.
    /// Pendant la monte, `tick` ne déplace pas le joueur (c'est la monture qui
    /// le positionne via `Entity.positionRider`).
    pub riding: Option<VehicleRef>,
    /// `LocalPlayer.jumpRidingTicks` (`LocalPlayer.java:126`).
    pub jump_riding_ticks: i32,
    /// `LocalPlayer.jumpRidingScale` (`LocalPlayer.java:127`).
    pub jump_riding_scale: f32,
    /// `AbstractHorse.playerJumpPendingScale` demandé au tick (consommé par
    /// l'app qui exécute le saut sur le mob).
    pub pending_horse_jump: Option<f32>,
    /// Dernières entrées du tick (`LocalPlayer.input`), lues par la monture
    /// (bateau : `rideTick`, cheval : `getRiddenInput`).
    pub last_input: PlayerInput,
    /// `Entity.stuckSpeedMultiplier` : facteur `makeStuckInBlock` posé par
    /// `SweetBerryBushBlock`/`PowderSnowBlock.entityInside` en fin de tick et
    /// consommé au déplacement du tick suivant (`Entity.move`), puis remis à
    /// zéro. Le créatif en vol (`abilities.flying`) l'ignore
    /// (`Player.makeStuckInBlock`).
    pub stuck_speed_multiplier: Vector3<f32>,
    /// `Entity.moveDist` : distance 3D parcourue ×0,6 (`Entity.move`), avec la
    /// composante Y annulée hors bloc grimpable ; base de `nextStep`.
    pub move_dist: f32,
    /// `Entity.nextStep` : seuil du prochain bruit de pas
    /// (`(int)moveDist + 1`, initial 1,0).
    pub next_step: f32,
    /// `Entity.crystalSoundIntensity` (tintement d'améthyste, 0..1).
    pub crystal_sound_intensity: f32,
    /// `Entity.lastCrystalSoundPlayTick` (`tickCount` du dernier tintement).
    pub last_crystal_sound_tick: i64,
    /// `LivingEntity.lastPos` (`BlockPos` des pieds au tick précédent, non
    /// persisté) : un changement déclenche `onChangedBlock` (Frost Walker côté
    /// app, `LivingEntity.java:384-387`).
    pub last_block_pos: Option<(i32, i32, i32)>,
    /// Pas en attente de lecture par l'app (consommé par
    /// [`PlayerPhysics::take_pending_step`]).
    pub pending_step: Option<StepTrigger>,
}

/// `Entity.moveRelative` : ajoute `input × amount` à la vitesse horizontale ;
/// l'entrée n'est normalisée que si sa longueur dépasse 1 (45° strafe Vanilla).
fn move_relative(velocity: &mut Vector3<f32>, input: Vector3<f32>, amount: f32) {
    let len2 = input.x * input.x + input.y * input.y + input.z * input.z;
    if len2 < 1.0e-7 {
        return;
    }
    let v = if len2 > 1.0 {
        input / len2.sqrt()
    } else {
        input
    };
    velocity.x += v.x * amount;
    velocity.z += v.z * amount;
}

impl PlayerPhysics {
    /// `EntityCollisionContext.of(player)` pour les formes dépendantes de
    /// l'entité (`PowderSnowBlock.getCollisionShape`) : distance de chute,
    /// bottes en cuir (`canEntityWalkOnPowderSnow`), accroupi (`isDescending`)
    /// et bas de l'AABB.
    fn collision_context(&self) -> EntityCollisionContext {
        EntityCollisionContext {
            fall_distance: self.fall_distance,
            walk_on_powder_snow: self.wear_leather_boots,
            descending: self.sneaking,
            entity_bottom: self.position.y,
        }
    }

    pub fn new(spawn_pos: Point3<f32>) -> Self {
        Self {
            position: spawn_pos,
            prev_position: spawn_pos,
            prev_yaw: 0.0,
            prev_pitch: 0.0,
            velocity: Vector3::new(0.0, 0.0, 0.0),
            using_item: false,
            on_ground: false,
            sprinting: false,
            sneaking: false,
            swimming: false,
            pose: PlayerPose::Standing,
            auto_spin_attack: false,
            swim_amount: 0.0,
            prev_swim_amount: 0.0,
            in_water: false,
            eye_in_water: false,
            flying: false,
            camera: Camera::new(CameraSettings::default()),
            fall_distance: 0.0,
            last_climbable_pos: None,
            fall_flying: false,
            fall_fly_ticks: 0,
            fly_dist: 0.0,
            elytra_fly_enabled: false,
            wear_leather_boots: false,
            depth_strider: 0,
            swift_sneak: 0,
            soul_speed: 0,
            knockback_resistance: 0.0,
            soul_speed_active: false,
            levitation: false,
            levitation_level: 0,
            slow_falling: false,
            dolphins_grace: false,
            elytra_wear: false,
            elytra_glide_event: false,
            fly_into_wall_damage: 0.0,
            take_xp_delay: 0,
            movement_multiplier: 1.0,
            jump_power: JUMP_VELOCITY,
            body_yaw: 0.0,
            prev_body_yaw: 0.0,
            airborne: 0.0,
            prev_airborne: 0.0,
            swing_ticks: 0,
            prev_swing_ticks: 0,
            x_bob: 0.0,
            prev_x_bob: 0.0,
            y_bob: 0.0,
            prev_y_bob: 0.0,
            attack_strength_ticker: 0,
            walk_dist: 0.0,
            prev_walk_dist: 0.0,
            bob: 0.0,
            prev_bob: 0.0,
            camera_eye_height: PLAYER_EYE_HEIGHT,
            prev_camera_eye_height: PLAYER_EYE_HEIGHT,
            spinning_effect_intensity: 0.0,
            o_spinning_effect_intensity: 0.0,
            render_tick: 0,
            hurt_time: 0,
            hurt_duration: HURT_DURATION_TICKS,
            hurt_dir: 0.0,
            last_hurt_event: 0,
            hud_last_health: 0,
            hud_display_health: 0,
            hud_health_blink_time: 0,
            hud_last_health_tick: 0,
            hud_health_init: false,
            riding: None,
            jump_riding_ticks: 0,
            jump_riding_scale: 0.0,
            pending_horse_jump: None,
            last_input: PlayerInput::default(),
            stuck_speed_multiplier: Vector3::new(0.0, 0.0, 0.0),
            move_dist: 0.0,
            next_step: 1.0,
            crystal_sound_intensity: 0.0,
            last_crystal_sound_tick: 0,
            last_block_pos: None,
            pending_step: None,
        }
    }

    /// Position des pieds interpolée pour le rendu (alpha ∈ [0,1] = fraction de tick)
    pub fn render_position(&self, alpha: f32) -> Point3<f32> {
        let a = alpha.clamp(0.0, 1.0);
        // Téléportation / changement de dimension : `Entity.setOldPosAndRot`
        // recale `xo/yo/zo` côté Vanilla. Si un chemin a oublié le recalage,
        // ne jamais balayer le monde sur une frame.
        let dx = self.position.x - self.prev_position.x;
        let dy = self.position.y - self.prev_position.y;
        let dz = self.position.z - self.prev_position.z;
        if dx * dx + dy * dy + dz * dz
            > crate::physics::RENDER_TELEPORT_SNAP_DISTANCE
                * crate::physics::RENDER_TELEPORT_SNAP_DISTANCE
        {
            return self.position;
        }
        if a >= 1.0 {
            return self.position;
        }
        Point3::new(
            self.prev_position.x + (self.position.x - self.prev_position.x) * a,
            self.prev_position.y + (self.position.y - self.prev_position.y) * a,
            self.prev_position.z + (self.position.z - self.prev_position.z) * a,
        )
    }

    /// `Player.getStandingEyeHeight(Pose, EntityDimensions)` : 1.62 debout,
    /// 1.27 accroupi, 0.4 nage/elytra/riptide.
    pub fn eye_height(&self) -> f32 {
        self.pose.eye_height()
    }

    /// `Player.getDimensions(Pose).height` : 1.8 debout, 1.5 accroupi,
    /// 0.6 nage/elytra/riptide (y compris rampement forcé). La largeur reste
    /// 0.6.
    pub fn player_height(&self) -> f32 {
        self.pose.height()
    }

    /// `Entity.isVisuallySwimming()` / `LivingEntity.isVisuallySwimming()` :
    /// pose `SWIMMING` (nage en eau ou rampement sous un plafond bas), ou pose
    /// `FALL_FLYING` alors que le drapeau de vol plané est retombé.
    #[inline]
    pub fn is_visually_swimming(&self) -> bool {
        self.pose.is_swimming_pose()
            || (!self.fall_flying && matches!(self.pose, PlayerPose::FallFlying))
    }

    /// `Entity.isVisuallyCrawling()` : nage visuelle hors de l'eau.
    #[inline]
    pub fn is_visually_crawling(&self) -> bool {
        self.is_visually_swimming() && !self.in_water
    }

    /// `Player.isCrouching()` (`hasPose(Pose.CROUCHING)`).
    #[inline]
    pub fn is_crouching(&self) -> bool {
        self.pose.is_crouching()
    }

    /// `Entity.canEnterPose(Pose)` : `level.noCollision(this,
    /// getBoundingBoxForPose(pose).deflate(1.0E-7D))`. Le joueur n'étant pas
    /// une entité du monde, seules les boîtes de collision des blocs sont
    /// testées (pas de collision entité-à-entité dans ce moteur).
    pub fn can_enter_pose(&self, world: &World, pose: PlayerPose) -> bool {
        let aabb = Aabb::new(self.position, PLAYER_WIDTH, pose.height());
        const D: f32 = 1.0e-7;
        let deflated = Aabb {
            min: Point3::new(aabb.min.x + D, aabb.min.y + D, aabb.min.z + D),
            max: Point3::new(aabb.max.x - D, aabb.max.y - D, aabb.max.z - D),
        };
        !check_aabb_collision(world, &deflated)
    }

    /// `Player.updatePlayerPose` (1.20.1, l.354-382) : recalcule la pose en
    /// fin de tick d'après l'espace disponible autour de la position courante.
    pub fn update_player_pose(&mut self, world: &World) {
        if !self.can_enter_pose(world, PlayerPose::Swimming) {
            return;
        }
        let preferred = if self.fall_flying {
            PlayerPose::FallFlying
        } else if self.swimming {
            PlayerPose::Swimming
        } else if self.auto_spin_attack {
            PlayerPose::SpinAttack
        } else if self.sneaking && !self.flying {
            PlayerPose::Crouching
        } else {
            PlayerPose::Standing
        };
        let pose = if self.riding.is_none() && !self.can_enter_pose(world, preferred) {
            if self.can_enter_pose(world, PlayerPose::Crouching) {
                PlayerPose::Crouching
            } else {
                PlayerPose::Swimming
            }
        } else {
            preferred
        };
        self.pose = pose;
    }

    /// Position des yeux interpolée (caméra) : `Camera.setup` (1.20.1) —
    /// position des pieds interpolée (`Mth.lerp(partialTick, yo, getY())`) +
    /// hauteur des yeux **lissée** interpolée (`Mth.lerp(partialTick,
    /// eyeHeightOld, eyeHeight)`). Utiliser `eye_position()` pour la hauteur
    /// instantanée de la pose (`Entity.getEyeY`).
    pub fn render_eye_position(&self, alpha: f32) -> Point3<f32> {
        let p = self.render_position(alpha);
        let a = alpha.clamp(0.0, 1.0);
        let eye = self.prev_camera_eye_height
            + (self.camera_eye_height - self.prev_camera_eye_height) * a;
        Point3::new(p.x, p.y + eye, p.z)
    }

    /// `Entity.getViewYRot(partialTick)` : `Mth.lerp(partialTick, yRotO,
    /// getYRot())`. Vanilla ajuste `yRotO` de ±360° pour rester à moins de
    /// 180° du lacet courant (LivingEntity.tick) ; `wrap_deg` reproduit ce
    /// choix sans accumuler le lacet de la caméra.
    pub fn render_view_yaw(&self, partial: f32) -> f32 {
        let a = partial.clamp(0.0, 1.0);
        if a >= 1.0 {
            return self.camera.yaw;
        }
        self.prev_yaw + wrap_deg(self.camera.yaw - self.prev_yaw) * a
    }

    /// `Entity.getViewXRot(partialTick)` : `Mth.lerp(partialTick, xRotO,
    /// getXRot())` (pas de bornage : le tangage est déjà dans −90..90).
    pub fn render_view_pitch(&self, partial: f32) -> f32 {
        let a = partial.clamp(0.0, 1.0);
        self.prev_pitch + (self.camera.pitch - self.prev_pitch) * a
    }

    /// `Entity.setOldPosAndRot` : téléportation / changement de monde. Recale
    /// **tous** les états d'interpolation sur l'état courant pour qu'aucune
    /// frame ne balaie l'écart (Vanilla réinitialise `xo/yo/zo`, `yRotO`,
    /// `xRotO` et les compteurs de rendu associés).
    pub fn snap_render_state(&mut self) {
        self.prev_position = self.position;
        self.prev_yaw = self.camera.yaw;
        self.prev_pitch = self.camera.pitch;
        self.prev_body_yaw = self.body_yaw;
        self.prev_airborne = self.airborne;
        self.prev_swim_amount = self.swim_amount;
        self.prev_swing_ticks = self.swing_ticks;
        self.prev_walk_dist = self.walk_dist;
        self.prev_bob = self.bob;
        self.prev_x_bob = self.x_bob;
        self.prev_y_bob = self.y_bob;
        self.o_spinning_effect_intensity = self.spinning_effect_intensity;
        // `Camera.setup` après téléportation : la hauteur lissée repart de la
        // pose courante pour ne pas balayer l'écart.
        let eye = self.eye_height();
        self.camera_eye_height = eye;
        self.prev_camera_eye_height = eye;
    }

    /// Position des yeux (tick courant, pour le raycast)
    pub fn eye_position(&self) -> Point3<f32> {
        Point3::new(self.position.x, self.position.y + self.eye_height(), self.position.z)
    }

    /// Déclenche l'animation de coup (`Player.swing`, durée 6 ticks). Appelé
    /// au clic gauche, qu'un mob soit touché ou non.
    pub fn start_swing(&mut self) {
        self.prev_swing_ticks = SWING_DURATION_TICKS;
        self.swing_ticks = SWING_DURATION_TICKS;
    }

    /// `Player.swing(InteractionHand)` (l. 1649-1669) : relance la swing si
    /// aucune animation n'est en cours ou si elle a dépassé la moitié
    /// (`swingTime >= getCurrentSwingDuration() / 2`). Notre compteur
    /// `swing_ticks` décroît de 6 à 0 : la moitié écoulée correspond à
    /// `swing_ticks <= SWING_DURATION_TICKS / 2`.
    pub fn swing(&mut self) {
        if self.swing_ticks <= 0 || self.swing_ticks <= SWING_DURATION_TICKS / 2 {
            self.start_swing();
        }
    }

    /// `Player.getCurrentItemAttackStrengthDelay` : `1,0 / ATTACK_SPEED × 20`
    /// ticks entre deux coups à pleine puissance (`attack_speed` = base 4,0 +
    /// modificateur de l'item en main).
    pub fn current_item_attack_strength_delay(attack_speed: f32) -> f32 {
        if attack_speed <= 0.0 {
            return f32::INFINITY;
        }
        20.0 / attack_speed
    }

    /// `Player.getAttackStrengthScale(partialTick)` :
    /// `clamp((attackStrengthTicker + partial) / delay, 0, 1)`.
    pub fn get_attack_strength_scale(&self, partial: f32, attack_speed: f32) -> f32 {
        let delay = Self::current_item_attack_strength_delay(attack_speed);
        ((self.attack_strength_ticker as f32 + partial) / delay).clamp(0.0, 1.0)
    }

    /// `Player.resetAttackStrengthTicker` : le coup (ou le clic dans le vide)
    /// relance le temps de recharge.
    pub fn reset_attack_strength_ticker(&mut self) {
        self.attack_strength_ticker = 0;
    }

    /// Lacet du corps interpolé pour le rendu (degrés, plus court chemin).
    pub fn render_body_yaw(&self, partial: f32) -> f32 {
        let a = partial.clamp(0.0, 1.0);
        self.prev_body_yaw + wrap_deg(self.body_yaw - self.prev_body_yaw) * a
    }

    /// Lissage « en l'air » interpolé pour le rendu.
    pub fn render_airborne(&self, partial: f32) -> f32 {
        let a = partial.clamp(0.0, 1.0);
        self.prev_airborne + (self.airborne - self.prev_airborne) * a
    }

    /// `LivingEntity.getSwimAmount(partialTick)` : interpolation linéaire
    /// `Mth.lerp(partialTick, swimAmountO, swimAmount)`.
    pub fn render_swim_amount(&self, partial: f32) -> f32 {
        let a = partial.clamp(0.0, 1.0);
        self.prev_swim_amount + (self.swim_amount - self.prev_swim_amount) * a
    }

    /// Progression du coup interpolée (0 = repos, 1 = fin du coup) : la courbe
    /// de pose (`sin(π f)`) est appliquée côté rendu.
    pub fn render_attack(&self, partial: f32) -> f32 {
        if self.swing_ticks <= 0 && self.prev_swing_ticks <= 0 {
            return 0.0;
        }
        let a = partial.clamp(0.0, 1.0);
        let prev = swing_progress(self.prev_swing_ticks);
        let cur = swing_progress(self.swing_ticks);
        prev + (cur - prev) * a
    }

    /// `Mth.lerp(partialTick, xBobO, xBob)` (`LocalPlayer.xBob`).
    pub fn render_x_bob(&self, partial: f32) -> f32 {
        self.prev_x_bob + (self.x_bob - self.prev_x_bob) * partial.clamp(0.0, 1.0)
    }

    /// `Mth.lerp(partialTick, yBobO, yBob)` (`LocalPlayer.yBob`). Stocké dans
    /// la convention de lacet Rust (0 = +X) ; seul le delta avec la caméra
    /// importe pour la rotation de la main.
    pub fn render_y_bob(&self, partial: f32) -> f32 {
        self.prev_y_bob + (self.y_bob - self.prev_y_bob) * partial.clamp(0.0, 1.0)
    }

    /// `LivingEntityRenderer.getOverlayProgress` (teinte rouge du coup) :
    /// `(hurtTime − partialTick) / hurtDuration`, borné à 0 quand le coup est
    /// terminé.
    pub fn render_hurt(&self, partial: f32) -> f32 {
        if self.hurt_duration <= 0 {
            return 0.0;
        }
        ((self.hurt_time as f32 - partial) / self.hurt_duration as f32).clamp(0.0, 1.0)
    }

    /// Réveille le tilt de dégâts (`LivingEntity.hurt` : `hurtDuration = 10`,
    /// `hurtTime = hurtDuration`). La direction reste 0 pour le joueur.
    pub fn trigger_hurt(&mut self) {
        self.hurt_duration = HURT_DURATION_TICKS;
        self.hurt_time = self.hurt_duration;
        self.hurt_dir = 0.0;
    }

    /// Synchronise `hurtTime` avec les dégâts réellement encaissés par
    /// `PlayerHealth` (compteur monotone `hurt_events`, incrémenté par
    /// `apply_damage_inner`). Appelé une fois par tick après les dégâts.
    pub fn sync_hurt(&mut self, hurt_events: u64) {
        if hurt_events != self.last_hurt_event {
            self.last_hurt_event = hurt_events;
            self.trigger_hurt();
        }
    }

    /// Réinitialise l'état d'affichage des cœurs (`Gui.lastHealth` /
    /// `displayHealth` / `healthBlinkTime`) — nouvelle entité au respawn.
    pub fn reset_heart_display(&mut self) {
        self.hud_last_health = 0;
        self.hud_display_health = 0;
        self.hud_health_blink_time = 0;
        self.hud_last_health_tick = 0;
        self.hud_health_init = false;
    }

    /// `Gui.renderPlayerHealth` : renvoie `(displayHealth, healthBlink)`.
    ///
    /// `tick` est le `tickCount` client (20 Hz) ; le délai de 1000 ms de
    /// Vanilla vaut donc 20 ticks. Le clignotement est calculé **avant** la
    /// mise à jour des compteurs, comme dans le Java (le coup qui vient d'être
    /// encaissé ne clignote qu'aux frames suivantes).
    pub fn update_heart_display(
        &mut self,
        health: i32,
        invulnerable: i32,
        tick: i64,
    ) -> (i32, bool) {
        let blink = self.hud_health_blink_time > tick
            && (self.hud_health_blink_time - tick) / 3 % 2 == 1;
        if !self.hud_health_init {
            self.hud_health_init = true;
            self.hud_last_health = health;
            self.hud_display_health = health;
            self.hud_last_health_tick = tick;
            return (self.hud_display_health, blink);
        }
        if health < self.hud_last_health && invulnerable > 0 {
            self.hud_last_health_tick = tick;
            self.hud_health_blink_time = tick + 20;
        } else if health > self.hud_last_health && invulnerable > 0 {
            self.hud_last_health_tick = tick;
            self.hud_health_blink_time = tick + 10;
        }
        if tick - self.hud_last_health_tick > 20 {
            self.hud_last_health = health;
            self.hud_display_health = health;
            self.hud_last_health_tick = tick;
        }
        self.hud_last_health = health;
        (self.hud_display_health, blink)
    }

    /// Composantes `GameRenderer.bobView` pour le `partialTick` courant
    /// (`walkDist`/`walkDistO` + `bob`/`oBob`).
    pub fn render_walk_bob(&self, partial: f32) -> WalkBob {
        walk_bob(
            self.walk_dist,
            self.prev_walk_dist,
            self.bob,
            self.prev_bob,
            partial,
        )
    }

    /// `LocalPlayer.handleNetherPortalClient` : avance l'intensité du warp
    /// nausée / portail d'un tick. `confusion_duration` est la durée restante
    /// de `MobEffects.CONFUSION` (`None` si absente ; `-1` = infinie).
    pub fn update_spinning_effect(&mut self, inside_portal: bool, confusion_duration: Option<i32>) {
        self.spinning_effect_intensity = next_spinning_effect_intensity(
            self.spinning_effect_intensity,
            inside_portal,
            confusion_duration,
        );
    }

    /// `Mth.lerp(partialTick, oSpinningEffectIntensity, spinningEffectIntensity)`.
    pub fn render_spinning_intensity(&self, partial: f32) -> f32 {
        let a = partial.clamp(0.0, 1.0);
        self.o_spinning_effect_intensity
            + (self.spinning_effect_intensity - self.o_spinning_effect_intensity) * a
    }

    /// `LocalPlayer.removeEffectNoUpdate(CONFUSION)` : remise à zéro immédiate
    /// (mort, lait, `/effect clear`).
    pub fn reset_spinning_effect(&mut self) {
        self.o_spinning_effect_intensity = 0.0;
        self.spinning_effect_intensity = 0.0;
    }

    /// Angle Z du tilt de dégâts (`GameRenderer.bobHurt`, branche vivante),
    /// `None` quand `hurtTime − partialTick < 0`.
    pub fn render_hurt_tilt(&self, partial: f32, strength: f32) -> Option<f32> {
        hurt_tilt_degrees(self.hurt_time, self.hurt_duration, self.hurt_dir, partial, strength)
    }

    /// Consomme le déclenchement de pas en attente (un par tick au plus).
    pub fn take_pending_step(&mut self) -> Option<StepTrigger> {
        self.pending_step.take()
    }

    /// `Entity.walkingStepSound` / `Player.playStepSound` pour le joueur :
    /// remplit les sons du déclenchement `trigger` pour l'état `state` au
    /// bloc `pos` (position grille). Retourne vrai si un tintement d'améthyste
    /// a été ajouté (sans effet sur la valeur de retour de Vanilla).
    fn push_player_step_sound(
        &mut self,
        world: &World,
        pos: (i32, i32, i32),
        state: u16,
        trigger: &mut StepTrigger,
    ) {
        // `Entity.walkingStepSound` : `playStepSound` puis tintement améthyste
        // si `state` est dans `#crystal_sound_blocks` et délai ≥ 20 ticks.
        // `Player.playStepSound` : dans l'eau → nage + pas étouffé ; sinon
        // bloc primaire (au-dessus si `INSIDE_STEP_SOUND_BLOCKS` ou
        // `COMBINATION_STEP_SOUND_BLOCKS`) et combinaison éventuelle.
        let block_id = crate::world::block::block_of_state(state);
        if self.in_water {
            let speed = self.velocity;
            let f1 = (speed.x * speed.x * 0.2 + speed.y * speed.y + speed.z * speed.z * 0.2)
                .max(0.0)
                .sqrt();
            let vol = (f1 * 0.35).min(1.0);
            trigger.push_sound(StepSoundCue::Swim { volume_scale: vol });
            // `playMuffledStepSound` : volume 0.05 (pas 0.15 → ×1/3), pitch ×0.8.
            trigger.push_sound(StepSoundCue::Block {
                block_id,
                volume_scale: 1.0 / 3.0,
                pitch_scale: 0.8,
            });
        } else {
            let above_pos = (pos.0, pos.1 + 1, pos.2);
            let above = world.get_state_world(above_pos.0, above_pos.1, above_pos.2);
            let primary_pos = if step_state_inside(above) || step_state_combination(above) {
                above_pos
            } else {
                pos
            };
            let primary_state = if primary_pos == pos {
                state
            } else {
                above
            };
            if primary_pos != pos && step_state_combination(primary_state) {
                // `playCombinationStepSounds(above, original)` : son normal du
                // bloc du dessus puis son étouffé du bloc d'origine.
                trigger.push_sound(StepSoundCue::Block {
                    block_id: crate::world::block::block_of_state(primary_state),
                    volume_scale: 1.0,
                    pitch_scale: 1.0,
                });
                trigger.push_sound(StepSoundCue::Block {
                    block_id,
                    volume_scale: 1.0 / 3.0,
                    pitch_scale: 0.8,
                });
            } else {
                trigger.push_sound(StepSoundCue::Block {
                    block_id: crate::world::block::block_of_state(primary_state),
                    volume_scale: 1.0,
                    pitch_scale: 1.0,
                });
            }
        }
        // `shouldPlayAmethystStepSound` + `playAmethystStepSound`.
        let tick = self.render_tick as i64;
        if step_state_crystal(state) && tick >= self.last_crystal_sound_tick + 20 {
            let elapsed = (tick - self.last_crystal_sound_tick).max(0) as f64;
            self.crystal_sound_intensity *= (0.997f64).powf(elapsed) as f32;
            self.crystal_sound_intensity =
                (self.crystal_sound_intensity + 0.07).min(1.0);
            self.last_crystal_sound_tick = tick;
            trigger.push_sound(StepSoundCue::AmethystChime {
                intensity: self.crystal_sound_intensity,
            });
        }
    }

    /// `Entity.vibrationAndSoundEffectsFromBlock` + branche `Entity.move` pour
    /// le joueur : met à jour `moveDist`/`nextStep` et produit un
    /// [`StepTrigger`] quand `moveDist > nextStep`.
    ///
    /// `disp` est le déplacement réellement effectué ce tick (après collision),
    /// `move_intent_y` la composante Y du déplacement demandé avant collision
    /// (pour la condition `isCrouching && movement.y == 0`).
    fn record_movement_step(
        &mut self,
        world: &World,
        disp: Vector3<f32>,
        move_intent_y: f32,
    ) {
        // `Player.getMovementEmission` : NONE si vol (abilities.flying) ou
        // accroupi au sol → ni walkDist/moveDist, ni sons/événements.
        if self.flying || (self.on_ground && self.sneaking) {
            return;
        }
        let bx = self.position.x.floor() as i32;
        let bz = self.position.z.floor() as i32;
        // `getOnPos()` (getOnPos(1e-5)) : pas de `mainSupportingBlockPos` suivi
        // dans le moteur → `floor(y - 1e-5)`.
        // Calcul en f64 : en f32, `300.0 - 1e-5` s'arrondit à `300.0` (ulp
        // ~3e-5 à cette magnitude), ce qui décalerait le bloc sous les pieds.
        let y1 = (self.position.y as f64 - 1.0e-5).floor() as i32;
        let state1 = world.get_state_world(bx, y1, bz);
        let climbable = step_state_climbable(state1);
        let dy = if climbable { disp.y } else { 0.0 };
        self.move_dist +=
            (disp.x * disp.x + dy * dy + disp.z * disp.z).sqrt() * 0.6;
        if !(self.move_dist > self.next_step)
            || crate::world::block::is_air_state(state1)
        {
            return;
        }
        // `getOnPosLegacy()` = getOnPos(0.2) : `floor(y - 0.2)`.
        let y_legacy = (self.position.y as f64 - 0.2).floor() as i32;
        let same_pos = y_legacy == y1;
        let (state_legacy, pos_legacy) = if same_pos {
            (state1, (bx, y1, bz))
        } else {
            (world.get_state_world(bx, y_legacy, bz), (bx, y_legacy, bz))
        };
        let (on_ground, sneaking, swimming) =
            (self.on_ground, self.sneaking, self.swimming);
        let condition = move |state: u16| -> bool {
            if crate::world::block::is_air_state(state) {
                return false;
            }
            let climb = step_state_climbable(state);
            (on_ground || climb || (sneaking && move_intent_y == 0.0)) && !swimming
        };
        let mut trigger = StepTrigger::empty([
            self.position.x as f64,
            self.position.y as f64,
            self.position.z as f64,
        ]);
        let mut accepted = false;
        // Premier appel : `(blockpos legacy, blockstate legacy, sounds=true,
        // events=flag2)`. Emet toujours l'état legacy comme état affecté.
        if condition(state_legacy) {
            self.push_player_step_sound(world, pos_legacy, state_legacy, &mut trigger);
            if same_pos {
                trigger.event = Some(StepGameEvent::Step);
                trigger.event_state = Some(state_legacy);
            }
            accepted = true;
        }
        // Second appel si les positions diffèrent : `(getOnPos, state1,
        // sounds=false, events=true)`.
        if !same_pos && condition(state1) {
            if trigger.event.is_none() {
                trigger.event = Some(StepGameEvent::Step);
                trigger.event_state = Some(state1);
            }
            accepted = true;
        }
        if accepted {
            self.next_step = (self.move_dist.floor() + 1.0) as f32;
            // Un seul déclenchement en attente : un tick ne peut en produire
            // qu'un (Entity.move appelé une fois par tick).
            self.pending_step = Some(trigger);
        } else if self.in_water {
            self.next_step = (self.move_dist.floor() + 1.0) as f32;
            let speed = self.velocity;
            let f1 = (speed.x * speed.x * 0.2 + speed.y * speed.y + speed.z * speed.z * 0.2)
                .max(0.0)
                .sqrt();
            trigger.push_sound(StepSoundCue::Swim {
                volume_scale: (f1 * 0.35).min(1.0),
            });
            trigger.event = Some(StepGameEvent::Swim);
            self.pending_step = Some(trigger);
        }
    }

    /// `Entity.move` : `walkDist += distance × 0,6`, puis `Player.aiStep` :
    /// cible `min(0,1 ; |vitesse horizontale|)` seulement **au sol**, hors nage.
    fn update_walk_bob(&mut self, horizontal_distance: f32) {
        // `Player.aiStep` : `this.oBob = this.bob` **avant** le lissage. Sans
        // ce report, `render_walk_bob(partial)` interpolait depuis 0 à chaque
        // tick : l'amplitude du bobbing retombait à 0 à chaque frontière de
        // tick (secousse verticale/rotation à 20 Hz).
        self.prev_bob = self.bob;
        self.walk_dist += horizontal_distance * WALK_DIST_SCALE;
        let target = if self.on_ground && !self.swimming {
            (self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z)
                .sqrt()
                .min(BOB_MAX_STEP)
        } else {
            0.0
        };
        self.bob += (target - self.bob) * BOB_SMOOTHING;
    }

    /// Début de tick : mémorise les valeurs de rendu du tick précédent.
    fn begin_render_tick(&mut self) {
        // `Entity.baseTick` / `LivingEntity.tick` : `xRotO = getXRot()`,
        // `yRotO = getYRot()` avant le déplacement du tick. La caméra d'un
        // joueur local est tournée frame par frame par la souris ; le rendu
        // interpole donc ces valeurs avec `getViewXRot/YRot(partialTick)`.
        self.prev_yaw = self.camera.yaw;
        self.prev_pitch = self.camera.pitch;
        self.prev_body_yaw = self.body_yaw;
        self.prev_airborne = self.airborne;
        self.prev_swing_ticks = self.swing_ticks;
        // `LocalPlayer.serverAiStep` : `xBobO = xBob`, puis lissage 0,5 vers
        // le pitch/lacet courants. Le lacet passe par `wrap_deg` pour rester
        // stable quand la caméra franchit ±180° (Vanilla accumule le lacet
        // brut, même valeur modulo 360).
        self.prev_x_bob = self.x_bob;
        self.prev_y_bob = self.y_bob;
        self.x_bob += (self.camera.pitch - self.x_bob) * 0.5;
        self.y_bob += wrap_deg(self.camera.yaw - self.y_bob) * 0.5;
        // `LocalPlayer.handleNetherPortalClient` : l'intensité du tick précédent
        // sert de valeur d'interpolation (`oSpinningEffectIntensity`).
        self.o_spinning_effect_intensity = self.spinning_effect_intensity;
        // `GameRenderer.tick` : `++this.tick` (phase du warp de projection).
        self.render_tick = self.render_tick.wrapping_add(1);
        // `Entity.baseTick` : `walkDistO = walkDist`.
        self.prev_walk_dist = self.walk_dist;
        // `LivingEntity.baseTick` : `if (hurtTime > 0) --hurtTime`.
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
    }

    /// `GameRenderer.tick` → `Camera.tick()` : lisse la hauteur des yeux vers
    /// `Entity.getEyeHeight()` (`eyeHeightOld = eyeHeight; eyeHeight += (target
    /// − eyeHeight) × 0,5`). Appelé une fois par tick client, après
    /// `Player.updatePlayerPose`.
    fn camera_tick_eye_height(&mut self) {
        self.prev_camera_eye_height = self.camera_eye_height;
        let target = self.eye_height();
        self.camera_eye_height += (target - self.camera_eye_height) * 0.5;
    }

    /// `LivingEntity.updateSwimAmount` (l.2854-2861) : mémorise la valeur
    /// précédente puis avance `swimAmount` de ±0,09, écrêté à [0, 1].
    /// Vanilla l'appelle depuis `LivingEntity.tick` **avant** que
    /// `Player.updatePlayerPose` (fin de tick précédent) n'ait fixé la pose :
    /// la cible lit donc `isVisuallySwimming` du tick précédent.
    fn update_swim_amount(&mut self) {
        self.prev_swim_amount = self.swim_amount;
        if self.is_visually_swimming() {
            self.swim_amount = (self.swim_amount + 0.09).min(1.0);
        } else {
            self.swim_amount = (self.swim_amount - 0.09).max(0.0);
        }
    }

    /// Fin de tick : fait suivre le corps et le drapeau « en l'air », puis
    /// avance l'animation de coup.
    fn end_render_tick(&mut self) {
        // `LivingEntity.tick` : cible du corps = direction de déplacement
        // (reculée de 180° si la caméra regarde à l'opposé), ou vue pendant
        // l'attaque ; `tickHeadTurn` lisse à 0.3 puis écrête tête−corps à 50°.
        let speed2 = self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z;
        let mut target = self.body_yaw;
        if speed2 > 0.0025 {
            let movement_yaw = self.velocity.z.atan2(self.velocity.x).to_degrees();
            let diff = wrap_deg(self.camera.yaw - movement_yaw).abs();
            target = if diff > 95.0 && diff < 265.0 {
                movement_yaw - 180.0
            } else {
                movement_yaw
            };
        }
        if self.swing_ticks > 0 {
            target = self.camera.yaw;
        }
        self.body_yaw += wrap_deg(target - self.body_yaw) * BODY_YAW_FOLLOW;
        let head_body = wrap_deg(self.camera.yaw - self.body_yaw);
        if head_body.abs() > 50.0 {
            self.body_yaw += head_body - head_body.signum() * 50.0;
        }
        self.body_yaw = wrap_deg(self.body_yaw);
        let target = if self.on_ground { 0.0 } else { 1.0 };
        self.airborne += (target - self.airborne) * AIRBORNE_FOLLOW;
        if self.swing_ticks > 0 {
            self.swing_ticks -= 1;
        }
        // `Player.tick` (l.267) : +1 tick de recharge d'attaque.
        self.attack_strength_ticker = self.attack_strength_ticker.saturating_add(1);
    }

    /// AABB du joueur à la position actuelle
    pub fn aabb(&self) -> Aabb {
        Aabb::new(self.position, PLAYER_WIDTH, self.player_height())
    }

    /// AABB du joueur à une position donnée (pour prédiction)
    pub fn aabb_at(&self, pos: Point3<f32>) -> Aabb {
        Aabb::new(pos, PLAYER_WIDTH, self.player_height())
    }

    /// Entrée de déplacement horizontale dans le repère monde, comme
    /// `Entity.getInputVector` : direction caméra aplatie, puis `Input.tick`
    /// (×0.98, ×0.3 si accroupi). Pas de normalisation ici : `move_relative`
    /// ne normalise que si la longueur dépasse 1 (45° strafe Vanilla).
    fn world_input(&self, input: &PlayerInput) -> Vector3<f32> {
        let fwd = self.camera.forward_vector();
        let mut flat = Vector3::new(fwd.x, 0.0, fwd.z);
        if flat.magnitude2() > 1.0e-6 {
            flat = flat.normalize();
        }
        // "droite" = perpendiculaire à flat : (x,z) -> (-z, x)
        let right = Vector3::new(-flat.z, 0.0, flat.x);

        let mut v = Vector3::new(0.0, 0.0, 0.0);
        if input.forward {
            v += flat;
        }
        if input.backward {
            v -= flat;
        }
        if input.left {
            v -= right;
        }
        if input.right {
            v += right;
        }
        v *= INPUT_SCALE;
        if self.sneaking {
            // `LocalPlayer.aiStep` : `Mth.clamp(0.3F + getSneakingSpeedBonus, 0, 1)`
            // (`Swift Sneak` : `+0.15` par niveau).
            v *= crate::entity::enchant_effects::swift_sneak_speed(self.swift_sneak);
        }
        // `LocalPlayer.aiStep` : `if (this.isUsingItem() && !this.isPassenger())
        // { input.leftImpulse *= 0.2F; input.forwardImpulse *= 0.2F; }`.
        if self.using_item {
            v *= 0.2;
        }
        v
    }

    /// État d'eau Vanilla : `(in_water, eye_water)` — pieds **ou** yeux dans un
    /// état d'eau (`Entity.isInWater`), et yeux seuls (`Entity.isEyeInFluid`).
    /// Tout état d'eau compte, quel que soit son `level` (source ou eau qui
    /// coule, y compris une fine couche `level=7`) : l'état d'air (0) et les
    /// blocs normaux ne sont pas des fluides.
    fn water_state(&self, world: &World) -> (bool, bool) {
        let feet_pos = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        let eye_pos = (
            self.position.x.floor() as i32,
            (self.position.y + self.eye_height()).floor() as i32,
            self.position.z.floor() as i32,
        );
        let feet_water = fluid_of_state_or_waterlogged(world.get_state_world(feet_pos.0, feet_pos.1, feet_pos.2))
            == Some(FluidKind::Water);
        let eye_water = fluid_of_state_or_waterlogged(world.get_state_world(eye_pos.0, eye_pos.1, eye_pos.2))
            == Some(FluidKind::Water);
        (feet_water || eye_water, eye_water)
    }

    /// `Entity.onClimbable()` pour le joueur : échelle, lianes, échafaudage
    /// aux pieds (même liste que `app::gameplay::update_environment`).
    fn on_climbable(&self, world: &World) -> bool {
        block_climbable(world.get_block_world(
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        ))
    }

    /// `Player.tryToStartFallFlying` (l.1494-1503) : hors sol, pas déjà en
    /// vol, pas dans l'eau, pas de Lévitation, et élytre de torse encore
    /// utilisable (`ElytraItem.isFlyEnabled`). `startFallFlying` pose le
    /// drapeau partagé 7.
    pub fn try_to_start_fall_flying(&mut self) -> bool {
        if !self.on_ground
            && !self.fall_flying
            && !self.in_water
            && !self.levitation
            && self.elytra_fly_enabled
        {
            self.fall_flying = true;
            return true;
        }
        false
    }

    /// `Player.stopFallFlying` (l.1510-1513) : `setSharedFlag(7, true)` puis
    /// `setSharedFlag(7, false)` — l'appel transitoire existe dans Vanilla
    /// (resynchronisation) mais l'état final est faux.
    pub fn stop_fall_flying(&mut self) {
        self.fall_flying = true;
        self.fall_flying = false;
    }

    /// `LivingEntity.updateFallFlying` (l.2589-2616), appelé dans `aiStep`
    /// juste avant `travel`. Entretient le drapeau 7 et programme l'usure :
    /// avec `i = fallFlyTicks + 1`, quand `i % 10 == 0` et `(i / 10) % 2 == 0`
    /// (soit i = 20, 40, 60…) l'élytre perd 1 point de durabilité.
    fn update_fall_flying(&mut self) {
        let mut flag = self.fall_flying;
        if flag && !self.on_ground && self.riding.is_none() && !self.levitation {
            if self.elytra_fly_enabled {
                flag = true;
                let i = self.fall_fly_ticks + 1;
                if i % 10 == 0 {
                    let j = i / 10;
                    if j % 2 == 0 {
                        self.elytra_wear = true;
                    }
                    // `gameEvent(GameEvent.ELYTRA_GLIDE)` : la physique pose
                    // le drapeau, `app::gameplay` émet l'événement de jeu.
                    self.elytra_glide_event = true;
                }
            } else {
                flag = false;
            }
        } else {
            flag = false;
        }
        self.fall_flying = flag;
    }

    /// Branche `this.isFallFlying()` de `LivingEntity.travel` (l.2040-2080) :
    /// la vitesse suit le regard, `d0` (0,08, ou 0,01 en Slow Falling) fournit
    /// la portance, un piqué accélère, puis `move` résout les collisions.
    /// Met à jour [`Self::fly_into_wall_damage`] et coupe le vol au sol.
    fn travel_fall_flying(
        &mut self,
        world: &World,
    ) -> (Point3<f32>, bool, Vector3<f32>) {
        // `checkSlowFallDistance` : `deltaMovement.y > -0.5 && fallDistance > 1`.
        if self.velocity.y > -0.5 && self.fall_distance > 1.0 {
            self.fall_distance = 1.0;
        }
        let look = self.camera.forward_vector();
        let f = self.camera.pitch.to_radians();
        let d0 = if self.slow_falling && self.velocity.y <= 0.0 {
            0.01
        } else {
            GRAVITY
        };
        let d1 = (look.x * look.x + look.z * look.z).sqrt();
        let d3 = (self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z).sqrt();
        let d4 = look.magnitude();
        let mut d5 = f.cos();
        d5 = d5 * d5 * (d4 / 0.4).min(1.0);

        self.velocity.y += d0 * (-1.0 + d5 * FALL_FLYING_LIFT);
        if self.velocity.y < 0.0 && d1 > 0.0 {
            let d6 = self.velocity.y * -FALL_FLYING_FORWARD_FROM_FALL * d5;
            self.velocity.x += look.x * d6 / d1;
            self.velocity.y += d6;
            self.velocity.z += look.z * d6 / d1;
        }
        if f < 0.0 && d1 > 0.0 {
            let d10 = d3 * -f.sin() * FALL_FLYING_DIVE_ACCEL;
            self.velocity.x += -look.x * d10 / d1;
            self.velocity.y += d10 * FALL_FLYING_DIVE_LIFT;
            self.velocity.z += -look.z * d10 / d1;
        }
        if d1 > 0.0 {
            self.velocity.x += (look.x / d1 * d3 - self.velocity.x) * FALL_FLYING_HEADING_STEER;
            self.velocity.z += (look.z / d1 * d3 - self.velocity.z) * FALL_FLYING_HEADING_STEER;
        }

        self.velocity.x *= FALL_FLYING_DRAG_XZ;
        self.velocity.y *= FALL_FLYING_DRAG_Y;
        self.velocity.z *= FALL_FLYING_DRAG_XZ;

        let mut move_delta = self.velocity;
        // `Entity.move` : facteur `makeStuckInBlock` (consommé une fois) et
        // remise à zéro de la vitesse (`setDeltaMovement(ZERO)`).
        if crate::world::block::environment::consume_stuck_speed(
            &mut move_delta,
            &mut self.stuck_speed_multiplier,
        ) {
            self.velocity = Vector3::new(0.0, 0.0, 0.0);
        }
        let ctx = self.collision_context();
        let (final_pos, on_ground, disp) = resolve_collision_ctx_height(
            world,
            self.position,
            move_delta,
            Some(&ctx),
            self.player_height(),
        );

        // `Entity.move` annule les composantes bloquées.
        let blocked_x = (disp.x - move_delta.x).abs() > EPSILON;
        let blocked_z = (disp.z - move_delta.z).abs() > EPSILON;
        if blocked_x {
            self.velocity.x = 0.0;
        }
        if blocked_z {
            self.velocity.z = 0.0;
        }
        if self.velocity.y < 0.0 && (disp.y - move_delta.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }
        if self.velocity.y > 0.0 && (disp.y - move_delta.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }

        // `d11 = getDeltaMovement().horizontalDistance()` après le déplacement ;
        // `(d3 - d11) * 10 - 3` blesse si l'on s'écrase horizontalement.
        if blocked_x || blocked_z {
            let d11 = (self.velocity.x * self.velocity.x
                + self.velocity.z * self.velocity.z)
                .sqrt();
            let f1 = ((d3 - d11) * 10.0 - 3.0) as f32;
            if f1 > 0.0 {
                self.fly_into_wall_damage = f1;
            }
        }

        // `if (this.onGround() && !this.level().isClientSide) setSharedFlag(7, false)`.
        if on_ground {
            self.fall_flying = false;
        }

        (final_pos, on_ground, disp)
    }

    /// **Effectue un pas de physique d'UN tick (1/20 s)**, avec les valeurs Vanilla.
    /// Appelé à 20 Hz fixe depuis la boucle d'accumulateur de main.rs.
    pub fn tick(&mut self, world: &World, input: &PlayerInput) {
        // Mémoriser la position précédente pour l'interpolation de rendu
        self.prev_position = self.position;
        self.begin_render_tick();
        // Sorties du tick remises à zéro (consommées par `app::gameplay`).
        self.elytra_wear = false;
        self.elytra_glide_event = false;
        self.fly_into_wall_damage = 0.0;
        self.soul_speed_active = false;
        // `Entity.tick` d'un passager : `positionRider` est appliqué par la
        // monture après son propre tick, aucune physique autonome.
        if self.riding.is_some() {
            self.velocity = Vector3::new(0.0, 0.0, 0.0);
            self.sprinting = false;
            self.swimming = false;
            self.fall_distance = 0.0;
            // `updateFallFlying` : `!this.isPassenger()` → drapeau faux.
            self.fall_flying = false;
            self.fall_fly_ticks = 0;
            self.camera_tick_eye_height();
            return;
        }
        // `LivingEntity.tick` : `updateSwimAmount()` lit la pose du tick
        // précédent (celle qu'a fixée `Player.updatePlayerPose` en fin de tick).
        self.update_swim_amount();

        // Détection du milieu par **état** (Vanilla `Entity.isInWater`) : tout
        // état d'eau compte, quel que soit son `level` (source ou qui coule,
        // y compris une fine couche `level=7`). L'état d'air (0) et les blocs
        // normaux ne sont pas des fluides.
        let (in_water, eye_water) = self.water_state(world);
        self.in_water = in_water;
        self.eye_in_water = eye_water;

        // `Entity.updateInWaterStateAndDoFluidPushing` : poussée des courants
        // d'eau (0.014) et de lave (0.0023333, 0.007 en ultra-chaud), avant
        // `travel`/`aiStep` comme Vanilla (`Entity.baseTick`). Le joueur est
        // exclu de la normalisation (`!(this instanceof Player)`).
        {
            let aabb = self.aabb();
            let ultra_warm =
                world.dimension == crate::world::gen::dimension::Dimension::Nether;
            crate::physics::fluid::do_fluid_pushing(
                world,
                &aabb,
                &mut self.velocity,
                ultra_warm,
                true,
            );
        }

        // Nage (`Entity.updateSwimming`, l.1177-1183) : depuis la nage, il
        // suffit de sprinter et d'être dans l'eau ; pour l'entrer, il faut en
        // plus être sous l'eau (`isUnderWater` = yeux dans l'eau et corps dans
        // l'eau) et que le bloc aux pieds soit de l'eau.
        if self.swimming {
            self.swimming = self.sprinting && in_water;
        } else {
            let (fx, fy, fz) = (
                self.position.x.floor() as i32,
                self.position.y.floor() as i32,
                self.position.z.floor() as i32,
            );
            let feet_water = fluid_of_state_or_waterlogged(
                world.get_state_world(fx, fy, fz),
            ) == Some(FluidKind::Water);
            self.swimming = self.sprinting && eye_water && in_water && feet_water;
        }

        // `LivingEntity.baseTick` → `removeSoulSpeed`/`tryAddSoulSpeed` :
        // le modificateur `MOVEMENT_SPEED` (`ADDITION` `0.03 × (1 + 0.35 ×
        // niveau)`) n'est actif que sur un bloc du tag `#soul_speed_blocks`
        // (`soul_sand`, `soul_soil`) sous `getBlockPosBelowThatAffectsMyMovement`,
        // hors vol (`Player.onSoulSpeedBlock`), hors vol plané et quand le bloc
        // sous les pieds (`getOnPosLegacy`, 0.2) n'est pas de l'air. Le
        // facteur relatif `1.3 + 0.105 × niveau` est appliqué à l'attribut
        // comme `movement_multiplier` ; `getBlockSpeedFactor` vaut 1.0 sur le
        // bloc d'âme dans ce cas (`LivingEntity.getBlockSpeedFactor`).
        let soul_speed_active = if self.soul_speed > 0 && !self.flying && !self.fall_flying {
            let below = crate::world::block::block_below_affects_movement(
                world,
                self.position.x,
                self.position.y,
                self.position.z,
            );
            if crate::world::block::is_soul_speed_block(below) {
                let bx = self.position.x.floor() as i32;
                let by = (self.position.y - 0.2_f32).floor() as i32;
                let bz = self.position.z.floor() as i32;
                !crate::world::block::is_air_state(world.get_state_world(bx, by, bz))
            } else {
                false
            }
        } else {
            false
        };
        self.soul_speed_active = soul_speed_active;
        let soul_factor = if soul_speed_active {
            crate::entity::enchant_effects::soul_speed_multiplier(self.soul_speed)
        } else {
            1.0
        };

        // `LocalPlayer.aiStep` (l.708-713) : saut **maintenu** en l'air, hors
        // échelle, avec élytre au torse → `tryToStartFallFlying`. Le test se
        // fait avant `super.aiStep` (donc avec l'`onGround` du tick précédent),
        // pour qu'un saut depuis le sol ne démarre pas le vol le même tick.
        if input.jump && !self.on_climbable(world) {
            let _ = self.try_to_start_fall_flying();
        }

        // Entrée monde relative à la caméra (`Input.tick`)
        let input_vec = self.world_input(input);

        // 1. Saut (`LivingEntity.aiStep`, avant `travel`) : 0.42 au sol,
        //    +0.04 additif (`jumpInLiquid`) dans l'eau.
        if input.jump {
            if in_water {
                // `jumpInLiquid` : +0,04 additif, **non** affecté par Jump
                // Boost (Vanilla `LivingEntity.aiStep`).
                self.velocity.y += WATER_JUMP;
            } else if self.on_ground {
                // `LivingEntity.jumpFromGround` → `getJumpPower()` :
                // `0.42 × blockJumpFactor + 0.1 × (amplifier + 1)` (Jump Boost).
                // `jump_power` porte la base × 1,0 + Jump Boost ; le facteur du
                // bloc sous les pieds (miel 0,5) ne s'applique qu'à la base 0,42.
                let jump_factor = crate::world::block::jump_factor_at(
                    world,
                    self.position.x,
                    self.position.y,
                    self.position.z,
                );
                self.velocity.y =
                    self.jump_power + JUMP_VELOCITY * (jump_factor - 1.0);
                self.on_ground = false;
            }
        }

        // 1b. Nage (`Player.travel`) : la vitesse verticale rejoint la
        //     composante verticale du regard (facteur 0.06, 0.085 en piqué).
        //     C'est ce qui permet de nager vers le haut/bas en regardant, et de
        //     **flotter** (regard horizontal → la chute est annulée).
        if self.swimming {
            let look_y = self.camera.forward_vector().y;
            let factor = if look_y < -0.2 { 0.085 } else { 0.06 };
            self.velocity.y += (look_y - self.velocity.y) * factor;
        }

        // `getFluidFallingAdjustedMovement` lit l'état de chute d'avant `travel`.
        let falling = self.velocity.y <= 0.0;

        // 1c. `LivingEntity.travel` : `updateFallFlying()` juste avant
        //     `travel`, après le saut et la nage. Le drapeau retombe hors sol
        //     dès que l'élytre n'est plus utilisable (usure, retrait, lévitation).
        self.update_fall_flying();

        // 2..5. Une seule branche de `travel` : le vol plané remplace
        //    entièrement l'accélération d'entrée, la gravité et les traînées.
        let (final_pos, on_ground, disp) = if self.fall_flying && !in_water {
            self.travel_fall_flying(world)
        } else {
            // 2. Accélération horizontale `Entity.moveRelative` (`LivingEntity.travel`) :
            //    au sol `speed × 0.16277136 / f³` avec f = friction × 0.91 (0.546 pour
            //    une friction de 0.6) ; en l'air `Player.getFlyingSpeed` = 0.02
            //    (0.026 en sprint). L'entrée (×0.98, ×0.3 accroupi) est normalisée
            //    seulement si sa longueur > 1.
            // `LivingEntity.travel` : `f2 = Block.getFriction()` du bloc sous
            // les pieds (`getBlockPosBelowThatAffectsMyMovement`), `f3 =
            // onGround ? f2 × 0,91 : 0,91`.
            let block_friction = crate::world::block::friction_below(
                world,
                self.position.x,
                self.position.y,
                self.position.z,
            );
            let drag = if self.on_ground {
                block_friction * 0.91
            } else {
                0.91
            };
            let speed_mult = if self.sprinting {
                SPRINT_MULTIPLIER
            } else {
                1.0
            };
            let effect_mult = self.movement_multiplier * soul_factor;
            // `LivingEntity.travel` branche eau : Depth Strider (`f6`, borné à
            // 3, ×0,5 hors sol) rapproche la traînée de `0.54600006` et
            // l'impulsion de `getSpeed()` (`f5 += (getSpeed() - f5) * f6/3`).
            let depth = if self.depth_strider > 0 {
                let mut f6 = self.depth_strider.min(3) as f32;
                if !self.on_ground {
                    f6 *= 0.5;
                }
                f6
            } else {
                0.0
            };
            let mut water_drag = if self.sprinting {
                WATER_SPRINT_DRAG
            } else {
                WATER_DRAG
            };
            if depth > 0.0 {
                water_drag += (WATER_DEPTH_STRIDER_DRAG - water_drag) * depth / 3.0;
            }
            if self.dolphins_grace {
                // `if (hasEffect(DOLPHINS_GRACE)) f4 = 0.96F` (prioritaire).
                water_drag = 0.96;
            }
            let accel = if in_water {
                let mut f5 = 0.02; // `moveRelative(0.02, input)` dans l'eau
                if depth > 0.0 {
                    let speed = BASE_MOVEMENT_SPEED * speed_mult * effect_mult;
                    f5 += (speed - f5) * depth / 3.0;
                }
                f5
            } else if self.on_ground {
                BASE_MOVEMENT_SPEED
                    * speed_mult
                    * effect_mult
                    * (ACCELERATION_FACTOR / (drag * drag * drag))
            } else {
                AIR_MOVEMENT_SPEED * speed_mult * effect_mult
            };
            move_relative(&mut self.velocity, input_vec, accel);

            // 3. Anti-chute de bord en s'accroupissant (`Player.maybeBackOffFromEdge`) :
            //    on réduit le DÉPLACEMENT, pas la vitesse stockée.
            let mut move_delta = self.velocity;
            // `Entity.move` : `stuckSpeedMultiplier` (buisson à baies /
            // poudreuse via `makeStuckInBlock`) multiplie le déplacement de
            // ce tick puis remet la vitesse à zéro (`setDeltaMovement(ZERO)`).
            if crate::world::block::environment::consume_stuck_speed(
                &mut move_delta,
                &mut self.stuck_speed_multiplier,
            ) {
                self.velocity = Vector3::new(0.0, 0.0, 0.0);
            }
            if self.sneaking && self.on_ground && move_delta.y <= 0.0 {
                let (dx, dz) = maybe_back_off_from_edge_height(
                    world,
                    self.position,
                    move_delta.x,
                    move_delta.z,
                    self.player_height(),
                );
                move_delta.x = dx;
                move_delta.z = dz;
            }

            // 4. Intégration + collision (Vanilla : accélérer → déplacer → traînée).
            let ctx = self.collision_context();
            let (final_pos, on_ground, disp) = resolve_collision_ctx_height(
                world,
                self.position,
                move_delta,
                Some(&ctx),
                self.player_height(),
            );
            self.position = final_pos;
            self.on_ground = on_ground;

            // `Entity.move` : `getBlockSpeedFactor()` (sable des âmes/miel 0,4,
            // eau/bulles sans repli sur le bloc du dessous) multiplie le
            // vecteur vitesse horizontal après le déplacement, avant la
            // traînée `f3` de `LivingEntity.travel`.
            let block_speed = if soul_speed_active {
                // `LivingEntity.getBlockSpeedFactor` : 1.0 sur un bloc d'âme
                // dès que Soul Speed est actif (annule le ×0,4 de `soul_sand`).
                1.0
            } else {
                crate::world::block::speed_factor_at(
                    world,
                    self.position.x,
                    self.position.y,
                    self.position.z,
                )
            };
            if block_speed != 1.0 {
                self.velocity.x *= block_speed;
                self.velocity.z *= block_speed;
            }

            // Annuler les composantes bloquées par une surface (`Entity.move`).
            let blocked_x = (disp.x - move_delta.x).abs() > EPSILON;
            let blocked_z = (disp.z - move_delta.z).abs() > EPSILON;
            if blocked_x {
                self.velocity.x = 0.0;
            }
            if blocked_z {
                self.velocity.z = 0.0;
            }
            if self.velocity.y < 0.0 && (disp.y - move_delta.y).abs() > EPSILON {
                self.velocity.y = 0.0;
            }
            if self.velocity.y > 0.0 && (disp.y - move_delta.y).abs() > EPSILON {
                self.velocity.y = 0.0;
            }
            // `LivingEntity.handleRelativeFrictionAndCalculateMovement`
            // (LivingEntity.java:2149-2151) : collision horizontale ou saut
            // avec les pieds dans la poudreuse et `canEntityWalkOnPowderSnow`
            // → vitesse verticale portée à 0,2 (escalade du bloc).
            if !in_water
                && (blocked_x || blocked_z || input.jump)
                && self.wear_leather_boots
                && crate::world::block::block_of_state(world.get_state_world(
                    self.position.x.floor() as i32,
                    self.position.y.floor() as i32,
                    self.position.z.floor() as i32,
                )) == crate::world::gen::blocks::BLOCK_POWDER_SNOW
            {
                self.velocity.y = 0.2;
            }

            // 5. Gravité + traînée (après le déplacement, comme Vanilla).
            if in_water {
                // Traînée `f4` : sprint 0,9 / eau 0,8, ajustée par Depth
                // Strider puis DOLPHINS_GRACE (0,96 prioritaire).
                let h_drag = water_drag;
                self.velocity.x *= h_drag;
                self.velocity.z *= h_drag;
                self.velocity.y *= WATER_DRAG;
                // `getFluidFallingAdjustedMovement` : gravité immergée (pas en sprint).
                // Avec g = 0.08/16 = 0.005 les deux bornes du snap valent 0.005 :
                // la branche -0.003 est inatteignable mais conservée à l'identique.
                if !self.sprinting {
                    if falling
                        && (self.velocity.y - 0.005).abs() >= WATER_SNAP
                        && (self.velocity.y - WATER_GRAVITY).abs() < WATER_SNAP
                    {
                        self.velocity.y = -WATER_SNAP;
                    } else {
                        self.velocity.y -= WATER_GRAVITY;
                    }
                }
            } else {
                if self.levitation_level > 0 {
                    // `LivingEntity.travel` : `d2 += (0.05 × (amp + 1) − d2) × 0.2`,
                    // puis `d2 × 0.98` (pas de gravité ni de vitesse terminale).
                    let target = 0.05 * self.levitation_level as f32;
                    let d2 = self.velocity.y + (target - self.velocity.y) * 0.2;
                    self.velocity.y = d2 * VERTICAL_DRAG;
                } else {
                    let gravity = if self.slow_falling && self.velocity.y <= 0.0 {
                        0.01
                    } else {
                        GRAVITY
                    };
                    self.velocity.y = (self.velocity.y - gravity) * VERTICAL_DRAG;
                    if self.velocity.y < TERMINAL_VELOCITY {
                        self.velocity.y = TERMINAL_VELOCITY;
                    }
                }
                self.velocity.x *= drag;
                self.velocity.z *= drag;
            }

            (final_pos, on_ground, disp)
        };

        self.position = final_pos;
        self.on_ground = on_ground;

        // `Entity.move` : `walkDist`/`moveDist` et bruits de pas
        // (`Player.getMovementEmission` + `vibrationAndSoundEffectsFromBlock`).
        self.record_movement_step(world, disp, disp.y);

        // 4b. Distance de chute (`Entity.checkFallDamage` l.1114-1127, appelé
        //     par `Entity.move`) : l'eau la remet à zéro
        //     (`updateInWaterStateAndDoWaterCurrentPushing` l.1208), sinon les
        //     déplacements descendants s'accumulent (`fallDistance -= dy`) ;
        //     `LivingEntity.aiStep` remet aussi à zéro sous Slow Falling /
        //     Lévitation (`resetFallDistance`).
        let feet = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        let landed_in_water =
            fluid_of_state_or_waterlogged(world.get_state_world(feet.0, feet.1, feet.2)) == Some(FluidKind::Water);
        if self.slow_falling || self.levitation || self.levitation_level > 0 {
            self.fall_distance = 0.0;
        } else if in_water || landed_in_water {
            self.fall_distance = 0.0;
        } else if !on_ground && disp.y < 0.0 {
            self.fall_distance -= disp.y;
        }

        // 6. `MIN_MOVEMENT_DISTANCE` (`LivingEntity.aiStep`) : annule la dérive
        //    résiduelle sous 0.003 bloc/tick.
        if self.velocity.x.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.x = 0.0;
        }
        if self.velocity.y.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.y = 0.0;
        }
        if self.velocity.z.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.z = 0.0;
        }
        // `Entity.move` (walkDist) + `Player.aiStep` (bob) : la distance
        // horizontale **réellement parcourue** ce tick alimente la phase.
        self.update_walk_bob(disp.x.hypot(disp.z));
        // `Entity.move` : `flyDist += vec3.length() * 0.6`. Le moteur utilise
        // le déplacement effectif après collision (le vecteur d'entrée de
        // `move` n'est pas conservé hors des deux branches).
        self.fly_dist += disp.magnitude() * 0.6;
        // `LivingEntity.tick` (l.2319-2323) : +1 tick de vol, sinon remise à 0.
        if self.fall_flying {
            self.fall_fly_ticks += 1;
        } else {
            self.fall_fly_ticks = 0;
        }
        // `Entity.move` → `tryCheckInsideBlocks` → `entityInside` :
        // `SweetBerryBushBlock` (0,8/0,75/0,8) et `PowderSnowBlock`
        // (0,9/1,5/0,9) posent `stuckSpeedMultiplier` pour le tick suivant et
        // `makeStuckInBlock` annule la distance de chute. `Player` en vol les
        // ignore (`Player.makeStuckInBlock`), donc pas de détection ici dans
        // `tick_flying`.
        self.stuck_speed_multiplier =
            crate::world::block::environment::stuck_multiplier_in_aabb(
                world,
                &self.aabb(),
                feet,
                true,
                false,
            )
            .unwrap_or_else(|| Vector3::new(0.0, 0.0, 0.0));
        if self.stuck_speed_multiplier.x != 0.0 {
            self.fall_distance = 0.0;
        }
        self.update_player_pose(world);
        self.camera_tick_eye_height();
        self.end_render_tick();
    }

    /// **Un pas de physique en vol (créatif)**, fidèle au modèle Vanilla
    /// `Player.travel` branche `abilities.flying` :
    ///
    ///   1. **gravité nulle** : après le déplacement, la vitesse verticale est
    ///      reprise à `d0 × 0.6` (`Player.travel`) — la gravité du tick est
    ///      annulée et le vol stationnaire se stabilise ;
    ///   2. **saut = monter**, **accroupi = descendre** : impulsions additives
    ///      `flyingSpeed × 3` (0.15, 0.30 en sprint) avant le déplacement ;
    ///   3. accélération horizontale = `getFlyingSpeed()` (0.05, 0.1 en sprint)
    ///      via `moveRelative` ; l'amortissement reste celui de
    ///      `LivingEntity.travel` : 0.91 en l'air, 0.546 au sol, 0.8 dans l'eau
    ///      (0.9 en sprint) ;
    ///   4. les collisions de blocs **restent résolues** : le vol créatif ne
    ///      traverse pas les murs (c'est [`PlayerPhysics::tick_spectator`]).
    pub fn tick_flying(&mut self, world: &World, input: &PlayerInput) {
        self.prev_position = self.position;
        self.begin_render_tick();
        self.update_swim_amount();
        // `Player.travel`, branche `abilities.flying` : `setSharedFlag(7, false)`.
        self.fall_flying = false;
        self.fall_fly_ticks = 0;
        self.elytra_wear = false;
        self.fly_into_wall_damage = 0.0;
        self.soul_speed_active = false;

        let in_water = self.water_state(world).0;
        let input_vec = self.world_input(input);
        let fly_speed = if self.sprinting {
            FLYING_SPRINT_SPEED
        } else {
            FLYING_SPEED
        };

        // 1. Impulsions verticales (`EntityPlayer.onLivingUpdate`/`Player.aiStep`
        //    lit l'**entrée** `jumping`/`sneaking`, pas la pose).
        let impulse = if self.sprinting {
            FLYING_SPRINT_SPEED * 3.0
        } else {
            FLYING_VERTICAL_IMPULSE
        };
        if input.jump {
            self.velocity.y += impulse;
        }
        if input.sneak {
            self.velocity.y -= impulse;
        }

        // 2. Accélération horizontale `moveRelative(flyingSpeed, input)`.
        move_relative(&mut self.velocity, input_vec, fly_speed);

        // 3. Intégration + collisions (Y puis horizontale), comme au sol.
        let mut move_delta = self.velocity;
        if crate::world::block::environment::consume_stuck_speed(
            &mut move_delta,
            &mut self.stuck_speed_multiplier,
        ) {
            self.velocity = Vector3::new(0.0, 0.0, 0.0);
        }
        let ctx = self.collision_context();
        let (final_pos, on_ground, disp) = resolve_collision_ctx_height(
            world,
            self.position,
            move_delta,
            Some(&ctx),
            self.player_height(),
        );
        self.position = final_pos;
        self.on_ground = on_ground;
        let block_speed = crate::world::block::speed_factor_at(
            world,
            self.position.x,
            self.position.y,
            self.position.z,
        );
        if block_speed != 1.0 {
            self.velocity.x *= block_speed;
            self.velocity.z *= block_speed;
        }
        if (disp.x - self.velocity.x).abs() > EPSILON {
            self.velocity.x = 0.0;
        }
        if (disp.z - self.velocity.z).abs() > EPSILON {
            self.velocity.z = 0.0;
        }
        if (disp.y - self.velocity.y).abs() > EPSILON {
            self.velocity.y = 0.0;
        }

        // 3b. Distance de chute (`Entity.checkFallDamage`) : l'eau annule,
        //     le vol créatif accumule comme au sol (invulnérable en créatif,
        //     `Player.isInvulnerableTo`).
        let feet = (
            self.position.x.floor() as i32,
            self.position.y.floor() as i32,
            self.position.z.floor() as i32,
        );
        let landed_in_water =
            fluid_of_state_or_waterlogged(world.get_state_world(feet.0, feet.1, feet.2)) == Some(FluidKind::Water);
        if in_water || landed_in_water {
            self.fall_distance = 0.0;
        } else if !on_ground && disp.y < 0.0 {
            self.fall_distance -= disp.y;
        }

        // 4. Amortissements : vertical 0.6 (`Player.travel`), horizontal selon
        //    le milieu (eau 0.8/0.9, sol 0.546, air 0.91).
        self.velocity.y *= FLYING_VERTICAL_DRAG;
        if in_water {
            let h_drag = if self.sprinting {
                WATER_SPRINT_DRAG
            } else {
                WATER_DRAG
            };
            self.velocity.x *= h_drag;
            self.velocity.z *= h_drag;
        } else if self.on_ground {
            let f = crate::world::block::friction_below(
                world,
                self.position.x,
                self.position.y,
                self.position.z,
            );
            self.velocity.x *= f * AIR_FRICTION;
            self.velocity.z *= f * AIR_FRICTION;
        } else {
            self.velocity.x *= AIR_FRICTION;
            self.velocity.z *= AIR_FRICTION;
        }

        // 5. `MIN_MOVEMENT_DISTANCE` : annule la dérive résiduelle.
        if self.velocity.x.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.x = 0.0;
        }
        if self.velocity.y.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.y = 0.0;
        }
        if self.velocity.z.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.z = 0.0;
        }
        // `Entity.move` alimente `walkDist` aussi en vol (non spectateur) ;
        // `Player.aiStep` garde `bob = 0` hors contact au sol.
        self.update_walk_bob(disp.x.hypot(disp.z));
        // `Player.tick` (l.279) : `updatePlayerPose()` en fin de tick.
        self.update_player_pose(world);
        self.camera_tick_eye_height();
        self.end_render_tick();
    }

    /// **Un pas de physique spectateur (noclip)** : la physique **saute la
    /// résolution de collision** — aucun sol ni mur ne bloque, aucune gravité
    /// (vol permanent). Les impulsions et amortissements sont ceux du vol.
    pub fn tick_spectator(&mut self, input: &PlayerInput) {
        self.prev_position = self.position;
        self.begin_render_tick();
        self.update_swim_amount();
        self.flying = true;
        self.on_ground = false;
        self.fall_flying = false;
        self.fall_fly_ticks = 0;
        self.elytra_wear = false;
        self.fly_into_wall_damage = 0.0;
        self.soul_speed_active = false;

        let input_vec = self.world_input(input);
        let fly_speed = if self.sprinting {
            FLYING_SPRINT_SPEED
        } else {
            FLYING_SPEED
        };
        let impulse = if self.sprinting {
            FLYING_SPRINT_SPEED * 3.0
        } else {
            FLYING_VERTICAL_IMPULSE
        };
        if input.jump {
            self.velocity.y += impulse;
        }
        if input.sneak {
            self.velocity.y -= impulse;
        }
        move_relative(&mut self.velocity, input_vec, fly_speed);

        // Noclip : intégration directe, aucune résolution de collision.
        self.position += self.velocity;

        self.velocity.y *= FLYING_VERTICAL_DRAG;
        self.velocity.x *= AIR_FRICTION;
        self.velocity.z *= AIR_FRICTION;
        if self.velocity.x.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.x = 0.0;
        }
        if self.velocity.y.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.y = 0.0;
        }
        if self.velocity.z.abs() < MIN_MOVEMENT_DISTANCE {
            self.velocity.z = 0.0;
        }
        // `Entity.move` branche `noPhysics` : pas de `walkDist` ; le bobbing
        // (`Player.aiStep`, `onGround = false`) redescend vers 0.
        self.update_walk_bob(0.0);
        // Spectateur : `Player.isSwimming()` est faux et rien ne bloque la
        // pose préférée `STANDING` (pas de collision).
        self.pose = PlayerPose::Standing;
        self.camera_tick_eye_height();
        self.end_render_tick();
    }

    /// Vrai si l'**AABB** du joueur intersecte un bloc de portail du Nether
    /// (`nether_portal`, cf. `world::block::portal`).
    ///
    /// C'est la détection d'« entrée dans un portail » à câbler dans la boucle
    /// de jeu : quand elle est vraie, appeler `portal::portal_travel(...)` (le
    /// cooldown de 300 ticks est porté par `PortalTravelState`).
    pub fn is_in_portal(&self, world: &World) -> bool {
        use crate::world::block::portal::is_portal_state;
        let aabb = self.aabb();
        let x0 = aabb.min.x.floor() as i32;
        let y0 = aabb.min.y.floor() as i32;
        let z0 = aabb.min.z.floor() as i32;
        let x1 = aabb.max.x.floor() as i32;
        let y1 = aabb.max.y.floor() as i32;
        let z1 = aabb.max.z.floor() as i32;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    if is_portal_state(world.get_state_world(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Tente de placer un bloc à la position cible (vérifie collision joueur).
    ///
    /// La signature ne transporte pas l'ID du bloc tenu : la forme réelle du
    /// bloc **cliqué** sert de proxy (dalle cliquée → boîte de dalle).
    /// `can_place_block_with_id` applique la règle exacte (Vanilla
    /// `Level.isUnobstructed` : la forme du bloc posé ne doit pas intersecter
    /// l'AABB du joueur).
    pub fn can_place_block(&self, world: &World, pos: (i32, i32, i32), face: Face) -> bool {
        // Compatibilité : exige une cible vide (le remplacement des blocs
        // « replaceable » est géré par l'appelant, cf. `can_replace_at`).
        let (fx, fy, fz) = face.normal();
        if world.get_block_world(pos.0 + fx, pos.1 + fy, pos.2 + fz) != BLOCK_AIR {
            return false;
        }
        let clicked = world.get_block_world(pos.0, pos.1, pos.2);
        self.can_place_block_with_id(world, pos, face, clicked)
    }

    /// Variante fidèle : l'ID du bloc posé est connu (boîtes de collision réelles).
    /// Test d'obstruction **seul** (Vanilla `Level.isUnobstructed`) — la règle
    /// « cible air ou remplaçable » est celle de l'appelant (`BlockItem.canPlace`).
    pub fn can_place_block_with_id(
        &self,
        world: &World,
        pos: (i32, i32, i32),
        face: Face,
        block_id: u16,
    ) -> bool {
        // Position du bloc adjacent à la face
        let (fx, fy, fz) = face.normal();
        let place_x = pos.0 + fx;
        let place_y = pos.1 + fy;
        let place_z = pos.2 + fz;

        // Refus si une boîte de collision du bloc posé intersecte l'AABB du joueur.
        let player = self.aabb();
        for b in block_collision_boxes(block_id) {
            let block_aabb = Aabb {
                min: Point3::new(
                    place_x as f32 + b[0],
                    place_y as f32 + b[1],
                    place_z as f32 + b[2],
                ),
                max: Point3::new(
                    place_x as f32 + b[3],
                    place_y as f32 + b[4],
                    place_z as f32 + b[5],
                ),
            };
            if player.intersects(&block_aabb) {
                return false;
            }
        }
        true
    }
}

/// Entrées joueur
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerInput {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub sprint: bool,
    pub sneak: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{SNEAK_SPEED, SPRINT_SPEED, TICK_SECONDS, WALK_SPEED};
    use crate::world::chunk::{BLOCK_OAK_SLAB, BLOCK_STONE, BLOCK_WATER};

    /// Sol de pierre à y=299 pour une zone 32×16 (au-dessus du terrain généré),
    /// deux chunks chargés pour laisser courir le joueur.
    fn flat_world() -> World {
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        world.get_or_create_chunk(1, 0);
        for x in 0..32 {
            for z in 0..16 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        world
    }

    fn grounded(x: f32, z: f32) -> PlayerPhysics {
        let mut p = PlayerPhysics::new(Point3::new(x, 300.0, z));
        p.on_ground = true;
        p.velocity = Vector3::new(0.0, -0.0784, 0.0); // état Vanilla au sol
        p
    }

    /// Eau waterloggée : `Entity.isInWater`/`isEyeInFluid` la comptent comme
    /// source d'eau (escaliers/dalles `waterlogged=true`).
    #[test]
    fn eau_waterlogged_compte_pour_la_nage_du_joueur() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = flat_world();
        let wet_slab = crate::world::block::state_with(
            crate::world::chunk::BLOCK_OAK_SLAB,
            &[("waterlogged", "true")],
        )
        .unwrap();
        // Dalle waterloggée aux pieds uniquement.
        world.set_state_world(8, 300, 8, wet_slab);
        let p = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        assert_eq!(p.water_state(&world), (true, false), "pieds dans l'eau");
        // Dalle waterloggée au niveau des yeux : `eyeInFluid` vrai.
        world.set_state_world(8, 301, 8, wet_slab);
        assert_eq!(p.water_state(&world), (true, true), "yeux dans l'eau");
        // Dalle sèche : pas d'eau.
        world.set_state_world(8, 300, 8, crate::world::block::default_state(crate::world::chunk::BLOCK_OAK_SLAB));
        world.set_state_world(8, 301, 8, crate::world::block::default_state(crate::world::chunk::BLOCK_OAK_SLAB));
        assert_eq!(p.water_state(&world), (false, false));

        // Physique : nage dans une colonne waterloggée (poussée d'eau).
        world.set_state_world(8, 300, 8, wet_slab);
        world.set_state_world(8, 301, 8, wet_slab);
        let mut swimming = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        swimming.velocity = Vector3::new(0.0, -0.1, 0.0);
        swimming.tick(
            &world,
            &PlayerInput { jump: true, ..Default::default() },
        );
        assert!(swimming.velocity.y > -0.1, "la nage freine la chute : {}", swimming.velocity.y);
    }

    /// `Entity.tick` d'un passager : aucune physique autonome, la monture
    /// positionne le cavalier (`positionRider`).
    #[test]
    fn passager_ne_se_deplace_pas_seul() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        p.riding = Some(crate::world::vehicle::VehicleRef::Boat(0));
        let start = p.position;
        p.tick(
            &world,
            &PlayerInput {
                forward: true,
                jump: true,
                ..Default::default()
            },
        );
        assert_eq!(p.position, start);
        assert_eq!(p.velocity, Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(p.prev_position, start);
        assert_eq!(p.fall_distance, 0.0);
    }

    /// **Test de non-régression** : la vitesse terminale mesurée (déplacement
    /// par tick) doit rester celle des constantes Vanilla — marche 4.317 m/s
    /// (0.21586 bloc/tick), sprint 5.612, sneak 1.295.
    #[test]
    fn vitesse_terminale_vanilla() {
        let world = flat_world();
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };

        let terminal = |sprint: bool, sneak: bool| {
            let mut p = grounded(1.5, 8.5);
            p.sprinting = sprint;
            p.sneaking = sneak;
            let mut last = 0.0;
            for _ in 0..100 {
                let before = p.position.x;
                p.tick(&world, &input);
                last = p.position.x - before;
            }
            last
        };

        let walk = terminal(false, false);
        let sprint = terminal(true, false);
        let sneak = terminal(false, true);

        assert!(
            (walk - WALK_SPEED).abs() < 1e-3,
            "marche {walk} vs {}",
            WALK_SPEED
        );
        assert!(
            (sprint - SPRINT_SPEED).abs() < 1e-3,
            "sprint {sprint} vs {}",
            SPRINT_SPEED
        );
        assert!(
            (sneak - SNEAK_SPEED).abs() < 1e-3,
            "sneak {sneak} vs {}",
            SNEAK_SPEED
        );
        assert!(
            (walk * 20.0 - 4.317).abs() < 0.02,
            "marche en m/s : {}",
            walk * 20.0
        );
    }

    /// `LocalPlayer.aiStep` : une utilisation d'item en cours
    /// (`isUsingItem()`) réduit les impulsions d'entrée à 20 %.
    #[test]
    fn utilisation_item_ralentit_a_20_pourcent() {
        let world = flat_world();
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let terminal = |using_item: bool| {
            let mut p = grounded(1.5, 8.5);
            p.using_item = using_item;
            let mut last = 0.0;
            for _ in 0..100 {
                let before = p.position.x;
                p.tick(&world, &input);
                last = p.position.x - before;
            }
            last
        };
        let normal = terminal(false);
        let blocking = terminal(true);
        assert!(
            (blocking - normal * 0.2).abs() < 1e-3,
            "utilisation d'item : {blocking} vs {}",
            normal * 0.2
        );
    }

    /// Inertie : après relâchement des touches, la vitesse décroît ×0.546 par
    /// tick au sol (au lieu d'un arrêt net) et le joueur continue d'avancer.
    #[test]
    fn inertie_arret_progressif() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let fwd = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..40 {
            p.tick(&world, &fwd);
        }
        let v = p.velocity.x;
        assert!(v > 0.1, "vitesse acquise {v}");

        let x0 = p.position.x;
        p.tick(&world, &PlayerInput::default());
        let moved = p.position.x - x0;
        assert!(moved > 0.1, "l'inertie doit porter le joueur : {moved}");
        assert!(
            (p.velocity.x - v * 0.546).abs() < 1e-4,
            "traînée au sol 0.546 : {} vs {}",
            p.velocity.x,
            v * 0.546
        );

        // Décroissance géométrique puis annulation par MIN_MOVEMENT_DISTANCE.
        let mut prev = p.velocity.x;
        for _ in 0..30 {
            p.tick(&world, &PlayerInput::default());
            if p.velocity.x != 0.0 {
                assert!(p.velocity.x < prev, "la vitesse doit décroître");
                prev = p.velocity.x;
            }
        }
        assert_eq!(p.velocity.x, 0.0, "la dérive résiduelle doit être annulée");
        assert!(p.position.x < 31.0, "le joueur reste sur le sol de test");
    }

    /// En l'air, la traînée Vanilla est 0.91 (et non 0.546).
    #[test]
    fn inertie_air_drag_091() {
        let world = flat_world();
        let mut p = PlayerPhysics::new(Point3::new(1.5, 301.0, 8.5));
        p.velocity = Vector3::new(0.2, 0.0, 0.0);
        p.tick(&world, &PlayerInput::default());
        assert!(!p.on_ground, "le joueur doit être encore en l'air");
        assert!(
            (p.velocity.x - 0.2 * 0.91).abs() < 1e-4,
            "vx={}",
            p.velocity.x
        );
    }

    /// `MIN_MOVEMENT_DISTANCE = 0.003` : sous le seuil la composante est
    /// annulée en fin de tick ; au-dessus elle survit à la traînée.
    #[test]
    fn min_movement_distance_annule_la_derive() {
        let world = flat_world();

        let mut p = grounded(1.5, 8.5);
        p.velocity = Vector3::new(0.002, -0.0784, 0.0);
        p.tick(&world, &PlayerInput::default());
        assert_eq!(p.velocity.x, 0.0, "0.002 < 0.003 doit être annulé");

        let mut q = grounded(1.5, 8.5);
        q.velocity = Vector3::new(0.01, -0.0784, 0.0);
        q.tick(&world, &PlayerInput::default());
        assert!(
            (q.velocity.x - 0.01 * 0.546).abs() < 1e-5,
            "vx={}",
            q.velocity.x
        );
        assert!(q.velocity.x >= MIN_MOVEMENT_DISTANCE);
    }

    /// Saut d'eau Vanilla : `jumpInLiquid` est **additif +0.04** (avant la
    /// traînée 0.8), soit +0.032 après le tick — et non une vitesse imposée 0.20.
    #[test]
    fn saut_dans_leau_additif() {
        let mut world = flat_world();
        for y in 300..=302 {
            world.set_block_world(8, y, 8, BLOCK_WATER);
        }
        let mut p_jump = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        let mut p_idle = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        p_jump.tick(
            &world,
            &PlayerInput {
                jump: true,
                ..Default::default()
            },
        );
        p_idle.tick(&world, &PlayerInput::default());

        assert!(
            (p_jump.velocity.y - p_idle.velocity.y - 0.032).abs() < 1e-4,
            "saut d'eau : {} vs {}",
            p_jump.velocity.y,
            p_idle.velocity.y
        );
        assert!(p_jump.velocity.y > 0.0, "le saut d'eau fait remonter");
        assert!(p_jump.velocity.y < 0.20, "plus de vitesse 0.20 non Vanilla");
    }

    /// Eau : traînée horizontale 0.8 (0.9 en sprint), verticale 0.8.
    #[test]
    fn eau_trainee_horizontale() {
        let mut world = flat_world();
        for y in 300..=302 {
            world.set_block_world(8, y, 8, BLOCK_WATER);
        }

        let mut p = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        p.tick(&world, &PlayerInput::default());
        assert!((p.velocity.x - 0.8).abs() < 1e-4, "vx={}", p.velocity.x);

        let mut s = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        s.sprinting = true;
        s.velocity = Vector3::new(1.0, 0.0, 0.0);
        s.tick(&world, &PlayerInput::default());
        assert!(
            (s.velocity.x - 0.9).abs() < 1e-4,
            "vx sprint={}",
            s.velocity.x
        );
    }

    /// Bassin d'eau profonde : sol de pierre à y=299, eau 300..=310, un chunk.
    /// Écrit directement dans le chunk (pas de ticks de fluides dans ces tests).
    fn deep_water_world() -> World {
        let mut world = World::with_seed(11);
        let arc = world.get_or_create_chunk(0, 0);
        let mut chunk = arc.lock().unwrap();
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_block(x, 299, z, BLOCK_STONE);
                for y in 300..=310 {
                    chunk.set_block(x, y, z, BLOCK_WATER);
                }
            }
        }
        drop(chunk);
        world
    }

    /// **Le joueur nage** : en eau profonde, sauter le fait remonter jusqu'à la
    /// surface (Vanilla `jumpInLiquid` +0.04) ; sans entrée, la traînée
    /// aquatique Vanilla le freine fortement — il ne coule plus au fond.
    #[test]
    fn joueur_nage_et_ne_coule_plus() {
        let world = deep_water_world();

        // (a) Saut maintenu : remontée depuis 5 blocs de profondeur.
        let mut p = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        let jump = PlayerInput {
            jump: true,
            ..Default::default()
        };
        let mut max_y = p.position.y;
        for _ in 0..120 {
            p.tick(&world, &jump);
            max_y = max_y.max(p.position.y);
        }
        assert!(max_y > 310.8, "le joueur remonte à la surface : {max_y}");
        assert!(
            p.position.y > 310.0,
            "il reste en surface : {}",
            p.position.y
        );

        // (b) Sans entrée : chute terminale aquatique ~0.025 bloc/tick.
        let mut q = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        let y0 = q.position.y;
        for _ in 0..40 {
            q.tick(&world, &PlayerInput::default());
        }
        assert!(
            q.velocity.y > -0.03,
            "chute freinée par l'eau : {}",
            q.velocity.y
        );
        assert!(
            y0 - q.position.y < 1.5,
            "il ne coule pas au fond : {}",
            y0 - q.position.y
        );
        assert!(!q.on_ground, "il n'a pas touché le fond");
    }

    /// **Nage** : en sprint sous l'eau, la vitesse verticale suit le regard
    /// (Vanilla `Player.travel` : lerp vers `look.y`), et regarder à
    /// l'horizontale fait **flotter** (la chute est annulée).
    #[test]
    fn nage_suit_le_regard() {
        let world = deep_water_world();

        // Regard vers le haut : la nage fait remonter.
        let mut p = PlayerPhysics::new(Point3::new(8.5, 304.0, 8.5));
        p.sprinting = true;
        p.camera.pitch = -30.0; // regard vers le haut → look.y = +0.5
        let y0 = p.position.y;
        for _ in 0..40 {
            p.tick(&world, &PlayerInput::default());
        }
        assert!(p.swimming, "sprint + sous l'eau = nage");
        assert!(
            p.position.y > y0 + 1.0,
            "nage vers le haut : {}",
            p.position.y
        );

        // Regard horizontal : la vitesse verticale converge vers ~0.
        let mut q = PlayerPhysics::new(Point3::new(8.5, 306.0, 8.5));
        q.sprinting = true;
        q.velocity = Vector3::new(0.0, -0.5, 0.0);
        for _ in 0..40 {
            q.tick(&world, &PlayerInput::default());
        }
        assert!(q.velocity.y > -0.03, "flottabilité : vy={}", q.velocity.y);
        assert!(
            q.position.y > 302.0,
            "il ne coule pas au fond : {}",
            q.position.y
        );
    }

    /// **Nage lissée** : `LivingEntity.updateSwimAmount` monte de 0,09/tick
    /// vers 1 et redescend de 0,09/tick vers 0 ; `getSwimAmount(partialTick)`
    /// interpole `swimAmountO → swimAmount` (`Mth.lerp`). Aucune courbe
    /// inventée : les constantes sont celles de `LivingEntity` (l.2854-2861).
    #[test]
    fn nage_lissee_swim_amount() {
        let world = deep_water_world();
        let mut p = PlayerPhysics::new(Point3::new(8.5, 304.0, 8.5));
        // Avant toute nage, la valeur est nulle et l'interpolation aussi.
        assert_eq!(p.swim_amount, 0.0);
        assert_eq!(p.render_swim_amount(0.5), 0.0);

        p.sprinting = true;
        // 1er tick : `updateSwimAmount` lit la pose du tick précédent (debout),
        // donc la valeur reste à 0 ; elle ne monte qu'au tick suivant.
        p.tick(&world, &PlayerInput::default());
        assert!(p.swimming, "sprint + sous l'eau = nage");
        assert_eq!(p.swim_amount, 0.0, "pose du tick précédent : pas encore de nage");
        p.tick(&world, &PlayerInput::default());
        assert!((p.swim_amount - 0.09).abs() < 1e-6, "montée de 0,09 : {}", p.swim_amount);

        // 12 ticks de plus saturent à 1,0 (0,09 × 12 = 1,08 > 1).
        for _ in 0..12 {
            p.tick(&world, &PlayerInput::default());
        }
        assert_eq!(p.swim_amount, 1.0, "clamp haut à 1");
        assert_eq!(p.prev_swim_amount, 1.0);

        // Sortie de l'eau : descente de 0,09/tick, interpolation au tick.
        p.sprinting = false;
        p.tick(&world, &PlayerInput::default()); // `swimming` était encore vrai
        assert_eq!(p.swim_amount, 1.0, "la cible lit la pose du tick précédent");
        p.tick(&world, &PlayerInput::default());
        assert!(
            (p.swim_amount - 0.91).abs() < 1e-6,
            "descente de 0,09 : {}",
            p.swim_amount
        );
        assert!((p.render_swim_amount(0.5) - 0.955).abs() < 1e-6);
        for _ in 0..12 {
            p.tick(&world, &PlayerInput::default());
        }
        assert_eq!(p.swim_amount, 0.0, "clamp bas à 0");
    }

    /// La détection d'eau utilise l'**état** : une eau qui coule (`level=5`,
    /// fine couche) compte comme de l'eau (Vanilla `getFluidHeight` > 0).
    #[test]
    fn detection_eau_par_etat() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(12);
        let arc = world.get_or_create_chunk(0, 0);
        let flowing = crate::world::block::state_with(BLOCK_WATER, &[("level", "5")]).unwrap();
        arc.lock().unwrap().set_state(8, 300, 8, flowing);

        let mut p = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        p.velocity = Vector3::new(1.0, 0.0, 0.0);
        p.tick(&world, &PlayerInput::default());
        assert!(
            (p.velocity.x - 0.8).abs() < 1e-4,
            "traînée d'eau appliquée : {}",
            p.velocity.x
        );
        assert!(!p.swimming, "pas de nage sans sprint");
    }

    /// Marcher contre une **dalle** (0.5 ≤ STEP_HEIGHT) doit monter dessus.
    #[test]
    fn pas_automatique_dalle() {
        let mut world = flat_world();
        world.set_block_world(10, 300, 8, BLOCK_OAK_SLAB);
        let mut p = grounded(8.5, 8.5);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };

        let mut climbed = false;
        for _ in 0..40 {
            p.tick(&world, &input);
            if p.position.y >= 300.5 - 1e-3 {
                climbed = true;
                break;
            }
        }
        assert!(climbed, "doit monter sur la dalle : y={}", p.position.y);
        assert!(p.on_ground, "on_ground après la montée");
        assert!((p.position.y - 300.5).abs() < 1e-3, "y={}", p.position.y);
    }

    /// Marcher contre un **bloc plein** (1.0 > STEP_HEIGHT) ne monte pas.
    #[test]
    fn pas_automatique_bloc_plein_refuse() {
        let mut world = flat_world();
        world.set_block_world(10, 300, 8, BLOCK_STONE);
        let mut p = grounded(8.5, 8.5);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };

        for _ in 0..40 {
            p.tick(&world, &input);
            assert!(
                p.position.y < 300.05,
                "pas de montée sur un cube : y={}",
                p.position.y
            );
        }
        assert!(
            p.position.x < 9.75,
            "le joueur est bloqué : x={}",
            p.position.x
        );
    }

    /// Accroupi au sol, le joueur ne se laisse pas tomber du bord
    /// (`Player.maybeBackOffFromEdge`).
    #[test]
    fn accroupi_ne_tombe_pas_du_bord() {
        let mut world = World::with_seed(3);
        world.get_or_create_chunk(0, 0);
        for x in 0..8 {
            for z in 0..16 {
                world.set_block_world(x, 299, z, BLOCK_STONE);
            }
        }
        let mut p = grounded(6.0, 8.5);
        p.sneaking = true;
        let input = PlayerInput {
            forward: true,
            sneak: true,
            ..Default::default()
        };

        for _ in 0..120 {
            p.tick(&world, &input);
        }
        assert!(p.on_ground, "le joueur accroupi reste au sol");
        assert!(p.position.y >= 299.9, "pas de chute : y={}", p.position.y);
        assert!(
            p.position.x > 7.5,
            "il avance jusqu'au bord : x={}",
            p.position.x
        );
        assert!(
            p.position.x < 8.35,
            "il s'arrête au bord : x={}",
            p.position.x
        );
    }

    /// Chute libre puis atterrissage : le joueur ne traverse pas le sol
    /// (couverture du smoke test « ne tombe pas à travers le monde »).
    #[test]
    fn atterrit_sans_traverser_le_sol() {
        let world = flat_world();
        let mut p = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        for _ in 0..100 {
            p.tick(&world, &PlayerInput::default());
        }
        assert!(p.on_ground, "le joueur doit atterrir");
        assert!((p.position.y - 300.0).abs() < 1e-3, "y={}", p.position.y);
        assert!(
            p.velocity.y > -0.2,
            "vitesse verticale stabilisée : {}",
            p.velocity.y
        );
    }

    /// **Vol créatif** : gravité nulle (vol stationnaire), saut maintenu =
    /// montée, accroupi = descente, et les deux impulsions s'annulent.
    #[test]
    fn vol_creatif_gravite_nulle_montee_et_descente() {
        let world = flat_world();

        // Stationnaire : la gravité est annulée (`Player.travel` : y × 0.6).
        let mut p = PlayerPhysics::new(Point3::new(1.5, 305.0, 8.5));
        p.flying = true;
        p.tick_flying(&world, &PlayerInput::default());
        assert_eq!(p.velocity.y, 0.0, "gravité nulle en vol");
        let y0 = p.position.y;
        for _ in 0..20 {
            p.tick_flying(&world, &PlayerInput::default());
        }
        assert_eq!(p.position.y, y0, "vol stationnaire stable");

        // Saut maintenu : montée franche, vitesse bornée (0.225 bloc/tick).
        let jump = PlayerInput {
            jump: true,
            ..Default::default()
        };
        for _ in 0..40 {
            p.tick_flying(&world, &jump);
        }
        assert!(p.position.y > y0 + 5.0, "monte : {y0} → {}", p.position.y);
        assert!(
            p.velocity.y > 0.1 && p.velocity.y <= 0.25,
            "vy vol = {}",
            p.velocity.y
        );

        // Accroupi : descente symétrique.
        let mut q = PlayerPhysics::new(Point3::new(1.5, 320.0, 8.5));
        q.flying = true;
        let sneak = PlayerInput {
            sneak: true,
            ..Default::default()
        };
        let y1 = q.position.y;
        for _ in 0..40 {
            q.tick_flying(&world, &sneak);
        }
        assert!(q.position.y < y1 - 5.0, "descend : {y1} → {}", q.position.y);
        assert!(q.velocity.y < -0.1, "vy = {}", q.velocity.y);

        // Saut + accroupi : impulsions opposées → vol stable.
        let mut r = PlayerPhysics::new(Point3::new(1.5, 315.0, 8.5));
        r.flying = true;
        let both = PlayerInput {
            jump: true,
            sneak: true,
            ..Default::default()
        };
        let y2 = r.position.y;
        for _ in 0..20 {
            r.tick_flying(&world, &both);
        }
        assert!((r.position.y - y2).abs() < 1e-3, "impulsions annulées");
    }

    /// **Vol créatif** : accélération `flyingSpeed` (0.05 ; 0.1 en sprint) et
    /// amortissement Vanilla 0.91 en l'air → vitesse de croisière **10.89 b/s**
    /// (0.5444 bloc/tick de déplacement, la vitesse post-traînée tend vers
    /// 0.4954), le double en sprint (21.78 b/s) — valeurs Vanilla du vol.
    #[test]
    fn vol_creatif_vitesse_et_amortissement_horizontal() {
        let world = flat_world();
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };

        let terminal = |sprint: bool| {
            let mut p = PlayerPhysics::new(Point3::new(1.5, 305.0, 8.5));
            p.flying = true;
            p.sprinting = sprint;
            let mut last = 0.0;
            for _ in 0..120 {
                let before = p.position.x;
                p.tick_flying(&world, &input);
                last = p.position.x - before;
            }
            last
        };
        let walk = terminal(false);
        let sprint = terminal(true);
        // Déplacement = vitesse avant traînée : a / (1 − 0.91), a = 0.05 × 0.98.
        assert!((walk - 10.89 / 20.0).abs() < 5e-3, "vitesse de vol {walk}");
        assert!((sprint - 21.78 / 20.0).abs() < 0.02, "sprint ×2 : {sprint}");

        // Traînée : sans entrée, la vitesse décroît ×0.91 par tick en l'air.
        let mut p = PlayerPhysics::new(Point3::new(1.5, 305.0, 8.5));
        p.flying = true;
        p.velocity = Vector3::new(0.5, 0.0, 0.0);
        p.tick_flying(&world, &PlayerInput::default());
        assert!(
            (p.velocity.x - 0.5 * 0.91).abs() < 1e-4,
            "vx={}",
            p.velocity.x
        );
    }

    /// **Spectateur (noclip)** : la physique saute la résolution de collision —
    /// le joueur traverse un mur plein et ne tombe pas (vol permanent).
    #[test]
    fn spectateur_traverse_les_murs_sans_collision() {
        let mut world = flat_world();
        // Mur plein de 3 blocs de haut à x=10, sur la ligne z=8.
        for y in 300..=302 {
            world.set_block_world(10, y, 8, BLOCK_STONE);
        }
        let mut p = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        p.flying = true;
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..40 {
            p.tick_spectator(&input);
        }
        assert!(
            p.position.x > 11.0,
            "le spectateur traverse le mur : x={}",
            p.position.x
        );
        assert!(
            (p.position.y - 300.0).abs() < 1e-3,
            "aucune gravité : y={}",
            p.position.y
        );
        assert!(!p.on_ground, "le spectateur ne touche pas le sol");

        // Même situation en physique normale : le mur bloque (non-régression).
        let mut q = grounded(8.5, 8.5);
        for _ in 0..40 {
            q.tick(&world, &input);
        }
        assert!(
            q.position.x < 9.75,
            "survie bloquée par le mur : x={}",
            q.position.x
        );
    }

    /// `is_in_portal` : vrai si l'AABB du joueur intersecte un bloc
    /// `nether_portal` (détection d'entrée de portail pour l'app).
    #[test]
    fn detection_entree_portail() {
        use crate::world::block::portal::{portal_state, PortalAxis};
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        for y in 300..303 {
            world.set_state_world(
                8,
                y,
                8,
                portal_state(if y == 301 {
                    PortalAxis::Z
                } else {
                    PortalAxis::X
                }),
            );
        }
        let inside = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        assert!(inside.is_in_portal(&world), "le joueur est dans le portail");
        let outside = PlayerPhysics::new(Point3::new(8.5, 303.5, 8.5));
        assert!(!outside.is_in_portal(&world), "au-dessus du portail");
        let beside = PlayerPhysics::new(Point3::new(11.5, 300.0, 8.5));
        assert!(!beside.is_in_portal(&world), "à côté du portail");
    }

    /// `can_place_block` avec les **vraies boîtes** du bloc posé :
    /// une dalle aux pieds du joueur est refusée si elle le chevauche, mais
    /// autorisée s'il est exactement dessus ; un cube plein reste refusé.
    #[test]
    fn can_place_block_dalle_aux_pieds() {
        let mut world = flat_world();
        world.set_block_world(8, 299, 8, BLOCK_OAK_SLAB); // bloc cliqué (support dalle)

        // Dalle posée dans l'espace des pieds (300..300.5) : chevauche l'AABB.
        let inside = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        assert!(
            !inside.can_place_block(&world, (8, 299, 8), Face::Up),
            "dalle chevauchant le joueur → refusée"
        );

        // Joueur debout sur la dalle posée (pieds à 300.5) : aucun chevauchement.
        let on_top = PlayerPhysics::new(Point3::new(8.5, 300.5, 8.5));
        assert!(
            on_top.can_place_block(&world, (8, 299, 8), Face::Up),
            "dalle sous les pieds → autorisée"
        );

        // Bloc plein au même endroit : refusé même « dessus » (cube 300..301).
        assert!(
            !on_top.can_place_block_with_id(&world, (8, 299, 8), Face::Up, BLOCK_STONE),
            "cube plein chevauchant les jambes → refusé"
        );
        assert!(
            on_top.can_place_block_with_id(&world, (8, 299, 8), Face::Up, BLOCK_OAK_SLAB),
            "dalle exacte sous les pieds → autorisée"
        );

        // Cible déjà occupée : refus.
        assert!(
            !on_top.can_place_block(&world, (8, 298, 8), Face::Up),
            "pas de pose dans un bloc non-air"
        );
    }

    /// `options.invertMouse` : l'axe vertical de `apply_mouse_delta` est inversé
    /// (souris vers le bas → on regarde vers le haut), l'axe horizontal intact.
    #[test]
    fn inversion_y_souris() {
        let mut normal = Camera::new(CameraSettings::default());
        normal.apply_mouse_delta(10.0, 10.0);
        assert!(
            normal.pitch > 0.0,
            "sans inversion : dy>0 → pitch>0 (vers le bas)"
        );
        assert!(normal.yaw > 0.0);

        let mut inverted = Camera::new(CameraSettings {
            invert_y: true,
            ..CameraSettings::default()
        });
        inverted.apply_mouse_delta(10.0, 10.0);
        assert!(
            inverted.pitch < 0.0,
            "avec inversion : dy>0 → pitch<0 (vers le haut)"
        );
        assert_eq!(inverted.pitch, -normal.pitch);
        assert_eq!(inverted.yaw, normal.yaw, "le yaw n'est pas inversé");
    }

    // ── Effets de statut (Speed / Slowness / Jump Boost) ────────────────────

    fn effects_with(id: &str, amplifier: i32) -> crate::entity::effect::ActiveEffects {
        let mut effects = crate::entity::effect::ActiveEffects::default();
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

    /// `MobEffectMovementSpeed` : Speed `+20 %`/niveau, Slowness `−15 %`/niveau
    /// (`MULTIPLY_TOTAL`, composés multiplicativement et bornés à 0).
    #[test]
    fn multiplicateur_speed_et_slowness() {
        let none = crate::entity::effect::ActiveEffects::default();
        assert!((movement_multiplier(&none) - 1.0).abs() < 1e-6);

        let speed1 = effects_with(SPEED_EFFECT, 0);
        assert!((movement_multiplier(&speed1) - 1.2).abs() < 1e-6);
        let speed2 = effects_with(SPEED_EFFECT, 1);
        assert!((movement_multiplier(&speed2) - 1.4).abs() < 1e-6);

        let slow1 = effects_with(SLOWNESS_EFFECT, 0);
        assert!((movement_multiplier(&slow1) - 0.85).abs() < 1e-6);
        let slow4 = effects_with(SLOWNESS_EFFECT, 3);
        assert!((movement_multiplier(&slow4) - 0.4).abs() < 1e-6);
        // Slowness VII : 1 − 1,05 → borné à 0 (jamais de vitesse négative).
        let slow7 = effects_with(SLOWNESS_EFFECT, 6);
        assert_eq!(movement_multiplier(&slow7), 0.0);

        // Les deux se composent : 1,2 × 0,85 = 1,02.
        let mut both = speed1;
        both.add(crate::entity::effect::ActiveEffect {
            id: SLOWNESS_EFFECT.to_string(),
            amplifier: 0,
            duration: -1,
            ambient: false,
            show_particles: true,
            show_icon: true,
        });
        assert!((movement_multiplier(&both) - 1.2 * 0.85).abs() < 1e-6);
    }

    /// `LivingEntity.getJumpBoostPower` : `0.42 + 0.1 × (amplifier + 1)` ;
    /// le facteur de bloc multiplie la base `0,42` seulement (miel ×0,5).
    #[test]
    fn impulsion_de_saut_avec_jump_boost() {
        let none = crate::entity::effect::ActiveEffects::default();
        assert!((jump_velocity(&none, JUMP_VELOCITY, 1.0) - 0.42).abs() < 1e-6);
        assert_eq!(jump_boost_power(&none), 0.0);

        let jump1 = effects_with(JUMP_BOOST_EFFECT, 0);
        assert!((jump_velocity(&jump1, JUMP_VELOCITY, 1.0) - 0.52).abs() < 1e-6);
        let jump2 = effects_with(JUMP_BOOST_EFFECT, 1);
        assert!((jump_velocity(&jump2, JUMP_VELOCITY, 1.0) - 0.62).abs() < 1e-6);

        // `getJumpPower = 0,42 × blockJumpFactor + jumpBoostPower`.
        assert!((jump_velocity(&jump2, JUMP_VELOCITY, 0.5) - 0.41).abs() < 1e-6);
    }

    /// La vitesse terminale au sol est multipliée par l'effet Speed (Vanilla
    /// `MOVEMENT_SPEED` : 4,317 m/s → 5,180 m/s au niveau I).
    #[test]
    fn speed_accelere_la_marche_au_sol() {
        let world = flat_world();
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let effects = effects_with(SPEED_EFFECT, 0);
        let multiplier = movement_multiplier(&effects);

        let terminal = |mult: f32| {
            let mut p = grounded(1.5, 8.5);
            p.movement_multiplier = mult;
            let mut last = 0.0;
            for _ in 0..120 {
                let before = p.position.x;
                p.tick(&world, &input);
                last = p.position.x - before;
            }
            last
        };

        let base = terminal(1.0);
        let boosted = terminal(multiplier);
        assert!(
            (boosted - WALK_SPEED * multiplier).abs() < 1e-3,
            "vitesse Speed I : {boosted} vs {}",
            WALK_SPEED * multiplier
        );
        assert!(
            (boosted - base * 1.2).abs() < 1e-3,
            "×1,2 : {base} → {boosted}"
        );
    }

    /// Propriétés physiques des blocs (Vanilla `Block`/`Entity`) : friction
    /// de la glace/slime, facteur de vitesse du sable des âmes/miel et
    /// facteur de saut du miel, appliqués par la physique du joueur.
    #[test]
    fn friction_glace_facteurs_sable_ames_et_miel() {
        use crate::world::block::{
            block_friction, block_jump_factor, block_speed_factor,
        };
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |n: &str| crate::minecraft_data::id_by_name(n).expect(n);
        assert_eq!(block_friction(id("stone")), 0.6);
        assert_eq!(block_friction(id("ice")), 0.98);
        assert_eq!(block_friction(id("packed_ice")), 0.98);
        assert_eq!(block_friction(id("blue_ice")), 0.989);
        assert_eq!(block_friction(id("slime_block")), 0.8);
        assert_eq!(block_speed_factor(id("soul_sand")), 0.4);
        assert_eq!(block_speed_factor(id("honey_block")), 0.4);
        assert_eq!(block_jump_factor(id("honey_block")), 0.5);
        assert_eq!(block_jump_factor(id("stone")), 1.0);

        let input = PlayerInput { forward: true, ..Default::default() };
        let run = |floor: &str| -> f32 {
            let mut world = flat_world();
            if floor != "stone" {
                let st = crate::world::block::default_state(id(floor));
                for x in 0..32 {
                    for z in 0..16 {
                        world.set_state_world(x, 299, z, st);
                    }
                }
            }
            let mut p = grounded(1.5, 8.5);
            let mut last = 0.0;
            for _ in 0..120 {
                let before = p.position.x;
                p.tick(&world, &input);
                last = p.position.x - before;
            }
            last
        };
        let stone = run("stone");
        let soul = run("soul_sand");
        assert!(soul < stone * 0.8, "sable des âmes ralentit : {soul} vs {stone}");
        // Glace : la vitesse acquise décroît bien plus lentement (glissade).
        let coast = |floor: &str| -> f32 {
            let mut world = flat_world();
            let st = crate::world::block::default_state(id(floor));
            for x in 0..32 {
                for z in 0..16 {
                    world.set_state_world(x, 299, z, st);
                }
            }
            let mut p = grounded(1.5, 8.5);
            p.velocity.x = 0.5;
            let start = p.position.x;
            let idle = PlayerInput::default();
            for _ in 0..15 {
                p.tick(&world, &idle);
            }
            p.position.x - start
        };
        let stone_coast = coast("stone");
        let ice_coast = coast("ice");
        assert!(
            ice_coast > stone_coast * 1.5,
            "glisse sur la glace : {ice_coast} vs {stone_coast}"
        );

        // Saut sur miel : base 0,42 × 0,5 = 0,21 (Jump Boost nul).
        let mut world = flat_world();
        let honey = crate::world::block::default_state(id("honey_block"));
        for x in 0..32 {
            for z in 0..16 {
                world.set_state_world(x, 299, z, honey);
            }
        }
        let jump = PlayerInput { jump: true, ..Default::default() };
        let mut hp = grounded(8.5, 8.5);
        hp.tick(&world, &jump);
        let mut sp = grounded(8.5, 8.5);
        let stone_world = flat_world();
        sp.tick(&stone_world, &jump);
        assert!(
            (sp.velocity.y - hp.velocity.y - 0.21 * 0.98).abs() < 1e-4,
            "saut miel {} vs pierre {}",
            hp.velocity.y,
            sp.velocity.y
        );
    }

    /// L'impulsion appliquée par `tick` est bien `jump_power` (Jump Boost II :
    /// +0,2 par rapport au saut de base, avant gravité/traînée).
    #[test]
    fn jump_boost_applique_par_le_tick() {
        let world = flat_world();
        let effects = effects_with(JUMP_BOOST_EFFECT, 1);
        let input = PlayerInput {
            jump: true,
            ..Default::default()
        };

        let mut boosted = grounded(1.5, 8.5);
        boosted.jump_power = jump_velocity(&effects, JUMP_VELOCITY, 1.0);
        boosted.tick(&world, &input);

        let mut base = grounded(1.5, 8.5);
        base.tick(&world, &input);

        assert!(
            (boosted.velocity.y - base.velocity.y - 0.2 * 0.98).abs() < 1e-4,
            "vy boost {} vs base {}",
            boosted.velocity.y,
            base.velocity.y
        );
    }

    /// `Entity.fallDistance` : accumulée sur les déplacements descendants,
    /// annulée par l'eau (`resetFallDistance`) ; consommée à l'atterrissage
    /// par `app::gameplay::update_environment`.
    #[test]
    fn distance_de_chute_accumulee_et_annulee_par_leau() {
        let world = flat_world();
        let mut p = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        for _ in 0..40 {
            p.tick(&world, &PlayerInput::default());
        }
        assert!(p.on_ground, "atterri");
        assert!(
            p.fall_distance > 4.0 && p.fall_distance <= 5.0,
            "chute de 5 blocs accumulée : {}",
            p.fall_distance
        );

        // Eau : la distance est annulée dès que les pieds touchent l'eau.
        let mut wet = flat_world();
        for y in 300..=303 {
            wet.set_block_world(8, y, 8, BLOCK_WATER);
        }
        let mut q = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        for _ in 0..80 {
            q.tick(&wet, &PlayerInput::default());
        }
        assert!(
            q.fall_distance < 0.5,
            "distance annulée par l'eau : {}",
            q.fall_distance
        );
    }

    /// `LivingEntity.tick` : à l'arrêt, le corps est écrêté à 50° de la tête ;
    /// il suit la direction de déplacement en marche et la vue pendant l'attaque.
    /// Le lacet est interpolé et passe par le plus court chemin.
    #[test]
    fn lacet_du_corps_lisse_et_interpole() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        p.camera.yaw = 90.0;
        p.tick(&world, &PlayerInput::default());
        assert!((p.render_body_yaw(0.0) - 0.0).abs() < 1e-6, "départ");
        let after = p.render_body_yaw(1.0);
        assert!(
            (after - (90.0 - 50.0)).abs() < 1e-4,
            "corps écrêté à 50° de la tête : {after}"
        );
        // Interpolation frame : moitié du chemin entre l'ancien et le nouveau.
        let mid = p.render_body_yaw(0.5);
        assert!((mid - after * 0.5).abs() < 1e-4, "mi-tick = {mid}");

        // Wraparound : 350° → 10° avance de +20°, pas de −340°.
        p.prev_body_yaw = 350.0;
        p.body_yaw = 10.0;
        let short = p.render_body_yaw(0.5);
        assert!(
            (short - 0.0).abs() < 1e-4 || (short - 360.0).abs() < 1e-4,
            "chemin court = {short}"
        );
    }

    /// `LocalPlayer.xBob`/`yBob` : lissage 0,5 vers le pitch/lacet courants,
    /// interpolés au rendu (`Mth.lerp(partialTick, oBob, bob)`).
    #[test]
    fn head_bob_suit_pitch_et_lacet() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        p.camera.pitch = 40.0;
        p.camera.yaw = 30.0;
        p.tick(&world, &PlayerInput::default());
        assert!((p.render_x_bob(0.0) - 0.0).abs() < 1e-5);
        assert!((p.render_x_bob(1.0) - 20.0).abs() < 1e-4, "{}", p.render_x_bob(1.0));
        assert!((p.render_y_bob(1.0) - 15.0).abs() < 1e-4, "{}", p.render_y_bob(1.0));
        // Tick suivant : la valeur précédente est celle du tick d'avant.
        p.tick(&world, &PlayerInput::default());
        assert!((p.render_x_bob(0.0) - 20.0).abs() < 1e-4);
        assert!((p.render_x_bob(1.0) - 30.0).abs() < 1e-4, "{}", p.render_x_bob(1.0));
    }

    /// Coup : `start_swing` arme 6 ticks, `render_attack` progresse de 0 à 1
    /// avec interpolation, puis revient au repos (pose nulle).
    #[test]
    fn animation_de_coup_progresse_et_se_termine() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        p.start_swing();
        assert_eq!(p.render_attack(0.0), 0.0);
        assert_eq!(p.render_attack(1.0), 0.0);
        for _ in 0..3 {
            p.tick(&world, &PlayerInput::default());
        }
        let mid = p.render_attack(1.0);
        assert!((mid - 0.5).abs() < 1e-6, "mi-coup = {mid}");
        for _ in 0..4 {
            p.tick(&world, &PlayerInput::default());
        }
        assert_eq!(p.swing_ticks, 0);
        // La pose (`sin(π × attaque)`) est retombée à zéro.
        assert!((p.render_attack(1.0) * std::f32::consts::PI).sin().abs() < 1e-6);
    }

    /// Recharge d'attaque : délai `1/ATTACK_SPEED × 20`, scale écrêté à 1 et
    /// remise à zéro par `reset_attack_strength_ticker` (`Player`, l.1882-1891).
    #[test]
    fn recharge_attaque_vanilla() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        // Épée : 4,0 − 2,4 = 1,6 attaque/s → 12,5 ticks.
        assert_eq!(PlayerPhysics::current_item_attack_strength_delay(1.6), 12.5);
        // Main nue : 4,0 attaques/s → 5 ticks.
        assert_eq!(PlayerPhysics::current_item_attack_strength_delay(4.0), 5.0);
        assert_eq!(p.attack_strength_ticker, 0);
        assert_eq!(p.get_attack_strength_scale(0.0, 1.6), 0.0);
        for _ in 0..6 {
            p.tick(&world, &PlayerInput::default());
        }
        // (6 + 0,5) / 12,5 = 0,52.
        assert!((p.get_attack_strength_scale(0.5, 1.6) - 0.52).abs() < 1e-6);
        for _ in 0..7 {
            p.tick(&world, &PlayerInput::default());
        }
        // 13 ticks > 12,5 : écrêté à 1.
        assert_eq!(p.get_attack_strength_scale(0.0, 1.6), 1.0);
        p.reset_attack_strength_ticker();
        assert_eq!(p.attack_strength_ticker, 0);
        assert_eq!(p.get_attack_strength_scale(0.0, 1.6), 0.0);
    }

    /// `airborne` suit le contact au sol avec lissage (pas de snap à
    /// l'atterrissage) et s'interpole au rendu.
    #[test]
    fn en_air_lisse_et_interpole() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        assert_eq!(p.render_airborne(1.0), 0.0);
        p.velocity.y = 0.42;
        p.on_ground = false;
        p.tick(&world, &PlayerInput::default());
        let a = p.render_airborne(1.0);
        assert!((a - AIRBORNE_FOLLOW).abs() < 1e-6, "premier tick = {a}");
        assert!((p.render_airborne(0.0) - 0.0).abs() < 1e-6);
        // En l'air, la cible reste 1 : le lissage continue de monter.
        for _ in 0..5 {
            p.velocity.y = 0.42;
            p.on_ground = false;
            p.tick(&world, &PlayerInput::default());
        }
        assert!(p.render_airborne(1.0) > 0.6);
        // Atterrissage : redescend progressivement, jamais d'un coup à 0.
        let before_land = p.render_airborne(1.0);
        p.on_ground = true;
        p.airborne = before_land;
        p.prev_airborne = before_land;
        p.end_render_tick();
        let landed = p.render_airborne(1.0);
        assert!(
            landed < before_land && landed > 0.0,
            "atterrissage = {landed}"
        );
    }

    /// `GameRenderer.bobView` : phase `−(walkDist + Δ·partial)`, amplitude
    /// `lerp(partial, oBob, bob)`, constantes 0,5 / 3 / 5 et décalage −0,2.
    #[test]
    fn bob_view_formule_vanilla() {
        let wb = walk_bob(0.25, 0.15, 0.08, 0.06, 0.5);
        let phase = -(0.25 + 0.1 * 0.5);
        let amplitude = 0.06 + (0.08 - 0.06) * 0.5;
        let angle = phase * std::f32::consts::PI;
        let expected = WalkBob {
            translate: Vector3::new(
                angle.sin() * amplitude * 0.5,
                -(angle.cos() * amplitude).abs(),
                0.0,
            ),
            rotate_z: angle.sin() * amplitude * 3.0,
            rotate_x: ((angle - 0.2).cos() * amplitude).abs() * 5.0,
        };
        assert!((wb.translate.x - expected.translate.x).abs() < 1e-6);
        assert!((wb.translate.y - expected.translate.y).abs() < 1e-6);
        assert!((wb.translate.z).abs() < 1e-6);
        assert!((wb.rotate_z - expected.rotate_z).abs() < 1e-6);
        assert!((wb.rotate_x - expected.rotate_x).abs() < 1e-6);
        // Ordre de grandeur Vanilla : petit décalage et rotations douces.
        assert!(wb.translate.x.abs() <= amplitude * 0.5 + 1e-6);
        assert!(wb.translate.y <= 0.0 && wb.translate.y >= -amplitude - 1e-6);
        assert!(wb.rotate_z.abs() <= amplitude * 3.0 + 1e-6);
        assert!(wb.rotate_x <= amplitude * 5.0 + 1e-6);
        // Phase nulle (arrêt net) : aucune oscillation.
        let rest = walk_bob(1.0, 1.0, 0.0, 0.0, 0.5);
        assert_eq!(rest.translate, Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(rest.rotate_z, 0.0);
        assert_eq!(rest.rotate_x, 0.0);
    }

    /// `GameRenderer.bobHurt` : `sin(((hurtTime−partial)/duration)⁴·π)`,
    /// tilt `−f·14·damageTiltStrength`, `None` quand le coup est fini.
    #[test]
    fn tilt_degats_formule_vanilla() {
        // hurtTime = 10, duration = 10, partial = 0 → f = 1 → sin(π) = 0.
        let start = hurt_tilt_degrees(10, 10, 0.0, 0.0, 1.0).unwrap();
        assert!(start.abs() < 1e-5, "début du coup = {start}");
        // hurtTime = 5, partial = 0 → f = 0,5 → sin(0,0625π)·14.
        let mid = hurt_tilt_degrees(5, 10, 0.0, 0.0, 1.0).unwrap();
        let expected = -(0.5f32.powi(4) * std::f32::consts::PI).sin() * 14.0;
        assert!((mid - expected).abs() < 1e-5, "milieu = {mid} vs {expected}");
        assert!(mid < 0.0);
        // `damageTiltStrength` = 0 → aucun tilt.
        assert_eq!(hurt_tilt_degrees(5, 10, 0.0, 0.0, 0.0), Some(0.0));
        // Coup terminé (`hurtTime − partial < 0`).
        assert_eq!(hurt_tilt_degrees(0, 10, 0.0, 0.5, 1.0), None);
        // Mort : `40 − 8000/(min(deathTime+partial,20)+200)`.
        assert!((death_tilt_degrees(20, 0.0).unwrap() - 3.636_363_7).abs() < 1e-4);
        assert_eq!(death_tilt_degrees(0, 0.0), None);
    }

    /// `AbstractClientPlayer.getFieldOfViewModifier` : sprint, vol, arc,
    /// lunette et `fovEffectScale`.
    #[test]
    fn modificateur_fov_vanilla() {
        let walk = field_of_view_modifier(false, 0.1, 0.1, None, false, 1.0);
        assert!((walk - 1.0).abs() < 1e-6);
        // Sprint : attribut 0,1 × 1,3 → (1,3 + 1)/2 = 1,15.
        let sprint = field_of_view_modifier(false, 0.13, 0.1, None, false, 1.0);
        assert!((sprint - 1.15).abs() < 1e-6);
        // Vol : ×1,1.
        let fly = field_of_view_modifier(true, 0.1, 0.1, None, false, 1.0);
        assert!((fly - 1.1).abs() < 1e-6);
        // Arc : 10 ticks → f1 = 0,5² = 0,25 → ×(1 − 0,25·0,15).
        let bow10 = field_of_view_modifier(false, 0.1, 0.1, Some(10), false, 1.0);
        assert!((bow10 - 0.9625).abs() < 1e-6);
        // Arc tendu (≥ 20 ticks) : ×0,85.
        let bow20 = field_of_view_modifier(false, 0.1, 0.1, Some(20), false, 1.0);
        assert!((bow20 - 0.85).abs() < 1e-6);
        // `fovEffectScale` = 0,5 : moitié de l'écart à 1.
        let scaled = field_of_view_modifier(false, 0.13, 0.1, None, false, 0.5);
        assert!((scaled - 1.075).abs() < 1e-6);
        // Lunette : retour direct 0,1 (non affecté par l'échelle).
        let scope = field_of_view_modifier(false, 0.1, 0.1, None, true, 0.5);
        assert!((scope - 0.1).abs() < 1e-6);
    }

    /// `GameRenderer.tickFov` : `fov += (cible − fov)·0,5`, bornes [0,1 ; 1,5].
    #[test]
    fn lissage_fov_vanilla() {
        assert!((smoothed_fov(1.0, 1.15) - 1.075).abs() < 1e-6);
        assert!((smoothed_fov(1.0, 100.0) - 1.5).abs() < 1e-6);
        assert!((smoothed_fov(1.0, -100.0) - 0.1).abs() < 1e-6);
        // Point fixe.
        assert!((smoothed_fov(1.15, 1.15) - 1.15).abs() < 1e-6);
    }

    /// `GameRenderer.getFov` : base × lerp(old, cur), mort et fluides.
    #[test]
    fn get_fov_vanilla() {
        // Base 70°, aucun modificateur.
        assert!((get_fov_degrees(70.0, 1.0, 1.0, 0.5, false, 0, None) - 70.0).abs() < 1e-6);
        // Sprint interpolé à mi-tick : 70 × 1,075.
        let sprint = get_fov_degrees(70.0, 1.0, 1.15, 0.5, false, 0, None);
        assert!((sprint - 75.25).abs() < 1e-5, "sprint = {sprint}");
        // Eau/lave : ×0,85714287 à pleine échelle.
        let water = get_fov_degrees(70.0, 1.0, 1.0, 0.0, false, 0, Some(1.0));
        assert!((water - 70.0 * 0.857_142_87).abs() < 1e-5, "eau = {water}");
        // Mort (deathTime 20, partial 0) : division par 1,076923.
        let dead = get_fov_degrees(70.0, 1.0, 1.0, 0.0, true, 20, None);
        let divisor = (1.0 - 500.0 / 520.0) * 2.0 + 1.0;
        assert!((dead - 70.0 / divisor).abs() < 1e-5, "mort = {dead}");
    }

    /// La physique alimente `walkDist`/`bob` (marche) et `hurtTime`
    /// (`sync_hurt`), avec décrément au tick suivant (`LivingEntity.baseTick`).
    #[test]
    fn etat_bob_et_hurt_suit_les_ticks() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..30 {
            p.tick(&world, &input);
        }
        assert!(p.walk_dist > 0.0, "walkDist = {}", p.walk_dist);
        assert!(p.bob > 0.0, "bob = {}", p.bob);
        assert!(p.prev_walk_dist > 0.0);
        let wb = p.render_walk_bob(0.5);
        assert!(wb.translate.y <= 0.0);
        // Coup : `sync_hurt` arme 10 ticks, le tick suivant décrémente à 9.
        p.sync_hurt(1);
        assert_eq!(p.hurt_time, 10);
        assert_eq!(p.hurt_duration, 10);
        p.tick(&world, &input);
        assert_eq!(p.hurt_time, 9);
        // Le même événement n'est pas rejoué.
        p.sync_hurt(1);
        assert_eq!(p.hurt_time, 9);
        // Tilt actif, teinte de modèle normalisée.
        assert!(p.render_hurt_tilt(0.0, 1.0).is_some());
        assert!(p.render_hurt(0.0) > 0.0);
    }

    /// `Gui.renderPlayerHealth` : `displayHealth` reste figé pendant 1 s
    /// (20 ticks) après un coup et `healthBlinkTime` clignote (20 ticks en
    /// baisse, 10 en hausse), calculé **avant** la mise à jour des compteurs.
    #[test]
    fn affichage_des_coeurs_et_clignotement() {
        let mut p = PlayerPhysics::new(Point3::new(0.0, 0.0, 0.0));
        // Premier rendu : `displayHealth` initialisé aux PV courants.
        assert_eq!(p.update_heart_display(20, 0, 0), (20, false));

        // Baisse 20 → 15 avec invulnérabilité : le clignotement de cette frame
        // vaut encore false (Java calcule `flag` avant), puis 20 ticks.
        assert_eq!(p.update_heart_display(15, 10, 30), (20, false));
        // (50 − 31) / 3 = 6 → pair : pas de clignotement.
        assert_eq!(p.update_heart_display(15, 10, 31), (20, false));
        // (50 − 41) / 3 = 3 → impair : texture clignotante.
        assert_eq!(p.update_heart_display(15, 10, 41), (20, true));
        // 21 ticks après le coup : `displayHealth` rejoint les PV réels.
        assert_eq!(p.update_heart_display(15, 10, 51), (15, false));

        // Hausse 15 → 18 : clignotement plus court (10 ticks → fin à 70).
        assert_eq!(p.update_heart_display(18, 10, 60), (15, false));
        assert_eq!(p.update_heart_display(18, 10, 66), (15, true));
        // Hors invulnérabilité : aucun nouveau clignotement.
        let before = p.hud_health_blink_time;
        assert_eq!(p.update_heart_display(16, 0, 62), (15, false));
        assert_eq!(p.hud_health_blink_time, before);

        p.reset_heart_display();
        assert_eq!(p.update_heart_display(7, 0, 100), (7, false));
    }

    /// `LocalPlayer.handleNetherPortalClient` : portail (+0,0125), nausée
    /// lointaine (+0,006666667), décroissance (−0,05), bornes [0, 1].
    #[test]
    fn intensite_warp_portail_et_nausee() {
        // Portail : montée de 0,0125 par tick, plafonnée à 1.
        let mut v = 0.0;
        for _ in 0..200 {
            v = next_spinning_effect_intensity(v, true, None);
        }
        assert!((v - 1.0).abs() < 1e-6, "intensité plafonnée : {v}");

        // Nausée infinie ou restante > 60 ticks : +0,006666667.
        for duration in [-1, 61, 200] {
            let v = next_spinning_effect_intensity(0.0, false, Some(duration));
            assert!(
                (v - SPINNING_CONFUSION_RISE).abs() < 1e-9,
                "nausée {duration} : {v}"
            );
        }
        // `endsWithin(60)` : la nausée ne monte plus (décroissance si > 0).
        assert_eq!(
            next_spinning_effect_intensity(0.0, false, Some(60)),
            0.0
        );
        assert!(
            (next_spinning_effect_intensity(0.2, false, Some(60)) - 0.15).abs() < 1e-6
        );

        // Plus aucune source : −0,05 jusqu'à 0.
        assert!(
            (next_spinning_effect_intensity(0.2, false, None) - 0.15).abs() < 1e-6
        );
        assert_eq!(next_spinning_effect_intensity(0.02, false, None), 0.0);
        assert_eq!(next_spinning_effect_intensity(0.0, false, None), 0.0);
        // Le portail prime sur la nausée.
        assert!(
            (next_spinning_effect_intensity(0.5, true, Some(200)) - 0.5125).abs() < 1e-6
        );
    }

    /// `Mth.lerp(partialTick, oSpinningEffectIntensity, …)` et remise à zéro.
    #[test]
    fn interpolation_intensite_warp() {
        let mut p = PlayerPhysics::new(Point3::new(0.0, 0.0, 0.0));
        p.update_spinning_effect(true, None);
        // o = 0 (tick précédent), courant = 0,0125.
        assert!((p.render_spinning_intensity(0.0) - 0.0).abs() < 1e-9);
        assert!((p.render_spinning_intensity(0.5) - 0.00625).abs() < 1e-7);
        assert!((p.render_spinning_intensity(1.0) - 0.0125).abs() < 1e-9);
        p.reset_spinning_effect();
        assert_eq!(p.spinning_effect_intensity, 0.0);
        assert_eq!(p.render_spinning_intensity(0.5), 0.0);
    }

    /// `GameRenderer.renderLevel` : angle `(tick + partial) × i`, `i = 7`
    /// avec nausée sinon 20 ; `f2 = 5/(f1²+5) − f1×0,04` puis `f2²`.
    #[test]
    fn warp_projection_angle_et_echelle() {
        let warp = spinning_warp(1.0, 0.0, 10, false).expect("warp actif");
        assert!((warp.angle_deg - 200.0).abs() < 1e-6, "{warp:?}");
        let f2 = 5.0 / 6.0 - 0.04;
        assert!((warp.scale_x - 1.0 / (f2 * f2)).abs() < 1e-6);

        let confusion = spinning_warp(1.0, 0.5, 10, true).expect("warp nausée");
        assert!((confusion.angle_deg - 73.5).abs() < 1e-6, "{confusion:?}");

        // Aucune intensité : aucune transformation (non-régression).
        assert!(spinning_warp(0.0, 0.0, 10, true).is_none());
    }

    /// Matrice : rotation de 360° autour de l'axe n = (0, √2/2, √2/2) →
    /// simple mise à l'échelle X ; l'axe n est invariant.
    #[test]
    fn matrice_warp_rotation_et_axe() {
        let warp = spinning_warp(1.0, 0.0, 18, false).expect("warp actif");
        assert!((warp.angle_deg - 360.0).abs() < 1e-4);
        let m = spinning_warp_matrix(&warp);
        let expected = Matrix4::from_nonuniform_scale(warp.scale_x, 1.0, 1.0);
        for row in 0..4 {
            for col in 0..4 {
                let (got, want) = (m[row][col], expected[row][col]);
                assert!((got - want).abs() < 1e-4, "[{row}][{col}] {got} vs {want}");
            }
        }

        let axis = cgmath::Vector4::new(
            0.0,
            std::f32::consts::SQRT_2 / 2.0,
            std::f32::consts::SQRT_2 / 2.0,
            0.0,
        );
        let out = m * axis;
        assert!((out - axis).magnitude() < 1e-5, "axe invariant : {out:?}");
    }

    /// **Bordure en vol créatif** : `tick_flying` résout les collisions de
    /// blocs (contrairement au spectateur) ; la bordure du monde doit aussi
    /// bloquer. Le mur est au plan `ceil(maxX)`.
    #[test]
    fn bordure_bloque_le_vol() {
        let mut world = flat_world();
        world.border_collision = Some(crate::world::world_border::BorderCollision {
            min_x: 0.0,
            max_x: 5.0,
            min_z: 0.0,
            max_z: 16.0,
        });
        // Yaw 0 → `forward_vector` = +X ; vol à y=310, hors des blocs.
        let mut p = PlayerPhysics::new(Point3::new(4.0, 310.0, 8.5));
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..60 {
            p.tick_flying(&world, &input);
        }
        // AABB maxX = x + 0.3 → x ≤ 4.7.
        assert!(
            p.position.x <= 4.7 + 1e-3,
            "vol bloqué par la bordure : x={}",
            p.position.x
        );
        assert!(
            p.position.x >= 4.6,
            "il a bien atteint le mur : {}",
            p.position.x
        );
        assert!(!p.on_ground);
    }

    /// **Bordure en nage** : la physique aquatique (`tick`) utilise le même
    /// `resolve_collision`, donc les quatre plans bloquent aussi sous l'eau.
    #[test]
    fn bordure_bloque_la_nage() {
        let mut world = deep_water_world();
        world.border_collision = Some(crate::world::world_border::BorderCollision {
            min_x: 0.0,
            max_x: 5.0,
            min_z: 0.0,
            max_z: 16.0,
        });
        let mut p = PlayerPhysics::new(Point3::new(4.0, 305.0, 8.5));
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..200 {
            p.tick(&world, &input);
        }
        assert!(
            p.position.x <= 4.7 + 1e-3,
            "nage bloquée par la bordure : x={}",
            p.position.x
        );
        assert!(
            p.position.x >= 4.6,
            "il a bien atteint le mur : {}",
            p.position.x
        );
    }

    // ── Vol plané (élytre) ──────────────────────────────────────────────────

    fn flyer() -> PlayerPhysics {
        let mut p = PlayerPhysics::new(Point3::new(1.5, 200.0, 8.5));
        p.on_ground = false;
        p.elytra_fly_enabled = true;
        p
    }

    /// `Player.tryToStartFallFlying` : les quatre refus Vanilla (sol, déjà en
    /// vol, eau, lévitation) et le refus d'une élytre inutilisable ; un appel
    /// réussi pose `fall_flying`.
    #[test]
    fn demarrage_du_vol_elytre_conditions() {
        let mut p = flyer();
        assert!(p.try_to_start_fall_flying());
        assert!(p.fall_flying);

        let mut on_ground = flyer();
        on_ground.on_ground = true;
        assert!(!on_ground.try_to_start_fall_flying());
        assert!(!on_ground.fall_flying);

        let mut already = flyer();
        already.fall_flying = true;
        assert!(!already.try_to_start_fall_flying());
        assert!(already.fall_flying);

        let mut water = flyer();
        water.in_water = true;
        assert!(!water.try_to_start_fall_flying());
        assert!(!water.fall_flying);

        let mut levitating = flyer();
        levitating.levitation = true;
        assert!(!levitating.try_to_start_fall_flying());
        assert!(!levitating.fall_flying);

        let mut broken = flyer();
        broken.elytra_fly_enabled = false;
        assert!(!broken.try_to_start_fall_flying());
        assert!(!broken.fall_flying);

        // `stopFallFlying` finit toujours faux.
        let mut stop = flyer();
        stop.fall_flying = true;
        stop.stop_fall_flying();
        assert!(!stop.fall_flying);
    }

    /// Première intégration exacte de `LivingEntity.travel` (branche élytre),
    /// vol horizontal, vitesse initiale 0,3 : les valeurs sont calculées à la
    /// main depuis le Java (`d0 = 0.08`, `d5 = cos²(f) × min(1, d4/0.4)`,
    /// `d6 = vy × −0.1 × d5`, alignement ×0,1, puis ×(0,99 / 0,98 / 0,99)).
    #[test]
    fn trajectoire_elytre_horizontale_exacte() {
        let world = flat_world();
        let mut p = flyer();
        p.position = Point3::new(1.5, 200.0, 8.5);
        p.fall_flying = true;
        p.velocity = Vector3::new(0.3, 0.0, 0.0);
        p.camera.yaw = 0.0; // Rust : +X
        p.camera.pitch = 0.0;
        p.tick(&world, &PlayerInput::default());

        // vy = 0.08 × (−1 + 0.75) = −0.02 ; d6 = 0.002 ; vy = −0.018 ;
        // vx = 0.302 puis 0.3018 ; ×0.99 = 0.298782.
        assert!((p.velocity.x - 0.298_782).abs() < 1e-5, "vx={}", p.velocity.x);
        assert!((p.velocity.y - -0.017_64).abs() < 1e-5, "vy={}", p.velocity.y);
        assert!(p.velocity.z.abs() < 1e-7);
        assert!((p.position.x - 1.798_782).abs() < 1e-5, "x={}", p.position.x);
        assert_eq!(p.fall_fly_ticks, 1);
        assert!(p.fly_dist > 0.0);
    }

    /// Le pitch commande la trajectoire : regarder vers le haut (`pitch < 0`
    /// en convention Rust) fait moins perdre d'altitude que l'horizontale, et
    /// piquer (`pitch > 0`) fait perdre davantage à la première intégration.
    #[test]
    fn trajectoire_elytre_pitch() {
        let world = flat_world();
        let run = |pitch: f32| {
            let mut p = flyer();
            p.fall_flying = true;
            p.velocity = Vector3::new(0.3, 0.0, 0.0);
            p.camera.yaw = 0.0;
            p.camera.pitch = pitch;
            p.tick(&world, &PlayerInput::default());
            (p.velocity.y, p.velocity.x)
        };
        let (level_y, _) = run(0.0);
        let (up_y, _) = run(-30.0);
        let (down_y, _) = run(30.0);
        assert!(up_y > level_y, "montée {up_y} vs niveau {level_y}");
        assert!(down_y < level_y, "piqué {down_y} vs niveau {level_y}");
    }

    /// `LivingEntity.updateFallFlying` émet `GameEvent.ELYTRA_GLIDE` tous les
    /// 10 ticks de vol plané : le drapeau de sortie n'est vrai qu'aux ticks
    /// 10, 20, … (pas aux 9 premiers).
    #[test]
    fn drapeau_elytra_glide_tous_les_dix_ticks() {
        let world = flat_world();
        let mut p = flyer();
        p.fall_flying = true;
        p.velocity = Vector3::new(0.3, 0.0, 0.0);
        p.camera.yaw = 0.0;
        p.camera.pitch = 0.0;
        for tick in 1..=10 {
            p.tick(&world, &PlayerInput::default());
            assert_eq!(
                p.elytra_glide_event,
                tick % 10 == 0,
                "elytra_glide au tick {tick}"
            );
            assert_eq!(p.fall_fly_ticks, tick);
        }
    }

    /// Un atterrissage coupe le vol (`if onGround setSharedFlag(7, false)`) et
    /// laisse `fallDistance` pour les dégâts de chute de `update_environment`.
    #[test]
    fn atterrissage_coupe_le_vol() {
        let world = flat_world();
        let mut p = flyer();
        // Pieds à 300 : le bloc 299 (placé par `flat_world`) est le sol.
        p.position = Point3::new(1.5, 300.0, 8.5);
        p.on_ground = false;
        p.fall_flying = true;
        p.velocity = Vector3::new(0.3, -0.2, 0.0);
        p.camera.pitch = 0.0;
        p.fall_distance = 4.0;
        p.tick(&world, &PlayerInput::default());
        assert!(p.on_ground, "le joueur doit toucher le sol");
        assert!(!p.fall_flying, "le vol s'arrête à l'atterrissage");
        assert_eq!(p.fall_fly_ticks, 0);
        assert!(p.fall_distance > 0.0, "chute conservée pour les dégâts");
    }

    /// `updateFallFlying` retire le drapeau dès que l'élytre n'est plus
    /// utilisable (durabilité à 431/432, retrait), même en l'air.
    #[test]
    fn elytre_inutilisable_stoppe_le_vol() {
        let world = flat_world();
        let mut p = flyer();
        p.fall_flying = true;
        p.elytra_fly_enabled = false;
        p.tick(&world, &PlayerInput::default());
        assert!(!p.fall_flying);
        assert_eq!(p.fall_fly_ticks, 0);
    }

    /// `checkSlowFallDistance` : en vol plané peu descendant (`vy > −0.5`), une
    /// distance de chute supérieure à 1 est ramenée à 1 avant `travel`.
    #[test]
    fn vol_plene_ecrête_la_distance_de_chute() {
        let world = flat_world();
        let mut p = flyer();
        p.fall_flying = true;
        p.velocity = Vector3::new(0.3, -0.1, 0.0);
        p.camera.pitch = 0.0;
        p.fall_distance = 8.0;
        p.tick(&world, &PlayerInput::default());
        // Cap à 1, puis accumulation du petit déplacement descendant du tick
        // (aucune chute libre : vy reste > −0.5).
        assert!(
            p.fall_distance <= 1.2,
            "distance de chute = {}",
            p.fall_distance
        );
    }

    /// Usure Vanilla : `i = fallFlyTicks + 1`, `i % 10 == 0` et
    /// `(i / 10) % 2 == 0` → 1 point aux ticks 20, 40, 60 (1/s), pas aux
    /// ticks intermédiaires.
    #[test]
    fn usure_elytre_un_point_par_seconde() {
        let world = flat_world();
        let mut p = flyer();
        p.fall_flying = true;
        p.velocity = Vector3::new(0.3, 0.0, 0.0);
        p.camera.pitch = 0.0;
        let mut wear_ticks = Vec::new();
        for tick in 1..=60 {
            p.tick(&world, &PlayerInput::default());
            if p.elytra_wear {
                wear_ticks.push(tick);
            }
        }
        assert_eq!(wear_ticks, vec![20, 40, 60]);
    }

    /// Déterminisme : deux trajectoires identiques restent bit à bit égales
    /// (aucun aléa dans la branche de vol).
    #[test]
    fn vol_elytre_deterministe() {
        let world = flat_world();
        let mut a = flyer();
        let mut b = flyer();
        for p in [&mut a, &mut b] {
            p.fall_flying = true;
            p.velocity = Vector3::new(0.35, 0.0, -0.1);
            p.camera.yaw = 37.0;
            p.camera.pitch = -12.0;
        }
        for _ in 0..120 {
            a.tick(&world, &PlayerInput::default());
            b.tick(&world, &PlayerInput::default());
        }
        assert_eq!(a.position, b.position);
        assert_eq!(a.velocity, b.velocity);
        assert_eq!(a.fall_fly_ticks, b.fall_fly_ticks);
        assert_eq!(a.fly_dist.to_bits(), b.fly_dist.to_bits());
    }

    /// Intégration `LocalPlayer.aiStep` → `tick` : saut **maintenu** en l'air
    /// démarre le vol ; depuis le sol, le tick du saut ne le démarre pas
    /// (l'`onGround` lu est celui du tick précédent), le tick suivant oui.
    #[test]
    fn demarrage_par_saut_maintenu() {
        let world = flat_world();
        let input = PlayerInput {
            jump: true,
            ..Default::default()
        };

        // En l'air, élytre utilisable : démarrage immédiat.
        let mut air = flyer();
        air.tick(&world, &input);
        assert!(air.fall_flying, "saut en l'air → vol plané");

        // Au sol : le premier tick saute sans démarrer, le second démarre.
        let mut ground = grounded(1.5, 8.5);
        ground.elytra_fly_enabled = true;
        ground.tick(&world, &input);
        assert!(!ground.on_ground);
        assert!(!ground.fall_flying, "pas de vol sur le tick du saut");
        ground.tick(&world, &input);
        assert!(ground.fall_flying, "saut maintenu → vol au tick suivant");
    }

    /// `Mth.lerp(partialTick, xo, getX())` / `getViewXRot/YRot(partialTick)` :
    /// α = 0 rend l'état précédent, α = 1 l'état courant, α = 0,5 le milieu.
    #[test]
    fn interpolation_rendu_alpha_0_05_1() {
        let mut p = PlayerPhysics::new(Point3::new(0.0, 64.0, 0.0));
        p.prev_position = Point3::new(10.0, 64.0, 20.0);
        p.position = Point3::new(14.0, 68.0, 24.0);
        p.prev_yaw = 350.0;
        p.camera.yaw = 10.0;
        p.prev_pitch = -20.0;
        p.camera.pitch = 20.0;

        assert_eq!(p.render_position(0.0), Point3::new(10.0, 64.0, 20.0));
        assert_eq!(p.render_position(1.0), Point3::new(14.0, 68.0, 24.0));
        let mid = p.render_position(0.5);
        assert!((mid.x - 12.0).abs() < 1e-5);
        assert!((mid.y - 66.0).abs() < 1e-5);
        assert!((mid.z - 22.0).abs() < 1e-5);

        // `LivingEntity.tick` ramène `yRotO` à moins de 180° : 350° → 10°
        // doit passer par 0°, pas par 180°.
        assert!((p.render_view_yaw(0.0) - 350.0).abs() < 1e-5);
        assert!((p.render_view_yaw(1.0) - 10.0).abs() < 1e-5);
        // 350° + 20° × 0,5 = 360° ≡ 0° (Vanilla accumule le lacet brut).
        assert!((p.render_view_yaw(0.5).rem_euclid(360.0) - 0.0).abs() < 1e-5);
        assert!((p.render_view_pitch(0.5) - 0.0).abs() < 1e-5);

        // Déterminisme : mêmes entrées → mêmes sorties bit à bit.
        assert_eq!(p.render_position(0.37), p.render_position(0.37));
        assert_eq!(
            p.render_view_yaw(0.37).to_bits(),
            p.render_view_yaw(0.37).to_bits()
        );
    }

    /// Après un vrai tick de physique, `prev_position` est la position de
    /// départ et le rendu à α = 0 ne bouge pas (pas de saut d'une frame).
    #[test]
    fn interpolation_apres_un_tick_reel() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let start = p.position;
        p.tick(
            &world,
            &PlayerInput {
                forward: true,
                ..Default::default()
            },
        );
        assert_ne!(p.position, start, "le tick déplace le joueur");
        assert_eq!(p.prev_position, start);
        assert_eq!(p.render_position(0.0), start);
        let end = p.render_position(1.0);
        assert!(
            (end.x - p.position.x).abs() < 1e-5
                && (end.y - p.position.y).abs() < 1e-5
                && (end.z - p.position.z).abs() < 1e-5
        );
        let mid = p.render_position(0.5);
        assert!((mid.x - (start.x + p.position.x) * 0.5).abs() < 1e-5);
    }

    /// Slow Falling : gravité réduite à 0,01 et `fallDistance` remise à zéro ;
    /// Lévitation : poussée verticale `0,05 × niveau` et chute annulée.
    #[test]
    fn slow_falling_et_levitation_physique() {
        let world = flat_world();
        let mut slow = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        slow.slow_falling = true;
        let mut normal = PlayerPhysics::new(Point3::new(8.5, 305.0, 8.5));
        for _ in 0..20 {
            slow.tick(&world, &PlayerInput::default());
            normal.tick(&world, &PlayerInput::default());
        }
        assert!(
            slow.position.y > normal.position.y + 0.5,
            "Slow Falling ralentit la chute : {} vs {}",
            slow.position.y,
            normal.position.y
        );
        assert_eq!(slow.fall_distance, 0.0, "aucune distance de chute");

        let mut lev = PlayerPhysics::new(Point3::new(8.5, 310.0, 8.5));
        lev.levitation = true;
        lev.levitation_level = 1;
        let y0 = lev.position.y;
        for _ in 0..20 {
            lev.tick(&world, &PlayerInput::default());
        }
        assert!(
            lev.position.y > y0,
            "Lévitation fait monter : {y0} → {}",
            lev.position.y
        );
        assert!(lev.velocity.y > 0.0);
        assert_eq!(lev.fall_distance, 0.0);
    }

    /// `PowderSnowBlock.getCollisionShape` côté joueur : avec des bottes en
    /// cuir (`canEntityWalkOnPowderSnow`), le joueur marche sur la poudreuse ;
    /// sans bottes ou accroupi (`isDescending`), il traverse le bloc.
    #[test]
    fn bottes_en_cuir_marchent_sur_la_poudreuse() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = flat_world();
        let powder = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("powder_snow").unwrap(),
        );
        world.set_state_world(8, 300, 8, powder);
        world.set_state_world(8, 301, 8, powder);

        let mut boots = PlayerPhysics::new(Point3::new(8.5, 302.0, 8.5));
        boots.wear_leather_boots = true;
        for _ in 0..5 {
            boots.tick(&world, &PlayerInput::default());
        }
        assert!(
            (boots.position.y - 302.0).abs() < 1e-3,
            "bottes : doit rester au sommet, y={}",
            boots.position.y
        );
        assert!(boots.on_ground);

        let mut bare = PlayerPhysics::new(Point3::new(8.5, 302.0, 8.5));
        for _ in 0..20 {
            bare.tick(&world, &PlayerInput::default());
        }
        assert!(
            bare.position.y < 300.5,
            "sans bottes : doit s'enfoncer, y={}",
            bare.position.y
        );

        let mut sneaking = PlayerPhysics::new(Point3::new(8.5, 302.0, 8.5));
        sneaking.wear_leather_boots = true;
        sneaking.sneaking = true;
        for _ in 0..20 {
            sneaking.tick(&world, &PlayerInput::default());
        }
        assert!(
            sneaking.position.y < 300.5,
            "accroupi : doit s'enfoncer, y={}",
            sneaking.position.y
        );
    }

    /// Dolphin's Grace : traînée horizontale dans l'eau portée à 0,96
    /// (`LivingEntity.travel`) au lieu de 0,8.
    #[test]
    fn dolphins_grace_drag_eau() {
        let mut world = World::with_seed(7);
        world.get_or_create_chunk(0, 0);
        for y in 300..=303 {
            world.set_block_world(8, y, 8, crate::world::chunk::BLOCK_WATER);
        }
        let mut normal = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
        normal.velocity = Vector3::new(1.0, 0.0, 0.0);
        let mut grace = normal;
        grace.dolphins_grace = true;
        normal.tick(&world, &PlayerInput::default());
        grace.tick(&world, &PlayerInput::default());
        assert!(
            grace.velocity.x > normal.velocity.x + 0.1,
            "0,96 vs 0,8 : {} vs {}",
            grace.velocity.x,
            normal.velocity.x
        );
    }

    /// Téléportation : `snap_render_state` (équivalent `setOldPosAndRot`)
    /// recale l'interpolation, aucune frame ne balaie l'ancienne position.
    #[test]
    fn teleportation_sans_interpolation_a_travers_le_monde() {
        let mut p = PlayerPhysics::new(Point3::new(0.0, 64.0, 0.0));
        p.prev_position = Point3::new(0.0, 64.0, 0.0);
        p.position = Point3::new(12_000.0, 80.0, -8_000.0);
        p.prev_yaw = 180.0;
        p.camera.yaw = 0.0;
        p.prev_pitch = 30.0;
        p.camera.pitch = -30.0;
        p.snap_render_state();

        for alpha in [0.0, 0.5, 1.0] {
            assert_eq!(
                p.render_position(alpha),
                Point3::new(12_000.0, 80.0, -8_000.0)
            );
            assert_eq!(p.render_view_yaw(alpha), 0.0);
            assert_eq!(p.render_view_pitch(alpha), -30.0);
        }
    }

    /// `Entity.checkInsideBlocks` → `makeStuckInBlock` puis `Entity.move` :
    /// dans un buisson à baies, le joueur reçoit le facteur 0,8/0,75/0,8 en
    /// fin de tick et son déplacement horizontal du tick suivant est ×0,8
    /// (vitesse remise à zéro) ; dans la poudreuse (0,9/1,5/0,9). En vol
    /// créatif (`Player.makeStuckInBlock`) aucun nouveau facteur n'est posé.
    #[test]
    fn make_stuck_in_block_buisson_et_poudreuse() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let mut world = flat_world();
        let bush = crate::minecraft_data::id_by_name("sweet_berry_bush").unwrap();
        let bush_state = crate::world::block::state_with(bush, &[("age", "0")]).unwrap();
        world.set_state_world(8, 300, 8, bush_state);

        let mut p = grounded(8.5, 8.5);
        p.tick(&world, &PlayerInput::default());
        assert_eq!(
            p.stuck_speed_multiplier,
            Vector3::new(0.8, 0.75, 0.8),
            "SweetBerryBushBlock : facteur posé par entityInside"
        );
        assert_eq!(p.fall_distance, 0.0, "makeStuckInBlock resetFallDistance");

        // Tick suivant : `Entity.move` consomme le facteur et zéro la vitesse.
        let before = p.position;
        p.velocity = Vector3::new(0.2, -0.0784, 0.0);
        p.tick(&world, &PlayerInput::default());
        let dx = p.position.x - before.x;
        assert!(
            (dx - 0.2 * 0.8).abs() < 1e-4,
            "déplacement X ×0,8 : {dx} au lieu de 0,16"
        );
        assert_eq!(
            p.stuck_speed_multiplier,
            Vector3::new(0.8, 0.75, 0.8),
            "l'entityInside du nouveau tick repose le facteur"
        );

        // Poudreuse : 0,9/1,5/0,9.
        let powder = crate::minecraft_data::id_by_name("powder_snow").unwrap();
        world.set_state_world(8, 300, 8, crate::world::block::default_state(powder));
        let mut snow = grounded(8.5, 8.5);
        snow.tick(&world, &PlayerInput::default());
        assert_eq!(
            snow.stuck_speed_multiplier,
            Vector3::new(0.9, 1.5, 0.9),
            "PowderSnowBlock : pieds dans la poudreuse"
        );

        // Poudreuse au-dessus de la tête seulement : pas de facteur pour une
        // LivingEntity dont le bloc aux pieds n'est pas de la poudreuse.
        let mut head = grounded(8.5, 8.5);
        world.set_state_world(8, 300, 8, crate::world::block::default_state(BLOCK_AIR));
        world.set_state_world(8, 301, 8, crate::world::block::default_state(powder));
        head.tick(&world, &PlayerInput::default());
        assert_eq!(
            head.stuck_speed_multiplier,
            Vector3::new(0.0, 0.0, 0.0),
            "poudreuse à la tête seulement : pas de stuck"
        );

        // Vol créatif : `Player.makeStuckInBlock` ignore ; le facteur déjà
        // posé est consommé une fois puis reste nul.
        world.set_state_world(8, 301, 8, BLOCK_AIR);
        world.set_state_world(8, 300, 8, bush_state);
        let mut fly = grounded(8.5, 8.5);
        fly.tick(&world, &PlayerInput::default());
        assert_eq!(fly.stuck_speed_multiplier, Vector3::new(0.8, 0.75, 0.8));
        fly.flying = true;
        fly.tick_flying(&world, &PlayerInput::default());
        assert_eq!(
            fly.stuck_speed_multiplier,
            Vector3::new(0.0, 0.0, 0.0),
            "aucun nouveau facteur en vol créatif"
        );
    }

    /// Depth Strider (`LivingEntity.travel`) : la traînée aquatique passe de
    /// 0,8 à `0.54600006` selon `f6/3` (niveau borné à 3, ×0,5 hors sol).
    #[test]
    fn depth_strider_trainee_aquatique() {
        let mut world = flat_world();
        for y in 300..=302 {
            world.set_block_world(8, y, 8, BLOCK_WATER);
        }
        let drag = |level: i32, on_ground: bool, sprint: bool| -> f32 {
            let mut p = PlayerPhysics::new(Point3::new(8.5, 300.0, 8.5));
            p.depth_strider = level;
            p.on_ground = on_ground;
            p.sprinting = sprint;
            p.velocity = Vector3::new(1.0, 0.0, 0.0);
            p.tick(&world, &PlayerInput::default());
            p.velocity.x
        };
        // Au sol, niveau 2 : f6 = 2 → 0.8 + (0.54600006 - 0.8) * 2/3.
        let expected2 = WATER_DRAG + (WATER_DEPTH_STRIDER_DRAG - WATER_DRAG) * (2.0 / 3.0);
        assert!(
            (drag(2, true, false) - expected2).abs() < 1e-4,
            "Depth Strider II au sol : {} vs {expected2}",
            drag(2, true, false)
        );
        // Hors sol : f6 = 2 × 0,5 = 1 → facteur /3.
        let expected_air = WATER_DRAG + (WATER_DEPTH_STRIDER_DRAG - WATER_DRAG) / 3.0;
        assert!(
            (drag(2, false, false) - expected_air).abs() < 1e-4,
            "Depth Strider II en nage : {} vs {expected_air}",
            drag(2, false, false)
        );
        // Niveau 3 au sol = 0.54600006 ; au-delà, borné à 3.
        assert!((drag(3, true, false) - WATER_DEPTH_STRIDER_DRAG).abs() < 1e-4);
        assert!((drag(9, true, false) - WATER_DEPTH_STRIDER_DRAG).abs() < 1e-4);
        // Sprint + Depth Strider III : la cible 0.54600006 s'applique aussi.
        assert!((drag(3, true, true) - WATER_DEPTH_STRIDER_DRAG).abs() < 1e-4);
    }

    /// Swift Sneak : le facteur accroupi suit `0.3 + 0.15 × niveau` (III =
    /// 0,75), soit 2,5× la vitesse accroupie de base.
    #[test]
    fn swift_sneak_accelere_l_accroupi() {
        let world = flat_world();
        let input = PlayerInput {
            forward: true,
            sneak: true,
            ..Default::default()
        };
        let run = |level: i32| -> f32 {
            let mut p = grounded(1.5, 8.5);
            p.sneaking = true;
            p.swift_sneak = level;
            let mut last = 0.0;
            for _ in 0..100 {
                let before = p.position.x;
                p.tick(&world, &input);
                last = p.position.x - before;
            }
            last
        };
        let base = run(0);
        let swift = run(3);
        assert!((base - SNEAK_SPEED).abs() < 1e-3, "accroupi de base {base}");
        let expected = WALK_SPEED * 0.75;
        assert!(
            (swift - expected).abs() < 2e-3,
            "Swift Sneak III : {swift} vs {expected}"
        );
        assert!(
            (swift / base - 2.5).abs() < 0.02,
            "ratio Swift Sneak III : {}",
            swift / base
        );
    }

    /// Soul Speed : sur sable/terre des âmes, annule le ×0,4 du bloc et
    /// applique `1.3 + 0.105 × niveau` (I = 1.405) ; inactif sans
    /// enchantement, en vol ou hors bloc d'âme.
    #[test]
    fn soul_speed_annule_ralentissement_et_accelere() {
        assert!(crate::minecraft_data::init(), "données Prismarine requises");
        let id = |n: &str| crate::minecraft_data::id_by_name(n).expect(n);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let run = |floor: &str, level: i32| -> (f32, bool) {
            let mut world = flat_world();
            let st = crate::world::block::default_state(id(floor));
            for x in 0..32 {
                for z in 0..16 {
                    world.set_state_world(x, 299, z, st);
                }
            }
            let mut p = grounded(1.5, 8.5);
            p.soul_speed = level;
            let mut last = 0.0;
            for _ in 0..50 {
                let before = p.position.x;
                p.tick(&world, &input);
                last = p.position.x - before;
            }
            (last, p.soul_speed_active)
        };
        let (stone, active_stone) = run("stone", 1);
        assert!(!active_stone, "pas de bloc d'âme : inactif");
        let (soul_none, active_none) = run("soul_sand", 0);
        assert!(!active_none, "sans Soul Speed : inactif");
        assert!(
            soul_none < stone * 0.8,
            "sable des âmes ralentit : {soul_none} vs {stone}"
        );
        let (soul1, active1) = run("soul_sand", 1);
        assert!(active1, "Soul Speed actif sur sable des âmes");
        let expected = stone * crate::entity::enchant_effects::soul_speed_multiplier(1);
        assert!(
            (soul1 - expected).abs() < 3e-3,
            "Soul Speed I : {soul1} vs {expected}"
        );
        // Terre des âmes : même tag `#soul_speed_blocks`.
        let (soil3, active_soil) = run("soul_soil", 3);
        assert!(active_soil);
        let expected3 = stone * crate::entity::enchant_effects::soul_speed_multiplier(3);
        assert!(
            (soil3 - expected3).abs() < 4e-3,
            "Soul Speed III : {soil3} vs {expected3}"
        );
        // En vol : `Player.onSoulSpeedBlock` renvoie faux.
        let mut world = flat_world();
        let st = crate::world::block::default_state(id("soul_sand"));
        for x in 0..32 {
            for z in 0..16 {
                world.set_state_world(x, 299, z, st);
            }
        }
        let mut fly = grounded(1.5, 8.5);
        fly.soul_speed = 3;
        fly.flying = true;
        fly.tick_flying(&world, &input);
        assert!(!fly.soul_speed_active, "Soul Speed inactif en vol");
    }

    /// `Entity.move` : `moveDist` avance de `distance × 0,6`, et dès
    /// `moveDist > nextStep` un bruit de pas `Block(Step)` + `GameEvent.Step`
    /// est produit avec l'état du bloc sous les pieds (`getOnPosLegacy`).
    #[test]
    fn pas_declenche_en_distance_avec_son_et_evenement_step() {
        assert!(crate::minecraft_data::init());
        let world = flat_world();
        let stone = crate::world::block::default_state(BLOCK_STONE);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let mut p = grounded(1.5, 8.5);
        let start = p.position.x;
        let mut trigger = None;
        let mut ticks = 0;
        while trigger.is_none() && ticks < 60 {
            p.tick(&world, &input);
            ticks += 1;
            trigger = p.take_pending_step();
        }
        let trigger = trigger.unwrap_or_else(|| {
            panic!(
                "un pas doit être émis : ticks={ticks} moveDist={} nextStep={} pos={:?} disp?",
                p.move_dist, p.next_step, p.position
            )
        });
        let moved = p.position.x - start;
        assert!(moved > 0.5, "déplacement {moved}");
        assert!(p.move_dist > 1.0, "moveDist = {}", p.move_dist);
        // Le pas suivant est calé sur `(int)moveDist + 1`.
        assert!((p.next_step - (p.move_dist.floor() + 1.0)).abs() < 1e-5);
        assert_eq!(trigger.sound_count, 1);
        assert_eq!(trigger.event, Some(StepGameEvent::Step));
        assert_eq!(trigger.event_state, Some(stone));
        assert!(matches!(
            trigger.sound_cues().next(),
            Some(StepSoundCue::Block {
                block_id,
                volume_scale,
                pitch_scale,
            }) if block_id == BLOCK_STONE
                && (volume_scale - 1.0).abs() < 1e-6
                && (pitch_scale - 1.0).abs() < 1e-6
        ));
        assert!((trigger.position[0] - p.position.x as f64).abs() < 1e-4);
        // `moveDist` ne compte pas la composante Y hors bloc grimpable.
        let mut air = grounded(1.5, 8.5);
        air.on_ground = false;
        air.velocity = Vector3::new(0.0, -0.2, 0.0);
        let before = air.move_dist;
        air.tick(&world, &PlayerInput::default());
        assert!(
            (air.move_dist - before).abs() < 1e-4,
            "chute verticale hors grimpable : {}",
            air.move_dist - before
        );
    }

    /// `Player.getMovementEmission` : accroupi au sol ou en vol créatif,
    /// aucun `moveDist` ni bruit de pas (`Entity.move` court-circuite).
    #[test]
    fn accroupi_et_vol_creatif_silencieux() {
        assert!(crate::minecraft_data::init());
        let world = flat_world();
        let input = PlayerInput {
            forward: true,
            sneak: true,
            ..Default::default()
        };
        let mut p = grounded(1.5, 8.5);
        p.sneaking = true;
        for _ in 0..20 {
            p.tick(&world, &input);
        }
        assert_eq!(p.move_dist, 0.0, "accroupi : moveDist inchangé");
        assert!(p.take_pending_step().is_none(), "accroupi : aucun pas");

        let mut fly = grounded(1.5, 8.5);
        fly.flying = true;
        let fly_input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..20 {
            fly.tick_flying(&world, &fly_input);
        }
        assert_eq!(fly.move_dist, 0.0, "vol : moveDist inchangé");
        assert!(fly.take_pending_step().is_none(), "vol : aucun pas");
    }

    /// `Player.playStepSound` : tapis dans la cellule au-dessus du bloc de
    /// support → `playCombinationStepSounds` (son du tapis puis son étouffé du
    /// bloc de support, volume ×1/3 et pitch ×0,8).
    #[test]
    fn combinaison_tapis_et_bloc_support() {
        assert!(crate::minecraft_data::init());
        let mut world = flat_world();
        let carpet = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("white_carpet").expect("white_carpet"),
        );
        for x in 0..32 {
            for z in 0..16 {
                world.set_state_world(x, 300, z, carpet);
            }
        }
        // Tapis : hauteur de collision 1/16 → pieds à 300,0625.
        let mut p = PlayerPhysics::new(Point3::new(1.5, 300.0625, 8.5));
        p.on_ground = true;
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let mut trigger = None;
        for _ in 0..20 {
            p.tick(&world, &input);
            if let Some(t) = p.take_pending_step() {
                trigger = Some(t);
                break;
            }
        }
        let trigger = trigger.expect("pas sur tapis");
        let cues: Vec<_> = trigger.sound_cues().collect();
        assert_eq!(cues.len(), 2, "combinaison = 2 sons : {cues:?}");
        assert!(matches!(
            cues[0],
            StepSoundCue::Block {
                block_id,
                volume_scale: 1.0,
                pitch_scale: 1.0,
            } if block_id
                == crate::world::block::block_of_state(carpet)
        ));
        assert!(matches!(
            cues[1],
            StepSoundCue::Block {
                block_id,
                volume_scale,
                pitch_scale,
            } if block_id == BLOCK_STONE
                && (volume_scale - 1.0 / 3.0).abs() < 1e-5
                && (pitch_scale - 0.8).abs() < 1e-5
        ));
        assert_eq!(trigger.event, Some(StepGameEvent::Step));
        // Positions différentes (`getOnPos` = cellule des pieds/tapis,
        // `getOnPosLegacy` = support) : le son vient du support legacy et
        // l'événement `STEP` est émis par le second appel avec le tapis.
        let expected_state = world.get_state_world(
            (p.position.x - 0.5).round() as i32,
            300,
            (p.position.z - 0.5).round() as i32,
        );
        assert_eq!(trigger.event_state, Some(expected_state));
    }

    /// `Entity.shouldPlayAmethystStepSound` : tintement sur améthyste limité à
    /// un toutes les 20 ticks, avec intensité `×0,997^Δt + 0,07` bornée à 1.
    #[test]
    fn tintement_amethyste_avec_delai_de_20_ticks() {
        assert!(crate::minecraft_data::init());
        let mut world = flat_world();
        let amethyst = crate::world::block::default_state(
            crate::minecraft_data::id_by_name("amethyst_block").expect("amethyst_block"),
        );
        for x in 0..32 {
            for z in 0..16 {
                world.set_state_world(x, 299, z, amethyst);
            }
        }
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let mut p = grounded(1.5, 8.5);
        let mut chimes = 0;
        let mut intensities = Vec::new();
        for _ in 0..60 {
            p.tick(&world, &input);
            if let Some(t) = p.take_pending_step() {
                for cue in t.sound_cues() {
                    if let StepSoundCue::AmethystChime { intensity } = cue {
                        chimes += 1;
                        intensities.push(intensity);
                    }
                }
            }
        }
        assert!(chimes >= 1, "au moins un tintement");
        assert!(
            chimes <= 3,
            "un tintement toutes les 20 ticks seulement : {chimes} en 60 ticks"
        );
        assert!((intensities[0] - 0.07).abs() < 1e-4);
        assert!(p.crystal_sound_intensity >= intensities[0]);
    }

    #[test]
    fn tables_denses_pas_et_grimpe_equivalentes() {
        assert!(crate::minecraft_data::init());
        let states = crate::world::block::state_count() as u16;
        let mut counts = [0usize; 4];
        for s in 0..states {
            assert_eq!(step_state_climbable(s), step_state_climbable_direct(s), "état {s}");
            assert_eq!(step_state_inside(s), step_state_inside_direct(s), "état {s}");
            assert_eq!(step_state_combination(s), step_state_combination_direct(s), "état {s}");
            assert_eq!(step_state_crystal(s), step_state_crystal_direct(s), "état {s}");
            counts[0] += step_state_climbable(s) as usize;
            counts[1] += step_state_inside(s) as usize;
            counts[2] += step_state_combination(s) as usize;
            counts[3] += step_state_crystal(s) as usize;
        }
        assert!(counts.iter().all(|&c| c > 0), "familles vides : {counts:?}");
        let blocks = crate::minecraft_data::block_count() as u16;
        for b in 0..blocks {
            assert_eq!(block_climbable(b), block_climbable_direct(b), "bloc {b}");
        }
    }

    /// **Mesure reproductible** (`#[ignore]`) : 2 000 000 d'appels aux quatre
    /// classifications de pas + `block_climbable` — balayage de noms historique
    /// vs tables denses.
    /// `cargo test --bin minecraft_rs --profile test bench_step_dense -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_step_dense() {
        assert!(crate::minecraft_data::init());
        let states: Vec<u16> = (0..crate::world::block::state_count() as u16)
            .step_by(3)
            .collect();
        let blocks: Vec<u16> = (0..crate::minecraft_data::block_count() as u16).collect();
        let n = 500_000usize;
        let mut acc_slow = 0u64;
        let mut acc_fast = 0u64;
        let mut best_slow = f64::MAX;
        let mut best_fast = f64::MAX;
        // Échauffement.
        let _ = step_state_flags(0);
        let _ = block_climbable(0);
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for i in 0..n {
                let s = states[(i * 7919) % states.len()];
                acc_slow += (step_state_climbable_direct(s)
                    || step_state_inside_direct(s)
                    || step_state_combination_direct(s)
                    || step_state_crystal_direct(s)) as u64;
                let b = blocks[(i * 2099) % blocks.len()];
                acc_slow += block_climbable_direct(b) as u64;
            }
            best_slow = best_slow.min(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            for i in 0..n {
                let s = states[(i * 7919) % states.len()];
                acc_fast += (step_state_climbable(s)
                    || step_state_inside(s)
                    || step_state_combination(s)
                    || step_state_crystal(s)) as u64;
                let b = blocks[(i * 2099) % blocks.len()];
                acc_fast += block_climbable(b) as u64;
            }
            best_fast = best_fast.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        assert_eq!(acc_slow, acc_fast);
        println!(
            "[STEP-DENSE] {n} itérations : noms {best_slow:.3} ms → tables {best_fast:.3} ms (×{:.2})",
            best_slow / best_fast.max(1e-9)
        );
    }


    /// `Player.updatePlayerPose` : sous un plafond à **1 bloc** (300..301) le
    /// joueur est forcé en pose `SWIMMING` (rampement) : hauteur 0,6, yeux
    /// 0,4, nage visuelle/crawling sans eau ; il avance dans le couloir grâce
    /// à la collision à la hauteur de sa pose, puis redevient `STANDING` en
    /// sortant.
    #[test]
    fn rampe_sous_plafond_un_bloc_avec_collision_06() {
        let mut world = flat_world();
        // Couloir de 1 bloc de haut : plafond à y=301 sur x=8..=14 (z=8).
        for x in 8..15 {
            world.set_block_world(x, 301, 8, BLOCK_STONE);
        }
        let mut p = grounded(8.5, 8.5);
        p.tick(&world, &PlayerInput::default());
        assert_eq!(p.pose, PlayerPose::Swimming, "plafond 1 bloc → pose nage");
        assert!((p.player_height() - 0.6).abs() < 1e-6);
        assert!((p.eye_height() - 0.4).abs() < 1e-6);
        assert!(p.is_visually_swimming());
        assert!(p.is_visually_crawling(), "hors eau : rampement visuel");
        assert!(!p.is_crouching());
        assert!(!p.swimming, "ramper n'est pas le drapeau isSwimming");

        // Avance dans le couloir (caméra par défaut : +X).
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..10 {
            p.tick(&world, &input);
        }
        assert!(p.position.x > 9.5, "le joueur rampe dans le couloir : x={}", p.position.x);
        assert_eq!(p.pose, PlayerPose::Swimming);
        // Sortie du couloir (x > 15.3) : la pose redevient debout.
        for _ in 0..40 {
            p.tick(&world, &input);
        }
        assert!(p.position.x > 15.3, "sortie du couloir : x={}", p.position.x);
        assert_eq!(p.pose, PlayerPose::Standing, "redevient debout");
        assert!((p.player_height() - 1.8).abs() < 1e-6);
        assert!(p.eye_height() > 1.6);
    }

    /// Plafond à 1,5 bloc (dalle haute à y=301) : `STANDING` (1,8) ne tient
    /// pas, `CROUCHING` (1,5) oui → pose accroupie forcée même sans touche
    /// accroupi, AABB 1,5 et œil 1,27 (`isCrouching`).
    #[test]
    fn accroupissement_force_sous_dalle_haute() {
        let mut world = flat_world();
        let top_slab = crate::world::block::state_with(
            crate::world::chunk::BLOCK_OAK_SLAB,
            &[("type", "top")],
        )
        .unwrap();
        for x in 8..12 {
            world.set_state_world(x, 301, 8, top_slab);
        }
        let mut p = grounded(8.5, 8.5);
        p.tick(&world, &PlayerInput::default());
        assert_eq!(p.pose, PlayerPose::Crouching);
        assert!(p.is_crouching());
        assert!((p.player_height() - 1.5).abs() < 1e-6);
        assert!((p.eye_height() - 1.27).abs() < 1e-6);
        assert!(!p.is_visually_swimming());

        // Collision à 1,5 : avance sous la dalle (l'ancienne AABB 1,8 était
        // bloquée par la dalle).
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..10 {
            p.tick(&world, &input);
        }
        assert!(p.position.x > 9.5, "accroupi forcé avance sous la dalle : x={}", p.position.x);
    }

    /// Plafond à 2 blocs (y=302) : debout (1,8) tient, aucune pose forcée ;
    /// accroupi volontaire reste `CROUCHING` (1,5).
    #[test]
    fn plafond_deux_blocs_laisse_debout_et_accroupi_volontaire() {
        let mut world = flat_world();
        for x in 8..12 {
            world.set_block_world(x, 302, 8, BLOCK_STONE);
        }
        let mut p = grounded(8.5, 8.5);
        p.tick(&world, &PlayerInput::default());
        assert_eq!(p.pose, PlayerPose::Standing);
        assert!((p.player_height() - 1.8).abs() < 1e-6);

        p.sneaking = true;
        let input = PlayerInput {
            sneak: true,
            ..Default::default()
        };
        p.tick(&world, &input);
        assert_eq!(p.pose, PlayerPose::Crouching);
        assert!((p.player_height() - 1.5).abs() < 1e-6);
    }

    /// Simule une boucle de rendu à `fps` avec l'accumulateur de tick fixe
    /// (20 Hz) et retourne, pour chaque frame, la position caméra interpolée et
    /// le bobbing de vue.
    fn frames_60(
        p: &mut PlayerPhysics,
        world: &World,
        dt: f32,
        frames: usize,
        input: &PlayerInput,
    ) -> Vec<(Point3<f32>, WalkBob)> {
        let mut acc = 0.0f32;
        let mut out = Vec::with_capacity(frames);
        for _ in 0..frames {
            acc += dt;
            while acc >= TICK_SECONDS {
                p.tick(world, input);
                acc -= TICK_SECONDS;
            }
            let partial = (acc / TICK_SECONDS).clamp(0.0, 1.0);
            out.push((p.render_eye_position(partial), p.render_walk_bob(partial)));
        }
        out
    }

    /// **Continuité de la caméra à 60 fps** : en marche, la position des yeux
    /// progresse de façon monotone et lisse (aucun aller-retour, aucun saut
    /// entre deux frames) et le bobbing de vue ne retombe plus à 0 à chaque
    /// frontière de tick (l'ancien `prev_bob` restait à 0 : secousse 20 Hz).
    #[test]
    fn camera_60fps_lisse_et_bob_sans_secousse() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let frames = frames_60(&mut p, &world, 1.0 / 60.0, 120, &input);
        let mut prev_x = frames[0].0.x;
        let mut moved = false;
        let mut steps = Vec::new();
        let mut prev_bob: Option<WalkBob> = None;
        for (cam, bob) in &frames {
            let dx = cam.x - prev_x;
            assert!(dx >= -1e-6, "retour arrière de la caméra : dx={dx}");
            if dx > 1e-7 {
                moved = true;
            }
            if moved {
                assert!(dx > 0.0, "la caméra doit avancer à chaque frame (dx={dx})");
                // En accélération, le pas par frame croît progressivement
                // jusqu'à ~0.072 bloc (vitesse de marche / 3) ; aucun saut
                // (téléportation, tick perdu) ne doit dépasser ce plafond.
                assert!(dx < 0.08, "saut de caméra entre deux frames : dx={dx}");
                steps.push(dx);
            }
            if let Some(prev) = prev_bob {
                let dy = (bob.translate.y - prev.translate.y).abs();
                let dx_b = (bob.translate.x - prev.translate.x).abs();
                let dz = (bob.rotate_z - prev.rotate_z).abs();
                let rx = (bob.rotate_x - prev.rotate_x).abs();
                assert!(dy < 0.035, "saut vertical du bobbing : {dy}");
                assert!(dx_b < 0.03, "saut latéral du bobbing : {dx_b}");
                assert!(dz < 0.12, "saut de rotation Z du bobbing : {dz}");
                assert!(rx < 0.25, "saut de rotation X du bobbing : {rx}");
            }
            prev_bob = Some(*bob);
            prev_x = cam.x;
        }
        // Vitesse établie : les incréments par frame sont quasi constants.
        let tail = &steps[steps.len() - 40..];
        let min = tail.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = tail.iter().cloned().fold(0.0f32, f32::max);
        assert!(
            (max - min).abs() < 5e-4,
            "vitesse caméra irrégulière : min={min} max={max}"
        );
    }

    /// `prev_bob` est bien l'amplitude du tick précédent (comme `oBob` dans
    /// `Player.aiStep`), pas une valeur nulle oubliée.
    #[test]
    fn prev_bob_est_le_bob_du_tick_precedent() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        for _ in 0..20 {
            let before = p.bob;
            p.tick(&world, &input);
            assert!(
                (p.prev_bob - before).abs() < 1e-7,
                "prev_bob={} au lieu de {before}",
                p.prev_bob
            );
        }
        assert!(p.bob > 0.05);
        let wb0 = p.render_walk_bob(0.0);
        let expected0 = walk_bob(
            p.walk_dist,
            p.prev_walk_dist,
            p.bob,
            p.prev_bob,
            0.0,
        );
        assert!((wb0.translate.y - expected0.translate.y).abs() < 1e-7);
    }

    /// Frames irrégulières : 0 pas (frame très courte), 1 ou 2 pas (frame
    /// longue) — la position caméra reste monotone et bornée par la vitesse
    /// réelle ; deux pas dans une frame ne réécrivent pas `prev_position`
    /// avec la position de départ du tick précédent.
    #[test]
    fn frames_irregulieres_zero_ou_deux_pas_restent_lisses() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let input = PlayerInput {
            forward: true,
            ..Default::default()
        };
        // Établir une vitesse de croisière.
        for _ in 0..20 {
            p.tick(&world, &input);
        }
        let mut acc = 0.0f32;
        let dts = [
            1.0 / 60.0,
            0.004,
            0.004,
            0.055,
            1.0 / 60.0,
            0.001,
            0.12,
            1.0 / 60.0,
            0.105,
            0.002,
            1.0 / 60.0,
            0.003,
            0.11,
        ];
        let mut prev_cam = p.render_eye_position(0.0);
        let mut total_dt = 0.0f32;
        for &dt in &dts {
            let start_pos = p.position;
            let before_steps = p.position;
            let mut steps = 0;
            acc += dt;
            while acc >= TICK_SECONDS {
                let tick_start = p.position;
                p.tick(&world, &input);
                assert_eq!(p.prev_position, tick_start, "prev_position = début du tick");
                steps += 1;
                acc -= TICK_SECONDS;
                if steps == 2 {
                    assert_ne!(
                        p.prev_position, start_pos,
                        "2 ticks : prev_position doit être la position du 1er tick"
                    );
                }
            }
            let partial = (acc / TICK_SECONDS).clamp(0.0, 1.0);
            let cam = p.render_eye_position(partial);
            let dx = cam.x - prev_cam.x;
            let max_step = 5.0 * dt + 1e-4;
            assert!(dx >= -1e-5, "caméra en arrière : dx={dx} (dt={dt})");
            assert!(dx <= max_step, "saut caméra dx={dx} > {max_step} (dt={dt})");
            if steps == 0 && dt > 0.0 {
                // Une frame sans tick avance quand même par interpolation.
                assert!(dx >= 0.0);
            }
            assert!(before_steps.x <= p.position.x + 1e-6);
            prev_cam = cam;
            total_dt += dt;
        }
        assert!(total_dt > 0.4);
    }

    /// Accélération puis freinage : la caméra avance toujours dans le même
    /// sens, les incréments par frame croissent puis décroissent sans à-coup,
    /// et s'annulent proprement à l'arrêt (aucune oscillation).
    #[test]
    fn acceleration_et_freinage_sans_a_coup() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        let forward = PlayerInput {
            forward: true,
            ..Default::default()
        };
        let idle = PlayerInput::default();
        let mut acc = 0.0f32;
        let mut prev = p.render_eye_position(0.0).x;
        let mut steps = Vec::new();
        for frame in 0..150 {
            let dt = 1.0 / 60.0;
            let input = if frame < 60 { &forward } else { &idle };
            acc += dt;
            while acc >= TICK_SECONDS {
                p.tick(&world, input);
                acc -= TICK_SECONDS;
            }
            let partial = (acc / TICK_SECONDS).clamp(0.0, 1.0);
            let x = p.render_eye_position(partial).x;
            steps.push(x - prev);
            prev = x;
        }
        // Aucun recul.
        for (i, &s) in steps.iter().enumerate() {
            assert!(s >= -1e-5, "recul frame {i} : {s}");
        }
        // L'accélération est progressive : le max des incréments n'arrive pas
        // d'un coup, et après le freinage l'écart par frame décroît vers 0.
        let early_max = steps[..6].iter().cloned().fold(0.0f32, f32::max);
        let cruise = steps[30..60].iter().cloned().fold(0.0f32, f32::max);
        assert!(early_max < cruise * 0.7, "démarrage brutal : {early_max} vs {cruise}");
        let brake_start = 61; // 60 frames = 20 ticks = 1 s → relâchement à 1 s
        let still_moving = steps[brake_start..brake_start + 5]
            .iter()
            .cloned()
            .fold(0.0f32, f32::max);
        assert!(still_moving > 0.0, "l'inertie doit continuer après relâchement");
        let tail = &steps[steps.len() - 10..];
        assert!(
            tail.iter().all(|&s| s < 1e-5),
            "la caméra doit finir immobile : {tail:?}"
        );
        // Freinage monotone : plus d'augmentation après le pic.
        let peak = steps
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        for pair in steps[peak..].windows(2) {
            assert!(pair[1] <= pair[0] + 1e-4, "freinage non monotone : {pair:?}");
        }
    }

    /// `Camera.tick()` : la hauteur des yeux de la caméra est lissée (0,5 par
    /// tick) et interpolée par `partialTick` ; un accroupissement/rampement ne
    /// produit plus de saut vertical de 0,35 bloc sur une frame.
    #[test]
    fn hauteur_yeux_camera_lissee_accroupi() {
        let world = flat_world();
        let mut p = grounded(1.5, 8.5);
        p.tick(&world, &PlayerInput::default());
        let stand_y = p.render_eye_position(0.0).y;
        assert!((stand_y - (300.0 + 1.62)).abs() < 1e-5);
        // Accroupi : la pose change immédiatement (eye_height instantané),
        // mais la caméra descend lissée.
        p.sneaking = true;
        let input = PlayerInput {
            sneak: true,
            ..Default::default()
        };
        let mut acc = 0.0f32;
        let mut prev_y = stand_y;
        let mut ys = Vec::new();
        for _ in 0..24 {
            acc += 1.0 / 60.0;
            while acc >= TICK_SECONDS {
                p.tick(&world, &input);
                acc -= TICK_SECONDS;
            }
            let partial = (acc / TICK_SECONDS).clamp(0.0, 1.0);
            let y = p.render_eye_position(partial).y;
            let dy = y - prev_y;
            assert!(
                dy <= 0.0 && dy > -0.07,
                "saut vertical de caméra au passage accroupi : dy={dy}"
            );
            ys.push(y);
            prev_y = y;
        }
        assert_eq!(p.pose, PlayerPose::Crouching);
        assert!((p.eye_height() - 1.27).abs() < 1e-6);
        let target = 300.0 + 1.27;
        let last = *ys.last().unwrap();
        assert!(
            (last - target).abs() < 0.01,
            "la caméra rejoint la hauteur accroupie : {last} vs {target}"
        );
        // Le tick de pose a bien modifié la cible instantanée sans que la
        // caméra l'ait suivie intégralement en un tick : une frame intermédiaire
        // existe strictement entre la hauteur debout et la cible accroupie.
        assert!(
            ys.iter().any(|&y| y < stand_y - 1e-4 && y > target + 1e-3),
            "aucune interpolation de hauteur : {ys:?}"
        );
    }

}
