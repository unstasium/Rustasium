// render/entity/models/strider.rs - Famille `StriderModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.StriderModel.createBodyLayer`
// (`LayerDefinitions.STRIDER`, `LayerDefinition.create(mesh, 64, 128)`) :
//
//   right_leg texOffs(0, 32) box(-2, 0, -2, 4, 16, 4)  pivot (−4, 8, 0)
//   left_leg  texOffs(0, 55) box(-2, 0, -2, 4, 16, 4)  pivot (4, 8, 0)
//   body      texOffs(0, 0)  box(-8, -6, -8, 16, 14, 16) pivot (0, 1, 0)
//   right_bottom_bristle texOffs(16, 65) mirroir box(−12, 0, 0, 12, 0, 16)
//                        pivot (−8, 4, −8)  rot z=−1.2217305
//   right_middle_bristle texOffs(16, 49) mirroir box(−12, 0, 0, 12, 0, 16)
//                        pivot (−8, −1, −8) rot z=−1.134464
//   right_top_bristle    texOffs(16, 33) mirroir box(−12, 0, 0, 12, 0, 16)
//                        pivot (−8, −5, −8) rot z=−0.87266463
//   left_top_bristle     texOffs(16, 33) box(0, 0, 0, 12, 0, 16)
//                        pivot (8, −6, −8)  rot z=0.87266463
//   left_middle_bristle  texOffs(16, 49) box(0, 0, 0, 12, 0, 16)
//                        pivot (8, −2, −8)  rot z=1.134464
//   left_bottom_bristle  texOffs(16, 65) box(0, 0, 0, 12, 0, 16)
//                        pivot (8, 3, −8)   rot z=1.2217305
//
// `setupAnim` : corps piloté par `headYaw`/`headPitch` (mis à 0 si véhicule
// `vehicle`), balancement des pattes/corps à `limbSwing × 1.5`, positions
// (`body.y`, `leg.y`) et frémissement des soies à `limbSwing × 1.5` + gigue
// d'âge (`sin(age·k)`) — portés par [`part_pose_ext`] via
// `EntityAnimationState::{vehicle, age_in_ticks}`. Le chemin historique
// `part_rotation` garde l'approximation sans âge ni positions.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// Conversion phase projet 0..1 → `limbSwing` Vanilla (`limbSwing × 0.6662`).
///
/// `AnimParams::limb_swing` vaut `limbSwing × 0.6662 / 2π` (cf. `Mob::render_data`) ;
/// le strider utilise `sin/cos(limbSwing × 1.5)` : fréquence × 1.5 / 0.6662.
const LIMB_SWING: f32 = TAU / 0.6662;

/// `StriderModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let bristle = |origin: [f32; 3], rotation_z: f32, tex_offs: [u32; 2], mirror: bool| {
        let part = ModelPart::new(origin).rotated([0.0, 0.0, rotation_z.to_degrees()]);
        let min = if mirror {
            [-12.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 0.0]
        };
        if mirror {
            part.add_box_mirrored(tex_offs, min, [12.0, 0.0, 16.0])
        } else {
            part.add_box(tex_offs, min, [12.0, 0.0, 16.0])
        }
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "right_leg",
            ModelPart::new([-4.0, 8.0, 0.0]).add_box([0, 32], [-2.0, 0.0, -2.0], [4.0, 16.0, 4.0]),
        )
        .child(
            "left_leg",
            ModelPart::new([4.0, 8.0, 0.0]).add_box([0, 55], [-2.0, 0.0, -2.0], [4.0, 16.0, 4.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 1.0, 0.0])
                .add_box([0, 0], [-8.0, -6.0, -8.0], [16.0, 14.0, 16.0])
                .child(
                    "right_bottom_bristle",
                    bristle([-8.0, 4.0, -8.0], -1.2217305, [16, 65], true),
                )
                .child(
                    "right_middle_bristle",
                    bristle([-8.0, -1.0, -8.0], -1.134464, [16, 49], true),
                )
                .child(
                    "right_top_bristle",
                    bristle([-8.0, -5.0, -8.0], -0.87266463, [16, 33], true),
                )
                .child(
                    "left_top_bristle",
                    bristle([8.0, -6.0, -8.0], 0.87266463, [16, 33], false),
                )
                .child(
                    "left_middle_bristle",
                    bristle([8.0, -2.0, -8.0], 1.134464, [16, 49], false),
                )
                .child(
                    "left_bottom_bristle",
                    bristle([8.0, 3.0, -8.0], 1.2217305, [16, 65], false),
                ),
        )
}

/// `LayerDefinition.create(mesh, 64, 128)`.
pub fn tex_size() -> [u32; 2] {
    [64, 128]
}

/// Rotation d'une partie (`StriderModel.setupAnim`) — hors véhicule.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `p_103905_ = Math.min(0.25F, p_103905_)` avant tout calcul.
    let amount = p.limb_swing_amount.min(0.25);
    let limb = p.limb_swing * LIMB_SWING; // `limbSwing` Vanilla
    let f = limb * 1.5; // `limbSwing × 1.5`
    let half = f * 0.5; // `limbSwing × 1.5 × 0.5`
    let f1 = (f + PI).cos() * amount; // soies : `cos(limbSwing × 1.5 + π) × amount`

    match name {
        // `body.xRot = headPitch` ; `body.yRot = headYaw` (hors véhicule) ;
        // `body.zRot = 0.1 × sin(limbSwing × 1.5) × 4 × amount`.
        "body" => [
            p.head_pitch.to_radians(),
            clamp_head_yaw(p.head_yaw).to_radians(),
            0.1 * f.sin() * 4.0 * amount,
        ],
        "left_leg" => [
            half.sin() * 2.0 * amount,
            0.0,
            0.17453292 * half.cos() * amount,
        ],
        "right_leg" => [
            (half + PI).sin() * 2.0 * amount,
            0.0,
            0.17453292 * (half + PI).cos() * amount,
        ],
        // Soies : pose de repos (constantes du `PartPose`) + `f1 × {1.3, 1.2, 0.6}`.
        "right_bottom_bristle" => [0.0, 0.0, -1.2217305 + f1 * 1.3],
        "right_middle_bristle" => [0.0, 0.0, -1.134464 + f1 * 1.2],
        "right_top_bristle" => [0.0, 0.0, -0.87266463 + f1 * 0.6],
        "left_top_bristle" => [0.0, 0.0, 0.87266463 + f1 * 0.6],
        "left_middle_bristle" => [0.0, 0.0, 1.134464 + f1 * 1.2],
        "left_bottom_bristle" => [0.0, 0.0, 1.2217305 + f1 * 1.3],
        _ => base,
    }
}

/// `StriderModel.setupAnim` complet (véhicule, positions, gigue d'âge).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let amount = p.limb_swing_amount.min(0.25);
    let limb = p.limb_swing * LIMB_SWING;
    let f = limb * 1.5;
    let half = f * 0.5;
    let f1 = (f + PI).cos() * amount;
    let age = state.age_in_ticks;
    let mut pose = PartPose::rotation_only(base);
    match name {
        "body" => {
            let (x, y) = if state.vehicle {
                (0.0, 0.0)
            } else {
                (
                    p.head_pitch.to_radians(),
                    clamp_head_yaw(p.head_yaw).to_radians(),
                )
            };
            pose.rotation = [x, y, 0.1 * f.sin() * 4.0 * amount];
            // `body.y = 2 − 2·cos(f)·2·amount` (pivot mesh y = 1).
            pose.offset[1] = 2.0 - 4.0 * f.cos() * amount - 1.0;
        }
        "left_leg" => {
            pose.rotation = [
                half.sin() * 2.0 * amount,
                0.0,
                0.17453292 * half.cos() * amount,
            ];
            // `leftLeg.y = 8 + 2·sin(half + π)·2·amount` (pivot y = 8).
            pose.offset[1] = 4.0 * (half + PI).sin() * amount;
        }
        "right_leg" => {
            pose.rotation = [
                (half + PI).sin() * 2.0 * amount,
                0.0,
                0.17453292 * (half + PI).cos() * amount,
            ];
            pose.offset[1] = 4.0 * half.sin() * amount;
        }
        "right_bottom_bristle" | "left_bottom_bristle" => {
            let z = if name.starts_with("right") {
                -1.2217305
            } else {
                1.2217305
            };
            pose.rotation = [
                0.0,
                0.0,
                z + f1 * 1.3 + 0.05 * (age * -0.4).sin(),
            ];
        }
        "right_middle_bristle" | "left_middle_bristle" => {
            let z = if name.starts_with("right") {
                -1.134464
            } else {
                1.134464
            };
            pose.rotation = [0.0, 0.0, z + f1 * 1.2 + 0.1 * (age * 0.2).sin()];
        }
        "right_top_bristle" | "left_top_bristle" => {
            let z = if name.starts_with("right") {
                -0.87266463
            } else {
                0.87266463
            };
            pose.rotation = [0.0, 0.0, z + f1 * 0.6 + 0.1 * (age * 0.4).sin()];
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

    /// 9 cubes (2 pattes + corps + 6 soies), pivots/UV/mirroir exacts.
    #[test]
    fn boites_strider_vanilla() {
        let m = build();
        assert_eq!(m.children.len(), 3);
        assert_eq!(m.get("right_leg").unwrap().origin, [-4.0, 8.0, 0.0]);
        assert_eq!(m.get("right_leg").unwrap().cubes[0].tex_offs, [0, 32]);
        assert_eq!(m.get("left_leg").unwrap().cubes[0].tex_offs, [0, 55]);
        assert_eq!(m.get("left_leg").unwrap().cubes[0].max, [2.0, 16.0, 2.0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 1.0, 0.0]);
        assert_eq!(body.cubes[0].min, [-8.0, -6.0, -8.0]);
        assert_eq!(body.cubes[0].max, [8.0, 8.0, 8.0]);
        assert_eq!(body.children.len(), 6);
        // Soies droites : mirroir `addBox(..., true)` + pivot/rotation exacts.
        for (name, origin, rot_z, tex) in [
            (
                "right_bottom_bristle",
                [-8.0, 4.0, -8.0],
                -1.2217305f32,
                [16, 65],
            ),
            (
                "right_middle_bristle",
                [-8.0, -1.0, -8.0],
                -1.134464f32,
                [16, 49],
            ),
            (
                "right_top_bristle",
                [-8.0, -5.0, -8.0],
                -0.87266463f32,
                [16, 33],
            ),
        ] {
            let b = body.get(name).unwrap();
            assert_eq!(b.origin, origin);
            assert!((b.rotation[2] - rot_z.to_degrees()).abs() < 1e-5);
            assert!(b.cubes[0].mirror, "{}", name);
            assert_eq!(b.cubes[0].tex_offs, tex);
            assert_eq!(b.cubes[0].min, [-12.0, 0.0, 0.0]);
        }
        for (name, origin, rot_z, tex) in [
            (
                "left_top_bristle",
                [8.0, -6.0, -8.0],
                0.87266463f32,
                [16, 33],
            ),
            (
                "left_middle_bristle",
                [8.0, -2.0, -8.0],
                1.134464f32,
                [16, 49],
            ),
            (
                "left_bottom_bristle",
                [8.0, 3.0, -8.0],
                1.2217305f32,
                [16, 65],
            ),
        ] {
            let b = body.get(name).unwrap();
            assert_eq!(b.origin, origin);
            assert!((b.rotation[2] - rot_z.to_degrees()).abs() < 1e-5);
            assert!(!b.cubes[0].mirror, "{}", name);
            assert_eq!(b.cubes[0].tex_offs, tex);
            assert_eq!(b.cubes[0].min, [0.0, 0.0, 0.0]);
        }
    }

    /// Taille canonique du layer.
    #[test]
    fn texture_strider() {
        assert_eq!(tex_size(), [64, 128]);
    }

    /// Pattes opposées à `sin(limbSwing × 0.75)` et bornes Vanilla.
    #[test]
    fn animation_strider_pattes_et_soies() {
        // `limbSwing = 2π/3` → `limbSwing × 1.5 × 0.5 = π/2` → sin = 1 (patte gauche).
        let p = AnimParams {
            limb_swing: 0.6662 / 3.0,
            limb_swing_amount: 0.25,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let left = part_rotation("left_leg", [0.0; 3], &p);
        let right = part_rotation("right_leg", [0.0; 3], &p);
        assert!((left[0] - 0.5).abs() < 1e-5, "gauche = {}", left[0]);
        assert!((right[0] - (-0.5)).abs() < 1e-5, "droite = {}", right[0]);
        assert!((left[0] + right[0]).abs() < 1e-5, "pattes opposées");
        // Bornes : amplitude 2 × amount ≤ 0.5 (amount écrêté à 0.25) ; zRot ≤ 0.0436.
        let full = AnimParams {
            limb_swing_amount: 1.0,
            ..p
        };
        for name in ["left_leg", "right_leg"] {
            let r = part_rotation(name, [0.0; 3], &full);
            assert!(r[0].abs() <= 0.5 + 1e-5, "{} : x = {}", name, r[0]);
            assert!(r[2].abs() <= 0.0437 + 1e-5, "{} : z = {}", name, r[2]);
        }
        // Corps : suit le lacet/tangage de la tête, oscille en roulis.
        let look = AnimParams {
            head_yaw: 200.0,
            head_pitch: -15.0,
            ..full
        };
        let body = part_rotation("body", [0.0; 3], &look);
        assert!((body[0] - (-15.0f32).to_radians()).abs() < 1e-6);
        assert!((body[1] - 200.0f32.to_radians()).abs() < 1e-6);
        assert!(body[2].abs() <= 0.4 + 1e-5);
        // Soies : base PartPose + frémissement borné (±1.3 max).
        let b = part_rotation("right_bottom_bristle", [0.0, 0.0, 0.0], &full);
        assert!(b[2] <= -1.2217305 + 1.3 + 1e-5 && b[2] >= -1.2217305 - 1.3 - 1e-5);
    }

    /// `setupAnim` étendu : véhicule, positions et gigue d'âge des soies.
    #[test]
    fn animation_strider_etendue() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 20.0,
            head_pitch: 10.0,
        };
        let def = EntityAnimationState::default();
        let body = part_pose_ext("body", [0.0; 3], &p, &def);
        assert!((body.rotation[0] - 10.0f32.to_radians()).abs() < 1e-5);
        assert!((body.rotation[1] - 20.0f32.to_radians()).abs() < 1e-5);
        // `body.y = 2` au repos (offset +1 par rapport au pivot y = 1).
        assert_eq!(body.offset[1], 1.0);
        let veh = EntityAnimationState {
            vehicle: true,
            ..def
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &veh);
        assert_eq!(body.rotation[0], 0.0);
        assert_eq!(body.rotation[1], 0.0);
        // Gigue d'âge : right_bottom +0.05·sin(age·−0.4).
        let aged = EntityAnimationState {
            age_in_ticks: 2.0,
            ..def
        };
        let b = part_pose_ext("right_bottom_bristle", [0.0; 3], &p, &aged);
        assert!((b.rotation[2] - (-1.2217305 + 0.05 * (-0.8f32).sin())).abs() < 1e-5);
        let m = part_pose_ext("right_middle_bristle", [0.0; 3], &p, &aged);
        assert!((m.rotation[2] - (-1.134464 + 0.1 * 0.4f32.sin())).abs() < 1e-5);
        // Amount écrêté à 0.25, phase 0 : `body.y = 2 − 4·1·0.25 = 1` →
        // offset 0 (pivot 1) ; pattes y = 8.
        let walk = AnimParams {
            limb_swing_amount: 1.0,
            ..p
        };
        let body = part_pose_ext("body", [0.0; 3], &walk, &def);
        assert!(body.offset[1].abs() < 1e-5);
        let lh = part_pose_ext("left_leg", [0.0; 3], &walk, &def);
        assert!(lh.offset[1].abs() < 1e-5);
    }
}
