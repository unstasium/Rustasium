// render/entity/models/vex.rs - Famille `VexModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.VexModel` — kind `ModelKind::Vex`.
//
//   `createBodyLayer()` (LayerDefinition.create(mesh, 32, 32)) :
//     root (vide) pivot (0, -2.5, 0) ;
//     head  texOffs( 0, 0) box(-2.5, -5, -2.5, 5, 5, 5)   pivot (0, 20, 0)
//     body  texOffs( 0,10) box(-1.5,  0, -1, 3, 4, 2)
//           texOffs( 0,16) box(-1.5,  1, -1, 3, 5, 2) gonflé −0.2, pivot (0, 20, 0)
//     right_arm texOffs(23, 0) box(-1.25, -0.5, -1, 2, 4, 2) gonflé −0.1, pivot (-1.75, 0.25, 0)
//     left_arm  texOffs(23, 6) box(-0.75, -0.5, -1, 2, 4, 2) gonflé −0.1, pivot ( 1.75, 0.25, 0)
//     left_wing  texOffs(16,14) mirroir box(0, 0, 0, 0, 5, 8)  pivot ( 0.5, 1, 1)
//     right_wing texOffs(16,14)          box(0, 0, 0, 0, 5, 8)  pivot (-0.5, 1, 1)
//
//   `setupAnim` : bras `zRot = ±(π/5 + cos(age * 5.5°) * 0.1)`, corps incliné
//   `xRot = 0.15707964` (hors charge), ailes
//   `yRot = 1.0995574 + cos(age * 45.836624°) * π/180 * 16.2` (opposées),
//   `xRot = 0.47123888`, `zRot = ∓0.47123888`.
//
// Branche `isCharging` (`setArmsCharging` avec `mainHand`/`offhand` vides ou
// non) portée par [`part_pose_ext`] via `EntityAnimationState::{age_in_ticks,
// vex_charging, has_main_hand_item, has_offhand_item}` ; le chemin historique
// `part_rotation` garde la phase de marche comme horloge (non chargé).
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `VexModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    ModelPart::new([0.0, -2.5, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 20.0, 0.0]).add_box([0, 0], [-2.5, -5.0, -2.5], [5.0, 5.0, 5.0]),
        )
        .child(
            "body",
            ModelPart::new([0.0, 20.0, 0.0])
                .add_box([0, 10], [-1.5, 0.0, -1.0], [3.0, 4.0, 2.0])
                .add_box_inflated([0, 16], [-1.5, 1.0, -1.0], [3.0, 5.0, 2.0], -0.2)
                .child(
                    "right_arm",
                    ModelPart::new([-1.75, 0.25, 0.0]).add_box_inflated(
                        [23, 0],
                        [-1.25, -0.5, -1.0],
                        [2.0, 4.0, 2.0],
                        -0.1,
                    ),
                )
                .child(
                    "left_arm",
                    ModelPart::new([1.75, 0.25, 0.0]).add_box_inflated(
                        [23, 6],
                        [-0.75, -0.5, -1.0],
                        [2.0, 4.0, 2.0],
                        -0.1,
                    ),
                )
                // `mirror().addBox(...).mirror(false)` : le cube est bien
                // mirroité (le `mirror(false)` ne concerne que la suite).
                .child(
                    "left_wing",
                    ModelPart::new([0.5, 1.0, 1.0]).add_box_mirrored(
                        [16, 14],
                        [0.0, 0.0, 0.0],
                        [0.0, 5.0, 8.0],
                    ),
                )
                .child(
                    "right_wing",
                    ModelPart::new([-0.5, 1.0, 1.0]).add_box(
                        [16, 14],
                        [0.0, 0.0, 0.0],
                        [0.0, 5.0, 8.0],
                    ),
                ),
        )
}

/// `LayerDefinition.create(mesh, 32, 32)`.
pub fn tex_size() -> [u32; 2] {
    [32, 32]
}

/// Rotation d'une partie (`VexModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `ageInTicks` non exposé : la phase de marche 0..1 (2π) sert d'horloge.
    let t = p.limb_swing * TAU;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    // `f = cos(age * 5.5° ) * 0.1` (oscillation des bras).
    let f = (t * 5.5).to_radians().cos() * 0.1;

    match name {
        "head" => [pitch, yaw, base[2]],
        // Bras : `zRot = ±(π/5 + f)`, `xRot`/`yRot` nuls hors charge.
        "right_arm" => [0.0, 0.0, PI / 5.0 + f],
        "left_arm" => [0.0, 0.0, -(PI / 5.0 + f)],
        // Corps : incliné hors charge (`0.15707964`).
        "body" => [0.15707964, base[1], base[2]],
        // Ailes : `yRot` battant (opposées), `xRot`/`zRot` fixes.
        "left_wing" => [
            0.47123888,
            1.0995574 + (t * 45.836624).to_radians().cos() * (PI / 180.0) * 16.2,
            -0.47123888,
        ],
        "right_wing" => [
            0.47123888,
            -(1.0995574 + (t * 45.836624).to_radians().cos() * (PI / 180.0) * 16.2),
            0.47123888,
        ],
        _ => base,
    }
}

/// `VexModel.setupAnim` complet (âge, charge et objets en main).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let age = state.age_in_ticks;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let f = (age * 5.5f32.to_radians()).cos() * 0.1;
    let arm_z = PI / 5.0 + f;
    let mut pose = PartPose::rotation_only(base);

    match name {
        "head" => pose.rotation = [pitch, yaw, base[2]],
        "right_arm" => {
            let mut rot = [0.0, 0.0, arm_z];
            if state.vex_charging {
                if !state.has_main_hand_item && !state.has_offhand_item {
                    rot = [-1.2217305, 0.2617994, -0.47123888 - f];
                } else if state.has_main_hand_item {
                    rot = [3.6651914, 0.2617994, -0.47123888 - f];
                }
            }
            pose.rotation = rot;
        }
        "left_arm" => {
            let mut rot = [0.0, 0.0, -arm_z];
            if state.vex_charging {
                if !state.has_main_hand_item && !state.has_offhand_item {
                    rot = [-1.2217305, -0.2617994, 0.47123888 + f];
                } else if state.has_offhand_item {
                    rot = [3.6651914, -0.2617994, 0.47123888 + f];
                }
            }
            pose.rotation = rot;
        }
        "body" => {
            pose.rotation[0] = if state.vex_charging {
                0.0
            } else {
                0.15707964
            };
        }
        "left_wing" => {
            let y = 1.0995574
                + (age * 45.836624f32.to_radians()).cos() * (PI / 180.0) * 16.2;
            pose.rotation = [0.47123888, y, -0.47123888];
        }
        "right_wing" => {
            let y = 1.0995574
                + (age * 45.836624f32.to_radians()).cos() * (PI / 180.0) * 16.2;
            pose.rotation = [0.47123888, -y, 0.47123888];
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

    /// Boîtes et pivots exacts de `createBodyLayer` : 7 cubes (tête, corps 2
    /// boîtes, 2 bras, 2 ailes) sous `root` (0, -2.5, 0).
    #[test]
    fn boites_vex_vanilla() {
        let m = build();
        assert_eq!(m.origin, [0.0, -2.5, 0.0]);
        assert_eq!(m.get("head").unwrap().origin, [0.0, 20.0, 0.0]);
        let body = m.get("body").unwrap();
        assert_eq!(body.origin, [0.0, 20.0, 0.0]);
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [0, 10]);
        assert_eq!(body.cubes[1].tex_offs, [0, 16]);
        assert_eq!(body.cubes[1].min, [-1.5, 1.0, -1.0]);
        assert_eq!(body.cubes[1].inflate, -0.2);
        assert_eq!(body.get("right_arm").unwrap().origin, [-1.75, 0.25, 0.0]);
        assert_eq!(body.get("right_arm").unwrap().cubes[0].tex_offs, [23, 0]);
        assert_eq!(
            body.get("right_arm").unwrap().cubes[0].min,
            [-1.25, -0.5, -1.0]
        );
        assert_eq!(body.get("right_arm").unwrap().cubes[0].inflate, -0.1);
        assert_eq!(body.get("left_arm").unwrap().cubes[0].tex_offs, [23, 6]);
        assert_eq!(body.get("left_wing").unwrap().origin, [0.5, 1.0, 1.0]);
        assert_eq!(body.get("right_wing").unwrap().origin, [-0.5, 1.0, 1.0]);
        // Aile gauche mirroité, droite non (`.mirror().addBox().mirror(false)`).
        assert!(body.get("left_wing").unwrap().cubes[0].mirror);
        assert!(!body.get("right_wing").unwrap().cubes[0].mirror);
        assert_eq!(
            body.get("right_wing").unwrap().cubes[0].size(),
            [0.0, 5.0, 8.0]
        );
        let cubes = m.get("head").unwrap().cubes.len() + body.cubes.len() + 4;
        assert_eq!(cubes, 7);
        assert_eq!(tex_size(), [32, 32]);
    }

    /// Bornes d'animation : ailes `yRot ∈ 1.0995574 ± 0.2827`, `xRot`/`zRot`
    /// fixes, bras `zRot = ±(π/5 + f)` avec |f| ≤ 0.1, corps `0.15707964`.
    #[test]
    fn bornes_animation_vex() {
        let wing_bat = (PI / 180.0) * 16.2;
        for i in 0..=40 {
            let p = AnimParams {
                limb_swing: i as f32 / 40.0,
                limb_swing_amount: 1.0,
                head_yaw: -60.0,
                head_pitch: 20.0,
            };
            let lw = part_rotation("left_wing", [0.0; 3], &p);
            let rw = part_rotation("right_wing", [0.0; 3], &p);
            assert!(
                (lw[1] - 1.0995574).abs() <= wing_bat + 1e-5,
                "aile = {}",
                lw[1]
            );
            assert!((rw[1] + lw[1]).abs() < 1e-5, "ailes opposées");
            assert!((lw[0] - 0.47123888).abs() < 1e-6);
            assert!((lw[2] + 0.47123888).abs() < 1e-6);
            assert!((rw[2] - 0.47123888).abs() < 1e-6);
            let ra = part_rotation("right_arm", [0.0; 3], &p);
            let la = part_rotation("left_arm", [0.0; 3], &p);
            assert!((ra[2] - PI / 5.0).abs() <= 0.1 + 1e-5);
            assert!((ra[2] + la[2]).abs() < 1e-5);
            let body = part_rotation("body", [0.0; 3], &p);
            assert!((body[0] - 0.15707964).abs() < 1e-6);
            let head = part_rotation("head", [0.0; 3], &p);
            assert!((head[1] + 60.0f32.to_radians()).abs() < 1e-5);
            assert!((head[0] - 20.0f32.to_radians()).abs() < 1e-5);
        }
    }

    /// `setupAnim` étendu : âge réel et charge (mains vides/pleines).
    #[test]
    fn animation_vex_charge_et_age() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState {
            age_in_ticks: 2.0,
            ..EntityAnimationState::default()
        };
        let f = (2.0f32 * 5.5f32.to_radians()).cos() * 0.1;
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &s);
        assert!((ra.rotation[2] - (PI / 5.0 + f)).abs() < 1e-5);
        let body = part_pose_ext("body", [0.0; 3], &p, &s);
        assert!((body.rotation[0] - 0.15707964).abs() < 1e-6);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &s);
        let y = 1.0995574
            + (2.0f32 * 45.836624f32.to_radians()).cos() * (PI / 180.0) * 16.2;
        assert!((lw.rotation[1] - y).abs() < 1e-5);

        // Chargé, mains vides : bras repliés en garde.
        let charging = EntityAnimationState {
            age_in_ticks: 2.0,
            vex_charging: true,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &charging);
        assert_eq!(body.rotation[0], 0.0);
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &charging);
        assert_eq!(ra.rotation[0], -1.2217305);
        assert_eq!(ra.rotation[1], 0.2617994);
        assert!((ra.rotation[2] + 0.47123888 + f).abs() < 1e-5);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &charging);
        assert_eq!(la.rotation[0], -1.2217305);
        assert_eq!(la.rotation[1], -0.2617994);
        assert!((la.rotation[2] - 0.47123888 - f).abs() < 1e-5);

        // Chargé, épée en main droite uniquement : bras droit levé, gauche garde zRot.
        let sword = EntityAnimationState {
            has_main_hand_item: true,
            ..charging
        };
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &sword);
        assert_eq!(ra.rotation[0], 3.6651914);
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &sword);
        assert_eq!(la.rotation[0], 0.0);
        assert!((la.rotation[2] + PI / 5.0 + f).abs() < 1e-5);

        // Chargé, objet en main gauche uniquement.
        let off = EntityAnimationState {
            has_offhand_item: true,
            ..charging
        };
        let la = part_pose_ext("left_arm", [0.0; 3], &p, &off);
        assert_eq!(la.rotation[0], 3.6651914);
        assert_eq!(la.rotation[1], -0.2617994);
        let ra = part_pose_ext("right_arm", [0.0; 3], &p, &off);
        assert!((ra.rotation[2] - (PI / 5.0 + f)).abs() < 1e-5);
    }
}
