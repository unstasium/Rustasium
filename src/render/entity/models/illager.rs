// render/entity/models/illager.rs - Famille `IllagerModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.IllagerModel` — kinds `ModelKind::Illusioner`,
// `ModelKind::Evoker`, `ModelKind::Vindicator`, `ModelKind::Pillager`.
//
// `IllagerModel.createBodyLayer()` (64x64) :
//   head  texOffs(0, 0)  box(-4, -10, -4, 8, 10, 8)   pivot ZERO
//     hat   texOffs(32, 0) box(-4, -10, -4, 8, 12, 8, gonflé 0.45) pivot ZERO
//     nose  texOffs(24, 0) box(-1, -1, -6, 2, 4, 2)   pivot (0, −2, 0)
//   body  texOffs(16, 20) box(-4, 0, -3, 8, 12, 6)
//         texOffs(0, 38)  box(-4, 0, -3, 8, 20, 6, gonflé 0.5)  pivot ZERO
//   arms  texOffs(44, 22) box(-8, -2, -2, 4, 8, 4)
//         texOffs(40, 38) box(-4, 2, -2, 8, 4, 4)  pivot (0, 3, −1),
//         rotation (−0.75, 0, 0)
//     left_shoulder texOffs(44, 22) box(4, -2, -2, 4, 8, 4) mirroir, pivot ZERO
//   right_leg texOffs(0, 22) box(-2, 0, -2, 4, 12, 4) pivot (−2, 12, 0)
//   left_leg  idem mirroir,                           pivot (2, 12, 0)
//   right_arm texOffs(40, 46) box(-3, -2, -2, 4, 12, 4) pivot (−5, 2, 0)
//   left_arm  idem mirroir (-1, -2, -2, 4, 12, 4),      pivot (5, 2, 0)
//   12 cubes.
//
// `IllagerModel.setupAnim` : tête (lacet/tangage) ; sans monture, bras
// `cos(limbSwing·0.6662 ∓ …)·2·amount·0.5` et jambes `cos(...)·1.4·amount·0.5`
// (amplitude 0.7), `yRot`/`zRot` = 0 ; avec monture (`riding`), poses repliées.
// Puis la pose de bras `AbstractIllager.IllagerArmPose` :
//   - CROSSED (défaut) : partie `arms` visible, bras individuels masqués ;
//   - ATTACKING : `animateZombieArms` (main vide) ou `swingWeaponDown`
//     (arme en main) avec `attackTime`/`ageInTicks` ;
//   - SPELLCASTING, BOW_AND_ARROW, CROSSBOW_HOLD, CROSSBOW_CHARGE,
//     CELEBRATING : formules `AnimationUtils` exactes.
// Portés par [`part_pose_ext`] depuis `EntityAnimationState`
// (`illager_arm_pose`, `illager_hat_visible`, `has_main_hand_item`,
// `main_arm_right`, `attack_ticks`, `use_item_ticks`, `use_item_duration`,
// `riding`) ; visibilités via `PartPose.visible`. Le constructeur masque le
// chapeau (`hat.visible = false`, seul l'IllusionerRenderer le réaffiche via
// `illager_hat_visible`).
//
// Écarts documentés : lacet de tête direct (convention du portage). Les
// renderers Vanilla `IllagerRenderer` n'ajoutent aucune cape (seulement
// `CustomHeadLayer` + `ItemInHandLayer`, ce dernier conditionné par
// `Mob::render_visuals` : vindicator `isAggressive`, evoker `isCastingSpell`,
// illusioner `isCastingSpell || isAggressive`, pillager toujours).
use super::{apply_pose, clamp_head_yaw, swing, AnimParams};
use crate::render::entity::animation::{EntityAnimationState, IllagerArmPose};
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Amplitude des jambes illager : `1.4F * 0.5F`.
pub const ILLAGER_LEG_SWING: f32 = 0.7;

/// `IllagerModel.createBodyLayer()` (12 cubes).
pub fn build() -> ModelPart {
    // MCP: IllagerModel.createBodyLayer
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-4.0, -10.0, -4.0], [8.0, 10.0, 8.0])
                .child(
                    "hat",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box_inflated(
                        [32, 0],
                        [-4.0, -10.0, -4.0],
                        [8.0, 12.0, 8.0],
                        0.45,
                    ),
                )
                .child(
                    "nose",
                    ModelPart::new([0.0, -2.0, 0.0]).add_box(
                        [24, 0],
                        [-1.0, -1.0, -6.0],
                        [2.0, 4.0, 2.0],
                    ),
                ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([16, 20], [-4.0, 0.0, -3.0], [8.0, 12.0, 6.0])
                .add_box_inflated([0, 38], [-4.0, 0.0, -3.0], [8.0, 20.0, 6.0], 0.5),
        )
        .child(
            "arms",
            ModelPart::new([0.0, 3.0, -1.0])
                .rotated([(-0.75f32).to_degrees(), 0.0, 0.0])
                .add_box([44, 22], [-8.0, -2.0, -2.0], [4.0, 8.0, 4.0])
                .add_box([40, 38], [-4.0, 2.0, -2.0], [8.0, 4.0, 4.0])
                .child(
                    "left_shoulder",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box_mirrored(
                        [44, 22],
                        [4.0, -2.0, -2.0],
                        [4.0, 8.0, 4.0],
                    ),
                ),
        )
        .child(
            "right_leg",
            ModelPart::new([-2.0, 12.0, 0.0]).add_box([0, 22], [-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
        )
        .child(
            "left_leg",
            ModelPart::new([2.0, 12.0, 0.0]).add_box_mirrored(
                [0, 22],
                [-2.0, 0.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, 2.0, 0.0]).add_box(
                [40, 46],
                [-3.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([5.0, 2.0, 0.0]).add_box_mirrored(
                [40, 46],
                [-1.0, -2.0, -2.0],
                [4.0, 12.0, 4.0],
            ),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`IllagerModel.setupAnim`, pose de bras CROSSED par
/// défaut — visibilité hors API) : tête directe, bras `±amount`, jambes
/// `±0.7·amount`.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    match name {
        "head" => [pitch, yaw, 0.0],
        "right_arm" => [swing(phase + PI, amount, 1.0), 0.0, 0.0],
        "left_arm" => [swing(phase, amount, 1.0), 0.0, 0.0],
        "right_leg" => [swing(phase, amount, ILLAGER_LEG_SWING), 0.0, 0.0],
        "left_leg" => [swing(phase + PI, amount, ILLAGER_LEG_SWING), 0.0, 0.0],
        _ => base,
    }
}

/// `AnimationUtils.bobModelPart(part, ageInTicks, sign)`.
fn bob_model_part(rotation: &mut [f32; 3], age: f32, sign: f32) {
    rotation[2] += sign * ((age * 0.09).cos() * 0.05 + 0.05);
    rotation[0] += sign * (age * 0.067).sin() * 0.05;
}

/// `AnimationUtils.bobArms(right, left, ageInTicks)`.
fn bob_arms(right: &mut [f32; 3], left: &mut [f32; 3], age: f32) {
    bob_model_part(right, age, 1.0);
    bob_model_part(left, age, -1.0);
}

/// `AnimationUtils.animateZombieArms(leftArm, rightArm, true, attackTime, age)`.
fn animate_zombie_arms(left: &mut [f32; 3], right: &mut [f32; 3], attack: f32, age: f32) {
    let f = (attack * PI).sin();
    let f1 = ((1.0 - (1.0 - attack) * (1.0 - attack)) * PI).sin();
    left[2] = 0.0;
    right[2] = 0.0;
    right[1] = -(0.1 - f * 0.6);
    left[1] = 0.1 - f * 0.6;
    let f2 = -PI / 1.5;
    right[0] = f2;
    left[0] = f2;
    right[0] += f * 1.2 - f1 * 0.4;
    left[0] += f * 1.2 - f1 * 0.4;
    bob_arms(right, left, age);
}

/// `AnimationUtils.swingWeaponDown(rightArm, leftArm, entity, attackTime, age)`.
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

/// `AnimationUtils.animateCrossbowHold(rightArm, leftArm, head, true)`.
fn animate_crossbow_hold(
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    head_rot: [f32; 3],
) {
    right[1] = -0.3 + head_rot[1];
    left[1] = 0.6 + head_rot[1];
    right[0] = -PI / 2.0 + head_rot[0] + 0.1;
    left[0] = -1.5 + head_rot[0];
}

/// `AnimationUtils.animateCrossbowCharge(rightArm, leftArm, entity, true)`.
fn animate_crossbow_charge(
    right: &mut [f32; 3],
    left: &mut [f32; 3],
    use_item_ticks: f32,
    use_item_duration: f32,
) {
    right[1] = -0.8;
    right[0] = -0.97079635;
    left[0] = right[0];
    let f = use_item_duration;
    let f1 = use_item_ticks.clamp(0.0, f.max(0.0));
    let f2 = if f > 0.0 { f1 / f } else { 0.0 };
    left[1] = (0.4 + (0.85 - 0.4) * f2) * 1.0;
    left[0] = left[0] + f2 * (-PI / 2.0 - left[0]);
}

/// `IllagerModel.setupAnim` complet (locomotion + pose de bras + visibilités).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let phase = p.limb_swing * TAU;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let age = state.age_in_ticks;
    let attack = state.attack_ticks.clamp(0.0, 1.0);

    let mut pose = PartPose::rotation_only(base);
    let head_rot = [pitch, yaw, 0.0];
    let mut right_arm = [0.0; 3];
    let mut left_arm = [0.0; 3];
    let mut right_leg = [0.0; 3];
    let mut left_leg = [0.0; 3];

    // Locomotion.
    if state.riding {
        right_arm = [-PI / 5.0, 0.0, 0.0];
        left_arm = [-PI / 5.0, 0.0, 0.0];
        right_leg = [-1.4137167, PI / 10.0, 0.07853982];
        left_leg = [-1.4137167, -PI / 10.0, -0.07853982];
    } else {
        right_arm = [swing(phase + PI, amount, 1.0), 0.0, 0.0];
        left_arm = [swing(phase, amount, 1.0), 0.0, 0.0];
        right_leg = [swing(phase, amount, ILLAGER_LEG_SWING), 0.0, 0.0];
        left_leg = [swing(phase + PI, amount, ILLAGER_LEG_SWING), 0.0, 0.0];
    }

    // Pose de bras (`AbstractIllager.IllagerArmPose`).
    match state.illager_arm_pose {
        IllagerArmPose::Attacking => {
            if !state.has_main_hand_item {
                animate_zombie_arms(&mut left_arm, &mut right_arm, attack, age);
            } else {
                swing_weapon_down(
                    &mut right_arm,
                    &mut left_arm,
                    state.main_arm_right,
                    attack,
                    age,
                );
            }
        }
        IllagerArmPose::Spellcasting => {
            let c = (age * 0.6662).cos() * 0.25;
            right_arm = [c, 0.0, 2.3561945];
            left_arm = [c, 0.0, -2.3561945];
        }
        IllagerArmPose::BowAndArrow => {
            right_arm[1] = -0.1 + head_rot[1];
            right_arm[0] = -PI / 2.0 + head_rot[0];
            right_arm[2] = 0.0;
            left_arm[0] = -0.9424779 + head_rot[0];
            left_arm[1] = head_rot[1] - 0.4;
            left_arm[2] = PI / 2.0;
        }
        IllagerArmPose::CrossbowHold => {
            animate_crossbow_hold(&mut right_arm, &mut left_arm, head_rot);
        }
        IllagerArmPose::CrossbowCharge => {
            animate_crossbow_charge(
                &mut right_arm,
                &mut left_arm,
                state.use_item_ticks,
                state.use_item_duration,
            );
        }
        IllagerArmPose::Celebrating => {
            let c = (age * 0.6662).cos() * 0.05;
            right_arm = [c, 0.0, 2.670354];
            left_arm = [c, 0.0, -2.3561945];
        }
        IllagerArmPose::Crossed => {}
    }

    let crossed = state.illager_arm_pose == IllagerArmPose::Crossed;
    match name {
        "head" => pose.rotation = [pitch, yaw, 0.0],
        "hat" => {
            pose.rotation = base;
            pose.visible = state.illager_hat_visible;
        }
        "right_arm" => {
            pose.rotation = right_arm;
            pose.visible = !crossed;
        }
        "left_arm" => {
            pose.rotation = left_arm;
            pose.visible = !crossed;
        }
        "right_leg" => pose.rotation = right_leg,
        "left_leg" => pose.rotation = left_leg,
        "arms" => {
            pose.rotation = base;
            pose.visible = crossed;
        }
        _ => {}
    }
    pose
}

/// `setupAnim` : applique `part_rotation` aux parties d'un modèle cloné.
pub fn animate(model: &mut ModelPart, p: &AnimParams) {
    apply_pose(model, &|name, base| part_rotation(name, base, p));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compte récursif des cubes (boîtes imbriquées incluses).
    fn cubes(part: &ModelPart) -> usize {
        part.cubes.len() + part.children.iter().map(|(_, c)| cubes(c)).sum::<usize>()
    }

    /// 12 cubes : tête/chapeau gonflé 0.45/nez, corps 2 boîtes (veste 0.5),
    /// bras croisés 2 boîtes + épaule gauche miroir, jambes, bras 4x12x4
    /// (texOffs 40,46).
    #[test]
    fn boites_illager_vanilla() {
        let m = build();
        assert_eq!(cubes(&m), 12);
        let head = m.get("head").unwrap();
        assert_eq!(head.cubes[0].max, [4.0, 0.0, 4.0]);
        let hat = head.get("hat").unwrap();
        assert_eq!(hat.cubes[0].tex_offs, [32, 0]);
        assert_eq!(hat.cubes[0].size(), [8.0, 12.0, 8.0]);
        assert_eq!(hat.cubes[0].inflate, 0.45);
        let nose = head.get("nose").unwrap();
        assert_eq!(nose.origin, [0.0, -2.0, 0.0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[1].inflate, 0.5);
        let arms = m.get("arms").unwrap();
        assert_eq!(arms.cubes.len(), 2);
        assert_eq!(arms.origin, [0.0, 3.0, -1.0]);
        assert!((arms.rotation[0] - (-0.75f32).to_degrees()).abs() < 1e-4);
        let shoulder = arms.get("left_shoulder").unwrap();
        assert!(shoulder.cubes[0].mirror);
        assert_eq!(shoulder.cubes[0].tex_offs, [44, 22]);
        assert_eq!(m.get("right_arm").unwrap().cubes[0].tex_offs, [40, 46]);
        assert_eq!(m.get("right_arm").unwrap().origin, [-5.0, 2.0, 0.0]);
        assert!(m.get("left_arm").unwrap().cubes[0].mirror);
        assert_eq!(m.get("right_leg").unwrap().origin, [-2.0, 12.0, 0.0]);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : bras `±1.0`, jambes `±0.7` (1.4·0.5), tête directe.
    #[test]
    fn animation_illager() {
        let p = AnimParams {
            limb_swing: 0.5,
            limb_swing_amount: 1.0,
            head_yaw: -120.0,
            head_pitch: 5.0,
        };
        assert!((part_rotation("right_arm", [0.0; 3], &p)[0] - 1.0).abs() < 1e-5);
        assert!((part_rotation("left_arm", [0.0; 3], &p)[0] + 1.0).abs() < 1e-5);
        assert!((part_rotation("right_leg", [0.0; 3], &p)[0] + ILLAGER_LEG_SWING).abs() < 1e-5);
        assert!((part_rotation("left_leg", [0.0; 3], &p)[0] - ILLAGER_LEG_SWING).abs() < 1e-5);
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3);
        assert!((head[0].to_degrees() - 5.0).abs() < 1e-3);
        // Les parties statiques (chapeau/nez/bras croisés) ne bougent pas.
        assert_eq!(part_rotation("hat", [0.0; 3], &p), [0.0; 3]);
        assert_eq!(part_rotation("arms", [0.0; 3], &p), [0.0; 3]);
    }

    fn params() -> AnimParams {
        AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        }
    }

    /// Visibilités par défaut (CROSSED) et chapeau d'illusioner.
    #[test]
    fn animation_illager_visibilites() {
        let p = params();
        let s = EntityAnimationState::default();
        assert!(part_pose_ext("arms", [0.0; 3], &p, &s).visible);
        assert!(!part_pose_ext("right_arm", [0.0; 3], &p, &s).visible);
        assert!(!part_pose_ext("left_arm", [0.0; 3], &p, &s).visible);
        assert!(!part_pose_ext("hat", [0.0; 3], &p, &s).visible);
        assert!(part_pose_ext("head", [0.0; 3], &p, &s).visible);
        let hat = EntityAnimationState {
            illager_hat_visible: true,
            ..EntityAnimationState::default()
        };
        assert!(part_pose_ext("hat", [0.0; 3], &p, &hat).visible);
        // Monture : membres repliés.
        let riding = EntityAnimationState {
            riding: true,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &riding);
        assert!((ra.rotation[0] + PI / 5.0).abs() < 1e-6);
        let rl = part_pose_ext("right_leg", [0.0; 3], &p, &riding);
        assert!((rl.rotation[0] + 1.4137167).abs() < 1e-6);
        assert!((rl.rotation[1] - PI / 10.0).abs() < 1e-6);
        assert!((rl.rotation[2] - 0.07853982).abs() < 1e-6);
        let ll = part_pose_ext("left_leg", [0.0; 3], &p, &riding);
        assert!((ll.rotation[1] + PI / 10.0).abs() < 1e-6);
        assert!((ll.rotation[2] + 0.07853982).abs() < 1e-6);
    }

    /// Poses de bras : sorts, arc, arbalète (port/charge), célébration,
    /// attaque à mains nues et au corps à corps.
    #[test]
    fn animation_illager_poses_de_bras() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 20.0,
            head_pitch: 10.0,
        };
        let yaw = 20.0f32.to_radians();
        let pitch = 10.0f32.to_radians();

        let spell = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::Spellcasting,
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &spell);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &spell);
        assert!(ra.visible && la.visible);
        assert!((ra.rotation[0] - (2.0f32 * 0.6662).cos() * 0.25).abs() < 1e-5);
        assert!((ra.rotation[2] - 2.3561945).abs() < 1e-6);
        assert!((la.rotation[2] + 2.3561945).abs() < 1e-6);
        assert!(!part_pose_ext("arms", [0.0; 3], &p, &spell).visible);

        let bow = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::BowAndArrow,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &bow);
        assert!((ra.rotation[1] - (-0.1 + yaw)).abs() < 1e-5);
        assert!((ra.rotation[0] - (-PI / 2.0 + pitch)).abs() < 1e-5);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &bow);
        assert!((la.rotation[0] - (-0.9424779 + pitch)).abs() < 1e-5);
        assert!((la.rotation[1] - (yaw - 0.4)).abs() < 1e-5);
        assert!((la.rotation[2] - PI / 2.0).abs() < 1e-6);

        let hold = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::CrossbowHold,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &hold);
        assert!((ra.rotation[1] - (-0.3 + yaw)).abs() < 1e-5);
        assert!((ra.rotation[0] - (-PI / 2.0 + pitch + 0.1)).abs() < 1e-5);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &hold);
        assert!((la.rotation[1] - (0.6 + yaw)).abs() < 1e-5);
        assert!((la.rotation[0] - (-1.5 + pitch)).abs() < 1e-5);

        let charge = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::CrossbowCharge,
            using_item: true,
            use_item_ticks: 12.5,
            use_item_duration: 25.0,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &charge);
        assert!((ra.rotation[1] + 0.8).abs() < 1e-6);
        assert!((ra.rotation[0] + 0.97079635).abs() < 1e-6);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &charge);
        assert!((la.rotation[1] - 0.625).abs() < 1e-5);
        assert!(
            (la.rotation[0] - (-0.97079635 + 0.5 * (-PI / 2.0 + 0.97079635))).abs()
                < 1e-5
        );

        let celebrate = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::Celebrating,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &celebrate);
        assert!((ra.rotation[2] - 2.670354).abs() < 1e-6);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &celebrate);
        assert!((la.rotation[2] + 2.3561945).abs() < 1e-6);

        // Attaque à mains nues (`animateZombieArms`, attack 0.5, age 0).
        let attack = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::Attacking,
            attack_ticks: 0.5,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &attack);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &attack);
        let f1 = (0.75 * PI).sin();
        assert!((ra.rotation[1] - 0.5).abs() < 1e-5);
        assert!((la.rotation[1] + 0.5).abs() < 1e-5);
        let base_x = -PI / 1.5 + 1.2 - f1 * 0.4;
        assert!((ra.rotation[0] - base_x).abs() < 1e-5);
        assert!((ra.rotation[2] - 0.1).abs() < 1e-5);
        assert!((la.rotation[2] + 0.1).abs() < 1e-5);

        // Attaque avec arme (`swingWeaponDown`, main droite).
        let armed = EntityAnimationState {
            illager_arm_pose: IllagerArmPose::Attacking,
            has_main_hand_item: true,
            attack_ticks: 0.25,
            age_in_ticks: 0.0,
            ..EntityAnimationState::default()
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &armed);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &armed);
        let f = (0.25 * PI).sin();
        let f1 = ((1.0 - 0.75f32 * 0.75) * PI).sin();
        assert!((ra.rotation[1] - 0.15707964).abs() < 1e-6);
        assert!((la.rotation[1] + 0.15707964).abs() < 1e-6);
        assert!(
            (ra.rotation[0] - (-1.8849558 + 0.15 + f * 2.2 - f1 * 0.4)).abs() < 1e-5
        );
        assert!((la.rotation[0] - (0.5 + f * 1.2 - f1 * 0.4)).abs() < 1e-5);
        assert!((ra.rotation[2] - 0.1).abs() < 1e-5);
        assert!((la.rotation[2] + 0.1).abs() < 1e-5);
    }
}
