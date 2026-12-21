// render/entity/models/bat.rs - Famille `BatModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.BatModel` — kind `ModelKind::Bat`.
//
//   `createBodyLayer()` (LayerDefinition.create(mesh, 64, 64)) :
//     head   texOffs( 0, 0) box(-3, -3, -3, 6, 6, 6)   (ZERO)
//     right_ear texOffs(24, 0) box(-4, -6, -2, 3, 4, 1)  (ZERO, enfant de head)
//     left_ear  texOffs(24, 0) mirroir box(1, -6, -2, 3, 4, 1) (ZERO)
//     body   texOffs( 0,16) box(-3,  4, -3, 6, 12, 6)
//            texOffs( 0,34) box(-5, 16,  0, 10, 6, 1)   (ZERO)
//     right_wing     texOffs(42, 0) box(-12, 1, 1.5, 10, 16, 1) (ZERO, enfant de body)
//     right_wing_tip texOffs(24,16) box(-8, 1, 0, 8, 12, 1)     pivot (-12, 1, 1.5)
//     left_wing      texOffs(42, 0) mirroir box(2, 1, 1.5, 10, 16, 1) (ZERO)
//     left_wing_tip  texOffs(24,16) mirroir box(0, 1, 0, 8, 12, 1)     pivot (12, 1, 1.5)
//
//   `setupAnim` (vol) : tête (lacet + tangage), corps
//   `xRot = π/4 + cos(age * 0.1) * 0.15`, ailes
//   `yRot = cos(age * 74.48451°) * π * 0.25` (opposées), bouts d'ailes à la
//   moitié du battement.
//
// `setupAnim` : branche vol (tête, corps, ailes) portée par `part_rotation`
// (horloge historique = phase de marche) et par [`part_pose_ext`] via
// `EntityAnimationState::age_in_ticks` ; branche suspendue (`bat_resting`)
// portée par `part_pose_ext` (rotations + positions `head.setPos(0,-2,0)`,
// `wing.setPos(±3,0,3)`, corps à π).
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::{PI, TAU};

/// `BatModel.createBodyLayer()`.
pub fn build() -> ModelPart {
    let wing_tip = |origin: [f32; 3], mirrored: bool| {
        let tip = ModelPart::new(origin);
        if mirrored {
            tip.add_box_mirrored([24, 16], [0.0, 1.0, 0.0], [8.0, 12.0, 1.0])
        } else {
            tip.add_box([24, 16], [-8.0, 1.0, 0.0], [8.0, 12.0, 1.0])
        }
    };
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 0], [-3.0, -3.0, -3.0], [6.0, 6.0, 6.0])
                .child(
                    "right_ear",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box(
                        [24, 0],
                        [-4.0, -6.0, -2.0],
                        [3.0, 4.0, 1.0],
                    ),
                )
                .child(
                    "left_ear",
                    ModelPart::new([0.0, 0.0, 0.0]).add_box_mirrored(
                        [24, 0],
                        [1.0, -6.0, -2.0],
                        [3.0, 4.0, 1.0],
                    ),
                ),
        )
        .child(
            "body",
            ModelPart::new([0.0, 0.0, 0.0])
                .add_box([0, 16], [-3.0, 4.0, -3.0], [6.0, 12.0, 6.0])
                .add_box([0, 34], [-5.0, 16.0, 0.0], [10.0, 6.0, 1.0])
                .child(
                    "right_wing",
                    ModelPart::new([0.0, 0.0, 0.0])
                        .add_box([42, 0], [-12.0, 1.0, 1.5], [10.0, 16.0, 1.0])
                        .child("right_wing_tip", wing_tip([-12.0, 1.0, 1.5], false)),
                )
                .child(
                    "left_wing",
                    ModelPart::new([0.0, 0.0, 0.0])
                        .add_box_mirrored([42, 0], [2.0, 1.0, 1.5], [10.0, 16.0, 1.0])
                        .child("left_wing_tip", wing_tip([12.0, 1.0, 1.5], true)),
                ),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`BatModel.setupAnim`), à partir de la rotation
/// initiale du modèle (`base`).
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    // `ageInTicks` non exposé : la phase de marche 0..1 (2π) sert d'horloge.
    let t = p.limb_swing * TAU;
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();

    // Battement d'ailes : `yRot = cos(age * 74.48451°) * π * 0.25`.
    let wing = (t * 74.48451).to_radians().cos() * PI * 0.25;

    match name {
        // Tête : lacet + tangage (branche vol, `zRot = 0`).
        "head" => [pitch, yaw, 0.0],
        // Corps : `π/4 + cos(age * 0.1) * 0.15`.
        "body" => [PI / 4.0 + (t * 0.1).cos() * 0.15, base[1], base[2]],
        // Ailes opposées ; bouts à la moitié du battement.
        "right_wing" => [base[0], wing, base[2]],
        "left_wing" => [base[0], -wing, base[2]],
        "right_wing_tip" => [base[0], wing * 0.5, base[2]],
        "left_wing_tip" => [base[0], -wing * 0.5, base[2]],
        _ => base,
    }
}

/// `BatModel.setupAnim` complet (vol ou suspendu `bat_resting`).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    state: &EntityAnimationState,
) -> PartPose {
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let mut pose = PartPose::rotation_only(base);
    if state.bat_resting {
        match name {
            "head" => {
                pose.rotation = [pitch, PI - yaw, PI];
                pose.offset = [0.0, -2.0, 0.0];
            }
            "right_wing" => {
                pose.offset = [-3.0, 0.0, 3.0];
                pose.rotation = [-0.15707964, -1.2566371, base[2]];
            }
            "right_wing_tip" => pose.rotation = [base[0], -1.7278761, base[2]],
            "left_wing" => {
                pose.offset = [3.0, 0.0, 3.0];
                pose.rotation = [-0.15707964, 1.2566371, base[2]];
            }
            "left_wing_tip" => pose.rotation = [base[0], 1.7278761, base[2]],
            "body" => pose.rotation = [PI, base[1], base[2]],
            _ => {}
        }
    } else {
        let age = state.age_in_ticks;
        let wing = (age * 74.48451).to_radians().cos() * PI * 0.25;
        match name {
            "head" => {
                pose.rotation = [pitch, yaw, 0.0];
                pose.offset = [0.0; 3];
            }
            "body" => {
                pose.rotation = [PI / 4.0 + (age * 0.1).cos() * 0.15, 0.0, base[2]];
            }
            "right_wing" => {
                pose.offset = [0.0; 3];
                pose.rotation = [base[0], wing, base[2]];
            }
            "left_wing" => {
                pose.offset = [0.0; 3];
                pose.rotation = [base[0], -wing, base[2]];
            }
            "right_wing_tip" => pose.rotation = [base[0], wing * 0.5, base[2]],
            "left_wing_tip" => pose.rotation = [base[0], -wing * 0.5, base[2]],
            _ => {}
        }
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

    /// Boîtes et pivots exacts de `createBodyLayer` : 9 cubes (tête, 2
    /// oreilles, corps 2 boîtes, 2 ailes, 2 bouts d'ailes).
    #[test]
    fn boites_bat_vanilla() {
        let m = build();
        let head = m.get("head").unwrap();
        let body = m.get("body").unwrap();
        assert_eq!(head.cubes[0].min, [-3.0, -3.0, -3.0]);
        assert_eq!(head.cubes[0].max, [3.0, 3.0, 3.0]);
        assert_eq!(head.get("right_ear").unwrap().cubes[0].tex_offs, [24, 0]);
        assert_eq!(
            head.get("right_ear").unwrap().cubes[0].min,
            [-4.0, -6.0, -2.0]
        );
        assert!(head.get("left_ear").unwrap().cubes[0].mirror);
        assert_eq!(body.cubes.len(), 2);
        assert_eq!(body.cubes[0].tex_offs, [0, 16]);
        assert_eq!(body.cubes[1].tex_offs, [0, 34]);
        assert_eq!(body.cubes[1].max, [5.0, 22.0, 1.0]);
        let rw = body.get("right_wing").unwrap();
        assert_eq!(rw.cubes[0].tex_offs, [42, 0]);
        assert_eq!(rw.cubes[0].min, [-12.0, 1.0, 1.5]);
        assert!(!rw.cubes[0].mirror);
        let rt = rw.get("right_wing_tip").unwrap();
        assert_eq!(rt.origin, [-12.0, 1.0, 1.5]);
        assert_eq!(rt.cubes[0].tex_offs, [24, 16]);
        assert_eq!(rt.cubes[0].size(), [8.0, 12.0, 1.0]);
        let lw = body.get("left_wing").unwrap();
        assert!(lw.cubes[0].mirror);
        let lt = lw.get("left_wing_tip").unwrap();
        assert_eq!(lt.origin, [12.0, 1.0, 1.5]);
        assert!(lt.cubes[0].mirror);
        let cubes = head.cubes.len()
            + head
                .children
                .iter()
                .map(|(_, c)| c.cubes.len())
                .sum::<usize>()
            + body.cubes.len()
            + body
                .children
                .iter()
                .map(|(_, c)| {
                    c.cubes.len() + c.children.iter().map(|(_, t)| t.cubes.len()).sum::<usize>()
                })
                .sum::<usize>();
        assert_eq!(cubes, 9);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : corps `π/4 ± 0.15`, ailes `|yRot| ≤ π/4`, bouts à
    /// la moitié, tête exacte.
    #[test]
    fn bornes_animation_bat() {
        for i in 0..=40 {
            let p = AnimParams {
                limb_swing: i as f32 / 40.0,
                limb_swing_amount: 1.0,
                head_yaw: 75.0,
                head_pitch: -25.0,
            };
            let body = part_rotation("body", [0.0; 3], &p);
            assert!((body[0] - PI / 4.0).abs() <= 0.15 + 1e-5);
            let rw = part_rotation("right_wing", [0.0; 3], &p);
            let lw = part_rotation("left_wing", [0.0; 3], &p);
            assert!(rw[1].abs() <= PI * 0.25 + 1e-5, "aile = {}", rw[1]);
            assert!((rw[1] + lw[1]).abs() < 1e-5, "ailes opposées");
            let rt = part_rotation("right_wing_tip", [0.0; 3], &p);
            let lt = part_rotation("left_wing_tip", [0.0; 3], &p);
            assert!((rt[1] - rw[1] * 0.5).abs() < 1e-6);
            assert!((lt[1] + rw[1] * 0.5).abs() < 1e-6);
            let head = part_rotation("head", [0.0; 3], &p);
            assert!((head[0] - (-25.0f32).to_radians()).abs() < 1e-5);
            assert!((head[1] - 75.0f32.to_radians()).abs() < 1e-5);
        }
    }

    /// Branche suspendue (`Bat.isResting`) : tête renversée, positions des
    /// ailes et rotations Vanilla.
    #[test]
    fn animation_bat_suspendu() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 30.0,
            head_pitch: -10.0,
        };
        let s = EntityAnimationState {
            bat_resting: true,
            age_in_ticks: 50.0,
            ..EntityAnimationState::default()
        };
        let head = part_pose_ext("head", [0.0; 3], &p, &s);
        assert!((head.rotation[0] - (-10.0f32).to_radians()).abs() < 1e-5);
        assert!((head.rotation[1] - (PI - 30.0f32.to_radians())).abs() < 1e-5);
        assert_eq!(head.rotation[2], PI);
        assert_eq!(head.offset, [0.0, -2.0, 0.0]);
        let body = part_pose_ext("body", [0.0; 3], &p, &s);
        assert_eq!(body.rotation[0], PI);
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &s);
        assert_eq!(rw.offset, [-3.0, 0.0, 3.0]);
        assert_eq!(rw.rotation, [-0.15707964, -1.2566371, 0.0]);
        let lw = part_pose_ext("left_wing", [0.0; 3], &p, &s);
        assert_eq!(lw.offset, [3.0, 0.0, 3.0]);
        assert_eq!(lw.rotation, [-0.15707964, 1.2566371, 0.0]);
        assert_eq!(part_pose_ext("right_wing_tip", [0.0; 3], &p, &s).rotation[1], -1.7278761);
        assert_eq!(part_pose_ext("left_wing_tip", [0.0; 3], &p, &s).rotation[1], 1.7278761);

        // En vol : l'âge pilote le battement (et non la phase de marche).
        let flying = EntityAnimationState {
            age_in_ticks: 10.0,
            ..EntityAnimationState::default()
        };
        let body = part_pose_ext("body", [0.0; 3], &p, &flying);
        assert!((body.rotation[0] - (PI / 4.0 + 1.0f32.cos() * 0.15)).abs() < 1e-5);
        let rw = part_pose_ext("right_wing", [0.0; 3], &p, &flying);
        let expected = (10.0f32 * 74.48451).to_radians().cos() * PI * 0.25;
        assert!((rw.rotation[1] - expected).abs() < 1e-5);
        let head = part_pose_ext("head", [0.0; 3], &p, &flying);
        assert_eq!(head.offset, [0.0; 3]);
        assert_eq!(head.rotation[2], 0.0);
    }
}
