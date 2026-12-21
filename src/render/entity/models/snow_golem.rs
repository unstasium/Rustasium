// render/entity/models/snow_golem.rs - Famille `SnowGolemModel` (Java 1.20.1).
//
// MCP: `net.minecraft.client.model.SnowGolemModel` — kinds `ModelKind::SnowGolem`.
//
// `SnowGolemModel.createBodyLayer()` (64x64), tout gonflé de **−0.5** :
//   head       texOffs(0, 0)  box(-4, -8, -4, 8, 8, 8)   pivot (0, 4, 0)
//   left_arm   texOffs(32, 0) box(-1, 0, -1, 12, 2, 2)   pivot (5, 6, 1),
//              rotation (0, 0, 1 rad)
//   right_arm  idem (même CubeListBuilder, sans miroir), pivot (−5, 6, −1),
//              rotation (0, π, −1 rad)
//   upper_body texOffs(0, 16) box(-5, -10, -5, 10, 10, 10) pivot (0, 13, 0)
//   lower_body texOffs(0, 36) box(-6, -12, -6, 12, 12, 12) pivot (0, 24, 0)
//   5 cubes (3 boules + 2 bras fins).
//
// `SnowGolemModel.setupAnim` : tête (lacet/tangage), `upperBody.yRot =
// lacet · 0.25`, `leftArm.yRot = upperBody.yRot`,
// `rightArm.yRot = upperBody.yRot + π` puis **positions** des bras
// (`leftArm.x = cos·5`, `leftArm.z = −sin·5`, `rightArm.x = −cos·5`,
// `rightArm.z = sin·5`). Portés par [`part_pose_ext`] (`PartPose.offset` =
// position cible − pivot du mesh) ; `part_rotation` reste sans positions.
use super::{apply_pose, clamp_head_yaw, AnimParams};
use crate::render::entity::animation::EntityAnimationState;
use crate::render::entity::model::{ModelPart, PartPose};
use std::f32::consts::PI;

/// `SnowGolemModel.createBodyLayer()` (5 cubes).
pub fn build() -> ModelPart {
    // MCP: SnowGolemModel.createBodyLayer
    ModelPart::new([0.0, 0.0, 0.0])
        .child(
            "head",
            ModelPart::new([0.0, 4.0, 0.0]).add_box_inflated(
                [0, 0],
                [-4.0, -8.0, -4.0],
                [8.0, 8.0, 8.0],
                -0.5,
            ),
        )
        .child(
            "left_arm",
            ModelPart::new([5.0, 6.0, 1.0])
                .rotated([0.0, 0.0, 1.0f32.to_degrees()])
                .add_box_inflated([32, 0], [-1.0, 0.0, -1.0], [12.0, 2.0, 2.0], -0.5),
        )
        .child(
            "right_arm",
            ModelPart::new([-5.0, 6.0, -1.0])
                .rotated([0.0, 180.0, (-1.0f32).to_degrees()])
                .add_box_inflated([32, 0], [-1.0, 0.0, -1.0], [12.0, 2.0, 2.0], -0.5),
        )
        .child(
            "upper_body",
            ModelPart::new([0.0, 13.0, 0.0]).add_box_inflated(
                [0, 16],
                [-5.0, -10.0, -5.0],
                [10.0, 10.0, 10.0],
                -0.5,
            ),
        )
        .child(
            "lower_body",
            ModelPart::new([0.0, 24.0, 0.0]).add_box_inflated(
                [0, 36],
                [-6.0, -12.0, -6.0],
                [12.0, 12.0, 12.0],
                -0.5,
            ),
        )
}

/// `LayerDefinition.create(mesh, 64, 64)`.
pub fn tex_size() -> [u32; 2] {
    [64, 64]
}

/// Rotation d'une partie (`SnowGolemModel.setupAnim`) : tête lacet direct,
/// corps supérieur à `lacet · 0.25`, bras entraînés par le corps supérieur
/// (`yRot`, ±π), rotations statiques (z = ±1 rad) conservées.
pub fn part_rotation(name: &str, base: [f32; 3], p: &AnimParams) -> [f32; 3] {
    let yaw = clamp_head_yaw(p.head_yaw).to_radians();
    let pitch = p.head_pitch.to_radians();
    let body_yaw = yaw * 0.25;

    match name {
        "head" => [pitch, yaw, 0.0],
        "upper_body" => [base[0], body_yaw, base[2]],
        "left_arm" => [base[0], body_yaw, base[2]],
        "right_arm" => [base[0], body_yaw + PI, base[2]],
        _ => base,
    }
}

/// `SnowGolemModel.setupAnim` complet (rotations + positions des bras).
pub fn part_pose_ext(
    name: &str,
    base: [f32; 3],
    p: &AnimParams,
    _state: &EntityAnimationState,
) -> PartPose {
    let mut pose = PartPose::rotation_only(part_rotation(name, base, p));
    let body_yaw = clamp_head_yaw(p.head_yaw).to_radians() * 0.25;
    let f = body_yaw.sin();
    let f1 = body_yaw.cos();
    match name {
        "left_arm" => {
            pose.offset = [f1 * 5.0 - 5.0, 0.0, -f * 5.0 - 1.0];
        }
        "right_arm" => {
            pose.offset = [5.0 - f1 * 5.0, 0.0, f * 5.0 + 1.0];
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

    /// 5 cubes : 3 boules (−0.5 de gonflement) et 2 bras fins 12x2x2 au même
    /// `texOffs(32,0)` (sans miroir), rotations statiques ±1 rad / π.
    #[test]
    fn boites_snow_golem_vanilla() {
        let s = build();
        assert_eq!(cubes(&s), 5);
        let head = s.get("head").unwrap();
        assert_eq!(head.origin, [0.0, 4.0, 0.0]);
        assert_eq!(head.cubes[0].min, [-4.0, -8.0, -4.0]);
        assert_eq!(head.cubes[0].inflate, -0.5);
        let la = s.get("left_arm").unwrap();
        assert_eq!(la.origin, [5.0, 6.0, 1.0]);
        assert_eq!(la.cubes[0].tex_offs, [32, 0]);
        assert_eq!(la.cubes[0].max, [11.0, 2.0, 1.0]);
        assert_eq!(la.cubes[0].inflate, -0.5);
        assert!(!la.cubes[0].mirror);
        assert!((la.rotation[2] - 1.0f32.to_degrees()).abs() < 1e-4);
        let ra = s.get("right_arm").unwrap();
        assert_eq!(ra.origin, [-5.0, 6.0, -1.0]);
        assert!((ra.rotation[1] - 180.0).abs() < 1e-4);
        assert!((ra.rotation[2] + 1.0f32.to_degrees()).abs() < 1e-4);
        assert!(!ra.cubes[0].mirror);
        assert_eq!(s.get("upper_body").unwrap().origin, [0.0, 13.0, 0.0]);
        assert_eq!(s.get("lower_body").unwrap().origin, [0.0, 24.0, 0.0]);
        assert_eq!(s.get("lower_body").unwrap().cubes[0].max, [6.0, 0.0, 6.0]);
        assert_eq!(tex_size(), [64, 64]);
    }

    /// Bornes d'animation : corps supérieur = quart du lacet direct, bras
    /// entraînés (gauche = corps, droite = corps + π), tête au lacet complet.
    #[test]
    fn animation_snow_golem() {
        let p = AnimParams {
            limb_swing: 0.3,
            limb_swing_amount: 0.8,
            head_yaw: 200.0,
            head_pitch: -15.0,
        };
        let head = part_rotation("head", [0.0; 3], &p);
        assert!((head[1] - p.head_yaw.to_radians()).abs() < 1e-3);
        assert!((head[0].to_degrees() + 15.0).abs() < 1e-3);
        let body = part_rotation("upper_body", [0.0; 3], &p);
        assert!(
            (body[1].to_degrees() - 50.0).abs() < 1e-3,
            "quart du lacet direct (200/4)"
        );
        let la = part_rotation("left_arm", [0.0, 0.0, 1.0f32.to_degrees()], &p);
        assert!((la[1] - body[1]).abs() < 1e-6);
        assert!(
            (la[2] - 1.0f32.to_degrees()).abs() < 1e-6,
            "z statique conservé"
        );
        let ra = part_rotation("right_arm", [0.0, 180.0, (-1.0f32).to_degrees()], &p);
        assert!((ra[1] - (body[1] + PI)).abs() < 1e-6);
        // Le bas du corps reste statique.
        assert_eq!(part_rotation("lower_body", [0.0; 3], &p), [0.0; 3]);
    }

    /// `setupAnim` étendu : positions des bras selon le lacet du corps.
    #[test]
    fn animation_snow_golem_bras_positions() {
        let p = AnimParams {
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            head_yaw: 40.0,
            head_pitch: 0.0,
        };
        let s = EntityAnimationState::default();
        let yaw = 40.0f32.to_radians() * 0.25;
        let la = part_pose_ext("left_arm", [0.0, 0.0, 1.0f32.to_degrees()], &p, &s);
        assert!((la.offset[0] - (yaw.cos() * 5.0 - 5.0)).abs() < 1e-5);
        assert!((la.offset[2] - (-yaw.sin() * 5.0 - 1.0)).abs() < 1e-5);
        assert!((la.rotation[1] - yaw).abs() < 1e-6);
        let ra = part_pose_ext("right_arm", [0.0, 180.0, (-1.0f32).to_degrees()], &p, &s);
        assert!((ra.offset[0] - (5.0 - yaw.cos() * 5.0)).abs() < 1e-5);
        assert!((ra.offset[2] - (yaw.sin() * 5.0 + 1.0)).abs() < 1e-5);
        assert!((ra.rotation[1] - (yaw + PI)).abs() < 1e-6);
        // Lacet nul : `leftArm.z = 0`, `rightArm.z = 0` (décalage ∓1).
        let p0 = AnimParams {
            head_yaw: 0.0,
            ..p
        };
        let la0 = part_pose_ext("left_arm", [0.0; 3], &p0, &s);
        assert_eq!(la0.offset, [0.0, 0.0, -1.0]);
        let ra0 = part_pose_ext("right_arm", [0.0; 3], &p0, &s);
        assert_eq!(ra0.offset, [0.0, 0.0, 1.0]);
    }
}
