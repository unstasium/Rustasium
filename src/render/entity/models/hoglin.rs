// render/entity/models/hoglin.rs - Famille `HoglinModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.HoglinModel.createBodyLayer`
// (`LayerDefinitions.HOGLIN`, `LayerDefinition.create(mesh, 128, 64)`) :
//
//   body      texOffs(1, 1)   box(-8, -7, -13, 16, 14, 26)  pivot (0, 7, 0)
//   mane      texOffs(90, 33) box(0, 0, -9, 0, 10, 19) gonflé 0.001
//                             pivot (0, −14, −5) (enfant du corps)
//   head      texOffs(61, 1)  box(-7, -3, -19, 14, 6, 19)
//                             pivot (0, 2, −12) rot x=0.87266463
//   right_ear texOffs(1, 1)   box(-6, -1, -2, 6, 1, 4)
//                             pivot (−6, −2, −3) rot z=−0.6981317
//   left_ear  texOffs(1, 6)   box(0, -1, -2, 6, 1, 4)
//                             pivot (6, −2, −3)  rot z=0.6981317
//   right_horn texOffs(10, 13) box(-1, -11, -1, 2, 11, 2) pivot (−7, 2, −12)
//   left_horn  texOffs(1, 13)  box(-1, -11, -1, 2, 11, 2) pivot (7, 2, −12)
//   right_front_leg texOffs(66, 42) box(-3, 0, -3, 6, 14, 6)   pivot (−4, 10, −8.5)
//   left_front_leg  texOffs(41, 42) box(-3, 0, -3, 6, 14, 6)   pivot (4, 10, −8.5)
//   right_hind_leg  texOffs(21, 45) box(-2.5, 0, -2.5, 5, 11, 5) pivot (−5, 13, 10)
//   left_hind_leg   texOffs(0, 45)  box(-2.5, 0, -2.5, 5, 11, 5) pivot (5, 13, 10)
//
// `setupAnim` : oreilles (`∓0.6981317 ± limbSwingAmount × sin(limbSwing)`),
// tête (`headYaw`, `xRot = lerp(f, 0.87266463, −0.34906584)` avec
// `f = 1 − |10 − 2i| / 10`, `i = getAttackAnimationRemainingTicks`), pattes
// (`cos(limbSwing) × 1.2 × amount`) ; positions `head.y` et `mane.z` selon
// `f`/`isBaby`. Porté par [`part_pose_ext`] via
// `EntityAnimationState::{hoglin_attack_ticks, is_baby}` ; le chemin
// historique `part_rotation` garde l'absence d'attaque (`f = 0`).
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Conversion phase projet 0..1 → `limbSwing` Vanilla (`limbSwing × 0.6662`).
const LIMB_SWING: f32 = TAU / 0.6662;

/// `HoglinModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "body",
            ModelPart::new([0.0, 7.0, 0.0])
                .add_box([1, 1], [-8.0, -7.0, -13.0], [16.0, 14.0, 26.0])
                .child(
                    "mane",
                    ModelPart::new([0.0, -14.0, -5.0]).add_box_inflated(
                        [90, 33],
                        [0.0, 0.0, -9.0],
                        [0.0, 10.0, 19.0],
                        0.001,
                    ),
                ),
        )
        .child(
            "head",
            ModelPart::new([0.0, 2.0, -12.0])
                .rotated([0.87266463f32.to_degrees(), 0.0, 0.0])
                .add_box([61, 1], [-7.0, -3.0, -19.0], [14.0, 6.0, 19.0])
                .child(
                    "right_ear",
                    ModelPart::new([-6.0, -2.0, -3.0])
                        .rotated([0.0, 0.0, (-0.6981317f32).to_degrees()])
                        .add_box([1, 1], [-6.0, -1.0, -2.0], [6.0, 1.0, 4.0]),
                )
                .child(
                    "left_ear",
                    ModelPart::new([6.0, -2.0, -3.0])
                        .rotated([0.0, 0.0, 0.6981317f32.to_degrees()])
                        .add_box([1, 6], [0.0, -1.0, -2.0], [6.0, 1.0, 4.0]),
                )
                .child(
                    "right_horn",
                    ModelPart::new([-7.0, 2.0, -12.0]).add_box(
                        [10, 13],
                        [-1.0, -11.0, -1.0],
                        [2.0, 11.0, 2.0],
                    ),
                )
                .child(
                    "left_horn",
                    ModelPart::new([7.0, 2.0, -12.0]).add_box(
                        [1, 13],
                        [-1.0, -11.0, -1.0],
                        [2.0, 11.0, 2.0],
                    ),
                ),
        )
        .child(
            "right_front_leg",
            ModelPart::new([-4.0, 10.0, -8.5]).add_box(
                [66, 42],
                [-3.0, 0.0, -3.0],
                [6.0, 14.0, 6.0],
            ),
        )
        .child(
            "left_front_leg",
            ModelPart::new([4.0, 10.0, -8.5]).add_box(
                [41, 42],
                [-3.0, 0.0, -3.0],
                [6.0, 14.0, 6.0],
            ),
        )
        .child(
            "right_hind_leg",
            ModelPart::new([-5.0, 13.0, 10.0]).add_box(
                [21, 45],
                [-2.5, 0.0, -2.5],
                [5.0, 11.0, 5.0],
            ),
        )
        .child(
            "left_hind_leg",
            ModelPart::new([5.0, 13.0, 10.0]).add_box([0, 45], [-2.5, 0.0, -2.5], [5.0, 11.0, 5.0]),
        )
}

/// `LayerDefinition.create(mesh, 128, 64)`.
pub fn tex_size() -> [u32; 2] {
    [128, 64]
}

/// Rotation d'une partie (`HoglinModel.setupAnim`) — sans attaque (f = 0).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let limb = p.limb_swing * LIMB_SWING; // `limbSwing` Vanilla
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();

    match name {
        "right_ear" => [0.0, 0.0, -0.6981317 - amount * limb.sin()],
        "left_ear" => [0.0, 0.0, 0.6981317 + amount * limb.sin()],
        // `f = 1 − |10 − 2i| / 10` vaut 0 sans attaque → `xRot` = 0.87266463.
        "head" => [0.87266463, yaw, 0.0],
        "right_front_leg" => [limb.cos() * 1.2 * amount, 0.0, 0.0],
        "left_front_leg" => [(limb + PI).cos() * 1.2 * amount, 0.0, 0.0],
        // `rightHindLeg.xRot = leftFrontLeg.xRot` ; `leftHindLeg.xRot = rightFrontLeg.xRot`.
        "right_hind_leg" => [(limb + PI).cos() * 1.2 * amount, 0.0, 0.0],
        "left_hind_leg" => [limb.cos() * 1.2 * amount, 0.0, 0.0],
        _ => base,
    }
}

/// `HoglinModel.setupAnim` complet (attaque, positions tête/crinière).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let limb = p.limb_swing * LIMB_SWING;
    let amount = p.limb_swing_amount;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let i = state.hoglin_attack_ticks;
    let f = 1.0 - (10.0 - 2.0 * i).abs() / 10.0;

    match name {
        "right_ear" => pose.rotation = [0.0, 0.0, -0.6981317 - amount * limb.sin()],
        "left_ear" => pose.rotation = [0.0, 0.0, 0.6981317 + amount * limb.sin()],
        "head" => {
            let x = 0.87266463 + f * (-0.34906584 - 0.87266463);
            pose.rotation = [x, yaw, 0.0];
            let target_y = if state.is_baby {
                2.0 + f * (5.0 - 2.0)
            } else {
                2.0
            };
            pose.offset[1] = target_y - 2.0;
        }
        "mane" => {
            let target_z = if state.is_baby { -3.0 } else { -7.0 };
            pose.offset[2] = target_z - (-5.0);
        }
        "right_front_leg" => pose.rotation = [limb.cos() * 1.2 * amount, 0.0, 0.0],
        "left_front_leg" => pose.rotation = [(limb + PI).cos() * 1.2 * amount, 0.0, 0.0],
        "right_hind_leg" => pose.rotation = [(limb + PI).cos() * 1.2 * amount, 0.0, 0.0],
        "left_hind_leg" => pose.rotation = [limb.cos() * 1.2 * amount, 0.0, 0.0],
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

    /// 11 cubes : corps, crinière, tête, 2 oreilles, 2 cornes, 4 pattes.
    #[test]
    fn boites_hoglin_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 6);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 7.0, 0.0]);
        assert_eq!(body.cubes[0].tex_offs, [1, 1]);
        assert_eq!(body.cubes[0].min, [-8.0, -7.0, -13.0]);
        assert_eq!(body.cubes[0].max, [8.0, 7.0, 13.0]);
        let mane = body.get("mane").unwrap();
        assert_eq!(mane.origin, [0.0, -14.0, -5.0]);
        assert_eq!(mane.cubes[0].max, [0.0, 10.0, 10.0]);
        assert_eq!(mane.cubes[0].inflate, 0.001);
        let head = m.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 2.0, -12.0]);
        assert!((head.rotation[0] - 0.87266463f32.to_degrees()).abs() < 1e-5);
        assert_eq!(head.cubes[0].tex_offs, [61, 1]);
        assert_eq!(head.cubes[0].min, [-7.0, -3.0, -19.0]);
        let re = head.get("right_ear").unwrap();
        assert_eq!(re.origin, [-6.0, -2.0, -3.0]);
        assert!((re.rotation[2] - (-0.6981317f32).to_degrees()).abs() < 1e-5);
        assert_eq!(re.cubes[0].min, [-6.0, -1.0, -2.0]);
        let le = head.get("left_ear").unwrap();
        assert_eq!(le.origin, [6.0, -2.0, -3.0]);
        assert!((le.rotation[2] - 0.6981317f32.to_degrees()).abs() < 1e-5);
        assert_eq!(le.cubes[0].tex_offs, [1, 6]);
        assert_eq!(head.get("right_horn").unwrap().origin, [-7.0, 2.0, -12.0]);
        assert_eq!(head.get("left_horn").unwrap().origin, [7.0, 2.0, -12.0]);
        assert_eq!(
            head.get("right_horn").unwrap().cubes[0].max,
            [1.0, 0.0, 1.0]
        );
        for (name, origin, tex, max) in [
            (
                "right_front_leg",
                [-4.0, 10.0, -8.5],
                [66, 42],
                [3.0, 14.0, 3.0],
            ),
            (
                "left_front_leg",
                [4.0, 10.0, -8.5],
                [41, 42],
                [3.0, 14.0, 3.0],
            ),
            (
                "right_hind_leg",
                [-5.0, 13.0, 10.0],
                [21, 45],
                [2.5, 11.0, 2.5],
            ),
            (
                "left_hind_leg",
                [5.0, 13.0, 10.0],
                [0, 45],
                [2.5, 11.0, 2.5],
            ),
        ] {
            let leg = m.get(name).unwrap();
            assert_eq!(leg.origin, origin);
            assert_eq!(leg.cubes[0].tex_offs, tex);
            assert_eq!(leg.cubes[0].max, max);
        }
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_hoglin() {
        assert_eq!(tex_size(), [128, 64]);
    }

    /// Oreilles : oscillation ±amount autour de ∓0.6981317 ; pattes opposées.
    #[test]
    fn animation_hoglin_oreilles_et_pattes() {
        // `limbSwing = π/2` → sin = 1, cos = 0 : oreille droite au minimum.
        let p = AnimParams {
            limb_swing: (PI / 2.0) * 0.6662 / TAU,
            limb_swing_amount: 1.0,
            head_yaw: 45.0,
            head_pitch: 0.0,
        };
        let re = part_rotation("right_ear", [0.0; 3], &p);
        let le = part_rotation("left_ear", [0.0; 3], &p);
        assert!(
            (re[2] - (-0.6981317 - 1.0)).abs() < 1e-5,
            "droite = {}",
            re[2]
        );
        assert!(
            (le[2] - (0.6981317 + 1.0)).abs() < 1e-5,
            "gauche = {}",
            le[2]
        );
        // Bornes Vanilla : |zRot| ≤ 0.6981317 + amount.
        for amount in [0.0, 0.5, 1.0] {
            let p = AnimParams {
                limb_swing_amount: amount,
                ..p
            };
            for (name, sign) in [("right_ear", -1.0f32), ("left_ear", 1.0)] {
                let z = part_rotation(name, [0.0; 3], &p)[2];
                assert!(
                    z.abs() <= 0.6981317 + amount + 1e-5 && z * sign >= 0.6981317 - amount - 1e-5,
                    "{} : {}",
                    name,
                    z
                );
            }
        }
        // Pattes : `cos(limbSwing) × 1.2 × amount`, opposées deux à deux.
        let idle = AnimParams {
            limb_swing_amount: 0.0,
            ..p
        };
        assert!(part_rotation("right_front_leg", [0.0; 3], &idle)[0].abs() < 1e-6);
        let p1 = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 1.0,
            ..p
        };
        let rf = part_rotation("right_front_leg", [0.0; 3], &p1)[0];
        let lf = part_rotation("left_front_leg", [0.0; 3], &p1)[0];
        assert!((rf - 1.2).abs() < 1e-5);
        assert!((lf - (-1.2)).abs() < 1e-5);
        assert_eq!(part_rotation("right_hind_leg", [0.0; 3], &p1)[0], lf);
        assert_eq!(part_rotation("left_hind_leg", [0.0; 3], &p1)[0], rf);
        // Tête : tangage de repos 0.87266463 rad, lacet direct.
        let head = part_rotation("head", [0.0; 3], &p1);
        assert!((head[0] - 0.87266463).abs() < 1e-6);
        assert!((head[1] - 45.0f32.to_radians()).abs() < 1e-6);
    }

    /// `setupAnim` étendu : attaque, positions tête/crinière et bébé.
    #[test]
    fn animation_hoglin_attaque_et_positions() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 30.0,
            head_pitch: 0.0,
        };
        // Attaque i = 5 : f = 1 − |10−10|/10 = 1 → tête −0.34906584.
        let s = EntityAnimationState {
            hoglin_attack_ticks: 5.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.5, 0.0, 0.0], &p, &s);
        assert!((head.rotation[0] + 0.34906584).abs() < 1e-5);
        assert!((head.rotation[0] + 0.34906584).abs() < 1e-5);
        assert!((head.rotation[1] - 30.0f32.to_radians()).abs() < 1e-5);
        assert_eq!(head.offset[1], 0.0);
        // Adulte : crinière à z = −7 (pivot −5 → offset −2).
        let mane = part_pose_ext("mane", [0.0; 3], &p, &s);
        assert_eq!(mane.offset[2], -2.0);
        // Bébé : head.y = lerp(f,2,5) = 5 → offset 3 ; mane.z = −3 → offset 2.
        let baby = EntityAnimationState {
            is_baby: true,
            ..s
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &baby);
        assert_eq!(head.offset[1], 3.0);
        let mane = part_pose_ext("mane", [0.0; 3], &p, &baby);
        assert_eq!(mane.offset[2], 2.0);
        // Sans attaque : tête 0.87266463.
        let head = part_pose_ext("head", [0.0; 3], &p, &EntityAnimationState::default());
        assert!((head.rotation[0] - 0.87266463).abs() < 1e-6);
    }
}
