// render/entity/models/humanoid.rs - Port de `HumanoidModel`, `ZombieModel` et
// `SkeletonModel` (Java 1.20.1).
//
//   `HumanoidModel.createMesh(CubeDeformation, yOffset)` (64x64) :
//     head  texOffs(0, 0)  box(-4, -8, -4, 8, 8, 8, def)      pivot (0, y, 0)
//     hat   texOffs(32,0)  box(-4, -8, -4, 8, 8, 8, def+0.5)  pivot (0, y, 0)
//     body  texOffs(16,16) box(-4, 0, -2, 8, 12, 4, def)      pivot (0, y, 0)
//     right_arm texOffs(40,16) box(-3, -2, -2, 4, 12, 4, def) pivot (-5, 2+y, 0)
//     left_arm  texOffs(40,16) box(-1, -2, -2, 4, 12, 4, def) mirroir, pivot (5, 2+y, 0)
//     right_leg texOffs(0, 16) box(-2, 0, -2, 4, 12, 4, def)  pivot (-1.9, 12+y, 0)
//     left_leg  texOffs(0, 16) box(-2, 0, -2, 4, 12, 4, def)  mirroir, pivot (1.9, 12+y, 0)
//
//   `LayerDefinitions.ZOMBIE` = `createMesh(NONE, 0)` (64x64).
//   `SkeletonModel.createBodyLayer()` (64x32) : tête/chapeau/corps identiques,
//   membres fins remplacés :
//     right_arm texOffs(40,16) box(-1, -2, -1, 2, 12, 2) pivot (-5, 2, 0)
//     left_arm  idem mirroir, pivot (5, 2, 0)
//     right_leg texOffs(0, 16) box(-1, 0, -1, 2, 12, 2)  pivot (-2, 12, 0)
//     left_leg  idem mirroir, pivot (2, 12, 0)
//
// `HumanoidModel.setupAnim` (marche + tête) est partagé par les familles
// humanoïdes (`zombie.rs`, `skeleton.rs`, `enderman.rs`, …) via
// `part_rotation` ; les familles `AbstractZombieModel` (`zombie.rs`,
// `drowned.rs`, `zombie_villager.rs`) ajoutent les bras tendus.
//
// `HumanoidModel.setupAnim` complet (marche, monture, accroupi, nage,
// `ArmPose` gauche/droite, `setupAttackAnimation`, `bobModelPart`) porté par
// [`part_pose_ext`] via `EntityAnimationState` (`riding`, `crouching`,
// `swim_amount`, `swimming`, `using_item`, `use_item_in_main_hand`,
// `right_arm_pose`, `left_arm_pose`, `attack_ticks`, `main_arm_right`,
// `age_in_ticks`, `delta_movement`/`elytra_flying`). Les familles
// `AbstractZombieModel` (`zombie.rs`, `drowned.rs`, `zombie_villager.rs`) et
// `SkeletonModel` ajoutent leur geste de bras par-dessus. Le chemin historique
// `part_rotation` reste l'état neutre (âge 0, pas de monture/accroupi/nage,
// `ArmPose.EMPTY`, `attackTime = 0`).
// Écart documenté : `getFallFlyingTicks() > 4` n'a pas de compteur dans
// l'état ; `elytra_flying` tient lieu de drapeau. Le `limbSwing` brut n'est
// connu qu'à `mod phase` (nage `limbSwing % 26` et `cos(limbSwing·0.333)`
// reconstruits via `phase / 0.6662`).
use super::{apply_pose, clamp_head_yaw, swing, AnimParams, ARM_SWING, LEG_SWING, LEG_YAW_RAD, ZOMBIE_ARM_X};
use crate::render::entity::animation::{EntityAnimationState, HumanoidArmPose};
use crate::render::entity::model::{Cube, ModelPart, PartPose};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Texture du zombie (`assets/minecraft/textures/entity/zombie/zombie.png`).
pub const ZOMBIE_TEXTURE: &str = "minecraft/textures/entity/zombie/zombie.png";
/// Texture du squelette (`assets/minecraft/textures/entity/skeleton/skeleton.png`).
pub const SKELETON_TEXTURE: &str = "minecraft/textures/entity/skeleton/skeleton.png";

/// `HumanoidModel.createMesh(CubeDeformation, yOffset)` : mesh humanoïde complet.
///
/// `deformation` est le gonflement de `CubeDeformation` appliqué à toutes les
/// boîtes (le chapeau reçoit `deformation.extend(0.5)` = `deformation + 0.5`) ;
/// `y_offset` est le décalage vertical des pivots (`p_170683_`).
pub fn create_mesh(deformation: f32, y_offset: f32) -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, y_offset, 0.0]).add_box_inflated(
                [0, 0],
                [-4.0, -8.0, -4.0],
                [8.0, 8.0, 8.0],
                deformation,
            ),
        )
        .child(
            "hat",
            ModelPart::new([0.0, y_offset, 0.0]).add_box_inflated(
                [32, 0],
                [-4.0, -8.0, -4.0],
                [8.0, 8.0, 8.0],
                deformation + 0.5,
            ),
        )
        .child(
            "body",
            ModelPart::new([0.0, y_offset, 0.0]).add_box_inflated(
                [16, 16],
                [-4.0, 0.0, -2.0],
                [8.0, 12.0, 4.0],
                deformation,
            ),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, 2.0 + y_offset, 0.0]).add_box_inflated(
                [40, 16],
                [-3.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
                deformation,
            ),
        )
        .child(
            "left_arm",
            mirrored_inflated(
                ModelPart::new([5.0, 2.0 + y_offset, 0.0]),
                [40, 16],
                [-1.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
                deformation,
            ),
        )
        .child(
            "right_leg",
            ModelPart::new([-1.9, 12.0 + y_offset, 0.0]).add_box_inflated(
                [0, 16],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
                deformation,
            ),
        )
        .child(
            "left_leg",
            mirrored_inflated(
                ModelPart::new([1.9, 12.0 + y_offset, 0.0]),
                [0, 16],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
                deformation,
            ),
        )
}

/// `CubeListBuilder.mirror().addBox(..., deformation)` : cube mirroité **et**
/// gonflé (`ModelPart` n'expose que `add_box_mirrored` sans gonflement).
fn mirrored_inflated(
    mut part: ModelPart,
    tex_offs: [u32; 2],
    min: [f32; 3],
    size: [f32; 3],
    inflate: f32,
) -> ModelPart {
    part.cubes
        .push(Cube::inflated(tex_offs, min, size, inflate).mirrored());
    part
}

/// `LayerDefinitions.ZOMBIE` : mesh humanoïde complet (bras tendus animés par
/// `AnimationUtils.animateZombieArms`).
pub fn zombie() -> ModelPart {
    create_mesh(0.0, 0.0)
}

/// `LayerDefinitions.SKELETON` : mesh humanoïde à membres fins.
pub fn skeleton() -> ModelPart {
    let mut root = create_mesh(0.0, 0.0);
    root.set_child(
        "right_arm",
        ModelPart::new([-5.0, 2.0, 0.0]).add_box([40, 16], [-1.0, -2.0, -1.0], [2.0, 12.0, 2.0]),
    );
    root.set_child(
        "left_arm",
        ModelPart::new([5.0, 2.0, 0.0]).add_box_mirrored(
            [40, 16],
            [-1.0, -2.0, -1.0],
            [2.0, 12.0, 2.0],
        ),
    );
    root.set_child(
        "right_leg",
        ModelPart::new([-2.0, 12.0, 0.0]).add_box([0, 16], [-1.0, 0.0, -1.0], [2.0, 12.0, 2.0]),
    );
    root.set_child(
        "left_leg",
        ModelPart::new([2.0, 12.0, 0.0]).add_box_mirrored(
            [0, 16],
            [-1.0, 0.0, -1.0],
            [2.0, 12.0, 2.0],
        ),
    );
    root
}

/// Rotation d'une partie (`HumanoidModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
///
/// `zombie_arms` ajoute `AnimationUtils.animateZombieArms` (bras tendus,
/// `isAggressive = false`, `attackTime = 0`, âge 0) des familles
/// `AbstractZombieModel` (zombie, drowned, zombie_villager) ; sinon les bras
/// balancent normalement
/// (`right_arm.xRot = cos(limbSwing * 0.6662F + π) * 2 * amount * 0.5`) puis
/// `bobModelPart` à l'âge 0 (`zRot = ±(cos(0) * 0.05 + 0.05)`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams, zombie_arms: bool) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        // `this.hat.copyFrom(this.head)` : le chapeau suit la tête.
        "head" | "hat" => [pitch, yaw, 0.0],
        "right_arm" => arm(phase, amount, true, zombie_arms),
        "left_arm" => arm(phase, amount, false, zombie_arms),
        // Jambes : balancement Vanilla + pincement 0.005 rad (y et z).
        "right_leg" => [swing(phase, amount, LEG_SWING), LEG_YAW_RAD, LEG_YAW_RAD],
        "left_leg" => [
            swing(phase + PI, amount, LEG_SWING),
            -LEG_YAW_RAD,
            -LEG_YAW_RAD,
        ],
        _ => base,
    }
}

/// Bras humanoïde : balancement normal, ou bras tendus du zombie
/// (`animateZombieArms` avec `isAggressive = false`, `attackTime = 0`, âge 0).
fn arm(phase: f32, amount: f32, right: bool, zombie_arms: bool) -> [f32; 3] {
    if zombie_arms {
        // `f = sin(0) = 0`, `f1 = sin(...) = 0` → `xRot = -π/2.25` puis bob à
        // l'âge 0 : `zRot += ±(cos(0) * 0.05 + 0.05) = ±0.1`.
        let (yaw, z) = if right { (-0.1, 0.1) } else { (0.1, -0.1) };
        [ZOMBIE_ARM_X, yaw, z]
    } else {
        // `rightArm.xRot = cos(limbSwing * 0.6662F + π) * amount` puis
        // `bobModelPart` à l'âge 0 : `zRot = ±0.1`.
        let offset = if right { PI } else { 0.0 };
        let z = if right { 0.1 } else { -0.1 };
        [swing(phase + offset, amount, ARM_SWING), 0.0, z]
    }
}

/// `Mth.lerp(delta, start, end)`.
fn lerp(delta: f32, start: f32, end: f32) -> f32 {
    start + delta * (end - start)
}

/// `HumanoidModel.rotlerpRad(amount, current, target)`.
pub(crate) fn rotlerp_rad(amount: f32, current: f32, target: f32) -> f32 {
    let mut f = (target - current) % TAU;
    if f < -PI {
        f += TAU;
    }
    if f >= PI {
        f -= TAU;
    }
    current + amount * f
}

/// `AnimationUtils.bobModelPart` sur [x, y, z] de rotation.
pub(crate) fn bob_model_part(rotation: &mut [f32; 3], age: f32, sign: f32) {
    rotation[2] += sign * ((age * 0.09).cos() * 0.05 + 0.05);
    rotation[0] += sign * (age * 0.067).sin() * 0.05;
}

/// `AnimationUtils.bobArms(right, left, age)`.
pub(crate) fn bob_arms(right: &mut [f32; 3], left: &mut [f32; 3], age: f32) {
    bob_model_part(right, age, 1.0);
    bob_model_part(left, age, -1.0);
}

/// `AnimationUtils.animateZombieArms` pour un bras : rotation `[xRot, yRot,
/// zRot]` finale (bob inclus).
pub(crate) fn zombie_arm_pose(right: bool, aggressive: bool, attack: f32, age: f32) -> [f32; 3] {
    let f = (attack * PI).sin();
    let f1 = ((1.0 - (1.0 - attack) * (1.0 - attack)) * PI).sin();
    let f2 = -PI / if aggressive { 1.5 } else { 2.25 };
    let x = f2 + f * 1.2 - f1 * 0.4;
    let y = if right {
        -(0.1 - f * 0.6)
    } else {
        0.1 - f * 0.6
    };
    let sign = if right { 1.0 } else { -1.0 };
    let z = sign * ((age * 0.09).cos() * 0.05 + 0.05);
    let x = x + sign * (age * 0.067).sin() * 0.05;
    [x, y, z]
}

/// `AnimationUtils.animateCrossbowHold(right, left, head, right_hand)`.
pub(crate) fn crossbow_hold(
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    head: [f32; 3],
    right_hand: bool,
) {
    if right_hand {
        right[1] = -0.3 + head[1];
        left[1] = 0.6 + head[1];
        right[0] = -FRAC_PI_2 + head[0] + 0.1;
        left[0] = -1.5 + head[0];
    } else {
        left[1] = 0.3 + head[1];
        right[1] = -0.6 + head[1];
        left[0] = -FRAC_PI_2 + head[0] + 0.1;
        right[0] = -1.5 + head[0];
    }
}

/// `AnimationUtils.animateCrossbowCharge(right, left, entity, right_hand)`.
pub(crate) fn crossbow_charge(
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    right_hand: bool,
    ticks: f32,
    duration: f32,
) {
    let f = duration;
    let f1 = ticks.clamp(0.0, f.max(0.0));
    let f2 = if f > 0.0 { f1 / f } else { 0.0 };
    let sign = if right_hand { 1.0 } else { -1.0 };
    let (main, other) = if right_hand {
        (&mut *right, &mut *left)
    } else {
        (&mut *left, &mut *right)
    };
    main[1] = sign * 0.8;
    main[0] = -0.97079635;
    other[0] = main[0];
    other[1] = lerp(f2, 0.4, 0.85) * sign;
    other[0] = lerp(f2, other[0], -FRAC_PI_2);
}

fn pose_right_arm(
    pose: HumanoidArmPose,
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    head: [f32; 3],
    state: &EntityAnimationState,
) {
    match pose {
        HumanoidArmPose::Empty => right[1] = 0.0,
        HumanoidArmPose::Block => {
            right[0] = right[0] * 0.5 - 0.9424779;
            right[1] = -PI / 6.0;
        }
        HumanoidArmPose::Item => {
            right[0] = right[0] * 0.5 - PI / 10.0;
            right[1] = 0.0;
        }
        HumanoidArmPose::ThrowSpear => {
            right[0] = right[0] * 0.5 - PI;
            right[1] = 0.0;
        }
        HumanoidArmPose::BowAndArrow => {
            right[1] = -0.1 + head[1];
            left[1] = 0.1 + head[1] + 0.4;
            right[0] = -FRAC_PI_2 + head[0];
            left[0] = -FRAC_PI_2 + head[0];
        }
        HumanoidArmPose::CrossbowCharge => {
            crossbow_charge(
                right,
                left,
                true,
                state.use_item_ticks,
                state.use_item_duration,
            );
        }
        HumanoidArmPose::CrossbowHold => crossbow_hold(right, left, head, true),
        HumanoidArmPose::Brush => {
            right[0] = right[0] * 0.5 - PI / 5.0;
            right[1] = 0.0;
        }
        HumanoidArmPose::Spyglass => {
            let crouch = if state.crouching { 0.2617994 } else { 0.0 };
            right[0] = (head[0] - 1.9198622 - crouch).clamp(-2.4, 3.3);
            right[1] = head[1] - 0.2617994;
        }
        HumanoidArmPose::TootHorn => {
            right[0] = head[0].clamp(-1.2, 1.2) - 1.4835298;
            right[1] = head[1] - PI / 6.0;
        }
    }
}

fn pose_left_arm(
    pose: HumanoidArmPose,
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    head: [f32; 3],
    state: &EntityAnimationState,
) {
    match pose {
        HumanoidArmPose::Empty => left[1] = 0.0,
        HumanoidArmPose::Block => {
            left[0] = left[0] * 0.5 - 0.9424779;
            left[1] = PI / 6.0;
        }
        HumanoidArmPose::Item => {
            left[0] = left[0] * 0.5 - PI / 10.0;
            left[1] = 0.0;
        }
        HumanoidArmPose::ThrowSpear => {
            left[0] = left[0] * 0.5 - PI;
            left[1] = 0.0;
        }
        HumanoidArmPose::BowAndArrow => {
            right[1] = -0.1 + head[1] - 0.4;
            left[1] = 0.1 + head[1];
            right[0] = -FRAC_PI_2 + head[0];
            left[0] = -FRAC_PI_2 + head[0];
        }
        HumanoidArmPose::CrossbowCharge => {
            crossbow_charge(
                right,
                left,
                false,
                state.use_item_ticks,
                state.use_item_duration,
            );
        }
        HumanoidArmPose::CrossbowHold => crossbow_hold(right, left, head, false),
        HumanoidArmPose::Brush => {
            left[0] = left[0] * 0.5 - PI / 5.0;
            left[1] = 0.0;
        }
        HumanoidArmPose::Spyglass => {
            let crouch = if state.crouching { 0.2617994 } else { 0.0 };
            left[0] = (head[0] - 1.9198622 - crouch).clamp(-2.4, 3.3);
            left[1] = head[1] + 0.2617994;
        }
        HumanoidArmPose::TootHorn => {
            left[0] = head[0].clamp(-1.2, 1.2) - 1.4835298;
            left[1] = head[1] + PI / 6.0;
        }
    }
}

/// `AnimationUtils.swingWeaponDown` (bras seuls).
fn swing_weapon_down(
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    main_arm_right: bool,
    attack: f32,
    age: f32,
) {
    let f = (attack * PI).sin();
    let f1 = ((1.0 - (1.0 - attack) * (1.0 - attack)) * PI).sin();
    right[2] = 0.0;
    left[2] = 0.0;
    right[1] = 0.15707964;
    left[1] = -0.15707964;
    if main_arm_right {
        right[0] = -1.8849558 + (age * 0.09).cos() * 0.15;
        left[0] = (age * 0.19).cos() * 0.5;
        right[0] += f * 2.2 - f1 * 0.4;
        left[0] += f * 1.2 - f1 * 0.4;
    } else {
        right[0] = (age * 0.19).cos() * 0.5;
        left[0] = -1.8849558 + (age * 0.09).cos() * 0.15;
        right[0] += f * 1.2 - f1 * 0.4;
        left[0] += f * 2.2 - f1 * 0.4;
    }
    bob_arms(right, left, age);
}

/// `HumanoidModel.setupAnim` complet.
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    part_pose_ext_opts(name, base, p, state, false)
}

/// Variante de [`part_pose_ext`] avec surcharge de `setupAttackAnimation`
/// (`PiglinModel` : `swingWeaponDown` pour l'attaque au corps à corps).
pub(crate) fn part_pose_ext_opts(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
    swing_attack_override: bool,
) -> PartPose {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let age = state.age_in_ticks;
    let swim = state.swim_amount.clamp(0.0, 1.0);
    let attack = state.attack_ticks.clamp(0.0, 1.0);
    // `flag = getFallFlyingTicks() > 4` (état simplifié : drapeau élytre).
    let flag = state.elytra_flying;
    let flag1 = state.swimming;
    // `limbSwing` brut reconstruit modulo un cycle (`phase / 0.6662`).
    let raw_limb = phase / 0.6662;

    let mut head_rot = [pitch, yaw, 0.0];
    if flag {
        head_rot[0] = -FRAC_PI_2 / 2.0;
    } else if swim > 0.0 {
        if flag1 {
            head_rot[0] = rotlerp_rad(swim, pitch, -FRAC_PI_2 / 2.0);
        } else {
            head_rot[0] = rotlerp_rad(swim, -FRAC_PI_2 / 2.0, pitch);
        }
    }
    // `body.yRot = 0` en Vanilla ; on conserve `base` (nul sur le mesh) pour
    // que le chemin par défaut reste identique aux rotations historiques.
    let mut body_rot = base;
    let flight_scale = if flag {
        let len_sqr = state.delta_movement[0] * state.delta_movement[0]
            + state.delta_movement[1] * state.delta_movement[1]
            + state.delta_movement[2] * state.delta_movement[2];
        ((len_sqr / 0.2).powi(3)).max(1.0)
    } else {
        1.0
    };
    let mut right_arm = [
        swing(phase + PI, amount, ARM_SWING) / flight_scale,
        0.0,
        0.0,
    ];
    let mut left_arm = [
        swing(phase, amount, ARM_SWING) / flight_scale,
        0.0,
        0.0,
    ];
    let mut right_leg = [
        swing(phase, amount, LEG_SWING) / flight_scale,
        LEG_YAW_RAD,
        LEG_YAW_RAD,
    ];
    let mut left_leg = [
        swing(phase + PI, amount, LEG_SWING) / flight_scale,
        -LEG_YAW_RAD,
        -LEG_YAW_RAD,
    ];
    if state.riding {
        right_arm[0] += -PI / 5.0;
        left_arm[0] += -PI / 5.0;
        right_leg = [-1.4137167, PI / 10.0, 0.07853982];
        left_leg = [-1.4137167, -PI / 10.0, -0.07853982];
    }
    right_arm[1] = 0.0;
    left_arm[1] = 0.0;

    // `poseRightArm` / `poseLeftArm`.
    let flag2 = state.main_arm_right;
    if state.using_item {
        let flag3 = state.use_item_in_main_hand;
        if flag3 == flag2 {
            pose_right_arm(
                state.right_arm_pose,
                &mut right_arm,
                &mut left_arm,
                head_rot,
                state,
            );
        } else {
            pose_left_arm(
                state.left_arm_pose,
                &mut right_arm,
                &mut left_arm,
                head_rot,
                state,
            );
        }
    } else {
        let flag4 = if flag2 {
            state.left_arm_pose.is_two_handed()
        } else {
            state.right_arm_pose.is_two_handed()
        };
        if flag2 != flag4 {
            pose_left_arm(
                state.left_arm_pose,
                &mut right_arm,
                &mut left_arm,
                head_rot,
                state,
            );
            pose_right_arm(
                state.right_arm_pose,
                &mut right_arm,
                &mut left_arm,
                head_rot,
                state,
            );
        } else {
            pose_right_arm(
                state.right_arm_pose,
                &mut right_arm,
                &mut left_arm,
                head_rot,
                state,
            );
            pose_left_arm(
                state.left_arm_pose,
                &mut right_arm,
                &mut left_arm,
                head_rot,
                state,
            );
        }
    }

    // `setupAttackAnimation`.
    let mut right_arm_offset = [0.0f32; 3];
    let mut left_arm_offset = [0.0f32; 3];
    if attack > 0.0 && swing_attack_override {
        swing_weapon_down(
            &mut right_arm,
            &mut left_arm,
            state.main_arm_right,
            attack,
            age,
        );
    } else if attack > 0.0 {
        let arm_right = state.main_arm_right;
        let mut body_yaw = (attack.sqrt() * TAU).sin() * 0.2;
        if !arm_right {
            body_yaw *= -1.0;
        }
        right_arm_offset[0] = -body_yaw.cos() * 5.0 - (-5.0);
        right_arm_offset[2] = body_yaw.sin() * 5.0;
        left_arm_offset[0] = body_yaw.cos() * 5.0 - 5.0;
        left_arm_offset[2] = -body_yaw.sin() * 5.0;
        right_arm[1] += body_yaw;
        left_arm[1] += body_yaw;
        left_arm[0] += body_yaw;
        let mut f = 1.0 - attack;
        f *= f;
        f *= f;
        f = 1.0 - f;
        let f1 = (f * PI).sin();
        let f2 = (attack * PI).sin() * -(head_rot[0] - 0.7) * 0.75;
        let target = if arm_right {
            &mut right_arm
        } else {
            &mut left_arm
        };
        target[0] -= f1 * 1.2 + f2;
        target[1] += body_yaw * 2.0;
        target[2] += (attack * PI).sin() * -0.4;
        body_rot[1] = body_yaw;
    }

    // Accroupi / positions.
    let mut head_offset = [0.0f32; 3];
    let mut body_offset = [0.0f32; 3];
    let mut leg_offset = [0.0f32; 3];
    if state.crouching {
        body_rot[0] = 0.5;
        right_arm[0] += 0.4;
        left_arm[0] += 0.4;
        leg_offset = [0.0, 0.2, 4.0];
        head_offset = [0.0, 4.2, 0.0];
        body_offset = [0.0, 3.2, 0.0];
        right_arm_offset[1] = 5.2 - 2.0;
        left_arm_offset[1] = 5.2 - 2.0;
    }

    // `bobModelPart`.
    if state.right_arm_pose != HumanoidArmPose::Spyglass {
        bob_model_part(&mut right_arm, age, 1.0);
    }
    if state.left_arm_pose != HumanoidArmPose::Spyglass {
        bob_model_part(&mut left_arm, age, -1.0);
    }

    // Nage.
    if swim > 0.0 {
        let f5 = raw_limb % 26.0;
        let attack_arm_right = state.main_arm_right;
        let f1 = if attack_arm_right && attack > 0.0 {
            0.0
        } else {
            swim
        };
        let f2 = if !attack_arm_right && attack > 0.0 {
            0.0
        } else {
            swim
        };
        if !state.using_item {
            let quad = |f: f32| -65.0 * f + f * f;
            let (left_t, right_t) = if f5 < 14.0 {
                let k = quad(f5) / quad(14.0);
                (
                    [0.0, PI, PI + 1.8707964 * k],
                    [0.0, PI, PI - 1.8707964 * k],
                )
            } else if f5 < 22.0 {
                let f6 = (f5 - 14.0) / 8.0;
                (
                    [FRAC_PI_2 * f6, PI, 5.012389 - 1.8707964 * f6],
                    [FRAC_PI_2 * f6, PI, 1.2707963 + 1.8707964 * f6],
                )
            } else {
                let f3 = (f5 - 22.0) / 4.0;
                let x = FRAC_PI_2 - FRAC_PI_2 * f3;
                ([x, PI, PI], [x, PI, PI])
            };
            for i in 0..3 {
                left_arm[i] = rotlerp_rad(f2, left_arm[i], left_t[i]);
                right_arm[i] = lerp(f1, right_arm[i], right_t[i]);
            }
        }
        left_leg[0] = lerp(
            swim,
            left_leg[0],
            0.3 * (raw_limb * 0.33333334 + PI).cos(),
        );
        right_leg[0] = lerp(swim, right_leg[0], 0.3 * (raw_limb * 0.33333334).cos());
    }

    let mut pose = PartPose::rotation_only(base);
    match name {
        "head" | "hat" => {
            pose.rotation = head_rot;
            pose.offset = head_offset;
        }
        "body" => {
            pose.rotation = body_rot;
            pose.offset = body_offset;
        }
        "right_arm" => {
            pose.rotation = right_arm;
            pose.offset = right_arm_offset;
        }
        "left_arm" => {
            pose.rotation = left_arm;
            pose.offset = left_arm_offset;
        }
        "right_leg" => {
            pose.rotation = right_leg;
            pose.offset = leg_offset;
        }
        "left_leg" => {
            pose.rotation = left_leg;
            pose.offset = leg_offset;
        }
        _ => {}
    }
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p, false));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boîtes exactes du mesh humanoïde (`HumanoidModel.createMesh`).
    #[test]
    fn boites_humanoide_vanilla() {
        let z = zombie();
        let cube = |part: &str| z.get(part).unwrap().cubes[0].clone();
        assert_eq!(cube("head").tex_offs, [0, 0]);
        assert_eq!(cube("head").min, [-4.0, -8.0, -4.0]);
        assert_eq!(cube("head").max, [4.0, 0.0, 4.0]);
        assert_eq!(cube("hat").tex_offs, [32, 0]);
        assert_eq!(cube("hat").inflate, 0.5);
        assert_eq!(cube("body").tex_offs, [16, 16]);
        assert_eq!(cube("body").max, [4.0, 12.0, 2.0]);
        // Pivots exacts des membres.
        assert_eq!(z.get("right_arm").unwrap().origin, [-5.0, 2.0, 0.0]);
        assert_eq!(z.get("left_arm").unwrap().origin, [5.0, 2.0, 0.0]);
        assert_eq!(z.get("right_leg").unwrap().origin, [-1.9, 12.0, 0.0]);
        assert_eq!(z.get("left_leg").unwrap().origin, [1.9, 12.0, 0.0]);
        assert!(z.get("left_arm").unwrap().cubes[0].mirror);
        assert!(z.get("left_leg").unwrap().cubes[0].mirror);
    }

    /// `createMesh` générique : gonflement (`CubeDeformation(0.25)`) et
    /// décalage vertical des pivots (`yOffset`) exactement comme Vanilla ;
    /// les membres gauches restent mirroités malgré le gonflement.
    #[test]
    fn create_mesh_deformation_et_offset() {
        let m = create_mesh(0.25, 1.5);
        assert_eq!(m.get("head").unwrap().origin, [0.0, 1.5, 0.0]);
        assert_eq!(m.get("head").unwrap().cubes[0].inflate, 0.25);
        // Le chapeau reçoit `deformation.extend(0.5)` = 0.75.
        assert_eq!(m.get("hat").unwrap().cubes[0].inflate, 0.75);
        assert_eq!(m.get("right_arm").unwrap().origin, [-5.0, 3.5, 0.0]);
        assert_eq!(m.get("left_leg").unwrap().origin, [1.9, 13.5, 0.0]);
        assert_eq!(m.get("body").unwrap().cubes[0].inflate, 0.25);
        let la = &m.get("left_arm").unwrap().cubes[0];
        assert!(la.mirror, "bras gauche mirroité");
        assert_eq!(la.inflate, 0.25);
        let ll = &m.get("left_leg").unwrap().cubes[0];
        assert!(ll.mirror, "jambe gauche mirroité");
        assert_eq!(ll.inflate, 0.25);
        assert!(!m.get("right_arm").unwrap().cubes[0].mirror);
    }

    /// Le squelette a des membres fins (2x12x2) mais la même tête que le zombie.
    #[test]
    fn boites_squelette_fines() {
        let s = skeleton();
        let arm = &s.get("right_arm").unwrap().cubes[0];
        assert_eq!(arm.min, [-1.0, -2.0, -1.0]);
        assert_eq!(arm.max, [1.0, 10.0, 1.0]);
        let leg = &s.get("right_leg").unwrap().cubes[0];
        assert_eq!(leg.max, [1.0, 12.0, 1.0]);
        assert_eq!(s.get("head").unwrap().cubes[0].max, [4.0, 0.0, 4.0]);
        assert_eq!(s.get("right_leg").unwrap().origin, [-2.0, 12.0, 0.0]);
        assert_eq!(s.get("left_leg").unwrap().origin, [2.0, 12.0, 0.0]);
    }

    /// `setupAnim` humanoïde : bras balancés (`±amount`, zRot ±0.1 du bob à
    /// l'âge 0), jambes `±1.4·amount` pincées de 0.005 rad.
    #[test]
    fn animation_humanoide_vanilla() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: 45.0,
            head_pitch: -10.0,
        };
        let right = part_rotation("right_arm", [0.0; 3], &p, false);
        assert!((right[0] - ARM_SWING).abs() < 1e-5, "x = {}", right[0]);
        assert!((right[2] - 0.1).abs() < 1e-6, "z = {}", right[2]);
        let left = part_rotation("left_arm", [0.0; 3], &p, false);
        assert!((left[0] + ARM_SWING).abs() < 1e-5);
        assert!((left[2] + 0.1).abs() < 1e-6);
        // Jambes : cos(π) = −1 à la demi-phase, pincement y/z.
        let rl = part_rotation("right_leg", [0.0; 3], &p, false);
        assert!((rl[0] + LEG_SWING).abs() < 1e-5);
        assert_eq!(rl[1], LEG_YAW_RAD);
        assert_eq!(rl[2], LEG_YAW_RAD);
        let ll = part_rotation("left_leg", [0.0; 3], &p, false);
        assert!((ll[0] - LEG_SWING).abs() < 1e-5);
        assert_eq!(ll[1], -LEG_YAW_RAD);
        // Tête : lacet direct + tangage.
        let head = part_rotation("head", [0.0; 3], &p, false);
        assert!((head[1].to_degrees() - 45.0).abs() < 1e-3);
        assert!((head[0].to_degrees() + 10.0).abs() < 1e-3);
        assert_eq!(part_rotation("hat", [0.0; 3], &p, false), head);
    }

    /// Zombie : bras tendus (`−π/2.25`) + bob, non agressif.
    #[test]
    fn animation_bras_zombie() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let r = part_rotation("right_arm", [0.0; 3], &p, true);
        assert!((r[0] - ZOMBIE_ARM_X).abs() < 1e-6);
        assert!((r[1] + 0.1).abs() < 1e-6);
        assert!((r[2] - 0.1).abs() < 1e-6);
        let l = part_rotation("left_arm", [0.0; 3], &p, true);
        assert!((l[1] - 0.1).abs() < 1e-6);
        assert!((l[2] + 0.1).abs() < 1e-6);
    }
}
